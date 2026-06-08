use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use jimao_jol_protocol::{Content, Frame, PlayerId, Seat, Start};
use thiserror::Error;

use crate::headless_scenario::{self, HeadlessScenario};
use crate::map::source::LoadedMapSource;
use crate::rules::ruleset::RuleSet;
use crate::sim::intern::InternedId;
use crate::sim::scenario_bootstrap::{MatchLaunchDescriptor, normalized_launch_slots};
use crate::sim::scenario_content::ScenarioContent;
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::world::{FrameEffects, SimFrameOutput, Simulation};
use crate::skirmish_launch::{LaunchCountry, LaunchStartPosition, SkirmishLaunchSession};
use crate::util::sha256::Sha256;

use super::jol_frames::{FrameApplier, FrameError};

pub const SIMULATION_IDENTITY: [u8; 32] = ScenarioContent::BUILD_IDENTITY;

#[derive(Debug, Error)]
pub enum ScenarioError {
    #[error("JOL scenario could not be loaded: {0}")]
    Load(String),
    #[error("scenario has no fixed map content digest")]
    MapIdentity,
    #[error("scenario has no effective content receipt")]
    MissingContentInputs,
    #[error("local JOL content does not match the room ({0})")]
    ContentMismatch(&'static str),
    #[error("unsupported JOL scenario roster")]
    Roster,
    #[error(transparent)]
    Frame(#[from] FrameError),
}

pub fn read_content(retail: &Path, map: &str, seed: u32) -> Result<Content, ScenarioError> {
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    return std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("jol-content".into())
            .stack_size(16 * 1024 * 1024)
            .spawn_scoped(scope, || read_content_inner(retail, map, seed))
            .map_err(|error| ScenarioError::Load(error.to_string()))?
            .join()
            .map_err(|_| ScenarioError::Load("resource worker panicked".into()))?
    });
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    read_content_inner(retail, map, seed)
}

fn read_content_inner(retail: &Path, map: &str, seed: u32) -> Result<Content, ScenarioError> {
    headless_scenario::read_jol_content(retail, map, seed).map_err(ScenarioError::Load)
}

fn load_world(
    retail: &Path,
    map: &str,
    seed: u32,
    launch: SkirmishLaunchSession,
) -> Result<HeadlessScenario, ScenarioError> {
    let launch = MatchLaunchDescriptor::from_resolved(launch)
        .map_err(|error| ScenarioError::Load(error.to_string()))?;
    // 양쪽 관전 시점은 다르지만, 게임 규칙과 상태 해시는 같은 대전 세션을 사용한다.
    headless_scenario::load_with_launch_and_ini(
        retail,
        map,
        seed,
        launch,
        &Default::default(),
        ScenarioGameMode::Jol,
        None,
        None,
    )
    .map_err(ScenarioError::Load)
}

pub fn content(scenario: &HeadlessScenario) -> Result<Content, ScenarioError> {
    content_for(&scenario.source, &scenario.runtime.resources.rules)
}

pub fn content_for(source: &LoadedMapSource, rules: &RuleSet) -> Result<Content, ScenarioError> {
    let inputs = rules
        .scenario_content_inputs()
        .ok_or(ScenarioError::MissingContentInputs)?;
    let map = ScenarioContent::map_digest(source).map_err(|_| ScenarioError::MapIdentity)?;
    let mut fingerprint = Sha256::new();
    let projection = inputs.jol_projection;
    fingerprint.update(b"JOL gameplay map\0");
    fingerprint.update(&projection.effective_map);
    let rules_hash = rules.simulation_config_hash_with_source(projection.rules_source_hash);
    Ok(wire_content(
        Content {
            simulation: SIMULATION_IDENTITY,
            map,
            effective_map: fingerprint.finalize(),
            terrain: inputs.terrain,
            rules: rules_hash,
            team_ai: inputs.team_ai,
            extensions: [0; 32],
        },
        rules.authored_overlay_admission(),
    ))
}

fn wire_content(mut content: Content, overlay_ids: &BTreeSet<u8>) -> Content {
    // 배치할 수 있는 오버레이는 높은 다리와 통행 상태를 바꿀 수 있다.
    let mut admission = Sha256::new();
    admission.update(b"JOL overlay admission v1\0");
    admission.update(&(overlay_ids.len() as u16).to_be_bytes());
    for &id in overlay_ids {
        admission.update(&[id]);
    }
    content.extensions = admission.finalize();
    content
}

pub fn require_content(expected: &Content, actual: &Content) -> Result<(), ScenarioError> {
    match expected.differing_component(actual) {
        Some(component) => Err(ScenarioError::ContentMismatch(component)),
        None => Ok(()),
    }
}

pub struct JolScenario {
    pub world: HeadlessScenario,
    owners: BTreeMap<Seat, InternedId>,
    frames: FrameApplier,
    tick_ms: u32,
}

pub fn launch_session(
    start: &Start,
    local_player: PlayerId,
) -> Result<SkirmishLaunchSession, ScenarioError> {
    start
        .settings
        .validate()
        .map_err(|_| ScenarioError::Roster)?;
    if start.settings.content.simulation != SIMULATION_IDENTITY {
        return Err(ScenarioError::ContentMismatch("simulation"));
    }
    if !(2..=8).contains(&start.players.len())
        || start
            .players
            .windows(2)
            .any(|pair| pair[0].seat >= pair[1].seat)
        || start
            .players
            .iter()
            .any(|player| player.seat >= start.settings.slots)
    {
        return Err(ScenarioError::Roster);
    }
    let local = start
        .players
        .iter()
        .position(|player| player.id == local_player)
        .ok_or(ScenarioError::Roster)?;
    let map = &start.settings.map;
    let mut launch = headless_scenario::battle_session(map, &[]);
    let template = launch.humans[0].clone();
    launch.humans = start
        .players
        .iter()
        .enumerate()
        .map(|(ordinal, occupant)| {
            let mut row = template.clone();
            row.raw_slot_index = Some(ordinal as u8);
            row.name = format!("JOL {}", occupant.seat + 1);
            row.slot.country = if ordinal % 2 == 0 {
                LaunchCountry::America
            } else {
                LaunchCountry::Russia
            };
            row.slot.color_index = ordinal as u8;
            row.slot.start_position = LaunchStartPosition::Position(ordinal as u8);
            row
        })
        .collect();
    launch.local_player_index = local;
    Ok(launch)
}

pub fn launch_owners(
    start: &Start,
    launch: &SkirmishLaunchSession,
    world: &Simulation,
) -> Result<BTreeMap<Seat, InternedId>, ScenarioError> {
    let mut owners = BTreeMap::new();
    for row in normalized_launch_slots(launch) {
        let source = row.source_human_index().ok_or(ScenarioError::Roster)?;
        let seat = start.players.get(source).ok_or(ScenarioError::Roster)?.seat;
        let owner = world
            .interner()
            .get(&row.owner_name)
            .ok_or(ScenarioError::Roster)?;
        if owners.insert(seat, owner).is_some() {
            return Err(ScenarioError::Roster);
        }
    }
    if owners.len() != start.players.len() {
        return Err(ScenarioError::Roster);
    }
    Ok(owners)
}

impl JolScenario {
    pub fn load(
        retail: &Path,
        start: &Start,
        local_player: PlayerId,
    ) -> Result<Self, ScenarioError> {
        let launch = launch_session(start, local_player)?;
        let mut world = load_world(
            retail,
            &start.settings.map,
            start.settings.seed,
            launch.clone(),
        )?;
        require_content(&start.settings.content, &content(&world)?)?;
        let owners = launch_owners(start, &launch, world.sim())?;
        world.runtime.simulation.configure_match_execution();
        let frames = FrameApplier::new(owners.iter().map(|(&seat, &owner)| (seat, owner)))?;
        Ok(Self {
            world,
            owners,
            frames,
            tick_ms: u32::from(start.settings.tick_ms),
        })
    }

    pub fn owner(&self, seat: Seat) -> Option<InternedId> {
        self.owners.get(&seat).copied()
    }

    pub fn match_finished(&self) -> bool {
        self.frames.match_finished(self.world.sim())
    }

    pub fn advance(&mut self, frame: Frame) -> Result<SimFrameOutput, FrameError> {
        self.frames.advance(
            &mut self.world.runtime,
            frame,
            self.tick_ms,
            &mut FrameEffects::empty(),
        )
    }
}

#[cfg(all(test, tests_net))]
mod tests {
    use super::*;

    #[test]
    fn room_content_keeps_the_persisted_shape_and_requires_a_matching_build() {
        let content = Content {
            simulation: [1; 32],
            map: [2; 32],
            effective_map: [3; 32],
            terrain: [4; 32],
            rules: 5,
            team_ai: [6; 32],
            extensions: [7; 32],
        };
        let wire = wire_content(content, &BTreeSet::new());
        assert_ne!(wire.extensions, content.extensions);
        let bytes = serde_json::to_vec(&wire).unwrap();
        let persisted: ScenarioContent = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(bytes, serde_json::to_vec(&persisted).unwrap());
        assert!(matches!(
            require_content(
                &Content {
                    simulation: [8; 32],
                    ..wire
                },
                &wire
            ),
            Err(ScenarioError::ContentMismatch("simulation"))
        ));
    }

    #[test]
    fn only_known_map_presentation_fields_are_ignored_for_jol() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::rule_policy::RulePolicy;
        use crate::rules::team_ai_ini::TeamAiIniRegistry;

        fn receipt(
            text: &str,
            source_id: u8,
        ) -> (Content, ScenarioContent) {
            let ini = IniFile::from_str(text);
            let aimd = IniFile::empty();
            let ai = TeamAiIniRegistry::from_sources(&aimd, &ini, RulePolicy::stock_multiplayer());
            let mut rules = RuleSet::from_ini(&ini).unwrap();
            rules.bind_scenario_content_inputs(&ini, [0; 32], &ai, &ini);
            let source = LoadedMapSource::Bundled {
                logical_name: "fixture.map".into(),
                payload_len: 1,
                source_sha256: format!("{source_id:02x}").repeat(32),
            };
            (
                content_for(&source, &rules).unwrap(),
                ScenarioContent::from_resources(&source, &rules).unwrap(),
            )
        }

        let original = "[Basic]\nNewINIFormat=4\nName=First\n[Preview]\nSize=0,0,2,2\n\
                        [PreviewPack]\n1=old\n[Waypoints]\n0=1001\n";
        let localized =
            "[Basic]\nNewINIFormat=4\nName=Second\nAuthor=Fixture\n[Waypoints]\n0=1001\n";
        let (first, saved_first) = receipt(original, 1);
        let (same_play, saved_second) = receipt(localized, 2);
        assert_ne!(first.map, same_play.map);
        assert!(first.matches_gameplay(&same_play));
        assert_eq!(
            saved_first.differing_resource(&saved_second),
            Some("map file")
        );

        let moved = localized.replace("0=1001", "0=1002");
        let (changed, _) = receipt(&moved, 3);
        assert_eq!(first.differing_component(&changed), Some("effective map"));
        let unknown = original.replace("1=old", "1=old\nOtherMetadata=kept");
        assert!(!first.matches_gameplay(&receipt(&unknown, 4).0));

    }

    #[test]
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    fn fallback_overlay_admission_changes_jol_content_without_hashing_pixels() {
        use crate::assets::asset_manager::{AssetManager, MediaArchiveMode, test_support};
        use crate::rules::ini_parser::IniFile;
        use crate::rules::rule_policy::RulePolicy;
        use crate::rules::team_ai_ini::TeamAiIniRegistry;

        let install = test_support::audio_test_install("jol-overlay-admission");
        let source = LoadedMapSource::Bundled {
            logical_name: "fixture.mmx".into(),
            payload_len: 1,
            source_sha256: "42".repeat(32),
        };
        let rules_ini = IniFile::from_str("[OverlayTypes]\n0=SHPWALL\n[SHPWALL]\nWall=yes\n");
        let empty_ini = IniFile::from_str("");
        let ai = TeamAiIniRegistry::from_sources(
            &empty_ini,
            &empty_ini,
            RulePolicy::stock_multiplayer(),
        );
        let mut rules = RuleSet::from_ini(&rules_ini).unwrap();
        rules.bind_scenario_content_inputs(&empty_ini, [0; 32], &ai, &rules_ini);
        let registry = rules.overlay_registry();
        let id = registry.id_for_name("SHPWALL").unwrap();
        let filename = registry
            .shp_candidates("SHPWALL", "TEM", "TEMPERATE")
            .remove(0);
        let mut read_content = |admitted| {
            let assets =
                AssetManager::new(install.path(), MediaArchiveMode::STOCK_DIGITAL).unwrap();
            rules.bind_effect_assets(&assets, "TEM", "TEMPERATE");
            assert_eq!(
                rules
                    .resolved_overlay_shp_ids(&assets, "TEM", "TEMPERATE")
                    .contains(&id),
                admitted
            );
            (
                content_for(&source, &rules).unwrap(),
                ScenarioContent::from_resources(&source, &rules).unwrap(),
            )
        };
        let (absent, saved_absent) = read_content(false);

        let mut shp = vec![0_u8; 32];
        for (offset, value) in [(2, 2_u16), (4, 2), (6, 1), (12, 2), (14, 2)] {
            shp[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
        }
        shp[28..32].copy_from_slice(&32_u32.to_le_bytes());
        shp.extend_from_slice(&[1, 2, 3, 4]);
        install.write_mix("ra2md.mix", &filename, &shp);
        let (present, saved_present) = read_content(true);
        assert_eq!(
            present.differing_component(&absent),
            Some("simulation extensions")
        );
        assert_eq!(saved_present, saved_absent);

        shp[33] = 5;
        install.write_mix("ra2md.mix", &filename, &shp);
        assert_eq!(read_content(true), (present, saved_present));
    }
}

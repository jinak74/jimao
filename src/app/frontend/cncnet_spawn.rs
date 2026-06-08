use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail, ensure};

use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::skirmish_colors::{FIRST_EXTRA_PRIORITY, MAX_EXTRA_COLORS, OBSERVER_PRIORITY};
use crate::sim::game_options::is_selectable_game_speed;
use crate::skirmish_launch::{
    AiDifficulty, LaunchCountry, LaunchHumanRole, LaunchStartPosition, LaunchTeam,
    NETWORK_PLAYER_SLOT_COUNT, SKIRMISH_MAX_SLOT_COUNT, SKIRMISH_PLAYER_SLOT_COUNT, SkirmishAiSlot,
    SkirmishHumanSlot, SkirmishLaunchMode, SkirmishLaunchOptions, SkirmishLaunchSession,
    SkirmishLocalSlot,
};
use crate::skirmish_modes::{ModeStartEffect, SkirmishGameMode, mode_by_id};

#[derive(Debug)]
pub(crate) struct SpawnRequest {
    pub(crate) game: SpawnGame,
    pub(crate) game_speed: i32,
    pub(crate) seed: Option<u32>,

    pub(crate) expected: SpawnExpectations,

    pub(crate) ares_setting: Option<crate::util::ares_launch::AresSetting>,

    text: String,
}

type ModeRow<'a> = &'a dyn Fn(i32) -> Option<SkirmishLaunchMode>;

fn spawn_mode(settings: &IniSection, row: ModeRow<'_>) -> Result<SkirmishLaunchMode> {
    let id = integer(settings, "GameMode", crate::skirmish_launch::BATTLE_MODE_ID)?;
    row(id).with_context(|| format!("GameMode={id} has no MPModesMD.ini row"))
}

fn validate_mode_teams(mode: &SkirmishLaunchMode, teams: &[LaunchTeam]) -> Result<()> {
    if !mode.allies_allowed {
        ensure!(
            teams.iter().all(|team| *team == LaunchTeam::None),
            "GameMode={} does not allow teams",
            mode.id
        );
    }
    if mode.must_ally {
        ensure!(
            !teams.contains(&LaunchTeam::None),
            "GameMode={} requires every house on a team",
            mode.id
        );
    }
    Ok(())
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct SpawnExpectations {
    pub(crate) version: Option<String>,

    pub(crate) rules_digest: Option<String>,

    pub(crate) map_digest: Option<String>,
}

impl SpawnExpectations {
    fn parse(settings: &IniSection) -> Result<Self> {
        let digest = |key: &str| -> Result<Option<String>> {
            if !settings.is_present(key) {
                return Ok(None);
            }
            let value = text(settings, key)?.to_ascii_lowercase();
            ensure!(
                value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit()),
                "[Settings] {key} must be 64 hexadecimal digits"
            );
            Ok(Some(value))
        };
        Ok(Self {
            version: settings
                .is_present("ExpectedVersion")
                .then(|| text(settings, "ExpectedVersion"))
                .transpose()?,
            rules_digest: digest("ExpectedRulesDigest")?,
            map_digest: digest("ExpectedMapDigest")?,
        })
    }

    pub(crate) fn mismatch(
        &self,
        version: &str,
        rules_digest: impl FnOnce() -> Result<String>,
        map_digest: impl FnOnce() -> Result<String>,
    ) -> Result<()> {
        if let Some(expected) = &self.version {
            ensure!(
                expected == version,
                "ExpectedVersion {expected:?} does not match this build's version {version:?}"
            );
        }
        if let Some(expected) = &self.rules_digest {
            let actual = rules_digest()?;
            if *expected != actual {
                return Err(RulesMismatch {
                    message: format!(
                        "ExpectedRulesDigest {expected} does not match the local rules digest {actual}"
                    ),
                    parts: None,
                }
                .into());
            }
        }
        if let Some(expected) = &self.map_digest {
            let actual = map_digest()?;
            ensure!(
                *expected == actual,
                "ExpectedMapDigest {expected} does not match the client map's SHA-256 {actual}"
            );
        }
        Ok(())
    }
}

#[derive(Debug)]
pub(crate) struct RulesMismatch {
    message: String,

    pub(crate) parts: Option<crate::app::rules_parts::RulesParts>,
}

impl std::fmt::Display for RulesMismatch {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for RulesMismatch {}

#[derive(Debug)]
pub(crate) enum SpawnGame {
    Skirmish(Box<SkirmishLaunchSession>),
    Campaign(CampaignSpawn),
}

#[derive(Debug)]
pub(crate) struct CampaignSpawn {
    pub(crate) scenario: String,
    pub(crate) scenario_directory: Option<PathBuf>,

    pub(crate) campaign_id: i32,
    pub(crate) side: u8,

    pub(crate) difficulty: i32,
    pub(crate) build_off_ally: bool,
}

impl CampaignSpawn {

    pub(crate) fn prepare_startup(
        self,
        catalog: &crate::rules::campaigns::CampaignRegistry,
        game_speed: i32,
        clock: &mut impl crate::app::match_bootstrap::MatchSeedClock,
    ) -> Result<crate::app::match_bootstrap::PreparedCampaignStartup> {
        anyhow::ensure!(
            self.scenario.is_empty() || crate::map::source::is_logical_name(&self.scenario),
            "campaign Scenario {:?} is not a map name",
            self.scenario
        );

        let listed = if catalog.is_client_catalog() {
            let requested = self.scenario.replace('\\', "/");
            let found = catalog
                .iter()
                .enumerate()
                .find(|(_, entry)| entry.scenario().eq_ignore_ascii_case(&requested));
            anyhow::ensure!(
                found.is_some() || !requested.contains('/') || self.scenario_directory.is_some(),
                "Campaign Scenario {:?} has no launch directory",
                self.scenario
            );
            found
        } else {
            None
        };
        let (campaign_index, scenario, directory) = if let Some((index, entry)) = listed {
            anyhow::ensure!(
                entry.enabled(),
                "Launcher mission {} is disabled",
                entry.id()
            );
            (index, None, None)
        } else {

            (0, Some(self.scenario.as_str()), self.scenario_directory)
        };
        crate::app::match_bootstrap::prepare_campaign_startup_at_index(
            catalog,
            campaign_index,
            self.difficulty,
            scenario,
            Some(crate::app::match_bootstrap::CampaignLaunchOptions {
                game_speed,
                build_off_ally: self.build_off_ally,
                scenario_directory: directory,
            }),
            clock,
        )
        .with_context(|| {
            format!(
                "campaign record {campaign_index} unavailable for Scenario {:?}",
                self.scenario
            )
        })
    }
}

impl SpawnRequest {
    pub(crate) fn read(path: &Path) -> Result<Self> {

        let text = crate::util::file_system::read_to_string(path)
            .with_context(|| format!("cannot read CnCNet launch file {}", path.display()))?;
        let mut request = Self::parse(&text)
            .with_context(|| format!("invalid CnCNet launch file {}", path.display()))?;

        let absolute = if path.is_absolute() || cfg!(target_os = "unknown") && path.has_root() {
            path.to_owned()
        } else {
            std::path::absolute(path)?
        };
        let directory = absolute.parent().context("launch file has no directory")?;
        match &mut request.game {
            SpawnGame::Skirmish(session) => resolve_client_map(directory, session)?,
            SpawnGame::Campaign(campaign) => {

                campaign.scenario_directory = Some(directory.to_owned());
            }
        }
        Ok(request)
    }

    pub(crate) fn parse(text: &str) -> Result<Self> {
        Self::parse_with_modes(text, &|_| {
            SkirmishLaunchMode::stock(crate::skirmish_launch::BATTLE_MODE_ID)
        })
    }

    pub(crate) fn admit_loaded_modes(self, modes: &[SkirmishGameMode]) -> Result<Self> {
        let SpawnGame::Skirmish(admitted) = &self.game else {
            return Ok(self);
        };
        let mut request = Self::parse_with_modes(&self.text, &|id| {
            if modes.is_empty() {
                SkirmishLaunchMode::stock(id)
            } else {
                mode_by_id(modes, id).map(SkirmishLaunchMode::from_game_mode)
            }
        })?;
        if let SpawnGame::Skirmish(session) = &mut request.game {
            session.selected_map_file = admitted.selected_map_file.clone();
        }
        Ok(request)
    }

    pub(crate) fn check_country_limits(&self, ares: bool) -> Result<()> {
        let session = match &self.game {
            SpawnGame::Skirmish(session) => &**session,
            SpawnGame::Campaign(campaign) => {
                let max = max_campaign_side(ares);
                ensure!(
                    i32::from(campaign.side) <= max,
                    "[Settings] Side={} must be in 0..={max}: only an Ares game reads more; \
                     select a mod that ships ares.mix, or set Ares to On",
                    campaign.side
                );
                return Ok(());
            }
        };
        let max = max_spawn_country_index(ares);

        let countries = session
            .humans_with_house_leaders()
            .filter(|(index, human, leader)| index == leader && !human.is_observer())
            .map(|(_, human, _)| human.slot.country)
            .chain(session.opponents.iter().map(|opponent| opponent.country));
        for country in countries {
            ensure!(
                i32::from(country.raw_index()) <= max,
                "Country {} must be in 0..={max}: only an Ares game reads more; \
                 select a mod that ships ares.mix, or set Ares to On",
                country.raw_index()
            );
        }
        Ok(())
    }

    fn parse_with_modes(text: &str, offline_row: ModeRow<'_>) -> Result<Self> {
        let ini = IniFile::from_str(text.trim_start_matches('\u{feff}'));
        let settings = ini
            .section("Settings")
            .context("missing [Settings] section")?;
        ensure!(
            !boolean(settings, "Ra2Mode", false)?,
            "Ra2Mode is unsupported; select a Yuri's Revenge mission"
        );
        ensure!(
            !boolean(settings, "ForceMultiplayer", false)?
                && integer(settings, "PlayerCount", 1)? == 1
                && ini.section("Relay").is_none(),
            "{}",
            crate::i18n::tr("JIM:JolStartFromMenu"),
        );
        ensure!(
            !boolean(settings, "IsSpectator", false)?,
            "spectator launches are unsupported"
        );
        ensure!(
            !boolean(settings, "LoadSaveGame", false)?,
            "CnCNet/native saved games are unsupported"
        );
        ensure!(
            !boolean(settings, "ReadMissionSection", false)?,
            "custom [GameMissionConfig] metadata is unsupported"
        );
        for index in 1..NETWORK_PLAYER_SLOT_COUNT {
            ensure!(
                ini.section(&format!("Other{index}")).is_none(),
                "[Other{index}] requests an additional human player"
            );
        }

        let game_speed = integer(settings, "GameSpeed", 0)?;
        ensure!(
            u8::try_from(game_speed).is_ok_and(is_selectable_game_speed),
            "GameSpeed={game_speed} is not a selectable game speed"
        );
        let seed = settings
            .is_present("Seed")
            .then(|| integer(settings, "Seed", 0))
            .transpose()?
            .map(|seed| seed as u32);

        let expected = SpawnExpectations::parse(settings)?;
        let scenario = settings.read_string("Scenario", "spawnmap.ini", 260);
        ensure!(
            !scenario.is_empty(),
            "[Settings] Scenario must not be empty"
        );
        let game = if boolean(settings, "IsSinglePlayer", false)? {
            ensure!(
                expected.rules_digest.is_none() && expected.map_digest.is_none(),
                "ExpectedRulesDigest and ExpectedMapDigest apply to Battle launches only"
            );
            let difficulty = ranged(settings, "DifficultyModeHuman", 1, 0, 2)?;
            let computer = ranged(settings, "DifficultyModeComputer", 1, 0, 2)?;
            ensure!(
                computer == 2 - difficulty,
                "independent campaign human/computer difficulties are unsupported (expected computer {})",
                2 - difficulty
            );
            SpawnGame::Campaign(CampaignSpawn {
                scenario,
                scenario_directory: None,
                campaign_id: integer(settings, "CampaignID", -1)?,

                side: ranged(settings, "Side", 0, 0, max_campaign_side(true))? as u8,
                difficulty,
                build_off_ally: boolean(settings, "BuildOffAlly", false)?,
            })
        } else {
            SpawnGame::Skirmish(Box::new(skirmish(
                &ini,
                settings,
                scenario,
                game_speed,
                &|id| {
                    offline_row(id).or_else(|| offline_row(crate::skirmish_launch::BATTLE_MODE_ID))
                },
            )?))
        };
        let ares_setting = settings.is_present("Ares").then(|| {
            let text = settings.read_string("Ares", "", 32);
            crate::util::ares_launch::AresSetting::parse(&text).unwrap_or_else(|| {
                log::warn!(
                    "[Settings] Ares={text:?} is not Auto, On or Off; this launch plays Auto"
                );
                Default::default()
            })
        });
        Ok(Self {
            game,
            game_speed,
            seed,
            expected,
            ares_setting,
            text: text.to_owned(),
        })
    }
}

fn resolve_client_map(directory: &Path, session: &mut SkirmishLaunchSession) -> Result<()> {

    let scenario = directory.join(
        session
            .selected_map_file
            .as_deref()
            .expect("parsed scenario"),
    );
    ensure!(
        crate::util::file_system::is_file(&scenario),
        "client map not found: {}",
        scenario.display()
    );
    session.selected_map_file = Some(
        scenario
            .to_str()
            .context("client map path is not UTF-8")?
            .to_owned(),
    );
    Ok(())
}

fn skirmish(
    ini: &IniFile,
    settings: &IniSection,
    scenario: String,
    game_speed: i32,
    mode_row: ModeRow<'_>,
) -> Result<SkirmishLaunchSession> {
    let mode = spawn_mode(settings, mode_row)?;

    ensure!(
        !boolean(settings, "SpecialHouseIsAlly", true)?,
        "SpecialHouseIsAlly=Yes is unsupported; use the JIM client profile"
    );
    let house_limit = SKIRMISH_MAX_SLOT_COUNT;
    let ai_count = ranged(
        settings,
        "AIPlayers",
        0,
        0,
        (house_limit - 1) as i32,
    )? as usize;
    let handicaps = ini.section_or_empty("HouseHandicaps");
    let mut active = vec![0];
    let mut rows = vec![0];
    let mut held_starts = [None; SKIRMISH_MAX_SLOT_COUNT];
    ensure!(!spectator(ini, 0)?, "Multi1 is a spectator");
    validate_house_extensions(ini, 0)?;
    ensure!(
        integer(handicaps, "Multi1", -1)? == -1,
        "[HouseHandicaps] Multi1 conflicts with a human player"
    );
    let mut human = SkirmishHumanSlot {
        raw_slot_index: Some(0),
        name: settings.read_string("Name", "Player", 512),
        slot: SkirmishLocalSlot {
            country: country(settings, "Side")?,
            country_random: false,
            color_index: color(settings, "Color")?,
            color_random: false,
            start_position: start(
                ini,
                0,
                house_limit,
                StartHolder::Human { shares: mode.class.policy().shared_start_positions },
                &mut held_starts,
            )?,
            team: LaunchTeam::None,
        },
        role: LaunchHumanRole::from_observer(false),
    };

    let mut opponents = Vec::new();
    for raw_slot in 1..house_limit {
        let key = format!("Multi{}", raw_slot + 1);
        let difficulty = integer(handicaps, &key, -1)?;
        ensure!(
            (-1..=2).contains(&difficulty),
            "[HouseHandicaps] {key} must be -1 or 0..2"
        );
        if difficulty < 0 {
            ensure!(
                !ini.section_or_empty("HouseCountries").is_present(&key)
                    && !ini.section_or_empty("HouseColors").is_present(&key),
                "{key} has AI options but no active HouseHandicaps entry"
            );
            continue;
        }
        ensure!(!spectator(ini, raw_slot)?, "{key} is a spectator");
        validate_house_extensions(ini, raw_slot)?;
        let color_index = color(ini.section_or_empty("HouseColors"), &key)?;
        active.push(raw_slot);
        rows.push(raw_slot as u8);
        opponents.push(SkirmishAiSlot {
            raw_slot_index: raw_slot as u8,
            country: country(ini.section_or_empty("HouseCountries"), &key)?,
            country_random: false,
            color_index,
            color_random: false,
            start_position: start(
                ini,
                raw_slot,
                house_limit,
                StartHolder::Ai,
                &mut held_starts,
            )?,
            team: LaunchTeam::None,
            difficulty: match difficulty {
                0 => AiDifficulty::Hard,
                1 => AiDifficulty::Normal,
                2 => AiDifficulty::Easy,
                _ => unreachable!("active AI difficulty was validated"),
            },
        });
    }
    ensure!(
        opponents.len() == ai_count,
        "AIPlayers={ai_count} does not match {} active HouseHandicaps entries",
        opponents.len()
    );

    let teams = teams(ini, &active, &rows, house_limit)?;
    human.slot.team = teams[0];
    for (opponent, team) in opponents.iter_mut().zip(&teams[1..]) {
        opponent.team = *team;
    }

    ensure!(
        ai_count == 0
            || mode.class.policy().lists_in_skirmish
            || mode.class.uses_cooperative_setup(),
        "GameMode={} cannot include AI players",
        mode.id
    );

    if let Some(limit) = mode.class.policy().setup_player_limit {
        ensure!(limit >= 1, "GameMode={} admits {limit} human players", mode.id);
    }
    let options = SkirmishLaunchOptions {
        starting_credits: ranged(settings, "Credits", 10000, 0, i32::MAX)?,
        unit_count: ranged(settings, "UnitCount", 0, 0, i32::MAX)?,
        tech_level: ranged(settings, "TechLevel", 10, 0, 10)?,
        game_speed,
        default_ai_difficulty: ranged(settings, "AIDifficulty", 1, 0, 2)?,
        short_game: boolean(settings, "ShortGame", false)?,
        bases: boolean(settings, "Bases", true)?,
        bridges_destroyable: boolean(settings, "BridgeDestroy", true)?,
        super_weapons: boolean(settings, "Superweapons", true)?,
        build_off_ally: boolean(settings, "BuildOffAlly", false)?,
        crates: boolean(settings, "Crates", false)?,
        mcv_redeploy: boolean(settings, "MCVRedeploy", true)?,
        fog_of_war: boolean(settings, "FogOfWar", false)?,

        shroud: true,
        tiberium_grows: true,
        multi_engineer: boolean(settings, "MultiEngineer", false)?,
        harvester_truce: boolean(settings, "HarvesterTruce", false)?,

        no_harvester_auto_attack: false,
        ally_change_allowed: boolean(settings, "AlliesAllowed", false)?,
        bans: Default::default(),
        teams: None,
        auto_balance: false,
        queue: Vec::new(),
        host_rules: Default::default(),
    };
    let mut session = SkirmishLaunchSession::from_rows(
        mode,
        Some(scenario),
        vec![human],
        0,
        opponents,
        options,
    );

    let houses: Vec<_> = session
        .humans_with_house_leaders()
        .filter(|(index, human, leader)| index == leader && !human.is_observer())
        .map(|(_, human, _)| &human.slot)
        .collect();

    let colors: Vec<_> = houses
        .iter()
        .map(|slot| slot.color_index)
        .chain(
            session
                .opponents
                .iter()
                .map(|opponent| opponent.color_index),
        )
        .collect();
    if colors.len() <= SKIRMISH_PLAYER_SLOT_COUNT {
        let mut used = [false; COLOR_SLOTS];
        for &index in &colors {
            ensure!(
                !std::mem::replace(&mut used[usize::from(index)], true),
                "duplicate player color {index}"
            );
        }
    }
    let playing_teams: Vec<_> = houses
        .iter()
        .map(|slot| slot.team)
        .chain(session.opponents.iter().map(|opponent| opponent.team))
        .collect();
    validate_mode_teams(&session.mode, &playing_teams)?;

    let roles: Vec<_> = session
        .humans
        .iter()
        .map(|human| human.role.native_value())
        .collect();
    match session
        .mode
        .class
        .validate_setup_start(session.options.bases, &roles)
    {
        Ok(ModeStartEffect::FreeForAllSourceRoles) => {
            for (source, role) in session.free_for_all_source_roles() {
                session.humans[source].role = role;
            }
        }

        Ok(ModeStartEffect::None | ModeStartEffect::CooperativePartners) => {}
        Err(_) => bail!(
            "GameMode={} cannot start with these settings",
            session.mode.id
        ),
    }
    ensure!(!session.all_allied(), "every house is on one team");
    Ok(session)
}

pub(crate) const fn max_spawn_country_index(ares: bool) -> i32 {

    if ares { u16::MAX as i32 } else { 9 }
}

const fn max_campaign_side(ares: bool) -> i32 {
    if ares { u8::MAX as i32 } else { 1 }
}

pub(crate) const fn max_spawn_color_index() -> i32 {
    if crate::rules::PHOBOS_ENABLED {
        255
    } else {
        FIRST_EXTRA_PRIORITY as i32 + MAX_EXTRA_COLORS as i32 - 1
    }
}

fn country(section: &IniSection, key: &str) -> Result<LaunchCountry> {

    let index = ranged(section, key, -1, 0, max_spawn_country_index(true))?;
    Ok(LaunchCountry::from_country_index(index as u32))
}

const COLOR_SLOTS: usize = 256;

fn color(section: &IniSection, key: &str) -> Result<u8> {

    let priority = ranged(section, key, -1, 0, max_spawn_color_index())?;
    ensure!(
        crate::rules::PHOBOS_ENABLED || priority != i32::from(OBSERVER_PRIORITY),
        "{key}={priority} is the observer's colour, not a player's"
    );
    Ok(priority as u8)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StartHolder {
    Human { shares: bool },
    Ai,
}

fn start(
    ini: &IniFile,
    raw_slot: usize,
    house_limit: usize,
    holder: StartHolder,
    held: &mut [Option<StartHolder>; SKIRMISH_MAX_SLOT_COUNT],
) -> Result<LaunchStartPosition> {
    let key = format!("Multi{}", raw_slot + 1);
    let value = ranged(
        ini.section_or_empty("SpawnLocations"),
        &key,
        -2,
        -2,
        house_limit as i32 - 1,
    )?;
    if value < 0 {
        return Ok(LaunchStartPosition::Auto);
    }
    let entry = &mut held[value as usize];
    match (*entry, holder) {
        (None, _) => *entry = Some(holder),
        (Some(StartHolder::Human { .. }), StartHolder::Human { shares: true }) => {}
        _ => bail!("duplicate starting waypoint {value}"),
    }
    Ok(LaunchStartPosition::Position(value as u8))
}

fn spectator(ini: &IniFile, raw_slot: usize) -> Result<bool> {
    boolean(
        ini.section_or_empty("IsSpectator"),
        &format!("Multi{}", raw_slot + 1),
        false,
    )
}

fn validate_house_extensions(ini: &IniFile, raw_slot: usize) -> Result<()> {
    let key = format!("Multi{}", raw_slot + 1);
    ensure!(
        integer(ini.section_or_empty("HandicapDifficulty"), &key, -1)? == -1,
        "per-house HandicapDifficulty is unsupported ({key})"
    );
    ensure!(
        ini.section_or_empty("CreditsFactor").read_double(&key, 1.0) == 1.0,
        "per-house CreditsFactor is unsupported ({key})"
    );
    Ok(())
}

fn teams(
    ini: &IniFile,
    active: &[usize],
    rows: &[u8],
    house_limit: usize,
) -> Result<Vec<LaunchTeam>> {
    const KEYS: [&str; 8] = [
        "HouseAllyOne",
        "HouseAllyTwo",
        "HouseAllyThree",
        "HouseAllyFour",
        "HouseAllyFive",
        "HouseAllySix",
        "HouseAllySeven",
        "HouseAllyEight",
    ];
    let legacy = (0..house_limit).any(|slot| {
        ini.section(&format!("Multi{}_Alliances", slot + 1))
            .is_some()
    });
    if let Some(section) = ini.section("HouseTeams") {

        ensure!(
            !legacy,
            "[HouseTeams] cannot be combined with [MultiN_Alliances]"
        );
        for slot in 0..house_limit {
            let key = format!("Multi{}", slot + 1);
            ensure!(
                active.contains(&slot) || !section.is_present(&key),
                "[HouseTeams] {key} names an inactive house"
            );
        }
        return active
            .iter()
            .map(|slot| {
                let key = format!("Multi{}", slot + 1);
                Ok(if section.is_present(&key) {
                    let last = house_limit as i32 - 1;
                    LaunchTeam::Team(ranged(section, &key, -1, 0, last)? as u8)
                } else {
                    LaunchTeam::None
                })
            })
            .collect();
    }

    for slot in SKIRMISH_PLAYER_SLOT_COUNT..house_limit {
        ensure!(
            ini.section(&format!("Multi{}_Alliances", slot + 1))
                .is_none(),
            "[Multi{}_Alliances] is beyond the eight legacy houses; use [HouseTeams]",
            slot + 1
        );
    }
    let mut allies = vec![[false; SKIRMISH_MAX_SLOT_COUNT]; house_limit];
    for raw_slot in 0..house_limit {
        allies[raw_slot][raw_slot] = true;
    }
    for raw_slot in 0..SKIRMISH_PLAYER_SLOT_COUNT {
        let section = ini.section_or_empty(&format!("Multi{}_Alliances", raw_slot + 1));
        for key in KEYS {
            let target = ranged(section, key, -1, -1, 7)?;
            if target < 0 {
                continue;
            }
            ensure!(
                active.contains(&raw_slot) && active.contains(&(target as usize)),
                "alliance references an inactive house"
            );
            allies[raw_slot][target as usize] = true;
        }
    }

    for &left in active {
        for &right in active {
            ensure!(
                allies[left][right] == allies[right][left],
                "asymmetric alliances are unsupported"
            );
            if allies[left][right] {
                ensure!(
                    active
                        .iter()
                        .all(|&third| allies[left][third] == allies[right][third]),
                    "overlapping non-team alliances are unsupported"
                );
            }
        }
    }
    Ok(active
        .iter()
        .map(|&slot| {
            if active.iter().filter(|&&other| allies[slot][other]).count() > 1 {
                LaunchTeam::Team(
                    active
                        .iter()
                        .zip(rows)
                        .filter(|&(&other, _)| allies[slot][other])
                        .map(|(_, &row)| row)
                        .min()
                        .expect("self ally"),
                )
            } else {
                LaunchTeam::None
            }
        })
        .collect())
}

fn text(section: &IniSection, key: &str) -> Result<String> {
    const LIMIT: usize = 4096;
    let value = section.read_string(key, "", LIMIT + 2);
    ensure!(!value.is_empty(), "[{}] {key} is required", section.name);
    ensure!(value.len() <= LIMIT, "[{}] {key} is too long", section.name);
    Ok(value)
}

fn boolean(section: &IniSection, key: &str, default: bool) -> Result<bool> {
    if !section.is_present(key) {
        return Ok(default);
    }
    section
        .read_bool_value(key)
        .with_context(|| format!("[{}] {key} is not a boolean", section.name))
}

fn ranged(section: &IniSection, key: &str, default: i32, min: i32, max: i32) -> Result<i32> {
    let value = integer(section, key, default)?;
    ensure!(
        (min..=max).contains(&value),
        "[{}] {key}={value} must be in {min}..={max}",
        section.name
    );
    Ok(value)
}

fn integer(section: &IniSection, key: &str, default: i32) -> Result<i32> {

    if section.is_present(key)
        && !section.read_string_with(key, 512, false, |_, text| {
            let (digits, radix, maximum) = if let Some(hex) = text.strip_prefix('$') {
                (hex, 16u32, u32::MAX)
            } else if let Some(hex) = text.strip_suffix(['h', 'H']) {
                (hex, 16u32, u32::MAX)
            } else {
                let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
                let maximum = if text.starts_with('-') {
                    0x8000_0000
                } else {
                    0x7fff_ffff
                };
                (digits, 10u32, maximum)
            };

            !digits.is_empty()
                && digits
                    .bytes()
                    .try_fold(0u32, |total, byte| {
                        let digit = (byte as char).to_digit(radix)?;
                        total
                            .checked_mul(radix)?
                            .checked_add(digit)
                            .filter(|value| *value <= maximum)
                    })
                    .is_some()
        })
    {
        bail!("[{}] {key} is not an integer", section.name);
    }
    Ok(section.read_int(key, default))
}

#[cfg(all(test, tests_app_frontend))]
#[path = "cncnet_spawn_tests.rs"]
mod tests;

#[cfg(all(test, tests_app_frontend))]
#[path = "cncnet_campaign_spawn_tests.rs"]
mod campaign_tests;

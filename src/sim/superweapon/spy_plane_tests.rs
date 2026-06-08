use super::chronosphere_tests::{charge_super, click, retail_rules_binding, step, world_with};
use crate::map::playfield::PlayfieldBounds;
use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::ruleset::RuleSet;
use crate::rules::sound_ini::SoundRegistry;
use crate::sim::combat::TargetKind;
use crate::sim::components::NavTargetRef;
use crate::sim::intern::InternedId;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};
use crate::sim::world::aircraft_house_waypoint_edge;
use crate::sim::world::edge_cell::{Edge, find_paradrop_edge_cell};
use crate::sim::world::{FrameEffects, PlacementEvidence, SimSoundEvent, Simulation};
use crate::util::fixed_math::SimFixed;
use serde_json::{Value, json};

const SPY_PLANE: &str = "SpyPlaneSpecial";
const TARGET: (u16, u16) = (40, 40);
const FLY: &str = "{4A582746-9839-11D1-B709-00A024DDAFD1}";

pub(super) fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

pub(super) fn flag(row: &Value, key: &str) -> bool {
    row[key].as_bool().unwrap()
}

pub(super) fn events<'a>(row: &'a Value, name: &'a str) -> impl Iterator<Item = &'a Value> + 'a {
    row["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(move |event| event[0] == name)
}

struct Keys {

    planes: usize,

    known: bool,

    range: i32,
    damage: i32,

    camera: bool,
    frames: i32,
}

impl Default for Keys {
    fn default() -> Self {
        Self {
            planes: 1,
            known: true,
            range: 5120,
            damage: 6,
            camera: true,
            frames: 12,
        }
    }
}

fn rules(keys: &Keys) -> RuleSet {
    let infantry = vec!["E1"; keys.planes].join(",");
    let counts = vec!["1"; keys.planes].join(",");
    let aircraft = if keys.known { "0=SPYP\n" } else { "" };
    let camera = if keys.camera {
        "SpyPlaneCamera=SpyPlaneSnapshot\n"
    } else {
        ""
    };
    let ini = IniFile::from_str(&format!(
        "[General]\nAllyParaDropInf={infantry}\nAllyParaDropNum={counts}\nFlightLevel=1500\n\
         [AudioVisual]\n{camera}SpyPlaneCameraFrames={frames}\n\
         [InfantryTypes]\n0=E1\n[VehicleTypes]\n[AircraftTypes]\n{aircraft}[BuildingTypes]\n\
         [SuperWeaponTypes]\n0={SPY_PLANE}\n[{SPY_PLANE}]\nType=SpyPlane\n[E1]\nStrength=125\n\
         [SPYP]\nStrength=200\nSpeed=15\nROT=2\nFlyBy=yes\nLandable=no\nSelectable=no\n\
         Sight=0\nPrimary=SpyCameraWeapon\nLocomotor={FLY}\n\
         [SpyCameraWeapon]\nDamage={damage}\nRange={range}\nROF=10\n",
        frames = keys.frames,
        damage = keys.damage,
        range = f64::from(keys.range) / 256.0,
    ));
    let mut rules = RuleSet::from_ini(&ini).unwrap();
    rules.bind_type_sound_references(&ini, &sounds("[SoundList]\n0=SpyPlaneSnapshot\n"));
    rules
}

fn sounds(ini: &str) -> SoundRegistry {
    SoundRegistry::from_ini(&IniFile::from_str(ini))
}

fn retail_rules() -> Option<RuleSet> {
    let mut rules = retail_rules_binding(&[])?;
    let (rules_ini, _) = crate::rules::retail_ini_fixture::retail_rules_and_art()?;
    let soundmd = crate::rules::retail_ini_fixture::retail_ini("soundmd.ini")?;
    rules.bind_type_sound_references(&rules_ini, &SoundRegistry::from_ini(&soundmd));
    Some(rules)
}

pub(super) fn world(rules: RuleSet) -> (RuleSet, Simulation, InternedId) {
    let (rules, mut sim, americans) = world_with(rules, 64, &[]);
    sim.set_playfield_bounds_for_test(Some(PlayfieldBounds::from_raw_local_size(
        32,
        32,
        [2, 4, 28, 22],
    )));
    sim.set_playfield_size_height_for_test(Some(32));
    sim.fog.set_width_for_test(64);
    sim.fog.set_height_for_test(64);
    (rules, sim, americans)
}

fn spy_planes(sim: &Simulation) -> Vec<u64> {
    sim.substrate
        .entities
        .values()
        .filter(|entity| {
            sim.interner.resolve(entity.type_ref()) == "SPYP" && !entity.death.is_dying()
        })
        .map(|entity| entity.stable_id())
        .collect()
}

fn camera_sounds(rules: &RuleSet, sim: &Simulation) -> usize {
    sim.sound_events
        .iter()
        .filter(|event| {
            matches!(event, SimSoundEvent::VocAt { sound_id, .. }
                if sound_id.name_in(rules).eq_ignore_ascii_case("SpyPlaneSnapshot"))
        })
        .count()
}

pub(super) fn edge(event: &Value) -> Edge {
    Edge::from_index(u8::try_from(int(&event[1])).unwrap()).unwrap()
}

pub(super) fn expected_pick(sim: &Simulation, edge: Edge, draws: usize) -> (u16, u16) {
    let mut rng = sim.scenario_rng.clone();
    for _ in 0..draws {
        rng.next_u32();
    }
    find_paradrop_edge_cell(
        sim.playfield_bounds(),
        sim.resolved_terrain.as_ref(),
        edge,
        &mut rng,
    )
    .unwrap()
}

const PLANE_TARGET: (u16, u16) = (10, 40);

const NAV_CELL: (u16, u16) = (20, 20);

fn mission_plane(sim: &mut Simulation, rules: &RuleSet, row: &Value) -> u64 {
    let distance = int(&row["distance"]);
    let y = i32::from(PLANE_TARGET.1) * 256 + 128;

    let id = sim
        .with_object_placement_scope(|sim| {
            sim.construct_object_limbo_at_height(
                "SPYP",
                "Americans",
                0,
                0,
                0,
                0,
                rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
        })
        .unwrap();
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .seldom
        .mission_only
        .mark();
    sim.with_object_placement_scope(|sim| {
        sim.reveal_constructed_object_at_height(
            id,
            PLANE_TARGET.0,
            PLANE_TARGET.1,
            0,
            0,
            PlacementEvidence::MarkSucceeded,
            rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
    })
    .unwrap();

    if flag(row, "nav_com") {
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::cell(NAV_CELL.0, NAV_CELL.1)));
    }
    let mission = if row["mission"] == "approach" {
        MissionType::SpyplaneApproach
    } else {
        MissionType::SpyplaneOverfly
    };
    let target = TargetKind::Cell(PLANE_TARGET.0, PLANE_TARGET.1);
    let mut placed = false;
    'search: for dy in 0..64 {
        for dx in (distance - 4).max(0)..distance + 8 {
            let x = i32::from(PLANE_TARGET.0) * 256 + 128 + dx;
            let y = y + dy;
            let plane = sim.substrate.entities.get_mut(id).unwrap();
            plane.position.set_rx_for_test((x / 256) as u16);
            plane.position.set_ry_for_test((y / 256) as u16);
            plane
                .position
                .set_sub_x_for_test(SimFixed::from_num(x % 256));
            plane
                .position
                .set_sub_y_for_test(SimFixed::from_num(y % 256));
            plane.position.set_exact_z_leptons_for_test(Some(1500));
            let entities = &sim.substrate.entities;
            let plane = entities.get(id).unwrap();
            if crate::sim::combat::object_distance_to(
                plane.stable_id(),
                &target,
                &sim.substrate.entities,
                &sim.terrain_objects,
                &sim.projectiles,
                sim.resolved_terrain.as_ref(),
            ) == Some(distance)
            {
                placed = true;
                break 'search;
            }
        }
    }
    assert!(placed, "no spot {distance} leptons out");
    let plane = sim.substrate.entities.get_mut(id).unwrap();
    plane.attack_target.set_for_test(
        flag(row, "target").then(|| TargetKind::Cell(PLANE_TARGET.0, PLANE_TARGET.1)),
    );
    if !flag(row, "nav_com") {
        plane.navigation.set_nav_com_for_test(None);
    }
    plane.set_in_playfield(flag(row, "in_playfield"));
    plane.mission.apply_test_fixture(MissionTestFixture {
        current: MissionId::from_known(mission),
        suspended: MissionId::NONE,
        queued: MissionId::NONE,
        movement_bypass_latch: 0,
        handler_state: 0,
        mission_start_frame: 0,
        ai_counter: 0,
        dispatch_timer: MissionDispatchTimer::at_frame(0),
    });
    id
}

#[test]
fn retail_spy_plane_camera_finishes_its_ground_edge_frames() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let (rules, mut sim, americans) = world(rules);
    sim.session.set_current_house_for_test(Some(americans));
    charge_super(&mut sim, americans, SPY_PLANE);
    click(&mut sim, &rules, americans, SPY_PLANE, TARGET);
    let [plane] = spy_planes(&sim)[..] else {
        panic!("one stock Spy Plane");
    };

    for _ in 0..3000 {
        sim.sound_events.clear_for_test();
        step(&mut sim, &rules);
        if camera_sounds(&rules, &sim) == 0 {
            continue;
        }
        let source = sim.fog.source_sight(plane, americans).unwrap();
        assert!(source.latched, "the first camera survives this Foot visit");
        assert_eq!(source.radius, 6, "stock camera Damage, not SPYP Sight=0");
        let center = crate::sim::vision::sight_border_cells(source.origin, 9, 0)[0];
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(
            sim.resolved_terrain.as_ref().unwrap(),
        );
        assert_eq!(
            sim.fog
                .map_cell_edge_frame(americans, center, false, Some(&cells)),
            -1,
            "all eight neighbors opened during this camera"
        );
        assert_eq!(
            sim.fog.by_owner_mut_for_test()[&americans]
                .map_cell_edge_cache_for_test(center)
                .0[0],
            -1,
            "4156D1 must replace the center's early RevealArea edge frame"
        );
        return;
    }
    panic!("the stock Spy Plane never took a camera snapshot");
}

#[test]
fn retail_enemy_spy_plane_refreshes_existing_player_ground_without_revealing() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let (rules, mut sim, player) = world(rules);
    sim.session.set_current_house_for_test(Some(player));
    let computer = sim.interner.get("Russians").unwrap();
    sim.houses
        .get_mut(&computer)
        .unwrap()
        .set_enemy_house_for_test(Some(player));
    sim.houses
        .get_mut(&player)
        .unwrap()
        .set_base_center_for_test(Some(TARGET));
    charge_super(&mut sim, computer, SPY_PLANE);
    super::ai_fire::try_fire(
        &mut sim,
        &rules,
        computer,
        None,
        &mut FrameEffects::default(),
    );
    let [plane] = spy_planes(&sim)[..] else {
        panic!("one computer Spy Plane");
    };

    let mut center = None;
    for _ in 0..3000 {
        sim.sound_events.clear_for_test();
        step(&mut sim, &rules);

        if camera_sounds(&rules, &sim) > 0 && sim.session.binary_frame() % 120 < 95 {
            let source = sim.fog.source_sight(plane, player).unwrap();
            assert_eq!(source.radius, 6);
            assert!(sim.fog.sight_admission(plane, player).is_none());
            center = Some(crate::sim::vision::sight_border_cells(source.origin, 9, 0)[0]);
            break;
        }
    }
    let center = center.expect("an Approach camera before the periodic sweep");
    assert!(!sim.fog.is_cell_revealed(player, center.0, center.1));
    let tank = sim
        .spawn_object("MTNK", "Russians", center.0, center.1, 0, &rules)
        .expect("a ground tank below the plane");
    sim.change_owner_with_rules(tank, player, &rules, None, &mut FrameEffects::default());
    assert!(sim.fog.is_cell_revealed(player, center.0, center.1));
    assert_eq!(
        sim.fog.by_owner_mut_for_test()[&player]
            .map_cell_edge_cache_for_test(center)
            .0[0],
        -2,
        "capture reveals the center before its neighbors"
    );

    for _ in 0..20 {
        sim.sound_events.clear_for_test();
        step(&mut sim, &rules);
        if camera_sounds(&rules, &sim) > 0 {
            assert!(sim.fog.sight_admission(plane, player).is_none());
            assert_eq!(
                sim.fog.by_owner_mut_for_test()[&player]
                    .map_cell_edge_cache_for_test(center)
                    .0[0],
                -1,
                "the enemy camera refreshes existing player ground frames"
            );
            assert!(!sim.fog.is_cell_revealed(player, TARGET.0, TARGET.1));
            return;
        }
    }
    panic!("the next Approach camera must run at the stock 16-frame interval");
}

#[test]
fn retail_spy_plane_photographs_the_target_and_leaves() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let (rules, mut sim, americans) = world(rules);
    let sw_type = charge_super(&mut sim, americans, SPY_PLANE);
    assert!(!sim.fog.is_cell_revealed(americans, TARGET.0, TARGET.1));

    click(&mut sim, &rules, americans, SPY_PLANE, TARGET);

    assert!(!sim.super_weapons[&americans][&sw_type].is_ready);
    let [plane] = spy_planes(&sim)[..] else {
        panic!("one plane");
    };
    let entity = sim.substrate.entities.get(plane).unwrap();
    assert_eq!(entity.owner(), americans);
    assert!(entity.is_mission_only());
    assert_eq!(
        entity.mission.current(),
        MissionId::from_known(MissionType::SpyplaneApproach)
    );
    assert_eq!(
        entity.attack_target.target(),
        Some(TargetKind::Cell(TARGET.0, TARGET.1))
    );
    assert_eq!(entity.position.rx() + entity.position.ry(), 36);

    let revealed = |sim: &Simulation| {
        (0..64u16)
            .flat_map(|x| (0..64u16).map(move |y| (x, y)))
            .filter(|&(x, y)| sim.fog.is_cell_revealed(americans, x, y))
            .count()
    };
    let mut frames = 0;
    let mut snapshots = 0;
    let mut overfly = None;
    let mut saw_body_counter_advance = false;
    while sim.substrate.entities.contains(plane) {
        sim.sound_events.clear_for_test();
        step(&mut sim, &rules);
        frames += 1;
        snapshots += camera_sounds(&rules, &sim);
        let current = sim.substrate.entities.get(plane).map(|entity| {
            saw_body_counter_advance |= entity.body_frame_counter.get() != 0;
            entity.mission.current()
        });
        if overfly.is_none() && current == Some(MissionId::from_known(MissionType::SpyplaneOverfly))
        {
            overfly = Some(revealed(&sim));
        }
        assert!(sim.projectiles.is_empty(), "the camera never fires");
        assert!(frames < 3000, "the plane never left");
    }
    let at_overfly = overfly.expect("no Overfly");
    assert!(
        saw_body_counter_advance,
        "Aircraft414DA3 reaches Foot4DA886: the flying SPYP body counter must advance"
    );
    assert!(snapshots > 0, "no snapshot");
    assert!(sim.fog.is_cell_revealed(americans, TARGET.0, TARGET.1));

    assert!(revealed(&sim) > at_overfly);
    assert!(!sim.fog.is_cell_revealed(americans, 60, 5));
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_spy_plane_drops_dummy_cells_and_picks_another_exit() {
    for (bad_nav, bad_target) in [(true, false), (false, true), (true, true)] {
        let Some(rules) = retail_rules() else {
            return;
        };
        let (rules, mut sim, americans) = world(rules);
        charge_super(&mut sim, americans, SPY_PLANE);
        click(&mut sim, &rules, americans, SPY_PLANE, TARGET);
        let [plane] = spy_planes(&sim)[..] else {
            panic!("one stock Spy Plane");
        };
        let mut approach_frames = 0;
        while sim.substrate.entities.get(plane).unwrap().mission.current()
            != MissionId::from_known(MissionType::SpyplaneOverfly)
        {
            step(&mut sim, &rules);
            approach_frames += 1;
            assert!(approach_frames < 3000, "Spy Plane must reach Overfly");
        }
        assert_eq!(
            sim.substrate
                .entities
                .get(plane)
                .unwrap()
                .mission_leaf
                .as_aircraft()
                .unwrap()
                .action_latch(),
            1,
            "Approach must latch the straight Overfly heading"
        );
        let dummy = (700, 700);
        assert_eq!(
            TargetKind::Cell(dummy.0, dummy.1)
                .cell_identity(sim.resolved_terrain.as_ref().unwrap()),
            Some(crate::map::cell_index::NativeCellIdentity::Dummy)
        );
        let nav = if bad_nav { dummy } else { TARGET };
        sim.assign_aircraft_destination(
            plane,
            Some(NavTargetRef::cell(nav.0, nav.1)),
            &rules,
            &mut FrameEffects::default(),
        );
        let target = if bad_target { dummy } else { TARGET };
        sim.assign_target_represented(
            plane,
            Some(TargetKind::Cell(target.0, target.1)),
            &rules,
            &mut FrameEffects::default(),
        )
        .unwrap();
        let now = sim.session.binary_frame();
        let entity = sim.substrate.entities.get_mut(plane).unwrap();

        entity.mission.write_dispatch_epilogue(now as i32, 100);

        step(&mut sim, &rules);
        let entity = sim.substrate.entities.get(plane).unwrap();
        assert_eq!(entity.navigation.nav_com(), None, "{bad_nav}/{bad_target}");
        assert_eq!(
            entity.attack_target.target(),
            None,
            "{bad_nav}/{bad_target}"
        );
        assert_eq!(
            entity.mission.current(),
            MissionId::from_known(MissionType::SpyplaneOverfly)
        );

        let mut expected_rng = sim.scenario_rng.clone();
        let edge = Edge::opposite_edge(aircraft_house_waypoint_edge(
            &sim.substrate.entities,
            &sim.houses,
            plane,
        ));
        let expected = find_paradrop_edge_cell(
            sim.playfield_bounds(),
            sim.resolved_terrain.as_ref(),
            edge,
            &mut expected_rng,
        )
        .unwrap();
        let now = sim.session.binary_frame();
        sim.substrate
            .entities
            .get_mut(plane)
            .unwrap()
            .mission
            .write_dispatch_epilogue(now as i32, 0);
        crate::sim::aircraft::tick_aircraft_missions(&mut sim, &rules);
        assert_eq!(
            sim.substrate
                .entities
                .get(plane)
                .unwrap()
                .navigation
                .nav_com(),
            Some(NavTargetRef::cell(expected.0, expected.1))
        );
        assert_eq!(
            sim.scenario_rng.logical_state(),
            expected_rng.logical_state()
        );
        let mut frames = 0;
        while sim.substrate.entities.contains(plane) {
            step(&mut sim, &rules);
            frames += 1;
            assert!(
                frames < 3000,
                "Spy Plane must still leave the map: {bad_nav}/{bad_target}"
            );
        }
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn a_computer_mcv_deploy_replaces_the_human_spy_photo_with_normal_sight() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let mut rules = retail.rules;
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(
        &retail.fixed_art,
    ));
    let soundmd = crate::rules::retail_ini_fixture::retail_ini("soundmd.ini").unwrap();
    rules.bind_type_sound_references(
        retail.processed_rules.as_ref(),
        &SoundRegistry::from_ini(&soundmd),
    );
    assert!(rules.general.allies_allowed && rules.general.paranoid);
    assert_eq!(rules.weapon("SpyCameraWeapon").unwrap().damage, 6);
    let (rules, mut sim, americans) = world(rules);
    let player = sim.interner.get("Russians").unwrap();
    for (owner, human) in [(americans, false), (player, true)] {
        let house = sim.houses.get_mut(&owner).unwrap();

        house.set_country_for_test(Some(owner));
        house.set_is_human_for_test(human);
        house.set_player_control_for_test(human);
        house.project_country_mults(&rules, &sim.interner);
        house.resolve_multiplay_passive(&rules, Some(sim.interner.resolve(owner)));
    }
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    sim.session.set_current_house_for_test(Some(player));
    sim.session.game_options_mut_for_test().fog_of_war = true;
    for (kind, owner, at) in [
        ("NANRCT", "Russians", (20, 24)),
        ("NARADR", "Russians", (24, 24)),
        ("GAPOWR", "Americans", (20, 40)),
    ] {
        sim.spawn_object_at_height(kind, owner, at.0, at.1, 0, 0, &rules)
            .unwrap_or_else(|| panic!("{kind} stands at {at:?}"));
    }
    step(&mut sim, &rules);
    let before: Vec<_> = (0..64_u16)
        .flat_map(|y| (0..64_u16).map(move |x| (x, y)))
        .map(|(x, y)| sim.fog.is_cell_visible(player, x, y))
        .collect();
    charge_super(&mut sim, player, SPY_PLANE);
    click(&mut sim, &rules, player, SPY_PLANE, TARGET);
    let [plane] = spy_planes(&sim)[..] else {
        panic!("one retail Spy Plane");
    };
    assert!(sim.entities().get(plane).unwrap().seldom.sight.is_zero());
    let mut witness = None;
    for _ in 0..1000 {
        step(&mut sim, &rules);
        if sim.fog.sight_is_latched(plane, player) {
            witness = (0..64_u16)
                .flat_map(|y| (0..64_u16).map(move |x| (x, y)))
                .find(|&(x, y)| {
                    !before[usize::from(y) * 64 + usize::from(x)]
                        && sim.fog.is_cell_visible(player, x, y)
                });
            if witness.is_some() {
                break;
            }
        }
        assert!(sim.entities().contains(plane), "camera must photograph");
    }
    let witness = witness.expect("camera opens cells outside ordinary building sight");
    assert!(
        sim.entities()
            .get(plane)
            .unwrap()
            .seldom
            .discovery
            .discovered_by_current_house(),
        "native Human callback requires Techno41B"
    );
    assert!(!sim.houses[&americans].is_defeated());
    assert!(!sim.session.computer_slot_has_team());
    assert!(sim.house_alliances.as_map().is_empty());
    let yard = rules
        .object("AMCV")
        .unwrap()
        .deploys_into
        .as_deref()
        .unwrap();
    let deploy_facing = rules.object(yard).unwrap().deploy_facing;
    let mcv = sim
        .spawn_object_at_height("AMCV", "Americans", 22, 44, deploy_facing, 0, &rules)
        .expect("computer MCV on a clear site after the photograph");
    assert!(sim.deploy_mcv(mcv, &rules, None, &mut FrameEffects::default()));
    assert!(
        sim.entities()
            .get(mcv)
            .is_none_or(|entity| entity.death.is_dying()),
        "MCV completed UnInit; physical removal waits for frame cleanup"
    );
    assert!(sim.entities().values().any(|entity| {
        entity.owner() == americans
            && sim.interner.resolve(entity.type_ref()) == yard
            && !entity.death.is_dying()
    }));
    assert!(sim.house_alliances.as_map().is_empty());
    assert!(
        !sim.fog.sight_is_latched(plane, player),
        "no-edge MakeEnemy must release the camera; Sight=0 admits no replacement"
    );
    assert!(
        !sim.fog.is_cell_visible(player, witness.0, witness.1),
        "the camera-only cell loses current sight at the alliance callback"
    );
    assert!(sim.fog.is_cell_revealed(player, witness.0, witness.1));

    for _ in 0..3000 {
        if !sim.entities().contains(plane) {
            break;
        }
        step(&mut sim, &rules);
    }
    assert!(
        !sim.entities().contains(plane),
        "Spy Plane completes its flight"
    );
    assert!(sim.fog.sight_admission(plane, player).is_none());
    assert!(sim.fog.is_cell_revealed(player, witness.0, witness.1));
}

#[test]
fn retail_spy_plane_flies_with_super_weapons_off() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let (rules, mut sim, americans) = world(rules);
    let russians: InternedId = sim.interner.intern("Russians");
    sim.session.game_options_mut_for_test().super_weapons = false;
    for (kind, owner, at) in [

        ("NANRCT", "Americans", (20, 24)),
        ("NARADR", "Americans", (24, 24)),
        ("NAMISL", "Americans", (28, 24)),
        ("NANRCT", "Russians", (20, 32)),
        ("NARADR", "Russians", (24, 32)),
    ] {
        sim.spawn_object_at_height(kind, owner, at.0, at.1, 0, 0, &rules)
            .unwrap_or_else(|| panic!("{kind} stands"));
    }
    let spy_plane = sim.interner.intern(SPY_PLANE);
    let nuke = sim.interner.intern("NukeSpecial");
    let granted = |sim: &Simulation, owner: InternedId, sw_type: InternedId| {
        sim.super_weapons
            .get(&owner)
            .and_then(|supers| supers.get(&sw_type))
            .is_some_and(|instance| instance.is_active)
    };

    step(&mut sim, &rules);
    assert!(!sim.power_states[&americans].is_low_power());
    assert!(!sim.power_states[&russians].is_low_power());
    assert!(granted(&sim, americans, spy_plane));
    assert!(granted(&sim, russians, spy_plane));
    assert!(!granted(&sim, americans, nuke));

    let instance = sim
        .super_weapons
        .map_mut_for_test()
        .get_mut(&americans)
        .and_then(|supers| supers.get_mut(&spy_plane))
        .unwrap();
    instance.charge_start_tick -= instance.charge_duration;
    step(&mut sim, &rules);
    assert!(sim.super_weapons[&americans][&spy_plane].is_ready);

    click(&mut sim, &rules, americans, SPY_PLANE, TARGET);
    assert!(!sim.super_weapons[&americans][&spy_plane].is_ready);
    assert_eq!(spy_planes(&sim).len(), 1);
}

#[test]
fn retail_computer_sends_its_spy_plane_past_the_enemy_base() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let (rules, mut sim, americans) = world(rules);
    let russians: InternedId = sim.interner.intern("Russians");
    sim.houses
        .get_mut(&russians)
        .unwrap()
        .set_enemy_house_for_test(Some(americans));
    sim.houses
        .get_mut(&americans)
        .unwrap()
        .set_base_center_for_test(Some(TARGET));
    let sw_type = charge_super(&mut sim, russians, SPY_PLANE);

    super::ai_fire::try_fire(
        &mut sim,
        &rules,
        russians,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );

    assert!(!sim.super_weapons[&russians][&sw_type].is_ready);
    let [plane] = spy_planes(&sim)[..] else {
        panic!("one plane");
    };
    let entity = sim.substrate.entities.get(plane).unwrap();
    assert_eq!(entity.owner(), russians);
    assert_eq!(
        entity.attack_target.target(),
        Some(TargetKind::Cell(TARGET.0 + 2, TARGET.1 + 2))
    );
}

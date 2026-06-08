use super::*;
use crate::map::bridge_facts::{
    BRIDGE_FLAG_ANCHOR_SELF, BRIDGE_FLAG_DIRECTION_ZERO, BRIDGE_FLAG_STRUCTURAL,
    BridgeAnchorRelation, BridgeStampFamily, BridgeStampSlot,
};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
use crate::rng_continuation::MapGenRngContinuation;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::combat::Health;
use crate::sim::command::Command;
use crate::sim::components::NavTargetRef;
use crate::sim::game_entity::GameEntity;
use crate::sim::world::command_schedule::take_due_commands;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::command_schedule::take_frame_commands_for_test;
use crate::sim::world::sim_construction::resolve_type_handles;

fn dummy_resolved_terrain() -> ResolvedTerrainGrid {
    crate::map::resolved_terrain::test_grid(20, 20, |rx, ry| ResolvedTerrainCell {
        ..crate::map::resolved_terrain::test_flat_cell(rx, ry)
    })
}

const BRIDGE_REPAIR_TEST_INI: &str = "[InfantryTypes]\n0=ENGI\n1=GHOST\n\n\
         [VehicleTypes]\n\n\
         [AircraftTypes]\n\n\
         [BuildingTypes]\n0=CABHUT\n\n\
         [ENGI]\nStrength=75\nArmor=none\nSpeed=4\nPrimary=none\nEngineer=yes\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\n\
         [GHOST]\nStrength=125\nArmor=flak\nSpeed=4\nPrimary=none\nC4=yes\n\n\
         [CABHUT]\nStrength=200\nArmor=concrete\nFoundation=1x1\nBridgeRepairHut=yes\n\n\
         [AudioVisual]\nRepairBridgeSound=BridgeRepaired\n\n\
         [CombatDamage]\nC4Warhead=SA\nIvanWarhead=SA\nIvanDamage=1\nIvanTimedDelay=2\n\n\
         [SA]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n";

fn bridge_repair_test_rules() -> RuleSet {
    let ini = IniFile::from_str(BRIDGE_REPAIR_TEST_INI);
    RuleSet::from_ini(&ini).expect("bridge-repair test rules should parse")
}

fn build_sim() -> (Simulation, RuleSet) {
    let mut sim = Simulation::new();
    let rules = bridge_repair_test_rules();
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    let terrain = dummy_resolved_terrain();
    *sim.overlay_grid = Some(OverlayGrid::new(terrain.width(), terrain.height()));
    *sim.resolved_terrain = Some(terrain);
    (sim, rules)
}

fn build_ordinary_c4_sim(
    overlay: u8,
) -> (
    Simulation,
    RuleSet,
    crate::rules::overlay_types::OverlayTypeRegistry,
) {
    use crate::sim::house_state::HouseState;

    let ini = BRIDGE_REPAIR_TEST_INI.replace(
        "[GHOST]\n",
        "[GHOST]\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n",
    );
    let (mut sim, rules, registry) = super::entry_test_fixture::fixture_with_rules(&ini);

    for y in [14, 15, 16] {
        sim.overlay_grid
            .as_mut()
            .unwrap()
            .place_overlay(17, y, overlay, 0);
    }
    *sim.bridge_state = Some(BridgeRuntimeState::from_resolved_terrain_with_map_size(
        sim.resolved_terrain.as_ref().unwrap(),
        true,
        300,
        (16, 16),
    ));
    for (side, name) in ["Americans", "Soviets"].into_iter().enumerate() {
        let house = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(house, side as u8, None, false, 1000, 10));
    }
    (sim, rules, registry)
}

fn make_americans_a_player(sim: &mut Simulation) {
    let americans = sim.interner.intern("Americans");
    sim.houses
        .get_mut(&americans)
        .unwrap()
        .set_is_human_for_test(true);
}

fn spawn_engineer(sim: &mut Simulation, rules: &RuleSet, rx: u16, ry: u16) -> u64 {

    sim.spawn_object_at_height("ENGI", "Americans", rx, ry, 0, 0, rules)
        .expect("constructed Engineer is admitted on the resident clear terrain")
}

fn spawn_seal(sim: &mut Simulation, rx: u16, ry: u16) -> u64 {
    let owner = sim.interner.intern("Americans");
    let ty = sim.interner.intern("GHOST");
    let id = sim.next_stable_object_id();
    sim.set_next_stable_object_id_for_test(sim.next_stable_object_id() + 1);
    let e = GameEntity::new_at_frame_zero_for_test(
        id,
        rx,
        ry,
        0,
        0,
        owner,
        Health::new(125),
        ty,
        EntityCategory::Infantry,
        0,
        5,
        false,
    );
    sim.substrate.entities.insert(e);
    assert!(matches!(sim.reveal(id), RevealOutcome::Revealed { .. }));
    id
}

fn spawn_cabhut(sim: &mut Simulation, rx: u16, ry: u16) -> u64 {
    let owner = sim.interner.intern("Soviets");
    let ty = sim.interner.intern("CABHUT");
    let id = sim.next_stable_object_id();
    sim.set_next_stable_object_id_for_test(sim.next_stable_object_id() + 1);
    let e = GameEntity::new_at_frame_zero_for_test(
        id,
        rx,
        ry,
        0,
        0,
        owner,
        Health::new(200),
        ty,
        EntityCategory::Structure,
        0,
        5,
        false,
    );
    sim.substrate.entities.insert(e);
    assert!(matches!(sim.reveal(id), RevealOutcome::Revealed { .. }));
    id
}

const BRIDGE_CELLS: &[(u16, u16)] = &[(10, 9), (10, 10), (10, 11), (10, 12), (10, 13)];

fn seed_destroyed_bridge(sim: &mut Simulation) {
    let overlays = sim
        .overlay_grid
        .as_mut()
        .expect("bridge tests require an overlay grid");
    for &(rx, ry) in BRIDGE_CELLS {
        overlays.cell_mut_for_test(rx, ry).overlay_id = Some(0xE7);
    }
    *sim.bridge_state = Some(BridgeRuntimeState::default());
}

fn stamp_concrete_middle_tile(sim: &mut Simulation, cell: (u16, u16)) {
    let terrain = sim.resolved_terrain.as_mut().unwrap();
    terrain.test_set_high_bridge_set_starts(Some(100), Some(200));
    terrain.test_set_high_bridge_rim_tiles(
        crate::map::bridge_rim_tiles::HighBridgeRimTiles::from_ini(
            100,
            b"[General]\nBridgeMiddle1=7\nBridgeMiddle2=40\n",
        ),
    );
    let ramp = terrain.cell_mut_for_test(cell.0, cell.1).unwrap();
    ramp.final_tile_index = 100 + 7 - 1;
    ramp.final_sub_tile = 4;
}

const FALLBACK_ANCHOR_STATE: u8 = 15;

fn fallback_anchor_state(sim: &Simulation) -> u8 {
    sim.overlay_grid.as_ref().unwrap().cell(13, 10).overlay_data
}

fn seed_hut_fallback_bridgehead_layout(sim: &mut Simulation) {
    *sim.bridge_state = Some(BridgeRuntimeState::default());
    let terrain = sim
        .resolved_terrain
        .as_mut()
        .expect("bridge fallback tests require resolved terrain");
    let anchor_cell = terrain.native_cell_identity((13, 10));
    let starter = terrain.cell_mut_for_test(12, 10).unwrap();
    starter.bridge_facts.raw_flags = BRIDGE_FLAG_STRUCTURAL;
    starter.bridge_facts.native_anchor = Some(anchor_cell);
    starter.bridge_facts.anchor = Some(BridgeAnchorRelation {
        anchor: (13, 10),
        slot: BridgeStampSlot::Forward1,
        family: BridgeStampFamily::Nesw,
        direction: 6,
    });
    terrain
        .cell_mut_for_test(13, 10)
        .unwrap()
        .bridge_facts
        .raw_flags = 0;
    sim.overlay_grid
        .as_mut()
        .unwrap()
        .cell_mut_for_test(13, 10)
        .overlay_data = FALLBACK_ANCHOR_STATE;
    stamp_concrete_middle_tile(sim, (13, 10));
}

fn seed_terminal_overlay_with_fallback_trap(sim: &mut Simulation, overlay_byte: u8) {
    seed_hut_fallback_bridgehead_layout(sim);
    overlay_cell_mut_for_test(sim.resolved_terrain.as_ref(), &mut sim.overlay_grid, 10, 10)
        .overlay_id = Some(overlay_byte);
}

fn seed_hut_fallback_without_starter(sim: &mut Simulation) {
    seed_hut_fallback_bridgehead_layout(sim);
    let terrain = sim
        .resolved_terrain
        .as_mut()
        .expect("bridge fallback tests require resolved terrain");
    let starter = terrain.cell_mut_for_test(12, 10).unwrap();
    starter.bridge_facts.raw_flags = 0;
    starter.bridge_facts.anchor = None;
}

fn step(sim: &mut Simulation, rules: &RuleSet) -> TickResult {
    let due = take_due_commands(&sim.session, &mut sim.pending_commands);
    sim.advance_tick(&due, Some(rules), None, None, 67)
}

fn step_with_overlay_registry(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: &crate::rules::overlay_types::OverlayTypeRegistry,
) -> TickResult {
    let due = take_due_commands(&sim.session, &mut sim.pending_commands);
    sim.advance_tick(&due, Some(rules), None, Some(registry), 67)
}

fn advance_pending_c4_to_detonation(sim: &mut Simulation, rules: &RuleSet) -> bool {
    let mut bridge_state_changed_seen = false;
    for _ in 0..(rules.c4_delay_frames() as u64 + 1) {
        let result = step(sim, rules);
        bridge_state_changed_seen |= result.bridge_state_changed;
    }
    bridge_state_changed_seen
}

fn advance_until_c4_plant(
    sim: &mut Simulation,
    rules: &RuleSet,
    target_id: u64,
    registry: &crate::rules::overlay_types::OverlayTypeRegistry,
) -> u64 {

    for _ in 0..32 {
        step_with_overlay_registry(sim, rules, registry);
        if let Some(pending) = sim
            .substrate
            .entities
            .get(target_id)
            .and_then(|b| b.building.pending_c4_detonation.pending())
        {
            return pending.timer().start_frame() as u64;
        }
    }
    panic!("no C4 was planted after entering the target building cell");
}

#[test]
fn queued_hut_capture_survives_repair_before_event_execution() {
    for relation in ["hostile", "allied", "self"] {
        let (mut sim, rules, registry) =
            super::entry_test_fixture::fixture_with_rules(BRIDGE_REPAIR_TEST_INI);
        let owner = if relation == "self" {
            "Americans"
        } else {
            "Soviets"
        };
        let hut = sim
            .spawn_object_at_height("CABHUT", owner, 9, 10, 0, 0, &rules)
            .unwrap();
        let engineer = spawn_engineer(&mut sim, &rules, 8, 10);
        if relation == "allied" {
            sim.house_alliances_mut_for_test()
                .entry("AMERICANS".into())
                .or_default()
                .insert("SOVIETS".into());
        }
        seed_destroyed_bridge(&mut sim);
        sim.resolved_terrain
            .as_mut()
            .unwrap()
            .test_set_high_bridge_set_starts(Some(100), Some(200));
        assert!(super::bridge_orchestrator::bridge_hut_can_repair(
            &sim,
            (9, 10)
        ));
        let actor_owner = sim.interner.intern("Americans");
        sim.queue_command(crate::sim::command::CommandEnvelope::new(
            actor_owner,
            sim.session.tick() + 1,
            Command::CaptureBuilding {
                engineer_id: engineer,
                target_building_id: hut,
            },
        ));
        for &(rx, ry) in BRIDGE_CELLS {
            overlay_cell_mut_for_test(
                sim.resolved_terrain.as_ref(),
                &mut sim.overlay_grid,
                rx,
                ry,
            )
            .overlay_id = Some(0xD4);
        }
        assert!(!super::bridge_orchestrator::bridge_hut_can_repair(
            &sim,
            (9, 10)
        ));

        let due = take_frame_commands_for_test(
            &sim.substrate.entities,
            &sim.session,
            &sim.houses,
            &mut sim.pending_commands,
            &mut sim.local_commands,
            &sim.dispatch_reserved_slots,
            &mut sim.frame_command_admissions,
            *sim.replaying_recorded_commands,
        );
        assert_eq!(due.len(), 1);
        let rng_before = (
            sim.scenario_rng.logical_state(),
            sim.main_rng.logical_state(),
            sim.mapgen_rng.logical_state(),
        );
        assert!(
            (sim.apply_command_with_overlays(
                crate::sim::command::CommandSender::Player(None),
                "Americans",
                &due[0].payload,
                &rules,
                Some(&registry),
                &mut crate::sim::world::FrameEffects::default(),
            ))
            .is_ok(),
            "relation={relation}"
        );
        let actor = sim.substrate.entities.get(engineer).unwrap();
        assert_eq!(actor.navigation.nav_com(), Some(NavTargetRef::object(hut)));
        assert_eq!(
            (
                sim.scenario_rng.logical_state(),
                sim.main_rng.logical_state(),
                sim.mapgen_rng.logical_state()
            ),
            rng_before
        );
    }
}

#[test]
fn c4_on_cabhut_collapses_bridge_and_hut_survives() {
    let (mut sim, rules, registry) = build_ordinary_c4_sim(0xD4);
    make_americans_a_player(&mut sim);
    let cabhut = sim
        .spawn_object_at_height("CABHUT", "Soviets", 15, 15, 0, 0, &rules)
        .expect("hut must be constructed and placed beside the concrete strip");
    let cabhut_max_hp = sim.substrate.entities.get(cabhut).unwrap().health.current();
    let seal = sim
        .spawn_object_at_height("GHOST", "Americans", 16, 15, 0, 0, &rules)
        .expect("SEAL must be constructed with a Walk locomotor in the adjacent cell");
    let owner = sim.interner.intern("Americans");
    sim.queue_command(crate::sim::command::CommandEnvelope::new(
        owner,
        sim.session.tick() + 1,
        Command::PlantC4 {
            attacker_id: seal,
            target_building_id: cabhut,
        },
    ));

    step_with_overlay_registry(&mut sim, &rules, &registry);
    assert!(
        sim.substrate
            .entities
            .get(cabhut)
            .and_then(|b| b.building.pending_c4_detonation.pending())
            .is_none(),
        "adjacent SEAL must not plant C4 before entering CABHUT"
    );
    let plant_start = advance_until_c4_plant(&mut sim, &rules, cabhut, &registry);

    let delay = rules.c4_delay_frames() as u64;
    let mut bridge_state_changed_seen = false;
    for _ in 0..(delay + 1) {
        if (sim.session.binary_frame() as u64) < plant_start + delay {
            for y in [14, 15, 16] {
                assert_eq!(
                    sim.overlay_grid.as_ref().unwrap().cell(17, y).overlay_id,
                    Some(0xD4),
                    "damaged concrete strip must remain unchanged before C4Delay expires"
                );
            }
        }
        let result = step_with_overlay_registry(&mut sim, &rules, &registry);
        bridge_state_changed_seen |= result.bridge_state_changed;

        let cur = sim.substrate.entities.get(cabhut).unwrap().health.current();
        assert_eq!(
            cur,
            cabhut_max_hp,
            "hut HP must stay at max during C4Delay (plant_start={plant_start}, sim.session.tick={})",
            sim.session.tick()
        );
    }

    let hut = sim
        .substrate
        .entities
        .get(cabhut)
        .expect("hut entity must survive the explosion");
    assert_eq!(
        hut.health.current(),
        cabhut_max_hp,
        "hut HP unchanged: BridgeRepairHut branch must skip damage"
    );
    assert!(!hut.death.is_dying(), "hut must not be marked dying");
    assert!(
        hut.building.pending_c4_detonation.pending().is_none(),
        "CABHUT pending C4 marker must clear after bridge dispatch"
    );

    for y in [14, 15, 16] {
        assert_eq!(
            sim.overlay_grid.as_ref().unwrap().cell(17, y).overlay_id,
            Some(0xE7),
            "CABHUT C4 must collapse concrete cell (17, {y})"
        );
    }

    assert!(
        !sim.dirty_cells.radar().is_empty(),
        "bridge collapse must dirty minimap terrain cells"
    );
    assert!(
        sim.dirty_cells.radar().contains(&(17, 15)),
        "the collapsed concrete cell (17,15) must be radar-dirty"
    );

    assert!(
        bridge_state_changed_seen,
        "TickResult.bridge_state_changed must fire at least once so the app rebuilds PathGrid"
    );
}

fn plant_c4(sim: &mut Simulation, rules: &RuleSet, target: u64, seal: u64) {
    let frame = sim.session.binary_frame() as i32;
    let entity = sim.substrate.entities.get_mut(target).unwrap();
    let note = entity.note_names();
    entity
        .building
        .pending_c4_detonation
        .plant(frame, rules.c4_delay_frames(), seal, note);
}

#[test]
fn c4_on_cabhut_without_a_collapsible_bridge_changes_nothing() {
    let cases: [(&str, &dyn Fn(&mut Simulation)); 4] = [
        ("no bridge", &|sim: &mut Simulation| {
            *sim.bridge_state = Some(BridgeRuntimeState::default());
        }),
        (
            "anchor or direction flags alone",
            &|sim: &mut Simulation| {
                seed_hut_fallback_bridgehead_layout(sim);
                let starter = sim
                    .resolved_terrain
                    .as_mut()
                    .unwrap()
                    .cell_mut_for_test(12, 10)
                    .unwrap();
                starter.bridge_facts.raw_flags =
                    BRIDGE_FLAG_ANCHOR_SELF | BRIDGE_FLAG_DIRECTION_ZERO;
                starter.bridge_facts.anchor = None;
            },
        ),
        ("no fallback starter", &seed_hut_fallback_without_starter),
        ("terminal overlay 0x65", &|sim: &mut Simulation| {
            seed_terminal_overlay_with_fallback_trap(sim, 0x65);
        }),
    ];
    for (case, seed) in cases {
        let (mut sim, rules) = build_sim();
        let cabhut = spawn_cabhut(&mut sim, 9, 10);
        let seal = spawn_seal(&mut sim, 10, 10);
        let cabhut_max_hp = sim.substrate.entities.get(cabhut).unwrap().health.current();
        seed(&mut sim);
        let anchor_state = fallback_anchor_state(&sim);
        plant_c4(&mut sim, &rules, cabhut, seal);

        let bridge_state_changed_seen = advance_pending_c4_to_detonation(&mut sim, &rules);

        assert!(!bridge_state_changed_seen, "{case}: no bridge-state change");
        assert_eq!(fallback_anchor_state(&sim), anchor_state, "{case}");
        let hut = sim.substrate.entities.get(cabhut).unwrap();
        assert_eq!(hut.health.current(), cabhut_max_hp, "{case}");
        assert!(!hut.death.is_dying(), "{case}");
        assert!(
            hut.building.pending_c4_detonation.pending().is_none(),
            "{case}"
        );
    }
}

#[test]
fn c4_on_cabhut_collapses_concrete_and_wooden_strips_even_when_invulnerable() {
    use crate::sim::superweapon::invulnerability::{InvulnKind, InvulnerabilityState};

    for (overlay, collapsed, invulnerable) in [(0xD4, 0xE7, true), (0x4A, 100, false)] {
        let (mut sim, rules, registry) = build_ordinary_c4_sim(overlay);
        let cabhut = sim
            .spawn_object_at_height("CABHUT", "Soviets", 15, 15, 0, 0, &rules)
            .expect("hut must be constructed and placed beside the strip");
        let seal = sim
            .spawn_object_at_height("GHOST", "Americans", 16, 15, 0, 0, &rules)
            .expect("SEAL must be constructed with a Walk locomotor in the adjacent cell");
        let hut_hp = sim.substrate.entities.get(cabhut).unwrap().health.current();
        plant_c4(&mut sim, &rules, cabhut, seal);
        if invulnerable {
            sim.substrate
                .entities
                .get_mut(cabhut)
                .unwrap()
                .invulnerability = Some(InvulnerabilityState::new(
                crate::sim::timer::CdTimer::started(
                    sim.session.tick() as i32,
                    rules.c4_delay_frames() + 20,
                ),
                InvulnKind::IronCurtain,
            ));
        }

        let mut changed = false;
        for _ in 0..=rules.c4_delay_frames() {
            changed |= step_with_overlay_registry(&mut sim, &rules, &registry).bridge_state_changed;
        }
        let hut = sim.substrate.entities.get(cabhut).unwrap();
        assert_eq!(hut.health.current(), hut_hp, "overlay {overlay:#x}");
        assert!(!hut.death.is_dying(), "overlay {overlay:#x}");
        assert!(
            hut.building.pending_c4_detonation.pending().is_none(),
            "overlay {overlay:#x}"
        );
        assert!(changed, "overlay {overlay:#x}");
        for y in [14, 15, 16] {
            let cell = sim.resolved_terrain.as_ref().unwrap().cell(17, y).unwrap();
            assert_eq!(
                sim.overlay_grid.as_ref().unwrap().cell(17, y).overlay_id,
                Some(collapsed),
                "overlay {overlay:#x}"
            );
            if overlay == 0x4A {
                assert!(!cell.bridge_facts.has_structural_bridge());
                assert_eq!(
                    sim.overlay_grid.as_ref().unwrap().cell(17, y).overlay_id,
                    Some(100)
                );
            }
        }
    }
}

#[test]
fn ordinary_engineer_overlay_repair_does_not_clear_neighbor_pavement() {
    use super::bridge_orchestrator::{ready_engineer, ready_repair_fixture, repair_frame};
    let (mut sim, rules, registry, hut) = ready_repair_fixture(Some(231));
    let engineer = ready_engineer(&mut sim, &rules, &registry, hut);

    for &(rx, ry) in LIVE_REPAIR_STRIP.iter().chain(&[(17, 17)]) {
        let cell = sim
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(rx, ry)
            .unwrap();
        cell.has_damaged_data = true;
        cell.bridge_facts.raw_flags |= crate::map::bridge_pavement::DAMAGED_PAVEMENT;
    }

    assert!(repair_frame(&mut sim, &rules, &registry).bridge_state_changed);
    assert!(sim.substrate.entities.get(engineer).is_none());

    let terrain = sim.resolved_terrain.as_ref().unwrap();
    for &(rx, ry) in LIVE_REPAIR_STRIP {
        assert_eq!(
            sim.overlay_grid.as_ref().unwrap().cell(rx, ry).overlay_id,
            Some(0xce)
        );
        assert!(
            terrain.pavement_damaged_at(rx, ry),
            "cell ({rx},{ry}) pavement damage must survive native ordinary overlay repair"
        );
    }
    assert!(
        terrain.pavement_damaged_at(17, 17),
        "ordinary overlay repair must not flood-clear off-span pavement"
    );
}

const LIVE_REPAIR_STRIP: &[(u16, u16)] = &[(17, 14), (17, 15), (17, 16)];

fn live_repair_fixture() -> (
    Simulation,
    RuleSet,
    crate::rules::overlay_types::OverlayTypeRegistry,
    u64,
) {
    let (mut sim, rules, registry) = crate::sim::world::entry_test_fixture::fixture();
    let engineer = sim
        .spawn_object("ENGINEER", "Americans", 16, 15, 0, &rules)
        .unwrap();
    let owner = sim.substrate.entities.get(engineer).unwrap().owner();
    for (index, &(x, y)) in LIVE_REPAIR_STRIP.iter().enumerate() {
        let overlays = sim.overlay_grid.as_mut().unwrap();
        overlays.place_overlay(x, y, 231, 0xA0 + index as u8);
        overlays.cell_mut_for_test(x, y).wall_owner = Some(owner);
    }
    (sim, rules, registry, engineer)
}

fn assert_live_repair_strip(sim: &Simulation, engineer: u64, expected_overlay: u8) {
    let owner = sim.substrate.entities.get(engineer).unwrap().owner();
    for (index, &(x, y)) in LIVE_REPAIR_STRIP.iter().enumerate() {
        let overlay = sim.overlay_grid.as_ref().unwrap().cell(x, y);
        assert_eq!(overlay.overlay_id, Some(expected_overlay));
        assert_eq!(overlay.overlay_data, 0xA0 + index as u8);
        assert_eq!(overlay.wall_owner, Some(owner));
    }
}

#[test]
fn ordinary_engineer_repair_consumes_mapgen_only_and_preserves_overlay_metadata() {
    let (mut sim, rules, _registry, engineer) = live_repair_fixture();
    let scenario_before = sim.scenario_rng.logical_state();
    let main_before = sim.main_rng.logical_state();
    let mut expected_mapgen = crate::sim::rng::SimRng::new(0);
    assert_eq!(expected_mapgen.next_high_two_bits(), 1);

    assert!(
        crate::sim::world::bridge_orchestrator::repair_from_engineer(
            &mut sim,
            &rules,
            engineer,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("live repair must complete its Recalc and navigation callbacks")
    );

    assert_eq!(sim.scenario_rng.logical_state(), scenario_before);
    assert_eq!(sim.main_rng.logical_state(), main_before);
    assert_eq!(
        sim.mapgen_rng.logical_state(),
        expected_mapgen.logical_state()
    );
    assert_live_repair_strip(&sim, engineer, 0xCE);
}

#[test]
fn generated_map_bridge_repair_continues_post_rmg_mapgen_stream() {
    let mut generated = crate::sim::rng::SimRng::new(0xBEEF);
    for _ in 0..353 {
        let _ = generated.next_u32();
    }
    let generated = generated.logical_state();
    let continuation = || {
        MapGenRngContinuation::from_native_parts(
            generated.disabled,
            generated.words,
            usize::try_from(generated.index_a).expect("test MapGen cursor A is non-negative"),
            usize::try_from(generated.index_b).expect("test MapGen cursor B is non-negative"),
        )
    };
    let mut expected = crate::sim::rng::SimRng::from_mapgen_continuation(continuation());
    let expected_variant = expected.next_high_two_bits();
    let (mut sim, rules, _registry, engineer) = live_repair_fixture();
    *sim.mapgen_rng = crate::sim::rng::SimRng::from_mapgen_continuation(continuation());
    let scenario_before = sim.scenario_rng.logical_state();
    let main_before = sim.main_rng.logical_state();

    assert!(
        crate::sim::world::bridge_orchestrator::repair_from_engineer(
            &mut sim,
            &rules,
            engineer,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("live repair must retain the installed MapGen continuation")
    );

    assert_eq!(sim.scenario_rng.logical_state(), scenario_before);
    assert_eq!(sim.main_rng.logical_state(), main_before);
    assert_eq!(sim.mapgen_rng.logical_state(), expected.logical_state());
    assert_live_repair_strip(&sim, engineer, 0xCD + expected_variant);
}

#[test]
fn two_identical_sims_repair_with_identical_hash_and_streams() {
    let (mut sim_a, rules_a, registry_a, engineer_a) = live_repair_fixture();
    let (mut sim_b, rules_b, registry_b, engineer_b) = live_repair_fixture();
    for (sim, rules, _registry, engineer) in [
        (&mut sim_a, &rules_a, &registry_a, engineer_a),
        (&mut sim_b, &rules_b, &registry_b, engineer_b),
    ] {
        assert!(
            crate::sim::world::bridge_orchestrator::repair_from_engineer(
                sim,
                rules,
                engineer,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("live repair must complete")
        );
        assert_live_repair_strip(sim, engineer, 0xCE);
    }
    assert_eq!(sim_a.state_hash(), sim_b.state_hash());
    assert_eq!(
        sim_a.scenario_rng.logical_state(),
        sim_b.scenario_rng.logical_state()
    );
    assert_eq!(
        sim_a.main_rng.logical_state(),
        sim_b.main_rng.logical_state()
    );
    assert_eq!(
        sim_a.mapgen_rng.logical_state(),
        sim_b.mapgen_rng.logical_state()
    );
}

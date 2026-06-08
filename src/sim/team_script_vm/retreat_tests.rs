use super::super::*;
use super::*;
use crate::rules::retail_ini_fixture::{retail_battle_rules_for_map, retail_ini};
use crate::rules::rule_policy::RulePolicy;
use crate::rules::team_ai_ini::TeamAiIniRegistry;
use crate::sim::components::NavTargetRef;
use crate::sim::find_nearby_cell::foot_nearby_location;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::snapshot::GameSnapshot;
use crate::sim::trigger_runtime::install_team_ai_registry;
use crate::sim::world::FrameEffects;
use crate::sim::world::retain_process_state_for_load;
use serde_json::Value;

#[test]
fn retail_base_guard_survivors_retreat_toward_a_friendly_building() {
    retail_guard_retreat(true);
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_base_guard_keeps_centre_when_native_entry_refuses_flat_ground() {
    retail_guard_retreat(false);
}

fn retail_guard_retreat(ramp: bool) {
    let Some(retail) = retail_battle_rules_for_map("XMP03T4.MAP") else {
        return;
    };
    let Some(aimd) = retail_ini("aimd.ini") else {
        return;
    };
    let overlays = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(
        &retail.processed_rules,
        Some(&retail.fixed_art),
    );
    let rules = retail.rules;
    let registry = TeamAiIniRegistry::from_sources(
        &aimd,
        &crate::rules::ini_parser::IniFile::from_str(""),
        RulePolicy::stock_multiplayer(),
    );
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 1302);
    let owner = sim.interner.intern("Americans");
    sim.houses
        .insert_for_test(crate::sim::house_state::HouseState::new(
            owner, 0, None, false, 0, 10,
        ));
    install_team_ai_registry(
        &mut sim.interner,
        &mut sim.team_script_vm,
        &mut sim.trigger_runtime,
        &registry,
        &rules,
    );
    sim.session.set_binary_frame_for_test(100);
    sim.spawn_object("GAPOWR", "Americans", 5, 5, 0, &rules)
        .unwrap();

    sim.spawn_object("GAPILL", "Americans", 18, 18, 0, &rules)
        .unwrap();
    for (index, kind) in ["E1", "E1", "E1", "GGI", "GGI", "GGI"].iter().enumerate() {
        sim.spawn_object(
            kind,
            "Americans",
            23 + index as u16 % 3,
            23 + index as u16 / 3,
            0,
            &rules,
        )
        .unwrap();
    }
    let definition = sim.interner.get("08DA30EC-G").unwrap();
    let team = create_team(
        sim.object_placement_scope_depth(),
        &sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.team_script_vm,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        &mut sim.trigger_runtime,
        definition,
        Some(owner),
        &rules,
    )
    .unwrap();
    for _ in 0..6 {
        sim.run_team_ai_pass(&rules, None, &mut FrameEffects::default());
        let state = &sim.team_script_vm.teams[&team];
        if state.members.len() == 6 && state.formed {
            break;
        }
    }
    let state = &sim.team_script_vm.teams[&team];
    assert_eq!(state.members.len(), 6, "stock TaskForce must be recruited");
    assert!(state.formed && state.has_been_full);
    let casualties: Vec<_> = state
        .members
        .iter()
        .take(4)
        .map(|member| member.id)
        .collect();
    for member in casualties {
        sim.uninit_with_rules(member, &rules);
    }

    if ramp {
        set_slopes(&mut sim, 1);
    }

    *sim.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
    sim.restore_map_authority_after_snapshot_load(&rules, &overlays, None)
        .unwrap();
    *sim.scenario_rng = crate::sim::rng::SimRng::new(0);

    sim.reset_planning_after_player_load();
    let before_rng = rng(&sim);
    let timers = {
        let state = &sim.team_script_vm.teams[&team];
        (state.guard_timer, state.suspend_timer)
    };
    let mut restored = snapshot_copy(&sim, &rules, &overlays);
    assert_same_hash(&sim, &restored);
    for world in [&mut sim, &mut restored] {
        world.run_team_ai_pass(&rules, None, &mut FrameEffects::default());
        assert_eq!(rng(world), before_rng, "retreat must not draw RNG");
        let state = &world.team_script_vm.teams[&team];
        assert_eq!((state.guard_timer, state.suspend_timer), timers);
    }
    assert_same_hash(&sim, &restored);
    let state = &sim.team_script_vm.teams[&team];
    assert_eq!(state.members.len(), 2);
    assert!(state.under_strength && !state.formed);
    let Some(TeamTarget::Cell { x, y }) = state.focus else {
        panic!("retreat must choose a cell");
    };
    assert_eq!(state.cursor, -1);
    if ramp {
        assert!(
            x < 12 && y < 12,
            "survivors must fall back to their unarmed base: ({x},{y})"
        );
        for member in &state.members {
            let entity = sim.substrate.entities.get(member.id).unwrap();
            assert_eq!(
                entity.mission.effective(),
                MissionId::from_known(MissionType::Move)
            );
            assert_eq!(
                entity.navigation.nav_com(),
                Some(NavTargetRef::cell(x as u16, y as u16))
            );
            assert_eq!(
                sim.team_script_vm.member_team.get(&member.id).copied(),
                Some(team)
            );
        }
    } else {
        assert!(x >= 20 && y >= 20, "original refuses flat nearby cells");
    }

    let mut restored = snapshot_copy(&sim, &rules, &overlays);
    assert_same_hash(&sim, &restored);
    for world in [&mut sim, &mut restored] {
        let session = &mut *world.session;
        session.set_binary_frame_for_test(session.binary_frame() + 1);
        world.run_team_ai_pass(&rules, None, &mut FrameEffects::default());
    }
    assert_same_hash(&sim, &restored);
}

fn snapshot_copy(
    sim: &Simulation,
    rules: &RuleSet,
    overlays: &crate::rules::overlay_types::OverlayTypeRegistry,
) -> Simulation {
    let bytes = GameSnapshot::save_validated(sim, 0, 0, "retail-guard-retreat", 0);
    let mut restored = GameSnapshot::load_validated(&bytes, 0, 0, sim.session.map_name())
        .unwrap()
        .sim;
    retain_process_state_for_load(
        &mut restored.substrate.raw_cell_occupation,
        &mut restored.session,
        &mut restored.main_rng,
        &mut restored.mapgen_rng,
        &mut restored.resolved_terrain,
        &mut restored.shared_cell_dummy,
        crate::sim::world::SnapshotProcessState::Live(sim),
    );
    restored.restore_after_snapshot_load().unwrap();
    restored.rebuild_caches_after_load(
        sim.resolved_terrain.as_ref().unwrap().clone(),
        sim.terrain_speed_config().clone(),
        rules,
    );
    restored
        .restore_map_authority_after_snapshot_load(rules, overlays, None)
        .unwrap();
    restored.resolve_type_handles(rules);
    restored
}

fn assert_same_hash(first: &Simulation, second: &Simulation) {
    assert_eq!(
        first.state_hash(),
        second.state_hash(),
        "source owners {:?}; restored owners {:?}",
        first.hash_owner_diagnostics_for_test(),
        second.hash_owner_diagnostics_for_test()
    );
}

fn rng(sim: &Simulation) -> [String; 3] {
    [
        sim.scenario_rng.native_state_hex(),
        sim.main_rng.native_state_hex(),
        sim.mapgen_rng.native_state_hex(),
    ]
}

fn set_slopes(sim: &mut Simulation, slope: u8) {
    let terrain = sim.resolved_terrain.as_mut().unwrap();
    for y in 0..32 {
        for x in 0..32 {
            terrain.cell_mut_for_test(x, y).unwrap().slope_type = slope;
        }
    }
}

fn synthetic_rules() -> RuleSet {
    RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[InfantryTypes]\n0=SOLDIER\n[VehicleTypes]\n0=VEHICLE\n\
         [BuildingTypes]\n0=BASE\n1=ARMED\n2=DEPOT\n\
         [SOLDIER]\nStrength=100\nSpeed=4\nLeadershipRating=5\n\
         Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
         [VEHICLE]\nStrength=100\nSpeed=4\nLeadershipRating=5\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
         [BASE]\nStrength=500\nFoundation=1x1\n\
         [ARMED]\nStrength=500\nFoundation=1x1\nPrimary=GUN\n\
         [DEPOT]\nStrength=500\nFoundation=1x1\nUnitRepair=yes\n\
         [GUN]\nDamage=10\nROF=20\nRange=6\nWarhead=SA\n\
         [SA]\nVerses=100%\n",
    ))
    .unwrap()
}

fn pair(value: &Value) -> (i16, i16) {
    (
        value[0].as_i64().unwrap() as i16,
        value[1].as_i64().unwrap() as i16,
    )
}

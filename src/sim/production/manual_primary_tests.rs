use super::*;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::Command;
use crate::sim::house_state::HouseState;
use crate::sim::world::Simulation;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::append_house_base_building_for_test;
use crate::sim::world::decode_native_command_record;
use crate::sim::world::encode_planning_order_record;
use crate::sim::world::intern_rule_type_ids;
use crate::util::save_codec;

fn retail_factories() -> Option<(RuleSet, Simulation, u64, u64)> {
    let retail = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")?;
    let rules = retail.rules;
    let mut sim = Simulation::with_seed(0x0044_8160);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    let owner = sim.intern("Americans");
    let side = rules.country_side_index("Americans").unwrap().0;
    let mut house = HouseState::new(owner, side, Some(owner), true, 50_000, 10);
    house.project_country_mults(&rules, &sim.interner);
    sim.houses.register(house);
    sim.session.set_current_house_for_test(Some(owner));
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let first = sim.spawn_object("GAWEAP", "Americans", 6, 6, 0, &rules)?;
    let second = sim.spawn_object("GAWEAP", "Americans", 20, 6, 0, &rules)?;
    assert!(sim.production.is_primary_factory(first));
    assert!(!sim.production.is_primary_factory(second));
    Some((rules, sim, first, second))
}

#[test]
fn primary_flag_survives_limbo_until_physical_disposal() {
    let Some((_rules, mut sim, first, second)) = retail_factories() else {
        return;
    };
    sim.uninit(first);
    assert!(
        sim.substrate
            .entities
            .get(first)
            .unwrap()
            .lifecycle
            .in_limbo()
    );
    assert!(
        sim.production.is_primary_factory(first),
        "Limbo preserves +3D3"
    );
    sim.process_pending_delete();
    assert!(!sim.substrate.entities.contains(first));
    assert!(
        !sim.production.is_primary_factory(first),
        "the primary flag must not outlive the physically disposed Building"
    );
    assert!(
        !sim.production.is_primary_factory(second),
        "disposal does not elect a replacement"
    );
}

#[test]
fn stale_primary_events_preserve_then_toggle_each_limbo_peer_flag() {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::Hasher;

    let Some((rules, mut sim, first, second)) = retail_factories() else {
        return;
    };

    sim.techno_limbo_with_rules(first, &rules);
    let toggle = |sim: &mut Simulation, entity_id| {
        assert!(sim.apply_command(
            "Americans",
            &Command::TogglePrimaryFactory { entity_id },
            Some(&rules)
        ));
    };
    toggle(&mut sim, second);
    assert!(sim.production.is_primary_factory(first));
    assert!(sim.production.is_primary_factory(second));

    *sim.scenario_rng = crate::sim::rng::SimRng::new(0);

    let primary_hash = |sim: &Simulation| {
        let mut hasher = DefaultHasher::new();
        sim.production.hash_primary_factories(&mut hasher);
        hasher.finish()
    };
    let retained_hash = primary_hash(&sim);
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    assert!(restored.production.is_primary_factory(first));
    assert!(restored.production.is_primary_factory(second));
    restored
        .restore_after_snapshot_load()
        .expect("canonical retained Building graph restores");
    assert!(restored.production.is_primary_factory(first));
    assert!(restored.production.is_primary_factory(second));
    assert_eq!(primary_hash(&restored), retained_hash);
    toggle(&mut restored, first);
    assert!(!restored.production.is_primary_factory(first));
    assert!(restored.production.is_primary_factory(second));
    toggle(&mut restored, first);
    assert!(restored.production.is_primary_factory(first));
    assert!(!restored.production.is_primary_factory(second));
}

#[test]
fn raw_factory_values_form_their_own_primary_groups() {
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[Countries]\n0=Americans\n[Sides]\nGDI=Americans\n\
         [BuildingTypes]\n0=WEAP\n1=UNITFAC\n\
         [WEAP]\nFactory=UnitType\nOwner=Americans\n\
         [UNITFAC]\nFactory=Unit\nOwner=Americans\n",
    ))
    .unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x0044_8070);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let ids = [(4, "WEAP"), (10, "UNITFAC"), (16, "UNITFAC")].map(|(x, kind)| {
        sim.spawn_object(kind, "Americans", x, 4, 0, &rules)
            .unwrap()
    });
    let primary = |sim: &Simulation| ids.map(|id| sim.production.is_primary_factory(id));
    assert_eq!(primary(&sim), [true, true, false], "Unlimbo's 448070");
    assert!(can_select_factory_primary(
        &sim.substrate.entities,
        &sim.interner,
        &sim.production,
        &rules,
        ids[2]
    ));
    assert!(sim.apply_command(
        "Americans",
        &Command::TogglePrimaryFactory { entity_id: ids[2] },
        Some(&rules)
    ));
    assert_eq!(
        primary(&sim),
        [true, false, true],
        "448160 clears raw-1 peers"
    );
}

fn assert_native_primary_type(rules: &RuleSet, name: &str, expected: &serde_json::Value) {
    use crate::rules::object_type::BuildCategory;
    use serde_json::json;

    let object = rules.object(name).unwrap();
    let build_category = match object.build_cat {
        None => 0,
        Some(BuildCategory::Tech) => 1,
        Some(BuildCategory::Resource) => 2,
        Some(BuildCategory::Power) => 3,
        Some(BuildCategory::Infrastructure) => 4,
        Some(BuildCategory::Combat) => 5,
    };
    assert_eq!(
        json!({
            "factory": object.factory_rtti(),
            "build_category": build_category,
            "construction_yard": u8::from(object.construction_yard),
            "foundation": object.foundation.selector(),
            "gap_generator": u8::from(object.gap_generator),
            "infantry_absorb": u8::from(object.infantry_absorb),
            "invisible_in_game": u8::from(object.invisible_in_game),
            "naval": u8::from(object.naval),
            "ownable": rules.house_type_mask(&object.owner),
            "passengers": object.passengers,
            "strength": object.strength,
            "unit_absorb": u8::from(object.unit_absorb),
        }),
        *expected,
        "{name}: original retained native type-reader inputs"
    );
}

fn supply_primary_actor_flags(sim: &mut Simulation, id: u64, flags: &serde_json::Value) {
    use crate::sim::mission::state::MissionTestFixture;
    use crate::sim::mission::{MissionDispatchTimer, MissionId};

    let entity = sim.substrate.entities.get_mut(id).unwrap();
    if let Some(alive) = flags["alive"].as_u64() {
        entity.lifecycle.set_object_alive_for_test(alive != 0);
    }
    if let Some(limbo) = flags["limbo"].as_u64() {
        entity.lifecycle.set_in_limbo_for_test(limbo != 0);
    }
    if let Some(health) = flags["health"].as_i64() {
        entity.health.set_for_test(health as i32);
    }
    if let Some(online) = flags["online"].as_u64() {

        entity.set_temporal_for_test(if online == 0 {
            crate::sim::temporal::TemporalState::warped_by_for_test(id)
        } else {
            Default::default()
        });
    }
    entity.mission.apply_test_fixture(MissionTestFixture {
        current: MissionId::from_raw(
            flags["mission"]
                .as_i64()
                .map_or(entity.mission.current().raw(), |raw| raw as i32),
        ),
        suspended: MissionId::NONE,
        queued: MissionId::from_raw(
            flags["queued_mission"]
                .as_i64()
                .map_or(entity.mission.queued().raw(), |raw| raw as i32),
        ),
        movement_bypass_latch: 0,
        handler_state: 0,
        mission_start_frame: 0,
        ai_counter: 0,
        dispatch_timer: MissionDispatchTimer::from_raw(0, 0),
    });
}

fn assert_primary_native_state(
    sim: &Simulation,
    rules: &RuleSet,
    ids: &[u64],
    owners: &[crate::sim::intern::InternedId; 2],
    expected: &serde_json::Value,
    context: &str,
) {
    use serde_json::json;

    let primary: Vec<_> = ids
        .iter()
        .map(|&id| u8::from(sim.production.is_primary_factory(id)))
        .collect();
    assert_eq!(
        json!(primary),
        expected["primary"],
        "{context}: every retained +3D3 byte"
    );
    let found = super::can_build::find_factory(
        &sim.substrate.entities,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.production,
        &sim.session,
        &sim.debug_tools,
        &sim.houses,
        &sim.trigger_runtime,
        rules,
        owners[0],
        rules.object("MTNK").unwrap(),
        false,
        false,
        false,
    );
    assert_eq!(
        found.map(|id| ids.iter().position(|&actor| actor == id).unwrap() + 1),
        expected["find_factory"].as_u64().map(|id| id as usize),
        "{context}: independent live MTNK FindFactory identity"
    );
    for (&id, native) in ids.iter().zip(expected["actors"].as_array().unwrap()) {
        let entity = sim.substrate.entities.get(id).unwrap();
        assert_eq!(
            json!({
                "alive": u8::from(entity.lifecycle.object_alive()),
                "limbo": u8::from(entity.lifecycle.in_limbo()),
                "health": entity.health.current(),
                "online": u8::from(entity.building_online()),
                "mission": entity.mission.current().raw(),
                "queued_mission": entity.mission.queued().raw(),
            }),
            native["flags"],
            "{context}: actor{id} flags"
        );
        assert_eq!(
            u8::from(entity.seldom.selection.is_selected()),
            native["selected"]
        );
        assert_eq!(u8::from(entity.lifecycle.cell_marked()), native["marked"]);
        let timer = entity.mission.dispatch_timer();
        assert_eq!(
            [timer.start_frame(), timer.delay()],
            [
                native["mission_timer"][0].as_i64().unwrap() as i32,
                native["mission_timer"][2].as_i64().unwrap() as i32
            ],
            "{context}: actor{id} mission clock (unused padding excluded)"
        );
        let stage = entity.native_stage();
        assert_eq!(
            [
                stage.timer().start_frame(),
                stage.timer().duration(),
                stage.rate()
            ],
            [
                native["stage_timer"][0].as_i64().unwrap() as i32,
                native["stage_timer"][2].as_i64().unwrap() as i32,
                native["stage_timer"][3].as_i64().unwrap() as i32
            ],
            "{context}: actor{id} shared Stage clock"
        );
    }
    for (&owner, native) in owners.iter().zip(expected["houses"].as_array().unwrap()) {
        assert_eq!(
            u8::from(sim.houses[&owner].tech_recheck_pending()),
            native["recheck"]
        );
        let categories = [
            ProductionCategory::Aircraft,
            ProductionCategory::Infantry,
            ProductionCategory::Vehicle,
            ProductionCategory::Ship,
            ProductionCategory::Building,
            ProductionCategory::Defense,
        ];
        for (category, slot) in categories
            .into_iter()
            .zip(native["factory_slots"].as_array().unwrap())
        {
            assert_eq!(
                slot.as_u64(),
                Some(0),
                "{context}: native supplied empty queue slot"
            );
            assert!(
                sim.production.factories().view(owner, category).is_none(),
                "{context}: queue unchanged"
            );
        }
    }
}

#[test]
fn primary_event_failed_building_resolution_preserves_a_live_units_plan() {
    let Some((rules, mut sim, _first, _second)) = retail_factories() else {
        return;
    };
    let owner = sim.interner.get("Americans").unwrap();
    let unit = sim
        .spawn_object("MTNK", "Americans", 6, 20, 0, &rules)
        .unwrap();
    let record = encode_planning_order_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        owner,
        &Command::Move {
            entity_id: unit,
            target_rx: 12,
            target_ry: 20,
        },
        None,
    )
    .unwrap();
    let planned = decode_native_command_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &record,
        0,
    )
    .unwrap();
    assert!(sim.apply_command("Americans", &planned.payload, Some(&rules)));
    let paths = sim.planning_paths(owner);
    assert_eq!(paths.len(), 1);
    assert_eq!(paths[0].actor_id, unit);
    assert_eq!(paths[0].cells, vec![(12, 20)]);
    let before = sim.state_hash();

    assert!(!sim.apply_command(
        "Americans",
        &Command::TogglePrimaryFactory { entity_id: unit },
        Some(&rules)
    ));
    assert_eq!(sim.state_hash(), before);
    let retained = sim.planning_paths(owner);
    assert_eq!(retained.len(), 1);
    assert_eq!(retained[0].actor_id, unit);
    assert_eq!(retained[0].cells, paths[0].cells);
    assert_eq!(retained[0].loop_start, paths[0].loop_start);
    assert_eq!(retained[0].editing, paths[0].editing);
}

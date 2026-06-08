use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::snapshot::GameSnapshot;
use crate::sim::trigger_runtime::attach_object_trigger_tag;
use crate::sim::trigger_runtime::classify_map_triggers;
use crate::sim::trigger_runtime::initialize_trigger_definitions;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::trigger_runtime::tag_dispatch_trace_for_test;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::trigger_runtime::trigger_local_is_set_for_test;
use crate::sim::world::lifecycle::classify_object;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_object_admission::debug_assert_logic_membership_consistent;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_state_access::set_next_stable_object_id_for_test;
use crate::sim::{combat::Health, game_entity::GameEntity};

fn rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str("[General]\nSpotlightMovementRadius=2000\nSpotlightLocationRadius=1000\nSpotlightSpeed=.015\nSpotlightAcceleration=.0025\nSpotlightAngle=.5\n[VehicleTypes]\n0=TANK\n[TANK]\nStrength=100\n[BuildingTypes]\n0=LIGHT\n[LIGHT]\nHasSpotlight=yes\nStrength=100\nFoundation=1x1\n")).unwrap()
}

#[test]
fn overflowed_authored_spotlight_motion_keeps_its_last_pose_and_cleanup() {
    for speed in ["1e99", "1e38"] {
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nSpotlightSpeed={speed}\n[BuildingTypes]\n0=LIGHT\n\
         [LIGHT]\nHasSpotlight=yes\nStrength=100\nFoundation=1x1\n",
        )))
        .unwrap();
        assert_eq!(
            f64::from_bits(rules.general.spotlight.speed.bits()).is_finite(),
            speed == "1e38"
        );
        let mut sim = Simulation::with_seed(9);
        let p = parent(&mut sim, EntityCategory::Structure);
        construct_spotlight(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            *sim.object_placement_scope_depth,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &mut sim.waves,
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            sim.smudge_grid.as_ref(),
            sim.session.binary_frame(),
            p,
            &rules,
        );
        let id = sim
            .substrate
            .entities
            .get(p)
            .unwrap()
            .building
            .building_light
            .light()
            .unwrap();
        let before = sim.substrate.spotlights.get(id).unwrap().coord;
        set_spotlight_behavior(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &mut sim.substrate.spotlights,
            &sim.interner,
            &sim.house_alliances,
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            id,
            2,
        );
        sim.visit_spotlight(id, &rules, UninitContext::new(&rules));
        assert_eq!(sim.substrate.spotlights.get(id).unwrap().coord, before);
        assert!(
            building_spotlight(
                &sim.substrate.entities,
                &sim.substrate.spotlights,
                &sim.interner,
                &sim.fog,
                sim.resolved_terrain.as_ref(),
                &sim.power_states,
                sim.session.binary_frame(),
                id,
                None,
                &rules
            )
            .is_some()
        );

        sim.substrate
            .spotlights_pointer_expired(p, true, rules.ares());
        sim.visit_spotlight(id, &rules, UninitContext::new(&rules));
        assert!(
            sim.substrate
                .pending_delete
                .object_tickets()
                .any(|i| i == id)
        );
    }
}

#[test]
fn a_fogged_building_draws_no_spotlight() {
    let rules = rules();
    let mut sim = Simulation::with_seed(9);
    let p = parent(&mut sim, EntityCategory::Structure);
    construct_spotlight(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        *sim.object_placement_scope_depth,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.resolved_terrain.as_ref(),
        &sim.shared_cell_dummy,
        sim.smudge_grid.as_ref(),
        sim.session.binary_frame(),
        p,
        &rules,
    );
    let id = sim
        .substrate
        .entities
        .get(p)
        .unwrap()
        .building
        .building_light
        .light()
        .unwrap();
    set_spotlight_behavior(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &mut sim.substrate.spotlights,
        &sim.interner,
        &sim.house_alliances,
        sim.resolved_terrain.as_ref(),
        &sim.shared_cell_dummy,
        id,
        2,
    );
    let (player, other) = (
        sim.interner.intern("Americans"),
        sim.interner.intern("Russians"),
    );
    assert!(
        building_spotlight(
            &sim.substrate.entities,
            &sim.substrate.spotlights,
            &sim.interner,
            &sim.fog,
            sim.resolved_terrain.as_ref(),
            &sim.power_states,
            sim.session.binary_frame(),
            id,
            Some(player),
            &rules
        )
        .is_some()
    );
    sim.fog.set_object_fogged_for_test(player, p, true);
    assert!(
        building_spotlight(
            &sim.substrate.entities,
            &sim.substrate.spotlights,
            &sim.interner,
            &sim.fog,
            sim.resolved_terrain.as_ref(),
            &sim.power_states,
            sim.session.binary_frame(),
            id,
            Some(player),
            &rules
        )
        .is_none()
    );
    assert!(
        building_spotlight(
            &sim.substrate.entities,
            &sim.substrate.spotlights,
            &sim.interner,
            &sim.fog,
            sim.resolved_terrain.as_ref(),
            &sim.power_states,
            sim.session.binary_frame(),
            id,
            Some(other),
            &rules
        )
        .is_some()
    );
}
fn parent(sim: &mut Simulation, category: EntityCategory) -> u64 {
    parent_id(sim, category, 1)
}
fn parent_id(sim: &mut Simulation, category: EntityCategory, id: u64) -> u64 {
    let owner = sim.interner.intern("Americans");
    let ty = sim
        .interner
        .intern(if category == EntityCategory::Structure {
            "LIGHT"
        } else {
            "TANK"
        });
    let mut e = GameEntity::new_at_frame_zero_for_test(
        id,
        12,
        16,
        0,
        0,
        owner,
        Health::new(100),
        ty,
        category,
        0,
        3,
        false,
    );
    e.position = crate::sim::components::Position::new(
        12,
        16,
        0,
        Some(384),
        crate::util::fixed_math::SimFixed::from_num(128),
        crate::util::fixed_math::SimFixed::ZERO,
    );
    e.building.building_light.stamp(true);
    e.lifecycle.set_in_limbo_for_test(false);
    sim.substrate.entities.insert(e);
    sim.set_next_stable_object_id_for_test(sim.next_stable_object_id().max(id + 1));
    id
}
#[test]
fn shared_ids_logic_snapshot_and_parent_limbo_retire_the_independent_child() {
    let rules = rules();
    let mut sim = Simulation::with_seed(9);
    let p = parent(&mut sim, EntityCategory::Structure);
    construct_spotlight(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        *sim.object_placement_scope_depth,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.resolved_terrain.as_ref(),
        &sim.shared_cell_dummy,
        sim.smudge_grid.as_ref(),
        sim.session.binary_frame(),
        p,
        &rules,
    );
    let id = sim
        .substrate
        .entities
        .get(p)
        .unwrap()
        .building
        .building_light
        .light()
        .unwrap();
    assert!(id > p);
    assert_eq!(
        classify_object(
            &sim.substrate.logic,
            &sim.substrate.entities,
            &sim.substrate.anims,
            &sim.substrate.voxel_anims,
            &sim.substrate.spotlights,
            &sim.substrate.particle_systems,
            &sim.terrain_objects,
            &sim.projectiles,
            &sim.waves,
            sim.smudge_grid.as_ref(),
            id
        ),
        Some(super::super::substrate::ObjectKind::Spotlight)
    );
    assert!(sim.substrate.logic.as_slice().contains(&id));
    debug_assert_logic_membership_consistent(
        &sim.substrate.logic,
        &sim.substrate.entities,
        &sim.substrate.anims,
        &sim.substrate.voxel_anims,
        &sim.substrate.spotlights,
        &sim.substrate.particle_systems,
        &sim.terrain_objects,
        &sim.projectiles,
        &sim.waves,
        sim.smudge_grid.as_ref(),
    );
    set_spotlight_behavior(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &mut sim.substrate.spotlights,
        &sim.interner,
        &sim.house_alliances,
        sim.resolved_terrain.as_ref(),
        &sim.shared_cell_dummy,
        id,
        0x100,
    );
    let state = sim.substrate.spotlights.get(id).unwrap().clone();
    let bytes = GameSnapshot::save(&sim, 0, 0, "searchlight", 0);
    let mut loaded = GameSnapshot::load(&bytes).unwrap().sim;
    loaded.restore_after_snapshot_load().unwrap();
    assert_eq!(loaded.substrate.spotlights.get(id), Some(&state));
    debug_assert_logic_membership_consistent(
        &loaded.substrate.logic,
        &loaded.substrate.entities,
        &loaded.substrate.anims,
        &loaded.substrate.voxel_anims,
        &loaded.substrate.spotlights,
        &loaded.substrate.particle_systems,
        &loaded.terrain_objects,
        &loaded.projectiles,
        &loaded.waves,
        loaded.smudge_grid.as_ref(),
    );
    loaded.destroy_spotlight_for_parent(p, UninitContext::new(&rules));
    assert!(!loaded.substrate.spotlights.contains_key(id));
    assert!(!loaded.substrate.logic.as_slice().contains(&id));
    assert_eq!(
        loaded
            .substrate
            .entities
            .get(p)
            .unwrap()
            .building
            .building_light
            .light(),
        None
    );
}

fn map(event: i32, action: i32, value: i32) -> crate::map::map_file::MapFile {
    crate::map::map_file::MapFile::from_bytes(format!("[Map]\nTheater=TEMPERATE\nSize=0,0,2,1\nLocalSize=0,0,2,1\n[IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n[Basic]\nNewINIFormat=4\n[Triggers]\nT=Neutral,<none>,Light,0,1,1,1,0\nU=Neutral,<none>,Other,0,1,1,1,0\n[Events]\nT=1,{event},0,0\nU=1,35,0,0\n[Actions]\nT=1,{action},0,{value},0,0,0,0,A\nU=1,56,0,1,0,0,0,0,A\n[Tags]\nTAG=0,Light,T\nOTHER=0,Other,U\n[VariableNames]\n0=Seen,0\n1=Other,0\n").as_bytes()).unwrap()
}
fn init(sim: &mut Simulation, map: &crate::map::map_file::MapFile) {
    initialize_trigger_definitions(
        &sim.session,
        &mut sim.trigger_runtime,
        map,
        &crate::rules::team_ai_ini::TeamAiIniRegistry::default(),
        None,
        None,
        None,
    );
    classify_map_triggers(
        &sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.houses,
        &mut sim.trigger_runtime,
        crate::rules::ruleset::RuleSet::empty_for_test(),
    );
    sim.session.publish_started();
}
#[test]
fn spotlight_action52_counts_only_matching_live_trigger_buildings_and_keeps_full_scalar() {
    for mode in [0, 256, -7, 3] {
        let rules = rules();
        let mut sim = Simulation::with_seed(8);
        let first = parent(&mut sim, EntityCategory::Structure);
        sim.substrate
            .entities
            .get_mut(first)
            .unwrap()
            .lifecycle
            .set_cell_marked_for_test(true);
        construct_spotlight(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            *sim.object_placement_scope_depth,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &mut sim.waves,
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            sim.smudge_grid.as_ref(),
            sim.session.binary_frame(),
            first,
            &rules,
        );
        let second = parent_id(&mut sim, EntityCategory::Structure, 3);
        sim.substrate
            .entities
            .get_mut(second)
            .unwrap()
            .lifecycle
            .set_cell_marked_for_test(true);
        construct_spotlight(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            *sim.object_placement_scope_depth,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &mut sim.waves,
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            sim.smudge_grid.as_ref(),
            sim.session.binary_frame(),
            second,
            &rules,
        );
        let a = sim
            .substrate
            .entities
            .get(first)
            .unwrap()
            .building
            .building_light
            .light()
            .unwrap();
        let b = sim
            .substrate
            .entities
            .get(second)
            .unwrap()
            .building
            .building_light
            .light()
            .unwrap();
        let map = map(13, 52, mode);
        init(&mut sim, &map);
        attach_object_trigger_tag(
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.trigger_runtime,
            first,
            Some("TAG"),
        );
        attach_object_trigger_tag(
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.trigger_runtime,
            second,
            Some("OTHER"),
        );
        sim.advance_triggers(&rules, None, &mut super::super::FrameEffects::default());
        assert_eq!(sim.substrate.spotlights.get(a).unwrap().mode, mode);
        assert_eq!(sim.substrate.spotlights.get(b).unwrap().mode, 1);
    }
}
#[test]
fn spotlight_event35_uses_child_ground_lists_mode_gate_and_synchronous_tag_action() {
    for (mode, layer, offset, seen) in [
        (1, MovementLayer::Ground, 0, true),
        (1, MovementLayer::Bridge, 0, false),
        (2, MovementLayer::Ground, 0, false),
        (1, MovementLayer::Ground, 300, false),
    ] {
        let rules = rules();
        let mut sim = Simulation::with_seed(8);
        let p = parent(&mut sim, EntityCategory::Structure);
        construct_spotlight(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            *sim.object_placement_scope_depth,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &mut sim.waves,
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            sim.smudge_grid.as_ref(),
            sim.session.binary_frame(),
            p,
            &rules,
        );
        let id = sim
            .substrate
            .entities
            .get(p)
            .unwrap()
            .building
            .building_light
            .light()
            .unwrap();
        let c = sim.substrate.spotlights.get(id).unwrap().coord;
        let enemy = sim.interner.intern("Enemy");
        let ty = sim.interner.intern("TANK");
        let mut unit = GameEntity::new_at_frame_zero_for_test(
            3,
            0,
            0,
            0,
            0,
            enemy,
            Health::new(0),
            ty,
            EntityCategory::Unit,
            0,
            3,
            false,
        );
        let at = [c[0] + offset, c[1], c[2]];
        unit.position
            .put_location(crate::sim::components::DriveCoord {
                x: at[0],
                y: at[1],
                z: at[2],
            });
        sim.substrate.entities.insert(unit);
        set_next_stable_object_id_for_test(&mut sim.substrate.next_stable_object_id, 4);
        sim.substrate.occupancy.add(
            (at[0] >> 8) as u16,
            (at[1] >> 8) as u16,
            3,
            layer,
            None,
            crate::sim::occupancy::CellListInsertion::PrependNonBuilding,
        );
        let map = map(35, 56, 0);
        init(&mut sim, &map);
        attach_object_trigger_tag(
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.trigger_runtime,
            p,
            Some("TAG"),
        );
        set_spotlight_behavior(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &mut sim.substrate.spotlights,
            &sim.interner,
            &sim.house_alliances,
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            id,
            mode,
        );
        sim.object_ai_visit_one(
            id,
            Some(&rules),
            &mut super::super::techno_ai::ObjectAiCtx::default(),
        );
        assert_eq!(
            trigger_local_is_set_for_test(&sim.trigger_runtime, 0),
            seen,
            "mode{mode} layer{layer:?} offset{offset}"
        );
        assert_eq!(
            tag_dispatch_trace_for_test(&sim.trigger_runtime)
                .iter()
                .any(|&(_, kind)| kind == 35),
            seen
        );
    }
}
#[test]
fn spotlight_real_building_unlimbo_registers_the_child_and_limbo_cleans_both_owners() {
    use crate::sim::superweapon::chronosphere_tests::{place, world_with};
    let (rules, mut sim, _) = world_with(rules(), 64, &[]);
    let p = place(&mut sim, &rules, "LIGHT", (20, 20), 0, false, false);
    let id = sim
        .substrate
        .entities
        .get(p)
        .unwrap()
        .building
        .building_light
        .light()
        .expect("successful Building Unlimbo constructs its child");
    assert!(id > p);
    assert!(sim.substrate.spotlights.get(id).unwrap().in_logic_vector);
    let order = sim.substrate.logic.as_slice();
    assert!(
        order.iter().position(|&x| x == id).unwrap() < order.iter().position(|&x| x == p).unwrap()
    );
    sim.uninit_with_context(p, UninitContext::new(&rules));

    let light = sim
        .substrate
        .spotlights
        .get(id)
        .expect("deleted at the drain");
    assert!(!light.alive && !light.in_logic_vector);
    assert!(!sim.substrate.logic.as_slice().contains(&id));
    assert!(!sim.display_layers().ordered_ids().any(|&x| x == id));
    assert!(sim.substrate.spotlights.order.contains(&id));
    assert!(
        sim.substrate
            .pending_delete
            .object_tickets()
            .any(|i| i == id)
    );
    assert!(
        building_spotlight(
            &sim.substrate.entities,
            &sim.substrate.spotlights,
            &sim.interner,
            &sim.fog,
            sim.resolved_terrain.as_ref(),
            &sim.power_states,
            sim.session.binary_frame(),
            id,
            None,
            &rules
        )
        .is_none()
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(p)
            .unwrap()
            .building
            .building_light
            .light(),
        None
    );
    debug_assert_logic_membership_consistent(
        &sim.substrate.logic,
        &sim.substrate.entities,
        &sim.substrate.anims,
        &sim.substrate.voxel_anims,
        &sim.substrate.spotlights,
        &sim.substrate.particle_systems,
        &sim.terrain_objects,
        &sim.projectiles,
        &sim.waves,
        sim.smudge_grid.as_ref(),
    );

    let q = place(&mut sim, &rules, "LIGHT", (30, 30), 0, false, false);
    let second = sim
        .substrate
        .entities
        .get(q)
        .unwrap()
        .building
        .building_light
        .light()
        .unwrap();
    assert!(sim.substrate.spotlights.get(second).unwrap().increasing);
    sim.process_pending_delete();
    assert!(!sim.substrate.spotlights.contains_key(id));
    assert_eq!(sim.substrate.spotlights.order, [second]);
    assert!(sim.substrate.spotlights.get(second).unwrap().alive);
}
#[test]
fn spotlight_tracking_selects_first_nearest_enemy_and_expiry_clears_the_pointer() {
    let rules = rules();
    let mut sim = Simulation::with_seed(8);
    let p = parent(&mut sim, EntityCategory::Structure);
    construct_spotlight(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        *sim.object_placement_scope_depth,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.resolved_terrain.as_ref(),
        &sim.shared_cell_dummy,
        sim.smudge_grid.as_ref(),
        sim.session.binary_frame(),
        p,
        &rules,
    );
    let id = sim
        .substrate
        .entities
        .get(p)
        .unwrap()
        .building
        .building_light
        .light()
        .unwrap();
    let c = sim.substrate.spotlights.get(id).unwrap().coord;
    for (unit_id, house) in [(3, "Enemy"), (4, "Enemy"), (5, "Americans")] {
        let owner = sim.interner.intern(house);
        let ty = sim.interner.intern("TANK");
        let mut e = GameEntity::new_at_frame_zero_for_test(
            unit_id,
            0,
            0,
            0,
            0,
            owner,
            Health::new(0),
            ty,
            EntityCategory::Unit,
            0,
            3,
            false,
        );
        e.position.put_location(crate::sim::components::DriveCoord {
            x: c[0],
            y: c[1],
            z: c[2],
        });
        sim.substrate.entities.insert(e);
        sim.substrate.occupancy.add(
            (c[0] / 256) as u16,
            (c[1] / 256) as u16,
            unit_id,
            MovementLayer::Ground,
            None,
            crate::sim::occupancy::CellListInsertion::PrependNonBuilding,
        );
    }
    set_next_stable_object_id_for_test(&mut sim.substrate.next_stable_object_id, 6);
    set_spotlight_behavior(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &mut sim.substrate.spotlights,
        &sim.interner,
        &sim.house_alliances,
        sim.resolved_terrain.as_ref(),
        &sim.shared_cell_dummy,
        id,
        3,
    );
    assert_eq!(sim.substrate.spotlights.get(id).unwrap().target, Some(4));
    set_spotlight_behavior(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &mut sim.substrate.spotlights,
        &sim.interner,
        &sim.house_alliances,
        sim.resolved_terrain.as_ref(),
        &sim.shared_cell_dummy,
        id,
        2,
    );
    assert_eq!(sim.substrate.spotlights.get(id).unwrap().target, Some(4));
    sim.notify_pointer_expired(4, UninitContext::new(&rules));
    assert_eq!(sim.substrate.spotlights.get(id).unwrap().target, None);

    let light = sim.substrate.spotlights.get_mut(id).unwrap();
    light.mode = 3;
    light.angle = NativeF64Bits::from_bits(0x3ff0000000000000);
    let before = light.coord;
    sim.visit_spotlight(id, &rules, UninitContext::new(&rules));
    let light = sim.substrate.spotlights.get(id).unwrap();
    assert_eq!(
        (light.mode, light.angle.bits(), light.coord),
        (1, 0, before)
    );
}

#[test]
fn ares_spotlighted_technos_get_their_light_at_unlimbo() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=TANK\n[TANK]\nStrength=100\nHasSpotlight=yes\n\
         [BuildingTypes]\n0=LIGHT\n[LIGHT]\nHasSpotlight=yes\nStrength=100\nFoundation=1x1\n",
    ))
    .unwrap();
    let mut sim = Simulation::with_seed(9);
    intern_rule_type_ids(&mut sim.interner, &rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    let tank = sim
        .spawn_object("TANK", "Americans", 5, 5, 0, &rules)
        .unwrap();
    let light = sim
        .spawn_object("LIGHT", "Americans", 9, 9, 0, &rules)
        .unwrap();
    for parent in [tank, light] {
        assert!(
            sim.substrate
                .entities
                .get(parent)
                .unwrap()
                .building
                .building_light
                .light()
                .is_some(),
            "{parent}"
        );
    }
    assert_eq!(sim.substrate.spotlights.objects.len(), 2);
}

#[test]
fn an_infinite_spotlight_acceleration_sweeps_as_the_masked_fpu_does() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nSpotlightAcceleration=1e999\n",
    ))
    .unwrap();
    let mut light = Spotlight {
        stable_id: 1,
        native_id: 1,
        coord: [0; 3],
        pivot: [0; 3],
        endpoint: [0; 3],
        angle: NativeF64Bits::POSITIVE_ZERO,
        rate: NativeF64Bits::POSITIVE_ZERO,
        increasing: true,
        mode: 1,
        target: None,
        parent: None,
        alive: true,
        in_logic_vector: false,
    };
    advance_angle(&mut light, rules.general.spotlight);
    assert_eq!(light.rate.bits(), f64::INFINITY.to_bits());
    advance_angle(&mut light, rules.general.spotlight);
    assert_eq!(light.angle.bits(), f64::INFINITY.to_bits());
    assert_eq!(light.rate, NativeF64Bits::POSITIVE_ZERO);
    assert!(!light.increasing);
}

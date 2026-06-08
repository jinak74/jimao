use super::ai::{
    AnimBoundary, advance_anim_boundary, native_loop_remaining, trailer_cadence_matches,
};
use super::*;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::sim::anim_class::EffectAnims;
use crate::sim::anim_class::ai::switch_anim_type;
use crate::sim::anim_class::damage_fire::update_building_damage_fire;
use crate::sim::anim_class::lifecycle::anim_absolute_coord;
use crate::sim::anim_class::lifecycle::anim_display_layer;
use crate::sim::anim_class::lifecycle::anim_owner_coords;
use crate::sim::anim_class::lifecycle::anim_pointer_expired;
use crate::sim::anim_class::lifecycle::destroy_anim;
use crate::sim::anim_class::lifecycle::destroy_anim_with_context;
use crate::sim::anim_class::lifecycle::detach_anim_from_owner;
use crate::sim::anim_class::lifecycle::presentation_anims;
use crate::sim::anim_class::lifecycle::scalar_delete_anim;
use crate::sim::anim_class::lifecycle::set_anim_owner_object;
use crate::sim::anim_class::lifecycle::submit_anim_display;
use crate::sim::anim_class::spawn::scalar_delete_load_terrain_anims;
use crate::sim::anim_class::spawn::spawn_anim_at_world_with_constructor;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::anim_class::spawn::spawn_anim_object;
use crate::sim::anim_class::spawn::spawn_combat_explosion_anim;
use crate::sim::anim_class::spawn::spawn_combat_explosion_anim_with_z_adjust;
use crate::sim::anim_class::store::present_effect_anims;
use crate::sim::combat::Health;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::game_entity::GameEntity;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::next_native_runtime_id;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::projectile::ProjectileStore;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::classify_map_triggers;
use crate::sim::trigger_runtime::initialize_trigger_definitions;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::conceal_anim;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::picture_draw_order;
use crate::sim::world::rebuild_logic_membership;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::resubmit_entity_display_for_test;
use crate::sim::world::retain_process_state_for_load;
use crate::sim::world::rng_state;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::set_next_stable_object_id_for_test;
#[path = "make_infantry_tests.rs"]
mod make_infantry;
#[path = "owner_attachment_tests.rs"]
mod owner_attachment;

#[test]
#[cfg(feature = "phobos")]
fn hide_if_no_ore_threshold_moves_the_value_cut_off() {
    use crate::sim::overlay_grid::OverlayGrid;
    use crate::sim::world::Simulation;

    let ini = IniFile::from_str(&format!(
        "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n{}",
        crate::sim::tiberium::test_support::tiberium_rules_text(),
    ));
    let mut rules = RuleSet::from_ini(&ini).expect("twinkle rules");
    let mut art = ArtRegistry::from_ini(&IniFile::from_str(
        "[TWNK1]\nLoopCount=-1\nDetailLevel=2\nHideIfNoOre=true\n\
         HideIfNoOre.Threshold=-60\nRate=450\n",
    ));
    art.bind_anim_frame_count_for_test("TWNK1", 8);
    rules.replace_art_registry_for_test(art);
    let overlays = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(&ini, None);

    let hidden_over = |density: u8| {
        let mut sim = Simulation::new();
        sim.session.set_map_width_for_test(16);
        sim.session.set_map_height_for_test(16);
        let mut grid = OverlayGrid::new(16, 16);
        grid.place_overlay(8, 8, overlays.id_for_name("TIB01").unwrap(), density);
        *sim.overlay_grid_mut_for_test() = Some(grid);
        let type_id = sim.interner.intern("TWNK1");
        let id = spawn_anim_at_world(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            AnimClassSpawnDescriptor {
                loop_count: -1,
                ..runtime_descriptor(type_id, 0)
            },
            AnimWorldCoord {
                x: 8 * 256 + 128,
                y: 8 * 256 + 128,
                z: 0,
            },
        )
        .expect("the twinkle constructs");
        sim.visit_anim(
            id,
            &rules,
            Some(&overlays),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
        sim.anim(id)
            .expect("the looping twinkle survives its visit")
            .draw_runtime
            .hidden
    };

    assert!(hidden_over(1), "50 <= abs(-60) hides the twinkle");
    assert!(!hidden_over(4), "125 > 60 leaves it drawing");
}

#[test]
fn building_uninit_expires_attached_fires_then_limbo_uninits_them_and_survives_save() {
    let (mut sim, rules, building_id) = damage_fire_fixture(false);
    sim.substrate
        .entities
        .get_mut(building_id)
        .unwrap()
        .health
        .set_for_test(50);
    update_building_damage_fire(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        building_id,
        &rules,
    );
    let ids = sim
        .entities()
        .get(building_id)
        .unwrap()
        .damage_fires
        .anim_ids;

    for id in ids.into_iter().flatten() {
        set_anim_owner_object(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            id,
            Some(building_id),
            &rules,
        );
    }
    let coords: Vec<_> = ids
        .iter()
        .flatten()
        .map(|id| (*id, sim.anim(*id).unwrap().world_coord))
        .collect();
    sim.sound_events.clear_for_test();
    sim.uninit_with_rules(building_id, &rules);

    assert!(matches!(
        sim.sound_events.as_slice().last(),
        Some(SimSoundEvent::GattlingLoopRelease { owner })
            if *owner == crate::sim::combat::gattling::gattling_sound_owner(building_id)
    ));
    assert!(
        sim.entities()
            .get(building_id)
            .unwrap()
            .damage_fires
            .anim_ids
            .iter()
            .all(Option::is_none)
    );
    for (id, coord) in &coords {
        let anim = sim.anim(*id).unwrap();
        assert_eq!(anim.world_coord, *coord);
        assert_eq!(anim.owner_entity, None);
        assert!(anim.runtime.inactive);
        assert_eq!(anim.damage_fire_slot, None);
        assert!(sim.substrate.pending_delete.contains_object(id));
        assert_eq!(sim.substrate.display.layer_of(*id), None);
        assert!(sim.sound_events.iter().any(|event| matches!(event,
            SimSoundEvent::ObjectSoundReleased { owner } if *owner == *id)));
    }
    *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    let hash = sim.state_hash();
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "building-expiry", 0);
    sim = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    sim.restore_after_snapshot_load().unwrap();
    assert_eq!(sim.state_hash(), hash);
    sim.process_pending_delete();
    assert!(sim.entities().get(building_id).is_none());
    for (id, _) in coords {
        assert!(sim.anim(id).is_none());
    }
}

#[test]
fn next_takes_the_new_start_as_its_value_and_keeps_the_step() {
    let rules = runtime_rules(
        "[A]\nReverse=yes\nNext=A_NEXT\n[A_NEXT]\nStart=3\n",
        &[("A", 10), ("A_NEXT", 10)],
    );
    let mut sim = Simulation::with_seed(0);
    let type_id = sim.interner.intern("A");
    let id = spawn_anim_at_world(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        runtime_descriptor(type_id, 0),
        AnimWorldCoord {
            x: 2816,
            y: 2944,
            z: 0,
        },
    )
    .unwrap();
    assert_eq!(sim.anim(id).unwrap().runtime.frame_step, -1);
    switch_anim_type(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        id,
        "A_NEXT",
        &rules,
        None,
    );
    let runtime = &sim.anim(id).unwrap().runtime;
    assert_eq!((runtime.current_frame, runtime.frame_step), (3, -1));
}

#[test]
fn gsi_13_04_signed_constructor_loop_preserves_negative_one_distinction() {
    assert_eq!(native_loop_remaining(0, 1), 1);
    assert_eq!(native_loop_remaining(1, 1), 1);
    assert_eq!(native_loop_remaining(2, 1), 2);
    assert_eq!(native_loop_remaining(-1, 1), u8::MAX);
    assert_eq!(native_loop_remaining(128, 2), 1);
    assert_eq!(native_loop_remaining(-1, -1), u8::MAX);
    assert_eq!(native_loop_remaining(-1, 255), 1);
}

#[test]
fn trailer_separation_spawns_on_signed_multiples_and_never_divides_by_zero() {
    assert!(!trailer_cadence_matches(0, 0, false));
    assert!(trailer_cadence_matches(7, 1, false));
    assert!(trailer_cadence_matches(6, 3, false));
    assert!(!trailer_cadence_matches(7, 3, false));
    assert!(trailer_cadence_matches(6, -3, false));
    assert!(!trailer_cadence_matches(7, -3, false));

    assert!(!trailer_cadence_matches(6, -3, true));
    assert!(trailer_cadence_matches(6, 3, true));
}

fn damage_fire_fixture(can_be_occupied: bool) -> (Simulation, RuleSet, u64) {
    damage_fire_fixture_with_strength(can_be_occupied, 100)
}

fn damage_fire_fixture_with_strength(
    can_be_occupied: bool,
    strength: i32,
) -> (Simulation, RuleSet, u64) {
    damage_fire_fixture_with_offsets(
        can_be_occupied,
        strength,
        "DamageFireOffset0=-24,-1\nDamageFireOffset1=64,36\n",
    )
}

fn damage_fire_fixture_with_offsets(
    can_be_occupied: bool,
    strength: i32,
    offsets: &str,
) -> (Simulation, RuleSet, u64) {
    let rules_ini = IniFile::from_str(&format!(
        "[BuildingTypes]\n0=TESTBLD\n\n\
         [TESTBLD]\nStrength={strength}\nImage=TESTART\nCanBeOccupied={}\n\n\
         [General]\nDamageFireTypes=FIRE01,FIRE02,FIRE03\n\n\
         [AudioVisual]\nConditionYellow=50%\nConditionRed=25%\n",
        if can_be_occupied { "yes" } else { "no" },
    ));
    let art_ini = IniFile::from_str(&format!(
        "[TESTART]\nFoundation=4x4\n{offsets}\n\
         [FIRE01]\nRate=450\nLoopCount=-1\nStartSound=BuildingFireBig\n\n\
         [FIRE02]\nRate=450\nLoopCount=-1\nStartSound=BuildingFireMed\n\n\
         [FIRE03]\nRate=450\nLoopCount=-1\nStartSound=BuildingFireSmall\n",
    ));
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini)
        .expect("damage-fire rules and ART");
    let mut art = ArtRegistry::from_ini(&art_ini);
    art.bind_anim_frame_count_for_test("FIRE01", 30);
    art.bind_anim_frame_count_for_test("FIRE02", 64);
    art.bind_anim_frame_count_for_test("FIRE03", 30);
    rules.install_art_fixture(art);

    let mut sim = Simulation::new();
    let owner = sim.interner.intern("A");
    let type_ref = sim.interner.intern("TESTBLD");
    for name in ["FIRE01", "FIRE02", "FIRE03"] {
        sim.interner.intern(name);
    }
    let id = sim.substrate.allocate_stable_id();
    let mut building = GameEntity::new_at_frame_zero_for_test(
        id,
        10,
        10,
        0,
        0,
        owner,
        Health::new(100),
        type_ref,
        EntityCategory::Structure,
        0,
        5,
        false,
    );
    building
        .seldom
        .type_facts
        .set_foundation_for_test("4x4".to_string().into());
    sim.substrate.entities.insert(building);
    sim.reveal(id);
    (sim, rules, id)
}

#[test]
fn a_zero_damage_fire_offset_ends_the_fires() {
    let (mut sim, rules, id) = damage_fire_fixture_with_offsets(
        false,
        100,
        "DamageFireOffset0=-24,-1\nDamageFireOffset1=0,0\nDamageFireOffset2=64,36\n",
    );
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .health
        .set_for_test(10);
    update_building_damage_fire(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        id,
        &rules,
    );
    let fires = &sim.substrate.entities.get(id).unwrap().damage_fires;
    assert!(fires.active);
    let slots: Vec<bool> = fires.anim_ids.iter().map(Option::is_some).collect();
    assert_eq!(
        slots,
        [true, false, false, false, false, false, false, false]
    );
}

fn runtime_rules(art_text: &str, frame_counts: &[(&str, i32)]) -> RuleSet {
    let art_ini = IniFile::from_str(art_text);
    let animations: String = art_ini
        .section_names()
        .iter()
        .enumerate()
        .map(|(index, name)| format!("{index}={name}\n"))
        .collect();

    let sounds: Vec<&str> = art_ini
        .section_names()
        .iter()
        .filter_map(|name| art_ini.section(name))
        .flat_map(|section| {
            ["StartSound", "Report", "StopSound"].map(|key| section.get_for_test(key))
        })
        .flatten()
        .collect();
    let mut rules = RuleSet::from_ini_with_fixed_art_and_sounds_for_test(
        &IniFile::from_str(&format!(
            "[General]\nDamageFireTypes=\n\n[AudioVisual]\nConditionYellow=50%\nConditionRed=25%\n\n\
             [Animations]\n{animations}"
        )),
        &art_ini,
        &sounds,
    )
    .unwrap();
    let mut art = ArtRegistry::from_ini(&art_ini);
    for &(name, frames) in frame_counts {
        art.bind_anim_frame_count_for_test(name, frames);
    }
    rules.install_art_fixture(art);
    rules
}

fn runtime_descriptor(type_name: InternedId, delay: u16) -> AnimClassSpawnDescriptor {
    AnimClassSpawnDescriptor {
        type_name,
        rx: 0,
        ry: 0,
        sub_x: crate::util::fixed_math::SIM_ZERO,
        sub_y: crate::util::fixed_math::SIM_ZERO,
        z: 0,
        delay,
        loop_count: 1,
        draw_flags: TRAILER_DRAW_FLAGS,
        z_adjust: 0,
        reverse: false,
        use_cell_drawer: false,
        terrain_attached: false,
        draw_runtime: AnimDrawRuntime::default(),
        owner: None,
    }
}

#[test]
fn gsi_04_12_anim_make_infantry_ini_preserves_native_default_and_signed_value() {
    let rules = runtime_rules(
        "[DEFAULT]\nRate=900\nEnd=1\n\n[EXPLICIT]\nRate=900\nEnd=1\nMakeInfantry=-2\n",
        &[("DEFAULT", 1), ("EXPLICIT", 1)],
    );

    assert_eq!(
        rules
            .art()
            .anim_runtime_config("DEFAULT")
            .unwrap()
            .make_infantry,
        -1
    );
    assert_eq!(
        rules
            .art()
            .anim_runtime_config("EXPLICIT")
            .unwrap()
            .make_infantry,
        -2
    );
}

#[test]
fn a_negative_random_loop_delay_holds_the_anim() {
    let rules = runtime_rules(
        "[LOOPER]\nRate=900\nEnd=2\nLoopCount=-1\nRandomLoopDelay=-3,-3\n",
        &[("LOOPER", 2)],
    );
    let mut sim = Simulation::new();
    let type_name = sim.interner.intern("LOOPER");
    let id = spawn_anim_object(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        AnimClassSpawnDescriptor {
            loop_count: -1,
            ..runtime_descriptor(type_name, 0)
        },
    )
    .expect("bound art constructs");
    for frame in 1..40 {
        sim.session.set_binary_frame_for_test(frame);
        sim.visit_anim(
            id,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    }
    let delay = sim.anim(id).unwrap().runtime.delay_remaining;
    assert!(delay < -3, "the pause counts on down, got {delay}");
}

#[test]
fn delayed_anim_plays_its_report_when_the_delay_expires() {
    let rules = runtime_rules(
        "[TWLT036]\nTranslucent=yes\nReport=Explosion06\nEnd=8\n",
        &[("TWLT036", 8)],
    );
    let mut sim = Simulation::new();
    let type_name = sim.interner.intern("TWLT036");
    let descriptor = AnimClassSpawnDescriptor {
        delay: 2,
        ..AnimClassSpawnDescriptor::new(
            type_name,
            7,
            9,
            crate::util::lepton::CELL_CENTER_LEPTON,
            crate::util::lepton::CELL_CENTER_LEPTON,
            0,
        )
    };
    let id = spawn_anim_object(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        descriptor,
    )
    .expect("bound art constructs");
    let starts = |sim: &Simulation| {
        sim.sound_events
            .iter()
            .filter(|event| {
                matches!(event, SimSoundEvent::AnimationStarted { anim_id, .. } if *anim_id == id)
            })
            .count()
    };
    assert_eq!(
        starts(&sim),
        0,
        "a delayed constructor does not reach Start"
    );
    assert!(!sim.anim(id).unwrap().start_sound_active);

    sim.visit_anim(
        id,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    sim.visit_anim(
        id,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    assert_eq!(sim.anim(id).unwrap().runtime.delay_remaining, 1);
    assert_eq!(starts(&sim), 0);

    sim.visit_anim(
        id,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    assert_eq!(sim.anim(id).unwrap().runtime.delay_remaining, 0);
    assert_eq!(starts(&sim), 1, "the expiring visit runs Start");
    assert_eq!(
        sim.anim(id).unwrap().runtime.current_frame,
        0,
        "and returns before advancing a frame"
    );

    sim.visit_anim(
        id,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    assert_eq!(starts(&sim), 1, "Start runs once per delay");
}

#[test]
fn a_ground_presentation_anim_sorts_among_the_ground_members() {
    use crate::sim::world::display_layers::DisplayLayer;
    let rules = runtime_rules("[PUFF]\nEnd=8\nLayer=Ground\n", &[("PUFF", 8)]);
    let zero = crate::util::fixed_math::SIM_ZERO;
    let mut sim = Simulation::new();
    present_effect_anims(&mut sim.effect_anims);
    let type_id = sim.interner.intern("PUFF");
    let near = spawn_combat_explosion_anim(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &sim.houses,
        &sim.effect_anims,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        type_id,
        1,
        1,
        zero,
        zero,
        0,
        0,
    )
    .unwrap();
    let far = spawn_combat_explosion_anim(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &sim.houses,
        &sim.effect_anims,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        type_id,
        10,
        10,
        zero,
        zero,
        0,
        0,
    )
    .unwrap();

    let point = crate::sim::projectile::ProjectileCoord::new(1000, 1000, 0);
    let packet = crate::sim::combat::detonation_anim::placed_effect(type_id, point);
    crate::sim::world::damage_consequences::admit_explosion_effect(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.houses,
        &sim.effect_anims,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        packet,
    );
    let (puff, layer) = presentation_anims(&sim.substrate.anims).next().unwrap();
    assert_eq!(layer, DisplayLayer::GROUND);
    let ground: Vec<u64> = picture_draw_order(
        &sim.substrate.display,
        &sim.substrate.entities,
        &sim.substrate.anims,
        &sim.substrate.particle_systems,
        &sim.interner,
        &sim.terrain_objects,
        Some(&rules),
    )
    .into_iter()
    .filter(|&(layer, _)| layer == DisplayLayer::GROUND)
    .map(|(_, id)| id)
    .collect();
    assert_eq!(ground, [near, puff, far]);
}

#[test]
fn only_an_unkept_picture_only_impact_is_a_presentation_anim() {
    let rules = runtime_rules("[PUFF]\nEnd=8\n", &[("PUFF", 8)]);
    let point = crate::sim::projectile::ProjectileCoord::new(1000, 1000, 0);

    let mut native = Simulation::new();
    let type_id = native.interner.intern("PUFF");
    let packet = crate::sim::combat::detonation_anim::placed_effect(type_id, point);
    crate::sim::world::damage_consequences::admit_explosion_effect(
        native.object_placement_scope_depth(),
        &mut native.substrate,
        &mut native.interner,
        &mut native.terrain_objects,
        &native.ore_growth_config,
        &mut native.ore_growth_state,
        &native.session,
        &mut native.scenario_rng,
        &mut native.native_unique_ids,
        &mut native.lifecycle_test_events,
        &mut native.sound_events,
        &mut native.projectiles,
        &mut native.waves,
        &mut native.houses,
        &native.effect_anims,
        &mut native.resolved_terrain,
        &native.shared_cell_dummy,
        &mut native.overlay_grid,
        &mut native.smudge_grid,
        &mut native.dirty_cells,
        &mut native.alpha_shapes,
        &rules,
        packet,
    );
    assert_eq!(native.anims().count(), 1, "in the Anim array, as gamemd's");
    assert_eq!(presentation_anims(&native.substrate.anims).count(), 0);

    let mut sim = Simulation::new();
    present_effect_anims(&mut sim.effect_anims);
    let type_id = sim.interner.intern("PUFF");
    let packet = crate::sim::combat::detonation_anim::placed_effect(type_id, point);
    crate::sim::world::damage_consequences::admit_explosion_effect(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.houses,
        &sim.effect_anims,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        packet,
    );
    assert_eq!(sim.anims().count(), 0, "not in the Anim array");
    assert_eq!(presentation_anims(&sim.substrate.anims).count(), 1);

    let zero = crate::util::fixed_math::SIM_ZERO;
    let kept = spawn_combat_explosion_anim(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &sim.houses,
        &sim.effect_anims,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        type_id,
        3,
        3,
        zero,
        zero,
        0,
        0,
    )
    .unwrap();
    assert!(!sim.anim(kept).unwrap().is_presentation());
    assert_eq!(sim.anims().count(), 1);
}

#[test]
fn signed_impact_packet_keeps_exact_xy_through_explosion_admission() {

    let rules = runtime_rules("[TWLT036]\nEnd=8\nSticky=yes\n", &[("TWLT036", 8)]);
    for (x, y) in [(-257, -511), (-1, 1811), (-128_128, 5248), (2694, 5253)] {
        let mut sim = Simulation::new();
        let type_id = sim.interner.intern("TWLT036");
        let point = crate::sim::projectile::ProjectileCoord::new(x, y, 209);
        let packet = crate::sim::combat::detonation_anim::placed_effect(type_id, point);
        let packed = (packet.rx, packet.ry, packet.sub_x, packet.sub_y);
        crate::sim::world::damage_consequences::admit_explosion_effect(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.houses,
            &sim.effect_anims,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            packet,
        );
        let ids = sim.anims().map(|(id, _)| *id).collect::<Vec<_>>();
        assert_eq!(
            ids.len(),
            1,
            "the real constructor admits the impact packet"
        );
        let coord = anim_absolute_coord(
            &sim.substrate.entities,
            &sim.substrate.anims,
            sim.resolved_terrain.as_ref(),
            ids[0],
        )
        .unwrap();
        assert_eq!(coord, AnimWorldCoord { x, y, z: 209 });
        let (rx, ry, sub_x, sub_y, _) = coord.to_cell_sub_z();
        assert_eq!((rx, ry, sub_x, sub_y), packed);
    }
}

#[test]
fn combat_explosion_z_adjust_and_owner_reach_the_anim() {
    let rules = runtime_rules("[TWLT036]\nEnd=8\n", &[("TWLT036", 8)]);
    let mut sim = Simulation::new();
    let type_id = sim.interner.intern("TWLT036");
    let house = sim.interner.intern("Americans");
    let id = spawn_combat_explosion_anim_with_z_adjust(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &sim.houses,
        &sim.effect_anims,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        type_id,
        1,
        1,
        crate::util::fixed_math::SIM_ZERO,
        crate::util::fixed_math::SIM_ZERO,
        0,
        0,
        7,
        Some(house),
        true,
    )
    .unwrap();
    let anim = sim.anim(id).unwrap();
    assert_eq!(anim.z_adjust, 7);
    assert_eq!(anim.owner_house(), Some(house));
}

#[test]
fn combat_explosion_uses_the_verified_constructor_row_and_plays_report() {

    let rules = runtime_rules(
        "[TWLT036]\nTranslucent=yes\nReport=Explosion06\nEnd=8\n",
        &[("TWLT036", 8)],
    );
    let mut sim = Simulation::new();
    let type_name = sim.interner.intern("TWLT036");

    let id = spawn_combat_explosion_anim(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &sim.houses,
        &sim.effect_anims,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        type_name,
        7,
        9,
        crate::util::fixed_math::SimFixed::from_num(128),
        crate::util::fixed_math::SimFixed::from_num(64),
        3,
        3 * LEVEL_HEIGHT_LEPTONS,
    )
    .expect("bound explosion art constructs an AnimClass");

    let anim = sim.anim(id).expect("explosion is a registered AnimObject");
    assert_eq!(anim.draw_flags, COMBAT_EXPLOSION_DRAW_FLAGS);
    assert_eq!(anim.z_adjust, COMBAT_EXPLOSION_Z_ADJUST);
    assert_eq!(anim.runtime.delay_remaining, 0);
    assert!(!anim.runtime.constructor_reverse);
    assert_eq!(anim.runtime.current_frame, 0);
    assert_eq!(anim.runtime.loop_remaining, 1);
    assert_eq!(anim.owner_entity, None);

    assert!(anim.start_sound_active);
    assert!(
        sim.sound_events.iter().any(|event| matches!(
            event,
            SimSoundEvent::AnimationStarted { anim_id, sound_id, .. }
                if *anim_id == id && sound_id.name_in(&rules) == "EXPLOSION06"
        )),
        "explosion must emit its art `Report=`, got {:?}",
        sim.sound_events
    );

    let coord = anim_absolute_coord(
        &sim.substrate.entities,
        &sim.substrate.anims,
        sim.resolved_terrain.as_ref(),
        id,
    )
    .expect("absolute coordinate");
    assert_eq!(
        coord.to_cell_sub_z(),
        (
            7,
            9,
            crate::util::fixed_math::SimFixed::from_num(128),
            crate::util::fixed_math::SimFixed::from_num(64),
            3
        )
    );
}

#[test]
fn combat_explosion_with_unbound_art_declines_instead_of_panicking() {
    let rules = runtime_rules("[TWLT036]\nEnd=8\n", &[("TWLT036", 8)]);
    let mut sim = Simulation::new();
    let missing = sim.interner.intern("MININUKE - ADDED 11/30");
    assert!(
        spawn_combat_explosion_anim(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &sim.houses,
            &sim.effect_anims,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            missing,
            1,
            1,
            crate::util::fixed_math::SIM_ZERO,
            crate::util::fixed_math::SIM_ZERO,
            0,
            0,
        )
        .is_none()
    );
    assert_eq!(sim.substrate.anims.len(), 0);
    assert!(sim.sound_events.is_empty());
}

#[test]
fn gsi_13_04_draw_and_terrain_attachment_state_roundtrip_and_hash() {
    let rules = runtime_rules("[DRAW]\nRate=900\nEnd=1\n", &[("DRAW", 1)]);
    let mut sim = Simulation::new();
    let mut descriptor = runtime_descriptor(sim.interner.intern("DRAW"), 0);
    descriptor.draw_runtime = AnimDrawRuntime {
        hidden: false,
        special_hidden: true,
        translucency_ramp: 6,
        forced_translucent: true,
    };
    descriptor.use_cell_drawer = true;
    descriptor.terrain_attached = true;
    let draw_runtime = descriptor.draw_runtime;
    let id = spawn_anim_object(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        descriptor,
    )
    .unwrap();
    assert_eq!(sim.anim(id).unwrap().draw_runtime, draw_runtime);

    let serialized = crate::util::save_codec::serialize(&sim.substrate.anims).unwrap();
    let restored: AnimStore = crate::util::save_codec::deserialize(&serialized).unwrap();
    assert_eq!(restored.get(id).unwrap().draw_runtime, draw_runtime);
    assert!(restored.get(id).unwrap().use_cell_drawer);
    assert!(restored.get(id).unwrap().terrain_attached);

    let before = sim.state_hash();
    sim.substrate.anims.get_mut(id).unwrap().terrain_attached = false;
    assert_ne!(sim.state_hash(), before);
}

#[test]
fn anim_store_saves_as_before_and_notes_every_hand_out() {
    #[derive(Serialize)]
    #[serde(rename = "AnimStore")]
    struct Former<'a>(&'a BTreeMap<AnimId, AnimObject>);
    let rules = runtime_rules("[DRAW]\nRate=900\nEnd=1\n", &[("DRAW", 1)]);
    let mut sim = Simulation::new();
    let descriptor = runtime_descriptor(sim.interner.intern("DRAW"), 0);
    let id = spawn_anim_object(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        descriptor,
    )
    .unwrap();
    let store = &mut sim.substrate.anims;
    let former = Former(&store.anims);
    assert_eq!(
        crate::util::save_codec::serialize(&*store).unwrap(),
        crate::util::save_codec::serialize(&former).unwrap()
    );
    assert_eq!(
        serde_json::to_string(&*store).unwrap(),
        serde_json::to_string(&former).unwrap()
    );
    let bytes = crate::util::save_codec::serialize(&*store).unwrap();
    let restored: AnimStore = crate::util::save_codec::deserialize(&bytes).unwrap();
    assert_eq!(
        crate::util::save_codec::serialize(&restored).unwrap(),
        bytes
    );

    let keys = AnimTouchReader::ExpiryListeners;
    assert_eq!(store.take_touched(keys), Touched::All);
    assert!(store.get(id).is_some());
    assert_eq!(store.take_touched(keys), Touched::Ids(Vec::new()));
    store.get_mut(id).unwrap().z_adjust += 1;
    let removed = store.remove(id).unwrap();
    store.insert(removed);
    assert_eq!(store.take_touched(keys), Touched::Ids(vec![id]));
    assert_eq!(store.clone().take_touched(keys), Touched::All);
    let _ = store.values_mut().count();
    assert_eq!(store.take_touched(keys), Touched::All);
}

#[test]
fn runtime_anim_retains_native_identity_and_spends_it_before_asset_failure() {
    let rules = runtime_rules("[LIVE]\nRate=900\nEnd=2\n", &[("LIVE", 2)]);
    let mut sim = Simulation::new();
    *sim.native_unique_ids =
        Some(crate::sim::native_identity::NativeUniqueIdCursor::test_at_current_value(1000));
    let live = sim.interner.intern("LIVE");
    let missing = sim.interner.intern("UNBOUND");
    let rng = sim.scenario_rng.logical_state();
    assert!(
        spawn_anim_object(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            runtime_descriptor(missing, 0)
        )
        .is_err()
    );
    assert_eq!(sim.native_unique_ids.as_ref().unwrap().current_raw(), 1001);
    let id = spawn_anim_object(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        runtime_descriptor(live, 0),
    )
    .unwrap();
    assert_eq!(sim.anim(id).unwrap().native_unique_id, 1002);
    assert_ne!(id as i32, 1002, "stable handles have an independent owner");
    assert_eq!(sim.scenario_rng.logical_state(), rng);
}

#[test]
fn only_random_rate_bouncer_and_meteor_constructors_draw() {
    let rules = runtime_rules(
        "[FLASH]\nEnd=2\n[RATED]\nRandomRate=50,150\nEnd=2\n\
         [BOUNCY]\nBouncer=yes\nEnd=2\n[ROCK]\nIsMeteor=yes\nEnd=2\n",
        &[("FLASH", 2), ("RATED", 2), ("BOUNCY", 2), ("ROCK", 2)],
    );
    let coord = AnimWorldCoord {
        x: 128,
        y: 128,
        z: 20,
    };
    for (name, draws) in [
        ("FLASH", false),
        ("RATED", true),
        ("BOUNCY", true),
        ("ROCK", true),
    ] {
        let config = rules.art().anim_runtime_config(name).unwrap();
        assert_eq!(super::spawn::constructor_draws(config), draws, "{name}");
        let mut rng = crate::sim::rng::SimRng::new(7);
        let before = rng.logical_state();
        let taken = anim_constructor_draws(config, coord, &mut rng).unwrap();

        assert!(draws || rng.logical_state() == before, "{name}");
        assert_eq!(taken != AnimConstructorDraws::default(), draws, "{name}");
    }
}

#[test]
fn preconsumed_anim_constructor_retains_identity_without_redrawing_or_reassigning() {
    let rules = runtime_rules(
        "[DEBRIS]\nRate=900\nRandomRate=50,150\nEnd=2\n",
        &[("DEBRIS", 2)],
    );
    let mut sim = Simulation::new();
    let type_id = sim.interner.intern("DEBRIS");
    let descriptor = runtime_descriptor(type_id, 1);
    let coord = AnimWorldCoord {
        x: 128,
        y: 128,
        z: 20,
    };
    let native_unique_id = next_native_runtime_id(&mut sim.native_unique_ids);
    let mut draws = anim_constructor_draws(
        rules.art().anim_runtime_config("DEBRIS").unwrap(),
        coord,
        &mut sim.scenario_rng,
    )
    .unwrap();
    draws.native_unique_id = Some(native_unique_id);
    let after_draws = sim.scenario_rng.logical_state();
    let next_constructor = next_native_runtime_id(&mut sim.native_unique_ids);
    let id = spawn_anim_at_world_with_constructor(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        descriptor,
        coord,
        AnimConstructorInput::Preconsumed(draws),
    )
    .unwrap();
    assert_eq!(sim.anim(id).unwrap().native_unique_id, native_unique_id);
    assert_eq!(
        sim.native_unique_ids.as_ref().unwrap().current_raw() as i32,
        next_constructor
    );
    assert_eq!(sim.scenario_rng.logical_state(), after_draws);
}

#[test]
fn authored_load_anim_retains_native_id_and_final_scalar_delete_rechecks_compaction() {
    let rules = runtime_rules(
        "[LOADTILE]\nRate=900\nEnd=2\nLoopCount=-1\nStartSound=TileStart\nStopSound=TileStop\n\n\
         [KEEP]\nRate=900\nEnd=2\nLoopCount=-1\n",
        &[("LOADTILE", 2), ("KEEP", 2)],
    );
    let mut sim = Simulation::new();
    let load_type = sim.interner.intern("LOADTILE");
    let keep_type = sim.interner.intern("KEEP");
    let world = AnimWorldCoord {
        x: 384,
        y: 640,
        z: 208,
    };
    let mut first = runtime_descriptor(load_type, 0);
    first.terrain_attached = true;
    first.use_cell_drawer = true;
    let first_id = spawn_anim_at_world_with_constructor(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        first,
        world,
        AnimConstructorInput::AssignedIdentity(1_010_001),
    )
    .expect("first authored load Anim");
    let keep_id = spawn_anim_object(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        runtime_descriptor(keep_type, 0),
    )
    .expect("ordinary retained Anim");
    let mut second = runtime_descriptor(load_type, 0);
    second.terrain_attached = true;
    second.use_cell_drawer = true;
    let second_id = spawn_anim_at_world_with_constructor(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        second,
        world,
        AnimConstructorInput::AssignedIdentity(1_010_002),
    )
    .expect("second authored load Anim");

    assert_eq!(sim.anim(first_id).unwrap().native_unique_id, 1_010_001);
    assert_eq!(sim.anim(second_id).unwrap().native_unique_id, 1_010_002);
    assert!(sim.anim(first_id).unwrap().start_sound_active);

    assert_eq!(
        scalar_delete_load_terrain_anims(
            &mut sim.substrate,
            &mut sim.terrain_objects,
            &mut sim.fog,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.expiry_listeners,
            sim.smudge_grid.as_ref(),
            &mut sim.alpha_shapes
        ),
        2
    );
    assert!(sim.anim(first_id).is_none());
    assert!(sim.anim(second_id).is_none());
    assert!(sim.anim(keep_id).is_some());
    assert_eq!(
        sim.sound_events
            .iter()
            .filter(|event| matches!(event, SimSoundEvent::ObjectSoundReleased { .. }))
            .count(),
        2,
        "final Init scalar deletion suppresses configured StopSound identity"
    );
}

#[test]
fn a_debris_chunk_lands_and_blasts_what_is_under_it() {
    let art_ini = IniFile::from_str(
        "[CHUNK]\nBouncer=yes\nElasticity=0.0\nMaxXYVel=0.5\nMinZVel=25.0\n\
         ExpireAnim=BOOM\nDamage=20\nDamageRadius=80\nWarhead=HE\n\
         LoopEnd=15\nLoopCount=-1\nRandomRate=220,600\n\
         [BOOM]\nRate=900\n",
    );

    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[General]\nDamageFireTypes=\n\
             [AudioVisual]\nConditionYellow=50%\nConditionRed=25%\n\
             [InfantryTypes]\n[VehicleTypes]\n0=TANK\n[AircraftTypes]\n[BuildingTypes]\n\
             [Animations]\n0=CHUNK\n1=BOOM\n\
             [TANK]\nStrength=300\nArmor=heavy\nSpeed=4\n\
             [Warheads]\n0=HE\n\
             [HE]\nCellSpread=.5\nPercentAtMax=.5\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        ),
        &art_ini,
    )
    .unwrap();
    let mut art = ArtRegistry::from_ini(&art_ini);
    art.bind_anim_frame_count_for_test("CHUNK", 30);
    art.bind_anim_frame_count_for_test("BOOM", 17);
    rules.install_art_fixture(art);
    let mut sim = Simulation::with_seed(3);
    let americans = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            americans, 0, None, true, 0, 10,
        ));
    crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
    let tank = sim
        .spawn_object_at_height("TANK", "Americans", 8, 8, 0, 0, &rules)
        .unwrap();
    let chunk_type = sim.interner.intern("CHUNK");
    let center = crate::util::lepton::CELL_CENTER_LEPTON;
    let chunk = spawn_anim_at_world(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        AnimClassSpawnDescriptor {
            delay: 0,
            loop_count: 1,
            draw_flags: 0x600,
            z_adjust: 0,
            reverse: false,
            ..AnimClassSpawnDescriptor::new(chunk_type, 8, 8, center, center, 0)
        },
        AnimWorldCoord {
            x: 8 * 256 + 128,
            y: 8 * 256 + 128,
            z: 20,
        },
    )
    .unwrap();
    let launch = sim
        .anim(chunk)
        .unwrap()
        .bounce
        .expect("a Bouncer= chunk has a body");
    assert_eq!(
        launch.position_leptons().z,
        30,
        "10 leptons above its coordinate"
    );

    let mut landed_at = None;
    for frame in 1..200 {
        sim.session.set_binary_frame_for_test(frame);
        sim.visit_anim(
            chunk,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
        let anim = sim.anim(chunk).unwrap();
        let body = anim.bounce.unwrap().position_leptons();
        assert_eq!(
            [anim.world_coord.x, anim.world_coord.y, anim.world_coord.z],
            [body.x, body.y, body.z]
        );
        if sim.substrate.pending_delete.contains_object(&chunk) {
            landed_at = Some(body);
            break;
        }
    }
    let landed_at = landed_at.expect("the chunk comes down");
    assert_eq!(landed_at.z, 0, "it rests on the flat ground");
    assert_eq!((landed_at.x >> 8, landed_at.y >> 8), (8, 8));
    let boom = sim.interner.intern("BOOM");
    assert_eq!(
        sim.anims()
            .filter(|(_, anim)| anim.type_id == boom)
            .map(|(_, anim)| [anim.world_coord.x, anim.world_coord.y, anim.world_coord.z])
            .collect::<Vec<_>>(),
        vec![[landed_at.x, landed_at.y, landed_at.z]]
    );
    let health = sim.substrate.entities.get(tank).unwrap().health.current();
    assert!(
        (280..300).contains(&health),
        "HE splash of 20 at most, got {health}"
    );
    assert_eq!(sim.combat_light_requests.len(), 1);
}

fn middle_world(art_text: &str, frames: i32) -> (RuleSet, Simulation) {
    let mut rules = runtime_rules(art_text, &[("MARK", frames)]);
    rules.smudge_types =
        crate::rules::smudge_type::SmudgeTypeRegistry::from_rules_ini(&IniFile::from_str(
            "[SmudgeTypes]\n0=CR1\n1=BURN1\n\
             [CR1]\nCrater=yes\nWidth=1\nHeight=1\n\
             [BURN1]\nBurn=yes\nWidth=1\nHeight=1\n",
        ));
    let mut sim = Simulation::new();
    let mut terrain = crate::map::resolved_terrain::test_flat_ground_grid(8);
    for ry in 0..8 {
        for rx in 0..8 {
            terrain.cell_mut_for_test(rx, ry).unwrap().accepts_smudge = true;
        }
    }
    *sim.resolved_terrain = Some(terrain);
    *sim.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(8, 8));
    *sim.smudge_grid = Some(crate::sim::smudge_grid::SmudgeGrid::new(8, 8));
    (rules, sim)
}

fn spawn_mark(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<crate::sim::native_identity::NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    effect_anims: &EffectAnims,
    resolved_terrain: &mut Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<crate::sim::overlay_grid::OverlayGrid>,
    smudge_grid_slot: &mut Option<crate::sim::smudge_grid::SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    world_z: i32,
) -> AnimId {
    let name = interner.intern("MARK");
    let center = crate::util::lepton::CELL_CENTER_LEPTON;
    spawn_combat_explosion_anim(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        houses,
        effect_anims,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        name,
        4,
        4,
        center,
        center,
        0,
        world_z,
    )
    .unwrap()
}

fn marks_placed(smudge_grid: Option<&crate::sim::smudge_grid::SmudgeGrid>) -> usize {
    smudge_grid.unwrap().iter_occupied().count()
}

#[test]
fn a_crater_anim_marks_the_ground_at_its_middle_frame() {
    let (rules, mut sim) = middle_world("[MARK]\nRate=900\nCrater=yes\n", 13);
    let id = spawn_mark(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &sim.houses,
        &sim.effect_anims,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        0,
    );
    assert_eq!(
        marks_placed(sim.smudge_grid.as_ref()),
        0,
        "Start leaves a 13-frame anim to its middle frame"
    );
    let mut saw_middle = false;
    for frame in 1..40 {
        sim.session.set_binary_frame_for_test(frame);
        sim.visit_anim(
            id,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
        let Some(anim) = sim.anim(id) else {
            break;
        };
        let stage = anim.runtime.current_frame;
        saw_middle |= stage == 6;
        assert_eq!(
            marks_placed(sim.smudge_grid.as_ref()),
            usize::from(stage >= 6),
            "stage {stage}"
        );
    }
    assert!(saw_middle);
    assert_eq!(marks_placed(sim.smudge_grid.as_ref()), 1);
    assert_eq!(
        sim.smudge_grid.as_ref().unwrap().cell(4, 4).type_id,
        Some(0)
    );
}

#[test]
fn an_anim_thirty_leptons_up_leaves_no_mark() {
    for (world_z, expected) in [(30, 0), (29, 1)] {
        let (rules, mut sim) = middle_world("[MARK]\nRate=900\nScorch=yes\n", 13);
        let id = spawn_mark(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &sim.houses,
            &sim.effect_anims,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            world_z,
        );
        for frame in 1..40 {
            sim.session.set_binary_frame_for_test(frame);
            sim.visit_anim(
                id,
                &rules,
                None,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        }
        assert_eq!(
            marks_placed(sim.smudge_grid.as_ref()),
            expected,
            "z {world_z}"
        );
    }
}

#[test]
fn a_single_frame_anim_marks_at_start() {
    let (rules, mut sim) = middle_world("[MARK]\nRate=900\nScorch=yes\n", 1);
    spawn_mark(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &sim.houses,
        &sim.effect_anims,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        0,
    );
    assert_eq!(marks_placed(sim.smudge_grid.as_ref()), 1);
    assert_eq!(
        sim.smudge_grid.as_ref().unwrap().cell(4, 4).type_id,
        Some(1)
    );
}

#[test]
fn delay_guard_and_rate_use_passive_frame_anchor() {
    let rules = runtime_rules("[TEST]\nRate=450\nEnd=3\nLoopCount=1\n", &[("TEST", 3)]);
    let mut sim = Simulation::new();
    let type_id = sim.interner.intern("TEST");
    let rng_before = sim.scenario_rng.logical_state();
    let id = spawn_anim_object(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        runtime_descriptor(type_id, 1),
    )
    .unwrap();

    sim.visit_anim(
        id,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    sim.session.set_binary_frame_for_test(1);
    sim.visit_anim(
        id,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    assert_eq!(sim.anim(id).unwrap().runtime.current_frame, 0);
    sim.session.set_binary_frame_for_test(2);
    sim.visit_anim(
        id,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();

    assert_eq!(sim.anim(id).unwrap().runtime.current_frame, 1);
    sim.visit_anim(
        id,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    assert_eq!(sim.anim(id).unwrap().runtime.current_frame, 1);
    assert_eq!(sim.scenario_rng.logical_state(), rng_before);
}

#[test]
fn a_waiting_anims_visit_hands_it_out_to_no_one() {
    let rules = runtime_rules("[TEST]\nRate=450\nEnd=3\nLoopCount=1\n", &[("TEST", 3)]);
    let mut sim = Simulation::new();
    let type_id = sim.interner.intern("TEST");
    let id = spawn_anim_object(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        runtime_descriptor(type_id, 1),
    )
    .unwrap();
    let visit = |sim: &mut Simulation, frame: u32| {
        sim.session.set_binary_frame_for_test(frame);
        sim.visit_anim(
            id,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
        sim.substrate
            .anims
            .take_touched(AnimTouchReader::ExpiryListeners)
    };
    visit(&mut sim, 0);
    visit(&mut sim, 1);
    assert_eq!(visit(&mut sim, 2), Touched::Ids(vec![id]));
    assert_eq!(sim.anim(id).unwrap().runtime.current_frame, 1);

    assert_eq!(visit(&mut sim, 2), Touched::Ids(Vec::new()));
    assert_eq!(sim.anim(id).unwrap().runtime.current_frame, 1);
}

#[test]
fn stock_naweap_a_rate_normalizes_to_six_frames_at_speed_one() {
    let rules = runtime_rules(
        "[NAWEAP_A]\nRate=200\nNormalized=yes\nEnd=12\nLoopCount=-1\n",
        &[("NAWEAP_A", 12)],
    );
    let mut sim = Simulation::new();
    sim.session.game_options_mut_for_test().game_speed = 1;
    let type_id = sim.interner.intern("NAWEAP_A");
    let id = spawn_anim_object(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        runtime_descriptor(type_id, 0),
    )
    .unwrap();

    assert_eq!(sim.anim(id).unwrap().runtime.rate_reload, 6);
    sim.visit_anim(
        id,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    sim.session.set_binary_frame_for_test(5);
    sim.visit_anim(
        id,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    assert_eq!(sim.anim(id).unwrap().runtime.current_frame, 0);
    sim.session.set_binary_frame_for_test(6);
    sim.visit_anim(
        id,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    assert_eq!(sim.anim(id).unwrap().runtime.current_frame, 1);
}

#[test]
fn next_without_preintern_reuses_identity_runs_middle_and_destroy_is_idempotent() {
    let rules = runtime_rules(
        "[FIRST]\nRate=900\nEnd=2\nLoopCount=1\nNext=SECOND\nStartSound=FirstStart\n\n\
         [SECOND]\nRate=900\nEnd=2\nLoopCount=1\nReport=SecondReport\nStopSound=SecondStop\n",
        &[("FIRST", 2), ("SECOND", 2)],
    );
    let mut sim = Simulation::new();
    let first = sim.interner.intern("FIRST");
    assert!(sim.interner.get("SECOND").is_none());
    let id = spawn_anim_object(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        runtime_descriptor(first, 0),
    )
    .unwrap();
    assert!(matches!(
        sim.sound_events.as_slice(),
        [SimSoundEvent::AnimationStarted { anim_id, .. }] if *anim_id == id
    ));

    sim.visit_anim(
        id,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    sim.session.set_binary_frame_for_test(1);
    sim.visit_anim(
        id,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    sim.session.set_binary_frame_for_test(2);
    sim.visit_anim(
        id,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    let anim = sim.anim(id).unwrap();
    assert_eq!(sim.interner.resolve(anim.type_id), "SECOND");
    assert_eq!(anim.runtime.current_frame, 0);
    assert_eq!(
        sim.sound_events
            .iter()
            .filter(|event| matches!(event, SimSoundEvent::AnimationStarted { .. }))
            .count(),
        2,
    );

    sim.session.set_binary_frame_for_test(3);
    sim.visit_anim(
        id,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    sim.session.set_binary_frame_for_test(4);
    sim.visit_anim(
        id,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    destroy_anim(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        id,
        &rules,
    );
    assert!(!sim.anim(id).unwrap().runtime.inactive);
    assert!(sim.substrate.pending_delete.contains_object(&id));
    assert!(!sim.live_object_order_snapshot().contains(&id));
    assert_eq!(
        sim.sound_events
            .iter()
            .filter(|event| matches!(event, SimSoundEvent::ObjectSoundReleased { .. }))
            .count(),
        1,
    );
}

#[test]
fn destroy_releases_report_before_optional_stop_sound_once() {
    let rules = runtime_rules(
        "[A]\nReport=StartCue\nStopSound=EndCue\nEnd=2\nLoopCount=1\n",
        &[("A", 2)],
    );
    let mut sim = Simulation::new();
    let type_id = sim.interner.intern("A");
    let id = spawn_anim_object(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        runtime_descriptor(type_id, 0),
    )
    .unwrap();
    let world = anim_absolute_coord(
        &sim.substrate.entities,
        &sim.substrate.anims,
        sim.resolved_terrain.as_ref(),
        id,
    )
    .unwrap();
    let stop = sim.interner.intern("ENDCUE");
    sim.sound_events.clear_for_test();
    destroy_anim(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        id,
        &rules,
    );
    destroy_anim(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        id,
        &rules,
    );

    assert!(matches!(sim.sound_events.as_slice(), [
        SimSoundEvent::ObjectSoundReleased { owner },
        SimSoundEvent::AnimationStopped { anim_id, stop_sound_id: Some(sound), world: at },
    ] if *owner == id && *anim_id == id && *sound == stop && *at == world));

    assert!(!sim.anim(id).unwrap().runtime.inactive);
    assert_eq!(sim.substrate.pending_delete.object_ids(), vec![id]);
    assert!(!sim.anim(id).unwrap().in_logic_vector);
    assert_eq!(sim.display_layers().layer_of(id), None);
    assert!(!sim.reveal_anim(id, &rules, true));
    sim.process_pending_delete();
    assert!(sim.anim(id).is_none());
}

#[test]
fn trailer_without_preintern_is_visited_and_guarded_in_same_live_walk() {
    let rules = runtime_rules(

        "[PARENT]\nRate=0\nEnd=2\nTrailerAnim=CHILD\nTrailerSeperation=1\n\n\
         [CHILD]\nRate=900\nEnd=2\nLoopCount=1\nSticky=yes\n",
        &[("PARENT", 2), ("CHILD", 2)],
    );
    let mut sim = Simulation::new();
    let parent_type = sim.interner.intern("PARENT");
    assert!(sim.interner.get("CHILD").is_none());
    let parent = spawn_anim_object(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        runtime_descriptor(parent_type, 0),
    )
    .unwrap();

    sim.for_each_live_object(|sim, id| {
        sim.visit_anim(
            id,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    });

    let order = sim.live_object_order_snapshot();
    assert_eq!(order.len(), 2);
    assert_eq!(order[0], parent);
    let child = sim.anim(order[1]).unwrap();
    assert_eq!(sim.interner.resolve(child.type_id), "CHILD");
    assert!(!child.runtime.first_ai_guard);
    assert_eq!(child.runtime.current_frame, 0);
}

#[test]
fn owner_expiry_marks_anim_inactive_until_its_next_ai_visit() {
    let (mut sim, rules, building_id) = damage_fire_fixture(false);
    sim.substrate
        .entities
        .get_mut(building_id)
        .unwrap()
        .health
        .set_for_test(50);
    update_building_damage_fire(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        building_id,
        &rules,
    );
    let anim_id = sim
        .substrate
        .entities
        .get(building_id)
        .unwrap()
        .damage_fires
        .anim_ids[0]
        .unwrap();
    set_anim_owner_object(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
        anim_id,
        Some(building_id),
        &rules,
    );
    assert_eq!(sim.anim(anim_id).unwrap().owner_entity, Some(building_id));

    assert!(anim_pointer_expired(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        anim_id,
        building_id,
        crate::rules::ruleset::RuleSet::empty_for_test()
    ));
    assert_eq!(
        sim.substrate
            .entities
            .get(building_id)
            .unwrap()
            .damage_fires
            .anim_ids[0],
        Some(anim_id),
        "native owner expiry retains the slot until the Anim's own expiry"
    );
    assert!(sim.anim(anim_id).unwrap().runtime.inactive);
    assert!(sim.live_object_order_snapshot().contains(&anim_id));
    assert!(!sim.substrate.pending_delete.contains_object(&anim_id));

    sim.visit_anim(
        anim_id,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    assert!(
        sim.entities()
            .get(building_id)
            .unwrap()
            .damage_fires
            .anim_ids[0]
            .is_none()
    );
    assert!(!sim.live_object_order_snapshot().contains(&anim_id));
    assert_eq!(sim.substrate.pending_delete.object_ids(), vec![anim_id]);
}

#[test]
fn building_limbo_uninits_its_damage_fire_anims() {
    let (mut sim, rules, building_id) = damage_fire_fixture(false);
    sim.substrate
        .entities
        .get_mut(building_id)
        .unwrap()
        .health
        .set_for_test(50);
    update_building_damage_fire(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        building_id,
        &rules,
    );
    let fires = sim
        .substrate
        .entities
        .get(building_id)
        .unwrap()
        .damage_fires
        .anim_ids;
    let anim_id = fires[0].expect("slot zero");

    sim.techno_limbo_with_rules(building_id, &rules);

    let building = sim.substrate.entities.get(building_id).unwrap();
    assert!(building.is_object_alive());
    assert!(building.damage_fires.anim_ids.iter().all(Option::is_none));
    assert!(
        building.damage_fires.active,
        "Limbo leaves Building+5E8 as it was"
    );
    assert!(!sim.live_object_order_snapshot().contains(&anim_id));
    assert!(sim.substrate.pending_delete.contains_object(&anim_id));
}

#[test]
fn pointer_expiry_runs_owner_and_attached_bullet_arms_independently() {
    let (mut sim, rules, owner) = damage_fire_fixture(false);
    let fire_type = sim.interner.get("FIRE01").unwrap();
    let anim = spawn_anim_object(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        runtime_descriptor(fire_type, 0),
    )
    .unwrap();
    set_anim_owner_object(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
        anim,
        Some(owner),
        &rules,
    );
    sim.substrate.set_anim_attached_bullet(anim, Some(owner));

    assert!(anim_pointer_expired(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        anim,
        owner,
        &rules
    ));
    let object = sim.anim(anim).unwrap();
    assert_eq!(object.owner_entity, None);
    assert_eq!(object.attached_bullet(), None);
    assert!(object.runtime.inactive);
    assert!(!object.in_logic_vector);
    assert!(sim.substrate.pending_delete.contains_object(&anim));
}

#[test]
fn finalizer_defensively_clears_remaining_owner_slot() {
    let (mut sim, rules, building_id) = damage_fire_fixture(false);
    let fire_type = sim.interner.get("FIRE01").unwrap();
    let anim_id = spawn_anim_at_world(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        runtime_descriptor(fire_type, 0),
        AnimWorldCoord { x: 0, y: 0, z: 0 },
    )
    .unwrap();
    sim.substrate
        .anims
        .set_owner_entity_for_test(anim_id, Some(building_id));
    sim.substrate
        .entities
        .get_mut(building_id)
        .unwrap()
        .damage_fires
        .anim_ids[0] = Some(anim_id);
    sim.substrate.rebuild_building_anim_slot_indices();

    conceal_anim(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.smudge_grid.as_ref(),
        anim_id,
    );
    sim.substrate.pending_delete.queue_object(anim_id);

    sim.process_pending_delete();

    assert!(sim.anim(anim_id).is_none());
    assert!(!sim.live_object_order_snapshot().contains(&anim_id));
    assert!(
        sim.substrate
            .entities
            .get(building_id)
            .unwrap()
            .damage_fires
            .anim_ids[0]
            .is_none()
    );
}

#[test]
fn gsi_05_12_attached_anim_follows_a_moving_owner_and_detaches_absolute() {

    let (mut sim, rules, building_id) = damage_fire_fixture(false);
    sim.substrate
        .entities
        .get_mut(building_id)
        .unwrap()
        .health
        .set_for_test(50);
    update_building_damage_fire(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        building_id,
        &rules,
    );
    let anim_id = sim
        .substrate
        .entities
        .get(building_id)
        .unwrap()
        .damage_fires
        .anim_ids[0]
        .expect("slot zero");
    set_anim_owner_object(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
        anim_id,
        Some(building_id),
        &rules,
    );
    let before = anim_absolute_coord(
        &sim.substrate.entities,
        &sim.substrate.anims,
        sim.resolved_terrain.as_ref(),
        anim_id,
    )
    .expect("attached anim");
    let stored_before = sim.anim(anim_id).unwrap().world_coord;

    {
        let owner = sim.substrate.entities.get_mut(building_id).unwrap();
        owner.position.set_rx_for_test(owner.position.rx() + 1);
        owner.position.set_ry_for_test(owner.position.ry() + 1);
    }

    assert_eq!(
        sim.anim(anim_id).unwrap().world_coord,
        stored_before,
        "the stored delta is untouched by owner movement"
    );
    assert_eq!(
        anim_absolute_coord(
            &sim.substrate.entities,
            &sim.substrate.anims,
            sim.resolved_terrain.as_ref(),
            anim_id
        )
        .unwrap(),
        AnimWorldCoord {
            x: before.x + LEPTONS_PER_CELL,
            y: before.y + LEPTONS_PER_CELL,
            z: before.z
        },
        "the resolved coordinate follows the owner one cell on each axis"
    );

    let moved = anim_absolute_coord(
        &sim.substrate.entities,
        &sim.substrate.anims,
        sim.resolved_terrain.as_ref(),
        anim_id,
    )
    .unwrap();
    assert_eq!(
        detach_anim_from_owner(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            anim_id,
            &rules
        ),
        Some(building_id)
    );
    assert!(sim.anim(anim_id).unwrap().owner_entity.is_none());
    assert_eq!(
        sim.anim(anim_id).unwrap().world_coord,
        moved,
        "detach writes the resolved absolute back into the stored field"
    );
    assert_eq!(
        anim_absolute_coord(
            &sim.substrate.entities,
            &sim.substrate.anims,
            sim.resolved_terrain.as_ref(),
            anim_id
        )
        .unwrap(),
        moved
    );
}

#[test]
fn anim_coordinates_use_the_native_level_height() {
    let level_three =
        AnimWorldCoord::from_cell_sub_z(4, 5, SimFixed::from_num(128), SimFixed::from_num(64), 3);
    assert_eq!(
        level_three,
        AnimWorldCoord {
            x: 4 * 256 + 128,
            y: 5 * 256 + 64,
            z: 3 * 104
        }
    );
    assert_eq!(level_three.to_cell_sub_z().4, 3);

    let under = AnimWorldCoord {
        z: 103,
        ..level_three
    };
    let at = AnimWorldCoord {
        z: 104,
        ..level_three
    };
    assert_eq!((under.to_cell_sub_z().4, at.to_cell_sub_z().4), (0, 1));
}

#[test]
fn gsi_05_12_attached_anim_follows_the_owners_height() {
    let (mut sim, rules, building_id) = damage_fire_fixture(false);
    sim.substrate
        .entities
        .get_mut(building_id)
        .unwrap()
        .health
        .set_for_test(50);
    update_building_damage_fire(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        building_id,
        &rules,
    );
    let anim_id = sim
        .substrate
        .entities
        .get(building_id)
        .unwrap()
        .damage_fires
        .anim_ids[0]
        .expect("slot zero");
    set_anim_owner_object(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
        anim_id,
        Some(building_id),
        &rules,
    );
    let before = anim_absolute_coord(
        &sim.substrate.entities,
        &sim.substrate.anims,
        sim.resolved_terrain.as_ref(),
        anim_id,
    )
    .expect("attached anim");

    sim.substrate
        .entities
        .get_mut(building_id)
        .unwrap()
        .position
        .set_exact_z_leptons_for_test(Some(before.z + 250));

    assert_eq!(
        anim_absolute_coord(
            &sim.substrate.entities,
            &sim.substrate.anims,
            sim.resolved_terrain.as_ref(),
            anim_id
        )
        .unwrap(),
        AnimWorldCoord {
            z: before.z + 250,
            ..before
        },
        "250 leptons is not a whole level: the exact height carries through"
    );
}

#[test]
fn building_damage_fire_uses_exact_threshold_slots_coords_and_depth() {
    let (mut sim, rules, building_id) = damage_fire_fixture(false);
    sim.substrate
        .entities
        .get_mut(building_id)
        .unwrap()
        .health
        .set_for_test(50);
    let mut expected_rng = sim.scenario_rng.clone();
    let start_type = expected_rng.next_range_u32_inclusive(0, 2) as usize;
    let type_names = ["FIRE01", "FIRE02", "FIRE03"];
    let frame_counts = [30_u32, 64, 30];
    let expected_types = [start_type, (start_type + 1) % type_names.len()];
    let expected_frames = expected_types
        .map(|index| expected_rng.next_range_u32_inclusive(0, frame_counts[index] - 1) as i32);
    update_building_damage_fire(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        building_id,
        &rules,
    );

    let building = sim.substrate.entities.get(building_id).unwrap();
    assert!(building.damage_fires.active);
    let first = building.damage_fires.anim_ids[0].expect("slot zero");
    let second = building.damage_fires.anim_ids[1].expect("slot one");
    assert!(
        building.damage_fires.anim_ids[2..]
            .iter()
            .all(Option::is_none)
    );
    let first_anim = sim.anim(first).unwrap();
    assert_eq!(first_anim.owner_entity, None);
    assert_eq!(
        sim.interner.resolve(first_anim.type_id),
        type_names[expected_types[0]]
    );
    assert_eq!(first_anim.runtime.current_frame, expected_frames[0]);

    assert_eq!(
        anim_absolute_coord(
            &sim.substrate.entities,
            &sim.substrate.anims,
            sim.resolved_terrain.as_ref(),
            first
        )
        .unwrap(),
        AnimWorldCoord {
            x: 2450,
            y: 2653,
            z: 0
        }
    );
    assert_eq!(
        first_anim.world_coord,
        AnimWorldCoord {
            x: 2450,
            y: 2653,
            z: 0
        },
        "damage fires retain absolute coordinates"
    );
    assert_eq!(first_anim.z_adjust, -192);
    let second_anim = sim.anim(second).unwrap();
    assert_eq!(second_anim.owner_entity, None);
    assert_eq!(
        sim.interner.resolve(second_anim.type_id),
        type_names[expected_types[1]]
    );
    assert_eq!(second_anim.runtime.current_frame, expected_frames[1]);
    assert_eq!(
        anim_absolute_coord(
            &sim.substrate.entities,
            &sim.substrate.anims,
            sim.resolved_terrain.as_ref(),
            second
        )
        .unwrap(),
        AnimWorldCoord {
            x: 3140,
            y: 2594,
            z: 0
        }
    );
    assert_eq!(
        second_anim.world_coord,
        AnimWorldCoord {
            x: 3140,
            y: 2594,
            z: 0
        },
        "damage fires retain absolute coordinates"
    );
    assert_eq!(second_anim.z_adjust, -136);
    assert_eq!(
        sim.scenario_rng.logical_state(),
        expected_rng.logical_state()
    );
    assert_eq!(
        sim.live_object_order_snapshot(),
        vec![building_id, first, second]
    );
}

#[test]
fn unchanged_damage_fire_cache_consumes_no_rng_and_recovery_clears_slots() {
    let (mut sim, rules, building_id) = damage_fire_fixture(false);
    sim.substrate
        .entities
        .get_mut(building_id)
        .unwrap()
        .health
        .set_for_test(50);
    update_building_damage_fire(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        building_id,
        &rules,
    );
    let rng_after_spawn = sim.scenario_rng.logical_state();
    let ids = sim
        .substrate
        .entities
        .get(building_id)
        .unwrap()
        .damage_fires
        .anim_ids;

    update_building_damage_fire(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        building_id,
        &rules,
    );
    assert_eq!(sim.scenario_rng.logical_state(), rng_after_spawn);
    assert_eq!(
        sim.substrate
            .entities
            .get(building_id)
            .unwrap()
            .damage_fires
            .anim_ids,
        ids
    );

    sim.substrate
        .entities
        .get_mut(building_id)
        .unwrap()
        .health
        .set_for_test(51);
    update_building_damage_fire(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        building_id,
        &rules,
    );
    let building = sim.substrate.entities.get(building_id).unwrap();
    assert!(!building.damage_fires.active);
    assert!(building.damage_fires.anim_ids.iter().all(Option::is_none));
    assert_eq!(sim.live_object_order_snapshot(), vec![building_id]);
}

#[test]
fn unspawnable_damage_fire_type_leaves_the_slots_empty() {
    let (mut sim, mut rules, building_id) = damage_fire_fixture(false);
    for fire in &mut rules.general.damage_fire_types {
        fire.name = "NOSUCHFIRE".to_string();
    }
    sim.substrate
        .entities
        .get_mut(building_id)
        .unwrap()
        .health
        .set_for_test(50);

    update_building_damage_fire(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        building_id,
        &rules,
    );

    let building = sim.substrate.entities.get(building_id).unwrap();
    assert!(building.damage_fires.active);
    assert!(building.damage_fires.anim_ids.iter().all(Option::is_none));
    assert_eq!(sim.live_object_order_snapshot(), vec![building_id]);
}

#[test]
fn empty_fire_type_list_sets_cache_without_rng_or_slots() {
    let (mut sim, mut rules, building_id) = damage_fire_fixture(false);
    rules.general.damage_fire_types.clear();
    sim.substrate
        .entities
        .get_mut(building_id)
        .unwrap()
        .health
        .set_for_test(50);
    let rng_before = sim.scenario_rng.logical_state();

    update_building_damage_fire(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        building_id,
        &rules,
    );

    let building = sim.substrate.entities.get(building_id).unwrap();
    assert!(building.damage_fires.active);
    assert!(building.damage_fires.anim_ids.iter().all(Option::is_none));
    assert_eq!(sim.scenario_rng.logical_state(), rng_before);
}

#[test]
fn occupied_first_slot_stops_after_initial_type_roll() {
    let (mut sim, rules, building_id) = damage_fire_fixture(false);
    let fire_type = sim.interner.get("FIRE01").unwrap();
    let occupied_id = spawn_anim_at_world(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        AnimClassSpawnDescriptor {
            type_name: fire_type,
            rx: 0,
            ry: 0,
            sub_x: crate::util::fixed_math::SIM_ZERO,
            sub_y: crate::util::fixed_math::SIM_ZERO,
            z: 0,
            delay: 0,
            loop_count: 1,
            draw_flags: TRAILER_DRAW_FLAGS,
            z_adjust: 0,
            reverse: false,
            use_cell_drawer: false,
            terrain_attached: false,
            draw_runtime: AnimDrawRuntime::default(),
            owner: None,
        },
        AnimWorldCoord { x: 0, y: 0, z: 0 },
    )
    .unwrap();
    let building = sim.substrate.entities.get_mut(building_id).unwrap();
    building.damage_fires.anim_ids[0] = Some(occupied_id);
    building.health.set_for_test(50);
    let mut expected_rng = sim.scenario_rng.clone();
    let _ = expected_rng.next_range_u32_inclusive(0, 2);

    update_building_damage_fire(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        building_id,
        &rules,
    );

    let slots = sim
        .substrate
        .entities
        .get(building_id)
        .unwrap()
        .damage_fires
        .anim_ids;
    assert_eq!(slots[0], Some(occupied_id));
    assert!(slots[1..].iter().all(Option::is_none));
    assert_eq!(
        sim.scenario_rng.logical_state(),
        expected_rng.logical_state()
    );
}

#[test]
fn repaired_health_clears_owned_anims_and_stop_is_idempotent() {
    let (mut sim, rules, building_id) = damage_fire_fixture(false);
    sim.substrate
        .entities
        .get_mut(building_id)
        .unwrap()
        .health
        .set_for_test(50);
    update_building_damage_fire(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        building_id,
        &rules,
    );
    sim.sound_events.clear_for_test();
    sim.substrate
        .entities
        .get_mut(building_id)
        .unwrap()
        .health
        .set_for_test(100);

    update_building_damage_fire(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        building_id,
        &rules,
    );
    update_building_damage_fire(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        building_id,
        &rules,
    );

    let building = sim.substrate.entities.get(building_id).unwrap();
    assert!(!building.damage_fires.active);
    assert!(building.damage_fires.anim_ids.iter().all(Option::is_none));
    assert_eq!(
        sim.sound_events
            .iter()
            .filter(|event| matches!(event, SimSoundEvent::ObjectSoundReleased { .. }))
            .count(),
        2,
    );
}

#[test]
fn anim_store_slots_scheduler_and_hash_roundtrip() {
    let (mut sim, rules, building_id) = damage_fire_fixture(false);
    sim.substrate
        .entities
        .get_mut(building_id)
        .unwrap()
        .health
        .set_for_test(50);
    update_building_damage_fire(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        building_id,
        &rules,
    );
    assert!(sim.substrate.pending_delete.is_empty());

    *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    let expected_hash = sim.state_hash();
    let expected_order = sim.live_object_order_snapshot();
    let bytes = crate::util::save_codec::serialize(&sim).expect("serialize sim with AnimStore");
    let mut restored: Simulation =
        crate::util::save_codec::deserialize(&bytes).expect("deserialize AnimStore");
    rebuild_logic_membership(
        &mut restored.substrate,
        &mut restored.terrain_objects,
        &mut restored.projectiles,
        &mut restored.waves,
        restored.smudge_grid.as_ref(),
    );
    assert_eq!(restored.live_object_order_snapshot(), expected_order);
    assert_eq!(restored.state_hash(), expected_hash);
    assert!(restored.sound_events.is_empty());
    assert_eq!(
        restored
            .substrate
            .entities
            .get(building_id)
            .unwrap()
            .damage_fires
            .anim_ids,
        sim.substrate
            .entities
            .get(building_id)
            .unwrap()
            .damage_fires
            .anim_ids,
    );
}
fn waypoint_cue_flare_scene() -> (Simulation, RuleSet, crate::sim::intern::InternedId) {

    let mut rules=RuleSet::from_ini(&IniFile::from_str(
        "[General]\nDropZoneAnim=ARRWSE\n[AudioVisual]\nDropZoneRadius=4\n[Animations]\n0=ARRWSE\n[BuildingTypes]\n0=BLOCK\n[BLOCK]\nStrength=100\n[Clear]\nBuildable=yes\nFoot=100%\nTrack=100%\n",
    )).unwrap();
    let mut art = ArtRegistry::from_ini(&IniFile::from_str(
        "[ARRWSE]\nLoopCount=2\nLoopEnd=4\nRate=450\nDemandLoad=true\nLayer=Top\nZAdjust=-300\nNext=none\n",
    ));
    art.bind_anim_frame_count_for_test("ARRWSE", 5);
    art.set_anim_sounds_for_test("ARRWSE", Some("Explosion06"), Some("ExplosionShard"));
    rules.replace_art_registry_for_test(art);
    let map=crate::map::map_file::MapFile::from_bytes(
        b"[Map]\nTheater=TEMPERATE\nSize=0,0,16,16\nLocalSize=0,0,16,16\n[IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n[Waypoints]\n59=10010\n123=6005\n[Triggers]\nCUE=Player,<none>,Cue,0,1,1,1,0\n[Events]\nCUE=1,8,0,0\n[Actions]\nCUE=1,8,0,123,0,0,0,0,BH\n[Tags]\nCUETAG=0,Cue,CUE\n",
    ).unwrap();
    let mut sim = Simulation::with_seed(31);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);

    sim.install_playfield_from_map_header(&map.header);
    *sim.fog = crate::sim::vision::FogState::new(32, 32);
    let player = sim.interner.intern("Player");
    let other = sim.interner.intern("Other");
    for (id, human) in [(player, true), (other, false)] {
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                id, 0, None, human, 0, 10,
            ));
    }
    sim.session.set_current_house_for_test(Some(player));
    sim.session.set_binary_frame_for_test(1000);
    sim.session.install_waypoints(&map.waypoints);
    initialize_trigger_definitions(
        &sim.session,
        &mut sim.trigger_runtime,
        &map,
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
        &rules,
    );
    (sim, rules, player)
}

fn waypoint_cue_spring_flare(sim: &mut Simulation, rules: &RuleSet) -> AnimId {
    sim.advance_triggers(rules, None, &mut crate::sim::world::FrameEffects::default());

    sim.apply_world_follow_ups(rules, &mut crate::sim::world::FrameEffects::default());
    let anim = sim
        .substrate
        .anims
        .iter()
        .map(|(_, anim)| anim)
        .next()
        .expect("live Tag8 creates the flare");
    anim.stable_id
}

#[test]
fn waypoint_cue_flare_uses_tail_slot_reveals_current_house_and_keeps_first_start() {
    let (mut sim, rules, player) = waypoint_cue_flare_scene();
    assert!(!sim.fog.is_cell_revealed(player, 10, 10));
    let id = waypoint_cue_spring_flare(&mut sim, &rules);
    let anim = sim.anim(id).unwrap();
    assert_eq!(
        anim.world_coord,
        AnimWorldCoord {
            x: 2688,
            y: 2688,
            z: 0
        }
    );
    assert_eq!(anim.draw_flags, 0x600);
    assert_eq!(anim.z_adjust, -300);
    assert!(anim.no_effects());
    assert!(anim.runtime.first_ai_guard);
    assert!(sim.sound_events.iter().any(|event|matches!(event,SimSoundEvent::AnimationStarted{anim_id,sound_id,..} if *anim_id==id && sound_id.name_in(&rules)=="EXPLOSION06")),"first Start precedes the action's NoEffects store");
    assert!(sim.fog.is_cell_revealed(player, 10, 10));
    assert!(!sim.fog.is_cell_revealed(player, 20, 20));
    let other = sim.interner.get("Other").unwrap();
    assert!(!sim.fog.is_cell_revealed(other, 10, 10));
    sim.sound_events.clear_for_test();
    sim.visit_anim(
        id,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    assert!(!sim.anim(id).unwrap().runtime.first_ai_guard);
    assert!(
        sim.sound_events.is_empty(),
        "NoEffects suppresses later Start/Stop work"
    );
}

#[test]
fn waypoint_cue_flare_ground_building_ends_before_first_guard_and_deck_does_not() {
    use crate::sim::movement::locomotor::MovementLayer;
    for layer in [MovementLayer::Ground, MovementLayer::Bridge] {
        let (mut sim, rules, player) = waypoint_cue_flare_scene();
        if layer == MovementLayer::Bridge {
            let terrain = sim.resolved_terrain.as_mut().unwrap();
            let cell = terrain.native_cell_identity((10, 10));
            terrain.write_native_cell_flags(cell, 0x100);
        }
        let type_ref = sim.interner.intern("BLOCK");
        let mut building = GameEntity::new_at_frame_zero_for_test(
            100,
            10,
            10,
            0,
            0,
            player,
            Health::new(100),
            type_ref,
            EntityCategory::Structure,
            0,
            5,
            false,
        );
        building.health.set(0);
        sim.substrate.entities.insert(building);
        set_next_stable_object_id_for_test(&mut sim.substrate.next_stable_object_id, 101);
        sim.substrate.occupancy.add(
            10,
            10,
            100,
            layer,
            None,
            crate::sim::occupancy::CellListInsertion::AppendBuilding,
        );
        let id = waypoint_cue_spring_flare(&mut sim, &rules);
        assert_eq!(
            sim.anim(id).unwrap().world_coord.z,
            if layer == MovementLayer::Bridge {
                416
            } else {
                0
            }
        );
        sim.sound_events.clear_for_test();
        let rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
        sim.visit_anim(
            id,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
        let anim = sim.anim(id).unwrap();
        if layer == MovementLayer::Ground {
            assert!(anim.runtime.inactive);
            assert!(
                anim.runtime.first_ai_guard,
                "424358 ends the flare before consuming19C"
            );
            assert!(sim.substrate.pending_delete.contains_object(&id));
            assert!(!sim.sound_events.iter().any(|event|matches!(event,SimSoundEvent::VocAtCoord{sound_id,..} | SimSoundEvent::AnimationStarted{sound_id,..} if sound_id.name_in(&rules)=="EXPLOSIONSHARD")));
            sim.process_pending_delete();
            assert!(sim.anim(id).is_none());
        } else {
            assert!(!anim.runtime.inactive);
            assert!(!anim.runtime.first_ai_guard);
            assert!(!sim.substrate.pending_delete.contains_object(&id));
        }
        assert_eq!(
            rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
            rng
        );
    }
}

#[test]
fn anim_config_handles_follow_a_config_bound_after_the_resolve() {
    let mut rules =
        RuleSet::from_ini(&IniFile::from_str("[General]\nDropZoneAnim=late\n")).unwrap();
    rules.replace_art_registry_for_test(ArtRegistry::from_ini(&IniFile::from_str(
        "[BOOM]\nRate=100\n",
    )));
    let mut sim = crate::sim::world::Simulation::new();
    let boom = sim.interner.intern("Boom");
    let late = sim.interner.intern("Late");
    sim.resolve_type_handles(&rules);
    let by_name = |rules: &RuleSet, name| {
        rules
            .art()
            .anim_runtime_config(name)
            .map(std::ptr::from_ref)
    };
    let by_id = |sim: &crate::sim::world::Simulation, rules: &RuleSet, id| {
        sim.interner
            .anim_type_config(id, rules)
            .map(std::ptr::from_ref)
    };
    assert_eq!(by_id(&sim, &rules, boom), by_name(&rules, "BOOM"));
    assert!(by_id(&sim, &rules, boom).is_some());
    assert_eq!(by_id(&sim, &rules, late), None);

    let root = crate::map::source::test_support::TestDirectory::new("late-anim-handle");
    let assets = crate::assets::asset_manager::AssetManager::from_loose_root_for_test(root.path());
    rules.bind_scheduler_anim_assets(&["LATE".into()], &assets, "TEM", "TEMPERATE");
    for covered in [false, true] {
        if covered {
            sim.interner.cover_types(&rules);
        }
        assert!(by_id(&sim, &rules, late).is_some(), "covered: {covered}");
        assert_eq!(by_id(&sim, &rules, late), by_name(&rules, "LATE"));
        assert_eq!(by_id(&sim, &rules, boom), by_name(&rules, "BOOM"));
        let handle = sim.interner.anim_type_config_handle(late, &rules).unwrap();
        assert!(sim.interner.is_drop_zone_anim(handle, &rules));
        let boom_handle = sim.interner.anim_type_config_handle(boom, &rules).unwrap();
        assert!(!sim.interner.is_drop_zone_anim(boom_handle, &rules));
    }
}

#[test]
fn anim_config_handles_do_not_outlive_a_replaced_art_registry() {
    let mut rules = RuleSet::from_ini(&IniFile::from_str("[General]\n")).unwrap();
    rules.replace_art_registry_for_test(ArtRegistry::from_ini(&IniFile::from_str(
        "[BOOM]\nRate=100\n",
    )));
    let mut sim = crate::sim::world::Simulation::new();
    let boom = sim.interner.intern("BOOM");
    sim.resolve_type_handles(&rules);
    rules.replace_art_registry_for_test(ArtRegistry::from_ini(&IniFile::from_str(
        "[OTHER]\nRate=1\n[BOOM]\nRate=200\n",
    )));
    let config = sim
        .interner
        .anim_type_config(boom, &rules)
        .expect("BOOM keeps a config");
    assert!(std::ptr::eq(
        config,
        rules.art().anim_runtime_config("BOOM").unwrap()
    ));
}

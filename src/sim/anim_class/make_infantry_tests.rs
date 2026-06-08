use super::*;

#[test]
fn gsi_04_12_anim_make_infantry_marks_before_first_ai_and_clears_on_natural_end() {
    let rules = runtime_rules(
        "[GENDEATH]\nRate=900\nEnd=1\nLoopCount=1\nMakeInfantry=0\n",
        &[("GENDEATH", 1)],
    );
    let mut sim = Simulation::new();
    let type_id = sim.interner.intern("GENDEATH");
    let mut descriptor = runtime_descriptor(type_id, 0);
    descriptor.rx = 3;
    descriptor.ry = 4;
    descriptor.sub_x = SimFixed::from_num(192);
    descriptor.sub_y = SimFixed::from_num(64);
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

    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(3, 4), 0);
    sim.visit_anim(
        id,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    assert_eq!(
        sim.substrate.raw_cell_occupation.ground_bits(3, 4),
        0x04,
        "the first AI guard runs after MakeInfantry raw marking"
    );
    assert_eq!(sim.anim(id).unwrap().runtime.current_frame, 0);

    sim.session.set_binary_frame_for_test(1);
    sim.visit_anim(
        id,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();

    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(3, 4), 0);
    assert!(sim.substrate.pending_delete.contains_object(&id));
}

#[test]
fn gsi_04_12_anim_make_infantry_next_and_early_destroy_leave_destructive_mark_stale() {
    let rules = runtime_rules(
        "[GENDEATH]\nRate=900\nEnd=1\nLoopCount=1\nMakeInfantry=0\nNext=PLAIN\n\n\
         [PLAIN]\nRate=900\nEnd=1\nLoopCount=1\n",
        &[("GENDEATH", 1), ("PLAIN", 1)],
    );
    let mut sim = Simulation::new();
    let gen_type = sim.interner.intern("GENDEATH");
    let plain = sim.interner.intern("PLAIN");
    let mut descriptor = runtime_descriptor(gen_type, 0);
    descriptor.rx = 5;
    descriptor.ry = 6;
    descriptor.sub_x = SimFixed::from_num(64);
    descriptor.sub_y = SimFixed::from_num(192);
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

    sim.visit_anim(
        id,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(5, 6), 0x08);
    sim.session.set_binary_frame_for_test(1);
    sim.visit_anim(
        id,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();

    assert_eq!(sim.anim(id).unwrap().type_id, plain);
    assert_eq!(
        sim.substrate.raw_cell_occupation.ground_bits(5, 6),
        0x08,
        "Next takes priority and performs no MakeInfantry clear"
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
    assert_eq!(
        sim.substrate.raw_cell_occupation.ground_bits(5, 6),
        0x08,
        "generic Anim destruction does not repair the raw byte"
    );
}

#[test]
fn gsi_04_12_anim_make_infantry_mark_and_clear_keep_native_bridge_asymmetry() {
    let mut grid = RawCellOccupationGrid::new();

    apply_anim_raw_occupation(
        &mut grid,
        RawCellKey::Real(7, 8),
        0x10,
        416,
        416,
        true,
        AnimOccupationOperation::Mark,
    );
    assert_eq!(grid.ground_bits(7, 8), 0);
    assert_eq!(grid.deck_bits(7, 8), 0x10);
    apply_anim_raw_occupation(
        &mut grid,
        RawCellKey::Real(7, 8),
        0x10,
        416,
        416,
        false,
        AnimOccupationOperation::Clear,
    );
    assert_eq!(grid.deck_bits(7, 8), 0);

    apply_anim_raw_occupation(
        &mut grid,
        RawCellKey::Real(7, 8),
        0x10,
        416,
        416,
        false,
        AnimOccupationOperation::Mark,
    );
    assert_eq!(grid.ground_bits(7, 8), 0x10);
    apply_anim_raw_occupation(
        &mut grid,
        RawCellKey::Real(7, 8),
        0x10,
        416,
        416,
        false,
        AnimOccupationOperation::Clear,
    );
    assert_eq!(
        grid.ground_bits(7, 8),
        0x10,
        "height-only clear targets deck after a nonstructural ground mark"
    );
    assert_eq!(grid.deck_bits(7, 8), 0);
}

#[test]
fn a_make_infantry_anim_left_of_the_map_edge_occupies_cell_zero() {
    const SIZE: u16 = 8;
    let mut sim = Simulation::new();
    *sim.resolved_terrain = Some(
        crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(
            SIZE,
            SIZE,
            (0..SIZE)
                .flat_map(|y| {
                    (0..SIZE).map(move |x| crate::map::resolved_terrain::test_flat_cell(x, y))
                })
                .collect(),
        ),
    );

    let world = AnimWorldCoord {
        x: -128,
        y: 5 * 256 + 128,
        z: 0,
    };
    Simulation::apply_make_infantry_raw_occupation(
        &mut sim.substrate,
        &sim.resolved_terrain,
        world,
        AnimOccupationOperation::Mark,
    );
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(0, 5), 0x01);
    Simulation::apply_make_infantry_raw_occupation(
        &mut sim.substrate,
        &sim.resolved_terrain,
        world,
        AnimOccupationOperation::Clear,
    );
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(0, 5), 0);

    assert_eq!(
        Simulation::map_coord_cell(&sim.resolved_terrain, -128 - 256, world.y),
        None
    );
    assert_eq!(
        Simulation::map_coord_cell(&sim.resolved_terrain, 512 * 256 + 128, world.y),
        Some((0, 6))
    );
}

#[test]
fn a_make_infantry_anim_writes_owner_minus_one_on_a_real_or_dummy_cell() {
    const SIZE: u16 = 8;
    let mut sim = Simulation::new();
    *sim.resolved_terrain = Some(
        crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(
            SIZE,
            SIZE,
            (0..SIZE)
                .flat_map(|y| {
                    (0..SIZE).map(move |x| crate::map::resolved_terrain::test_flat_cell(x, y))
                })
                .collect(),
        ),
    );
    let house = InternedId::from_index(41);
    let ground = MovementLayer::Ground;

    sim.substrate
        .raw_cell_occupation
        .mark_ground_infantry(3, 3, 1 << 2, house);
    let on_map = AnimWorldCoord {
        x: 3 * 256 + 128,
        y: 3 * 256 + 128,
        z: 0,
    };
    Simulation::apply_make_infantry_raw_occupation(
        &mut sim.substrate,
        &sim.resolved_terrain,
        on_map,
        AnimOccupationOperation::Mark,
    );
    let raw = &sim.substrate.raw_cell_occupation;
    assert_eq!(raw.ground_bits(3, 3), 0x05);
    assert_eq!(raw.occupant_at(RawCellKey::Real(3, 3), ground).1, None);
    Simulation::apply_make_infantry_raw_occupation(
        &mut sim.substrate,
        &sim.resolved_terrain,
        on_map,
        AnimOccupationOperation::Clear,
    );
    let raw = &sim.substrate.raw_cell_occupation;
    assert_eq!(raw.ground_bits(3, 3), 0x04);
    assert_eq!(raw.occupant_at(RawCellKey::Real(3, 3), ground).1, None);

    sim.substrate.raw_cell_occupation.write_occupant(
        RawCellKey::Dummy,
        ground,
        1 << 3,
        Some(house),
        true,
    );
    let off_map = AnimWorldCoord {
        x: -384,
        y: 3 * 256 + 128,
        z: 0,
    };
    Simulation::apply_make_infantry_raw_occupation(
        &mut sim.substrate,
        &sim.resolved_terrain,
        off_map,
        AnimOccupationOperation::Mark,
    );
    let raw = &sim.substrate.raw_cell_occupation;
    assert_eq!(raw.bits_at(RawCellKey::Dummy, ground), 0x09);
    assert_eq!(raw.occupant_at(RawCellKey::Dummy, ground).1, None);
    Simulation::apply_make_infantry_raw_occupation(
        &mut sim.substrate,
        &sim.resolved_terrain,
        off_map,
        AnimOccupationOperation::Clear,
    );
    let raw = &sim.substrate.raw_cell_occupation;
    assert_eq!(raw.bits_at(RawCellKey::Dummy, ground), 0x08);
    assert_eq!(raw.occupant_at(RawCellKey::Dummy, ground).1, None);
}

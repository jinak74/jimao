use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::RulesLayerStack;
use crate::rules::retail_ini_fixture::{art_registry, retail_assets, retail_rules_and_art};
use crate::sim::anim_class::lifecycle::set_anim_owner_object;
use crate::sim::overlay_grid::OverlayGrid;

#[test]
#[ignore = "slow; CI runs it"]
fn animated_tiberium_checks_live_cell_identity_after_delay_without_cutting_the_visit() {
    let Some((mut root, mut art)) = retail_rules_and_art() else {
        return;
    };
    root.merge(&IniFile::from_str(
        "[Animations]\n9999=TIBLIVE\n[TIB01]\nCellAnim=TIBLIVE\n",
    ));
    art.merge(&IniFile::from_str(
        "[TIBLIVE]\nImage=SMKPUFF\nIsAnimatedTiberium=yes\nRate=900\n",
    ));
    let processed = RulesLayerStack::new(root)
        .process_with_fixed_art(&art)
        .unwrap();
    let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
    rules.install_art_data(art_registry(&art));
    let (_, mut assets) = retail_assets().expect("retail animation shape");
    crate::map::theater::load_theater(&mut assets, "TEMPERATE").unwrap();
    assert_eq!(
        rules.bind_anim_class_assets(&["TIBLIVE".into()], &assets, "TEM", "TEMPERATE"),
        0
    );
    assert!(
        rules
            .art()
            .anim_runtime_config("TIBLIVE")
            .unwrap()
            .is_animated_tiberium
    );
    let overlays = rules.overlay_registry().clone();
    let ore = overlays.id_for_name("TIB01").unwrap();
    assert_eq!(
        overlays.flags(ore).unwrap().cell_anim.as_deref(),
        Some("TIBLIVE")
    );

    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 31);
    *sim.overlay_grid_mut_for_test() = Some(OverlayGrid::new(32, 32));
    let owner = sim
        .spawn_object_at_height("E1", "Americans", 12, 12, 0, 0, &rules)
        .unwrap();
    let type_name = sim.interner.intern("TIBLIVE");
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
            delay: 1,
            ..AnimClassSpawnDescriptor::new(type_name, 1, 17, SimFixed::ZERO, SimFixed::ZERO, 0)
        },

        AnimWorldCoord {
            x: 383,
            y: 16 * 256 + 384,
            z: 777,
        },
    )
    .unwrap();
    assert!(set_anim_owner_object(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
        id,
        Some(owner),
        &rules
    ));
    assert!(
        sim.anim(id).unwrap().world_coord.x < 0,
        "stored and virtual coordinates differ"
    );
    let visit = |sim: &mut Simulation, frame| {
        sim.session.set_binary_frame_for_test(frame);
        sim.visit_anim(id, &rules, Some(&overlays), &mut FrameEffects::default())
            .unwrap();
    };
    visit(&mut sim, 0);
    visit(&mut sim, 1);
    assert!(
        !sim.anim(id).unwrap().runtime.inactive,
        "guard/delay skip the missing cell"
    );
    sim.overlay_grid_mut_for_test()
        .as_mut()
        .unwrap()
        .place_overlay(0, 16, ore, 0);
    visit(&mut sim, 2);
    assert!(
        !sim.anim(id).unwrap().runtime.inactive,
        "matching physical AnimType survives"
    );
    let frame = sim.anim(id).unwrap().runtime.current_frame;
    sim.overlay_grid_mut_for_test()
        .as_mut()
        .unwrap()
        .clear_overlay(0, 16);
    visit(&mut sim, 3);
    let anim = sim.anim(id).unwrap();
    assert!(anim.runtime.inactive);
    assert_eq!(
        anim.runtime.current_frame,
        frame + 1,
        "mismatch does not cut this visit"
    );
    assert!(!sim.substrate.pending_delete.contains_object(&id));
    visit(&mut sim, 4);
    assert!(sim.substrate.pending_delete.contains_object(&id));
    assert_eq!(sim.anim(id).unwrap().owner_entity(), None);
}

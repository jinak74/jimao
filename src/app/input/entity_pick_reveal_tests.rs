use super::*;

#[test]
#[ignore = "requires retail SOV01 assets"]
fn sov01_trigger_revealed_hill_bunkers_can_be_targeted_without_tank_sight() {
    let (retail, _) = crate::rules::retail_ini_fixture::retail_assets().unwrap();
    let mut scene = crate::headless_scenario::load(&retail, "SOV01UMD.MAP", 339173046)
        .expect("retail SOV01 scenario");
    let runtime = &mut scene.runtime;
    let sim = &mut runtime.simulation;
    let rules = &runtime.resources.rules;

    let bunkers: Vec<_> = scene
        .map
        .entities
        .iter()
        .filter(|e| e.type_id == "GAPILL")
        .collect();
    assert_eq!(bunkers.len(), 6);
    let mut targets = Vec::new();
    for bunker in bunkers {
        targets.push(
            sim.spawn_object(
                "GAPILL",
                "Neutral",
                bunker.cell_x,
                bunker.cell_y,
                bunker.facing,
                rules,
            )
            .expect("authored bunker cell"),
        );
    }
    let viewer = sim.session().current_house().unwrap();
    let viewer_name = sim.resolve(viewer).to_owned();

    for waypoint in [63, 66, 71, 99, 100, 114, 437, 647] {
        assert!(
            sim.trigger_reveal_at_waypoint(waypoint, crate::sim::world::UninitContext::new(rules),)
        );
    }
    let terrain = sim.resolved_terrain().unwrap();

    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let mut mismatches = Vec::new();
    let mut checked = 0;
    for id in targets {
        let target = sim.entities().get(id).unwrap();
        let point = crate::sim::movement::ground_pose::position_world_coord(&target.position);
        let shrouded = crate::sim::vision::point_is_shrouded(sim.fog(), &cells, viewer, point);
        let (sx, sy) = crate::render::locomotor_visual::ground_screen_position(&target.position);
        let hover = hover_target_at_point(&*sim, sx, sy, &viewer_name, false);
        println!(
            "target={} cell=({}, {}) z={} raw_mapped={} native_shrouded={shrouded} hover={hover:?}",
            target.stable_id(),
            target.position.rx(),
            target.position.ry(),
            point.z,
            sim.fog()
                .is_cell_revealed(viewer, target.position.rx(), target.position.ry())
        );
        if !shrouded {
            checked += 1;
            if hover
                != Some(HoverTargetKindWithId {
                    kind: HoverTargetKind::EnemyStructure,
                    stable_id: target.stable_id(),
                })
            {
                mismatches.push(target.stable_id());
            }
        }
    }
    assert!(checked > 0, "retail trigger must reveal a bunker");
    assert!(
        mismatches.is_empty(),
        "revealed targets rejected by input: {mismatches:?}"
    );
}

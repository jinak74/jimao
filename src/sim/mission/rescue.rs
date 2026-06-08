use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::components::NavTargetRef;
use crate::sim::mission::authority::{LiveReadyInputProvider, rate_epilogue};
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::world::house_return_cell;
use crate::sim::world::{FrameEffects, Simulation};

pub(crate) fn mission_rescue(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    id: u64,
    effects: &mut FrameEffects<'_>,
) -> i32 {
    let Some(actor) = sim.substrate.entities.get(id) else {
        return 1;
    };
    let state = actor.mission.handler_state();
    if state == 1 && actor.navigation.nav_com().is_none() {
        sim.substrate
            .entities
            .get_mut(id)
            .expect("Rescue receiver")
            .set_archive_target(None);
        let _ = sim.mission_queue_exact(
            id,
            MissionId::from_known(MissionType::AreaGuard),
            0,
            sim.session.binary_frame(),
            &LiveReadyInputProvider { rules },
        );
        let _ = sim
            .substrate
            .mission_commence_exact(id, sim.session.binary_frame());
    } else if state == 0 && actor.attack_target.target().is_none() {
        if actor.archive_target().is_none() {
            let post = crate::sim::movement::ground_pose::physical_cell_target(
                &sim.substrate.entities,
                sim.resolved_terrain.as_ref(),
                id,
            );
            sim.substrate
                .entities
                .get_mut(id)
                .expect("Rescue receiver")
                .set_archive_target(post);
        }
        sim.substrate
            .entities
            .get_mut(id)
            .expect("Rescue receiver")
            .seldom
            .foot_retarget_after_stop
            .clear_for_rescue();
        let archive = sim
            .substrate
            .entities
            .get(id)
            .and_then(|actor| actor.archive_target());
        let coords = |sim: &Simulation, target| {
            crate::sim::movement::ground_pose::target_get_coords(
                target,
                &sim.substrate.entities,
                &sim.substrate.voxel_anims,
                &sim.terrain_objects,
                sim.resolved_terrain
                    .as_ref()
                    .map(crate::map::resolved_terrain::NativeCellQuery::canonical)
                    .as_ref(),
            )
            .map(|coord| [coord.x, coord.y, coord.z])
        };
        let point = archive.and_then(|post| coords(sim, post));
        let pick = point.and_then(|point| {
            sim.greatest_threat_represented(
                rules,
                registry,
                id,
                crate::sim::combat::ScanMission::Hunt,
                Some(point),
            )
        });
        if let (Some(point), Some(pick)) = (point, pick)
            && let Some(target) = coords(sim, pick)
        {

            let distance = crate::util::native_x87::object_distance(point, target, None);
            let range = crate::sim::combat::threat_range::object_threat_range(
                &sim.substrate.entities,
                &sim.interner,
                id,
                rules,
            );
            if i64::from(distance) * 2 < i64::from(range) * 3 {
                let _ = sim.assign_target_represented(id, Some(pick), rules, effects);
            }
        }
        if sim
            .substrate
            .entities
            .get(id)
            .is_some_and(|actor| actor.attack_target.target().is_some())
        {
            return 1;
        }
        sim.substrate
            .entities
            .get_mut(id)
            .expect("Rescue receiver")
            .mission
            .set_handler_state(1);
        let owner = sim
            .substrate
            .entities
            .get(id)
            .expect("Rescue receiver")
            .owner();
        let destination = house_return_cell(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities,
            &sim.terrain_objects,
            &mut sim.scenario_rng,
            &sim.houses,
            sim.zone_grid.as_ref(),
            sim.path_grid.as_deref(),
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            sim.session.binary_frame(),
            owner,
            id,
        )
        .map(|(rx, ry)| NavTargetRef::cell(rx, ry));
        let _ = sim.assign_destination_represented(id, destination, rules, effects);
        sim.substrate
            .entities
            .get_mut(id)
            .expect("Rescue receiver")
            .set_archive_target(None);
    } else if state == 0 {

        sim.approach_target(id, rules, registry, effects);
    }
    let mission = sim
        .substrate
        .entities
        .get(id)
        .and_then(|actor| actor.mission.current().known())
        .unwrap_or(MissionType::Rescue);
    rate_epilogue(rules, mission, &mut sim.scenario_rng)
}

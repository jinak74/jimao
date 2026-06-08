use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::mission::MissionType;
use crate::sim::projectile::ProjectileStore;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::CallFollowUp;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;

const APPROACH_FRAMES: i32 = 3;

const OVERFLY_FRAMES: i32 = 5;

pub(super) fn approach(
    substrate: &mut ObjectSubstrate,
    terrain_objects: &TerrainObjectStore,
    projectiles: &ProjectileStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> i32 {
    let Some(entity) = substrate.entities.get(id) else {
        return APPROACH_FRAMES;
    };
    match entity.attack_target.target() {
        None => {
            let notes = &mut substrate.call_follow_ups;
            notes.push(CallFollowUp::AircraftDestination { id, target: None });
            notes.push(CallFollowUp::QueueMission {
                id,
                mission: MissionType::Retreat,
                commence: false,
            });
        }
        Some(target) if super::nav_com_absent(&substrate.entities, id) => {
            substrate
                .call_follow_ups
                .push(CallFollowUp::AircraftDestination {
                    id,
                    target: Some(target.into()),
                });
        }
        Some(target) => {
            if super::target_distance(
                &substrate.entities,
                terrain_objects,
                projectiles,
                terrain,
                id,
                Some(target),
            ) <= rules.general.paradrop_radius
            {
                crate::sim::mission::authority::queue_mission(
                    &mut substrate.entities,
                    id,
                    MissionType::ParadropOverfly,
                );
                if let Some(entity) = substrate.entities.get_mut(id) {
                    entity.mission_leaf.take_paradrop_pass();
                }
            }
        }
    }
    APPROACH_FRAMES
}

pub(super) fn overfly(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    frame_effects: &mut FrameEffects<'_>,
) -> i32 {
    let Some(entity) = sim.substrate.entities.get_mut(id) else {
        return OVERFLY_FRAMES;
    };
    entity.mission_leaf.set_aircraft_action_latch(true);
    let target = entity.attack_target.target();
    let carrying = entity
        .passenger_role()
        .cargo()
        .is_some_and(|cargo| cargo.count() > 0);
    let Some(target) = target.filter(|_| carrying) else {
        give_up(sim, id, rules, frame_effects);
        return OVERFLY_FRAMES;
    };
    if super::target_distance(
        &sim.substrate.entities,
        &sim.terrain_objects,
        &sim.projectiles,
        sim.resolved_terrain.as_ref(),
        id,
        Some(target),
    ) > rules.general.paradrop_radius
    {
        let Some(entity) = sim.substrate.entities.get_mut(id) else {
            return OVERFLY_FRAMES;
        };
        entity.mission_leaf.set_aircraft_action_latch(false);
        let passes_left = entity
            .mission_leaf
            .as_aircraft()
            .is_some_and(|leaf| leaf.paradrop_passes() > 0);
        if passes_left {
            crate::sim::mission::authority::queue_mission(
                &mut sim.substrate.entities,
                id,
                MissionType::ParadropApproach,
            );
        } else {
            give_up(sim, id, rules, frame_effects);
        }
        return OVERFLY_FRAMES;
    }
    let over_playfield = sim.substrate.entities.get(id).is_some_and(|plane| {
        let location = crate::sim::movement::ground_pose::object_location(
            plane,
            sim.resolved_terrain.as_ref(),
        );
        crate::sim::cell_rect::cell_is_in_playfield_leptons(
            (location.x, location.y, location.z),
            sim.playfield_bounds(),
            sim.resolved_terrain.as_ref(),
        )
    });
    if over_playfield {
        super::drop_payload::drop_payload(sim, id, rules, frame_effects);
    }
    OVERFLY_FRAMES
}

fn give_up(sim: &mut Simulation, id: u64, rules: &RuleSet, frame_effects: &mut FrameEffects<'_>) {
    if let Some(entity) = sim.substrate.entities.get_mut(id) {
        entity.mission_leaf.set_aircraft_action_latch(false);
        crate::sim::mission::concrete_effects::represented_assign_target(
            entity,
            None,
            rules.ares_form(),
            rules.npatch_fixes(),
        );
    }

    sim.assign_aircraft_destination(id, None, rules, frame_effects);
    crate::sim::mission::authority::queue_mission(
        &mut sim.substrate.entities,
        id,
        MissionType::Retreat,
    );
}

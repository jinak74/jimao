mod airfield;
pub mod attack_mission;
pub mod carryall;
pub mod drop_payload;
pub(crate) mod enter_mission;
pub(crate) mod fire_at;
pub(crate) mod guard_mission;
mod hunt_mission;
mod idle_entry;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use idle_entry::record_idle_calls_for_test;
pub(crate) use idle_entry::{enter_idle_mode_after_attack, enter_idle_mode_for};
pub(crate) mod landing_base;
mod leave_map;
#[cfg(all(test, tests_sim_a_b))]
mod leave_map_tests;
pub(crate) mod move_mission;
pub mod paradrop_mission;
mod patrol_mission;
mod retreat_mission;
pub(crate) mod spyplane_mission;
mod trailer;

#[cfg(all(test, tests_sim_a_b))]
mod ai_head_tests;
#[cfg(all(test, tests_sim_a_b))]
mod dock_cycle_tests;
#[cfg(all(test, tests_sim_a_b))]
mod foot_mission_tests;
#[cfg(all(test, tests_sim_a_b))]
mod release_tests;
#[cfg(all(test, tests_sim_a_b))]
mod team_strike_tests;
#[cfg(all(test, tests_sim_a_b))]
mod trailer_tests;

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::aircraft::carryall::is_carryall;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::mission::{MISSION_STUB_FRAMES, MissionId, MissionType};
use crate::sim::projectile::ProjectileStore;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::aircraft_approach;
use crate::sim::world::aircraft_approach_face;
use crate::sim::world::aircraft_begin_attack;
use crate::sim::world::aircraft_reengage;
use crate::sim::world::aircraft_reengage_state;
use crate::sim::world::damage_consequences::DamageCommitReceipt;
use crate::sim::world::{FrameEffects, ObjectAiCtx, Simulation};
pub(crate) use airfield::aircraft_find_docking_bay;
pub(crate) use airfield::aircraft_nearest_friendly_airfield_cell;
pub(crate) use leave_map::aircraft_may_leave_map;
pub(crate) use leave_map::remove_aircraft_off_map;
use std::ops::ControlFlow;
pub(crate) use trailer::emit_aircraft_trailer;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct MissionOnly(bool);

impl MissionOnly {

    pub(crate) const fn get(self) -> bool {
        self.0
    }

    pub fn mark(&mut self) {
        self.0 = true;
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn tick_aircraft_missions(
    sim: &mut Simulation,
    rules: &RuleSet,
) -> std::collections::BTreeSet<u64> {
    let order = sim.substrate.logic.as_slice().to_vec();
    order
        .into_iter()

        .filter(|&id| dispatch_mission(sim, id, rules, &mut ObjectAiCtx::default()).is_some())
        .collect()
}

pub(crate) fn handler_state(entity: &GameEntity) -> u8 {
    u8::try_from(entity.mission.handler_state()).unwrap_or(u8::MAX)
}

pub(crate) fn attack_state(entity: &GameEntity) -> Option<u8> {
    (entity.category() == EntityCategory::Aircraft
        && entity.mission.current() == MissionId::from_known(MissionType::Attack))
    .then(|| handler_state(entity))
}

const LATCH_KEEPING_MISSIONS: [MissionType; 4] = [
    MissionType::Attack,
    MissionType::ParadropOverfly,
    MissionType::SpyplaneApproach,
    MissionType::SpyplaneOverfly,
];

pub(crate) fn ai_head_latch_clear(entity: &mut GameEntity) {
    if entity.mission_leaf.as_aircraft().is_none() {
        return;
    }
    let keeps = entity
        .mission
        .current()
        .known()
        .is_some_and(|mission| LATCH_KEEPING_MISSIONS.contains(&mission));
    if !keeps {
        entity.mission_leaf.set_aircraft_action_latch(false);
    }
}

pub(crate) fn restart_patrol(entity: &mut GameEntity) {
    entity.mission.set_handler_state(0);
    entity.mission_leaf.set_aircraft_action_latch(false);
}

pub(crate) fn restart_patrol_after_restore(entity: &mut GameEntity) {
    if entity.category() == EntityCategory::Aircraft
        && entity.mission.current() == MissionId::from_known(MissionType::Patrol)
    {
        restart_patrol(entity);
    }
}

pub(crate) fn dispatch_mission(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
) -> Option<DamageCommitReceipt> {
    let now = sim.session.binary_frame();
    let entity = sim.substrate.entities.get(id)?;
    if entity.category() != EntityCategory::Aircraft || !entity.mission_handler_due(now) {
        return None;
    }
    let registry = ctx.overlay_registry;
    let delay = match entity.mission.current().known() {
        Some(MissionType::Move) => {
            let state = handler_state(entity);

            let (next, delay) = if is_carryall(&sim.substrate.entities, &sim.interner, id, rules) {
                sim.aircraft_move_carryall(id, state, rules, &mut ctx.effects)
            } else {
                sim.aircraft_move(id, state, rules, &mut ctx.effects)
            };
            write_state(&mut sim.substrate, id, state, next);
            delay
        }
        Some(MissionType::Attack) => {
            let state = handler_state(entity);
            let Some((next, delay)) = attack_visit(sim, id, state, rules, &mut ctx.effects) else {

                return Some(sim.commit_fire_visit(
                    crate::sim::combat::world_fire::FireVisit::AircraftStrike(id),
                    rules,
                    registry,
                    &mut ctx.effects,
                ));
            };
            write_state(&mut sim.substrate, id, state, next);
            delay
        }
        Some(MissionType::Guard | MissionType::Sticky) => {
            sim.aircraft_mission_guard(id, rules, ctx)
        }
        Some(MissionType::AreaGuard) => sim.aircraft_mission_area_guard(id, rules, ctx),
        Some(MissionType::Enter) => sim.aircraft_mission_enter(id, rules, &mut ctx.effects),
        Some(MissionType::Hunt) => sim.aircraft_mission_hunt(id, rules, ctx),
        Some(MissionType::Patrol) => sim.aircraft_mission_patrol(id, rules, ctx),
        Some(MissionType::Retreat) => retreat_mission::retreat(sim, id, rules, &mut ctx.effects),
        Some(MissionType::Unload) => {
            crate::sim::transport_unload::mission_unload(sim, id, rules, registry, &mut ctx.effects)
        }
        Some(MissionType::ParadropApproach) => {
            let delay = paradrop_mission::approach(
                &mut sim.substrate,
                &sim.terrain_objects,
                &sim.projectiles,
                sim.resolved_terrain.as_ref(),
                id,
                rules,
            );
            sim.apply_call_follow_ups(rules, &mut ctx.effects);
            delay
        }
        Some(MissionType::ParadropOverfly) => {
            paradrop_mission::overfly(sim, id, rules, &mut ctx.effects)
        }
        Some(MissionType::SpyplaneApproach) => {
            spyplane_mission::approach(sim, id, rules, &mut ctx.effects)
        }
        Some(MissionType::SpyplaneOverfly) => {
            let delay = spyplane_mission::overfly(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &mut sim.substrate.discovery_follow_ups,
                &mut sim.substrate.call_follow_ups,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.fog,
                &sim.house_alliances,
                &mut sim.sound_events,
                &sim.projectiles,
                &mut sim.houses,
                &sim.reveal_viewers,
                &sim.path_grid,
                &sim.resolved_terrain,
                &mut sim.dirty_cells,
                &mut sim.power_states,
                &sim.trigger_runtime,
                id,
                rules,
                &mut ctx.effects,
            );
            sim.apply_call_follow_ups(rules, &mut ctx.effects);
            delay
        }
        Some(MissionType::Capture | MissionType::Sabotage) => {

            crate::sim::mission::capture::mission_capture(
                sim,
                rules,
                registry,
                id,
                &mut ctx.effects,
            )
        }
        Some(MissionType::Eaten) => {

            crate::sim::mission::eaten::mission_eaten(sim, rules, registry, id, &mut ctx.effects)
        }
        Some(MissionType::Rescue) => {

            crate::sim::mission::rescue::mission_rescue(sim, rules, registry, id, &mut ctx.effects)
        }
        _ => MISSION_STUB_FRAMES,
    };
    if let Some(entity) = sim.substrate.entities.get_mut(id) {
        entity.mission.write_dispatch_epilogue(now as i32, delay);
    }
    None
}

fn target_distance(
    entity_store: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    projectiles: &ProjectileStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    target: Option<crate::sim::combat::TargetKind>,
) -> i32 {
    let entities = entity_store;
    target
        .zip(entities.get(id))
        .and_then(|(target, plane)| {
            crate::sim::combat::object_distance_to(
                plane.stable_id(),
                &target,
                entity_store,
                terrain_objects,
                projectiles,
                terrain,
            )
        })
        .unwrap_or(0)
}

fn nav_com_absent(entities: &EntityStore, id: u64) -> bool {
    entities
        .get(id)
        .is_some_and(|plane| plane.navigation.nav_com().is_none())
}

fn write_state(substrate: &mut crate::sim::world::ObjectSubstrate, id: u64, read: u8, next: u8) {
    if next != read
        && let Some(entity) = substrate.entities.get_mut(id)
    {
        entity.mission.set_handler_state(u32::from(next));
    }
}

fn attack_visit(
    sim: &mut Simulation,
    id: u64,
    state: u8,
    rules: &RuleSet,
    frame_effects: &mut FrameEffects<'_>,
) -> Option<(u8, i32)> {
    if let Some(entity) = sim.substrate.entities.get_mut(id) {
        attack_mission::enter_attack_state(entity, state);
    }
    Some(match state {
        0 => aircraft_begin_attack(&sim.substrate.entities, &sim.terrain_objects, id),
        1 => {
            let set = aircraft_reengage(
                sim.playfield_bounds(),
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &mut sim.substrate.call_follow_ups,
                &sim.substrate.voxel_anims,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &mut sim.scenario_rng,
                &sim.fog,
                sim.resolved_terrain.as_ref(),
                id,
                rules,
            );
            sim.apply_call_follow_ups(rules, frame_effects);
            aircraft_reengage_state(
                &sim.substrate.entities,
                &mut sim.scenario_rng,
                id,
                set,
                rules,
            )
        }
        3 => {
            let state = match aircraft_approach(
                &sim.substrate.entities,
                &mut sim.substrate.call_follow_ups,
                &sim.interner,
                &sim.terrain_objects,
                &sim.projectiles,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                id,
                rules,
            ) {
                ControlFlow::Break(state) => state,
                ControlFlow::Continue(target) => {
                    sim.apply_call_follow_ups(rules, frame_effects);
                    let state = aircraft_approach_face(
                        &mut sim.substrate.entities,
                        &mut sim.substrate.call_follow_ups,
                        &sim.substrate.voxel_anims,
                        &sim.interner,
                        &sim.terrain_objects,
                        &sim.projectiles,
                        sim.resolved_terrain.as_ref(),
                        sim.session.binary_frame(),
                        id,
                        target,
                        rules,
                    );
                    sim.apply_call_follow_ups(rules, frame_effects);
                    state
                }
            };
            (state, 1)
        }

        4..=9 => return None,
        10 => sim.aircraft_exit(id, rules, frame_effects),

        state => (
            state,
            crate::sim::mission::authority::rate_epilogue(
                rules,
                MissionType::Attack,
                &mut sim.scenario_rng,
            ),
        ),
    })
}

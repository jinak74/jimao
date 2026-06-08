use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::object_type::ObjectType;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement;
use crate::sim::movement::ScatterFlags;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::owner_is_human;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct DeployContinuation {
    pending: bool,
}

impl DeployContinuation {

    pub(crate) const fn is_pending(self) -> bool {
        self.pending
    }

    pub(crate) fn raise(&mut self) {
        self.pending = true;
    }

    pub(crate) fn clear(&mut self) {
        self.pending = false;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_for_test(&mut self, pending: bool) {
        self.pending = pending;
    }
}

const TRY_TO_DEPLOY_SITES: [(i16, i16); 36] = [
    (0, -1),
    (0, -2),
    (1, -2),
    (-1, -2),
    (0, -3),
    (1, -3),
    (-1, -3),
    (2, -3),
    (-2, -3),
    (0, -4),
    (1, -4),
    (-1, -4),
    (2, -4),
    (-2, -4),
    (0, 1),
    (0, 2),
    (1, 2),
    (-1, 2),
    (0, 3),
    (1, 3),
    (-1, 3),
    (2, 3),
    (-2, 3),
    (0, 4),
    (1, 4),
    (-1, 4),
    (2, 4),
    (-2, 4),
    (-1, 0),
    (-2, 0),
    (-3, 0),
    (-4, 0),
    (1, 0),
    (2, 0),
    (3, 0),
    (4, 0),
];

pub(crate) fn deploys_into<'r>(
    interner: &StringInterner,
    entity: &GameEntity,
    rules: &'r RuleSet,
) -> Option<&'r ObjectType> {
    let obj = interner.object_type(entity.type_ref(), rules)?;
    rules.object(obj.deploys_into.as_deref()?)
}

fn deploys_into_build_const(
    interner: &StringInterner,
    entity: &GameEntity,
    rules: &RuleSet,
) -> bool {
    deploys_into(interner, entity, rules).is_some_and(|yard| yard.build_const_eligible())
}

fn owner_builds_its_own_base(
    session: &ScenarioSession,
    houses: &Houses,
    entity: &GameEntity,
) -> bool {
    houses.get(&entity.owner()).is_some_and(|house| {
        house.ai_activation().auto_base_building
            && !house.is_controlled_by_human(session.rule_policy())
    })
}

pub(crate) fn ai_queue_hunt(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) {
    let Some(entity) = entities.get(id) else {
        return;
    };
    let hunts = deploys_into_build_const(interner, entity, rules)
        && owner_builds_its_own_base(session, houses, entity)
        && session.rule_policy().uses_managed_ai_base()
        && houses
            .get(&entity.owner())
            .is_some_and(|house| house.build_const_order().is_empty())
        && !matches!(
            entity.mission.current().known(),
            Some(MissionType::Hunt | MissionType::Unload)
        );
    if hunts {
        queue(
            occupancy,
            entities,
            interner,
            houses,
            terrain,
            session.binary_frame(),
            id,
            MissionType::Hunt,
            rules,
        );
    }
}

pub(crate) fn hunt_deploys(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    deploys_into(interner, entity, rules).is_some_and(|yard| {
        yard.build_const_eligible()
            || entity.attack_target.target().is_some()
            || owner_is_human(session, houses, entity.owner())
    })
}

pub(crate) fn mission_hunt_deploy(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> i32 {
    match sim
        .substrate
        .entities
        .get(id)
        .map(|e| e.mission.handler_state())
    {
        Some(0) => {
            if try_to_deploy(sim, id, rules, registry, effects)
                && sim.deploy_mcv(id, rules, registry, effects)
                && let Some(entity) = sim.substrate.entities.get_mut(id)
            {
                entity.mission.set_handler_state(1);
            }
        }
        Some(1) => {
            if let Some(entity) = sim.substrate.entities.get_mut(id)
                && !entity.seldom.mcv_deploy_pending.is_pending()
            {
                entity.mission.set_handler_state(0);
            }
        }
        _ => {}
    }
    Simulation::mission_rate_epilogue_for(
        &mut sim.scenario_rng,
        &sim.substrate,
        rules,
        id,
        MissionType::Hunt,
    )
}

pub(crate) fn try_to_deploy(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let Some((yard, cell, owner)) = sim.substrate.entities.get(id).and_then(|entity| {
        Some((
            deploys_into(&sim.interner, entity, rules)?,
            (entity.position.rx() as i16, entity.position.ry() as i16),
            entity.owner(),
        ))
    }) else {
        return true;
    };
    let has_destination = |sim: &Simulation| {
        sim.substrate
            .entities
            .get(id)
            .is_some_and(|e| e.navigation.nav_com().is_some())
    };
    let origin_of = |cell: (i16, i16)| (cell.0.wrapping_sub(1), cell.1.wrapping_sub(1));
    foot_mark_remove(
        sim.playfield_bounds(),
        &mut sim.substrate,
        &sim.interner,
        &mut sim.lifecycle_test_events,
        &mut sim.zone_grid,
        &mut sim.path_grid,
        &sim.structure_navigation_cells,
        &mut sim.resolved_terrain,
        &mut sim.overlay_grid,
        id,
        rules,
        registry,
    );
    if !has_destination(sim) {
        if crate::sim::build_site::can_place_building_at(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            rules,
            registry,
            yard,
            origin_of(cell),
            None,
            None,
            None,
        ) {
            foot_mark_put(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &sim.interner,
                &sim.session,
                &sim.fog,
                &mut sim.lifecycle_test_events,
                &mut sim.houses,
                &mut sim.zone_grid,
                &mut sim.path_grid,
                &sim.structure_navigation_cells,
                &mut sim.resolved_terrain,
                &mut sim.overlay_grid,
                &mut sim.power_states,
                &sim.trigger_runtime,
                id,
                rules,
                registry,
            );
            return true;
        }

        if let Some(site) = TRY_TO_DEPLOY_SITES
            .iter()
            .map(|&(dx, dy)| (cell.0.wrapping_add(dx), cell.1.wrapping_add(dy)))
            .find(|&site| {
                crate::sim::build_site::can_place_building_at(
                    sim.playfield_bounds(),
                    sim.object_placement_scope_depth(),
                    &sim.substrate.occupancy,
                    &sim.substrate.raw_cell_occupation,
                    &sim.substrate.entities,
                    &sim.interner,
                    &sim.terrain_objects,
                    &sim.session,
                    &sim.debug_tools,
                    &sim.houses,
                    sim.resolved_terrain.as_ref(),
                    sim.overlay_grid.as_ref(),
                    rules,
                    registry,
                    yard,
                    origin_of(site),
                    None,
                    None,
                    None,
                )
            })
        {

            sim.set_unit_destination(
                id,
                crate::sim::components::NavTargetRef::cell(site.0 as u16, site.1 as u16),
                rules,
                true,
                effects,
            );
        }
    }
    foot_mark_put(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.houses,
        &mut sim.zone_grid,
        &mut sim.path_grid,
        &sim.structure_navigation_cells,
        &mut sim.resolved_terrain,
        &mut sim.overlay_grid,
        &mut sim.power_states,
        &sim.trigger_runtime,
        id,
        rules,
        registry,
    );

    if !has_destination(sim)
        && !owner_is_human(&sim.session, &sim.houses, owner)
        && let Err(cause) = sim.scatter(
            id,
            None,
            ScatterFlags::new(false, false),
            rules,
            registry,
            effects,
        )
    {
        log::debug!("MCV {id} did not scatter: {cause}");
    }
    false
}

pub(crate) fn guard_queues_unload(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
) -> bool {
    entities.get(id).is_some_and(|entity| {
        deploys_into_build_const(interner, entity, rules)
            && owner_builds_its_own_base(session, houses, entity)
    })
}

pub(crate) fn is_mcv(interner: &StringInterner, entity: &GameEntity, rules: &RuleSet) -> bool {
    entity.category() == EntityCategory::Unit
        && interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|obj| {

                obj.deploys_into
                    .as_deref()
                    .is_some_and(|name| rules.object(name).is_some())
                    && obj.passengers == 0
                    && !obj.harvester
            })
}

pub(crate) fn yield_base_hunts(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    owner: InternedId,
    rules: &RuleSet,
) {
    let hunt = MissionId::from_known(MissionType::Hunt);
    let hunting: Vec<u64> = entities
        .owned_ids(owner, EntityCategory::Unit)
        .iter()
        .copied()
        .filter(|&id| {
            entities.get(id).is_some_and(|entity| {
                (entity.mission.current() == hunt || entity.mission.queued() == hunt)
                    && deploys_into_build_const(interner, entity, rules)
            })
        })
        .collect();
    for id in hunting {
        queue_guard(
            occupancy,
            entities,
            interner,
            houses,
            terrain,
            binary_frame,
            id,
            rules,
        );
    }
}

pub(crate) fn queue_guard(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) {
    queue(
        occupancy,
        entities,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        MissionType::Guard,
        rules,
    );
}

fn queue(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    mission: MissionType,
    rules: &RuleSet,
) {
    let _ = mission_queue_exact(
        occupancy,
        &mut *entities,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        MissionId::from_known(mission),
        0,
        binary_frame,
        &LiveReadyInputProvider { rules },
    );
}

pub(crate) fn mission_unload(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> i32 {
    let state = sim
        .substrate
        .entities
        .get(id)
        .map(|e| e.mission.handler_state());
    if state == Some(0) {

        crate::sim::radio::transmit_object_message_to_contact(
            &mut sim.substrate,
            &sim.interner,
            &sim.house_alliances,
            &sim.houses,
            &sim.ares_tunnels,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            &mut sim.lifecycle_test_events,
            id,
            crate::sim::radio::RadioMessage::Break,
            rules,
        );
        if let Some(e) = sim.substrate.entities.get_mut(id) {

            e.navigation.path_replay_mut().exhaust();
            e.mission.set_handler_state(1);
        }

    }
    let now = sim.session.binary_frame();
    match state {
        Some(0 | 1) => {

            let moving = sim
                .substrate
                .entities
                .get(id)
                .is_some_and(|e| movement::motion_query::is_moving(e) == Some(true));
            if moving {

                let queued = sim.substrate.entities.get(id).map(|e| e.mission.queued());
                if queued.is_some_and(|queued| {
                    queued != MissionId::NONE
                        && queued != MissionId::from_known(MissionType::Unload)
                }) {
                    let _ = sim.substrate.mission_commence_exact(id, now);
                }
            } else {
                sim.deploy_mcv(id, rules, registry, effects);
                finish_initial_attempt(
                    &sim.substrate.occupancy,
                    &mut sim.substrate.entities,
                    &sim.interner,
                    &sim.session,
                    &sim.houses,
                    sim.resolved_terrain.as_ref(),
                    id,
                    rules,
                );
            }
        }
        Some(2) => {
            let pending = sim
                .substrate
                .entities
                .get(id)
                .is_some_and(|e| e.seldom.mcv_deploy_pending.is_pending());
            if pending {
                let accepted = sim.deploy_mcv(id, rules, registry, effects);
                finish_retry(&mut sim.substrate, id, accepted);
            } else {

                sim.unit_enter_idle_mode(id, rules, false, effects);
                let _ = sim.substrate.mission_commence_exact(id, now);
            }
        }
        _ => {}
    }
    Simulation::mission_rate_epilogue_for(
        &mut sim.scenario_rng,
        &sim.substrate,
        rules,
        id,
        MissionType::Unload,
    )
}

pub(crate) fn finish_initial_attempt(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) {
    if let Some(e) = entities.get(id).filter(|e| !e.death.is_dying()) {
        if e.seldom.mcv_deploy_pending.is_pending() {
            entities.get_mut(id).unwrap().mission.set_handler_state(2);
        } else {

            let hunt = houses
                .get(&e.owner())
                .is_some_and(|house| !house.is_controlled_by_human(session.rule_policy()))
                && session.rule_policy().uses_managed_ai_base();
            queue(
                occupancy,
                entities,
                interner,
                houses,
                terrain,
                session.binary_frame(),
                id,
                if hunt {
                    MissionType::Hunt
                } else {
                    MissionType::Guard
                },
                rules,
            );
        }
    }
}

pub(crate) fn finish_retry(substrate: &mut ObjectSubstrate, id: u64, accepted: bool) {
    if !accepted
        && let Some(e) = substrate.entities.get_mut(id)
        && e.navigation.nav_com().is_some()
    {
        e.seldom.mcv_deploy_pending.clear();
    }
}

pub(crate) fn per_cell_process(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {

    if sim
        .substrate
        .entities
        .get(id)
        .is_some_and(|e| !e.death.is_dying() && e.seldom.mcv_deploy_pending.is_pending())
    {
        sim.deploy_mcv(id, rules, registry, effects);
    }
}

#[cfg(all(test, tests_sim_h_o))]
#[path = "mcv_deploy_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_h_o))]
#[path = "mcv_deploy_retask_retail_tests.rs"]
mod retail_retask_tests;

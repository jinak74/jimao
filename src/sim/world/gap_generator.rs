use super::Simulation;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::building_art::update_building_anim_power;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::sensor_lifecycle::update_ares_sensor_array;
use crate::sim::vision::FogState;
use crate::sim::vision::RevealViewers;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::building_working_sound::building_working_sound_edge;
use crate::sim::world::building_working_sound::update_building_working_sound;
use crate::sim::world::shroud_refresh::fog_viewers;
use crate::sim::{intern::InternedId, power_system, vision};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct GapGeneratorRuntime {

    viewers: BTreeMap<InternedId, GapDeposit>,

    #[serde(default)]
    supercharged: bool,
}

impl std::hash::Hash for GapGeneratorRuntime {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.viewers.hash(state);

        if self.supercharged {
            b"gap-supercharged-v1".hash(state);
        }
    }
}

impl GapGeneratorRuntime {

    pub(crate) fn viewers(&self) -> &BTreeMap<InternedId, GapDeposit> {
        &self.viewers
    }

    pub(crate) fn supercharged(&self) -> bool {
        self.supercharged
    }
}

impl crate::sim::game_entity::GameEntity {

    pub fn gap_supercharged(&self) -> bool {
        self.building.gap_generator.supercharged
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct GapDeposit {

    active: bool,

    radius: i32,
}

impl GapDeposit {

    pub(crate) fn active(&self) -> bool {
        self.active
    }

    pub(crate) fn radius(&self) -> i32 {
        self.radius
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct LastOperational {
    operational: bool,
}

impl LastOperational {

    pub(crate) const fn is_operational(self) -> bool {
        self.operational
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_for_test(&mut self, operational: bool) {
        self.operational = operational;
    }
}

fn gap_viewers(
    session: &ScenarioSession,
    fog: &FogState,
    houses: &Houses,
    reveal_viewers: &RevealViewers,
) -> Vec<InternedId> {
    fog_viewers(session, houses, reveal_viewers)
        .iter()
        .chain(fog.by_owner().keys())
        .copied()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}

impl Simulation {

    pub fn building_operational_state(&self, id: u64, rules: &RuleSet) -> Option<bool> {
        building_operational_state(
            &self.substrate.entities,
            &self.interner,
            &self.power_states,
            self.session.binary_frame(),
            id,
            rules,
        )
    }
}

pub fn building_operational_state(
    entities: &EntityStore,
    interner: &StringInterner,
    power_states: &PowerStates,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> Option<bool> {
    let entity = entities.get(id)?;
    if entity.category() != EntityCategory::Structure {
        return None;
    }
    let object = interner.object_type(entity.type_ref(), rules)?;
    let facts = power_system::OperationalFacts {

        online: entity.building_online(),
        tesla_chargers: entity.building.tesla_charge.chargers().len() as i32,
        charger_bypass: {
            let keep = rules.ares()
                && power_states
                    .get(&entity.owner())
                    .is_some_and(|state| state.keeps_online(&object.id));
            if keep { 0 } else { 2 }
        },
        emp_remaining: entity.emp_remaining(),
        health: entity.health.current(),
        powered: object.powered,
        power_drain: object.power_drain(),
        powered_special: object.powered_special,
        owner_outage: building_power_outage(entities, power_states, binary_frame, id),
        needs_engineer: object.needs_engineer,
        has_engineer: entity.building.building_has_engineer.is_set(),
        effective_mission: entity.mission.effective().raw(),
    };
    Some(power_system::is_operational_for_output(&facts, || {
        power_states
            .get(&entity.owner())
            .is_some_and(|state| !state.has_full_power())
    }))
}

pub(crate) fn building_power_outage(
    entities: &EntityStore,
    power_states: &PowerStates,
    binary_frame: u32,
    id: u64,
) -> bool {
    entities
        .get(id)
        .and_then(|entity| power_states.get(&entity.owner()))
        .is_some_and(|state| {
            state.blackout_remaining(binary_frame) > 0 || state.has_drained_power_source()
        })
}

pub(super) fn gap_operational_state(
    entities: &EntityStore,
    interner: &StringInterner,
    power_states: &PowerStates,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> Option<(bool, i32)> {
    let entity = entities.get(id)?;
    if !entity.lifecycle.object_alive() || entity.lifecycle.in_limbo() {
        return None;
    }
    let object = interner.object_type(entity.type_ref(), rules)?;
    object
        .gap_generator
        .then(|| {
            (
                building_operational_state(
                    entities,
                    interner,
                    power_states,
                    binary_frame,
                    id,
                    rules,
                ),
                object.gap_radius_in_cells,
            )
        })
        .and_then(|(state, radius)| state.map(|state| (state, radius)))
}

impl Simulation {

    pub(crate) fn visit_building_operational(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if self
            .substrate
            .entities
            .get(id)
            .is_none_or(|entity| !entity.lifecycle.object_alive() || entity.lifecycle.in_limbo())
        {
            return;
        }
        let Some(operational) = building_operational_state(
            &self.substrate.entities,
            &self.interner,
            &self.power_states,
            self.session.binary_frame(),
            id,
            rules,
        ) else {
            return;
        };
        if self
            .substrate
            .entities
            .get(id)
            .unwrap()
            .building
            .building_last_operational
            .is_operational()
            == operational
        {
            update_building_working_sound(
                &self.substrate.entities,
                &self.interner,
                &self.session,
                &self.fog,
                &self.house_alliances,
                &self.sound_events,
                &self.houses,
                self.resolved_terrain.as_ref(),
                &self.super_weapons,
                id,
                rules,
                frame_effects,
            );
            return;
        }

        building_working_sound_edge(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.fog,
            &self.house_alliances,
            &mut self.sound_events,
            &self.houses,
            self.resolved_terrain.as_ref(),
            &self.super_weapons,
            id,
            operational,
            rules,
            frame_effects,
        );
        self.dispatch_building_operational(id, rules, registry, frame_effects);

        if let Some(entity) = self.substrate.entities.get_mut(id) {
            entity.building.building_last_operational.operational = operational;
        }
    }

    pub(crate) fn dispatch_building_operational(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some(operational) = building_operational_state(
            &self.substrate.entities,
            &self.interner,
            &self.power_states,
            self.session.binary_frame(),
            id,
            rules,
        ) else {
            return;
        };

        self.powered_center_edge(id, operational, rules, frame_effects);

        if rules.ares() && operational {
            update_ares_sensor_array(
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                &self.session,
                &mut self.fog,
                &mut self.lifecycle_outputs,
                &self.houses,
                &self.power_states,
                id,
                rules,
                registry,
            );
            self.apply_call_follow_ups(rules, frame_effects);
        }

        if !operational {

            if rules.ares() {
                self.substrate.ares_prism_remove_from_network(id, true);
            }
            self.free_all_captures(id, rules, registry, frame_effects);

            if rules.ares() {
                update_ares_sensor_array(
                    &self.substrate.occupancy,
                    &mut self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.interner,
                    &self.session,
                    &mut self.fog,
                    &mut self.lifecycle_outputs,
                    &self.houses,
                    &self.power_states,
                    id,
                    rules,
                    registry,
                );
                self.apply_call_follow_ups(rules, frame_effects);
            }
        }
        if let Some((_, radius)) = gap_operational_state(
            &self.substrate.entities,
            &self.interner,
            &self.power_states,
            self.session.binary_frame(),
            id,
            rules,
        ) {

            let deciding_client = gap_supercharge_deciding_client(&self.session);
            let deposited = self.substrate.entities.get(id).is_some_and(|entity| {
                let viewers = &entity.building.gap_generator.viewers;
                match deciding_client {
                    Some(house) => viewers.get(&house).is_some_and(|deposit| deposit.active),
                    None => viewers.values().any(|deposit| deposit.active),
                }
            });
            let viewers = gap_viewers(&self.session, &self.fog, &self.houses, &self.reveal_viewers);
            for viewer in viewers {
                Self::set_building_gap_for_viewer(
                    &self.interner,
                    &mut self.fog,
                    &self.house_alliances,
                    &mut self.substrate,
                    &self.houses,
                    &self.resolved_terrain,
                    id,
                    viewer,
                    operational,
                    radius,
                );
            }
            if !operational && deposited {
                drop_gap_supercharge(
                    &mut self.substrate.entities,
                    &self.session,
                    &self.fog,
                    &self.houses,
                    &self.reveal_viewers,
                    &mut self.power_states,
                    id,
                    radius,
                );
            }
        }
        update_building_anim_power(
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.building_upgrade_art_names,
            &mut self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.fog,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.projectiles,
            &mut self.waves,
            &mut self.expiry_listeners,
            &mut self.resolved_terrain,
            &self.shared_cell_dummy,
            &mut self.overlay_grid,
            &mut self.smudge_grid,
            &mut self.dirty_cells,
            &self.power_states,
            &mut self.alpha_shapes,
            id,
            operational,
            rules,
        );
    }
}

fn gap_supercharge_deciding_client(session: &ScenarioSession) -> Option<InternedId> {
    if session.execution_topology().is_lockstep() {
        return None;
    }
    session.current_house()
}

fn drop_gap_supercharge(
    entities: &mut EntityStore,
    session: &ScenarioSession,
    fog: &FogState,
    houses: &Houses,
    reveal_viewers: &RevealViewers,
    power_states: &mut PowerStates,
    id: u64,
    radius: i32,
) {
    let Some(entity) = entities.get(id) else {
        return;
    };
    if !entity.building.gap_generator.supercharged {
        return;
    }
    let owner = entity.owner();
    let viewers = gap_viewers(session, fog, houses, reveal_viewers);
    let entity = entities.get_mut(id).unwrap();
    entity.building.gap_generator.supercharged = false;
    for viewer in viewers {
        entity
            .building
            .gap_generator
            .viewers
            .entry(viewer)
            .or_default()
            .radius = radius;
    }
    crate::sim::world::Simulation::invalidate_house_power(houses, &mut *power_states, owner, false);
}

impl Simulation {

    pub fn gap_generator_self_action(&self, id: u64, rules: &RuleSet) -> Option<bool> {
        gap_generator_self_action(
            &self.substrate.entities,
            &self.interner,
            &self.power_states,
            id,
            rules,
        )
    }
}

pub fn gap_generator_self_action(
    entities: &EntityStore,
    interner: &StringInterner,
    power_states: &PowerStates,
    id: u64,
    rules: &RuleSet,
) -> Option<bool> {
    let entity = entities.get(id)?;
    if entity.category() != EntityCategory::Structure {
        return None;
    }
    let object = interner.object_type(entity.type_ref(), rules)?;
    if !object.gap_generator {
        return None;
    }
    if entity.building.gap_generator.supercharged {
        return Some(true);
    }
    let (output, drain) = power_states
        .get(&entity.owner())
        .map_or((0, 0), power_system::PowerState::effective_totals);
    Some(output.wrapping_sub(drain) > object.extra_power.drain())
}

pub(crate) fn toggle_gap_supercharge(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &Houses,
    reveal_viewers: &RevealViewers,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    power_states: &mut PowerStates,
    id: u64,
    rules: &RuleSet,
) {
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    if !object.gap_generator || object.super_gap_radius_in_cells == 0 {
        return;
    }
    let owner = entity.owner();
    let charged = entity.building.gap_generator.supercharged;
    let normal = object.gap_radius_in_cells;
    let super_radius = object.super_gap_radius_in_cells;
    let operational = building_operational_state(
        &substrate.entities,
        interner,
        &*power_states,
        session.binary_frame(),
        id,
        rules,
    ) == Some(true);
    let charge = !charged && operational;
    let radius = if charge { super_radius } else { normal };
    for viewer in gap_viewers(session, &*fog, houses, reveal_viewers) {
        crate::sim::world::Simulation::set_building_gap_for_viewer(
            interner,
            &mut *fog,
            alliances,
            &mut *substrate,
            houses,
            resolved_terrain,
            id,
            viewer,
            false,
            radius,
        );
        let entity = substrate.entities.get_mut(id).unwrap();
        entity
            .building
            .gap_generator
            .viewers
            .entry(viewer)
            .or_default()
            .radius = radius;
        if operational {
            crate::sim::world::Simulation::set_building_gap_for_viewer(
                interner,
                &mut *fog,
                alliances,
                &mut *substrate,
                houses,
                resolved_terrain,
                id,
                viewer,
                true,
                radius,
            );
        }
    }
    if charged || charge {
        substrate
            .entities
            .get_mut(id)
            .unwrap()
            .building
            .gap_generator
            .supercharged = charge;
        crate::sim::world::Simulation::invalidate_house_power(
            houses,
            &mut *power_states,
            owner,
            false,
        );
    }
}

impl Simulation {

    fn set_building_gap_for_viewer(
        interner: &StringInterner,
        fog: &mut FogState,
        house_alliances: &HouseAlliances,
        substrate: &mut ObjectSubstrate,
        houses: &Houses,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        viewer: InternedId,
        active: bool,
        radius: i32,
    ) {
        let Some(entity) = substrate.entities.get_mut(id) else {
            return;
        };

        let viewer_defeated = houses.get(&viewer).is_some_and(|house| house.is_defeated());
        let before = entity.building.gap_generator.viewers.get(&viewer);
        fog.note_gap_deposit(
            id,
            viewer,
            before.map(|deposit| (deposit.active, deposit.radius)),
        );
        let deposit = entity
            .building
            .gap_generator
            .viewers
            .entry(viewer)
            .or_default();
        if deposit.active == active {
            return;
        }
        if deposit.radius == 0 {
            deposit.radius = radius;
        }
        deposit.active = active;
        let radius = deposit.radius;
        let source = building_gap_source(entity, radius, resolved_terrain.as_ref());
        fog.ensure_viewer(viewer);
        let spy_sat_active = houses
            .iter()
            .filter_map(|(&owner, house)| house.spy_sat_active().then_some(owner))
            .collect();
        vision::publish_gap_generator_event(
            fog,
            house_alliances,
            viewer,
            source,
            active,
            viewer_defeated,
            interner,
            &spy_sat_active,
        );
    }

    pub(crate) fn remove_building_gap(
        interner: &StringInterner,
        fog: &mut FogState,
        house_alliances: &HouseAlliances,
        substrate: &mut ObjectSubstrate,
        houses: &Houses,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
    ) {
        let Some(entity) = substrate.entities.get(id) else {
            return;
        };
        let viewers: Vec<_> = entity
            .building
            .gap_generator
            .viewers
            .iter()
            .filter_map(|(&viewer, deposit)| deposit.active.then_some((viewer, deposit.radius)))
            .collect();
        for (viewer, radius) in viewers {
            Self::set_building_gap_for_viewer(
                interner,
                fog,
                house_alliances,
                substrate,
                houses,
                resolved_terrain,
                id,
                viewer,
                false,
                radius,
            );
        }
    }
}

pub(super) fn reapply_building_gap_after_owner_change(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &Houses,
    reveal_viewers: &RevealViewers,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    power_states: &PowerStates,
    id: u64,
    rules: &RuleSet,
) {
    let Some((operational, radius)) = gap_operational_state(
        &substrate.entities,
        interner,
        power_states,
        session.binary_frame(),
        id,
        rules,
    ) else {
        return;
    };
    let viewers = gap_viewers(session, &*fog, houses, reveal_viewers);
    for viewer in viewers {
        crate::sim::world::Simulation::set_building_gap_for_viewer(
            interner,
            &mut *fog,
            alliances,
            &mut *substrate,
            houses,
            resolved_terrain,
            id,
            viewer,
            operational,
            radius,
        );
    }
}

pub(super) fn refresh_map_callback_gap(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &Houses,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    power_states: &PowerStates,
    binary_frame: u32,
    id: u64,
    viewer: InternedId,
    admit: bool,
    rules: &RuleSet,
) {
    let Some(radius) = map_callback_gap_radius(&substrate.entities, interner, id, rules) else {
        return;
    };
    if admit
        && building_operational_state(
            &substrate.entities,
            interner,
            power_states,
            binary_frame,
            id,
            rules,
        ) != Some(true)
    {
        return;
    }
    crate::sim::world::Simulation::set_building_gap_for_viewer(
        interner,
        &mut *fog,
        alliances,
        &mut *substrate,
        houses,
        resolved_terrain,
        id,
        viewer,
        admit,
        radius,
    );
}

pub(super) fn refresh_map_callback_gaps(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &Houses,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    power_states: &PowerStates,
    binary_frame: u32,
    id: u64,
    viewers: &[InternedId],
    admit: bool,
    rules: &RuleSet,
) {
    if viewers.is_empty()
        || map_callback_gap_radius(&substrate.entities, interner, id, rules).is_none()
    {
        return;
    }
    for &viewer in viewers {
        refresh_map_callback_gap(
            substrate,
            interner,
            fog,
            alliances,
            houses,
            resolved_terrain,
            power_states,
            binary_frame,
            id,
            viewer,
            admit,
            rules,
        );
    }
}

fn map_callback_gap_radius(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> Option<i32> {
    let entity = entities.get(id)?;
    let object = interner.object_type(entity.type_ref(), rules)?;
    object.gap_generator.then(|| object.gap_radius_in_cells)
}

pub(super) fn building_gap_source(
    entity: &crate::sim::game_entity::GameEntity,
    radius: i32,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> vision::GapGeneratorSource {
    let location = crate::sim::movement::ground_pose::object_location(entity, terrain);
    let (rx, ry) = vision::conceal_area_centre([location.x, location.y, location.z]);
    vision::GapGeneratorSource {
        stable_id: entity.stable_id(),
        owner: entity.owner(),
        rx: rx as u16,
        ry: ry as u16,
        radius,
    }
}

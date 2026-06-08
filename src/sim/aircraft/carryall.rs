use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::NavTargetRef;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::techno_nearby_location;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::ground_pose::foot_set_location_marked;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::passenger::{DepartureFailure, DepartureRoute, depart_cargo_head};
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::production::production_spawn::is_weapons_factory;
use crate::sim::radio::{RadioMessage, RadioResponse};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::world::CallFollowUps;
use crate::sim::world::DamageNote;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::StructureNavigationCells;
use crate::sim::world::control_projection;
use crate::sim::world::entity_object_type;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::refresh_object_sight;
use crate::sim::world::refresh_object_sight_border;
use crate::sim::world::unlimbo_class_entry;
use crate::sim::world::{FrameEffects, PlacementEvidence, Simulation, UninitContext};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct OnCarryall(bool);

impl OnCarryall {

    pub const fn get(self) -> bool {
        self.0
    }

    pub(crate) fn set(&mut self, carried: bool) {
        self.0 = carried;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CarryallTote {

    Tote,

    Nothing,

    Kept,
}

pub(crate) trait CarryallMoveHost {

    fn nav_com(&mut self) -> Option<NavTargetRef>;

    fn nav_is_unit(&mut self, id: u64) -> bool;

    fn enter_idle_mode(&mut self);

    fn tote_target(&mut self) -> Option<u64>;

    fn contact(&mut self) -> Option<u64>;

    fn transmit_to_contact(&mut self, message: RadioMessage) -> RadioResponse;

    fn transmit(&mut self, message: RadioMessage, to: u64) -> RadioResponse;

    fn clear_destination(&mut self);

    fn assign_attack_cell(&mut self);

    fn move_to_nav_center(&mut self);

    fn land_zone_clear(&mut self) -> bool;

    fn descending(&mut self) -> bool;

    fn nav_in_own_cell(&mut self) -> bool;

    fn set_transition_ready(&mut self, ready: bool);

    fn is_moving(&mut self) -> bool;

    fn loaded(&mut self) -> bool;

    fn pending_entry(&mut self) -> bool;

    fn mark(&mut self, down: bool);

    fn unload(&mut self);

    fn unit_below(&mut self) -> Option<u64>;

    fn pick_up(&mut self, unit: u64);

    fn epilogue(&mut self) -> i32;
}

pub(crate) fn move_visit(state: u8, host: &mut impl CarryallMoveHost) -> (u8, i32) {
    match state {
        0 => {
            if host.nav_com().is_none() {
                host.enter_idle_mode();
                return (0, host.epilogue());
            }
            if let Some(unit) = host.tote_target() {
                if host.contact() != Some(unit) {
                    host.transmit_to_contact(RadioMessage::Break);
                }
                if host.transmit(RadioMessage::Hello, unit) != RadioResponse::Roger {
                    host.clear_destination();
                    host.enter_idle_mode();
                    return (0, host.epilogue());
                }
                if host.transmit_to_contact(RadioMessage::WantRide) != RadioResponse::Roger {
                    host.transmit_to_contact(RadioMessage::Break);
                    host.enter_idle_mode();
                    return (0, host.epilogue());
                }
                host.transmit_to_contact(RadioMessage::HoldStill);
            }
            host.assign_attack_cell();
            (1, host.epilogue())
        }
        1 => {
            if host.nav_com().is_none() {
                host.enter_idle_mode();
                return (1, 1);
            }
            host.move_to_nav_center();
            (2, 1)
        }
        2 => {
            let nav = host.nav_com();
            match nav {
                Some(NavTargetRef::Object { id }) if host.contact() != Some(id) => return (0, 1),
                Some(NavTargetRef::Cell { .. }) if !host.land_zone_clear() => return (0, 1),
                _ => {}
            }
            if host.descending() {
                if let Some(NavTargetRef::Object { id }) = nav
                    && host.nav_is_unit(id)
                    && !host.nav_in_own_cell()
                {
                    return (0, 1);
                }
                host.set_transition_ready(false);
            }
            if !host.is_moving() {
                return (3, 1);
            }
            (2, 1)
        }
        3 => {
            if host.loaded() {
                if host.pending_entry() {
                    host.set_transition_ready(true);
                    return (3, 1);
                }
                host.mark(false);
                host.unload();
                host.mark(true);
                return (0, 1);
            }
            host.mark(false);
            let next = match host.unit_below() {
                Some(unit)
                    if host.contact() == Some(unit)
                        && host.transmit_to_contact(RadioMessage::NeedToMove)
                            == RadioResponse::Roger =>
                {
                    host.pick_up(unit);
                    3
                }
                _ => 0,
            };
            host.transmit_to_contact(RadioMessage::Break);
            host.mark(true);
            host.set_transition_ready(true);
            host.enter_idle_mode();
            (next, 1)
        }
        state => (state, host.epilogue()),
    }
}

pub(crate) fn is_carryall(
    entities: &EntityStore,
    interner: &StringInterner,
    aircraft: u64,
    rules: &RuleSet,
) -> bool {
    entities.get(aircraft).is_some_and(|entity| {
        entity.category() == crate::map::entities::EntityCategory::Aircraft
            && entity_object_type(interner, entity, rules).is_some_and(|object| object.carryall)
    })
}

pub fn carryall_tote_action(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    aircraft: u64,
    target: u64,
    rules: &RuleSet,
) -> Option<CarryallTote> {
    let carrier = entities.get(aircraft)?;
    let unit = entities.get(target)?;
    if !is_carryall(entities, interner, aircraft, rules)
        || !control_projection(session, houses).can_order(carrier.owner())
        || !mutually_allied(interner, alliances, carrier.owner(), unit.owner())
        || carrier.passenger_role().passenger_count() != 0
        || unit.category() != crate::map::entities::EntityCategory::Unit
    {
        return None;
    }
    if rules.ares_form() && !ares_carryall_can_lift(entities, interner, aircraft, target, rules) {
        return Some(CarryallTote::Kept);
    }
    let factory = occupancy
        .first_building_on_layer(
            unit.position.rx(),
            unit.position.ry(),
            crate::sim::movement::locomotor::MovementLayer::Ground,
        )
        .is_some_and(|building| is_weapons_factory(entities, interner, building, rules));
    Some(if factory {
        CarryallTote::Nothing
    } else {
        CarryallTote::Tote
    })
}

pub(crate) fn ares_carryall_can_lift(
    entities: &EntityStore,
    interner: &StringInterner,
    aircraft: u64,
    target: u64,
    rules: &RuleSet,
) -> bool {
    let (Some(carrier), Some(unit)) = (entities.get(aircraft), entities.get(target)) else {
        return false;
    };
    let (Some(carrier_type), Some(unit_type)) = (
        entity_object_type(interner, carrier, rules),
        entity_object_type(interner, unit, rules),
    ) else {
        return false;
    };
    if unit.parasite.eater().is_some() {
        return false;
    }
    let liftable = unit_type
        .techno_combat()
        .carryall_allowed()
        .unwrap_or(!unit_type.organic && !unit_type.non_vehicle);
    if !liftable {
        return false;
    }
    match carrier_type.techno_combat().carryall_size_limit() {
        Some(limit) if limit >= 0 => f64::from(limit) >= unit_type.size,
        _ => true,
    }
}

fn mutually_allied(
    interner: &StringInterner,
    alliances: &HouseAlliances,
    a: crate::sim::intern::InternedId,
    b: crate::sim::intern::InternedId,
) -> bool {
    let allied = |x, y| {
        crate::sim::combat::combat_weapon::is_ally_by_object(Some(alliances), interner, x, y)
    };
    allied(a, b) && allied(b, a)
}

impl Simulation {

    pub fn carryall_drawn_cargo(&self, aircraft: u64, rules: &RuleSet) -> Option<u64> {
        carryall_drawn_cargo(&self.substrate.entities, &self.interner, aircraft, rules)
    }
}

pub fn carryall_drawn_cargo(
    entities: &EntityStore,
    interner: &StringInterner,
    aircraft: u64,
    rules: &RuleSet,
) -> Option<u64> {
    if !is_carryall(entities, interner, aircraft, rules) {
        return None;
    }
    let hold = entities.get(aircraft)?.passenger_role().cargo()?;
    hold.passengers().first().copied()
}

pub(crate) fn carryall_tote_target(
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    aircraft: u64,
    rules: &RuleSet,
) -> Option<u64> {
    let carrier = entities.get(aircraft)?;
    let Some(NavTargetRef::Object { id }) = carrier.navigation.nav_com() else {
        return None;
    };
    let target = crate::sim::radio::as_techno(entities, id)?;
    let unit = entities.get(target)?;
    if carrier.passenger_role().passenger_count() != 0
        || !mutually_allied(interner, alliances, carrier.owner(), unit.owner())
        || unit.category() != crate::map::entities::EntityCategory::Unit
    {
        return None;
    }

    if rules.ares_form() && !ares_carryall_can_lift(entities, interner, aircraft, target, rules) {
        return None;
    }
    Some(target)
}

impl Simulation {

    pub(crate) fn carryall_pick_up(
        &mut self,
        aircraft: u64,
        unit: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let mut context = UninitContext::new(rules).with_effects(effects);
        let _ = self.techno_limbo_with_context(unit, context.reborrow());
        let Some(type_ref) = self.substrate.entities.get_mut(unit).map(|cargo| {
            cargo.on_bridge.store(false);
            cargo.seldom.on_carryall.set(true);
            cargo.type_ref()
        }) else {
            return;
        };
        let size = self
            .object_type(type_ref, rules)
            .map_or(1.0, |object| object.size);
        let _ = self.add_cargo_members(aircraft, &[(unit, size)], context);
    }
}

pub(crate) fn carryall_carry_cargo(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    aircraft: u64,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) {

    if !is_carryall(&substrate.entities, interner, aircraft, rules) {
        return;
    }
    let Some(carrier) = substrate
        .entities
        .get(aircraft)
        .filter(|carrier| carrier.lifecycle.object_alive())
    else {
        return;
    };
    let Some(&cargo) = carrier
        .passenger_role()
        .cargo()
        .and_then(|hold| hold.passengers().first())
    else {
        return;
    };
    let facing = carrier.barrel_facing;
    let location =
        crate::sim::movement::ground_pose::object_location(carrier, resolved_terrain.as_ref());
    if let Some(facing) = facing
        && let Some(cargo) = substrate.entities.get_mut(cargo)
    {
        cargo.body_facing = facing;
        if cargo.barrel_facing.is_some() {
            cargo.barrel_facing = Some(facing);
        }
    }
    foot_set_location_marked(
        playfield_bounds,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        lifecycle_test_events,
        houses,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        overlay_grid,
        power_states,
        triggers,
        cargo,
        location,
        rules,
        registry,
    );
}

impl Simulation {

    pub(crate) fn carryall_unload(
        &mut self,
        aircraft: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let terrain = self.resolved_terrain.as_ref();
        let Some(carrier) = self.substrate.entities.get(aircraft) else {
            return;
        };
        let location = crate::sim::movement::ground_pose::object_location(carrier, terrain);
        let mut coord = location;
        coord.z = crate::sim::movement::ground_pose::ground_surface_z_at(
            [location.x, location.y],
            false,
            terrain,
            None,
        )
        .unwrap_or(0);
        let bridge = terrain.is_some_and(|terrain| {
            let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
            let cell = cells.lookup_world(location.x, location.y);
            let bridge = cells.flags(cell) & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL != 0;
            if bridge {
                coord.z = crate::sim::movement::ground_pose::deck_surface_z(&cells, cell, coord.z);
            }
            bridge
        });
        let requested = carrier.position.at_location_with_level(coord);
        let frame = self.session.binary_frame();
        let ares = rules.ares_form();

        let facing = if ares {
            carrier
                .barrel_facing
                .map_or(0, |turret| (((turret.current(frame) >> 7) + 1) >> 1) as u8)
        } else {
            0
        };
        let mut dropped = None;
        let _ = depart_cargo_head(
            self,
            rules,
            aircraft,
            DepartureRoute::Carryall,
            |sim, cargo, effects| {
                let object = sim
                    .substrate
                    .entities
                    .get(cargo)
                    .and_then(|entity| entity_object_type(&sim.interner, entity, rules).cloned())
                    .ok_or(DepartureFailure::MissingPassenger)?;
                if let Some(entity) = sim.substrate.entities.get_mut(cargo) {
                    entity.on_bridge.store(bridge);
                    entity.locomotor = Some(
                        crate::sim::movement::locomotor::LocomotorState::from_object_type(
                            &object, frame,
                        ),
                    );
                }
                let Some((position, placement)) = unlimbo_class_entry(
                    sim.playfield_bounds(),
                    sim.object_placement_scope_depth(),
                    &sim.substrate.occupancy,
                    &sim.substrate.raw_cell_occupation,
                    &mut sim.substrate.entities,
                    &sim.interner,
                    &sim.terrain_objects,
                    &sim.session,
                    &sim.debug_tools,
                    &mut sim.scenario_rng,
                    &sim.fog,
                    &sim.house_alliances,
                    &sim.team_script_vm,
                    &sim.houses,
                    sim.path_grid.as_deref(),
                    sim.resolved_terrain.as_ref(),
                    sim.overlay_grid.as_ref(),
                    &sim.ares_firestorm,
                    cargo,
                    requested,
                    PlacementEvidence::EvaluateMark,
                    rules,
                ) else {
                    return Err(DepartureFailure::Placement);
                };
                crate::sim::passenger::reveal_unloaded_passenger(
                    sim,
                    rules,
                    aircraft,
                    cargo,
                    position,
                    placement,
                    Some(facing),
                    effects,
                )?;

                if ares {
                    if let Some(entity) = sim.substrate.entities.get_mut(cargo) {
                        entity.body_facing.set_rot(object.turret_rot);
                    }
                    if let Some(turret) = sim
                        .substrate
                        .entities
                        .get_mut(cargo)
                        .and_then(|entity| entity.barrel_facing.as_mut())
                    {
                        turret.set_rot(object.secondary_turn_rate());
                    }
                }
                dropped = Some(cargo);
                Ok(())
            },
            effects,
        );
        let Some(cargo) = dropped else {

            if ares {
                ares_destroy_refused_carryall(
                    &self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &mut self.interner,
                    aircraft,
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);
            }
            return;
        };
        if let Some(entity) = self.substrate.entities.get_mut(cargo) {
            entity.seldom.on_carryall.set(false);
        }
        refresh_object_sight(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.discovery_follow_ups,
            &self.interner,
            &self.session,
            &mut self.fog,
            &self.house_alliances,
            &mut self.houses,
            &self.reveal_viewers,
            &self.path_grid,
            self.resolved_terrain.as_ref(),
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            cargo,
            rules,
            0,
            effects,
        );

        if ares {
            if let Err(cause) = self.per_cell_process(
                cargo,
                crate::sim::movement::PerCellReason::Arrival,
                rules,
                registry,
                effects,
            ) {
                log::warn!("Carryall cargo {cargo} arrival: {cause:?}");
            }
            if let Some(entity) = self.substrate.entities.get_mut(cargo)
                && entity.deactivated.is_offline()
                && let Some(locomotor) = entity.locomotor.as_mut()
                && locomotor.is_powered()
            {
                locomotor.power_off();
            }
        }
        refresh_object_sight_border(
            &self.substrate.entities,
            &self.session,
            &mut self.fog,
            &self.houses,
            &self.reveal_viewers,
            &self.resolved_terrain,
            cargo,
            UninitContext::new(rules).with_effects(effects),
        );
        let nearby = techno_nearby_location(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            self.zone_grid.as_ref(),
            self.path_grid.as_deref(),
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            self.session.binary_frame(),
            aircraft,
            None,
            rules,
        );
        if self
            .substrate
            .entities
            .get(aircraft)
            .and_then(|entity| entity.seldom.radio_contacts.slot(0))
            == Some(cargo)
        {
            crate::sim::radio::transmit_object_message_to_contact(
                &mut self.substrate,
                &self.interner,
                &self.house_alliances,
                &self.houses,
                &self.ares_tunnels,
                &self.terrain_objects,
                self.resolved_terrain.as_ref(),
                self.session.binary_frame(),
                &mut self.lifecycle_test_events,
                aircraft,
                RadioMessage::Untether,
                rules,
            );
            crate::sim::radio::transmit_object_message_to_contact(
                &mut self.substrate,
                &self.interner,
                &self.house_alliances,
                &self.houses,
                &self.ares_tunnels,
                &self.terrain_objects,
                self.resolved_terrain.as_ref(),
                self.session.binary_frame(),
                &mut self.lifecycle_test_events,
                aircraft,
                RadioMessage::Break,
                rules,
            );
        }

        if ares {
            if let Some(entity) = self.substrate.entities.get_mut(cargo) {
                entity.passenger_role_mut().clear_transporter();
            }
            let _ = self.mission_queue_exact(
                cargo,
                crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Guard),
                1,
                self.session.binary_frame(),
                &crate::sim::mission::authority::LiveReadyInputProvider { rules },
            );
            if let Some(team) = self.team_script_vm.team_of(cargo) {
                self.team_add_member(team, cargo, false, rules, effects);
            }
        }
        let destination = nearby
            .filter(|&cell| cell != (0, 0))
            .map(|(rx, ry)| NavTargetRef::cell(rx as u16, ry as u16));
        self.assign_aircraft_destination(aircraft, destination, rules, effects);
    }
}

fn ares_destroy_refused_carryall(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    aircraft: u64,
    rules: &RuleSet,
) {
    let Some(health) = entities.get(aircraft).map(|entity| entity.health.current()) else {
        return;
    };
    let warhead = interner.intern(&rules.bridge_warheads.c4_name);
    call_follow_ups.damage(DamageNote::Object(
        crate::sim::combat::EntityDamageEvent::direct_receiver(
            aircraft,
            health,
            0,
            crate::sim::combat::RAD_NO_ATTACKER,
            None,
            warhead,
            crate::sim::combat::ReceiverCallFlags {
                ignore_defenses: true,
                arg6: true,
            },
        ),
    ));
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "carryall_tests.rs"]
mod tests;

use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::house_tracking::HouseTracking;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::{ObjectSubstrate, Simulation};
use crate::util::lepton::{BRIDGE_DECK_HEIGHT_LEPTONS, LEPTONS_PER_LEVEL};

#[cfg(any(test, feature = "test-support"))]
use super::LifecycleOutput;
#[cfg(any(test, feature = "test-support"))]
use super::LifecycleTestEvent;
use super::{
    PlacementEvidence, RevealFailure, RevealOutcome, RevealPosition, RevealRequest, UninitContext,
};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::cell_neighbors::foot_neighbors_after_unlimbo;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_threat::spatial_threat_after_unlimbo;
#[cfg(feature = "phobos")]
use crate::sim::house_tracking::phobos_tracking_before_unlimbo;
use crate::sim::light_sources::light_building;
use crate::sim::particles::spawn::construct_natural_particle_system;
use crate::sim::sensor_lifecycle::add_unit_sensors_at_current;
use crate::sim::world::alpha_shape::unlimbo_alpha_shape;
use crate::sim::world::fog_objects::freeze_building_in_fog;
use crate::sim::world::house_base::recalculate_house_base_geometry;
use crate::sim::world::lifecycle::logic_objects::register_logic_object;
use crate::sim::world::lifecycle::placement::fill_base_plan_from_successful_building_unlimbo;
use crate::sim::world::lifecycle::placement::mark_building_base_reservation_with_arg;
use crate::sim::world::lifecycle::placement::reveal_position_is_in_playfield;
use crate::sim::world::playfield_membership::entity_playfield_membership_mode_one;
use crate::sim::world::playfield_membership::establish_entity_playfield_membership_on_unlimbo;
use crate::sim::world::shroud_refresh::fog_viewers;
use crate::sim::world::shroud_refresh::reveal_object_sight_on_unlimbo;
use crate::sim::world::sim_house_ownership::append_live_build_const;
use crate::sim::world::sim_house_ownership::house_added_to_game;
use crate::sim::world::spotlight::construct_spotlight;
use crate::sim::world::world_spawn::entity_object_type;

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn trace_lifecycle_for_test(&mut self, event: LifecycleTestEvent) {
        trace_lifecycle_for_test(&mut self.lifecycle_test_events, event)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn trace_lifecycle_for_test(
    lifecycle_test_events: &mut crate::sim::world::gated::LifecycleTestEvents,
    event: LifecycleTestEvent,
) {
    lifecycle_test_events.push(event);
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn lifecycle_test_events_for_test(&self) -> &[LifecycleTestEvent] {
        &self.lifecycle_test_events
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn clear_lifecycle_test_events_for_test(&mut self) {
        clear_lifecycle_test_events_for_test(&mut self.lifecycle_test_events)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn clear_lifecycle_test_events_for_test(
    lifecycle_test_events: &mut crate::sim::world::gated::LifecycleTestEvents,
) {
    lifecycle_test_events.clear();
}

impl Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub fn take_lifecycle_outputs_for_test(&mut self) -> Vec<LifecycleOutput> {
        self.lifecycle_outputs.take_for_test()
    }
}

fn unlimbo_z(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    stable_id: u64,
    position: RevealPosition,
    mut context: UninitContext<'_>,
) -> Option<i32> {
    use crate::sim::movement::ground_pose::ground_surface_z_at;

    let xy = crate::sim::movement::ground_pose::position_world_xy(&position);
    let entity = entities.get(stable_id)?;
    if entity.is_falling_down() {

        return position
            .exact_z_leptons()
            .or(entity.position.exact_z_leptons());
    }
    if entity.active_tube().is_some() {
        return None;
    }
    let aircraft_type = (entity.category() == EntityCategory::Aircraft)
        .then(|| {
            interner.object_type_in_category(
                entity.type_ref(),
                entity.category().into(),
                context.rules(),
            )
        })
        .flatten();
    if aircraft_type.is_some_and(|object| object.missile_spawn) {
        return position
            .exact_z_leptons()
            .or(entity.position.exact_z_leptons());
    }
    let terrain = context.terrain().or(resolved_terrain)?;
    let ground_z = ground_surface_z_at(xy, false, Some(terrain), None)?;
    match entity.category() {
        EntityCategory::Structure => return Some(ground_z),
        EntityCategory::Aircraft => {
            let object = aircraft_type?;
            return Some(
                if !entity.is_mission_only()
                    && reveal_position_is_in_playfield(
                        playfield_bounds,
                        resolved_terrain,
                        position,
                        context.reborrow(),
                    )
                {
                    ground_z
                } else {
                    ground_z.wrapping_add(object.flight_level(context.rules().general.flight_level))
                },
            );
        }
        EntityCategory::Unit | EntityCategory::Infantry => {}
    }
    let level = terrain
        .native_fixed_cell_index((xy[0] / 256) as i16, (xy[1] / 256) as i16)
        .map_or_else(
            || terrain.shared_cell_dummy().snapshot().level,
            |index| terrain.cells()[index].level as i8,
        );
    let input_z = if let Some(input_z) = position.exact_z_leptons() {
        input_z
    } else if entity.on_bridge()
        && let Some(deck) =
            terrain.corrected_high_bridge_deck_level(((xy[0] / 256) as u16, (xy[1] / 256) as u16))
    {
        i32::from(deck).wrapping_mul(LEPTONS_PER_LEVEL as i32)
    } else if entity.on_bridge() && i32::from(position.z() as i8) == i32::from(level) + 4 {

        ground_z.wrapping_add(BRIDGE_DECK_HEIGHT_LEPTONS)
    } else {
        i32::from(position.z() as i8).wrapping_mul(LEPTONS_PER_LEVEL as i32)
    };
    Some(input_z.max(ground_z))
}

fn current_reveal_position(entities: &EntityStore, stable_id: u64) -> Option<RevealPosition> {
    entities.get(stable_id).map(|entity| entity.position)
}

impl Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub fn reveal(&mut self, stable_id: u64) -> RevealOutcome {
        if self.substrate.anims.contains_key(stable_id) {
            let registered = crate::sim::world::lifecycle::logic_objects::reveal_anim(
                &mut self.substrate,
                &self.interner,
                &mut self.terrain_objects,
                &mut self.lifecycle_test_events,
                &mut self.projectiles,
                &mut self.waves,
                self.resolved_terrain.as_ref(),
                self.smudge_grid.as_ref(),
                &mut self.alpha_shapes,
                stable_id,
                crate::rules::ruleset::RuleSet::empty_for_test(),
                true,
            );
            return RevealOutcome::Revealed {
                logic_registered: registered,
            };
        }
        if self.substrate.particle_systems.contains_key(stable_id) {
            let registered = crate::sim::world::lifecycle::logic_objects::reveal_particle_system(
                &mut self.substrate,
                &mut self.terrain_objects,
                &mut self.lifecycle_test_events,
                &mut self.projectiles,
                &mut self.waves,
                self.smudge_grid.as_ref(),
                stable_id,
            );
            return RevealOutcome::Revealed {
                logic_registered: registered,
            };
        }
        let Some(position) = current_reveal_position(&self.substrate.entities, stable_id) else {
            return RevealOutcome::Failed(RevealFailure::MissingObject);
        };
        let outcome = self.try_reveal_entity(
            stable_id,
            RevealRequest {
                position,
                placement: PlacementEvidence::MarkSucceeded,
                logic_eligible: true,
            },
        );

        if crate::sim::world::follow_ups::has_world_follow_ups(
            &self.substrate.anims,
            &self.substrate.discovery_follow_ups,
        ) {
            self.apply_world_follow_ups(
                crate::rules::ruleset::RuleSet::empty_for_test(),
                &mut crate::sim::world::FrameEffects::default(),
            );
        }
        outcome
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn reveal_entity_with_rules(
        &mut self,
        stable_id: u64,
        rules: &RuleSet,
    ) -> RevealOutcome {
        let outcome = self.reveal_entity_with_context(stable_id, UninitContext::new(rules));
        if crate::sim::world::follow_ups::has_world_follow_ups(
            &self.substrate.anims,
            &self.substrate.discovery_follow_ups,
        ) {
            self.apply_world_follow_ups(rules, &mut crate::sim::world::FrameEffects::default());
        }
        outcome
    }

    pub(crate) fn reveal_entity_with_context(
        &mut self,
        stable_id: u64,
        context: UninitContext<'_>,
    ) -> RevealOutcome {
        let Some(position) = current_reveal_position(&self.substrate.entities, stable_id) else {
            return RevealOutcome::Failed(RevealFailure::MissingObject);
        };
        self.try_reveal_entity_with_context(
            stable_id,
            RevealRequest {
                position,
                placement: PlacementEvidence::MarkSucceeded,
                logic_eligible: true,
            },
            context,
        )
    }

    pub(crate) fn unlimbo_barrel_elevation(
        interner: &StringInterner,
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        stable_id: u64,
        rules: &RuleSet,
    ) {
        let Some(fire_angle) = substrate
            .entities
            .get(stable_id)
            .and_then(|entity| {
                interner.object_type_in_category(entity.type_ref(), entity.category().into(), rules)
            })
            .map(|object| object.fire_angle)
        else {
            return;
        };
        let frame = session.binary_frame();
        if let Some(entity) = substrate.entities.get_mut(stable_id) {
            entity.unlimbo_barrel_elevation(fire_angle, frame);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn try_reveal_entity(
        &mut self,
        stable_id: u64,
        request: RevealRequest,
    ) -> RevealOutcome {
        self.try_reveal_entity_with_context(stable_id, request, UninitContext::default())
    }

    pub(crate) fn try_reveal_entity_with_context(
        &mut self,
        stable_id: u64,
        request: RevealRequest,
        mut context: UninitContext<'_>,
    ) -> RevealOutcome {
        let Some(entity) = self.substrate.entities.get(stable_id) else {
            return RevealOutcome::Failed(RevealFailure::MissingObject);
        };
        if !entity.lifecycle.in_limbo {
            return RevealOutcome::AlreadyRevealed;
        }
        if entity.lifecycle.cell_marked || request.placement == PlacementEvidence::RejectedEarly {
            return RevealOutcome::Failed(RevealFailure::RejectedEarly);
        }

        if let Some(entity) = self.substrate.entities.get_mut(stable_id) {
            entity.lifecycle.in_limbo = false;
        }
        #[cfg(any(test, feature = "test-support"))]
        trace_lifecycle_for_test(
            &mut self.lifecycle_test_events,
            LifecycleTestEvent::RevealLimboCleared,
        );

        let position = request.position;
        let exact_z = unlimbo_z(
            self.playfield_bounds(),
            &self.substrate.entities,
            &self.interner,
            self.resolved_terrain.as_ref(),
            stable_id,
            position,
            context.reborrow(),
        );

        if let Some(entity) = self.substrate.entities.get_mut(stable_id) {
            entity
                .position
                .copy_from(crate::sim::components::Position::new(
                    position.rx(),
                    position.ry(),
                    position.z(),
                    exact_z,
                    position.sub_x(),
                    position.sub_y(),
                ));
        }
        #[cfg(any(test, feature = "test-support"))]
        trace_lifecycle_for_test(
            &mut self.lifecycle_test_events,
            LifecycleTestEvent::RevealCoordinatesCommitted,
        );

        #[cfg(any(test, feature = "test-support"))]
        trace_lifecycle_for_test(&mut self.lifecycle_test_events, LifecycleTestEvent::MarkPut);
        if request.placement == PlacementEvidence::MarkFailed {
            if let Some(entity) = self.substrate.entities.get_mut(stable_id) {
                entity.lifecycle.in_limbo = true;
            }
            return RevealOutcome::Failed(RevealFailure::MarkFailed);
        }

        if !self.mark_entity_put(stable_id, context.reborrow()) {
            if let Some(entity) = self.substrate.entities.get_mut(stable_id) {
                entity.lifecycle.in_limbo = true;
            }
            return RevealOutcome::Failed(RevealFailure::MarkFailed);
        }

        establish_entity_playfield_membership_on_unlimbo(
            self.playfield_bounds(),
            &mut self.substrate.entities,
            self.resolved_terrain.as_ref(),
            stable_id,
            context.reborrow(),
        );

        let techno_alive_on_entry = self
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(|entity| entity.lifecycle.object_alive);

        if techno_alive_on_entry {
            reveal_object_sight_on_unlimbo(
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
                &self.resolved_terrain,
                &mut self.dirty_cells,
                &mut self.power_states,
                &self.trigger_runtime,
                stable_id,
                context.reborrow(),
            );
        }

        if techno_alive_on_entry {
            #[cfg(feature = "phobos")]
            phobos_tracking_before_unlimbo(
                &mut self.substrate.entities,
                &self.substrate.phobos_limbo_control,
                &mut self.houses,
                stable_id,
            );
            house_added_to_game(
                &mut self.substrate.entities,
                &self.interner,
                &mut self.houses,
                &mut self.power_states,
                stable_id,
                context.rules(),
            );
        }

        if techno_alive_on_entry
            && let Some(facing) = context.requested_facing
            && let Some(entity) = self.substrate.entities.get_mut(stable_id)
        {
            entity
                .body_facing
                .snap(u16::from(facing) << 8, self.session.binary_frame());
            #[cfg(any(test, feature = "test-support"))]
            trace_lifecycle_for_test(
                &mut self.lifecycle_test_events,
                LifecycleTestEvent::UnlimboBodyFacingSnapped,
            );
        }

        if techno_alive_on_entry {
            Self::unlimbo_barrel_elevation(
                &self.interner,
                &self.session,
                &mut self.substrate,
                stable_id,
                context.rules(),
            );
        }

        if techno_alive_on_entry {
            #[cfg(any(test, feature = "test-support"))]
            if context.requested_facing.is_some() {
                trace_lifecycle_for_test(
                    &mut self.lifecycle_test_events,
                    LifecycleTestEvent::UnlimboIdleMode,
                );
            }
            super::techno_unlimbo_idle_mode(
                self,
                stable_id,
                context.rules(),
                context.registry(),
                context.effects(),
            );
        }

        if techno_alive_on_entry
            && entity_playfield_membership_mode_one(
                self.playfield_bounds(),
                &self.substrate.entities,
                stable_id,
                context.terrain().or(self.resolved_terrain.as_ref()),
            ) == Some(false)
            && let Some(entity) = self.substrate.entities.get_mut(stable_id)
        {
            entity.seldom.discovery.clear_current_discovery();
        }

        if techno_alive_on_entry {
            spatial_threat_after_unlimbo(
                &mut self.substrate.entities,
                &self.interner,
                &self.house_alliances,
                &mut self.houses,
                self.resolved_terrain.as_ref(),
                stable_id,
                context.rules(),
                context.terrain(),
            );
        }

        if context.rules.ares() {
            construct_spotlight(
                &mut self.substrate,
                &self.interner,
                &mut self.terrain_objects,
                *self.object_placement_scope_depth,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.projectiles,
                &mut self.waves,
                self.resolved_terrain.as_ref(),
                &self.shared_cell_dummy,
                self.smudge_grid.as_ref(),
                self.session.binary_frame(),
                stable_id,
                context.rules(),
            );
        }

        if context.rules.ares()
            && self
                .substrate
                .entities
                .get(stable_id)
                .is_some_and(|entity| {
                    matches!(
                        entity.category(),
                        EntityCategory::Unit | EntityCategory::Aircraft
                    )
                })
        {
            self.create_ares_initial_payload(stable_id, context.rules(), context.effects());
        }

        let reveal_slope = self.substrate.entities.get(stable_id).and_then(|entity| {
            context
                .terrain()
                .or(self.resolved_terrain.as_ref())?
                .cell(entity.position.rx(), entity.position.ry())
                .map(|cell| cell.slope_type)
        });
        if let Some(sampled_slope) = reveal_slope
            && let Some(entity) = self.substrate.entities.get_mut(stable_id)
        {
            crate::sim::movement::slope_transition::snap_after_successful_unlimbo(
                entity,
                sampled_slope,
                self.session.binary_frame(),
            );
        }

        let rules = context.rules();
        if context.rules.ares()
            && let Some(owner) = self.substrate.entities.get(stable_id).and_then(|entity| {
                (entity.category() != EntityCategory::Structure
                    && rules.is_ares_prerequisite_alternate(
                        entity.category().into(),
                        self.interner.resolve(entity.type_ref()),
                    ))
                .then_some(entity.owner())
            })
        {
            self.houses.request_house_tech_tree_recheck(owner);
        }

        if let Some(entity) = self.substrate.entities.get(stable_id)
            && entity.category() != EntityCategory::Structure
        {
            self.discover_techno(stable_id, entity.owner(), context.reborrow());
        }
        let high_flight = foot_neighbors_after_unlimbo(
            &mut self.substrate,
            &self.interner,
            &self.resolved_terrain,
            &mut self.overlay_grid,
            stable_id,
            context.rules,
        );

        if high_flight
            && self.substrate.entities.get(stable_id).is_some_and(|e| {
                self.interner
                    .object_type_in_category(e.type_ref(), e.category().into(), context.rules())
                    .map_or(e.category() == EntityCategory::Aircraft, |o| {
                        o.considered_aircraft
                    })
            })
        {
            Self::aircraft_tracker_add(&self.session, &mut self.substrate, stable_id);
        }

        if let Some(entity) = self.substrate.entities.get_mut(stable_id)
            && matches!(
                entity.category(),
                EntityCategory::Infantry | EntityCategory::Unit | EntityCategory::Aircraft
            )
            && let Some(object) = self.interner.object_type_in_category(
                entity.type_ref(),
                entity.category().into(),
                context.rules(),
            )
        {
            entity
                .navigation
                .retain_threat_avoidance_after_unlimbo(object.threat_avoidance_coefficient);
        }

        add_unit_sensors_at_current(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.interner,
            &self.session,
            &mut self.fog,
            &mut self.lifecycle_outputs,
            &self.houses,
            stable_id,
            context.rules(),
            context.registry(),
        );
        self.apply_call_follow_ups(context.rules(), context.effects());

        if let Some(facing) = context.requested_facing
            && let Some(entity) = self.substrate.entities.get_mut(stable_id)
            && matches!(
                entity.category(),
                EntityCategory::Unit | EntityCategory::Aircraft
            )
            && let Some(barrel) = entity.barrel_facing.as_mut()
        {
            barrel.snap(u16::from(facing) << 8, self.session.binary_frame());
        }

        if self
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(|entity| entity.category() == EntityCategory::Unit)
        {
            let object = self.substrate.entities.get(stable_id).and_then(|entity| {
                self.interner.object_type_in_category(
                    entity.type_ref(),
                    entity.category().into(),
                    context.rules(),
                )
            });
            let visceroid =
                object.is_some_and(|object| object.small_visceroid || object.large_visceroid);

            let drone = object.is_some_and(|object| object.is_limpet_drone);
            let value = if visceroid {
                self.scenario_rng.next_range_i32_inclusive(0, 29)
            } else {
                0
            };
            if let Some(entity) = self.substrate.entities.get_mut(stable_id) {
                entity.restart_native_stage(
                    value,
                    self.session.binary_frame() as i32,
                    i32::from(visceroid || drone),
                );
            }
        }

        if let Some(entity) = self.substrate.entities.get_mut(stable_id) {
            let type_id = self.interner.resolve(entity.type_ref());
            entity.retain_aircraft_unlimbo_control(context.rules(), type_id);
            if entity.category() == EntityCategory::Aircraft
                && let Some(object) = context.rules().object_in_category(
                    crate::rules::object_type::ObjectCategory::Aircraft,
                    type_id,
                )
            {
                let height = crate::sim::movement::air_movement::current_fly_height(
                    entity,
                    context.terrain().or(self.resolved_terrain.as_ref()),
                );
                entity.finish_aircraft_unlimbo(
                    height,
                    object.flight_level(context.rules().general.flight_level),
                    self.session.binary_frame() as i32,
                );
            }
        }
        if let Some(entity) = self.substrate.entities.get_mut(stable_id)
            && entity.category() == EntityCategory::Infantry
            && entity.seldom.sight.is_zero()
        {
            entity.seldom.discovery.clear_current_discovery();
        }

        if let Some((owner, coord)) = self
            .substrate
            .entities
            .get(stable_id)
            .filter(|entity| entity.category() == EntityCategory::Infantry)
            .map(|entity| {
                (
                    entity.owner(),
                    crate::sim::movement::ground_pose::position_world_coord(&entity.position),
                )
            })
        {
            let terrain = context.terrain().or(self.resolved_terrain.as_ref());
            let deck = crate::sim::movement::ground_pose::ground_surface_z_at(
                [coord.x, coord.y],
                true,
                terrain,
                None,
            )
            .unwrap_or_else(|| coord.z.wrapping_add(BRIDGE_DECK_HEIGHT_LEPTONS));
            if coord.z <= deck {
                crate::sim::movement::walk_head::raw_at(
                    &mut self.substrate.raw_cell_occupation,
                    owner,
                    coord,
                    true,
                    terrain,
                    self.path_grid.as_deref(),
                );
                #[cfg(any(test, feature = "test-support"))]
                trace_lifecycle_for_test(
                    &mut self.lifecycle_test_events,
                    LifecycleTestEvent::RawOccupationMarked,
                );
            }
        }
        if !self
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(|entity| entity.lifecycle.object_alive)
        {
            return RevealOutcome::Revealed {
                logic_registered: false,
            };
        }
        Self::mark_ai_repairable_at_unlimbo(
            &self.session,
            &mut self.substrate,
            &self.houses,
            stable_id,
        );

        if self.session.game_options().fog_of_war
            && self
                .substrate
                .entities
                .get(stable_id)
                .is_some_and(|entity| entity.category() == EntityCategory::Structure)
        {
            for &viewer in fog_viewers(&self.session, &self.houses, &self.reveal_viewers).iter() {
                freeze_building_in_fog(
                    &mut self.substrate.entities,
                    &self.substrate.anims,
                    &self.interner,
                    &self.type_tech_levels,
                    &self.session,
                    &mut self.fog,
                    &mut self.lifecycle_outputs,
                    self.resolved_terrain.as_ref(),
                    viewer,
                    stable_id,
                    false,
                    context.reborrow(),
                );
            }
        }

        if context.rules.ares()
            && self
                .substrate
                .entities
                .get(stable_id)
                .is_some_and(|entity| entity.category() == EntityCategory::Structure)
        {
            self.ares_update_firewall_links(
                stable_id,
                context.rules(),
                context.registry(),
                context.effects(),
            );
        }

        if let Some(owner) = self
            .substrate
            .entities
            .get(stable_id)
            .filter(|entity| entity.category() == EntityCategory::Structure)
            .map(|entity| entity.owner())
        {
            recalculate_house_base_geometry(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.occupancy,
                &self.substrate.raw_cell_occupation,
                &self.substrate.entities,
                &self.interner,
                &self.terrain_objects,
                &mut self.houses,
                self.zone_grid.as_ref(),
                self.path_grid.as_deref(),
                self.resolved_terrain.as_ref(),
                self.overlay_grid.as_ref(),
                self.session.binary_frame(),
                owner,
                context.rules(),
            );
        }

        HouseTracking::register_factory(&mut self.substrate, &mut self.houses, stable_id);

        if let Some(owner) = self
            .substrate
            .entities
            .get(stable_id)
            .filter(|entity| entity.category() == EntityCategory::Structure)
            .map(|entity| entity.owner())
        {
            self.houses.request_house_tech_tree_recheck(owner);
        }
        append_live_build_const(
            &self.substrate.entities,
            &mut self.lifecycle_test_events,
            &mut self.houses,
            stable_id,
        );
        Self::append_house_base_building(&self.substrate, &mut self.houses, stable_id);
        if let Some(entity) = self.substrate.entities.get_mut(stable_id) {

            entity.reset_building_health_sample_at_unlimbo();
        }

        mark_building_base_reservation_with_arg(
            &mut self.substrate,
            &mut self.lifecycle_test_events,
            &mut self.houses,
            &self.resolved_terrain,
            stable_id,
            false,
            context.reborrow(),
        );
        self.light_building_at_unlimbo(stable_id, context.reborrow());

        self.discover_building_owner_after_unlimbo(stable_id, context.reborrow());

        if self
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(|entity| {
                entity.category() == EntityCategory::Structure
                    && entity.building.natural_particle_system.system().is_none()
            })
        {
            construct_natural_particle_system(
                &mut self.substrate,
                &self.interner,
                &mut self.terrain_objects,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.projectiles,
                &mut self.waves,
                &self.resolved_terrain,
                self.smudge_grid.as_ref(),
                &mut self.alpha_shapes,
                stable_id,
                context.rules(),
            );
        }

        if !context.rules.ares() {
            construct_spotlight(
                &mut self.substrate,
                &self.interner,
                &mut self.terrain_objects,
                *self.object_placement_scope_depth,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.projectiles,
                &mut self.waves,
                self.resolved_terrain.as_ref(),
                &self.shared_cell_dummy,
                self.smudge_grid.as_ref(),
                self.session.binary_frame(),
                stable_id,
                context.rules(),
            );
        }

        self.production.clear_primary_factory(stable_id);
        crate::sim::production::initialize_factory_primary(
            self.playfield_bounds(),
            &self.substrate.entities,
            &self.interner,
            &mut self.production,
            &mut self.houses,
            context.rules(),
            stable_id,
        );

        fill_base_plan_from_successful_building_unlimbo(
            &self.substrate.entities,
            &self.session,
            &mut self.lifecycle_test_events,
            &mut self.houses,
            stable_id,
        );

        let still_placed = self
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(|entity| entity.lifecycle.object_alive && !entity.lifecycle.in_limbo);
        let mut logic_registered = false;
        if still_placed {
            Self::submit_entity_display(
                &self.interner,
                &mut self.substrate,
                &self.resolved_terrain,
                stable_id,
                context.rules,
                context.terrain(),
            );
            #[cfg(any(test, feature = "test-support"))]
            trace_lifecycle_for_test(
                &mut self.lifecycle_test_events,
                LifecycleTestEvent::RevealDisplayBoundary,
            );

            if request.logic_eligible {
                logic_registered = register_logic_object(
                    &mut self.substrate,
                    &mut self.terrain_objects,
                    &mut self.lifecycle_test_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    self.smudge_grid.as_ref(),
                    stable_id,
                );
            }

            unlimbo_alpha_shape(
                &self.substrate.entities,
                &self.substrate.anims,
                &self.substrate.voxel_anims,
                &self.substrate.particle_systems,
                &self.interner,
                &self.terrain_objects,
                &self.projectiles,
                self.resolved_terrain.as_ref(),
                &mut self.alpha_shapes,
                stable_id,
                crate::sim::world::substrate::ObjectKind::Entity,
                context.rules(),
            );
        }

        let rules = context.rules();
        if let Some((owner, category)) = self
            .substrate
            .entities
            .get(stable_id)
            .filter(|entity| entity.category() == EntityCategory::Structure)
            .and_then(|entity| {
                let object = entity_object_type(&self.interner, entity, rules)?;
                Some((
                    entity.owner(),
                    crate::sim::production::factory_category_for_building(object)?,
                ))
            })
        {
            crate::sim::production::update_factory_queue(
                self,
                rules,
                owner,
                category,
                context.effects(),
            );
        }
        RevealOutcome::Revealed { logic_registered }
    }

    fn mark_ai_repairable_at_unlimbo(
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        houses: &Houses,
        stable_id: u64,
    ) {
        let Some(entity) = substrate.entities.get(stable_id) else {
            return;
        };
        let policy = session.rule_policy();
        if entity.category() == EntityCategory::Structure
            && policy.uses_managed_ai_base()
            && houses.get(&entity.owner()).is_some_and(|house| {
                !house.is_controlled_by_human(policy) && !house.multiplay_passive()
            })
            && let Some(entity) = substrate.entities.get_mut(stable_id)
        {
            entity.seldom.ai_sell_repair.make_repairable();
        }
    }

    fn light_building_at_unlimbo(&mut self, id: u64, context: UninitContext<'_>) {
        let Some(entity) = self
            .substrate
            .entities
            .get(id)
            .filter(|entity| entity.category() == EntityCategory::Structure)
        else {
            return;
        };
        let (rx, ry) = (entity.position.rx(), entity.position.ry());
        let lit = self.session.uses_local_player_shroud()
            && (entity.seldom.discovery.discovered_by_current_house()
                || !self
                    .session
                    .current_house()
                    .is_some_and(|player| self.fog.is_ground_open(player, rx, ry)));
        if lit {
            light_building(
                &self.substrate.entities,
                &self.interner,
                &mut self.lighting_sources,
                id,
                context.rules(),
            );
        } else {
            self.discover_by_player(id, None, context);
        }
    }
}

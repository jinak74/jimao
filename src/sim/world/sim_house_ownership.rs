use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::house_state::HouseState;
use crate::sim::house_tracking::HouseTracking;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::power_system;
use crate::sim::power_system::PowerStates;
use crate::sim::production;

use super::FrameEffects;
use super::LifecycleOutput;
#[cfg(any(test, feature = "test-support"))]
use super::LifecycleTestEvent;
use super::ObjectSubstrate;
use super::Simulation;
use super::UninitContext;
use super::enter_idle_mode;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::ares_tiberium_storage::ares_storage_added_to_game;
use crate::sim::ares_tiberium_storage::ares_storage_removed_from_game;
use crate::sim::ares_transports::ares_kick_out_hospital_armory;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::ares_veterancy::update_ares_academy_membership;
#[cfg(feature = "phobos")]
use crate::sim::attach_effect::phobos_attach_effects_on_owner_change;
use crate::sim::bounty::flush_bounty_display;
use crate::sim::building_art::enable_building_after_owner_change;
use crate::sim::cell_neighbors::foot_neighbors_after_owner_change;
#[cfg(feature = "debug-tools")]
use crate::sim::cheats::debug_flags_for;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::house_threat::spatial_threat_after_owner_change;
use crate::sim::house_threat::spatial_threat_before_owner_change;
#[cfg(feature = "phobos")]
use crate::sim::house_tracking::phobos_tracking_change_owner;
use crate::sim::intern::StringInterner;
use crate::sim::movement::assign_null_destination;
use crate::sim::production::production_spawn::is_weapons_factory;
use crate::sim::radar_jammer::clear_registered_jammers;
use crate::sim::radar_jammer::unjam_all;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::sensor_lifecycle::add_unit_sensors_at_current;
use crate::sim::sensor_lifecycle::ares_sensor_array_dispatch;
use crate::sim::sensor_lifecycle::remove_unit_sensors_at_current;
use crate::sim::team_script_vm::leave_team;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::gap_generator::reapply_building_gap_after_owner_change;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::house_base::cost_of;
use crate::sim::world::house_base::join_house_base_lists;
use crate::sim::world::house_defeat::local_player_defeated;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::lifecycle::trace_lifecycle_for_test;
use crate::sim::world::lifecycle::unmark_entity_remove;
use crate::sim::world::planning::planning_change_owner;
use crate::sim::world::shroud_refresh::release_object_sight_with_context;
use crate::sim::world::shroud_refresh::update_object_sight_with_context;
use crate::sim::world::sim_frame_upkeep::assess_house_spy_sat;
use crate::sim::world::techno_ai::ares_prism_change_owner;
use crate::sim::world::world_commands::object_deselect;

impl Simulation {

    pub fn owner_is_human(&self, owner: InternedId) -> bool {
        owner_is_human(&self.session, &self.houses, owner)
    }
}

pub fn owner_is_human(session: &ScenarioSession, houses: &Houses, owner: InternedId) -> bool {
    houses
        .get(&owner)
        .is_some_and(|house| house.is_controlled_by_human(session.rule_policy()))
}

pub(crate) fn grant_house_self_heal(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &mut Houses,
    stable_id: u64,
    rules: &RuleSet,
) {
    let Some((owner, infantry, units)) =
        structure_self_heal_gain(entities, interner, stable_id, rules)
    else {
        return;
    };
    if infantry == 0 && units == 0 {
        return;
    }
    if let Some(house) = houses.get_mut(&owner) {
        house.grant_self_heal(infantry, units);
    }
}

pub(crate) fn remove_house_self_heal(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &mut Houses,
    stable_id: u64,
    rules: &RuleSet,
) {
    let Some((owner, infantry, units)) =
        structure_self_heal_gain(entities, interner, stable_id, rules)
    else {
        return;
    };
    if let Some(house) = houses.get_mut(&owner) {
        house.revoke_self_heal(infantry, units);
    }
}

pub(crate) fn remove_old_owner_self_heal(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &mut Houses,
    stable_id: u64,
    old_owner: InternedId,
    rules: &RuleSet,
) {
    let Some((_, infantry, units)) = structure_self_heal_gain(entities, interner, stable_id, rules)
    else {
        return;
    };
    let placed = entities
        .get(stable_id)
        .is_some_and(|entity| entity.building_art.actually_placed());
    if !placed || (infantry == 0 && units == 0) {
        return;
    }
    if let Some(house) = houses.get_mut(&old_owner) {
        house.revoke_self_heal(infantry, units);
    }
}

fn structure_self_heal_gain(
    entities: &EntityStore,
    interner: &StringInterner,
    stable_id: u64,
    rules: &RuleSet,
) -> Option<(InternedId, i32, i32)> {
    let entity = entities.get(stable_id)?;
    if entity.category() != EntityCategory::Structure {
        return None;
    }
    let object = interner.object_type(entity.type_ref(), rules)?;
    Some((
        entity.owner(),
        object.infantry_gain_self_heal,
        object.units_gain_self_heal,
    ))
}

pub(crate) fn house_added_to_game(
    entities: &mut EntityStore,
    interner: &StringInterner,
    houses: &mut Houses,
    power_states: &mut PowerStates,
    stable_id: u64,
    rules: &RuleSet,
) {
    let Some(entity) = entities.get(stable_id) else {
        return;
    };
    if let Some(house) = houses.get_mut(&entity.owner()) {
        house.add_to_game_tracking(entity);
        if entity.category() == EntityCategory::Structure {
            let drain = power_system::building_power_drain(entity, rules, interner);
            power_states
                .house_mut(entity.owner())
                .add_building_drain(drain);
        }
    }

    if rules.ares_form() {
        ares_storage_added_to_game(entities, interner, houses, stable_id, rules);
    }
}

impl Simulation {

    pub(crate) fn house_removed_from_game(
        &mut self,
        stable_id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(entity) = self.substrate.entities.get(stable_id) else {
            return;
        };
        let owner = entity.owner();
        let structure = entity.category() == EntityCategory::Structure;
        if let Some(house) = self.houses.get_mut(&owner) {
            house.remove_from_game_tracking_prefix(entity);
        }
        self.powered_center_removed(stable_id, rules, effects);

        if let Some(entity) = self.substrate.entities.get(stable_id)
            && let Some(house) = self.houses.get_mut(&owner)
        {
            house.remove_from_game_tracking(entity);
        }

        if rules.ares_form() && structure {
            ares_storage_removed_from_game(
                &mut self.substrate.entities,
                &mut self.houses,
                stable_id,
                owner,
            );
        }
        if structure {
            Self::invalidate_house_power(&self.houses, &mut self.power_states, owner, false);
        }
    }

    pub(crate) fn invalidate_house_power(
        houses: &Houses,
        power_states: &mut PowerStates,
        owner: InternedId,
        radar: bool,
    ) {
        if houses.contains_key(&owner) {
            power_states.house_mut(owner).invalidate(radar);
        }
    }

    pub(in crate::sim) fn invalidate_unsampled_building_power(
        substrate: &ObjectSubstrate,
        houses: &Houses,
        power_states: &mut PowerStates,
        id: u64,
        game_active: bool,
    ) {
        if !game_active {
            return;
        }
        let Some(owner) = substrate.entities.get(id).and_then(|entity| {
            entity
                .building_power_health_sample()
                .filter(|sample| *sample != entity.health.current())
                .map(|_| entity.owner())
        }) else {
            return;
        };
        Self::invalidate_house_power(houses, power_states, owner, false);
    }

    pub(in crate::sim) fn sample_building_health_for_house_update(
        substrate: &mut ObjectSubstrate,
        houses: &Houses,
        power_states: &mut PowerStates,
        id: u64,
    ) {
        let owner = substrate
            .entities
            .get_mut_if(
                id,
                crate::sim::game_entity::GameEntity::building_health_sample_changes,
            )
            .and_then(|entity| {
                entity
                    .sample_building_health_for_power()
                    .then_some(entity.owner())
            });
        if let Some(owner) = owner {
            Self::invalidate_house_power(houses, power_states, owner, true);
        }
    }
}

pub(super) fn building_services_require_discovery(
    session: &ScenarioSession,
    house: &HouseState,
) -> bool {
    session.uses_local_player_shroud() && house.is_controlled_by_human(session.rule_policy())
}

impl Simulation {

    pub(super) fn assess_house_derived_state(
        &mut self,
        owner: InternedId,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        if !self.houses.contains_key(&owner) {
            return;
        }
        let require_discovery =
            building_services_require_discovery(&self.session, &self.houses[&owner]);
        #[cfg(feature = "debug-tools")]
        let debug_full_power =
            debug_flags_for(&self.session, &self.debug_tools, &self.houses, owner).infinite_power;
        let state = self.power_states.house_mut(owner);
        #[cfg(feature = "debug-tools")]
        state.set_debug_full_power(debug_full_power);
        #[cfg(feature = "debug-tools")]
        let debug_power_changed = state.take_debug_power_changed();
        let was_low_power = state.low_power();
        let assessed = power_system::assess_house_power(
            state,
            &self.substrate.entities,
            self.houses[&owner].base_projection().buildings(),
            rules,
            &self.interner,
            self.session.binary_frame(),
            require_discovery,
        );
        if assessed {
            production::refresh_factory_rates_for_house(
                &self.substrate.entities,
                &self.interner,
                &mut self.production,
                &self.houses,
                &self.power_states,
                rules,
                owner,
            );

            let power_changed = self.power_states[&owner].low_power() != was_low_power;
            #[cfg(feature = "debug-tools")]
            let power_changed = power_changed || debug_power_changed;
            if power_changed {
                crate::sim::superweapon::update_owned_supers(self, rules, owner, effects);
            }
        }

        if !self.power_states[&owner].radar_recheck_pending() {
            return;
        }

        let viewer_defeated = if self.session.execution_topology().is_lockstep() {
            self.houses
                .get(&owner)
                .is_some_and(|house| house.is_defeated())
        } else {
            local_player_defeated(&self.session, &self.houses)
        };
        if viewer_defeated {
            self.power_states
                .get_mut(&owner)
                .expect("represented House power state")
                .skip_radar_recheck();
            assess_house_spy_sat(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &self.interner,
                &self.session,
                &mut self.fog,
                &self.house_alliances,
                &mut self.sound_events,
                &mut self.houses,
                &self.reveal_viewers,
                &self.path_grid,
                &self.resolved_terrain,
                &mut self.native_allocated_cell_cursor,
                &mut self.dirty_cells,
                &mut self.power_states,
                &self.trigger_runtime,
                owner,
                rules,
            );
            return;
        }
        let buildings = self.houses[&owner].base_projection().buildings();
        let radar_assessed = power_system::assess_house_radar_projection(
            self.power_states
                .get_mut(&owner)
                .expect("represented House power state"),
            &self.substrate.entities,
            buildings,
            rules,
            owner,
            &self.interner,
            self.session.free_radar(),
            self.session.binary_frame(),
            require_discovery,
        );

        if radar_assessed && self.session.current_house() == Some(owner) {
            effects.set_tactical_radar_available(
                self.client_world(),
                rules,
                power_system::has_active_radar(self.power_states.as_map(), owner),
            );
        }
        assess_house_spy_sat(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &mut self.fog,
            &self.house_alliances,
            &mut self.sound_events,
            &mut self.houses,
            &self.reveal_viewers,
            &self.path_grid,
            &self.resolved_terrain,
            &mut self.native_allocated_cell_cursor,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            owner,
            rules,
        );
    }
}

pub(crate) fn append_live_build_const(
    entities: &EntityStore,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    stable_id: u64,
) {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = lifecycle_test_events;
    let Some(owner) = entities.get(stable_id).and_then(|entity| {
        (entity.category() == EntityCategory::Structure
            && entity.seldom.type_facts.build_const_eligible()
            && entity.lifecycle.object_alive()
            && !entity.lifecycle.in_limbo()
            && entity.lifecycle.cell_marked())
        .then_some(entity.owner())
    }) else {
        return;
    };
    let _appended = houses
        .get_mut(&owner)
        .is_some_and(|house| house.append_build_const(stable_id));
    #[cfg(any(test, feature = "test-support"))]
    if _appended {
        trace_lifecycle_for_test(
            lifecycle_test_events,
            LifecycleTestEvent::BuildConstAppended { stable_id },
        );
    }
}

impl Simulation {

    pub(crate) fn remove_build_const_from_owner(
        substrate: &ObjectSubstrate,
        houses: &mut Houses,
        stable_id: u64,
    ) {
        let Some((owner, eligible)) = substrate.entities.get(stable_id).map(|entity| {
            (
                entity.owner(),
                entity.seldom.type_facts.build_const_eligible(),
            )
        }) else {
            return;
        };
        if eligible && let Some(house) = houses.get_mut(&owner) {
            house.remove_build_const(stable_id);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn change_owner(&mut self, stable_id: u64, new_owner: InternedId) {
        self.change_owner_impl(
            stable_id,
            new_owner,
            crate::rules::ruleset::RuleSet::empty_for_test(),
            None,
            &mut FrameEffects::default(),
            false,
        );
    }
}

pub(crate) fn house_by_country_index(
    interner: &StringInterner,
    houses: &Houses,
    country: crate::rules::ruleset::CountryIdx,
    rules: &RuleSet,
) -> Option<InternedId> {

    let identity = rules.country_name(country)?;
    if rules.country_index(identity) != Some(country) {
        return None;
    }
    let found = houses.order().iter().copied().find(|owner| {
        houses
            .get(owner)
            .and_then(|house| house.country())
            .is_some_and(|id| interner.resolve(id).eq_ignore_ascii_case(identity))
    });
    debug_assert!(
        !crate::sim::touch_log::live_read_check_enabled()
            || found
                == houses.order().iter().copied().find(|owner| {
                    houses
                        .get(owner)
                        .and_then(|house| house.country())
                        .and_then(|id| rules.country_index(interner.resolve(id)))
                        == Some(country)
                }),
        "the House of {identity:?} differs from the one its Country index finds"
    );
    found
}

pub(crate) fn house_by_trigger_selector(
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    selector: i32,
    rules: &RuleSet,
) -> Option<InternedId> {
    let players = crate::rules::native_processing::HOUSE_TYPE_PLAYER_AT_SELECTORS;
    if players.contains(&selector) {
        session
            .start_slot_houses()
            .get(&((selector - players.start) as u32))
            .copied()
    } else {
        let country = u16::try_from(selector).ok()?;
        house_by_country_index(
            interner,
            houses,
            crate::rules::ruleset::CountryIdx(country),
            rules,
        )
    }
}

impl Simulation {
    pub(crate) fn change_owner_with_rules(
        &mut self,
        stable_id: u64,
        new_owner: InternedId,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        self.change_owner_impl(stable_id, new_owner, rules, registry, effects, false);
    }

    pub(crate) fn change_owner_by_mind_control(
        &mut self,
        stable_id: u64,
        new_owner: InternedId,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        self.change_owner_impl(stable_id, new_owner, rules, registry, effects, true);
    }

    fn change_owner_impl(
        &mut self,
        stable_id: u64,
        new_owner: InternedId,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
        mind_control: bool,
    ) {
        let Some(entity) = self.substrate.entities.get(stable_id) else {
            return;
        };
        if entity.category() != EntityCategory::Unit {
            self.change_owner_inherited(
                stable_id,
                new_owner,
                rules,
                registry,
                effects,
                mind_control,
            );
            return;
        }

        let mut pending = Vec::new();
        let mut visited = std::collections::BTreeSet::new();
        let mut current = Some(stable_id);
        while let Some(id) = current {
            let Some(entity) = self.substrate.entities.get(id) else {
                log::warn!("UnitChangeOwner7463A0 references missing follower {id}");
                return;
            };
            if entity.category() != EntityCategory::Unit {
                log::warn!("UnitChangeOwner7463A0 references non-Unit follower {id}");
                return;
            }
            if entity.owner() == new_owner {
                break;
            }
            if !visited.insert(id) {

                log::warn!("UnitChangeOwner7463A0 has a cyclic follower chain at {id}");
                return;
            }
            current = entity.unit_follower();
            pending.push((id, current));
            self.substrate
                .entities
                .get_mut(id)
                .unwrap()
                .set_is_unit_follower(false);
        }
        for (id, peer) in pending.into_iter().rev() {
            if !self.substrate.entities.contains(id)
                || peer.is_some_and(|peer| !self.substrate.entities.contains(peer))
            {

                log::warn!("UnitChangeOwner7463A0 receiver/follower retired during callbacks");
                return;
            }
            if let Some(peer) = peer {
                self.substrate
                    .entities
                    .get_mut(id)
                    .unwrap()
                    .set_unit_follower(Some(peer));
                self.substrate
                    .entities
                    .get_mut(peer)
                    .unwrap()
                    .set_is_unit_follower(true);
            }
            self.change_owner_inherited(id, new_owner, rules, registry, effects, mind_control);
        }
    }

    fn change_owner_inherited(
        &mut self,
        stable_id: u64,
        new_owner: InternedId,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
        mind_control: bool,
    ) {
        let Some((old_owner, category, has_spawn_manager, build_const_eligible)) =
            self.substrate.entities.get(stable_id).map(|entity| {
                (
                    entity.owner(),
                    entity.category(),
                    entity.spawn_manager().is_some(),
                    entity.seldom.type_facts.build_const_eligible(),
                )
            })
        else {
            return;
        };
        crate::sim::ra2_all02_diagnostic::on_owner_change(
            &self.substrate.entities,
            &self.interner,
            &self.houses,
            self.session.binary_frame(),
            stable_id,
            old_owner,
            new_owner,
            rules,
            "BEFORE",
        );

        remove_unit_sensors_at_current(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.interner,
            &self.session,
            &mut self.fog,
            &mut self.lifecycle_outputs,
            &self.houses,
            stable_id,
            rules,
            registry,
        );
        self.apply_call_follow_ups(rules, effects);
        if old_owner == new_owner {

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
                rules,
                registry,
            );
            self.apply_call_follow_ups(rules, effects);
            return;
        }

        if rules.ares() && category == EntityCategory::Structure {
            ares_kick_out_hospital_armory(
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                stable_id,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
        }

        if rules.ares()
            && category == EntityCategory::Structure
            && ares_prism_change_owner(
                &mut self.substrate.entities,
                &self.interner,
                &self.house_alliances,
                stable_id,
                new_owner,
                rules,
            )
        {
            clear_registered_jammers(&mut self.substrate.entities, stable_id);
        }

        if !rules.ares()
            && category == EntityCategory::Structure
            && let Some(entity) = self.substrate.entities.get(stable_id)
            && !self
                .interner
                .object_type(entity.type_ref(), rules)
                .is_some_and(|object| object.can_be_occupied)
        {
            Self::bomb_defuse(
                &mut self.substrate,
                &mut self.bombs,
                &mut self.sound_events,
                stable_id,
            );
        }

        if rules.ares() && category == EntityCategory::Structure {
            ares_sensor_array_dispatch(
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                &self.session,
                &mut self.fog,
                &mut self.lifecycle_outputs,
                &self.houses,
                &self.power_states,
                stable_id,
                false,
                rules,
                registry,
            );
            self.apply_call_follow_ups(rules, effects);
        }
        if category == EntityCategory::Structure {

            Self::remove_building_gap(
                &self.interner,
                &mut self.fog,
                &self.house_alliances,
                &mut self.substrate,
                &self.houses,
                &self.resolved_terrain,
                stable_id,
            );
            release_object_sight_with_context(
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
                stable_id,
                UninitContext::new(rules),
            );

            self.production.clear_primary_factory(stable_id);
        }

        crate::sim::credit_income::produce_cash_on_owner_change(
            &self.interner,
            &self.session,
            &mut self.substrate,
            &mut self.houses,
            stable_id,
            old_owner,
            new_owner,
            rules,
        );

        if rules.ares()
            && let Some(building) = self.substrate.entities.get_mut(stable_id)
        {
            building.seldom.ares.display_production_to.remove(new_owner);
        }

        enable_building_after_owner_change(
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.interner,
            stable_id,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);

        let taken_along = if category == EntityCategory::Structure {
            self.take_docked_along_on_owner_change(stable_id, new_owner, rules, registry, effects)
        } else {
            Vec::new()
        };

        if category == EntityCategory::Structure {
            crate::sim::production::detach_building_factory(
                &mut self.substrate.call_follow_ups,
                &self.production,
                stable_id,
            );
            self.apply_call_follow_ups(rules, effects);
        }

        if build_const_eligible {
            Self::remove_build_const_from_owner(&self.substrate, &mut self.houses, stable_id);
        }
        if category == EntityCategory::Structure {
            self.houses.leave_house_base_lists(stable_id, old_owner);

            if rules.ares() {
                update_ares_academy_membership(
                    &self.substrate.entities,
                    &self.interner,
                    &mut self.houses,
                    stable_id,
                    false,
                    rules,
                );
            }
        }

        if self.session.current_house() == Some(old_owner) {
            object_deselect(
                &mut self.substrate.entities,
                &mut self.lifecycle_outputs,
                stable_id,
            );
        }

        if rules.ares() {
            unjam_all(
                &mut self.substrate.entities,
                &mut self.power_states,
                stable_id,
            );
            flush_bounty_display(
                &mut self.substrate.entities,
                &self.interner,
                &self.session,
                &self.fog,
                &self.house_alliances,
                &self.sound_events,
                &self.houses,
                self.resolved_terrain.as_ref(),
                &self.super_weapons,
                stable_id,
                rules,
                effects,
                true,
            );
        }

        use crate::sim::mission::{MissionId, MissionType};
        let entity = self.substrate.entities.get(stable_id).unwrap();
        let current = entity.mission.current().known();
        let unit_deploying = category == EntityCategory::Unit
            && entity.mission_leaf.as_unit().is_some_and(|leaf| {
                leaf.deploy_begin_active() != 0 || leaf.deploy_reverse_active() != 0
            });
        let simple_deployer_unloading = category == EntityCategory::Unit
            && current == Some(MissionType::Unload)
            && self
                .object_type(entity.type_ref(), rules)
                .is_some_and(|object| object.is_simple_deployer);
        let _ = self.assign_target_represented(stable_id, None, rules, effects);
        assign_null_destination(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &self.team_script_vm,
            &self.houses,
            self.zone_grid.as_ref(),
            &self.path_grid,
            &self.resolved_terrain,
            &self.shared_cell_dummy,
            self.overlay_grid.as_ref(),
            &self.ares_firestorm,
            &self.ares_tunnels,
            &self.trigger_runtime,
            stable_id,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        if !unit_deploying && let Some(entity) = self.substrate.entities.get_mut(stable_id) {
            entity.set_archive_target(None);
        }

        let factory_unloading =
            weapons_factory_unloading(&self.substrate.entities, &self.interner, stable_id, rules);
        if current != Some(MissionType::Selling) && !simple_deployer_unloading && !factory_unloading
        {

            let _ = self.mission_queue_exact(
                stable_id,
                MissionId::from_known(MissionType::Guard),
                1,
                self.session.binary_frame(),
                &crate::sim::mission::authority::LiveReadyInputProvider { rules },
            );
        }

        if has_spawn_manager {
            crate::sim::spawn_manager::kill_all_spawns_with_context(
                self,
                stable_id,
                UninitContext::new(rules).with_effects(effects),
            );
        }

        planning_change_owner(
            &self.substrate.entities,
            &self.session,
            &self.houses,
            &mut self.planning,
            stable_id,
        );

        let on_map = self
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(|entity| !entity.lifecycle.in_limbo());
        if on_map {
            self.house_removed_from_game(stable_id, rules, effects);
        }

        self.record_the_kill(
            stable_id,
            crate::sim::combat::KillSource::Techno(None),
            crate::sim::combat::KillCallback::OwnerChange,
            UninitContext::new(rules).with_effects(effects),
        );
        let cost = self
            .substrate
            .entities
            .get(stable_id)
            .and_then(|entity| self.object_type(entity.type_ref(), rules))
            .map_or(0, |object| {
                cost_of(&self.interner, &self.houses, old_owner, object, rules)
            });
        if let Some(house) = self.houses.get_mut(&new_owner) {
            house.economy_mut().add_score(cost);
        }
        #[cfg(feature = "phobos")]
        phobos_tracking_change_owner(
            &self.substrate.entities,
            &self.substrate.phobos_limbo_control,
            &mut self.houses,
            stable_id,
            new_owner,
        );

        HouseTracking::transfer_registration(
            &mut self.substrate,
            &mut self.houses,
            stable_id,
            new_owner,
        );
        crate::sim::ra2_all02_diagnostic::on_owner_change(
            &self.substrate.entities,
            &self.interner,
            &self.houses,
            self.session.binary_frame(),
            stable_id,
            old_owner,
            new_owner,
            rules,
            "AFTER",
        );

        if rules.ares()
            && category != EntityCategory::Structure
            && self
                .substrate
                .entities
                .get(stable_id)
                .is_some_and(|entity| {
                    rules.is_ares_prerequisite_alternate(
                        entity.category().into(),
                        self.interner.resolve(entity.type_ref()),
                    )
                })
        {
            self.houses.request_house_tech_tree_recheck(old_owner);
            self.houses.request_house_tech_tree_recheck(new_owner);
        }
        if let Some(entity) = self.substrate.entities.get(stable_id)
            && let Some(house) = self.houses.get_mut(&new_owner)
        {

            if !entity.tracking_facts().dont_score() {
                house.stats_mut().record_kill(category);
            }
        }

        let mut mark_context = UninitContext::new(rules).with_effects(effects);
        if on_map {
            unmark_entity_remove(
                self.playfield_bounds(),
                &mut self.substrate,
                &self.interner,
                &self.session,
                &mut self.lifecycle_test_events,
                &mut self.zone_grid,
                &mut self.path_grid,
                &mut self.structure_navigation_cells,
                &mut self.resolved_terrain,
                self.bridge_state.as_ref(),
                &mut self.overlay_grid,
                stable_id,
                mark_context.reborrow(),
            );
        }

        self.stop_all_targeting_on_detach(stable_id, rules, mark_context.effects());
        if on_map {
            self.mark_entity_put(stable_id, mark_context);
        }

        let spatial_threat_cell = spatial_threat_before_owner_change(
            &mut self.substrate,
            &self.interner,
            &self.house_alliances,
            &mut self.houses,
            self.resolved_terrain.as_ref(),
            stable_id,
            rules,
        );

        release_object_sight_with_context(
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
            stable_id,
            UninitContext::new(rules).with_effects(effects),
        );
        self.substrate.entities.change_owner(stable_id, new_owner);
        #[cfg(feature = "phobos")]
        phobos_attach_effects_on_owner_change(
            &mut self.substrate.entities,
            &self.session,
            &self.houses,
            stable_id,
            old_owner,
            new_owner,
            rules,
        );
        *self.ownership_changed_since_output = true;
        spatial_threat_after_owner_change(
            &mut self.substrate.entities,
            &self.interner,
            &self.house_alliances,
            &mut self.houses,
            stable_id,
            spatial_threat_cell,
            rules,
        );
        if category == EntityCategory::Structure {
            self.houses
                .move_house_base_tracking(stable_id, old_owner, new_owner);
        }

        if category == EntityCategory::Structure
            && let Some(entity) = self.substrate.entities.get_mut(stable_id)
        {
            entity.building.has_been_captured.mark();
            entity.building.repairing.stop_on_capture();
        }

        if category == EntityCategory::Structure {
            if let Some(house) = self.houses.get_mut(&old_owner) {
                house.record_lost_building(stable_id);
            }
            if let Some(house) = self.houses.get_mut(&new_owner) {
                house.forget_lost_building(stable_id);
            }

            if self
                .substrate
                .entities
                .get(stable_id)
                .and_then(|entity| self.object_type(entity.type_ref(), rules))
                .is_some_and(|object| object.construction_yard)
                && Self::is_human_player(&self.session, &self.houses, old_owner)
            {
                self.lifecycle_outputs
                    .emit(LifecycleOutput::ConstructionYardCaptured { owner: old_owner });
            }
        }

        if let Some(entity) = self.substrate.entities.get(stable_id) {
            HouseTracking::transfer_factory(&mut self.houses, entity, old_owner, new_owner);
        }

        if category == EntityCategory::Structure
            && let Some(docks) = self
                .substrate
                .entities
                .get(stable_id)
                .and_then(|entity| self.object_type(entity.type_ref(), rules))
                .filter(|object| object.helipad)
                .map(|object| object.number_of_docks)
        {
            for (owner, delta) in [(old_owner, docks.wrapping_neg()), (new_owner, docks)] {
                if let Some(house) = self.houses.get_mut(&owner) {
                    house.add_airport_docks(delta);
                }
            }
        }

        if category == EntityCategory::Structure {
            remove_old_owner_self_heal(
                &self.substrate.entities,
                &self.interner,
                &mut self.houses,
                stable_id,
                old_owner,
                rules,
            );
        }

        if let Some(entity) = self.substrate.entities.get_mut(stable_id) {
            entity
                .seldom
                .discovery
                .classify_owner(self.session.current_house() == Some(new_owner));
        }

        if on_map {
            house_added_to_game(
                &mut self.substrate.entities,
                &self.interner,
                &mut self.houses,
                &mut self.power_states,
                stable_id,
                rules,
            );
        }

        if let Some(entity) = self.substrate.entities.get_mut(stable_id) {
            entity
                .seldom
                .mind_control
                .clear_house_original_owner_on_owner_change();
        }
        if build_const_eligible && let Some(house) = self.houses.get_mut(&new_owner) {
            house.append_build_const(stable_id);
        }
        if category == EntityCategory::Structure {
            join_house_base_lists(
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
                stable_id,
                old_owner,
                new_owner,
                rules,
            );

            if rules.ares() {
                update_ares_academy_membership(
                    &self.substrate.entities,
                    &self.interner,
                    &mut self.houses,
                    stable_id,
                    true,
                    rules,
                );
            }
        }

        self.change_owner_mission_half(stable_id, rules, effects);

        if self
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(|entity| !entity.lifecycle.in_limbo())
        {
            update_object_sight_with_context(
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
                stable_id,
                0,
                None,
                UninitContext::new(rules).with_effects(effects),
            );
        }
        if category == EntityCategory::Structure {

            if rules.ares() {
                ares_sensor_array_dispatch(
                    &self.substrate.occupancy,
                    &mut self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.interner,
                    &self.session,
                    &mut self.fog,
                    &mut self.lifecycle_outputs,
                    &self.houses,
                    &self.power_states,
                    stable_id,
                    true,
                    rules,
                    registry,
                );
                self.apply_call_follow_ups(rules, effects);
            }
            crate::sim::production::initialize_factory_primary(
                self.playfield_bounds(),
                &self.substrate.entities,
                &self.interner,
                &mut self.production,
                &mut self.houses,
                rules,
                stable_id,
            );

            self.grand_opening(
                stable_id,
                true,
                false,
                rules,
                Some(rules.overlay_registry()),
                effects,
            );
        }

        if category != EntityCategory::Structure
            && self
                .houses
                .get(&new_owner)
                .is_some_and(|house| house.is_human())
        {
            leave_team(
                self.object_placement_scope_depth(),
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.session,
                &mut self.team_script_vm,
                &self.houses,
                &mut self.trigger_runtime,
                stable_id,
                false,
            );
            self.apply_call_follow_ups(rules, effects);
        }
        foot_neighbors_after_owner_change(
            &mut self.substrate,
            &self.interner,
            self.resolved_terrain.as_ref(),
            stable_id,
            rules,
        );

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
            rules,
            registry,
        );
        self.apply_call_follow_ups(rules, effects);
        reapply_building_gap_after_owner_change(
            &mut self.substrate,
            &self.interner,
            &self.session,
            &mut self.fog,
            &self.house_alliances,
            &self.houses,
            &self.reveal_viewers,
            &self.resolved_terrain,
            &self.power_states,
            stable_id,
            rules,
        );
        relink_docked_after_owner_change(
            &mut self.substrate,
            &self.interner,
            &self.terrain_objects,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &self.houses,
            self.resolved_terrain.as_ref(),
            &self.ares_tunnels,
            self.session.binary_frame(),
            stable_id,
            &taken_along,
            rules,
        );

        if category == EntityCategory::Structure
            && let Some(factory_category) = self
                .substrate
                .entities
                .get(stable_id)
                .and_then(|entity| self.object_type(entity.type_ref(), rules))
                .and_then(crate::sim::production::factory_category_for_building)
        {
            production::update_factory_queue(self, rules, old_owner, factory_category, effects);
            production::update_factory_queue(self, rules, new_owner, factory_category, effects);
        }

        if category == EntityCategory::Structure {
            production::sell_after_owner_change(self, rules, stable_id, registry, effects);
        }

        if category == EntityCategory::Structure {
            self.houses.request_house_tech_tree_recheck(old_owner);
            self.houses.request_house_tech_tree_recheck(new_owner);
        }

    }

    fn take_docked_along_on_owner_change(
        &mut self,
        building: u64,
        new_owner: InternedId,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Vec<(u64, bool)> {
        use crate::sim::radio::{RadioMessage, RadioPayload, RadioResponse, transmit};
        let mut taken = Vec::new();
        let Some((capacity, weapons_factory)) =
            self.substrate.entities.get(building).map(|entity| {
                (
                    entity.seldom.radio_contacts.capacity(),
                    self.object_type(entity.type_ref(), rules)
                        .is_some_and(|object| object.weapons_factory),
                )
            })
        else {
            return taken;
        };
        for slot in 0..capacity {
            let Some(contact) = self
                .substrate
                .entities
                .get(building)
                .and_then(|entity| entity.seldom.radio_contacts.slot(slot))
            else {
                continue;
            };
            let Some(foot) = self
                .substrate
                .entities
                .get(contact)
                .map(|entity| entity.category() != EntityCategory::Structure)
            else {
                continue;
            };
            if !foot {
                for message in [RadioMessage::RunAway, RadioMessage::Break] {
                    crate::sim::radio::transmit_to_contact(self, building, message, rules, effects);
                }
                continue;
            }
            let roger = transmit(
                self,
                building,
                contact,
                RadioMessage::NeedToMove,
                RadioPayload::default(),
                rules,
                effects,
            ) == RadioResponse::Roger;
            if roger
                && (weapons_factory
                    || docked_at_dock_coord(
                        &self.substrate.entities,
                        &self.interner,
                        self.resolved_terrain.as_ref(),
                        building,
                        contact,
                        rules,
                    ))
            {
                let tethered = self
                    .substrate
                    .entities
                    .get(contact)
                    .is_some_and(|entity| entity.seldom.tether.partner().is_some());
                self.change_owner_impl(contact, new_owner, rules, registry, effects, false);
                taken.push((contact, tethered));
            } else {
                for message in [RadioMessage::RunAway, RadioMessage::Break] {
                    transmit(
                        self,
                        building,
                        contact,
                        message,
                        RadioPayload::default(),
                        rules,
                        effects,
                    );
                }
            }
        }
        taken
    }
}

fn docked_at_dock_coord(
    entities: &EntityStore,
    interner: &StringInterner,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    building: u64,
    contact: u64,
    rules: &RuleSet,
) -> bool {
    let terrain = resolved_terrain;
    let Some(dock) = crate::sim::movement::navcom::building_dock_coordinate(
        entities,
        building,
        Some(contact),
        terrain,
        rules,
        interner,
    ) else {
        return false;
    };
    entities.get(contact).is_some_and(|entity| {
        let at = crate::sim::movement::ground_pose::object_get_coords(entity, terrain);
        crate::util::native_x87::distance_3d_leptons([at.x, at.y, at.z], [dock.x, dock.y, dock.z])
            <= 0x3F
    })
}

fn relink_docked_after_owner_change(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    ares_tunnels: &AresTunnels,
    binary_frame: u32,
    building: u64,
    taken: &[(u64, bool)],
    rules: &RuleSet,
) {
    for &(contact, tethered) in taken {
        crate::sim::radio::transmit_object_message(
            &mut *substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            binary_frame,
            &mut *lifecycle_test_events,
            building,
            contact,
            crate::sim::radio::RadioMessage::Hello,
            crate::sim::radio::RadioPayload::default(),
            rules,
        );
        if tethered {
            if let Some(entity) = substrate.entities.get_mut(building) {
                entity.seldom.tether.attach(contact);
            }
            if let Some(entity) = substrate.entities.get_mut(contact) {
                entity.seldom.tether.attach(building);
            }
        }
    }
}

impl Simulation {

    fn change_owner_mission_half(
        &mut self,
        stable_id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        use crate::sim::mission::{MissionId, MissionType};
        let Some(entity) = self.substrate.entities.get(stable_id) else {
            return;
        };
        let factory_unloading =
            weapons_factory_unloading(&self.substrate.entities, &self.interner, stable_id, rules);
        let in_limbo = entity.lifecycle.in_limbo();
        let now = self.session.binary_frame();

        if rules.npatch_fixes() {
            let attackers: Vec<u64> = self
                .live_object_order_snapshot()
                .into_iter()
                .filter(|&id| {
                    id != stable_id
                        && self.substrate.entities.get(id).is_some_and(|entity| {
                            entity.attack_target.target()
                                == Some(crate::sim::combat::TargetKind::Entity(stable_id))
                        })
                })
                .collect();
            for attacker in attackers {
                let _ = self.assign_target_represented(attacker, None, rules, effects);
            }
        }
        let rescue = self.substrate.entities.get(stable_id).is_some_and(|e| {
            e.mission.current().known() == Some(MissionType::Rescue)
                || e.mission.queued().known() == Some(MissionType::Rescue)
        });
        if rescue {
            let _ = self.substrate.mission_assign_exact(
                stable_id,
                MissionId::from_known(MissionType::Guard),
                now,
            );
        }
        if in_limbo || factory_unloading {
            return;
        }
        let in_factory_contact = self.substrate.entities.get(stable_id).is_some_and(|e| {
            e.seldom
                .radio_contacts
                .iter_live()
                .any(|other| self.is_weapons_factory(other, rules))
        });
        if in_factory_contact {
            return;
        }
        assign_null_destination(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &self.team_script_vm,
            &self.houses,
            self.zone_grid.as_ref(),
            &self.path_grid,
            &self.resolved_terrain,
            &self.shared_cell_dummy,
            self.overlay_grid.as_ref(),
            &self.ares_firestorm,
            &self.ares_tunnels,
            &self.trigger_runtime,
            stable_id,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        let _ = self.assign_target_represented(stable_id, None, rules, effects);
        enter_idle_mode(
            self,
            stable_id,
            rules,
            Some(rules.overlay_registry()),
            effects,
        );
    }
}

fn weapons_factory_unloading(
    entities: &EntityStore,
    interner: &StringInterner,
    stable_id: u64,
    rules: &RuleSet,
) -> bool {
    use crate::sim::mission::MissionType;
    entities
        .get(stable_id)
        .is_some_and(|entity| entity.mission.current().known() == Some(MissionType::Unload))
        && is_weapons_factory(entities, interner, stable_id, rules)
}

use crate::map::entities::EntityCategory;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::combat_aoe::AreaDamageReceiver;
use crate::sim::combat::{
    EntityDamageEvent, KillCallback, KillSource, ReceiverCallFlags, TerrainDamageEvent,
};
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::lifecycle_request::{LifecycleRequest, UninitReason};
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::assign_null_destination;
use crate::sim::movement::force_track;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::movement::locomotor_owner::end_admitted_piggyback;
use crate::sim::movement::locomotor_owner::locomotor_mark_all_occupation_bits;
use crate::sim::movement::navcom::locomotor_stop_moving;
use crate::sim::occupancy::CellObjectMember;
use crate::sim::production::unit_in_contact_war_factory;
use crate::sim::team_script_vm::leave_team;
use crate::sim::world::begin_living_ship_sinking;
use crate::sim::world::cell_objects;
use crate::sim::world::next_cell_object;
use crate::sim::world::object_deselect;
use crate::sim::world::{FrameEffects, Simulation, UninitContext};

fn shot_strength_exceeds_size(strength: i32, size: f64) -> bool {
    use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering, NativeF64Bits};

    matches!(
        X87::compare(
            X87::load_i32(strength),
            X87::load_f64(NativeF64Bits::from_bits(size.to_bits())),
        ),
        MaskedX87Ordering::Greater
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LocomotorShotTarget {
    Object(u64),
    Cell,
    None,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct DroppedImpact {

    pub(crate) crash: bool,
    pub(crate) bridge_state_changed: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LocomotorLift {
    #[serde(default)]
    swap_active: bool,
    #[serde(default)]
    may_end: bool,
    #[serde(default)]
    target: Option<u64>,
    #[serde(default)]
    source: Option<u64>,
}

impl LocomotorLift {

    pub(crate) const fn swap_active(self) -> bool {
        self.swap_active
    }

    pub(crate) const fn may_end(self) -> bool {
        self.may_end
    }

    pub(crate) const fn target(self) -> Option<u64> {
        self.target
    }

    pub(crate) const fn source(self) -> Option<u64> {
        self.source
    }

    pub(crate) fn allow_end(&mut self) {
        self.may_end = true;
    }

    pub(crate) fn end(&mut self) -> bool {
        let lifted = self.swap_active || self.may_end;
        self.swap_active = false;
        self.may_end = false;
        lifted
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_swap_active_for_test(&mut self, swap_active: bool) {
        self.swap_active = swap_active;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_may_end_for_test(&mut self, may_end: bool) {
        self.may_end = may_end;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_target_for_test(&mut self, target: Option<u64>) {
        crate::sim::game_entity::NameNote::fixture();
        self.target = target;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_source_for_test(&mut self, source: Option<u64>) {
        crate::sim::game_entity::NameNote::fixture();
        self.source = source;
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct DropCredit {
    #[serde(default)]
    being_manipulated: bool,
    #[serde(default)]
    manipulated_by: Option<u64>,
    #[serde(default)]
    warped_by_house: Option<crate::sim::intern::InternedId>,
}

impl DropCredit {

    pub(crate) const fn being_manipulated(self) -> bool {
        self.being_manipulated
    }

    pub(crate) const fn manipulated_by(self) -> Option<u64> {
        self.manipulated_by
    }

    pub(crate) const fn warped_by_house(self) -> Option<crate::sim::intern::InternedId> {
        self.warped_by_house
    }

    pub(crate) fn credit_warp(&mut self, house: crate::sim::intern::InternedId) {
        self.warped_by_house = Some(house);
    }

    pub(crate) fn land(&mut self) {
        self.being_manipulated = false;
    }

    pub(crate) fn forget(&mut self) {
        self.manipulated_by = None;
        self.warped_by_house = None;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_being_manipulated_for_test(&mut self, being_manipulated: bool) {
        self.being_manipulated = being_manipulated;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_manipulated_by_for_test(&mut self, manipulated_by: Option<u64>) {
        crate::sim::game_entity::NameNote::fixture();
        self.manipulated_by = manipulated_by;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_warped_by_house_for_test(
        &mut self,
        warped_by_house: Option<crate::sim::intern::InternedId>,
    ) {
        self.warped_by_house = warped_by_house;
    }
}

impl Simulation {

    pub(crate) fn locomotor_detonation(
        &mut self,
        owner: u64,
        target: LocomotorShotTarget,
        strength: i32,
        kind: LocomotorKind,
        jumpjet_override: &crate::rules::jumpjet_params::JumpjetOverride,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(firer) = self.substrate.entities.get(owner) else {
            return;
        };
        let object = match target {
            LocomotorShotTarget::Object(id) => Some(id),
            LocomotorShotTarget::Cell | LocomotorShotTarget::None => None,
        };
        let holds_target = match target {
            LocomotorShotTarget::Object(id) => firer.lift.target() == Some(id),
            LocomotorShotTarget::Cell => false,
            LocomotorShotTarget::None => firer.lift.target().is_none(),
        };
        if holds_target
            || firer.lift.source().is_some()
            || (firer.category().is_foot() && firer.lift.swap_active())
        {
            return;
        }
        let in_factory = object.is_some_and(|id| {
            unit_in_contact_war_factory(
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.interner,
                id,
                rules,
            )
        });
        if firer.lift.target().is_some() {
            self.release_locomotor(owner, false, rules, registry, effects);
        }
        let Some(victim_id) = object.filter(|_| !in_factory) else {
            return;
        };
        let frame = self.session.binary_frame();
        let Some(victim) = self.substrate.entities.get(victim_id) else {
            return;
        };
        let admitted = victim.category().is_foot()
            && crate::sim::world::entity_layer(
                victim,
                self.resolved_terrain.as_ref(),
                Some((rules, &self.interner)),
            ) == crate::sim::world::display_layers::DisplayLayer::GROUND
            && !crate::sim::superweapon::invulnerability::is_invulnerable(
                victim.invulnerability.as_ref(),
                frame,
            )
            && matches!(
                victim.category(),
                EntityCategory::Unit | EntityCategory::Aircraft
            )
            && !victim.lift.swap_active()
            && self
                .object_type(victim.type_ref(), rules)
                .is_some_and(|object| shot_strength_exceeds_size(strength, object.size));
        if admitted {
            self.imbue_locomotor(
                owner,
                victim_id,
                kind,
                jumpjet_override,
                rules,
                registry,
                effects,
            );
        }
    }

    pub(crate) fn imbue_locomotor(
        &mut self,
        firer: u64,
        target: u64,
        kind: LocomotorKind,
        jumpjet_override: &crate::rules::jumpjet_params::JumpjetOverride,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        if !self.substrate.entities.contains(target) {
            return;
        }
        crate::sim::spawn_manager::kill_all_spawns_with_context(
            self,
            target,
            UninitContext::new(rules).with_effects(effects),
        );
        let naval_eater = self
            .substrate
            .entities
            .get(target)
            .and_then(|entity| entity.parasite.eater())
            .filter(|&eater| {
                self.substrate.entities.get(eater).is_some_and(|eater| {
                    eater.parasite.class().is_some()
                        && self
                            .object_type(eater.type_ref(), rules)
                            .is_some_and(|object| object.naval)
                })
            });
        if let Some(eater) = naval_eater {
            self.parasite_exit_unit(eater, rules, effects);
        }
        let Some(entity) = self.substrate.entities.get(target) else {
            return;
        };
        let Some(object) = self.object_type(entity.type_ref(), rules) else {
            return;
        };
        let gatherer = object.resource_gatherer;
        let now = self.session.binary_frame();
        if gatherer
            && entity.lift.source().is_none()
            && entity
                .locomotor
                .as_ref()
                .is_some_and(|locomotor| locomotor.is_overridden())
        {
            if crate::sim::movement::locomotor_owner::piggyback_end_admitted(entity) {
                end_admitted_piggyback(
                    &self.substrate.occupancy,
                    &mut self.substrate.entities,
                    &self.interner,
                    &self.houses,
                    self.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    target,
                    rules,
                );
            } else {
                let answer = locomotor_stop_moving(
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
                    &self.trigger_runtime,
                    target,
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);
                if let Err(cause) = answer {
                    log::debug!("lifted gatherer {target} Stop_Moving: {cause}");
                }
                let _ = self
                    .substrate
                    .mission_assign_exact(target, MissionId::NONE, now);
                let _ = mission_queue_exact(
                    &self.substrate.occupancy,
                    &mut self.substrate.entities,
                    &self.interner,
                    &self.houses,
                    self.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    target,
                    MissionId::from_known(MissionType::Stop),
                    0,
                    now,
                    &LiveReadyInputProvider { rules },
                );
            }
            return;
        }
        locomotor_mark_all_occupation_bits(
            &mut self.substrate,
            &mut self.lifecycle_test_events,
            &self.path_grid,
            &self.resolved_terrain,
            target,
            false,
            rules.ares_form(),
        );
        let _ = force_track(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &mut self.substrate,
            &self.path_grid,
            &self.resolved_terrain,
            &self.shared_cell_dummy,
            self.overlay_grid.as_ref(),
            target,
            -1,
            DriveCoord { x: 0, y: 0, z: 0 },
            rules,
            registry,
        );
        self.apply_call_follow_ups(rules, effects);
        if let Some(entity) = self.substrate.entities.get(target) {
            let coords = crate::sim::movement::ground_pose::object_get_coords(
                entity,
                self.resolved_terrain.as_ref(),
            );
            Self::object_raw_receiver_at(
                &mut self.substrate,
                &self.path_grid,
                &self.resolved_terrain,
                target,
                coords,
                false,
                rules.ares_form(),
            );
        }
        if let Some(entity) = self.substrate.entities.get_mut(target) {
            entity.foot_occupation_enabled.resume();
        }
        self.reset_orders_to_guard(target, rules, effects);
        self.apply_call_follow_ups(rules, effects);
        if matches!(
            kind,
            LocomotorKind::Fly | LocomotorKind::Rocket | LocomotorKind::Hover
        ) {
            return;
        }
        if self
            .substrate
            .entities
            .get(firer)
            .is_some_and(|entity| entity.lift.target().is_some())
        {
            self.release_locomotor(firer, false, rules, registry, effects);
        }
        if self
            .substrate
            .entities
            .get(target)
            .is_some_and(|entity| entity.lift.target().is_some())
        {
            self.release_locomotor(target, true, rules, registry, effects);
        }

        let jumpjet_params = (kind == LocomotorKind::Jumpjet).then(|| {
            let mut params = object.jumpjet_params.clone();
            if rules.npatch_fixes() {
                params.speed = crate::util::fixed_math::SimFixed::saturating_from_num(object.speed);
            }
            jumpjet_override.apply_to(&mut params);
            params
        });
        let Some(entity) = self.substrate.entities.get_mut(target) else {
            return;
        };
        let installed = entity.locomotor.as_mut().is_some_and(|locomotor| {
            locomotor.begin_piggyback_linked(kind, object, now, jumpjet_params.as_ref())
        });
        if !installed {
            return;
        }

        let _ = entity.note_names();
        entity.lift.source = Some(firer);
        if let Some(firer) = self.substrate.entities.get_mut(firer) {
            let _ = firer.note_names();
            firer.lift.target = Some(target);
        }
        if let Err(error) = self.assign_destination_represented(
            target,
            Some(NavTargetRef::object(firer)),
            rules,
            effects,
        ) {
            log::debug!("lifted {target} destination: {error:?}");
        }

        object_deselect(
            &mut self.substrate.entities,
            &mut self.lifecycle_outputs,
            target,
        );
        leave_team(
            self.object_placement_scope_depth(),
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.session,
            &mut self.team_script_vm,
            &self.houses,
            &mut self.trigger_runtime,
            target,
            false,
        );
        self.apply_call_follow_ups(rules, effects);
        let Some(entity) = self.substrate.entities.get_mut(target) else {
            return;
        };
        entity.lift.swap_active = true;
        let building_contact = entity.seldom.radio_contacts.slot(0).is_some_and(|contact| {
            self.substrate
                .entities
                .get(contact)
                .is_some_and(|contact| contact.category() == EntityCategory::Structure)
        });
        if building_contact {
            crate::sim::radio::broadcast_object_message(
                &mut self.substrate,
                &self.interner,
                &self.house_alliances,
                &self.houses,
                &self.ares_tunnels,
                &self.terrain_objects,
                self.resolved_terrain.as_ref(),
                self.session.binary_frame(),
                &mut self.lifecycle_test_events,
                target,
                crate::sim::radio::RadioMessage::Break,
                rules,
            );
        }
        let _ = mission_queue_exact(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.interner,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            target,
            MissionId::from_known(MissionType::Guard),
            1,
            now,
            &LiveReadyInputProvider { rules },
        );
        let hunts = self.substrate.entities.get(target).is_some_and(|entity| {
            self.houses
                .get(&entity.owner())
                .is_some_and(|house| !house.is_human() && !gatherer && !house.multiplay_passive())
        });
        if hunts {
            let _ = mission_queue_exact(
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &self.interner,
                &self.houses,
                self.resolved_terrain.as_ref(),
                self.session.binary_frame(),
                target,
                MissionId::from_known(MissionType::Hunt),
                0,
                now,
                &LiveReadyInputProvider { rules },
            );
        }
    }

    pub(crate) fn release_locomotor(
        &mut self,
        firer: u64,
        clear_target: bool,
        rules: &RuleSet,
        _registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(firer_entity) = self.substrate.entities.get(firer) else {
            return;
        };
        let Some(held) = firer_entity.lift.target() else {
            return;
        };
        let firer_house = firer_entity.owner();
        let terrain = self.resolved_terrain.as_ref();
        let held_height = self.substrate.entities.get(held).and_then(|entity| {
            entity
                .category()
                .is_foot()
                .then(|| crate::sim::movement::air_movement::current_fly_height(entity, terrain))
        });
        if let Some(entity) = self.substrate.entities.get_mut(held) {
            entity.lift.source = None;
        }
        match held_height {
            Some(height) if height > 0 => {
                if let Some(entity) = self.substrate.entities.get_mut(held) {
                    entity.crash.raise();
                    entity.seldom.drop_credit.being_manipulated = true;

                    let _ = entity.note_names();
                    entity.seldom.drop_credit.manipulated_by = Some(firer);
                    entity.seldom.drop_credit.warped_by_house = Some(firer_house);
                }
                self.stun(held, UninitContext::new(rules).with_effects(effects));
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
                    held,
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);
            }
            Some(_) => {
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
                    held,
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);
                if let Some(entity) = self.substrate.entities.get_mut(held) {
                    entity.lift.may_end = true;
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
                    held,
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);
            }
            None => {}
        }
        if let Some(firer) = self.substrate.entities.get_mut(firer) {
            firer.lift.target = None;
        }
        if clear_target {
            let _ = self.assign_target_represented(firer, None, rules, effects);
        }
    }

    pub(crate) fn locomotor_link_pointer_expired(
        &mut self,
        listener: u64,
        expired: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(entity) = self.substrate.entities.get(listener) else {
            return;
        };
        let holds = entity.lift.target() == Some(expired);
        if entity.seldom.drop_credit.manipulated_by() == Some(expired) {
            self.substrate
                .entities
                .get_mut(listener)
                .expect("same listener")
                .seldom
                .drop_credit
                .manipulated_by = None;
        }
        if holds {
            self.release_locomotor(listener, true, rules, registry, effects);
            if let Some(held) = self
                .substrate
                .entities
                .get(listener)
                .and_then(|entity| entity.lift.target())
            {
                if let Some(held) = self.substrate.entities.get_mut(held) {
                    held.lift.source = None;
                }
                if let Some(entity) = self.substrate.entities.get_mut(listener) {
                    entity.lift.target = None;
                }
            }
        }
        let holder = self
            .substrate
            .entities
            .get(listener)
            .and_then(|entity| entity.lift.source())
            .filter(|&holder| holder == expired);
        if let Some(holder) = holder {
            self.release_locomotor(holder, true, rules, registry, effects);
            if let Some(holder) = self
                .substrate
                .entities
                .get(listener)
                .and_then(|entity| entity.lift.source())
            {
                if let Some(holder) = self.substrate.entities.get_mut(holder) {
                    holder.lift.target = None;
                }
                if let Some(entity) = self.substrate.entities.get_mut(listener) {
                    entity.lift.source = None;
                }
            }
        }
    }

    pub(crate) fn record_manipulated_kill(
        &mut self,
        victim: u64,
        dropped: u64,
        context: UninitContext<'_>,
    ) -> bool {
        let Some(entity) = self.substrate.entities.get(dropped) else {
            return false;
        };
        match (
            entity.seldom.drop_credit.manipulated_by(),
            entity.seldom.drop_credit.warped_by_house(),
        ) {
            (Some(killer), _) => {
                self.record_the_kill(
                    victim,
                    KillSource::Techno(Some(killer)),
                    KillCallback::Terminal,
                    context,
                );
                true
            }
            (None, Some(house)) => {
                self.record_the_kill(
                    victim,
                    KillSource::House(Some(house)),
                    KillCallback::Terminal,
                    context,
                );
                true
            }
            (None, None) => false,
        }
    }

    pub(crate) fn dropped_impact(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> DroppedImpact {
        let Some(entity) = self.substrate.entities.get(id) else {
            return DroppedImpact::default();
        };
        let coords = crate::sim::movement::ground_pose::object_get_coords(
            entity,
            self.resolved_terrain.as_ref(),
        );

        let (Ok(rx), Ok(ry)) = (u16::try_from(coords.x / 256), u16::try_from(coords.y / 256))
        else {
            return DroppedImpact::default();
        };
        let mut first = cell_objects(
            &self.substrate.occupancy,
            &self.terrain_objects,
            (rx, ry),
            MovementLayer::Ground,
        )
        .next();
        if first == Some(CellObjectMember::Entity(id)) {
            first = next_cell_object(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.terrain_objects,
                self.resolved_terrain.as_ref(),
                CellObjectMember::Entity(id),
            );
        }
        let Some(first) = first else {
            return DroppedImpact::default();
        };
        let category = match first {
            CellObjectMember::Entity(other) => self
                .substrate
                .entities
                .get(other)
                .map(|entity| entity.category()),
            CellObjectMember::Terrain(_) => None,
        };
        match category {
            Some(EntityCategory::Unit | EntityCategory::Structure) => DroppedImpact {
                crash: true,
                bridge_state_changed: false,
            },
            Some(EntityCategory::Infantry) => {
                self.dropped_crush(id, first, rules, effects);
                DroppedImpact::default()
            }
            _ => DroppedImpact {
                crash: false,
                bridge_state_changed: self
                    .dropped_crush_damage(id, first, rules, registry, effects),
            },
        }
    }

    fn dropped_crush(
        &mut self,
        id: u64,
        first: CellObjectMember,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let mut cursor = Some(first);
        while let Some(member) = cursor {
            let CellObjectMember::Entity(victim) = member else {
                break;
            };
            if victim == id {
                break;
            }
            cursor = next_cell_object(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.terrain_objects,
                self.resolved_terrain.as_ref(),
                member,
            );
            let Some(owner) = self.substrate.entities.get(id) else {
                return;
            };

            let location = crate::sim::movement::ground_pose::object_location(
                owner,
                self.resolved_terrain.as_ref(),
            );
            if let Some(entity) = self.substrate.entities.get(victim) {
                crate::sim::movement::bump_crush::emit_crush_kill_sounds_at(
                    entity,
                    location,
                    rules,
                    &mut self.interner,
                    &mut self.sound_events,
                );
            }

            let mut context = UninitContext::new(rules).with_effects(effects);
            if !self.record_manipulated_kill(victim, id, context.reborrow()) {
                self.record_the_kill(
                    victim,
                    KillSource::Techno(Some(id)),
                    KillCallback::Terminal,
                    context,
                );
            }
            self.apply_lifecycle_request(
                LifecycleRequest::Uninit {
                    stable_id: victim,
                    reason: UninitReason::Crush,
                },
                rules,
                effects,
            );
        }
    }

    fn dropped_crush_damage(
        &mut self,
        id: u64,
        target: CellObjectMember,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(owner) = self.substrate.entities.get(id) else {
            return false;
        };
        let (attacker, house) = match owner.seldom.drop_credit.manipulated_by() {
            Some(magnetron) => (magnetron, None),
            None => (id, owner.seldom.drop_credit.warped_by_house()),
        };
        let warhead = self.interner.intern(&rules.bridge_warheads.crush_name);
        let receiver = match target {
            CellObjectMember::Entity(other) => {
                let Some(health) = self
                    .substrate
                    .entities
                    .get(other)
                    .map(|entity| entity.health.current())
                else {
                    return false;
                };
                AreaDamageReceiver::Entity(EntityDamageEvent::direct_receiver(
                    other,
                    health,
                    0,
                    attacker,
                    house,
                    warhead,
                    ReceiverCallFlags {
                        ignore_defenses: true,
                        arg6: false,
                    },
                ))
            }
            CellObjectMember::Terrain(tree) => {
                let Some(tree) = self.terrain_objects.objects().get(&tree) else {
                    return false;
                };
                AreaDamageReceiver::Terrain(TerrainDamageEvent {
                    damage_writeback: None,
                    stable_id: tree.stable_id(),
                    rx: tree.cell().0,
                    ry: tree.cell().1,
                    damage: tree.health(),
                    distance_leptons: 0,
                    warhead_ref: warhead,
                    near_center_ic_isolation_eligible: false,
                })
            }
        };
        self.commit_noncombat_aoe_receivers(rules, registry, &[receiver], effects)
            .bridge_state_changed
    }

    pub(crate) fn dropped_sink(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        begin_living_ship_sinking(
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &mut self.interner,
            &self.session,
            &mut self.sound_events,
            &self.houses,
            id,
            crate::sim::world::LivingSinkTrigger::PostWarpValidation,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        let killer = self
            .substrate
            .entities
            .get(id)
            .and_then(|entity| entity.seldom.drop_credit.manipulated_by());
        self.free_slaves(id, killer, None, rules, registry, effects);
        self.record_manipulated_kill(id, id, UninitContext::new(rules).with_effects(effects));
    }
}

impl crate::sim::world::ObjectSubstrate {

    pub(crate) fn lifted_null_destination(&mut self, id: u64) {
        let Some(entity) = self.entities.get(id) else {
            return;
        };
        if !entity.lift.swap_active() {
            return;
        }
        let Some(holder) = entity.lift.source() else {
            return;
        };
        if let Some(holder) = self.entities.get_mut(holder) {
            holder.lift.target = None;
        }
        let entity = self.entities.get_mut(id).expect("same lifted object");
        entity.lift.source = None;
        entity.lift.may_end = true;
    }
}

#[cfg(all(test, tests_sim_h_o))]
#[path = "locomotor_lift_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_h_o))]
#[path = "locomotor_lift_native_tests.rs"]
mod native_tests;

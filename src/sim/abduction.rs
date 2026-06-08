use crate::rules::ruleset::RuleSet;
use crate::rules::weapon_type::WeaponType;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::assign_null_destination;
use crate::sim::team_script_vm::team_remove_member;
use crate::sim::temporal::temporal_clear_linked_list;
use crate::sim::world::{FrameEffects, Simulation, UninitContext};

impl Simulation {

    pub(crate) fn ares_conduct_abduction(
        &mut self,
        owner: u64,
        target: u64,
        weapon: &WeaponType,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let settings = &weapon.ares_abductor;
        if !settings.abductor
            || !ares_abduction_admits(
                &self.substrate.entities,
                &self.interner,
                &self.house_alliances,
                self.session.binary_frame(),
                owner,
                target,
                weapon,
                rules,
            )
        {
            return false;
        }
        let mut context = UninitContext::new(rules).with_effects(effects);
        let now = self.session.binary_frame();

        if let Some(entity) = self.substrate.entities.get_mut(target) {
            entity.navigation.stop_moving();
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
            target,
            rules,
        );
        self.apply_call_follow_ups(rules, context.effects());
        let _ = self.assign_target_represented(target, None, rules, context.effects());
        if let Some(entity) = self.substrate.entities.get_mut(target) {
            entity.set_archive_target(None);
        }
        let _ = mission_queue_exact(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.interner,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            target,
            MissionId::from_known(MissionType::Sleep),
            1,
            now,
            &LiveReadyInputProvider { rules },
        );
        if let Some(entity) = self.substrate.entities.get_mut(target) {
            entity.mission.clear_ai_counter();
            entity.gattling.set_stage(0);
        }

        if let Some(team) = self.team_script_vm.team_of(target) {
            team_remove_member(
                self.object_placement_scope_depth(),
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.session,
                &mut self.team_script_vm,
                &self.houses,
                &mut self.trigger_runtime,
                team,
                target,
                false,
            );
            self.apply_call_follow_ups(rules, context.effects());
        }
        if let Some(controller) = self
            .substrate
            .entities
            .get(target)
            .and_then(|entity| entity.seldom.mind_control.controller())
        {
            self.free_unit(controller, target, rules, registry, context.effects());
        }
        self.free_all_captures(target, rules, registry, context.effects());

        if let Some(head) = self
            .substrate
            .entities
            .get(target)
            .and_then(|entity| entity.temporal.chain_head())
        {
            temporal_clear_linked_list(&mut self.substrate, head, rules, context.effects());
            self.apply_call_follow_ups(rules, context.effects());
        }

        crate::sim::spawn_manager::kill_all_spawns_with_context(self, target, context.reborrow());
        self.free_slaves(
            target,
            Some(owner),
            None,
            rules,
            registry,
            context.effects(),
        );
        if let Some(anim) = settings.anim.as_deref()
            && let Some(entity) = self.substrate.entities.get(target)
        {

            let coord = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
            let world = crate::sim::anim_class::AnimWorldCoord {
                x: coord.x,
                y: coord.y,
                z: coord.z,
            };
            let (rx, ry, sub_x, sub_y, z) = world.to_cell_sub_z();
            let descriptor = crate::sim::components::AnimClassSpawnDescriptor {
                delay: 0,
                loop_count: 1,
                draw_flags: 0x600,
                z_adjust: 0,
                reverse: false,
                ..crate::sim::components::AnimClassSpawnDescriptor::new(
                    self.interner.intern(anim),
                    rx,
                    ry,
                    sub_x,
                    sub_y,
                    z,
                )
            };
            if let Err(error) = spawn_anim_at_world(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                rules,
                descriptor,
                world,
            ) {
                log::debug!("Abductor.Anim [{anim}] did not construct: {error}");
            }
        }

        self.planning_detach_actor(target);
        let owner_house = self
            .substrate
            .entities
            .get(owner)
            .map(|entity| entity.owner());
        let previous_owner = self
            .substrate
            .entities
            .get(target)
            .map(|entity| entity.owner());
        if settings.change_owner
            && let Some(owner_house) = owner_house
            && !ares_psionics_immune(&self.substrate.entities, &self.interner, target, rules)
        {
            self.change_owner_with_rules(target, owner_house, rules, registry, context.effects());
        }
        if self.techno_limbo_with_context(target, context.reborrow())
            != crate::sim::world::ConcealOutcome::Concealed
        {
            log::warn!("Abduction: Target unit {target} could not be removed.");
        }
        if let Some(entity) = self.substrate.entities.get_mut(target) {
            entity.on_bridge.store(false);
        }
        let rider = self.substrate.entities.get(owner).is_some_and(|carrier| {
            self.interner
                .object_type(carrier.type_ref(), rules)
                .is_some_and(|object| object.open_topped)
        }) && self.substrate.entities.get(target).is_some_and(|abductee| {
            owner_house.is_some_and(|house| {
                crate::sim::combat::combat_weapon::is_ally_by_object(
                    Some(&self.house_alliances),
                    &self.interner,
                    abductee.owner(),
                    house,
                )
            })
        });
        let size = self
            .substrate
            .entities
            .get(target)
            .and_then(|entity| self.interner.object_type(entity.type_ref(), rules))
            .map_or(1.0, |object| object.size);
        let boarded =
            self.ares_abduct_into_hold(target, owner, size, rider, true, context.reborrow());
        log::info!("ABDUCT {target} into {owner}: {boarded}");

        self.dispatch_object_tag_event(target, 72, Some(target), Some(owner), context.reborrow());
        let alive = |sim: &Self, id| {
            sim.substrate
                .entities
                .get(id)
                .is_some_and(|entity| entity.lifecycle.object_alive())
        };
        if alive(self, target) {
            self.dispatch_object_tag_event(target, 71, Some(target), None, context.reborrow());
        }
        self.dispatch_object_ares_event(
            owner,
            74,
            previous_owner.map(crate::sim::trigger_runtime::AresEventSource::House),
            context.reborrow(),
        );
        if alive(self, owner) {
            self.dispatch_object_tag_event(owner, 73, Some(owner), None, context);
        }
        true
    }
}

fn ares_abduction_admits(
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    binary_frame: u32,
    owner: u64,
    target: u64,
    weapon: &WeaponType,
    rules: &RuleSet,
) -> bool {
    let (Some(carrier), Some(victim)) = (entities.get(owner), entities.get(target)) else {
        return false;
    };
    if !victim.category().is_foot() {
        return false;
    }
    let (Some(carrier_type), Some(victim_type)) = (
        interner.object_type(carrier.type_ref(), rules),
        interner.object_type(victim.type_ref(), rules),
    ) else {
        return false;
    };
    if victim_type.ares_immune_to_abduction {
        return false;
    }

    if let Some(warhead) = weapon.warhead.as_deref().and_then(|id| rules.warhead(id)) {
        let source = carrier.owner();
        let allied = crate::sim::combat::combat_weapon::is_ally_by_object(
            Some(alliances),
            interner,
            source,
            victim.owner(),
        );
        let defaults = crate::rules::ares_warhead::AresWarheadRules::default();
        if !warhead.ares_rules().unwrap_or(&defaults).can_affect_house(
            true,
            source == victim.owner(),
            allied,
            warhead.affects_allies,
        ) {
            return false;
        }
    }

    if crate::sim::superweapon::invulnerability::is_invulnerable(
        victim.invulnerability.as_ref(),
        binary_frame,
    ) {
        return false;
    }

    let ratio = f64::from(victim.health.current()) / f64::from(victim_type.strength);
    if f64::from_bits(weapon.ares_abductor.abduct_below_percent.bits()) < ratio {
        return false;
    }
    let max_health = weapon.ares_abductor.max_health;
    if max_health > 0 && max_health < victim.health.current() {
        return false;
    }

    if victim_type.size > carrier_type.size_limit {
        return false;
    }
    let (count, total) = carrier
        .passenger_role()
        .cargo()
        .map_or((0, 0), |cargo| (cargo.count(), cargo.total_size()));
    if carrier_type.ares_passengers_by_size {
        victim_type.size <= f64::from(carrier_type.passengers - total)
    } else {
        (count as i32) < carrier_type.passengers
    }
}

fn ares_psionics_immune(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return true;
    };
    interner
        .object_type(entity.type_ref(), rules)
        .is_none_or(|object| {
            object.immune_to_psionics
                    || object
                        .promotion_abilities()
                        .is_some_and(|abilities| abilities.psionics_immune(entity.veterancy.raw()))
        })
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "abduction_tests.rs"]
mod tests;

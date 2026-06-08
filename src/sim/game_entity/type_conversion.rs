use super::GameEntity;
use crate::map::entities::EntityCategory;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::DeliveryType;
use crate::sim::components::DriveCoord;
use crate::sim::conversion_health::ConversionHealth;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::attach_effect::reset_self_attach_effect_for_type_change;
use crate::sim::house_tracking::HouseTracking;
use crate::sim::intern::StringInterner;
use crate::sim::movement::jumpjet_movement::jumpjet_move_to;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::movement::{FacingClass, ground_pose};
use crate::sim::temporal::temporal_clear_linked_list;
use crate::sim::world::entity_object_type;
use crate::sim::world::house_added_to_game;
use crate::sim::world::{FrameEffects, Simulation, UninitContext};

pub(in crate::sim) struct LiveTypeStore(());

impl Simulation {

    pub(crate) fn update_ares_surface_conversion(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(actor) = self.substrate.entities.get(id) else {
            return;
        };
        let Some(source) = entity_object_type(&self.interner, actor, rules) else {
            return;
        };
        if source.surface_conversion(true).is_none() && source.surface_conversion(false).is_none() {
            return;
        }
        let water = if actor.on_bridge() {
            false
        } else {
            let Some(terrain) = self.resolved_terrain.as_ref() else {

                return;
            };
            let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
            let location = ground_pose::object_location(actor, Some(terrain));
            let cell = ground_pose::query_object_cell(&cells, location);
            matches!(cells.land_type(cell), 2 | 6)
        };
        let Some(target) = source.surface_conversion(water) else {
            return;
        };
        let Some(destination) = rules.object_in_category(target.category, &target.id) else {
            return;
        };
        if std::ptr::eq(source, destination) {
            return;
        }
        let target = target.clone();
        self.convert_techno_type(id, &target, rules, effects);
    }
}

pub(crate) fn store_techno_type(
    entities: &mut EntityStore,
    interner: &mut StringInterner,
    id: u64,
    destination: &ObjectType,
    rules: &RuleSet,
) {
    replace_live_type(entities, interner, id, destination, rules);
}

fn replace_live_type<'w>(
    entities: &'w mut EntityStore,
    interner: &'w mut StringInterner,
    id: u64,
    destination: &ObjectType,
    rules: &RuleSet,
) -> Option<&'w mut GameEntity> {
    let new_type = interner.intern(&destination.id);

    entities.note_look(id);
    let actor = entities.get_mut(id)?;
    actor.type_ref = new_type;
    actor.is_voxel = GameEntity::object_uses_voxel(&destination.id, destination, rules);
    actor.refresh_after_type_store(LiveTypeStore(()), destination, rules);
    if let Some(locomotor) = actor.locomotor.as_mut() {
        locomotor.rebind_type_caches(destination);
    }
    Some(actor)
}

impl Simulation {
    pub(crate) fn convert_techno_type(
        &mut self,
        id: u64,
        target: &DeliveryType,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(actor) = self.substrate.entities.get(id) else {
            return false;
        };

        if !matches!(
            actor.category(),
            EntityCategory::Infantry | EntityCategory::Unit | EntityCategory::Aircraft
        ) || ObjectCategory::from(actor.category()) != target.category
        {
            return false;
        }
        let Some(destination) = rules.object_in_category(target.category, &target.id) else {
            return false;
        };
        let old_type = actor.type_ref();
        let Some(source) = entity_object_type(&self.interner, actor, rules) else {
            return false;
        };
        let old_locomotor = source.locomotor;
        if actor.temporal.is_warping_someone() {
            temporal_clear_linked_list(&mut self.substrate, id, rules, effects);
            self.apply_call_follow_ups(rules, effects);
        }
        if self
            .substrate
            .entities
            .get(id)
            .is_some_and(|actor| !actor.lifecycle.in_limbo())
        {
            self.house_removed_from_game(id, rules, effects);
        }
        HouseTracking::unregister_object(&mut self.substrate, &mut self.houses, id);

        let Some(actor) = self.substrate.entities.get(id) else {
            return false;
        };
        let health = ConversionHealth::capture_in_place(actor, source, destination);
        replace_live_type(
            &mut self.substrate.entities,
            &mut self.interner,
            id,
            destination,
            rules,
        )
        .expect("retained conversion actor");

        self.substrate.change_miner_type(id, destination);
        let actor = self
            .substrate
            .entities
            .get_mut(id)
            .expect("retained conversion actor");
        health.apply(actor);
        HouseTracking::register_object(&mut self.substrate, &mut self.houses, id);
        if self
            .substrate
            .entities
            .get(id)
            .is_some_and(|actor| !actor.lifecycle.in_limbo())
        {
            house_added_to_game(
                &mut self.substrate.entities,
                &self.interner,
                &mut self.houses,
                &mut self.power_states,
                id,
                rules,
            );
        }
        if let Some(owner) = self.substrate.entities.owner_of(id)
            && let Some(house) = self.houses.get_mut(&owner)
        {
            house.request_tech_recheck();
        }

        reset_self_attach_effect_for_type_change(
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
            old_type,
            rules,
        );
        if let Some(actor) = self.substrate.entities.get_mut(id) {
            actor.recompute_ares_attached_stats(rules, &self.interner);
        }
        self.destroy_spotlight_for_parent(id, UninitContext::new(rules).with_effects(effects));
        self.construct_spotlight(id, rules);
        let frame = self.session.binary_frame();

        let Some(actor) = self.substrate.entities.get_mut(id) else {
            return false;
        };
        actor.body_facing.set_rot(destination.turret_rot);
        if let Some(ammo) = actor.ammo_mut() {
            ammo.change_type_capacity(destination.ammo);
        }

        if GameEntity::type_has_secondary_facing(destination, actor.category()) {
            let seed = actor.body_facing.destination();
            actor
                .barrel_facing
                .get_or_insert_with(|| FacingClass::new(seed, 0))
                .set_rot(destination.secondary_turn_rate());
        } else {
            actor.barrel_facing = None;
        }
        if let Some(locomotor) = actor.locomotor.as_mut() {
            locomotor.change_type_binding(old_locomotor, destination, frame);
        } else {

            actor.locomotor = Some(LocomotorState::from_object_type(destination, frame));
        }
        let coords = ground_pose::object_get_coords(actor, self.resolved_terrain.as_ref());
        if destination.balloon_hover
            && destination.deploy_to_land
            && destination.locomotor == LocomotorKind::Jumpjet
            && old_locomotor != LocomotorKind::Jumpjet
        {
            jumpjet_move_to(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &mut self.substrate,
                &self.interner,
                &self.terrain_objects,
                &mut self.scenario_rng,
                &self.houses,
                self.zone_grid.as_ref(),
                &self.path_grid,
                &self.resolved_terrain,
                self.overlay_grid.as_ref(),
                self.session.binary_frame(),
                id,
                DriveCoord {
                    x: coords.x,
                    y: coords.y,
                    z: coords.z,
                },
                rules,
            );
        }
        true
    }
}

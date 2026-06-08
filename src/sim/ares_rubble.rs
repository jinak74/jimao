use crate::map::entities::EntityCategory;
use crate::rules::ares_building_type::RubbleSwitch;
use crate::rules::object_type::ObjectCategory;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::building_art::clear_all_building_anim_slots;
use crate::sim::combat::destruction_effects::DeathAnimSpawn;
use crate::sim::combat::destruction_effects::admit_death_anim;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::CellObjectMember;
use crate::sim::world::house_kind;
use crate::sim::world::native_cell_content;
use crate::sim::world::techno_select;
use crate::sim::world::{
    ConcealOutcome, FrameEffects, PlacementEvidence, Simulation, UninitContext,
};

impl Simulation {

    pub(crate) fn ares_switch_rubble(
        &mut self,
        building_id: u64,
        switch: &RubbleSwitch,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Option<u64> {
        let building = self.substrate.entities.get(building_id)?;
        let owner = building.owner();
        let (rx, ry, z) = (
            building.position.rx(),
            building.position.ry(),
            building.position.z(),
        );
        let location = crate::sim::movement::ground_pose::position_world_coord(&building.position);
        let coords = crate::sim::movement::ground_pose::object_get_coords(
            building,
            self.resolved_terrain.as_ref(),
        );

        let facing = building.body_facing_dir(self.session.binary_frame());
        let context = UninitContext::new(rules).with_effects(effects);
        let _ = self.techno_limbo_with_context(building_id, context);
        clear_all_building_anim_slots(
            &mut self.substrate,
            &mut self.terrain_objects,
            &mut self.fog,
            &mut self.sound_events,
            &mut self.projectiles,
            &mut self.waves,
            &mut self.expiry_listeners,
            self.smudge_grid.as_ref(),
            &mut self.alpha_shapes,
            building_id,
        );

        let mut new = None;
        if !switch.remove {
            let random_house = (switch.owner == crate::rules::ares_warhead::HouseSelector::Random)
                .then(|| {
                    let order = self.houses.order();
                    let last = order.len() as i32 - 1;
                    let index = self.scenario_rng.next_range_i32_inclusive(0, last);
                    order.get(index as usize).copied()
                })
                .flatten();

            let house = house_kind(
                &self.interner,
                &self.houses,
                switch.owner,
                Some(owner),
                None,
                None,
                None,
                rules,
                random_house,
            );
            let object = switch
                .building_type
                .as_deref()
                .and_then(|name| rules.object_in_category(ObjectCategory::Building, name));
            if let (Some(house), Some(object)) = (house, object) {
                new = self.construct_resolved_object_limbo_at_height(
                    object, house, rx, ry, facing, z, rules, effects,
                );
            }
            if let (Some(new_id), Some(object)) = (new, object) {
                let full = object.strength;
                let strength = switch.strength;
                if let Some(entity) = self.substrate.entities.get_mut(new_id) {
                    if (-100..=-1).contains(&strength) {

                        entity
                            .health
                            .set((strength.wrapping_neg().wrapping_mul(full) / 100).max(1));
                    } else if strength > 0 {
                        entity.health.set(strength.min(full));
                    }
                }
                let _ = self.with_object_placement_scope(|sim| {
                    sim.reveal_constructed_object_at_coord_with_overlay_context(
                        new_id,
                        location,
                        facing,
                        PlacementEvidence::EvaluateMark,
                        rules,
                        registry,
                        effects,
                    )
                });
            }
        }
        if let Some(anim) = switch.anim.as_deref() {
            let type_id = self.interner.intern(anim);
            let _ = admit_death_anim(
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
                &mut self.houses,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                rules,
                type_id,
                DeathAnimSpawn::at(
                    crate::sim::anim_class::AnimWorldCoord {
                        x: coords.x,
                        y: coords.y,
                        z: coords.z,
                    },
                    0,
                ),
            );
        }
        new
    }

    pub(crate) fn ares_destroy_into_rubble(
        &mut self,
        building_id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(switch) =
            rubble_destroyed_switch(&self.substrate.entities, &self.interner, building_id, rules)
        else {
            return;
        };
        let _ = self.ares_switch_rubble(building_id, &switch, rules, registry, effects);
    }

    pub(crate) fn ares_kick_out_of_rubble(
        &mut self,
        building_id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        if rubble_destroyed_switch(&self.substrate.entities, &self.interner, building_id, rules)
            .is_none()
        {
            return;
        }
        let Some(building) = self.substrate.entities.get(building_id) else {
            return;
        };
        let Some(object) = self.object_type(building.type_ref(), rules) else {
            return;
        };
        let origin = (building.position.rx(), building.position.ry());
        let mut context = UninitContext::new(rules).with_effects(effects);
        let mut removed = Vec::new();
        for cell in
            crate::sim::crew_survival::foundation_cells(origin.0, origin.1, &object.foundation)
        {
            let feet: Vec<u64> = native_cell_content(
                &self.substrate.occupancy,
                &self.terrain_objects,
                self.resolved_terrain.as_ref(),
                cell,
            )
            .filter_map(|member| match member {
                CellObjectMember::Entity(id) => Some(id),
                CellObjectMember::Terrain(_) => None,
            })
            .filter(|&id| {
                self.substrate.entities.get(id).is_some_and(|entity| {
                    matches!(
                        entity.category(),
                        EntityCategory::Infantry | EntityCategory::Unit | EntityCategory::Aircraft
                    )
                })
            })
            .collect();
            for foot in feet {
                let selected = self
                    .substrate
                    .entities
                    .get(foot)
                    .is_some_and(|entity| entity.seldom.selection.is_selected());
                if self.techno_limbo_with_context(foot, context.reborrow())
                    == ConcealOutcome::Concealed
                {
                    removed.push((foot, selected));
                }
            }
        }
        let exit_cell = (origin.0 as i16, origin.1 as i16);
        for (foot, selected) in removed {
            let exit = crate::sim::production::exit_produced_object(
                self,
                rules,
                building_id,
                foot,
                exit_cell,
                registry,
                context.effects(),
            );
            if exit == crate::sim::ai_base_building::BuildingExit::Placed {
                if selected {
                    techno_select(
                        &mut self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &self.interner,
                        &self.session,
                        &self.fog,
                        &self.house_alliances,
                        &mut self.lifecycle_outputs,
                        &self.houses,
                        foot,
                        context.reborrow(),
                    );
                    self.apply_call_follow_ups(context.rules(), context.effects());
                }
            } else {
                self.uninit_with_context(foot, context.reborrow());
            }
        }
    }

    pub(crate) fn ares_engineer_rebuilds_rubble(
        &mut self,
        engineer_id: u64,
        building_id: u64,
        switch: &RubbleSwitch,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let new = self.ares_switch_rubble(building_id, switch, rules, registry, effects);
        let mut context = UninitContext::new(rules).with_effects(effects);
        self.uninit_with_context(building_id, context.reborrow());
        let Some(new) = new else {
            return false;
        };
        let selected = self
            .substrate
            .entities
            .get(engineer_id)
            .is_some_and(|entity| entity.seldom.selection.is_selected());
        let _ = self.techno_limbo_with_context(engineer_id, context.reborrow());

        let Some(cell) = self
            .substrate
            .entities
            .get(engineer_id)
            .map(|entity| (entity.position.rx() as i16, entity.position.ry() as i16))
        else {
            return true;
        };

        let _ = crate::sim::production::exit_produced_object(
            self,
            rules,
            new,
            engineer_id,
            cell,
            registry,
            context.effects(),
        );
        if selected {
            techno_select(
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                &self.session,
                &self.fog,
                &self.house_alliances,
                &mut self.lifecycle_outputs,
                &self.houses,
                engineer_id,
                context.reborrow(),
            );
            self.apply_call_follow_ups(context.rules(), context.effects());
        }
        true
    }
}

fn rubble_destroyed_switch(
    entities: &EntityStore,
    interner: &StringInterner,
    building_id: u64,
    rules: &RuleSet,
) -> Option<RubbleSwitch> {
    let building = entities.get(building_id)?;
    if building.category() != EntityCategory::Structure {
        return None;
    }
    let switch = &interner
        .object_type(building.type_ref(), rules)?
        .building_type_ext()
        .rubble_destroyed;
    switch.applies().then(|| switch.clone())
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "ares_rubble_tests.rs"]
mod tests;

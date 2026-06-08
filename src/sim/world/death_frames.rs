use crate::map::entities::EntityCategory;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::shp_vehicle_sequence::UnitShpReadState;

use super::{FrameEffects, Simulation, UninitContext};
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::movement::foot_mark::foot_mark_remove;

fn unit_death_art(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> Option<UnitShpReadState> {
    let entity = entities.get(id)?;
    if entity.category() != EntityCategory::Unit {
        return None;
    }
    let object = interner.object_type(entity.type_ref(), rules)?;
    rules.unit_shp_read_state(&object.id).copied()
}

pub(crate) fn defer_unit_death(
    entities: &mut EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> Option<bool> {
    if unit_death_art(&*entities, interner, id, rules)?.death_frames() <= 0 {
        return None;
    }
    let entity = entities.get_mut(id)?;
    let started = entity.unit_death_counter.start();
    entity.health.set(1);
    entity.lifecycle.restore_alive();
    Some(started)
}

impl Simulation {

    pub(crate) fn unit_death_count(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        if !self
            .substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.unit_death_counter.running())
        {
            return false;
        }
        let max = unit_death_art(&self.substrate.entities, &self.interner, id, rules)
            .unwrap_or_default()
            .max_death_counter();
        let ended = self
            .substrate
            .entities
            .get_mut(id)
            .is_some_and(|entity| entity.unit_death_counter.advance(max));
        if !ended {
            return false;
        }
        self.unit_death_explosion(rules, id, &mut Vec::new(), registry, effects);
        foot_mark_remove(
            self.playfield_bounds(),
            &mut self.substrate,
            &self.interner,
            &mut self.lifecycle_test_events,
            &mut self.zone_grid,
            &mut self.path_grid,
            &self.structure_navigation_cells,
            &mut self.resolved_terrain,
            &mut self.overlay_grid,
            id,
            rules,
            registry,
        );
        self.uninit_with_context(id, UninitContext::new(rules).with_effects(effects));
        true
    }
}

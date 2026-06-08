use super::object::{AnimViewerHidden, anim_owner_world_coords};
use super::{AnimId, AnimObject, AnimWorldCoord, anim_world_coords, is_local_anim_id};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::art_data::AnimTypeRuntimeConfig;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::AnimStore;
use crate::sim::building_art::building_anim_pointer_expired;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_fire::terrain_finish_fire_death;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::timer::CdTimer;
use crate::sim::vision::FogState;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::conceal_anim;
use crate::sim::world::delete_anim_alpha_shape;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::notify_anim_pointer_expired;
use crate::sim::world::{SimSoundEvent, Simulation};

pub(crate) fn destroy_anim(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    id: AnimId,
    rules: &RuleSet,
) {
    destroy_anim_with_context(
        object_placement_scope_depth,
        substrate,
        interner,
        building_upgrade_art_names,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        fog,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        expiry_listeners,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        power_states,
        alpha_shapes,
        id,
        rules,
    );
}

impl Simulation {

    pub(crate) fn destroy_anim_with_context(&mut self, id: AnimId, rules: &RuleSet) {
        destroy_anim_with_context(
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
            rules,
        )
    }
}

pub(crate) fn destroy_anim_with_context(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    id: AnimId,
    rules: &RuleSet,
) {
    if substrate.pending_delete.contains_object(&id) || substrate.anims.local_delete_queued(id) {
        return;
    }

    let Some(world) = anim_absolute_coord(
        &substrate.entities,
        &substrate.anims,
        resolved_terrain.as_ref(),
        id,
    ) else {
        return;
    };
    let Some(stop_sound) = substrate
        .anims
        .get(id)
        .map(|anim| (!anim.no_effects()).then_some(anim.stop_sound_id).flatten())
    else {
        return;
    };

    detach_anim_from_owner(
        &mut *substrate,
        &*interner,
        &mut *terrain_objects,
        resolved_terrain.as_ref(),
        id,
        rules,
    );
    if let Some(anim) = substrate.anims.get_mut(id) {
        anim.start_sound_active = false;
    }

    sounds.emit(SimSoundEvent::ObjectSoundReleased { owner: id });
    if let Some(stop_sound_id) = stop_sound {

        sounds.emit(SimSoundEvent::AnimationStopped {
            anim_id: id,
            stop_sound_id: Some(stop_sound_id),
            world,
        });
    }

    notify_anim_pointer_expired(
        &mut *substrate,
        &mut *projectiles,
        &mut *expiry_listeners,
        &mut *alpha_shapes,
        id,
    );
    substrate.clear_damage_fire_anim_reference(id);
    building_anim_pointer_expired(
        object_placement_scope_depth,
        substrate,
        interner,
        building_upgrade_art_names,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        fog,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        expiry_listeners,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        power_states,
        alpha_shapes,
        id,
        rules,
    );

    notify_anim_pointer_expired(
        &mut *substrate,
        &mut *projectiles,
        &mut *expiry_listeners,
        &mut *alpha_shapes,
        id,
    );
    building_anim_pointer_expired(
        object_placement_scope_depth,
        substrate,
        interner,
        building_upgrade_art_names,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        fog,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        expiry_listeners,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        power_states,
        alpha_shapes,
        id,
        rules,
    );
    conceal_anim(
        &mut *substrate,
        &mut *terrain_objects,
        &mut *projectiles,
        &mut *waves,
        smudge_grid_slot.as_ref(),
        id,
    );

    if is_local_anim_id(id) {
        substrate.anims.queue_local_delete(id);
    } else {
        substrate.pending_delete.queue_object(id);
    }
}

pub(crate) fn scalar_delete_anim(
    substrate: &mut ObjectSubstrate,
    terrain_objects: &mut TerrainObjectStore,
    fog: &mut FogState,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    expiry_listeners: &mut ExpiryListeners,
    smudge_grid: Option<&SmudgeGrid>,
    alpha_shapes: &mut AlphaShapes,
    id: AnimId,
) {

    let sound_active = substrate
        .anims
        .get(id)
        .is_some_and(|anim| anim.start_sound_active);
    notify_anim_pointer_expired(
        &mut *substrate,
        &mut *projectiles,
        &mut *expiry_listeners,
        &mut *alpha_shapes,
        id,
    );
    substrate.clear_damage_fire_anim_reference(id);
    substrate.release_last_anim_owner_flag(id);
    substrate.release_anim_owner_reference(id);
    substrate.clear_building_anim_reference(id);
    if sound_active {
        sounds.emit(SimSoundEvent::ObjectSoundReleased { owner: id });
    }
    conceal_anim(
        &mut *substrate,
        &mut *terrain_objects,
        &mut *projectiles,
        &mut *waves,
        smudge_grid,
        id,
    );
    substrate.pending_delete.remove_object(id);

    fog.forget_fogged_live_object(id);
    delete_anim_alpha_shape(&mut *alpha_shapes, id);
    substrate.anims.remove(id);
}

pub(crate) fn set_anim_owner_object(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: AnimId,
    new_owner: Option<u64>,
    rules: &RuleSet,
) -> bool {
    let Some(anim) = substrate.anims.get(id) else {
        return false;
    };
    let marked = anim.display.marked_on_map;

    let owner_terrain = anim.owner_terrain;
    if let Some(terrain) = owner_terrain {
        if marked {
            substrate.display.remove(id);
        }
        let last = !substrate.anims.another_owned_by_terrain(id, terrain);
        if last {
            terrain_finish_fire_death(terrain_objects, terrain);
        }
        substrate.anims.set_owner_terrain(id, None);
        if marked {
            submit_anim_display(substrate, interner, id, rules);
        }
    }
    let Some(anim) = substrate.anims.get(id) else {
        return false;
    };
    if anim.owner_entity.is_some() {
        if marked {
            substrate.display.remove(id);
        }
        substrate.release_last_anim_owner_flag(id);
        let absolute =
            anim_absolute_coord(&substrate.entities, &substrate.anims, resolved_terrain, id)
                .expect("live Anim");
        substrate.anims.set_owner_entity(id, None);
        let anim = substrate.anims.get_mut(id).expect("live Anim");
        anim.world_coord = absolute;
        if marked {
            submit_anim_display(substrate, interner, id, rules);
        }
    }
    if let Some(owner_id) = new_owner {
        let Some(owner_coord) = anim_owner_coords(
            &substrate.entities,
            &*terrain_objects,
            resolved_terrain,
            owner_id,
        ) else {
            return false;
        };
        if !substrate.entities.contains(owner_id) {

            substrate.display.remove(id);
            substrate.anims.set_owner_terrain(id, Some(owner_id));
            submit_anim_display(substrate, interner, id, rules);
            return true;
        }
        substrate.display.remove(id);

        if !substrate
            .anims
            .get(id)
            .is_some_and(AnimObject::is_presentation)
        {
            substrate
                .entities
                .get_mut(owner_id)
                .expect("the resolved Anim owner remains stored")
                .set_attached_anim_flag(true);
        }
        let anim = substrate.anims.get_mut(id).expect("live Anim");
        anim.world_coord = AnimWorldCoord {
            x: anim.world_coord.x.wrapping_sub(owner_coord.x),
            y: anim.world_coord.y.wrapping_sub(owner_coord.y),
            z: anim.world_coord.z.wrapping_sub(owner_coord.z),
        };
        substrate.anims.set_owner_entity(id, Some(owner_id));
        submit_anim_display(substrate, interner, id, rules);
    }
    true
}

pub(crate) fn submit_anim_display(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    id: AnimId,
    rules: &RuleSet,
) {

    if substrate
        .anims
        .get(id)
        .is_some_and(AnimObject::is_presentation)
    {
        let layer = anim_display_layer(&substrate.anims, interner, id, rules);
        let order = substrate.display.unshared_order();
        if let Some(anim) = substrate.anims.get_mut(id) {
            anim.presentation = Some(layer);
            anim.presentation_order = order;
        }
        return;
    }
    if let Some(layer) = anim_display_layer(&substrate.anims, interner, id, rules) {
        Simulation::submit_object_display(&mut *substrate, id, layer);
    } else {
        substrate.display.remove(id);
    }
}

impl Simulation {
    #[cfg(test)]
    pub(crate) fn anim_display_layer(
        &self,
        id: AnimId,
        rules: &RuleSet,
    ) -> Option<crate::sim::world::display_layers::DisplayLayer> {
        anim_display_layer(&self.substrate.anims, &self.interner, id, rules)
    }
}

pub(crate) fn anim_display_layer(
    anims: &AnimStore,
    interner: &StringInterner,
    id: AnimId,
    rules: &RuleSet,
) -> Option<crate::sim::world::display_layers::DisplayLayer> {
    use crate::rules::art_data::AnimLayer;
    use crate::sim::world::display_layers::DisplayLayer;
    let anim = anims.get(id)?;
    let attached = anim.owner_entity.is_some() || anim.owner_terrain.is_some();
    if attached {
        return Some(DisplayLayer::GROUND);
    }
    let config = interner.anim_type_config(anim.type_id, rules);
    match config.map(|config| config.layer) {
        None => Some(DisplayLayer::AIR),
        Some(AnimLayer::Ground) => Some(DisplayLayer::GROUND),
        Some(AnimLayer::Top) => Some(DisplayLayer::TOP),
        Some(AnimLayer::Other(index)) => {
            u8::try_from(index).ok().and_then(DisplayLayer::from_index)
        }
    }
}

impl Simulation {

    pub fn anim_absolute_coord(&self, id: AnimId) -> Option<AnimWorldCoord> {
        anim_absolute_coord(
            &self.substrate.entities,
            &self.substrate.anims,
            self.resolved_terrain.as_ref(),
            id,
        )
    }
}

pub fn anim_absolute_coord(
    entities: &EntityStore,
    anims: &AnimStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: AnimId,
) -> Option<AnimWorldCoord> {
    Some(anim_world_coords(anims.get(id)?, entities, terrain))
}

pub(super) fn intern_presentation_chain<'r>(
    interner: &mut StringInterner,
    rules: &'r RuleSet,
    config: &'r AnimTypeRuntimeConfig,
) {

    let children = |config: &'r AnimTypeRuntimeConfig| {
        [
            config.next.as_deref(),
            config.trailer_anim.as_deref(),
            config.expire_anim.as_deref(),
            config.bounce_anim.as_deref(),
        ]
        .into_iter()
        .flatten()
    };

    let mut pending: Vec<&str> = children(config).collect();
    let mut seen: Vec<&str> = Vec::new();
    while let Some(name) = pending.pop() {
        if seen.contains(&name) {
            continue;
        }
        interner.intern(name);
        if let Some(child) = rules.art().anim_runtime_config(name) {
            if let Some(sound) = child.stop_sound.as_deref() {
                interner.intern(sound);
            }
            pending.extend(children(child));
        }
        seen.push(name);
    }
}

pub(crate) fn presentation_anim_orphaned(
    entities: &EntityStore,
    anims: &AnimStore,
    id: AnimId,
) -> bool {
    anims
        .get(id)
        .filter(|anim| anim.is_presentation())
        .and_then(|anim| anim.owner_entity)
        .is_some_and(|owner| {
            entities
                .get(owner)
                .is_none_or(|entity| !entity.lifecycle.object_alive())
        })
}

impl Simulation {

    pub fn presentation_anims(
        &self,
    ) -> impl Iterator<Item = (AnimId, crate::sim::world::display_layers::DisplayLayer)> + '_ {
        presentation_anims(&self.substrate.anims)
    }
}

pub fn presentation_anims(
    anims: &AnimStore,
) -> impl Iterator<Item = (AnimId, crate::sim::world::display_layers::DisplayLayer)> + '_ {
    anims
        .presentation_iter()
        .filter(|(id, _)| !anims.local_delete_queued(**id))
        .filter_map(|(&id, anim)| Some((id, anim.presentation_layer()?)))
}

impl Simulation {

    pub fn anim_absolute_coords(&self) -> impl Iterator<Item = (AnimId, AnimWorldCoord)> + '_ {
        anim_absolute_coords(
            &self.substrate.entities,
            &self.substrate.anims,
            self.resolved_terrain.as_ref(),
        )
    }
}

pub fn anim_absolute_coords<'w>(
    entities: &'w EntityStore,
    anim_store: &'w AnimStore,
    resolved_terrain: Option<&'w ResolvedTerrainGrid>,
) -> impl Iterator<Item = (AnimId, AnimWorldCoord)> + 'w {
    let terrain = resolved_terrain;
    let anims = anim_store;
    anims
        .iter()
        .chain(anims.local_iter())
        .map(move |(&id, anim)| (id, anim_world_coords(anim, entities, terrain)))
}

pub(crate) fn anim_owner_coords(
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    owner_id: u64,
) -> Option<AnimWorldCoord> {

    if !entities.contains(owner_id) {
        let centre = terrain_objects.get(owner_id)?.world_coord();
        return Some(AnimWorldCoord {
            x: centre.x,
            y: centre.y,
            z: centre.z,
        });
    }
    Some(anim_owner_world_coords(entities.get(owner_id)?, terrain))
}

pub(crate) fn detach_anim_from_owner(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: AnimId,
    rules: &RuleSet,
) -> Option<u64> {

    if let Some(terrain) = substrate.anims.owner_terrain(id) {
        set_anim_owner_object(
            substrate,
            interner,
            terrain_objects,
            resolved_terrain,
            id,
            None,
            rules,
        );
        return Some(terrain);
    }
    let owner = substrate.anims.get(id)?.owner_entity?;
    if let Some(entity) = substrate.entities.get_mut(owner) {
        entity.attached_anim_expired(id);
    }
    set_anim_owner_object(
        substrate,
        interner,
        terrain_objects,
        resolved_terrain,
        id,
        None,
        rules,
    );
    Some(owner)
}

impl Simulation {

    pub(crate) fn anim_pointer_expired(
        &mut self,
        id: AnimId,
        expired_id: u64,
        rules: &RuleSet,
    ) -> bool {
        anim_pointer_expired(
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
            expired_id,
            rules,
        )
    }
}

pub(crate) fn anim_pointer_expired(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    id: AnimId,
    expired_id: u64,
    rules: &RuleSet,
) -> bool {
    let mut changed = false;
    let owner = substrate
        .anims
        .get(id)
        .and_then(|anim| anim.owner_entity.or(anim.owner_terrain));
    if owner == Some(expired_id) {
        substrate.display.remove(id);
        if let Some(entity) = substrate.entities.get_mut(expired_id) {
            entity.attached_anim_expired(id);
        }
        substrate.release_anim_owner_reference(id);
        substrate.mark_anim_display(id, false);
        if let Some(anim) = substrate.anims.get_mut(id) {
            anim.runtime.inactive = true;
        }
        changed = true;
    }

    if substrate
        .anims
        .get(id)
        .is_some_and(|anim| anim.attached_bullet == Some(expired_id))
    {
        substrate.anims.set_attached_bullet(id, None);
        destroy_anim_with_context(
            object_placement_scope_depth,
            substrate,
            interner,
            building_upgrade_art_names,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            rng,
            native_unique_ids_slot,
            fog,
            lifecycle_test_events,
            sounds,
            projectiles,
            waves,
            expiry_listeners,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            power_states,
            alpha_shapes,
            id,
            rules,
        );
        changed = true;
    }
    changed
}

impl Simulation {

    pub(crate) fn set_anim_manual_frame(
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        id: AnimId,
        frame: i32,
        duration: u16,
    ) {
        let current = session.binary_frame() as i32;
        if let Some(anim) = substrate.anims.get_mut(id) {
            anim.runtime.frame_timer = CdTimer::started(current, i32::from(duration));
            anim.runtime.rate_reload = duration;
            anim.runtime.current_frame = frame;
        }
    }
}

impl crate::sim::world::ObjectSubstrate {

    pub(crate) fn set_anim_no_effects(&mut self, id: AnimId, no_effects: bool) {
        if let Some(anim) = self.anims.get_mut(id) {
            anim.no_effects = no_effects;
        }
    }
    pub(crate) fn clear_damage_fire_anim_reference(&mut self, id: AnimId) {
        let link = self
            .anims
            .get_mut(id)
            .and_then(|anim| anim.damage_fire_slot.take());
        if let Some((owner, slot)) = link
            && let Some(entity) = self.entities.get_mut(owner)
            && entity.damage_fires.anim_ids[usize::from(slot)] == Some(id)
        {
            entity.damage_fires.anim_ids[usize::from(slot)] = None;
        }
    }
    pub(crate) fn mark_anim_display(&mut self, id: AnimId, marked: bool) {
        if let Some(anim) = self.anims.get_mut(id) {
            anim.display.marked_on_map = marked;
        }
    }

    pub(crate) fn release_last_anim_owner_flag(&mut self, id: AnimId) {

        let Some(owner) = self
            .anims
            .get(id)
            .filter(|anim| !anim.is_presentation())
            .and_then(|anim| anim.owner_entity)
        else {
            return;
        };
        if !self.anims.another_owned_by(id, owner)
            && let Some(entity) = self.entities.get_mut(owner)
        {
            entity.set_attached_anim_flag(false);
        }
    }

    pub(crate) fn release_anim_owner_reference(&mut self, id: AnimId) -> Option<u64> {

        if let Some(Some(terrain)) = self.anims.set_owner_terrain(id, None) {
            return Some(terrain);
        }
        self.anims.set_owner_entity(id, None)?
    }
    pub(crate) fn set_anim_frame_and_z_adjust(&mut self, id: AnimId, frame: i32, z_adjust: i32) {
        if let Some(anim) = self.anims.get_mut(id) {
            anim.runtime.current_frame = frame;
            anim.z_adjust = z_adjust;
        }
    }

    pub(crate) fn set_terrain_anim_z_adjust_after_construction(
        &mut self,
        id: AnimId,
        z_adjust: i32,
    ) -> bool {
        let Some(anim) = self.anims.get_mut(id) else {
            return false;
        };
        if !anim.terrain_attached || anim.z_adjust != 0 {
            return false;
        }
        anim.z_adjust = z_adjust;
        true
    }

    pub(crate) fn set_anim_z_adjust(&mut self, id: AnimId, z_adjust: i32) -> bool {
        let Some(anim) = self.anims.get_mut(id) else {
            return false;
        };
        anim.z_adjust = z_adjust;
        true
    }

    pub(crate) fn set_anim_hidden(&mut self, id: AnimId, hidden: bool) -> bool {
        let Some(anim) = self.anims.get_mut(id) else {
            return false;
        };
        anim.draw_runtime.hidden = hidden;
        anim.viewer_hidden = None;
        true
    }

    pub(crate) fn set_anim_viewer_hidden(
        &mut self,
        id: AnimId,
        viewers: Vec<(InternedId, bool)>,
        other_hidden: bool,
    ) {
        if let Some(anim) = self.anims.get_mut(id) {
            anim.viewer_hidden = Some(AnimViewerHidden {
                viewers,
                other_hidden,
            });
        }
    }

    pub(crate) fn set_anim_owner_house(&mut self, id: AnimId, house: InternedId) -> bool {
        let Some(anim) = self.anims.get_mut(id) else {
            return false;
        };
        anim.owner_house = Some(house);
        true
    }

    pub(crate) fn set_anim_attached_bullet(&mut self, id: AnimId, bullet: Option<u64>) -> bool {
        self.anims.set_attached_bullet(id, bullet)
    }
}

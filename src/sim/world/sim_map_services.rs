use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::intern::InternedId;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerEffect;

use super::FrameAdvanceError;
use super::FrameEffects;
#[cfg(any(test, feature = "test-support"))]
use super::HouseAiActivationOrderTestEvent;
use super::ObjectSubstrate;
use super::Simulation;
use super::UninitContext;
use super::building_working_sound;
use super::dispatch_smudge_inline;
use super::turret_rotate_sound;
use crate::sim::anim_class::AnimStore;
use crate::sim::anim_class::anim_absolute_coord;
use crate::sim::bomb::bomb_ticking_coord;
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::light_sources::LightingSources;
use crate::sim::light_sources::publish_global_lighting;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::superweapon::lightning_storm::LightningStorm;
use crate::sim::superweapon::psychic_dominator::PsychicDominatorState;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::vision::RevealViewers;
use crate::sim::world::CallFollowUps;
use crate::sim::world::DiscoveryFollowUps;
use crate::sim::world::FrameContinuation;
use crate::sim::world::StableIdCursor;
use crate::sim::world::building_working_sound::working_sound_owner_coord;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::lifecycle::update_techno_discovery_from_shroud;
use crate::sim::world::shroud_refresh::human_player_client_set;
use crate::sim::world::shroud_refresh::reveal_uncached_object_sight;
use crate::sim::world::sim_navigation_rebuild::finish_terrain_navigation_changes;
use crate::sim::world::sim_navigation_rebuild::rebuild_zone_grid_full;

impl Simulation {

    pub(crate) fn flush_smudge_dirty(
        smudge_grid: &mut Option<SmudgeGrid>,
        dirty_cells: &mut DirtyCells,
    ) {
        if !smudge_grid.as_ref().is_some_and(SmudgeGrid::has_dirty) {
            return;
        }
        let dirty = smudge_grid
            .as_mut()
            .map(crate::sim::smudge_grid::SmudgeGrid::drain_dirty)
            .unwrap_or_default();
        for cell in dirty {
            dirty_cells.mark_cell(cell);
        }
    }
}

pub(crate) fn commit_smudge_request_inline(
    object_placement_scope_depth: u32,
    next_stable_object_id: &mut StableIdCursor,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    terrain_objects: &TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    binary_frame: u32,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    request: crate::sim::combat::SmudgeSpawnRequest,
) {
    if let Some(id) = place_smudge_request(
        object_placement_scope_depth,
        &mut *next_stable_object_id,
        occupancy,
        raw_occupation,
        entities,
        terrain_objects,
        ore_growth_config,
        &mut *ore_growth_state,
        &mut *rng,
        &mut *native_unique_ids_slot,
        &mut *resolved_terrain,
        &mut *overlay_grid,
        &mut *smudge_grid_slot,
        &mut *dirty_cells,
        binary_frame,
        rules,
        overlay_registry,
        request,
    ) {

        call_follow_ups.push(super::CallFollowUp::Teardown(super::Teardown::UnInit {
            id,
            effects: false,
        }));
    }
}

pub(crate) fn place_smudge_request(
    object_placement_scope_depth: u32,
    next_stable_object_id: &mut StableIdCursor,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    binary_frame: u32,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    request: crate::sim::combat::SmudgeSpawnRequest,
) -> Option<u64> {
    let spread_enabled = ore_growth_config.spreads();
    let priority = object_placement_scope_active(object_placement_scope_depth);
    let mut construction = crate::sim::smudge_grid::SmudgeConstruction::new(
        &mut *next_stable_object_id,
        entities,
        &mut *native_unique_ids_slot,
        priority,
    );
    let result = dispatch_smudge_inline(
        &request,
        rules,
        overlay_registry,
        occupancy,
        raw_occupation,
        &mut *rng,
        overlay_grid.as_mut(),
        resolved_terrain.as_mut(),
        smudge_grid_slot.as_mut(),
        &mut *ore_growth_state,
        terrain_objects.spawning_cells(),
        terrain_objects.cell_index(),
        binary_frame,
        spread_enabled,
        &mut *dirty_cells,
        &mut construction,
    );
    let constructed = construction.constructed_id();
    crate::sim::world::Simulation::flush_smudge_dirty(&mut *smudge_grid_slot, &mut *dirty_cells);
    if let Err(error) = result {

        log::error!("Smudge placement stopped: {error}");
    }
    constructed
}

impl Simulation {

    pub(crate) fn trigger_reduce_tiberium_at_waypoint(
        terrain_objects: &TerrainObjectStore,
        ore_growth_config: &OreGrowthConfig,
        ore_growth_state: &mut OreGrowthState,
        session: &ScenarioSession,
        scenario_rng: &mut SimRng,
        substrate: &ObjectSubstrate,
        resolved_terrain: &mut Option<ResolvedTerrainGrid>,
        overlay_grid: &mut Option<OverlayGrid>,
        dirty_cells: &mut DirtyCells,
        waypoint: i32,
        rules: &RuleSet,
        overlay_registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    ) -> bool {
        let Some(cell) = session.waypoint_cell(waypoint) else {
            return false;
        };
        if resolved_terrain.is_none() || overlay_grid.is_none() {
            return false;
        }
        if let Err(error) = Self::reduce_tiberium_in_radius(
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            scenario_rng,
            substrate,
            resolved_terrain,
            overlay_grid,
            dirty_cells,
            (cell.0 as u16, cell.1 as u16),
            rules,
            Some(overlay_registry),
        ) {
            log::error!("Tiberium trigger action failed: {error}");
            return false;
        }
        true
    }

    pub(crate) fn reduce_tiberium_in_radius(
        terrain_objects: &TerrainObjectStore,
        ore_growth_config: &OreGrowthConfig,
        ore_growth_state: &mut OreGrowthState,
        session: &ScenarioSession,
        scenario_rng: &mut SimRng,
        substrate: &ObjectSubstrate,
        resolved_terrain: &mut Option<ResolvedTerrainGrid>,
        overlay_grid: &mut Option<OverlayGrid>,
        dirty_cells: &mut DirtyCells,
        cell: (u16, u16),
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    ) -> Result<(), crate::rules::overlay_types::TiberiumImageError> {
        for _ in 0..109 {
            Self::reduce_tiberium_at_with_native_context(
                terrain_objects,
                ore_growth_config,
                ore_growth_state,
                session,
                scenario_rng,
                substrate,
                resolved_terrain,
                overlay_grid,
                dirty_cells,
                cell,
                1,
                rules,
                overlay_registry,
            )?;
        }
        Ok(())
    }

    pub(crate) fn reduce_tiberium_at_with_native_context<A: Into<i32>>(
        terrain_objects: &TerrainObjectStore,
        ore_growth_config: &OreGrowthConfig,
        world_ore_growth_state: &mut OreGrowthState,
        session: &ScenarioSession,
        scenario_rng: &mut SimRng,
        substrate: &ObjectSubstrate,
        world_resolved_terrain: &mut Option<ResolvedTerrainGrid>,
        world_overlay_grid: &mut Option<OverlayGrid>,
        world_dirty_cells: &mut DirtyCells,
        cell: (u16, u16),
        amount: A,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    ) -> Result<
        crate::sim::tiberium::ReduceTiberiumOutcome,
        crate::rules::overlay_types::TiberiumImageError,
    > {
        let mut ctx = crate::sim::tiberium::ReduceTiberiumContext {
            overlay_grid: world_overlay_grid.as_mut(),
            ore_growth_state: &mut *world_ore_growth_state,
            overlay_registry,
            tiberium_types: Some(&rules.tiberium_types),
            resolved_terrain: world_resolved_terrain.as_mut(),
            source_object_cells: Some(terrain_objects.spawning_cells()),
            live_objects: Some(crate::sim::tiberium::NativeCellObjectView::new(
                &substrate.occupancy,
                terrain_objects.cell_index(),
            )),

            rng: Some(scenario_rng),
            binary_frame: session.binary_frame(),
            spread_enabled: ore_growth_config.spreads(),
            dirty_cells: Some(world_dirty_cells),
        };
        crate::sim::tiberium::reduce_tiberium(&mut ctx, cell, amount.into())
    }

    #[inline]
    pub fn intern(&mut self, s: &str) -> crate::sim::intern::InternedId {
        self.interner.intern(s)
    }

    pub fn looping_sound_owner_coord(
        &self,
        id: crate::sim::anim_class::AnimId,
    ) -> Option<crate::sim::anim_class::AnimWorldCoord> {
        looping_sound_owner_coord(
            &self.substrate.entities,
            &self.substrate.anims,
            self.resolved_terrain.as_ref(),
            id,
        )
    }
}

pub fn looping_sound_owner_coord(
    entities: &EntityStore,
    anims: &AnimStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: crate::sim::anim_class::AnimId,
) -> Option<crate::sim::anim_class::AnimWorldCoord> {
    if let Some(carrier) = crate::sim::bomb::ticking_sound_carrier(id) {
        return bomb_ticking_coord(entities, carrier);
    }

    if let Some(techno) = crate::sim::combat::gattling::gattling_sound_techno(id) {
        return entities
            .get(techno)
            .map(crate::sim::world::Simulation::movement_sound_world);
    }

    if let Some(techno) = turret_rotate_sound::turret_rotate_sound_techno(id) {
        return entities
            .get(techno)
            .map(crate::sim::world::Simulation::movement_sound_world);
    }

    if building_working_sound::working_sound_building(id).is_some() {
        return working_sound_owner_coord(entities, id);
    }
    if let Some(coord) = anim_absolute_coord(entities, anims, terrain, id) {
        return Some(coord);
    }
    entities
        .get(id)
        .map(crate::sim::world::Simulation::movement_sound_world)
}

impl Simulation {

    pub(crate) fn movement_sound_world(
        entity: &crate::sim::game_entity::GameEntity,
    ) -> crate::sim::anim_class::AnimWorldCoord {
        let [x, y] = crate::sim::movement::ground_pose::position_world_xy(&entity.position);
        crate::sim::anim_class::AnimWorldCoord {
            x,
            y,
            z: crate::sim::movement::ground_pose::object_world_z_leptons(entity, None),
        }
    }

    pub fn ready_outcome_for_owner(
        &self,
        owner: InternedId,
    ) -> Option<crate::sim::house_state::HouseOutcomeState> {
        ready_outcome_for_owner(
            &self.session,
            &self.houses,
            self.frame_continuation.as_ref(),
            owner,
        )
    }
}

pub fn ready_outcome_for_owner(
    session: &ScenarioSession,
    houses: &Houses,
    frame_continuation: Option<&FrameContinuation>,
    owner: InternedId,
) -> Option<crate::sim::house_state::HouseOutcomeState> {

    if frame_continuation.is_some()
        || session.current_house() != Some(owner)
        || !houses.contains_key(&owner)
    {
        return None;
    }
    session
        .outcome_request()
        .map(|kind| crate::sim::house_state::HouseOutcomeState { kind })
}

pub(super) fn natural_outcome_exit_ready(session: &ScenarioSession) -> bool {
    session.outcome_request().is_some()
}

pub(super) fn termination_frame_requested(
    session: &ScenarioSession,
    quit_requested: bool,
    connection_lost: bool,
) -> bool {
    quit_requested || connection_lost || natural_outcome_exit_ready(session)
}

pub(crate) fn tick_scenario_lighting_transition(
    session: &mut ScenarioSession,
    lighting_sources: &mut LightingSources,
    lightning_storm: &LightningStorm,
    psychic_dominator: &PsychicDominatorState,
    triggers: &mut TriggerRuntime,
    rules: &RuleSet,
) {
    let (rate_nonzero, normal_interval, ambient_step) =
        session.lighting().ambient_change_terms(rules);
    let interval_frames =
        if session.lighting().nuke_flash_running() || session.chrono_screen().active() {
            session.lighting().nuke_change_rate()
        } else if crate::sim::superweapon::psychic_dominator::active(psychic_dominator) {
            session.lighting().dominator_change_rate()
        } else {
            normal_interval
        };
    let frame = session.binary_frame();
    if session.lighting_mut().advance_transition_if_due(
        frame,
        rate_nonzero,
        interval_frames,
        ambient_step,
    ) {
        triggers.mark_ambient_light_changed();

        publish_global_lighting(
            &*session,
            lighting_sources,
            lightning_storm,
            psychic_dominator,
            crate::sim::light_sources::PaletteUpdate::Preserve,
        );
    }
}

impl Simulation {
    pub(super) fn tick_ore_growth_rungs(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    ) -> Result<(), FrameAdvanceError> {
        let native_growth_ready = !rules.tiberium_types.is_empty()
            && self.ore_growth_state.native_tiberium_state().classes.len()
                == rules.tiberium_types.len()
            && self.overlay_grid.is_some();
        if native_growth_ready && let Some(registry) = overlay_registry {
            let dirty_start = self
                .overlay_grid
                .as_ref()
                .unwrap()
                .pending_dirty_cells()
                .len();
            self.tick_native_growth_driver(rules, registry)
                .map_err(|error| {
                    FrameAdvanceError::new(
                        self.session.tick(),
                        self.session.binary_frame(),
                        0,
                        error.to_string(),
                    )
                })?;
            self.tick_native_spread_driver(rules, registry)
                .map_err(|error| {
                    FrameAdvanceError::new(
                        self.session.tick(),
                        self.session.binary_frame(),
                        0,
                        error.to_string(),
                    )
                })?;

            if let (Some(grid), Some(terrain)) =
                (self.overlay_grid.as_mut(), self.resolved_terrain.as_mut())
            {
                for index in dirty_start..grid.pending_dirty_cells().len() {
                    let cell = grid.pending_dirty_cells()[index];
                    recalculate_tiberium_cell(grid, terrain, registry, cell);
                }
            }
            finish_terrain_navigation_changes(
                self.playfield_bounds(),
                &self.substrate.entities,
                &self.interner,
                *self.object_placement_scope_depth,
                &mut self.zone_grid,
                &mut self.path_grid,
                &mut self.structure_navigation_cells,
                self.resolved_terrain.as_ref(),
                self.bridge_state.as_ref(),
                &mut self.overlay_grid,
                &mut self.dirty_cells,
                rules,
                &[],
            );
        }
        Ok(())
    }

    pub(crate) fn publish_tiberium_cells(
        &mut self,
        rules: &RuleSet,
        registry: &crate::rules::overlay_types::OverlayTypeRegistry,
        cells: &[(u16, u16)],
    ) {
        publish_tiberium_cells(
            self.playfield_bounds(),
            &self.substrate.entities,
            &self.interner,
            *self.object_placement_scope_depth,
            &mut self.zone_grid,
            &mut self.path_grid,
            &mut self.structure_navigation_cells,
            &mut self.resolved_terrain,
            self.bridge_state.as_ref(),
            &mut self.overlay_grid,
            &mut self.dirty_cells,
            rules,
            registry,
            cells,
        )
    }
}

pub(crate) fn publish_tiberium_cells(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    object_placement_scope_depth: u32,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut crate::sim::world::StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlay_grid: &mut Option<OverlayGrid>,
    dirty_cells: &mut DirtyCells,
    rules: &RuleSet,
    registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    cells: &[(u16, u16)],
) {
    if let (Some(grid), Some(terrain)) = (overlay_grid.as_mut(), resolved_terrain.as_mut()) {
        for &cell in cells {
            recalculate_tiberium_cell(grid, terrain, registry, cell);
        }
    }
    finish_terrain_navigation_changes(
        playfield_bounds,
        entities,
        interner,
        object_placement_scope_depth,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain.as_ref(),
        bridge_state,
        overlay_grid,
        dirty_cells,
        rules,
        &[],
    );
}

impl Simulation {

    pub fn map_cell_in_bounds(&self, cell: (i16, i16)) -> bool {
        map_cell_in_bounds(self.playfield_bounds(), self.playfield_size_height(), cell)
    }
}

pub fn map_cell_in_bounds(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    cell: (i16, i16),
) -> bool {
    map_size_diamond(playfield_bounds, playfield_size_height).is_some_and(|(width, height)| {
        crate::map::playfield::size_diamond_contains(width, height, cell)
    })
}

pub(crate) fn cell_grid(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
) -> crate::map::cell_index::CellGrid {
    resolved_terrain
        .map(|terrain| terrain.cell_grid())
        .or_else(|| {
            map_size_diamond(playfield_bounds, playfield_size_height)
                .map(|(w, h)| crate::map::cell_index::CellGrid::for_map_size(w, h))
        })
        .unwrap_or_default()
}

impl Simulation {

    pub fn map_size_diamond(&self) -> Option<(i32, i32)> {
        map_size_diamond(self.playfield_bounds(), self.playfield_size_height())
    }
}

pub fn map_size_diamond(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
) -> Option<(i32, i32)> {
    playfield_bounds
        .zip(playfield_size_height)
        .map(|(bounds, height)| (bounds.base, height))
}

pub(crate) fn map_rect(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
) -> Option<[i32; 4]> {
    let (width, height) = map_size_diamond(playfield_bounds, playfield_size_height)?;
    let extent = width.wrapping_add(height).wrapping_sub(1);
    Some([1, 1, extent, extent])
}

impl Simulation {

    pub fn install_playfield_from_map_header(&mut self, header: &crate::map::map_file::MapHeader) {
        install_playfield_from_map_header(
            &mut self.playfield_bounds,
            &mut self.playfield_size_height,
            &mut self.playfield_revision,
            header,
        )
    }
}

pub fn install_playfield_from_map_header(
    playfield_bounds: &mut Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: &mut Option<i32>,
    playfield_revision: &mut u64,
    header: &crate::map::map_file::MapHeader,
) {
    *playfield_size_height = Some(header.height as i32);
    *playfield_bounds = Some(crate::sim::cell_rect::PlayfieldBounds::from_map_header(
        header,
    ));
    *playfield_revision = 0;
}

impl Simulation {

    pub fn change_visible_map_area(
        &mut self,
        raw_local_size: [i32; 4],
        context: UninitContext<'_>,
    ) -> bool {
        change_visible_map_area(
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.playfield_bounds,
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.discovery_follow_ups,
            &self.interner,
            &self.session,
            &mut self.fog,
            &self.house_alliances,
            &mut self.houses,
            &mut self.reveal_viewers,
            &mut self.zone_grid,
            &mut self.path_grid,
            &mut self.resolved_terrain,
            self.bridge_state.as_ref(),
            self.overlay_grid.as_ref(),
            &mut self.playfield_revision,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            raw_local_size,
            context,
        )
    }
}

pub fn change_visible_map_area(
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    playfield_bounds: &mut Option<crate::sim::cell_rect::PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlays: Option<&OverlayGrid>,
    playfield_revision: &mut u64,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    raw_local_size: [i32; 4],
    mut context: UninitContext<'_>,
) -> bool {
    let (Some(current), Some(size_height)) = (*playfield_bounds, playfield_size_height) else {

        return false;
    };
    let bounds = crate::sim::cell_rect::PlayfieldBounds::from_raw_local_size(
        current.base,
        size_height,
        raw_local_size,
    );
    *playfield_bounds = Some(bounds);

    *playfield_revision = playfield_revision.wrapping_add(1);

    let membership_updates = entities
        .iter_sorted()
        .map(|(stable_id, entity)| {
            let member = crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                (
                    i32::from(entity.position.rx()),
                    i32::from(entity.position.ry()),
                ),
                Some(bounds),
                resolved_terrain.as_ref(),
            );

            let see = !entity.in_playfield()
                && member
                && entity.category() != EntityCategory::Structure
                && entity.is_active()
                && !entity.lifecycle.in_limbo();
            let clients = if see {
                human_player_client_set(session, &*houses, &*reveal_viewers, entity.owner())
            } else {
                super::HumanPlayerClients::None
            };
            (stable_id, member, clients)
        })
        .collect::<Vec<_>>();

    for &(stable_id, member, _) in &membership_updates {
        if let Some(entity) = entities.get_mut(stable_id) {
            entity.in_playfield.store(member);
        }
    }

    let network = session.execution_topology().is_lockstep();
    for (stable_id, _, clients) in membership_updates {
        if network {
            for &client in clients.iter() {
                reveal_uncached_object_sight(
                    *playfield_bounds,
                    playfield_size_height,
                    object_placement_scope_depth,
                    occupancy,
                    entities,
                    discovery_follow_ups,
                    interner,
                    session,
                    fog,
                    alliances,
                    houses,
                    reveal_viewers,
                    &*path_grid_slot,
                    &*resolved_terrain,
                    dirty_cells,
                    power_states,
                    triggers,
                    stable_id,
                    false,
                    false,
                    Some(client),
                    context.reborrow(),
                );
            }
        } else if !clients.is_empty() {
            reveal_uncached_object_sight(
                *playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog,
                alliances,
                houses,
                reveal_viewers,
                &*path_grid_slot,
                &*resolved_terrain,
                dirty_cells,
                power_states,
                triggers,
                stable_id,
                false,
                false,
                None,
                context.reborrow(),
            );
        }
    }

    if let Some(terrain) = resolved_terrain.as_mut() {
        terrain.recalc_playfield_attributes(bounds);
    }

    if let Some(path_grid) = (*path_grid_slot).clone() {
        rebuild_zone_grid_full(
            *playfield_bounds,
            &mut *zone_grid_slot,
            &mut *path_grid_slot,
            resolved_terrain.as_ref(),
            bridge_state,
            overlays,
            path_grid,
        );
    }

    for index in (0..entities.building_registry_len()).rev() {
        if let Some(id) = entities.building_registry_at(index) {
            update_techno_discovery_from_shroud(
                &mut *entities,
                session,
                &*fog,
                resolved_terrain.as_ref(),
                id,
            );
        }
    }
    true
}

impl Simulation {
    pub(super) fn poll_triggers_for_master_frame(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {

        let effects = self.advance_triggers(rules, overlay_registry, frame_effects);
        self.trigger_effects.emit_all(effects);
    }

    pub(crate) fn publish_trigger_effects(
        &mut self,
        effects: impl IntoIterator<Item = TriggerEffect>,
    ) {
        self.trigger_effects.emit_all(effects)
    }
}

impl Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn drain_trigger_effects(&mut self) -> Vec<TriggerEffect> {
        self.trigger_effects.take_for_test()
    }
}

impl Simulation {

    pub fn prepare_fog_view_for(&mut self, owner: &str) -> bool {
        prepare_fog_view_for(&self.interner, &mut self.fog, owner)
    }
}

pub fn prepare_fog_view_for(interner: &StringInterner, fog: &mut FogState, owner: &str) -> bool {
    if interner.get(owner).is_none() {
        return false;
    }
    fog.bump_view_generation();
    true
}

impl Simulation {

    pub fn set_input_delay_ticks(&mut self, ticks: u64) {
        set_input_delay_ticks(&mut self.input_delay_ticks, ticks)
    }
}

pub fn set_input_delay_ticks(input_delay_ticks: &mut u64, ticks: u64) {
    *input_delay_ticks = ticks;
}

#[cfg(any(test, feature = "test-support"))]
pub(super) fn trace_house_ai_activation_order(
    house_ai_activation_order_test_trace: &mut crate::sim::world::gated::HouseAiActivationOrderTestTrace,
    event: HouseAiActivationOrderTestEvent,
) {
    house_ai_activation_order_test_trace.push(event);
}

fn recalculate_tiberium_cell(
    grid: &mut crate::sim::overlay_grid::OverlayGrid,
    terrain: &mut crate::map::resolved_terrain::ResolvedTerrainGrid,
    registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    cell: (u16, u16),
) {
    if grid.cell(cell.0, cell.1).overlay_id.is_some() {
        grid.recalculate_deferred_cell(terrain, registry, cell);
    }
}

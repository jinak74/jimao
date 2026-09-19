use super::*;

pub(crate) fn update_object_sight_with_context(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    radius: i32,
    only_viewer: Option<crate::sim::intern::InternedId>,
    context: UninitContext<'_>,
) {
    let config = sight_reveal_config(
        playfield_bounds,
        playfield_size_height,
        &*houses,
        context.rules(),
    );
    let heights = sight_height_grid(&*fog, path_grid_slot, terrain, &config);
    update_object_sight_in_view(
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
        terrain,
        dirty_cells,
        power_states,
        triggers,
        id,
        radius,
        only_viewer,
        &config,
        Some(&heights),
        context,
    );
}

pub(crate) fn update_object_sight_in_view(
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    radius: i32,
    only_viewer: Option<crate::sim::intern::InternedId>,
    config: &vision::VisionConfig,
    heights: Option<&SightHeights>,
    context: UninitContext<'_>,
) {

    let clients;
    let requested = match &only_viewer {
        Some(viewer) => std::slice::from_ref(viewer),
        None => {
            clients = fog_viewers(session, &*houses, reveal_viewers);
            &clients[..]
        }
    };
    update_object_sight_for_viewers(
        object_placement_scope_depth,
        occupancy,
        entities,
        discovery_follow_ups,
        interner,
        session,
        fog,
        alliances,
        houses,
        terrain,
        dirty_cells,
        power_states,
        triggers,
        id,
        radius,
        requested,
        config,
        heights,
        context,
    );
}

fn release_viewers(
    session: &ScenarioSession,
    fog: &FogState,
    houses: &Houses,
    reveal_viewers: &RevealViewers,
    id: u64,
) -> std::sync::Arc<[crate::sim::intern::InternedId]> {
    let clients = fog_viewers(session, houses, reveal_viewers);
    let mut others = fog
        .source_sight_viewers(id)
        .filter(|viewer| !clients.contains(viewer))
        .peekable();
    if others.peek().is_none() {

        return clients;
    }
    let mut selected: std::collections::BTreeSet<_> =
        clients.iter().copied().chain(others).collect();
    let mut ordered = Vec::with_capacity(selected.len());
    for &house in houses.order() {
        if selected.remove(&house) {
            ordered.push(house);
        }
    }
    ordered.extend(selected);
    ordered.into()
}

pub(super) fn update_object_sight_for_viewers(
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog_state: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    radius: i32,
    requested_viewers: &[InternedId],
    config: &vision::VisionConfig,
    heights: Option<&SightHeights>,
    mut context: UninitContext<'_>,
) {
    let notification_viewer = session.current_house();
    let Some(entity) = entities.get(id) else {
        return;
    };
    let owner = entity.owner();
    if (config.require_playfield_membership() && !entity.in_playfield())
        || config.passive_owner(owner)
    {
        return;
    }

    if entity.seldom.sight.is_zero() && radius == 0 {
        return;
    }
    let override_radius = (radius != 0).then_some(radius);

    if fog_state.width() == 0 || fog_state.height() == 0 {
        return;
    }
    let terrain = context.terrain().or(resolved_terrain);
    let geometry = vision::entity_sight_geometry(
        entity,
        owner,
        config,
        terrain,
        config.sight_ability(entity, interner, context.rules()),
        override_radius,
    );

    let mut admitted = fog_state.take_admitted_viewers();
    admitted.extend(
        requested_viewers
            .iter()
            .copied()
            .filter(|&viewer| fog_state.retain_source_sight(id, viewer, owner, geometry))

            .filter(|&viewer| {
                vision::reveal_admits(alliances, owner, viewer, config, interner)
                    || crate::sim::limpet::seen_through_by(entity, viewer)
            }),
    );

    let admission = if admitted.is_empty() {
        None
    } else {
        #[cfg(any(test, feature = "test-support"))]
        REVEAL_CALLS.with_borrow_mut(|trace| {
            if let Some(trace) = trace {
                trace.footprints += 1;
            }
        });
        let cells = fog_state.take_footprint();
        vision::sight_admission(
            &*fog_state,
            geometry,
            config,
            heights.and_then(|heights| heights.cell_levels(resolved_terrain)),
            terrain,
            cells,
        )
    };
    if let Some(admission) = admission
        && let Some((&last, rest)) = admitted.split_last()
    {
        let (origin, radius) = (admission.origin, admission.radius);

        let fog = &mut *fog_state;
        let mut register = |viewer, footprint| {
            if fog.sight_is_latched(id, viewer)
                && let Some(stale) = fog.abandon_sight_admission(id, viewer)
            {
                fog.recycle_footprint(stale.cells);
            }
            fog.retain_sight_admission(id, viewer, footprint, false);
        };
        for &viewer in rest {
            register(viewer, admission.clone());
        }
        register(last, admission);
        for &viewer in &admitted {
            walk_source_sight_at(
                object_placement_scope_depth,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog_state,
                houses,
                resolved_terrain,
                dirty_cells,
                power_states,
                triggers,
                viewer,
                origin,
                radius,
                false,
                config,
                heights,
                context.reborrow(),
                notification_viewer,
            );
        }
    }
    fog_state.restore_admitted_viewers(admitted);
}

impl Simulation {

    pub(crate) fn release_object_sight_with_context(
        &mut self,
        id: u64,
        context: UninitContext<'_>,
    ) {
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
            id,
            context,
        )
    }
}

pub(crate) fn release_object_sight_with_context(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    context: UninitContext<'_>,
) {
    let config = sight_reveal_config(
        playfield_bounds,
        playfield_size_height,
        &*houses,
        context.rules(),
    );
    release_object_sight_in_view(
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
        path_grid_slot,
        terrain,
        dirty_cells,
        power_states,
        triggers,
        id,
        &config,
        context,
    );
}

fn release_object_sight_in_view(
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    config: &vision::VisionConfig,
    context: UninitContext<'_>,
) {
    let viewers = if entities.contains(id) {
        release_viewers(session, &*fog, &*houses, reveal_viewers, id)
    } else {

        fog.source_sight_viewers(id).collect()
    };
    if viewers.is_empty() {
        return;
    }
    release_object_sight_event(
        object_placement_scope_depth,
        occupancy,
        entities,
        discovery_follow_ups,
        interner,
        session,
        fog,
        alliances,
        houses,
        path_grid_slot,
        terrain,
        dirty_cells,
        power_states,
        triggers,
        id,
        &viewers,
        config,
        context,
        session.current_house(),
    );
}

pub(super) fn release_object_sight_event(
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    viewers: &[crate::sim::intern::InternedId],
    config: &vision::VisionConfig,
    mut context: UninitContext<'_>,
    notification_viewer: Option<crate::sim::intern::InternedId>,
) {
    if entities.get(id).is_some_and(|entity| {
        (config.require_playfield_membership() && !entity.in_playfield())
            || config.passive_owner(entity.owner())
    }) {
        return;
    }
    let heights = sight_height_grid(&*fog, path_grid_slot, terrain, config);
    for &viewer in viewers {

        let Some(source) = fog.clear_source_sight_latch(id, viewer) else {
            continue;
        };
        if !vision::reveal_admits(alliances, source.owner, viewer, config, interner)
            && !entities
                .get(id)

                .is_some_and(|entity| crate::sim::limpet::seen_through_by(entity, viewer))
        {

            fog.abandon_sight_admission(id, viewer);
            continue;
        }
        if let Some(released) = fog.take_sight_admission(id, viewer, false) {
            fog.recycle_footprint(released.cells);
        }
        walk_source_sight_at(
            object_placement_scope_depth,
            occupancy,
            entities,
            discovery_follow_ups,
            interner,
            session,
            fog,
            houses,
            terrain,
            dirty_cells,
            power_states,
            triggers,
            viewer,
            source.origin,
            source.radius,
            true,
            config,
            Some(&heights),
            context.reborrow(),
            notification_viewer,
        );
    }
}

pub(super) fn walk_source_sight(
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    viewer: crate::sim::intern::InternedId,
    source: &vision::SightAdmission,
    final_pass: bool,
    config: &vision::VisionConfig,
    heights: Option<&SightHeights>,
    context: UninitContext<'_>,
    notification_viewer: Option<crate::sim::intern::InternedId>,
) {
    walk_source_sight_at(
        object_placement_scope_depth,
        occupancy,
        entities,
        discovery_follow_ups,
        interner,
        session,
        fog,
        houses,
        terrain,
        dirty_cells,
        power_states,
        triggers,
        viewer,
        source.origin,
        source.radius,
        final_pass,
        config,
        heights,
        context,
        notification_viewer,
    );
}

fn walk_source_sight_at(
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    viewer: crate::sim::intern::InternedId,
    origin: (u16, u16, i32),
    radius: i32,
    final_pass: bool,
    config: &vision::VisionConfig,
    heights: Option<&SightHeights>,
    context: UninitContext<'_>,
    notification_viewer: Option<crate::sim::intern::InternedId>,
) {

    let _ = reveal_area(
        object_placement_scope_depth,
        occupancy,
        entities,
        discovery_follow_ups,
        interner,
        session,
        fog,
        houses,
        terrain,
        dirty_cells,
        power_states,
        triggers,
        &[viewer],
        (origin.0, origin.1),
        origin.2,
        radius.clamp(0, i32::from(vision::MAX_SIGHT_RANGE)) as u16,
        heights,
        final_pass,
        config,
        context,
        crate::sim::vision::MapRevealProjection::Source,
        notification_viewer,
    );
}

pub(crate) fn reveal_object_sight_on_unlimbo(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    mut context: UninitContext<'_>,
) {
    update_object_sight_with_context(
        playfield_bounds,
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
        path_grid_slot,
        resolved_terrain.as_ref(),
        dirty_cells,
        power_states,
        triggers,
        id,
        0,
        None,
        context.reborrow(),
    );
    refresh_object_sight_border(
        &*entities,
        session,
        &mut *fog,
        &*houses,
        reveal_viewers,
        resolved_terrain,
        id,
        context,
    );
}

pub(crate) fn refresh_object_sight_border(
    entities: &EntityStore,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &Houses,
    reveal_viewers: &RevealViewers,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    id: u64,
    context: UninitContext<'_>,
) {
    refresh_object_sight_border_on(
        entities,
        session,
        fog,
        houses,
        reveal_viewers,
        resolved_terrain,
        id,
        None,
        context,
    );
}

pub(super) fn refresh_object_sight_border_on(
    entities: &EntityStore,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &Houses,
    reveal_viewers: &RevealViewers,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    id: u64,
    only_viewer: Option<crate::sim::intern::InternedId>,
    mut context: UninitContext<'_>,
) {
    let Some(entity) = entities.get(id) else {
        return;
    };
    let origin = (
        entity.position.rx(),
        entity.position.ry(),
        crate::sim::movement::ground_pose::object_world_z_leptons(
            entity,
            context.terrain().or(resolved_terrain.as_ref()),
        ),
    );

    let clients;
    let viewers = match &only_viewer {
        Some(viewer) => std::slice::from_ref(viewer),
        None => {
            clients = fog_viewers(session, houses, reveal_viewers);
            &clients[..]
        }
    };
    for &viewer in viewers {

        let radius = fog
            .source_sight(id, viewer)
            .map(|source| source.radius)
            .unwrap_or(0);
        crate::sim::world::Simulation::refresh_sight_border(
            &mut *fog,
            resolved_terrain,
            viewer,
            origin,
            radius.wrapping_add(3),
            context.reborrow(),
        );
    }
}

impl Simulation {

    pub(crate) fn refresh_sight_border(
        fog: &mut FogState,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        viewer: crate::sim::intern::InternedId,
        origin: (u16, u16, i32),
        radius: i32,
        context: UninitContext<'_>,
    ) {
        Self::refresh_sight_border_range(fog, resolved_terrain, viewer, origin, radius, 0, context);
    }

    pub(super) fn refresh_sight_border_range(
        fog: &mut FogState,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        viewer: InternedId,
        origin: (u16, u16, i32),
        radius: i32,
        inner: i32,
        context: UninitContext<'_>,
    ) {
        #[cfg(any(test, feature = "test-support"))]
        REVEAL_CALLS.with_borrow_mut(|trace| {
            if let Some(trace) = trace {
                trace.border_scans.push((origin, radius));
            }
        });
        let cells = context
            .terrain()
            .or(resolved_terrain.as_ref())
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
        fog.refresh_sight_border(viewer, origin, radius, inner, cells.as_ref());

        #[cfg(any(test, feature = "test-support"))]
        REVEAL_CALLS.with_borrow_mut(|trace| {
            if let Some(trace) = trace {
                let border = vision::sight_border_cells(origin, radius, inner);
                for &cell in &border {
                    trace.border_receivers.push(cell);
                    if cell.0 < fog.width() && cell.1 < fog.height() {
                        trace.border_ground_after.push(
                            fog.by_owner_mut_for_test()
                                .get_mut(&viewer)
                                .expect("the refresh made a plane")
                                .map_cell_edge_cache_for_test(cell)
                                .0[0],
                        );
                    }
                }
            }
        });
    }
}

pub(crate) fn reveal_uncached_object_sight(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    _incremental: bool,
    skip_reveal: bool,
    only_viewer: Option<crate::sim::intern::InternedId>,
    mut context: UninitContext<'_>,
) {
    let Some(entity) = entities.get(id) else {
        return;
    };
    if entity.category() == EntityCategory::Aircraft {

        let mut radius = entity.seldom.sight.range();
        if crate::sim::movement::air_movement::current_fly_height(
            entity,
            context.terrain().or(resolved_terrain.as_ref()),
        ) == 0
        {
            radius = 1;
        }
        if radius == 0 {

            return;
        }
        for final_pass in [false, true] {

            let Some(entity) = entities.get(id) else {
                return;
            };
            let owner = entity.owner();
            let location = crate::sim::movement::ground_pose::object_location(
                entity,
                context.terrain().or(resolved_terrain.as_ref()),
            );
            let cell = ((location.x / 256) as u16, (location.y / 256) as u16);
            let config = sight_reveal_config(
                playfield_bounds,
                playfield_size_height,
                &*houses,
                context.rules(),
            );
            let clients = fog_viewers(session, &*houses, &*reveal_viewers);
            let viewers =
                reveal_viewers.direct(alliances.as_map(), owner, &config, interner, &clients);
            let viewers: Vec<_> = crate::sim::limpet::sight_viewers(entity, &clients, viewers)
                .iter()
                .copied()
                .filter(|viewer| only_viewer.is_none_or(|only| *viewer == only))
                .collect();
            let heights =
                sight_height_grid(&*fog, path_grid_slot, resolved_terrain.as_ref(), &config);
            let _ = reveal_area(
                object_placement_scope_depth,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog,
                houses,
                resolved_terrain.as_ref(),
                dirty_cells,
                power_states,
                triggers,
                &viewers,
                cell,
                location.z,
                radius.clamp(0, i32::from(vision::MAX_SIGHT_RANGE)) as u16,
                Some(&heights),
                final_pass,
                &config,
                context.reborrow(),
                if skip_reveal {
                    vision::MapRevealProjection::FogProtect
                } else {
                    vision::MapRevealProjection::Transient
                },
                session.current_house(),
            );
        }
        return;
    }
    let notification_viewer = session.current_house();
    let config = sight_reveal_config(
        playfield_bounds,
        playfield_size_height,
        &*houses,
        context.rules(),
    );
    if (config.require_playfield_membership() && !entity.in_playfield())

        || (!session.rule_policy().uses_campaign_discovery()
            && config.passive_owner(entity.owner()))
    {
        return;
    }
    let geometry = vision::entity_sight_geometry(
        entity,
        entity.owner(),
        &config,
        context.terrain().or(resolved_terrain.as_ref()),
        config.sight_ability(entity, interner, context.rules()),
        None,
    );

    if geometry.radius == 0 {
        return;
    }
    let clients = fog_viewers(session, &*houses, &*reveal_viewers);
    let projected = reveal_viewers.direct(
        alliances.as_map(),
        entity.owner(),
        &config,
        interner,
        &clients,
    );
    let projected = crate::sim::limpet::sight_viewers(entity, &clients, projected);
    let viewers: Vec<_> = projected
        .iter()
        .copied()
        .filter(|viewer| only_viewer.is_none_or(|only| *viewer == only))
        .collect();
    if projected.is_empty() {

        let radius = geometry.radius.clamp(0, i32::from(vision::MAX_SIGHT_RANGE)) as u16;
        for _client in clients.iter() {
            let _ = reveal_area(
                object_placement_scope_depth,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog,
                houses,
                resolved_terrain.as_ref(),
                dirty_cells,
                power_states,
                triggers,
                &[],
                (geometry.origin.0, geometry.origin.1),
                geometry.origin.2,
                radius,
                None,
                false,
                &config,
                context.reborrow(),
                vision::MapRevealProjection::Rejected,
                None,
            );
        }
    }
    let heights = sight_height_grid(&*fog, path_grid_slot, resolved_terrain.as_ref(), &config);
    for &viewer in viewers.iter() {
        let border_origin = reveal_area(
            object_placement_scope_depth,
            occupancy,
            entities,
            discovery_follow_ups,
            interner,
            session,
            fog,
            houses,
            resolved_terrain.as_ref(),
            dirty_cells,
            power_states,
            triggers,
            &[viewer],
            (geometry.origin.0, geometry.origin.1),
            geometry.origin.2,
            geometry.radius.clamp(0, i32::from(vision::MAX_SIGHT_RANGE)) as u16,
            Some(&heights),
            false,
            &config,
            context.reborrow(),
            if skip_reveal {
                vision::MapRevealProjection::FogProtect
            } else {
                vision::MapRevealProjection::UncachedConditional
            },
            notification_viewer,
        );
        let border_origin = border_origin.or_else(|| {
            only_viewer.and_then(|_| {
                config.area_origin(
                    (geometry.origin.0, geometry.origin.1),
                    geometry.radius.clamp(0, i32::from(vision::MAX_SIGHT_RANGE)) as u16,
                    geometry.origin.2,
                )
            })
        });
        let Some(border_origin) = border_origin else {
            continue;
        };

        crate::sim::world::Simulation::refresh_sight_border(
            &mut *fog,
            resolved_terrain,
            viewer,
            border_origin,
            geometry.radius.wrapping_add(3),
            context.reborrow(),
        );
    }
}

pub(crate) fn refresh_sight_sources(
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    config: &vision::VisionConfig,
    rules: &RuleSet,
) {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = triggers;
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = terrain;
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = session;
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = reveal_viewers;
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = power_states;
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = occupancy;
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = object_placement_scope_depth;
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = interner;
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = houses;
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = discovery_follow_ups;
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = dirty_cells;
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = alliances;
    let map_extent = terrain.map(|grid| (grid.width(), grid.height()));
    let frame = fog.begin_sight_frame(&*entities, path_grid_slot.as_deref(), map_extent);
    #[cfg(any(test, feature = "test-support"))]
    if frame.sized {
        admit_sight_on_sized_fog(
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
            path_grid_slot,
            terrain,
            dirty_cells,
            power_states,
            triggers,
            config,
            UninitContext::new(rules),
        );
    }

    #[cfg(not(any(test, feature = "test-support")))]
    let _ = (config, rules);
    fog.mark_untracked_sight(&frame.untracked);
    fog.mark_cleared_cells();
    #[cfg(any(test, feature = "test-support"))]
    {
        let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::isolated);
        fog.assert_sight_projection_consistent(cells.as_ref());
    }
}

#[cfg(any(test, feature = "test-support"))]
fn admit_sight_on_sized_fog(
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    config: &vision::VisionConfig,
    mut context: UninitContext<'_>,
) {

    let clients = fog_viewers(session, &*houses, &*reveal_viewers);
    reveal_viewers.begin(clients);

    for id in entities.keys_sorted() {
        if entities
            .get(id)
            .is_some_and(|entity| vision::holds_sight(entity, config))
        {
            let heights = sight_height_grid(&*fog, path_grid_slot, terrain, config);
            update_object_sight_in_view(
                object_placement_scope_depth,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog,
                alliances,
                houses,
                &*reveal_viewers,
                terrain,
                dirty_cells,
                power_states,
                triggers,
                id,
                0,
                None,
                config,
                Some(&heights),
                context.reborrow(),
            );
        }
    }
    reveal_viewers.end();
}

pub(crate) fn sight_reveal_config(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    houses: &Houses,
    rules: &RuleSet,
) -> vision::VisionConfig {
    #[cfg(any(test, feature = "test-support"))]
    REVEAL_CALLS.with_borrow_mut(|trace| {
        if let Some(trace) = trace {
            trace.settings_reads += 1;
        }
    });
    read_sight_reveal_config(playfield_bounds, playfield_size_height, houses, rules)
}

fn read_sight_reveal_config(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    houses: &Houses,
    rules: &RuleSet,
) -> vision::VisionConfig {
    let passive_owners = houses
        .iter()
        .filter(|(_, house)| house.multiplay_passive())
        .map(|(&owner, _)| owner);
    vision::VisionConfig::new(
        rules,
        map_size_diamond(playfield_bounds, playfield_size_height),
        playfield_bounds.is_some(),
        passive_owners,
    )
}

impl Simulation {

    #[cfg(test)]
    pub(crate) fn refresh_object_sight(
        &mut self,
        stable_id: u64,
        rules: &RuleSet,
        radius: i32,
        effects: &mut FrameEffects<'_>,
    ) {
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
            stable_id,
            rules,
            radius,
            effects,
        )
    }
}

pub(crate) fn refresh_object_sight(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    stable_id: u64,
    rules: &RuleSet,
    radius: i32,
    effects: &mut FrameEffects<'_>,
) {
    let config = sight_reveal_config(playfield_bounds, playfield_size_height, &*houses, rules);
    if !entities
        .get(stable_id)
        .is_some_and(|entity| vision::holds_sight(entity, &config))
    {
        return;
    }
    let mut context = UninitContext::new(rules).with_effects(effects);

    release_object_sight_in_view(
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
        path_grid_slot,
        terrain,
        dirty_cells,
        power_states,
        triggers,
        stable_id,
        &config,
        context.reborrow(),
    );

    debug_assert!(
        !crate::sim::touch_log::live_read_check_enabled()
            || config
                == read_sight_reveal_config(
                    playfield_bounds,
                    playfield_size_height,
                    &*houses,
                    rules
                ),
        "a release changed the reveal settings"
    );
    let heights = sight_height_grid(&*fog, path_grid_slot, terrain, &config);
    update_object_sight_in_view(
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
        terrain,
        dirty_cells,
        power_states,
        triggers,
        stable_id,
        radius,
        None,
        &config,
        Some(&heights),
        context,
    );
}

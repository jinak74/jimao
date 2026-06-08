use super::*;

fn takes_allied_building_arm(
    interner: &StringInterner,
    alliances: &HouseAlliances,
    entity: &crate::sim::game_entity::GameEntity,
    viewer: crate::sim::intern::InternedId,
    config: &vision::VisionConfig,
) -> bool {
    crate::sim::world::Simulation::in_ally_bracket_walk(entity)
        && entity.category() == EntityCategory::Structure
        && entity.owner() != viewer
        && vision::reveal_admits(alliances, entity.owner(), viewer, config, interner)
}

pub(crate) fn release_alliance_sight(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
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
    context: UninitContext<'_>,
) {
    walk_map_sight(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        alliances,
        houses,
        reveal_viewers,
        path_grid_slot,
        resolved_terrain,
        dirty_cells,
        power_states,
        triggers,
        context,
        true,
        None,
        false,
    );
}

pub(crate) fn admit_alliance_sight(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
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
    context: UninitContext<'_>,
) {
    walk_map_sight(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        alliances,
        houses,
        reveal_viewers,
        path_grid_slot,
        resolved_terrain,
        dirty_cells,
        power_states,
        triggers,
        context,
        false,
        None,
        false,
    );
}

pub(crate) fn open_alliance_walks(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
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
    paranoid: Option<&mut ParanoidMaps>,
    edge_maps: std::collections::BTreeSet<InternedId>,
    quiet: bool,
    context: UninitContext<'_>,
) -> AllianceWalks {
    let mut walks = AllianceWalks {
        maps: None,
        journaled: false,
        edge_maps,
    };
    #[cfg(test)]
    let paranoid = paranoid.filter(|_| !WALK_EVERY_MAP.get());

    if let Some(paranoid) = paranoid.filter(|_| !fog.journaling()) {
        let walked = |house: &InternedId| {
            paranoid
                .unsettled
                .as_ref()
                .is_some_and(|unsettled| unsettled.contains(house))
                || walks.edge_maps.contains(house)
        };

        if quiet
            && paranoid.unsettled.is_some()
            && !any_fog_client(session, &*houses, reveal_viewers, walked)
        {
            let maps: Vec<_> = houses.order().iter().copied().filter(walked).collect();
            walks.journaled = !maps.is_empty();
            walks.maps = Some(maps);
            paranoid.restrict();
        } else {
            walks.journaled = paranoid.walk_every_map(quiet);
        }
    }
    if walks.journaled {
        fog.journal();
    }
    if !walks.skipped() {
        walk_map_sight(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            session,
            fog,
            alliances,
            houses,
            reveal_viewers,
            path_grid_slot,
            resolved_terrain,
            dirty_cells,
            power_states,
            triggers,
            context,
            true,
            walks.maps.as_deref(),
            false,
        );
    }
    walks
}

pub(crate) fn close_alliance_walks(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    projectiles: &ProjectileStore,
    teams: &TeamScriptVm,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    walks: AllianceWalks,
    paranoid: Option<&mut ParanoidMaps>,
    context: UninitContext<'_>,
) {
    if walks.skipped() {
        debug_assert!(walks.edge_maps.is_empty(), "an edge's map is walked");
        return;
    }
    walk_map_sight(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        alliances,
        houses,
        reveal_viewers,
        path_grid_slot,
        resolved_terrain,
        dirty_cells,
        power_states,
        triggers,
        context,
        false,
        walks.maps.as_deref(),
        false,
    );
    let outcome = walks.journaled.then(|| {
        let entities = &substrate.entities;
        let outcome = fog.end_journal(|id, viewer| {
            let deposit = entities
                .get(id)?
                .building
                .gap_generator
                .viewers()
                .get(&viewer)?;
            Some((deposit.active(), deposit.radius()))
        });
        if let Some(maps) = &walks.maps {
            debug_assert!(
                outcome.written.iter().all(|viewer| maps.contains(viewer)),
                "walks on some maps wrote another"
            );
        }
        outcome
    });
    let Some(paranoid) = paranoid else {
        return;
    };
    paranoid.unsettled = None;

    let Some(outcome) = outcome.filter(|outcome| !outcome.shared) else {
        paranoid.dummy_retained = None;
        return;
    };
    if !*paranoid.dummy_retained.get_or_insert_with(|| {
        shared_cell_dummy_retained(
            &substrate.entities,
            projectiles,
            teams,
            resolved_terrain.as_ref(),
            shared_cell_dummy,
        )
    }) {

        paranoid.unsettled = Some(outcome.changed.into_iter().chain(walks.edge_maps).collect());
    }
}

pub(crate) fn initialize_scenario_sight(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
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
    mut context: UninitContext<'_>,
) {
    let viewers = represented_player_maps(session, &*houses);
    for viewer in viewers {
        walk_map_sight(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            session,
            fog,
            alliances,
            houses,
            reveal_viewers,
            path_grid_slot,
            resolved_terrain,
            dirty_cells,
            power_states,
            triggers,
            context.reborrow(),
            false,
            Some(&[viewer]),
            true,
        );
    }
}

pub(in crate::sim::world) fn update_initial_house_sight(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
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
    owner: InternedId,
    context: UninitContext<'_>,
) {
    let represented_view = if session.execution_topology().is_lockstep() {
        houses.get(&owner).is_some_and(|house| house.is_human())
    } else {
        session.current_house() == Some(owner)
    };
    if represented_view
        && houses
            .get_mut(&owner)
            .is_some_and(|house| house.take_initial_sight_refresh())
    {
        walk_map_sight(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            session,
            fog,
            alliances,
            houses,
            reveal_viewers,
            path_grid_slot,
            resolved_terrain,
            dirty_cells,
            power_states,
            triggers,
            context,
            false,
            Some(&[owner]),
            false,
        );
    }
}

pub(super) fn walk_map_sight(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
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
    mut context: UninitContext<'_>,
    release: bool,
    only_viewers: Option<&[InternedId]>,
    skip_buildings: bool,
) {
    let count = substrate.entities.techno_registry_len();
    let clients = fog_clients_current_first(session, &*houses, reveal_viewers);

    let viewers: Vec<_> = only_viewers
        .unwrap_or(houses.order())
        .iter()
        .copied()
        .filter(|viewer| clients.contains(viewer))
        .collect();
    let config = sight_reveal_config(
        playfield_bounds,
        playfield_size_height,
        &*houses,
        context.rules(),
    );
    let network = session.execution_topology().is_lockstep();

    enum Followup {
        SightAndGap(usize),
        AlliedSight(usize),
        RevealToAll(usize),

        Gaps(std::ops::Range<usize>),
    }
    let mut callback_viewers = Vec::with_capacity(viewers.len());
    let mut followups: Vec<Followup> = Vec::with_capacity(viewers.len());
    for ordinal in 0..count {
        let Some(id) = substrate.entities.techno_registry_at(ordinal) else {
            break;
        };
        let current = session.current_house();

        callback_viewers.clear();
        followups.clear();
        let Some(entity) = substrate.entities.get(id) else {
            continue;
        };
        let structure = entity.category() == EntityCategory::Structure;
        if !crate::sim::world::Simulation::in_ally_bracket_walk(entity)
            || (skip_buildings && structure)
        {
            continue;
        }

        let owner = entity.owner();
        let human_viewer = if network {
            Some(owner).filter(|owner| houses.get(owner).is_some_and(|house| house.is_human()))
        } else {
            current.filter(|_| house_is_human_player(session, &*houses, owner))
        }
        .and_then(|human| viewers.iter().position(|&viewer| viewer == human));

        let human_viewer = human_viewer.map(|index| {
            (
                index,
                techno_discovered_by_viewer(
                    &substrate.entities,
                    session,
                    &*houses,
                    id,
                    viewers[index],
                ),
            )
        });
        if structure {
            let mut reveal_to_all = None;
            for (index, &viewer) in viewers.iter().enumerate() {
                let human = human_viewer.is_some_and(|(human, _)| human == index);
                if human_viewer == Some((index, false)) {
                    continue;
                }
                let allied = !human
                    && takes_allied_building_arm(interner, alliances, entity, viewer, &config);
                let followup = if human || allied {
                    callback_viewers.push(viewer);
                    if allied {
                        Followup::AlliedSight(index)
                    } else {
                        Followup::SightAndGap(index)
                    }
                } else if !release
                    && clients.contains(&viewer)
                    && *reveal_to_all.get_or_insert_with(|| {
                        interner
                            .object_type(entity.type_ref(), context.rules())
                            .is_some_and(|object| object.reveal_to_all)
                    })
                {
                    Followup::RevealToAll(index)
                } else {
                    match followups.last_mut() {
                        Some(Followup::Gaps(gaps)) if gaps.end == index => {
                            gaps.end += 1;
                            continue;
                        }
                        _ => Followup::Gaps(index..index + 1),
                    }
                };
                followups.push(followup);
            }
        } else {

            match human_viewer {
                Some((index, discovered)) => {
                    followups.push(Followup::Gaps(0..index));
                    if discovered {
                        callback_viewers.push(viewers[index]);
                        followups.push(Followup::SightAndGap(index));
                    }
                    followups.push(Followup::Gaps(index + 1..viewers.len()));
                }
                None => followups.push(Followup::Gaps(0..viewers.len())),
            }
        }

        if !callback_viewers.is_empty() {
            if release {
                release_object_sight_event(
                    object_placement_scope_depth,
                    &substrate.occupancy,
                    &mut substrate.entities,
                    &mut substrate.discovery_follow_ups,
                    interner,
                    session,
                    fog,
                    alliances,
                    houses,
                    path_grid_slot,
                    resolved_terrain.as_ref(),
                    dirty_cells,
                    power_states,
                    triggers,
                    id,
                    &callback_viewers,
                    &config,
                    context.reborrow(),
                    current,
                );
            } else {
                let heights =
                    sight_height_grid(&*fog, path_grid_slot, resolved_terrain.as_ref(), &config);
                update_object_sight_for_viewers(
                    object_placement_scope_depth,
                    &substrate.occupancy,
                    &mut substrate.entities,
                    &mut substrate.discovery_follow_ups,
                    interner,
                    session,
                    fog,
                    alliances,
                    houses,
                    resolved_terrain.as_ref(),
                    dirty_cells,
                    power_states,
                    triggers,
                    id,
                    0,
                    &callback_viewers,
                    &config,
                    Some(&heights),
                    context.reborrow(),
                );
            }
        }
        for followup in followups.drain(..) {
            match followup {
                Followup::SightAndGap(index) | Followup::AlliedSight(index) => {
                    let viewer = viewers[index];
                    if !release {
                        refresh_object_sight_border_on(
                            &substrate.entities,
                            session,
                            &mut *fog,
                            &*houses,
                            reveal_viewers,
                            resolved_terrain,
                            id,
                            Some(viewer),
                            context.reborrow(),
                        );
                    }

                    if matches!(followup, Followup::SightAndGap(_)) {
                        refresh_map_callback_gap(
                            &mut *substrate,
                            interner,
                            &mut *fog,
                            alliances,
                            &*houses,
                            resolved_terrain,
                            &*power_states,
                            session.binary_frame(),
                            id,
                            viewer,
                            !release,
                            context.rules(),
                        );
                    }
                }
                Followup::RevealToAll(index) => {

                    let viewer = viewers[index];
                    reveal_sight_for_house(
                        playfield_bounds,
                        playfield_size_height,
                        object_placement_scope_depth,
                        &substrate.occupancy,
                        &mut substrate.entities,
                        &mut substrate.discovery_follow_ups,
                        interner,
                        session,
                        fog,
                        houses,
                        path_grid_slot,
                        resolved_terrain.as_ref(),
                        dirty_cells,
                        power_states,
                        triggers,
                        id,
                        viewer,
                        context.reborrow(),
                    );
                    refresh_object_sight_border_on(
                        &substrate.entities,
                        session,
                        &mut *fog,
                        &*houses,
                        reveal_viewers,
                        resolved_terrain,
                        id,
                        Some(viewer),
                        context.reborrow(),
                    );
                }

                Followup::Gaps(gaps) => refresh_map_callback_gaps(
                    &mut *substrate,
                    interner,
                    &mut *fog,
                    alliances,
                    &*houses,
                    resolved_terrain,
                    &*power_states,
                    session.binary_frame(),
                    id,
                    &viewers[gaps],
                    !release,
                    context.rules(),
                ),
            }
        }
    }
}

pub(crate) fn sight_height_grid(
    fog: &FogState,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    config: &vision::VisionConfig,
) -> SightHeights {
    if !config.reveal_by_height() {
        return SightHeights(SightLevels::Flat);
    }
    if let Some(grid) = path_grid_snapshot(path_grid_slot) {
        return SightHeights(SightLevels::Published(grid));
    }

    match resolved_terrain {
        Some(terrain) if (terrain.width(), terrain.height()) == (fog.width(), fog.height()) => {
            SightHeights(SightLevels::Terrain)
        }
        _ => SightHeights(SightLevels::Flat),
    }
}

impl Simulation {

    pub(super) fn passes_alternate_reveal_gates(
        entity: &crate::sim::game_entity::GameEntity,
        config: &vision::VisionConfig,
    ) -> bool {
        entity.in_playfield() && !config.passive_owner(entity.owner())
    }
}

fn current_house_sight_footprint(
    interner: &StringInterner,
    fog: &FogState,
    terrain: Option<&ResolvedTerrainGrid>,
    entity: &crate::sim::game_entity::GameEntity,
    current: crate::sim::intern::InternedId,
    config: &vision::VisionConfig,
    height_grid: Option<&SightHeights>,
    rules: &RuleSet,
) -> Option<vision::SightAdmission> {
    if !crate::sim::world::Simulation::passes_alternate_reveal_gates(entity, config) {
        return None;
    }
    let ability = config.sight_ability(entity, interner, rules);
    vision::entity_sight_admission(
        fog,
        entity,
        current,
        config,
        height_grid.and_then(|heights| heights.cell_levels(terrain)),
        terrain,
        ability,
        None,
    )
}

pub(crate) fn reveal_sight_to_current_house(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    stable_id: u64,
    mut context: UninitContext<'_>,
    only_viewer: Option<InternedId>,
) {
    let viewers = only_viewer.map_or_else(
        || fog_clients_current_first(session, &*houses, reveal_viewers),
        |viewer| vec![viewer],
    );
    for viewer in viewers {
        if session.execution_topology().is_lockstep()
            && entities
                .get(stable_id)
                .is_some_and(|entity| entity.owner() == viewer)
        {
            continue;
        }
        reveal_sight_for_house(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            occupancy,
            entities,
            discovery_follow_ups,
            interner,
            session,
            fog,
            houses,
            path_grid_slot,
            terrain,
            dirty_cells,
            power_states,
            triggers,
            stable_id,
            viewer,
            context.reborrow(),
        );
    }
}

fn reveal_sight_for_house(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    stable_id: u64,
    current: crate::sim::intern::InternedId,
    context: UninitContext<'_>,
) {
    let rules = context.rules();
    let Some(entity) = entities.get(stable_id) else {
        return;
    };
    let source_owner = entity.owner();
    let config = sight_reveal_config(playfield_bounds, playfield_size_height, &*houses, rules);
    let height_grid = sight_height_grid(&*fog, path_grid_slot, terrain, &config);
    let Some(footprint) = current_house_sight_footprint(
        interner,
        &*fog,
        terrain,
        entity,
        current,
        &config,
        Some(&height_grid),
        rules,
    ) else {
        return;
    };

    fog.retain_source_sight(stable_id, current, source_owner, &footprint);
    if footprint.radius == 0 {
        return;
    }
    if !fog.holds_alternate_sight(stable_id, current) {
        fog.retain_sight_admission(stable_id, current, footprint.clone(), true);
    }
    walk_source_sight(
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
        current,
        &footprint,
        false,
        &config,
        Some(&height_grid),
        context,
        Some(current),
    );
}

pub(crate) fn rereveal_sight_to_current_house(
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
    skip_owner: bool,
) {

    let mut clients = fog_clients_current_first(session, &*houses, reveal_viewers);
    for viewer in fog.alternate_sight_viewers(stable_id) {
        if !clients.contains(&viewer) {
            clients.push(viewer);
        }
    }
    for &client in &clients {
        if session.execution_topology().is_lockstep()
            && skip_owner
            && entities
                .get(stable_id)
                .is_some_and(|entity| entity.owner() == client)
        {
            continue;
        }
        rereveal_sight_for_house(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            occupancy,
            entities,
            discovery_follow_ups,
            interner,
            session,
            fog,
            houses,
            path_grid_slot,
            terrain,
            dirty_cells,
            power_states,
            triggers,
            stable_id,
            client,
            rules,
        );
    }

    let remaining: Vec<_> = fog
        .source_sight_viewers(stable_id)
        .filter(|viewer| !clients.contains(viewer))
        .collect();
    if !remaining.is_empty() {
        let config = sight_reveal_config(playfield_bounds, playfield_size_height, &*houses, rules);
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
            stable_id,
            &remaining,
            &config,
            UninitContext::new(rules),
            session.current_house(),
        );
    }
}

fn rereveal_sight_for_house(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    stable_id: u64,
    current: crate::sim::intern::InternedId,
    rules: &RuleSet,
) {
    let config = sight_reveal_config(playfield_bounds, playfield_size_height, &*houses, rules);
    if !entities.get(stable_id).is_some_and(|entity| {
        crate::sim::world::Simulation::passes_alternate_reveal_gates(entity, &config)
    }) {
        return;
    }
    let footprint = match fog.clear_sight_latch(stable_id, current) {
        Some(footprint) => Some(footprint),
        None => {
            let height_grid = sight_height_grid(&*fog, path_grid_slot, terrain, &config);
            let entity = entities.get(stable_id).unwrap();
            current_house_sight_footprint(
                interner,
                &*fog,
                terrain,
                entity,
                current,
                &config,
                Some(&height_grid),
                rules,
            )
        }
    };
    let Some(footprint) = footprint.filter(|footprint| footprint.radius != 0) else {
        return;
    };
    fog.take_sight_admission(stable_id, current, true);
    let heights = sight_height_grid(&*fog, path_grid_slot, terrain, &config);
    walk_source_sight(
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
        current,
        &footprint,
        true,
        &config,
        Some(&heights),
        UninitContext::new(rules),
        Some(current),
    );
}

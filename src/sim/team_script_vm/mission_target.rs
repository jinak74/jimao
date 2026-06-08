use super::*;

impl Simulation {

    pub(crate) fn team_assign_mission_target(
        &mut self,
        team_id: u64,
        target: Option<TeamTarget>,
        rules: &RuleSet,
    ) {
        team_assign_mission_target(
            self.playfield_bounds(),
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &mut self.team_script_vm,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            team_id,
            target,
            rules,
        )
    }
}

pub(crate) fn team_assign_mission_target(
    playfield_bounds_owner: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    teams: &mut TeamScriptVm,
    houses: &Houses,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    team_id: u64,
    target: Option<TeamTarget>,
    rules: &RuleSet,
) {
    let Some(team) = teams.teams.get(&team_id) else {
        return;
    };
    let old = team.mission_target;

    let members = teams.copy_members(team_id);
    'walk: {
        if let Some(old) = old
            && !target.is_some_and(|new| {
                NavTargetRef::from(old.target_kind())
                    .same_pointer(new.target_kind().into(), resolved_terrain)
            })
        {
            for &member in &members {
                let Some(entity) = entities.get(member) else {
                    continue;
                };

                let aimed = entity.attack_target.target().is_some_and(|attack| {
                    NavTargetRef::from(attack)
                        .same_pointer(old.target_kind().into(), resolved_terrain)
                });
                let moving = entity.navigation.nav_com().is_some_and(|nav| {
                    nav.same_pointer(old.target_kind().into(), resolved_terrain)
                });
                if aimed || moving {
                    team_member_queue_mission(
                        occupancy,
                        &mut *entities,
                        interner,
                        houses,
                        resolved_terrain,
                        session.binary_frame(),
                        member,
                        MissionType::Guard,
                        rules,
                    );
                    if moving {
                        team_member_set_destination(
                            &*entities,
                            &mut *call_follow_ups,
                            voxel_anims,
                            interner,
                            terrain_objects,
                            session,
                            alliances,
                            houses,
                            resolved_terrain,
                            overlays,
                            member,
                            None,
                            rules,
                        );
                    }
                    if aimed {
                        team_member_clear_target(
                            &*entities,
                            &mut *call_follow_ups,
                            voxel_anims,
                            interner,
                            terrain_objects,
                            session,
                            alliances,
                            houses,
                            resolved_terrain,
                            overlays,
                            member,
                            rules,
                        );
                    }
                }
            }
        }
        let playfield_bounds = playfield_bounds_owner;
        let Some(team) = teams.teams.get_mut(&team_id) else {
            break 'walk;
        };

        if team.focus.is_none()
            || team
                .focus
                .zip(team.mission_target)
                .is_some_and(|(focus, old)| {
                    NavTargetRef::from(focus.target_kind())
                        .same_pointer(old.target_kind().into(), resolved_terrain)
                })
        {
            team.focus = target;
        }
        team.mission_target = target;
        if let Some(cell @ TeamTarget::Cell { x, y }) = target {

            let in_playfield = resolved_terrain.map_or_else(
                || {
                    crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                        (i32::from(x), i32::from(y)),
                        playfield_bounds,
                        None,
                    )
                },
                |terrain| {
                    let cells = NativeCellQuery::canonical(terrain);
                    crate::sim::cell_rect::retained_cell_is_in_playfield(
                        cell.target_kind()
                            .cell_identity(terrain)
                            .expect("a Cell target has a Cell identity"),
                        playfield_bounds,
                        &cells,
                    )
                },
            );
            team.leaving_map = !in_playfield;
            if !in_playfield {
                for &member in &members {
                    team_member_set_destination(
                        &*entities,
                        &mut *call_follow_ups,
                        voxel_anims,
                        interner,
                        terrain_objects,
                        session,
                        alliances,
                        houses,
                        resolved_terrain,
                        overlays,
                        member,
                        None,
                        rules,
                    );
                }
            } else {

                for &member in &members {
                    entities.wake(member);
                }
            }
        }
    }
    teams.restore_member_ids(members);
}

pub(crate) fn team_fire_once_complete(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    teams: &mut TeamScriptVm,
    houses: &Houses,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    firer: u64,
    rules: &RuleSet,
) {
    let Some(team_id) = teams.member_team.get(&firer).copied() else {
        return;
    };
    team_assign_mission_target(
        playfield_bounds,
        occupancy,
        entities,
        call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        teams,
        houses,
        terrain,
        overlays,
        team_id,
        None,
        rules,
    );

    let vm = &mut *teams;
    if let Some(team_id) = vm.member_team.get(&firer)
        && let Some(team) = vm.teams.get_mut(team_id)
    {
        team.advance_pending = true;
    }
}

pub(crate) fn team_scan_limit(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    teams: &mut TeamScriptVm,
    houses: &Houses,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    team_id: u64,
    rules: &RuleSet,
) {
    team_assign_mission_target(
        playfield_bounds,
        occupancy,
        entities,
        call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        teams,
        houses,
        terrain,
        overlays,
        team_id,
        None,
        rules,
    );
    let members: Vec<u64> = teams
        .teams
        .get(&team_id)
        .map(|team| team.members().collect())
        .unwrap_or_default();
    for member in members {
        team_member_clear_target(
            &*entities,
            &mut *call_follow_ups,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            alliances,
            houses,
            terrain,
            overlays,
            member,
            rules,
        );
        if let Some(entity) = entities.get_mut(member) {
            entity
                .seldom
                .foot_retarget_after_stop
                .mark_stopped_cannot_fire();
        }
    }
}

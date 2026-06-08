use super::*;

impl Simulation {

    pub(in crate::sim::team_script_vm) fn team_coordinate_move(
        &mut self,
        team_id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let vm = &mut *self.team_script_vm;
        let Some(team) = vm.teams.get_mut(&team_id) else {
            return;
        };
        if team.members.is_empty() {
            return;
        }
        if team.focus.is_none() {
            team.focus = team.mission_target;
        }
        let Some(focus) = team.focus else {
            return;
        };
        let aggressive = team
            .team_type_id
            .and_then(|id| vm.team_types.get(&id))
            .is_some_and(|definition| definition.aggressive);
        let next_action =
            script_action_at(vm.scripts.get(&team.script_id), team.cursor.wrapping_add(1))
                .map_or(-1, |action| action.action_id);

        let members = vm.copy_members(team_id);
        'walk: {
            let mut finished = true;
            let mut found = false;

            for (position, &member) in members.iter().enumerate() {
                let vm = &self.team_script_vm;
                let Some(team) = vm.teams.get(&team_id) else {
                    break 'walk;
                };
                let Some(mut entity) = self.substrate.entities.get(member) else {
                    continue;
                };
                let mut initiated = team.member_initiated(position, member);
                let mut stray = team.stray(vm, rules);
                if member_awaits_join_up(entity, initiated, self.object_placement_scope_active()) {
                    if self.team_member_join_up(team_id, position, member, rules, frame_effects) {
                        finished = false;
                    }
                    let Some(joining) = self.substrate.entities.get(member) else {
                        continue;
                    };
                    entity = joining;
                    initiated =
                        team_member_initiated(&self.team_script_vm, team_id, position, member);
                    stray = team_stray(&self.team_script_vm, team_id, rules);
                }
                let unload = MissionType::Unload as i32;
                let unloading = entity.mission.effective().raw() == unload
                    || entity.mission.queued().raw() == unload;
                if unloading {
                    finished = false;
                }
                if unloading
                    || !member_is_live_joined(
                        entity,
                        initiated,
                        self.object_placement_scope_active(),
                    )
                {
                    continue;
                }
                let terrain = self.resolved_terrain.as_ref();
                if crate::sim::movement::air_movement::is_high_flying(
                    entity,
                    terrain,
                    Some((rules, &self.interner)),
                ) {
                    stray = stray.wrapping_mul(2);
                }
                found = true;
                let aircraft = entity.category() == EntityCategory::Aircraft;
                let distance = team_member_distance(
                    &self.substrate.entities,
                    &self.substrate.voxel_anims,
                    &self.terrain_objects,
                    self.resolved_terrain.as_ref(),
                    entity,
                    Some(focus),
                );
                let mut near = distance <= stray;
                if near
                    && crate::sim::movement::air_movement::current_fly_height(entity, terrain) < 0
                    && next_action != 3
                {
                    near = false;
                }
                if near && aircraft && position_world_coord(&entity.position).z > 0 {

                    let same_cell = self.resolved_terrain.as_ref().map_or_else(
                        || {
                            NavTargetRef::cell(entity.position.rx(), entity.position.ry())
                                .same_pointer(focus.target_kind().into(), None)
                        },
                        |terrain| {
                            let cells = NativeCellQuery::canonical(terrain);
                            let coord = object_get_coords(entity, Some(terrain));
                            let current = cells.lookup_world(coord.x, coord.y);
                            focus.target_kind().cell_identity(terrain) == Some(current)
                        },
                    );
                    if !same_cell && next_action != 3 {
                        near = false;
                    }
                }
                if near {
                    if entity.mission.effective() == MissionId::from_known(MissionType::Move) {
                        let still_moving = entity.navigation.nav_com().is_some_and(|nav| {
                            team_member_distance(
                                &self.substrate.entities,
                                &self.substrate.voxel_anims,
                                &self.terrain_objects,
                                self.resolved_terrain.as_ref(),
                                entity,
                                Some(nav_target(nav)),
                            ) > rules.general.close_enough
                                || crate::sim::movement::motion_query::is_moving(entity)
                                    == Some(true)
                        });
                        if !still_moving && entity.attack_target.target().is_none() {
                            team_member_set_destination(
                                &self.substrate.entities,
                                &mut self.substrate.call_follow_ups,
                                &self.substrate.voxel_anims,
                                &self.interner,
                                &self.terrain_objects,
                                &self.session,
                                &self.house_alliances,
                                &self.houses,
                                self.resolved_terrain.as_ref(),
                                self.overlay_grid.as_ref(),
                                member,
                                None,
                                rules,
                            );
                            self.apply_call_follow_ups(rules, frame_effects);
                            crate::sim::world::enter_idle_mode(
                                self,
                                member,
                                rules,
                                registry,
                                frame_effects,
                            );
                            let Some(idle) = self.substrate.entities.get(member) else {
                                continue;
                            };
                            entity = idle;
                        }
                    }
                } else {
                    if aggressive && entity.attack_target.target().is_some() {
                        if !entity.seldom.tesla_charger.is_active() {
                            continue;
                        }

                        team_member_clear_target(
                            &self.substrate.entities,
                            &mut self.substrate.call_follow_ups,
                            &self.substrate.voxel_anims,
                            &self.interner,
                            &self.terrain_objects,
                            &self.session,
                            &self.house_alliances,
                            &self.houses,
                            self.resolved_terrain.as_ref(),
                            self.overlay_grid.as_ref(),
                            member,
                            rules,
                        );
                        self.apply_call_follow_ups(rules, frame_effects);
                        let Some(recalled) = self.substrate.entities.get(member) else {
                            continue;
                        };
                        entity = recalled;
                    }
                    if entity.mission.effective() != MissionId::from_known(MissionType::Move) {
                        team_member_queue_mission(
                            &self.substrate.occupancy,
                            &mut self.substrate.entities,
                            &self.interner,
                            &self.houses,
                            self.resolved_terrain.as_ref(),
                            self.session.binary_frame(),
                            member,
                            MissionType::Move,
                            rules,
                        );
                        team_member_commence(
                            &mut self.substrate,
                            &self.interner,
                            &self.houses,
                            self.resolved_terrain.as_ref(),
                            self.session.binary_frame(),
                            member,
                            rules,
                        );
                        let Some(moving) = self.substrate.entities.get(member) else {
                            continue;
                        };
                        entity = moving;
                    }
                    if entity.navigation.nav_com().is_none() {
                        team_member_set_destination(
                            &self.substrate.entities,
                            &mut self.substrate.call_follow_ups,
                            &self.substrate.voxel_anims,
                            &self.interner,
                            &self.terrain_objects,
                            &self.session,
                            &self.house_alliances,
                            &self.houses,
                            self.resolved_terrain.as_ref(),
                            self.overlay_grid.as_ref(),
                            member,
                            Some(focus),
                            rules,
                        );
                        self.apply_call_follow_ups(rules, frame_effects);
                        let Some(sent) = self.substrate.entities.get(member) else {
                            continue;
                        };
                        entity = sent;
                    }
                    let balloon_hover = self
                        .object_type(entity.type_ref(), rules)
                        .is_some_and(|object| object.balloon_hover);
                    let resend = entity.navigation.nav_com().is_some_and(|nav| {
                        !nav.same_pointer(
                            focus.target_kind().into(),
                            self.resolved_terrain.as_ref(),
                        ) && (balloon_hover
                            || (aircraft
                                && self.resolved_terrain.as_ref().map_or_else(
                                    || {
                                        nav.same_pointer(
                                            NavTargetRef::cell(
                                                entity.position.rx(),
                                                entity.position.ry(),
                                            ),
                                            None,
                                        )
                                    },
                                    |terrain| {

                                        let cells = NativeCellQuery::canonical(terrain);
                                        let current =
                                            crate::sim::movement::ground_pose::query_object_cell(
                                                &cells,
                                                position_world_coord(&entity.position),
                                            );
                                        crate::sim::combat::TargetKind::from(nav)
                                            .cell_identity(terrain)
                                            == Some(current)
                                    },
                                )))
                    }) || (entity.navigation.nav_com().is_none() && balloon_hover);
                    finished = false;
                    if resend {
                        team_member_set_destination(
                            &self.substrate.entities,
                            &mut self.substrate.call_follow_ups,
                            &self.substrate.voxel_anims,
                            &self.interner,
                            &self.terrain_objects,
                            &self.session,
                            &self.house_alliances,
                            &self.houses,
                            self.resolved_terrain.as_ref(),
                            self.overlay_grid.as_ref(),
                            member,
                            Some(focus),
                            rules,
                        );
                        self.apply_call_follow_ups(rules, frame_effects);
                        let Some(resent) = self.substrate.entities.get(member) else {
                            continue;
                        };
                        entity = resent;
                    }
                }
                let nav = entity.navigation.nav_com();

                let aircraft_on_it = aircraft
                    && self.resolved_terrain.as_ref().map_or_else(
                        || {
                            nav.is_some_and(|nav| {
                                nav.same_pointer(
                                    NavTargetRef::cell(entity.position.rx(), entity.position.ry()),
                                    None,
                                )
                            })
                        },
                        |terrain| {
                            let cells = NativeCellQuery::canonical(terrain);
                            let current = crate::sim::movement::ground_pose::query_object_cell(
                                &cells,
                                position_world_coord(&entity.position),
                            );
                            nav.is_some_and(|nav| {
                                crate::sim::combat::TargetKind::from(nav).cell_identity(terrain)
                                    == Some(current)
                            })
                        },
                    );
                if nav.is_some() {
                    let balloon_hover = self
                        .object_type(entity.type_ref(), rules)
                        .is_some_and(|object| object.balloon_hover);
                    if !aircraft_on_it && !(balloon_hover && distance < stray) {
                        finished = false;
                    }
                }
            }
            if let Some(team) = self.team_script_vm.teams.get_mut(&team_id)
                && found
                && finished
                && team.formed
            {
                team.advance_pending = true;
            }
        }
        self.team_script_vm.restore_member_ids(members);
    }
}

pub(in crate::sim::team_script_vm) fn team_quarry_threat(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    teams: &TeamScriptVm,
    houses: &Houses,
    scan_batch_slot: &mut Option<ScanBatch>,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    team_id: u64,
    leader: u64,
    quarry: i32,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> Option<crate::sim::combat::TargetKind> {
    let mission = team_quarry_mission(teams, team_id, quarry);
    crate::sim::world::direct_greatest_threat(
        playfield_bounds,
        playfield_size_height,
        substrate,
        interner,
        type_tech_levels,
        terrain_objects,
        session,
        rng,
        fog,
        alliances,
        active_wave_links,
        teams,
        houses,
        scan_batch_slot,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        power_states,
        rules,
        registry,
        leader,
        mission,
    )
}

pub(in crate::sim::team_script_vm) fn team_quarry_mission(
    teams: &TeamScriptVm,
    team_id: u64,
    quarry: i32,
) -> ScanMission {
    let vm = teams;
    let only_target_house_enemy = vm
        .teams
        .get(&team_id)
        .and_then(|team| team.team_type_id)
        .and_then(|id| vm.team_type_ini.get(&id))
        .is_some_and(|metadata| metadata.only_target_house_enemy);
    ScanMission::Quarry {
        mask: quarry_mask(quarry),
        only_target_house_enemy,
    }
}

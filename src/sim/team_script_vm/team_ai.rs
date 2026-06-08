use crate::map::entities::EntityCategory;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::ScanMission;
use crate::sim::components::DriveCoord;
use crate::sim::game_entity::GameEntity;
use crate::sim::trigger_runtime::TeamTagOrder;

use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;

use super::{TeamScriptState, TeamTarget, script_action_at};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::in_range::techno_can_fire_at_target;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::foot_nearby_location;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::house_threat::house_threat_at_cell;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::ground_pose::object_distance_to;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::actions::patrol_scan_due;
use crate::sim::team_script_vm::actions::team_leader;
use crate::sim::team_script_vm::follow_friendlies::team_follow_friendly_center;
use crate::sim::team_script_vm::orders::team_member_clear_target;
use crate::sim::team_script_vm::orders::team_member_queue_mission;
use crate::sim::team_script_vm::orders::team_member_set_destination;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::ScanBatch;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::answer_batched_direct_scans;
use crate::sim::world::finish_batched_scans;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::mover_can_enter;
use crate::sim::world::owner_is_human;

const RELAXED_STRAY_ACTIONS: [i32; 2] = [0x35, 0x36];

const TEAM_UPDATE_PERIOD: u32 = 4;

#[cfg(all(test, tests_sim_t_z))]
#[path = "guard_slower_tests.rs"]
mod guard_slower_tests;

#[cfg(all(test, tests_sim_t_z))]
#[path = "retreat_tests.rs"]
mod retreat_tests;

#[cfg(all(test, tests_sim_t_z))]
#[path = "cadence_tests.rs"]
mod cadence_tests;

pub(super) fn member_is_live(entity: &GameEntity, placement_scope_active: bool) -> bool {
    entity.lifecycle.object_alive()
        && entity.health.current() != 0
        && (placement_scope_active || !entity.lifecycle.in_limbo())
}

pub(super) fn member_is_live_joined(
    entity: &GameEntity,
    initiated: bool,
    placement_scope_active: bool,
) -> bool {
    member_is_live(entity, placement_scope_active)
        && (initiated || entity.category() == EntityCategory::Aircraft)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct CenterSample {
    pub(super) id: u64,

    pub(super) xy: [i32; 2],

    pub(super) doubled: bool,

    pub(super) naval_transport: bool,
}

pub(super) fn center_sample(
    entity: &GameEntity,
    initiated: bool,
    doubled: bool,
    naval_transport: bool,
    placement_scope_active: bool,
) -> Option<CenterSample> {
    (member_is_live_joined(entity, initiated, placement_scope_active) && entity.in_playfield())
        .then(|| CenterSample {
            id: entity.stable_id(),
            xy: crate::sim::movement::ground_pose::position_world_xy(&entity.position),
            doubled,
            naval_transport,
        })
}

pub(super) fn center_of(
    samples: impl IntoIterator<Item = CenterSample>,
    focus: Option<[i32; 2]>,
    ares: bool,
    jim_only_map: bool,
) -> Option<([i32; 2], Option<u64>)> {
    let mut sum = [0i32; 2];
    let mut count = 0i32;
    let mut closest = None;
    let mut closest_distance = 0i64;
    for sample in samples {
        for _ in 0..if sample.doubled { 2 } else { 1 } {
            sum[0] = sum[0].wrapping_add(sample.xy[0]);
            sum[1] = sum[1].wrapping_add(sample.xy[1]);
            count += 1;
        }
        if sample.naval_transport {
            continue;
        }
        let distance = focus.map_or(0, |focus| {
            crate::util::native_coord::squared_xy_distance_for_map(
                sample.xy,
                focus,
                ares,
                jim_only_map,
            )
        });
        if closest_distance == 0 || distance < closest_distance {
            closest_distance = distance;
            closest = Some(sample.id);
        }
    }
    (count != 0).then(|| ([sum[0] / count, sum[1] / count], closest))
}

fn first_weapon_armed(interner: &StringInterner, entity: &GameEntity, rules: &RuleSet) -> bool {
    interner
        .object_type(entity.type_ref(), rules)
        .and_then(|object| {
            crate::sim::combat::combat_weapon::weapon_for_index(object, entity.veterancy.rank(), 0)
                .and_then(|record| record.weapon_id)
        })
        .is_some()
}

pub(super) fn member_awaits_join_up(
    entity: &GameEntity,
    initiated: bool,
    placement_scope_active: bool,
) -> bool {
    member_is_live(entity, placement_scope_active) && !initiated
}

impl TeamScriptState {

    pub(crate) fn current_action(&self, vm: &super::TeamScriptVm) -> i32 {
        script_action_at(vm.scripts.get(&self.script_id), self.cursor)
            .map_or(-1, |action| action.action_id)
    }

    pub(super) fn stray(&self, vm: &super::TeamScriptVm, rules: &RuleSet) -> i32 {
        if RELAXED_STRAY_ACTIONS.contains(&self.current_action(vm)) {
            rules.general.relaxed_stray
        } else {
            rules.general.stray
        }
    }

    pub(super) fn waits_out_suspension(&self, frame: i32) -> bool {
        self.suspended && self.suspend_timer.remaining(frame) != 0
    }

    pub(super) fn guard_over(&self, frame: i32) -> bool {
        self.guard_timer.remaining(frame) == 0
    }
}

impl Simulation {

    pub(crate) fn run_team_ai_pass(
        &mut self,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let unfilled_team_timeout = self
            .session
            .rule_policy()
            .unfilled_team_timeout(rules.general.dissolve_unfilled_team_delay);
        let teams: Vec<u64> = self.team_script_vm.teams.keys().copied().collect();
        if self.target_scans_batched() {
            let leaders = due_patrol_leaders(
                self.object_placement_scope_depth(),
                &self.substrate.entities,
                &self.interner,
                &self.team_script_vm,
                &self.scan_batch,
                self.session.binary_frame(),
                rules,
            );
            answer_batched_direct_scans(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.display,
                &self.substrate.occupancy,
                &self.substrate.raw_cell_occupation,
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.interner,
                &self.type_tech_levels,
                &self.terrain_objects,
                &self.session,
                &self.scenario_rng,
                &self.fog,
                &self.house_alliances,
                &self.active_wave_links,
                &self.team_script_vm,
                &self.houses,
                &mut self.scan_batch,
                self.zone_grid.as_ref(),
                self.path_grid.as_deref(),
                self.resolved_terrain.as_ref(),
                self.overlay_grid.as_ref(),
                &self.power_states,
                &leaders,
                ScanMission::Guard,
                rules,
                registry,
            );
        }
        for team_id in teams {
            let Some(team) = self.team_script_vm.teams.get(&team_id) else {
                continue;
            };
            if team_own_turn(&self.scan_batch, self.session.binary_frame(), team_id)
                || !team_update_can_wait(&self.session, &self.team_script_vm, &self.houses, team)
            {
                self.team_ai(
                    team_id,
                    rules,
                    registry,
                    frame_effects,
                    unfilled_team_timeout,
                );
            }
        }
        finish_batched_scans(&mut self.scan_batch);
    }
}

pub(super) fn team_update_period(scan_batch_slot: &Option<ScanBatch>) -> Option<u32> {
    scan_batch_slot.is_some().then_some(TEAM_UPDATE_PERIOD)
}

pub(super) fn team_own_turn(
    scan_batch_slot: &Option<ScanBatch>,
    binary_frame: u32,
    team_id: u64,
) -> bool {
    team_update_period(scan_batch_slot).is_none_or(|period| {
        (u64::from(binary_frame) + team_id % u64::from(period)) % u64::from(period) == 0
    })
}

fn team_update_can_wait(
    session: &ScenarioSession,
    teams: &crate::sim::team_script_vm::TeamScriptVm,
    houses: &Houses,
    team: &TeamScriptState,
) -> bool {
    let frame = session.binary_frame() as i32;
    if team.suspended {
        return team.waits_out_suspension(frame);
    }
    if !team.formed
        || team_recruits(session, teams, houses, team)
        || team.altered
        || team.reforming
        || team.advance_pending
        || team.retarget
    {
        return false;
    }
    match team.current_action(teams) {
        5 => !team.guard_over(frame),
        0 | 1 | 3 | 4 | 15 | 16 | 22 | 46 | 47 | 48 | 53 | 54 | 58 | 59 => team.focus.is_some(),
        2 | 11 => true,
        _ => false,
    }
}

pub(super) fn due_patrol_leaders(
    object_placement_scope_depth: u32,
    entities: &EntityStore,
    interner: &StringInterner,
    teams: &crate::sim::team_script_vm::TeamScriptVm,
    scan_batch_slot: &Option<ScanBatch>,
    binary_frame: u32,
    rules: &RuleSet,
) -> Vec<u64> {
    let frame = binary_frame as i32;
    let vm = teams;
    vm.teams
        .iter()
        .filter(|&(&id, team)| {
            team.formed
                && !team.reforming
                && !team.under_strength
                && !team.waits_out_suspension(frame)
                && !team.advance_pending
                && team.current_action(vm) == 16
                && patrol_scan_due(scan_batch_slot, binary_frame, id, rules) == Some(true)
        })
        .filter_map(|(&id, _)| {
            team_leader(
                object_placement_scope_depth,
                entities,
                interner,
                teams,
                id,
                rules,
            )
        })
        .collect()
}

impl Simulation {

    fn team_ai(
        &mut self,
        team_id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
        unfilled_team_timeout: Option<i32>,
    ) {
        let current_frame = self.session.binary_frame() as i32;

        let Some(team) = self.team_script_vm.teams.get_mut(&team_id) else {
            return;
        };

        if team.waits_out_suspension(current_frame) {
            return;
        }
        team.suspended = false;

        if team.altered && !self.team_recalc(team_id, rules, registry, frame_effects) {
            return;
        }
        let Some(team) = self.team_script_vm.teams.get(&team_id) else {
            return;
        };
        if team.formed && team.under_strength {
            self.team_under_strength_retreat(team_id, rules, registry, frame_effects);
        }
        let vm = &mut self.team_script_vm;
        let Some(team) = vm.teams.get_mut(&team_id) else {
            return;
        };

        if !team.formed && (team.full_strength || team.forced_active) {
            team.formed = true;
            team.has_been_full = true;
            team.under_strength = false;
            if team.reforming || team.forced_active {
                for member in &mut team.members {
                    member.initiated = true;
                }
            }
            team.cursor = -1;
            team.advance_pending = true;
        }
        if team.reforming || team.formed || team.zone.is_none() || team.closest_member.is_none() {
            team_calc_center(
                self.playfield_bounds(),
                self.object_placement_scope_depth(),
                &self.substrate.occupancy,
                &self.substrate.raw_cell_occupation,
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.interner,
                &self.type_tech_levels,
                &self.terrain_objects,
                &self.session,
                &self.debug_tools,
                &self.fog,
                &self.house_alliances,
                &mut self.team_script_vm,
                &self.houses,
                self.resolved_terrain.as_ref(),
                self.overlay_grid.as_ref(),
                &self.ares_firestorm,
                team_id,
                rules,
            );
        }
        self.team_recruit_short_entries(team_id, rules, frame_effects);

        let Some(team) = self.team_script_vm.teams.get(&team_id) else {
            return;
        };

        if team.dissolves(current_frame, unfilled_team_timeout) {

            if team.leaving_map {
                self.raise_team_left_map_tags(
                    TeamTagOrder::Forward,
                    rules,
                    registry,
                    frame_effects,
                );
            }
            self.destroy_team(team_id, rules, frame_effects);
            return;
        }

        let warping = team
            .members
            .first()
            .and_then(|head| self.substrate.entities.get(head.id))
            .is_some_and(GameEntity::is_warping_in);
        if !team.formed {
            self.team_coordinate_move(team_id, rules, registry, frame_effects);
            return;
        }
        if team.reforming || team.under_strength || warping {
            let regrouped = self.team_regroup(team_id, rules, frame_effects);
            if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                team.reforming = !regrouped;
            }
            return;
        }
        self.team_step_script(team_id, rules, registry, frame_effects);
    }
}

pub(super) fn team_recruits(
    session: &ScenarioSession,
    teams: &crate::sim::team_script_vm::TeamScriptVm,
    houses: &Houses,
    team: &TeamScriptState,
) -> bool {
    let reinforce = team
        .team_type_id
        .is_some_and(|team_type| teams.reinforce(team_type));
    (!team.formed || (!team.full_strength && reinforce))
        && !(owner_is_human(session, houses, team.owner) && team.has_been_full)
}

impl Simulation {

    pub(super) fn team_recruit_short_entries(
        &mut self,
        team_id: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if !self.team_script_vm.teams.get(&team_id).is_some_and(|team| {
            team_recruits(&self.session, &self.team_script_vm, &self.houses, team)
        }) {
            return;
        }
        let mut walks = super::membership::RecruitWalks::default();
        let mut slot = 0;
        loop {
            let vm = &self.team_script_vm;
            let Some(team) = vm.teams.get(&team_id) else {
                return;
            };
            let entries = vm.task_force_entries(team);
            let Some(entry) = entries.get(slot) else {
                return;
            };
            if super::membership::entry_short(entry.count, team.slot_counts[slot]) {
                self.team_recruit(team_id, slot, &mut walks, rules, frame_effects);
            }
            slot += 1;
        }
    }

    pub(super) fn team_recalc(
        &mut self,
        team_id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let vm = &mut self.team_script_vm;
        let Some(team) = vm.teams.get(&team_id) else {
            return false;
        };
        let desired = vm
            .task_force_entries(team)
            .iter()
            .fold(0i32, |total, entry| total.wrapping_add(entry.count));
        let reinforce = team
            .team_type_id
            .is_some_and(|team_type| vm.reinforce(team_type));
        let team = vm.teams.get_mut(&team_id).expect("resolved above");
        let was_under_strength = team.under_strength;
        let total = team.members.len() as i32;
        if total <= 0 {
            team.under_strength = true;
            team.full_strength = false;
            team.zone = None;
            if team.has_been_full {
                if team.leaving_map {

                    self.raise_team_left_map_tags(
                        TeamTagOrder::Reverse,
                        rules,
                        registry,
                        frame_effects,
                    );
                }
                self.destroy_team(team_id, rules, frame_effects);
                return false;
            }
        } else {
            team.full_strength = total == desired;
            if team.full_strength {
                team.has_been_full = true;
            }
            team.under_strength = if reinforce {
                if desired > 2 {
                    total <= desired / 3
                } else {
                    total < desired
                }
            } else {
                !team.has_been_full
            };
            team.just_altered = false;
            team.altered = false;
        }
        if was_under_strength != team.under_strength {
            team.reforming = true;
        }
        true
    }
}

pub(crate) fn team_calc_center(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &crate::sim::vision::FogState,
    alliances: &HouseAlliances,
    teams: &mut crate::sim::team_script_vm::TeamScriptVm,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    team_id: u64,
    rules: &RuleSet,
) {
    let vm = &*teams;
    let Some(team) = vm.teams.get(&team_id) else {
        return;
    };

    if team.current_action(vm) == 10 {
        let (zone, closest) = team_follow_friendly_center(
            object_placement_scope_depth,
            entities,
            voxel_anims,
            interner,
            terrain_objects,
            alliances,
            &*teams,
            resolved_terrain,
            team_id,
        );
        if let Some(team) = teams.teams.get_mut(&team_id) {
            team.zone = zone;
            team.closest_member = closest;
        }
        return;
    }
    let guard_slower = team
        .team_type_id
        .and_then(|id| vm.team_type_ini.get(&id))
        .is_some_and(|metadata| metadata.guard_slower);
    let focus = team.focus.map(|focus| {
        team_target_xy(
            entities,
            voxel_anims,
            terrain_objects,
            resolved_terrain,
            focus,
        )
    });
    let samples = team.members.iter().filter_map(|member| {
        let entity = entities.get(member.id)?;
        let naval_transport = interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| object.passengers > 0 && object.naval);
        center_sample(
            entity,
            member.initiated,
            guard_slower && guard_slower_weight(interner, type_tech_levels, entity, rules),
            naval_transport,
            object_placement_scope_active(object_placement_scope_depth),
        )
    });
    let head = team.members.first().map(|member| member.id);
    let (zone, closest) = match center_of(
        samples,
        focus,
        rules.ares(),
        session.map_exceeds_original_size(),
    ) {
        None => (None, None),
        Some((mean, closest)) => {

            let (x, y) = resolved_terrain.map_or(
                ((mean[0] / 256) as i16, (mean[1] / 256) as i16),
                |terrain| {
                    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
                    cells.coord(cells.lookup_world(mean[0], mean[1]))
                },
            );
            let cell = TeamTarget::Cell { x, y };

            if let Some(team) = teams.teams.get_mut(&team_id) {
                team.zone = Some(cell);
            }
            let closest = closest.or(head);
            let zone = match closest {
                Some(member)
                    if team_member_refuses_cell(
                        playfield_bounds,
                        object_placement_scope_depth,
                        occupancy,
                        raw_occupation,
                        entities,
                        interner,
                        terrain_objects,
                        session,
                        debug_tools,
                        fog,
                        alliances,
                        &*teams,
                        houses,
                        resolved_terrain,
                        overlays,
                        ares_firestorm,
                        member,
                        cell,
                        rules,
                    ) =>
                {
                    TeamTarget::Object(member)
                }
                _ => cell,
            };
            (Some(zone), closest)
        }
    };
    if let Some(team) = teams.teams.get_mut(&team_id) {
        team.zone = zone;
        team.closest_member = closest;
    }
}

fn guard_slower_weight(
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    entity: &GameEntity,
    rules: &RuleSet,
) -> bool {
    interner
        .object_type(entity.type_ref(), rules)
        .is_some_and(|object| {
            type_tech_levels.get(object) == -1
                || object.deploys_into.is_some()
                || crate::util::fixed_math::ra2_speed_to_leptons_per_frame(object.speed) <= 13
        })
}

fn team_member_refuses_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &crate::sim::vision::FogState,
    alliances: &HouseAlliances,
    teams: &crate::sim::team_script_vm::TeamScriptVm,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    member: u64,
    cell: TeamTarget,
    rules: &RuleSet,
) -> bool {
    let TeamTarget::Cell { x, y } = cell else {
        return false;
    };
    mover_can_enter(
        playfield_bounds,
        object_placement_scope_depth,
        occupancy,
        raw_occupation,
        entities,
        interner,
        terrain_objects,
        session,
        debug_tools,
        fog,
        alliances,
        teams,
        houses,
        terrain,
        overlays,
        ares_firestorm,
        member,
        (x, y),
        crate::sim::movement::infantry_entry::InfantryEntryArgs::REPAIR,
        crate::sim::movement::infantry_entry::EntryQueryMode::CheckLocomotor,
        rules,
    )
    .is_ok_and(|code| code != 0)
}

impl Simulation {

    pub(super) fn team_regroup(
        &mut self,
        team_id: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        use crate::sim::mission::MissionType;
        if !self.team_script_vm.teams.contains_key(&team_id) {
            return true;
        }

        let members = self.team_script_vm.copy_members(team_id);
        let mut regrouped = true;
        for (position, &member) in members.iter().enumerate() {
            let Some(zone) = self
                .team_script_vm
                .teams
                .get(&team_id)
                .map(|team| team.zone)
            else {
                break;
            };
            let Some(entity) = self.substrate.entities.get(member) else {
                continue;
            };
            if !entity.lifecycle.object_alive() {
                continue;
            }
            self.team_member_join_up(team_id, position, member, rules, frame_effects);
            let Some(entity) = self.substrate.entities.get(member) else {
                continue;
            };
            let initiated = team_member_initiated(&self.team_script_vm, team_id, position, member);
            if !member_is_live_joined(entity, initiated, self.object_placement_scope_active()) {
                continue;
            }
            let stray = team_stray(&self.team_script_vm, team_id, rules);
            let mission = entity.mission.effective().known();
            let area_guarding_target =
                mission == Some(MissionType::AreaGuard) && entity.attack_target.target().is_some();
            if team_member_distance(
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.terrain_objects,
                self.resolved_terrain.as_ref(),
                entity,
                zone,
            ) > stray
                && !area_guarding_target
            {
                if entity.navigation.nav_com().is_some() {
                    continue;
                }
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
                regrouped = false;
                let cell = zone.and_then(|zone| {
                    team_target_cell_of_coord(
                        &self.substrate.entities,
                        &self.substrate.voxel_anims,
                        &self.terrain_objects,
                        self.resolved_terrain.as_ref(),
                        zone,
                    )
                });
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
                    cell,
                    rules,
                );
                self.apply_call_follow_ups(rules, frame_effects);
            } else {
                if mission == Some(MissionType::AreaGuard) {
                    continue;
                }
                team_member_queue_mission(
                    &self.substrate.occupancy,
                    &mut self.substrate.entities,
                    &self.interner,
                    &self.houses,
                    self.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    member,
                    MissionType::Guard,
                    rules,
                );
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
            }
        }
        self.team_script_vm.restore_member_ids(members);
        regrouped
    }

    fn team_under_strength_retreat(
        &mut self,
        team_id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some(team) = self.team_script_vm.teams.get_mut(&team_id) else {
            return;
        };
        team.formed = false;
        team.cursor = -1;
        if team.members.is_empty() {
            team.zone = None;
            return;
        }
        team_calc_center(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.type_tech_levels,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.fog,
            &self.house_alliances,
            &mut self.team_script_vm,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            &self.ares_firestorm,
            team_id,
            rules,
        );
        let Some(team) = self.team_script_vm.teams.get_mut(&team_id) else {
            return;
        };
        if team.zone.is_none() {
            let Some(closest) = team.closest_member else {
                return;
            };
            team.zone = Some(TeamTarget::Object(closest));
        }
        let zone = team.zone.expect("set above");
        let owner = team.owner;
        let mut focus = team_target_cell_of_coord(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.terrain_objects,
            self.resolved_terrain.as_ref(),
            zone,
        );
        let mut best_score = i32::MAX;
        if let Some(house) = self.houses.get(&owner) {

            for &building_id in house.base_projection().buildings() {
                let Some(building) = self.substrate.entities.get(building_id) else {
                    continue;
                };
                if building.lifecycle.in_limbo() {
                    continue;
                }
                let Some(object) = self.object_type(building.type_ref(), rules) else {
                    continue;
                };
                if crate::sim::combat::combat_weapon::get_weapon(
                    building,
                    object,
                    0,
                    &self.substrate.entities,
                    rules,
                    &self.interner,
                )
                .is_some()
                {
                    continue;
                }
                let Some(destination) = team_target_coord(
                    &self.substrate.entities,
                    &self.substrate.voxel_anims,
                    &self.terrain_objects,
                    self.resolved_terrain.as_ref(),
                    TeamTarget::Object(building_id),
                ) else {
                    continue;
                };
                let Some(source) = team_target_coord(
                    &self.substrate.entities,
                    &self.substrate.voxel_anims,
                    &self.terrain_objects,
                    self.resolved_terrain.as_ref(),
                    zone,
                ) else {
                    continue;
                };

                let distance = crate::util::native_x87::sqrt_approx_length([
                    destination.x.wrapping_sub(source.x),
                    destination.z.wrapping_sub(source.z),
                    destination.y.wrapping_sub(source.y),
                ]);
                let target = ((destination.x / 256) as i16, (destination.y / 256) as i16);
                let Ok(threat) = house_threat_at_cell(
                    &self.houses,
                    self.resolved_terrain.as_ref(),
                    owner,
                    target,
                ) else {
                    continue;
                };
                let mut score = distance.wrapping_mul(threat.wrapping_add(1));

                if object.unit_repair {
                    score /= 2;
                }
                if score >= best_score {
                    continue;
                }

                let Some(leader) = team_leader(
                    self.object_placement_scope_depth(),
                    &self.substrate.entities,
                    &self.interner,
                    &self.team_script_vm,
                    team_id,
                    rules,
                ) else {
                    continue;
                };
                let from = ((source.x / 256) as i16, (source.y / 256) as i16);
                let Some((x, y)) = foot_nearby_location(
                    self.playfield_bounds(),
                    self.object_placement_scope_depth(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.debug_tools,
                    &self.fog,
                    &self.house_alliances,
                    &self.team_script_vm,
                    &self.houses,
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    &self.ares_firestorm,
                    leader,
                    from,
                    target,
                    2..4,
                    rules,
                ) else {
                    continue;
                };
                best_score = score;
                focus = Some(TeamTarget::Cell { x, y });
            }
        }

        let focus = match (focus, self.resolved_terrain.as_ref()) {
            (Some(TeamTarget::Cell { x, y }), Some(terrain)) => {
                let (x, y) = terrain.native_cell_coord(terrain.native_cell_identity((x, y)));
                Some(TeamTarget::Cell { x, y })
            }
            _ => focus,
        };
        if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
            team.focus = focus;
        }
        self.team_coordinate_move(team_id, rules, registry, frame_effects);
    }
}

pub(crate) fn team_took_damage(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    teams: &mut crate::sim::team_script_vm::TeamScriptVm,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    member: u64,
    source: Option<u64>,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) {
    let ares = rules.ares_form();
    let Some(source) = source else {
        return;
    };
    let Some(team_id) = teams.member_team.get(&member).copied() else {
        return;
    };
    let vm = &*teams;
    let Some(team) = vm.teams.get(&team_id) else {
        return;
    };
    let definition = team.team_type_id.and_then(|id| vm.team_types.get(&id));
    if definition.is_some_and(|definition| definition.suicide) {
        return;
    }
    let formed = team.formed;
    if formed {
        if team.members.iter().any(|member| member.id == source) {
            return;
        }
        let Some(head) = team.members.first().and_then(|head| entities.get(head.id)) else {
            return;
        };
        if head.category() == EntityCategory::Aircraft
            || !first_weapon_armed(interner, head, rules)
            || team.focus == Some(TeamTarget::Object(source))
        {
            return;
        }
        let annoyance = team
            .team_type_id
            .and_then(|id| vm.team_type_ini.get(&id))
            .is_some_and(|metadata| metadata.annoyance);
        if !annoyance {
            if ares {
                ares_team_retaliate(
                    occupancy,
                    entities,
                    voxel_anims,
                    interner,
                    terrain_objects,
                    alliances,
                    teams,
                    terrain,
                    overlays,
                    binary_frame,
                    team_id,
                    source,
                    rules,
                    registry,
                );
            }
            return;
        }
    }
    if let Some(team) = teams.teams.get_mut(&team_id) {
        team.zone = None;
        team.reforming = true;
    }
    if ares && formed {
        ares_team_retaliate(
            occupancy,
            entities,
            voxel_anims,
            interner,
            terrain_objects,
            alliances,
            teams,
            terrain,
            overlays,
            binary_frame,
            team_id,
            source,
            rules,
            registry,
        );
    }
}

fn ares_team_retaliate(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    teams: &mut crate::sim::team_script_vm::TeamScriptVm,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    team_id: u64,
    attacker: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) {
    if !rules.ares_general().team_retaliate() {
        return;
    }
    let Some(team) = teams.teams.get(&team_id) else {
        return;
    };
    let (focus, zone, owner) = (team.focus, team.zone, team.owner);
    if let Some(TeamTarget::Object(focus)) = focus
        && entities
            .get(focus)
            .is_some_and(|entity| first_weapon_armed(interner, entity, rules))
    {
        let Some(zone) = zone else {
            return;
        };
        let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
        let Some(centre) = crate::sim::movement::ground_pose::target_get_coords(
            zone.target_kind(),
            entities,
            voxel_anims,
            terrain_objects,
            cells.as_ref(),
        ) else {
            return;
        };
        let (x, y) = crate::sim::movement::coord_cell(centre);
        let cell = crate::sim::combat::TargetKind::Cell(x as u16, y as u16);
        if !techno_can_fire_at_target(
            occupancy,
            entities,
            interner,
            terrain_objects,
            alliances,
            terrain,
            overlays,
            binary_frame,
            focus,
            cell,
            rules,
            registry,
        ) {
            return;
        }
    }
    let Some(attacker_entity) = entities.get(attacker) else {
        return;
    };
    if attacker_entity.category() == EntityCategory::Aircraft
        || crate::sim::combat::combat_weapon::is_ally_by_object(
            Some(alliances),
            interner,
            owner,
            attacker_entity.owner(),
        )
        || (attacker_entity.category().is_foot()
            && (attacker_entity.lifecycle.in_limbo()
                || interner
                    .object_type(attacker_entity.type_ref(), rules)
                    .is_some_and(|object| object.considered_aircraft)))
    {
        return;
    }
    if let Some(team) = teams.teams.get_mut(&team_id) {
        team.focus = Some(TeamTarget::Object(attacker));
    }
}

impl Simulation {

    pub(super) fn team_member_join_up(
        &mut self,
        team_id: u64,
        position: usize,
        member: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        use crate::sim::mission::MissionType;
        let Some(entity) = self.substrate.entities.get(member) else {
            return false;
        };
        let vm = &self.team_script_vm;
        let team = vm.teams.get(&team_id);
        let initiated = team.is_some_and(|team| team.member_initiated(position, member));
        if !member_awaits_join_up(entity, initiated, self.object_placement_scope_active()) {
            return false;
        }
        let zone = team.and_then(|team| team.zone);
        let stray = team.map_or(rules.general.stray, |team| team.stray(vm, rules));
        if team_member_distance(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.terrain_objects,
            self.resolved_terrain.as_ref(),
            entity,
            zone,
        ) <= stray
        {
            self.team_script_vm
                .team_set_member_initiated(team_id, member);
            return false;
        }
        if entity.navigation.nav_com().is_none() {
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
                zone,
                rules,
            );
            self.apply_call_follow_ups(rules, frame_effects);
        }
        true
    }
}

pub(super) fn team_member_initiated(
    teams: &crate::sim::team_script_vm::TeamScriptVm,
    team_id: u64,
    position: usize,
    member: u64,
) -> bool {
    teams
        .teams
        .get(&team_id)
        .is_some_and(|team| team.member_initiated(position, member))
}

pub(crate) fn team_stray(
    teams: &crate::sim::team_script_vm::TeamScriptVm,
    team_id: u64,
    rules: &RuleSet,
) -> i32 {
    let vm = teams;
    vm.teams
        .get(&team_id)
        .map_or(rules.general.stray, |team| team.stray(vm, rules))
}

impl Simulation {

    #[cfg(test)]
    pub(super) fn team_target_coord(&self, target: TeamTarget) -> Option<DriveCoord> {
        team_target_coord(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.terrain_objects,
            self.resolved_terrain.as_ref(),
            target,
        )
    }
}

pub(super) fn team_target_coord(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    target: TeamTarget,
) -> Option<DriveCoord> {

    crate::sim::movement::ground_pose::target_get_coords(
        target.target_kind(),
        entities,
        voxel_anims,
        terrain_objects,
        terrain
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical)
            .as_ref(),
    )
}

pub(super) fn team_target_xy(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    target: TeamTarget,
) -> [i32; 2] {
    team_target_coord(entities, voxel_anims, terrain_objects, terrain, target)
        .map_or([0, 0], |coord| [coord.x, coord.y])
}

pub(super) fn team_target_cell_of_coord(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    target: TeamTarget,
) -> Option<TeamTarget> {
    let coord = team_target_coord(entities, voxel_anims, terrain_objects, terrain, target)?;
    Some(TeamTarget::Cell {
        x: (coord.x / 256) as i16,
        y: (coord.y / 256) as i16,
    })
}

pub(super) fn team_member_distance(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    member: &GameEntity,
    target: Option<TeamTarget>,
) -> i32 {
    target
        .and_then(|target| {
            object_distance_to(
                entities,
                voxel_anims,
                terrain_objects,
                terrain,
                member.stable_id(),
                target.target_kind(),
            )
        })
        .unwrap_or(0)
}

impl crate::sim::team_script_vm::TeamScriptVm {
    pub(super) fn team_set_member_initiated(&mut self, team_id: u64, member: u64) {
        if let Some(record) = self
            .teams
            .get_mut(&team_id)
            .and_then(|team| team.members.iter_mut().find(|record| record.id == member))
        {
            record.initiated = true;
        }
    }
}

#[cfg(all(test, tests_sim_t_z))]
mod tests {
    use super::TeamTarget;

    #[test]
    fn an_aircraft_member_refuses_a_shrouded_centre() {
        let (mut sim, rules, _registry) = crate::sim::world::entry_test_fixture::fixture();
        let hornet = sim
            .spawn_object("HORNET", "Americans", 17, 15, 0, &rules)
            .expect("aircraft");
        sim.substrate
            .entities
            .get_mut(hornet)
            .expect("aircraft")
            .seldom
            .discovery
            .set_owned_by_current_house_for_test(true);
        *sim.fog = crate::sim::vision::FogState::new(33, 33);
        let centre = TeamTarget::Cell { x: 12, y: 12 };
        assert!(
            crate::sim::team_script_vm::team_ai::team_member_refuses_cell(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &sim.fog,
                &sim.house_alliances,
                &sim.team_script_vm,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                &sim.ares_firestorm,
                hornet,
                centre,
                &rules
            )
        );

        let owner = sim.interner.intern("Americans");
        crate::sim::vision::reveal_radius(&mut sim.fog, owner, 12, 12, 2);
        assert!(
            !crate::sim::team_script_vm::team_ai::team_member_refuses_cell(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &sim.fog,
                &sim.house_alliances,
                &sim.team_script_vm,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                &sim.ares_firestorm,
                hornet,
                centre,
                &rules
            )
        );
    }

    #[test]
    fn ares_team_retaliate_focuses_an_enemy_attacker() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        for retaliate in [false, true] {
            let ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
                "[General]\nTeamRetaliate={}\n\
                 [Countries]\n0=Americans\n1=Russians\n\
                 [VehicleTypes]\n0=TANK\n[WeaponTypes]\n0=GUN\n[Warheads]\n0=WH\n\
                 [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
                 [GUN]\nDamage=10\nRange=5\nROF=20\nWarhead=WH\n\
                 [TANK]\nStrength=300\nArmor=none\nSpeed=6\nPrimary=GUN\n",
                if retaliate { "yes" } else { "no" }
            ));
            let rules = crate::rules::ruleset::RuleSet::from_ini(&ini).expect("rules");
            let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
            crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
            sim.resolve_type_handles(&rules);
            let member = sim
                .spawn_object("TANK", "Russians", 10, 10, 0, &rules)
                .expect("member");
            let attacker = sim
                .spawn_object("TANK", "Americans", 14, 10, 0, &rules)
                .expect("attacker");
            let team = crate::sim::team_script_vm::join_team_for_test(
                &sim.substrate.entities,
                &mut sim.interner,
                &mut sim.team_script_vm,
                &[member],
                false,
                false,
            );
            let state = sim.team_script_vm.teams.get_mut(&team).expect("team");
            state.formed = true;
            state.focus = None;
            crate::sim::team_script_vm::team_ai::team_took_damage(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.substrate.voxel_anims,
                &sim.interner,
                &sim.terrain_objects,
                &sim.house_alliances,
                &mut sim.team_script_vm,
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                sim.session.binary_frame(),
                member,
                Some(attacker),
                &rules,
                None,
            );
            let focus = sim.team_script_vm.teams.get(&team).expect("team").focus;
            assert_eq!(
                focus == Some(TeamTarget::Object(attacker)),
                retaliate,
                "{focus:?}"
            );
        }
    }
}

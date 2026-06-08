use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::game_entity::GameEntity;
use crate::sim::movement::ground_pose::position_world_xy;
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;

use super::{
    AiTriggerFeedbackRules, TeamMember, TeamMemberTypeIdentity, member_type_identity,
    script_action_at,
};
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::team_script_vm::orders::team_member_clear_target;
use crate::sim::team_script_vm::team_ai::team_calc_center;
use crate::sim::team_script_vm::team_ai::team_target_xy;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::world::CallFollowUps;
use crate::sim::world::lifecycle::object_placement_scope_active;

const OTHER_GROUP_PENALTY: i32 = 0x3200;

pub(super) const fn entry_short(amount: i32, recruited: i32) -> bool {
    amount > recruited
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RecruitCandidate {
    pub(super) id: u64,

    pub(super) xy: [i32; 2],

    pub(super) group: i32,

    pub(super) matches: bool,
}

#[derive(Debug, Default)]
pub(super) struct RecruitWalks(Vec<RecruitWalk>);

#[derive(Debug)]
struct RecruitWalk {
    class: EntityCategory,

    owned: Vec<u64>,

    typed: Vec<u64>,
}

impl RecruitWalks {

    fn typed(&self, class: EntityCategory, owned: &[u64]) -> Option<&[u64]> {
        self.0
            .iter()
            .find(|walk| walk.class == class && walk.owned == owned)
            .map(|walk| walk.typed.as_slice())
    }

    fn keep(&mut self, class: EntityCategory, owned: &[u64], typed: Vec<u64>) {
        self.0.retain(|walk| walk.class != class);
        self.0.push(RecruitWalk {
            class,
            owned: owned.to_vec(),
            typed,
        });
    }
}

pub(super) fn recruit_pick(
    candidates: impl IntoIterator<Item = RecruitCandidate>,
    origin: [i32; 2],
    group: i32,
    recruiter: bool,
    mut can_add: impl FnMut(u64) -> bool,
    ares: bool,
    jim_only_map: bool,
) -> Option<u64> {
    let mut best = -1i64;
    let mut winner = None;
    for candidate in candidates {
        if !(group == -2 || candidate.group == group || recruiter) {
            continue;
        }
        let distance = crate::util::native_coord::squared_xy_distance_for_map(
            candidate.xy,
            origin,
            ares,
            jim_only_map,
        );
        let key = if candidate.group != group {
            other_group_key(distance, jim_only_map)
        } else {
            distance
        };
        if candidate.matches && (key < best || best == -1) && can_add(candidate.id) {
            winner = Some(candidate.id);
            best = key;
        }
    }
    winner
}

fn other_group_key(distance: i64, jim_only_map: bool) -> i64 {
    if jim_only_map {
        distance + i64::from(OTHER_GROUP_PENALTY)
    } else {
        i64::from((distance as i32).wrapping_add(OTHER_GROUP_PENALTY))
    }
}

pub(crate) fn team_type_can_recruit(
    entities: &EntityStore,
    interner: &StringInterner,
    teams: &TeamScriptVm,
    team_type_id: crate::sim::intern::InternedId,
    entity_id: u64,
    owner: crate::sim::intern::InternedId,
    rules: &RuleSet,
) -> bool {
    let vm = teams;
    let Some(team_type) = vm.team_type_definition(team_type_id) else {
        return false;
    };
    let current_type = vm.member_team_type(entity_id);
    if current_type.is_some_and(|current| current.id == team_type_id) {
        return false;
    }
    let Some(entity) = entities.get(entity_id) else {
        return false;
    };
    if entity.health.current() <= 0
        || !entity.lifecycle.object_alive()
        || entity.lifecycle.in_limbo()
        || !entity.seldom.radio_contacts.is_empty()
        || entity.owner() != owner
        || !crate::sim::mission::control::mission_recruitable(rules, entity.mission.effective())
    {
        return false;
    }
    let autocreate = vm
        .team_type_ini
        .get(&team_type_id)
        .is_some_and(|metadata| metadata.autocreate);
    if (!entity.seldom.base_defense_response.recruitable_a() && !autocreate)
        || (!entity.seldom.base_defense_response.recruitable_b() && autocreate)
        || current_type.is_some_and(|current| current.priority >= team_type.priority)
    {
        return false;
    }
    if entity.category() == EntityCategory::Aircraft
        && interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| {
                crate::sim::combat::combat_weapon::weapon_for_index(
                    object,
                    entity.veterancy.rank(),
                    0,
                )
                .and_then(|record| record.weapon_id)
                .is_some()
            })
        && entity.ammo().is_some_and(|ammo| ammo.current() == 0)
    {
        return false;
    }
    true
}

pub(crate) fn team_can_add(
    object_placement_scope_depth: u32,
    entities: &EntityStore,
    interner: &StringInterner,
    teams: &TeamScriptVm,
    team_id: u64,
    entity_id: u64,
    constrained: bool,
    rules: &RuleSet,
) -> Option<usize> {
    let vm = teams;
    let team = vm.teams.get(&team_id)?;
    let current_team = vm.member_team.get(&entity_id).copied();
    if current_team == Some(team_id) {
        return None;
    }
    let entity = entities.get(entity_id)?;
    if !entity.lifecycle.object_alive()
        || entity.health.current() == 0
        || (entity.lifecycle.in_limbo()
            && !object_placement_scope_active(object_placement_scope_depth))
        || entity.owner() != team.owner
    {
        return None;
    }
    let aircraft = entity.category() == EntityCategory::Aircraft;
    let object = interner.object_type(entity.type_ref(), rules)?;
    if !entity.seldom.radio_contacts.is_empty() && !(aircraft && object.airport_bound) {
        return None;
    }
    let entries = vm.task_force_entries(team);
    let member_type = member_type_identity(entity);
    let slot = entries
        .iter()
        .position(|entry| entry.member_type == member_type)
        .unwrap_or(entries.len());
    if slot == entries.len() && !constrained {
        return None;
    }
    if !crate::sim::mission::control::mission_recruitable(rules, entity.mission.effective()) {
        return None;
    }
    let metadata = team.team_type_id.and_then(|id| vm.team_type_ini.get(&id));
    let autocreate = metadata.is_some_and(|metadata| metadata.autocreate);
    if !entity.seldom.base_defense_response.recruitable_a() && !autocreate {
        return None;
    }
    let unloading = script_action_at(vm.scripts.get(&team.script_id), team.cursor)
        .is_some_and(|action| action.action_id == 8);
    if !entity.seldom.base_defense_response.recruitable_b()
        && autocreate
        && !(unloading || aircraft)
    {
        return None;
    }

    if entity.seldom.building_entry.seeking() {
        return None;
    }
    if entity.drain.target().is_some() || entity.bunker.link().installed_in().is_some() {
        return None;
    }
    if let Some(current) = current_team.and_then(|id| vm.teams.get(&id))
        && vm.priority(current) >= vm.priority(team)
    {
        return None;
    }
    if aircraft
        && crate::sim::combat::combat_weapon::weapon_for_index(object, entity.veterancy.rank(), 0)
            .and_then(|record| record.weapon_id)
            .is_some()
        && entity.ammo().is_some_and(|ammo| ammo.current() == 0)
    {
        return None;
    }
    if !constrained && team.slot_counts[slot] >= entries[slot].count {
        return None;
    }
    if entity.lift.source().is_some() {
        return None;
    }
    Some(slot)
}

impl Simulation {

    pub(crate) fn team_add_member(
        &mut self,
        team_id: u64,
        entity_id: u64,
        constrained: bool,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(slot) = team_can_add(
            self.object_placement_scope_depth(),
            &self.substrate.entities,
            &self.interner,
            &self.team_script_vm,
            team_id,
            entity_id,
            constrained,
            rules,
        ) else {
            return false;
        };
        if let Some(old_team) = self.team_script_vm.member_team.get(&entity_id).copied() {
            team_remove_member(
                self.object_placement_scope_depth(),
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.session,
                &mut self.team_script_vm,
                &self.houses,
                &mut self.trigger_runtime,
                old_team,
                entity_id,
                false,
            );
            self.apply_call_follow_ups(rules, frame_effects);
        }
        let vm = &mut self.team_script_vm;
        let (recruitable, on_trans_only) = vm
            .teams
            .get(&team_id)
            .and_then(|team| team.team_type_id)
            .and_then(|id| vm.team_type_ini.get(&id))
            .map_or((true, false), |metadata| {
                (
                    metadata.are_team_members_recruitable,
                    metadata.on_trans_only,
                )
            });
        let Some(team) = vm.teams.get_mut(&team_id) else {
            return false;
        };
        if !constrained {
            team.slot_counts[slot] = team.slot_counts[slot].wrapping_add(1);
        }
        let initiated = team.members.is_empty();
        let centreless = team.zone.is_none();
        vm.link_member(
            team_id,
            TeamMember {
                id: entity_id,
                initiated,
            },
        );

        let group = vm.team_group(
            vm.teams
                .get(&team_id)
                .expect("the member was linked to this Team just above"),
        );
        if let Some(entity) = self.substrate.entities.get_mut(entity_id) {
            entity.assign_object_group(group);
        }

        if !on_trans_only
            || self
                .substrate
                .entities
                .get(entity_id)
                .and_then(|entity| self.object_type(entity.type_ref(), rules))
                .is_some_and(|object| object.passengers > 0)
        {
            self.trigger_runtime
                .attach_team_member_trigger_tag(team_id, entity_id);
        }
        if centreless {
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
        if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
            team.altered = true;
            team.just_altered = true;
        }
        if let Some(entity) = self.substrate.entities.get_mut(entity_id) {

            entity
                .seldom
                .base_defense_response
                .set_team_recruitable(recruitable);
        }
        true
    }
}

pub(crate) fn team_remove_member(
    object_placement_scope_depth: u32,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    session: &ScenarioSession,
    teams: &mut TeamScriptVm,
    houses: &Houses,
    triggers: &mut TriggerRuntime,
    team_id: u64,
    entity_id: u64,
    no_idle: bool,
) {
    if teams.member_team.get(&entity_id) != Some(&team_id) {
        return;
    }

    if entities
        .get(entity_id)
        .and_then(|entity| houses.get(&entity.owner()))
        .is_some_and(|house| !house.is_controlled_by_human(session.rule_policy()))
    {
        triggers.clear_team_member_trigger_tag(team_id, entity_id);
    }
    let member_type = entities.get(entity_id).map(member_type_identity);
    let Some(team) = teams.teams.get(&team_id) else {
        return;
    };
    let slot = teams
        .task_force_entries(team)
        .iter()
        .position(|entry| Some(entry.member_type) == member_type);
    let other_initiated = team
        .members
        .iter()
        .any(|member| member.id != entity_id && member.initiated);
    if let Some(team) = teams.teams.get_mut(&team_id)
        && let Some(slot) = slot
    {
        team.slot_counts[slot] = team.slot_counts[slot].wrapping_sub(1);
    }
    teams.unlink_member(team_id, entity_id);
    let idles = entities.get_mut(entity_id).is_some_and(|entity| {
        entity.mission.clear_suspended();
        entity.navigation.clear_suspended_nav_com();
        entity.seldom.suspended_attack_target.clear();
        entity.lifecycle.object_alive()
            && !entity.crash.is_crashing()
            && !entity.lifecycle.in_limbo()
    });
    let scoped = object_placement_scope_active(object_placement_scope_depth);
    if idles && !no_idle && !scoped {
        call_follow_ups.idle(entity_id);
    }
    call_follow_ups.push(crate::sim::world::CallFollowUp::TeamRemoveTail {
        team: team_id,
        other_initiated,
    });
}

impl Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn team_remove_member_for_test(
        &mut self,
        team_id: u64,
        entity_id: u64,
        no_idle: bool,
        rules: &RuleSet,
    ) {
        team_remove_member(
            self.object_placement_scope_depth(),
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.session,
            &mut self.team_script_vm,
            &self.houses,
            &mut self.trigger_runtime,
            team_id,
            entity_id,
            no_idle,
        );
        self.apply_call_follow_ups_for_test(rules);
    }
}

pub(crate) fn team_has_entered_map(
    entities: &EntityStore,
    teams: &TeamScriptVm,
    team_id: u64,
) -> bool {
    teams.team(team_id).is_none_or(|team| {
        team.members().all(|member| {
            entities
                .get(member)
                .is_some_and(|entity| entity.in_playfield())
        })
    })
}

pub(crate) fn leave_team(
    object_placement_scope_depth: u32,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    session: &ScenarioSession,
    teams: &mut TeamScriptVm,
    houses: &Houses,
    triggers: &mut TriggerRuntime,
    entity_id: u64,
    no_idle: bool,
) {
    if let Some(team_id) = teams.member_team.get(&entity_id).copied() {
        team_remove_member(
            object_placement_scope_depth,
            &mut *entities,
            &mut *call_follow_ups,
            session,
            &mut *teams,
            houses,
            &mut *triggers,
            team_id,
            entity_id,
            no_idle,
        );
    }
}

impl Simulation {

    fn team_remove_all_members(
        &mut self,
        team_id: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        while let Some(head) = self
            .team_script_vm
            .teams
            .get(&team_id)
            .and_then(|team| team.members.first())
            .map(|member| member.id)
        {
            team_remove_member(
                self.object_placement_scope_depth(),
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.session,
                &mut self.team_script_vm,
                &self.houses,
                &mut self.trigger_runtime,
                team_id,
                head,
                false,
            );
            self.apply_call_follow_ups(rules, frame_effects);

            let vm = &mut self.team_script_vm;
            if vm
                .teams
                .get(&team_id)
                .and_then(|team| team.members.first())
                .is_some_and(|member| member.id == head)
            {
                debug_assert!(false, "team {team_id} kept member {head}");
                vm.unlink_member(team_id, head);
            }
        }
    }

    pub(super) fn team_recruit(
        &mut self,
        team_id: u64,
        slot: usize,
        walks: &mut RecruitWalks,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let vm = &self.team_script_vm;
        let Some(team) = vm.teams.get(&team_id) else {
            return false;
        };
        let waypoint = team
            .team_type_id
            .and_then(|id| vm.team_type_ini.get(&id))
            .map_or(-1, |metadata| metadata.waypoint);

        let mut origin = team.zone.map_or([0, 0], |zone| {
            team_target_xy(
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.terrain_objects,
                self.resolved_terrain.as_ref(),
                zone,
            )
        });
        if let Some(cell) = (waypoint >= 0)
            .then(|| self.session.waypoint_cell(waypoint))
            .flatten()
            && cell != (0, 0)
        {
            let center = crate::sim::cell_kernel::cell_center(cell.into(), 0);
            origin = [center.x, center.y];
        }
        let entries = vm.task_force_entries(team);
        let Some(&entry) = entries.get(slot) else {
            return false;
        };
        if !entry_short(entry.count, team.slot_counts[slot]) {
            return false;
        }
        let group = vm.team_group(team);
        let recruiter = team
            .team_type_id
            .and_then(|id| vm.team_type_ini.get(&id))
            .is_some_and(|metadata| metadata.recruiter);
        let class = EntityCategory::from(entry.member_type.category);
        if class == EntityCategory::Structure {
            return false;
        }

        let entities = &self.substrate.entities;
        let owned = entities.owned_ids(team.owner, class);
        let of_task_force_type = |member_type: TeamMemberTypeIdentity| {
            entries.iter().any(|entry| entry.member_type == member_type)
        };
        let weigh = |id: u64, entity: &GameEntity| {
            let member_type = member_type_identity(entity);
            let weighed = if class == EntityCategory::Unit {
                member_type == entry.member_type
            } else {
                of_task_force_type(member_type)
            };
            weighed.then(|| RecruitCandidate {
                id,
                xy: position_world_xy(&entity.position),

                group: entity.object_group(),

                matches: true,
            })
        };
        let can_add = |id| {
            team_can_add(
                self.object_placement_scope_depth(),
                &self.substrate.entities,
                &self.interner,
                &self.team_script_vm,
                team_id,
                id,
                false,
                rules,
            )
            .is_some()
        };
        let winner = if let Some(typed) = walks.typed(class, owned) {
            debug_assert!(
                !crate::sim::touch_log::live_read_check_enabled()
                    || typed.iter().copied().eq(entities
                        .values()
                        .filter(|entity| {
                            entity.owner() == team.owner
                                && entity.category() == class
                                && of_task_force_type(member_type_identity(entity))
                        })
                        .map(GameEntity::stable_id)),
                "a recruit walk outlived a change of its objects' types"
            );
            recruit_pick(
                typed.iter().filter_map(|&id| weigh(id, entities.get(id)?)),
                origin,
                group,
                recruiter,
                can_add,
                rules.ares(),
                self.session.map_exceeds_original_size(),
            )
        } else {

            let later = entries[slot + 1..]
                .iter()
                .any(|later| EntityCategory::from(later.member_type.category) == class);
            let mut typed = Vec::new();
            let winner = recruit_pick(
                owned.iter().filter_map(|&id| {
                    let entity = entities.get(id)?;
                    if later && of_task_force_type(member_type_identity(entity)) {
                        typed.push(id);
                    }
                    weigh(id, entity)
                }),
                origin,
                group,
                recruiter,
                can_add,
                rules.ares(),
                self.session.map_exceeds_original_size(),
            );
            if later {
                walks.keep(class, owned, typed);
            }
            winner
        };
        let Some(winner) = winner else {
            return false;
        };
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
            winner,
            rules,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        self.team_add_member(team_id, winner, false, rules, frame_effects);
        true
    }

    pub(crate) fn destroy_team(
        &mut self,
        team_id: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let feedback_rules = AiTriggerFeedbackRules::new(&rules.general);
        self.team_script_vm
            .record_trigger_outcome(team_id, &feedback_rules);
        self.team_remove_all_members(team_id, rules, frame_effects);
        Self::clear_team_trigger_tag(&mut self.substrate, &mut self.trigger_runtime, team_id);
        self.team_script_vm.teams.remove(&team_id);
        self.team_script_vm.forget_team_to_rejoin(team_id);
    }

    pub(crate) fn destroy_teams_of_type(
        &mut self,
        team_type: crate::sim::intern::InternedId,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let mut index = 0;
        loop {
            let Some((id, type_id)) = self
                .team_script_vm
                .teams_in_order()
                .nth(index)
                .map(|team| (team.id, team.team_type_id()))
            else {
                break;
            };
            if type_id == Some(team_type) {
                self.destroy_team(id, rules, frame_effects);
            } else {
                index += 1;
            }
        }
    }

    pub(crate) fn suspend_teams_for_base_defense(
        &mut self,
        owner: crate::sim::intern::InternedId,
        priority: i32,
        duration: i32,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let current_frame = self.session.binary_frame() as i32;
        let vm = &self.team_script_vm;
        let suspended: Vec<u64> = vm
            .teams
            .values()
            .filter(|team| {
                team.owner == owner
                    && team
                        .team_type_id
                        .and_then(|id| vm.team_types.get(&id))
                        .is_some_and(|definition| definition.priority < priority)
            })
            .map(|team| team.id)
            .collect();
        for team_id in suspended {
            self.team_remove_all_members(team_id, rules, frame_effects);
            if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                team.just_altered = true;
                team.altered = true;
                team.suspend_timer = crate::sim::timer::CdTimer::started(current_frame, duration);
                team.suspended = true;
            }
        }
    }
}

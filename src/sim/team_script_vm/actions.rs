use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::rules::object_type::ObjectCategory;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::fire_error::FireError;
use crate::sim::combat::{ScanMission, quarry_mask};
use crate::sim::components::NavTargetRef;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::InternedId;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::BlockingObject;
use crate::sim::movement::ground_pose::{object_get_coords, position_world_coord};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;

use super::super_actions::ChronoshiftTarget;

#[cfg(all(test, tests_sim_t_z))]
#[path = "idle_animation_tests.rs"]
mod idle_animation_tests;
use super::team_ai::{member_awaits_join_up, member_is_live_joined};
use super::{TeamScriptAction, TeamScriptRefusal, TeamScriptState, TeamTarget, script_action_at};
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::anim_class::anim_owner_coords;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::building_entry::foot_enter_battle_bunker;
use crate::sim::building_entry::foot_enter_bio_reactor;
use crate::sim::building_entry::foot_enter_grinder;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::find_nearby_cell::nearby_shrouded_cell;
use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
use crate::sim::game_entity::store_techno_type;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::house_threat::house_threat_at_cell;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::find_blocking_object;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::team_script_vm::membership::team_remove_member;
use crate::sim::team_script_vm::orders::team_member_assign_target;
use crate::sim::team_script_vm::orders::team_member_clear_target;
use crate::sim::team_script_vm::orders::team_member_commence;
use crate::sim::team_script_vm::orders::team_member_queue_mission;
use crate::sim::team_script_vm::orders::team_member_queue_mission_id;
use crate::sim::team_script_vm::orders::team_member_set_destination;
use crate::sim::team_script_vm::reinforcements::construct_team_unlimited;
use crate::sim::team_script_vm::team_ai::team_member_distance;
use crate::sim::team_script_vm::team_ai::team_member_initiated;
use crate::sim::team_script_vm::team_ai::team_own_turn;
use crate::sim::team_script_vm::team_ai::team_stray;
use crate::sim::team_script_vm::team_ai::team_target_cell_of_coord;
use crate::sim::team_script_vm::team_ai::team_target_coord;
use crate::sim::team_script_vm::team_ai::team_update_period;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::trigger_runtime::talk_bubble_set_object_and_frame;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUps;
use crate::sim::world::DiscoveryFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::ScanBatch;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::entity_object_type;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::house_base_coordinate;
use crate::sim::world::house_by_country_index;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::mover_can_enter;
use crate::sim::world::request_player_outcome;
use crate::sim::world::selected_weapon_fire_error;

#[path = "mission_target.rs"]
mod mission_target;
#[path = "scout_houses.rs"]
mod scout_houses;
pub(crate) use mission_target::{
    team_assign_mission_target, team_fire_once_complete, team_scan_limit,
};
#[path = "coordinate_move.rs"]
mod coordinate_move;
#[cfg(all(test, tests_sim_t_z))]
pub(super) use coordinate_move::team_quarry_mission;
pub(super) use coordinate_move::team_quarry_threat;

#[cfg(all(test, tests_sim_t_z))]
#[path = "scout_tests.rs"]
mod scout_tests;

#[cfg(all(test, tests_sim_t_z))]
#[path = "scout_houses_tests.rs"]
mod scout_houses_tests;

#[cfg(all(test, tests_sim_t_z))]
#[path = "result_tests.rs"]
mod result_tests;

#[cfg(all(test, tests_sim_t_z))]
#[path = "spy_waypoint_tests.rs"]
mod spy_waypoint_tests;

impl TeamScriptState {

    fn flash_members(&self, entities: &mut EntityStore, frames: i32) {
        for member in self.members() {
            if let Some(entity) = entities.get_mut(member) {
                entity.flashing.start(frames);
            }
        }
    }
}

impl Simulation {

    pub(crate) fn flash_teams_of_type(
        substrate: &mut ObjectSubstrate,
        team_script_vm: &TeamScriptVm,
        team_type: InternedId,
        frames: i32,
    ) {
        for team in team_script_vm.teams_in_order() {
            if team.team_type_id() == Some(team_type) {
                team.flash_members(&mut substrate.entities, frames);
            }
        }
    }
}

pub(super) const fn action_is_ported(action_id: i32, ares: bool) -> bool {
    matches!(action_id, 0..=64) || (ares && matches!(action_id, 67 | 68))
}

fn nav_target(nav: NavTargetRef) -> TeamTarget {
    match nav {
        NavTargetRef::Cell { rx, ry } => TeamTarget::Cell {
            x: rx as i16,
            y: ry as i16,
        },
        NavTargetRef::Object { id } => TeamTarget::Object(id),
    }
}

impl Simulation {

    pub(super) fn team_step_script(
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
        let mut first = false;
        if team.advance_pending {
            team.advance_pending = false;
            first = true;
            team.cursor = team.cursor.wrapping_add(1);
            let cursor = team.cursor;
            let members: Vec<u64> = team.members().collect();
            let keep_archive = team
                .team_type_id
                .and_then(|id| vm.team_type_ini.get(&id))
                .is_some_and(|metadata| metadata.transports_return_on_unload);
            let count = vm
                .scripts
                .get(&team.script_id)
                .map_or(0, |script| script.actions.len() as u32);
            for member in members {
                let carries = keep_archive
                    && self
                        .substrate
                        .entities
                        .get(member)
                        .and_then(|entity| self.object_type(entity.type_ref(), rules))
                        .is_some_and(|object| object.passengers > 0);
                if !carries {
                    self.substrate.team_member_clear_archive_target(member);
                }
            }
            if (cursor as u32) >= count {
                self.destroy_team(team_id, rules, frame_effects);
                return;
            }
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
                None,
                rules,
            );
            self.apply_call_follow_ups(rules, frame_effects);
            if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                team.focus = None;
            }
        } else if team.focus.is_none() {
            team.focus = team.mission_target;
        }

        if self
            .team_script_vm
            .teams
            .get_mut(&team_id)
            .is_some_and(|team| std::mem::take(&mut team.retarget))
        {
            first = true;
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
                None,
                rules,
            );
            self.apply_call_follow_ups(rules, frame_effects);
            if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                team.focus = None;
            }
        }
        let vm = &self.team_script_vm;
        let Some(team) = vm.teams.get(&team_id) else {
            return;
        };
        let action = script_action_at(vm.scripts.get(&team.script_id), team.cursor).unwrap_or(
            TeamScriptAction {
                action_id: -1,
                argument: 0,
            },
        );
        if action.action_id as u32 > 0x40 && !(rules.ares() && action.action_id == 68) {
            return;
        }
        self.team_run_action(team_id, action, first, rules, registry, frame_effects);
    }

    fn team_run_action(
        &mut self,
        team_id: u64,
        action: TeamScriptAction,
        first: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let current_frame = self.session.binary_frame() as i32;

        let ares = rules.ares_form();
        match action.action_id {
            48 => self.team_action_scout_houses(team_id, rules, registry, frame_effects),
            0 => self.team_action_attack_quarry(
                team_id,
                action.argument,
                rules,
                registry,
                frame_effects,
            ),
            1 => self.team_action_attack_waypoint(
                team_id,
                action.argument,
                first,
                rules,
                frame_effects,
            ),
            15 => {
                self.team_action_spy_waypoint(team_id, action.argument, first, rules, frame_effects)
            }
            59 => self.team_action_attack_waypoint_building(
                team_id,
                action.argument,
                first,
                rules,
                frame_effects,
            ),

            2 => {}
            3 => self.team_action_move_to_waypoint(
                team_id,
                action.argument,
                first,
                rules,
                registry,
                frame_effects,
            ),

            4 => {
                if first {
                    let target = canonical_team_cell(
                        self.resolved_terrain.as_ref(),
                        (
                            (action.argument % 128) as i16,
                            (action.argument / 128) as i16,
                        ),
                    );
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
                        Some(target),
                        rules,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                }
                self.team_coordinate_move(team_id, rules, registry, frame_effects);
            }

            22 => {
                let Some(local_view) = self.session.local_team_scout_view() else {
                    refuse_team_script_action(&mut self.team_script_vm, team_id, action.action_id);
                    return;
                };
                if first {
                    let origin = self.team_script_vm.teams.get(&team_id).and_then(|team| {
                        team.zone
                            .or_else(|| team.members().next().map(TeamTarget::Object))
                    });
                    let Some(viewer) = local_view.current_house else {
                        return;
                    };
                    let target = origin
                        .and_then(|origin| {
                            nearby_shrouded_cell(
                                self.playfield_bounds(),
                                self.playfield_size_height(),
                                &self.substrate.entities,
                                &self.substrate.voxel_anims,
                                &self.terrain_objects,
                                &mut self.scenario_rng,
                                &self.fog,
                                self.resolved_terrain.as_ref(),
                                origin.target_kind(),
                                viewer,
                            )
                        })
                        .map(|target| {
                            TeamTarget::from(crate::sim::combat::TargetKind::from(target))
                        });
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
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                }
                self.team_coordinate_move(team_id, rules, registry, frame_effects);
            }

            7 | 23 => {
                request_player_outcome(
                    &self.substrate.entities,
                    &self.interner,
                    &mut self.session,
                    &self.fog,
                    &self.house_alliances,
                    &mut self.trigger_effects,
                    &mut self.sound_events,
                    &mut self.houses,
                    self.resolved_terrain.as_ref(),
                    &self.super_weapons,
                    crate::sim::world::PlayerOutcomeRequest::Flag {
                        kind: if action.action_id == 7 {
                            crate::sim::house_state::HouseOutcomeKind::Victory
                        } else {
                            crate::sim::house_state::HouseOutcomeKind::Defeat
                        },
                        skip_timer: false,
                    },
                    rules,
                    frame_effects,
                );
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }

            5 => {
                if first && let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.guard_timer = crate::sim::timer::CdTimer::started(
                        current_frame,
                        guard_frames(action.argument),
                    );
                }
                self.team_regroup(team_id, rules, frame_effects);
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id)
                    && team.guard_over(current_frame)
                {
                    team.advance_pending = true;
                }
            }

            6 => {
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.cursor = action.argument.wrapping_sub(2);
                    team.advance_pending = true;
                }
            }
            8 => self.team_action_unload(team_id, action.argument, rules, frame_effects),
            9 => self.team_action_deploy(team_id, rules, registry, frame_effects),
            10 => self.team_action_follow_friendlies(team_id, rules, registry, frame_effects),
            11 => self.team_action_do_mission(team_id, action.argument, rules, frame_effects),

            13 => {
                let mut member = self
                    .team_script_vm
                    .teams
                    .get(&team_id)
                    .and_then(|team| team.members().next());
                while let Some(current) = member {
                    self.foot_play_idle_animation(current, action.argument, rules, frame_effects);
                    member = self
                        .team_script_vm
                        .teams
                        .get(&team_id)
                        .and_then(|team| team.next_member_after(current));
                }
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            14 => self.team_action_load_onto_transport(team_id, rules, frame_effects),
            16 => self.team_action_patrol_waypoint(
                team_id,
                action.argument,
                first,
                rules,
                registry,
                frame_effects,
            ),
            17 => {

                let replacement = usize::try_from(action.argument)
                    .ok()
                    .and_then(|index| self.team_script_vm.script_order.get(index))
                    .copied();
                if let Some(replacement) = replacement {
                    if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                        team.script_id = replacement;
                        team.cursor = -1;
                    }
                } else {

                    log::warn!(
                        "Team {team_id} Script17 names invalid ScriptType ordinal {}",
                        action.argument
                    );
                }
            }

            34 => {
                let coord = self
                    .team_script_vm
                    .teams
                    .get(&team_id)
                    .and_then(|team| team.zone)
                    .and_then(|zone| {
                        team_target_coord(
                            &self.substrate.entities,
                            &self.substrate.voxel_anims,
                            &self.terrain_objects,
                            self.resolved_terrain.as_ref(),
                            zone,
                        )
                    });
                if let (Some(coord), Some(terrain)) = (coord, self.resolved_terrain.as_ref()) {
                    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
                    let ground =
                        crate::sim::movement::ground_pose::query_ground_height(&cells, coord)
                            .expect("authored camera ground query requires a valid native slope");
                    let cell = cells.lookup_world(coord.x, coord.y);
                    let on_bridge = cells.flags(cell) & 0x100 != 0
                        || cells.flags(cells.lookup_world(coord.x, coord.y)) & 0x400 != 0;
                    let z = if on_bridge {
                        crate::sim::movement::ground_pose::deck_surface_z(&cells, cell, ground)
                    } else {
                        ground
                    };
                    self.publish_trigger_effects(vec![
                        crate::sim::trigger_runtime::TriggerEffect::CameraAtCoord {
                            coord: [coord.x, coord.y, z],
                            velocity: Some(action.argument),
                        },
                    ]);
                }
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            37 => {

                let mut context =
                    crate::sim::world::UninitContext::new(rules).with_effects(frame_effects);
                let mut member = self
                    .team_script_vm
                    .teams
                    .get(&team_id)
                    .and_then(|team| team.members().next());
                while let Some(current) = member {
                    let next = self
                        .team_script_vm
                        .teams
                        .get(&team_id)
                        .and_then(|team| team.next_member_after(current));
                    let _ = self.techno_limbo_with_context(current, context.reborrow());
                    self.uninit_with_context(current, context.reborrow());
                    member = next;
                }
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            64 | 67 if action.action_id == 64 || rules.ares() => {

                let mut member = self
                    .team_script_vm
                    .teams
                    .get(&team_id)
                    .and_then(|team| team.members().next());
                while let Some(current) = member {
                    let next = self
                        .team_script_vm
                        .teams
                        .get(&team_id)
                        .and_then(|team| team.next_member_after(current));

                    if ares && let Some(foot) = self.substrate.entities.get_mut(current) {
                        foot.seldom
                            .ares
                            .vehicle_driver
                            .set_vehicle_seek(action.action_id != 64);
                    }
                    let entered = self.foot_enter_nearest_occupiable(current, rules, frame_effects);
                    self.apply_call_follow_ups(rules, frame_effects);
                    if entered {
                        team_remove_member(
                            self.object_placement_scope_depth(),
                            &mut self.substrate.entities,
                            &mut self.substrate.call_follow_ups,
                            &self.session,
                            &mut self.team_script_vm,
                            &self.houses,
                            &mut self.trigger_runtime,
                            team_id,
                            current,
                            true,
                        );
                        self.apply_call_follow_ups(rules, frame_effects);
                    }
                    member = next;
                }
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }

            12 | 38 | 39 | 40 => {
                Self::set_trigger_variable(
                    &self.session,
                    &mut self.scenario_rng,
                    &mut self.trigger_runtime,
                    matches!(action.action_id, 12 | 38),
                    action.argument,
                    matches!(action.action_id, 12 | 39),
                );
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            42 => Self::team_action_force_facing(
                &self.session,
                &mut self.substrate,
                &mut self.team_script_vm,
                team_id,
                action.argument,
            ),

            19 | 41 => {
                let members: Vec<u64> = self
                    .team_script_vm
                    .teams
                    .get(&team_id)
                    .map(|team| team.members().collect())
                    .unwrap_or_default();
                for member in members {
                    let Some(object) = self
                        .substrate
                        .entities
                        .get(member)
                        .and_then(|entity| self.object_type(entity.type_ref(), rules))
                    else {
                        continue;
                    };
                    if let Some(entity) = self.substrate.entities.get_mut(member) {
                        if action.action_id == 19 {
                            crate::sim::infantry::apply_panic_force(object, entity);
                        } else {
                            crate::sim::infantry::apply_unpanic_force(object, entity);
                        }
                    }
                }
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }

            20 => {
                let mut member = self
                    .team_script_vm
                    .teams
                    .get(&team_id)
                    .and_then(|team| team.members().next());
                while let Some(current) = member {
                    let next = self
                        .team_script_vm
                        .teams
                        .get(&team_id)
                        .and_then(|team| team.next_member_after(current));
                    let owner = u16::try_from(action.argument).ok().and_then(|country| {
                        house_by_country_index(
                            &self.interner,
                            &self.houses,
                            crate::rules::ruleset::CountryIdx(country),
                            rules,
                        )
                    });

                    if let Some(owner) = owner {
                        self.change_owner_with_rules(
                            current,
                            owner,
                            rules,
                            registry,
                            frame_effects,
                        );
                    }
                    member = next;
                }
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }

            21 => {
                let members: Vec<u64> = self
                    .team_script_vm
                    .teams
                    .get(&team_id)
                    .map(|team| team.members().collect())
                    .unwrap_or_default();
                for member in members {
                    if let Err(cause) = self.scatter(
                        member,
                        None,
                        crate::sim::movement::ScatterFlags::new(true, false),
                        rules,
                        registry,
                        frame_effects,
                    ) {
                        log::debug!("team member {member} did not scatter: {cause}");
                    }
                }
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }

            25 => {
                self.sound_events
                    .emit(crate::sim::world::SimSoundEvent::VocCenteredIndex {
                        index: action.argument,
                    });
                frame_effects.flush_sound(|| self.client_world(), rules);
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }

            26 => {
                self.publish_trigger_effects(vec![
                    crate::sim::trigger_runtime::TriggerEffect::FullscreenMovie {
                        index: action.argument,
                    },
                ]);
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }

            27 => {
                self.publish_trigger_effects(vec![
                    crate::sim::trigger_runtime::TriggerEffect::MusicTheme {
                        request: crate::sim::trigger_runtime::ThemeRequest::Index(action.argument),
                    },
                ]);
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }

            30 => {
                let owner = self
                    .team_script_vm
                    .teams
                    .get(&team_id)
                    .map(TeamScriptState::owner);
                if let Some(house) = owner.and_then(|owner| self.houses.get_mut(&owner)) {
                    house.strategy_emergency_mut().set_state_four();
                }
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            31 => {

                let warhead = self.interner.intern(&rules.bridge_warheads.c4_name);
                loop {
                    let mut called_receiver = false;
                    let mut member = self
                        .team_script_vm
                        .teams
                        .get(&team_id)
                        .and_then(|team| team.members().next());
                    while let Some(current) = member {
                        let health = self.substrate.entities.get(current).and_then(|entity| {
                            (entity.health.current() > 0
                                && entity.lifecycle.object_alive()
                                && entity.lifecycle.cell_marked()
                                && !entity.lifecycle.in_limbo())
                            .then_some(entity.health.current())
                        });
                        if let Some(health) = health {
                            self.commit_direct_damage_receiver(
                                rules,
                                registry,
                                crate::sim::combat::EntityDamageEvent::direct_receiver(
                                    current,
                                    health,
                                    0,
                                    crate::sim::combat::RAD_NO_ATTACKER,
                                    None,
                                    warhead,
                                    crate::sim::combat::ReceiverCallFlags {
                                        ignore_defenses: true,
                                        arg6: false,
                                    },
                                ),
                                frame_effects,
                            );
                            called_receiver = true;
                        }
                        member = self
                            .team_script_vm
                            .teams
                            .get(&team_id)
                            .and_then(|team| team.next_member_after(current));
                    }
                    if !called_receiver {
                        break;
                    }
                }
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }

            32 => {
                if !crate::sim::superweapon::lightning_storm::raging(&self.lightning_storm) {
                    crate::sim::superweapon::lightning_storm::start(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        &self.interner,
                        &mut self.session,
                        &mut self.scenario_rng,
                        &self.house_alliances,
                        &mut self.sound_events,
                        &mut self.lighting_sources,
                        &mut self.houses,
                        self.resolved_terrain.as_ref(),
                        &mut self.power_states,
                        &mut self.lightning_storm,
                        &self.psychic_dominator,
                        rules,
                        action.argument,
                        rules.general.lightning_deferment,
                        (0, 0),
                        None,
                    );
                }
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }

            33 => {
                if crate::sim::superweapon::lightning_storm::raging(&self.lightning_storm) {
                    crate::sim::superweapon::lightning_storm::request_end(
                        &mut self.lightning_storm,
                    );
                }
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            43 => Self::team_action_wait_until_loaded(
                &self.interner,
                &self.substrate,
                &mut self.team_script_vm,
                team_id,
                rules,
            ),
            46 => self.team_action_attack_enemy_building(
                team_id,
                action.argument,
                first,
                rules,
                frame_effects,
            ),
            47 => self.team_action_move_to_enemy_building(
                team_id,
                action.argument,
                rules,
                registry,
                frame_effects,
            ),

            24 | 49 => {
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                    team.succeeded |= action.action_id == 49;
                }
            }

            50 => {
                if first {
                    if let Some(team) = self.team_script_vm.teams.get(&team_id) {
                        team.flash_members(&mut self.substrate.entities, action.argument);
                    }
                    if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                        team.advance_pending = true;
                    }
                }
            }
            51 => team_action_play_animation(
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
                &mut self.team_script_vm,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                team_id,
                first,
                action.argument,
                rules,
            ),
            52 => team_action_talk_bubble(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &mut self.substrate.discovery_follow_ups,
                &self.interner,
                &self.session,
                &mut self.fog,
                &mut self.trigger_effects,
                &mut self.team_script_vm,
                &mut self.houses,
                &self.path_grid,
                &self.resolved_terrain,
                &mut self.dirty_cells,
                &mut self.power_states,
                &self.trigger_runtime,
                team_id,
                first,
                action.argument,
                rules,
                frame_effects,
            ),
            53 => self.team_action_gather_at_enemy_base(
                team_id,
                action.argument,
                first,
                rules,
                registry,
                frame_effects,
            ),
            54 => self.team_action_regroup_at_base(
                team_id,
                action.argument,
                first,
                rules,
                registry,
                frame_effects,
            ),
            55 => self.team_action_iron_curtain(
                team_id,
                action.argument,
                rules,
                registry,
                frame_effects,
            ),
            56 => self.team_action_chronoshift(
                team_id,
                ChronoshiftTarget::Building(action.argument),
                rules,
                registry,
                frame_effects,
            ),
            57 => self.team_action_chronoshift(
                team_id,
                ChronoshiftTarget::Quarry(action.argument),
                rules,
                registry,
                frame_effects,
            ),
            58 => self.team_action_move_to_own_building(
                team_id,
                action.argument,
                first,
                rules,
                registry,
                frame_effects,
            ),

            60..=63 => {
                let members: Vec<u64> = self
                    .team_script_vm
                    .teams
                    .get(&team_id)
                    .map(|team| team.members().collect())
                    .unwrap_or_default();
                for member in members {
                    let found = match action.action_id {
                        60 => foot_enter_grinder(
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
                        ),
                        61 => self.foot_enter_tank_bunker(member, rules, frame_effects),
                        62 => foot_enter_bio_reactor(
                            &mut self.substrate,
                            &self.interner,
                            &self.terrain_objects,
                            &self.session,
                            &self.house_alliances,
                            &mut self.lifecycle_test_events,
                            &self.houses,
                            self.resolved_terrain.as_ref(),
                            self.overlay_grid.as_ref(),
                            &self.ares_tunnels,
                            member,
                            rules,
                        ),
                        _ => foot_enter_battle_bunker(
                            self.playfield_bounds(),
                            &mut self.substrate.entities,
                            &mut self.substrate.call_follow_ups,
                            &self.substrate.voxel_anims,
                            &self.interner,
                            &self.type_tech_levels,
                            &self.terrain_objects,
                            &self.session,
                            &self.house_alliances,
                            &self.houses,
                            self.resolved_terrain.as_ref(),
                            self.overlay_grid.as_ref(),
                            member,
                            rules,
                        ),
                    };
                    self.apply_call_follow_ups(rules, frame_effects);
                    if found {
                        team_remove_member(
                            self.object_placement_scope_depth(),
                            &mut self.substrate.entities,
                            &mut self.substrate.call_follow_ups,
                            &self.session,
                            &mut self.team_script_vm,
                            &self.houses,
                            &mut self.trigger_runtime,
                            team_id,
                            member,
                            true,
                        );
                        self.apply_call_follow_ups(rules, frame_effects);
                    }
                }
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }

            68 if ares => {

                let members: Vec<_> = self
                    .team_script_vm
                    .teams
                    .get(&team_id)
                    .map(|team| team.members().collect())
                    .unwrap_or_default();
                for member in members {
                    let target = self.substrate.entities.get(member).and_then(|actor| {
                        entity_object_type(&self.interner, actor, rules)
                            .and_then(|object| object.script_conversion())
                            .cloned()
                    });
                    if let Some(target) = target {
                        self.convert_techno_type(member, &target, rules, frame_effects);
                    }
                }
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {

                    team.advance_pending = true;
                }
            }
            18 => self.team_action_change_team(team_id, action.argument, rules, frame_effects),

            28 => {
                let members: Vec<u64> = self
                    .team_script_vm
                    .teams
                    .get(&team_id)
                    .map(|team| team.members().collect())
                    .unwrap_or_default();
                for member in members {
                    let Some(cell) = self.substrate.entities.get(member).map(|entity| {
                        let coord = object_get_coords(entity, self.resolved_terrain.as_ref());
                        ((coord.x / 256) as i16 as u16, (coord.y / 256) as i16 as u16)
                    }) else {
                        continue;
                    };
                    if let Err(error) = Self::reduce_tiberium_in_radius(
                        &self.terrain_objects,
                        &self.ore_growth_config,
                        &mut self.ore_growth_state,
                        &self.session,
                        &mut self.scenario_rng,
                        &self.substrate,
                        &mut self.resolved_terrain,
                        &mut self.overlay_grid,
                        &mut self.dirty_cells,
                        cell,
                        rules,
                        registry,
                    ) {
                        log::error!("Team {team_id} Script28 stopped reducing ore: {error}");
                        break;
                    }
                }
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }

            29 => {
                let owner = self
                    .team_script_vm
                    .teams
                    .get(&team_id)
                    .map(TeamScriptState::owner);
                if let Some(house) = owner.and_then(|owner| self.houses.get_mut(&owner)) {
                    house.enable_scripted_production();
                }
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }

            35 | 36 => {
                let context =
                    crate::sim::world::UninitContext::new(rules).with_effects(frame_effects);
                if action.action_id == 35 {
                    self.reset_shroud_keeping_counters(context);
                } else {
                    self.reveal_entire_map(None, context);
                }
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }

            44 | 45 => {
                let (from, to) = if action.action_id == 44 {
                    ("TRUCKB", "TRUCKA")
                } else {
                    ("TRUCKA", "TRUCKB")
                };
                let members: Vec<u64> = self
                    .team_script_vm
                    .teams
                    .get(&team_id)
                    .map(|team| team.members().collect())
                    .unwrap_or_default();
                for member in members {
                    let matches = self.substrate.entities.get(member).is_some_and(|entity| {
                        entity.category() == EntityCategory::Unit
                            && self
                                .interner
                                .resolve(entity.type_ref())
                                .eq_ignore_ascii_case(from)
                    });

                    if matches
                        && let Some(destination) =
                            rules.object_in_category(ObjectCategory::Vehicle, to)
                    {
                        store_techno_type(
                            &mut self.substrate.entities,
                            &mut self.interner,
                            member,
                            destination,
                            rules,
                        );
                    }
                }
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
            }
            action_id => {
                debug_assert!(!action_is_ported(action_id, rules.ares()));
                refuse_team_script_action(&mut self.team_script_vm, team_id, action_id);
            }
        }
    }

    fn team_action_change_team(
        &mut self,
        team_id: u64,
        argument: i32,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some(owner) = self
            .team_script_vm
            .teams
            .get(&team_id)
            .map(TeamScriptState::owner)
        else {
            return;
        };
        let new_team = usize::try_from(argument)
            .ok()
            .and_then(|index| self.trigger_runtime.team_type_at(index))
            .and_then(|id| self.interner.get(id))
            .and_then(|team_type| {
                construct_team_unlimited(
                    &self.interner,
                    &self.session,
                    &mut self.scenario_rng,
                    &mut self.team_script_vm,
                    self.resolved_terrain.as_ref(),
                    &mut self.trigger_runtime,
                    team_type,
                    owner,
                )
            });
        let Some(new_team) = new_team else {
            if let Some(team) = self.team_script_vm.teams.get_mut(&team_id)
                && team.refusal.is_none()
            {
                team.refusal = Some(TeamScriptRefusal::InvalidArgument {
                    action_id: 18,
                    argument,
                });
                log::warn!("Team {team_id} Script18 cannot build TeamType ordinal {argument}");
            }
            return;
        };
        while let Some(member) = self
            .team_script_vm
            .teams
            .get(&team_id)
            .and_then(|team| team.members().next())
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
                member,
                false,
            );
            self.apply_call_follow_ups(rules, frame_effects);
            if self
                .team_script_vm
                .teams
                .get(&team_id)
                .and_then(|team| team.members().next())
                == Some(member)
            {

                break;
            }
            self.team_add_member(new_team, member, false, rules, frame_effects);
        }
        self.destroy_team(team_id, rules, frame_effects);
    }
}

fn team_action_play_animation(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    teams: &mut TeamScriptVm,
    resolved_terrain: &mut Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    team_id: u64,
    first: bool,
    argument: i32,
    rules: &crate::rules::ruleset::RuleSet,
) {
    if first {
        let index = argument & 0xffff;
        let type_name = rules.anim_type_runtime_key_by_index(index);
        if let Some(type_name) = type_name {
            let type_id = interner.intern(&type_name);
            let members: Vec<u64> = teams
                .teams
                .get(&team_id)
                .map(|team| team.members().collect())
                .unwrap_or_default();
            for member in members {
                let Some(world) = anim_owner_coords(
                    &substrate.entities,
                    &*terrain_objects,
                    resolved_terrain.as_ref(),
                    member,
                ) else {
                    continue;
                };
                let (rx, ry, sub_x, sub_y, level) = world.to_cell_sub_z();
                let descriptor = crate::sim::components::AnimClassSpawnDescriptor {
                    loop_count: (argument >> 16) & 0xffff,
                    draw_flags: 0x600,
                    owner: Some(member),
                    ..crate::sim::components::AnimClassSpawnDescriptor::new(
                        type_id, rx, ry, sub_x, sub_y, level,
                    )
                };
                let _ = spawn_anim_at_world(
                    object_placement_scope_depth,
                    substrate,
                    interner,
                    terrain_objects,
                    ore_growth_config,
                    ore_growth_state,
                    session,
                    rng,
                    native_unique_ids_slot,
                    lifecycle_test_events,
                    sounds,
                    projectiles,
                    waves,
                    resolved_terrain,
                    shared_cell_dummy,
                    overlay_grid,
                    smudge_grid_slot,
                    dirty_cells,
                    alpha_shapes,
                    rules,
                    descriptor,
                    world,
                );
            }
        }
    }
    if let Some(team) = teams.teams.get_mut(&team_id) {
        team.advance_pending = true;
    }
}

fn team_action_talk_bubble(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    trigger_effects: &mut FrameChannel<crate::sim::trigger_runtime::TriggerEffect>,
    teams: &mut TeamScriptVm,
    houses: &mut Houses,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    team_id: u64,
    first: bool,
    argument: i32,
    rules: &RuleSet,
    frame_effects: &mut FrameEffects<'_>,
) {
    if !first {
        return;
    }
    let actor = teams
        .teams
        .get(&team_id)
        .and_then(|team| team.members().next());
    talk_bubble_set_object_and_frame(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        occupancy,
        entities,
        discovery_follow_ups,
        interner,
        session,
        fog,
        trigger_effects,
        houses,
        path_grid_slot,
        resolved_terrain,
        dirty_cells,
        power_states,
        triggers,
        actor,
        argument,
        crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
    );
    if let Some(team) = teams.teams.get_mut(&team_id) {
        team.advance_pending = true;
    }
}

fn refuse_team_script_action(teams: &mut TeamScriptVm, team_id: u64, action_id: i32) {
    if let Some(team) = teams.teams.get_mut(&team_id)
        && team.refusal.is_none()
    {
        team.refusal = Some(TeamScriptRefusal::UnsupportedAction { action_id });
        log::warn!("TeamClass::AI: team {team_id} stays on unported script action {action_id}");
    }
}

fn team_is_moving_outside_playfield(
    playfield_bounds: Option<PlayfieldBounds>,
    session: &ScenarioSession,
    teams: &TeamScriptVm,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    team_id: u64,
) -> bool {
    teams
        .team_step_waypoint(team_id)
        .and_then(|index| session.waypoint_cell(index))
        .is_some_and(|(x, y)| {
            !crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                (i32::from(x), i32::from(y)),
                playfield_bounds,
                terrain,
            )
        })
}

pub(crate) fn member_team_is_moving_outside_playfield(
    playfield_bounds: Option<PlayfieldBounds>,
    session: &ScenarioSession,
    teams: &TeamScriptVm,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    member: u64,
) -> bool {
    teams.member_team.get(&member).is_some_and(|&team| {
        team_is_moving_outside_playfield(playfield_bounds, session, teams, terrain, team)
    })
}

impl Simulation {

    fn team_action_move_to_waypoint(
        &mut self,
        team_id: u64,
        waypoint: i32,
        first: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        if first {
            let Some(leader) = team_leader(
                self.object_placement_scope_depth(),
                &self.substrate.entities,
                &self.interner,
                &self.team_script_vm,
                team_id,
                rules,
            ) else {
                return;
            };
            let Some(mut cell) = self.session.waypoint_cell(waypoint) else {
                log::warn!("Team {team_id} script3 names invalid waypoint {waypoint}");
                return;
            };
            let target = canonical_team_cell(self.resolved_terrain.as_ref(), cell);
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
                Some(target),
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
            if !team_is_moving_outside_playfield(
                self.playfield_bounds(),
                &self.session,
                &self.team_script_vm,
                self.resolved_terrain.as_ref(),
                team_id,
            ) {
                use crate::sim::movement::infantry_entry::{EntryQueryMode, InfantryEntryArgs};
                let entry = mover_can_enter(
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
                    cell,
                    InfantryEntryArgs::REPAIR,
                    EntryQueryMode::SkipLocomotor,
                    rules,
                )
                .expect("Team script3 uses its member's shared class entry receiver");
                if entry != 0 {
                    let speed = self
                        .substrate
                        .entities
                        .get(leader)
                        .and_then(|entity| self.object_type(entity.type_ref(), rules))
                        .expect("Team leader has its resolved TechnoType")
                        .speed_type;
                    cell = nearby_passable_cell(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        &self.substrate.occupancy,
                        &self.substrate.raw_cell_occupation,
                        &self.substrate.entities,
                        &self.terrain_objects,
                        self.zone_grid.as_ref(),
                        self.path_grid.as_deref(),
                        self.resolved_terrain.as_ref(),
                        self.overlay_grid.as_ref(),
                        self.session.binary_frame(),
                        (i32::from(cell.0), i32::from(cell.1)),
                        NearbyArgs::plain(
                            PassabilityArgs {
                                speed_type: speed,
                                required_zone_id: None,
                                movement_zone: crate::rules::locomotor_type::MovementZone::Normal,
                                bridge_aware_zone: false,
                            },
                            NearbyFootprint::SINGLE,
                        ),
                    )
                    .map_or((0, 0), |(x, y)| (x as i16, y as i16));
                }
            }
            let target =
                (cell != (0, 0)).then(|| canonical_team_cell(self.resolved_terrain.as_ref(), cell));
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
            );
            self.apply_call_follow_ups(rules, effects);
        }
        self.team_coordinate_move(team_id, rules, registry, effects);
    }
}

pub(super) fn canonical_team_cell(
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    (x, y): (i16, i16),
) -> TeamTarget {
    let (x, y) = resolved_terrain.map_or((x, y), |terrain| {
        terrain.native_cell_coord(terrain.native_cell_identity((x, y)))
    });
    TeamTarget::Cell { x, y }
}

impl Simulation {

    fn team_action_force_facing(
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        team_script_vm: &mut TeamScriptVm,
        team_id: u64,
        argument: i32,
    ) {
        let Some(team) = team_script_vm.teams.get(&team_id) else {
            return;
        };
        let desired = argument.wrapping_shl(13) as u16;
        let frame = session.binary_frame();
        let mut finished = true;

        for member in team.members() {
            let Some(entity) = substrate.entities.get_mut(member) else {
                finished = false;
                continue;
            };
            match crate::sim::movement::motion_query::is_moving(entity) {
                Some(true) => finished = false,
                Some(false) => {
                    if entity.body_facing_current(frame) != desired {
                        crate::sim::movement::locomotor_do_turn(entity, desired, frame);
                    }
                }
                None => {
                    log::error!("Team {team_id} Script42 member {member} has no active locomotor");
                    finished = false;
                }
            }
        }
        if finished && let Some(team) = team_script_vm.teams.get_mut(&team_id) {
            team.advance_pending = true;
        }
    }

    fn team_action_patrol_waypoint(
        &mut self,
        team_id: u64,
        waypoint: i32,
        first: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {

        let waypoint_target = canonical_team_cell(
            self.resolved_terrain.as_ref(),
            self.session.waypoint_cell(waypoint).unwrap_or((0, 0)),
        );
        if first {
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
                Some(waypoint_target),
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
        }
        if self.team_script_vm.teams.get(&team_id).is_some_and(|team| {
            team.focus.is_none()
                && script_action_at(
                    self.team_script_vm.scripts.get(&team.script_id),
                    team.cursor,
                )
                .is_some_and(|action| {
                    crate::map::waypoints::waypoint_slot(action.argument).is_some()
                })
        }) {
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
                Some(waypoint_target),
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
        }
        match patrol_scan_due(
            &self.scan_batch,
            self.session.binary_frame(),
            team_id,
            rules,
        ) {
            Some(true) => {
                if let Some(leader) = team_leader(
                    self.object_placement_scope_depth(),
                    &self.substrate.entities,
                    &self.interner,
                    &self.team_script_vm,
                    team_id,
                    rules,
                ) {
                    let threat = crate::sim::world::direct_greatest_threat(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        &mut self.substrate,
                        &self.interner,
                        &self.type_tech_levels,
                        &self.terrain_objects,
                        &self.session,
                        &mut self.scenario_rng,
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
                        rules,
                        registry,
                        leader,
                        ScanMission::Guard,
                    );
                    let focus = self
                        .team_script_vm
                        .teams
                        .get(&team_id)
                        .and_then(|team| team.focus);

                    if threat.is_some()
                        || focus.is_none_or(|focus| {
                            !NavTargetRef::from(focus.target_kind()).same_pointer(
                                waypoint_target.target_kind().into(),
                                self.resolved_terrain.as_ref(),
                            )
                        })
                    {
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
                            threat.map(TeamTarget::from),
                            rules,
                        );
                        self.apply_call_follow_ups(rules, effects);
                    }
                }
            }
            Some(false) => {}
            None => log::error!("Team {team_id} Script16 has an invalid PatrolScan divisor"),
        }
        if self
            .team_script_vm
            .teams
            .get(&team_id)
            .is_some_and(|team| matches!(team.focus, Some(TeamTarget::Object(_))))
        {
            self.team_coordinate_attack(team_id, rules, effects);
        } else {
            self.team_coordinate_move(team_id, rules, registry, effects);
        }
    }
}

pub(super) fn patrol_scan_due(
    scan_batch_slot: &Option<ScanBatch>,
    binary_frame: u32,
    team_id: u64,
    rules: &RuleSet,
) -> Option<bool> {
    let period = rules.general.patrol_scan_frames();
    let frame = binary_frame as i32;
    let Some(turns) = team_update_period(scan_batch_slot) else {
        return frame.checked_rem(period).map(|remainder| remainder == 0);
    };

    let phase = (team_id % u64::from(period.unsigned_abs().max(1))) as i32;
    let remainder = frame.wrapping_add(phase).checked_rem(period)?;
    Some(
        team_own_turn(scan_batch_slot, binary_frame, team_id)
            && (0..turns as i32).contains(&remainder),
    )
}

fn team_attack_check_due(
    scan_batch_slot: &Option<ScanBatch>,
    binary_frame: u32,
    team_id: u64,
) -> bool {
    let frame = binary_frame as i32;
    let Some(turns) = team_update_period(scan_batch_slot) else {
        return attack_check_frame(frame);
    };
    team_own_turn(scan_batch_slot, binary_frame, team_id)
        && frame.wrapping_sub(4).rem_euclid(8) < turns as i32
}

impl Simulation {

    fn team_action_do_mission(
        &mut self,
        team_id: u64,
        mission: i32,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if !self.team_script_vm.teams.contains_key(&team_id) {
            return;
        }

        let members = self.team_script_vm.copy_members(team_id);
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
            if !member_is_live_joined(
                entity,
                team_member_initiated(&self.team_script_vm, team_id, position, member),
                self.object_placement_scope_active(),
            ) || entity.attack_target.target().is_some()
            {
                continue;
            }
            if entity.navigation.nav_com().is_none() {
                let stray = team_stray(&self.team_script_vm, team_id, rules);
                if team_member_distance(
                    &self.substrate.entities,
                    &self.substrate.voxel_anims,
                    &self.terrain_objects,
                    self.resolved_terrain.as_ref(),
                    entity,
                    zone,
                ) > stray.wrapping_mul(2)
                    && mission != MissionType::AreaGuard as i32
                {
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
                    continue;
                }
            }
            let Some(entity) = self.substrate.entities.get(member) else {
                continue;
            };
            if entity.attack_target.target().is_some() || entity.navigation.nav_com().is_some() {
                continue;
            }
            let current = entity.mission.effective().raw();
            if current == mission
                || (mission == MissionType::Guard as i32 && current == MissionType::Unload as i32)
            {
                continue;
            }
            self.substrate.team_member_clear_archive_target(member);
            team_member_queue_mission_id(
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &self.interner,
                &self.houses,
                self.resolved_terrain.as_ref(),
                self.session.binary_frame(),
                member,
                MissionId::from_raw(mission),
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
                None,
                rules,
            );
            self.apply_call_follow_ups(rules, frame_effects);
        }
        self.team_script_vm.restore_member_ids(members);
    }
}

pub(super) fn team_air_transports(
    interner: &StringInterner,
    teams: &TeamScriptVm,
    team_id: u64,
    rules: &RuleSet,
) -> bool {
    let vm = teams;
    vm.teams.get(&team_id).is_some_and(|team| {
        vm.task_force_entries(team).iter().any(|entry| {
            entry.member_type.category == ObjectCategory::Aircraft
                && rules
                    .object_in_category(
                        entry.member_type.category,
                        interner.resolve(entry.member_type.id),
                    )
                    .is_some_and(|object| object.passengers > 0)
        })
    })
}

impl Simulation {

    fn team_action_load_onto_transport(
        &mut self,
        team_id: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let transport_class =
            if team_air_transports(&self.interner, &self.team_script_vm, team_id, rules) {
                EntityCategory::Aircraft
            } else {
                EntityCategory::Unit
            };
        if !self.team_script_vm.teams.contains_key(&team_id) {
            return;
        }

        let members = self.team_script_vm.copy_members(team_id);
        'walk: {
            let transport = members.iter().copied().find(|&member| {
                self.substrate.entities.get(member).is_some_and(|entity| {
                    entity.category() == transport_class
                        && self
                            .object_type(entity.type_ref(), rules)
                            .is_some_and(|object| {
                                i64::from(entity.passenger_role().passenger_count())
                                    < i64::from(object.passengers)
                            })
                })
            });
            let Some(transport) = transport else {
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
                break 'walk;
            };
            if self
                .substrate
                .entities
                .get(transport)
                .is_some_and(|entity| !entity.seldom.radio_contacts.is_empty())
            {
                break 'walk;
            }
            let mut waiting = false;
            for (position, &member) in members.iter().enumerate() {
                if self
                    .team_script_vm
                    .teams
                    .get(&team_id)
                    .is_none_or(|team| team.members.len() <= 1)
                {
                    break;
                }
                self.team_member_join_up(team_id, position, member, rules, frame_effects);
                let Some(entity) = self.substrate.entities.get(member) else {
                    continue;
                };
                if member == transport
                    || !member_is_live_joined(
                        entity,
                        team_member_initiated(&self.team_script_vm, team_id, position, member),
                        self.object_placement_scope_active(),
                    )
                {
                    continue;
                }
                waiting = true;
                if entity.mission.effective() != MissionId::from_known(MissionType::Enter) {
                    team_member_queue_mission(
                        &self.substrate.occupancy,
                        &mut self.substrate.entities,
                        &self.interner,
                        &self.houses,
                        self.resolved_terrain.as_ref(),
                        self.session.binary_frame(),
                        member,
                        MissionType::Enter,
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
                        Some(TeamTarget::Object(transport)),
                        rules,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                    break 'walk;
                }
            }
            if waiting {
                break 'walk;
            }
            let vm = &self.team_script_vm;
            if vm
                .teams
                .get(&team_id)
                .is_some_and(|team| vm.transports_return_on_unload(team))
                && let Some(entity) = self.substrate.entities.get_mut(transport)
            {

                let physical = position_world_coord(&entity.position);
                let (x, y) = self.resolved_terrain.as_ref().map_or(
                    ((physical.x / 256) as i16, (physical.y / 256) as i16),
                    |terrain| {
                        let cells = NativeCellQuery::canonical(terrain);
                        cells.coord(cells.lookup_world(physical.x, physical.y))
                    },
                );
                entity.set_archive_target(Some(crate::sim::combat::TargetKind::Cell(
                    x as u16, y as u16,
                )));
            }
            if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                team.advance_pending = true;
            }
        }
        self.team_script_vm.restore_member_ids(members);
    }

    fn team_action_wait_until_loaded(
        interner: &StringInterner,
        substrate: &ObjectSubstrate,
        team_script_vm: &mut TeamScriptVm,
        team_id: u64,
        rules: &RuleSet,
    ) {
        let Some(team) = team_script_vm.teams.get(&team_id) else {
            return;
        };
        let loading = team.members().any(|member| {
            substrate.entities.get(member).is_some_and(|entity| {
                interner
                    .object_type(entity.type_ref(), rules)
                    .is_some_and(|object| {
                        i64::from(object.passengers)
                            > i64::from(entity.passenger_role().passenger_count())
                    })
            })
        });
        if !loading && let Some(team) = team_script_vm.teams.get_mut(&team_id) {
            team.advance_pending = true;
        }
    }

    fn team_action_unload(
        &mut self,
        team_id: u64,
        argument: i32,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if !self.team_script_vm.teams.contains_key(&team_id) {
            return;
        }

        let members = self.team_script_vm.copy_members(team_id);
        'walk: {
            let mut unloaded = true;
            for (position, &member) in members.iter().enumerate() {
                self.team_member_join_up(team_id, position, member, rules, frame_effects);
                let Some(entity) = self.substrate.entities.get(member) else {
                    continue;
                };
                if !member_is_live_joined(
                    entity,
                    team_member_initiated(&self.team_script_vm, team_id, position, member),
                    self.object_placement_scope_active(),
                ) || entity.passenger_role().passenger_count() == 0
                {
                    continue;
                }
                unloaded = false;
                let coords = object_get_coords(entity, self.resolved_terrain.as_ref());
                let on_building = self
                    .substrate
                    .occupancy
                    .first_building_on_layer(
                        (coords.x / 256) as u16,
                        (coords.y / 256) as u16,
                        MovementLayer::Ground,
                    )
                    .is_some();
                if on_building
                    || entity.mission.effective() == MissionId::from_known(MissionType::Unload)
                {
                    continue;
                }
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
                team_member_queue_mission(
                    &self.substrate.occupancy,
                    &mut self.substrate.entities,
                    &self.interner,
                    &self.houses,
                    self.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    member,
                    MissionType::Unload,
                    rules,
                );
            }
            if !unloaded {
                break 'walk;
            }
            let transport_class =
                team_air_transports(&self.interner, &self.team_script_vm, team_id, rules)
                    .then_some(EntityCategory::Aircraft);
            let vm = &self.team_script_vm;
            let returns = vm
                .teams
                .get(&team_id)
                .is_some_and(|team| vm.transports_return_on_unload(team));
            for &member in &members {
                let Some(entity) = self.substrate.entities.get(member) else {
                    continue;
                };
                let passengers = self
                    .object_type(entity.type_ref(), rules)
                    .map_or(0, |object| object.passengers);
                let transport = passengers != 0
                    && transport_class.is_none_or(|class| entity.category() == class);
                if transport && passengers < 0 {
                    continue;
                }
                if transport && returns {
                    team_remove_member(
                        self.object_placement_scope_depth(),
                        &mut self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &self.session,
                        &mut self.team_script_vm,
                        &self.houses,
                        &mut self.trigger_runtime,
                        team_id,
                        member,
                        false,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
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
                    let archive = self
                        .substrate
                        .entities
                        .get(member)
                        .and_then(GameEntity::archive_target)
                        .map(TeamTarget::from);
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
                        archive,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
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
                    self.substrate.team_member_clear_archive_target(member);
                } else if (transport && matches!(argument, 2 | 3))
                    || (!transport && matches!(argument, 1 | 3))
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
                        member,
                        false,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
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
                        None,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                }
            }
            if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                team.advance_pending = true;
            }
        }
        self.team_script_vm.restore_member_ids(members);
    }

    fn team_action_deploy(
        &mut self,
        team_id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if !self.team_script_vm.teams.contains_key(&team_id) {
            return;
        }

        let members = self.team_script_vm.copy_members(team_id);
        let mut deployed = true;
        for (position, &member) in members.iter().enumerate() {
            self.team_member_join_up(team_id, position, member, rules, frame_effects);
            let Some(entity) = self.substrate.entities.get(member) else {
                continue;
            };
            if !member_is_live_joined(
                entity,
                team_member_initiated(&self.team_script_vm, team_id, position, member),
                self.object_placement_scope_active(),
            ) {
                continue;
            }
            let Some(object) = self.object_type(entity.type_ref(), rules) else {
                continue;
            };
            let unit = entity.category() == EntityCategory::Unit;
            let building = unit
                .then(|| crate::sim::mcv_deploy::deploys_into(&self.interner, entity, rules))
                .flatten();
            let deployer = (unit && object.is_simple_deployer)
                || (entity.category() == EntityCategory::Infantry && object.deployer);
            let unloading =
                entity.mission.effective() == MissionId::from_known(MissionType::Unload);
            let cell = (entity.position.rx() as i16, entity.position.ry() as i16);
            let owner = entity.owner();
            if let Some(building) = building {
                deployed = false;
                if unloading {
                    continue;
                }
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
                    member,
                    rules,
                    registry,
                );
                let placeable = crate::sim::build_site::can_place_building_at(
                    self.playfield_bounds(),
                    self.object_placement_scope_depth(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.debug_tools,
                    &self.houses,
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    rules,
                    registry,
                    building,
                    cell,
                    None,
                    None,
                    None,
                );
                if !placeable {
                    let _ = crate::sim::build_site::flush_for_placement(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        &self.substrate.occupancy,
                        &self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &self.interner,
                        &self.terrain_objects,
                        &self.house_alliances,
                        &self.houses,
                        self.overlay_grid.as_ref(),
                        rules,
                        building,
                        cell,
                        owner,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                }
                foot_mark_put(
                    self.playfield_bounds(),
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &self.interner,
                    &self.session,
                    &self.fog,
                    &mut self.lifecycle_test_events,
                    &mut self.houses,
                    &mut self.zone_grid,
                    &mut self.path_grid,
                    &self.structure_navigation_cells,
                    &mut self.resolved_terrain,
                    &mut self.overlay_grid,
                    &mut self.power_states,
                    &self.trigger_runtime,
                    member,
                    rules,
                    registry,
                );
                if placeable {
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
                    team_member_queue_mission(
                        &self.substrate.occupancy,
                        &mut self.substrate.entities,
                        &self.interner,
                        &self.houses,
                        self.resolved_terrain.as_ref(),
                        self.session.binary_frame(),
                        member,
                        MissionType::Unload,
                        rules,
                    );
                }
            } else if deployer && !unloading {
                team_member_queue_mission(
                    &self.substrate.occupancy,
                    &mut self.substrate.entities,
                    &self.interner,
                    &self.houses,
                    self.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    member,
                    MissionType::Unload,
                    rules,
                );
            }
        }
        if deployed && let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
            team.advance_pending = true;
        }
        self.team_script_vm.restore_member_ids(members);
    }
}

pub(crate) fn team_leader(
    object_placement_scope_depth: u32,
    entities: &EntityStore,
    interner: &StringInterner,
    teams: &TeamScriptVm,
    team_id: u64,
    rules: &RuleSet,
) -> Option<u64> {
    let team = teams.teams.get(&team_id)?;
    let mut leader = team.members.first()?.id;
    let mut best = -1i32;
    for member in &team.members {
        let Some(entity) = entities.get(member.id) else {
            continue;
        };
        let rating = interner
            .object_type(entity.type_ref(), rules)
            .map_or(0, |object| object.leadership_rating);
        if member_is_live_joined(
            entity,
            member.initiated,
            object_placement_scope_active(object_placement_scope_depth),
        ) && rating > best
        {
            leader = member.id;
            best = rating;
        }
    }
    Some(leader)
}

impl Simulation {

    fn team_action_regroup_at_base(
        &mut self,
        team_id: u64,
        argument: i32,
        first: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if first
            && let Some(leader) = team_leader(
                self.object_placement_scope_depth(),
                &self.substrate.entities,
                &self.interner,
                &self.team_script_vm,
                team_id,
                rules,
            )
        {
            let Some(entity) = self.substrate.entities.get(leader) else {
                return;
            };
            let owner = entity.owner();
            let speed_type = self
                .object_type(entity.type_ref(), rules)
                .map(|object| object.speed_type);
            let enemy = crate::sim::house_state::house_state_for_owner_id(&self.houses, owner)
                .and_then(|house| house.enemy_house());
            let cells = self
                .resolved_terrain
                .as_ref()
                .map(crate::map::resolved_terrain::NativeCellQuery::canonical);

            let [own_x, own_y, _] = house_base_coordinate(&self.houses, owner, cells.as_ref());
            let own = [own_x, own_y];
            let enemy = enemy.map(|enemy| {
                let [x, y, _] = house_base_coordinate(&self.houses, enemy, cells.as_ref());
                [x, y]
            });
            let distance = if rules.ares_form() {
                argument.wrapping_add(
                    rules
                        .ares_general()
                        .ai_friendly_distance(rules.general.ai_safe_distance),
                )
            } else {
                rules.general.ai_safe_distance
            };
            let seed = regroup_seed_cell(own, enemy, distance, || {
                self.scenario_rng.next_range_i32_inclusive(0, 255)
            });
            self.team_assign_gather_cell(team_id, seed, speed_type, rules, frame_effects);
        }
        self.team_coordinate_move(team_id, rules, registry, frame_effects);
    }

    fn team_action_gather_at_enemy_base(
        &mut self,
        team_id: u64,
        argument: i32,
        first: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if !first {
            self.team_coordinate_move(team_id, rules, registry, frame_effects);
            return;
        }
        let gather = team_leader(
            self.object_placement_scope_depth(),
            &self.substrate.entities,
            &self.interner,
            &self.team_script_vm,
            team_id,
            rules,
        )
        .and_then(|leader| {
            let entity = self.substrate.entities.get(leader)?;
            let owner = entity.owner();
            let enemy = crate::sim::house_state::house_state_for_owner_id(&self.houses, owner)?
                .enemy_house()?;
            let cells = self
                .resolved_terrain
                .as_ref()
                .map(crate::map::resolved_terrain::NativeCellQuery::canonical);

            let enemy = house_base_coordinate(&self.houses, enemy, cells.as_ref());
            if enemy == [0, 0, 0] {
                return None;
            }
            let own = house_base_coordinate(&self.houses, owner, cells.as_ref());
            let distance = if rules.ares_form() {
                argument.wrapping_add(rules.general.ai_safe_distance)
            } else {
                rules.general.ai_safe_distance
            };
            let seed = gather_seed_cell(
                [own[0], own[1]],
                [enemy[0], enemy[1]],
                crate::sim::movement::ground_pose::position_world_xy(&entity.position),
                distance,
            )?;
            let speed_type = self
                .object_type(entity.type_ref(), rules)
                .map(|object| object.speed_type);
            Some((seed, speed_type))
        });
        let Some((seed, speed_type)) = gather else {
            if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                team.advance_pending = true;
            }
            return;
        };
        self.team_assign_gather_cell(team_id, seed, speed_type, rules, frame_effects);
        self.team_coordinate_move(team_id, rules, registry, frame_effects);
    }

    fn team_assign_gather_cell(
        &mut self,
        team_id: u64,
        seed: (i32, i32),
        speed_type: Option<crate::rules::locomotor_type::SpeedType>,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let cell = speed_type
            .and_then(|speed_type| {
                nearby_passable_cell(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    self.zone_grid.as_ref(),
                    self.path_grid.as_deref(),
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    self.session.binary_frame(),
                    seed,
                    NearbyArgs::plain(
                        PassabilityArgs {
                            speed_type,
                            required_zone_id: None,
                            movement_zone: crate::rules::locomotor_type::MovementZone::Normal,
                            bridge_aware_zone: false,
                        },
                        NearbyFootprint::new(3, 3),
                    ),
                )
            })
            .unwrap_or((0, 0));

        let target = canonical_team_cell(
            self.resolved_terrain.as_ref(),
            (cell.0 as i16, cell.1 as i16),
        );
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
            Some(target),
            rules,
        );
        self.apply_call_follow_ups(rules, frame_effects);
    }

    fn team_action_move_to_own_building(
        &mut self,
        team_id: u64,
        argument: i32,
        first: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if first
            && let Some(leader) = team_leader(
                self.object_placement_scope_depth(),
                &self.substrate.entities,
                &self.interner,
                &self.team_script_vm,
                team_id,
                rules,
            )
            && let Some(building) = team_find_own_building(
                &self.substrate.entities,
                &self.houses,
                self.resolved_terrain.as_ref(),
                leader,
                argument,
            )
            && let Some(cell) = team_building_approach_cell(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.occupancy,
                &self.substrate.raw_cell_occupation,
                &self.substrate.entities,
                &self.interner,
                &self.terrain_objects,
                self.zone_grid.as_ref(),
                self.path_grid.as_deref(),
                self.resolved_terrain.as_ref(),
                self.overlay_grid.as_ref(),
                self.session.binary_frame(),
                leader,
                building,
                rules,
            )
        {

            let target = canonical_team_cell(
                self.resolved_terrain.as_ref(),
                (cell.0 as i16, cell.1 as i16),
            );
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
                Some(target),
                rules,
            );
            self.apply_call_follow_ups(rules, frame_effects);
        }
        let Some(team) = self.team_script_vm.teams.get_mut(&team_id) else {
            return;
        };
        if team.mission_target.is_some() {
            self.team_coordinate_move(team_id, rules, registry, frame_effects);
        } else {
            team.advance_pending = true;
        }
    }
}

fn team_find_own_building(
    entities: &EntityStore,
    houses: &Houses,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    leader: u64,
    argument: i32,
) -> Option<u64> {
    let index = argument & 0xFFFF;
    let mode = (argument as u32) >> 16;
    let leader = entities.get(leader)?;
    let house = crate::sim::house_state::house_state_for_owner_id(houses, leader.owner())?;
    let terrain = resolved_terrain;
    let buildings: Vec<(u64, [i32; 3])> = house
        .base_projection()
        .buildings()
        .iter()
        .filter_map(|&id| {
            let building = entities.get(id)?;
            (building.seldom.type_facts.base_plan_type_index() == index)
                .then(|| (id, location_xyz(building, terrain)))
        })
        .collect();
    own_building_pick(
        &buildings,
        location_xyz(leader, terrain),
        mode,
        |building| building_threat(entities, houses, resolved_terrain, leader.owner(), building),
    )
}

fn team_building_approach_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    leader: u64,
    building: u64,
    rules: &RuleSet,
) -> Option<(u16, u16)> {
    let leader = entities.get(leader)?;
    let object = interner.object_type(leader.type_ref(), rules)?;
    let building = entities.get(building)?;
    let location = position_world_coord(&building.position);
    let seed = (
        i32::from((location.x / 256) as i16),
        i32::from((location.y / 256) as i16),
    );
    let leader_location = position_world_coord(&leader.position);
    let leader_cell = (
        (leader_location.x / 256) as u16,
        (leader_location.y / 256) as u16,
    );
    let terrain = resolved_terrain?;
    let zone = zone_grid?.get_zone_id_native(
        terrain,
        leader_cell,
        object.movement_zone,
        leader.on_bridge(),
    )?;
    nearby_passable_cell(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        terrain_objects,
        zone_grid,
        path_grid,
        resolved_terrain,
        overlays,
        binary_frame,
        seed,
        NearbyArgs::plain(
            PassabilityArgs {
                speed_type: object.speed_type,
                required_zone_id: Some(zone),
                movement_zone: object.movement_zone,
                bridge_aware_zone: false,
            },
            NearbyFootprint::SINGLE,
        ),
    )
    .filter(|&cell| cell != (0, 0))
}

impl Simulation {

    fn team_action_attack_waypoint(
        &mut self,
        team_id: u64,
        waypoint: i32,
        first: bool,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if first {
            let target = team_waypoint_blocker(
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.terrain_objects,
                &self.session,
                self.resolved_terrain.as_ref(),
                waypoint,
            )
            .map(|(target, blocker)| match blocker {
                Some(BlockingObject::Entity(object) | BlockingObject::Terrain(object)) => {
                    TeamTarget::Object(object)
                }
                None => target,
            });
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
            );
            self.apply_call_follow_ups(rules, frame_effects);
        }
        let Some(team) = self.team_script_vm.teams.get(&team_id) else {
            return;
        };
        if team.mission_target.is_none()
            || team_out_of_ammo(
                &self.substrate.entities,
                &self.interner,
                &self.team_script_vm,
                team_id,
                rules,
            )
        {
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
                None,
                rules,
            );
            self.apply_call_follow_ups(rules, frame_effects);
            if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                team.advance_pending = true;
            }
            return;
        }
        self.team_coordinate_attack(team_id, rules, frame_effects);
    }

    fn team_action_spy_waypoint(
        &mut self,
        team_id: u64,
        waypoint: i32,
        first: bool,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        if first {
            let target = self
                .session
                .waypoint_cell(waypoint)
                .map(|cell| canonical_team_cell(self.resolved_terrain.as_ref(), cell));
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
            );
            self.apply_call_follow_ups(rules, effects);
        }
        let Some(team) = self.team_script_vm.teams.get(&team_id) else {
            return;
        };
        match team.mission_target {
            Some(target @ TeamTarget::Cell { .. }) => {
                let cell = target
                    .target_kind()
                    .tarcom_cell(self.resolved_terrain.as_ref())
                    .expect("a retained Cell has a coordinate");
                let Some(BlockingObject::Entity(object) | BlockingObject::Terrain(object)) =
                    find_blocking_object(
                        &self.substrate.occupancy,
                        &self.substrate.entities,
                        &self.terrain_objects,
                        cell,
                        MovementLayer::Ground,
                    )
                else {
                    return;
                };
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
                    Some(TeamTarget::Object(object)),
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);
            }
            Some(TeamTarget::Object(_)) => {}
            None => {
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
                    None,
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);
                if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                    team.advance_pending = true;
                }
                return;
            }
        }
        self.team_coordinate_attack(team_id, rules, effects);
    }
}

fn team_waypoint_blocker(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    waypoint: i32,
) -> Option<(TeamTarget, Option<BlockingObject>)> {
    let cell = session.waypoint_cell(waypoint)?;
    let target = canonical_team_cell(resolved_terrain, cell);
    let TeamTarget::Cell { x, y } = target else {
        unreachable!("canonical_team_cell returns a Cell target")
    };
    let layer = resolved_terrain.map_or(MovementLayer::Ground, |terrain| {
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        if cells.flags(cells.lookup(cell)) & 0x100 != 0 {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        }
    });
    Some((
        target,
        find_blocking_object(
            occupancy,
            entities,
            terrain_objects,
            (x as u16, y as u16),
            layer,
        ),
    ))
}

impl Simulation {

    fn team_action_attack_waypoint_building(
        &mut self,
        team_id: u64,
        waypoint: i32,
        first: bool,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        if first {
            let target = team_waypoint_blocker(
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.terrain_objects,
                &self.session,
                self.resolved_terrain.as_ref(),
                waypoint,
            )
            .and_then(|(_, blocker)| {
                let Some(BlockingObject::Entity(id)) = blocker else {
                    return None;
                };
                self.substrate
                    .entities
                    .get(id)
                    .filter(|entity| entity.category() == EntityCategory::Structure)
                    .map(|_| TeamTarget::Object(id))
            });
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
            );
            self.apply_call_follow_ups(rules, effects);
        }
        let Some(team) = self.team_script_vm.teams.get(&team_id) else {
            return;
        };
        if team.mission_target.is_some()
            && !team_out_of_ammo(
                &self.substrate.entities,
                &self.interner,
                &self.team_script_vm,
                team_id,
                rules,
            )
        {
            self.team_coordinate_attack(team_id, rules, effects);
            return;
        }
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
            None,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
            team.advance_pending = true;
        }
    }

    fn team_action_attack_quarry(
        &mut self,
        team_id: u64,
        quarry: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some(team) = self.team_script_vm.teams.get(&team_id) else {
            return;
        };
        if team.mission_target.is_none()
            && let Some(leader) = team_leader(
                self.object_placement_scope_depth(),
                &self.substrate.entities,
                &self.interner,
                &self.team_script_vm,
                team_id,
                rules,
            )
        {
            let target = team_quarry_threat(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &mut self.substrate,
                &self.interner,
                &self.type_tech_levels,
                &self.terrain_objects,
                &self.session,
                &mut self.scenario_rng,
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
                team_id,
                leader,
                quarry,
                rules,
                registry,
            );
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
                target.map(TeamTarget::from),
                rules,
            );
            self.apply_call_follow_ups(rules, frame_effects);
        }
        let Some(team) = self.team_script_vm.teams.get(&team_id) else {
            return;
        };
        let finished = team.mission_target.is_none()
            || team_out_of_ammo(
                &self.substrate.entities,
                &self.interner,
                &self.team_script_vm,
                team_id,
                rules,
            );
        if finished && let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
            team.advance_pending = true;
        }
        self.team_coordinate_attack(team_id, rules, frame_effects);
    }
}

fn team_out_of_ammo(
    entities: &EntityStore,
    interner: &StringInterner,
    teams: &TeamScriptVm,
    team_id: u64,
    rules: &RuleSet,
) -> bool {
    teams.teams.get(&team_id).is_none_or(|team| {
        team.members().all(|member| {
            entities.get(member).is_some_and(|entity| {
                interner
                    .object_type(entity.type_ref(), rules)
                    .is_some_and(|object| object.ammo > 0 && member_ammo(entity, object) <= 0)
            })
        })
    })
}

impl Simulation {

    fn team_action_attack_enemy_building(
        &mut self,
        team_id: u64,
        argument: i32,
        first: bool,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some(team) = self.team_script_vm.teams.get(&team_id) else {
            return;
        };

        let unit = team
            .members()
            .next()
            .filter(|_| first && team.mission_target.is_none());
        if let Some(unit) = unit
            && let Some(building) = team_find_target_building(
                &self.substrate.entities,
                &self.interner,
                &self.house_alliances,
                &self.team_script_vm,
                &self.houses,
                self.resolved_terrain.as_ref(),
                team_id,
                unit,
                argument,
            )
        {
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
                Some(TeamTarget::Object(building)),
                rules,
            );
            self.apply_call_follow_ups(rules, frame_effects);
        }
        let Some(team) = self.team_script_vm.teams.get(&team_id) else {
            return;
        };
        if team.mission_target.is_some()
            && !team_out_of_ammo(
                &self.substrate.entities,
                &self.interner,
                &self.team_script_vm,
                team_id,
                rules,
            )
        {
            self.team_coordinate_attack(team_id, rules, frame_effects);
            return;
        }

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
            None,
            rules,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
            team.advance_pending = true;
        }
    }

    fn team_action_move_to_enemy_building(
        &mut self,
        team_id: u64,
        argument: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some(team) = self.team_script_vm.teams.get(&team_id) else {
            return;
        };
        let unit = team
            .members()
            .next()
            .filter(|_| team.mission_target.is_none());
        if let Some(unit) = unit {

            if let Some(building) = team_find_target_building(
                &self.substrate.entities,
                &self.interner,
                &self.house_alliances,
                &self.team_script_vm,
                &self.houses,
                self.resolved_terrain.as_ref(),
                team_id,
                unit,
                argument,
            ) {
                let target = team_building_approach_cell(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.interner,
                    &self.terrain_objects,
                    self.zone_grid.as_ref(),
                    self.path_grid.as_deref(),
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    self.session.binary_frame(),
                    unit,
                    building,
                    rules,
                )

                .map(|(x, y)| {
                    canonical_team_cell(self.resolved_terrain.as_ref(), (x as i16, y as i16))
                });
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
                );
                self.apply_call_follow_ups(rules, frame_effects);
            }

            if let Some(team) = self.team_script_vm.teams.get_mut(&team_id)
                && team.mission_target.is_none()
            {
                team.advance_pending = true;
            }
        }
        self.team_coordinate_move(team_id, rules, registry, frame_effects);
    }
}

pub(super) fn team_find_target_building(
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    teams: &TeamScriptVm,
    houses: &Houses,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    team_id: u64,
    unit: u64,
    argument: i32,
) -> Option<u64> {
    let index = argument & 0xFFFF;
    let mode = (argument as u32) >> 16;
    let unit_entity = entities.get(unit)?;
    let owner = unit_entity.owner();
    let enemy = houses.get(&owner).and_then(|house| house.enemy_house());
    let terrain = resolved_terrain;
    let buildings: Vec<TargetBuilding> = entities
        .iter_sorted()
        .filter(|(_, building)| {
            building.category() == EntityCategory::Structure
                && building.seldom.type_facts.base_plan_type_index() == index
        })
        .map(|(id, building)| TargetBuilding {
            id,
            location: location_xyz(building, terrain),
            enemy_owned: Some(building.owner()) == enemy,
            allied: alliances.is_allied(interner, owner, building.owner()),
            passive: houses
                .get(&building.owner())
                .is_some_and(|house| house.multiplay_passive()),
        })
        .collect();
    let vm = teams;
    let only_enemy = vm
        .teams
        .get(&team_id)
        .and_then(|team| team.team_type_id)
        .and_then(|id| vm.team_type_ini.get(&id))
        .is_some_and(|metadata| metadata.only_target_house_enemy);
    target_building_pick(
        &buildings,
        location_xyz(unit_entity, terrain),
        mode,
        only_enemy,
        |building| building_threat(entities, houses, resolved_terrain, owner, building),
    )
}

fn building_threat(
    entities: &EntityStore,
    houses: &Houses,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    owner: InternedId,
    building: u64,
) -> i32 {
    let coords = entities
        .get(building)
        .map(|building| crate::sim::movement::ground_pose::object_get_coords(building, terrain))
        .expect("a scored building is live");
    let cell = crate::util::lepton::lepton_to_cell_packed;
    house_threat_at_cell(houses, terrain, owner, (cell(coords.x), cell(coords.y)))
        .expect("building scoring requires its native House threat source")
}

impl Simulation {

    fn team_coordinate_attack(
        &mut self,
        team_id: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some(team) = self.team_script_vm.teams.get_mut(&team_id) else {
            return;
        };
        if team.focus.is_none() {
            team.focus = team.mission_target;
        }
        let mut focus = team.focus;
        let has_members = !team.members.is_empty();
        let leader = team_leader(
            self.object_placement_scope_depth(),
            &self.substrate.entities,
            &self.interner,
            &self.team_script_vm,
            team_id,
            rules,
        );

        if let Some(TeamTarget::Cell { x, y }) = focus
            && has_members
            && leader
                .and_then(|leader| self.substrate.entities.get(leader))
                .is_some_and(|entity| entity.category() != EntityCategory::Aircraft)
            && let Some(BlockingObject::Entity(object) | BlockingObject::Terrain(object)) =
                find_blocking_object(
                    &self.substrate.occupancy,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    (x as u16, y as u16),
                    MovementLayer::Ground,
                )
            && let Some(team) = self.team_script_vm.teams.get_mut(&team_id)
        {
            focus = Some(TeamTarget::Object(object));
            team.focus = focus;
        }

        if team_attack_check_due(&self.scan_batch, self.session.binary_frame(), team_id)
            && let (Some(leader), Some(target)) = (leader, focus)
            && selected_weapon_fire_error(
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &self.fog,
                &self.house_alliances,
                &self.active_wave_links,
                &self.houses,
                self.resolved_terrain.as_ref(),
                self.overlay_grid.as_ref(),
                &self.power_states,
                rules,
                leader,
                target.target_kind(),
                true,
            ) == FireError::Illegal
            && let Some(team) = self.team_script_vm.teams.get_mut(&team_id)
        {
            team.retarget = true;
        }
        let vm = &self.team_script_vm;
        let Some(team) = vm.teams.get(&team_id) else {
            return;
        };
        let Some(target) = focus.filter(|_| has_members) else {
            if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                team.advance_pending = true;
            }
            return;
        };
        let action = team.current_action(vm);
        let droppod = team
            .team_type_id
            .and_then(|id| vm.team_type_ini.get(&id))
            .is_some_and(|metadata| metadata.droppod);

        let members = self.team_script_vm.copy_members(team_id);
        'walk: {
            let mut busy = false;

            for (position, &member) in members.iter().enumerate() {
                let Some(team) = self.team_script_vm.teams.get(&team_id) else {
                    break 'walk;
                };
                let Some(mut entity) = self.substrate.entities.get(member) else {
                    continue;
                };
                let mut initiated = team.member_initiated(position, member);
                if member_awaits_join_up(entity, initiated, self.object_placement_scope_active()) {
                    self.team_member_join_up(team_id, position, member, rules, frame_effects);
                    let Some(joining) = self.substrate.entities.get(member) else {
                        continue;
                    };
                    entity = joining;
                    initiated =
                        team_member_initiated(&self.team_script_vm, team_id, position, member);
                }
                if !member_is_live_joined(entity, initiated, self.object_placement_scope_active()) {
                    busy |= droppod && entity.lifecycle.in_limbo();
                    continue;
                }
                let infiltrates = action == 15
                    && entity.category() == EntityCategory::Infantry
                    && self
                        .object_type(entity.type_ref(), rules)
                        .is_some_and(|object| object.infiltrate);
                let mission = entity.mission.effective().raw();
                if infiltrates {
                    team_member_queue_mission(
                        &self.substrate.occupancy,
                        &mut self.substrate.entities,
                        &self.interner,
                        &self.houses,
                        self.resolved_terrain.as_ref(),
                        self.session.binary_frame(),
                        member,
                        MissionType::Capture,
                        rules,
                    );
                    team_member_assign_target(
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
                        target,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                    let Some(capturing) = self.substrate.entities.get(member) else {
                        continue;
                    };
                    entity = capturing;
                } else if ![
                    MissionType::Attack,
                    MissionType::Enter,
                    MissionType::Capture,
                    MissionType::Sabotage,
                ]
                .iter()
                .any(|&kept| mission == kept as i32)
                {
                    crate::sim::radio::transmit_object_message_to_contact(
                        &mut self.substrate,
                        &self.interner,
                        &self.house_alliances,
                        &self.houses,
                        &self.ares_tunnels,
                        &self.terrain_objects,
                        self.resolved_terrain.as_ref(),
                        self.session.binary_frame(),
                        &mut self.lifecycle_test_events,
                        member,
                        crate::sim::radio::RadioMessage::Break,
                        rules,
                    );
                    team_member_queue_mission(
                        &self.substrate.occupancy,
                        &mut self.substrate.entities,
                        &self.interner,
                        &self.houses,
                        self.resolved_terrain.as_ref(),
                        self.session.binary_frame(),
                        member,
                        MissionType::Attack,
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
                        None,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                    let Some(attacking) = self.substrate.entities.get(member) else {
                        continue;
                    };
                    entity = attacking;
                }
                if entity.attack_target.target().is_none() {
                    team_member_assign_target(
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
                        target,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                    let Some(aimed) = self.substrate.entities.get(member) else {
                        continue;
                    };
                    entity = aimed;
                }
                let spent_aircraft = entity.category() == EntityCategory::Aircraft
                    && self
                        .object_type(entity.type_ref(), rules)
                        .is_some_and(|object| {
                            crate::sim::combat::combat_weapon::primary_for_tier(
                                object,
                                entity.veterancy.rank(),
                            )
                            .is_some()
                                && member_ammo(entity, object) <= 0
                        });
                busy |= !spent_aircraft;
            }
            if !busy && let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                team.advance_pending = true;
            }
        }
        self.team_script_vm.restore_member_ids(members);
    }
}

pub(super) const fn guard_frames(argument: i32) -> i32 {
    argument.wrapping_mul(15)
}

pub(super) fn regroup_seed_cell(
    own: [i32; 2],
    enemy: Option<[i32; 2]>,
    safe_distance: i32,
    draw: impl FnOnce() -> i32,
) -> (i32, i32) {
    let facing = match enemy {
        None => (draw() as u16 & 0xFF) << 8,
        Some(enemy) => facing_towards(own, enemy),
    };
    safe_distance_cell(own, facing, safe_distance)
}

pub(super) fn gather_seed_cell(
    own: [i32; 2],
    enemy: [i32; 2],
    leader: [i32; 2],
    safe_distance: i32,
) -> Option<(i32, i32)> {
    if enemy == [0, 0] {
        return None;
    }
    let own = if own == [0, 0] { leader } else { own };
    Some(safe_distance_cell(
        enemy,
        facing_towards(enemy, own),
        safe_distance,
    ))
}

pub(super) const fn attack_check_frame(frame: i32) -> bool {
    frame % 8 == 4
}

fn facing_towards(from: [i32; 2], to: [i32; 2]) -> u16 {
    crate::util::direction_tables::facing16_from_delta(
        to[0].wrapping_sub(from[0]),
        to[1].wrapping_sub(from[1]),
    )
}

pub(super) fn safe_distance_cell(from: [i32; 2], facing: u16, safe_distance: i32) -> (i32, i32) {
    let point =
        crate::util::native_trig::facing_step_world_xy(from, facing, safe_distance.wrapping_shl(8));
    (
        i32::from((point[0] / 256) as i16),
        i32::from((point[1] / 256) as i16),
    )
}

fn member_ammo(entity: &GameEntity, object: &crate::rules::object_type::ObjectType) -> i32 {
    entity.ammo().map_or(object.ammo, |ammo| ammo.current())
}

fn location_xyz(
    entity: &GameEntity,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> [i32; 3] {
    let location = crate::sim::movement::ground_pose::object_location(entity, terrain);
    [location.x, location.y, location.z]
}

fn building_pick_score(
    mode: u32,
    threat: impl FnOnce() -> i32,
    location: [i32; 3],
    from: [i32; 3],
) -> i32 {
    let distance = || crate::util::native_x87::distance_3d_leptons(location, from);
    match mode {
        0 => i32::MAX.wrapping_sub(threat()),
        1 => threat(),
        2 => i32::MAX.wrapping_sub(distance()),
        3 => distance(),
        _ => -1,
    }
}

pub(super) fn own_building_pick(
    buildings: &[(u64, [i32; 3])],
    from: [i32; 3],
    mode: u32,
    mut threat_at: impl FnMut(u64) -> i32,
) -> Option<u64> {
    let mut best = None;
    let mut best_score = -1i32;
    for &(id, location) in buildings {
        let score = building_pick_score(mode, || threat_at(id), location, from);
        if score > best_score {
            best_score = score;
            best = Some(id);
        }
    }
    best
}

pub(super) struct TargetBuilding {
    pub(super) id: u64,

    pub(super) location: [i32; 3],

    pub(super) enemy_owned: bool,

    pub(super) allied: bool,

    pub(super) passive: bool,
}

pub(super) fn target_building_pick(
    buildings: &[TargetBuilding],
    from: [i32; 3],
    mode: u32,
    only_enemy: bool,
    mut threat_at: impl FnMut(u64) -> i32,
) -> Option<u64> {
    let (mut enemy_best, mut enemy_score) = (None, -1i32);
    let (mut any_best, mut any_score) = (None, -1i32);
    for building in buildings {
        if !building.enemy_owned && building.allied && !building.passive {
            continue;
        }
        let score = building_pick_score(mode, || threat_at(building.id), building.location, from);
        if score > enemy_score && building.enemy_owned {
            enemy_score = score;
            enemy_best = Some(building.id);
        }
        if score > any_score {
            any_score = score;
            any_best = Some(building.id);
        }
    }
    if only_enemy { enemy_best } else { any_best }
}

#[cfg(all(test, tests_sim_t_z))]
#[path = "force_facing_tests.rs"]
mod force_facing_tests;
#[cfg(all(test, tests_sim_t_z))]
#[path = "removal_actions_tests.rs"]
mod removal_tests;
#[cfg(all(test, tests_sim_t_z))]
#[path = "actions_tests.rs"]
mod tests;
#[cfg(all(test, tests_sim_t_z))]
#[path = "transport_actions_tests.rs"]
mod transport_tests;

#[cfg(all(test, tests_sim_t_z))]
#[path = "unpanic_tests.rs"]
mod unpanic_tests;

#[cfg(all(test, tests_sim_t_z))]
#[path = "world_actions_tests.rs"]
mod world_actions_tests;

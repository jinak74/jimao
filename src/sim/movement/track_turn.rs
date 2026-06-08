use super::track_process::TrackFamily;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::NavTargetRef;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionType;
use crate::sim::movement::foot_path::foot_path_zone_precheck;
use crate::sim::movement::track_path::complete_pending_order;
use crate::sim::movement::track_path::track_navcom_stop;
use crate::sim::movement::track_path::track_zone_drop;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::{FrameEffects, Simulation};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TrackProcessEntry {
    Movement,
    Tail,
    Return,
}

pub(super) fn sample(latched: &mut bool, rotating: bool) -> bool {
    let completed = *latched && !rotating;
    *latched = rotating;
    completed
}

pub(super) fn admit_track_entry(entity: &mut GameEntity, has_turret: bool) -> bool {
    let queue_eight = entity
        .navigation
        .path_replay()
        .remaining_directions()
        .first()
        == Some(&8);
    let Some(loco) = entity.locomotor.as_mut() else {
        return false;
    };
    let Some(family) = TrackFamily::from_kind(loco.active_kind()) else {
        return false;
    };
    let Some(mut track) = loco.track_progress(family) else {
        return false;
    };
    let valid = loco.track_valid(family).unwrap();
    let latched = loco.track_turn_latched(family).unwrap();
    let admitted = ((valid && track.turn_index() != -1) || queue_eight) && (!latched || has_turret);
    if !admitted {
        track.clear_residual();
        loco.store_track_progress(family, track);
    }
    admitted
}

impl Simulation {

    pub(crate) fn process_track_turn(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
        bridge_state_changed: &mut bool,
    ) -> Result<TrackProcessEntry, crate::sim::world::FrameAdvanceError> {
        let frame = self.session.binary_frame();
        let Some(entity) = self.substrate.entities.get(id) else {
            return Ok(TrackProcessEntry::Return);
        };
        if entity.death.is_dying() || !entity.lifecycle.object_alive() {
            return Ok(TrackProcessEntry::Return);
        }
        if super::track_head::active_track_family(entity).is_some() {
            return Ok(TrackProcessEntry::Movement);
        }
        if !entity
            .locomotor
            .as_ref()
            .is_some_and(|l| matches!(l.active_kind(), LocomotorKind::Drive | LocomotorKind::Ship))
        {
            return Ok(TrackProcessEntry::Movement);
        }

        if !self.quiet(id)
            && matches!(entity.navigation.nav_com(), Some(NavTargetRef::Cell { rx, ry })
                if (rx, ry) == (entity.position.rx(), entity.position.ry()))
        {
            track_navcom_stop(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.terrain_objects,
                &self.session,
                &self.debug_tools,
                &mut self.scenario_rng,
                &self.fog,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &self.team_script_vm,
                &self.houses,
                self.zone_grid.as_ref(),
                &self.path_grid,
                &self.resolved_terrain,
                &self.shared_cell_dummy,
                self.overlay_grid.as_ref(),
                &self.ares_firestorm,
                &self.ares_tunnels,
                &self.trigger_runtime,
                id,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
            return Ok(TrackProcessEntry::Return);
        }
        let loco = entity.locomotor.as_ref().unwrap();
        let family = TrackFamily::from_kind(loco.active_kind()).unwrap();

        if loco.track_turn_latched(family).is_none() {
            self.substrate
                .entities
                .get_mut(id)
                .unwrap()
                .locomotor
                .as_mut()
                .unwrap()
                .ensure_installed_track_state();
        }
        let entity = self.substrate.entities.get(id).unwrap();
        let current = super::ground_pose::position_world_coord(&entity.position);
        let loco = entity.locomotor.as_ref().unwrap();
        let mut latched = loco.track_turn_latched(family).unwrap();
        let valid = loco.track_valid(family).unwrap();
        let destination = loco.track_destination(family);

        if entity.mission.current().known() == Some(MissionType::Guard)
            && !valid
            && destination.is_some_and(|dest| dest == current)
        {
            track_navcom_stop(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.terrain_objects,
                &self.session,
                &self.debug_tools,
                &mut self.scenario_rng,
                &self.fog,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &self.team_script_vm,
                &self.houses,
                self.zone_grid.as_ref(),
                &self.path_grid,
                &self.resolved_terrain,
                &self.shared_cell_dummy,
                self.overlay_grid.as_ref(),
                &self.ares_firestorm,
                &self.ares_tunnels,
                &self.trigger_runtime,
                id,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
            return Ok(TrackProcessEntry::Return);
        }
        let rotating = entity.body_facing.is_rotating(frame);
        let was_latched = latched;
        let completed = sample(&mut latched, rotating);
        if latched != was_latched {
            self.substrate
                .entities
                .get_mut(id)
                .unwrap()
                .locomotor
                .as_mut()
                .unwrap()
                .store_track_turn_latched(family, latched);
        }

        if rotating {
            return Ok(TrackProcessEntry::Tail);
        }
        if completed {
            *bridge_state_changed |= self.per_cell_process(
                id,
                super::per_cell::PerCellReason::TurnComplete,
                rules,
                registry,
                effects,
            )?;

            if !self.substrate.entities.get(id).is_some_and(|e| {
                e.lifecycle.object_alive() && !e.lifecycle.in_limbo() && !e.is_falling_down()
            }) {
                return Ok(TrackProcessEntry::Return);
            }
        }
        let movement = track_movement_gates(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.team_script_vm,
            self.zone_grid.as_ref(),
            self.resolved_terrain.as_ref(),
            id,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        Ok(if movement {
            TrackProcessEntry::Movement
        } else {
            TrackProcessEntry::Tail
        })
    }

    pub(crate) fn track_process_rest_tail(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        if !self.substrate.entities.get(id).is_some_and(|entity| {
            entity.lifecycle.object_alive()
                && entity
                    .locomotor
                    .as_ref()
                    .is_some_and(|loco| TrackFamily::from_kind(loco.active_kind()).is_some())
        }) {
            return;
        }

        complete_pending_order(
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            id,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        if let Some(entity) = self.substrate.entities.get_mut_if(id, |entity| {
            entity.locomotor.as_ref().is_some_and(|loco| {

                TrackFamily::from_kind(loco.active_kind()).is_some_and(|family| {
                    entity.foot_speed.speed_fraction_is_positive()
                        && entity.lifecycle.object_alive()
                        && loco.track_destination(family).is_none()
                        && loco.track_head(family).is_none()
                        && entity
                            .navigation
                            .path_replay()
                            .remaining_directions()
                            .is_empty()
                })
            })
        }) {
            entity
                .foot_speed
                .set_speed_fraction(crate::util::fixed_math::SIM_ZERO);
        }
    }
}

fn track_movement_gates(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    teams: &TeamScriptVm,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    let moving = super::motion_query::is_moving(entity).unwrap_or(false);
    let mission = entity.mission.effective().known();

    if (mission == Some(MissionType::Guard) && !moving) || mission == Some(MissionType::Unload) {
        return false;
    }
    if !moving
        && entity
            .navigation
            .path_replay()
            .remaining_directions()
            .is_empty()
    {

        if let Some(target) = entity.navigation.nav_com()
            && let Ok(coord) = super::navcom::nav_target_coordinate(
                target,
                Some(id),
                &*entities,
                voxel_anims,
                terrain_objects,
                resolved_terrain,
                Some((rules, interner)),
            )
        {
            let terrain = resolved_terrain;
            if let Some(entity) = entities.get_mut(id) {
                super::navcom::track_move_to(entity, coord, terrain, session.binary_frame());
            }
        }
        return false;
    }

    if entity.in_playfield() && mission != Some(MissionType::Enter) && moving {
        let destination = super::track_path::track_destination_or_null(entity);

        if let Ok(false) = foot_path_zone_precheck(
            playfield_bounds,
            playfield_size_height,
            &*entities,
            interner,
            session,
            teams,
            zone_grid,
            resolved_terrain,
            id,
            destination,
            rules,
        ) {
            track_zone_drop(&mut *call_follow_ups, id);
            return false;
        }
    }
    true
}

#[cfg(all(test, tests_sim_movement))]
#[path = "track_turn_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_movement))]
#[path = "track_rest_tests.rs"]
mod rest_tests;

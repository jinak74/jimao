use super::ground_pose::position_world_coord;
use super::locomotor::MovementLayer;
use super::track_process::{TrackFamily, TrackInvocation, TrackPayment, TrackProcess};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::{DriveCoord, TrackProgress};
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::cell_contact::uncloak_contacts_at_cell;
use crate::sim::movement::foot_approach::object_crushable_by_unit;
use crate::sim::movement::foot_coordinate::foot_navigation_coordinate;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::movement::locomotor_owner::try_end_piggyback;
use crate::sim::movement::track_fresh::scatter_blocked_track_list;
use crate::sim::movement::track_path::assign_null_destination;
use crate::sim::movement::tube_movement::track_tube_head;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::cell_objects;
use crate::sim::world::cell_overlay;
use crate::sim::world::entity_object_type;
use crate::sim::world::foot_can_enter;
use crate::sim::world::next_cell_object;
use crate::sim::world::{FrameEffects, Simulation};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TrackWorldEvent {
    MarkRemove,
    SetCoords,
    MarkPut,
    PerCell,
    Arrival,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct TrackPass {
    pub moved: u32,
    pub aborted: bool,
    pub bridge_state_changed: bool,
}

impl TrackPass {
    fn abort(mut self) -> Self {
        self.aborted = true;
        self
    }
}

fn progress(entity: &GameEntity, family: TrackFamily) -> Option<TrackProgress> {
    entity.locomotor.as_ref()?.track_progress(family)
}

fn head(entity: &GameEntity, family: TrackFamily) -> DriveCoord {
    entity
        .locomotor
        .as_ref()
        .and_then(|loco| loco.track_head(family))
        .unwrap_or(DriveCoord { x: 0, y: 0, z: 0 })
}

fn head_or_null(entity: Option<&GameEntity>, family: TrackFamily) -> DriveCoord {
    entity
        .map(|entity| head(entity, family))
        .unwrap_or(DriveCoord { x: 0, y: 0, z: 0 })
}

fn set_head(entity: &mut GameEntity, family: TrackFamily, value: Option<DriveCoord>) {
    if let Some(loco) = entity.locomotor.as_mut() {
        loco.store_track_head(family, value);
    }
}

fn set_track_valid(entity: &mut GameEntity, family: TrackFamily, value: bool) {
    if let Some(loco) = entity.locomotor.as_mut() {
        loco.store_track_valid(family, value);
    }
}

fn cell(coord: DriveCoord) -> (u16, u16) {
    ((coord.x / 256) as u16, (coord.y / 256) as u16)
}

impl Simulation {

    pub(crate) fn pickup_crate_at(
        &mut self,
        id: u64,
        cell: (i16, i16),
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        match registry {
            Some(registry) => {
                crate::sim::crates::pickup_crate(self, rules, registry, cell, id, effects)
            }
            None => true,
        }
    }
}

pub(crate) fn leave_crate_pickup(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    call_follow_ups: &mut CallFollowUps,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    id: u64,
    cell: (i16, i16),
    registry: Option<&OverlayTypeRegistry>,
) {
    let Some(registry) = registry else {
        return;
    };
    if crate::sim::crates::crate_pickup_due(
        playfield_bounds,
        playfield_size_height,
        terrain,
        shared_cell_dummy,
        overlays,
        registry,
        cell,
    ) {
        call_follow_ups.push(crate::sim::world::CallFollowUp::PickupCrate { id, cell });
    }
}

pub(crate) fn force_track(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    id: u64,
    selector: i32,
    supplied: DriveCoord,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> bool {
    use crate::rules::locomotor_type::LocomotorKind;
    let ares = rules.ares_form();
    let Some(entity) = substrate.entities.get_mut(id) else {
        return false;
    };
    let Some(family) = entity
        .locomotor
        .as_ref()
        .and_then(|loco| match loco.active_kind() {
            LocomotorKind::Drive => Some(TrackFamily::Drive),
            LocomotorKind::Ship => Some(TrackFamily::Ship),
            _ => None,
        })
    else {
        return false;
    };
    let loco = entity.locomotor.as_mut().unwrap();
    loco.ensure_installed_track_state();
    let mut progress = loco.track_progress(family).unwrap();
    progress.select_forced(selector);
    loco.store_track_progress(family, progress);
    if supplied == (DriveCoord { x: 0, y: 0, z: 0 }) {
        return false;
    }
    loco.store_track_head(family, Some(supplied));
    loco.store_track_valid(family, true);

    leave_crate_pickup(
        playfield_bounds,
        playfield_size_height,
        &mut substrate.call_follow_ups,
        resolved_terrain.as_ref(),
        shared_cell_dummy,
        overlays,
        id,
        super::foot_path::coord_cell(supplied),
        registry,
    );
    let survives = substrate
        .entities
        .get(id)
        .is_some_and(|entity| !entity.lifecycle.in_limbo());
    if !survives {
        if let Some(entity) = substrate.entities.get_mut(id)
            && entity.lifecycle.object_alive()
            && let Some(loco) = entity.locomotor.as_mut()
        {
            loco.store_track_head(family, None);
            loco.store_track_valid(family, false);
        }
        return false;
    }
    Simulation::track_apply_occupation_at(
        &mut *substrate,
        path_grid_slot,
        resolved_terrain,
        id,
        family,
        supplied,
        true,
        ares,
    );
    let Some(loco) = substrate
        .entities
        .get_mut(id)
        .and_then(|entity| entity.locomotor.as_mut())
        .filter(|loco| loco.has_track_state(family))
    else {
        return false;
    };
    loco.store_track_destination(family, Some(supplied));
    loco.store_track_target_fraction_native(family, crate::util::native_x87::NativeF64Bits::ONE);
    true
}

impl Simulation {
    pub(crate) fn run_track_process(
        &mut self,
        invocation: TrackInvocation,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<TrackPass, String> {
        let object = self
            .substrate
            .entities
            .get(invocation.entity_id)
            .and_then(|e| self.interner.object_type(e.type_ref(), rules));
        let Some(entity) = self.substrate.entities.get_mut(invocation.entity_id) else {
            return Ok(TrackPass::default());
        };
        if !super::track_turn::admit_track_entry(entity, object.is_some_and(|o| o.has_turret)) {
            return Ok(TrackPass::default());
        }

        let current_grid = self.path_grid.as_deref();
        let (fresh_budget, first_car) = super::track_speed::advance(
            entity,
            object,
            rules,
            &self.houses,
            self.resolved_terrain.as_ref(),
            current_grid,
        );
        if let Some(first) = first_car {
            let bits = entity.foot_speed.native_applied_fraction().bits();
            let mut cars = super::navcom::TrackFollowers::new(invocation.entity_id, first);
            while let Some(id) = cars.next(&self.substrate.entities) {
                if let Some(car) = self.substrate.entities.get_mut(id) {
                    car.foot_speed.set_speed_fraction_native_bits(bits);
                }
            }
        }

        if track_tube_head(
            self.playfield_bounds(),
            &mut self.substrate,
            &self.interner,
            &mut self.lifecycle_test_events,
            &mut self.zone_grid,
            &mut self.path_grid,
            &self.structure_navigation_cells,
            &mut self.resolved_terrain,
            &mut self.overlay_grid,
            invocation.entity_id,
            invocation.family,
            rules,
            registry,
        )? {
            return Ok(TrackPass::default());
        }
        self.try_run_track_points_observed(
            invocation,
            fresh_budget,
            rules,
            registry,
            &mut |_, _, _| {},
            effects,
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn run_track_points(
        &mut self,
        invocation: TrackInvocation,
        fresh_budget: i32,
        rules: Option<&RuleSet>,
        registry: Option<&OverlayTypeRegistry>,
    ) -> u32 {
        self.run_track_points_observed(invocation, fresh_budget, rules, registry, &mut |_, _, _| {})
    }
}

pub(super) fn track_survives(entities: &EntityStore, id: u64) -> bool {
    entities.get(id).is_some_and(|entity| {
        entity.lifecycle.object_alive() && !entity.lifecycle.in_limbo() && !entity.is_falling_down()
    })
}

impl Simulation {

    fn track_state(
        substrate: &ObjectSubstrate,
        id: u64,
        family: TrackFamily,
    ) -> Option<(TrackProgress, DriveCoord, DriveCoord)> {
        let entity = substrate.entities.get(id)?;
        Some((
            progress(entity, family)?,
            head(entity, family),
            position_world_coord(&entity.position),
        ))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn run_track_points_observed(
        &mut self,
        invocation: TrackInvocation,
        fresh_budget: i32,
        rules: Option<&RuleSet>,
        registry: Option<&OverlayTypeRegistry>,
        observe: &mut impl FnMut(&mut Simulation, u64, TrackWorldEvent),
    ) -> u32 {
        self.try_run_track_points_observed(
            invocation,
            fresh_budget,
            rules.unwrap_or(crate::rules::ruleset::RuleSet::empty_for_test()),
            registry,
            observe,
            &mut FrameEffects::default(),
        )
        .expect("track fixture must provide every coordinate receiver")
        .moved
    }

    fn try_run_track_points_observed(
        &mut self,
        invocation: TrackInvocation,
        fresh_budget: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        observe: &mut impl FnMut(&mut Simulation, u64, TrackWorldEvent),
        effects: &mut FrameEffects<'_>,
    ) -> Result<TrackPass, String> {
        let TrackInvocation {
            entity_id: id,
            family,
            retry,
            ..
        } = invocation;
        let Some((state, _, _)) = Self::track_state(&self.substrate, id, family) else {
            return Ok(TrackPass::default());
        };
        let mut call = TrackProcess::begin(family, &state, fresh_budget, retry);
        let mut pass = TrackPass::default();
        let candidate_direction = self.substrate.entities.get(id).and_then(|entity| {
            entity
                .navigation
                .path_replay()
                .remaining_directions()
                .first()
                .copied()
        });
        let mut chain_allowed = candidate_direction
            .zip(call.chain_target_facing())
            .is_some_and(|(direction, facing)| {
                direction < 8 && crate::util::direction::direction_from_facing(facing) != direction
            });
        loop {
            let Some((state, stored_head, current)) =
                Self::track_state(&self.substrate, id, family)
            else {
                return Ok(pass);
            };
            let Some(payment) = call.pay_current(&state) else {
                return Ok(pass);
            };
            let TrackPayment::Sample(sample) = payment else {
                break;
            };
            if sample.terminal {
                call.adjust_terminal_budget(current, stored_head);

                if let Some(entity) = self.substrate.entities.get_mut(id) {
                    entity.foot_occupation_enabled.resume();
                    entity.navigation.path_runtime_mut().clear_blockage();
                }
                self.track_place(
                    id,
                    stored_head,
                    cell(current),
                    true,
                    None,
                    rules,
                    registry,
                    observe,
                    effects,
                );
                pass.moved = pass.moved.saturating_add(1);
                if let Some(entity) = self.substrate.entities.get_mut(id) {
                    set_head(entity, family, None);

                    set_track_valid(entity, family, false);
                    if let Some(mut state) = progress(entity, family) {
                        state.clear_selector();
                        entity
                            .locomotor
                            .as_mut()
                            .unwrap()
                            .store_track_progress(family, state);
                    }
                }

                let reached = track_reached_destination(
                    &self.substrate.entities,
                    &self.substrate.voxel_anims,
                    &self.interner,
                    &self.terrain_objects,
                    self.resolved_terrain.as_ref(),
                    id,
                    family,
                    rules,
                )?;
                if let Some(entity) = self.substrate.entities.get_mut(id)
                    && reached
                    && let Some(loco) = entity.locomotor.as_mut()
                {
                    loco.store_track_destination(family, None);
                }
                pass.bridge_state_changed |= self
                    .per_cell_process(
                        id,
                        super::per_cell::PerCellReason::Arrival,
                        rules,
                        registry,
                        effects,
                    )
                    .map_err(|error| error.cause)?;
                observe(self, id, TrackWorldEvent::PerCell);
                if !track_survives(&self.substrate.entities, id) {
                    return Ok(pass.abort());
                }
                if reached {
                    let entity = self.substrate.entities.get_mut(id).unwrap();
                    entity.navigation.stop_moving();
                    entity.navigation.path_replay_mut().clear_live_head();
                    entity.navigation.settle_destination_setter();

                    if entity.mission.effective().known() == Some(MissionType::Move) {
                        let returns = crate::sim::world::enter_idle_mode(
                            self,
                            id,
                            rules,
                            Some(rules.overlay_registry()),
                            effects,
                        );
                        observe(self, id, TrackWorldEvent::Arrival);
                        if returns {
                            return Ok(pass.abort());
                        }
                    }
                }
                if self.track_navigation_gate(id, rules, effects) {
                    return Ok(pass.abort());
                }
                if !self
                    .substrate
                    .entities
                    .get(id)
                    .is_some_and(|e| e.lifecycle.object_alive())
                {
                    return Ok(pass);
                }

                break;
            }

            if track_occupation_enabled(&self.substrate.entities, id) {
                Self::track_raw_mark(
                    &mut self.substrate,
                    &self.path_grid,
                    &self.resolved_terrain,
                    id,
                    false,
                    rules.ares_form(),
                );

                if let Some(entity) = self.substrate.entities.get_mut(id) {
                    entity.foot_occupation_enabled.suspend();
                    entity.navigation.path_runtime_mut().clear_blockage();
                }
            }
            let Some((live, live_head, actual)) = Self::track_state(&self.substrate, id, family)
            else {
                return Ok(pass);
            };
            let previous = if live.cursor() == 0 {
                cell(actual)
            } else {
                call.previous_sample(live.cursor())
                    .and_then(|point| point.transform(family, &live, live_head))
                    .map(|(xy, _)| {
                        cell(DriveCoord {
                            x: xy[0],
                            y: xy[1],
                            z: actual.z,
                        })
                    })
                    .unwrap_or_else(|| cell(actual))
            };

            let Some((xy, _)) = sample.transform(family, &live, live_head) else {
                return Ok(pass);
            };
            let paid_facing = call
                .live_facing_sample(live.cursor())
                .and_then(|point| point.transform(family, &live, live_head))
                .map(|(_, facing)| facing);
            self.track_place(
                id,
                DriveCoord {
                    x: xy[0],
                    y: xy[1],
                    z: if family == TrackFamily::Ship {
                        0
                    } else {
                        actual.z
                    },
                },
                previous,
                false,
                Some(family),
                rules,
                registry,
                observe,
                effects,
            );
            pass.moved = pass.moved.saturating_add(1);
            if !self
                .substrate
                .entities
                .get(id)
                .is_some_and(|entity| entity.lifecycle.object_alive())
            {
                return Ok(pass);
            }

            let marked = self.substrate.replace_foot_marked_byte(id, false);
            if let Some(entity) = self.substrate.entities.get_mut(id) {
                let on_bridge = entity.on_bridge();
                entity.position.set_height(
                    on_bridge,
                    0,
                    self.resolved_terrain.as_ref(),
                    self.path_grid.as_deref(),
                );
            }
            self.substrate.replace_foot_marked_byte(id, marked);
            if let Some(facing) = paid_facing
                && let Some(entity) = self.substrate.entities.get_mut(id)
            {
                entity
                    .body_facing
                    .snap(u16::from(facing) << 8, self.session.binary_frame());
            }
            let Some((live, _, _)) = Self::track_state(&self.substrate, id, family) else {
                return Ok(pass);
            };
            if call.is_at_occupation_handoff(&live) {
                Self::track_raw_mark(
                    &mut self.substrate,
                    &self.path_grid,
                    &self.resolved_terrain,
                    id,
                    false,
                    rules.ares_form(),
                );
            }
            let Some((live, _, _)) = Self::track_state(&self.substrate, id, family) else {
                return Ok(pass);
            };
            if chain_allowed
                && call.is_at_chain_cursor(&live)
                && self.track_try_chain(
                    id,
                    family,
                    &mut call,
                    candidate_direction.unwrap(),
                    rules,
                    registry,
                    observe,
                    effects,
                    &mut pass.bridge_state_changed,
                )?
            {
                chain_allowed = false;
                if !track_survives(&self.substrate.entities, id) {
                    return Ok(pass);
                }
            }
            let Some(entity) = self.substrate.entities.get_mut(id) else {
                return Ok(pass);
            };
            let Some(mut state) = progress(entity, family) else {
                return Ok(pass);
            };
            call.finish_surviving_point(&mut state);
            entity
                .locomotor
                .as_mut()
                .unwrap()
                .store_track_progress(family, state);
        }
        let Some(entity) = self.substrate.entities.get_mut(id) else {
            return Ok(pass);
        };
        let Some(mut state) = progress(entity, family) else {
            return Ok(pass);
        };
        call.store_residual(&mut state);
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .store_track_progress(family, state);
        let Some((live, stored_head, current)) = Self::track_state(&self.substrate, id, family)
        else {
            return Ok(pass);
        };
        if let Some(step) = live.residual_step(family, current, stored_head) {
            let identity = |coord: DriveCoord| {
                self.resolved_terrain.as_ref().map(|terrain| {
                    terrain.native_cell_identity(((coord.x / 256) as i16, (coord.y / 256) as i16))
                })
            };
            let matches = |left, right| {
                if self.resolved_terrain.is_some() {
                    identity(left) == identity(right)
                } else {
                    cell(left) == cell(right)
                }
            };
            let chosen = step.choose(
                matches(step.interpolated, step.current),
                matches(step.interpolated, step.full),
                live.residual(),
            );
            self.track_place(
                id,
                chosen,
                cell(current),
                false,
                None,
                rules,
                registry,
                observe,
                effects,
            );
        }
        Ok(pass)
    }
}

fn track_occupation_enabled(entities: &EntityStore, id: u64) -> bool {
    entities
        .get(id)
        .is_some_and(|entity| entity.foot_occupation_enabled())
}

impl Simulation {

    pub(super) fn track_raw_mark(
        substrate: &mut ObjectSubstrate,
        path_grid: &Option<Arc<PathGrid>>,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        put: bool,
        ares: bool,
    ) {
        let Some(entity) = substrate.entities.get(id) else {
            return;
        };
        let coord = position_world_coord(&entity.position);
        Self::track_raw_mark_at(substrate, path_grid, resolved_terrain, id, coord, put, ares);
    }

    pub(super) fn track_raw_mark_at(
        substrate: &mut ObjectSubstrate,
        path_grid: &Option<Arc<PathGrid>>,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        coord: DriveCoord,
        put: bool,
        ares: bool,
    ) {
        use crate::sim::occupancy::VEHICLE_OCCUPATION_BIT;
        let (at, layer) = super::foot_mark::raw_occupation_plane(
            coord,
            put,
            resolved_terrain.as_ref(),
            path_grid.as_deref(),
        );
        let on_deck = layer == MovementLayer::Bridge;
        if put {
            if ares && let Some(entity) = substrate.entities.get_mut(id) {
                entity.mark_ares_alt_occupation(on_deck);
            }
            let raw = &mut substrate.raw_cell_occupation;
            if on_deck {
                raw.mark_deck(at.0, at.1, VEHICLE_OCCUPATION_BIT);
            } else {
                raw.mark_ground(at.0, at.1, VEHICLE_OCCUPATION_BIT);
            }
            return;
        }
        let (mut deck, mut ground) = (on_deck, !on_deck);
        if ares
            && let Some(last) = substrate
                .entities
                .get_mut(id)
                .and_then(|entity| entity.take_ares_alt_occupation())
        {
            deck |= last;
            ground |= !last;
        }
        let raw = &mut substrate.raw_cell_occupation;
        if deck {
            raw.clear_deck(at.0, at.1, VEHICLE_OCCUPATION_BIT);
        }
        if ground {
            raw.clear_ground(at.0, at.1, VEHICLE_OCCUPATION_BIT);
        }
    }

    fn track_train_smash(
        &mut self,
        id: u64,
        entered: (u16, u16),
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(train) = self.substrate.entities.get(id) else {
            return;
        };
        if train.is_unit_follower()
            || !self
                .interner
                .object_type(train.type_ref(), rules)
                .is_some_and(|object| object.is_train)
        {
            return;
        }
        let Some(warhead) = rules.warhead(&rules.bridge_warheads.c4_name) else {
            return;
        };
        let warhead_ref = self.interner.intern(&warhead.id);
        let terrain = self.resolved_terrain.as_ref();
        let location = super::ground_pose::object_location(train, terrain);
        let layer = if train.on_bridge()
            || location.z
                >= super::ground_pose::ground_surface_z_at(
                    [location.x, location.y],
                    true,
                    terrain,
                    self.path_grid.as_deref(),
                )
                .unwrap_or(crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS)
        {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        };
        use crate::sim::combat::combat_aoe::AreaDamageReceiver;
        use crate::sim::combat::{EntityDamageEvent, ReceiverCallFlags, TerrainDamageEvent};
        use crate::sim::occupancy::CellObjectMember;
        let hit = |target: u64, damage: i32, arg6: bool| {
            EntityDamageEvent::direct_receiver(
                target,
                damage,
                0,
                crate::sim::combat::RAD_NO_ATTACKER,
                None,
                warhead_ref,
                ReceiverCallFlags {
                    ignore_defenses: true,
                    arg6,
                },
            )
        };
        let mut cursor = cell_objects(
            &self.substrate.occupancy,
            &self.terrain_objects,
            entered,
            layer,
        )
        .next();
        while let Some(member) = cursor {
            cursor = next_cell_object(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.terrain_objects,
                self.resolved_terrain.as_ref(),
                member,
            );
            match member {
                CellObjectMember::Entity(victim) => {
                    if victim == id
                        || self.substrate.entities.get(victim).is_none()
                        || object_crushable_by_unit(
                            &self.substrate.entities,
                            &self.interner,
                            &self.house_alliances,
                            self.session.binary_frame(),
                            id,
                            victim,
                            rules,
                        )
                    {
                        continue;
                    }
                    self.commit_direct_damage_receiver(
                        rules,
                        registry,
                        hit(victim, 10000, true),
                        effects,
                    );
                }

                CellObjectMember::Terrain(tree) => {
                    let Some(tree) = self.terrain_objects.objects().get(&tree) else {
                        continue;
                    };
                    let tree = AreaDamageReceiver::Terrain(TerrainDamageEvent {
                        damage_writeback: None,
                        stable_id: tree.stable_id(),
                        rx: tree.cell().0,
                        ry: tree.cell().1,
                        damage: 10000,
                        distance_leptons: 0,
                        warhead_ref,
                        near_center_ic_isolation_eligible: false,
                    });
                    self.commit_noncombat_aoe_receivers(rules, registry, &[tree], effects);
                }
            }
            if self.substrate.entities.get(id).is_some() {
                self.commit_direct_damage_receiver(rules, registry, hit(id, 20, false), effects);
            }
        }
    }

    fn track_place(
        &mut self,
        id: u64,
        coord: DriveCoord,
        previous_track_cell: (u16, u16),
        terminal: bool,
        paid: Option<TrackFamily>,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        observe: &mut impl FnMut(&mut Simulation, u64, TrackWorldEvent),
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        let old = (entity.position.rx(), entity.position.ry());
        let selected_cell = cell(coord);
        let crossing = old != selected_cell;
        if crossing {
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
                id,
                rules,
                registry,
            );
            observe(self, id, TrackWorldEvent::MarkRemove);
        }

        let saved_marked = (!crossing).then(|| self.substrate.replace_foot_marked_byte(id, false));
        super::ground_pose::foot_set_location(
            &mut self.substrate.entities,
            id,
            coord,
            rules,
            &self.interner,
        );
        observe(self, id, TrackWorldEvent::SetCoords);

        let pre_entry_cell = if crossing && paid == Some(TrackFamily::Drive) {
            self.resolved_terrain.as_ref().map(|terrain| {
                crate::map::resolved_terrain::NativeCellQuery::canonical(terrain)
                    .lookup((selected_cell.0 as i16, selected_cell.1 as i16))
            })
        } else {
            None
        };
        let grid = self.path_grid.as_deref();
        if crossing && let Some(entity) = self.substrate.entities.get_mut(id) {
            if !terminal {

                let on_bridge = entity.on_bridge();
                let update = super::movement_bridge::resolve_cell_transition_bridge_state(
                    &mut entity.position,
                    grid,
                    self.resolved_terrain.as_ref(),
                    previous_track_cell,
                    selected_cell,
                    on_bridge,
                );
                super::movement_bridge::apply_bridge_layer_state(
                    &mut entity.locomotor,
                    &mut entity.on_bridge,
                    update,
                );
            } else if let Some(entered) =
                grid.and_then(|grid| grid.cell(selected_cell.0, selected_cell.1))
            {

                let deck = self
                    .resolved_terrain
                    .as_ref()
                    .and_then(|terrain| terrain.corrected_high_bridge_deck_level(selected_cell));
                entity.position.store_cell_level_on_deck(
                    entered.ground_level,
                    entity.on_bridge(),
                    deck,
                );
            }
        }
        if crossing && paid.is_some() {
            self.track_train_smash(id, selected_cell, rules, registry, effects);

            if !self
                .substrate
                .entities
                .get(id)
                .is_some_and(|entity| entity.lifecycle.object_alive())
            {
                return;
            }
        }
        if terminal && let Some(entity) = self.substrate.entities.get_mut(id) {
            let on_bridge = entity.on_bridge();
            entity.position.set_height(
                on_bridge,
                0,
                self.resolved_terrain.as_ref(),
                self.path_grid.as_deref(),
            );
        }
        if let Some(marked) = saved_marked {
            self.substrate.replace_foot_marked_byte(id, marked);
        }
        if crossing
            && foot_mark_put(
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
                id,
                rules,
                registry,
            )
        {
            observe(self, id, TrackWorldEvent::MarkPut);
        }
        if let Some(target) = pre_entry_cell {

            let wall = cell_overlay(
                self.resolved_terrain.as_ref(),
                self.overlay_grid.as_ref(),
                target,
            )
            .overlay_id
            .and_then(|overlay| registry?.flags(overlay))
            .is_some_and(|flags| flags.wall);
            let Some(entity) = self.substrate.entities.get(id) else {
                return;
            };
            if entity
                .locomotor
                .as_ref()
                .and_then(|loco| loco.drive_straight())
                != Some(true)
            {
                return;
            }
            let Some(object) = self.interner.object_type(entity.type_ref(), rules) else {
                return;
            };

            let slowdown = object.movement_zone
                == crate::rules::locomotor_type::MovementZone::CrusherAll
                && match target {
                    crate::map::cell_index::NativeCellIdentity::Real(index) => {
                        let cell = &self.resolved_terrain.as_ref().unwrap().cells()[index];
                        self.substrate
                            .occupancy
                            .first_category_on_layer(
                                cell.rx,
                                cell.ry,
                                MovementLayer::Ground,
                                EntityCategory::Unit,
                                &self.substrate.entities,
                            )
                            .is_some()
                    }
                    crate::map::cell_index::NativeCellIdentity::Dummy => false,
                };
            let tilt = object.tilts_when_crushes
                && (slowdown
                    || (wall
                        && crate::sim::combat::veterancy::is_crusher(
                            entity.veterancy.rank_kind(),
                            object,
                        )));
            if let Some(entity) = self.substrate.entities.get_mut(id) {

                if slowdown {
                    entity.foot_speed.arm_crush_slowdown();
                }
                if tilt {
                    entity.rocking_mut().set_vel_forwards_native(
                        crate::util::native_x87::NativeF32Bits::from_bits(0xbd4c_cccd),
                    );
                }
            }
        }
    }

    pub(super) fn track_apply_occupation(
        substrate: &mut ObjectSubstrate,
        path_grid: &Option<Arc<PathGrid>>,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        family: TrackFamily,
        put: bool,
        ares: bool,
    ) {
        let supplied = head_or_null(substrate.entities.get(id), family);
        Self::track_apply_occupation_at(
            substrate,
            path_grid,
            resolved_terrain,
            id,
            family,
            supplied,
            put,
            ares,
        );
    }

    fn track_apply_occupation_at(
        substrate: &mut ObjectSubstrate,
        path_grid: &Option<Arc<PathGrid>>,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        family: TrackFamily,
        supplied: DriveCoord,
        put: bool,
        ares: bool,
    ) {
        for coord in Self::track_occupation_coords(substrate, id, family, supplied)
            .into_iter()
            .flatten()
        {
            Self::track_raw_mark_at(substrate, path_grid, resolved_terrain, id, coord, put, ares);
        }
    }
}

pub(super) fn track_occupation_cleared(
    substrate: &ObjectSubstrate,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    family: TrackFamily,
) -> Vec<((u16, u16), MovementLayer)> {
    let supplied = head_or_null(substrate.entities.get(id), family);
    Simulation::track_occupation_coords(substrate, id, family, supplied)
        .into_iter()
        .flatten()
        .map(|coord| super::foot_mark::raw_occupation_plane(coord, false, terrain, path_grid))
        .collect()
}

impl Simulation {

    fn track_occupation_coords(
        substrate: &ObjectSubstrate,
        id: u64,
        family: TrackFamily,
        supplied: DriveCoord,
    ) -> [Option<DriveCoord>; 2] {
        let Some((state, retained_head, current)) = Self::track_state(substrate, id, family) else {
            return [None, None];
        };
        if supplied == (DriveCoord { x: 0, y: 0, z: 0 }) {
            return [None, None];
        }
        let handoff = (!state.reversed() && state.turn_index() != -1)
            .then(|| {
                let index = usize::try_from(state.turn_index()).ok()?;
                if family == TrackFamily::Ship && index >= 64 {
                    return None;
                }
                let turn = super::drive_track::turn_track_at(index)?;
                if turn.normal_track == 0 {
                    return None;
                }
                let raw = super::drive_track::raw_track_meta(turn.normal_track)?;
                if raw.occupation_handoff_point_index < 0
                    || state.cursor() >= i32::from(raw.occupation_handoff_point_index)
                {
                    return None;
                }
                let point = super::drive_track::raw_track_points(turn.normal_track)
                    .get(raw.occupation_handoff_point_index as usize)?;
                let (x, y, _) = super::drive_track::transform_track_point(
                    point.x,
                    point.y,
                    point.facing,
                    turn.flags,
                );
                Some(DriveCoord {

                    x: retained_head.x.wrapping_add(i32::from(x)),
                    y: retained_head.y.wrapping_add(i32::from(y)),
                    z: current.z,
                })
            })
            .flatten();
        [handoff, Some(supplied)]
    }

    fn track_try_chain(
        &mut self,
        id: u64,
        family: TrackFamily,
        call: &mut TrackProcess,
        direction: u8,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        observe: &mut impl FnMut(&mut Simulation, u64, TrackWorldEvent),
        effects: &mut FrameEffects<'_>,
        bridge_state_changed: &mut bool,
    ) -> Result<bool, String> {
        let Some(entity) = self.substrate.entities.get(id) else {
            return Ok(false);
        };
        let Some(from) = call.chain_target_facing() else {
            return Ok(false);
        };
        if direction >= 8 || crate::util::direction::direction_from_facing(from) == direction {
            return Ok(false);
        }
        let Some(selection) = super::drive_track::select_drive_track(from, direction * 32, false)
        else {
            return Ok(false);
        };
        if selection.entry_index == 0 {
            return Ok(false);
        }

        let Some(terrain) = self.resolved_terrain.as_ref() else {
            return Ok(false);
        };
        let head_cell = super::foot_path::coord_cell(head(entity, family));
        let candidate = super::track_head::offset_head(head(entity, family), direction);
        let saved_speed = entity.foot_speed.native_applied_fraction();

        let target = super::foot_path::coord_cell(candidate);
        let (height, native) = {
            let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
            let height = super::ground_pose::query_object_cell_height(
                &cells,
                position_world_coord(&entity.position),
                entity.on_bridge(),
            );
            (height, cells.lookup(target))
        };
        let code = foot_can_enter(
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
            id,
            native,
            super::infantry_entry::InfantryEntryArgs {
                direction: i32::from(direction),
                height,
                previous_cell: None,
            },
            rules,
        )?;

        match code {
            0 | 2 => {}

            1 => {
                uncloak_contacts_at_cell(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &mut self.substrate,
                    &self.interner,
                    &self.terrain_objects,
                    &mut self.sound_events,
                    self.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    target,
                    rules,
                )?;
                return Ok(false);
            }

            3 => {
                let _ = crate::sim::gate_runtime::request_gate_open_for_cell(
                    &mut self.substrate,
                    &self.interner,
                    &self.house_alliances,
                    &self.houses,
                    self.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    (target.0 as u16, target.1 as u16),
                    id,
                    rules,
                );
                return Ok(false);
            }

            6 => {
                scatter_blocked_track_list(
                    &self.substrate.occupancy,
                    &self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.interner,
                    &self.houses,
                    self.resolved_terrain.as_ref(),
                    id,
                    target,
                    head_cell,
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);
                return Ok(false);
            }
            _ => return Ok(false),
        }

        if !self
            .substrate
            .entities
            .get(id)
            .and_then(|entity| self.interner.object_type(entity.type_ref(), rules))
            .is_some_and(|object| object.passive)
        {
            return Ok(false);
        }
        let entity = self.substrate.entities.get_mut(id).unwrap();
        let Some(mut state) = progress(entity, family) else {
            return Ok(false);
        };
        let accepted = call.accept_chain(&mut state, selection.turn_track_index as i32);
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .store_track_progress(family, state);
        if !accepted {
            return Ok(false);
        }
        set_head(entity, family, None);

        set_track_valid(entity, family, true);
        *bridge_state_changed |= self
            .per_cell_process(
                id,
                super::per_cell::PerCellReason::Arrival,
                rules,
                registry,
                effects,
            )
            .map_err(|error| error.cause)?;
        observe(self, id, TrackWorldEvent::PerCell);
        if let Some(entity) = self.substrate.entities.get_mut(id) {

            set_track_valid(entity, family, false);
        }
        if !track_survives(&self.substrate.entities, id) {
            return Ok(true);
        }
        let entity = self.substrate.entities.get_mut(id).unwrap();

        set_head(entity, family, None);

        set_track_valid(entity, family, true);
        set_head(entity, family, Some(candidate));

        let picked = self.pickup_crate_at(
            id,
            super::foot_path::coord_cell(candidate),
            rules,
            registry,
            effects,
        );
        let Some(entity) = self.substrate.entities.get_mut(id) else {
            return Ok(true);
        };
        if !(picked && !entity.lifecycle.in_limbo()) {
            if entity.lifecycle.object_alive() {
                set_head(entity, family, None);
                set_track_valid(entity, family, false);
            }
            return Ok(true);
        }
        Self::track_apply_occupation(
            &mut self.substrate,
            &self.path_grid,
            &self.resolved_terrain,
            id,
            family,
            true,
            rules.ares_form(),
        );
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            entity
                .foot_speed
                .set_speed_fraction_native_bits(saved_speed.bits());
            entity.navigation.path_replay_mut().consume(1);
        }
        Ok(true)
    }
}

fn track_reached_destination(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    family: TrackFamily,
    rules: &RuleSet,
) -> Result<bool, String> {
    let Some(entity) = entities.get(id) else {
        return Ok(false);
    };
    let Some(target) = entity.navigation.nav_com() else {
        return Ok(false);
    };
    let coord = super::navcom::nav_target_coordinate(
        target,
        Some(id),
        entities,
        voxel_anims,
        terrain_objects,
        terrain,
        Some((rules, interner)),
    )?;
    let destination = entity
        .locomotor
        .as_ref()
        .and_then(|loco| loco.track_destination(family));
    let Some(destination) = destination else {
        return Ok(false);
    };

    if cell(coord) != cell(position_world_coord(&entity.position)) {
        return Ok(false);
    }
    let owner = foot_navigation_coordinate(entities, terrain, id)?;
    Ok(owner.z.wrapping_sub(destination.z).wrapping_abs()
        < 2 * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS)
}

impl Simulation {

    pub(crate) fn foot_enter_idle_base(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        self.foot_enter_idle_base_with(id, rules, registry, effects, true)
    }

    pub(crate) fn foot_enter_idle_base_with(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
        planning_arrival: bool,
    ) -> bool {
        let Some(entity) = self.substrate.entities.get_mut(id) else {
            return false;
        };
        if entity.mission_leaf.foot_idle_entry_latch() != 0 {
            return false;
        }
        entity.mission_leaf.set_foot_idle_entry_latch(1);

        Self::temporal_release_if_warping(
            &mut self.substrate,
            &mut self.houses,
            &mut self.power_states,
            id,
            rules.ares_form(),
        );
        if !self.foot_refresh_mega_mission(id, rules, effects) {
            self.planning_enter_idle(id, rules, planning_arrival);
        }

        let ended = try_end_piggyback(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.interner,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            id,
            rules,
        );
        let Some(entity) = self.substrate.entities.get_mut(id) else {
            return false;
        };

        let queued_target = entity.navigation.nav_queue().first().copied();

        if let Some(target) = queued_target {
            if let Err(cause) =
                self.assign_destination_keeping_queue(id, Some(target), rules, effects)
            {
                log::debug!("Foot {id} NavQueue destination: {cause:?}");
            }
            if let Some(entity) = self.substrate.entities.get_mut(id)
                && !entity.navigation.nav_queue().is_empty()
            {
                entity.navigation.pop_nav_queue_front();
            }
        }

        if ended || queued_target.is_some() {
            return true;
        }

        let archived = self.substrate.entities.get(id).and_then(|entity| {
            if entity.category() != EntityCategory::Infantry
                || entity.seldom.slave.owner().is_some()
            {
                return None;
            }
            let target = entity.archive_target()?;
            let here =
                super::ground_pose::object_get_coords(entity, self.resolved_terrain.as_ref());
            let there = super::ground_pose::target_get_coords(
                target,
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.terrain_objects,
                self.resolved_terrain
                    .as_ref()
                    .map(crate::map::resolved_terrain::NativeCellQuery::canonical)
                    .as_ref(),
            )?;
            let cell = |coord: DriveCoord| ((coord.x / 256) as i16, (coord.y / 256) as i16);
            (cell(here) != cell(there)).then_some((
                target,
                entity.mission.current().known() == Some(MissionType::AreaGuard),
            ))
        });
        if let Some((target, area_guard)) = archived {
            if !area_guard {
                let _ = self.mission_queue_exact(
                    id,
                    MissionId::from_known(MissionType::Move),
                    0,
                    self.session.binary_frame(),
                    &crate::sim::mission::authority::LiveReadyInputProvider { rules },
                );
                if let Some(entity) = self.substrate.entities.get_mut(id) {
                    entity.set_archive_target(None);
                }
            }
            let destination = crate::sim::components::NavTargetRef::from(target);
            if let Err(cause) =
                self.assign_infantry_destination(id, destination, rules, registry, effects)
            {
                log::debug!("Infantry {id} idle Archive destination: {cause}");
            }
        }
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            entity
                .foot_speed
                .set_speed_fraction(crate::util::fixed_math::SIM_ZERO);
        }
        false
    }

    pub(crate) fn unit_enter_idle_mode(
        &mut self,
        id: u64,
        rules: &RuleSet,
        skip_human_land_check: bool,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let saved_base_return =
            self.foot_enter_idle_base(id, rules, Some(rules.overlay_registry()), effects);
        let Some(entity) = self.substrate.entities.get(id) else {
            return saved_base_return;
        };

        if entity.seldom.mega_mission.is_attack_move()
            || entity.mission.effective().known() == Some(MissionType::Deliberate)
        {
            return saved_base_return;
        }

        if entity.lift.target().is_some() {
            self.release_locomotor(id, true, rules, Some(rules.overlay_registry()), effects);
        }

        if let Some(entity) = self.substrate.entities.get(id)
            && entity.mission.effective().known() == Some(MissionType::Move)
            && entity.navigation.nav_com().is_none()
        {
            let location = position_world_coord(&entity.position);
            let centre = |lepton: i32| i32::from((lepton / 256) as i16) * 256 + 128;
            if location.x == centre(location.x)
                && location.y == centre(location.y)
                && location.z == 0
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
                    id,
                    crate::sim::radio::RadioMessage::Break,
                    rules,
                );
            }
        }

        self.handle_navigation_list(id, rules, effects);
        let Some(entity) = self.substrate.entities.get(id) else {
            return saved_base_return;
        };
        let has_destination = entity.navigation.nav_com().is_some();
        let current = entity.mission.current().known();
        let effective = entity.mission.effective().known();
        let category = entity.category();
        let unit_type = self.interner.object_type_in_category(
            entity.type_ref(),
            entity.category().into(),
            rules,
        );
        let miner = unit_type.is_some_and(|object| object.harvester || object.weeder);

        let armed = !miner
            && unit_type.is_some_and(|object| {
                crate::sim::combat::combat_weapon::is_armed(
                    entity,
                    object,
                    &self.substrate.entities,
                    rules,
                    &self.interner,
                )
            });
        let deploys_into = unit_type
            .and_then(|object| object.deploys_into.as_deref())
            .and_then(|name| {
                rules.object_in_category(crate::rules::object_type::ObjectCategory::Building, name)
            })
            .is_some();

        let unloads = !has_destination
            && !miner
            && !armed
            && entity.is_mission_only()
            && unit_type.is_some_and(|object| object.passengers > 0)
            && entity
                .passenger_role()
                .cargo()
                .is_some_and(|cargo| !cargo.is_empty())
            && self.team_script_vm.team_for_member(id).is_none();
        if !has_destination
            && !miner
            && !armed
            && !unloads
            && (entity.seldom.mcv_deploy_pending.is_pending()
                || current == Some(MissionType::AreaGuard)
                || (current == Some(MissionType::Unload) && deploys_into))
        {

            return saved_base_return;
        }
        let selection = if has_destination {
            Some(MissionType::Move)
        } else if unloads {
            Some(MissionType::Unload)
        } else if miner {
            harvester_idle_selection(
                &self.substrate.entities,
                &self.interner,
                &self.session,
                &self.houses,
                self.resolved_terrain.as_ref(),
                id,
                rules,
                skip_human_land_check,
            )
        } else if armed {
            crate::sim::world::foot_enter_idle_mode_selection(
                rules,
                category,
                current,
                false,
                false,
                effective,
                unit_idle_guard_pick(
                    &self.substrate.entities,
                    &self.interner,
                    &self.team_script_vm,
                    &self.houses,
                    id,
                    rules,
                ),
            )
            .queued_mission()
        } else {

            Some(MissionType::Guard)
        };
        if selection.is_some() && !has_destination && !unloads && (miner || !armed) {

            let _ = self.assign_target_represented(id, None, rules, effects);
            assign_null_destination(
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
        }

        let approaching_bunker = self.substrate.entities.get(id).is_some_and(|actor| {
            let position = position_world_coord(&actor.position);
            let cell = (
                (position.x / 256) as i16 as u16,
                (position.y / 256) as i16 as u16,
            );
            actor.mission.current().raw() == 7
                && actor.seldom.radio_contacts.slot(0).is_some_and(|contact| {
                    self.substrate
                        .entities
                        .get(contact)
                        .is_some_and(|building| {
                            building.category() == EntityCategory::Structure
                                && entity_object_type(&self.interner, building, rules)
                                    .is_some_and(|object| object.bunker)
                        })
                        && self.substrate.occupancy.first_building_on_layer(
                            cell.0,
                            cell.1,
                            MovementLayer::Ground,
                        ) != Some(contact)
                })
        });

        let selection = selection.filter(|_| {
            !approaching_bunker
                && !matches!(
                    self.substrate
                        .entities
                        .get(id)
                        .and_then(|actor| actor.mission.current().known()),
                    Some(
                        MissionType::Patrol
                            | MissionType::AreaGuard
                            | MissionType::Unload
                            | MissionType::Eaten
                    )
                )
        });

        if let Some(selection) = selection {
            let _ = self.mission_queue_exact(
                id,
                MissionId::from_known(selection),
                0,
                self.session.binary_frame(),
                &crate::sim::mission::authority::LiveReadyInputProvider { rules },
            );
        }
        saved_base_return
    }

    fn track_navigation_gate(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {

        let Some(entity) = self.substrate.entities.get(id) else {
            return false;
        };
        if entity.navigation.nav_com().is_some() || entity.attack_target.target().is_some() {
            return false;
        }
        crate::sim::world::enter_idle_mode(self, id, rules, Some(rules.overlay_registry()), effects)
    }
}

#[cfg(all(test, tests_sim_movement))]
#[path = "track_host_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_movement))]
#[path = "track_force_tests.rs"]
mod force_tests;

fn unit_idle_guard_pick(
    entities: &EntityStore,
    interner: &StringInterner,
    teams: &TeamScriptVm,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
) -> MissionType {
    let Some(entity) = entities.get(id) else {
        return MissionType::Guard;
    };
    let wide = houses
        .get(&entity.owner())
        .is_some_and(|house| house.current_iq() >= rules.general.iq_guard_area)
        || entity_object_type(interner, entity, rules).is_some_and(|object| {
            crate::sim::combat::veterancy::has_weapon_ability(
                entity.veterancy.rank_kind(),
                object,
                crate::rules::object_type::Ability::GuardArea,
            ) || object.default_to_guard_area
        });
    if wide
        && teams.team_for_member(id).is_none()
        && entity.seldom.slave.owner().is_none()
        && entity.slave_manager().is_none()
        && entity.bunker.link().installed_in().is_none()
    {
        MissionType::AreaGuard
    } else {
        MissionType::Guard
    }
}

fn harvester_idle_selection(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
    skip_human_land_check: bool,
) -> Option<MissionType> {
    let entity = entities.get(id)?;
    if !entity.seldom.radio_contacts.is_empty() {
        return None;
    }
    let current = entity.mission.current().known();
    if current == Some(MissionType::Harvest)
        || entity.mission.queued() == MissionId::from_known(MissionType::Harvest)
    {
        return None;
    }
    let human = !skip_human_land_check
        && houses
            .get(&entity.owner())
            .is_none_or(|house| house.is_controlled_by_human(session.rule_policy()));
    let weeder =
        entity_object_type(interner, entity, rules).is_some_and(|obj| !obj.harvester && obj.weeder);
    let wanted_land = if weeder {
        crate::rules::terrain_rules::LandType::Weeds
    } else {
        crate::rules::terrain_rules::LandType::Tiberium
    };
    let land_matches = cell_land_type_is(
        terrain,
        entity.position.rx(),
        entity.position.ry(),
        wanted_land,
    );
    Some(if human && !land_matches {
        MissionType::Guard
    } else {
        MissionType::Harvest
    })
}

fn cell_land_type_is(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    rx: u16,
    ry: u16,
    wanted: crate::rules::terrain_rules::LandType,
) -> bool {
    resolved_terrain.is_some_and(|terrain| {
        terrain
            .cell(rx, ry)
            .is_some_and(|cell| cell.land_type == wanted.as_index())
    })
}

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::{MovementZone, SpeedType};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::LandType;
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::DriveCoord;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::movement::ground_pose::foot_set_location_marked;
use crate::sim::movement::ground_pose::set_object_height;
use crate::sim::movement::infantry_entry::{EntryQueryMode, InfantryEntryArgs};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::movement::locomotor_owner::locomotor_mark_all_occupation_bits;
use crate::sim::movement::teleport_movement::teleport_warp_out;
use crate::sim::movement::teleport_movement::{ChronoWarp, WarpSound};
use crate::sim::movement::track_host::force_track;
use crate::sim::movement::track_path::assign_null_destination;
use crate::sim::movement::walk_head::foot_force_immediate_destination;
use crate::sim::occupancy::CellObjectMember;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::powered_unit::has_powered_center;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::world::CallFollowUps;
use crate::sim::world::DamageNote;
use crate::sim::world::StructureNavigationCells;
use crate::sim::world::begin_living_ship_sinking;
use crate::sim::world::cell_objects;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::mover_can_enter;
use crate::sim::world::next_cell_object;
use crate::sim::world::{FrameAdvanceError, FrameEffects, ObjectAiCtx, Simulation};

const CHRONO_WARP_OUT_FRAMES: i32 = 0x3C;

const CELL_FLAG_BRIDGE: u32 = 0x100;
const CELL_FLAG_BRIDGE_DECK: u32 = 0x200;

impl Simulation {

    pub(crate) fn foot_chrono_warp_to(
        &mut self,
        id: u64,
        mut coord: DriveCoord,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<bool, String> {
        let actor = self
            .substrate
            .entities
            .get(id)
            .ok_or("ChronoWarpTo missing actor")?;
        if super::air_movement::is_high_flying(
            actor,
            self.resolved_terrain.as_ref(),
            Some((rules, &self.interner)),
        ) || crate::sim::superweapon::invulnerability::is_invulnerable(
            actor.invulnerability.as_ref(),
            self.session.binary_frame(),
        ) || actor.chrono_warp_latch()
            || actor.is_warped_out()
            || actor.is_warping_in()
        {
            return Ok(false);
        }
        let category = actor.category();
        let infantry = category == EntityCategory::Infantry;
        if actor.locomotor.is_none() {
            return Err("ChronoWarpTo actor has no locomotor".into());
        }
        let mut cell = super::coord_cell(coord);

        if infantry {
            locomotor_mark_all_occupation_bits(
                &mut self.substrate,
                &mut self.lifecycle_test_events,
                &self.path_grid,
                &self.resolved_terrain,
                id,
                false,
                rules.ares_form(),
            );
            Self::object_raw_receiver_at(
                &mut self.substrate,
                &self.path_grid,
                &self.resolved_terrain,
                id,
                coord,
                false,
                rules.ares_form(),
            );
            let Some(actor) = self.substrate.entities.get_mut(id) else {
                return Ok(false);
            };
            actor.foot_occupation_enabled.resume();
            self.assign_destination_represented(
                id,
                Some(crate::sim::components::NavTargetRef::cell(
                    cell.0 as u16,
                    cell.1 as u16,
                )),
                rules,
                effects,
            )
            .map_err(|error| error.to_string())?;
            let forced = foot_force_immediate_destination(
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
                &self.trigger_runtime,
                id,
                Some(coord),
                rules,
                registry,
            );

            forced?;
        }
        let terrain = self
            .resolved_terrain
            .as_ref()
            .ok_or("ChronoWarpTo needs map cells")?;
        let cells = NativeCellQuery::canonical(terrain);
        let cell_at_coord = cells.lookup_world(coord.x, coord.y);
        if cells.flags(cell_at_coord) & CELL_FLAG_BRIDGE != 0 {
            coord.z = super::ground_pose::deck_surface_z(&cells, cell_at_coord, coord.z);
        }
        if category == EntityCategory::Unit {
            locomotor_mark_all_occupation_bits(
                &mut self.substrate,
                &mut self.lifecycle_test_events,
                &self.path_grid,
                &self.resolved_terrain,
                id,
                false,
                rules.ares_form(),
            );
            force_track(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &mut self.substrate,
                &self.path_grid,
                &self.resolved_terrain,
                &self.shared_cell_dummy,
                self.overlay_grid.as_ref(),
                id,
                -1,
                coord,
                rules,
                registry,
            );

            Self::object_raw_receiver_at(
                &mut self.substrate,
                &self.path_grid,
                &self.resolved_terrain,
                id,
                coord,
                false,
                rules.ares_form(),
            );
            let Some(actor) = self.substrate.entities.get_mut(id) else {
                return Ok(false);
            };
            actor.foot_occupation_enabled.resume();
            self.assign_destination_represented(
                id,
                Some(crate::sim::components::NavTargetRef::cell(
                    cell.0 as u16,
                    cell.1 as u16,
                )),
                rules,
                effects,
            )
            .map_err(|error| error.to_string())?;
            self.assign_destination_represented(id, None, rules, effects)
                .map_err(|error| error.to_string())?;
        }
        let frame = self.session.binary_frame();
        let Some(loco) = self
            .substrate
            .entities
            .get_mut(id)
            .and_then(|actor| actor.locomotor.as_mut())
        else {
            return Ok(false);
        };
        loco.begin_piggyback(crate::rules::locomotor_type::LocomotorKind::Teleport, frame);
        loco.teleport_runtime_mut()
            .ok_or("ChronoWarpTo Teleport construction failed")?
            .arm_chrono(ChronoWarp::new(coord, frame));
        cell = super::coord_cell(coord);
        self.assign_destination_represented(
            id,
            Some(crate::sim::components::NavTargetRef::cell(
                cell.0 as u16,
                cell.1 as u16,
            )),
            rules,
            effects,
        )
        .map_err(|error| error.to_string())?;
        if infantry {
            locomotor_mark_all_occupation_bits(
                &mut self.substrate,
                &mut self.lifecycle_test_events,
                &self.path_grid,
                &self.resolved_terrain,
                id,
                false,
                rules.ares_form(),
            );
        }
        Ok(true)
    }
}

fn foot(category: EntityCategory) -> bool {
    matches!(
        category,
        EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
    )
}

fn chrono_owner_alive(entities: &EntityStore, id: u64) -> bool {
    entities
        .get(id)
        .is_some_and(|entity| !entity.death.is_dying() && entity.lifecycle.object_alive())
}

impl Simulation {

    pub(crate) fn process_chrono_warp(
        &mut self,
        id: u64,
        rules: &RuleSet,
        ctx: &mut ObjectAiCtx<'_>,
    ) -> Result<bool, FrameAdvanceError> {
        let registry = ctx.overlay_registry;
        let mut bridge_state_changed = false;

        let Some(warp) = self
            .substrate
            .entities
            .get(id)
            .and_then(|entity| entity.chrono_warp())
            .copied()
        else {
            return Ok(bridge_state_changed);
        };
        let frame = self.session.binary_frame();

        if warp.state() == 0 && warp.warping_in() && warp.pending_state() == 0 {
            self.teleport_timer_check(id, rules, ctx);
            return Ok(false);
        }
        if warp.state() == 0 && warp.pending_state() != 0 {
            if let Some(active) = self.substrate.chrono_warp_mut(id) {
                active.set_state(warp.pending_state());
            }
            return Ok(false);
        }
        match warp.state() {
            0 => {
                if let Some(entity) = self.substrate.entities.get_mut(id) {
                    entity.set_warped_out(true);
                    if let Some(warp) = entity.chrono_warp_mut() {
                        warp.set_bytes(true, false);
                        warp.start_timer(frame, CHRONO_WARP_OUT_FRAMES);
                        warp.set_state(1);
                    }
                }
            }
            1 | 6 => {
                self.teleport_timer_check(id, rules, ctx);
            }
            2 => {
                teleport_warp_out(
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
                    &mut self.resolved_terrain,
                    &self.shared_cell_dummy,
                    &mut self.overlay_grid,
                    &mut self.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    id,
                    rules,
                );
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
                Self::teleport_warp_sound(
                    &mut self.interner,
                    &self.substrate,
                    self.resolved_terrain.as_ref(),
                    &mut self.sound_events,
                    id,
                    WarpSound::Out,
                    rules,
                );
                if let Some(entity) = self.substrate.entities.get_mut(id) {
                    entity.set_warped_out(false);
                    if let Some(warp) = entity.chrono_warp_mut() {
                        warp.set_bytes(false, true);
                    }

                    entity.on_bridge.store(false);
                    if let Some(locomotor) = entity.locomotor.as_mut() {
                        locomotor.store_ground_layer(false);
                    }
                }
                let landed = self.chrono_update_position(
                    id,
                    warp.destination(),
                    false,
                    rules,
                    &mut ctx.effects,
                );
                if let Some(warp) = self.substrate.chrono_warp_mut(id) {
                    warp.set_state(if landed { 4 } else { 3 });
                }
            }
            3 => {
                let landed = self.chrono_update_position(
                    id,
                    warp.destination(),
                    false,
                    rules,
                    &mut ctx.effects,
                );
                if landed && let Some(warp) = self.substrate.chrono_warp_mut(id) {
                    warp.set_state(4);
                }
                if let Some(entity) = self.substrate.entities.get_mut(id) {
                    entity
                        .seldom
                        .chrono_warp_delay
                        .store(rules.general.chrono_delay);
                }
            }
            4 => {
                self.chrono_update_position(id, warp.destination(), true, rules, &mut ctx.effects);
                chrono_settle(
                    self.playfield_bounds(),
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &self.interner,
                    &self.building_upgrade_art_names,
                    &self.session,
                    &self.fog,
                    &mut self.lifecycle_test_events,
                    &mut self.houses,
                    &mut self.zone_grid,
                    &mut self.path_grid,
                    &mut self.structure_navigation_cells,
                    &mut self.resolved_terrain,
                    self.bridge_state.as_ref(),
                    &mut self.overlay_grid,
                    &mut self.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.power_states,
                    &self.trigger_runtime,
                    id,
                    rules,
                    registry,
                    &mut ctx.effects,
                );
                if let Some(warp) = self.substrate.chrono_warp_mut(id) {
                    warp.set_state(5);
                }
            }
            5 => {
                let marked = chrono_settle(
                    self.playfield_bounds(),
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &self.interner,
                    &self.building_upgrade_art_names,
                    &self.session,
                    &self.fog,
                    &mut self.lifecycle_test_events,
                    &mut self.houses,
                    &mut self.zone_grid,
                    &mut self.path_grid,
                    &mut self.structure_navigation_cells,
                    &mut self.resolved_terrain,
                    self.bridge_state.as_ref(),
                    &mut self.overlay_grid,
                    &mut self.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.power_states,
                    &self.trigger_runtime,
                    id,
                    rules,
                    registry,
                    &mut ctx.effects,
                );
                Self::teleport_warp_sound(
                    &mut self.interner,
                    &self.substrate,
                    self.resolved_terrain.as_ref(),
                    &mut self.sound_events,
                    id,
                    WarpSound::In,
                    rules,
                );
                chrono_playfield_check(
                    self.playfield_bounds(),
                    &mut self.substrate.entities,
                    self.resolved_terrain.as_ref(),
                    id,
                );

                if warp.pending_state() == 0 {
                    self.chrono_post_warp_validation(id, marked, rules, registry, &mut ctx.effects);
                }
                if !chrono_owner_alive(&self.substrate.entities, id) {
                    return Ok(bridge_state_changed);
                }
                bridge_state_changed |= self.per_cell_process(
                    id,
                    super::PerCellReason::Arrival,
                    rules,
                    registry,
                    &mut ctx.effects,
                )?;
                if let Some(entity) = self.substrate.entities.get_mut(id) {
                    super::teleport_movement::teleport_stop_moving(entity);

                    entity.seldom.drop_credit.forget();
                    entity.set_archive_target(None);
                }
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
                self.apply_call_follow_ups(rules, &mut ctx.effects);
                let delay = self
                    .substrate
                    .entities
                    .get(id)
                    .map_or(0, |entity| entity.chrono_warp_delay());
                if let Some(warp) = self.substrate.chrono_warp_mut(id) {
                    warp.start_timer(frame, delay);
                }
                teleport_warp_out(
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
                    &mut self.resolved_terrain,
                    &self.shared_cell_dummy,
                    &mut self.overlay_grid,
                    &mut self.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    id,
                    rules,
                );
                if let Some(warp) = self.substrate.chrono_warp_mut(id) {
                    warp.set_state(6);
                }
            }
            7 => {
                if let Some(warp) = self.substrate.chrono_warp_mut(id) {
                    warp.set_warping_in(false);
                }
                if let Some(entity) = self.substrate.entities.get_mut(id) {
                    entity.set_archive_target(None);
                }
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
                self.apply_call_follow_ups(rules, &mut ctx.effects);
                if let Some(runtime) = self
                    .substrate
                    .entities
                    .get_mut(id)
                    .and_then(|entity| entity.locomotor.as_mut())
                    .and_then(|locomotor| locomotor.warp_teleport_mut())
                {
                    runtime.end_chrono();
                }
            }
            _ => {}
        }
        Ok(bridge_state_changed)
    }
}

fn chrono_settle(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> DriveCoord {
    let marked = substrate
        .entities
        .get(id)
        .and_then(|entity| entity.locomotor.as_ref())
        .and_then(|locomotor| locomotor.teleport_runtime())
        .and_then(|runtime| runtime.resolved_destination())
        .unwrap_or(DriveCoord { x: 0, y: 0, z: 0 });
    foot_set_location_marked(
        playfield_bounds,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        lifecycle_test_events,
        houses,
        zone_grid_slot,
        path_grid_slot,
        &*structure_navigation_cells,
        resolved_terrain,
        overlay_grid,
        power_states,
        triggers,
        id,
        marked,
        rules,
        registry,
    );
    set_object_height(
        playfield_bounds,
        object_placement_scope_depth,
        substrate,
        interner,
        building_upgrade_art_names,
        session,
        fog,
        lifecycle_test_events,
        houses,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        bridge_state,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        power_states,
        triggers,
        id,
        0,
        rules,
        effects,
    );
    foot_mark_put(
        playfield_bounds,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        lifecycle_test_events,
        houses,
        zone_grid_slot,
        path_grid_slot,
        &*structure_navigation_cells,
        resolved_terrain,
        overlay_grid,
        power_states,
        triggers,
        id,
        rules,
        registry,
    );
    marked
}

fn chrono_playfield_check(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &mut EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) {
    let Some(cell) = entities.get(id).map(|entity| {
        (
            i32::from(entity.position.rx()),
            i32::from(entity.position.ry()),
        )
    }) else {
        return;
    };
    if !crate::sim::cell_rect::cell_is_in_playfield_height_aware(cell, playfield_bounds, terrain)
        && let Some(entity) = entities.get_mut(id)
    {
        entity.in_playfield.leave();
    }
}

impl Simulation {

    pub(crate) fn chrono_update_position(
        &mut self,
        id: u64,
        coord: DriveCoord,
        place: bool,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(entity) = self.substrate.entities.get(id) else {
            return false;
        };
        let location = super::ground_pose::object_location(entity, self.resolved_terrain.as_ref());
        let marked = entity
            .locomotor
            .as_ref()
            .and_then(|locomotor| locomotor.teleport_runtime())
            .and_then(|runtime| runtime.resolved_destination())
            .unwrap_or(location);
        if place {
            Self::object_raw_receiver_at(
                &mut self.substrate,
                &self.path_grid,
                &self.resolved_terrain,
                id,
                marked,
                false,
                rules.ares_form(),
            );
            let (ground, deck) = self.resolved_terrain.as_ref().map_or((0, None), |terrain| {
                let cells = NativeCellQuery::canonical(terrain);
                let ground = super::ground_pose::query_ground_height(&cells, coord).unwrap_or(0);
                let cell = cells.lookup_world(coord.x, coord.y);
                let deck = (cells.flags(cell) & CELL_FLAG_BRIDGE != 0)
                    .then(|| super::ground_pose::deck_surface_z(&cells, cell, ground));
                (ground, deck)
            });
            let Some(entity) = self.substrate.entities.get_mut(id) else {
                return false;
            };
            let deck = if entity.on_bridge() { None } else { deck };
            let on_bridge = deck.is_some();
            entity.on_bridge.store(on_bridge);
            let z = deck.unwrap_or(ground);
            let marked = DriveCoord {
                x: coord.x,
                y: coord.y,
                z,
            };
            if let Some(locomotor) = entity.locomotor.as_mut() {
                locomotor.store_ground_layer(on_bridge);
                if let Some(runtime) = locomotor.teleport_runtime_mut() {
                    runtime.set_resolved_destination(marked);
                }
            }
            Self::object_raw_receiver_at(
                &mut self.substrate,
                &self.path_grid,
                &self.resolved_terrain,
                id,
                marked,
                true,
                rules.ares_form(),
            );
            Self::object_raw_receiver_at(
                &mut self.substrate,
                &self.path_grid,
                &self.resolved_terrain,
                id,
                marked,
                true,
                rules.ares_form(),
            );
            return true;
        }
        let owner_infantry = entity.category() == EntityCategory::Infantry;
        let target = (coord.x / 256, coord.y / 256);
        let mut blocked = false;
        if let Some((cell, layer)) = crate::sim::superweapon::cell_grid::selected_cell_list(
            self.resolved_terrain.as_ref(),
            &self.shared_cell_dummy,
            target.0 as i16,
            target.1 as i16,
        ) {
            let mut next = cell_objects(
                &self.substrate.occupancy,
                &self.terrain_objects,
                cell,
                layer,
            )
            .next();
            while let Some(member) = next {

                if rules.ares() {
                    ares_chrono_make_room(
                        &self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &mut self.interner,
                        self.resolved_terrain.as_ref(),
                        self.session.binary_frame(),
                        id,
                        owner_infantry,
                        member,
                        coord,
                        &mut blocked,
                        rules,
                    );
                } else {
                    chrono_telefrag(
                        &self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &mut self.interner,
                        self.resolved_terrain.as_ref(),
                        self.session.binary_frame(),
                        id,
                        owner_infantry,
                        member,
                        coord,
                        &mut blocked,
                        rules,
                    );
                }

                self.apply_call_follow_ups(rules, effects);
                next = next_cell_object(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    self.resolved_terrain.as_ref(),
                    member,
                );
            }
        }
        if let Some(terrain) = self.resolved_terrain.as_ref() {
            let cells = NativeCellQuery::canonical(terrain);
            let flags = cells.flags(cells.lookup_world(coord.x, coord.y));
            if flags & CELL_FLAG_BRIDGE != 0 && flags & CELL_FLAG_BRIDGE_DECK == 0 {
                blocked = true;
            }
        }
        if blocked {
            chrono_retarget_blocked(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &mut self.substrate,
                &self.interner,
                &self.terrain_objects,
                self.zone_grid.as_ref(),
                self.path_grid.as_deref(),
                self.resolved_terrain.as_ref(),
                self.overlay_grid.as_ref(),
                self.session.binary_frame(),
                id,
                coord,
                location,
                rules,
            );
            return false;
        }
        Self::object_raw_receiver_at(
            &mut self.substrate,
            &self.path_grid,
            &self.resolved_terrain,
            id,
            marked,
            true,
            rules.ares_form(),
        );
        true
    }
}

fn ares_chrono_make_room(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    owner_infantry: bool,
    member: CellObjectMember,
    coord: DriveCoord,
    blocked: &mut bool,
    rules: &RuleSet,
) {
    let crush_infantry = rules.ares_chrono_infantry_crush();

    let (other, object_infantry, protected, object_foot) = match member {
        CellObjectMember::Entity(other) => {
            let frame = binary_frame;
            let Some(entity) = entities.get(other) else {
                return;
            };
            let crushable = interner
                .object_type(entity.type_ref(), rules)
                .is_none_or(|object| object.ares_chronoshift().crushable);
            (
                Some(other),
                entity.category() == EntityCategory::Infantry,
                crate::sim::superweapon::invulnerability::is_invulnerable(
                    entity.invulnerability.as_ref(),
                    frame,
                ) || !crushable,
                foot(entity.category()),
            )
        }
        _ => (None, false, false, false),
    };
    let victim = if !crush_infantry && owner_infantry && !object_infantry {
        Some(id)
    } else if !protected && object_infantry && owner_infantry {
        other.filter(|&other| {
            entities.get(other).is_some_and(|entity| {
                super::ground_pose::object_get_coords(entity, terrain) == coord
            })
        })
    } else if protected {
        Some(id)
    } else if object_foot {
        other
    } else {
        *blocked = true;
        None
    };
    if let Some(victim) = victim {
        chrono_c4_kill(entities, call_follow_ups, interner, victim, rules);
    }
}

fn chrono_telefrag(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    owner_infantry: bool,
    member: CellObjectMember,
    coord: DriveCoord,
    blocked: &mut bool,
    rules: &RuleSet,
) {
    let CellObjectMember::Entity(other) = member else {

        *blocked = true;
        return;
    };
    let frame = binary_frame;
    let Some(entity) = entities.get(other) else {
        return;
    };
    let iron_curtained = crate::sim::superweapon::invulnerability::is_invulnerable(
        entity.invulnerability.as_ref(),
        frame,
    );
    if !iron_curtained && entity.category() == EntityCategory::Infantry && owner_infantry {
        let at = super::ground_pose::object_get_coords(entity, terrain);
        if at == coord {
            chrono_c4_kill(entities, call_follow_ups, interner, other, rules);
        }
    } else if !iron_curtained && foot(entity.category()) {
        chrono_c4_kill(entities, call_follow_ups, interner, other, rules);
    } else if iron_curtained {
        chrono_c4_kill(entities, call_follow_ups, interner, id, rules);
    } else {
        *blocked = true;
    }
}

fn chrono_c4_kill(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    victim: u64,
    rules: &RuleSet,
) {
    let Some(strength) = entities
        .get(victim)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .map(|object| object.strength)
    else {
        return;
    };
    let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
        victim,
        strength,
        0,
        crate::sim::combat::RAD_NO_ATTACKER,
        None,
        interner.intern(&rules.bridge_warheads.c4_name),
        crate::sim::combat::ReceiverCallFlags {
            ignore_defenses: true,
            arg6: false,
        },
    );
    call_follow_ups.damage(DamageNote::Object(event));
}

fn chrono_retarget_blocked(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    coord: DriveCoord,
    location: DriveCoord,
    rules: &RuleSet,
) {
    let Some(movement_zone) = substrate
        .entities
        .get(id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .map(|object| match object.movement_zone {
            MovementZone::Fly | MovementZone::Destroyer => MovementZone::Normal,
            MovementZone::AmphibiousDestroyer => MovementZone::Amphibious,
            zone => zone,
        })
    else {
        return;
    };
    let target = (coord.x / 256, coord.y / 256);
    let current = (location.x / 256, location.y / 256);
    let (zone, bridge) = resolved_terrain.map_or((None, false), |terrain| {
        let cells = NativeCellQuery::canonical(terrain);
        let bridge =
            cells.flags(cells.lookup((target.0 as i16, target.1 as i16))) & CELL_FLAG_BRIDGE != 0;
        let zone = zone_grid.and_then(|zones| {
            zones.get_zone_id_native(
                terrain,
                (current.0 as u16, current.1 as u16),
                movement_zone,
                true,
            )
        });
        (zone, bridge)
    });
    let found = nearby_passable_cell(
        playfield_bounds,
        playfield_size_height,
        &substrate.occupancy,
        &substrate.raw_cell_occupation,
        &substrate.entities,
        terrain_objects,
        zone_grid,
        path_grid,
        resolved_terrain,
        overlays,
        binary_frame,
        target,
        NearbyArgs::plain(
            PassabilityArgs {
                speed_type: SpeedType::Track,
                required_zone_id: zone,
                movement_zone,
                bridge_aware_zone: bridge,
            },
            NearbyFootprint::SINGLE,
        ),
    )
    .unwrap_or((0, 0));
    let terrain = resolved_terrain;
    let from = crate::sim::projectile::cell_ground_coord(terrain, target.0 as u16, target.1 as u16);
    let to = crate::sim::projectile::cell_ground_coord(terrain, found.0, found.1);
    let destination = DriveCoord {
        x: to.x.wrapping_add(coord.x.wrapping_sub(from.x)),
        y: to.y.wrapping_add(coord.y.wrapping_sub(from.y)),
        z: to.z.wrapping_add(coord.z.wrapping_sub(from.z)),
    };
    if let Some(warp) = substrate.chrono_warp_mut(id) {
        warp.set_destination(destination);
    }
}

impl Simulation {

    fn chrono_post_warp_validation(
        &mut self,
        id: u64,
        coord: DriveCoord,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(terrain) = self.resolved_terrain.as_ref() else {
            return;
        };
        let cells = NativeCellQuery::canonical(terrain);
        let cell = cells.lookup_world(coord.x, coord.y);
        let (cx, cy) = cells.coord(cell);
        let flags = cells.flags(cell);
        let land = cells.land_type(cell);
        let water_tile = terrain.native_cell_is_water_tile(cell);
        if matches!(cell, crate::map::cell_index::NativeCellIdentity::Real(_)) {
            let frame = self.session.binary_frame();
            let mut next = cell_objects(
                &self.substrate.occupancy,
                &self.terrain_objects,
                (cx as u16, cy as u16),
                MovementLayer::Ground,
            )
            .next();
            while let Some(member) = next {

                if let CellObjectMember::Entity(other) = member
                    && !(rules.ares() && other == id)
                    && self.substrate.entities.get(other).is_some_and(|entity| {
                        crate::sim::superweapon::invulnerability::is_invulnerable(
                            entity.invulnerability.as_ref(),
                            frame,
                        )
                    })
                {
                    chrono_c4_kill(
                        &self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &mut self.interner,
                        id,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, effects);
                }
                next = next_cell_object(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    self.resolved_terrain.as_ref(),
                    member,
                );
            }
        }
        let Some((category, naval, hover)) = self.substrate.entities.get(id).and_then(|entity| {
            self.object_type(entity.type_ref(), rules).map(|object| {
                (
                    entity.category(),
                    object.naval,

                    rules.ares()
                        && matches!(
                            object.movement_zone,
                            MovementZone::Amphibious
                                | MovementZone::AmphibiousCrusher
                                | MovementZone::AmphibiousDestroyer
                                | MovementZone::WaterBeach
                        )
                        || object.speed_type == SpeedType::Hover
                            && !(object.powered_unit
                                && !has_powered_center(&self.houses, entity.owner())),
                )
            })
        }) else {
            return;
        };

        let hover = if rules.ares() {
            let unit = (water_tile && category == EntityCategory::Unit)
                .then(|| {
                    let entity = self.substrate.entities.get(id)?;
                    let object = self.object_type(entity.type_ref(), rules)?;
                    Some((
                        entity.deactivated.is_offline(),
                        object.speed_type == SpeedType::Hover && object.jumpjet,
                    ))
                })
                .flatten();
            if unit.is_some_and(|(_, jumpjet)| jumpjet) {
                self.chrono_warp_sink(id, rules, registry, effects);
                return;
            }
            hover && !unit.is_some_and(|(offline, _)| offline)
        } else {
            hover
        };
        let road = land == LandType::Road.as_index() as i32;
        let bridge = flags & CELL_FLAG_BRIDGE != 0;
        let naval_out_of_place = naval && (bridge || road);
        let infantry = category == EntityCategory::Infantry;
        if land == LandType::Water.as_index() as i32 && !hover && !naval && !infantry && !bridge {
            self.chrono_warp_sink(id, rules, registry, effects);

            self.record_manipulated_kill(
                id,
                id,
                crate::sim::world::UninitContext::new(rules).with_effects(effects),
            );
            return;
        }
        let code = mover_can_enter(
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
            (cx, cy),
            InfantryEntryArgs {
                direction: -1,
                height: -1,
                previous_cell: None,
            },
            EntryQueryMode::CheckLocomotor,
            rules,
        )
        .unwrap_or_else(|error| {
            log::debug!("chrono warp {id} entry at ({cx}, {cy}): {error}");
            0
        });
        if code != 7 && !naval_out_of_place {
            return;
        }
        if water_tile && !infantry {
            self.chrono_warp_sink(id, rules, registry, effects);
        } else {
            chrono_c4_kill(
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &mut self.interner,
                id,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
        }
    }

    fn chrono_warp_sink(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        begin_living_ship_sinking(
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &mut self.interner,
            &self.session,
            &mut self.sound_events,
            &self.houses,
            id,
            crate::sim::world::LivingSinkTrigger::PostWarpValidation,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        let Some((killer, house)) = self.substrate.entities.get(id).map(|entity| {
            (
                entity.seldom.drop_credit.manipulated_by(),
                entity.seldom.drop_credit.warped_by_house(),
            )
        }) else {
            return;
        };
        self.free_slaves(id, killer, house, rules, registry, effects);
    }
}

impl crate::sim::world::ObjectSubstrate {

    fn chrono_warp_mut(&mut self, id: u64) -> Option<&mut ChronoWarp> {
        self.entities.get_mut(id)?.chrono_warp_mut()
    }
}

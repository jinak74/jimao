use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::components::BaleDepositEvent;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::ares_tiberium_storage::ares_deposit_tiberium;
use crate::sim::ares_tiberium_storage::give_tiberium;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::building_art::clear_building_anim_slot;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::mission_host_promote;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::authority::mission_ready_to_commence;
use crate::sim::movement::navcom::locomotor_stop_moving;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct UnloadImage {
    image: Option<crate::sim::intern::InternedId>,
}

impl UnloadImage {

    pub const fn image(self) -> Option<crate::sim::intern::InternedId> {
        self.image
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, image: Option<crate::sim::intern::InternedId>) {
        self.image = image;
    }
}

const UNLOAD_FACING: u16 = crate::sim::radio::receive::DOCK_FACING;

const UNLOAD_DUMPING: u32 = 3;
const UNLOAD_FINISHING: u32 = 4;

pub(crate) fn mission_unload(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    effects: &mut FrameEffects<'_>,
) -> i32 {
    let now = sim.session.binary_frame();
    let Some(entity) = sim.substrate.entities.get(id) else {
        return 1;
    };

    if entity.seldom.radio_contacts.is_empty() {
        sim.unit_enter_idle_mode(id, rules, false, effects);
        set_unload_latch(&mut sim.interner, &mut sim.substrate, rules, id, false);
        stop_if_moving(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &mut sim.scenario_rng,
            &sim.fog,
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &sim.team_script_vm,
            &sim.houses,
            sim.zone_grid.as_ref(),
            &sim.path_grid,
            &sim.resolved_terrain,
            &sim.shared_cell_dummy,
            sim.overlay_grid.as_ref(),
            &sim.ares_firestorm,
            &sim.trigger_runtime,
            rules,
            id,
        );
        sim.apply_call_follow_ups(rules, effects);
        commence_if_ready(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            rules,
            id,
        );
        return 1;
    }

    let raw = entity.body_facing_current(now);
    if rules.ares_form() {

        let facing = crate::sim::radio::receive::dock_unload_facing(
            &sim.substrate.entities,
            &sim.interner,
            id,
            rules,
        );
        if raw != facing && !entity.turret_rotation_latch.is_set() {
            if let Some(entity) = sim.substrate.entities.get_mut(id) {
                crate::sim::movement::drive_do_turn(entity, facing, now);
            }
            return 5;
        }
    } else if (((u32::from(raw) >> 7) + 1) & 0x1FE) != 0x80 {
        if !entity.turret_rotation_latch.is_set()
            && let Some(entity) = sim.substrate.entities.get_mut(id)
        {
            crate::sim::movement::drive_do_turn(entity, UNLOAD_FACING, now);
        }
        return 5;
    }

    let unloading = entity.miner().is_some_and(|miner| miner.unload_active);
    if !unloading {
        if let Some(entity) = sim.substrate.entities.get_mut(id) {
            entity.restart_native_stage(0, now as i32, 1);
        }
        set_unload_latch(&mut sim.interner, &mut sim.substrate, rules, id, true);
        if let Some(building) = unload_building(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            sim.resolved_terrain.as_ref(),
            id,
        ) {
            crate::sim::world::building_anim::start_refinery_unload(
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &sim.building_upgrade_art_names,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.fog,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.waves,
                &mut sim.expiry_listeners,
                &mut sim.resolved_terrain,
                &sim.shared_cell_dummy,
                &mut sim.overlay_grid,
                &mut sim.smudge_grid,
                &mut sim.dirty_cells,
                &sim.power_states,
                &mut sim.alpha_shapes,
                rules,
                building,
            );
        }
        set_status(&mut sim.substrate, id, UNLOAD_DUMPING);
        return epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id);
    }
    match entity.mission.handler_state() {
        UNLOAD_DUMPING => unload_dumping(sim, rules, id),
        UNLOAD_FINISHING => {
            let delay = unload_finishing(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &mut sim.scenario_rng,
                &sim.fog,
                &sim.house_alliances,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &sim.team_script_vm,
                &sim.houses,
                sim.zone_grid.as_ref(),
                &sim.path_grid,
                &sim.resolved_terrain,
                &sim.shared_cell_dummy,
                sim.overlay_grid.as_ref(),
                &sim.ares_firestorm,
                &sim.ares_tunnels,
                &sim.trigger_runtime,
                rules,
                id,
            );
            sim.apply_call_follow_ups(rules, effects);
            delay
        }
        _ => epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id),
    }
}

fn unload_dumping(sim: &mut Simulation, rules: &RuleSet, id: u64) -> i32 {
    let now = sim.session.binary_frame();
    let Some(building) = unload_building(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        sim.resolved_terrain.as_ref(),
        id,
    ) else {

        crate::sim::radio::transmit_object_message_to_contact(
            &mut sim.substrate,
            &sim.interner,
            &sim.house_alliances,
            &sim.houses,
            &sim.ares_tunnels,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            &mut sim.lifecycle_test_events,
            id,
            crate::sim::radio::RadioMessage::Break,
            rules,
        );
        let _ = mission_queue_exact(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            id,
            MissionId::from_known(MissionType::Harvest),
            1,
            now,
            &LiveReadyInputProvider { rules },
        );
        return epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id);
    };
    let stage = sim
        .substrate
        .entities
        .get(id)
        .map_or(0, |entity| entity.native_stage().value());

    if stage >= i32::from(rules.general.harvester_dump_frames) {
        crate::sim::world::building_anim::begin_refinery_unload_gate(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &sim.building_upgrade_art_names,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.expiry_listeners,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &sim.power_states,
            &mut sim.alpha_shapes,
            rules,
            building,
        );
        let drained = sim
            .substrate
            .update_miner(id, |miner| drain_first_slot(&mut miner.cargo))
            .flatten();
        if let Some((slot, bales)) = drained {
            pay_refinery_owner(
                &sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &mut sim.houses,
                rules,
                building,
                slot,
                bales,
            );
            if let Some(entity) = sim.substrate.entities.get_mut(id) {

                entity.set_native_stage_value(0);
            }
            #[cfg(any(test, feature = "test-support"))]
            sim.bale_events.push(BaleDepositEvent {
                building_id: building,
                tick: sim.session.tick(),
                drained: true,
                empty: false,
            });
        } else {

            crate::sim::world::building_anim::end_refinery_unload_empty(
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &sim.building_upgrade_art_names,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.fog,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.waves,
                &mut sim.expiry_listeners,
                &mut sim.resolved_terrain,
                &sim.shared_cell_dummy,
                &mut sim.overlay_grid,
                &mut sim.smudge_grid,
                &mut sim.dirty_cells,
                &sim.power_states,
                &mut sim.alpha_shapes,
                rules,
                building,
            );
            set_status(&mut sim.substrate, id, UNLOAD_FINISHING);
            #[cfg(any(test, feature = "test-support"))]
            sim.bale_events.push(BaleDepositEvent {
                building_id: building,
                tick: sim.session.tick(),
                drained: false,
                empty: true,
            });
        }
    }

    if new_order_pending(&sim.substrate.entities, id) {
        crate::sim::world::building_anim::end_refinery_unload_empty(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &sim.building_upgrade_art_names,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.expiry_listeners,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &sim.power_states,
            &mut sim.alpha_shapes,
            rules,
            building,
        );
        set_status(&mut sim.substrate, id, UNLOAD_FINISHING);
    }
    1
}

fn unload_finishing(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &TeamScriptVm,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    ares_tunnels: &AresTunnels,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    id: u64,
) -> i32 {
    let now = session.binary_frame();
    if let Some(building) = unload_building(
        &substrate.occupancy,
        &substrate.entities,
        resolved_terrain.as_ref(),
        id,
    ) && let Some(building) = substrate.entities.get(building)
        && interner
            .object_type(building.type_ref(), rules)
            .is_some_and(|object| object.refinery)
        && building.building_art.anim_slots()[8].is_some()
    {
        return 1;
    }
    set_unload_latch(&mut *interner, &mut *substrate, rules, id, false);
    if new_order_pending(&substrate.entities, id) {
        stop_if_moving(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            &mut *substrate,
            &mut *interner,
            terrain_objects,
            session,
            debug_tools,
            &mut *rng,
            fog,
            alliances,
            &mut *lifecycle_test_events,
            &mut *sounds,
            teams,
            houses,
            zone_grid,
            path_grid_slot,
            resolved_terrain,
            shared_cell_dummy,
            overlays,
            ares_firestorm,
            triggers,
            rules,
            id,
        );

        commence_if_ready(
            &substrate.occupancy,
            &mut substrate.entities,
            &*interner,
            houses,
            resolved_terrain.as_ref(),
            session.binary_frame(),
            rules,
            id,
        );
    } else {
        let _ = mission_queue_exact(
            &substrate.occupancy,
            &mut substrate.entities,
            &*interner,
            houses,
            resolved_terrain.as_ref(),
            session.binary_frame(),
            id,
            MissionId::from_known(MissionType::Harvest),
            0,
            now,
            &LiveReadyInputProvider { rules },
        );

        if mission_ready_to_commence(
            &substrate.occupancy,
            &substrate.entities,
            &*interner,
            houses,
            resolved_terrain.as_ref(),
            session.binary_frame(),
            id,
            rules,
        ) {
            crate::sim::radio::transmit_object_message_to_contact(
                &mut *substrate,
                &*interner,
                alliances,
                houses,
                ares_tunnels,
                terrain_objects,
                resolved_terrain.as_ref(),
                session.binary_frame(),
                &mut *lifecycle_test_events,
                id,
                crate::sim::radio::RadioMessage::Break,
                rules,
            );
            let _ = substrate.mission_commence_exact(id, now);
        }
    }
    epilogue(&mut *rng, &*substrate, rules, id)
}

pub(crate) fn per_cell_release_dock_contact(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    ares_tunnels: &AresTunnels,
    binary_frame: u32,
    rules: &RuleSet,
    id: u64,
) {
    let unload = MissionId::from_known(MissionType::Unload);
    let enter = MissionId::from_known(MissionType::Enter);

    for weeder in [false, true] {
        let Some(entity) = substrate.entities.get(id) else {
            return;
        };
        let armed = interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| {
                if weeder {
                    object.weeder
                } else {
                    object.harvester
                }
            })
            && entity.mission.effective() != unload
            && entity.mission.current() != enter
            && entity.mission.queued() != enter
            && !entity.miner().is_some_and(|miner| miner.unload_active);
        let dock = armed
            && entity
                .seldom
                .radio_contacts
                .slot(0)
                .and_then(|contact| substrate.entities.get(contact))
                .filter(|contact| contact.category() == EntityCategory::Structure)
                .and_then(|contact| interner.object_type(contact.type_ref(), rules))
                .is_some_and(|building| {
                    if weeder {
                        building.weeder
                    } else {
                        building.refinery
                    }
                });
        if dock {
            crate::sim::radio::transmit_object_message_to_contact(
                &mut *substrate,
                interner,
                alliances,
                houses,
                ares_tunnels,
                terrain_objects,
                terrain,
                binary_frame,
                &mut *lifecycle_test_events,
                id,
                crate::sim::radio::RadioMessage::Break,
                rules,
            );
        }
    }
}

fn set_unload_latch(
    interner: &mut StringInterner,
    substrate: &mut ObjectSubstrate,
    rules: &RuleSet,
    id: u64,
    active: bool,
) {
    if !active {
        clear_unload_latch(substrate, id);
        return;
    }
    let image = substrate
        .entities
        .get(id)
        .and_then(|entity| {
            interner
                .object_type(entity.type_ref(), rules)
                .and_then(|object| object.unloading_class.clone())
        })
        .map(|name| interner.intern(&name));
    substrate.update_miner(id, |miner| miner.unload_active = true);
    let Some(entity) = substrate.entities.get_mut(id) else {
        return;
    };
    entity.seldom.display_type_override.image = image;
}

pub(crate) fn clear_unload_latch(substrate: &mut ObjectSubstrate, id: u64) -> bool {
    let Some(was_set) = substrate.update_miner(id, |miner| {
        std::mem::replace(&mut miner.unload_active, false)
    }) else {
        return false;
    };
    if let Some(entity) = substrate.entities.get_mut(id) {
        entity.seldom.display_type_override.image = None;
    }
    was_set
}

pub(crate) fn clear_unload_anim_for_destination(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    fog: &mut FogState,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    expiry_listeners: &mut ExpiryListeners,
    terrain: Option<&ResolvedTerrainGrid>,
    smudge_grid: Option<&SmudgeGrid>,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    id: u64,
) {
    let unload = MissionId::from_known(MissionType::Unload);
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    if entity.mission.effective() != unload && entity.mission.queued() != unload {
        return;
    }
    let harvester = interner
        .object_type(entity.type_ref(), rules)
        .is_some_and(|object| object.harvester);
    if let Some(building) = unload_building(&substrate.occupancy, &substrate.entities, terrain, id)
        && harvester
    {
        clear_building_anim_slot(
            substrate,
            terrain_objects,
            fog,
            sounds,
            projectiles,
            waves,
            expiry_listeners,
            smudge_grid,
            alpha_shapes,
            building,
            10,
        );
    }
}

fn unload_building(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) -> Option<u64> {
    let entity = entities.get(id)?;
    let location = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
    let x = crate::util::lepton::lepton_to_cell_packed(location.x).wrapping_sub(1) as u16;
    let y = crate::util::lepton::lepton_to_cell_packed(location.y) as u16;
    let (x, y) = if let Some(terrain) = resolved_terrain {
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        let cell = cells.lookup((x as i16, y as i16));
        if cell == crate::map::cell_index::NativeCellIdentity::Dummy {
            return None;
        }
        let (x, y) = cells.coord(cell);
        (x as u16, y as u16)
    } else {
        (x, y)
    };
    occupancy.first_building_on_layer(x, y, MovementLayer::Ground)
}

fn new_order_pending(entities: &EntityStore, id: u64) -> bool {
    entities.get(id).is_some_and(|entity| {
        let queued = entity.mission.queued();
        entity.navigation.nav_com().is_some()
            && queued != MissionId::NONE
            && queued != MissionId::from_known(MissionType::Harvest)
    })
}

fn stop_if_moving(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &TeamScriptVm,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    id: u64,
) {
    if let Some(entity) = substrate.entities.get(id)
        && crate::sim::movement::motion_query::is_moving(entity).unwrap_or(false)
        && let Err(cause) = locomotor_stop_moving(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            session,
            debug_tools,
            rng,
            fog,
            alliances,
            lifecycle_test_events,
            sounds,
            teams,
            houses,
            zone_grid,
            path_grid_slot,
            resolved_terrain,
            shared_cell_dummy,
            overlays,
            ares_firestorm,
            triggers,
            id,
            rules,
        )
    {
        log::warn!("Harvester {id} could not stop: {cause}");
    }
}

fn commence_if_ready(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    id: u64,
) {
    mission_host_promote(
        occupancy,
        entities,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        binary_frame,
        rules,
    );
}

fn set_status(substrate: &mut ObjectSubstrate, id: u64, status: u32) {
    if let Some(entity) = substrate.entities.get_mut(id) {
        entity.mission.set_handler_state(status);
    }
}

fn epilogue(
    scenario_rng: &mut SimRng,
    substrate: &ObjectSubstrate,
    rules: &RuleSet,
    id: u64,
) -> i32 {
    Simulation::mission_rate_epilogue_for(scenario_rng, substrate, rules, id, MissionType::Unload)
}

pub(crate) fn drain_first_slot(
    cargo: &mut Vec<super::CargoBale>,
) -> Option<(crate::rules::tiberium_type::TiberiumTypeId, i32)> {
    let slot = cargo.iter().map(|bale| bale.tiberium_type).min()?;
    let mut bales: i32 = 0;
    cargo.retain(|bale| {
        if bale.tiberium_type == slot {
            bales += 1;
            false
        } else {
            true
        }
    });
    Some((slot, bales))
}

pub(crate) fn pay_refinery_owner(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &mut Houses,
    rules: &RuleSet,
    building: u64,
    slot: crate::rules::tiberium_type::TiberiumTypeId,
    bales: i32,
) {
    use crate::util::native_x87::MaskedX87Chop53 as X87;
    let Some(owner) = entities.get(building).map(|b| b.owner()) else {
        return;
    };
    let purifiers = super::miner_system::effective_purifier_count(
        entities, interner, session, &*houses, rules, owner,
    );
    let amount = X87::store_f32_masked_chop(X87::load_i32(bales));

    let bonus = purifier_bonus_amount(amount, purifiers, rules.general.purifier_bonus);
    if rules.ares_form() {
        ares_deposit_tiberium(
            entities, interner, session, houses, building, slot, amount, bonus, rules,
        );
    } else {
        use crate::util::native_x87::MaskedX87Ordering;
        let slot = usize::from(slot.0);
        give_tiberium(
            entities, interner, session, houses, owner, amount, slot, rules,
        );
        if X87::compare(X87::load_f32(bonus), X87::load_i32(0)) == MaskedX87Ordering::Greater {
            give_tiberium(
                entities, interner, session, houses, owner, bonus, slot, rules,
            );
        }
    }
}

fn purifier_bonus_amount(
    amount: crate::util::native_x87::NativeF32Bits,
    purifiers: i32,
    bonus: crate::util::native_x87::NativeF32Bits,
) -> crate::util::native_x87::NativeF32Bits {
    use crate::util::native_x87::MaskedX87Chop53 as X87;
    X87::store_f32_masked_chop(X87::mul(
        X87::mul(X87::load_i32(purifiers), X87::load_f32(bonus)),
        X87::load_f32(amount),
    ))
}

#[cfg(all(test, tests_sim_h_o))]
mod income_tests {
    use super::purifier_bonus_amount;
    use crate::util::native_x87::NativeF32Bits;

}

use crate::map::entities::EntityCategory;
use crate::rules::locomotor_type::{LocomotorKind, MovementZone};
use crate::rules::overlay_types::TiberiumImageError;
use crate::rules::ruleset::RuleSet;
use crate::sim::miner::{CargoBale, Miner, MinerState};
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::radio::{RadioMessage, RadioPayload, RadioResponse};
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;

use crate::sim::intern::InternedId;

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::find_nearby_cell::techno_nearby_location;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::movement::assign_null_destination;
use crate::sim::movement::ground_pose::{object_get_coords, object_world_z_leptons};
use crate::sim::movement::set_unit_null_destination;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::production::ProductionState;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::util::native_x87::{X87Chop53, sqrt_approx_f32};

fn return_exceeds_too_far_threshold(
    entities: &EntityStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    miner_sid: u64,
    refinery_sid: u64,
    threshold_cells: i32,
) -> Option<bool> {
    let miner = entities.get(miner_sid)?;
    let refinery = entities.get(refinery_sid)?;
    if refinery.death.is_dying() || refinery.health.current() == 0 {
        return None;
    }

    let miner_x = i64::from(miner.position.rx()) * 256 + miner.position.sub_x().to_num::<i64>();
    let miner_y = i64::from(miner.position.ry()) * 256 + miner.position.sub_y().to_num::<i64>();

    let terrain = resolved_terrain;
    let refinery_coord = object_get_coords(refinery, terrain);
    let (refinery_x, refinery_y) = (i64::from(refinery_coord.x), i64::from(refinery_coord.y));
    let miner_z = i64::from(object_world_z_leptons(miner, terrain));
    let refinery_z = i64::from(refinery_coord.z);

    let dx = X87Chop53::load_i32(i32::try_from(miner_x - refinery_x).ok()?);
    let dy = X87Chop53::load_i32(i32::try_from(miner_y - refinery_y).ok()?);
    let dz = X87Chop53::load_i32(i32::try_from(miner_z - refinery_z).ok()?);

    let distance_sq = X87Chop53::add(
        X87Chop53::add(X87Chop53::mul(dz, dz), X87Chop53::mul(dy, dy)),
        X87Chop53::mul(dx, dx),
    );
    let root = sqrt_approx_f32(distance_sq).ok()?;
    let distance = X87Chop53::ftol_i64(X87Chop53::load_f32(root).ok()?).ok()?;

    Some(distance > i64::from(threshold_cells.wrapping_shl(8)))
}

pub(super) const DISPATCH_NEXT_FRAME: i32 = 1;

pub(super) fn arm_rate_epilogue(
    scenario_rng: &mut SimRng,
    substrate: &ObjectSubstrate,
    rules: &RuleSet,
    snap: &mut MinerSnapshot,
) {
    snap.dispatch_delay = Simulation::mission_rate_epilogue_for(
        scenario_rng,
        substrate,
        rules,
        snap.entity_id,
        crate::sim::mission::MissionType::Harvest,
    );
}

pub(super) struct MinerSnapshot {
    pub(super) entity_id: u64,
    pub(super) owner: InternedId,
    pub(super) type_id: InternedId,
    pub(super) rx: u16,
    pub(super) ry: u16,
    pub(super) miner: Miner,

    pub(super) state: MinerState,

    pub(super) dispatch_delay: i32,
}

pub(super) fn build_miner_snapshot(entities: &EntityStore, id: u64) -> Option<MinerSnapshot> {
    let entity = entities.get(id)?;

    if entity.death.is_dying() {
        return None;
    }

    if !entity.is_harvester() {
        return None;
    }
    let miner = entity.miner()?;
    let cursor = MinerState::from_cursor(entity.mission.handler_state());
    debug_assert!(
        cursor.is_some(),
        "miner {} carries an out-of-vocabulary Harvest cursor {:#x}",
        id,
        entity.mission.handler_state(),
    );
    Some(MinerSnapshot {
        entity_id: id,
        owner: entity.owner(),
        type_id: entity.type_ref(),
        rx: entity.position.rx(),
        ry: entity.position.ry(),
        miner: Miner::clone(miner),
        state: cursor.unwrap_or(MinerState::SearchOre),
        dispatch_delay: DISPATCH_NEXT_FRAME,
    })
}

pub(super) fn commit_miner_snapshot(substrate: &mut ObjectSubstrate, snap: MinerSnapshot) {
    if substrate.entities.get(snap.entity_id).is_none() {
        return;
    }

    substrate.install_miner_record(snap.entity_id, snap.miner);
    if let Some(entity) = substrate.entities.get_mut(snap.entity_id) {
        entity.mission.set_handler_state(snap.state.cursor());
    }
}

pub(crate) fn native_mission_is_harvest(entity: &crate::sim::game_entity::GameEntity) -> bool {
    entity.mission.effective().known() == Some(MissionType::Harvest)
}

pub(crate) fn unit_ai_clear_harvesting(substrate: &mut ObjectSubstrate, id: u64) {

    if substrate.entities.is_quiet(id) {
        return;
    }
    let clears = substrate.entities.get(id).is_some_and(|entity| {
        !entity.death.is_dying()
            && entity.category() == EntityCategory::Unit
            && !native_mission_is_harvest(entity)
            && entity.miner().is_some_and(|miner| miner.harvesting)
    });
    if clears {
        substrate.update_miner(id, |miner| miner.harvesting = false);
    }
}

pub(crate) fn unit_ai_nudge_off_refinery_pad(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    frame_effects: &mut FrameEffects<'_>,
) {
    let Some(entity) = sim.substrate.entities.get(id) else {
        return;
    };
    let frame = sim.session.binary_frame();
    if entity.category() != EntityCategory::Unit
        || !sim
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| object.harvester)
        || sim
            .houses
            .get(&entity.owner())
            .is_none_or(|house| house.is_controlled_by_human(sim.session.rule_policy()))
        || (frame as i32).wrapping_sub(entity.mission.mission_start_frame() as i32) <= 300
        || crate::sim::movement::motion_query::is_moving(entity) != Some(false)
    {
        return;
    }
    let (rx, ry) = (entity.position.rx(), entity.position.ry());
    let in_contact = !entity.seldom.radio_contacts.is_empty();
    let Some(refinery) = sim
        .substrate
        .occupancy
        .first_building_on_layer(rx, ry, MovementLayer::Ground)
        .filter(|&building| {
            sim.substrate
                .entities
                .get(building)
                .is_some_and(|building| {
                    sim.object_type(building.type_ref(), rules)
                        .is_some_and(|object| object.refinery)
                        && (
                            building.position.rx().wrapping_add(3),
                            building.position.ry().wrapping_add(1),
                        ) == (rx, ry)
                })
        })
    else {
        return;
    };
    if in_contact {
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
    }
    drive_off_refinery(sim, rules, id, refinery, frame_effects);
    let now = sim.session.binary_frame();
    let _ = sim.mission_queue_exact(
        id,
        MissionId::from_known(MissionType::Move),
        1,
        now,
        &crate::sim::mission::authority::LiveReadyInputProvider { rules },
    );
}

pub(super) fn process_miner(
    sim: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    snap: &mut MinerSnapshot,
    frame_effects: &mut FrameEffects<'_>,
) -> Result<(), TiberiumImageError> {

    let sleeps = if rules.ares_form() {
        sim.interner
            .object_type(snap.type_id, rules)
            .is_some_and(|object| {
                object.dock.is_empty()
                    && !sim.houses.get(&snap.owner).is_some_and(|house| {
                        house.is_controlled_by_human(sim.session.rule_policy())
                    })
            })
    } else {
        !house_owns_dock_instance(&sim.interner, &sim.houses, rules, snap)
    };
    if sleeps {
        queue_guard_from_harvest(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            snap,
            rules,
        );
        snap.dispatch_delay = DISPATCH_NEXT_FRAME;
        return Ok(());
    }

    let state_before = snap.state;
    match snap.state {
        MinerState::SearchOre => {
            harvest_looking(sim, rules, overlay_registry, snap, frame_effects)?
        }
        MinerState::Harvest => harvest_cutting(sim, rules, overlay_registry, snap, frame_effects)?,

        MinerState::ReturnToRefinery => {
            handle_return(sim, rules, snap, frame_effects);
            arm_rate_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, snap);
        }
        MinerState::Dock => handle_handoff(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            snap,
            rules,
        ),
        MinerState::WaitNoOre => {
            handle_going_to_idle(sim, rules, snap, frame_effects);

            arm_rate_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, snap);
        }
    }
    if state_before != snap.state {
        log::debug!(
            "MINER {} state: {:?} → {:?} pos=({},{}) cargo={} stage={}",
            snap.entity_id,
            state_before,
            snap.state,
            snap.rx,
            snap.ry,
            snap.miner.cargo.len(),
            sim.substrate
                .entities
                .get(snap.entity_id)
                .map_or(0, |entity| entity.native_stage().value()),
        );
    }
    Ok(())
}

fn harvest_looking(
    sim: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    snap: &mut MinerSnapshot,
    frame_effects: &mut FrameEffects<'_>,
) -> Result<(), TiberiumImageError> {
    let id = snap.entity_id;
    if snap.miner.is_full() {
        snap.state = MinerState::ReturnToRefinery;
        return Ok(());
    }
    let archive = sim
        .substrate
        .entities
        .get(id)
        .and_then(|entity| entity.archive_target());
    if let Some(archive) = archive {
        assign_archive_destination(sim, rules, id, archive, frame_effects);
        if let Some(entity) = sim.substrate.entities.get_mut(id) {
            entity.set_archive_target(None);
        }
    }
    snap.miner.harvesting = false;
    let teleport_with_nav = sim.substrate.entities.get(id).is_some_and(|entity| {
        entity.navigation.nav_com().is_some()
            && entity
                .locomotor
                .as_ref()
                .is_some_and(|loco| loco.active_kind() == LocomotorKind::Teleport)
    });
    if teleport_with_nav {
        set_unit_null_destination(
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
            id,
            rules,
        );
        sim.apply_call_follow_ups(rules, frame_effects);
    }

    let range = super::ore_scan::scan_cells(super::ore_scan::harvester_value(
        sim.interner.object_type(snap.type_id, rules),
        super::ore_scan::HarvesterKey::LongScan,
        rules.general.tiberium_long_scan,
    ));
    if super::ore_scan::search_for_tiberium_and_move(
        sim,
        rules,
        overlay_registry,
        id,
        range,
        frame_effects,
    )? {
        snap.miner.harvesting = true;
        arm_stage(
            &mut sim.substrate,
            snap.entity_id,
            sim.session.binary_frame(),
            2,
        );
        snap.state = MinerState::Harvest;
        return Ok(());
    }

    let driving = sim
        .substrate
        .entities
        .get(id)
        .is_some_and(|entity| entity.navigation.nav_com().is_some());
    if driving && let Some(entity) = sim.substrate.entities.get_mut(id) {
        entity.set_useless(false);
    }
    if !driving {
        let archive = sim
            .substrate
            .entities
            .get(id)
            .and_then(|entity| entity.archive_target());
        let Some(archive) = archive else {

            if let Some(entity) = sim.substrate.entities.get_mut(id) {
                entity.set_useless(true);
            }
            snap.state = MinerState::WaitNoOre;
            if let Some(house) = sim.houses.get_mut(&snap.owner) {

                house.note_harvester_no_ore();
            }
            snap.dispatch_delay = NO_ORE_DELAY;
            return Ok(());
        };
        assign_archive_destination(sim, rules, id, archive, frame_effects);
    }
    arm_rate_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, snap);
    Ok(())
}

const NO_ORE_DELAY: i32 = 0x69;

fn assign_archive_destination(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    archive: crate::sim::combat::TargetKind,
    frame_effects: &mut FrameEffects<'_>,
) {
    if let Err(cause) =
        sim.assign_destination_represented(id, Some(archive.into()), rules, frame_effects)
    {
        log::warn!("Miner archive destination {id}: {cause}");
    }
}

fn arm_stage(substrate: &mut ObjectSubstrate, id: u64, now: u32, rate: u32) {
    if let Some(entity) = substrate.entities.get_mut(id) {
        entity.restart_native_stage(0, now as i32, rate as i32);
    }
}

fn load_rate(rules: &RuleSet) -> u32 {
    rules.general.harvester_load_rate as u32
}

fn harvest_cutting(
    sim: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    snap: &mut MinerSnapshot,
    frame_effects: &mut FrameEffects<'_>,
) -> Result<(), TiberiumImageError> {
    let now = sim.session.binary_frame();
    if sim
        .substrate
        .entities
        .get(snap.entity_id)
        .is_some_and(|entity| entity.native_stage().rate() == 0)
    {
        arm_stage(&mut sim.substrate, snap.entity_id, now, load_rate(rules));
    }
    if sim
        .substrate
        .entities
        .get(snap.entity_id)
        .is_none_or(|entity| entity.native_stage().value() < 9)
    {
        return Ok(());
    }
    if harvest_ore_tick(
        &mut sim.substrate,
        &sim.interner,
        &sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.resolved_terrain,
        &mut sim.overlay_grid,
        &mut sim.dirty_cells,
        rules,
        overlay_registry,
        snap,
    )? {
        return Ok(());
    }
    snap.miner.harvesting = false;
    let id = snap.entity_id;

    let range = super::ore_scan::scan_cells(super::ore_scan::harvester_value(
        sim.interner.object_type(snap.type_id, rules),
        super::ore_scan::HarvesterKey::ShortScan,
        rules.general.tiberium_short_scan,
    ));
    if snap.miner.cargo.len() == usize::from(snap.miner.capacity_bales) {
        snap.state = MinerState::ReturnToRefinery;
        let archive = super::ore_scan::scan_for_tiberium(sim, rules, overlay_registry, id, range)?
            .map(|(x, y)| crate::sim::combat::TargetKind::Cell(x, y));
        if let Some(entity) = sim.substrate.entities.get_mut(id) {
            entity.set_archive_target(archive);
        }
        return Ok(());
    }
    let found = super::ore_scan::search_for_tiberium_and_move(
        sim,
        rules,
        overlay_registry,
        id,
        range,
        frame_effects,
    )?;
    let driving = sim
        .substrate
        .entities
        .get(id)
        .is_some_and(|entity| entity.navigation.nav_com().is_some());
    if !found && !driving {
        if let Some(entity) = sim.substrate.entities.get_mut(id) {
            entity.set_archive_target(None);
        }
        snap.state = MinerState::ReturnToRefinery;
        return Ok(());
    }
    snap.state = MinerState::Harvest;
    snap.miner.harvesting = true;
    Ok(())
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn harvest_ore_tick_for_test(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    dirty_cells: &mut DirtyCells,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    id: u64,
) -> bool {
    let mut snap = build_miner_snapshot(&substrate.entities, id).expect("a dispatchable miner");
    let result = harvest_ore_tick(
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        resolved_terrain,
        overlay_grid,
        dirty_cells,
        rules,
        overlay_registry,
        &mut snap,
    );

    substrate.install_miner_record(id, snap.miner);
    result.expect("valid Tiberium image in harvest fixture")
}

fn harvest_ore_tick(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    dirty_cells: &mut DirtyCells,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    snap: &mut MinerSnapshot,
) -> Result<bool, TiberiumImageError> {
    let id = snap.entity_id;
    let now = session.binary_frame();
    if substrate
        .entities
        .get(id)
        .is_some_and(|entity| entity.navigation.nav_com().is_some())
    {
        return Ok(true);
    }
    let cell = (snap.rx, snap.ry);
    let harvester = interner
        .object_type(snap.type_id, rules)
        .is_some_and(|object| object.harvester);
    if !harvester
        || snap.miner.is_full()
        || !super::ore_scan::cell_is_tiberium_land(
            resolved_terrain.as_ref(),
            overlay_grid.as_ref(),
            overlay_registry,
            cell,
        )
    {
        arm_stage(&mut *substrate, id, now, 0);
        return Ok(false);
    }
    let request = snap
        .miner
        .capacity_bales
        .saturating_sub(snap.miner.cargo.len() as u16)
        .min(1);
    let reduction = Simulation::reduce_tiberium_at_with_native_context(
        terrain_objects,
        ore_growth_config,
        &mut *ore_growth_state,
        session,
        &mut *rng,
        &*substrate,
        &mut *resolved_terrain,
        &mut *overlay_grid,
        &mut *dirty_cells,
        cell,
        request,
        rules,
        overlay_registry,
    )?;
    let Some(bale) = CargoBale::from_reduction(reduction, rules) else {
        return Ok(false);
    };
    snap.miner.add_bales(bale, reduction.removed_amount);
    arm_stage(&mut *substrate, id, now, load_rate(rules));
    Ok(true)
}

fn handle_return(
    sim: &mut Simulation,
    rules: &RuleSet,
    snap: &mut MinerSnapshot,
    frame_effects: &mut FrameEffects<'_>,
) {
    let id = snap.entity_id;
    let teleporter = sim
        .object_type(snap.type_id, rules)
        .is_some_and(|object| object.teleporter);
    let driving = sim
        .substrate
        .entities
        .get(id)
        .is_some_and(|entity| entity.navigation.nav_com().is_some());
    if driving && !teleporter {
        return;
    }

    let Some(requester_type) = sim.interner.object_type(snap.type_id, rules) else {
        return;
    };
    let dock_types = &requester_type.dock;
    let narrow = find_docking_bay(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &mut sim.substrate,
        &sim.interner,
        &sim.production,
        &sim.terrain_objects,
        &sim.session,
        &sim.house_alliances,
        &mut sim.lifecycle_test_events,
        &sim.houses,
        sim.zone_grid.as_ref(),
        sim.resolved_terrain.as_ref(),
        &sim.ares_tunnels,
        rules,
        snap.entity_id,
        dock_types,
        false,
        false,
    );
    if driving {
        if narrow.is_none() {
            return;
        }
        if let Some(entity) = sim.substrate.entities.get_mut(id) {
            entity.navigation.stop_moving();
        }
    }

    let too_far = super::ore_scan::harvester_value(
        Some(requester_type),
        super::ore_scan::HarvesterKey::TooFarDistance,
        if teleporter {
            rules.general.chrono_harv_too_far_distance
        } else {
            rules.general.harvester_too_far_distance
        },
    );
    if let Some(bay) = narrow
        && return_exceeds_too_far_threshold(
            &sim.substrate.entities,
            sim.resolved_terrain.as_ref(),
            id,
            bay,
            too_far,
        ) == Some(false)
        && crate::sim::radio::transmit_object_message(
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
            bay,
            RadioMessage::Hello,
            RadioPayload::default(),
            rules,
        ) == RadioResponse::Roger
    {
        snap.state = MinerState::Dock;
        return;
    }
    let Some(bay) = find_docking_bay(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &mut sim.substrate,
        &sim.interner,
        &sim.production,
        &sim.terrain_objects,
        &sim.session,
        &sim.house_alliances,
        &mut sim.lifecycle_test_events,
        &sim.houses,
        sim.zone_grid.as_ref(),
        sim.resolved_terrain.as_ref(),
        &sim.ares_tunnels,
        rules,
        snap.entity_id,
        dock_types,
        true,
        true,
    ) else {
        return;
    };
    if !teleporter
        && return_exceeds_too_far_threshold(
            &sim.substrate.entities,
            sim.resolved_terrain.as_ref(),
            id,
            bay,
            STAGING_MIN_CELLS,
        ) != Some(true)
    {
        return;
    }
    match refinery_staging_cell(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.zone_grid.as_ref(),
        sim.path_grid.as_deref(),
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        sim.session.binary_frame(),
        rules,
        bay,
    ) {
        Some(cell) => {
            sim.set_unit_destination(
                id,
                crate::sim::components::NavTargetRef::cell(cell.0, cell.1),
                rules,
                true,
                frame_effects,
            );
        }
        None => {
            assign_null_destination(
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
                id,
                rules,
            );
            sim.apply_call_follow_ups(rules, frame_effects);
        }
    }
}

const STAGING_MIN_CELLS: i32 = 3;

fn refinery_staging_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    bay: u64,
) -> Option<(u16, u16)> {
    use crate::rules::locomotor_type::SpeedType;
    use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
    let building = entities.get(bay)?;
    let queueing = interner
        .object_type(building.type_ref(), rules)
        .map_or([0, 0], |object| object.queueing_cell);
    let seed = (
        i32::from((building.position.rx() as i16).wrapping_add(queueing[0] as i16)),
        i32::from((building.position.ry() as i16).wrapping_add(queueing[1] as i16)),
    );
    nearby_passable_cell(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        terrain_objects,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        binary_frame,
        seed,
        NearbyArgs::plain(
            PassabilityArgs {
                speed_type: SpeedType::Wheel,
                required_zone_id: None,
                movement_zone: MovementZone::Normal,
                bridge_aware_zone: false,
            },
            NearbyFootprint::SINGLE,
        ),
    )
    .filter(|&cell| cell != (0, 0))
}

fn handle_handoff(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    snap: &MinerSnapshot,
    rules: &RuleSet,
) {
    let now = binary_frame;
    let _ = mission_queue_exact(
        occupancy,
        entities,
        interner,
        houses,
        terrain,
        binary_frame,
        snap.entity_id,
        MissionId::from_known(MissionType::Enter),
        0,
        now,
        &LiveReadyInputProvider { rules },
    );
}

fn handle_going_to_idle(
    sim: &mut Simulation,
    rules: &RuleSet,
    snap: &mut MinerSnapshot,
    frame_effects: &mut FrameEffects<'_>,
) {

    if let Some(refinery_sid) = sim
        .substrate
        .occupancy
        .first_building_on_layer(snap.rx, snap.ry, MovementLayer::Ground)
        .filter(|&sid| {
            sim.substrate.entities.get(sid).is_some_and(|building| {
                sim.object_type(building.type_ref(), rules)
                    .is_some_and(|kind| kind.refinery)
            })
        })
    {
        drive_off_refinery(sim, rules, snap.entity_id, refinery_sid, frame_effects);
    }
    queue_guard_from_harvest(
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        snap,
        rules,
    );
}

fn drive_off_refinery(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    refinery: u64,
    frame_effects: &mut FrameEffects<'_>,
) {
    let exit = techno_nearby_location(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.zone_grid.as_ref(),
        sim.path_grid.as_deref(),
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        sim.session.binary_frame(),
        id,
        Some(refinery),
        rules,
    )
    .map(|(x, y)| (x as u16, y as u16))
    .unwrap_or((0, 0));
    assign_miner_cell_destination(sim, rules, id, exit, frame_effects);
}

fn queue_guard_from_harvest(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    snap: &MinerSnapshot,
    rules: &RuleSet,
) {
    let now = binary_frame;
    let _ = mission_queue_exact(
        occupancy,
        entities,
        interner,
        houses,
        terrain,
        binary_frame,
        snap.entity_id,
        MissionId::from_known(MissionType::Guard),
        0,
        now,
        &LiveReadyInputProvider { rules },
    );
}

fn house_owns_dock_instance(
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    snap: &MinerSnapshot,
) -> bool {
    let Some(harvester) = interner.object_type(snap.type_id, rules) else {
        return true;
    };
    houses.get(&snap.owner).is_some_and(|house| {
        house
            .tracking()
            .owns_any_building(harvester.dock.iter().filter_map(|name| interner.get(name)))
    })
}

pub(crate) fn extract_bale(
    terrain_objects: &TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    scenario_rng: &mut SimRng,
    substrate: &ObjectSubstrate,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    dirty_cells: &mut DirtyCells,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    cell: (u16, u16),
) -> Result<Option<CargoBale>, TiberiumImageError> {
    let outcome = Simulation::reduce_tiberium_at_with_native_context(
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        scenario_rng,
        substrate,
        resolved_terrain,
        overlay_grid,
        dirty_cells,
        cell,
        1,
        rules,
        overlay_registry,
    )?;
    Ok(CargoBale::from_reduction(outcome, rules))
}

pub(crate) fn find_docking_bay(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    production: &ProductionState,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    ares_tunnels: &AresTunnels,
    rules: &RuleSet,
    requester: u64,
    dock_types: &[String],
    wide: bool,
    ignore_dock_capacity: bool,
) -> Option<u64> {
    let mut result: Option<u64> = None;
    let mut best = -1_i64;
    for dock_type in dock_types {
        if let Some((found, nearest)) = scan_docking_type(
            playfield_bounds,
            playfield_size_height,
            substrate,
            interner,
            production,
            terrain_objects,
            session,
            alliances,
            lifecycle_test_events,
            houses,
            zone_grid,
            terrain,
            ares_tunnels,
            rules,
            requester,
            dock_type,
            wide,
            ignore_dock_capacity,
        ) && (result.is_none()
            || nearest < best
            || best == -1
            || production.is_primary_factory(found))
        {
            result = Some(found);
            best = nearest;
        }
    }
    result
}

pub(crate) fn find_docking_bay_of_type(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    production: &ProductionState,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    ares_tunnels: &AresTunnels,
    rules: &RuleSet,
    requester: u64,
    dock_type: &str,
) -> Option<u64> {
    scan_docking_type(
        playfield_bounds,
        playfield_size_height,
        substrate,
        interner,
        production,
        terrain_objects,
        session,
        alliances,
        lifecycle_test_events,
        houses,
        zone_grid,
        terrain,
        ares_tunnels,
        rules,
        requester,
        dock_type,
        false,
        false,
    )
    .map(|(dock, _)| dock)
}

fn scan_docking_type(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    production: &ProductionState,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    ares_tunnels: &AresTunnels,
    rules: &RuleSet,
    requester: u64,
    dock_type: &str,
    wide: bool,
    ignore_dock_capacity: bool,
) -> Option<(u64, i64)> {
    let (owner, own_x, own_y, aircraft) = {
        let entity = substrate.entities.get(requester)?;
        let coords = object_get_coords(entity, terrain);
        (
            entity.owner(),
            coords.x,
            coords.y,
            entity.category() == EntityCategory::Aircraft,
        )
    };

    let type_ref = interner.get(dock_type)?;
    if houses
        .get(&owner)?
        .tracking()
        .owned_count(EntityCategory::Structure, type_ref)
        == 0
    {
        return None;
    }

    // Snapshot the projection before CanEnter, which borrows the house table again.
    // Bases that fit the stack never allocate; a larger base still keeps list order.
    let mut stack = [0u64; 64];
    let mut heap = Vec::new();
    let count = {
        let live = houses.get(&owner)?.base_projection().buildings();
        if live.len() <= stack.len() {
            let count = live.len();
            stack[..count].copy_from_slice(live);
            count
        } else {
            heap.extend_from_slice(live);
            heap.len()
        }
    };
    let buildings: &[u64] = if heap.is_empty() {
        &stack[..count]
    } else {
        &heap
    };
    let mut found: Option<u64> = None;
    let mut nearest = -1_i64;
    for &sid in buildings {
        let Some(entity) = substrate.entities.get(sid) else {
            continue;
        };
        let e_type = interner.resolve(entity.type_ref());
        if !e_type.eq_ignore_ascii_case(dock_type) || entity.lifecycle.in_limbo() {
            continue;
        }

        if entity.death.is_dying() || entity.health.current() == 0 {
            continue;
        }
        if !wide && !entity.seldom.radio_contacts.has_free_or(requester) {
            continue;
        }

        let centre = object_get_coords(entity, terrain);
        if !aircraft
            && !dock_zone_reachable(
                playfield_bounds,
                playfield_size_height,
                &substrate.entities,
                interner,
                zone_grid,
                terrain,
                rules,
                requester,
                centre,
            )
        {
            continue;
        }
        if crate::sim::radio::transmit_object_message(
            &mut *substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            session.binary_frame(),
            &mut *lifecycle_test_events,
            requester,
            sid,
            crate::sim::radio::RadioMessage::CanEnter,
            crate::sim::radio::RadioPayload::docking_query(ignore_dock_capacity),
            rules,
        ) != crate::sim::radio::RadioResponse::Roger
        {
            continue;
        }
        let distance = crate::util::native_coord::squared_xy_distance_for_map(
            [own_x, own_y],
            [centre.x, centre.y],
            rules.ares(),
            session.map_exceeds_original_size(),
        );
        if nearest == -1 || distance < nearest || production.is_primary_factory(sid) {
            found = Some(sid);
            nearest = distance;
        }
    }
    found.map(|found| (found, nearest))
}

fn dock_zone_reachable(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    entities: &EntityStore,
    interner: &StringInterner,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    requester: u64,
    building: crate::sim::components::DriveCoord,
) -> bool {
    let (Some(terrain), Some(reach)) = (
        resolved_terrain,
        crate::sim::miner::ore_scan::harvest_reach(
            entities,
            interner,
            resolved_terrain,
            rules,
            requester,
        ),
    ) else {
        return true;
    };

    let cell = crate::util::lepton::lepton_to_cell_packed;
    reach
        .reaches(
            playfield_bounds,
            playfield_size_height,
            zone_grid,
            &crate::map::resolved_terrain::NativeCellQuery::canonical(terrain),
            (cell(building.x), cell(building.y)),
        )
        .unwrap_or(true)
}

pub(crate) fn assign_miner_cell_destination(
    sim: &mut Simulation,
    rules: &RuleSet,
    entity_id: u64,
    target: (u16, u16),
    frame_effects: &mut FrameEffects<'_>,
) {
    if let Some(terrain) = sim.resolved_terrain.as_ref() {
        terrain.native_cell_identity((target.0 as i16, target.1 as i16));
    }
    if let Err(cause) = sim.assign_destination_represented(
        entity_id,
        Some(crate::sim::components::NavTargetRef::cell(
            target.0, target.1,
        )),
        rules,
        frame_effects,
    ) {
        log::warn!("Miner destination {entity_id}: {cause}");
    }
}

pub(crate) fn count_purifiers_for_owner(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    owner: InternedId,
) -> i32 {
    entities
        .owned_ids(owner, EntityCategory::Structure)
        .iter()
        .filter_map(|&id| entities.get(id))
        .filter(|e| counts_as_purifier(interner, rules, e))
        .count() as i32
}

pub(crate) fn counts_as_purifier(
    interner: &StringInterner,
    rules: &RuleSet,
    e: &crate::sim::game_entity::GameEntity,
) -> bool {

    !e.death.is_dying()
        && !e.lifecycle.in_limbo()
        && !e.building_up()
        && e.category() == EntityCategory::Structure
        && interner
            .object_type(e.type_ref(), rules)
            .is_some_and(|obj| obj.ore_purifier)
}

pub(crate) fn effective_purifier_count(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    rules: &RuleSet,
    refinery_owner: InternedId,
) -> i32 {
    let real = count_purifiers_for_owner(entities, interner, rules, refinery_owner);

    let Some(house) = houses.get(&refinery_owner) else {
        return real;
    };
    if house.is_human() || !session.rule_policy().uses_ai_economy() {
        return real;
    }
    let table = rules.general.ai_virtual_purifiers;
    let virtual_count = table[house.difficulty().table_index()];
    real.wrapping_add(virtual_count)
}

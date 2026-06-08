use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::command::{
    ArchiveRecord, BUILDING_OFF_LINE_OPCODE, BUILDING_ON_LINE_OPCODE, BuildingOnLineRecord,
    COMMAND_RECORD_LEN, Command, CommandEnvelope, CommandRecord, CycleProducerRecord, DeployRecord,
    ExitRecord, GameSpeedRecord, MegaMissionOrder, MegaMissionRecord, MegaMissionTarget,
    ObjectAction, ObjectActionRecord, PaidSuperAction, PaidSuperRecord, PlaceRecord,
    ProductionEvent, ProductionRecord, RepairRecord, ScatterRecord, SellWallAtCellRecord,
    SpecialPlaceRecord, StopRecord,
};
use crate::sim::control_authority::CommandCapability;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionType;
use crate::sim::movement::ground_pose::object_navigation_cell;
use crate::sim::movement::infantry_action::infantry_cheer;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::production::ProductionState;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::frame_effects::client_world;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::sim_map_services::cell_grid;
use crate::sim::world::sim_state_access::control_scope_for_source;
use crate::sim::world::world_commands::admission::admitted_grant_source_owner;
use crate::sim::world::world_commands::admission::can_issue_local_command;
use crate::sim::world::world_commands::admission::local_grant_source;
use crate::sim::world::world_orders::control_projection;
use crate::sim::world::world_orders::local_techno_controllable;
use crate::sim::world::world_orders::local_techno_is_active;
use crate::sim::world::{FrameEffects, SimSoundEvent, Simulation};
use crate::sim::{combat, production};
use std::borrow::Cow;

pub(crate) fn house_cheer(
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
    super_weapons: &SuperWeapons,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    owner: crate::sim::intern::InternedId,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let count = substrate.entities.techno_registry_len();
    for ordinal in 0..count {
        let Some(id) = substrate.entities.techno_registry_at(ordinal) else {
            continue;
        };
        if substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.owner() == owner)
        {
            infantry_cheer(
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
                id,
                false,
                rules,
            );
        }
    }

    if let Some(sound_id) = rules.general.cheer_sound() {
        sounds.emit(SimSoundEvent::VocCentered {
            sound_id: rules.sound_name(sound_id),
        });
        effects.flush_sound(
            || {
                client_world(
                    session,
                    &*interner,
                    houses,
                    alliances,
                    fog,
                    resolved_terrain.as_ref(),
                    &substrate.entities,
                    &*sounds,
                    super_weapons,
                )
            },
            rules,
        );
    }
}

impl Simulation {

    pub fn encode_cheer_record(
        &self,
        owner: crate::sim::intern::InternedId,
    ) -> Option<CommandRecord> {
        encode_cheer_record(&self.session, &self.houses, owner)
    }
}

pub fn encode_cheer_record(
    session: &ScenarioSession,
    houses: &Houses,
    owner: crate::sim::intern::InternedId,
) -> Option<CommandRecord> {
    let source = if session.has_custom_control_grants() {
        command_sender(session, houses, owner)?
    } else {
        i8::try_from(houses.index_of(owner)?).ok()?
    };
    encode_source_header_event(
        session.binary_frame(),
        source,
        crate::sim::command::CHEER_OPCODE,
    )
}

impl Simulation {

    pub fn scatter_key_command(&self, id: u64, rules: &RuleSet) -> Option<Command> {
        scatter_key_command(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            id,
            rules,
        )
    }
}

pub fn scatter_key_command(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
) -> Option<Command> {
    local_techno_controllable(entities, interner, session, houses, id, rules)
        .then_some(Command::Scatter { entity_id: id })
}

impl Simulation {

    pub fn encode_scatter_record(
        &self,
        command_owner: crate::sim::intern::InternedId,
        entity_id: u64,
    ) -> Option<CommandRecord> {
        encode_scatter_record(
            &self.substrate.entities,
            &self.session,
            &self.houses,
            command_owner,
            entity_id,
        )
    }
}

pub fn encode_scatter_record(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: crate::sim::intern::InternedId,
    entity_id: u64,
) -> Option<CommandRecord> {
    if !houses.contains_key(&command_owner) || entities.get(entity_id).is_none() {
        return None;
    }
    let house_id = command_sender(session, houses, command_owner)?;
    let typed = ScatterRecord {
        house_id,
        frame: session.binary_frame() as i32,
        entity_id: i32::try_from(entity_id).ok()?,
    };
    let mut record = CommandRecord::decode_exact(&[0; COMMAND_RECORD_LEN]).ok()?;
    typed.write_into(&mut record);
    Some(record)
}

impl Simulation {

    pub fn encode_detonate_record(&self, carrier: u64) -> Option<CommandRecord> {
        encode_detonate_record(
            &self.substrate.entities,
            &self.session,
            &self.houses,
            carrier,
        )
    }
}

pub fn encode_detonate_record(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    carrier: u64,
) -> Option<CommandRecord> {
    let house = entities.get(carrier)?.bomb()?.house();
    let typed = crate::sim::command::DetonateRecord {
        house_id: subject_command_sender(session, houses, house, CommandCapability::Tactical)?,
        frame: session.binary_frame() as i32,
        entity_id: i32::try_from(carrier).ok()?,
    };
    let mut record = CommandRecord::decode_exact(&[0; COMMAND_RECORD_LEN]).ok()?;
    typed.write_into(&mut record);
    Some(record)
}

impl Simulation {

    pub fn encode_stop_record(
        &self,
        command_owner: InternedId,
        entity_id: u64,
    ) -> Option<CommandRecord> {
        encode_stop_record(&self.session, &self.houses, command_owner, entity_id)
    }
}

pub fn encode_stop_record(
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: InternedId,
    entity_id: u64,
) -> Option<CommandRecord> {
    let entity_id = i32::try_from(entity_id).ok()?;
    let mut record = encode_header_event(
        session,
        houses,
        command_owner,
        crate::sim::command::IDLE_OPCODE,
    )?;
    StopRecord {
        house_id: record.house_id(),
        frame: record.frame_stamp(),
        entity_id,
    }
    .write_into(&mut record);
    Some(record)
}

impl Simulation {

    pub fn encode_deploy_record(
        &self,
        command_owner: InternedId,
        entity_id: u64,
    ) -> Option<CommandRecord> {
        encode_deploy_record(&self.session, &self.houses, command_owner, entity_id)
    }
}

pub fn encode_deploy_record(
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: InternedId,
    entity_id: u64,
) -> Option<CommandRecord> {
    let mut record = encode_header_event(
        session,
        houses,
        command_owner,
        crate::sim::command::DEPLOY_OPCODE,
    )?;
    DeployRecord {
        house_id: record.house_id(),
        frame: record.frame_stamp(),
        entity_id: i32::try_from(entity_id).ok()?,
    }
    .write_into(&mut record);
    Some(record)
}

impl Simulation {

    pub fn encode_repair_record(
        &self,
        command_owner: InternedId,
        entity_id: u64,
    ) -> Option<CommandRecord> {
        encode_repair_record(&self.session, &self.houses, command_owner, entity_id)
    }
}

pub fn encode_repair_record(
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: InternedId,
    entity_id: u64,
) -> Option<CommandRecord> {
    let mut record = encode_header_event(
        session,
        houses,
        command_owner,
        crate::sim::command::REPAIR_OPCODE,
    )?;
    RepairRecord {
        house_id: record.house_id(),
        frame: record.frame_stamp(),
        entity_id: i32::try_from(entity_id).ok()?,
    }
    .write_into(&mut record);
    Some(record)
}

impl Simulation {

    pub fn encode_object_action_record(
        &self,
        owner: InternedId,
        command: &Command,
    ) -> Option<CommandRecord> {
        encode_object_action_record(&self.session, &self.houses, owner, command)
    }
}

pub fn encode_object_action_record(
    session: &ScenarioSession,
    houses: &Houses,
    owner: InternedId,
    command: &Command,
) -> Option<CommandRecord> {
    let (entity, action) = match *command {
        Command::SellBuilding { entity_id } => (entity_id, ObjectAction::Sell),
        Command::TogglePrimaryFactory { entity_id } => (entity_id, ObjectAction::Primary),
        Command::EjectBunker { bunker_id } => (bunker_id, ObjectAction::EjectBunker),
        _ => return None,
    };
    let mut record = encode_header_event(session, houses, owner, action.opcode())?;
    ObjectActionRecord {
        house_id: record.house_id(),
        frame: record.frame_stamp(),
        entity_id: i32::try_from(entity).ok()?,
        action,
    }
    .write_into(&mut record);
    Some(record)
}

impl Simulation {

    pub fn encode_game_speed_record(&self, owner: InternedId, speed: u8) -> Option<CommandRecord> {
        encode_game_speed_record(&self.session, &self.houses, owner, speed)
    }
}

pub fn encode_game_speed_record(
    session: &ScenarioSession,
    houses: &Houses,
    owner: InternedId,
    speed: u8,
) -> Option<CommandRecord> {
    let header = encode_header_event(
        session,
        houses,
        owner,
        crate::sim::command::GAME_SPEED_OPCODE,
    )?;
    GameSpeedRecord {
        house_id: header.house_id(),
        frame: header.frame_stamp(),
        speed: i32::from(speed),
    }
    .encode()
    .ok()
}

impl Simulation {

    pub fn encode_cycle_producer_record(
        &self,
        owner: InternedId,
        category: production::ProductionCategory,
    ) -> Option<CommandRecord> {
        encode_cycle_producer_record(&self.session, &self.houses, owner, category)
    }
}

pub fn encode_cycle_producer_record(
    session: &ScenarioSession,
    houses: &Houses,
    owner: InternedId,
    category: production::ProductionCategory,
) -> Option<CommandRecord> {
    let header = encode_header_event(
        session,
        houses,
        owner,
        crate::sim::command::JIM_CYCLE_PRODUCER_OPCODE,
    )?;
    CycleProducerRecord {
        house_id: header.house_id(),
        frame: header.frame_stamp(),
        category,
    }
    .encode()
    .ok()
}

impl Simulation {

    pub fn encode_superweapon_record(
        &self,
        owner: InternedId,
        command: &Command,
        rules: &RuleSet,
    ) -> Option<CommandRecord> {
        encode_superweapon_record(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.interner,
            &self.session,
            &self.houses,
            self.resolved_terrain.as_ref(),
            owner,
            command,
            rules,
        )
    }
}

pub fn encode_superweapon_record(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    owner: InternedId,
    command: &Command,
    rules: &RuleSet,
) -> Option<CommandRecord> {
    let header = encode_header_event(session, houses, owner, SpecialPlaceRecord::OPCODE)?;
    let index = |id| i32::try_from(rules.super_weapon_index(interner.resolve(id))?).ok();
    let (selection, action, cell) = match *command {
        Command::LaunchSuperWeapon {
            sw_type_id,
            target_rx,
            target_ry,
        } => {
            if target_rx >= cell_grid(playfield_bounds, playfield_size_height, terrain).side()
                || target_ry >= cell_grid(playfield_bounds, playfield_size_height, terrain).side()
            {
                return None;
            }
            return SpecialPlaceRecord {
                house_id: header.house_id(),
                frame: header.frame_stamp(),
                type_index: index(sw_type_id)?,
                cell: (
                    i16::try_from(target_rx).ok()?,
                    i16::try_from(target_ry).ok()?,
                ),
            }
            .encode()
            .ok();
        }
        Command::BeginPaidSuperWeapon {
            selection,
            target_rx,
            target_ry,
        } => (selection, PaidSuperAction::Begin, (target_rx, target_ry)),
        Command::CompletePaidSuperWeapon {
            selection,
            target_rx,
            target_ry,
        } => (selection, PaidSuperAction::Complete, (target_rx, target_ry)),
        Command::CancelPaidSuperWeapon { selection } => {
            (selection, PaidSuperAction::Cancel, (0, 0))
        }
        _ => return None,
    };

    let side = cell_grid(playfield_bounds, playfield_size_height, terrain).side();
    if action != PaidSuperAction::Cancel && (cell.0 >= side || cell.1 >= side) {
        return None;
    }
    PaidSuperRecord {
        house_id: header.house_id(),
        frame: header.frame_stamp(),
        action,
        source: index(selection.source)?,
        destination: index(selection.destination)?,
        sequence: selection.sequence,
        cell: (i16::try_from(cell.0).ok()?, i16::try_from(cell.1).ok()?),
    }
    .encode()
}


pub(in crate::sim::world) fn superweapon_command_from_record(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    record: &CommandRecord,
    rules: &RuleSet,
) -> Option<(InternedId, Command)> {
    let (owner, record) = house_command_record(session, houses, record)?;
    let record = record.as_ref();
    let type_id = |index| interner.get(rules.super_weapon_order.get(usize::try_from(index).ok()?)?);
    if let Some(event) = SpecialPlaceRecord::decode(record) {
        if !(0..cell_grid(playfield_bounds, playfield_size_height, terrain).side() as i16)
            .contains(&event.cell.0)
            || !(0..cell_grid(playfield_bounds, playfield_size_height, terrain).side() as i16)
                .contains(&event.cell.1)
        {
            return None;
        }
        return Some((
            owner,
            Command::LaunchSuperWeapon {
                sw_type_id: type_id(event.type_index)?,
                target_rx: u16::try_from(event.cell.0).ok()?,
                target_ry: u16::try_from(event.cell.1).ok()?,
            },
        ));
    }
    let event = PaidSuperRecord::decode(record)?;
    let side = cell_grid(playfield_bounds, playfield_size_height, terrain).side() as i16;
    if event.action != PaidSuperAction::Cancel
        && (!(0..side).contains(&event.cell.0) || !(0..side).contains(&event.cell.1))
    {
        return None;
    }
    let selection = crate::sim::superweapon::PaidSuperWeaponSelection {
        source: type_id(event.source)?,
        destination: type_id(event.destination)?,
        sequence: event.sequence,
    };
    Some((
        owner,
        match event.action {
            PaidSuperAction::Begin => Command::BeginPaidSuperWeapon {
                selection,
                target_rx: event.cell.0 as u16,
                target_ry: event.cell.1 as u16,
            },
            PaidSuperAction::Complete => Command::CompletePaidSuperWeapon {
                selection,
                target_rx: event.cell.0 as u16,
                target_ry: event.cell.1 as u16,
            },
            PaidSuperAction::Cancel => Command::CancelPaidSuperWeapon { selection },
        },
    ))
}

pub(in crate::sim::world) fn encode_archive_record(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    entity_id: u64,
    target: MegaMissionTarget,
) -> Option<CommandRecord> {
    let actor = entities.get(entity_id)?;
    let sender =
        subject_command_sender(session, houses, actor.owner(), CommandCapability::Tactical)?;
    let mut record = encode_source_header_event(
        session.binary_frame(),
        sender,
        crate::sim::command::ARCHIVE_OPCODE,
    )?;
    ArchiveRecord {
        house_id: record.house_id(),
        frame: record.frame_stamp(),
        entity_id: i32::try_from(entity_id).ok()?,
        target,
    }
    .write_into(&mut record)
    .ok()?;
    Some(record)
}

impl Simulation {

    pub fn encode_production_record(
        &self,
        command_owner: InternedId,
        event: ProductionEvent,
        type_id: InternedId,
        rules: &RuleSet,
    ) -> Option<CommandRecord> {
        encode_production_record(
            &self.interner,
            &self.session,
            &self.houses,
            command_owner,
            event,
            type_id,
            rules,
        )
    }
}

pub fn encode_production_record(
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: InternedId,
    event: ProductionEvent,
    type_id: InternedId,
    rules: &RuleSet,
) -> Option<CommandRecord> {
    let selection =
        production::ProductionSelection::for_type(rules, interner.object_type(type_id, rules)?)?;
    encode_selected_production_record(session, houses, command_owner, event, selection)
}

pub fn encode_selected_production_record(
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: InternedId,
    event: ProductionEvent,
    selection: production::ProductionSelection,
) -> Option<CommandRecord> {
    let mut record = encode_header_event(session, houses, command_owner, event.opcode())?;
    ProductionRecord {
        house_id: record.house_id(),
        frame: record.frame_stamp(),
        event,
        rtti: selection.rtti,
        type_index: selection.type_index,
        naval: u32::from(selection.naval),
    }
    .write_into(&mut record);
    Some(record)
}

impl Simulation {

    pub fn encode_place_building_record(
        &self,
        command_owner: InternedId,
        type_id: InternedId,
        cell: (u16, u16),
        rules: &RuleSet,
    ) -> Option<CommandRecord> {
        encode_place_building_record(
            &self.interner,
            &self.session,
            &self.houses,
            command_owner,
            type_id,
            cell,
            rules,
        )
    }
}

pub fn encode_place_building_record(
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: InternedId,
    type_id: InternedId,
    cell: (u16, u16),
    rules: &RuleSet,
) -> Option<CommandRecord> {
    let object = interner.object_type(type_id, rules)?;
    if object.category != crate::rules::object_type::ObjectCategory::Building {
        return None;
    }
    let selection = production::ProductionSelection::for_type(rules, object)?;
    encode_place_record(
        session,
        houses,
        command_owner,
        production::ProductionSelection {
            rtti: selection.object_rtti(),
            ..selection
        },
        cell,
    )
}

pub fn encode_place_mobile_record(
    interner: &StringInterner,
    production_state: &ProductionState,
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: InternedId,
    category: production::ProductionCategory,
    rules: &RuleSet,
) -> Option<CommandRecord> {
    let held = production_state
        .factories()
        .view(command_owner, category)?
        .complete_object()?;
    let object =
        interner.object_type_in_category(held.type_id, category.object_category(), rules)?;
    if object.category == crate::rules::object_type::ObjectCategory::Building {
        return None;
    }
    let selection = production::ProductionSelection::for_type(rules, object)?;
    encode_place_record(
        session,
        houses,
        command_owner,
        production::ProductionSelection {
            rtti: selection.object_rtti(),
            type_index: -1,
            ..selection
        },
        (0, 0),
    )
}

impl Simulation {

    pub fn encode_place_record(
        &self,
        command_owner: InternedId,
        selection: production::ProductionSelection,
        cell: (u16, u16),
    ) -> Option<CommandRecord> {
        encode_place_record(&self.session, &self.houses, command_owner, selection, cell)
    }
}

pub fn encode_place_record(
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: InternedId,
    selection: production::ProductionSelection,
    cell: (u16, u16),
) -> Option<CommandRecord> {
    let mut record = encode_header_event(
        session,
        houses,
        command_owner,
        crate::sim::command::PLACE_OPCODE,
    )?;
    PlaceRecord {
        house_id: record.house_id(),
        frame: record.frame_stamp(),
        rtti: selection.rtti,
        type_index: selection.type_index,
        naval: u32::from(selection.naval),
        x: cell.0 as i16,
        y: cell.1 as i16,
    }
    .write_into(&mut record);
    Some(record)
}

impl Simulation {

    pub fn area_guard_key_command(&self, id: u64, rules: &RuleSet) -> Option<Command> {
        area_guard_key_command(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            id,
            rules,
        )
    }
}

pub fn area_guard_key_command(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    rules: &RuleSet,
) -> Option<Command> {
    let actor = entities.get(id)?;
    let control = control_projection(session, houses);
    let player_can_order_actor = control
        .local_command_house()
        .is_some_and(|player| control.can_order_from(actor.owner(), player));

    if rules.ares()
        && (!player_can_order_actor
            || !local_techno_controllable(entities, interner, session, houses, id, rules))
    {
        return None;
    }
    if actor.category() == EntityCategory::Structure {
        return None;
    }
    let ordinary = local_techno_controllable(entities, interner, session, houses, id, rules)
        && local_techno_is_active(entities, interner, session, houses, id, rules);
    let mut miner = actor.category() == EntityCategory::Unit
        && (actor.slave_manager().is_some() || actor.is_harvester());

    if rules.npatch_fixes() && miner && !player_can_order_actor {
        miner = false;
    }
    if !ordinary && !miner {
        return None;
    }

    let (x, y) = object_navigation_cell(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        terrain,
        id,
        rules,
    )
    .map_err(|cause| log::warn!("Area Guard input refused for {id}: {cause}"))
    .ok()?;
    let command = Command::Guard {
        entity_id: id,
        target: Some(combat::TargetKind::Cell(x as u16, y as u16)),
    };
    can_issue_local_command(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        entities,
        interner,
        session,
        houses,
        terrain,
        overlays,
        &command,
        rules,
    )
    .then_some(command)
}

impl Simulation {

    pub fn encode_megamission_record(
        &self,
        command_owner: crate::sim::intern::InternedId,
        command: &Command,
    ) -> Option<CommandRecord> {
        encode_megamission_record(
            &self.substrate.entities,
            &self.session,
            &self.houses,
            command_owner,
            command,
        )
    }
}

pub fn encode_megamission_record(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: crate::sim::intern::InternedId,
    command: &Command,
) -> Option<CommandRecord> {
    let token = |target: Option<combat::TargetKind>| -> Option<MegaMissionTarget> {
        Some(match target {
            None => MegaMissionTarget::Null,
            Some(combat::TargetKind::Cell(x, y)) => MegaMissionTarget::Cell {
                x: x as i16,
                y: y as i16,
            },
            Some(combat::TargetKind::Entity(id)) => MegaMissionTarget::Object {
                id: i32::try_from(id).ok()?,
            },
        })
    };
    let (source_id, order) = match *command {
        Command::Attack {
            attacker_id,
            target_id,
        } => (
            attacker_id,
            MegaMissionOrder::Attack {
                target: token(Some(combat::TargetKind::Entity(target_id)))?,
            },
        ),
        Command::ForceAttackCell {
            attacker_id,
            target_rx,
            target_ry,
        } => (
            attacker_id,
            MegaMissionOrder::Attack {
                target: token(Some(combat::TargetKind::Cell(target_rx, target_ry)))?,
            },
        ),
        Command::AttackMove {
            entity_id,
            target,
            destination,
        } => (
            entity_id,
            MegaMissionOrder::AttackMove {
                target: token(target)?,
                destination: token(destination)?,
            },
        ),
        Command::Move {
            entity_id,
            target_rx,
            target_ry,
        } => (
            entity_id,

            MegaMissionOrder::Move {
                target_x: target_rx as i16,
                target_y: target_ry as i16,
            },
        ),
        Command::MoveToObject {
            entity_id,
            target_id,
        } => (
            entity_id,
            MegaMissionOrder::MoveToObject {
                id: i32::try_from(target_id).ok()?,
            },
        ),
        Command::Guard { entity_id, target } => {
            let post = token(target)?;
            (entity_id, MegaMissionOrder::AreaGuard { post })
        }
        Command::PlantC4 {
            attacker_id,
            target_building_id,
        } => (
            attacker_id,
            MegaMissionOrder::Mission {
                target: MegaMissionTarget::Null,
                mission: MissionType::Sabotage,
                destination: token(Some(combat::TargetKind::Entity(target_building_id)))?,
            },
        ),
        Command::CaptureBuilding {
            engineer_id,
            target_building_id,
        } => (
            engineer_id,
            MegaMissionOrder::Mission {
                target: MegaMissionTarget::Null,
                mission: MissionType::Capture,
                destination: token(Some(combat::TargetKind::Entity(target_building_id)))?,
            },
        ),
        Command::UnloadPassengers { transport_id } => (
            transport_id,
            MegaMissionOrder::Mission {
                target: if entities
                    .get(transport_id)
                    .is_some_and(|actor| actor.category() == EntityCategory::Structure)
                {
                    MegaMissionTarget::Object {
                        id: i32::try_from(transport_id).ok()?,
                    }
                } else {
                    MegaMissionTarget::Null
                },
                mission: MissionType::Unload,
                destination: MegaMissionTarget::Null,
            },
        ),
        Command::ToggleInfantryDeploy { entity_id } | Command::DeployMcv { entity_id } => (
            entity_id,
            MegaMissionOrder::Mission {
                target: MegaMissionTarget::Null,
                mission: MissionType::Unload,
                destination: MegaMissionTarget::Null,
            },
        ),
        Command::MegaMission {
            entity_id,
            mission,
            target,
            destination,
        } => (
            entity_id,
            MegaMissionOrder::Mission {
                mission,
                target: token(target)?,
                destination: token(destination)?,
            },
        ),
        _ => return None,
    };
    if !houses.contains_key(&command_owner) || entities.get(source_id).is_none() {
        return None;
    }
    let house_id = command_sender(session, houses, command_owner)?;
    let typed = MegaMissionRecord {
        auxiliary: MegaMissionTarget::Null,
        house_id,
        frame: session.binary_frame() as i32,
        source_id: i32::try_from(source_id).ok()?,
        order,
    };
    let mut record = CommandRecord::decode_exact(&[0; COMMAND_RECORD_LEN]).ok()?;
    typed.write_into(&mut record).ok()?;
    Some(record)
}

impl Simulation {

    pub fn encode_sell_wall_at_cell_record(
        &self,
        command_owner: crate::sim::intern::InternedId,
        x: i16,
        y: i16,
    ) -> Option<CommandRecord> {
        encode_sell_wall_at_cell_record(&self.session, &self.houses, command_owner, x, y)
    }
}

pub fn encode_sell_wall_at_cell_record(
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: crate::sim::intern::InternedId,
    x: i16,
    y: i16,
) -> Option<CommandRecord> {
    if !houses.contains_key(&command_owner) {
        return None;
    }
    let house_id = command_sender(session, houses, command_owner)?;
    SellWallAtCellRecord {
        house_id,
        frame: session.binary_frame(),
        x,
        y,
    }
    .encode()
    .ok()
}

impl Simulation {

    pub fn encode_ares_trench_redirect_record(
        &self,
        source_id: u64,
        (x, y): (u16, u16),
    ) -> Option<CommandRecord> {
        encode_ares_trench_redirect_record(
            &self.substrate.entities,
            &self.session,
            &self.houses,
            source_id,
            (x, y),
        )
    }
}

pub fn encode_ares_trench_redirect_record(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    source_id: u64,
    (x, y): (u16, u16),
) -> Option<CommandRecord> {
    let owner = entities.get(source_id)?.owner();
    let house_id = subject_command_sender(session, houses, owner, CommandCapability::Tactical)?;
    crate::sim::command::AresTrenchRedirectRecord::encode_cell(
        house_id,
        session.binary_frame() as i32,
        (i16::try_from(x).ok()?, i16::try_from(y).ok()?),
        i32::try_from(source_id).ok()?,
    )
    .ok()
}

impl Simulation {

    pub fn encode_exit_record(
        &self,
        command_owner: crate::sim::intern::InternedId,
    ) -> Option<CommandRecord> {
        encode_exit_record(&self.session, &self.houses, command_owner)
    }
}

pub fn encode_exit_record(
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: crate::sim::intern::InternedId,
) -> Option<CommandRecord> {
    encode_header_event(
        session,
        houses,
        command_owner,
        crate::sim::command::EXIT_OPCODE,
    )
}

pub fn encode_options_record(
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: InternedId,
) -> Option<CommandRecord> {
    encode_header_event(
        session,
        houses,
        command_owner,
        crate::sim::command::OPTIONS_OPCODE,
    )
}

impl Simulation {
    pub fn encode_latency_fudge_record(
        &self,
        command_owner: InternedId,
        value: i32,
    ) -> Option<CommandRecord> {
        encode_latency_fudge_record(&self.session, &self.houses, command_owner, value)
    }
}

pub fn encode_latency_fudge_record(
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: InternedId,
    value: i32,
) -> Option<CommandRecord> {
    encode_int_event(
        session,
        houses,
        command_owner,
        crate::sim::command::LATENCY_FUDGE_OPCODE,
        value,
    )
}

impl Simulation {

    pub fn encode_destruct_record(
        &self,
        command_owner: crate::sim::intern::InternedId,
    ) -> Option<CommandRecord> {
        encode_destruct_record(&self.session, &self.houses, command_owner)
    }
}

pub fn encode_destruct_record(
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: crate::sim::intern::InternedId,
) -> Option<CommandRecord> {
    encode_header_event(
        session,
        houses,
        command_owner,
        crate::sim::command::DESTRUCT_OPCODE,
    )
}

impl Simulation {

    pub fn encode_remove_player_record(
        &self,
        command_owner: crate::sim::intern::InternedId,
        source: i32,
    ) -> Option<CommandRecord> {
        encode_remove_player_record(&self.session, &self.houses, command_owner, source)
    }
}

pub fn encode_remove_player_record(
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: crate::sim::intern::InternedId,
    source: i32,
) -> Option<CommandRecord> {
    encode_int_event(
        session,
        houses,
        command_owner,
        crate::sim::command::REMOVE_PLAYER_OPCODE,
        source,
    )
}

impl Simulation {

    pub fn encode_ally_record(
        &self,
        command_owner: crate::sim::intern::InternedId,
        house_index: i32,
    ) -> Option<CommandRecord> {
        encode_ally_record(&self.session, &self.houses, command_owner, house_index)
    }
}

pub fn encode_ally_record(
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: crate::sim::intern::InternedId,
    house_index: i32,
) -> Option<CommandRecord> {
    encode_int_event(
        session,
        houses,
        command_owner,
        crate::sim::command::ALLY_OPCODE,
        house_index,
    )
}

impl Simulation {

}

fn encode_int_event(
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: crate::sim::intern::InternedId,
    opcode: u8,
    value: i32,
) -> Option<CommandRecord> {
    let mut record = encode_header_event(session, houses, command_owner, opcode)?;
    record.payload_mut()[..4].copy_from_slice(&value.to_le_bytes());
    Some(record)
}

fn encode_header_event(
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: crate::sim::intern::InternedId,
    opcode: u8,
) -> Option<CommandRecord> {
    if !houses.contains_key(&command_owner) {
        return None;
    }
    encode_source_header_event(
        session.binary_frame(),
        command_sender(session, houses, command_owner)?,
        opcode,
    )
}

fn encode_source_header_event(binary_frame: u32, source: i8, opcode: u8) -> Option<CommandRecord> {
    CommandRecord::encode(opcode, i32::from(source), binary_frame as i32, &[]).ok()
}

fn subject_command_sender(
    session: &ScenarioSession,
    houses: &Houses,
    subject: InternedId,
    capability: CommandCapability,
) -> Option<i8> {
    if !session.has_custom_control_grants() {
        return command_sender(session, houses, subject);
    }
    let (source, _) = local_grant_source(session, houses)?;
    control_scope_for_source(session, houses, source, subject)
        .permits(capability)
        .then_some(source)
}

pub(crate) fn command_sender(
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: InternedId,
) -> Option<i8> {
    if session.has_custom_control_grants() {
        let (source, primary) = local_grant_source(session, houses)?;
        return (command_owner == primary).then_some(source);
    }
    if let Some(source) = session.local_shared_house_source()
        && control_projection(session, houses).local_command_house() == Some(command_owner)
    {
        return Some(source);
    }
    houses
        .index_of(command_owner)
        .and_then(|index| i8::try_from(index).ok())
}

pub(crate) fn command_sender_owner(
    session: &ScenarioSession,
    houses: &Houses,
    sender: i8,
) -> Option<InternedId> {
    let index = session.network_source_house(sender)?;
    houses.order().get(index).copied()
}

pub(in crate::sim::world) fn house_command_record<'a>(
    session: &ScenarioSession,
    houses: &Houses,
    record: &'a CommandRecord,
) -> Option<(InternedId, Cow<'a, CommandRecord>)> {
    if record.opcode() != crate::sim::command::TARGET_HOUSE_OPCODE {
        let owner = command_sender_owner(session, houses, record.house_id())?;
        return Some((owner, Cow::Borrowed(record)));
    }
    let requested = crate::sim::command::TargetHouseRecord::decode(record)?;
    let owner = *houses.order().get(usize::from(requested.target_house))?;
    let source = record.house_id();
    admitted_grant_source_owner(session, houses, source)?;
    control_scope_for_source(session, houses, source, owner)
        .permits(CommandCapability::FullControl)
        .then_some((owner, Cow::Owned(requested.command)))
}

pub(super) fn house_keeps_other_sender(
    session: &ScenarioSession,
    houses: &Houses,
    owner: InternedId,
    sender: i8,
) -> bool {
    let (Some(timing), Some(house)) = (session.network_command_timing(), houses.index_of(owner))
    else {
        return false;
    };
    session
        .network_sources(houses.order().len())
        .any(|(other, other_house)| {
            other_house == house && other != sender && timing.admits_source(other)
        })
}

pub(super) fn executing_sender(
    session: &ScenarioSession,
    houses: &Houses,
    sender: Option<i8>,
    owner: InternedId,
) -> Option<i8> {
    match (session.execution_topology().is_lockstep(), sender) {
        (true, Some(source)) => Some(source),
        (true, None) if session.shares_houses() => None,
        (false, Some(_) | None) | (true, None) => houses
            .index_of(owner)
            .and_then(|index| i8::try_from(index).ok()),
    }
}

impl Simulation {

    pub fn local_house_has_teammate(&self) -> bool {
        local_house_has_teammate(&self.session, &self.houses)
    }
}

pub fn local_house_has_teammate(session: &ScenarioSession, houses: &Houses) -> bool {
    match (session.local_shared_house_source(), session.current_house()) {
        (Some(sender), Some(owner)) => house_keeps_other_sender(session, houses, owner, sender),
        _ => false,
    }
}

impl Simulation {

    pub fn decode_native_command_record(
        &self,
        record: &CommandRecord,
        execute_tick: u64,
    ) -> Option<CommandEnvelope> {
        decode_native_command_record(
            &self.substrate.entities,
            &self.session,
            &self.houses,
            record,
            execute_tick,
        )
    }
}

pub fn decode_native_command_record(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    record: &CommandRecord,
    execute_tick: u64,
) -> Option<CommandEnvelope> {
    let owner = command_sender_owner(session, houses, record.house_id())?;
    let envelope = |command| Some(CommandEnvelope::new(owner, execute_tick, command));
    let raw = || {
        envelope(Command::SynchronizedRecord {
            record: record.clone(),
        })
    };
    if let Some(event) = RepairRecord::decode(record) {
        let entity_id = u64::try_from(event.entity_id).ok()?;
        return envelope(Command::ToggleRepair { entity_id });
    }
    if let Some(event) = ArchiveRecord::decode(record) {

        let entity_id = u64::try_from(event.entity_id).ok()?;
        return match event.target {

            MegaMissionTarget::Cell { x, y } => envelope(Command::SetRally {
                rx: x as u16,
                ry: y as u16,
                producer_ids: vec![entity_id],
            }),
            MegaMissionTarget::Object { id } if id >= 0 => envelope(Command::ArchiveObject {
                entity_id,
                target_id: id as u64,
            }),
            _ => raw(),
        };
    }
    if let Some(event) = ObjectActionRecord::decode(record) {
        let entity_id = u64::try_from(event.entity_id).ok()?;
        return envelope(match event.action {
            ObjectAction::Sell => Command::SellBuilding { entity_id },
            ObjectAction::Primary => Command::TogglePrimaryFactory { entity_id },
            ObjectAction::EjectBunker => Command::EjectBunker {
                bunker_id: entity_id,
            },
        });
    }
    if let Some(event) = CycleProducerRecord::decode(record) {
        return envelope(Command::CycleProducerFocus {
            category: event.category,
        });
    }

    if crate::sim::command::AresTrenchRedirectRecord::decode(record).is_some() {
        return raw();
    }

    if crate::sim::command::DetonateRecord::decode(record).is_some() {
        return raw();
    }
    if ProductionRecord::decode(record).is_some()
        || PlaceRecord::decode(record).is_some()
        || SpecialPlaceRecord::decode(record).is_some()
        || PaidSuperRecord::decode(record).is_some()
        || record.opcode() == crate::sim::command::TARGET_HOUSE_OPCODE
    {

        return raw();
    }
    if let Some(typed) = DeployRecord::decode(record) {
        let entity_id = u64::try_from(typed.entity_id).ok()?;
        entities.get(entity_id)?;
        return envelope(Command::DeployMcv { entity_id });
    }
    if record.opcode() == crate::sim::command::OPTIONS_OPCODE {
        return envelope(Command::OpenOptions);
    }
    if record.opcode() == crate::sim::command::LATENCY_FUDGE_OPCODE {
        return envelope(Command::SetLatencyFudge {
            value: i32::from_le_bytes(record.payload_field::<0, 4>()),
        });
    }

    if matches!(record.opcode(), 0x2A..=0x2C)
        || matches!(MegaMissionRecord::planning_flag(record), Some(1 | 2))
    {
        return envelope(Command::PlanningRecord {
            record: record.clone(),
        });
    }
    if let Some(typed) = StopRecord::decode(record) {
        let entity_id = u64::try_from(typed.entity_id).ok()?;
        entities.get(entity_id)?;
        return envelope(Command::Stop { entity_id });
    }
    if let Some(typed) = ScatterRecord::decode(record) {
        let entity_id = u64::try_from(typed.entity_id).ok()?;
        entities.get(entity_id)?;
        return envelope(Command::Scatter { entity_id });
    }
    if let Some(typed) = MegaMissionRecord::decode(record) {
        let entity_id = u64::try_from(typed.source_id).ok()?;
        entities.get(entity_id)?;

        if typed.auxiliary != MegaMissionTarget::Null {
            return raw();
        }

        let target = |token: MegaMissionTarget| -> Option<Option<combat::TargetKind>> {
            Some(match token {
                MegaMissionTarget::Null => None,
                MegaMissionTarget::Cell { x, y } => {
                    Some(combat::TargetKind::Cell(x as u16, y as u16))
                }
                MegaMissionTarget::Object { id } => {
                    Some(combat::TargetKind::Entity(u64::try_from(id).ok()?))
                }
            })
        };
        let command = match typed.order {
            MegaMissionOrder::Attack {
                target: attack_target,
            } => match target(attack_target)? {

                Some(combat::TargetKind::Entity(target_id)) => Command::Attack {
                    attacker_id: entity_id,
                    target_id,
                },
                Some(combat::TargetKind::Cell(target_rx, target_ry)) => Command::ForceAttackCell {
                    attacker_id: entity_id,
                    target_rx,
                    target_ry,
                },
                None => return None,
            },
            MegaMissionOrder::AttackMove {
                target: attack_target,
                destination,
            } => Command::AttackMove {
                entity_id,
                target: target(attack_target)?,
                destination: target(destination)?,
            },
            MegaMissionOrder::Move { target_x, target_y } => Command::Move {
                entity_id,
                target_rx: target_x as u16,
                target_ry: target_y as u16,
            },
            MegaMissionOrder::MoveToObject { id } => Command::MoveToObject {
                entity_id,
                target_id: u64::try_from(id).ok()?,
            },
            MegaMissionOrder::AreaGuard { post } => Command::Guard {
                entity_id,
                target: target(post)?,
            },
            MegaMissionOrder::Mission {
                mission,
                target: order_target,
                destination,
            } => Command::MegaMission {
                entity_id,
                mission,
                target: target(order_target)?,
                destination: target(destination)?,
            },
        };
        return envelope(command);
    }

    if record.opcode() == crate::sim::command::CHEER_OPCODE {
        return envelope(Command::Cheer);
    }

    if ExitRecord::decode(record).is_some() {
        return envelope(Command::ExitMatch);
    }

    let house_index_event: Option<fn(i32) -> Command> = match record.opcode() {
        crate::sim::command::REMOVE_PLAYER_OPCODE => {
            Some(|source| Command::RemovePlayer { source })
        }
        crate::sim::command::ALLY_OPCODE => Some(|house_index| Command::Ally { house_index }),
        _ => None,
    };
    if let Some(command) = house_index_event {
        let other = i32::from_le_bytes(record.payload_field::<0, 4>());
        return envelope(command(other));
    }

    if record.opcode() == crate::sim::command::DESTRUCT_OPCODE {
        return envelope(Command::Destruct);
    }


    if let Some(typed) = GameSpeedRecord::decode(record) {
        let speed = u8::try_from(typed.speed).ok()?;
        return envelope(Command::LiveGameSpeed { speed });
    }

    if matches!(
        record.opcode(),
        BUILDING_ON_LINE_OPCODE | BUILDING_OFF_LINE_OPCODE
    ) {
        let typed = BuildingOnLineRecord::decode(record)?;
        let entity_id = u64::try_from(typed.entity_id).ok()?;
        entities.get(entity_id)?;
        return envelope(Command::SetBuildingOnLine {
            entity_id,
            on: typed.on,
        });
    }

    let typed = SellWallAtCellRecord::decode(record)?;
    envelope(Command::SellWallAtCell {
        x: typed.x,
        y: typed.y,
    })
}

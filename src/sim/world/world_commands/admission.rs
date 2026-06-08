use super::CommandSubject;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_garrison::ares_trench_redirect_admits;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::command::{
    ArchiveRecord, AresTrenchRedirectRecord, Command, CommandRecord, MegaMissionRecord,
    MegaMissionTarget, SpecialPlaceRecord,
};
use crate::sim::control_authority::{CommandCapability, ControlScope};
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::intern::{InternKey, InternedId};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::Simulation;
use crate::sim::world::command_schedule::local_admitted_command_source;
use crate::sim::world::sim_house_ownership::owner_is_human;
use crate::sim::world::sim_state_access::control_scope_for_source;
use crate::sim::world::world_commands::records::command_sender_owner;
use crate::sim::world::world_commands::records::decode_native_command_record;
use crate::sim::world::world_commands::wall_sale::wall_sale_cell;
use crate::sim::world::world_orders::control_projection;

impl Simulation {

    #[cfg(test)]
    pub(crate) fn entity_owned_by_id(&self, command_owner: &str, stable_id: u64) -> bool {
        entity_owned_by_id(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            command_owner,
            stable_id,
        )
    }
}

#[cfg(test)]
pub(crate) fn entity_owned_by_id(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: &str,
    stable_id: u64,
) -> bool {
    command_entity_allowed(
        entities,
        interner,
        session,
        houses,
        command_owner.into(),
        None,
        stable_id,
        CommandCapability::PrimaryHouse,
    )
}

pub(in crate::sim::world) fn resolve_command_grant_source(
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: InternKey<'_>,
    source: i8,
) -> Option<(i8, InternedId)> {
    let primary = admitted_grant_source_owner(session, houses, source)?;
    interner
        .key_name(command_owner)
        .eq_ignore_ascii_case(interner.resolve(primary))
        .then_some((source, primary))
}

pub(super) fn admitted_grant_source_owner(
    session: &ScenarioSession,
    houses: &Houses,
    source: i8,
) -> Option<InternedId> {
    if !session.execution_topology().is_lockstep()
        || !session.has_custom_control_grants()
        || session
            .network_command_timing()
            .is_some_and(|timing| !timing.admits_source(source))
    {
        return None;
    }
    let primary = command_sender_owner(session, houses, source)?;
    (control_scope_for_source(session, houses, source, primary) == ControlScope::OwnFull)
        .then_some(primary)
}

pub(in crate::sim::world) fn local_grant_source(
    session: &ScenarioSession,
    houses: &Houses,
) -> Option<(i8, InternedId)> {
    if session.watcher() {
        return None;
    }

    let source = local_admitted_command_source(session, houses)?;
    Some((
        source,
        admitted_grant_source_owner(session, houses, source)?,
    ))
}

pub(in crate::sim::world) fn planning_command_actor_allowed(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    source: (i8, InternedId),
    actor: u64,
) -> bool {
    command_entity_allowed(
        entities,
        interner,
        session,
        houses,
        source.1.into(),
        Some(source),
        actor,
        CommandCapability::Tactical,
    )
}

pub(super) fn command_house_allowed(
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: InternKey<'_>,
    granted_source: Option<(i8, InternedId)>,
    subject_house: InternedId,
    capability: CommandCapability,
) -> bool {
    let scope = match granted_source {
        Some((source, _)) => control_scope_for_source(session, houses, source, subject_house),
        None if interner
            .key_name(command_owner)
            .eq_ignore_ascii_case(interner.resolve(subject_house)) =>
        {
            ControlScope::OwnFull
        }
        None => ControlScope::None,
    };
    scope.permits(capability)
}

pub(super) fn command_entity_allowed(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: InternKey<'_>,
    granted_source: Option<(i8, InternedId)>,
    stable_id: u64,
    capability: CommandCapability,
) -> bool {
    entities.get(stable_id).is_some_and(|entity| {
        command_house_allowed(
            interner,
            session,
            houses,
            command_owner,
            granted_source,
            entity.owner(),
            capability,
        )
    })
}

impl Simulation {

    pub fn can_issue_local_command(&self, command: &Command, rules: &RuleSet) -> bool {
        can_issue_local_command(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            command,
            rules,
        )
    }
}

pub fn can_issue_local_command(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    command: &Command,
    rules: &RuleSet,
) -> bool {
    can_issue_local_command_with(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        entities,
        interner,
        session,
        houses,
        terrain,
        overlays,
        &control_projection(session, houses),
        command,
        rules,
    )
}

impl Simulation {
    pub fn can_issue_local_command_with(
        &self,
        control: &super::super::ControlProjection<'_>,
        command: &Command,
        rules: &RuleSet,
    ) -> bool {
        can_issue_local_command_with(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            control,
            command,
            rules,
        )
    }
}

pub fn can_issue_local_command_with(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    control: &super::super::ControlProjection<'_>,
    command: &Command,
    rules: &RuleSet,
) -> bool {
    if !session.has_custom_control_grants()
        || matches!(
            command,
            Command::Select { .. } | Command::MoveFlash { .. } | Command::AssignControlGroup { .. }
        )
    {
        return command_subject_can_receive_order(
            playfield_bounds,
            playfield_size_height,
            occupancy,
            entities,
            interner,
            session,
            houses,
            terrain,
            overlays,
            command,
            rules,
            None,
        );
    }
    let Some((source, primary)) = control.source() else {
        return false;
    };
    let decoded;
    let command = if let Command::SynchronizedRecord { record }
    | Command::PlanningRecord { record } = command
    {
        if record.house_id() != source || super::super::planning::planning_dispatch_record(record) {
            return false;
        }
        let Some(envelope) =
            decode_native_command_record(entities, session, houses, record, session.tick())
        else {
            return false;
        };
        decoded = envelope.payload;
        &decoded
    } else {
        command
    };
    !network_command_actor_foreign(
        playfield_bounds,
        playfield_size_height,
        entities,
        interner,
        session,
        houses,
        terrain,
        overlays,
        primary.into(),
        Some((source, primary)),
        command,
        rules,
        Some(control),
        false,
    ) && command_subject_can_receive_order(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        entities,
        interner,
        session,
        houses,
        terrain,
        overlays,
        command,
        rules,
        Some(source),
    )
}

pub(super) fn command_delegates_yard_redeploy(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    granted_source: Option<(i8, InternedId)>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    granted_source.is_some_and(|(source, _)| {
        entities.get(id).is_some_and(|yard| {
            !owner_is_human(session, houses, yard.owner())
                && interner
                    .object_type(yard.type_ref(), rules)
                    .is_some_and(|object| object.construction_yard)
                && control_scope_for_source(session, houses, source, yard.owner())
                    == ControlScope::FullControl
        })
    })
}

pub(super) fn command_subject_can_receive_order(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    cmd: &Command,
    rules: &RuleSet,
    sender: Option<i8>,
) -> bool {
    let enslaved = |actor| {
        entities
            .get(actor)
            .is_some_and(|entity| entity.seldom.slave.owner().is_some())
    };
    match resolve_command_subject(
        playfield_bounds,
        playfield_size_height,
        entities,
        houses,
        terrain,
        overlays,
        cmd,
        rules,
    ) {
        CommandSubject::Actor(actor, _) => !enslaved(actor),

        CommandSubject::Bunker(bunker) => !entities
            .get(bunker)
            .and_then(|building| building.bunker.occupant())
            .is_some_and(enslaved),
        CommandSubject::Actors(actors, _) => !actors.iter().copied().any(enslaved),

        CommandSubject::Trench(_, event) => ares_trench_redirect_admits(
            occupancy, entities, interner, session, houses, terrain, sender, &event, rules,
        ),
        _ => true,
    }
}

pub(super) fn network_command_actor_foreign(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    command_owner: InternKey<'_>,
    granted_source: Option<(i8, InternedId)>,
    cmd: &Command,
    rules: &RuleSet,
    control: Option<&super::super::ControlProjection<'_>>,
    house_order: bool,
) -> bool {
    if !session.execution_topology().is_lockstep() {
        return false;
    }
    let house_refused = |house, capability| {
        !control
            .and_then(|view| view.permits(house, capability))
            .unwrap_or_else(|| {
                command_house_allowed(
                    interner,
                    session,
                    houses,
                    command_owner,
                    granted_source,
                    house,
                    capability,
                )
            })
    };
    let actor_refused = |actor, capability| {
        entities
            .get(actor)
            .is_some_and(|entity| house_refused(entity.owner(), capability))
    };
    match resolve_command_subject(
        playfield_bounds,
        playfield_size_height,
        entities,
        houses,
        terrain,
        overlays,
        cmd,
        rules,
    ) {
        CommandSubject::Refused => true,
        CommandSubject::Local => false,
        CommandSubject::Primary(capability) => {
            session.has_custom_control_grants()
                && !house_order
                && granted_source.is_none_or(|(_, house)| house_refused(house, capability))
        }
        CommandSubject::House(house, capability) => house_refused(house, capability),
        CommandSubject::TargetHouse(target) => {
            granted_source.is_none()
                || target.is_none_or(|house| house_refused(house, CommandCapability::FullControl))
        }
        CommandSubject::Actor(actor, capability) => actor_refused(actor, capability),
        CommandSubject::Actors(actors, capability) => {
            actors.iter().any(|&actor| actor_refused(actor, capability))
        }
        CommandSubject::Bunker(bunker) => {
            actor_refused(bunker, CommandCapability::Tactical)
                || granted_source.is_some()
                    && entities
                        .get(bunker)
                        .and_then(|building| building.bunker.occupant())
                        .is_some_and(|occupant| {
                            actor_refused(occupant, CommandCapability::Tactical)
                        })
        }
        CommandSubject::Trench(building, _) => actor_refused(building, CommandCapability::Tactical),
    }
}

fn resolve_command_subject<'a>(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    entities: &EntityStore,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    cmd: &'a Command,
    rules: &RuleSet,
) -> CommandSubject<'a> {
    use CommandCapability::{FullControl, PrimaryHouse, Tactical};

    match cmd {
        Command::ExitMatch
        | Command::Destruct
        | Command::Ally { .. }
        | Command::RemovePlayer { .. }
        | Command::LiveGameSpeed { .. }
        | Command::SetGameSpeed { .. }
        | Command::OpenOptions
        | Command::SetLatencyFudge { .. }
        | Command::Cheer => CommandSubject::Primary(PrimaryHouse),
        Command::SellBuilding { entity_id }
        | Command::ToggleRepair { entity_id }
        | Command::SetBuildingOnLine { entity_id, .. }
        | Command::TogglePrimaryFactory { entity_id }
        | Command::UndeployBuilding { entity_id } => CommandSubject::Actor(*entity_id, FullControl),
        Command::SellWallAtCell { x, y } => wall_sale_cell(
            playfield_bounds,
            playfield_size_height,
            terrain,
            overlays,
            *x,
            *y,
        )
        .and_then(|(_, _, cell)| cell.wall_owner)
        .map_or(CommandSubject::Local, |owner| {
            CommandSubject::House(owner, FullControl)
        }),
        Command::QueueProduction { .. }
        | Command::SuspendProduction { .. }
        | Command::CycleProducerFocus { .. }
        | Command::PlaceReadyBuilding { .. }
        | Command::CancelProductionByType { .. }
        | Command::PlaceProducedMobile { .. }
        | Command::LaunchSuperWeapon { .. }
        | Command::BeginPaidSuperWeapon { .. }
        | Command::CompletePaidSuperWeapon { .. }
        | Command::CancelPaidSuperWeapon { .. } => CommandSubject::Primary(FullControl),
        Command::Move { entity_id, .. }
        | Command::MoveToObject { entity_id, .. }
        | Command::Stop { entity_id }
        | Command::AttackMove { entity_id, .. }
        | Command::Guard { entity_id, .. }
        | Command::Scatter { entity_id }
        | Command::DeployMcv { entity_id }
        | Command::ToggleInfantryDeploy { entity_id }
        | Command::ArchiveObject { entity_id, .. }
        | Command::MegaMission { entity_id, .. } => CommandSubject::Actor(*entity_id, Tactical),
        Command::Attack { attacker_id, .. }
        | Command::ForceAttackCell { attacker_id, .. }
        | Command::PlantC4 { attacker_id, .. } => CommandSubject::Actor(*attacker_id, Tactical),
        Command::CaptureBuilding { engineer_id, .. } => {
            CommandSubject::Actor(*engineer_id, Tactical)
        }
        Command::UnloadPassengers { transport_id } => {
            CommandSubject::Actor(*transport_id, Tactical)
        }
        Command::EjectBunker { bunker_id } => CommandSubject::Bunker(*bunker_id),
        Command::SetRally { producer_ids, .. } => CommandSubject::Actors(producer_ids, Tactical),
        Command::PlanningRecord { record } => super::super::planning::planning_record_actor(record)
            .map_or(CommandSubject::Primary(Tactical), |actor| {
                CommandSubject::Actor(actor, Tactical)
            }),
        Command::SynchronizedRecord { record } => {
            resolve_native_command_subject(entities, houses, record, rules)
        }
        Command::Select { .. } | Command::MoveFlash { .. } | Command::AssignControlGroup { .. } => {
            CommandSubject::Local
        }
    }
}

fn resolve_native_command_subject(
    entities: &EntityStore,
    houses: &Houses,
    record: &CommandRecord,
    rules: &RuleSet,
) -> CommandSubject<'static> {
    use CommandCapability::{FullControl, PrimaryHouse, Tactical};

    match record.opcode() {

        crate::sim::command::DETONATE_OPCODE => crate::sim::command::DetonateRecord::decode(record)
            .and_then(|event| u64::try_from(event.entity_id).ok())
            .and_then(|id| entities.get(id))
            .map_or(CommandSubject::Local, |entity| match entity.bomb() {
                Some(bomb) => CommandSubject::House(bomb.house(), Tactical),
                None => CommandSubject::House(entity.owner(), PrimaryHouse),
            }),
        crate::sim::command::ARCHIVE_OPCODE => ArchiveRecord::decode(record)
            .and_then(|event| u64::try_from(event.entity_id).ok())
            .map_or(CommandSubject::Local, |actor| {
                CommandSubject::Actor(actor, Tactical)
            }),

        crate::sim::command::ARES_TRENCH_REDIRECT_OPCODE if rules.ares() => {
            AresTrenchRedirectRecord::decode(record)
                .and_then(|event| {
                    let MegaMissionTarget::Object { id } = event.source else {
                        return None;
                    };
                    Some(CommandSubject::Trench(u64::try_from(id).ok()?, event))
                })
                .unwrap_or(CommandSubject::Local)
        }
        crate::sim::command::MEGAMISSION_OPCODE => MegaMissionRecord::decode(record)
            .and_then(|event| u64::try_from(event.source_id).ok())
            .map_or(CommandSubject::Local, |actor| {
                CommandSubject::Actor(actor, Tactical)
            }),
        crate::sim::command::TARGET_HOUSE_OPCODE => CommandSubject::TargetHouse(
            crate::sim::command::TargetHouseRecord::decode(record)
                .and_then(|event| houses.order().get(usize::from(event.target_house)).copied()),
        ),
        crate::sim::command::PRODUCE_OPCODE
        | crate::sim::command::SUSPEND_OPCODE
        | crate::sim::command::ABANDON_OPCODE
        | crate::sim::command::ABANDON_ALL_OPCODE
        | crate::sim::command::PLACE_OPCODE
        | crate::sim::command::JIM_PAID_SUPER_OPCODE
        | crate::sim::command::JIM_CYCLE_PRODUCER_OPCODE
        | SpecialPlaceRecord::OPCODE => CommandSubject::Primary(FullControl),

        _ => CommandSubject::Refused,
    }
}

pub(in crate::sim::world) fn command_actor_outside_scope(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: InternKey<'_>,
    granted_source: Option<(i8, InternedId)>,
    id: u64,
    capability: CommandCapability,
) -> bool {
    entities.get(id).is_some_and(|entity| {
        !command_house_allowed(
            interner,
            session,
            houses,
            command_owner,
            granted_source,
            entity.owner(),
            capability,
        )
    })
}

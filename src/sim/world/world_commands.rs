use crate::sim::world::FrameEffects;

use super::Simulation;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::spawn_move_flash;
use crate::sim::ares_tunnel::ares_tunnel_offers_unload;
use crate::sim::combat;
#[cfg(test)]
use crate::sim::command::COMMAND_RECORD_LEN;
#[cfg(test)]
use crate::sim::command::CommandEnvelope;
#[cfg(test)]
use crate::sim::command::DeployRecord;
#[cfg(test)]
use crate::sim::command::StopRecord;
use crate::sim::command::{
    ArchiveRecord, AresTrenchRedirectRecord, Command, CommandRecord, CommandRefusal, CommandSender,
    CycleProducerRecord, MEGAMISSION_AUXILIARY_KIND_OFFSET, MEGAMISSION_PLANNING_OFFSET,
    MegaMissionRecord, MegaMissionTarget, PlaceRecord, ProductionEvent, ProductionRecord,
};
use crate::sim::control_authority::CommandCapability;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::house_diplomacy::make_enemy;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternKey, InternedId, StringInterner};
use crate::sim::mission::MissionType;
use crate::sim::mission::retask::commit_stop_miner_guard;
use crate::sim::movement::assign_null_destination;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::pathfinding::PathGrid;
use crate::sim::production;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::slave_manager::reset_slave_manager;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::house_defeat::flag_house_to_die;
use crate::sim::world::house_defeat::other_undefeated_humans;
use crate::sim::world::planning::PlanningState;
use crate::sim::world::planning::apply_planning_record;
use crate::sim::world::planning::planning_acknowledge;
use crate::sim::world::planning::planning_acknowledge_generated;
use crate::sim::world::planning::planning_detach_actor;
use crate::sim::world::world_commands::admission::command_delegates_yard_redeploy;
use crate::sim::world::world_commands::admission::command_entity_allowed;
use crate::sim::world::world_commands::admission::command_house_allowed;
use crate::sim::world::world_commands::admission::command_subject_can_receive_order;
use crate::sim::world::world_commands::admission::network_command_actor_foreign;
use crate::sim::world::world_commands::records::executing_sender;
use crate::sim::world::world_commands::records::house_keeps_other_sender;
use crate::sim::world::world_orders::assign_control_group;
use crate::sim::world::world_orders::control_projection;
#[cfg(test)]
pub(crate) use admission::can_issue_local_command;
pub(in crate::sim::world) use admission::command_actor_outside_scope;
pub(in crate::sim::world) use admission::local_grant_source;
pub(in crate::sim::world) use admission::planning_command_actor_allowed;
pub(in crate::sim::world) use admission::resolve_command_grant_source;
#[cfg(test)]
pub(crate) use records::area_guard_key_command;
pub(crate) use records::command_sender;
pub(crate) use records::command_sender_owner;
pub(crate) use records::decode_native_command_record;
pub(in crate::sim::world) use records::encode_archive_record;
#[cfg(test)]
pub(crate) use records::encode_ares_trench_redirect_record;
#[cfg(test)]
pub(crate) use records::encode_cheer_record;
#[cfg(test)]
pub(crate) use records::encode_destruct_record;
#[cfg(test)]
pub(crate) use records::encode_detonate_record;
pub(crate) use records::encode_megamission_record;
#[cfg(test)]
#[cfg(test)]
pub(crate) use records::encode_object_action_record;
pub(crate) use records::encode_options_record;
#[cfg(test)]
pub(crate) use records::encode_place_building_record;
pub(crate) use records::encode_place_mobile_record;
#[cfg(test)]
pub(crate) use records::encode_place_record;
#[cfg(test)]
pub(crate) use records::encode_production_record;
#[cfg(test)]
pub(crate) use records::encode_remove_player_record;
#[cfg(test)]
pub(crate) use records::encode_repair_record;
#[cfg(test)]
pub(crate) use records::encode_scatter_record;
pub(crate) use records::encode_selected_production_record;
#[cfg(test)]
pub(crate) use records::encode_sell_wall_at_cell_record;
#[cfg(test)]
pub(crate) use records::encode_stop_record;
pub(crate) use records::house_cheer;
pub(in crate::sim::world) use records::house_command_record;
pub(in crate::sim::world) use records::superweapon_command_from_record;
#[cfg(test)]
pub(crate) use selection::can_select_object;
pub(crate) use selection::local_takes_rally_point_with;
pub(crate) use selection::object_deselect;
#[cfg(test)]
pub(crate) use selection::takes_rally_point;
pub(crate) use selection::techno_select;
pub(crate) use selection::techno_select_admits;
pub(crate) use selection::techno_select_voice;

mod admission;
mod records;
mod selection;
mod wall_sale;

enum CommandSubject<'a> {
    Refused,
    Local,
    Primary(CommandCapability),
    House(InternedId, CommandCapability),
    TargetHouse(Option<InternedId>),
    Actor(u64, CommandCapability),
    Actors(&'a [u64], CommandCapability),
    Bunker(u64),
    Trench(u64, AresTrenchRedirectRecord),
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WallSellZoneRepairTestStep {
    pub(crate) repair_cell: (u16, u16),
    pub(crate) walkable_cross: [bool; 5],
    pub(crate) movement_class_cross: [u8; 5],
}

#[cfg(any(test, feature = "test-support"))]
std::thread_local! {
    static WALL_SELL_ZONE_REPAIR_TEST_TRACE:
        std::cell::RefCell<Vec<WallSellZoneRepairTestStep>> = const {
            std::cell::RefCell::new(Vec::new())
        };
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn clear_wall_sell_zone_repair_test_trace() {
    WALL_SELL_ZONE_REPAIR_TEST_TRACE.with(|trace| trace.borrow_mut().clear());
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn take_wall_sell_zone_repair_test_trace() -> Vec<WallSellZoneRepairTestStep> {
    WALL_SELL_ZONE_REPAIR_TEST_TRACE.with(|trace| std::mem::take(&mut *trace.borrow_mut()))
}

#[cfg(any(test, feature = "test-support"))]
fn trace_wall_sell_zone_repair_step(
    zone_grid: &crate::sim::pathfinding::zone_map::ZoneGrid,
    tail_grid: &PathGrid,
    sold_cell: (u16, u16),
    repair_cell: (u16, u16),
) {
    const CROSS: [(i32, i32); 5] = [(0, -1), (1, 0), (0, 1), (-1, 0), (0, 0)];
    let mut walkable_cross = [false; 5];
    let mut movement_class_cross = [crate::map::resolved_terrain::zone_class::OUTSIDE; 5];
    for (index, (dx, dy)) in CROSS.into_iter().enumerate() {
        let x = i32::from(sold_cell.0) + dx;
        let y = i32::from(sold_cell.1) + dy;
        if x < 0 || y < 0 {
            continue;
        }
        let (x, y) = (x as u16, y as u16);
        walkable_cross[index] = tail_grid.is_walkable(x, y);
        movement_class_cross[index] = zone_grid
            .base_movement_class_at(x, y)
            .unwrap_or(crate::map::resolved_terrain::zone_class::OUTSIDE);
    }
    WALL_SELL_ZONE_REPAIR_TEST_TRACE.with(|trace| {
        trace.borrow_mut().push(WallSellZoneRepairTestStep {
            repair_cell,
            walkable_cross,
            movement_class_cross,
        });
    });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MegaMissionExecution {

    ActorRefused,

    TokenRefused,

    RepeatedEnter,

    Executed,
}

impl MegaMissionExecution {

    fn result(self) -> Result<(), CommandRefusal> {
        match self {
            Self::ActorRefused => Err(CommandRefusal::Gone),
            Self::TokenRefused => Err(CommandRefusal::IllegalTarget),
            Self::RepeatedEnter | Self::Executed => Ok(()),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct Selection {
    selected: bool,
}

impl Selection {

    pub const fn is_selected(self) -> bool {
        self.selected
    }

    pub(in crate::sim) fn select(&mut self) {
        self.selected = true;
    }

    fn deselect(&mut self) {
        self.selected = false;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_selected_for_test(&mut self, selected: bool) {
        self.selected = selected;
    }
}

impl Simulation {

    fn apply_production_record(
        &mut self,
        record: &CommandRecord,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<(), CommandRefusal> {
        let Some((owner, record)) = house_command_record(&self.session, &self.houses, record)
        else {
            return Err(CommandRefusal::Other);
        };
        let record = record.as_ref();
        if let Some(event) = CycleProducerRecord::decode(record) {
            return CommandRefusal::Other.unless(
                production::cycle_active_producer_for_owner_category(
                    self.playfield_bounds(),
                    &self.substrate.entities,
                    &self.interner,
                    &mut self.production,
                    &self.session,
                    &mut self.sound_events,
                    &mut self.houses,
                    rules,
                    owner,
                    event.category,
                ),
            );
        }
        if let Some(event) = ProductionRecord::decode(record) {
            let selection = production::ProductionSelection {
                rtti: event.rtti,
                type_index: event.type_index,
                naval: event.naval != 0,
            };
            return match event.event {
                ProductionEvent::Produce => {
                    production::enqueue_selected(self, rules, owner, selection, effects, false)
                }
                ProductionEvent::Suspend => {
                    let Some(category) = selection.category(rules) else {
                        return Err(CommandRefusal::Other);
                    };
                    CommandRefusal::Other.unless(production::suspend_production(
                        &self.interner,
                        &mut self.production,
                        &self.session,
                        owner,
                        category,
                    ))
                }
                ProductionEvent::Abandon | ProductionEvent::AbandonAll => CommandRefusal::Other
                    .unless(production::cancel_production_for_owner(
                        self,
                        rules,
                        owner,
                        production::ProductionCancellation::Selected(selection),
                        event.event == ProductionEvent::AbandonAll,
                        effects,
                    )),
            };
        }
        if let Some(event) = PlaceRecord::decode(record) {
            return production::place_production_with_overlays(
                self,
                rules,
                owner,
                production::ProductionPlacement::Selected {
                    selection: production::ProductionSelection {
                        rtti: event.rtti,
                        type_index: event.type_index,
                        naval: event.naval != 0,
                    },
                    cell: (event.x as u16, event.y as u16),
                },
                overlay_registry,
                effects,
            );
        }
        Err(CommandRefusal::Other)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn apply_command<'k>(
        &mut self,
        command_owner: impl Into<InternKey<'k>>,
        cmd: &Command,
        rules: Option<&RuleSet>,
    ) -> bool {
        self.apply_command_with_overlays(
            CommandSender::Player(None),
            command_owner,
            cmd,
            rules.unwrap_or(crate::rules::ruleset::RuleSet::empty_for_test()),
            None,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .is_ok()
    }

    pub(crate) fn apply_command_with_overlays<'k>(
        &mut self,
        sender: CommandSender,
        command_owner: impl Into<InternKey<'k>>,
        cmd: &Command,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), CommandRefusal> {
        let command_owner = command_owner.into();
        let (sender, house_order) = match sender {
            CommandSender::Player(source) => (source, false),
            CommandSender::HouseOrder => (None, true),
        };

        let has_grants = self.session.has_custom_control_grants();
        if has_grants
            && let Command::SynchronizedRecord { record } | Command::PlanningRecord { record } = cmd
            && sender != Some(record.house_id())
        {
            return Err(CommandRefusal::Other);
        }

        let decoded_native;
        let mut auxiliary = MegaMissionTarget::Null;
        let planned = matches!(cmd, Command::PlanningRecord { record }
            if super::planning::planning_dispatch_record(record));
        let native_mission = match cmd {
            Command::PlanningRecord { record } if planned => Some(record),
            Command::SynchronizedRecord { record }
                if MegaMissionRecord::planning_flag(record) == Some(0) =>
            {
                Some(record)
            }
            _ => None,
        };
        let cmd = if let Some(record) = native_mission {
            let Some((typed, _)) = MegaMissionRecord::decode_planned(record) else {
                return Err(CommandRefusal::Other);
            };
            auxiliary = typed.auxiliary;

            let mut ordinary = record.clone();
            ordinary.payload_mut()[MEGAMISSION_PLANNING_OFFSET] = 0;
            ordinary.payload_mut()[MEGAMISSION_AUXILIARY_KIND_OFFSET] = 0;
            let Some(envelope) = decode_native_command_record(
                &self.substrate.entities,
                &self.session,
                &self.houses,
                &ordinary,
                self.session.tick(),
            ) else {
                return Err(CommandRefusal::Other);
            };
            if planned {
                if has_grants {

                    let issuing_house =
                        command_sender_owner(&self.session, &self.houses, record.house_id());
                    if issuing_house != self.interner.key_id(command_owner)
                        || !u64::try_from(typed.source_id).is_ok_and(|actor| {
                            planning_acknowledge_generated(&mut self.planning, actor, record)
                        })
                    {
                        return Err(CommandRefusal::Other);
                    }
                } else if let Ok(actor) = u64::try_from(typed.source_id) {
                    planning_acknowledge(&mut self.planning, actor);
                }
            }
            decoded_native = envelope.payload;
            &decoded_native
        } else {
            cmd
        };
        let granted_source = sender.and_then(|source| {
            resolve_command_grant_source(
                &self.interner,
                &self.session,
                &self.houses,
                command_owner,
                source,
            )
        });
        if (has_grants && sender.is_some() && granted_source.is_none())
            || network_command_actor_foreign(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.entities,
                &self.interner,
                &self.session,
                &self.houses,
                self.resolved_terrain.as_ref(),
                self.overlay_grid.as_ref(),
                command_owner,
                granted_source,
                cmd,
                rules,
                None,
                house_order,
            )
            || !command_subject_can_receive_order(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.interner,
                &self.session,
                &self.houses,
                self.resolved_terrain.as_ref(),
                self.overlay_grid.as_ref(),
                cmd,
                rules,
                sender,
            )
        {
            return Err(CommandRefusal::Other);
        }

        let ordinary_actor = match cmd {
            Command::Stop { entity_id }
            | Command::Scatter { entity_id }
            | Command::DeployMcv { entity_id }
            | Command::ToggleRepair { entity_id }

            | Command::SellBuilding { entity_id } => Some(*entity_id),

            Command::EjectBunker { bunker_id } => self
                .substrate
                .entities
                .get(*bunker_id)
                .and_then(|bunker| bunker.bunker.occupant()),
            _ => cmd.megamission_actor(),
        };
        if !planned && let Some(actor) = ordinary_actor {
            planning_detach_actor(
                &self.substrate.entities,
                &self.session,
                &self.houses,
                &mut self.planning,
                actor,
            );
        }
        match cmd {
            Command::OpenOptions => {

                let for_this_client = if has_grants {
                    local_grant_source(&self.session, &self.houses)
                        .is_some_and(|(source, _)| sender == Some(source))
                } else {
                    self.interner.key_id(command_owner)
                        == control_projection(&self.session, &self.houses).local_command_house()
                };
                if !for_this_client {
                    return Err(CommandRefusal::Other);
                }
                if *self.replaying_recorded_commands {
                    return Err(CommandRefusal::Other);
                }
                self.lifecycle_outputs
                    .emit(super::LifecycleOutput::OptionsRequested);
                Ok(())
            }
            Command::SetLatencyFudge { value } => {

                let Some(owner) = self.interner.key_id(command_owner) else {
                    return Err(CommandRefusal::Other);
                };
                self.lifecycle_outputs
                    .emit(super::LifecycleOutput::LatencyFudgeChanged {
                        owner,
                        value: *value,
                    });
                Ok(())
            }
            Command::MegaMission {
                entity_id,
                mission,
                target,
                destination,
            } => self
                .apply_megamission_command(
                    *entity_id,
                    *mission,
                    *target,
                    *destination,
                    auxiliary,
                    rules,
                    frame_effects,
                )
                .result(),
            Command::PlanningRecord { record } => {
                CommandRefusal::Other.unless(apply_planning_record(
                    &self.substrate.occupancy,
                    &mut self.substrate.entities,
                    &self.substrate.voxel_anims,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &mut self.lifecycle_outputs,
                    &mut self.sound_events,
                    &self.houses,
                    self.resolved_terrain.as_ref(),
                    &mut self.planning,
                    sender,
                    command_owner,
                    record,
                    rules,
                ))
            }
            Command::SynchronizedRecord { record } => {
                if let Some((owner, command)) = superweapon_command_from_record(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.interner,
                    &self.session,
                    &self.houses,
                    self.resolved_terrain.as_ref(),
                    record,
                    rules,
                ) {
                    return self.apply_superweapon_command_for_house(
                        owner,
                        &command,
                        rules,
                        overlay_registry,
                        frame_effects,
                    );
                }
                if let Some(event) = ArchiveRecord::decode(record) {
                    let Ok(entity_id) = u64::try_from(event.entity_id) else {
                        return Err(CommandRefusal::Other);
                    };
                    let target = match event.target {
                        MegaMissionTarget::Null => None,
                        MegaMissionTarget::Cell { x, y } => {
                            Some(combat::TargetKind::Cell(x as u16, y as u16))
                        }
                        MegaMissionTarget::Object { id } => {
                            u64::try_from(id).ok().map(combat::TargetKind::Entity)
                        }
                    };
                    return CommandRefusal::Other.unless(execute_archive_event(
                        &mut self.substrate.entities,
                        &self.terrain_objects,
                        &self.session,
                        &self.houses,
                        self.resolved_terrain.as_ref(),
                        &mut self.planning,
                        entity_id,
                        target,
                        rules.ares(),
                    ));
                }
                if let Some(event) = crate::sim::command::DetonateRecord::decode(record) {
                    let Ok(carrier) = u64::try_from(event.entity_id) else {
                        return Err(CommandRefusal::Other);
                    };
                    return CommandRefusal::Other.unless(self.execute_detonate_event(
                        carrier,
                        rules,
                        overlay_registry,
                        frame_effects,
                    ));
                }
                if rules.ares()
                    && let Some(event) =
                        crate::sim::command::AresTrenchRedirectRecord::decode(record)
                {
                    return CommandRefusal::Other.unless(self.ares_respond_to_trench_redirect(
                        granted_source.map(|(source, _)| source),
                        &event,
                        rules,
                        frame_effects,
                    ));
                }
                self.apply_production_record(record, rules, overlay_registry, frame_effects)
            }
            Command::AssignControlGroup { group, entity_ids } => {
                CommandRefusal::Other.unless(assign_control_group(
                    &mut self.substrate.entities,
                    &self.session,
                    &self.houses,
                    *group,
                    entity_ids,
                ))
            }
            Command::Select { entity_ids, .. } => {
                CommandRefusal::Other.unless(self.apply_selection_snapshot(
                    entity_ids,
                    super::UninitContext::new(rules).with_effects(frame_effects),
                ))
            }
            Command::Scatter { entity_id } => {

                let admitted = self
                    .substrate
                    .entities
                    .get(*entity_id)
                    .is_some_and(|actor| {
                        actor.category().is_foot()
                            && actor.lifecycle.object_alive()
                            && !actor.lifecycle.in_limbo()
                            && actor.seldom.tether.partner().is_none()
                    });
                if !admitted {
                    return Err(CommandRefusal::Other);
                }

                if let Err(cause) = self.scatter(
                    *entity_id,
                    None,
                    crate::sim::movement::ScatterFlags::new(true, false),
                    rules,
                    overlay_registry,
                    frame_effects,
                ) {
                    log::warn!("Scatter order for {entity_id} refused: {cause}");
                    return Err(CommandRefusal::Other);
                }
                Ok(())
            }
            Command::Move {
                entity_id,
                target_rx,
                target_ry,
            } => self
                .apply_megamission_command(
                    *entity_id,
                    MissionType::Move,
                    None,
                    Some(combat::TargetKind::Cell(*target_rx, *target_ry)),
                    auxiliary,
                    rules,
                    frame_effects,
                )
                .result(),
            Command::MoveToObject {
                entity_id,
                target_id,
            } => self
                .apply_megamission_command(
                    *entity_id,
                    MissionType::Move,
                    None,
                    Some(combat::TargetKind::Entity(*target_id)),
                    auxiliary,
                    rules,
                    frame_effects,
                )
                .result(),
            Command::Stop { entity_id } => {

                if !self
                    .substrate
                    .entities
                    .get(*entity_id)
                    .is_some_and(|e| e.is_active() && !e.lifecycle.in_limbo())
                {
                    return Err(CommandRefusal::Other);
                }

                if self
                    .substrate
                    .entities
                    .get(*entity_id)
                    .is_some_and(|entity| {
                        entity.seldom.tether.partner().is_some()
                            || matches!(entity.mission.current().raw(), 0x12 | 0x13)
                    })
                {
                    return Ok(());
                }

                if crate::sim::movement::ground_pose::event_hidden_flat_cell(
                    &self.substrate.entities,
                    self.resolved_terrain.as_ref(),
                    *entity_id,
                ) {
                    return Ok(());
                }

                if let Some(entity) = self.substrate.entities.get_mut(*entity_id)
                    && entity.category() != crate::map::entities::EntityCategory::Structure
                {
                    entity.navigation.clear_nav_list();
                }

                crate::sim::radio::broadcast_object_message(
                    &mut self.substrate,
                    &self.interner,
                    &self.house_alliances,
                    &self.houses,
                    &self.ares_tunnels,
                    &self.terrain_objects,
                    self.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    &mut self.lifecycle_test_events,
                    *entity_id,
                    crate::sim::radio::RadioMessage::Break,
                    rules,
                );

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
                    *entity_id,
                    rules,
                );
                self.apply_call_follow_ups(rules, frame_effects);

                let _ = self.assign_target_represented(*entity_id, None, rules, frame_effects);

                if rules.npatch_fixes()
                    && self
                        .substrate
                        .entities
                        .get(*entity_id)
                        .is_some_and(|entity| entity.lift.target().is_some())
                {
                    self.release_locomotor(
                        *entity_id,
                        true,
                        rules,
                        overlay_registry,
                        frame_effects,
                    );
                }

                let balloon = self
                    .substrate
                    .entities
                    .get(*entity_id)
                    .and_then(|entity| self.object_type(entity.type_ref(), rules))
                    .is_some_and(|object| object.balloon_hover);
                if balloon {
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
                        *entity_id,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                    let _ = self.assign_target_represented(*entity_id, None, rules, frame_effects);
                }

                crate::sim::spawn_manager::clear_all_spawn_targets(
                    self,
                    *entity_id,
                    rules,
                    frame_effects,
                );

                self.open_topped_passengers_take_target(*entity_id, None, rules, frame_effects);

                if self
                    .substrate
                    .entities
                    .get(*entity_id)
                    .is_some_and(|e| e.category() == crate::map::entities::EntityCategory::Unit)
                {
                    commit_stop_miner_guard(
                        &mut self.substrate,
                        &self.interner,
                        &self.houses,
                        self.resolved_terrain.as_ref(),
                        self.session.binary_frame(),
                        *entity_id,
                        rules,
                    );
                    reset_slave_manager(&mut self.substrate, &self.session, *entity_id);
                    self.apply_call_follow_ups(rules, frame_effects);
                }
                Ok(())
            }

            Command::Attack {
                attacker_id,
                target_id,
            } => self
                .apply_megamission_command(
                    *attacker_id,
                    MissionType::Attack,
                    Some(combat::TargetKind::Entity(*target_id)),
                    None,
                    auxiliary,
                    rules,
                    frame_effects,
                )
                .result(),
            Command::ForceAttackCell {
                attacker_id,
                target_rx,
                target_ry,
            } => self
                .apply_megamission_command(
                    *attacker_id,
                    MissionType::Attack,
                    Some(combat::TargetKind::Cell(*target_rx, *target_ry)),
                    None,
                    auxiliary,
                    rules,
                    frame_effects,
                )
                .result(),
            Command::AttackMove {
                entity_id,
                target,
                destination,
            } => self
                .apply_megamission_command(
                    *entity_id,
                    MissionType::AttackMove,
                    *target,
                    *destination,
                    auxiliary,
                    rules,
                    frame_effects,
                )
                .result(),
            Command::Guard { entity_id, target } => self
                .apply_megamission_command(
                    *entity_id,
                    MissionType::AreaGuard,
                    *target,
                    None,
                    auxiliary,
                    rules,
                    frame_effects,
                )
                .result(),
            Command::DeployMcv { entity_id } => {

                CommandRefusal::Other.unless(crate::sim::deploy::issue_order(
                    self,
                    *entity_id,
                    rules,
                    frame_effects,
                ))
            }

            Command::UndeployBuilding { entity_id } => {
                if !command_entity_allowed(
                    &self.substrate.entities,
                    &self.interner,
                    &self.session,
                    &self.houses,
                    command_owner,
                    granted_source,
                    *entity_id,
                    CommandCapability::FullControl,
                ) {
                    return Err(CommandRefusal::Other);
                }
                let delegated = command_delegates_yard_redeploy(
                    &self.substrate.entities,
                    &self.interner,
                    &self.session,
                    &self.houses,
                    granted_source,
                    *entity_id,
                    rules,
                );
                CommandRefusal::Other.unless(self.undeploy_building(
                    *entity_id,
                    delegated,
                    rules,
                    overlay_registry,
                    frame_effects,
                ))
            }

            Command::ToggleInfantryDeploy { entity_id } => {
                if !command_entity_allowed(
                    &self.substrate.entities,
                    &self.interner,
                    &self.session,
                    &self.houses,
                    command_owner,
                    granted_source,
                    *entity_id,
                    CommandCapability::Tactical,
                ) {
                    return Err(CommandRefusal::Other);
                }
                let Some(actor) = self.substrate.entities.get(*entity_id) else {
                    return Err(CommandRefusal::Other);
                };
                if actor.category() != EntityCategory::Infantry
                    || !self
                        .object_type(actor.type_ref(), rules)
                        .is_some_and(|object| object.deployer)
                {
                    return Err(CommandRefusal::Other);
                }
                self.apply_megamission_command(
                    *entity_id,
                    MissionType::Unload,
                    None,
                    None,
                    auxiliary,
                    rules,
                    frame_effects,
                )
                .result()
            }
            Command::SetRally {
                rx,
                ry,
                producer_ids,
            } => CommandRefusal::Other.unless(set_rally_point_for_producers(
                &mut self.substrate.entities,
                &self.terrain_objects,
                &self.session,
                &self.houses,
                self.resolved_terrain.as_ref(),
                &mut self.planning,
                producer_ids,
                *rx,
                *ry,
                rules.ares(),
            )),
            Command::ArchiveObject {
                entity_id,
                target_id,
            } => CommandRefusal::Other.unless(execute_archive_event(
                &mut self.substrate.entities,
                &self.terrain_objects,
                &self.session,
                &self.houses,
                self.resolved_terrain.as_ref(),
                &mut self.planning,
                *entity_id,
                Some(combat::TargetKind::Entity(*target_id)),
                rules.ares(),
            )),

            Command::QueueProduction { type_id } => {

                if house_order
                    && let Some(owner) = self.interner.key_id(command_owner)
                    && let Some(object) = self.interner.object_type(*type_id, rules)
                    && !production::buildable_by_player(
                        &self.substrate.entities,
                        &self.interner,
                        &self.type_tech_levels,
                        &self.production,
                        &self.session,
                        &self.debug_tools,
                        &self.houses,
                        &self.trigger_runtime,
                        rules,
                        owner,
                        object,
                    )
                {
                    return Err(CommandRefusal::Prerequisite);
                }
                production::enqueue_by_type(
                    self,
                    rules,
                    command_owner,
                    *type_id,
                    frame_effects,
                    false,
                )
            }
            Command::SuspendProduction { category } => {
                CommandRefusal::Other.unless(production::suspend_production(
                    &self.interner,
                    &mut self.production,
                    &self.session,
                    command_owner,
                    *category,
                ))
            }
            Command::TogglePrimaryFactory { entity_id } => {

                let Some(alive) = self.substrate.entities.get(*entity_id).and_then(|entity| {
                    (entity.category() == EntityCategory::Structure)
                        .then_some(entity.lifecycle.object_alive())
                }) else {
                    return Err(CommandRefusal::Other);
                };
                planning_detach_actor(
                    &self.substrate.entities,
                    &self.session,
                    &self.houses,
                    &mut self.planning,
                    *entity_id,
                );
                if !alive {
                    return Err(CommandRefusal::Other);
                }

                CommandRefusal::Other.unless(production::toggle_factory_primary(
                    self.playfield_bounds(),
                    &self.substrate.entities,
                    &self.interner,
                    &mut self.production,
                    &self.session,
                    &mut self.sound_events,
                    &mut self.houses,
                    rules,
                    *entity_id,
                ))
            }
            Command::CycleProducerFocus { category } => {
                CommandRefusal::Other.unless(production::cycle_active_producer_for_owner_category(
                    self.playfield_bounds(),
                    &self.substrate.entities,
                    &self.interner,
                    &mut self.production,
                    &self.session,
                    &mut self.sound_events,
                    &mut self.houses,
                    rules,
                    command_owner,
                    *category,
                ))
            }
            Command::PlaceReadyBuilding { type_id, rx, ry } => {
                production::place_production_with_overlays(
                    self,
                    rules,
                    command_owner,
                    production::ProductionPlacement::Building {
                        type_id: (*type_id).into(),
                        cell: (*rx, *ry),
                    },
                    overlay_registry,
                    frame_effects,
                )
            }
            Command::PlaceProducedMobile { category } => {
                production::place_production_with_overlays(
                    self,
                    rules,
                    command_owner,
                    production::ProductionPlacement::Mobile {
                        category: *category,
                    },
                    overlay_registry,
                    frame_effects,
                )
            }
            Command::CancelProductionByType { type_id, all } => {
                CommandRefusal::Other.unless(production::cancel_production_for_owner(
                    self,
                    rules,
                    command_owner,
                    crate::sim::production::ProductionCancellation::Type {
                        type_id: (*type_id).into(),
                        naval: self
                            .interner
                            .object_type(*type_id, rules)
                            .is_some_and(|object| object.naval),
                    },
                    *all,
                    frame_effects,
                ))
            }

            Command::SellBuilding { entity_id } => {
                let Some(entity) = self.substrate.entities.get(*entity_id) else {
                    return Err(CommandRefusal::Other);
                };
                if !entity.lifecycle.object_alive()
                    || !command_house_allowed(
                        &self.interner,
                        &self.session,
                        &self.houses,
                        command_owner,
                        granted_source,
                        entity.owner(),
                        CommandCapability::FullControl,
                    )
                {
                    return Err(CommandRefusal::Other);
                }

                if rules.ares()
                    && matches!(
                        entity.category(),
                        crate::map::entities::EntityCategory::Unit
                            | crate::map::entities::EntityCategory::Aircraft
                    )
                {
                    let at = crate::sim::movement::ground_pose::object_get_coords(
                        entity,
                        self.resolved_terrain.as_ref(),
                    );
                    let building = u16::try_from(at.x.div_euclid(256))
                        .ok()
                        .zip(u16::try_from(at.y.div_euclid(256)).ok())
                        .and_then(|(rx, ry)| {
                            self.substrate.occupancy.first_building_on_layer(
                                rx,
                                ry,
                                crate::sim::movement::locomotor::MovementLayer::Ground,
                            )
                        });
                    return CommandRefusal::Other.unless(
                        building.is_some_and(|building| {
                            production::player_unit_sale_type_admits(
                                &self.substrate.entities,
                                &self.interner,
                                rules,
                                *entity_id,
                                building,
                            )
                        }) && production::foot_on_sold(
                            self,
                            rules,
                            *entity_id,
                            crate::sim::world::UninitContext::new(rules)
                                .with_effects(frame_effects),
                        ),
                    );
                }

                if !production::player_sell_type_admits(
                    &self.substrate.entities,
                    &self.interner,
                    rules,
                    *entity_id,
                ) {
                    return Err(CommandRefusal::Other);
                }
                let order = if command_delegates_yard_redeploy(
                    &self.substrate.entities,
                    &self.interner,
                    &self.session,
                    &self.houses,
                    granted_source,
                    *entity_id,
                    rules,
                ) {
                    production::SellOrder::DelegatedRedeploy { explicit: false }
                } else {
                    production::SellOrder::Player
                };
                CommandRefusal::Other.unless(production::sell_back(
                    self,
                    rules,
                    *entity_id,
                    order,
                    overlay_registry,
                    frame_effects,
                ))
            }
            Command::SellWallAtCell { x, y } => {
                let Some(overlays) = overlay_registry else {
                    return Err(CommandRefusal::Other);
                };

                CommandRefusal::Other.unless(self.sell_wall_at_cell(
                    command_owner,
                    granted_source,
                    *x,
                    *y,
                    false,
                    rules,
                    overlays,
                    frame_effects,
                ))
            }

            Command::SetBuildingOnLine { entity_id, on } => {
                let Some(owner) = self.interner.key_id(command_owner) else {
                    return Err(CommandRefusal::Other);
                };
                if !self.houses.contains_key(&owner) {
                    return Err(CommandRefusal::Other);
                }

                let Some(entity) = self.substrate.entities.get(*entity_id) else {
                    return Err(CommandRefusal::Other);
                };
                if !entity.lifecycle.object_alive() || entity.lifecycle.in_limbo() {
                    return Err(CommandRefusal::Other);
                }
                let type_ref = entity.type_ref();

                if self
                    .object_type(type_ref, rules)
                    .is_some_and(|object| object.firestorm_wall)
                {
                    return Err(CommandRefusal::Other);
                }
                CommandRefusal::Other.unless(if *on {
                    self.go_building_online(*entity_id, rules, frame_effects)
                } else {
                    self.go_building_offline(*entity_id, rules, frame_effects)
                })
            }

            Command::SetGameSpeed { .. } => Err(CommandRefusal::Other),

            Command::LiveGameSpeed { speed } => {
                if !self.session.apply_in_game_speed(*speed) {
                    return Err(CommandRefusal::Other);
                }
                if let Some(house) = self
                    .interner
                    .key_id(command_owner)
                    .filter(|house| self.houses.contains_key(house))
                {
                    self.sound_events
                        .emit(crate::sim::world::SimSoundEvent::GameSpeedChanged { house });
                }
                Ok(())
            }
            Command::Cheer => {
                let Some(owner) = self.interner.key_id(command_owner) else {
                    return Err(CommandRefusal::Other);
                };
                if !self.houses.contains_key(&owner) {
                    return Err(CommandRefusal::Other);
                }
                house_cheer(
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
                    &self.super_weapons,
                    &self.ares_firestorm,
                    &self.trigger_runtime,
                    owner,
                    rules,
                    frame_effects,
                );
                self.apply_call_follow_ups(rules, frame_effects);
                Ok(())
            }

            Command::Destruct => {
                let Some(owner) = self.interner.key_id(command_owner) else {
                    return Err(CommandRefusal::Other);
                };

                if executing_sender(&self.session, &self.houses, sender, owner).is_some_and(
                    |sender| house_keeps_other_sender(&self.session, &self.houses, owner, sender),
                ) {
                    return Ok(());
                }

                flag_house_to_die(&mut self.houses, self.session.binary_frame(), owner);
                Ok(())
            }
            Command::ExitMatch => {
                let Some(owner) = self.interner.key_id(command_owner) else {
                    return Err(CommandRefusal::Other);
                };
                if !self.houses.contains_key(&owner) {
                    return Err(CommandRefusal::Other);
                }
                let sender = executing_sender(&self.session, &self.houses, sender, owner);

                let house_left = !sender.is_some_and(|sender| {
                    house_keeps_other_sender(&self.session, &self.houses, owner, sender)
                });

                if house_left {
                    self.houses
                        .get_mut(&owner)
                        .expect("checked House")
                        .mark_left_game();
                }

                if let Some(sender) = sender {
                    self.session.retire_network_command_source(sender);
                }
                if house_left && other_undefeated_humans(&self.houses, owner) == 0 {
                    flag_house_to_die(&mut self.houses, self.session.binary_frame(), owner);
                }

                let local = !self.session.watcher()
                    && match (self.session.local_shared_house_source(), sender) {
                        (Some(local), Some(sender)) => local == sender,
                        _ => self
                            .session
                            .current_house()
                            .is_none_or(|local| local == owner),
                    };
                if local {

                    if !*self.quit_requested {
                        *self.executed_exit_owner = Some(owner);
                    }
                    *self.quit_requested = true;
                } else {

                    if house_left && self.session.jol_tournament_game() {
                        flag_house_to_die(&mut self.houses, self.session.binary_frame(), owner);
                    }
                    self.departed_senders.extend(sender);
                }
                Ok(())
            }
            Command::MoveFlash { rx, ry } => CommandRefusal::Other.unless(spawn_move_flash(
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
                rules,
                (*rx, *ry),
            )),
            Command::Ally { house_index } => {

                let (Some(owner), Some(other)) = (
                    self.interner.key_id(command_owner),
                    usize::try_from(*house_index)
                        .ok()
                        .and_then(|index| self.houses.order().get(index).copied()),
                ) else {
                    return Err(CommandRefusal::Other);
                };
                if crate::sim::combat::combat_weapon::is_ally_by_object(
                    Some(self.house_alliances()),
                    &self.interner,
                    owner,
                    other,
                ) {
                    make_enemy(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        self.object_placement_scope_depth(),
                        &mut self.substrate,
                        &self.interner,
                        &self.session,
                        &mut self.fog,
                        &mut self.house_alliances,
                        &mut self.sound_events,
                        &self.projectiles,
                        &self.team_script_vm,
                        &mut self.houses,
                        &mut self.reveal_viewers,
                        &self.path_grid,
                        &self.resolved_terrain,
                        &self.shared_cell_dummy,
                        &mut self.dirty_cells,
                        &mut self.power_states,
                        &self.trigger_runtime,
                        owner,
                        other,
                        rules,
                        frame_effects,
                        true,
                    );
                } else {
                    self.make_ally(owner, other, rules, overlay_registry, frame_effects, true);
                }
                Ok(())
            }
            Command::RemovePlayer { source } => {

                let Ok(source) = i8::try_from(*source) else {
                    return Err(CommandRefusal::Other);
                };
                let Some(owner) = command_sender_owner(&self.session, &self.houses, source) else {
                    return Err(CommandRefusal::Other);
                };
                if !self.session.jol_tournament_game()
                    && !self
                        .houses
                        .get(&owner)
                        .is_some_and(|house| house.is_human())
                {
                    return Err(CommandRefusal::Other);
                }

                if !house_keeps_other_sender(&self.session, &self.houses, owner, source) {
                    flag_house_to_die(&mut self.houses, self.session.binary_frame(), owner);
                }

                self.session.retire_network_command_source(source);
                Ok(())
            }

            Command::ToggleRepair { entity_id } => {
                if !self
                    .substrate
                    .entities
                    .get(*entity_id)
                    .is_some_and(|entity| entity.lifecycle.object_alive())
                    || !production::player_repair_type_admits(
                        &self.substrate.entities,
                        &self.interner,
                        rules,
                        *entity_id,
                    )
                {
                    return Err(CommandRefusal::Other);
                }
                CommandRefusal::Other.unless(production::toggle_repair(
                    &mut self.substrate,
                    &self.interner,
                    &self.session,
                    &mut self.sound_events,
                    &self.houses,
                    rules,
                    *entity_id,
                    production::RepairControl::Toggle,
                ))
            }
            Command::UnloadPassengers { transport_id } => {
                if !command_entity_allowed(
                    &self.substrate.entities,
                    &self.interner,
                    &self.session,
                    &self.houses,
                    command_owner,
                    granted_source,
                    *transport_id,
                    CommandCapability::Tactical,
                ) {
                    return Err(CommandRefusal::Other);
                }
                let has_passengers = self.substrate.entities.get(*transport_id).is_some_and(|t| {
                    !t.passenger_role().occupants().is_empty()
                        || t.passenger_role()
                            .cargo()
                            .is_some_and(|cargo| !cargo.is_empty())
                });

                let gap_generator = self
                    .substrate
                    .entities
                    .get(*transport_id)
                    .filter(|t| t.category() == crate::map::entities::EntityCategory::Structure)
                    .and_then(|t| self.interner.object_type(t.type_ref(), rules))
                    .is_some_and(|object| object.gap_generator);

                let has_passengers = if rules.ares() {
                    has_passengers
                        || ares_tunnel_offers_unload(
                            &self.substrate.entities,
                            &self.interner,
                            &self.ares_tunnels,
                            *transport_id,
                            rules,
                        )
                } else {
                    has_passengers
                };
                if !has_passengers && !gap_generator {
                    return Err(CommandRefusal::Other);
                }
                let category = self
                    .substrate
                    .entities
                    .get(*transport_id)
                    .map(|t| t.category());
                match category {
                    Some(crate::map::entities::EntityCategory::Structure) => {

                        if !order_actor_admits(&self.substrate.entities, *transport_id) {
                            return Err(CommandRefusal::Other);
                        }
                        self.queue_megamission(
                            *transport_id,
                            MissionType::Unload,
                            None,
                            None,
                            rules,
                            frame_effects,
                        );
                        Self::flash_order_object(
                            &self.interner,
                            &self.session,
                            &self.fog,
                            &self.house_alliances,
                            &mut self.substrate,
                            *transport_id,
                            Some(combat::TargetKind::Entity(*transport_id)),
                            None,
                        );
                        Ok(())
                    }
                    Some(crate::map::entities::EntityCategory::Unit)
                    | Some(crate::map::entities::EntityCategory::Aircraft) => {

                        let is_transport = category
                            == Some(crate::map::entities::EntityCategory::Aircraft)
                            || self
                                .substrate
                                .entities
                                .get(*transport_id)
                                .and_then(|t| self.object_type(t.type_ref(), rules))
                                .is_some_and(|obj| obj.passengers > 0);
                        if !is_transport {
                            return Err(CommandRefusal::Other);
                        }
                        if category == Some(crate::map::entities::EntityCategory::Aircraft) {
                            if !order_actor_admits(&self.substrate.entities, *transport_id) {
                                return Err(CommandRefusal::Other);
                            }

                            let now = self.session.binary_frame();
                            let _ = self.substrate.mission_assign_exact(
                                *transport_id,
                                crate::sim::mission::MissionId::from_known(MissionType::Unload),
                                now,
                            );
                            return Ok(());
                        }

                        self.apply_megamission_command(
                            *transport_id,
                            MissionType::Unload,
                            None,
                            None,
                            auxiliary,
                            rules,
                            frame_effects,
                        )
                        .result()
                    }
                    _ => Err(CommandRefusal::Other),
                }
            }
            Command::PlantC4 {
                attacker_id,
                target_building_id,
            } => {
                if !command_entity_allowed(
                    &self.substrate.entities,
                    &self.interner,
                    &self.session,
                    &self.houses,
                    command_owner,
                    granted_source,
                    *attacker_id,
                    CommandCapability::Tactical,
                ) {
                    return Err(CommandRefusal::Other);
                }
                if self
                    .substrate
                    .entities
                    .get(*attacker_id)
                    .is_some_and(|e| e.is_deployed())
                {
                    return Err(CommandRefusal::Other);
                }

                let c4_ok = self.substrate.entities.get(*attacker_id).and_then(|e| {
                    let obj = self.object_type(e.type_ref(), rules)?;
                    obj.c4.then_some(())
                });
                if c4_ok.is_none() {
                    return Err(CommandRefusal::Other);
                }

                let target_info = self
                    .substrate
                    .entities
                    .get(*target_building_id)
                    .and_then(|b| {
                        if b.category() != crate::map::entities::EntityCategory::Structure {
                            return None;
                        }
                        if b.death.is_dying() {
                            return None;
                        }
                        let obj = self.object_type(b.type_ref(), rules)?;
                        if !obj.can_c4 || obj.invisible_in_game {
                            return None;
                        }
                        if crate::sim::superweapon::invulnerability::is_invulnerable(
                            b.invulnerability.as_ref(),
                            self.session.binary_frame(),
                        ) {
                            return None;
                        }

                        crate::sim::movement::nav_target_coordinate(
                            crate::sim::components::NavTargetRef::object(*target_building_id),
                            Some(*attacker_id),
                            &self.substrate.entities,
                            &self.substrate.voxel_anims,
                            &self.terrain_objects,
                            self.resolved_terrain.as_ref(),
                            Some((rules, &self.interner)),
                        )
                        .ok()?;
                        Some(())
                    });
                let Some(()) = target_info else {
                    return Err(CommandRefusal::Other);
                };

                self.apply_megamission_command(
                    *attacker_id,
                    MissionType::Sabotage,
                    None,
                    Some(combat::TargetKind::Entity(*target_building_id)),
                    auxiliary,
                    rules,
                    frame_effects,
                )
                .result()
            }
            Command::CaptureBuilding {
                engineer_id,
                target_building_id,
            } => {
                if !command_entity_allowed(
                    &self.substrate.entities,
                    &self.interner,
                    &self.session,
                    &self.houses,
                    command_owner,
                    granted_source,
                    *engineer_id,
                    CommandCapability::Tactical,
                ) {
                    return Err(CommandRefusal::Other);
                }

                let target_info = self
                    .substrate
                    .entities
                    .get(*target_building_id)
                    .and_then(|b| {
                        if b.category() != crate::map::entities::EntityCategory::Structure {
                            return None;
                        }

                        crate::sim::movement::nav_target_coordinate(
                            crate::sim::components::NavTargetRef::object(*target_building_id),
                            Some(*engineer_id),
                            &self.substrate.entities,
                            &self.substrate.voxel_anims,
                            &self.terrain_objects,
                            self.resolved_terrain.as_ref(),
                            Some((rules, &self.interner)),
                        )
                        .ok()
                    });
                if target_info.is_none() {
                    return Err(CommandRefusal::Other);
                }

                self.apply_megamission_command(
                    *engineer_id,
                    MissionType::Capture,
                    None,
                    Some(combat::TargetKind::Entity(*target_building_id)),
                    auxiliary,
                    rules,
                    frame_effects,
                )
                .result()
            }
            Command::LaunchSuperWeapon { .. }
            | Command::CompletePaidSuperWeapon { .. }
            | Command::CancelPaidSuperWeapon { .. }
            | Command::BeginPaidSuperWeapon { .. } => {
                let owner = self.interner.intern_key(command_owner);
                self.apply_superweapon_command_for_house(
                    owner,
                    cmd,
                    rules,
                    overlay_registry,
                    frame_effects,
                )
            }

            Command::EjectBunker { bunker_id } => {
                if !command_entity_allowed(
                    &self.substrate.entities,
                    &self.interner,
                    &self.session,
                    &self.houses,
                    command_owner,
                    granted_source,
                    *bunker_id,
                    CommandCapability::Tactical,
                ) {
                    return Err(CommandRefusal::Other);
                }
                let Some(unit_id) = self
                    .substrate
                    .entities
                    .get(*bunker_id)
                    .and_then(|b| b.bunker.occupant())
                else {
                    return Err(CommandRefusal::Other);
                };
                CommandRefusal::Other.unless(crate::sim::deploy::issue_order(
                    self,
                    unit_id,
                    rules,
                    frame_effects,
                ))
            }
        }
    }

    fn apply_superweapon_command_for_house(
        &mut self,
        owner: InternedId,
        command: &Command,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), CommandRefusal> {
        let sw_type = match command {
            Command::LaunchSuperWeapon { sw_type_id, .. } => Some(*sw_type_id),
            Command::CompletePaidSuperWeapon { selection, .. } => Some(selection.destination),
            Command::BeginPaidSuperWeapon { selection, .. } => Some(selection.source),
            _ => None,
        };
        let applied = match command {
            Command::LaunchSuperWeapon {
                sw_type_id,
                target_rx,
                target_ry,
            } => {

                self.place_super_weapon(
                    rules,
                    owner,
                    *sw_type_id,
                    (*target_rx, *target_ry),
                    overlay_registry,
                    frame_effects,
                )
            }
            Command::CompletePaidSuperWeapon {
                selection,
                target_rx,
                target_ry,
            } => self.fire_super_weapon_selected(
                rules,
                owner,
                selection.destination,
                (*target_rx, *target_ry),
                overlay_registry,
                frame_effects,
                crate::sim::superweapon::SuperWeaponTargetSource::Manual,
                Some(*selection),
            ),
            Command::CancelPaidSuperWeapon { selection } => {
                Self::cancel_paid_super_weapon_selection(
                    &mut self.substrate,
                    &mut self.sound_events,
                    &mut self.super_weapons,
                    rules,
                    owner,
                    *selection,
                )
            }
            Command::BeginPaidSuperWeapon {
                selection,
                target_rx,
                target_ry,
            } => self.fire_super_weapon_selected(
                rules,
                owner,
                selection.source,
                (*target_rx, *target_ry),
                overlay_registry,
                frame_effects,
                crate::sim::superweapon::SuperWeaponTargetSource::Manual,
                Some(*selection),
            ),
            _ => false,
        };
        if applied {
            return Ok(());
        }
        let instance = sw_type.and_then(|sw_type| {
            self.super_weapons
                .get(&owner)
                .and_then(|supers| supers.get(&sw_type))
        });
        Err(match instance {
            Some(instance) if !instance.is_active() => CommandRefusal::Prerequisite,
            None if sw_type.is_some() => CommandRefusal::Prerequisite,
            Some(instance) if !instance.is_ready() => CommandRefusal::NotReady,
            _ => CommandRefusal::Other,
        })
    }
}

fn set_rally_point_for_producers(
    entities: &mut EntityStore,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &mut PlanningState,
    producer_ids: &[u64],
    rx: u16,
    ry: u16,
    ares: bool,
) -> bool {
    for &stable_id in producer_ids {
        execute_archive_event(
            entities,
            terrain_objects,
            session,
            houses,
            terrain,
            planning,
            stable_id,
            Some(crate::sim::combat::TargetKind::Cell(rx, ry)),
            ares,
        );
    }

    true
}

fn execute_archive_event(
    entities: &mut EntityStore,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &mut PlanningState,
    entity_id: u64,
    target: Option<crate::sim::combat::TargetKind>,
    ares: bool,
) -> bool {
    planning_detach_actor(&*entities, session, houses, planning, entity_id);

    if !entities
        .get(entity_id)
        .is_some_and(|object| object.lifecycle.object_alive())
    {
        return false;
    }
    let target = resolve_event_token(&*entities, terrain_objects, terrain, target);
    if let Some(object) = entities.get_mut(entity_id) {

        if ares
            && object.mission.current().known() == Some(crate::sim::mission::MissionType::Selling)
            && object.archive_target().is_none()
        {
            return true;
        }
        object.set_archive_target(target);
    }
    true
}

impl Simulation {

    #[cfg(test)]
    pub(crate) fn order_actor_admits(&self, stable_id: u64) -> bool {
        order_actor_admits(&self.substrate.entities, stable_id)
    }
}

pub(crate) fn order_actor_admits(entities: &EntityStore, stable_id: u64) -> bool {
    entities.get(stable_id).is_some_and(|e| {
        e.lifecycle.object_alive() && e.health.current() > 0 && !e.lifecycle.in_limbo()
    })
}

pub(crate) fn order_object_token_admits(
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    stable_id: u64,
) -> bool {
    if let Some(e) = entities.get(stable_id) {
        e.lifecycle.object_alive() && e.health.current() != 0 && !e.lifecycle.in_limbo()
    } else {

        terrain_objects
            .objects()
            .get(&stable_id)
            .is_some_and(|target| target.is_live() && target.health() != 0)
    }
}

pub(crate) fn duplicate_enter_is_noop(
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    receiver_id: u64,
    destination: Option<combat::TargetKind>,
) -> bool {
    let Some(receiver) = entities.get(receiver_id) else {
        return false;
    };
    if receiver.category() == crate::map::entities::EntityCategory::Structure {
        return false;
    }
    if receiver.mission.current() != crate::sim::mission::MissionId::from_known(MissionType::Enter)
    {
        return false;
    }
    let Some(combat::TargetKind::Entity(destination_id)) =
        resolve_event_token(entities, terrain_objects, terrain, destination)
    else {
        return false;
    };
    let destination_is_building = entities
        .get(destination_id)
        .is_some_and(|d| d.category() == crate::map::entities::EntityCategory::Structure);
    if !destination_is_building {
        return false;
    }
    receiver.seldom.radio_contacts.slot(0) == Some(destination_id)
}

pub(crate) fn event_token_object(
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    token: Option<combat::TargetKind>,
) -> Option<u64> {
    let combat::TargetKind::Entity(id) = token? else {
        return None;
    };
    (entities.contains(id) || terrain_objects.objects().contains_key(&id)).then_some(id)
}

pub(crate) fn resolve_event_token(
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    token: Option<combat::TargetKind>,
) -> Option<combat::TargetKind> {
    match token? {
        combat::TargetKind::Entity(_) => {
            event_token_object(entities, terrain_objects, token).map(combat::TargetKind::Entity)
        }
        combat::TargetKind::Cell(x, y) => {
            crate::sim::cell_rect::get_cellclass_fallback(terrain, i32::from(x), i32::from(y));
            token
        }
    }
}

impl Simulation {

    fn flash_order_object(
        interner: &StringInterner,
        session: &ScenarioSession,
        fog: &FogState,
        house_alliances: &HouseAlliances,
        substrate: &mut ObjectSubstrate,
        actor_id: u64,
        target: Option<combat::TargetKind>,
        destination: Option<combat::TargetKind>,
    ) {
        let Some(combat::TargetKind::Entity(flashed)) = destination.or(target) else {
            return;
        };
        let Some(player) = session.current_house() else {
            return;
        };
        if substrate.entities.get(actor_id).is_some_and(|actor| {
            combat::combat_weapon::is_ally_by_object(
                Some(house_alliances),
                interner,
                player,
                actor.owner(),
            )
        }) {
            Self::flash_object(
                interner,
                session,
                fog,
                house_alliances,
                substrate,
                flashed,
                7,
            );
        }
    }

    fn apply_megamission_command(
        &mut self,
        entity_id: u64,
        mission: MissionType,
        target: Option<combat::TargetKind>,
        destination: Option<combat::TargetKind>,
        auxiliary: MegaMissionTarget,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> MegaMissionExecution {

        if !order_actor_admits(&self.substrate.entities, entity_id) {
            return MegaMissionExecution::ActorRefused;
        }
        for token in [target, destination] {
            if let Some(id) =
                event_token_object(&self.substrate.entities, &self.terrain_objects, token)
                && !order_object_token_admits(&self.substrate.entities, &self.terrain_objects, id)
            {
                return MegaMissionExecution::TokenRefused;
            }
        }
        if mission == MissionType::Enter
            && duplicate_enter_is_noop(
                &self.substrate.entities,
                &self.terrain_objects,
                self.resolved_terrain.as_ref(),
                entity_id,
                destination,
            )
        {
            return MegaMissionExecution::RepeatedEnter;
        }

        self.queue_megamission(
            entity_id,
            mission,
            target,
            destination,
            rules,
            frame_effects,
        );
        Self::flash_order_object(
            &self.interner,
            &self.session,
            &self.fog,
            &self.house_alliances,
            &mut self.substrate,
            entity_id,
            target,
            destination,
        );

        let foot = self
            .substrate
            .entities
            .get(entity_id)
            .is_some_and(|actor| actor.category() != EntityCategory::Structure);
        if mission == MissionType::AreaGuard && foot {

            if let Err(cause) =
                self.assign_target_represented(entity_id, None, rules, frame_effects)
            {
                log::warn!("Area Guard order target for {entity_id} refused: {cause}");
            }

            let post = resolve_event_token(
                &self.substrate.entities,
                &self.terrain_objects,
                self.resolved_terrain.as_ref(),
                target,
            );
            if let Err(cause) = self.assign_destination_represented(
                entity_id,
                post.map(Into::into),
                rules,
                frame_effects,
            ) {
                log::warn!("Area Guard order destination for {entity_id} refused: {cause}");
            }

            let archive = resolve_event_token(
                &self.substrate.entities,
                &self.terrain_objects,
                self.resolved_terrain.as_ref(),
                target,
            );

            if let Some(actor) = self.substrate.entities.get_mut(entity_id) {
                actor.set_archive_target(archive);
            }
            return MegaMissionExecution::Executed;
        }

        let target = resolve_event_token(
            &self.substrate.entities,
            &self.terrain_objects,
            self.resolved_terrain.as_ref(),
            target,
        );

        let _ = self.assign_target_represented(entity_id, target, rules, frame_effects);

        let destination = resolve_event_token(
            &self.substrate.entities,
            &self.terrain_objects,
            self.resolved_terrain.as_ref(),
            destination,
        );
        if let Err(cause) = self.assign_destination_represented(
            entity_id,
            destination.map(Into::into),
            rules,
            frame_effects,
        ) {
            log::warn!("MegaMission destination {entity_id}: {cause}");
        }
        if let Some(target) = target {
            self.open_topped_passengers_take_target(entity_id, Some(target), rules, frame_effects);
        }
        if foot && auxiliary != MegaMissionTarget::Null {
            let auxiliary = match auxiliary {
                MegaMissionTarget::Null => None,
                MegaMissionTarget::Cell { x, y } => {
                    Some(combat::TargetKind::Cell(x as u16, y as u16))
                }
                MegaMissionTarget::Object { id } => {
                    u64::try_from(id).ok().map(combat::TargetKind::Entity)
                }
            };
            let auxiliary = resolve_event_token(
                &self.substrate.entities,
                &self.terrain_objects,
                self.resolved_terrain.as_ref(),
                auxiliary,
            );
            if let Some(actor) = self.substrate.entities.get_mut(entity_id) {
                actor.navigation.set_nav_com_aux(auxiliary.map(Into::into));
            }
        }
        MegaMissionExecution::Executed
    }
}

#[cfg(all(test, tests_sim_world_t_z))]
#[path = "battle_opening_tests.rs"]
mod battle_opening_tests;

#[cfg(all(test, tests_sim_world_t_z))]
mod tests;

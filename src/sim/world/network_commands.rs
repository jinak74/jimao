use super::Simulation;
use super::queued_command::QueuedCommand;
use crate::sim::command::CommandRecord;
use crate::sim::command_queue::DoList;
use crate::sim::command_queue::LocalCommandStage;
use crate::sim::command_queue::NETWORK_SOURCE_COMMAND_CAPACITY;
use crate::sim::command_queue::NativeCommandOccupancy;
use crate::sim::command_queue::{
    NETWORK_COMMAND_CAPACITY, NETWORK_LOCAL_MIRROR_LIMIT, NETWORK_SOURCE_DOLIST_CAPACITY,
};
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::command_schedule::admit_native_command_record;
use crate::sim::world::command_schedule::admit_queued_command;
use crate::sim::world::command_schedule::issue_local_command;
use crate::sim::world::command_schedule::local_command_source;

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct NetworkQueueContext {
    pub frame: u32,
    pub checksum: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkQueuePass {
    Dispatch,

    SkipDispatch,

    Waiting,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, thiserror::Error,
)]
pub enum NetworkInterruption {
    #[error("network scenario initialization differs")]
    ScenariosDiffer,
    #[error("synchronized network event queue is full")]
    QueueFull,
    #[error("network connection stopped responding")]
    ConnectionFailed,

    #[error("this online match needs a newer JIMAO")]
    NewerClientRequired,

    #[error("this game's match start differs from another player's")]
    StartMismatch,

    #[error("another player left before the match started")]
    StartCancelled,
    #[error("the game servers lost contact with each other")]
    FederationLost,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NetworkQueueError {
    #[error("local event {index} has no native record")]
    UnencodedLocalEvent { index: usize },
    #[error(
        "packet consumed {count} local events, beyond the admitted mirror allowance {allowance}"
    )]
    MirrorCapacity { count: usize, allowance: usize },
    #[error("packet mirror {index} does not preserve its local event payload")]
    ChangedLocalEvent { index: usize },
}

pub struct NetworkCommandQueues<'a> {
    entities: &'a EntityStore,
    session: &'a mut ScenarioSession,
    houses: &'a Houses,
    pending_commands: &'a mut DoList<
        crate::sim::world::queued_command::QueuedCommand,
        { NETWORK_COMMAND_CAPACITY },
    >,
    local_commands: &'a mut LocalCommandStage<
        crate::sim::world::queued_command::QueuedCommand,
        { NETWORK_SOURCE_COMMAND_CAPACITY },
    >,
    dispatch_reserved_slots: &'a NativeCommandOccupancy,
    frame_command_admissions: &'a mut Vec<crate::sim::command::CommandEnvelope>,
    replaying_recorded_commands: bool,
}

impl Simulation {

    pub fn network_timing_host_house(&self) -> Option<i8> {
        network_timing_host_house(&self.session, &self.houses)
    }
}

pub fn network_timing_host_house(session: &ScenarioSession, houses: &Houses) -> Option<i8> {
    let timing = session.network_command_timing()?;
    let jol = session.game_mode() == crate::sim::scenario_session::ScenarioGameMode::Jol;
    let eligible = |sender: i8| {
        timing.admits_source(sender)
            && session
                .network_source_house(sender)
                .and_then(|index| houses.order().get(index))
                .and_then(|owner| houses.get(owner))
                .is_some_and(|house| {
                    house.is_human() && !house.left_game() && (jol || !house.is_defeated())
                })
    };
    if jol && eligible(timing.host_house()) {
        return Some(timing.host_house());
    }
    session
        .network_sources(houses.order().len())
        .map(|(sender, _)| sender)
        .find(|&sender| eligible(sender))
}

impl Simulation {

    pub fn network_command_queues(&mut self) -> NetworkCommandQueues<'_> {
        network_command_queues(
            &self.substrate.entities,
            &mut self.session,
            &self.houses,
            &mut self.pending_commands,
            &mut self.local_commands,
            &self.dispatch_reserved_slots,
            &mut self.frame_command_admissions,
            *self.replaying_recorded_commands,
        )
    }
}

pub fn network_command_queues<'w>(
    entities: &'w EntityStore,
    session: &'w mut ScenarioSession,
    houses: &'w Houses,
    pending_commands: &'w mut DoList<
        crate::sim::world::queued_command::QueuedCommand,
        { NETWORK_COMMAND_CAPACITY },
    >,
    local_commands: &'w mut LocalCommandStage<
        crate::sim::world::queued_command::QueuedCommand,
        { NETWORK_SOURCE_COMMAND_CAPACITY },
    >,
    dispatch_reserved_slots: &'w NativeCommandOccupancy,
    frame_command_admissions: &'w mut Vec<crate::sim::command::CommandEnvelope>,
    replaying_recorded_commands: bool,
) -> NetworkCommandQueues<'w> {
    NetworkCommandQueues::new(
        entities,
        session,
        houses,
        pending_commands,
        local_commands,
        dispatch_reserved_slots,
        frame_command_admissions,
        replaying_recorded_commands,
    )
}

impl Simulation {
    pub fn synchronized_network_command_count(&self) -> usize {
        self.pending_commands.native_len()
    }

    pub fn network_mirror_allowance(&self) -> usize {
        network_mirror_allowance(
            &self.session,
            &self.houses,
            &self.pending_commands,
            &self.local_commands,
        )
    }
}

pub fn network_mirror_allowance(
    session: &ScenarioSession,
    houses: &Houses,
    pending_commands: &DoList<
        crate::sim::world::queued_command::QueuedCommand,
        { NETWORK_COMMAND_CAPACITY },
    >,
    local_commands: &LocalCommandStage<
        crate::sim::world::queued_command::QueuedCommand,
        { NETWORK_SOURCE_COMMAND_CAPACITY },
    >,
) -> usize {
    let synchronized = pending_commands.native_len();
    if session.execution_topology().is_lockstep() {
        let source_house = local_command_source(session, houses, local_commands).unwrap_or(0);
        NETWORK_COMMAND_CAPACITY.saturating_sub(synchronized).min(
            NETWORK_SOURCE_DOLIST_CAPACITY
                .saturating_sub(pending_commands.native_house_len(source_house)),
        )
    } else {
        NETWORK_LOCAL_MIRROR_LIMIT.saturating_sub(synchronized)
    }
}

impl<'a> NetworkCommandQueues<'a> {
    pub(super) fn new(
        entities: &'a EntityStore,
        session: &'a mut ScenarioSession,
        houses: &'a Houses,
        pending_commands: &'a mut DoList<
            crate::sim::world::queued_command::QueuedCommand,
            { NETWORK_COMMAND_CAPACITY },
        >,
        local_commands: &'a mut LocalCommandStage<
            crate::sim::world::queued_command::QueuedCommand,
            { NETWORK_SOURCE_COMMAND_CAPACITY },
        >,
        dispatch_reserved_slots: &'a NativeCommandOccupancy,
        frame_command_admissions: &'a mut Vec<crate::sim::command::CommandEnvelope>,
        replaying_recorded_commands: bool,
    ) -> Self {
        Self {
            entities,
            session: &mut *session,
            houses,
            pending_commands: &mut *pending_commands,
            local_commands: &mut *local_commands,
            dispatch_reserved_slots,
            frame_command_admissions: &mut *frame_command_admissions,
            replaying_recorded_commands,
        }
    }

    pub fn local_len(&self) -> usize {
        self.local_commands.len()
    }

    pub fn max_ahead_frames(&self) -> Option<i32> {
        self.session.network_max_ahead_frames()
    }

    pub fn timing(&self) -> Option<&crate::sim::command_queue::NetworkCommandTiming> {
        self.session.network_command_timing()
    }

    pub fn timing_host_house(&self) -> Option<i8> {
        network_timing_host_house(&*self.session, self.houses)
    }

    pub fn install_timing(
        &mut self,
        host_house: i8,
        frame_send_rate: std::num::NonZeroU8,
        houses: impl IntoIterator<Item = i8>,
    ) {
        self.session
            .install_network_command_timing(host_house, frame_send_rate, houses);

        self.pending_commands.set_retime_window(0, 0);
    }

    pub fn game_speed(&self) -> i32 {
        self.session.game_options().game_speed
    }

    pub fn configure_sequenced_clock(&mut self, frames_per_second: u16) {
        self.session.configure_sequenced_clock(frames_per_second);
    }
    pub fn fog_of_war(&self) -> bool {
        self.session.game_options().fog_of_war
    }

    pub fn issue_timing_record(&mut self, record: CommandRecord) -> bool {
        issue_local_command(
            self.entities,
            &*self.session,
            self.houses,
            &mut *self.pending_commands,
            &mut *self.local_commands,
            self.dispatch_reserved_slots,
            &mut *self.frame_command_admissions,
            self.replaying_recorded_commands,
            crate::sim::command::CommandEnvelope::synchronized(record, self.session.tick()),
        )
    }

    pub fn synchronized_len(&self) -> usize {
        self.pending_commands.native_len()
    }

    pub fn mirror_allowance(&self) -> usize {
        network_mirror_allowance(
            &*self.session,
            self.houses,
            &*self.pending_commands,
            &*self.local_commands,
        )
    }

    pub fn local_records(&self) -> Result<Vec<&CommandRecord>, NetworkQueueError> {
        self.local_records_after(std::iter::empty())
    }

    pub fn local_records_after<'r>(
        &self,
        reserved: impl IntoIterator<Item = &'r CommandRecord>,
    ) -> Result<Vec<&CommandRecord>, NetworkQueueError> {
        let mut sources = self.local_commands.iter();
        let mut reserved_count = 0;
        for retained in reserved {
            let source = sources
                .next()
                .ok_or(NetworkQueueError::ChangedLocalEvent {
                    index: reserved_count,
                })?
                .record()
                .ok_or(NetworkQueueError::UnencodedLocalEvent {
                    index: reserved_count,
                })?;
            if source.opcode() != retained.opcode() || source.payload() != retained.payload() {
                return Err(NetworkQueueError::ChangedLocalEvent {
                    index: reserved_count,
                });
            }
            reserved_count += 1;
        }
        let mut records = Vec::new();
        for (offset, entry) in sources
            .take(
                self.mirror_allowance()
                    .min(crate::sim::command_queue::OUT_LIST_CAPACITY)
                    .saturating_sub(reserved_count),
            )
            .enumerate()
        {
            let index = reserved_count + offset;
            match entry.record() {
                Some(record) => records.push(record),
                None if records.is_empty() => {
                    return Err(NetworkQueueError::UnencodedLocalEvent { index });
                }

                None => break,
            }
        }
        Ok(records)
    }

    pub fn commit_local_mirrors(
        &mut self,
        mirrors: &[CommandRecord],
    ) -> Result<(), NetworkQueueError> {
        self.validate_local_prefix(mirrors)?;
        let sources: Vec<_> = self.local_commands.take_prefix(mirrors.len()).collect();
        for (source, mirror) in sources.into_iter().zip(mirrors) {
            let QueuedCommand::Native {
                diagnostic_issue_tick,
                ..
            } = source
            else {
                unreachable!("validated the complete prefix before removal")
            };
            let accepted = admit_queued_command(
                &*self.session,
                &mut *self.pending_commands,
                &*self.local_commands,
                self.dispatch_reserved_slots,
                &mut *self.frame_command_admissions,
                QueuedCommand::Native {
                    record: mirror.clone(),
                    diagnostic_issue_tick,
                },
                true,
                crate::sim::command_queue::DoListInsertion::Back,
            );
            assert!(
                accepted,
                "the reserved network mirror prefix must fit DoList"
            );
        }
        Ok(())
    }

    pub fn commit_local_submission(
        &mut self,
        records: &[CommandRecord],
    ) -> Result<(), NetworkQueueError> {
        self.validate_local_prefix(records)?;
        self.local_commands
            .take_prefix(records.len())
            .for_each(drop);
        Ok(())
    }

    fn validate_local_prefix(&self, mirrors: &[CommandRecord]) -> Result<(), NetworkQueueError> {
        let allowance = self.mirror_allowance().min(self.local_len());
        if mirrors.len() > allowance {
            return Err(NetworkQueueError::MirrorCapacity {
                count: mirrors.len(),
                allowance,
            });
        }
        for (index, (source, mirror)) in self.local_commands.iter().zip(mirrors).enumerate() {
            let source = source
                .record()
                .ok_or(NetworkQueueError::UnencodedLocalEvent { index })?;
            if source.opcode() != mirror.opcode() || source.payload() != mirror.payload() {
                return Err(NetworkQueueError::ChangedLocalEvent { index });
            }
        }
        Ok(())
    }

    pub fn admit_received(&mut self, record: CommandRecord) -> bool {
        if super::planning::planning_dispatch_record(&record) {
            return true;
        }
        admit_native_command_record(
            &*self.session,
            &mut *self.pending_commands,
            &*self.local_commands,
            self.dispatch_reserved_slots,
            &mut *self.frame_command_admissions,
            record,
        )
    }
}

#[cfg(all(test, tests_sim_world_c_o))]
mod tests {
    use super::*;
    use crate::sim::command::{
        ArchiveRecord, Command, CommandEnvelope, GameSpeedRecord, MegaMissionTarget,
    };
    use crate::sim::command_queue::DoListEvent;

    #[test]
    fn local_rally_records_preserve_each_actor_and_refuse_a_partial_batch() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = &retail.rules;
        let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0x443860);
        crate::sim::world::sim_construction::resolve_type_handles(
            &mut sim.interner,
            &mut sim.rule_handles,
            rules,
        );
        let local = sim.interner.get("Americans").unwrap();
        let foreign = sim.interner.get("Russians").unwrap();
        let local_index = sim.houses.order().iter().position(|h| *h == local).unwrap();
        let foreign_index = sim
            .houses
            .order()
            .iter()
            .position(|h| *h == foreign)
            .unwrap();
        let first = sim
            .spawn_object("GAPILE", "Americans", 8, 8, 0, rules)
            .unwrap();
        let second = sim
            .spawn_object("GAPILE", "Russians", 20, 8, 0, rules)
            .unwrap();
        sim.session.set_binary_frame_for_test(73);
        assert!(crate::sim::world::command_schedule::issue_local_command(
            &sim.substrate.entities,
            &sim.session,
            &sim.houses,
            &mut sim.pending_commands,
            &mut sim.local_commands,
            &sim.dispatch_reserved_slots,
            &mut sim.frame_command_admissions,
            *sim.replaying_recorded_commands,
            CommandEnvelope::new(
                local,
                41,
                Command::SetRally {
                    rx: 13,
                    ry: 14,
                    producer_ids: vec![second, first],
                }
            )
        ));
        {
            let queues = network_command_queues(
                &sim.substrate.entities,
                &mut sim.session,
                &sim.houses,
                &mut sim.pending_commands,
                &mut sim.local_commands,
                &sim.dispatch_reserved_slots,
                &mut sim.frame_command_admissions,
                *sim.replaying_recorded_commands,
            );
            let records = queues
                .local_records()
                .expect("rally must be a native wire event");
            assert_eq!(records.len(), 2);
            for (record, actor, owner_index) in [
                (records[0], second, foreign_index),
                (records[1], first, local_index),
            ] {
                assert_eq!(record.opcode(), 0x1e);
                assert_eq!(record.frame_stamp(), 73);
                let event = ArchiveRecord::decode(record).unwrap();
                assert_eq!(event.entity_id, actor as i32);
                assert_eq!(event.target, MegaMissionTarget::Cell { x: 13, y: 14 });
                assert_eq!(record.house_id() as usize, owner_index);
            }
        }
        crate::sim::world::command_schedule::take_frame_commands_for_test(
            &sim.substrate.entities,
            &sim.session,
            &sim.houses,
            &mut sim.pending_commands,
            &mut sim.local_commands,
            &sim.dispatch_reserved_slots,
            &mut sim.frame_command_admissions,
            *sim.replaying_recorded_commands,
        );

        let stop = crate::sim::world::world_commands::encode_stop_record(
            &sim.session,
            &sim.houses,
            local,
            first,
        )
        .unwrap();
        let stop = CommandEnvelope::synchronized(stop, 41);
        let free = crate::sim::world::command_schedule::available_local_command_slots(
            &sim.session,
            &sim.houses,
            &sim.pending_commands,
            &sim.local_commands,
            &sim.dispatch_reserved_slots,
        ) - 1;
        assert!(crate::sim::world::command_schedule::issue_local_commands(
            &sim.substrate.entities,
            &sim.session,
            &sim.houses,
            &mut sim.pending_commands,
            &mut sim.local_commands,
            &sim.dispatch_reserved_slots,
            &mut sim.frame_command_admissions,
            *sim.replaying_recorded_commands,
            std::iter::repeat_n(stop, free)
        ));
        assert!(!crate::sim::world::command_schedule::issue_local_command(
            &sim.substrate.entities,
            &sim.session,
            &sim.houses,
            &mut sim.pending_commands,
            &mut sim.local_commands,
            &sim.dispatch_reserved_slots,
            &mut sim.frame_command_admissions,
            *sim.replaying_recorded_commands,
            CommandEnvelope::new(
                local,
                41,
                Command::SetRally {
                    rx: 15,
                    ry: 16,
                    producer_ids: vec![second, first],
                }
            )
        ));
        assert_eq!(
            sim.pending_local_command_count(),
            free,
            "neither producer's rally is queued"
        );
    }

    #[test]
    fn network_commit_preserves_unsent_headers_and_records_only_accepted_mirrors() {
        let mut sim = Simulation::new();
        let initial_allowance = network_mirror_allowance(
            &sim.session,
            &sim.houses,
            &sim.pending_commands,
            &sim.local_commands,
        );
        let records: Vec<_> = [3, 4, 5]
            .into_iter()
            .map(|speed| {
                GameSpeedRecord {
                    house_id: 0,
                    frame: 7,
                    speed,
                }
                .encode()
                .unwrap()
            })
            .collect();
        for record in &records {
            assert!(crate::sim::world::command_schedule::issue_local_command(
                &sim.substrate.entities,
                &sim.session,
                &sim.houses,
                &mut sim.pending_commands,
                &mut sim.local_commands,
                &sim.dispatch_reserved_slots,
                &mut sim.frame_command_admissions,
                *sim.replaying_recorded_commands,
                CommandEnvelope::synchronized(record.clone(), 9)
            ));
        }
        let mut mirror = records[0].clone();
        mirror.set_issue_header(mirror.opcode(), 2, 25);
        let mut queues = NetworkCommandQueues::new(
            &sim.substrate.entities,
            &mut sim.session,
            &sim.houses,
            &mut sim.pending_commands,
            &mut sim.local_commands,
            &sim.dispatch_reserved_slots,
            &mut sim.frame_command_admissions,
            *sim.replaying_recorded_commands,
        );
        assert_eq!(
            queues.local_records().unwrap(),
            records.iter().collect::<Vec<_>>()
        );
        queues.commit_local_mirrors(&[mirror.clone()]).unwrap();
        assert_eq!(queues.local_len(), 2);
        assert_eq!(queues.synchronized_len(), 1);
        assert_eq!(
            queues.local_records().unwrap(),
            records[1..].iter().collect::<Vec<_>>()
        );
        assert_eq!(
            sim.pending_commands.iter().next().unwrap().record(),
            Some(&mirror)
        );
        assert_eq!(sim.frame_command_admissions.len(), 1);
        assert_eq!(sim.synchronized_network_command_count(), 1);
        assert_eq!(
            network_mirror_allowance(
                &sim.session,
                &sim.houses,
                &sim.pending_commands,
                &sim.local_commands
            ),
            initial_allowance - 1
        );
        assert!(matches!(&sim.frame_command_admissions[0].payload,
            Command::SynchronizedRecord { record } if record == &mirror));
    }

    #[test]
    fn bad_mirror_does_not_remove_the_local_prefix() {
        let mut sim = Simulation::new();
        let record = GameSpeedRecord {
            house_id: 0,
            frame: 7,
            speed: 3,
        }
        .encode()
        .unwrap();
        crate::sim::world::command_schedule::issue_local_command(
            &sim.substrate.entities,
            &sim.session,
            &sim.houses,
            &mut sim.pending_commands,
            &mut sim.local_commands,
            &sim.dispatch_reserved_slots,
            &mut sim.frame_command_admissions,
            *sim.replaying_recorded_commands,
            CommandEnvelope::synchronized(record.clone(), 9),
        );
        let bad = GameSpeedRecord {
            house_id: 0,
            frame: 25,
            speed: 6,
        }
        .encode()
        .unwrap();
        let mut queues = NetworkCommandQueues::new(
            &sim.substrate.entities,
            &mut sim.session,
            &sim.houses,
            &mut sim.pending_commands,
            &mut sim.local_commands,
            &sim.dispatch_reserved_slots,
            &mut sim.frame_command_admissions,
            *sim.replaying_recorded_commands,
        );
        assert_eq!(
            queues.commit_local_mirrors(&[bad]),
            Err(NetworkQueueError::ChangedLocalEvent { index: 0 })
        );
        assert_eq!(queues.local_records().unwrap(), [&record]);
        assert_eq!(queues.synchronized_len(), 0);
    }

    #[test]
    fn received_records_use_the_full_queue_without_spending_local_mirror_allowance() {
        let mut sim = Simulation::new();
        let record = GameSpeedRecord {
            house_id: 0,
            frame: 7,
            speed: 3,
        }
        .encode()
        .unwrap();
        let mut queues = NetworkCommandQueues::new(
            &sim.substrate.entities,
            &mut sim.session,
            &sim.houses,
            &mut sim.pending_commands,
            &mut sim.local_commands,
            &sim.dispatch_reserved_slots,
            &mut sim.frame_command_admissions,
            *sim.replaying_recorded_commands,
        );
        let capacity = crate::sim::command_queue::SINGLE_PLAYER_DOLIST_CAPACITY;
        for _ in 0..capacity {
            assert!(queues.admit_received(record.clone()));
        }
        assert_eq!(queues.mirror_allowance(), 0);
        assert!(!queues.admit_received(record));
        assert_eq!(queues.synchronized_len(), capacity);
        assert!(
            sim.pending_commands
                .iter()
                .all(|entry| !entry.is_processed())
        );
    }

    #[test]
    fn received_plan_dispatch_is_dropped() {
        let mut sim = Simulation::new();
        let mut record =
            CommandRecord::encode(crate::sim::command::MEGAMISSION_OPCODE, 0, 7, &[]).unwrap();
        record.payload_mut()[22] = 2;
        let mut queues = NetworkCommandQueues::new(
            &sim.substrate.entities,
            &mut sim.session,
            &sim.houses,
            &mut sim.pending_commands,
            &mut sim.local_commands,
            &sim.dispatch_reserved_slots,
            &mut sim.frame_command_admissions,
            *sim.replaying_recorded_commands,
        );
        assert!(queues.admit_received(record.clone()));
        assert_eq!(queues.synchronized_len(), 0);
        record.payload_mut()[22] = 1;
        assert!(queues.admit_received(record));
        assert_eq!(queues.synchronized_len(), 1);
    }
}

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "network_wait_tests.rs"]
mod network_wait_tests;

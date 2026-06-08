use crate::sim::game_options::GAME_SPEED_90_TPS;

fn speed_frame_budget(game_speed: i32) -> (i32, i32) {
    match game_speed as u32 {
        speed if speed == u32::from(GAME_SPEED_90_TPS) => (60, 90),
        0 => (40, 60),
        1 => (40, 45),
        2 => (30, 30),
        3 => (20, 20),
        4 => (20, 15),
        5 => (20, 12),
        _ => (10, 10),
    }
}

pub fn frame_rate_for_game_speed(game_speed: i32) -> u16 {
    speed_frame_budget(game_speed).1 as u16
}

pub fn game_speed_for_frame_rate(frames_per_second: u16) -> Option<i32> {
    (0..=u8::MAX)
        .filter(|&speed| crate::sim::game_options::is_selectable_game_speed(speed))
        .map(i32::from)
        .find(|&speed| speed_frame_budget(speed).1 == i32::from(frames_per_second))
}

pub fn cooperative_continuation_timing(game_speed: i32, pings: &[i32]) -> (i32, i32) {
    let (max_ahead, _) = speed_frame_budget(game_speed);
    let ping = pings.iter().copied().fold(0, i32::max);
    let latency_fudge = if ping > 1000 { 2 } else { 1 };
    (max_ahead, latency_fudge)
}

#[cfg(all(test, tests_net))]
mod tests {
    use std::num::NonZeroU8;

    use serde::{Deserialize, Serialize};

    use crate::sim::command::{
        COMMAND_RECORD_LEN, CommandRecord, CommandRecordError, MEGAMISSION_STAGE_CAPACITY,
    };
    use crate::sim::command_queue::{
        ChecksumMismatch, CommandDispatchClock, CommandDispatchHouse, CommandDispatchMode,
        DispatchSummary, DoList, DoListEvent, DoListHost, DoListRetimeWindow,
        FRAMEINFO_EVENT_OPCODE, FrameInfo, FrameInfoCompareGate, MultiplayerChecksumHistory,
        SemanticEventHeader,
    };
    use crate::sim::game_options::is_selectable_game_speed;
    use crate::sim::intern::InternedId;

    #[test]
    fn cooperative_continuation_timing_follows_the_speed_table_and_ping() {
        let speeds: Vec<i32> = [0, 1, 2, 3, 4, 5, 6, -1]
            .into_iter()
            .map(|speed| super::cooperative_continuation_timing(speed, &[]).0)
            .collect();
        assert_eq!(speeds, [40, 40, 30, 20, 20, 20, 10, 10]);
        assert_eq!(
            super::cooperative_continuation_timing(2, &[0, 1000]),
            (30, 1)
        );
        assert_eq!(
            super::cooperative_continuation_timing(2, &[999, -5]),
            (30, 1)
        );
        assert_eq!(
            super::cooperative_continuation_timing(2, &[200, 1001]),
            (30, 2)
        );
    }

    #[test]
    fn ninety_tick_preset_keeps_its_cooperative_frame_budget() {
        let speed = i32::from(super::GAME_SPEED_90_TPS);
        assert_eq!(super::cooperative_continuation_timing(speed, &[0; 2]), (60, 1));
        assert_eq!(super::speed_frame_budget(7), (10, 10));
    }

    #[test]
    fn selectable_game_speeds_round_trip_through_simulation_frame_rates() {
        let mut rates = Vec::new();
        for speed in (0..=u8::MAX).filter(|&speed| is_selectable_game_speed(speed)) {
            let rate = super::frame_rate_for_game_speed(i32::from(speed));
            assert_eq!(super::game_speed_for_frame_rate(rate), Some(i32::from(speed)));
            rates.push(rate);
        }
        assert_eq!(rates, [60, 45, 30, 20, 15, 12, 10, 90]);
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    struct SynchronizedCommand {
        record: CommandRecord,
    }

    impl DoListEvent for SynchronizedCommand {
        fn native_record(&self) -> Option<&CommandRecord> {
            Some(&self.record)
        }

        fn native_record_mut(&mut self) -> Option<&mut CommandRecord> {
            Some(&mut self.record)
        }

        fn semantic_header(&self) -> Option<SemanticEventHeader> {
            None
        }

        fn consumes_native_dolist_slot(&self) -> bool {
            true
        }

        fn is_processed(&self) -> bool {
            self.record.is_processed()
        }

        fn mark_processed(&mut self) {
            self.record.mark_processed();
        }

        fn clear_processed(&mut self) {
            self.record.clear_processed();
        }
    }

    impl SynchronizedCommand {
        fn opaque(record: CommandRecord) -> Self {
            Self { record }
        }

        fn record(&self) -> &CommandRecord {
            &self.record
        }

        fn payload_mut(&mut self) -> &mut [u8] {
            self.record.payload_mut()
        }
    }

    #[derive(Debug, Clone, Copy)]
    enum DispatchMode<'a> {
        Offline,
        Network {
            checksum_history: &'a MultiplayerChecksumHistory,
            frame_info_gate: FrameInfoCompareGate,
        },
    }

    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    struct SynchronizedCommandQueue {
        do_list: DoList<SynchronizedCommand>,
    }

    impl SynchronizedCommandQueue {
        fn new() -> Self {
            Self::default()
        }

        fn do_list_len(&self) -> usize {
            self.do_list.len()
        }

        fn synchronized_records(&self) -> impl Iterator<Item = &SynchronizedCommand> {
            self.do_list.iter()
        }

        fn apply_timing_update(
            &mut self,
            event_frame: i32,
            previous_max_ahead: u16,
            previous_frame_send_rate: NonZeroU8,
            proposed_max_ahead: u16,
            proposed_frame_send_rate: NonZeroU8,
            scenario_subtracts_ten: bool,
        ) -> u16 {
            let mut window = self.do_list.retime_window();
            let adjusted = window.apply_timing_update(
                event_frame,
                previous_max_ahead,
                previous_frame_send_rate,
                proposed_max_ahead,
                proposed_frame_send_rate,
                scenario_subtracts_ten,
            );
            let (start, end) = window.bounds();
            self.do_list.set_retime_window(start, end);
            adjusted
        }

        fn admit(&mut self, command: SynchronizedCommand) -> bool {
            self.do_list.admit(command)
        }

        fn admit_bytes(&mut self, bytes: &[u8]) -> Result<bool, CommandRecordError> {
            let record = CommandRecord::admit_exact(bytes)?;
            Ok(self.admit(SynchronizedCommand::opaque(record)))
        }

        fn dispatch_due_offline<A, F>(
            &mut self,
            current_frame: i32,
            houses: &[CommandDispatchHouse],
            adjust_megamissions: A,
            execute: F,
        ) -> DispatchSummary
        where
            A: FnMut(InternedId, &mut [SynchronizedCommand]),
            F: FnMut(InternedId, &SynchronizedCommand, bool),
        {
            self.dispatch_due_inner(
                current_frame,
                houses,
                DispatchMode::Offline,
                |_, _| {},
                adjust_megamissions,
                execute,
            )
            .expect("checksum comparison is disabled")
        }

        fn dispatch_due_network<L, A, F>(
            &mut self,
            current_frame: i32,
            houses: &[CommandDispatchHouse],
            checksum_history: &MultiplayerChecksumHistory,
            frame_info_gate: FrameInfoCompareGate,
            handle_late_record: L,
            adjust_megamissions: A,
            execute: F,
        ) -> Result<DispatchSummary, ChecksumMismatch>
        where
            L: FnMut(InternedId, &SynchronizedCommand),
            A: FnMut(InternedId, &mut [SynchronizedCommand]),
            F: FnMut(InternedId, &SynchronizedCommand, bool),
        {
            self.dispatch_due_inner(
                current_frame,
                houses,
                DispatchMode::Network {
                    checksum_history,
                    frame_info_gate,
                },
                handle_late_record,
                adjust_megamissions,
                execute,
            )
        }

        fn dispatch_due_inner<L, A, F>(
            &mut self,
            current_frame: i32,
            houses: &[CommandDispatchHouse],
            mode: DispatchMode<'_>,
            mut handle_late_record: L,
            mut adjust_megamissions: A,
            mut execute: F,
        ) -> Result<DispatchSummary, ChecksumMismatch>
        where
            L: FnMut(InternedId, &SynchronizedCommand),
            A: FnMut(InternedId, &mut [SynchronizedCommand]),
            F: FnMut(InternedId, &SynchronizedCommand, bool),
        {
            let dispatch_mode = match mode {
                DispatchMode::Offline => CommandDispatchMode::Offline,
                DispatchMode::Network { .. } => CommandDispatchMode::Network,
            };
            let mut host = RawDispatchHost {
                current_frame,
                mode,
                handle_late_record: &mut handle_late_record,
                adjust_megamissions: &mut adjust_megamissions,
                execute: &mut execute,
            };
            self.do_list.dispatch(
                CommandDispatchClock {
                    native_frame: current_frame,
                    execute_tick: 0,
                },
                houses,
                dispatch_mode,
                &mut host,
            )
        }
    }

    struct RawDispatchHost<'a, L, A, F> {
        current_frame: i32,
        mode: DispatchMode<'a>,
        handle_late_record: &'a mut L,
        adjust_megamissions: &'a mut A,
        execute: &'a mut F,
    }

    impl<L, A, F> DoListHost<SynchronizedCommand> for RawDispatchHost<'_, L, A, F>
    where
        L: FnMut(InternedId, &SynchronizedCommand),
        A: FnMut(InternedId, &mut [SynchronizedCommand]),
        F: FnMut(InternedId, &SynchronizedCommand, bool),
    {
        type Error = ChecksumMismatch;

        fn late_entry(&mut self, house: CommandDispatchHouse, entry: &SynchronizedCommand) {
            (self.handle_late_record)(house.owner, entry);
        }

        fn frame_info(
            &mut self,
            _house: CommandDispatchHouse,
            entry: &SynchronizedCommand,
        ) -> Result<bool, Self::Error> {
            let DispatchMode::Network {
                checksum_history,
                frame_info_gate,
            } = self.mode
            else {
                return Ok(false);
            };
            if !frame_info_gate.allows_compare(self.current_frame) {
                return Ok(false);
            }
            let frame_info =
                FrameInfo::decode(&entry.record).expect("dispatch checked FRAMEINFO opcode");
            checksum_history.compare(frame_info)?;
            Ok(true)
        }

        fn adjust_megamissions(
            &mut self,
            house: CommandDispatchHouse,
            entries: &mut [SynchronizedCommand],
        ) {
            (self.adjust_megamissions)(house.owner, entries);
        }

        fn execute(
            &mut self,
            house: CommandDispatchHouse,
            entry: &SynchronizedCommand,
            is_late: bool,
            _retime_window: &mut DoListRetimeWindow,
        ) {
            (self.execute)(house.owner, entry, is_late);
        }
    }

    fn opaque(opcode: u8, house: i32, frame: i32, payload: &[u8]) -> SynchronizedCommand {
        SynchronizedCommand::opaque(CommandRecord::encode(opcode, house, frame, payload).unwrap())
    }

    fn eligible(owner: InternedId, house_id: i8) -> CommandDispatchHouse {
        CommandDispatchHouse::new(owner, house_id, true)
    }

    fn nonzero_u8(value: u8) -> NonZeroU8 {
        NonZeroU8::new(value).unwrap()
    }

    #[test]
    fn gsi_16_02_retime_prepass_scans_the_complete_snapshot_and_persists() {
        let owner = InternedId::from_index(3);
        let mut queue = SynchronizedCommandQueue::new();
        for (opcode, frame, payload) in [
            (0x15, 100, 0),
            (0x15, 101, 1),
            (FRAMEINFO_EVENT_OPCODE, 110, 2),
            (0x15, 119, 3),
            (0x15, 120, 4),
            (0x15, 130, 5),
        ] {
            assert!(queue.admit(opaque(opcode, 0, frame, &[payload])));
        }
        queue
            .do_list
            .iter_mut()
            .nth(3)
            .unwrap()
            .record
            .mark_processed();
        let unchanged_parts = queue
            .synchronized_records()
            .map(|command| {
                (
                    command.record().opcode(),
                    command.record().flags(),
                    command.record().house_id(),
                    command.record().payload().to_vec(),
                )
            })
            .collect::<Vec<_>>();

        assert_eq!(
            queue.apply_timing_update(100, 10, nonzero_u8(5), 20, nonzero_u8(10), false,),
            20
        );
        let encoded = crate::util::save_codec::serialize(&queue).unwrap();
        let mut restored: SynchronizedCommandQueue =
            crate::util::save_codec::deserialize(&encoded).unwrap();

        let ineligible_house = CommandDispatchHouse::new(owner, 0, false);
        let history = MultiplayerChecksumHistory::new();
        restored
            .dispatch_due_network(
                99,
                &[ineligible_house],
                &history,
                FrameInfoCompareGate::OPEN,
                |_, _| panic!("no record is late"),
                |_, _| panic!("no MegaMission is due"),
                |_, _, _| panic!("house eligibility is checked after retiming"),
            )
            .unwrap();

        assert_eq!(
            restored
                .synchronized_records()
                .map(|command| command.record().frame_stamp())
                .collect::<Vec<_>>(),
            vec![100, 120, 110, 120, 120, 130]
        );
        assert_eq!(
            restored
                .synchronized_records()
                .map(|command| {
                    (
                        command.record().opcode(),
                        command.record().flags(),
                        command.record().house_id(),
                        command.record().payload().to_vec(),
                    )
                })
                .collect::<Vec<_>>(),
            unchanged_parts
        );
        assert!(
            restored
                .synchronized_records()
                .nth(3)
                .unwrap()
                .record()
                .is_processed(),
            "processed records are retimed without clearing their flag"
        );

        assert!(restored.admit(opaque(0x15, 0, 115, &[6])));
        restored
            .dispatch_due_network(
                99,
                &[ineligible_house],
                &history,
                FrameInfoCompareGate::OPEN,
                |_, _| {},
                |_, _| {},
                |_, _, _| {},
            )
            .unwrap();
        assert_eq!(
            restored
                .synchronized_records()
                .last()
                .unwrap()
                .record()
                .frame_stamp(),
            120,
            "the retime window is not consumed by a dispatch"
        );
    }

    #[test]
    fn gsi_16_02_timing_update_applies_scenario_adjustment_and_clears_on_nonincrease() {
        let mut queue = SynchronizedCommandQueue::new();
        queue.do_list.set_retime_window(1, 2);

        assert_eq!(
            queue.apply_timing_update(100, 15, nonzero_u8(5), 20, nonzero_u8(5), true,),
            10
        );
        assert_eq!(queue.do_list.retime_window().bounds(), (0, 0));
    }

    #[test]
    fn gsi_16_02_executed_update_affects_the_next_dispatch_prepass() {
        let owner = InternedId::from_index(3);
        let history = MultiplayerChecksumHistory::new();
        let mut queue = SynchronizedCommandQueue::new();
        assert!(queue.admit(opaque(0x20, 0, 100, &[0])));
        assert!(queue.admit(opaque(0x15, 0, 110, &[1])));

        let mut saw_timing_update = false;
        queue
            .dispatch_due_network(
                100,
                &[eligible(owner, 0)],
                &history,
                FrameInfoCompareGate::OPEN,
                |_, _| panic!("no record is late"),
                |_, _| panic!("no MegaMission is due"),
                |_, command, _| {
                    assert_eq!(command.record().opcode(), 0x20);
                    saw_timing_update = true;
                },
            )
            .unwrap();
        assert!(saw_timing_update);
        assert_eq!(
            queue
                .synchronized_records()
                .next()
                .unwrap()
                .record()
                .frame_stamp(),
            110,
            "the update is published after its dispatch call's prepass"
        );

        queue.apply_timing_update(100, 10, nonzero_u8(5), 20, nonzero_u8(10), false);
        let summary = queue
            .dispatch_due_network(
                110,
                &[eligible(owner, 0)],
                &history,
                FrameInfoCompareGate::OPEN,
                |_, _| panic!("the command must be retimed before lateness handling"),
                |_, _| panic!("no MegaMission is due"),
                |_, _, _| panic!("the command must not execute inside the widened window"),
            )
            .unwrap();
        assert_eq!(summary.executed, 0);
        assert_eq!(
            queue
                .synchronized_records()
                .next()
                .unwrap()
                .record()
                .frame_stamp(),
            120
        );

        let mut executed = Vec::new();
        let summary = queue
            .dispatch_due_network(
                120,
                &[eligible(owner, 0)],
                &history,
                FrameInfoCompareGate::OPEN,
                |_, _| panic!("the retimed command is not late"),
                |_, _| {},
                |_, command, _| executed.push(command.record().payload()[0]),
            )
            .unwrap();
        assert_eq!(summary.executed, 1);
        assert_eq!(executed, vec![1]);
    }

    #[test]
    fn network_dispatch_skips_late_non_timing_records_and_retires_reachable_head() {
        let owner = InternedId::from_index(7);
        let history = MultiplayerChecksumHistory::new();
        let mut queue = SynchronizedCommandQueue::new();
        assert!(queue.admit(opaque(0x15, 0, 10, &[1])));
        assert!(queue.admit(opaque(0x15, 0, 9, &[2])));

        let mut observed = Vec::new();
        let mut late_records = Vec::new();
        let summary = queue
            .dispatch_due_network(
                10,
                &[eligible(owner, 0)],
                &history,
                FrameInfoCompareGate::OPEN,
                |late_owner, command| {
                    assert!(!command.record().is_processed());
                    late_records.push((late_owner, command.record().payload()[0]));
                },
                |_, _| {},
                |_, command, late| observed.push((command.record().payload()[0], late)),
            )
            .unwrap();

        assert_eq!(observed, vec![(1, false)]);
        assert_eq!(late_records, vec![(owner, 2)]);
        assert_eq!(summary.executed, 1);
        assert_eq!(summary.late_executed, 0);
        assert_eq!(summary.late_skipped, 1);
        assert_eq!(summary.retired, 2);
        assert_eq!(queue.do_list_len(), 0);
    }

    #[test]
    fn skipped_late_network_record_stays_unmarked_behind_a_future_head() {
        let owner = InternedId::from_index(7);
        let history = MultiplayerChecksumHistory::new();
        let mut queue = SynchronizedCommandQueue::new();
        assert!(queue.admit(opaque(0x15, 0, 11, &[1])));
        assert!(queue.admit(opaque(0x15, 0, 9, &[2])));

        let summary = queue
            .dispatch_due_network(
                10,
                &[eligible(owner, 0)],
                &history,
                FrameInfoCompareGate::OPEN,
                |_, command| assert!(!command.record().is_processed()),
                |_, _| {},
                |_, _, _| panic!("late network record must not execute"),
            )
            .unwrap();

        assert_eq!(summary.executed, 0);
        assert_eq!(summary.late_executed, 0);
        assert_eq!(summary.late_skipped, 1);
        assert_eq!(summary.retired, 0);
        assert_eq!(queue.do_list_len(), 2);
        assert!(
            !queue
                .synchronized_records()
                .nth(1)
                .unwrap()
                .record()
                .is_processed()
        );
    }

    #[test]
    fn late_network_transport_hook_follows_house_then_fifo_order() {
        let owner_a = InternedId::from_index(7);
        let owner_b = InternedId::from_index(8);
        let history = MultiplayerChecksumHistory::new();
        let mut queue = SynchronizedCommandQueue::new();
        assert!(queue.admit(opaque(0x15, 0, 11, &[0])));
        assert!(queue.admit(opaque(0x15, 1, 9, &[0xb1])));
        assert!(queue.admit(opaque(0x15, 0, 9, &[0xa1])));
        assert!(queue.admit(opaque(0x15, 1, 9, &[0xb2])));
        assert!(queue.admit(opaque(0x15, 0, 9, &[0xa2])));

        let mut late_order = Vec::new();
        let summary = queue
            .dispatch_due_network(
                10,
                &[eligible(owner_a, 0), eligible(owner_b, 1)],
                &history,
                FrameInfoCompareGate::OPEN,
                |owner, command| {
                    assert!(!command.record().is_processed());
                    late_order.push((owner, command.record().payload()[0]));
                },
                |_, _| {},
                |_, _, _| panic!("late network record must not execute"),
            )
            .unwrap();

        assert_eq!(
            late_order,
            vec![
                (owner_a, 0xa1),
                (owner_a, 0xa2),
                (owner_b, 0xb1),
                (owner_b, 0xb2),
            ]
        );
        assert_eq!(summary.late_skipped, 4);
        assert_eq!(summary.retired, 0);
        assert!(
            queue
                .synchronized_records()
                .skip(1)
                .all(|command| !command.record().is_processed())
        );
    }

    #[test]
    fn due_scan_executes_late_unknown_bytes_consumes_timing_and_retains_future() {
        let owner = InternedId::from_index(7);
        let mut queue = SynchronizedCommandQueue::new();

        let mut late_bytes = [0x7b; COMMAND_RECORD_LEN];
        late_bytes[0] = 0xfe;
        late_bytes[1] = 0x80;
        late_bytes[2] = 0;
        late_bytes[3..7].copy_from_slice(&9_i32.to_le_bytes());
        queue.admit_bytes(&late_bytes).unwrap();
        queue.admit(opaque(0x1c, 0, 10, &[1, 2]));
        queue.admit(opaque(0x15, 0, 11, &[3, 4]));

        let mut observed = Vec::new();
        let summary = queue.dispatch_due_offline(
            10,
            &[eligible(owner, 0)],
            |_, _| {},
            |registered_owner, command, late| {
                observed.push((
                    registered_owner,
                    command.record().clone().into_bytes(),
                    late,
                    command.record().is_processed(),
                ));
            },
        );

        assert_eq!(observed.len(), 1);
        assert_eq!(observed[0].0, owner);
        assert_eq!(observed[0].1[0], 0xfe);
        assert_eq!(observed[0].1[1], 0x80);
        assert!(observed[0].1[7..].iter().all(|byte| *byte == 0x7b));
        assert!(observed[0].2);
        assert!(!observed[0].3, "bit 0 is marked after execution");
        assert_eq!(summary.executed, 1);
        assert_eq!(summary.late_executed, 1);
        assert_eq!(summary.timing_consumed, 1);
        assert_eq!(summary.retired, 2);
        assert_eq!(queue.do_list_len(), 1);
        assert_eq!(
            queue
                .synchronized_records()
                .next()
                .unwrap()
                .record()
                .frame_stamp(),
            11
        );
    }

    #[test]
    fn processed_records_behind_a_future_head_stay_marked_until_head_can_retire() {
        let owner = InternedId::from_index(1);
        let mut queue = SynchronizedCommandQueue::new();
        queue.admit(opaque(0x15, 0, 12, &[]));
        queue.admit(opaque(0x15, 0, 10, &[]));

        let summary =
            queue.dispatch_due_offline(10, &[eligible(owner, 0)], |_, _| {}, |_, _, _| {});
        assert_eq!(summary.executed, 1);
        assert_eq!(summary.retired, 0);
        assert!(
            !queue
                .synchronized_records()
                .next()
                .unwrap()
                .record()
                .is_processed()
        );
        assert!(
            queue
                .synchronized_records()
                .nth(1)
                .unwrap()
                .record()
                .is_processed()
        );
    }

    fn assert_queue_only_opcode_is_marked_without_execute(opcode: u8) {
        let owner = InternedId::from_index(1);
        let mut queue = SynchronizedCommandQueue::new();
        queue.admit(opaque(0x15, 0, 11, &[]));
        queue.admit(opaque(opcode, 0, 10, &[1]));

        let summary = queue.dispatch_due_offline(
            10,
            &[eligible(owner, 0)],
            |_, _| panic!("queue-only records are not MegaMissions"),
            |_, _, _| panic!("queue-only records must not reach EventClass execute"),
        );

        assert_eq!(summary.executed, 0);
        assert_eq!(summary.retired, 0);
        assert!(
            queue
                .synchronized_records()
                .nth(1)
                .unwrap()
                .record()
                .is_processed()
        );
    }

    #[test]
    fn options_reaches_only_the_current_players_executor() {

        let local = InternedId::from_index(1);
        let peer = InternedId::from_index(2);
        let mut queue = SynchronizedCommandQueue::new();
        queue.admit(opaque(0x0c, 0, 10, &[]));
        queue.admit(opaque(0x0c, 1, 10, &[]));
        let mut observed = Vec::new();
        let summary = queue.dispatch_due_offline(
            10,
            &[
                eligible(local, 0).with_current_player(true),
                eligible(peer, 1),
            ],
            |_, _| {},
            |owner, event, _| observed.push((owner, event.record().opcode())),
        );
        assert_eq!(observed, [(local, 0x0c)]);
        assert_eq!(summary.executed, 1);
        assert_eq!(summary.retired, 2);
    }

    #[test]
    fn remote_opcode_0c_is_marked_without_event_execute() {
        assert_queue_only_opcode_is_marked_without_execute(0x0c);
    }

    #[test]
    fn opcode_22_is_marked_without_event_execute() {
        assert_queue_only_opcode_is_marked_without_execute(0x22);
    }

    #[test]
    fn megamission_batch_hook_sees_ordered_run_and_mutations_reach_execute() {
        let owner = InternedId::from_index(5);
        let mut queue = SynchronizedCommandQueue::new();
        queue.admit(opaque(0x04, 0, 10, &[1]));
        queue.admit(opaque(0x15, 0, 10, &[2]));
        queue.admit(opaque(0x04, 0, 10, &[3]));

        let mut order = Vec::new();
        let mut batches = Vec::new();
        let summary = queue.dispatch_due_offline(
            10,
            &[eligible(owner, 0)],
            |batch_owner, batch| {
                batches.push((
                    batch_owner,
                    batch
                        .iter()
                        .map(|command| command.record().payload()[0])
                        .collect::<Vec<_>>(),
                ));
                batch[0].payload_mut()[0] = 10;
                batch[1].payload_mut()[0] = 30;
            },
            |_, command, _| {
                order.push((command.record().opcode(), command.record().payload()[0]));
                assert!(
                    !command.record().is_processed(),
                    "the staged copy retains its pre-acknowledgement flags"
                );
            },
        );

        assert_eq!(batches, vec![(owner, vec![1, 3])]);
        assert_eq!(order, vec![(0x15, 2), (0x04, 10), (0x04, 30)]);
        assert_eq!(summary.executed, 3);
        assert_eq!(summary.retired, 3);
    }

    #[test]
    fn megamission_staging_drops_the_257th_due_record() {
        let owner = InternedId::from_index(5);
        let mut queue = SynchronizedCommandQueue::new();
        for payload in 0..=MEGAMISSION_STAGE_CAPACITY {
            assert!(queue.admit(opaque(0x04, 0, 10, &[payload as u8])));
        }

        let mut executed = 0;
        let summary = queue.dispatch_due_offline(
            10,
            &[eligible(owner, 0)],
            |_, batch| assert_eq!(batch.len(), MEGAMISSION_STAGE_CAPACITY),
            |_, _, _| executed += 1,
        );

        assert_eq!(executed, MEGAMISSION_STAGE_CAPACITY);
        assert_eq!(summary.executed, MEGAMISSION_STAGE_CAPACITY);
        assert_eq!(summary.megamission_dropped, 1);
        assert_eq!(summary.retired, MEGAMISSION_STAGE_CAPACITY + 1);
    }

    #[test]
    fn ineligible_ai_house_is_skipped_without_reindexing_later_house_ids() {
        let owner_0 = InternedId::from_index(10);
        let owner_1 = InternedId::from_index(11);
        let owner_2 = InternedId::from_index(12);
        let mut queue = SynchronizedCommandQueue::new();
        assert!(queue.admit(opaque(0x15, 1, 10, &[1])));
        assert!(queue.admit(opaque(0x15, 2, 10, &[2])));

        let houses = [
            CommandDispatchHouse::new(owner_0, 0, true),
            CommandDispatchHouse::new(owner_1, 1, false),
            CommandDispatchHouse::new(owner_2, 2, true),
        ];
        let mut observed = Vec::new();
        let summary = queue.dispatch_due_offline(
            10,
            &houses,
            |_, _| {},
            |owner, command, _| observed.push((owner, command.record().house_id())),
        );

        assert_eq!(observed, vec![(owner_2, 2)]);
        assert_eq!(summary.executed, 1);
        assert_eq!(summary.retired, 0);
        assert!(
            !queue
                .synchronized_records()
                .next()
                .unwrap()
                .record()
                .is_processed()
        );
        assert!(
            queue
                .synchronized_records()
                .nth(1)
                .unwrap()
                .record()
                .is_processed()
        );
    }

    #[test]
    fn frame_info_overwrites_only_verified_fields() {
        let original = [0xa4; COMMAND_RECORD_LEN];
        let mut record = CommandRecord::decode_exact(&original).unwrap();
        FrameInfo {
            house_id: 3,
            event_frame: -9,
            checksum: 0x1234_5678,
            timing_word: 0xabcd,
            delay: 0xef,
        }
        .write_to(&mut record);

        let bytes = record.as_bytes();
        assert_eq!(bytes[0], FRAMEINFO_EVENT_OPCODE);
        assert_eq!(bytes[1], 0xa4, "flags are not normalized");
        assert_eq!(bytes[2], 3);
        assert_eq!(&bytes[3..7], &(-9_i32).to_le_bytes());
        assert_eq!(&bytes[7..11], &0x1234_5678_u32.to_le_bytes());
        assert_eq!(&bytes[11..13], &0xabcd_u16.to_le_bytes());
        assert_eq!(bytes[13], 0xef);
        assert!(bytes[14..].iter().all(|&byte| byte == 0xa4));
    }

    #[test]
    fn frame_info_compares_delayed_history_with_wrapping_index() {
        let owner = InternedId::from_index(1);
        let mut history = MultiplayerChecksumHistory::new();
        history.record(u32::MAX, 0xdead_beef);
        let mut queue = SynchronizedCommandQueue::new();
        queue.admit(SynchronizedCommand::opaque(
            FrameInfo {
                house_id: 0,
                event_frame: 1,
                checksum: 0xdead_beef,
                timing_word: 0,
                delay: 2,
            }
            .encode(),
        ));

        let summary = queue
            .dispatch_due_network(
                1,
                &[eligible(owner, 0)],
                &history,
                FrameInfoCompareGate::OPEN,
                |_, _| {},
                |_, _| {},
                |_, _, _| panic!("FRAMEINFO must not reach command execution"),
            )
            .unwrap();

        assert_eq!(summary.timing_consumed, 1);
        assert_eq!(summary.frame_info_compared, 1);
        assert_eq!(summary.retired, 1);
    }

    #[test]
    fn closed_frame_info_gate_acknowledges_without_comparing() {
        let owner = InternedId::from_index(1);
        let mut history = MultiplayerChecksumHistory::new();
        history.record(8, 0x1111_1111);
        let mut queue = SynchronizedCommandQueue::new();
        assert!(
            queue.admit(SynchronizedCommand::opaque(
                FrameInfo {
                    house_id: 0,
                    event_frame: 10,
                    checksum: 0x2222_2222,
                    timing_word: 0,
                    delay: 2,
                }
                .encode(),
            ))
        );

        let summary = queue
            .dispatch_due_network(
                10,
                &[eligible(owner, 0)],
                &history,
                FrameInfoCompareGate::new(9, 2),
                |_, _| {},
                |_, _| {},
                |_, _, _| panic!("FRAMEINFO must not reach command execution"),
            )
            .unwrap();

        assert_eq!(summary.timing_consumed, 1);
        assert_eq!(summary.frame_info_compared, 0);
        assert_eq!(summary.retired, 1);
    }

    #[test]
    fn checksum_mismatch_stops_before_acknowledging_frame_info() {
        let owner = InternedId::from_index(1);
        let mut history = MultiplayerChecksumHistory::new();
        history.record(40, 0x1111_1111);
        let mut queue = SynchronizedCommandQueue::new();
        queue.admit(SynchronizedCommand::opaque(
            FrameInfo {
                house_id: 0,
                event_frame: 45,
                checksum: 0x2222_2222,
                timing_word: 0,
                delay: 5,
            }
            .encode(),
        ));

        let mismatch = queue
            .dispatch_due_network(
                45,
                &[eligible(owner, 0)],
                &history,
                FrameInfoCompareGate::OPEN,
                |_, _| {},
                |_, _| {},
                |_, _, _| {},
            )
            .unwrap_err();

        assert_eq!(mismatch.history_index, 40);
        assert_eq!(mismatch.local_checksum, 0x1111_1111);
        assert_eq!(mismatch.remote_checksum, 0x2222_2222);
        assert_eq!(queue.do_list_len(), 1);
        assert!(
            !queue
                .synchronized_records()
                .next()
                .unwrap()
                .record()
                .is_processed()
        );
    }

    #[test]
    fn late_frame_info_is_consumed_without_comparison() {
        let owner = InternedId::from_index(1);
        let history = MultiplayerChecksumHistory::new();
        let mut queue = SynchronizedCommandQueue::new();
        queue.admit(SynchronizedCommand::opaque(
            FrameInfo {
                house_id: 0,
                event_frame: 9,
                checksum: 0xffff_ffff,
                timing_word: 0,
                delay: 0,
            }
            .encode(),
        ));

        let summary = queue
            .dispatch_due_network(
                10,
                &[eligible(owner, 0)],
                &history,
                FrameInfoCompareGate::OPEN,
                |_, _| {},
                |_, _| {},
                |_, _, _| {},
            )
            .unwrap();
        assert_eq!(summary.timing_consumed, 1);
        assert_eq!(summary.frame_info_compared, 0);
        assert_eq!(summary.retired, 1);
    }
}

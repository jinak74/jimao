use std::collections::{BTreeMap, VecDeque};

use crate::rules::sound_ini::{EvaPriority, EvaRegistry, EvaType};

pub const INTER_LINE_GAP_MS: u64 = 500;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoxNode {

    pub event: String,
    pub eva_type: EvaType,
    pub priority: EvaPriority,

    pub seq: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct QueueEffect {

    pub stop_stream: bool,

    pub inserted: bool,

    pub advance_queue: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct VoxRequest<'a> {
    pub event: &'a str,
    pub eva_type: EvaType,
    pub priority: EvaPriority,
}

#[derive(Debug, Default)]
pub struct VoxQueue {

    selected_voice: i32,

    entry_states: BTreeMap<String, u8>,
    interrupt_list: VecDeque<VoxNode>,
    critical_list: VecDeque<VoxNode>,
    pending: Option<VoxNode>,
    priority_lists: [VecDeque<VoxNode>; 4],
    current: Option<VoxNode>,
    seq_counter: u32,
    gap_ms: u64,

    end_time_ms: u64,
    pause_depth: i32,
    suspend_depth: i32,
}

impl VoxQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_side(&mut self, side: i32, rules: &crate::rules::ruleset::RuleSet) {
        if rules.ares_form() {
            if side < 0 {
                self.selected_voice = -1;
            } else if let Some(voice) = rules.side_eva_voice_index(side) {
                self.selected_voice = voice;
            }
        } else {
            self.selected_voice = if side == -1 { 0 } else { side };
        }
    }

    pub fn set_trigger_voice(&mut self, index: i32, registry: &EvaRegistry) {
        if index < registry.voice_count() {
            self.selected_voice = index.max(-1);
        }
    }

    pub const fn selected_voice(&self) -> i32 {
        self.selected_voice
    }

    pub(super) fn sample_for<'a>(
        &self,
        node: &VoxNode,
        registry: &'a EvaRegistry,
    ) -> Option<&'a str> {
        registry
            .entry(&node.event)?
            .column_by_voice(self.selected_voice)
    }

    pub fn queue_voice(
        &mut self,
        request: VoxRequest<'_>,
        type_override: Option<EvaType>,
        priority_override: Option<EvaPriority>,
    ) -> QueueEffect {
        let mut effect = QueueEffect::default();
        let event = request.event.to_ascii_uppercase();
        if self.suspend_depth != 0 {
            return effect;
        }
        if self
            .current
            .as_ref()
            .is_some_and(|current| current.event == event)
        {
            return effect;
        }
        effect.advance_queue = true;
        let eva_type = type_override.unwrap_or(request.eva_type);
        let priority = priority_override.unwrap_or(request.priority);

        if self.current.is_some() && eva_type == EvaType::Interrupt {
            if let Some(current) = self.current.take() {
                self.entry_states.insert(current.event, 2);
            }
            effect.stop_stream = true;
            self.clear_all_queues();

            self.gap_ms = 0;
        }

        let duplicate = self
            .find_in_queues(&event)
            .is_some_and(|node| node.eva_type == eva_type);
        if !duplicate {
            self.entry_states.insert(event.clone(), 1);
            effect.inserted = self.insert_into_queue(VoxNode {
                event,
                eva_type,
                priority,
                seq: self.seq_counter % 100,
            });
        }
        effect
    }

    fn insert_into_queue(&mut self, node: VoxNode) -> bool {
        self.seq_counter = self.seq_counter.wrapping_add(1);
        match node.eva_type {
            EvaType::QueuedInterrupt => {
                self.interrupt_list.push_back(node);
                true
            }
            EvaType::Queue => {
                self.priority_lists[node.priority.list_index()].push_back(node);
                true
            }
            _ if node.priority == EvaPriority::Critical => {
                self.critical_list.push_back(node);
                true
            }
            _ => {
                let slot_free = self.interrupt_list.is_empty()
                    && self.critical_list.is_empty()
                    && self
                        .pending
                        .as_ref()
                        .is_none_or(|pending| pending.priority < node.priority);
                if slot_free {
                    self.pending = Some(node);
                    true
                } else {
                    self.entry_states.insert(node.event, 2);
                    false
                }
            }
        }
    }

    fn find_in_queues(&self, event: &str) -> Option<&VoxNode> {
        self.critical_list
            .iter()
            .find(|node| node.event == event)
            .or_else(|| self.pending.as_ref().filter(|node| node.event == event))
            .or_else(|| {
                self.priority_lists
                    .iter()
                    .rev()
                    .find_map(|list| list.iter().find(|node| node.event == event))
            })
            .or_else(|| self.interrupt_list.iter().find(|node| node.event == event))
    }

    pub fn remove_from_queues(&mut self, event: &str) {
        let event = event.to_ascii_uppercase();
        if self.find_in_queues(&event).is_some() {
            self.entry_states.insert(event.clone(), 2);
        }
        self.critical_list.retain(|node| node.event != event);
        if self
            .pending
            .as_ref()
            .is_some_and(|node| node.event == event)
        {
            self.pending = None;
        }
        for list in &mut self.priority_lists {
            list.retain(|node| node.event != event);
        }
        self.interrupt_list.retain(|node| node.event != event);
    }

    pub fn take_next(&mut self, now_ms: u64, stream_playing: bool) -> Option<VoxNode> {
        if stream_playing {
            return None;
        }
        if now_ms <= self.end_time_ms.saturating_add(self.gap_ms) {
            return None;
        }
        if self.pause_depth != 0 {
            return None;
        }
        if let Some(current) = self.current.take() {
            self.entry_states.insert(current.event, 2);
        }
        let node = if let Some(node) = self.interrupt_list.pop_front() {

            self.pending = None;
            Some(node)
        } else if let Some(node) = self.critical_list.pop_front() {

            self.pending = None;
            Some(node)
        } else {
            self.pending.take().or_else(|| {
                self.priority_lists
                    .iter_mut()
                    .rev()
                    .find_map(|list| list.pop_front())
            })
        };
        if let Some(node) = &node {

            self.entry_states.insert(node.event.clone(), 2);
        }
        node
    }

    pub fn started(&mut self, node: VoxNode) {
        self.entry_states.insert(node.event.clone(), 0);
        self.gap_ms = INTER_LINE_GAP_MS;
        self.end_time_ms = u64::MAX - INTER_LINE_GAP_MS;
        self.current = Some(node);
    }

    pub fn stream_ended(&mut self, now_ms: u64) {
        self.end_time_ms = now_ms;
    }

    pub fn clear_all_queues(&mut self) {
        for node in self
            .pending
            .iter()
            .chain(self.interrupt_list.iter())
            .chain(self.critical_list.iter())
            .chain(self.priority_lists.iter().flatten())
        {
            self.entry_states.insert(node.event.clone(), 2);
        }
        self.pending = None;
        self.interrupt_list.clear();
        self.critical_list.clear();
        for list in &mut self.priority_lists {
            list.clear();
        }
    }

    pub fn reset_all(&mut self) -> bool {
        let had_current = self.stop_all(true);
        self.pause_depth = 0;
        self.suspend_depth = 0;
        had_current
    }

    pub(crate) fn stop_all(&mut self, clear_queues: bool) -> bool {
        let had_current = self.current.is_some();
        if let Some(current) = self.current.take() {
            self.entry_states.insert(current.event, 2);
        }
        if clear_queues {
            self.clear_all_queues();
        }
        had_current
    }

    pub fn set_paused(&mut self, paused: bool) {
        if paused {
            self.pause_depth += 1;
        } else if self.pause_depth != 0 {
            self.pause_depth = (self.pause_depth - 1).max(0);
        }
    }

    #[cfg(test)]
    pub fn dequeue_allowed(&self) -> bool {
        self.pause_depth == 0
    }

    pub fn suspend(&mut self) {
        self.suspend_depth += 1;
    }

    pub fn resume(&mut self) {
        if self.suspend_depth != 0 {
            self.suspend_depth = (self.suspend_depth - 1).max(0);
        }
    }

    pub fn is_active(&self, stream_playing: bool) -> bool {
        stream_playing || self.queued_count() > 0
    }

    pub fn queued_count(&self) -> usize {
        self.interrupt_list.len()
            + self.critical_list.len()
            + usize::from(self.pending.is_some())
            + self.priority_lists.iter().map(VecDeque::len).sum::<usize>()
    }

    pub fn current(&self) -> Option<&VoxNode> {
        self.current.as_ref()
    }

    pub fn entry_done(&self, event: &str) -> bool {
        self.entry_states
            .get(&event.to_ascii_uppercase())
            .copied()
            .unwrap_or(2)
            == 2
    }

    #[cfg(test)]
    fn pending_event(&self) -> Option<&str> {
        self.pending.as_ref().map(|node| node.event.as_str())
    }
}

#[cfg(all(test, tests_audio))]
#[path = "vox_opening_tests.rs"]
mod opening_tests;

#[cfg(all(test, tests_audio))]
#[path = "eva_selection_tests.rs"]
mod selection_tests;

#[cfg(all(test, tests_audio))]
mod tests {
    use super::*;

    fn req(event: &'static str, eva_type: EvaType, priority: EvaPriority) -> VoxRequest<'static> {
        VoxRequest {
            event,
            eva_type,
            priority,
        }
    }

    fn unit_lost() -> VoxRequest<'static> {
        req("EVA_UnitLost", EvaType::Standard, EvaPriority::Important)
    }
    fn base_attack() -> VoxRequest<'static> {
        req(
            "EVA_OurBaseIsUnderAttack",
            EvaType::Standard,
            EvaPriority::Normal,
        )
    }
    fn unit_ready() -> VoxRequest<'static> {
        req("EVA_UnitReady", EvaType::Standard, EvaPriority::Low)
    }
    fn construction_complete() -> VoxRequest<'static> {
        req(
            "EVA_ConstructionComplete",
            EvaType::Standard,
            EvaPriority::Low,
        )
    }
    fn low_power() -> VoxRequest<'static> {
        req("EVA_LowPower", EvaType::Queue, EvaPriority::Important)
    }
    fn new_options() -> VoxRequest<'static> {
        req(
            "EVA_NewConstructionOptions",
            EvaType::Queue,
            EvaPriority::Low,
        )
    }

    #[test]
    fn selected_radar_entry_completion_preserves_native_gap_and_suspend() {
        let mut q = VoxQueue::new();
        let incoming = req("EVA_IncomingTransmission", EvaType::Queue, EvaPriority::Low);
        q.queue_voice(
            incoming,
            Some(EvaType::Standard),
            Some(EvaPriority::Critical),
        );
        assert!(!q.entry_done(incoming.event));
        q.suspend();
        assert!(!q.queue_voice(unit_lost(), None, None).inserted);
        let node = q
            .take_next(1, false)
            .expect("suspend affects admission, not dequeue");
        assert_eq!(
            (node.eva_type, node.priority),
            (EvaType::Standard, EvaPriority::Critical)
        );
        q.started(node);
        q.stream_ended(1_000);
        assert!(q.take_next(1_500, false).is_none());
        assert!(!q.entry_done(incoming.event));
        assert!(q.take_next(1_501, false).is_none());
        assert!(q.entry_done(incoming.event));
        q.resume();
        assert!(q.queue_voice(unit_lost(), None, None).inserted);
    }

    #[test]
    fn selected_entry_done_is_independent_of_other_voices_and_failed_start() {
        let mut q = VoxQueue::new();
        assert!(q.entry_done("EVA_IncomingTransmission"));
        q.queue_voice(low_power(), None, None);
        assert!(q.is_active(false));
        assert!(q.entry_done("EVA_IncomingTransmission"));
        q.remove_from_queues("EVA_LowPower");
        assert!(q.entry_done("EVA_LowPower"));
        q.queue_voice(unit_lost(), None, None);
        let _failed_play_file = q.take_next(1, false).unwrap();
        assert!(
            q.entry_done("EVA_UnitLost"),
            "dequeue7528E1 precedes a failed physical start"
        );
    }
    fn you_have_lost() -> VoxRequest<'static> {
        req("EVA_YouHaveLost", EvaType::Standard, EvaPriority::Normal)
    }
    fn nuke_launched() -> VoxRequest<'static> {
        req(
            "EVA_NuclearMissileLaunched",
            EvaType::Standard,
            EvaPriority::Critical,
        )
    }

    fn play_next(q: &mut VoxQueue, now: u64) -> Option<String> {
        let node = q.take_next(now, false)?;
        let event = node.event.clone();
        q.started(node);
        Some(event)
    }

    #[test]
    fn remove_from_queues_drops_every_waiting_node_of_the_entry() {
        let mut q = VoxQueue::new();
        q.queue_voice(construction_complete(), None, None);
        play_next(&mut q, 1);
        let ready = |eva_type| req("EVA_ChronosphereReady", eva_type, EvaPriority::Important);
        assert!(q.queue_voice(ready(EvaType::Standard), None, None).inserted);
        assert!(q.queue_voice(ready(EvaType::Queue), None, None).inserted);
        assert!(
            q.queue_voice(ready(EvaType::QueuedInterrupt), None, None)
                .inserted
        );
        assert!(q.queue_voice(low_power(), None, None).inserted);
        assert_eq!(q.queued_count(), 4);

        q.remove_from_queues("EVA_ChronosphereReady");

        assert_eq!(q.queued_count(), 1);
        assert_eq!(
            q.current().map(|node| node.event.as_str()),
            Some("EVA_CONSTRUCTIONCOMPLETE")
        );
        q.stream_ended(1_000);
        assert_eq!(play_next(&mut q, 1_501).as_deref(), Some("EVA_LOWPOWER"));
        assert_eq!(q.queued_count(), 0);
    }

    #[test]
    fn pending_slot_replacement_is_strict_priority() {
        let mut q = VoxQueue::new();

        q.queue_voice(construction_complete(), None, None);
        assert_eq!(
            play_next(&mut q, 1).as_deref(),
            Some("EVA_CONSTRUCTIONCOMPLETE")
        );

        assert!(q.queue_voice(base_attack(), None, None).inserted);
        assert_eq!(q.pending_event(), Some("EVA_OURBASEISUNDERATTACK"));

        assert!(q.queue_voice(unit_lost(), None, None).inserted);
        assert_eq!(q.pending_event(), Some("EVA_UNITLOST"));

        assert!(!q.entry_done("EVA_OurBaseIsUnderAttack"));

        assert!(!q.queue_voice(base_attack(), None, None).inserted);
        assert_eq!(q.pending_event(), Some("EVA_UNITLOST"));

        assert!(
            !q.queue_voice(
                req(
                    "EVA_OtherImportant",
                    EvaType::Standard,
                    EvaPriority::Important
                ),
                None,
                None
            )
            .inserted
        );
        assert_eq!(q.queued_count(), 1);
    }

    #[test]
    fn a_standard_line_waits_in_the_pending_slot_while_a_line_plays() {
        let mut q = VoxQueue::new();
        q.queue_voice(construction_complete(), None, None);
        assert_eq!(
            play_next(&mut q, 1).as_deref(),
            Some("EVA_CONSTRUCTIONCOMPLETE")
        );
        assert!(q.queue_voice(unit_ready(), None, None).inserted);
        assert!(q.take_next(2, true).is_none(), "stream still playing");
        q.stream_ended(1_000);
        assert_eq!(play_next(&mut q, 1_501).as_deref(), Some("EVA_UNITREADY"));
    }

    #[test]
    fn queue_lists_are_fifo_per_priority_and_drain_after_the_pending_slot() {
        let mut q = VoxQueue::new();
        q.queue_voice(construction_complete(), None, None);
        play_next(&mut q, 1);

        assert!(q.queue_voice(new_options(), None, None).inserted);
        assert!(
            q.queue_voice(
                req("EVA_OtherLowQueue", EvaType::Queue, EvaPriority::Low),
                None,
                None
            )
            .inserted
        );
        assert!(q.queue_voice(low_power(), None, None).inserted);
        assert!(q.queue_voice(unit_lost(), None, None).inserted);
        assert_eq!(q.queued_count(), 4);

        let mut order = Vec::new();
        let mut now = 1_000;
        for _ in 0..4 {
            q.stream_ended(now);
            now += INTER_LINE_GAP_MS + 1;
            order.push(play_next(&mut q, now).unwrap());
        }
        assert_eq!(
            order,
            [
                "EVA_UNITLOST",
                "EVA_LOWPOWER",
                "EVA_NEWCONSTRUCTIONOPTIONS",
                "EVA_OTHERLOWQUEUE",
            ]
        );
        assert!(!q.is_active(false));
    }

    #[test]
    fn duplicate_rule_matches_entry_and_type() {
        let mut q = VoxQueue::new();
        q.queue_voice(construction_complete(), None, None);
        play_next(&mut q, 1);
        assert!(q.queue_voice(low_power(), None, None).inserted);
        assert!(
            !q.queue_voice(low_power(), None, None).inserted,
            "same entry, same type"
        );
        assert_eq!(q.queued_count(), 1);

        assert!(
            q.queue_voice(low_power(), Some(EvaType::QueuedInterrupt), None)
                .inserted
        );
        assert_eq!(q.queued_count(), 2);

        assert!(!q.queue_voice(construction_complete(), None, None).inserted);
        q.stream_ended(1_000);
        assert!(q.take_next(1_200, false).is_none());
        assert!(!q.queue_voice(construction_complete(), None, None).inserted);
    }

    #[test]
    fn outcome_and_critical_lines_are_not_dropped_while_a_line_plays() {
        let mut q = VoxQueue::new();
        q.queue_voice(unit_lost(), None, None);
        assert_eq!(play_next(&mut q, 1).as_deref(), Some("EVA_UNITLOST"));
        assert!(q.queue_voice(you_have_lost(), None, None).inserted);
        assert!(q.is_active(true));
        q.stream_ended(3_000);
        assert_eq!(play_next(&mut q, 3_501).as_deref(), Some("EVA_YOUHAVELOST"));

        let mut q = VoxQueue::new();
        q.queue_voice(unit_lost(), None, None);
        play_next(&mut q, 1);
        assert!(q.queue_voice(base_attack(), None, None).inserted);
        assert!(q.queue_voice(nuke_launched(), None, None).inserted);

        assert!(!q.queue_voice(unit_ready(), None, None).inserted);
        q.stream_ended(1_000);
        assert_eq!(
            play_next(&mut q, 1_501).as_deref(),
            Some("EVA_NUCLEARMISSILELAUNCHED")
        );

        assert_eq!(q.pending_event(), None);
        assert!(!q.is_active(true) || q.queued_count() == 0);
    }

    #[test]
    fn next_line_waits_five_hundred_ms_after_the_previous_ended() {
        let mut q = VoxQueue::new();
        q.queue_voice(construction_complete(), None, None);
        play_next(&mut q, 1);
        q.queue_voice(unit_ready(), None, None);
        q.stream_ended(10_000);
        assert!(q.take_next(10_499, false).is_none());
        assert!(q.take_next(10_500, false).is_none(), "equality still waits");
        assert!(q.take_next(10_501, false).is_some());
    }

    #[test]
    fn interrupt_cuts_only_when_a_line_is_current() {
        let mut q = VoxQueue::new();
        q.queue_voice(construction_complete(), None, None);
        play_next(&mut q, 1);
        q.queue_voice(low_power(), None, None);
        q.queue_voice(unit_lost(), None, None);
        let bct = req(
            "EVA_BattleControlTerminated",
            EvaType::Standard,
            EvaPriority::Critical,
        );
        let effect = q.queue_voice(bct, Some(EvaType::Interrupt), None);
        assert!(effect.stop_stream && effect.inserted);
        assert_eq!(q.queued_count(), 1);
        assert!(q.current().is_none());

        q.stream_ended(2);
        assert!(q.take_next(2, false).is_none());
        assert_eq!(
            play_next(&mut q, 3).as_deref(),
            Some("EVA_BATTLECONTROLTERMINATED")
        );

        let mut q = VoxQueue::new();
        q.queue_voice(low_power(), None, None);
        let effect = q.queue_voice(unit_lost(), Some(EvaType::Interrupt), None);
        assert!(!effect.stop_stream && effect.inserted);
        assert_eq!(q.queued_count(), 2, "idle slot: nothing is cleared");
        assert_eq!(q.pending_event(), Some("EVA_UNITLOST"));
    }

    #[test]
    fn pausing_suspends_the_eva_queue_until_every_pause_is_lifted() {
        let mut q = VoxQueue::new();
        q.queue_voice(construction_complete(), None, None);
        q.set_paused(true);
        q.set_paused(true);
        assert!(q.take_next(1, false).is_none());
        q.set_paused(false);
        assert!(q.take_next(1, false).is_none());
        q.set_paused(false);
        assert!(q.dequeue_allowed());

        q.set_paused(false);
        q.set_paused(true);
        assert!(!q.dequeue_allowed());

        q.reset_all();
        assert!(q.dequeue_allowed());
        assert_eq!(q.queued_count(), 0);
    }

    #[test]
    fn reset_keeps_the_gap_after_the_stopped_line() {
        let mut q = VoxQueue::new();
        q.queue_voice(construction_complete(), None, None);
        play_next(&mut q, 1);
        assert!(q.reset_all());
        q.stream_ended(1_000);
        q.queue_voice(unit_ready(), None, None);
        assert!(q.take_next(1_500, false).is_none());
        assert_eq!(play_next(&mut q, 1_501).as_deref(), Some("EVA_UNITREADY"));
    }

    #[test]
    fn suspend_blocks_queueing_but_not_dequeue() {
        let mut q = VoxQueue::new();
        q.queue_voice(low_power(), None, None);
        q.suspend();
        assert!(!q.queue_voice(unit_lost(), None, None).inserted);
        assert_eq!(play_next(&mut q, 1).as_deref(), Some("EVA_LOWPOWER"));
        q.resume();
        q.resume();
        assert!(q.queue_voice(unit_lost(), None, None).inserted);
    }
}

#[cfg(all(test, tests_audio))]
#[path = "ares_eva_tests.rs"]
mod ares_eva_tests;

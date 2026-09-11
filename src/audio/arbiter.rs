use std::collections::BTreeMap;

use crate::rules::sound_ini::{VOLUME_SCALE, control};

pub(super) fn combine_linear(a: i32, b: i32) -> i32 {
    (a.clamp(0, VOLUME_SCALE) * b.clamp(0, VOLUME_SCALE)) >> 14
}

pub const MAX_CHANNELS: usize = 16 - 3;

pub const MAX_SOUND_EVENTS: usize = 300;

pub const PUMP_PERIOD_MS: u64 = 0x21;

#[derive(Default)]
pub(crate) struct AudioServiceClock {

    last_ms: u64,
}

impl AudioServiceClock {
    pub(crate) fn admit(&mut self, now_ms: u64) -> bool {

        if now_ms.wrapping_sub(self.last_ms) <= PUMP_PERIOD_MS {
            return false;
        }
        self.last_ms = now_ms;
        true
    }
}

pub const PRIORITY_ROWS: usize = 7;

pub const VOLUME_BUCKETS: usize = 10;

pub const BUCKET_DIVISOR: i32 = 1638;

pub const RAMP_SPAN_MS: u32 = 1000;

pub const PREDELAY_FLOOR_MS: i32 = 0x21;

pub const fn delay_below_floor(delay_ms: i32) -> bool {
    (delay_ms as u32) < PREDELAY_FLOOR_MS as u32
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct PlayoutEnd {
    pub gap_ms: u32,
    pub next: bool,
    pub queue_count: i32,
}

const MANY_SOUNDS_THRESHOLD: i32 = 100;
const MANY_SOUNDS_NUMERATOR: i32 = 0x0019_0000;

mod event_flags {

    pub const DEAD: u32 = 0x01;

    pub const PLAYING: u32 = 0x02;

    pub const STARTED: u32 = 0x08;

    pub const NO_REPLAY: u32 = 0x20;

    pub const RELEASED: u32 = 0x40;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventState {

    NeedsChannel,

    Ready,

    PreDelay,

    Playing,

    Finished,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VolumeInterp {
    snap: bool,

    current: i64,
    target: i64,

    rate: i64,
    max_dt_ms: u64,
    last_ms: u64,
}

impl VolumeInterp {

    pub fn new(value: i32, now_ms: u64) -> Self {
        let scaled = i64::from(value) << 16;
        Self {
            snap: true,
            current: scaled,
            target: scaled,
            rate: (i64::from(VOLUME_SCALE) << 16) / i64::from(RAMP_SPAN_MS),
            max_dt_ms: u64::from(RAMP_SPAN_MS),
            last_ms: now_ms,
        }
    }

    pub fn set_target_immediate(&mut self, value: i32) {
        self.snap = true;
        self.target = i64::from(value) << 16;
    }

    pub fn set_target(&mut self, value: i32, now_ms: u64) {
        self.snap = false;
        if self.target == self.current {
            self.last_ms = now_ms;
        }
        self.target = i64::from(value) << 16;
    }

    pub fn tick(&mut self, now_ms: u64) -> bool {
        let delta = self.target - self.current;
        if delta == 0 {
            return false;
        }
        if self.snap {
            self.current = self.target;
            return true;
        }
        let elapsed = now_ms.saturating_sub(self.last_ms);
        self.last_ms = now_ms;
        let dt = elapsed.min(self.max_dt_ms);
        let step = self.rate.saturating_mul(dt as i64);
        if delta >= 0 {
            self.current += step.min(delta);
        } else {
            self.current -= step.min(-delta);
        }
        true
    }

    pub fn value(&self) -> i32 {
        (self.current >> 16) as i32
    }

    pub fn target_value(&self) -> i32 {
        (self.target >> 16) as i32
    }

    pub fn moving(&self) -> bool {
        self.current != self.target
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct EventId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EventToken {
    pub event: EventId,
    pub serial: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum HandleOwner {
    Positional(u64),
    UnitVoice(u64),

    Coordinate(u64),

    Global(u32),
}

impl From<u64> for HandleOwner {
    fn from(object: u64) -> Self {
        Self::Positional(object)
    }
}

pub trait PlaybackService {

    fn channel_acquired(&mut self, event: EventId) -> i32;

    fn load_samples(&mut self, event: EventId, plays_attack: bool) -> bool;

    fn prepare_playout(&mut self, event: EventId, plays_attack: bool) -> bool;

    fn start_playout(&mut self, event: EventId, pan: i32) -> bool;

    fn stop_playout(&mut self, event: EventId);

    fn channel_volume(&self, event: EventId) -> i32;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct VocHandle {
    event: Option<EventId>,
    serial: u32,
    entry: u32,

    loopable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntryFacts {

    pub priority: i32,

    pub limit: i32,

    pub control: u32,

    pub loop_count: i32,

    pub delay_ms: (i32, i32),

    pub entry_volume_linear: i32,

    pub samples_ok: bool,

    pub samples_resolved: bool,
}

impl EntryFacts {

    pub fn is_loopable(&self) -> bool {
        self.control & control::LOOP != 0 && self.loop_count == 0
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlayRequest {

    pub key: String,
    pub facts: EntryFacts,

    pub volume_linear: i32,

    pub pan: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArbiterAction {

    Start {
        event: EventId,
        volume_linear: i32,
        pan: i32,
    },

    Gain {
        event: EventId,
        volume_linear: i32,
        pan: i32,
    },

    Decay { event: EventId },

    Stop { event: EventId },
}

#[derive(Debug, Clone, Copy, Default)]
struct ChannelRec {
    event: Option<EventId>,
    priority: i32,

    busy: bool,

    playing: bool,
}

#[derive(Debug, Clone, Default)]
struct EntryRuntime {
    facts: Option<EntryFacts>,

    list: Vec<EventId>,

    count: i32,

    limit_epoch: u32,

    rank_epoch: u32,

    best_priority: i32,

    best_bucket: i32,

    bucket_slot: Option<usize>,
}

#[derive(Debug, Clone)]
struct EventRec {
    entry: u32,
    state: EventState,

    resume_state: EventState,
    flags: u32,
    channel: Option<usize>,

    volume: VolumeInterp,

    pan: VolumeInterp,

    serial: u32,

    predelay_deadline_ms: u64,
    predelay_remaining_ms: u64,

    priority_bonus: i32,

    suspend_depth: i32,

    handle_owner: Option<HandleOwner>,
}

impl EventRec {
    fn is_dead(&self) -> bool {
        self.flags & event_flags::DEAD != 0
    }

    fn suspend(&mut self, now_ms: u64) {
        if self.suspend_depth == 0 && self.state == EventState::PreDelay {
            self.predelay_remaining_ms = self.predelay_deadline_ms.saturating_sub(now_ms);
        }
        self.suspend_depth = self.suspend_depth.wrapping_add(1);
    }

    fn resume(&mut self, now_ms: u64) {
        if self.suspend_depth == 0 {
            return;
        }
        self.suspend_depth = self.suspend_depth.wrapping_sub(1).max(0);
        if self.suspend_depth == 0 && self.state == EventState::PreDelay {
            self.predelay_deadline_ms = now_ms.saturating_add(self.predelay_remaining_ms);
        }
    }
}

pub struct SoundArbiter {
    events: Vec<Option<EventRec>>,

    order: Vec<EventId>,

    walk: Vec<EventId>,
    channels: [ChannelRec; MAX_CHANNELS],
    entries: Vec<EntryRuntime>,
    keys: BTreeMap<String, u32>,

    names: Vec<String>,

    limit_epoch: u32,

    rank_epoch: u32,

    serial: u32,

    buckets: Vec<Vec<u32>>,

    many_sounds: VolumeInterp,

    handles: BTreeMap<HandleOwner, VocHandle>,
}

fn validate_or_clear(events: &[Option<EventRec>], handle: &mut VocHandle) -> Option<EventId> {
    let id = handle.event?;
    let ok = events
        .get(id.0 as usize)
        .and_then(Option::as_ref)
        .is_some_and(|event| event.entry == handle.entry && event.serial == handle.serial);
    if ok {
        return Some(id);
    }
    handle.event = None;
    None
}

impl SoundArbiter {
    pub fn new(now_ms: u64) -> Self {
        Self {
            events: Vec::new(),
            order: Vec::new(),
            walk: Vec::new(),
            channels: [ChannelRec::default(); MAX_CHANNELS],
            entries: Vec::new(),
            keys: BTreeMap::new(),
            names: Vec::new(),
            limit_epoch: 0,
            rank_epoch: 0,
            serial: 1,
            buckets: vec![Vec::new(); PRIORITY_ROWS * VOLUME_BUCKETS],
            many_sounds: VolumeInterp::new(VOLUME_SCALE, now_ms),
            handles: BTreeMap::new(),
        }
    }

    fn entry_index(&mut self, key: &str) -> u32 {
        if let Some(index) = self.keys.get(key) {
            return *index;
        }
        let index = self.entries.len() as u32;
        self.entries.push(EntryRuntime::default());
        self.names.push(key.to_owned());
        self.keys.insert(key.to_owned(), index);
        index
    }

    pub fn loop_handle_key(&self, owner: HandleOwner) -> Option<&str> {
        let handle = self.handles.get(&owner)?;
        handle.event?;
        self.names.get(handle.entry as usize).map(String::as_str)
    }

    pub fn handle_sound_key(&self, owner: HandleOwner) -> Option<&str> {
        let handle = self.handles.get(&owner)?;
        self.names.get(handle.entry as usize).map(String::as_str)
    }

    fn take_walk(&mut self) -> Vec<EventId> {
        let mut walk = std::mem::take(&mut self.walk);
        walk.clear();
        walk.extend_from_slice(&self.order);
        walk
    }

    fn event(&self, id: EventId) -> Option<&EventRec> {
        self.events.get(id.0 as usize)?.as_ref()
    }

    fn event_mut(&mut self, id: EventId) -> Option<&mut EventRec> {
        self.events.get_mut(id.0 as usize)?.as_mut()
    }

    pub fn submit(&mut self, request: &PlayRequest, now_ms: u64) -> Option<EventId> {

        if !request.facts.samples_resolved {
            return None;
        }
        let entry = self.entry_index(&request.key);
        self.entries[entry as usize].facts = Some(request.facts);

        if self.events.len() == MAX_SOUND_EVENTS && self.events.iter().all(Option::is_some) {
            let walk = self.take_walk();
            for &id in &walk {
                if self.event(id).is_some_and(EventRec::is_dead) {
                    self.reap(id);
                }
            }
            self.walk = walk;
        }

        let slot = match self.events.iter().position(Option::is_none) {
            Some(slot) => slot,
            None if self.events.len() < MAX_SOUND_EVENTS => {
                self.events.push(None);
                self.events.len() - 1
            }
            None => return None,
        };
        let id = EventId(slot as u32);
        let serial = self.serial;
        self.serial = self.serial.wrapping_add(1).max(1);

        let mut volume = VolumeInterp::new(VOLUME_SCALE, now_ms);
        volume.set_target_immediate(request.volume_linear.clamp(0, VOLUME_SCALE));
        volume.tick(now_ms);
        let mut pan = VolumeInterp::new(VOLUME_SCALE / 2, now_ms);
        pan.set_target_immediate(request.pan.clamp(0, VOLUME_SCALE));

        self.events[slot] = Some(EventRec {
            entry,
            state: EventState::NeedsChannel,
            resume_state: EventState::Ready,
            flags: 0,
            channel: None,
            volume,
            pan,
            serial,
            predelay_deadline_ms: 0,
            predelay_remaining_ms: 0,
            priority_bonus: 0,
            suspend_depth: 0,
            handle_owner: None,
        });
        self.order.push(id);
        Some(id)
    }

    pub fn validate_loop_handle(&mut self, owner: HandleOwner) -> Option<EventId> {
        validate_or_clear(&self.events, self.handles.get_mut(&owner)?)
    }

    pub fn set_loop_handle(&mut self, owner: HandleOwner, event: Option<EventId>, key: &str) {
        let entry = self.entry_index(key);
        let record = event.and_then(|id| self.event(id));
        let serial = record.map_or(0, |event| event.serial);
        let loopable = record
            .and_then(|event| self.entries[event.entry as usize].facts)
            .is_some_and(|facts| facts.is_loopable());
        self.handles.insert(
            owner,
            VocHandle {
                event,
                serial,
                entry,
                loopable,
            },
        );
        if let Some(id) = event
            && let Some(record) = self.event_mut(id)
        {
            record.handle_owner = Some(owner);
        }
    }

    pub fn keep_loop_sound(&mut self, owner: HandleOwner, key: &str, loopable: bool) {
        let entry = self.entry_index(key);
        self.handles.insert(
            owner,
            VocHandle {
                event: None,
                serial: 0,
                entry,
                loopable,
            },
        );
    }

    pub fn kept_loop_key(&mut self, owner: HandleOwner) -> Option<&str> {
        if self.validate_loop_handle(owner).is_some() {
            return None;
        }
        let handle = self.handles.get(&owner).filter(|handle| handle.loopable)?;
        self.names.get(handle.entry as usize).map(String::as_str)
    }

    pub fn clear_loop_handle(&mut self, owner: HandleOwner) {
        self.handles.remove(&owner);
    }

    pub fn move_loop_handle(&mut self, from: HandleOwner, to: HandleOwner) {
        match self.handles.remove(&from) {
            Some(handle) => self.handles.insert(to, handle),
            None => self.handles.remove(&to),
        };
    }

    pub fn loop_handle_owners(&mut self) -> Vec<u64> {
        let mut live = Vec::new();
        let events = &self.events;
        self.handles.retain(|&owner, handle| {
            let HandleOwner::Positional(object) = owner else {
                return true;
            };
            let keep = validate_or_clear(events, handle).is_some() || handle.loopable;
            if keep {
                live.push(object);
            }
            keep
        });
        live
    }

    pub fn release_owner(&mut self, owner: HandleOwner) {
        if let Some(event) = self.validate_loop_handle(owner) {
            self.release(event);
        }

        self.clear_loop_handle(owner);
    }

    pub fn detach_owner(&mut self, owner: HandleOwner) {
        if let Some(id) = self.validate_loop_handle(owner)
            && let Some(event) = self.event_mut(id)
            && event.flags & event_flags::NO_REPLAY == 0
        {
            event.flags |= event_flags::NO_REPLAY | event_flags::RELEASED;
        }
        self.clear_loop_handle(owner);
    }

    pub fn release(&mut self, id: EventId) {
        let Some(event) = self.event(id) else {
            return;
        };
        if event.is_dead() || event.flags & event_flags::NO_REPLAY != 0 {
            return;
        }
        let Some(facts) = self.entries[event.entry as usize].facts else {
            return;
        };
        if facts.control & control::LOOP == 0 || facts.loop_count != 0 {
            return;
        }
        if let Some(event) = self.event_mut(id) {
            event.flags |= event_flags::NO_REPLAY | event_flags::RELEASED;
        }
    }

    pub fn mark_started(&mut self, id: EventId) {
        if let Some(event) = self.event_mut(id) {
            event.flags |= event_flags::STARTED;
        }
    }

    pub fn plays_attack_sample(&self, id: EventId) -> bool {
        self.event(id)
            .is_some_and(|event| event.flags & event_flags::STARTED == 0)
    }

    pub(crate) fn event_token(&self, id: EventId) -> Option<EventToken> {
        self.event(id)
            .filter(|event| !event.is_dead() && event.serial != 0)
            .map(|event| EventToken {
                event: id,
                serial: event.serial,
            })
    }

    pub(crate) fn is_live_token(&self, token: EventToken) -> bool {
        self.event_token(token.event) == Some(token)
    }

    pub(crate) fn is_token_retired(&self, token: EventToken) -> bool {
        self.event(token.event)
            .is_none_or(|event| event.serial != 0 && event.serial != token.serial)
    }

    pub(crate) fn event_slot_occupied(&self, id: EventId) -> bool {
        self.event(id).is_some()
    }

    #[cfg(test)]
    pub(crate) fn native_event_snapshot(&self, id: EventId) -> Option<serde_json::Value> {

        let event = self.event(id)?;
        let state = match event.state {
            EventState::NeedsChannel => 0,
            EventState::Ready => 1,
            EventState::PreDelay => 2,
            EventState::Playing => 3,
            EventState::Finished => 4,
        };
        Some(serde_json::json!({
            "state": state, "flags": event.flags, "serial": event.serial,
            "volume_current_fixed": event.volume.current,
            "volume_target_fixed": event.volume.target,
            "pan_current_fixed": event.pan.current,
            "pan_target_fixed": event.pan.target,
        }))
    }

    pub(crate) fn token_has_channel(&self, token: EventToken) -> bool {
        self.is_live_token(token)
            && self
                .event(token.event)
                .and_then(|event| event.channel)
                .is_some_and(|index| self.channels[index].event == Some(token.event))
    }

    pub(crate) fn playout_no_replay(&self, id: EventId) -> bool {
        self.event(id)
            .is_some_and(|event| event.flags & event_flags::NO_REPLAY != 0)
    }

    pub fn set_volume(&mut self, id: EventId, linear: i32, now_ms: u64) {
        let Some(event) = self.event(id) else {
            return;
        };
        let linear = combine_linear(linear, self.facts_of(event).entry_volume_linear);
        let Some(event) = self.event_mut(id) else {
            return;
        };
        if event.state == EventState::Playing {
            event.volume.set_target(linear, now_ms);
        } else {
            event.volume.set_target_immediate(linear);
            event.volume.tick(now_ms);
        }
    }

    pub fn set_pan(&mut self, id: EventId, pan: i32, now_ms: u64) {
        let pan = pan.clamp(0, VOLUME_SCALE);
        let Some(event) = self.event_mut(id) else {
            return;
        };
        if event.state == EventState::Playing {
            event.pan.set_target(pan, now_ms);
        } else {
            event.pan.set_target_immediate(pan);
        }
    }

    #[cfg(test)]
    pub fn live_gain(&self, id: EventId) -> Option<(i32, i32)> {
        let event = self.event(id)?;
        Some((event.volume.value(), event.pan.value()))
    }

    pub fn stop(&mut self, id: EventId) {
        if self.event(id).is_none_or(EventRec::is_dead) {
            return;
        }
        self.release_channel(id);
        self.kill(id);
    }

    pub fn clear_for_world_replacement(&mut self) {
        for id in std::mem::take(&mut self.order) {
            self.stop(id);
            self.reap(id);
        }
        self.handles.clear();
    }

    fn release_channel(&mut self, id: EventId) {
        let Some(event) = self.event_mut(id) else {
            return;
        };
        let channel = event.channel.take();
        event.flags &= !event_flags::PLAYING;
        if let Some(index) = channel
            && self.channels[index].event == Some(id)
        {
            self.channels[index] = ChannelRec::default();
        }
    }

    fn kill(&mut self, id: EventId) {
        if let Some(event) = self.event_mut(id) {
            event.state = EventState::Finished;
            event.serial = 0;
            event.handle_owner = None;
            event.flags |= event_flags::DEAD;
        }
    }

    fn reap(&mut self, id: EventId) {
        if let Some(event) = self.event(id)
            && let Some(owner) = event.handle_owner
            && let Some(handle) = self.handles.get_mut(&owner)
            && handle.event == Some(id)
        {
            handle.event = None;
        }
        self.order.retain(|other| *other != id);
        self.events[id.0 as usize] = None;
    }

    pub fn suspend_all(&mut self, now_ms: u64) {
        let Self { order, events, .. } = self;
        for id in order.iter() {
            if let Some(event) = events.get_mut(id.0 as usize).and_then(Option::as_mut) {
                event.suspend(now_ms);
            }
        }
    }

    pub(crate) fn suspend_event(&mut self, id: EventId, now_ms: u64) {
        if let Some(event) = self.event_mut(id) {
            event.suspend(now_ms);
        }
    }

    pub fn resume_all(&mut self, now_ms: u64) {
        let Self { order, events, .. } = self;
        for id in order.iter() {
            if let Some(event) = events.get_mut(id.0 as usize).and_then(Option::as_mut) {
                event.resume(now_ms);
            }
        }
    }

    pub(crate) fn resume_event(&mut self, id: EventId, now_ms: u64) {
        if let Some(event) = self.event_mut(id) {
            event.resume(now_ms);
        }
    }

    pub(crate) fn notify_playout_ended(
        &mut self,
        token: EventToken,
        end: PlayoutEnd,
        now_ms: u64,
    ) -> bool {
        if !self.is_live_token(token) {
            return false;
        }
        let id = token.event;
        let Some(event) = self.event_mut(id) else {
            return false;
        };
        event.flags &= !event_flags::PLAYING;
        let channel = event.channel;
        let continues = event.state != EventState::Finished
            && (end.next || end.queue_count != 0 || end.gap_ms != 0);
        if event.state != EventState::Finished {
            let next = if continues {
                EventState::Ready
            } else {
                EventState::Finished
            };
            if end.gap_ms == 0 {
                event.state = next;
            } else {
                event.resume_state = next;
                if event.suspend_depth == 0 {
                    event.predelay_deadline_ms = now_ms.saturating_add(u64::from(end.gap_ms));
                } else {
                    event.predelay_remaining_ms = u64::from(end.gap_ms);
                }
                event.state = EventState::PreDelay;
            }
        }
        if let Some(channel) = channel
            && self.channels[channel].event == Some(id)
        {
            self.channels[channel].playing = false;
        }
        continues
    }

    pub(crate) fn notify_playout_stopped(&mut self, token: EventToken) {
        if !self.is_live_token(token) {
            return;
        }
        let id = token.event;
        let Some(event) = self.event_mut(id) else {
            return;
        };
        event.flags &= !event_flags::PLAYING;
        event.state = EventState::Finished;
        if let Some(channel) = event.channel
            && self.channels[channel].event == Some(id)
        {
            self.channels[channel].playing = false;
        }
    }

    pub fn live_event_count(&self) -> usize {
        self.order.len()
    }

    pub fn busy_channel_count(&self) -> usize {
        self.channels.iter().filter(|ch| ch.busy).count()
    }

    pub fn many_sounds_linear(&self) -> i32 {
        self.many_sounds.value()
    }

    fn facts_of(&self, event: &EventRec) -> EntryFacts {
        self.entries[event.entry as usize]
            .facts
            .unwrap_or(EntryFacts {
                priority: 0,
                limit: 0,
                control: 0,
                loop_count: 0,
                delay_ms: (0, 0),
                entry_volume_linear: 0,
                samples_ok: true,
                samples_resolved: true,
            })
    }

    fn effective_priority(&self, event: &EventRec) -> i32 {
        self.facts_of(event).priority + event.priority_bonus
    }

    fn find_available_channel(&self, playback: &impl PlaybackService) -> Option<usize> {
        let mut best_playing: Option<usize> = None;
        let mut best_playing_priority = 0x7f;

        let mut best_playing_volume = i32::MAX;
        let mut best_idle: Option<usize> = None;
        let mut best_idle_priority = 0x7f;

        for (index, channel) in self.channels.iter().enumerate() {
            if !channel.busy {
                return Some(index);
            }
            if channel.playing {
                let volume = channel
                    .event
                    .map_or(0, |event| playback.channel_volume(event));
                if channel.priority < best_playing_priority {
                    best_playing_priority = channel.priority;
                    best_playing_volume = volume;
                    best_playing = Some(index);
                } else if channel.priority == best_playing_priority && volume < best_playing_volume
                {

                    best_playing_priority = channel.priority;
                    best_playing_volume = volume;
                    best_playing = Some(index);
                }
            } else if channel.priority < best_idle_priority {
                best_idle_priority = channel.priority;
                best_idle = Some(index);
            }
        }

        match best_idle {
            None => best_playing,
            Some(idle) if best_idle_priority <= best_playing_priority => Some(idle),
            Some(_) => best_playing,
        }
    }

    fn allocate_channel(
        &mut self,
        id: EventId,
        priority: i32,
        playback: &mut impl PlaybackService,
    ) -> Option<usize> {
        let index = self.find_available_channel(&*playback)?;
        if self.channels[index].busy && priority < self.channels[index].priority {
            return None;
        }

        if let Some(old) = self.channels[index].event {
            playback.stop_playout(old);
        }

        self.channels[index] = ChannelRec {
            event: Some(id),
            priority,
            busy: true,
            playing: false,
        };
        Some(index)
    }

    fn find_lowest_priority(&mut self, priority: i32) -> Option<u32> {
        for row in 0..priority.clamp(0, PRIORITY_ROWS as i32) as usize {
            for bucket in 0..VOLUME_BUCKETS {
                let slot = row * VOLUME_BUCKETS + bucket;
                if let Some(entry) = self.buckets[slot].first().copied() {

                    self.buckets[slot].remove(0);
                    self.entries[entry as usize].bucket_slot = None;
                    return Some(entry);
                }
            }
        }
        None
    }

    pub fn update_tick(
        &mut self,
        now_ms: u64,
        playback: &mut impl PlaybackService,
    ) -> Vec<ArbiterAction> {
        let mut actions = Vec::new();

        self.limit_epoch = self.limit_epoch.wrapping_add(1);
        self.enforce_limits(now_ms, playback, &mut actions);
        self.run_state_machine(now_ms, playback, &mut actions);
        self.reap_and_rank(now_ms, playback, &mut actions);
        self.start_pass(now_ms, playback, &mut actions);
        self.emit_live_gains(&mut actions);
        actions
    }

    fn enforce_limits(
        &mut self,
        now_ms: u64,
        playback: &mut impl PlaybackService,
        actions: &mut Vec<ArbiterAction>,
    ) {
        let walk = self.take_walk();
        for &id in &walk {
            let Some(event) = self.event(id) else {
                continue;
            };
            let entry_index = event.entry as usize;
            if self.entries[entry_index].limit_epoch != self.limit_epoch {
                self.entries[entry_index].list.clear();
                self.entries[entry_index].count = 0;
                self.entries[entry_index].limit_epoch = self.limit_epoch;
            }

            if let Some(event) = self.event_mut(id) {
                event.volume.tick(now_ms);
                event.pan.tick(now_ms);
            }
            let Some(event) = self.event(id) else {
                continue;
            };
            if event.state == EventState::Finished {
                continue;
            }

            let facts = self.facts_of(event);
            let volume = event.volume.value();
            let interrupt = facts.control & control::INTERRUPT != 0;

            let band = facts.entry_volume_linear / 10;

            let slot = self.entries[entry_index]
                .list
                .iter()
                .position(|other| {
                    let Some(other) = self.event(*other) else {
                        return true;
                    };
                    let other_volume = other.volume.value();
                    let gap = (other_volume - volume).abs();
                    if gap < band {
                        if interrupt {
                            other.state != EventState::NeedsChannel
                        } else {
                            other.state == EventState::NeedsChannel
                        }
                    } else {
                        other_volume < volume
                    }
                })
                .unwrap_or(self.entries[entry_index].list.len());
            self.entries[entry_index].list.retain(|other| *other != id);
            let slot = slot.min(self.entries[entry_index].list.len());
            self.entries[entry_index].list.insert(slot, id);
            self.entries[entry_index].count += 1;

            let limit = facts.limit;
            let count = self.entries[entry_index].count;
            if limit != 0 && count > limit {
                let Some(victim) = self.entries[entry_index].list.pop() else {
                    continue;
                };
                if self.event(victim).is_some_and(|event| !event.is_dead()) {
                    self.release_channel(victim);
                    self.kill(victim);
                    playback.stop_playout(victim);
                    actions.push(ArbiterAction::Stop { event: victim });
                }
                self.entries[entry_index].count -= 1;
            }
        }
        self.walk = walk;
    }

    fn run_state_machine(
        &mut self,
        now_ms: u64,
        playback: &mut impl PlaybackService,
        actions: &mut Vec<ArbiterAction>,
    ) {
        let walk = self.take_walk();
        for &id in &walk {
            self.update_state(id, now_ms, playback, actions);
        }
        self.walk = walk;
    }

    fn update_state(
        &mut self,
        id: EventId,
        now_ms: u64,
        playback: &mut impl PlaybackService,
        actions: &mut Vec<ArbiterAction>,
    ) {
        let Some(event) = self.event(id) else {
            return;
        };
        match event.state {

            EventState::NeedsChannel => {
                let priority = self.effective_priority(event);
                let facts = self.facts_of(event);

                let channel = if facts.samples_ok {
                    self.allocate_channel(id, priority, playback)
                } else {
                    None
                };
                match channel {
                    Some(index) => {
                        let predelay_ms = playback.channel_acquired(id);
                        let Some(event) = self.event_mut(id) else {
                            return;
                        };
                        event.channel = Some(index);
                        event.state = EventState::Ready;

                        if facts.control & (control::PREDELAY | control::AMBIENT) == 0 {
                            return;
                        }

                        if predelay_ms < PREDELAY_FLOOR_MS {
                            return;
                        }
                        event.resume_state = EventState::Ready;
                        if event.suspend_depth == 0 {
                            event.predelay_deadline_ms = now_ms.saturating_add(predelay_ms as u64);
                        } else {
                            event.predelay_remaining_ms = predelay_ms as u64;
                        }
                        event.state = EventState::PreDelay;
                    }
                    None => {

                        if self.event(id).is_some_and(|event| !event.is_dead()) {
                            self.release_channel(id);
                            self.kill(id);
                            playback.stop_playout(id);
                            actions.push(ArbiterAction::Stop { event: id });
                        }
                    }
                }
            }

            EventState::PreDelay => {

                if event.flags & event_flags::RELEASED != 0 {
                    let event = self.event_mut(id).expect("current event");
                    event.flags &= !event_flags::RELEASED;
                    if event.channel.is_some() {
                        event.state = EventState::Finished;
                    }
                    return;
                }
                if event.suspend_depth != 0 {
                    return;
                }
                if now_ms <= event.predelay_deadline_ms {
                    return;
                }
                let resume = event.resume_state;
                if let Some(event) = self.event_mut(id) {
                    event.state = resume;
                }
            }

            EventState::Playing => {
                if event.flags & event_flags::RELEASED != 0 {

                    self.event_mut(id).expect("current event").flags &= !event_flags::RELEASED;
                    actions.push(ArbiterAction::Decay { event: id });
                    return;
                }
                let facts = self.facts_of(event);
                let leashed = facts.control & control::LOOP != 0
                    && facts.loop_count == 0
                    && event.flags & event_flags::NO_REPLAY == 0;
                if !leashed {
                    return;
                }
                let owner = event.handle_owner;
                let still_ours = owner.is_some_and(|owner| {
                    self.handles.get(&owner).is_some_and(|handle| {
                        handle.event == Some(id)
                            && self.event(id).is_some_and(|event| {
                                event.entry == handle.entry && event.serial == handle.serial
                            })
                    })
                });
                if still_ours {
                    return;
                }
                if self.event(id).is_some_and(|event| !event.is_dead()) {
                    self.release_channel(id);
                    self.kill(id);
                    playback.stop_playout(id);
                    actions.push(ArbiterAction::Stop { event: id });
                }
            }

            EventState::Finished => {
                if !event.is_dead() {
                    self.stop(id);
                    playback.stop_playout(id);
                    actions.push(ArbiterAction::Stop { event: id });
                }
            }
            EventState::Ready => {}
        }
    }

    fn reap_and_rank(
        &mut self,
        now_ms: u64,
        playback: &mut impl PlaybackService,
        actions: &mut Vec<ArbiterAction>,
    ) {
        for bucket in &mut self.buckets {
            bucket.clear();
        }
        for entry in &mut self.entries {
            entry.bucket_slot = None;
        }
        self.rank_epoch = self.rank_epoch.wrapping_add(1);

        let mut volume_sum: i32 = 0;
        let walk = self.take_walk();
        for &id in &walk {
            let Some(event) = self.event(id) else {
                continue;
            };
            let orphaned = match event.channel {
                None => true,
                Some(index) => self.channels[index].event != Some(id),
            };
            if orphaned && !event.is_dead() {
                self.release_channel(id);
                self.kill(id);
                playback.stop_playout(id);
                actions.push(ArbiterAction::Stop { event: id });
            }
            if self.event(id).is_none_or(EventRec::is_dead) {
                self.reap(id);
                continue;
            }
            let Some(event) = self.event(id) else {
                continue;
            };

            let facts = self.facts_of(event);
            if event.suspend_depth == 0 {
                volume_sum = volume_sum.saturating_add((facts.entry_volume_linear * 5) >> 12);
            }

            let priority = self.effective_priority(event);
            let bucket = event.volume.value() / BUCKET_DIVISOR;
            let entry_index = event.entry as usize;
            let entry = &mut self.entries[entry_index];
            let rank_epoch = self.rank_epoch;
            let replaces = if entry.rank_epoch == rank_epoch {
                priority > entry.best_priority
                    || (priority == entry.best_priority && bucket > entry.best_bucket)
            } else {
                entry.rank_epoch = rank_epoch;
                true
            };
            if !replaces {
                continue;
            }
            entry.best_priority = priority;
            entry.best_bucket = bucket;
            if let Some(slot) = entry.bucket_slot.take() {
                self.buckets[slot].retain(|other| *other != entry_index as u32);
            }

            let slot = priority * VOLUME_BUCKETS as i32 + bucket;

            let Ok(slot) = usize::try_from(slot) else {
                continue;
            };
            if slot >= self.buckets.len() {
                continue;
            }
            self.buckets[slot].push(entry_index as u32);
            self.entries[entry_index].bucket_slot = Some(slot);
        }
        self.walk = walk;

        let target = if volume_sum > MANY_SOUNDS_THRESHOLD {
            MANY_SOUNDS_NUMERATOR / volume_sum
        } else {
            VOLUME_SCALE
        };
        self.many_sounds.set_target(target, now_ms);
        self.many_sounds.tick(now_ms);
    }

    fn preempt_for_playout(
        &mut self,
        priority: i32,
        playback: &mut impl PlaybackService,
    ) -> Vec<EventId> {
        let mut stopped = Vec::new();
        let Some(victim_entry) = self.find_lowest_priority(priority) else {
            return stopped;
        };
        let walk = self.take_walk();
        for &other in &walk {
            if self
                .event(other)
                .is_some_and(|event| event.entry == victim_entry)
            {
                self.stop(other);
                playback.stop_playout(other);
                self.reap(other);
                stopped.push(other);
            }
        }
        self.walk = walk;
        stopped
    }

    fn start_pass(
        &mut self,
        now_ms: u64,
        playback: &mut impl PlaybackService,
        actions: &mut Vec<ArbiterAction>,
    ) {
        let walk = self.take_walk();
        for &id in &walk {
            let Some(event) = self.event(id) else {
                continue;
            };
            if event.state != EventState::Ready || event.suspend_depth != 0 {
                continue;
            }
            let no_replay = event.flags & event_flags::NO_REPLAY != 0;
            let plays_attack = event.flags & event_flags::STARTED == 0;
            let priority = self.effective_priority(event);
            if event.channel.is_none() {
                self.kill(id);
                playback.stop_playout(id);
                actions.push(ArbiterAction::Stop { event: id });
                continue;
            }

            let mut prepared = playback.load_samples(id, plays_attack)
                && !no_replay
                && playback.prepare_playout(id, plays_attack);
            while !prepared {
                let victims = self.preempt_for_playout(priority, playback);
                if victims.is_empty() {
                    break;
                }
                actions.extend(
                    victims
                        .into_iter()
                        .map(|event| ArbiterAction::Stop { event }),
                );
                prepared = playback.load_samples(id, plays_attack)
                    && !no_replay
                    && playback.prepare_playout(id, plays_attack);
            }
            if !prepared {
                self.stop(id);
                playback.stop_playout(id);
                self.reap(id);
                actions.push(ArbiterAction::Stop { event: id });
                continue;
            }

            if !playback.prepare_playout(id, plays_attack) {
                self.stop(id);
                playback.stop_playout(id);
                self.reap(id);
                actions.push(ArbiterAction::Stop { event: id });
                continue;
            }

            let Some(event) = self.event_mut(id) else {
                continue;
            };
            event
                .volume
                .set_target_immediate(event.volume.target_value());
            event.volume.tick(now_ms);
            event.pan.set_target_immediate(event.pan.target_value());
            event.pan.tick(now_ms);
            event.flags |= event_flags::STARTED | event_flags::PLAYING;
            event.state = EventState::Playing;
            let volume_linear = event.volume.value();
            let pan = event.pan.value();
            if let Some(index) = event.channel {
                self.channels[index].playing = true;
            }
            if !playback.start_playout(id, pan) {
                self.stop(id);
                playback.stop_playout(id);
                self.reap(id);
                actions.push(ArbiterAction::Stop { event: id });
                continue;
            }
            actions.push(ArbiterAction::Start {
                event: id,
                volume_linear,
                pan,
            });
        }
        self.walk = walk;
    }

    fn emit_live_gains(&self, actions: &mut Vec<ArbiterAction>) {
        for &id in &self.order {
            let Some(event) = self.event(id) else {
                continue;
            };
            if event.state != EventState::Playing || event.is_dead() {
                continue;
            }
            let started_this_pass = actions
                .iter()
                .any(|action| matches!(action, ArbiterAction::Start { event, .. } if *event == id));
            if started_this_pass {
                continue;
            }
            actions.push(ArbiterAction::Gain {
                event: id,
                volume_linear: event.volume.value(),
                pan: event.pan.value(),
            });
        }
    }
}

#[cfg(test)]
#[derive(Default)]
pub(crate) struct TestPlayback {
    predelay_ms: i32,

    volumes: BTreeMap<EventId, i32>,
}

#[cfg(test)]
impl PlaybackService for TestPlayback {
    fn channel_acquired(&mut self, _: EventId) -> i32 {
        self.predelay_ms
    }
    fn load_samples(&mut self, _: EventId, _: bool) -> bool {
        true
    }
    fn prepare_playout(&mut self, _: EventId, _: bool) -> bool {
        true
    }

    fn start_playout(&mut self, _: EventId, _: i32) -> bool {
        true
    }

    fn stop_playout(&mut self, _: EventId) {}

    fn channel_volume(&self, event: EventId) -> i32 {
        self.volumes.get(&event).copied().unwrap_or(0)
    }
}

#[cfg(all(test, tests_audio))]
#[path = "arbiter_move_sound_tests.rs"]
mod move_sound_tests;

#[cfg(all(test, tests_audio))]
#[path = "arbiter_coordinate_tests.rs"]
pub(super) mod coordinate_tests;

#[cfg(all(test, tests_audio))]
mod tests {
    use super::*;

    fn facts(priority: i32, limit: i32) -> EntryFacts {
        EntryFacts {
            priority,
            limit,
            control: 0,
            loop_count: 0,
            delay_ms: (0, 0),
            entry_volume_linear: VOLUME_SCALE,
            samples_ok: true,
            samples_resolved: true,
        }
    }

    fn request(key: &str, facts: EntryFacts, volume_linear: i32) -> PlayRequest {
        PlayRequest {
            key: key.to_owned(),
            facts,
            volume_linear,
            pan: VOLUME_SCALE / 2,
        }
    }

    fn started(actions: &[ArbiterAction]) -> Vec<EventId> {
        actions
            .iter()
            .filter_map(|action| match action {
                ArbiterAction::Start { event, .. } => Some(*event),
                _ => None,
            })
            .collect()
    }

    fn stopped(actions: &[ArbiterAction]) -> Vec<EventId> {
        actions
            .iter()
            .filter_map(|action| match action {
                ArbiterAction::Stop { event } => Some(*event),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_full_pool_evicts_the_quietest_equal_priority_channel() {
        for (quiet, evicted) in [(Some(5), 5), (None, 0)] {
            let mut arbiter = SoundArbiter::new(0);
            let mut playback = TestPlayback::default();
            let old: Vec<_> = (0..MAX_CHANNELS)
                .map(|index| {
                    arbiter
                        .submit(
                            &request(&format!("OLD{index}"), facts(2, 0), VOLUME_SCALE),
                            0,
                        )
                        .unwrap()
                })
                .collect();
            let actions = arbiter.update_tick(100, &mut playback);
            assert_eq!(started(&actions).len(), MAX_CHANNELS);
            for (index, &event) in old.iter().enumerate() {
                let volume = if Some(index) == quiet { 0x1000 } else { 0x3000 };
                playback.volumes.insert(event, volume);
            }
            let next = arbiter
                .submit(&request("NEW", facts(2, 0), VOLUME_SCALE), 110)
                .unwrap();
            let actions = arbiter.update_tick(150, &mut playback);
            assert_eq!(stopped(&actions), [old[evicted]]);
            assert_eq!(started(&actions), [next]);
        }
    }

    #[test]
    fn channel_reuse_and_limit_stop_old_playout_before_next_admission() {
        struct BoundaryProbe(Vec<(&'static str, EventId)>);
        impl PlaybackService for BoundaryProbe {
            fn channel_acquired(&mut self, event: EventId) -> i32 {
                self.0.push(("admission", event));
                0
            }
            fn load_samples(&mut self, _: EventId, _: bool) -> bool {
                true
            }
            fn prepare_playout(&mut self, _: EventId, _: bool) -> bool {
                true
            }
            fn start_playout(&mut self, _: EventId, _: i32) -> bool {
                true
            }
            fn stop_playout(&mut self, event: EventId) {
                self.0.push(("stop", event));
            }
            fn channel_volume(&self, _: EventId) -> i32 {
                0
            }
        }

        for limited in [false, true] {
            let mut arbiter = SoundArbiter::new(0);
            let mut playback = BoundaryProbe(Vec::new());
            let count = if limited { 1 } else { MAX_CHANNELS };
            let mut old = Vec::with_capacity(count);
            for index in 0..count {
                old.push(
                    arbiter
                        .submit(
                            &request(
                                &format!("OLD{index}"),
                                facts(2, i32::from(limited)),
                                VOLUME_SCALE / 2,
                            ),
                            0,
                        )
                        .unwrap(),
                );
            }
            assert_eq!(
                arbiter
                    .update_tick(100, &mut playback)
                    .iter()
                    .filter(|action| { matches!(action, ArbiterAction::Start { .. }) })
                    .count(),
                count
            );
            playback.0.clear();
            let next = arbiter
                .submit(
                    &request(
                        if limited { "OLD0" } else { "NEW" },
                        facts(if limited { 2 } else { 3 }, i32::from(limited)),
                        VOLUME_SCALE,
                    ),
                    110,
                )
                .unwrap();
            arbiter.update_tick(150, &mut playback);
            let stop = playback.0.iter().position(|call| *call == ("stop", old[0]));
            let admission = playback
                .0
                .iter()
                .position(|call| *call == ("admission", next));
            assert!(
                stop.zip(admission)
                    .is_some_and(|(stop, admission)| stop < admission),
                "old source must stop before new admission (limited={limited}): {:?}",
                playback.0
            );
        }
    }

    #[test]
    fn ordinary_startup_reserves_three_channels_for_streams() {

        let mut arbiter = SoundArbiter::new(0);
        for index in 0..16 {
            arbiter
                .submit(
                    &request(&format!("CUE{index}"), facts(2, 0), VOLUME_SCALE),
                    0,
                )
                .expect("pool slot");
        }
        let actions = arbiter.update_tick(1034, &mut TestPlayback::default());
        assert_eq!(started(&actions).len(), 13);
        assert_eq!(arbiter.busy_channel_count(), 13);
    }

    #[test]
    fn an_extra_equal_priority_cue_displaces_one_in_the_full_ordinary_pool() {
        let mut arbiter = SoundArbiter::new(0);
        let mut ids = Vec::new();
        for index in 0..=MAX_CHANNELS {
            let key = format!("CUE{index}");
            ids.push(
                arbiter
                    .submit(&request(&key, facts(2, 0), VOLUME_SCALE), 0)
                    .expect("pool slot"),
            );
        }
        let actions = arbiter.update_tick(100, &mut TestPlayback::default());
        assert_eq!(started(&actions).len(), MAX_CHANNELS);
        assert_eq!(arbiter.busy_channel_count(), MAX_CHANNELS);

        assert_eq!(stopped(&actions), vec![ids[0]]);
        assert!(started(&actions).contains(&ids[MAX_CHANNELS]));
    }

    #[test]
    fn a_higher_priority_cue_preempts_a_full_pool_of_lower_priority_ones() {
        let mut arbiter = SoundArbiter::new(0);
        for index in 0..MAX_CHANNELS {
            let key = format!("QUIET{index}");
            arbiter
                .submit(&request(&key, facts(0, 0), VOLUME_SCALE / 4), 0)
                .expect("pool slot");
        }
        assert_eq!(
            started(&arbiter.update_tick(100, &mut TestPlayback::default())).len(),
            MAX_CHANNELS
        );

        let loud = arbiter
            .submit(&request("LOUD", facts(4, 0), VOLUME_SCALE), 200)
            .expect("pool slot");
        let actions = arbiter.update_tick(200, &mut TestPlayback::default());
        assert!(started(&actions).contains(&loud));
        assert_eq!(stopped(&actions).len(), 1);
    }

    #[test]
    fn a_lower_priority_cue_never_displaces_a_full_pool_of_higher_priority_ones() {
        let mut arbiter = SoundArbiter::new(0);
        for index in 0..MAX_CHANNELS {
            let key = format!("LOUD{index}");
            arbiter
                .submit(&request(&key, facts(4, 0), VOLUME_SCALE), 0)
                .expect("pool slot");
        }
        arbiter.update_tick(100, &mut TestPlayback::default());
        let quiet = arbiter
            .submit(&request("QUIET", facts(0, 0), VOLUME_SCALE), 200)
            .expect("pool slot");
        let actions = arbiter.update_tick(200, &mut TestPlayback::default());
        assert!(!started(&actions).contains(&quiet));
        assert_eq!(stopped(&actions), vec![quiet]);
        assert_eq!(arbiter.busy_channel_count(), MAX_CHANNELS);
    }

    #[test]
    fn limit_one_keeps_the_loudest_instance_and_kills_the_quietest() {
        let mut arbiter = SoundArbiter::new(0);
        let quiet = arbiter
            .submit(&request("CUE", facts(2, 1), VOLUME_SCALE / 8), 0)
            .expect("pool slot");
        let loud = arbiter
            .submit(&request("CUE", facts(2, 1), VOLUME_SCALE), 0)
            .expect("pool slot");
        let actions = arbiter.update_tick(100, &mut TestPlayback::default());
        assert_eq!(stopped(&actions), vec![quiet]);
        assert!(started(&actions).contains(&loud));
    }

    #[test]
    fn control_interrupt_only_flips_the_limit_sort_tie_break() {

        let run = |interrupt: bool| {
            let mut arbiter = SoundArbiter::new(0);
            let mut cue = facts(2, 1);
            if interrupt {
                cue.control = control::INTERRUPT;
            }
            let first = arbiter
                .submit(&request("CUE", cue, VOLUME_SCALE), 0)
                .expect("pool slot");
            arbiter.update_tick(100, &mut TestPlayback::default());
            let second = arbiter
                .submit(&request("CUE", cue, VOLUME_SCALE), 200)
                .expect("pool slot");
            let victims = stopped(&arbiter.update_tick(200, &mut TestPlayback::default()));
            (first, second, victims)
        };

        let (_first, second, victims) = run(false);
        assert_eq!(victims, vec![second]);

        let (first, _second, victims) = run(true);
        assert_eq!(victims, vec![first]);
    }

    #[test]
    fn limit_zero_is_unlimited() {
        let mut arbiter = SoundArbiter::new(0);
        for _ in 0..6 {
            arbiter
                .submit(&request("CUE", facts(2, 0), VOLUME_SCALE), 0)
                .expect("pool slot");
        }
        let actions = arbiter.update_tick(100, &mut TestPlayback::default());
        assert!(stopped(&actions).is_empty());
        assert_eq!(started(&actions).len(), 6);
    }

    #[test]
    fn an_owner_driven_loop_sustains_until_the_handle_is_cleared() {
        let mut arbiter = SoundArbiter::new(0);
        let mut loop_facts = facts(1, 3);
        loop_facts.control = control::LOOP | control::RANDOM | control::ALL;
        let event = arbiter
            .submit(
                &request("ROCKETEERMOVELOOP", loop_facts, VOLUME_SCALE / 4),
                0,
            )
            .expect("pool slot");
        arbiter.set_loop_handle(
            HandleOwner::Positional(1234),
            Some(event),
            "ROCKETEERMOVELOOP",
        );

        let actions = arbiter.update_tick(100, &mut TestPlayback::default());
        assert!(matches!(
            actions
                .iter()
                .find(|a| matches!(a, ArbiterAction::Start { .. })),
            Some(ArbiterAction::Start { .. })
        ));

        for pass in 1..=10 {
            let actions = arbiter.update_tick(100 + pass * 40, &mut TestPlayback::default());
            assert!(stopped(&actions).is_empty(), "pass {pass} stopped the loop");
        }

        arbiter.set_loop_handle(HandleOwner::Positional(1234), None, "ROCKETEERMOVELOOP");
        let actions = arbiter.update_tick(1000, &mut TestPlayback::default());
        assert_eq!(stopped(&actions), vec![event]);
    }

    #[test]
    fn release_lets_an_owner_loop_play_out_and_spares_other_entries() {
        let mut arbiter = SoundArbiter::new(0);
        let mut loop_facts = facts(1, 0);
        loop_facts.control = control::LOOP;
        let mut counted_facts = loop_facts;
        counted_facts.loop_count = 3;
        let looped = arbiter
            .submit(&request("SPINLOOP", loop_facts, VOLUME_SCALE), 0)
            .expect("pool slot");
        let counted = arbiter
            .submit(&request("COUNTED", counted_facts, VOLUME_SCALE), 0)
            .expect("pool slot");
        let one_shot = arbiter
            .submit(&request("SHOT", facts(1, 0), VOLUME_SCALE), 0)
            .expect("pool slot");
        arbiter.set_loop_handle(HandleOwner::Positional(1), Some(looped), "SPINLOOP");
        arbiter.update_tick(100, &mut TestPlayback::default());
        for id in [looped, counted, one_shot] {
            arbiter.release(id);
        }
        let released = |arbiter: &SoundArbiter, id: EventId| {
            arbiter.event(id).map(|event| {
                event.flags & (event_flags::NO_REPLAY | event_flags::RELEASED)
                    == event_flags::NO_REPLAY | event_flags::RELEASED
            })
        };
        assert_eq!(released(&arbiter, looped), Some(true));
        assert_eq!(released(&arbiter, counted), Some(false));
        assert_eq!(released(&arbiter, one_shot), Some(false));
        arbiter.clear_loop_handle(HandleOwner::Positional(1));
        let actions = arbiter.update_tick(200, &mut TestPlayback::default());
        assert!(
            !stopped(&actions).contains(&looped),
            "a released loop plays out its pass"
        );
    }

    #[test]
    fn a_loopable_handle_outlives_its_event_for_the_re_drive() {
        let mut arbiter = SoundArbiter::new(0);
        let mut loop_facts = facts(1, 0);
        loop_facts.control = control::LOOP;
        let looped = arbiter
            .submit(&request("SPINLOOP", loop_facts, VOLUME_SCALE), 0)
            .expect("pool slot");
        let one_shot = arbiter
            .submit(&request("SHOT", facts(1, 0), VOLUME_SCALE), 0)
            .expect("pool slot");
        arbiter.set_loop_handle(HandleOwner::Positional(1), Some(looped), "SPINLOOP");
        arbiter.set_loop_handle(HandleOwner::Positional(2), Some(one_shot), "SHOT");
        arbiter.keep_loop_sound(HandleOwner::Positional(3), "SPINLOOP", true);
        arbiter.update_tick(100, &mut TestPlayback::default());
        arbiter.stop(looped);
        arbiter.stop(one_shot);
        arbiter.update_tick(200, &mut TestPlayback::default());
        assert_eq!(arbiter.loop_handle_owners(), vec![1, 3]);
        assert_eq!(
            arbiter.kept_loop_key(HandleOwner::Positional(1)),
            Some("SPINLOOP")
        );
        assert_eq!(
            arbiter.kept_loop_key(HandleOwner::Positional(3)),
            Some("SPINLOOP")
        );
        assert_eq!(arbiter.kept_loop_key(HandleOwner::Positional(2)), None);
        arbiter.clear_loop_handle(HandleOwner::Positional(1));
        assert_eq!(arbiter.loop_handle_owners(), vec![3]);
    }

    #[test]
    fn a_loop_without_an_owner_dies_immediately() {
        let mut arbiter = SoundArbiter::new(0);
        let mut loop_facts = facts(1, 0);
        loop_facts.control = control::LOOP;
        let event = arbiter
            .submit(&request("ORPHAN", loop_facts, VOLUME_SCALE), 0)
            .expect("pool slot");
        arbiter.update_tick(100, &mut TestPlayback::default());
        let actions = arbiter.update_tick(200, &mut TestPlayback::default());
        assert_eq!(stopped(&actions), vec![event]);
    }

    #[test]
    fn a_predelay_holds_the_cue_and_a_sub_floor_draw_is_discarded() {
        let mut delayed = facts(2, 0);
        delayed.control = control::PREDELAY;
        delayed.delay_ms = (0, 400);

        let mut arbiter = SoundArbiter::new(0);
        let held = request("GRIZZLYSTART", delayed, VOLUME_SCALE);

        let event = arbiter.submit(&held, 0).expect("pool slot");
        assert!(
            started(&arbiter.update_tick(
                40,
                &mut TestPlayback {
                    predelay_ms: 300,
                    ..Default::default()
                }
            ))
            .is_empty()
        );
        assert!(started(&arbiter.update_tick(200, &mut TestPlayback::default())).is_empty());
        assert!(started(&arbiter.update_tick(400, &mut TestPlayback::default())).contains(&event));

        let mut arbiter = SoundArbiter::new(0);
        let prompt = request("GRIZZLYSTART", delayed, VOLUME_SCALE);

        let event = arbiter.submit(&prompt, 0).expect("pool slot");
        assert!(
            started(&arbiter.update_tick(
                40,
                &mut TestPlayback {
                    predelay_ms: PREDELAY_FLOOR_MS - 1,
                    ..Default::default()
                }
            ))
            .contains(&event)
        );

        let mut arbiter = SoundArbiter::new(0);
        let plain = request("PLAIN", facts(2, 0), VOLUME_SCALE);

        let event = arbiter.submit(&plain, 0).expect("pool slot");
        assert!(
            started(&arbiter.update_tick(
                40,
                &mut TestPlayback {
                    predelay_ms: 300,
                    ..Default::default()
                }
            ))
            .contains(&event)
        );
    }

    #[test]
    fn suspension_freezes_the_predelay_and_blocks_the_start_pass() {
        let mut arbiter = SoundArbiter::new(0);
        let mut delayed = facts(2, 0);
        delayed.control = control::PREDELAY;
        delayed.delay_ms = (100, 100);
        let held = request("CUE", delayed, VOLUME_SCALE);

        let event = arbiter.submit(&held, 0).expect("pool slot");
        arbiter.update_tick(
            10,
            &mut TestPlayback {
                predelay_ms: 100,
                ..Default::default()
            },
        );
        arbiter.suspend_all(50);

        for pass in 0..10 {
            assert!(
                started(&arbiter.update_tick(100 + pass * 1000, &mut TestPlayback::default()))
                    .is_empty()
            );
        }
        assert_eq!(arbiter.live_event_count(), 1);
        arbiter.resume_all(10_100);
        assert!(started(&arbiter.update_tick(10_140, &mut TestPlayback::default())).is_empty());
        assert!(
            started(&arbiter.update_tick(10_200, &mut TestPlayback::default())).contains(&event)
        );
    }

    #[test]
    fn sample_memory_preemption_stops_every_event_of_the_lowest_priority_entry() {
        let mut arbiter = SoundArbiter::new(0);
        let a = arbiter
            .submit(&request("QUIET", facts(1, 0), VOLUME_SCALE / 8), 0)
            .expect("pool slot");
        let b = arbiter
            .submit(&request("QUIET", facts(1, 0), VOLUME_SCALE / 8), 0)
            .expect("pool slot");
        let peer = arbiter
            .submit(&request("PEER", facts(3, 0), VOLUME_SCALE), 0)
            .expect("pool slot");
        arbiter.update_tick(100, &mut TestPlayback::default());

        assert!(
            arbiter
                .preempt_for_playout(1, &mut TestPlayback::default())
                .is_empty()
        );

        let mut victims = arbiter.preempt_for_playout(3, &mut TestPlayback::default());
        victims.sort();
        assert_eq!(victims, vec![a, b]);
        assert!(arbiter.event(peer).is_some_and(|event| !event.is_dead()));
    }

    #[test]
    fn the_many_sounds_limiter_engages_on_the_summed_volume_budget() {
        let mut arbiter = SoundArbiter::new(0);
        let mut quiet = facts(2, 0);
        quiet.entry_volume_linear = 13107;
        for index in 0..6 {
            arbiter
                .submit(&request(&format!("C{index}"), quiet, VOLUME_SCALE), 0)
                .expect("pool slot");
        }
        arbiter.update_tick(100, &mut TestPlayback::default());
        assert_eq!(arbiter.many_sounds_linear(), VOLUME_SCALE);

        arbiter
            .submit(&request("C6", quiet, VOLUME_SCALE), 200)
            .expect("pool slot");
        arbiter.update_tick(200, &mut TestPlayback::default());

        arbiter.update_tick(4000, &mut TestPlayback::default());
        assert!(
            arbiter.many_sounds_linear() < VOLUME_SCALE,
            "limiter never engaged at a 105-unit budget"
        );
    }

    #[test]
    fn the_volume_ramp_glides_over_one_second_and_snaps_before_playback() {
        let mut interp = VolumeInterp::new(0, 0);
        interp.set_target(VOLUME_SCALE, 0);

        interp.tick(500);
        assert_eq!(interp.value(), VOLUME_SCALE / 2 - 1);
        interp.tick(1000);
        assert_eq!(interp.value(), VOLUME_SCALE - 1);
        interp.tick(1001);
        assert_eq!(interp.value(), VOLUME_SCALE);

        let mut arbiter = SoundArbiter::new(0);
        let event = arbiter
            .submit(&request("CUE", facts(2, 0), VOLUME_SCALE), 0)
            .expect("pool slot");

        arbiter.set_volume(event, 0, 0);
        assert_eq!(arbiter.live_gain(event), Some((0, VOLUME_SCALE / 2)));
        arbiter.update_tick(40, &mut TestPlayback::default());

        arbiter.set_volume(event, VOLUME_SCALE, 40);
        assert_eq!(arbiter.live_gain(event).map(|(v, _)| v), Some(0));
        arbiter.update_tick(540, &mut TestPlayback::default());
        assert_eq!(
            arbiter.live_gain(event).map(|(v, _)| v),
            Some(VOLUME_SCALE / 2 - 1)
        );
    }

    #[test]
    fn the_pump_gate_is_strictly_more_than_thirty_three_milliseconds() {
        let mut clock = AudioServiceClock::default();
        assert!(!clock.admit(0));
        assert!(!clock.admit(PUMP_PERIOD_MS));
        assert!(clock.admit(PUMP_PERIOD_MS + 1));
    }

    #[test]
    fn a_recycled_event_invalidates_its_owner_handle() {
        let mut arbiter = SoundArbiter::new(0);
        let mut loop_facts = facts(2, 0);
        loop_facts.control = control::LOOP;
        let first = arbiter
            .submit(&request("CUE", loop_facts, VOLUME_SCALE), 0)
            .expect("pool slot");
        arbiter.set_loop_handle(HandleOwner::Positional(7), Some(first), "CUE");
        assert_eq!(
            arbiter.validate_loop_handle(HandleOwner::Positional(7)),
            Some(first)
        );
        arbiter.stop(first);
        arbiter.update_tick(100, &mut TestPlayback::default());
        assert_eq!(
            arbiter.validate_loop_handle(HandleOwner::Positional(7)),
            None
        );
    }

    #[test]
    fn natural_completion_retains_voice_handle_until_sound_service() {
        let mut arbiter = SoundArbiter::new(1000);
        let owner = HandleOwner::UnitVoice(1);
        let event = arbiter
            .submit(&request("GIMOVE", facts(2, 5), 13926), 1000)
            .unwrap();
        arbiter.set_loop_handle(owner, Some(event), "GIMOVE");
        arbiter.update_tick(1034, &mut TestPlayback::default());
        let serial = arbiter.event(event).unwrap().serial;
        let channel = arbiter.event(event).unwrap().channel;
        let token = arbiter.event_token(event).unwrap();
        assert!(!arbiter.notify_playout_ended(token, PlayoutEnd::default(), 1100));
        assert_eq!(arbiter.validate_loop_handle(owner), Some(event));
        let ended = arbiter.event(event).unwrap();
        assert_eq!(ended.state, EventState::Finished);
        assert_eq!(ended.serial, serial);
        assert_eq!(ended.channel, channel);
        assert_eq!(ended.flags & event_flags::PLAYING, 0);
        assert_eq!(ended.flags & event_flags::DEAD, 0);
        arbiter.update_tick(2635, &mut TestPlayback::default());
        assert_eq!(arbiter.validate_loop_handle(owner), None);
        assert_eq!(arbiter.live_event_count(), 0);
        assert_eq!(arbiter.busy_channel_count(), 0);
    }

    #[test]
    fn a_full_volume_entry_spills_into_the_next_priority_row() {
        let mut arbiter = SoundArbiter::new(0);
        let loud = arbiter
            .submit(&request("LOUD", facts(2, 0), VOLUME_SCALE), 0)
            .expect("pool slot");
        let quiet = arbiter
            .submit(&request("QUIET", facts(2, 0), VOLUME_SCALE / 4), 0)
            .expect("pool slot");
        arbiter.update_tick(100, &mut TestPlayback::default());

        let loud_entry = arbiter.entry_index("LOUD") as usize;
        let quiet_entry = arbiter.entry_index("QUIET") as usize;
        assert_eq!(
            arbiter.entries[loud_entry].bucket_slot,
            Some(3 * VOLUME_BUCKETS)
        );
        assert_eq!(
            arbiter.entries[quiet_entry].bucket_slot,
            Some(2 * VOLUME_BUCKETS + 2)
        );

        assert_eq!(
            arbiter.preempt_for_playout(3, &mut TestPlayback::default()),
            vec![quiet]
        );

        assert!(
            arbiter
                .preempt_for_playout(3, &mut TestPlayback::default())
                .is_empty()
        );

        assert_eq!(
            arbiter.preempt_for_playout(4, &mut TestPlayback::default()),
            vec![loud]
        );
    }

    #[test]
    fn a_gap_restarts_the_event_and_a_release_in_it_ends_the_event() {
        let mut arbiter = SoundArbiter::new(0);
        let owner = HandleOwner::Positional(9);
        let event = arbiter
            .submit(&request("AMB", facts(2, 0), VOLUME_SCALE), 0)
            .unwrap();
        arbiter.set_loop_handle(owner, Some(event), "AMB");
        assert!(started(&arbiter.update_tick(40, &mut TestPlayback::default())).contains(&event));
        let token = arbiter.event_token(event).unwrap();
        let gap = PlayoutEnd {
            gap_ms: 5000,
            next: false,
            queue_count: 2,
        };
        assert!(arbiter.notify_playout_ended(token, gap, 100));
        assert!(started(&arbiter.update_tick(5100, &mut TestPlayback::default())).is_empty());
        assert!(started(&arbiter.update_tick(5140, &mut TestPlayback::default())).contains(&event));

        assert!(arbiter.notify_playout_ended(token, gap, 6000));
        arbiter.detach_owner(owner);
        let actions = arbiter.update_tick(6040, &mut TestPlayback::default());
        assert!(started(&actions).is_empty() && stopped(&actions).is_empty());
        assert_eq!(arbiter.event(event).unwrap().state, EventState::Finished);
        let actions = arbiter.update_tick(12_000, &mut TestPlayback::default());
        assert_eq!(stopped(&actions), [event]);
        assert!(started(&actions).is_empty());
    }

    #[test]
    fn an_entry_without_samples_dies_before_taking_a_channel() {
        struct Admissions(u32);
        impl PlaybackService for Admissions {
            fn channel_acquired(&mut self, _: EventId) -> i32 {
                self.0 += 1;
                0
            }
            fn load_samples(&mut self, _: EventId, _: bool) -> bool {
                true
            }
            fn prepare_playout(&mut self, _: EventId, _: bool) -> bool {
                true
            }
            fn start_playout(&mut self, _: EventId, _: i32) -> bool {
                true
            }
            fn stop_playout(&mut self, _: EventId) {}
            fn channel_volume(&self, _: EventId) -> i32 {
                0
            }
        }
        let mut arbiter = SoundArbiter::new(0);
        let mut empty = facts(3, 0);
        empty.samples_ok = false;
        let event = arbiter
            .submit(&request("CAMPFIRELOOP", empty, VOLUME_SCALE), 0)
            .unwrap();
        let mut playback = Admissions(0);
        let actions = arbiter.update_tick(40, &mut playback);
        assert_eq!(stopped(&actions), [event]);
        assert!(started(&actions).is_empty());
        assert_eq!(playback.0, 0);
        assert_eq!(arbiter.busy_channel_count(), 0);
    }
}

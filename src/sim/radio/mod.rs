use serde::{Deserialize, Serialize};

#[cfg(all(test, tests_sim_p_s))]
mod civilian_tests;
pub mod contacts;
pub mod receive;
mod tether;
pub use contacts::Contacts;
pub(crate) use receive::receive_radio;
pub use tether::Tether;

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::terrain_object::TerrainObjectStore;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::LifecycleTestEvent;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::gated::LifecycleTestEvents;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::trace_lifecycle_for_test;
use crate::sim::world::{FrameEffects, Simulation};

use crate::sim::entity_store::EntityStore;
#[cfg(any(test, feature = "test-support"))]
use std::cell::RefCell;

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RadioTestEvent {
    BroadcastSlotRead {
        sender_sid: u64,
        slot: usize,
        target_sid: Option<u64>,
    },
    SenderBreakCleared {
        sender_sid: u64,
        target_sid: u64,
    },
    ReceiverClassEffect {
        receiver_sid: u64,
        sender_sid: u64,
    },
    ReceiverCommonCleared {
        receiver_sid: u64,
        sender_sid: u64,
    },
    ObjectMarkRefresh {
        receiver_sid: u64,
        sender_sid: Option<u64>,
        sender_cell_marked: Option<bool>,
        sender_cell_listed: Option<bool>,
        accepted: bool,
    },
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static RADIO_TEST_TRACE: RefCell<Vec<RadioTestEvent>> = const { RefCell::new(Vec::new()) };
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn clear_test_trace() {
    RADIO_TEST_TRACE.with(|trace| trace.borrow_mut().clear());
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn take_test_trace() -> Vec<RadioTestEvent> {
    RADIO_TEST_TRACE.with(|trace| std::mem::take(&mut *trace.borrow_mut()))
}

#[cfg(any(test, feature = "test-support"))]
fn record_test_event(event: RadioTestEvent) {
    RADIO_TEST_TRACE.with(|trace| trace.borrow_mut().push(event));
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransmitRecord {
    pub(crate) sender_sid: u64,
    pub(crate) msg: u8,
    pub(crate) target_sid: u64,
    pub(crate) reply: Option<u8>,
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static TRANSMIT_LOG: RefCell<Vec<TransmitRecord>> = const { RefCell::new(Vec::new()) };
}

#[cfg(any(test, feature = "test-support"))]
pub fn take_transmit_log() -> Vec<TransmitRecord> {
    TRANSMIT_LOG.with(|log| std::mem::take(&mut *log.borrow_mut()))
}

pub(crate) fn broadcast(
    sim: &mut Simulation,
    sender_sid: u64,
    message: RadioMessage,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    if message.is_object_message() {
        broadcast_object_message(
            &mut sim.substrate,
            &sim.interner,
            &sim.house_alliances,
            &sim.houses,
            &sim.ares_tunnels,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            &mut sim.lifecycle_test_events,
            sender_sid,
            message,
            rules,
        );
        return;
    }
    for slot in 0..contact_capacity(&sim.substrate.entities, sender_sid) {
        if let Some(target_sid) = broadcast_slot(&sim.substrate.entities, sender_sid, slot) {
            transmit(
                sim,
                sender_sid,
                target_sid,
                message,
                RadioPayload::default(),
                rules,
                effects,
            );
        }
    }
}

pub(crate) fn broadcast_object_message(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &Houses,
    ares_tunnels: &AresTunnels,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sender_sid: u64,
    message: RadioMessage,
    rules: &RuleSet,
) {
    for slot in 0..contact_capacity(&substrate.entities, sender_sid) {
        let target_sid = broadcast_slot(&substrate.entities, sender_sid, slot);
        #[cfg(any(test, feature = "test-support"))]
        if message == RadioMessage::Break {
            trace_lifecycle_for_test(
                lifecycle_test_events,
                LifecycleTestEvent::BreakSlot {
                    slot,
                    target: target_sid,
                },
            );
        }
        if let Some(target_sid) = target_sid {
            transmit_object_message(
                substrate,
                interner,
                alliances,
                houses,
                ares_tunnels,
                terrain_objects,
                terrain,
                binary_frame,
                lifecycle_test_events,
                sender_sid,
                target_sid,
                message,
                RadioPayload::default(),
                rules,
            );
        }
    }
}

fn contact_capacity(entities: &EntityStore, sender_sid: u64) -> usize {
    entities
        .get(sender_sid)
        .map_or(0, |sender| sender.seldom.radio_contacts.capacity())
}

fn broadcast_slot(entities: &EntityStore, sender_sid: u64, slot: usize) -> Option<u64> {
    let target_sid = entities
        .get(sender_sid)
        .and_then(|sender| sender.seldom.radio_contacts.slot(slot));
    #[cfg(any(test, feature = "test-support"))]
    record_test_event(RadioTestEvent::BroadcastSlotRead {
        sender_sid,
        slot,
        target_sid,
    });
    target_sid
}

pub fn transmit(
    sim: &mut Simulation,
    sender_sid: u64,
    target_sid: u64,
    msg: RadioMessage,
    payload: RadioPayload,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> RadioResponse {
    if msg.is_object_message() {
        return transmit_object_message(
            &mut sim.substrate,
            &sim.interner,
            &sim.house_alliances,
            &sim.houses,
            &sim.ares_tunnels,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            &mut sim.lifecycle_test_events,
            sender_sid,
            target_sid,
            msg,
            payload,
            rules,
        );
    }
    #[cfg(any(test, feature = "test-support"))]
    let log_index = log_transmit(sender_sid, msg, target_sid);
    let filtered = as_techno(&sim.substrate.entities, sender_sid);
    let reply = receive_radio(sim, target_sid, filtered, msg, payload, rules, effects);
    #[cfg(any(test, feature = "test-support"))]
    log_transmit_reply(log_index, reply);
    reply
}

pub(crate) fn transmit_object_message(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &Houses,
    ares_tunnels: &AresTunnels,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sender_sid: u64,
    target_sid: u64,
    msg: RadioMessage,
    payload: RadioPayload,
    rules: &RuleSet,
) -> RadioResponse {
    debug_assert!(msg.is_object_message(), "{msg:?} is not an object message");
    if msg == RadioMessage::AnimStop {
        return transmit_anim_stop(substrate, interner, sender_sid, target_sid, rules);
    }
    #[cfg(any(test, feature = "test-support"))]
    let log_index = log_transmit(sender_sid, msg, target_sid);
    let filtered = as_techno(&substrate.entities, sender_sid);
    let reply = match msg {
        RadioMessage::Hello => transmit_hello(
            substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            binary_frame,
            lifecycle_test_events,
            sender_sid,
            target_sid,
            filtered,
            rules,
        ),
        RadioMessage::Break => transmit_over_out(
            substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            binary_frame,
            lifecycle_test_events,
            sender_sid,
            target_sid,
            filtered,
            rules,
        ),
        _ => receive::receive_object_message(
            substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            binary_frame,
            lifecycle_test_events,
            target_sid,
            filtered,
            msg,
            payload,
            rules,
        ),
    };
    #[cfg(any(test, feature = "test-support"))]
    log_transmit_reply(log_index, reply);
    reply
}

#[cfg(any(test, feature = "test-support"))]
fn log_transmit(sender_sid: u64, msg: RadioMessage, target_sid: u64) -> usize {
    TRANSMIT_LOG.with(|log| {
        let mut log = log.borrow_mut();
        log.push(TransmitRecord {
            sender_sid,
            msg: msg.code(),
            target_sid,
            reply: None,
        });
        log.len() - 1
    })
}

#[cfg(any(test, feature = "test-support"))]
fn log_transmit_reply(log_index: usize, reply: RadioResponse) {
    TRANSMIT_LOG.with(|log| {
        if let Some(record) = log.borrow_mut().get_mut(log_index) {
            record.reply = Some(reply.code());
        }
    });
}

fn transmit_anim_stop(
    substrate: &crate::sim::world::ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    sender_sid: u64,
    target_sid: u64,
    rules: &RuleSet,
) -> RadioResponse {
    #[cfg(any(test, feature = "test-support"))]
    let log_index = log_transmit(sender_sid, RadioMessage::AnimStop, target_sid);
    let reply = receive::anim_stop_receive(
        substrate,
        interner,
        target_sid,
        as_techno(&substrate.entities, sender_sid),
        rules,
    );
    #[cfg(any(test, feature = "test-support"))]
    log_transmit_reply(log_index, reply);
    reply
}

pub(crate) fn transmit_anim_stop_to_contact(
    substrate: &crate::sim::world::ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    sender_sid: u64,
    rules: &RuleSet,
) -> RadioResponse {
    let Some(target_sid) = first_contact(&substrate.entities, sender_sid) else {
        return RadioResponse::None;
    };
    transmit_anim_stop(substrate, interner, sender_sid, target_sid, rules)
}

pub(crate) fn transmit_to_contact(
    sim: &mut Simulation,
    sender_sid: u64,
    msg: RadioMessage,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> RadioResponse {
    let Some(target_sid) = first_contact(&sim.substrate.entities, sender_sid) else {
        return RadioResponse::None;
    };
    transmit(
        sim,
        sender_sid,
        target_sid,
        msg,
        RadioPayload::default(),
        rules,
        effects,
    )
}

pub(crate) fn transmit_object_message_to_contact(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &Houses,
    ares_tunnels: &AresTunnels,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sender_sid: u64,
    msg: RadioMessage,
    rules: &RuleSet,
) -> RadioResponse {
    let Some(target_sid) = first_contact(&substrate.entities, sender_sid) else {
        return RadioResponse::None;
    };
    transmit_object_message(
        substrate,
        interner,
        alliances,
        houses,
        ares_tunnels,
        terrain_objects,
        terrain,
        binary_frame,
        lifecycle_test_events,
        sender_sid,
        target_sid,
        msg,
        RadioPayload::default(),
        rules,
    )
}

fn first_contact(entities: &EntityStore, sender_sid: u64) -> Option<u64> {
    entities
        .get(sender_sid)
        .and_then(|sender| sender.seldom.radio_contacts.slot(0))
}

pub(crate) fn as_techno(entities: &EntityStore, id: u64) -> Option<u64> {
    match entities.get(id)?.category() {
        EntityCategory::Unit
        | EntityCategory::Infantry
        | EntityCategory::Structure
        | EntityCategory::Aircraft => Some(id),
    }
}

fn transmit_hello(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &Houses,
    ares_tunnels: &AresTunnels,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sender_sid: u64,
    target_sid: u64,
    filtered: Option<u64>,
    rules: &RuleSet,
) -> RadioResponse {
    let Some(sender) = substrate.entities.get(sender_sid) else {
        return RadioResponse::Negatory;
    };
    if sender.seldom.radio_contacts.contains(target_sid) {
        return RadioResponse::Roger;
    }
    let slot = match sender.seldom.radio_contacts.first_free() {
        Some(slot) => slot,
        None => {
            if let Some(evicted) = sender.seldom.radio_contacts.slot(0) {
                transmit_object_message(
                    substrate,
                    interner,
                    alliances,
                    houses,
                    ares_tunnels,
                    terrain_objects,
                    terrain,
                    binary_frame,
                    lifecycle_test_events,
                    sender_sid,
                    evicted,
                    RadioMessage::Break,
                    RadioPayload::default(),
                    rules,
                );
            }
            0
        }
    };
    let response = receive::receive_object_message(
        substrate,
        interner,
        alliances,
        houses,
        ares_tunnels,
        terrain_objects,
        terrain,
        binary_frame,
        lifecycle_test_events,
        target_sid,
        filtered,
        RadioMessage::Hello,
        RadioPayload::default(),
        rules,
    );
    if response != RadioResponse::Roger {
        return RadioResponse::Negatory;
    }
    if let Some(sender) = substrate.entities.get_mut(sender_sid) {
        let note = sender.note_names();
        sender.seldom.radio_contacts.fill(slot, target_sid, note);
    }
    RadioResponse::Roger
}

fn transmit_over_out(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &Houses,
    ares_tunnels: &AresTunnels,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sender_sid: u64,
    target_sid: u64,
    filtered: Option<u64>,
    rules: &RuleSet,
) -> RadioResponse {
    if let Some(sender) = substrate.entities.get_mut(sender_sid) {
        while sender.seldom.radio_contacts.remove(target_sid).is_some() {}
    }

    #[cfg(any(test, feature = "test-support"))]
    record_test_event(RadioTestEvent::SenderBreakCleared {
        sender_sid,
        target_sid,
    });
    #[cfg(any(test, feature = "test-support"))]
    trace_lifecycle_for_test(
        lifecycle_test_events,
        LifecycleTestEvent::BreakSenderCleared { target: target_sid },
    );

    receive::receive_object_message(
        substrate,
        interner,
        alliances,
        houses,
        ares_tunnels,
        terrain_objects,
        terrain,
        binary_frame,
        lifecycle_test_events,
        target_sid,
        filtered,
        RadioMessage::Break,
        RadioPayload::default(),
        rules,
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum RadioMessage {
    Hello = 0x02,
    Break = 0x03,

    HoldStill = 0x07,

    RequestClearance = 0x08,

    TetherBack = 0x09,
    DockApproach = 0x0B,
    DockArrived = 0x0C,

    AnimStop = 0x0D,
    CanDock = 0x0E,
    CanEnter = 0x0F,
    IsUnitLinked = 0x11,

    MoveToCell = 0x12,

    NeedToMove = 0x13,
    DockNow = 0x15,

    PrepareToDock = 0x16,

    RunAway = 0x17,

    Tether = 0x18,

    Untether = 0x19,
    SecondaryLockSet = 0x1A,
    SecondaryLockClear = 0x1B,
    RepairTick = 0x1C,

    QueryReloaded = 0x1D,
    DeploySetNav = 0x1E,

    Reload = 0x1F,
    IsRepairing = 0x22,
    IsOccupied = 0x23,

    WantRide = 0x24,
}

impl RadioMessage {

    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn code(self) -> u8 {
        self as u8
    }

    pub(crate) fn is_object_message(self) -> bool {
        matches!(
            self,
            Self::Hello
                | Self::Break
                | Self::RequestClearance
                | Self::TetherBack
                | Self::DockApproach
                | Self::AnimStop
                | Self::CanEnter
                | Self::IsUnitLinked
                | Self::NeedToMove
                | Self::Tether
                | Self::Untether
                | Self::SecondaryLockSet
                | Self::SecondaryLockClear
                | Self::QueryReloaded
                | Self::DeploySetNav
                | Self::Reload
                | Self::IsRepairing
                | Self::IsOccupied
                | Self::WantRide
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum RadioResponse {
    None = 0,
    Roger = 1,
    Negatory = 0x0A,

    Docking = 0x0E,

    AlreadyThere = 0x14,
    Queued = 0x17,
    InsufficientFunds = 0x20,
    RepairComplete = 0x21,

    Code5 = 5,
}

impl RadioResponse {

    #[inline]
    pub fn code(self) -> u8 {
        self as u8
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RadioPayload {

    pub target: Option<crate::sim::components::NavTargetRef>,

    ignore_dock_capacity: bool,
}

impl RadioPayload {
    pub(crate) fn docking_query(wide: bool) -> Self {
        Self {
            ignore_dock_capacity: wide,
            ..Self::default()
        }
    }
}

#[test]
fn message_codes_match_wire_opcodes() {
    assert_eq!(RadioMessage::Hello.code(), 0x02);
    assert_eq!(RadioMessage::Break.code(), 0x03);
    assert_eq!(RadioMessage::TetherBack.code(), 0x09);
    assert_eq!(RadioMessage::CanDock.code(), 0x0E);
    assert_eq!(RadioMessage::DockNow.code(), 0x15);
    assert_eq!(RadioMessage::IsOccupied.code(), 0x23);
}

#[test]
fn response_codes_match_wire_opcodes() {
    assert_eq!(RadioResponse::None.code(), 0);
    assert_eq!(RadioResponse::Roger.code(), 1);
    assert_eq!(RadioResponse::Code5.code(), 5);
    assert_eq!(RadioResponse::Negatory.code(), 0x0A);
    assert_eq!(RadioResponse::AlreadyThere.code(), 0x14);
    assert_eq!(RadioResponse::Queued.code(), 0x17);
    assert_eq!(RadioResponse::InsufficientFunds.code(), 0x20);
    assert_eq!(RadioResponse::RepairComplete.code(), 0x21);
}

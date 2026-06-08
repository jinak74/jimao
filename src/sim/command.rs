use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::sim::intern::InternedId;
use crate::sim::production::ProductionCategory;
use crate::util::read_helpers::array_at;

pub const COMMAND_RECORD_LEN: usize = 0x6f;

pub const COMMAND_RECORD_PAYLOAD_LEN: usize = COMMAND_RECORD_LEN - COMMAND_RECORD_PAYLOAD_OFFSET;

const COMMAND_RECORD_OPCODE_OFFSET: usize = 0;
const COMMAND_RECORD_FLAGS_OFFSET: usize = 1;
const COMMAND_RECORD_HOUSE_OFFSET: usize = 2;
const COMMAND_RECORD_FRAME_OFFSET: usize = 3;
const COMMAND_RECORD_PAYLOAD_OFFSET: usize = 7;
const COMMAND_RECORD_PROCESSED_FLAG: u8 = 0x01;

pub const SELL_WALL_AT_CELL_OPCODE: u8 = 0x17;

pub const EXIT_OPCODE: u8 = 0x13;

pub const DESTRUCT_OPCODE: u8 = 0x08;

pub const REMOVE_PLAYER_OPCODE: u8 = 0x23;

pub const ALLY_OPCODE: u8 = 0x03;

pub const CHEER_OPCODE: u8 = 0x2d;

pub const MEGAMISSION_OPCODE: u8 = 0x04;

pub const MEGAMISSION_STAGE_CAPACITY: usize = 0x100;

pub(crate) fn stage_megamission<T: Clone>(
    stage: &mut Vec<T>,
    command: &T,
    capacity: usize,
) -> bool {
    if stage.len() >= capacity {
        return false;
    }
    stage.push(command.clone());
    true
}

pub const SCATTER_OPCODE: u8 = 0x07;

pub const DETONATE_OPCODE: u8 = 0x0a;

pub const IDLE_OPCODE: u8 = 0x06;

pub const DEPLOY_OPCODE: u8 = 0x09;

pub const ARCHIVE_OPCODE: u8 = 0x1e;

pub const REPAIR_OPCODE: u8 = 0x15;
pub const PLACE_OPCODE: u8 = 0x0b;
pub const PRODUCE_OPCODE: u8 = 0x0e;
pub const SUSPEND_OPCODE: u8 = 0x0f;
pub const ABANDON_OPCODE: u8 = 0x10;
pub const ABANDON_ALL_OPCODE: u8 = 0x2e;

pub const GAME_SPEED_OPCODE: u8 = 0x0d;
pub const OPTIONS_OPCODE: u8 = 0x0c;
pub const LATENCY_FUDGE_OPCODE: u8 = 0x24;

pub const TIMING_OPCODE: u8 = 0x20;

pub const PROCESS_TIME_OPCODE: u8 = 0x21;

pub const EMPTY_OPCODE: u8 = 0x00;
pub const FRAME_SYNC_OPCODE: u8 = 0x19;
pub const MESSAGE_OPCODE: u8 = 0x1a;
pub const RESPONSE_TIME_OPCODE: u8 = 0x1b;
pub const ADD_PLAYER_OPCODE: u8 = 0x1f;
pub const PAGE_USER_OPCODE: u8 = 0x22;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimingRecord {
    pub house_id: i8,
    pub frame: i32,
    pub frames_per_second: u16,
    pub max_ahead: u16,
    pub frame_send_rate: std::num::NonZeroU8,
}

impl TimingRecord {
    pub fn encode(self) -> Result<CommandRecord, CommandRecordError> {
        let mut payload = [0; 5];
        payload[..2].copy_from_slice(&self.frames_per_second.to_le_bytes());
        payload[2..4].copy_from_slice(&self.max_ahead.to_le_bytes());
        payload[4] = self.frame_send_rate.get();
        CommandRecord::encode(
            TIMING_OPCODE,
            i32::from(self.house_id),
            self.frame,
            &payload,
        )
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        (record.opcode() == TIMING_OPCODE).then_some(())?;
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            frames_per_second: u16::from_le_bytes(record.payload()[..2].try_into().ok()?),
            max_ahead: u16::from_le_bytes(record.payload()[2..4].try_into().ok()?),
            frame_send_rate: std::num::NonZeroU8::new(record.payload()[4])?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessTimeRecord {
    pub house_id: i8,
    pub frame: i32,
    pub milliseconds: u16,
}

impl ProcessTimeRecord {
    pub fn encode(self) -> Result<CommandRecord, CommandRecordError> {
        CommandRecord::encode(
            PROCESS_TIME_OPCODE,
            i32::from(self.house_id),
            self.frame,
            &self.milliseconds.to_le_bytes(),
        )
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        (record.opcode() == PROCESS_TIME_OPCODE).then_some(())?;
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            milliseconds: u16::from_le_bytes(record.payload()[..2].try_into().ok()?),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GameSpeedRecord {
    pub house_id: i8,
    pub frame: i32,
    pub speed: i32,
}

impl GameSpeedRecord {
    pub fn encode(self) -> Result<CommandRecord, CommandRecordError> {
        let mut payload = [0u8; 4];
        payload.copy_from_slice(&self.speed.to_le_bytes());
        CommandRecord::encode(
            GAME_SPEED_OPCODE,
            i32::from(self.house_id),
            self.frame,
            &payload,
        )
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        if record.opcode() != GAME_SPEED_OPCODE {
            return None;
        }
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            speed: i32::from_le_bytes(record.payload()[..4].try_into().ok()?),
        })
    }
}

pub const BUILDING_ON_LINE_OPCODE: u8 = 0x01;
pub const BUILDING_OFF_LINE_OPCODE: u8 = 0x02;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuildingOnLineRecord {
    pub house_id: i8,
    pub frame: i32,
    pub entity_id: i32,

    pub on: bool,
}

impl BuildingOnLineRecord {
    pub fn encode(self) -> Result<CommandRecord, CommandRecordError> {
        let opcode = if self.on {
            BUILDING_ON_LINE_OPCODE
        } else {
            BUILDING_OFF_LINE_OPCODE
        };
        let mut payload = [0u8; 5];
        let (value, kind) = MegaMissionTarget::Object { id: self.entity_id }
            .token()
            .expect("an Object token encodes a 0x34 Abstract");
        payload[..4].copy_from_slice(&value.to_le_bytes());
        payload[4] = kind;
        CommandRecord::encode(opcode, i32::from(self.house_id), self.frame, &payload)
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        let on = match record.opcode() {
            BUILDING_ON_LINE_OPCODE => true,
            BUILDING_OFF_LINE_OPCODE => false,
            _ => return None,
        };
        let value = i32::from_le_bytes(record.payload()[..4].try_into().ok()?);
        let MegaMissionTarget::Object { id } =
            MegaMissionTarget::from_token(value, record.payload()[4])?
        else {
            return None;
        };
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            entity_id: id,
            on,
        })
    }
}

pub(crate) const MEGAMISSION_SOURCE_VALUE_OFFSET: usize = 0;
pub(crate) const MEGAMISSION_SOURCE_KIND_OFFSET: usize = 4;
pub(crate) const MEGAMISSION_ACTION_OFFSET: usize = 5;
pub(crate) const MEGAMISSION_SECONDARY_VALUE_OFFSET: usize = 7;
pub(crate) const MEGAMISSION_SECONDARY_KIND_OFFSET: usize = 11;
pub(crate) const MEGAMISSION_DESTINATION_VALUE_OFFSET: usize = 12;
pub(crate) const MEGAMISSION_DESTINATION_KIND_OFFSET: usize = 16;
pub(crate) const MEGAMISSION_AUXILIARY_VALUE_OFFSET: usize = 17;
pub(crate) const MEGAMISSION_AUXILIARY_KIND_OFFSET: usize = 21;

pub(crate) const MEGAMISSION_PLANNING_OFFSET: usize = 22;
pub(crate) const MEGAMISSION_OWNED_PAYLOAD_LEN: usize = 23;

pub(crate) const ABSTRACT_OBJECT_TARGET_KIND: u8 = 0x34;
pub(crate) const CELL_TARGET_KIND: u8 = 0x0b;
pub(crate) const NULL_TARGET_KIND: u8 = 0;
const MOVE_ACTION: u8 = 2;
const AREA_GUARD_ACTION: u8 = 11;
const CELL_TOKEN_ROW_STRIDE: i32 = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum CommandRecordError {
    #[error("command record must be exactly {expected} bytes, got {actual}")]
    InvalidLength { expected: usize, actual: usize },
    #[error("command payload can contain at most {max} bytes, got {actual}")]
    PayloadTooLong { max: usize, actual: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("cell ({x}, {y}) is not exactly decodable from its native target token")]
pub struct MegaMissionCellTokenError {
    pub x: i16,
    pub y: i16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandRecord {
    bytes: [u8; COMMAND_RECORD_LEN],
}

impl Serialize for CommandRecord {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        use serde::ser::SerializeTuple;

        let mut record = serializer.serialize_tuple(COMMAND_RECORD_LEN)?;
        for byte in &self.bytes {
            record.serialize_element(byte)?;
        }
        record.end()
    }
}

impl<'de> Deserialize<'de> for CommandRecord {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct CommandRecordVisitor;

        impl<'de> serde::de::Visitor<'de> for CommandRecordVisitor {
            type Value = CommandRecord;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(
                    formatter,
                    "an exact {COMMAND_RECORD_LEN}-byte command record"
                )
            }

            fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
            where
                A: serde::de::SeqAccess<'de>,
            {
                let mut bytes = [0; COMMAND_RECORD_LEN];
                for (index, byte) in bytes.iter_mut().enumerate() {
                    *byte = sequence
                        .next_element()?
                        .ok_or_else(|| serde::de::Error::invalid_length(index, &self))?;
                }
                Ok(CommandRecord { bytes })
            }
        }

        deserializer.deserialize_tuple(COMMAND_RECORD_LEN, CommandRecordVisitor)
    }
}

impl CommandRecord {

    pub fn encode(
        opcode: u8,
        house_id: i32,
        frame_stamp: i32,
        payload: &[u8],
    ) -> Result<Self, CommandRecordError> {
        if payload.len() > COMMAND_RECORD_PAYLOAD_LEN {
            return Err(CommandRecordError::PayloadTooLong {
                max: COMMAND_RECORD_PAYLOAD_LEN,
                actual: payload.len(),
            });
        }

        let mut record = Self {
            bytes: [0; COMMAND_RECORD_LEN],
        };
        record.set_issue_header(opcode, house_id, frame_stamp);
        if house_id >= 0 {
            record.payload_mut()[..payload.len()].copy_from_slice(payload);
        }
        Ok(record)
    }

    pub fn decode_exact(bytes: &[u8]) -> Result<Self, CommandRecordError> {
        let bytes = <[u8; COMMAND_RECORD_LEN]>::try_from(bytes).map_err(|_| {
            CommandRecordError::InvalidLength {
                expected: COMMAND_RECORD_LEN,
                actual: bytes.len(),
            }
        })?;
        Ok(Self { bytes })
    }

    pub fn admit_exact(bytes: &[u8]) -> Result<Self, CommandRecordError> {
        let mut record = Self::decode_exact(bytes)?;
        record.clear_processed();
        Ok(record)
    }

    #[inline]
    pub fn opcode(&self) -> u8 {
        self.bytes[COMMAND_RECORD_OPCODE_OFFSET]
    }

    #[inline]
    pub fn flags(&self) -> u8 {
        self.bytes[COMMAND_RECORD_FLAGS_OFFSET]
    }

    #[inline]
    pub fn house_id(&self) -> i8 {
        self.bytes[COMMAND_RECORD_HOUSE_OFFSET] as i8
    }

    #[inline]
    pub fn frame_stamp(&self) -> i32 {
        i32::from_le_bytes(array_at::<COMMAND_RECORD_FRAME_OFFSET, 4, _>(&self.bytes))
    }

    #[inline]
    pub fn payload(&self) -> &[u8] {
        &self.bytes[COMMAND_RECORD_PAYLOAD_OFFSET..]
    }

    #[inline]
    pub fn payload_field<const AT: usize, const N: usize>(&self) -> [u8; N] {
        const {
            assert!(
                AT + N <= COMMAND_RECORD_PAYLOAD_LEN,
                "a field past the payload"
            )
        };
        std::array::from_fn(|index| self.bytes[COMMAND_RECORD_PAYLOAD_OFFSET + AT + index])
    }

    #[inline]
    pub fn payload_mut(&mut self) -> &mut [u8] {
        &mut self.bytes[COMMAND_RECORD_PAYLOAD_OFFSET..]
    }

    #[inline]
    pub fn as_bytes(&self) -> &[u8; COMMAND_RECORD_LEN] {
        &self.bytes
    }

    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn into_bytes(self) -> [u8; COMMAND_RECORD_LEN] {
        self.bytes
    }

    pub fn set_issue_header(&mut self, opcode: u8, house_id: i32, frame_stamp: i32) {
        if house_id < 0 {
            self.bytes[COMMAND_RECORD_OPCODE_OFFSET] = 0;
            self.bytes[COMMAND_RECORD_HOUSE_OFFSET] = u8::MAX;
        } else {
            self.bytes[COMMAND_RECORD_OPCODE_OFFSET] = opcode;
            self.bytes[COMMAND_RECORD_HOUSE_OFFSET] = house_id as u8;
        }
        self.set_frame_stamp(frame_stamp);
    }

    #[inline]
    pub fn set_frame_stamp(&mut self, frame_stamp: i32) {
        self.bytes[COMMAND_RECORD_FRAME_OFFSET..COMMAND_RECORD_PAYLOAD_OFFSET]
            .copy_from_slice(&frame_stamp.to_le_bytes());
    }

    #[inline]
    pub fn set_house_id(&mut self, house_id: i8) {
        self.bytes[COMMAND_RECORD_HOUSE_OFFSET] = house_id as u8;
    }

    #[inline]
    pub fn is_processed(&self) -> bool {
        self.flags() & COMMAND_RECORD_PROCESSED_FLAG != 0
    }

    #[inline]
    pub fn mark_processed(&mut self) {
        self.bytes[COMMAND_RECORD_FLAGS_OFFSET] |= COMMAND_RECORD_PROCESSED_FLAG;
    }

    #[inline]
    pub fn clear_processed(&mut self) {
        self.bytes[COMMAND_RECORD_FLAGS_OFFSET] &= !COMMAND_RECORD_PROCESSED_FLAG;
    }

    fn write_object_target(&mut self, opcode: u8, house_id: i8, frame: i32, entity_id: i32) {
        self.set_issue_header(opcode, i32::from(house_id), frame);
        if house_id < 0 {
            return;
        }
        let (value, kind) = MegaMissionTarget::Object { id: entity_id }
            .token()
            .expect("an Abstract token has no Cell conversion");
        self.payload_mut()[..4].copy_from_slice(&value.to_le_bytes());
        self.payload_mut()[4] = kind;
    }

    fn object_target_id(&self) -> Option<i32> {
        let value = i32::from_le_bytes(self.payload()[..4].try_into().ok()?);
        match MegaMissionTarget::from_token(value, self.payload()[4])? {
            MegaMissionTarget::Object { id } => Some(id),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectAction {
    Sell,
    Primary,
    EjectBunker,
}

pub const JIM_EJECT_BUNKER_OPCODE: u8 = 0x31;
pub const JIM_PAID_SUPER_OPCODE: u8 = 0x30;
pub const JIM_CYCLE_PRODUCER_OPCODE: u8 = 0x32;
pub const JIM_PAID_SUPER_PAYLOAD_LEN: u8 = 21;
pub const TARGET_HOUSE_OPCODE: u8 = 0x33;
pub const TARGET_HOUSE_PAYLOAD_LEN: u8 = 2 + JIM_PAID_SUPER_PAYLOAD_LEN;

pub const JIM_CYCLE_PRODUCER_PAYLOAD_LEN: u8 = 1;




const NATIVE_EVENT_BODY_LENGTHS: [u8; 47] = [
    0, 5, 5, 4, 23, 24, 5, 5, 0, 5, 5, 16, 0, 4, 12, 12, 12, 5, 8, 0, 16, 5, 5, 4, 4, 0, 0, 1, 7,
    0, 10, 4, 5, 2, 0, 4, 4, 104, 64, 0, 4, 5, 10, 0, 5, 4, 12,
];

pub(crate) fn event_body_len(opcode: u8) -> Option<u8> {
    match opcode {
        JIM_PAID_SUPER_OPCODE => Some(JIM_PAID_SUPER_PAYLOAD_LEN),

        JIM_EJECT_BUNKER_OPCODE => event_body_len(ObjectAction::Sell.opcode()),
        JIM_CYCLE_PRODUCER_OPCODE => Some(JIM_CYCLE_PRODUCER_PAYLOAD_LEN),
        TARGET_HOUSE_OPCODE => Some(TARGET_HOUSE_PAYLOAD_LEN),

        ARES_TRENCH_REDIRECT_OPCODE => Some(ARES_TRENCH_REDIRECT_PAYLOAD_LEN),
        _ => NATIVE_EVENT_BODY_LENGTHS.get(usize::from(opcode)).copied(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetHouseRecord {
    pub target_house: u8,
    pub command: CommandRecord,
}

impl TargetHouseRecord {

    fn inner_payload_len(opcode: u8) -> Option<usize> {
        matches!(
            opcode,
            PRODUCE_OPCODE
                | SUSPEND_OPCODE
                | ABANDON_OPCODE
                | ABANDON_ALL_OPCODE
                | PLACE_OPCODE
                | SpecialPlaceRecord::OPCODE
                | JIM_PAID_SUPER_OPCODE
                | JIM_CYCLE_PRODUCER_OPCODE
        )
        .then(|| event_body_len(opcode))
        .flatten()
        .map(usize::from)
    }

    pub fn encode(target_house: u8, command: &CommandRecord) -> Option<CommandRecord> {
        if command.house_id() < 0 {
            return None;
        }
        let length = Self::inner_payload_len(command.opcode())?;
        let mut payload = [0; TARGET_HOUSE_PAYLOAD_LEN as usize];
        payload[0] = target_house;
        payload[1] = command.opcode();
        payload[2..2 + length].copy_from_slice(&command.payload()[..length]);
        CommandRecord::encode(
            TARGET_HOUSE_OPCODE,
            i32::from(command.house_id()),
            command.frame_stamp(),
            &payload,
        )
        .ok()
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        if record.opcode() != TARGET_HOUSE_OPCODE || record.house_id() < 0 {
            return None;
        }

        let payload = &record.payload()[..usize::from(TARGET_HOUSE_PAYLOAD_LEN)];
        let opcode = payload[1];
        let length = Self::inner_payload_len(opcode)?;
        if payload[2 + length..].iter().any(|&byte| byte != 0) {
            return None;
        }
        let command = CommandRecord::encode(
            opcode,
            i32::from(record.house_id()),
            record.frame_stamp(),
            &payload[2..2 + length],
        )
        .ok()?;
        Some(Self {
            target_house: payload[0],
            command,
        })
    }
}

impl ObjectAction {
    pub const fn opcode(self) -> u8 {
        match self {
            Self::Sell => 0x16,
            Self::Primary => 0x11,
            Self::EjectBunker => JIM_EJECT_BUNKER_OPCODE,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObjectActionRecord {
    pub house_id: i8,
    pub frame: i32,
    pub entity_id: i32,
    pub action: ObjectAction,
}

impl ObjectActionRecord {
    pub fn write_into(self, record: &mut CommandRecord) {
        record.write_object_target(
            self.action.opcode(),
            self.house_id,
            self.frame,
            self.entity_id,
        );
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        let action = match record.opcode() {
            0x16 => ObjectAction::Sell,
            0x11 => ObjectAction::Primary,
            JIM_EJECT_BUNKER_OPCODE => ObjectAction::EjectBunker,
            _ => return None,
        };
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            entity_id: record.object_target_id()?,
            action,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpecialPlaceRecord {
    pub house_id: i8,
    pub frame: i32,
    pub type_index: i32,
    pub cell: (i16, i16),
}
impl SpecialPlaceRecord {
    pub const OPCODE: u8 = 0x12;
    pub fn encode(self) -> Result<CommandRecord, CommandRecordError> {
        let mut payload = [0; 8];
        payload[..4].copy_from_slice(&self.type_index.to_le_bytes());
        payload[4..6].copy_from_slice(&self.cell.0.to_le_bytes());
        payload[6..8].copy_from_slice(&self.cell.1.to_le_bytes());
        CommandRecord::encode(Self::OPCODE, i32::from(self.house_id), self.frame, &payload)
    }
    pub fn decode(record: &CommandRecord) -> Option<Self> {
        (record.opcode() == Self::OPCODE).then(|| Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            type_index: i32::from_le_bytes(record.payload_field::<0, 4>()),
            cell: (
                i16::from_le_bytes(record.payload_field::<4, 2>()),
                i16::from_le_bytes(record.payload_field::<6, 2>()),
            ),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaidSuperAction {
    Begin,
    Complete,
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaidSuperRecord {
    pub house_id: i8,
    pub frame: i32,
    pub action: PaidSuperAction,
    pub source: i32,
    pub destination: i32,
    pub sequence: u64,
    pub cell: (i16, i16),
}
impl PaidSuperRecord {
    fn canonical(self) -> bool {
        self.house_id >= 0
            && self.source >= 0
            && self.destination >= 0
            && self.source != self.destination
            && self.sequence != 0
            && if self.action == PaidSuperAction::Cancel {
                self.cell == (0, 0)
            } else {
                (0..crate::map::cell_index::MAX_CELL_SIDE as i16).contains(&self.cell.0)
                    && (0..crate::map::cell_index::MAX_CELL_SIDE as i16).contains(&self.cell.1)
            }
    }
    pub fn encode(self) -> Option<CommandRecord> {
        if !self.canonical() {
            return None;
        }
        let mut payload = [0; JIM_PAID_SUPER_PAYLOAD_LEN as usize];
        payload[0] = match self.action {
            PaidSuperAction::Begin => 0,
            PaidSuperAction::Complete => 1,
            PaidSuperAction::Cancel => 2,
        };
        payload[1..5].copy_from_slice(&self.source.to_le_bytes());
        payload[5..9].copy_from_slice(&self.destination.to_le_bytes());
        payload[9..17].copy_from_slice(&self.sequence.to_le_bytes());
        payload[17..19].copy_from_slice(&self.cell.0.to_le_bytes());
        payload[19..21].copy_from_slice(&self.cell.1.to_le_bytes());
        CommandRecord::encode(
            JIM_PAID_SUPER_OPCODE,
            i32::from(self.house_id),
            self.frame,
            &payload,
        )
        .ok()
    }
    pub fn decode(record: &CommandRecord) -> Option<Self> {
        if record.opcode() != JIM_PAID_SUPER_OPCODE {
            return None;
        }
        let payload = record.payload();
        let value = Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            action: match payload[0] {
                0 => PaidSuperAction::Begin,
                1 => PaidSuperAction::Complete,
                2 => PaidSuperAction::Cancel,
                _ => return None,
            },
            source: i32::from_le_bytes(payload[1..5].try_into().ok()?),
            destination: i32::from_le_bytes(payload[5..9].try_into().ok()?),
            sequence: u64::from_le_bytes(payload[9..17].try_into().ok()?),
            cell: (
                i16::from_le_bytes(payload[17..19].try_into().ok()?),
                i16::from_le_bytes(payload[19..21].try_into().ok()?),
            ),
        };
        value.canonical().then_some(value)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CycleProducerRecord {
    pub house_id: i8,
    pub frame: i32,
    pub category: ProductionCategory,
}
impl CycleProducerRecord {
    pub fn encode(self) -> Result<CommandRecord, CommandRecordError> {
        let category = match self.category {
            ProductionCategory::Building => 0,
            ProductionCategory::Defense => 1,
            ProductionCategory::Infantry => 2,
            ProductionCategory::Vehicle => 3,
            ProductionCategory::Aircraft => 4,
            ProductionCategory::Ship => 5,
        };
        CommandRecord::encode(
            JIM_CYCLE_PRODUCER_OPCODE,
            i32::from(self.house_id),
            self.frame,
            &[category],
        )
    }
    pub fn decode(record: &CommandRecord) -> Option<Self> {
        if record.opcode() != JIM_CYCLE_PRODUCER_OPCODE {
            return None;
        }
        let category = match record.payload()[0] {
            0 => ProductionCategory::Building,
            1 => ProductionCategory::Defense,
            2 => ProductionCategory::Infantry,
            3 => ProductionCategory::Vehicle,
            4 => ProductionCategory::Aircraft,
            5 => ProductionCategory::Ship,
            _ => return None,
        };
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            category,
        })
    }
}

pub const ARES_TRENCH_REDIRECT_OPCODE: u8 = 0x60;

pub const ARES_TRENCH_REDIRECT_PAYLOAD_LEN: u8 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AresTrenchRedirectRecord {
    pub house_id: i8,
    pub frame: i32,
    pub target: MegaMissionTarget,
    pub source: MegaMissionTarget,
}

impl AresTrenchRedirectRecord {

    pub fn encode_cell(
        house_id: i8,
        frame: i32,
        (x, y): (i16, i16),
        source_id: i32,
    ) -> Result<CommandRecord, CommandRecordError> {
        let value = i32::from(x) + i32::from(y) * CELL_TOKEN_ROW_STRIDE;
        let kind = if value != 0 { CELL_TARGET_KIND } else { 0 };
        let mut payload = [0u8; ARES_TRENCH_REDIRECT_PAYLOAD_LEN as usize];
        payload[..4].copy_from_slice(&value.to_le_bytes());
        payload[4] = kind;
        payload[5..9].copy_from_slice(&source_id.to_le_bytes());
        payload[9] = ABSTRACT_OBJECT_TARGET_KIND;
        CommandRecord::encode(
            ARES_TRENCH_REDIRECT_OPCODE,
            i32::from(house_id),
            frame,
            &payload,
        )
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        if record.opcode() != ARES_TRENCH_REDIRECT_OPCODE {
            return None;
        }
        let payload = record.payload();
        let token = |at: usize| {
            let value = i32::from_le_bytes(payload[at..at + 4].try_into().ok()?);
            Some(
                MegaMissionTarget::from_token(value, payload[at + 4])
                    .unwrap_or(MegaMissionTarget::Null),
            )
        };
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            target: token(0)?,
            source: token(5)?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SellWallAtCellRecord {
    pub house_id: i8,
    pub frame: u32,
    pub x: i16,
    pub y: i16,
}

impl SellWallAtCellRecord {
    pub fn encode(self) -> Result<CommandRecord, CommandRecordError> {
        let mut payload = [0u8; 4];
        payload[..2].copy_from_slice(&self.x.to_le_bytes());
        payload[2..].copy_from_slice(&self.y.to_le_bytes());
        CommandRecord::encode(
            SELL_WALL_AT_CELL_OPCODE,
            i32::from(self.house_id),
            self.frame as i32,
            &payload,
        )
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        if record.opcode() != SELL_WALL_AT_CELL_OPCODE {
            return None;
        }
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp() as u32,
            x: i16::from_le_bytes(record.payload()[..2].try_into().ok()?),
            y: i16::from_le_bytes(record.payload()[2..4].try_into().ok()?),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExitRecord {
    pub house_id: i8,
    pub frame: u32,
}

impl ExitRecord {
    pub fn encode(self) -> Result<CommandRecord, CommandRecordError> {
        CommandRecord::encode(
            EXIT_OPCODE,
            i32::from(self.house_id),
            self.frame as i32,
            &[],
        )
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        (record.opcode() == EXIT_OPCODE).then(|| Self {
            house_id: record.house_id(),
            frame: record.frame_stamp() as u32,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScatterRecord {
    pub house_id: i8,
    pub frame: i32,
    pub entity_id: i32,
}

impl ScatterRecord {
    pub fn write_into(self, record: &mut CommandRecord) {
        record.write_object_target(SCATTER_OPCODE, self.house_id, self.frame, self.entity_id);
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        if record.opcode() != SCATTER_OPCODE {
            return None;
        }
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            entity_id: record.object_target_id()?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DetonateRecord {
    pub house_id: i8,
    pub frame: i32,
    pub entity_id: i32,
}

impl DetonateRecord {
    pub fn write_into(self, record: &mut CommandRecord) {
        record.write_object_target(DETONATE_OPCODE, self.house_id, self.frame, self.entity_id);
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        if record.opcode() != DETONATE_OPCODE {
            return None;
        }
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            entity_id: record.object_target_id()?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StopRecord {
    pub house_id: i8,
    pub frame: i32,
    pub entity_id: i32,
}

impl StopRecord {
    pub fn write_into(self, record: &mut CommandRecord) {
        record.write_object_target(IDLE_OPCODE, self.house_id, self.frame, self.entity_id);
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        if record.opcode() != IDLE_OPCODE {
            return None;
        }
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            entity_id: record.object_target_id()?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeployRecord {
    pub house_id: i8,
    pub frame: i32,
    pub entity_id: i32,
}

impl DeployRecord {
    pub fn write_into(self, record: &mut CommandRecord) {
        record.write_object_target(DEPLOY_OPCODE, self.house_id, self.frame, self.entity_id);
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        (record.opcode() == DEPLOY_OPCODE).then_some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            entity_id: record.object_target_id()?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RepairRecord {
    pub house_id: i8,
    pub frame: i32,
    pub entity_id: i32,
}

impl RepairRecord {
    pub fn write_into(self, record: &mut CommandRecord) {
        record.write_object_target(REPAIR_OPCODE, self.house_id, self.frame, self.entity_id);
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        (record.opcode() == REPAIR_OPCODE).then_some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            entity_id: record.object_target_id()?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArchiveRecord {
    pub house_id: i8,
    pub frame: i32,
    pub entity_id: i32,
    pub target: MegaMissionTarget,
}

impl ArchiveRecord {
    pub fn write_into(self, record: &mut CommandRecord) -> Result<(), MegaMissionCellTokenError> {

        record.write_object_target(ARCHIVE_OPCODE, self.house_id, self.frame, self.entity_id);
        if self.house_id >= 0 {
            let (value, kind) = self.target.token()?;
            record.payload_mut()[5..9].copy_from_slice(&value.to_le_bytes());
            record.payload_mut()[9] = kind;
        }
        Ok(())
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        if record.opcode() != ARCHIVE_OPCODE {
            return None;
        }
        let value = i32::from_le_bytes(record.payload()[5..9].try_into().ok()?);

        let target = match record.payload()[9] {
            CELL_TARGET_KIND | ABSTRACT_OBJECT_TARGET_KIND => {
                MegaMissionTarget::from_token(value, record.payload()[9])?
            }
            _ => MegaMissionTarget::Null,
        };
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            entity_id: record.object_target_id()?,
            target,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProductionEvent {
    Produce,
    Suspend,
    Abandon,
    AbandonAll,
}

impl ProductionEvent {
    pub const fn opcode(self) -> u8 {
        match self {
            Self::Produce => PRODUCE_OPCODE,
            Self::Suspend => SUSPEND_OPCODE,
            Self::Abandon => ABANDON_OPCODE,
            Self::AbandonAll => ABANDON_ALL_OPCODE,
        }
    }

    fn from_opcode(opcode: u8) -> Option<Self> {
        match opcode {
            PRODUCE_OPCODE => Some(Self::Produce),
            SUSPEND_OPCODE => Some(Self::Suspend),
            ABANDON_OPCODE => Some(Self::Abandon),
            ABANDON_ALL_OPCODE => Some(Self::AbandonAll),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProductionRecord {
    pub house_id: i8,
    pub frame: i32,
    pub event: ProductionEvent,
    pub rtti: i32,
    pub type_index: i32,
    pub naval: u32,
}

impl ProductionRecord {
    pub fn write_into(self, record: &mut CommandRecord) {
        record.set_issue_header(self.event.opcode(), i32::from(self.house_id), self.frame);
        if self.house_id >= 0 {
            write_production_fields(record, self.rtti, self.type_index, self.naval);
        }
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        let event = ProductionEvent::from_opcode(record.opcode())?;
        let (rtti, type_index, naval) = read_production_fields(record);
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            event,
            rtti,
            type_index,
            naval,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaceRecord {
    pub house_id: i8,
    pub frame: i32,
    pub rtti: i32,
    pub type_index: i32,
    pub naval: u32,
    pub x: i16,
    pub y: i16,
}

impl PlaceRecord {
    pub fn write_into(self, record: &mut CommandRecord) {
        record.set_issue_header(PLACE_OPCODE, i32::from(self.house_id), self.frame);
        if self.house_id >= 0 {
            write_production_fields(record, self.rtti, self.type_index, self.naval);
            record.payload_mut()[12..14].copy_from_slice(&self.x.to_le_bytes());
            record.payload_mut()[14..16].copy_from_slice(&self.y.to_le_bytes());
        }
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        if record.opcode() != PLACE_OPCODE {
            return None;
        }
        let (rtti, type_index, naval) = read_production_fields(record);
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            rtti,
            type_index,
            naval,
            x: i16::from_le_bytes(record.payload()[12..14].try_into().ok()?),
            y: i16::from_le_bytes(record.payload()[14..16].try_into().ok()?),
        })
    }
}

fn write_production_fields(record: &mut CommandRecord, rtti: i32, index: i32, naval: u32) {
    let payload = record.payload_mut();
    payload[..4].copy_from_slice(&rtti.to_le_bytes());
    payload[4..8].copy_from_slice(&index.to_le_bytes());
    payload[8..12].copy_from_slice(&naval.to_le_bytes());
}

fn read_production_fields(record: &CommandRecord) -> (i32, i32, u32) {
    (
        i32::from_le_bytes(record.payload_field::<0, 4>()),
        i32::from_le_bytes(record.payload_field::<4, 4>()),
        u32::from_le_bytes(record.payload_field::<8, 4>()),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MegaMissionOrder {
    Attack {
        target: MegaMissionTarget,
    },
    AttackMove {
        target: MegaMissionTarget,
        destination: MegaMissionTarget,
    },
    Move {
        target_x: i16,
        target_y: i16,
    },

    MoveToObject {
        id: i32,
    },
    AreaGuard {
        post: MegaMissionTarget,
    },

    Mission {
        mission: crate::sim::mission::MissionType,
        target: MegaMissionTarget,
        destination: MegaMissionTarget,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MegaMissionTarget {
    Null,
    Cell { x: i16, y: i16 },
    Object { id: i32 },
}

impl MegaMissionTarget {
    pub(crate) fn token(self) -> Result<(i32, u8), MegaMissionCellTokenError> {
        match self {
            Self::Null => Ok((0, NULL_TARGET_KIND)),
            Self::Cell { x, y } => Ok((encode_megamission_cell_token(x, y)?, CELL_TARGET_KIND)),
            Self::Object { id } => Ok((id, ABSTRACT_OBJECT_TARGET_KIND)),
        }
    }

    pub(crate) fn from_token(value: i32, kind: u8) -> Option<Self> {
        match kind {
            NULL_TARGET_KIND if value == 0 => Some(Self::Null),
            CELL_TARGET_KIND => {
                let (x, y) = decode_megamission_cell_token(value);
                Some(Self::Cell { x, y })
            }
            ABSTRACT_OBJECT_TARGET_KIND => Some(Self::Object { id: value }),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MegaMissionRecord {
    pub house_id: i8,
    pub frame: i32,
    pub source_id: i32,
    pub order: MegaMissionOrder,
    pub auxiliary: MegaMissionTarget,
}

impl MegaMissionRecord {

    pub fn write_into(self, record: &mut CommandRecord) -> Result<(), MegaMissionCellTokenError> {
        record.set_issue_header(MEGAMISSION_OPCODE, i32::from(self.house_id), self.frame);
        if self.house_id < 0 {
            return Ok(());
        }

        let (action, target, destination) = match self.order {
            MegaMissionOrder::Attack { target } => (1, target, MegaMissionTarget::Null),
            MegaMissionOrder::AttackMove {
                target,
                destination,
            } => (29, target, destination),
            MegaMissionOrder::Move { target_x, target_y } => (
                MOVE_ACTION,
                MegaMissionTarget::Null,
                MegaMissionTarget::Cell {
                    x: target_x,
                    y: target_y,
                },
            ),
            MegaMissionOrder::MoveToObject { id } => (
                MOVE_ACTION,
                MegaMissionTarget::Null,
                MegaMissionTarget::Object { id },
            ),
            MegaMissionOrder::AreaGuard { post } => {
                (AREA_GUARD_ACTION, post, MegaMissionTarget::Null)
            }
            MegaMissionOrder::Mission {
                mission,
                target,
                destination,
            } => (mission as u8, target, destination),
        };
        let (target_value, target_kind) = target.token()?;
        let (destination_value, destination_kind) = destination.token()?;
        let (auxiliary_value, auxiliary_kind) = match self.auxiliary {
            MegaMissionTarget::Null => (self.source_id, NULL_TARGET_KIND),
            auxiliary => auxiliary.token()?,
        };
        let payload = &mut record.payload_mut()[..MEGAMISSION_OWNED_PAYLOAD_LEN];
        payload[MEGAMISSION_SOURCE_VALUE_OFFSET..MEGAMISSION_SOURCE_KIND_OFFSET]
            .copy_from_slice(&self.source_id.to_le_bytes());
        payload[MEGAMISSION_SOURCE_KIND_OFFSET] = ABSTRACT_OBJECT_TARGET_KIND;
        payload[MEGAMISSION_ACTION_OFFSET] = action;
        payload[MEGAMISSION_SECONDARY_VALUE_OFFSET..MEGAMISSION_SECONDARY_KIND_OFFSET]
            .copy_from_slice(&target_value.to_le_bytes());
        payload[MEGAMISSION_SECONDARY_KIND_OFFSET] = target_kind;
        payload[MEGAMISSION_DESTINATION_VALUE_OFFSET..MEGAMISSION_DESTINATION_KIND_OFFSET]
            .copy_from_slice(&destination_value.to_le_bytes());
        payload[MEGAMISSION_DESTINATION_KIND_OFFSET] = destination_kind;
        payload[MEGAMISSION_AUXILIARY_VALUE_OFFSET..MEGAMISSION_AUXILIARY_KIND_OFFSET]
            .copy_from_slice(&auxiliary_value.to_le_bytes());
        payload[MEGAMISSION_AUXILIARY_KIND_OFFSET] = auxiliary_kind;
        payload[MEGAMISSION_PLANNING_OFFSET] = 0;
        Ok(())
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        Self::decode_planned(record)
            .filter(|(_, flag)| *flag == 0)
            .map(|(order, _)| order)
    }

    pub(crate) fn planning_flag(record: &CommandRecord) -> Option<u8> {
        (record.opcode() == MEGAMISSION_OPCODE)
            .then(|| record.payload()[MEGAMISSION_PLANNING_OFFSET])
    }

    pub fn decode_planned(record: &CommandRecord) -> Option<(Self, u8)> {
        if record.opcode() != MEGAMISSION_OPCODE || record.house_id() < 0 {
            return None;
        }
        let payload = record.payload();
        let source_id = i32::from_le_bytes(
            payload[MEGAMISSION_SOURCE_VALUE_OFFSET..MEGAMISSION_SOURCE_KIND_OFFSET]
                .try_into()
                .ok()?,
        );
        let action = payload[MEGAMISSION_ACTION_OFFSET];
        let secondary = i32::from_le_bytes(
            payload[MEGAMISSION_SECONDARY_VALUE_OFFSET..MEGAMISSION_SECONDARY_KIND_OFFSET]
                .try_into()
                .ok()?,
        );
        let destination = i32::from_le_bytes(
            payload[MEGAMISSION_DESTINATION_VALUE_OFFSET..MEGAMISSION_DESTINATION_KIND_OFFSET]
                .try_into()
                .ok()?,
        );
        if payload[MEGAMISSION_SOURCE_KIND_OFFSET] != ABSTRACT_OBJECT_TARGET_KIND {
            return None;
        }
        let target =
            MegaMissionTarget::from_token(secondary, payload[MEGAMISSION_SECONDARY_KIND_OFFSET])?;
        let destination = MegaMissionTarget::from_token(
            destination,
            payload[MEGAMISSION_DESTINATION_KIND_OFFSET],
        )?;

        let auxiliary = if payload[MEGAMISSION_AUXILIARY_KIND_OFFSET] == NULL_TARGET_KIND {
            MegaMissionTarget::Null
        } else {
            MegaMissionTarget::from_token(
                i32::from_le_bytes(
                    payload[MEGAMISSION_AUXILIARY_VALUE_OFFSET..MEGAMISSION_AUXILIARY_KIND_OFFSET]
                        .try_into()
                        .ok()?,
                ),
                payload[MEGAMISSION_AUXILIARY_KIND_OFFSET],
            )?
        };
        let order = match (action, target, destination) {
            (1, target, MegaMissionTarget::Null) => MegaMissionOrder::Attack { target },
            (29, target, destination) => MegaMissionOrder::AttackMove {
                target,
                destination,
            },
            (MOVE_ACTION, MegaMissionTarget::Null, MegaMissionTarget::Cell { x, y }) => {
                MegaMissionOrder::Move {
                    target_x: x,
                    target_y: y,
                }
            }
            (MOVE_ACTION, MegaMissionTarget::Null, MegaMissionTarget::Object { id }) => {
                MegaMissionOrder::MoveToObject { id }
            }
            (AREA_GUARD_ACTION, post, MegaMissionTarget::Null) => {
                MegaMissionOrder::AreaGuard { post }
            }

            (mission @ (7..=10 | 16 | 17 | 20 | 25), target, destination) => {
                MegaMissionOrder::Mission {
                    mission: crate::sim::mission::MissionType::from_id(mission)?,
                    target,
                    destination,
                }
            }
            _ => return None,
        };
        Some((
            Self {
                house_id: record.house_id(),
                frame: record.frame_stamp(),
                source_id,
                order,
                auxiliary,
            },
            payload[MEGAMISSION_PLANNING_OFFSET],
        ))
    }
}

fn encode_megamission_cell_token(x: i16, y: i16) -> Result<i32, MegaMissionCellTokenError> {
    let token = i32::from(x) + i32::from(y) * CELL_TOKEN_ROW_STRIDE;
    if decode_megamission_cell_token(token) == (x, y) {
        Ok(token)
    } else {
        Err(MegaMissionCellTokenError { x, y })
    }
}

fn decode_megamission_cell_token(token: i32) -> (i16, i16) {

    (
        (token % CELL_TOKEN_ROW_STRIDE) as i16,
        (token / CELL_TOKEN_ROW_STRIDE) as i16,
    )
}

impl AsRef<[u8]> for CommandRecord {
    fn as_ref(&self) -> &[u8] {
        self.as_bytes()
    }
}

impl TryFrom<&[u8]> for CommandRecord {
    type Error = CommandRecordError;

    fn try_from(bytes: &[u8]) -> Result<Self, Self::Error> {
        Self::decode_exact(bytes)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommandSender {

    Player(Option<i8>),

    HouseOrder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandRefusal {
    Other = 0,

    Gone = 1,

    IllegalTarget = 3,

    Prerequisite = 4,

    QueueFull = 6,

    CannotPlace = 7,

    NotReady = 8,

}

impl CommandRefusal {

    pub(crate) fn unless(self, applied: bool) -> Result<(), Self> {
        if applied { Ok(()) } else { Err(self) }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {

    PlanningRecord { record: CommandRecord },

    Select {
        entity_ids: Vec<u64>,
        additive: bool,
    },

    Move {
        entity_id: u64,
        target_rx: u16,
        target_ry: u16,
    },

    MoveToObject { entity_id: u64, target_id: u64 },

    Stop { entity_id: u64 },

    Attack { attacker_id: u64, target_id: u64 },

    AttackMove {
        entity_id: u64,
        target: Option<crate::sim::combat::TargetKind>,
        destination: Option<crate::sim::combat::TargetKind>,
    },

    Guard {
        entity_id: u64,
        target: Option<crate::sim::combat::TargetKind>,
    },

    DeployMcv { entity_id: u64 },

    UndeployBuilding { entity_id: u64 },

    SetRally {
        rx: u16,
        ry: u16,
        producer_ids: Vec<u64>,
    },

    QueueProduction { type_id: InternedId },

    SuspendProduction { category: ProductionCategory },

    CycleProducerFocus { category: ProductionCategory },

    PlaceReadyBuilding {
        type_id: InternedId,
        rx: u16,
        ry: u16,
    },

    CancelProductionByType { type_id: InternedId, all: bool },

    SellBuilding { entity_id: u64 },

    ToggleRepair { entity_id: u64 },

    EjectBunker { bunker_id: u64 },

    UnloadPassengers { transport_id: u64 },

    CaptureBuilding {

        engineer_id: u64,
        target_building_id: u64,
    },

    PlantC4 {
        attacker_id: u64,
        target_building_id: u64,
    },

    LaunchSuperWeapon {
        sw_type_id: InternedId,
        target_rx: u16,
        target_ry: u16,
    },

    ToggleInfantryDeploy { entity_id: u64 },

    ForceAttackCell {
        attacker_id: u64,
        target_rx: u16,
        target_ry: u16,
    },

    SellWallAtCell { x: i16, y: i16 },

    ExitMatch,

    SetGameSpeed { speed: u8 },

    PlaceProducedMobile { category: ProductionCategory },

    Scatter { entity_id: u64 },

    TogglePrimaryFactory { entity_id: u64 },

    Cheer,

    MegaMission {
        entity_id: u64,
        mission: crate::sim::mission::MissionType,
        target: Option<crate::sim::combat::TargetKind>,
        destination: Option<crate::sim::combat::TargetKind>,
    },

    Destruct,

    RemovePlayer { source: i32 },

    MoveFlash { rx: u16, ry: u16 },

    Ally { house_index: i32 },

    CompletePaidSuperWeapon {
        selection: crate::sim::superweapon::PaidSuperWeaponSelection,
        target_rx: u16,
        target_ry: u16,
    },
    CancelPaidSuperWeapon {
        selection: crate::sim::superweapon::PaidSuperWeaponSelection,
    },
    BeginPaidSuperWeapon {
        selection: crate::sim::superweapon::PaidSuperWeaponSelection,
        target_rx: u16,
        target_ry: u16,
    },

    LiveGameSpeed { speed: u8 },

    SetBuildingOnLine { entity_id: u64, on: bool },

    ArchiveObject { entity_id: u64, target_id: u64 },

    OpenOptions,

    SetLatencyFudge { value: i32 },

    SynchronizedRecord { record: CommandRecord },

    AssignControlGroup { group: i32, entity_ids: Vec<u64> },

}

impl Command {
    pub(crate) fn uses_frame_ingress(&self) -> bool {
        matches!(
            self,
            Self::Select { .. } | Self::SetGameSpeed { .. } | Self::AssignControlGroup { .. }
        )
    }

    pub(crate) fn interned_ids(&self) -> impl Iterator<Item = InternedId> {
        let ids = match self {
            Self::QueueProduction { type_id }
            | Self::PlaceReadyBuilding { type_id, .. }
            | Self::CancelProductionByType { type_id, .. } => [Some(*type_id), None],
            Self::LaunchSuperWeapon { sw_type_id, .. } => [Some(*sw_type_id), None],
            Self::CompletePaidSuperWeapon { selection, .. }
            | Self::CancelPaidSuperWeapon { selection }
            | Self::BeginPaidSuperWeapon { selection, .. } => {
                [Some(selection.source), Some(selection.destination)]
            }
            Self::PlanningRecord { .. }
            | Self::Select { .. }
            | Self::Move { .. }
            | Self::MoveToObject { .. }
            | Self::Stop { .. }
            | Self::Attack { .. }
            | Self::AttackMove { .. }
            | Self::Guard { .. }
            | Self::DeployMcv { .. }
            | Self::UndeployBuilding { .. }
            | Self::SetRally { .. }
            | Self::SuspendProduction { .. }
            | Self::CycleProducerFocus { .. }
            | Self::SellBuilding { .. }
            | Self::ToggleRepair { .. }
            | Self::EjectBunker { .. }
            | Self::UnloadPassengers { .. }
            | Self::CaptureBuilding { .. }
            | Self::PlantC4 { .. }
            | Self::ToggleInfantryDeploy { .. }
            | Self::ForceAttackCell { .. }
            | Self::SellWallAtCell { .. }
            | Self::ExitMatch
            | Self::SetGameSpeed { .. }
            | Self::PlaceProducedMobile { .. }
            | Self::Scatter { .. }
            | Self::TogglePrimaryFactory { .. }
            | Self::Cheer
            | Self::MegaMission { .. }
            | Self::Destruct
            | Self::RemovePlayer { .. }
            | Self::MoveFlash { .. }
            | Self::Ally { .. }
            | Self::LiveGameSpeed { .. }
            | Self::SetBuildingOnLine { .. }
            | Self::ArchiveObject { .. }
            | Self::OpenOptions
            | Self::SetLatencyFudge { .. }
            | Self::SynchronizedRecord { .. }
            | Self::AssignControlGroup { .. } => [None, None],
        };
        ids.into_iter().flatten()
    }

    pub(crate) fn consumes_native_outlist_slot(&self) -> bool {
        match self {
            Self::Select { .. }
            | Self::AssignControlGroup { .. }
            | Self::SetGameSpeed { .. }
            | Self::MoveFlash { .. }
            | Self::CancelPaidSuperWeapon { .. } => false,
            Self::PlanningRecord { .. }
            | Self::Move { .. }
            | Self::MoveToObject { .. }
            | Self::Stop { .. }
            | Self::Attack { .. }
            | Self::AttackMove { .. }
            | Self::Guard { .. }
            | Self::DeployMcv { .. }
            | Self::UndeployBuilding { .. }
            | Self::SetRally { .. }
            | Self::QueueProduction { .. }
            | Self::SuspendProduction { .. }
            | Self::PlaceReadyBuilding { .. }
            | Self::CancelProductionByType { .. }
            | Self::SellBuilding { .. }
            | Self::ToggleRepair { .. }
            | Self::EjectBunker { .. }
            | Self::UnloadPassengers { .. }
            | Self::CaptureBuilding { .. }
            | Self::PlantC4 { .. }
            | Self::LaunchSuperWeapon { .. }
            | Self::ToggleInfantryDeploy { .. }
            | Self::ForceAttackCell { .. }
            | Self::SellWallAtCell { .. }
            | Self::ExitMatch
            | Self::PlaceProducedMobile { .. }
            | Self::Scatter { .. }
            | Self::TogglePrimaryFactory { .. }
            | Self::CycleProducerFocus { .. }
            | Self::Cheer
            | Self::MegaMission { .. }
            | Self::Destruct
            | Self::RemovePlayer { .. }
            | Self::Ally { .. }
            | Self::CompletePaidSuperWeapon { .. }
            | Self::BeginPaidSuperWeapon { .. }
            | Self::LiveGameSpeed { .. }
            | Self::SetBuildingOnLine { .. }
            | Self::ArchiveObject { .. }
            | Self::OpenOptions
            | Self::SetLatencyFudge { .. }
            | Self::SynchronizedRecord { .. } => true,
        }
    }

    pub fn clicked_mission(
        entity_id: u64,
        mission: crate::sim::mission::MissionType,
        destination: crate::sim::combat::TargetKind,
    ) -> Self {
        Self::MegaMission {
            entity_id,
            mission,
            target: None,
            destination: Some(destination),
        }
    }

    pub(crate) fn megamission_actor(&self) -> Option<u64> {
        match self {
            Self::Move { entity_id, .. }
            | Self::MoveToObject { entity_id, .. }
            | Self::AttackMove { entity_id, .. }
            | Self::Guard { entity_id, .. }
            | Self::MegaMission { entity_id, .. }
            | Self::ToggleInfantryDeploy { entity_id } => Some(*entity_id),
            Self::Attack { attacker_id, .. }
            | Self::ForceAttackCell { attacker_id, .. }
            | Self::PlantC4 { attacker_id, .. } => Some(*attacker_id),
            Self::EjectBunker { bunker_id } => Some(*bunker_id),
            Self::UnloadPassengers { transport_id } => Some(*transport_id),
            Self::CaptureBuilding { engineer_id, .. } => Some(*engineer_id),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandEnvelope {
    pub owner: InternedId,
    pub execute_tick: u64,
    pub payload: Command,
}

impl crate::sim::command_queue::LocalCommandEvent for CommandEnvelope {
    fn consumes_native_outlist_slot(&self) -> bool {
        self.payload.consumes_native_outlist_slot()
    }
}

impl CommandEnvelope {
    pub fn new(owner: InternedId, execute_tick: u64, payload: Command) -> Self {
        Self {
            owner,
            execute_tick,
            payload,
        }
    }

    pub fn synchronized(record: CommandRecord, diagnostic_issue_tick: u64) -> Self {
        Self {
            owner: InternedId::from_index(0),
            execute_tick: diagnostic_issue_tick,
            payload: Command::SynchronizedRecord { record },
        }
    }
}

#[cfg(all(test, tests_sim_c_g))]
#[path = "command_battle_opening_tests.rs"]
mod battle_opening_tests;

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::{
        ABSTRACT_OBJECT_TARGET_KIND, ArchiveRecord, COMMAND_RECORD_LEN, COMMAND_RECORD_PAYLOAD_LEN,
        CommandRecord, CommandRecordError, EXIT_OPCODE, ExitRecord, IDLE_OPCODE, MOVE_ACTION,
        MegaMissionCellTokenError, MegaMissionOrder, MegaMissionRecord, MegaMissionTarget,
        NULL_TARGET_KIND, REPAIR_OPCODE, RepairRecord, SCATTER_OPCODE, SELL_WALL_AT_CELL_OPCODE,
        ScatterRecord, SellWallAtCellRecord, StopRecord,
    };

    #[test]
    fn explicit_economic_target_retains_the_native_source_and_only_wraps_economy() {
        use super::{SpecialPlaceRecord, TargetHouseRecord};

        let native = SpecialPlaceRecord {
            house_id: 1,
            frame: 42,
            type_index: 5,
            cell: (11, 20),
        }
        .encode()
        .unwrap();
        let mut targeted = TargetHouseRecord::encode(3, &native).unwrap();
        assert_eq!(targeted.house_id(), 1);
        assert_eq!(targeted.frame_stamp(), 42);
        let decoded = TargetHouseRecord::decode(&targeted).unwrap();
        assert_eq!(decoded.target_house, 3);
        assert_eq!(decoded.command, native);

        let exit = CommandRecord::encode(EXIT_OPCODE, 1, 42, &[]).unwrap();
        assert!(TargetHouseRecord::encode(3, &exit).is_none());
        assert!(TargetHouseRecord::encode(2, &targeted).is_none());
        targeted.payload_mut()[10] = 1;
        assert!(TargetHouseRecord::decode(&targeted).is_none());
    }

    fn native_record(value: &serde_json::Value) -> CommandRecord {
        let hex = value.as_str().unwrap();
        assert!(hex.is_ascii());
        assert_eq!(hex.len(), COMMAND_RECORD_LEN * 2);
        let bytes: Vec<_> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        CommandRecord::decode_exact(&bytes).unwrap()
    }

    #[test]
    fn idle_scatter_and_repair_constructor_preserve_flags_and_unwritten_payload() {

        for opcode in [IDLE_OPCODE, SCATTER_OPCODE, REPAIR_OPCODE] {
            for house_id in [-1, 3] {
                for entity_id in [-17, 0x0102_0304] {
                    let mut actual =
                        CommandRecord::decode_exact(&[0xa5; COMMAND_RECORD_LEN]).unwrap();
                    let frame = i32::MIN + 19;
                    if opcode == IDLE_OPCODE {
                        StopRecord {
                            house_id,
                            frame,
                            entity_id,
                        }
                        .write_into(&mut actual);
                    } else if opcode == SCATTER_OPCODE {
                        ScatterRecord {
                            house_id,
                            frame,
                            entity_id,
                        }
                        .write_into(&mut actual);
                    } else {
                        RepairRecord {
                            house_id,
                            frame,
                            entity_id,
                        }
                        .write_into(&mut actual);
                    }
                    assert_eq!(actual.opcode(), if house_id < 0 { 0 } else { opcode });
                    assert_eq!(actual.house_id(), house_id);
                    assert_eq!(actual.frame_stamp(), frame);
                    assert_eq!(actual.flags(), 0xa5);
                    if house_id < 0 {
                        assert_eq!(actual.payload(), &[0xa5; COMMAND_RECORD_PAYLOAD_LEN]);
                    } else {
                        assert_eq!(&actual.payload()[..4], &entity_id.to_le_bytes());
                        assert_eq!(actual.payload()[4], 0x34);
                        assert!(actual.payload()[5..].iter().all(|&byte| byte == 0xa5));
                    }
                }
            }
        }
    }

    #[test]
    fn idle_decode_keeps_signed_identifier_and_requires_object_token() {
        let typed = StopRecord {
            house_id: 2,
            frame: -19,
            entity_id: i32::MIN,
        };
        let mut record = CommandRecord::decode_exact(&[0; COMMAND_RECORD_LEN]).unwrap();
        typed.write_into(&mut record);
        assert_eq!(StopRecord::decode(&record), Some(typed));
        assert!(ScatterRecord::decode(&record).is_none());
        for kind in [0, 0x0b, 0x33] {
            let mut invalid = record.clone();
            invalid.payload_mut()[4] = kind;
            assert!(StopRecord::decode(&invalid).is_none());
        }
        record.set_issue_header(SCATTER_OPCODE, 2, -19);
        assert!(StopRecord::decode(&record).is_none());
        assert_eq!(ScatterRecord::decode(&record).unwrap().entity_id, i32::MIN);
        record.set_issue_header(REPAIR_OPCODE, 2, -19);
        assert_eq!(RepairRecord::decode(&record).unwrap().entity_id, i32::MIN);
    }

    #[test]
    fn jim_action_records_reject_noncanonical_fields_before_execution() {
        use super::{ObjectAction, ObjectActionRecord, PaidSuperAction, PaidSuperRecord};
        let paid = PaidSuperRecord {
            house_id: 29,
            frame: 77,
            action: PaidSuperAction::Begin,
            source: 3,
            destination: 4,
            sequence: u64::MAX,
            cell: (1023, 0),
        };
        let record = paid.encode().unwrap();
        assert_eq!(PaidSuperRecord::decode(&record), Some(paid));
        assert!(
            PaidSuperRecord {
                sequence: 0,
                ..paid
            }
            .encode()
            .is_none()
        );
        assert!(
            PaidSuperRecord {
                destination: 3,
                ..paid
            }
            .encode()
            .is_none()
        );
        assert!(PaidSuperRecord { source: -1, ..paid }.encode().is_none());
        assert!(
            PaidSuperRecord {
                cell: (1024, 0),
                ..paid
            }
            .encode()
            .is_none()
        );
        assert!(
            PaidSuperRecord {
                action: PaidSuperAction::Cancel,
                ..paid
            }
            .encode()
            .is_none()
        );
        let mut malformed = record.clone();
        malformed.payload_mut()[0] = 3;
        assert!(PaidSuperRecord::decode(&malformed).is_none());
        let cancel = PaidSuperRecord {
            action: PaidSuperAction::Cancel,
            cell: (0, 0),
            ..paid
        }
        .encode()
        .unwrap();
        assert_eq!(PaidSuperRecord::decode(&cancel).unwrap().sequence, u64::MAX);
        let action = ObjectActionRecord {
            house_id: 29,
            frame: 77,
            entity_id: 42,
            action: ObjectAction::EjectBunker,
        };
        let mut record = CommandRecord::encode(0, 0, 0, &[]).unwrap();
        action.write_into(&mut record);
        assert_eq!(ObjectActionRecord::decode(&record), Some(action));
        record.payload_mut()[4] = 0x0b;
        assert!(ObjectActionRecord::decode(&record).is_none());
        let mut cycle = super::CycleProducerRecord {
            house_id: 29,
            frame: 77,
            category: super::ProductionCategory::Ship,
        }
        .encode()
        .unwrap();
        assert_eq!(
            super::CycleProducerRecord::decode(&cycle).unwrap().category,
            super::ProductionCategory::Ship
        );
        cycle.payload_mut()[0] = 6;
        assert!(super::CycleProducerRecord::decode(&cycle).is_none());
    }

    #[test]
    fn synchronized_carrier_roundtrip_preserves_opaque_native_bytes() {
        use super::{Command, CommandEnvelope};
        let record = CommandRecord::decode_exact(&[0xa5; COMMAND_RECORD_LEN]).unwrap();
        let carrier = CommandEnvelope::synchronized(record.clone(), u64::MAX);
        assert!(carrier.payload.consumes_native_outlist_slot());
        assert!(!carrier.payload.uses_frame_ingress());
        let bytes = crate::util::save_codec::serialize(&carrier).unwrap();
        let restored: CommandEnvelope = crate::util::save_codec::deserialize(&bytes).unwrap();
        assert_eq!(restored, carrier);
        assert_eq!(
            restored.owner,
            crate::sim::intern::InternedId::from_index(0)
        );
        assert_eq!(restored.execute_tick, u64::MAX);
        assert!(
            matches!(restored.payload, Command::SynchronizedRecord { record: restored_record } if restored_record == record)
        );
    }

    #[test]
    fn gsi_16_01_signed_cell_tokens_require_an_exact_native_roundtrip() {
        for (x, y) in [(999, i16::MAX), (-999, i16::MIN), (-999, 0), (0, 0)] {
            let mut record = CommandRecord::decode_exact(&[0; COMMAND_RECORD_LEN]).unwrap();
            let typed = MegaMissionRecord {
                auxiliary: MegaMissionTarget::Null,
                house_id: 0,
                frame: 1,
                source_id: 7,
                order: MegaMissionOrder::Move {
                    target_x: x,
                    target_y: y,
                },
            };
            typed.write_into(&mut record).unwrap();
            assert_eq!(MegaMissionRecord::decode(&record), Some(typed));
        }

        let mut record = CommandRecord::decode_exact(&[0; COMMAND_RECORD_LEN]).unwrap();
        assert_eq!(
            MegaMissionRecord {
                auxiliary: MegaMissionTarget::Null,
                house_id: 0,
                frame: 1,
                source_id: 7,
                order: MegaMissionOrder::Move {
                    target_x: 1000,
                    target_y: 0
                },
            }
            .write_into(&mut record),
            Err(MegaMissionCellTokenError { x: 1000, y: 0 })
        );
    }

    #[test]
    fn gsi_16_01_megamission_move_rejects_wrong_tokens_action_and_planning() {
        let mut valid = CommandRecord::decode_exact(&[0; COMMAND_RECORD_LEN]).unwrap();
        MegaMissionRecord {
            auxiliary: MegaMissionTarget::Null,
            house_id: 0,
            frame: 1,
            source_id: 7,
            order: MegaMissionOrder::Move {
                target_x: 10,
                target_y: 20,
            },
        }
        .write_into(&mut valid)
        .unwrap();

        for (offset, value) in [(4, 0x33), (11, 1), (16, 0x0a), (21, 1), (22, 1)] {
            let mut invalid = valid.clone();
            invalid.payload_mut()[offset] = value;
            assert_eq!(MegaMissionRecord::decode(&invalid), None);
        }
        let mut wrong_action = valid.clone();
        wrong_action.payload_mut()[5..7].copy_from_slice(&3_i16.to_le_bytes());
        assert_eq!(MegaMissionRecord::decode(&wrong_action), None);
        let mut wrong_repeat = valid.clone();
        wrong_repeat.payload_mut()[17..21].copy_from_slice(&8_i32.to_le_bytes());

        assert_eq!(
            MegaMissionRecord::decode(&wrong_repeat),
            MegaMissionRecord::decode(&valid)
        );
    }

    #[test]
    fn megamission_preserves_the_clicked_cell_separately_from_the_destination() {
        let mut record = CommandRecord::decode_exact(&[0; COMMAND_RECORD_LEN]).unwrap();
        let typed = MegaMissionRecord {
            house_id: 0,
            frame: 1,
            source_id: 7,
            order: MegaMissionOrder::Move {
                target_x: 11,
                target_y: 20,
            },
            auxiliary: MegaMissionTarget::Cell { x: 10, y: 20 },
        };
        typed.write_into(&mut record).unwrap();

        assert_ne!(&record.payload()[12..17], &record.payload()[17..22]);
        assert_eq!(MegaMissionRecord::decode(&record), Some(typed));
    }

    #[test]
    fn megamission_move_to_object_carries_an_abstract_destination_token() {
        let mut record = CommandRecord::decode_exact(&[0xcc; COMMAND_RECORD_LEN]).unwrap();
        let typed = MegaMissionRecord {
            auxiliary: MegaMissionTarget::Null,
            house_id: 1,
            frame: 9,
            source_id: 7,
            order: MegaMissionOrder::MoveToObject { id: 0x0102_0304 },
        };
        typed.write_into(&mut record).unwrap();
        let bytes = record.as_bytes();
        assert_eq!(bytes[12], MOVE_ACTION);
        assert_eq!(&bytes[14..18], &0_i32.to_le_bytes());
        assert_eq!(bytes[18], NULL_TARGET_KIND);
        assert_eq!(&bytes[19..23], &0x0102_0304_i32.to_le_bytes());
        assert_eq!(bytes[23], ABSTRACT_OBJECT_TARGET_KIND);
        assert_eq!(MegaMissionRecord::decode(&record), Some(typed));

        record.payload_mut()[12..16].copy_from_slice(&0_i32.to_le_bytes());
        record.payload_mut()[16] = NULL_TARGET_KIND;
        assert_eq!(MegaMissionRecord::decode(&record), None);
    }

    #[test]
    fn megamission_repair_preserves_its_destination() {
        let mut record = CommandRecord::decode_exact(&[0xcc; COMMAND_RECORD_LEN]).unwrap();
        let typed = MegaMissionRecord {
            auxiliary: MegaMissionTarget::Null,
            house_id: 1,
            frame: 9,
            source_id: 7,
            order: MegaMissionOrder::Mission {
                mission: crate::sim::mission::MissionType::Repair,
                target: MegaMissionTarget::Null,
                destination: MegaMissionTarget::Object { id: 23 },
            },
        };
        typed.write_into(&mut record).unwrap();
        assert_eq!(record.payload()[5], 20);
        assert_eq!(MegaMissionRecord::decode(&record), Some(typed));
    }

    #[test]
    fn gsi_04_07_wall_sell_raw_record_golden_and_signed_roundtrip() {
        let typed = SellWallAtCellRecord {
            house_id: 3,
            frame: 0x89ab_cdef,
            x: -2,
            y: 0x1234,
        };
        let record = typed.encode().expect("wall-sale record");
        let bytes = record.as_bytes();
        assert_eq!(bytes[0], SELL_WALL_AT_CELL_OPCODE);
        assert_eq!(bytes[1], 0);
        assert_eq!(bytes[2], 3);
        assert_eq!(&bytes[3..7], &0x89ab_cdef_u32.to_le_bytes());
        assert_eq!(&bytes[7..9], &(-2_i16).to_le_bytes());
        assert_eq!(&bytes[9..11], &0x1234_i16.to_le_bytes());
        assert!(bytes[11..].iter().all(|&byte| byte == 0));
        assert_eq!(SellWallAtCellRecord::decode(&record), Some(typed));

        let other = CommandRecord::encode(0x16, 3, 1, &[]).unwrap();
        assert_eq!(SellWallAtCellRecord::decode(&other), None);
    }

    #[test]
    fn gsi_01_04_exit_raw_record_is_header_only_opcode_13() {
        let typed = ExitRecord {
            house_id: 2,
            frame: 0x89ab_cdef,
        };
        let record = typed.encode().expect("EXIT record");
        let bytes = record.as_bytes();

        assert_eq!(bytes[0], EXIT_OPCODE);
        assert_eq!(bytes[1], 0);
        assert_eq!(bytes[2], 2);
        assert_eq!(&bytes[3..7], &0x89ab_cdef_u32.to_le_bytes());
        assert!(bytes[7..].iter().all(|&byte| byte == 0));
        assert_eq!(ExitRecord::decode(&record), Some(typed));

        let other = CommandRecord::encode(0x12, 2, 1, &[]).unwrap();
        assert_eq!(ExitRecord::decode(&other), None);
    }

    #[test]
    fn command_record_bincode_roundtrip_preserves_all_fixed_bytes() {
        let mut bytes = [0; COMMAND_RECORD_LEN];
        for (index, byte) in bytes.iter_mut().enumerate() {
            *byte = index as u8;
        }
        let record = CommandRecord::decode_exact(&bytes).unwrap();

        let encoded = crate::util::save_codec::serialize(&record).unwrap();
        assert_eq!(encoded.as_slice(), bytes.as_slice());
        assert_eq!(
            crate::util::save_codec::deserialize::<CommandRecord>(&encoded).unwrap(),
            record
        );
    }

    #[test]
    fn admission_preserves_opaque_bytes_and_clears_only_processed_bit() {
        let mut bytes = [0x7b; COMMAND_RECORD_LEN];
        bytes[0] = 0xff;
        bytes[1] = 0xa5;
        bytes[2] = 0xfe;
        bytes[3..7].copy_from_slice(&(-2_i32).to_le_bytes());

        let decoded = CommandRecord::decode_exact(&bytes).unwrap();
        assert_eq!(decoded.flags(), 0xa5);

        let admitted = CommandRecord::admit_exact(&bytes).unwrap();
        assert_eq!(admitted.opcode(), 0xff);
        assert_eq!(admitted.flags(), 0xa4);
        assert_eq!(admitted.house_id(), -2);
        assert_eq!(admitted.frame_stamp(), -2);
        assert_eq!(admitted.payload(), &bytes[7..]);
    }

    #[test]
    fn record_and_payload_widths_are_enforced_exactly() {
        assert_eq!(
            CommandRecord::decode_exact(&[0; COMMAND_RECORD_LEN - 1]),
            Err(CommandRecordError::InvalidLength {
                expected: COMMAND_RECORD_LEN,
                actual: COMMAND_RECORD_LEN - 1,
            })
        );
        assert_eq!(
            CommandRecord::decode_exact(&[0; COMMAND_RECORD_LEN + 1]),
            Err(CommandRecordError::InvalidLength {
                expected: COMMAND_RECORD_LEN,
                actual: COMMAND_RECORD_LEN + 1,
            })
        );
        assert_eq!(
            CommandRecord::encode(4, 0, 0, &[0; COMMAND_RECORD_PAYLOAD_LEN + 1]),
            Err(CommandRecordError::PayloadTooLong {
                max: COMMAND_RECORD_PAYLOAD_LEN,
                actual: COMMAND_RECORD_PAYLOAD_LEN + 1,
            })
        );
    }
}

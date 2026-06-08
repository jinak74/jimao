use std::mem::size_of;

use super::ChecksumMismatch;
use crate::sim::command::CommandRecord;

pub const FRAMEINFO_EVENT_OPCODE: u8 = 0x1c;
pub const CHECKSUM_HISTORY_LEN: usize = 0x100;

const FRAMEINFO_CHECKSUM_PAYLOAD_OFFSET: usize = 0;
const FRAMEINFO_TIMING_WORD_PAYLOAD_OFFSET: usize = 4;
const FRAMEINFO_DELAY_PAYLOAD_OFFSET: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameInfo {
    pub house_id: i8,
    pub event_frame: i32,
    pub checksum: u32,
    pub timing_word: u16,
    pub delay: u8,
}

impl FrameInfo {
    pub fn encode(self) -> CommandRecord {
        assert!(
            self.house_id >= 0,
            "outgoing FRAMEINFO requires a registered house id"
        );
        let mut record = CommandRecord::encode(
            FRAMEINFO_EVENT_OPCODE,
            i32::from(self.house_id),
            self.event_frame,
            &[],
        )
        .expect("FRAMEINFO has a fixed in-record payload");
        self.write_to(&mut record);
        record
    }

    pub fn write_to(self, record: &mut CommandRecord) {
        assert!(
            self.house_id >= 0,
            "outgoing FRAMEINFO requires a registered house id"
        );
        record.set_issue_header(
            FRAMEINFO_EVENT_OPCODE,
            i32::from(self.house_id),
            self.event_frame,
        );
        let payload = record.payload_mut();
        payload[FRAMEINFO_CHECKSUM_PAYLOAD_OFFSET
            ..FRAMEINFO_CHECKSUM_PAYLOAD_OFFSET + size_of::<u32>()]
            .copy_from_slice(&self.checksum.to_le_bytes());
        payload[FRAMEINFO_TIMING_WORD_PAYLOAD_OFFSET
            ..FRAMEINFO_TIMING_WORD_PAYLOAD_OFFSET + size_of::<u16>()]
            .copy_from_slice(&self.timing_word.to_le_bytes());
        payload[FRAMEINFO_DELAY_PAYLOAD_OFFSET] = self.delay;
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        if record.opcode() != FRAMEINFO_EVENT_OPCODE {
            return None;
        }
        Some(Self {
            house_id: record.house_id(),
            event_frame: record.frame_stamp(),
            checksum: u32::from_le_bytes(
                record.payload_field::<FRAMEINFO_CHECKSUM_PAYLOAD_OFFSET, { size_of::<u32>() }>(),
            ),
            timing_word: u16::from_le_bytes(
                record
                    .payload_field::<FRAMEINFO_TIMING_WORD_PAYLOAD_OFFSET, { size_of::<u16>() }>(),
            ),
            delay: record.payload()[FRAMEINFO_DELAY_PAYLOAD_OFFSET],
        })
    }

    #[inline]
    pub fn history_index(self) -> usize {
        ((self.event_frame as u32).wrapping_sub(u32::from(self.delay)) & 0xff) as usize
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameInfoCompareGate {

    pub base_frame: i32,

    pub remaining_frames: i32,
}

impl FrameInfoCompareGate {

    pub const OPEN: Self = Self {
        base_frame: -1,
        remaining_frames: 0,
    };

    pub const fn new(base_frame: i32, remaining_frames: i32) -> Self {
        Self {
            base_frame,
            remaining_frames,
        }
    }

    #[inline]
    pub fn allows_compare(self, current_frame: i32) -> bool {
        if self.base_frame == -1 {
            self.remaining_frames == 0
        } else {
            self.remaining_frames <= current_frame.wrapping_sub(self.base_frame)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MultiplayerChecksumHistory {
    values: [u32; CHECKSUM_HISTORY_LEN],
}

impl MultiplayerChecksumHistory {
    pub const fn new() -> Self {
        Self {
            values: [0; CHECKSUM_HISTORY_LEN],
        }
    }

    #[inline]
    pub fn record(&mut self, frame: u32, checksum: u32) {
        self.values[(frame & 0xff) as usize] = checksum;
    }

    #[inline]
    pub fn get(&self, frame: u32) -> u32 {
        self.values[(frame & 0xff) as usize]
    }

    pub fn compare(&self, frame_info: FrameInfo) -> Result<(), ChecksumMismatch> {
        let history_index = frame_info.history_index();
        let local_checksum = self.values[history_index];
        if local_checksum == frame_info.checksum {
            Ok(())
        } else {
            Err(ChecksumMismatch {
                house_id: frame_info.house_id,
                event_frame: frame_info.event_frame,
                delay: frame_info.delay,
                history_index: history_index as u8,
                local_checksum,
                remote_checksum: frame_info.checksum,
            })
        }
    }
}

impl Default for MultiplayerChecksumHistory {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FrameChecksumState {

    history: MultiplayerChecksumHistory,

    compare_gate: Option<FrameInfoCompareGate>,
}

impl FrameChecksumState {
    pub const fn new() -> Self {
        Self {
            history: MultiplayerChecksumHistory::new(),
            compare_gate: None,
        }
    }

    pub fn record_frame_checksum(&mut self, frame: u32, checksum: u32) {

        self.compare_gate
            .get_or_insert(FrameInfoCompareGate::new(frame as i32, 0));
        self.history.record(frame, checksum);
        if frame == 0 {
            self.reset_frame_checksum_history(frame);
        }
    }

    pub fn reset_frame_checksum_history(&mut self, frame: u32) {
        self.history = MultiplayerChecksumHistory::new();
        self.compare_gate = Some(FrameInfoCompareGate::new(
            frame as i32,
            frame.wrapping_add(0x100) as i32,
        ));
    }

    pub fn compare_frame_info(
        &self,
        info: FrameInfo,
        current_frame: i32,
    ) -> Result<bool, ChecksumMismatch> {
        if !self
            .compare_gate
            .unwrap_or(FrameInfoCompareGate::OPEN)
            .allows_compare(current_frame)
        {
            return Ok(false);
        }
        self.history.compare(info)?;
        Ok(true)
    }

    pub fn checksum_history(&self) -> &MultiplayerChecksumHistory {
        &self.history
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn compare_gate(&self) -> Option<FrameInfoCompareGate> {
        self.compare_gate
    }
}

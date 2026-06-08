mod room;
mod wire;

pub use room::{Match, Room};
pub use wire::{
    ALPN, MAX_MESSAGE_BYTES, VERSION, WireError, checked_length, decode_payload, encode_payload,
};

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const MAX_PLAYERS: u8 = 32;
pub const MAX_COMMANDS_PER_SEAT: usize = 32;
pub const MAX_COMMAND_BYTES_PER_SEAT: usize = 4096;
pub const MAX_CHAT_BYTES: usize = 512;

pub type PlayerId = u64;
pub type RoomId = u64;
pub type MatchId = u64;
pub type Seat = u8;
pub type Tick = u32;
pub type Command = serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Content {
    pub simulation: [u8; 32],
    // 원본 파일의 지문은 진단용이며 입장 여부에는 유효 지도 지문을 사용한다.
    pub map: [u8; 32],
    pub effective_map: [u8; 32],
    pub terrain: [u8; 32],
    pub rules: u64,
    pub team_ai: [u8; 32],
    pub extensions: [u8; 32],
}

impl Content {
    pub fn differing_component(&self, other: &Self) -> Option<&'static str> {
        [
            (self.simulation != other.simulation, "simulation"),
            (self.effective_map != other.effective_map, "effective map"),
            (self.terrain != other.terrain, "terrain"),
            (self.rules != other.rules, "rules"),
            (self.team_ai != other.team_ai, "team AI"),
            (self.extensions != other.extensions, "simulation extensions"),
        ]
        .into_iter()
        .find_map(|(differs, name)| differs.then_some(name))
    }

    pub fn matches_gameplay(&self, other: &Self) -> bool {
        self.differing_component(other).is_none()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub map: String,
    pub content: Content,
    pub slots: u8,
    pub seed: u32,
    pub tick_ms: u16,
    pub input_delay: u8,
    pub max_lead: u8,
}

impl Settings {
    pub fn validate_map(map: &str) -> Result<(), Fault> {
        if map.len() > 128
            || map.contains(['\\', ':', '*', '?', '"', '<', '>', '|'])
            || map.chars().any(char::is_control)
            || map
                .split('/')
                .any(|part| part.is_empty() || part.trim() != part || part.ends_with('.'))
        {
            return Err(Fault::InvalidSettings);
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<(), Fault> {
        Self::validate_map(&self.map)?;
        if !(2..=MAX_PLAYERS).contains(&self.slots)
            || !(16..=250).contains(&self.tick_ms)
            || !(1..=8).contains(&self.input_delay)
            || !(2..=32).contains(&self.max_lead)
        {
            return Err(Fault::InvalidSettings);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Player {
    pub id: PlayerId,
    pub seat: Seat,
    pub name: String,
    pub ready: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoomPhase {
    Lobby,
    Preparing,
    Loading,
    Playing,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomState {
    pub id: RoomId,
    pub host: PlayerId,
    pub revision: u64,
    pub settings: Settings,
    pub players: Vec<Player>,
    pub phase: RoomPhase,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Start {
    pub id: MatchId,
    pub settings: Settings,
    pub players: Vec<Player>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeatInput {
    pub seat: Seat,
    pub serial: u32,
    pub commands: Vec<Command>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub tick: Tick,
    pub departed: Vec<Seat>,
    pub inputs: Vec<SeatInput>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Error)]
#[serde(rename_all = "snake_case")]
pub enum Fault {
    #[error("unsupported protocol version")]
    Version,
    #[error("invalid player name")]
    Name,
    #[error("room limit reached")]
    RoomLimit,
    #[error("room does not exist")]
    UnknownRoom,
    #[error("player is already in a room")]
    AlreadyJoined,
    #[error("player does not occupy a seat")]
    NoSeat,
    #[error("room is full")]
    Full,
    #[error("the match has already started")]
    Playing,
    #[error("only the host may perform this action")]
    HostOnly,
    #[error("room settings are invalid")]
    InvalidSettings,
    #[error("the room revision changed")]
    StaleRoom,
    #[error("the local game content does not match")]
    ContentMismatch,
    #[error("at least two ready players are required")]
    NotReady,
    #[error("invalid input batch")]
    Input,
    #[error("input queue limit reached")]
    InputLimit,
    #[error("invalid simulation progress")]
    Progress,
    #[error("invalid chat message")]
    Chat,
    #[error("unexpected message for this connection state")]
    UnexpectedMessage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Error)]
#[serde(rename_all = "snake_case")]
pub enum StartFailure {
    #[error("game content changed or does not match the room")]
    ContentMismatch,
    #[error("a player could not prepare or load the game")]
    Unavailable,
    #[error("the match preparation or loading deadline expired")]
    Timeout,
    #[error("the room or the starting roster changed")]
    RoomChanged,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EndReason {
    Complete,
    Left,
    Timeout,
    Disconnected,
    Desynchronized,
    HostClosed,
    StartAborted,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "message", rename_all = "snake_case", deny_unknown_fields)]
pub enum CtrlIn {
    Hello {
        version: u16,
        name: String,
    },
    Create {
        settings: Settings,
    },
    Queue {
        settings: Settings,
    },
    CancelQueue,
    List,
    Join {
        room: RoomId,
    },
    Leave,
    Configure {
        revision: u64,
        settings: Settings,
    },
    Ready {
        revision: u64,
        content: Content,
    },
    Start {
        revision: u64,
    },
    StartPrepared {
        room: RoomId,
        revision: u64,
        attempt: MatchId,
        content: Option<Content>,
    },
    Chat {
        text: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "message", rename_all = "snake_case", deny_unknown_fields)]
pub enum CtrlOut {
    Welcome {
        player: PlayerId,
    },
    Queued,
    QueueCanceled,
    Rooms {
        rooms: Vec<RoomState>,
    },
    Room {
        room: RoomState,
    },
    PrepareStart {
        room: RoomId,
        revision: u64,
        attempt: MatchId,
        settings: Settings,
    },
    StartAborted {
        room: RoomId,
        attempt: MatchId,
        reason: StartFailure,
    },
    Left,
    Chat {
        player: PlayerId,
        text: String,
    },
    Error {
        reason: Fault,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "message", rename_all = "snake_case", deny_unknown_fields)]
pub enum GameIn {
    Loaded { content: Content },
    LoadFailed,
    Input { serial: u32, commands: Vec<Command> },
    Progress { applied: Tick, digest: Option<u64> },
    Finished { applied: Tick, digest: u64 },
    Leave,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "message", rename_all = "snake_case", deny_unknown_fields)]
pub enum GameOut {
    Start { start: Start },
    Frame { frame: Frame },
    End { reason: EndReason },
}

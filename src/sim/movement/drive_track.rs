pub(crate) fn transform_track_point(x: i16, y: i16, facing: u8, flags: u8) -> (i16, i16, u8) {
    let mut tx = x;
    let mut ty = y;
    let mut tf = facing;

    if flags & 1 != 0 {
        std::mem::swap(&mut tx, &mut ty);
        tf = (tf as i16).wrapping_neg().wrapping_sub(0x40) as u8;
    }
    if flags & 2 != 0 {
        tx = -tx;
        tf = (tf as i16).wrapping_neg() as u8;
    }
    if flags & 4 != 0 {
        ty = -ty;
        tf = (tf as i16).wrapping_neg().wrapping_sub(0x80i16) as u8;
    }
    (tx, ty, tf)
}

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct TrackPoint {

    pub x: i16,

    pub y: i16,

    pub facing: u8,
}

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct RawTrack {

    pub points_start: u16,

    pub points_count: u16,

    pub entry_index: u16,

    pub chain_index: i16,

    pub occupation_handoff_point_index: i16,
}

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct TurnTrack {

    pub normal_track: u8,

    pub short_track: u8,

    pub target_facing: u8,

    pub flags: u8,
}

pub const TURN_TRACKS: [TurnTrack; 72] = [

    TurnTrack {
        normal_track: 1,
        short_track: 0,
        target_facing: 0x00,
        flags: 0,
    },

    TurnTrack {
        normal_track: 3,
        short_track: 7,
        target_facing: 0x20,
        flags: 8,
    },

    TurnTrack {
        normal_track: 4,
        short_track: 9,
        target_facing: 0x40,
        flags: 8,
    },

    TurnTrack {
        normal_track: 0,
        short_track: 0,
        target_facing: 0x60,
        flags: 0,
    },

    TurnTrack {
        normal_track: 0,
        short_track: 0,
        target_facing: 0x80,
        flags: 0,
    },

    TurnTrack {
        normal_track: 0,
        short_track: 0,
        target_facing: 0xA0,
        flags: 0,
    },

    TurnTrack {
        normal_track: 4,
        short_track: 9,
        target_facing: 0xC0,
        flags: 10,
    },

    TurnTrack {
        normal_track: 3,
        short_track: 7,
        target_facing: 0xE0,
        flags: 10,
    },

    TurnTrack {
        normal_track: 6,
        short_track: 8,
        target_facing: 0x00,
        flags: 15,
    },

    TurnTrack {
        normal_track: 2,
        short_track: 0,
        target_facing: 0x20,
        flags: 0,
    },

    TurnTrack {
        normal_track: 6,
        short_track: 8,
        target_facing: 0x40,
        flags: 8,
    },

    TurnTrack {
        normal_track: 5,
        short_track: 10,
        target_facing: 0x60,
        flags: 8,
    },

    TurnTrack {
        normal_track: 0,
        short_track: 0,
        target_facing: 0x80,
        flags: 0,
    },

    TurnTrack {
        normal_track: 0,
        short_track: 0,
        target_facing: 0xA0,
        flags: 0,
    },

    TurnTrack {
        normal_track: 0,
        short_track: 0,
        target_facing: 0xC0,
        flags: 0,
    },

    TurnTrack {
        normal_track: 5,
        short_track: 10,
        target_facing: 0xE0,
        flags: 15,
    },

    TurnTrack {
        normal_track: 4,
        short_track: 9,
        target_facing: 0x00,
        flags: 15,
    },

    TurnTrack {
        normal_track: 3,
        short_track: 7,
        target_facing: 0x20,
        flags: 15,
    },

    TurnTrack {
        normal_track: 1,
        short_track: 0,
        target_facing: 0x40,
        flags: 3,
    },

    TurnTrack {
        normal_track: 3,
        short_track: 7,
        target_facing: 0x60,
        flags: 11,
    },

    TurnTrack {
        normal_track: 4,
        short_track: 9,
        target_facing: 0x80,
        flags: 11,
    },

    TurnTrack {
        normal_track: 0,
        short_track: 0,
        target_facing: 0xA0,
        flags: 0,
    },

    TurnTrack {
        normal_track: 0,
        short_track: 0,
        target_facing: 0xC0,
        flags: 0,
    },

    TurnTrack {
        normal_track: 0,
        short_track: 0,
        target_facing: 0xE0,
        flags: 0,
    },

    TurnTrack {
        normal_track: 0,
        short_track: 0,
        target_facing: 0x00,
        flags: 0,
    },

    TurnTrack {
        normal_track: 5,
        short_track: 10,
        target_facing: 0x20,
        flags: 12,
    },

    TurnTrack {
        normal_track: 6,
        short_track: 8,
        target_facing: 0x40,
        flags: 12,
    },

    TurnTrack {
        normal_track: 2,
        short_track: 0,
        target_facing: 0x60,
        flags: 4,
    },

    TurnTrack {
        normal_track: 6,
        short_track: 8,
        target_facing: 0x80,
        flags: 11,
    },

    TurnTrack {
        normal_track: 5,
        short_track: 10,
        target_facing: 0xA0,
        flags: 11,
    },

    TurnTrack {
        normal_track: 0,
        short_track: 0,
        target_facing: 0xC0,
        flags: 0,
    },

    TurnTrack {
        normal_track: 0,
        short_track: 0,
        target_facing: 0xE0,
        flags: 0,
    },

    TurnTrack {
        normal_track: 0,
        short_track: 0,
        target_facing: 0x00,
        flags: 0,
    },

    TurnTrack {
        normal_track: 0,
        short_track: 0,
        target_facing: 0x20,
        flags: 0,
    },

    TurnTrack {
        normal_track: 4,
        short_track: 9,
        target_facing: 0x40,
        flags: 12,
    },

    TurnTrack {
        normal_track: 3,
        short_track: 7,
        target_facing: 0x60,
        flags: 12,
    },

    TurnTrack {
        normal_track: 1,
        short_track: 0,
        target_facing: 0x80,
        flags: 4,
    },

    TurnTrack {
        normal_track: 3,
        short_track: 7,
        target_facing: 0xA0,
        flags: 14,
    },

    TurnTrack {
        normal_track: 4,
        short_track: 9,
        target_facing: 0xC0,
        flags: 14,
    },

    TurnTrack {
        normal_track: 0,
        short_track: 0,
        target_facing: 0xE0,
        flags: 0,
    },

    TurnTrack {
        normal_track: 0,
        short_track: 0,
        target_facing: 0x00,
        flags: 0,
    },

    TurnTrack {
        normal_track: 0,
        short_track: 0,
        target_facing: 0x20,
        flags: 0,
    },

    TurnTrack {
        normal_track: 0,
        short_track: 0,
        target_facing: 0x40,
        flags: 0,
    },

    TurnTrack {
        normal_track: 5,
        short_track: 10,
        target_facing: 0x60,
        flags: 9,
    },

    TurnTrack {
        normal_track: 6,
        short_track: 8,
        target_facing: 0x80,
        flags: 9,
    },

    TurnTrack {
        normal_track: 2,
        short_track: 0,
        target_facing: 0xA0,
        flags: 1,
    },

    TurnTrack {
        normal_track: 6,
        short_track: 8,
        target_facing: 0xC0,
        flags: 14,
    },

    TurnTrack {
        normal_track: 5,
        short_track: 10,
        target_facing: 0xE0,
        flags: 14,
    },

    TurnTrack {
        normal_track: 4,
        short_track: 9,
        target_facing: 0x00,
        flags: 13,
    },

    TurnTrack {
        normal_track: 0,
        short_track: 0,
        target_facing: 0x20,
        flags: 0,
    },

    TurnTrack {
        normal_track: 0,
        short_track: 0,
        target_facing: 0x40,
        flags: 0,
    },

    TurnTrack {
        normal_track: 0,
        short_track: 0,
        target_facing: 0x60,
        flags: 0,
    },

    TurnTrack {
        normal_track: 4,
        short_track: 9,
        target_facing: 0x80,
        flags: 9,
    },

    TurnTrack {
        normal_track: 3,
        short_track: 7,
        target_facing: 0xA0,
        flags: 9,
    },

    TurnTrack {
        normal_track: 1,
        short_track: 0,
        target_facing: 0xC0,
        flags: 1,
    },

    TurnTrack {
        normal_track: 3,
        short_track: 7,
        target_facing: 0xE0,
        flags: 13,
    },

    TurnTrack {
        normal_track: 6,
        short_track: 8,
        target_facing: 0x00,
        flags: 13,
    },

    TurnTrack {
        normal_track: 5,
        short_track: 10,
        target_facing: 0x20,
        flags: 13,
    },

    TurnTrack {
        normal_track: 0,
        short_track: 0,
        target_facing: 0x40,
        flags: 0,
    },

    TurnTrack {
        normal_track: 0,
        short_track: 0,
        target_facing: 0x60,
        flags: 0,
    },

    TurnTrack {
        normal_track: 0,
        short_track: 0,
        target_facing: 0x80,
        flags: 0,
    },

    TurnTrack {
        normal_track: 5,
        short_track: 10,
        target_facing: 0xA0,
        flags: 10,
    },

    TurnTrack {
        normal_track: 6,
        short_track: 8,
        target_facing: 0xC0,
        flags: 10,
    },

    TurnTrack {
        normal_track: 2,
        short_track: 0,
        target_facing: 0xE0,
        flags: 2,
    },

    TurnTrack {
        normal_track: 11,
        short_track: 11,
        target_facing: 0xA0,
        flags: 0,
    },

    TurnTrack {
        normal_track: 12,
        short_track: 12,
        target_facing: 0xA0,
        flags: 0,
    },

    TurnTrack {
        normal_track: 13,
        short_track: 13,
        target_facing: 0xA0,
        flags: 0,
    },

    TurnTrack {
        normal_track: 14,
        short_track: 14,
        target_facing: 0x20,
        flags: 0,
    },

    TurnTrack {
        normal_track: 14,
        short_track: 14,
        target_facing: 0x60,
        flags: 4,
    },

    TurnTrack {
        normal_track: 14,
        short_track: 14,
        target_facing: 0xA0,
        flags: 1,
    },

    TurnTrack {
        normal_track: 14,
        short_track: 14,
        target_facing: 0xE0,
        flags: 2,
    },

    TurnTrack {
        normal_track: 15,
        short_track: 15,
        target_facing: 0xC0,
        flags: 0,
    },
];

pub const RAW_TRACKS: [RawTrack; 16] = [

    RawTrack {
        points_start: 0,
        points_count: 0,
        entry_index: 192,
        chain_index: 0,
        occupation_handoff_point_index: 0,
    },

    RawTrack {
        points_start: 0,
        points_count: 23,
        entry_index: 0,
        chain_index: -1,
        occupation_handoff_point_index: -1,
    },

    RawTrack {
        points_start: 23,
        points_count: 31,
        entry_index: 0,
        chain_index: -1,
        occupation_handoff_point_index: -1,
    },

    RawTrack {
        points_start: 54,
        points_count: 54,
        entry_index: 12,
        chain_index: 37,
        occupation_handoff_point_index: 22,
    },

    RawTrack {
        points_start: 108,
        points_count: 38,
        entry_index: 11,
        chain_index: 26,
        occupation_handoff_point_index: 19,
    },

    RawTrack {
        points_start: 146,
        points_count: 61,
        entry_index: 15,
        chain_index: 45,
        occupation_handoff_point_index: 31,
    },

    RawTrack {
        points_start: 207,
        points_count: 56,
        entry_index: 16,
        chain_index: 44,
        occupation_handoff_point_index: 27,
    },

    RawTrack {
        points_start: 263,
        points_count: 27,
        entry_index: 0,
        chain_index: -1,
        occupation_handoff_point_index: -1,
    },

    RawTrack {
        points_start: 290,
        points_count: 21,
        entry_index: 0,
        chain_index: -1,
        occupation_handoff_point_index: -1,
    },

    RawTrack {
        points_start: 311,
        points_count: 30,
        entry_index: 0,
        chain_index: -1,
        occupation_handoff_point_index: -1,
    },

    RawTrack {
        points_start: 341,
        points_count: 27,
        entry_index: 0,
        chain_index: -1,
        occupation_handoff_point_index: -1,
    },

    RawTrack {
        points_start: 368,
        points_count: 13,
        entry_index: 0,
        chain_index: -1,
        occupation_handoff_point_index: -1,
    },

    RawTrack {
        points_start: 381,
        points_count: 12,
        entry_index: 0,
        chain_index: -1,
        occupation_handoff_point_index: -1,
    },

    RawTrack {
        points_start: 393,
        points_count: 68,
        entry_index: 0,
        chain_index: -1,
        occupation_handoff_point_index: -1,
    },

    RawTrack {
        points_start: 461,
        points_count: 15,
        entry_index: 0,
        chain_index: -1,
        occupation_handoff_point_index: -1,
    },

    RawTrack {
        points_start: 476,
        points_count: 16,
        entry_index: 0,
        chain_index: -1,
        occupation_handoff_point_index: -1,
    },
];

const TRACK1_POINTS: [TrackPoint; 23] = [
    TrackPoint {
        x: 0,
        y: 245,
        facing: 0,
    },
    TrackPoint {
        x: 0,
        y: 234,
        facing: 0,
    },
    TrackPoint {
        x: 0,
        y: 223,
        facing: 0,
    },
    TrackPoint {
        x: 0,
        y: 212,
        facing: 0,
    },
    TrackPoint {
        x: 0,
        y: 201,
        facing: 0,
    },
    TrackPoint {
        x: 0,
        y: 190,
        facing: 0,
    },
    TrackPoint {
        x: 0,
        y: 179,
        facing: 0,
    },
    TrackPoint {
        x: 0,
        y: 168,
        facing: 0,
    },
    TrackPoint {
        x: 0,
        y: 157,
        facing: 0,
    },
    TrackPoint {
        x: 0,
        y: 146,
        facing: 0,
    },
    TrackPoint {
        x: 0,
        y: 135,
        facing: 0,
    },
    TrackPoint {
        x: 0,
        y: 124,
        facing: 0,
    },
    TrackPoint {
        x: 0,
        y: 113,
        facing: 0,
    },
    TrackPoint {
        x: 0,
        y: 102,
        facing: 0,
    },
    TrackPoint {
        x: 0,
        y: 91,
        facing: 0,
    },
    TrackPoint {
        x: 0,
        y: 80,
        facing: 0,
    },
    TrackPoint {
        x: 0,
        y: 69,
        facing: 0,
    },
    TrackPoint {
        x: 0,
        y: 58,
        facing: 0,
    },
    TrackPoint {
        x: 0,
        y: 47,
        facing: 0,
    },
    TrackPoint {
        x: 0,
        y: 36,
        facing: 0,
    },
    TrackPoint {
        x: 0,
        y: 25,
        facing: 0,
    },
    TrackPoint {
        x: 0,
        y: 14,
        facing: 0,
    },
    TrackPoint {
        x: 0,
        y: 3,
        facing: 0,
    },
];

const TRACK2_POINTS: [TrackPoint; 31] = [
    TrackPoint {
        x: -248,
        y: 248,
        facing: 32,
    },
    TrackPoint {
        x: -240,
        y: 240,
        facing: 32,
    },
    TrackPoint {
        x: -232,
        y: 232,
        facing: 32,
    },
    TrackPoint {
        x: -224,
        y: 224,
        facing: 32,
    },
    TrackPoint {
        x: -216,
        y: 216,
        facing: 32,
    },
    TrackPoint {
        x: -208,
        y: 208,
        facing: 32,
    },
    TrackPoint {
        x: -200,
        y: 200,
        facing: 32,
    },
    TrackPoint {
        x: -192,
        y: 192,
        facing: 32,
    },
    TrackPoint {
        x: -184,
        y: 184,
        facing: 32,
    },
    TrackPoint {
        x: -176,
        y: 176,
        facing: 32,
    },
    TrackPoint {
        x: -168,
        y: 168,
        facing: 32,
    },
    TrackPoint {
        x: -160,
        y: 160,
        facing: 32,
    },
    TrackPoint {
        x: -152,
        y: 152,
        facing: 32,
    },
    TrackPoint {
        x: -144,
        y: 144,
        facing: 32,
    },
    TrackPoint {
        x: -136,
        y: 136,
        facing: 32,
    },
    TrackPoint {

        x: -129,
        y: 129,
        facing: 32,
    },
    TrackPoint {
        x: -120,
        y: 120,
        facing: 32,
    },
    TrackPoint {
        x: -112,
        y: 112,
        facing: 32,
    },
    TrackPoint {
        x: -104,
        y: 104,
        facing: 32,
    },
    TrackPoint {
        x: -96,
        y: 96,
        facing: 32,
    },
    TrackPoint {
        x: -88,
        y: 88,
        facing: 32,
    },
    TrackPoint {
        x: -80,
        y: 80,
        facing: 32,
    },
    TrackPoint {
        x: -72,
        y: 72,
        facing: 32,
    },
    TrackPoint {
        x: -64,
        y: 64,
        facing: 32,
    },
    TrackPoint {
        x: -56,
        y: 56,
        facing: 32,
    },
    TrackPoint {
        x: -48,
        y: 48,
        facing: 32,
    },
    TrackPoint {
        x: -40,
        y: 40,
        facing: 32,
    },
    TrackPoint {
        x: -32,
        y: 32,
        facing: 32,
    },
    TrackPoint {
        x: -24,
        y: 24,
        facing: 32,
    },
    TrackPoint {
        x: -16,
        y: 16,
        facing: 32,
    },
    TrackPoint {
        x: -8,
        y: 8,
        facing: 32,
    },
];

const TRACK3_POINTS: [TrackPoint; 54] = [

    TrackPoint {
        x: -256,
        y: 501,
        facing: 0,
    },
    TrackPoint {
        x: -256,
        y: 490,
        facing: 0,
    },
    TrackPoint {
        x: -256,
        y: 479,
        facing: 0,
    },
    TrackPoint {
        x: -256,
        y: 468,
        facing: 0,
    },
    TrackPoint {
        x: -256,
        y: 457,
        facing: 0,
    },
    TrackPoint {
        x: -256,
        y: 446,
        facing: 0,
    },
    TrackPoint {
        x: -256,
        y: 435,
        facing: 0,
    },
    TrackPoint {
        x: -256,
        y: 424,
        facing: 0,
    },
    TrackPoint {
        x: -256,
        y: 413,
        facing: 0,
    },
    TrackPoint {
        x: -256,
        y: 402,
        facing: 0,
    },
    TrackPoint {
        x: -256,
        y: 391,
        facing: 0,
    },
    TrackPoint {
        x: -256,
        y: 383,
        facing: 0,
    },
    TrackPoint {
        x: -256,
        y: 373,
        facing: 0,
    },
    TrackPoint {
        x: -256,
        y: 363,
        facing: 0,
    },

    TrackPoint {
        x: -254,
        y: 352,
        facing: 1,
    },
    TrackPoint {
        x: -252,
        y: 341,
        facing: 3,
    },
    TrackPoint {
        x: -250,
        y: 332,
        facing: 4,
    },
    TrackPoint {
        x: -248,
        y: 321,
        facing: 5,
    },
    TrackPoint {
        x: -245,
        y: 311,
        facing: 7,
    },
    TrackPoint {
        x: -241,
        y: 302,
        facing: 8,
    },
    TrackPoint {
        x: -237,
        y: 292,
        facing: 9,
    },
    TrackPoint {
        x: -233,
        y: 282,
        facing: 11,
    },
    TrackPoint {
        x: -229,
        y: 272,
        facing: 12,
    },
    TrackPoint {
        x: -225,
        y: 263,
        facing: 13,
    },
    TrackPoint {
        x: -220,
        y: 252,
        facing: 15,
    },
    TrackPoint {
        x: -216,
        y: 243,
        facing: 16,
    },
    TrackPoint {
        x: -212,
        y: 236,
        facing: 17,
    },
    TrackPoint {
        x: -206,
        y: 224,
        facing: 19,
    },
    TrackPoint {
        x: -202,
        y: 215,
        facing: 20,
    },
    TrackPoint {
        x: -195,
        y: 207,
        facing: 21,
    },
    TrackPoint {
        x: -190,
        y: 198,
        facing: 23,
    },
    TrackPoint {
        x: -183,
        y: 186,
        facing: 24,
    },
    TrackPoint {
        x: -179,
        y: 176,
        facing: 25,
    },
    TrackPoint {
        x: -168,
        y: 168,
        facing: 27,
    },
    TrackPoint {
        x: -160,
        y: 160,
        facing: 28,
    },
    TrackPoint {
        x: -152,
        y: 152,
        facing: 29,
    },
    TrackPoint {
        x: -144,
        y: 144,
        facing: 31,
    },

    TrackPoint {
        x: -136,
        y: 136,
        facing: 32,
    },
    TrackPoint {
        x: -129,
        y: 129,
        facing: 32,
    },
    TrackPoint {
        x: -120,
        y: 120,
        facing: 32,
    },
    TrackPoint {
        x: -112,
        y: 112,
        facing: 32,
    },
    TrackPoint {
        x: -104,
        y: 104,
        facing: 32,
    },
    TrackPoint {
        x: -96,
        y: 96,
        facing: 32,
    },
    TrackPoint {
        x: -88,
        y: 88,
        facing: 32,
    },
    TrackPoint {
        x: -80,
        y: 80,
        facing: 32,
    },
    TrackPoint {
        x: -72,
        y: 72,
        facing: 32,
    },
    TrackPoint {
        x: -64,
        y: 64,
        facing: 32,
    },
    TrackPoint {
        x: -56,
        y: 56,
        facing: 32,
    },
    TrackPoint {
        x: -48,
        y: 48,
        facing: 32,
    },
    TrackPoint {
        x: -40,
        y: 40,
        facing: 32,
    },
    TrackPoint {
        x: -32,
        y: 32,
        facing: 32,
    },
    TrackPoint {
        x: -24,
        y: 24,
        facing: 32,
    },
    TrackPoint {
        x: -16,
        y: 16,
        facing: 32,
    },
    TrackPoint {
        x: -8,
        y: 8,
        facing: 32,
    },
];

const TRACK4_POINTS: [TrackPoint; 38] = [

    TrackPoint {
        x: -256,
        y: 245,
        facing: 0,
    },
    TrackPoint {
        x: -256,
        y: 235,
        facing: 0,
    },
    TrackPoint {
        x: -256,
        y: 224,
        facing: 0,
    },
    TrackPoint {
        x: -256,
        y: 213,
        facing: 0,
    },
    TrackPoint {
        x: -255,
        y: 203,
        facing: 0,
    },
    TrackPoint {
        x: -253,
        y: 192,
        facing: 0,
    },

    TrackPoint {
        x: -251,
        y: 181,
        facing: 1,
    },
    TrackPoint {
        x: -249,
        y: 171,
        facing: 1,
    },
    TrackPoint {
        x: -246,
        y: 160,
        facing: 2,
    },
    TrackPoint {
        x: -243,
        y: 149,
        facing: 3,
    },
    TrackPoint {
        x: -240,
        y: 139,
        facing: 4,
    },
    TrackPoint {
        x: -236,
        y: 127,
        facing: 5,
    },
    TrackPoint {
        x: -232,
        y: 117,
        facing: 8,
    },
    TrackPoint {
        x: -228,
        y: 109,
        facing: 12,
    },
    TrackPoint {
        x: -222,
        y: 99,
        facing: 16,
    },
    TrackPoint {
        x: -219,
        y: 90,
        facing: 20,
    },
    TrackPoint {
        x: -213,
        y: 82,
        facing: 23,
    },
    TrackPoint {
        x: -206,
        y: 72,
        facing: 27,
    },
    TrackPoint {
        x: -201,
        y: 64,
        facing: 32,
    },
    TrackPoint {
        x: -195,
        y: 56,
        facing: 36,
    },
    TrackPoint {
        x: -186,
        y: 48,
        facing: 39,
    },
    TrackPoint {
        x: -177,
        y: 43,
        facing: 43,
    },
    TrackPoint {
        x: -168,
        y: 36,
        facing: 47,
    },
    TrackPoint {
        x: -160,
        y: 32,
        facing: 51,
    },
    TrackPoint {
        x: -147,
        y: 27,
        facing: 54,
    },
    TrackPoint {
        x: -135,
        y: 23,
        facing: 57,
    },
    TrackPoint {
        x: -126,
        y: 20,
        facing: 60,
    },
    TrackPoint {
        x: -113,
        y: 17,
        facing: 62,
    },
    TrackPoint {
        x: -104,
        y: 13,
        facing: 63,
    },

    TrackPoint {
        x: -94,
        y: 9,
        facing: 64,
    },
    TrackPoint {
        x: -84,
        y: 6,
        facing: 64,
    },
    TrackPoint {
        x: -75,
        y: 4,
        facing: 66,
    },
    TrackPoint {
        x: -64,
        y: 3,
        facing: 64,
    },
    TrackPoint {
        x: -53,
        y: 2,
        facing: 64,
    },
    TrackPoint {
        x: -43,
        y: 1,
        facing: 64,
    },
    TrackPoint {
        x: -32,
        y: 0,
        facing: 64,
    },
    TrackPoint {
        x: -21,
        y: 0,
        facing: 64,
    },
    TrackPoint {
        x: -11,
        y: 0,
        facing: 64,
    },
];

const TRACK5_POINTS: [TrackPoint; 61] = [
    TrackPoint {
        x: -504,
        y: -8,
        facing: 32,
    },
    TrackPoint {
        x: -496,
        y: -16,
        facing: 32,
    },
    TrackPoint {
        x: -488,
        y: -24,
        facing: 32,
    },
    TrackPoint {
        x: -480,
        y: -32,
        facing: 32,
    },
    TrackPoint {
        x: -472,
        y: -40,
        facing: 32,
    },
    TrackPoint {
        x: -464,
        y: -48,
        facing: 32,
    },
    TrackPoint {
        x: -456,
        y: -56,
        facing: 32,
    },
    TrackPoint {
        x: -448,
        y: -64,
        facing: 32,
    },
    TrackPoint {
        x: -440,
        y: -72,
        facing: 32,
    },
    TrackPoint {
        x: -432,
        y: -80,
        facing: 32,
    },
    TrackPoint {
        x: -424,
        y: -88,
        facing: 32,
    },
    TrackPoint {
        x: -416,
        y: -96,
        facing: 32,
    },
    TrackPoint {
        x: -408,
        y: -104,
        facing: 32,
    },
    TrackPoint {
        x: -400,
        y: -112,
        facing: 32,
    },
    TrackPoint {
        x: -392,
        y: -120,
        facing: 32,
    },
    TrackPoint {
        x: -385,
        y: -127,
        facing: 32,
    },
    TrackPoint {
        x: -376,
        y: -136,
        facing: 32,
    },
    TrackPoint {
        x: -368,
        y: -143,
        facing: 32,
    },
    TrackPoint {
        x: -361,
        y: -150,
        facing: 32,
    },
    TrackPoint {
        x: -353,
        y: -158,
        facing: 32,
    },
    TrackPoint {
        x: -344,
        y: -166,
        facing: 32,
    },
    TrackPoint {
        x: -336,
        y: -173,
        facing: 35,
    },
    TrackPoint {
        x: -329,
        y: -181,
        facing: 38,
    },
    TrackPoint {
        x: -322,
        y: -188,
        facing: 41,
    },
    TrackPoint {
        x: -316,
        y: -194,
        facing: 44,
    },
    TrackPoint {
        x: -306,
        y: -199,
        facing: 47,
    },
    TrackPoint {
        x: -296,
        y: -204,
        facing: 50,
    },
    TrackPoint {
        x: -288,
        y: -208,
        facing: 53,
    },
    TrackPoint {
        x: -277,
        y: -211,
        facing: 56,
    },
    TrackPoint {
        x: -267,
        y: -212,
        facing: 59,
    },
    TrackPoint {
        x: -256,
        y: -213,
        facing: 62,
    },
    TrackPoint {
        x: -245,
        y: -212,
        facing: 66,
    },
    TrackPoint {
        x: -235,
        y: -211,
        facing: 69,
    },
    TrackPoint {
        x: -225,
        y: -208,
        facing: 72,
    },
    TrackPoint {
        x: -216,
        y: -204,
        facing: 75,
    },
    TrackPoint {
        x: -208,
        y: -199,
        facing: 78,
    },
    TrackPoint {
        x: -198,
        y: -194,
        facing: 81,
    },
    TrackPoint {
        x: -188,
        y: -188,
        facing: 84,
    },
    TrackPoint {
        x: -181,
        y: -181,
        facing: 87,
    },
    TrackPoint {
        x: -176,
        y: -173,
        facing: 90,
    },
    TrackPoint {
        x: -168,
        y: -166,
        facing: 93,
    },
    TrackPoint {
        x: -160,
        y: -158,
        facing: 96,
    },
    TrackPoint {
        x: -152,
        y: -150,
        facing: 96,
    },
    TrackPoint {
        x: -144,
        y: -143,
        facing: 96,
    },
    TrackPoint {
        x: -136,
        y: -136,
        facing: 96,
    },
    TrackPoint {
        x: -129,
        y: -129,
        facing: 96,
    },
    TrackPoint {
        x: -120,
        y: -120,
        facing: 96,
    },
    TrackPoint {
        x: -112,
        y: -112,
        facing: 96,
    },
    TrackPoint {
        x: -104,
        y: -104,
        facing: 96,
    },
    TrackPoint {
        x: -96,
        y: -96,
        facing: 96,
    },
    TrackPoint {
        x: -88,
        y: -88,
        facing: 96,
    },
    TrackPoint {
        x: -80,
        y: -80,
        facing: 96,
    },
    TrackPoint {
        x: -72,
        y: -72,
        facing: 96,
    },
    TrackPoint {
        x: -64,
        y: -64,
        facing: 96,
    },
    TrackPoint {
        x: -56,
        y: -56,
        facing: 96,
    },
    TrackPoint {
        x: -48,
        y: -48,
        facing: 96,
    },
    TrackPoint {
        x: -40,
        y: -40,
        facing: 96,
    },
    TrackPoint {
        x: -32,
        y: -32,
        facing: 96,
    },
    TrackPoint {
        x: -24,
        y: -24,
        facing: 96,
    },
    TrackPoint {
        x: -16,
        y: -16,
        facing: 96,
    },
    TrackPoint {
        x: -8,
        y: -8,
        facing: 96,
    },
];

const TRACK6_POINTS: [TrackPoint; 56] = [
    TrackPoint {
        x: -512,
        y: 256,
        facing: 32,
    },
    TrackPoint {
        x: -504,
        y: 248,
        facing: 32,
    },
    TrackPoint {
        x: -496,
        y: 240,
        facing: 32,
    },
    TrackPoint {
        x: -488,
        y: 232,
        facing: 32,
    },
    TrackPoint {
        x: -480,
        y: 224,
        facing: 32,
    },
    TrackPoint {
        x: -472,
        y: 216,
        facing: 32,
    },
    TrackPoint {
        x: -464,
        y: 208,
        facing: 32,
    },
    TrackPoint {
        x: -456,
        y: 200,
        facing: 32,
    },
    TrackPoint {
        x: -448,
        y: 192,
        facing: 32,
    },
    TrackPoint {
        x: -440,
        y: 184,
        facing: 32,
    },
    TrackPoint {
        x: -432,
        y: 176,
        facing: 32,
    },
    TrackPoint {
        x: -424,
        y: 168,
        facing: 32,
    },
    TrackPoint {
        x: -416,
        y: 160,
        facing: 32,
    },
    TrackPoint {
        x: -408,
        y: 152,
        facing: 32,
    },
    TrackPoint {
        x: -400,
        y: 144,
        facing: 32,
    },
    TrackPoint {
        x: -392,
        y: 136,
        facing: 32,
    },
    TrackPoint {
        x: -385,
        y: 129,
        facing: 32,
    },
    TrackPoint {
        x: -376,
        y: 120,
        facing: 32,
    },
    TrackPoint {
        x: -368,
        y: 112,
        facing: 32,
    },
    TrackPoint {
        x: -360,
        y: 104,
        facing: 32,
    },
    TrackPoint {
        x: -352,
        y: 96,
        facing: 32,
    },
    TrackPoint {
        x: -344,
        y: 88,
        facing: 32,
    },
    TrackPoint {
        x: -338,
        y: 85,
        facing: 32,
    },
    TrackPoint {
        x: -328,
        y: 78,
        facing: 35,
    },
    TrackPoint {
        x: -320,
        y: 72,
        facing: 37,
    },
    TrackPoint {
        x: -311,
        y: 66,
        facing: 40,
    },
    TrackPoint {
        x: -302,
        y: 59,
        facing: 43,
    },
    TrackPoint {
        x: -294,
        y: 55,
        facing: 45,
    },
    TrackPoint {
        x: -285,
        y: 50,
        facing: 48,
    },
    TrackPoint {
        x: -277,
        y: 43,
        facing: 51,
    },
    TrackPoint {
        x: -267,
        y: 38,
        facing: 53,
    },
    TrackPoint {
        x: -258,
        y: 34,
        facing: 56,
    },
    TrackPoint {
        x: -248,
        y: 28,
        facing: 59,
    },
    TrackPoint {
        x: -238,
        y: 25,
        facing: 61,
    },
    TrackPoint {
        x: -229,
        y: 21,
        facing: 64,
    },
    TrackPoint {
        x: -218,
        y: 17,
        facing: 64,
    },
    TrackPoint {
        x: -208,
        y: 14,
        facing: 64,
    },
    TrackPoint {
        x: -199,
        y: 11,
        facing: 64,
    },
    TrackPoint {
        x: -189,
        y: 9,
        facing: 64,
    },
    TrackPoint {
        x: -178,
        y: 7,
        facing: 64,
    },
    TrackPoint {
        x: -169,
        y: 5,
        facing: 64,
    },
    TrackPoint {
        x: -158,
        y: 3,
        facing: 64,
    },
    TrackPoint {
        x: -147,
        y: 1,
        facing: 64,
    },
    TrackPoint {
        x: -137,
        y: 0,
        facing: 64,
    },
    TrackPoint {
        x: -129,
        y: 0,
        facing: 64,
    },
    TrackPoint {
        x: -117,
        y: 0,
        facing: 64,
    },
    TrackPoint {
        x: -107,
        y: 0,
        facing: 64,
    },
    TrackPoint {
        x: -96,
        y: 0,
        facing: 64,
    },
    TrackPoint {
        x: -85,
        y: 0,
        facing: 64,
    },
    TrackPoint {
        x: -75,
        y: 0,
        facing: 64,
    },
    TrackPoint {
        x: -64,
        y: 0,
        facing: 64,
    },
    TrackPoint {
        x: -53,
        y: 0,
        facing: 64,
    },
    TrackPoint {
        x: -43,
        y: 0,
        facing: 64,
    },
    TrackPoint {
        x: -32,
        y: 0,
        facing: 64,
    },
    TrackPoint {
        x: -21,
        y: 0,
        facing: 64,
    },
    TrackPoint {
        x: -11,
        y: 0,
        facing: 64,
    },
];

const TRACK7_POINTS: [TrackPoint; 27] = [
    TrackPoint {
        x: -1,
        y: 6,
        facing: 0,
    },
    TrackPoint {
        x: -2,
        y: 12,
        facing: 4,
    },
    TrackPoint {
        x: -4,
        y: 17,
        facing: 8,
    },
    TrackPoint {
        x: -6,
        y: 24,
        facing: 12,
    },
    TrackPoint {
        x: -10,
        y: 31,
        facing: 16,
    },
    TrackPoint {
        x: -13,
        y: 36,
        facing: 19,
    },
    TrackPoint {
        x: -16,
        y: 43,
        facing: 22,
    },
    TrackPoint {
        x: -3,
        y: 48,
        facing: 23,
    },
    TrackPoint {
        x: -21,
        y: 53,
        facing: 24,
    },
    TrackPoint {
        x: -24,
        y: 56,
        facing: 25,
    },
    TrackPoint {
        x: -26,
        y: 60,
        facing: 26,
    },
    TrackPoint {
        x: -29,
        y: 64,
        facing: 27,
    },
    TrackPoint {
        x: -32,
        y: 67,
        facing: 28,
    },
    TrackPoint {
        x: -35,
        y: 70,
        facing: 29,
    },
    TrackPoint {
        x: -33,
        y: 67,
        facing: 30,
    },
    TrackPoint {
        x: -31,
        y: 64,
        facing: 30,
    },
    TrackPoint {
        x: -29,
        y: 60,
        facing: 30,
    },
    TrackPoint {
        x: -27,
        y: 56,
        facing: 30,
    },
    TrackPoint {
        x: -25,
        y: 53,
        facing: 31,
    },
    TrackPoint {
        x: -23,
        y: 48,
        facing: 31,
    },
    TrackPoint {
        x: -21,
        y: 43,
        facing: 31,
    },
    TrackPoint {
        x: -19,
        y: 36,
        facing: 31,
    },
    TrackPoint {
        x: -15,
        y: 31,
        facing: 31,
    },
    TrackPoint {
        x: -12,
        y: 24,
        facing: 32,
    },
    TrackPoint {
        x: -9,
        y: 17,
        facing: 32,
    },
    TrackPoint {
        x: -6,
        y: 12,
        facing: 32,
    },
    TrackPoint {
        x: -3,
        y: 6,
        facing: 32,
    },
];

const TRACK8_POINTS: [TrackPoint; 21] = [
    TrackPoint {
        x: -4,
        y: 3,
        facing: 32,
    },
    TrackPoint {
        x: -9,
        y: 6,
        facing: 36,
    },
    TrackPoint {
        x: -15,
        y: 10,
        facing: 40,
    },
    TrackPoint {
        x: -21,
        y: 12,
        facing: 44,
    },
    TrackPoint {
        x: -28,
        y: 13,
        facing: 46,
    },
    TrackPoint {
        x: -36,
        y: 14,
        facing: 48,
    },
    TrackPoint {
        x: -43,
        y: 15,
        facing: 50,
    },
    TrackPoint {
        x: -48,
        y: 16,
        facing: 52,
    },
    TrackPoint {
        x: -55,
        y: 17,
        facing: 54,
    },
    TrackPoint {
        x: -62,
        y: 18,
        facing: 56,
    },
    TrackPoint {
        x: -64,
        y: 17,
        facing: 58,
    },
    TrackPoint {
        x: -62,
        y: 16,
        facing: 60,
    },
    TrackPoint {
        x: -55,
        y: 14,
        facing: 62,
    },
    TrackPoint {
        x: -49,
        y: 12,
        facing: 64,
    },
    TrackPoint {
        x: -43,
        y: 10,
        facing: 64,
    },
    TrackPoint {
        x: -38,
        y: 8,
        facing: 64,
    },
    TrackPoint {
        x: -30,
        y: 6,
        facing: 64,
    },
    TrackPoint {
        x: -23,
        y: 4,
        facing: 64,
    },
    TrackPoint {
        x: -17,
        y: 2,
        facing: 64,
    },
    TrackPoint {
        x: -11,
        y: 1,
        facing: 64,
    },
    TrackPoint {
        x: -7,
        y: 0,
        facing: 64,
    },
];

const TRACK9_POINTS: [TrackPoint; 30] = [
    TrackPoint {
        x: 2,
        y: -11,
        facing: 0,
    },
    TrackPoint {
        x: 4,
        y: -21,
        facing: 2,
    },
    TrackPoint {
        x: 6,
        y: -32,
        facing: 4,
    },
    TrackPoint {
        x: 9,
        y: -43,
        facing: 6,
    },
    TrackPoint {
        x: 12,
        y: -50,
        facing: 9,
    },
    TrackPoint {
        x: 15,
        y: -56,
        facing: 11,
    },
    TrackPoint {
        x: 18,
        y: -64,
        facing: 13,
    },
    TrackPoint {
        x: 21,
        y: -72,
        facing: 16,
    },
    TrackPoint {
        x: 18,
        y: -64,
        facing: 18,
    },
    TrackPoint {
        x: 14,
        y: -56,
        facing: 20,
    },
    TrackPoint {
        x: 10,
        y: -50,
        facing: 22,
    },
    TrackPoint {
        x: 4,
        y: -43,
        facing: 24,
    },
    TrackPoint {
        x: 0,
        y: -34,
        facing: 26,
    },
    TrackPoint {
        x: -8,
        y: -23,
        facing: 28,
    },
    TrackPoint {
        x: -14,
        y: -18,
        facing: 30,
    },
    TrackPoint {
        x: -21,
        y: -11,
        facing: 32,
    },
    TrackPoint {
        x: -31,
        y: -3,
        facing: 34,
    },
    TrackPoint {
        x: -40,
        y: 2,
        facing: 36,
    },
    TrackPoint {
        x: -46,
        y: 7,
        facing: 39,
    },
    TrackPoint {
        x: -53,
        y: 11,
        facing: 41,
    },
    TrackPoint {
        x: -59,
        y: 16,
        facing: 43,
    },
    TrackPoint {
        x: -66,
        y: 19,
        facing: 45,
    },
    TrackPoint {
        x: -73,
        y: 21,
        facing: 48,
    },
    TrackPoint {
        x: -66,
        y: 19,
        facing: 50,
    },
    TrackPoint {
        x: -59,
        y: 17,
        facing: 52,
    },
    TrackPoint {
        x: -52,
        y: 11,
        facing: 54,
    },
    TrackPoint {
        x: -44,
        y: 8,
        facing: 56,
    },
    TrackPoint {
        x: -33,
        y: 5,
        facing: 58,
    },
    TrackPoint {
        x: -21,
        y: 3,
        facing: 62,
    },
    TrackPoint {
        x: -11,
        y: 1,
        facing: 64,
    },
];

const TRACK10_POINTS: [TrackPoint; 27] = [
    TrackPoint {
        x: 11,
        y: -10,
        facing: 32,
    },
    TrackPoint {
        x: 21,
        y: -16,
        facing: 37,
    },
    TrackPoint {
        x: 32,
        y: -21,
        facing: 42,
    },
    TrackPoint {
        x: 43,
        y: -23,
        facing: 47,
    },
    TrackPoint {
        x: 50,
        y: -27,
        facing: 52,
    },
    TrackPoint {
        x: 56,
        y: -29,
        facing: 57,
    },
    TrackPoint {
        x: 64,
        y: -32,
        facing: 60,
    },
    TrackPoint {
        x: 56,
        y: -30,
        facing: 62,
    },
    TrackPoint {
        x: 50,
        y: -28,
        facing: 64,
    },
    TrackPoint {
        x: 42,
        y: -27,
        facing: 68,
    },
    TrackPoint {
        x: 30,
        y: -26,
        facing: 70,
    },
    TrackPoint {
        x: 21,
        y: -25,
        facing: 72,
    },
    TrackPoint {
        x: 11,
        y: -24,
        facing: 74,
    },
    TrackPoint {
        x: 0,
        y: -23,
        facing: 76,
    },
    TrackPoint {
        x: -11,
        y: -24,
        facing: 78,
    },
    TrackPoint {
        x: -21,
        y: -25,
        facing: 80,
    },
    TrackPoint {
        x: -32,
        y: -26,
        facing: 82,
    },
    TrackPoint {
        x: -43,
        y: -27,
        facing: 84,
    },
    TrackPoint {
        x: -50,
        y: -28,
        facing: 86,
    },
    TrackPoint {
        x: -59,
        y: -30,
        facing: 88,
    },
    TrackPoint {
        x: -64,
        y: -32,
        facing: 90,
    },
    TrackPoint {
        x: -59,
        y: -29,
        facing: 92,
    },
    TrackPoint {
        x: -50,
        y: -27,
        facing: 94,
    },
    TrackPoint {
        x: -43,
        y: -23,
        facing: 95,
    },
    TrackPoint {
        x: -32,
        y: -21,
        facing: 96,
    },
    TrackPoint {
        x: -21,
        y: -16,
        facing: 96,
    },
    TrackPoint {
        x: -11,
        y: -10,
        facing: 96,
    },
];

const TRACK11_POINTS: [TrackPoint; 13] = [
    TrackPoint {
        x: 0,
        y: 256,
        facing: 160,
    },
    TrackPoint {
        x: 8,
        y: 243,
        facing: 160,
    },
    TrackPoint {
        x: 16,
        y: 229,
        facing: 160,
    },
    TrackPoint {
        x: 24,
        y: 214,
        facing: 160,
    },
    TrackPoint {
        x: 32,
        y: 200,
        facing: 160,
    },
    TrackPoint {
        x: 40,
        y: 185,
        facing: 160,
    },
    TrackPoint {
        x: 48,
        y: 171,
        facing: 160,
    },
    TrackPoint {
        x: 56,
        y: 156,
        facing: 160,
    },
    TrackPoint {
        x: 64,
        y: 141,
        facing: 160,
    },
    TrackPoint {
        x: 72,
        y: 127,
        facing: 160,
    },
    TrackPoint {
        x: 80,
        y: 113,
        facing: 160,
    },
    TrackPoint {
        x: 88,
        y: 100,
        facing: 160,
    },
    TrackPoint {
        x: 96,
        y: 85,
        facing: 160,
    },
];

const TRACK12_POINTS: [TrackPoint; 12] = [
    TrackPoint {
        x: 96,
        y: -171,
        facing: 160,
    },
    TrackPoint {
        x: 88,
        y: -156,
        facing: 160,
    },
    TrackPoint {
        x: 80,
        y: -143,
        facing: 160,
    },
    TrackPoint {
        x: 72,
        y: -129,
        facing: 160,
    },
    TrackPoint {
        x: 64,
        y: -115,
        facing: 160,
    },
    TrackPoint {
        x: 56,
        y: -100,
        facing: 160,
    },
    TrackPoint {
        x: 48,
        y: -85,
        facing: 160,
    },
    TrackPoint {
        x: 40,
        y: -71,
        facing: 160,
    },
    TrackPoint {
        x: 32,
        y: -56,
        facing: 160,
    },
    TrackPoint {
        x: 24,
        y: -42,
        facing: 160,
    },
    TrackPoint {
        x: 16,
        y: -27,
        facing: 160,
    },
    TrackPoint {
        x: 8,
        y: -13,
        facing: 160,
    },
];

const TRACK13_POINTS: [TrackPoint; 68] = [
    TrackPoint {
        x: -670,
        y: -68,
        facing: 64,
    },
    TrackPoint {
        x: -660,
        y: -67,
        facing: 64,
    },
    TrackPoint {
        x: -650,
        y: -66,
        facing: 64,
    },
    TrackPoint {
        x: -639,
        y: -65,
        facing: 64,
    },
    TrackPoint {
        x: -630,
        y: -64,
        facing: 64,
    },
    TrackPoint {
        x: -620,
        y: -63,
        facing: 64,
    },
    TrackPoint {
        x: -610,
        y: -62,
        facing: 64,
    },
    TrackPoint {
        x: -600,
        y: -61,
        facing: 64,
    },
    TrackPoint {
        x: -590,
        y: -60,
        facing: 64,
    },
    TrackPoint {
        x: -580,
        y: -59,
        facing: 64,
    },
    TrackPoint {
        x: -570,
        y: -58,
        facing: 64,
    },
    TrackPoint {
        x: -560,
        y: -57,
        facing: 64,
    },
    TrackPoint {
        x: -550,
        y: -56,
        facing: 64,
    },
    TrackPoint {
        x: -540,
        y: -55,
        facing: 64,
    },
    TrackPoint {
        x: -530,
        y: -54,
        facing: 64,
    },
    TrackPoint {
        x: -520,
        y: -53,
        facing: 64,
    },
    TrackPoint {
        x: -510,
        y: -52,
        facing: 64,
    },
    TrackPoint {
        x: -500,
        y: -51,
        facing: 64,
    },
    TrackPoint {
        x: -490,
        y: -50,
        facing: 64,
    },
    TrackPoint {
        x: -480,
        y: -49,
        facing: 64,
    },
    TrackPoint {
        x: -470,
        y: -48,
        facing: 64,
    },
    TrackPoint {
        x: -460,
        y: -47,
        facing: 64,
    },
    TrackPoint {
        x: -450,
        y: -46,
        facing: 64,
    },
    TrackPoint {
        x: -440,
        y: -45,
        facing: 64,
    },
    TrackPoint {
        x: -430,
        y: -44,
        facing: 64,
    },
    TrackPoint {
        x: -420,
        y: -43,
        facing: 64,
    },
    TrackPoint {
        x: -410,
        y: -42,
        facing: 64,
    },
    TrackPoint {
        x: -400,
        y: -41,
        facing: 64,
    },
    TrackPoint {
        x: -390,
        y: -40,
        facing: 64,
    },
    TrackPoint {
        x: -380,
        y: -39,
        facing: 64,
    },
    TrackPoint {
        x: -370,
        y: -38,
        facing: 64,
    },
    TrackPoint {
        x: -360,
        y: -37,
        facing: 64,
    },
    TrackPoint {
        x: -350,
        y: -36,
        facing: 64,
    },
    TrackPoint {
        x: -340,
        y: -35,
        facing: 64,
    },
    TrackPoint {
        x: -330,
        y: -34,
        facing: 64,
    },
    TrackPoint {
        x: -320,
        y: -33,
        facing: 64,
    },
    TrackPoint {
        x: -310,
        y: -32,
        facing: 64,
    },
    TrackPoint {
        x: -300,
        y: -31,
        facing: 64,
    },
    TrackPoint {
        x: -290,
        y: -30,
        facing: 64,
    },
    TrackPoint {
        x: -280,
        y: -29,
        facing: 64,
    },
    TrackPoint {
        x: -270,
        y: -28,
        facing: 64,
    },
    TrackPoint {
        x: -260,
        y: -27,
        facing: 64,
    },
    TrackPoint {
        x: -250,
        y: -26,
        facing: 64,
    },
    TrackPoint {
        x: -240,
        y: -25,
        facing: 64,
    },
    TrackPoint {
        x: -230,
        y: -24,
        facing: 64,
    },
    TrackPoint {
        x: -220,
        y: -23,
        facing: 64,
    },
    TrackPoint {
        x: -210,
        y: -22,
        facing: 64,
    },
    TrackPoint {
        x: -200,
        y: -21,
        facing: 64,
    },
    TrackPoint {
        x: -190,
        y: -20,
        facing: 64,
    },
    TrackPoint {
        x: -180,
        y: -19,
        facing: 64,
    },
    TrackPoint {
        x: -170,
        y: -18,
        facing: 64,
    },
    TrackPoint {
        x: -160,
        y: -17,
        facing: 64,
    },
    TrackPoint {
        x: -150,
        y: -16,
        facing: 64,
    },
    TrackPoint {
        x: -140,
        y: -15,
        facing: 64,
    },
    TrackPoint {
        x: -130,
        y: -14,
        facing: 64,
    },
    TrackPoint {
        x: -120,
        y: -13,
        facing: 64,
    },
    TrackPoint {
        x: -110,
        y: -12,
        facing: 64,
    },
    TrackPoint {
        x: -100,
        y: -11,
        facing: 64,
    },
    TrackPoint {
        x: -90,
        y: -10,
        facing: 64,
    },
    TrackPoint {
        x: -80,
        y: -9,
        facing: 64,
    },
    TrackPoint {
        x: -70,
        y: -8,
        facing: 64,
    },
    TrackPoint {
        x: -60,
        y: -7,
        facing: 64,
    },
    TrackPoint {
        x: -50,
        y: -6,
        facing: 64,
    },
    TrackPoint {
        x: -40,
        y: -5,
        facing: 64,
    },
    TrackPoint {
        x: -30,
        y: -4,
        facing: 64,
    },
    TrackPoint {
        x: -20,
        y: -3,
        facing: 64,
    },
    TrackPoint {
        x: -10,
        y: -2,
        facing: 64,
    },
    TrackPoint {
        x: 0,
        y: -1,
        facing: 64,
    },
];

const TRACK14_POINTS: [TrackPoint; 15] = [
    TrackPoint {
        x: -120,
        y: 120,
        facing: 32,
    },
    TrackPoint {
        x: -112,
        y: 112,
        facing: 32,
    },
    TrackPoint {
        x: -104,
        y: 104,
        facing: 32,
    },
    TrackPoint {
        x: -96,
        y: 96,
        facing: 32,
    },
    TrackPoint {
        x: -88,
        y: 88,
        facing: 32,
    },
    TrackPoint {
        x: -80,
        y: 80,
        facing: 32,
    },
    TrackPoint {
        x: -72,
        y: 72,
        facing: 32,
    },
    TrackPoint {
        x: -64,
        y: 64,
        facing: 32,
    },
    TrackPoint {
        x: -56,
        y: 56,
        facing: 32,
    },
    TrackPoint {
        x: -48,
        y: 48,
        facing: 32,
    },
    TrackPoint {
        x: -40,
        y: 40,
        facing: 32,
    },
    TrackPoint {
        x: -32,
        y: 32,
        facing: 32,
    },
    TrackPoint {
        x: -24,
        y: 24,
        facing: 32,
    },
    TrackPoint {
        x: -16,
        y: 16,
        facing: 32,
    },
    TrackPoint {
        x: -8,
        y: 8,
        facing: 32,
    },
];

const TRACK15_POINTS: [TrackPoint; 16] = [
    TrackPoint {
        x: 128,
        y: -128,
        facing: 128,
    },
    TrackPoint {
        x: 124,
        y: -112,
        facing: 132,
    },
    TrackPoint {
        x: 119,
        y: -96,
        facing: 136,
    },
    TrackPoint {
        x: 115,
        y: -80,
        facing: 140,
    },
    TrackPoint {
        x: 111,
        y: -64,
        facing: 144,
    },
    TrackPoint {
        x: 106,
        y: -57,
        facing: 148,
    },
    TrackPoint {
        x: 101,
        y: -50,
        facing: 152,
    },
    TrackPoint {
        x: 96,
        y: -44,
        facing: 156,
    },
    TrackPoint {
        x: 91,
        y: -37,
        facing: 160,
    },
    TrackPoint {
        x: 84,
        y: -32,
        facing: 164,
    },
    TrackPoint {
        x: 77,
        y: -27,
        facing: 168,
    },
    TrackPoint {
        x: 70,
        y: -22,
        facing: 172,
    },
    TrackPoint {
        x: 64,
        y: -17,
        facing: 176,
    },
    TrackPoint {
        x: 48,
        y: -12,
        facing: 180,
    },
    TrackPoint {
        x: 32,
        y: -8,
        facing: 184,
    },
    TrackPoint {
        x: 16,
        y: -4,
        facing: 188,
    },
];

pub fn raw_track_points(track_index: u8) -> &'static [TrackPoint] {
    match track_index {
        1 => &TRACK1_POINTS,
        2 => &TRACK2_POINTS,
        3 => &TRACK3_POINTS,
        4 => &TRACK4_POINTS,
        5 => &TRACK5_POINTS,
        6 => &TRACK6_POINTS,
        7 => &TRACK7_POINTS,
        8 => &TRACK8_POINTS,
        9 => &TRACK9_POINTS,
        10 => &TRACK10_POINTS,
        11 => &TRACK11_POINTS,
        12 => &TRACK12_POINTS,
        13 => &TRACK13_POINTS,
        14 => &TRACK14_POINTS,
        15 => &TRACK15_POINTS,
        _ => &[],
    }
}

pub fn turn_track_at(index: usize) -> Option<&'static TurnTrack> {
    TURN_TRACKS.get(index)
}

pub(crate) fn occupant_can_use_track(
    track: &crate::sim::components::TrackProgress,
    path_head: Option<u8>,
) -> bool {

    let Some(head) = path_head else {
        return false;
    };
    if head >= 8 {
        return false;
    }
    let Some(turn) = usize::try_from(track.turn_index())
        .ok()
        .and_then(turn_track_at)
    else {
        return false;
    };
    let raw = if track.reversed() {
        turn.short_track
    } else {
        turn.normal_track
    };
    let exit_octant = crate::util::direction::direction_from_facing(turn.target_facing);
    if exit_octant == head {
        return false;
    }
    let Some(raw_meta) = RAW_TRACKS.get(usize::from(raw)) else {
        return false;
    };
    if i32::from(raw_meta.chain_index) != track.cursor() || track.cursor() == 0 {
        return false;
    }
    let chained_index = usize::from(head) + usize::from(exit_octant) * FACING_DIRECTIONS;
    let Some(chained) = turn_track_at(chained_index) else {
        return false;
    };
    if chained.normal_track == 0 {
        return false;
    }
    RAW_TRACKS
        .get(usize::from(chained.normal_track))
        .is_some_and(|meta| meta.entry_index != 0)
}

pub(crate) fn occupant_slot_a4_answers_true(
    occupant: &crate::sim::game_entity::GameEntity,
) -> bool {
    let track = occupant.locomotor.as_ref().and_then(|loco| {
        loco.track_progress(super::track_process::TrackFamily::from_kind(
            loco.active_kind(),
        )?)
    });
    let Some(track) = track else {
        return false;
    };
    let path_head = occupant
        .navigation
        .path_replay()
        .remaining_directions()
        .first()
        .copied();
    occupant_can_use_track(&track, path_head)
}

pub fn raw_track_meta(index: u8) -> Option<&'static RawTrack> {
    RAW_TRACKS.get(index as usize)
}

const FACING_DIRECTIONS: usize = 8;

pub fn select_drive_track(
    current_facing: u8,
    next_facing: u8,
    use_short: bool,
) -> Option<DriveTrackSelection> {

    let from_dir = facing_to_dir(current_facing);
    let to_dir = facing_to_dir(next_facing);
    let turn_index = from_dir * FACING_DIRECTIONS + to_dir;
    if turn_index >= TURN_TRACKS.len() {
        return None;
    }

    let turn_track = &TURN_TRACKS[turn_index];
    let raw_index = if use_short {
        turn_track.short_track
    } else {
        turn_track.normal_track
    };

    if raw_index == 0 {
        return None;
    }

    let raw_meta = RAW_TRACKS.get(raw_index as usize)?;

    let points = raw_track_points(raw_index);
    if points.is_empty() {
        return None;
    }

    Some(DriveTrackSelection {
        turn_track_index: turn_index,
        #[cfg(test)]
        raw_track_index: raw_index,
        entry_index: raw_meta.entry_index,
        #[cfg(test)]
        chain_index: raw_meta.chain_index,
        #[cfg(test)]
        occupation_handoff_point_index: raw_meta.occupation_handoff_point_index,
        #[cfg(test)]
        target_facing: turn_track.target_facing,
    })
}

pub const TURN_TRACK_TURNS_FLAG: u8 = 0x08;

pub(crate) fn fresh_turn_index(from: u8, to: u8) -> usize {
    let (from, to) = (usize::from(from & 7), usize::from(to & 7));
    let turn_index = from * FACING_DIRECTIONS + to;
    if TURN_TRACKS[turn_index].normal_track == 0 {
        from * FACING_DIRECTIONS + from
    } else {
        turn_index
    }
}

fn facing_to_dir(facing: u8) -> usize {

    crate::util::direction::direction_from_facing(facing) as usize
}

#[derive(Debug, Clone, Copy)]
pub struct DriveTrackSelection {

    pub turn_track_index: usize,

    #[cfg(test)]
    pub raw_track_index: u8,

    pub entry_index: u16,

    #[cfg(test)]
    pub chain_index: i16,

    #[cfg(test)]
    pub occupation_handoff_point_index: i16,

    #[cfg(test)]
    pub target_facing: u8,
}

#[cfg(all(test, tests_sim_movement))]
#[path = "drive_track_tests.rs"]
mod drive_track_tests;

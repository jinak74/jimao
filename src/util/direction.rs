pub const DIRECTION_COUNT: usize = 8;
pub const TUBE_STEP_DIRECTION: u8 = 8;
pub const FACING_UNITS_PER_DIRECTION: u8 = 32;

pub const DIRECTION_DELTAS: [(i32, i32); DIRECTION_COUNT] = [
    (0, -1),
    (1, -1),
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Ra2Direction {
    North = 0,
    NorthEast = 1,
    East = 2,
    SouthEast = 3,
    South = 4,
    SouthWest = 5,
    West = 6,
    NorthWest = 7,
}

impl Ra2Direction {
    pub fn from_index(index: u8) -> Option<Self> {
        match index {
            0 => Some(Self::North),
            1 => Some(Self::NorthEast),
            2 => Some(Self::East),
            3 => Some(Self::SouthEast),
            4 => Some(Self::South),
            5 => Some(Self::SouthWest),
            6 => Some(Self::West),
            7 => Some(Self::NorthWest),
            _ => None,
        }
    }

    pub fn index(self) -> u8 {
        self as u8
    }

    pub fn delta(self) -> (i32, i32) {
        DIRECTION_DELTAS[self.index() as usize]
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn short_name(self) -> &'static str {
        match self {
            Self::North => "N",
            Self::NorthEast => "NE",
            Self::East => "E",
            Self::SouthEast => "SE",
            Self::South => "S",
            Self::SouthWest => "SW",
            Self::West => "W",
            Self::NorthWest => "NW",
        }
    }
}

pub fn direction_delta(direction: u8) -> Option<(i32, i32)> {
    Ra2Direction::from_index(direction).map(Ra2Direction::delta)
}

pub fn cell_delta_unchecked(dir: u8) -> (i32, i32) {
    debug_assert!(
        dir <= 7,
        "cell_delta_unchecked: dir {dir} > 7 (gamemd OOB read)"
    );
    DIRECTION_DELTAS[(dir & 7) as usize]
}

pub fn direction_from_delta(dx: i32, dy: i32) -> Option<u8> {
    DIRECTION_DELTAS
        .iter()
        .position(|&delta| delta == (dx, dy))
        .map(|index| index as u8)
}

pub fn direction_from_facing(facing: u8) -> u8 {
    (facing.wrapping_add(FACING_UNITS_PER_DIRECTION / 2) / FACING_UNITS_PER_DIRECTION)
        & (DIRECTION_COUNT as u8 - 1)
}

pub fn delta_from_facing(facing: u8) -> (i32, i32) {
    DIRECTION_DELTAS[direction_from_facing(facing) as usize]
}

pub fn opposite_direction(direction: u8) -> Option<u8> {
    Ra2Direction::from_index(direction).map(|d| (d.index().wrapping_add(4)) & 7)
}

pub fn is_tube_step_direction(direction: u8) -> bool {
    direction == TUBE_STEP_DIRECTION
}

pub fn direction_from_projected(from: (i32, i32), to: (i32, i32)) -> i32 {
    use crate::util::native_x87::{NativeF64Bits, X87Chop53, X87Ordering};

    let dx = to.0.wrapping_sub(from.0);
    let n = from.1.wrapping_sub(to.1);
    if dx == 0 {
        return if n > 0 { 0 } else { 4 };
    }

    let slope = X87Chop53::div(X87Chop53::load_i32(n), X87Chop53::load_i32(dx))
        .expect("nonzero projected dx divides exactly in the verified finite domain");
    let tan = X87Chop53::load_f64(NativeF64Bits::from_bits(0x3fda_8279_a061_eb64)).unwrap();
    let inv_tan = X87Chop53::load_f64(NativeF64Bits::from_bits(0x4003_504f_2e96_fc59)).unwrap();
    let neg_tan = X87Chop53::neg(tan);
    let neg_inv_tan = X87Chop53::neg(inv_tan);

    let band = if X87Chop53::compare(slope, tan) != X87Ordering::Less
        && X87Chop53::compare(slope, inv_tan) == X87Ordering::Less
    {
        Some(5)
    } else if X87Chop53::compare(slope, neg_tan) != X87Ordering::Less
        && X87Chop53::compare(slope, tan) == X87Ordering::Less
    {
        Some(6)
    } else if X87Chop53::compare(slope, neg_inv_tan) != X87Ordering::Less
        && X87Chop53::compare(slope, neg_tan) == X87Ordering::Less
    {
        Some(7)
    } else {
        None
    };
    match band {
        Some(base) if dx > 0 => base - 4,
        Some(base) => base,
        None if n > 0 => 0,
        None => 4,
    }
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    #[test]
    fn direction_ids_match_gamemd_compass_table() {
        let expected = [
            ("N", (0, -1)),
            ("NE", (1, -1)),
            ("E", (1, 0)),
            ("SE", (1, 1)),
            ("S", (0, 1)),
            ("SW", (-1, 1)),
            ("W", (-1, 0)),
            ("NW", (-1, -1)),
        ];
        for (idx, &(name, delta)) in expected.iter().enumerate() {
            let direction = Ra2Direction::from_index(idx as u8).unwrap();
            assert_eq!(direction.index(), idx as u8);
            assert_eq!(direction.short_name(), name);
            assert_eq!(direction.delta(), delta);
            assert_eq!(direction_delta(idx as u8), Some(delta));
        }
    }

    #[test]
    fn direction_8_is_tube_sentinel_not_compass() {
        assert!(is_tube_step_direction(8));
        assert_eq!(Ra2Direction::from_index(8), None);
        assert_eq!(direction_delta(8), None);
    }

    #[test]
    fn facing_quantization_matches_gamemd_for_every_byte() {
        for f in 0u8..=255 {
            let gamemd = ((((f as u16) >> 4) + 1) >> 1) as u8 & 7;
            assert_eq!(direction_from_facing(f), gamemd, "f={f}");
        }
    }

    #[test]
    fn delta_from_facing_round_trips_through_the_native_facing() {
        for facing in (0u8..=224).step_by(32) {
            let (dx, dy) = delta_from_facing(facing);
            let recovered = crate::util::direction_tables::facing8_from_delta(dx, dy);
            let distance = recovered
                .wrapping_sub(facing)
                .min(facing.wrapping_sub(recovered));
            assert!(distance <= 4, "{facing} -> ({dx},{dy}) -> {recovered}");
        }
    }
}

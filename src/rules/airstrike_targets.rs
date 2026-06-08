#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AirstrikeKind {
    Infantry,

    Unit,
    Aircraft,
    Building,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AirstrikeTargets(u8);

impl Default for AirstrikeTargets {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl AirstrikeTargets {
    pub const NONE: Self = Self(0);
    pub const INFANTRY: Self = Self(1 << 0);
    pub const UNIT: Self = Self(1 << 1);
    pub const BUILDING: Self = Self(1 << 2);
    pub const AIRCRAFT: Self = Self(1 << 3);
    pub const ALL: Self = Self(0b1111);

    pub const DEFAULT: Self = Self::BUILDING;

    pub(crate) fn parse(raw: &str) -> Option<Self> {
        let mut parsed = Self::NONE;
        for part in raw.split(',') {
            let token = part.trim();
            if token.is_empty() {
                return None;
            }
            let flag = if token.eq_ignore_ascii_case("infantry") {
                Self::INFANTRY
            } else if token.eq_ignore_ascii_case("units") {
                Self::UNIT
            } else if token.eq_ignore_ascii_case("buildings") {
                Self::BUILDING
            } else if token.eq_ignore_ascii_case("aircraft") {
                Self::AIRCRAFT
            } else if token.eq_ignore_ascii_case("all") {
                Self::ALL
            } else if token.eq_ignore_ascii_case("none")
                || token.eq_ignore_ascii_case("land")
                || token.eq_ignore_ascii_case("water")
                || token.eq_ignore_ascii_case("empty")
            {
                Self::NONE
            } else {
                return None;
            };
            parsed = Self(parsed.0 | flag.0);
        }
        Some(parsed)
    }

    pub fn allows(self, kind: AirstrikeKind) -> bool {
        let bit = match kind {
            AirstrikeKind::Infantry => Self::INFANTRY,
            AirstrikeKind::Unit | AirstrikeKind::Aircraft => Self::UNIT,
            AirstrikeKind::Building => Self::BUILDING,
        };
        self.0 & bit.0 != 0
    }
}

#[cfg(all(test, tests_rules_a_n))]
#[path = "airstrike_targets_tests.rs"]
mod tests;

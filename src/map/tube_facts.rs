#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct TubeId(pub u16);

impl TubeId {
    pub fn as_usize(self) -> usize {
        self.0 as usize
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct NativeTubeCellIndex(i16);

impl Default for NativeTubeCellIndex {
    fn default() -> Self {
        Self::NONE
    }
}

impl NativeTubeCellIndex {
    pub const NONE: Self = Self(-1);

    pub const fn from_raw(raw: i16) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> i16 {
        self.0
    }

    pub const fn from_registry_ordinal(ordinal: usize) -> Self {
        Self(ordinal as u16 as i16)
    }

    pub fn validated_id(self, registry_len: usize) -> Option<TubeId> {
        let ordinal = usize::try_from(self.0).ok()?;
        (ordinal < registry_len).then_some(TubeId(ordinal as u16))
    }

    pub fn admits_automatic_construction(self, registry_len: usize) -> bool {
        self.0 < 0 || usize::from(self.0 as u16) >= registry_len
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum TubeSource {

    AutomaticRecalcShell,

    ExplicitMap,
}

impl TubeSource {

    #[cfg(test)]
    #[expect(non_upper_case_globals, reason = "the spelling old test fixtures use")]
    pub const AutoLowBridge: Self = Self::AutomaticRecalcShell;
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct TubeFact {
    pub entry: (u16, u16),
    pub exit: (u16, u16),

    pub direction: i32,

    pub path_steps: Vec<i32>,
    pub source: TubeSource,
}

impl TubeFact {
    pub fn automatic_recalc_shell(cell: (u16, u16), direction: u8) -> Self {
        Self {
            entry: cell,
            exit: cell,
            direction: i32::from(direction),
            path_steps: Vec::new(),
            source: TubeSource::AutomaticRecalcShell,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn auto_low_bridge(cell: (u16, u16), direction: u8) -> Self {
        Self::automatic_recalc_shell(cell, direction)
    }

    pub fn explicit(
        entry: (u16, u16),
        exit: (u16, u16),
        direction: i32,
        path_steps: Vec<i32>,
    ) -> Self {
        Self {
            entry,
            exit,
            direction,
            path_steps,
            source: TubeSource::ExplicitMap,
        }
    }

    pub fn path_len(&self) -> usize {
        self.path_steps.len()
    }
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;

    #[test]
    fn native_cell_index_preserves_signed_and_out_of_range_admission() {
        assert!(NativeTubeCellIndex::NONE.admits_automatic_construction(2));
        assert_eq!(NativeTubeCellIndex::NONE.validated_id(2), None);

        let valid = NativeTubeCellIndex::from_raw(1);
        assert!(!valid.admits_automatic_construction(2));
        assert_eq!(valid.validated_id(2), Some(TubeId(1)));

        let stale = NativeTubeCellIndex::from_raw(2);
        assert!(stale.admits_automatic_construction(2));
        assert_eq!(stale.validated_id(2), None);

        let truncated_negative = NativeTubeCellIndex::from_registry_ordinal(0x8000);
        assert_eq!(truncated_negative.raw(), i16::MIN);
        assert!(truncated_negative.admits_automatic_construction(0x8001));
    }
}

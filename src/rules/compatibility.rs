#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum RulesCompatibility {
    Retail,
    Ares,
    Phobos,
    Npatch,
    AresPhobos,
    AresNpatch,
    PhobosNpatch,
    AresPhobosNpatch,

    JimX,
    AresJimX,
    PhobosJimX,
    NpatchJimX,
    AresPhobosJimX,
    AresNpatchJimX,
    PhobosNpatchJimX,
    AresPhobosNpatchJimX,
}

impl Default for RulesCompatibility {
    fn default() -> Self {

        Self::from_capabilities(false, super::PHOBOS_ENABLED, false, super::JIMX_ENABLED)
    }
}

impl RulesCompatibility {
    pub const fn from_capabilities(ares: bool, phobos: bool, npatch: bool, jimx: bool) -> Self {
        match (ares, phobos, npatch, jimx) {
            (true, true, true, true) => Self::AresPhobosNpatchJimX,
            (true, true, true, false) => Self::AresPhobosNpatch,
            (true, true, false, true) => Self::AresPhobosJimX,
            (true, true, false, false) => Self::AresPhobos,
            (true, false, true, true) => Self::AresNpatchJimX,
            (true, false, true, false) => Self::AresNpatch,
            (true, false, false, true) => Self::AresJimX,
            (true, false, false, false) => Self::Ares,
            (false, true, true, true) => Self::PhobosNpatchJimX,
            (false, true, true, false) => Self::PhobosNpatch,
            (false, true, false, true) => Self::PhobosJimX,
            (false, true, false, false) => Self::Phobos,
            (false, false, true, true) => Self::NpatchJimX,
            (false, false, true, false) => Self::Npatch,
            (false, false, false, true) => Self::JimX,
            (false, false, false, false) => Self::Retail,
        }
    }

    pub(crate) fn matches_build(self) -> bool {
        self == Self::default()
    }

    pub const fn has_ares(self) -> bool {
        matches!(
            self,
            Self::Ares
                | Self::AresPhobos
                | Self::AresNpatch
                | Self::AresJimX
                | Self::AresPhobosNpatch
                | Self::AresPhobosJimX
                | Self::AresNpatchJimX
                | Self::AresPhobosNpatchJimX
        )
    }

    pub const fn has_phobos(self) -> bool {
        matches!(
            self,
            Self::Phobos
                | Self::AresPhobos
                | Self::PhobosNpatch
                | Self::PhobosJimX
                | Self::AresPhobosNpatch
                | Self::AresPhobosJimX
                | Self::PhobosNpatchJimX
                | Self::AresPhobosNpatchJimX
        )
    }

    pub const fn has_npatch(self) -> bool {
        matches!(
            self,
            Self::Npatch
                | Self::AresNpatch
                | Self::PhobosNpatch
                | Self::NpatchJimX
                | Self::AresPhobosNpatch
                | Self::AresNpatchJimX
                | Self::PhobosNpatchJimX
                | Self::AresPhobosNpatchJimX
        )
    }

    pub const fn has_jimx(self) -> bool {
        matches!(
            self,
            Self::JimX
                | Self::AresJimX
                | Self::PhobosJimX
                | Self::NpatchJimX
                | Self::AresPhobosJimX
                | Self::AresNpatchJimX
                | Self::PhobosNpatchJimX
                | Self::AresPhobosNpatchJimX
        )
    }
}

#[cfg(all(test, tests_rules_a_n))]
#[path = "compatibility_tests.rs"]
mod tests;

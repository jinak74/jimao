use crate::ui::skirmish_shell::SkirmishShellLayout;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum GenericBackgroundRole {
    Mnscrns640,
    MnscrnlLarge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LowerStripRole {
    Lwscrns640,
    LwscrnlLarge,
}

pub(super) fn generic_background_role(layout: &SkirmishShellLayout) -> GenericBackgroundRole {
    match layout.authored_width() {
        640 => GenericBackgroundRole::Mnscrns640,
        _ => GenericBackgroundRole::MnscrnlLarge,
    }
}

pub(super) fn lower_strip_role(layout: &SkirmishShellLayout) -> LowerStripRole {
    match layout.authored_width() {
        640 => LowerStripRole::Lwscrns640,
        _ => LowerStripRole::LwscrnlLarge,
    }
}

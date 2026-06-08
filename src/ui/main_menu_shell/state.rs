use crate::ui::shell::descriptor::DialogResourceId;

pub const MAIN_MENU_DIALOG: DialogResourceId = DialogResourceId(0x00E2);

pub(crate) const HAS_EDITION_SWITCH: bool = !cfg!(any(
    target_os = "android",
    all(target_arch = "wasm32", target_os = "unknown")
));

pub(super) const SWITCH_EDITION: u16 = 0x7FA0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainMenuControlId {
    SinglePlayer0x683,
    Jol0x684,
    Network0x578,
    MoviesAndCredits0x686,
    Options0x55c,
    SwitchEdition,
    ExitGame0x3ee,
}

impl MainMenuControlId {

    pub fn resource_id(self) -> u16 {
        match self {
            Self::SinglePlayer0x683 => 0x0683,
            Self::Jol0x684 => 0x0684,
            Self::Network0x578 => 0x0578,
            Self::MoviesAndCredits0x686 => 0x0686,
            Self::Options0x55c => 0x055C,
            Self::SwitchEdition => SWITCH_EDITION,
            Self::ExitGame0x3ee => 0x03EE,
        }
    }

    pub fn from_resource_id(id: u16) -> Option<Self> {
        Some(match id {
            0x0683 => Self::SinglePlayer0x683,
            0x0684 => Self::Jol0x684,
            0x0578 => Self::Network0x578,
            0x0686 => Self::MoviesAndCredits0x686,
            0x055C => Self::Options0x55c,
            SWITCH_EDITION if HAS_EDITION_SWITCH => Self::SwitchEdition,
            0x03EE => Self::ExitGame0x3ee,
            _ => return None,
        })
    }
}

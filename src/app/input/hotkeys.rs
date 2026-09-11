use std::collections::BTreeMap;

use winit::keyboard::{Key, KeyCode, KeyLocation, ModifiersState, NamedKey};

use crate::rules::ini_parser::IniFile;

pub(crate) mod catalog;

const SHIFT_BIT: u16 = 0x100;
const CTRL_BIT: u16 = 0x200;
const ALT_BIT: u16 = 0x400;
const VK_ESCAPE: u16 = 0x1b;
const VK_SPACE: u16 = 0x20;
const VK_DELETE: u16 = 0x2e;

const JIM_DEFAULT_KEYS: [(HotkeyCommand, u16); 17] = [
    (HotkeyCommand::PerformanceStats, CTRL_BIT | ALT_BIT | 0x46),
    (HotkeyCommand::ThreadStats, CTRL_BIT | ALT_BIT | 0x47),
    (HotkeyCommand::LockCursor, CTRL_BIT | ALT_BIT | 0x4c),
    (HotkeyCommand::FullScreen, ALT_BIT | 0x0d),
    (HotkeyCommand::StringKeys, CTRL_BIT | ALT_BIT | 0x4b),
    (HotkeyCommand::LayoutEdit, CTRL_BIT | ALT_BIT | 0x45),
    (HotkeyCommand::SuperweaponTimers, CTRL_BIT | ALT_BIT | 0x54),
    (HotkeyCommand::ConvenienceHelp, CTRL_BIT | ALT_BIT | 0x48),
    (HotkeyCommand::FormationLine, FORMATION_LINE_KEY),
    (HotkeyCommand::FormationLock, 0x4f),
    (HotkeyCommand::Ferry, 0x4a),
    (HotkeyCommand::GuardZone, CTRL_BIT | 0x47),
    (HotkeyCommand::RotatePrimary, 0x49),
    (HotkeyCommand::ToggleHdArt, HD_2D_KEY),
    (HotkeyCommand::RelationColors, ALT_BIT | 0x41),

    (HotkeyCommand::TeamColours, ALT_BIT | 0x54),

    (HotkeyCommand::AutoLoad, CTRL_BIT | 0x44),
];

const FORMATION_LINE_KEY: u16 = 0x46;

const FOLLOW_MOVED_KEY: u16 = 0x56;

const HD_2D_KEY: u16 = 0x21;

fn jim_default_keys() -> impl Iterator<Item = (HotkeyCommand, u16)> {
    JIM_DEFAULT_KEYS.into_iter()
}

fn has_jim_default(command: HotkeyCommand) -> bool {
    jim_default_keys().any(|(owner, _)| owner == command)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HotkeyCommand {
    CameraUp,
    CameraDown,
    CameraLeft,
    CameraRight,
    CenterView,
    Options,
    CenterOnRadarEvent,
    TeamSelect(usize),
    TeamAddSelect(usize),
    TeamCreate(usize),
    TeamCenter(usize),
    ToggleAlliance,
    PlaceBeacon,
    AllToCheer,
    DeployObject,
    InfantryTab,
    Follow,
    GuardObject,
    CenterBase,
    ToggleRepair,
    ToggleSell,
    PreviousObject,
    NextObject,
    CombatantSelect,
    StructureTab,
    UnitTab,
    StopObject,
    TypeSelect,
    DefenseTab,
    ScatterObject,
    VeterancyNav,
    HealthNav,
    CursorCheat,
    PlanningMode,
    SidebarDown,
    SidebarUp,
    Delete,
    View(usize),
    Taunt(usize),
    ScreenCapture,
    SetView(usize),

    PerformanceStats,

    ThreadStats,
    LockCursor,
    FullScreen,

    StringKeys,

    LayoutEdit,

    SuperweaponTimers,

    FormationLine,

    FormationLock,

    Ferry,

    GuardZone,

    RotatePrimary,

    ConvenienceHelp,

    RelationColors,

    ToggleHdArt,

    TeamColours,

    AutoLoad,

    FpsCounter,

    TogglePower,

    #[cfg(feature = "phobos")]
    FireTacticalSw(usize),

    #[cfg(feature = "phobos")]
    ToggleSwSidebar,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct CameraScrollKeys(std::collections::HashMap<KeyCode, KeyCode>);

impl CameraScrollKeys {
    pub(crate) fn press(&mut self, physical: KeyCode, direction: KeyCode) {
        self.0.insert(physical, direction);
    }

    pub(crate) fn release(&mut self, physical: KeyCode) -> bool {
        self.0.remove(&physical).is_some()
    }

    pub(crate) fn held(
        &self,
        keys: &std::collections::HashSet<KeyCode>,
        direction: KeyCode,
    ) -> bool {
        (keys.contains(&direction) && !self.0.contains_key(&direction))
            || self
                .0
                .iter()
                .any(|(physical, arrow)| *arrow == direction && keys.contains(physical))
    }
}

pub(crate) fn camera_command_key(resolution: HotkeyResolution) -> Option<KeyCode> {
    match resolution {
        HotkeyResolution::Command(HotkeyCommand::CameraUp) => Some(KeyCode::ArrowUp),
        HotkeyResolution::Command(HotkeyCommand::CameraDown) => Some(KeyCode::ArrowDown),
        HotkeyResolution::Command(HotkeyCommand::CameraLeft) => Some(KeyCode::ArrowLeft),
        HotkeyResolution::Command(HotkeyCommand::CameraRight) => Some(KeyCode::ArrowRight),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HotkeyFallback {
    DiplomacyDialog,
    ArrowLeft,
    ArrowUp,
    ArrowRight,
    ArrowDown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HotkeyResolution {
    Command(HotkeyCommand),
    Fallback(HotkeyFallback),
    Unhandled,
}

impl HotkeyCommand {

    fn accepts_base_modifiers(self, modifiers: ModifiersState) -> bool {
        match self {
            Self::TypeSelect | Self::CombatantSelect | Self::VeterancyNav | Self::HealthNav => {
                modifiers.shift_key()
            }
            Self::PlanningMode => modifier_bits(modifiers) != 0,

            Self::FormationLine => modifier_bits(modifiers) & !SHIFT_BIT == 0,
            _ => modifier_bits(modifiers) == 0,
        }
    }

    fn accepts_native_modifiers(self, encoded: u16) -> bool {
        match self {
            Self::TypeSelect | Self::CombatantSelect | Self::VeterancyNav | Self::HealthNav => {
                encoded & SHIFT_BIT != 0
            }
            Self::PlanningMode => encoded & (SHIFT_BIT | CTRL_BIT | ALT_BIT) != 0,

            Self::FormationLine => encoded & (SHIFT_BIT | CTRL_BIT | ALT_BIT) == SHIFT_BIT,
            _ => false,
        }
    }
}

impl HotkeyFallback {
    pub(crate) fn arrow_key_code(self) -> Option<winit::keyboard::KeyCode> {
        use winit::keyboard::KeyCode;
        match self {
            Self::ArrowLeft => Some(KeyCode::ArrowLeft),
            Self::ArrowUp => Some(KeyCode::ArrowUp),
            Self::ArrowRight => Some(KeyCode::ArrowRight),
            Self::ArrowDown => Some(KeyCode::ArrowDown),
            Self::DiplomacyDialog => None,
        }
    }
}

pub(crate) fn fallback_scroll_key(
    resolution: HotkeyResolution,
) -> Option<winit::keyboard::KeyCode> {
    match resolution {
        HotkeyResolution::Fallback(fallback) => fallback.arrow_key_code(),
        HotkeyResolution::Command(_) | HotkeyResolution::Unhandled => None,
    }
}

pub(crate) fn physical_scroll_key(
    physical: winit::keyboard::KeyCode,
) -> Option<winit::keyboard::KeyCode> {
    use winit::keyboard::KeyCode;
    match physical {
        KeyCode::ArrowLeft | KeyCode::Numpad4 => Some(KeyCode::ArrowLeft),
        KeyCode::ArrowUp | KeyCode::Numpad8 => Some(KeyCode::ArrowUp),
        KeyCode::ArrowRight | KeyCode::Numpad6 => Some(KeyCode::ArrowRight),
        KeyCode::ArrowDown | KeyCode::Numpad2 => Some(KeyCode::ArrowDown),
        _ => None,
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct HotkeyBindings {
    by_key: BTreeMap<u16, HotkeyCommand>,

    jim_cleared: Vec<HotkeyCommand>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BindingAssignmentError {
    CannotMap,
    CannotRemap,
}

impl HotkeyBindings {
    pub(crate) fn from_ini_bytes(bytes: Option<&[u8]>) -> Self {
        let mut bindings = Self::reload_from_ini_bytes(bytes);

        bindings.by_key.insert(VK_DELETE, HotkeyCommand::Delete);
        bindings.by_key.insert(VK_ESCAPE, HotkeyCommand::Options);
        bindings
            .by_key
            .insert(VK_SPACE, HotkeyCommand::CenterOnRadarEvent);
        bindings
    }

    pub(crate) fn reload_from_ini_bytes(bytes: Option<&[u8]>) -> Self {
        let mut bindings = Self::default();
        if let Some(section) = bytes
            .and_then(|bytes| IniFile::from_bytes(bytes).ok())
            .and_then(|ini| ini.section("Hotkey").cloned())
        {
            for name in section.keys() {
                let Some(command) = command_from_name(name) else {
                    continue;
                };

                let value = section.read_int(name, 0);
                if value == 0 && has_jim_default(command) {
                    if !bindings.jim_cleared.contains(&command) {
                        bindings.jim_cleared.push(command);
                    }
                    continue;
                }
                let Some(encoded) = Some(value)
                    .filter(|value| *value != 0)
                    .and_then(|value| u16::try_from(value).ok())
                else {
                    continue;
                };
                bindings.by_key.insert(encoded, command);
            }
        }
        bindings.move_follow_off_formation_key();

        for (command, key) in jim_default_keys() {
            if !bindings.jim_cleared.contains(&command)
                && bindings.first_key(command).is_none()
                && !bindings.by_key.contains_key(&key)
                && bindings.assignment_error(command, key).is_none()
            {
                bindings.by_key.insert(key, command);
            }
        }

        bindings
    }

    fn move_follow_off_formation_key(&mut self) {
        if self.jim_cleared.contains(&HotkeyCommand::FormationLine)
            || self.first_key(HotkeyCommand::FormationLine).is_some()
            || self.command_at(FORMATION_LINE_KEY) != Some(HotkeyCommand::Follow)
        {
            return;
        }
        self.by_key.remove(&FORMATION_LINE_KEY);
        if self.first_key(HotkeyCommand::Follow).is_none() {
            // 한 번의 해시로 비어 있는 칸만 채운다. contains_key+insert 이중 조회를 줄인다.
            self.by_key
                .entry(FOLLOW_MOVED_KEY)
                .or_insert(HotkeyCommand::Follow);
        }
    }

    pub(crate) fn bound_keys(&self) -> impl Iterator<Item = u16> + '_ {
        self.by_key.keys().copied()
    }

    pub(crate) fn command_at(&self, encoded: u16) -> Option<HotkeyCommand> {
        self.by_key.get(&encoded).copied()
    }

    pub(crate) fn first_key(&self, command: HotkeyCommand) -> Option<u16> {
        self.by_key
            .iter()
            .find_map(|(&key, &owner)| (owner == command).then_some(key))
    }

    fn assignment_error(
        &self,
        command: HotkeyCommand,
        encoded: u16,
    ) -> Option<BindingAssignmentError> {
        if encoded & (SHIFT_BIT | CTRL_BIT | ALT_BIT) == 0 {
            return None;
        }
        if command.accepts_native_modifiers(encoded) {
            return Some(BindingAssignmentError::CannotMap);
        }
        self.command_at(encoded & 0xff)
            .is_some_and(|owner| owner.accepts_native_modifiers(encoded))
            .then_some(BindingAssignmentError::CannotRemap)
    }

    pub(crate) fn assign(
        &mut self,
        command: HotkeyCommand,
        encoded: u16,
    ) -> Result<(), BindingAssignmentError> {
        if let Some(error) = self.assignment_error(command, encoded) {
            return Err(error);
        }
        if has_jim_default(command) {
            self.jim_cleared.retain(|&owner| owner != command);
            if encoded == 0 {
                self.jim_cleared.push(command);
            }
        }
        if let Some(key) = self.first_key(command) {
            self.by_key.remove(&key);
        }
        if encoded != 0
            && let Some(displaced) = self.by_key.insert(encoded, command)
            && displaced != command
            && has_jim_default(displaced)
            && self.first_key(displaced).is_none()
            && !self.jim_cleared.contains(&displaced)
        {

            self.jim_cleared.push(displaced);
        }
        Ok(())
    }

    pub(crate) fn to_ini_string(&self) -> String {
        use std::fmt::Write;
        let mut entries: Vec<(&str, u16)> = Vec::new();
        for (&key, &command) in &self.by_key {
            let Some(metadata) = catalog::registered_commands()
                .iter()
                .find(|row| row.command == command)
            else {
                continue;
            };
            if let Some((_, value)) = entries
                .iter_mut()
                .find(|(name, _)| *name == metadata.ini_name)
            {
                *value = key;
            } else {
                entries.push((metadata.ini_name, key));
            }
        }

        for command in &self.jim_cleared {
            if let Some(metadata) = catalog::registered_commands()
                .iter()
                .find(|row| row.command == *command)
            {
                entries.push((metadata.ini_name, 0));
            }
        }
        let mut output = String::from("[Hotkey]\n");
        for (name, key) in entries {
            writeln!(output, "{name}={key}").expect("writing a String cannot fail");
        }
        output
    }

    pub(crate) fn resolve_event(
        &self,
        logical_key: &Key,
        location: KeyLocation,
        modifiers: ModifiersState,
    ) -> HotkeyResolution {

        let Some(virtual_key) = logical_virtual_key(logical_key, location) else {
            return HotkeyResolution::Unhandled;
        };
        if let Some(command) = self.by_key.get(&virtual_key).copied()
            && command.accepts_base_modifiers(modifiers)
        {
            return HotkeyResolution::Command(command);
        }
        if let Some(command) = self
            .by_key
            .get(&(virtual_key | modifier_bits(modifiers)))
            .copied()
        {
            return HotkeyResolution::Command(command);
        }

        if virtual_key == VK_ESCAPE {
            return HotkeyResolution::Command(HotkeyCommand::Options);
        }
        fallback_for_virtual_key(virtual_key)
            .map(HotkeyResolution::Fallback)
            .unwrap_or(HotkeyResolution::Unhandled)
    }

    pub(crate) fn window_command(
        &self,
        logical_key: &Key,
        location: KeyLocation,
        modifiers: ModifiersState,
    ) -> Option<HotkeyCommand> {
        let HotkeyResolution::Command(
            command @ (HotkeyCommand::PerformanceStats
            | HotkeyCommand::ThreadStats
            | HotkeyCommand::LockCursor
            | HotkeyCommand::FullScreen
            | HotkeyCommand::StringKeys),
        ) = self.resolve_event(logical_key, location, modifiers)
        else {
            return None;
        };
        let chord = modifier_bits(modifiers) & (CTRL_BIT | ALT_BIT) != 0;
        let typing = logical_virtual_key(logical_key, location).is_some_and(types_text);
        (chord || !typing).then_some(command)
    }

    #[cfg(test)]
    fn resolve(
        &self,
        logical_key: &Key,
        location: KeyLocation,
        modifiers: ModifiersState,
    ) -> Option<HotkeyCommand> {
        match self.resolve_event(logical_key, location, modifiers) {
            HotkeyResolution::Command(command) => Some(command),
            HotkeyResolution::Fallback(_) | HotkeyResolution::Unhandled => None,
        }
    }
}

fn types_text(virtual_key: u16) -> bool {
    matches!(
        virtual_key,
        0x20 | 0x30..=0x39 | 0x41..=0x5a | 0x60..=0x6f | 0xba..=0xc0 | 0xdb..=0xdf | 0xe2
    )
}

fn fallback_for_virtual_key(virtual_key: u16) -> Option<HotkeyFallback> {
    Some(match virtual_key {
        0x09 => HotkeyFallback::DiplomacyDialog,
        0x25 => HotkeyFallback::ArrowLeft,
        0x26 => HotkeyFallback::ArrowUp,
        0x27 => HotkeyFallback::ArrowRight,
        0x28 => HotkeyFallback::ArrowDown,
        _ => return None,
    })
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct HeldModifierKeys {
    bits: u8,
}

impl HeldModifierKeys {
    const LSHIFT: u8 = 1 << 0;
    const RSHIFT: u8 = 1 << 1;
    const LCONTROL: u8 = 1 << 2;
    const RCONTROL: u8 = 1 << 3;
    const LALT: u8 = 1 << 4;
    const RALT: u8 = 1 << 5;

    fn flag(code: KeyCode) -> Option<u8> {
        Some(match code {
            KeyCode::ShiftLeft => Self::LSHIFT,
            KeyCode::ShiftRight => Self::RSHIFT,
            KeyCode::ControlLeft => Self::LCONTROL,
            KeyCode::ControlRight => Self::RCONTROL,
            KeyCode::AltLeft => Self::LALT,
            KeyCode::AltRight => Self::RALT,
            _ => return None,
        })
    }

    fn record(&mut self, code: KeyCode, pressed: bool) -> bool {
        let Some(flag) = Self::flag(code) else {
            return false;
        };
        if pressed {
            self.bits |= flag;
        } else {
            self.bits &= !flag;
        }
        true
    }

    pub(crate) fn clear(&mut self) {
        self.bits = 0;
    }

    pub(crate) fn state(self) -> ModifiersState {
        let mut state = ModifiersState::empty();
        state.set(
            ModifiersState::SHIFT,
            self.bits & (Self::LSHIFT | Self::RSHIFT) != 0,
        );
        state.set(
            ModifiersState::CONTROL,
            self.bits & (Self::LCONTROL | Self::RCONTROL) != 0,
        );
        state.set(
            ModifiersState::ALT,
            self.bits & (Self::LALT | Self::RALT) != 0,
        );
        state
    }
}

pub(crate) fn record_modifier_key(
    held: &mut HeldModifierKeys,
    live: &mut ModifiersState,
    gameplay: &mut ModifiersState,
    code: KeyCode,
    pressed: bool,
    paused: bool,
) -> bool {
    if !held.record(code, pressed) {
        return false;
    }
    *live = held.state();
    if !paused {
        *gameplay = *live;
    }
    true
}

pub(crate) fn modifier_bits(modifiers: ModifiersState) -> u16 {
    (if modifiers.shift_key() { SHIFT_BIT } else { 0 })
        | (if modifiers.control_key() { CTRL_BIT } else { 0 })
        | (if modifiers.alt_key() { ALT_BIT } else { 0 })
}

pub(crate) fn input_admitted_while_paused(paused: bool, key: &Key) -> bool {
    !paused || matches!(key, Key::Named(NamedKey::Escape))
}

pub(crate) fn binding_logical_key<'a>(
    raw: &'a Key,
    without_modifiers: &'a Key,
    location: KeyLocation,
) -> &'a Key {
    if location == KeyLocation::Numpad {
        raw
    } else {
        without_modifiers
    }
}

pub(crate) fn logical_virtual_key(key: &Key, location: KeyLocation) -> Option<u16> {
    match key {
        Key::Character(text) if text.chars().count() == 1 => {
            let character = text.chars().next()?.to_ascii_uppercase();
            if location == KeyLocation::Numpad {
                if character.is_ascii_digit() {
                    return Some(0x60 + (character as u16 - '0' as u16));
                }
                match character {
                    '.' | ',' => return Some(0x6e),
                    '*' => return Some(0x6a),
                    '+' => return Some(0x6b),
                    '-' => return Some(0x6d),
                    '/' => return Some(0x6f),
                    _ => {}
                }
            }
            if character.is_ascii_alphanumeric() {
                Some(character as u16)
            } else {
                printable_virtual_key(character)
            }
        }
        Key::Named(named) => named_virtual_key(*named),
        _ => None,
    }
}

#[cfg(windows)]
fn printable_virtual_key(character: char) -> Option<u16> {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn VkKeyScanW(character: u16) -> i16;
    }
    let character = u16::try_from(character as u32).ok()?;

    let encoded = unsafe { VkKeyScanW(character) };
    (encoded != -1).then_some(encoded as u16 & 0xff)
}

const PORTABLE_OEM_KEYS: [(char, u16); 11] = [
    (';', 0xba),
    ('=', 0xbb),
    (',', 0xbc),
    ('-', 0xbd),
    ('.', 0xbe),
    ('/', 0xbf),
    ('`', 0xc0),
    ('[', 0xdb),
    ('\\', 0xdc),
    (']', 0xdd),
    ('\'', 0xde),
];

#[cfg(not(windows))]
fn printable_virtual_key(character: char) -> Option<u16> {
    PORTABLE_OEM_KEYS
        .iter()
        .find_map(|&(text, vk)| (text == character).then_some(vk))
}

pub(crate) fn portable_oem_key_name(vk: u16) -> Option<char> {
    PORTABLE_OEM_KEYS
        .iter()
        .find_map(|&(text, key)| (key == vk).then_some(text))
}

fn named_virtual_key(key: NamedKey) -> Option<u16> {
    Some(match key {
        NamedKey::Backspace => 0x08,
        NamedKey::Tab => 0x09,
        NamedKey::Clear => 0x0c,
        NamedKey::Enter => 0x0d,
        NamedKey::Shift => 0x10,
        NamedKey::Control => 0x11,
        NamedKey::Alt => 0x12,
        NamedKey::Pause => 0x13,
        NamedKey::CapsLock => 0x14,
        NamedKey::Escape => VK_ESCAPE,
        NamedKey::Space => VK_SPACE,
        NamedKey::PageUp => 0x21,
        NamedKey::PageDown => 0x22,
        NamedKey::End => 0x23,
        NamedKey::Home => 0x24,
        NamedKey::ArrowLeft => 0x25,
        NamedKey::ArrowUp => 0x26,
        NamedKey::ArrowRight => 0x27,
        NamedKey::ArrowDown => 0x28,
        NamedKey::PrintScreen => 0x2c,
        NamedKey::Insert => 0x2d,
        NamedKey::Delete => VK_DELETE,
        NamedKey::F1 => 0x70,
        NamedKey::F2 => 0x71,
        NamedKey::F3 => 0x72,
        NamedKey::F4 => 0x73,
        NamedKey::F5 => 0x74,
        NamedKey::F6 => 0x75,
        NamedKey::F7 => 0x76,
        NamedKey::F8 => 0x77,
        NamedKey::F9 => 0x78,
        NamedKey::F10 => 0x79,
        NamedKey::F11 => 0x7a,
        NamedKey::F12 => 0x7b,
        NamedKey::F13 => 0x7c,
        NamedKey::F14 => 0x7d,
        NamedKey::F15 => 0x7e,
        NamedKey::F16 => 0x7f,
        NamedKey::F17 => 0x80,
        NamedKey::F18 => 0x81,
        NamedKey::F19 => 0x82,
        NamedKey::F20 => 0x83,
        NamedKey::F21 => 0x84,
        NamedKey::F22 => 0x85,
        NamedKey::F23 => 0x86,
        NamedKey::F24 => 0x87,
        NamedKey::NumLock => 0x90,
        _ => return None,
    })
}

pub(crate) fn command_named(name: &str) -> Option<HotkeyCommand> {
    catalog::registered_commands()
        .iter()
        .find(|row| row.ini_name.eq_ignore_ascii_case(name))
        .map(|row| row.command)
}

fn command_from_name(name: &str) -> Option<HotkeyCommand> {

    catalog::registered_commands()
        .iter()
        .find(|row| row.ini_name == name)
        .map(|row| row.command)
}

#[cfg(all(test, tests_app_input_d_z))]
mod tests {
    use super::*;

    #[test]
    fn camera_bindings_use_normal_assignment_conflicts_and_persistence() {
        let mut bindings = HotkeyBindings::from_ini_bytes(Some(
            b"[Hotkey]\nStopObject=83\nDeployObject=68\nGuardObject=65\nScatterObject=87\n",
        ));
        assert_eq!(bindings.first_key(HotkeyCommand::CameraUp), None);
        assert_eq!(bindings.command_at(83), Some(HotkeyCommand::StopObject));
        bindings.assign(HotkeyCommand::StopObject, 79).unwrap();
        let moves = [
            (HotkeyCommand::CameraUp, 87, "w", KeyCode::ArrowUp),
            (HotkeyCommand::CameraLeft, 65, "a", KeyCode::ArrowLeft),
            (HotkeyCommand::CameraDown, 83, "s", KeyCode::ArrowDown),
            (HotkeyCommand::CameraRight, 68, "d", KeyCode::ArrowRight),
        ];
        for (command, key, _, _) in moves {
            bindings.assign(command, key).unwrap();
            assert!(catalog::registered_commands().iter().any(|row| {
                row.command == command && row.category_key == catalog::JIM_CATEGORY_KEY
            }));
        }
        let saved = bindings.to_ini_string();
        let mut restored = HotkeyBindings::reload_from_ini_bytes(Some(saved.as_bytes()));
        for (command, key, logical, direction) in moves {
            assert_eq!(restored.first_key(command), Some(key));
            let resolution = restored.resolve_event(
                &character(logical),
                KeyLocation::Standard,
                ModifiersState::empty(),
            );
            assert_eq!(resolution, HotkeyResolution::Command(command));
            assert_eq!(camera_command_key(resolution), Some(direction));
        }
        assert_eq!(restored.command_at(79), Some(HotkeyCommand::StopObject));
        assert_eq!(restored.first_key(HotkeyCommand::DeployObject), None);
        assert_eq!(restored.first_key(HotkeyCommand::GuardObject), None);
        assert_eq!(restored.first_key(HotkeyCommand::ScatterObject), None);
        restored.assign(HotkeyCommand::CameraDown, 0).unwrap();
        restored.assign(HotkeyCommand::StopObject, 83).unwrap();
        let saved = restored.to_ini_string();
        let restored = HotkeyBindings::reload_from_ini_bytes(Some(saved.as_bytes()));
        assert_eq!(restored.first_key(HotkeyCommand::CameraDown), None);
        assert_eq!(restored.command_at(83), Some(HotkeyCommand::StopObject));
        assert_eq!(
            restored.resolve_event(
                &Key::Named(NamedKey::ArrowUp),
                KeyLocation::Standard,
                ModifiersState::empty()
            ),
            HotkeyResolution::Fallback(HotkeyFallback::ArrowUp)
        );
    }

    #[test]
    fn camera_holds_release_by_physical_source_and_respect_arrow_rebindings() {
        use std::collections::HashSet;
        let mut scroll = CameraScrollKeys::default();
        let mut keys = HashSet::from([KeyCode::KeyW, KeyCode::ArrowUp]);
        scroll.press(KeyCode::KeyW, KeyCode::ArrowUp);
        assert!(scroll.held(&keys, KeyCode::ArrowUp));
        scroll.release(KeyCode::KeyW);
        keys.remove(&KeyCode::KeyW);
        assert!(scroll.held(&keys, KeyCode::ArrowUp));
        scroll.press(KeyCode::KeyW, KeyCode::ArrowUp);
        keys.insert(KeyCode::KeyW);
        keys.remove(&KeyCode::ArrowUp);
        assert!(scroll.held(&keys, KeyCode::ArrowUp));

        assert!(scroll.release(KeyCode::KeyW));
        keys.remove(&KeyCode::KeyW);
        assert!(!scroll.held(&keys, KeyCode::ArrowUp));
        keys.insert(KeyCode::ArrowDown);
        scroll.press(KeyCode::ArrowDown, KeyCode::ArrowLeft);
        assert!(scroll.held(&keys, KeyCode::ArrowLeft));
        assert!(!scroll.held(&keys, KeyCode::ArrowDown));
        keys.clear();
        assert!(!scroll.held(&keys, KeyCode::ArrowLeft));
    }

    #[test]
    fn legacy_page_user_binding_leaves_the_key_available() {
        let ini = b"[Hotkey]\nPageUser=85\n";
        let bindings = HotkeyBindings::from_ini_bytes(Some(ini));
        assert_eq!(bindings.command_at(85), None);
        assert!(!bindings.to_ini_string().contains("PageUser"));

        let mapped =
            HotkeyBindings::from_ini_bytes(Some(b"[Hotkey]\nStopObject=85\nPageUser=85\n"));
        assert_eq!(mapped.command_at(85), Some(HotkeyCommand::StopObject));
    }

    #[test]
    fn relation_colours_default_key_can_be_rebound_and_cleared() {
        let default = HotkeyBindings::reload_from_ini_bytes(None);
        assert_eq!(
            default.command_at(ALT_BIT | 0x41),
            Some(HotkeyCommand::RelationColors)
        );

        let rebound =
            HotkeyBindings::reload_from_ini_bytes(Some(b"[Hotkey]\nRelationColors=118\n"));
        assert_eq!(rebound.command_at(118), Some(HotkeyCommand::RelationColors));
        assert_ne!(
            rebound.command_at(ALT_BIT | 0x41),
            Some(HotkeyCommand::RelationColors)
        );

        let cleared = HotkeyBindings::reload_from_ini_bytes(Some(b"[Hotkey]\nRelationColors=0\n"));
        assert_eq!(cleared.first_key(HotkeyCommand::RelationColors), None);
    }

    #[test]
    fn team_colours_default_key_can_be_rebound_and_cleared() {
        let default = HotkeyBindings::reload_from_ini_bytes(None);
        assert_eq!(
            default.command_at(ALT_BIT | 0x54),
            Some(HotkeyCommand::TeamColours)
        );
        assert_eq!(
            default.command_at(CTRL_BIT | ALT_BIT | 0x54),
            Some(HotkeyCommand::SuperweaponTimers)
        );

        let rebound = HotkeyBindings::reload_from_ini_bytes(Some(b"[Hotkey]\nTeamColours=121\n"));
        assert_eq!(rebound.command_at(121), Some(HotkeyCommand::TeamColours));
        assert_ne!(
            rebound.command_at(ALT_BIT | 0x54),
            Some(HotkeyCommand::TeamColours)
        );

        let cleared = HotkeyBindings::reload_from_ini_bytes(Some(b"[Hotkey]\nTeamColours=0\n"));
        assert_eq!(cleared.first_key(HotkeyCommand::TeamColours), None);
    }

    #[test]
    fn serialization_collapses_duplicate_commands_and_reload_does_not_force_keys() {
        let startup =
            HotkeyBindings::from_ini_bytes(Some(b"[Hotkey]\nDelete=110\nStopObject=83\n"));
        assert_eq!(startup.first_key(HotkeyCommand::Delete), Some(46));
        let serialized = startup.to_ini_string();
        let expected = "[Hotkey]\nOptions=27\nCenterOnRadarEvent=32\nToggleHdArt=33\nDelete=110\nFormationLine=70\nRotatePrimary=73\nFerry=74\nFormationLock=79\nStopObject=83\nAutoLoad=580\nGuardZone=583\nFullScreen=1037\nRelationColors=1089\nTeamColours=1108\nLayoutEdit=1605\nPerformanceStats=1606\nThreadStats=1607\nConvenienceHelp=1608\nStringKeys=1611\nLockCursor=1612\nSuperweaponTimers=1620\n";
        assert_eq!(serialized, expected);
        let mut reloaded = HotkeyBindings::reload_from_ini_bytes(Some(serialized.as_bytes()));
        assert_eq!(reloaded.command_at(46), None);
        assert_eq!(reloaded.first_key(HotkeyCommand::Delete), Some(110));
        assert_eq!(reloaded.first_key(HotkeyCommand::AutoLoad), Some(580));
        reloaded.assign(HotkeyCommand::Options, 0).unwrap();
        reloaded
            .assign(HotkeyCommand::CenterOnRadarEvent, 0)
            .unwrap();
        let serialized = reloaded.to_ini_string();
        let reloaded = HotkeyBindings::reload_from_ini_bytes(Some(serialized.as_bytes()));
        assert_eq!(reloaded.command_at(VK_ESCAPE), None);
        assert_eq!(reloaded.command_at(VK_SPACE), None);
        assert_eq!(reloaded.command_at(110), Some(HotkeyCommand::Delete));
        assert_eq!(reloaded.command_at(83), Some(HotkeyCommand::StopObject));
    }

    #[test]
    fn keypad_decimal_and_operators_keep_their_win32_identities() {
        for (text, expected) in [
            (".", 110),
            (",", 110),
            ("*", 106),
            ("+", 107),
            ("-", 109),
            ("/", 111),
        ] {
            let mut bindings = HotkeyBindings::default();
            bindings
                .assign(HotkeyCommand::StopObject, expected)
                .unwrap();
            assert_eq!(
                logical_virtual_key(&character(text), KeyLocation::Numpad),
                Some(expected)
            );
            assert_eq!(
                bindings.resolve(
                    &character(text),
                    KeyLocation::Numpad,
                    ModifiersState::empty()
                ),
                Some(HotkeyCommand::StopObject)
            );
        }

        for location in [KeyLocation::Standard, KeyLocation::Numpad] {
            assert_eq!(
                logical_virtual_key(&Key::Named(NamedKey::Delete), location),
                Some(46)
            );
        }
    }

    fn modifiers(shift: bool, ctrl: bool, alt: bool) -> ModifiersState {
        let mut value = ModifiersState::empty();
        value.set(ModifiersState::SHIFT, shift);
        value.set(ModifiersState::CONTROL, ctrl);
        value.set(ModifiersState::ALT, alt);
        value
    }

    fn character(value: &str) -> Key {
        Key::Character(value.into())
    }

    #[test]
    fn ares_commands_register_before_unit_tab_without_a_key() {
        let catalog = catalog::registered_commands();
        let at = catalog
            .iter()
            .position(|row| row.ini_name == "TogglePower")
            .expect("TogglePower is registered");
        assert_eq!(catalog[at + 1].command, HotkeyCommand::UnitTab);
        assert_eq!(catalog[at - 1].command, HotkeyCommand::FpsCounter);
        assert_eq!(catalog[at - 1].ini_name, "FPSCounter");
        assert_eq!(catalog[at - 1].category_key, "TXT_DEVELOPMENT");
        assert_eq!(catalog[at].name_key, "TXT_TOGGLE_POWER");
        assert_eq!(catalog[at].category_key, "TXT_INTERFACE");
        assert_eq!(
            HotkeyBindings::from_ini_bytes(Some(b"[Hotkey]\nTogglePower=80\n"))
                .first_key(HotkeyCommand::TogglePower),
            Some(80)
        );
        assert_eq!(
            HotkeyBindings::from_ini_bytes(None).first_key(HotkeyCommand::TogglePower),
            None
        );
    }

    #[test]
    fn autoload_registers_its_category_and_ctrl_d_default() {
        let catalog = catalog::registered_commands();
        let row = catalog
            .iter()
            .find(|row| row.ini_name == "AutoLoad")
            .expect("AutoLoad is registered");
        assert_eq!(row.command, HotkeyCommand::AutoLoad);
        assert_eq!(row.category_key, catalog::JIM_CATEGORY_KEY);
        assert_eq!(row.name_key, "JIM:AutoLoad");
        assert_eq!(command_from_name("AutoLoad"), Some(HotkeyCommand::AutoLoad));

        let bindings = HotkeyBindings::from_ini_bytes(None);
        assert_eq!(
            bindings.first_key(HotkeyCommand::AutoLoad),
            Some(CTRL_BIT | 0x44)
        );
        assert_eq!(
            bindings.resolve(
                &character("d"),
                KeyLocation::Standard,
                ModifiersState::CONTROL
            ),
            Some(HotkeyCommand::AutoLoad)
        );

        assert_eq!(
            bindings.resolve(
                &character("d"),
                KeyLocation::Standard,
                ModifiersState::empty()
            ),
            None
        );

        let remapped = HotkeyBindings::from_ini_bytes(Some(b"[Hotkey]\nAutoLoad=88\n"));
        assert_eq!(remapped.first_key(HotkeyCommand::AutoLoad), Some(88));
        let occupied = HotkeyBindings::from_ini_bytes(Some(b"[Hotkey]\nStopObject=580\n"));
        assert_eq!(
            occupied.command_at(CTRL_BIT | 0x44),
            Some(HotkeyCommand::StopObject)
        );
        assert_eq!(occupied.first_key(HotkeyCommand::AutoLoad), None);

        let mut cleared = HotkeyBindings::from_ini_bytes(None);
        cleared.assign(HotkeyCommand::AutoLoad, 0).unwrap();
        assert_eq!(cleared.first_key(HotkeyCommand::AutoLoad), None);
        let saved = cleared.to_ini_string();
        assert!(saved.ends_with("AutoLoad=0\n"), "{saved}");
        let reloaded = HotkeyBindings::reload_from_ini_bytes(Some(saved.as_bytes()));
        assert_eq!(reloaded.first_key(HotkeyCommand::AutoLoad), None);
        assert_eq!(
            HotkeyBindings::reload_from_ini_bytes(None).first_key(HotkeyCommand::AutoLoad),
            Some(CTRL_BIT | 0x44)
        );
    }

    #[test]
    fn formation_line_takes_f_and_follow_moves_until_the_player_moves_it_back() {
        let mut bindings = HotkeyBindings::from_ini_bytes(Some(b"[Hotkey]\nFollow=70\n"));
        assert_eq!(bindings.command_at(70), Some(HotkeyCommand::FormationLine));
        assert_eq!(bindings.first_key(HotkeyCommand::Follow), Some(86));

        for (held, command) in [
            (
                modifiers(true, false, false),
                Some(HotkeyCommand::FormationLine),
            ),
            (modifiers(false, true, false), None),
        ] {
            assert_eq!(
                bindings.resolve(&character("f"), KeyLocation::Standard, held),
                command
            );
        }

        bindings.assign(HotkeyCommand::Follow, 70).unwrap();
        let saved = bindings.to_ini_string();
        assert!(saved.contains("\nFormationLine=0\n"), "{saved}");
        let reloaded = HotkeyBindings::reload_from_ini_bytes(Some(saved.as_bytes()));
        assert_eq!(reloaded.command_at(70), Some(HotkeyCommand::Follow));
        assert_eq!(reloaded.first_key(HotkeyCommand::FormationLine), None);

        let taken = HotkeyBindings::from_ini_bytes(Some(b"[Hotkey]\nFollow=70\nStopObject=86\n"));
        assert_eq!(taken.command_at(70), Some(HotkeyCommand::FormationLine));
        assert_eq!(taken.command_at(86), Some(HotkeyCommand::StopObject));

        assert_eq!(taken.command_at(0x21), Some(HotkeyCommand::ToggleHdArt));
    }

    #[test]
    fn jim_shortcuts_keep_their_default_keys_beside_retail_bindings() {
        let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let archive = assets.get_archive_ref("KEYBOARDMD.INI");
        assert!(archive.is_some(), "retail KEYBOARDMD.INI");
        let mut bindings = HotkeyBindings::from_ini_bytes(archive);
        for (command, key) in [
            (HotkeyCommand::PerformanceStats, 0x646),
            (HotkeyCommand::ThreadStats, 0x647),
            (HotkeyCommand::LockCursor, 0x64c),
            (HotkeyCommand::FullScreen, 0x40d),
            (HotkeyCommand::StringKeys, 0x64b),
            (HotkeyCommand::LayoutEdit, 0x645),
            (HotkeyCommand::FormationLock, 0x4f),

            (HotkeyCommand::Ferry, 0x4a),

            (HotkeyCommand::GuardZone, 0x247),

            (HotkeyCommand::RotatePrimary, 0x49),
        ] {
            assert_eq!(bindings.first_key(command), Some(key), "{command:?}");
        }
        assert_eq!(
            bindings.window_command(
                &character("f"),
                KeyLocation::Standard,
                modifiers(false, true, true)
            ),
            Some(HotkeyCommand::PerformanceStats)
        );
        #[cfg(not(windows))]
        assert_eq!(crate::app::input::keyboard::key_name(0x40d), "Alt+Enter");

        bindings.assign(HotkeyCommand::PerformanceStats, 0).unwrap();
        let saved = bindings.to_ini_string();
        assert!(saved.contains("\nPerformanceStats=0\n"), "{saved}");
        let reloaded = HotkeyBindings::reload_from_ini_bytes(Some(saved.as_bytes()));
        assert_eq!(reloaded.first_key(HotkeyCommand::PerformanceStats), None);
        assert_eq!(reloaded.first_key(HotkeyCommand::LockCursor), Some(0x64c));
    }

    #[test]
    fn jim_window_keys_leave_typing_keys_to_the_battle() {
        let mut bindings = HotkeyBindings::from_ini_bytes(None);
        bindings.assign(HotkeyCommand::FullScreen, 0x7a).unwrap();
        bindings
            .assign(HotkeyCommand::PerformanceStats, 0x47)
            .unwrap();
        bindings
            .assign(HotkeyCommand::LockCursor, ALT_BIT | 0x47)
            .unwrap();
        let none = ModifiersState::empty();
        let standard = KeyLocation::Standard;
        assert_eq!(
            bindings.window_command(&Key::Named(NamedKey::F11), standard, none),
            Some(HotkeyCommand::FullScreen)
        );
        assert_eq!(
            bindings.window_command(&character("g"), standard, none),
            None
        );
        assert_eq!(
            bindings.resolve(&character("g"), standard, none),
            Some(HotkeyCommand::PerformanceStats)
        );
        assert_eq!(
            bindings.window_command(&character("g"), standard, modifiers(false, false, true)),
            Some(HotkeyCommand::LockCursor)
        );
        assert_eq!(
            bindings.window_command(&character("k"), standard, modifiers(false, true, true)),
            Some(HotkeyCommand::StringKeys)
        );
    }

    #[test]
    fn parser_skips_unknown_and_zero_entries() {
        let bindings = HotkeyBindings::from_ini_bytes(Some(
            b"[Hotkey]\nStopObject=83\nUnknownCommand=71\nDeployObject=0\n",
        ));
        assert_eq!(
            bindings.resolve(
                &character("s"),
                KeyLocation::Standard,
                ModifiersState::empty()
            ),
            Some(HotkeyCommand::StopObject)
        );
        assert_eq!(
            bindings.resolve(
                &character("g"),
                KeyLocation::Standard,
                ModifiersState::empty()
            ),
            None
        );
        assert_eq!(
            bindings.resolve(
                &character("d"),
                KeyLocation::Standard,
                ModifiersState::empty()
            ),
            None
        );
    }

    #[test]
    fn forced_bindings_override_archive_rows() {
        let bindings = HotkeyBindings::from_ini_bytes(Some(
            b"[Hotkey]\nStopObject=27\nDeployObject=32\nGuardObject=46\n",
        ));
        assert_eq!(
            bindings.resolve(
                &Key::Named(NamedKey::Escape),
                KeyLocation::Standard,
                ModifiersState::empty()
            ),
            Some(HotkeyCommand::Options)
        );
        assert_eq!(
            bindings.resolve(
                &Key::Named(NamedKey::Space),
                KeyLocation::Standard,
                ModifiersState::empty()
            ),
            Some(HotkeyCommand::CenterOnRadarEvent)
        );
        assert_eq!(
            bindings.resolve(
                &Key::Named(NamedKey::Delete),
                KeyLocation::Standard,
                ModifiersState::empty()
            ),
            Some(HotkeyCommand::Delete)
        );
    }

    #[test]
    fn paused_capture_admits_only_escape() {
        assert!(input_admitted_while_paused(
            true,
            &Key::Named(NamedKey::Escape)
        ));
        assert!(!input_admitted_while_paused(true, &character("s")));
        assert!(input_admitted_while_paused(false, &character("s")));
    }

    #[test]
    fn exact_modifiers_resolve_group_commands_and_reject_two_modifier_chords() {
        let bindings = HotkeyBindings::from_ini_bytes(Some(
            b"[Hotkey]\nTeamSelect_1=49\nTeamAddSelect_1=305\nTeamCreate_1=561\nTeamCenter_1=1073\n",
        ));
        let key = character("1");
        assert_eq!(
            bindings.resolve(&key, KeyLocation::Standard, ModifiersState::empty()),
            Some(HotkeyCommand::TeamSelect(1))
        );
        assert_eq!(
            bindings.resolve(&key, KeyLocation::Standard, modifiers(true, false, false)),
            Some(HotkeyCommand::TeamAddSelect(1))
        );
        assert_eq!(
            bindings.resolve(&key, KeyLocation::Standard, modifiers(false, true, false)),
            Some(HotkeyCommand::TeamCreate(1))
        );
        assert_eq!(
            bindings.resolve(&key, KeyLocation::Standard, modifiers(false, false, true)),
            Some(HotkeyCommand::TeamCenter(1))
        );
        assert_eq!(
            bindings.resolve(&key, KeyLocation::Standard, modifiers(true, true, false)),
            None
        );
    }

    #[test]
    fn modifier_accepting_commands_survive_their_modifier_and_defaults_do_not() {
        let bindings = HotkeyBindings::from_ini_bytes(Some(
            b"[Hotkey]\nTypeSelect=84\nCombatantSelect=80\nVeterancyNav=89\nPlanningMode=90\nStopObject=83\n",
        ));

        for (letter, command) in [
            ("t", HotkeyCommand::TypeSelect),
            ("p", HotkeyCommand::CombatantSelect),
            ("y", HotkeyCommand::VeterancyNav),
        ] {
            let key = character(letter);
            assert_eq!(
                bindings.resolve(&key, KeyLocation::Standard, ModifiersState::empty()),
                Some(command),
            );
            assert_eq!(
                bindings.resolve(&key, KeyLocation::Standard, modifiers(true, false, false)),
                Some(command),
            );
            assert_eq!(
                bindings.resolve(&key, KeyLocation::Standard, modifiers(true, true, false)),
                Some(command),
            );

            assert_ne!(
                bindings.resolve(&key, KeyLocation::Standard, modifiers(false, true, false)),
                Some(command),
            );
            assert_ne!(
                bindings.resolve(&key, KeyLocation::Standard, modifiers(false, false, true)),
                Some(command),
            );
        }

        let planning = character("z");
        for held in [
            ModifiersState::empty(),
            modifiers(true, false, false),
            modifiers(false, true, false),
            modifiers(false, false, true),
            modifiers(true, true, false),
        ] {
            assert_eq!(
                bindings.resolve(&planning, KeyLocation::Standard, held),
                Some(HotkeyCommand::PlanningMode),
            );
        }

        let stop = character("s");
        assert_eq!(
            bindings.resolve(&stop, KeyLocation::Standard, ModifiersState::empty()),
            Some(HotkeyCommand::StopObject),
        );
        for held in [
            modifiers(true, false, false),
            modifiers(false, true, false),
            modifiers(false, false, true),
        ] {
            assert_eq!(bindings.resolve(&stop, KeyLocation::Standard, held), None);
        }
    }

    #[test]
    fn second_lookup_still_wins_for_default_gated_commands() {
        let bindings = HotkeyBindings::from_ini_bytes(Some(
            b"[Hotkey]\nStopObject=83\nScreenCapture=339\nTypeSelect=84\n",
        ));
        assert_eq!(
            bindings.resolve(
                &character("s"),
                KeyLocation::Standard,
                modifiers(true, false, false)
            ),
            Some(HotkeyCommand::ScreenCapture),
        );
        assert_eq!(
            bindings.resolve(
                &character("t"),
                KeyLocation::Standard,
                modifiers(true, false, false)
            ),
            Some(HotkeyCommand::TypeSelect),
        );
    }

    #[test]
    fn shifted_symbol_routes_through_modifier_free_logical_key() {
        let bindings = HotkeyBindings::from_ini_bytes(Some(
            b"[Hotkey]\nTeamAddSelect_1=305\nScreenCapture=339\n",
        ));
        let raw_shifted_digit = character("!");
        let modifier_free_digit = character("1");
        let selected_digit = binding_logical_key(
            &raw_shifted_digit,
            &modifier_free_digit,
            KeyLocation::Standard,
        );

        assert_eq!(selected_digit, &modifier_free_digit);
        assert_eq!(
            bindings.resolve_event(
                selected_digit,
                KeyLocation::Standard,
                modifiers(true, false, false),
            ),
            HotkeyResolution::Command(HotkeyCommand::TeamAddSelect(1))
        );

        let raw_shifted_letter = character("S");
        let modifier_free_letter = character("s");
        let selected_letter = binding_logical_key(
            &raw_shifted_letter,
            &modifier_free_letter,
            KeyLocation::Standard,
        );
        assert_eq!(
            bindings.resolve_event(
                selected_letter,
                KeyLocation::Standard,
                modifiers(true, false, false),
            ),
            HotkeyResolution::Command(HotkeyCommand::ScreenCapture)
        );
        assert_eq!(
            logical_virtual_key(&raw_shifted_letter, KeyLocation::Standard),
            logical_virtual_key(&modifier_free_letter, KeyLocation::Standard)
        );
    }

    #[test]
    fn numlock_on_digits_resolve_sidebar_bindings() {
        let bindings =
            HotkeyBindings::from_ini_bytes(Some(b"[Hotkey]\nSidebarDown=98\nSidebarUp=104\n"));
        for (raw, without_modifiers, expected) in [
            (
                character("2"),
                Key::Named(NamedKey::ArrowDown),
                HotkeyCommand::SidebarDown,
            ),
            (
                character("8"),
                Key::Named(NamedKey::ArrowUp),
                HotkeyCommand::SidebarUp,
            ),
        ] {
            let key = binding_logical_key(&raw, &without_modifiers, KeyLocation::Numpad);
            assert_eq!(
                bindings.resolve_event(key, KeyLocation::Numpad, ModifiersState::empty()),
                HotkeyResolution::Command(expected)
            );
        }
    }

    #[test]
    fn numlock_off_named_arrows_remain_arrow_fallbacks() {
        let bindings = HotkeyBindings::from_ini_bytes(None);
        for (key, expected) in [
            (Key::Named(NamedKey::ArrowDown), HotkeyFallback::ArrowDown),
            (Key::Named(NamedKey::ArrowUp), HotkeyFallback::ArrowUp),
        ] {
            let without_modifiers = character("5");
            let selected = binding_logical_key(&key, &without_modifiers, KeyLocation::Numpad);
            assert_eq!(
                bindings.resolve_event(selected, KeyLocation::Numpad, ModifiersState::empty()),
                HotkeyResolution::Fallback(expected)
            );
        }
    }

    #[test]
    fn held_scroll_keys_canonicalize_keypad_fallbacks_and_preserve_binding_precedence() {
        use winit::keyboard::KeyCode;

        assert_eq!(
            fallback_scroll_key(HotkeyResolution::Fallback(HotkeyFallback::ArrowDown)),
            Some(KeyCode::ArrowDown)
        );
        assert_eq!(
            fallback_scroll_key(HotkeyResolution::Command(HotkeyCommand::SidebarDown)),
            None
        );
        assert_eq!(
            physical_scroll_key(KeyCode::Numpad2),
            Some(KeyCode::ArrowDown)
        );
        assert_eq!(
            physical_scroll_key(KeyCode::ArrowLeft),
            Some(KeyCode::ArrowLeft)
        );
    }

    #[test]
    fn keypad_clear_resolves_center_view_and_standard_arrow_stays_fallback() {
        let bindings = HotkeyBindings::from_ini_bytes(Some(b"[Hotkey]\nCenterView=12\n"));
        assert_eq!(
            bindings.resolve_event(
                &Key::Named(NamedKey::Clear),
                KeyLocation::Numpad,
                ModifiersState::empty(),
            ),
            HotkeyResolution::Command(HotkeyCommand::CenterView)
        );
        assert_eq!(
            bindings.resolve_event(
                &Key::Named(NamedKey::ArrowLeft),
                KeyLocation::Standard,
                ModifiersState::empty(),
            ),
            HotkeyResolution::Fallback(HotkeyFallback::ArrowLeft)
        );
    }

    #[test]
    fn unclaimed_tab_and_arrows_resolve_to_hardcoded_fallbacks() {
        let bindings = HotkeyBindings::from_ini_bytes(None);
        assert_eq!(
            bindings.resolve_event(
                &Key::Named(NamedKey::Tab),
                KeyLocation::Standard,
                ModifiersState::empty(),
            ),
            HotkeyResolution::Fallback(HotkeyFallback::DiplomacyDialog)
        );
        assert_eq!(
            bindings.resolve_event(
                &Key::Named(NamedKey::ArrowLeft),
                KeyLocation::Standard,
                modifiers(true, false, false),
            ),
            HotkeyResolution::Fallback(HotkeyFallback::ArrowLeft)
        );
    }

    #[test]
    fn ini_binding_claims_tab_or_arrow_before_fallback() {
        let bindings =
            HotkeyBindings::from_ini_bytes(Some(b"[Hotkey]\nStopObject=9\nDeployObject=37\n"));
        assert_eq!(
            bindings.resolve_event(
                &Key::Named(NamedKey::Tab),
                KeyLocation::Standard,
                ModifiersState::empty(),
            ),
            HotkeyResolution::Command(HotkeyCommand::StopObject)
        );
        assert_eq!(
            bindings.resolve_event(
                &Key::Named(NamedKey::ArrowLeft),
                KeyLocation::Standard,
                ModifiersState::empty(),
            ),
            HotkeyResolution::Command(HotkeyCommand::DeployObject)
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn portable_oem_shortcuts_roundtrip_saved_bindings() {

        for (text, vk) in [
            (";", 0xba),
            ("=", 0xbb),
            (",", 0xbc),
            ("-", 0xbd),
            (".", 0xbe),
            ("/", 0xbf),
            ("`", 0xc0),
            ("[", 0xdb),
            ("\\", 0xdc),
            ("]", 0xdd),
            ("'", 0xde),
        ] {
            let key = character(text);
            assert_eq!(logical_virtual_key(&key, KeyLocation::Standard), Some(vk));
            let mut bindings = HotkeyBindings::default();
            bindings
                .assign(HotkeyCommand::StopObject, vk | CTRL_BIT)
                .unwrap();
            let saved = bindings.to_ini_string();
            let bindings = HotkeyBindings::reload_from_ini_bytes(Some(saved.as_bytes()));
            assert_eq!(
                bindings.resolve_event(&key, KeyLocation::Standard, ModifiersState::CONTROL),
                HotkeyResolution::Command(HotkeyCommand::StopObject),
                "{text}"
            );
        }
    }

    #[test]
    fn reloaded_escape_binding_precedes_the_native_options_fallback() {
        let custom = HotkeyBindings::reload_from_ini_bytes(Some(b"[Hotkey]\nStopObject=27\n"));
        assert_eq!(
            custom.resolve_event(
                &Key::Named(NamedKey::Escape),
                KeyLocation::Standard,
                ModifiersState::empty()
            ),
            HotkeyResolution::Command(HotkeyCommand::StopObject)
        );
        for bindings in [custom, HotkeyBindings::default()] {
            assert_eq!(
                bindings.resolve_event(
                    &Key::Named(NamedKey::Escape),
                    KeyLocation::Standard,
                    ModifiersState::SHIFT
                ),
                HotkeyResolution::Command(HotkeyCommand::Options)
            );
        }
    }
}

#[cfg(all(test, tests_app_input_d_z))]
mod modifier_owner_tests {
    use super::*;

    #[derive(Default)]
    struct Views {
        held: HeldModifierKeys,
        live: ModifiersState,
        gameplay: ModifiersState,
    }

    impl Views {
        fn edge(&mut self, code: KeyCode, pressed: bool, paused: bool) -> bool {
            record_modifier_key(
                &mut self.held,
                &mut self.live,
                &mut self.gameplay,
                code,
                pressed,
                paused,
            )
        }
    }

    #[test]
    fn child_capture_modifier_and_parent_release_do_not_leak_into_resumed_commands() {
        let mut views = Views::default();
        assert!(views.edge(KeyCode::ShiftLeft, true, true));
        assert!(views.edge(KeyCode::ControlLeft, true, true));
        assert_eq!(modifier_bits(views.live), 0x300);
        assert!(views.gameplay.is_empty());

        assert!(views.edge(KeyCode::ShiftLeft, false, true));
        assert!(views.edge(KeyCode::ControlLeft, false, true));
        assert!(views.live.is_empty());
        assert!(views.gameplay.is_empty());
        assert!(views.edge(KeyCode::AltLeft, true, false));
        assert_eq!(views.live, views.gameplay);
        assert_eq!(modifier_bits(views.gameplay), 0x400);
    }

    #[test]
    fn modifier_sides_release_independently() {
        let mut views = Views::default();
        assert!(!views.edge(KeyCode::KeyA, true, false));
        assert!(views.gameplay.is_empty());
        assert!(views.edge(KeyCode::ControlLeft, true, false));
        assert!(views.edge(KeyCode::ControlRight, true, false));
        assert!(views.edge(KeyCode::ControlLeft, false, false));
        assert_eq!(views.gameplay, ModifiersState::CONTROL);
        assert!(views.edge(KeyCode::ControlRight, false, false));
        assert!(views.gameplay.is_empty());
    }
}

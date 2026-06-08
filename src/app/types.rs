use crate::util::time::{Duration, Instant};

use winit::keyboard::KeyCode;

pub(crate) const CLEAR_COLOR: wgpu::Color = wgpu::Color {
    r: 0.0,
    g: 0.0,
    b: 0.0,
    a: 1.0,
};

pub(crate) const SIM_TICK_HZ: u32 = crate::util::fixed_math::SIM_TICK_HZ;

pub(crate) const SIM_TICK_MS: u32 = 1000 / SIM_TICK_HZ;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OrderMode {
    Move,
    AttackMove,
}

#[derive(Debug, Default)]
pub(crate) struct TypeSelectInputState {
    pressed_at: Option<Instant>,
    physical_key: Option<KeyCode>,
    selection_mode: SelectionNavigationMode,
    pub(crate) across_map: bool,
    pub(crate) last_outcome: Option<TypeSelectOutcome>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum SelectionNavigationMode {
    #[default]
    Ordinary,
    Combatant,
    Type,
    Health,
    Veterancy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CategoryNavigationKind {
    Health,
    Veterancy,
}

impl CategoryNavigationKind {
    fn selection_mode(self) -> SelectionNavigationMode {
        match self {
            Self::Health => SelectionNavigationMode::Health,
            Self::Veterancy => SelectionNavigationMode::Veterancy,
        }
    }
}

impl TypeSelectInputState {
    pub(crate) fn held(&self) -> bool {
        self.pressed_at.is_some()
    }

    pub(crate) fn owns_key(&self, physical_key: KeyCode) -> bool {
        self.physical_key == Some(physical_key)
    }

    pub(crate) fn press(&mut self, physical_key: KeyCode, now: Instant, repeat: bool) {
        if repeat || self.pressed_at.is_some() {
            return;
        }
        self.pressed_at = Some(now);
        self.physical_key = Some(physical_key);
    }

    pub(crate) fn release(&mut self, physical_key: KeyCode, now: Instant) -> bool {
        if self.physical_key != Some(physical_key) {
            return false;
        }
        self.physical_key = None;
        let Some(pressed_at) = self.pressed_at.take() else {
            return false;
        };
        now.saturating_duration_since(pressed_at) <= Duration::from_millis(500)
    }

    pub(crate) fn clear_held(&mut self) {
        self.pressed_at = None;
        self.physical_key = None;
    }

    pub(crate) fn note_successful_selection_mutation(&mut self, clear_scope: bool) {
        self.selection_mode = SelectionNavigationMode::Ordinary;
        if clear_scope {
            self.across_map = false;
            self.last_outcome = None;
        }
    }

    pub(crate) fn prepare_tap_scope(&mut self) {
        if self.selection_mode != SelectionNavigationMode::Type {
            self.across_map = false;
        }
    }

    pub(crate) fn finish_tap(&mut self, outcome: TypeSelectOutcome, across_map: bool) {
        self.selection_mode = SelectionNavigationMode::Type;
        self.across_map = across_map;
        self.last_outcome = Some(outcome);
    }

    pub(crate) fn prepare_combatant_scope(&mut self) {
        if self.selection_mode != SelectionNavigationMode::Combatant {
            self.across_map = false;
        }
    }

    pub(crate) fn finish_combatant_selection(
        &mut self,
        outcome: TypeSelectOutcome,
        across_map: bool,
    ) {
        self.selection_mode = SelectionNavigationMode::Combatant;
        self.across_map = across_map;
        self.last_outcome = Some(outcome);
    }

    pub(crate) fn reset_scope(&mut self) {
        self.note_successful_selection_mutation(true);
    }

    pub(crate) fn category_navigation_continues(&self, kind: CategoryNavigationKind) -> bool {
        self.selection_mode == kind.selection_mode()
    }

    pub(crate) fn selection_scope_view(&self) -> (&'static str, bool, Option<&'static str>) {
        let mode = match self.selection_mode {
            SelectionNavigationMode::Ordinary => "ordinary",
            SelectionNavigationMode::Combatant => "combatant",
            SelectionNavigationMode::Type => "type",
            SelectionNavigationMode::Health => "health",
            SelectionNavigationMode::Veterancy => "veterancy",
        };
        (
            mode,
            self.across_map,
            self.last_outcome.map(TypeSelectOutcome::csf_key),
        )
    }

    pub(crate) fn finish_category_navigation(
        &mut self,
        kind: CategoryNavigationKind,
        has_candidates: bool,
    ) {
        self.note_successful_selection_mutation(false);
        self.last_outcome = None;
        if has_candidates {
            self.selection_mode = kind.selection_mode();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TypeSelectOutcome {
    Empty,
    Map,
    Screen,
}

impl TypeSelectOutcome {
    pub(crate) const fn csf_key(self) -> &'static str {
        match self {
            Self::Empty => "MSG:NothingSelected",
            Self::Map => "MSG:SelAcrossMap",
            Self::Screen => "MSG:SelAcrossScreen",
        }
    }
}

pub(crate) use crate::render::cursor_atlas::{CursorId, SoftwareCursor, SoftwareCursorSequence};

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn health_and_type_navigation_share_selection_mode_reset() {
        let mut input = TypeSelectInputState::default();
        input.finish_category_navigation(CategoryNavigationKind::Health, true);
        assert!(input.category_navigation_continues(CategoryNavigationKind::Health));
        input.finish_tap(TypeSelectOutcome::Map, true);
        assert!(!input.category_navigation_continues(CategoryNavigationKind::Health));
        input.finish_category_navigation(CategoryNavigationKind::Health, true);
        assert!(input.across_map);
        input.note_successful_selection_mutation(false);
        assert!(!input.category_navigation_continues(CategoryNavigationKind::Health));
        input.finish_category_navigation(CategoryNavigationKind::Veterancy, true);
        assert!(input.category_navigation_continues(CategoryNavigationKind::Veterancy));
        assert!(!input.category_navigation_continues(CategoryNavigationKind::Health));
        assert!(input.across_map);
        input.finish_category_navigation(CategoryNavigationKind::Veterancy, false);
        assert!(!input.category_navigation_continues(CategoryNavigationKind::Veterancy));
    }

    #[test]
    fn item83_type_select_release_window_is_inclusive_and_repeat_does_not_rearm() {
        let start = Instant::now();
        let mut state = TypeSelectInputState::default();
        state.press(KeyCode::KeyT, start, false);
        state.press(KeyCode::KeyT, start + Duration::from_millis(400), true);
        assert!(state.release(KeyCode::KeyT, start + Duration::from_millis(500)));

        state.press(KeyCode::KeyT, start, false);
        assert!(!state.release(KeyCode::KeyT, start + Duration::from_millis(501)));
        assert!(!state.held());
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScrollDir {
    N,
    NE,
    E,
    SE,
    S,
    SW,
    W,
    NW,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CursorFeedbackKind {

    Default,

    Select,
    Move,
    AttackMove,
    GuardArea,
    FriendlyUnit,
    FriendlyStructure,
    EnemyUnit,
    EnemyStructure,
    EnemyOutOfRange,

    Harvest,
    Invalid,
    PlaceValid,
    PlaceInvalid,

    Scroll(ScrollDir),

    ScrollBlocked(ScrollDir),

    Pan,

    PanBlocked(ScrollDir),

    Minimap(CursorId),

    Deploy,
    NoDeploy,

    Enter,

    EnterTunnel,

    Grind,

    NoEnter,

    Tote,

    Heal,

    EngineerDamage,

    RepairAction(bool),

    Demolish,

    WeaponDemolish,

    AirStrike,

    IvanBomb,

    NoIvanBomb,

    DisarmBomb,

    Detonate,

    TogglePower(bool),

    RepairMode(bool),

    SellMode(bool),

    SellUnit,

    SuperWeaponTarget(CursorId),

    PlaceBeacon,

    AresAction(u16),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HoverTargetKind {
    FriendlyUnit,
    FriendlyStructure,
    EnemyUnit,
    EnemyStructure,
    HiddenEnemy,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TargetingMode {

    BuildingPlacement(crate::app::input::state::BuildingPlacementTarget),

    SuperWeapon(String),
}

impl TargetingMode {
    pub fn as_building_placement(&self) -> Option<&str> {
        match self {
            Self::BuildingPlacement(target) => Some(target.type_id()),
            _ => None,
        }
    }

    pub fn as_super_weapon(&self) -> Option<&str> {
        match self {
            Self::SuperWeapon(s) => Some(s.as_str()),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InGameMenuState {

    #[default]
    Closed,

    Menu,

    Surrender,

    AbortConfirm,

    Sound,

    Keyboard,

    Diplomacy,

    MissionBriefing,

    SavedGame(crate::ui::skirmish_shell::SavedSeedMode),
}

impl InGameMenuState {

    pub fn is_open(self) -> bool {
        !matches!(self, Self::Closed)
    }

    pub fn draws_over_battlefield(self) -> bool {
        matches!(self, Self::Surrender)
    }

    pub fn on_escape(self) -> Self {
        match self {

            Self::Closed => Self::Menu,

            Self::Menu => Self::Menu,

            Self::AbortConfirm => Self::AbortConfirm,

            Self::SavedGame(_) | Self::Sound | Self::Diplomacy | Self::MissionBriefing => self,
            Self::Keyboard => Self::Menu,

            Self::Surrender => Self::Closed,
        }
    }
}

pub fn escape_belongs_to_modal_machine(state: InGameMenuState) -> bool {
    state.is_open()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AbortConfirmAction {

    None,

    Cancel,

    Leave,

    Restart,

    LeaveDestruct,

    Observe,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModalOutcome {

    Stay,

    Enter(InGameMenuState),

    LeaveMatch { destruct: bool },

    Observe,

    RestartScenario,
}

pub fn resolve_abort_action(action: AbortConfirmAction) -> ModalOutcome {
    match action {
        AbortConfirmAction::None => ModalOutcome::Stay,
        AbortConfirmAction::Cancel => ModalOutcome::Enter(InGameMenuState::Closed),
        AbortConfirmAction::Leave => ModalOutcome::LeaveMatch { destruct: false },
        AbortConfirmAction::LeaveDestruct => ModalOutcome::LeaveMatch { destruct: true },
        AbortConfirmAction::Restart => ModalOutcome::RestartScenario,
        AbortConfirmAction::Observe => ModalOutcome::Observe,
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    #[test]
    fn only_the_closed_state_lets_the_mission_run() {
        assert!(!InGameMenuState::Closed.is_open());
        assert!(InGameMenuState::Menu.is_open());
        assert!(InGameMenuState::AbortConfirm.is_open());
        assert!(InGameMenuState::Keyboard.is_open());
        assert!(InGameMenuState::Diplomacy.is_open());
        assert!(InGameMenuState::MissionBriefing.is_open());
    }

    #[test]
    fn escape_keeps_diplomacy_and_the_briefing_open() {
        for state in [InGameMenuState::Diplomacy, InGameMenuState::MissionBriefing] {
            assert_eq!(state.on_escape(), state);
            assert!(escape_belongs_to_modal_machine(state));
        }
    }

    #[test]
    fn no_choice_leaves_the_modal_alone() {
        assert_eq!(
            resolve_abort_action(AbortConfirmAction::None),
            ModalOutcome::Stay
        );
    }

    #[test]
    fn keyboard_returns_to_the_menu_not_to_the_mission() {
        assert_eq!(InGameMenuState::Keyboard.on_escape(), InGameMenuState::Menu);
    }

    #[test]
    fn abort_cancel_resumes_the_mission_instead_of_returning_to_the_menu() {
        assert_eq!(
            resolve_abort_action(AbortConfirmAction::Cancel),
            ModalOutcome::Enter(InGameMenuState::Closed)
        );
        assert_eq!(
            InGameMenuState::AbortConfirm.on_escape(),
            InGameMenuState::AbortConfirm
        );
    }

    #[test]
    fn confirm_abort_leaves_the_match() {
        assert_eq!(
            resolve_abort_action(AbortConfirmAction::Leave),
            ModalOutcome::LeaveMatch { destruct: false }
        );
    }

    #[test]
    fn network_leave_and_observe_destruct_the_local_house() {
        assert_eq!(
            resolve_abort_action(AbortConfirmAction::LeaveDestruct),
            ModalOutcome::LeaveMatch { destruct: true }
        );
        assert_eq!(
            resolve_abort_action(AbortConfirmAction::Observe),
            ModalOutcome::Observe
        );
    }

    #[test]
    fn campaign_restart_requests_a_scenario_restart() {
        assert_eq!(
            resolve_abort_action(AbortConfirmAction::Restart),
            ModalOutcome::RestartScenario
        );
    }

    #[test]
    fn escape_opens_and_closes_the_menu() {
        assert_eq!(InGameMenuState::Closed.on_escape(), InGameMenuState::Menu);
        assert_eq!(InGameMenuState::Menu.on_escape(), InGameMenuState::Menu);
    }

    #[test]
    fn closed_world_resolves_escape_bindings_before_opening_the_menu() {
        assert!(!escape_belongs_to_modal_machine(InGameMenuState::Closed,));
        for open in [
            InGameMenuState::Menu,
            InGameMenuState::AbortConfirm,
            InGameMenuState::Keyboard,
        ] {
            assert!(escape_belongs_to_modal_machine(open));
        }
    }
}

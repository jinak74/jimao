use jimao_gui::{NodeKind, NodeSpec, Prop, Value};

use super::descriptor::DialogResourceId;
use super::geom::{self, RectPx};
use super::in_game_shell::{self, InGameShellLayout};

pub const DIALOG: DialogResourceId = DialogResourceId(0xB6);

pub const QUESTION: u16 = 0xFFFF;

pub const QUESTION_LABEL: (&str, &str) = ("GUI:AskAbortMission", "What would you like to do?");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AbortButton {
    Leave,

    Secondary,
    Resume,
}

impl AbortButton {
    pub const ALL: [Self; 3] = [Self::Leave, Self::Secondary, Self::Resume];

    pub const fn id(self) -> u16 {
        match self {
            Self::Leave => 0x6C9,
            Self::Secondary => 0x712,
            Self::Resume => 0x686,
        }
    }

    pub fn from_id(id: u16) -> Option<Self> {
        Self::ALL.into_iter().find(|button| button.id() == id)
    }

    pub fn label(self, secondary: AbortSecondary) -> (&'static str, &'static str) {
        match (self, secondary) {
            (Self::Leave, _) => ("GUI:Leave", "Quit"),

            (Self::Secondary, AbortSecondary::Restart) => ("GUI:Restart", "Restart"),

            (Self::Secondary, _) => ("GUI:Observe", "Observe"),
            (Self::Resume, _) => ("GUI:ResumeMission", "Resume Mission"),
        }
    }

    pub fn help(self, secondary: AbortSecondary) -> (&'static str, &'static str) {
        match (self, secondary) {
            (Self::Leave, AbortSecondary::Observe) => {
                ("STT:ConfirmExitButtonLeaveEx", "Abort and leave the game.")
            }
            (Self::Leave, _) => ("STT:ConfirmExitButtonLeave", "Abort and leave the game."),
            (Self::Secondary, AbortSecondary::Restart) => (
                "STT:ConfirmExitButtonRestart",
                "Restart the campaign mission.",
            ),
            (Self::Secondary, _) => (
                "STT:ConfirmExitButtonObserve",
                "Abort and observe the game.",
            ),
            (Self::Resume, _) => ("STT:ConfirmExitButtonResume", "Resume mission."),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AbortSecondary {

    #[default]
    Hidden,

    Restart,

    Observe,
}

impl AbortSecondary {

    pub const fn for_mode(
        campaign_restartable: Option<bool>,
        network: bool,
        live_humans: usize,
        local_defeated: bool,
    ) -> Self {
        match campaign_restartable {
            Some(true) => Self::Restart,
            Some(false) => Self::Hidden,
            None if network && live_humans >= 2 && !local_defeated => Self::Observe,
            None => Self::Hidden,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct AbortLayout {
    pub secondary_kind: AbortSecondary,
    pub leave: RectPx,

    pub secondary: Option<RectPx>,
    pub resume: RectPx,
    pub question: RectPx,
    pub footer: RectPx,
}

impl AbortLayout {
    pub fn button(self, button: AbortButton) -> Option<RectPx> {
        match button {
            AbortButton::Leave => Some(self.leave),
            AbortButton::Secondary => self.secondary,
            AbortButton::Resume => Some(self.resume),
        }
    }

    pub fn buttons(self) -> impl Iterator<Item = (AbortButton, RectPx)> {
        AbortButton::ALL
            .into_iter()
            .filter_map(move |button| Some((button, self.button(button)?)))
    }

    pub fn rect(self, id: u16) -> Option<RectPx> {
        match id {
            QUESTION => return Some(self.question),
            in_game_shell::FOOTER => return Some(self.footer),
            _ => {}
        }
        self.button(AbortButton::from_id(id)?)
    }
}

pub fn spec(secondary: AbortSecondary) -> NodeSpec {
    let buttons = AbortButton::ALL.map(|button| {
        NodeSpec::new(NodeKind::Button)
            .id(button.id().into())
            .tooltip(button.help(secondary).0)
    });
    let align = crate::ui::shell::geom::ShellAlign::H_CENTER;
    let question = NodeSpec::new(NodeKind::Text)
        .id(QUESTION.into())
        .with(Prop::Align, Value::Int(i32::from(align.0)));
    NodeSpec::new(NodeKind::Dialog)
        .children(buttons)
        .child(question)
        .children(in_game_shell::panel_statics())
}

pub fn abort_layout(
    width: i32,
    height: i32,
    shell: InGameShellLayout,
    button_size: [i32; 2],
    secondary: AbortSecondary,
) -> AbortLayout {
    AbortLayout {
        secondary_kind: secondary,

        leave: shell.button_rect(geom::dlu_rect(431, 122, 108, 23), button_size),

        secondary: (secondary != AbortSecondary::Hidden)
            .then(|| shell.button_rect(geom::dlu_rect(431, 149, 108, 23), button_size)),
        resume: shell.lower_button_rect(width, button_size),

        question: question_rect(width, height),
        footer: in_game_shell::status_line_rect(height),
    }
}

fn question_rect(width: i32, height: i32) -> RectPx {
    in_game_shell::ordinary_child_rect(geom::dlu_rect(99, 165, 230, 19), width, height)
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    #[test]
    fn network_modes_offer_observe_only_to_an_undefeated_player_among_live_humans() {
        use AbortSecondary::*;
        assert_eq!(
            AbortSecondary::for_mode(Some(true), false, 1, false),
            Restart
        );
        assert_eq!(
            AbortSecondary::for_mode(Some(false), false, 1, false),
            Hidden
        );
        assert_eq!(AbortSecondary::for_mode(None, false, 4, false), Hidden);
        assert_eq!(AbortSecondary::for_mode(None, true, 2, false), Observe);
        assert_eq!(AbortSecondary::for_mode(None, true, 1, false), Hidden);
        assert_eq!(AbortSecondary::for_mode(None, true, 3, true), Hidden);
        assert_eq!(
            AbortButton::help(AbortButton::Leave, Observe).0,
            "STT:ConfirmExitButtonLeaveEx"
        );
        assert_eq!(
            AbortButton::help(AbortButton::Leave, Hidden).0,
            "STT:ConfirmExitButtonLeave"
        );
        assert_eq!(
            AbortButton::label(AbortButton::Secondary, Observe).0,
            "GUI:Observe"
        );
        assert_eq!(
            AbortButton::help(AbortButton::Secondary, Restart).0,
            "STT:ConfirmExitButtonRestart"
        );
    }

}

use jimao_gui::{NodeKind, NodeSpec, Prop, Value};

use super::descriptor::DialogResourceId;
use super::geom::{self, RectPx, ShellAlign};
use super::in_game_shell::{self, InGameShellLayout};

pub const DIALOG: DialogResourceId = DialogResourceId(0x10C);
pub const TITLE_LABEL: (&str, &str) = ("GUI:Briefing", "Briefing");
pub const RETURN_LABEL: (&str, &str) = ("GUI:Return", "Return");

const CONTENT_DLU: RectPx = RectPx::new(61, 45, 301, 265);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestateControl {

    Return,
    Content,
}

impl RestateControl {
    pub fn help_key(self) -> Option<&'static str> {
        match self {
            Self::Return => Some("STT:BriefingButtonReturn"),
            Self::Content => Some("STT:BriefingLabelContent"),
        }
    }

    pub fn id(self) -> u16 {
        match self {
            Self::Return => 0x423,
            Self::Content => 0x6E7,
        }
    }
}

pub fn spec() -> NodeSpec {
    let node = |kind, control: RestateControl| {
        NodeSpec::new(kind)
            .id(control.id().into())
            .tooltip(control.help_key().unwrap_or_default())
    };
    let align = Value::Int(i32::from(ShellAlign::NONE.0));
    NodeSpec::new(NodeKind::Dialog)
        .child(node(NodeKind::Button, RestateControl::Return))
        .child(node(NodeKind::Text, RestateControl::Content).with(Prop::Align, align))
        .children(in_game_shell::panel_statics())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RestateLayout {
    pub title: RectPx,
    pub return_button: RectPx,
    pub status_line: RectPx,
    pub content: RectPx,
}

pub fn restate_layout(
    width: i32,
    height: i32,
    shell: InGameShellLayout,
    button_size: [i32; 2],
) -> RestateLayout {
    RestateLayout {
        title: in_game_shell::right_panel_title_rect(width),
        return_button: shell.lower_button_rect(width, button_size),
        status_line: in_game_shell::status_line_rect(height),
        content: in_game_shell::ordinary_child_rect(
            geom::dlu_rect(CONTENT_DLU.x, CONTENT_DLU.y, CONTENT_DLU.w, CONTENT_DLU.h),
            width,
            height,
        ),
    }
}

impl RestateLayout {

    pub fn rect(&self, id: u16) -> Option<RectPx> {
        match id {
            0x423 => Some(self.return_button),
            0x6E7 => Some(self.content),
            in_game_shell::TITLE => Some(self.title),
            in_game_shell::FOOTER => Some(self.status_line),
            _ => None,
        }
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;
    use crate::ui::shell::in_game_shell::allied_fixture_layout as shell;

    #[test]
    fn title_return_and_status_line_share_the_diplomacy_placements() {
        use crate::ui::shell::diplomacy::diplomacy_layout;
        for (width, height) in [(640, 480), (800, 600), (1024, 768)] {
            let shell = shell(width, height);
            let layout = restate_layout(width, height, shell, [125, 25]);
            let diplomacy = diplomacy_layout(width, height, shell, [125, 25]);
            assert_eq!(layout.title, diplomacy.title);
            assert_eq!(layout.return_button, diplomacy.return_button);
            assert_eq!(layout.status_line, diplomacy.status_line);
        }
    }

}

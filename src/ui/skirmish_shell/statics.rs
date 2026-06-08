use crate::util::time::{Duration, Instant};

use crate::ui::shell::static_reveal::{
    DialogStatics, DialogStaticsPaint, Kind1Params, PresentedKind1Static, StaticPaint,
};

pub(crate) const MAP_STATIC_KIND1: Kind1Params = Kind1Params {
    interval: Duration::from_millis(30),
    step: 1,
    range: 8,
};

#[derive(Debug, Clone)]
pub(crate) struct SkirmishStatics {

    dialog: DialogStatics,
    game_type: PresentedKind1Static,
    map_label: PresentedKind1Static,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SkirmishStaticsPaint<'a> {
    pub heading: Option<StaticPaint<'a>>,
    pub game_type: Option<StaticPaint<'a>>,
    pub map_label: Option<StaticPaint<'a>>,
    pub status_line: Option<StaticPaint<'a>>,
}

impl Default for SkirmishStatics {
    fn default() -> Self {
        Self {
            dialog: DialogStatics::default(),
            game_type: PresentedKind1Static::new(MAP_STATIC_KIND1),
            map_label: PresentedKind1Static::new(MAP_STATIC_KIND1),
        }
    }
}

impl SkirmishStatics {

    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn show(&mut self, heading: &str, game_type: &str, map_label: &str, now: Instant) {
        self.game_type.set_text(game_type, now);
        self.map_label.set_text(map_label, now);
        self.dialog.show(heading, now);
        self.game_type.show(now);
        self.map_label.show(now);
    }

    pub(crate) fn set_map_labels(&mut self, game_type: &str, map_label: &str, now: Instant) {
        self.game_type.set_text(game_type, now);
        self.map_label.set_text(map_label, now);
    }

    pub(crate) fn hover(&mut self, help: &str, now: Instant) -> bool {
        self.dialog.hover(help, now)
    }

    pub(crate) fn paint(&mut self, now: Instant, sliding: bool) -> SkirmishStaticsPaint<'_> {
        let DialogStaticsPaint {
            heading,
            status_line,
        } = self.dialog.paint(now, sliding);
        let (game_type, map_label) = if sliding {
            (None, None)
        } else {
            (
                self.game_type.paint_text(now, true),
                self.map_label.paint_text(now, true),
            )
        };
        SkirmishStaticsPaint {
            heading,
            game_type,
            map_label,
            status_line,
        }
    }

    pub(crate) fn commit_presented(&mut self) -> bool {
        let status_step = self.dialog.commit_presented();
        self.game_type.commit_presented();
        self.map_label.commit_presented();
        status_step
    }

    pub(crate) fn is_terminal(&self) -> bool {
        self.dialog.is_terminal() && self.game_type.is_terminal() && self.map_label.is_terminal()
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    fn present(statics: &mut SkirmishStatics, now: Instant) -> [Option<u32>; 4] {
        let shown = statics.paint(now, false);
        let counts = [
            shown.heading,
            shown.game_type,
            shown.map_label,
            shown.status_line,
        ]
        .map(|shown| shown.map(|shown| shown.window.count));
        statics.commit_presented();
        counts
    }

    fn settle(statics: &mut SkirmishStatics, from: Instant) -> Instant {
        let mut now = from;
        for _ in 0..200 {
            present(statics, now);
            if statics.is_terminal() {
                return now;
            }
            now += Duration::from_millis(15);
        }
        panic!("the statics never settled");
    }

    #[test]
    fn statics_stay_hidden_until_the_show_completion() {
        let t0 = Instant::now();
        let mut statics = SkirmishStatics::default();
        statics.hover("Start Game help", t0);
        assert_eq!(present(&mut statics, t0), [None; 4]);
        statics.show("Skirmish Game", "Battle", "DC Uprising (2-4)", t0);
        let shown = statics.paint(t0, false);
        assert_eq!(shown.heading.map(|shown| shown.text), Some("Skirmish Game"));
        assert_eq!(
            shown
                .status_line
                .map(|shown| (shown.text, shown.window.count)),
            Some(("Start Game help", 1))
        );
        assert_eq!(present(&mut statics, t0), [Some(1); 4]);
    }

    #[test]
    fn another_map_restarts_only_the_map_name() {
        let t0 = Instant::now();
        let mut statics = SkirmishStatics::default();
        statics.show("Skirmish Game", "Battle", "Map", t0);
        let settled = settle(&mut statics, t0);
        statics.show("Skirmish Game", "Battle", "Other Map", settled);
        assert_eq!(present(&mut statics, settled)[1..3], [Some(15), Some(1)]);
    }

    #[test]
    fn every_hover_repaints_the_status_line_and_new_help_restarts_it() {
        let t0 = Instant::now();
        let mut statics = SkirmishStatics::default();
        statics.show("Skirmish Game", "Battle", "Map", t0);
        present(&mut statics, t0);
        assert!(statics.hover("Help", t0));
        assert_eq!(present(&mut statics, t0)[3], Some(1));

        assert!(!statics.hover("Help", t0));
        assert_eq!(present(&mut statics, t0)[3], Some(4));
        assert!(statics.hover("Other help", t0));
        assert_eq!(present(&mut statics, t0)[3], Some(1));
    }

    #[test]
    fn a_new_instance_hides_every_static_and_forgets_the_help() {
        let t0 = Instant::now();
        let mut statics = SkirmishStatics::default();
        statics.show("Skirmish Game", "Battle", "Map", t0);
        statics.hover("Start Game help", t0);
        settle(&mut statics, t0);
        statics.reset();
        assert_eq!(present(&mut statics, t0), [None; 4]);
        statics.show("Skirmish Game", "Battle", "Map", t0);
        assert_eq!(
            statics.paint(t0, false).status_line.map(|shown| shown.text),
            Some("")
        );
    }

    #[test]
    fn a_reshown_dialog_keeps_its_status_line_paint_through_the_slide() {
        let t0 = Instant::now();
        let mut statics = SkirmishStatics::default();
        statics.show("Skirmish Game", "Battle", "Map", t0);
        statics.hover("Help", t0);
        let settled = settle(&mut statics, t0);

        assert_eq!(present(&mut statics, settled)[3], Some(19));

        let later = settled + Duration::from_millis(500);
        let shown = statics.paint(later, true);
        assert_eq!([shown.heading, shown.game_type, shown.map_label], [None; 3]);
        assert_eq!(
            shown
                .status_line
                .map(|shown| (shown.text, shown.window.count)),
            Some(("Help", 19))
        );
        statics.commit_presented();

        statics.show("Skirmish Game", "Battle", "Map", later);
        assert_eq!(
            present(&mut statics, later),
            [Some(22), Some(15), Some(12), Some(22)]
        );
    }
}

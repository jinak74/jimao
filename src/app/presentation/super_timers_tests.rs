use super::*;
use crate::render::bit_font::BitFont;
use crate::render::bit_font::tests::make_test_font;
use crate::rules::color_scheme::ColorSchemeEntry;
use crate::sim::timer::CdTimer;
use serde_json::{Value, json};

fn int(value: &Value) -> i32 {
    value.as_i64().unwrap() as i32
}

fn timer(value: &Value) -> CdTimer {
    CdTimer::from_raw(int(&value[0]), int(&value[1]))
}

fn house(index: usize) -> InternedId {
    InternedId::from_index(100 + index as u32)
}

fn oracle_font() -> BitFont {
    let mut widths: Vec<(u16, u32)> = ('0'..=':').map(|c| (c as u16, 6)).collect();
    widths.extend(('A'..='Z').chain('a'..='z').map(|c| (c as u16, 8)));
    make_test_font(&widths, 4)
}

fn rgb565([r, g, b]: [u8; 3]) -> u16 {
    u16::from(r >> 3) << 11 | u16::from(g >> 2) << 5 | u16::from(b >> 3)
}

#[cfg(feature = "phobos")]
#[test]
fn timer_blink_color_scheme_selects_the_named_colors_entry() {
    let colors = "[Colors]\nGold=43,239,255\nGrey=0,0,131\nLightGrey=0,0,240\n";
    let blink_rgb_of = |audio_visual: &str| {
        let ini = crate::rules::ini_parser::IniFile::from_str(&format!("{colors}{audio_visual}"));
        let rules = crate::rules::ruleset::RuleSet::from_ini(&ini).expect("rules read");
        blink_rgb(&rules)
    };
    let white = crate::rules::color_scheme::hsv_to_rgb([0, 0, 240]);

    assert_eq!(blink_rgb_of(""), white);
    assert_eq!(
        blink_rgb_of("[AudioVisual]\nTimerBlinkColorScheme=none\n"),
        white
    );
    assert_eq!(
        blink_rgb_of("[AudioVisual]\nTimerBlinkColorScheme=Gold\n"),
        crate::rules::color_scheme::hsv_to_rgb([43, 239, 255])
    );
}

#[test]
fn a_new_grant_clears_the_blink_but_not_its_deadline() {
    let mut blinks = TimerBlinks::default();
    let grant =
        |place| SuperTimerView::for_test(house(0), InternedId::from_index(1), 0, false, 900, place);
    let view = grant(4);
    assert!(TimerBlink::of(&mut blinks, &view).step(0, 5000));
    assert!(TimerBlink::of(&mut blinks, &view).step(0, 5999));
    let regranted = grant(7);
    let blink = TimerBlink::of(&mut blinks, &regranted);
    assert_eq!((blink.on, blink.deadline_ms), (false, 6000));
    assert!(!blink.step(0, 5999));
    assert!(blink.step(0, 6000));
}

fn dock_lines(count: usize) -> Vec<TimerLine> {
    (0..count)
        .map(|i| TimerLine {
            source: TimerSource::Super(SuperTimerView::for_test(
                house(i / 2),
                InternedId::from_index(i as u32),
                (i as i32 + 1) * 15,
                false,
                900,
                i as u32,
            )),
            seconds: i as i32 + 1,
        })
        .collect()
}

#[test]
fn small_timer_lists_keep_native_rows_and_no_control() {
    let mut lines = dock_lines(6);
    lines.insert(
        0,
        TimerLine {
            source: TimerSource::Scenario,
            seconds: 60,
        },
    );
    lines.push(TimerLine {
        source: TimerSource::Blackout(house(2)),
        seconds: 20,
    });
    let mut dock = TimerDock::default();
    let rows = dock.rows(&lines, Some(house(0)), [800, 600], 12, true);
    assert_eq!(rows, (0..8).map(DockRow::Line).collect::<Vec<_>>());
    assert!(dock.toggle_rect().is_none());
    assert!(!dock.wheel(790, 590, -1.0));
}

#[test]
fn sixty_supers_with_the_option_off_stack_every_line() {
    let lines = dock_lines(60);
    let mut dock = TimerDock::default();
    let rows = dock.rows(&lines, Some(house(29)), [800, 600], 12, false);
    assert_eq!(rows, (0..60).map(DockRow::Line).collect::<Vec<_>>());
    assert!(dock.toggle_rect().is_none());
}

#[test]
fn sixty_supers_fold_page_and_shrink_without_losing_local_or_mission_rows() {
    let mut lines = dock_lines(60);
    lines.insert(
        0,
        TimerLine {
            source: TimerSource::Scenario,
            seconds: 60,
        },
    );
    let mut dock = TimerDock::default();
    let rows = dock.rows(&lines, Some(house(29)), [800, 600], 12, true);
    assert_eq!(
        rows,
        vec![
            DockRow::Line(0),
            DockRow::Line(4),
            DockRow::Line(3),
            DockRow::Line(2),
            DockRow::Line(1),
            DockRow::Line(60),
            DockRow::Line(59),
            DockRow::Toggle
        ]
    );
    let rect = dock.toggle_rect().unwrap();
    assert!(rect.y >= 0 && rect.y + rect.h <= 600);
    dock.toggle();
    let expanded = dock.rows(&lines, Some(house(29)), [800, 600], 12, true);
    assert_eq!(expanded.len(), 12);
    assert_eq!(expanded[1], DockRow::Toggle);
    dock.scroll_rows
        .push(crate::ui::shell::geom::RectPx::new(700, 500, 97, 14));
    assert!(!dock.wheel(699, 505, -1.0));
    assert!(dock.wheel(750, 505, -1.0));
    let scrolled = dock.rows(&lines, Some(house(29)), [800, 600], 12, true);
    assert!(!scrolled.contains(&DockRow::Line(1)));
    assert!(scrolled.contains(&DockRow::Line(9)));
    assert!(scrolled.contains(&DockRow::Line(59)) && scrolled.contains(&DockRow::Line(60)));
    dock.offset = usize::MAX;
    let end = dock.rows(&lines, Some(house(29)), [800, 600], 12, true);
    assert!(end.contains(&DockRow::Line(58)));
    dock.rows(&lines[..7], Some(house(0)), [800, 600], 12, true);
    assert!(!dock.expanded && dock.offset == 0 && dock.toggle_rect().is_none());
}

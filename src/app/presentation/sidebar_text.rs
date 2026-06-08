use std::borrow::Cow;

use crate::app::presentation::picture_hud::covering;
use crate::app::presentation::text_hud::TextHud;
use crate::render::bit_font::{BitFont, Fit};
use crate::render::sidebar_text::CREDITS_DEPTH;
use crate::ui::match_layout::TextAlign;
use crate::ui::sidebar::{SidebarChromeLayoutSpec, SidebarPart, SidebarView};

fn credits_text<'a>(view: &SidebarView, time_format: &str, shown: Option<&'a str>) -> Cow<'a, str> {
    match shown {
        Some(text) => Cow::Borrowed(text),
        None if view.observer.is_some() => Cow::Owned(
            crate::render::sidebar_text::format_observer_clock(view.credits, time_format),
        ),
        None => Cow::Owned(crate::render::sidebar_text::format_credits(view.credits)),
    }
}

pub(crate) fn credits_pen(
    font: &BitFont,
    text: &str,
    view: &SidebarView,
    spec: SidebarChromeLayoutSpec,
    plate_width: f32,
    align: TextAlign,
) -> ([f32; 2], u32) {
    let credits = spec.place(SidebarPart::Credits);
    let money = spec.place(SidebarPart::Money);
    let plate_x = view.panel_rect.x + credits[0];
    let measured = font.text_width(text);
    let text_w = measured as i32;
    let x = match align {
        TextAlign::Center => {
            plate_x.round() + ((plate_width.round() as i32) / 2 - text_w / 2) as f32
        }
        TextAlign::Left => plate_x.round(),
        TextAlign::Right => (plate_x + plate_width.round() - measured as f32).round(),
    };
    (
        [x + money[0], view.panel_rect.y.round() + (credits[1] + money[1])],
        measured,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_credits(
    hud: &mut TextHud,
    font: &BitFont,
    view: &SidebarView,
    spec: SidebarChromeLayoutSpec,
    plate_width: f32,
    time_format: &str,
    shown: Option<&str>,
    align: TextAlign,
    tint: [f32; 3],
    camera_offset: [f32; 2],
) {
    let text = credits_text(view, time_format, shown);
    let ([x, y], width) = credits_pen(font, &text, view, spec, plate_width, align);
    hud.part(SidebarPart::Money.name());
    hud.fitted_text(
        covering(x, y, width as f32, font.cell_height()),
        &text,
        [x + camera_offset[0], y + camera_offset[1]],
        tint,
        CREDITS_DEPTH,
        Fit::NONE,
    );
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;
    use crate::render::batch::SpriteInstance;
    use crate::render::bit_font::CHAR_SPACING;
    use crate::render::bit_font::tests::make_test_font;

    fn digit_font() -> BitFont {
        make_test_font(
            &[
                (b'0' as u16, 7),
                (b'1' as u16, 3),
                (b'2' as u16, 6),
                (b'5' as u16, 6),
                (b'-' as u16, 4),
            ],
            4,
        )
    }

    fn stock_view(credits: i32) -> SidebarView {
        use crate::ui::sidebar::gadget_flash::SidebarGadgetState;
        use crate::ui::sidebar::{SidebarTab, build_sidebar_view_with_spec};

        build_sidebar_view_with_spec(
            SidebarChromeLayoutSpec::stock(),
            crate::ui::sidebar::SidebarFrame::native(1024, 768),
            SidebarTab::Building,
            credits,
            0,
            0,
            Some([28.0, 27.0]),
            &[],
            &[],
            &[],
            None,
            None,
            &[],
            &SidebarGadgetState::new(),
            None,
            None,
            None,
            None,
            [None; 2],
            &crate::ui::sidebar::cameo_order::CameoStrips::default(),
        )
    }

    fn drawn(
        font: &BitFont,
        view: &SidebarView,
        plate_width: f32,
        time_format: &str,
        align: TextAlign,
    ) -> Vec<SpriteInstance> {
        let mut hud = TextHud::default();
        hud.begin();
        draw_credits(
            &mut hud,
            font,
            view,
            SidebarChromeLayoutSpec::stock(),
            plate_width,
            time_format,
            None,
            align,
            [1.0, 1.0, 0.0],
            [0.0, 0.0],
        );
        hud.finish(font);
        hud.glyphs().copied().collect()
    }

    #[test]
    fn credits_render_through_the_retail_font_glyph_table() {
        let font = digit_font();
        let inst = drawn(&font, &stock_view(1250), 168.0, "", TextAlign::Center);

        assert_eq!(inst.len(), 4, "expected exactly one quad per digit");

        let spacing = CHAR_SPACING as f32;
        assert_eq!(inst[0].size[0], 3.0, "'1' keeps its narrow FNT width");
        assert_eq!(inst[1].size[0], 6.0, "'2' keeps its FNT width");
        assert_eq!(inst[2].size[0], 6.0);
        assert_eq!(inst[3].size[0], 7.0, "'0' keeps its wide FNT width");
        assert_eq!(inst[1].position[0] - inst[0].position[0], 3.0 + spacing);
        assert_eq!(inst[2].position[0] - inst[1].position[0], 6.0 + spacing);
        assert_eq!(inst[3].position[0] - inst[2].position[0], 6.0 + spacing);

        for q in &inst {
            assert_eq!(q.size[1], font.glyph_height());
            assert_eq!(q.tint, [1.0, 1.0, 0.0]);
        }
    }

    #[test]
    fn credits_centre_uses_integer_halving() {
        let font = digit_font();
        let mut view = stock_view(1);
        view.panel_rect.x = 100.0;

        let spec = SidebarChromeLayoutSpec::stock();
        let plate_x = 100.0 + spec.place(SidebarPart::Credits)[0];
        let ([x, _], width) = credits_pen(&font, "1", &view, spec, 167.0, TextAlign::Center);
        assert_eq!(width, 4);

        assert_eq!(x, plate_x.round() + 81.0 + spec.place(SidebarPart::Money)[0]);
        assert_eq!(x.fract(), 0.0);

        view.panel_rect.x = 100.4;
        let ([x, _], _) = credits_pen(&font, "1", &view, spec, 167.0, TextAlign::Center);
        assert_eq!(x.fract(), 0.0);
    }

    #[test]
    fn the_counter_sits_inside_the_sidebar_panel() {
        let view = stock_view(1250);
        let font = digit_font();
        let inst = drawn(&font, &view, 168.0, "", TextAlign::Center);

        assert_eq!(inst.len(), 4, "one quad per digit of the displayed total");
        for q in &inst {
            assert!(
                q.position[0] >= view.panel_rect.x
                    && q.position[0] + q.size[0] <= view.panel_rect.x + view.panel_rect.w,
                "credits glyph outside the sidebar column: {:?}",
                q.position
            );
            assert_eq!(q.position[1], 2.0);
            assert_eq!(q.depth, 0.00042);
        }

        assert_eq!(view.panel_rect.w, 168.0);
        let expected_x = view.panel_rect.x + (168 / 2 - 26 / 2) as f32;
        assert_eq!(inst[0].position[0], expected_x);

        let left = drawn(&font, &view, 168.0, "", TextAlign::Left);
        assert_eq!(left[0].position[0], view.panel_rect.x);
        let right = drawn(&font, &view, 168.0, "", TextAlign::Right);
        assert_eq!(right[0].position[0], view.panel_rect.x + 168.0 - 26.0);
    }

    #[test]
    fn the_observers_counter_shows_the_time_capped_at_99_hours() {
        let widths = [(b'0', 7), (b'1', 3), (b'5', 5), (b'9', 6), (b':', 2)];
        let font = make_test_font(&widths.map(|(glyph, w)| (u16::from(glyph), w)), 4);
        let mut view = stock_view(0);
        view.observer = Some(Vec::new());
        for (seconds, shown) in [(3_661, "01:01:01"), (360_000, "99:59:59")] {
            view.credits = seconds;
            let drawn: Vec<f32> = drawn(&font, &view, 168.0, "%02d:%02d:%02d", TextAlign::Center)
                .iter()
                .map(|glyph| glyph.size[0])
                .collect();
            let expected: Vec<f32> = shown
                .bytes()
                .map(|c| widths.iter().find(|(glyph, _)| *glyph == c).unwrap().1 as f32)
                .collect();
            assert_eq!(drawn, expected, "{seconds} s shows {shown}");
        }
    }
}

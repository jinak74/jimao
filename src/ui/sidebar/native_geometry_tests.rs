use super::*;
use crate::rules::object_type::ObjectCategory;
use crate::sim::intern::StringInterner;
use crate::sim::production::BuildOption;
use serde::Deserialize;

#[derive(Deserialize)]
struct LayoutCase {
    screen: [i32; 2],
    side: usize,
    tactical: [i32; 4],
    body: [i32; 4],
    globals: [i32; 15],

    visible_slots: usize,
}
#[derive(Deserialize)]
struct LayoutPacket {
    cases: Vec<LayoutCase>,
}
#[derive(Deserialize)]
struct ScrollCase {
    screen: [i32; 2],
    side: usize,
    count: usize,
    initial: u8,
    disabled: [u8; 2],
}
#[derive(Deserialize)]
struct ScrollPacket {
    cases: Vec<ScrollCase>,
}
fn spec(side: usize) -> SidebarChromeLayoutSpec {
    SidebarChromeLayoutSpec::for_theme(
        [
            SidebarTheme::Allied,
            SidebarTheme::Soviet,
            SidebarTheme::Yuri,
        ][side],
    )
}
fn view(screen: [i32; 2], side: usize, count: usize, scroll: usize) -> SidebarView {
    let mut interner = StringInterner::new();
    let options: Vec<_> = (0..count)
        .map(|i| BuildOption {
            type_id: interner.intern(&format!("T{i}")),
            cost: 1,
            object_category: ObjectCategory::Building,
            queue_category: ProductionCategory::Building,
            enabled: true,
            at_build_limit: false,
            reason: None,
        })
        .collect();
    let allied = side == 0;
    let gadget = gadget_flash::SidebarGadgetState::default();
    let mut cameos = super::cameo_order::CameoStrips::layout_fixture(&options, &[], &[]);
    cameos.set_scroll_row(SidebarTab::Building, scroll);
    build_sidebar_view_with_spec(
        spec(side),
        SidebarFrame::for_layout(screen[0] as u32, screen[1] as u32, 100, &spec(side)),
        SidebarTab::Building,
        100,
        0,
        0,
        Some(if allied { [28., 27.] } else { [32., 28.] }),
        &[],
        &options,
        &[],
        None,
        Some(&interner),
        &[],
        &gadget,
        Some(if allied { [64., 31.] } else { [52., 32.] }),
        Some(if allied { [64., 31.] } else { [52., 32.] }),
        Some(if allied { [46., 25.] } else { [46., 27.] }),
        Some(if allied { [46., 25.] } else { [46., 27.] }),
        [Some([72., 18.]); 2],
        &cameos,
    )
}
#[test]
fn retail_allied_control_capture_anchors_connect_to_hit_rects() {
    let v = view([800, 600], 0, 0, 0);
    assert_eq!(
        v.top_buttons[0].rect,
        Rect {
            x: 643.,
            y: 20.,
            w: 72.,
            h: 18.
        }
    );
    assert_eq!(
        v.top_buttons[1].rect,
        Rect {
            x: 715.,
            y: 20.,
            w: 72.,
            h: 18.
        }
    );
    assert_eq!(
        v.repair_button.rect,
        Rect {
            x: 652.,
            y: 166.,
            w: 64.,
            h: 31.
        }
    );
    assert_eq!(
        v.sell_button.rect,
        Rect {
            x: 716.,
            y: 166.,
            w: 64.,
            h: 31.
        }
    );
    assert_eq!(
        v.scroll_down_button.rect,
        Rect {
            x: 671.,
            y: 534.,
            w: 46.,
            h: 25.
        }
    );
    assert_eq!(
        v.scroll_up_button.rect,
        Rect {
            x: 717.,
            y: 534.,
            w: 46.,
            h: 25.
        }
    );
    assert_eq!(
        v.layout.minimap_rect(&spec(0)),
        Rect {
            x: 648.,
            y: 49.,
            w: 140.,
            h: 108.
        }
    );
}

#[test]
fn radar_aperture_is_the_same_in_the_gdi_and_nod_tables() {
    let aperture = Rect {
        x: 648.,
        y: 49.,
        w: 140.,
        h: 108.,
    };
    for gdi_positions in [true, false] {
        let spec =
            SidebarChromeLayoutSpec::for_theme_and_positions(SidebarTheme::Soviet, gdi_positions);
        let frame = SidebarFrame::for_layout(800, 600, 100, &spec);
        let layout = compute_layout_with_spec(spec, frame);
        assert_eq!(layout.minimap_rect(&spec), aperture);
    }
}

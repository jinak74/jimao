use super::{Rect, SidebarChromeLayoutSpec};

pub const BOTTOM_STRIP_HEIGHT_PX: u32 = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PanelPlaces {

    pub side: Edge,

    pub side_floats: bool,

    pub bar: Option<Edge>,
}

impl PanelPlaces {

    pub const ORIGINAL: Self = Self {
        side: Edge::Right,
        side_floats: false,
        bar: Some(Edge::Bottom),
    };
}

impl Default for PanelPlaces {
    fn default() -> Self {
        Self::ORIGINAL
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SidebarFrame {
    frame_width: u32,
    frame_height: u32,

    percent: u32,

    column_width: u32,

    band_height: u32,
    bar_height: u32,

    places: PanelPlaces,

    draw_scale: f32,

    zoom_percent: u32,
}

impl SidebarFrame {

    pub fn new(frame_width: u32, frame_height: u32, percent: u32) -> Self {
        Self::for_layout(
            frame_width,
            frame_height,
            percent,
            &SidebarChromeLayoutSpec::stock(),
        )
    }

    pub fn for_layout(
        frame_width: u32,
        frame_height: u32,
        percent: u32,
        spec: &SidebarChromeLayoutSpec,
    ) -> Self {
        let column_width = (spec.sidebar_width as u32).max(1);
        let (percent, bar_height) = match spec.battle_hud {
            Some(hud) => {
                let fit_width = frame_width.saturating_mul(36) / column_width;
                let one_row = (spec.place(super::SidebarPart::Cameos)[1]
                    + spec.cameo_row_height + spec.strip_footer).ceil() as u32;
                let fit_height = frame_height.saturating_mul(100) / one_row.max(1);
                (percent.clamp(1, fit_width.min(fit_height).max(1)), hud.command_height)
            }
            None => (percent.max(100), BOTTOM_STRIP_HEIGHT_PX),
        };
        Self {
            frame_width,
            frame_height,
            percent,
            column_width,
            band_height: (spec.side_height as u32).max(1),
            bar_height,
            places: spec.places,
            draw_scale: 1.0,
            zoom_percent: 100,
        }
    }

    #[cfg(test)]
    pub fn with_band_height(self, band_height: u32) -> Self {
        Self {
            band_height: band_height.max(1),
            ..self
        }
    }

    #[cfg(test)]
    pub fn with_places(self, places: PanelPlaces) -> Self {
        Self { places, ..self }
    }

    pub fn places(self) -> PanelPlaces {
        self.places
    }

    pub fn frame_size(self) -> (u32, u32) {
        (self.frame_width, self.frame_height)
    }

    fn column_on_left(self) -> bool {
        self.places.side == Edge::Left
    }

    pub fn is_band(self) -> bool {
        matches!(self.places.side, Edge::Top | Edge::Bottom)
    }

    fn bar_on_top(self) -> bool {
        self.places.bar == Some(Edge::Top)
    }

    fn docked_in_frame(self) -> (u32, u32) {
        if self.places.side_floats {
            (0, 0)
        } else if self.is_band() {
            (0, self.height_in_frame())
        } else {
            (self.width_in_frame(), 0)
        }
    }

    fn band_rows(self) -> (u32, u32) {
        let (_, rows) = self.docked_in_frame();
        match self.places.side {
            Edge::Top => (rows, 0),
            Edge::Bottom => (0, rows),
            Edge::Left | Edge::Right => (0, 0),
        }
    }

    pub fn in_window(self, zoom_percent: u32, sharpen: bool) -> Self {
        let zoom_percent = zoom_percent.max(100);
        let window_pixels = (self.percent * zoom_percent) as f32 / 10_000.0;
        let frame_scale = self.scale();
        let draw_scale = if self.is_sharp() || sharpen {
            window_pixels.floor().max(1.0).max(frame_scale)
        } else {
            frame_scale
        };
        Self {
            draw_scale,
            zoom_percent,
            ..self
        }
    }

    pub fn with_whole_draw_scale(self) -> Self {
        if self.draw_scale >= 2.0 && self.draw_scale.fract() == 0.0 {
            return self;
        }
        Self {
            draw_scale: (self.draw_scale * 2.0).ceil(),
            ..self
        }
    }

    pub fn native(frame_width: u32, frame_height: u32) -> Self {
        Self::new(frame_width, frame_height, 100)
    }

    pub fn scale(self) -> f32 {
        self.percent as f32 / 100.0
    }

    pub fn is_sharp(self) -> bool {
        self.percent.is_multiple_of(100)
    }

    pub fn width_in_frame(self) -> u32 {
        if self.is_band() {
            self.frame_width
        } else {
            self.column_width * self.percent / 100
        }
    }

    pub fn height_in_frame(self) -> u32 {
        if self.is_band() {
            self.band_height * self.percent / 100
        } else {
            self.frame_height
        }
    }

    pub fn strip_height_in_frame(self) -> u32 {
        if self.places.bar.is_some() {
            self.bar_height * self.percent / 100
        } else {
            0
        }
    }

    pub fn tactical_size(self) -> (u32, u32) {
        let (docked_width, docked_height) = self.docked_in_frame();
        (
            self.frame_width.saturating_sub(docked_width).max(1),
            self.frame_height
                .saturating_sub(self.strip_height_in_frame())
                .saturating_sub(docked_height)
                .max(1),
        )
    }

    pub fn tactical_rect(self) -> (u32, u32, u32, u32) {
        let (width, height) = self.tactical_size();
        let x = if self.column_on_left() {
            self.docked_in_frame().0.min(self.frame_width)
        } else {
            0
        };
        let bar = if self.bar_on_top() {
            self.strip_height_in_frame()
        } else {
            0
        };
        let y = (self.band_rows().0 + bar).min(self.frame_height);
        (x, y, width, height)
    }

    pub fn layout_size(self) -> (u32, u32) {
        (
            (self.frame_width * 100).div_ceil(self.percent).max(1),
            (self.frame_height * 100).div_ceil(self.percent).max(1),
        )
    }

    pub fn layout_screen(self) -> (f32, f32) {
        let (width, _) = self.layout_size();
        (width as f32, self.surface_size().1 as f32)
    }

    pub fn layout_left(self) -> f32 {
        if self.places.side == Edge::Right {
            self.layout_size().0 as f32 - self.column_width as f32
        } else {
            0.0
        }
    }

    pub fn strip_layout_top(self) -> f32 {
        if self.bar_on_top() {
            0.0
        } else {
            self.layout_size().1 as f32 - self.bar_height as f32
        }
    }

    pub fn bar_layout_left(self) -> f32 {
        if self.column_on_left() && !self.places.side_floats {
            self.column_width as f32
        } else {
            0.0
        }
    }

    pub fn has_bar(self) -> bool {
        self.places.bar.is_some()
    }

    pub fn surface_size(self) -> (u32, u32) {
        let (width, height) = self.layout_size();
        if self.is_band() {
            (width, self.band_height.min(height))
        } else {
            (self.column_width, height)
        }
    }

    pub fn side_area(self) -> [i32; 4] {
        let (width, height) = self.surface_size();
        [self.layout_left() as i32, 0, width as i32, height as i32]
    }

    pub fn bar_surface_size(self) -> (u32, u32) {
        let beside = if self.places.side_floats || self.is_band() {
            0
        } else {
            self.column_width
        };
        (
            self.layout_size().0.saturating_sub(beside).max(1),
            self.bar_height,
        )
    }

    pub fn draw_scale(self) -> f32 {
        self.draw_scale
    }

    pub fn surface_draw_size(self) -> (u32, u32) {
        let (width, height) = self.surface_size();
        (
            (width as f32 * self.draw_scale).round().max(1.0) as u32,
            (height as f32 * self.draw_scale).round().max(1.0) as u32,
        )
    }

    pub fn bar_draw_size(self) -> (u32, u32) {
        let (width, height) = self.bar_surface_size();
        (
            (width as f32 * self.draw_scale).round().max(1.0) as u32,
            (height as f32 * self.draw_scale).round().max(1.0) as u32,
        )
    }

    pub fn copy_scale(self) -> f32 {
        self.percent as f32 / (100.0 * self.draw_scale)
    }

    pub fn copy_is_sharp(self) -> bool {
        let scale = self.copy_scale();
        scale >= 1.0 && (scale - scale.round()).abs() < 1e-3
    }

    pub fn has_window_copy(self) -> bool {
        100.0 * self.draw_scale > self.percent as f32
    }

    pub fn window_copy_scale(self) -> f32 {
        (self.percent * self.zoom_percent) as f32 / (10_000.0 * self.draw_scale)
    }

    pub fn window_copy_is_sharp(self) -> bool {
        let scale = self.window_copy_scale();
        scale >= 1.0 && (scale - scale.round()).abs() < 1e-3
    }

    pub fn draws_window_pixels(self) -> bool {
        ((self.percent * self.zoom_percent) as f32 - 10_000.0 * self.draw_scale).abs() < 0.5
    }

    pub fn frame_left(self) -> f32 {
        if self.places.side == Edge::Right {
            self.frame_width as f32 - self.width_in_frame() as f32
        } else {
            0.0
        }
    }

    pub fn frame_top(self) -> f32 {
        if self.places.side == Edge::Bottom {
            self.frame_height as f32 - self.height_in_frame() as f32
        } else {
            0.0
        }
    }

    pub fn side_origin(self) -> (f32, f32) {
        (self.frame_left(), self.frame_top())
    }

    pub fn column(self) -> (u32, u32, u32, u32) {
        match self.places.side {
            Edge::Left => {
                let width = self.width_in_frame().min(self.frame_width);
                (0, 0, width, self.frame_height)
            }
            Edge::Right => {
                let x = self.frame_width.saturating_sub(self.width_in_frame());
                (x, 0, self.frame_width - x, self.frame_height)
            }
            Edge::Top => {
                let height = self.height_in_frame().min(self.frame_height);
                (0, 0, self.frame_width, height)
            }
            Edge::Bottom => {
                let y = self.frame_height.saturating_sub(self.height_in_frame());
                (0, y, self.frame_width, self.frame_height - y)
            }
        }
    }

    pub fn strip(self) -> (u32, u32, u32, u32) {
        let height = self.strip_height_in_frame();
        let (above, under) = self.band_rows();
        let (y, height) = if !self.has_bar() {
            (self.frame_height, 0)
        } else if self.bar_on_top() {
            let y = above.min(self.frame_height);
            (y, height.min(self.frame_height - y))
        } else {
            let bottom = self.frame_height.saturating_sub(under);
            let y = bottom.saturating_sub(height);
            (y, bottom - y)
        };
        let (x, width) = if self.places.side_floats || self.is_band() {
            (0, self.frame_width)
        } else {
            let (column_x, _, column_width, _) = self.column();
            if self.column_on_left() {
                (column_width, self.frame_width - column_width)
            } else {
                (0, column_x)
            }
        };
        (x, y, width, height)
    }

    pub fn bar_origin(self) -> (f32, f32) {

        let x = if self.column_on_left() && !self.places.side_floats {
            self.column().2 as f32
        } else {
            self.x_to_frame(0.0)
        };
        let (above, under) = self.band_rows();
        let y = if self.bar_on_top() {
            above as f32
        } else {
            self.frame_height as f32 - under as f32 - self.strip_height_in_frame() as f32
        };
        (x, y)
    }

    pub fn layout_origin(self) -> (f32, f32) {
        (self.x_to_frame(0.0), 0.0)
    }

    fn x_to_frame(self, x: f32) -> f32 {
        self.frame_left() + (x - self.layout_left()) * self.scale()
    }

    pub fn rect_to_frame(self, rect: Rect) -> Rect {
        let scale = self.scale();
        Rect {
            x: self.x_to_frame(rect.x),
            y: self.frame_top() + rect.y * scale,
            w: rect.w * scale,
            h: rect.h * scale,
        }
    }

    pub fn rect_to_frame_px(self, rect: Rect) -> [i32; 4] {
        whole_pixels(self.rect_to_frame(rect))
    }

    pub fn bar_rect_to_frame_px(self, rect: Rect) -> [i32; 4] {
        whole_pixels(self.bar_rect_to_frame(rect))
    }

    pub fn bar_rect_to_frame(self, rect: Rect) -> Rect {
        let scale = self.scale();
        let (origin_x, origin_y) = self.bar_origin();
        Rect {
            x: origin_x + (rect.x - self.bar_layout_left()) * scale,
            y: origin_y + (rect.y - self.strip_layout_top()) * scale,
            w: rect.w * scale,
            h: rect.h * scale,
        }
    }

    pub fn point_to_layout(self, x: f32, y: f32) -> (f32, f32) {
        let scale = self.scale();
        (
            self.layout_left() + (x - self.frame_left()) / scale,
            (y - self.frame_top()) / scale,
        )
    }

    pub fn pixel_to_layout(self, x: i32, y: i32) -> (i32, i32) {
        let scale = self.scale();
        let x = self.layout_left() + (x as f32 + 0.5 - self.frame_left()) / scale;
        let y = (y as f32 + 0.5) / scale;
        (x.floor() as i32, y.floor() as i32)
    }
}

fn whole_pixels(rect: Rect) -> [i32; 4] {
    [rect.x, rect.y, rect.w, rect.h].map(|v| v.round() as i32)
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn normal_is_the_frame_itself() {
        let frame = SidebarFrame::new(800, 600, 100);
        assert_eq!(frame.width_in_frame(), 168);
        assert_eq!(frame.column(), (632, 0, 168, 600));
        assert_eq!(frame.strip(), (0, 568, 632, 32));
        assert_eq!(frame.tactical_size(), (632, 568));
        assert_eq!(frame.surface_size(), (168, 600));
        assert_eq!(frame.bar_surface_size(), (632, 32));
        assert_eq!(frame.layout_screen(), (800.0, 600.0));
        assert_eq!(frame.bar_origin(), (0.0, 568.0));
        let cameo = rect(648.0, 49.0, 140.0, 108.0);
        assert_eq!(frame.rect_to_frame(cameo), cameo);
        let button = rect(32.0, 568.0, 52.0, 32.0);
        assert_eq!(frame.bar_rect_to_frame(button), button);
        assert_eq!(frame.point_to_layout(700.5, 99.5), (700.5, 99.5));
        assert_eq!(frame.layout_origin(), (0.0, 0.0));
        assert!(frame.is_sharp());
    }

    #[test]
    fn larger_sizes_scale_the_sidebar_and_bar_from_the_corner() {
        let large = SidebarFrame::new(1920, 1080, 150);
        assert_eq!(large.width_in_frame(), 252);
        assert_eq!(large.strip_height_in_frame(), 48);
        assert_eq!(large.column(), (1668, 0, 252, 1080));
        assert_eq!(large.strip(), (0, 1032, 1668, 48));
        assert_eq!(large.tactical_size(), (1668, 1032));
        assert_eq!(large.layout_screen(), (1280.0, 720.0));
        assert_eq!(large.surface_size(), (168, 720));
        assert_eq!(large.bar_surface_size(), (1112, 32));
        assert!(!large.is_sharp());

        assert_eq!(
            large.rect_to_frame(rect(1112.0, 0.0, 168.0, 720.0)),
            rect(1668.0, 0.0, 252.0, 1080.0)
        );
        assert_eq!(
            large.bar_rect_to_frame(rect(0.0, 688.0, 1112.0, 32.0)),
            rect(0.0, 1032.0, 1668.0, 48.0)
        );
        assert_eq!(large.point_to_layout(1818.0, 300.0), (1212.0, 200.0));
        assert_eq!(large.layout_origin(), (0.0, 0.0));

        let xl = SidebarFrame::new(1921, 1081, 200);
        assert_eq!(xl.layout_size(), (961, 541));
        assert_eq!(xl.surface_size(), (168, 541));
        assert_eq!(xl.strip(), (0, 1017, 1585, 64));
        assert_eq!(xl.bar_origin(), (-1.0, 1017.0));

        assert_eq!(xl.layout_origin(), (-1.0, 0.0));
        assert_eq!(xl.point_to_layout(-1.0, 0.0), (0.0, 0.0));
        assert_eq!(xl.point_to_layout(1920.0, 1080.0), (960.5, 540.0));

        let tiny = SidebarFrame::native(100, 20);
        assert_eq!(tiny.tactical_size(), (1, 1));
        assert_eq!(tiny.strip(), (0, 0, 0, 20));
        assert_eq!(tiny.bar_origin(), (0.0, -12.0));
        assert_eq!(
            xl.bar_rect_to_frame(rect(10.0, 509.0, 52.0, 32.0)),
            rect(19.0, 1017.0, 104.0, 64.0)
        );
        assert!(xl.is_sharp());
    }

    #[test]
    fn the_column_and_the_bar_can_change_edges_or_leave_the_battlefield_whole() {
        let left = SidebarFrame::native(800, 600).with_places(PanelPlaces {
            side: Edge::Left,
            side_floats: false,
            bar: Some(Edge::Top),
        });
        assert_eq!(left.column(), (0, 0, 168, 600));
        assert_eq!(left.strip(), (168, 0, 632, 32));
        assert_eq!(left.tactical_rect(), (168, 32, 632, 568));
        assert_eq!((left.layout_left(), left.frame_left()), (0.0, 0.0));
        assert_eq!(left.bar_origin(), (168.0, 0.0));

        let button = rect(200.0, 0.0, 52.0, 32.0);
        assert_eq!(left.bar_rect_to_frame(button), button);
        assert_eq!(left.bar_surface_size(), (632, 32));

        let large = SidebarFrame::new(1920, 1080, 150).with_places(left.places());
        assert_eq!(large.column(), (0, 0, 252, 1080));
        assert_eq!(large.tactical_rect(), (252, 48, 1668, 1032));
        assert_eq!(
            large.bar_rect_to_frame(rect(168.0, 0.0, 1112.0, 32.0)),
            rect(252.0, 0.0, 1668.0, 48.0)
        );

        let over = SidebarFrame::native(800, 600).with_places(PanelPlaces {
            side: Edge::Right,
            side_floats: true,
            bar: None,
        });
        assert_eq!(over.tactical_rect(), (0, 0, 800, 600));
        assert_eq!(over.column(), (632, 0, 168, 600));
        assert_eq!(over.strip().3, 0);

        let stock = SidebarFrame::native(800, 600);
        assert_eq!(stock.with_places(PanelPlaces::default()), stock);
        assert_eq!(stock.tactical_rect(), (0, 0, 632, 568));
    }

    #[test]
    fn a_band_takes_rows_from_the_bar_and_the_battlefield() {
        let band = |side, bar| {
            SidebarFrame::native(800, 600)
                .with_band_height(160)
                .with_places(PanelPlaces {
                    side,
                    side_floats: false,
                    bar,
                })
        };
        let bottom = band(Edge::Bottom, Some(Edge::Bottom));
        assert_eq!(bottom.column(), (0, 440, 800, 160));
        assert_eq!(bottom.strip(), (0, 408, 800, 32));
        assert_eq!(bottom.tactical_rect(), (0, 0, 800, 408));
        assert_eq!(bottom.surface_size(), (800, 160));
        assert_eq!(bottom.bar_surface_size(), (800, 32));

        assert_eq!(bottom.layout_screen(), (800.0, 160.0));
        assert_eq!(bottom.side_origin(), (0.0, 440.0));
        let radar = rect(16.0, 20.0, 140.0, 108.0);
        assert_eq!(bottom.rect_to_frame(radar), rect(16.0, 460.0, 140.0, 108.0));
        assert_eq!(bottom.point_to_layout(16.0, 460.0), (16.0, 20.0));
        assert_eq!(bottom.bar_origin(), (0.0, 408.0));

        assert_eq!(bottom.pixel_to_layout(37, 41), (37, 41));

        let top = band(Edge::Top, Some(Edge::Top));
        assert_eq!(top.column(), (0, 0, 800, 160));
        assert_eq!(top.strip(), (0, 160, 800, 32));
        assert_eq!(top.tactical_rect(), (0, 192, 800, 408));
        assert_eq!(top.side_origin(), (0.0, 0.0));

        let large = SidebarFrame::new(1920, 1080, 150)
            .with_band_height(160)
            .with_places(bottom.places());
        assert_eq!(large.column(), (0, 840, 1920, 240));
        assert_eq!(large.strip(), (0, 792, 1920, 48));
        assert_eq!(large.tactical_rect(), (0, 0, 1920, 792));
        assert_eq!(large.surface_size(), (1280, 160));
    }

    #[test]
    fn a_whole_layout_surface_puts_its_column_on_the_sidebar() {
        for (width, height) in [(800, 600), (1366, 768), (1920, 1080), (1921, 1081)] {
            for percent in [100, 150, 200] {
                let frame = SidebarFrame::new(width, height, percent);
                let (x, y) = frame.layout_origin();
                assert_eq!(x + frame.layout_left() * frame.scale(), frame.frame_left());
                assert_eq!(y, 0.0);
                assert_eq!(frame.point_to_layout(x, y), (0.0, 0.0));
            }
        }
    }

    #[test]
    fn zoomed_frames_draw_the_surfaces_at_the_window_pixels() {

        let normal = SidebarFrame::new(1280, 720, 100).in_window(300, false);
        assert_eq!(normal.draw_scale(), 3.0);
        assert_eq!(normal.surface_draw_size(), (504, 2160));
        assert_eq!(normal.bar_draw_size(), (3336, 96));
        assert_eq!(normal.copy_scale(), 1.0 / 3.0);
        assert!(!normal.copy_is_sharp() && normal.has_window_copy());
        assert_eq!(normal.window_copy_scale(), 1.0);
        assert!(normal.window_copy_is_sharp() && normal.draws_window_pixels());

        let between = SidebarFrame::new(1024, 576, 100).in_window(250, false);
        assert_eq!(
            (between.draw_scale(), between.window_copy_scale()),
            (2.0, 1.25)
        );
        assert!(!between.window_copy_is_sharp() && !between.draws_window_pixels());

        let xl = SidebarFrame::new(1920, 1080, 200).in_window(100, false);
        assert_eq!((xl.draw_scale(), xl.copy_scale()), (2.0, 1.0));
        assert!(xl.copy_is_sharp() && !xl.has_window_copy() && xl.draws_window_pixels());

        let large = SidebarFrame::new(1280, 720, 150);
        let unzoomed = large.in_window(100, false);
        assert_eq!((unzoomed.draw_scale(), unzoomed.copy_scale()), (1.5, 1.0));
        assert_eq!(unzoomed.surface_draw_size(), (252, 720));
        assert!(unzoomed.copy_is_sharp());
        assert!(
            unzoomed.draws_window_pixels() && !unzoomed.has_window_copy(),
            "a 1:1 copy shows the surface's own pixels"
        );

        assert_eq!(large.in_window(200, false).draw_scale(), 1.5);
        assert!(!large.in_window(200, false).has_window_copy());
        assert!(!large.in_window(200, false).draws_window_pixels());
        assert!(large.in_window(100, true).draws_window_pixels());
        let sharp = large.in_window(200, true);
        assert_eq!((sharp.draw_scale(), sharp.copy_scale()), (3.0, 0.5));
        assert!(sharp.window_copy_is_sharp() && sharp.draws_window_pixels());

        assert_eq!(
            normal.layout_size(),
            SidebarFrame::native(1280, 720).layout_size()
        );
        assert_eq!(normal.surface_size(), (168, 720));
    }

    #[test]
    fn whole_draw_scale_doubles_a_half_one() {
        let normal = SidebarFrame::new(1280, 720, 100)
            .in_window(100, false)
            .with_whole_draw_scale();
        assert_eq!((normal.draw_scale(), normal.copy_scale()), (2.0, 0.5));
        let large = SidebarFrame::new(1280, 720, 150)
            .in_window(100, true)
            .with_whole_draw_scale();
        assert_eq!((large.draw_scale(), large.copy_scale()), (3.0, 0.5));
        assert_eq!(large.surface_draw_size(), (504, 1440));
        let xl = SidebarFrame::new(1920, 1080, 200)
            .in_window(100, true)
            .with_whole_draw_scale();
        assert_eq!((xl.draw_scale(), xl.copy_scale()), (2.0, 1.0));
    }

    #[test]
    fn a_shrunk_cameo_cell_is_drawn_at_the_size_the_frame_shows_it() {
        for columns in [3, 4, 5] {
            let mut spec = crate::ui::sidebar::SidebarChromeLayoutSpec::stock();
            spec.apply_player_columns(columns);
            let frame = SidebarFrame::new(1920, 1080, 150).in_window(100, false);
            let shown = spec.cameo_width * frame.scale();
            let drawn = spec.cameo_width * frame.draw_scale();
            assert!(
                drawn >= shown - 1e-3,
                "{columns} columns draw a {drawn} px cameo cell that shows as {shown} px"
            );
            assert_eq!(frame.copy_scale(), 1.0);
        }
    }

    #[test]
    fn frame_pixels_hit_the_layout_pixel_the_copy_shows() {
        let normal = SidebarFrame::native(800, 600);
        assert_eq!(normal.pixel_to_layout(37, 41), (37, 41));

        let xl = SidebarFrame::new(1920, 1080, 200);
        assert_eq!(xl.pixel_to_layout(38, 40), (19, 20));
        assert_eq!(xl.pixel_to_layout(39, 41), (19, 20));
        assert_eq!(xl.pixel_to_layout(40, 42), (20, 21));

        let odd = SidebarFrame::new(1921, 1081, 200);
        assert_eq!(odd.pixel_to_layout(0, 0), (0, 0));
        assert_eq!(odd.pixel_to_layout(1, 1), (1, 0));
        assert_eq!(odd.pixel_to_layout(2, 2), (1, 1));

        let large = SidebarFrame::new(1920, 1080, 150);
        assert_eq!(large.pixel_to_layout(0, 0), (0, 0));
        assert_eq!(large.pixel_to_layout(1, 1), (1, 1));
        assert_eq!(large.pixel_to_layout(2, 2), (1, 1));
        assert_eq!(large.pixel_to_layout(3, 3), (2, 2));
    }
}

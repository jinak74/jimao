#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RectPx {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl RectPx {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub const fn translate(self, dx: i32, dy: i32) -> Self {
        Self {
            x: self.x.saturating_add(dx),
            y: self.y.saturating_add(dy),
            w: self.w,
            h: self.h,
        }
    }

    pub fn contains(self, x: i32, y: i32) -> bool {

        x >= self.x
            && y >= self.y
            && i64::from(x) < i64::from(self.x) + i64::from(self.w)
            && i64::from(y) < i64::from(self.y) + i64::from(self.h)
    }

    pub fn bounded(self) -> Self {
        Self::new(
            self.x,
            self.y,
            self.w.clamp(0, i32::MAX - self.x.max(0)),
            self.h.clamp(0, i32::MAX - self.y.max(0)),
        )
    }

    pub fn intersect(self, other: Self) -> Self {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let right = self.x.saturating_add(self.w).min(other.x.saturating_add(other.w));
        let bottom = self.y.saturating_add(self.h).min(other.y.saturating_add(other.h));
        Self::new(x, y, right.saturating_sub(x).max(0), bottom.saturating_sub(y).max(0))
    }

    pub fn union(self, other: Self) -> Self {
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        let right = self
            .x
            .saturating_add(self.w)
            .max(other.x.saturating_add(other.w));
        let bottom = self
            .y
            .saturating_add(self.h)
            .max(other.y.saturating_add(other.h));
        Self::new(x, y, right.saturating_sub(x), bottom.saturating_sub(y))
    }

    pub fn around(rects: impl IntoIterator<Item = Self>) -> Option<Self> {
        rects.into_iter().reduce(Self::union)
    }

    pub const fn outset(self, by: i32) -> Self {
        Self::new(self.x - by, self.y - by, self.w + 2 * by, self.h + 2 * by)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShellScale {
    base_w: i32,
    base_h: i32,
    screen_w: i32,
    screen_h: i32,

    right: bool,
}

impl ShellScale {

    pub const IDENTITY: Self = Self::unscaled(1, 1);

    pub const fn unscaled(base_w: i32, base_h: i32) -> Self {
        Self::fit(base_w, base_h, base_w, base_h)
    }

    pub const fn fit(base_w: i32, base_h: i32, screen_w: i32, screen_h: i32) -> Self {
        Self {
            base_w,
            base_h,
            screen_w,
            screen_h,
            right: false,
        }
    }

    pub const fn in_window(self, screen_w: i32, screen_h: i32) -> Self {
        Self::fit(self.base_w, self.base_h, screen_w, screen_h)
    }

    pub const fn base(self) -> (i32, i32) {
        (self.base_w, self.base_h)
    }

    pub fn anchored_right(self) -> Self {
        Self {
            right: true,
            ..self
        }
    }

    pub fn centred(self) -> Self {
        Self {
            right: false,
            ..self
        }
    }

    pub fn is_anchored_right(self) -> bool {
        self.right
    }

    pub fn factor(self) -> f32 {
        let fit_w = self.screen_w as f32 / self.base_w as f32;
        let fit_h = self.screen_h as f32 / self.base_h as f32;
        fit_w.min(fit_h)
    }

    pub fn dialog_rect(self) -> RectPx {
        let factor = self.factor();
        let w = (self.base_w as f32 * factor).round() as i32;
        let h = (self.base_h as f32 * factor).round() as i32;
        let spare = self.screen_w - w;
        let x = if self.right { spare } else { spare / 2 };
        RectPx::new(x, (self.screen_h - h) / 2, w, h)
    }

    pub fn window(self) -> RectPx {
        RectPx::new(0, 0, self.screen_w, self.screen_h)
    }

    pub fn dialog_origin_or(self, unscaled: (i32, i32)) -> (i32, i32) {
        if self.is_unscaled() {
            unscaled
        } else {
            let dialog = self.dialog_rect();
            (dialog.x, dialog.y)
        }
    }

    pub fn is_unscaled(self) -> bool {
        self.screen_w == self.base_w && self.screen_h == self.base_h
    }

    pub fn scale_rect(self, rect: RectPx) -> RectPx {
        let factor = self.factor();
        let origin = self.dialog_rect();
        let edge = |authored: i32| (authored as f32 * factor).round() as i32;
        let x0 = origin.x + edge(rect.x);
        let y0 = origin.y + edge(rect.y);
        let x1 = origin.x + edge(rect.x + rect.w);
        let y1 = origin.y + edge(rect.y + rect.h);
        RectPx::new(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0))
    }

    pub fn scale_point(self, point: [i32; 2]) -> [i32; 2] {
        let rect = self.scale_rect(RectPx::new(point[0], point[1], 0, 0));
        [rect.x, rect.y]
    }

    pub fn art_size(self, w: f32, h: f32) -> [f32; 2] {
        let factor = self.factor();
        [w * factor, h * factor]
    }

    pub(crate) fn base_point(self, x: i32, y: i32) -> (i32, i32) {
        let origin = self.dialog_rect();
        let factor = self.factor();
        let back = |offset: i32| (offset as f32 / factor).round() as i32;
        (back(x - origin.x), back(y - origin.y))
    }

    pub fn base_rect(self, rect: RectPx) -> RectPx {
        let (x0, y0) = self.base_point(rect.x, rect.y);
        let (x1, y1) = self.base_point(rect.x + rect.w, rect.y + rect.h);
        RectPx::new(x0, y0, x1 - x0, y1 - y0)
    }

    pub fn derive_rect(self, rect: RectPx, derive: impl FnOnce(RectPx) -> RectPx) -> RectPx {
        if self.is_unscaled() {
            derive(rect)
        } else {
            self.scale_rect(derive(self.base_rect(rect)))
        }
    }
}

pub trait ScaledRects {
    fn scaled_rects(&self, scale: ShellScale) -> Self;
}

impl ScaledRects for RectPx {
    fn scaled_rects(&self, scale: ShellScale) -> Self {
        scale.scale_rect(*self)
    }
}

impl<T: ScaledRects, const N: usize> ScaledRects for [T; N] {
    fn scaled_rects(&self, scale: ShellScale) -> Self {
        std::array::from_fn(|index| self[index].scaled_rects(scale))
    }
}

impl<T: ScaledRects> ScaledRects for Vec<T> {
    fn scaled_rects(&self, scale: ShellScale) -> Self {
        self.iter().map(|value| value.scaled_rects(scale)).collect()
    }
}

impl<A: ScaledRects, B: ScaledRects> ScaledRects for (A, B) {
    fn scaled_rects(&self, scale: ShellScale) -> Self {
        (self.0.scaled_rects(scale), self.1.scaled_rects(scale))
    }
}

macro_rules! unscaled {
    ($($ty:ty),*) => {
        $(impl ScaledRects for $ty {
            fn scaled_rects(&self, _: ShellScale) -> Self {
                *self
            }
        })*
    };
}
unscaled!(u16, &'static str);

pub fn fit_window<L: ScaledRects>(
    base_w: i32,
    base_h: i32,
    screen_w: u32,
    screen_h: u32,
    layout: impl FnOnce(u32, u32) -> L,
) -> L {
    let scale = ShellScale::fit(base_w, base_h, screen_w as i32, screen_h as i32);
    layout(base_w as u32, base_h as u32).scaled_rects(scale)
}

pub fn layout_on<L: ScaledRects>(
    scale: ShellScale,
    screen_w: i32,
    screen_h: i32,
    layout: impl FnOnce(i32, i32) -> L,
) -> L {
    if scale.is_unscaled() {
        layout(screen_w, screen_h)
    } else {
        let (base_w, base_h) = scale.base();
        layout(base_w, base_h).scaled_rects(scale)
    }
}

#[macro_export]
macro_rules! scaled_rects {
    ($ty:ty { $([$scale:ident $(, $window:ident)?])? $($field:ident),* $(,)? $(; keep: $($keep:ident),* $(,)?)? }) => {
        impl $crate::shell::geom::ScaledRects for $ty {
            fn scaled_rects(&self, scale: $crate::shell::geom::ShellScale) -> Self {
                Self {
                    $($scale: scale, $($window: scale.window(),)?)?
                    $($field: $crate::shell::geom::ScaledRects::scaled_rects(&self.$field, scale),)*
                    $($($keep: ::core::clone::Clone::clone(&self.$keep),)*)?
                }
            }
        }
    };
}

impl<T: ScaledRects> ScaledRects for Option<T> {
    fn scaled_rects(&self, scale: ShellScale) -> Self {
        self.as_ref().map(|value| value.scaled_rects(scale))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE_W: i32 = 800;
    const BASE_H: i32 = 600;
    const UNSCALED: ShellScale = ShellScale::unscaled(BASE_W, BASE_H);

    fn fit(screen_w: i32, screen_h: i32) -> ShellScale {
        ShellScale::fit(BASE_W, BASE_H, screen_w, screen_h)
    }

    #[test]
    fn fill_window_scale_keeps_the_shell_shape_and_centres_it() {

        let wide = fit(3440, 1440);
        assert_eq!(wide.factor(), 2.4);
        assert_eq!(wide.dialog_rect(), RectPx::new(760, 0, 1920, 1440));
        assert_eq!(
            wide.scale_rect(RectPx::new(644, 199, 156, 42)),
            RectPx::new(2306, 478, 374, 100)
        );
        assert_eq!(wide.base_point(2306, 478), (644, 199));

        let tall = fit(1200, 1200);
        assert_eq!(tall.factor(), 1.5);
        assert_eq!(tall.dialog_rect(), RectPx::new(0, 150, 1200, 900));

        assert_eq!(fit(1600, 1200).dialog_rect(), RectPx::new(0, 0, 1600, 1200));
        assert_eq!(UNSCALED.dialog_rect(), RectPx::new(0, 0, BASE_W, BASE_H));
    }

    #[test]
    fn base_rect_recovers_every_authored_rect_from_1x_up() {

        let windows = [
            (1024, 768),
            (1280, 720),
            (1366, 768),
            (1600, 600),
            (1920, 1080),
            (3440, 1440),
        ];
        for (w, h) in windows {
            let scale = fit(w, h);
            for x in 0..BASE_W {
                for width in [38, 44, 117, 150, 180, 207] {
                    let authored = RectPx::new(x, x % BASE_H, width, 23);
                    assert_eq!(
                        scale.base_rect(scale.scale_rect(authored)),
                        authored,
                        "{w}x{h}"
                    );
                }
            }
        }
    }

    #[test]
    fn derive_rect_runs_the_derivation_in_authored_pixels() {

        fn inset(rect: RectPx) -> RectPx {
            RectPx::new(rect.x + 2, rect.y + 2, rect.w - 4, rect.h - 4)
        }

        let authored = RectPx::new(100, 200, 207, 23);
        assert_eq!(UNSCALED.derive_rect(authored, inset), inset(authored));

        let scale = fit(1600, 1200);
        let device = scale.scale_rect(authored);
        assert_eq!(scale.base_rect(device), authored);
        assert_eq!(
            scale.derive_rect(device, inset),
            scale.scale_rect(inset(authored))
        );
        assert_eq!(
            scale.derive_rect(device, inset),
            RectPx::new(204, 404, 406, 38)
        );
    }

    #[test]
    fn identity_maps_every_rect_to_itself() {
        let rect = RectPx::new(100, 200, 207, 23);
        assert!(ShellScale::IDENTITY.is_unscaled());
        assert_eq!(ShellScale::IDENTITY.factor(), 1.0);
        assert_eq!(ShellScale::IDENTITY.scale_rect(rect), rect);
        assert_eq!(ShellScale::IDENTITY.base_rect(rect), rect);
        assert_eq!(
            ShellScale::IDENTITY.derive_rect(rect, |r| r.translate(2, 2)),
            rect.translate(2, 2)
        );
    }
}

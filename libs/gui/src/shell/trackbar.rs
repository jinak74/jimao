use super::geom::{RectPx, ShellScale};

pub const PLAQUE_RESERVE: i32 = 50;

pub const THUMB_W: i32 = 12;

fn trackbar_position_from_x(
    raw_mouse_x: i32,
    client_width: i32,
    plaque_reserve: i32,
    range: i32,
) -> i32 {
    let usable_span = (client_width - plaque_reserve - 13).max(1);
    let maximum_track_x = (client_width - plaque_reserve - 12).max(1);
    let track_x = (raw_mouse_x - 6).clamp(1, maximum_track_x);

    let relative = (i64::from(track_x - 1) * (i64::from(range) + 1)) / i64::from(usable_span);
    relative.min(i64::from(range)) as i32
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackbarPress {

    Miss,

    Hold,

    Drag,

    Jump(i32),
}

fn trackbar_press(
    position: i32,
    local_x: i32,
    local_y: i32,
    width: i32,
    height: i32,
    reserve: i32,
    range: i32,
) -> TrackbarPress {
    if !(0..width).contains(&local_x) || !(0..height).contains(&local_y) {
        return TrackbarPress::Miss;
    }
    if !admits_press_y(local_y, height) {
        return TrackbarPress::Hold;
    }
    let left = thumb_left(position, width, reserve, range);
    if (left..left + THUMB_W).contains(&local_x) {
        return TrackbarPress::Drag;
    }
    TrackbarPress::Jump(trackbar_position_from_x(local_x, width, reserve, range))
}

const fn admits_press_y(local_y: i32, height: i32) -> bool {
    local_y > height - 18 && local_y < height
}

fn thumb_left(position: i32, client_width: i32, reserve: i32, range: i32) -> i32 {
    let usable_span = (client_width - reserve - 13).max(1);

    let offset = i64::from(position) * i64::from(usable_span) / i64::from(range.max(1));
    1 + offset.clamp(i64::from(i32::MIN) + 1, i64::from(i32::MAX) - 1) as i32
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AuthoredTrack {

    local_x: i32,

    local_y: i32,
    width: i32,
    height: i32,
}

fn authored_track(window: RectPx, cursor: (i32, i32), scale: ShellScale) -> AuthoredTrack {
    let base = scale.base_rect(window);
    let (x, y) = scale.base_point(cursor.0, cursor.1);
    AuthoredTrack {
        local_x: x - base.x,
        local_y: y - base.y,
        width: base.w,
        height: base.h,
    }
}

fn thumb_left_at(
    position: i32,
    window: RectPx,
    reserve: i32,
    range: i32,
    scale: ShellScale,
) -> i32 {
    let base = scale.base_rect(window);
    (thumb_left(position, base.w, reserve, range) as f32 * scale.factor()).round() as i32
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackbarRange {
    pub min: i32,
    pub max: i32,
    pub step: i32,

    pub reserve: i32,
}

impl TrackbarRange {

    pub const fn new(min: i32, max: i32, step: i32) -> Self {
        let step = if step == 0 { 1 } else { step };
        Self {
            min,
            max,
            step,
            reserve: PLAQUE_RESERVE,
        }
    }

    pub const fn with_plaque(self, plaque: bool) -> Self {
        Self {
            reserve: if plaque { PLAQUE_RESERVE } else { 0 },
            ..self
        }
    }

    pub const fn stepped(self, value: i32) -> i32 {
        value.wrapping_div(self.step).saturating_mul(self.step)
    }

    pub const fn set_up(self, value: i32) -> i32 {
        if value >= self.min && value <= self.max {
            return value;
        }
        let range = self.max.saturating_sub(self.min);
        let position = if range < 0 { range } else { 0 };
        let position = if position < self.min {
            self.min
        } else {
            position
        };
        self.min.saturating_add(position)
    }

    const fn range(self) -> i32 {
        self.max.saturating_sub(self.min)
    }

    pub fn thumb_left(self, value: i32, width: i32) -> i32 {
        thumb_left(value.saturating_sub(self.min), width, self.reserve, self.range())
    }

    pub fn thumb_left_in(self, value: i32, window: RectPx, scale: ShellScale) -> i32 {
        thumb_left_at(value.saturating_sub(self.min), window, self.reserve, self.range(), scale)
    }

    pub fn value_at(self, x: i32, width: i32) -> i32 {
        let position = trackbar_position_from_x(x, width, self.reserve, self.range());
        self.stepped(self.min.saturating_add(position))
    }

    pub fn value_at_in(self, x: i32, window: RectPx, scale: ShellScale) -> i32 {
        let track = authored_track(window, (x, 0), scale);
        self.value_at(track.local_x, track.width)
    }

    pub fn press(self, value: i32, x: i32, y: i32, width: i32, height: i32) -> TrackbarPress {
        let position = value.saturating_sub(self.min);
        match trackbar_press(position, x, y, width, height, self.reserve, self.range()) {
            TrackbarPress::Jump(position) => {
                TrackbarPress::Jump(self.stepped(self.min.saturating_add(position)))
            }
            other => other,
        }
    }

    pub fn press_in(
        self,
        value: i32,
        x: i32,
        y: i32,
        window: RectPx,
        scale: ShellScale,
    ) -> TrackbarPress {
        let track = authored_track(window, (x, y), scale);
        self.press(
            value,
            track.local_x,
            track.local_y,
            track.width,
            track.height,
        )
    }
}

pub fn value_text_rect(window: RectPx, scale: ShellScale) -> RectPx {
    scale.derive_rect(window, |window| {
        RectPx::new(window.x + window.w - 0x31, window.y, 0x31, window.h)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_press_on_the_window_holds_and_only_the_strip_moves() {

        let press = |x, y| trackbar_press(0, x, y, 129, 22, PLAQUE_RESERVE, 50);
        for (x, y) in [(-1, 10), (129, 10), (40, -1), (40, 22)] {
            assert_eq!(press(x, y), TrackbarPress::Miss, "({x}, {y})");
        }
        for y in 0..=4 {
            assert_eq!(press(40, y), TrackbarPress::Hold, "y={y}");
        }
        assert_eq!(press(1, 5), TrackbarPress::Drag);
        assert_eq!(press(12, 21), TrackbarPress::Drag);
        assert_eq!(press(0, 5), TrackbarPress::Jump(0));
        assert_eq!(press(13, 5), TrackbarPress::Jump(4));
    }

    #[test]
    fn stretched_window_presses_use_the_authored_track() {

        let range = TrackbarRange::new(5000, 5500, 1);
        let authored = RectPx::new(404, 314, 129, 22);
        let double = ShellScale::fit(800, 600, 1600, 1200);
        let device = double.scale_rect(authored);

        assert_eq!(
            range.thumb_left_in(5000, authored, ShellScale::unscaled(800, 600)),
            range.thumb_left(5000, authored.w)
        );
        assert_eq!(
            range.press_in(0, 404, 324, authored, ShellScale::unscaled(800, 600)),
            range.press(0, 0, 10, authored.w, authored.h)
        );

        assert_eq!(range.thumb_left_in(5000, device, double), 2);
        assert_eq!(
            range.press_in(0, 808, 648, device, double),
            range.press(0, 0, 10, 129, 22)
        );
        assert_eq!(
            range.value_at_in(834, device, double),
            range.value_at(13, 129)
        );
    }

    #[test]
    fn an_extreme_range_neither_overflows_nor_leaves_it() {
        let range = TrackbarRange::new(i32::MIN, i32::MAX, 1);
        for x in [0, 60, 128] {
            let value = range.value_at(x, 129);
            assert!(range.thumb_left(value, 129) >= 1, "x={x}");
        }
        assert_eq!(range.value_at(128, 129), i32::MIN + i32::MAX);
        let negative = TrackbarRange::new(i32::MIN, 0, -1);
        assert_eq!(negative.stepped(7), 7);
        negative.stepped(i32::MIN);
    }
}

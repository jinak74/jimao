#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldPart {
    Messages,
    Timers,
    Banner,

    Powers,
}

impl FieldPart {

    pub const ALL: [Self; 4] = [Self::Messages, Self::Timers, Self::Banner, Self::Powers];

    pub fn name(self) -> &'static str {
        match self {
            Self::Messages => "Messages",
            Self::Timers => "Timers",
            Self::Banner => "Banner",
            Self::Powers => "Powers",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|part| part.name().eq_ignore_ascii_case(name))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Along {

    #[default]
    Start,
    Middle,

    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Hold {
    pub x: Along,
    pub y: Along,
}

impl Hold {

    pub fn named(word: &str) -> Option<Self> {
        use Along::{End, Middle, Start};
        [
            ("TopLeft", Start, Start),
            ("Top", Middle, Start),
            ("TopRight", End, Start),
            ("Left", Start, Middle),
            ("Middle", Middle, Middle),
            ("Right", End, Middle),
            ("BottomLeft", Start, End),
            ("Bottom", Middle, End),
            ("BottomRight", End, End),
        ]
        .into_iter()
        .find(|(name, _, _)| name.eq_ignore_ascii_case(word))
        .map(|(_, x, y)| Self { x, y })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PartBox {
    pub hold: Hold,
    pub x: i32,
    pub y: i32,
    pub width: Option<i32>,
    pub height: Option<i32>,
}

impl PartBox {

    pub const WHOLE: Self = Self {
        hold: Hold {
            x: Along::Start,
            y: Along::Start,
        },
        x: 0,
        y: 0,
        width: None,
        height: None,
    };

    pub fn in_area(self, area: [i32; 4]) -> [i32; 4] {
        let axis = |along: Along, start: i32, extent: i32, offset: i32, size: Option<i32>| {
            let size = size
                .unwrap_or(match along {
                    Along::Middle => extent,
                    Along::Start | Along::End => extent.saturating_sub(offset),
                })
                .max(1);
            let at = match along {
                Along::Start => start.saturating_add(offset),
                Along::Middle => start
                    .saturating_add((extent - size) / 2)
                    .saturating_add(offset),
                Along::End => start
                    .saturating_add(extent)
                    .saturating_sub(size)
                    .saturating_sub(offset),
            };
            (at, size)
        };
        let (x, width) = axis(self.hold.x, area[0], area[2], self.x, self.width);
        let (y, height) = axis(self.hold.y, area[1], area[3], self.y, self.height);
        [x, y, width, height]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooltipPlace {

    pub hold: Option<Hold>,

    pub x: i32,
    pub y: i32,
}

impl Default for TooltipPlace {
    fn default() -> Self {
        Self::ORIGINAL
    }
}

impl TooltipPlace {

    pub const ORIGINAL: Self = Self {
        hold: None,
        x: 12,
        y: 16,
    };

    pub fn fixed_in(self, screen: [f32; 4], size: [f32; 2]) -> Option<[f32; 2]> {
        let hold = self.hold?;
        let axis = |along: Along, start: f32, extent: f32, offset: i32, size: f32| match along {
            Along::Start => start + offset as f32,
            Along::Middle => start + ((extent - size) / 2.0).floor() + offset as f32,
            Along::End => start + extent - size - offset as f32,
        };
        Some([
            axis(hold.x, screen[0], screen[2], self.x, size[0]),
            axis(hold.y, screen[1], screen[3], self.y, size[1]),
        ])
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldLayout {
    pub messages: PartBox,
    pub timers: PartBox,
    pub banner: PartBox,

    pub powers: [i32; 2],

    pub shown: [bool; 4],
    pub tooltip: TooltipPlace,
}

impl Default for FieldLayout {
    fn default() -> Self {
        Self::ORIGINAL
    }
}

impl FieldLayout {

    pub const ORIGINAL: Self = Self {
        messages: PartBox::WHOLE,
        timers: PartBox::WHOLE,
        banner: PartBox::WHOLE,
        powers: [0, 0],
        shown: [true; 4],
        tooltip: TooltipPlace::ORIGINAL,
    };

    pub fn shows(&self, part: FieldPart) -> bool {
        self.shown[part as usize]
    }

    pub fn part_rect(&self, part: FieldPart, field: [i32; 4]) -> [i32; 4] {
        match part {
            FieldPart::Messages => self.messages.in_area(field),
            FieldPart::Timers => self.timers.in_area(field),
            FieldPart::Banner => self.banner.in_area(field),
            FieldPart::Powers => [
                field[0].saturating_add(self.powers[0]),
                field[1].saturating_add(self.powers[1]),
                field[2],
                field[3],
            ],
        }
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    #[test]
    fn a_box_is_the_whole_area_until_a_layout_moves_or_sizes_it() {
        let field = [168, 32, 632, 568];
        assert_eq!(PartBox::default().in_area(field), field);

        let inset = PartBox {
            x: 200,
            y: 40,
            ..PartBox::default()
        };
        assert_eq!(inset.in_area(field), [368, 72, 432, 528]);

        let corner = PartBox {
            hold: Hold::named("bottomright").unwrap(),
            x: 10,
            y: 20,
            width: Some(300),
            height: Some(100),
        };
        assert_eq!(corner.in_area(field), [490, 480, 300, 100]);

        let middle = PartBox {
            hold: Hold::named("Middle").unwrap(),
            y: -50,
            width: Some(200),
            height: Some(68),
            ..PartBox::default()
        };
        assert_eq!(middle.in_area(field), [384, 232, 200, 68]);

        let past = PartBox {
            x: 9000,
            ..PartBox::default()
        };
        assert_eq!(past.in_area(field)[2], 1);
        assert!(Hold::named("Centre").is_none());
    }

    #[test]
    fn a_tooltip_follows_the_cursor_or_stays_in_a_corner() {
        let screen = [0.0, 0.0, 800.0, 600.0];
        assert_eq!(TooltipPlace::default().fixed_in(screen, [86.0, 38.0]), None);
        let corner = TooltipPlace {
            hold: Hold::named("BottomLeft"),
            x: 8,
            y: 4,
        };
        assert_eq!(corner.fixed_in(screen, [86.0, 38.0]), Some([8.0, 558.0]));
    }
}

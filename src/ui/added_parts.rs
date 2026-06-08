use crate::ui::field_layout::PartBox;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holder {

    Side,

    Field,

    Group(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextValue {

    Credits,

    Power,

    Drain,

    Name,

    Time,

    Kills,

    Losses,
}

impl TextValue {
    pub const ALL: [Self; 7] = [
        Self::Credits,
        Self::Power,
        Self::Drain,
        Self::Name,
        Self::Time,
        Self::Kills,
        Self::Losses,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Credits => "Credits",
            Self::Power => "Power",
            Self::Drain => "Drain",
            Self::Name => "Name",
            Self::Time => "Time",
            Self::Kills => "Kills",
            Self::Losses => "Losses",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|value| value.name().eq_ignore_ascii_case(name))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextShows {

    Value(TextValue),

    Label(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddedKind {

    Button {
        command: Option<String>,
        label: String,
        art: Option<String>,
    },
    Text {
        shows: TextShows,
    },

    Image {
        art: String,
    },

    Bar,

    List,

    Group {
        column: bool,
        gap: i32,
    },

    CameoGrid {
        tab: crate::ui::sidebar::SidebarTab,
        columns: Option<usize>,
        rows: usize,
    },
}

pub fn flow(
    sizes: &[[i32; 2]],
    column: bool,
    gap: i32,
    wrap: Option<i32>,
) -> (Vec<[i32; 2]>, [i32; 2]) {

    let (along, across) = if column { (1, 0) } else { (0, 1) };
    let mut places = Vec::with_capacity(sizes.len());
    let (mut at, mut line_start, mut line_thick, mut longest) = (0i32, 0i32, 0i32, 0i32);
    for size in sizes {
        let passes = wrap.is_some_and(|wrap| at > 0 && at + size[along] > wrap);
        if passes {
            line_start += line_thick + gap;
            (at, line_thick) = (0, 0);
        }
        let mut place = [0; 2];
        place[along] = at;
        place[across] = line_start;
        places.push(place);
        longest = longest.max(at + size[along]);
        line_thick = line_thick.max(size[across]);
        at += size[along] + gap;
    }
    let mut whole = [0; 2];
    whole[along] = longest;
    whole[across] = line_start + line_thick;
    (places, whole)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddedPart {

    pub section: String,
    pub holder: Holder,
    pub kind: AddedKind,

    pub place: PartBox,
}

impl AddedPart {

    pub fn rect_in(&self, area: [i32; 4], natural: [i32; 2]) -> [i32; 4] {
        PartBox {
            width: Some(self.place.width.unwrap_or(natural[0])),
            height: Some(self.place.height.unwrap_or(natural[1])),
            ..self.place
        }
        .in_area(area)
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;
    use crate::ui::field_layout::Hold;

    #[test]
    fn an_added_part_keeps_its_own_size_in_the_corner_it_holds() {
        let part = |place| AddedPart {
            section: "Mine.Stop".to_owned(),
            holder: Holder::Field,
            kind: AddedKind::Text {
                shows: TextShows::Value(TextValue::Credits),
            },
            place,
        };
        let field = [168, 32, 632, 568];

        let plain = part(PartBox {
            x: 10,
            y: 4,
            ..PartBox::WHOLE
        });
        assert_eq!(plain.rect_in(field, [40, 13]), [178, 36, 40, 13]);

        let corner = part(PartBox {
            hold: Hold::named("BottomRight").unwrap(),
            x: 6,
            y: 6,
            width: Some(80),
            height: None,
        });
        assert_eq!(corner.rect_in(field, [40, 13]), [714, 581, 80, 13]);
        assert_eq!(TextValue::named("credits"), Some(TextValue::Credits));
        assert_eq!(TextValue::named("Gold"), None);
    }

    #[test]
    fn a_group_places_its_parts_one_after_another_and_wraps() {
        let sizes = [[52, 32], [40, 17], [52, 32]];

        assert_eq!(
            flow(&sizes, false, 4, None),
            (vec![[0, 0], [56, 0], [100, 0]], [152, 32])
        );

        assert_eq!(
            flow(&sizes, true, 2, None),
            (vec![[0, 0], [0, 34], [0, 53]], [52, 85])
        );

        assert_eq!(
            flow(&sizes, false, 4, Some(100)),
            (vec![[0, 0], [56, 0], [0, 36]], [96, 68])
        );

        assert_eq!(flow(&[[120, 10]], false, 4, Some(100)).1, [120, 10]);
        assert_eq!(flow(&[], false, 4, None), (vec![], [0, 0]));
    }
}

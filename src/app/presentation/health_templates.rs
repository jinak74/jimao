use std::cell::RefCell;
use std::sync::LazyLock;

use jimao_gui::Rect;
use jimao_gui::origin::Origin;
use jimao_gui::status::{
    Amount, ArtId, Condition, Element, MAX_SLOT_ARTS, ObjectView, Slot, SourceId, StatusTemplate,
    World, WorldCmd, WorldOp,
};

use crate::app::presentation::ui_overlays::ScalePipDraw;
use crate::map::entities::EntityCategory;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HealthClass {
    Vehicle,
    Infantry,
    Building,
}

impl HealthClass {

    pub(crate) fn of(category: EntityCategory) -> Self {
        match category {
            EntityCategory::Infantry => Self::Infantry,
            EntityCategory::Structure => Self::Building,
            _ => Self::Vehicle,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HealthBand {
    Green,
    Yellow,
    Red,
}

struct UnitBar {
    class: HealthClass,
    background_frame: u32,
    background_offset: (i32, i32),
    pip_offset: (i32, i32),
}

const UNIT_BARS: [UnitBar; 2] = [
    UnitBar {
        class: HealthClass::Vehicle,
        background_frame: 0,
        background_offset: (1, -26),
        pip_offset: (-15, -25),
    },
    UnitBar {
        class: HealthClass::Infantry,
        background_frame: 1,
        background_offset: (11, -25),
        pip_offset: (-5, -24),
    },
];

const UNIT_PIP_STEP: i32 = 2;

const BUILDING_PIP_STEP: (i32, i32) = (-4, 2);

const BUILDING_EMPTY_FRAME: u32 = 0;

fn unit_frame(band: HealthBand) -> u32 {
    let first = if crate::util::ra2_launch::enabled() { 15 } else { 16 };
    first
        + match band {
            HealthBand::Green => 0,
            HealthBand::Yellow => 1,
            HealthBand::Red => 2,
        }
}

const fn building_frame(band: HealthBand) -> u32 {
    match band {
        HealthBand::Green => 1,
        HealthBand::Yellow => 2,
        HealthBand::Red => 4,
    }
}

pub(crate) fn unit_row_half_width(pips: u32) -> f32 {
    UNIT_PIP_STEP as f32 * pips.saturating_sub(1) as f32 / 2.0
}

const BANDS: [HealthBand; 3] = [HealthBand::Green, HealthBand::Yellow, HealthBand::Red];

const HEALTH: SourceId = SourceId(0);

const fn band_source(band: HealthBand) -> SourceId {
    match band {
        HealthBand::Green => SourceId(1),
        HealthBand::Yellow => SourceId(2),
        HealthBand::Red => SourceId(3),
    }
}

const fn class_bit(class: HealthClass) -> u32 {
    match class {
        HealthClass::Vehicle => 1,
        HealthClass::Infantry => 2,
        HealthClass::Building => 4,
    }
}

const BACKGROUND: u32 = 1;

const SCALE: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mark {
    BombClock,
    Wrench,
    PowerOff,
    Rank,
    SelfHeal,

    ShieldBackground,

    GroupLabel,
    SuperLabel,
    InfoLabel,
    StatusLabel,

    DigitalDisplay,

    BeaconLabel,

    FlyingCredits,

    TalkBubble,
}

const MARKS: [(Mark, &str); 14] = [
    (Mark::BombClock, "status.bomb_clock"),
    (Mark::Wrench, "status.wrench"),
    (Mark::PowerOff, "status.power_off"),
    (Mark::Rank, "status.rank"),
    (Mark::SelfHeal, "status.self_heal"),
    (Mark::ShieldBackground, "status.shield_background"),
    (Mark::GroupLabel, "label.group"),
    (Mark::SuperLabel, "label.super"),
    (Mark::InfoLabel, "label.info"),
    (Mark::StatusLabel, "label.status"),
    (Mark::DigitalDisplay, "label.digital"),
    (Mark::BeaconLabel, "label.beacon"),
    (Mark::FlyingCredits, "label.credits"),
    (Mark::TalkBubble, "status.talk_bubble"),
];

const SHIELD: u32 = 1 << 20;

const fn mark_bit(mark: Mark) -> u32 {
    4 << mark as u32
}

const _: () = assert!(mark_bit(Mark::TalkBubble) < SHIELD, "the marks' bits stay clear of the shield's");

const BORDER_ART: u32 = 1 << 16;

fn pips(frame: u32) -> ArtId {
    ArtId(frame)
}

fn border(frame: u32) -> ArtId {
    ArtId(BORDER_ART | frame)
}

fn at(x: i32, y: i32) -> Rect {
    Rect::new(x, y, 1, 1)
}

#[derive(Clone, Copy)]
enum Family {
    Bars,
    Scale,
    Shields,
    Mark(Mark),
}

type Places = &'static [(&'static str, u32, (i32, i32))];

const AT_POINT: Places = &[("", 0, (0, 0))];

#[cfg(not(feature = "phobos"))]
const RANK_PLACES: Places = &[
    (".infantry", class_bit(HealthClass::Infantry), (5, 2)),
    (
        ".other",
        class_bit(HealthClass::Vehicle) | class_bit(HealthClass::Building),
        (10, 6),
    ),
];

#[cfg(feature = "phobos")]
const RANK_PLACES: Places = AT_POINT;

const SELF_HEAL_PLACES: Places = &[
    (".vehicle", class_bit(HealthClass::Vehicle), (23, -22)),
    (
        ".infantry",
        class_bit(HealthClass::Infantry) | class_bit(HealthClass::Building),
        (15, -25),
    ),
];

const fn mark_places(mark: Mark) -> Places {
    match mark {
        Mark::Rank => RANK_PLACES,
        Mark::SelfHeal => SELF_HEAL_PLACES,
        _ => AT_POINT,
    }
}

fn templates() -> Vec<(Family, StatusTemplate)> {
    let mut all = Vec::with_capacity(UNIT_BARS.len());
    for bar in &UNIT_BARS {
        let name = match bar.class {
            HealthClass::Vehicle => "vehicle",
            _ => "infantry",
        };
        all.push((
            Family::Bars,
            StatusTemplate {
                name: format!("health.{name}.background"),
                category: class_bit(bar.class),
                state: BACKGROUND,
                elements: vec![Element::Icon {
                    rect: at(bar.background_offset.0, bar.background_offset.1),
                    art: border(bar.background_frame),
                }],
                ..Default::default()
            },
        ));
        for band in BANDS {
            all.push((
                Family::Bars,
                StatusTemplate {
                    name: format!("health.{name}.{band:?}").to_lowercase(),
                    category: class_bit(bar.class),
                    when: vec![Condition::Present(band_source(band))],
                    elements: vec![Element::Pips {
                        at: at(bar.pip_offset.0, bar.pip_offset.1),
                        step: (UNIT_PIP_STEP, 0),
                        source: HEALTH,
                        full: pips(unit_frame(band)),
                        empty: None,
                    }],
                    ..Default::default()
                },
            ));
        }
    }
    for band in BANDS {
        all.push((
            Family::Bars,
            StatusTemplate {
                name: format!("health.building.{band:?}").to_lowercase(),
                category: class_bit(HealthClass::Building),
                when: vec![Condition::Present(band_source(band))],
                elements: vec![Element::Pips {
                    at: at(0, 0),
                    step: BUILDING_PIP_STEP,
                    source: HEALTH,
                    full: pips(building_frame(band)),
                    empty: Some(pips(BUILDING_EMPTY_FRAME)),
                }],
                ..Default::default()
            },
        ));
    }

    let frames: Vec<ArtId> = (0..MAX_SLOT_ARTS as u32).map(pips).collect();
    for (name, class, start, step) in [
        ("scale.vehicle", HealthClass::Vehicle, (-15, 10), (4, 0)),
        ("scale.infantry", HealthClass::Infantry, (-4, 10), (4, 0)),
        ("scale.building", HealthClass::Building, (6, -1), (4, 2)),
    ] {
        all.push((
            Family::Scale,
            StatusTemplate {
                name: name.into(),
                category: class_bit(class),
                state: SCALE,
                elements: vec![Element::Slots {
                    at: at(start.0, start.1),
                    step,
                    arts: frames.clone(),
                }],
                ..Default::default()
            },
        ));
    }
    for (mark, name) in MARKS {
        for &(suffix, category, (x, y)) in mark_places(mark) {
            all.push((
                Family::Mark(mark),
                StatusTemplate {
                    name: format!("{name}{suffix}"),
                    category,
                    state: mark_bit(mark),
                    elements: vec![Element::Slots {
                        at: at(x, y),
                        step: (0, 0),
                        arts: frames.clone(),
                    }],
                    ..Default::default()
                },
            ));
        }
    }

    all.push((
        Family::Shields,
        StatusTemplate {
            name: "shield.unit".into(),
            category: class_bit(HealthClass::Vehicle) | class_bit(HealthClass::Infantry),
            state: SHIELD,
            elements: vec![Element::Slots {
                at: at(2, 1),
                step: (2, 0),
                arts: frames.clone(),
            }],
            ..Default::default()
        },
    ));
    all.push((
        Family::Shields,
        StatusTemplate {
            name: "shield.building".into(),
            category: class_bit(HealthClass::Building),
            state: SHIELD,
            elements: vec![Element::Slots {
                at: at(0, 0),
                step: (-4, 2),
                arts: frames,
            }],
            ..Default::default()
        },
    ));
    all
}

struct BuiltIn {
    bars: World,
    scale: World,
    shields: World,

    marks: Vec<World>,
}

static BUILT_IN: LazyLock<BuiltIn> = LazyLock::new(|| {
    let mut built = BuiltIn {
        bars: World::default(),
        scale: World::default(),
        shields: World::default(),
        marks: MARKS.iter().map(|_| World::default()).collect(),
    };
    for (family, template) in templates() {
        let world = match family {
            Family::Bars => &mut built.bars,
            Family::Scale => &mut built.scale,
            Family::Shields => &mut built.shields,
            Family::Mark(mark) => &mut built.marks[mark as usize],
        };
        world
            .add_template(Origin::Host, template)
            .expect("the built-in status templates are within the limits");
    }
    built
});

thread_local! {

    static CMDS: RefCell<Vec<WorldCmd>> = const { RefCell::new(Vec::new()) };

    static SLOTS: RefCell<Vec<Slot>> = const { RefCell::new(Vec::new()) };
}

fn painted(world: &World, object: &ObjectView<'_>, mut out: impl FnMut(Rect, ArtId)) {
    CMDS.with_borrow_mut(|cmds| {
        cmds.clear();
        world.paint_status(std::slice::from_ref(object), cmds);
        for cmd in cmds.iter() {
            if let WorldOp::Image { rect, art } = cmd.op {
                out(rect, art);
            }
        }
    });
}

fn view<'v>(
    class: Option<HealthClass>,
    state: u32,
    values: &'v [Option<Amount>],
    slots: &'v [Slot],
) -> ObjectView<'v> {
    ObjectView {
        id: 0,
        x: 0,
        y: 0,
        type_id: 0,
        category: class.map_or(0, class_bit),
        relation: 0,
        state,
        values,
        slots,
    }
}

fn placed(anchor: (f32, f32), rect: Rect) -> (f32, f32) {
    (anchor.0 + rect.x as f32, anchor.1 + rect.y as f32)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HealthDraw {
    pub(crate) border: bool,
    pub(crate) frame: usize,
    pub(crate) point: (f32, f32),
}

pub(crate) fn bar(
    class: HealthClass,
    background: bool,
    health: Option<(HealthBand, i32, i32)>,
    anchor: (f32, f32),
    mut out: impl FnMut(HealthDraw),
) {
    let mut values = [None; 4];
    if let Some((band, full, count)) = health {
        values[usize::from(HEALTH.0)] = Some(Amount {
            value: full,
            max: count,
        });
        values[usize::from(band_source(band).0)] = Some(Amount { value: 1, max: 1 });
    }
    let object = view(
        Some(class),
        if background { BACKGROUND } else { 0 },
        &values,
        &[],
    );

    painted(&BUILT_IN.bars, &object, |rect, art| {
        out(HealthDraw {
            border: art.0 & BORDER_ART != 0,
            frame: (art.0 & !BORDER_ART) as usize,
            point: placed(anchor, rect),
        })
    });
}

pub(crate) fn scale_pips(
    class: HealthClass,
    pips: impl IntoIterator<Item = ScalePipDraw>,
    anchor: (f32, f32),
    mut out: impl FnMut(usize, (f32, f32)),
) {
    let mut pips = pips.into_iter();
    let Some(first) = pips.next() else {
        return;
    };
    SLOTS.with_borrow_mut(|slots| {
        slots.clear();
        slots.extend(std::iter::once(first).chain(pips).map(|pip| Slot {
            index: u16::try_from(pip.slot).unwrap_or(u16::MAX),
            code: u16::try_from(pip.frame).unwrap_or(u16::MAX),
            lift: pip.lift,
        }));
        let object = view(Some(class), SCALE, &[], slots);
        painted(&BUILT_IN.scale, &object, |rect, art| {
            out(art.0 as usize, placed(anchor, rect))
        });
    });
}

pub(crate) fn mark(
    mark: Mark,
    class: Option<HealthClass>,
    frame: usize,
) -> Option<(usize, [i32; 2])> {
    let slot = [Slot {
        index: 0,
        code: u16::try_from(frame).unwrap_or(u16::MAX),
        lift: 0,
    }];
    let object = view(class, mark_bit(mark), &[], &slot);
    let mut first = None;
    painted(&BUILT_IN.marks[mark as usize], &object, |rect, art| {
        first.get_or_insert((art.0 as usize, [rect.x, rect.y]));
    });
    first
}

#[cfg(feature = "phobos")]
pub(crate) fn shield_pips(
    class: HealthClass,
    frames: impl IntoIterator<Item = usize>,
    anchor: (f32, f32),
    mut out: impl FnMut(usize, (f32, f32)),
) {
    SLOTS.with_borrow_mut(|slots| {
        slots.clear();
        slots.extend(frames.into_iter().enumerate().map(|(index, frame)| Slot {
            index: u16::try_from(index).unwrap_or(u16::MAX),
            code: u16::try_from(frame).unwrap_or(u16::MAX),
            lift: 0,
        }));
        if slots.is_empty() {
            return;
        }
        let object = view(Some(class), SHIELD, &[], slots);
        painted(&BUILT_IN.shields, &object, |rect, art| {
            out(art.0 as usize, placed(anchor, rect))
        });
    });
}

pub(crate) fn family(family: Mark) -> Option<[i32; 2]> {
    mark(family, None, 0).map(|(_, offset)| offset)
}

#[cfg(feature = "phobos")]
pub(crate) fn shift_instances<'a>(
    instances: impl IntoIterator<Item = &'a mut crate::render::batch::SpriteInstance>,
    offset: [i32; 2],
) {
    if offset == [0, 0] {
        return;
    }
    for instance in instances {
        instance.position[0] += offset[0] as f32;
        instance.position[1] += offset[1] as f32;
    }
}

pub(crate) fn shifted(point: (f32, f32), offset: [i32; 2]) -> (f32, f32) {
    if offset == [0, 0] {
        point
    } else {
        (point.0 + offset[0] as f32, point.1 + offset[1] as f32)
    }
}

pub(crate) fn shifted_px(point: [i32; 2], offset: [i32; 2]) -> [i32; 2] {
    [
        point[0].saturating_add(offset[0]),
        point[1].saturating_add(offset[1]),
    ]
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;

    fn bars(
        class: HealthClass,
        background: bool,
        health: Option<(HealthBand, i32, i32)>,
    ) -> Vec<HealthDraw> {
        let mut out = Vec::new();
        bar(class, background, health, (100.0, 50.0), |draw| out.push(draw));
        out
    }

    fn draw(border: bool, frame: usize, x: f32, y: f32) -> HealthDraw {
        HealthDraw {
            border,
            frame,
            point: (x, y),
        }
    }

    #[test]
    fn a_vehicle_bar_is_its_background_then_its_full_pips() {
        assert_eq!(
            bars(HealthClass::Vehicle, true, Some((HealthBand::Yellow, 3, 17))),
            [
                draw(true, 0, 101.0, 24.0),
                draw(false, 17, 85.0, 25.0),
                draw(false, 17, 87.0, 25.0),
                draw(false, 17, 89.0, 25.0),
            ]
        );
        assert_eq!(
            bars(HealthClass::Infantry, true, None),
            [draw(true, 1, 111.0, 25.0)]
        );
        assert!(bars(HealthClass::Infantry, false, None).is_empty());
    }

    #[test]
    fn a_building_bar_lights_its_full_pips_and_shows_the_rest_empty() {
        assert_eq!(
            bars(HealthClass::Building, true, Some((HealthBand::Red, 2, 4))),
            [
                draw(false, 4, 100.0, 50.0),
                draw(false, 4, 96.0, 52.0),
                draw(false, 0, 92.0, 54.0),
                draw(false, 0, 88.0, 56.0),
            ]
        );
    }

    #[test]
    fn a_scale_row_starts_at_its_class_place_and_keeps_its_lift() {
        let row = [
            ScalePipDraw { slot: 0, frame: 1, lift: 0 },
            ScalePipDraw { slot: 2, frame: 13, lift: -3 },
        ];
        let mut out = Vec::new();
        for class in [
            HealthClass::Vehicle,
            HealthClass::Infantry,
            HealthClass::Building,
        ] {
            scale_pips(class, row, (0.0, 0.0), |frame, point| {
                out.push((frame, point))
            });
        }
        assert_eq!(
            out,
            [
                (1, (-15.0, 10.0)),
                (13, (-7.0, 7.0)),
                (1, (-4.0, 10.0)),
                (13, (4.0, 7.0)),
                (1, (6.0, -1.0)),
                (13, (14.0, 0.0)),
            ]
        );
    }

    #[test]
    fn a_mark_keeps_its_frame_at_its_place() {
        for (mark, _) in MARKS {
            if mark_places(mark).len() > 1 {
                continue;
            }
            assert_eq!(super::mark(mark, None, 14), Some((14, [0, 0])));
            assert_eq!(super::mark(mark, None, 0), Some((0, [0, 0])));
            assert_eq!(super::mark(mark, None, MAX_SLOT_ARTS), None, "past the table");
        }
        assert_eq!(
            super::mark(Mark::SelfHeal, Some(HealthClass::Vehicle), 0x14),
            Some((0x14, [23, -22]))
        );
        assert_eq!(
            super::mark(Mark::SelfHeal, Some(HealthClass::Infantry), 0x0D),
            Some((0x0D, [15, -25]))
        );
        #[cfg(not(feature = "phobos"))]
        {
            assert_eq!(
                super::mark(Mark::Rank, Some(HealthClass::Infantry), 14),
                Some((14, [5, 2]))
            );
            assert_eq!(
                super::mark(Mark::Rank, Some(HealthClass::Building), 15),
                Some((15, [10, 6]))
            );
        }
        let point = (-0.0f32, 12.5f32);
        let kept = shifted(point, [0, 0]);
        assert_eq!((kept.0.to_bits(), kept.1.to_bits()), (point.0.to_bits(), point.1.to_bits()));
    }
}

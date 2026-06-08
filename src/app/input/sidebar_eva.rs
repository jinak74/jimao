use crate::sim::intern::InternedId;
use crate::sim::production::{BuildQueueState, ProductionCategory, QueueItemView};
use crate::ui::sidebar::cameo_order::CameoRequestState;

pub(crate) const EVA_BUILDING: &str = "EVA_Building";
pub(crate) const EVA_TRAINING: &str = "EVA_Training";
pub(crate) const EVA_ON_HOLD: &str = "EVA_OnHold";
pub(crate) const EVA_CANCELED: &str = "EVA_Canceled";
pub(crate) const EVA_UNABLE_TO_COMPLY: &str = "EVA_UnableToComply";

pub(crate) const EVA_SELECT_TARGET: &str = "EVA_SelectTarget";
pub(crate) const EVA_NEW_CONSTRUCTION_OPTIONS: &str = "EVA_NewConstructionOptions";
pub(crate) const EVA_CANNOT_DEPLOY_HERE: &str = "EVA_CannotDeployHere";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CameoPress {
    Left,
    Right { shift: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CameoOrder {

    Produce,

    Suspend,

    Abandon { all: bool },

    Place,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct CameoClick {

    pub clear_building_placement: bool,

    pub sound: bool,
    pub eva: Option<&'static str>,
    pub order: Option<CameoOrder>,

    pub then_abandon: Option<bool>,
}

#[cfg(test)]
pub(crate) fn cameo_click(
    queue: &[QueueItemView],
    category: ProductionCategory,
    type_id: Option<InternedId>,
    own: Option<BuildQueueState>,
    request: Option<CameoRequestState>,
    press: CameoPress,
    at_build_limit: bool,
) -> CameoClick {
    cameo_click_with_queue(
        queue,
        category,
        type_id,
        own,
        request,
        press,
        at_build_limit,
        false,
    )
}

pub(crate) fn cameo_click_with_queue(
    queue: &[QueueItemView],
    category: ProductionCategory,
    type_id: Option<InternedId>,
    own: Option<BuildQueueState>,
    request: Option<CameoRequestState>,
    press: CameoPress,
    at_build_limit: bool,
    building_production_queue: bool,
) -> CameoClick {
    let in_category = || queue.iter().filter(|item| item.queue_category == category);
    let click = |eva: Option<&'static str>, order: CameoOrder| CameoClick {
        clear_building_placement: false,
        sound: true,
        eva,
        order: Some(order),
        then_abandon: None,
    };
    let mut result = match (press, own) {
        (CameoPress::Right { .. }, Some(BuildQueueState::Building)) => {
            click(Some(EVA_ON_HOLD), CameoOrder::Suspend)
        }
        (CameoPress::Right { shift }, Some(_)) => {
            click(Some(EVA_CANCELED), CameoOrder::Abandon { all: shift })
        }
        (CameoPress::Right { shift }, None) => {
            let queued = in_category()
                .any(|item| item.state == BuildQueueState::Queued && Some(item.type_id) == type_id);
            if request == Some(CameoRequestState::Started) {
                CameoClick {
                    then_abandon: queued.then_some(shift),
                    ..click(Some(EVA_ON_HOLD), CameoOrder::Suspend)
                }
            } else if queued {
                click(None, CameoOrder::Abandon { all: shift })
            } else {
                CameoClick::default()
            }
        }
        (CameoPress::Left, Some(BuildQueueState::Done)) => click(None, CameoOrder::Place),
        (CameoPress::Left, Some(BuildQueueState::Paused)) => {
            click(Some(start_line_for(category)), CameoOrder::Produce)
        }
        (CameoPress::Left, _) => {
            let busy = in_category().next().is_some();
            if busy && is_structure_strip(category) && !building_production_queue {
                CameoClick {
                    sound: false,
                    eva: Some(EVA_UNABLE_TO_COMPLY),
                    ..CameoClick::default()
                }
            } else if at_build_limit {
                CameoClick::default()
            } else {
                click(
                    (!busy).then(|| start_line_for(category)),
                    CameoOrder::Produce,
                )
            }
        }
    };
    result.clear_building_placement = matches!(press, CameoPress::Right { .. }) && own.is_some();
    result
}

pub(crate) fn shift_right_cancels_running(click: CameoClick, press: CameoPress) -> CameoClick {
    if press == (CameoPress::Right { shift: true }) && click.order == Some(CameoOrder::Suspend) {
        CameoClick {
            eva: Some(EVA_CANCELED),
            order: Some(CameoOrder::Abandon { all: true }),
            then_abandon: None,
            ..click
        }
    } else {
        click
    }
}

pub(crate) fn front_of_queue(
    queue: &[QueueItemView],
    category: ProductionCategory,
    type_id: InternedId,
    copies: u32,
    max_queued: i32,
) -> Option<(Vec<InternedId>, u32)> {
    let waiting: Vec<InternedId> = queue
        .iter()
        .filter(|item| item.queue_category == category && item.state == BuildQueueState::Queued)
        .map(|item| item.type_id)
        .collect();
    let ahead = waiting
        .iter()
        .take_while(|&&queued| queued == type_id)
        .count();
    let jumped = waiting[ahead..].to_vec();
    let room = u32::try_from(i64::from(max_queued) - waiting.len() as i64).unwrap_or(0);
    let copies = copies.max(1).min(room);
    (!jumped.is_empty() && copies > 0).then_some((jumped, copies))
}

pub(crate) fn is_structure_strip(category: ProductionCategory) -> bool {
    matches!(
        category,
        ProductionCategory::Building | ProductionCategory::Defense
    )
}

pub(crate) fn cancel_names_clicked_type(order: Option<CameoOrder>) -> bool {
    matches!(order, Some(CameoOrder::Abandon { all: false }))
}

#[cfg(test)]
pub(crate) fn shift_queue_repeat(
    category: ProductionCategory,
    own: Option<BuildQueueState>,
    shift: bool,
    count: u32,
) -> u32 {
    shift_queue_repeat_with_queue(category, own, shift, count, false)
}

pub(crate) fn shift_queue_repeat_with_queue(
    category: ProductionCategory,
    own: Option<BuildQueueState>,
    shift: bool,
    count: u32,
    building_production_queue: bool,
) -> u32 {
    let appends_a_copy = !matches!(own, Some(BuildQueueState::Paused | BuildQueueState::Done))
        && (building_production_queue || !is_structure_strip(category));
    if shift && appends_a_copy {
        count.max(1)
    } else {
        1
    }
}

pub(crate) const ARES_SHIFT_PRODUCE_COPIES: u32 = 5;

pub(crate) fn produce_copies(
    category: ProductionCategory,
    own: Option<BuildQueueState>,
    shift: bool,
    jim_shift_queue: bool,
    jim_count: u32,
    building_production_queue: bool,
    ares: bool,
) -> u32 {
    let (shift_repeats, count) = if ares {
        (
            shift,
            if jim_shift_queue {
                jim_count
            } else {
                ARES_SHIFT_PRODUCE_COPIES
            },
        )
    } else {
        (shift && jim_shift_queue, jim_count)
    };
    shift_queue_repeat_with_queue(
        category,
        own,
        shift_repeats,
        count,
        building_production_queue,
    )
}

pub(crate) fn start_line_for(category: ProductionCategory) -> &'static str {
    if category == ProductionCategory::Infantry {
        EVA_TRAINING
    } else {
        EVA_BUILDING
    }
}

#[cfg(all(test, tests_app_input_d_z))]
mod tests {
    use super::*;
    use crate::sim::intern::StringInterner;

    #[test]
    fn a_right_press_holds_a_requested_infantry_head_without_a_factory_link() {
        let mut interner = StringInterner::new();
        let e2 = interner.intern("E2");
        let first = cameo_click(
            &[],
            ProductionCategory::Infantry,
            Some(e2),
            None,
            None,
            CameoPress::Left,
            false,
        );
        assert_eq!(first.order, Some(CameoOrder::Produce));

        for shift in [false, true] {
            let right = cameo_click(
                &[],
                ProductionCategory::Infantry,
                Some(e2),
                None,
                Some(CameoRequestState::Started),
                CameoPress::Right { shift },
                false,
            );
            assert_eq!(
                right.order,
                Some(CameoOrder::Suspend),
                "a pending E2 must hold on arrival even before Factory linkage"
            );
            assert!(right.sound);
            assert_eq!(right.eva, Some(EVA_ON_HOLD));
            assert!(!right.clear_building_placement);
            assert_eq!(right.then_abandon, None);
        }

        let dog = interner.intern("DOG");
        let item = |type_id, state| QueueItemView {
            type_id,
            display_name: String::new(),
            queue_category: ProductionCategory::Infantry,
            state,
            progress: 0,
        };
        let queue = [
            item(dog, BuildQueueState::Building),
            item(e2, BuildQueueState::Queued),
        ];
        for shift in [false, true] {
            let right = cameo_click(
                &queue,
                ProductionCategory::Infantry,
                Some(e2),
                None,
                Some(CameoRequestState::Started),
                CameoPress::Right { shift },
                false,
            );
            assert_eq!(right.order, Some(CameoOrder::Suspend));
            assert_eq!(right.then_abandon, Some(shift));
        }
    }

    #[test]
    fn shift_queues_without_the_option_only_when_ares_plays() {
        for ares in [false, true] {
            let copies =
                |category, own, shift| produce_copies(category, own, shift, false, 8, false, ares);
            let expected = if ares { 5 } else { 1 };
            assert_eq!(copies(ProductionCategory::Infantry, None, true), expected);
            assert_eq!(copies(ProductionCategory::Infantry, None, false), 1);

            assert_eq!(
                copies(
                    ProductionCategory::Vehicle,
                    Some(BuildQueueState::Paused),
                    true
                ),
                1
            );
            assert_eq!(copies(ProductionCategory::Building, None, true), 1);

            assert_eq!(
                produce_copies(
                    ProductionCategory::Vehicle,
                    None,
                    true,
                    true,
                    8,
                    false,
                    ares
                ),
                8
            );
        }
    }

    #[test]
    fn shift_repeats_only_where_the_native_click_appends_a_copy() {

        let n = 5;

        for category in [
            ProductionCategory::Infantry,
            ProductionCategory::Vehicle,
            ProductionCategory::Aircraft,
        ] {
            assert_eq!(
                shift_queue_repeat(category, None, true, n),
                n,
                "{category:?}"
            );

            assert_eq!(
                shift_queue_repeat(category, None, false, n),
                1,
                "{category:?}"
            );
        }

        for category in [ProductionCategory::Building, ProductionCategory::Defense] {
            assert_eq!(
                shift_queue_repeat(category, None, true, n),
                1,
                "{category:?}"
            );
        }

        for own in [BuildQueueState::Paused, BuildQueueState::Done] {
            assert_eq!(
                shift_queue_repeat(ProductionCategory::Vehicle, Some(own), true, n),
                1,
                "{own:?}"
            );
        }

        assert_eq!(
            shift_queue_repeat(
                ProductionCategory::Vehicle,
                Some(BuildQueueState::Building),
                true,
                n
            ),
            n
        );

        assert_eq!(
            shift_queue_repeat(ProductionCategory::Infantry, None, true, 0),
            1
        );
    }

    #[test]
    fn building_queue_switch_admits_a_busy_structure_press() {
        use crate::sim::production::{BuildQueueState, QueueItemView};
        let mut interner = StringInterner::new();
        let running = interner.intern("GAPOWR");
        let clicked = interner.intern("GAPILL");
        let queue = [QueueItemView {
            type_id: running,
            display_name: "GAPOWR".to_owned(),
            queue_category: ProductionCategory::Building,
            state: BuildQueueState::Building,
            progress: 10,
        }];
        let refused = cameo_click(
            &queue,
            ProductionCategory::Building,
            Some(clicked),
            None,
            None,
            CameoPress::Left,
            false,
        );
        assert_eq!(refused.order, None);
        assert_eq!(refused.eva, Some(EVA_UNABLE_TO_COMPLY));
        assert!(!refused.sound);

        let queued = cameo_click_with_queue(
            &queue,
            ProductionCategory::Building,
            Some(clicked),
            None,
            None,
            CameoPress::Left,
            false,
            true,
        );
        assert_eq!(queued.order, Some(CameoOrder::Produce));
        assert_eq!(queued.eva, None);
        assert!(queued.sound);

        assert_eq!(
            shift_queue_repeat_with_queue(ProductionCategory::Building, None, true, 5, true),
            5
        );
        assert_eq!(
            shift_queue_repeat_with_queue(ProductionCategory::Building, None, true, 5, false),
            1
        );
    }

    #[test]
    fn shift_right_on_a_running_build_abandons_every_copy() {
        let running = cameo_click(
            &[],
            ProductionCategory::Infantry,
            None,
            Some(BuildQueueState::Building),
            None,
            CameoPress::Right { shift: true },
            false,
        );
        assert_eq!(running.order, Some(CameoOrder::Suspend), "native holds");
        let jim = shift_right_cancels_running(running, CameoPress::Right { shift: true });
        assert_eq!(jim.order, Some(CameoOrder::Abandon { all: true }));
        assert_eq!(jim.eva, Some(EVA_CANCELED));
        assert!(jim.sound && jim.clear_building_placement);

        let plain = CameoPress::Right { shift: false };
        assert_eq!(shift_right_cancels_running(running, plain), running);
    }

    #[test]
    fn alt_click_jumps_the_waiting_builds_of_other_types() {
        let mut interner = StringInterner::new();
        let (gi, dog, eng) = (
            interner.intern("E1"),
            interner.intern("ADOG"),
            interner.intern("ENGINEER"),
        );
        let item = |type_id, state| QueueItemView {
            type_id,
            display_name: String::new(),
            queue_category: ProductionCategory::Infantry,
            state,
            progress: 0,
        };
        let queue = [
            item(dog, BuildQueueState::Building),
            item(gi, BuildQueueState::Queued),
            item(eng, BuildQueueState::Queued),
            item(gi, BuildQueueState::Queued),
        ];
        let infantry = ProductionCategory::Infantry;

        assert_eq!(
            front_of_queue(&queue, infantry, gi, 1, 5),
            Some((vec![eng, gi], 1))
        );
        assert_eq!(
            front_of_queue(&queue, infantry, eng, 5, 5),
            Some((vec![gi, eng, gi], 2)),
            "Shift's copies are cut to the free places"
        );
        assert_eq!(
            front_of_queue(&queue, infantry, eng, 1, 3),
            None,
            "full queue"
        );
        assert_eq!(
            front_of_queue(&queue[..2], infantry, gi, 1, 5),
            None,
            "nothing to jump"
        );
    }
}

use std::cell::RefCell;
use std::collections::VecDeque;

use crate::rules::locomotor_type::{MovementZone, SpeedType};
use crate::sim::combat::TargetKind;
use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SuppliedPath {

    Found(Vec<u8>),

    FoundUnchanged,

    Failed,

    CoreNull,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FreshCallRecord {
    CanEnter {
        cell: (i16, i16),
        direction: i32,
        height: i32,
        code: u8,
    },
    FindPath {
        cell: (i32, i32),
        urgency: u8,
    },
    Scatter {
        cell: (i16, i16),
        no_kidding: bool,
        deck: bool,
    },
    Override {
        target: TargetKind,
    },
    UncloakContacts {
        cell: (i16, i16),
    },

    NearbyCell {
        seed: (i32, i32),
        speed_type: SpeedType,
        zone: Option<u32>,
        movement_zone: MovementZone,
        bridge_aware_zone: bool,
        footprint: NearbyFootprint,
        allow_bridge_cells: bool,
        check_height: bool,
        check_occupancy: bool,
        target_cell: Option<(i32, i32)>,
        reject_any_overlay: bool,
    },
}

#[derive(Default)]
struct Seam {
    codes: VecDeque<u8>,
    paths: VecDeque<SuppliedPath>,

    nearby: Option<VecDeque<Option<(u16, u16)>>>,
    records: Vec<FreshCallRecord>,
    core_null: bool,
    live_effects: bool,
    live_can_enter: bool,
    live_paths: bool,
}

thread_local! {
    static SEAM: RefCell<Option<Seam>> = const { RefCell::new(None) };
}

pub(crate) fn install(codes: Vec<u8>, paths: Vec<SuppliedPath>) {
    SEAM.with(|seam| {
        *seam.borrow_mut() = Some(Seam {
            codes: codes.into(),
            paths: paths.into(),
            nearby: None,
            records: Vec::new(),
            core_null: false,
            live_effects: false,
            live_can_enter: false,
            live_paths: false,
        })
    });
}

pub(crate) fn install_with_live_effects(codes: Vec<u8>, paths: Vec<SuppliedPath>) {
    install(codes, paths);
    SEAM.with(|seam| seam.borrow_mut().as_mut().unwrap().live_effects = true);
}

pub(crate) fn install_path_only(paths: Vec<SuppliedPath>) {
    install(Vec::new(), paths);
    SEAM.with(|seam| {
        let mut seam = seam.borrow_mut();
        let seam = seam.as_mut().unwrap();
        seam.live_can_enter = true;
        seam.live_effects = true;
    });
}

pub(crate) fn install_nearby_only(answers: Vec<Option<(u16, u16)>>) {
    install_path_only(Vec::new());
    SEAM.with(|seam| {
        let mut seam = seam.borrow_mut();
        let seam = seam.as_mut().unwrap();
        seam.nearby = Some(answers.into());
        seam.live_paths = true;
    });
}

pub(crate) fn finish() -> (Vec<FreshCallRecord>, usize) {
    SEAM.with(|seam| {
        seam.borrow_mut().take().map_or((Vec::new(), 0), |seam| {
            (
                seam.records,
                seam.codes.len()
                    + seam.paths.len()
                    + seam.nearby.as_ref().map_or(0, VecDeque::len)
                    + usize::from(seam.core_null),
            )
        })
    })
}

pub(crate) fn arm_core_null() {
    SEAM.with(|seam| {
        if let Some(seam) = seam.borrow_mut().as_mut() {
            seam.core_null = true;
        }
    });
}

pub(crate) fn take_core_null() -> bool {
    SEAM.with(|seam| {
        seam.borrow_mut()
            .as_mut()
            .is_some_and(|seam| std::mem::take(&mut seam.core_null))
    })
}

pub(crate) fn supplied_can_enter(cell: (i16, i16), direction: i32, height: i32) -> Option<u8> {
    SEAM.with(|seam| {
        let mut seam = seam.borrow_mut();
        let seam = seam.as_mut()?;
        if seam.live_can_enter {
            return None;
        }
        let code = seam.codes.pop_front().expect("unsupplied Can_Enter_Cell");
        seam.records.push(FreshCallRecord::CanEnter {
            cell,
            direction,
            height,
            code,
        });
        Some(code)
    })
}

pub(crate) fn supplied_nearby_cell(
    seed: (i32, i32),
    args: NearbyArgs,
) -> Option<Option<(u16, u16)>> {
    SEAM.with(|seam| {
        let mut seam = seam.borrow_mut();
        let seam = seam.as_mut()?;
        let answer = seam
            .nearby
            .as_mut()?
            .pop_front()
            .expect("unsupplied Find_Nearby_Passable_Cell");
        seam.records.push(FreshCallRecord::NearbyCell {
            seed,
            speed_type: args.passability.speed_type,
            zone: args.passability.required_zone_id,
            movement_zone: args.passability.movement_zone,
            bridge_aware_zone: args.passability.bridge_aware_zone,
            footprint: args.footprint,
            allow_bridge_cells: args.allow_bridge_cells,
            check_height: args.check_height,
            check_occupancy: args.check_occupancy,
            target_cell: args.target_cell,
            reject_any_overlay: args.options.reject_any_overlay,
        });
        Some(answer)
    })
}

pub(crate) fn supplied_path(cell: (i32, i32), urgency: u8) -> Option<SuppliedPath> {
    SEAM.with(|seam| {
        let mut seam = seam.borrow_mut();
        let seam = seam.as_mut().filter(|seam| !seam.live_paths)?;
        let path = seam.paths.pop_front().expect("unsupplied Find_Path");
        seam.records
            .push(FreshCallRecord::FindPath { cell, urgency });
        Some(path)
    })
}

pub(crate) fn observe_live(call: FreshCallRecord) {
    SEAM.with(|seam| {
        if let Some(seam) = seam.borrow_mut().as_mut()
            && seam.live_effects
        {
            seam.records.push(call);
        }
    });
}

pub(crate) fn substitute(call: FreshCallRecord) -> bool {
    SEAM.with(|seam| {
        seam.borrow_mut().as_mut().is_some_and(|seam| {
            seam.records.push(call);
            !seam.live_effects
        })
    })
}

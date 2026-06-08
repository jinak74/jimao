#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FreshStage {
    First,
    Second,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FreshRetry {
    pub allow_retry: bool,
    pub force_single_direction: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FreshRejectedTail {

    FirstRetireSelector,

    SecondClearTrack,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FreshDispatch {

    Accept,

    OwnerNotAlive,

    UncloakContacts { retry: Option<FreshRetry> },

    BlockedDelay,

    Gate { tail: FreshRejectedTail },

    WallOrObject { retry: Option<FreshRetry> },

    ScatterOrStop {
        retry: Option<FreshRetry>,
        tail: FreshRejectedTail,
    },

    FirstOtherBlocked { retry: Option<FreshRetry> },

    SecondRetryOrStop { retry: Option<FreshRetry> },

    Retry(FreshRetry),

    ClearSecondThenRetry(FreshRetry),
}

pub(super) const fn coerce_entry_code(
    code: u8,
    is_train: bool,
    is_crusher: bool,
    overlay_index: i32,
) -> Option<u8> {
    if code > 7 {
        return None;
    }
    if (is_train && code < 7) || (matches!(code, 4 | 5) && is_crusher && overlay_index == 0) {
        Some(0)
    } else {
        Some(code)
    }
}

pub(super) const fn dispatch_entry(
    stage: FreshStage,
    effective_code: u8,
    allow_retry: bool,
    owner_alive: bool,
) -> Option<FreshDispatch> {
    if effective_code > 7 {
        return None;
    }
    if matches!(stage, FreshStage::Second) && !owner_alive {
        return Some(FreshDispatch::OwnerNotAlive);
    }
    let retry = if allow_retry {
        Some(FreshRetry {
            allow_retry: false,
            force_single_direction: false,
        })
    } else {
        None
    };
    let single = FreshRetry {
        allow_retry,
        force_single_direction: true,
    };
    let tail = match stage {
        FreshStage::First => FreshRejectedTail::FirstRetireSelector,
        FreshStage::Second => FreshRejectedTail::SecondClearTrack,
    };
    Some(match (stage, effective_code) {
        (_, 0) => FreshDispatch::Accept,

        (_, 1) => FreshDispatch::UncloakContacts { retry },
        (FreshStage::First, 2) => FreshDispatch::BlockedDelay,

        (FreshStage::Second, 2) => FreshDispatch::Retry(single),
        (_, 3) => FreshDispatch::Gate { tail },
        (FreshStage::First, 4 | 5) => FreshDispatch::WallOrObject { retry },

        (FreshStage::Second, 4 | 5) => FreshDispatch::ClearSecondThenRetry(single),
        (_, 6) => FreshDispatch::ScatterOrStop { retry, tail },
        (FreshStage::First, 7) => FreshDispatch::FirstOtherBlocked { retry },
        (FreshStage::Second, 7) => FreshDispatch::SecondRetryOrStop { retry },
        _ => return None,
    })
}

pub(super) const fn normalize_second_direction(
    first: i32,
    second: i32,
    force_single_direction: bool,
) -> i32 {
    if second == 8 || second == -1 || force_single_direction {
        first
    } else {
        second
    }
}

#[cfg(all(test, tests_sim_movement))]
#[path = "track_fresh_dispatch_tests.rs"]
mod tests;

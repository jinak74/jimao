use super::*;
use serde_json::Value;

fn input_flag(input: &Value, field: &str, default: bool) -> bool {
    input[field].as_bool().unwrap_or(default)
}

fn native_boundary(stage: FreshStage, dispatch: FreshDispatch) -> &'static str {
    match dispatch {
        FreshDispatch::Accept => match stage {
            FreshStage::First => "accepted_before_terrain",
            FreshStage::Second => "before_two_node_shift",
        },
        FreshDispatch::OwnerNotAlive => "owner_not_alive",
        FreshDispatch::UncloakContacts { .. } => "redraw_response",
        FreshDispatch::BlockedDelay => "code2_blocked_delay_response",
        FreshDispatch::Gate { .. } => "gate_response",
        FreshDispatch::WallOrObject { .. } => "wall_override_response",
        FreshDispatch::ScatterOrStop { .. } => "scatter_response",
        FreshDispatch::FirstOtherBlocked { .. } => "other_blocked_response",
        FreshDispatch::SecondRetryOrStop { .. } => "code7_retry_or_stop",
        FreshDispatch::Retry(_) => "recursive_process_movement",
        FreshDispatch::ClearSecondThenRetry(_) => "clear_track_then_retry_or_stop",
    }
}

#[test]
fn retry_flags_preserve_stage_and_required_preceding_effects() {

    for allow_retry in [false, true] {
        let single = FreshRetry {
            allow_retry,
            force_single_direction: true,
        };
        assert_eq!(
            dispatch_entry(FreshStage::Second, 2, allow_retry, true),
            Some(FreshDispatch::Retry(single))
        );
        for code in [4, 5] {
            assert_eq!(
                dispatch_entry(FreshStage::Second, code, allow_retry, true),
                Some(FreshDispatch::ClearSecondThenRetry(single))
            );
        }
        let retry = allow_retry.then_some(FreshRetry {
            allow_retry: false,
            force_single_direction: false,
        });
        for stage in [FreshStage::First, FreshStage::Second] {
            assert_eq!(
                dispatch_entry(stage, 1, allow_retry, true),
                Some(FreshDispatch::UncloakContacts { retry })
            );
        }
        assert_eq!(
            dispatch_entry(FreshStage::First, 7, allow_retry, true),
            Some(FreshDispatch::FirstOtherBlocked { retry })
        );
        assert_eq!(
            dispatch_entry(FreshStage::Second, 7, allow_retry, true),
            Some(FreshDispatch::SecondRetryOrStop { retry })
        );
    }
    assert_eq!(
        dispatch_entry(FreshStage::First, 0, true, false),
        Some(FreshDispatch::Accept),
        "the first response boundary has no post-query alive gate"
    );
    assert_eq!(coerce_entry_code(8, true, true, 0), None);
    assert_eq!(dispatch_entry(FreshStage::First, 8, true, true), None);
}

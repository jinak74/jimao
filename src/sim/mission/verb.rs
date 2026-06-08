use super::{MissionCom, MissionId};

const GUARD: MissionId = MissionId::from_raw(5);
const SELLING: MissionId = MissionId::from_raw(19);
const DELIBERATE: MissionId = MissionId::from_raw(28);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum QueueContinuation {
    OuterGuardBlocked,
    Continue,
}

pub(super) fn assign_base(state: &mut MissionCom, requested: MissionId, now: u32) {
    if state.current() == DELIBERATE && requested == GUARD {
        return;
    }
    state.assign_transition(requested, now);
}

pub(super) fn queue_base(state: &mut MissionCom, requested: MissionId) -> QueueContinuation {
    let current = state.current();
    if (current == DELIBERATE && requested == GUARD) || current == SELLING {
        return QueueContinuation::OuterGuardBlocked;
    }
    if requested != MissionId::NONE
        && !(current == requested
            && (state.queued() == requested || state.queued() == MissionId::NONE))
    {
        state.write_queue_and_clear_b8(requested);
    }
    QueueContinuation::Continue
}

pub(super) fn commence_base(state: &mut MissionCom, now: u32) -> bool {
    if !commences(state) {
        return false;
    }
    state.promote_queue(now);
    true
}

pub(super) fn commences(state: &MissionCom) -> bool {
    state.queued() != MissionId::NONE
}

pub(super) fn override_base(state: &mut MissionCom, requested: MissionId) {
    let current = state.current();
    if (current == DELIBERATE && requested == GUARD) || current == SELLING {
        return;
    }
    state.override_transition(requested);
}

pub(super) fn restore_base(state: &mut MissionCom) -> bool {
    if state.suspended() == MissionId::NONE {
        return false;
    }
    state.restore_transition();
    true
}

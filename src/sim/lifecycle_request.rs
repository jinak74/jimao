#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UninitReason {

    Crush,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LifecycleRequest {

    Uninit {
        stable_id: u64,
        reason: UninitReason,
    },
}

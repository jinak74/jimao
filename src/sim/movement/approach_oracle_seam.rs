use std::cell::RefCell;

thread_local! {
    static APPROACH_RETURNS: RefCell<Vec<i32>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn install_approach_returns(returns: &[i32]) {
    APPROACH_RETURNS.with(|answers| {
        *answers.borrow_mut() = returns.to_vec();
    });
}

pub(crate) fn finish_approach_returns() -> usize {
    APPROACH_RETURNS.with(|answers| std::mem::take(&mut *answers.borrow_mut()).len())
}

pub(crate) fn take_approach_return() -> Option<i32> {
    APPROACH_RETURNS.with(|answers| {
        let mut answers = answers.borrow_mut();
        (!answers.is_empty()).then(|| answers.remove(0))
    })
}

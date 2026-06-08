#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FrameChannel<T> {
    facts: Vec<T>,
}

impl<T> Default for FrameChannel<T> {
    fn default() -> Self {
        Self { facts: Vec::new() }
    }
}

impl<T> FrameChannel<T> {

    pub(crate) fn emit(&mut self, fact: T) {
        self.facts.push(fact);
    }

    pub(crate) fn emit_all(&mut self, facts: impl IntoIterator<Item = T>) {
        self.facts.extend(facts);
    }

    pub(crate) fn emit_and_finish(&mut self, fact: T) -> &mut T {
        self.facts.push(fact);
        self.facts.last_mut().expect("a fact was just emitted")
    }

    pub(crate) fn as_slice(&self) -> &[T] {
        &self.facts
    }

    pub(super) fn take(&mut self) -> Vec<T> {
        std::mem::take(&mut self.facts)
    }

    pub(super) fn discard(&mut self) {
        self.facts.clear();
    }

    pub(super) fn consume(&mut self, mut consumed: impl FnMut(&T) -> bool) {
        self.facts.retain(|fact| !consumed(fact));
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn clear_for_test(&mut self) {
        self.facts.clear();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn take_for_test(&mut self) -> Vec<T> {
        std::mem::take(&mut self.facts)
    }
}

impl<T> std::ops::Deref for FrameChannel<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        &self.facts
    }
}

impl<'a, T> IntoIterator for &'a FrameChannel<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.facts.iter()
    }
}

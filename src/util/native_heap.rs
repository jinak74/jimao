#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct NativeHeap<T> {
    slots: Vec<T>,

    size: usize,
}

impl<T> NativeHeap<T> {

    pub(crate) const fn new(size: usize) -> Self {
        Self {
            slots: Vec::new(),
            size,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn from_native_slots(slots: Vec<T>, size: usize) -> Self {
        Self { slots, size }
    }

    pub(crate) fn size(&self) -> usize {
        self.size
    }

    pub(crate) fn len(&self) -> usize {
        self.slots.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub(crate) fn as_slice(&self) -> &[T] {
        &self.slots
    }

    pub(crate) fn first(&self) -> Option<&T> {
        self.slots.first()
    }

    pub(crate) fn clear(&mut self) {
        self.slots.clear();
    }

    pub(crate) fn reset(&mut self, size: usize) {
        self.slots.clear();
        self.size = size;
    }
}

impl<T: Copy> NativeHeap<T> {

    pub(crate) fn push(&mut self, item: T, less: impl Fn(&T, &T) -> bool) -> bool {
        if self.slots.len() + 1 >= self.size {
            return false;
        }
        let mut position = self.slots.len();
        self.slots.push(item);
        while position != 0 {
            let parent = (position - 1) / 2;
            if !less(&item, &self.slots[parent]) {
                break;
            }
            self.slots[position] = self.slots[parent];
            position = parent;
        }
        self.slots[position] = item;
        true
    }

    pub(crate) fn pop(&mut self, less: impl Fn(&T, &T) -> bool) -> Option<T> {
        let first = *self.slots.first()?;
        let last = self.slots.pop().expect("nonempty heap");
        if !self.slots.is_empty() {
            self.slots[0] = last;
            self.sift_down(&less);
        }
        Some(first)
    }

    pub(crate) fn replace_first(&mut self, item: T, less: impl Fn(&T, &T) -> bool) -> T {
        let first = std::mem::replace(&mut self.slots[0], item);
        self.sift_down(&less);
        first
    }

    fn sift_down(&mut self, less: &impl Fn(&T, &T) -> bool) {
        let Some(&item) = self.slots.first() else {
            return;
        };
        let len = self.slots.len();
        let mut position = 0;
        loop {
            let left = position * 2 + 1;
            if left >= len {
                break;
            }
            let right = (left + 1).min(len - 1);
            let child = std::hint::select_unpredictable(
                less(&self.slots[right], &self.slots[left]),
                right,
                left,
            );
            if !less(&self.slots[child], &item) {
                break;
            }
            self.slots[position] = self.slots[child];
            position = child;
        }
        self.slots[position] = item;
    }
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::NativeHeap;

    fn less(a: &(u32, u32), b: &(u32, u32)) -> bool {
        a.0 < b.0
    }

    #[test]
    fn equal_costs_keep_the_native_array_order() {
        let mut heap = NativeHeap::new(usize::MAX);
        for (arrival, cost) in [5, 3, 3, 7, 3, 1, 3].into_iter().enumerate() {
            heap.push((cost, arrival as u32), less);
        }
        let mut order = Vec::new();
        while let Some(item) = heap.pop(less) {
            order.push(item);
        }

        assert_eq!(
            order,
            [(1, 5), (3, 6), (3, 2), (3, 4), (3, 1), (5, 0), (7, 3)]
        );
    }

    #[test]
    fn replace_first_returns_the_root_and_sifts_the_new_item() {
        let mut heap = NativeHeap::new(usize::MAX);
        for (arrival, cost) in [2, 4, 4, 6].into_iter().enumerate() {
            heap.push((cost, arrival as u32), less);
        }
        assert_eq!(heap.replace_first((4, 9), less), (2, 0));

        assert_eq!(heap.first(), Some(&(4, 9)));
        assert_eq!(heap.replace_first((5, 8), less), (4, 9));
        assert_eq!(heap.first(), Some(&(4, 1)));
    }

    #[test]
    fn a_sift_takes_a_lone_left_child_and_the_left_of_tied_children() {
        let mut heap = NativeHeap::from_native_slots(vec![(1, 0), (3, 1), (6, 2), (4, 3)], 9);
        assert_eq!(heap.replace_first((7, 9), less), (1, 0));
        assert_eq!(heap.as_slice(), [(3, 1), (4, 3), (6, 2), (7, 9)]);
        let mut heap = NativeHeap::from_native_slots(vec![(1, 0), (5, 1), (5, 2)], 9);
        assert_eq!(heap.replace_first((7, 9), less), (1, 0));
        assert_eq!(heap.as_slice(), [(5, 1), (7, 9), (5, 2)]);
    }

    #[test]
    fn a_full_heap_drops_the_insert() {

        let mut heap = NativeHeap::new(3);
        for (arrival, cost) in [2, 4, 1].into_iter().enumerate() {
            assert_eq!(heap.push((cost, arrival as u32), less), arrival < 2);
        }
        assert_eq!(heap.pop(less), Some((2, 0)));
        assert_eq!(heap.pop(less), Some((4, 1)));
        assert_eq!(heap.pop(less), None);

        assert!(!NativeHeap::new(0).push((0, 0), less));
    }
}

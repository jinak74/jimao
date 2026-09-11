use std::cmp::Ordering;

pub fn sort_indices_by(indices: &mut [usize], mut compare: impl FnMut(usize, usize) -> Ordering) {
    sort_by(indices, |&left, &right| compare(left, right));
}

pub fn sort_by<T>(items: &mut [T], mut compare: impl FnMut(&T, &T) -> Ordering) {
    if items.len() < 2 {
        return;
    }
    // Quicksort stack stays within one frame per element in the worst case.
    let mut pending = Vec::with_capacity(items.len());
    let (mut low, mut high) = (0, items.len() - 1);
    loop {
        let count = high - low + 1;
        if count <= 8 {

            for end in (low + 1..=high).rev() {
                let mut maximum = low;
                for cursor in low + 1..=end {
                    if compare(&items[cursor], &items[maximum]) == Ordering::Greater {
                        maximum = cursor;
                    }
                }
                items.swap(maximum, end);
            }
        } else {
            items.swap(low + count / 2, low);
            let mut left = low;
            let mut right = high + 1;
            loop {
                left += 1;
                while left <= high && compare(&items[left], &items[low]) != Ordering::Greater {
                    left += 1;
                }
                right -= 1;
                while right > low && compare(&items[right], &items[low]) != Ordering::Less {
                    right -= 1;
                }
                if left > right {
                    break;
                }
                items.swap(left, right);
            }
            items.swap(low, right);
            let left_count = right - low;
            let right_count = high + 1 - left;

            if left_count < right_count {
                if right_count > 1 {
                    pending.push((left, high));
                }
                if left_count > 1 {
                    high = right - 1;
                    continue;
                }
            } else {
                if left_count > 1 {
                    pending.push((low, right - 1));
                }
                if right_count > 1 {
                    low = left;
                    continue;
                }
            }
        }
        let Some((next_low, next_high)) = pending.pop() else {
            return;
        };
        low = next_low;
        high = next_high;
    }
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

}

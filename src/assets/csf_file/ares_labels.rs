#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable
    )
)]

type Label = (String, Option<super::CsfText>);

pub(super) fn native_label_search(labels: &[Label], key: &str) -> Option<usize> {
    let mut first = 0;
    let mut count = labels.len();
    while count != 0 {
        let half = (count - 1) / 2;
        let mid = first + half;
        match key.cmp(labels[mid].0.as_str()) {
            std::cmp::Ordering::Equal => return Some(mid),
            std::cmp::Ordering::Less => count = half,
            std::cmp::Ordering::Greater => {
                first = mid + 1;
                count -= half + 1;
            }
        }
    }
    None
}

pub(super) fn sort_labels(labels: &mut [Label]) {
    let len = labels.len();
    sort(labels, len);
}

fn sort(mut labels: &mut [Label], mut ideal: usize) {
    while labels.len() > 32 {
        if ideal == 0 {
            heap_sort(labels);
            return;
        }
        let (left, right) = partition(labels);
        ideal = (ideal >> 1) + (ideal >> 2);
        let (before, rest) = labels.split_at_mut(left);
        let after = &mut rest[right - left..];
        if before.len() < after.len() {
            sort(before, ideal);
            labels = after;
        } else {
            sort(after, ideal);
            labels = before;
        }
    }

    for next in 1..labels.len() {
        let mut hole = next;
        while hole > 0 && labels[hole].0 < labels[hole - 1].0 {
            labels.swap(hole, hole - 1);
            hole -= 1;
        }
    }
}

fn median(labels: &mut [Label], first: usize, mid: usize, last: usize) {
    if labels[mid].0 < labels[first].0 {
        labels.swap(mid, first);
    }
    if labels[last].0 < labels[mid].0 {
        labels.swap(last, mid);
        if labels[mid].0 < labels[first].0 {
            labels.swap(mid, first);
        }
    }
}

fn partition(labels: &mut [Label]) -> (usize, usize) {
    let last = labels.len() - 1;
    let mid = labels.len() / 2;
    if last > 40 {
        let step = labels.len() / 8;
        median(labels, 0, step, 2 * step);
        median(labels, mid - step, mid, mid + step);
        median(labels, last - 2 * step, last - step, last);
        median(labels, step, mid, last - step);
    } else {
        median(labels, 0, mid, last);
    }
    let mut equal_first = mid;
    let mut equal_end = mid + 1;
    while equal_first > 0 && labels[equal_first - 1].0 == labels[equal_first].0 {
        equal_first -= 1;
    }
    while equal_end < labels.len() && labels[equal_end].0 == labels[equal_first].0 {
        equal_end += 1;
    }
    let mut scan_right = equal_end;
    let mut scan_left = equal_first;
    loop {
        while scan_right < labels.len() {
            if labels[equal_first].0 < labels[scan_right].0 {
                scan_right += 1;
            } else if labels[scan_right].0 < labels[equal_first].0 {
                break;
            } else {
                labels.swap(equal_end, scan_right);
                equal_end += 1;
                scan_right += 1;
            }
        }
        while scan_left > 0 {
            if labels[scan_left - 1].0 < labels[equal_first].0 {
                scan_left -= 1;
            } else if labels[equal_first].0 < labels[scan_left - 1].0 {
                break;
            } else {
                equal_first -= 1;
                labels.swap(equal_first, scan_left - 1);
                scan_left -= 1;
            }
        }
        if scan_left == 0 && scan_right == labels.len() {
            return (equal_first, equal_end);
        }
        if scan_left == 0 {
            if equal_end != scan_right {
                labels.swap(equal_first, equal_end);
            }
            equal_end += 1;
            labels.swap(equal_first, scan_right);
            equal_first += 1;
            scan_right += 1;
        } else if scan_right == labels.len() {
            scan_left -= 1;
            equal_first -= 1;
            labels.swap(scan_left, equal_first);
            equal_end -= 1;
            labels.swap(equal_first, equal_end);
        } else {
            scan_left -= 1;
            labels.swap(scan_right, scan_left);
            scan_right += 1;
        }
    }
}

fn adjust_heap(labels: &mut [Label], top: usize, value: Label) {
    let mut hole = top;
    while 2 * hole + 2 < labels.len() {
        let right = 2 * hole + 2;
        let child = if labels[right].0 < labels[right - 1].0 {
            right - 1
        } else {
            right
        };
        labels[hole] = std::mem::take(&mut labels[child]);
        hole = child;
    }
    if 2 * hole + 1 < labels.len() {
        let child = 2 * hole + 1;
        labels[hole] = std::mem::take(&mut labels[child]);
        hole = child;
    }
    while hole > top {
        let parent = (hole - 1) / 2;
        if labels[parent].0 >= value.0 {
            break;
        }
        labels[hole] = std::mem::take(&mut labels[parent]);
        hole = parent;
    }
    labels[hole] = value;
}

fn heap_sort(labels: &mut [Label]) {
    for parent in (0..labels.len() / 2).rev() {
        let value = std::mem::take(&mut labels[parent]);
        adjust_heap(labels, parent, value);
    }
    for end in (1..labels.len()).rev() {
        let value = std::mem::take(&mut labels[end]);
        labels[end] = std::mem::take(&mut labels[0]);
        adjust_heap(&mut labels[..end], 0, value);
    }
}

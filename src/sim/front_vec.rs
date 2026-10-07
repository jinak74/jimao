//! A `Vec` whose logical contents are the suffix after `head`.
//!
//! Front removal advances `head` instead of shifting the tail. The dead prefix is
//! reused by a later front insert, and compacted once it is half the buffer.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Debug, Clone)]
pub(crate) struct FrontVec<T> {
    items: Vec<T>,
    head: usize,
}

impl<T> Default for FrontVec<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            head: 0,
        }
    }
}

impl<T> FrontVec<T> {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn as_slice(&self) -> &[T] {
        let head = self.head.min(self.items.len());
        &self.items[head..]
    }

    pub(crate) fn len(&self) -> usize {
        self.items.len() - self.head.min(self.items.len())
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.head >= self.items.len()
    }

    pub(crate) fn clear(&mut self) {
        self.items.clear();
        self.head = 0;
    }

    pub(crate) fn push(&mut self, item: T) {
        if self.head >= self.items.len() {
            self.items.clear();
            self.head = 0;
        }
        self.items.push(item);
    }

    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&T) -> bool) {
        self.compact();
        self.items.retain(|item| keep(item));
    }

    pub(crate) fn remove(&mut self, logical: usize) -> Option<T> {
        if logical >= self.len() {
            return None;
        }
        Some(self.items.remove(self.head + logical))
    }

    fn compact(&mut self) {
        if self.head == 0 {
            return;
        }
        if self.head >= self.items.len() {
            self.items.clear();
            self.head = 0;
            return;
        }
        self.items.drain(..self.head);
        self.head = 0;
    }
}

impl<T: Copy> FrontVec<T> {
    pub(crate) fn push_front(&mut self, item: T) {
        if self.head > 0 && self.head <= self.items.len() {
            self.head -= 1;
            self.items[self.head] = item;
            return;
        }
        if self.head >= self.items.len() {
            self.items.clear();
            self.head = 0;
        }
        self.items.insert(0, item);
    }

    pub(crate) fn pop_front(&mut self) -> Option<T> {
        if self.head >= self.items.len() {
            self.items.clear();
            self.head = 0;
            return None;
        }
        let item = self.items[self.head];
        self.head += 1;
        if self.head * 2 >= self.items.len() {
            self.compact();
        }
        Some(item)
    }

    pub(crate) fn prepend(&mut self, front: impl IntoIterator<Item = T>) {
        let front: Vec<T> = front.into_iter().collect();
        if front.is_empty() {
            return;
        }
        if front.len() <= self.head && self.head <= self.items.len() {
            let start = self.head - front.len();
            self.items[start..self.head].copy_from_slice(&front);
            self.head = start;
            return;
        }
        self.compact();
        self.items.splice(0..0, front);
    }
}

impl<T: PartialEq> PartialEq for FrontVec<T> {
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl<T: Eq> Eq for FrontVec<T> {}

impl<T: std::hash::Hash> std::hash::Hash for FrontVec<T> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.as_slice().hash(state);
    }
}

impl<T> From<Vec<T>> for FrontVec<T> {
    fn from(items: Vec<T>) -> Self {
        Self { items, head: 0 }
    }
}

impl<T: Serialize> Serialize for FrontVec<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.as_slice().serialize(serializer)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for FrontVec<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Vec::<T>::deserialize(deserializer)?.into())
    }
}

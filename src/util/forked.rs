use std::fmt;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

#[repr(u8)]
pub enum Forked<T> {

    Inline {
        written: bool,
        base: Option<Arc<T>>,
        value: T,
    } = 0,

    Shared(Arc<T>) = 1,

    Moving = 2,
}

#[cold]
#[inline(never)]
fn moving() -> ! {
    panic!("a Forked value was used while it changed form")
}

impl<T> Forked<T> {

    #[inline]
    pub const fn new(value: T) -> Self {
        Self::Inline {
            written: false,
            base: None,
            value,
        }
    }

    pub fn share(this: &mut Self) {
        *this = match std::mem::replace(this, Self::Moving) {
            Self::Inline { value, .. } => Self::Shared(Arc::new(value)),
            shared => shared,
        };
    }

    pub fn unshare(this: &mut Self) {
        match this {
            Self::Inline { base, .. } => *base = None,
            Self::Moving => {}
            Self::Shared(_) => {
                if let Self::Shared(shared) = std::mem::replace(this, Self::Moving) {
                    match Arc::try_unwrap(shared) {
                        Ok(value) => *this = Self::new(value),
                        Err(shared) => {
                            *this = Self::Shared(shared);
                            panic!("a fork still holds a shared {}", std::any::type_name::<T>());
                        }
                    }
                }
            }
        }
    }

    #[inline]
    pub fn written(this: &Self) -> bool {
        matches!(this, Self::Inline { written: true, .. })
    }

    #[inline]
    pub fn clear_written(this: &mut Self) {
        if let Self::Inline { written, .. } = this {
            *written = false;
        }
    }

    #[cold]
    #[inline(never)]
    fn shared_ref(&self) -> &T {
        match self {
            Self::Inline { value, .. } => value,
            Self::Shared(shared) => shared,
            Self::Moving => moving(),
        }
    }
}

impl<T: Clone> Forked<T> {

    pub fn fork(this: &Self) -> Self {
        match this {
            Self::Shared(shared) => Self::Shared(Arc::clone(shared)),
            Self::Inline { .. } | Self::Moving => this.clone(),
        }
    }

    pub fn restore_from(this: &mut Self, base: &Self) {
        let same_base = match (&*this, base) {
            (
                Self::Shared(kept)
                | Self::Inline {
                    base: Some(kept), ..
                },
                Self::Shared(shared),
            ) => Arc::ptr_eq(kept, shared),
            _ => false,
        };
        if !same_base {
            *this = Self::fork(base);
        } else if let Self::Inline { .. } = this
            && let Self::Inline {
                base: Some(kept), ..
            } = std::mem::replace(this, Self::Moving)
        {
            *this = Self::Shared(kept);
        }
    }

    pub fn into_inner(self) -> T {
        match self {
            Self::Inline { value, .. } => value,
            Self::Shared(shared) => Arc::unwrap_or_clone(shared),
            Self::Moving => moving(),
        }
    }

    #[cold]
    #[inline(never)]
    fn write_shared(&mut self) -> &mut T {
        if let Self::Shared(shared) = &*self {
            let value = T::clone(shared);
            if let Self::Shared(base) = std::mem::replace(self, Self::Moving) {
                *self = Self::Inline {
                    written: true,
                    base: Some(base),
                    value,
                };
            }
        }
        match self {
            Self::Inline { written, value, .. } => {
                *written = true;
                value
            }
            Self::Shared(_) | Self::Moving => moving(),
        }
    }
}

impl<T> Deref for Forked<T> {
    type Target = T;

    #[inline(always)]
    fn deref(&self) -> &T {
        match self {
            Self::Inline { value, .. } => value,
            Self::Shared(_) | Self::Moving => self.shared_ref(),
        }
    }
}

impl<T: Clone> DerefMut for Forked<T> {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut T {
        match self {
            Self::Inline { written, value, .. } => {
                *written = true;
                value
            }
            Self::Shared(_) | Self::Moving => self.write_shared(),
        }
    }
}

impl<T> From<T> for Forked<T> {
    #[inline]
    fn from(value: T) -> Self {
        Self::new(value)
    }
}

impl<T: Default> Default for Forked<T> {
    #[inline]
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T: Clone> Clone for Forked<T> {
    #[inline]
    fn clone(&self) -> Self {
        Self::new(T::clone(self))
    }
}

impl<T: fmt::Debug> fmt::Debug for Forked<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&**self, f)
    }
}

impl<T: serde::Serialize> serde::Serialize for Forked<T> {
    #[inline]
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        T::serialize(self, serializer)
    }
}

impl<'de, T: serde::Deserialize<'de>> serde::Deserialize<'de> for Forked<T> {
    #[inline]
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        T::deserialize(deserializer).map(Self::new)
    }
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;
    use crate::util::save_codec;

    #[test]
    fn a_write_through_a_fork_copies_the_value_and_leaves_the_base_alone() {
        let mut base = Forked::new(vec![1, 2]);
        Forked::share(&mut base);
        let mut fork = Forked::fork(&base);
        let Forked::Shared(shared) = &base else {
            panic!("a shared base")
        };
        assert!(matches!(&fork, Forked::Shared(handle) if Arc::ptr_eq(handle, shared)));
        fork.push(3);
        assert_eq!(*fork, [1, 2, 3]);
        assert!(Forked::written(&fork));
        assert_eq!(*base, [1, 2]);
        assert!(!Forked::written(&base));

        assert_eq!(Arc::strong_count(shared), 2);
        Forked::restore_from(&mut fork, &base);
        assert!(matches!(&fork, Forked::Shared(handle) if Arc::ptr_eq(handle, shared)));
        assert_eq!(Arc::strong_count(shared), 2);
        assert!(!Forked::written(&fork));
    }

    #[test]
    fn deref_mut_notes_a_write_and_deref_does_not() {
        let mut value = Forked::new(7_u32);
        assert_eq!(*value, 7);
        assert!(!Forked::written(&value));
        *value += 1;
        assert!(Forked::written(&value));

        let copy = value.clone();
        assert_eq!(*copy, 8);
        assert!(!Forked::written(&copy));
        Forked::clear_written(&mut value);
        assert!(!Forked::written(&value));
        assert_eq!(*value, 8);
    }

    #[test]
    fn a_shared_value_forks_without_a_copy_and_comes_back_inline() {
        let mut base = Forked::new(String::from("a"));
        base.push('b');
        Forked::share(&mut base);
        assert!(!Forked::written(&base));
        let fork = Forked::fork(&base);
        assert_eq!(*fork, "ab");
        drop(fork);
        Forked::unshare(&mut base);
        assert!(matches!(
            base,
            Forked::Inline {
                written: false,
                base: None,
                ..
            }
        ));
        assert_eq!(*base, "ab");

        let mut copy = Forked::fork(&base);
        copy.push('c');
        assert_eq!(*base, "ab");
        Forked::restore_from(&mut copy, &base);
        assert_eq!(*copy, "ab");
        assert!(!Forked::written(&copy));
    }

    #[test]
    #[should_panic(expected = "a fork still holds a shared u8")]
    fn unsharing_a_value_a_fork_still_holds_panics() {
        let mut base = Forked::new(1_u8);
        Forked::share(&mut base);
        let mut fork = Forked::fork(&base);
        *fork = 2;
        Forked::unshare(&mut base);
    }

    #[test]
    fn it_saves_as_its_value_and_loads_inline_and_unwritten() {
        let mut value = Forked::new((3_u16, String::from("x")));
        value.0 = 4;
        let bytes = save_codec::serialize(&value).unwrap();
        assert_eq!(bytes, save_codec::serialize(&(4_u16, "x")).unwrap());
        Forked::share(&mut value);
        assert_eq!(save_codec::serialize(&value).unwrap(), bytes);
        let loaded: Forked<(u16, String)> = save_codec::deserialize(&bytes).unwrap();
        assert!(matches!(
            loaded,
            Forked::Inline {
                written: false,
                base: None,
                ..
            }
        ));
        assert_eq!(*loaded, (4, String::from("x")));
        assert_eq!(
            save_codec::layout::describe::<Forked<(u16, String)>>().unwrap(),
            save_codec::layout::describe::<(u16, String)>().unwrap()
        );
    }
}

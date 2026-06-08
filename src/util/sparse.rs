use std::ops::{Deref, DerefMut};

pub trait SparseDefault: Default + PartialEq + 'static {

    fn sparse_default() -> &'static Self;
}

pub struct Sparse<T>(Option<Box<T>>);

impl<T> Sparse<T> {

    pub fn is_stored(&self) -> bool {
        self.0.is_some()
    }
}

impl<T> Default for Sparse<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T: Clone> Clone for Sparse<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T: SparseDefault> Deref for Sparse<T> {
    type Target = T;

    fn deref(&self) -> &T {
        match &self.0 {
            Some(value) => value,
            None => T::sparse_default(),
        }
    }
}

impl<T: SparseDefault> DerefMut for Sparse<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.0.get_or_insert_with(Box::default)
    }
}

impl<T: SparseDefault + std::fmt::Debug> std::fmt::Debug for Sparse<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (**self).fmt(f)
    }
}

impl<T: SparseDefault + serde::Serialize> serde::Serialize for Sparse<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        (**self).serialize(serializer)
    }
}

impl<'de, T: SparseDefault + serde::Deserialize<'de>> serde::Deserialize<'de> for Sparse<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = T::deserialize(deserializer)?;
        Ok(Self(
            (value != *T::sparse_default()).then(|| Box::new(value)),
        ))
    }
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;
    use crate::util::save_codec;

    #[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
    struct Slots {
        variant: i32,
        ids: [Option<u64>; 3],
    }

    const UNWRITTEN: Slots = Slots {
        variant: -1,
        ids: [None; 3],
    };

    impl Default for Slots {
        fn default() -> Self {
            UNWRITTEN
        }
    }

    impl SparseDefault for Slots {
        fn sparse_default() -> &'static Self {
            &UNWRITTEN
        }
    }

    #[test]
    fn an_unwritten_value_reads_as_the_default_and_stores_nothing_until_written() {
        let mut value = Sparse::<Slots>::default();
        assert_eq!(*value, UNWRITTEN);
        assert!(!value.is_stored());
        let copy = value.clone();
        value.ids[1] = Some(7);
        assert!(value.is_stored());
        assert_eq!(value.ids, [None, Some(7), None]);
        assert_eq!(value.clone().ids, value.ids);
        assert_eq!(*copy, UNWRITTEN);
        assert!(!copy.is_stored());
    }

    #[test]
    fn it_saves_as_its_content_and_a_loaded_default_stores_nothing() {
        let mut value = Sparse::<Slots>::default();
        assert_eq!(
            save_codec::serialize(&value).unwrap(),
            save_codec::serialize(&UNWRITTEN).unwrap()
        );
        value.variant = 4;
        let written = Slots {
            variant: 4,
            ..UNWRITTEN
        };
        let bytes = save_codec::serialize(&value).unwrap();
        assert_eq!(bytes, save_codec::serialize(&written).unwrap());
        let loaded: Sparse<Slots> = save_codec::deserialize(&bytes).unwrap();
        assert!(loaded.is_stored());
        assert_eq!(*loaded, written);

        value.variant = -1;
        let bytes = save_codec::serialize(&value).unwrap();
        let loaded: Sparse<Slots> = save_codec::deserialize(&bytes).unwrap();
        assert!(!loaded.is_stored());
        assert_eq!(
            save_codec::layout::describe::<Sparse<Slots>>().unwrap(),
            save_codec::layout::describe::<Slots>().unwrap()
        );
    }
}

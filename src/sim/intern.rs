mod type_handle_table;

use std::fmt;

use self::type_handle_table::TypeHandleTable;
use crate::rules::art_data::{AnimConfigHandle, AnimTypeRuntimeConfig};
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::{RuleSet, TypeHandle};
use crate::util::forked::Forked;
use crate::util::lookup_hash::LookupMap;
use crate::util::native_string::with_ascii_uppercase;
use crate::util::synced::Synced;

#[derive(
    Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub struct InternedId(u32);

impl InternedId {

    #[inline]
    pub fn index(self) -> u32 {
        self.0
    }

    #[inline]
    pub fn from_index(idx: u32) -> Self {
        Self(idx)
    }
}

impl fmt::Debug for InternedId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "InternedId({})", self.0)
    }
}

impl fmt::Display for InternedId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

#[derive(Clone, Copy, Debug)]
pub enum InternKey<'a> {
    Id(InternedId),
    Name(&'a str),
}

impl From<InternedId> for InternKey<'_> {
    fn from(id: InternedId) -> Self {
        Self::Id(id)
    }
}

impl<'a, T: AsRef<str> + ?Sized> From<&'a T> for InternKey<'a> {
    fn from(name: &'a T) -> Self {
        Self::Name(name.as_ref())
    }
}

#[derive(Debug)]
pub struct StringInterner {

    to_id: Synced<LookupMap<String, InternedId>>,

    to_str: Synced<Vec<String>>,

    types: Synced<TypeHandleTable>,

    serial: u64,
}

fn next_interner_serial() -> u64 {
    static SERIALS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    SERIALS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1
}

impl StringInterner {

    pub fn new() -> Self {
        Self {
            to_id: Synced::default(),
            to_str: Synced::default(),
            types: Synced::default(),
            serial: next_interner_serial(),
        }
    }

    pub fn serial(&self) -> u64 {
        self.serial
    }

    pub fn bind_types(&mut self, rules: &RuleSet) {
        self.types = TypeHandleTable::build(rules, self).into();
    }

    pub fn cover_types(&mut self, rules: &RuleSet) {
        if !self.types.lags(self, rules) {
            return;
        }
        let mut types = std::mem::take(&mut self.types);
        types.cover(rules, self);
        self.types = types;
    }

    #[inline]
    pub fn projectile_type<'r>(
        &self,
        id: InternedId,
        rules: &'r RuleSet,
    ) -> Option<&'r crate::rules::projectile_type::ProjectileType> {
        self.types.projectile(self, id, rules)
    }

    #[inline]
    pub fn warhead_type<'r>(
        &self,
        id: InternedId,
        rules: &'r RuleSet,
    ) -> Option<&'r crate::rules::warhead_type::WarheadType> {
        self.types.warhead(self, id, rules)
    }

    #[inline]
    pub fn weapon_type<'r>(
        &self,
        id: InternedId,
        rules: &'r RuleSet,
    ) -> Option<&'r crate::rules::weapon_type::WeaponType> {
        self.types.weapon(self, id, rules)
    }

    #[inline]
    pub fn anim_type_config_handle(
        &self,
        id: InternedId,
        rules: &RuleSet,
    ) -> Option<AnimConfigHandle> {
        self.types.anim_config(self, id, rules)
    }

    #[inline]
    pub fn anim_type_config<'r>(
        &self,
        id: InternedId,
        rules: &'r RuleSet,
    ) -> Option<&'r AnimTypeRuntimeConfig> {
        self.anim_type_config_handle(id, rules)
            .map(|handle| rules.art().anim_config(handle))
    }

    #[inline]
    pub fn is_drop_zone_anim(&self, handle: AnimConfigHandle, rules: &RuleSet) -> bool {
        self.types.drop_zone_anim(rules) == Some(handle)
    }

    #[inline]
    pub fn object_type<'r>(&self, id: InternedId, rules: &'r RuleSet) -> Option<&'r ObjectType> {
        self.types.object(self, id, rules)
    }

    #[inline]
    pub fn object_type_in_category<'r>(
        &self,
        id: InternedId,
        category: crate::rules::object_type::ObjectCategory,
        rules: &'r RuleSet,
    ) -> Option<&'r ObjectType> {
        self.types.object_in_category(self, id, category, rules)
    }

    #[inline]
    pub fn type_handle(&self, id: InternedId, rules: &RuleSet) -> Option<TypeHandle> {
        self.types.handle(self, id, rules)
    }

    pub fn type_handle_in_category(
        &self,
        id: InternedId,
        category: crate::rules::object_type::ObjectCategory,
        rules: &RuleSet,
    ) -> Option<TypeHandle> {
        self.types.handle_in_category(self, id, category, rules)
    }

    pub fn animation_sequence_in_category<'r>(
        &self,
        id: InternedId,
        category: crate::rules::object_type::ObjectCategory,
        rules: &'r RuleSet,
    ) -> Option<&'r crate::rules::animation_sequence::SequenceSet> {
        rules.animation_sequence_by_handle(self.type_handle_in_category(id, category, rules)?)
    }

    #[inline]
    pub fn animation_sequence<'r>(
        &self,
        id: InternedId,
        rules: &'r RuleSet,
    ) -> Option<&'r crate::rules::animation_sequence::SequenceSet> {
        rules.animation_sequence_by_handle(self.type_handle(id, rules)?)
    }

    #[inline]
    pub fn type_array_index(
        &self,
        id: InternedId,
        category: crate::rules::object_type::ObjectCategory,
        rules: &RuleSet,
    ) -> Option<i32> {
        self.types.array_index(self, id, category, rules)
    }

    pub fn intern(&mut self, s: &str) -> InternedId {
        if let Some(id) = self.get(s) {
            return id;
        }
        self.push(s.to_string())
    }

    pub fn intern_key(&mut self, key: InternKey<'_>) -> InternedId {
        match key {
            InternKey::Id(id) => id,
            InternKey::Name(name) => self.intern(name),
        }
    }

    pub fn key_id(&self, key: InternKey<'_>) -> Option<InternedId> {
        match key {
            InternKey::Id(id) => Some(id),
            InternKey::Name(name) => self.get(name),
        }
    }

    pub fn key_name<'a>(&'a self, key: InternKey<'a>) -> &'a str {
        match key {
            InternKey::Id(id) => self.resolve(id),
            InternKey::Name(name) => name,
        }
    }

    pub fn key_object_type<'r>(
        &self,
        key: InternKey<'_>,
        rules: &'r RuleSet,
    ) -> Option<&'r ObjectType> {
        match key {
            InternKey::Id(id) => self.object_type(id, rules),
            InternKey::Name(name) => rules.object(name),
        }
    }

    fn push(&mut self, s: String) -> InternedId {
        let id = InternedId(self.to_str.len() as u32);
        self.to_id.entry(s.to_ascii_uppercase()).or_insert(id);
        self.to_str.push(s);
        id
    }

    pub fn get(&self, s: &str) -> Option<InternedId> {
        with_ascii_uppercase(s, |key| self.to_id.get(key).copied())
    }

    #[inline]
    pub fn resolve(&self, id: InternedId) -> &str {
        &self.to_str[id.0 as usize]
    }

    #[inline]
    pub fn try_resolve(&self, id: InternedId) -> Option<&str> {
        self.to_str.get(id.0 as usize).map(String::as_str)
    }

    pub fn len(&self) -> usize {
        self.to_str.len()
    }

    pub fn is_empty(&self) -> bool {
        self.to_str.is_empty()
    }

    pub(crate) fn fold_names(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        for name in self.to_str.iter() {
            // Same bytes as `to_ascii_uppercase`, hashed in place so a state
            // hash does not allocate one String per interned name.
            with_ascii_uppercase(name, |key| key.hash(hasher));
        }
    }
}

impl Default for StringInterner {
    fn default() -> Self {
        Self::new()
    }
}

impl Forked<StringInterner> {

    pub fn intern(&mut self, s: &str) -> InternedId {
        match self.get(s) {
            Some(id) => id,
            None => StringInterner::intern(self, s),
        }
    }

    pub fn intern_key(&mut self, key: InternKey<'_>) -> InternedId {
        match self.key_id(key) {
            Some(id) => id,
            None => StringInterner::intern_key(self, key),
        }
    }
}

impl Clone for StringInterner {

    fn clone(&self) -> Self {
        Self {
            to_id: self.to_id.clone(),
            to_str: self.to_str.clone(),
            types: self.types.clone(),
            serial: next_interner_serial(),
        }
    }
}

impl serde::Serialize for StringInterner {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.to_str.serialize(serializer)
    }
}

impl<'de> serde::Deserialize<'de> for StringInterner {

    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut interner = StringInterner::new();
        for s in Vec::<String>::deserialize(deserializer)? {
            interner.push(s);
        }
        Ok(interner)
    }
}

#[cfg(any(test, feature = "test-support"))]
use std::cell::RefCell;

#[cfg(any(test, feature = "test-support"))]
thread_local! {

    static TEST_INTERNER: RefCell<StringInterner> = RefCell::new(StringInterner::new());
}

#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub fn test_intern(s: &str) -> InternedId {
    TEST_INTERNER.with(|cell| cell.borrow_mut().intern(s))
}

#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub fn test_interner() -> StringInterner {
    TEST_INTERNER.with(|cell| cell.borrow().clone())
}

impl StringInterner {

    pub(crate) fn sync_into(&mut self, mirror: &mut Self) {
        let Self {
            to_id,
            to_str,
            types,
            serial,
        } = self;
        to_id.sync_into(&mut mirror.to_id);
        to_str.sync_into(&mut mirror.to_str);
        types.sync_into(&mut mirror.types);
        mirror.serial = *serial;
    }
}

#[cfg(all(test, tests_sim_h_o))]
mod tests {
    use super::*;

    #[test]
    fn intern_returns_same_id_case_insensitive() {
        let mut interner = StringInterner::new();
        let a = interner.intern("Americans");
        let b = interner.intern("americans");
        let c = interner.intern("AMERICANS");
        assert_eq!(a, b);
        assert_eq!(b, c);

        assert_eq!(interner.resolve(a), "Americans");
    }

    #[test]
    fn the_worlds_interner_is_written_only_for_a_name_it_adds() {
        let mut sim = crate::sim::world::Simulation::with_seed(1);
        let held = sim.interner.intern("Americans");
        sim.clear_written_fields();
        assert_eq!(sim.interner.intern("AMERICANS"), held);
        assert_eq!(sim.interner.intern_key(InternKey::Name("americans")), held);
        assert_eq!(sim.written_fields(), [""; 0]);
        assert_ne!(sim.interner.intern("Soviet"), held);
        assert_eq!(sim.written_fields(), ["interner"]);
    }

    #[test]
    fn serde_round_trip() {
        let mut interner = StringInterner::new();
        let a = interner.intern("Americans");
        let b = interner.intern("HTNK");
        let c = interner.intern("Soviet");

        let json = serde_json::to_string(&interner).unwrap();
        let restored: StringInterner = serde_json::from_str(&json).unwrap();

        assert_eq!(restored.len(), 3);
        assert_eq!(restored.resolve(a), "Americans");
        assert_eq!(restored.resolve(b), "HTNK");
        assert_eq!(restored.resolve(c), "Soviet");

        assert_eq!(restored.get("americans"), Some(a));
        assert_eq!(restored.get("htnk"), Some(b));
    }

    #[test]
    fn load_keeps_the_first_id_of_a_case_variant_name() {

        let mut restored: StringInterner =
            serde_json::from_str(r#"["Americans","HTNK","AMERICANS"]"#).unwrap();

        assert_eq!(restored.intern("americans"), InternedId(0));
        assert_eq!(restored.len(), 3);
        assert_eq!(restored.resolve(InternedId(2)), "AMERICANS");
    }
}

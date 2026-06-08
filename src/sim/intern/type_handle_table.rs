use crate::rules::art_data::AnimConfigHandle;
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::projectile_type::ProjectileType;
use crate::rules::ruleset::{ProjectileHandle, RuleSet, TypeHandle, WarheadHandle, WeaponHandle};
use crate::rules::warhead_type::WarheadType;
use crate::rules::weapon_type::WeaponType;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::touch_log::live_read_check_enabled;

const CLASS_ARRAYS: [ObjectCategory; 4] = [
    ObjectCategory::Infantry,
    ObjectCategory::Vehicle,
    ObjectCategory::Aircraft,
    ObjectCategory::Building,
];

const fn class_slot(category: ObjectCategory) -> usize {
    match category {
        ObjectCategory::Infantry => 0,
        ObjectCategory::Vehicle => 1,
        ObjectCategory::Aircraft => 2,
        ObjectCategory::Building => 3,
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct TypeHandleTable {
    by_interned: Vec<Option<TypeHandle>>,

    array_indices: Vec<[Option<i32>; 4]>,

    category_handles: Vec<[Option<TypeHandle>; 4]>,

    projectiles: Vec<Option<ProjectileHandle>>,

    warheads: Vec<Option<WarheadHandle>>,

    weapons: Vec<Option<WeaponHandle>>,

    rules_serial: u64,

    anims: AnimColumns,
}

#[derive(Debug, Clone, Default)]
struct AnimColumns {

    configs: Vec<Option<AnimConfigHandle>>,

    drop_zone: Option<AnimConfigHandle>,

    stamp: (u64, u64),
}

fn anim_stamp(rules: &RuleSet) -> (u64, u64) {
    (rules.serial(), rules.art().anim_configs_serial())
}

impl TypeHandleTable {

    pub(super) fn build(rules: &RuleSet, interner: &StringInterner) -> Self {
        let mut table = Self {
            rules_serial: rules.serial(),
            ..Self::default()
        };
        table.cover(rules, interner);
        table
    }

    pub(super) fn lags(&self, interner: &StringInterner, rules: &RuleSet) -> bool {
        (self.by_interned.len() < interner.len() && self.rules_serial == rules.serial())
            || self.anims.lags(interner, rules)
    }

    pub(super) fn cover(&mut self, rules: &RuleSet, interner: &StringInterner) {
        self.anims.cover(rules, interner);
        if self.rules_serial != rules.serial() {
            return;
        }
        for idx in self.by_interned.len() as u32..interner.len() as u32 {
            let name = interner.resolve(InternedId::from_index(idx));
            self.by_interned.push(rules.type_handle(name));
            self.array_indices
                .push(CLASS_ARRAYS.map(|category| rules.type_array_index(category, name)));
            self.category_handles
                .push(CLASS_ARRAYS.map(|category| rules.type_handle_in_category(category, name)));
            self.projectiles.push(rules.projectile_handle(name));
            self.warheads.push(rules.warhead_handle(name));
            self.weapons.push(rules.weapon_handle(name));
        }
    }

    #[inline]
    pub(super) fn projectile<'r>(
        &self,
        interner: &StringInterner,
        id: InternedId,
        rules: &'r RuleSet,
    ) -> Option<&'r ProjectileType> {
        match self.projectiles.get(id.index() as usize) {
            Some(&handle) if self.rules_serial == rules.serial() => {
                debug_assert!(
                    !live_read_check_enabled()
                        || handle == rules.projectile_handle(interner.resolve(id)),
                    "type table answers projectile {handle:?} for {id:?}, unlike its name"
                );
                handle.map(|handle| rules.projectile_by_handle(handle))
            }
            _ => rules.projectile(interner.resolve(id)),
        }
    }

    #[inline]
    pub(super) fn warhead<'r>(
        &self,
        interner: &StringInterner,
        id: InternedId,
        rules: &'r RuleSet,
    ) -> Option<&'r WarheadType> {
        match self.warheads.get(id.index() as usize) {
            Some(&handle) if self.rules_serial == rules.serial() => {
                debug_assert!(
                    !live_read_check_enabled()
                        || handle == rules.warhead_handle(interner.resolve(id)),
                    "type table answers warhead {handle:?} for {id:?}, unlike its name"
                );
                handle.map(|handle| rules.warhead_by_handle(handle))
            }
            _ => rules.warhead(interner.resolve(id)),
        }
    }

    #[inline]
    pub(super) fn weapon<'r>(
        &self,
        interner: &StringInterner,
        id: InternedId,
        rules: &'r RuleSet,
    ) -> Option<&'r WeaponType> {
        match self.weapons.get(id.index() as usize) {
            Some(&handle) if self.rules_serial == rules.serial() => {
                debug_assert!(
                    !live_read_check_enabled()
                        || handle == rules.weapon_handle(interner.resolve(id)),
                    "type table answers weapon {handle:?} for {id:?}, unlike its name"
                );
                handle.map(|handle| rules.weapon_by_handle(handle))
            }
            _ => rules.weapon(interner.resolve(id)),
        }
    }

    #[inline]
    pub(super) fn array_index(
        &self,
        interner: &StringInterner,
        id: InternedId,
        category: ObjectCategory,
        rules: &RuleSet,
    ) -> Option<i32> {
        match self.array_indices.get(id.index() as usize) {
            Some(indices) if self.rules_serial == rules.serial() => {
                let index = indices[class_slot(category)];
                debug_assert!(
                    !live_read_check_enabled()
                        || index == rules.type_array_index(category, interner.resolve(id)),
                    "type table answers {category:?} index {index:?} for {id:?}, unlike its name"
                );
                index
            }
            _ => rules.type_array_index(category, interner.resolve(id)),
        }
    }

    #[inline]
    pub(super) fn object_in_category<'r>(
        &self,
        interner: &StringInterner,
        id: InternedId,
        category: ObjectCategory,
        rules: &'r RuleSet,
    ) -> Option<&'r ObjectType> {
        self.handle_in_category(interner, id, category, rules)
            .map(|handle| rules.object_by_handle(handle))
    }

    pub(super) fn handle_in_category(
        &self,
        interner: &StringInterner,
        id: InternedId,
        category: ObjectCategory,
        rules: &RuleSet,
    ) -> Option<TypeHandle> {
        match self.category_handles.get(id.index() as usize) {
            Some(handles) if self.rules_serial == rules.serial() => {
                let handle = handles[class_slot(category)];
                debug_assert!(
                    !live_read_check_enabled()
                        || handle == rules.type_handle_in_category(category, interner.resolve(id)),
                    "type table answers {category:?} {handle:?} for {id:?}, unlike its name"
                );
                handle
            }
            _ => rules.type_handle_in_category(category, interner.try_resolve(id)?),
        }
    }

    #[inline]
    pub(super) fn object<'r>(
        &self,
        interner: &StringInterner,
        id: InternedId,
        rules: &'r RuleSet,
    ) -> Option<&'r ObjectType> {
        self.handle(interner, id, rules)
            .map(|handle| rules.object_by_handle(handle))
    }

    #[inline]
    pub(super) fn handle(
        &self,
        interner: &StringInterner,
        id: InternedId,
        rules: &RuleSet,
    ) -> Option<TypeHandle> {
        match self.by_interned.get(id.index() as usize) {
            Some(&handle) if self.rules_serial == rules.serial() => {
                debug_assert!(
                    !live_read_check_enabled() || handle == rules.type_handle(interner.resolve(id)),
                    "type table answers {handle:?} for {id:?}, unlike its name"
                );
                handle
            }
            _ => rules.type_handle(interner.try_resolve(id)?),
        }
    }

    #[inline]
    pub(super) fn anim_config(
        &self,
        interner: &StringInterner,
        id: InternedId,
        rules: &RuleSet,
    ) -> Option<AnimConfigHandle> {
        match self.anims.configs.get(id.index() as usize) {
            Some(&handle) if self.anims.stamp == anim_stamp(rules) => {
                debug_assert!(
                    !live_read_check_enabled()
                        || handle == rules.art().anim_config_handle(interner.resolve(id)),
                    "type table answers anim config {handle:?} for {id:?}, unlike its name"
                );
                handle
            }
            _ => rules.art().anim_config_handle(interner.resolve(id)),
        }
    }

    #[inline]
    pub(super) fn drop_zone_anim(&self, rules: &RuleSet) -> Option<AnimConfigHandle> {
        let by_name = || {
            rules
                .general
                .drop_zone_anim
                .as_deref()
                .and_then(|name| rules.art().anim_config_handle(name))
        };
        if self.anims.stamp == anim_stamp(rules) {
            debug_assert!(
                !live_read_check_enabled() || self.anims.drop_zone == by_name(),
                "type table answers DropZoneAnim {:?}, unlike its name",
                self.anims.drop_zone
            );
            self.anims.drop_zone
        } else {
            by_name()
        }
    }

    #[cfg(test)]
    fn handle_for(&self, id: InternedId) -> Option<TypeHandle> {
        self.by_interned.get(id.index() as usize).copied().flatten()
    }

    #[cfg(test)]
    fn orphan_count(&self) -> usize {
        self.by_interned.iter().filter(|h| h.is_none()).count()
    }
}

impl AnimColumns {

    fn lags(&self, interner: &StringInterner, rules: &RuleSet) -> bool {
        self.stamp != anim_stamp(rules) || self.configs.len() < interner.len()
    }

    fn cover(&mut self, rules: &RuleSet, interner: &StringInterner) {
        let art = rules.art();
        let stamp = anim_stamp(rules);
        if self.stamp != stamp {
            self.configs.clear();
            self.drop_zone = rules
                .general
                .drop_zone_anim
                .as_deref()
                .and_then(|name| art.anim_config_handle(name));
            self.stamp = stamp;
        }
        for idx in self.configs.len() as u32..interner.len() as u32 {
            let name = interner.resolve(InternedId::from_index(idx));
            self.configs.push(art.anim_config_handle(name));
        }
    }
}

#[cfg(all(test, tests_sim_h_o))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    fn tiny_rules() -> RuleSet {
        let ini = IniFile::from_str(
            "[InfantryTypes]\n0=E1\n1=E2\n\n[E1]\nStrength=100\n\n[E2]\nStrength=125\n",
        );
        RuleSet::from_ini(&ini).expect("minimal ruleset should parse")
    }

    #[test]
    fn handle_for_resolves_case_insensitively() {
        let rules = tiny_rules();
        let mut interner = StringInterner::new();

        let id = interner.intern("e1");
        let table = TypeHandleTable::build(&rules, &interner);
        assert_eq!(table.handle_for(id), rules.type_handle("E1"));
        assert!(table.handle_for(id).is_some());
        assert_eq!(table.orphan_count(), 0);
    }

    #[test]
    fn answers_as_the_name_path() {
        let rules = tiny_rules();
        let other = tiny_rules();
        assert_ne!(rules.serial(), other.serial());
        let mut interner = StringInterner::new();
        let e1 = interner.intern("E1");
        let table = TypeHandleTable::build(&rules, &interner);
        let later = interner.intern("e2");
        let name_path =
            |id, rules: &RuleSet| rules.object(interner.resolve(id)).map(std::ptr::from_ref);
        for set in [&rules, &other] {
            for id in [e1, later] {
                assert_eq!(
                    table.object(&interner, id, set).map(std::ptr::from_ref),
                    name_path(id, set)
                );
            }
        }
        assert!(table.object(&interner, e1, &other).is_some());
        assert!(table.object(&interner, later, &rules).is_some());

        for set in [&rules, &other] {
            for id in [e1, later] {
                for category in CLASS_ARRAYS {
                    assert_eq!(
                        table.array_index(&interner, id, category, set),
                        set.type_array_index(category, interner.resolve(id))
                    );
                }
            }
        }
        assert_eq!(
            table.array_index(&interner, e1, ObjectCategory::Infantry, &rules),
            Some(0)
        );
        assert_eq!(
            table.array_index(&interner, later, ObjectCategory::Infantry, &rules),
            Some(1)
        );
        assert_eq!(
            TypeHandleTable::default()
                .object(&interner, e1, &rules)
                .map(std::ptr::from_ref),
            name_path(e1, &rules)
        );
    }

    #[test]
    fn types_interned_after_the_build_answer_as_their_names() {
        let ini = IniFile::from_str(
            "[InfantryTypes]\n0=E1\n[E1]\nStrength=100\nPrimary=M60\n\
             [M60]\nDamage=20\nProjectile=InvisibleLow\nWarhead=SA\n\
             [InvisibleLow]\nAG=yes\n[SA]\nCellSpread=0\n",
        );
        let rules = RuleSet::from_ini(&ini).unwrap();
        let other = RuleSet::from_ini(&ini).unwrap();
        let mut interner = StringInterner::new();
        interner.intern("E1");
        let mut table = TypeHandleTable::build(&rules, &interner);
        let bullet = interner.intern("invisiblelow");
        let warhead = interner.intern("sa");
        table.cover(&other, &interner);
        assert!(table.lags(&interner, &rules));
        table.cover(&rules, &interner);
        assert!(!table.lags(&interner, &rules));
        assert!(table.projectiles[bullet.index() as usize].is_some());
        assert!(table.warheads[warhead.index() as usize].is_some());
        for set in [&rules, &other] {
            for id in [bullet, warhead] {
                let name = interner.resolve(id);
                assert_eq!(
                    table.projectile(&interner, id, set).map(std::ptr::from_ref),
                    set.projectile(name).map(std::ptr::from_ref)
                );
                assert_eq!(
                    table.warhead(&interner, id, set).map(std::ptr::from_ref),
                    set.warhead(name).map(std::ptr::from_ref)
                );
            }
            assert!(table.projectile(&interner, bullet, set).is_some());
            assert!(table.warhead(&interner, warhead, set).is_some());
        }
    }

    #[test]
    fn weapons_answer_as_their_names() {
        let mut ini = IniFile::from_str(
            "[InfantryTypes]\n0=E1\n[E1]\nStrength=100\nPrimary=M60\n\
             [M60]\nDamage=20\nWarhead=SA\n[SA]\nCellSpread=0\n",
        );
        ini.merge(&IniFile::from_str(
            "[E1]\nSecondary=NewGun\n[NewGun]\nDamage=5\nWarhead=SA\n",
        ));
        let rules = RuleSet::from_ini(&ini).unwrap();
        let other = RuleSet::from_ini(&ini).unwrap();
        let mut interner = StringInterner::new();
        let base = interner.intern("m60");
        let unarmed = interner.intern("E1");
        let mut table = TypeHandleTable::build(&rules, &interner);
        let layered = interner.intern("NEWGUN");
        table.cover(&rules, &interner);
        assert!(table.weapons[base.index() as usize].is_some());
        assert!(table.weapons[layered.index() as usize].is_some());
        for set in [&rules, &other] {
            for id in [base, layered, unarmed] {
                assert_eq!(
                    table.weapon(&interner, id, set).map(std::ptr::from_ref),
                    set.weapon(interner.resolve(id)).map(std::ptr::from_ref)
                );
            }
            let damage = |id| table.weapon(&interner, id, set).map(|weapon| weapon.damage);
            assert_eq!(damage(base), Some(20));
            assert_eq!(damage(layered), Some(5));
            assert_eq!(damage(unarmed), None);
        }
    }

    #[test]
    fn category_lookup_answers_as_the_name_path() {
        let ini = IniFile::from_str(
            "[InfantryTypes]\n0=TWIN\n[VehicleTypes]\n0=TWIN\n[AircraftTypes]\n0=SOLO\n\
             [TWIN]\nStrength=100\n[SOLO]\nStrength=50\n",
        );
        let rules = RuleSet::from_ini(&ini).unwrap();
        let other = RuleSet::from_ini(&ini).unwrap();
        let mut interner = StringInterner::new();
        let twin = interner.intern("twin");
        interner.bind_types(&rules);
        let later = interner.intern("SOLO");
        for set in [&rules, &other] {
            let typed = |id, category| {
                interner
                    .object_type_in_category(id, category, set)
                    .map(|object| (std::ptr::from_ref(object), object.category))
            };
            for id in [twin, later] {
                for category in CLASS_ARRAYS {
                    assert_eq!(
                        typed(id, category).map(|(object, _)| object),
                        set.object_in_category(category, interner.resolve(id))
                            .map(std::ptr::from_ref)
                    );
                }
            }
            let category = |category| typed(twin, category).map(|(_, category)| category);
            assert_eq!(
                category(ObjectCategory::Infantry),
                Some(ObjectCategory::Infantry)
            );
            assert_eq!(
                category(ObjectCategory::Vehicle),
                Some(ObjectCategory::Vehicle)
            );
            assert!(typed(later, ObjectCategory::Aircraft).is_some());
            assert!(typed(InternedId::from_index(99), ObjectCategory::Vehicle).is_none());
        }
    }
}

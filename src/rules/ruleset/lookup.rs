use std::collections::HashMap;

use crate::rules::ares_prerequisites::GenericPrerequisite;
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::particle_system_type::{ParticleSystemType, ParticleSystemTypeId};
use crate::rules::particle_type::{ParticleType, ParticleTypeId};
use crate::rules::prerequisite::{Prerequisite, PrerequisiteGroup};
use crate::rules::projectile_type::ProjectileType;
use crate::rules::superweapon_type::SuperWeaponType;
use crate::rules::terrain_object_type::TerrainObjectType;
use crate::rules::voxel_anim_type::{VoxelAnimType, VoxelAnimTypeId};
use crate::rules::warhead_type::WarheadType;
use crate::rules::weapon_type::WeaponType;

#[cfg(any(test, feature = "test-support"))]
use super::next_rule_set_serial;
use super::{
    HouseCostFactors, ProjectileHandle, ResolvedDebris, ResolvedWeapon, RuleSet, TypeHandle,
    TypeWeapons, WarheadHandle, WeaponHandle, WeaponParts, native_minutes_to_frames,
    with_upper_name_key,
};
#[cfg(any(test, feature = "test-support"))]
use super::{NAME_KEY_COPIES, TYPE_NAME_LOOKUPS};

impl RuleSet {

    pub(super) fn lookup_ci<'a, T, S: std::hash::BuildHasher>(
        map: &'a HashMap<String, T, S>,
        id: &str,
    ) -> Option<&'a T> {
        map.get(id).or_else(|| {
            map.iter()
                .find_map(|(key, value)| key.eq_ignore_ascii_case(id).then_some(value))
        })
    }

    pub fn c4_delay_frames(&self) -> i32 {
        native_minutes_to_frames(self.c4_delay)
    }

    pub fn c4_flash_frames(&self) -> i32 {
        use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF64Bits};
        X87::ftol_i32_low_masked(X87::mul(
            X87::mul(
                X87::load_f64(NativeF64Bits::from_bits(self.c4_delay.to_bits())),
                X87::load_i32(900),
            ),
            X87::load_f64(NativeF64Bits::HALF),
        ))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn type_name_lookups() -> u64 {
        TYPE_NAME_LOOKUPS.with(std::cell::Cell::get)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn name_key_copies() -> u64 {
        NAME_KEY_COPIES.with(std::cell::Cell::get)
    }

    pub fn type_handle(&self, id: &str) -> Option<TypeHandle> {
        with_upper_name_key(id, |key| self.object_index.get(key).copied())
    }

    pub(crate) fn native_techno_type_exact(&self, id: &str) -> Option<&ObjectType> {
        self.native_techno_type_order
            .iter()
            .rev()
            .find(|(_, stored_id, _)| stored_id == id)
            .and_then(|(_, _, handle)| *handle)
            .map(|handle| self.object_by_handle(handle))
    }

    pub(crate) fn ares_find_techno_type(&self, id: &str) -> Option<&ObjectType> {
        if crate::rules::ini_parser::is_native_none_type_name(id) {
            return None;
        }

        with_upper_name_key(id, |key| {
            self.ares_techno_type_first
                .get(key)
                .and_then(|&slot| self.native_techno_type_order[slot].2)
                .map(|handle| self.object_by_handle(handle))
        })
    }

    pub fn serial(&self) -> u64 {
        self.serial
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn with_fresh_serial(mut self) -> Self {
        self.serial = next_rule_set_serial();
        self.resolve_handles();
        self.rebuild_sound_names();
        self
    }

    #[inline]
    pub fn object_by_handle(&self, handle: TypeHandle) -> &ObjectType {
        &self.object_list[handle.0 as usize]
    }

    pub fn object(&self, id: &str) -> Option<&ObjectType> {
        #[cfg(any(test, feature = "test-support"))]
        TYPE_NAME_LOOKUPS.with(|count| count.set(count.get() + 1));
        self.type_handle(id).map(|h| self.object_by_handle(h))
    }

    pub fn super_weapon_uses_ai_targeting(&self, id: &str) -> bool {
        if self.ares {
            self.super_weapon_target_policy(id)
                .is_some_and(|policy| policy.use_ai_targeting())
        } else {
            false
        }
    }

    pub(crate) fn super_weapon_target_policy(
        &self,
        id: &str,
    ) -> Option<crate::rules::superweapon_targeting::AresSuperWeaponTargetingState> {
        if !self.super_weapon(id)?.kind.has_ares_handler() {
            return None;
        }
        self.super_weapon_metadata(id)
            .map(|metadata| metadata.targeting())
    }

    pub(crate) fn is_prism_type(&self, object: &ObjectType) -> bool {
        self.general
            .prism_type
            .as_deref()
            .is_some_and(|prism_type| object.id.eq_ignore_ascii_case(prism_type))
    }

    pub fn rocket_block(
        &self,
        type_name: &str,
    ) -> (&crate::rules::missile_spawn::MissileSpawnParams, bool) {
        if self.ares
            && let Some(block) = self
                .ares_missile(type_name)
                .and_then(|missile| missile.custom_block())
        {
            let cmisl = block
                .type_name
                .eq_ignore_ascii_case(&self.missile_spawn.cmisl.type_name);
            return (block, cmisl);
        }
        self.missile_spawn.rocket_block(type_name)
    }

    pub fn rocket_type_ext(
        &self,
        type_name: &str,
    ) -> crate::rules::missile_spawn::RocketTypeExt<'_> {
        if self.ares
            && let Some(missile) = self.ares_missile(type_name)
        {
            return crate::rules::missile_spawn::RocketTypeExt {
                takeoff_anim: missile.takeoff_anim(),
                trailer_anim: missile.trailer_anim(),
                trailer_separation: missile.trailer_separation(),
                weapons: [missile.weapon(false), missile.weapon(true)],
            };
        }
        crate::rules::missile_spawn::RocketTypeExt::STOCK
    }

    pub(crate) fn spawn_missile_wait_frames(&self, type_name: &str) -> Option<u32> {
        if self.ares
            && let Some(block) = self
                .ares_missile(type_name)
                .and_then(|missile| missile.custom_block())
        {
            return Some(block.tilt_frames.wrapping_add(block.pause_frames).max(0) as u32);
        }
        self.missile_spawn
            .family_of(type_name)
            .map(|family| self.missile_spawn.kamikaze_wait_frames(family))
    }

    fn ares_missile(
        &self,
        type_name: &str,
    ) -> Option<&crate::rules::ares_techno_type::CustomMissileRules> {
        self.object_in_category(ObjectCategory::Aircraft, type_name)?
            .techno_combat()
            .missile()
    }

    pub(crate) fn object_in_category(
        &self,
        category: ObjectCategory,
        id: &str,
    ) -> Option<&ObjectType> {
        self.type_handle_in_category(category, id)
            .map(|handle| self.object_by_handle(handle))
    }

    pub(crate) fn type_handle_in_category(
        &self,
        category: ObjectCategory,
        id: &str,
    ) -> Option<TypeHandle> {
        self.object_category_index.get(category, id)
    }

    pub(crate) fn base_defense_types(&self, side_index: i32) -> &[String] {
        if self.ares
            && let Some(types) = self.side_base_defenses(side_index)
        {
            return types;
        }
        match side_index {
            0 => &self.allied_base_defense_types,
            1 => &self.soviet_base_defense_types,
            _ => &self.third_base_defense_types,
        }
    }

    pub(crate) fn building_type_at(&self, index: i32) -> Option<&ObjectType> {
        self.type_array_at(ObjectCategory::Building, index)
    }

    pub(crate) fn building_type_index(&self, id: &str) -> Option<i32> {
        self.type_array_index(ObjectCategory::Building, id)
    }

    pub(crate) fn type_array_ids(&self, category: ObjectCategory) -> &[String] {
        match category {
            ObjectCategory::Infantry => &self.infantry_ids,
            ObjectCategory::Vehicle => &self.vehicle_ids,
            ObjectCategory::Aircraft => &self.aircraft_ids,
            ObjectCategory::Building => &self.building_ids,
        }
    }

    pub(crate) fn type_array_at(
        &self,
        category: ObjectCategory,
        index: i32,
    ) -> Option<&ObjectType> {
        let id = self
            .type_array_ids(category)
            .get(usize::try_from(index).ok()?)?;
        self.object_in_category(category, id)
    }

    pub fn type_array_index(&self, category: ObjectCategory, id: &str) -> Option<i32> {
        self.type_array_indices.get(category, id)
    }

    pub fn ares_find_building(&self, token: &str) -> Option<i32> {
        crate::rules::native_processing::ares_type_index_of_name(
            token,
            self.type_array_ids(ObjectCategory::Building)
                .iter()
                .map(String::as_str),
        )
        .map(|index| i32::try_from(index).expect("BuildingTypes exceeds native i32 index space"))
    }

    pub(crate) fn task_force_member_object(&self, id: &str) -> Option<&ObjectType> {
        with_upper_name_key(id, |key| {
            [
                ObjectCategory::Infantry,
                ObjectCategory::Vehicle,
                ObjectCategory::Aircraft,
            ]
            .into_iter()
            .find_map(|category| self.object_in_category(category, key))
        })
    }

    pub(crate) fn ai_trigger_object(&self, id: &str) -> Option<&ObjectType> {
        with_upper_name_key(id, |key| {
            [
                ObjectCategory::Infantry,
                ObjectCategory::Vehicle,
                ObjectCategory::Aircraft,
                ObjectCategory::Building,
            ]
            .into_iter()
            .find_map(|category| self.object_in_category(category, key))
        })
    }

    pub fn first_building_type_for_overlay(
        &self,
        overlay_id: u8,
        overlays: &crate::rules::overlay_types::OverlayTypeRegistry,
    ) -> Option<&ObjectType> {
        self.object_list.iter().find(|object| {
            object.category == crate::rules::object_type::ObjectCategory::Building
                && object
                    .to_overlay
                    .as_deref()
                    .and_then(|name| overlays.id_for_name(name))
                    == Some(overlay_id)
        })
    }

    pub fn cost_of(&self, object: &ObjectType, house: Option<&HouseCostFactors>) -> i32 {
        let cost = self.adjusted_cost(object, house);
        if object.category != ObjectCategory::Building {
            return cost;
        }
        let mut cost = cost;
        if let Some((first, second)) = self.bundled_pad_aircraft(object) {
            let pads = self
                .adjusted_cost(second, house)
                .wrapping_add(self.adjusted_cost(first, house));
            cost = cost.wrapping_add(pads / 2);
        }
        match object
            .free_unit
            .as_deref()
            .and_then(|name| self.object(name))
        {
            Some(free) => cost.wrapping_add(self.adjusted_cost(free, house)).max(0),
            None => cost,
        }
    }

    fn adjusted_cost(&self, object: &ObjectType, house: Option<&HouseCostFactors>) -> i32 {
        let cost = self.type_cost(object);
        if self.ares {
            house.map_or(cost, |house| {
                house.ares_adjust(
                    cost,
                    object.factor_slot(),
                    object.ares_production().factory_plant_multiplier(),
                )
            })
        } else {
            house.map_or(cost, |house| house.adjust(cost, object.factor_slot()))
        }
    }

    fn bundled_pad_aircraft(&self, object: &ObjectType) -> Option<(&ObjectType, &ObjectType)> {
        if self.general.separate_aircraft {
            return None;
        }
        let [first_id, second_id, ..] = self.general.pad_aircraft_types.as_slice() else {
            return None;
        };
        let (first, second) = (self.object(first_id)?, self.object(second_id)?);
        first
            .dock
            .first()
            .is_some_and(|dock| dock.eq_ignore_ascii_case(&object.id))
            .then_some((first, second))
    }

    pub fn type_cost(&self, object: &ObjectType) -> i32 {
        if object.category == ObjectCategory::Building {
            self.building_actual_cost(object)
        } else {
            object.cost
        }
    }

    pub(crate) fn building_actual_cost(&self, object: &ObjectType) -> i32 {
        let mut value = object.cost;
        if let Some((first, second)) = self.bundled_pad_aircraft(object) {
            value = value.wrapping_sub(first.cost.wrapping_add(second.cost) / 2);
        }
        if let Some(free_unit) = object.free_unit.as_deref() {
            value = value
                .wrapping_sub(self.object(free_unit).map_or(0, |free| free.cost))
                .max(0);
        }
        value
    }

    pub fn terrain_object_type_case_insensitive(&self, name: &str) -> Option<&TerrainObjectType> {
        crate::util::native_string::with_ascii_uppercase(name, |key| {
            self.terrain_object_types.get(key)
        })
    }

    pub(crate) fn install_map_terrain_type(&mut self, terrain: TerrainObjectType) {

        self.terrain_object_types
            .insert(terrain.name.to_ascii_uppercase(), terrain);
    }

    pub fn weapon(&self, id: &str) -> Option<&WeaponType> {
        self.weapon_handle(id)
            .map(|handle| self.weapon_by_handle(handle))
    }

    pub fn weapon_handle(&self, id: &str) -> Option<WeaponHandle> {
        Self::lookup_ci(&self.weapons, id).copied()
    }

    pub fn weapon_index(&self, id: &str) -> Option<u32> {
        self.weapon_handle(id).map(|handle| handle.0)
    }

    pub fn weapon_at(&self, index: u32) -> Option<&WeaponType> {
        self.weapon_types.get(index as usize)
    }

    pub fn warhead_index(&self, id: &str) -> Option<u32> {
        self.warhead_handle(id).map(|handle| handle.0)
    }

    pub fn warhead_at(&self, index: u32) -> Option<&WarheadType> {
        self.warhead_types.get(index as usize)
    }

    pub fn projectile_index(&self, id: &str) -> Option<u32> {
        self.projectile_handle(id).map(|handle| handle.0)
    }

    pub fn projectile_at(&self, index: u32) -> Option<&ProjectileType> {
        self.projectile_types.get(index as usize)
    }

    #[inline]
    pub(crate) fn weapon_by_handle(&self, handle: WeaponHandle) -> &WeaponType {
        &self.weapon_types[handle.0 as usize]
    }

    #[inline]
    pub(crate) fn resolved_weapon(
        &self,
        id: &str,
        resolved: ResolvedWeapon,
    ) -> Option<&WeaponType> {
        if resolved.rules_serial != self.serial {
            return self.weapon(id);
        }
        debug_assert!(
            !crate::util::debug_checks::live_read_check_enabled()
                || resolved.handle == self.weapon_handle(id),
            "weapon {id:?} resolved to {:?}, unlike its name",
            resolved.handle
        );
        resolved.handle.map(|handle| self.weapon_by_handle(handle))
    }

    pub(super) fn resolve_handles(&mut self) {
        let resolve = |id: Option<&str>| id.and_then(|id| self.weapon_handle(id));
        let resolved: Vec<TypeWeapons> = self
            .object_list
            .iter()
            .map(|object| TypeWeapons {
                rules_serial: self.serial,
                base: object
                    .weapon_list
                    .iter()
                    .map(|slot| resolve(slot.as_deref()))
                    .collect(),
                elite: object
                    .elite_weapon_list
                    .iter()
                    .map(|slot| resolve(slot.as_deref()))
                    .collect(),
                occupy: [
                    resolve(object.occupy_weapon.as_deref()),
                    resolve(object.elite_occupy_weapon.as_deref()),
                ],
            })
            .collect();
        for (object, weapons) in self.object_list.iter_mut().zip(resolved) {
            object.project_resolved_weapons(weapons);
        }
        let parts: Vec<WeaponParts> = self
            .weapon_types
            .iter()
            .map(|weapon| WeaponParts {
                rules_serial: self.serial,
                warhead: weapon
                    .warhead
                    .as_deref()
                    .and_then(|id| self.warhead_handle(id)),
                projectile: weapon
                    .projectile
                    .as_deref()
                    .and_then(|id| self.projectile_handle(id)),
            })
            .collect();
        for (weapon, parts) in self.weapon_types.iter_mut().zip(parts) {
            weapon.project_parts(parts);
        }
        let object_debris: Vec<ResolvedDebris> = self
            .object_list
            .iter()
            .map(|object| self.resolve_debris(&object.debris_types))
            .collect();
        for (object, debris) in self.object_list.iter_mut().zip(object_debris) {
            object.project_resolved_debris(debris);
        }
        let warhead_debris: Vec<ResolvedDebris> = self
            .warhead_types
            .iter()
            .map(|warhead| self.resolve_debris(&warhead.debris_types))
            .collect();
        for (warhead, debris) in self.warhead_types.iter_mut().zip(warhead_debris) {
            warhead.project_resolved_debris(debris);
        }
        self.radiation_site_warhead = self.warhead_handle(&self.radiation.site_warhead);
    }

    #[inline]
    pub(crate) fn radiation_site_warhead(&self) -> Option<&WarheadType> {
        debug_assert!(
            !crate::util::debug_checks::live_read_check_enabled()
                || self.radiation_site_warhead == self.warhead_handle(&self.radiation.site_warhead),
            "RadSiteWarhead resolved to {:?}, unlike its name {:?}",
            self.radiation_site_warhead,
            self.radiation.site_warhead
        );
        self.radiation_site_warhead
            .map(|handle| self.warhead_by_handle(handle))
    }

    fn resolve_debris(&self, names: &[String]) -> ResolvedDebris {
        ResolvedDebris {
            rules_serial: self.serial,
            types: names
                .iter()
                .map(|name| self.voxel_anim_type_id_by_name(name))
                .collect(),
        }
    }

    pub(crate) fn object_debris_types<'a>(
        &self,
        object: &'a ObjectType,
    ) -> std::borrow::Cow<'a, [Option<VoxelAnimTypeId>]> {
        self.debris_types(&object.debris_types, object.resolved_debris())
    }

    pub(crate) fn warhead_debris_types<'a>(
        &self,
        warhead: &'a WarheadType,
    ) -> std::borrow::Cow<'a, [Option<VoxelAnimTypeId>]> {
        self.debris_types(&warhead.debris_types, warhead.resolved_debris())
    }

    fn debris_types<'a>(
        &self,
        names: &[String],
        resolved: &'a ResolvedDebris,
    ) -> std::borrow::Cow<'a, [Option<VoxelAnimTypeId>]> {
        if resolved.rules_serial != self.serial {
            return std::borrow::Cow::Owned(self.resolve_debris(names).types.into_vec());
        }
        debug_assert!(
            !crate::util::debug_checks::live_read_check_enabled()
                || resolved.types == self.resolve_debris(names).types,
            "debris {names:?} resolved to {:?}, unlike their names",
            resolved.types
        );
        std::borrow::Cow::Borrowed(&resolved.types)
    }

    pub fn weapon_array_len(&self) -> usize {
        self.weapon_array.len()
    }

    pub fn weapon_by_array_index(&self, index: i32) -> Option<&WeaponType> {
        let (name, unambiguous) = self.weapon_array.get(usize::try_from(index).ok()?)?;
        unambiguous.then(|| self.weapon(name)).flatten()
    }

    pub fn warhead(&self, id: &str) -> Option<&WarheadType> {
        self.warhead_handle(id)
            .map(|handle| self.warhead_by_handle(handle))
    }

    pub(crate) fn warhead_handle(&self, id: &str) -> Option<WarheadHandle> {
        Self::lookup_ci(&self.warheads, id).copied()
    }

    pub(crate) fn warhead_by_handle(&self, handle: WarheadHandle) -> &WarheadType {
        &self.warhead_types[handle.0 as usize]
    }

    pub(super) fn warhead_mut(&mut self, id: &str) -> Option<&mut WarheadType> {
        let handle = self.warhead_handle(id)?;
        Some(&mut self.warhead_types[handle.0 as usize])
    }

    #[inline]
    pub fn weapon_warhead(&self, weapon: &WeaponType) -> Option<&WarheadType> {
        let parts = weapon.parts();
        if parts.rules_serial != self.serial {
            return weapon.warhead.as_deref().and_then(|id| self.warhead(id));
        }
        debug_assert!(
            !crate::util::debug_checks::live_read_check_enabled()
                || parts.warhead
                    == weapon
                        .warhead
                        .as_deref()
                        .and_then(|id| self.warhead_handle(id)),
            "weapon {:?} resolved its warhead to {:?}, unlike its name",
            weapon.id,
            parts.warhead
        );
        parts.warhead.map(|handle| self.warhead_by_handle(handle))
    }
}

impl RuleSet {

    pub fn projectile(&self, id: &str) -> Option<&ProjectileType> {
        self.projectile_handle(id)
            .map(|handle| self.projectile_by_handle(handle))
    }

    pub(crate) fn projectile_handle(&self, id: &str) -> Option<ProjectileHandle> {
        Self::lookup_ci(&self.projectiles, id).copied()
    }

    pub(crate) fn projectile_by_handle(&self, handle: ProjectileHandle) -> &ProjectileType {
        &self.projectile_types[handle.0 as usize]
    }

    pub(super) fn projectile_mut(&mut self, id: &str) -> Option<&mut ProjectileType> {
        let handle = self.projectile_handle(id)?;
        Some(&mut self.projectile_types[handle.0 as usize])
    }

    #[inline]
    pub fn weapon_projectile(&self, weapon: &WeaponType) -> Option<&ProjectileType> {
        let parts = weapon.parts();
        if parts.rules_serial != self.serial {
            return weapon
                .projectile
                .as_deref()
                .and_then(|id| self.projectile(id));
        }
        debug_assert!(
            !crate::util::debug_checks::live_read_check_enabled()
                || parts.projectile
                    == weapon
                        .projectile
                        .as_deref()
                        .and_then(|id| self.projectile_handle(id)),
            "weapon {:?} resolved its projectile to {:?}, unlike its name",
            weapon.id,
            parts.projectile
        );
        parts
            .projectile
            .map(|handle| &self.projectile_types[handle.0 as usize])
    }

    pub fn projectiles_iter(&self) -> impl Iterator<Item = &ProjectileType> {
        self.projectiles
            .values()
            .map(|handle| &self.projectile_types[handle.0 as usize])
    }

    pub(super) fn projectile_entries(&self) -> impl Iterator<Item = (&String, &ProjectileType)> {
        self.projectiles
            .iter()
            .map(|(id, handle)| (id, &self.projectile_types[handle.0 as usize]))
    }

    pub fn source_ini_hash(&self) -> u64 {
        self.source_ini_hash
    }

    #[inline]
    pub fn ares(&self) -> bool {
        self.ares
    }

    pub fn ares_kept_off(&self) -> bool {
        self.ares_kept_off
    }

    #[inline]
    pub fn phobos(&self) -> bool {
        self.phobos
    }

    #[inline]
    pub fn kratos(&self) -> bool {
        self.kratos
    }

    #[inline]
    pub fn npatch(&self) -> bool {
        self.npatch
    }

    #[inline]
    pub fn npatch_fixes(&self) -> bool {
        self.npatch_fixes
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_npatch_for_test(&mut self, npatch: bool) {
        self.npatch = npatch;
        self.npatch_fixes = npatch;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_npatch_fixes_for_test(&mut self, fixes: bool) {
        self.npatch_fixes = fixes;
    }

    #[inline]
    pub fn ra2(&self) -> bool {
        self.ra2
    }

    pub fn reads_ares_way(&self) -> bool {
        self.reads_ares_way
    }

    pub fn ares_form(&self) -> bool {
        self.reads_ares_way
    }

    pub fn load_extra_building_palette<'a>(
        &'a self,
        assets: &crate::assets::asset_manager::AssetManager,
        theater_ext: &str,
        requested_name: Option<&'a str>,
    ) -> Option<(&'a str, crate::assets::pal_file::Palette)> {
        let load = |name: &'a str| {
            let data = assets.get_ref(&format!("{name}{theater_ext}.pal"))?;
            crate::assets::pal_file::Palette::from_bytes(data)
                .ok()
                .map(|palette| (name, palette))
        };
        if self.ares
            && let Some(name) = requested_name
        {
            return load(name);
        }
        let selected = self
            .object_list
            .iter()
            .find_map(|object| load(object.custom_palette_name()?));
        if requested_name.is_some_and(|name| {
            selected
                .as_ref()
                .is_none_or(|(loaded, _)| !name.eq_ignore_ascii_case(loaded))
        }) {
            return None;
        }
        selected
    }

    pub(crate) fn loaded_custom_palette_name(&self, object: &ObjectType) -> Option<&str> {
        self.effect_assets
            .loaded_extra_building_palette_name(object.custom_palette_name()?)
    }

    pub(super) fn by_upper_id<'a, T>(
        entries: impl Iterator<Item = (&'a String, T)>,
    ) -> Vec<(String, T)> {
        let mut entries: Vec<_> = entries
            .map(|(id, value)| (id.to_ascii_uppercase(), id, value))
            .collect();
        entries.sort_unstable_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));
        entries
            .into_iter()
            .map(|(upper, _, value)| (upper, value))
            .collect()
    }
}

impl RuleSet {

    pub(crate) fn building_launch_height(&self, object: &ObjectType) -> i32 {
        self.art_registry
            .get(&object.image)
            .map_or(2, |art| art.height)
    }

    pub fn building_dimensions(&self, object: &ObjectType) -> [i32; 3] {
        let [width, height] = object.foundation.dimensions_leptons();
        [
            width,
            height,
            self.building_launch_height(object)
                .wrapping_mul(crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS),
        ]
    }
}

impl RuleSet {

    pub fn is_build_tech(&self, type_id: &str) -> bool {
        self.build_tech_types
            .iter()
            .any(|tech| tech.eq_ignore_ascii_case(type_id))
    }

    pub fn super_weapon(&self, id: &str) -> Option<&SuperWeaponType> {
        Self::lookup_ci(&self.super_weapons, id)
    }

    pub(crate) fn super_weapon_metadata(
        &self,
        id: &str,
    ) -> Option<&crate::rules::superweapon_type::AresSuperWeaponMetadata> {
        crate::util::native_string::with_ascii_uppercase(id, |key| {
            self.ares_super_weapon_metadata.get(key)
        })
    }

    #[cfg(feature = "phobos")]
    pub(crate) fn phobos_super_weapon_metadata(
        &self,
        id: &str,
    ) -> Option<&crate::rules::superweapon_type::PhobosSuperWeaponAvailability> {
        crate::util::native_string::with_ascii_uppercase(id, |key| {
            self.phobos_super_weapon_metadata.get(key)
        })
    }

    pub fn parallel_ai_queues(
        &self,
    ) -> &crate::rules::phobos_parallel_ai_queues::ParallelAiQueueRules {
        &self.parallel_ai_queues
    }

    pub fn parallel_ai_queues_act(&self) -> bool {
        self.phobos && self.parallel_ai_queues.allows_parallel()
    }

    pub fn serial_ai_queues_act(&self) -> bool {
        self.ares && !self.parallel_ai_queues.allows_parallel()
    }

    pub fn super_weapon_index(&self, id: &str) -> Option<usize> {
        crate::rules::native_processing::super_weapon_index_of_name(
            id,
            self.super_weapon_order.iter().map(String::as_str),
        )
    }

    pub fn particle_type(&self, id: ParticleTypeId) -> &ParticleType {
        &self.particle_types[id.0 as usize]
    }

    pub fn particle_types_iter(&self) -> impl Iterator<Item = &ParticleType> {
        self.particle_types.iter()
    }

    pub fn particle_system_type(&self, id: ParticleSystemTypeId) -> &ParticleSystemType {
        &self.particle_system_types[id.0 as usize]
    }

    pub fn particle_system_presentation_only(&self, id: ParticleSystemTypeId) -> bool {
        use crate::rules::particle_system_type::ParticleSystemBehavesLike as System;
        use crate::rules::particle_type::ParticleBehavesLike as Particle;
        let Some(system) = self.particle_system_types.get(id.0 as usize) else {
            return false;
        };
        if !matches!(system.behaves_like, System::Smoke | System::Spark)
            || !system.alpha_image.is_empty()
        {
            return false;
        }
        let mut next = system.holds_what;

        for _ in 0..self.particle_types.len() {
            let Some(id) = next else {
                return true;
            };
            let Some(particle) = self.particle_types.get(id.0 as usize) else {
                return false;
            };
            if !matches!(particle.behaves_like, Particle::Smoke | Particle::Spark)
                || particle.damage != 0
                || particle.warhead.is_some()
                || !particle.alpha_image.is_empty()
                || particle.ares_damage_range.bits() & !(1 << 63) != 0
            {
                return false;
            }
            next = particle.next_particle;
        }
        true
    }

    pub fn particle_system_type_id_by_index(&self, index: i32) -> Option<ParticleSystemTypeId> {
        let index = usize::try_from(index).ok()?;
        self.particle_system_types
            .get(index)
            .map(|_| ParticleSystemTypeId(index as u32))
    }

    pub fn p_type_id_by_name(&self, name: &str) -> Option<ParticleTypeId> {
        self.particle_types
            .iter()
            .position(|particle| particle.name.eq_ignore_ascii_case(name))
            .map(|index| ParticleTypeId(index as u32))
    }

    pub fn ps_type_id_by_name(&self, name: &str) -> Option<ParticleSystemTypeId> {
        crate::util::native_string::with_ascii_uppercase(name, |key| {
            self.particle_system_types_by_name.get(key).copied()
        })
    }

    pub fn voxel_anim_types_iter(&self) -> impl Iterator<Item = &VoxelAnimType> {
        self.voxel_anim_types.iter()
    }

    pub fn voxel_anim_type(&self, id: VoxelAnimTypeId) -> &VoxelAnimType {
        &self.voxel_anim_types[id.0 as usize]
    }

    pub(crate) fn find_voxel_anim_type(&self, id: VoxelAnimTypeId) -> Option<&VoxelAnimType> {
        self.voxel_anim_types.get(id.0 as usize)
    }

    pub fn voxel_anim_type_id_by_name(&self, name: &str) -> Option<VoxelAnimTypeId> {
        crate::util::native_string::with_ascii_uppercase(name, |key| {
            self.voxel_anim_types_by_name.get(key).copied()
        })
    }

    pub fn voxel_anim_type_count(&self) -> usize {
        self.voxel_anim_types.len()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn particle_type_count(&self) -> usize {
        self.particle_types.len()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn particle_system_type_count(&self) -> usize {
        self.particle_system_types.len()
    }

    pub(crate) fn prerequisite_list(&self, group: PrerequisiteGroup) -> &[Prerequisite] {
        &self.prerequisite_lists[group.index()]
    }

    pub(crate) fn ares_prerequisite_group(
        &self,
        entry: Prerequisite,
    ) -> Option<&GenericPrerequisite> {
        self.ares_prerequisites
            .as_ref()?
            .group(entry.group_index()?)
    }

    pub(crate) fn is_ares_prerequisite_alternate(
        &self,
        category: ObjectCategory,
        id: &str,
    ) -> bool {
        self.object_category_index
            .get(category, id)
            .is_some_and(|handle| self.ares_prerequisite_alternates.contains(&handle))
    }

    pub fn building_free_unit(&self, structure_id: &str) -> Option<&str> {
        let obj = self.object(structure_id)?;
        let free_unit = obj.free_unit.as_deref()?;
        let resolved = self.object(free_unit)?;
        Some(resolved.id.as_str())
    }

    pub fn harvester_can_dock_at(&self, harvester_id: &str, structure_id: &str) -> bool {
        let Some(harvester) = self.object(harvester_id) else {
            return false;
        };
        let Some(_structure) = self.object(structure_id) else {
            return false;
        };
        harvester
            .dock
            .iter()
            .any(|dock| dock.eq_ignore_ascii_case(structure_id))
    }
}

impl RuleSet {

    #[cfg(test)]
    pub fn object_count(&self) -> usize {
        self.object_list.len()
    }

    #[cfg(test)]
    pub fn weapon_count(&self) -> usize {
        self.weapons.len()
    }

    #[cfg(test)]
    pub fn warhead_count(&self) -> usize {
        self.warheads.len()
    }

    pub fn warheads_iter(&self) -> impl Iterator<Item = &WarheadType> {
        self.warheads
            .values()
            .map(|handle| &self.warhead_types[handle.0 as usize])
    }

    pub(super) fn warhead_entries(&self) -> impl Iterator<Item = (&String, &WarheadType)> {
        self.warheads
            .iter()
            .map(|(id, handle)| (id, &self.warhead_types[handle.0 as usize]))
    }

    pub fn weapons_iter(&self) -> impl Iterator<Item = &WeaponType> {
        self.weapons
            .values()
            .map(|&handle| self.weapon_by_handle(handle))
    }

    pub(super) fn weapon_entries(&self) -> impl Iterator<Item = (&String, &WeaponType)> {
        self.weapons
            .iter()
            .map(|(id, &handle)| (id, self.weapon_by_handle(handle)))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn projectile_count(&self) -> usize {
        self.projectiles.len()
    }

    pub fn all_objects(&self) -> impl Iterator<Item = &ObjectType> {
        self.object_list.iter()
    }

    pub(crate) fn visit_alpha_image_names(&self, mut visit: impl FnMut(&str)) {
        for object in &self.object_list {
            visit(&object.alpha_image);
        }
        for projectile in self.projectiles_iter() {
            visit(&projectile.alpha_image);
        }
        for particle in &self.particle_types {
            visit(&particle.alpha_image);
        }
        for system in &self.particle_system_types {
            visit(&system.alpha_image);
        }
        for (_, smudge) in self.smudge_types.iter_with_id() {
            visit(&smudge.alpha_image);
        }
        for terrain in self.terrain_object_types.values() {
            visit(&terrain.alpha_image);
        }
        for voxel_anim in &self.voxel_anim_types {
            visit(&voxel_anim.alpha_image);
        }
        for image_name in self.overlay_registry().alpha_images() {
            visit(image_name);
        }
        for (name, admitted) in &self.anim_type_art_read_states {
            if *admitted
                && let Some(config) = self.art_registry.anim_runtime_config(name)
                && config.art_body_read
            {
                visit(&config.alpha_image);
            }
        }
    }
}

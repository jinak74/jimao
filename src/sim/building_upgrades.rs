use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::sim::building_art::advance_wall_tower_upgrade_art;
use crate::sim::building_art::clear_building_anim_slot;
use crate::sim::building_art::restore_building_art_after_power_up;
use crate::sim::building_art::set_building_anim_slot;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::factory_owners::grant_factory_plans;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::{FrameEffects, Simulation, UninitContext};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct BuildingUpgradeArtNames {
    names: BTreeMap<(InternedId, u8), String>,
}

impl BuildingUpgradeArtNames {
    pub(crate) fn into_entries(self) -> impl Iterator<Item = ((InternedId, u8), String)> {
        self.names.into_iter()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    pub(crate) fn name(&self, type_id: InternedId, slot: u8) -> Option<&str> {
        self.names.get(&(type_id, slot)).map(String::as_str)
    }

    pub(crate) fn set_name(&mut self, type_id: InternedId, slot: u8, image: &str) {
        if slot >= 3 {
            return;
        }
        let end = image
            .char_indices()
            .map(|(i, c)| i + c.len_utf8())
            .take_while(|&i| i <= 16)
            .last()
            .unwrap_or(0);
        self.names.insert((type_id, slot), image[..end].to_owned());
    }
}

#[cfg(all(test, tests_sim_a_b))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::game_entity::GameEntity;

    #[test]
    fn turret_query_uses_the_retained_prefix_even_for_an_unarmed_upgrade() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[BuildingTypes]\n0=HOST\n1=TURRET\n[HOST]\nTurret=no\n[TURRET]\nTurret=yes\n",
        ))
        .unwrap();
        let mut sim = Simulation::new();
        let turret = sim.interner.intern("TURRET");
        let host = rules.object("HOST").unwrap();
        assert!(rules.object("TURRET").unwrap().primary().is_none());
        let slots = [None, Some(turret), None];
        assert!(BuildingUpgrades::fixture(2, slots).has_turret(host, &rules, &sim.interner));
        assert!(!BuildingUpgrades::fixture(1, slots).has_turret(host, &rules, &sim.interner));
        assert!(!BuildingUpgrades::fixture(-1, slots).has_turret(host, &rules, &sim.interner));
        assert!(BuildingUpgrades::default().has_turret(
            rules.object("TURRET").unwrap(),
            &rules,
            &sim.interner,
        ));
    }

    fn fixture(inputs: &serde_json::Value) -> (Simulation, RuleSet, u64, u64) {
        let host = inputs["host"].as_str().unwrap_or("POWER");
        let requested = inputs["requested"].as_str().unwrap_or("POWER");
        let slots = inputs["slots"].as_i64().unwrap_or(3);
        let level = inputs["level"].as_i64().unwrap_or(-1);
        let tower = if inputs["wall_tower"] == true {
            format!("[General]\nWallTower={host}\n")
        } else {
            String::new()
        };
        let image = inputs["host_image"].as_str().unwrap_or(host);
        let voxel = inputs["voxel"] == true;
        let text = format!(
            "{tower}[BuildingTypes]\n0={host}\n1=UPGRADE\n[{host}]\nStrength=100\nImage={image}\nTurretAnimIsVoxel={voxel}\nUpgrades={slots}\n[UPGRADE]\nStrength=100\nPowersUpBuilding={requested}\nPowersUpToLevel={level}\n"
        );
        let rules =
            RuleSet::from_ini_with_fixed_art_for_test(&IniFile::from_str(&text), &IniFile::empty())
                .unwrap();
        let mut sim = Simulation::new();
        let host_type = sim.interner.intern(host);
        let upgrade_type = sim.interner.intern("UPGRADE");
        let owner = sim.interner.intern("OWNER");
        let other = sim.interner.intern("OTHER");
        let host_id =
            crate::sim::world::substrate_mut_for_test(&mut sim.substrate).allocate_stable_id();
        let upgrade_id =
            crate::sim::world::substrate_mut_for_test(&mut sim.substrate).allocate_stable_id();
        let mut host = GameEntity::test_default_of_category(
            host_id,
            host,
            "OWNER",
            1,
            1,
            EntityCategory::Structure,
        );
        host.set_type_ref_for_test(host_type);
        host.set_owner_for_test(owner);
        host.health
            .set_for_test(inputs["hp"].as_i64().unwrap_or(100) as i32);
        host.set_building_upgrades_for_test(inputs["count"].as_i64().unwrap_or(0) as i8, [None; 3]);
        let mut upgrade = GameEntity::test_default_of_category(
            upgrade_id,
            "UPGRADE",
            "OWNER",
            1,
            1,
            EntityCategory::Structure,
        );
        upgrade.set_type_ref_for_test(upgrade_type);
        upgrade.set_owner_for_test(if inputs["same_owner"] == false {
            other
        } else {
            owner
        });
        sim.substrate.entities.insert(host);
        sim.substrate.entities.insert(upgrade);
        (sim, rules, host_id, upgrade_id)
    }

    #[test]
    fn wall_tower_identity_bypasses_only_the_ordinary_power_up_capacity_check() {

        for (tower, capacity, voxel, count, variant) in [
            (false, 0, false, 0, -1),
            (true, 0, false, 1, 0),
            (true, 2, false, 1, 0),
            (true, 0, true, 1, -1),
            (false, 2, false, 1, -1),
        ] {
            let (mut sim, rules, host, upgrade) = fixture(&serde_json::json!({
                "host": "GADUMY", "requested": "GADUMY", "host_image": "NTIRON",
                "wall_tower": tower, "slots": capacity, "voxel": voxel,
            }));
            assert!(sim.try_install_building_upgrade(
                upgrade,
                host,
                &rules,
                UninitContext::new(&rules),
            ));
            let actual = sim.substrate.entities.get(host).unwrap();
            assert_eq!(actual.building_upgrades().count(), count);
            assert_eq!(actual.building_art.wall_tower_variant(), variant);
            assert_eq!(actual.building_upgrades().types()[0].is_some(), count == 1);
            assert!(actual.building_art.anim_slots()[9].is_none());
            assert!(
                !sim.substrate
                    .entities
                    .get(upgrade)
                    .unwrap()
                    .is_object_alive()
            );
        }
    }

}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct BuildingUpgrades {
    count: i8,
    types: [Option<InternedId>; 3],
}

impl BuildingUpgrades {
    pub fn count(&self) -> i8 {
        self.count
    }

    pub fn types(&self) -> &[Option<InternedId>; 3] {
        &self.types
    }

    pub(crate) fn has_turret(
        &self,
        host: &ObjectType,
        rules: &RuleSet,
        interner: &StringInterner,
    ) -> bool {
        host.has_turret
            || self
                .types
                .iter()
                .take(usize::try_from(self.count).unwrap_or(0))
                .flatten()
                .filter_map(|&id| {
                    interner.object_type_in_category(id, ObjectCategory::Building, rules)
                })
                .any(|upgrade| upgrade.has_turret)
    }

    pub(crate) fn power_up(&mut self, capacity: i32, wall_tower: bool) -> bool {
        if (!wall_tower && i32::from(self.count) == capacity) || !(0..3).contains(&self.count) {
            return false;
        }
        self.count += 1;
        true
    }

    pub(crate) fn commit_type(&mut self, type_id: InternedId) {
        if let Ok(slot) = usize::try_from(i32::from(self.count) - 1)
            && let Some(entry) = self.types.get_mut(slot)
        {
            *entry = Some(type_id);
        }
    }

    pub(crate) fn power_down(&mut self, removed_turret: bool) -> Option<usize> {
        if !(1..=3).contains(&self.count) {
            return None;
        }
        let slot = (self.count - 1) as usize;
        if removed_turret {

            self.types[slot] = None;
            self.count = 0;
        } else {
            self.count -= 1;
            self.types[slot] = None;
        }
        Some(slot)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn fixture(count: i8, types: [Option<InternedId>; 3]) -> Self {
        Self { count, types }
    }
}

#[cfg(feature = "phobos")]
pub(crate) fn count_owned_building_upgrades(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &crate::sim::houses::Houses,
    owner: InternedId,
    upgrade: &ObjectType,
    rules: &RuleSet,
) -> Option<i32> {
    let host = rules.object_in_category(
        crate::rules::object_type::ObjectCategory::Building,
        upgrade.building_upgrade().host()?,
    )?;
    let host_id = interner.get(&host.id)?;
    let upgrade_id = interner.get(&upgrade.id)?;
    Some(houses.get(&owner).map_or(0, |house| {
        house
            .base_projection()
            .buildings()
            .iter()
            .filter_map(|id| entities.get(*id))
            .filter(|building| {
                building.type_ref() == host_id && building.building_upgrades().count() != 0
            })
            .map(|building| {
                building
                    .building_upgrades()
                    .types()
                    .iter()
                    .filter(|id| **id == Some(upgrade_id))
                    .count() as i32
            })
            .fold(0i32, i32::wrapping_add)
    }))
}

pub(crate) fn can_install_building_upgrade(
    entities: &EntityStore,
    interner: &StringInterner,
    host_id: u64,
    upgrade: &ObjectType,
    owner: InternedId,
    rules: &RuleSet,
) -> bool {
    let Some(host) = entities.get(host_id) else {
        return false;
    };
    if host.category() != EntityCategory::Structure || host.owner() != owner {
        return false;
    }
    let Some(host_type) = interner.object_type(host.type_ref(), rules) else {
        return false;
    };
    if !upgrade
        .building_upgrade()
        .host()
        .is_some_and(|name| name.eq_ignore_ascii_case(&host_type.id))
    {
        return false;
    }
    let count = host.building_upgrades().count();

    if !(0..3).contains(&count) {
        return false;
    }
    match upgrade.building_upgrade().level() {
        -1 => i32::from(count) < host_type.building_upgrade().slots() || count == 0,
        1..=3 => count == 0,
        _ => false,
    }
}

impl Simulation {

    pub(crate) fn try_install_building_upgrade(
        &mut self,
        temporary_id: u64,
        host_id: u64,
        rules: &RuleSet,
        context: UninitContext<'_>,
    ) -> bool {
        if temporary_id == host_id {
            return false;
        }
        let Some(temporary) = self.substrate.entities.get(temporary_id) else {
            return false;
        };
        if temporary.category() != EntityCategory::Structure {
            return false;
        }
        let (type_id, owner) = (temporary.type_ref(), temporary.owner());
        let Some(upgrade) = self.object_type(type_id, rules) else {
            return false;
        };
        if !can_install_building_upgrade(
            &self.substrate.entities,
            &self.interner,
            host_id,
            upgrade,
            owner,
            rules,
        ) {
            return false;
        }
        let level = upgrade.building_upgrade().level();
        let image = upgrade.image.clone();
        let host = self.substrate.entities.get(host_id).unwrap();
        let (host_type, old_count) = (host.type_ref(), host.building_upgrades().count());
        Self::invalidate_house_power(&self.houses, &mut self.power_states, owner, true);
        self.set_building_upgrade_art_name(host_type, old_count as u8, &image, rules);
        for _ in 0..if level == -1 { 1 } else { level } {
            power_up_building_upgrade(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.building_upgrade_art_names,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.fog,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.expiry_listeners,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &self.power_states,
                &mut self.alpha_shapes,
                host_id,
                rules,
            );
        }

        if let Some(host) = self.substrate.entities.get_mut(host_id) {
            host.commit_building_upgrade_type(type_id);
        }

        if rules.ares_form() {
            crate::sim::credit_income::ares_produce_cash_on_put(
                &self.session,
                &mut self.substrate,
                host_id,
                upgrade.produce_cash_delay,
            );
            grant_factory_plans(
                &self.substrate.entities,
                &self.interner,
                &mut self.houses,
                temporary_id,
                rules,
            );
        }
        crate::sim::superweapon::grant_provided_supers(
            &mut self.substrate,
            &self.interner,
            &self.session,
            &self.houses,
            &self.power_states,
            &mut self.super_weapons,
            rules,
            owner,
        );
        self.houses.request_house_tech_tree_recheck(owner);

        self.uninit_with_context(temporary_id, context);
        true
    }
}

fn power_up_building_upgrade(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &crate::sim::building_upgrades::BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = substrate.entities.get(id) else {
        return false;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };
    let (strength, capacity) = (object.strength, object.building_upgrade().slots());
    let wall_tower = rules
        .general
        .building_types
        .wall_tower
        .as_deref()
        .is_some_and(|name| name.eq_ignore_ascii_case(&object.id));
    if entity.health.current() != strength {
        substrate.entities.get_mut(id).unwrap().health.set(strength);
        restore_building_art_after_power_up(
            object_placement_scope_depth,
            substrate,
            interner,
            building_upgrade_art_names,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            rng,
            native_unique_ids_slot,
            fog,
            lifecycle_test_events,
            sounds,
            projectiles,
            waves,
            expiry_listeners,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            power_states,
            alpha_shapes,
            id,
            rules,
        );
    }
    if wall_tower {
        advance_wall_tower_upgrade_art(
            object_placement_scope_depth,
            substrate,
            interner,
            building_upgrade_art_names,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            rng,
            native_unique_ids_slot,
            fog,
            lifecycle_test_events,
            sounds,
            projectiles,
            waves,
            expiry_listeners,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            power_states,
            alpha_shapes,
            id,
            rules,
        );
    }
    let entity = substrate.entities.get_mut(id).unwrap();
    if !entity.advance_building_upgrade_level(capacity, wall_tower) {
        return false;
    }
    if wall_tower {
        return true;
    }
    let slot = (entity.building_upgrades().count() - 1) as u8;
    let damaged = crate::sim::building_art::requested_damage_state(
        entity.health,
        strength,
        rules.general.condition_yellow,
    );
    set_building_anim_slot(
        object_placement_scope_depth,
        substrate,
        interner,
        building_upgrade_art_names,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        fog,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        expiry_listeners,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        power_states,
        alpha_shapes,
        id,
        slot,
        damaged,
        false,
        0,
        rules,
    );
    true
}

impl Simulation {

    pub(crate) fn power_down_building_upgrade(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> Option<InternedId> {
        let entity = self.substrate.entities.get(id)?;
        let slot = usize::try_from(i32::from(entity.building_upgrades().count()) - 1).ok()?;
        let removed = *entity.building_upgrades().types().get(slot)?;
        let removed_type = removed.and_then(|ty| {
            self.interner
                .object_type_in_category(ty, ObjectCategory::Building, rules)
        });

        let removed_turret = removed_type.is_some_and(|ty| ty.has_turret);
        let refresh_supers = removed_type.is_some_and(|ty| ty.super_weapon.is_some());
        clear_building_anim_slot(
            &mut self.substrate,
            &mut self.terrain_objects,
            &mut self.fog,
            &mut self.sound_events,
            &mut self.projectiles,
            &mut self.waves,
            &mut self.expiry_listeners,
            self.smudge_grid.as_ref(),
            &mut self.alpha_shapes,
            id,
            if removed_turret { 9 } else { slot as u8 },
        );

        let entity = self.substrate.entities.get_mut(id)?;
        entity.remove_building_upgrade_level(removed_turret)?;
        if removed_turret {
            entity.building_art.reset_wall_tower_variant();
        }
        if refresh_supers {
            let owner = self.substrate.entities.get(id)?.owner();
            crate::sim::superweapon::update_owned_supers(self, rules, owner, effects);
        }
        removed
    }
}

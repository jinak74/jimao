#[cfg(all(test, tests_sim_a_b))]
use super::Simulation;
use super::{RuleSet, requested_damage_state};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::ares_tiberium_storage::TiberiumStore;
use crate::sim::ares_tiberium_storage::ares_ledger_store;
use crate::sim::building_art::clear_building_anim_slot;
use crate::sim::building_art::set_building_anim_slot;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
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
use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF32Bits, NativeF64Bits};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct BuildingStorage {
    amounts: [NativeF32Bits; 4],
    refinery_tier: i32,
}

impl BuildingStorage {

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_amounts_for_test(&mut self, amounts: [NativeF32Bits; 4]) {
        self.amounts = amounts;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_refinery_tier_for_test(&mut self, refinery_tier: i32) {
        self.refinery_tier = refinery_tier;
    }
}
impl Default for BuildingStorage {
    fn default() -> Self {
        Self {
            amounts: [NativeF32Bits::POSITIVE_ZERO; 4],
            refinery_tier: 0,
        }
    }
}
impl super::BuildingArt {

    pub(crate) fn take_storage_amounts(&mut self) -> [NativeF32Bits; 4] {
        std::mem::replace(&mut self.storage.amounts, [NativeF32Bits::POSITIVE_ZERO; 4])
    }

    pub(crate) fn restore_storage_amounts(&mut self, amounts: [NativeF32Bits; 4]) {
        self.storage.amounts = amounts;
    }
}
impl BuildingStorage {

    fn total(self) -> i32 {
        TiberiumStore::from_amounts(self.amounts).total_amount()
    }

    fn tier(self, capacity: i32) -> i32 {
        let total = self.total();
        if total == 0 {
            return 0;
        }
        total.wrapping_shl(2).checked_div(capacity).unwrap_or(0)
    }
    fn silo_frame(self, capacity: i32) -> i32 {
        if capacity <= 0 {
            return 0;
        }
        let numerator = self.total().wrapping_shl(2);
        X87::ftol_i32_low_masked(X87::add(
            X87::div(X87::load_i32(numerator), X87::load_i32(capacity)),
            X87::load_f64(NativeF64Bits::HALF),
        ))
        .clamp(0, 3)
    }
}
fn active_slot(tier: i32) -> Option<u8> {
    match tier {
        i32::MIN..=-1 => None,
        0 => Some(3),
        1 => Some(4),
        2 => Some(5),
        _ => Some(6),
    }
}

fn storage_view(entities: &EntityStore, houses: &Houses, id: u64) -> Option<BuildingStorage> {
    let storage = entities.get(id)?.building_art.storage;
    if let Some(store) = ares_ledger_store(entities, houses, id) {
        return Some(BuildingStorage {
            amounts: store.amounts(),
            ..storage
        });
    }
    Some(storage)
}

fn allocate_storage_slot(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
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
    slot: u8,
    rules: &RuleSet,
) {
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    let damaged = requested_damage_state(
        entity.health,
        object.strength,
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
}

pub(super) fn initialize_refinery_storage_anim(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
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
    houses: &Houses,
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
) {
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    let capacity = object.storage;
    let Some(storage) = storage_view(&substrate.entities, houses, id) else {
        return;
    };
    let tier = storage.tier(capacity);
    substrate
        .entities
        .get_mut(id)
        .expect("storage_view found the building just above")
        .building_art
        .storage
        .refinery_tier = tier;
    if let Some(slot) = active_slot(tier) {
        allocate_storage_slot(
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
            rules,
        );
    }
}

pub(crate) fn update_building_storage_anims(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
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
    houses: &Houses,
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
) {
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    if entity.category() != crate::map::entities::EntityCategory::Structure {
        return;
    }
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    let (capacity, refinery) = (object.storage, object.refinery);

    if object.silo_damage(rules) {
        let frame = storage_view(&substrate.entities, houses, id)
            .map_or(0, |storage| storage.silo_frame(capacity));
        if frame == 0 {
            clear_building_anim_slot(
                &mut *substrate,
                &mut *terrain_objects,
                &mut *fog,
                &mut *sounds,
                &mut *projectiles,
                &mut *waves,
                &mut *expiry_listeners,
                smudge_grid_slot.as_ref(),
                &mut *alpha_shapes,
                id,
                10,
            );
        } else {
            let slot_anim = |entities: &EntityStore| {
                entities
                    .get(id)
                    .expect("building checked live at the top of this update")
                    .building_art
                    .anim_slots[10]
            };
            if slot_anim(&substrate.entities).is_none() {
                allocate_storage_slot(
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
                    10,
                    rules,
                );
            }

            if let Some(anim) = slot_anim(&substrate.entities) {
                substrate
                    .anims
                    .get_mut(anim)
                    .expect("retained SiloDamage Anim exists")
                    .jump_to_frame(frame);
            }
        }
    }
    if !refinery {
        return;
    }
    let storage = storage_view(&substrate.entities, houses, id)
        .expect("building checked live at the top of this update");
    let tier = storage.tier(capacity);
    if tier == storage.refinery_tier {
        return;
    }
    if let Some(slot) = active_slot(storage.refinery_tier) {
        clear_building_anim_slot(
            &mut *substrate,
            &mut *terrain_objects,
            &mut *fog,
            &mut *sounds,
            &mut *projectiles,
            &mut *waves,
            &mut *expiry_listeners,
            smudge_grid_slot.as_ref(),
            &mut *alpha_shapes,
            id,
            slot,
        );
    }

    let tier = storage_view(&substrate.entities, houses, id)
        .expect("building checked live at the top of this update")
        .tier(capacity);
    substrate
        .entities
        .get_mut(id)
        .expect("building checked live at the top of this update")
        .building_art
        .storage
        .refinery_tier = tier;
    if let Some(slot) = active_slot(tier) {
        allocate_storage_slot(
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
            rules,
        );
    }
}

#[cfg(all(test, tests_sim_a_b))]
mod tests {
    use super::*;
    use crate::rules::{art_data::ArtRegistry, ini_parser::IniFile};
    use crate::sim::game_entity::GameEntity;
    fn rules(capacity: i32, silo: bool) -> RuleSet {
        let ini = IniFile::from_str(&format!(
            "[BuildingTypes]\n0=B\n[B]\nStrength=100\nStorage={capacity}\nRefinery={}\n[Animations]\n0=N\n1=D\n",
            !silo
        ));
        let art = IniFile::from_str(&format!(
            "[B]\nSiloDamage={silo}\nActiveAnim=N\nActiveAnimDamaged=D\nActiveAnimTwo=N\nActiveAnimTwoDamaged=D\nActiveAnimThree=N\nActiveAnimThreeDamaged=D\nActiveAnimFour=N\nActiveAnimFourDamaged=D\nSpecialAnim=N\nSpecialAnimDamaged=D\n[N]\nRate=300\nLoopCount=-1\n[D]\nRate=300\nLoopCount=-1\n"
        ));
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
        let mut registry = ArtRegistry::from_ini(&art);
        for name in ["N", "D"] {
            registry.bind_anim_frame_count_for_test(name, 100);
        }
        rules.install_art_data(registry);
        rules
    }
    #[test]
    fn silo_without_slot_10_anim_skips_the_frame_write() {
        let ini = IniFile::from_str(
            "[BuildingTypes]\n0=B\n[B]\nStrength=100\nStorage=100\n[Animations]\n0=N\n",
        );
        let art = IniFile::from_str("[B]\nSiloDamage=yes\nActiveAnim=N\n[N]\nRate=300\n");
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
        let mut registry = ArtRegistry::from_ini(&art);
        registry.bind_anim_frame_count_for_test("N", 100);
        rules.install_art_data(registry);
        let mut sim = Simulation::new();
        let id = sim.substrate.allocate_stable_id();
        let mut entity = GameEntity::test_default_of_category(
            id,
            "B",
            "A",
            2,
            2,
            crate::map::entities::EntityCategory::Structure,
        );
        entity.set_type_ref_for_test(sim.interner.intern("B"));
        entity.set_owner_for_test(sim.interner.intern("A"));
        entity.health.set_for_test(100);
        entity.lifecycle.set_in_limbo_for_test(false);
        entity.building_art.storage = BuildingStorage {
            amounts: [NativeF32Bits::from_bits(50.0f32.to_bits()); 4],
            refinery_tier: 0,
        };
        sim.substrate.entities.insert(entity);
        for _ in 0..2 {
            update_building_storage_anims(
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &sim.building_upgrade_art_names,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.fog,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.waves,
                &sim.houses,
                &mut sim.expiry_listeners,
                &mut sim.resolved_terrain,
                &sim.shared_cell_dummy,
                &mut sim.overlay_grid,
                &mut sim.smudge_grid,
                &mut sim.dirty_cells,
                &sim.power_states,
                &mut sim.alpha_shapes,
                id,
                &rules,
            );
        }
        assert_eq!(
            sim.entities().get(id).unwrap().building_art.anim_slots[10],
            None
        );
        assert_eq!(sim.substrate.anims.iter().count(), 0);
    }

}

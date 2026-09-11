pub(crate) mod ai_fire;
pub mod cell_grid;
pub mod chrono_screen;
mod chronosphere;
pub(crate) use chronosphere::AresChronoWarps;
pub use chronosphere::CHRONO_WARP_SELECTION_INDEX;
pub use chronosphere::ares_chrono_warp_for;
pub mod airstrike_tint;
#[cfg(all(test, tests_sim_superweapon))]
mod ares_charge_tests;
#[cfg(all(test, tests_sim_superweapon))]
mod ares_common_keys_tests;
mod ares_presentation;
pub use ares_presentation::ares_timer_visible;
#[cfg(all(test, tests_sim_superweapon))]
mod ares_stock_types_tests;
#[cfg(all(test, tests_sim_superweapon))]
mod ares_super_anims_tests;
#[cfg(all(test, tests_sim_superweapon))]
mod ares_target_policy_tests;
mod battery;
#[cfg(all(test, tests_sim_superweapon))]
mod building_charges_tests;
#[cfg(all(test, tests_sim_superweapon))]
mod building_requirements_tests;
#[cfg(all(test, tests_sim_superweapon))]
mod can_fire_tests;
#[cfg(any(test, feature = "test-support"))]
mod cell_receiver_tests;
#[cfg(all(test, tests_sim_superweapon))]
mod charge_drain_tests;
#[cfg(all(test, tests_sim_superweapon))]
mod charge_native_tests;
#[cfg(any(test, feature = "test-support"))]
mod chronosphere_lunar_retail_tests;
#[cfg(any(test, feature = "test-support"))]
pub mod chronosphere_tests;
pub(crate) mod drop_pod;
#[cfg(all(test, tests_sim_superweapon))]
mod drop_pod_tests;
mod emp_pulse;
#[cfg(all(test, tests_sim_superweapon))]
mod emp_pulse_tests;
mod fire;
mod firewall;
#[cfg(all(test, tests_sim_superweapon))]
mod firewall_tests;
pub mod force_shield;
mod generic_warhead;
pub mod genetic_converter;
mod hunter_seeker;
#[cfg(all(test, tests_sim_superweapon))]
mod hunter_seeker_tests;
pub mod invulnerability;
mod ion_cannon;
pub mod iron_curtain;
pub mod lightning_storm;
#[cfg(all(test, any(tests_sim_superweapon, tests_sim_trigger)))]
pub(crate) mod lightning_storm_tests;
mod money;
pub(crate) mod nuke;
#[cfg(all(test, tests_sim_superweapon))]
mod nuke_tests;
pub mod paradrop;
#[cfg(all(test, tests_sim_superweapon, feature = "phobos"))]
mod phobos_techno_requirements_tests;
mod protect;
pub mod psychic_dominator;
#[cfg(all(test, tests_sim_superweapon))]
mod psychic_dominator_tests;
pub mod psychic_reveal;
mod sonar_pulse;
mod spy_plane;
mod two_stage;
pub use two_stage::PaidSuperWeaponSelection;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SuperWeaponTargetSource {
    Manual,
    Automatic,
    SelectedAutomatic,
}
#[cfg(all(test, tests_sim_superweapon))]
mod spy_plane_tests;
mod targeting;
pub(crate) mod unit_delivery;
#[cfg(all(test, tests_sim_superweapon))]
mod view_admission_tests;

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::SuperWeaponType;
use crate::sim::anim_class::spawn_anim_at_world;
#[cfg(feature = "phobos")]
use crate::sim::building_upgrades::count_owned_building_upgrades;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::intern::{InternKey, InternedId};
use crate::sim::light_sources::update_lighting;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::native_identity::next_native_load_id;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::chrono_screen::step_chrono_screen;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::timer::CdTimer;
use crate::sim::trigger_runtime::raise_ares_super_event;
use crate::sim::vehicle_theft::ares_is_operated;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::{SimSoundEvent, Simulation};
use crate::util::native_x87::{MaskedX87Chop53, MaskedX87Ordering, NativeF32Bits, NativeF64Bits};
#[cfg(test)]
pub(crate) use chronosphere::super_placement_anims;
pub(crate) use targeting::ares_house_relation;
#[cfg(test)]
pub(crate) use targeting::super_weapon_target_check;
pub(crate) use two_stage::validate_paid_super_weapon_selections;
pub(crate) use two_stage::validate_paid_super_weapon_selections_for_load;

pub fn pre_dependent<'r>(
    rules: &'r RuleSet,
    sw: &SuperWeaponType,
) -> Option<(&'r str, &'r SuperWeaponType)> {
    let name = rules
        .super_weapon_order
        .get(usize::try_from(sw.pre_dependent).ok()?)?;
    Some((name.as_str(), rules.super_weapon(name)?))
}

pub fn paid_pair_source<'r>(
    rules: &'r RuleSet,
    sw: &SuperWeaponType,
) -> Option<(&'r str, &'r SuperWeaponType)> {
    if !rules.ares_form() || !sw.post_click {
        return None;
    }

    let source = if sw.kind.has_ares_handler() {
        rules.super_weapon_order.iter().find_map(|name| {
            let source = rules.super_weapon(name)?;
            (source.kind == crate::rules::superweapon_type::SuperWeaponKind::ChronoSphere
                && chronosphere::ares_chrono_warp_for(rules, source)
                    .is_some_and(|warp| warp.eq_ignore_ascii_case(&sw.id)))
            .then_some((name.as_str(), source))
        })
    } else {
        pre_dependent(rules, sw)
    };
    source.filter(|(_, source)| source.money_amount != 0 || sw.money_amount != 0)
}

pub fn financial_type<'a>(rules: &'a RuleSet, sw: &'a SuperWeaponType) -> &'a SuperWeaponType {
    paid_pair_source(rules, sw).map_or(sw, |(_, source)| source)
}

const INVOKE_ANIM_Z_LIFT_LEPTONS: i32 = 5;

const INVOKE_ANIM_DRAW_FLAGS: u32 = 0x600;

pub(super) fn spawn_cell_anim(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    anim_name: &str,
    rx: u16,
    ry: u16,
) {
    let [x, y, z] = deck_coords(resolved_terrain.as_ref(), (rx, ry));
    spawn_super_anim(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        anim_name,
        [x, y, z.wrapping_add(INVOKE_ANIM_Z_LIFT_LEPTONS)],
    );
}

fn deck_coords(terrain: Option<&ResolvedTerrainGrid>, (x, y): (u16, u16)) -> [i32; 3] {
    let ground = crate::sim::projectile::cell_ground_coord(terrain, x, y);
    let z = cell_grid::bridge_adjusted_z(terrain, x as i16, y as i16, ground.z);
    [ground.x, ground.y, z]
}

pub(super) fn spawn_super_anim<'k>(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    anim_name: impl Into<InternKey<'k>>,
    [x, y, z]: [i32; 3],
) -> Option<crate::sim::anim_class::AnimId> {
    let anim_name = anim_name.into();
    let name = interner.key_name(anim_name).trim();
    if name.is_empty() {
        return None;
    }
    let type_id = match anim_name {
        InternKey::Id(id) if name.len() == interner.resolve(id).len() => id,
        _ => {
            let name = name.to_ascii_uppercase();
            interner.intern(&name)
        }
    };
    let world = crate::sim::anim_class::AnimWorldCoord { x, y, z };
    let (rx, ry, sub_x, sub_y, level) = world.to_cell_sub_z();
    let descriptor = crate::sim::components::AnimClassSpawnDescriptor {
        delay: 0,
        loop_count: 1,
        draw_flags: INVOKE_ANIM_DRAW_FLAGS,
        z_adjust: 0,
        reverse: false,
        ..crate::sim::components::AnimClassSpawnDescriptor::new(
            type_id, rx, ry, sub_x, sub_y, level,
        )
    };
    match spawn_anim_at_world(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        descriptor,
        world,
    ) {
        Ok(anim) => Some(anim),
        Err(error) => {
            log::debug!(
                "superweapon anim [{}] did not construct: {error}",
                interner.key_name(anim_name).trim()
            );
            None
        }
    }
}

fn strength_receiver_event(
    interner: &mut StringInterner,
    substrate: &ObjectSubstrate,
    rules: &RuleSet,
    id: u64,
    warhead: &str,
    house: Option<InternedId>,
    ignore_defenses: bool,
) -> Option<crate::sim::combat::EntityDamageEvent> {
    let strength = substrate
        .entities
        .get(id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .map(|object| object.strength)?;
    Some(crate::sim::combat::EntityDamageEvent::direct_receiver(
        id,
        strength,
        0,
        crate::sim::combat::RAD_NO_ATTACKER,
        house,
        interner.intern(warhead),
        crate::sim::combat::ReceiverCallFlags {
            ignore_defenses,
            arg6: false,
        },
    ))
}

pub(crate) type HouseSuperWeapons = std::collections::BTreeMap<InternedId, SuperWeaponInstance>;

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct SuperWeapons {
    by_house: std::collections::BTreeMap<InternedId, HouseSuperWeapons>,
}

impl SuperWeapons {
    pub(crate) fn get(&self, house: &InternedId) -> Option<&HouseSuperWeapons> {
        self.by_house.get(house)
    }

    pub(crate) fn instance_mut(
        &mut self,
        house: &InternedId,
        ty: &InternedId,
    ) -> Option<&mut SuperWeaponInstance> {
        self.by_house.get_mut(house)?.get_mut(ty)
    }

    pub(crate) fn house_instances_mut(
        &mut self,
        house: &InternedId,
    ) -> impl Iterator<Item = (&InternedId, &mut SuperWeaponInstance)> {
        self.by_house
            .get_mut(house)
            .into_iter()
            .flat_map(|supers| supers.iter_mut())
    }

    pub(crate) fn iter(
        &self,
    ) -> std::collections::btree_map::Iter<'_, InternedId, HouseSuperWeapons> {
        self.by_house.iter()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.by_house.is_empty()
    }

    pub(crate) fn validate_ares_launch_history(&self) -> Result<(), &'static str> {
        if self
            .by_house
            .values()
            .flat_map(|weapons| weapons.values())
            .any(|instance| {
                instance.ares_launch_count != 0 && instance.ares_charge_origin_frame.is_none()
            })
        {
            return Err("nonzero successful-launch count without a last frame");
        }
        Ok(())
    }

    fn install_house(&mut self, house: InternedId, supers: HouseSuperWeapons) {
        assert!(
            self.by_house.insert(house, supers).is_none(),
            "a House constructs its Supers once"
        );
    }

    pub(crate) fn as_map(&self) -> &std::collections::BTreeMap<InternedId, HouseSuperWeapons> {
        &self.by_house
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn map_mut_for_test(
        &mut self,
    ) -> &mut std::collections::BTreeMap<InternedId, HouseSuperWeapons> {
        &mut self.by_house
    }
}

impl std::ops::Index<&InternedId> for SuperWeapons {
    type Output = HouseSuperWeapons;

    fn index(&self, house: &InternedId) -> &HouseSuperWeapons {
        &self.by_house[house]
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SuperWeaponInstance {

    #[serde(default)]
    native_unique_id: Option<i32>,

    type_id: InternedId,

    owner: InternedId,

    is_active: bool,

    is_ready: bool,

    is_suspended: bool,

    #[serde(default)]
    one_time: bool,

    #[serde(default = "default_can_lose")]
    can_lose: bool,

    charge_start_tick: i32,

    charge_duration: i32,

    #[serde(default = "inherited_recharge_time")]
    custom_recharge_time: i32,

    charge_drain_state: i32,

    ready_tick: i32,

    #[serde(default)]
    chrono_cell: (u16, u16),

    #[serde(default)]
    placement_anim: Option<crate::sim::anim_class::AnimId>,

    #[serde(default = "idle_fade")]
    fade_countdown: i32,

    #[serde(default)]
    fade_coords: [i32; 3],

    #[serde(default)]
    timer_place: Option<u32>,
    #[serde(default)]
    paid_sequence: u64,
    #[serde(default)]
    paid_selection: Option<PaidSuperWeaponSelection>,

    ares_launch_count: i32,
    #[serde(rename = "ares_last_launch_frame")]
    ares_charge_origin_frame: Option<i32>,

    #[serde(default)]
    charge_owner: Option<u64>,

    #[serde(default)]
    building_charges: Vec<BuildingCharge>,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct BuildingCharge {

    pub building: u64,

    pub left: i32,
}

fn idle_fade() -> i32 {
    -1
}

fn inherited_recharge_time() -> i32 {
    -1
}

fn default_can_lose() -> bool {
    true
}

impl SuperWeaponInstance {

    fn shorten_for_firestorm_hit(&mut self, frame: i32, amount: i32) {
        let left = self.charge_timer().remaining(frame);
        self.store_charge_timer(CdTimer::started(frame, left.wrapping_sub(amount).max(0)));
    }

    fn record_ares_launch(&mut self, frame: i32) {
        self.ares_launch_count = self.ares_launch_count.wrapping_add(1);
        self.ares_charge_origin_frame = Some(frame);
    }

    pub(crate) fn hash_ares_launch_history(&self, hasher: &mut impl std::hash::Hasher) {
        if let Some(frame) = self.ares_charge_origin_frame {
            std::hash::Hash::hash(b"ares-super-launch-history-v1", hasher);
            std::hash::Hash::hash(&(self.ares_launch_count, frame), hasher);
        }
    }

    pub fn type_id(&self) -> InternedId {
        self.type_id
    }

    pub fn owner(&self) -> InternedId {
        self.owner
    }

    pub fn is_active(&self) -> bool {
        self.is_active
    }

    pub fn is_ready(&self) -> bool {
        self.is_ready
    }

    pub fn is_suspended(&self) -> bool {
        self.is_suspended
    }

    pub fn charge_start_tick(&self) -> i32 {
        self.charge_start_tick
    }

    pub fn charge_duration(&self) -> i32 {
        self.charge_duration
    }

    pub fn charge_drain_state(&self) -> i32 {
        self.charge_drain_state
    }

    pub fn ready_tick(&self) -> i32 {
        self.ready_tick
    }

    fn should_flash_tab(&self, sw: &SuperWeaponType, current_frame: i32) -> bool {
        if self.is_suspended {
            return false;
        }
        if sw.use_charge_drain {
            if self.charge_drain_state == 0 {
                return false;
            }
        } else if !self.is_ready {
            return false;
        }

        let frames = sw.flash_sidebar_tab_frames;
        if frames == -1 {
            return true;
        }
        frames != 0 && self.ready_tick.wrapping_add(frames) > current_frame
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_charge_drain_state_for_test(&mut self, value: i32) {
        self.charge_drain_state = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_charge_duration_for_test(&mut self, value: i32) {
        self.charge_duration = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_charge_start_tick_for_test(&mut self, value: i32) {
        self.charge_start_tick = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_is_active_for_test(&mut self, value: bool) {
        self.is_active = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_is_ready_for_test(&mut self, value: bool) {
        self.is_ready = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_is_suspended_for_test(&mut self, value: bool) {
        self.is_suspended = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_ready_tick_for_test(&mut self, value: i32) {
        self.ready_tick = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_building_charge_left_for_test(&mut self, building: u64, left: i32, frame: i32) {
        if self.charge_owner == Some(building) {
            self.store_charge_timer(CdTimer::started(frame, left));
        } else if let Some(charge) = self
            .building_charges
            .iter_mut()
            .find(|charge| charge.building == building)
        {
            charge.left = left;
        }
    }

    #[inline]
    fn charge_timer(&self) -> CdTimer {
        CdTimer::from_raw(self.charge_start_tick, self.charge_duration)
    }

    #[inline]
    fn store_charge_timer(&mut self, timer: CdTimer) {
        self.charge_start_tick = timer.start_frame();
        self.charge_duration = timer.duration();
    }

    pub fn charge_remaining(&self, current_frame: i32) -> i32 {
        self.charge_timer().remaining(current_frame)
    }

    pub(crate) fn recharge_time(&self, sw: &SuperWeaponType) -> i32 {
        if self.custom_recharge_time == -1 {
            sw.recharge_time_frames
        } else {
            self.custom_recharge_time
        }
    }

    pub(crate) fn set_recharge_time(&mut self, frames: i32) {
        self.custom_recharge_time = frames;
    }

    pub(crate) fn reset_recharge_time(&mut self) {
        self.custom_recharge_time = -1;
    }

    pub(crate) fn hash_recharge_time(&self, hasher: &mut impl std::hash::Hasher) {
        if self.custom_recharge_time != -1 {
            std::hash::Hash::hash(b"super-recharge-time-v377", hasher);
            std::hash::Hash::hash(&self.custom_recharge_time, hasher);
        }
    }

    pub(crate) fn hash_grant_flags(&self, hasher: &mut impl std::hash::Hasher) {
        if self.one_time || !self.can_lose {
            std::hash::Hash::hash(b"super-grant-flags-v1", hasher);
            std::hash::Hash::hash(&self.one_time, hasher);
            std::hash::Hash::hash(&self.can_lose, hasher);
        }
    }

    pub(crate) fn hash_building_charges(&self, hasher: &mut impl std::hash::Hasher) {
        if self.charge_owner.is_some() || !self.building_charges.is_empty() {
            std::hash::Hash::hash(b"super-building-charges-v2", hasher);
            std::hash::Hash::hash(&self.charge_owner, hasher);
            std::hash::Hash::hash(&self.building_charges, hasher);
        }
    }

    pub fn ready_shots(&self) -> usize {
        usize::from(self.is_active && self.is_ready)
            + self
                .building_charges
                .iter()
                .filter(|charge| charge.left == 0)
                .count()
    }

    pub fn building_charge_remaining(&self, building: u64, current_frame: i32) -> Option<i32> {
        if self.charge_owner == Some(building) {
            return Some(self.charge_remaining(current_frame));
        }
        self.building_charges
            .iter()
            .find(|charge| charge.building == building)
            .map(|charge| charge.left)
    }

    pub fn charge_owner(&self) -> Option<u64> {
        self.charge_owner
    }

    fn store_charge_frames(&mut self, left: i32, current_frame: i32) {
        let stopped = self.charge_start_tick == -1;
        let mut timer = CdTimer::started(current_frame, left.max(0));
        if stopped {
            timer.pause(current_frame);
        }
        self.store_charge_timer(timer);
    }

    fn set_building_count(&mut self, buildings: &[u64], recharge: i32, current_frame: u32) {
        let frame = current_frame as i32;
        let recharge = recharge.max(0);
        let mut lost_owner = false;
        if let Some(owner) = self.charge_owner
            && !buildings.contains(&owner)
        {
            lost_owner = true;
            self.charge_owner = None;
            if let Some(index) = self
                .building_charges
                .iter()
                .enumerate()
                .filter(|(_, charge)| buildings.contains(&charge.building))
                .min_by_key(|(index, charge)| (charge.left, *index))
                .map(|(index, _)| index)
            {
                let promoted = self.building_charges.remove(index);
                self.charge_owner = Some(promoted.building);
                self.store_charge_frames(promoted.left, frame);
            }
        }
        let owner = self.charge_owner;
        self.building_charges.retain(|charge| {
            Some(charge.building) != owner && buildings.contains(&charge.building)
        });
        if self.charge_owner.is_none()
            && let Some(&first) = buildings.first()
        {
            self.charge_owner = Some(first);
            if lost_owner {
                self.store_charge_frames(recharge, frame);
            }
        }
        for &building in buildings {
            if Some(building) == self.charge_owner {
                continue;
            }
            if !self
                .building_charges
                .iter()
                .any(|charge| charge.building == building)
            {
                self.building_charges.push(BuildingCharge {
                    building,
                    left: recharge,
                });
            }
        }
    }

    fn step_building_charges(&mut self) {
        if self.is_active && !self.is_suspended {
            for charge in &mut self.building_charges {
                charge.left = (charge.left - 1).max(0);
            }
        }
    }

    fn next_recharge(&mut self, sw: &SuperWeaponType) -> i32 {
        let recharge = self.recharge_time(sw);
        let Some(owner) = self.charge_owner else {
            return recharge;
        };
        let Some(index) = self
            .building_charges
            .iter()
            .enumerate()
            .min_by_key(|(index, charge)| (charge.left, *index))
            .map(|(index, _)| index)
        else {

            return recharge;
        };
        let promoted = self.building_charges.remove(index);
        self.charge_owner = Some(promoted.building);
        self.building_charges.push(BuildingCharge {
            building: owner,
            left: recharge.max(0),
        });
        promoted.left
    }

    pub fn new(type_id: InternedId, owner: InternedId, frame: i32) -> Self {
        Self {
            native_unique_id: None,
            type_id,
            owner,
            is_active: false,
            is_ready: false,
            is_suspended: false,
            one_time: false,
            can_lose: true,
            charge_start_tick: frame,
            charge_duration: 0,
            custom_recharge_time: inherited_recharge_time(),
            charge_drain_state: -1,
            ready_tick: -100,
            chrono_cell: (0, 0),
            placement_anim: None,
            fade_countdown: idle_fade(),
            fade_coords: [0; 3],
            timer_place: None,
            paid_sequence: 0,
            paid_selection: None,
            ares_launch_count: 0,
            ares_charge_origin_frame: None,
            charge_owner: None,
            building_charges: Vec::new(),
        }
    }

    pub(crate) fn bind_native_identity(&mut self, id: i32) {
        assert!(
            self.native_unique_id.is_none(),
            "Super construction bound once"
        );
        self.native_unique_id = Some(id);
    }

    pub(crate) const fn native_unique_id(&self) -> Option<i32> {
        self.native_unique_id
    }

    fn arm_fade(&mut self, frames: i32, coords: [i32; 3]) {
        self.fade_countdown = frames;
        self.fade_coords = coords;
    }

    fn step_fade(&mut self) -> Option<[i32; 3]> {
        if self.fade_countdown > 0 {
            self.fade_countdown -= 1;
        }
        if self.fade_countdown != 0 {
            return None;
        }
        self.fade_countdown = idle_fade();
        Some(self.fade_coords)
    }

    pub fn fade(&self) -> (i32, [i32; 3]) {
        (self.fade_countdown, self.fade_coords)
    }

    pub(crate) fn chrono_cell(&self) -> (u16, u16) {
        self.chrono_cell
    }

    pub(crate) fn placement_anim(&self) -> Option<crate::sim::anim_class::AnimId> {
        self.placement_anim
    }

    fn apply_grant_state(
        &mut self,
        sw: &SuperWeaponType,
        rules: &RuleSet,
        current_frame: u32,
        one_time: bool,
        on_hold: bool,
    ) -> bool {
        if self.is_active {
            return false;
        }
        self.is_active = true;
        self.one_time = one_time;
        let frame = current_frame as i32;
        if !one_time && self.is_suspended && self.can_lose {
            let mut timer = self.charge_timer();
            if sw.manual_control {
                timer.pause(frame);
            } else {
                timer.resume(frame);
            }
            self.store_charge_timer(timer);
            self.is_suspended = false;
        }
        if sw.manual_control {
            let mut timer = CdTimer::started(frame, self.recharge_time(sw));
            timer.pause(frame);
            self.store_charge_timer(timer);
        } else if !self.is_ready && (!self.is_suspended || sw.pre_click) {
            self.store_charge_timer(CdTimer::started(frame, self.recharge_time(sw)));
            if sw.use_charge_drain {
                self.charge_drain_state = 0;
            }
            if rules.ares_form()
                && sw.kind.has_ares_handler()
                && let Some(metadata) = rules.super_weapon_metadata(&sw.id)
            {

                self.apply_ares_grant_charge(sw, metadata.charge(), frame);
            }
        }
        if on_hold && !one_time && !self.is_suspended && self.can_lose {
            let mut timer = self.charge_timer();
            timer.pause(frame);
            self.store_charge_timer(timer);
            self.is_suspended = true;
        }
        if one_time {
            self.set_charged(sw, current_frame);
        }
        true
    }

    fn apply_ares_grant_charge(
        &mut self,
        sw: &SuperWeaponType,
        charge: &crate::rules::superweapon_type::AresSuperWeaponCharge,
        frame: i32,
    ) {
        if charge.initial_ready && self.ares_launch_count == 0 {
            self.charge_duration = 0;
        }
        if charge.virtual_charge
            && let Some(origin) = self.ares_charge_origin_frame.filter(|origin| *origin >= 0)
        {
            self.charge_start_tick = origin;
        }

        if self.charge_start_tick != -1
            && self
                .charge_start_tick
                .wrapping_sub(frame)
                .wrapping_add(self.charge_duration)
                <= 0
        {
            self.mark_ready(frame as u32);
            if sw.use_charge_drain {
                self.charge_drain_state = 1;
            }
        }
        if self
            .ares_charge_origin_frame
            .is_none_or(|origin| origin < 0)
        {
            self.ares_charge_origin_frame = Some(frame);
        }
    }

    fn set_charged(&mut self, sw: &SuperWeaponType, current_frame: u32) {
        if !self.is_active {
            return;
        }
        self.is_ready = true;
        self.store_charge_timer(CdTimer::started(current_frame as i32, 0));
        self.ready_tick = current_frame as i32;
        if sw.use_charge_drain {
            self.charge_drain_state = 1;
        }
    }

    fn mark_ready(&mut self, frame: u32) {
        self.is_ready = true;
        self.ready_tick = frame as i32;
    }

    #[cfg(feature = "debug-tools")]
    pub(crate) fn debug_charge_full(&mut self, sw: &SuperWeaponType, frame: u32) {
        if self.is_active && !self.is_suspended && self.set_charge_percentage(100, sw, frame) {
            self.mark_ready(frame);
        }
    }

    pub(crate) fn set_charge_percentage(
        &mut self,
        percentage: i32,
        sw: &SuperWeaponType,
        current_frame: u32,
    ) -> bool {
        if !self.is_active || !(0..=100).contains(&percentage) {
            return false;
        }
        let recharge = self.recharge_time(sw);
        let scaled = (i64::from(percentage) * i64::from(recharge) * 5_368_709) / (1_i64 << 29);
        let remaining = recharge.wrapping_sub(scaled as i32);
        if remaining == 0 {
            self.is_ready = true;
        }
        self.store_charge_timer(CdTimer::started(current_frame as i32, remaining));
        true
    }

    pub fn deactivate(&mut self) {
        self.paid_selection = None;
        self.is_active = false;
        self.is_ready = false;

        self.charge_owner = None;
        self.building_charges.clear();
    }

    pub(crate) fn suspend(&mut self, on: bool, manual_control: bool, current_frame: u32) -> bool {
        if !self.is_active || self.one_time || !self.can_lose || on == self.is_suspended {
            return false;
        }
        let mut timer = self.charge_timer();
        if on || manual_control {
            timer.pause(current_frame as i32);
        } else {
            timer.resume(current_frame as i32);
        }
        self.store_charge_timer(timer);
        self.is_suspended = on;
        if on {
            self.paid_selection = None;
        }
        true
    }

    fn ares_drain_hold(&mut self, on: bool, sw: &SuperWeaponType, rules: &RuleSet, frame: u32) {
        if on {
            self.charge_drain_state = -1;
            return;
        }
        self.charge_drain_state = 0;
        if rules
            .super_weapon_metadata(&sw.id)
            .is_some_and(|metadata| metadata.charge().initial_ready)
            && self.ares_launch_count == 0
        {
            self.mark_ready(frame);
            self.charge_drain_state = 1;
        }
        if !self.is_ready {
            self.store_charge_timer(CdTimer::started(frame as i32, sw.recharge_time_frames));
        }
    }

    fn can_fire(&self, sw: &SuperWeaponType) -> bool {
        !self.is_suspended
            && if sw.use_charge_drain {
                self.charge_drain_state != 0
            } else {
                self.is_ready
            }
    }

    fn click_fire_admits(&self) -> bool {
        self.charge_start_tick != -1 && self.is_active && self.is_ready
    }

    fn finish_click_fire(&mut self, sw: &SuperWeaponType, current_frame: u32) {
        let frame = current_frame as i32;
        if !sw.post_click {
            self.is_ready = false;
        }
        if self.one_time {
            self.one_time = false;
            if self.is_active {
                self.deactivate();
            }
            return;
        }
        if sw.manual_control {
            let mut timer = CdTimer::started(frame, self.recharge_time(sw));
            timer.pause(frame);
            self.store_charge_timer(timer);
            return;
        }
        if !sw.pre_click && !sw.post_click && self.is_active && !self.is_ready && !self.is_suspended
        {
            let recharge = self.next_recharge(sw);
            self.store_charge_timer(CdTimer::started(frame, recharge));
        }
    }

    pub(super) fn stop_preclick(&mut self, sw: &SuperWeaponType, current_frame: u32) -> bool {
        if !self.is_active || self.is_ready || (self.is_suspended && !sw.pre_click) {
            return false;
        }
        let recharge = self.next_recharge(sw);
        self.store_charge_timer(CdTimer::started(current_frame as i32, recharge));
        if sw.use_charge_drain {
            self.charge_drain_state = 0;
        }
        true
    }

    fn reset(&mut self, sw: &SuperWeaponType, current_frame: u32) {
        self.paid_selection = None;
        let frame = current_frame as i32;
        let stopped = self.charge_start_tick == -1;
        self.is_ready = false;
        let mut timer = CdTimer::started(frame, self.next_recharge(sw));
        if stopped {
            timer.pause(frame);
        }
        self.store_charge_timer(timer);
    }

    fn click_charge_drain(
        &mut self,
        sw: &SuperWeaponType,
        current_frame: u32,
        ratio: NativeF64Bits,
        ares: bool,
    ) -> bool {
        use MaskedX87Chop53 as F;
        let full = self.recharge_time(sw);
        let frame = current_frame as i32;
        let remaining = self.charge_timer().remaining(frame);
        let q = F::load_f64(ratio);
        let (duration, launch) = match self.charge_drain_state {
            1 => {
                self.charge_drain_state = 2;

                (F::mul(F::load_i32(full.wrapping_sub(remaining)), q), true)
            }
            2 => {
                self.charge_drain_state = 1;

                (
                    F::sub(F::load_i32(full), F::div(F::load_i32(remaining), q)),
                    false,
                )
            }
            _ => return false,
        };

        let duration = if ares {
            F::fistp_i32_masked(duration)
        } else {
            F::ftol_i32_low_masked(duration)
        };
        self.store_charge_timer(CdTimer::started(frame, duration));
        launch
    }

    fn anim_stage(
        &self,
        sw: &SuperWeaponType,
        frame: i32,
        ratio: NativeF64Bits,
        ares: bool,
    ) -> i32 {
        use MaskedX87Chop53 as F;
        if !self.is_active {
            return 0;
        }
        if !sw.use_charge_drain && self.is_ready {
            return 54;
        }
        let full = self.recharge_time(sw);
        let remaining = self.charge_timer().remaining(frame);

        if ares && sw.use_charge_drain && self.charge_drain_state == 2 {
            use crate::util::native_x87::MaskedX87Ordering as O;
            let total = F::mul(F::load_i32(full), F::load_f64(ratio));
            let epsilon = F::load_f64(NativeF64Bits::from_bits(0.001_f64.to_bits()));
            let fraction = if F::compare(total, epsilon) == O::Greater
                || F::compare(total, F::neg(epsilon)) == O::Less
            {
                F::sub(
                    F::load_i32(1),
                    F::div(F::sub(total, F::load_i32(remaining)), total),
                )
            } else {
                F::load_i32(0)
            };
            return F::fistp_i32_masked(F::mul(fraction, F::load_i32(54))).min(54);
        }
        let fraction = if sw.use_charge_drain && self.charge_drain_state == 2 {
            let total = F::mul(F::load_i32(full), F::load_f64(ratio));
            F::sub(
                F::load_i32(1),
                F::div(F::sub(total, F::load_i32(remaining)), total),
            )
        } else {
            F::div(F::load_i32(full.wrapping_sub(remaining)), F::load_i32(full))
        };
        let stage = F::ftol_i32_low_masked(F::mul(fraction, F::load_i32(54)));

        let cap = if ares { 54 } else { 53 };
        stage.min(cap)
    }

    fn sidebar_display(
        &self,
        sw: &SuperWeaponType,
        frame: i32,
        ratio: NativeF64Bits,
        ares: bool,
    ) -> SuperWeaponDisplay {

        let status = if self.is_suspended {
            Some(SuperWeaponStatus::Hold)
        } else if sw.use_charge_drain {
            match self.charge_drain_state {
                0 => Some(SuperWeaponStatus::Charging),
                1 => Some(SuperWeaponStatus::Ready),
                2 => Some(SuperWeaponStatus::Active),
                _ => None,
            }
        } else {
            self.is_ready.then_some(SuperWeaponStatus::Ready)
        };
        SuperWeaponDisplay {
            stage: self.anim_stage(sw, frame, ratio, ares),

            draw_progress: sw.use_charge_drain || !self.is_ready,
            status,
        }
    }
}

pub(crate) fn reset_super(
    interner: &StringInterner,
    session: &ScenarioSession,
    substrate: &mut ObjectSubstrate,
    sound_events: &mut FrameChannel<SimSoundEvent>,
    super_weapons: &mut SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
    sw_type: &str,
) {
    let (Some(type_id), Some(sw)) = (interner.get(sw_type), rules.super_weapon(sw_type)) else {
        return;
    };
    if let Some(selection) = super_weapons.paid_selection(owner)
        && (selection.source == type_id || selection.destination == type_id)
    {
        Simulation::cancel_paid_super_weapon_selection(
            substrate,
            sound_events,
            super_weapons,
            rules,
            owner,
            selection,
        );
    }
    Simulation::release_super_anim(substrate, super_weapons, owner, type_id);
    let frame = session.binary_frame();
    if let Some(instance) = super_weapons.instance_mut(&owner, &type_id) {
        instance.reset(sw, frame);
    }
}

fn is_charged(
    super_weapons: &crate::sim::superweapon::SuperWeapons,
    owner: InternedId,
    sw_type: InternedId,
) -> bool {
    super_weapons
        .get(&owner)
        .and_then(|weapons| weapons.get(&sw_type))
        .is_some_and(|instance| instance.is_ready)
}

pub(crate) fn super_types_with_type(
    rules: &RuleSet,
    type_value: i32,
) -> impl Iterator<Item = &str> {
    rules
        .super_weapon_order
        .iter()
        .filter(move |name| {
            rules
                .super_weapon(name)
                .is_some_and(|sw| type_value >= 0 && sw.kind.native_index() == type_value)
        })
        .map(String::as_str)
}

pub fn first_super_type_with_action<'a>(rules: &'a RuleSet, action: &str) -> Option<&'a str> {
    rules
        .super_weapon_order
        .iter()
        .find(|name| {
            rules
                .super_weapon(name)
                .is_some_and(|sw| sw.has_action(action))
        })
        .map(String::as_str)
}

pub(crate) fn super_nearly_ready(
    interner: &StringInterner,
    super_weapons: &crate::sim::superweapon::SuperWeapons,
    binary_frame: u32,
    rules: &RuleSet,
    owner: InternedId,
    type_name: &str,
) -> bool {
    let Some(instance) = interner.get(type_name).and_then(|type_id| {
        super_weapons
            .get(&owner)
            .and_then(|weapons| weapons.get(&type_id))
    }) else {
        return false;
    };
    if !instance.is_active {
        return false;
    }
    let remaining = instance.charge_remaining(binary_frame as i32);
    let recharge = rules
        .super_weapon(type_name)
        .map_or(0, |sw| instance.recharge_time(sw));
    charge_nearly_full(
        remaining,
        recharge,
        rules.general.ai_minor_super_ready_percent,
    )
}

const ONE_F32: NativeF32Bits = NativeF32Bits::from_bits(0x3F80_0000);

pub(crate) fn charge_nearly_full(remaining: i32, recharge: i32, percent: NativeF32Bits) -> bool {
    type X = MaskedX87Chop53;
    let ratio = X::div(X::load_i32(remaining), X::load_i32(recharge));
    let threshold = X::sub(X::load_f32(ONE_F32), X::load_f32(percent));
    matches!(
        X::compare(threshold, ratio),
        MaskedX87Ordering::Greater | MaskedX87Ordering::Equal
    )
}

pub(crate) fn supers_of_kind_remaining(
    interner: &StringInterner,
    super_weapons: &crate::sim::superweapon::SuperWeapons,
    binary_frame: u32,
    rules: &RuleSet,
    owner: InternedId,
    kind_index: i32,
) -> Vec<i32> {
    let frame = binary_frame as i32;
    let weapons = super_weapons.get(&owner);
    super_types_with_type(rules, kind_index)
        .map(|name| {
            interner
                .get(name)
                .and_then(|id| weapons?.get(&id))
                .map_or(0, |inst| inst.charge_remaining(frame))
        })
        .collect()
}

fn next_timer_place(super_weapons: &SuperWeapons) -> u32 {
    super_weapons
        .iter()
        .flat_map(|(_, weapons)| weapons.values())
        .filter_map(|instance| instance.timer_place)
        .max()
        .map_or(0, |place| place + 1)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SuperTimerView {
    owner: InternedId,
    sw_type: InternedId,
    frames_left: i32,
    on_hold: bool,
    recharge_frames: i32,
    place: u32,
    is_ready: bool,
}

impl SuperTimerView {
    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(
        owner: InternedId,
        sw_type: InternedId,
        frames_left: i32,
        on_hold: bool,
        recharge_frames: i32,
        place: u32,
    ) -> Self {
        Self {
            owner,
            sw_type,
            frames_left,
            on_hold,
            recharge_frames,
            place,
            is_ready: false,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn with_ready_for_test(self, is_ready: bool) -> Self {
        Self { is_ready, ..self }
    }

    pub fn owner(self) -> InternedId {
        self.owner
    }

    pub fn sw_type(self) -> InternedId {
        self.sw_type
    }

    pub fn frames_left(self) -> i32 {
        self.frames_left
    }

    pub fn on_hold(self) -> bool {
        self.on_hold
    }

    pub fn recharge_frames(self) -> i32 {
        self.recharge_frames
    }

    pub fn place(self) -> u32 {
        self.place
    }

    pub fn is_ready(self) -> bool {
        self.is_ready
    }
}

pub fn super_timer_views(sim: &Simulation, rules: &RuleSet) -> Vec<SuperTimerView> {
    let frame = sim.session.binary_frame() as i32;
    let mut views: Vec<SuperTimerView> = sim
        .super_weapons
        .iter()
        .flat_map(|(&owner, weapons)| {
            weapons.values().filter_map(move |instance| {
                if !instance.is_active {
                    return None;
                }
                Some(SuperTimerView {
                    owner,
                    sw_type: instance.type_id,
                    frames_left: instance.charge_remaining(frame),
                    on_hold: instance.is_suspended,
                    recharge_frames: rules
                        .super_weapon(sim.interner.resolve(instance.type_id))
                        .map_or(0, |sw| instance.recharge_time(sw)),
                    place: instance.timer_place?,
                    is_ready: instance.is_ready,
                })
            })
        })
        .collect();
    views.sort_by_key(|view| view.place);
    views
}

pub(crate) fn charge_to_drain_ratio(rules: &RuleSet, sw: &SuperWeaponType) -> NativeF64Bits {
    if rules.ares_form()
        && let Some(metadata) = rules.super_weapon_metadata(&sw.id)
    {
        return metadata
            .charge()
            .charge_to_drain_ratio(rules.general.charge_to_drain_ratio);
    }
    rules.general.charge_to_drain_ratio
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuperWeaponStatus {
    Hold,
    Ready,
    Charging,
    Active,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SuperWeaponDisplay {
    pub stage: i32,
    pub draw_progress: bool,
    pub status: Option<SuperWeaponStatus>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AresCameoRefusal {

    NotReady,

    InsufficientFunds,

    CannotFire,

    ManualFireDisabled,

    Unstoppable,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SuperWeaponView {
    pub type_id: InternedId,

    pub use_ai_targeting: bool,
    pub display_name: String,
    pub progress: f32,
    pub display: SuperWeaponDisplay,
    pub is_ready: bool,
    pub is_online: bool,

    pub should_flash_tab: bool,

    pub can_fire: bool,

    pub can_afford: bool,

    pub constraints_blocked: bool,

    pub ares_refusal: Option<AresCameoRefusal>,

    pub ready_shots: usize,

    pub ares_show_cameo: bool,
}

impl SuperWeaponView {

    pub fn sidebar_enabled(&self) -> bool {
        !(self.can_fire && (!self.can_afford || self.constraints_blocked))
    }
}

pub fn superweapon_views_for_owner(
    sim: &Simulation,
    rules: &RuleSet,
    owner: &InternedId,
) -> Vec<SuperWeaponView> {
    let Some(weapons) = sim.super_weapons.get(owner) else {
        return Vec::new();
    };
    let current_frame = sim.session.binary_frame() as i32;
    let ares = rules.ares_form();
    let mut views = Vec::with_capacity(weapons.len());
    for inst in weapons.values() {
        if !inst.is_active {
            continue;
        }
        let type_id_str = sim.interner.resolve(inst.type_id);
        let Some(sw_type) = rules.super_weapon(type_id_str) else {
            continue;
        };
        let paid_source = paid_pair_source(rules, sw_type);
        let display = inst.sidebar_display(
            sw_type,
            current_frame,
            charge_to_drain_ratio(rules, sw_type),
            ares,
        );
        let native_can_fire = if paid_source.is_some() {
            sim.paid_super_weapon_selection(*owner)
                .is_some_and(|selection| selection.destination == inst.type_id)
        } else {
            inst.can_fire(sw_type)
        };

        let can_afford =
            !ares || money::can_afford(&sim.houses, *owner, financial_type(rules, sw_type));
        let constraints_blocked = ares
            && rules
                .super_weapon_metadata(type_id_str)
                .is_some_and(|metadata| {
                    let targeting = metadata.targeting();
                    targeting.use_ai_targeting()
                        && !targeting.constraints().allows_manual_fire(
                            sim.houses
                                .get(owner)
                                .map(|house| house.target_constraints_observations())
                                .unwrap_or_default(),
                        )
                });
        views.push(SuperWeaponView {
            type_id: inst.type_id,
            use_ai_targeting: rules.super_weapon_uses_ai_targeting(type_id_str),
            display_name: type_id_str.to_string(),
            progress: display.stage as f32 / 54.0,
            display,
            is_ready: inst.is_ready,
            is_online: !inst.is_suspended,
            should_flash_tab: inst.should_flash_tab(sw_type, current_frame),
            can_fire: native_can_fire,
            can_afford,
            constraints_blocked,
            ares_refusal: if ares {
                ai_fire::manual_cameo_refusal(
                    rules,
                    sw_type,
                    native_can_fire,
                    can_afford,
                    constraints_blocked,

                    sw_type.use_charge_drain
                        && inst.charge_drain_state == 2
                        && rules
                            .super_weapon_metadata(type_id_str)
                            .is_some_and(|metadata| metadata.charge().unstoppable()),
                )
            } else {
                None
            },
            ready_shots: inst.ready_shots(),
            ares_show_cameo: !ares
                || sw_type.sw_show_cameo
                || !rules
                    .super_weapon_target_policy(type_id_str)
                    .is_some_and(|policy| policy.auto_fire()),
        });
    }
    views
}

pub(crate) fn tick_house_superweapon_instances(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    effects: &mut FrameEffects<'_>,
) {
    let current_frame = sim.session.binary_frame();
    let ares = rules.ares_form();
    let human = ares
        && sim
            .houses
            .get(&owner)
            .is_some_and(|house| house.is_controlled_by_human(sim.session.rule_policy()));
    for name in &rules.super_weapon_order {
        let Some(type_id) = house_super(&sim.interner, &sim.super_weapons, owner, name) else {
            continue;
        };

        let sw = rules.super_weapon(name);
        let (fade, ready, drain_ended) = {
            let instance = sim
                .super_weapons
                .instance_mut(&owner, &type_id)
                .expect("selected retained Super");

            let fade = instance.step_fade();
            instance.step_building_charges();
            let charge_drain = sw.is_some_and(|sw| sw.use_charge_drain);
            let running = instance.is_active
                && (!instance.is_ready || charge_drain)
                && !instance.is_suspended
                && instance.charge_start_tick != -1;
            let expired = running && instance.charge_timer().expired(current_frame as i32);

            let expired = expired
                || (ares
                    && running
                    && !expired
                    && charge_drain
                    && instance.charge_drain_state == 2
                    && sw.is_some_and(|sw| {
                        let remaining = instance.charge_remaining(current_frame as i32);
                        !drain_money(
                            &mut sim.houses,
                            &mut sim.sound_events,
                            rules,
                            owner,
                            type_id,
                            sw,
                            remaining,
                            human,
                        )
                    }));

            let ready = expired && !charge_drain;
            let drain_ended = expired && charge_drain && instance.charge_drain_state == 2;
            if expired && charge_drain && !drain_ended {
                instance.charge_drain_state = 1;
                instance.is_ready = true;
            }
            if ready {
                instance.mark_ready(current_frame);
            }
            (fade, ready, drain_ended)
        };
        if drain_ended && let Some(sw) = sw {

            if ares {
                deactivate_ares_handler(sim, rules, owner, type_id, sw, true, effects);
            }
            if let Some(instance) = sim.super_weapons.instance_mut(&owner, &type_id) {
                instance.charge_drain_state = 0;
                instance.store_charge_timer(CdTimer::started(
                    current_frame as i32,
                    instance.recharge_time(sw),
                ));
            }
        }
        if let Some([x, y, z]) = fade
            && let Some(sound_id) = sw.and_then(|sw| sw.special_sound.as_deref())
        {
            let (rx, ry, sub_x, sub_y, _) =
                crate::sim::anim_class::AnimWorldCoord { x, y, z }.to_cell_sub_z();
            sim.sound_events.emit(SimSoundEvent::VocAt {
                sound_id: rules.sound_name(sound_id),
                audible_to: None,
                rx,
                ry,
                sub_x,
                sub_y,
                world_z_leptons: z,
            });
        }
        if ready {
            sim.sound_events.emit(SimSoundEvent::SuperWeaponReady {
                owner,
                sw_type: type_id,
            });
        }
    }
}

fn drain_money(
    houses: &mut Houses,
    sound_events: &mut FrameChannel<SimSoundEvent>,
    rules: &RuleSet,
    owner: InternedId,
    sw_type: InternedId,
    sw: &SuperWeaponType,
    remaining: i32,
    human: bool,
) -> bool {
    let Some((amount, delay)) = rules
        .super_weapon_metadata(&sw.id)
        .map(|metadata| metadata.charge().money_drain())
    else {
        return true;
    };
    if remaining <= 0 || amount == 0 || delay <= 0 || remaining % delay != 0 {
        return true;
    }
    if !money::can_transact(houses, owner, amount) {
        if human {
            sound_events.emit(SimSoundEvent::AresSuperWeaponDrainRefused { owner, sw_type });
        }
        return false;
    }
    money::settle(houses, owner, amount);
    true
}

pub(super) fn deactivate_ares_handler(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    typ: InternedId,
    sw: &SuperWeaponType,
    is_player: bool,
    effects: &mut FrameEffects<'_>,
) {
    if !sw.kind.has_ares_handler() {
        return;
    }
    match sw.kind {
        crate::rules::superweapon_type::SuperWeaponKind::Battery => {
            battery::deactivate(&mut sim.power_states, rules, owner, sw);
        }
        crate::rules::superweapon_type::SuperWeaponKind::Firestorm => {
            firewall::deactivate(sim, rules, owner, is_player, effects);
        }
        _ => {}
    }
    sim.raise_ares_super_event(
        owner,
        76,
        crate::sim::trigger_runtime::AresEventSource::Super(typ),
    );
    sim.apply_call_follow_ups(rules, effects);
}

pub(super) fn raise_ares_activation_events(
    call_follow_ups: &mut CallFollowUps,
    owner: InternedId,
    typ: InternedId,
    (rx, ry): (u16, u16),
) {
    use crate::sim::trigger_runtime::AresEventSource;
    let launch = AresEventSource::Launch {
        sw_type: typ,
        cell: (rx as i16, ry as i16),
    };
    raise_ares_super_event(call_follow_ups, owner, 77, launch);
    let activated = AresEventSource::Super(typ);
    raise_ares_super_event(call_follow_ups, owner, 75, activated);
}

pub(crate) fn construct_house_supers(
    interner: &mut StringInterner,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    super_weapons: &mut crate::sim::superweapon::SuperWeapons,
    binary_frame: u32,
    rules: &RuleSet,
    owner: InternedId,
    bind_native_ids: bool,
) {
    let frame = binary_frame as i32;
    let mut supers = std::collections::BTreeMap::new();
    for name in &rules.super_weapon_order {
        let type_id = interner.intern(name);
        let mut instance = SuperWeaponInstance::new(type_id, owner, frame);
        if bind_native_ids {
            let super_id = next_native_load_id(native_unique_ids_slot)
                .expect("admitted campaign native-ID cursor");
            instance.bind_native_identity(super_id);
        }
        assert!(
            supers.insert(type_id, instance).is_none(),
            "distinct Super type registry"
        );
    }
    super_weapons.install_house(owner, supers);
}

pub(crate) fn shorten_ares_firestorm_drain(
    interner: &StringInterner,
    super_weapons: &mut crate::sim::superweapon::SuperWeapons,
    binary_frame: u32,
    rules: &RuleSet,
    owner: InternedId,
    amount: i32,
) {
    let Some(type_id) = rules.super_weapon_order.iter().find_map(|name| {
        let id = house_super(interner, &*super_weapons, owner, name)?;
        rules
            .super_weapon(name)
            .is_some_and(|sw| sw.kind == crate::rules::superweapon_type::SuperWeaponKind::Firestorm)
            .then_some(id)
    }) else {
        return;
    };
    let frame = binary_frame as i32;
    if let Some(instance) = super_weapons.instance_mut(&owner, &type_id) {
        instance.shorten_for_firestorm_hit(frame, amount);
    }
}

fn house_super(
    interner: &StringInterner,
    super_weapons: &crate::sim::superweapon::SuperWeapons,
    owner: InternedId,
    name: &str,
) -> Option<InternedId> {
    let id = interner.get(name)?;
    super_weapons.get(&owner)?.contains_key(&id).then_some(id)
}

pub(crate) fn tick_active_superweapon_effects(
    sim: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    let frame = sim.session.binary_frame() as i32;
    if sim.session.lighting_mut().step_nuke_flash(frame) {

        update_lighting(
            &mut sim.session,
            &mut sim.lighting_sources,
            &sim.lightning_storm,
            &sim.psychic_dominator,
        );
    }
    let dominator = psychic_dominator::process(sim, rules, overlay_registry, frame_effects);
    let chrono = step_chrono_screen(
        &mut sim.session,
        &mut sim.lighting_sources,
        &sim.lightning_storm,
        &sim.psychic_dominator,
    );
    sim.publish_trigger_effects(chrono);
    let storm = lightning_storm::process(sim, rules, overlay_registry, frame_effects);
    if rules.ares_form() {
        unit_delivery::tick(sim, rules, overlay_registry, frame_effects);
        chronosphere::ares_tick_chrono_warps(sim, rules, overlay_registry, frame_effects);
    }
    dominator || storm
}

fn owned_live_buildings<'w>(
    entities: &'w EntityStore,
    houses: &'w Houses,
    owner: InternedId,
) -> impl Iterator<Item = &'w crate::sim::game_entity::GameEntity> {
    houses
        .get(&owner)
        .into_iter()
        .flat_map(|house| house.base_projection().buildings())
        .filter_map(|&id| entities.get(id))
        .filter(move |building| {
            building.category() == crate::map::entities::EntityCategory::Structure
                && !building.death.is_dying()
                && !building.lifecycle.in_limbo()
                && building.owner() == owner
        })
}

fn aux_building_present(
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    sw: &SuperWeaponType,
) -> bool {
    sw.aux_building
        .as_deref()
        .is_none_or(|aux| owned_building_present(interner, houses, rules, owner, aux))
}

fn owned_building_present(
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    id: &str,
) -> bool {
    use crate::map::entities::EntityCategory;
    use crate::rules::object_type::ObjectCategory;
    rules
        .object_in_category(ObjectCategory::Building, id)
        .and_then(|building| interner.get(&building.id))
        .zip(houses.get(&owner))
        .is_some_and(|(building, house)| {
            house
                .tracking()
                .active_count(EntityCategory::Structure, building)
                > 0
        })
}

pub(crate) fn super_weapon_available(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    super_weapons: &crate::sim::superweapon::SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
    name: &str,
) -> bool {
    #[cfg(not(feature = "phobos"))]
    let _ = entities;
    #[cfg(feature = "phobos")]
    if !phobos_tech_level_allows(houses, rules, owner, name) {
        return false;
    }

    let allowed = if rules.ares_form() {
        let Some(metadata) = rules.super_weapon_metadata(name) else {
            return false;
        };
        let policy = metadata.availability();
        let count = interner
            .get(name)
            .and_then(|id| super_weapons.get(&owner)?.get(&id))
            .map_or(0, |instance| instance.ares_launch_count);
        if !policy.allows_shots(count) {
            return false;
        }
        let Some(house) = houses.get(&owner) else {
            return false;
        };
        if !policy.allows_controller(house.is_controlled_by_human(session.rule_policy())) {
            return false;
        }
        if metadata
            .native_auxiliary()
            .is_some_and(|aux| !owned_building_present(interner, houses, rules, owner, aux))
        {
            return false;
        }
        let country = house
            .country()
            .map(|id| interner.resolve(id))
            .and_then(|id| rules.country_index(id))
            .map_or(0, |index| i32::from(index.0));
        policy.allows_country(country)
            && metadata.building_requirements().is_none_or(|requirements| {
                requirements.allows(|id| owned_building_present(interner, houses, rules, owner, id))
            })
    } else {
        rules
            .super_weapon(name)
            .is_some_and(|sw| aux_building_present(interner, houses, rules, owner, sw))
    };

    #[cfg(feature = "phobos")]
    let allowed = allowed && phobos_technos_allow(entities, interner, houses, rules, owner, name);

    allowed
}

#[cfg(feature = "phobos")]
fn phobos_tech_level_allows(
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    name: &str,
) -> bool {
    let Some(availability) = rules.phobos_super_weapon_metadata(name) else {
        return true;
    };
    houses
        .get(&owner)
        .is_some_and(|house| availability.allows_tech_level(house.tech_level()))
}

#[cfg(feature = "phobos")]
fn phobos_technos_allow(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    name: &str,
) -> bool {
    let Some(availability) = rules.phobos_super_weapon_metadata(name) else {
        return true;
    };
    availability
        .allows_technos(|id| owned_techno_present(entities, interner, houses, rules, owner, id))
}

#[cfg(feature = "phobos")]
fn owned_techno_present(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    id: &str,
) -> bool {
    use crate::map::entities::EntityCategory;
    use crate::rules::object_type::ObjectCategory;

    [
        (ObjectCategory::Infantry, EntityCategory::Infantry),
        (ObjectCategory::Vehicle, EntityCategory::Unit),
        (ObjectCategory::Aircraft, EntityCategory::Aircraft),
        (ObjectCategory::Building, EntityCategory::Structure),
    ]
    .into_iter()
    .any(|(object_category, entity_category)| {
        let Some(object) = rules.object_in_category(object_category, id) else {
            return false;
        };

        if object_category == ObjectCategory::Building
            && let Some(count) =
                count_owned_building_upgrades(entities, interner, houses, owner, object, rules)
        {
            return count > 0;
        }
        interner
            .get(&object.id)
            .zip(houses.get(&owner))
            .is_some_and(|(type_id, house)| {
                house
                    .tracking()
                    .count_owned_present_and_limboed(entity_category, type_id)
                    > 0
            })
    })
}

fn building_super_weapon_definitions<'r>(
    interner: &'r StringInterner,
    rules: &'r RuleSet,
    building: &'r crate::sim::game_entity::GameEntity,
    with_upgrades: bool,
) -> impl Iterator<Item = &'r str> {
    use crate::rules::object_type::ObjectCategory;
    let upgrades: &[Option<InternedId>] = if with_upgrades {
        building.building_upgrades().types()
    } else {
        &[]
    };
    interner
        .object_type(building.type_ref(), rules)
        .into_iter()
        .chain(upgrades.iter().flatten().filter_map(move |&id| {
            interner.object_type_in_category(id, ObjectCategory::Building, rules)
        }))
        .flat_map(type_super_weapons)
}

pub(crate) fn provided_supers<'r>(
    entities: &'r EntityStore,
    interner: &'r StringInterner,
    session: &'r ScenarioSession,
    houses: &'r Houses,
    super_weapons: &'r crate::sim::superweapon::SuperWeapons,
    rules: &'r RuleSet,
    building: &'r crate::sim::game_entity::GameEntity,
    with_upgrades: bool,
) -> impl Iterator<Item = &'r str> {
    let owner = building.owner();
    building_super_weapon_definitions(interner, rules, building, with_upgrades).filter(
        move |name| {
            super_weapon_available(
                entities,
                interner,
                session,
                houses,
                super_weapons,
                rules,
                owner,
                name,
            )
        },
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SuperChargeLine {

    pub super_id: InternedId,

    pub left: i32,

    pub own: bool,
}

pub fn building_super_charges(
    sim: &Simulation,
    rules: &RuleSet,
    building_id: u64,
) -> Vec<SuperChargeLine> {
    let Some(building) = sim.substrate.entities.get(building_id) else {
        return Vec::new();
    };
    let Some(object) = sim.object_type(building.type_ref(), rules) else {
        return Vec::new();
    };
    let mut supers = type_super_weapons(object).peekable();
    if supers.peek().is_none() {
        return Vec::new();
    }
    let Some(held) = sim.super_weapons.get(&building.owner()) else {
        return Vec::new();
    };
    let frame = sim.session.binary_frame() as i32;
    let draws_all = sim.session.current_house().is_none_or(|house| {
        sim.house_alliances()
            .is_allied(&sim.interner, house, building.owner())
    });
    supers
        .filter_map(|name| {
            let id = sim.interner.get(name)?;
            let instance = held.get(&id)?;

            if !instance.is_active() && instance.charge_duration() <= 0 {
                return None;
            }
            if !draws_all && instance.timer_place.is_none() {
                return None;
            }

            let own = instance.building_charge_remaining(building_id, frame);
            Some(SuperChargeLine {
                super_id: id,
                left: own.unwrap_or_else(|| instance.charge_remaining(frame)),
                own: own.is_some(),
            })
        })
        .collect()
}

pub(crate) fn type_super_weapons(
    object: &crate::rules::object_type::ObjectType,
) -> impl Iterator<Item = &str> {
    let primary = [
        object.super_weapon.as_deref(),
        object.super_weapon2.as_deref(),
    ]
    .into_iter()
    .flatten();
    primary.chain(object.additional_super_weapons().iter().map(String::as_str))
}

fn building_has_super_weapon(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    super_weapons: &crate::sim::superweapon::SuperWeapons,
    rules: &RuleSet,
    building: &crate::sim::game_entity::GameEntity,
    sw_id: &str,
) -> bool {
    building_super_weapon_definitions(interner, rules, building, true)
        .any(|name| name.eq_ignore_ascii_case(sw_id))
        && super_weapon_available(
            entities,
            interner,
            session,
            houses,
            super_weapons,
            rules,
            building.owner(),
            sw_id,
        )
}

pub(crate) fn first_available_building_super<'a>(
    entities: &'a EntityStore,
    interner: &'a StringInterner,
    session: &'a ScenarioSession,
    houses: &'a Houses,
    super_weapons: &'a crate::sim::superweapon::SuperWeapons,
    rules: &RuleSet,
    building: &crate::sim::game_entity::GameEntity,
) -> Option<&'a SuperWeaponInstance> {
    let name = provided_supers(
        entities,
        interner,
        session,
        houses,
        super_weapons,
        rules,
        building,
        false,
    )
    .next()?;
    let id = interner.get(name)?;
    super_weapons.get(&building.owner())?.get(&id)
}

pub(super) fn ares_launch_data_type(
    interner: &StringInterner,
    houses: &Houses,
    super_weapons: &crate::sim::superweapon::SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
    typ: InternedId,
) -> InternedId {
    use crate::rules::superweapon_type::AresSuperWeaponFlags as F;
    let post_click = rules
        .super_weapon(interner.resolve(typ))
        .is_some_and(|sw| sw.kind.ares_flags().has(F::POST_CLICK));
    if !post_click {
        return typ;
    }
    let last = houses.get(&owner).map(|house| house.ares_last_super());
    last.filter(|&index| index > 0)
        .and_then(|index| rules.super_weapon_order.get(index as usize))
        .and_then(|name| interner.get(name))
        .filter(|data| {
            super_weapons
                .get(&owner)
                .is_some_and(|weapons| weapons.contains_key(data))
        })
        .unwrap_or(typ)
}

pub(super) fn ares_post_click_source<'r>(
    houses: &Houses,
    rules: &'r RuleSet,
    owner: InternedId,
) -> Option<(&'r str, &'r SuperWeaponType)> {
    let index = houses.get(&owner)?.ares_last_super();
    let name = rules.super_weapon_order.get(usize::try_from(index).ok()?)?;
    Some((name.as_str(), rules.super_weapon(name)?))
}

fn finish_ares_launch(
    interner: &StringInterner,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &mut crate::sim::superweapon::SuperWeapons,
    binary_frame: u32,
    rules: &RuleSet,
    owner: InternedId,
    typ: InternedId,
    cell: (u16, u16),
) {
    use crate::rules::superweapon_type::AresSuperWeaponFlags as F;
    let frame = binary_frame as i32;
    let flags = rules
        .super_weapon(interner.resolve(typ))
        .map_or(F::NONE, |sw| sw.kind.ares_flags());

    if let Some(instance) = super_weapons.instance_mut(&owner, &typ) {
        instance.record_ares_launch(frame);
    }
    let data = ares_launch_data_type(interner, &*houses, &*super_weapons, rules, owner, typ);
    let recheck = super_weapons
        .get(&owner)
        .and_then(|weapons| weapons.get(&data))
        .is_some_and(|instance| {
            instance.one_time
                || rules
                    .super_weapon_metadata(interner.resolve(data))
                    .is_some_and(|metadata| {
                        !metadata
                            .availability()
                            .allows_shots(instance.ares_launch_count)
                    })
        });

    if recheck && let Some(house) = houses.get_mut(&owner) {
        house.request_tech_recheck();
    }

    let auto_fire = rules
        .super_weapon_target_policy(interner.resolve(data))
        .is_some_and(|policy| policy.auto_fire());
    if !flags.has(F::POST_CLICK)
        && !auto_fire
        && let Some(index) = rules.super_weapon_index(interner.resolve(data))
        && let Some(house) = houses.get_mut(&owner)
    {
        house.remember_ares_last_super(index as i32);
    }

    let [x, y, z] = deck_coords(terrain, cell);
    sounds.emit(SimSoundEvent::SuperWeaponLaunched {
        owner,
        sw_type: typ,
        world: crate::sim::components::DriveCoord { x, y, z }.into(),
    });

    if !flags.has(F::NO_EVA) {
        sounds.emit(SimSoundEvent::AresSuperWeaponActivatedEva { sw_type: data });
    }
}

#[derive(Default)]
struct SuperProviders {

    provided: std::collections::BTreeSet<InternedId>,

    online: std::collections::BTreeSet<InternedId>,

    charging: std::collections::BTreeSet<InternedId>,
}

fn provider_supers(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    super_weapons: &crate::sim::superweapon::SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
) -> SuperProviders {
    let mut providers = SuperProviders::default();

    let ares = rules.ares_form();
    if ares {
        if session.is_observer_house(owner) {
            return providers;
        }
        for name in &rules.super_weapon_order {
            if rules
                .super_weapon_metadata(name)
                .is_some_and(|metadata| metadata.availability().always_granted())
                && super_weapon_available(
                    entities,
                    interner,
                    session,
                    houses,
                    super_weapons,
                    rules,
                    owner,
                    name,
                )
                && let Some(id) = interner.get(name)
            {
                providers.provided.insert(id);
                providers.online.insert(id);
                providers.charging.insert(id);
            }
        }
    }
    for building in owned_live_buildings(entities, houses, owner) {

        let powered = building.building_online()
            && (!ares
                || (building.emp_remaining() <= 0
                    && ares_is_operated(entities, interner, building.stable_id(), rules)));
        let charging = ares && powered && !building.is_warped_out() && {
            use crate::sim::mission::MissionType::{Construction, Selling};
            ![
                building.mission.current().known(),
                building.mission.queued().known(),
            ]
            .iter()
            .any(|mission| matches!(mission, Some(Construction | Selling)))
        };
        for name in provided_supers(
            entities,
            interner,
            session,
            houses,
            super_weapons,
            rules,
            building,
            ares,
        ) {
            if let Some(id) = interner.get(name) {
                providers.provided.insert(id);
                if powered {
                    providers.online.insert(id);
                }
                if charging {
                    providers.charging.insert(id);
                }
            }
        }
    }
    providers
}

pub(crate) fn recheck_owned_supers_on_building_destruction(
    sim: &mut Simulation,
    rules: &RuleSet,
    building: u64,
    effects: &mut FrameEffects<'_>,
    game_active: bool,
) {
    if !game_active {
        return;
    }
    let Some(owner) = sim.substrate.entities.get(building).and_then(|entity| {
        provided_supers(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            &sim.super_weapons,
            rules,
            entity,
            false,
        )
        .next()
        .map(|_| entity.owner())
    }) else {
        return;
    };
    update_owned_supers(sim, rules, owner, effects);
}

pub(crate) fn update_owned_supers(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    effects: &mut FrameEffects<'_>,
) {
    let paid_before = sim.paid_super_weapon_selection(owner);
    let Some(house) = sim.houses.get(&owner) else {
        return;
    };
    let defeated = house.is_defeated();
    let ares = rules.ares_form();
    let low_power = sim
        .power_states
        .get(&owner)
        .is_some_and(|state| state.low_power());
    let providers = provider_supers(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        &sim.super_weapons,
        rules,
        owner,
    );
    for name in &rules.super_weapon_order {
        let Some(type_id) = house_super(&sim.interner, &sim.super_weapons, owner, name) else {
            continue;
        };
        let Some(sw) = rules.super_weapon(name) else {
            continue;
        };
        let allowed = sim.session.game_options().super_weapons || !sw.disableable_from_shell;
        let frame = sim.session.binary_frame();
        let instance = sim
            .super_weapons
            .instance_mut(&owner, &type_id)
            .expect("selected retained Super");
        let hold = super_hold(
            instance,
            sw,
            defeated,
            allowed,
            providers.provided.contains(&type_id),
            !low_power && providers.online.contains(&type_id),
            providers.charging.contains(&type_id),
            ares,
        );
        let draining = sw.use_charge_drain && instance.charge_drain_state == 2;
        let ending = match hold {
            SuperHold::Unchanged => continue,
            SuperHold::Deactivate => {
                instance.deactivate();
                true
            }
            SuperHold::Suspend(on) => {
                if !instance.suspend(on, sw.manual_control, frame) {
                    continue;
                }
                on
            }
        };

        if ares && draining && ending {
            deactivate_ares_handler(sim, rules, owner, type_id, sw, false, effects);
        }
        if ares
            && sw.use_charge_drain
            && let SuperHold::Suspend(on) = hold
            && let Some(instance) = sim.super_weapons.instance_mut(&owner, &type_id)
        {
            instance.ares_drain_hold(on, sw, rules, frame);
        }
        sim.houses.request_house_tech_tree_recheck(owner);
        sim.sound_events
            .emit(SimSoundEvent::SuperWeaponStatusChanged {
                owner,
                sw_type: type_id,
            });
    }
    if let Some(selection) = paid_before
        && sim.paid_super_weapon_selection(owner) != Some(selection)
    {
        Simulation::release_super_anim(
            &mut sim.substrate,
            &mut sim.super_weapons,
            owner,
            selection.source,
        );
        sim.sound_events
            .emit(SimSoundEvent::SuperWeaponStatusChanged {
                owner,
                sw_type: selection.destination,
            });
    }
    sync_building_charges(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        &mut sim.super_weapons,
        rules,
        owner,
    );
}

fn sync_building_charges(
    entities: &EntityStore,
    string_interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    super_weapons: &mut crate::sim::superweapon::SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
) {
    let mut buildings: std::collections::BTreeMap<InternedId, Vec<u64>> = Default::default();
    for building in owned_live_buildings(entities, houses, owner) {
        if !string_interner
            .object_type(building.type_ref(), rules)
            .is_some_and(|object| object.super_weapon_per_building)
        {
            continue;
        }
        for name in provided_supers(
            entities,
            string_interner,
            session,
            houses,
            &*super_weapons,
            rules,
            building,
            false,
        ) {
            if let Some(id) = string_interner.get(name) {
                buildings.entry(id).or_default().push(building.stable_id());
            }
        }
    }
    let interner = string_interner;
    let frame = session.binary_frame();
    for (type_id, instance) in super_weapons.house_instances_mut(&owner) {
        let Some(sw) = rules.super_weapon(interner.resolve(*type_id)) else {
            continue;
        };
        let stacks = instance.is_active
            && !instance.one_time
            && !sw.manual_control
            && !sw.use_charge_drain
            && !sw.post_click;
        let recharge = instance.recharge_time(sw);
        if stacks {
            let ids = buildings.get(type_id).cloned().unwrap_or_default();
            instance.set_building_count(&ids, recharge, frame);
        } else {
            instance.set_building_count(&[], recharge, frame);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SuperHold {
    Unchanged,
    Deactivate,

    Suspend(bool),
}

pub(super) fn super_hold(
    instance: &SuperWeaponInstance,
    sw: &SuperWeaponType,
    defeated: bool,
    allowed: bool,
    provided: bool,
    powered_online: bool,
    charging: bool,
    ares: bool,
) -> SuperHold {
    if !instance.is_active {
        SuperHold::Unchanged
    } else if !defeated && (!instance.can_lose || instance.one_time) {

        SuperHold::Unchanged
    } else if defeated || !allowed || !provided {
        SuperHold::Deactivate
    } else if ares {

        SuperHold::Suspend(if sw.is_powered {
            !powered_online
        } else {
            !charging
        })
    } else if powered_online {
        SuperHold::Suspend(false)
    } else if sw.is_powered {
        SuperHold::Suspend(true)
    } else {
        SuperHold::Unchanged
    }
}

pub(crate) fn grant_provided_supers(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    power_states: &PowerStates,
    super_weapons: &mut crate::sim::superweapon::SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
) {
    let Some(house) = houses.get(&owner) else {
        return;
    };
    if house.is_defeated() {
        return;
    }
    let ares = rules.ares_form();

    let low_power = power_states
        .get(&owner)
        .is_some_and(|state| state.low_power());
    let providers = provider_supers(
        &substrate.entities,
        interner,
        session,
        houses,
        &*super_weapons,
        rules,
        owner,
    );
    for name in &rules.super_weapon_order {
        let Some(type_id) = house_super(interner, &*super_weapons, owner, name) else {
            continue;
        };
        if !providers.provided.contains(&type_id) {
            continue;
        }
        let Some(sw) = rules.super_weapon(name) else {
            continue;
        };
        if !session.game_options().super_weapons && sw.disableable_from_shell {
            continue;
        }

        let low_power = if ares {
            !(providers.online.contains(&type_id) && !(low_power && sw.is_powered))
        } else {
            low_power
        };
        grant_super(
            interner,
            session,
            &mut *substrate,
            houses,
            &mut *super_weapons,
            rules,
            owner,
            type_id,
            false,
            low_power,
        );
    }
    sync_building_charges(
        &substrate.entities,
        interner,
        session,
        houses,
        super_weapons,
        rules,
        owner,
    );
}

fn grant_super(
    interner: &StringInterner,
    session: &ScenarioSession,
    substrate: &mut ObjectSubstrate,
    houses: &Houses,
    super_weapons: &mut SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
    type_id: InternedId,
    one_time: bool,
    on_hold: bool,
) -> bool {
    let Some(house) = houses.get(&owner) else {
        return false;
    };
    let passive = house.multiplay_passive();
    let Some(sw) = rules.super_weapon(interner.resolve(type_id)) else {
        return false;
    };
    let place = next_timer_place(super_weapons);
    let Some(instance) = super_weapons.instance_mut(&owner, &type_id) else {
        return false;
    };
    if !instance.apply_grant_state(sw, rules, session.binary_frame(), one_time, on_hold) {
        return false;
    }
    instance.timer_place = (sw.show_timer && !passive).then_some(place);
    if !sw.manual_control {
        Simulation::release_super_anim(substrate, super_weapons, owner, type_id);
    }
    true
}

pub(crate) fn spy_grant_super(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    power_states: &PowerStates,
    super_weapons: &mut crate::sim::superweapon::SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
    type_id: InternedId,
    permanent: bool,
) -> bool {
    let Some(sw) = rules.super_weapon(interner.resolve(type_id)) else {
        return false;
    };
    let on_hold = sw.is_powered
        && power_states
            .get(&owner)
            .is_some_and(|state| state.has_low_power());
    let granted = grant_super(
        interner,
        session,
        &mut *substrate,
        houses,
        &mut *super_weapons,
        rules,
        owner,
        type_id,
        !permanent,
        on_hold,
    );
    if granted
        && permanent
        && let Some(instance) = super_weapons.instance_mut(&owner, &type_id)
    {
        instance.can_lose = false;
    }
    granted
}

pub(crate) fn trigger_grant_super(
    interner: &StringInterner,
    session: &ScenarioSession,
    substrate: &mut ObjectSubstrate,
    houses: &Houses,
    super_weapons: &mut SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
    type_id: InternedId,
    one_time: bool,
) -> bool {
    if !super_weapons
        .get(&owner)
        .is_some_and(|weapons| weapons.contains_key(&type_id))
    {
        return false;
    }
    grant_super(
        interner,
        session,
        substrate,
        houses,
        super_weapons,
        rules,
        owner,
        type_id,
        one_time,
        false,
    );
    if !one_time {
        super_weapons
            .instance_mut(&owner, &type_id)
            .unwrap()
            .can_lose = false;
    }
    true
}

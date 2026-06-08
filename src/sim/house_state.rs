use std::collections::{BTreeMap, BTreeSet};

use crate::map::playfield::local_to_packed_cell;
use crate::rules::object_type::ObjectCategory;
use crate::rules::rule_policy::RulePolicy;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::economy::Economy;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::snapshot::retired_driver::{Discarded, SavedDriverPolicy};
use crate::sim::timer::CdTimer;
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};

#[repr(i32)]
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    Default,
)]
pub enum HouseDifficulty {
    Hard = 0,
    #[default]
    Normal = 1,
    Easy = 2,
}

impl HouseDifficulty {

    pub const fn from_native(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::Hard),
            1 => Some(Self::Normal),
            2 => Some(Self::Easy),
            _ => None,
        }
    }

    pub const fn table_index(self) -> usize {
        self as usize
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct HouseDifficultyBiases {
    firepower: NativeF64Bits,
    ground_speed: NativeF64Bits,
    air_speed: NativeF64Bits,
    armor: NativeF64Bits,
    rof: NativeF64Bits,
    cost: NativeF64Bits,
    build_time: NativeF64Bits,
    repair_delay: NativeF64Bits,
    build_delay: NativeF64Bits,
}

impl Default for HouseDifficultyBiases {
    fn default() -> Self {
        Self {
            firepower: NativeF64Bits::ONE,
            ground_speed: NativeF64Bits::ONE,
            air_speed: NativeF64Bits::ONE,
            armor: NativeF64Bits::ONE,
            rof: NativeF64Bits::ONE,
            cost: NativeF64Bits::ONE,
            build_time: NativeF64Bits::ONE,
            repair_delay: NativeF64Bits::from_bits(0),
            build_delay: NativeF64Bits::from_bits(0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
struct NativeHouseConstruction {
    unique_id: i32,
    attack_timer: CdTimer,
    initial_attack_delay: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
struct HouseScenarioParameters {
    edge: i32,
    ratio_team_aircraft: i32,
    ratio_team_infantry: i32,
    ratio_team_units: i32,
}

impl Default for HouseScenarioParameters {
    fn default() -> Self {
        Self {
            edge: -1,
            ratio_team_aircraft: 75,
            ratio_team_infantry: 75,
            ratio_team_units: 75,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CountryCostMults(pub [NativeF32Bits; 5]);

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct CountrySpeedMults([NativeF32Bits; 3]);

impl Default for CountrySpeedMults {
    fn default() -> Self {
        Self([NativeF32Bits::ONE; 3])
    }
}

impl Default for CountryCostMults {
    fn default() -> Self {
        Self([NativeF32Bits::ONE; 5])
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum HouseOutcomeKind {
    Victory,
    Defeat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct HouseOutcomeState {
    pub kind: HouseOutcomeKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HouseStrategyEmergencyState {
    mode: i32,
    all_to_hunt_bias: bool,
    last_building_attack_frame: i32,
    #[serde(default = "last_attacker_house_index_default")]
    last_attacker_house_index: i32,

    #[serde(default)]
    ai_fire_sale_delay_timer: Option<CdTimer>,
}

impl std::hash::Hash for HouseStrategyEmergencyState {
    fn hash<H: std::hash::Hasher>(&self, hasher: &mut H) {
        self.mode.hash(hasher);
        self.all_to_hunt_bias.hash(hasher);
        self.last_building_attack_frame.hash(hasher);
        self.last_attacker_house_index.hash(hasher);

        if let Some(timer) = self.ai_fire_sale_delay_timer {
            b"phobos-ai-fire-sale-delay-v1".hash(hasher);
            timer.hash(hasher);
        }
    }
}

const fn last_attacker_house_index_default() -> i32 {
    -1
}

fn no_super_index() -> i32 {
    -1
}

pub(crate) const fn strategy_timer_at_construction() -> CdTimer {
    CdTimer::started(0, 0)
}

pub(crate) const fn enemy_search_timer_at_construction() -> CdTimer {
    CdTimer::started(0, 0)
}

pub(crate) const fn eva_funds_timer_at_construction() -> CdTimer {
    CdTimer::started(0, 1)
}

impl Default for HouseStrategyEmergencyState {
    fn default() -> Self {
        Self {
            mode: 0,
            all_to_hunt_bias: false,
            last_building_attack_frame: 0,
            last_attacker_house_index: last_attacker_house_index_default(),
            ai_fire_sale_delay_timer: None,
        }
    }
}

impl HouseStrategyEmergencyState {
    pub(crate) const fn mode(&self) -> i32 {
        self.mode
    }

    pub(crate) const fn all_to_hunt_bias(&self) -> bool {
        self.all_to_hunt_bias
    }

    pub const fn last_building_attack_frame(&self) -> i32 {
        self.last_building_attack_frame
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn last_attacker_house_index(&self) -> i32 {
        self.last_attacker_house_index
    }

    pub(crate) fn advance(
        &mut self,
        current_frame: i32,
        mut available_wallet: impl FnMut() -> i32,
    ) -> bool {
        const LOW_WALLET_THRESHOLD: i32 = 25;
        const ATTACK_SUPPRESSION_FRAMES: i32 = 900;
        if self.mode == 4 {
            return true;
        }

        if self.mode == 0 && available_wallet() < LOW_WALLET_THRESHOLD {
            self.mode = 1;
        }
        if self.mode == 1 && available_wallet() >= LOW_WALLET_THRESHOLD {
            self.mode = 0;
        }

        let deadline = self
            .last_building_attack_frame
            .wrapping_add(ATTACK_SUPPRESSION_FRAMES);
        if self.mode == 3 {
            if deadline < current_frame {
                self.mode = 0;
            }
        } else if current_frame < deadline {
            self.mode = 3;
        }

        false
    }

    pub(crate) const fn ai_fire_sale_delay_timer(&self) -> Option<CdTimer> {
        self.ai_fire_sale_delay_timer
    }

    pub(crate) fn start_ai_fire_sale_delay(&mut self, frame: i32, delay: i32) {
        self.ai_fire_sale_delay_timer = Some(CdTimer::started(frame, delay));
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_mode_for_test(&mut self, mode: i32) {
        self.mode = mode;
    }

    pub(crate) fn set_state_four(&mut self) {
        self.mode = 4;
    }

    pub(crate) fn set_all_to_hunt_bias(&mut self) {
        self.all_to_hunt_bias = true;
    }

    pub(crate) fn note_building_attack(&mut self, current_frame: i32) {
        self.last_building_attack_frame = current_frame;
    }

    pub(crate) fn note_building_attacker(&mut self, attacker_house_index: i32) {
        self.last_attacker_house_index = attacker_house_index;
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct BaseReservationState {
    min_x: i32,
    min_y: i32,
    width: i32,
    height: i32,

    perimeter_cells: Vec<u32>,
}

impl BaseReservationState {
    fn update_axis(minimum: &mut i32, span: &mut i32, incoming_start: i32, incoming_span: i32) {

        if *minimum == 0 {
            *minimum = incoming_start;
        }
        if incoming_start < *minimum {
            *span = span.wrapping_add(minimum.wrapping_sub(incoming_start));
            *minimum = incoming_start;
        }
        if incoming_start.wrapping_add(incoming_span) > minimum.wrapping_add(*span) {
            *span = incoming_start
                .wrapping_sub(*minimum)
                .wrapping_add(incoming_span);
        }
    }

    pub(crate) fn update_bounds(&mut self, start_x: i32, start_y: i32, width: i32, height: i32) {
        Self::update_axis(&mut self.min_x, &mut self.width, start_x, width);
        Self::update_axis(&mut self.min_y, &mut self.height, start_y, height);
    }

    pub(crate) fn commit_perimeter_expansion(&mut self, bounds: (i32, i32, i32, i32)) {
        (self.min_x, self.min_y, self.width, self.height) = bounds;
    }

    pub(crate) fn append_perimeter_cell_if_absent(&mut self, packed_cell: u32) {
        if !self.perimeter_cells.contains(&packed_cell) {
            self.perimeter_cells.push(packed_cell);
        }
    }

    pub(crate) fn remove_perimeter_cell(&mut self, packed_cell: u32) {
        if let Some(index) = self
            .perimeter_cells
            .iter()
            .position(|candidate| *candidate == packed_cell)
        {

            self.perimeter_cells.remove(index);
        }
    }

    pub(crate) fn bounds(&self) -> (i32, i32, i32, i32) {
        (self.min_x, self.min_y, self.width, self.height)
    }

    pub(crate) fn perimeter_cells(&self) -> &[u32] {
        &self.perimeter_cells
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HouseAiActivationLatches {
    pub production: bool,
    pub autocreate_allowed: bool,
    pub ai_triggers_active: bool,
    pub auto_base_building: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct SpyGains {

    third_tech: bool,

    soviet_tech: bool,

    allied_tech: bool,

    veteran_infantry: bool,

    veteran_units: bool,

    #[serde(default)]
    naval_veterancy: bool,

    #[serde(default)]
    aircraft_veterancy: bool,

    #[serde(default)]
    building_veterancy: bool,
}

impl std::hash::Hash for SpyGains {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.third_tech.hash(state);
        self.soviet_tech.hash(state);
        self.allied_tech.hash(state);
        self.veteran_infantry.hash(state);
        self.veteran_units.hash(state);
        if self.naval_veterancy || self.aircraft_veterancy || self.building_veterancy {
            b"ares-spy-veterancy-v1".hash(state);
            self.naval_veterancy.hash(state);
            self.aircraft_veterancy.hash(state);
            self.building_veterancy.hash(state);
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AresSpyVeterancy {
    pub(crate) infantry: bool,
    pub(crate) units: bool,
    pub(crate) naval: bool,
    pub(crate) aircraft: bool,
    pub(crate) buildings: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
struct LastBuiltTypes([i32; 4]);

impl Default for LastBuiltTypes {
    fn default() -> Self {
        Self([-1; 4])
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum HouseUiName {

    #[default]
    TypeName,

    Computer,

    Handle(String),

    Csf(String),
}

impl HouseUiName {

    pub const CAPACITY_UTF16: usize = 20;

    pub fn handle(name: &str) -> Self {
        Self::Handle(Self::bounded(name))
    }

    pub fn bounded(text: &str) -> String {
        let mut units = 0;
        text.chars()
            .take_while(|c| {
                units += c.len_utf16();
                units <= Self::CAPACITY_UTF16
            })
            .collect()
    }
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct HouseState {

    name: InternedId,

    #[serde(default)]
    native_scenario_name: Option<String>,

    #[serde(default)]
    ui_name: HouseUiName,

    #[serde(default)]
    left_game: bool,
    #[serde(default)]
    native_construction: Option<NativeHouseConstruction>,
    #[serde(default)]
    scenario_parameters: HouseScenarioParameters,

    #[serde(default)]
    initial_techno_records: Vec<(InternedId, (i16, i16))>,

    #[serde(default)]
    allow_win_tags: i32,

    #[serde(default)]
    allow_win_timer: CdTimer,

    side_index: i32,

    country: Option<InternedId>,

    #[serde(default)]
    permanent_factory_plans: Vec<crate::rules::ruleset::CountryIdx>,

    is_human: bool,

    #[serde(default)]
    player_control: bool,

    #[serde(default)]
    difficulty: HouseDifficulty,

    #[serde(default)]
    personality: Option<u16>,

    #[serde(default)]
    difficulty_biases: HouseDifficultyBiases,

    #[serde(default)]
    multiplay_passive: bool,

    #[serde(default, rename = "command_driven")]
    retired_controller: Discarded<bool>,
    #[serde(default, rename = "driver_policy")]
    retired_policy: Discarded<SavedDriverPolicy>,

    #[serde(default)]
    country_cost_mults: CountryCostMults,

    #[serde(default)]
    country_speed_mults: CountrySpeedMults,

    is_defeated: bool,

    #[serde(default)]
    to_die: bool,

    #[serde(default)]
    civilians_evacuated: bool,

    has_won: bool,

    has_lost: bool,

    #[serde(default)]
    map_is_clear: bool,

    #[serde(default)]
    spy_sat_active: bool,

    #[serde(default)]
    initial_sight_refresh_pending: bool,

    #[serde(default)]
    tracking: crate::sim::house_tracking::HouseTracking,

    #[serde(default)]
    tech_recheck: bool,

    #[serde(default)]
    self_heal_infantry: i32,

    #[serde(default)]
    self_heal_units: i32,

    base_center: Option<(u16, u16)>,
    #[serde(default)]
    base_projection: crate::sim::world::HouseBaseState,

    #[serde(default)]
    alternate_base_center: (u16, u16),

    #[serde(default)]
    build_const_order: Vec<u64>,

    #[serde(default)]
    base_plan: crate::sim::base_plan::BasePlanState,

    #[serde(default)]
    base_plan_center: (u16, u16),

    #[serde(default)]
    base_reservation: BaseReservationState,

    tech_level: i32,

    current_iq: i32,

    #[serde(default)]
    authored_iq: i32,

    #[serde(default)]
    grudge_scores: BTreeMap<InternedId, i32>,

    #[serde(default)]
    scouted_houses: BTreeSet<InternedId>,

    #[serde(default)]
    enemy_house: Option<InternedId>,

    waypoint_edge: u8,

    stats: MatchStatistics,

    #[serde(default)]
    building_capture_notified: bool,

    #[serde(default)]
    last_built_types: LastBuiltTypes,

    #[serde(default)]
    produced_type_counts: [BTreeMap<i32, i32>; 4],

    #[serde(default)]
    lost_building: Option<u64>,

    #[serde(default)]
    spy_gains: SpyGains,

    #[serde(default)]
    ares_academies: Vec<u64>,

    #[serde(default)]
    ares_reverse_engineered: Vec<crate::rules::superweapon_type::TechnoTypeReference>,

    #[serde(default)]
    ares_stolen_tech: u32,

    #[serde(default = "no_super_index")]
    ares_last_super: i32,

    #[serde(default)]
    ares_degrades: Option<bool>,

    #[serde(default)]
    powered_unit_centers: i32,

    #[serde(default)]
    discovered_by_current_house: bool,

    economy: Economy,

    #[serde(default)]
    strategy_emergency: HouseStrategyEmergencyState,

    #[serde(default = "strategy_timer_at_construction")]
    strategy_timer: CdTimer,

    #[serde(default = "enemy_search_timer_at_construction")]
    enemy_search_timer: CdTimer,

    #[serde(default)]
    team_creation: crate::sim::ai_team_creation::HouseTeamCreation,

    #[serde(default)]
    ai_activation: HouseAiActivationLatches,

    #[serde(default)]
    ai_production: crate::sim::ai_base_building::HouseAiProduction,

    #[serde(default)]
    ai_unit_choices: crate::sim::ai_unit_choice::HouseAiUnitChoices,

    #[serde(default)]
    harvester_no_ore: bool,

    #[serde(default = "eva_funds_timer_at_construction")]
    eva_funds_timer: CdTimer,

    #[serde(default)]
    eva_low_power_guard: bool,

    #[serde(default)]
    repair_start_latch: bool,

    repair_latch_timer: CdTimer,

    #[serde(default)]
    spatial_threat: crate::sim::house_threat::HouseSpatialThreat,
    #[serde(default)]
    super_weapon_targets: HouseSuperWeaponTargets,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct HouseSuperWeaponTargets {

    nuke_target: (u16, u16),

    #[serde(default)]
    emp_target: (u16, u16),

    #[serde(default)]
    preferred_target: (u16, u16),

    defense_cell: (u16, u16),

    defense_frame: i32,

    #[serde(default = "default_super_target_kind")]
    preferred_kind: i32,
}

const fn default_super_target_kind() -> i32 {
    1
}

impl Default for HouseSuperWeaponTargets {
    fn default() -> Self {
        Self {
            nuke_target: (0, 0),
            emp_target: (0, 0),
            preferred_target: (0, 0),
            defense_cell: (0, 0),
            defense_frame: -100,
            preferred_kind: default_super_target_kind(),
        }
    }
}

const ANGER_DECAY_PERIOD_FRAMES: i32 = 100;

impl HouseState {

    pub(crate) fn decay_anger_scores(&mut self, house_order: &[InternedId], current_frame: i32) {
        if current_frame % ANGER_DECAY_PERIOD_FRAMES != 0 {
            return;
        }
        for &peer in house_order {
            if peer == self.name {
                continue;
            }
            if let Some(score) = self.grudge_scores.get_mut(&peer)
                && *score > 1
            {
                *score = score.wrapping_sub(1);
            }
        }
    }

    pub(crate) fn set_alternate_base(&mut self, cell: (u16, u16)) {
        self.alternate_base_center = cell;
    }

    pub(crate) fn clear_alternate_base(&mut self) {
        self.alternate_base_center = (0, 0);
    }

    pub(crate) fn anchor_base_plan(&mut self, cell: (u16, u16)) {
        self.base_plan_center = cell;
    }

    pub(crate) fn install_scenario_iq(&mut self, iq: i32) {
        self.current_iq = iq;
        self.authored_iq = iq;
    }

    pub(crate) fn stamp_computer_iq(&mut self, max_iq_levels: i32) {
        self.current_iq = max_iq_levels;
    }

    pub(crate) fn assign_enemy(&mut self, enemy: Option<InternedId>) {
        self.enemy_house = enemy;
    }

    pub(crate) fn forget_enemy(&mut self) {
        self.enemy_house = None;
    }

    pub(crate) fn add_anger(&mut self, peer: InternedId, delta: i32) {
        if delta != 0 || self.grudge_scores.contains_key(&peer) {
            let score = self.grudge_scores.entry(peer).or_insert(0);
            *score = score.wrapping_add(delta);
        }
    }

    pub(crate) fn has_scouted_house(&self, peer: InternedId) -> bool {
        self.scouted_houses.contains(&peer)
    }

    pub(crate) fn mark_scouted_house(&mut self, peer: InternedId, order: &[InternedId]) {
        if peer != self.name && order.contains(&peer) {
            self.scouted_houses.insert(peer);
        }
    }

    pub(crate) fn hash_scouted_houses(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        if !self.scouted_houses.is_empty() {
            b"house-scout-marks-v1".hash(hasher);
            self.scouted_houses.hash(hasher);
        }
    }

    pub(crate) fn retain_eva_nag_state(&mut self, funds_timer: CdTimer, low_power_guard: bool) {
        self.eva_funds_timer = funds_timer;
        self.eva_low_power_guard = low_power_guard;
    }

    pub(crate) fn note_harvester_no_ore(&mut self) {
        self.harvester_no_ore = true;
    }

    pub(crate) fn mark_defeated(&mut self) {
        self.is_defeated = true;
    }

    pub(crate) fn mark_map_clear(&mut self) {
        self.map_is_clear = true;
    }

    pub(crate) fn mark_map_shrouded(&mut self) {
        self.map_is_clear = false;
    }

    pub(crate) fn resolve_multiplay_passive(
        &mut self,
        rules: &crate::rules::ruleset::RuleSet,
        country: Option<&str>,
    ) {
        self.multiplay_passive = resolve_multiplay_passive(rules, country);
    }

    pub fn make_multiplay_passive(&mut self) {
        self.multiplay_passive = true;
    }

    pub(crate) fn assign_player_control(&mut self, controlled: bool) {
        self.player_control = controlled;
    }

    pub(crate) fn make_campaign_player(&mut self) {
        self.is_human = true;
        self.player_control = true;
    }

    pub(crate) fn admit_campaign_role(&mut self) {
        self.is_human = true;
    }

    pub(crate) fn assign_waypoint_edge(&mut self, edge: u8) {
        self.waypoint_edge = edge;
    }

    pub(crate) fn latch_repair_start(&mut self) {
        self.repair_start_latch = true;
    }

    pub(crate) fn arm_repair_latch(&mut self, now: i32, duration: i32) {
        self.repair_latch_timer.start(now, duration);
    }

    pub(crate) fn restart_strategy_timer(&mut self, frame: i32, delay: i32) {
        self.strategy_timer.start(frame, delay);
    }

    pub(crate) fn initialize_enemy_search_timer(
        &mut self,
        frame: i32,
        general: &crate::rules::ruleset::GeneralRules,
    ) {
        if !self.is_human() && !self.multiplay_passive() {
            self.enemy_search_timer
                .start(frame, self.difficulty_value(general.ai_hate_delays()));
        }
    }

    pub(crate) fn record_spy_sat(&mut self, active: bool) {
        self.spy_sat_active = active;
    }

    pub(crate) fn append_build_const(&mut self, stable_id: u64) -> bool {
        if self.build_const_order.contains(&stable_id) {
            return false;
        }
        self.build_const_order.push(stable_id);
        true
    }

    pub(crate) fn remove_build_const(&mut self, stable_id: u64) {
        if let Some(index) = self
            .build_const_order
            .iter()
            .position(|&id| id == stable_id)
        {
            self.build_const_order.remove(index);
        }
    }

    pub(crate) fn base_radius(&self) -> i32 {
        self.base_projection.radius()
    }

    pub(crate) fn set_base_center(&mut self, cell: (u16, u16)) {
        self.base_center = Some(cell);
    }

    pub(crate) fn retain_base_geometry(&mut self, primary: Option<(u16, u16)>, radius: i32) {
        self.base_center = primary;
        self.base_projection.retain_radius(radius);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_base_geometry_for_test(&mut self, primary: Option<(u16, u16)>, radius: i32) {
        self.retain_base_geometry(primary, radius);
    }

    pub(crate) fn cost_factors(&self) -> crate::rules::ruleset::HouseCostFactors {
        crate::rules::ruleset::HouseCostFactors {
            country: self.country_cost_mults.0,
            factory_plant: self.base_projection.factory_plant_factors(),
        }
    }

    pub(super) fn tracking_mut(
        &mut self,
        _: crate::sim::house_tracking::TrackingWrite,
    ) -> &mut crate::sim::house_tracking::HouseTracking {
        &mut self.tracking
    }

    pub(crate) fn base_projection_mut(&mut self) -> &mut crate::sim::world::HouseBaseState {
        &mut self.base_projection
    }

    pub(crate) fn economy_mut(&mut self) -> &mut Economy {
        &mut self.economy
    }

    pub(crate) fn team_creation_mut(
        &mut self,
    ) -> &mut crate::sim::ai_team_creation::HouseTeamCreation {
        &mut self.team_creation
    }

    pub(crate) fn ai_production_mut(
        &mut self,
    ) -> &mut crate::sim::ai_base_building::HouseAiProduction {
        &mut self.ai_production
    }

    pub(crate) fn ai_unit_choices_mut(
        &mut self,
    ) -> &mut crate::sim::ai_unit_choice::HouseAiUnitChoices {
        &mut self.ai_unit_choices
    }

    pub(crate) fn base_plan_mut(&mut self) -> &mut crate::sim::base_plan::BasePlanState {
        &mut self.base_plan
    }

    pub(crate) fn base_reservation_mut(&mut self) -> &mut BaseReservationState {
        &mut self.base_reservation
    }

    pub(crate) fn strategy_emergency_mut(&mut self) -> &mut HouseStrategyEmergencyState {
        &mut self.strategy_emergency
    }

    pub(crate) fn stats_mut(&mut self) -> &mut MatchStatistics {
        &mut self.stats
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_side_index_for_test(&mut self, value: i32) {
        self.side_index = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_country_for_test(&mut self, value: Option<InternedId>) {
        self.country = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_is_human_for_test(&mut self, value: bool) {
        self.is_human = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_player_control_for_test(&mut self, value: bool) {
        self.player_control = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_difficulty_for_test(&mut self, value: HouseDifficulty) {
        self.difficulty = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_multiplay_passive_for_test(&mut self, value: bool) {
        self.multiplay_passive = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_ui_name_for_test(&mut self, name: HouseUiName) {
        self.ui_name = name;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_is_defeated_for_test(&mut self, value: bool) {
        self.is_defeated = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_map_is_clear_for_test(&mut self, value: bool) {
        self.map_is_clear = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_spy_sat_active_for_test(&mut self, value: bool) {
        self.spy_sat_active = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_base_center_for_test(&mut self, value: Option<(u16, u16)>) {
        self.base_center = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_alternate_base_center_for_test(&mut self, value: (u16, u16)) {
        self.alternate_base_center = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_build_const_order_for_test(&mut self, value: Vec<u64>) {
        self.build_const_order = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_base_plan_center_for_test(&mut self, value: (u16, u16)) {
        self.base_plan_center = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_tech_level_for_test(&mut self, value: i32) {
        self.tech_level = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_current_iq_for_test(&mut self, value: i32) {
        self.current_iq = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_authored_iq_for_test(&mut self, value: i32) {
        self.authored_iq = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_enemy_house_for_test(&mut self, value: Option<InternedId>) {
        self.enemy_house = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_waypoint_edge_for_test(&mut self, value: u8) {
        self.waypoint_edge = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_strategy_timer_for_test(&mut self, value: CdTimer) {
        self.strategy_timer = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_harvester_no_ore_for_test(&mut self, value: bool) {
        self.harvester_no_ore = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_eva_funds_timer_for_test(&mut self, value: CdTimer) {
        self.eva_funds_timer = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_eva_low_power_guard_for_test(&mut self, value: bool) {
        self.eva_low_power_guard = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_repair_start_latch_for_test(&mut self, value: bool) {
        self.repair_start_latch = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_repair_latch_timer_for_test(&mut self, value: CdTimer) {
        self.repair_latch_timer = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_tracking_for_test(&mut self, value: crate::sim::house_tracking::HouseTracking) {
        self.tracking = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_stats_for_test(&mut self, value: MatchStatistics) {
        self.stats = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_economy_for_test(&mut self, value: Economy) {
        self.economy = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn economy_mut_for_test(&mut self) -> &mut Economy {
        &mut self.economy
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn tracking_mut_for_test(&mut self) -> &mut crate::sim::house_tracking::HouseTracking {
        &mut self.tracking
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn build_const_order_mut_for_test(&mut self) -> &mut Vec<u64> {
        &mut self.build_const_order
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn grudge_scores_mut_for_test(&mut self) -> &mut BTreeMap<InternedId, i32> {
        &mut self.grudge_scores
    }

    pub const fn name(&self) -> InternedId {
        self.name
    }

    pub const fn side_index(&self) -> i32 {
        self.side_index
    }

    pub const fn country(&self) -> Option<InternedId> {
        self.country
    }

    pub(crate) fn permanent_factory_plans(&self) -> &[crate::rules::ruleset::CountryIdx] {
        &self.permanent_factory_plans
    }

    pub(crate) fn acquire_factory_plan(&mut self, country: crate::rules::ruleset::CountryIdx) {
        if !self.permanent_factory_plans.contains(&country) {
            self.permanent_factory_plans.push(country);
        }
    }

    pub(crate) fn read_scenario_factory_plan(
        &mut self,
        country: Option<crate::rules::ruleset::CountryIdx>,
    ) {
        if let Some(country) = country {
            self.permanent_factory_plans.push(country);
        }
    }

    pub const fn is_human(&self) -> bool {
        self.is_human
    }

    pub const fn player_control(&self) -> bool {
        self.player_control
    }

    pub const fn difficulty(&self) -> HouseDifficulty {
        self.difficulty
    }

    pub const fn personality(&self) -> Option<u16> {
        self.personality
    }

    pub const fn set_personality(&mut self, personality: Option<u16>) {
        self.personality = personality;
    }

    pub(crate) fn apply_commander_strategy(
        &mut self,
        definition: &crate::rules::personality::PersonalityDef,
        general: &crate::rules::ruleset::GeneralRules,
        array_index: i32,
        frame: i32,
    ) {
        use crate::rules::personality::{NEUTRAL_WEIGHT_PERCENT, scale_team_delay};
        self.team_creation
            .set_trigger_ratio(definition.trigger_ratio);
        if definition.team_delay_percent == NEUTRAL_WEIGHT_PERCENT {
            return;
        }

        let delay = self.difficulty_value(&general.team_delays);
        let delay = scale_team_delay(delay, definition.team_delay_percent)
            .wrapping_add(array_index.wrapping_mul(175));
        self.team_creation.restart(frame, delay);
    }

    pub const fn multiplay_passive(&self) -> bool {
        self.multiplay_passive
    }

    pub const fn country_cost_mults(&self) -> CountryCostMults {
        self.country_cost_mults
    }

    pub const fn is_defeated(&self) -> bool {
        self.is_defeated
    }

    pub const fn map_is_clear(&self) -> bool {
        self.map_is_clear
    }

    pub const fn civilians_evacuated(&self) -> bool {
        self.civilians_evacuated
    }

    pub(crate) fn mark_civilians_evacuated(&mut self) {
        self.civilians_evacuated = true;
    }

    pub const fn spy_sat_active(&self) -> bool {
        self.spy_sat_active
    }

    pub(crate) const fn initial_sight_refresh_pending(&self) -> bool {
        self.initial_sight_refresh_pending
    }

    pub(super) fn take_initial_sight_refresh(&mut self) -> bool {
        std::mem::take(&mut self.initial_sight_refresh_pending)
    }

    pub const fn tracking(&self) -> &crate::sim::house_tracking::HouseTracking {
        &self.tracking
    }

    pub const fn base_center(&self) -> Option<(u16, u16)> {
        self.base_center
    }

    pub(crate) const fn base_projection(&self) -> &crate::sim::world::HouseBaseState {
        &self.base_projection
    }

    pub const fn alternate_base_center(&self) -> (u16, u16) {
        self.alternate_base_center
    }

    pub fn build_const_order(&self) -> &[u64] {
        &self.build_const_order
    }

    pub const fn base_plan(&self) -> &crate::sim::base_plan::BasePlanState {
        &self.base_plan
    }

    pub const fn base_plan_center(&self) -> (u16, u16) {
        self.base_plan_center
    }

    pub const fn base_reservation(&self) -> &BaseReservationState {
        &self.base_reservation
    }

    pub const fn tech_level(&self) -> i32 {
        self.tech_level
    }

    pub const fn current_iq(&self) -> i32 {
        self.current_iq
    }

    pub const fn authored_iq(&self) -> i32 {
        self.authored_iq
    }

    pub const fn grudge_scores(&self) -> &BTreeMap<InternedId, i32> {
        &self.grudge_scores
    }

    pub const fn enemy_house(&self) -> Option<InternedId> {
        self.enemy_house
    }

    pub const fn waypoint_edge(&self) -> u8 {
        self.waypoint_edge
    }

    pub const fn stats(&self) -> &MatchStatistics {
        &self.stats
    }

    pub const fn economy(&self) -> &Economy {
        &self.economy
    }

    pub(crate) fn available_storage(&self) -> i32 {
        self.tracking
            .storage_capacity()
            .wrapping_sub(self.economy.ares_storage().house_store().total_amount())
    }

    pub const fn strategy_emergency(&self) -> &HouseStrategyEmergencyState {
        &self.strategy_emergency
    }

    pub const fn strategy_timer(&self) -> &CdTimer {
        &self.strategy_timer
    }

    pub(crate) const fn enemy_search_timer(&self) -> &CdTimer {
        &self.enemy_search_timer
    }

    pub const fn team_creation(&self) -> &crate::sim::ai_team_creation::HouseTeamCreation {
        &self.team_creation
    }

    pub const fn ai_production(&self) -> &crate::sim::ai_base_building::HouseAiProduction {
        &self.ai_production
    }

    pub const fn ai_unit_choices(&self) -> &crate::sim::ai_unit_choice::HouseAiUnitChoices {
        &self.ai_unit_choices
    }

    pub const fn harvester_no_ore(&self) -> bool {
        self.harvester_no_ore
    }

    pub const fn eva_funds_timer(&self) -> &CdTimer {
        &self.eva_funds_timer
    }

    pub const fn eva_low_power_guard(&self) -> bool {
        self.eva_low_power_guard
    }

    pub const fn repair_start_latch(&self) -> bool {
        self.repair_start_latch
    }

    pub const fn repair_latch_timer(&self) -> &CdTimer {
        &self.repair_latch_timer
    }

    pub(crate) fn initialize_scenario_name(&mut self, name: &str) {
        assert!(
            self.native_scenario_name.is_none(),
            "fresh House name installed once"
        );
        self.native_scenario_name = Some(
            name.split('\0')
                .next()
                .unwrap_or_default()
                .chars()
                .take(20)
                .collect(),
        );
    }

    pub fn native_scenario_name(&self) -> Option<&str> {
        self.native_scenario_name.as_deref()
    }

    pub fn ui_name(&self) -> &HouseUiName {
        &self.ui_name
    }

    pub(crate) fn set_ui_name(&mut self, name: HouseUiName) {
        self.ui_name = name;
    }

    pub fn left_game(&self) -> bool {
        self.left_game
    }

    pub(crate) fn mark_left_game(&mut self) {
        self.left_game = true;
    }

    pub(crate) fn validate_scenario_name(&self) -> Result<(), &'static str> {
        if self.native_scenario_name.as_ref().is_some_and(|name| {
            name.contains('\0')
                || name.chars().count() > 20
                || name.chars().any(|c| u32::from(c) > 255)
        }) {
            return Err("House native name exceeds its terminated20-byte storage");
        }
        if let HouseUiName::Handle(name) = &self.ui_name
            && name.encode_utf16().count() > HouseUiName::CAPACITY_UTF16
        {
            return Err("House UI name exceeds its terminated 20-character storage");
        }
        Ok(())
    }

    pub(crate) fn record_built_type(&mut self, category: ObjectCategory, type_index: i32) {
        self.last_built_types.0[category as usize] = type_index;
    }

    pub(crate) fn last_built_type_index(&self, category: ObjectCategory) -> i32 {
        self.last_built_types.0[category as usize]
    }

    pub(crate) fn record_scored_production(&mut self, category: ObjectCategory, type_index: i32) {
        assert!(type_index >= 0, "produced Type must have a registry index");
        let items = &mut self.produced_type_counts[category as usize];
        let count = items.entry(type_index).or_default();
        *count = count.wrapping_add(1);
        if *count == 0 {
            items.remove(&type_index);
        }
        self.stats.record_built();
    }

    pub fn produced_total(
        &self,
        rules: &crate::rules::ruleset::RuleSet,
        category: ObjectCategory,
        naval: bool,
    ) -> i64 {
        self.produced_type_counts[category as usize]
            .iter()
            .filter(|&(&index, _)| {
                rules
                    .type_array_at(category, index)
                    .is_some_and(|object| object.naval == naval)
            })
            .map(|(_, &count)| i64::from(count))
            .sum()
    }

    pub fn produced_count(&self, category: ObjectCategory, type_index: i32) -> i32 {
        self.produced_type_counts[category as usize]
            .get(&type_index)
            .copied()
            .unwrap_or(0)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_produced_count_for_test(
        &mut self,
        category: ObjectCategory,
        type_index: i32,
        count: i32,
    ) {
        assert!(type_index >= 0);
        let items = &mut self.produced_type_counts[category as usize];
        if count == 0 {
            items.remove(&type_index);
        } else {
            items.insert(type_index, count);
        }
        self.stats.built = self
            .produced_type_counts
            .iter()
            .flat_map(|items| items.values())
            .fold(0_u32, |total, &item| total.wrapping_add(item as u32));
    }

    pub(crate) fn hash_production_history(&self, hasher: &mut impl std::hash::Hasher) {
        if self
            .produced_type_counts
            .iter()
            .any(|items| !items.is_empty())
        {
            std::hash::Hash::hash(b"house-produced-type-counts-v1", hasher);
            std::hash::Hash::hash(&self.produced_type_counts, hasher);
        }
    }

    pub(crate) fn validate_production_history(&self) -> Result<(), &'static str> {
        let mut total = 0_u32;
        for items in &self.produced_type_counts {
            for (&index, &count) in items {
                if index < 0 || count == 0 {
                    return Err("produced items require nonnegative indices and nonzero counts");
                }
                total = total.wrapping_add(count as u32);
            }
        }
        if total != self.stats.built() {
            return Err("Built total disagrees with produced type history");
        }
        Ok(())
    }

    pub(crate) fn retain_initial_techno(&mut self, type_id: InternedId, cell: (i16, i16)) {
        self.initial_techno_records.push((type_id, cell));
    }

    pub(crate) fn initial_techno_record_count(&self) -> usize {
        self.initial_techno_records.len()
    }

    pub(crate) fn initial_techno_record(&self, index: usize) -> Option<(InternedId, (i16, i16))> {
        self.initial_techno_records.get(index).copied()
    }

    pub(crate) fn hash_initial_records(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        if !self.initial_techno_records.is_empty() {
            b"house-initial-techno-records-v1".hash(hasher);
            self.initial_techno_records.hash(hasher);
        }
    }

    pub(crate) fn register_allow_win_tag_type(&mut self) {
        self.allow_win_tags = self.allow_win_tags.wrapping_add(1);
    }

    pub(crate) fn removed_allow_win_tag(&mut self, frame: i32) {
        if self.allow_win_tags != 0 {
            self.allow_win_tags = self.allow_win_tags.wrapping_sub(1);
        }
        self.allow_win_timer.start(frame, 60);
    }

    pub(crate) fn hash_allow_win_tags(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        if self.allow_win_tags != 0 || self.allow_win_timer != CdTimer::default() {
            b"house-allow-win-tags-v1".hash(hasher);
            self.allow_win_tags.hash(hasher);
            self.allow_win_timer.hash(hasher);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn allow_win_tag_state(&self) -> (i32, CdTimer) {
        (self.allow_win_tags, self.allow_win_timer)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn supply_allow_win_tag_state(&mut self, count: i32, timer: CdTimer) {
        self.allow_win_tags = count;
        self.allow_win_timer = timer;
    }

    pub(crate) fn bind_native_construction(
        &mut self,
        unique_id: i32,
        computer_difficulty: HouseDifficulty,
        frame: i32,
        raw_timer_draw: u32,
        attack_delay: f64,
    ) {
        use crate::util::native_x87::MaskedX87Chop53 as X;
        assert!(
            self.native_construction.is_none(),
            "House construction bound once"
        );
        let delay = X::ftol_i32_low_masked(X::mul(
            X::load_i32(raw_timer_draw as i32),
            X::load_f64(NativeF64Bits::from_bits(attack_delay.to_bits())),
        ));
        self.difficulty = computer_difficulty;
        self.native_construction = Some(NativeHouseConstruction {
            unique_id,
            attack_timer: CdTimer::started(frame, delay),
            initial_attack_delay: delay,
        });
    }

    pub fn native_unique_id(&self) -> Option<i32> {
        self.native_construction
            .map(|construction| construction.unique_id)
    }

    pub(crate) fn initialize_scenario_parameters(
        &mut self,
        read: crate::map::houses::ScenarioHouseParameters,
        campaign_player_difficulty: Option<HouseDifficulty>,
        general: Option<&crate::rules::ruleset::GeneralRules>,
    ) {
        self.tech_level = read.tech_level;
        self.scenario_parameters = HouseScenarioParameters {
            edge: read.edge,
            ratio_team_aircraft: read.ratio_team_aircraft,
            ratio_team_infantry: read.ratio_team_infantry,
            ratio_team_units: read.ratio_team_units,
        };
        self.economy.initialize_scenario_credits(
            read.credits,
            campaign_player_difficulty,
            general.map_or(0, |g| g.campaign_money_delta_easy),
            general.map_or(0, |g| g.campaign_money_delta_hard),
        );
    }

    pub const fn authored_edge(&self) -> i32 {
        self.scenario_parameters.edge
    }

    pub const fn scenario_team_ratios(&self) -> [i32; 3] {
        [
            self.scenario_parameters.ratio_team_aircraft,
            self.scenario_parameters.ratio_team_infantry,
            self.scenario_parameters.ratio_team_units,
        ]
    }

    pub(crate) fn set_aircraft_team_ratio(&mut self, value: i32) {
        self.scenario_parameters.ratio_team_aircraft = value;
    }

    pub(crate) fn set_infantry_team_ratio(&mut self, value: i32) {
        self.scenario_parameters.ratio_team_infantry = value;
    }

    pub(crate) fn set_unit_team_ratio(&mut self, value: i32) {
        self.scenario_parameters.ratio_team_units = value;
    }

    pub(crate) fn hash_scenario_parameters(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        if self.scenario_parameters != HouseScenarioParameters::default() {
            b"house-scenario-parameters-v1".hash(hasher);
            self.scenario_parameters.hash(hasher);
        }
        if self.economy.scenario_credits() != 0 {
            b"house-scenario-credits-v1".hash(hasher);
            self.economy.scenario_credits().hash(hasher);
        }
        if let Some(degrades) = self.ares_degrades {
            b"ares-house-degrades-v1".hash(hasher);
            degrades.hash(hasher);
        }
    }

    pub(crate) fn hash_native_construction(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        if let Some(name) = &self.native_scenario_name {
            b"house-native-scenario-name-v1".hash(hasher);
            name.hash(hasher);
        }
        if let Some(construction) = self.native_construction {
            b"house-native-construction-v1".hash(hasher);
            construction.hash(hasher);
        }
    }

    pub fn native_attack_timer(&self) -> Option<(CdTimer, i32)> {
        self.native_construction
            .map(|construction| (construction.attack_timer, construction.initial_attack_delay))
    }

    pub fn self_heal_infantry(&self) -> i32 {
        self.self_heal_infantry
    }

    pub fn self_heal_units(&self) -> i32 {
        self.self_heal_units
    }

    pub(crate) fn grant_self_heal(&mut self, infantry: i32, units: i32) {
        self.self_heal_infantry = self.self_heal_infantry.wrapping_add(infantry);
        self.self_heal_units = self.self_heal_units.wrapping_add(units);
    }

    pub(crate) fn revoke_self_heal(&mut self, infantry: i32, units: i32) {
        self.self_heal_infantry = self.self_heal_infantry.wrapping_sub(infantry).max(0);
        self.self_heal_units = self.self_heal_units.wrapping_sub(units).max(0);
    }

    pub(crate) fn nuke_target(&self) -> (u16, u16) {
        self.super_weapon_targets.nuke_target
    }

    pub(crate) fn set_nuke_target(&mut self, cell: (u16, u16)) {
        self.super_weapon_targets.nuke_target = cell;
    }

    pub(crate) fn emp_target(&self) -> (u16, u16) {
        self.super_weapon_targets.emp_target
    }

    pub(crate) fn aim_emp_cannons(&mut self, cell: (u16, u16)) {
        self.super_weapon_targets.emp_target = cell;
    }

    pub(crate) fn preferred_super_weapon_target_kind(&self) -> i32 {
        self.super_weapon_targets.preferred_kind
    }

    pub(crate) fn set_preferred_super_weapon_target_kind(&mut self, value: i32) {
        self.super_weapon_targets.preferred_kind = value;
    }

    pub(crate) fn preferred_super_weapon_target(&self) -> (u16, u16) {
        self.super_weapon_targets.preferred_target
    }

    pub(crate) fn set_preferred_super_weapon_target(&mut self, cell: (u16, u16)) {
        self.super_weapon_targets.preferred_target = cell;
    }

    pub(crate) fn clear_preferred_super_weapon_target(&mut self) {
        self.super_weapon_targets.preferred_target = (0, 0);
    }

    pub(crate) fn super_weapon_defense(&self) -> ((u16, u16), i32) {
        (
            self.super_weapon_targets.defense_cell,
            self.super_weapon_targets.defense_frame,
        )
    }

    pub fn target_constraints_observations(
        &self,
    ) -> crate::rules::superweapon_targeting::HouseTargetingObservations {
        crate::rules::superweapon_targeting::HouseTargetingObservations {
            has_enemy: self.enemy_house.is_some(),
            offensive_cell: self.super_weapon_targets.preferred_target,
        }
    }

    pub(crate) fn alert_super_weapon_defense(&mut self, cell: (u16, u16), frame: i32) {
        self.super_weapon_targets.defense_cell = cell;
        self.super_weapon_targets.defense_frame = frame;
    }

    pub(crate) fn clear_super_weapon_defense(&mut self) {
        self.super_weapon_targets.defense_cell = (0, 0);
        self.super_weapon_targets.defense_frame = -100;
    }

    pub(crate) fn hash_super_weapon_targets(&self, hasher: &mut impl std::hash::Hasher) {
        let cells = &self.super_weapon_targets;
        let default = HouseSuperWeaponTargets::default();
        if cells.nuke_target != default.nuke_target
            || cells.defense_cell != default.defense_cell
            || cells.defense_frame != default.defense_frame
        {
            std::hash::Hash::hash(b"house-super-weapon-cells-v1", hasher);

            std::hash::Hash::hash(&cells.nuke_target, hasher);
            std::hash::Hash::hash(&cells.defense_cell, hasher);
            std::hash::Hash::hash(&cells.defense_frame, hasher);
        }
        if cells.preferred_kind != default.preferred_kind {
            std::hash::Hash::hash(b"house-super-target-kind-v1", hasher);
            std::hash::Hash::hash(&cells.preferred_kind, hasher);
        }
        if cells.preferred_target != default.preferred_target {
            std::hash::Hash::hash(b"house-preferred-super-target-v377", hasher);
            std::hash::Hash::hash(&cells.preferred_target, hasher);
        }
        if cells.emp_target != default.emp_target {
            std::hash::Hash::hash(b"house-emp-target-v1", hasher);
            std::hash::Hash::hash(&cells.emp_target, hasher);
        }
    }

    pub(crate) fn notify_building_capture(&mut self) {
        self.building_capture_notified = true;
    }

    pub(crate) fn building_capture_notified(&self) -> bool {
        self.building_capture_notified
    }

    pub(crate) fn record_lost_building(&mut self, building: u64) {
        self.lost_building = Some(building);
    }

    pub(crate) fn forget_lost_building(&mut self, building: u64) -> bool {
        let named = self.lost_building == Some(building);
        if named {
            self.lost_building = None;
        }
        named
    }

    pub(crate) fn lost_building(&self) -> Option<u64> {
        self.lost_building
    }



    pub(crate) fn request_tech_recheck(&mut self) {
        self.tech_recheck = true;
    }

    pub(crate) fn take_tech_recheck(&mut self) -> bool {
        std::mem::take(&mut self.tech_recheck)
    }

    pub(crate) fn tech_recheck_pending(&self) -> bool {
        self.tech_recheck
    }

    pub(crate) fn steal_tech(&mut self, planning_side: i32) {
        match planning_side {
            0 => self.spy_gains.allied_tech = true,
            1 => self.spy_gains.soviet_tech = true,
            _ => self.spy_gains.third_tech = true,
        }
        self.request_tech_recheck();
    }

    pub(crate) fn has_stolen_tech_for(&self, obj: &crate::rules::object_type::ObjectType) -> bool {
        (!obj.requires_stolen_allied_tech || self.spy_gains.allied_tech)
            && (!obj.requires_stolen_soviet_tech || self.spy_gains.soviet_tech)
            && (!obj.requires_stolen_third_tech || self.spy_gains.third_tech)
    }

    pub fn grant_veteran_infantry(&mut self) {
        self.spy_gains.veteran_infantry = true;
        self.request_tech_recheck();
    }

    pub fn grant_veteran_units(&mut self) {
        self.spy_gains.veteran_units = true;
        self.request_tech_recheck();
    }

    pub(crate) fn grant_ares_spy_veterancy(&mut self, gains: AresSpyVeterancy) -> bool {
        let gains_any = gains != AresSpyVeterancy::default();
        let spy = &mut self.spy_gains;
        spy.veteran_infantry |= gains.infantry;
        spy.veteran_units |= gains.units;
        spy.naval_veterancy |= gains.naval;
        spy.aircraft_veterancy |= gains.aircraft;
        spy.building_veterancy |= gains.buildings;
        if gains_any {
            self.request_tech_recheck();
        }
        gains_any
    }

    pub fn naval_veterancy(&self) -> bool {
        self.spy_gains.naval_veterancy
    }

    pub fn aircraft_veterancy(&self) -> bool {
        self.spy_gains.aircraft_veterancy
    }

    pub fn building_veterancy(&self) -> bool {
        self.spy_gains.building_veterancy
    }

    pub fn veteran_infantry(&self) -> bool {
        self.spy_gains.veteran_infantry
    }

    pub fn veteran_units(&self) -> bool {
        self.spy_gains.veteran_units
    }

    pub(crate) fn gain_powered_center(&mut self) -> i32 {
        self.powered_unit_centers = self.powered_unit_centers.wrapping_add(1);
        self.powered_unit_centers
    }

    pub(crate) fn lose_powered_center(&mut self) -> i32 {
        self.powered_unit_centers = self.powered_unit_centers.wrapping_sub(1);
        self.powered_unit_centers
    }

    pub(crate) fn has_powered_center(&self) -> bool {
        self.powered_unit_centers > 0
    }

    pub(crate) fn hash_powered_unit_centers(&self, hasher: &mut impl std::hash::Hasher) {
        if self.powered_unit_centers != 0 {
            std::hash::Hash::hash(b"house-powered-unit-centers-v1", hasher);
            std::hash::Hash::hash(&self.powered_unit_centers, hasher);
        }
    }

    pub(crate) fn hash_spy_gains(&self, hasher: &mut impl std::hash::Hasher) {
        if self.spy_gains != SpyGains::default() {
            std::hash::Hash::hash(b"house-spy-gains-v1", hasher);
            std::hash::Hash::hash(&self.spy_gains, hasher);
        }

        if !self.ares_academies.is_empty() {
            std::hash::Hash::hash(b"ares-house-academies-v1", hasher);
            std::hash::Hash::hash(&self.ares_academies, hasher);
        }

        if !self.ares_reverse_engineered.is_empty() {
            std::hash::Hash::hash(b"ares-house-reverse-engineered-v1", hasher);
            std::hash::Hash::hash(&self.ares_reverse_engineered, hasher);
        }

        if self.ares_stolen_tech != 0 {
            std::hash::Hash::hash(b"ares-house-stolen-tech-v1", hasher);
            std::hash::Hash::hash(&self.ares_stolen_tech, hasher);
        }
    }

    pub(crate) fn steal_ares_tech(&mut self, bits: u32) {
        self.ares_stolen_tech |= bits;
        self.request_tech_recheck();
    }

    pub(crate) fn has_ares_stolen_techs(&self, required: u32) -> bool {
        self.ares_stolen_tech & required == required
    }

    pub(crate) fn record_ares_reverse_engineered(
        &mut self,
        reversed: &crate::rules::superweapon_type::TechnoTypeReference,
    ) -> bool {
        if self.ares_reverse_engineered.contains(reversed) {
            return false;
        }
        self.ares_reverse_engineered.push(reversed.clone());
        true
    }

    pub(crate) fn has_ares_reverse_engineered(
        &self,
        category: crate::rules::object_type::ObjectCategory,
        id: &str,
    ) -> bool {
        self.ares_reverse_engineered
            .iter()
            .any(|kind| kind.category == category && kind.id == id)
    }

    pub(crate) fn undo_ares_reverse_engineering(&mut self) {
        self.ares_reverse_engineered.clear();
        self.request_tech_recheck();
    }

    pub(crate) fn update_ares_academy(&mut self, building: u64, added: bool) {
        let listed = self.ares_academies.iter().position(|&id| id == building);
        match (added, listed) {
            (true, None) => self.ares_academies.push(building),
            (false, Some(index)) => {
                self.ares_academies.remove(index);
            }
            _ => {}
        }
    }

    pub(crate) fn ares_academies(&self) -> &[u64] {
        &self.ares_academies
    }

    pub(crate) fn ares_last_super(&self) -> i32 {
        self.ares_last_super
    }

    pub(crate) fn remember_ares_last_super(&mut self, index: i32) {
        self.ares_last_super = index;
    }

    pub(crate) fn read_ares_degrades(&mut self, section: &crate::rules::ini_parser::IniSection) {
        self.ares_degrades = section.read_ares_nullable_bool("Degrades", self.ares_degrades);
    }

    pub(crate) fn ares_degrades(&self, country_degrades: Option<bool>) -> bool {
        self.ares_degrades
            .or(country_degrades)
            .unwrap_or(!self.multiplay_passive)
    }

    pub(crate) fn hash_ares_last_super(&self, hasher: &mut impl std::hash::Hasher) {
        if self.ares_last_super != no_super_index() {
            std::hash::Hash::hash(b"ares-house-last-super-v1", hasher);
            std::hash::Hash::hash(&self.ares_last_super, hasher);
        }
    }

    pub(crate) fn hash_lost_building(&self, hasher: &mut impl std::hash::Hasher) {
        if let Some(building) = self.lost_building {
            std::hash::Hash::hash(b"house-lost-building-v1", hasher);
            std::hash::Hash::hash(&building, hasher);
        }
    }

    pub(crate) fn notify_discovered_by_current_house(&mut self) {
        self.discovered_by_current_house = true;
    }

    pub(crate) fn discovered_by_current_house(&self) -> bool {
        self.discovered_by_current_house
    }

    pub(crate) fn hash_event_notifications(&self, hasher: &mut impl std::hash::Hasher) {
        if self.building_capture_notified {
            std::hash::Hash::hash(b"house-building-capture-notification-v1", hasher);
            std::hash::Hash::hash(&self.building_capture_notified, hasher);
        }
        if self.last_built_types != LastBuiltTypes::default() {
            std::hash::Hash::hash(b"house-last-built-types-v1", hasher);
            std::hash::Hash::hash(&self.last_built_types, hasher);
        }
    }

    pub(crate) fn take_spatial_threat(&mut self) -> crate::sim::house_threat::HouseSpatialThreat {
        std::mem::replace(
            &mut self.spatial_threat,
            crate::sim::house_threat::HouseSpatialThreat::none(),
        )
    }

    pub(crate) fn restore_spatial_threat(
        &mut self,
        grid: crate::sim::house_threat::HouseSpatialThreat,
    ) {
        self.spatial_threat = grid;
    }

    pub(crate) fn configure_spatial_threat_grid(&mut self, grid: crate::map::cell_index::CellGrid) {
        self.spatial_threat.configure(grid);
    }

    pub(crate) fn spatial_threat_values(&self) -> &[i32] {
        self.spatial_threat.values()
    }

    pub(crate) fn spatial_threat_at(&self, cell: (i16, i16)) -> Result<i32, String> {
        self.spatial_threat.at(cell)
    }

    pub(crate) fn spatial_threat_at_padded_index(&self, index: i32) -> Result<i32, String> {
        self.spatial_threat.at_padded_index(index)
    }

    pub(crate) fn adjust_spatial_threat(
        &mut self,
        cell: (i16, i16),
        delta: i32,
        ares: bool,
    ) -> Result<(), String> {
        self.spatial_threat.adjust(cell, delta, ares)
    }

    pub(crate) fn clear_spatial_threat(&mut self) {
        self.spatial_threat.clear();
    }

    pub fn house_type_id(&self) -> InternedId {
        self.country.unwrap_or(self.name)
    }

    pub fn project_country_mults(
        &mut self,
        rules: &crate::rules::ruleset::RuleSet,
        interner: &crate::sim::intern::StringInterner,
    ) {
        let house_type = interner.resolve(self.house_type_id());
        self.country_cost_mults = CountryCostMults(rules.country_cost_mults(house_type));
        self.country_speed_mults = CountrySpeedMults(rules.country_speed_mults(house_type));
    }

    pub(crate) fn speed_bonus(
        &self,
        category: crate::rules::object_type::ObjectCategory,
    ) -> NativeF32Bits {
        use crate::rules::object_type::ObjectCategory;
        let [infantry, units, aircraft] = self.country_speed_mults.0;
        match category {
            ObjectCategory::Infantry => infantry,
            ObjectCategory::Vehicle => units,
            ObjectCategory::Aircraft => aircraft,
            ObjectCategory::Building => NativeF32Bits::ONE,
        }
    }

    pub(crate) fn set_difficulty(
        &mut self,
        difficulty: HouseDifficulty,
        general: &crate::rules::ruleset::GeneralRules,
        country: crate::rules::ruleset::CountryDifficultyBiases,
        policy: RulePolicy,
        array_index: i32,
        frame: i32,
    ) {
        use crate::util::native_x87::MaskedX87Chop53 as X;
        self.difficulty = difficulty;
        let row = general.difficulty_rows[difficulty.table_index()];
        let bits = |value: f64| NativeF64Bits::from_bits(value.to_bits());
        let bias = bits(general.game_speed_bias);
        let fold = |value: f64, speed_scaled: bool, country: NativeF64Bits| {
            let mut value = X::load_f64(bits(value));
            if speed_scaled {
                value = X::mul(value, X::load_f64(bias));
            }
            if policy.uses_country_difficulty_biases() {
                value = X::mul(value, X::load_f64(country));
            }
            X::store_f64_masked_chop(value)
        };
        self.difficulty_biases = HouseDifficultyBiases {
            firepower: fold(row.firepower, false, country.firepower),
            ground_speed: fold(row.ground_speed, true, country.ground_speed),
            air_speed: fold(row.air_speed, true, country.air_speed),
            armor: fold(row.armor, false, country.armor),
            rof: fold(row.rof, false, country.rof),
            cost: fold(row.cost, false, country.cost),
            build_time: fold(row.build_time, true, country.build_time),
            repair_delay: bits(row.repair_delay),
            build_delay: bits(row.build_delay),
        };
        let team_delay = self
            .difficulty_value(&general.team_delays)
            .wrapping_add(array_index.wrapping_mul(175));
        self.team_creation.restart(frame, team_delay);
    }

    pub(crate) const fn rof_bias(&self) -> NativeF64Bits {
        self.difficulty_biases.rof
    }

    pub(crate) const fn firepower_bias(&self) -> NativeF64Bits {
        self.difficulty_biases.firepower
    }

    pub(crate) fn repair_delay(&self) -> f64 {
        f64::from_bits(self.difficulty_biases.repair_delay.bits())
    }

    pub(crate) fn hash_difficulty_biases(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        let bias = self.difficulty_biases;
        let rest = [
            bias.firepower,
            bias.ground_speed,
            bias.air_speed,
            bias.armor,
            bias.cost,
            bias.build_time,
            bias.build_delay,
        ];
        if rest
            != [
                NativeF64Bits::ONE,
                NativeF64Bits::ONE,
                NativeF64Bits::ONE,
                NativeF64Bits::ONE,
                NativeF64Bits::ONE,
                NativeF64Bits::ONE,
                NativeF64Bits::from_bits(0),
            ]
        {
            b"house-difficulty-biases-v1".hash(hasher);
            for value in rest {
                value.bits().hash(hasher);
            }
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_repair_delay_for_test(&mut self, delay: f64) {
        self.difficulty_biases.repair_delay = NativeF64Bits::from_bits(delay.to_bits());
    }

    pub fn scalar_difficulty_biases(&self) -> [NativeF64Bits; 9] {
        let b = self.difficulty_biases;
        [
            b.firepower,
            b.ground_speed,
            b.air_speed,
            b.armor,
            b.rof,
            b.cost,
            b.build_time,
            b.repair_delay,
            b.build_delay,
        ]
    }

    pub(crate) fn difficulty_value(&self, values: &[i32]) -> i32 {
        values
            .get(self.difficulty.table_index())
            .copied()
            .unwrap_or(0)
    }

    pub const fn event_dispatch_eligible(&self) -> bool {
        self.is_human || self.player_control
    }

    pub const fn is_controlled_by_human(&self, policy: RulePolicy) -> bool {
        self.is_human || (policy.counts_player_control_as_human() && self.player_control)
    }

    pub(crate) fn base_origin(&self) -> (u16, u16) {
        if self.alternate_base_center != (0, 0) {
            self.alternate_base_center
        } else {
            self.base_center.unwrap_or((0, 0))
        }
    }

    pub(crate) fn release_repair_latch(&mut self, frame: u32) {
        if self.repair_start_latch && self.repair_latch_timer.expired(frame as i32) {
            self.repair_start_latch = false;
        }
    }

    pub(crate) const fn ai_activation(&self) -> HouseAiActivationLatches {
        self.ai_activation
    }

    pub(crate) fn set_ai_triggers_active(&mut self, active: bool) {
        self.ai_activation.ai_triggers_active = active;
    }

    pub(crate) fn set_auto_base_building_from_trigger(&mut self, value: i32) -> bool {
        let enabled = value as u8 != 0;
        self.ai_activation.auto_base_building = enabled;
        enabled
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_ai_activation_for_test(&mut self, latches: HouseAiActivationLatches) {
        self.ai_activation = latches;
    }

    pub(crate) fn enable_ai_deploy_latches(&mut self) {
        self.ai_activation.production = true;
        self.ai_activation.ai_triggers_active = true;
        self.ai_activation.auto_base_building = true;
    }

    pub(crate) fn enable_scripted_production(&mut self) {
        self.ai_activation.production = true;
    }

    pub(crate) fn enable_scripted_autocreate(&mut self) {
        self.ai_activation.autocreate_allowed = true;
    }

    pub(crate) fn update_ai_activation(&mut self, policy: RulePolicy, iq_production: i32) {
        if self.is_controlled_by_human(policy)
            || (!self.ai_activation.auto_base_building && self.current_iq < iq_production)
        {
            return;
        }
        self.ai_activation.auto_base_building = true;
        self.ai_activation.production = true;
        self.ai_activation.autocreate_allowed = true;
    }

    pub const fn is_to_die(&self) -> bool {
        self.to_die
    }

    pub(crate) fn flag_to_die(&mut self, frame: i32) -> bool {
        if !self.has_won && !self.to_die && !self.has_lost {
            self.to_die = true;
            self.allow_win_timer.start(frame, 0);
        }
        self.to_die
    }

    pub(crate) fn take_due_to_die(&mut self, frame: i32) -> bool {
        if self.to_die && self.allow_win_timer.expired(frame) {
            self.to_die = false;
            true
        } else {
            false
        }
    }

    pub const fn has_won(&self) -> bool {
        self.has_won
    }

    pub const fn has_lost(&self) -> bool {
        self.has_lost
    }

    pub const fn outcome(&self) -> Option<HouseOutcomeState> {
        let kind = if self.has_won {
            HouseOutcomeKind::Victory
        } else if self.has_lost {
            HouseOutcomeKind::Defeat
        } else {
            return None;
        };
        Some(HouseOutcomeState { kind })
    }

    pub(crate) const fn outcome_timer(&self) -> CdTimer {
        self.allow_win_timer
    }

    pub fn accept_win_result(&mut self, frame: i32, savour_frames: i32, skip_timer: bool) -> bool {
        if self.has_won || self.to_die || self.has_lost {
            return false;
        }
        self.has_won = true;
        if !skip_timer {
            self.allow_win_timer.start(frame, savour_frames);
        }
        true
    }

    pub(crate) fn accept_lose_result(
        &mut self,
        frame: i32,
        savour_frames: i32,
        skip_timer: bool,
    ) -> bool {
        self.has_won = false;
        if self.to_die || self.has_lost {
            return false;
        }
        self.has_lost = true;
        if !skip_timer {
            self.allow_win_timer.start(frame, savour_frames);
        }
        true
    }

    pub(crate) fn resume_result_timer(&mut self, frame: i32) {
        self.allow_win_timer.resume(frame);
    }

    pub(crate) fn pending_outcome(
        &self,
        frame: i32,
        policy: RulePolicy,
    ) -> Option<HouseOutcomeKind> {
        let kind = self.outcome()?.kind;
        (self.allow_win_timer.expired(frame)
            && (kind == HouseOutcomeKind::Defeat
                || !policy.victory_requires_cleared_allow_win_tags()
                || self.allow_win_tags <= 0))
            .then_some(kind)
    }

    pub(crate) fn complete_outcome(&mut self, kind: HouseOutcomeKind) {
        if kind == HouseOutcomeKind::Victory {
            self.has_won = false;
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn supply_result_flags_for_test(&mut self, won: bool, lost: bool, timer: CdTimer) {
        self.has_won = won;
        self.has_lost = lost;
        self.allow_win_timer = timer;
    }

    pub fn new(
        name: InternedId,
        side_index: impl Into<i32>,
        country: Option<InternedId>,
        is_human: bool,
        credits: i32,
        tech_level: i32,
    ) -> Self {
        Self {
            name,
            native_scenario_name: None,
            ui_name: HouseUiName::TypeName,
            left_game: false,
            native_construction: None,
            scenario_parameters: HouseScenarioParameters::default(),
            initial_techno_records: Vec::new(),
            side_index: side_index.into(),
            country,
            permanent_factory_plans: Vec::new(),
            is_human,
            player_control: is_human,
            difficulty: HouseDifficulty::Normal,
            difficulty_biases: HouseDifficultyBiases::default(),
            personality: None,
            multiplay_passive: false,
            retired_controller: Default::default(),
            retired_policy: Default::default(),
            country_cost_mults: CountryCostMults::default(),
            country_speed_mults: CountrySpeedMults::default(),
            is_defeated: false,
            to_die: false,
            civilians_evacuated: false,
            has_won: false,
            has_lost: false,
            allow_win_tags: 0,
            allow_win_timer: CdTimer::default(),
            map_is_clear: false,
            spy_sat_active: false,
            initial_sight_refresh_pending: true,
            tracking: Default::default(),
            tech_recheck: true,
            self_heal_infantry: 0,
            self_heal_units: 0,
            base_center: None,
            base_projection: crate::sim::world::HouseBaseState::default(),
            alternate_base_center: (0, 0),
            build_const_order: Vec::new(),
            base_plan: crate::sim::base_plan::BasePlanState::default(),
            base_plan_center: (0, 0),
            base_reservation: BaseReservationState::default(),
            tech_level,
            current_iq: 0,
            authored_iq: 0,
            grudge_scores: BTreeMap::new(),
            scouted_houses: BTreeSet::new(),
            enemy_house: None,
            waypoint_edge: 0,
            stats: MatchStatistics::default(),
            building_capture_notified: false,
            last_built_types: LastBuiltTypes::default(),
            produced_type_counts: Default::default(),
            lost_building: None,
            spy_gains: SpyGains::default(),
            ares_academies: Vec::new(),
            ares_reverse_engineered: Vec::new(),
            ares_stolen_tech: 0,
            ares_last_super: no_super_index(),
            ares_degrades: None,
            powered_unit_centers: 0,
            discovered_by_current_house: false,
            economy: Economy::new(credits),
            strategy_emergency: HouseStrategyEmergencyState::default(),
            strategy_timer: strategy_timer_at_construction(),
            enemy_search_timer: enemy_search_timer_at_construction(),
            team_creation: Default::default(),
            ai_activation: HouseAiActivationLatches::default(),
            ai_production: Default::default(),
            ai_unit_choices: Default::default(),
            harvester_no_ore: false,
            eva_funds_timer: eva_funds_timer_at_construction(),
            eva_low_power_guard: false,
            repair_start_latch: false,
            repair_latch_timer: CdTimer::started(0, 0),
            spatial_threat: Default::default(),
            super_weapon_targets: HouseSuperWeaponTargets::default(),
        }
    }
}

impl crate::sim::world::Simulation {

    pub(crate) fn scenario_house_named(houses: &Houses, requested: &str) -> Option<InternedId> {
        let index = crate::map::houses::find_house_index(
            houses.order().iter().map(|owner| {
                houses
                    .get(owner)
                    .expect("registered House array entry")
                    .native_scenario_name()
                    .expect("scenario House names initialized before object readers")
            }),
            requested,
        )?;
        Some(houses.order()[index])
    }
}

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct MatchStatistics {

    units_killed: u32,

    buildings_killed: u32,

    units_lost: u32,

    buildings_lost: u32,

    built: u32,
}

#[cfg(all(test, tests_sim_h_o))]
#[path = "house_statistics_tests.rs"]
mod statistics_tests;

impl MatchStatistics {
    #[cfg(test)]
    pub const fn units_killed(&self) -> u32 {
        self.units_killed
    }

    #[cfg(test)]
    pub const fn buildings_killed(&self) -> u32 {
        self.buildings_killed
    }

    pub const fn units_lost(&self) -> u32 {
        self.units_lost
    }

    pub const fn buildings_lost(&self) -> u32 {
        self.buildings_lost
    }

    pub const fn built(&self) -> u32 {
        self.built
    }

    pub(crate) fn record_loss(&mut self, category: crate::map::entities::EntityCategory) {
        let counter = if category == crate::map::entities::EntityCategory::Structure {
            &mut self.buildings_lost
        } else {
            &mut self.units_lost
        };
        *counter = counter.wrapping_add(1);
    }

    pub(crate) fn record_kill(&mut self, category: crate::map::entities::EntityCategory) {
        let counter = if category == crate::map::entities::EntityCategory::Structure {
            &mut self.buildings_killed
        } else {
            &mut self.units_killed
        };
        *counter = counter.wrapping_add(1);
    }

    fn record_built(&mut self) {
        self.built = self.built.wrapping_add(1);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub const fn from_totals_for_test(
        units_killed: u32,
        buildings_killed: u32,
        units_lost: u32,
        buildings_lost: u32,
        built: u32,
    ) -> Self {
        Self {
            units_killed,
            buildings_killed,
            units_lost,
            buildings_lost,
            built,
        }
    }

    pub const fn kills(&self) -> u32 {
        self.units_killed.wrapping_add(self.buildings_killed)
    }

    pub const fn losses(&self) -> u32 {
        self.units_lost + self.buildings_lost
    }
}

pub fn house_state_for_owner_id(
    houses: &crate::sim::houses::Houses,
    owner_id: InternedId,
) -> Option<&HouseState> {
    houses.get(&owner_id)
}

pub fn house_state_for_owner<'a>(
    houses: &'a crate::sim::houses::Houses,
    owner: &str,
    interner: &crate::sim::intern::StringInterner,
) -> Option<&'a HouseState> {
    let id = interner.get(owner)?;
    houses.get(&id)
}

pub fn house_state_for_owner_mut<'a>(
    houses: &'a mut crate::sim::houses::Houses,
    owner: &str,
    interner: &crate::sim::intern::StringInterner,
) -> Option<&'a mut HouseState> {
    let id = interner.get(owner)?;
    houses.get_mut(&id)
}

pub fn income_mult_for_owner(
    houses: &crate::sim::houses::Houses,
    interner: &crate::sim::intern::StringInterner,
    rules: &crate::rules::ruleset::RuleSet,
    owner: &str,
) -> crate::util::native_x87::NativeF32Bits {
    house_state_for_owner(houses, owner, interner)
        .and_then(|h| h.country)
        .map(|c| rules.country_income_mult(interner.resolve(c)))
        .unwrap_or(crate::util::native_x87::NativeF32Bits::ONE)
}

pub fn side_index_from_name(side: Option<&str>) -> i32 {
    side_index_alias(side).unwrap_or(0)
}

fn side_index_alias(side: Option<&str>) -> Option<i32> {
    match side.map(|s| s.to_ascii_lowercase()).as_deref() {
        Some("allied" | "allies" | "gdi") => Some(0),
        Some("soviet" | "nod" | "russia") => Some(1),
        Some("thirdside" | "yuricountry" | "yuri") => Some(2),
        _ => None,
    }
}

pub fn resolve_house_side_index(
    rules: &crate::rules::ruleset::RuleSet,
    country: Option<&str>,
    side: Option<&str>,
    fallback: i32,
) -> i32 {

    country
        .and_then(|country| rules.country_side_index_raw(country))
        .or_else(|| {
            side.and_then(|side| rules.side_index(side))
                .map(|index| i32::from(index.0))
        })
        .or_else(|| side_index_alias(side))
        .unwrap_or(fallback)
}

pub fn resolve_multiplay_passive(
    rules: &crate::rules::ruleset::RuleSet,
    country: Option<&str>,
) -> bool {
    let key = rules.scenario_country_name(country);
    key.is_some_and(|key| rules.country_multiplay_passive(key))
}

pub fn resolve_wall_owner(rules: &crate::rules::ruleset::RuleSet, country: Option<&str>) -> bool {
    let key = rules.scenario_country_name(country);
    key.is_none_or(|key| rules.country_wall_owner(key))
}

fn native_edge_distance(anchor: (u16, u16), reference: (i32, i32)) -> i32 {
    crate::util::native_x87::sqrt_approx_length([
        i32::from(anchor.0 as i16).wrapping_sub(reference.0),
        i32::from(anchor.1 as i16).wrapping_sub(reference.1),
    ])
}

pub(crate) fn determine_waypoint_edge(anchor: (u16, u16), bounds: PlayfieldBounds) -> u8 {
    let references = [
        (bounds.off_104 / 2, 1),
        (bounds.off_104, bounds.off_108),
        (bounds.off_104 / 2, bounds.off_108.wrapping_mul(2)),
        (0, bounds.off_108),
    ];
    let mut best_edge = 0u8;
    let mut best_distance = i32::MAX;
    for (edge, local_reference) in references.into_iter().enumerate() {
        let reference = local_to_packed_cell(bounds, local_reference.0, local_reference.1);
        let distance = native_edge_distance(anchor, reference);
        if distance < best_distance {
            best_distance = distance;
            best_edge = edge as u8;
        }
    }
    best_edge
}

#[cfg(all(test, tests_sim_h_o))]
mod ai_activation_latch_tests {
    use super::{HouseAiActivationLatches, HouseDifficulty, HouseState};

    #[test]
    fn house_ai_activation_latches_default_false() {
        let house = HouseState::new(Default::default(), 0, None, false, 0, 10);
        assert_eq!(house.ai_activation, HouseAiActivationLatches::default());
        assert!(!house.ai_activation.production);
        assert!(!house.ai_activation.autocreate_allowed);
        assert!(!house.ai_activation.ai_triggers_active);
        assert!(!house.ai_activation.auto_base_building);
        assert_eq!(house.current_iq, 0);
    }

    #[test]
    fn house_ai_activation_deploy_enable_is_ordered_and_idempotent() {
        let mut house = HouseState::new(Default::default(), 0, None, false, 0, 10);
        house.ai_activation = HouseAiActivationLatches {
            production: true,
            autocreate_allowed: false,
            ai_triggers_active: false,
            auto_base_building: true,
        };

        house.enable_ai_deploy_latches();
        assert_eq!(
            house.ai_activation,
            HouseAiActivationLatches {
                production: true,
                autocreate_allowed: false,
                ai_triggers_active: true,
                auto_base_building: true,
            }
        );
        let once = house.ai_activation;
        house.enable_ai_deploy_latches();
        assert_eq!(house.ai_activation, once);
    }

    #[test]
    fn house_ai_activation_signed_threshold_and_auto_base_bypass() {
        for (current_iq, threshold, auto_base, expected) in [
            (4, 5, false, false),
            (5, 5, false, true),
            (6, 5, false, true),
            (0, -1, false, true),
            (-100, 5, true, true),
        ] {
            let mut house = HouseState::new(Default::default(), 0, None, false, 0, 10);
            house.current_iq = current_iq;
            house.ai_activation.ai_triggers_active = true;
            house.ai_activation.auto_base_building = auto_base;

            house.update_ai_activation(
                crate::rules::rule_policy::RulePolicy::stock_multiplayer(),
                threshold,
            );

            assert_eq!(house.ai_activation.production, expected);
            assert_eq!(house.ai_activation.autocreate_allowed, expected);
            assert_eq!(house.ai_activation.auto_base_building, expected);
            assert!(
                house.ai_activation.ai_triggers_active,
                "House update never writes AITriggersActive"
            );
        }
    }

    #[test]
    fn house_ai_activation_uses_mode_sensitive_control_predicate() {
        let mut campaign_current = HouseState::new(Default::default(), 0, None, true, 0, 10);
        campaign_current.current_iq = 5;
        campaign_current
            .update_ai_activation(crate::rules::rule_policy::RulePolicy::stock_campaign(), 5);
        assert_eq!(
            campaign_current.ai_activation,
            HouseAiActivationLatches::default()
        );

        let mut campaign_player_control =
            HouseState::new(Default::default(), 0, None, false, 0, 10);
        campaign_player_control.player_control = true;
        campaign_player_control.current_iq = 5;
        campaign_player_control
            .update_ai_activation(crate::rules::rule_policy::RulePolicy::stock_campaign(), 5);
        assert_eq!(
            campaign_player_control.ai_activation,
            HouseAiActivationLatches::default()
        );

        let mut skirmish_player_control = campaign_player_control.clone();
        skirmish_player_control.update_ai_activation(
            crate::rules::rule_policy::RulePolicy::stock_multiplayer(),
            5,
        );
        assert!(skirmish_player_control.ai_activation.production);
        assert!(skirmish_player_control.ai_activation.autocreate_allowed);
        assert!(skirmish_player_control.ai_activation.auto_base_building);

        let mut skirmish_current = HouseState::new(Default::default(), 0, None, true, 0, 10);
        skirmish_current.current_iq = 5;
        skirmish_current.update_ai_activation(
            crate::rules::rule_policy::RulePolicy::stock_multiplayer(),
            5,
        );
        assert_eq!(
            skirmish_current.ai_activation,
            HouseAiActivationLatches::default()
        );
    }

    #[test]
    fn house_ai_activation_preserves_split_states_and_completes_deploy_state() {
        let mut split = HouseState::new(Default::default(), 0, None, false, 0, 10);
        split.current_iq = 4;
        split.ai_activation = HouseAiActivationLatches {
            production: true,
            autocreate_allowed: true,
            ai_triggers_active: false,
            auto_base_building: false,
        };
        let below_threshold = split.ai_activation;
        split.update_ai_activation(
            crate::rules::rule_policy::RulePolicy::stock_multiplayer(),
            5,
        );
        assert_eq!(split.ai_activation, below_threshold);

        split.current_iq = 5;
        split.update_ai_activation(
            crate::rules::rule_policy::RulePolicy::stock_multiplayer(),
            5,
        );
        assert_eq!(
            split.ai_activation,
            HouseAiActivationLatches {
                production: true,
                autocreate_allowed: true,
                ai_triggers_active: false,
                auto_base_building: true,
            }
        );

        let mut deployed = HouseState::new(Default::default(), 0, None, false, 0, 10);
        deployed.current_iq = i32::MIN;
        deployed.enable_ai_deploy_latches();
        assert!(!deployed.ai_activation.autocreate_allowed);
        deployed.update_ai_activation(
            crate::rules::rule_policy::RulePolicy::stock_multiplayer(),
            5,
        );
        assert_eq!(
            deployed.ai_activation,
            HouseAiActivationLatches {
                production: true,
                autocreate_allowed: true,
                ai_triggers_active: true,
                auto_base_building: true,
            }
        );
    }

    #[test]
    fn house_ai_activation_has_no_defeat_passive_or_difficulty_gate_and_is_idempotent() {
        for difficulty in [HouseDifficulty::Hard, HouseDifficulty::Easy] {
            let mut house = HouseState::new(Default::default(), 0, None, false, 0, 10);
            house.current_iq = 5;
            house.is_defeated = true;
            house.multiplay_passive = true;
            house.difficulty = difficulty;
            house.economy.add_credits(4321);

            house.update_ai_activation(
                crate::rules::rule_policy::RulePolicy::stock_multiplayer(),
                5,
            );
            let once = house.ai_activation;
            house.update_ai_activation(
                crate::rules::rule_policy::RulePolicy::stock_multiplayer(),
                5,
            );

            assert_eq!(house.ai_activation, once);
            assert_eq!(
                once,
                HouseAiActivationLatches {
                    production: true,
                    autocreate_allowed: true,
                    ai_triggers_active: false,
                    auto_base_building: true,
                }
            );
            assert_eq!(house.current_iq, 5);
            assert_eq!(house.economy.credits(), 4321);
            assert!(house.is_defeated);
            assert!(house.multiplay_passive);
            assert_eq!(house.difficulty, difficulty);
        }
    }
}

#[cfg(all(test, tests_sim_h_o))]
mod outcome_tests {
    use super::{HouseOutcomeKind, HouseState};
    use crate::rules::rule_policy::AllowWinTagsPolicy;
    use crate::sim::scenario_session::ScenarioGameMode;

    #[test]
    fn flag_to_die_shares_result_timer_and_blocks_terminal_results_until_consumed() {
        use crate::sim::timer::CdTimer;
        let mut house = HouseState::new(Default::default(), 0, None, true, 0, 10);
        assert!(!house.is_to_die());
        assert!(house.flag_to_die(20));
        assert_eq!(house.outcome_timer(), CdTimer::started(20, 0));
        assert!(house.flag_to_die(40));
        assert_eq!(house.outcome_timer(), CdTimer::started(20, 0));
        assert!(!house.accept_win_result(40, 90, false));
        assert!(!house.accept_lose_result(40, 90, false));
        assert!(house.outcome().is_none());

        house.supply_allow_win_tag_state(0, CdTimer::started(20, 60));
        assert!(!house.take_due_to_die(79));
        assert!(house.take_due_to_die(80));
        assert!(!house.is_to_die());
        assert!(!house.take_due_to_die(80));
        assert!(house.accept_lose_result(80, 90, false));
        assert!(!house.flag_to_die(81));
        assert_eq!(house.outcome_timer(), CdTimer::started(80, 90));

        let mut winner = HouseState::new(Default::default(), 0, None, true, 0, 10);
        assert!(winner.accept_win_result(10, 90, false));
        assert!(!winner.flag_to_die(11));
        assert_eq!(winner.outcome_timer(), CdTimer::started(10, 90));
    }

    #[test]
    fn gsi_01_04_savour_gates_exact_frame_and_defeat_restarts_pending_victory() {
        let mut house = HouseState::new(Default::default(), 0, None, true, 0, 10);
        let policy = ScenarioGameMode::Skirmish.stock_rule_policy(None);
        assert!(house.accept_win_result(100, 90, false));
        assert!(house.pending_outcome(189, policy).is_none());
        assert!(house.pending_outcome(190, policy).is_some());

        let mut replaced = HouseState::new(Default::default(), 0, None, true, 0, 10);
        assert!(replaced.accept_win_result(100, 90, false));
        assert!(replaced.accept_lose_result(150, 90, false));
        assert!(!replaced.has_won);
        assert!(replaced.has_lost);
        assert_eq!(
            replaced.outcome().expect("defeat outcome").kind,
            HouseOutcomeKind::Defeat
        );
        assert_eq!(
            replaced.outcome_timer(),
            crate::sim::timer::CdTimer::started(150, 90)
        );
        assert!(!replaced.accept_win_result(160, 90, false));
        assert!(!replaced.accept_lose_result(170, 90, false));
        assert_eq!(
            replaced.outcome_timer(),
            crate::sim::timer::CdTimer::started(150, 90)
        );
    }

    #[test]
    fn announce_preserves_the_shared_timer_and_campaign_allow_win_gate() {
        let mut house = HouseState::new(Default::default(), 0, None, true, 0, 10);
        let policy = ScenarioGameMode::Campaign.stock_rule_policy(None);
        let paused = crate::sim::timer::CdTimer::from_raw(-1, 60);
        house.supply_allow_win_tag_state(1, paused);
        assert!(house.accept_win_result(100, 90, true));
        assert_eq!(house.outcome_timer(), paused, "67 must not write a timer");
        assert!(house.pending_outcome(1000, policy).is_none());
        house.resume_result_timer(1000);
        assert_eq!(house.outcome_timer().duration(), 60);
        assert!(
            house.pending_outcome(1060, policy).is_none(),
            "AllowWin count blocks Win"
        );
        let ungated = policy.with_allow_win_tags(AllowWinTagsPolicy::Ignore);
        assert_eq!(
            house.pending_outcome(1060, ungated),
            Some(HouseOutcomeKind::Victory)
        );
        house.removed_allow_win_tag(1060);
        assert!(house.pending_outcome(1119, policy).is_none());
        assert!(house.pending_outcome(1120, policy).is_some());

        let mut loss = HouseState::new(Default::default(), 0, None, true, 0, 10);
        loss.supply_allow_win_tag_state(5, crate::sim::timer::CdTimer::default());
        assert!(loss.accept_lose_result(0, 90, true));
        assert!(
            loss.pending_outcome(0, policy).is_some(),
            "68 preserves expired ctor timer; no AllowWin gate"
        );
    }
}

#[cfg(all(test, tests_sim_h_o))]
mod difficulty_tests {
    use super::{HouseDifficulty, HouseState, NativeF64Bits};

    #[test]
    fn campaign_can_admit_country_difficulty_biases() {
        use crate::rules::ruleset::{CountryDifficultyBiases, GeneralRules};
        use crate::sim::scenario_session::ScenarioGameMode;

        let mut house = HouseState::new(Default::default(), 0, None, false, 0, 10);
        let general = GeneralRules::default();
        let country = CountryDifficultyBiases {
            rof: NativeF64Bits::from_bits(0.5f64.to_bits()),
            ..CountryDifficultyBiases::default()
        };
        let campaign_policy = ScenarioGameMode::Campaign.stock_rule_policy(None);
        let skirmish_policy = ScenarioGameMode::Skirmish.stock_rule_policy(None);
        let mut rof_for = |policy| {
            house.set_difficulty(HouseDifficulty::Normal, &general, country, policy, 0, 0);
            house.rof_bias()
        };
        let campaign_rof = rof_for(campaign_policy);
        let skirmish_rof = rof_for(skirmish_policy);
        assert_ne!(campaign_rof, skirmish_rof);
        assert_eq!(
            rof_for(campaign_policy.with_uses_country_difficulty_biases(true)),
            skirmish_rof
        );
    }

    #[test]
    fn native_difficulty_values_are_hardest_first() {
        assert_eq!(HouseDifficulty::Hard as i32, 0);
        assert_eq!(HouseDifficulty::Normal as i32, 1);
        assert_eq!(HouseDifficulty::Easy as i32, 2);
        assert_eq!(HouseDifficulty::from_native(0), Some(HouseDifficulty::Hard));
        assert_eq!(
            HouseDifficulty::from_native(1),
            Some(HouseDifficulty::Normal)
        );
        assert_eq!(HouseDifficulty::from_native(2), Some(HouseDifficulty::Easy));
        assert_eq!(HouseDifficulty::from_native(-1), None);
        assert_eq!(HouseDifficulty::from_native(3), None);
    }

    #[test]
    fn new_house_defaults_to_normal_difficulty() {
        let house = HouseState::new(Default::default(), 0, None, false, 0, 10);
        assert_eq!(house.difficulty, HouseDifficulty::Normal);
        assert_eq!(house.current_iq, 0);
        assert_eq!(house.rof_bias(), super::NativeF64Bits::ONE);
    }

}

#[cfg(all(test, tests_sim_h_o))]
mod multiplay_passive_tests {
    use super::resolve_multiplay_passive;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

    fn rules_with_country_order(first: &str, second: &str) -> RuleSet {
        let ini = IniFile::from_str(&format!(
            "[Countries]\n0={first}\n1={second}\n\
             [Americans]\nSide=Allies\n\
             [Neutral]\nSide=Civilian\nMultiplayPassive=true\n"
        ));
        RuleSet::from_ini(&ini).expect("country registry parses")
    }

    #[test]
    fn named_country_resolves_its_own_multiplay_passive() {
        let rules = rules_with_country_order("Americans", "Neutral");
        assert!(resolve_multiplay_passive(&rules, Some("Neutral")));
        assert!(!resolve_multiplay_passive(&rules, Some("Americans")));

        assert!(resolve_multiplay_passive(&rules, Some("neutral")));
    }

    #[test]
    fn absent_country_binds_to_the_first_countries_entry() {

        let americans_first = rules_with_country_order("Americans", "Neutral");
        assert!(!resolve_multiplay_passive(&americans_first, None));

        let neutral_first = rules_with_country_order("Neutral", "Americans");
        assert!(resolve_multiplay_passive(&neutral_first, None));
    }

    #[test]
    fn missing_rules_or_unknown_country_is_not_passive() {
        let rules = rules_with_country_order("Americans", "Neutral");
        assert!(!resolve_multiplay_passive(
            crate::rules::ruleset::RuleSet::empty_for_test(),
            Some("Neutral")
        ));
        assert!(!resolve_multiplay_passive(
            crate::rules::ruleset::RuleSet::empty_for_test(),
            None
        ));
        assert!(!resolve_multiplay_passive(&rules, Some("Nonexistent")));
    }
}

#[cfg(all(test, tests_sim_h_o))]
mod waypoint_edge_tests {
    use super::*;

    fn square_bounds() -> PlayfieldBounds {
        PlayfieldBounds {
            base: 100,
            off_fc: 0,
            off_100: 0,
            off_104: 100,
            off_108: 100,
        }
    }

    #[test]
    fn transformed_reference_points_select_their_corresponding_edges() {
        let bounds = square_bounds();
        assert_eq!(determine_waypoint_edge((51, 50), bounds), 0);
        assert_eq!(determine_waypoint_edge((150, 50), bounds), 1);
        assert_eq!(determine_waypoint_edge((150, 150), bounds), 2);
        assert_eq!(determine_waypoint_edge((50, 150), bounds), 3);
    }

    #[test]
    fn gsi_04_16_dustbowl_local_size_skew_selects_south() {
        let bounds = PlayfieldBounds {
            base: 70,
            off_fc: 2,
            off_100: 8,
            off_104: 65,
            off_108: 62,
        };
        assert_eq!(local_to_packed_cell(bounds, 32, 124), (100, 102));
        assert_eq!(determine_waypoint_edge((69, 115), bounds), 2);
    }
}

#[cfg(all(test, tests_sim_h_o))]
mod signed_country_side_tests {
    use super::*;
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};

    #[test]
    fn registered_country_retains_negative_side_instead_of_declared_fallback() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[Countries]\n0=Bound\n1=Unbound\n[Sides]\nAllied=Bound\n",
        ))
        .unwrap();
        assert_eq!(resolve_house_side_index(&rules, Some("Bound"), None, 9), 0);
        assert_eq!(
            resolve_house_side_index(&rules, Some("Unbound"), Some("Allied"), 9),
            -1
        );
        assert_eq!(resolve_house_side_index(&rules, Some("Absent"), None, 9), 9);
        let house = HouseState::new(Default::default(), -1, None, false, 0, 10);
        let bytes = crate::util::save_codec::serialize(&house).unwrap();
        let restored: HouseState = crate::util::save_codec::deserialize(&bytes).unwrap();
        assert_eq!(restored.side_index, -1);
    }
}

#[cfg(all(test, tests_sim_h_o))]
mod produced_total_tests {
    use super::*;
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};

    #[test]
    fn ships_and_tanks_are_counted_apart() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=TANK\n1=BOAT\n[TANK]\nStrength=1\n[BOAT]\nStrength=1\nNaval=yes\n",
        ))
        .unwrap();
        let mut house = HouseState::new(Default::default(), 0, None, false, 0, 10);
        house.set_produced_count_for_test(ObjectCategory::Vehicle, 0, 3);
        house.set_produced_count_for_test(ObjectCategory::Vehicle, 1, 2);
        assert_eq!(
            house.produced_total(&rules, ObjectCategory::Vehicle, false),
            3
        );
        assert_eq!(
            house.produced_total(&rules, ObjectCategory::Vehicle, true),
            2
        );
    }
}

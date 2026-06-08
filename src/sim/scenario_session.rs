use std::collections::BTreeMap;
use std::hash::Hash;

use crate::rules::rule_policy::{BootstrapRuleProfile, RulePolicy};
use crate::sim::control_authority::{
    ControlAuthority, ControlGrant, ControlGrantError, ControlScope,
};
use crate::sim::game_options::GameOptions;
use crate::sim::house_state::HouseDifficulty;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::timer::CdTimer;
use crate::util::native_x87::{MaskedX87Chop53, NativeF32Bits, NativeF64Bits};

#[path = "scenario_countdown.rs"]
mod countdown;
pub(crate) use countdown::ScenarioTimerAction;

pub const NUKE_LEVEL_UNITS: i32 = 100;

const fn initial_map_regrowth_timer() -> CdTimer {
    CdTimer::started(0, 0)
}

const fn tiberium_death_to_visceroid_default() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ScenarioLightProfileUnits {

    pub ambient_percent: i32,
    pub red_percent: i32,
    pub green_percent: i32,
    pub blue_percent: i32,

    pub ground_units: i32,
    pub level_units: i32,
}

impl ScenarioLightProfileUnits {
    pub const fn normal_default() -> Self {
        Self {
            ambient_percent: 100,
            red_percent: 100,
            green_percent: 100,
            blue_percent: 100,
            ground_units: 50,
            level_units: 8,
        }
    }

    pub const fn ion_default() -> Self {
        Self {
            ambient_percent: 87,
            red_percent: 30,
            green_percent: 40,
            blue_percent: 75,
            ground_units: 0,
            level_units: 0,
        }
    }

    pub const fn dominator_default() -> Self {
        Self {
            ambient_percent: 150,
            red_percent: 85,
            green_percent: 20,
            blue_percent: 30,
            ground_units: 0,
            level_units: 0,
        }
    }

    pub const fn nuke() -> Self {
        Self {
            ambient_percent: 200,
            red_percent: 175,
            green_percent: 150,
            blue_percent: 125,
            ground_units: 100,
            level_units: NUKE_LEVEL_UNITS,
        }
    }

    pub fn alternate_rgb(&self) -> [i32; 3] {
        [self.red_percent, self.green_percent, self.blue_percent].map(|v| v.wrapping_mul(10))
    }
}

impl From<crate::map::lighting::LightingProfileUnits> for ScenarioLightProfileUnits {
    fn from(units: crate::map::lighting::LightingProfileUnits) -> Self {
        Self {
            ambient_percent: units.ambient_percent,
            red_percent: units.red_percent,
            green_percent: units.green_percent,
            blue_percent: units.blue_percent,
            ground_units: units.ground_units,
            level_units: units.level_units,
        }
    }
}

impl From<ScenarioLightProfileUnits> for crate::map::lighting::LightingProfileUnits {
    fn from(units: ScenarioLightProfileUnits) -> Self {
        Self {
            ambient_percent: units.ambient_percent,
            red_percent: units.red_percent,
            green_percent: units.green_percent,
            blue_percent: units.blue_percent,
            ground_units: units.ground_units,
            level_units: units.level_units,
        }
    }
}

impl Default for ScenarioLightProfileUnits {
    fn default() -> Self {
        Self::normal_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ScenarioLightingProfile {
    Normal,
    Ion,
    Dominator,

    Nuke,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
struct NukeFlash {
    status: NukeFlashStatus,
    start: i32,
    duration: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
enum NukeFlashStatus {
    Off,

    FadingIn,

    FadingOut,
}

impl NukeFlash {
    const OFF: Self = Self {
        status: NukeFlashStatus::Off,
        start: -1,
        duration: -1,
    };

    fn ran_out(&self, frame: i32) -> bool {

        let running = self.duration >= 0;
        running && self.start.wrapping_add(self.duration) < frame
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ScenarioLightingState {
    normal: ScenarioLightProfileUnits,
    ion: ScenarioLightProfileUnits,

    dominator: ScenarioLightProfileUnits,

    dominator_change_rate: i32,
    current_ambient: i32,
    target_ambient: i32,

    selected_profile: ScenarioLightingProfile,
    transition_timer: CdTimer,

    nuke_change_rate: i32,
    nuke_flash: NukeFlash,

    ambient_change_overrides: [Option<NativeF64Bits>; 2],

    #[serde(default)]
    ares_light: Option<[Option<i32>; 4]>,
}

impl ScenarioLightingState {
    pub const fn normal(&self) -> ScenarioLightProfileUnits {
        self.normal
    }

    pub const fn ion(&self) -> ScenarioLightProfileUnits {
        self.ion
    }

    pub const fn dominator(&self) -> ScenarioLightProfileUnits {
        self.dominator
    }

    pub const fn dominator_change_rate(&self) -> i32 {
        self.dominator_change_rate
    }

    pub const fn current_ambient(&self) -> i32 {
        self.current_ambient
    }

    pub const fn target_ambient(&self) -> i32 {
        self.target_ambient
    }

    pub const fn selected_profile(&self) -> ScenarioLightingProfile {
        self.selected_profile
    }

    pub const fn transition_timer(&self) -> &CdTimer {
        &self.transition_timer
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_current_ambient_for_test(&mut self, value: i32) {
        self.current_ambient = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_target_ambient_for_test(&mut self, value: i32) {
        self.target_ambient = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_selected_profile_for_test(&mut self, value: ScenarioLightingProfile) {
        self.selected_profile = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_transition_timer_for_test(&mut self, value: CdTimer) {
        self.transition_timer = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_normal_for_test(&mut self, value: ScenarioLightProfileUnits) {
        self.normal = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn normal_mut_for_test(&mut self) -> &mut ScenarioLightProfileUnits {
        &mut self.normal
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn ion_mut_for_test(&mut self) -> &mut ScenarioLightProfileUnits {
        &mut self.ion
    }

    pub const fn new(
        normal: ScenarioLightProfileUnits,
        ion: ScenarioLightProfileUnits,
        dominator: ScenarioLightProfileUnits,
        dominator_change_rate: i32,
        nuke_change_rate: i32,
    ) -> Self {
        Self {
            current_ambient: normal.ambient_percent,
            target_ambient: normal.ambient_percent,
            normal,
            ion,
            dominator,
            dominator_change_rate,
            selected_profile: ScenarioLightingProfile::Normal,

            transition_timer: CdTimer::started(0, 0),
            nuke_change_rate,
            nuke_flash: NukeFlash::OFF,
            ambient_change_overrides: [None; 2],
            ares_light: None,
        }
    }

    pub fn from_map(profiles: &crate::map::lighting::ParsedLightingProfiles) -> Self {
        Self::new(
            profiles.normal.into(),
            profiles.ion.into(),
            profiles.dominator.into(),
            profiles.dominator_change_rate,
            profiles.nuke_change_rate,
        )
    }

    pub(crate) fn install_generated_lighting(
        &mut self,
        value: crate::map::construction_trace::GeneratedLightingOverride,
    ) {
        self.normal.ambient_percent = value.ambient_percent;
        [
            self.normal.red_percent,
            self.normal.green_percent,
            self.normal.blue_percent,
        ] = value.rgb_percent;
        self.normal.level_units = value.level_units;
    }

    pub fn profile(&self, profile: ScenarioLightingProfile) -> ScenarioLightProfileUnits {
        match profile {
            ScenarioLightingProfile::Normal => self.normal,
            ScenarioLightingProfile::Ion => self.ion,
            ScenarioLightingProfile::Dominator => self.dominator,
            ScenarioLightingProfile::Nuke => ScenarioLightProfileUnits::nuke(),
        }
    }

    pub fn nuke_change_rate(&self) -> i32 {
        self.nuke_change_rate
    }

    pub(crate) fn start_nuke_flash(&mut self, frame: i32) {
        self.start_nuke_flash_for(frame, 30);
    }

    pub(crate) fn start_nuke_flash_for(&mut self, frame: i32, duration: i32) {
        self.nuke_flash = NukeFlash {
            status: NukeFlashStatus::FadingIn,
            start: frame,
            duration,
        };
        self.transition_timer.start(frame, 1);
        self.select(ScenarioLightingProfile::Nuke);
    }

    pub(crate) fn step_nuke_flash(&mut self, frame: i32) -> bool {
        if !self.nuke_flash.ran_out(frame) {
            return false;
        }
        match self.nuke_flash.status {
            NukeFlashStatus::FadingIn => {
                self.nuke_flash = NukeFlash {
                    status: NukeFlashStatus::FadingOut,
                    start: frame,
                    duration: 15,
                };
                true
            }
            NukeFlashStatus::FadingOut => {
                self.nuke_flash.status = NukeFlashStatus::Off;
                false
            }
            NukeFlashStatus::Off => false,
        }
    }

    pub fn nuke_flash_fading_in(&self) -> bool {
        self.nuke_flash.status == NukeFlashStatus::FadingIn
    }

    pub fn nuke_flash_running(&self) -> bool {
        self.nuke_flash.status != NukeFlashStatus::Off
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_nuke_flash_for_test(&mut self, status: i32, start: i32, duration: i32) {
        let status = match status {
            0 => NukeFlashStatus::Off,
            1 => NukeFlashStatus::FadingIn,
            2 => NukeFlashStatus::FadingOut,
            other => panic!("nuke flash status {other}"),
        };
        self.nuke_flash = NukeFlash {
            status,
            start,
            duration,
        };
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn nuke_flash_for_test(&self) -> (i32, i32, i32) {
        let status = match self.nuke_flash.status {
            NukeFlashStatus::Off => 0,
            NukeFlashStatus::FadingIn => 1,
            NukeFlashStatus::FadingOut => 2,
        };
        (status, self.nuke_flash.start, self.nuke_flash.duration)
    }

    pub fn relight_top_level(&self, profile: ScenarioLightingProfile) -> i32 {
        match profile {
            ScenarioLightingProfile::Dominator => NUKE_LEVEL_UNITS,
            other => self.profile(other).level_units,
        }
    }

    #[inline]
    pub fn select(&mut self, profile: ScenarioLightingProfile) {
        self.selected_profile = profile;
        self.target_ambient = self.profile(profile).ambient_percent;
        self.ares_light = None;
    }

    pub(crate) fn select_ares(
        &mut self,
        profile: ScenarioLightingProfile,
        light: Option<crate::rules::superweapon_type::AresSuperWeaponLighting>,
    ) {
        match light {
            Some(light) if !light.enabled() => self.select(ScenarioLightingProfile::Normal),
            Some(light) => {
                self.select(profile);
                let overrides = light.overrides();
                if let Some(ambient) = overrides[0] {
                    self.target_ambient = ambient;
                }
                self.ares_light = Some(overrides);
            }
            None => self.select(profile),
        }
    }

    pub(crate) fn retint_normal_component(&mut self, component: usize, value: i32) -> [i32; 3] {
        match component {
            0 => self.normal.red_percent = value,
            1 => self.normal.green_percent = value,
            2 => self.normal.blue_percent = value,
            _ => unreachable!("RGB component comes from action142..=144"),
        }
        self.normal.alternate_rgb()
    }

    pub(crate) fn set_ambient_light(&mut self, value: i32, storm_active: bool) {
        self.normal.ambient_percent = value;
        if !storm_active {
            self.target_ambient = value;
        }
    }

    pub(crate) fn set_ambient_change_input(&mut self, rate: bool, bits: i32) {
        self.ambient_change_overrides[usize::from(!rate)] =
            Some(MaskedX87Chop53::store_f64_masked_chop(
                MaskedX87Chop53::load_f32(NativeF32Bits::from_bits(bits as u32)),
            ));
    }

    pub(crate) fn ambient_change_terms(
        &self,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> (bool, i32, i32) {
        let [rate, step] = self.ambient_change_overrides;
        if rate.is_none() && step.is_none() {
            return (
                rules.general.ambient_change_rate_nonzero,
                rules.general.ambient_change_interval_frames,
                rules.general.ambient_change_step,
            );
        }
        let (nonzero, interval, delta) = crate::rules::ruleset::ambient_change_terms(
            f64::from_bits(rate.unwrap_or(NativeF64Bits::POSITIVE_ZERO).bits()),
            f64::from_bits(step.unwrap_or(NativeF64Bits::POSITIVE_ZERO).bits()),
        );
        (
            rate.map_or(rules.general.ambient_change_rate_nonzero, |_| nonzero),
            rate.map_or(rules.general.ambient_change_interval_frames, |_| interval),
            step.map_or(rules.general.ambient_change_step, |_| delta),
        )
    }

    pub fn retire_ambient_change_inputs(&mut self) -> [Option<NativeF64Bits>; 2] {
        std::mem::take(&mut self.ambient_change_overrides)
    }

    pub fn alternate_rgb(&self) -> Option<[i32; 3]> {
        (self.selected_profile != ScenarioLightingProfile::Normal).then(|| {
            let mut rgb = self.profile(self.selected_profile).alternate_rgb();
            if let Some([_, red, green, blue]) = self.ares_light {
                for (slot, value) in rgb.iter_mut().zip([red, green, blue]) {
                    if let Some(value) = value {
                        *slot = value.wrapping_mul(10);
                    }
                }
            }
            rgb
        })
    }

    pub fn restart_transition_timer(&mut self, frame: i32, duration: i32) {
        self.transition_timer.start(frame, duration);
    }

    pub fn advance_transition_if_due(
        &mut self,
        binary_frame: u32,
        rate_nonzero: bool,
        interval_frames: i32,
        ambient_step: i32,
    ) -> bool {
        if self.current_ambient == self.target_ambient || !rate_nonzero {
            return false;
        }

        let frame = binary_frame as i32;
        if !self.transition_timer.expired(frame) {
            return false;
        }
        self.transition_timer.start(frame, interval_frames);

        let target = self.target_ambient.max(0);
        self.target_ambient = target;
        if self.current_ambient < target {
            let advanced = self.current_ambient.wrapping_add(ambient_step);
            self.current_ambient = advanced.min(target);
        } else if self.current_ambient > target {
            let advanced = self.current_ambient.wrapping_sub(ambient_step);
            self.current_ambient = advanced.max(target);
        }
        true
    }
}

impl Default for ScenarioLightingState {
    fn default() -> Self {
        Self::new(
            ScenarioLightProfileUnits::normal_default(),
            ScenarioLightProfileUnits::ion_default(),
            ScenarioLightProfileUnits::dominator_default(),
            1,
            crate::map::lighting::NUKE_CHANGE_RATE_DEFAULT,
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ExecutionTopology {
    LocalOffline,
    LockstepNetwork,
}

impl ExecutionTopology {
    pub const fn is_lockstep(self) -> bool {
        matches!(self, Self::LockstepNetwork)
    }

    pub const fn command_queue_route(self) -> crate::sim::world::CommandQueueRoute {
        match self {
            Self::LockstepNetwork => crate::sim::world::CommandQueueRoute::Multiplayer,
            Self::LocalOffline => crate::sim::world::CommandQueueRoute::SinglePlayer,
        }
    }
}

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum ScenarioGameMode {
    #[default]
    Campaign,
    Lan,
    // 기존 리플레이와 저장 형식의 모드 이름을 유지한다.
    #[serde(rename = "Wol")]
    Jol,
    Skirmish,
    Other,
}

impl ScenarioGameMode {
    pub const fn from_game_mode(raw: i32) -> Self {
        match raw {
            0 => Self::Campaign,
            3 => Self::Lan,
            4 => Self::Jol,
            5 => Self::Skirmish,
            _ => Self::Other,
        }
    }

    pub const fn from_legacy_nonzero(nonzero: bool) -> Self {
        if nonzero {
            Self::Skirmish
        } else {
            Self::Campaign
        }
    }

    pub const fn is_single_player(self) -> bool {
        matches!(self, Self::Campaign | Self::Skirmish)
    }
    pub const fn is_network(self) -> bool {
        self.execution_topology().is_lockstep()
    }
    pub const fn execution_topology(self) -> ExecutionTopology {
        match self {
            Self::Lan | Self::Jol => ExecutionTopology::LockstepNetwork,
            Self::Campaign | Self::Skirmish | Self::Other => ExecutionTopology::LocalOffline,
        }
    }
    pub const fn stock_rule_policy(
        self,
        class: Option<crate::skirmish_modes::MpModeClass>,
    ) -> RulePolicy {
        self.stock_rule_policy_for_bootstrap(self.bootstrap_rule_profile(), class)
    }
    pub const fn stock_rule_policy_for_bootstrap(
        self,
        profile: BootstrapRuleProfile,
        class: Option<crate::skirmish_modes::MpModeClass>,
    ) -> RulePolicy {
        let lockstep = self.execution_topology().is_lockstep();
        let rules = match profile {
            BootstrapRuleProfile::Campaign => RulePolicy::stock_campaign(),
            BootstrapRuleProfile::Multiplayer => RulePolicy::stock_multiplayer(),
        }
        .with_allows_ownerless_terrain_logic(self.is_single_player());

        if matches!(profile, BootstrapRuleProfile::Campaign) {
            return rules.with_counts_player_control_as_human(!lockstep);
        }
        match class {
            Some(class) => {
                let policy = class.policy();
                rules
                    .with_mod_map_additions(
                        rules.mod_map_additions() && policy.allows_mod_map_additions,
                    )
                    .with_shared_allied_victory(policy.shared_allied_victory)
                    .with_skips_network_score_dialog(policy.skips_network_score_dialog)
                    .with_paranoid_ignores_allies_allowed(policy.permits_all_allied)
                    .with_network_diplomacy_briefing(policy.restates_mission_for_diplomacy)
                    .with_starting_house_role_alliances(policy.allies_starting_houses_by_role)
                    .with_ares_psychic_reveal_exclusions(
                        rules.ares_psychic_reveal_exclusions() && !policy.permits_all_allied,
                    )
            }

            None if lockstep => rules.with_ares_psychic_reveal_exclusions(false),
            None => rules,
        }
    }
    pub const fn is_nonzero(self) -> bool {
        !matches!(self, Self::Campaign)
    }
    pub const fn bootstrap_rule_profile(self) -> BootstrapRuleProfile {
        match self {
            Self::Campaign => BootstrapRuleProfile::Campaign,
            Self::Lan | Self::Jol | Self::Skirmish | Self::Other => {
                BootstrapRuleProfile::Multiplayer
            }
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Campaign => "campaign",
            Self::Lan => "lan",
            Self::Jol => "jol",
            Self::Skirmish => "skirmish",
            Self::Other => "other",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ScenarioDescriptor {

    pub seed: u32,

    pub map_name: String,

    pub theater: String,

    pub rule_policy: RulePolicy,

    pub no_damage: bool,

    pub free_radar: bool,

    pub ignore_global_ai_triggers: bool,

    pub timer_inherit: bool,

    pub carry_over_money: Option<crate::util::native_x87::NativeF64Bits>,
    pub carry_over_cap: Option<i32>,

    pub train_crate: bool,
    pub truck_crate: bool,

    pub ice_growth_enabled: Option<bool>,

    pub vein_growth_enabled: Option<bool>,

    pub tiberium_grows_flag: bool,

    pub tiberium_spreads_flag: bool,

    pub harvester_immune: bool,

    pub lighting: ScenarioLightingState,

    pub pixel_conversion_bounds: crate::util::pixel_conversion::PixelConversionBounds,

    pub map_width: u16,
    pub map_height: u16,

    pub mp_start_waypoints: BTreeMap<u32, (u16, u16)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TiberiumFlags {
    pub accelerated_growth: bool,
    pub spreads: bool,
}

impl TiberiumFlags {

    pub const COLD: Self = Self {
        accelerated_growth: false,
        spreads: true,
    };

    pub const NETWORK_PREGAME: Self = Self {
        accelerated_growth: true,
        spreads: true,
    };
}

impl ScenarioDescriptor {

    pub fn with_authored_special_flags(
        mut self,
        flags: &crate::map::basic::SpecialFlagsSection,
        harvester_truce: bool,
        mode: ScenarioGameMode,
        supplied_tiberium: Option<TiberiumFlags>,
    ) -> Self {
        let tiberium = if self.rule_policy.uses_room_options() {
            self.no_damage = false;
            self.harvester_immune = harvester_truce;
            if mode.is_single_player() {
                TiberiumFlags::COLD
            } else {

                TiberiumFlags::NETWORK_PREGAME
            }
        } else {
            self.no_damage = flags.inert.unwrap_or(false);
            self.harvester_immune = flags.harvester_immune.unwrap_or(false);
            TiberiumFlags {
                accelerated_growth: flags.tiberium_grows.unwrap_or(false),
                spreads: flags.tiberium_spreads.unwrap_or(true),
            }
        };
        let tiberium = supplied_tiberium.unwrap_or(tiberium);
        self.tiberium_grows_flag = tiberium.accelerated_growth;
        self.tiberium_spreads_flag = tiberium.spreads;
        self
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn from_native_replay_header(header: &crate::sim::replay::NativeReplayHeader) -> Self {
        Self {
            seed: header.seed,
            map_name: header.scenario_name(),
            no_damage: header.special_flags & 0x20 != 0,
            tiberium_grows_flag: header.special_flags & 0x40 != 0,
            tiberium_spreads_flag: header.special_flags & 0x80 != 0,
            harvester_immune: header.special_flags & 0x800 != 0,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
struct CampaignScenarioState {

    campaign_index: i32,

    restart_carry_over: crate::sim::campaign_carry_over::CampaignCarryOver,
    mission_counter: i32,
    player_difficulty: HouseDifficulty,
    computer_difficulty: HouseDifficulty,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CampaignScenarioStartupError {
    #[error("campaign startup requires native GameMode zero")]
    NonCampaignMode,
    #[error("campaign Scenario startup inputs were already installed")]
    AlreadyInstalled,
    #[error("campaign difficulty {0} is outside the native menu rows 0..=2")]
    InvalidDifficulty(i32),
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ScenarioSession {

    seed: u64,

    map_name: String,

    theater: String,

    game_mode: ScenarioGameMode,

    multiplayer_mode_class: Option<crate::skirmish_modes::MpModeClass>,

    rule_policy: RulePolicy,

    observers: Vec<InternedId>,

    network_max_ahead_frames: Option<i32>,

    network_command_timing: Option<crate::sim::command_queue::NetworkCommandTiming>,

    shared_house_sources: Vec<u8>,

    control_authority: ControlAuthority,

    view: LocalViewIdentity,

    start_header: crate::map::preview::ScenarioStartHeader,
    campaign: Option<CampaignScenarioState>,

    campaign_map_stage: u16,

    input_locked: bool,

    chrono_screen: crate::sim::superweapon::chrono_screen::ChronoScreenState,
    scenario_pause: pause::ScenarioPause,

    scenario_countdown: countdown::ScenarioCountdown,

    carry_over_money: Option<crate::util::native_x87::NativeF64Bits>,
    carry_over_cap: i32,

    #[serde(skip)]
    started: bool,

    no_damage: bool,

    free_radar: bool,

    ignore_global_ai_triggers: bool,

    train_crate: bool,
    truck_crate: bool,

    tiberium_death_to_visceroid: bool,

    ice_growth: u8,

    vein_growth: u8,

    tiberium_grows_flag: bool,

    tiberium_spreads_flag: bool,

    harvester_immune: bool,

    computer_slot_has_team: bool,

    #[serde(rename = "wol_tournament")]
    jol_tournament: i32,

    #[serde(rename = "wol_squad_lists")]
    jol_squad_lists: [Vec<String>; 2],

    fixed_alliance: bool,

    lighting: ScenarioLightingState,

    pixel_conversion_bounds: crate::util::pixel_conversion::PixelConversionBounds,

    map_width: u16,
    map_height: u16,

    mp_start_waypoints: BTreeMap<u32, (u16, u16)>,

    waypoints: BTreeMap<u32, (i16, i16)>,

    start_slot_houses: BTreeMap<u32, InternedId>,

    victory_requested: bool,
    defeat_requested: bool,

    scenario_side: i32,

    game_options: GameOptions,

    shroud_growth_timer: CdTimer,

    fog_regrow_timer: CdTimer,

    ice_growth_timer: Option<CdTimer>,

    tick: u64,

    total_sim_ms: u64,

    binary_frame: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NativePlayerIdentity {
    HouseFlags,
    PlayerPointer,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct LocalViewIdentity {

    pub(crate) current_house: Option<InternedId>,

    pub(crate) shared_house_source: Option<i8>,

    pub(crate) watching: bool,

    pub(crate) observer_sidebar: bool,
}

impl ScenarioSession {

    pub const fn seed(&self) -> u64 {
        self.seed
    }

    pub fn map_name(&self) -> &str {
        &self.map_name
    }

    pub fn theater(&self) -> &str {
        &self.theater
    }

    pub const fn no_damage(&self) -> bool {
        self.no_damage
    }

    pub const fn free_radar(&self) -> bool {
        self.free_radar
    }

    pub const fn tiberium_grows_flag(&self) -> bool {
        self.tiberium_grows_flag
    }

    pub const fn tiberium_spreads_flag(&self) -> bool {
        self.tiberium_spreads_flag
    }

    pub const fn harvester_immune(&self) -> bool {
        self.harvester_immune
    }

    pub fn truce_harvester_types(
        &self,
        rules: &crate::rules::ruleset::RuleSet,
        interner: &crate::sim::intern::StringInterner,
    ) -> Vec<InternedId> {
        if !self.harvester_immune {
            return Vec::new();
        }
        rules
            .harvester_unit_types
            .iter()
            .filter_map(|type_id| interner.get(type_id))
            .collect()
    }

    pub const fn no_harvester_auto_attack(&self) -> bool {
        self.rule_policy.uses_room_options() && self.game_options.no_harvester_auto_attack
    }

    pub fn no_harvester_auto_attack_spares(
        &self,
        category: crate::map::entities::EntityCategory,
        ty: &crate::rules::object_type::ObjectType,
    ) -> bool {
        use crate::map::entities::EntityCategory;
        self.no_harvester_auto_attack()
            && match category {
                EntityCategory::Unit => ty.harvester || ty.enslaves.is_some(),
                EntityCategory::Infantry => ty.slaved,
                _ => false,
            }
    }

    pub const fn lighting(&self) -> &ScenarioLightingState {
        &self.lighting
    }

    pub fn lighting_mut(&mut self) -> &mut ScenarioLightingState {
        &mut self.lighting
    }

    pub const fn pixel_conversion_bounds(
        &self,
    ) -> crate::util::pixel_conversion::PixelConversionBounds {
        self.pixel_conversion_bounds
    }

    pub const fn map_width(&self) -> u16 {
        self.map_width
    }

    pub const fn map_height(&self) -> u16 {
        self.map_height
    }

    pub const fn map_exceeds_original_size(&self) -> bool {
        self.map_width > 512
    }

    pub const fn mp_start_waypoints(&self) -> &BTreeMap<u32, (u16, u16)> {
        &self.mp_start_waypoints
    }

    pub const fn start_slot_houses(&self) -> &BTreeMap<u32, InternedId> {
        &self.start_slot_houses
    }

    pub const fn game_options(&self) -> &GameOptions {
        &self.game_options
    }

    pub const fn fog_regrow_timer(&self) -> CdTimer {
        self.fog_regrow_timer
    }

    pub const fn shroud_growth_timer(&self) -> CdTimer {
        self.shroud_growth_timer
    }

    pub const fn tick(&self) -> u64 {
        self.tick
    }

    pub const fn total_sim_ms(&self) -> u64 {
        self.total_sim_ms
    }

    pub const fn binary_frame(&self) -> u32 {
        self.binary_frame
    }

    pub(crate) fn commit_native_frame(&mut self, _host_tick_ms: u32) {
        self.binary_frame = self.binary_frame.wrapping_add(1);
        self.total_sim_ms = u64::from(self.binary_frame).saturating_mul(1000)
            / u64::from(crate::util::fixed_math::RA2_LOGIC_FRAMES_PER_SECOND);
    }

    pub(crate) fn complete_tick(&mut self, execute_tick: u64) {
        self.tick = execute_tick;
    }

    pub(crate) fn record_random_seed(&mut self, seed: u64) {
        self.seed = seed;
    }

    pub(crate) fn install_game_options(&mut self, options: GameOptions) {
        self.game_options = options;
    }

    pub(crate) fn poll_fog_regrowth(&mut self, interval_frames: i32) -> bool {
        let frame = self.binary_frame as i32;
        if !self.fog_regrow_timer.expired(frame) {
            return false;
        }
        self.fog_regrow_timer.start(frame, interval_frames);
        true
    }

    pub(crate) fn poll_ice_growth(&mut self, interval_frames: i32) -> bool {
        let frame = self.binary_frame as i32;
        if !self.ice_growth_timer.unwrap_or_default().expired(frame) {
            return false;
        }
        self.ice_growth_timer = Some(CdTimer::started(frame, interval_frames));
        true
    }

    pub(crate) fn poll_shroud_growth(&mut self, interval_frames: i32) -> bool {
        let frame = self.binary_frame as i32;
        if !self.shroud_growth_timer.expired(frame) {
            return false;
        }
        self.shroud_growth_timer.start(frame, interval_frames);
        true
    }

    pub(crate) fn apply_in_game_speed(&mut self, speed: u8) -> bool {
        self.game_options.apply_in_game_speed(speed)
    }

    pub(crate) fn install_current_house(&mut self, owner: Option<InternedId>) {
        self.view.current_house = owner;
    }

    pub(crate) fn install_scenario_side(&mut self, side: i32) {
        self.scenario_side = side;
    }

    pub(crate) fn install_start_slot_houses(
        &mut self,
        table: impl IntoIterator<Item = (u32, InternedId)>,
    ) {
        self.start_slot_houses = table.into_iter().collect();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_seed_for_test(&mut self, value: u64) {
        self.seed = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_no_damage_for_test(&mut self, value: bool) {
        self.no_damage = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_free_radar_for_test(&mut self, value: bool) {
        self.free_radar = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_tiberium_grows_flag_for_test(&mut self, value: bool) {
        self.tiberium_grows_flag = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_tiberium_spreads_flag_for_test(&mut self, value: bool) {
        self.tiberium_spreads_flag = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_harvester_immune_for_test(&mut self, value: bool) {
        self.harvester_immune = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_pixel_conversion_bounds_for_test(
        &mut self,
        value: crate::util::pixel_conversion::PixelConversionBounds,
    ) {
        self.pixel_conversion_bounds = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_map_width_for_test(&mut self, value: u16) {
        self.map_width = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_map_height_for_test(&mut self, value: u16) {
        self.map_height = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_current_house_for_test(&mut self, value: Option<InternedId>) {
        self.install_current_house(value);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn install_shared_house_sources_for_test(
        &mut self,
        source_houses: Vec<u8>,
        local_source: Option<i8>,
    ) {
        self.install_shared_house_sources(source_houses, local_source);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn install_observer_houses_for_test(&mut self, observers: Vec<InternedId>) {
        self.observers = observers;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_scenario_side_for_test(&mut self, side: i32) {
        self.install_scenario_side(side);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_tick_for_test(&mut self, value: u64) {
        self.tick = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_total_sim_ms_for_test(&mut self, value: u64) {
        self.total_sim_ms = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_binary_frame_for_test(&mut self, value: u32) {
        self.binary_frame = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_lighting_for_test(&mut self, value: ScenarioLightingState) {
        self.lighting = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_map_name_for_test(&mut self, value: String) {
        self.map_name = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_theater_for_test(&mut self, value: String) {
        self.theater = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_game_options_for_test(&mut self, value: GameOptions) {
        self.game_options = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn game_options_mut_for_test(&mut self) -> &mut GameOptions {
        &mut self.game_options
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn start_slot_houses_mut_for_test(&mut self) -> &mut BTreeMap<u32, InternedId> {
        &mut self.start_slot_houses
    }

    pub const fn game_mode(&self) -> ScenarioGameMode {
        self.game_mode
    }
    pub const fn execution_topology(&self) -> ExecutionTopology {
        self.game_mode.execution_topology()
    }

    pub(crate) const fn uses_local_player_shroud(&self) -> bool {
        self.rule_policy.uses_campaign_discovery() && !self.execution_topology().is_lockstep()
    }

    pub(crate) const fn local_team_scout_view(&self) -> Option<&LocalViewIdentity> {
        match self.game_mode {
            ScenarioGameMode::Campaign | ScenarioGameMode::Skirmish => Some(&self.view),
            _ => None,
        }
    }

    pub(crate) const fn native_player_identity(&self) -> NativePlayerIdentity {
        if self.game_mode_nonzero() {
            NativePlayerIdentity::PlayerPointer
        } else {
            NativePlayerIdentity::HouseFlags
        }
    }

    pub const fn rule_policy(&self) -> RulePolicy {
        self.rule_policy
    }

    pub const fn uses_campaign_world(&self) -> bool {
        self.campaign.is_some()
            || (self.multiplayer_mode_class.is_none()
                && !self.rule_policy.bootstrap().uses_multiplayer_rules())
    }
    pub(crate) const fn local_view_identity(&self) -> &LocalViewIdentity {
        &self.view
    }

    pub(super) fn with_replay_view(mut self, reconstructed: Option<&Self>) -> Self {
        self.view = reconstructed.map_or_else(LocalViewIdentity::default, |session| session.view);
        self
    }
    pub const fn game_mode_nonzero(&self) -> bool {
        self.game_mode.is_nonzero()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_game_mode(&mut self, mode: ScenarioGameMode) {
        let class = self.multiplayer_mode_class;
        self.install_admission(mode, class, mode.stock_rule_policy(class));
    }

    pub(crate) fn install_admission(
        &mut self,
        mode: ScenarioGameMode,
        class: Option<crate::skirmish_modes::MpModeClass>,
        rule_policy: RulePolicy,
    ) {
        self.game_mode = mode;
        self.multiplayer_mode_class = class;
        let lockstep = mode.execution_topology().is_lockstep();

        self.rule_policy = if lockstep {
            rule_policy.with_counts_player_control_as_human(false)
        } else {
            rule_policy
        };
        if !lockstep {
            self.network_max_ahead_frames = None;
            self.network_command_timing = None;
            self.control_authority = ControlAuthority::default();
        }
    }

    pub(crate) fn has_stock_rule_policy(&self) -> bool {
        self.rule_policy
            == self
                .game_mode
                .stock_rule_policy(self.multiplayer_mode_class)
    }

    pub fn install_network_timing(&mut self, max_ahead_frames: i32) {
        assert!(
            self.game_mode.is_network(),
            "network timing needs an admitted network mode"
        );
        self.network_max_ahead_frames = Some(max_ahead_frames);
    }

    pub fn install_network_command_timing(
        &mut self,
        host_house: i8,
        frame_send_rate: std::num::NonZeroU8,
        houses: impl IntoIterator<Item = i8>,
    ) {
        let ahead = self
            .network_max_ahead_frames
            .expect("admitted network timing");
        self.network_command_timing = Some(crate::sim::command_queue::NetworkCommandTiming::new(
            host_house,
            frame_send_rate,
            ahead as u16,
            houses,
        ));
    }

    pub fn network_command_timing(
        &self,
    ) -> Option<&crate::sim::command_queue::NetworkCommandTiming> {
        self.network_command_timing.as_ref()
    }

    pub(crate) fn generated_event_frame(&self) -> u32 {
        let rate = self
            .network_command_timing()
            .map_or(5, |timing| u32::from(timing.frame_send_rate().get()));
        self.binary_frame
            .wrapping_add(rate)
            .wrapping_div(rate)
            .wrapping_mul(rate)
    }

    pub(crate) fn configure_sequenced_clock(&mut self, frames_per_second: u16) {
        let ahead = self.network_max_ahead_frames.expect("installed timing") as u16;
        let timing = self
            .network_command_timing
            .as_mut()
            .expect("installed timing");
        timing.apply(
            crate::sim::command::TimingRecord {
                house_id: timing.host_house(),
                frame: 0,
                max_ahead: ahead,
                frames_per_second,
                frame_send_rate: std::num::NonZeroU8::new(1).unwrap(),
            },
            ahead,
        );
    }

    pub(crate) fn install_shared_house_sources(
        &mut self,
        source_houses: Vec<u8>,
        local_source: Option<i8>,
    ) {

        if self.has_custom_control_grants() && self.shared_house_sources != source_houses {
            log::warn!("Cannot replace the source roster after control grants are admitted");
            return;
        }
        self.shared_house_sources = source_houses;
        self.view.shared_house_source = local_source;
    }

    pub(crate) fn install_control_grants(
        &mut self,
        houses: &Houses,
        grants: Vec<ControlGrant>,
    ) -> Result<(), ControlGrantError> {
        if grants.is_empty() {
            return Ok(());
        }
        if self.started() || self.tick() != 0 || self.binary_frame() != 0 {
            return Err(ControlGrantError::ScenarioAlreadyStarted);
        }
        if !self.execution_topology().is_lockstep() {
            return Err(ControlGrantError::NotLockstep);
        }
        if self.has_custom_control_grants() {
            return Err(ControlGrantError::GrantsAlreadyAdmitted);
        }

        self.control_authority = ControlAuthority::admit(
            grants,
            houses.len(),
            self.control_grant_source_count(houses),
            |source| self.control_grant_source_house(houses, source),
        )?;
        Ok(())
    }

    pub(crate) fn validate_restored_control_grants(
        &self,
        houses: &Houses,
    ) -> Result<(), ControlGrantError> {
        if self.has_custom_control_grants() && !self.execution_topology().is_lockstep() {
            return Err(ControlGrantError::NotLockstep);
        }
        self.control_authority.validate_restored(
            houses.len(),
            self.control_grant_source_count(houses),
            self.shares_houses(),
            |source| self.control_grant_source_house(houses, source),
        )?;
        if let (Some(width), Some(timing)) = (
            self.admitted_control_source_count(),
            self.network_command_timing(),
        ) && let Some(source) = timing
            .admitted_sources()
            .find(|&source| usize::try_from(source).map_or(true, |source| source >= width))
        {
            return Err(ControlGrantError::InvalidSource(source));
        }
        Ok(())
    }

    fn control_grant_source_count(&self, houses: &Houses) -> usize {
        if self.shares_houses() {
            self.shared_house_sources.len()
        } else {
            houses.len()
        }
    }

    fn control_grant_source_house(&self, houses: &Houses, source: i8) -> Option<usize> {
        let index = self.network_source_house(source)?;
        let house = houses.order().get(index)?;
        (houses.get(house)?.is_human() && !self.observers.contains(house)).then_some(index)
    }

    pub(crate) fn control_scope_for_source(
        &self,
        houses: &Houses,
        source: i8,
        subject: InternedId,
    ) -> ControlScope {
        let Some(&primary) = self
            .network_source_house(source)
            .and_then(|index| houses.order().get(index))
        else {
            return ControlScope::None;
        };
        self.control_authority
            .scope(source, primary, subject, houses)
    }

    pub(crate) fn delegated_control_scope(
        &self,
        houses: &Houses,
        source: i8,
        subject: InternedId,
    ) -> ControlScope {
        usize::try_from(source).map_or(ControlScope::None, |source| {
            self.control_authority
                .delegated_scope(source, subject, houses)
        })
    }

    pub(crate) fn admitted_control_source_count(&self) -> Option<usize> {
        self.control_authority.admitted_source_count()
    }

    pub(crate) fn control_grants(&self) -> &[ControlGrant] {
        self.control_authority.grants()
    }

    pub const fn has_custom_control_grants(&self) -> bool {
        self.control_authority.has_any_grants()
    }

    pub fn shares_houses(&self) -> bool {
        !self.shared_house_sources.is_empty()
    }

    pub fn network_source_house(&self, source: i8) -> Option<usize> {
        let source = usize::try_from(source).ok()?;
        if self.shared_house_sources.is_empty() {
            return Some(source);
        }
        self.shared_house_sources
            .get(source)
            .map(|&house| usize::from(house))
    }

    pub fn network_sources(&self, house_count: usize) -> impl Iterator<Item = (i8, usize)> + '_ {
        let count = if self.shared_house_sources.is_empty() {
            house_count
        } else {
            self.shared_house_sources.len()
        };
        (0..count).filter_map(|source| {
            let source = i8::try_from(source).ok()?;
            Some((source, self.network_source_house(source)?))
        })
    }

    pub(crate) fn local_shared_house_source(&self) -> Option<i8> {
        self.view.shared_house_source
    }

    pub fn watcher(&self) -> bool {
        self.view.watching
    }

    pub(crate) fn install_watcher(&mut self) {
        self.view.watching = true;
    }

    pub fn watcher_observes(&self) -> bool {
        self.view.observer_sidebar
    }

    pub(crate) fn show_observer_sidebar(&mut self, shown: bool) {
        self.view.observer_sidebar = shown;
    }

    pub(crate) fn retire_network_command_source(&mut self, house: i8) {
        if let Some(timing) = self.network_command_timing.as_mut() {
            timing.retire_source(house);
        }
    }

    pub(crate) fn apply_network_timing_record(
        &mut self,
        record: &crate::sim::command::CommandRecord,
        window: &mut crate::sim::command_queue::DoListRetimeWindow,
        publisher: Option<i8>,
    ) -> bool {
        let Some(timing) = self.network_command_timing.as_mut() else {
            return false;
        };
        if let Some(event) = crate::sim::command::TimingRecord::decode(record) {
            if publisher != Some(event.house_id) {
                return false;
            }
            let ahead = window.apply_timing_update(
                event.frame,
                self.network_max_ahead_frames.expect("admitted timing") as u16,
                timing.frame_send_rate(),
                event.max_ahead,
                event.frame_send_rate,

                self.game_options.fog_of_war,
            );
            self.network_max_ahead_frames = Some(i32::from(ahead));
            timing.apply(event, ahead);
            true
        } else if let Some(event) = crate::sim::command::ProcessTimeRecord::decode(record) {
            timing.record_processing_millis(event.house_id, event.milliseconds)
        } else {
            false
        }
    }
    pub const fn start_header(&self) -> crate::map::preview::ScenarioStartHeader {
        self.start_header
    }

    pub(crate) fn install_start_header(
        &mut self,
        header: crate::map::preview::ScenarioStartHeader,
    ) {
        self.start_header = header;
    }

    pub const fn network_max_ahead_frames(&self) -> Option<i32> {
        self.network_max_ahead_frames
    }

    pub const fn uses_jol_frames(&self) -> bool {
        matches!(self.game_mode, ScenarioGameMode::Jol)
            && self.network_max_ahead_frames.is_none()
            && self.network_command_timing.is_none()
    }
    pub const fn multiplayer_mode_class(&self) -> Option<crate::skirmish_modes::MpModeClass> {
        self.multiplayer_mode_class
    }

    pub fn is_observer_house(&self, house: InternedId) -> bool {
        self.observers.contains(&house)
    }
    pub fn observer_houses(&self) -> &[InternedId] {
        &self.observers
    }
    pub(crate) fn install_multiplayer_house_identity(
        &mut self,
        class: crate::skirmish_modes::MpModeClass,
        observers: Vec<InternedId>,
    ) {

        if self.multiplayer_mode_class != Some(class) {
            let use_stock = self.has_stock_rule_policy();
            self.multiplayer_mode_class = Some(class);
            if use_stock {
                self.rule_policy = self.game_mode.stock_rule_policy(Some(class));
            }
        }
        self.observers = observers;
    }

    pub fn install_waypoints(
        &mut self,
        waypoints: &std::collections::HashMap<u32, crate::map::waypoints::Waypoint>,
    ) {
        self.waypoints.clear();
        self.waypoints
            .extend(waypoints.iter().filter_map(|(&index, waypoint)| {
                (index < crate::map::waypoints::WAYPOINT_SLOT_COUNT)
                    .then_some((index, (waypoint.rx as i16, waypoint.ry as i16)))
            }));
    }

    pub fn waypoint_cell(&self, index: i32) -> Option<(i16, i16)> {
        let index = crate::map::waypoints::waypoint_slot(index)?;
        Some(self.waypoints.get(&index).copied().unwrap_or((0, 0)))
    }

    pub(crate) fn waypoint_is_valid(&self, index: i32) -> bool {
        crate::map::waypoints::waypoint_is_defined(index, |index| {
            self.waypoints.get(&index).copied()
        })
    }

    pub(crate) fn defined_waypoint_cells(&self) -> impl Iterator<Item = (i16, i16)> + '_ {
        self.waypoints
            .range(..crate::map::waypoints::WAYPOINT_SLOT_COUNT)
            .map(|(_, &cell)| cell)
            .filter(|&cell| cell != (0, 0))
    }

    pub fn first_multiplayer_start(&self) -> Option<crate::map::waypoints::Waypoint> {
        self.waypoints
            .range(crate::map::waypoints::MULTIPLAYER_START_WAYPOINTS)
            .next()
            .map(|(&index, &(rx, ry))| crate::map::waypoints::Waypoint {
                index,
                rx: rx as u16,
                ry: ry as u16,
            })
    }

    pub(crate) const fn computer_slot_has_team(&self) -> bool {
        self.computer_slot_has_team
    }

    pub(crate) fn set_computer_slot_has_team(&mut self) {
        self.computer_slot_has_team = true;
    }

    pub fn install_jol_start(&mut self, tournament: i32, squad_lists: [Vec<String>; 2]) {
        self.jol_tournament = tournament;
        self.jol_squad_lists = squad_lists;
    }

    pub fn jol_tournament_game(&self) -> bool {
        self.game_mode == ScenarioGameMode::Jol && self.jol_tournament != 0
    }

    pub(crate) const fn jol_tournament(&self) -> i32 {
        self.jol_tournament
    }

    pub(crate) fn jol_squad_lists(&self) -> &[Vec<String>; 2] {
        &self.jol_squad_lists
    }

    pub const fn fixed_alliance(&self) -> bool {
        self.fixed_alliance
    }

    pub(crate) fn set_fixed_alliance(&mut self, fixed: bool) {
        self.fixed_alliance = fixed;
    }

    pub const fn input_locked(&self) -> bool {
        self.input_locked
    }

    pub(crate) fn lock_input(&mut self) -> bool {
        std::mem::replace(&mut self.input_locked, true)
    }

    pub(crate) fn unlock_input(&mut self) -> bool {
        std::mem::replace(&mut self.input_locked, false)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_input_locked_for_test(&mut self, locked: bool) {
        self.input_locked = locked;
    }

    pub(crate) fn chrono_screen(
        &self,
    ) -> &crate::sim::superweapon::chrono_screen::ChronoScreenState {
        &self.chrono_screen
    }

    pub fn chrono_screen_active(&self) -> bool {
        self.chrono_screen.active()
    }

    pub(crate) fn start_chrono_screen_state(&mut self, duration: i32) -> bool {
        let admitted = self.chrono_screen.start(duration, self.input_locked);
        if admitted {
            self.input_locked = true;
        }
        admitted
    }

    pub(crate) fn step_chrono_screen_state(
        &mut self,
    ) -> Vec<crate::sim::superweapon::chrono_screen::ChronoScreenCommand> {
        let commands = self.chrono_screen.step();
        if commands.contains(&crate::sim::superweapon::chrono_screen::ChronoScreenCommand::Finish)
            && !self.chrono_screen.prior_input_locked()
        {
            self.input_locked = false;
        }
        commands
    }

    pub const fn started(&self) -> bool {
        self.started
    }

    pub fn publish_started(&mut self) {
        self.started = true;
    }

    pub fn retire_started(&mut self) {
        self.started = false;
    }

    pub(super) fn initialize_campaign_startup(
        &mut self,
        difficulty: i32,
        mission_counter: i32,
        game_options: Option<&GameOptions>,
        campaign_index: i32,
        restart_carry_over: crate::sim::campaign_carry_over::CampaignCarryOver,
        authored_fog_of_war: Option<bool>,
    ) -> Result<(), CampaignScenarioStartupError> {
        if self.rule_policy.bootstrap().uses_multiplayer_rules() {
            return Err(CampaignScenarioStartupError::NonCampaignMode);
        }
        if self.campaign.is_some() {
            return Err(CampaignScenarioStartupError::AlreadyInstalled);
        }
        let player_difficulty = HouseDifficulty::from_native(difficulty)
            .ok_or(CampaignScenarioStartupError::InvalidDifficulty(difficulty))?;
        let computer_difficulty = HouseDifficulty::from_native(2 - difficulty)
            .expect("the admitted menu row has a complementary computer row");

        self.game_options
            .install_campaign_startup(game_options, authored_fog_of_war);
        self.campaign = Some(CampaignScenarioState {
            campaign_index,
            restart_carry_over,
            mission_counter,
            player_difficulty,
            computer_difficulty,
        });
        Ok(())
    }

    pub fn campaign_mission_counter(&self) -> Option<i32> {
        self.campaign.map(|campaign| campaign.mission_counter)
    }

    pub fn campaign_index(&self) -> Option<i32> {
        self.campaign.map(|campaign| campaign.campaign_index)
    }

    pub fn campaign_map_stage(&self) -> u16 {
        self.campaign_map_stage
    }

    pub(super) fn set_campaign_map_stage(&mut self, stage: u16) {
        self.campaign_map_stage = stage;
    }

    pub fn campaign_restart_carry_over(
        &self,
    ) -> Option<crate::sim::campaign_carry_over::CampaignCarryOver> {
        self.campaign.map(|campaign| campaign.restart_carry_over)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn initialize_campaign_for_test(
        &mut self,
        index: i32,
        counter: i32,
        record: crate::sim::campaign_carry_over::CampaignCarryOver,
    ) {
        self.initialize_campaign_startup(1, counter, None, index, record, None)
            .expect("synthetic campaign admission");
    }

    pub fn reset_campaign_mission_counter_on_shell_exit(&mut self) {
        if let Some(campaign) = &mut self.campaign {
            campaign.mission_counter = 1;
        }
    }

    pub fn campaign_house_difficulties(&self) -> Option<(HouseDifficulty, HouseDifficulty)> {
        self.campaign
            .map(|campaign| (campaign.player_difficulty, campaign.computer_difficulty))
    }

    pub fn current_house(&self) -> Option<InternedId> {
        self.view.current_house
    }

    pub(crate) const fn outcome_request(
        &self,
    ) -> Option<crate::sim::house_state::HouseOutcomeKind> {
        use crate::sim::house_state::HouseOutcomeKind;
        if self.victory_requested {
            Some(HouseOutcomeKind::Victory)
        } else if self.defeat_requested {
            Some(HouseOutcomeKind::Defeat)
        } else {
            None
        }
    }

    pub(crate) fn admit_outcome(&mut self, kind: crate::sim::house_state::HouseOutcomeKind) {
        match kind {
            crate::sim::house_state::HouseOutcomeKind::Victory => self.victory_requested = true,
            crate::sim::house_state::HouseOutcomeKind::Defeat => self.defeat_requested = true,
        }
    }

    pub const fn scenario_side(&self) -> i32 {
        self.scenario_side
    }

    pub(crate) fn fold_identity(
        &self,
        house_order: &[InternedId],
        hasher: &mut impl std::hash::Hasher,
    ) {
        let s = self;
        s.seed.hash(hasher);
        s.map_name.hash(hasher);
        s.theater.hash(hasher);
        s.game_mode.hash(hasher);
        s.multiplayer_mode_class.hash(hasher);
        if !s.has_stock_rule_policy() {
            b"scenario-rule-policy-v1".hash(hasher);
            s.rule_policy.hash(hasher);
        }
        if let Some(source_count) = s.admitted_control_source_count() {
            b"scenario-control-grants-v2".hash(hasher);
            source_count.hash(hasher);
            s.shared_house_sources.hash(hasher);
            s.control_authority.grants().hash(hasher);
        }
        s.network_max_ahead_frames.hash(hasher);
        if let Some(timing) = &s.network_command_timing {
            b"network-command-timing-v1".hash(hasher);
            timing.hash(hasher);
        }
        s.start_header.hash(hasher);

        if let Some(campaign) = s.campaign {
            b"scenario-campaign-startup-v1".hash(hasher);
            campaign.hash(hasher);
        }
        if s.campaign_map_stage != 0 {
            b"scenario-map-stage-v1".hash(hasher);
            s.campaign_map_stage.hash(hasher);
        }
        if s.scenario_paused() || s.scenario_pause_timed() {
            b"scenario-pause-v1".hash(hasher);
            s.scenario_pause.hash(hasher);
        }
        if s.input_locked {
            b"scenario-input-lock-v1".hash(hasher);
        }
        if s.chrono_screen.active() {
            b"scenario-chrono-screen-v1".hash(hasher);
            s.chrono_screen.hash(hasher);
        }
        if !s.scenario_countdown.is_default() {
            b"scenario-countdown-v1".hash(hasher);
            s.scenario_countdown.hash(hasher);
        }
        if s.shroud_growth_timer != initial_map_regrowth_timer() {
            b"scenario-shroud-growth-timer-v1".hash(hasher);
            s.shroud_growth_timer.hash(hasher);
        }
        if s.fog_regrow_timer != initial_map_regrowth_timer() {
            b"scenario-fog-regrow-timer-v1".hash(hasher);
            s.fog_regrow_timer.hash(hasher);
        }
        if let Some(timer) = s.ice_growth_timer {
            b"scenario-ice-growth-timer-v1".hash(hasher);
            timer.hash(hasher);
        }
        let (money, cap) = s.campaign_money_policy();
        if money != crate::util::native_x87::NativeF64Bits::POSITIVE_ZERO || cap != 0 {
            b"scenario-campaign-money-policy-v1".hash(hasher);
            money.hash(hasher);
            cap.hash(hasher);
        }
        if !s.waypoints.is_empty() {
            b"scenario-waypoints-v1".hash(hasher);
            s.waypoints.hash(hasher);
        }

        if s.no_damage {
            b"scenario-no-damage-v1".hash(hasher);
        }

        if s.free_radar {
            b"scenario-free-radar-v1".hash(hasher);
        }
        if s.ignore_global_ai_triggers {
            b"scenario-ignore-global-ai-triggers-v1".hash(hasher);
        }
        if s.train_crate {
            b"scenario-train-crate-v1".hash(hasher);
        }
        if s.truck_crate {
            b"scenario-truck-crate-v1".hash(hasher);
        }
        if !s.tiberium_death_to_visceroid {
            b"scenario-no-tiberium-death-to-visceroid-v1".hash(hasher);
        }
        if s.vein_growth != 1 {
            b"scenario-vein-growth".hash(hasher);
            s.vein_growth.hash(hasher);
        }
        if s.ice_growth != 1 {
            b"scenario-ice-growth-v1".hash(hasher);
            s.ice_growth.hash(hasher);
        }

        if s.tiberium_grows_flag {
            b"scenario-tiberium-grows-v1".hash(hasher);
        }
        if s.tiberium_spreads_flag {
            b"scenario-tiberium-spreads-v1".hash(hasher);
        }

        if s.harvester_immune {
            b"scenario-harvester-immune-v1".hash(hasher);
        }
        if s.computer_slot_has_team {
            b"scenario-computer-slot-team-v1".hash(hasher);
        }
        if s.jol_tournament != 0 {
            b"scenario-wol-tournament-v1".hash(hasher);
            s.jol_tournament.hash(hasher);
        }
        if s.fixed_alliance {
            b"scenario-fixed-alliance-v1".hash(hasher);
        }
        (s.map_width, s.map_height).hash(hasher);
        s.mp_start_waypoints.len().hash(hasher);
        for (idx, cell) in &s.mp_start_waypoints {
            idx.hash(hasher);
            cell.hash(hasher);
        }
        s.start_slot_houses.len().hash(hasher);
        for (idx, owner) in &s.start_slot_houses {
            idx.hash(hasher);
            owner.hash(hasher);
        }
        house_order.hash(hasher);

        let lighting = &s.lighting;
        lighting.normal.ambient_percent.hash(hasher);
        lighting.normal.red_percent.hash(hasher);
        lighting.normal.green_percent.hash(hasher);
        lighting.normal.blue_percent.hash(hasher);
        lighting.normal.ground_units.hash(hasher);
        lighting.normal.level_units.hash(hasher);
        lighting.ion.ambient_percent.hash(hasher);
        lighting.ion.red_percent.hash(hasher);
        lighting.ion.green_percent.hash(hasher);
        lighting.ion.blue_percent.hash(hasher);
        lighting.ion.ground_units.hash(hasher);
        lighting.ion.level_units.hash(hasher);
        lighting.current_ambient.hash(hasher);
        lighting.target_ambient.hash(hasher);
        let profile_tag = |profile| match profile {
            ScenarioLightingProfile::Normal => 0u8,
            ScenarioLightingProfile::Ion => 1u8,
            ScenarioLightingProfile::Dominator => 2u8,
            ScenarioLightingProfile::Nuke => 3u8,
        };
        profile_tag(lighting.selected_profile).hash(hasher);
        lighting.transition_timer.start_frame().hash(hasher);
        lighting.transition_timer.duration().hash(hasher);

        if lighting.dominator != ScenarioLightProfileUnits::dominator_default()
            || lighting.dominator_change_rate != 1
        {
            0x357cu16.hash(hasher);
            lighting.dominator.hash(hasher);
            lighting.dominator_change_rate.hash(hasher);
        }

        if lighting.nuke_change_rate != crate::map::lighting::NUKE_CHANGE_RATE_DEFAULT
            || lighting.nuke_flash != NukeFlash::OFF
        {
            0x3578u16.hash(hasher);
            lighting.nuke_change_rate.hash(hasher);
            lighting.nuke_flash.hash(hasher);
        }
        if lighting.ambient_change_overrides != [None; 2] {
            0x1668u16.hash(hasher);
            lighting.ambient_change_overrides.hash(hasher);
        }
        if let Some(light) = lighting.ares_light {
            b"ares-sw-light-v1".hash(hasher);
            light.hash(hasher);
        }
    }

    pub(crate) fn fold_game_options(&self, hasher: &mut impl std::hash::Hasher) {
        let opts = &self.game_options;
        opts.short_game.hash(hasher);
        opts.bases.hash(hasher);
        opts.bridges_destroyable.hash(hasher);
        opts.super_weapons.hash(hasher);
        opts.build_off_ally.hash(hasher);
        opts.crates.hash(hasher);
        opts.mcv_redeploy.hash(hasher);
        opts.fog_of_war.hash(hasher);
        opts.shroud.hash(hasher);
        opts.tiberium_grows.hash(hasher);
        opts.multi_engineer.hash(hasher);
        opts.harvester_truce.hash(hasher);
        opts.ally_change_allowed.hash(hasher);
        opts.bans.hash(hasher);
        opts.starting_credits.hash(hasher);
        opts.unit_count.hash(hasher);
        opts.tech_level.hash(hasher);
        opts.game_speed.hash(hasher);
        opts.ai_difficulty.hash(hasher);
        opts.ai_players.hash(hasher);

        if opts.no_harvester_auto_attack {
            b"no-harvester-auto-attack-v1".hash(hasher);
        }
    }

    pub const fn ignore_global_ai_triggers(&self) -> bool {
        self.ignore_global_ai_triggers
    }

    pub const fn train_crate(&self) -> bool {
        self.train_crate
    }

    pub const fn truck_crate(&self) -> bool {
        self.truck_crate
    }

    pub(crate) const fn tiberium_death_to_visceroid(&self) -> bool {
        self.tiberium_death_to_visceroid
    }

    pub(crate) fn read_map_tiberium_death_to_visceroid(&mut self, map_value: Option<bool>) {
        self.tiberium_death_to_visceroid =
            map_value.unwrap_or(tiberium_death_to_visceroid_default());
    }

    pub const fn ice_growth_enabled(&self) -> bool {
        self.ice_growth != 0
    }

    pub(crate) fn toggle_train_crate(&mut self) {
        self.train_crate = !self.train_crate;
    }

    pub const fn vein_growth_enabled(&self) -> bool {
        self.vein_growth != 0
    }

    pub(crate) fn set_vein_growth(&mut self, value: i32) {
        self.vein_growth = value as u8;
    }

    pub(crate) fn set_ice_growth(&mut self, value: i32) {
        self.ice_growth = value as u8;
    }

    pub(crate) fn campaign_money_policy(&self) -> (crate::util::native_x87::NativeF64Bits, i32) {
        (
            self.carry_over_money
                .unwrap_or(crate::util::native_x87::NativeF64Bits::POSITIVE_ZERO),
            self.carry_over_cap,
        )
    }

    pub fn from_descriptor(desc: &ScenarioDescriptor) -> Self {
        Self {
            seed: u64::from(desc.seed),
            map_name: crate::map::source::portable_map_name(&desc.map_name).to_owned(),
            theater: desc.theater.clone(),
            game_mode: match desc.rule_policy.bootstrap() {
                BootstrapRuleProfile::Campaign => ScenarioGameMode::Campaign,
                BootstrapRuleProfile::Multiplayer => ScenarioGameMode::Skirmish,
            },
            multiplayer_mode_class: None,
            rule_policy: desc.rule_policy,
            observers: Vec::new(),
            network_max_ahead_frames: None,
            network_command_timing: None,
            shared_house_sources: Vec::new(),
            control_authority: ControlAuthority::default(),
            view: LocalViewIdentity::default(),
            start_header: crate::map::preview::ScenarioStartHeader::default(),
            campaign: None,
            campaign_map_stage: 0,
            input_locked: false,
            chrono_screen: crate::sim::superweapon::chrono_screen::ChronoScreenState::default(),
            scenario_pause: pause::ScenarioPause::default(),
            scenario_countdown: countdown::ScenarioCountdown::new(desc.timer_inherit),
            carry_over_money: desc.carry_over_money,
            carry_over_cap: desc.carry_over_cap.unwrap_or(0),
            started: false,
            no_damage: desc.no_damage,
            free_radar: desc.free_radar,
            ignore_global_ai_triggers: desc.ignore_global_ai_triggers,
            train_crate: desc.train_crate,
            truck_crate: desc.truck_crate,
            tiberium_death_to_visceroid: tiberium_death_to_visceroid_default(),
            ice_growth: u8::from(desc.ice_growth_enabled.unwrap_or(true)),
            vein_growth: u8::from(desc.vein_growth_enabled.unwrap_or(true)),
            tiberium_grows_flag: desc.tiberium_grows_flag,
            tiberium_spreads_flag: desc.tiberium_spreads_flag,
            harvester_immune: desc.harvester_immune,
            computer_slot_has_team: false,
            jol_tournament: 0,
            jol_squad_lists: Default::default(),
            fixed_alliance: false,
            lighting: desc.lighting,
            pixel_conversion_bounds: desc.pixel_conversion_bounds,
            map_width: desc.map_width,
            map_height: desc.map_height,
            mp_start_waypoints: desc.mp_start_waypoints.clone(),
            waypoints: BTreeMap::new(),
            start_slot_houses: BTreeMap::new(),
            victory_requested: false,
            defeat_requested: false,
            scenario_side: 0,
            game_options: GameOptions::default(),
            shroud_growth_timer: initial_map_regrowth_timer(),
            fog_regrow_timer: initial_map_regrowth_timer(),
            ice_growth_timer: None,
            tick: 0,
            total_sim_ms: 0,
            binary_frame: 0,
        }
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;
    use crate::sim::world::Simulation;

    #[test]
    fn jol_round_trips_existing_replay_fields() {
        let mut session = ScenarioSession::from_descriptor(&ScenarioDescriptor::default());
        session.set_game_mode(ScenarioGameMode::Jol);
        session.install_jol_start(1, [vec!["Alpha".to_owned()], Vec::new()]);

        let saved = serde_json::to_value(&session).unwrap();
        assert_eq!(saved["game_mode"], "Wol");
        assert_eq!(saved["wol_tournament"], 1);
        assert_eq!(saved["wol_squad_lists"][0][0], "Alpha");

        let restored: ScenarioSession = serde_json::from_value(saved).unwrap();
        assert_eq!(restored.game_mode, ScenarioGameMode::Jol);
        assert!(restored.jol_tournament_game());
    }

    fn shared_source_grant_fixture() -> (Simulation, InternedId) {
        use crate::sim::control_authority::ControlGrantLevel;
        use crate::sim::house_state::HouseState;

        let mut sim = Simulation::new();
        for (index, name, human) in [
            (0, "Primary", true),
            (1, "Alternate", true),
            (2, "AI", false),
        ] {
            let owner = sim.intern(name);
            sim.houses
                .register(HouseState::new(owner, index, None, human, 0, 1));
        }
        crate::sim::world::install_session_mode(
            &mut sim.session,
            &mut sim.mapgen_rng,
            ScenarioGameMode::Lan,
        );
        sim.session
            .install_shared_house_sources(vec![0, 0], Some(0));
        crate::sim::world::install_control_grants(
            &mut sim.session,
            &sim.houses,
            vec![ControlGrant {
                source: 1,
                house: 2,
                level: ControlGrantLevel::FullControl,
            }],
        )
        .unwrap();
        let target = sim.interner.get("AI").unwrap();
        (sim, target)
    }

    #[test]
    fn switching_off_lockstep_clears_the_admitted_grants() {
        let (mut sim, target) = shared_source_grant_fixture();
        assert_eq!(
            crate::sim::world::control_scope_for_source(&sim.session, &sim.houses, 1, target),
            ControlScope::FullControl
        );

        crate::sim::world::install_session_mode(
            &mut sim.session,
            &mut sim.mapgen_rng,
            ScenarioGameMode::Skirmish,
        );

        assert!(!sim.session.has_custom_control_grants());
        assert_eq!(
            crate::sim::world::control_scope_for_source(&sim.session, &sim.houses, 1, target),
            ControlScope::None
        );
        sim.session
            .validate_restored_control_grants(&sim.houses)
            .unwrap();
    }

    #[test]
    fn admitted_grants_keep_the_source_roster_but_allow_local_view_changes() {
        let (mut sim, target) = shared_source_grant_fixture();
        let hash = sim.state_hash();

        sim.session
            .install_shared_house_sources(vec![0, 1], Some(1));
        assert_eq!(sim.session.network_source_house(1), Some(0));
        assert_eq!(sim.session.local_shared_house_source(), Some(0));
        assert_eq!(
            crate::sim::world::control_scope_for_source(&sim.session, &sim.houses, 1, target),
            ControlScope::FullControl
        );

        sim.session
            .install_shared_house_sources(vec![0, 0], Some(1));
        assert_eq!(sim.session.local_shared_house_source(), Some(1));
        assert_eq!(sim.state_hash(), hash);
    }

    #[test]
    fn custom_authority_hash_distinguishes_the_admitted_source_roster_width() {
        use crate::sim::control_authority::ControlGrantLevel;
        use crate::sim::house_state::HouseState;

        let mut narrow = Simulation::new();
        for (index, (name, human)) in [("Player", true), ("Third", false)].into_iter().enumerate() {
            let id = narrow.intern(name);
            crate::sim::world::register_house(
                &mut narrow.houses,
                HouseState::new(id, index as u8, None, human, 0, 1),
            );
        }
        crate::sim::world::install_session_mode(
            &mut narrow.session,
            &mut narrow.mapgen_rng,
            ScenarioGameMode::Lan,
        );
        let added = narrow.intern("Additional");
        let mut wide = narrow.clone();
        let late_house = HouseState::new(added, 2, None, true, 0, 1);
        let grant = ControlGrant {
            source: 0,
            house: 1,
            level: ControlGrantLevel::FullControl,
        };
        narrow.install_control_grants(vec![grant]).unwrap();
        crate::sim::world::register_house(&mut narrow.houses, late_house.clone());
        crate::sim::world::register_house(&mut wide.houses, late_house);
        wide.install_control_grants(vec![grant]).unwrap();

        assert_eq!(
            narrow.control_scope_for_source(2, added),
            ControlScope::None
        );
        assert_eq!(
            wide.control_scope_for_source(2, added),
            ControlScope::OwnFull
        );
        assert_ne!(narrow.state_hash(), wide.state_hash());
        narrow
            .session
            .validate_restored_control_grants(&narrow.houses)
            .unwrap();
    }

    #[test]
    fn custom_restore_rejects_a_timing_source_outside_the_authority_roster() {
        use crate::sim::control_authority::ControlGrantLevel;
        use crate::sim::house_state::HouseState;

        let mut sim = Simulation::new();
        for (index, (name, human)) in [("Player", true), ("Ally", true), ("Third", false)]
            .into_iter()
            .enumerate()
        {
            let id = sim.intern(name);
            crate::sim::world::register_house(
                &mut sim.houses,
                HouseState::new(id, index as u8, None, human, 0, 1),
            );
        }
        crate::sim::world::install_session_mode(
            &mut sim.session,
            &mut sim.mapgen_rng,
            ScenarioGameMode::Lan,
        );
        crate::sim::world::install_network_timing(&mut sim.session, 10);
        sim.network_command_queues()
            .install_timing(0, std::num::NonZeroU8::MIN, [0, 1]);
        crate::sim::world::install_control_grants(
            &mut sim.session,
            &sim.houses,
            vec![ControlGrant {
                source: 0,
                house: 2,
                level: ControlGrantLevel::FullControl,
            }],
        )
        .unwrap();
        let mut serialized = serde_json::to_value(&sim.session).unwrap();
        serialized["control_authority"]["delegated"]["source_count"] = 1.into();
        let corrupted: ScenarioSession = serde_json::from_value(serialized).unwrap();

        assert_eq!(
            corrupted.validate_restored_control_grants(&sim.houses),
            Err(ControlGrantError::InvalidSource(1)),
        );
    }

    #[test]
    fn campaign_startup_retains_literal_rows_counter_and_identity() {
        for difficulty in 0..=2 {
            let mut sim = Simulation::from_descriptor(&ScenarioDescriptor::default());
            let hash_before = sim.state_hash();
            sim.session
                .initialize_campaign_startup(
                    difficulty,
                    7,
                    None,
                    0,
                    crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
                    None,
                )
                .unwrap();
            assert_eq!(
                sim.projected_in_game_options_speed(),
                Some(2),
                "ordinary campaigns use Main_Tick's two-bucket speed"
            );
            assert_eq!(sim.session.campaign_mission_counter(), Some(7));
            assert_eq!(
                sim.session.campaign_house_difficulties(),
                Some((
                    HouseDifficulty::from_native(difficulty).unwrap(),
                    HouseDifficulty::from_native(2 - difficulty).unwrap(),
                ))
            );
            assert_ne!(sim.state_hash(), hash_before);
            let current = sim.interner.intern("campaign current House");
            sim.session.install_current_house(Some(current));
            let hash = sim.state_hash();
            let bytes = serde_json::to_vec(&sim.session).unwrap();
            *sim.session = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(sim.session.campaign_mission_counter(), Some(7));
            assert_eq!(sim.session.current_house(), Some(current));
            assert_eq!(sim.state_hash(), hash);
            assert_eq!(
                sim.session.initialize_campaign_startup(
                    difficulty,
                    1,
                    None,
                    0,
                    crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
                    None,
                ),
                Err(CampaignScenarioStartupError::AlreadyInstalled)
            );
            sim.session.reset_campaign_mission_counter_on_shell_exit();
            assert_eq!(sim.session.campaign_mission_counter(), Some(1));
            assert_eq!(
                sim.session.campaign_house_difficulties(),
                Some((
                    HouseDifficulty::from_native(difficulty).unwrap(),
                    HouseDifficulty::from_native(2 - difficulty).unwrap(),
                ))
            );
            assert_eq!(sim.session.current_house(), Some(current));
        }
    }

    #[test]
    fn campaign_startup_rejects_wrong_family_and_outside_ui_rows_without_mutation() {
        let mut offline = Simulation::from_descriptor(&ScenarioDescriptor {
            rule_policy: RulePolicy::stock_multiplayer(),
            ..Default::default()
        });
        let hash = offline.state_hash();
        assert_eq!(
            offline.session.initialize_campaign_startup(
                1,
                1,
                None,
                0,
                crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
                None,
            ),
            Err(CampaignScenarioStartupError::NonCampaignMode)
        );
        assert_eq!(offline.state_hash(), hash);
        assert_eq!(offline.session.campaign_mission_counter(), None);
        offline
            .session
            .reset_campaign_mission_counter_on_shell_exit();
        assert_eq!(offline.state_hash(), hash);

        for difficulty in [-1, 3, i32::MAX] {
            let mut sim = Simulation::from_descriptor(&ScenarioDescriptor::default());
            let hash = sim.state_hash();
            assert_eq!(
                sim.session.initialize_campaign_startup(
                    difficulty,
                    1,
                    None,
                    0,
                    crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
                    None,
                ),
                Err(CampaignScenarioStartupError::InvalidDifficulty(difficulty))
            );
            assert_eq!(sim.state_hash(), hash);
            assert_eq!(sim.session.campaign_mission_counter(), None);
        }
    }

    #[test]
    fn cncnet_campaign_options_enter_the_session_owner_and_survive_persistence() {
        let mut sim = Simulation::from_descriptor(&ScenarioDescriptor::default());
        let options = GameOptions {
            game_speed: 5,
            build_off_ally: false,
            ..Default::default()
        };
        sim.session
            .initialize_campaign_startup(
                1,
                1,
                Some(&options),
                0,
                crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
                None,
            )
            .unwrap();
        assert_eq!(sim.projected_in_game_options_speed(), Some(5));
        assert!(!sim.session.game_options.build_off_ally);
        let hash = sim.state_hash();
        let encoded = serde_json::to_vec(&sim.session).unwrap();
        *sim.session = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(sim.state_hash(), hash);
        assert_eq!(sim.projected_in_game_options_speed(), Some(5));
        let other = GameOptions {
            game_speed: 2,
            ..Default::default()
        };
        assert!(
            sim.session
                .initialize_campaign_startup(
                    1,
                    1,
                    Some(&other),
                    0,
                    crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
                    None,
                )
                .is_err()
        );
        assert_eq!(
            sim.state_hash(),
            hash,
            "failed admission must not overwrite live options"
        );
    }

    #[test]
    fn campaign_startup_resets_fog_and_reads_the_authored_special_flag() {
        let options = GameOptions {
            game_speed: 5,
            fog_of_war: true,
            ..Default::default()
        };
        for (body, expected) in [("", false), ("FogOfWar=yes", true)] {
            let mut sim = Simulation::from_descriptor(&ScenarioDescriptor::default());
            let map =
                crate::rules::ini_parser::IniFile::from_str(&format!("[SpecialFlags]\n{body}"));
            let flags = crate::map::basic::parse_special_flags_section(&map);
            sim.session
                .initialize_campaign_startup(
                    1,
                    1,
                    Some(&options),
                    0,
                    crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
                    flags.fog_of_war,
                )
                .unwrap();
            assert_eq!(sim.session.game_options().fog_of_war, expected);
            assert_eq!(sim.session.game_options().game_speed, 5);
        }
    }

    #[test]
    fn house_classification_cannot_read_local_player_control_in_lockstep() {
        let mut session = ScenarioSession::from_descriptor(&ScenarioDescriptor::default());
        let mode = ScenarioGameMode::Skirmish;
        let policy = mode
            .stock_rule_policy(None)
            .with_counts_player_control_as_human(true);
        session.install_admission(mode, None, policy);
        assert!(session.rule_policy().counts_player_control_as_human());

        session.install_admission(ScenarioGameMode::Lan, None, policy);
        assert!(!session.rule_policy().counts_player_control_as_human());
    }

    #[test]
    fn campaign_bootstrap_ignores_multiplayer_class_and_projects_lockstep_player_control() {
        let cooperative = Some(crate::skirmish_modes::MpModeClass::Cooperative);
        let profile = BootstrapRuleProfile::Campaign;
        assert_eq!(
            ScenarioGameMode::Campaign.stock_rule_policy_for_bootstrap(profile, cooperative),
            RulePolicy::stock_campaign()
        );
        for mode in [ScenarioGameMode::Lan, ScenarioGameMode::Jol] {
            let rules = mode.stock_rule_policy_for_bootstrap(profile, cooperative);
            assert_eq!(
                rules,
                RulePolicy::stock_campaign()
                    .with_allows_ownerless_terrain_logic(false)
                    .with_counts_player_control_as_human(false)
            );
        }
    }

    #[test]
    fn from_descriptor_equals_with_seed_widened() {
        let mut a = Simulation::from_descriptor(&ScenarioDescriptor {
            seed: 0xDEAD_BEEF,
            ..Default::default()
        });
        let b = Simulation::with_seed(0xDEAD_BEEF);
        assert_eq!(a.session.seed, 0xDEAD_BEEF_u64);
        assert_eq!(a.scenario_rng.state(), b.scenario_rng.state());
        assert_eq!(a.main_rng.state(), b.main_rng.state());
        assert_eq!(a.mapgen_rng.state(), b.mapgen_rng.state());

        assert!(a.native_unique_ids.is_none());
        assert_eq!(b.native_unique_ids.as_ref().unwrap().current_raw(), 0);
        assert_ne!(a.state_hash(), b.state_hash());
        *a.native_unique_ids =
            Some(crate::sim::native_identity::NativeUniqueIdCursor::for_synthetic_simulation());
        assert_eq!(a.state_hash(), b.state_hash());
    }

    #[test]
    fn gsi_04_20_lighting_defaults_and_due_rungs_clamp_both_directions() {
        let mut lighting = ScenarioLightingState::default();
        assert_eq!(lighting.normal, ScenarioLightProfileUnits::normal_default());
        assert_eq!(lighting.ion, ScenarioLightProfileUnits::ion_default());
        assert_eq!(lighting.transition_timer, CdTimer::started(0, 0));

        lighting.select(ScenarioLightingProfile::Ion);
        assert!(lighting.advance_transition_if_due(0, true, 180, 20));
        assert_eq!(lighting.current_ambient, 87);
        assert_eq!(lighting.transition_timer, CdTimer::started(0, 180));

        lighting.select(ScenarioLightingProfile::Normal);
        assert!(!lighting.advance_transition_if_due(179, true, 180, 20));
        assert_eq!(lighting.current_ambient, 87);
        assert!(lighting.advance_transition_if_due(180, true, 180, 20));
        assert_eq!(lighting.current_ambient, 100);

        lighting.select(ScenarioLightingProfile::Ion);
        assert!(!lighting.advance_transition_if_due(360, false, 180, 20));
        assert_eq!(lighting.current_ambient, 100);
        assert_eq!(lighting.transition_timer, CdTimer::started(180, 180));
    }

    #[test]
    fn gsi_04_20_lighting_config_runtime_selection_and_timer_are_hashed() {
        let baseline = Simulation::new().state_hash();
        let assert_differs = |mutate: fn(&mut ScenarioLightingState)| {
            let mut sim = Simulation::new();
            mutate(&mut sim.session.lighting);
            assert_ne!(sim.state_hash(), baseline);
        };

        assert_differs(|lighting| lighting.normal.red_percent += 1);
        assert_differs(|lighting| lighting.ion.blue_percent += 1);
        assert_differs(|lighting| lighting.current_ambient -= 1);
        assert_differs(|lighting| lighting.target_ambient -= 1);
        assert_differs(|lighting| lighting.selected_profile = ScenarioLightingProfile::Ion);
        assert_differs(|lighting| lighting.transition_timer = CdTimer::from_raw(1, 0));
        assert_differs(|lighting| lighting.transition_timer = CdTimer::from_raw(0, 1));
    }

    #[test]
    fn mp_sibling_rng_state_matches_after_seed_sync() {
        use crate::map::entities::{EntityCategory, MapEntity};
        use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
        use crate::sim::command::{Command, CommandEnvelope};

        fn build(seed: u32, rules: &RuleSet) -> Simulation {
            let mut sim = Simulation::from_descriptor(&ScenarioDescriptor {
                seed,
                ..Default::default()
            });

            *sim.native_unique_ids =
                Some(crate::sim::native_identity::NativeUniqueIdCursor::for_synthetic_simulation());
            crate::sim::arena_fixture::flat_ground(&mut sim, rules);
            let entity = MapEntity {
                owner: "Americans".to_string(),
                type_id: "MTNK".to_string(),
                health: 256,
                cell_x: 2,
                cell_y: 2,
                facing: 64,
                category: EntityCategory::Unit,
                sub_cell: 0,
                veterancy: Some(0),
                high: false,
                mission: None,
                recruitable_a: true,
                recruitable_b: true,
                group: -1,
                follows: None,
                structure_columns: Default::default(),
                structure_ai_sellable: false,
                structure_ai_repairable: false,
                structure_online: true,
                trigger_tag: None,
            };
            sim.spawn_from_map(&[entity], Some(rules));
            sim
        }
        fn run_300(sim: &mut Simulation, rules: &RuleSet) -> Vec<Option<u64>> {
            let owner = sim.interner.get("Americans").expect("owner interned");
            (0..300u64)
                .map(|t| {
                    let cmds = if t == 5 {
                        vec![CommandEnvelope::new(
                            owner,
                            6,
                            Command::Move {
                                entity_id: 1,
                                target_rx: 20,
                                target_ry: 2,
                            },
                        )]
                    } else {
                        Vec::new()
                    };
                    sim.advance_tick(&cmds, Some(rules), None, None, 67)
                        .state_hash
                })
                .collect()
        }

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=400\nSpeed=6\nSpeedType=Track\n\
             MovementZone=Normal\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
        ))
        .expect("seed-sync fixture rules");
        let (mut a, mut b) = (build(0xA5EED, &rules), build(0xA5EED, &rules));
        assert_eq!(
            run_300(&mut a, &rules),
            run_300(&mut b, &rules),
            "same descriptor seed must produce an identical hash timeline"
        );
        assert_eq!(a.scenario_rng.state(), b.scenario_rng.state());
        assert_eq!(a.main_rng.state(), b.main_rng.state());
        assert_eq!(a.mapgen_rng.state(), b.mapgen_rng.state());

        let mut c = build(0xA5EED + 1, &rules);
        run_300(&mut c, &rules);
        assert_ne!(
            a.state_hash(),
            c.state_hash(),
            "different descriptor seeds must diverge"
        );
        assert_ne!(a.scenario_rng.state(), c.scenario_rng.state());
        assert_ne!(a.main_rng.state(), c.main_rng.state());
        assert_eq!(
            a.mapgen_rng.state(),
            c.mapgen_rng.state(),
            "descriptor seed must not alter fresh MapGen Seed(0) state"
        );
    }

    #[test]
    fn rooted_map_paths_share_the_scenario_name_and_hash() {
        let hash = |map_name: &str| {
            let sim = Simulation::from_descriptor(&ScenarioDescriptor {
                map_name: map_name.into(),
                ..Default::default()
            });
            assert_eq!(sim.session().map_name(), "spawnmap.ini");
            sim.state_hash()
        };
        let rooted = if cfg!(windows) {
            "C:\\a\\spawnmap.ini"
        } else {
            "/a/spawnmap.ini"
        };
        assert_eq!(hash(rooted), hash("spawnmap.ini"));
    }

    #[test]
    fn scenario_identity_is_sim_resident() {
        let desc = ScenarioDescriptor {
            seed: 9,
            map_name: "tournamentb.map".into(),
            pixel_conversion_bounds: crate::util::pixel_conversion::PixelConversionBounds {
                width: 640,
                height: 480,
            },
            theater: "SNOW".into(),
            map_width: 100,
            map_height: 100,
            mp_start_waypoints: [(0u32, (10u16, 12u16)), (1, (88, 90))]
                .into_iter()
                .collect(),
            ..Default::default()
        };
        let mut sim = Simulation::from_descriptor(&desc);

        *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
        let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 1, 2, "tournamentb.map", 0);
        let restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
            .expect("snapshot load")
            .sim;
        assert_eq!(restored.session.map_name, "tournamentb.map");
        assert_eq!(restored.session.theater, "SNOW");
        assert_eq!(
            restored.session.pixel_conversion_bounds,
            desc.pixel_conversion_bounds
        );
        assert_eq!(
            restored.session.mp_start_waypoints,
            sim.session.mp_start_waypoints
        );
        assert_eq!(restored.state_hash(), sim.state_hash());
    }

    #[test]
    fn mp_waypoints_round_trip_and_hash() {
        let mut desc = ScenarioDescriptor {
            seed: 11,
            map_width: 64,
            map_height: 64,
            mp_start_waypoints: [(0u32, (5u16, 5u16)), (1, (50, 50))].into_iter().collect(),
            ..Default::default()
        };
        let mut a = Simulation::from_descriptor(&desc);
        desc.mp_start_waypoints.insert(1, (50, 51));
        let b = Simulation::from_descriptor(&desc);
        assert_ne!(
            a.state_hash(),
            b.state_hash(),
            "a one-cell waypoint difference must be visible to the desync detector"
        );

        *a.scenario_rng = crate::sim::rng::SimRng::new(0);
        let bytes = crate::sim::snapshot::GameSnapshot::save(&a, 1, 2, "wp", 0);
        let restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
            .expect("snapshot load")
            .sim;
        assert_eq!(restored.state_hash(), a.state_hash());
    }

    #[test]
    fn free_radar_is_persistent_hashed_scenario_authority() {
        let desc = ScenarioDescriptor {
            seed: 0,
            free_radar: true,
            ..Default::default()
        };
        let sim = Simulation::from_descriptor(&desc);
        let ordinary = Simulation::from_descriptor(&ScenarioDescriptor {
            free_radar: false,
            ..desc
        });
        assert!(sim.session.free_radar);
        assert_ne!(sim.state_hash(), ordinary.state_hash());
        let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 1, 2, "radar.map", 0);
        let restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
            .expect("FreeRadar snapshot")
            .sim;
        assert!(restored.session.free_radar);
        assert_eq!(restored.state_hash(), sim.state_hash());

        let mut json = serde_json::to_value(&sim.session).unwrap();
        json.as_object_mut().unwrap().remove("free_radar");
        assert!(serde_json::from_value::<ScenarioSession>(json).is_err());
        let header = crate::sim::replay::NativeReplayHeader::new(0, "radar.map");
        assert!(
            !ScenarioDescriptor::from_native_replay_header(&header).free_radar,
            "recording header does not contain this map field"
        );
    }

    #[test]
    fn gsi_04_10_replay_scenario_no_damage_roundtrips_and_changes_hash() {
        let mut header = crate::sim::replay::NativeReplayHeader::new(0x1234_5678, "inert.map");
        header.special_flags = 0x20;
        let descriptor = ScenarioDescriptor::from_native_replay_header(&header);
        assert!(descriptor.no_damage);

        let mut inert = Simulation::from_descriptor(&descriptor);
        assert!(inert.session.no_damage);
        let mut ordinary = Simulation::from_descriptor(&ScenarioDescriptor {
            no_damage: false,
            ..descriptor.clone()
        });
        assert_ne!(inert.state_hash(), ordinary.state_hash());

        ordinary.session.no_damage = true;
        assert_eq!(inert.state_hash(), ordinary.state_hash());

        *inert.scenario_rng = crate::sim::rng::SimRng::new(0);
        let bytes = crate::sim::snapshot::GameSnapshot::save(&inert, 1, 2, "inert.map", 0);
        let restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
            .expect("v61 inert snapshot")
            .sim;
        assert!(restored.session.no_damage);
        assert_eq!(restored.state_hash(), inert.state_hash());
    }

    #[test]
    fn gsi_09_04_tiberium_flag_bits_roundtrip_and_change_hash() {
        let mut header = crate::sim::replay::NativeReplayHeader::new(0x1234_5678, "skirmish.map");
        header.special_flags = 0xC0;
        let descriptor = ScenarioDescriptor::from_native_replay_header(&header);
        assert!(descriptor.tiberium_grows_flag);
        assert!(descriptor.tiberium_spreads_flag);
        assert!(!descriptor.no_damage);

        let mut forced = Simulation::from_descriptor(&descriptor);
        assert!(forced.session.tiberium_grows_flag && forced.session.tiberium_spreads_flag);
        let clear = Simulation::from_descriptor(&ScenarioDescriptor {
            tiberium_grows_flag: false,
            tiberium_spreads_flag: false,
            ..descriptor.clone()
        });
        assert_ne!(forced.state_hash(), clear.state_hash());
        let grows_only = Simulation::from_descriptor(&ScenarioDescriptor {
            tiberium_spreads_flag: false,
            ..descriptor.clone()
        });
        assert_ne!(forced.state_hash(), grows_only.state_hash());
        assert_ne!(clear.state_hash(), grows_only.state_hash());

        *forced.scenario_rng = crate::sim::rng::SimRng::new(0);
        let bytes = crate::sim::snapshot::GameSnapshot::save(&forced, 1, 2, "skirmish.map", 0);
        let restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
            .expect("snapshot load")
            .sim;
        assert!(restored.session.tiberium_grows_flag && restored.session.tiberium_spreads_flag);
        assert_eq!(restored.state_hash(), forced.state_hash());
    }

    #[test]
    fn scenario_harvester_immune_bit_roundtrips_and_changes_hash() {
        let mut header = crate::sim::replay::NativeReplayHeader::new(0x1234_5678, "truce.map");
        header.special_flags = 0x800;
        let descriptor = ScenarioDescriptor::from_native_replay_header(&header);
        assert!(descriptor.harvester_immune);

        let mut immune = Simulation::from_descriptor(&descriptor);
        assert!(immune.session.harvester_immune);
        let clear = Simulation::from_descriptor(&ScenarioDescriptor {
            harvester_immune: false,
            ..descriptor.clone()
        });
        assert_ne!(immune.state_hash(), clear.state_hash());

        *immune.scenario_rng = crate::sim::rng::SimRng::new(0);
        let bytes = crate::sim::snapshot::GameSnapshot::save(&immune, 1, 2, "truce.map", 0);
        let restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
            .expect("snapshot load")
            .sim;
        assert!(restored.session.harvester_immune);
        assert_eq!(restored.state_hash(), immune.state_hash());

        let mut json = serde_json::to_value(&immune.session).unwrap();
        json.as_object_mut().unwrap().remove("harvester_immune");
        assert!(serde_json::from_value::<ScenarioSession>(json).is_err());
    }

    #[test]
    fn map_exceeds_original_size_holds_the_512_sum_boundary() {
        let mut sim = Simulation::new();
        sim.session.set_map_width_for_test(512);
        sim.session.set_map_height_for_test(512);
        assert!(!sim.session.map_exceeds_original_size());
        sim.session.set_map_width_for_test(513);
        sim.session.set_map_height_for_test(513);
        assert!(sim.session.map_exceeds_original_size());
    }
}

mod pause;
pub use pause::ScenarioPauseChange;

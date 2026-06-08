use crate::rules::ini_parser::IniSection;
use crate::util::native_x87::NativeF64Bits;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct TargetMask(u8);

impl TargetMask {
    pub const NONE: Self = Self(0);
    pub const LAND: Self = Self(1);
    pub const WATER: Self = Self(2);
    pub const EMPTY: Self = Self(4);
    pub const INFANTRY: Self = Self(8);
    pub const UNIT: Self = Self(16);
    pub const BUILDING: Self = Self(32);
    pub const ALL_CELLS: Self = Self(3);
    pub const ALL_TECHNOS: Self = Self(56);
    pub const ALL_CONTENTS: Self = Self(60);
    pub const ALL: Self = Self(255);

    pub(crate) fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    pub(crate) fn read_ares(section: &IniSection, key: &str) -> Option<Self> {
        let _ares = crate::rules::ares_switch::ares_reads();
        read_native_mask(section, key, &TARGET_TOKENS).map(Self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct HouseMask(u8);

impl HouseMask {
    pub const NONE: Self = Self(0);
    pub const OWNER: Self = Self(1);
    pub const ALLIES: Self = Self(2);
    pub const ENEMIES: Self = Self(4);
    pub const TEAM: Self = Self(3);
    pub const ALL: Self = Self(7);

    pub(crate) fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    pub(crate) fn read_ares(section: &IniSection, key: &str) -> Option<Self> {
        let _ares = crate::rules::ares_switch::ares_reads();
        read_native_mask(section, key, &HOUSE_TOKENS).map(Self)
    }
}

const HOUSE_TOKENS: [(&str, u8); 8] = [
    ("owner", 1),
    ("allies", 2),
    ("enemies", 4),
    ("team", 3),
    ("trump", 5),
    ("others", 6),
    ("all", 7),
    ("none", 0),
];

const TARGET_TOKENS: [(&str, u8); 8] = [
    ("land", 1),
    ("water", 2),
    ("empty", 4),
    ("infantry", 8),
    ("units", 0x10),
    ("buildings", 0x20),
    ("all", 0xFF),
    ("none", 0),
];

fn read_native_mask<T>(section: &IniSection, key: &str, tokens: &[(&str, T)]) -> Option<T>
where
    T: Copy + Default + std::ops::BitOr<Output = T>,
{
    section
        .read_list(key, 0x800)?
        .into_iter()
        .try_fold(T::default(), |bits, name| {
            tokens.iter().find_map(|(token, value)| {
                token.eq_ignore_ascii_case(name).then_some(bits | *value)
            })
        })
}

const CONSTRAINT_TOKENS: [(&str, u16); 10] = [
    ("none", 0),
    ("offensive_cell_clear", OFFENSIVE_CELL_CLEAR),
    ("defensive_cell_clear", DEFENSIVE_CELL_CLEAR),
    ("enemy", ENEMY),
    ("lightningstorm_inactive", LIGHTNING_STORM_INACTIVE),
    ("dominator_inactive", DOMINATOR_INACTIVE),
    ("attacked", ATTACKED),
    ("lowpower", LOW_POWER),
    ("offensive_cell_set", OFFENSIVE_CELL_SET),
    ("defensive_cell_set", DEFENSIVE_CELL_SET),
];

const OFFENSIVE_CELL_CLEAR: u16 = 0x1;
const DEFENSIVE_CELL_CLEAR: u16 = 0x2;
const ENEMY: u16 = 0x4;
const LIGHTNING_STORM_INACTIVE: u16 = 0x8;
const DOMINATOR_INACTIVE: u16 = 0x10;
const ATTACKED: u16 = 0x20;
const LOW_POWER: u16 = 0x40;
const OFFENSIVE_CELL_SET: u16 = 0x80;
const DEFENSIVE_CELL_SET: u16 = 0x100;

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct TargetConstraints(u16);

impl TargetConstraints {

    pub fn allows_manual_fire(self, house: HouseTargetingObservations) -> bool {
        let bits = self.0;
        let offensive_set = house.offensive_cell != (0, 0);
        let defensive_set = false;
        !(bits & OFFENSIVE_CELL_CLEAR != 0 && offensive_set
            || bits & OFFENSIVE_CELL_SET != 0 && !offensive_set
            || bits & DEFENSIVE_CELL_CLEAR != 0 && defensive_set
            || bits & DEFENSIVE_CELL_SET != 0 && !defensive_set
            || bits & ENEMY != 0 && !house.has_enemy)
    }

    pub fn allows_automatic_fire(
        self,
        house: HouseTargetingObservations,
        world: AutomaticConstraintObservations,
    ) -> bool {
        let bits = self.0;
        self.allows_manual_fire(house)
            && !(bits & LIGHTNING_STORM_INACTIVE != 0 && world.lightning_storm_active
                || bits & DOMINATOR_INACTIVE != 0 && world.dominator_active
                || bits & ATTACKED != 0
                    && world.last_building_attack_frame != 0
                    && world.last_building_attack_frame.wrapping_add(75) < world.frame
                || bits & LOW_POWER != 0
                    && (world.power_drain == 0 || world.power_output >= world.power_drain))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AutomaticConstraintObservations {
    pub lightning_storm_active: bool,
    pub dominator_active: bool,

    pub last_building_attack_frame: i32,
    pub frame: i32,

    pub power_output: i32,
    pub power_drain: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct TargetRequirements {
    pub target: TargetMask,
    pub house: HouseMask,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AiTargetingMode {
    None,
    Nuke,
    LightningStorm,
    PsychicDominator,
    ParaDrop,
    GeneticMutator,
    ForceShield,
    NoTarget,
    Offensive,
    Stealth,
    SelfTarget,
    Base,
    MultiMissile,
    HunterSeeker,
    EnemyBase,
    IronCurtain,
    Attack,
    LowPower,
    LowPowerAttack,
    DropPod,
    LightningRandom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AiTargetPreference {
    None,
    Offensive,
    Defensive,
}

const AI_TARGET_PREFERENCES: [(&str, AiTargetPreference); 3] = [
    ("none", AiTargetPreference::None),
    ("offensive", AiTargetPreference::Offensive),
    ("defensive", AiTargetPreference::Defensive),
];

const AI_TARGETING_MODES: [(&str, AiTargetingMode, u16, u8, u8, u8); 21] = {
    use AiTargetingMode as M;
    [
        ("none", M::None, 0, 0, 0, 0),
        ("nuke", M::Nuke, 0x04, 1, 0x38, 4),
        ("lightningstorm", M::LightningStorm, 0x0C, 1, 0x38, 4),
        ("psychicdominator", M::PsychicDominator, 0x15, 0, 0x18, 7),
        ("paradrop", M::ParaDrop, 0, 1, 0, 0),
        ("geneticmutator", M::GeneticMutator, 0x01, 0, 0x08, 7),
        ("forceshield", M::ForceShield, 0, 2, 0, 0),
        ("notarget", M::NoTarget, 0, 0, 0, 0),
        ("offensive", M::Offensive, 0x04, 0, 0x38, 4),
        ("stealth", M::Stealth, 0, 0, 0x38, 4),
        ("self", M::SelfTarget, 0, 0, 0, 0),
        ("base", M::Base, 0, 0, 0, 0),
        ("multimissile", M::MultiMissile, 0x04, 1, 0x20, 4),
        ("hunterseeker", M::HunterSeeker, 0x04, 0, 0, 0),
        ("enemybase", M::EnemyBase, 0x04, 0, 0, 0),
        ("ironcurtain", M::IronCurtain, 0, 0, 0, 0),
        ("attack", M::Attack, 0x20, 0, 0, 0),
        ("lowpower", M::LowPower, 0x40, 0, 0, 0),
        ("lowpowerattack", M::LowPowerAttack, 0x60, 0, 0, 0),
        ("droppod", M::DropPod, 0x04, 0, 0, 0),
        ("lightningrandom", M::LightningRandom, 0, 0, 0, 0),
    ]
};

const OFFENSIVE_MODE: u8 = 8;

fn handler_initial_mode(type_name: &str) -> u8 {
    const MODES: [(&str, u8); 17] = [
        ("MultiMissile", 1),
        ("IronCurtain", 15),
        ("Protect", 15),
        ("LightningStorm", 2),
        ("ParaDrop", 4),
        ("AmerParaDrop", 4),
        ("PsychicDominator", 3),
        ("SpyPlane", 4),
        ("GeneticConverter", 5),
        ("ForceShield", 6),
        ("PsychicReveal", 4),
        ("SonarPulse", 9),
        ("UnitDelivery", 4),
        ("GenericWarhead", OFFENSIVE_MODE),
        ("HunterSeeker", 13),
        ("DropPod", 19),
        ("Battery", 17),
    ];
    MODES
        .iter()
        .find_map(|(name, mode)| name.eq_ignore_ascii_case(type_name).then_some(*mode))
        .unwrap_or(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresSuperWeaponTargetingState {

    initialized: bool,
    mode: u8,
    constraints: Option<u16>,
    preference: Option<u8>,
    use_ai_targeting: bool,
    auto_fire: bool,
    manual_fire: bool,
    fire_into_shroud: bool,
    affects_house: HouseMask,
    affects_target: TargetMask,
    manual: TargetRequirements,
    ai_target: Option<TargetMask>,
    ai_house: Option<HouseMask>,
    range_minimum: NativeF64Bits,
    range_maximum: NativeF64Bits,

    #[serde(default)]
    chrono_affect_buildings: bool,
}

impl Default for AresSuperWeaponTargetingState {
    fn default() -> Self {

        let unbounded = NativeF64Bits::from_bits((-1.0_f64).to_bits());
        Self {
            initialized: false,
            mode: 0,
            constraints: None,
            preference: None,
            use_ai_targeting: false,
            auto_fire: false,
            manual_fire: true,
            fire_into_shroud: true,
            affects_house: HouseMask::ALL,
            affects_target: TargetMask::ALL,
            manual: TargetRequirements {
                target: TargetMask::NONE,
                house: HouseMask::NONE,
            },
            ai_target: None,
            ai_house: None,
            range_minimum: unbounded,
            range_maximum: unbounded,
            chrono_affect_buildings: false,
        }
    }
}

impl AresSuperWeaponTargetingState {

    pub(crate) fn read_pass(&mut self, section: &IniSection, type_name: Option<&str>) -> bool {
        let _ares = crate::rules::ares_switch::ares_reads();
        let initialize = !self.initialized;
        let is =
            |name: &str| type_name.is_some_and(|type_name| type_name.eq_ignore_ascii_case(name));
        if initialize {
            self.mode = type_name.map_or(0, handler_initial_mode);

            if is("ChronoSphere") || is("PsychicDominator") {
                self.affects_target = TargetMask(0x18);
            }
            if type_name.is_some_and(|name| name.eq_ignore_ascii_case("HunterSeeker")) {
                self.affects_house = HouseMask::ENEMIES;
            }

            if is("EMPulse") {
                self.range_minimum = NativeF64Bits::from_bits(0.0_f64.to_bits());
                self.range_maximum = NativeF64Bits::from_bits((-1.0_f64).to_bits());
            }

            if type_name.is_some_and(|name| name.eq_ignore_ascii_case("SonarPulse")) {
                self.affects_house = HouseMask::ENEMIES;
                self.affects_target = TargetMask::WATER;
                self.manual.target = TargetMask::WATER;
                self.ai_target = Some(TargetMask::WATER);
            }
        }
        self.initialized = true;

        self.fire_into_shroud = section.read_ares_bool("SW.FireIntoShroud", self.fire_into_shroud);
        self.auto_fire = section.read_ares_bool("SW.AutoFire", self.auto_fire);
        self.manual_fire = section.read_ares_bool("SW.ManualFire", self.manual_fire);

        if let Some(mask) = HouseMask::read_ares(section, "SW.AffectsHouse") {
            self.affects_house = mask;
        }

        self.use_ai_targeting = section.read_ares_bool("SW.UseAITargeting", self.use_ai_targeting);
        if let Some(mode) = section.read_name("SW.AITargeting", 0x800).and_then(|name| {
            AI_TARGETING_MODES
                .iter()
                .position(|(mode, ..)| mode.eq_ignore_ascii_case(name))
        }) {
            self.mode = mode as u8;
        }
        if let Some(bits) =
            read_native_mask(section, "SW.AITargeting.Constraints", &CONSTRAINT_TOKENS)
        {
            self.constraints = Some(bits);
        }
        if let Some(preference) = section
            .read_name("SW.AITargeting.Preference", 0x800)
            .and_then(|name| {
                AI_TARGET_PREFERENCES
                    .iter()
                    .position(|(preference, _)| preference.eq_ignore_ascii_case(name))
            })
        {
            self.preference = Some(preference as u8);
        }

        if let Some(mask) = TargetMask::read_ares(section, "SW.AffectsTarget") {
            self.affects_target = mask;
        }
        if let Some(mask) = TargetMask::read_ares(section, "SW.RequiresTarget") {
            self.manual.target = mask;
        }
        if let Some(mask) = HouseMask::read_ares(section, "SW.RequiresHouse") {
            self.manual.house = mask;
        }
        if let Some(mask) = TargetMask::read_ares(section, "SW.AIRequiresTarget") {
            self.ai_target = Some(mask);
        }
        if let Some(mask) = HouseMask::read_ares(section, "SW.AIRequiresHouse") {
            self.ai_house = Some(mask);
        }

        self.range_minimum = section.read_ares_double_bits("SW.RangeMinimum", self.range_minimum);
        self.range_maximum = section.read_ares_double_bits("SW.RangeMaximum", self.range_maximum);
        if is("ChronoSphere") {

            if !self.chrono_affect_buildings {
                self.affects_target = TargetMask(self.affects_target.0 & !TargetMask::BUILDING.0);
            }
            if let Some(mask) = TargetMask::read_ares(section, "SW.AffectsTarget") {
                self.affects_target = mask;
            }
            self.chrono_affect_buildings = self.affects_target.intersects(TargetMask::BUILDING);
            self.affects_target = TargetMask(self.affects_target.0 | TargetMask::BUILDING.0);
        }

        if is("GeneticConverter") {
            self.affects_target = TargetMask(self.affects_target.0 | TargetMask::ALL_TECHNOS.0);
        }
        initialize
    }

    pub(crate) fn chrono_affect_buildings(self) -> bool {
        self.chrono_affect_buildings
    }

    pub(crate) fn skip_pass(&mut self) {
        self.initialized = true;
    }

    pub(crate) fn mode(self) -> AiTargetingMode {
        AI_TARGETING_MODES[self.mode as usize].1
    }

    pub(crate) fn use_ai_targeting(self) -> bool {
        self.use_ai_targeting
    }

    pub(crate) fn auto_fire(self) -> bool {
        self.auto_fire
    }

    pub(crate) fn manual_fire(self) -> bool {
        self.manual_fire
    }

    pub(crate) fn fire_into_shroud(self) -> bool {
        self.fire_into_shroud
    }

    pub(crate) fn affects_house(self) -> HouseMask {
        self.affects_house
    }

    pub(crate) fn affects_target(self) -> TargetMask {
        self.affects_target
    }

    pub(crate) fn manual(self) -> TargetRequirements {
        self.manual
    }

    pub(crate) fn constraints(self) -> TargetConstraints {
        TargetConstraints(
            self.constraints
                .unwrap_or(AI_TARGETING_MODES[self.mode as usize].2),
        )
    }

    pub(crate) fn preference(self) -> AiTargetPreference {
        let index = self
            .preference
            .unwrap_or(AI_TARGETING_MODES[self.mode as usize].3);
        AI_TARGET_PREFERENCES[index as usize].1
    }

    pub(crate) fn automatic(self) -> TargetRequirements {
        let (_, _, _, _, target, house) = AI_TARGETING_MODES[self.mode as usize];
        TargetRequirements {
            target: self.ai_target.unwrap_or(TargetMask(target)),
            house: self.ai_house.unwrap_or(HouseMask(house)),
        }
    }

    pub(crate) fn range(self) -> (f64, f64) {
        (
            f64::from_bits(self.range_minimum.bits()),
            f64::from_bits(self.range_maximum.bits()),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetReject {
    InstanceNotFound,
    InvalidPayload,
    TargetRequired,
    TargetOutOfBounds,
    TargetRequiresLand,
    TargetRequiresWater,
    TargetContentMismatch,
    TargetHouseMismatch,
    TargetShrouded,
    InvalidRangeConfiguration,
    NoEligibleLaunchSite,
    NoEligibleDesignator,
    InhibitorInRange,
}

#[derive(Debug, Clone, Copy)]
pub struct TargetContent {
    pub kind: TargetMask,
    pub relation: HouseMask,
}

#[derive(Debug, Clone, Copy)]
pub struct LaunchSite {
    pub center: (i32, i32),
    pub eligible: bool,
    pub range_minimum_override: Option<f64>,
    pub range_maximum_override: Option<f64>,
}

impl LaunchSite {
    pub fn admits(self, target: (i32, i32), range: (f64, f64)) -> bool {
        let minimum = self.range_minimum_override.unwrap_or(range.0);
        let maximum = self.range_maximum_override.unwrap_or(range.1);
        if !self.eligible || !valid_range((minimum, maximum)) {
            return false;
        }
        let dx = i64::from(target.0) - i64::from(self.center.0);
        let dy = i64::from(target.1) - i64::from(self.center.1);

        let distance_squared = (dx as f64) * (dx as f64) + (dy as f64) * (dy as f64);
        (minimum < 0.0 || distance_squared >= minimum * minimum)
            && (maximum < 0.0 || distance_squared <= maximum * maximum)
    }
}

fn valid_range((minimum, maximum): (f64, f64)) -> bool {
    minimum.is_finite()
        && maximum.is_finite()
        && (minimum < 0.0 || maximum < 0.0 || minimum <= maximum)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HouseTargetingObservations {

    pub has_enemy: bool,

    pub offensive_cell: (u16, u16),
}

pub struct TargetPreflightInput<'a> {
    pub target_cell: Option<(i32, i32)>,
    pub requires_target_cell: bool,
    pub requirements: &'a TargetRequirements,
    pub contents: &'a [TargetContent],
    pub target_in_bounds: bool,
    pub terrain_is_water: Option<bool>,
    pub fire_into_shroud: bool,
    pub shrouded: Option<bool>,
    pub range: (f64, f64),
    pub requires_launch_site: bool,
    pub launch_sites: &'a [LaunchSite],
}

pub fn evaluate_target(input: &TargetPreflightInput<'_>) -> Result<(), TargetReject> {
    let TargetRequirements {
        target: target_mask,
        house: house_mask,
    } = *input.requirements;
    let constrained_range = input.range.0 >= 0.0
        || input.range.1 >= 0.0
        || input.launch_sites.iter().any(|site| {
            site.range_minimum_override.is_some_and(|v| v >= 0.0)
                || site.range_maximum_override.is_some_and(|v| v >= 0.0)
        });
    let Some(target) = input.target_cell else {
        return if input.requires_target_cell
            || target_mask != TargetMask::NONE
            || !input.fire_into_shroud
            || constrained_range
        {
            Err(TargetReject::TargetRequired)
        } else {
            Ok(())
        };
    };
    if !input.target_in_bounds {
        return Err(TargetReject::TargetOutOfBounds);
    }
    if target_mask.intersects(TargetMask::ALL_CELLS)
        && let Some(water) = input.terrain_is_water
    {
        if water && !target_mask.intersects(TargetMask::WATER) {
            return Err(TargetReject::TargetRequiresLand);
        }
        if !water && !target_mask.intersects(TargetMask::LAND) {
            return Err(TargetReject::TargetRequiresWater);
        }
    }
    let content_mask = TargetMask(target_mask.0 & TargetMask::ALL_CONTENTS.0);
    let constrains_content = content_mask != TargetMask::NONE;
    if constrains_content || house_mask != HouseMask::NONE {
        let kind_matches =
            |content: &TargetContent| !constrains_content || content_mask.intersects(content.kind);
        let accepted = if input.contents.is_empty() {
            !constrains_content || content_mask.intersects(TargetMask::EMPTY)
        } else {
            input.contents.iter().any(|content| {
                kind_matches(content)
                    && (house_mask == HouseMask::NONE || house_mask.intersects(content.relation))
            })
        };
        if !accepted {
            return Err(
                if !constrains_content || input.contents.iter().any(kind_matches) {
                    TargetReject::TargetHouseMismatch
                } else {
                    TargetReject::TargetContentMismatch
                },
            );
        }
    }
    if !input.fire_into_shroud && input.shrouded == Some(true) {
        return Err(TargetReject::TargetShrouded);
    }
    if !valid_range(input.range) {
        return Err(TargetReject::InvalidRangeConfiguration);
    }
    if input.requires_launch_site && !input.launch_sites.iter().any(|site| site.eligible) {
        return Err(TargetReject::NoEligibleLaunchSite);
    }
    if constrained_range
        && !input
            .launch_sites
            .iter()
            .any(|site| site.admits(target, input.range))
    {
        return Err(TargetReject::NoEligibleLaunchSite);
    }
    Ok(())
}

#[cfg(all(test, tests_rules_o_z))]
#[path = "superweapon_targeting_tests.rs"]
mod tests;

use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::missile_spawn::MissileSpawnParams;
use crate::util::native_x87::NativeF64Bits;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TypeRef {
    Animation,
    Warhead,
    Weapon,
}

pub(crate) type Resolved = Option<Option<String>>;

#[derive(Debug, Clone, Default, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresTechnoTypeRules {

    initialized: bool,

    gattling_cyclic: bool,

    missile: Option<Box<CustomMissileRules>>,
    ammo: AmmoTypeRules,
    combat: CombatTypeRules,
    damage: DamagePresentationRules,
    movement: MovementTypeRules,
    self_healing: SelfHealingTypeRules,
    fall_rate: FallRateTypeRules,
    roles: TypeRoleRules,

    #[serde(default)]
    tiberium: crate::rules::ares_tiberium::TiberiumTechnoRules,
    #[serde(default)]
    presentation: PresentationTypeRules,
    #[serde(default)]
    residual: ResidualTypeRules,
    #[serde(default)]
    secret_lab_houses: SecretLabHouseRules,
    #[serde(default)]
    prerequisites: AresPrerequisiteRules,
}

const PREREQUISITE_LIST_LIMIT: i32 = 1024;

const INITIAL_PAYLOAD_NUM_LIMIT: i32 = 256;

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresPrerequisiteRules {

    extra_lists: Vec<Vec<crate::rules::prerequisite::Prerequisite>>,
    negatives: Vec<crate::rules::prerequisite::Prerequisite>,
    theaters: u32,
    stolen_techs: u32,
}

impl Default for AresPrerequisiteRules {
    fn default() -> Self {
        Self {
            extra_lists: Vec::new(),
            negatives: Vec::new(),
            theaters: u32::MAX,
            stolen_techs: 0,
        }
    }
}

impl AresPrerequisiteRules {

    pub(crate) fn read_pass(
        &mut self,
        section: &IniSection,
        list0: &mut Vec<crate::rules::prerequisite::Prerequisite>,
        mut parse: impl FnMut(
            &str,
            &[crate::rules::prerequisite::Prerequisite],
        ) -> Vec<crate::rules::prerequisite::Prerequisite>,
    ) {
        let _ares = crate::rules::ares_switch::ares_reads();

        let current = i32::try_from(self.extra_lists.len()).unwrap_or(PREREQUISITE_LIST_LIMIT);
        let extra = section
            .read_int("Prerequisite.Lists", current)
            .clamp(0, PREREQUISITE_LIST_LIMIT);
        self.extra_lists
            .resize(usize::try_from(extra).unwrap_or(0), Vec::new());

        *list0 = parse("Prerequisite.List0", list0.as_slice());
        for (index, list) in self.extra_lists.iter_mut().enumerate() {
            let key = format!("Prerequisite.List{}", index + 1);
            *list = parse(key.as_str(), list.as_slice());
        }
        self.negatives = parse("Prerequisite.Negative", self.negatives.as_slice());

        if let Some(tokens) = section.read_list("Prerequisite.RequiredTheaters", 0x800) {
            self.theaters = 0;
            for token in tokens {
                let index =
                    crate::rules::object_image::ImageTheater::from_name(token).native_index();
                if index >= 0 {
                    self.theaters |= 1 << index;
                }
            }
        }

        if let Some(tokens) = section.read_list("Prerequisite.StolenTechs", 0x800) {
            self.stolen_techs = 0;
            for token in tokens {
                let index = crate::rules::ini_value::crt_atoi(token) as u32;
                if index < 32 {
                    self.stolen_techs |= 1 << index;
                }
            }
        }
    }

    pub(crate) fn extra_lists(&self) -> &[Vec<crate::rules::prerequisite::Prerequisite>] {
        &self.extra_lists
    }

    pub(crate) fn negatives(&self) -> &[crate::rules::prerequisite::Prerequisite] {
        &self.negatives
    }

    pub(crate) fn entries(
        &self,
    ) -> impl Iterator<Item = &crate::rules::prerequisite::Prerequisite> {
        self.extra_lists.iter().flatten().chain(&self.negatives)
    }

    pub(crate) fn admits_theater(&self, theater: &str) -> bool {
        let index = crate::rules::object_image::ImageTheater::from_name(theater).native_index();
        self.theaters & (1u32 << (index as u32 & 31)) != 0
    }

    pub(crate) fn required_stolen_techs(&self) -> u32 {
        self.stolen_techs
    }
}

#[derive(Debug, Clone, Default, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct SecretLabHouseRules {
    required: Option<Vec<String>>,
    forbidden: Option<Vec<String>>,
}

impl SecretLabHouseRules {

    pub(crate) fn admit(&self, rules: &crate::rules::ruleset::RuleSet, house_bit: u32) -> bool {
        let required = self
            .required
            .as_deref()
            .map_or(u32::MAX, |tokens| rules.house_type_mask(tokens));
        let forbidden = self
            .forbidden
            .as_deref()
            .map_or(0, |tokens| rules.house_type_mask(tokens));
        required & house_bit != 0 && forbidden & house_bit == 0
    }
}

pub(crate) type ResolvedTechno =
    Option<Option<crate::rules::superweapon_type::TechnoTypeReference>>;

#[derive(Debug, Clone, Default, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct PresentationTypeRules {

    #[serde(default)]
    parachute_anim: Option<String>,

    airstrike_voices: [Option<Option<String>>; 2],

    enemy_ui_name: Option<String>,
    radial_indicator_radius: Option<i32>,
}

impl PresentationTypeRules {

    pub(crate) fn parachute_anim(&self) -> Option<&str> {
        self.parachute_anim.as_deref()
    }

    pub(crate) fn airstrike_voice(&self, abort: bool) -> Option<Option<&str>> {
        self.airstrike_voices[usize::from(abort)]
            .as_ref()
            .map(|voice| voice.as_deref())
    }

    pub(crate) fn enemy_ui_name(&self) -> Option<&str> {
        self.enemy_ui_name.as_deref()
    }

    pub(crate) fn radial_indicator_radius(&self) -> Option<i32> {
        self.radial_indicator_radius
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HunterSeekerClimb {
    pub ascent: i32,
    pub descent: i32,
    pub emerge: i32,
}

#[derive(Debug, Clone, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct ResidualTypeRules {

    #[serde(default)]
    initial_payload_types: Vec<crate::rules::superweapon_type::TechnoTypeReference>,
    initial_payload_nums: Vec<i32>,

    can_be_reversed: bool,
    reversed_as: Option<crate::rules::superweapon_type::TechnoTypeReference>,

    #[serde(default)]
    unsellable: Option<bool>,

    carryall_allowed: Option<bool>,
    carryall_size_limit: Option<i32>,

    unit_lost_eva: Option<String>,

    #[serde(default)]
    unit_lost_eva_bound: bool,

    hunter_seeker: [Option<i32>; 5],

    assaulter_level: i32,

    no_self_guard_area: bool,

    dig_sounds: [Option<Option<String>>; 2],

    dig_anims: [Option<Option<String>>; 2],

    fake_of: Option<crate::rules::superweapon_type::TechnoTypeReference>,
    convert_deploy: Option<crate::rules::superweapon_type::TechnoTypeReference>,
}

impl Default for ResidualTypeRules {
    fn default() -> Self {
        Self {
            initial_payload_types: Vec::new(),
            initial_payload_nums: Vec::new(),
            can_be_reversed: true,
            reversed_as: None,
            unsellable: None,
            carryall_allowed: None,
            carryall_size_limit: None,
            unit_lost_eva: None,
            unit_lost_eva_bound: false,
            hunter_seeker: [None; 5],
            assaulter_level: 0,
            no_self_guard_area: false,
            dig_sounds: [None, None],
            dig_anims: [None, None],
            fake_of: None,
            convert_deploy: None,
        }
    }
}

#[derive(Debug, Clone, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct MovementTypeRules {
    passenger_turret: bool,
    crash_spin: bool,
    air_rate: i32,
    #[serde(default)]
    passengers_allowed: Vec<crate::rules::superweapon_type::TechnoTypeReference>,
    #[serde(default)]
    passengers_disallowed: Vec<crate::rules::superweapon_type::TechnoTypeReference>,
    no_manual_unload: bool,
    no_manual_enter: bool,
    #[serde(default)]
    deploy_dir: Option<u8>,
}

impl Default for MovementTypeRules {
    fn default() -> Self {
        Self {
            passenger_turret: false,
            crash_spin: true,
            air_rate: 0,
            passengers_allowed: Vec::new(),
            passengers_disallowed: Vec::new(),
            no_manual_unload: false,
            no_manual_enter: false,
            deploy_dir: None,
        }
    }
}

impl MovementTypeRules {

    pub(crate) fn passenger_turret(&self) -> bool {
        self.passenger_turret
    }

    pub(crate) fn crash_spin(&self) -> bool {
        self.crash_spin
    }

    pub(crate) fn air_rate(&self) -> i32 {
        self.air_rate
    }

    pub(crate) fn passenger_allowed(
        &self,
        category: crate::rules::object_type::ObjectCategory,
        type_id: &str,
    ) -> bool {
        let listed = |list: &[crate::rules::superweapon_type::TechnoTypeReference]| {
            list.iter().any(|listed| {
                listed.category == category && listed.id.eq_ignore_ascii_case(type_id)
            })
        };
        (self.passengers_allowed.is_empty() || listed(&self.passengers_allowed))
            && !listed(&self.passengers_disallowed)
    }

    pub(crate) fn no_manual_unload(&self) -> bool {
        self.no_manual_unload
    }

    pub(crate) fn no_manual_enter(&self) -> bool {
        self.no_manual_enter
    }

    pub(crate) fn deploy_dir(&self) -> Option<u8> {
        self.deploy_dir
    }
}

#[derive(Debug, Clone, Default, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct TypeRoleRules {

    is_desolator: bool,
    is_desolator_rad_dependant: bool,

    is_cow: bool,

    is_bomb: bool,

    drain_local: bool,
    drain_amount: i32,
}

impl TypeRoleRules {

    pub(crate) fn is_desolator(&self) -> bool {
        self.is_desolator
    }

    pub(crate) fn is_cow(&self) -> bool {
        self.is_cow
    }

    pub(crate) fn is_bomb(&self) -> bool {
        self.is_bomb
    }

    pub(crate) fn drain(&self) -> (bool, i32) {
        (self.drain_local, self.drain_amount)
    }
}

#[derive(Debug, Clone, Default, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct DamagePresentationRules {

    smoke_chance_red: Option<i32>,
    smoke_chance_dead: Option<i32>,

    smoke_anim: Option<String>,

    damage_sparks: Option<bool>,
}

impl DamagePresentationRules {

    pub(crate) fn smoke(&self, alive: bool) -> Option<(&str, i32)> {
        let anim = self.smoke_anim.as_deref()?;
        let chance = if alive {
            self.smoke_chance_red.unwrap_or(10)
        } else {
            self.smoke_chance_dead.unwrap_or(80)
        };
        Some((anim, chance))
    }

    pub(crate) fn damage_sparks(&self, type_default: bool) -> bool {
        self.damage_sparks.unwrap_or(type_default)
    }
}

#[derive(Debug, Clone, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct CombatTypeRules {

    civilian_enemy: bool,

    berserk_rof_multiplier: Option<NativeF64Bits>,

    immune_to_berserk: Option<bool>,

    omni_crusher_aggressive: bool,

    crush_damage: [i32; 3],

    crush_damage_warhead: Option<Option<String>>,

    can_passive_acquire_guard: bool,
    can_passive_acquire_cloak: bool,
}

impl Default for CombatTypeRules {
    fn default() -> Self {
        Self {
            civilian_enemy: false,
            berserk_rof_multiplier: None,
            immune_to_berserk: None,
            omni_crusher_aggressive: true,
            crush_damage: [0; 3],
            crush_damage_warhead: None,
            can_passive_acquire_guard: true,
            can_passive_acquire_cloak: true,
        }
    }
}

impl CombatTypeRules {

    pub(crate) fn civilian_enemy(&self) -> bool {
        self.civilian_enemy
    }

    pub(crate) fn berserk_rof_multiplier(&self, rules_default: NativeF64Bits) -> NativeF64Bits {
        self.berserk_rof_multiplier.unwrap_or(rules_default)
    }

    pub(crate) fn immune_to_berserk(&self, psionics_immune: bool) -> bool {
        self.immune_to_berserk.unwrap_or(psionics_immune)
    }

    pub(crate) fn omni_crusher_aggressive(&self) -> bool {
        self.omni_crusher_aggressive
    }

    pub(crate) fn crush_damage(&self, rank: usize) -> (i32, Option<Option<&str>>) {
        (
            self.crush_damage[rank.min(2)],
            self.crush_damage_warhead
                .as_ref()
                .map(|warhead| warhead.as_deref()),
        )
    }

    pub(crate) fn can_passive_acquire_guard(&self) -> bool {
        self.can_passive_acquire_guard
    }

    pub(crate) fn can_passive_acquire_cloak(&self) -> bool {
        self.can_passive_acquire_cloak
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct TechnoCombatGlobalRules {

    berserk_rof_multiplier: NativeF64Bits,

    auto_repel_ai: bool,
    auto_repel_player: bool,
}

impl Default for TechnoCombatGlobalRules {
    fn default() -> Self {
        Self {
            berserk_rof_multiplier: NativeF64Bits::from_bits(0.5f64.to_bits()),
            auto_repel_ai: false,
            auto_repel_player: false,
        }
    }
}

impl TechnoCombatGlobalRules {
    pub(crate) fn read_before_type_data(&mut self, pass: &IniFile) {
        let _ares = crate::rules::ares_switch::ares_reads();
        let Some(section) = pass.section("CombatDamage") else {
            return;
        };
        self.berserk_rof_multiplier =
            section.read_ares_double_bits("BerserkROFMultiplier", self.berserk_rof_multiplier);
        self.auto_repel_ai = section.read_ares_bool("AutoRepel", self.auto_repel_ai);
        self.auto_repel_player = section.read_ares_bool("PlayerAutoRepel", self.auto_repel_player);
    }

    pub(crate) fn berserk_rof_multiplier(&self) -> NativeF64Bits {
        self.berserk_rof_multiplier
    }

    pub(crate) fn auto_repel(&self, controlled_by_human: bool) -> bool {
        if controlled_by_human {
            self.auto_repel_player
        } else {
            self.auto_repel_ai
        }
    }
}

#[derive(Debug, Clone, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AmmoTypeRules {

    #[serde(default)]
    reload_rate: Option<NativeF64Bits>,

    reload_amount: i32,

    empty_reload_amount: Option<i32>,

    no_ammo_amount: i32,

    no_ammo_weapon: i32,
}

impl Default for AmmoTypeRules {
    fn default() -> Self {
        Self {
            reload_rate: None,
            reload_amount: 1,
            empty_reload_amount: None,
            no_ammo_amount: 0,
            no_ammo_weapon: -1,
        }
    }
}

impl AmmoTypeRules {

    pub(crate) fn reload_rate(&self, general: f64) -> f64 {
        self.reload_rate
            .map_or(general, |rate| f64::from_bits(rate.bits()))
    }

    pub(crate) fn reload_amount(&self, ammo: i32) -> i32 {
        match self.empty_reload_amount {
            Some(empty) if ammo == 0 => empty,
            _ => self.reload_amount,
        }
    }

    pub(crate) fn no_ammo_weapon(&self, ammo: i32) -> Option<i32> {
        (self.no_ammo_weapon >= 0 && ammo <= self.no_ammo_amount).then_some(self.no_ammo_weapon)
    }
}

#[derive(Debug, Clone, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct SelfHealingTypeRules {

    rate: Option<NativeF64Bits>,

    amount: [i32; 3],

    max: [NativeF64Bits; 3],

    combat_delay: i32,
}

impl Default for SelfHealingTypeRules {
    fn default() -> Self {
        Self {
            rate: None,
            amount: [1; 3],
            max: [NativeF64Bits::ONE; 3],
            combat_delay: 0,
        }
    }
}

impl SelfHealingTypeRules {

    pub(crate) fn rate(&self, repair_rate: f64) -> NativeF64Bits {
        self.rate
            .unwrap_or(NativeF64Bits::from_bits(repair_rate.to_bits()))
    }

    pub(crate) fn amount_and_max(&self, rank: usize) -> (i32, NativeF64Bits) {
        let rank = rank.min(2);
        (self.amount[rank], self.max[rank])
    }

    pub(crate) fn combat_delay(&self) -> i32 {
        self.combat_delay
    }
}

#[derive(Debug, Clone, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct FallRateTypeRules {

    steps: [i32; 2],

    caps: [Option<i32>; 2],
}

impl Default for FallRateTypeRules {
    fn default() -> Self {
        Self {
            steps: [1; 2],
            caps: [None; 2],
        }
    }
}

impl FallRateTypeRules {

    pub(crate) fn step(&self, parachute: bool, rules_caps: [i32; 2]) -> (i32, i32) {
        let arm = usize::from(!parachute);
        (self.steps[arm], self.caps[arm].unwrap_or(rules_caps[arm]))
    }
}

#[derive(Debug, Clone, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct CustomMissileRules {

    custom: bool,

    block: MissileSpawnParams,

    takeoff_anim: Option<String>,

    trailer_anim: Option<String>,

    trailer_separation: i32,

    weapons: [Option<String>; 2],
}

impl CustomMissileRules {
    fn new(type_name: &str) -> Self {
        Self {
            custom: false,
            block: MissileSpawnParams::ares_custom(type_name),
            takeoff_anim: None,
            trailer_anim: None,
            trailer_separation: 3,
            weapons: [None, None],
        }
    }

    pub(crate) fn custom_block(&self) -> Option<&MissileSpawnParams> {
        self.custom.then_some(&self.block)
    }

    pub(crate) fn takeoff_anim(&self) -> Option<&str> {
        self.takeoff_anim.as_deref()
    }

    pub(crate) fn trailer_anim(&self) -> Option<&str> {
        self.trailer_anim.as_deref()
    }

    pub(crate) fn trailer_separation(&self) -> i32 {
        self.trailer_separation
    }

    pub(crate) fn weapon(&self, elite: bool) -> Option<&str> {
        if !self.custom {
            return None;
        }
        self.weapons[usize::from(elite)].as_deref()
    }
}

impl AresTechnoTypeRules {

    pub(crate) fn read_parachute_anim(&mut self, resolve: impl FnOnce(&str) -> Resolved) {
        let _ares = crate::rules::ares_switch::ares_reads();
        if let Some(anim) = resolve("Parachute.Anim") {
            self.presentation.parachute_anim = anim;
        }
    }

    pub(crate) fn read_pass(
        &mut self,
        section: &IniSection,
        type_name: &str,
        aircraft: bool,
        mut resolve: impl FnMut(&str, TypeRef) -> Resolved,
        mut resolve_techno: impl FnMut(&str) -> ResolvedTechno,
        mut resolve_techno_list: impl FnMut(
            &str,
        ) -> Option<
            Vec<crate::rules::superweapon_type::TechnoTypeReference>,
        >,
        find: impl Fn(&str) -> Option<String>,
    ) {
        let _ares = crate::rules::ares_switch::ares_reads();
        if !self.initialized {
            self.initialized = true;

            let roles = &mut self.roles;
            roles.is_desolator = type_name == "DESO";
            roles.is_desolator_rad_dependant = roles.is_desolator;
            roles.is_cow = type_name == "COW";
            if aircraft {
                let mut missile = CustomMissileRules::new(type_name);
                missile.trailer_anim = find("V3TRAIL");
                missile.takeoff_anim = find("V3TAKOFF");
                self.missile = Some(Box::new(missile));
                self.damage.smoke_anim = find("SGRYSMK1");
            }
        }

        for (key, list) in [
            (
                "SecretLab.RequiredHouses",
                &mut self.secret_lab_houses.required,
            ),
            (
                "SecretLab.ForbiddenHouses",
                &mut self.secret_lab_houses.forbidden,
            ),
        ] {
            if let Some(tokens) = section.read_list(key, 0x800) {
                *list = Some(tokens.into_iter().map(str::to_owned).collect());
            }
        }

        let roles = &mut self.roles;
        roles.is_desolator = section.read_ares_bool("IsDesolator", roles.is_desolator);
        roles.is_desolator_rad_dependant =
            section.read_ares_bool("IsDesolator.RadDependant", roles.is_desolator_rad_dependant);
        roles.is_cow = section.read_ares_bool("IsCow", roles.is_cow);

        roles.is_bomb = section.read_ares_bool("IsBomb", roles.is_bomb);

        self.read_parachute_anim(|key| resolve(key, TypeRef::Animation));

        let residual = &mut self.residual;
        if let Some(types) = resolve_techno_list("InitialPayload.Types") {
            residual.initial_payload_types = types;
        }
        if let Some(nums) = section.read_ares_int_list("InitialPayload.Nums") {
            residual.initial_payload_nums = nums
                .into_iter()
                .map(|num| num.min(INITIAL_PAYLOAD_NUM_LIMIT))
                .collect();
        }
        residual.can_be_reversed =
            section.read_ares_bool("CanBeReversed", residual.can_be_reversed);
        if let Some(reversed_as) = resolve_techno("ReversedAs") {
            residual.reversed_as = reversed_as;
        }

        self.movement.passenger_turret =
            section.read_ares_bool("PassengerTurret", self.movement.passenger_turret);

        let residual = &mut self.residual;
        residual.carryall_allowed =
            section.read_ares_nullable_bool("Carryall.Allowed", residual.carryall_allowed);
        residual.carryall_size_limit =
            section.read_ares_nullable_int("Carryall.SizeLimit", residual.carryall_size_limit);
        self.gattling_cyclic = section.read_ares_bool("Gattling.Cycle", self.gattling_cyclic);

        if let Some(missile) = self.missile.as_deref_mut() {
            missile.custom = section.read_ares_bool("Missile.Custom", missile.custom);
            missile.block.read_ares(section, "Missile");
            let mut pointer = |key: &str, kind: TypeRef, field: &mut Option<String>| {
                if let Some(value) = resolve(key, kind) {
                    *field = value;
                }
            };
            let mut warhead = non_empty(&missile.block.warhead);
            pointer("Missile.Warhead", TypeRef::Warhead, &mut warhead);
            let mut elite_warhead = non_empty(&missile.block.elite_warhead);
            pointer("Missile.EliteWarhead", TypeRef::Warhead, &mut elite_warhead);
            missile.block.warhead = warhead.unwrap_or_default();
            missile.block.elite_warhead = elite_warhead.unwrap_or_default();
            pointer(
                "Missile.TakeOffAnim",
                TypeRef::Animation,
                &mut missile.takeoff_anim,
            );
            pointer(
                "Missile.TrailerAnim",
                TypeRef::Animation,
                &mut missile.trailer_anim,
            );
            missile.trailer_separation =
                section.read_ares_int("Missile.TrailerSeparation", missile.trailer_separation);
            let [weapon, elite_weapon] = &mut missile.weapons;
            pointer("Missile.Weapon", TypeRef::Weapon, weapon);
            pointer("Missile.EliteWeapon", TypeRef::Weapon, elite_weapon);
        }

        self.movement.crash_spin = section.read_ares_bool("CrashSpin", self.movement.crash_spin);
        self.movement.air_rate = section.read_ares_int("AirRate", self.movement.air_rate);

        self.tiberium.read_pass(section);
        let roles = &mut self.roles;
        roles.drain_local = section.read_ares_bool("Drain.Local", roles.drain_local);
        roles.drain_amount = section.read_ares_int("Drain.Amount", roles.drain_amount);

        let damage = &mut self.damage;
        if let Some(anim) = resolve("Smoke.Anim", TypeRef::Animation) {
            damage.smoke_anim = anim;
        }
        damage.smoke_chance_red =
            section.read_ares_nullable_int("Smoke.ChanceRed", damage.smoke_chance_red);
        damage.smoke_chance_dead =
            section.read_ares_nullable_int("Smoke.ChanceDead", damage.smoke_chance_dead);

        for (slot, key) in [
            "HunterSeeker.DetonateProximity",
            "HunterSeeker.DescendProximity",
            "HunterSeeker.AscentSpeed",
            "HunterSeeker.DescentSpeed",
            "HunterSeeker.EmergeSpeed",
        ]
        .into_iter()
        .enumerate()
        {
            self.residual.hunter_seeker[slot] =
                section.read_ares_nullable_int(key, self.residual.hunter_seeker[slot]);
        }

        let combat = &mut self.combat;
        combat.civilian_enemy = section.read_ares_bool("CivilianEnemy", combat.civilian_enemy);
        damage.damage_sparks =
            section.read_ares_nullable_bool("DamageSparks", damage.damage_sparks);
        combat.berserk_rof_multiplier = section
            .read_ares_nullable_double_bits("Berserk.ROFMultiplier", combat.berserk_rof_multiplier);
        combat.immune_to_berserk =
            section.read_ares_nullable_bool("ImmuneToBerserk", combat.immune_to_berserk);

        self.residual.assaulter_level =
            section.read_ares_int("Assaulter.Level", self.residual.assaulter_level);
        let combat = &mut self.combat;
        combat.omni_crusher_aggressive =
            section.read_ares_bool("OmniCrusher.Aggressive", combat.omni_crusher_aggressive);
        combat.crush_damage =
            read_promotable("CrushDamage.%s", combat.crush_damage, |key, value| {
                section.read_ares_nullable_int(key, value)
            });
        if let Some(warhead) = resolve("CrushDamage.Warhead", TypeRef::Warhead) {
            combat.crush_damage_warhead = Some(warhead);
        }
        let ammo = &mut self.ammo;
        ammo.reload_rate = section.read_ares_nullable_double_bits("ReloadRate", ammo.reload_rate);
        ammo.reload_amount = section.read_ares_int("ReloadAmount", ammo.reload_amount);
        ammo.empty_reload_amount =
            section.read_ares_nullable_int("EmptyReloadAmount", ammo.empty_reload_amount);
        ammo.no_ammo_amount = section.read_ares_int("NoAmmoAmount", ammo.no_ammo_amount);
        ammo.no_ammo_weapon = section.read_ares_int("NoAmmoWeapon", ammo.no_ammo_weapon);

        let combat = &mut self.combat;
        combat.can_passive_acquire_guard =
            section.read_ares_bool("CanPassiveAquire.Guard", combat.can_passive_acquire_guard);
        combat.can_passive_acquire_cloak =
            section.read_ares_bool("CanPassiveAquire.Cloak", combat.can_passive_acquire_cloak);

        let heal = &mut self.self_healing;
        heal.rate = section.read_ares_nullable_double_bits("SelfHealing.Rate", heal.rate);
        heal.amount = read_promotable("SelfHealing.%sAmount", heal.amount, |key, value| {
            section.read_ares_nullable_int(key, value)
        });
        heal.max = read_promotable("SelfHealing.%sMax", heal.max, |key, value| {
            section.read_ares_nullable_double_bits(key, value)
        });
        heal.combat_delay = section.read_ares_int("SelfHealing.CombatDelay", heal.combat_delay);

        let movement = &mut self.movement;
        if let Some(types) = resolve_techno_list("Passengers.Allowed") {
            movement.passengers_allowed = types;
        }
        if let Some(types) = resolve_techno_list("Passengers.Disallowed") {
            movement.passengers_disallowed = types;
        }
        movement.no_manual_unload =
            section.read_ares_bool("NoManualUnload", movement.no_manual_unload);
        movement.no_manual_enter =
            section.read_ares_bool("NoManualEnter", movement.no_manual_enter);
        self.residual.no_self_guard_area =
            section.read_ares_bool("NoSelfGuardArea", self.residual.no_self_guard_area);

        self.presentation.enemy_ui_name = section.read_string_with(
            "EnemyUIName",
            2048,
            self.presentation.enemy_ui_name.take(),
            |_, label| Some(crate::rules::ini_value::truncate_native_bytes(label, 31).to_owned()),
        );

        for (slot, key) in ["DigIn", "DigOut"].into_iter().enumerate() {
            if let Some(anim) = resolve(key, TypeRef::Animation) {
                self.residual.dig_anims[slot] = Some(anim);
            }
        }

        let fall = &mut self.fall_rate;
        for (arm, prefix) in ["FallRate.Parachute", "FallRate.NoParachute"]
            .into_iter()
            .enumerate()
        {
            fall.steps[arm] = section.read_ares_int(prefix, fall.steps[arm]);
        }
        for (arm, key) in ["FallRate.ParachuteMax", "FallRate.NoParachuteMax"]
            .into_iter()
            .enumerate()
        {
            fall.caps[arm] = section.read_ares_nullable_int(key, fall.caps[arm]);
        }

        if let Some(fake_of) = resolve_techno("FakeOf") {
            self.residual.fake_of = fake_of;
        }

        self.movement.deploy_dir = section.read_string_with(
            "DeployDir",
            2048,
            self.movement.deploy_dir,
            |current, value| {
                crate::rules::ini_value::parse_ares_int(value)
                    .filter(|facing| (0..8).contains(facing))
                    .map(|facing| facing as u8)
                    .or(current)
            },
        );

        if let Some(convert_deploy) = resolve_techno("Convert.Deploy") {
            self.residual.convert_deploy = convert_deploy;
        }

        self.residual.unsellable =
            section.read_ares_nullable_bool("Unsellable", self.residual.unsellable);

        self.presentation.radial_indicator_radius = section.read_ares_nullable_int(
            "RadialIndicatorRadius",
            self.presentation.radial_indicator_radius,
        );
    }

    pub(crate) fn bind_sound_references(
        &mut self,
        section: Option<&IniSection>,
        sounds: &crate::rules::sound_ini::SoundRegistry,
    ) {
        let _ares = crate::rules::ares_switch::ares_reads();
        let read = |key| section.and_then(|section| sounds.read_ares_reference(section, key));
        self.presentation.airstrike_voices =
            ["VoiceAirstrikeAttack", "VoiceAirstrikeAbort"].map(read);
        self.residual.dig_sounds = ["DigInSound", "DigOutSound"].map(read);
    }

    pub(crate) fn bind_unit_lost_eva(&mut self, eva: Option<String>) {
        self.residual.unit_lost_eva = eva;
        self.residual.unit_lost_eva_bound = true;
    }

    pub(crate) fn unit_lost_eva(&self) -> Option<Option<&str>> {
        self.residual
            .unit_lost_eva_bound
            .then(|| self.residual.unit_lost_eva.as_deref())
    }

    pub(crate) fn dig_effects(&self, dig_in: bool) -> [Option<Option<&str>>; 2] {
        let slot = usize::from(!dig_in);
        [
            self.residual.dig_sounds[slot]
                .as_ref()
                .map(|sound| sound.as_deref()),
            self.residual.dig_anims[slot]
                .as_ref()
                .map(|anim| anim.as_deref()),
        ]
    }

    pub(crate) fn presentation(&self) -> &PresentationTypeRules {
        &self.presentation
    }

    pub(crate) fn missile(&self) -> Option<&CustomMissileRules> {
        self.missile.as_deref()
    }

    pub(crate) fn ammo(&self) -> &AmmoTypeRules {
        &self.ammo
    }

    pub(crate) fn combat(&self) -> &CombatTypeRules {
        &self.combat
    }

    pub(crate) fn damage(&self) -> &DamagePresentationRules {
        &self.damage
    }

    pub(crate) fn movement(&self) -> &MovementTypeRules {
        &self.movement
    }

    pub(crate) fn self_healing(&self) -> &SelfHealingTypeRules {
        &self.self_healing
    }

    pub(crate) fn fall_rate(&self) -> &FallRateTypeRules {
        &self.fall_rate
    }

    pub(crate) fn roles(&self) -> &TypeRoleRules {
        &self.roles
    }

    pub(crate) fn secret_lab_houses(&self) -> &SecretLabHouseRules {
        &self.secret_lab_houses
    }

    pub(crate) fn prerequisites(&self) -> &AresPrerequisiteRules {
        &self.prerequisites
    }

    pub(crate) fn prerequisites_mut(&mut self) -> &mut AresPrerequisiteRules {
        &mut self.prerequisites
    }

    pub(crate) fn tiberium(&self) -> &crate::rules::ares_tiberium::TiberiumTechnoRules {
        &self.tiberium
    }

    pub(crate) fn reverse_engineering(
        &self,
    ) -> (
        bool,
        Option<&crate::rules::superweapon_type::TechnoTypeReference>,
    ) {
        (
            self.residual.can_be_reversed,
            self.residual.reversed_as.as_ref(),
        )
    }

    pub(crate) fn carryall_allowed(&self) -> Option<bool> {
        self.residual.carryall_allowed
    }

    pub(crate) fn carryall_size_limit(&self) -> Option<i32> {
        self.residual.carryall_size_limit
    }

    pub(crate) fn assaulter_level(&self) -> i32 {
        self.residual.assaulter_level
    }

    pub(crate) fn no_self_guard_area(&self) -> bool {
        self.residual.no_self_guard_area
    }

    pub(crate) fn unsellable(&self, units_unsellable: bool) -> bool {
        self.residual.unsellable.unwrap_or(units_unsellable)
    }

    pub(crate) fn hunter_seeker_climb(
        &self,
        general: &crate::rules::native_processing::AresGeneralRules,
    ) -> HunterSeekerClimb {
        let [_, _, ascent, descent, emerge] = general.hunter_seeker_speeds();
        let own = &self.residual.hunter_seeker;
        HunterSeekerClimb {
            ascent: own[2].unwrap_or(ascent),
            descent: own[3].unwrap_or(descent),
            emerge: own[4].unwrap_or(emerge),
        }
    }

    pub(crate) fn hunter_seeker_proximities(
        &self,
        general: &crate::rules::native_processing::AresGeneralRules,
    ) -> (i32, i32) {
        let [detonate, descend, ..] = general.hunter_seeker_speeds();
        let own = &self.residual.hunter_seeker;
        (own[0].unwrap_or(detonate), own[1].unwrap_or(descend))
    }

    pub(crate) fn gattling_cyclic(&self) -> bool {
        self.gattling_cyclic
    }

    pub(crate) fn initial_payload(
        &self,
    ) -> (
        &[crate::rules::superweapon_type::TechnoTypeReference],
        &[i32],
    ) {
        (
            &self.residual.initial_payload_types,
            &self.residual.initial_payload_nums,
        )
    }

    pub(crate) fn convert_deploy(
        &self,
    ) -> Option<&crate::rules::superweapon_type::TechnoTypeReference> {
        self.residual.convert_deploy.as_ref()
    }
}

fn non_empty(name: &str) -> Option<String> {
    (!name.is_empty()).then(|| name.to_owned())
}

fn read_promotable<T: Copy>(
    format: &str,
    current: [T; 3],
    read: impl Fn(&str, Option<T>) -> Option<T>,
) -> [T; 3] {
    let common = format.replace("%s", "");
    let common = common.strip_suffix('.').unwrap_or(&common);
    let mut value = read(common, None).map_or(current, |all| [all; 3]);
    for (slot, rank) in ["Rookie", "Veteran", "Elite"].into_iter().enumerate() {
        let key = format.replace("%s", rank);
        if let Some(read) = read(&key, Some(value[slot])) {
            value[slot] = read;
        }
    }
    value
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::RulesLayerStack;
    use crate::rules::ruleset::RuleSet;

    fn rules(extra: &str) -> RuleSet {
        let text = format!(
            "[AircraftTypes]\n0=MYMISL\n1=PLAIN\n[Animations]\n0=V3TRAIL\n1=MYPUFF\n\
             [Warheads]\n0=MYWH\n[MYMISL]\nPrimary=MYGUN\n{extra}\n[PLAIN]\nStrength=1\n\
             [MYGUN]\nDamage=50\nWarhead=MYWH\n"
        );
        let processed = RulesLayerStack::new(IniFile::from_str(&text))
            .process()
            .unwrap();
        RuleSet::from_processed_rules(&processed).unwrap()
    }

    #[test]
    fn prerequisite_lists_clamp_at_the_list_limit() {
        let ini = IniFile::from_str("[T]\nPrerequisite.Lists=1000000\n");
        let mut prerequisites = super::AresPrerequisiteRules::default();
        prerequisites.read_pass(ini.section_or_empty("T"), &mut Vec::new(), |_, prior| {
            prior.to_vec()
        });
        assert_eq!(
            prerequisites.extra_lists().len(),
            super::PREREQUISITE_LIST_LIMIT as usize
        );
    }

    #[test]
    fn aircraft_types_seed_their_puffs_and_keep_the_rules_block() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = rules("");
        let ext = rules.rocket_type_ext("PLAIN");
        assert_eq!(ext.trailer_anim, Some("V3TRAIL"));
        assert_eq!(ext.takeoff_anim, None);
        assert_eq!((ext.trailer_separation, ext.weapons), (3, [None, None]));
        assert!(std::ptr::eq(
            rules.rocket_block("PLAIN").0,
            rules.missile_spawn.rocket_block("PLAIN").0,
        ));
        assert_eq!(rules.spawn_missile_wait_frames("PLAIN"), None);
    }

    #[test]
    fn custom_missile_reads_its_block_warheads_and_weapons() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = rules(
            "Missile.Custom=yes\nMissile.PauseFrames=5\nMissile.TiltFrames=40\n\
             Missile.PitchInitial=0.25\nMissile.RaiseRate=2.9\nMissile.Damage=300\n\
             Missile.LazyCurve=yes\nMissile.Warhead=MYWH\nMissile.EliteWarhead=UNKNOWN\n\
             Missile.TrailerAnim=none\nMissile.TakeOffAnim=MYPUFF\n\
             Missile.TrailerSeparation=7\nMissile.EliteWeapon=MYGUN\n",
        );
        let (block, cmisl) = rules.rocket_block("MYMISL");
        assert!(!cmisl);
        assert_eq!(block.type_name, "MYMISL");
        assert_eq!((block.pause_frames, block.tilt_frames), (5, 40));
        assert_eq!(block.pitch_initial.bits(), 0x3E80_0000);
        assert_eq!(
            (block.raise_rate, block.damage, block.elite_damage),
            (2, 300, 0)
        );
        assert_eq!((block.altitude, block.body_length), (0, 0));
        assert!(block.lazy_curve);
        assert_eq!(block.warhead_for(false), "MYWH");
        assert_eq!(block.warhead_for(true), "");
        let ext = rules.rocket_type_ext("MYMISL");
        assert_eq!(ext.trailer_anim, None);
        assert_eq!(ext.takeoff_anim, Some("MYPUFF"));
        assert_eq!(ext.trailer_separation, 7);
        assert_eq!(ext.weapons, [None, Some("MYGUN")]);
        assert_eq!(rules.spawn_missile_wait_frames("MYMISL"), Some(45));
    }

    #[test]
    fn initialize_seeds_the_desolator_and_cow_roles_by_id() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        use crate::util::native_x87::NativeF64Bits;
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n0=DESO\n1=COW\n2=E1\n[DESO]\nStrength=1\n\
             [E1]\nIsDesolator=yes\nIsBomb=yes\nDrain.Local=yes\nDrain.Amount=-5\n\
             [COW]\nIsCow=no\n",
        ))
        .unwrap();
        let roles = |name: &str| rules.object(name).unwrap().techno_combat().roles().clone();
        let deso = roles("DESO");
        assert!(deso.is_desolator() && deso.is_desolator_rad_dependant && !deso.is_cow());
        assert!(!roles("COW").is_cow());
        let e1 = roles("E1");
        assert!(e1.is_desolator() && !e1.is_desolator_rad_dependant && e1.is_bomb());
        assert_eq!(e1.drain(), (true, -5));
        let heal = rules
            .object("E1")
            .unwrap()
            .techno_combat()
            .self_healing()
            .clone();
        assert_eq!(heal.amount_and_max(2), (1, NativeF64Bits::ONE));
    }

    #[test]
    fn a_huge_initial_payload_count_stops_at_the_bound() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n0=E1\n[E1]\nInitialPayload.Nums=2147483647,-1\n",
        ))
        .unwrap();
        let ext = rules.object("E1").unwrap().techno_combat();
        assert_eq!(
            ext.residual.initial_payload_nums,
            [super::INITIAL_PAYLOAD_NUM_LIMIT, -1]
        );
    }

    #[test]
    fn residual_and_presentation_keys_read_with_constructor_defaults() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        use crate::rules::sound_ini::{EvaRegistry, SoundRegistry};
        let ini = IniFile::from_str(
            "[InfantryTypes]\n0=E1\n1=E2\n[BuildingTypes]\n0=POWR\n[Animations]\n0=DIG\n\
             [E1]\nInitialPayload.Types=E2,Missing,E1\nInitialPayload.Nums=1,x,3\n\
             CanBeReversed=no\nReversedAs=E2\n\
             Carryall.Allowed=yes\nCarryall.SizeLimit=2\nHunterSeeker.AscentSpeed=7\n\
             HunterSeeker.EmergeSpeed=bad\nAssaulter.Level=2\nNoSelfGuardArea=yes\n\
             EnemyUIName=NAME:0123456789012345678901234567890123\nDigIn=DIG\nDigOut=none\n\
             FakeOf=E2\nConvert.Deploy=Missing\nRadialIndicatorRadius=5\n\
             VoiceAirstrikeAttack=Hit\nVoiceAirstrikeAbort=none\nDigInSound=Missing\n\
             EVA.Lost=none\n[E2]\nStrength=1\n[POWR]\nStrength=1\n",
        );
        let mut rules = RuleSet::from_ini(&ini).unwrap();
        let sounds = SoundRegistry::from_ini(&IniFile::from_str("[SoundList]\n0=Hit\n"));
        rules.bind_type_sound_references(&ini, &sounds);
        let eva = EvaRegistry::from_ini(&IniFile::from_str(
            "[DialogList]\n0=EVA_UnitLost\n[EVA_UnitLost]\nAllied=LOST\n",
        ));
        rules.bind_type_eva_references(&ini, &eva);
        let ext = |name: &str| rules.object(name).unwrap().techno_combat().clone();
        let id = |reference: &Option<crate::rules::superweapon_type::TechnoTypeReference>| {
            reference.as_ref().map(|reference| reference.id.clone())
        };
        let e1 = ext("E1");
        let residual = &e1.residual;
        assert_eq!(residual.initial_payload_nums, [1, 3]);

        let payload: Vec<_> = residual
            .initial_payload_types
            .iter()
            .map(|reference| reference.id.as_str())
            .collect();
        assert_eq!(payload, ["E2", "E1"]);
        assert!(!residual.can_be_reversed);
        assert_eq!(id(&residual.reversed_as).as_deref(), Some("E2"));
        assert_eq!(
            (residual.carryall_allowed, residual.carryall_size_limit),
            (Some(true), Some(2))
        );
        assert_eq!(residual.hunter_seeker, [None, None, Some(7), None, None]);
        assert_eq!(residual.assaulter_level, 2);
        assert!(residual.no_self_guard_area);
        assert_eq!(residual.dig_anims, [Some(Some("DIG".into())), Some(None)]);
        assert_eq!(residual.dig_sounds, [None, None]);
        assert_eq!(id(&residual.fake_of).as_deref(), Some("E2"));
        assert_eq!(residual.convert_deploy, None);
        assert_eq!(residual.unit_lost_eva, None);
        let presentation = e1.presentation();
        assert_eq!(
            presentation.enemy_ui_name(),
            Some("NAME:01234567890123456789012345")
        );
        assert_eq!(presentation.radial_indicator_radius(), Some(5));
        assert_eq!(presentation.airstrike_voice(false), Some(Some("Hit")));
        assert_eq!(presentation.airstrike_voice(true), Some(None));
        let e2 = ext("E2");
        let residual = &e2.residual;
        assert!(residual.can_be_reversed && residual.initial_payload_nums.is_empty());
        assert!(residual.initial_payload_types.is_empty());
        assert_eq!(residual.reversed_as, None);
        assert_eq!(residual.hunter_seeker, [None; 5]);
        assert_eq!(
            (residual.assaulter_level, residual.no_self_guard_area),
            (0, false)
        );
        assert_eq!(residual.dig_anims, [None, None]);
        assert_eq!(residual.unit_lost_eva.as_deref(), Some("EVA_UnitLost"));
        assert_eq!(e2.presentation().enemy_ui_name(), None);
        assert_eq!(e2.presentation().radial_indicator_radius(), None);
        assert_eq!(e2.presentation().airstrike_voice(false), None);
        assert_eq!(ext("POWR").residual.unit_lost_eva, None);
    }
}

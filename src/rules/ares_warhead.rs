use crate::rules::ini_parser::IniSection;
use crate::util::native_x87::NativeF64Bits;

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresWarheadRules {
    duration: i32,
    cap: i32,
    sparkles: Option<String>,
    affects_enemies: bool,
    affects_owner: Option<bool>,
    attach_effect: AttachEffectRules,
    #[serde(default)]
    kill_driver: KillDriverRules,
    #[serde(default)]
    effects_require_damage: bool,
    #[serde(default = "default_effects_require_verses")]
    effects_require_verses: bool,
    #[serde(default)]
    combat: WarheadCombatRules,
}
impl Default for AresWarheadRules {
    fn default() -> Self {
        Self {
            duration: 0,
            cap: -1,
            sparkles: None,
            affects_enemies: true,
            affects_owner: None,
            attach_effect: Default::default(),
            kill_driver: Default::default(),
            effects_require_damage: false,
            effects_require_verses: true,
            combat: Default::default(),
        }
    }
}
impl AresWarheadRules {
    pub(crate) fn duration(&self) -> i32 {
        self.duration
    }
    pub(crate) fn cap(&self) -> i32 {
        self.cap
    }
    pub(crate) fn can_affect_house(
        &self,
        source_exists: bool,
        same_owner: bool,
        allied: bool,
        affects_allies: bool,
    ) -> bool {

        !source_exists
            || if same_owner && self.affects_owner.is_some() {
                self.affects_owner.expect("present owner override")
            } else if allied {
                affects_allies
            } else {
                self.affects_enemies
            }
    }
    pub(crate) fn sparkles(&self) -> Option<&str> {
        self.sparkles.as_deref()
    }
    pub(crate) fn attach_effect(&self) -> &AttachEffectRules {
        &self.attach_effect
    }
    pub(crate) fn affects_enemies(&self) -> bool {
        self.affects_enemies
    }
    pub(crate) fn affects_owner(&self) -> Option<bool> {
        self.affects_owner
    }
    pub(crate) fn kill_driver(&self) -> &KillDriverRules {
        &self.kill_driver
    }
    pub(crate) fn effects_require_damage(&self) -> bool {
        self.effects_require_damage
    }
    pub(crate) fn effects_require_verses(&self) -> bool {
        self.effects_require_verses
    }
    pub(crate) fn combat(&self) -> &WarheadCombatRules {
        &self.combat
    }

    pub(crate) fn combat_mut(&mut self) -> &mut WarheadCombatRules {
        &mut self.combat
    }
    pub(crate) fn read_pass(
        &mut self,
        section: &IniSection,
        sparkle: Option<Option<String>>,
        animation: Option<Option<String>>,
    ) {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.duration = section.read_ares_int("EMP.Duration", self.duration);
        self.cap = section.read_ares_int("EMP.Cap", self.cap);
        if let Some(sparkle) = sparkle {
            self.sparkles = sparkle;
        }
        self.affects_enemies = section.read_ares_bool("AffectsEnemies", self.affects_enemies);
        self.affects_owner = section.read_ares_nullable_bool("AffectsOwner", self.affects_owner);
        self.kill_driver.read_pass(section);

        self.effects_require_damage =
            section.read_ares_bool("EffectsRequireDamage", self.effects_require_damage);
        self.effects_require_verses =
            section.read_ares_bool("EffectsRequireVerses", self.effects_require_verses);
        self.attach_effect.read_pass(section, animation);
    }
}

fn default_effects_require_verses() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) enum HouseSelector {
    Default,
    Invoker,
    Killer,
    Victim,
    Civilian,
    Special,
    Neutral,
    Random,
}

impl HouseSelector {
    pub(crate) fn read(self, section: &IniSection, key: &str) -> Self {
        let _ares = crate::rules::ares_switch::ares_reads();
        const VALUES: [(&str, HouseSelector); 8] = [
            ("default", HouseSelector::Default),
            ("invoker", HouseSelector::Invoker),
            ("killer", HouseSelector::Killer),
            ("victim", HouseSelector::Victim),
            ("civilian", HouseSelector::Civilian),
            ("special", HouseSelector::Special),
            ("neutral", HouseSelector::Neutral),
            ("random", HouseSelector::Random),
        ];
        section.read_string_with(key, 2048, self, |current, raw| {
            VALUES
                .iter()
                .find_map(|(name, value)| name.eq_ignore_ascii_case(raw).then_some(*value))
                .unwrap_or(current)
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct KillDriverRules {
    enabled: bool,
    kill_below_percent: NativeF64Bits,
    chance: NativeF64Bits,
    owner: HouseSelector,
    remove_veterancy: bool,
}

impl Default for KillDriverRules {
    fn default() -> Self {
        Self {
            enabled: false,
            kill_below_percent: NativeF64Bits::ONE,
            chance: NativeF64Bits::ONE,
            owner: HouseSelector::Special,
            remove_veterancy: false,
        }
    }
}

impl KillDriverRules {
    fn read_pass(&mut self, section: &IniSection) {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.enabled = section.read_ares_bool("KillDriver", self.enabled);
        self.kill_below_percent =
            section.read_ares_double_bits("KillDriver.KillBelowPercent", self.kill_below_percent);
        self.chance = section.read_ares_double_bits("KillDriver.Chance", self.chance);
        self.owner = self.owner.read(section, "KillDriver.Owner");
        self.remove_veterancy =
            section.read_ares_bool("KillDriver.RemoveVeterancy", self.remove_veterancy);
    }
    pub(crate) fn enabled(&self) -> bool {
        self.enabled
    }
    pub(crate) fn kill_below_percent(&self) -> NativeF64Bits {
        self.kill_below_percent
    }
    pub(crate) fn chance(&self) -> NativeF64Bits {
        self.chance
    }
    pub(crate) fn owner(&self) -> HouseSelector {
        self.owner
    }
    pub(crate) fn remove_veterancy(&self) -> bool {
        self.remove_veterancy
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct WarheadGlobalRules {

    damage_air_consider_bridges: bool,

    iron_curtain_flash: bool,
}

impl Default for WarheadGlobalRules {
    fn default() -> Self {
        Self {
            damage_air_consider_bridges: false,
            iron_curtain_flash: true,
        }
    }
}

impl WarheadGlobalRules {
    pub(crate) fn read_before_type_data(&mut self, pass: &crate::rules::ini_parser::IniFile) {
        let _ares = crate::rules::ares_switch::ares_reads();
        if let Some(section) = pass.section("General") {
            self.damage_air_consider_bridges = section
                .read_ares_bool("DamageAirConsiderBridges", self.damage_air_consider_bridges);
        }
        if let Some(section) = pass.section("AudioVisual") {
            self.iron_curtain_flash =
                section.read_ares_bool("IronCurtainFlash", self.iron_curtain_flash);
        }
    }
    pub(crate) fn damage_air_consider_bridges(&self) -> bool {
        self.damage_air_consider_bridges
    }
    pub(crate) fn iron_curtain_flash(&self) -> bool {
        self.iron_curtain_flash
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RelativeDamageKind {
    Buildings,
    Aircraft,
    Infantry,
    Vehicles,
    Terrain,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct WarheadCombatRules {

    #[serde(default)]
    mind_control_permanent: bool,

    #[serde(default)]
    iron_curtain_duration: i32,
    #[serde(default = "default_iron_curtain_cap")]
    iron_curtain_cap: i32,

    #[serde(default)]
    inf_death_anim: Option<String>,

    #[serde(default)]
    sonar_duration: i32,

    #[serde(default)]
    disable_weapons_duration: i32,

    #[serde(default)]
    ion_cannon: IonCannonRules,

    iron_curtain_flash: Option<bool>,

    temporal_health_factor: NativeF64Bits,

    temporal_warp_away: Option<Option<String>>,

    deployed_damage: NativeF64Bits,

    malicious: bool,

    prevent_scatter: bool,

    bridge_absolute_destroyer: Option<bool>,

    cell_spread_max_affect: i32,

    damage_air_threshold: i32,

    unit_lost_suppress: bool,

    death_weapon_suppress_vehicles: bool,
    death_weapon_suppress_infantry: bool,

    death_weapon_suppress: Vec<crate::rules::superweapon_type::TechnoTypeReference>,

    relative_damage: bool,
    relative_damage_by_kind: [i32; 5],

    flash_duration: i32,

    allow_zero_damage: bool,

    die_sound_override: Option<Option<String>>,
    voice_die_override: Option<Option<String>>,

    culling_below_health: [i32; 3],
    culling_chance: [i32; 3],

    #[serde(default)]
    nuke_flash_duration: Option<i32>,
    #[serde(default)]
    pre_impact_anim: Option<String>,
    #[serde(default)]
    pre_impact_anim_moves: bool,
}

impl Default for WarheadCombatRules {
    fn default() -> Self {
        Self {
            mind_control_permanent: false,
            iron_curtain_duration: 0,
            iron_curtain_cap: default_iron_curtain_cap(),
            inf_death_anim: None,
            sonar_duration: 0,
            disable_weapons_duration: 0,
            ion_cannon: IonCannonRules::default(),
            iron_curtain_flash: None,
            temporal_health_factor: NativeF64Bits::from_bits(0),
            temporal_warp_away: None,
            deployed_damage: NativeF64Bits::ONE,
            malicious: true,
            prevent_scatter: false,
            bridge_absolute_destroyer: None,
            cell_spread_max_affect: -1,
            damage_air_threshold: 0,
            unit_lost_suppress: false,
            death_weapon_suppress_vehicles: false,
            death_weapon_suppress_infantry: false,
            death_weapon_suppress: Vec::new(),
            relative_damage: false,
            relative_damage_by_kind: [0; 5],
            flash_duration: 0,
            allow_zero_damage: false,
            die_sound_override: None,
            voice_die_override: None,

            culling_below_health: [0, 0, -1],
            culling_chance: [-1; 3],
            nuke_flash_duration: None,
            pre_impact_anim: None,
            pre_impact_anim_moves: false,
        }
    }
}

fn default_iron_curtain_cap() -> i32 {
    -1
}

impl WarheadCombatRules {

    pub(crate) fn read_pass(
        &mut self,
        section: &IniSection,
        temporal_warp_away: Option<Option<String>>,
        inf_death_anim: Option<Option<String>>,
        death_weapon_suppress: Option<Vec<crate::rules::superweapon_type::TechnoTypeReference>>,
    ) {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.mind_control_permanent =
            section.read_ares_bool("MindControl.Permanent", self.mind_control_permanent);
        self.iron_curtain_duration =
            section.read_ares_int("IronCurtain.Duration", self.iron_curtain_duration);
        self.iron_curtain_cap = section.read_ares_int("IronCurtain.Cap", self.iron_curtain_cap);
        if let Some(anim) = inf_death_anim {
            self.inf_death_anim = anim;
        }

        self.sonar_duration = section.read_ares_int("Sonar.Duration", self.sonar_duration);
        self.disable_weapons_duration =
            section.read_ares_int("DisableWeapons.Duration", self.disable_weapons_duration);
        self.iron_curtain_flash =
            section.read_ares_nullable_bool("IronCurtain.Flash", self.iron_curtain_flash);
        self.temporal_health_factor =
            section.read_ares_double_bits("Temporal.HealthFactor", self.temporal_health_factor);
        if temporal_warp_away.is_some() {
            self.temporal_warp_away = temporal_warp_away;
        }
        self.deployed_damage =
            section.read_ares_double_bits("Damage.Deployed", self.deployed_damage);
        self.malicious = section.read_ares_bool("Malicious", self.malicious);
        self.prevent_scatter = section.read_ares_bool("PreventScatter", self.prevent_scatter);
        self.bridge_absolute_destroyer = section
            .read_ares_nullable_bool("BridgeAbsoluteDestroyer", self.bridge_absolute_destroyer);
        self.cell_spread_max_affect =
            section.read_ares_int("CellSpread.MaxAffect", self.cell_spread_max_affect);
        self.damage_air_threshold =
            section.read_ares_int("DamageAirThreshold", self.damage_air_threshold);
        self.unit_lost_suppress =
            section.read_ares_bool("UnitLost.Suppress", self.unit_lost_suppress);
        self.death_weapon_suppress_vehicles = section.read_ares_bool(
            "DeathWeapon.SuppressVehicles",
            self.death_weapon_suppress_vehicles,
        );
        self.death_weapon_suppress_infantry = section.read_ares_bool(
            "DeathWeapon.SuppressInfantry",
            self.death_weapon_suppress_infantry,
        );
        if let Some(list) = death_weapon_suppress {
            self.death_weapon_suppress = list;
        }
        self.relative_damage = section.read_ares_bool("RelativeDamage", self.relative_damage);
        for (slot, key) in [
            "RelativeDamage.Buildings",
            "RelativeDamage.Aircraft",
            "RelativeDamage.Infantry",
            "RelativeDamage.Vehicles",
            "RelativeDamage.Terrain",
        ]
        .into_iter()
        .enumerate()
        {
            self.relative_damage_by_kind[slot] =
                section.read_ares_int(key, self.relative_damage_by_kind[slot]);
        }
        self.flash_duration = section.read_ares_int("Flash.Duration", self.flash_duration);
        self.allow_zero_damage = section.read_ares_bool("AllowZeroDamage", self.allow_zero_damage);
        self.culling_below_health = read_promotable_int(
            section,
            ["Culling.BelowHealth", "Culling.RookieBelowHealth"],
            ["Culling.VeteranBelowHealth", "Culling.EliteBelowHealth"],
            self.culling_below_health,
        );
        self.culling_chance = read_promotable_int(
            section,
            ["Culling.Chance", "Culling.RookieChance"],
            ["Culling.VeteranChance", "Culling.EliteChance"],
            self.culling_chance,
        );
    }

    pub(crate) fn initialize_nuke(&mut self, nuke_ball: Option<String>) {
        self.pre_impact_anim = nuke_ball;
        self.nuke_flash_duration = Some(30);
    }

    pub(crate) fn read_nuke_pass(
        &mut self,
        section: &IniSection,
        pre_impact_anim: Option<Option<String>>,
    ) {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.nuke_flash_duration =
            section.read_ares_nullable_int("NukeFlash.Duration", self.nuke_flash_duration);
        if let Some(anim) = pre_impact_anim {
            self.pre_impact_anim = anim;
        }
        self.pre_impact_anim_moves =
            section.read_ares_bool("PreImpactAnim.Moves", self.pre_impact_anim_moves);
    }

    pub(crate) fn nuke_flash_duration(&self) -> Option<i32> {
        self.nuke_flash_duration
    }

    pub(crate) fn pre_impact_anim(&self) -> Option<&str> {
        self.pre_impact_anim.as_deref()
    }

    pub(crate) fn pre_impact_anim_moves(&self) -> bool {
        self.pre_impact_anim_moves
    }

    pub(crate) fn bind_sound_overrides(
        &mut self,
        section: Option<&IniSection>,
        sounds: &crate::rules::sound_ini::SoundRegistry,
    ) {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.die_sound_override =
            section.and_then(|section| sounds.read_ares_reference(section, "DieSound.Override"));
        self.voice_die_override =
            section.and_then(|section| sounds.read_ares_reference(section, "VoiceDie.Override"));
    }

    pub(crate) fn mind_control_permanent(&self) -> bool {
        self.mind_control_permanent
    }

    pub(crate) fn iron_curtain(&self) -> (i32, i32) {
        (self.iron_curtain_duration, self.iron_curtain_cap)
    }
    pub(crate) fn inf_death_anim(&self) -> Option<&str> {
        self.inf_death_anim.as_deref()
    }
    pub(crate) fn sonar_duration(&self) -> i32 {
        self.sonar_duration
    }
    pub(crate) fn disable_weapons_duration(&self) -> i32 {
        self.disable_weapons_duration
    }
    pub(crate) fn ion_cannon(&self) -> &IonCannonRules {
        &self.ion_cannon
    }

    pub(crate) fn ion_cannon_mut(&mut self) -> &mut IonCannonRules {
        &mut self.ion_cannon
    }
    pub(crate) fn iron_curtain_flash(&self) -> Option<bool> {
        self.iron_curtain_flash
    }
    pub(crate) fn temporal_health_factor(&self) -> NativeF64Bits {
        self.temporal_health_factor
    }

    pub(crate) fn temporal_warp_away<'a>(&'a self, rules_warp_away: &'a str) -> Option<&'a str> {
        match &self.temporal_warp_away {
            Some(anim) => anim.as_deref(),
            None => Some(rules_warp_away),
        }
    }
    pub(crate) fn deployed_damage(&self) -> NativeF64Bits {
        self.deployed_damage
    }
    pub(crate) fn malicious(&self) -> bool {
        self.malicious
    }
    pub(crate) fn prevent_scatter(&self) -> bool {
        self.prevent_scatter
    }

    pub(crate) fn bridge_absolute_destroyer(&self, is_ion_cannon_warhead: bool) -> bool {
        self.bridge_absolute_destroyer
            .unwrap_or(is_ion_cannon_warhead)
    }
    pub(crate) fn cell_spread_max_affect(&self) -> i32 {
        self.cell_spread_max_affect
    }
    pub(crate) fn damage_air_threshold(&self) -> i32 {
        self.damage_air_threshold
    }
    pub(crate) fn unit_lost_suppress(&self) -> bool {
        self.unit_lost_suppress
    }

    pub(crate) fn suppresses_death_weapon(
        &self,
        category: crate::rules::object_type::ObjectCategory,
        type_id: &str,
    ) -> bool {
        use crate::rules::object_type::ObjectCategory;
        (category == ObjectCategory::Vehicle && self.death_weapon_suppress_vehicles)
            || (category == ObjectCategory::Infantry && self.death_weapon_suppress_infantry)
            || self.death_weapon_suppress.iter().any(|listed| {
                listed.category == category && listed.id.eq_ignore_ascii_case(type_id)
            })
    }

    pub(crate) fn relative_damage(
        &self,
        kind: Option<RelativeDamageKind>,
        health: i32,
        strength: Option<i32>,
    ) -> Option<i32> {
        if !self.relative_damage {
            return None;
        }
        let value = kind.map_or(0, |kind| self.relative_damage_by_kind[kind as usize]);
        Some(match value {
            0 => 0,
            value if value < 0 => health.wrapping_mul(value).wrapping_div(-100),
            value => strength.map_or(0, |strength| strength.wrapping_mul(value) / 100),
        })
    }
    pub(crate) fn flash_duration(&self) -> i32 {
        self.flash_duration
    }
    pub(crate) fn allow_zero_damage(&self) -> bool {
        self.allow_zero_damage
    }
    pub(crate) fn die_sound_override(&self) -> Option<Option<&str>> {
        self.die_sound_override.as_ref().map(Option::as_deref)
    }
    pub(crate) fn voice_die_override(&self) -> Option<Option<&str>> {
        self.voice_die_override.as_ref().map(Option::as_deref)
    }

    pub(crate) fn culling(&self, rank: usize) -> (i32, i32) {
        (self.culling_below_health[rank], self.culling_chance[rank])
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct IonCannonRules {

    enabled: bool,

    rock: bool,

    ripple_radius: Option<i32>,

    blast: Option<Option<String>>,
    beam: Option<Option<String>>,
    warhead: Option<Option<String>>,

    damage: Option<i32>,
}

impl Default for IonCannonRules {
    fn default() -> Self {
        Self {
            enabled: false,
            rock: true,
            ripple_radius: None,
            blast: None,
            beam: None,
            warhead: None,
            damage: None,
        }
    }
}

impl IonCannonRules {

    pub(crate) fn read_pass(
        &mut self,
        section: &IniSection,
        blast: Option<Option<String>>,
        beam: Option<Option<String>>,
        warhead: Option<Option<String>>,
    ) {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.enabled = section.read_ares_bool("IonCannon", self.enabled);
        self.rock = section.read_ares_bool("IonCannon.Rock", self.rock);
        self.ripple_radius = section.read_ares_nullable_int("Ripple.Radius", self.ripple_radius);
        self.ripple_radius = section.read_ares_nullable_int("IonCannon.Ripple", self.ripple_radius);
        for (field, value) in [
            (&mut self.blast, blast),
            (&mut self.beam, beam),
            (&mut self.warhead, warhead),
        ] {
            if value.is_some() {
                *field = value;
            }
        }
        self.damage = section.read_ares_nullable_int("IonCannon.Damage", self.damage);
    }
    pub(crate) fn enabled(&self) -> bool {
        self.enabled
    }
    pub(crate) fn rock(&self) -> bool {
        self.rock
    }

    pub(crate) fn raises_blast(&self) -> bool {
        self.enabled || self.ripple_radius.unwrap_or(0) > 0
    }

    pub(crate) fn blast_lifetime(&self) -> i32 {
        let radius = self
            .ripple_radius
            .unwrap_or(if self.enabled { 79 } else { 0 });
        radius.wrapping_add(1).min(79)
    }

    pub(crate) fn blast<'a>(&'a self, rules_default: &'a str) -> Option<&'a str> {
        nullable_name(&self.blast, rules_default)
    }
    pub(crate) fn beam<'a>(&'a self, rules_default: &'a str) -> Option<&'a str> {
        nullable_name(&self.beam, rules_default)
    }
    pub(crate) fn warhead<'a>(&'a self, rules_default: &'a str) -> Option<&'a str> {
        nullable_name(&self.warhead, rules_default)
    }
    pub(crate) fn damage(&self, rules_default: i32) -> i32 {
        self.damage.unwrap_or(rules_default)
    }
}

fn nullable_name<'a>(value: &'a Option<Option<String>>, rules_default: &'a str) -> Option<&'a str> {
    match value {
        Some(name) => name.as_deref(),
        None => Some(rules_default),
    }
}

fn read_promotable_int(
    section: &IniSection,
    [common, rookie]: [&str; 2],
    [veteran, elite]: [&str; 2],
    current: [i32; 3],
) -> [i32; 3] {
    let mut value = section
        .read_ares_nullable_int(common, None)
        .map_or(current, |all| [all; 3]);
    for (slot, key) in [rookie, veteran, elite].into_iter().enumerate() {
        value[slot] = section.read_ares_int(key, value[slot]);
    }
    value
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AttachEffectRules {
    duration: i32,
    cumulative: bool,
    animation: Option<String>,
    anim_reset_on_reapply: bool,
    temporal_hides_anim: bool,
    penetrates_iron_curtain: bool,
    force_decloak: bool,
    discard_on_entry: bool,
    firepower: NativeF64Bits,
    armor: NativeF64Bits,
    rof: NativeF64Bits,
    speed: NativeF64Bits,
    cloakable: bool,
    delay: i32,
    initial_delay: i32,
}
impl Default for AttachEffectRules {
    fn default() -> Self {
        Self {
            duration: 0,
            cumulative: false,
            animation: None,
            anim_reset_on_reapply: false,
            temporal_hides_anim: false,
            penetrates_iron_curtain: false,
            force_decloak: false,
            discard_on_entry: false,
            firepower: NativeF64Bits::ONE,
            armor: NativeF64Bits::ONE,
            rof: NativeF64Bits::ONE,
            speed: NativeF64Bits::ONE,
            cloakable: false,
            delay: 0,
            initial_delay: 0,
        }
    }
}
impl AttachEffectRules {
    pub(crate) fn duration(&self) -> i32 {
        self.duration
    }
    pub(crate) fn animation(&self) -> Option<&str> {
        self.animation.as_deref()
    }
    pub(crate) fn cumulative(&self) -> bool {
        self.cumulative
    }
    pub(crate) fn anim_reset_on_reapply(&self) -> bool {
        self.anim_reset_on_reapply
    }
    pub(crate) fn discard_on_entry(&self) -> bool {
        self.discard_on_entry
    }
    pub(crate) fn force_decloak(&self) -> bool {
        self.force_decloak
    }
    pub(crate) fn penetrates_iron_curtain(&self) -> bool {
        self.penetrates_iron_curtain
    }
    pub(crate) fn speed_multiplier(&self) -> NativeF64Bits {
        self.speed
    }
    pub(crate) fn firepower_multiplier(&self) -> NativeF64Bits {
        self.firepower
    }
    pub(crate) fn armor_multiplier(&self) -> NativeF64Bits {
        self.armor
    }
    pub(crate) fn rof_multiplier(&self) -> NativeF64Bits {
        self.rof
    }
    pub(crate) fn cloakable(&self) -> bool {
        self.cloakable
    }
    pub(crate) fn delay(&self) -> i32 {
        self.delay
    }
    pub(crate) fn initial_delay(&self) -> i32 {
        self.initial_delay
    }

    pub(crate) fn visual_combat_path(&self) -> bool {
        !self.temporal_hides_anim
    }
    pub(crate) fn read_pass(&mut self, section: &IniSection, animation: Option<Option<String>>) {
        let _ares = crate::rules::ares_switch::ares_reads();

        self.duration = section.read_ares_int("AttachEffect.Duration", self.duration);
        self.cumulative = section.read_ares_bool("AttachEffect.Cumulative", self.cumulative);
        if let Some(animation) = animation {
            self.animation = animation;
        }
        self.anim_reset_on_reapply = section.read_ares_bool(
            "AttachEffect.AnimResetOnReapply",
            self.anim_reset_on_reapply,
        );
        self.temporal_hides_anim =
            section.read_ares_bool("AttachEffect.TemporalHidesAnim", self.temporal_hides_anim);
        self.penetrates_iron_curtain = section.read_ares_bool(
            "AttachEffect.PenetratesIronCurtain",
            self.penetrates_iron_curtain,
        );
        self.force_decloak =
            section.read_ares_bool("AttachEffect.ForceDecloak", self.force_decloak);
        self.discard_on_entry =
            section.read_ares_bool("AttachEffect.DiscardOnEntry", self.discard_on_entry);
        self.firepower =
            section.read_ares_double_bits("AttachEffect.FirepowerMultiplier", self.firepower);
        self.armor = section.read_ares_double_bits("AttachEffect.ArmorMultiplier", self.armor);
        self.rof = section.read_ares_double_bits("AttachEffect.ROFMultiplier", self.rof);
        self.speed = section.read_ares_double_bits("AttachEffect.SpeedMultiplier", self.speed);
        self.cloakable = section.read_ares_bool("AttachEffect.Cloakable", self.cloakable);
        self.delay = section.read_ares_int("AttachEffect.Delay", self.delay);
        self.initial_delay = section.read_ares_int("AttachEffect.InitialDelay", self.initial_delay);
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;
    use crate::rules::{
        ini_parser::IniFile,
        native_processing::{RulesLayerKind, RulesLayerStack},
        ruleset::RuleSet,
    };

    #[test]
    fn self_attach_effect_uses_retained_type_reader_and_build_gate() {
        for ares_way in [false, true] {
            let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
            let root = IniFile::from_str(
                "[VehicleTypes]\n0=SELF_TEST\n[Animations]\n0=GLOW\n\
            [SELF_TEST]\nStrength=100\nAttachEffect.Duration=3\nAttachEffect.Delay=2\n\
            AttachEffect.InitialDelay=2\nAttachEffect.Cloakable=yes\nAttachEffect.Animation=GLOW\n",
            );
            let read = |extra: &str| {
                let mut layers = RulesLayerStack::new(root.clone());
                layers.push(RulesLayerKind::Scenario, IniFile::from_str(extra));
                RuleSet::from_processed_rules(&layers.process().unwrap()).unwrap()
            };
            let rules = read(
                "[SELF_TEST]\nAttachEffect.Duration=junk\nAttachEffect.InitialDelay=0\nCloakable.Allowed=no\n",
            );
            let kind = rules.object("SELF_TEST").unwrap();
            if ares_way {
                let effect = kind.self_attach_effect().unwrap();
                assert_eq!(
                    (effect.duration(), effect.delay(), effect.initial_delay()),
                    (3, 2, 0)
                );
                assert!(effect.cloakable());
                assert_eq!(effect.animation(), Some("GLOW"));
                assert!(!kind.cloak_allowed());
                assert_ne!(
                    rules.simulation_config_hash(),
                    read("[SELF_TEST]\nAttachEffect.Duration=5\n").simulation_config_hash()
                );
            } else {
                assert!(kind.self_attach_effect().is_none());
                assert!(kind.cloak_allowed());
            }
        }
    }

    #[test]
    fn attach_effect_production_layers_retain_registry_references_and_feature_gate() {
        for ares_way in [false, true] {
            let _ares = crate::rules::ares_switch::read_ares_way(ares_way);

            let root = IniFile::from_str(
                "[Warheads]\n0=ATTACH_WH\n1=DEFAULT_WH\n\
             [Animations]\n0=AE_VISUAL\n\
             [ATTACH_WH]\nEMP.Duration=7\nAffectsOwner=yes\n\
             AttachEffect.Duration=5\nAttachEffect.Cumulative=yes\n\
             AttachEffect.Animation=ae_visual\nAttachEffect.AnimResetOnReapply=yes\n\
             AttachEffect.TemporalHidesAnim=yes\nAttachEffect.PenetratesIronCurtain=yes\n\
             AttachEffect.ForceDecloak=yes\nAttachEffect.DiscardOnEntry=yes\n\
             AttachEffect.FirepowerMultiplier=2\nAttachEffect.ArmorMultiplier=0.5\n\
             AttachEffect.ROFMultiplier=3\nAttachEffect.SpeedMultiplier=4\n\
             AttachEffect.Cloakable=yes\nAttachEffect.Delay=9\nAttachEffect.InitialDelay=11\n\
             [DEFAULT_WH]\nCellSpread=0\n",
            );
            let scenario = "[ATTACH_WH]\nAttachEffect.Duration=junk\n\
                        AttachEffect.Animation=UNREGISTERED\nAttachEffect.SpeedMultiplier=\n";
            let read = |source: IniFile, scenario: &str| {
                let mut layers = RulesLayerStack::new(source);
                layers.push(RulesLayerKind::Scenario, IniFile::from_str(scenario));
                RuleSet::from_processed_rules(&layers.process().unwrap()).unwrap()
            };
            let rules = read(root.clone(), scenario);
            let changed = read(root.clone(), "[ATTACH_WH]\nAttachEffect.Duration=6\n");
            let cleared = read(root, "[ATTACH_WH]\nAttachEffect.Animation=<none>\n");
            if ares_way {
                let wh = rules.warhead("ATTACH_WH").unwrap().ares_rules().unwrap();
                assert_eq!(wh.duration(), 7, "existing EMP state remains independent");
                assert!(wh.can_affect_house(true, true, true, false));
                let ae = wh.attach_effect();
                assert_eq!(ae.duration, 5);
                assert!(ae.cumulative);
                assert_eq!(ae.animation(), Some("AE_VISUAL"));
                assert!(ae.anim_reset_on_reapply);
                assert!(ae.temporal_hides_anim);
                assert!(ae.penetrates_iron_curtain);
                assert!(ae.force_decloak);
                assert!(ae.discard_on_entry);
                assert_eq!(ae.firepower, NativeF64Bits::from_bits(2.0_f64.to_bits()));
                assert_eq!(ae.armor, NativeF64Bits::from_bits(0.5_f64.to_bits()));
                assert_eq!(ae.rof, NativeF64Bits::from_bits(3.0_f64.to_bits()));
                assert_eq!(ae.speed, NativeF64Bits::from_bits(4.0_f64.to_bits()));
                assert!(ae.cloakable);
                assert_eq!((ae.delay, ae.initial_delay), (9, 11));
                assert!(!ae.visual_combat_path());
                assert_eq!(
                    rules
                        .warhead("DEFAULT_WH")
                        .unwrap()
                        .ares_rules()
                        .unwrap()
                        .attach_effect(),
                    &AttachEffectRules::default(),
                    "constructor defaults do not come from retail tuning"
                );
                assert_eq!(
                    cleared
                        .warhead("ATTACH_WH")
                        .unwrap()
                        .ares_rules()
                        .unwrap()
                        .attach_effect()
                        .animation(),
                    None,
                    "successful native none clears the retained reference"
                );
                assert_ne!(
                    rules.simulation_config_hash(),
                    changed.simulation_config_hash()
                );
                assert_ne!(
                    rules.simulation_config_hash(),
                    cleared.simulation_config_hash()
                );
            } else {
                for candidate in [&rules, &changed, &cleared] {
                    assert!(
                        candidate
                            .warhead("ATTACH_WH")
                            .unwrap()
                            .ares_rules()
                            .is_none()
                    );
                }

                assert_ne!(rules.source_ini_hash(), changed.source_ini_hash());
                assert_ne!(rules.source_ini_hash(), cleared.source_ini_hash());
                assert_ne!(
                    rules.simulation_config_hash(),
                    changed.simulation_config_hash()
                );
                assert_ne!(
                    rules.simulation_config_hash(),
                    cleared.simulation_config_hash()
                );
            }
        }
    }

    #[test]
    fn combat_keys_use_the_ares_readers_and_constructor_defaults() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        use crate::rules::object_type::ObjectCategory;
        let root = IniFile::from_str(
            "[Warheads]\n0=CULL\n1=PLAIN\n[InfantryTypes]\n0=GI\n[VehicleTypes]\n0=MTNK\n\
             [General]\nDamageAirConsiderBridges=yes\n[AudioVisual]\nIronCurtainFlash=no\n\
             [CULL]\nCulling.BelowHealth=40\nCulling.EliteBelowHealth=-2\nCulling.VeteranChance=30\n\
             RelativeDamage=yes\nRelativeDamage.Vehicles=-50\nRelativeDamage.Terrain=7\n\
             Damage.Deployed=50%\nMalicious=no\nPreventScatter=yes\nBridgeAbsoluteDestroyer=yes\n\
             CellSpread.MaxAffect=1\nDamageAirThreshold=300\nUnitLost.Suppress=yes\n\
             DeathWeapon.SuppressInfantry=yes\nDeathWeapon.Suppress=MTNK,NOPE\n\
             Flash.Duration=12\nAllowZeroDamage=yes\nIronCurtain.Flash=yes\n\
             DieSound.Override=Boom\nVoiceDie.Override=none\n\
             Temporal.HealthFactor=0.5\nTemporal.WarpAway=none\n\
             [PLAIN]\nCellSpread=0\n",
        );
        let mut layers = RulesLayerStack::new(root);
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str("[CULL]\nBridgeAbsoluteDestroyer=junk\nDamageAirThreshold=\n"),
        );
        let processed = layers.process().unwrap();
        let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
        rules.bind_type_sound_references(
            processed.ini(),
            &crate::rules::sound_ini::SoundRegistry::from_ini(&IniFile::from_str(
                "[SoundList]\n0=Boom\n[Boom]\nSounds=boom\n",
            )),
        );
        let combat = |name: &str| rules.warhead(name).unwrap().ares_combat().unwrap();
        let cull = combat("CULL");
        assert_eq!(cull.culling(0), (40, -1));
        assert_eq!(cull.culling(1), (40, 30));
        assert_eq!(cull.culling(2), (-2, -1));
        assert_eq!(
            cull.relative_damage(Some(RelativeDamageKind::Vehicles), 300, Some(1000)),
            Some(150)
        );
        assert_eq!(
            cull.relative_damage(Some(RelativeDamageKind::Terrain), 300, Some(1000)),
            Some(70)
        );
        assert_eq!(
            cull.deployed_damage(),
            NativeF64Bits::from_bits(0.5_f64.to_bits())
        );
        assert!(!cull.malicious() && cull.prevent_scatter());
        assert!(cull.bridge_absolute_destroyer(false), "junk retains yes");
        assert_eq!(
            (cull.cell_spread_max_affect(), cull.damage_air_threshold()),
            (1, 300)
        );
        assert!(cull.unit_lost_suppress() && cull.allow_zero_damage());
        assert!(cull.suppresses_death_weapon(ObjectCategory::Infantry, "GI"));
        assert!(cull.suppresses_death_weapon(ObjectCategory::Vehicle, "MTNK"));
        assert!(!cull.suppresses_death_weapon(ObjectCategory::Aircraft, "NOPE"));
        assert_eq!(cull.flash_duration(), 12);
        assert_eq!(cull.iron_curtain_flash(), Some(true));
        assert_eq!(cull.die_sound_override(), Some(Some("Boom")));
        assert_eq!(cull.voice_die_override(), Some(None));
        assert_eq!(
            cull.temporal_health_factor(),
            NativeF64Bits::from_bits(0.5_f64.to_bits())
        );
        assert_eq!(cull.temporal_warp_away("WARPAWAY"), None);
        assert_eq!(
            combat("PLAIN").temporal_warp_away("WARPAWAY"),
            Some("WARPAWAY")
        );
        let plain = combat("PLAIN");
        assert_eq!(plain, &WarheadCombatRules::default());
        assert_eq!((plain.culling(0), plain.culling(2)), ((0, -1), (-1, -1)));
        assert!(plain.malicious() && plain.bridge_absolute_destroyer(true));
        assert_eq!(plain.relative_damage(None, 1, Some(1)), None);
        assert_eq!(plain.die_sound_override(), None);
        assert!(rules.ares_warhead_globals().damage_air_consider_bridges());
        assert!(!rules.ares_warhead_globals().iron_curtain_flash());
    }

    #[test]
    fn inf_death_anim_joins_the_anim_class_construction_roots() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let root = IniFile::from_str(
            "[Warheads]\n0=DEATH_WH\n\
             [Animations]\n0=DEATHANIM\n\
             [DEATH_WH]\nCellSpread=1\nInfDeathAnim=DEATHANIM\n",
        );
        let rules =
            RuleSet::from_processed_rules(&RulesLayerStack::new(root).process().unwrap()).unwrap();
        assert_eq!(
            rules
                .warhead("DEATH_WH")
                .and_then(|warhead| warhead.ares_combat())
                .and_then(|combat| combat.inf_death_anim()),
            Some("DEATHANIM")
        );
        assert!(
            crate::rules::effect_asset_catalog::anim_class_roots(&rules)
                .contains(&"DEATHANIM".to_string()),
            "InfDeathAnim must bind its SHP frames or the death anim never builds"
        );
    }
}

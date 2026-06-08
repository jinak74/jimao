use crate::rules::ares_armor::AresWarheadVerses;
use crate::rules::armor::{ArmorId, ArmorInteraction};
use crate::rules::ini_parser::IniSection;
use crate::rules::ini_value::{PERCENT_SCALE, crt_atoi, parse_leading_f64};
use crate::util::native_x87::X87Chop53;

#[derive(Debug, Clone)]
pub struct WarheadType {

    pub id: String,

    pub particle_system: Option<String>,

    pub verses_f64: [f64; 11],

    ares_verses: Option<AresWarheadVerses>,
    ares: Option<crate::rules::ares_warhead::AresWarheadRules>,

    pub cell_spread_f64: f64,

    pub cell_inset_f32: f32,

    pub percent_at_max_f64: f64,

    pub causes_delay_kill: bool,

    pub delay_kill_frames: i32,

    pub delay_kill_at_max_f64: f64,

    pub wall: bool,

    pub wood: bool,

    pub sparky: bool,

    pub fire: bool,

    pub penetrates_bunker: bool,

    pub affects_allies: bool,

    pub affects_owner: Option<bool>,

    pub affects_enemies: bool,

    pub affects_neutral: bool,

    pub psychic_damage: bool,

    pub anim_list: Vec<String>,

    pub inf_death: i32,

    pub deform_f64: f64,

    pub deform_threshold: i32,

    pub deform_depth: i32,

    pub deform_radius: i32,

    pub bullets: bool,

    pub veinhole: bool,

    pub shake_x_lo: i32,
    pub shake_x_hi: i32,
    pub shake_y_lo: i32,
    pub shake_y_hi: i32,

    pub conventional: bool,

    pub rocker: bool,

    pub direct_rocker: bool,

    pub tiberium: bool,

    pub bright: bool,

    pub cl_disable_red: bool,
    pub cl_disable_green: bool,
    pub cl_disable_blue: bool,

    pub combat_light_size_f64: f64,

    pub prone_damage_f64: f64,

    pub wall_absolute_destroyer: bool,

    pub temporal: bool,

    pub is_locomotor: bool,

    pub locomotor: crate::rules::locomotor_type::LocomotorKind,

    pub parasite: bool,

    pub psychedelic: bool,

    pub ivan_bomb: bool,

    pub mind_control: bool,

    pub poison: bool,

    pub airstrike: bool,

    #[cfg(feature = "phobos")]
    pub airstrike_targets: crate::rules::airstrike_targets::AirstrikeTargets,

    pub radiation: bool,

    pub culling: bool,

    pub paralyzes: i32,

    pub sonic: bool,

    pub makes_disguise: bool,

    pub electric_assault: bool,

    pub bomb_disarm: bool,

    pub nuke_maker: bool,

    pub em_effect: bool,

    pub limpet_factor: i32,

    pub web: Option<WarheadWeb>,

    pub debris_types: Vec<String>,

    resolved_debris: crate::rules::ruleset::ResolvedDebris,

    pub debris_maximums: Vec<i32>,

    pub min_debris: i32,

    pub max_debris: i32,

    #[cfg(feature = "phobos")]
    allow_damage_on_self: Option<bool>,

    #[cfg(feature = "phobos")]
    decloak_damaged_targets: Option<bool>,

    #[cfg(feature = "phobos")]
    pub shield: crate::rules::phobos_shields::ShieldWarheadRules,

    #[cfg(feature = "phobos")]
    pub crit: crate::rules::phobos_crit::CritRules,

    #[cfg(feature = "phobos")]
    pub jumpjet_override: crate::rules::jumpjet_params::JumpjetOverride,

    #[cfg(feature = "phobos")]
    pub mind_control_anim: Option<String>,

    #[cfg(feature = "phobos")]
    pub attach_effect: WarheadAttachEffectRules,

    #[cfg(feature = "phobos")]
    pub affects_ground: bool,
    #[cfg(feature = "phobos")]
    pub affects_air: bool,

    #[cfg(feature = "phobos")]
    pub effects_require_verses: bool,

    #[cfg(feature = "phobos")]
    pub apply_per_target_effects_on_detonate: Option<bool>,

    #[cfg(feature = "phobos")]
    pub phobos_anim: crate::rules::phobos_warhead_anim::PhobosWarheadAnimRules,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct WarheadWeb {

    pub webby: bool,

    pub duration: i32,

    pub duration_variation: i32,

    pub radius: i32,
}

impl WarheadWeb {

    pub const CONSTRUCTED: Self = Self {
        webby: false,
        duration: 300,
        duration_variation: 25,
        radius: 2,
    };

    pub(crate) fn read_pass(current: Option<Self>, section: &IniSection) -> Option<Self> {
        let mut web = current.unwrap_or(Self::CONSTRUCTED);
        web.webby = section.read_bool("Webby", web.webby);
        if web.webby {
            web.duration = section.read_int("WebDuration", web.duration);
            web.duration_variation =
                section.read_int("WebDurationVariation", web.duration_variation);
            web.radius = section.read_int("WebRadius", web.radius);
        }
        (web != Self::CONSTRUCTED).then_some(web)
    }
}

impl WarheadType {

    pub fn webby(&self) -> Option<&WarheadWeb> {
        self.web.as_ref().filter(|web| web.webby)
    }
}

#[cfg(feature = "phobos")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WarheadAttachEffectRules {

    pub attach_types: Vec<String>,

    pub duration_overrides: Vec<i32>,

    pub cumulative_source_max_count: i32,
    pub cumulative_refresh_all: bool,
    pub cumulative_refresh_all_on_attach: bool,
    pub cumulative_refresh_same_source_only: bool,

    pub replace_longer_duration: Option<bool>,

    pub remove_types: Vec<String>,

    pub remove_groups: Vec<String>,

    pub cumulative_remove_min_counts: Vec<i32>,

    pub cumulative_remove_max_counts: Vec<i32>,

    pub suppress_reflect_damage: bool,
    pub suppress_reflect_damage_types: Vec<String>,
    pub suppress_reflect_damage_groups: Vec<String>,
}

#[cfg(feature = "phobos")]
impl Default for WarheadAttachEffectRules {

    fn default() -> Self {
        Self {
            attach_types: Vec::new(),
            duration_overrides: Vec::new(),
            cumulative_source_max_count: -1,
            cumulative_refresh_all: false,
            cumulative_refresh_all_on_attach: false,
            cumulative_refresh_same_source_only: true,
            replace_longer_duration: None,
            remove_types: Vec::new(),
            remove_groups: Vec::new(),
            cumulative_remove_min_counts: Vec::new(),
            cumulative_remove_max_counts: Vec::new(),
            suppress_reflect_damage: false,
            suppress_reflect_damage_types: Vec::new(),
            suppress_reflect_damage_groups: Vec::new(),
        }
    }
}

#[cfg(feature = "phobos")]
impl WarheadAttachEffectRules {
    fn from_section(section: &IniSection) -> Self {
        let list = |key: &str| {
            section
                .read_list(key, 0x800)
                .map(|tokens| tokens.into_iter().map(str::to_string).collect())
                .unwrap_or_default()
        };
        Self {
            attach_types: list("AttachEffect.AttachTypes"),
            duration_overrides: section
                .read_int_list("AttachEffect.DurationOverrides")
                .unwrap_or_default(),
            cumulative_source_max_count: section
                .read_int("AttachEffect.CumulativeSourceMaxCount", -1),
            cumulative_refresh_all: section.read_bool("AttachEffect.CumulativeRefreshAll", false),
            cumulative_refresh_all_on_attach: section
                .read_bool("AttachEffect.CumulativeRefreshAll.OnAttach", false),
            cumulative_refresh_same_source_only: section
                .read_bool("AttachEffect.CumulativeRefreshSameSourceOnly", true),
            replace_longer_duration: section
                .read_phobos_nullable_bool("AttachEffect.ReplaceLongerDuration", None),
            remove_types: list("AttachEffect.RemoveTypes"),
            remove_groups: list("AttachEffect.RemoveGroups"),
            cumulative_remove_min_counts: section
                .read_int_list("AttachEffect.CumulativeRemoveMinCounts")
                .unwrap_or_default(),
            cumulative_remove_max_counts: section
                .read_int_list("AttachEffect.CumulativeRemoveMaxCounts")
                .unwrap_or_default(),
            suppress_reflect_damage: section.read_bool("SuppressReflectDamage", false),
            suppress_reflect_damage_types: list("SuppressReflectDamage.Types"),
            suppress_reflect_damage_groups: list("SuppressReflectDamage.Groups"),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.attach_types.is_empty()
            && self.remove_types.is_empty()
            && self.remove_groups.is_empty()
    }
}

impl WarheadType {

    pub(crate) fn resolved_debris(&self) -> &crate::rules::ruleset::ResolvedDebris {
        &self.resolved_debris
    }

    pub(crate) fn project_resolved_debris(
        &mut self,
        debris: crate::rules::ruleset::ResolvedDebris,
    ) {
        self.resolved_debris = debris;
    }

    pub(crate) fn ares_rules(&self) -> Option<&crate::rules::ares_warhead::AresWarheadRules> {
        self.ares.as_ref()
    }
    pub(crate) fn ares_rules_mut(
        &mut self,
    ) -> Option<&mut crate::rules::ares_warhead::AresWarheadRules> {
        self.ares.as_mut()
    }

    pub(crate) fn ares_combat(&self) -> Option<&crate::rules::ares_warhead::WarheadCombatRules> {
        self.ares.as_ref().map(|ares| ares.combat())
    }
    pub(crate) fn bind_ares_rules(
        &mut self,
        rules: Option<&crate::rules::ares_warhead::AresWarheadRules>,
    ) {
        self.ares = rules.cloned();
    }

    pub(crate) const DEFAULT_INF_DEATH: i32 = 0;

    pub fn interaction(&self, armor: ArmorId) -> ArmorInteraction {
        match &self.ares_verses {
            Some(verses) => verses.interaction(armor),
            None => ArmorInteraction::retail(crate::util::native_x87::NativeF64Bits::from_bits(
                self.verses_f64[armor.index()].to_bits(),
            )),
        }
    }

    pub fn uses_medium_wood_target_mask(&self) -> bool {
        self.ares_verses.is_none() && self.verses_f64[4] == 0.0 && self.verses_f64[6] == 0.0
    }

    pub(crate) fn install_ares_verses(&mut self, state: Option<&AresWarheadVerses>) {
        self.ares_verses = state.cloned();
    }

    pub(crate) fn ares_verses_hash_state(&self) -> Option<&AresWarheadVerses> {
        self.ares_verses.as_ref()
    }

    #[cfg(feature = "phobos")]
    pub fn allow_damage_on_self(&self) -> Option<bool> {
        self.allow_damage_on_self
    }

    #[cfg(feature = "phobos")]
    pub fn decloak_damaged_targets(&self) -> Option<bool> {
        self.decloak_damaged_targets
    }

    pub fn from_ini_section(id: &str, section: &IniSection) -> Self {
        let verses_f64 = read_verses(section, [1.0; 11]);

        let cell_spread_f64 = f64::from(section.read_float("CellSpread", 0.0));
        let cell_inset_f32 = section.read_float("CellInset", 0.0);
        let percent_at_max_native = section.read_float("PercentAtMax", 1.0);
        let percent_at_max_f64 = f64::from(percent_at_max_native);
        let delay_kill_at_max_f64 = f64::from(section.read_float("DelayKillAtMax", 1.0));

        let debris_maximums = if crate::rules::ares_switch::ares_way() {
            crate::rules::ares_switch::not_ares_read(|| {
                section.read_ares_int_list("DebrisMaximums")
            })
        } else {
            section.read_int_list("DebrisMaximums")
        };
        let debris_maximums: Vec<i32> = debris_maximums.unwrap_or_default();

        let max_debris = section
            .read_int("MaxDebris", 0)
            .min(crate::rules::object_type::DEBRIS_LIMIT);
        let min_debris = section
            .read_int("MinDebris", 0)
            .clamp(0, crate::rules::object_type::DEBRIS_LIMIT);
        let max_debris = max_debris.max(min_debris);

        Self {
            id: id.to_string(),
            particle_system: None,
            verses_f64,
            ares_verses: crate::rules::ares_switch::ares_way().then(AresWarheadVerses::default),
            ares: None,
            cell_spread_f64,
            cell_inset_f32,
            percent_at_max_f64,
            causes_delay_kill: section.read_bool("CausesDelayKill", false),
            delay_kill_frames: section.read_int("DelayKillFrames", 5),
            delay_kill_at_max_f64,
            wall: section.read_bool("Wall", false),
            wood: section.read_bool("Wood", false),
            sparky: false,
            fire: section.read_bool("Fire", false),
            penetrates_bunker: section.read_bool("PenetratesBunker", false),
            affects_allies: section.read_bool("AffectsAllies", true),
            affects_owner: section
                .is_present("AffectsOwner")
                .then(|| section.read_bool("AffectsOwner", false)),
            affects_enemies: section.read_bool("AffectsEnemies", true),
            affects_neutral: section.read_bool("AffectsNeutral", true),
            psychic_damage: section.read_bool("PsychicDamage", false),

            anim_list: Vec::new(),
            inf_death: section.read_int("InfDeath", Self::DEFAULT_INF_DEATH),
            deform_f64: section.read_double("Deform", 0.0),
            deform_threshold: section.read_int("DeformThreshhold", 0),
            deform_depth: section.read_int("DeformDepth", 1),
            deform_radius: section.read_int("DeformRadius", 0),
            bullets: section.read_bool("Bullets", false),
            veinhole: section.read_bool("Veinhole", false),

            shake_x_lo: section.read_int("ShakeXlo", 0),
            shake_x_hi: section.read_int("ShakeXhi", 0),
            shake_y_lo: section.read_int("ShakeYlo", 0),
            shake_y_hi: section.read_int("ShakeYhi", 0),

            conventional: false,
            rocker: section.read_bool("Rocker", false),
            direct_rocker: section.read_bool("DirectRocker", false),
            tiberium: section.read_bool("Tiberium", false),
            bright: section.read_bool("Bright", false),
            cl_disable_red: section.read_bool("CLDisableRed", false),
            cl_disable_green: section.read_bool("CLDisableGreen", false),
            cl_disable_blue: section.read_bool("CLDisableBlue", false),
            combat_light_size_f64: section.read_double("CombatLightSize", 0.0),
            prone_damage_f64: section.read_double("ProneDamage", 1.0),
            wall_absolute_destroyer: section.read_bool("WallAbsoluteDestroyer", false),
            temporal: section.read_bool("Temporal", false),
            is_locomotor: section.read_bool("IsLocomotor", false),
            locomotor: crate::rules::locomotor_type::resolve_installed_kind(
                section.read_name("Locomotor", 0x80),
            ),
            parasite: section.read_bool("Parasite", false),
            psychedelic: section.read_bool("Psychedelic", false),
            ivan_bomb: section.read_bool("IvanBomb", false),
            mind_control: section.read_bool("MindControl", false),
            poison: section.read_bool("Poison", false),
            airstrike: section.read_bool("Airstrike", false),
            #[cfg(feature = "phobos")]
            airstrike_targets: {
                let raw = section.read_string("AirstrikeTargets", "", 0x100);
                crate::rules::airstrike_targets::AirstrikeTargets::parse(&raw)
                    .unwrap_or(crate::rules::airstrike_targets::AirstrikeTargets::DEFAULT)
            },
            radiation: section.read_bool("Radiation", false),
            culling: section.read_bool("Culling", false),
            paralyzes: section.read_int("Paralyzes", 0),
            sonic: section.read_bool("Sonic", false),
            makes_disguise: section.read_bool("MakesDisguise", false),
            electric_assault: section.read_bool("ElectricAssault", false),
            bomb_disarm: section.read_bool("BombDisarm", false),
            nuke_maker: section.read_bool("NukeMaker", false),
            em_effect: false,
            limpet_factor: X87Chop53::ftol_f64_low_masked(section.read_double("LimpetFactor", 0.0)),
            web: None,

            debris_types: Vec::new(),
            resolved_debris: Default::default(),
            debris_maximums,
            min_debris,
            max_debris,
            #[cfg(feature = "phobos")]
            allow_damage_on_self: section.read_phobos_nullable_bool("AllowDamageOnSelf", None),
            #[cfg(feature = "phobos")]
            decloak_damaged_targets: section
                .read_phobos_nullable_bool("DecloakDamagedTargets", None),
            #[cfg(feature = "phobos")]
            shield: crate::rules::phobos_shields::ShieldWarheadRules::from_section(section),
            #[cfg(feature = "phobos")]
            crit: crate::rules::phobos_crit::CritRules::from_section(section),
            #[cfg(feature = "phobos")]
            attach_effect: WarheadAttachEffectRules::from_section(section),
            #[cfg(feature = "phobos")]
            affects_ground: section.read_bool("AffectsGround", true),
            #[cfg(feature = "phobos")]
            affects_air: section.read_bool("AffectsAir", true),
            #[cfg(feature = "phobos")]
            effects_require_verses: section.read_bool("EffectsRequireVerses", true),
            #[cfg(feature = "phobos")]
            apply_per_target_effects_on_detonate: section
                .read_phobos_nullable_bool("ApplyPerTargetEffectsOnDetonate", None),
            #[cfg(feature = "phobos")]
            phobos_anim: crate::rules::phobos_warhead_anim::PhobosWarheadAnimRules::from_section(
                section,
            ),
            #[cfg(feature = "phobos")]
            jumpjet_override: crate::rules::jumpjet_params::JumpjetOverride::from_section(section),
            #[cfg(feature = "phobos")]

            mind_control_anim: section.read_phobos_nullable_with("MindControl.Anim", None, |raw| {
                Some(raw.to_owned())
            }),
        }
    }
}

pub(crate) fn read_verses(section: &IniSection, current: [f64; 11]) -> [f64; 11] {
    if !section.is_present("Verses") {
        return [1.0; 11];
    }
    section
        .read_list("Verses", 0x80)
        .map_or(current, |tokens| verses_from_tokens(&tokens))
}

fn verses_from_tokens(tokens: &[&str]) -> [f64; 11] {
    let mut out = [1.0_f64; 11];
    for (i, token) in tokens.iter().take(11).enumerate() {
        out[i] = verses_value(token);
    }
    out
}

pub(crate) fn verses_value(token: &str) -> f64 {
    if token.contains('%') {
        let scale = X87Chop53::load_f64(PERCENT_SCALE).expect("finite original constant");
        let scaled = X87Chop53::mul(X87Chop53::load_i32(crt_atoi(token)), scale);
        f64::from_bits(
            X87Chop53::store_f64(scaled)
                .expect("signed32 percentage is finite")
                .bits(),
        )
    } else {
        parse_leading_f64(token)
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    #[cfg(feature = "phobos")]
    #[test]
    fn attach_effect_lists_and_reflect_suppressor_read_through_rules() {
        use crate::rules::ruleset::RuleSet;

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=UNIT\n[UNIT]\nPrimary=W\n\
             [Warheads]\n0=PLAIN\n1=HIT\n\
             [W]\nDamage=1\nWarhead=HIT\n\
             [HIT]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             AttachEffect.AttachTypes=AE1,AE2\nAttachEffect.RemoveTypes=AE3\n\
             AttachEffect.RemoveGroups=tag\n\
             AttachEffect.DurationOverrides=40,60\n\
             AttachEffect.CumulativeSourceMaxCount=2\n\
             AttachEffect.CumulativeRefreshAll=yes\n\
             AttachEffect.CumulativeRefreshAll.OnAttach=yes\n\
             AttachEffect.CumulativeRefreshSameSourceOnly=no\n\
             AttachEffect.ReplaceLongerDuration=yes\n\
             AttachEffect.CumulativeRemoveMinCounts=2\n\
             AttachEffect.CumulativeRemoveMaxCounts=3,4\n\
             SuppressReflectDamage=yes\nSuppressReflectDamage.Types=AE1\n\
             SuppressReflectDamage.Groups=tag\n\
             [AttachEffectTypes]\n0=AE1\n1=AE2\n2=AE3\n\
             [AE1]\nReflectDamage.Warhead=SPIKE\n[AE2]\n[AE3]\n\
             [SPIKE]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        ))
        .expect("rules");
        let warhead = rules.warhead("HIT").expect("warhead");
        assert_eq!(warhead.attach_effect.attach_types, vec!["AE1", "AE2"]);
        assert_eq!(warhead.attach_effect.duration_overrides, vec![40, 60]);
        assert_eq!(warhead.attach_effect.cumulative_source_max_count, 2);
        assert!(warhead.attach_effect.cumulative_refresh_all);
        assert!(warhead.attach_effect.cumulative_refresh_all_on_attach);
        assert!(!warhead.attach_effect.cumulative_refresh_same_source_only);
        assert_eq!(warhead.attach_effect.replace_longer_duration, Some(true));
        assert_eq!(warhead.attach_effect.remove_types, vec!["AE3"]);
        assert_eq!(warhead.attach_effect.remove_groups, vec!["tag"]);
        assert_eq!(warhead.attach_effect.cumulative_remove_min_counts, vec![2]);
        assert_eq!(
            warhead.attach_effect.cumulative_remove_max_counts,
            vec![3, 4]
        );
        assert!(warhead.attach_effect.suppress_reflect_damage);
        assert_eq!(
            warhead.attach_effect.suppress_reflect_damage_types,
            vec!["AE1"]
        );
        assert_eq!(
            warhead.attach_effect.suppress_reflect_damage_groups,
            vec!["tag"]
        );
        assert!(!warhead.attach_effect.is_empty());

        let plain = rules.warhead("PLAIN").expect("plain warhead");
        assert!(plain.attach_effect.is_empty());

        assert_eq!(plain.attach_effect.cumulative_source_max_count, -1);
        assert!(!plain.attach_effect.cumulative_refresh_all);
        assert!(!plain.attach_effect.cumulative_refresh_all_on_attach);
        assert!(plain.attach_effect.cumulative_refresh_same_source_only);
        assert_eq!(plain.attach_effect.replace_longer_duration, None);
        assert!(plain.attach_effect.duration_overrides.is_empty());
        assert!(!plain.attach_effect.suppress_reflect_damage);
        assert!(plain.attach_effect.suppress_reflect_damage_types.is_empty());
        assert!(
            rules.warhead("SPIKE").is_some(),
            "the AttachEffect catalog keeps the warhead it alone names"
        );
    }

    #[test]
    fn test_parse_warhead() {
        let ini: IniFile = IniFile::from_str(
            "[AP]\nCellSpread=0.5\nPercentAtMax=0.25\nWall=yes\n\
             Verses=100%,100%,90%,75%,75%,75%,60%,30%,20%,0%,0%\n",
        );
        let section: &IniSection = ini.section("AP").unwrap();
        let wh: WarheadType = WarheadType::from_ini_section("AP", section);

        assert_eq!(wh.id, "AP");
        assert_eq!(wh.cell_spread_f64, 0.5);
        assert_eq!(wh.percent_at_max_f64, f64::from(0.25f32));
        assert!(wh.wall);
        assert!((wh.verses_f64[0] - 1.00).abs() < 1e-9);
        assert!((wh.verses_f64[2] - 0.90).abs() < 1e-9);
        assert!((wh.verses_f64[6] - 0.60).abs() < 1e-9);
        assert!((wh.verses_f64[10] - 0.0).abs() < 1e-9);
    }

    #[test]
    fn fractional_verses_preserved() {

        let pct = verses_from_tokens(&["50.5%", "1.5%", "0.5%"]);
        let bare = verses_from_tokens(&["0.505", "0.015", "0.005"]);
        assert!((pct[0] - 0.5).abs() < 1e-9);
        assert!((pct[1] - 0.01).abs() < 1e-9);
        assert!((pct[2] - 0.0).abs() < 1e-9);
        assert!((bare[0] - 0.505).abs() < 1e-9);
        assert!((bare[2] - 0.005).abs() < 1e-9);

        assert!((pct[3] - 1.0).abs() < 1e-9);
    }

    #[test]
    fn test_warhead_defaults() {
        let ini: IniFile = IniFile::from_str("[Empty]\nFixtureOnly=1\n");
        let section: &IniSection = ini.section("Empty").unwrap();
        let wh: WarheadType = WarheadType::from_ini_section("Empty", section);

        assert_eq!(wh.verses_f64, [1.0; 11]);
        assert_eq!(wh.cell_spread_f64, 0.0);
        assert_eq!(wh.percent_at_max_f64, 1.0);
        assert!(!wh.causes_delay_kill);
        assert_eq!(wh.delay_kill_frames, 5);
        assert_eq!(wh.delay_kill_at_max_f64, 1.0);
        assert_eq!(wh.prone_damage_f64, 1.0);
        assert!(!wh.wall);
    }

    #[test]
    fn inf_death_reads_unclamped_over_the_constructor_zero() {
        let ini = IniFile::from_str(
            "[Unset]\nFixtureOnly=1\n[Brute]\nInfDeath=10\n[High]\nInfDeath=11\n\
             [Negative]\nInfDeath=-2\n",
        );
        let read = |id| WarheadType::from_ini_section(id, ini.section(id).unwrap()).inf_death;
        assert_eq!(read("Unset"), 0);
        assert_eq!(read("Brute"), 10);
        assert_eq!(read("High"), 11);
        assert_eq!(read("Negative"), -2);
    }

    #[test]
    fn postmortem_fields_preserve_signed_and_f32_inputs() {
        let ini = IniFile::from_str(
            "[OilExplosionWH]\nCellSpread=4\nCausesDelayKill=yes\n\
             DelayKillFrames=-7\nDelayKillAtMax=7.1\n",
        );
        let wh =
            WarheadType::from_ini_section("OilExplosionWH", ini.section("OilExplosionWH").unwrap());
        assert!(wh.causes_delay_kill);
        assert_eq!(wh.delay_kill_frames, -7);
        assert_eq!(
            wh.delay_kill_at_max_f64.to_bits(),
            f64::from(7.1_f32).to_bits()
        );
    }

    #[test]
    fn test_prone_damage_parses_as_multiplier() {
        let ini: IniFile = IniFile::from_str(
            "[AP]\nProneDamage=50%\n[Gas]\nProneDamage=300%\n[Raw]\nProneDamage=1.25\n",
        );

        let ap = WarheadType::from_ini_section("AP", ini.section("AP").unwrap());
        let gas = WarheadType::from_ini_section("Gas", ini.section("Gas").unwrap());
        let raw = WarheadType::from_ini_section("Raw", ini.section("Raw").unwrap());

        assert_eq!(ap.prone_damage_f64, 0.5);
        assert_eq!(gas.prone_damage_f64, 3.0);
        assert_eq!(raw.prone_damage_f64, 1.25);
    }

    #[test]
    fn gsi_05_14_warhead_reads_debristypes_not_debris() {

        let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(

            "[VoxelAnims]\n0=TIRE\n[Warheads]\n0=W\n[W]\nDebris=CRYSTAL1\nDebrisTypes=TIRE\n",
        ))
        .unwrap();
        assert_eq!(rules.warhead("W").unwrap().debris_types, ["TIRE"]);
    }

    #[test]
    fn gsi_05_14_mindebris_clamps_to_zero_then_raises_maxdebris() {

        let ini = IniFile::from_str(
            "[Neg]
MinDebris=-4
MaxDebris=2
[Inverted]
MinDebris=7
MaxDebris=2
",
        );
        let neg = WarheadType::from_ini_section("Neg", ini.section("Neg").unwrap());
        assert_eq!((neg.min_debris, neg.max_debris), (0, 2));
        let inv = WarheadType::from_ini_section("Inverted", ini.section("Inverted").unwrap());
        assert_eq!((inv.min_debris, inv.max_debris), (7, 7));
    }

    #[cfg(feature = "phobos")]
    #[test]
    fn allow_damage_on_self_falls_back_to_general() {
        let read = |text: &str, warhead: &str| {
            let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(text)).unwrap();
            rules.allow_damage_on_self_for(rules.warhead(warhead).unwrap())
        };
        let with_global = "[General]\nAllowDamageOnSelf=yes\n\
             [Warheads]\n0=Unset\n1=Off\n2=On\n\
             [Unset]\nFixtureOnly=1\n[Off]\nAllowDamageOnSelf=no\n[On]\nAllowDamageOnSelf=yes\n";
        assert!(
            read(with_global, "Unset"),
            "global yes reaches an unset warhead"
        );
        assert!(
            !read(with_global, "Off"),
            "per-warhead no overrides global yes"
        );
        assert!(read(with_global, "On"), "per-warhead yes overrides global");

        let no_global =
            "[Warheads]\n0=Unset\n1=On\n[Unset]\nFixtureOnly=1\n[On]\nAllowDamageOnSelf=yes\n";
        assert!(!read(no_global, "Unset"), "absent global defaults to no");
        assert!(read(no_global, "On"));
    }

    #[cfg(feature = "phobos")]
    #[test]
    fn decloak_damaged_targets_falls_back_to_general() {
        let read = |text: &str, warhead: &str| {
            let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(text)).unwrap();
            rules.decloak_damaged_targets_for(rules.warhead(warhead).unwrap())
        };
        let no_global =
            "[Warheads]\n0=Unset\n1=Off\n[Unset]\nFixtureOnly=1\n[Off]\nDecloakDamagedTargets=no\n";
        assert!(read(no_global, "Unset"), "absent global defaults to yes");
        assert!(!read(no_global, "Off"), "per-warhead no overrides");

        let with_global = "[General]\nDecloakDamagedTargets=no\n\
             [Warheads]\n0=Unset\n1=On\n\
             [Unset]\nFixtureOnly=1\n[On]\nDecloakDamagedTargets=yes\n";
        assert!(
            !read(with_global, "Unset"),
            "global no reaches an unset warhead"
        );
        assert!(
            read(with_global, "On"),
            "per-warhead yes overrides global no"
        );
    }

    #[cfg(feature = "phobos")]
    #[test]
    fn mind_control_anim_reads_nullable_name() {
        let ini = IniFile::from_str(
            "[WH]\nMindControl.Anim=ALTANIM\n\
             [RESET]\nKeep=1\nMindControl.Anim=<default>\n\
             [EMPTY]\nKeep=1\n",
        );
        let warhead = WarheadType::from_ini_section("WH", ini.section("WH").unwrap());
        assert_eq!(warhead.mind_control_anim.as_deref(), Some("ALTANIM"));
        assert_eq!(
            WarheadType::from_ini_section("RESET", ini.section("RESET").unwrap()).mind_control_anim,
            None
        );
        assert_eq!(
            WarheadType::from_ini_section("EMPTY", ini.section("EMPTY").unwrap()).mind_control_anim,
            None
        );
    }
}

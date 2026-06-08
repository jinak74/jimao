use crate::rules::ini_parser::IniSection;
use crate::rules::phobos_shields::AffectedHouse;

#[derive(Debug, Clone)]
pub struct WeaponType {

    pub id: String,

    pub damage: i32,

    pub range_leptons: i32,

    pub rof: i32,

    pub speed: i32,

    pub projectile: Option<String>,

    pub warhead: Option<String>,

    parts: crate::rules::ruleset::WeaponParts,

    pub report: Vec<String>,

    pub down_report: Vec<String>,

    pub burst: i32,

    ares_ammo_cost: i32,

    pub ares_visuals: crate::rules::ares_weapon::AresWeaponVisuals,

    pub ares_ivan_bomb: crate::rules::ares_weapon::AresIvanBomb,

    pub ares_apply_damage: Option<bool>,

    pub ares_abductor: crate::rules::ares_weapon::AresAbductor,

    pub ares_cursors: crate::rules::ares_mouse_cursor::WeaponCursors,

    pub ares_projectile_range: i32,

    pub reveal_on_fire: bool,

    pub terrain_fire: bool,

    pub disguise_fire_only: bool,

    pub sabotage_cursor: bool,

    pub mig_attack_cursor: bool,

    pub ambient_damage: i32,

    pub disguise_fake_blink_time: i32,

    pub minimum_range_leptons: i32,

    pub laser_duration: i32,

    pub rad_level: i32,

    pub rad_type: Option<String>,

    pub assault_anim: Option<String>,

    pub occupant_anim: Option<String>,

    pub open_topped_anim: Option<String>,

    pub attached_particle_system: Option<String>,

    pub anim: Vec<String>,

    pub laser_inner_color: [u8; 3],

    pub laser_outer_color: [u8; 3],

    pub laser_outer_spread: [u8; 3],

    pub use_fire_particles: bool,

    pub use_spark_particles: bool,

    pub omni_fire: bool,

    pub distributed_weapon_fire: bool,

    pub is_railgun: bool,

    pub lobber: bool,

    pub bright: bool,

    pub is_sonic: bool,

    pub spawner: bool,

    pub limbo_launch: bool,

    pub decloak_to_fire: bool,

    pub cell_rangefinding: bool,

    pub fire_once: bool,

    pub never_use: bool,

    pub infinite_mind_control: bool,

    pub fire_while_moving: bool,

    pub drain_weapon: bool,

    pub fire_in_transport: bool,

    pub suicide: bool,

    pub turbo_boost: bool,

    pub supress: bool,

    pub camera: bool,

    pub charges: bool,

    pub is_laser: bool,

    pub disk_laser: bool,

    pub is_line: bool,

    pub is_big_laser: bool,

    pub is_house_color: bool,

    pub ion_sensitive: bool,

    pub area_fire: bool,

    pub is_electric_bolt: bool,

    pub draw_bolt_as_laser: bool,

    pub is_alternate_color: bool,

    pub is_rad_beam: bool,

    pub is_rad_eruption: bool,

    pub is_mag_beam: bool,

    pub attach_effect_required_types: Vec<String>,
    pub attach_effect_disallowed_types: Vec<String>,
    pub attach_effect_required_groups: Vec<String>,
    pub attach_effect_disallowed_groups: Vec<String>,
    pub attach_effect_required_min_counts: Vec<i32>,
    pub attach_effect_required_max_counts: Vec<i32>,
    pub attach_effect_disallowed_min_counts: Vec<i32>,
    pub attach_effect_disallowed_max_counts: Vec<i32>,
    pub attach_effect_check_on_firer: bool,
    pub attach_effect_ignore_from_same_source: bool,

    pub attach_effect_required_any: bool,
    pub attach_effect_disallowed_any: bool,

    pub attach_effect_required_houses: AffectedHouse,
    pub attach_effect_disallowed_houses: AffectedHouse,

    pub attach_effect_same_source_only: bool,

    #[cfg(feature = "phobos")]
    pub rof_random_delay: Option<crate::rules::ini_value::PartialIntPair>,

    #[cfg(feature = "phobos")]
    pub(crate) phobos_can_target_houses: crate::rules::phobos_shields::AffectedHouse,

    #[cfg(feature = "phobos")]
    pub(crate) phobos_weapon_targeting: crate::rules::phobos_airburst::PhobosWeaponTargeting,

    #[cfg(feature = "phobos")]
    pub phobos_laser_is_single_color: bool,

    #[cfg(feature = "phobos")]
    pub phobos_laser_thickness: i32,

    #[cfg(feature = "phobos")]
    pub phobos_beam_is_house_color: bool,

    pub no_money_no_talk: i32,

    pub dont_need_money: bool,
}

impl WeaponType {

    #[inline]
    pub(crate) fn parts(&self) -> crate::rules::ruleset::WeaponParts {
        self.parts
    }

    pub(crate) fn project_parts(&mut self, parts: crate::rules::ruleset::WeaponParts) {
        self.parts = parts;
    }

    pub(crate) fn fire_damage_zeroed(&self) -> bool {
        let stock = self.is_sonic || self.use_fire_particles;
        !self.ares_apply_damage.unwrap_or(!stock)
    }

    pub fn has_attach_effect_gates(&self) -> bool {
        !self.attach_effect_required_types.is_empty()
            || !self.attach_effect_disallowed_types.is_empty()
            || !self.attach_effect_required_groups.is_empty()
            || !self.attach_effect_disallowed_groups.is_empty()
    }

    #[cfg(feature = "phobos")]
    pub(crate) const fn can_target_houses(&self) -> crate::rules::phobos_shields::AffectedHouse {
        self.phobos_can_target_houses
    }

    #[cfg(feature = "phobos")]
    pub(crate) const fn weapon_targeting(
        &self,
    ) -> crate::rules::phobos_airburst::PhobosWeaponTargeting {
        self.phobos_weapon_targeting
    }

    pub(crate) fn ammo_cost(&self) -> i32 {
        self.ares_ammo_cost
    }

    pub fn report_count(&self) -> i32 {
        self.report.len() as i32
    }

    pub fn report_item(&self, index: usize) -> Option<&str> {
        self.report.get(index).map(String::as_str)
    }

    pub fn from_ini_section(id: &str, section: &IniSection) -> Self {

        #[cfg(feature = "phobos")]
        let rad_type = section.read_name("RadType", 0x80).map(str::to_owned);
        #[cfg(not(feature = "phobos"))]
        let rad_type = None;

        #[cfg(feature = "phobos")]
        let (
            attach_effect_required_types,
            attach_effect_disallowed_types,
            attach_effect_required_groups,
            attach_effect_disallowed_groups,
        ) = (
            name_list(section, "AttachEffect.RequiredTypes"),
            name_list(section, "AttachEffect.DisallowedTypes"),
            name_list(section, "AttachEffect.RequiredGroups"),
            name_list(section, "AttachEffect.DisallowedGroups"),
        );
        #[cfg(feature = "phobos")]
        let (
            attach_effect_required_min_counts,
            attach_effect_required_max_counts,
            attach_effect_disallowed_min_counts,
            attach_effect_disallowed_max_counts,
        ) = (
            section
                .read_int_list("AttachEffect.RequiredMinCounts")
                .unwrap_or_default(),
            section
                .read_int_list("AttachEffect.RequiredMaxCounts")
                .unwrap_or_default(),
            section
                .read_int_list("AttachEffect.DisallowedMinCounts")
                .unwrap_or_default(),
            section
                .read_int_list("AttachEffect.DisallowedMaxCounts")
                .unwrap_or_default(),
        );
        #[cfg(feature = "phobos")]
        let attach_effect_check_on_firer = section.read_bool("AttachEffect.CheckOnFirer", false);
        #[cfg(feature = "phobos")]
        let attach_effect_ignore_from_same_source =
            section.read_bool("AttachEffect.IgnoreFromSameSource", false);
        #[cfg(feature = "phobos")]
        let (
            attach_effect_required_any,
            attach_effect_disallowed_any,
            attach_effect_required_houses,
            attach_effect_disallowed_houses,
            attach_effect_same_source_only,
        ) = (
            section.read_bool("AttachEffect.Required.Any", false),
            section.read_bool("AttachEffect.Disallowed.Any", true),
            section.read_string_with(
                "AttachEffect.Required.Houses",
                0x100,
                AffectedHouse::ALL,
                |current, raw| AffectedHouse::parse(raw).unwrap_or(current),
            ),
            section.read_string_with(
                "AttachEffect.Disallowed.Houses",
                0x100,
                AffectedHouse::ALL,
                |current, raw| AffectedHouse::parse(raw).unwrap_or(current),
            ),
            section.read_bool("AttachEffect.SameSourceOnly", false),
        );
        #[cfg(not(feature = "phobos"))]
        let (
            attach_effect_required_any,
            attach_effect_disallowed_any,
            attach_effect_required_houses,
            attach_effect_disallowed_houses,
            attach_effect_same_source_only,
        ) = (false, true, AffectedHouse::ALL, AffectedHouse::ALL, false);
        #[cfg(not(feature = "phobos"))]
        let (
            attach_effect_required_types,
            attach_effect_disallowed_types,
            attach_effect_required_groups,
            attach_effect_disallowed_groups,
            attach_effect_required_min_counts,
            attach_effect_required_max_counts,
            attach_effect_disallowed_min_counts,
            attach_effect_disallowed_max_counts,
            attach_effect_check_on_firer,
            attach_effect_ignore_from_same_source,
        ) = (
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            false,
            false,
        );
        Self {
            id: id.to_string(),
            damage: 0,

            range_leptons: 0,
            rof: section.read_int("ROF", 0),
            speed: 0,
            projectile: None,
            warhead: None,
            parts: Default::default(),
            report: sound_list(section, "Report"),
            down_report: Vec::new(),
            burst: section.read_int("Burst", 1),

            ares_ammo_cost: if crate::rules::ares_switch::ares_way() {
                section.read_ares_int("Ammo", 1)
            } else {
                1
            },
            ares_visuals: crate::rules::ares_weapon::AresWeaponVisuals::read(
                section,
                crate::rules::ares_switch::ares_read(|| section.read_bool("IsMagBeam", false)),
            ),
            ares_ivan_bomb: crate::rules::ares_weapon::AresIvanBomb::read(section),
            ares_apply_damage: if crate::rules::ares_switch::ares_way() {
                section.read_ares_nullable_bool("ApplyDamage", None)
            } else {
                None
            },
            ares_abductor: crate::rules::ares_weapon::AresAbductor::read(section),
            ares_cursors: Default::default(),
            ares_projectile_range: section.read_ares_leptons("ProjectileRange", 100000),

            reveal_on_fire: section.read_bool("RevealOnFire", true),

            terrain_fire: section.read_bool("TerrainFire", false),
            disguise_fire_only: section.read_bool("DisguiseFireOnly", false),
            sabotage_cursor: section.read_bool("SabotageCursor", false),
            mig_attack_cursor: section.read_bool("MigAttackCursor", false),

            ambient_damage: section.read_int("AmbientDamage", 0),

            disguise_fake_blink_time: section.read_int("DisguiseFakeBlinkTime", 0),

            minimum_range_leptons: section.read_range("MinimumRange", 0),

            laser_duration: i32::from(section.read_int("LaserDuration", 10) as i8),
            rad_level: section.read_int("RadLevel", 0),
            rad_type,
            #[cfg(feature = "phobos")]
            phobos_can_target_houses: crate::rules::phobos_shields::read_affected_house(
                section,
                "CanTargetHouses",
                crate::rules::phobos_shields::AffectedHouse::ALL,
            ),
            #[cfg(feature = "phobos")]
            phobos_weapon_targeting: crate::rules::phobos_airburst::read_weapon_targeting(section),

            #[cfg(feature = "phobos")]
            phobos_laser_is_single_color: crate::rules::ares_switch::not_ares_read(|| {
                section.read_ares_bool("IsSingleColor", false)
            }),
            #[cfg(feature = "phobos")]
            phobos_laser_thickness: crate::rules::ares_switch::not_ares_read(|| {
                section.read_ares_int("LaserThickness", 3)
            }),
            #[cfg(feature = "phobos")]
            phobos_beam_is_house_color: crate::rules::ares_switch::not_ares_read(|| {
                section.read_ares_bool("Beam.IsHouseColor", false)
            }),

            assault_anim: None,
            occupant_anim: None,
            open_topped_anim: None,
            attached_particle_system: None,
            anim: Vec::new(),

            laser_inner_color: section.read_color_rgb("LaserInnerColor", [0; 3], None),
            laser_outer_color: section.read_color_rgb("LaserOuterColor", [0; 3], None),
            laser_outer_spread: section.read_color_rgb("LaserOuterSpread", [0; 3], None),

            use_fire_particles: section.read_bool("UseFireParticles", false),
            use_spark_particles: section.read_bool("UseSparkParticles", false),
            omni_fire: section.read_bool("OmniFire", false),
            distributed_weapon_fire: section.read_bool("DistributedWeaponFire", false),
            is_railgun: section.read_bool("IsRailgun", false),
            lobber: section.read_bool("Lobber", false),
            bright: section.read_bool("Bright", false),
            is_sonic: section.read_bool("IsSonic", false),
            spawner: section.read_bool("Spawner", false),
            limbo_launch: section.read_bool("LimboLaunch", false),

            decloak_to_fire: section.read_bool("DecloakToFire", true),
            cell_rangefinding: section.read_bool("CellRangefinding", false),
            fire_once: section.read_bool("FireOnce", false),
            never_use: section.read_bool("NeverUse", false),
            infinite_mind_control: section.read_bool("InfiniteMindControl", false),
            fire_while_moving: section.read_bool("FireWhileMoving", true),
            drain_weapon: section.read_bool("DrainWeapon", false),
            fire_in_transport: section.read_bool("FireInTransport", true),
            suicide: section.read_bool("Suicide", false),
            turbo_boost: section.read_bool("TurboBoost", false),
            supress: section.read_bool("Supress", false),
            camera: section.read_bool("Camera", false),
            charges: section.read_bool("Charges", false),
            is_laser: section.read_bool("IsLaser", false),
            disk_laser: section.read_bool("DiskLaser", false),
            is_line: section.read_bool("IsLine", false),
            is_big_laser: section.read_bool("IsBigLaser", false),
            is_house_color: section.read_bool("IsHouseColor", false),
            ion_sensitive: section.read_bool("IonSensitive", false),
            area_fire: section.read_bool("AreaFire", false),
            is_electric_bolt: section.read_bool("IsElectricBolt", false),
            draw_bolt_as_laser: section.read_bool("DrawBoltAsLaser", false),
            is_alternate_color: section.read_bool("IsAlternateColor", false),
            is_rad_beam: section.read_bool("IsRadBeam", false),
            is_rad_eruption: section.read_bool("IsRadEruption", false),
            is_mag_beam: section.read_bool("IsMagBeam", false),

            attach_effect_required_types,
            attach_effect_disallowed_types,
            attach_effect_required_groups,
            attach_effect_disallowed_groups,
            attach_effect_required_min_counts,
            attach_effect_required_max_counts,
            attach_effect_disallowed_min_counts,
            attach_effect_disallowed_max_counts,
            attach_effect_check_on_firer,
            attach_effect_ignore_from_same_source,
            attach_effect_required_any,
            attach_effect_disallowed_any,
            attach_effect_required_houses,
            attach_effect_disallowed_houses,
            attach_effect_same_source_only,
            #[cfg(feature = "phobos")]
            rof_random_delay: Some(crate::rules::ares_switch::not_ares_read(|| {
                section.read_ares_partial_int_pair(
                    "ROF.RandomDelay",
                    crate::rules::ini_value::PartialIntPair {
                        low: 0,
                        high: 0,
                        values: 0,
                    },
                )
            }))
            .filter(|range| range.values > 0),
            no_money_no_talk: crate::rules::kratos_switch::kratos_read(|| {
                section.read_int("NoMoneyNoTalk", 0)
            }),
            dont_need_money: crate::rules::kratos_switch::kratos_read(|| {
                section.read_bool("DontNeedMoney", false)
            }),
        }
    }
}

#[cfg(feature = "phobos")]
fn name_list(section: &IniSection, key: &str) -> Vec<String> {
    section
        .read_list(key, 0x800)
        .map(|tokens| tokens.into_iter().map(str::to_string).collect())
        .unwrap_or_default()
}

fn sound_list(section: &IniSection, key: &str) -> Vec<String> {
    section
        .read_sound_list(key)
        .unwrap_or_default()
        .into_iter()
        .map(str::to_string)
        .collect()
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    #[test]
    fn ares_projectile_range_reads_cells_as_leptons_and_apply_damage_decides_zeroing() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let read = |text: &str| {
            let file = IniFile::from_str(text);
            WeaponType::from_ini_section("W", file.section("W").unwrap())
        };
        let plain = read("[W]\nDamage=5\n");
        assert_eq!(plain.ares_projectile_range, 100000);
        assert!(!plain.fire_damage_zeroed());
        let sonic = read("[W]\nIsSonic=yes\nProjectileRange=1.5\nApplyDamage=yes\n");
        assert_eq!(sonic.ares_projectile_range, 384);
        assert!(!sonic.fire_damage_zeroed(), "ApplyDamage=yes keeps it");
        assert!(read("[W]\nApplyDamage=no\n").fire_damage_zeroed());
        assert_eq!(
            read("[W]\nProjectileRange=x\n").ares_projectile_range,
            100000
        );
    }

    #[test]
    fn weapon_ammo_cost_uses_ares_retained_integer_reader_only_when_enabled() {
        use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
        use crate::rules::ruleset::RuleSet;
        for ares_way in [false, true] {
            let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
            let mut layers = RulesLayerStack::new(IniFile::from_str(
                "[InfantryTypes]\n0=PROBE\n[PROBE]\nPrimary=PAIR\nSecondary=FREE\n[PAIR]\nAmmo=2\n[FREE]\nAmmo=0\n",
            ));
            layers.push(
                RulesLayerKind::Scenario,
                IniFile::from_str("[PAIR]\nAmmo=invalid\n"),
            );
            let rules = RuleSet::from_rules_layers(&layers).unwrap();
            assert_eq!(
                rules.weapon("PAIR").unwrap().ammo_cost(),
                if ares_way { 2 } else { 1 }
            );
            assert_eq!(
                rules.weapon("FREE").unwrap().ammo_cost(),
                if ares_way { 0 } else { 1 }
            );
        }
    }

    #[test]
    fn retail_reveal_on_fire_defaults_to_yes() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_rulesmd_rules() else {
            return;
        };
        assert!(rules.weapon("M60").unwrap().reveal_on_fire);
        assert!(rules.weapon("105mm").unwrap().reveal_on_fire);
        assert!(!rules.weapon("AWP").unwrap().reveal_on_fire);
    }

    use super::*;
    use crate::rules::ini_parser::IniFile;

    fn laser_state(weapon: &WeaponType) -> serde_json::Value {
        serde_json::json!({
            "is_laser": weapon.is_laser,
            "is_house_color": weapon.is_house_color,
            "is_big_laser": weapon.is_big_laser,
            "duration": weapon.laser_duration,
            "inner": weapon.laser_inner_color,
            "outer": weapon.laser_outer_color,
            "spread": weapon.laser_outer_spread,
        })
    }

    fn cached_laser_sections(sections: &serde_json::Value) -> IniFile {
        let mut ini = IniFile::empty();
        for (name, keys) in sections.as_object().unwrap() {
            let mut section = IniSection::new(name.clone());
            for (key, value) in keys.as_object().unwrap() {
                section.set(key, value.as_str().unwrap());
            }
            ini.replace_first_section(section);
        }
        ini
    }

    #[test]
    fn retained_laser_fields_participate_in_configuration_identity() {
        use crate::rules::native_processing::RulesLayerStack;
        use crate::rules::ruleset::RuleSet;

        let common = RulesLayerStack::new(IniFile::from_str(
            "[LaserProbe]\nIsLaser=junk\nIsHouseColor=junk\nIsBigLaser=junk\n",
        ));
        let mut identities = Vec::new();
        for initial in ["yes", "no"] {
            let first = RulesLayerStack::new(IniFile::from_str(&format!(
                "[BuildingTypes]\n0=Tower\n[Tower]\nPrimary=LaserProbe\n\
                 [LaserProbe]\nIsLaser={initial}\nIsHouseColor={initial}\nIsBigLaser={initial}\n",
            )))
            .process()
            .unwrap();
            let (_, trace) = first.into_ini_and_native_type_construction_trace();
            let processed = common
                .process_with_fixed_art_and_registry_state(
                    &IniFile::empty(),
                    trace.into_registry_state_discarding_events(),
                )
                .unwrap();
            let rules = RuleSet::from_processed_rules(&processed).unwrap();
            assert_eq!(
                rules.weapon("LaserProbe").unwrap().is_laser,
                initial == "yes"
            );
            identities.push((rules.source_ini_hash(), rules.simulation_config_hash()));
        }
        assert_eq!(
            identities[0].0, identities[1].0,
            "same current rules source"
        );
        assert_ne!(
            identities[0].1, identities[1].1,
            "different retained laser admission"
        );
    }

    #[cfg(feature = "phobos")]
    #[test]
    fn attach_effect_gate_keys_read_with_their_defaults() {
        use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
        use crate::rules::ruleset::RuleSet;

        let mut layers = RulesLayerStack::new(IniFile::from_str(
            "[VehicleTypes]\n0=UNIT\n[UNIT]\nPrimary=Plain\nSecondary=Gated\n\
             [Plain]\nDamage=1\n\
             [Gated]\nDamage=1\nAttachEffect.RequiredTypes=AE1,AE2\n\
             AttachEffect.DisallowedTypes=AE3\n\
             AttachEffect.RequiredGroups=tag\nAttachEffect.DisallowedGroups=bad\n\
             AttachEffect.RequiredMinCounts=2,3\nAttachEffect.RequiredMaxCounts=4\n\
             AttachEffect.DisallowedMinCounts=1\nAttachEffect.DisallowedMaxCounts=5,6\n\
             AttachEffect.CheckOnFirer=yes\nAttachEffect.IgnoreFromSameSource=yes\n\
             AttachEffect.Required.Any=yes\nAttachEffect.Required.Houses=enemies\n\
             AttachEffect.Disallowed.Any=no\nAttachEffect.Disallowed.Houses=allies\n\
             AttachEffect.SameSourceOnly=yes\n\
             [AttachEffectTypes]\n0=AE1\n1=AE2\n2=AE3\n\
             [AE1]\n[AE2]\n[AE3]\n",
        ));
        layers.push(
            RulesLayerKind::GameMode,
            IniFile::from_str("[Gated]\nAttachEffect.RequiredGroups=other\n"),
        );
        let rules = RuleSet::from_rules_layers(&layers).unwrap();
        let plain = rules.weapon("Plain").unwrap();
        assert!(!plain.has_attach_effect_gates());
        assert!(plain.attach_effect_required_types.is_empty());
        assert!(plain.attach_effect_disallowed_types.is_empty());
        assert!(plain.attach_effect_required_groups.is_empty());
        assert!(plain.attach_effect_disallowed_groups.is_empty());
        assert!(plain.attach_effect_required_min_counts.is_empty());
        assert!(plain.attach_effect_required_max_counts.is_empty());
        assert!(plain.attach_effect_disallowed_min_counts.is_empty());
        assert!(plain.attach_effect_disallowed_max_counts.is_empty());
        assert!(!plain.attach_effect_check_on_firer);
        assert!(!plain.attach_effect_ignore_from_same_source);

        assert!(!plain.attach_effect_required_any);
        assert!(plain.attach_effect_disallowed_any);
        assert_eq!(
            plain.attach_effect_required_houses,
            crate::rules::phobos_shields::AffectedHouse::ALL
        );
        assert_eq!(
            plain.attach_effect_disallowed_houses,
            crate::rules::phobos_shields::AffectedHouse::ALL
        );
        assert!(!plain.attach_effect_same_source_only);

        let gated = rules.weapon("Gated").unwrap();
        assert!(gated.has_attach_effect_gates());
        assert_eq!(gated.attach_effect_required_types, vec!["AE1", "AE2"]);
        assert_eq!(gated.attach_effect_disallowed_types, vec!["AE3"]);
        assert_eq!(
            gated.attach_effect_required_groups,
            vec!["other"],
            "the later pass replaces the list"
        );
        assert_eq!(gated.attach_effect_disallowed_groups, vec!["bad"]);
        assert_eq!(gated.attach_effect_required_min_counts, vec![2, 3]);
        assert_eq!(gated.attach_effect_required_max_counts, vec![4]);
        assert_eq!(gated.attach_effect_disallowed_min_counts, vec![1]);
        assert_eq!(gated.attach_effect_disallowed_max_counts, vec![5, 6]);
        assert!(gated.attach_effect_check_on_firer);
        assert!(gated.attach_effect_ignore_from_same_source);
        assert!(gated.attach_effect_required_any);
        assert!(!gated.attach_effect_disallowed_any);
        assert!(
            gated
                .attach_effect_required_houses
                .contains(crate::rules::phobos_shields::AffectedHouse::ENEMIES)
        );
        assert!(
            gated
                .attach_effect_disallowed_houses
                .contains(crate::rules::phobos_shields::AffectedHouse::ALLIES)
        );
        assert!(gated.attach_effect_same_source_only);
    }

    #[test]
    fn test_parse_weapon() {

        let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=MTNK\n[MTNK]\nPrimary=105mm\n\
             [105mm]\nDamage=65\nROF=50\nRange=5.75\nSpeed=40\n\
             Projectile=InvisibleLow\nWarhead=AP\n\
             [InvisibleLow]\nROT=1\n",
        ))
        .unwrap();
        let weapon = rules.weapon("105mm").unwrap();

        assert_eq!(weapon.id, "105mm");
        assert_eq!(weapon.damage, 65);
        assert_eq!(weapon.range_leptons, 1472, "5.75 cells * 256");
        assert_eq!(weapon.rof, 50);
        assert_eq!(weapon.speed, 102);
        assert_eq!(weapon.projectile, Some("InvisibleLow".to_string()));
        assert_eq!(weapon.warhead, Some("AP".to_string()));
    }

    #[test]
    fn test_weapon_defaults() {
        let ini: IniFile = IniFile::from_str("[Empty]\nFixtureOnly=1\n");
        let section: &IniSection = ini.section("Empty").unwrap();
        let weapon: WeaponType = WeaponType::from_ini_section("Empty", section);

        assert_eq!(weapon.damage, 0);
        assert_eq!(weapon.range_leptons, 0);
        assert_eq!(weapon.rof, 0);
        assert_eq!(weapon.projectile, None);
        assert_eq!(weapon.warhead, None);

        assert_eq!(weapon.ambient_damage, 0);
        assert_eq!(weapon.laser_duration, 10);
        assert_eq!(weapon.rad_level, 0);
        assert!(!weapon.is_sonic);
        assert!(!weapon.is_laser);
        assert!(!weapon.is_electric_bolt);
        assert!(!weapon.distributed_weapon_fire);
        assert!(!weapon.disguise_fire_only);
        assert!(weapon.anim.is_empty());
        assert_eq!(weapon.laser_inner_color, [0, 0, 0]);
        assert!(weapon.decloak_to_fire, "native omitted-key default is yes");
    }

    #[test]
    fn retail_battle_retains_native_weapon_reference_fields() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let akm = retail.rules.weapon("AKM").unwrap();
        assert_eq!(akm.assault_anim.as_deref(), Some("UCBLOOD"));
        assert!(akm.down_report.is_empty(), "constructor list is empty");

        let electric_bolt = retail.rules.weapon("CRElectricBolt").unwrap();
        assert_eq!(electric_bolt.assault_anim.as_deref(), Some("UCELEC"));
        assert!(
            electric_bolt.down_report.is_empty(),
            "stock has no DownReport"
        );
    }

    #[test]
    fn assault_anim_keeps_current_on_empty_and_uses_the_native_factory() {
        use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
        use crate::rules::ruleset::RuleSet;

        let mut layers = RulesLayerStack::new(IniFile::from_str(
            "[VehicleTypes]\n0=KEEP_MISSING\n1=KEEP_EMPTY\n2=CLEAR\n3=CREATE\n\
             [KEEP_MISSING]\nPrimary=KeepMissing\n[KEEP_EMPTY]\nPrimary=KeepEmpty\n\
             [CLEAR]\nPrimary=Clear\n[CREATE]\nPrimary=Create\n\
             [KeepMissing]\nDamage=1\nAssaultAnim=UCFLASH\n\
             [KeepEmpty]\nDamage=1\nAssaultAnim=UCFLASH\n\
             [Clear]\nDamage=1\nAssaultAnim=UCFLASH\n\
             [Create]\nDamage=1\nAssaultAnim=UCFLASH\n",
        ));
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str(
                "[KEEP_MISSING]\nSecondary=KeepMissing\n\
                 [KeepMissing]\nDamage=1\n\
                 [KeepEmpty]\nAssaultAnim=\n\
                 [Clear]\nAssaultAnim=none\n\
                 [Create]\nAssaultAnim=LateAnim\n",
            ),
        );
        let processed = layers.process().unwrap();
        let rules = RuleSet::from_processed_rules(&processed).unwrap();

        assert_eq!(
            rules.weapon("KeepMissing").unwrap().assault_anim.as_deref(),
            Some("UCFLASH"),
            "a later missing key retains the current animation"
        );
        assert_eq!(
            rules.weapon("KeepEmpty").unwrap().assault_anim.as_deref(),
            Some("UCFLASH"),
            "an empty ReadString result retains the current animation"
        );
        assert_eq!(rules.weapon("Clear").unwrap().assault_anim, None);
        assert_eq!(
            rules.weapon("Create").unwrap().assault_anim.as_deref(),
            Some("LateAnim"),
            "the native factory allocates an unknown nonempty name"
        );
    }

    #[test]
    fn weapon_report_lists_use_the_sound_registry_filter_and_native_reset_rules() {
        use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
        use crate::rules::ruleset::RuleSet;
        use crate::rules::sound_ini::SoundRegistry;

        let mut layers = RulesLayerStack::new(IniFile::from_str(
            "[VehicleTypes]\n0=UNIT\n[UNIT]\nPrimary=Filtered\nSecondary=Cleared\n\
             [Filtered]\nDamage=1\nReport=A,Unknown,<none>,B,A\n\
             DownReport=A,Unknown,<none>,B,A\n\
             [Cleared]\nDamage=1\nReport=A,B\nDownReport=A,B\n",
        ));
        layers.push(
            RulesLayerKind::GameMode,
            IniFile::from_str("[Filtered]\nReport=\nDownReport=\n"),
        );
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str("[Cleared]\nReport=Unknown,<none>\nDownReport=,,,\n"),
        );

        let processed = layers.process().unwrap();
        let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
        let sounds = SoundRegistry::from_ini(&IniFile::from_str(
            "[SoundList]\n0=A\n1=B\n[A]\nSounds=a.wav\n[B]\nSounds=b.wav\n",
        ));
        rules.bind_type_sound_references(processed.ini(), &sounds);

        let filtered = rules.weapon("Filtered").unwrap();
        assert_eq!(
            filtered
                .report
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            vec!["A", "B", "A"],
            "registered sounds retain native order and duplicate entries"
        );
        assert_eq!(
            filtered
                .down_report
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            vec!["A", "B", "A"]
        );
        assert_eq!(filtered.report_count(), 3);

        let cleared = rules.weapon("Cleared").unwrap();
        assert_eq!(
            cleared.report_count(),
            0,
            "unknown-only replaces with empty"
        );
        assert!(
            cleared.down_report.is_empty(),
            "comma-only replaces with empty"
        );
    }

    #[test]
    fn weapon_fire_flags_keep_read_bool_defaults_across_rules_passes() {
        use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
        use crate::rules::ruleset::RuleSet;

        let mut layers = RulesLayerStack::new(IniFile::from_str(
            "[VehicleTypes]\n0=UNIT\n[UNIT]\nPrimary=Probe\nSecondary=Defaults\n\
             [Probe]\nDistributedWeaponFire=yes\nDisguiseFireOnly=yes\n\
             [Defaults]\nDamage=1\n",
        ));
        layers.push(
            RulesLayerKind::GameMode,
            IniFile::from_str("[Probe]\nDistributedWeaponFire=on\nDisguiseFireOnly=no\n"),
        );
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str("[Probe]\nDisguiseFireOnly=on\n"),
        );

        let rules = RuleSet::from_rules_layers(&layers).unwrap();
        let probe = rules.weapon("Probe").unwrap();
        assert!(
            probe.distributed_weapon_fire,
            "invalid 'on' keeps the current true value"
        );
        assert!(
            !probe.disguise_fire_only,
            "valid no followed by invalid 'on' keeps the current false value"
        );
        let defaults = rules.weapon("Defaults").unwrap();
        assert!(!defaults.distributed_weapon_fire);
        assert!(!defaults.disguise_fire_only);
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn weapon_fire_flags_retail_battle_defaults_and_map_overrides() {
        let Some(stock) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        for id in ["105mm", "MirageGun", "MirageGunE"] {
            let weapon = stock.rules.weapon(id).expect("stock WeaponType");
            assert!(!weapon.distributed_weapon_fire, "{id}");
            assert!(!weapon.disguise_fire_only, "{id}");
        }

        let patch = IniFile::from_str("[105mm]\nDistributedWeaponFire=yes\nDisguiseFireOnly=yes\n");
        let Some(patched) =
            crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(&patch)
        else {
            return;
        };
        let weapon = patched.rules.weapon("105mm").unwrap();
        assert!(weapon.distributed_weapon_fire);
        assert!(weapon.disguise_fire_only);
    }

    #[test]
    fn fractional_range_keeps_its_fraction_in_leptons() {
        use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
        use crate::rules::ruleset::RuleSet;

        let mut layers = RulesLayerStack::new(IniFile::from_str(
            "[VehicleTypes]\n0=A\n1=B\n2=C\n3=D\n4=E\n5=F\n\
             [A]\nPrimary=BlimpBomb\n[B]\nPrimary=Nuke\n[C]\nPrimary=Quarter\n\
             [D]\nPrimary=NoKey\n[E]\nPrimary=Unset\n[F]\nPrimary=Kept\n\
             [BlimpBomb]\nDamage=250\nROF=50\nRange=1.5\nCellRangefinding=yes\n\
             [Nuke]\nRange=-2\n\
             [Quarter]\nRange=0.25\n\
             [NoKey]\nDamage=1\n\
             [Unset]\nRange=-1\n\
             [Kept]\nRange=3\n",
        ));
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str("[Kept]\nRange=-1\n"),
        );
        let rules = RuleSet::from_rules_layers(&layers).unwrap();
        let range = |id: &str| rules.weapon(id).unwrap().range_leptons;

        assert_eq!(range("BlimpBomb"), 384, "1.5 cells is 384 leptons, not 256");
        assert!(rules.weapon("BlimpBomb").unwrap().cell_rangefinding);
        assert_eq!(
            range("Nuke"),
            -512,
            "the -2 'infinite' sentinel scales to the -512 that 0x006F724E tests"
        );
        assert_eq!(range("Quarter"), 64);
        assert_eq!(range("NoKey"), 0, "absent key keeps the constructor zero");
        assert_eq!(rules.weapon("NoKey").unwrap().minimum_range_leptons, 0);
        assert_eq!(range("Unset"), 0, "-1 keeps the constructor zero");
        assert_eq!(range("Kept"), 3 * 256, "-1 keeps the earlier pass's range");
    }
}

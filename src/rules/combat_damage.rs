use crate::rules::ini_parser::IniSection;

const DEFORM_LOWEST_LEVEL: i32 = -4;

#[derive(Debug, Clone)]
pub struct CombatDamageDefaults {

    pub ammo_crate_damage: i32,

    pub tiberium_explosion_damage: i32,

    pub max_damage: i32,

    pub collapse_chance: i32,

    pub terrain_deformation: bool,

    pub deform_lowest_level: i32,

    pub railgun_damage_radius: i32,

    pub ballistic_scatter: i32,

    pub crush: i32,

    pub fire_supress: i32,

    pub incoming: i32,

    pub open_topped_warp_distance: i32,

    pub death_weapon: Option<String>,

    flame_damage: Option<String>,

    flame_damage2: Option<String>,

    pub drain_animation_type: Option<String>,

    pub falling_damage_multiplier: f32,

    pub current_strength_damage: bool,

    pub tiberium_explosive: bool,

    pub ivan_warhead: Option<String>,

    pub ivan_damage: i32,

    pub ivan_timed_delay: i32,

    pub ivan_icon_flicker_rate: i32,

    pub can_detonate_time_bomb: bool,
    pub can_detonate_death_bomb: bool,

    pub splash_list: Vec<String>,

    pub default_large_grey_smoke_system: Option<String>,

    pub default_small_grey_smoke_system: Option<String>,

    pub default_spark_system: Option<String>,

    pub default_large_red_smoke_system: Option<String>,

    pub default_small_red_smoke_system: Option<String>,

    pub default_debris_smoke_system: Option<String>,

    pub default_fire_stream_system: Option<String>,

    pub default_test_particle_system: Option<String>,

    pub default_repair_particle_system: Option<String>,
}

impl CombatDamageDefaults {
    pub(crate) fn bind_flame_damage(&mut self, name: Option<String>) {
        self.flame_damage = name;
    }

    pub(crate) fn flame_damage(&self) -> Option<&str> {
        self.flame_damage.as_deref()
    }

    pub(crate) fn bind_flame_damage2(&mut self, name: Option<String>) {
        self.flame_damage2 = name;
    }

    pub(crate) fn flame_damage2(&self) -> Option<&str> {
        self.flame_damage2.as_deref()
    }

    pub fn from_ini_section(section: &IniSection) -> Self {
        Self {
            ammo_crate_damage: 100,
            tiberium_explosion_damage: 100,
            max_damage: section.read_int("MaxDamage", 1000),
            collapse_chance: section.read_int("CollapseChance", 100),
            terrain_deformation: section.read_bool("TerrainDeformation", false),
            deform_lowest_level: section
                .read_int("DeformLowestLevel", DEFORM_LOWEST_LEVEL)
                .clamp(i32::from(i8::MIN), i32::from(i8::MAX)),
            railgun_damage_radius: section.read_int("RailgunDamageRadius", 0x80),
            ballistic_scatter: section.read_range("BallisticScatter", 0x100),
            crush: section.read_range("Crush", 0x180),
            fire_supress: section.read_range("FireSupress", 0x100),
            incoming: section.read_speed("Incoming", 0),
            open_topped_warp_distance: section.read_int("OpenToppedWarpDistance", 5),
            death_weapon: None,
            flame_damage: None,
            flame_damage2: None,
            drain_animation_type: None,
            falling_damage_multiplier: section.read_float("FallingDamageMultiplier", 1.0),
            current_strength_damage: section.read_bool("CurrentStrengthDamage", true),
            tiberium_explosive: crate::rules::ares_switch::ares_way()
                && section.read_bool("TiberiumExplosive", false),
            ivan_warhead: None,
            ivan_damage: section.read_int("IvanDamage", 100),
            ivan_timed_delay: section.read_int("IvanTimedDelay", 450),
            ivan_icon_flicker_rate: section.read_int("IvanIconFlickerRate", 8),
            can_detonate_time_bomb: section.read_bool("CanDetonateTimeBomb", false),
            can_detonate_death_bomb: section.read_bool("CanDetonateDeathBomb", false),
            splash_list: Vec::new(),
            default_large_grey_smoke_system: None,
            default_small_grey_smoke_system: None,
            default_spark_system: None,
            default_large_red_smoke_system: None,
            default_small_red_smoke_system: None,
            default_debris_smoke_system: None,
            default_fire_stream_system: None,
            default_test_particle_system: None,
            default_repair_particle_system: None,
        }
    }
}

impl Default for CombatDamageDefaults {
    fn default() -> Self {
        Self {
            ammo_crate_damage: 100,
            tiberium_explosion_damage: 100,
            max_damage: 1000,
            collapse_chance: 100,
            terrain_deformation: false,
            deform_lowest_level: DEFORM_LOWEST_LEVEL,
            railgun_damage_radius: 0x80,
            ballistic_scatter: 0x100,
            crush: 0x180,
            fire_supress: 0x100,
            incoming: 0,
            open_topped_warp_distance: 5,
            death_weapon: None,
            flame_damage: None,
            flame_damage2: None,
            drain_animation_type: None,
            falling_damage_multiplier: 1.0,
            current_strength_damage: true,
            tiberium_explosive: false,
            ivan_warhead: None,
            ivan_damage: 100,
            ivan_timed_delay: 450,
            ivan_icon_flicker_rate: 8,
            can_detonate_time_bomb: false,
            can_detonate_death_bomb: false,
            splash_list: Vec::new(),
            default_large_grey_smoke_system: None,
            default_small_grey_smoke_system: None,
            default_spark_system: None,
            default_large_red_smoke_system: None,
            default_small_red_smoke_system: None,
            default_debris_smoke_system: None,
            default_fire_stream_system: None,
            default_test_particle_system: None,
            default_repair_particle_system: None,
        }
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    #[test]
    fn crush_reads_cells_as_chopped_leptons() {
        let read = |text: &str| {
            let ini = IniFile::from_str(text);
            CombatDamageDefaults::from_ini_section(ini.section("CombatDamage").unwrap()).crush
        };
        assert_eq!(read("[CombatDamage]\nCrush=1.8\n"), 460);
        assert_eq!(read("[CombatDamage]\nFixtureOnly=1\n"), 0x180);
        assert_eq!(CombatDamageDefaults::default().crush, 0x180);
    }

    #[test]
    fn incoming_reads_through_read_speed() {
        let read = |text: &str| {
            let ini = IniFile::from_str(text);
            CombatDamageDefaults::from_ini_section(ini.section("CombatDamage").unwrap()).incoming
        };
        assert_eq!(read("[CombatDamage]\nIncoming=10\n"), 25);
        assert_eq!(read("[CombatDamage]\nFixtureOnly=1\n"), 0);
        assert_eq!(CombatDamageDefaults::default().incoming, 0);
    }
}

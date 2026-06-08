use crate::rules::ini_parser::IniSection;
use crate::util::native_x87::NativeF64Bits;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AresIvanBomb {

    pub(crate) death_bomb: bool,

    pub(crate) death_bomb_on_allies: bool,

    pub(crate) destroys_bridges: bool,

    pub(crate) detachable: bool,

    pub(crate) damage: Option<i32>,

    pub(crate) delay: Option<i32>,

    pub(crate) flicker_rate: Option<i32>,

    pub(crate) ticking_sound: Option<Option<String>>,
    pub(crate) attach_sound: Option<Option<String>>,

    pub(crate) warhead: Option<Option<String>>,

    pub(crate) image: Vec<String>,

    can_detonate: [Option<bool>; 2],

    pub(crate) detonate_on_sell: bool,
}

impl AresIvanBomb {

    pub(crate) const CONSTRUCTED: Self = Self {
        death_bomb: false,
        death_bomb_on_allies: false,
        destroys_bridges: true,
        detachable: true,
        damage: None,
        delay: None,
        flicker_rate: None,
        ticking_sound: None,
        attach_sound: None,
        warhead: None,
        image: Vec::new(),
        can_detonate: [None, None],
        detonate_on_sell: true,
    };

    pub fn image_names(&self) -> &[String] {
        &self.image
    }

    pub(crate) fn can_detonate(
        &self,
        death_bomb: bool,
        rules_time: bool,
        rules_death: bool,
    ) -> bool {
        if death_bomb {
            self.can_detonate[1].unwrap_or(rules_death)
        } else {
            self.can_detonate[0].unwrap_or(rules_time)
        }
    }

    pub(crate) fn read(section: &IniSection) -> Self {
        let _ares = crate::rules::ares_switch::ares_reads();
        let mut bomb = Self::CONSTRUCTED;
        bomb.death_bomb = section.read_ares_bool("IvanBomb.DeathBomb", bomb.death_bomb);
        bomb.death_bomb_on_allies =
            section.read_ares_bool("IvanBomb.DeathBombOnAllies", bomb.death_bomb_on_allies);
        bomb.destroys_bridges =
            section.read_ares_bool("IvanBomb.DestroysBridges", bomb.destroys_bridges);
        bomb.detachable = section.read_ares_bool("IvanBomb.Detachable", bomb.detachable);
        bomb.damage = section.read_ares_nullable_int("IvanBomb.Damage", bomb.damage);
        bomb.delay = section.read_ares_nullable_int("IvanBomb.Delay", bomb.delay);
        bomb.flicker_rate =
            section.read_ares_nullable_int("IvanBomb.FlickerRate", bomb.flicker_rate);
        bomb.image =
            section.read_string_with("IvanBomb.Image", 2048, Vec::new(), |mut images, name| {

                let mut file = format!("{name}.shp");
                let mut end = file.len().min(255);
                while !file.is_char_boundary(end) {
                    end -= 1;
                }
                file.truncate(end);
                images.push(file);
                images
            });
        for (slot, key) in [
            "IvanBomb.CanDetonateTimeBomb",
            "IvanBomb.CanDetonateDeathBomb",
        ]
        .into_iter()
        .enumerate()
        {
            bomb.can_detonate[slot] = section.read_ares_nullable_bool(key, bomb.can_detonate[slot]);
        }
        bomb.detonate_on_sell =
            section.read_ares_bool("IvanBomb.DetonateOnSell", bomb.detonate_on_sell);
        bomb
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AresAbductor {

    pub(crate) abductor: bool,

    pub(crate) change_owner: bool,

    pub(crate) temporal: bool,

    pub(crate) abduct_below_percent: NativeF64Bits,

    pub(crate) max_health: i32,

    pub(crate) anim: Option<String>,
}

impl AresAbductor {

    pub(crate) const CONSTRUCTED: Self = Self {
        abductor: false,
        change_owner: false,
        temporal: false,
        abduct_below_percent: NativeF64Bits::ONE,
        max_health: 0,
        anim: None,
    };

    pub(crate) fn read(section: &IniSection) -> Self {
        let _ares = crate::rules::ares_switch::ares_reads();
        let mut abductor = Self::CONSTRUCTED;
        abductor.abductor = section.read_ares_bool("Abductor", abductor.abductor);
        abductor.change_owner =
            section.read_ares_bool("Abductor.ChangeOwner", abductor.change_owner);
        abductor.temporal = section.read_ares_bool("Abductor.Temporal", abductor.temporal);
        abductor.abduct_below_percent = section
            .read_ares_double_bits("Abductor.AbductBelowPercent", abductor.abduct_below_percent);
        abductor.max_health = section.read_ares_int("Abductor.MaxHealth", abductor.max_health);
        abductor
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaveReverseTarget {
    Vehicle,
    Aircraft,
    Building,
    Infantry,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AresWeaponVisuals {

    pub(crate) is_detached_railgun: bool,

    pub(crate) beam_color: Option<[u8; 3]>,

    pub(crate) beam_duration: i32,
    pub(crate) beam_amplitude: NativeF64Bits,

    pub(crate) beam_is_house_color: bool,

    pub(crate) bolt_colors: [Option<[u8; 3]>; 3],

    pub(crate) bolt_particle_system: Option<Option<String>>,

    wave_is_laser: [bool; 2],

    pub(crate) wave_is_house_color: bool,

    pub(crate) wave_intensity: Option<[i32; 3]>,
    pub(crate) wave_color: Option<[i32; 3]>,

    wave_reverse: [bool; 5],

    pub(crate) laser_thickness: i32,
}

impl AresWeaponVisuals {

    fn constructed(is_mag_beam: bool) -> Self {
        Self {
            is_detached_railgun: false,
            beam_color: None,
            beam_duration: 15,
            beam_amplitude: NativeF64Bits::from_bits(40.0_f64.to_bits()),
            beam_is_house_color: false,
            bolt_colors: [None; 3],
            bolt_particle_system: None,
            wave_is_laser: [false; 2],
            wave_is_house_color: false,
            wave_intensity: None,
            wave_color: None,
            wave_reverse: [is_mag_beam, false, false, false, false],
            laser_thickness: -1,
        }
    }

    pub(crate) fn read(section: &IniSection, is_mag_beam: bool) -> Self {
        let _ares = crate::rules::ares_switch::ares_reads();
        let mut visuals = Self::constructed(is_mag_beam);
        visuals.is_detached_railgun =
            section.read_ares_bool("IsDetachedRailgun", visuals.is_detached_railgun);
        visuals.beam_duration = section.read_ares_int("Beam.Duration", visuals.beam_duration);
        visuals.beam_amplitude =
            section.read_ares_double_bits("Beam.Amplitude", visuals.beam_amplitude);
        visuals.beam_is_house_color =
            section.read_ares_bool("Beam.IsHouseColor", visuals.beam_is_house_color);
        visuals.beam_color = section.read_ares_nullable_color("Beam.Color", visuals.beam_color);
        for (slot, key) in ["Wave.IsLaser", "Wave.IsBigLaser"].into_iter().enumerate() {
            visuals.wave_is_laser[slot] = section.read_ares_bool(key, visuals.wave_is_laser[slot]);
        }
        visuals.wave_is_house_color =
            section.read_ares_bool("Wave.IsHouseColor", visuals.wave_is_house_color);
        visuals.wave_intensity =
            section.read_ares_nullable_coord3("Wave.Intensity", visuals.wave_intensity);
        visuals.wave_color = section.read_ares_nullable_coord3("Wave.Color", visuals.wave_color);
        for (slot, key) in [
            "Wave.ReverseAgainstVehicles",
            "Wave.ReverseAgainstAircraft",
            "Wave.ReverseAgainstBuildings",
            "Wave.ReverseAgainstInfantry",
            "Wave.ReverseAgainstOthers",
        ]
        .into_iter()
        .enumerate()
        {
            visuals.wave_reverse[slot] = section.read_ares_bool(key, visuals.wave_reverse[slot]);
        }
        for (slot, key) in ["Bolt.Color1", "Bolt.Color2", "Bolt.Color3"]
            .into_iter()
            .enumerate()
        {
            visuals.bolt_colors[slot] =
                section.read_ares_nullable_color(key, visuals.bolt_colors[slot]);
        }
        visuals.laser_thickness = section.read_ares_int("LaserThickness", visuals.laser_thickness);
        visuals
    }

    pub(crate) fn laser_wave_type(&self) -> Option<u8> {
        match self.wave_is_laser {
            [_, true] => Some(2),
            [true, false] => Some(1),
            [false, false] => None,
        }
    }

    pub(crate) fn wave_reversed_against(&self, target: WaveReverseTarget) -> bool {
        self.wave_reverse[target as usize]
    }

    pub(crate) fn beam_color(
        &self,
        temporal_beam: bool,
        chrono_beam_color: [u8; 3],
        rad_color: [u8; 3],
    ) -> [u8; 3] {
        self.beam_color.unwrap_or(if temporal_beam {
            chrono_beam_color
        } else {
            rad_color
        })
    }

    pub fn wave_color_data(
        &self,
        is_mag_beam: bool,
        is_sonic: bool,
        owner_house_rgb: Option<[u8; 3]>,
    ) -> Option<([i32; 3], [i32; 3])> {
        const INTENSITY: [[i32; 3]; 3] = [[0, 0, 0], [0, 256, 256], [128, 0, 1024]];
        const COLOR: [[i32; 3]; 3] = [[64, 0, 96], [0, 0, 0], [0, 0, 0]];
        let kind = if is_mag_beam {
            2
        } else {
            usize::from(is_sonic)
        };
        let intensity = self.wave_intensity.unwrap_or(INTENSITY[kind]);
        let mut color = self.wave_color.unwrap_or(COLOR[kind]);
        if self.wave_is_house_color
            && let Some(rgb) = owner_house_rgb
        {
            color = rgb.map(i32::from);
        }
        (intensity.iter().chain(&color).any(|value| *value != 0)).then_some((intensity, color))
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    fn read(ini: &str, is_mag_beam: bool) -> AresWeaponVisuals {
        let file = IniFile::from_str(ini);
        AresWeaponVisuals::read(file.section("W").unwrap(), is_mag_beam)
    }

    #[test]
    fn keys_keep_constructor_defaults_and_nullable_presence() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let visuals = read("[W]\nBeam.Color=1,2\nWave.Color=5,6\n", true);
        assert_eq!(visuals, AresWeaponVisuals::constructed(true));
        assert!(visuals.wave_reversed_against(WaveReverseTarget::Vehicle));
        let visuals = read(
            "[W]\nBeam.Color=$10, 20 ,0ah\nBeam.Duration=30\nBeam.Amplitude=50%\n\
             Bolt.Color2=255,0,256\nBolt.Color3=1,2,3\nWave.Intensity=1,-2,3\n\
             Wave.ReverseAgainstVehicles=no\nWave.ReverseAgainstOthers=yes\n",
            true,
        );
        assert_eq!(visuals.beam_color, Some([10, 20, 10]));
        assert_eq!(
            (visuals.beam_duration, visuals.beam_amplitude.bits()),
            (30, 0.5_f64.to_bits())
        );
        assert_eq!(visuals.bolt_colors, [None, None, Some([1, 2, 3])]);
        assert_eq!(visuals.wave_intensity, Some([1, -2, 3]));
        assert!(!visuals.wave_reversed_against(WaveReverseTarget::Vehicle));
        assert!(visuals.wave_reversed_against(WaveReverseTarget::Other));
    }

    #[test]
    fn bolt_particle_system_finds_existing_types_across_passes() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
        use crate::rules::ruleset::RuleSet;

        let mut layers = RulesLayerStack::new(IniFile::from_str(
            "[InfantryTypes]\n0=PROBE\n[PROBE]\nPrimary=ZAP\nSecondary=OFF\n\
             [ParticleSystems]\n0=SPARKY\n[SPARKY]\n\
             [ZAP]\nBolt.ParticleSystem=sparky\n[OFF]\nBolt.ParticleSystem=none\n",
        ));
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str("[ZAP]\nBolt.ParticleSystem=Missing\n"),
        );
        let rules = RuleSet::from_rules_layers(&layers).unwrap();
        let system = |weapon| {
            rules
                .weapon(weapon)
                .unwrap()
                .ares_visuals
                .bolt_particle_system
                .clone()
        };
        assert_eq!(system("ZAP"), Some(Some("SPARKY".to_string())));
        assert_eq!(system("OFF"), Some(None));
    }

    #[test]
    fn ivan_bomb_keys_read_over_passes() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
        use crate::rules::ruleset::RuleSet;

        let mut layers = RulesLayerStack::new(IniFile::from_str(
            "[InfantryTypes]\n0=PROBE\n[PROBE]\nPrimary=BOOM\nSecondary=DUD\n\
             [Warheads]\n0=BLAST\n[BLAST]\n\
             [BOOM]\nIvanBomb.Warhead=blast\nIvanBomb.Damage=x\nIvanBomb.Delay=90\n\
             IvanBomb.Image=CLOCK\nIvanBomb.Detachable=no\n\
             [DUD]\nIvanBomb.Warhead=none\n",
        ));
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str("[BOOM]\nIvanBomb.Warhead=Missing\nIvanBomb.Image=MAPCLOCK\n"),
        );
        let rules = RuleSet::from_rules_layers(&layers).unwrap();
        let bomb = |weapon| rules.weapon(weapon).unwrap().ares_ivan_bomb.clone();
        let boom = bomb("BOOM");
        assert_eq!(boom.warhead, Some(Some("BLAST".to_string())));
        assert_eq!((boom.damage, boom.delay), (None, Some(90)));
        assert_eq!(boom.image, ["CLOCK.shp", "MAPCLOCK.shp"]);
        assert!(!boom.detachable && boom.destroys_bridges && boom.detonate_on_sell);
        assert_eq!(bomb("DUD").warhead, Some(None));
        let read = AresIvanBomb::read(IniFile::from_str("[W]\nDamage=1\n").section("W").unwrap());
        assert_eq!(read, AresIvanBomb::CONSTRUCTED);
    }

    #[test]
    fn wave_color_data_takes_kind_defaults_house_color_and_disables_on_zero() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let mut visuals = AresWeaponVisuals::constructed(false);
        assert_eq!(
            visuals.wave_color_data(true, false, Some([9, 9, 9])),
            Some(([128, 0, 1024], [0, 0, 0]))
        );
        visuals.wave_is_house_color = true;
        assert_eq!(
            visuals.wave_color_data(false, true, Some([1, 2, 3])),
            Some(([0, 256, 256], [1, 2, 3]))
        );
        visuals.wave_intensity = Some([0; 3]);
        assert_eq!(visuals.wave_color_data(false, true, None), None);
    }

    #[test]
    fn laser_wave_and_detonation_keys_read_over_constructor_defaults() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let visuals = read("[W]\nWave.IsLaser=yes\nWave.IsBigLaser=x\n", false);
        assert_eq!(visuals.wave_is_laser, [true, false]);
        assert_eq!(visuals.laser_wave_type(), Some(1));
        let big = read("[W]\nWave.IsLaser=yes\nWave.IsBigLaser=yes\n", false);
        assert_eq!(big.laser_wave_type(), Some(2));
        assert_eq!(visuals.laser_thickness, -1);
        assert_eq!(read("[W]\nLaserThickness=6\n", false).laser_thickness, 6);
        assert_eq!(read("[W]\nDamage=1\n", false).laser_wave_type(), None);
        let file = IniFile::from_str(
            "[W]\nIvanBomb.CanDetonateTimeBomb=no\nIvanBomb.CanDetonateDeathBomb=bad\n",
        );
        let bomb = AresIvanBomb::read(file.section("W").unwrap());
        assert_eq!(bomb.can_detonate, [Some(false), None]);
        assert_eq!(AresIvanBomb::CONSTRUCTED.can_detonate, [None, None]);
    }
}

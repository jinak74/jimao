use crate::rules::ini_parser::IniSection;
use crate::util::native_x87::NativeF64Bits;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct BulletTypeExtRules {

    pub(crate) subject_to_solid: bool,

    pub(crate) solid_level: i32,

    pub(crate) subject_to_trenches: bool,

    pub(crate) ballistic_scatter_min: Option<i32>,

    pub(crate) ballistic_scatter_max: Option<i32>,

    pub(crate) ignores_firestorm: bool,

    pub(crate) anim_length: i32,

    pub(crate) splits: bool,

    pub(crate) retarget_self: bool,

    pub(crate) retarget_accuracy: NativeF64Bits,

    pub(crate) airburst_spread: NativeF64Bits,

    pub(crate) around_target: Option<bool>,
}

impl Default for BulletTypeExtRules {
    fn default() -> Self {
        Self {
            subject_to_solid: false,
            solid_level: 0,
            subject_to_trenches: true,
            ballistic_scatter_min: None,
            ballistic_scatter_max: None,
            ignores_firestorm: false,
            anim_length: 0,
            splits: false,
            retarget_self: true,
            retarget_accuracy: NativeF64Bits::from_bits(0.0_f64.to_bits()),
            airburst_spread: NativeF64Bits::from_bits(1.5_f64.to_bits()),
            around_target: None,
        }
    }
}

impl BulletTypeExtRules {

    pub(crate) fn from_section(section: &IniSection) -> Self {
        let _ares = crate::rules::ares_switch::ares_reads();
        let mut ext = Self::default();
        ext.subject_to_solid = section.read_ares_bool("SubjectToBuildings", ext.subject_to_solid);
        ext.solid_level = section.read_ares_int("SolidLevel", ext.solid_level);
        ext.subject_to_trenches =
            section.read_ares_bool("SubjectToTrenches", ext.subject_to_trenches);

        ext.ballistic_scatter_min =
            section.read_ares_nullable_leptons("BallisticScatter.Min", ext.ballistic_scatter_min);
        ext.ballistic_scatter_max =
            section.read_ares_nullable_leptons("BallisticScatter.Max", ext.ballistic_scatter_max);
        ext.anim_length = section.read_ares_int("AnimLength", ext.anim_length);
        ext.airburst_spread = section.read_ares_double_bits("AirburstSpread", ext.airburst_spread);
        ext.retarget_accuracy =
            section.read_ares_double_bits("RetargetAccuracy", ext.retarget_accuracy);
        ext.splits = section.read_ares_bool("Splits", ext.splits);
        ext.retarget_self = section.read_ares_bool("RetargetSelf", ext.retarget_self);
        ext.around_target = section.read_ares_nullable_bool("AroundTarget", ext.around_target);

        ext.ignores_firestorm = crate::rules::ares_switch::not_ares_read(|| {
            section.read_bool("IgnoresFirestorm", ext.ignores_firestorm)
        });
        ext
    }

    pub(crate) fn rotating_frame(&self, facing: i32, frame: i32, anim_rate: i32) -> i32 {
        let length = self.anim_length;
        if length < 2 {
            return facing;
        }
        let step = frame
            .checked_div(anim_rate)
            .map_or(0, |ticks| ticks % length);
        step.wrapping_add(length.wrapping_mul(facing))
    }

    pub(crate) fn launch_scatter_bounds(&self, flak: bool, ballistic_scatter: i32) -> (i32, i32) {
        let low = if flak { 0 } else { ballistic_scatter / 2 };
        (
            self.ballistic_scatter_min.unwrap_or(low),
            self.ballistic_scatter_max.unwrap_or(ballistic_scatter),
        )
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    #[test]
    fn ballistic_scatter_bounds_override_each_arm_separately() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let ini = IniFile::from_str(
            "[MIN]\nBallisticScatter.Min=1\nBallisticScatter.Max=bad\n\
             [BOTH]\nBallisticScatter.Min=0.5\nBallisticScatter.Max=2.5\n[NONE]\nArm=1\n",
        );
        let ext = |name| BulletTypeExtRules::from_section(ini.section(name).unwrap());
        assert_eq!(ext("NONE").launch_scatter_bounds(true, 0x101), (0, 0x101));
        assert_eq!(
            ext("NONE").launch_scatter_bounds(false, 0x101),
            (0x80, 0x101)
        );
        assert_eq!(ext("MIN").launch_scatter_bounds(false, 0x101), (256, 0x101));
        assert_eq!(ext("BOTH").launch_scatter_bounds(true, 0x101), (128, 640));
    }

    #[test]
    fn split_keys_read_over_the_constructor_defaults() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let ini = IniFile::from_str(
            "[SET]\nSplits=yes\nRetargetSelf=no\nRetargetAccuracy=0.25\n\
             AirburstSpread=2.5\nAroundTarget=no\n[BAD]\nSplits=maybe\nAroundTarget=x\n",
        );
        let set = BulletTypeExtRules::from_section(ini.section("SET").unwrap());
        assert!(set.splits && !set.retarget_self);
        assert_eq!(f64::from_bits(set.retarget_accuracy.bits()), 0.25);
        assert_eq!(f64::from_bits(set.airburst_spread.bits()), 2.5);
        assert_eq!(set.around_target, Some(false));
        let bad = BulletTypeExtRules::from_section(ini.section("BAD").unwrap());
        assert_eq!(bad, BulletTypeExtRules::default());
    }
}

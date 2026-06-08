use crate::rules::ini_parser::{IniFile, IniSection};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureReason {

    LowMoney,

    LowPower,

    Wounded,

    Normal,
}

#[derive(Debug, Clone)]
pub struct MindControlRules {

    pub attack_line_frames: i32,

    pub controlled_anim: Option<String>,

    pub perma_controlled_anim: Option<String>,

    pub overload_count: Vec<i32>,

    pub overload_damage: Vec<i32>,

    pub overload_frames: Vec<i32>,

    pub mind_control_sound: Option<String>,

    pub mind_cleared_sound: Option<String>,

    pub overload_sound: Option<String>,

    pub ai_capture: [Vec<i32>; 4],

    pub ai_capture_low_money_mark: i32,

    pub ai_capture_wounded_mark: f32,

    pub mind_control_ignore_size: bool,

    pub mind_control_link_visible_to_house: crate::rules::phobos_shields::AffectedHouse,

    pub multi_mind_control_release_victim: bool,
}

impl Default for MindControlRules {
    fn default() -> Self {
        Self {
            attack_line_frames: 0,
            controlled_anim: None,
            perma_controlled_anim: None,
            overload_count: Vec::new(),
            overload_damage: Vec::new(),
            overload_frames: Vec::new(),
            mind_control_sound: None,
            mind_cleared_sound: None,
            overload_sound: None,
            ai_capture: Default::default(),
            ai_capture_low_money_mark: 0,
            ai_capture_wounded_mark: 0.0,
            mind_control_ignore_size: true,
            mind_control_link_visible_to_house: crate::rules::phobos_shields::AffectedHouse::ALL,
            multi_mind_control_release_victim: false,
        }
    }
}

impl MindControlRules {

    pub fn from_ini(ini: &IniFile, attack_line_frames: i32) -> Self {
        let combat = ini.section_or_empty("CombatDamage");
        let general = ini.section_or_empty("General");

        let list = |section: &IniSection, key: &str| section.read_int_list(key).unwrap_or_default();
        Self {
            attack_line_frames,

            controlled_anim: None,
            perma_controlled_anim: None,
            overload_count: list(combat, "OverloadCount"),
            overload_damage: list(combat, "OverloadDamage"),
            overload_frames: list(combat, "OverloadFrames"),

            mind_control_sound: None,
            mind_cleared_sound: None,
            overload_sound: None,
            ai_capture: [
                list(general, "AICaptureLowMoney"),
                list(general, "AICaptureLowPower"),
                list(general, "AICaptureWounded"),
                list(general, "AICaptureNormal"),
            ],
            ai_capture_low_money_mark: general.read_int("AICaptureLowMoneyMark", 0),

            ai_capture_wounded_mark: general.read_float("AICaptureWoundedMark", 0.0),
            #[cfg(feature = "phobos")]
            mind_control_ignore_size: crate::rules::ares_switch::not_ares_read(|| {
                general.read_ares_bool("MindControl.IgnoreSize", true)
            }),
            #[cfg(not(feature = "phobos"))]
            mind_control_ignore_size: true,
            #[cfg(feature = "phobos")]
            mind_control_link_visible_to_house: crate::rules::phobos_shields::read_affected_house(
                &general,
                "MindControlLink.VisibleToHouse",
                crate::rules::phobos_shields::AffectedHouse::ALL,
            ),
            #[cfg(not(feature = "phobos"))]
            mind_control_link_visible_to_house: crate::rules::phobos_shields::AffectedHouse::ALL,
            #[cfg(feature = "phobos")]
            multi_mind_control_release_victim: crate::rules::ares_switch::not_ares_read(|| {
                general.read_ares_bool("MultiMindControl.ReleaseVictim", false)
            }),
            #[cfg(not(feature = "phobos"))]
            multi_mind_control_release_victim: false,
        }
    }

    pub fn ai_capture_table(&self, reason: CaptureReason) -> &[i32] {
        let index = match reason {
            CaptureReason::LowMoney => 0,
            CaptureReason::LowPower => 1,
            CaptureReason::Wounded => 2,
            CaptureReason::Normal => 3,
        };
        &self.ai_capture[index]
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;

    #[test]
    fn stock_keys_parse() {
        let ini = IniFile::from_str(
            "[General]\nAICaptureNormal=75,5,5,15\nAICaptureWounded=15,40,40,5\n\
             AICaptureLowPower=15,5,75,5\nAICaptureLowMoney=15,75,5,5\n\
             AICaptureLowMoneyMark=2000\nAICaptureWoundedMark=.25\n\
             [CombatDamage]\nOverloadCount=3,6,10,50\nOverloadDamage=0,50,100,500\n\
             OverloadFrames=30,60,60,60\nControlledAnimationType=MINDANIM\n\
             [AudioVisual]\nYuriMindControlSound=YuriMindControl\n\
             MasterMindOverloadDeathSound=MasterMindOverloadVoice\nMindClearedSound=MindCleared\n",
        );
        let rules = crate::rules::ruleset::RuleSet::from_ini_with_sounds_for_test(
            &ini,
            &["YuriMindControl", "MindCleared", "MasterMindOverloadVoice"],
        )
        .unwrap()
        .mind_control;
        assert_eq!(rules.controlled_anim.as_deref(), Some("MINDANIM"));
        assert_eq!(rules.overload_count, [3, 6, 10, 50]);
        assert_eq!(rules.overload_damage, [0, 50, 100, 500]);
        assert_eq!(rules.overload_frames, [30, 60, 60, 60]);
        assert_eq!(
            rules.ai_capture_table(CaptureReason::Normal),
            [75, 5, 5, 15]
        );
        assert_eq!(
            rules.ai_capture_table(CaptureReason::LowMoney),
            [15, 75, 5, 5]
        );
        assert_eq!(rules.ai_capture_low_money_mark, 2000);
        assert_eq!(rules.ai_capture_wounded_mark, 0.25);
        assert_eq!(rules.mind_cleared_sound.as_deref(), Some("MindCleared"));
    }

    #[cfg(feature = "phobos")]
    #[test]
    fn phobos_globals_read_and_default() {
        let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
            "[General]\nMindControl.IgnoreSize=no\n\
             MindControlLink.VisibleToHouse=team\nMultiMindControl.ReleaseVictim=yes\n\
             [VehicleTypes]\n0=UNIT\n1=HEX\n2=BAD\n3=CLEAR\n[UNIT]\nMindControlRangeLimit=1.5\n\
             MindControl.IgnoreSize=yes\nMindControlSize=3\n\
             MindControlLink.VisibleToHouse=enemies\nMultiMindControl.ReleaseVictim=no\n\
             [HEX]\nMindControlSize=$10\n[BAD]\nMindControlSize=oops\n\
             [CLEAR]\nMindControlLink.VisibleToHouse=none\n",
        ))
        .unwrap();
        assert!(!rules.mind_control.mind_control_ignore_size);
        assert_eq!(
            rules.mind_control.mind_control_link_visible_to_house.bits(),
            crate::rules::phobos_shields::AffectedHouse::OWNER.bits()
                | crate::rules::phobos_shields::AffectedHouse::ALLIES.bits()
        );
        assert!(rules.mind_control.multi_mind_control_release_victim);
        let unit = rules.object("UNIT").unwrap();
        assert_eq!(unit.mind_control_range_limit, 384);
        assert_eq!(unit.mind_control_ignore_size, Some(true));
        assert_eq!(unit.mind_control_size, 3);
        assert_eq!(
            unit.mind_control_link_visible_to_house,
            Some(crate::rules::phobos_shields::AffectedHouse::ENEMIES)
        );
        assert_eq!(unit.multi_mind_control_release_victim, Some(false));
        assert!(rules.mind_control_ignore_size_for(unit));
        assert!(!rules.multi_mind_control_release_victim_for(unit));
        assert_eq!(
            rules.mind_control_link_visible_to_house_for(unit),
            crate::rules::phobos_shields::AffectedHouse::ENEMIES
        );

        assert_eq!(
            rules.mind_control_link_visible_to_house_for(rules.object("CLEAR").unwrap()),
            rules.mind_control.mind_control_link_visible_to_house
        );
        assert_eq!(rules.object("HEX").unwrap().mind_control_size, 10);
        assert_eq!(
            rules.object("BAD").unwrap().mind_control_size,
            1,
            "Parser<int> keeps the constructor default on rejected text"
        );

        let defaults = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=UNIT\n[UNIT]\n",
        ))
        .unwrap();
        assert!(defaults.mind_control.mind_control_ignore_size);
        assert_eq!(
            defaults.mind_control.mind_control_link_visible_to_house,
            crate::rules::phobos_shields::AffectedHouse::ALL
        );
        assert!(!defaults.mind_control.multi_mind_control_release_victim);
        let unit = defaults.object("UNIT").unwrap();
        assert_eq!(
            (unit.mind_control_range_limit, unit.mind_control_size),
            (0, 1)
        );
        assert!(defaults.mind_control_ignore_size_for(unit));
    }
}

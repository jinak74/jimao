use crate::rules::ini_parser::IniSection;

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub(crate) enum PrismForwardingMode {
    #[default]
    No,
    Yes,
    Forward,
    Attack,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct PrismForwardingRules {

    initialized: bool,
    mode: PrismForwardingMode,

    targets: Vec<String>,

    max_feeds: Option<i32>,

    max_chain_length: i32,

    max_network_size: Option<i32>,

    support_modifier: Option<i32>,

    damage_add: i32,

    intensity: i32,

    charge_delay: i32,

    to_allies: bool,

    break_support: bool,

    support_weapon_index: i32,
    elite_support_weapon_index: i32,
}

impl Default for PrismForwardingRules {
    fn default() -> Self {
        Self {
            initialized: false,
            mode: PrismForwardingMode::No,
            targets: Vec::new(),
            max_feeds: None,
            max_chain_length: 1,
            max_network_size: None,
            support_modifier: None,
            damage_add: 0,
            intensity: -2,
            charge_delay: 1,
            to_allies: false,
            break_support: false,
            support_weapon_index: -1,
            elite_support_weapon_index: -1,
        }
    }
}

impl PrismForwardingRules {

    pub(crate) fn read_pass(
        &mut self,
        section: &IniSection,
        type_id: &str,
        prism_type: Option<&str>,
        targets: Option<Vec<String>>,
    ) -> bool {
        let _ares = crate::rules::ares_switch::ares_reads();
        if !self.initialized {
            self.initialized = true;
            if prism_type == Some(type_id) {
                self.mode = PrismForwardingMode::Yes;
            }
            self.targets.push(type_id.to_owned());
        }

        self.mode = section.read_string_with("PrismForwarding", 2048, self.mode, |mode, value| {
            if value.eq_ignore_ascii_case("forward") {
                PrismForwardingMode::Forward
            } else if value.eq_ignore_ascii_case("attack") {
                PrismForwardingMode::Attack
            } else {
                match crate::rules::ini_value::read_bool_decision(value) {
                    Some(true) => PrismForwardingMode::Yes,
                    Some(false) => PrismForwardingMode::No,
                    None => mode,
                }
            }
        });
        if self.mode == PrismForwardingMode::No {
            return false;
        }

        if let Some(targets) = targets {
            self.targets = targets;
        }
        self.max_feeds = section.read_ares_nullable_int("PrismForwarding.MaxFeeds", self.max_feeds);
        self.max_chain_length =
            section.read_ares_int("PrismForwarding.MaxChainLength", self.max_chain_length);
        self.max_network_size =
            section.read_ares_nullable_int("PrismForwarding.MaxNetworkSize", self.max_network_size);
        self.support_modifier = section
            .read_ares_nullable_int("PrismForwarding.SupportModifier", self.support_modifier);
        self.damage_add = section.read_ares_int("PrismForwarding.DamageAdd", self.damage_add);
        self.to_allies = section.read_ares_bool("PrismForwarding.ToAllies", self.to_allies);
        self.break_support =
            section.read_ares_bool("PrismForwarding.BreakSupport", self.break_support);
        self.intensity = section.read_ares_int("PrismForwarding.Intensity", self.intensity);
        self.charge_delay = section.read_ares_int("PrismForwarding.ChargeDelay", self.charge_delay);
        if self.charge_delay < 1 {
            log::warn!(
                "{type_id} has an invalid PrismForwarding.ChargeDelay ({}), overriding to 1",
                self.charge_delay
            );
            self.charge_delay = 1;
        }
        true
    }

    pub(crate) fn support_weapon_index(&self, elite: bool) -> i32 {
        if elite {
            self.elite_support_weapon_index
        } else {
            self.support_weapon_index
        }
    }

    pub(crate) fn set_support_weapon_index(&mut self, elite: bool, index: i32) {
        if elite {
            self.elite_support_weapon_index = index;
        } else {
            self.support_weapon_index = index;
        }
    }

    pub(crate) fn can_attack(&self) -> bool {
        matches!(
            self.mode,
            PrismForwardingMode::Yes | PrismForwardingMode::Attack
        )
    }

    pub(crate) fn can_forward(&self) -> bool {
        matches!(
            self.mode,
            PrismForwardingMode::Yes | PrismForwardingMode::Forward
        )
    }

    pub(crate) fn targets(&self, target_type: &str) -> bool {
        self.targets
            .iter()
            .any(|target| target.eq_ignore_ascii_case(target_type))
    }

    pub(crate) fn max_feeds(&self, prism_support_max: i32) -> i32 {
        self.max_feeds.unwrap_or(prism_support_max)
    }

    pub(crate) fn max_network_size(&self, prism_support_max: i32) -> i32 {
        self.max_network_size.unwrap_or(prism_support_max)
    }

    pub(crate) fn max_chain_length(&self) -> i32 {
        self.max_chain_length
    }

    pub(crate) fn support_modifier(&self, prism_support_modifier: i32) -> i32 {
        self.support_modifier.unwrap_or(prism_support_modifier)
    }

    pub(crate) fn damage_add(&self) -> i32 {
        self.damage_add
    }

    pub(crate) fn intensity(&self) -> i32 {
        self.intensity
    }

    pub(crate) fn charge_delay(&self) -> i32 {
        self.charge_delay
    }

    pub(crate) fn to_allies(&self) -> bool {
        self.to_allies
    }

    pub(crate) fn break_support(&self) -> bool {
        self.break_support
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    #[test]
    fn prism_type_seeds_the_tower_and_disabled_towers_skip_the_keys() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let ini = IniFile::from_str(
            "[TWR]\nPrismForwarding.MaxFeeds=3\n\
             [OTHER]\nPrismForwarding.MaxFeeds=3\n\
             [FWD]\nPrismForwarding=Forward\nPrismForwarding.ChargeDelay=0\n\
             PrismForwarding.MaxNetworkSize=-1\nPrismForwarding.Intensity=x\n",
        );
        let mut tower = PrismForwardingRules::default();
        assert!(tower.read_pass(ini.section("TWR").unwrap(), "TWR", Some("TWR"), None));
        assert!(tower.can_attack() && tower.can_forward() && tower.targets("twr"));
        assert_eq!(tower.max_feeds(8), 3);
        let mut other = PrismForwardingRules::default();
        assert!(!other.read_pass(ini.section("OTHER").unwrap(), "OTHER", Some("TWR"), None));
        assert_eq!(other.max_feeds(8), 8);
        let mut forward = PrismForwardingRules::default();
        assert!(forward.read_pass(ini.section("FWD").unwrap(), "FWD", Some("TWR"), None));
        assert!(forward.can_forward() && !forward.can_attack());
        assert_eq!(forward.charge_delay(), 1);
        assert_eq!(forward.max_network_size(8), -1);
        assert_eq!(forward.intensity(), -2);
    }

    #[test]
    fn support_weapon_takes_a_free_slot_and_the_c4_warhead() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
        use crate::rules::ruleset::RuleSet;
        let mut layers = RulesLayerStack::new(IniFile::from_str(
            "[General]\nPrismType=TWR\n[BuildingTypes]\n0=TWR\n[Warheads]\n0=Super\n\
             [CombatDamage]\nC4Warhead=Super\n\
             [TWR]\nPrimary=SHOT\nPrismForwarding.SupportWeapon=SUP\n[SHOT]\nDamage=1\n",
        ));
        let rules = RuleSet::from_processed_rules(&layers.process().unwrap()).unwrap();
        let tower = rules.object("TWR").unwrap();
        let prism = tower.building_type_ext().prism_forwarding();
        assert_eq!(prism.support_weapon_index(false), 2);
        assert_eq!(prism.support_weapon_index(true), -1);
        assert_eq!(tower.weapon_at(2), Some("SUP"));
        let support = rules.weapon("SUP").unwrap();
        assert!(support.never_use);
        assert_eq!(support.warhead, None);
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str("[TWR]\nPrismForwarding.SupportWeapon=SUP\n"),
        );
        let rules = RuleSet::from_processed_rules(&layers.process().unwrap()).unwrap();
        let tower = rules.object("TWR").unwrap();
        assert_eq!(
            tower
                .building_type_ext()
                .prism_forwarding()
                .support_weapon_index(false),
            2
        );
        assert_eq!(tower.weapon_at(3), None);
        assert_eq!(
            rules.weapon("SUP").unwrap().warhead.as_deref(),
            Some("Super")
        );
    }
}

use crate::{
    rules::{ini_parser::IniSection, object_type::ObjectType},
    util::native_x87::NativeF32Bits,
};

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct InfiltrationTypeRules {

    pub(crate) custom: bool,

    pub(crate) reveal_production: bool,

    pub(crate) reset_super_weapons: bool,

    pub(crate) reset_radar: bool,

    pub(crate) reveal_radar: bool,

    pub(crate) keep_radar: bool,

    pub(crate) unit_veterancy: bool,

    pub(crate) infantry_veterancy: bool,

    pub(crate) vehicle_veterancy: bool,

    pub(crate) naval_veterancy: bool,

    pub(crate) aircraft_veterancy: bool,

    pub(crate) building_veterancy: bool,

    pub(crate) undo_reverse_engineer: bool,

    pub(crate) super_weapon_permanent: bool,

    pub(crate) super_weapon: Option<String>,

    pub(crate) stolen_tech: u32,

    pub(crate) stolen_money_amount: i32,

    pub(crate) stolen_money_percentage: NativeF32Bits,

    pub(crate) power_outage_duration: i32,

    pub(crate) sabotage_delay: i32,

    pub(crate) immune_to_saboteurs: Option<bool>,
}

impl Default for InfiltrationTypeRules {
    fn default() -> Self {
        Self {
            custom: false,
            reveal_production: false,
            reset_super_weapons: false,
            reset_radar: false,
            reveal_radar: false,
            keep_radar: false,
            unit_veterancy: false,
            infantry_veterancy: false,
            vehicle_veterancy: false,
            naval_veterancy: false,
            aircraft_veterancy: false,
            building_veterancy: false,
            undo_reverse_engineer: false,
            super_weapon_permanent: false,
            super_weapon: None,
            stolen_tech: 0,
            stolen_money_amount: 0,
            stolen_money_percentage: NativeF32Bits::POSITIVE_ZERO,
            power_outage_duration: 0,
            sabotage_delay: 0,
            immune_to_saboteurs: None,
        }
    }
}

impl InfiltrationTypeRules {

    pub(crate) fn read_pass(&mut self, section: &IniSection, super_weapon: Option<Option<String>>) {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.custom = section.read_ares_bool("SpyEffect.Custom", self.custom);
        self.reveal_production =
            section.read_ares_bool("SpyEffect.RevealProduction", self.reveal_production);
        self.reset_super_weapons =
            section.read_ares_bool("SpyEffect.ResetSuperweapons", self.reset_super_weapons);
        self.reset_radar = section.read_ares_bool("SpyEffect.ResetRadar", self.reset_radar);
        self.reveal_radar = section.read_ares_bool("SpyEffect.RevealRadar", self.reveal_radar);
        self.keep_radar = section.read_ares_bool("SpyEffect.KeepRadar", self.keep_radar);
        self.unit_veterancy =
            section.read_ares_bool("SpyEffect.UnitVeterancy", self.unit_veterancy);
        self.infantry_veterancy =
            section.read_ares_bool("SpyEffect.InfantryVeterancy", self.infantry_veterancy);
        self.vehicle_veterancy =
            section.read_ares_bool("SpyEffect.VehicleVeterancy", self.vehicle_veterancy);
        self.naval_veterancy =
            section.read_ares_bool("SpyEffect.NavalVeterancy", self.naval_veterancy);
        self.aircraft_veterancy =
            section.read_ares_bool("SpyEffect.AircraftVeterancy", self.aircraft_veterancy);
        self.building_veterancy =
            section.read_ares_bool("SpyEffect.BuildingVeterancy", self.building_veterancy);
        self.power_outage_duration =
            section.read_ares_int("SpyEffect.PowerOutageDuration", self.power_outage_duration);
        self.sabotage_delay = section.read_ares_int("SpyEffect.SabotageDelay", self.sabotage_delay);
        self.stolen_money_amount =
            section.read_ares_int("SpyEffect.StolenMoneyAmount", self.stolen_money_amount);

        self.stolen_money_percentage = section.read_ares_float_bits(
            "SpyEffect.StolenMoneyPercentage",
            self.stolen_money_percentage,
        );
        self.undo_reverse_engineer =
            section.read_ares_bool("SpyEffect.UndoReverseEngineer", self.undo_reverse_engineer);
        if let Some(super_weapon) = super_weapon {
            self.super_weapon = super_weapon;
        }
        self.super_weapon_permanent = section.read_ares_bool(
            "SpyEffect.SuperWeaponPermanent",
            self.super_weapon_permanent,
        );

        if let Some(indexes) = section.read_ares_int_list("SpyEffect.StolenTechIndex")
            && !indexes.is_empty()
        {
            self.stolen_tech = indexes
                .into_iter()
                .filter_map(|index| u32::try_from(index).ok().filter(|&index| index < 32))
                .fold(0, |bits, index| bits | 1 << index);
        }

        self.immune_to_saboteurs =
            section.read_ares_nullable_bool("ImmuneToSaboteurs", self.immune_to_saboteurs);
    }

    pub(crate) fn sabotagable(&self, building: &ObjectType) -> bool {
        let civilian_occupiable = building.can_be_occupied && building.tech_level == -1;
        let default_immune = civilian_occupiable || !building.can_c4;
        !self.immune_to_saboteurs.unwrap_or(default_immune)
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};

    #[test]
    fn spy_effect_keys_read_as_the_dll_reads_them() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[SuperWeaponTypes]\n0=SW1\n[SW1]\nType=MultiMissile\n\
             [BuildingTypes]\n0=BANK\n1=HUT\n2=BARREL\n3=SAFE\n\
             [BANK]\nSpyEffect.Custom=yes\nSpyEffect.StolenMoneyPercentage=25%\n\
             SpyEffect.SuperWeapon=SW1\nSpyEffect.SabotageDelay=$90\n\
             SpyEffect.PowerOutageDuration=junk\n\
             [HUT]\nCanBeOccupied=yes\nTechLevel=-1\nSpyEffect.SuperWeapon=NOPE\n\
             [BARREL]\nCanC4=no\n[SAFE]\nCanC4=no\nImmuneToSaboteurs=no\n",
        ))
        .unwrap();
        let bank = rules.object("BANK").unwrap();
        let spy = bank.infiltration_rules();
        assert!(spy.custom);
        assert_eq!(f32::from_bits(spy.stolen_money_percentage.bits()), 0.25);
        assert_eq!(spy.super_weapon.as_deref(), Some("SW1"));
        assert_eq!(spy.sabotage_delay, 90);
        assert_eq!(spy.power_outage_duration, 0, "invalid keeps the default");
        assert!(spy.sabotagable(bank));
        let hut = rules.object("HUT").unwrap();
        assert_eq!(hut.infiltration_rules().super_weapon, None);
        assert!(
            !hut.infiltration_rules().sabotagable(hut),
            "civilian occupiable"
        );
        let barrel = rules.object("BARREL").unwrap();
        assert!(!barrel.infiltration_rules().sabotagable(barrel));
        let safe = rules.object("SAFE").unwrap();
        assert!(
            safe.infiltration_rules().sabotagable(safe),
            "explicitly not immune"
        );
    }
}

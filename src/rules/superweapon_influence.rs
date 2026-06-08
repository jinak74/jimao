use crate::rules::superweapon_type::TechnoTypeReference;

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct SuperWeaponInfluence {
    pub(crate) designators: Vec<TechnoTypeReference>,
    pub(crate) any_designator: bool,
    pub(crate) inhibitors: Vec<TechnoTypeReference>,
    pub(crate) any_inhibitor: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct TechnoSuperWeaponRules {

    pub(crate) hunter_seeker_ignore: bool,
    pub(crate) designator_range: Option<i32>,
    pub(crate) inhibitor_range: Option<i32>,
    #[serde(default)]
    pub(crate) chronoshift: ChronoshiftRules,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct ChronoshiftRules {
    pub(crate) allow: bool,
    pub(crate) is_vehicle: bool,
    pub(crate) crushable: bool,
}

impl Default for ChronoshiftRules {
    fn default() -> Self {
        Self {
            allow: true,
            is_vehicle: false,
            crushable: true,
        }
    }
}

impl TechnoSuperWeaponRules {
    pub(crate) fn read_pass(&mut self, section: &crate::rules::ini_parser::IniSection) {

        self.hunter_seeker_ignore =
            section.read_ares_bool("HunterSeeker.Ignore", self.hunter_seeker_ignore);
        self.designator_range =
            section.read_ares_nullable_int("DesignatorRange", self.designator_range);
        self.inhibitor_range =
            section.read_ares_nullable_int("InhibitorRange", self.inhibitor_range);
        let chronoshift = &mut self.chronoshift;
        chronoshift.allow = section.read_ares_bool("Chronoshift.Allow", chronoshift.allow);
        chronoshift.is_vehicle =
            section.read_ares_bool("Chronoshift.IsVehicle", chronoshift.is_vehicle);
        chronoshift.crushable =
            section.read_ares_bool("Chronoshift.Crushable", chronoshift.crushable);
    }
}

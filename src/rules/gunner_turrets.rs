use crate::rules::ini_parser::IniSection;
use crate::rules::object_type::{ObjectCategory, WEAPON_SLOT_COUNT};

const IFV_TURRET_READS: [(&str, &str, i32); 17] = [
    ("NormalTurretIndex", "NormalTurretWeapon", 0),
    ("RepairTurretIndex", "RepairTurretWeapon", 1),
    ("MachineGunTurretIndex", "MachineGunTurretWeapon", 2),
    ("FlakTurretIndex", "FlakTurretWeapon", 3),
    ("PistolTurretIndex", "PistolTurretWeapon", 0),
    ("SniperTurretIndex", "SniperTurretWeapon", 0),
    ("ShockTurretIndex", "ShockTurretWeapon", 0),
    ("ExplodeTurretIndex", "ExplodeTurretWeapon", 0),
    ("BrainBlastTurretIndex", "BrainBlastTurretWeapon", 0),
    ("RadCannonTurretIndex", "RadCannonTurretWeapon", 0),
    ("ChronoTurretIndex", "ChronoTurretWeapon", 0),
    (
        "TerroristExplodeTurretIndex",
        "TerroristExplodeTurretWeapon",
        0,
    ),
    ("CowTurretIndex", "CowTurretWeapon", 0),
    ("InitiateTurretIndex", "InitiateTurretWeapon", 0),
    ("VirusTurretIndex", "VirusTurretWeapon", 0),
    ("YuriPrimeTurretIndex", "YuriPrimeTurretWeapon", 0),
    ("GuardianTurretIndex", "GuardianTurretWeapon", 0),
];

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GunnerTurrets {
    gunner: bool,
    charge_turret: bool,
    turrets: [i32; WEAPON_SLOT_COUNT],

    extra_turrets: Vec<i32>,
    ui_names: Vec<Option<String>>,
}

impl Default for GunnerTurrets {
    fn default() -> Self {
        Self {
            gunner: false,
            charge_turret: false,
            turrets: [-1; WEAPON_SLOT_COUNT],
            extra_turrets: Vec::new(),
            ui_names: Vec::new(),
        }
    }
}

impl GunnerTurrets {
    pub(crate) fn apply_pass(
        &mut self,
        id: &str,
        section: &IniSection,
        category: ObjectCategory,
        weapon_count: i32,
    ) {

        self.gunner = section.read_bool("Gunner", self.gunner);
        self.charge_turret = section.read_bool("IsChargeTurret", self.charge_turret);
        if crate::rules::ares_switch::ares_way() {

            if category == ObjectCategory::Vehicle && self.gunner {
                self.read_ares_mapping(section, weapon_count);
            }
            return;
        }
        if category != ObjectCategory::Vehicle || !id.eq_ignore_ascii_case("FV") {
            return;
        }
        for (index_key, weapon_key, default_index) in IFV_TURRET_READS {
            let turret = section.read_int(index_key, default_index);
            let weapon = section.read_int(weapon_key, -1);
            if weapon == -1 {
                self.charge_turret = turret as u8 != 0;
            } else if let Some(entry) = usize::try_from(weapon)
                .ok()
                .and_then(|weapon| self.turrets.get_mut(weapon))
            {
                *entry = turret;
            }
        }
    }

    pub(crate) fn prepare_numbered_read(&mut self, weapon_count: i32) {
        let extra = usize::try_from(weapon_count)
            .unwrap_or(0)
            .saturating_sub(WEAPON_SLOT_COUNT);
        self.extra_turrets.resize(extra, -1);
        self.ui_names.resize(extra, None);
    }

    fn read_ares_mapping(&mut self, section: &IniSection, weapon_count: i32) {
        let _ares = crate::rules::ares_switch::ares_reads();
        let count = usize::try_from(weapon_count).unwrap_or(0);
        self.extra_turrets
            .resize(count.saturating_sub(WEAPON_SLOT_COUNT), -1);
        self.ui_names.resize(count, None);

        for (index_key, weapon_key, default_index) in IFV_TURRET_READS {
            let weapon =
                crate::rules::ares_switch::not_ares_read(|| section.read_ares_int(weapon_key, -1));
            if weapon < 0 {
                continue;
            }
            let turret = crate::rules::ares_switch::not_ares_read(|| {
                section.read_ares_int(index_key, default_index)
            });
            if turret >= 0 {
                self.set_turret(weapon as usize, turret);
            }
        }
        for slot in 0..count {

            if let Some(turret) =
                section.read_ares_nullable_int(&format!("WeaponTurretIndex{}", slot + 1), None)
                && turret >= 0
            {
                self.set_turret(slot, turret);
            }

            if let Some(label) = section.read_name(&format!("WeaponUIName{}", slot + 1), 2048) {
                self.ui_names[slot] =
                    Some(crate::rules::ini_value::truncate_native_bytes(label, 31).to_owned());
            }
        }
    }

    fn set_turret(&mut self, slot: usize, turret: i32) {
        let entry = if slot < WEAPON_SLOT_COUNT {
            self.turrets.get_mut(slot)
        } else {
            self.extra_turrets.get_mut(slot - WEAPON_SLOT_COUNT)
        };
        if let Some(entry) = entry {
            *entry = turret;
        }
    }

    pub fn is_gunner(&self) -> bool {
        self.gunner
    }

    pub fn weapon_ui_name(&self, weapon: i32) -> Option<&str> {
        self.ui_names
            .get(usize::try_from(weapon).ok()?)
            .and_then(Option::as_deref)
    }

    pub fn is_charge_turret(&self) -> bool {
        self.charge_turret
    }

    pub fn turret_for_weapon(&self, weapon: i32) -> i32 {
        let Some(slot) = usize::try_from(weapon).ok() else {
            return -1;
        };
        let turret = self.turrets.get(slot);
        let turret =
            turret.or_else(|| self.extra_turrets.get(slot.checked_sub(WEAPON_SLOT_COUNT)?));
        turret.copied().unwrap_or(-1)
    }
}

impl std::hash::Hash for GunnerTurrets {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::hash::Hash::hash(&self.gunner, state);
        std::hash::Hash::hash(&self.charge_turret, state);
        std::hash::Hash::hash(&self.turrets, state);

        if !self.extra_turrets.is_empty() {
            std::hash::Hash::hash(&self.extra_turrets, state);
        }
    }
}

#[cfg(all(test, tests_rules_a_n))]
#[path = "gunner_turret_rules_tests.rs"]
mod tests;

#[cfg(all(test, tests_rules_a_n))]
#[path = "ares_gunner_tests.rs"]
mod extended_tests;

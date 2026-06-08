use crate::rules::ares_techno_type::Resolved;
use crate::rules::ini_parser::{IniFile, IniSection};
use crate::util::native_x87::NativeF64Bits;

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct TiberiumExtRules {

    damage: Option<i32>,

    warhead: Option<Option<String>>,

    heal_step: Option<i32>,
    heal_istep: Option<i32>,
    heal_ustep: Option<i32>,

    heal_delay: Option<NativeF64Bits>,

    explosion_warhead: Option<Option<String>>,
    explosion_damage: Option<i32>,

    debris_chance: i32,
}

impl Default for TiberiumExtRules {
    fn default() -> Self {
        Self {
            damage: None,
            warhead: None,
            heal_step: None,
            heal_istep: None,
            heal_ustep: None,
            heal_delay: None,
            explosion_warhead: None,
            explosion_damage: None,
            debris_chance: 33,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HealStepKind {
    Infantry,
    Unit,
    Other,
}

impl TiberiumExtRules {

    pub(crate) fn read_pass(&mut self, section: &IniSection, resolve: impl Fn(&str) -> Resolved) {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.damage = section.read_ares_nullable_int("Damage", self.damage);
        if let Some(warhead) = resolve("Warhead") {
            self.warhead = Some(warhead);
        }
        self.heal_step = section.read_ares_nullable_int("Heal.Step", self.heal_step);
        self.heal_istep = section.read_ares_nullable_int("Heal.IStep", self.heal_istep);
        self.heal_ustep = section.read_ares_nullable_int("Heal.UStep", self.heal_ustep);
        self.heal_delay = section.read_ares_nullable_double_bits("Heal.Delay", self.heal_delay);
        if let Some(warhead) = resolve("ExplosionWarhead") {
            self.explosion_warhead = Some(warhead);
        }
        self.explosion_damage =
            section.read_ares_nullable_int("ExplosionDamage", self.explosion_damage);
        self.debris_chance = section.read_ares_int("Debris.Chance", self.debris_chance);
    }

    pub(crate) fn damage(&self, power: i32) -> i32 {
        self.damage.unwrap_or((power / 10).max(1))
    }

    pub(crate) fn warhead<'a>(&'a self, c4: Option<&'a str>) -> Option<&'a str> {
        match &self.warhead {
            Some(warhead) => warhead.as_deref(),
            None => c4,
        }
    }

    pub(crate) fn heal_step(&self, kind: HealStepKind, repair_step: i32) -> i32 {
        match kind {
            HealStepKind::Infantry => self.heal_istep,
            HealStepKind::Unit => self.heal_ustep,
            HealStepKind::Other => self.heal_step,
        }
        .unwrap_or(repair_step)
    }

    pub(crate) fn heal_delay(&self, rules_minutes: f64) -> f64 {
        self.heal_delay
            .map_or(rules_minutes, |bits| f64::from_bits(bits.bits()))
    }

    pub(crate) fn explosion_warhead<'a>(&'a self, c4: Option<&'a str>) -> Option<&'a str> {
        match &self.explosion_warhead {
            Some(warhead) => warhead.as_deref(),
            None => c4,
        }
    }

    pub(crate) fn explosion_damage(&self, rules_damage: i32) -> i32 {
        self.explosion_damage.unwrap_or(rules_damage)
    }

    pub(crate) fn debris_chance(&self) -> i32 {
        self.debris_chance
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct TiberiumGlobalRules {

    damage_enabled: bool,
    heal_enabled: bool,

    explosive_warhead: Option<String>,

    explosive_anim: Option<String>,

    overlay_explode_threshold: i32,
}

impl TiberiumGlobalRules {

    pub(crate) fn read_before_type_data(
        &mut self,
        pass: &IniFile,
        resolve: impl Fn(&IniSection, &str, bool) -> Resolved,
    ) {
        let _ares = crate::rules::ares_switch::ares_reads();
        if let Some(general) = pass.section("General") {
            self.damage_enabled =
                general.read_ares_bool("TiberiumDamageEnabled", self.damage_enabled);
            self.heal_enabled = general.read_ares_bool("TiberiumHealEnabled", self.heal_enabled);
        }
        if let Some(found) = pass
            .section("CombatDamage")
            .and_then(|section| resolve(section, "TiberiumExplosiveWarhead", true))
        {
            self.explosive_warhead = found;
        }
        if let Some(found) = pass
            .section("AudioVisual")
            .and_then(|section| resolve(section, "TiberiumExplosiveAnim", false))
        {
            self.explosive_anim = found;
        }
        if let Some(general) = pass.section("General") {
            self.overlay_explode_threshold =
                general.read_ares_int("OverlayExplodeThreshold", self.overlay_explode_threshold);
        }
    }

    pub(crate) fn damage_enabled(&self) -> bool {
        self.damage_enabled
    }

    pub(crate) fn heal_enabled(&self) -> bool {
        self.heal_enabled
    }

    pub(crate) fn explosive_warhead(&self) -> Option<&str> {
        self.explosive_warhead.as_deref()
    }

    pub(crate) fn explosive_anim(&self) -> Option<&str> {
        self.explosive_anim.as_deref()
    }

    pub(crate) fn overlay_explodes(&self, damage: i32) -> bool {
        damage >= self.overlay_explode_threshold
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct TiberiumTechnoRules {

    tiberium_proof: Option<bool>,
    tiberium_remains: Option<bool>,

    tiberium_spill: bool,

    tiberium_transmogrify: Option<i32>,

    refinery_use_storage: bool,

    harvester_long_scan: Option<i32>,
    harvester_short_scan: Option<i32>,
    harvester_scan_correction: Option<i32>,

    harvester_too_far_distance: Option<i32>,
    harvester_kick_delay: Option<i32>,
}

impl TiberiumTechnoRules {

    pub(crate) fn read_pass(&mut self, section: &IniSection) {
        let _ares = crate::rules::ares_switch::ares_reads();

        self.tiberium_proof = crate::rules::ares_switch::not_ares_read(|| {
            section.read_ares_nullable_bool("TiberiumProof", self.tiberium_proof)
        });
        self.tiberium_remains =
            section.read_ares_nullable_bool("TiberiumRemains", self.tiberium_remains);
        self.tiberium_spill = section.read_ares_bool("TiberiumSpill", self.tiberium_spill);
        self.tiberium_transmogrify =
            section.read_ares_nullable_int("TiberiumTransmogrify", self.tiberium_transmogrify);
        self.refinery_use_storage =
            section.read_ares_bool("Refinery.UseStorage", self.refinery_use_storage);
        self.harvester_long_scan =
            section.read_ares_nullable_leptons("Harvester.LongScan", self.harvester_long_scan);
        self.harvester_short_scan =
            section.read_ares_nullable_leptons("Harvester.ShortScan", self.harvester_short_scan);
        self.harvester_scan_correction = section
            .read_ares_nullable_leptons("Harvester.ScanCorrection", self.harvester_scan_correction);
        self.harvester_too_far_distance = section
            .read_ares_nullable_int("Harvester.TooFarDistance", self.harvester_too_far_distance);
        self.harvester_kick_delay =
            section.read_ares_nullable_int("Harvester.KickDelay", self.harvester_kick_delay);
    }

    pub(crate) fn tiberium_proof(&self, default: bool) -> bool {
        self.tiberium_proof.unwrap_or(default)
    }

    pub(crate) fn tiberium_remains(&self, default: bool) -> bool {
        self.tiberium_remains.unwrap_or(default)
    }

    pub(crate) fn tiberium_spill(&self) -> bool {
        self.tiberium_spill
    }

    pub(crate) fn tiberium_transmogrify(&self, rules_chance: i32) -> i32 {
        self.tiberium_transmogrify.unwrap_or(rules_chance)
    }

    pub(crate) fn refinery_use_storage(&self) -> bool {
        self.refinery_use_storage
    }

    pub(crate) fn harvester_long_scan(&self, rules_leptons: i32) -> i32 {
        self.harvester_long_scan.unwrap_or(rules_leptons)
    }

    pub(crate) fn harvester_short_scan(&self, rules_leptons: i32) -> i32 {
        self.harvester_short_scan.unwrap_or(rules_leptons)
    }

    pub(crate) fn harvester_scan_correction(&self, rules_leptons: i32) -> i32 {
        self.harvester_scan_correction.unwrap_or(rules_leptons)
    }

    pub(crate) fn harvester_too_far_distance(&self, rules_cells: i32) -> i32 {
        self.harvester_too_far_distance.unwrap_or(rules_cells)
    }

    pub(crate) fn harvester_kick_delay(&self, rules_frames: i32) -> i32 {
        self.harvester_kick_delay.unwrap_or(rules_frames)
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;

    #[test]
    fn tiberium_ext_reads_retain_and_fall_back_like_the_getters() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let mut ext = TiberiumExtRules::default();
        assert_eq!(ext.damage(25), 2);
        assert_eq!(ext.damage(5), 1);
        assert_eq!(ext.warhead(Some("Super")), Some("Super"));
        assert_eq!(ext.debris_chance(), 33);
        let first = IniFile::from_str(
            "[Riparius]\nDamage=7\nWarhead=none\nHeal.IStep=4\nDebris.Chance=50\n",
        );
        ext.read_pass(first.section("Riparius").unwrap(), |key| {
            (key == "Warhead").then_some(None)
        });
        let second = IniFile::from_str("[Riparius]\nDamage=bad\nDebris.Chance=x\n");
        ext.read_pass(second.section("Riparius").unwrap(), |_| None);
        assert_eq!(ext.damage(25), 7);
        assert_eq!(ext.warhead(Some("Super")), None);
        assert_eq!(ext.heal_step(HealStepKind::Infantry, 8), 4);
        assert_eq!(ext.heal_step(HealStepKind::Unit, 8), 8);
        assert_eq!(ext.explosion_warhead(Some("Super")), Some("Super"));
        assert_eq!(ext.debris_chance(), 50);
    }
}

use crate::rules::ini_parser::IniFile;
use std::hash::Hash;

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresGlobalControls {
    pub(super) phase: i32,

    #[serde(default)]
    pub(super) hunter_seeker_buildings: Vec<String>,
    pub(super) allow_bypass_build_limit: [bool; 3],

    pub(super) emp_ai_recover_mission: Option<crate::rules::mission_data::MissionType>,

    #[serde(default = "AresGlobalControls::default_type_select_use_deploy")]
    pub(super) type_select_use_deploy: bool,

    #[serde(default = "AresGlobalControls::default_chrono_infantry_crush")]
    pub(super) chrono_infantry_crush: bool,

    #[serde(default = "AresGlobalControls::default_random_crate_money")]
    pub(super) random_crate_money: i32,

    #[serde(default = "AresGlobalControls::default_repair_stop_on_insufficient_funds")]
    pub(super) repair_stop_on_insufficient_funds: bool,
    #[serde(default)]
    pub(super) bounty: crate::rules::ares_bounty::BountyGlobalRules,
    #[serde(default)]
    pub(super) cloak_power: crate::rules::ares_cloak_power::CloakPowerGlobalRules,
    #[serde(default)]
    pub(super) warhead: crate::rules::ares_warhead::WarheadGlobalRules,
    #[serde(default)]
    pub(super) veterancy: crate::rules::ares_veterancy::VeterancyGlobalRules,
    #[serde(default)]
    pub(super) techno_combat: crate::rules::ares_techno_type::TechnoCombatGlobalRules,
    #[serde(default)]
    pub(super) building: crate::rules::ares_building_type::BuildingGlobalRules,
    #[serde(default)]
    pub(super) tiberium: crate::rules::ares_tiberium::TiberiumGlobalRules,
    #[serde(default)]
    pub(super) drop_pod: crate::rules::superweapon_type::AresDropPodGlobalRules,
    #[serde(default)]
    pub(super) firestorm: crate::rules::ares_firestorm::FirestormGlobalRules,
    #[serde(default)]
    pub(super) general: AresGeneralRules,
    #[serde(default)]
    pub(super) forest_fire: crate::rules::terrain_object_type::ForestFireRules,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresGeneralRules {

    pub(super) infantry_electrocuted: Option<String>,

    pub(super) can_make_stuff_up: bool,

    enemy_insignia: bool,

    pub(super) enemy_wrench: bool,

    pub(super) team_retaliate: bool,

    pub(super) hunter_seeker: [i32; 5],

    pub(super) message_silos_needed: String,

    pub(super) disk_laser_anim_enabled: bool,

    pub(super) units_unsellable: bool,

    pub(super) start_in_multiplayer_unit_cost: Option<i32>,

    pub(super) ai_friendly_distance: Option<i32>,
}

impl Default for AresGeneralRules {
    fn default() -> Self {
        Self {
            infantry_electrocuted: None,
            can_make_stuff_up: false,
            enemy_insignia: true,
            enemy_wrench: true,
            team_retaliate: false,
            hunter_seeker: [0; 5],
            message_silos_needed: String::new(),
            disk_laser_anim_enabled: false,
            units_unsellable: false,
            start_in_multiplayer_unit_cost: None,
            ai_friendly_distance: None,
        }
    }
}

impl AresGeneralRules {

    pub(super) fn read_before_type_data(&mut self, pass: &IniFile) {
        let _ares = crate::rules::ares_switch::ares_reads();
        if let Some(general) = pass.section("General") {
            self.can_make_stuff_up =
                general.read_ares_bool("CanMakeStuffUp", self.can_make_stuff_up);

            self.enemy_insignia = general.read_ares_bool("EnemyInsignia", self.enemy_insignia);
            self.team_retaliate = general.read_ares_bool("TeamRetaliate", self.team_retaliate);
            self.message_silos_needed =
                general.read_ares_csf_label("Message.SilosNeeded", &self.message_silos_needed);
        }
        if let Some(audio_visual) = pass.section("AudioVisual") {
            self.disk_laser_anim_enabled =
                audio_visual.read_ares_bool("DiskLaserAnimEnabled", self.disk_laser_anim_enabled);
        }
        if let Some(general) = pass.section("General") {
            self.units_unsellable =
                general.read_ares_bool("UnitsUnsellable", self.units_unsellable);
            self.start_in_multiplayer_unit_cost = general.read_ares_nullable_int(
                "StartInMultiplayerUnitCost",
                self.start_in_multiplayer_unit_cost,
            );
            self.ai_friendly_distance =
                general.read_ares_nullable_int("AIFriendlyDistance", self.ai_friendly_distance);
        }
    }

    pub(super) fn read_after_type_data(
        &mut self,
        pass: &IniFile,
        electrocuted: Option<Option<String>>,
    ) {
        let _ares = crate::rules::ares_switch::ares_reads();
        if let Some(anim) = electrocuted {
            self.infantry_electrocuted = anim;
        }
        let Some(general) = pass.section("General") else {
            return;
        };
        self.enemy_wrench = general.read_ares_bool("EnemyWrench", self.enemy_wrench);
        for (slot, key) in [
            "HunterSeekerDetonateProximity",
            "HunterSeekerDescendProximity",
            "HunterSeekerAscentSpeed",
            "HunterSeekerDescentSpeed",
            "HunterSeekerEmergeSpeed",
        ]
        .into_iter()
        .enumerate()
        {

            self.hunter_seeker[slot] = crate::rules::ares_switch::not_ares_read(|| {
                general.read_ares_int(key, self.hunter_seeker[slot])
            });
        }
    }

    pub(crate) fn infantry_electrocuted(&self) -> Option<&str> {
        self.infantry_electrocuted.as_deref()
    }

    pub(crate) fn can_make_stuff_up(&self) -> bool {
        self.can_make_stuff_up
    }

    pub(crate) fn team_retaliate(&self) -> bool {
        self.team_retaliate
    }

    pub(crate) fn enemy_wrench(&self) -> bool {
        self.enemy_wrench
    }

    pub(crate) fn enemy_insignia(&self) -> bool {
        self.enemy_insignia
    }

    pub(crate) fn disk_laser_anim_enabled(&self) -> bool {
        self.disk_laser_anim_enabled
    }

    pub(crate) fn units_unsellable(&self) -> bool {
        self.units_unsellable
    }

    pub(crate) fn hunter_seeker_speeds(&self) -> [i32; 5] {
        self.hunter_seeker
    }

    pub(crate) fn start_in_multiplayer_unit_cost(&self) -> Option<i32> {
        self.start_in_multiplayer_unit_cost
    }

    pub(crate) fn ai_friendly_distance(&self, ai_safe_distance: i32) -> i32 {
        self.ai_friendly_distance.unwrap_or(ai_safe_distance)
    }
}

impl Default for AresGlobalControls {
    fn default() -> Self {
        Self {
            phase: 0,
            hunter_seeker_buildings: Vec::new(),
            allow_bypass_build_limit: [false; 3],
            emp_ai_recover_mission: None,
            type_select_use_deploy: Self::default_type_select_use_deploy(),
            chrono_infantry_crush: Self::default_chrono_infantry_crush(),
            random_crate_money: Self::default_random_crate_money(),
            repair_stop_on_insufficient_funds: Self::default_repair_stop_on_insufficient_funds(),
            bounty: Default::default(),
            cloak_power: Default::default(),
            warhead: Default::default(),
            veterancy: Default::default(),
            techno_combat: Default::default(),
            building: Default::default(),
            tiberium: Default::default(),
            drop_pod: Default::default(),
            firestorm: Default::default(),
            general: Default::default(),
            forest_fire: Default::default(),
        }
    }
}

impl AresGlobalControls {
    pub(crate) fn warhead(&self) -> &crate::rules::ares_warhead::WarheadGlobalRules {
        &self.warhead
    }

    pub(crate) fn building(&self) -> &crate::rules::ares_building_type::BuildingGlobalRules {
        &self.building
    }

    pub(crate) fn tiberium(&self) -> &crate::rules::ares_tiberium::TiberiumGlobalRules {
        &self.tiberium
    }

    pub(crate) fn firestorm(&self) -> &crate::rules::ares_firestorm::FirestormGlobalRules {
        &self.firestorm
    }

    pub(crate) fn general(&self) -> &AresGeneralRules {
        &self.general
    }

    pub(crate) fn forest_fire(&self) -> &crate::rules::terrain_object_type::ForestFireRules {
        &self.forest_fire
    }

    pub(crate) fn drop_pod(&self) -> &crate::rules::superweapon_type::AresDropPodGlobalRules {
        &self.drop_pod
    }

    const fn default_type_select_use_deploy() -> bool {
        true
    }

    pub(crate) fn type_select_use_deploy(&self) -> bool {
        self.type_select_use_deploy
    }

    const fn default_chrono_infantry_crush() -> bool {
        true
    }

    pub(crate) fn chrono_infantry_crush(&self) -> bool {
        self.chrono_infantry_crush
    }

    const fn default_random_crate_money() -> i32 {
        900
    }

    pub(crate) fn random_crate_money(&self) -> i32 {
        self.random_crate_money
    }

    const fn default_repair_stop_on_insufficient_funds() -> bool {
        true
    }

    pub(crate) fn repair_stop_on_insufficient_funds(&self) -> bool {
        self.repair_stop_on_insufficient_funds
    }

    pub(crate) fn bounty(&self) -> &crate::rules::ares_bounty::BountyGlobalRules {
        &self.bounty
    }

    pub(crate) fn hunter_seeker_buildings(&self) -> &[String] {
        &self.hunter_seeker_buildings
    }

    pub(crate) fn cloak_power(&self) -> &crate::rules::ares_cloak_power::CloakPowerGlobalRules {
        &self.cloak_power
    }

    pub(crate) fn veterancy(&self) -> &crate::rules::ares_veterancy::VeterancyGlobalRules {
        &self.veterancy
    }

    pub(crate) fn techno_combat(&self) -> &crate::rules::ares_techno_type::TechnoCombatGlobalRules {
        &self.techno_combat
    }

    pub(crate) fn ai_bypasses_build_limit(&self, difficulty_index: usize) -> bool {
        self.allow_bypass_build_limit
            .get(difficulty_index)
            .copied()
            .unwrap_or(false)
    }

    pub(crate) fn emp_ai_recover_mission(&self) -> Option<crate::rules::mission_data::MissionType> {
        self.emp_ai_recover_mission
    }

    pub(super) fn read_before_type_data(&mut self, pass: &IniFile) {
        let _ares = crate::rules::ares_switch::ares_reads();

        if let Some(section) = pass.section("General") {
            self.type_select_use_deploy =
                section.read_ares_bool("TypeSelectUseDeploy", self.type_select_use_deploy);
            self.chrono_infantry_crush =
                section.read_ares_bool("ChronoInfantryCrush", self.chrono_infantry_crush);

            self.repair_stop_on_insufficient_funds = section.read_ares_bool(
                "RepairStopOnInsufficientFunds",
                self.repair_stop_on_insufficient_funds,
            );
        }

        if let Some(section) = pass.section("CrateRules") {
            self.random_crate_money =
                section.read_ares_int("RandomCrateMoney", self.random_crate_money);
        }
        self.bounty.read_before_type_data(pass);

        self.cloak_power.read_before_type_data(pass);

        self.warhead.read_before_type_data(pass);

        self.veterancy.read_before_type_data(pass);

        self.techno_combat.read_before_type_data(pass);

        self.building.read_before_type_data(pass);

        self.general.read_before_type_data(pass);
        if let Some(mission) = pass
            .section("CombatDamage")
            .and_then(|section| section.read_name("EMPAIRecoverMission", 2048))
            .and_then(crate::rules::mission_data::MissionType::from_map_name)
        {
            self.emp_ai_recover_mission = Some(mission);
        }
    }

    pub(super) fn read_pass(&mut self, pass: &IniFile) {
        let _ares = crate::rules::ares_switch::ares_reads();
        if !(0..=2).contains(&self.phase) {
            return;
        }
        if self.phase == 0 {
            self.phase = 1;
        }

        if let Some(tokens) = pass
            .section("GlobalControls")
            .and_then(|section| section.read_list("AllowBypassBuildLimit", 2048))
        {
            for (slot, token) in (0..3).rev().zip(tokens) {
                let Some(value) = crate::rules::ini_value::read_bool_decision(token) else {
                    break;
                };
                self.allow_bypass_build_limit[slot] = value;
            }
        }
        self.phase = 2;
    }
}

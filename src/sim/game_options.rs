use crate::rules::ini_parser::IniFile;

const NORMALIZED_DELAY_SHORT: [[u16; 8]; 4] = [
    [2, 2, 1, 1, 1, 1, 1, 1],
    [3, 3, 3, 2, 2, 2, 1, 1],
    [5, 4, 4, 3, 3, 2, 2, 1],
    [7, 6, 5, 4, 4, 4, 3, 2],
];

pub const IN_GAME_OPTIONS_MAX_SPEED: u8 = 6;

pub const GAME_SPEED_90_TPS: u8 = 8;

pub const fn is_selectable_game_speed(speed: u8) -> bool {
    speed <= IN_GAME_OPTIONS_MAX_SPEED || speed == GAME_SPEED_90_TPS
}

pub const fn clamp_game_speed(speed: i32) -> u8 {
    if speed == GAME_SPEED_90_TPS as i32 {
        GAME_SPEED_90_TPS
    } else if speed < 0 {
        0
    } else if speed > IN_GAME_OPTIONS_MAX_SPEED as i32 {
        IN_GAME_OPTIONS_MAX_SPEED
    } else {
        speed as u8
    }
}

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct GameOptions {

    pub short_game: bool,

    pub bases: bool,

    pub bridges_destroyable: bool,

    pub super_weapons: bool,

    pub build_off_ally: bool,

    pub crates: bool,

    pub mcv_redeploy: bool,

    pub fog_of_war: bool,

    pub shroud: bool,

    pub tiberium_grows: bool,

    pub multi_engineer: bool,

    pub harvester_truce: bool,

    #[serde(default)]
    pub no_harvester_auto_attack: bool,

    pub ally_change_allowed: bool,

    #[serde(default)]
    pub bans: RoomBans,

    pub starting_credits: i32,

    pub unit_count: i32,

    pub tech_level: i32,

    pub game_speed: i32,

    pub ai_difficulty: i32,

    pub ai_players: i32,
}

impl Default for GameOptions {

    fn default() -> Self {
        Self {
            short_game: true,
            bases: true,
            bridges_destroyable: true,
            super_weapons: true,
            build_off_ally: true,
            crates: true,
            mcv_redeploy: true,
            fog_of_war: false,
            shroud: true,
            tiberium_grows: true,
            multi_engineer: false,
            harvester_truce: false,
            no_harvester_auto_attack: false,
            ally_change_allowed: true,
            bans: RoomBans::default(),
            starting_credits: 10000,
            unit_count: 10,
            tech_level: 10,
            game_speed: 1,
            ai_difficulty: 0,
            ai_players: 0,
        }
    }
}

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(deny_unknown_fields)]
pub struct RoomBans {

    pub yuri: bool,

    pub france: bool,

    pub spy: bool,

    pub stolen_tech: bool,
}

impl RoomBans {

    const THIRD_SIDE: crate::rules::ruleset::SideIdx = crate::rules::ruleset::SideIdx(2);

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn bans_type(&self, obj: &crate::rules::object_type::ObjectType) -> bool {
        (self.spy && obj.agent)
            || (self.stolen_tech
                && (obj.requires_stolen_allied_tech
                    || obj.requires_stolen_soviet_tech
                    || obj.requires_stolen_third_tech))
    }

    pub fn bans_country(
        &self,
        rules: &crate::rules::ruleset::RuleSet,
        country: crate::rules::ruleset::CountryIdx,
    ) -> bool {
        let Some(id) = rules.country_name(country) else {
            return false;
        };
        (self.yuri && rules.country_side_index(id) == Some(Self::THIRD_SIDE))
            || (self.france && id.eq_ignore_ascii_case("French"))
    }
}

impl GameOptions {

    pub(super) fn install_campaign_startup(
        &mut self,
        launch_options: Option<&Self>,
        authored_fog_of_war: Option<bool>,
    ) {
        if let Some(launch_options) = launch_options {
            *self = launch_options.clone();
        } else {

            self.game_speed = 2;
        }
        self.fog_of_war = authored_fog_of_war.unwrap_or(false);
    }

    pub(crate) fn apply_in_game_speed(&mut self, speed: u8) -> bool {
        if !is_selectable_game_speed(speed) {
            return false;
        }
        self.game_speed = i32::from(speed);
        true
    }

    pub fn normalized_anim_delay(&self, delay: u16) -> u16 {
        self.speed_normalize(i32::from(delay)) as u16
    }

    pub fn speed_normalize(&self, value: i32) -> i32 {
        if value == 0 {
            return 0;
        }

        let stored_speed = if self.game_speed == i32::from(GAME_SPEED_90_TPS) {
            1
        } else {
            self.game_speed
        };
        let speed = usize::try_from(stored_speed)
            .ok()
            .filter(|speed| *speed < 8)
            .expect("stored game speed must be in 0..=7");
        if (1..5).contains(&value) {
            return i32::from(NORMALIZED_DELAY_SHORT[(value - 1) as usize][speed]);
        }
        value.wrapping_shl(3) / (speed as i32 + 1)
    }

    pub fn from_multiplayer_dialog_settings(ini: &IniFile) -> Self {
        let mut options = Self::default();

        let section = ini.section_or_empty("MultiplayerDialogSettings");

        options.starting_credits = section.read_int("Money", options.starting_credits);
        options.unit_count = section.read_int("UnitCount", options.unit_count);
        options.tech_level = section.read_int("TechLevel", options.tech_level);
        options.game_speed = section.read_int("GameSpeed", options.game_speed);
        options.ai_difficulty = section.read_int("AIDifficulty", options.ai_difficulty);
        options.ai_players = section.read_int("AIPlayers", options.ai_players);

        options.bridges_destroyable =
            section.read_bool("BridgeDestruction", options.bridges_destroyable);
        options.shroud = section.read_bool("Shroud", options.shroud);
        options.bases = section.read_bool("Bases", options.bases);
        options.tiberium_grows = section.read_bool("TiberiumGrows", options.tiberium_grows);
        options.crates = section.read_bool("Crates", options.crates);
        options.harvester_truce = section.read_bool("HarvesterTruce", options.harvester_truce);
        options.multi_engineer = section.read_bool("MultiEngineer", options.multi_engineer);
        options.ally_change_allowed =
            section.read_bool("AllyChangeAllowed", options.ally_change_allowed);
        options.short_game = section.read_bool("ShortGame", options.short_game);
        options.super_weapons = section.read_bool("SuperWeaponsAllowed", options.super_weapons);
        options.build_off_ally = section.read_bool("BuildOffAlly", options.build_off_ally);
        options.fog_of_war = section.read_bool("FogOfWar", options.fog_of_war);
        options.mcv_redeploy = section.read_bool("MCVRedeploys", options.mcv_redeploy);

        options
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::{GameOptions, RoomBans};
    use crate::rules::ini_parser::IniFile;

    #[test]
    fn retail_room_bans_take_only_yuri_and_france() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_rulesmd_rules() else {
            return;
        };
        let banned = |bans: RoomBans| {
            ["YuriCountry", "French", "Americans", "Russians"]
                .map(|id| bans.bans_country(&rules, rules.trigger_house_type_index(id).unwrap()))
        };
        let yuri = RoomBans {
            yuri: true,
            ..RoomBans::default()
        };
        let france = RoomBans {
            france: true,
            ..RoomBans::default()
        };
        assert_eq!(banned(RoomBans::default()), [false; 4]);
        assert_eq!(banned(yuri), [true, false, false, false]);
        assert_eq!(banned(france), [false, true, false, false]);
    }

    #[test]
    fn in_game_speed_transition_accepts_six_and_rejects_seven_without_clamping() {
        let mut options = GameOptions::default();
        assert!(options.apply_in_game_speed(6));
        assert_eq!(options.game_speed, 6);
        assert!(!options.apply_in_game_speed(7));
        assert_eq!(options.game_speed, 6);
    }

    #[test]
    fn extra_speed_keeps_capped_fast_animation_delays() {
        let fastest_capped = GameOptions::default();
        let mut options = fastest_capped.clone();
        assert!(options.apply_in_game_speed(super::GAME_SPEED_90_TPS));
        assert_eq!(options.game_speed, 8);
        assert_eq!(
            options.normalized_anim_delay(4),
            fastest_capped.normalized_anim_delay(4)
        );
        assert_eq!(
            options.speed_normalize(8),
            fastest_capped.speed_normalize(8)
        );
        assert!(!options.apply_in_game_speed(9));
    }

    #[test]
    fn stock_multiplayer_dialog_settings_match_hardcoded_defaults() {

        let ini = IniFile::from_str(
            "[MultiplayerDialogSettings]\n\
             Money=10000\nUnitCount=10\nTechLevel=10\nGameSpeed=1\n\
             AIDifficulty=0\nAIPlayers=0\n\
             BridgeDestruction=yes\nShroud=yes\nBases=yes\nTiberiumGrows=yes\n\
             Crates=yes\nHarvesterTruce=no\nMultiEngineer=no\nAllyChangeAllowed=yes\n\
             ShortGame=yes\nFogOfWar=no\nMCVRedeploys=yes\n",
        );
        let parsed = GameOptions::from_multiplayer_dialog_settings(&ini);
        let default = GameOptions::default();
        assert_eq!(parsed.starting_credits, default.starting_credits);
        assert_eq!(parsed.unit_count, default.unit_count);
        assert_eq!(parsed.tech_level, default.tech_level);
        assert_eq!(parsed.game_speed, default.game_speed);
        assert_eq!(parsed.bridges_destroyable, default.bridges_destroyable);
        assert_eq!(parsed.shroud, default.shroud);
        assert_eq!(parsed.bases, default.bases);
        assert_eq!(parsed.tiberium_grows, default.tiberium_grows);
        assert_eq!(parsed.crates, default.crates);
        assert_eq!(parsed.harvester_truce, default.harvester_truce);
        assert_eq!(parsed.multi_engineer, default.multi_engineer);
        assert_eq!(parsed.ally_change_allowed, default.ally_change_allowed);
        assert_eq!(parsed.short_game, default.short_game);
        assert_eq!(parsed.fog_of_war, default.fog_of_war);
        assert_eq!(parsed.mcv_redeploy, default.mcv_redeploy);

        assert_eq!(parsed.super_weapons, default.super_weapons);
        assert_eq!(parsed.build_off_ally, default.build_off_ally);
    }

    #[test]
    fn modded_numeric_and_bool_keys_override_defaults() {
        let ini = IniFile::from_str(
            "[MultiplayerDialogSettings]\n\
             Money=7400\nUnitCount=4\nTechLevel=3\nGameSpeed=4\n\
             Bases=no\nCrates=no\nShortGame=no\nMCVRedeploys=no\n\
             TiberiumGrows=no\nFogOfWar=yes\n",
        );
        let parsed = GameOptions::from_multiplayer_dialog_settings(&ini);
        assert_eq!(parsed.starting_credits, 7400);
        assert_eq!(parsed.unit_count, 4);
        assert_eq!(parsed.tech_level, 3);

        assert_eq!(parsed.game_speed, 4);
        assert!(!parsed.bases);
        assert!(!parsed.crates);
        assert!(!parsed.short_game);
        assert!(!parsed.mcv_redeploy);
        assert!(!parsed.tiberium_grows);
        assert!(parsed.fog_of_war);
    }

    #[test]
    fn super_weapons_uses_allowed_suffix_key() {

        let wrong = IniFile::from_str("[MultiplayerDialogSettings]\nSuperWeapons=no\n");
        assert!(
            GameOptions::from_multiplayer_dialog_settings(&wrong).super_weapons,
            "the bare SuperWeapons key must not disable superweapons"
        );
        let right = IniFile::from_str("[MultiplayerDialogSettings]\nSuperWeaponsAllowed=no\n");
        assert!(!GameOptions::from_multiplayer_dialog_settings(&right).super_weapons);
    }

}

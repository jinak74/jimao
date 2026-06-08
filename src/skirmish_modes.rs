use crate::assets::asset_manager::AssetManager;
use crate::rules::ini_parser::{IniFile, IniSection};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum MpModeClass {
    Battle,
    ManBattle,
    Siege,
    Unholy,
    FreeForAll,
    Cooperative,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModePolicy {

    pub lists_in_skirmish: bool,

    pub observers_allowed: bool,

    pub setup_player_limit: Option<usize>,

    pub permits_all_allied: bool,

    pub restates_mission_for_diplomacy: bool,

    pub allies_starting_houses_by_role: bool,

    pub room_teams: bool,

    pub shared_start_positions: bool,

    pub skips_network_score_dialog: bool,

    pub shared_allied_victory: bool,

    pub allows_mod_map_additions: bool,
}

impl MpModeClass {
    const SECTIONS: [(Self, &'static str); 6] = [
        (Self::Battle, "Battle"),
        (Self::ManBattle, "ManBattle"),
        (Self::Siege, "Siege"),
        (Self::Unholy, "Unholy"),
        (Self::FreeForAll, "FreeForAll"),
        (Self::Cooperative, "Cooperative"),
    ];

    pub fn section(self) -> &'static str {
        Self::SECTIONS
            .iter()
            .find(|(class, _)| *class == self)
            .map_or("", |(_, section)| section)
    }

    pub const fn policy(self) -> ModePolicy {
        match self {
            Self::Battle | Self::FreeForAll => ModePolicy {
                lists_in_skirmish: true,
                observers_allowed: true,
                setup_player_limit: None,
                permits_all_allied: false,
                restates_mission_for_diplomacy: false,
                allies_starting_houses_by_role: false,
                room_teams: true,
                shared_start_positions: true,
                skips_network_score_dialog: false,
                shared_allied_victory: false,
                allows_mod_map_additions: true,
            },
            Self::ManBattle | Self::Siege | Self::Unholy => ModePolicy {
                lists_in_skirmish: false,
                observers_allowed: true,
                setup_player_limit: None,
                permits_all_allied: false,
                restates_mission_for_diplomacy: false,
                allies_starting_houses_by_role: false,
                room_teams: true,
                shared_start_positions: true,
                skips_network_score_dialog: false,
                shared_allied_victory: false,
                allows_mod_map_additions: true,
            },
            Self::Cooperative => ModePolicy {
                lists_in_skirmish: false,
                observers_allowed: false,
                setup_player_limit: Some(2),
                permits_all_allied: true,
                restates_mission_for_diplomacy: true,
                allies_starting_houses_by_role: true,
                room_teams: false,
                shared_start_positions: false,
                skips_network_score_dialog: true,
                shared_allied_victory: true,
                allows_mod_map_additions: false,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModeStartEffect {
    None,

    FreeForAllSourceRoles,

    CooperativePartners,
}

impl MpModeClass {

    pub const fn uses_cooperative_setup(self) -> bool {
        matches!(self, Self::Cooperative)
    }

    pub fn validate_setup_start(
        self,
        bases: bool,
        roles: &[i32],
    ) -> Result<ModeStartEffect, Option<&'static str>> {
        match self {
            Self::Battle | Self::ManBattle => Ok(ModeStartEffect::None),
            Self::Unholy => {
                if bases {
                    Ok(ModeStartEffect::None)
                } else {
                    Err(None)
                }
            }
            Self::FreeForAll => Ok(ModeStartEffect::FreeForAllSourceRoles),
            Self::Cooperative => Ok(ModeStartEffect::CooperativePartners),
            Self::Siege => {
                let mut defender = false;
                let mut attackers = 0;
                for role in roles {
                    match role {
                        0 => {}
                        1 => {
                            if defender {
                                return Err(Some("MP:OnlyOneBeseiged"));
                            }
                            defender = true;
                        }
                        2 => attackers += 1,
                        _ => return Err(Some("MP:IllegalTeam")),
                    }
                }
                if !defender {
                    Err(Some("MP:NoDefender"))
                } else if attackers == 0 {
                    Err(Some("MP:NoAttackers"))
                } else {
                    Ok(ModeStartEffect::None)
                }
            }
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SkirmishModeLoadError {
    #[error("{name} is missing from the configured archive stack")]
    MissingRoster { name: String },
    #[error("{name} from {archive} could not be parsed: {message}")]
    InvalidRoster {
        name: String,
        archive: String,
        message: String,
    },
    #[error("{name} from {archive} did not contain any usable mode rows")]
    EmptyRoster { name: String, archive: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkirmishGameMode {
    pub class: MpModeClass,
    pub id: i32,
    pub ui_name_key: String,
    pub tooltip_key: String,
    pub override_file: String,
    pub map_filter: String,
    pub random_maps_allowed: bool,
    pub allies_allowed: bool,
    pub must_ally: bool,

    pub jol_tournament_allowed: bool,

    pub jol_clan_tournament_allowed: bool,
}

impl SkirmishGameMode {

    pub const fn default_human_team(&self) -> i32 {
        if self.must_ally { 0 } else { -2 }
    }

    pub const fn default_ai_team(&self) -> i32 {
        if self.allies_allowed { 3 } else { -2 }
    }

    fn from_roster_row_native_defaults(
        class: MpModeClass,
        id: i32,
        section: &IniSection,
        key: &str,
    ) -> Option<Self> {
        let fields = section.read_trimmed_list(key, 0x3FF)?;
        if fields.len() < 5 {
            return None;
        }

        let random_maps_allowed = !fields[4].eq_ignore_ascii_case("false");
        Some(Self {
            class,
            id,
            ui_name_key: fields[0].to_string(),
            tooltip_key: fields[1].to_string(),
            override_file: fields[2].to_string(),
            map_filter: fields[3].to_string(),
            random_maps_allowed,
            allies_allowed: true,
            must_ally: false,

            jol_tournament_allowed: true,
            jol_clan_tournament_allowed: true,
        })
    }
}

fn apply_common_override(mode: &mut SkirmishGameMode, ini: &IniFile) {

    let section = ini.section_or_empty("MultiplayerDialogSettings");
    mode.jol_tournament_allowed =
        section.read_bool("WonlineTournamentAllowed", mode.jol_tournament_allowed);
    mode.jol_clan_tournament_allowed = section.read_bool(
        "WonlineClanTournamentAllowed",
        mode.jol_clan_tournament_allowed,
    );
    mode.allies_allowed = section.read_bool("AlliesAllowed", mode.allies_allowed);
    mode.must_ally = section.read_bool("MustAlly", mode.must_ally);
    if !mode.allies_allowed {
        mode.must_ally = false;
    }
}

fn parse_mpmodes_ini_with_overrides<F>(ini: &IniFile, mut override_ini: F) -> Vec<SkirmishGameMode>
where
    F: FnMut(&str) -> Option<IniFile>,
{
    let mut modes = Vec::new();
    for (class, category) in MpModeClass::SECTIONS {
        let Some(section) = ini.section(category) else {
            continue;
        };
        for key in section.keys() {

            let id = crate::rules::ini_value::crt_atoi(key);
            let Some(mut mode) =
                SkirmishGameMode::from_roster_row_native_defaults(class, id, section, key)
            else {
                continue;
            };
            if let Some(override_ini) = override_ini(&mode.override_file) {
                apply_common_override(&mut mode, &override_ini);
            }
            modes.push(mode);
        }
    }
    modes.sort_by_key(|mode| mode.id);
    modes
}

#[cfg(any(test, feature = "test-support"))]
pub fn parse_mpmodes_ini(ini: &IniFile) -> Vec<SkirmishGameMode> {
    parse_mpmodes_ini_with_overrides(ini, |_| None)
}

pub fn skirmish_modes_from_assets(
    assets: &AssetManager,
) -> Result<Vec<SkirmishGameMode>, SkirmishModeLoadError> {
    let name = assets.ini_roots().modes();
    let (data, source) =
        assets
            .get_with_source(name)
            .ok_or_else(|| SkirmishModeLoadError::MissingRoster {
                name: name.to_owned(),
            })?;
    log::info!("Loading {} ({} bytes) from {}", name, data.len(), source);
    let roster_ini =
        IniFile::from_bytes(&data).map_err(|err| SkirmishModeLoadError::InvalidRoster {
            name: name.to_owned(),
            archive: source.clone(),
            message: err.to_string(),
        })?;

    skirmish_modes_from_selected_ini(assets, &roster_ini, &source)
}

pub fn skirmish_modes_from_selected_ini(
    assets: &AssetManager,
    roster_ini: &IniFile,
    source: &str,
) -> Result<Vec<SkirmishGameMode>, SkirmishModeLoadError> {
    let mut modes = parse_mpmodes_ini_with_overrides(roster_ini, |name| {
        let Some((data, override_source)) = assets.get_with_source(name) else {
            log::warn!(
                "Skirmish MPMode override {name} is missing; using native constructor defaults"
            );
            return None;
        };
        log::debug!(
            "Loading Skirmish MPMode override {} ({} bytes) from {}",
            name,
            data.len(),
            override_source
        );
        IniFile::from_bytes(&data)
            .map_err(|err| {
                log::warn!(
                    "Failed to parse Skirmish MPMode override {name} from \
                     {override_source}; using native constructor defaults: {err}"
                )
            })
            .ok()
    });
    if let Some(client) = assets.client_install() {
        modes.retain_mut(|mode| {

            mode.random_maps_allowed = false;
            mode.class.policy().lists_in_skirmish
                && client.maps.iter().any(|map| {
                    map.game_modes
                        .iter()
                        .any(|name| name.eq_ignore_ascii_case(&mode.map_filter))
                })
        });
    }

    if modes.is_empty() {
        Err(SkirmishModeLoadError::EmptyRoster {
            name: assets.ini_roots().modes().to_owned(),
            archive: source.to_owned(),
        })
    } else {
        Ok(modes)
    }
}

pub fn default_skirmish_mode(modes: &[SkirmishGameMode]) -> Option<&SkirmishGameMode> {
    mode_by_id(modes, crate::skirmish_launch::BATTLE_MODE_ID)
        .filter(|mode| mode.class.policy().lists_in_skirmish)
        .or_else(|| {
            modes
                .iter()
                .find(|mode| mode.class.policy().lists_in_skirmish)
        })
}

pub fn mode_by_id(modes: &[SkirmishGameMode], id: i32) -> Option<&SkirmishGameMode> {
    modes.iter().find(|mode| mode.id == id)
}

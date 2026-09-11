use std::path::Path;

use crate::rules::ini_parser::IniFile;
use crate::util::file_system;

const FILE_LIMIT: u64 = 8 * 1024 * 1024;

const GAME_INIS: [&str; 17] = [
    "langrule.ini",
    "tmcj4f.ini",
    "spawn.ini",
    "spawnmap.ini",
    "jim.ini",
    "jimrules.ini",
    "rules.ini",
    "art.ini",
    "ai.ini",
    "sound.ini",
    "eva.ini",
    "theme.ini",
    "battle.ini",
    "rmg.ini",
    "temperat.ini",
    "snow.ini",
    "urban.ini",
];

const NOTES: [&str; 10] = [
    "txt", "md", "pdf", "png", "jpg", "jpeg", "gif", "url", "htm", "html",
];

pub(crate) fn reach(startup: &crate::app::match_bootstrap::LoadingStartup) -> bool {
    startup.match_spec().rules().mod_map_additions()
        && !crate::map::rmg::is_seed_selection(startup.physical_map_file())
}

#[derive(Debug)]
pub(crate) struct MapAdditions {
    names: Vec<String>,
    files: Vec<IniFile>,
}

impl MapAdditions {

    pub(crate) fn client_mode(
        assets: &crate::assets::asset_manager::AssetManager,
        map: &str,
        mode: &crate::skirmish_launch::SkirmishLaunchMode,
    ) -> Result<Option<Self>, String> {
        let Some(client) = assets.client_install() else {
            return Ok(None);
        };
        let Some(map) = client
            .maps
            .iter()
            .find(|entry| entry.file_name.eq_ignore_ascii_case(map))
        else {
            return Ok(None);
        };
        let supports_mode = |mode_name: &str| {
            map.game_modes
                .iter()
                .any(|name| name.eq_ignore_ascii_case(mode_name))
        };

        let roster;
        let mode_name = if mode.map_filter.is_empty() {
            roster = crate::skirmish_modes::skirmish_modes_from_assets(assets)
                .map_err(|error| error.to_string())?;
            let mut matching = roster.iter().filter(|row| {
                row.id == mode.id
                    && row.class == mode.class
                    && row.override_file.eq_ignore_ascii_case(&mode.override_file)
                    && supports_mode(&row.map_filter)
            });
            let recorded = matching
                .next()
                .ok_or_else(|| format!("This mod does not have recorded mode {}.", mode.id))?;
            if matching.any(|row| !row.map_filter.eq_ignore_ascii_case(&recorded.map_filter)) {
                return Err(format!(
                    "This replay does not identify which mode {} to use.",
                    mode.id
                ));
            }
            recorded.map_filter.as_str()
        } else {
            mode.map_filter.as_str()
        };
        if !supports_mode(mode_name) {
            return Err(format!(
                "This map does not support the {mode_name} mode. Choose another map or mode."
            ));
        }
        let Some(path) = client
            .modes
            .iter()
            .find(|entry| entry.name.eq_ignore_ascii_case(mode_name))
            .and_then(|entry| entry.map_code.as_deref())
        else {
            return Ok(None);
        };
        let file = read_file(path)
            .map_err(|error| format!("Could not read map code from {}: {error}", path.display()))?;
        if [
            "GameModeIncludes",
            "ReplaceMapAircraft",
            "ReplaceMapInfantry",
            "ReplaceMapUnits",
            "ReplaceMapStructures",
            "ReplaceMapTerrain",
        ]
        .iter()
        .any(|section| file.section(section).is_some())
        {
            return Err(format!(
                "The {mode_name} mode uses map code this build cannot apply. Choose another mode."
            ));
        }
        Ok(Some(Self {
            names: vec![path.display().to_string()],
            files: vec![file],
        }))
    }

    pub(crate) fn read(dir: &Path, roots: &[String]) -> Result<Option<Self>, String> {
        let listing = match crate::util::case_insensitive_path::native_listing(dir) {
            Ok(listing) => listing,
            Err(error) => {
                log::warn!("Could not list the mod in {}: {error}", dir.display());
                return Ok(None);
            }
        };
        let mut found = Vec::with_capacity(listing.len());
        let mut game_file = None;
        for path in listing {
            let Some(name) = path.file_name().map(|name| name.to_string_lossy()) else {
                continue;
            };

            if !file_system::metadata(&path).is_ok_and(|entry| entry.is_file())
                || crate::app::mods::left_by_a_system(&name)
                || crate::app::mod_files::uncompared(&name)
                || is_note(&name)
            {
                continue;
            }
            if is_addition(&name, roots) {
                found.push((name.into_owned(), path));
            } else {
                game_file.get_or_insert(name.into_owned());
            }
        }
        if let Some(game_file) = game_file {
            if !found.is_empty() {
                log::info!("The mod holds {game_file}, so it adds no INI files to maps");
            }
            return Ok(None);
        }
        if found.is_empty() {
            return Ok(None);
        }
        let mut additions = Self {
            names: Vec::with_capacity(found.len()),
            files: Vec::with_capacity(found.len()),
        };
        for (name, path) in found {
            let file = read_file(&path).map_err(|error| {
                format!(
                    "The mod's {name} could not be read: {error}. Fix the file, or pick \
                     another mod under Options, Mods."
                )
            })?;
            additions.names.push(name);
            additions.files.push(file);
        }
        Ok(Some(additions))
    }

    pub(crate) fn names(&self) -> &[String] {
        &self.names
    }

    pub(crate) fn files(&self) -> &[IniFile] {
        &self.files
    }

    pub(crate) fn digest(&self) -> String {
        let mut bytes = b"JIMAO map additions v1\0".to_vec();
        for file in &self.files {
            bytes.extend_from_slice(file.multiplayer_digest().as_bytes());
        }
        crate::util::sha256::sha256_hex(&bytes)
    }
}

fn is_note(name: &str) -> bool {
    Path::new(name).extension().is_none_or(|extension| {
        NOTES
            .iter()
            .any(|note| extension.eq_ignore_ascii_case(note))
    })
}

fn is_addition(name: &str, roots: &[String]) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".ini")
        && !lower.ends_with("md.ini")
        && !GAME_INIS.contains(&lower.as_str())
        && !roots.iter().any(|root| root.eq_ignore_ascii_case(name))
}

fn read_file(path: &Path) -> Result<IniFile, String> {
    let size = file_system::metadata(path)
        .map_err(|error| error.to_string())?
        .len();
    if size > FILE_LIMIT {
        return Err(format!("it is larger than {} MB", FILE_LIMIT >> 20));
    }
    let mut bytes = file_system::read(path).map_err(|error| error.to_string())?;

    if bytes.last().is_some_and(|last| *last != b'\n') {
        bytes.push(b'\n');
    }
    IniFile::from_bytes(&bytes).map_err(|error| error.to_string())
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;
    use crate::map::source::test_support::TestDirectory;

    #[test]
    fn a_folder_of_unread_ini_files_adds_them_and_a_game_file_makes_it_a_mod() {
        let dir = TestDirectory::new("map-additions");

        dir.write("AI teams.ini", b"[Basic]\nIgnoreGlobalAITriggers=yes");
        dir.write("AI bases.INI", b"[General]\nAIMinorSuperReadyPercent=1\n");
        for other in ["README.md", "LICENSE", "mod.ini", "jimui.ini", ".DS_Store"] {
            dir.write(other, b"[Mod]\nName=Hard\n");
        }
        std::fs::create_dir(dir.path().join("Screenshots")).unwrap();
        let roots = ["rulesx.ini".to_owned()];
        let additions = MapAdditions::read(dir.path(), &roots).unwrap().unwrap();
        assert_eq!(additions.names(), ["AI bases.INI", "AI teams.ini"]);
        let basic = additions.files()[1].section("Basic").unwrap();
        assert_eq!(basic.get_for_test("IgnoreGlobalAITriggers"), Some("yes"));

        for game_file in ["expandmd99.mix", "ALL04DMD.INI", "RulesX.ini"] {
            dir.write(game_file, b"[General]\n");
            let read = MapAdditions::read(dir.path(), &roots).unwrap();
            assert!(read.is_none(), "{game_file}");
            std::fs::remove_file(dir.path().join(game_file)).unwrap();
        }
    }
}

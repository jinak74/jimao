use std::collections::BTreeSet;

use anyhow::{Context, Result};

use crate::map::skirmish_scenarios::{SkirmishScenarioRecord, SkirmishScenarioSource};
use crate::map::source::KeptMap;

#[derive(Default)]
pub(crate) struct MapLibrary {
    favorites: BTreeSet<String>,
}

const FAVORITES_FILE: &str = "MapFavorites.txt";

fn refresh_choose_map(
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    frontend: &mut crate::app::frontend::state::FrontendState,
) {
    let layout = crate::app::frontend::shell_layout::choose_map_layout(renderer, frontend);
    if let Some(modal) = frontend.skirmish_shell_state.choose_map_modal.as_mut() {
        modal.refresh(
            &frontend.skirmish_modes,
            frontend.scenario_catalog.records(),
            &layout,
        );
    }
    platform.window.request_redraw();
}

fn local_row(records: &[SkirmishScenarioRecord], name: &str) -> Option<usize> {
    let name = name.to_lowercase();
    records
        .iter()
        .position(|record| !record.is_online() && record.file_name.to_lowercase() == name)
}

fn carry_favorite(
    favorites: &mut BTreeSet<String>,
    digest: &str,
    record: &SkirmishScenarioRecord,
) -> bool {
    if favorites.contains(digest)
        && let Some(key) = crate::ui::skirmish_shell::favorite_key(record)
    {
        favorites.remove(digest);
        favorites.insert(key);
        return true;
    }
    false
}

fn catalog_header(
    frontend: &crate::app::frontend::state::FrontendState,
    record_index: usize,
) -> Option<&[u8]> {
    let record = frontend.scenario_catalog.records().get(record_index)?;
    match record.source {
        SkirmishScenarioSource::Bundled => crate::map::source::bundled_map_bytes(&record.file_name),
        _ => None,
    }
}

pub(crate) fn catalog_preview(
    frontend: &crate::app::frontend::state::FrontendState,
    record_index: usize,
) -> Option<crate::map::preview::DecodedPreview> {
    let ini =
        crate::rules::ini_parser::IniFile::from_bytes(catalog_header(frontend, record_index)?)
            .ok()?;
    crate::map::preview::decode_preview_image_from_ini(&ini)
        .ok()
        .flatten()
}

pub(crate) fn briefing(
    platform: &crate::app::PlatformState,
    frontend: &crate::app::frontend::state::FrontendState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    record_index: usize,
) -> Option<String> {
    let record = frontend.scenario_catalog.records().get(record_index)?;
    match record.source {
        SkirmishScenarioSource::Bundled => crate::map::basic::briefing_text_with_csf(
            catalog_header(frontend, record_index)?,
            process_assets.csf.as_ref(),
        ),
        SkirmishScenarioSource::ArchiveMap => crate::map::basic::briefing_text_with_csf(
            process_assets.manager()?.get_ref(&record.file_name)?,
            process_assets.csf.as_ref(),
        ),
        SkirmishScenarioSource::LooseMap(_) => {
            let path = crate::map::source::local_map_path(
                crate::app::state::ra2_dir(platform, process_assets)?,
                &record.file_name,
            )
            .ok()?;
            let bytes = crate::util::file_system::read(path).ok()?;
            crate::map::basic::briefing_text_with_csf(&bytes, process_assets.csf.as_ref())
        }
        _ => None,
    }
}

pub(crate) fn set_favorite(
    platform: &crate::app::PlatformState,
    frontend: &mut crate::app::frontend::state::FrontendState,
    key: String,
    starred: bool,
) {
    let favorites = &mut frontend.map_library.favorites;
    if starred {
        favorites.insert(key);
    } else {
        favorites.remove(&key);
    }
    save_favorites(platform, frontend);
}

fn save_favorites(
    platform: &crate::app::PlatformState,
    frontend: &mut crate::app::frontend::state::FrontendState,
) {
    if let Some(modal) = frontend.skirmish_shell_state.choose_map_modal.as_mut() {
        modal.favorites = frontend.map_library.favorites.clone();
    }
    let Some(path) = favorites_path(platform) else {
        return;
    };
    let text: String = frontend
        .map_library
        .favorites
        .iter()
        .map(|key| format!("{key}\n"))
        .collect();
    if let Err(error) = crate::util::file_system::create_dir_all(path.parent().unwrap_or(&path))
        .and_then(|()| crate::util::file_system::write(&path, text))
    {
        log::warn!("Could not save the map favorites: {error}");
    }
}

fn favorites_path(platform: &crate::app::PlatformState) -> Option<std::path::PathBuf> {
    platform
        .game_config
        .as_ref()
        .map(|config| config.paths.settings_dir().join(FAVORITES_FILE))
}

pub(crate) fn read_favorites(
    platform: &crate::app::PlatformState,
    frontend: &mut crate::app::frontend::state::FrontendState,
) -> std::collections::BTreeSet<String> {
    let favorites: std::collections::BTreeSet<String> = favorites_path(platform)
        .and_then(|path| crate::util::file_system::read(path).ok())
        .map(|bytes| {
            String::from_utf8_lossy(&bytes)
                .lines()
                .map(str::trim)
                .filter(|key| valid_favorite_key(key))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    frontend.map_library.favorites = favorites.clone();
    favorites
}

fn valid_favorite_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 260
        && !key
            .chars()
            .any(|ch| ch.is_control() || ch.is_ascii_uppercase())
}

pub(crate) fn keep_map(
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    frontend: &mut crate::app::frontend::state::FrontendState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    host_file: &str,
    bytes: &[u8],
) -> Result<std::path::PathBuf> {
    let config = platform.game_config.as_ref().context("no game folder")?;
    let kept = crate::map::source::keep_received_map_with_names(
        &config.paths.downloaded_maps_dir(),
        &config.paths.ra2_dir,
        host_file,
        bytes,
        |name| local_row(frontend.scenario_catalog.records(), name).is_some(),
    )?;
    let mut records = frontend.scenario_catalog.records_mut();
    let index = list_kept_file(&mut records, &kept, process_assets.manager())?;
    let carried_star = carry_favorite(
        &mut frontend.map_library.favorites,
        &crate::util::sha256::sha256_hex(bytes),
        &records[index],
    );
    drop(records);
    if carried_star {
        save_favorites(platform, frontend);
    }
    refresh_choose_map(platform, renderer, frontend);
    Ok(kept.path)
}

fn list_kept_file(
    records: &mut Vec<SkirmishScenarioRecord>,
    kept: &KeptMap,
    assets: Option<&crate::assets::asset_manager::AssetManager>,
) -> Result<usize> {
    if let Some(index) = local_row(records, &kept.name) {
        return Ok(index);
    }
    let index = records.len();
    let record = crate::map::scenario_sources::loose_map_record(
        &kept.path,
        kept.name.clone(),
        index,
        assets,
    )
    .context("the kept map does not read as a map")?;
    records.push(record);
    Ok(index)
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn an_explicitly_kept_map_uses_one_local_row_and_carries_its_previous_favorite() {
        let dir = crate::map::source::test_support::TestDirectory::new("local-library");
        let map = b"[Basic]\nName=Shore\nGameMode=navalwar\n[Map]\nTheater=TEMPERATE\n";
        dir.write("My Shore.map", map);
        let kept = KeptMap {
            path: dir.path().join("My Shore.map"),
            name: "My Shore.map".into(),
        };
        let mut records = Vec::new();
        assert_eq!(list_kept_file(&mut records, &kept, None).unwrap(), 0);
        assert_eq!(list_kept_file(&mut records, &kept, None).unwrap(), 0);
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].file_name, kept.name);
        assert_eq!(records[0].game_modes, ["navalwar"]);
        assert!(!records[0].is_online());
        let digest = crate::util::sha256::sha256_hex(map);
        let mut favorites = BTreeSet::from([digest.clone()]);
        assert!(carry_favorite(&mut favorites, &digest, &records[0]));
        assert_eq!(favorites, BTreeSet::from(["my shore.map".to_owned()]));
    }
}

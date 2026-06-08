use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::state::PlatformState;
use crate::rules::ini_parser::IniFile;
use crate::ui::match_layout::{FILE_NAME, MatchLayoutFile};

fn path(platform: &PlatformState) -> Option<std::path::PathBuf> {
    if platform.capture_client_size.is_some() {
        return None;
    }
    let dir = platform.game_config.as_ref()?.paths.settings_dir();
    Some(
        crate::util::case_insensitive_path::find(dir, FILE_NAME)
            .unwrap_or_else(|| dir.join(FILE_NAME.to_ascii_lowercase())),
    )
}

fn read(platform: &PlatformState) -> Vec<u8> {
    path(platform)
        .and_then(|path| crate::util::file_system::read(path).ok())
        .unwrap_or_default()
}

pub(crate) fn write(platform: &PlatformState, presentation: &MatchPresentationState) {
    let Some(path) = path(platform) else {
        return;
    };
    let text = &presentation.player_layout_text;
    if text.iter().all(u8::is_ascii_whitespace) {
        match crate::util::file_system::remove_file(&path) {
            Ok(()) => log::info!("Interface layout reset: removed {}", path.display()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => log::warn!(
                "Interface layout could not be removed from {}: {error}",
                path.display()
            ),
        }
        return;
    }
    let written = path
        .parent()
        .map_or(Ok(()), crate::util::file_system::create_dir_all)
        .and_then(|()| crate::util::file_system::write(&path, text));
    match written {
        Ok(()) => log::info!("Interface layout saved to {}", path.display()),
        Err(error) => log::warn!(
            "Interface layout could not be saved to {}: {error}",
            path.display()
        ),
    }
}

pub(crate) fn install(
    platform: &PlatformState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
    mod_file: Option<IniFile>,
    map_parts: Vec<crate::ui::added_parts::AddedPart>,
) {
    let player = read(platform);
    let presentation = &mut match_state.match_presentation;
    presentation.mod_layout_ini = mod_file;
    presentation.map_layout_parts = map_parts;
    presentation.player_layout_text = player;
    presentation.layout_edit = None;
    rebuild(platform, frontend, match_state, persistence, true);
}

pub(crate) fn rebuild(
    platform: &PlatformState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
    log: bool,
) {
    let presentation = &match_state.match_presentation;

    let mut text = presentation.player_layout_text.clone();
    let player = (!text.is_empty())
        .then(|| {
            text.push(b'\n');
            IniFile::from_bytes(&text).ok()
        })
        .flatten();
    let mut layouts =
        MatchLayoutFile::from_layers(presentation.mod_layout_ini.as_ref(), player.as_ref());

    #[cfg(any(
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    if let Some(hud) = crate::app::mobile_hud::layout(platform) {
        layouts = hud;
    }

    layouts.check_commands(|name| {
        crate::app::presentation::layout_parts::command_named(name).is_some()
    });
    layouts.include_map_overlay(&presentation.map_layout_parts);
    if log && (presentation.mod_layout_ini.is_some() || player.is_some()) {
        log::info!(
            "Interface layouts read from {FILE_NAME} (the mod's: {}, the player's: {}), {} line(s) refused",
            presentation.mod_layout_ini.is_some(),
            player.is_some(),
            layouts.problems().len()
        );
        for problem in layouts.problems() {
            log::warn!("{FILE_NAME} {problem}");
        }
    }
    match_state.match_presentation.match_layouts = layouts;
    match_state.match_presentation.sidebar_layout_spec =
        crate::app::presentation::sidebar_render::sidebar_layout_spec(
            platform,
            frontend,
            match_state,
            persistence,
        );
    crate::app::presentation::sidebar_render::refresh_added_parts(platform, frontend, match_state);
}

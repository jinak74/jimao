use std::path::Path;

use anyhow::{Context, Result};

use crate::assets::asset_manager::{AssetManager, MediaArchiveMode};
use crate::assets::csf_file::CsfFile;
use crate::rules::retail_sources::select_ini;

#[derive(Debug, Default)]
struct InstallReport {
    required: Vec<String>,
    optional: Vec<String>,

    language: Option<u32>,
}

fn inspect(game_dir: &Path, media_mode: MediaArchiveMode) -> InstallReport {
    let mut report = InstallReport::default();
    let (mut assets, issues) =
        match AssetManager::inspect_install(game_dir, media_mode) {
            Ok(result) => result,
            Err(error) => {
                report
                    .required
                    .push(format!("{}: {error}", game_dir.display()));
                return report;
            }
        };
    for issue in issues {
        let destination = if issue.required {
            &mut report.required
        } else {
            &mut report.optional
        };
        destination.push(format!("{}: {}", issue.name, issue.detail));
    }

    check_required(&mut assets, &mut report);

    if let Err(error) = assets.register_neutral_archives() {
        report
            .optional
            .push(format!("neutral shell archives: {error}"));
    }
    report
        .required
        .extend(crate::render::main_menu_shell_chrome::inspect_main_menu_button_art(&assets));
    report
        .optional
        .extend(crate::audio::theme::missing_install_music(&assets));

    match assets.load_audio_index() {
        Ok(Some(_)) => {}
        Ok(None) if sounds_ship_as_opus(&assets) => {}
        Ok(None) => report
            .optional
            .push("audio.idx / audio.bag: sound bank unavailable".into()),
        Err(error) => report
            .optional
            .push(format!("audio.idx / audio.bag: {error}")),
    }
    report
}

fn check_required(assets: &mut AssetManager, report: &mut InstallReport) {
    match CsfFile::load_active(assets.ships_ares(), |name| assets.get_ref(name)) {
        Ok((csf, _)) => report.language = Some(csf.language),
        Err(error) => report.required.push(format!("ra2md.csf: {error}")),
    }

    let roots = assets.ini_roots();
    for name in [roots.rules(), roots.art(), roots.ai()] {
        if let Err(error) = select_ini(assets, name) {
            report.required.push(format!("{name}: {error}"));
        }
    }
}

#[cfg(any(target_os = "android", all(target_arch = "wasm32", target_os = "unknown")))]
pub(crate) fn verify_mounted_install(game_dir: &Path) -> Result<()> {
    let (mut assets, issues) =
        AssetManager::inspect_install(game_dir, MediaArchiveMode::STOCK_DIGITAL)?;
    let mut report = InstallReport::default();
    report.required.extend(
        issues
            .into_iter()
            .filter(|issue| issue.required)
            .map(|issue| format!("{}: {}", issue.name, issue.detail)),
    );
    check_required(&mut assets, &mut report);
    assets.register_neutral_archives().ok();
    report
        .required
        .extend(crate::render::main_menu_shell_chrome::inspect_main_menu_button_art(&assets));
    anyhow::ensure!(
        report.required.is_empty(),
        "{}",
        report.required.join(" · ")
    );
    Ok(())
}

fn sounds_ship_as_opus(assets: &AssetManager) -> bool {
    let definitions = crate::rules::audio_sources::AudioDefinitions::select(assets);
    definitions
        .sounds()
        .sample_names()
        .any(|name| assets.contains(&crate::assets::opus_file::override_name(name)))
}

#[cfg(windows)]
pub(super) fn required_install_issues(game_dir: &Path, media_mode: MediaArchiveMode) -> Vec<String> {
    inspect(game_dir, media_mode).required
}

pub(super) fn check_and_write_report(game_dir: &Path, output_dir: &Path) -> Result<i32> {
    let report = inspect(game_dir, MediaArchiveMode::STOCK_DIGITAL);
    std::fs::create_dir_all(output_dir).context("create game-data report directory")?;
    for (name, issues) in [
        ("required.txt", &report.required),
        ("optional.txt", &report.optional),
    ] {
        std::fs::write(output_dir.join(name), issues.join("\r\n"))
            .with_context(|| format!("write {name}"))?;
    }
    let language = report.language.map(|id| id.to_string()).unwrap_or_default();
    std::fs::write(output_dir.join("language.txt"), language).context("write language.txt")?;
    Ok(i32::from(!report.required.is_empty()))
}

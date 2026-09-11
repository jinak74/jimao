use crate::app::match_runtime::sim_host::SimHost;
use crate::app::mods::Mods;
use crate::app::process_assets::ProcessAssets;

pub(crate) fn version() -> String {
    concat!(
        env!("CARGO_PKG_VERSION"),
        ":",
        env!("JIMAO_NETWORK_BUILD")
    )
    .to_owned()
}

pub(crate) fn changed_files_text(files: &[String]) -> String {
    const NAMED: usize = 3;
    let named = files[..files.len().min(NAMED)].join(", ");
    match files.len().saturating_sub(NAMED) {
        0 => named,
        more => format!("{named} (+{more})"),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OriginalGameChange<'a> {

    Mod(&'a str),

    Ra2,

    IniRoots,

    Ares(crate::util::ares_launch::AresSetting),

    Kratos,

    ChangedFiles(&'a [String]),

    Unpatched,

    EditedOriginalFiles(&'a [String]),
}

pub(crate) fn original_game_changes<'a>(
    mod_title: Option<&'a str>,
    assets: &'a crate::app::process_assets::ProcessAssets,
) -> Vec<OriginalGameChange<'a>> {
    let ares = assets.agreed_ares_setting();
    let files = assets.changed_game_files();
    let original = assets.original_files();
    let ra2 = crate::util::ra2_launch::enabled();
    [
        mod_title.map(OriginalGameChange::Mod),
        ra2.then_some(OriginalGameChange::Ra2),
        (!ra2 && !assets.stock_ini_roots()).then_some(OriginalGameChange::IniRoots),
        (ares != crate::util::ares_launch::AresSetting::Auto)
            .then_some(OriginalGameChange::Ares(ares)),
        assets
            .startup_kratos()
            .then_some(OriginalGameChange::Kratos),
        (!files.is_empty()).then_some(OriginalGameChange::ChangedFiles(files)),
        original.unpatched.then_some(OriginalGameChange::Unpatched),
        (!original.edited.is_empty())
            .then_some(OriginalGameChange::EditedOriginalFiles(&original.edited)),
    ]
    .into_iter()
    .flatten()
    .collect()
}

pub(crate) fn match_keeps_ares_off(sim_runtime: &SimHost) -> bool {
    sim_runtime
        .runtime()
        .is_some_and(|runtime| runtime.resources.rules.ares_kept_off())
}

pub(crate) fn match_picture_files(
    sim_runtime: &SimHost,
    process_assets: &ProcessAssets,
) -> Vec<String> {
    let Some(runtime) = sim_runtime.runtime() else {
        return Vec::new();
    };
    let mut files = runtime.resources.rules.file_input_folder_files();
    if let Some(assets) = process_assets.manager() {
        files.retain(|file| !assets.from_mod_folder(file));
    }
    files
}

fn start_files(changed: &[String], read: impl IntoIterator<Item = String>) -> Option<Vec<String>> {
    let read: Vec<_> = read.into_iter().collect();
    let mut files = Vec::with_capacity(read.len());
    for file in read {
        if !files.contains(&file) {
            files.push(file);
        }
    }
    if files.iter().all(|file| changed.contains(file)) {
        return None;
    }
    for file in changed {
        if !files.contains(file) {
            files.push(file.clone());
        }
    }
    Some(files)
}

pub(crate) fn start_changes_text(
    mods: &Mods,
    sim_runtime: &SimHost,
    process_assets: &ProcessAssets,
) -> Option<String> {
    let assets = process_assets;
    let mut changes = original_game_changes(mods.title(), assets);
    if match_keeps_ares_off(sim_runtime)
        && !changes
            .iter()
            .any(|change| matches!(change, OriginalGameChange::Ares(_)))
    {
        let before_files = changes
            .iter()
            .position(|change| matches!(change, OriginalGameChange::ChangedFiles(_)))
            .unwrap_or(changes.len());
        changes.insert(
            before_files,
            OriginalGameChange::Ares(crate::util::ares_launch::AresSetting::Off),
        );
    }
    if !assets.startup_kratos()
        && sim_runtime
            .runtime()
            .is_some_and(|runtime| runtime.resources.rules.kratos())
    {
        changes.push(OriginalGameChange::Kratos);
    }
    let read = assets
        .match_terrain_files()
        .iter()
        .cloned()
        .chain(match_picture_files(sim_runtime, process_assets));
    let files = start_files(assets.changed_game_files(), read);
    if let Some(files) = &files {
        changes.retain(|change| !matches!(change, OriginalGameChange::ChangedFiles(_)));
        changes.push(OriginalGameChange::ChangedFiles(files));
    }
    changes_text(changes)
}

fn changes_text(changes: Vec<OriginalGameChange<'_>>) -> Option<String> {
    use crate::i18n::{tr, tr_fill};
    let fixes: Vec<String> = changes
        .iter()
        .filter_map(|change| match change {
            OriginalGameChange::Unpatched => Some(tr("JIM:RulesFixUnpatched")),
            OriginalGameChange::EditedOriginalFiles(_) => Some(tr("JIM:RulesFixEditedFiles")),
            _ => None,
        })
        .collect();
    let named: Vec<String> = changes
        .into_iter()
        .map(|change| match change {
            OriginalGameChange::Mod(name) => tr_fill("JIM:RulesChangeMod", &[("name", &name)]),
            OriginalGameChange::Ra2 => tr("JIM:RulesChangeRa2"),
            OriginalGameChange::IniRoots => tr("JIM:RulesChangeIniRoots"),
            OriginalGameChange::Ares(setting) => tr_fill(
                "JIM:RulesChangeAres",
                &[(
                    "setting",
                    &crate::ui::main_menu_dialogs::options::ares_label(setting),
                )],
            ),
            OriginalGameChange::Kratos => tr("JIM:RulesChangeKratos"),
            OriginalGameChange::ChangedFiles(files) => changed_files_text(files),
            OriginalGameChange::Unpatched => tr("JIM:RulesChangeUnpatched"),
            OriginalGameChange::EditedOriginalFiles(files) => tr_fill(
                "JIM:RulesChangeEditedFiles",
                &[("files", &changed_files_text(files))],
            ),
        })
        .collect();
    (!named.is_empty()).then(|| {
        let mut text = tr_fill("JIM:RulesDifferChanges", &[("changes", &named.join(", "))]);
        for fix in fixes {
            text.push(' ');
            text.push_str(&fix);
        }
        text
    })
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn a_refused_start_names_what_its_match_read_first_and_once() {
        let names = |names: &[&str]| {
            names
                .iter()
                .map(|&name| name.to_owned())
                .collect::<Vec<_>>()
        };
        let changed = names(&["rulesmd.ini", "expandmd07.mix"]);
        assert_eq!(start_files(&changed, names(&[])), None);
        assert_eq!(start_files(&changed, names(&["expandmd07.mix"])), None);
        assert_eq!(
            start_files(
                &changed,
                names(&["clear01.sno", "expandmd07.mix", "gtpowrmk.shp"])
            ),
            Some(names(&[
                "clear01.sno",
                "expandmd07.mix",
                "gtpowrmk.shp",
                "rulesmd.ini"
            ]))
        );
        assert_eq!(
            start_files(&[], names(&["gtpowrmk.shp", "gtpowrmk.shp"])),
            Some(names(&["gtpowrmk.shp"]))
        );
    }
}

pub(crate) const WEBSITE: &str = "";

pub(crate) const DOWNLOAD_PAGE: &str = WEBSITE;

pub(crate) fn profile_url(name: &str) -> Option<String> {
    profile_url_in(&crate::i18n::selected_language(), name)
}

const WEBSITE_LANGUAGES: [(&str, &str); 9] = [
    ("zh-CN", "zh/"),
    ("de", "de/"),
    ("es", "es/"),
    ("pt-BR", "pt-br/"),
    ("sv", "sv/"),
    ("tr", "tr/"),
    ("ru", "ru/"),
    ("ar", "ar/"),
    ("th", "th/"),
];

fn profile_url_in(language: &str, name: &str) -> Option<String> {
    let prefix = WEBSITE_LANGUAGES
        .iter()
        .find(|(tag, _)| tag.eq_ignore_ascii_case(language))
        .map_or("", |(_, prefix)| prefix);
    crate::ui::jol_account::valid_name(name).then(|| format!("{WEBSITE}{prefix}players/{name}"))
}

pub(crate) fn open_folder(folder: &std::path::Path) -> bool {
    let folder = folder.to_string_lossy();

    #[cfg(target_os = "windows")]
    let folder = folder.replace('/', "\\");
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    return open_with_system(&folder);
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        log::warn!("Cannot open {folder}");
        false
    }
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn open_with_system(target: &str) -> bool {
    use std::process::{Command, Stdio};
    let opener = if cfg!(target_os = "windows") {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let opened = Command::new(opener)
        .arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    match opened {
        Ok(mut child) => {
            log::info!("Opening {target}");

            let _ = std::thread::Builder::new()
                .name("jim-web-link".into())
                .spawn(move || child.wait());
            true
        }
        Err(error) => {
            log::warn!("Cannot open {target}: {error}");
            false
        }
    }
}

pub(crate) fn open_in_browser(url: &str) {
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    open_with_system(url);
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    if web_sys::window()
        .and_then(|window| window.open_with_url_and_target(url, "_blank").ok())
        .is_none()
    {
        log::warn!("Cannot open {url}");
    }
    #[cfg(all(not(feature = "wasm"), target_arch = "wasm32", target_os = "unknown"))]
    log::warn!("Cannot open {url}");
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn a_game_opens_the_profile_in_its_language_where_the_website_has_it() {
        assert_eq!(
            profile_url_in("zh-CN", "Tanya").as_deref(),
            Some("")
        );
        assert_eq!(
            profile_url_in("pt-BR", "Tanya").as_deref(),
            Some("")
        );
        assert_eq!(
            profile_url_in("fr", "Tanya").as_deref(),
            Some("")
        );
    }
}

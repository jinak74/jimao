use std::ffi::OsStr;
use std::path::{Path, PathBuf};

pub fn enter_data_folder() -> bool {
    let Some(folder) = data_folder() else {
        return false;
    };
    match std::fs::create_dir_all(&folder).and_then(|()| std::env::set_current_dir(&folder)) {
        Ok(()) => true,
        Err(error) => {

            eprintln!("Cannot use the data folder {}: {error}", folder.display());
            false
        }
    }
}

fn data_folder() -> Option<PathBuf> {
    let executable = std::env::current_exe().ok()?;
    if cfg!(target_os = "macos") {
        in_app_bundle(&executable)
            .then(|| crate::util::config::default_settings_dir().ok())
            .flatten()
    } else if cfg!(target_os = "linux") {
        let app_dir = PathBuf::from(std::env::var_os("APPDIR")?);
        in_app_image(&executable, &app_dir)
            .then(|| crate::util::config::default_settings_dir().ok())
            .flatten()
    } else {
        None
    }
}

pub(crate) fn package_path() -> Option<PathBuf> {
    let executable = std::env::current_exe().ok()?;
    if cfg!(target_os = "macos") {
        in_app_bundle(&executable)
            .then(|| executable.ancestors().nth(3).map(Path::to_path_buf))
            .flatten()
    } else if cfg!(target_os = "linux") {
        let app_dir = PathBuf::from(std::env::var_os("APPDIR")?);
        let image = PathBuf::from(std::env::var_os("APPIMAGE")?);
        (in_app_image(&executable, &app_dir) && image.is_absolute()).then_some(image)
    } else {
        None
    }
}

pub(crate) fn app_image_start(image: &Path) -> std::process::Command {
    let mut start = std::process::Command::new(image);
    for variable in ["APPDIR", "APPIMAGE", "ARGV0", "OWD"] {
        start.env_remove(variable);
    }
    start
}

fn in_app_bundle(executable: &Path) -> bool {
    let mut folders = executable.ancestors().skip(1);
    let (Some(macos), Some(contents), Some(bundle)) =
        (folders.next(), folders.next(), folders.next())
    else {
        return false;
    };
    macos.file_name() == Some(OsStr::new("MacOS"))
        && contents.file_name() == Some(OsStr::new("Contents"))
        && bundle.extension() == Some(OsStr::new("app"))
}

fn in_app_image(executable: &Path, app_dir: &Path) -> bool {
    app_dir.is_absolute() && executable.starts_with(app_dir)
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
pub use first_launch::ensure_game_folder;

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn ensure_game_folder() -> bool {
    true
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
mod first_launch {
    #[cfg(any(target_os = "macos", test))]
    use std::ffi::OsStr;
    use std::path::{Path, PathBuf};

    use anyhow::{Context, Result};
    #[cfg(target_os = "macos")]
    use objc2::MainThreadMarker;

    use crate::assets::asset_manager::holds_master_archives;
    use crate::util::config::{GameConfig, set_paths_key};

    const CONFIG_TEMPLATE: &str = include_str!("../../config.toml.example");

    const SEARCH_DEPTH: usize = 6;

    #[cfg(any(target_os = "linux", test))]
    const STEAM_GAME: &str = "steamapps/common/Command & Conquer Red Alert II";

    const SEARCH_LIMIT: usize = 20_000;

    const WINDOWS_FOLDERS: [&str; 3] = ["windows", "users", "programdata"];

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) enum Offer {
        Use,
        ChooseAnother,
        Quit,
    }

    pub(super) trait Player {

        fn offer(&mut self, folder: &Path) -> Result<Offer>;

        fn choose(&mut self, start: Option<&Path>, retry: bool) -> Result<Option<PathBuf>>;
    }

    pub fn ensure_game_folder() -> bool {
        let asked = (|| -> Result<bool> {
            let data_folder = std::env::current_dir()?;
            let executable = std::env::current_exe()?;
            let home = PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?);
            let mut dialogs = SystemDialogs::new()?;
            #[cfg(target_os = "macos")]
            let find = || find_mac_game_folders(&home, Path::new("/Applications"));
            #[cfg(target_os = "linux")]
            let find = || find_linux_game_folders(&home);
            ensure_game_folder_with(&data_folder, &executable, find, &mut dialogs)
        })();
        asked.unwrap_or_else(|error| {

            log::warn!("Could not set up the game folder: {error:#}");
            true
        })
    }

    pub(super) fn ensure_game_folder_with(
        data_folder: &Path,
        executable: &Path,
        find: impl FnOnce() -> Vec<PathBuf>,
        player: &mut impl Player,
    ) -> Result<bool> {

        match GameConfig::load_from(data_folder, executable) {
            Ok(config) if !holds_master_archives(&config.paths.ra2_dir) => {}
            _ => return Ok(true),
        }
        let found = find();
        log::info!("Yuri's Revenge folders found: {found:?}");
        let offered = match found.first() {
            Some(folder) => match player.offer(folder)? {
                Offer::Use => Some(folder.clone()),
                Offer::ChooseAnother => None,
                Offer::Quit => return Ok(false),
            },
            None => None,
        };
        let folder = match offered {
            Some(folder) => folder,
            None => {

                let start = found.first().and_then(|folder| folder.parent());
                let mut retry = false;
                loop {
                    let Some(folder) = player.choose(start, retry)? else {
                        return Ok(false);
                    };
                    if holds_master_archives(&folder) {
                        break folder;
                    }
                    log::info!("No ra2md.mix and ra2.mix in {}", folder.display());
                    retry = true;
                }
            }
        };

        let ra2_dir = folder
            .to_str()
            .context("The game folder's path is not valid UTF-8")?;
        let path = data_folder.join("config.toml");
        let config = match std::fs::read_to_string(&path) {
            Ok(config) => set_paths_key(&config, "ra2_dir", ra2_dir),

            Err(error) if error.kind() == std::io::ErrorKind::NotFound => set_paths_key(
                &set_paths_key(CONFIG_TEMPLATE, "ra2_dir", ra2_dir),
                "settings_dir",
                ".",
            ),
            Err(error) => {
                return Err(error).with_context(|| format!("Failed to read {}", path.display()));
            }
        };
        std::fs::write(&path, config)
            .with_context(|| format!("Failed to write {}", path.display()))?;
        log::info!("Game folder {ra2_dir} written to {}", path.display());
        Ok(true)
    }

    #[cfg(any(target_os = "macos", test))]
    pub(super) fn find_mac_game_folders(home: &Path, applications: &Path) -> Vec<PathBuf> {
        let mut drives = Vec::new();
        let app_folders = [
            Some(applications.to_path_buf()),
            real_folder(home, "Applications"),
        ];
        for folder in app_folders.iter().flatten() {
            for app in subfolders(folder).filter(|app| app.extension() == Some(OsStr::new("app"))) {
                drives.extend(real_folder(&app, "Contents/SharedSupport/prefix/drive_c"));

                drives.extend(real_folder(&app, "Contents/Resources/drive_c"));
            }
        }
        if let Some(bottles) = real_folder(home, "Library/Application Support/CrossOver/Bottles") {
            drives
                .extend(subfolders(&bottles).filter_map(|bottle| real_folder(&bottle, "drive_c")));
        }
        drives.extend(real_folder(home, ".wine/drive_c"));

        let mut found = Vec::with_capacity(drives.len());
        for drive in &drives {
            game_folders_below(drive, &mut found);
        }
        found.sort();
        found
    }

    #[cfg(any(target_os = "linux", test))]
    pub(super) fn find_linux_game_folders(home: &Path) -> Vec<PathBuf> {
        let mut found = Vec::new();
        for steam in [
            ".local/share/Steam",
            ".var/app/com.valvesoftware.Steam/.local/share/Steam",
            "snap/steam/common/.local/share/Steam",
        ] {
            for library in steam_libraries(&home.join(steam)) {
                let game = library.join(STEAM_GAME);
                if holds_master_archives(&game) {
                    found.push(game);
                }
            }
        }
        let mut prefixes = vec![home.join(".wine")];
        for folder in [
            "Games",
            ".local/share/bottles/bottles",
            ".var/app/com.usebottles.bottles/data/bottles/bottles",
            ".PlayOnLinux/wineprefix",
            ".cxoffice",
        ] {
            prefixes.extend(subfolders(&home.join(folder)));
        }
        for drive in prefixes.iter().map(|prefix| prefix.join("drive_c")) {
            if drive.is_dir() {
                game_folders_below(&drive, &mut found);
            }
        }
        found.sort();

        found.dedup();
        found
    }

    #[cfg(any(target_os = "linux", test))]
    fn steam_libraries(steam: &Path) -> Vec<PathBuf> {
        let mut libraries = vec![steam.to_path_buf()];
        if let Ok(list) = std::fs::read_to_string(steam.join("steamapps/libraryfolders.vdf")) {
            libraries.extend(list.lines().filter_map(steam_library_path));
        }
        libraries
    }

    #[cfg(any(target_os = "linux", test))]
    pub(super) fn steam_library_path(line: &str) -> Option<PathBuf> {
        let value = line.trim().strip_prefix("\"path\"")?.trim_start();
        let value = value.strip_prefix('"')?;
        let end = value.find('"').filter(|&end| end > 0)?;
        Some(PathBuf::from(value[..end].replace("\\\\", "\\")))
    }

    #[cfg(any(target_os = "macos", test))]
    fn real_folder(folder: &Path, below: &str) -> Option<PathBuf> {
        let mut path = folder.to_path_buf();
        for name in below.split('/') {
            path.push(name);
            if !std::fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_dir()) {
                return None;
            }
        }
        Some(path)
    }

    fn game_folders_below(drive: &Path, found: &mut Vec<PathBuf>) {
        let mut pending = vec![(drive.to_path_buf(), 0)];
        let mut read = 0;
        while let Some((folder, depth)) = pending.pop() {
            if read == SEARCH_LIMIT {
                log::warn!(
                    "Stopped looking for the game after {read} folders in {}",
                    drive.display()
                );
                return;
            }
            read += 1;
            if holds_master_archives(&folder) {
                found.push(folder.clone());
            }
            if depth < SEARCH_DEPTH {
                let below = subfolders(&folder).filter(|sub| {
                    let name = sub.file_name().unwrap_or_default().to_string_lossy();
                    !name.starts_with('.')
                        && (depth > 0
                            || !WINDOWS_FOLDERS.iter().any(|w| name.eq_ignore_ascii_case(w)))
                });
                pending.extend(below.map(|sub| (sub, depth + 1)));
            }
        }
    }

    fn subfolders(folder: &Path) -> impl Iterator<Item = PathBuf> {
        std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .map(|entry| entry.path())
    }

    struct Text {
        found: String,
        found_at: String,
        use_folder: String,
        choose_another: String,
        quit: String,
        choose: String,
        retry: String,
    }

    impl Text {
        fn new() -> Self {
            use crate::i18n::tr;
            Self {
                found: tr("JIM:GameFolderFound"),
                found_at: tr("JIM:GameFolderFoundAt"),
                use_folder: tr("JIM:UseThisFolder"),
                choose_another: tr("JIM:ChooseAnotherFolder"),
                quit: tr("JIM:Quit"),
                choose: tr("JIM:ChooseGameFolder"),
                retry: tr("JIM:ChooseGameFolderAgain"),
            }
        }
    }

    #[cfg(target_os = "macos")]
    struct SystemDialogs {
        mtm: MainThreadMarker,
        text: Text,
    }

    #[cfg(target_os = "macos")]
    impl SystemDialogs {
        fn new() -> Result<Self> {
            let mtm = MainThreadMarker::new()
                .context("The game folder questions need the main thread")?;
            Ok(Self {
                mtm,
                text: Text::new(),
            })
        }
    }

    #[cfg(target_os = "macos")]
    impl Player for SystemDialogs {
        fn offer(&mut self, folder: &Path) -> Result<Offer> {
            use objc2_app_kit::{
                NSAlertFirstButtonReturn, NSAlertSecondButtonReturn, NSAlertStyle,
            };

            let response = crate::app::system_dialog::alert(
                self.mtm,
                NSAlertStyle::Warning,
                &self.text.found,
                &format!("{}\n{}", self.text.found_at, folder.display()),
                &[
                    self.text.use_folder.as_str(),
                    &self.text.choose_another,
                    &self.text.quit,
                ],
            );
            Ok(if response == NSAlertFirstButtonReturn {
                Offer::Use
            } else if response == NSAlertSecondButtonReturn {
                Offer::ChooseAnother
            } else {
                Offer::Quit
            })
        }

        fn choose(&mut self, start: Option<&Path>, retry: bool) -> Result<Option<PathBuf>> {
            use objc2_app_kit::{NSModalResponseOK, NSOpenPanel};
            use objc2_foundation::{NSString, NSURL};

            let panel = NSOpenPanel::openPanel(self.mtm);
            panel.setCanChooseDirectories(true);
            panel.setCanChooseFiles(false);
            panel.setAllowsMultipleSelection(false);

            panel.setTreatsFilePackagesAsDirectories(true);
            panel.setPrompt(Some(&NSString::from_str(&self.text.use_folder)));
            let message = if retry {
                &self.text.retry
            } else {
                &self.text.choose
            };
            panel.setMessage(Some(&NSString::from_str(message)));
            if let Some(start) = start.and_then(NSURL::from_directory_path) {
                panel.setDirectoryURL(Some(&start));
            }
            if panel.runModal() != NSModalResponseOK {
                return Ok(None);
            }
            panel
                .URL()
                .and_then(|url| url.to_file_path())
                .context("The folder chooser returned no folder")
                .map(Some)
        }
    }

    #[cfg(target_os = "linux")]
    struct SystemDialogs {
        tool: Option<DialogTool>,
        text: Text,
    }

    #[cfg(target_os = "linux")]
    use crate::app::system_dialog::DialogTool;

    #[cfg(target_os = "linux")]
    impl SystemDialogs {
        fn new() -> Result<Self> {
            let tool = DialogTool::installed();
            if tool.is_none() {
                log::warn!("Neither zenity nor kdialog is installed to ask for the game folder");
            }
            Ok(Self {
                tool,
                text: Text::new(),
            })
        }
    }

    #[cfg(target_os = "linux")]
    fn printed_folder(mut stdout: Vec<u8>) -> PathBuf {
        use std::os::unix::ffi::OsStringExt;

        if stdout.last() == Some(&b'\n') {
            stdout.pop();
        }
        PathBuf::from(std::ffi::OsString::from_vec(stdout))
    }

    #[cfg(target_os = "linux")]
    impl Player for SystemDialogs {
        fn offer(&mut self, folder: &Path) -> Result<Offer> {
            use std::process::Command;

            let text = &self.text;
            let question = format!("{}\n\n{}\n{}", text.found, text.found_at, folder.display());
            Ok(match self.tool {
                None => Offer::Use,

                Some(DialogTool::Zenity) => {
                    let output = Command::new("zenity")
                        .args(["--question", "--no-wrap", "--no-markup", "--title=JIMAO"])
                        .arg(format!("--text={question}"))
                        .arg(format!("--ok-label={}", text.use_folder))
                        .arg(format!("--cancel-label={}", text.quit))
                        .arg(format!("--extra-button={}", text.choose_another))
                        .output()
                        .context("Could not run zenity")?;
                    match output.status.code() {
                        Some(0) => Offer::Use,
                        Some(1) if output.stdout.trim_ascii() == text.choose_another.as_bytes() => {
                            Offer::ChooseAnother
                        }
                        Some(1) => Offer::Quit,
                        _ => anyhow::bail!("zenity failed: {}", output.status),
                    }
                }
                Some(DialogTool::Kdialog) => {
                    let status = Command::new("kdialog")
                        .args(["--title", "JIMAO", "--yes-label", &text.use_folder])
                        .args([
                            "--no-label",
                            &text.choose_another,
                            "--cancel-label",
                            &text.quit,
                        ])
                        .arg("--yesnocancel")
                        .arg(question)
                        .status()
                        .context("Could not run kdialog")?;
                    match status.code() {
                        Some(0) => Offer::Use,
                        Some(1) => Offer::ChooseAnother,
                        Some(2) => Offer::Quit,
                        _ => anyhow::bail!("kdialog failed: {status}"),
                    }
                }
            })
        }

        fn choose(&mut self, start: Option<&Path>, retry: bool) -> Result<Option<PathBuf>> {
            use std::process::Command;

            let message = if retry {
                &self.text.retry
            } else {
                &self.text.choose
            };
            let (program, output) = match self.tool {
                None => anyhow::bail!("There is no folder chooser to ask for the game folder"),
                Some(DialogTool::Zenity) => {
                    let mut command = Command::new("zenity");
                    command
                        .args(["--file-selection", "--directory"])
                        .arg(format!("--title={message}"));
                    if let Some(start) = start {

                        command.arg(format!("--filename={}/", start.display()));
                    }
                    ("zenity", command.output())
                }
                Some(DialogTool::Kdialog) => {
                    let mut command = Command::new("kdialog");
                    command
                        .args(["--title", message, "--getexistingdirectory"])
                        .args(start);
                    ("kdialog", command.output())
                }
            };
            let output = output.with_context(|| format!("Could not run {program}"))?;
            match output.status.code() {
                Some(0) => Ok(Some(printed_folder(output.stdout))),
                Some(1) => Ok(None),
                _ => anyhow::bail!("{program} failed: {}", output.status),
            }
        }
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn only_an_executable_inside_an_app_bundle_counts() {
        assert!(in_app_bundle(Path::new(
            "/Applications/JIMAO.app/Contents/MacOS/JIMAO"
        )));
        assert!(!in_app_bundle(Path::new(
            "/Users/<you>/jimao/target/release/jimao"
        )));
        assert!(!in_app_bundle(Path::new("/Contents/MacOS/jimao")));
    }

    #[cfg(unix)]
    #[test]
    fn only_an_executable_inside_its_own_app_image_counts() {
        let mount = Path::new("/tmp/.mount_JIMAOXyZ");
        assert!(in_app_image(&mount.join("usr/bin/jimao"), mount));

        assert!(!in_app_image(
            Path::new("/home/<you>/jimao/jimao"),
            Path::new("/tmp/.mount_TerminalAbC")
        ));
        assert!(!in_app_image(Path::new("usr/bin/jimao"), Path::new("")));
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    mod first_launch {
        use std::path::{Path, PathBuf};

        use anyhow::Result;

        use super::super::first_launch::{
            Offer, Player, ensure_game_folder_with, find_linux_game_folders, find_mac_game_folders,
            steam_library_path,
        };
        use crate::util::config::GameConfig;

        struct Fixture {
            root: PathBuf,
            data: PathBuf,
            executable: PathBuf,
            game: PathBuf,
        }

        impl Fixture {
            fn new() -> Self {
                static NEXT: std::sync::atomic::AtomicUsize =
                    std::sync::atomic::AtomicUsize::new(0);
                let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let root = std::env::temp_dir()
                    .join(format!("jimao-app-bundle-{}-{id}", std::process::id()));
                let data = root.join("data");
                std::fs::create_dir_all(&data).unwrap();
                let game = root.join("Yuri's Revenge 유리의 복수");
                write_masters(&game, ["RA2MD.MIX", "ra2.mix"]);
                let executable = root.join("JIMAO.app/Contents/MacOS/JIMAO");
                Self {
                    root,
                    data,
                    executable,
                    game,
                }
            }

            fn ensure(&self, found: &[&Path], player: &mut Script) -> bool {
                let found = found.iter().map(|path| path.to_path_buf()).collect();
                ensure_game_folder_with(&self.data, &self.executable, || found, player).unwrap()
            }

            fn load(&self) -> GameConfig {
                GameConfig::load_from(&self.data, &self.executable).unwrap()
            }
        }

        impl Drop for Fixture {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.root);
            }
        }

        fn write_masters<const N: usize>(folder: &Path, names: [&str; N]) {
            std::fs::create_dir_all(folder).unwrap();
            for name in names {
                std::fs::write(folder.join(name), b"").unwrap();
            }
        }

        #[derive(Default)]
        struct Script {
            offers: Vec<Offer>,
            choices: Vec<Option<PathBuf>>,
            asked: Vec<String>,
        }

        impl Player for Script {
            fn offer(&mut self, folder: &Path) -> Result<Offer> {
                self.asked.push(format!("offer {}", folder.display()));
                Ok(self.offers.remove(0))
            }

            fn choose(&mut self, start: Option<&Path>, retry: bool) -> Result<Option<PathBuf>> {
                self.asked
                    .push(format!("choose from {start:?}, retry {retry}"));
                Ok(self.choices.remove(0))
            }
        }

        #[test]
        fn a_found_game_folder_takes_one_answer() {
            let fixture = Fixture::new();
            let mut player = Script {
                offers: vec![Offer::Use],
                ..Script::default()
            };
            assert!(fixture.ensure(&[fixture.game.as_path()], &mut player));
            assert_eq!(player.asked, [format!("offer {}", fixture.game.display())]);

            let config = fixture.load();
            assert_eq!(config.paths.ra2_dir, fixture.game);
            assert_eq!(config.paths.settings_dir(), fixture.data);
            let written = std::fs::read_to_string(fixture.data.join("config.toml")).unwrap();
            assert!(written.contains("[graphics]"), "{written}");

            let mut silent = Script::default();
            assert!(fixture.ensure(&[], &mut silent));
            assert!(silent.asked.is_empty());
        }

        #[test]
        fn another_folder_is_chosen_beside_the_found_one_until_it_holds_the_game() {
            let fixture = Fixture::new();
            let found = fixture.root.join("prefix/drive_c/YuriRevenge");
            write_masters(&found, ["ra2md.mix", "ra2.mix"]);
            let wrong = fixture.root.join("wrong");
            std::fs::create_dir(&wrong).unwrap();
            let mut player = Script {
                offers: vec![Offer::ChooseAnother],
                choices: vec![Some(wrong), Some(fixture.game.clone())],
                ..Script::default()
            };
            assert!(fixture.ensure(&[found.as_path()], &mut player));
            let start = found.parent().unwrap();
            assert_eq!(
                player.asked,
                [
                    format!("offer {}", found.display()),
                    format!("choose from {:?}, retry false", Some(start)),
                    format!("choose from {:?}, retry true", Some(start)),
                ]
            );
            assert_eq!(fixture.load().paths.ra2_dir, fixture.game);
        }

        #[test]
        fn quitting_or_cancelling_writes_nothing() {
            let fixture = Fixture::new();
            let config = fixture.data.join("config.toml");
            let mut quits = Script {
                offers: vec![Offer::Quit],
                ..Script::default()
            };
            assert!(!fixture.ensure(&[fixture.game.as_path()], &mut quits));
            let mut cancels = Script {
                choices: vec![None],
                ..Script::default()
            };
            assert!(!fixture.ensure(&[], &mut cancels));
            assert_eq!(cancels.asked, ["choose from None, retry false"]);
            assert!(!config.exists());
        }

        #[test]
        fn a_moved_game_folder_is_set_up_again_keeping_other_settings() {
            let fixture = Fixture::new();
            std::fs::write(
                fixture.data.join("config.toml"),
                "[paths]\nra2_dir = 'moved away'\nsettings_dir = '.'\n[profile]\nname = '지휘관'\n",
            )
            .unwrap();
            let mut player = Script {
                offers: vec![Offer::Use],
                ..Script::default()
            };
            assert!(fixture.ensure(&[fixture.game.as_path()], &mut player));
            let config = fixture.load();
            assert_eq!(config.paths.ra2_dir, fixture.game);
            assert_eq!(config.paths.settings_dir(), fixture.data);
            assert_eq!(config.profile.player_name(), Some("지휘관"));
        }

        #[test]
        fn a_broken_config_is_left_to_the_error_screen() {
            let fixture = Fixture::new();
            let config = fixture.data.join("config.toml");
            std::fs::write(&config, "[broken").unwrap();
            let mut player = Script::default();
            assert!(fixture.ensure(&[fixture.game.as_path()], &mut player));
            assert!(player.asked.is_empty());
            assert_eq!(std::fs::read_to_string(&config).unwrap(), "[broken");
        }

        #[test]
        fn the_search_finds_the_game_in_wrapper_apps_bottles_and_wine() {
            let fixture = Fixture::new();
            let applications = fixture.root.join("Applications");
            let home = fixture.root.join("home");
            let porting_kit =
                applications.join("C C Red Alert 2.app/Contents/SharedSupport/prefix/drive_c");
            let old_wineskin = home.join("Applications/RA2.app/Contents/Resources/drive_c");
            let steam = home.join(
                "Library/Application Support/CrossOver/Bottles/Steam/drive_c/Program Files (x86)/\
                 Steam/steamapps/common/Command & Conquer Red Alert II",
            );
            let wine = home.join(".wine/drive_c");
            write_masters(&porting_kit.join("YuriRevenge"), ["RA2MD.MIX", "RA2.MIX"]);
            write_masters(&old_wineskin.join("Westwood/RA2"), ["ra2md.mix", "ra2.mix"]);
            write_masters(&steam, ["ra2md.mix", "ra2.mix"]);

            write_masters(&wine.join("Games/Half"), ["ra2md.mix"]);
            write_masters(
                &porting_kit.join("windows/system32"),
                ["ra2md.mix", "ra2.mix"],
            );
            write_masters(&wine.join(".cache/RA2"), ["ra2md.mix", "ra2.mix"]);
            write_masters(&wine.join("a/b/c/d/e/f/g"), ["ra2md.mix", "ra2.mix"]);

            assert_eq!(
                find_mac_game_folders(&home, &applications),
                [
                    porting_kit.join("YuriRevenge"),
                    old_wineskin.join("Westwood/RA2"),
                    steam,
                ]
            );
            assert!(
                find_mac_game_folders(&fixture.root.join("nobody"), &fixture.root.join("none"))
                    .is_empty()
            );
        }

        #[test]
        fn the_search_follows_no_link_out_of_a_prefix() {
            use std::os::unix::fs::symlink;

            let fixture = Fixture::new();
            let applications = fixture.root.join("Applications");
            let home = fixture.root.join("home");

            let wrapper = applications.join("RA2.app/Contents/SharedSupport/prefix");
            write_masters(&wrapper.join("drive_c/RA2"), ["ra2md.mix", "ra2.mix"]);
            let elsewhere = fixture.root.join("Documents/prefix");
            write_masters(&elsewhere.join("drive_c/RA2"), ["ra2md.mix", "ra2.mix"]);
            let linked = applications.join("Linked.app/Contents/SharedSupport/prefix");
            std::fs::create_dir_all(&linked).unwrap();
            symlink(elsewhere.join("drive_c"), linked.join("drive_c")).unwrap();
            std::fs::create_dir_all(home.join("Library/Application Support/CrossOver")).unwrap();
            symlink(
                fixture.root.join("Documents"),
                home.join("Library/Application Support/CrossOver/Bottles"),
            )
            .unwrap();
            symlink(&elsewhere, home.join(".wine")).unwrap();

            assert_eq!(
                find_mac_game_folders(&home, &applications),
                [wrapper.join("drive_c/RA2")]
            );
        }

        #[test]
        fn the_linux_search_finds_steam_libraries_and_wine_prefixes() {
            let fixture = Fixture::new();
            let home = fixture.root.join("home");
            let steam = home.join(".local/share/Steam");
            let library = fixture.root.join("Games drive/Steam Library 게임");
            let in_library = library.join("steamapps/common/Command & Conquer Red Alert II");
            let flatpak = home.join(
                ".var/app/com.valvesoftware.Steam/.local/share/Steam/steamapps/common/\
                 Command & Conquer Red Alert II",
            );
            let lutris = home.join("Games/ea-app/drive_c/Program Files/EA Games/RA2");
            let bottle = home.join(".local/share/bottles/bottles/EA/drive_c/Games/YR");
            write_masters(&in_library, ["RA2MD.MIX", "ra2.mix"]);
            write_masters(&flatpak, ["ra2md.mix", "ra2.mix"]);
            write_masters(&lutris, ["ra2md.mix", "ra2.mix"]);
            write_masters(&bottle, ["ra2md.mix", "ra2.mix"]);

            std::fs::create_dir_all(steam.join("steamapps")).unwrap();
            std::fs::write(
                steam.join("steamapps/libraryfolders.vdf"),
                format!(
                    "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n\
                     \t\"1\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}\n",
                    steam.display(),
                    library.display()
                ),
            )
            .unwrap();
            write_masters(
                &steam.join("steamapps/common/Command & Conquer Red Alert II"),
                ["ra2md.mix", "ra2.mix"],
            );

            write_masters(
                &steam.join("steamapps/common/RA2"),
                ["ra2md.mix", "ra2.mix"],
            );
            write_masters(&home.join("Games/loose/RA2"), ["ra2md.mix", "ra2.mix"]);

            let mut expected = vec![
                steam.join("steamapps/common/Command & Conquer Red Alert II"),
                in_library,
                flatpak,
                lutris,
                bottle,
            ];
            expected.sort();
            assert_eq!(find_linux_game_folders(&home), expected);
            assert!(find_linux_game_folders(&fixture.root.join("nobody")).is_empty());
        }

        #[test]
        fn steam_library_lines_give_their_folder() {
            assert_eq!(
                steam_library_path("\t\t\"path\"\t\t\"/mnt/games/SteamLibrary\""),
                Some(PathBuf::from("/mnt/games/SteamLibrary"))
            );
            assert_eq!(
                steam_library_path(r#""path" "D:\\Steam Library""#),
                Some(PathBuf::from(r"D:\Steam Library"))
            );
            for other in [
                "\t\t\"label\"\t\t\"\"",
                "\t\t\"path\"\t\t\"\"",
                "\"pathname\" \"/x\"",
                "\"path\"",
            ] {
                assert_eq!(steam_library_path(other), None, "{other}");
            }
        }
    }
}

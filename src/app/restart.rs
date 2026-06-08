use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy)]
#[repr(u8)]
enum Restart {
    Mod = 1,
    Edition,
    #[cfg(windows)]
    GameFolder,
}

static ASKED: AtomicU8 = AtomicU8::new(0);

pub(crate) fn ask() {
    ASKED.store(Restart::Mod as u8, Ordering::Relaxed);
}

pub(crate) fn ask_for_edition() {
    ASKED.store(Restart::Edition as u8, Ordering::Relaxed);
}

#[cfg(windows)]
pub(super) fn ask_for_game_folder() {
    ASKED.store(Restart::GameFolder as u8, Ordering::Relaxed);
}

pub(crate) fn start_again_if_asked() {

    let restart = match ASKED.swap(0, Ordering::Relaxed) {
        x if x == Restart::Mod as u8 => Restart::Mod,
        x if x == Restart::Edition as u8 => Restart::Edition,
        #[cfg(windows)]
        x if x == Restart::GameFolder as u8 => Restart::GameFolder,
        _ => return,
    };
    if cfg!(target_os = "android") {
        return;
    }
    let started = std::env::current_exe().and_then(|executable| {
        command(
            restart,
            std::env::args_os().skip(1).collect(),
            crate::app::app_bundle::package_path(),
            executable,
        )
        .spawn()
    });
    match started {
        Ok(_) => log::info!("Starting JIMAO again"),
        Err(error) => log::warn!("Could not start JIMAO again: {error}"),
    }
    log::logger().flush();
}

fn command(
    restart: Restart,
    args: Vec<OsString>,
    package: Option<PathBuf>,
    executable: PathBuf,
) -> Command {
    let args = match restart {
        Restart::Mod => {
            crate::app::mods::take_switch(args).map_or_else(|_| Vec::new(), |(_, rest)| rest)
        }
        Restart::Edition => args
            .into_iter()
            .filter(|arg| !arg.eq_ignore_ascii_case("-ra2"))
            .collect(),
        #[cfg(windows)]
        Restart::GameFolder => args,
    };
    let mut command = match package {

        Some(bundle) if bundle.extension().is_some_and(|kind| kind == "app") => {
            let mut open = Command::new("/usr/bin/open");
            open.arg("-n").arg(bundle);
            if !args.is_empty() {
                open.arg("--args");
            }
            open
        }
        Some(image) => crate::app::app_bundle::app_image_start(&image),
        None => Command::new(executable),
    };
    command.args(args);
    command
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn edition_restart_removes_only_the_ra2_override() {
        let args = ["-Ra2", "--mod", "Winter War", "-WIN", "-ra2"]
            .map(Into::into)
            .to_vec();
        let next = command(Restart::Edition, args, None, "/games/jimao".into());
        assert_eq!(
            next.get_args().collect::<Vec<_>>(),
            ["--mod", "Winter War", "-WIN"]
        );
    }

    #[test]
    fn the_next_copy_starts_as_this_one_did_without_its_mod_switch() {
        let args: Vec<OsString> = ["--mod", "Winter War", "-WIN"].map(Into::into).to_vec();
        let plain = command(Restart::Mod, args.clone(), None, "/games/jimao".into());
        assert_eq!(plain.get_program(), "/games/jimao");
        assert_eq!(plain.get_args().collect::<Vec<_>>(), ["-WIN"]);

        let bundle = "/Applications/JIMAO.app";
        let opened = command(Restart::Mod, args, Some(bundle.into()), "/unused".into());
        assert_eq!(opened.get_program(), "/usr/bin/open");
        assert_eq!(
            opened.get_args().collect::<Vec<_>>(),
            ["-n", bundle, "--args", "-WIN"]
        );

        let image = command(
            Restart::Mod,
            Vec::new(),
            Some("/games/JIMAO.AppImage".into()),
            "/unused".into(),
        );
        assert_eq!(image.get_program(), "/games/JIMAO.AppImage");
        assert!(
            image
                .get_envs()
                .any(|(name, value)| name == "APPIMAGE" && value.is_none())
        );
    }
}

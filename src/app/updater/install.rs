use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, ensure};

const JIM_APP_ID: &[u8] = b"{9C9BFC32-A7B8-48ED-A428-72333354BDDB}";

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub(super) struct Hint(pub String);

#[derive(Debug, Clone)]
pub(super) enum Package {

    Windows(PathBuf),

    MacApp(PathBuf),

    AppImage(PathBuf),
}

pub(super) fn package() -> Option<Package> {
    if cfg!(target_os = "windows") {
        let executable = std::env::current_exe().ok()?;
        let folder = executable.parent()?;
        installed_by_jim_setup(folder).then(|| Package::Windows(folder.to_path_buf()))
    } else if cfg!(target_os = "macos") {
        crate::app::app_bundle::package_path().map(Package::MacApp)
    } else {
        crate::app::app_bundle::package_path().map(Package::AppImage)
    }
}

fn installed_by_jim_setup(folder: &Path) -> bool {
    let mut header = [0; 64 + 128];
    let read = std::fs::File::open(folder.join("unins000.dat"))
        .and_then(|mut data| data.read_exact(&mut header));
    read.is_ok()
        && header.starts_with(b"Inno Setup Uninstall Log (b)")
        && header[64..].split(|&byte| byte == 0).next() == Some(JIM_APP_ID)
}

pub(super) fn download_folder() -> Result<PathBuf> {
    Ok(crate::util::config::default_settings_dir()?.join("update"))
}

pub(super) fn check_replaceable(package: &Package) -> Result<()> {
    match package {
        Package::Windows(folder) => {
            ensure!(
                writable_folder(folder),
                Hint(crate::i18n::tr("JIM:UpdateFolderLocked"))
            );
            Ok(())
        }
        Package::MacApp(bundle) => {

            let translocated = bundle
                .components()
                .any(|part| part.as_os_str() == "AppTranslocation");
            ensure!(
                !translocated && bundle.parent().is_some_and(writable_folder),
                Hint(crate::i18n::tr("JIM:UpdateMoveToApplications"))
            );
            Ok(())
        }
        Package::AppImage(image) => {
            ensure!(
                image.parent().is_some_and(writable_folder),
                Hint(crate::i18n::tr("JIM:UpdateAppImageLocked"))
            );
            Ok(())
        }
    }
}

fn writable_folder(folder: &Path) -> bool {
    let probe = folder.join(format!(".jimao-update-{}", std::process::id()));
    let writable = std::fs::File::create(&probe).is_ok();
    let _ = std::fs::remove_file(&probe);
    writable
}

pub(super) fn stage(package: &Package, installer: &Path) -> Result<Command> {
    match package {
        Package::Windows(folder) => Ok(windows_setup(folder, installer)),
        Package::MacApp(bundle) => replace_app_bundle(bundle, installer),
        Package::AppImage(image) => replace_app_image(image, installer),
    }
}

fn windows_setup(folder: &Path, installer: &Path) -> Command {
    let mut command = Command::new(installer);
    command
        .args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-"])
        .arg(format!("/UPDATE={}", std::process::id()))
        .arg(format!("/DIR={}", folder.display()))
        .arg(format!(
            "/LOG={}",
            installer.with_extension("log").display()
        ));
    command
}

fn replace_app_bundle(bundle: &Path, image: &Path) -> Result<Command> {
    let folder = bundle.parent().context("the app bundle has no folder")?;

    let staging = folder.join(".JIMAO-update");
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir(&staging)
        .with_context(|| format!("cannot create {}", staging.display()))?;
    let mount = image.with_extension("mount");
    let _ = std::fs::remove_dir_all(&mount);
    std::fs::create_dir_all(&mount)?;
    run(Command::new("/usr/bin/hdiutil")
        .args([
            "attach",
            "-nobrowse",
            "-readonly",
            "-noautoopen",
            "-mountpoint",
        ])
        .arg(&mount)
        .arg(image))?;
    let new_bundle = staging.join("JIMAO.app");
    let copied = run(Command::new("/usr/bin/ditto")
        .arg(mount.join("JIMAO.app"))
        .arg(&new_bundle));
    if let Err(error) = run(Command::new("/usr/bin/hdiutil")
        .args(["detach", "-force"])
        .arg(&mount))
    {
        log::warn!("Updater: {error:#}");
    }
    copied?;

    run(Command::new("/usr/bin/codesign")
        .args(["--verify", "--strict"])
        .arg(&new_bundle))?;
    let old_bundle = staging.join("old.app");
    std::fs::rename(bundle, &old_bundle)
        .with_context(|| format!("cannot move {}", bundle.display()))?;
    if let Err(error) = std::fs::rename(&new_bundle, bundle) {
        let _ = std::fs::rename(&old_bundle, bundle);
        return Err(error).with_context(|| format!("cannot replace {}", bundle.display()));
    }
    let mut open = Command::new("/usr/bin/open");
    open.arg(bundle);
    Ok(after_exit(&open, Some(&staging)))
}

fn replace_app_image(image: &Path, download: &Path) -> Result<Command> {
    let name = image.file_name().context("the AppImage has no file name")?;
    let staged = image.with_file_name(format!(".{}.update", name.to_string_lossy()));
    std::fs::copy(download, &staged)
        .with_context(|| format!("cannot write {}", staged.display()))?;
    let replaced = make_executable(&staged)
        .and_then(|()| std::fs::File::open(&staged)?.sync_all())
        .and_then(|()| std::fs::rename(&staged, image));
    if replaced.is_err() {
        let _ = std::fs::remove_file(&staged);
    }
    replaced.with_context(|| format!("cannot replace {}", image.display()))?;
    let start = crate::app::app_bundle::app_image_start(image);
    Ok(after_exit(&start, None))
}

#[cfg(unix)]
fn make_executable(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
fn make_executable(_: &Path) -> std::io::Result<()> {
    Ok(())
}

fn after_exit(program: &Command, cleanup: Option<&Path>) -> Command {
    let mut command = Command::new("/bin/sh");
    command
        .arg("-c")
        .arg(
            "cleanup=$1; shift\n\
             while read -r line; do :; done\n\
             [ -z \"$cleanup\" ] || rm -rf -- \"$cleanup\"\n\
             exec \"$@\" </dev/null",
        )
        .arg("jimao-restart")
        .arg(cleanup.map_or_else(Default::default, Path::as_os_str))
        .arg(program.get_program())
        .args(program.get_args())
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for (variable, value) in program.get_envs() {
        match value {
            Some(value) => command.env(variable, value),
            None => command.env_remove(variable),
        };
    }
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    command
}

fn run(command: &mut Command) -> Result<()> {
    let output = command
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("cannot run {}", command.get_program().to_string_lossy()))?;
    ensure!(
        output.status.success(),
        "{} failed: {}",
        command.get_program().to_string_lossy(),
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(())
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn only_jim_setups_uninstaller_marks_its_install_folder() {
        let folder =
            std::env::temp_dir().join(format!("jimao-update-install-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let write_uninstall_data = |app_id: &[u8]| {
            let mut header = b"Inno Setup Uninstall Log (b) 64-bit".to_vec();
            header.resize(64, 0);
            header.extend_from_slice(app_id);
            header.resize(448, 0);
            std::fs::write(folder.join("unins000.dat"), header).unwrap();
        };
        write_uninstall_data(b"{1B2C3D4E-0000-4000-8000-000000000000}");
        assert!(!installed_by_jim_setup(&folder));
        write_uninstall_data(JIM_APP_ID);
        assert!(installed_by_jim_setup(&folder));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn the_restart_waits_until_this_process_lets_go_of_it() {
        let folder =
            std::env::temp_dir().join(format!("jimao-update-restart-{}", std::process::id()));
        let staging = folder.join("staging");
        std::fs::create_dir_all(&staging).unwrap();
        let started = folder.join("started");
        let mut start = Command::new("touch");
        start.arg(&started);
        let mut helper = after_exit(&start, Some(&staging)).spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(!started.exists() && staging.exists());

        drop(helper.stdin.take());
        helper.wait().unwrap();
        assert!(started.exists() && !staging.exists());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}

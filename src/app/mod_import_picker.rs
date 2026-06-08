#[cfg(not(target_os = "android"))]
use std::{io, path::PathBuf};

#[cfg(not(target_os = "android"))]
use crate::app::state::PlatformWindow;

#[cfg(target_os = "android")]
pub(super) fn available() -> bool {
    crate::util::mod_actions::available()
}

#[cfg(any(windows, target_os = "macos"))]
pub(super) const fn available() -> bool {
    true
}

#[cfg(target_os = "linux")]
pub(super) fn available() -> bool {
    super::system_dialog::DialogTool::installed().is_some()
}

#[cfg(target_os = "macos")]
fn pick_kind(
    _window: &PlatformWindow,
    title: &str,
    selection: Selection,
) -> io::Result<Vec<PathBuf>> {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSModalResponseOK, NSOpenPanel};
    use objc2_foundation::{NSArray, NSString};

    let main = MainThreadMarker::new()
        .ok_or_else(|| io::Error::other("the file chooser needs the main thread"))?;
    let panel = NSOpenPanel::openPanel(main);
    let invitation = selection == Selection::Invitation;
    panel.setCanChooseFiles(true);
    panel.setCanChooseDirectories(!invitation);
    panel.setAllowsMultipleSelection(!invitation);
    panel.setResolvesAliases(false);
    panel.setTitle(Some(&NSString::from_str(title)));
    let types = if invitation {
        panel.setMessage(None);
        NSArray::from_retained_slice(&[NSString::from_str("json")])
    } else {
        let message = crate::i18n::tr("JIM:ModImportMacMultiSelect");
        panel.setMessage(Some(&NSString::from_str(&message)));
        NSArray::from_retained_slice(&[
            NSString::from_str("zip"),
            NSString::from_str("public.folder"),
        ])
    };

    #[expect(
        deprecated,
        reason = "takes extensions; its UTType replacement is not bound here"
    )]
    panel.setAllowedFileTypes(Some(&types));
    if panel.runModal() != NSModalResponseOK {
        return Ok(Vec::new());
    }
    panel
        .URLs()
        .to_vec()
        .into_iter()
        .map(|url| {
            url.to_file_path()
                .ok_or_else(|| io::Error::other("the chooser returned an item without a file path"))
        })
        .collect()
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[derive(Clone, Copy, PartialEq, Eq)]
enum Selection {
    Zips,
    #[cfg(any(windows, target_os = "linux"))]
    Folders,
    #[cfg(windows)]
    GameFolder,
    Invitation,
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub(super) fn pick(window: &PlatformWindow, title: &str) -> io::Result<Vec<PathBuf>> {
    pick_kind(window, title, Selection::Zips)
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub(crate) fn pick_invitation_file(
    window: &PlatformWindow,
    title: &str,
) -> io::Result<Option<PathBuf>> {
    let paths = pick_kind(window, title, Selection::Invitation)?;
    if paths.len() > 1 {
        return Err(io::Error::other(
            "the chooser returned more than one invitation",
        ));
    }
    Ok(paths.into_iter().next())
}

#[cfg(any(windows, target_os = "linux"))]
pub(super) fn pick_folders(window: &PlatformWindow, title: &str) -> io::Result<Vec<PathBuf>> {
    pick_kind(window, title, Selection::Folders)
}

#[cfg(windows)]
pub(super) fn pick_game_folder(window: &PlatformWindow, title: &str) -> io::Result<Option<PathBuf>> {
    pick_kind(window, title, Selection::GameFolder).map(|paths| paths.into_iter().next())
}

#[cfg(windows)]
fn pick_kind(
    window: &PlatformWindow,
    title: &str,
    selection: Selection,
) -> io::Result<Vec<PathBuf>> {
    use raw_window_handle::RawWindowHandle;
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::Foundation::{E_UNEXPECTED, ERROR_CANCELLED, HWND};
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoTaskMemFree, CoUninitialize,
    };
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{
        FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR,
        FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, IShellItem, SIGDN_FILESYSPATH,
    };
    use windows::core::{HRESULT, HSTRING, w};

    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { CoUninitialize() };
        }
    }

    let handle = window.window_handle().map_err(io::Error::other)?;
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return Err(io::Error::other("the chooser needs a Win32 window"));
    };
    let owner = HWND(handle.hwnd.get() as *mut std::ffi::c_void);

    let choose = || -> windows::core::Result<Vec<PathBuf>> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let _apartment = Apartment;
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            let mut options = dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR;
            match selection {
                Selection::Zips => {
                    options |= FOS_ALLOWMULTISELECT;
                    dialog.SetFileTypes(&[COMDLG_FILTERSPEC {
                        pszName: w!("ZIP"),
                        pszSpec: w!("*.zip"),
                    }])?;
                }
                Selection::Folders => {
                    options |= FOS_ALLOWMULTISELECT | FOS_PICKFOLDERS;
                }
                Selection::GameFolder => {
                    options = (options & !FOS_ALLOWMULTISELECT) | FOS_PICKFOLDERS;
                }
                Selection::Invitation => {
                    options = (options & !FOS_ALLOWMULTISELECT) | FOS_FILEMUSTEXIST;
                    dialog.SetFileTypes(&[COMDLG_FILTERSPEC {
                        pszName: w!("JSON"),
                        pszSpec: w!("*.json"),
                    }])?;
                }
            }
            dialog.SetOptions(options)?;
            dialog.SetTitle(&HSTRING::from(title))?;
            match dialog.Show(Some(owner)) {
                Err(error) if error.code() == HRESULT::from_win32(ERROR_CANCELLED.0) => {
                    return Ok(Vec::new());
                }
                shown => shown?,
            }
            let path_of = |item: IShellItem| {
                let path = item.GetDisplayName(SIGDN_FILESYSPATH)?;
                if path.is_null() {
                    return Err(windows::core::Error::from_hresult(E_UNEXPECTED));
                }
                let copied = OsString::from_wide(path.as_wide());
                CoTaskMemFree(Some(path.as_ptr().cast()));
                Ok(PathBuf::from(copied))
            };
            if matches!(selection, Selection::Invitation | Selection::GameFolder) {
                return Ok(vec![path_of(dialog.GetResult()?)?]);
            }
            let results = dialog.GetResults()?;
            (0..results.GetCount()?)
                .map(|index| path_of(results.GetItemAt(index)?))
                .collect()
        }
    };
    choose().map_err(io::Error::other)
}

#[cfg(target_os = "linux")]
fn pick_kind(
    _window: &PlatformWindow,
    title: &str,
    selection: Selection,
) -> io::Result<Vec<PathBuf>> {
    use super::system_dialog::DialogTool;
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::process::Command;

    let tool = DialogTool::installed().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "no desktop file chooser is installed",
        )
    })?;
    let (program, mut command, separator) = match tool {
        DialogTool::Zenity => {
            let program = "zenity";
            let mut command = Command::new(program);
            command
                .arg("--file-selection")
                .arg(format!("--title={title}"));
            let separator = if selection == Selection::Invitation {
                None
            } else {
                command.args(["--multiple", "--separator=\x1f"]);
                Some(b'\x1f')
            };
            match selection {
                Selection::Zips => command.arg("--file-filter=ZIP | *.[zZ][iI][pP]"),
                Selection::Folders => command.arg("--directory"),
                Selection::Invitation => command.arg("--file-filter=JSON | *.[jJ][sS][oO][nN]"),
            };
            (program, command, separator)
        }
        DialogTool::Kdialog => {
            let program = "kdialog";
            let mut command = Command::new(program);
            command.args(["--title", title]);
            let separator = match selection {
                Selection::Zips => {
                    command.args([
                        "--multiple",
                        "--separate-output",
                        "--getopenfilename",
                        ".",
                        "*.[zZ][iI][pP]",
                    ]);
                    Some(b'\n')
                }

                Selection::Folders => {
                    command.args(["--getexistingdirectory", "."]);
                    None
                }
                Selection::Invitation => {
                    command.args(["--getopenfilename", ".", "*.[jJ][sS][oO][nN]"]);
                    None
                }
            };
            (program, command, separator)
        }
    };
    let output = command.output()?;
    match output.status.code() {
        Some(0) => {}
        Some(1) => return Ok(Vec::new()),
        _ => return Err(io::Error::other(format!("{program}: {}", output.status))),
    }
    let names = output.stdout.strip_suffix(b"\n").unwrap_or(&output.stdout);
    names
        .split(|byte| separator == Some(*byte))
        .map(|name| {
            let path = PathBuf::from(OsStr::from_bytes(name));
            if !path.is_absolute() || name.contains(&0) {
                return Err(io::Error::other(
                    "the chooser returned an invalid file path",
                ));
            }
            Ok(path)
        })
        .collect()
}

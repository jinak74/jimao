use std::any::Any;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread::ThreadId;

static FATAL_MESSAGES: AtomicBool = AtomicBool::new(false);

static FATAL_MESSAGE_SHOWN: AtomicBool = AtomicBool::new(false);

static MAIN_THREAD: OnceLock<ThreadId> = OnceLock::new();

pub fn enable_fatal_messages() {
    let _ = MAIN_THREAD.set(std::thread::current().id());
    FATAL_MESSAGES.store(true, Ordering::Release);
}

static WORKER_PANIC: Mutex<Option<String>> = Mutex::new(None);

pub fn report_panic(info: &std::panic::PanicHookInfo<'_>) {
    let on_main = MAIN_THREAD.get() == Some(&std::thread::current().id());
    if let Some(what) = note_panic(on_main, info.to_string(), &WORKER_PANIC) {
        show_crash(what);
    }
}

pub fn report_reraised_panic(payload: &(dyn Any + Send)) {
    show_crash(reraised_panic_text(payload, &WORKER_PANIC));
}

fn note_panic(on_main: bool, what: String, worker: &Mutex<Option<String>>) -> Option<String> {
    if on_main {
        return Some(what);
    }
    *worker.lock().unwrap_or_else(PoisonError::into_inner) = Some(what);
    None
}

fn reraised_panic_text(payload: &(dyn Any + Send), worker: &Mutex<Option<String>>) -> String {
    let message = payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("");
    worker
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
        .filter(|what| !message.is_empty() && what.contains(message))
        .unwrap_or_else(|| message.to_owned())
}

fn show_crash(what: String) {
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    let (lost_device, retry) = {
        let lost = crate::render::gpu::lost_device();
        let retry = lost.and_then(|_| crate::app::persistence::startup_backend::record_loss());
        if lost.is_none() {

            crate::app::persistence::startup_backend::forget_start();
        }
        (lost, retry)
    };
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    let (lost_device, retry) = (None, None);
    let (title, text) = crash_message(what, lost_device, retry);
    show_fatal(&title, &text);
}

fn crash_message(
    mut what: String,
    lost_device: Option<&str>,
    retry: Option<wgpu::Backend>,
) -> (String, String) {
    if let Some(error) = lost_device {
        return graphics_lost_message(&GraphicsLost {
            error: error.to_owned(),
            saved: None,
            retry,
        });
    }
    if let Some((end, _)) = what.char_indices().nth(600) {
        what.truncate(end);
        what.push('…');
    }
    (
        crate::i18n::tr("JIM:CrashTitle"),
        crate::i18n::tr_fill("JIM:CrashText", &[("panic", &what), ("log", &log_note())]),
    )
}

pub(crate) fn report_startup_failure(error: &anyhow::Error) {
    if error
        .downcast_ref::<crate::render::gpu::GraphicsUnavailable>()
        .is_some()
    {
        show_fatal(
            &crate::i18n::tr("JIM:GraphicsFailedTitle"),
            &crate::i18n::tr_fill(
                "JIM:GraphicsFailedText",
                &[
                    ("advice", &crate::i18n::tr(GRAPHICS_ADVICE)),
                    ("log", &log_note()),
                    ("error", &format!("{error:#}")),
                ],
            ),
        );
    } else {

        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        crate::app::persistence::startup_backend::forget_start();
        show_fatal(
            &crate::i18n::tr("JIM:StartFailedTitle"),
            &format!("{error:#}\n\n{}", log_note()),
        );
    }
}

pub(crate) fn report_software_renderer(adapter: &str) {
    if FATAL_MESSAGES.load(Ordering::Acquire) {
        let (title, message) = software_renderer_message(adapter);
        show_warning_beside(title, message);
    }
}

fn software_renderer_message(adapter: &str) -> (String, String) {
    (
        crate::i18n::tr("JIM:SoftwareRendererTitle"),
        crate::i18n::tr_fill(
            "JIM:SoftwareRendererText",
            &[
                ("adapter", &adapter),
                ("advice", &crate::i18n::tr(GRAPHICS_ADVICE)),
            ],
        ),
    )
}

pub(crate) fn report_graphics_api_refused(named: wgpu::Backend, used: wgpu::Backend) {
    if FATAL_MESSAGES.load(Ordering::Acquire) {
        let (title, message) = graphics_api_refused_message(named, used);
        show_warning_beside(title, message);
    }
}

fn graphics_api_refused_message(named: wgpu::Backend, used: wgpu::Backend) -> (String, String) {
    use crate::app::persistence::startup_backend::api_name;
    let named = api_name(named);
    (
        crate::i18n::tr_fill("JIM:GraphicsApiRefusedTitle", &[("api", &named)]),
        crate::i18n::tr_fill(
            "JIM:GraphicsApiRefusedText",
            &[
                ("api", &named),
                ("used", &api_name(used)),
                ("log", &log_note()),
            ],
        ),
    )
}

pub(crate) struct GraphicsLost {

    pub(crate) error: String,

    pub(crate) saved: Option<String>,

    pub(crate) retry: Option<wgpu::Backend>,
}

pub(crate) fn report_graphics_lost(lost: &GraphicsLost) {
    let (title, message) = graphics_lost_message(lost);
    show_fatal(&title, &message);
}

fn graphics_lost_message(lost: &GraphicsLost) -> (String, String) {
    let mut text = vec![crate::i18n::tr("JIM:GraphicsLostText")];
    if let Some(name) = &lost.saved {
        text.push(crate::i18n::tr_fill(
            "JIM:GraphicsLostSaved",
            &[("name", name)],
        ));
    }
    if let Some(api) = lost.retry {
        let api = crate::app::persistence::startup_backend::api_name(api);
        text.push(crate::i18n::tr_fill(
            "JIM:GraphicsLostRetry",
            &[("api", &api)],
        ));
    }
    text.push(log_note());
    text.push(crate::i18n::tr_fill(
        "JIM:GraphicsLostDetails",
        &[("error", &lost.error)],
    ));
    (crate::i18n::tr("JIM:GraphicsLostTitle"), text.join("\n\n"))
}

#[cfg(target_os = "windows")]
const GRAPHICS_ADVICE: &str = "JIM:GraphicsAdviceWindows";
#[cfg(target_os = "macos")]
const GRAPHICS_ADVICE: &str = "JIM:GraphicsAdviceMac";
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
const GRAPHICS_ADVICE: &str = "JIM:GraphicsAdviceLinux";

fn log_note() -> String {
    match crate::util::logging::log_file() {
        Some(path) => crate::i18n::tr_fill("JIM:LogFileDetails", &[("path", &path.display())]),
        None => crate::i18n::tr("JIM:NoLogFile"),
    }
}

fn show_fatal(title: &str, message: &str) {
    if !FATAL_MESSAGES.load(Ordering::Acquire) || FATAL_MESSAGE_SHOWN.swap(true, Ordering::AcqRel) {
        return;
    }
    show_error(title, message);
}

#[cfg(target_os = "windows")]
fn show_error(title: &str, message: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        ClipCursor, MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MB_TOPMOST, MessageBoxW, ShowCursor,
    };

    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (message, title) = (wide(message), wide(title));

    unsafe {

        ClipCursor(std::ptr::null());
        for _ in 0..64 {
            if ShowCursor(1) >= 0 {
                break;
            }
        }
        MessageBoxW(
            std::ptr::null_mut(),
            message.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONERROR | MB_TOPMOST | MB_SETFOREGROUND,
        );
    }
}

#[cfg(target_os = "macos")]
fn show_error(title: &str, message: &str) {
    if let Some(mtm) = objc2::MainThreadMarker::new() {
        alert(
            mtm,
            objc2_app_kit::NSAlertStyle::Critical,
            title,
            message,
            &[],
        );
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn alert(
    mtm: objc2::MainThreadMarker,
    style: objc2_app_kit::NSAlertStyle,
    title: &str,
    message: &str,
    buttons: &[&str],
) -> objc2_app_kit::NSModalResponse {
    use objc2_app_kit::NSAlert;
    use objc2_foundation::NSString;

    let alert = NSAlert::new(mtm);
    alert.setAlertStyle(style);
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(message));
    for button in buttons {
        alert.addButtonWithTitle(&NSString::from_str(button));
    }
    alert.runModal()
}

#[cfg(target_os = "linux")]
fn show_error(title: &str, message: &str) {
    use std::process::Command;

    let shown = match DialogTool::installed() {
        Some(DialogTool::Zenity) => Command::new("zenity")
            .args(["--error", "--no-markup", "--title=JIMAO"])
            .arg(format!("--text={title}\n\n{message}"))
            .status()
            .is_ok(),
        Some(DialogTool::Kdialog) => Command::new("kdialog")
            .args(["--title", "JIMAO", "--error"])
            .arg(format!("{title}\n\n{message}"))
            .status()
            .is_ok(),
        None => false,
    };
    if !shown {
        eprintln!("{title}\n\n{message}");
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
fn show_error(title: &str, message: &str) {
    eprintln!("{title}\n\n{message}");
}

#[cfg(target_os = "windows")]
fn show_warning_beside(title: String, message: String) {
    let shown = std::thread::Builder::new()
        .name("warning box".to_owned())
        .spawn(move || {
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                MB_ICONWARNING, MB_OK, MB_SETFOREGROUND, MB_TOPMOST, MessageBoxW,
            };

            let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
            let (message, title) = (wide(&message), wide(&title));

            unsafe {
                MessageBoxW(
                    std::ptr::null_mut(),
                    message.as_ptr(),
                    title.as_ptr(),
                    MB_OK | MB_ICONWARNING | MB_TOPMOST | MB_SETFOREGROUND,
                );
            }
        });
    if let Err(error) = shown {
        log::warn!("Could not show the warning box: {error}");
    }
}

#[cfg(target_os = "linux")]
fn show_warning_beside(title: String, message: String) {
    use std::process::{Command, Stdio};

    let mut command = match DialogTool::installed() {
        Some(DialogTool::Zenity) => {
            let mut command = Command::new("zenity");
            command
                .args(["--warning", "--no-markup", "--title=JIMAO"])
                .arg(format!("--text={title}\n\n{message}"));
            command
        }
        Some(DialogTool::Kdialog) => {
            let mut command = Command::new("kdialog");
            command
                .args(["--title", "JIMAO", "--sorry"])
                .arg(format!("{title}\n\n{message}"));
            command
        }
        None => {
            eprintln!("{title}\n\n{message}");
            return;
        }
    };
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let shown = std::thread::Builder::new()
        .name("warning box".to_owned())
        .spawn(move || {
            let _ = command.status();
        });
    if let Err(error) = shown {
        log::warn!("Could not show the warning box: {error}");
    }
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn show_warning_beside(title: String, message: String) {
    eprintln!("{title}\n\n{message}");
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy)]
pub(crate) enum DialogTool {
    Zenity,
    Kdialog,
}

#[cfg(target_os = "linux")]
impl DialogTool {

    pub(crate) fn installed() -> Option<Self> {
        let installed = |program: &str| {
            std::env::var_os("PATH").is_some_and(|path| {
                std::env::split_paths(&path).any(|folder| folder.join(program).is_file())
            })
        };
        let kde = std::env::var("XDG_CURRENT_DESKTOP")
            .is_ok_and(|desktops| desktops.split(':').any(|desktop| desktop == "KDE"));
        if kde && installed("kdialog") {
            Some(Self::Kdialog)
        } else if installed("zenity") {
            Some(Self::Zenity)
        } else if installed("kdialog") {
            Some(Self::Kdialog)
        } else {
            None
        }
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn a_worker_panic_shows_its_box_only_when_the_main_thread_re_raises_it() {
        let worker = Mutex::new(None);
        let report = "panicked at src/sim/parallel.rs:13:5:\nzone build failed".to_owned();

        assert_eq!(note_panic(false, report.clone(), &worker), None);

        let payload: Box<dyn Any + Send> = Box::new("zone build failed".to_owned());
        assert_eq!(reraised_panic_text(&*payload, &worker), report);

        assert_eq!(
            note_panic(false, "panicked: generator died".into(), &worker),
            None
        );
        let other: Box<dyn Any + Send> = Box::new("frame hand-off failed");
        assert_eq!(
            reraised_panic_text(&*other, &worker),
            "frame hand-off failed"
        );

        assert_eq!(note_panic(true, report.clone(), &worker), Some(report));
    }

    #[test]
    fn the_software_renderer_warning_names_the_renderer_and_what_to_do() {
        let (title, text) = software_renderer_message("Microsoft Basic Render Driver");
        assert!(!title.is_empty() && !title.contains("MISSING"), "{title}");
        assert!(text.contains("(Microsoft Basic Render Driver)"), "{text}");
        assert!(text.ends_with(&crate::i18n::tr(GRAPHICS_ADVICE)), "{text}");
    }

    #[test]
    fn the_refused_graphics_api_box_names_both_apis_and_the_line_to_remove() {
        let (title, text) = graphics_api_refused_message(wgpu::Backend::Gl, wgpu::Backend::Dx12);
        assert!(
            title.contains("OpenGL") && !title.contains("MISSING"),
            "{title}"
        );
        assert!(
            text.contains("OpenGL") && text.contains("DirectX 12"),
            "{text}"
        );
        assert!(
            text.contains("GraphicsAPI") && !text.contains('{'),
            "{text}"
        );
    }

    #[test]
    fn a_panic_after_the_device_was_lost_tells_about_the_driver() {
        let panic = "panicked at wgpu/src/util/device.rs:72:18:\nFailed to get mapped range \
                     for buffer created with mapped_at_creation"
            .to_owned();
        let (title, text) = crash_message(panic.clone(), None, None);
        assert_eq!(title, crate::i18n::tr("JIM:CrashTitle"));
        assert!(text.contains(&panic), "{text}");
        let driver = "Unexpected error variant (driver implementation is at fault)";
        let (title, text) = crash_message(panic.clone(), Some(driver), None);
        assert_eq!(title, crate::i18n::tr("JIM:GraphicsLostTitle"));
        assert!(text.ends_with(driver), "{text}");
        assert!(!text.contains("mapped_at_creation"), "{text}");
        assert!(!text.contains("DirectX 12"), "{text}");

        let (_, text) = crash_message(panic, Some(driver), Some(wgpu::Backend::Dx12));
        assert!(text.contains("DirectX 12"), "{text}");
    }

    #[test]
    fn the_graphics_lost_message_names_the_save_only_when_there() {
        let lost = GraphicsLost {
            error: "Device is lost".to_owned(),
            saved: Some("Skirmish Game".to_owned()),
            retry: None,
        };
        let (title, text) = graphics_lost_message(&lost);
        assert!(!title.is_empty() && !title.contains("MISSING"), "{title}");
        assert!(text.contains("\"Skirmish Game\""), "{text}");
        assert!(text.ends_with("Device is lost"), "{text}");
        let (_, text) = graphics_lost_message(&GraphicsLost {
            saved: None,
            ..lost
        });
        assert!(!text.contains("Skirmish Game"), "{text}");
    }
}

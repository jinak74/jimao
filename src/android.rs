use std::path::Path;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};

use anyhow::{Context, Result, ensure};
use jni::objects::{JClass, JObject, JString, JValue, JValueOwned};
use jni::sys::{JNI_FALSE, JNI_TRUE, jboolean, jlong};
use jni::{JNIEnv, JavaVM};
use winit::event_loop::{EventLoop, EventLoopProxy};
use winit::platform::android::EventLoopBuilderExtAndroid;
use winit::platform::android::activity::{
    AndroidApp,
    input::{TextInputState, TextSpan},
};

use crate::app::frontend::launch::AppLaunchMode;
use crate::util::android_ime::{self, TextState};
use crate::util::import_status::{self, ImportEvent};

struct Activity {
    app: AndroidApp,
    proxy: EventLoopProxy<()>,
}

static ACTIVITY: Mutex<Option<Activity>> = Mutex::new(None);
static RELOAD_IMPORTED_DATA: AtomicBool = AtomicBool::new(false);

#[unsafe(no_mangle)]
pub fn android_main(app: AndroidApp) {
    let result = start(app);
    *ACTIVITY.lock().expect("Android activity lock poisoned") = None;
    let code = match crate::entry::finish(result) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("JIMAO Android startup: {error:#}");
            1
        }
    };
    // Closing the only activity ends this game process. Winit only supports
    // creating one event loop per process, so the next launcher tap starts fresh.
    std::process::exit(code);
}

fn start(app: AndroidApp) -> Result<i32> {
    let data = app
        .internal_data_path()
        .context("get the app's private file directory")?;
    crate::entry::adopt_android_data_dir(&data)?;
    let log_path = crate::entry::init_logging();
    crate::entry::log_banner(log_path.as_deref());

    let event_loop = EventLoop::builder().with_android_app(app.clone()).build()?;
    *ACTIVITY.lock().expect("Android activity lock poisoned") = Some(Activity {
        app,
        proxy: event_loop.create_proxy(),
    });
    crate::util::folder_picker::install(
        || call_activity("chooseGameFolder", "()Z", &[], |value| value.z()).unwrap_or(false),
        || call_activity("cancelGameImport", "()Z", &[], |value| value.z()).unwrap_or(false),
    );
    android_ime::install(android_ime::Hooks {
        show: || {
            let _ = with_app(|app| app.show_soft_input(true));
        },
        hide: || {
            let _ = with_app(|app| app.hide_soft_input(false));
        },
        state: || {
            with_app(|app| {
                let input = app.text_input_state();
                TextState {
                    text: input.text,
                    cursor: input.selection.end,
                    compose: input.compose_region.map(|span| (span.start, span.end)),
                }
            })
            .unwrap_or_default()
        },
        set_state: |text, cursor| {
            let state = TextState::from_edit(text, cursor);
            let _ = with_app(|app| {
                app.set_text_input_state(TextInputState {
                    text: state.text,
                    selection: TextSpan {
                        start: state.cursor,
                        end: state.cursor,
                    },
                    compose_region: None,
                })
            });
        },
        set_secret: |secret| {
            let _ = call_activity(
                "setGameInputSecret",
                "(Z)V",
                &[JValue::Bool(if secret { JNI_TRUE } else { JNI_FALSE })],
                |value| value.v(),
            );
        },
    });

    crate::entry::run_with_loop(
        AppLaunchMode::Interactive(Default::default()),
        false,
        event_loop,
    )
}

fn with_app<T>(use_app: impl FnOnce(&AndroidApp) -> T) -> Option<T> {
    let app = ACTIVITY.lock().ok()?.as_ref()?.app.clone();
    Some(use_app(&app))
}

fn call_activity<T>(
    method: &str,
    signature: &str,
    arguments: &[JValue<'_, '_>],
    convert: impl FnOnce(JValueOwned<'_>) -> jni::errors::Result<T>,
) -> Option<T> {
    with_app(|app| {
        // SAFETY: android-activity owns the live VM and activity reference. Its
        // cloned AndroidApp stays alive for the entire JNI call.
        let result = (|| -> jni::errors::Result<T> {
            let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) }?;
            let mut env = vm.attach_current_thread()?;
            let result = env.with_local_frame(8, |env| {
                // SAFETY: AndroidApp provides a borrowed global JNI reference.
                // JObject does not delete it when it is dropped.
                let activity = unsafe { JObject::from_raw(app.activity_as_ptr().cast()) };
                convert(env.call_method(&activity, method, signature, arguments)?)
            });
            if result.is_err() && env.exception_check().unwrap_or(false) {
                let _ = env.exception_describe();
                let _ = env.exception_clear();
            }
            result
        })();
        match result {
            Ok(result) => Some(result),
            Err(error) => {
                log::warn!("Android activity {method}: {error}");
                None
            }
        }
    })
    .flatten()
}

pub(crate) fn request_import_reload() {
    RELOAD_IMPORTED_DATA.store(true, Ordering::Release);
    wake();
}

pub(crate) fn take_import_reload() -> bool {
    RELOAD_IMPORTED_DATA.swap(false, Ordering::AcqRel)
}

fn wake() {
    let proxy = ACTIVITY
        .lock()
        .ok()
        .and_then(|activity| activity.as_ref().map(|activity| activity.proxy.clone()));
    if let Some(proxy) = proxy {
        let _ = proxy.send_event(());
    }
}

fn notify(event: ImportEvent) {
    import_status::note(event);
    wake();
}

fn accept_game_data(directory: &Path) -> Result<String> {
    use crate::util::{config, file_system, platform_dir};

    let data_dir = platform_dir::get().context("get the app's private data directory")?;
    let import_root = data_dir.join("game-data").canonicalize()?;
    let directory = directory.canonicalize()?;
    ensure!(
        directory != import_root && directory.starts_with(&import_root) && directory.is_dir(),
        "The game files must be copied into JIMAO's data directory."
    );
    crate::app::game_data_check::verify_mounted_install(&directory)?;
    let directory = directory
        .to_str()
        .context("game file path is not valid UTF-8")?;

    let path = config::GameConfig::path().context("get the app's config path")?;
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error).context("read the current game configuration"),
    };
    let text = config::set_paths_key(&text, "ra2_dir", directory);
    file_system::write_staged(data_dir, text.as_bytes(), |stage| {
        std::fs::rename(stage, &path)
    })
    .context("save the imported game folder")?;
    Ok(directory.to_owned())
}

#[unsafe(no_mangle)]
extern "system" fn Java_org_jimao_game_MainActivity_nativeImportStarted(
    _env: JNIEnv,
    _class: JClass,
) {
    notify(ImportEvent::Started);
}

#[unsafe(no_mangle)]
extern "system" fn Java_org_jimao_game_MainActivity_nativeImportProgress(
    _env: JNIEnv,
    _class: JClass,
    bytes: jlong,
) {
    if let Ok(bytes) = u64::try_from(bytes) {
        notify(ImportEvent::Progress(bytes));
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_org_jimao_game_MainActivity_nativeImportDone(
    mut env: JNIEnv,
    _class: JClass,
    directory: JString,
) -> jboolean {
    let result = env
        .get_string(&directory)
        .context("read the imported folder path")
        .map(|directory| -> String { directory.into() })
        .and_then(|directory| accept_game_data(Path::new(&directory)));
    match result {
        Ok(directory) => {
            notify(ImportEvent::Done(directory));
            JNI_TRUE
        }
        Err(error) => {
            log::warn!("Android game import: {error:#}");
            notify(ImportEvent::Failed(format!("{error:#}")));
            JNI_FALSE
        }
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_org_jimao_game_MainActivity_nativeImportFailed(
    mut env: JNIEnv,
    _class: JClass,
    error: JString,
) {
    let message = env
        .get_string(&error)
        .map(|message| -> String { message.into() })
        .unwrap_or_else(|_| crate::i18n::tr("JIM:NoFolderPicker"));
    log::warn!("Android game import: {message}");
    notify(ImportEvent::Failed(message));
}

#[unsafe(no_mangle)]
extern "system" fn Java_org_jimao_game_MainActivity_nativeImportCancelled(
    _env: JNIEnv,
    _class: JClass,
) {
    notify(ImportEvent::Cancelled);
}

pub(crate) mod ime;
pub(crate) mod mobile_hud;
pub(crate) mod retail_reader;
#[cfg(feature = "wasm-threads")]
pub(crate) mod sim_worker;

use std::cell::RefCell;
use wasm_bindgen::prelude::*;

#[cfg(feature = "wasm-threads")]
pub use wasm_bindgen_rayon::init_thread_pool;

thread_local! {
    static CANVAS: RefCell<Option<web_sys::HtmlCanvasElement>> = const { RefCell::new(None) };
    static STATUS: RefCell<Option<js_sys::Function>> = const { RefCell::new(None) };
    static WRITE: RefCell<Option<js_sys::Function>> = const { RefCell::new(None) };
    static REMOVE: RefCell<Option<js_sys::Function>> = const { RefCell::new(None) };
    static REPLAY: RefCell<Option<js_sys::Function>> = const { RefCell::new(None) };
    static LIFECYCLE: RefCell<crate::browser_lifecycle::Lifecycle> = RefCell::new(Default::default());
    static ON_LIFECYCLE: RefCell<Option<js_sys::Function>> = const { RefCell::new(None) };
    static WAKE: RefCell<Option<winit::event_loop::EventLoopProxy<()>>> = const { RefCell::new(None) };
    static MUSIC: RefCell<Option<crate::audio::music::MusicPlayer>> = const { RefCell::new(None) };

    static MOD: RefCell<Option<String>> = const { RefCell::new(None) };

    static PENDING: RefCell<Option<PendingImport>> = const { RefCell::new(None) };
    static SFX: RefCell<Option<crate::audio::sfx::SfxPlayer>> = const { RefCell::new(None) };
}

pub(crate) fn canvas() -> web_sys::HtmlCanvasElement {
    CANVAS.with(|slot| {
        slot.borrow()
            .as_ref()
            .expect("browser canvas installed before App")
            .clone()
    })
}

#[wasm_bindgen(module = "/src/web/screenshot.js")]
extern "C" {
    #[wasm_bindgen(js_name = downloadCanvasScreenshot)]
    fn download_canvas_screenshot(canvas: &web_sys::HtmlCanvasElement);
}

pub(crate) fn download_screenshot() {
    download_canvas_screenshot(&canvas());
}

pub(crate) fn status(message: &str) {
    let callback = STATUS.with(|slot| slot.borrow().clone());
    if let Some(callback) = callback {
        let _ = callback.call1(&JsValue::NULL, &message.into());
    }
}

#[wasm_bindgen]
pub fn set_lifecycle_callback(callback: js_sys::Function) {
    ON_LIFECYCLE.with(|slot| *slot.borrow_mut() = Some(callback));
}

fn emit_lifecycle(event: Option<serde_json::Value>) {
    let Some(event) = event else { return };

    let callback = ON_LIFECYCLE.with(|slot| slot.borrow().clone());
    if let Some(callback) = callback {

        let Ok(value) = js_sys::JSON::parse(&event.to_string()) else {
            return;
        };
        if let Err(error) = callback.call1(&JsValue::NULL, &value) {
            log::error!("Host lifecycle callback failed: {error:?}");
        }
    }
}

pub(crate) fn match_started() {
    LIFECYCLE.with(|slot| slot.borrow_mut().match_started());
}

pub(crate) fn match_running() -> bool {
    LIFECYCLE.with(|slot| slot.borrow().match_running())
}

pub(crate) fn match_ended(report: serde_json::Value) {
    emit_lifecycle(LIFECYCLE.with(|slot| slot.borrow_mut().match_ended(report)));
}

pub(crate) fn request_exit(error: Option<&str>) {
    LIFECYCLE.with(|slot| slot.borrow_mut().request_exit(error));
}

pub(crate) fn spawn_finished(report: &str) {
    if LIFECYCLE.with(|slot| slot.borrow().external_finished()) {
        return;
    }
    let report_value = serde_json::from_str(report).expect("launch report JSON");
    emit_lifecycle(LIFECYCLE.with(|slot| slot.borrow_mut().finish_external(report_value)));
    status(&format!("spawn:finished:{report}"));
}

pub(crate) fn engine_exited() {
    crate::audio::web_output::pause();
    remove_spawn_files();
    ime::remove();
    MUSIC.with(|slot| slot.borrow_mut().take());
    SFX.with(|slot| slot.borrow_mut().take());
    WAKE.with(|slot| slot.borrow_mut().take());
    CANVAS.with(|slot| slot.borrow_mut().take());
    emit_lifecycle(LIFECYCLE.with(|slot| slot.borrow_mut().exited()));
}

fn wake() {
    WAKE.with(|slot| {
        if let Some(proxy) = slot.borrow().as_ref() {
            let _ = proxy.send_event(());
        }
    });
}

#[wasm_bindgen(start)]
pub fn initialize() {
    console_error_panic_hook::set_once();
    let console = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let error = format!("Runtime error: {info}");

        #[cfg(feature = "wasm-threads")]
        if web_sys::window().is_none() {
            sim_worker::note_worker_panic(&info.to_string());
            console(info);
            return;
        }

        let event = LIFECYCLE.with(|slot| {
            slot.try_borrow_mut()
                .ok()
                .and_then(|mut state| state.fatal(&error))
        });
        crate::audio::web_output::shutdown();
        emit_lifecycle(event);
        status(&error);
        console(info);
    }));
    let _ = console_log::init_with_level(log::Level::Info);

    crate::i18n::init(None, None);

    if web_sys::window().is_some() {
        let _ = terrain_ready();
    }
    crate::util::file_system::set_persistence_callbacks(
        |path, bytes, modified_ms| {
            WRITE.with(|slot| {
                if !path.starts_with("/saves/") {
                    return;
                }
                if let Some(callback) = slot.borrow().as_ref() {
                    if let Err(error) = callback.call3(
                        &JsValue::NULL,
                        &path.into(),
                        &js_sys::Uint8Array::from(bytes),
                        &(modified_ms as f64).into(),
                    ) {
                        log::error!("Host persistence callback failed: {error:?}");
                    }
                }
            })
        },
        |path| {
            REMOVE.with(|slot| {
                if !path.starts_with("/saves/") {
                    return;
                }
                if let Some(callback) = slot.borrow().as_ref() {
                    let _ = callback.call1(&JsValue::NULL, &path.into());
                }
            })
        },
    );
}

fn relative_path(name: &str) -> Result<(), JsValue> {
    if name.is_empty()
        || name.starts_with('/')
        || name.contains(['\\', ':', '\0'])
        || name
            .split('/')
            .any(|part| part.is_empty() || part == ".." || part == ".")
    {
        return Err(JsValue::from_str("Expected a relative resource path"));
    }
    Ok(())
}

const RETAIL_DIRECTORY: &str = "/retail";

#[wasm_bindgen]
pub fn mount_retail(files: js_sys::Array) -> js_sys::Promise {
    let error = |error: JsValue| {
        let message = error.as_string().unwrap_or_default();
        js_sys::Promise::reject(&js_sys::Error::new(&message).into())
    };
    if let Err(refused) = idle("Mount game resources") {
        return error(refused);
    }
    let mut paths = Vec::with_capacity(files.length() as usize);
    let handles = js_sys::Array::new();
    for pair in files.iter() {
        let Some((name, handle)) = pair
            .dyn_ref::<js_sys::Array>()
            .and_then(|pair| Some((pair.get(0).as_string()?, pair.get(1))))
        else {
            return error(JsValue::from_str("Expected [name, handle] pairs"));
        };
        if let Err(refused) = relative_path(&name) {
            return error(refused);
        }
        paths.push(std::path::PathBuf::from(format!(
            "{RETAIL_DIRECTORY}/{name}"
        )));
        handles.push(&handle);
    }
    retail_reader::mount(paths, handles)
}

#[wasm_bindgen]
pub fn verify_mounted_retail() -> Result<(), JsValue> {
    idle("Verify game resources")?;
    crate::app::game_data_check::verify_mounted_install(std::path::Path::new(RETAIL_DIRECTORY))
        .map_err(|error| js_sys::Error::new(&format!("{error:#}")).into())
}

const SPAWN_DIRECTORY: &str = "/spawn";

#[wasm_bindgen]
pub fn import_spawn_file(name: &str, bytes: Vec<u8>) -> Result<(), JsValue> {
    relative_path(name)?;
    if !LIFECYCLE.with(|slot| slot.borrow().idle()) {
        return Err(JsValue::from_str(
            "Import launch files before starting or after the engine exited",
        ));
    }
    crate::util::file_system::import_file(format!("{SPAWN_DIRECTORY}/{name}"), bytes);
    Ok(())
}

fn mod_folder(folder: &str) -> Result<(), JsValue> {
    if folder.is_empty()
        || folder.len() > 64
        || folder.starts_with('.')
        || folder.contains(['/', '\\', ':', '"', '\0'])
        || folder.chars().any(char::is_control)
    {
        return Err(JsValue::from_str("Expected a mod folder name"));
    }
    Ok(())
}

fn idle(what: &str) -> Result<(), JsValue> {
    if LIFECYCLE.with(|slot| slot.borrow().idle()) {
        Ok(())
    } else {
        Err(JsValue::from_str(&format!(
            "{what} before starting or after the engine exited"
        )))
    }
}

fn mod_path(folder: &str, name: &str) -> String {
    format!("{}/{folder}/{name}", crate::util::config::WEB_MODS_DIR)
}

#[wasm_bindgen]
pub fn import_mod_file(folder: &str, name: &str, bytes: Vec<u8>) -> Result<(), JsValue> {
    mod_folder(folder)?;
    relative_path(name)?;
    idle("Import mod files")?;
    crate::util::file_system::import_file(mod_path(folder, name), bytes);
    Ok(())
}

#[wasm_bindgen]
pub fn remove_mod(folder: &str) -> Result<u32, JsValue> {
    mod_folder(folder)?;
    idle("Remove mod files")?;
    if MOD.with(|slot| slot.borrow().as_deref() == Some(folder)) {
        MOD.with(|slot| *slot.borrow_mut() = None);
    }
    let path = format!("{}/{folder}", crate::util::config::WEB_MODS_DIR);
    Ok(crate::util::file_system::forget_tree(path) as u32)
}

#[wasm_bindgen]
pub fn set_mod(folder: Option<String>) -> Result<(), JsValue> {
    if let Some(folder) = &folder {
        mod_folder(folder)?;
    }
    idle("Choose the mod")?;
    MOD.with(|slot| *slot.borrow_mut() = folder);
    Ok(())
}

struct PendingImport {
    path: String,
    bytes: std::sync::Arc<[std::mem::MaybeUninit<u8>]>,
    filled: usize,
}

const MAX_IMPORT_BYTES: f64 = 2_147_483_647.0;

#[wasm_bindgen]
pub fn import_begin(kind: &str, name: &str, length: f64) -> Result<(), JsValue> {
    relative_path(name)?;
    if !length.is_finite() || length < 0.0 || length > MAX_IMPORT_BYTES || length.fract() != 0.0 {
        return Err(JsValue::from_str("Expected a file length"));
    }
    let path = match kind {
        "spawn" => {
            idle("Import launch files")?;
            format!("{SPAWN_DIRECTORY}/{name}")
        }
        _ => {
            let folder = kind
                .strip_prefix("mod:")
                .ok_or_else(|| JsValue::from_str("Expected spawn or mod:<folder>"))?;
            mod_folder(folder)?;
            idle("Import mod files")?;
            mod_path(folder, name)
        }
    };
    PENDING.with(|slot| *slot.borrow_mut() = None);
    if !crate::util::file_system::room_for_shared(length as usize) {
        return Err(JsValue::from_str("Not enough memory for this file"));
    }
    let pending = PendingImport {
        path,
        bytes: std::sync::Arc::new_uninit_slice(length as usize),
        filled: 0,
    };
    if pending.bytes.is_empty() {
        finish_import(pending);
    } else {
        PENDING.with(|slot| *slot.borrow_mut() = Some(pending));
    }
    Ok(())
}

#[wasm_bindgen]
pub fn import_part(bytes: &[u8]) -> Result<bool, JsValue> {
    let done = PENDING.with(|slot| -> Result<bool, JsValue> {
        let mut slot = slot.borrow_mut();
        let pending = slot
            .as_mut()
            .ok_or_else(|| JsValue::from_str("No import begun"))?;
        let end = pending.filled + bytes.len();
        let Some(target) = std::sync::Arc::get_mut(&mut pending.bytes)
            .and_then(|all| all.get_mut(pending.filled..end))
        else {
            *slot = None;
            return Err(JsValue::from_str("A part runs past the file's length"));
        };
        for (to, from) in target.iter_mut().zip(bytes) {
            to.write(*from);
        }
        pending.filled = end;
        Ok(end == pending.bytes.len())
    })?;
    if done {
        if let Some(pending) = PENDING.with(|slot| slot.borrow_mut().take()) {
            finish_import(pending);
        }
    }
    Ok(done)
}

fn finish_import(pending: PendingImport) {
    debug_assert_eq!(pending.filled, pending.bytes.len());

    let bytes = unsafe { pending.bytes.assume_init() };
    crate::util::file_system::import_shared(pending.path, bytes);
}

fn remove_spawn_files() {
    let Ok(entries) = crate::util::file_system::read_dir(SPAWN_DIRECTORY) else {
        return;
    };
    for entry in entries.flatten() {
        let _ = crate::util::file_system::remove_file(entry.path());
    }
}

#[wasm_bindgen]
pub fn set_persistence_callbacks(write: js_sys::Function, remove: js_sys::Function) {
    WRITE.with(|slot| *slot.borrow_mut() = Some(write));
    REMOVE.with(|slot| *slot.borrow_mut() = Some(remove));
}

#[wasm_bindgen]
pub fn set_replay_callback(callback: js_sys::Function) {
    REPLAY.with(|slot| *slot.borrow_mut() = Some(callback));
}

pub(crate) fn has_replay_callback() -> bool {
    REPLAY.with(|slot| slot.borrow().is_some())
}

pub(crate) fn hand_over_replay(name: &str, bytes: &[u8]) -> anyhow::Result<()> {

    let Some(callback) = REPLAY.with(|slot| slot.borrow().clone()) else {
        return Ok(());
    };
    callback
        .call2(
            &JsValue::NULL,
            &name.into(),
            &js_sys::Uint8Array::from(bytes),
        )
        .map_err(|error| anyhow::anyhow!("Host replay callback failed: {error:?}"))?;
    Ok(())
}

#[wasm_bindgen]
pub fn restore_user_file(path: &str, bytes: Vec<u8>, modified_ms: f64) -> Result<(), JsValue> {
    if !LIFECYCLE.with(|slot| slot.borrow().idle()) {
        return Err(JsValue::from_str(
            "Restore user data before starting or after the engine exited",
        ));
    }

    if path.starts_with("/replays/") {
        return Ok(());
    }
    if !path.starts_with("/saves/") {
        return Err(JsValue::from_str("User data must be below /saves/"));
    }
    relative_path(&path[1..])?;
    if !modified_ms.is_finite() || modified_ms < 0.0 || modified_ms > 8_640_000_000_000_000.0 {
        return Err(JsValue::from_str("Invalid file timestamp"));
    }
    crate::util::file_system::restore_file(path, bytes, modified_ms as u64);
    Ok(())
}

#[wasm_bindgen]
pub fn prepare_audio() -> Result<(), JsValue> {
    MUSIC.with(|slot| {
        if slot.borrow().is_none() {
            *slot.borrow_mut() = crate::audio::music::MusicPlayer::new();
        }
    });
    SFX.with(|slot| {
        if slot.borrow().is_none() {
            *slot.borrow_mut() = crate::audio::sfx::SfxPlayer::new();
        }
    });
    if MUSIC.with(|slot| slot.borrow().is_some()) && SFX.with(|slot| slot.borrow().is_some()) {
        Ok(())
    } else {
        Err(JsValue::from_str(&crate::i18n::tr(
            "JIM:BrowserAudioUnavailable",
        )))
    }
}

pub(crate) fn take_music_output() -> Option<crate::audio::music::MusicPlayer> {
    MUSIC.with(|slot| slot.borrow_mut().take())
}
pub(crate) fn take_sfx_output() -> Option<crate::audio::sfx::SfxPlayer> {
    SFX.with(|slot| slot.borrow_mut().take())
}

#[wasm_bindgen(
    inline_js = "export async function jimFetchPackageFile(path, revalidate) {
    const url = new URL(`../../${path}`, import.meta.url);
    const response = await fetch(url, revalidate ? {cache: 'no-cache'} : undefined);
    if (!response.ok) throw new Error(`HTTP ${response.status}`);
    return new Uint8Array(await response.arrayBuffer());
}"
)]
extern "C" {
    #[wasm_bindgen(js_name = jimFetchPackageFile)]
    pub(crate) fn fetch_package_file(path: &str, revalidate: bool) -> js_sys::Promise;
}

#[wasm_bindgen]
pub fn terrain_ready() -> js_sys::Promise {
    use crate::assets::ice_pack::{DIRECTORY, FILE_NAMES};
    use wasm_bindgen_futures::JsFuture;
    thread_local! {
        static READY: std::cell::OnceCell<js_sys::Promise> = const { std::cell::OnceCell::new() };
    }
    READY.with(|ready| {
        ready
            .get_or_init(|| {
                let terrain = FILE_NAMES.map(|name| {
                    let path = format!("{DIRECTORY}/{name}");
                    let response = JsFuture::from(fetch_package_file(&path, true));
                    (path, response)
                });
                wasm_bindgen_futures::future_to_promise(async move {
                    for (path, response) in terrain {
                        match response.await {
                            Ok(data) => crate::util::file_system::import_file(
                                format!("/{path}"),
                                data.unchecked_into::<js_sys::Uint8Array>().to_vec(),
                            ),
                            Err(error) => log::warn!("Could not fetch packaged {path}: {error:?}"),
                        }
                    }
                    Ok(JsValue::UNDEFINED)
                })
            })
            .clone()
    })
}

#[wasm_bindgen]
pub fn start_game(
    canvas: web_sys::HtmlCanvasElement,
    on_status: js_sys::Function,
) -> Result<(), JsValue> {
    run(
        canvas,
        on_status,
        crate::app::App::new(
            crate::app::frontend::startup_options::RetailStartupOptions::default(),
        ),
        false,
    )
}

pub(crate) fn browser_language_hint() -> Option<String> {
    web_sys::window()?
        .document()?
        .document_element()?
        .get_attribute("data-jimao-interface-language")
}

pub(crate) fn browser_touch_controls() -> bool {
    web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.document_element())
        .is_some_and(|root| root.has_attribute("data-jimao-touch-controls"))
}

#[wasm_bindgen]
pub fn start_spawn(
    canvas: web_sys::HtmlCanvasElement,
    on_status: js_sys::Function,
    spawn_ini: String,
) -> Result<(), JsValue> {
    if !LIFECYCLE.with(|slot| slot.borrow().may_start(true)) {
        return Err(JsValue::from_str(&crate::i18n::tr(
            "JIM:GameAlreadyStarted",
        )));
    }
    let request = read_spawn(spawn_ini)?;
    let mut app = crate::app::App::new(
        crate::app::frontend::startup_options::RetailStartupOptions::default(),
    );
    app.set_spawn_request(request);
    run(canvas, on_status, app, true)
}

#[wasm_bindgen]
pub fn can_start_spawn() -> bool {
    LIFECYCLE.with(|slot| slot.borrow().may_start(true))
}

fn read_spawn(
    spawn_ini: String,
) -> Result<crate::app::frontend::cncnet_spawn::SpawnRequest, JsValue> {
    let path = format!("{SPAWN_DIRECTORY}/spawn.ini");
    crate::util::file_system::import_file(&path, spawn_ini.into_bytes());
    crate::app::frontend::cncnet_spawn::SpawnRequest::read(std::path::Path::new(&path))
        .map_err(|error| JsValue::from_str(&format!("{error:#}")))
}

#[wasm_bindgen]
pub fn version() -> String {
    serde_json::to_string(&crate::app::spawn_probe::version_report())
        .expect("a version report serializes")
}

#[wasm_bindgen]
pub fn probe(map_name: Option<String>) -> Result<String, JsValue> {
    let error = |error: anyhow::Error| JsValue::from_str(&format!("{error:#}"));
    install_config();
    let map = match map_name {
        Some(name) => {
            relative_path(&name)?;
            let path = format!("{SPAWN_DIRECTORY}/{name}");
            if !crate::util::file_system::is_file(&path) {
                return Err(JsValue::from_str(&format!("map not found: {name}")));
            }
            Some(path)
        }
        None => None,
    };
    let config = crate::util::config::GameConfig::load().map_err(error)?;
    let profile = crate::app::spawn_probe::existing_profile(config.paths.settings_dir());
    let personal_rules = crate::app::spawn_probe::existing_personal_rules(&profile);
    let report = crate::app::spawn_probe::probe(
        &config,
        personal_rules,
        crate::app::frontend::startup_options::RetailStartupOptions::default().media_archive_mode,
        map.as_deref(),

        crate::app::mods::launch_mod(&config.paths, None)
            .map_err(|message| JsValue::from_str(&message))?,

        profile.ares,
        profile.kratos,
    )
    .map_err(error)?;
    serde_json::to_string(&report).map_err(|error| JsValue::from_str(&error.to_string()))
}

#[wasm_bindgen(unchecked_return_type = "Promise<{ report: string; bytes: Uint8Array }>")]
pub fn generate_map(input: String) -> js_sys::Promise {
    install_config();
    let map = crate::util::config::GameConfig::load()
        .and_then(|config| crate::app::random_map_file::generate_from_game(&config, None, &input))
        .map_err(|error| format!("{error:#}"));
    match generated_map(map) {
        Ok(map) => js_sys::Promise::resolve(&map),
        Err(error) => js_sys::Promise::reject(&error),
    }
}

fn generated_map(
    map: Result<crate::app::random_map_file::RandomMapFile, String>,
) -> Result<JsValue, JsValue> {
    let map = map.map_err(|error| js_sys::Error::new(&error))?;
    let report = serde_json::to_string(&map.report)
        .map_err(|error| js_sys::Error::new(&error.to_string()))?;
    let value = js_sys::Object::new();
    js_sys::Reflect::set(&value, &"report".into(), &report.into())?;
    js_sys::Reflect::set(
        &value,
        &"bytes".into(),
        &js_sys::Uint8Array::from(map.bytes.as_slice()),
    )?;
    Ok(value.into())
}

fn install_config() {
    crate::util::file_system::import_file("/config.toml", config_text().into_bytes());
}

fn config_text() -> String {
    let mut text = format!("[paths]\nra2_dir = \"{RETAIL_DIRECTORY}\"\n");
    if let Some(folder) = MOD.with(|slot| slot.borrow().clone()) {
        text.push_str(&format!("mod = \"{folder}\"\n"));
    }
    text
}

fn run(
    canvas: web_sys::HtmlCanvasElement,
    on_status: js_sys::Function,
    app: crate::app::App,
    external: bool,
) -> Result<(), JsValue> {
    use winit::platform::web::EventLoopExtWebSys;
    if !LIFECYCLE.with(|slot| slot.borrow().may_start(external)) {
        return Err(JsValue::from_str(&crate::i18n::tr(
            "JIM:GameAlreadyStarted",
        )));
    }
    if retail_reader::mounting() {
        return Err(JsValue::from_str("Await mount_retail() before starting"));
    }
    let event_loop =
        winit::event_loop::EventLoop::new().map_err(|e| JsValue::from_str(&e.to_string()))?;
    LIFECYCLE
        .with(|slot| slot.borrow_mut().start(external))
        .map_err(|error| JsValue::from_str(&error))?;
    install_config();
    WAKE.with(|slot| *slot.borrow_mut() = Some(event_loop.create_proxy()));
    CANVAS.with(|slot| *slot.borrow_mut() = Some(canvas));
    STATUS.with(|slot| *slot.borrow_mut() = Some(on_status));
    status(&crate::i18n::tr("JIM:StartingEngine"));
    event_loop.spawn_app(app);
    Ok(())
}

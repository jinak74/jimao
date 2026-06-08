use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

const STACK_SIZE: u32 = 8 << 20;

#[wasm_bindgen(module = "/src/web/sim_worker.js")]
extern "C" {
    #[wasm_bindgen(js_name = startSimulationWorker)]
    fn start_simulation_worker(
        module: JsValue,
        memory: JsValue,
        engine: js_sys::JsString,
        work: usize,
        stack_size: u32,
        failed: &js_sys::Function,
    );
}

#[wasm_bindgen]
extern "C" {

    #[wasm_bindgen(thread_local_v2, js_namespace = ["import", "meta"], js_name = url)]
    static ENGINE_SCRIPT: js_sys::JsString;
}

type Body = Box<dyn FnOnce() + Send>;

static WORKER_PANIC: crate::util::sync::OnceLock<String> = crate::util::sync::OnceLock::new();

pub(crate) fn available() -> bool {
    thread_local! {
        static AVAILABLE: std::cell::OnceCell<bool> = const { std::cell::OnceCell::new() };
    }
    AVAILABLE.with(|available| {
        *available.get_or_init(|| {
            let pool = pool_started();
            if pool {
                log::info!("Simulation thread: starting the simulation worker");
            } else {
                log::info!(
                    "Simulation thread: none in this page (cross-origin isolated: {}); \
                     ticks run on the main thread",
                    cross_origin_isolated()
                );
            }
            pool
        })
    })
}

fn cross_origin_isolated() -> bool {
    js_sys::Reflect::get(&js_sys::global(), &JsValue::from_str("crossOriginIsolated"))
        .ok()
        .and_then(|value| value.as_bool())
        .unwrap_or(false)
}

pub(crate) fn pool_started() -> bool {
    cross_origin_isolated()
        && rayon::current_num_threads() > 0
        && rayon::current_thread_index().is_none()
}

pub(crate) fn worker_panic() -> Option<&'static str> {
    WORKER_PANIC.get().map(String::as_str)
}

pub(crate) fn spawn(body: Body) {
    let work = Box::into_raw(Box::new(body)) as usize;

    let failed = Closure::<dyn Fn(String)>::new(|error: String| note_worker_panic(&error));
    start_simulation_worker(
        wasm_bindgen::module(),
        wasm_bindgen::memory(),
        ENGINE_SCRIPT.with(Clone::clone),
        work,
        STACK_SIZE,
        failed.as_ref().unchecked_ref(),
    );
    failed.forget();
}

#[wasm_bindgen]
pub fn set_simulation_thread(value: &str) {
    crate::app::match_runtime::sim_host::set_browser_sim_thread(value);
}

#[wasm_bindgen]
#[doc(hidden)]
pub fn wbg_jimao_simulation_worker(work: usize) {

    let body = unsafe { Box::from_raw(work as *mut Body) };
    body();
}

pub(crate) fn note_worker_panic(error: &str) {
    let _ = WORKER_PANIC.set(error.to_owned());
}

pub(crate) fn raise_worker_panic() {
    if let Some(error) = WORKER_PANIC.get() {
        panic!("The simulation stopped on a worker: {error}");
    }
}

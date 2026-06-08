use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Receiver;

use anyhow::Result;

pub(crate) const THREADS: bool = !cfg!(all(target_arch = "wasm32", target_os = "unknown"));

pub(crate) fn spawn<T: Send + 'static>(
    name: &str,
    cancel: Arc<AtomicBool>,
    work: impl FnOnce(&AtomicBool) -> Result<T> + Send + 'static,
) -> Option<Receiver<Result<T>>> {
    if !THREADS {
        return None;
    }
    let (output, input) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let _ = output.send(work(&cancel));
        })
        .ok()?;
    Some(input)
}

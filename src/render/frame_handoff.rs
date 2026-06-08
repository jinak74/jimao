use std::any::Any;
use std::ops::Deref;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};

use crate::util::time::{Duration, Instant};

type Panic = Box<dyn Any + Send>;

struct Shared {

    outstanding: AtomicBool,

    panic: Mutex<Option<Panic>>,
    changed: Condvar,

    waited_ns: AtomicU64,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Option<Panic>> {
        self.panic.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    fn finish(&self, panic: Option<Panic>) {
        let mut slot = self.lock();
        match panic {

            Some(panic) => *slot = Some(panic),
            None => self.outstanding.store(false, Ordering::Release),
        }
        drop(slot);
        self.changed.notify_all();
    }

    fn block(&self) {
        let started = Instant::now();
        let mut slot = self.lock();
        let panic = loop {
            if let Some(panic) = slot.take() {
                self.outstanding.store(false, Ordering::Release);
                break Some(panic);
            }
            if !self.outstanding.load(Ordering::Acquire) {
                break None;
            }
            slot = self
                .changed
                .wait(slot)
                .unwrap_or_else(PoisonError::into_inner);
        };
        drop(slot);
        self.waited_ns
            .fetch_add(started.elapsed().as_nanos() as u64, Ordering::Relaxed);
        if let Some(panic) = panic {
            std::panic::resume_unwind(panic);
        }
    }
}

#[derive(Clone)]
pub(crate) struct HandoffWaiter(Arc<Shared>);

impl HandoffWaiter {

    pub(crate) fn wait(&self) {
        if self.0.outstanding.load(Ordering::Acquire) {
            self.0.block();
        }
    }

    pub(crate) fn take_waited(&self) -> Duration {
        Duration::from_nanos(self.0.waited_ns.swap(0, Ordering::Relaxed))
    }
}

pub struct HandoffQueue {
    queue: wgpu::Queue,
    handoff: HandoffWaiter,
}

impl HandoffQueue {
    pub(crate) fn new(queue: wgpu::Queue, handoff: HandoffWaiter) -> Self {
        Self { queue, handoff }
    }
}

impl Deref for HandoffQueue {
    type Target = wgpu::Queue;

    fn deref(&self) -> &wgpu::Queue {
        self.handoff.wait();
        &self.queue
    }
}

type Job = Box<dyn FnOnce() + Send>;

struct Worker {
    jobs: std::sync::mpsc::Sender<Job>,
    thread: std::thread::JoinHandle<()>,
}

pub(crate) struct FrameHandoff {
    shared: Arc<Shared>,

    worker: Option<Worker>,
}

impl FrameHandoff {
    pub(crate) fn new() -> Self {
        let shared = Arc::new(Shared {
            outstanding: AtomicBool::new(false),
            panic: Mutex::new(None),
            changed: Condvar::new(),
            waited_ns: AtomicU64::new(0),
        });
        let worker = Self::start(&shared);
        Self { shared, worker }
    }

    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    fn start(_shared: &Arc<Shared>) -> Option<Worker> {
        None
    }

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    fn start(shared: &Arc<Shared>) -> Option<Worker> {
        let (jobs, inbox) = std::sync::mpsc::channel::<Job>();
        let finished = Arc::clone(shared);
        let thread = std::thread::Builder::new()
            .name("frame-handoff".into())
            .spawn(move || {
                for job in inbox {
                    let run = std::panic::AssertUnwindSafe(|| run_job(job));
                    finished.finish(std::panic::catch_unwind(run).err());
                }
            });
        match thread {
            Ok(thread) => Some(Worker { jobs, thread }),
            Err(error) => {
                log::warn!("No frame hand-off thread ({error}); handing frames over inline");
                None
            }
        }
    }

    pub(crate) fn waiter(&self) -> HandoffWaiter {
        HandoffWaiter(Arc::clone(&self.shared))
    }

    pub(crate) fn send(&self, job: impl FnOnce() + wgpu::WasmNotSend + 'static) {
        self.waiter().wait();
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        if let Some(worker) = &self.worker {
            self.shared.outstanding.store(true, Ordering::Release);
            worker
                .jobs
                .send(Box::new(job))
                .expect("the frame hand-off thread outlives its sender");
            return;
        }
        job();
    }
}

impl Drop for FrameHandoff {
    fn drop(&mut self) {
        if let Some(Worker { jobs, thread }) = self.worker.take() {

            drop(jobs);
            let _ = thread.join();
        }
    }
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn run_job(job: Job) {
    #[cfg(target_os = "macos")]
    objc2::rc::autoreleasepool(|_| job());
    #[cfg(not(target_os = "macos"))]
    job();
}

pub(crate) struct FrameSubmission {
    index: Arc<OnceLock<wgpu::SubmissionIndex>>,
    handoff: HandoffWaiter,
}

impl FrameSubmission {
    pub(crate) fn new(index: Arc<OnceLock<wgpu::SubmissionIndex>>, handoff: HandoffWaiter) -> Self {
        Self { index, handoff }
    }

    pub(crate) fn index(&self) -> wgpu::SubmissionIndex {
        self.handoff.wait();
        self.index
            .get()
            .expect("a finished hand-off has its submission")
            .clone()
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use std::sync::mpsc;

    use super::*;

    #[test]
    fn a_wait_returns_only_after_the_frame_on_its_way() {
        let handoff = FrameHandoff::new();
        let (release, held) = mpsc::channel::<()>();
        let done = Arc::new(AtomicBool::new(false));
        let finished = Arc::clone(&done);
        handoff.send(move || {
            held.recv().unwrap();
            finished.store(true, Ordering::SeqCst);
        });
        assert!(!done.load(Ordering::SeqCst));

        let waiter = handoff.waiter();
        let waiting = std::thread::spawn(move || {
            waiter.wait();
        });
        std::thread::sleep(std::time::Duration::from_millis(30));
        assert!(!waiting.is_finished(), "the job is still running");
        release.send(()).unwrap();
        waiting.join().unwrap();
        assert!(done.load(Ordering::SeqCst));
        assert!(handoff.waiter().take_waited() > Duration::ZERO);
    }

    #[test]
    fn a_panic_on_the_thread_continues_at_the_next_wait_only() {
        let handoff = FrameHandoff::new();
        handoff.send(|| panic!("the driver went away"));
        let waiter = handoff.waiter();
        let raised = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| waiter.wait()))
            .expect_err("the job's panic reaches the waiting thread");
        assert_eq!(raised.downcast_ref::<&str>(), Some(&"the driver went away"));
        waiter.wait();
        handoff.send(|| {});
        handoff.waiter().wait();
    }

    #[test]
    fn dropping_the_owner_finishes_the_frame_on_its_way() {
        let handoff = FrameHandoff::new();
        let done = Arc::new(AtomicBool::new(false));
        let finished = Arc::clone(&done);
        handoff.send(move || {
            std::thread::sleep(std::time::Duration::from_millis(30));
            finished.store(true, Ordering::SeqCst);
        });
        drop(handoff);
        assert!(done.load(Ordering::SeqCst));
    }

    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn a_later_queue_write_stays_behind_the_frame_on_its_way() {
        use crate::render::gpu::block_on;

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: None,
            ..Default::default()
        }))
        .expect("the regression requires a GPU adapter");
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
            .expect("request the regression device");
        let source = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 4,
            usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let seen = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 4,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        queue.write_buffer(&source, 0, &[1, 1, 1, 1]);
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&source, 0, &seen, 0, 4);

        let handoff = FrameHandoff::new();
        let ordered = HandoffQueue::new(queue.clone(), handoff.waiter());
        let (release, held) = mpsc::channel::<()>();
        let frame_queue = queue.clone();
        handoff.send(move || {
            held.recv().unwrap();
            frame_queue.submit([encoder.finish()]);
        });
        let writer = {
            let source = source.clone();
            std::thread::spawn(move || {
                ordered.write_buffer(&source, 0, &[2, 2, 2, 2]);
                ordered.submit([]);
            })
        };
        std::thread::sleep(std::time::Duration::from_millis(30));
        release.send(()).unwrap();
        writer.join().unwrap();

        seen.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        assert_eq!(seen.slice(..).get_mapped_range().unwrap()[..], [1, 1, 1, 1]);
    }
}

use crate::util::time::{Duration, Instant};

pub(crate) const CLOSED_PASSES_PER_SUBMISSION: usize = 128;

pub(crate) const SHARED_MEMORY_PASSES_PER_SUBMISSION: usize = 8;

pub(super) struct PassSubmission {
    device: wgpu::Device,
    queue: wgpu::Queue,

    pub(super) timer: crate::render::gpu_timer::GpuTimer,
    pending_passes: usize,

    passes_per_submission: usize,
    submissions: usize,

    submit_time: Duration,

    closed_passes: usize,
}

impl PassSubmission {
    pub(super) fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        Self {
            device: device.clone(),
            queue: queue.clone(),
            timer: Default::default(),
            pending_passes: 0,
            passes_per_submission: CLOSED_PASSES_PER_SUBMISSION,
            submissions: 0,
            submit_time: Duration::ZERO,
            closed_passes: 0,
        }
    }

    pub(super) fn set_passes_per_submission(&mut self, passes: usize) {
        self.passes_per_submission = passes.max(1);
    }

    pub(super) fn reset_frame(&mut self) {
        self.pending_passes = 0;
        self.submissions = 0;
        self.submit_time = Duration::ZERO;
        self.closed_passes = 0;
    }

    pub(super) fn submit_time(&self) -> Duration {
        self.submit_time
    }

    pub(super) fn submissions(&self) -> usize {
        self.submissions
    }

    pub(super) fn closed_passes(&self) -> usize {
        self.closed_passes
    }

    pub(super) fn note_closed_passes(&mut self, encoder: &mut wgpu::CommandEncoder, passes: usize) {
        self.pending_passes += passes;
        self.closed_passes += passes;
        if self.pending_passes < self.passes_per_submission {
            return;
        }
        let next = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Native object replay continuation"),
            });
        let mut completed = std::mem::replace(encoder, next);
        self.timer.end(&mut completed);
        self.timer.begin(encoder);
        let started = Instant::now();
        self.queue.submit([completed.finish()]);
        self.submit_time += started.elapsed();
        self.pending_passes = 0;
        self.submissions += 1;
    }
}

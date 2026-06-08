use std::cell::RefCell;
use std::num::NonZero;

use rodio::mixer::{Mixer, MixerSource};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use web_sys::{AudioBuffer, AudioContext, AudioScheduledSourceNode};

const BLOCK_FRAMES: usize = 512;

const BLOCKS_AHEAD: usize = 6;

const BUFFER_RING: usize = BLOCKS_AHEAD + 2;

const RESTART_MARGIN_SECS: f64 = 0.01;
const CHANNELS: usize = 2;

thread_local! {
    static OUTPUT: RefCell<Option<WebOutput>> = const { RefCell::new(None) };
}

pub(crate) fn pause() {
    OUTPUT.with(|slot| {
        if let Some(output) = slot.borrow_mut().as_mut() {
            output.stopped = true;
            let _ = output.ctx.suspend();
        }
    });
}

pub(crate) fn shutdown() {
    OUTPUT.with(|slot| {
        if let Some(output) = slot
            .try_borrow_mut()
            .ok()
            .as_deref_mut()
            .and_then(Option::as_mut)
        {
            output.stopped = true;
            let _ = output.ctx.close();
        }
    });
}

pub struct WebAudioSink {
    mixer: Mixer,
}

impl WebAudioSink {

    pub fn open() -> Result<Self, JsValue> {
        OUTPUT.with(|slot| {
            let mut slot = slot.borrow_mut();
            if slot.is_none() {
                let mut output = WebOutput::new()?;
                output.top_up();
                *slot = Some(output);
            }
            let output = slot.as_mut().expect("output opened above");
            if output.stopped {
                output.stopped = false;
                let _ = output.ctx.resume();
                output.top_up();
            }
            let mixer = output.mixer.clone();
            Ok(Self { mixer })
        })
    }

    pub fn mixer(&self) -> &Mixer {
        &self.mixer
    }
}

struct WebOutput {
    ctx: AudioContext,
    stopped: bool,
    mixer: Mixer,
    source: MixerSource,
    buffers: Vec<AudioBuffer>,
    next_buffer: usize,

    next_start: f64,
    block_secs: f64,
    interleaved: Vec<f32>,
    planar: Vec<f32>,

    channel: js_sys::Float32Array,
    on_ended: Closure<dyn FnMut()>,
}

impl WebOutput {
    fn new() -> Result<Self, JsValue> {
        let ctx = AudioContext::new()?;
        let sample_rate = ctx.sample_rate();
        let rate = NonZero::new(sample_rate as u32)
            .ok_or_else(|| JsValue::from_str("AudioContext reports a zero sample rate"))?;
        let (mixer, source) = rodio::mixer::mixer(NonZero::new(CHANNELS as u16).unwrap(), rate);
        let buffers = (0..BUFFER_RING)
            .map(|_| ctx.create_buffer(CHANNELS as u32, BLOCK_FRAMES as u32, sample_rate))
            .collect::<Result<Vec<_>, _>>()?;

        let _ = ctx.resume();
        log::info!(
            "Browser audio output: {BLOCK_FRAMES}-frame blocks, {BLOCKS_AHEAD} ahead at {sample_rate} Hz"
        );
        Ok(Self {
            ctx,
            stopped: false,
            mixer,
            source,
            buffers,
            next_buffer: 0,
            next_start: 0.0,
            block_secs: BLOCK_FRAMES as f64 / f64::from(sample_rate),
            interleaved: vec![0.0; BLOCK_FRAMES * CHANNELS],
            planar: vec![0.0; BLOCK_FRAMES],
            channel: js_sys::Float32Array::new_with_length(BLOCK_FRAMES as u32),
            on_ended: Closure::new(|| {
                OUTPUT.with(|slot| {
                    if let Some(output) = slot.borrow_mut().as_mut() {
                        output.top_up();
                    }
                });
            }),
        })
    }

    fn top_up(&mut self) {
        if self.stopped {
            return;
        }
        let now = self.ctx.current_time();
        if self.next_start < now {
            self.next_start = now + RESTART_MARGIN_SECS;
        }
        let horizon = now + BLOCKS_AHEAD as f64 * self.block_secs;
        while self.next_start < horizon {
            if let Err(error) = self.schedule_block() {
                log::error!("Browser audio block failed: {error:?}");
                return;
            }
            self.next_start += self.block_secs;
        }
    }

    fn schedule_block(&mut self) -> Result<(), JsValue> {
        for sample in &mut self.interleaved {
            *sample = self.source.next().unwrap_or(0.0);
        }
        let buffer = &self.buffers[self.next_buffer];
        self.next_buffer = (self.next_buffer + 1) % BUFFER_RING;
        for channel in 0..CHANNELS {
            for (frame, sample) in self.planar.iter_mut().enumerate() {
                *sample = self.interleaved[frame * CHANNELS + channel];
            }
            self.channel.copy_from(&self.planar);
            buffer.copy_to_channel_with_f32_array(&self.channel, channel as i32)?;
        }
        let node = self.ctx.create_buffer_source()?;
        node.set_buffer(Some(buffer));
        node.connect_with_audio_node(&self.ctx.destination())?;
        AudioScheduledSourceNode::set_onended(&node, Some(self.on_ended.as_ref().unchecked_ref()));
        node.start_with_when(self.next_start)
    }
}

use crate::render::batch::{BatchRenderer, BatchTexture, CameraUniform, SpriteInstance};
use crate::render::shroud_buffer::InstanceUpload;
use crate::sim::snapshot::saved_local_view::{SavedRadarHousing, SavedRadarMovie, SavedRadarPhase};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RadarAnimPhase {
    Offline,
    Opening,
    Online,
    Closing,

    MovieOpening,

    MovieRestoring,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MovieStage {
    Announce,
    WaitAnnouncement,
    WaitStreams,
    Playback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RadarMovieCommand {
    None,
    Announce,
    PrepareStreams,
    StartPlayback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RadarAvailabilityCue {
    On,
    Off,
}

#[derive(Debug, Clone)]
struct RadarAnimation {
    pub phase: RadarAnimPhase,
    pub frame: usize,
    last_bucket: i32,
    duration: i32,
}

impl Default for RadarAnimation {
    fn default() -> Self {
        Self {
            phase: RadarAnimPhase::Offline,
            frame: 0,
            last_bucket: 0,
            duration: 0,
        }
    }
}

impl RadarAnimation {
    fn set_has_radar(&mut self, available: bool) -> Option<RadarAvailabilityCue> {
        match (available, self.phase) {
            (true, RadarAnimPhase::Offline | RadarAnimPhase::Closing) => {
                self.phase = RadarAnimPhase::Opening;
                Some(RadarAvailabilityCue::On)
            }

            (false, _) => {
                self.phase = RadarAnimPhase::Closing;
                Some(RadarAvailabilityCue::Off)
            }
            _ => None,
        }
    }

    pub fn advance_draw(&mut self, wall_ms: u64) -> bool {
        if matches!(self.phase, RadarAnimPhase::Offline | RadarAnimPhase::Online) {
            return false;
        }
        let bucket = ((wall_ms as u32) >> 4) as i32;

        let due = if self.last_bucket == -1 {
            self.duration == 0
        } else {
            bucket.wrapping_sub(self.last_bucket) >= self.duration
        };
        if !due {
            return false;
        }
        self.last_bucket = bucket;
        self.duration = 4;
        let old_frame = self.frame;
        match self.phase {
            RadarAnimPhase::Opening
            | RadarAnimPhase::MovieOpening
            | RadarAnimPhase::MovieRestoring => {
                self.frame += 1;
                if self.frame >= 32 {
                    self.frame = 32;
                    self.phase = RadarAnimPhase::Online;
                }
            }
            RadarAnimPhase::Closing => {
                self.frame = self.frame.saturating_sub(1);
                if self.frame == 0 {
                    self.phase = RadarAnimPhase::Offline;
                }
            }
            _ => {}
        }
        self.frame != old_frame
    }
}

fn radar_paint_buffer_sizes(paints: &[RadarPaint], online: bool) -> (usize, usize) {
    let mut quads = 0usize;
    let mut steps = 0usize;
    for paint in paints {
        match paint {
            RadarPaint::Clear | RadarPaint::Show => steps += 1,
            RadarPaint::Frame(_) | RadarPaint::Movie { .. } => {
                steps += 1;
                quads += 1;
            }
            RadarPaint::Online {
                map_quads,
                solid_quads,
                ..
            } => {
                steps += 1;
                quads += 1;
                if online {
                    if !map_quads.is_empty() {
                        steps += 1;
                        quads += map_quads.len();
                    }
                    if !solid_quads.is_empty() {
                        steps += 1;
                        quads += solid_quads.len();
                    }
                }
            }
        }
    }
    (quads, steps)
}

enum RadarPaint {

    Clear,

    Frame(usize),

    Movie {
        picture: BatchTexture,
        size: [u32; 2],
        origin: [f32; 2],
    },

    Online {
        map_quads: Vec<SpriteInstance>,
        solid_quads: Vec<SpriteInstance>,
        origin: [f32; 2],
    },

    Show,
}

fn valid_frames(frames: &[Vec<u8>], width: u32, height: u32) -> bool {
    let Some(byte_count) = width.checked_mul(height).and_then(|n| n.checked_mul(4)) else {
        return false;
    };
    frames.len() >= 33
        && byte_count != 0
        && frames
            .iter()
            .all(|frame| frame.len() == byte_count as usize)
}

pub(in crate::render) struct RadarPresentation {
    animation: RadarAnimation,

    size: [u32; 2],

    paints: Vec<RadarPaint>,

    needs_show: bool,
    movie: Option<MovieStage>,
    pending_radar: bool,
    movie_pause_latch: bool,
}
impl RadarPresentation {
    pub(in crate::render) fn new(frames: &[Vec<u8>], width: u32, height: u32) -> Option<Self> {
        valid_frames(frames, width, height).then(|| Self {
            animation: RadarAnimation::default(),
            size: [width, height],

            paints: vec![RadarPaint::Clear, RadarPaint::Frame(0), RadarPaint::Show],
            needs_show: false,
            movie: None,
            pending_radar: false,
            movie_pause_latch: false,
        })
    }

    pub(super) fn replace_frames(&mut self, frames: &[Vec<u8>], width: u32, height: u32) -> bool {
        if !valid_frames(frames, width, height) {
            return false;
        }
        let frame = RadarPaint::Frame(self.animation.frame);
        if self.size != [width, height] {

            self.size = [width, height];
            self.paints
                .extend([RadarPaint::Clear, frame, RadarPaint::Show]);
        } else {
            self.paints.push(frame);
        }
        self.needs_show = true;
        true
    }
    pub(in crate::render) fn set_has_radar(
        &mut self,
        has_radar: bool,
    ) -> Option<RadarAvailabilityCue> {

        if self.pending_radar == has_radar {
            return None;
        }
        self.pending_radar = has_radar;

        if self.movie.is_some() {
            return None;
        }

        self.needs_show |= !has_radar && self.animation.phase == RadarAnimPhase::Online;
        self.animation.set_has_radar(has_radar)
    }

    pub(in crate::render) fn restore_availability(&mut self, has_radar: bool) {
        self.pending_radar = has_radar;
        if has_radar {
            self.animation.phase = RadarAnimPhase::Online;
            self.animation.frame = 32;
            self.paints.push(RadarPaint::Frame(32));
            self.needs_show = true;
        }
    }

    pub(in crate::render) fn saved(&self) -> SavedRadarHousing {
        SavedRadarHousing {
            phase: match self.animation.phase {
                RadarAnimPhase::Offline => SavedRadarPhase::Offline,
                RadarAnimPhase::Opening => SavedRadarPhase::Opening,
                RadarAnimPhase::Online => SavedRadarPhase::Online,
                RadarAnimPhase::Closing => SavedRadarPhase::Closing,
                RadarAnimPhase::MovieOpening => SavedRadarPhase::MovieOpening,
                RadarAnimPhase::MovieRestoring => SavedRadarPhase::MovieRestoring,
            },
            frame: self.animation.frame.min(32) as u8,
            timer: [self.animation.last_bucket, self.animation.duration],
            movie: self.movie.map(|stage| match stage {
                MovieStage::Announce | MovieStage::WaitAnnouncement => {
                    SavedRadarMovie::WaitAnnouncement
                }
                MovieStage::WaitStreams => SavedRadarMovie::WaitStreams,
                MovieStage::Playback => SavedRadarMovie::Playback,
            }),
            available: self.pending_radar,
        }
    }

    pub(in crate::render) fn restore_saved(&mut self, saved: SavedRadarHousing) {
        self.pending_radar = saved.available;
        self.animation.phase = match saved.phase {
            SavedRadarPhase::Offline => RadarAnimPhase::Offline,
            SavedRadarPhase::Opening => RadarAnimPhase::Opening,
            SavedRadarPhase::Online => RadarAnimPhase::Online,
            SavedRadarPhase::Closing => RadarAnimPhase::Closing,
            SavedRadarPhase::MovieOpening => RadarAnimPhase::MovieOpening,
            SavedRadarPhase::MovieRestoring => RadarAnimPhase::MovieRestoring,
        };
        self.animation.frame = usize::from(saved.frame.min(32));
        [self.animation.last_bucket, self.animation.duration] = saved.timer;
        self.movie = saved.movie.map(|stage| match stage {
            SavedRadarMovie::WaitAnnouncement => MovieStage::WaitAnnouncement,
            SavedRadarMovie::WaitStreams => MovieStage::WaitStreams,
            SavedRadarMovie::Playback => MovieStage::Playback,
        });
        self.movie_pause_latch = false;
        if self.movie == Some(MovieStage::Playback) {
            self.finish_movie(false);
        }
        self.paints.push(RadarPaint::Frame(self.animation.frame));
        self.needs_show = true;
    }

    pub(in crate::render) fn advance_draw(&mut self, wall_ms: u64) -> bool {
        let old_phase = self.animation.phase;
        let changed = self.animation.advance_draw(wall_ms);

        if changed || old_phase != self.animation.phase {
            self.paints.push(RadarPaint::Frame(self.animation.frame));
            self.needs_show = true;
        }
        let show = std::mem::take(&mut self.needs_show);
        if show {
            self.paints.push(RadarPaint::Show);
        }
        show
    }
    pub(in crate::render) fn phase(&self) -> RadarAnimPhase {
        self.animation.phase
    }

    fn housing_moving(&self) -> bool {
        !matches!(
            self.animation.phase,
            RadarAnimPhase::Offline | RadarAnimPhase::Online
        )
    }

    fn draw(&mut self, composites: u32, wall_ms: u64) -> bool {
        if composites == 0 {
            return false;
        }
        let moving = self.housing_moving();
        self.advance_draw(wall_ms);
        moving && !self.housing_moving()
    }
    fn admit_movie(&mut self) -> bool {
        if self.movie.is_some() {
            return false;
        }
        self.movie = Some(MovieStage::Announce);

        true
    }

    fn movie_prelude(&self) -> bool {
        matches!(
            self.movie,
            Some(MovieStage::Announce | MovieStage::WaitAnnouncement | MovieStage::WaitStreams)
        )
    }
    fn movie_step(&mut self, selected_done: bool, streams_ready: bool) -> RadarMovieCommand {
        match self.movie {
            Some(MovieStage::Announce) => {
                self.movie = Some(MovieStage::WaitAnnouncement);
                RadarMovieCommand::Announce
            }
            Some(MovieStage::WaitAnnouncement) if selected_done => {
                self.movie = Some(MovieStage::WaitStreams);
                RadarMovieCommand::PrepareStreams
            }
            Some(MovieStage::WaitStreams) if streams_ready => {
                self.movie = Some(MovieStage::Playback);
                if matches!(
                    self.animation.phase,
                    RadarAnimPhase::Online | RadarAnimPhase::MovieRestoring
                ) {

                    self.animation.phase = RadarAnimPhase::MovieOpening;
                    self.animation.frame = 25;
                } else {
                    self.animation.phase = RadarAnimPhase::Opening;
                }
                RadarMovieCommand::StartPlayback
            }
            _ => RadarMovieCommand::None,
        }
    }

    fn wind_down_retired(&mut self, ai_runs: bool, selected_done: bool) -> Option<bool> {
        let movie_on = match self.movie {
            Some(MovieStage::WaitAnnouncement) => {
                if ai_runs && selected_done {
                    self.movie = Some(MovieStage::WaitStreams);
                }
                return None;
            }
            Some(MovieStage::WaitStreams) if ai_runs => {
                let _ = self.movie_step(true, true);
                true
            }
            Some(MovieStage::Playback) => false,
            _ => return None,
        };
        self.finish_movie(false);
        Some(movie_on)
    }
    fn finish_movie(&mut self, has_next: bool) {
        if has_next {

            self.animation.phase = RadarAnimPhase::MovieOpening;
            self.animation.frame = 25;
        } else {
            self.movie = None;
            self.movie_pause_latch = false;
            if self.pending_radar {
                self.animation.phase = RadarAnimPhase::MovieOpening;
                self.animation.frame = 25;
            } else {
                self.animation.phase = RadarAnimPhase::Closing;
            }
        }
    }

    fn paint_movie(&mut self, picture: &BatchTexture, size: [u32; 2], origin: [f32; 2]) {

        if let [
            ..,
            RadarPaint::Movie {
                picture: last,
                size: last_size,
                origin: last_origin,
            },
            RadarPaint::Show,
        ] = self.paints.as_slice()
            && last.view == picture.view
            && *last_size == size
            && *last_origin == origin
        {
            return;
        }
        self.paints.push(RadarPaint::Movie {
            picture: picture.clone(),
            size,
            origin,
        });
        self.paints.push(RadarPaint::Show);
    }

    pub fn retain_online_content(
        &mut self,
        map_quads: &[SpriteInstance],
        solid_quads: impl Iterator<Item = SpriteInstance>,
        origin: [f32; 2],
    ) -> bool {
        if self.animation.phase != RadarAnimPhase::Online || self.movie.is_some() {
            return false;
        }

        self.paints.push(RadarPaint::Online {
            map_quads: map_quads.to_vec(),
            solid_quads: solid_quads.collect(),
            origin,
        });
        true
    }
}

enum ReplayStep {
    Clear,
    Show,
    Draw {
        texture: BatchTexture,

        camera: usize,
        first: u32,
        count: u32,
    },
}

fn picture_quad(position: [f32; 2], size: [f32; 2]) -> SpriteInstance {
    SpriteInstance {
        position,
        size,
        uv_size: [1.0; 2],
        tint: [1.0; 3],
        alpha: 1.0,
        ..Default::default()
    }
}

pub struct RadarAnimState {
    presentation: RadarPresentation,
    frames: Vec<BatchTexture>,
    surface: BatchTexture,
    displayed: BatchTexture,
    depth: wgpu::TextureView,

    cameras: Vec<(wgpu::Buffer, wgpu::BindGroup)>,
    quads: InstanceUpload,

    online: Option<(BatchTexture, BatchTexture)>,
    pub width: u32,
    pub height: u32,

    picture_generation: u64,
}
impl RadarAnimState {

    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        frames_rgba: Vec<Vec<u8>>,
        width: u32,
        height: u32,
    ) -> Option<Self> {
        let presentation = RadarPresentation::new(&frames_rgba, width, height)?;
        let (surface, displayed, depth) = housing_targets(device, batch, width, height);
        Some(Self {
            presentation,
            frames: frame_textures(device, queue, batch, &frames_rgba, width, height),
            surface,
            displayed,
            depth,
            cameras: Vec::new(),
            quads: InstanceUpload::default(),
            online: None,
            width,
            height,
            picture_generation: 0,
        })
    }
    pub fn replace_frames(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        frames: Vec<Vec<u8>>,
        width: u32,
        height: u32,
    ) -> bool {
        if !self.presentation.replace_frames(&frames, width, height) {
            return false;
        }
        self.frames = frame_textures(device, queue, batch, &frames, width, height);
        if [width, height] != [self.width, self.height] {
            (self.surface, self.displayed, self.depth) =
                housing_targets(device, batch, width, height);
            self.width = width;
            self.height = height;
        }
        true
    }
    pub fn set_has_radar(&mut self, has_radar: bool) -> Option<RadarAvailabilityCue> {
        self.presentation.set_has_radar(has_radar)
    }

    pub fn restore_availability(&mut self, has_radar: bool) {
        self.presentation.restore_availability(has_radar);
    }

    pub fn saved_housing(&self) -> SavedRadarHousing {
        self.presentation.saved()
    }

    pub fn restore_saved_housing(&mut self, saved: SavedRadarHousing) {
        self.presentation.restore_saved(saved);
    }

    pub fn housing_moving(&self) -> bool {
        self.presentation.housing_moving()
    }

    pub fn tick(&mut self, composites: u32, wall_ms: u64) -> bool {
        self.presentation.draw(composites, wall_ms)
    }

    pub fn retain_online_content(
        &mut self,
        map: &BatchTexture,
        white: &BatchTexture,
        map_quads: &[SpriteInstance],
        solid_quads: impl Iterator<Item = SpriteInstance>,
        origin: [f32; 2],
    ) {
        if self
            .presentation
            .retain_online_content(map_quads, solid_quads, origin)
        {
            self.online = Some((map.clone(), white.clone()));
        }
    }
    pub fn is_minimap_visible(&self) -> bool {
        self.phase() == RadarAnimPhase::Online && self.presentation.movie.is_none()
    }

    pub fn admit_movie(&mut self) -> bool {
        self.presentation.admit_movie()
    }
    pub fn movie_command(&mut self, selected_done: bool, streams_ready: bool) -> RadarMovieCommand {
        self.presentation.movie_step(selected_done, streams_ready)
    }
    pub fn movie_ready_to_draw(&self) -> bool {
        self.presentation.movie == Some(MovieStage::Playback)
            && self.phase() == RadarAnimPhase::Online
    }
    pub fn movie_pause(&self) -> bool {
        self.presentation.movie_pause_latch
    }

    pub fn set_movie_pause(&mut self, paused: bool) {
        self.presentation.movie_pause_latch = paused;
    }
    pub fn finish_movie(&mut self, has_next: bool) {
        self.presentation.finish_movie(has_next);
    }

    pub fn has_movie(&self) -> bool {
        self.presentation.movie.is_some()
    }

    pub fn wind_down_retired_movie(&mut self, ai_runs: bool, selected_done: bool) -> Option<bool> {
        self.presentation.wind_down_retired(ai_runs, selected_done)
    }
    pub fn retire_movies(&mut self) {
        if self.presentation.movie.is_some() {
            self.presentation.finish_movie(false);
        }
        self.presentation.movie_pause_latch = false;
    }
    pub fn movie_prelude(&self) -> bool {
        self.presentation.movie_prelude()
    }

    pub fn paint_movie(&mut self, picture: &BatchTexture, size: [u32; 2], origin: [f32; 2]) {
        self.presentation.paint_movie(picture, size, origin);
    }
    pub fn phase(&self) -> RadarAnimPhase {
        self.presentation.phase()
    }

    pub fn texture(&self) -> &BatchTexture {
        &self.displayed
    }

    pub fn picture_generation(&self) -> u64 {
        self.picture_generation
    }

    pub fn encode_paints(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        let (quad_count, step_count) =
            radar_paint_buffer_sizes(&self.presentation.paints, self.online.is_some());
        let paints = std::mem::take(&mut self.presentation.paints);
        if paints.is_empty() {
            return;
        }
        self.picture_generation += 1;

        let size = [self.width as f32, self.height as f32];
        let mut quads = Vec::with_capacity(quad_count);
        let mut steps = Vec::with_capacity(step_count);
        let mut origins = vec![[0.0; 2]];
        let mut draw = |steps: &mut Vec<ReplayStep>,
                        texture: &BatchTexture,
                        camera: usize,
                        new: &[SpriteInstance]| {
            if !new.is_empty() {
                steps.push(ReplayStep::Draw {
                    texture: texture.clone(),
                    camera,
                    first: quads.len() as u32,
                    count: new.len() as u32,
                });
                quads.extend_from_slice(new);
            }
        };
        for paint in paints {
            match paint {
                RadarPaint::Clear => steps.push(ReplayStep::Clear),
                RadarPaint::Show => steps.push(ReplayStep::Show),
                RadarPaint::Frame(frame) => {
                    draw(
                        &mut steps,
                        &self.frames[frame],
                        0,
                        &[picture_quad([0.0; 2], size)],
                    );
                }
                RadarPaint::Movie {
                    picture,
                    size: movie,
                    origin,
                } => {
                    let quad = picture_quad(origin, movie.map(|v| v as f32));
                    draw(&mut steps, &picture, 0, &[quad]);
                }
                RadarPaint::Online {
                    map_quads,
                    solid_quads,
                    origin,
                } => {
                    draw(
                        &mut steps,
                        &self.frames[32],
                        0,
                        &[picture_quad([0.0; 2], size)],
                    );
                    if let Some((map, white)) = &self.online {
                        origins.push(origin);
                        let camera = origins.len() - 1;
                        draw(&mut steps, map, camera, &map_quads);
                        draw(&mut steps, white, camera, &solid_quads);
                    }
                }
            }
        }
        while self.cameras.len() < origins.len() {
            self.cameras.push(batch.create_ui_camera(device));
        }
        let ui = batch.ui_camera_uniform();
        for ((buffer, _), origin) in self.cameras.iter().zip(&origins) {
            let camera = CameraUniform {
                screen_size: size,
                camera_pos: *origin,
                zoom: 1.0,
                ..ui
            };
            queue.write_buffer(buffer, 0, bytemuck::bytes_of(&camera));
        }
        if !quads.is_empty() {
            self.quads.write(
                device,
                queue,
                "Radar housing quads",
                bytemuck::cast_slice(&quads),
            );
        }
        let mut segments = steps
            .split(|step| matches!(step, ReplayStep::Show))
            .peekable();
        while let Some(segment) = segments.next() {
            self.encode_segment(batch, encoder, segment);
            if segments.peek().is_some() {
                encoder.copy_texture_to_texture(
                    self.surface.view.texture().as_image_copy(),
                    self.displayed.view.texture().as_image_copy(),
                    wgpu::Extent3d {
                        width: self.width,
                        height: self.height,
                        depth_or_array_layers: 1,
                    },
                );
            }
        }
    }

    fn encode_segment(
        &self,
        batch: &BatchRenderer,
        encoder: &mut wgpu::CommandEncoder,
        segment: &[ReplayStep],
    ) {
        let (load, steps) = match segment
            .iter()
            .rposition(|step| matches!(step, ReplayStep::Clear))
        {
            Some(clear) => (
                wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                &segment[clear + 1..],
            ),
            None if segment.is_empty() => return,
            None => (wgpu::LoadOp::Load, segment),
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Radar housing"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.surface.view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load,
                    store: wgpu::StoreOp::Store,
                },
            })],

            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(crate::render::native_z::STORED_DEPTH_CLEAR),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let Some(quads) = self.quads.buffer() else {
            return;
        };
        for step in steps {
            if let ReplayStep::Draw {
                texture,
                camera,
                first,
                count,
            } = step
            {
                batch.draw_passthrough_range_bound(
                    &mut pass,
                    texture,
                    quads,
                    &self.cameras[*camera].1,
                    *first,
                    *count,
                );
            }
        }
    }
}

fn frame_textures(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    batch: &BatchRenderer,
    frames: &[Vec<u8>],
    width: u32,
    height: u32,
) -> Vec<BatchTexture> {
    frames
        .iter()
        .take(33)
        .map(|frame| batch.create_texture_on_device(device, queue, frame, width, height, None))
        .collect()
}

fn housing_targets(
    device: &wgpu::Device,
    batch: &BatchRenderer,
    width: u32,
    height: u32,
) -> (BatchTexture, BatchTexture, wgpu::TextureView) {
    let format = batch.target_format();
    let (_, depth) =
        crate::render::scaled_copy::create_depth_target(device, "Radar housing", (width, height));
    (
        batch.create_render_target_texture(device, width, height, format),
        batch.create_render_target_texture(device, width, height, format),
        depth,
    )
}

#[cfg(all(test, tests_render_a_r))]
#[path = "availability_tests.rs"]
mod availability_tests;

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    use serde::Deserialize;
    fn housing() -> Vec<Vec<u8>> {
        (0..33).map(|i| [i * 5, 12, 88, 255].repeat(2)).collect()
    }

    #[test]
    fn loaded_radar_comes_back_open_without_a_cue() {
        let mut radar = RadarPresentation::new(&housing(), 2, 1).unwrap();
        radar.restore_availability(true);
        assert_eq!(radar.set_has_radar(true), None);
        assert_eq!(
            (radar.animation.frame, radar.phase()),
            (32, RadarAnimPhase::Online)
        );
        let mut radar = RadarPresentation::new(&housing(), 2, 1).unwrap();
        radar.restore_availability(false);
        assert_eq!(radar.set_has_radar(true), Some(RadarAvailabilityCue::On));
    }

    #[test]
    fn the_housing_steps_only_in_a_draw_that_composites() {
        let mut radar = RadarPresentation::new(&housing(), 2, 1).unwrap();
        let _ = radar.set_has_radar(true);
        for draw in 0..60u64 {
            radar.draw(u32::from(draw % 3 == 0), draw * 16);
        }
        assert_eq!(radar.animation.frame, 10);
    }

    #[test]
    fn native_movie_housing_controls_and_pending_restore() {
        for phase in [RadarAnimPhase::MovieOpening, RadarAnimPhase::MovieRestoring] {
            let mut a = RadarAnimation {
                phase,
                frame: 25,
                last_bucket: 100,
                duration: 4,
            };
            assert!(!a.advance_draw(1_663));
            assert_eq!(a.frame, 25);
            assert!(a.advance_draw(1_664));
            assert_eq!((a.frame, a.last_bucket, a.duration), (26, 104, 4));
            a.frame = 31;
            assert!(a.advance_draw(1_728));
            assert_eq!((a.frame, a.phase), (32, RadarAnimPhase::Online));
        }
        let mut radar = RadarPresentation::new(&housing(), 2, 1).unwrap();
        let _ = radar.set_has_radar(true);
        radar.animation.phase = RadarAnimPhase::Online;
        radar.animation.frame = 32;
        assert!(!radar.movie_prelude());
        assert!(radar.admit_movie());
        assert!(!radar.admit_movie());
        assert!(radar.movie_prelude(), "mode 4 skips the EVA resume");
        assert_eq!(radar.movie_step(true, true), RadarMovieCommand::Announce);
        assert_eq!(radar.movie_step(false, true), RadarMovieCommand::None);
        assert_eq!(
            radar.movie_step(true, false),
            RadarMovieCommand::PrepareStreams
        );
        assert_eq!(radar.movie_step(true, false), RadarMovieCommand::None);
        assert!(radar.movie_prelude());
        assert_eq!(
            radar.movie_step(true, true),
            RadarMovieCommand::StartPlayback
        );
        assert!(!radar.movie_prelude(), "playback resumes EVA every pass");
        let _ = radar.set_has_radar(false);
        assert_eq!(radar.movie, Some(MovieStage::Playback));
        radar.movie_pause_latch = true;
        radar.finish_movie(true);
        assert!(
            radar.movie_pause_latch,
            "retiring117 keeps latch until the next head draw"
        );
        assert_eq!(
            (radar.animation.phase, radar.animation.frame),
            (RadarAnimPhase::MovieOpening, 25)
        );
        radar.finish_movie(false);
        assert!(!radar.movie_pause_latch);
        assert_eq!(radar.animation.phase, RadarAnimPhase::Closing);
    }

    #[test]
    fn a_retired_clip_winds_down_on_the_radars_own_passes() {
        let mut radar = RadarPresentation::new(&housing(), 2, 1).unwrap();
        let _ = radar.set_has_radar(true);
        radar.animation.phase = RadarAnimPhase::Online;
        radar.animation.frame = 32;
        assert!(radar.admit_movie());
        assert_eq!(radar.movie_step(true, true), RadarMovieCommand::Announce);
        assert_eq!(radar.wind_down_retired(true, false), None);
        assert_eq!(radar.wind_down_retired(false, true), None);
        assert_eq!(radar.movie, Some(MovieStage::WaitAnnouncement));
        assert_eq!(radar.wind_down_retired(true, true), None);
        assert_eq!(radar.wind_down_retired(true, true), Some(true));
        assert_eq!(radar.movie, None);
        assert_eq!(
            (radar.animation.phase, radar.animation.frame),
            (RadarAnimPhase::MovieOpening, 25)
        );
        assert_eq!(radar.wind_down_retired(true, true), None);
    }

    #[test]
    fn a_loaded_radar_resumes_as_saved_and_ends_a_playing_clip() {
        let mut opening = RadarPresentation::new(&housing(), 2, 1).unwrap();
        let _ = opening.set_has_radar(true);
        opening.animation.frame = 10;
        opening.animation.last_bucket = 7;
        opening.animation.duration = 4;
        let mut loaded = RadarPresentation::new(&housing(), 2, 1).unwrap();
        loaded.restore_saved(opening.saved());
        assert_eq!(
            (loaded.animation.phase, loaded.animation.frame),
            (RadarAnimPhase::Opening, 10)
        );
        assert_eq!(
            (loaded.animation.last_bucket, loaded.animation.duration),
            (7, 4)
        );
        assert!(loaded.pending_radar);

        let mut playing = RadarPresentation::new(&housing(), 2, 1).unwrap();
        let _ = playing.set_has_radar(true);
        playing.animation.phase = RadarAnimPhase::Online;
        playing.animation.frame = 32;
        assert!(playing.admit_movie());
        let _ = playing.movie_step(true, true);
        let _ = playing.movie_step(true, true);
        let waiting = playing.saved();
        assert_eq!(
            playing.movie_step(true, true),
            RadarMovieCommand::StartPlayback
        );
        let mut loaded = RadarPresentation::new(&housing(), 2, 1).unwrap();
        loaded.restore_saved(waiting);
        assert_eq!(loaded.movie, Some(MovieStage::WaitStreams));
        let mut loaded = RadarPresentation::new(&housing(), 2, 1).unwrap();
        loaded.restore_saved(playing.saved());
        assert_eq!(loaded.movie, None);
        assert_eq!(
            (loaded.animation.phase, loaded.animation.frame),
            (RadarAnimPhase::MovieOpening, 25)
        );
    }

    #[test]
    fn the_housing_settles_once_on_its_final_frame() {
        for (phase, frame) in [
            (RadarAnimPhase::MovieOpening, 31),
            (RadarAnimPhase::Closing, 1),
        ] {
            let mut radar = RadarPresentation::new(&housing(), 2, 1).unwrap();
            radar.animation = RadarAnimation {
                phase,
                frame,
                last_bucket: 100,
                duration: 4,
            };
            assert!(!radar.draw(1, 1_663), "not due");
            assert!(radar.draw(1, 1_664), "{phase:?} settles");
            assert!(!radar.draw(1, 1_728), "settled housing stays");
        }
    }

    #[test]
    fn ordinary_availability_emits_only_admitted_direction_cues() {
        use RadarAvailabilityCue::{Off, On};
        let mut radar = RadarPresentation::new(&housing(), 2, 1).unwrap();
        assert_eq!(radar.set_has_radar(false), None);
        assert_eq!(radar.set_has_radar(true), Some(On));
        assert_eq!(radar.set_has_radar(true), None);
        assert!(radar.advance_draw(1600));
        let timer = (radar.animation.last_bucket, radar.animation.duration);
        let frame = radar.animation.frame;
        assert_eq!(radar.set_has_radar(false), Some(Off));
        assert_eq!(radar.set_has_radar(false), None);
        assert_eq!(radar.set_has_radar(true), Some(On));
        assert_eq!(radar.animation.phase, RadarAnimPhase::Opening);
        assert_eq!(radar.animation.frame, frame);
        assert_eq!(
            (radar.animation.last_bucket, radar.animation.duration),
            timer
        );

        assert!(radar.admit_movie());
        assert_eq!(radar.set_has_radar(false), None, "mode3/4 defers silently");
        radar.finish_movie(false);
        assert_eq!(radar.set_has_radar(false), None);
        assert_eq!(radar.animation.phase, RadarAnimPhase::Closing);
    }

    #[derive(Debug, PartialEq)]
    enum Painted {
        Clear,
        Frame(usize),
        Online,
        Show,
    }
    fn painted(radar: &mut RadarPresentation) -> Vec<Painted> {
        std::mem::take(&mut radar.paints)
            .into_iter()
            .map(|paint| match paint {
                RadarPaint::Clear => Painted::Clear,
                RadarPaint::Frame(frame) => Painted::Frame(frame),
                RadarPaint::Online { .. } => Painted::Online,
                RadarPaint::Show => Painted::Show,
                RadarPaint::Movie { .. } => panic!("no movie plays here"),
            })
            .collect()
    }
    fn online_snapshot(radar: &mut RadarPresentation) {
        let map = SpriteInstance {
            size: [2., 1.],
            uv_size: [1.; 2],
            tint: [1.; 3],
            alpha: 1.,
            ..Default::default()
        };
        radar.retain_online_content(&[map], std::iter::empty(), [0.; 2]);
    }

    #[test]
    fn production_radar_owner_keeps_predue_map_and_rebuilds_online_base() {
        use Painted::{Frame, Online, Show};
        let mut radar = RadarPresentation::new(&housing(), 2, 1).unwrap();
        assert_eq!(painted(&mut radar), [Painted::Clear, Frame(0), Show]);
        let _ = radar.set_has_radar(true);
        for frame in 1..=32 {
            assert!(radar.advance_draw((frame - 1) * 64));
            assert_eq!(painted(&mut radar), [Frame(frame as usize), Show]);
        }
        assert_eq!(radar.phase(), RadarAnimPhase::Online);
        online_snapshot(&mut radar);
        let _ = radar.set_has_radar(false);
        assert!(
            radar.advance_draw(2032),
            "show the retained map before timer is due"
        );
        assert_eq!(painted(&mut radar), [Online, Show]);
        online_snapshot(&mut radar);
        assert_eq!(
            painted(&mut radar),
            [],
            "internal map changes cannot overwrite closing backing"
        );
        let _ = radar.set_has_radar(true);
        assert!(!radar.advance_draw(2032));
        assert!(
            radar.advance_draw(2048),
            "reconstruct Online base when the due transition completes"
        );
        assert_eq!(radar.phase(), RadarAnimPhase::Online);
        assert_eq!(
            painted(&mut radar),
            [Frame(32), Show],
            "old viewport lines cannot survive behind a new online draw"
        );
        online_snapshot(&mut radar);
        let _ = radar.set_has_radar(false);
        assert!(radar.advance_draw(2112));
        assert_eq!(painted(&mut radar), [Online, Frame(31), Show]);
        assert_eq!(radar.phase(), RadarAnimPhase::Closing);
        for frame in (0..31).rev() {
            assert!(radar.advance_draw(2112 + (31 - frame) as u64 * 64));
            assert_eq!(painted(&mut radar), [Frame(frame), Show]);
        }
        assert_eq!(radar.phase(), RadarAnimPhase::Offline);
    }
    #[test]
    fn source_replacement_preserves_current_frame_timer_and_skipped_pixels() {

        let mut radar = RadarPresentation::new(&housing(), 2, 1).unwrap();
        let _ = radar.set_has_radar(true);
        assert!(radar.advance_draw(1000));
        assert_eq!(radar.animation.frame, 1);
        painted(&mut radar);
        let replacement = vec![[60, 120, 180, 255].repeat(2); 33];
        assert!(radar.replace_frames(&replacement, 2, 1));
        assert_eq!(radar.phase(), RadarAnimPhase::Opening);
        assert_eq!(radar.animation.frame, 1);

        assert_eq!(painted(&mut radar), [Painted::Frame(1)]);
        assert!(
            radar.advance_draw(1016),
            "show the replaced source before timer is due"
        );
        assert_eq!(painted(&mut radar), [Painted::Show]);
        assert_eq!(radar.animation.frame, 1);
        assert!(!radar.advance_draw(1040));
        assert!(
            radar.advance_draw(1056),
            "retain original 16ms bucket alignment"
        );
        assert_eq!(radar.animation.frame, 2);
        assert_eq!(painted(&mut radar), [Painted::Frame(2), Painted::Show]);
        assert!(!radar.replace_frames(&vec![vec![0; 8]; 32], 2, 1));
        assert_eq!(painted(&mut radar), []);
        assert_eq!(radar.animation.frame, 2);
        let _ = radar.set_has_radar(false);
        assert!(!radar.advance_draw(1072));
        assert!(radar.advance_draw(1120));
        assert_eq!(
            (radar.phase(), radar.animation.frame),
            (RadarAnimPhase::Closing, 1)
        );
    }

    #[derive(Deserialize)]
    struct Packet {
        cases: Vec<Case>,
    }
    #[derive(Deserialize)]
    struct Case {
        input: [i64; 5],
        output: [i64; 5],
    }
    fn phase(n: i64) -> RadarAnimPhase {
        match n {
            0 => RadarAnimPhase::Offline,
            1 => RadarAnimPhase::Online,
            2 => RadarAnimPhase::Closing,
            3 => RadarAnimPhase::Opening,
            _ => panic!("bad phase"),
        }
    }
    #[test]
    fn availability_reversal_keeps_draw_timer_and_stalls_do_not_catch_up() {
        let mut a = RadarAnimation::default();
        let _ = a.set_has_radar(true);
        assert!(a.advance_draw(1000));
        assert_eq!(a.frame, 1);
        let _ = a.set_has_radar(false);
        assert!(!a.advance_draw(1016));
        assert!(a.advance_draw(1056));
        assert_eq!((a.frame, a.phase), (0, RadarAnimPhase::Offline));
        let _ = a.set_has_radar(true);
        assert!(!a.advance_draw(1072));
        assert!(a.advance_draw(1_000_000));
        assert_eq!(a.frame, 1);
    }
}

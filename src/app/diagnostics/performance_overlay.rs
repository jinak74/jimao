mod panel;
mod view;

use crate::util::time::Instant;
use std::cell::RefCell;

use crate::render::batch::{BatchRenderer, BatchTexture, CameraUniform, InstanceBufferPool};
use crate::render::bit_font::BitFont;
use crate::render::gpu::GpuContext;
use crate::render::hud_paint::Material;

use super::state::FrameTimer;
use crate::app::match_runtime::sim_host::SimHost;
use panel::{DOT, GREEN, HOT, PanelStats, Part, TRACK, WARM};
use view::PanelView;

const EDGE: f32 = 4.0;

const BAR_WIDTH: f32 = 6.0;
const BAR_GAP: f32 = 2.0;
const BAR_HEIGHT: f32 = 12.0;
const BAR_DROP: f32 = 2.0;
const ELLIPSIS: &str = "...";
const POOL_KEY: &str = "window_fps";

pub(crate) struct PerformanceOverlay {
    visible: bool,

    startup_probe: bool,

    thread_rows: bool,

    white: BatchTexture,
    camera_buffer: wgpu::Buffer,
    camera_group: wgpu::BindGroup,

    frame: RefCell<OverlayFrame>,
}

struct OverlayFrame {
    timer: FrameTimer,
    pool: InstanceBufferPool,
    view: PanelView,
    size: [u32; 2],

    depth: Option<wgpu::TextureView>,
    logged_first_frame: bool,
    simulation_rate: SimulationRate,
    stats: PanelStats,

    message_top: i32,
}

#[derive(Default)]
struct SimulationRate {

    tps: Option<f32>,
    last_frame: Option<u32>,
    window_start_ms: u32,
    window_frames: u32,
}

impl SimulationRate {
    fn observe(&mut self, frame: u32, now_ms: u32, held: bool) {
        let mut tps = self.tps.unwrap_or(0.0);
        if self.last_frame != Some(frame) {
            match self.last_frame.map(|last| frame.wrapping_sub(last)) {
                Some(delta) if delta <= 300 => {
                    self.window_frames = self.window_frames.saturating_add(delta);
                }

                _ => {
                    self.window_start_ms = now_ms;
                    self.window_frames = 0;
                    tps = 0.0;
                }
            }
            self.last_frame = Some(frame);
        }
        let elapsed = now_ms.wrapping_sub(self.window_start_ms);
        if held {
            self.window_start_ms = now_ms;
            self.window_frames = 0;
            tps = 0.0;
        } else if elapsed >= 500 {
            tps = self.window_frames as f32 * 1000.0 / elapsed as f32;
            self.window_start_ms = now_ms;
            self.window_frames = 0;
        }
        self.tps = Some(tps);
    }
}

pub(crate) fn observe_simulation(
    overlay: &PerformanceOverlay,
    platform: &crate::app::PlatformState,
    screen: &crate::ui::game_screen::GameScreen,
    match_state: &crate::app::match_runtime::state::MatchState,
    exact_capture: bool,
) {
    if *screen != crate::ui::game_screen::GameScreen::InGame {
        overlay.clear_simulation_rate();
        return;
    }
    let held = exact_capture
        || match_state.presentation_paused(screen)
        || crate::app::state::focus_freeze_active(platform, match_state);
    if let Some(runtime) = match_state.sim_runtime.runtime() {
        overlay.observe_simulation_frame(
            runtime.simulation.session().binary_frame(),
            crate::app::match_runtime::frame_pacer::wall_clock_ms() as u32,
            held,
        );
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PanelPlacement {

    pub(crate) left: f32,

    pub(crate) top: f32,

    pub(crate) scale: f32,

    pub(crate) max_width: f32,
}

impl PanelPlacement {

    fn top_left(left: f32, top: f32, width: f32, scale: f32) -> Self {
        Self {
            left: left + EDGE * scale,
            top: top + EDGE * scale,
            scale,
            max_width: (width - 2.0 * (EDGE + 1.0) * scale).max(0.0),
        }
    }

    fn battlefield_rows(self, bottom: f32) -> i32 {
        ((bottom - self.top) / self.scale + 2.0 * EDGE).ceil() as i32
    }
}

pub(crate) struct MatchPanel<'a> {
    pub(crate) placement: PanelPlacement,
    pub(crate) host: &'a SimHost,
    pub(crate) loop_counts: crate::app::match_runtime::frame_pacer::LoopCounts,
}

pub(crate) fn match_panel<'a>(
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    screen: &crate::ui::game_screen::GameScreen,
    match_state: &'a crate::app::match_runtime::state::MatchState,
    persistence: &crate::app::persistence::PersistenceState,
) -> Option<MatchPanel<'a>> {
    if *screen != crate::ui::game_screen::GameScreen::InGame {
        return None;
    }

    let (x, y, width, _) = crate::app::input::camera::tactical_viewport_px(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        persistence,
    );
    let (scale, origin) = renderer
        .tactical_zoom(screen)
        .map_or((1.0, (0, 0)), |zoom| {
            (zoom.percent as f32 / 100.0, zoom.origin)
        });

    #[cfg(target_os = "android")]
    let (left, top) = {
        let window = platform.window.inner_size();
        let (_, dy) = crate::util::display_insets::frame_offset(
            renderer.render_size(screen),
            (window.width, window.height),
        );

        let lane = match_state.match_presentation.message_list.x() as f32;
        (lane * scale - EDGE * scale, y as f32 * scale + dy as f32)
    };
    #[cfg(not(target_os = "android"))]
    let (left, top) = (
        origin.0 as f32 + x as f32 * scale,
        origin.1 as f32 + y as f32 * scale,
    );
    Some(MatchPanel {
        placement: PanelPlacement::top_left(left, top, width as f32 * scale, scale),
        host: &match_state.sim_runtime,
        loop_counts: platform.frame_pacer.loop_counts(),
    })
}

impl PerformanceOverlay {
    pub(crate) fn new(gpu: &GpuContext, batch: &BatchRenderer) -> Self {
        let (camera_buffer, camera_group) = batch.create_ui_camera(&gpu.device);
        Self {
            visible: false,
            startup_probe: false,
            thread_rows: false,
            white: batch.create_texture(gpu, &[255; 4], 1, 1),
            camera_buffer,
            camera_group,
            frame: RefCell::new(OverlayFrame {
                timer: FrameTimer::new(),
                pool: InstanceBufferPool::new(),
                view: PanelView::new(),
                size: [gpu.config.width, gpu.config.height],
                depth: None,
                logged_first_frame: false,
                simulation_rate: SimulationRate::default(),
                stats: PanelStats::default(),
                message_top: 0,
            }),
        }
    }

    fn observe_simulation_frame(&self, binary_frame: u32, now_ms: u32, held: bool) {
        self.frame
            .borrow_mut()
            .simulation_rate
            .observe(binary_frame, now_ms, held);
    }

    pub(crate) fn clear_simulation_rate(&self) {
        self.frame.borrow_mut().simulation_rate = SimulationRate::default();
    }

    pub(crate) fn record_render_phases(
        &self,
        phases: crate::app::presentation::render::RenderPhases,
    ) {
        if self.visible {
            self.frame.borrow_mut().stats.record_render(phases);
        }
    }

    pub(crate) fn set_startup_probe(&mut self, on: bool) {
        self.startup_probe = on;
    }

    pub(crate) fn is_visible(&self) -> bool {
        self.visible
    }

    pub(crate) fn readings_due(&self, now: Instant) -> bool {
        self.visible && self.frame.borrow_mut().stats.due(now)
    }

    pub(crate) fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    pub(crate) fn toggle(&mut self) -> bool {
        self.visible = !self.visible;
        self.visible
    }

    pub(crate) fn toggle_thread_rows(&mut self) -> bool {
        self.thread_rows = !self.thread_rows;
        self.thread_rows
    }

    pub(crate) fn message_top(&self) -> i32 {
        if !self.visible {
            return 0;
        }
        self.frame.borrow_mut().message_top
    }

    pub(crate) fn encode(
        &self,
        gpu: &GpuContext,
        batch: &BatchRenderer,
        encoder: &mut wgpu::CommandEncoder,
        destination: &wgpu::Texture,
        font: &BitFont,
        in_match: Option<MatchPanel<'_>>,
    ) {
        let mut frame = self.frame.borrow_mut();
        let now = Instant::now();

        frame.timer.sample(now);
        gpu.timer
            .set_active(self.visible || self.startup_probe || cfg!(feature = "perf"));
        if !self.visible {
            frame.stats = PanelStats::default();
            frame.message_top = 0;
            return;
        }
        let size = [destination.width(), destination.height()];
        let over_battlefield = in_match.is_some();
        let (placement, source) = match in_match {
            Some(panel) => (panel.placement, Some((panel.host, panel.loop_counts))),

            None => {
                #[cfg(target_os = "android")]
                let (dx, dy) = {
                    let insets = crate::util::display_insets::get();
                    (insets.left as f32, insets.top as f32)
                };
                #[cfg(not(target_os = "android"))]
                let (dx, dy) = (0.0, 0.0);
                let scale =
                    crate::ui::shell::geom::shell_scale_for_window(size[0] as i32, size[1] as i32)
                        .factor();
                (PanelPlacement::top_left(dx, dy, size[0] as f32, scale), None)
            }
        };
        if frame.stats.due(now) {
            let frame_ms = frame.timer.frame_ms_mean();
            let tps = frame.simulation_rate.tps;
            let gpu_ms = gpu.timer.take_frame_ms();
            frame
                .stats
                .close_window(now, frame_ms, tps, source.and_then(match_sample), gpu_ms);
        }
        let frame = &mut *frame;
        let mut rows = panel::rows(&frame.stats.shown, self.thread_rows);
        let bottom = layout_rows(font, &mut rows, placement, &mut frame.view);
        frame.message_top = if over_battlefield {
            placement.battlefield_rows(bottom)
        } else {
            0
        };
        frame.view.paint(font);
        if !frame.logged_first_frame {
            log::info!(
                "Performance panel: final window surface {}x{}, {} quads",
                size[0],
                size[1],
                frame.view.painted().instances().len()
            );
            frame.logged_first_frame = true;
        }
        self.draw(gpu, batch, encoder, destination, frame, font);
    }

    fn draw(
        &self,
        gpu: &GpuContext,
        batch: &BatchRenderer,
        encoder: &mut wgpu::CommandEncoder,
        destination: &wgpu::Texture,
        frame: &mut OverlayFrame,
        font: &BitFont,
    ) {
        let size = [destination.width(), destination.height()];
        if frame.size != size {
            frame.depth = None;
            frame.size = size;
        }

        let depth = frame
            .depth
            .get_or_insert_with(|| gpu.create_depth_texture());
        let camera = CameraUniform {
            screen_size: [size[0] as f32, size[1] as f32],
            camera_pos: [0.0; 2],
            zoom: 1.0,
            world_origin_y: 0.0,
            world_height: 1.0,
            _pad: 0.0,
            native_z_origin_y: 0.0,
            native_z_pan: 0.0,
        };
        gpu.queue
            .write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&camera));
        frame.pool.upload(gpu, POOL_KEY, frame.view.painted().instances());
        let view = destination.create_view(&wgpu::TextureViewDescriptor::default());
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Window FPS"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });

        if let Some((buffer, _)) = frame.pool.get(POOL_KEY) {
            for (material, range) in frame.view.painted().runs() {
                let texture = match material {
                    Material::Solid => &self.white,
                    Material::Glyphs => font.atlas(),

                    Material::Pictures
                    | Material::Controls
                    | Material::Side
                    | Material::Column
                    | Material::Icons
                    | Material::PageArt
                    | Material::Popup => continue,
                };
                batch.draw_passthrough_range_bound(
                    &mut pass,
                    texture,
                    buffer,
                    &self.camera_group,
                    range.start,
                    range.len() as u32,
                );
            }
        }
    }
}

fn match_sample(
    (host, loop_counts): (&SimHost, crate::app::match_runtime::frame_pacer::LoopCounts),
) -> Option<panel::MatchSample> {
    let frame = host.frame()?;
    Some(panel::MatchSample {
        units: frame.objects().len() - frame.structures().len(),
        profile: host.runtime()?.simulation.frame_profile().totals_ns(),
        loop_counts,
    })
}

fn layout_rows(
    font: &BitFont,
    rows: &mut [Vec<Part>],
    placement: PanelPlacement,
    view: &mut PanelView,
) -> f32 {
    let scale = placement.scale;
    let row_height = (font.cell_height() + 2.0) * scale;
    let left = placement.left.round();
    let mut box_top = placement.top.round();
    let max_width = placement.max_width / scale;
    view.begin(scale);
    for row in rows.iter_mut() {
        let fit = font
            .first_fit(|font| row_width(font, row) <= max_width)
            .unwrap_or_else(|tightest| tightest);
        font.fitted(fit, |font| {
            fit_row(font, row, max_width);
            let width = row_width(font, row) * scale + 2.0 * scale;
            view.solid([left, box_top], [width, row_height], [0; 3]);
            let text_top = box_top + scale;
            let mut x = left + scale;
            for part in row.iter() {
                match part {
                    Part::Text(text, rgb) => {
                        let width = font.text_width(text) as f32 * scale;
                        let size = [width, font.cell_height() * scale];
                        view.text([x, text_top], size, text, *rgb, fit);
                        x += width;
                    }
                    Part::Bars(loads) => {
                        let bar_top = text_top + BAR_DROP * scale;
                        for (index, &load) in loads.iter().enumerate() {
                            let bar_x = x + index as f32 * (BAR_WIDTH + BAR_GAP) * scale;
                            let size = [BAR_WIDTH * scale, BAR_HEIGHT * scale];
                            view.solid([bar_x, bar_top], size, TRACK);
                            let filled = (BAR_HEIGHT * load.clamp(0.0, 100.0) / 100.0)
                                .round()
                                .max(1.0);
                            let color = if load >= 90.0 {
                                HOT
                            } else if load >= 75.0 {
                                WARM
                            } else {
                                GREEN
                            };
                            view.solid(
                                [bar_x, bar_top + (BAR_HEIGHT - filled) * scale],
                                [size[0], filled * scale],
                                color,
                            );
                        }
                        x += bars_width(loads.len()) * scale;
                    }
                }
            }
        });
        box_top += row_height;
    }
    box_top
}

fn row_width(font: &BitFont, row: &[Part]) -> f32 {
    row.iter()
        .map(|part| match part {
            Part::Text(text, _) => font.text_width(text) as f32,
            Part::Bars(loads) => bars_width(loads.len()),
        })
        .sum()
}

fn bars_width(count: usize) -> f32 {
    (count as f32 * (BAR_WIDTH + BAR_GAP) - BAR_GAP).max(0.0)
}

fn fit_row(font: &BitFont, row: &mut [Part], max_width: f32) {
    let width = row_width(font, row);
    if width <= max_width {
        return;
    }
    let Some(Part::Text(text, _)) = row.last_mut() else {
        return;
    };
    let others = width - font.text_width(text) as f32;
    while others + font.text_width(text) as f32 > max_width {
        let Some(entry) = text.rfind(DOT) else {
            break;
        };
        text.truncate(entry);
    }
    if others + font.text_width(text) as f32 <= max_width {
        return;
    }
    crate::render::text_audit::cut_off(text, max_width as u32);
    *text = font.truncate_with_ellipsis(text, (max_width - others).max(0.0) as u32, ELLIPSIS);
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;
    use crate::render::batch::SpriteInstance;

    fn painted(
        font: &BitFont,
        rows: &mut [Vec<Part>],
        placement: PanelPlacement,
    ) -> (f32, Vec<SpriteInstance>) {
        let mut view = PanelView::new();
        let bottom = layout_rows(font, rows, placement, &mut view);
        let paint = view.paint(font);
        let (material, solids) = paint.runs()[0].clone();
        assert_eq!(material, Material::Solid);
        let solids = solids.start as usize..solids.end as usize;
        (bottom, paint.instances()[solids].to_vec())
    }

    #[test]
    fn the_unit_count_holds_while_a_tick_is_lent() {
        use crate::map::entities::EntityCategory;
        use crate::sim::{combat::Health, game_entity::GameEntity, runtime::SimRuntime};

        let mut sim = crate::sim::world::Simulation::new();
        let owner = sim.intern("Americans");
        let tank = sim.intern("GTNK");
        let yard = sim.intern("GACNST");
        for (id, kind, category) in [
            (1, tank, EntityCategory::Unit),
            (2, yard, EntityCategory::Structure),
            (3, tank, EntityCategory::Unit),
        ] {
            sim.entities_mut_for_test()
                .insert(GameEntity::new_at_frame_zero_for_test(
                    id,
                    10 + id as u16,
                    10,
                    0,
                    0,
                    owner,
                    Health::new(100),
                    kind,
                    category,
                    0,
                    5,
                    false,
                ));
        }
        let mut host = SimHost::default();
        host.install(Some(SimRuntime::from_simulation(sim)));
        let units =
            |host: &SimHost| match_sample((host, Default::default())).map(|sample| sample.units);
        assert_eq!(units(&host), Some(2));
        let (go, wait) = std::sync::mpsc::channel::<()>();
        assert!(host.lend(Box::new(move |_| {
            wait.recv().unwrap();
            Box::new(())
        })));
        assert_eq!(units(&host), Some(2), "counted beside the lent tick");
        go.send(()).unwrap();
        assert!(host.take_job_result().is_some());
    }

    #[test]
    fn simulation_rate_counts_logic_frames_not_draws() {
        let mut rate = SimulationRate::default();
        rate.observe(10, 100, false);
        for now in 101..500 {
            rate.observe(10, now, false);
        }
        rate.observe(11, 600, false);
        assert_eq!(rate.tps, Some(2.0));
        rate.observe(11, 601, true);
        assert_eq!(rate.tps, Some(0.0));
    }

    #[test]
    fn a_row_too_wide_for_the_battlefield_loses_the_end_of_its_last_text() {
        let font = crate::render::bit_font::tests::make_test_font(
            &[(u16::from(b'a'), 4), (u16::from(b'.'), 1)],
            3,
        );
        let mut row = vec![
            Part::Text("aa".to_owned(), GREEN),
            Part::Bars(vec![50.0]),
            Part::Text("aaaaaaaa".to_owned(), WARM),
        ];
        let fits = row_width(&font, &row) - 9.0;
        fit_row(&font, &mut row, fits);
        assert!(row_width(&font, &row) <= fits);
        let Part::Text(text, _) = &row[2] else {
            panic!("the last part stays text");
        };
        assert!(text.ends_with(ELLIPSIS) && text.len() < "aaaaaaaa...".len());
    }

    #[test]
    fn a_row_too_wide_drops_whole_entries_before_cutting_a_word() {
        let font = crate::render::bit_font::tests::make_test_font(
            &[(u16::from(b'a'), 4), (0xB7, 2), (u16::from(b'.'), 1)],
            3,
        );
        let two = format!("aa{DOT}aaaa");
        let mut row = vec![Part::Text(format!("{two}{DOT}aaaaaa"), GREEN)];
        fit_row(&font, &mut row, font.text_width(&two) as f32 + 1.0);
        assert_eq!(row[0], Part::Text(two, GREEN));
    }

    #[test]
    fn a_row_a_little_too_wide_narrows_instead_of_losing_its_end() {
        let font = crate::render::bit_font::tests::make_vector_test_font();
        let text = "Most CPU:  Objects 38%";
        let natural = font.text_width(text) as f32;
        let mut rows = vec![vec![Part::Text(text.to_owned(), GREEN)]];
        let placement = PanelPlacement {
            left: 0.0,
            top: 0.0,
            scale: 1.0,
            max_width: natural * 0.9,
        };
        let (_, boxes) = painted(&font, &mut rows, placement);
        assert_eq!(rows[0][0], Part::Text(text.to_owned(), GREEN));

        assert!(
            boxes[0].size[0] <= natural * 0.9 + 2.0,
            "{}",
            boxes[0].size[0]
        );
    }

    #[test]
    fn rows_hang_from_the_top_left_corner_above_the_messages() {
        let font = crate::render::bit_font::tests::make_test_font(&[(u16::from(b'a'), 4)], 3);
        let mut rows = vec![
            vec![Part::Text("aa".to_owned(), GREEN)],
            vec![Part::Text("aaaa".to_owned(), GREEN)],
        ];

        let placement = PanelPlacement::top_left(100.0, 50.0, 400.0, 2.0);
        let (bottom, boxes) = painted(&font, &mut rows, placement);

        let row_height = (font.cell_height() + 2.0) * 2.0;
        for (index, quad) in boxes.iter().enumerate() {
            assert_eq!(quad.position, [108.0, 58.0 + index as f32 * row_height]);
        }
        assert!(boxes[0].size[0] < boxes[1].size[0]);
        assert_eq!(bottom, 58.0 + 2.0 * row_height);

        let message_top = 50.0 + placement.battlefield_rows(bottom) as f32 * 2.0;
        assert_eq!(message_top, bottom + EDGE * 2.0);
    }
}

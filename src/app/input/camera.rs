use crate::app::PlatformState;
use crate::app::frontend::state::FrontendState;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::renderer_state::RendererState;
use crate::app::types::ScrollDir;
use crate::map::terrain;
use crate::ui::game_screen::GameScreen;

const KEY_SCROLL_DISTANCE: f32 = 21.0;

const KEY_SCROLL_SHIFT_MULTIPLIER: f32 = 2.5;

const KEY_SCROLL_CTRL_CELL_SHIFT: u32 = 8;

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct PendingCameraScroll {
    world_pixels: (f32, f32),
    focus: CameraFocus,
    last_ai_frame: u32,
}

impl Default for PendingCameraScroll {
    fn default() -> Self {

        Self {
            world_pixels: (0.0, 0.0),
            focus: CameraFocus::default(),
            last_ai_frame: u32::MAX,
        }
    }
}

pub(crate) fn saved_tactical_view(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> crate::sim::snapshot::SavedTacticalView {
    let input = &match_state.input;
    let (width, height) = tactical_centring_size(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        persistence,
    );
    let center = tactical_camera_center(
        (input.camera_x, input.camera_y),
        width as f32,
        height as f32,
        input.zoom_level,
    );
    input
        .pending_camera_scroll
        .saved_view(center, input.zoom_level)
}

pub(crate) fn validate_saved_tactical_view(
    saved: &crate::sim::snapshot::SavedTacticalView,
) -> Result<(), String> {
    if saved
        .view_center_world_pixels
        .iter()
        .any(|value| !value.is_finite())
        || !saved.zoom.is_finite()

        || !(saved.zoom > 0.0 && saved.zoom <= MAX_ZOOM)
    {
        return Err("nonfinite view or unsupported zoom".to_owned());
    }
    if saved.focus_rate_bits != 0 && !CameraFocus::RATE_BITS.contains(&saved.focus_rate_bits) {
        return Err("unknown focus rate".to_owned());
    }
    let progress = f32::from_bits(saved.focus_progress_bits);
    if !progress.is_finite() || !(0.0..=1.0).contains(&progress) {
        return Err("focus progress outside zero through one".to_owned());
    }
    Ok(())
}

pub(crate) fn restore_tactical_view(
    platform: &PlatformState,
    renderer: &mut RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
    saved: Option<crate::sim::snapshot::SavedTacticalView>,
) {

    renderer.native_z_seed.reset();
    match_state.input.pending_camera_scroll = PendingCameraScroll::default();
    let Some(saved) = saved else {
        return;
    };

    renderer.hd_art_zoom_pending = false;
    let viewport = tactical_centring_size(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        persistence,
    );
    restore_camera_input(
        &mut match_state.input,
        &saved,
        viewport,
        persistence.options_profile.mouse_wheel_zoom,
    );
    let point = clamp_camera_point_for_state(
        platform,
        match_state,
        persistence,
        (match_state.input.camera_x, match_state.input.camera_y),
        renderer.render_width(screen) as f32,
        renderer.render_height(screen) as f32,
    );
    match_state.input.camera_x = point.0;
    match_state.input.camera_y = point.1;
}

fn restore_camera_input(
    input: &mut crate::app::input::state::MatchInputState,
    saved: &crate::sim::snapshot::SavedTacticalView,
    viewport: (u32, u32),
    mouse_wheel_zoom: bool,
) {
    let zoom = if mouse_wheel_zoom {
        saved.zoom.clamp(MIN_ZOOM, MAX_ZOOM)
    } else {
        1.0
    };
    input.zoom_level = zoom;
    input.zoom_target = zoom;
    let point = tactical_camera_top_left(
        (
            saved.view_center_world_pixels[0],
            saved.view_center_world_pixels[1],
        ),
        viewport.0 as f32,
        viewport.1 as f32,
        zoom,
    );
    input.camera_x = point.0;
    input.camera_y = point.1;
    input.pending_camera_scroll.restore_saved_view(saved);
}

impl PendingCameraScroll {
    fn saved_view(&self, center: (f32, f32), zoom: f32) -> crate::sim::snapshot::SavedTacticalView {
        crate::sim::snapshot::SavedTacticalView {
            view_center_world_pixels: [center.0, center.1],
            zoom,
            focus_start: self.focus.start,
            focus_target: self.focus.target,
            focus_rate_bits: self.focus.rate_bits,
            focus_progress_bits: self.focus.progress_bits,
            last_ai_frame: self.last_ai_frame,
        }
    }

    fn restore_saved_view(&mut self, saved: &crate::sim::snapshot::SavedTacticalView) {

        self.world_pixels = (0.0, 0.0);
        self.focus = CameraFocus {
            start: saved.focus_start,
            target: saved.focus_target,
            rate_bits: saved.focus_rate_bits,
            progress_bits: saved.focus_progress_bits,
        };
        self.last_ai_frame = saved.last_ai_frame;
    }
}

pub(crate) fn reset_camera_for_new_scenario(input: &mut MatchInputState) {
    input.pending_camera_scroll = PendingCameraScroll::default();
}

#[derive(Debug, Default, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct CameraFocus {
    start: [i32; 2],
    target: [i32; 2],
    rate_bits: u32,
    progress_bits: u32,
}

#[derive(Clone, Copy)]
struct CameraAiFrame {
    frame: u32,
    scenario_started: bool,
    replay_blocked: bool,
}

impl CameraFocus {

    const RATE_BITS: [u32; 5] = [
        0x3ac4_9ba6,
        0x3b44_9ba6,
        0x3bf5_c28f,
        0x3cf5_c28f,
        0x3d75_c28f,
    ];

    fn advance(&mut self) -> [i32; 2] {
        use crate::util::native_x87::{NativeF32Bits, NativeF64Bits, X87Chop53, X87Ordering};
        let load = |bits| X87Chop53::load_f32(NativeF32Bits::from_bits(bits)).unwrap();
        let one = X87Chop53::load_f64(NativeF64Bits::ONE).unwrap();

        let sum = X87Chop53::add(load(self.progress_bits), load(self.rate_bits));
        self.progress_bits = if X87Chop53::compare(sum, one) == X87Ordering::Greater {
            NativeF32Bits::ONE.bits()
        } else {
            X87Chop53::store_f32(sum).unwrap().bits()
        };
        let progress = load(self.progress_bits);
        let remaining = X87Chop53::sub(one, progress);

        let center = std::array::from_fn(|axis| {
            X87Chop53::ftol_i32_low_masked(X87Chop53::add(
                X87Chop53::mul(X87Chop53::load_i32(self.target[axis]), progress),
                X87Chop53::mul(X87Chop53::load_i32(self.start[axis]), remaining),
            ))
        });
        if self.progress_bits == NativeF32Bits::ONE.bits() {
            *self = Self::default();
        }
        center
    }
}

impl PendingCameraScroll {
    fn request(&mut self, movement: (f32, f32)) {
        self.world_pixels.0 += movement.0;
        self.world_pixels.1 += movement.1;
    }

    fn is_idle(&self) -> bool {
        self.world_pixels == (0.0, 0.0) && !self.focus_running()
    }

    fn focus_running(&self) -> bool {
        self.focus.target != [0, 0] && self.focus.rate_bits != 0
    }

    pub(crate) fn blocks_tactical_tooltip(&self) -> bool {
        let rate = f32::from_bits(self.focus.rate_bits);
        rate != 0.0 && !rate.is_nan()
    }

    fn clear(&mut self) {
        self.world_pixels = (0.0, 0.0);
    }

    fn commit(
        &mut self,
        current: (f32, f32),
        mouse: (f32, f32),
        clamp: impl FnOnce((f32, f32)) -> (f32, f32),
    ) -> (f32, f32) {
        let requests = std::mem::take(&mut self.world_pixels);
        if (requests.0 + mouse.0, requests.1 + mouse.1) == (0.0, 0.0) {

            return current;
        }
        clamp((
            current.0 + requests.0 + mouse.0,
            current.1 + requests.1 + mouse.1,
        ))
    }

    fn focus_on(
        &mut self,
        current: (f32, f32),
        coord: [i32; 3],
        velocity: i32,
        viewport: (f32, f32),
        zoom: f32,
    ) -> bool {
        let Some(rate_bits) = usize::try_from(velocity)
            .ok()
            .and_then(|index| CameraFocus::RATE_BITS.get(index).copied())
        else {
            return false;
        };
        let bias = crate::util::lepton::absolute_leptons_to_screen(0, 0, 0);
        let target = crate::util::lepton::absolute_leptons_to_screen(coord[0], coord[1], coord[2]);
        self.focus = CameraFocus {
            start: [
                (current.0 + viewport.0 / (2.0 * zoom) - bias.0) as i32,
                (current.1 + viewport.1 / (2.0 * zoom) - bias.1) as i32,
            ],
            target: [(target.0 - bias.0) as i32, (target.1 - bias.1) as i32],
            rate_bits,
            progress_bits: 0,
        };
        true
    }

    fn advance_ai(
        &mut self,
        current: (f32, f32),
        mouse: (f32, f32),
        admission: CameraAiFrame,
        viewport: (f32, f32),
        zoom: f32,
        clamp: impl FnOnce((f32, f32)) -> (f32, f32),
    ) -> (f32, f32) {
        self.request(mouse);
        if admission.replay_blocked {
            return current;
        }
        let focus_active = admission.scenario_started && self.focus_running();
        let advance_focus = self.last_ai_frame != admission.frame && focus_active;
        self.last_ai_frame = admission.frame;
        if advance_focus {
            let center = self.focus.advance();
            self.clear();
            let bias = crate::util::lepton::absolute_leptons_to_screen(0, 0, 0);
            clamp(tactical_camera_top_left(
                (center[0] as f32 + bias.0, center[1] as f32 + bias.1),
                viewport.0,
                viewport.1,
                zoom,
            ))
        } else {
            self.commit(current, (0.0, 0.0), clamp)
        }
    }
}

pub(crate) fn set_camera_position(
    input: &mut crate::app::input::state::MatchInputState,
    point: (f32, f32),
) {
    input.camera_x = point.0;
    input.camera_y = point.1;
    input.pending_camera_scroll.clear();
}

pub(crate) const MIN_ZOOM: f32 = 0.5;

pub(crate) const MAX_ZOOM: f32 = 4.0;

const NOTCHES_PER_DOUBLING: f32 = 4.0;

const MAX_SCROLL_CATCH_UP_STEPS: u32 = 8;

const SCROLL_STEP_US: u64 = 1_000 << RADAR_TIMER_MS_SHIFT;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum ScrollSteps {

    None,

    Whole,

    Span { from: f64, to: f64 },
}

impl ScrollSteps {

    pub(crate) fn owed(self) -> f32 {
        match self {
            Self::None => 0.0,
            Self::Whole => 1.0,
            Self::Span { from, to } => (to - from) as f32,
        }
    }

    fn shares(self) -> impl Iterator<Item = (u32, f32)> {
        let (from, to) = match self {
            Self::Span { from, to } if to > from => (from, to),
            _ => (0.0, 0.0),
        };
        (from.floor() as u64..to.ceil() as u64).map(move |unit| {
            let start = (unit as f64).max(from);
            let end = ((unit + 1) as f64).min(to);
            (unit as u32, (end - start) as f32)
        })
    }
}

fn whole_window_pixels(carry: &mut (f32, f32), movement: (f32, f32)) -> (f32, f32) {
    if movement == (0.0, 0.0) {
        *carry = (0.0, 0.0);
        return movement;
    }
    let total = (carry.0 + movement.0, carry.1 + movement.1);
    let whole = (total.0.round(), total.1.round());
    *carry = (total.0 - whole.0, total.1 - whole.1);
    whole
}

const EDGE_SCROLL_SPEED_TABLE: [i32; 9] = [448, 384, 320, 256, 192, 128, 64, 32, 16];

const DEFAULT_SCROLL_MULTIPLIER: f64 = 0.07;

const EDGE_SCROLL_ZONE_FRACTION_X: f64 = 0.16;

const EDGE_SCROLL_ZONE_FRACTION_Y: f64 = 0.21;

const RADAR_TIMER_MS_SHIFT: u32 = 4;

const COAST_STEP_TICKS: u32 = 1;

const DIR16_PER_RADIAN: f64 = -(32768.0 / std::f64::consts::PI);

const OCTANT_DELTA: [(f32, f32); 8] = [
    (0.0, -1.0),
    (1.0, -1.0),
    (1.0, 0.0),
    (1.0, 1.0),
    (0.0, 1.0),
    (-1.0, 1.0),
    (-1.0, 0.0),
    (-1.0, -1.0),
];

#[derive(Debug, Clone)]
pub(crate) struct EdgeScrollState {

    epoch: crate::util::time::Instant,

    coast_level: i32,

    octant: usize,

    last_coast_change: Option<u32>,

    last_scroll_pass: Option<u64>,

    mouse_step: Option<(u32, (f32, f32))>,

    mouse_carry: (f32, f32),
    key_carry: (f32, f32),

    last_scrolled: Option<u32>,
}

impl Default for EdgeScrollState {
    fn default() -> Self {
        Self {
            epoch: crate::util::time::Instant::now(),
            coast_level: 0,
            octant: 0,
            last_coast_change: None,
            last_scroll_pass: None,
            mouse_step: None,
            mouse_carry: (0.0, 0.0),
            key_carry: (0.0, 0.0),
            last_scrolled: None,
        }
    }
}

impl EdgeScrollState {

    fn clock_us(&self) -> u64 {
        self.epoch.elapsed().as_micros() as u64
    }

    pub(crate) fn radar_timer(&self) -> u32 {
        (self.clock_us() / SCROLL_STEP_US) as u32
    }

    pub(crate) fn take_scroll_steps(
        &mut self,
        now_us: u64,
        admitted: bool,
        view_held: bool,
        game_frame: bool,
    ) -> ScrollSteps {
        let last = self.last_scroll_pass.replace(now_us);
        if !admitted {
            return ScrollSteps::None;
        }
        if view_held {
            return if game_frame {
                ScrollSteps::Whole
            } else {
                ScrollSteps::None
            };
        }
        let Some(last) = last else {
            return ScrollSteps::Whole;
        };
        let to = now_us as f64 / SCROLL_STEP_US as f64;
        let from =
            (last as f64 / SCROLL_STEP_US as f64).max(to - f64::from(MAX_SCROLL_CATCH_UP_STEPS));
        if to > from {
            ScrollSteps::Span { from, to }
        } else {
            ScrollSteps::None
        }
    }

    fn note_scrolled(&mut self) {
        self.last_scrolled = Some(self.radar_timer());
    }

    fn timer_expired(&self, now: u32) -> bool {
        match self.last_coast_change {
            None => true,
            Some(stamp) => now.wrapping_sub(stamp) >= COAST_STEP_TICKS,
        }
    }

    fn ramp_up(&mut self, now: u32) {
        if self.timer_expired(now) {
            self.last_coast_change = Some(now);
            self.coast_level += 1;
        }
    }

    fn decay(&mut self, now: u32) {
        if self.timer_expired(now) {
            self.last_coast_change = Some(now);
            self.coast_level = (self.coast_level - 1).max(0);
        }
    }

    fn coasting_direction(&self) -> Option<ScrollDir> {
        (self.coast_level > 0).then(|| scroll_dir_from_octant(self.octant))
    }
}

fn zone_reference(value: i32, size: i32, fraction: f64) -> i32 {
    let value = value as f64;
    let size_f = size as f64;
    if value < size_f * fraction {
        0
    } else if value <= (1.0 - fraction) * size_f {
        size / 2
    } else {
        size - 1
    }
}

fn edge_scroll_octant(x: i32, y: i32, view_w: i32, view_h: i32) -> usize {
    let ref_x = zone_reference(x, view_w, EDGE_SCROLL_ZONE_FRACTION_X);
    let ref_y = zone_reference(y, view_h, EDGE_SCROLL_ZONE_FRACTION_Y);
    let centre_x = view_w / 2;
    let centre_y = view_h / 2;

    let angle = f64::from(centre_y - ref_y).atan2(f64::from(ref_x - centre_x));

    let dir16 = ((angle - std::f64::consts::FRAC_PI_2) * DIR16_PER_RADIAN).trunc() as i32 as u16;

    let dir8 = crate::util::direction_tables::round_facing16_to_8(dir16);
    usize::from(crate::util::direction::direction_from_facing(dir8))
}

fn scroll_dir_from_octant(octant: usize) -> ScrollDir {
    match octant & 7 {
        0 => ScrollDir::N,
        1 => ScrollDir::NE,
        2 => ScrollDir::E,
        3 => ScrollDir::SE,
        4 => ScrollDir::S,
        5 => ScrollDir::SW,
        6 => ScrollDir::W,
        _ => ScrollDir::NW,
    }
}

fn scroll_dir_octant(dir: ScrollDir) -> usize {
    match dir {
        ScrollDir::N => 0,
        ScrollDir::NE => 1,
        ScrollDir::E => 2,
        ScrollDir::SE => 3,
        ScrollDir::S => 4,
        ScrollDir::SW => 5,
        ScrollDir::W => 6,
        ScrollDir::NW => 7,
    }
}

pub(crate) fn edge_scroll_intent(
    cursor: (f32, f32),
    view_w: i32,
    view_h: i32,
) -> Option<ScrollDir> {
    if !(0.0..view_w as f32).contains(&cursor.0) || !(0.0..view_h as f32).contains(&cursor.1) {
        return None;
    }
    let x = cursor.0.floor() as i32;
    let y = cursor.1.floor() as i32;
    (x == 0 || y == 0 || x == view_w - 1 || y == view_h - 1)
        .then(|| scroll_dir_from_octant(edge_scroll_octant(x, y, view_w, view_h)))
}

pub(crate) fn camera_input_idle(
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
) -> bool {
    input
        .keys_held
        .iter()
        .all(|key| input.planning.owns_key(*key))
        && input.pending_camera_scroll.is_idle()
        && !input.minimap_press_active()
        && !input.tactical_mouse.captured
        && !input.tactical_mouse.left_held
        && !input.tactical_mouse.right_held
        && !input.tactical_mouse.right_pan_engaged
        && input.edge_scroll.coasting_direction().is_none()
        && !touch_owns_pointer(input)
        && edge_scroll_intent(
            (input.cursor_x, input.cursor_y),
            renderer.render_width(screen) as i32,
            renderer.render_height(screen) as i32,
        )
        .is_none()
}

fn edge_scroll_step_with_context(
    state: &mut EdgeScrollState,
    cursor: (f32, f32),
    view_w: i32,
    view_h: i32,
    scroll_rate: u32,
    scroll_multiplier: f64,
    right_button_held: bool,
    movement_allowed: bool,
    now: u32,
) -> (f32, f32) {
    let active_direction = edge_scroll_intent(cursor, view_w, view_h);

    let rate_floor = i32::try_from(scroll_rate)
        .unwrap_or(i32::MAX)
        .saturating_add(1);
    let base_index = ((8 - state.coast_level).max(rate_floor))
        .clamp(0, EDGE_SCROLL_SPEED_TABLE.len() as i32 - 1);
    state.coast_level = 8 - base_index;

    if let Some(direction) = active_direction {

        state.octant = scroll_dir_octant(direction);
        if !movement_allowed {
            return (0.0, 0.0);
        }
    } else if state.coast_level == 0 {

        state.decay(now);
        return (0.0, 0.0);
    }

    let index = if right_button_held {
        base_index.saturating_add(1).clamp(4, 8)
    } else {
        base_index
    };

    let distance =
        (f64::from(EDGE_SCROLL_SPEED_TABLE[index as usize]) * scroll_multiplier).trunc() as f32;

    if active_direction.is_some() {
        state.ramp_up(now);
    } else {
        state.decay(now);
    }

    if !movement_allowed {

        return (0.0, 0.0);
    }

    let (dx, dy) = OCTANT_DELTA[state.octant];
    (dx * distance, dy * distance)
}

#[cfg(test)]
fn edge_scroll_step(
    state: &mut EdgeScrollState,
    cursor: (f32, f32),
    view_w: i32,
    view_h: i32,
    scroll_rate: u32,
    now: u32,
) -> (f32, f32) {
    edge_scroll_step_with_context(
        state,
        cursor,
        view_w,
        view_h,
        scroll_rate,
        DEFAULT_SCROLL_MULTIPLIER,
        false,
        true,
        now,
    )
}

pub(crate) const VIEW_BOOKMARK_SLOTS: usize = 4;

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ViewBookmarks {
    slots: [(u16, u16); VIEW_BOOKMARK_SLOTS],
}

impl ViewBookmarks {

    pub(crate) fn seed_all(&mut self, rx: u16, ry: u16) {
        self.slots = [(rx, ry); VIEW_BOOKMARK_SLOTS];
    }

    pub(crate) fn set(&mut self, slot: usize, rx: u16, ry: u16) {
        if let Some(entry) = self.slots.get_mut(slot) {
            *entry = (rx, ry);
        }
    }

    pub(crate) fn get(&self, slot: usize) -> Option<(u16, u16)> {
        self.slots.get(slot).copied()
    }

    pub(crate) fn saved_cells(&self) -> [[u16; 2]; VIEW_BOOKMARK_SLOTS] {
        self.slots.map(|(rx, ry)| [rx, ry])
    }

    pub(crate) fn restore_saved_cells(&mut self, cells: [[u16; 2]; VIEW_BOOKMARK_SLOTS]) {
        self.slots = cells.map(|[rx, ry]| (rx, ry));
    }
}

pub(crate) fn tactical_centre_cell(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> (u16, u16) {
    let (tactical_w, tactical_h) = tactical_centring_size(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        persistence,
    );
    let (world_x, world_y) = tactical_camera_center(
        (match_state.input.camera_x, match_state.input.camera_y),
        tactical_w as f32,
        tactical_h as f32,
        match_state.input.zoom_level,
    );
    crate::app::match_runtime::sim_tick::world_point_to_cell(
        world_x,
        world_y,
        match_state.sim_view().and_then(|view| {
            crate::app::match_runtime::sim_tick::tactical_cells(view.simulation())
        }),
    )
}

pub(crate) fn set_view_bookmark(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
    slot: usize,
) {
    let (rx, ry) = tactical_centre_cell(platform, renderer, screen, match_state, persistence);
    match_state.input.view_bookmarks.set(slot, rx, ry);
    log::info!("SetView{}: bookmark set to cell ({rx}, {ry})", slot + 1);
}

pub(crate) fn recall_view_bookmark(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
    slot: usize,
) {
    let Some((rx, ry)) = match_state.input.view_bookmarks.get(slot) else {
        return;
    };
    center_camera_on_cell(
        platform,
        renderer,
        &frontend.screen,
        match_state,
        persistence,
        rx,
        ry,
    );
    crate::app::match_runtime::sim_tick::update_building_placement_preview(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
        crate::app::match_runtime::sim_tick::FoundationCentre::Cursor,
    );
}

pub(crate) fn seed_view_bookmarks_from_opening_view(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
    authored_home: Option<(u16, u16)>,
) {
    let (rx, ry) = authored_home.unwrap_or_else(|| {
        tactical_centre_cell(platform, renderer, screen, match_state, persistence)
    });
    match_state.input.view_bookmarks.seed_all(rx, ry);
}

#[cfg(not(windows))]
const DEFAULT_SYSTEM_DRAG_METRIC_PX: i32 = 4;

#[cfg(windows)]
const SM_CXDRAG: i32 = 68;
#[cfg(windows)]
const SM_CYDRAG: i32 = 69;

#[cfg(windows)]
#[link(name = "user32")]
unsafe extern "system" {
    fn GetSystemMetrics(index: i32) -> i32;
}

fn system_drag_metrics_px() -> (i32, i32) {
    #[cfg(windows)]
    {

        unsafe { (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG)) }
    }
    #[cfg(not(windows))]
    {
        (DEFAULT_SYSTEM_DRAG_METRIC_PX, DEFAULT_SYSTEM_DRAG_METRIC_PX)
    }
}

fn right_drag_threshold_crossed(
    delta_x: f32,
    delta_y: f32,
    drag_metric_x: i32,
    drag_metric_y: i32,
) -> bool {
    delta_x.abs() > drag_metric_x.saturating_mul(2) as f32
        || delta_y.abs() > drag_metric_y.saturating_mul(2) as f32
}

fn window_mouse_pixels(source_distance: f32, resolution_scale: f32) -> f32 {
    if resolution_scale == 1.0 {
        source_distance
    } else {
        (source_distance * resolution_scale).round()
    }
}

const RIGHT_DRAG_RATE_BIAS: u32 = 1;

const RIGHT_DRAG_EDGE_BAND_PX: f32 = 10.0;

const RIGHT_DRAG_EDGE_MIN_PX: i32 = 5;

const RIGHT_DRAG_EDGE_BOOST: i32 = 4;

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct TacticalMouseState {

    pub(crate) captured: bool,

    left_held: bool,

    right_held: bool,

    pub(crate) right_anchor: (f32, f32),

    pub(crate) right_threshold_crossed: bool,

    right_pan_engaged: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RightDragPoll {
    Idle,
    CancelBandBox,
    Pan,
}

impl TacticalMouseState {

    pub(crate) fn record_physical_button(&mut self, button: winit::event::MouseButton, held: bool) {
        match button {
            winit::event::MouseButton::Left => self.left_held = held,
            winit::event::MouseButton::Right => self.right_held = held,
            _ => {}
        }
    }

    pub(crate) fn left_held(&self) -> bool {
        self.left_held
    }

    pub(crate) fn right_held(&self) -> bool {
        self.right_held
    }

    pub(crate) fn reset_for_new_view(&mut self) {
        *self = Self {
            left_held: self.left_held,
            right_held: self.right_held,
            ..Self::default()
        };
    }

    pub(crate) fn reset_on_focus_loss(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn press_may_arm(&self) -> bool {
        !self.captured
    }

    pub(crate) fn begin_left_press(&mut self) -> bool {
        self.left_held = true;
        if !self.press_may_arm() {
            return false;
        }
        self.captured = true;
        true
    }

    pub(crate) fn end_left_press(&mut self) -> bool {
        self.left_held = false;
        if !self.captured {
            return false;
        }
        self.captured = false;

        self.right_pan_engaged = false;
        true
    }

    pub(crate) fn begin_right_drag(&mut self, cursor: (f32, f32)) {
        self.right_anchor = cursor;
        self.right_threshold_crossed = false;
        self.right_pan_engaged = false;
        self.captured = true;
    }

    pub(crate) fn release(&mut self) {
        self.captured = false;
        self.right_threshold_crossed = false;
        self.right_pan_engaged = false;
    }

    pub(crate) fn cancel_mouse_drag(&mut self) {
        self.captured = false;
    }

    pub(crate) fn end_right_press(&mut self) -> Option<bool> {
        self.right_held = false;
        if !self.captured {
            return None;
        }
        let cancel = !self.right_threshold_crossed;
        self.release();
        Some(cancel)
    }

    fn right_pan_active(&self) -> bool {
        self.right_drag_owns_frame() && self.right_pan_engaged
    }

    fn right_drag_owns_frame(&self) -> bool {
        self.captured && self.right_held && !self.left_held
    }

    fn poll_right_drag(
        &mut self,
        cursor: (f32, f32),
        drag_metrics: (i32, i32),
        band_box: bool,
        resolution_scale: f32,
    ) -> RightDragPoll {
        if !self.right_drag_owns_frame() {
            return RightDragPoll::Idle;
        }
        self.right_threshold_crossed |= right_drag_threshold_crossed(
            window_mouse_pixels(cursor.0 - self.right_anchor.0, resolution_scale),
            window_mouse_pixels(cursor.1 - self.right_anchor.1, resolution_scale),
            drag_metrics.0,
            drag_metrics.1,
        );
        if !self.right_threshold_crossed {
            return RightDragPoll::Idle;
        }
        if !self.right_pan_engaged {
            if band_box {
                return RightDragPoll::CancelBandBox;
            }
            self.right_pan_engaged = true;
        }
        RightDragPoll::Pan
    }
}

fn right_drag_pan_step(
    anchor: (f32, f32),
    cursor: (f32, f32),
    view_w: f32,
    view_h: f32,
    scroll_rate: u32,
) -> (f32, f32) {

    let mut dx = (cursor.0 - anchor.0).trunc() as i32;
    let mut dy = (cursor.1 - anchor.1).trunc() as i32;

    if dx == 0 {
        if anchor.0 <= 0.0 {
            dx = -1;
        } else if anchor.0 >= view_w - 1.0 {
            dx = 1;
        }
    }
    if dy == 0 {
        if anchor.1 <= 0.0 {
            dy = -1;
        } else if anchor.1 >= view_h {
            dy = 1;
        }
    }

    if anchor.0 < RIGHT_DRAG_EDGE_BAND_PX && dx < 0 {
        dx = dx.min(-RIGHT_DRAG_EDGE_MIN_PX) * RIGHT_DRAG_EDGE_BOOST;
    } else if anchor.0 > view_w - RIGHT_DRAG_EDGE_BAND_PX && dx > 0 {
        dx = dx.max(RIGHT_DRAG_EDGE_MIN_PX) * RIGHT_DRAG_EDGE_BOOST;
    }
    if anchor.1 < RIGHT_DRAG_EDGE_BAND_PX && dy < 0 {
        dy = dy.min(-RIGHT_DRAG_EDGE_MIN_PX) * RIGHT_DRAG_EDGE_BOOST;
    } else if anchor.1 > view_h - RIGHT_DRAG_EDGE_BAND_PX && dy > 0 {
        dy = dy.max(RIGHT_DRAG_EDGE_MIN_PX) * RIGHT_DRAG_EDGE_BOOST;
    }

    (
        right_drag_axis_distance(dx, scroll_rate) as f32,
        right_drag_axis_distance(dy, scroll_rate) as f32,
    )
}

fn right_drag_axis_distance(displacement: i32, scroll_rate: u32) -> i32 {
    debug_assert!(
        scroll_rate <= 6,
        "the live options owner projects rates to 0..6"
    );
    let divisor = i64::from(scroll_rate) + i64::from(RIGHT_DRAG_RATE_BIAS);
    let displacement = i64::from(displacement);
    let quotient = displacement / divisor;
    let reciprocal_shortfall =
        displacement != 0 && displacement % divisor == 0 && matches!(divisor, 3 | 5 | 6 | 7);
    (quotient - i64::from(reciprocal_shortfall) * displacement.signum()) as i32
}

fn latch_right_drag(renderer: &RendererState, screen: &GameScreen, input: &mut MatchInputState) {
    let resolution_scale = renderer
        .tactical_zoom(screen)
        .map_or(1.0, |zoom| zoom.scale());
    let cursor = (input.cursor_x, input.cursor_y);
    let poll = input.tactical_mouse.poll_right_drag(
        cursor,
        system_drag_metrics_px(),
        input.selection_state.is_band_box_active(),
        resolution_scale,
    );
    if poll == RightDragPoll::CancelBandBox {
        input.selection_state.cancel_drag();
    }
}

fn right_drag_pan_request(
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
) -> (f32, f32) {
    if !match_state.input.tactical_mouse.right_pan_active() {
        return (0.0, 0.0);
    }
    let (dx, dy) = right_drag_pan_step(
        match_state.input.tactical_mouse.right_anchor,
        (match_state.input.cursor_x, match_state.input.cursor_y),
        renderer.render_width(screen) as f32,
        renderer.render_height(screen) as f32,
        match_state.match_presentation.in_game_options.scroll_rate,
    );

    (
        dx / match_state.input.zoom_level,
        dy / match_state.input.zoom_level,
    )
}

fn keyboard_scroll_distance(match_state: &MatchState) -> f32 {
    if crate::app::input::dispatch::is_shift_held(&match_state.input) {
        (KEY_SCROLL_DISTANCE * KEY_SCROLL_SHIFT_MULTIPLIER).trunc()
    } else if crate::app::input::dispatch::is_ctrl_held(&match_state.input) {
        let cells = match_state
            .sim_runtime
            .runtime()
            .map(|rt| &rt.simulation)
            .map_or(0u32, |sim| {
                u32::from(sim.fog().width().max(sim.fog().height()))
            });
        (cells << KEY_SCROLL_CTRL_CELL_SHIFT) as f32
    } else {
        KEY_SCROLL_DISTANCE
    }
}

fn scroll_input_locked(match_state: &MatchState) -> bool {
    !match_state.match_diagnostics.is_replay_playback()
        && match_state
            .sim_runtime
            .runtime()
            .is_some_and(|runtime| runtime.simulation.session().input_locked())
}

pub(crate) fn queue_keyboard_scroll(match_state: &mut MatchState, steps: ScrollSteps) {
    let owed = steps.owed();
    if owed == 0.0 || scroll_input_locked(match_state) {
        return;
    }
    let held = |arrow| {
        !match_state.match_presentation.message_list.editing()
            && match_state
                .input
                .camera_scroll_keys
                .held(&match_state.input.keys_held, arrow)
    };

    let key_distance = keyboard_scroll_distance(match_state) * owed;
    let mut movement = (0.0, 0.0);
    if held(winit::keyboard::KeyCode::ArrowLeft) {
        movement.0 -= key_distance;
    }
    if held(winit::keyboard::KeyCode::ArrowRight) {
        movement.0 += key_distance;
    }
    if held(winit::keyboard::KeyCode::ArrowUp) {
        movement.1 -= key_distance;
    }
    if held(winit::keyboard::KeyCode::ArrowDown) {
        movement.1 += key_distance;
    }
    let input = &mut match_state.input;
    if movement != (0.0, 0.0) {
        input.edge_scroll.note_scrolled();
    }
    if steps != ScrollSteps::Whole {
        movement = whole_window_pixels(&mut input.edge_scroll.key_carry, movement);
    }
    input
        .pending_camera_scroll
        .request((movement.0 / input.zoom_level, movement.1 / input.zoom_level));
}

pub(crate) fn take_scroll_steps(
    input: &mut crate::app::input::state::MatchInputState,
    admitted: bool,
    frames_running: bool,
    game_frame: bool,
) -> ScrollSteps {
    let view_held = frames_running
        && (input.follow_target.is_some() || input.pending_camera_scroll.focus_running());
    let now_us = input.edge_scroll.clock_us();
    input
        .edge_scroll
        .take_scroll_steps(now_us, admitted, view_held, game_frame)
}

pub(crate) fn scrolling(input: &crate::app::input::state::MatchInputState) -> bool {
    let clock = &input.edge_scroll;
    clock
        .last_scrolled
        .is_some_and(|at| clock.radar_timer().wrapping_sub(at) <= 1)
}

pub(crate) fn sample_mouse_scroll(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
    input_poll: bool,
    steps: ScrollSteps,
) -> Option<(f32, f32)> {
    if input_poll && !scroll_input_locked(match_state) {
        latch_right_drag(renderer, &frontend.screen, &mut match_state.input);
    }
    let movement = match steps {
        ScrollSteps::None => return None,
        ScrollSteps::Whole => {
            let now = match_state.input.edge_scroll.radar_timer();
            unit_mouse_step(
                platform,
                renderer,
                frontend,
                match_state,
                persistence,
                now,
                true,
            )
        }

        ScrollSteps::Span { .. } => steps.shares().fold((0.0, 0.0), |sum, (unit, share)| {
            let step = unit_mouse_step(
                platform,
                renderer,
                frontend,
                match_state,
                persistence,
                unit,
                false,
            );
            (sum.0 + step.0 * share, sum.1 + step.1 * share)
        }),
    };
    let input = &mut match_state.input;
    if movement != (0.0, 0.0) {
        input.edge_scroll.note_scrolled();
    }
    if steps == ScrollSteps::Whole {
        return Some(movement);
    }

    let zoom = input.zoom_level;
    let whole = whole_window_pixels(
        &mut input.edge_scroll.mouse_carry,
        (movement.0 * zoom, movement.1 * zoom),
    );
    Some((whole.0 / zoom, whole.1 / zoom))
}

fn unit_mouse_step(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
    unit: u32,
    fresh: bool,
) -> (f32, f32) {
    match match_state.input.edge_scroll.mouse_step {
        Some((sampled, step)) if sampled == unit && !fresh => step,
        _ => {
            let step =
                mouse_scroll_step(platform, renderer, frontend, match_state, persistence, unit);
            match_state.input.edge_scroll.mouse_step = Some((unit, step));
            step
        }
    }
}

pub(crate) fn poll_mouse_scroll(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
) -> (f32, f32) {
    sample_mouse_scroll(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
        true,
        ScrollSteps::Whole,
    )
    .unwrap_or_default()
}

fn mouse_scroll_step(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
    now: u32,
) -> (f32, f32) {
    if scroll_input_locked(match_state) {
        return (0.0, 0.0);
    }
    let sw = renderer.render_width(&frontend.screen) as f32;
    let sh = renderer.render_height(&frontend.screen) as f32;

    if !match_state.input.tactical_mouse.captured
        && !match_state.input.minimap_press_active()
        && !touch_owns_pointer(&match_state.input)
    {
        let scroll_rate = match_state.match_presentation.in_game_options.scroll_rate;
        let active_direction = edge_scroll_intent(
            (match_state.input.cursor_x, match_state.input.cursor_y),
            sw as i32,
            sh as i32,
        );
        let requested_direction =
            active_direction.or_else(|| match_state.input.edge_scroll.coasting_direction());
        let movement_allowed = requested_direction.is_none_or(|direction| {
            camera_scroll_direction_allowed(platform, match_state, persistence, direction, sw, sh)
        });
        let scroll_multiplier = crate::app::state::active_rules(frontend, match_state)
            .map_or(DEFAULT_SCROLL_MULTIPLIER, |rules| {
                rules.general.scroll_multiplier
            });
        let (dx, dy) = edge_scroll_step_with_context(
            &mut match_state.input.edge_scroll,
            (match_state.input.cursor_x, match_state.input.cursor_y),
            sw as i32,
            sh as i32,
            scroll_rate,
            scroll_multiplier,
            match_state.input.tactical_mouse.right_held(),
            movement_allowed,
            now,
        );

        return (
            dx / match_state.input.zoom_level,
            dy / match_state.input.zoom_level,
        );
    }
    right_drag_pan_request(renderer, &frontend.screen, match_state)
}

pub(crate) fn commit_camera_scroll(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
    mouse: (f32, f32),
) {
    let current = (match_state.input.camera_x, match_state.input.camera_y);
    let mut pending = std::mem::take(&mut match_state.input.pending_camera_scroll);
    let point = pending.commit(current, mouse, |point| {
        clamp_camera_point_for_state(
            platform,
            match_state,
            persistence,
            point,
            renderer.render_width(screen) as f32,
            renderer.render_height(screen) as f32,
        )
    });
    match_state.input.pending_camera_scroll = pending;
    match_state.input.camera_x = point.0;
    match_state.input.camera_y = point.1;
}

pub(crate) fn advance_camera_ai(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
    mouse: (f32, f32),
    frame: u32,
) {
    let (width, height) = tactical_centring_size(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        persistence,
    );
    let current = (match_state.input.camera_x, match_state.input.camera_y);
    let admission = CameraAiFrame {
        frame,

        scenario_started: match_state.match_presentation.in_game_menu
            != crate::ui::pause_menu::InGameMenuState::MissionBriefing
            && match_state
                .sim_runtime
                .runtime()
                .is_some_and(|runtime| runtime.simulation.session().started()),

        replay_blocked: false,
    };
    let mut pending = std::mem::take(&mut match_state.input.pending_camera_scroll);
    let point = pending.advance_ai(
        current,
        mouse,
        admission,
        (width as f32, height as f32),
        match_state.input.zoom_level,
        |point| {
            clamp_camera_point_for_state(
                platform,
                match_state,
                persistence,
                point,
                renderer.render_width(screen) as f32,
                renderer.render_height(screen) as f32,
            )
        },
    );
    match_state.input.pending_camera_scroll = pending;
    match_state.input.camera_x = point.0;
    match_state.input.camera_y = point.1;
}

pub(crate) fn apply_trigger_camera(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
    coord: [i32; 3],
    velocity: Option<i32>,
) {
    let (width, height) = tactical_centring_size(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        persistence,
    );
    let viewport = (width as f32, height as f32);
    let current = (match_state.input.camera_x, match_state.input.camera_y);
    if let Some(velocity) = velocity {
        if !match_state.input.pending_camera_scroll.focus_on(
            current,
            coord,
            velocity,
            viewport,
            match_state.input.zoom_level,
        ) {
            log::warn!("Trigger48 rejected invalid camera velocity {velocity}");
        }
    } else {
        let target = crate::util::lepton::absolute_leptons_to_screen(coord[0], coord[1], coord[2]);
        let point =
            tactical_camera_top_left(target, viewport.0, viewport.1, match_state.input.zoom_level);
        let render_size = (
            renderer.render_width(screen) as f32,
            renderer.render_height(screen) as f32,
        );
        set_camera_position(&mut match_state.input, point);
        clamp_camera_to_playable_area(
            platform,
            renderer,
            match_state,
            persistence,
            render_size.0,
            render_size.1,
        );
    }
}

const ZOOM_EASE: f32 = 0.35;

const ZOOM_SNAP: f32 = 0.002;

pub(crate) fn wheel_zoom(input: &mut MatchInputState, lines: f32) {
    if !lines.is_finite() || lines == 0.0 {
        return;
    }
    let target =
        (input.zoom_target * (lines / NOTCHES_PER_DOUBLING).exp2()).clamp(MIN_ZOOM, MAX_ZOOM);
    if (target - input.zoom_target).abs() < 1e-6 {
        return;
    }
    let anchor = [input.cursor_x, input.cursor_y];
    ease_zoom_around(input, anchor, target);
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn pinch_zoom(input: &mut MatchInputState, factor: f32) {
    wheel_zoom(input, factor.log2() * NOTCHES_PER_DOUBLING);
}

pub(crate) fn reset_view_distance(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
) {
    ease_zoom_to_centre(platform, renderer, screen, match_state, persistence, 1.0);
}

pub(crate) fn middle_press_resets_view_distance(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
) -> bool {
    let battlefield = tactical_viewport_px(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        persistence,
    );
    let centring = tactical_centring_size(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        persistence,
    );
    middle_press_view_reset(
        &mut match_state.input,
        battlefield,
        centring,
        persistence.options_profile.mouse_wheel_zoom,
    )
}

fn middle_press_view_reset(
    input: &mut crate::app::input::state::MatchInputState,
    battlefield: (u32, u32, u32, u32),
    (width, height): (u32, u32),
    mouse_wheel_zoom: bool,
) -> bool {
    if !mouse_wheel_zoom || !viewport_contains(battlefield, (input.cursor_x, input.cursor_y)) {
        return false;
    }
    ease_zoom_around(input, [width as f32 / 2.0, height as f32 / 2.0], 1.0);
    true
}

pub(crate) fn ease_zoom_to_centre(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
    zoom: f32,
) {
    let (width, height) = tactical_centring_size(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        persistence,
    );
    ease_zoom_around(
        &mut match_state.input,
        [width as f32 / 2.0, height as f32 / 2.0],
        zoom,
    );
}

fn ease_zoom_around(input: &mut MatchInputState, anchor: [f32; 2], zoom: f32) {
    let current = input.zoom_level;
    input.zoom_anchor_world = [
        anchor[0] / current + input.camera_x,
        anchor[1] / current + input.camera_y,
    ];
    input.zoom_anchor_screen = anchor;
    input.zoom_target = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
}

pub(crate) fn cursor_over_battlefield(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> bool {
    point_on_battlefield(
        platform,
        renderer,
        screen,
        match_state,
        persistence,
        match_state.input.cursor_position(),
    )
}

pub(crate) fn point_on_battlefield(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    persistence: &PersistenceState,
    point: (f32, f32),
) -> bool {
    viewport_contains(
        tactical_viewport_px(platform, renderer, screen, &match_state.match_presentation, persistence),
        point,
    )
}

pub(crate) fn spawn_pointer_world_point(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> Option<(f32, f32)> {
    let pointer = match_state.input.pointer_in_window()?;

    if !(platform.pointer_in_client || touch_owns_pointer(&match_state.input))
        || !cursor_over_battlefield(platform, renderer, screen, match_state, persistence)
    {
        return None;
    }
    if let Some(zoom) = renderer.tactical_zoom(screen) {
        let (width, height) = zoom.frame_size();
        if !platform.pointer_held
            && !viewport_contains((zoom.origin.0, zoom.origin.1, width, height), pointer)
        {
            return None;
        }
    }
    let (x, y) = match_state.input.cursor_position();

    if viewport_contains(
        crate::app::state::sidebar_frame(
            platform,
            persistence,
            renderer,
            screen,
            &match_state.match_presentation.sidebar_layout_spec,
        )
        .column(),
        (x, y),
    ) {
        return None;
    }

    let (px, py) = match_state.input.cursor_px();
    if crate::app::input::chrome_input::control_at(&match_state.match_presentation, px, py) {
        return None;
    }
    Some(crate::app::match_runtime::sim_tick::screen_point_to_world(
        &match_state.input,
        x,
        y,
    ))
}

fn viewport_contains((left, top, width, height): (u32, u32, u32, u32), (x, y): (f32, f32)) -> bool {
    let (x, y) = (x - left as f32, y - top as f32);
    x >= 0.0 && y >= 0.0 && x < width as f32 && y < height as f32
}

pub(crate) fn zoom_settled(input: &MatchInputState) -> bool {
    (input.zoom_level - input.zoom_target).abs() <= 1e-7
}

pub(crate) fn animate_zoom(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
) {
    let diff = match_state.input.zoom_target - match_state.input.zoom_level;
    if diff.abs() < ZOOM_SNAP {
        if (match_state.input.zoom_level - match_state.input.zoom_target).abs() > 1e-7 {
            match_state.input.zoom_level = match_state.input.zoom_target;
            let sw = renderer.render_width(screen) as f32;
            let sh = renderer.render_height(screen) as f32;
            clamp_camera_to_playable_area(platform, renderer, match_state, persistence, sw, sh);
        }
        return;
    }

    match_state.input.zoom_level += diff * ZOOM_EASE;

    let point = (
        match_state.input.zoom_anchor_world[0]
            - match_state.input.zoom_anchor_screen[0] / match_state.input.zoom_level,
        match_state.input.zoom_anchor_world[1]
            - match_state.input.zoom_anchor_screen[1] / match_state.input.zoom_level,
    );
    set_camera_position(&mut match_state.input, point);

    let sw = renderer.render_width(screen) as f32;
    let sh = renderer.render_height(screen) as f32;
    clamp_camera_to_playable_area(platform, renderer, match_state, persistence, sw, sh);
}

pub(crate) fn tactical_camera_top_left(
    world: (f32, f32),
    tactical_w: f32,
    tactical_h: f32,
    zoom: f32,
) -> (f32, f32) {
    let half = tactical_camera_half_extents(tactical_w, tactical_h, zoom);
    (world.0 - half.0, world.1 - half.1)
}

fn tactical_camera_half_extents(tactical_w: f32, tactical_h: f32, zoom: f32) -> (f32, f32) {
    (
        (tactical_w / 2.0).trunc() / zoom,
        (tactical_h / 2.0).trunc() / zoom,
    )
}

fn tactical_camera_center(
    top_left: (f32, f32),
    tactical_w: f32,
    tactical_h: f32,
    zoom: f32,
) -> (f32, f32) {
    let half = tactical_camera_half_extents(tactical_w, tactical_h, zoom);
    (top_left.0 + half.0, top_left.1 + half.1)
}

pub(crate) fn tactical_viewport_px(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    presentation: &MatchPresentationState,
    persistence: &PersistenceState,
) -> (u32, u32, u32, u32) {
    crate::app::state::sidebar_frame(
        platform,
        persistence,
        renderer,
        screen,
        &presentation.sidebar_layout_spec,
    )
    .tactical_rect()
}

pub(crate) fn tactical_view_height(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> f32 {
    tactical_viewport_px(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        persistence,
    )
    .3 as f32
        / match_state.input.zoom_level
}

pub(crate) fn tactical_viewport_size(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    presentation: &MatchPresentationState,
    persistence: &PersistenceState,
) -> (u32, u32) {
    crate::app::state::sidebar_frame(
        platform,
        persistence,
        renderer,
        screen,
        &presentation.sidebar_layout_spec,
    )
    .tactical_size()
}

pub(crate) fn tactical_centring_size(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    presentation: &MatchPresentationState,
    persistence: &PersistenceState,
) -> (u32, u32) {
    let (x, y, width, height) =
        tactical_viewport_px(platform, renderer, screen, presentation, persistence);
    (width + 2 * x, height + 2 * y)
}

pub(crate) fn tactical_origin_px(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    presentation: &MatchPresentationState,
    persistence: &PersistenceState,
) -> (i32, i32) {
    let (x, y, _, _) = tactical_viewport_px(platform, renderer, screen, presentation, persistence);
    (x as i32, y as i32)
}

pub(crate) fn battlefield_lane_camera(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> [f32; 2] {
    let (x, y) = tactical_origin_px(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        persistence,
    );
    [
        match_state.input.camera_x + x as f32,
        match_state.input.camera_y + y as f32,
    ]
}

pub(crate) fn tactical_origin_world(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> (f32, f32) {
    let (x, y, _, _) = tactical_viewport_px(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        persistence,
    );
    let zoom = match_state.input.zoom_level;
    (x as f32 / zoom, y as f32 / zoom)
}

pub(crate) fn cell_centre_world_point(rx: u16, ry: u16, z: u8) -> (f32, f32) {
    let (nw_x, nw_y) = terrain::iso_to_screen(rx, ry, z);
    (
        nw_x + terrain::TILE_WIDTH / 2.0,
        nw_y + terrain::TILE_HEIGHT / 2.0,
    )
}

pub(crate) fn selection_view_centre_leptons(coords: &[(i32, i32, i32)]) -> Option<(i32, i32, i32)> {
    let count = i32::try_from(coords.len()).ok().filter(|n| *n > 0)?;

    let sum = coords.iter().fold((0i32, 0i32, 0i32), |acc, c| {
        (
            acc.0.wrapping_add(c.0),
            acc.1.wrapping_add(c.1),
            acc.2.wrapping_add(c.2),
        )
    });

    let mean = (sum.0 / count, sum.1 / count, sum.2 / count);
    if count <= 2 {
        return Some(mean);
    }

    let mut best_distance = 0i32;
    let mut outlier = (0i32, 0i32, 0i32);
    for &coord in coords {
        let distance = crate::util::native_x87::distance_3d_leptons(
            [mean.0, mean.1, mean.2],
            [coord.0, coord.1, coord.2],
        );
        if best_distance < distance {
            best_distance = distance;
            outlier = coord;
        }
    }

    let divisor = count - 1;
    Some((
        (sum.0 - outlier.0) / divisor,
        (sum.1 - outlier.1) / divisor,
        (sum.2 - outlier.2) / divisor,
    ))
}

pub(crate) fn center_camera_on_lepton_point(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
    lepton_x: i32,
    lepton_y: i32,
    lepton_z: i32,
) {
    let world = crate::util::lepton::absolute_leptons_to_screen(lepton_x, lepton_y, lepton_z);
    let sw = renderer.render_width(screen) as f32;
    let sh = renderer.render_height(screen) as f32;
    let (tactical_w, tactical_h) = tactical_centring_size(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        persistence,
    );
    let (cx, cy) = tactical_camera_top_left(
        world,
        tactical_w as f32,
        tactical_h as f32,
        match_state.input.zoom_level,
    );
    set_camera_position(&mut match_state.input, (cx, cy));
    clamp_camera_to_playable_area(platform, renderer, match_state, persistence, sw, sh);
}

pub(crate) fn apply_home_camera(
    platform: &PlatformState,
    renderer: &mut RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
    coord: Option<[i32; 3]>,
) {
    if let Some([x, y, z]) = coord {
        center_camera_on_lepton_point(
            platform,
            renderer,
            &frontend.screen,
            match_state,
            persistence,
            x,
            y,
            z,
        );
    }
    crate::app::match_runtime::sim_tick::update_building_placement_preview(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
        crate::app::match_runtime::sim_tick::FoundationCentre::Cursor,
    );
    match_state.input.follow_target = None;

    renderer.native_z_seed.complete_redraw();
}

pub(crate) fn center_view_on_selection(
    platform: &PlatformState,
    renderer: &mut RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
) {
    let ordered = crate::app::input::dispatch::selected_stable_ids_in_order(
        match_state.sim_runtime.runtime().map(|rt| &rt.simulation),
        crate::app::state::active_rules(frontend, match_state),
        &match_state.input.selection_order,
        match_state.input.selection_order_pending,
    );
    let coords: Vec<(i32, i32, i32)> = {
        let Some(sim) = match_state.sim_runtime.runtime().map(|rt| &rt.simulation) else {
            return;
        };
        ordered
            .iter()
            .filter_map(|id| sim.entities().get(*id))
            .map(|entity| entity_lepton_coord(sim, entity))
            .collect()
    };
    let Some((cx, cy, cz)) = selection_view_centre_leptons(&coords) else {
        return;
    };
    center_camera_on_lepton_point(
        platform,
        renderer,
        &frontend.screen,
        match_state,
        persistence,
        cx,
        cy,
        cz,
    );

    renderer.native_z_seed.complete_redraw();
}

pub(crate) fn toggle_follow_target(frontend: &FrontendState, match_state: &mut MatchState) {
    let already_following = match_state.input.follow_target.is_some();
    let first_selected = crate::app::input::dispatch::selected_stable_ids_in_order(
        match_state.sim_runtime.runtime().map(|rt| &rt.simulation),
        crate::app::state::active_rules(frontend, match_state),
        &match_state.input.selection_order,
        match_state.input.selection_order_pending,
    )
    .first()
    .copied();
    match_state.input.follow_target = match first_selected {
        Some(id) if !already_following => Some(id),
        _ => None,
    };
}

pub(crate) fn update_follow_camera(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
    outputs: &[crate::sim::world::LifecycleOutput],
) {
    let Some(id) = match_state.input.follow_target else {
        return;
    };
    if outputs.contains(&crate::sim::world::LifecycleOutput::FollowReleased { stable_id: id }) {
        match_state.input.follow_target = None;
        return;
    }
    let coord = match_state
        .sim_runtime
        .runtime()
        .map(|rt| &rt.simulation)
        .and_then(|sim| {
            sim.entities()
                .get(id)
                .filter(|entity| {
                    entity.lifecycle.object_alive() && entity.seldom.selection.is_selected()
                })
                .map(|entity| entity_lepton_coord(sim, entity))
        });
    let Some((x, y, z)) = coord else {
        match_state.input.follow_target = None;
        return;
    };
    center_camera_on_lepton_point(
        platform,
        renderer,
        screen,
        match_state,
        persistence,
        x,
        y,
        z,
    );
}

fn entity_lepton_coord(
    sim: &crate::sim::world::Simulation,
    entity: &crate::sim::game_entity::GameEntity,
) -> (i32, i32, i32) {
    let coord = crate::sim::movement::ground_pose::object_location(entity, sim.resolved_terrain());
    (coord.x, coord.y, coord.z)
}

pub(crate) fn center_camera_on_cell(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
    rx: u16,
    ry: u16,
) {
    let z = match_state
        .resolved_terrain()
        .and_then(|terrain| terrain.cell(rx, ry))
        .map_or(0, |cell| cell.level);
    let world = cell_centre_world_point(rx, ry, z);
    let sw = renderer.render_width(screen) as f32;
    let sh = renderer.render_height(screen) as f32;
    let (tactical_w, tactical_h) = tactical_centring_size(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        persistence,
    );
    let (cx, cy) = tactical_camera_top_left(
        world,
        tactical_w as f32,
        tactical_h as f32,
        match_state.input.zoom_level,
    );
    set_camera_position(&mut match_state.input, (cx, cy));
    clamp_camera_to_playable_area(platform, renderer, match_state, persistence, sw, sh);
}

pub(crate) fn clamp_camera_to_playable_area(
    platform: &PlatformState,
    renderer: &RendererState,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
    sw: f32,
    sh: f32,
) {
    constrain_zoom_to_texture(renderer, &mut match_state.input, sw, sh);
    let (camera_x, camera_y) = clamp_camera_point_for_state(
        platform,
        match_state,
        persistence,
        (match_state.input.camera_x, match_state.input.camera_y),
        sw,
        sh,
    );
    match_state.input.camera_y = camera_y;
    match_state.input.camera_x = camera_x;
}

fn constrain_zoom_to_texture(
    renderer: &RendererState,
    input: &mut MatchInputState,
    sw: f32,
    sh: f32,
) {

    let minimum_zoom = minimum_view_zoom(
        [sw, sh],
        renderer.gpu.device.limits().max_texture_dimension_2d,
    );
    input.zoom_level = input.zoom_level.clamp(minimum_zoom, MAX_ZOOM);
    input.zoom_target = input.zoom_target.clamp(minimum_zoom, MAX_ZOOM);
}

fn minimum_view_zoom(extent: [f32; 2], texture_limit: u32) -> f32 {
    MIN_ZOOM.max(extent[0].max(extent[1]) / texture_limit as f32)
}

pub(crate) fn playfield_presentation_authority(
    sim_runtime: &SimHost,
) -> (Option<crate::map::playfield::PlayfieldBounds>, u64) {

    sim_runtime
        .runtime()
        .map_or((None, 0), |runtime| runtime.view().playfield_authority())
}

fn clamp_camera_point_for_state(
    platform: &PlatformState,
    match_state: &MatchState,
    persistence: &PersistenceState,
    point: (f32, f32),
    sw: f32,
    sh: f32,
) -> (f32, f32) {

    if platform.capture_presentation.map_picture {
        return point;
    }
    let (frame_w, frame_h) = (sw.max(0.0) as u32, sh.max(0.0) as u32);
    let (origin_x, origin_y, viewport_w, viewport_h) = crate::app::state::sidebar_frame_for(
        platform,
        persistence,
        &match_state.match_presentation.sidebar_layout_spec,
        frame_w,
        frame_h,
    )
    .tactical_rect();
    let viewport = (viewport_w as f32, viewport_h as f32);

    let zoom = match_state.input.zoom_level;
    let origin = (origin_x as f32 / zoom, origin_y as f32 / zoom);
    let point = (point.0 + origin.0, point.1 + origin.1);
    let to_camera = |corner: (f32, f32)| (corner.0 - origin.0, corner.1 - origin.1);
    if let Some(runtime) = match_state.sim_runtime.runtime() {

        return to_camera(
            runtime
                .view()
                .playfield_authority()
                .0
                .map_or(point, |bounds| {
                    clamp_camera_point_to_local_bounds(point, bounds, viewport, zoom)
                }),
        );
    }

    let Some(grid) = &match_state.match_presentation.terrain_grid else {
        return to_camera(point);
    };
    to_camera(clamp_camera_point_to_rect(
        point,
        (
            grid.origin_x,
            grid.origin_y,
            grid.world_width,
            grid.world_height,
        ),
        viewport,
        zoom,
    ))
}

fn clamp_camera_point_to_local_bounds(
    point: (f32, f32),
    bounds: crate::map::playfield::PlayfieldBounds,
    viewport: (f32, f32),
    zoom: f32,
) -> (f32, f32) {

    clamp_camera_point_to_rect(point, tactical_scroll_rect(bounds), viewport, zoom)
}

pub(crate) fn tactical_scroll_rect(
    bounds: crate::map::playfield::PlayfieldBounds,
) -> (f32, f32, f32, f32) {
    let bias = crate::util::lepton::absolute_leptons_to_screen(0, 0, 0);
    let left = bounds
        .off_fc
        .wrapping_mul(2)
        .wrapping_sub(bounds.base)
        .wrapping_mul(30);
    let top = bounds
        .base
        .wrapping_sub(5)
        .wrapping_add(bounds.off_100.wrapping_mul(2))
        .wrapping_mul(15);
    let width = bounds.off_104.wrapping_mul(60);
    let height = bounds.off_108.wrapping_mul(60).wrapping_add(270) / 2;
    (
        left as f32 + bias.0 + 30.0,
        top as f32 + bias.1,
        width as f32,
        height as f32,
    )
}

fn shown_world_rect(area: (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
    (area.0 - 30.0, area.1, area.2, area.3)
}

pub(crate) fn tactical_view_area(sim_runtime: &SimHost) -> Option<(f32, f32, f32, f32)> {
    let runtime = sim_runtime.runtime()?;
    let bounds = runtime.view().playfield_authority().0?;
    Some(shown_world_rect(tactical_scroll_rect(bounds)))
}

fn clamp_camera_point_to_rect(
    point: (f32, f32),
    area: (f32, f32, f32, f32),
    viewport: (f32, f32),
    zoom: f32,
) -> (f32, f32) {
    let (x_min, y_min, area_w, area_h) = shown_world_rect(area);
    let visible_w = viewport.0 / zoom;
    let visible_h = viewport.1 / zoom;
    let x_max = x_min + area_w - visible_w;
    let y_max = y_min + area_h - visible_h;

    let clamp_axis = |value: f32, low: f32, high: f32, extent: f32, visible: f32| {
        if extent <= visible {
            low + (extent - visible) / 2.0
        } else if value < low {
            low
        } else if value > high {
            high
        } else {
            value
        }
    };
    let x = clamp_axis(point.0, x_min, x_max, area_w, visible_w);
    let y = clamp_axis(point.1, y_min, y_max, area_h, visible_h);
    (x, y)
}

fn camera_scroll_direction_allowed(
    platform: &PlatformState,
    match_state: &MatchState,
    persistence: &PersistenceState,
    direction: ScrollDir,
    sw: f32,
    sh: f32,
) -> bool {
    if match_state.match_presentation.terrain_grid.is_none() {
        return true;
    }
    let (dx, dy) = OCTANT_DELTA[scroll_dir_octant(direction)];
    let candidate = (
        match_state.input.camera_x + dx / match_state.input.zoom_level,
        match_state.input.camera_y + dy / match_state.input.zoom_level,
    );
    let clamped =
        clamp_camera_point_for_state(platform, match_state, persistence, candidate, sw, sh);
    requested_scroll_survives_clamp(
        (match_state.input.camera_x, match_state.input.camera_y),
        clamped,
        direction,
    )
}

fn requested_scroll_survives_clamp(
    current: (f32, f32),
    clamped: (f32, f32),
    direction: ScrollDir,
) -> bool {
    let (dx, dy) = OCTANT_DELTA[scroll_dir_octant(direction)];
    (dx != 0.0 && clamped.0 != current.0) || (dy != 0.0 && clamped.1 != current.1)
}

pub(crate) fn right_drag_pan_cursor_state(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> Option<Option<ScrollDir>> {

    if !match_state.input.tactical_mouse.right_drag_owns_frame()
        || !match_state.input.tactical_mouse.right_pan_engaged
    {
        return None;
    }
    let sw = renderer.render_width(screen) as f32;
    let sh = renderer.render_height(screen) as f32;
    let mut mask: u8 = 0;
    for (bit, dir) in [ScrollDir::N, ScrollDir::E, ScrollDir::S, ScrollDir::W]
        .into_iter()
        .enumerate()
    {
        if !camera_scroll_direction_allowed(platform, match_state, persistence, dir, sw, sh) {
            mask |= 1 << bit;
        }
    }
    Some(blocked_mask_to_scroll_dir(mask))
}

fn blocked_mask_to_scroll_dir(mask: u8) -> Option<ScrollDir> {
    Some(match mask {
        1 => ScrollDir::N,
        3 => ScrollDir::NE,
        2 => ScrollDir::E,
        6 => ScrollDir::SE,
        4 => ScrollDir::S,
        12 => ScrollDir::SW,
        8 => ScrollDir::W,
        9 => ScrollDir::NW,
        _ => return None,
    })
}

pub(crate) fn touch_owns_pointer(input: &crate::app::input::state::MatchInputState) -> bool {
    input.cursor_from_touch || input.touch_mapper.pan_active()
}

pub(crate) fn edge_scroll_cursor_state(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> Option<(ScrollDir, bool)> {

    if touch_owns_pointer(&match_state.input) {
        return None;
    }
    let sw = renderer.render_width(screen) as f32;
    let sh = renderer.render_height(screen) as f32;
    let direction = edge_scroll_intent(
        (match_state.input.cursor_x, match_state.input.cursor_y),
        sw as i32,
        sh as i32,
    )?;
    Some((
        direction,
        !camera_scroll_direction_allowed(platform, match_state, persistence, direction, sw, sh),
    ))
}

#[cfg(all(test, tests_app_input_a_c))]
mod tests {
    use super::*;

    #[test]
    fn a_cursor_outside_a_resized_view_does_not_scroll_it() {
        assert_eq!(edge_scroll_intent((843.0, 311.0), 800, 520), None);
        assert_eq!(edge_scroll_intent((-1.0, 160.0), 800, 520), None);
        assert_eq!(edge_scroll_intent((220.0, 520.0), 800, 520), None);
        assert_eq!(edge_scroll_intent((799.0, 260.0), 800, 520), Some(ScrollDir::E));
    }

    #[test]
    fn right_drag_threshold_is_physical_pixels_at_every_resolution_zoom() {
        for scale in [1.0, 1.5, 2.0, 3.0] {

            let anchor = (211.0 / scale, 200.0 / scale);
            let mut mouse = TacticalMouseState {
                right_held: true,
                ..Default::default()
            };
            mouse.begin_right_drag(anchor);
            assert_eq!(
                mouse.poll_right_drag((219.0 / scale, 200.0 / scale), (4, 4), false, scale),
                RightDragPoll::Idle,
                "exactly eight physical pixels at {scale}x"
            );
            assert_eq!(
                mouse.poll_right_drag((220.0 / scale, 200.0 / scale), (4, 4), false, scale),
                RightDragPoll::Pan,
                "nine physical pixels at {scale}x"
            );
        }
    }

    #[test]
    fn tactical_tooltip_gate_reads_focus_rate_independently_of_pending_scroll() {
        let mut pending = PendingCameraScroll::default();
        pending.world_pixels = (21.0, 0.0);
        assert!(!pending.blocks_tactical_tooltip());
        pending.focus.rate_bits = CameraFocus::RATE_BITS[0];
        assert!(
            pending.blocks_tactical_tooltip(),
            "zero target does not bypass693060"
        );
        pending.focus.rate_bits = (-0.0_f32).to_bits();
        assert!(!pending.blocks_tactical_tooltip());
        pending.focus.rate_bits = f32::NAN.to_bits();
        assert!(
            !pending.blocks_tactical_tooltip(),
            "unordered native comparison setsC3"
        );
    }

    #[test]
    fn zoom_keeps_the_entire_view_inside_the_abuffer_texture() {
        for (extent, limit, expected) in [
            ([1280., 720.], 4096, MIN_ZOOM),
            ([3840., 2160.], 8192, MIN_ZOOM),
            ([5120., 2880.], 8192, 0.625),
            ([8192., 8192.], 8192, 1.),
            ([1280., 3840.], 4096, 0.9375),
        ] {
            let zoom = minimum_view_zoom(extent, limit);
            assert_eq!(zoom, expected);
            assert!(
                extent
                    .into_iter()
                    .all(|v| (v / zoom).ceil() <= limit as f32)
            );
            assert_eq!(1_f32.clamp(zoom, MAX_ZOOM), 1.);
        }
    }

    const WINDOW_W: f32 = 1024.0;
    const WINDOW_H: f32 = 768.0;
    const SIDEBAR_W: f32 = 168.0;
    const TACTICAL_W: f32 = WINDOW_W - SIDEBAR_W;
    const TACTICAL_H: f32 = WINDOW_H - crate::ui::sidebar::BOTTOM_STRIP_HEIGHT_PX as f32;

    fn screen_of(world: (f32, f32), camera: (f32, f32), zoom: f32) -> (f32, f32) {
        ((world.0 - camera.0) * zoom, (world.1 - camera.1) * zoom)
    }

    fn entity_world_point(rx: u16, ry: u16, z: u8) -> (f32, f32) {
        use crate::util::lepton::{CELL_CENTER_LEPTON, lepton_to_screen};
        lepton_to_screen(rx, ry, CELL_CENTER_LEPTON, CELL_CENTER_LEPTON, z)
    }

    #[test]
    fn centring_lands_a_unit_on_that_cell_at_the_tactical_centre() {

        for (rx, ry, z) in [(10_u16, 10_u16, 0_u8), (0, 0, 0), (37, 12, 3), (63, 1, 2)] {
            let unit = entity_world_point(rx, ry, z);
            let camera = tactical_camera_top_left(
                cell_centre_world_point(rx, ry, z),
                TACTICAL_W,
                TACTICAL_H,
                1.0,
            );
            let (sx, sy) = screen_of(unit, camera, 1.0);
            assert!(
                (sx - TACTICAL_W / 2.0).abs() < 1e-3,
                "cell ({rx},{ry},z={z}): sx {sx}"
            );
            assert!(
                (sy - TACTICAL_H / 2.0).abs() < 1e-3,
                "cell ({rx},{ry},z={z}): sy {sy}"
            );
        }
    }

    #[test]
    fn centring_target_is_the_tile_diamond_centre_where_a_unit_stands() {

        assert_eq!(cell_centre_world_point(10, 10, 0), (0.0, 330.0));
        assert_eq!(
            cell_centre_world_point(10, 10, 0),
            entity_world_point(10, 10, 0),
            "centring on a cell must target exactly where a unit on it is drawn"
        );

        let camera = tactical_camera_top_left(
            cell_centre_world_point(10, 10, 0),
            TACTICAL_W,
            TACTICAL_H,
            1.0,
        );

        assert_eq!(camera, (-428.0, -38.0));

        assert_ne!(camera.0, 0.0 - WINDOW_W / 2.0);
    }

    const VIEW_W: i32 = 1024;
    const VIEW_H: i32 = 768;

    const DEFAULT_SCROLL_RATE: u32 = 3;

    fn state() -> EdgeScrollState {
        EdgeScrollState::default()
    }

    #[test]
    fn nine_zone_direction_covers_all_eight_octants() {

        let left = 0;
        let right = VIEW_W - 1;
        let top = 0;
        let bottom = VIEW_H - 1;
        let mid_x = VIEW_W / 2;
        let mid_y = VIEW_H / 2;

        assert_eq!(edge_scroll_octant(mid_x, top, VIEW_W, VIEW_H), 0, "N");
        assert_eq!(edge_scroll_octant(right, top, VIEW_W, VIEW_H), 1, "NE");
        assert_eq!(edge_scroll_octant(right, mid_y, VIEW_W, VIEW_H), 2, "E");
        assert_eq!(edge_scroll_octant(right, bottom, VIEW_W, VIEW_H), 3, "SE");
        assert_eq!(edge_scroll_octant(mid_x, bottom, VIEW_W, VIEW_H), 4, "S");
        assert_eq!(edge_scroll_octant(left, bottom, VIEW_W, VIEW_H), 5, "SW");
        assert_eq!(edge_scroll_octant(left, mid_y, VIEW_W, VIEW_H), 6, "W");
        assert_eq!(edge_scroll_octant(left, top, VIEW_W, VIEW_H), 7, "NW");
    }

    #[test]
    fn item82_edge_band_is_one_pixel_and_east_is_the_outer_window_edge() {
        let mut st = state();

        assert_eq!(
            edge_scroll_step(
                &mut st,
                (10.0, 300.0),
                VIEW_W,
                VIEW_H,
                DEFAULT_SCROLL_RATE,
                0
            ),
            (0.0, 0.0)
        );

        let sidebar_x = (VIEW_W as f32) - 168.0 - 1.0;
        assert_eq!(
            edge_scroll_step(
                &mut st,
                (sidebar_x, 300.0),
                VIEW_W,
                VIEW_H,
                DEFAULT_SCROLL_RATE,
                0
            ),
            (0.0, 0.0)
        );

        let (dx, dy) = edge_scroll_step(
            &mut st,
            ((VIEW_W - 1) as f32, 300.0),
            VIEW_W,
            VIEW_H,
            DEFAULT_SCROLL_RATE,
            0,
        );
        assert!(dx > 0.0, "dx {dx}");
        assert_eq!(dy, 0.0);
    }

    #[test]
    fn scroll_rate_changes_the_peak_speed() {

        let peaks: Vec<f32> = (0..=6_u32)
            .map(|rate| {
                let mut st = state();
                let mut last = 0.0;
                for tick in 0..20_u32 {
                    let (dx, _) =
                        edge_scroll_step(&mut st, (0.0, 300.0), VIEW_W, VIEW_H, rate, tick);
                    last = -dx;
                }
                last
            })
            .collect();
        assert_eq!(peaks, vec![26.0, 22.0, 17.0, 13.0, 8.0, 4.0, 2.0]);
    }

    #[test]
    fn scroll_steps_owe_slow_passes_but_not_time_out_of_play() {
        let mut clock = EdgeScrollState::default();
        let mut take = |units: f64, admitted, view_held, game_frame| {
            let now_us = (units * SCROLL_STEP_US as f64) as u64;
            clock.take_scroll_steps(now_us, admitted, view_held, game_frame)
        };
        assert_eq!(take(100.0, true, false, false), ScrollSteps::Whole);
        assert_eq!(take(100.0, true, false, true), ScrollSteps::None);
        assert_eq!(take(102.5, true, false, false).owed(), 2.5);
        assert_eq!(
            take(112.0, true, false, false).owed(),
            8.0,
            "the speed holds past the cap"
        );
        assert_eq!(take(200.0, false, false, false), ScrollSteps::None);
        assert_eq!(
            take(201.0, true, false, false).owed(),
            1.0,
            "time in a menu is not owed"
        );
        assert_eq!(take(202.0, true, true, false), ScrollSteps::None);
        assert_eq!(take(203.0, true, true, true), ScrollSteps::Whole);
    }

    #[test]
    fn passes_inside_a_unit_share_its_step_by_time() {
        let mut clock = EdgeScrollState::default();
        clock.take_scroll_steps(0, true, false, false);
        let mut carry = (0.0, 0.0);
        let moved: Vec<f32> = (1..=144_u64)
            .map(|pass| {
                let steps = clock.take_scroll_steps(pass * 6_944, true, false, false);
                let step = steps.shares().map(|(_, share)| 13.0 * share).sum();
                whole_window_pixels(&mut carry, (step, 0.0)).0
            })
            .collect();
        assert!(moved.iter().all(|px| [5.0, 6.0].contains(px)), "{moved:?}");

        assert_eq!(moved.iter().sum::<f32>(), 812.0);
    }

    #[test]
    fn owed_steps_ramp_the_coast_like_short_passes() {
        let step = |st: &mut EdgeScrollState, stamp: u32| {
            edge_scroll_step(st, (0.0, 300.0), VIEW_W, VIEW_H, DEFAULT_SCROLL_RATE, stamp).0
        };
        let (mut short, mut slow) = (state(), state());
        let short_passes: Vec<f32> = (0..8).map(|tick| step(&mut short, tick)).collect();
        let slow_pass: Vec<f32> = ScrollSteps::Span { from: 0.0, to: 8.0 }
            .shares()
            .map(|(unit, share)| step(&mut slow, unit) * share)
            .collect();
        assert_eq!(slow_pass, short_passes);
    }

    #[test]
    fn a_held_view_scrolls_once_no_game_frame_can_run() {
        for follow in [true, false] {
            let steps = |frames_running| {
                let mut input = crate::app::input::state::MatchInputState::new(Default::default());
                if follow {
                    input.follow_target = Some(1);
                } else {
                    assert!(input.pending_camera_scroll.focus_on(
                        (100., 200.),
                        [8192, 4096, 0],
                        2,
                        (640., 480.),
                        0.8,
                    ));
                }
                take_scroll_steps(&mut input, true, frames_running, false)
            };
            assert_eq!(
                steps(true),
                ScrollSteps::None,
                "held between frames, follow={follow}"
            );
            assert_eq!(
                steps(false),
                ScrollSteps::Whole,
                "no frame to rewrite it, follow={follow}"
            );
        }
    }

    #[test]
    fn leaving_the_edge_coasts_down_instead_of_stopping_dead() {
        let mut st = state();
        for tick in 0..8_u32 {
            edge_scroll_step(
                &mut st,
                (0.0, 300.0),
                VIEW_W,
                VIEW_H,
                DEFAULT_SCROLL_RATE,
                tick,
            );
        }

        let mut coast = Vec::new();
        for tick in 8..16_u32 {
            let (dx, _) = edge_scroll_step(
                &mut st,
                (500.0, 300.0),
                VIEW_W,
                VIEW_H,
                DEFAULT_SCROLL_RATE,
                tick,
            );
            coast.push(-dx);
        }

        assert_eq!(coast, vec![13.0, 8.0, 4.0, 2.0, 0.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn coast_only_steps_once_per_radar_tick() {
        let mut st = state();

        let first = edge_scroll_step(
            &mut st,
            (0.0, 300.0),
            VIEW_W,
            VIEW_H,
            DEFAULT_SCROLL_RATE,
            7,
        );
        assert_eq!(first, (-1.0, 0.0));
        for _ in 0..4 {
            assert_eq!(
                edge_scroll_step(
                    &mut st,
                    (0.0, 300.0),
                    VIEW_W,
                    VIEW_H,
                    DEFAULT_SCROLL_RATE,
                    7
                ),
                (-2.0, 0.0)
            );
        }
        assert_eq!(
            edge_scroll_step(
                &mut st,
                (0.0, 300.0),
                VIEW_W,
                VIEW_H,
                DEFAULT_SCROLL_RATE,
                8
            ),
            (-2.0, 0.0)
        );
        assert_eq!(
            edge_scroll_step(
                &mut st,
                (0.0, 300.0),
                VIEW_W,
                VIEW_H,
                DEFAULT_SCROLL_RATE,
                9
            ),
            (-4.0, 0.0)
        );
    }

    #[test]
    fn item82_blocked_active_edge_caps_coast_and_turns_it_without_the_timer() {
        let mut st = state();
        st.coast_level = 5;
        st.octant = 3;
        st.last_coast_change = Some(2);
        assert_eq!(
            edge_scroll_step_with_context(
                &mut st,
                (0.0, 300.0),
                VIEW_W,
                VIEW_H,
                DEFAULT_SCROLL_RATE,
                DEFAULT_SCROLL_MULTIPLIER,
                false,
                false,
                7,
            ),
            (0.0, 0.0),
        );
        assert_eq!(st.coast_level, 4, "ScrollRate cap still applies");

        let west = edge_scroll_intent((0.0, 300.0), VIEW_W, VIEW_H).unwrap();
        assert_eq!(st.octant, scroll_dir_octant(west));
        assert_eq!(st.last_coast_change, Some(2));
    }

    #[test]
    fn item82_blocked_coast_still_decays() {
        let mut st = state();
        for tick in 0..5 {
            edge_scroll_step_with_context(
                &mut st,
                (0.0, 300.0),
                VIEW_W,
                VIEW_H,
                DEFAULT_SCROLL_RATE,
                DEFAULT_SCROLL_MULTIPLIER,
                false,
                true,
                tick,
            );
        }
        let before = st.coast_level;
        assert!(before > 0);
        assert_eq!(
            edge_scroll_step_with_context(
                &mut st,
                (500.0, 300.0),
                VIEW_W,
                VIEW_H,
                DEFAULT_SCROLL_RATE,
                DEFAULT_SCROLL_MULTIPLIER,
                false,
                false,
                5,
            ),
            (0.0, 0.0),
        );

        assert_eq!((before, st.coast_level), (5, 3));
    }

    #[test]
    fn item82_uncaptured_rmb_caps_edge_speed_at_thirteen() {
        let mut st = state();
        st.coast_level = 7;
        let (dx, dy) = edge_scroll_step_with_context(
            &mut st,
            ((VIEW_W - 1) as f32, 300.0),
            VIEW_W,
            VIEW_H,
            0,
            DEFAULT_SCROLL_MULTIPLIER,
            true,
            true,
            0,
        );
        assert_eq!((dx, dy), (13.0, 0.0));
    }

    #[test]
    fn item82_edge_distance_uses_loaded_scroll_multiplier() {
        let mut st = state();
        assert_eq!(
            edge_scroll_step_with_context(
                &mut st,
                ((VIEW_W - 1) as f32, 300.0),
                VIEW_W,
                VIEW_H,
                DEFAULT_SCROLL_RATE,
                0.125,
                false,
                true,
                0,
            ),
            (2.0, 0.0),
        );
    }

    #[test]
    fn item82_tactical_view_is_fixed_168_by_32_inset() {
        let size =
            |w, h, percent| crate::ui::sidebar::SidebarFrame::new(w, h, percent).tactical_size();
        assert_eq!(size(800, 600, 100), (632, 568));
        assert_eq!(size(640, 480, 100), (472, 448));
        assert_eq!(size(1920, 1080, 100), (1752, 1048));
        assert_eq!(size(1920, 1080, 200), (1584, 1016));
    }

    #[test]
    fn tactical_viewport_width_never_collapses_or_overruns_the_target() {
        let size = |w, h| crate::ui::sidebar::SidebarFrame::native(w, h).tactical_size();
        assert_eq!(size(168, 32), (1, 1));
        assert_eq!(size(100, 20), (1, 1));
    }

    #[test]
    fn bookmarks_seed_all_four_and_set_touches_one() {
        let mut marks = ViewBookmarks::default();
        marks.seed_all(37, 12);
        for slot in 0..VIEW_BOOKMARK_SLOTS {
            assert_eq!(marks.get(slot), Some((37, 12)), "slot {slot}");
        }
        marks.set(0, 10, 10);
        assert_eq!(marks.get(0), Some((10, 10)));
        for slot in 1..VIEW_BOOKMARK_SLOTS {
            assert_eq!(marks.get(slot), Some((37, 12)), "slot {slot}");
        }

        assert_eq!(marks.get(VIEW_BOOKMARK_SLOTS), None);
    }

    #[test]
    fn one_or_two_objects_centre_on_the_plain_mean() {
        assert_eq!(
            selection_view_centre_leptons(&[(1000, 2000, 0)]),
            Some((1000, 2000, 0))
        );
        assert_eq!(
            selection_view_centre_leptons(&[(1000, 2000, 0), (2000, 4000, 0)]),
            Some((1500, 3000, 0))
        );
        assert_eq!(selection_view_centre_leptons(&[]), None);
    }

    #[test]
    fn three_objects_drop_the_straggler_before_averaging() {

        let coords = [(1000, 0, 0), (2000, 0, 0), (30_000, 0, 0)];

        assert_eq!(
            selection_view_centre_leptons(&coords),
            Some((1500, 0, 0)),
            "the view must land on the pair, not between the pair and the scout"
        );
    }

    #[test]
    fn equal_truncated_distances_keep_the_earliest_object_as_the_straggler() {

        let coords = [(100, 0, 0), (200, 0, 0), (300, 0, 0)];

        assert_eq!(selection_view_centre_leptons(&coords), Some((250, 0, 0)));
    }

    #[test]
    fn the_straggler_search_runs_the_native_approximate_root() {
        use crate::util::native_x87::distance_3d_leptons;

        assert_eq!(distance_3d_leptons([0, 0, 0], [129, 0, 0]), 128);

        let coords = [(257, 0, 0), (130, 0, 0), (0, 0, 0)];
        assert_eq!(
            distance_3d_leptons([129, 0, 0], [257, 0, 0]),
            distance_3d_leptons([129, 0, 0], [0, 0, 0]),
            "the two candidates must tie under the native table"
        );
        assert_ne!(
            i64::from(128).pow(2).isqrt(),
            i64::from(129).pow(2).isqrt(),
            "an exact root would have separated them"
        );
        assert_eq!(selection_view_centre_leptons(&coords), Some((65, 0, 0)));
    }

    #[test]
    fn a_fully_stacked_selection_reproduces_the_native_off_centre_divide() {
        let coords = [(600, 900, 0), (600, 900, 0), (600, 900, 0)];
        assert_eq!(selection_view_centre_leptons(&coords), Some((900, 1350, 0)));
    }

    #[test]
    fn a_left_release_mid_pan_ends_the_pan_but_keeps_the_threshold_latch() {
        let mut mouse = TacticalMouseState {
            right_held: true,
            ..Default::default()
        };
        mouse.begin_right_drag((100.0, 100.0));
        mouse.right_threshold_crossed = true;
        mouse.right_pan_engaged = true;
        assert!(mouse.right_drag_owns_frame());

        assert!(!mouse.begin_left_press());
        assert!(!mouse.right_drag_owns_frame(), "left freezes the pan");

        assert!(mouse.end_left_press());
        assert!(!mouse.captured);
        assert!(!mouse.right_drag_owns_frame());
        assert!(
            mouse.right_threshold_crossed,
            "the threshold latch survives; the right-release cancel ladder reads it"
        );

        assert!(mouse.begin_left_press());
        assert!(mouse.captured);
        assert!(mouse.right_threshold_crossed);
    }

    #[test]
    fn the_pan_cursor_table_names_eight_directions_and_falls_back_otherwise() {

        for (mask, expected) in [
            (1u8, ScrollDir::N),
            (3, ScrollDir::NE),
            (2, ScrollDir::E),
            (6, ScrollDir::SE),
            (4, ScrollDir::S),
            (12, ScrollDir::SW),
            (8, ScrollDir::W),
            (9, ScrollDir::NW),
        ] {
            assert_eq!(
                blocked_mask_to_scroll_dir(mask),
                Some(expected),
                "mask {mask} must select {expected:?}"
            );
        }

        for mask in [0u8, 5, 10] {
            assert_eq!(blocked_mask_to_scroll_dir(mask), None, "mask {mask}");
        }

        for mask in [7u8, 11, 13, 14, 15] {
            assert_eq!(blocked_mask_to_scroll_dir(mask), None, "mask {mask}");
        }
    }

    #[test]
    fn one_capture_byte_arbitrates_both_buttons_across_all_four_orderings() {

        let mut mouse = TacticalMouseState::default();
        assert!(mouse.begin_left_press());
        assert!(mouse.captured);
        assert!(mouse.end_left_press());
        assert!(!mouse.captured);

        let mut mouse = TacticalMouseState {
            right_held: true,
            ..Default::default()
        };
        mouse.begin_right_drag((100.0, 100.0));
        assert!(!mouse.begin_left_press());
        assert!(mouse.left_held, "the live button byte is recorded anyway");
        assert!(!mouse.right_drag_owns_frame(), "left freezes the pan");
        assert_eq!(mouse.right_anchor, (100.0, 100.0), "anchor is untouched");
        assert!(mouse.end_left_press());
        assert!(!mouse.captured);

        let mut mouse = TacticalMouseState {
            right_held: true,
            ..Default::default()
        };
        mouse.begin_right_drag((100.0, 100.0));
        assert!(!mouse.begin_left_press());
        mouse.right_held = false;
        mouse.release();
        assert!(!mouse.end_left_press());

        let mut mouse = TacticalMouseState::default();
        assert!(mouse.begin_left_press());
        mouse.right_held = true;
        if mouse.press_may_arm() {
            mouse.begin_right_drag((250.0, 250.0));
        }
        assert_eq!(
            mouse.right_anchor,
            (0.0, 0.0),
            "the swallowed right press left the anchor alone"
        );
        assert!(mouse.end_left_press());
        assert!(mouse.press_may_arm(), "the byte is free again");
    }
}

#[cfg(all(test, tests_app_input_a_c))]
#[path = "fast_scroll_tests.rs"]
mod fast_scroll_tests;

#[cfg(all(test, tests_app_input_a_c))]
#[path = "camera_bounds_tests.rs"]
mod camera_bounds_tests;

#[cfg(test)]
#[test]
fn wheel_zoom_is_continuous_anchored_on_the_cursor_and_clamped_at_the_ends() {
    use crate::app::input::state::MatchInputState;
    let mut input = MatchInputState::new(Default::default());
    (input.camera_x, input.camera_y) = (300.0, 200.0);
    (input.cursor_x, input.cursor_y) = (640.0, 100.0);

    wheel_zoom(&mut input, 4.0);
    assert!((input.zoom_target - 2.0).abs() < 1e-6);
    assert_eq!(input.zoom_level, 1.0, "the ease is animate_zoom's");
    assert_eq!(input.zoom_anchor_screen, [640.0, 100.0]);
    assert_eq!(input.zoom_anchor_world, [940.0, 300.0]);
    input.zoom_target = 1.0;
    wheel_zoom(&mut input, -0.5);
    assert!((input.zoom_target - 0.125_f32.exp2().recip()).abs() < 1e-6);

    wheel_zoom(&mut input, -100.0);
    assert_eq!(input.zoom_target, MIN_ZOOM);
    wheel_zoom(&mut input, 100.0);
    assert_eq!(input.zoom_target, MAX_ZOOM);
}

#[test]
fn cell_centre_shifts_half_a_tile_on_both_axes_from_the_tile_corner() {
    for (rx, ry, z) in [(0_u16, 0_u16, 0_u8), (5, 9, 2), (63, 1, 0)] {
        let (nw_x, nw_y) = terrain::iso_to_screen(rx, ry, z);
        let (cx, cy) = cell_centre_world_point(rx, ry, z);
        assert_eq!(cx - nw_x, terrain::TILE_WIDTH / 2.0);
        assert_eq!(cy - nw_y, terrain::TILE_HEIGHT / 2.0);
    }
}

#[cfg(test)]
#[test]
fn a_middle_press_resets_the_view_distance_only_with_wheel_zoom_over_the_battlefield() {
    use crate::app::input::state::MatchInputState;
    let viewport = (1000, 700);
    let huge = 1.0 / 1.5;
    let zoomed_out = |cursor: (f32, f32)| {
        let mut input = MatchInputState::new(Default::default());
        (input.zoom_level, input.zoom_target) = (huge, huge);
        (input.camera_x, input.camera_y) = (300.0, 200.0);
        (input.cursor_x, input.cursor_y) = cursor;
        input
    };

    let mut input = zoomed_out((999.0, 699.0));
    let battlefield = (0, 0, viewport.0, viewport.1);
    assert!(middle_press_view_reset(
        &mut input,
        battlefield,
        viewport,
        true
    ));
    assert_eq!(input.zoom_target, 1.0);
    assert_eq!(input.zoom_level, huge, "the ease is animate_zoom's");
    assert_eq!(input.zoom_anchor_screen, [500.0, 350.0]);
    assert_eq!(
        input.zoom_anchor_world,
        [500.0 / huge + 300.0, 350.0 / huge + 200.0]
    );

    let mut input = zoomed_out((500.0, 350.0));
    assert!(!middle_press_view_reset(
        &mut input,
        battlefield,
        viewport,
        false
    ));
    assert_eq!(input.zoom_target, huge);
    let mut input = zoomed_out((1000.0, 350.0));
    assert!(!middle_press_view_reset(
        &mut input,
        battlefield,
        viewport,
        true
    ));
    assert_eq!(input.zoom_target, huge);
}

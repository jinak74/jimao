#![cfg_attr(
    target_os = "linux",
    expect(dead_code, reason = "only the Windows input path calls it")
)]

use crate::util::time::{Duration, Instant};

use winit::dpi::PhysicalPosition;
use winit::event::{DeviceId, ElementState, MouseButton, Touch, TouchPhase, WindowEvent};

const LONG_PRESS: Duration = Duration::from_millis(400);

const DRAG_THRESHOLD_LOGICAL_PX: f64 = 15.0;

const DUPLICATE_CONTACT_PX: f64 = 2.0;

const MAX_FINGERS: usize = 2;

const MAX_SYNTHETICS: usize = 3;

pub(crate) type TouchSynthetics = [Option<WindowEvent>; MAX_SYNTHETICS];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TouchSurface {
    #[default]
    Battlefield,
    Button { secondary: bool },
    Minimap,
}

impl TouchSurface {
    fn is_button(self) -> bool {
        matches!(self, Self::Button { .. })
    }
}

#[derive(Debug, Default)]
pub(crate) struct TouchOutput {

    pub events: TouchSynthetics,

    pub pan: Option<(f32, f32)>,

    pub pinch: Option<f32>,

    pub cancel_drag: bool,

    pub control_click: Option<TouchSurface>,

    #[cfg_attr(
        not(any(
            target_os = "android",
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
        )),
        expect(dead_code, reason = "only the touch HUD reads it")
    )]
    pub held: bool,

    #[cfg_attr(
        not(any(
            target_os = "android",
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
        )),
        expect(dead_code, reason = "only the touch HUD reads it")
    )]
    pub tapped: bool,
}

impl TouchOutput {
    fn events(events: TouchSynthetics) -> Self {
        Self {
            events,
            ..Self::default()
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Finger {
    id: u64,
    pos: PhysicalPosition<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Gesture {

    Pending,

    Drag,

    Pan {
        last: PhysicalPosition<f64>,
        span: f64,
    },

    Held,

    Done,
}

#[derive(Debug)]
pub(crate) struct TouchMouseMapper {

    fingers: [Option<Finger>; MAX_FINGERS],
    gesture: Gesture,

    origin: PhysicalPosition<f64>,
    started: Option<Instant>,

    surface: TouchSurface,

    hud: bool,

    held_at_release: bool,
}

impl TouchMouseMapper {
    pub(crate) const fn new() -> Self {
        Self {
            fingers: [None, None],
            gesture: Gesture::Pending,
            origin: PhysicalPosition::new(0.0, 0.0),
            started: None,
            surface: TouchSurface::Battlefield,
            hud: false,
            held_at_release: false,
        }
    }

    #[cfg_attr(
        not(any(
            target_os = "android",
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
        )),
        expect(dead_code, reason = "only the touch HUD sets it")
    )]
    pub(crate) fn set_touch_hud(&mut self, hud: bool) {
        self.hud = hud;
    }

    #[cfg_attr(
        not(any(
            target_os = "android",
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
        )),
        expect(dead_code, reason = "only the touch HUD sets it")
    )]
    pub(crate) fn begin_held_box(&mut self, device_id: DeviceId) -> TouchSynthetics {
        if self.gesture != Gesture::Held {
            return none();
        }
        self.gesture = Gesture::Drag;
        [
            Some(Self::cursor_at(device_id, self.origin)),
            Some(WindowEvent::MouseInput {
                device_id,
                state: ElementState::Pressed,
                button: MouseButton::Left,
            }),
            None,
        ]
    }

    #[cfg_attr(
        not(any(
            target_os = "android",
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
        )),
        expect(dead_code, reason = "only the touch HUD sets it")
    )]
    pub(crate) fn poll_held(&mut self, now: Instant) -> Option<PhysicalPosition<f64>> {
        let due = self.hud
            && self.surface == TouchSurface::Battlefield
            && self.gesture == Gesture::Pending
            && self.tracked() == 1
            && self
                .started
                .is_some_and(|start| now.duration_since(start) >= LONG_PRESS);
        due.then(|| {
            self.gesture = Gesture::Held;
            self.origin
        })
    }

    #[cfg_attr(
        not(any(
            target_os = "android",
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
        )),
        expect(dead_code, reason = "only the touch HUD sets it")
    )]
    pub(crate) fn end_held(&mut self) {
        if self.gesture == Gesture::Held {
            self.gesture = Gesture::Done;
        }
    }

    pub(crate) fn reset(&mut self) {
        self.held_at_release = false;
        self.fingers = [None; MAX_FINGERS];
        self.gesture = Gesture::Pending;
        self.origin = PhysicalPosition::new(0.0, 0.0);
        self.started = None;
        self.surface = TouchSurface::Battlefield;
    }

    pub(crate) fn pan_active(&self) -> bool {
        matches!(self.gesture, Gesture::Pan { .. })
    }

    pub(crate) fn interrupt_for_pointer(&mut self) -> bool {
        if self.tracked() == 0 {
            return false;
        }
        let dragging = self.gesture == Gesture::Drag;
        self.reset();
        dragging
    }

    pub(crate) fn translate_on(
        &mut self,
        touch: &Touch,
        now: Instant,
        in_game: bool,
        scale: f64,
        surface: TouchSurface,
    ) -> TouchOutput {
        match touch.phase {
            TouchPhase::Started => self.on_finger_down(touch, now, in_game, surface),
            TouchPhase::Moved => {
                self.finger_moved(touch);
                self.on_finger_move(touch, now, scale)
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                let cancel_drag = touch.phase == TouchPhase::Cancelled
                    && self.gesture == Gesture::Drag
                    && self.tracks_contact(touch.id);
                let mut events = self.on_finger_up(touch, now, scale);
                if cancel_drag {
                    events = none();
                }
                self.finger_remove(touch.id);
                let held = std::mem::take(&mut self.held_at_release);
                let tapped = self.hud
                    && matches!(
                        events[2],
                        Some(WindowEvent::MouseInput {
                            button: MouseButton::Left,
                            state: ElementState::Released,
                            ..
                        })
                    );
                let control_click = (self.surface != TouchSurface::Battlefield && events[2].is_some())
                    .then_some(self.surface);
                TouchOutput {
                    held,
                    tapped,
                    cancel_drag,
                    control_click,
                    ..TouchOutput::events(events)
                }
            }
        }
    }

    fn tracked(&self) -> usize {
        self.fingers.iter().flatten().count()
    }

    pub(crate) fn tracks_contact(&self, id: u64) -> bool {
        self.fingers.iter().flatten().any(|finger| finger.id == id)
    }

    fn finger_moved(&mut self, touch: &Touch) {
        for slot in &mut self.fingers {
            if let Some(finger) = slot
                && finger.id == touch.id
            {
                finger.pos = touch.location;
            }
        }
    }

    fn finger_remove(&mut self, id: u64) {
        let mut dense = [None; MAX_FINGERS];
        for (slot, finger) in self
            .fingers
            .iter()
            .flatten()
            .filter(|finger| finger.id != id)
            .enumerate()
        {
            dense[slot] = Some(*finger);
        }
        self.fingers = dense;
    }

    fn centroid(&self) -> PhysicalPosition<f64> {
        let mut sum = (0.0, 0.0);
        for finger in self.fingers.iter().flatten() {
            sum.0 += finger.pos.x;
            sum.1 += finger.pos.y;
        }
        let count = self.tracked().max(1) as f64;
        PhysicalPosition::new(sum.0 / count, sum.1 / count)
    }

    fn finger_span(&self) -> f64 {
        let mut pair = self.fingers.iter().flatten();
        match (pair.next(), pair.next()) {
            (Some(a), Some(b)) => distance(a.pos, b.pos),
            _ => 0.0,
        }
    }

    fn on_finger_down(
        &mut self,
        touch: &Touch,
        now: Instant,
        in_game: bool,
        surface: TouchSurface,
    ) -> TouchOutput {
        let tracked_before = self.tracked();

        if self.tracks_contact(touch.id)
            || self
            .fingers
            .iter()
            .flatten()
            .any(|finger| distance(finger.pos, touch.location) <= DUPLICATE_CONTACT_PX)
        {
            return TouchOutput::default();
        }

        if tracked_before >= MAX_FINGERS
            || (tracked_before == 1
                && (!in_game
                    || self.surface != TouchSurface::Battlefield
                    || surface != TouchSurface::Battlefield))
        {
            return TouchOutput::default();
        }
        let Some(slot) = self.fingers.iter().position(Option::is_none) else {
            return TouchOutput::default();
        };
        self.fingers[slot] = Some(Finger {
            id: touch.id,
            pos: touch.location,
        });
        if tracked_before == 0 {

            self.gesture = Gesture::Pending;
            self.origin = touch.location;
            self.started = Some(now);
            self.surface = surface;
            TouchOutput::events([Some(Self::cursor_moved(touch)), None, None])
        } else {
            let cancel_drag = self.gesture == Gesture::Drag;
            let centroid = self.centroid();
            self.gesture = Gesture::Pan {
                last: centroid,
                span: self.finger_span(),
            };
            TouchOutput {
                events: [Some(Self::cursor_at(touch.device_id, centroid)), None, None],
                cancel_drag,
                ..TouchOutput::default()
            }
        }
    }

    fn on_finger_move(&mut self, touch: &Touch, now: Instant, scale: f64) -> TouchOutput {
        if !self.tracks_contact(touch.id) {
            return TouchOutput::default();
        }
        match self.gesture {
            Gesture::Done | Gesture::Held => TouchOutput::default(),
            Gesture::Pending => {
                let threshold = drag_threshold(scale);
                let moved = distance(touch.location, self.origin) > threshold;
                if self.surface.is_button() {
                    if moved {
                        self.gesture = Gesture::Done;
                    }
                    return TouchOutput::default();
                }
                let held = self
                    .started
                    .is_some_and(|start| now.duration_since(start) >= LONG_PRESS);
                if held && !moved && self.hud && self.surface == TouchSurface::Battlefield {

                    self.gesture = Gesture::Held;
                    return TouchOutput {
                        events: [
                            Some(Self::cursor_at(touch.device_id, self.origin)),
                            None,
                            None,
                        ],
                        held: true,
                        ..TouchOutput::default()
                    };
                }
                if moved {

                    self.gesture = Gesture::Drag;
                    TouchOutput::events([
                        Some(Self::cursor_at(touch.device_id, self.origin)),
                        Some(Self::mouse_input(
                            touch,
                            ElementState::Pressed,
                            MouseButton::Left,
                        )),
                        Some(Self::cursor_moved(touch)),
                    ])
                } else {

                    TouchOutput::events([Some(Self::cursor_moved(touch)), None, None])
                }
            }

            Gesture::Drag => TouchOutput::events([Some(Self::cursor_moved(touch)), None, None]),

            Gesture::Pan { last, span } => {
                let centroid = self.centroid();
                let (span, pinch) = zoom::pinch_step(span, self.finger_span(), scale);
                self.gesture = Gesture::Pan {
                    last: centroid,
                    span,
                };
                TouchOutput {
                    events: [Some(Self::cursor_at(touch.device_id, centroid)), None, None],
                    pan: Some(((last.x - centroid.x) as f32, (last.y - centroid.y) as f32)),
                    pinch,
                    ..TouchOutput::default()
                }
            }
        }
    }

    fn on_finger_up(&mut self, touch: &Touch, now: Instant, scale: f64) -> TouchSynthetics {
        if !self.tracks_contact(touch.id) {
            return none();
        }
        match self.gesture {
            Gesture::Done => none(),
            Gesture::Held => {
                self.gesture = Gesture::Done;
                none()
            }
            Gesture::Pending => {

                let start = self.pending_started(now);
                self.gesture = Gesture::Done;
                self.started = None;

                if touch.phase != TouchPhase::Ended {
                    return none();
                }
                let threshold = drag_threshold(scale);
                let held = now.duration_since(start) >= LONG_PRESS;
                let still = distance(touch.location, self.origin) <= threshold;
                if let TouchSurface::Button { secondary } = self.surface {
                    if !still || (held && !secondary) {
                        return none();
                    }
                }
                if held && still && self.hud && self.surface == TouchSurface::Battlefield {

                    self.held_at_release = true;
                    return [
                        Some(Self::cursor_at(touch.device_id, self.origin)),
                        None,
                        None,
                    ];
                }
                let button = if held && still {

                    MouseButton::Right
                } else {

                    MouseButton::Left
                };
                let point = if self.surface.is_button() {
                    self.origin
                } else {
                    touch.location
                };
                Self::click_at(touch, point, button)
            }
            Gesture::Drag => {
                self.gesture = Gesture::Done;
                [
                    Some(Self::cursor_at(touch.device_id, touch.location)),
                    Some(Self::mouse_input(
                        touch,
                        ElementState::Released,
                        MouseButton::Left,
                    )),
                    None,
                ]
            }
            Gesture::Pan { .. } => {
                self.gesture = Gesture::Done;
                none()
            }
        }
    }

    fn pending_started(&self, now: Instant) -> Instant {
        self.started.unwrap_or(now)
    }

    fn cursor_at(device_id: DeviceId, position: PhysicalPosition<f64>) -> WindowEvent {
        WindowEvent::CursorMoved {
            device_id,
            position,
        }
    }

    fn cursor_moved(touch: &Touch) -> WindowEvent {
        Self::cursor_at(touch.device_id, touch.location)
    }

    fn mouse_input(touch: &Touch, state: ElementState, button: MouseButton) -> WindowEvent {
        WindowEvent::MouseInput {
            device_id: touch.device_id,
            state,
            button,
        }
    }

    fn click_at(
        touch: &Touch,
        position: PhysicalPosition<f64>,
        button: MouseButton,
    ) -> TouchSynthetics {
        [
            Some(Self::cursor_at(touch.device_id, position)),
            Some(Self::mouse_input(touch, ElementState::Pressed, button)),
            Some(Self::mouse_input(touch, ElementState::Released, button)),
        ]
    }
}

fn none() -> TouchSynthetics {
    Default::default()
}

fn drag_threshold(scale: f64) -> f64 {
    DRAG_THRESHOLD_LOGICAL_PX * scale.max(1.0)
}

fn distance(a: PhysicalPosition<f64>, b: PhysicalPosition<f64>) -> f64 {
    (a.x - b.x).hypot(a.y - b.y)
}

mod zoom;

#[cfg(all(test, tests_app_input_d_z))]
mod tests {
    use super::*;
    use winit::event::Force;

    impl TouchMouseMapper {
        fn translate(
            &mut self,
            touch: &Touch,
            now: Instant,
            in_game: bool,
            scale: f64,
        ) -> TouchOutput {
            self.translate_on(touch, now, in_game, scale, TouchSurface::Battlefield)
        }
    }

    fn touch(id: u64, phase: TouchPhase, x: f64, y: f64) -> Touch {
        Touch {
            device_id: DeviceId::dummy(),
            phase,
            location: PhysicalPosition::new(x, y),
            force: Some(Force::Calibrated {
                force: 1.0,
                max_possible_force: 1.0,
                altitude_angle: None,
            }),
            id,
        }
    }

    fn names(output: TouchOutput) -> Vec<String> {
        output
            .events
            .into_iter()
            .flatten()
            .map(|event| match event {
                WindowEvent::CursorMoved { .. } => "move".to_owned(),
                WindowEvent::MouseInput { state, button, .. } => format!(
                    "{:?} {}",
                    state,
                    match button {
                        MouseButton::Left => "Left",
                        MouseButton::Right => "Right",
                        _ => "Other",
                    }
                ),
                _ => "other".to_owned(),
            })
            .collect()
    }

    const STEP: f64 = DRAG_THRESHOLD_LOGICAL_PX + 1.0;

    #[test]
    fn a_quick_tap_clicks_the_left_button() {
        let mut mapper = TouchMouseMapper::new();
        let now = Instant::now();
        let _ = mapper.translate(&touch(1, TouchPhase::Started, 40.0, 60.0), now, true, 1.0);
        assert!(!mapper.pan_active());

        let click = names(mapper.translate(
            &touch(1, TouchPhase::Ended, 42.0, 60.0),
            now + Duration::from_millis(80),
            true,
            1.0,
        ));

        assert_eq!(
            click,
            vec![
                "move".to_owned(),
                "Pressed Left".to_owned(),
                "Released Left".to_owned()
            ]
        );
    }

    #[test]
    fn a_single_finger_drag_selects_from_the_touch_origin() {
        let mut mapper = TouchMouseMapper::new();
        let now = Instant::now();
        let _ = names(mapper.translate(&touch(1, TouchPhase::Started, 40.0, 60.0), now, true, 1.0));

        let upgrade = names(mapper.translate(
            &touch(1, TouchPhase::Moved, 40.0 + STEP, 60.0),
            now,
            true,
            1.0,
        ));
        let follow = names(mapper.translate(
            &touch(1, TouchPhase::Moved, 40.0 + STEP + 30.0, 60.0),
            now,
            true,
            1.0,
        ));
        let lift = names(mapper.translate(
            &touch(1, TouchPhase::Ended, 40.0 + STEP + 30.0, 60.0),
            now + Duration::from_millis(200),
            true,
            1.0,
        ));

        assert_eq!(upgrade, ["move", "Pressed Left", "move"]);
        assert_eq!(follow, vec!["move".to_owned()]);
        assert_eq!(lift, vec!["move".to_owned(), "Released Left".to_owned()]);
    }

    #[test]
    fn a_ui_drag_uses_the_same_select_gesture() {
        let mut mapper = TouchMouseMapper::new();
        let now = Instant::now();
        let _ =
            names(mapper.translate(&touch(1, TouchPhase::Started, 300.0, 400.0), now, true, 1.0));

        let upgrade = names(mapper.translate(
            &touch(1, TouchPhase::Moved, 300.0 + STEP, 400.0),
            now,
            true,
            1.0,
        ));

        assert_eq!(upgrade, ["move", "Pressed Left", "move"]);
    }

    #[test]
    fn the_drag_threshold_scales_with_display_density() {
        let mut mapper = TouchMouseMapper::new();
        let now = Instant::now();
        let _ = names(mapper.translate(&touch(1, TouchPhase::Started, 0.0, 0.0), now, true, 2.0));

        let below =
            names(mapper.translate(&touch(1, TouchPhase::Moved, 25.0, 0.0), now, true, 2.0));
        let above =
            names(mapper.translate(&touch(1, TouchPhase::Moved, 31.0, 0.0), now, true, 2.0));

        assert_eq!(below, vec!["move".to_owned()]);
        assert_eq!(above, ["move", "Pressed Left", "move"]);
    }

    #[test]
    fn menu_touches_keep_the_plain_click_gestures() {
        let mut mapper = TouchMouseMapper::new();
        let now = Instant::now();
        let _ = names(mapper.translate(
            &touch(1, TouchPhase::Started, 100.0, 100.0),
            now,
            false,
            1.0,
        ));

        let second = names(mapper.translate(
            &touch(2, TouchPhase::Started, 200.0, 200.0),
            now,
            false,
            1.0,
        ));

        let drag = names(mapper.translate(
            &touch(1, TouchPhase::Moved, 100.0 + STEP, 100.0),
            now,
            false,
            1.0,
        ));

        assert!(second.is_empty());
        assert_eq!(drag, ["move", "Pressed Left", "move"]);
    }

    #[test]
    fn a_long_still_touch_waits_for_release_to_fire_the_right_button() {
        let mut mapper = TouchMouseMapper::new();
        let now = Instant::now();
        let _ = names(mapper.translate(&touch(1, TouchPhase::Started, 40.0, 60.0), now, true, 1.0));

        let fired = names(mapper.translate(
            &touch(1, TouchPhase::Moved, 42.0, 60.0),
            now + LONG_PRESS + Duration::from_millis(1),
            true,
            1.0,
        ));
        let released = names(mapper.translate(
            &touch(1, TouchPhase::Ended, 42.0, 60.0),
            now + LONG_PRESS + Duration::from_millis(40),
            true,
            1.0,
        ));

        assert_eq!(fired, vec!["move".to_owned()]);
        assert_eq!(
            released,
            vec![
                "move".to_owned(),
                "Pressed Right".to_owned(),
                "Released Right".to_owned()
            ]
        );
    }

    #[test]
    fn a_long_press_without_any_move_fires_on_release() {

        let mut mapper = TouchMouseMapper::new();
        let now = Instant::now();
        let _ = names(mapper.translate(&touch(1, TouchPhase::Started, 40.0, 60.0), now, true, 1.0));

        let fired = names(mapper.translate(
            &touch(1, TouchPhase::Ended, 40.0, 60.0),
            now + LONG_PRESS + Duration::from_millis(50),
            true,
            1.0,
        ));

        assert_eq!(
            fired,
            vec![
                "move".to_owned(),
                "Pressed Right".to_owned(),
                "Released Right".to_owned()
            ]
        );
    }

    #[test]
    fn a_cancelled_pending_touch_clicks_nothing() {
        let mut mapper = TouchMouseMapper::new();
        let now = Instant::now();
        let _ = names(mapper.translate(&touch(1, TouchPhase::Started, 40.0, 60.0), now, true, 1.0));

        let cancelled = names(mapper.translate(
            &touch(1, TouchPhase::Cancelled, 42.0, 60.0),
            now + Duration::from_millis(80),
            true,
            1.0,
        ));

        assert!(cancelled.is_empty());
    }

    #[test]
    fn two_fingers_pan_the_camera_grab_style() {
        let mut mapper = TouchMouseMapper::new();
        let now = Instant::now();
        let _ =
            names(mapper.translate(&touch(1, TouchPhase::Started, 100.0, 100.0), now, true, 1.0));

        let takeover =
            mapper.translate(&touch(2, TouchPhase::Started, 200.0, 200.0), now, true, 1.0);
        assert!(takeover.pan.is_none());
        assert!(mapper.pan_active());
        assert_eq!(names(takeover), vec!["move".to_owned()]);

        let pan = mapper.translate(&touch(2, TouchPhase::Moved, 220.0, 220.0), now, true, 1.0);
        let (dx, dy) = pan.pan.expect("pan displacement");
        assert_eq!(names(pan), vec!["move".to_owned()]);
        assert_eq!((dx, dy), (-10.0, -10.0));

        let lift = mapper.translate(
            &touch(2, TouchPhase::Ended, 220.0, 220.0),
            now + Duration::from_millis(40),
            true,
            1.0,
        );
        assert!(!mapper.pan_active());
        assert!(names(lift).is_empty());
    }

    #[test]
    fn a_second_finger_cancels_selection_instead_of_submitting_it() {
        let mut mapper = TouchMouseMapper::new();
        let now = Instant::now();
        let _ =
            names(mapper.translate(&touch(1, TouchPhase::Started, 100.0, 100.0), now, true, 1.0));
        let _ = names(mapper.translate(
            &touch(1, TouchPhase::Moved, 100.0 + STEP, 100.0),
            now,
            true,
            1.0,
        ));

        let takeover =
            mapper.translate(&touch(2, TouchPhase::Started, 300.0, 100.0), now, true, 1.0);

        assert!(takeover.cancel_drag);
        assert_eq!(names(takeover), vec!["move".to_owned()]);
    }

    #[test]
    fn a_late_drag_still_starts_box_selection_after_small_hold_motion() {
        let mut mapper = TouchMouseMapper::new();
        let now = Instant::now();
        mapper.translate(&touch(1, TouchPhase::Started, 100.0, 100.0), now, true, 1.0);
        let held = now + LONG_PRESS + Duration::from_millis(10);
        let movement = mapper.translate(&touch(1, TouchPhase::Moved, 102.0, 100.0), held, true, 1.0);
        assert_eq!(names(movement), ["move"]);
        let drag = mapper.translate(&touch(1, TouchPhase::Moved, 120.0, 100.0), held, true, 1.0);
        assert_eq!(names(drag), ["move", "Pressed Left", "move"]);
        let cancelled = mapper.translate(&touch(1, TouchPhase::Cancelled, 120.0, 100.0), held, true, 1.0);
        assert!(cancelled.cancel_drag);
        assert!(names(cancelled).is_empty());
    }

    #[test]
    fn a_real_pointer_can_take_over_without_releasing_a_touch_selection() {
        let mut mapper = TouchMouseMapper::new();
        let now = Instant::now();
        mapper.translate(&touch(1, TouchPhase::Started, 100.0, 100.0), now, true, 1.0);
        mapper.translate(&touch(1, TouchPhase::Moved, 140.0, 100.0), now, true, 1.0);

        assert!(mapper.interrupt_for_pointer());
        assert!(!mapper.interrupt_for_pointer());
        let old_release = mapper.translate(
            &touch(1, TouchPhase::Ended, 140.0, 100.0),
            now,
            true,
            1.0,
        );
        assert!(names(old_release).is_empty());
    }

    #[test]
    fn hud_contact_never_starts_a_pan_or_selection() {
        let mut mapper = TouchMouseMapper::new();
        let now = Instant::now();
        let surface = TouchSurface::Button { secondary: false };
        mapper.translate_on(
            &touch(1, TouchPhase::Started, 100.0, 100.0), now, true, 1.0, surface,
        );
        assert!(names(mapper.translate(
            &touch(2, TouchPhase::Started, 300.0, 100.0), now, true, 1.0,
        )).is_empty());
        let moved = mapper.translate(&touch(1, TouchPhase::Moved, 140.0, 100.0), now, true, 1.0);
        assert!(moved.pan.is_none());
        assert!(names(moved).is_empty());
        assert!(names(mapper.translate(
            &touch(1, TouchPhase::Ended, 140.0, 100.0), now, true, 1.0,
        )).is_empty());
    }

    #[test]
    fn holding_a_hud_button_only_clicks_supported_secondary_actions() {
        for secondary in [false, true] {
            let mut mapper = TouchMouseMapper::new();
            let now = Instant::now();
            let surface = TouchSurface::Button { secondary };
            mapper.translate_on(
                &touch(1, TouchPhase::Started, 100.0, 100.0), now, true, 1.0, surface,
            );
            let held = now + LONG_PRESS + Duration::from_millis(10);
            let release = mapper.translate(&touch(1, TouchPhase::Ended, 104.0, 100.0), held, true, 1.0);
            assert_eq!(release.control_click, secondary.then_some(surface));
            if secondary {
                assert!(matches!(&release.events[0], Some(WindowEvent::CursorMoved { position, .. }) if position.x == 100.0));
                assert_eq!(names(release), ["move", "Pressed Right", "Released Right"]);
            } else {
                assert!(names(release).is_empty());
            }
        }
    }

    #[test]
    fn shared_battlefield_contacts_report_a_pinch_without_an_external_overlay() {
        let mut mapper = TouchMouseMapper::new();
        let now = Instant::now();
        mapper.translate(&touch(1, TouchPhase::Started, 100.0, 100.0), now, true, 1.0);
        let control = TouchSurface::Button { secondary: false };
        let rejected = mapper.translate_on(
            &touch(3, TouchPhase::Started, 300.0, 100.0), now, true, 1.0, control,
        );
        assert!(names(rejected).is_empty());
        assert!(!mapper.pan_active());
        mapper.translate(&touch(2, TouchPhase::Started, 200.0, 100.0), now, true, 1.0);
        let moved = mapper.translate(&touch(2, TouchPhase::Moved, 220.0, 100.0), now, true, 1.0);
        assert_eq!(moved.pinch, Some(1.2));
        assert_eq!(moved.pan, Some((-10.0, 0.0)));
    }

    #[test]
    fn lifting_a_pan_finger_never_clicks() {
        let mut mapper = TouchMouseMapper::new();
        let now = Instant::now();
        let _ =
            names(mapper.translate(&touch(1, TouchPhase::Started, 100.0, 100.0), now, true, 1.0));
        let _ =
            names(mapper.translate(&touch(2, TouchPhase::Started, 200.0, 200.0), now, true, 1.0));
        let _ = names(mapper.translate(&touch(2, TouchPhase::Moved, 260.0, 260.0), now, true, 1.0));

        let _ = names(mapper.translate(
            &touch(2, TouchPhase::Ended, 260.0, 260.0),
            now + Duration::from_millis(40),
            true,
            1.0,
        ));
        let remaining_move = mapper.translate(
            &touch(1, TouchPhase::Moved, 140.0, 100.0),
            now + Duration::from_millis(70),
            true,
            1.0,
        );
        assert!(names(remaining_move).is_empty());
        let last_lift = names(mapper.translate(
            &touch(1, TouchPhase::Ended, 100.0, 100.0),
            now + Duration::from_millis(90),
            true,
            1.0,
        ));

        assert!(last_lift.is_empty());
    }

    #[test]
    fn a_third_finger_is_ignored() {
        let mut mapper = TouchMouseMapper::new();
        let now = Instant::now();
        let _ =
            names(mapper.translate(&touch(1, TouchPhase::Started, 100.0, 100.0), now, true, 1.0));
        let _ =
            names(mapper.translate(&touch(2, TouchPhase::Started, 200.0, 100.0), now, true, 1.0));

        let third =
            names(mapper.translate(&touch(3, TouchPhase::Started, 300.0, 100.0), now, true, 1.0));
        assert!(third.is_empty());

        let pan = mapper.translate(&touch(2, TouchPhase::Moved, 220.0, 100.0), now, true, 1.0);
        assert_eq!(pan.pan, Some((-10.0, 0.0)));
    }

    #[test]
    fn a_new_finger_after_a_lift_keeps_the_live_hand() {
        let mut mapper = TouchMouseMapper::new();
        let now = Instant::now();
        let _ =
            names(mapper.translate(&touch(1, TouchPhase::Started, 100.0, 100.0), now, true, 1.0));
        let _ =
            names(mapper.translate(&touch(2, TouchPhase::Started, 200.0, 100.0), now, true, 1.0));
        let _ = names(mapper.translate(
            &touch(1, TouchPhase::Ended, 100.0, 100.0),
            now + Duration::from_millis(40),
            true,
            1.0,
        ));

        let _ =
            names(mapper.translate(&touch(3, TouchPhase::Started, 300.0, 100.0), now, true, 1.0));

        let pan = mapper.translate(&touch(2, TouchPhase::Moved, 220.0, 100.0), now, true, 1.0);
        assert_eq!(pan.pan, Some((-10.0, 0.0)));
    }

    #[test]
    fn one_contact_delivered_twice_is_still_one_finger() {

        let mut mapper = TouchMouseMapper::new();
        let now = Instant::now();
        let first =
            names(mapper.translate(&touch(7, TouchPhase::Started, 120.0, 90.0), now, true, 1.0));
        let copy =
            names(mapper.translate(&touch(8, TouchPhase::Started, 120.5, 90.5), now, true, 1.0));

        assert_eq!(first, vec!["move".to_owned()]);
        assert!(copy.is_empty());
        assert!(!mapper.pan_active());

        let upgrade = names(mapper.translate(
            &touch(7, TouchPhase::Moved, 120.0 + STEP, 90.0),
            now,
            true,
            1.0,
        ));
        assert_eq!(upgrade, ["move", "Pressed Left", "move"]);
    }

    #[test]
    fn a_reset_drops_a_lost_touch_stream() {
        let mut mapper = TouchMouseMapper::new();
        let now = Instant::now();
        let _ =
            names(mapper.translate(&touch(1, TouchPhase::Started, 100.0, 100.0), now, true, 1.0));
        let _ =
            names(mapper.translate(&touch(2, TouchPhase::Started, 200.0, 100.0), now, true, 1.0));

        mapper.reset();

        let down =
            names(mapper.translate(&touch(5, TouchPhase::Started, 40.0, 60.0), now, true, 1.0));
        let click = names(mapper.translate(
            &touch(5, TouchPhase::Ended, 40.0, 60.0),
            now + Duration::from_millis(60),
            true,
            1.0,
        ));

        assert_eq!(down, vec!["move".to_owned()]);
        assert_eq!(
            click,
            vec![
                "move".to_owned(),
                "Pressed Left".to_owned(),
                "Released Left".to_owned()
            ]
        );
    }

    #[test]
    fn a_touch_pan_removes_the_edge_scroll_band() {
        use crate::app::input::camera::touch_owns_pointer;
        use crate::app::input::state::MatchInputState;

        let mut input = MatchInputState::new(Default::default());
        let now = Instant::now();
        let _ = input.touch_mapper.translate(
            &touch(1, TouchPhase::Started, 100.0, 100.0),
            now,
            true,
            1.0,
        );

        assert!(!touch_owns_pointer(&input));

        let _ = input.touch_mapper.translate(
            &touch(2, TouchPhase::Started, 200.0, 100.0),
            now,
            true,
            1.0,
        );
        assert!(touch_owns_pointer(&input));

        let _ = input.touch_mapper.translate(
            &touch(2, TouchPhase::Ended, 200.0, 100.0),
            now + Duration::from_millis(30),
            true,
            1.0,
        );
        assert!(!touch_owns_pointer(&input));
    }

    #[test]
    fn a_parked_touch_pointer_removes_the_edge_scroll_band() {
        use crate::app::input::camera::touch_owns_pointer;
        use crate::app::input::state::MatchInputState;

        let mut input = MatchInputState::new(Default::default());
        assert!(!touch_owns_pointer(&input));

        input.cursor_from_touch = true;
        assert!(touch_owns_pointer(&input));

        input.cursor_from_touch = false;
        assert!(!touch_owns_pointer(&input));
    }
}

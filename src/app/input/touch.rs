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

#[derive(Debug, Default)]
pub(crate) struct TouchOutput {

    pub events: TouchSynthetics,

    pub pan: Option<(f32, f32)>,

    #[cfg(target_os = "android")]
    pub pinch: Option<f32>,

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
        #[cfg(target_os = "android")]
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

    suppress_tap: bool,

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
            suppress_tap: false,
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
            && self.gesture == Gesture::Pending
            && !self.suppress_tap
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
        self.suppress_tap = false;
    }

    pub(crate) fn pan_active(&self) -> bool {
        matches!(self.gesture, Gesture::Pan { .. })
    }

    pub(crate) fn translate(
        &mut self,
        touch: &Touch,
        now: Instant,
        in_game: bool,
        scale: f64,
    ) -> TouchOutput {
        match touch.phase {
            TouchPhase::Started => self.on_finger_down(touch, now, in_game),
            TouchPhase::Moved => {
                self.finger_moved(touch);
                self.on_finger_move(touch, now, scale)
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                let events = self.on_finger_up(touch, now, scale);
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
                TouchOutput {
                    held,
                    tapped,
                    ..TouchOutput::events(events)
                }
            }
        }
    }

    fn tracked(&self) -> usize {
        self.fingers.iter().flatten().count()
    }

    fn finger_tracked(&self, id: u64) -> bool {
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

    #[cfg(target_os = "android")]
    fn finger_span(&self) -> f64 {
        let mut pair = self.fingers.iter().flatten();
        match (pair.next(), pair.next()) {
            (Some(a), Some(b)) => distance(a.pos, b.pos),
            _ => 0.0,
        }
    }

    fn reanchor_as_pending(&mut self, now: Instant, lifting: u64) {
        if let Some(finger) = self
            .fingers
            .iter()
            .flatten()
            .find(|finger| finger.id != lifting)
            .copied()
        {
            self.gesture = Gesture::Pending;
            self.origin = finger.pos;
            self.started = Some(now);

            self.suppress_tap = true;
        } else {
            self.gesture = Gesture::Done;
            self.started = None;
        }
    }

    fn on_finger_down(&mut self, touch: &Touch, now: Instant, in_game: bool) -> TouchOutput {
        let tracked_before = self.tracked();

        if self
            .fingers
            .iter()
            .flatten()
            .any(|finger| distance(finger.pos, touch.location) <= DUPLICATE_CONTACT_PX)
        {
            return TouchOutput::default();
        }

        if tracked_before >= MAX_FINGERS || (tracked_before == 1 && !in_game) {
            return TouchOutput::default();
        }
        let Some(slot) = self.fingers.iter().position(Option::is_none) else {
            return TouchOutput::default();
        };
        self.fingers[slot] = Some(Finger {
            id: touch.id,
            pos: touch.location,
        });
        let events = if tracked_before == 0 {

            self.gesture = Gesture::Pending;
            self.origin = touch.location;
            self.started = Some(now);
            self.suppress_tap = false;
            [Some(Self::cursor_moved(touch)), None, None]
        } else {

            let release = match self.gesture {
                Gesture::Drag => Some(Self::mouse_input(
                    touch,
                    ElementState::Released,
                    MouseButton::Left,
                )),
                Gesture::Pending | Gesture::Pan { .. } | Gesture::Held | Gesture::Done => None,
            };
            let centroid = self.centroid();
            self.gesture = Gesture::Pan {
                last: centroid,
                #[cfg(target_os = "android")]
                span: self.finger_span(),
            };
            [
                release,
                Some(Self::cursor_at(touch.device_id, centroid)),
                None,
            ]
        };
        TouchOutput::events(events)
    }

    fn on_finger_move(&mut self, touch: &Touch, now: Instant, scale: f64) -> TouchOutput {
        if !self.finger_tracked(touch.id) {
            return TouchOutput::default();
        }
        match self.gesture {
            Gesture::Done | Gesture::Held => TouchOutput::default(),
            Gesture::Pending => {
                let threshold = drag_threshold(scale);
                let held = !self.suppress_tap
                    && self
                        .started
                        .is_some_and(|start| now.duration_since(start) >= LONG_PRESS);
                if held && distance(touch.location, self.origin) <= threshold && self.hud {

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
                if held && distance(touch.location, self.origin) <= threshold {

                    self.gesture = Gesture::Done;
                    return TouchOutput::events(Self::click_at(touch, MouseButton::Right));
                }
                if distance(touch.location, self.origin) > threshold {

                    self.gesture = Gesture::Drag;
                    self.suppress_tap = false;
                    TouchOutput::events([
                        Some(Self::cursor_at(touch.device_id, self.origin)),
                        Some(Self::mouse_input(
                            touch,
                            ElementState::Pressed,
                            MouseButton::Left,
                        )),
                        None,
                    ])
                } else {

                    TouchOutput::events([Some(Self::cursor_moved(touch)), None, None])
                }
            }

            Gesture::Drag => TouchOutput::events([Some(Self::cursor_moved(touch)), None, None]),

            Gesture::Pan {
                last,
                #[cfg(target_os = "android")]
                span,
            } => {
                let centroid = self.centroid();
                #[cfg(target_os = "android")]
                let current_span = self.finger_span();
                #[cfg(target_os = "android")]
                let (span, pinch) = if self.hud {
                    zoom::pinch_step(span, current_span, scale)
                } else {
                    (current_span, None)
                };
                self.gesture = Gesture::Pan {
                    last: centroid,
                    #[cfg(target_os = "android")]
                    span,
                };
                TouchOutput {
                    events: [Some(Self::cursor_at(touch.device_id, centroid)), None, None],
                    pan: Some(((last.x - centroid.x) as f32, (last.y - centroid.y) as f32)),
                    #[cfg(target_os = "android")]
                    pinch,
                    ..TouchOutput::default()
                }
            }
        }
    }

    fn on_finger_up(&mut self, touch: &Touch, now: Instant, scale: f64) -> TouchSynthetics {
        if !self.finger_tracked(touch.id) {
            return none();
        }
        let remaining = self.tracked() - 1;
        match self.gesture {
            Gesture::Done => none(),
            Gesture::Held => {
                self.gesture = Gesture::Done;
                none()
            }
            Gesture::Pending => {

                let start = self.pending_started(now);
                let suppressed = std::mem::take(&mut self.suppress_tap);
                self.gesture = Gesture::Done;
                self.started = None;

                if suppressed || touch.phase != TouchPhase::Ended {
                    return none();
                }
                let threshold = drag_threshold(scale);
                let held = now.duration_since(start) >= LONG_PRESS;
                let still = distance(touch.location, self.origin) <= threshold;
                if held && still && self.hud {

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
                Self::click_at(touch, button)
            }
            Gesture::Drag => {

                if remaining == 0 {
                    self.gesture = Gesture::Done;
                } else {
                    self.reanchor_as_pending(now, touch.id);
                }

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
            Gesture::Pan { .. } if remaining == 0 => {
                self.gesture = Gesture::Done;
                none()
            }
            Gesture::Pan { .. } => {

                self.reanchor_as_pending(now, touch.id);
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

    fn click_at(touch: &Touch, button: MouseButton) -> TouchSynthetics {
        [
            Some(Self::cursor_at(touch.device_id, touch.location)),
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

#[cfg(any(target_os = "android", all(test, tests_app_input_d_z)))]
mod zoom;

#[cfg(all(test, tests_app_input_d_z))]
mod tests {
    use super::*;
    use winit::event::Force;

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

        assert_eq!(upgrade, vec!["move".to_owned(), "Pressed Left".to_owned()]);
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

        assert_eq!(upgrade, vec!["move".to_owned(), "Pressed Left".to_owned()]);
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
        assert_eq!(above, vec!["move".to_owned(), "Pressed Left".to_owned()]);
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
        assert_eq!(drag, vec!["move".to_owned(), "Pressed Left".to_owned()]);
    }

    #[test]
    fn a_long_still_touch_fires_the_right_button_immediately() {
        let mut mapper = TouchMouseMapper::new();
        let now = Instant::now();
        let _ = names(mapper.translate(&touch(1, TouchPhase::Started, 40.0, 60.0), now, true, 1.0));

        let fired = names(mapper.translate(
            &touch(1, TouchPhase::Moved, 42.0, 60.0),
            now + LONG_PRESS + Duration::from_millis(1),
            true,
            1.0,
        ));
        let consumed = names(mapper.translate(
            &touch(1, TouchPhase::Ended, 42.0, 60.0),
            now + LONG_PRESS + Duration::from_millis(40),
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
        assert!(consumed.is_empty());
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
    fn a_second_finger_ends_an_in_progress_select() {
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
            names(mapper.translate(&touch(2, TouchPhase::Started, 300.0, 100.0), now, true, 1.0));

        assert_eq!(
            takeover,
            vec!["Released Left".to_owned(), "move".to_owned()]
        );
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
        assert_eq!(upgrade, vec!["move".to_owned(), "Pressed Left".to_owned()]);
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

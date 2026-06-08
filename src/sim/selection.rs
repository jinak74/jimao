#[derive(Debug, Clone, Copy)]
pub enum DragPhase {

    None,

    Pending { start_x: f32, start_y: f32 },

    BandBoxActive { start_x: f32, start_y: f32 },
}

#[derive(Debug, Clone)]
pub struct SelectionState {

    pub phase: DragPhase,

    pub drag_current: Option<(f32, f32)>,
}

const MIN_DRAG_DISTANCE: f32 = 5.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DragTransition {

    NoChange,

    Activated,
}

impl Default for SelectionState {
    fn default() -> Self {
        Self::new()
    }
}

impl SelectionState {

    pub fn new() -> Self {
        Self {
            phase: DragPhase::None,
            drag_current: None,
        }
    }

    pub fn begin_drag(&mut self, screen_x: f32, screen_y: f32) {
        self.phase = DragPhase::Pending {
            start_x: screen_x,
            start_y: screen_y,
        };
        self.drag_current = Some((screen_x, screen_y));
    }

    pub fn update_drag(&mut self, screen_x: f32, screen_y: f32) -> DragTransition {
        match self.phase {
            DragPhase::Pending { start_x, start_y } => {
                let dx = screen_x - start_x;
                let dy = screen_y - start_y;
                let dist = (dx * dx + dy * dy).sqrt();
                if dist >= MIN_DRAG_DISTANCE {
                    self.phase = DragPhase::BandBoxActive { start_x, start_y };
                    self.drag_current = Some((screen_x, screen_y));
                    DragTransition::Activated
                } else {
                    self.drag_current = Some((screen_x, screen_y));
                    DragTransition::NoChange
                }
            }
            DragPhase::BandBoxActive { .. } => {
                self.drag_current = Some((screen_x, screen_y));
                DragTransition::NoChange
            }
            DragPhase::None => DragTransition::NoChange,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn is_dragging(&self) -> bool {
        !matches!(self.phase, DragPhase::None)
    }

    pub fn is_band_box_active(&self) -> bool {
        matches!(self.phase, DragPhase::BandBoxActive { .. })
    }

    pub fn drag_rect(&self) -> Option<(f32, f32, f32, f32)> {
        let DragPhase::BandBoxActive { start_x, start_y } = self.phase else {
            return None;
        };
        let (cx, cy) = self.drag_current?;
        let min_x: f32 = start_x.min(cx);
        let min_y: f32 = start_y.min(cy);
        let max_x: f32 = start_x.max(cx);
        let max_y: f32 = start_y.max(cy);
        Some((min_x, min_y, max_x, max_y))
    }

    pub fn end_drag(&mut self, screen_x: f32, screen_y: f32) -> SelectAction {
        let phase = self.phase;
        self.phase = DragPhase::None;
        self.drag_current = None;

        match phase {
            DragPhase::BandBoxActive { start_x, start_y } => {
                let min_x: f32 = start_x.min(screen_x);
                let min_y: f32 = start_y.min(screen_y);
                let max_x: f32 = start_x.max(screen_x);
                let max_y: f32 = start_y.max(screen_y);
                SelectAction::BoxSelect(min_x, min_y, max_x, max_y)
            }
            DragPhase::Pending { .. } => SelectAction::Click(screen_x, screen_y),
            DragPhase::None => SelectAction::None,
        }
    }

    pub fn cancel_drag(&mut self) {
        self.phase = DragPhase::None;
        self.drag_current = None;
    }
}

#[derive(Debug, Clone, Copy)]
pub enum SelectAction {

    None,

    Click(f32, f32),

    BoxSelect(f32, f32, f32, f32),
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;

    #[test]
    fn test_selection_state_box() {
        let mut sel: SelectionState = SelectionState::new();
        sel.begin_drag(100.0, 100.0);
        let transition = sel.update_drag(200.0, 200.0);
        assert_eq!(transition, DragTransition::Activated);
        assert!(sel.is_band_box_active());
        let action: SelectAction = sel.end_drag(200.0, 200.0);
        match action {
            SelectAction::BoxSelect(min_x, min_y, max_x, max_y) => {
                assert!((min_x - 100.0).abs() < 0.1);
                assert!((min_y - 100.0).abs() < 0.1);
                assert!((max_x - 200.0).abs() < 0.1);
                assert!((max_y - 200.0).abs() < 0.1);
            }
            _ => panic!("Expected BoxSelect"),
        }
    }

    #[test]
    fn test_drag_threshold_matches_native_truncated_distance() {
        let mut sel = SelectionState::new();
        sel.begin_drag(100.0, 100.0);
        let t = sel.update_drag(104.9, 100.0);
        assert_eq!(t, DragTransition::NoChange);
        assert!(!sel.is_band_box_active());
        let t = sel.update_drag(104.0, 103.0);
        assert_eq!(t, DragTransition::Activated);
        assert!(sel.is_band_box_active());
        let t = sel.update_drag(110.0, 110.0);
        assert_eq!(t, DragTransition::NoChange);
    }

    #[test]
    fn band_box_activation_boundary_agrees_with_the_native_truncated_root() {
        use crate::util::native_x87::distance_3d_leptons;

        for (dx, dy) in [(3, 4), (4, 3), (5, 0), (0, 5)] {
            assert_eq!(
                distance_3d_leptons([0, 0, 0], [dx, dy, 0]),
                5,
                "({dx},{dy}) must reach the activation threshold"
            );
        }

        for (dx, dy) in [(3, 3), (4, 2), (4, 0)] {
            assert!(
                distance_3d_leptons([0, 0, 0], [dx, dy, 0]) <= 4,
                "({dx},{dy}) must stay pending"
            );
        }

        let mut sel = SelectionState::new();
        sel.begin_drag(0.0, 0.0);
        assert_eq!(sel.update_drag(3.0, 4.0), DragTransition::Activated);
        let mut sel = SelectionState::new();
        sel.begin_drag(0.0, 0.0);
        assert_eq!(sel.update_drag(3.0, 3.0), DragTransition::NoChange);
    }

    #[test]
    fn test_cancel_drag() {
        let mut sel: SelectionState = SelectionState::new();
        sel.begin_drag(100.0, 100.0);
        assert!(sel.is_dragging());
        sel.cancel_drag();
        assert!(!sel.is_dragging());
        let action: SelectAction = sel.end_drag(200.0, 200.0);
        assert!(matches!(action, SelectAction::None));
    }
}

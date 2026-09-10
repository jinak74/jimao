use crate::sim::intern::InternedId;
use crate::sim::snapshot::saved_local_view::{
    SavedCursorModes, SavedLocalView, SavedLocalViewError, SavedTargeting,
};
use crate::ui::main_menu_dialogs::options::ZoomGeometry;
use std::collections::HashSet;
use winit::event::MouseButton;
use winit::keyboard::{KeyCode, ModifiersState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TacticalPointerMode<'a> {
    Ordinary,
    SuperWeapon(&'a str),
    RepairSell,

    Power,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BuildingPlacementTarget {
    type_id: String,
    product_id: Option<u64>,

    owner: InternedId,
}

impl BuildingPlacementTarget {
    pub(crate) fn type_id(&self) -> &str {
        &self.type_id
    }

    pub(crate) fn product_id(&self) -> Option<u64> {
        self.product_id
    }

    pub(crate) fn owner(&self) -> InternedId {
        self.owner
    }
}

pub(crate) struct BuildingPlacementInputView<'a> {
    pub(crate) current: Option<&'a BuildingPlacementTarget>,
    pub(crate) saved_retry: Option<&'a BuildingPlacementTarget>,
    pub(crate) current_preview_present: bool,
    pub(crate) saved_preview_present: bool,
}

struct SavedBuildingPlacement {
    target: BuildingPlacementTarget,
    preview: Option<crate::sim::production::BuildingPlacementPreview>,
}

#[derive(Debug)]
pub(crate) struct PreparedSavedLocalView {
    saved: SavedLocalView,
    targeting: Option<crate::app::types::TargetingMode>,
}

impl PreparedSavedLocalView {

    pub(crate) fn new(
        saved: SavedLocalView,
        simulation: &crate::sim::world::Simulation,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Result<Self, SavedLocalViewError> {
        saved.validate_structure()?;
        let follow_target = saved.follow_target();
        for (field, references) in [
            ("selection", saved.selection_order()),
            ("Follow", follow_target.as_slice()),
        ] {
            for &object_id in references {
                if simulation.entities().get(object_id).is_none() {
                    return Err(SavedLocalViewError::MissingEntityReference { field, object_id });
                }
            }
        }
        let (order, pending) = crate::app::input::dispatch::selection_order_for_world(
            simulation,
            Some(rules),
            saved.selection_order(),
            saved.selection_order_pending(),
            &[],
        );
        if order != saved.selection_order() || pending != saved.selection_order_pending() {
            return Err(SavedLocalViewError::SelectionTimelineMismatch);
        }
        let unknown = |field, name: &str| SavedLocalViewError::UnknownName {
            field,
            name: name.to_owned(),
        };
        let targeting = match &saved.modes().targeting {
            None => None,
            Some(SavedTargeting::SuperWeapon(name)) => {
                rules
                    .super_weapon(name)
                    .ok_or_else(|| unknown("superweapon", name))?;
                Some(crate::app::types::TargetingMode::SuperWeapon(name.clone()))
            }
            Some(SavedTargeting::BuildingPlacement {
                type_id,
                product_id,
                owner,
            }) => {
                rules
                    .object(type_id)
                    .ok_or_else(|| unknown("placement type", type_id))?;
                if let Some(object_id) = *product_id
                    && simulation.entities().get(object_id).is_none()
                {
                    return Err(SavedLocalViewError::MissingEntityReference {
                        field: "placement",
                        object_id,
                    });
                }
                let owner = simulation
                    .interner()
                    .get(owner)
                    .ok_or_else(|| unknown("placement House", owner))?;
                Some(crate::app::types::TargetingMode::BuildingPlacement(
                    BuildingPlacementTarget {
                        type_id: type_id.clone(),
                        product_id: *product_id,
                        owner,
                    },
                ))
            }
        };
        Ok(Self { saved, targeting })
    }

    pub(crate) fn commit_into(
        self,
        input: &mut MatchInputState,
        sidebar: &mut crate::ui::sidebar::gadget_flash::SidebarGadgetState,
    ) {
        input
            .view_bookmarks
            .restore_saved_cells(self.saved.view_bookmarks());
        let modes = self.saved.modes();

        input.planning.reset();
        sidebar.repair_mode_on = modes.repair;
        sidebar.sell_mode_on = modes.sell;

        sidebar.power_mode_on = false;
        sidebar.command_bar_closed = modes.command_bar_closed;
        input.targeting_mode = self.targeting;
        input.skirmish_spawn = None;

        input.building_placement_preview = None;
        input.saved_building_placement = None;

        input.foundation_latch = FoundationLatch::from_saved(modes.foundation);
        let (order, pending, follow) = self.saved.into_local_input();
        input.selection_order = order;
        input.selection_order_pending = pending;
        input.follow_target = follow;

        input.last_control_group_press = None;

        input.last_selection_click = None;
        input.build_repeat = Default::default();
        input.reset_cheer_clock();
    }
}

pub(crate) struct MatchInputState {

    pub(crate) cursor_visibility: crate::app::input::cursor::CursorVisibility,

    shown_cursor: Option<crate::app::types::CursorFeedbackKind>,

    software_cursor_animation: crate::app::input::cursor::CursorAnimation,

    pub(crate) cursor_targets_seen: std::cell::RefCell<crate::app::input::cursor::CursorTargets>,
    pub(crate) tactical_tip_seen: super::tooltips::TacticalTipAnswer,
    pub(crate) cursor_feedback_seen:
        std::cell::RefCell<Option<crate::app::types::CursorFeedbackKind>>,
    pub(crate) camera_x: f32,
    pub(crate) camera_y: f32,

    pub(crate) pending_camera_scroll: crate::app::input::camera::PendingCameraScroll,

    pub(crate) zoom_level: f32,

    pub(crate) zoom_target: f32,

    pub(crate) zoom_anchor_world: [f32; 2],

    pub(crate) zoom_anchor_screen: [f32; 2],

    pub(crate) edge_scroll: crate::app::input::camera::EdgeScrollState,

    pub(crate) tactical_mouse: crate::app::input::camera::TacticalMouseState,

    pub(crate) view_bookmarks: crate::app::input::camera::ViewBookmarks,
    pub(crate) cursor_x: f32,
    pub(crate) cursor_y: f32,

    pub(crate) cursor_zoom: Option<crate::ui::main_menu_dialogs::options::ZoomGeometry>,

    last_cursor_window: Option<(f32, f32)>,
    pub(crate) keys_held: HashSet<KeyCode>,

    paused_at_last_event: bool,
    released_while_paused: HashSet<KeyCode>,
    pub(crate) camera_scroll_keys: super::hotkeys::CameraScrollKeys,
    pub(crate) hotkey_bindings: crate::app::input::hotkeys::HotkeyBindings,
    pub(crate) hotkey_modifiers: ModifiersState,

    last_cheer_frame: i32,

    pub(crate) type_select: crate::app::types::TypeSelectInputState,

    pub(crate) formation_line: super::formation_line::FormationLineState,

    pub(crate) formation_locks: super::formation_lock::FormationLocks,
    pub(crate) planning: crate::app::input::planning_mode::PlanningInputState,

    pub(crate) ferry: super::ferry::FerryState,

    pub(crate) guard_zone: super::guard_zone::GuardZoneState,

    pub(crate) auto_repair: super::auto_repair::AutoRepairState,

    pub(crate) primary_rotation: super::primary_rotation::PrimaryRotationState,
    pub(crate) category_navigation:
        crate::app::input::dispatch::selection_navigation::CategoryNavigation,

    #[cfg(target_os = "android")]
    pub(crate) chat_hint_due: Option<crate::util::time::Instant>,

    pub(crate) cursor_coordinates: bool,

    pub(crate) retail_screenshot_requested: bool,

    minimap_press_button: Option<MouseButton>,

    pub(crate) touch_mapper: crate::app::input::touch::TouchMouseMapper,

    #[cfg_attr(
        not(any(
            target_os = "android",
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
        )),
        expect(dead_code, reason = "only the touch HUD sets it")
    )]

    pub(crate) touch_force_fire: bool,

    pub(crate) cursor_from_touch: bool,

    pub(crate) selection_state: crate::sim::selection::SelectionState,

    pub(crate) selection_order: Vec<u64>,

    pub(crate) selection_order_pending: bool,

    pub(crate) selection_committed: Option<crate::app::input::dispatch::CommittedSelection>,

    pub(crate) selection_voice_enabled: bool,

    pub(crate) queued_order_mode: crate::app::types::OrderMode,

    pub(crate) last_control_group_press: Option<(usize, crate::util::time::Instant)>,

    pub(crate) last_selection_click: Option<(jimao_gui::UiMs, i32, i32)>,

    pub(crate) build_repeat: crate::app::input::build_repeat::BuildRepeat,

    pub(crate) follow_target: Option<u64>,

    pub(crate) targeting_mode: Option<crate::app::types::TargetingMode>,

    pub(crate) skirmish_spawn: Option<super::chat::SpawnOrder>,

    pub(crate) building_placement_preview: Option<crate::sim::production::BuildingPlacementPreview>,
    pub(crate) foundation_latch: FoundationLatch,
    saved_building_placement: Option<SavedBuildingPlacement>,

    building_placement_submits: (u32, Option<String>),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct FoundationLatch(Option<((u16, u16), bool)>);

impl FoundationLatch {

    pub(crate) fn origin(self) -> Option<(u16, u16)> {
        self.0.map(|(origin, _)| origin)
    }

    pub(crate) fn saved(self) -> Option<((u16, u16), bool)> {
        self.0
    }

    pub(crate) fn from_saved(saved: Option<((u16, u16), bool)>) -> Self {
        Self(saved)
    }

    pub(crate) fn follow(&mut self, cell: (u16, u16)) {
        let visible = self.0.is_some_and(|(_, visible)| visible);
        self.0 = Some((cell, visible));
    }

    pub(crate) fn place(
        &mut self,
        origin: Option<(u16, u16)>,
        preview_at: impl FnOnce((u16, u16)) -> Option<crate::sim::production::BuildingPlacementPreview>,
    ) -> Option<crate::sim::production::BuildingPlacementPreview> {
        let latched = self.0;
        let origin = origin.or(self.origin())?;
        let mut preview = preview_at(origin)?;
        match latched {
            Some((at, visible)) if at == origin => preview.foundation_visible = visible,
            _ => self.0 = Some((origin, preview.foundation_visible)),
        }
        Some(preview)
    }
}

#[cfg(all(test, tests_app_input_d_z))]
#[path = "ready_building_placement_tests.rs"]
mod ready_building_placement_tests;

impl MatchInputState {

    pub(crate) fn tactical_pointer_mode(
        &self,
        sidebar: &crate::ui::sidebar::gadget_flash::SidebarGadgetState,
        selection_empty: bool,
    ) -> TacticalPointerMode<'_> {
        if !selection_empty {
            return TacticalPointerMode::Ordinary;
        }
        if let Some(section) = self
            .targeting_mode
            .as_ref()
            .and_then(crate::app::types::TargetingMode::as_super_weapon)
        {
            return TacticalPointerMode::SuperWeapon(section);
        }
        if sidebar.repair_mode_on || sidebar.sell_mode_on {
            return TacticalPointerMode::RepairSell;
        }
        if sidebar.power_mode_on {
            return TacticalPointerMode::Power;
        }
        TacticalPointerMode::Ordinary
    }

    pub(crate) fn cancel_pointer_mode(
        &mut self,
        sidebar: &mut crate::ui::sidebar::gadget_flash::SidebarGadgetState,
    ) -> bool {
        if self.cancel_building_placement() {
            return true;
        }
        let placement_armed = self
            .targeting_mode
            .as_ref()
            .and_then(crate::app::types::TargetingMode::as_building_placement)
            .is_some();
        if sidebar.repair_mode_on || sidebar.sell_mode_on {
            sidebar.disable_selection_modes(placement_armed);
            return true;
        }
        if sidebar.power_mode_on {
            sidebar.set_power_mode(false, placement_armed, 0);
            return true;
        }
        if self
            .targeting_mode
            .as_ref()
            .and_then(crate::app::types::TargetingMode::as_super_weapon)
            .is_some()
        {
            self.targeting_mode = None;
            self.building_placement_preview = None;
            return true;
        }
        false
    }

    pub(crate) fn set_cursor_from_window(
        &mut self,
        point: (f32, f32),
        zoom: Option<ZoomGeometry>,
        confined: bool,
    ) {
        self.sync_cursor_space(zoom);
        (self.cursor_x, self.cursor_y) = match (zoom, self.last_cursor_window) {
            (Some(zoom), Some(previous)) if confined => {

                let current = zoom.source_to_window(self.cursor_x, self.cursor_y);
                zoom.window_to_source(
                    current.0 + (point.0 - previous.0),
                    current.1 + (point.1 - previous.1),
                )
            }
            (Some(zoom), _) => zoom.window_to_source(point.0, point.1),
            (None, _) => point,
        };
        self.last_cursor_window = Some(point);
    }

    pub(crate) fn cursor_position(&self) -> (f32, f32) {
        (self.cursor_x, self.cursor_y)
    }

    pub(crate) fn window_cursor_position(&self, zoom: Option<ZoomGeometry>) -> (f32, f32) {
        zoom.map_or((self.cursor_x, self.cursor_y), |zoom| {
            zoom.source_to_window(self.cursor_x, self.cursor_y)
        })
    }

    pub(crate) fn building_placement_submits(&self) -> (u32, Option<&str>) {
        let (count, kind) = &self.building_placement_submits;
        (*count, kind.as_deref())
    }

    pub(crate) fn armed_building_type(&self) -> Option<&str> {
        self.targeting_mode
            .as_ref()
            .and_then(crate::app::types::TargetingMode::as_building_placement)
    }

    pub(crate) fn armed_super_weapon_type(&self) -> Option<&str> {
        self.targeting_mode
            .as_ref()
            .and_then(crate::app::types::TargetingMode::as_super_weapon)
    }

    pub(crate) fn pointer_in_window(&self) -> Option<(f32, f32)> {
        self.last_cursor_window
    }

    pub(crate) fn reset_window_cursor_motion(&mut self) {
        self.last_cursor_window = None;
    }

    pub(crate) fn sync_cursor_space(&mut self, zoom: Option<ZoomGeometry>) {
        if self.cursor_zoom != zoom {

            if let Some(from) = self.cursor_zoom {
                let rendered = from.source_to_window(self.cursor_x, self.cursor_y);

                let point = if zoom.is_none() {
                    self.last_cursor_window.unwrap_or(rendered)
                } else {
                    rendered
                };
                (self.cursor_x, self.cursor_y) =
                    zoom.map_or(point, |to| to.window_to_source(point.0, point.1));
            } else {
                self.reset_window_cursor_motion();
            }
            self.cursor_zoom = zoom;
        }
    }

    pub(crate) fn note_tactical_selection_click(
        &mut self,
        admitted: bool,
        now: jimao_gui::UiMs,
        point: (i32, i32),
    ) -> bool {
        if !admitted {
            self.last_selection_click = None;
            return false;
        }
        let (time, width, height) = crate::ui::shell::controller::host_double_click_limits();
        jimao_gui::shell::list::is_double_click(
            &mut self.last_selection_click,
            now,
            point.0,
            point.1,
            (time.as_millis() as u64, width, height),
        )
    }

    pub(crate) fn note_shown_cursor(
        &mut self,
        kind: Option<crate::app::types::CursorFeedbackKind>,
    ) {
        self.shown_cursor = kind;
    }

    pub(crate) fn software_cursor_frame_index(
        &mut self,
        id: crate::app::types::CursorId,
        sequence: &crate::app::types::SoftwareCursorSequence,
    ) -> Option<usize> {
        self.software_cursor_animation.frame_index(id, sequence)
    }

    pub(crate) fn software_cursor_step_due(&self) -> bool {
        self.software_cursor_animation.step_due()
    }

    pub(crate) fn reset_cursor_shape(&mut self) {
        self.software_cursor_animation = crate::app::input::cursor::CursorAnimation::new();
    }

    pub(crate) fn shown_cursor(&self) -> Option<crate::app::types::CursorFeedbackKind> {
        self.shown_cursor
    }

    pub(crate) fn sidebar_cursor(&self) -> Option<crate::app::types::CursorFeedbackKind> {
        if self.tactical_mouse.left_held() {
            self.shown_cursor
        } else {
            None
        }
    }

    pub(crate) fn captured_cursor(&self) -> Option<Option<crate::app::types::CursorFeedbackKind>> {
        if !self.tactical_mouse.captured {
            return None;
        }
        Some(if self.selection_state.is_band_box_active() {
            None
        } else {
            self.shown_cursor
        })
    }

    pub(crate) fn new(hotkey_bindings: crate::app::input::hotkeys::HotkeyBindings) -> Self {
        Self {
            #[cfg(target_os = "android")]
            chat_hint_due: None,
            cursor_visibility: Default::default(),
            shown_cursor: Default::default(),
            software_cursor_animation: crate::app::input::cursor::CursorAnimation::new(),
            cursor_targets_seen: Default::default(),
            tactical_tip_seen: Default::default(),
            cursor_feedback_seen: Default::default(),
            minimap_press_button: None,
            touch_mapper: crate::app::input::touch::TouchMouseMapper::new(),
            touch_force_fire: false,
            cursor_from_touch: false,
            selection_state: crate::sim::selection::SelectionState::new(),
            selection_order: Vec::new(),
            selection_order_pending: false,
            selection_committed: None,
            selection_voice_enabled: true,
            queued_order_mode: crate::app::types::OrderMode::Move,
            last_control_group_press: None,
            last_selection_click: None,
            build_repeat: Default::default(),
            follow_target: None,
            targeting_mode: None,
            skirmish_spawn: None,
            building_placement_preview: None,
            foundation_latch: FoundationLatch::default(),
            saved_building_placement: None,
            building_placement_submits: (0, None),
            camera_x: 0.0,
            camera_y: 0.0,
            pending_camera_scroll: Default::default(),
            zoom_level: 1.0,
            zoom_target: 1.0,
            zoom_anchor_world: [0.0, 0.0],
            zoom_anchor_screen: [0.0, 0.0],
            edge_scroll: crate::app::input::camera::EdgeScrollState::default(),
            tactical_mouse: crate::app::input::camera::TacticalMouseState::default(),
            view_bookmarks: crate::app::input::camera::ViewBookmarks::default(),
            cursor_x: 0.0,
            cursor_y: 0.0,
            cursor_zoom: None,
            last_cursor_window: None,
            keys_held: HashSet::new(),
            paused_at_last_event: false,
            released_while_paused: HashSet::new(),
            camera_scroll_keys: Default::default(),
            hotkey_bindings,
            hotkey_modifiers: ModifiersState::empty(),
            last_cheer_frame: -100,
            type_select: crate::app::types::TypeSelectInputState::default(),
            formation_line: super::formation_line::FormationLineState::default(),
            formation_locks: super::formation_lock::FormationLocks::default(),
            planning: Default::default(),
            ferry: Default::default(),
            guard_zone: Default::default(),
            auto_repair: Default::default(),
            primary_rotation: Default::default(),
            category_navigation: Default::default(),
            cursor_coordinates: false,
            retail_screenshot_requested: false,
        }
    }

    pub(crate) fn try_issue_cheer(
        &mut self,
        current_frame: i32,
        maximum_cheer_rate: i32,
        local_player_defeated: bool,
        issue: impl FnOnce() -> Option<u64>,
    ) -> Option<u64> {
        if local_player_defeated
            || self.last_cheer_frame.wrapping_add(maximum_cheer_rate) >= current_frame
        {
            return None;
        }
        let issued = issue();
        self.last_cheer_frame = current_frame;
        issued
    }

    fn reset_cheer_clock(&mut self) {
        self.last_cheer_frame = -100;
    }

    pub(crate) fn cursor_px(&self) -> (i32, i32) {
        (self.cursor_x.round() as i32, self.cursor_y.round() as i32)
    }

    pub(crate) fn begin_building_placement(
        &mut self,
        type_id: &str,
        product_id: u64,
        owner: InternedId,
    ) -> bool {
        let armed = self
            .targeting_mode
            .as_ref()
            .and_then(crate::app::types::TargetingMode::as_building_placement)
            .is_some();
        if armed {
            false
        } else {
            self.targeting_mode = Some(crate::app::types::TargetingMode::BuildingPlacement(
                BuildingPlacementTarget {
                    type_id: type_id.to_string(),
                    product_id: Some(product_id),
                    owner,
                },
            ));
            self.building_placement_preview = None;
            true
        }
    }

    pub(crate) fn cancel_building_placement(&mut self) -> bool {

        if self.building_placement_issuer().is_none() {
            return false;
        }
        self.clear_building_placement()
    }

    pub(crate) fn clear_building_placement(&mut self) -> bool {
        if self
            .targeting_mode
            .as_ref()
            .and_then(crate::app::types::TargetingMode::as_building_placement)
            .is_none()
        {
            return false;
        }
        self.targeting_mode = None;
        self.building_placement_preview = None;
        true
    }

    pub(crate) fn building_placement_issuer(&self) -> Option<InternedId> {
        let Some(crate::app::types::TargetingMode::BuildingPlacement(target)) =
            &self.targeting_mode
        else {
            return None;
        };
        target.product_id.map(|_| target.owner)
    }

    pub(crate) fn building_placement_pointer_expired(&mut self, stable_id: u64) {
        if let Some(crate::app::types::TargetingMode::BuildingPlacement(target)) =
            &mut self.targeting_mode
            && target.product_id == Some(stable_id)
        {
            target.product_id = None;
        }

        if self
            .saved_building_placement
            .as_ref()
            .is_some_and(|saved| saved.target.product_id == Some(stable_id))
        {
            self.saved_building_placement = None;
        }
    }

    pub(crate) fn submit_building_placement(
        &mut self,
        sidebar: &mut crate::app::sidebar_projection::SidebarModel,
    ) {
        if let Some(crate::app::types::TargetingMode::BuildingPlacement(target)) =
            &self.targeting_mode
        {
            sidebar.clear_ready_building(target.product_id);
        }
        let mode = self.targeting_mode.take();
        match mode {
            Some(crate::app::types::TargetingMode::BuildingPlacement(target)) => {
                self.building_placement_submits = (
                    self.building_placement_submits.0.wrapping_add(1),
                    Some(target.type_id.clone()),
                );
                self.saved_building_placement = Some(SavedBuildingPlacement {
                    target,
                    preview: self.building_placement_preview.take(),
                });
            }
            other => self.targeting_mode = other,
        }
    }

    pub(crate) fn pending_building_placement_preview(
        &self,
    ) -> Option<&crate::sim::production::BuildingPlacementPreview> {
        self.saved_building_placement
            .as_ref()
            .and_then(|saved| saved.preview.as_ref())
    }

    pub(crate) fn retry_building_placement(&mut self) -> bool {
        self.clear_building_placement();
        let Some(saved) = self.saved_building_placement.take() else {
            return false;
        };
        self.targeting_mode = Some(crate::app::types::TargetingMode::BuildingPlacement(
            saved.target,
        ));
        self.building_placement_preview = saved.preview;
        true
    }

    pub(crate) fn finish_building_placement(&mut self) {
        self.clear_building_placement();
        self.saved_building_placement = None;
    }

    pub(crate) fn apply_lifecycle_output(
        &mut self,
        output: &crate::sim::world::LifecycleOutput,
        local_house: Option<InternedId>,
    ) -> bool {
        use crate::sim::world::LifecycleOutput;
        match *output {
            LifecycleOutput::BuildingPlacementRetry { owner } if local_house == Some(owner) => {
                return self.retry_building_placement();
            }
            LifecycleOutput::BuildingPlacementSucceeded { owner } if local_house == Some(owner) => {
                self.finish_building_placement();
            }
            LifecycleOutput::BuildingProductionAbandoned { owner }
            | LifecycleOutput::ConstructionYardCaptured { owner }
                if local_house == Some(owner) =>
            {
                self.clear_building_placement();
            }
            LifecycleOutput::ObjectPointerExpired { stable_id } => {
                self.building_placement_pointer_expired(stable_id);
            }
            _ => {}
        }
        false
    }

    pub(crate) fn reset_targeting_for_new_world(&mut self) {
        self.reset_cheer_clock();
        self.planning.reset();
        self.formation_line = Default::default();
        self.formation_locks.clear();

        self.auto_repair = Default::default();

        self.primary_rotation = Default::default();

        self.ferry = Default::default();
        self.guard_zone = Default::default();
        self.build_repeat = Default::default();
        self.skirmish_spawn = None;

        self.last_selection_click = None;
        self.targeting_mode = None;
        self.building_placement_preview = None;
        self.saved_building_placement = None;
    }

    pub(crate) fn building_placement_view(&self) -> BuildingPlacementInputView<'_> {
        BuildingPlacementInputView {
            current: self.targeting_mode.as_ref().and_then(|mode| match mode {
                crate::app::types::TargetingMode::BuildingPlacement(target) => Some(target),
                _ => None,
            }),
            saved_retry: self
                .saved_building_placement
                .as_ref()
                .map(|saved| &saved.target),
            current_preview_present: self.building_placement_preview.is_some(),
            saved_preview_present: self
                .saved_building_placement
                .as_ref()
                .is_some_and(|saved| saved.preview.is_some()),
        }
    }

    pub(crate) fn minimap_press_active(&self) -> bool {
        self.minimap_press_button.is_some()
    }

    pub(crate) fn minimap_press_button(&self) -> Option<MouseButton> {
        self.minimap_press_button
    }

    pub(crate) fn begin_minimap_press(&mut self, button: MouseButton) -> bool {
        if self
            .minimap_press_button
            .is_some_and(|owner| owner != button)
        {
            return false;
        }
        self.minimap_press_button = Some(button);
        self.selection_state.cancel_drag();
        true
    }

    pub(crate) fn finish_minimap_press(&mut self, button: MouseButton) -> bool {
        if self.minimap_press_button != Some(button) {
            return false;
        }
        self.cancel_minimap_press();
        true
    }

    pub(crate) fn cancel_minimap_press(&mut self) {
        self.minimap_press_button = None;
    }

    pub(crate) fn cancel_tactical_drag(&mut self) {
        self.cancel_pointer_drag();
        self.touch_mapper.reset();
    }

    pub(crate) fn cancel_pointer_drag(&mut self) {
        self.cancel_minimap_press();
        self.selection_state.cancel_drag();
        self.formation_line.cancel();
        self.tactical_mouse.cancel_mouse_drag();
    }

    pub(crate) fn track_pause(
        &mut self,
        paused: bool,
        live_modifiers: ModifiersState,
        key: Option<(KeyCode, bool)>,
    ) {
        if self.paused_at_last_event && !paused {
            self.hotkey_modifiers = live_modifiers;
            for released in std::mem::take(&mut self.released_while_paused) {
                self.camera_scroll_keys.release(released);
                self.keys_held.remove(&released);
                if let Some(scroll) = super::hotkeys::physical_scroll_key(released) {
                    self.keys_held.remove(&scroll);
                }
                if self.type_select.owns_key(released) {
                    self.type_select.clear_held();
                }
                self.formation_line.release_key(released);
            }
        }
        self.paused_at_last_event = paused;
        if paused && let Some((code, pressed)) = key {
            if pressed {
                self.released_while_paused.remove(&code);
            } else {
                self.released_while_paused.insert(code);
            }
        }
    }

    pub(crate) fn clear_command_latches(&mut self) {
        self.formation_line.clear_key();
        self.ferry.disarm();
        self.guard_zone.disarm();

        self.queued_order_mode = crate::app::types::OrderMode::Move;
        self.touch_force_fire = false;
    }

    pub(crate) fn capture_saved_local_view(
        &self,
        simulation: &crate::sim::world::Simulation,
        rules: &crate::rules::ruleset::RuleSet,
        sidebar: &crate::ui::sidebar::gadget_flash::SidebarGadgetState,
    ) -> Result<SavedLocalView, SavedLocalViewError> {
        let (order, pending) = crate::app::input::dispatch::selection_order_for_world(
            simulation,
            Some(rules),
            &self.selection_order,
            self.selection_order_pending,
            &[],
        );
        let alive = |id: &u64| simulation.entities().get(*id).is_some();
        let targeting = self.targeting_mode.as_ref().map(|mode| match mode {
            crate::app::types::TargetingMode::BuildingPlacement(target) => {
                SavedTargeting::BuildingPlacement {
                    type_id: target.type_id.clone(),
                    product_id: target.product_id.filter(alive),
                    owner: simulation.interner().resolve(target.owner).to_owned(),
                }
            }
            crate::app::types::TargetingMode::SuperWeapon(name) => {
                SavedTargeting::SuperWeapon(name.clone())
            }
        });
        SavedLocalView::new(
            self.view_bookmarks.saved_cells(),
            order,
            pending,
            self.follow_target.filter(alive),
            SavedCursorModes {
                repair: sidebar.repair_mode_on,
                sell: sidebar.sell_mode_on,

                planning: false,
                targeting,
                command_bar_closed: sidebar.command_bar_closed,
                foundation: self.foundation_latch.saved(),
            },
        )
    }
}

#[cfg(all(test, tests_app_input_d_z))]
#[path = "pointer_resolution_tests.rs"]
mod pointer_resolution_tests;

#[cfg(all(test, tests_app_input_d_z))]
#[path = "saved_local_view_tests.rs"]
mod saved_local_view_tests;

#[cfg(all(test, tests_app_input_d_z))]
#[path = "house_cheer_tests.rs"]
mod house_cheer_tests;

#[cfg(all(test, tests_app_input_d_z))]
#[path = "house_cheer_retail_tests.rs"]
mod house_cheer_retail_tests;

#[cfg(all(test, tests_app_input_d_z))]
mod double_click_tests {
    use super::*;

    #[test]
    fn right_click_orders_double_click_pairs_quick_same_spot_selection_clicks_only() {
        let mut input = MatchInputState::new(Default::default());
        let start: jimao_gui::UiMs = 1_000;
        let point = (120, 80);
        let shortly = |millis| start + millis;
        assert!(!input.note_tactical_selection_click(false, start, point));
        assert!(!input.note_tactical_selection_click(false, shortly(5), point));
        assert!(!input.note_tactical_selection_click(true, start, point));
        assert!(input.note_tactical_selection_click(true, shortly(5), point));
        assert!(!input.note_tactical_selection_click(true, shortly(10), point));

        assert!(!input.note_tactical_selection_click(false, shortly(15), point));
        assert!(!input.note_tactical_selection_click(true, shortly(20), point));
    }
}

#[cfg(all(test, tests_app_input_d_z))]
mod pause_resync_tests {
    use super::*;

    #[test]
    fn keys_and_modifiers_released_while_paused_are_not_held_after_the_pause() {
        let mut input = MatchInputState::new(Default::default());
        let now = crate::util::time::Instant::now();

        input.hotkey_modifiers = ModifiersState::CONTROL;
        input.keys_held.insert(KeyCode::ArrowLeft);
        input.keys_held.insert(KeyCode::ArrowUp);
        input.type_select.press(KeyCode::KeyT, now, false);
        input.track_pause(true, ModifiersState::CONTROL, None);

        input.track_pause(
            true,
            ModifiersState::empty(),
            Some((KeyCode::ControlLeft, false)),
        );
        input.track_pause(
            true,
            ModifiersState::empty(),
            Some((KeyCode::ArrowLeft, false)),
        );
        input.track_pause(true, ModifiersState::empty(), Some((KeyCode::KeyT, false)));
        assert!(input.keys_held.contains(&KeyCode::ArrowLeft));
        assert_eq!(input.hotkey_modifiers, ModifiersState::CONTROL);

        input.track_pause(false, ModifiersState::empty(), None);
        assert!(input.hotkey_modifiers.is_empty());
        assert!(!input.keys_held.contains(&KeyCode::ArrowLeft));
        assert!(!input.type_select.held());
        assert!(
            input.keys_held.contains(&KeyCode::ArrowUp),
            "a key still down keeps scrolling"
        );
    }
}

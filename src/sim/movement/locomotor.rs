use crate::rules::locomotor_type::{LocomotorKind, MovementZone, SpeedType};
use crate::rules::object_type::ObjectType;
use crate::sim::movement::locomotion::piggyback::{
    self, LocomotorRuntimePayload, StashedLocomotor,
};
use crate::sim::movement::slope_transition::SlopeTransitionState;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum MovementLayer {

    Ground,

    Bridge,

    Air,

    Underground,
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum AirMovePhase {

    Landed,

    Ascending,

    Cruising,

    Descending,
}

pub(crate) struct LocomotorHashFields<'a> {
    pub(crate) kind: LocomotorKind,
    pub(crate) powered: bool,
    pub(crate) piggyback: Option<&'a LocomotorState>,
    pub(crate) runtime_payload: &'a LocomotorRuntimePayload,
    pub(crate) layer: MovementLayer,
    pub(crate) balloon_hover: bool,
    pub(crate) speed_type: SpeedType,
    pub(crate) movement_zone: MovementZone,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LocomotorState {

    kind: LocomotorKind,

    powered: bool,

    #[serde(default)]
    piggyback: Option<StashedLocomotor>,

    runtime_payload: LocomotorRuntimePayload,

    layer: MovementLayer,

    balloon_hover: bool,

    speed_type: SpeedType,

    movement_zone: MovementZone,
}

impl LocomotorState {

    pub fn from_object_type(obj: &ObjectType, binary_frame: u32) -> Self {
        let kind: LocomotorKind = obj.locomotor;
        let mut state = Self::constructed(
            kind,
            Self::spawn_layer(kind),
            binary_frame,
            obj.balloon_hover,
            obj.speed_type,
            obj.movement_zone,
        );
        state.link_to_object(obj, None);
        state
    }

    pub(crate) fn change_type_binding(
        &mut self,
        old_type_kind: LocomotorKind,
        object: &ObjectType,
        frame: u32,
    ) {
        if old_type_kind != object.locomotor {
            let mut replacement = Self::from_object_type(object, frame);

            replacement.layer = self.layer;
            *self = replacement;
        }
    }

    pub(crate) fn rebind_type_caches(&mut self, object: &ObjectType) {
        self.balloon_hover = object.balloon_hover;
        self.speed_type = object.speed_type;
        self.movement_zone = object.movement_zone;
        if let Some(saved) = self.piggyback.as_mut() {
            saved.rebind_type_caches(object);
        }
    }

    fn link_to_object(
        &mut self,
        obj: &ObjectType,
        jumpjet_params: Option<&crate::rules::jumpjet_params::JumpjetParams>,
    ) {
        match &mut self.runtime_payload {
            LocomotorRuntimePayload::Jumpjet(runtime) => {
                runtime.link(jumpjet_params.unwrap_or(&obj.jumpjet_params))
            }
            LocomotorRuntimePayload::Hover(runtime) => runtime.link(obj.turret_rot),
            LocomotorRuntimePayload::Fly(runtime) => runtime.link(
                obj.category == crate::rules::object_type::ObjectCategory::Aircraft
                    && obj.airport_bound,
            ),
            _ => {}
        }
    }

    fn constructed(
        kind: LocomotorKind,
        layer: MovementLayer,
        binary_frame: u32,
        balloon_hover: bool,
        speed_type: SpeedType,
        movement_zone: MovementZone,
    ) -> Self {
        Self {
            kind,
            powered: true,
            piggyback: None,
            runtime_payload: LocomotorRuntimePayload::for_kind(kind, binary_frame),
            layer,
            balloon_hover,
            speed_type,
            movement_zone,
        }
    }

    fn spawn_layer(kind: LocomotorKind) -> MovementLayer {
        match kind {
            LocomotorKind::Drive
            | LocomotorKind::Walk
            | LocomotorKind::Mech
            | LocomotorKind::Hover
            | LocomotorKind::Ship
            | LocomotorKind::Teleport
            | LocomotorKind::Tunnel => MovementLayer::Ground,
            LocomotorKind::Fly | LocomotorKind::Jumpjet | LocomotorKind::Rocket => {
                MovementLayer::Air
            }
        }
    }

    pub(crate) fn fresh_linked(&self, kind: LocomotorKind, binary_frame: u32) -> Self {
        Self::constructed(
            kind,
            self.layer,
            binary_frame,
            self.balloon_hover,
            self.speed_type,
            self.movement_zone,
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test_kind(kind: LocomotorKind) -> Self {
        Self::for_test_kind_at_frame(kind, 0)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test_kind_at_frame(kind: LocomotorKind, binary_frame: u32) -> Self {
        Self::constructed(
            kind,
            Self::spawn_layer(kind),
            binary_frame,
            false,
            SpeedType::Track,
            MovementZone::Normal,
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn is_ground_mover(&self) -> bool {
        matches!(
            self.kind,
            LocomotorKind::Drive
                | LocomotorKind::Walk
                | LocomotorKind::Mech
                | LocomotorKind::Hover
                | LocomotorKind::Ship
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn is_air_mover(&self) -> bool {
        matches!(
            self.kind,
            LocomotorKind::Fly | LocomotorKind::Jumpjet | LocomotorKind::Rocket
        )
    }

    pub(crate) fn fly_runtime(&self) -> Option<&super::fly_height::FlyRuntime> {
        match (self.kind, &self.runtime_payload) {
            (LocomotorKind::Fly, LocomotorRuntimePayload::Fly(state)) => Some(state),
            _ => None,
        }
    }

    pub fn current_fly_speed(&self) -> Option<crate::util::native_x87::NativeF64Bits> {
        self.fly_runtime().map(|state| state.current_speed())
    }

    pub fn fly_phase_callbacks(&self) -> Option<(bool, bool)> {
        self.fly_runtime()
            .map(|state| (state.taking_off(), state.landing()))
    }

    pub(crate) fn fly_runtime_mut(&mut self) -> Option<&mut super::fly_height::FlyRuntime> {
        match (self.kind, &mut self.runtime_payload) {
            (LocomotorKind::Fly, LocomotorRuntimePayload::Fly(state)) => Some(state),
            _ => None,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_current_fly_speed_for_test(&mut self, speed: crate::util::fixed_math::SimFixed) {
        if let Some(state) = self.fly_runtime_mut() {
            state.set_current_speed_for_test(speed);
        }
    }

    pub fn rocket_runtime(&self) -> Option<&super::rocket_movement::RocketRuntime> {
        match (self.kind, &self.runtime_payload) {
            (LocomotorKind::Rocket, LocomotorRuntimePayload::Rocket(state)) => Some(state),
            _ => None,
        }
    }

    pub fn rocket_runtime_mut(&mut self) -> Option<&mut super::rocket_movement::RocketRuntime> {
        match (self.kind, &mut self.runtime_payload) {
            (LocomotorKind::Rocket, LocomotorRuntimePayload::Rocket(state)) => Some(state),
            _ => None,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn fly_target_height(&self) -> i32 {
        self.fly_runtime().map_or(0, |state| state.target_height())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_fly_target_height(&mut self, height: i32) {
        if let Some(state) = self.fly_runtime_mut() {
            state.set_flight_level(height);
        }
    }

    pub(crate) fn begin_fly_takeoff(&mut self, flight_level: i32) {
        if let Some(state) = self.fly_runtime_mut() {
            state.begin_takeoff(flight_level);
        }
    }

    pub(crate) fn begin_fly_landing(&mut self) {
        if let Some(state) = self.fly_runtime_mut() {
            state.begin_landing();
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn air_phase(&self, height: i32) -> AirMovePhase {
        self.fly_runtime()
            .map_or(AirMovePhase::Landed, |state| state.mission_phase(height))
    }

    pub fn is_overridden(&self) -> bool {
        self.piggyback.is_some()
    }

    pub fn active_kind(&self) -> LocomotorKind {
        self.kind
    }

    pub fn step_head(&self) -> Option<crate::sim::components::DriveCoord> {
        match (self.kind, &self.runtime_payload) {
            (LocomotorKind::Walk | LocomotorKind::Mech, LocomotorRuntimePayload::Walk(state)) => {
                state.head()
            }
            (LocomotorKind::Hover, LocomotorRuntimePayload::Hover(runtime)) => runtime.head(),
            _ => None,
        }
    }

    pub(crate) fn set_step_head(&mut self, head: Option<crate::sim::components::DriveCoord>) {

        if let (LocomotorKind::Walk | LocomotorKind::Mech, LocomotorRuntimePayload::Walk(state)) =
            (self.kind, &mut self.runtime_payload)
        {
            state.store_head(head);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_step_head_for_test(&mut self, head: Option<crate::sim::components::DriveCoord>) {
        self.set_step_head(head);
    }

    pub(crate) fn hover_runtime(&self) -> Option<&super::hover::HoverRuntime> {
        match (self.kind, &self.runtime_payload) {
            (LocomotorKind::Hover, LocomotorRuntimePayload::Hover(runtime)) => Some(runtime),
            _ => None,
        }
    }

    pub(crate) fn hover_runtime_mut(&mut self) -> Option<&mut super::hover::HoverRuntime> {
        match (self.kind, &mut self.runtime_payload) {
            (LocomotorKind::Hover, LocomotorRuntimePayload::Hover(runtime)) => Some(runtime),
            _ => None,
        }
    }

    pub fn tunnel_runtime(&self) -> Option<&super::tunnel_movement::TunnelRuntime> {
        match (self.kind, &self.runtime_payload) {
            (LocomotorKind::Tunnel, LocomotorRuntimePayload::Tunnel(runtime)) => Some(runtime),
            _ => None,
        }
    }

    pub(crate) fn tunnel_runtime_mut(
        &mut self,
    ) -> Option<&mut super::tunnel_movement::TunnelRuntime> {
        match (self.kind, &mut self.runtime_payload) {
            (LocomotorKind::Tunnel, LocomotorRuntimePayload::Tunnel(runtime)) => Some(runtime),
            _ => None,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_tunnel_runtime_for_test(&mut self, runtime: super::tunnel_movement::TunnelRuntime) {
        self.runtime_payload = LocomotorRuntimePayload::Tunnel(runtime);
    }

    pub(crate) fn teleport_runtime(&self) -> Option<&super::teleport_movement::TeleportRuntime> {
        match (self.kind, &self.runtime_payload) {
            (LocomotorKind::Teleport, LocomotorRuntimePayload::Teleport(runtime)) => Some(runtime),
            _ => None,
        }
    }

    pub(crate) fn teleport_runtime_mut(
        &mut self,
    ) -> Option<&mut super::teleport_movement::TeleportRuntime> {
        match (self.kind, &mut self.runtime_payload) {
            (LocomotorKind::Teleport, LocomotorRuntimePayload::Teleport(runtime)) => Some(runtime),
            _ => None,
        }
    }

    pub(crate) fn warp_teleport(&self) -> Option<&super::teleport_movement::TeleportRuntime> {
        self.teleport_runtime()
            .filter(|runtime| runtime.chrono().is_some())
            .or_else(|| self.piggyback.as_deref()?.warp_teleport())
    }

    pub(crate) fn warp_teleport_mut(
        &mut self,
    ) -> Option<&mut super::teleport_movement::TeleportRuntime> {
        if self
            .teleport_runtime()
            .is_some_and(|runtime| runtime.chrono().is_some())
        {
            return self.teleport_runtime_mut();
        }
        self.piggyback.as_mut()?.warp_teleport_mut()
    }

    pub(crate) fn teleport_process_stop(&mut self) {
        if let Some(runtime) = self.teleport_runtime_mut() {
            runtime.stop();
        } else if let Some(stash) = self.piggyback.as_mut() {
            stash.teleport_process_stop();
        }
    }

    pub(crate) fn teleport_effect_state(&self) -> Option<&super::teleport_movement::TeleportState> {
        self.teleport_runtime()
            .and_then(super::teleport_movement::TeleportRuntime::warp)
            .or_else(|| self.piggyback.as_ref()?.teleport_effect_state())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn has_teleport_instance(&self) -> bool {
        self.teleport_runtime().is_some()
            || self
                .piggyback
                .as_ref()
                .is_some_and(|l| l.has_teleport_instance())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn teleport_instance_for_test_mut(
        &mut self,
    ) -> Option<&mut super::teleport_movement::TeleportRuntime> {
        if self.kind == LocomotorKind::Teleport {
            return self.teleport_runtime_mut();
        }
        self.piggyback
            .as_mut()?
            .suspended_mut_for_test()
            .teleport_instance_for_test_mut()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn walk_destination_cell(&self) -> Option<(u16, u16)> {
        self.walk_destination()
            .map(|c| ((c.x / 256) as u16, (c.y / 256) as u16))
    }

    pub fn walk_destination(&self) -> Option<crate::sim::components::DriveCoord> {
        match (self.kind, &self.runtime_payload) {
            (LocomotorKind::Walk | LocomotorKind::Mech, LocomotorRuntimePayload::Walk(state)) => {
                state.destination()
            }
            _ => None,
        }
    }

    pub fn jumpjet_runtime(&self) -> Option<&super::jumpjet_movement::JumpjetRuntime> {
        match (self.active_kind(), &self.runtime_payload) {
            (LocomotorKind::Jumpjet, LocomotorRuntimePayload::Jumpjet(state)) => Some(state),
            _ => None,
        }
    }

    pub(crate) fn jumpjet_runtime_mut(
        &mut self,
    ) -> Option<&mut super::jumpjet_movement::JumpjetRuntime> {
        match (self.kind, &mut self.runtime_payload) {
            (LocomotorKind::Jumpjet, LocomotorRuntimePayload::Jumpjet(state)) => Some(state),
            _ => None,
        }
    }

    pub(in crate::sim::movement) fn walk_runtime_mut(
        &mut self,
    ) -> Option<&mut piggyback::WalkRuntime> {
        match (self.kind, &mut self.runtime_payload) {
            (LocomotorKind::Walk, LocomotorRuntimePayload::Walk(state)) => Some(state),
            _ => None,
        }
    }

    pub fn walk_is_moving(&self) -> Option<bool> {
        match (self.kind, &self.runtime_payload) {
            (LocomotorKind::Walk | LocomotorKind::Mech, LocomotorRuntimePayload::Walk(state)) => {
                Some(state.moving())
            }
            _ => None,
        }
    }

    pub(crate) fn set_walk_destination(
        &mut self,
        coord: Option<crate::sim::components::DriveCoord>,
    ) {
        if let (LocomotorKind::Walk | LocomotorKind::Mech, LocomotorRuntimePayload::Walk(state)) =
            (self.kind, &mut self.runtime_payload)
        {
            state.assign_destination(coord);
        }
    }

    pub(crate) fn walk_animation_moving(&self) -> Option<bool> {
        match (self.kind, &self.runtime_payload) {
            (LocomotorKind::Walk, LocomotorRuntimePayload::Walk(state)) => {
                Some(state.animation_moving())
            }
            _ => None,
        }
    }

    pub(crate) fn begin_walk_motion(&mut self) {
        if let Some(state) = self.walk_runtime_mut() {
            state.begin_motion();
        }
    }

    pub(crate) fn stop_movement_animation(&mut self) {
        if let (LocomotorKind::Walk, LocomotorRuntimePayload::Walk(state)) =
            (self.kind, &mut self.runtime_payload)
        {
            state.stop_movement_animation();
        }
    }

    pub(super) fn mech_move_to(&mut self, coord: crate::sim::components::DriveCoord) {
        if let (LocomotorKind::Mech, LocomotorRuntimePayload::Walk(state)) =
            (self.kind, &mut self.runtime_payload)
        {
            state.mech_move_to(coord);
        }
    }

    pub(crate) fn stop_walk(&mut self) -> bool {
        match (self.kind, &mut self.runtime_payload) {
            (LocomotorKind::Walk, LocomotorRuntimePayload::Walk(state)) => state.stop(),
            (LocomotorKind::Mech, LocomotorRuntimePayload::Walk(state)) => {

                state.assign_destination(None);
                false
            }
            _ => false,
        }
    }

    pub(crate) fn walk_lock(&mut self) {
        if let (LocomotorKind::Walk, LocomotorRuntimePayload::Walk(state)) =
            (self.kind, &mut self.runtime_payload)
        {
            state.lock();
        }
    }

    pub(crate) fn active_slope_transition(&self) -> Option<&SlopeTransitionState> {
        match (self.active_kind(), &self.runtime_payload) {
            (LocomotorKind::Drive, LocomotorRuntimePayload::Drive(state)) => Some(state.slope()),
            (LocomotorKind::Ship, LocomotorRuntimePayload::Ship(state)) => Some(state.slope()),
            _ => None,
        }
    }

    pub fn active_slope_transition_mut(&mut self) -> Option<&mut SlopeTransitionState> {
        match (self.kind, &mut self.runtime_payload) {
            (LocomotorKind::Drive, LocomotorRuntimePayload::Drive(state)) => {
                Some(state.slope_mut())
            }
            (LocomotorKind::Ship, LocomotorRuntimePayload::Ship(state)) => Some(state.slope_mut()),
            _ => None,
        }
    }

    pub fn effective_kind(&self) -> LocomotorKind {
        self.piggyback
            .as_deref()
            .map_or(self.kind, LocomotorState::effective_kind)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn is_primary_active(&self) -> bool {
        self.piggyback.is_none()
    }

    pub fn begin_piggyback(&mut self, kind: LocomotorKind, binary_frame: u32) -> bool {
        let incoming = self.fresh_linked(kind, binary_frame);
        piggyback::begin_with(self, Some(incoming)) == piggyback::BeginOutcome::Installed
    }

    pub(crate) fn begin_piggyback_linked(
        &mut self,
        kind: LocomotorKind,
        obj: &ObjectType,
        binary_frame: u32,
        jumpjet_params: Option<&crate::rules::jumpjet_params::JumpjetParams>,
    ) -> bool {
        let installed = self.begin_piggyback(kind, binary_frame);
        if installed {
            self.link_to_object(obj, jumpjet_params);
        }
        installed
    }

    pub fn end_piggyback(&mut self) -> Option<LocomotorState> {
        let stashed = self.piggyback.take()?;
        let released = std::mem::replace(self, stashed.into_active());
        self.layer = released.layer;
        Some(released)
    }

    pub fn power_on(&mut self) {
        self.powered = true;
    }

    pub fn power_off(&mut self) {
        self.powered = false;
    }

    pub fn is_powered(&self) -> bool {
        self.powered
    }

    pub(crate) fn hash_fields(&self) -> LocomotorHashFields<'_> {
        let Self {
            kind,
            powered,
            piggyback,
            runtime_payload,
            layer,
            balloon_hover,
            speed_type,
            movement_zone,
        } = self;
        LocomotorHashFields {
            kind: *kind,
            powered: *powered,
            piggyback: piggyback.as_deref(),
            runtime_payload,
            layer: *layer,
            balloon_hover: *balloon_hover,
            speed_type: *speed_type,
            movement_zone: *movement_zone,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_powered_for_test(&mut self, powered: bool) {
        self.powered = powered;
    }

    pub(crate) fn piggyback(&self) -> &Option<StashedLocomotor> {
        &self.piggyback
    }

    pub(crate) fn piggyback_mut(&mut self) -> Option<&mut StashedLocomotor> {
        self.piggyback.as_mut()
    }

    pub(in crate::sim::movement) fn suspend_beneath(&mut self, incoming: LocomotorState) {
        let displaced = std::mem::replace(self, incoming);
        self.piggyback = Some(StashedLocomotor::new(displaced));
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_piggyback_for_test(&mut self, piggyback: Option<StashedLocomotor>) {
        self.piggyback = piggyback;
    }

    pub(crate) fn runtime_payload(&self) -> &LocomotorRuntimePayload {
        &self.runtime_payload
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn runtime_payload_mut(&mut self) -> &mut LocomotorRuntimePayload {
        &mut self.runtime_payload
    }

    pub(crate) fn drive_runtime_mut(
        &mut self,
    ) -> Option<&mut super::drive_locomotion::DriveRuntime> {
        match (self.kind, &mut self.runtime_payload) {
            (LocomotorKind::Drive, LocomotorRuntimePayload::Drive(state)) => Some(state),
            _ => None,
        }
    }

    pub(crate) fn ship_runtime_mut(&mut self) -> Option<&mut super::drive_locomotion::ShipRuntime> {
        match (self.kind, &mut self.runtime_payload) {
            (LocomotorKind::Ship, LocomotorRuntimePayload::Ship(state)) => Some(state),
            _ => None,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_runtime_payload_for_test(&mut self, payload: LocomotorRuntimePayload) {
        self.runtime_payload = payload;
    }

    pub(crate) fn layer(&self) -> MovementLayer {
        if self
            .tunnel_runtime()
            .is_some_and(super::tunnel_movement::TunnelRuntime::underground)
        {
            return MovementLayer::Underground;
        }
        self.layer
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_layer_for_test(&mut self, layer: MovementLayer) {
        self.layer = layer;
    }

    pub(crate) fn store_ground_layer(&mut self, on_bridge: bool) {
        self.layer = if on_bridge {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        };
    }

    pub(crate) fn balloon_hover(&self) -> bool {
        self.balloon_hover
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_balloon_hover_for_test(&mut self, balloon_hover: bool) {
        self.balloon_hover = balloon_hover;
    }

    pub fn speed_type(&self) -> SpeedType {
        self.speed_type
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_speed_type_for_test(&mut self, speed_type: SpeedType) {
        self.speed_type = speed_type;
    }

    pub(crate) fn movement_zone(&self) -> MovementZone {
        self.movement_zone
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_movement_zone_for_test(&mut self, movement_zone: MovementZone) {
        self.movement_zone = movement_zone;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_kind_for_test(&mut self, kind: LocomotorKind) {
        self.kind = kind;
    }
}

#[cfg(all(test, tests_sim_movement))]
#[path = "locomotor_tests.rs"]
mod locomotor_tests;

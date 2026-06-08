use std::ops::Deref;

use crate::rules::locomotor_type::LocomotorKind;

use super::super::drive_locomotion::{DriveRuntime, ShipRuntime, TrackStateMutation};
use super::super::locomotor::LocomotorState;
use super::super::track_process::TrackFamily;

#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WalkRuntime {
    head: Option<crate::sim::components::DriveCoord>,
    destination: Option<crate::sim::components::DriveCoord>,

    moving: bool,

    animation_moving: bool,

    #[serde(skip)]
    in_process: bool,
}

impl std::hash::Hash for WalkRuntime {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.head.hash(state);
        self.destination.hash(state);
        self.moving.hash(state);
        self.animation_moving.hash(state);
    }
}

impl WalkRuntime {

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn for_test(
        head: Option<crate::sim::components::DriveCoord>,
        destination: Option<crate::sim::components::DriveCoord>,
        moving: bool,
        animation_moving: bool,
    ) -> Self {
        Self {
            head,
            destination,
            moving,
            animation_moving,
            in_process: false,
        }
    }

    pub(crate) const fn head(&self) -> Option<crate::sim::components::DriveCoord> {
        self.head
    }

    pub(crate) fn store_head(&mut self, head: Option<crate::sim::components::DriveCoord>) {
        self.head = head;
    }

    pub(crate) const fn destination(&self) -> Option<crate::sim::components::DriveCoord> {
        self.destination
    }

    pub(crate) fn assign_destination(&mut self, coord: Option<crate::sim::components::DriveCoord>) {
        self.destination = coord.filter(|c| c.x != 0 || c.y != 0 || c.z != 0);
        if self.destination.is_some() {
            self.moving = true;
        } else if self.head.is_none() {
            self.moving = false;
        }
    }

    pub(crate) fn mech_move_to(&mut self, coord: crate::sim::components::DriveCoord) {
        self.assign_destination(Some(coord));
        self.moving = true;
    }

    pub(crate) fn stop(&mut self) -> bool {
        self.assign_destination(None);
        if self.head.is_none() {
            self.animation_moving = false;
            return true;
        }
        false
    }

    pub(crate) fn lock(&mut self) {
        self.destination = None;
        self.head = None;
    }

    pub(crate) const fn moving(&self) -> bool {
        self.moving
    }

    pub(crate) const fn animation_moving(&self) -> bool {
        self.animation_moving
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_head_for_test(&mut self, head: Option<crate::sim::components::DriveCoord>) {
        self.head = head;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_destination_for_test(
        &mut self,
        destination: Option<crate::sim::components::DriveCoord>,
    ) {
        self.destination = destination;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_moving_for_test(&mut self, moving: bool) {
        self.moving = moving;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_animation_moving_for_test(&mut self, animation_moving: bool) {
        self.animation_moving = animation_moving;
    }

    pub(crate) fn begin_motion(&mut self) {
        if self.head.is_some() {
            self.animation_moving = true;
        }
    }

    pub(crate) fn stop_movement_animation(&mut self) {
        self.animation_moving = false;
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum LocomotorRuntimePayload {
    Drive(DriveRuntime),
    Walk(WalkRuntime),
    Teleport(super::super::teleport_movement::TeleportRuntime),
    Rocket(super::super::rocket_movement::RocketRuntime),
    Hover(super::super::hover::HoverRuntime),
    Ship(ShipRuntime),
    Fly(super::super::fly_height::FlyRuntime),
    Jumpjet(super::super::jumpjet_movement::JumpjetRuntime),
    Tunnel(super::super::tunnel_movement::TunnelRuntime),
}

impl LocomotorRuntimePayload {
    pub(crate) fn for_kind(kind: LocomotorKind, binary_frame: u32) -> Self {
        match kind {
            LocomotorKind::Drive => Self::Drive(DriveRuntime::at_binary_frame(binary_frame)),
            LocomotorKind::Walk | LocomotorKind::Mech => Self::Walk(WalkRuntime::default()),
            LocomotorKind::Teleport => Self::Teleport(Default::default()),
            LocomotorKind::Rocket => Self::Rocket(
                super::super::rocket_movement::RocketRuntime::constructed(binary_frame),
            ),
            LocomotorKind::Hover => Self::Hover(Default::default()),
            LocomotorKind::Ship => Self::Ship(ShipRuntime::at_binary_frame(binary_frame)),
            LocomotorKind::Fly => Self::Fly(Default::default()),
            LocomotorKind::Jumpjet => Self::Jumpjet(Default::default()),
            LocomotorKind::Tunnel => Self::Tunnel(
                super::super::tunnel_movement::TunnelRuntime::constructed(binary_frame),
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StashedLocomotor(Box<LocomotorState>);

impl Deref for StashedLocomotor {
    type Target = LocomotorState;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl StashedLocomotor {

    pub(in crate::sim::movement) fn new(displaced: LocomotorState) -> Self {
        Self(Box::new(displaced))
    }

    pub(in crate::sim::movement) fn into_active(self) -> LocomotorState {
        *self.0
    }

    pub(in crate::sim::movement) fn rebind_type_caches(
        &mut self,
        object: &crate::rules::object_type::ObjectType,
    ) {
        self.0.rebind_type_caches(object);
    }

    pub(in crate::sim::movement) fn apply_track_state_mutation(
        &mut self,
        family: TrackFamily,
        mutation: TrackStateMutation,
    ) -> bool {
        self.0.apply_track_state_mutation(family, mutation)
    }

    pub(in crate::sim::movement) fn warp_teleport_mut(
        &mut self,
    ) -> Option<&mut super::super::teleport_movement::TeleportRuntime> {
        self.0.warp_teleport_mut()
    }

    pub(in crate::sim::movement) fn teleport_process_stop(&mut self) {
        self.0.teleport_process_stop();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::sim::movement) fn install_drive_state_for_test(
        &mut self,
        retained: Option<super::super::drive_locomotion::DriveLocomotionRuntime>,
    ) -> bool {
        self.0.install_drive_state_for_test(retained)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::sim::movement) fn install_ship_state_for_test(
        &mut self,
        retained: Option<super::super::drive_locomotion::ShipLocomotionRuntime>,
    ) -> bool {
        self.0.install_ship_state_for_test(retained)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn suspended_mut_for_test(&mut self) -> &mut LocomotorState {
        &mut self.0
    }
}

impl LocomotorState {

    pub(in crate::sim::movement) fn walk_can_end(&self) -> bool {
        self.piggyback().is_some()
            && matches!(self.runtime_payload(), LocomotorRuntimePayload::Walk(walk)
                if !walk.moving && !walk.in_process)
    }

    pub(crate) fn set_walk_processing(&mut self, processing: bool) {

        let mut loco = self;
        loop {
            if let Some(walk) = loco.walk_runtime_mut()
                && (processing || walk.in_process)
            {
                walk.in_process = processing;
                return;
            }
            let Some(stashed) = loco.piggyback_mut() else {
                return;
            };
            loco = &mut stashed.0;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BeginOutcome {
    Installed,
    RefusedNull,
    RefusedNested,
}

pub(in crate::sim::movement) fn begin_with(
    state: &mut LocomotorState,
    incoming: Option<LocomotorState>,
) -> BeginOutcome {
    let Some(incoming) = incoming else {
        return BeginOutcome::RefusedNull;
    };
    if incoming.is_overridden() {
        return BeginOutcome::RefusedNested;
    }
    state.suspend_beneath(incoming);
    BeginOutcome::Installed
}

#[cfg(any(test, feature = "test-support"))]
pub fn suspend_effect_for_test(
    active: LocomotorState,
    mut effect: LocomotorState,
) -> LocomotorState {
    assert!(active.piggyback().is_none(), "fixture already has a stash");
    assert_eq!(
        begin_with(&mut effect, Some(active)),
        BeginOutcome::Installed
    );
    effect
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;
    use crate::rules::locomotor_type::SpeedType;
    use crate::sim::movement::locomotor::MovementLayer;

    fn teleporter() -> LocomotorState {
        LocomotorState::for_test_kind(LocomotorKind::Teleport)
    }

    #[test]
    fn begin_chains_over_a_stash_and_end_peels_one_object() {
        let mut state = teleporter();
        assert_eq!(begin_with(&mut state, None), BeginOutcome::RefusedNull);
        let mut occupied = LocomotorState::for_test_kind(LocomotorKind::Ship);
        assert!(occupied.begin_piggyback(LocomotorKind::Drive, 0));
        let before = state.clone();
        assert_eq!(
            begin_with(&mut state, Some(occupied)),
            BeginOutcome::RefusedNested
        );
        assert_eq!(state, before);

        assert!(state.begin_piggyback(LocomotorKind::Drive, 0));
        let driving = state.clone();
        assert!(state.begin_piggyback(LocomotorKind::Teleport, 0));
        assert_eq!(state.active_kind(), LocomotorKind::Teleport);
        assert_eq!(state.piggyback().as_deref(), Some(&driving));
        assert_eq!(state.effective_kind(), LocomotorKind::Teleport);

        let released = state.end_piggyback().expect("the Teleport");
        assert_eq!(released.active_kind(), LocomotorKind::Teleport);
        assert_eq!(state, driving);
        let released = state.end_piggyback().expect("the Drive");
        assert_eq!(released.active_kind(), LocomotorKind::Drive);
        assert_eq!(state, before);
        assert!(state.end_piggyback().is_none());
    }

    #[test]
    fn begin_and_end_transfer_the_complete_object() {
        let mut state = teleporter();
        state.set_speed_type_for_test(SpeedType::Wheel);
        state.power_off();
        let before = state.clone();

        assert!(state.begin_piggyback(LocomotorKind::Drive, 0));
        assert_eq!(state.active_kind(), LocomotorKind::Drive);
        assert_eq!(state.effective_kind(), LocomotorKind::Teleport);

        assert!(state.is_powered());
        assert_eq!(state.speed_type(), SpeedType::Wheel);
        assert_eq!(state.piggyback().as_deref(), Some(&before));

        state.power_off();
        let released = state.end_piggyback().expect("suspended object");
        assert_eq!(released.active_kind(), LocomotorKind::Drive);
        assert!(!released.is_powered());
        assert_eq!(state, before);
        assert_eq!(state.effective_kind(), LocomotorKind::Teleport);
    }

    #[test]
    fn begin_and_end_keep_the_foot_layer() {
        let mut state = teleporter();
        state.set_layer_for_test(MovementLayer::Bridge);

        assert!(state.begin_piggyback(LocomotorKind::Drive, 0));
        assert_eq!(state.layer(), MovementLayer::Bridge);

        state.set_layer_for_test(MovementLayer::Ground);
        let released = state.end_piggyback().expect("suspended object");
        assert_eq!(released.layer(), MovementLayer::Ground);
        assert_eq!(state.active_kind(), LocomotorKind::Teleport);
        assert_eq!(state.layer(), MovementLayer::Ground);
    }

    #[test]
    fn piggyback_restores_complete_typed_special_payload() {
        let mut hover = super::super::super::hover::HoverRuntime::default();
        hover.set_head(Some(crate::sim::components::DriveCoord::cell(4, 5, 0)));
        let mut state = LocomotorState::for_test_kind(LocomotorKind::Hover);
        state.set_runtime_payload_for_test(LocomotorRuntimePayload::Hover(hover.clone()));

        assert!(state.begin_piggyback(LocomotorKind::Drive, 0));
        assert_eq!(
            *state.runtime_payload(),
            LocomotorRuntimePayload::for_kind(LocomotorKind::Drive, 0)
        );
        assert_eq!(
            state
                .piggyback()
                .as_deref()
                .map(|stashed| stashed.runtime_payload()),
            Some(&LocomotorRuntimePayload::Hover(hover.clone()))
        );

        assert!(state.end_piggyback().is_some());
        assert_eq!(
            *state.runtime_payload(),
            LocomotorRuntimePayload::Hover(hover)
        );
    }

    #[test]
    fn serde_round_trip_preserves_active_and_suspended_payloads() {
        let mut hover = super::super::super::hover::HoverRuntime::default();
        hover.set_head(Some(crate::sim::components::DriveCoord::cell(6, 7, 0)));
        let mut state = LocomotorState::for_test_kind(LocomotorKind::Hover);
        state.set_runtime_payload_for_test(LocomotorRuntimePayload::Hover(hover.clone()));
        assert!(state.begin_piggyback(LocomotorKind::Rocket, 0));

        let bytes = crate::util::save_codec::serialize(&state).expect("serialize locomotor");
        let loaded: LocomotorState =
            crate::util::save_codec::deserialize(&bytes).expect("load locomotor");

        assert_eq!(
            *loaded.runtime_payload(),
            LocomotorRuntimePayload::Rocket(
                super::super::super::rocket_movement::RocketRuntime::constructed(0)
            )
        );
        assert_eq!(
            loaded
                .piggyback()
                .as_deref()
                .map(|stashed| stashed.runtime_payload()),
            Some(&LocomotorRuntimePayload::Hover(hover.clone()))
        );
    }
}

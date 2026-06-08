#[cfg(test)]
use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::CellRect;
#[cfg(test)]
use crate::sim::combat::TargetKind;
#[cfg(test)]
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::InternedId;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::projectile::ProjectileTarget;

#[cfg(any(test, feature = "test-support"))]
use super::substrate::DeferredDeleteTicket;
use super::{
    FrameAdvanceError, SimSoundEvent, display_layers, techno_ai_cloak, techno_unlimbo_idle_mode,
};
use super::{FrameEffects, Simulation};
pub(crate) use discovery::install_watcher;
pub(crate) use discovery::leave_player_discovery;
pub(crate) use discovery::leave_techno_discovery;
pub(crate) use discovery::shared_owned_by_current_house;
pub(crate) use discovery::techno_discovered_by_viewer;
pub(crate) use discovery::update_techno_discovery_from_shroud;
pub(crate) use limbo::raise_factory_building_limbo;
pub(crate) use limbo::restore_factory_building_limbo;
pub(crate) use logic_objects::classify_object;
pub(crate) use logic_objects::conceal_anim;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use logic_objects::conceal_particle_system;
pub(in crate::sim::world) use logic_objects::conceal_spotlight_logic;
#[cfg(debug_assertions)]
pub(in crate::sim::world) use logic_objects::logic_membership_flag;
#[cfg(debug_assertions)]
pub(in crate::sim::world) use logic_objects::object_store_holds;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use logic_objects::register_live_object;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use logic_objects::register_open_topped_passenger;
pub(crate) use logic_objects::register_projectile;
pub(in crate::sim::world) use logic_objects::register_spotlight_logic;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use logic_objects::register_terrain_object;
pub(crate) use logic_objects::register_wave;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use logic_objects::reveal_particle_system;
pub(crate) use logic_objects::reveal_voxel_anim;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use logic_objects::unregister_live_object;
pub(crate) use logic_objects::unregister_non_entity_object;
pub(crate) use placement::base_reservation_house_index;
pub(crate) use placement::drop_as_bomb;
pub(crate) use placement::mark_entity_put_leaving_discovery;
pub(crate) use placement::unmark_entity_remove;
pub(crate) use pointer_expiry::lose_projectile_targets;
pub(crate) use pointer_expiry::notify_anim_pointer_expired;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use reveal::clear_lifecycle_test_events_for_test;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use reveal::trace_lifecycle_for_test;

mod detach;
mod discovery;
mod fly_phase;
mod limbo;
pub(crate) mod logic_objects;
mod placement;
mod pointer_expiry;
pub(crate) mod reveal;
mod uninit;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BuildingLight {
    spotlight_capable: bool,
    light: Option<u64>,
}
impl BuildingLight {
    pub(crate) fn stamp(&mut self, has_spotlight: bool) {
        self.spotlight_capable = has_spotlight;
    }
    pub(crate) const fn spotlight_capable(self) -> bool {
        self.spotlight_capable
    }
    pub(crate) const fn light(self) -> Option<u64> {
        self.light
    }
    pub(super) fn attach(&mut self, id: u64, _: crate::sim::game_entity::NameNote) {
        self.light = Some(id);
    }
    pub(super) fn take(&mut self) -> Option<u64> {
        self.light.take()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RemovalFacts {
    #[serde(default)]
    dirty_rect_eligible: bool,
    #[serde(default)]
    occupier: bool,
}

impl RemovalFacts {

    pub(crate) const fn dirty_rect_eligible(self) -> bool {
        self.dirty_rect_eligible
    }

    pub(crate) const fn occupier(self) -> bool {
        self.occupier
    }

    pub(crate) fn stamp_occupier(&mut self, occupier: bool) {
        self.occupier = occupier;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_dirty_rect_eligible_for_test(&mut self, value: bool) {
        self.dirty_rect_eligible = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_occupier_for_test(&mut self, value: bool) {
        self.occupier = value;
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TechnoDiscoveryHistory {

    owned_by_current_house: bool,

    discovered_by_current_house: bool,

    discovered_by_other_house: bool,

    #[serde(default)]
    network_human_discovery: u32,

    #[serde(default)]
    network_other_discovery: bool,
}

impl TechnoDiscoveryHistory {

    pub const fn owned_by_current_house(self) -> bool {
        self.owned_by_current_house
    }

    pub const fn discovered_by_current_house(self) -> bool {
        self.discovered_by_current_house
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn discovered_by_other_house(self) -> bool {
        self.discovered_by_other_house
    }

    fn follow_view(&mut self, owned: bool, view: u32) {
        self.owned_by_current_house = owned;
        self.discovered_by_current_house = self.network_human_discovery & view != 0;
        self.discovered_by_other_house |= self.network_human_discovery & !view != 0;
    }

    fn clear_current_discovery(&mut self) {
        self.discovered_by_current_house = false;

        self.network_human_discovery = 0;
    }

    pub(super) fn hash_network(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        b"network-discovery-v1".hash(hasher);
        self.network_human_discovery.hash(hasher);
        self.network_other_discovery.hash(hasher);
    }

    pub(crate) fn classify_owner(&mut self, owned_by_current_house: bool) {
        self.owned_by_current_house = owned_by_current_house;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_owned_by_current_house_for_test(&mut self, owned: bool) {
        self.owned_by_current_house = owned;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_discovered_by_current_house_for_test(&mut self, discovered: bool) {
        self.discovered_by_current_house = discovered;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_discovered_by_other_house_for_test(&mut self, discovered: bool) {
        self.discovered_by_other_house = discovered;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn for_test(
        owned_by_current_house: bool,
        discovered_by_current_house: bool,
        discovered_by_other_house: bool,
    ) -> Self {
        Self {
            owned_by_current_house,
            discovered_by_current_house,
            discovered_by_other_house,
            network_human_discovery: 0,
            network_other_discovery: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ObjectLifecycle {

    object_alive: bool,

    in_limbo: bool,

    cell_marked: bool,
}

impl Default for ObjectLifecycle {
    fn default() -> Self {
        Self {
            object_alive: true,
            in_limbo: true,
            cell_marked: false,
        }
    }
}

impl ObjectLifecycle {

    pub const fn cell_marked(self) -> bool {
        self.cell_marked
    }

    pub(crate) fn admit_mark_down(&mut self) -> bool {
        if self.in_limbo() || self.cell_marked {
            return false;
        }
        self.cell_marked = true;
        true
    }

    pub(crate) fn admit_mark_up(&mut self) -> bool {
        if self.in_limbo() || !self.cell_marked {
            return false;
        }
        self.cell_marked = false;
        true
    }

    pub(crate) fn replace_cell_marked(&mut self, marked: bool) -> bool {
        std::mem::replace(&mut self.cell_marked, marked)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_cell_marked_for_test(&mut self, marked: bool) {
        self.cell_marked = marked;
    }

    pub const fn object_alive(self) -> bool {
        self.object_alive
    }

    pub const fn in_limbo(self) -> bool {
        self.in_limbo
    }

    pub(crate) fn reset_constructed(&mut self) {
        self.object_alive = true;
        self.in_limbo = true;
        self.cell_marked = false;
    }

    pub(crate) fn restore_alive(&mut self) {
        self.object_alive = true;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_object_alive_for_test(&mut self, alive: bool) {
        self.object_alive = alive;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_in_limbo_for_test(&mut self, in_limbo: bool) {
        self.in_limbo = in_limbo;
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TerminalLifetime {
    dying: bool,
}

impl TerminalLifetime {

    pub const fn is_dying(self) -> bool {
        self.dying
    }

    pub(crate) fn begin(&mut self) {
        self.dying = true;
    }

    pub(crate) fn restore(&mut self) {
        self.dying = false;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_dying_for_test(&mut self, dying: bool) {
        self.dying = dying;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PointerExpiryControl {

    DetachAll,

    Uninit,
}

pub struct UninitContext<'a> {
    terrain: Option<&'a crate::map::resolved_terrain::ResolvedTerrainGrid>,
    rules: &'a RuleSet,
    requested_facing: Option<u8>,
    effects: FrameEffects<'a>,
}

impl<'a> UninitContext<'a> {

    pub const fn new(rules: &'a RuleSet) -> Self {
        Self {
            terrain: None,
            rules,
            requested_facing: None,
            effects: FrameEffects::empty(),
        }
    }

    pub fn with_effects<'b>(self, effects: &'b mut FrameEffects<'_>) -> UninitContext<'b>
    where
        'a: 'b,
    {
        UninitContext {
            terrain: self.terrain,
            rules: self.rules,
            requested_facing: self.requested_facing,
            effects: effects.reborrow(),
        }
    }

    pub(crate) fn effects(&mut self) -> &mut FrameEffects<'a> {
        &mut self.effects
    }

    pub(crate) fn reborrow(&mut self) -> UninitContext<'_> {
        UninitContext {
            terrain: self.terrain,
            rules: self.rules,
            requested_facing: self.requested_facing,
            effects: self.effects.reborrow(),
        }
    }

    pub(crate) const fn with_unlimbo_facing(self, requested_facing: Option<u8>) -> Self {
        Self {
            requested_facing,
            ..self
        }
    }

    pub(crate) fn registry(&self) -> Option<&'a crate::rules::overlay_types::OverlayTypeRegistry> {
        Some(self.rules.overlay_registry())
    }

    pub(crate) const fn terrain(
        &self,
    ) -> Option<&'a crate::map::resolved_terrain::ResolvedTerrainGrid> {
        self.terrain
    }

    pub const fn rules(&self) -> &'a RuleSet {
        self.rules
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Default for UninitContext<'static> {
    fn default() -> Self {
        Self::new(RuleSet::empty_for_test())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlacementEvidence {
    RejectedEarly,
    MarkFailed,
    MarkSucceeded,

    EvaluateMark,

    FootEntryAdmitted,
}

pub(crate) struct TargetingSweepReceipt {
    #[cfg(any(test, feature = "test-support"))]
    pub cell_detaches: Vec<crate::sim::combat::combat_aoe::CellTargetDetach>,
}

impl Simulation {

    pub(crate) fn with_object_placement_scope<R>(
        &mut self,
        operation: impl FnOnce(&mut Self) -> R,
    ) -> R {
        *self.object_placement_scope_depth = self.object_placement_scope_depth.wrapping_add(1);
        let result = operation(self);
        *self.object_placement_scope_depth = self.object_placement_scope_depth.wrapping_sub(1);
        result
    }

    pub(crate) fn object_placement_scope_active(&self) -> bool {
        object_placement_scope_active(*self.object_placement_scope_depth)
    }

    pub(crate) fn object_placement_scope_depth(&self) -> u32 {
        *self.object_placement_scope_depth
    }
}

pub(crate) fn object_placement_scope_active(object_placement_scope_depth: u32) -> bool {
    object_placement_scope_depth != 0
}

impl Simulation {

    pub(crate) fn without_object_placement_scope<R>(
        &mut self,
        operation: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let prior = std::mem::take(&mut *self.object_placement_scope_depth);
        let result = operation(self);
        *self.object_placement_scope_depth = prior;
        result
    }

    pub(crate) fn with_buildup_bypass<R>(&mut self, operation: impl FnOnce(&mut Self) -> R) -> R {
        let saved = std::mem::replace(&mut *self.buildup_bypass, true);
        let result = operation(self);
        *self.buildup_bypass = saved;
        result
    }

    pub(crate) fn buildup_bypass_active(&self) -> bool {
        *self.buildup_bypass
    }
}

pub(super) fn building_base_reservation_rect(
    rx: u16,
    ry: u16,
    foundation: &crate::rules::foundation::Foundation,
    spacing: i32,
) -> CellRect {
    let (width, height) = foundation.dimensions();
    CellRect::new(
        native_base_reservation_start(rx, spacing),
        native_base_reservation_start(ry, spacing),
        i32::from(width).wrapping_add(spacing.wrapping_mul(2)),
        i32::from(height).wrapping_add(spacing.wrapping_mul(2)),
    )
}

fn native_base_reservation_start(anchor: u16, spacing: i32) -> i32 {
    i32::from(i32::from(anchor).wrapping_sub(spacing) as i16)
}

fn packed_reservation_coord(x: i32, y: i32) -> u32 {
    u32::from(x as i16 as u16) | (u32::from(y as i16 as u16) << 16)
}

fn base_reservation_perimeter_rect(rect: CellRect) -> CellRect {
    CellRect::new(
        rect.x.wrapping_sub(1),
        rect.y.wrapping_sub(1),
        rect.width.wrapping_add(3),
        rect.height.wrapping_add(3),
    )
}

const NULL_TARGET_CELL_SENTINEL: (i16, i16) = (0, 0);

pub(crate) fn object_get_coords_cell(
    entity: &crate::sim::game_entity::GameEntity,
) -> Option<(u16, u16)> {
    let [world_x, world_y] = crate::sim::movement::ground_pose::object_center_xy(entity);
    Some((
        u16::try_from(crate::util::lepton::lepton_to_cell(world_x)).ok()?,
        u16::try_from(crate::util::lepton::lepton_to_cell(world_y)).ok()?,
    ))
}

pub(super) fn building_base_reservation_repair_rect(
    rx: u16,
    ry: u16,
    foundation_width: u16,
    foundation_height: u16,
    spacing: i32,
) -> CellRect {
    let five_times_spacing = spacing.wrapping_mul(5);
    let primary_x = native_base_reservation_start(rx, spacing);
    let primary_y = native_base_reservation_start(ry, spacing);
    CellRect::new(
        primary_x.wrapping_sub(spacing),
        primary_y.wrapping_sub(spacing),
        i32::from(foundation_width).wrapping_add(five_times_spacing),
        i32::from(foundation_height).wrapping_add(five_times_spacing),
    )
}

pub type RevealPosition = crate::sim::components::Position;

#[derive(Debug, Clone, Copy)]
pub struct RevealRequest {
    pub position: RevealPosition,
    pub placement: PlacementEvidence,

    pub logic_eligible: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevealFailure {
    MissingObject,
    RejectedEarly,
    MarkFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevealOutcome {
    Revealed {
        logic_registered: bool,
    },

    Consumed,
    AlreadyRevealed,
    Failed(RevealFailure),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConcealOutcome {
    Concealed,
    AlreadyConcealed,
    MissingOrDead,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LifecycleOutput {

    OptionsRequested,

    LatencyFudgeChanged {
        owner: InternedId,
        value: i32,
    },

    SidebarConstructionOption {
        owner: InternedId,
        type_id: InternedId,
    },

    SidebarRecalculated {
        owner: InternedId,
    },

    PlanningNodeDeleted {
        owner: InternedId,
        node_id: u64,
        next_node: Option<u64>,
    },

    PlanningAppendRefused {
        owner: InternedId,
        message: super::planning::PlanningAppendMessage,
    },

    PlanningFramePassQueued {
        owner: InternedId,
        message: super::planning::PlanningAppendMessage,
    },

    MultiplayerHouseDefeated {
        owner: InternedId,
        match_decided: bool,
    },

    ProductionBeginAttempted {
        owner: InternedId,
        category: crate::sim::production::ProductionCategory,
        naval: bool,
    },

    ProductionFactoryLinked {
        owner: InternedId,
        type_id: InternedId,
        category: crate::sim::production::ProductionCategory,
        construction_order: u64,
    },

    ProductionBuildingReady {
        owner: InternedId,
        category: crate::sim::production::ProductionCategory,
        stable_id: u64,
    },

    ProductionFactoryAbandoning {
        owner: InternedId,
        category: crate::sim::production::ProductionCategory,
        construction_order: u64,

        held_building: Option<u64>,
    },

    ProductionFactoryUnlinked {
        owner: InternedId,
        category: crate::sim::production::ProductionCategory,
        construction_order: u64,
    },

    BuildingPlacementRetry {
        owner: InternedId,
    },

    BuildingPlacementSucceeded {
        owner: InternedId,
    },

    BuildingProductionAbandoned {
        owner: InternedId,
    },

    ConstructionYardCaptured {
        owner: InternedId,
    },

    LogicVisit,

    LaserUpdate {
        frame: i32,
    },

    LaserCreated(crate::sim::combat::laser::LaserBirth),
    ElectricBoltCreated(crate::sim::combat::electric_bolt::ElectricBoltBirth),

    RadiationBeamCreated(crate::sim::combat::radiation_beam::RadiationBeamBirth),

    LineTrailConstructed {
        stable_id: u64,
        style: crate::sim::projectile::ProjectileLineTrail,
    },

    LineTrailDetached {
        stable_id: u64,
    },

    FollowReleased {
        stable_id: u64,
    },

    ObjectSelected {
        stable_id: u64,
    },

    ObjectPointerExpired {
        stable_id: u64,
    },
    DetachAttachedAnims {
        stable_id: u64,
    },
    DirtyTacticalRect {
        stable_id: u64,
    },
    ClearDrawnState {
        stable_id: u64,
    },
    ClearRedraw {
        stable_id: u64,
    },
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LifecycleTestEvent {
    RevealLimboCleared,
    RevealCoordinatesCommitted,
    MarkPut,
    UnlimboBodyFacingSnapped,
    UnlimboIdleMode,
    RawOccupationListLinked,
    HiddenOccupationEntered,
    BaseReservationMarked,
    RawOccupationMarked,
    CellMarked,
    BuildConstAppended {
        stable_id: u64,
    },
    BasePlanFilled {
        stable_id: u64,
    },
    RevealDisplayBoundary,
    LogicAppended,
    LogicMembershipSet,
    ConcealDeselected,
    ConcealDestroyNotifyBoundary {
        stable_id: u64,
        object_alive: bool,
        cell_marked: bool,
        resolvable: bool,
    },
    ConcealAlreadyLimboReturn {
        stable_id: u64,
        object_alive: bool,
        resolvable: bool,
    },
    BaseReservationCleared,
    RawOccupationListUnlinked,
    HiddenOccupationExited,
    RawOccupationCleared,
    ConcealUnmarked,
    ConcealDisplayBoundary,
    ConcealAnimBoundary,
    ConcealVocBoundary,
    ConcealLogicRemoved,
    ConcealDirtyTacticalRectBoundary,
    ConcealClearDrawnStateBoundary,
    ConcealLimboSet,
    ConcealClearRedrawBoundary,
    BreakSlot {
        slot: usize,
        target: Option<u64>,
    },
    BreakSenderCleared {
        target: u64,
    },
    BreakReceiverClassEffect {
        target: u64,
    },
    BreakReceiverCleared {
        target: u64,
    },
    UninitClassPre {
        stable_id: u64,
    },
    UninitRemovalNotifyBoundary {
        stable_id: u64,
        object_alive: bool,
        cell_marked: bool,
        resolvable: bool,
    },
    UninitRemovalListenerVisited {
        expired_id: u64,
        listener_id: u64,
        target_alive: bool,
        target_in_limbo: bool,
    },

    SmudgeExpiryBoundary {
        stable_id: u64,
        native_id: i32,
        native_cursor: u32,
        object_alive: bool,
        in_limbo: bool,
        health: i32,
        location: [i32; 3],
        pending: Vec<u64>,
        generic_objects: Vec<u64>,
        rng: [String; 3],
    },
    ProjectilePointerExpiredVisited {
        expired_id: u64,
        projectile_id: u64,
        expired_resolvable: bool,
        projectile_resolvable: bool,
        source_id: u64,
        target: ProjectileTarget,
    },
    UnfiredProjectileConstructed {
        stable_id: u64,
        native_id: i32,
        source_id: u64,
        target: ProjectileTarget,
        payload: crate::sim::projectile::ProjectilePayload,
        position: crate::sim::projectile::ProjectileCoord,
        in_logic: bool,
        in_display: bool,
    },
    TerrainExpiryBoundary {
        stable_id: u64,
        cell: (u16, u16),
        indexed: bool,
        in_logic: bool,
        live: bool,
    },
    WaveDamageReceiverSelected {
        wave_id: u64,
        target_id: u64,
        scenario_rng_state: u64,
    },

    CombatFireEffectsCommitted {
        attacker_id: u64,
        scenario_rng_state: u64,
    },
    UninitAliveCleared {
        stable_id: u64,
    },
    RecordKillBookkeeping {
        stable_id: u64,
    },
    DestroyRadioBreakCompleted {
        stable_id: u64,
    },
    DestroyDeselected {
        stable_id: u64,
    },
    DestroyNotifyBoundary {
        stable_id: u64,
    },
    BuildingNowDeadRunAway {
        building_id: u64,
        contact_id: u64,
    },

    DetachTargetingSweepVisited {
        detach_id: u64,
        listener_id: u64,
        restored: bool,
        target_cleared: bool,
    },
    PendingDeleteQueued {
        stable_id: u64,
    },

    FlyStopOrdered {
        id: u64,
        order: super::fly_orders::FlyStopOrder,
    },
    BinaryFrameCommitted,
    PendingDeleteDrainStarted,
    DeferredDeleteSelected {
        ticket: DeferredDeleteTicket,
    },
    FinalizedCommon {
        stable_id: u64,
    },
}

impl crate::sim::world::ObjectSubstrate {

    pub(crate) fn conceal_particle(&mut self, stable_id: u64) {
        self.display.remove(stable_id);
    }

    pub(crate) fn begin_receiver_kill_record(&mut self, id: u64) {
        if let Some(entity) = self.entities.get_mut(id) {
            debug_assert_eq!(entity.health.current(), 0);
            entity.seldom.kill_record.clear();
        }
    }
}

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "foot_archive_expiry_tests.rs"]
mod foot_archive_expiry_tests;

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "watcher_tests.rs"]
mod watcher_tests;

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "ares_prerequisite_lifecycle_tests.rs"]
mod ares_prerequisite_lifecycle_tests;

use super::{AnimId, AnimWorldCoord, flaming_guy};
use crate::rules::house_colors::HouseColorIndex;
use crate::sim::bounce::BounceState;
use crate::sim::intern::InternedId;
use crate::sim::timer::CdTimer;
use crate::util::native_x87::NativeF64Bits;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AnimRuntime {
    pub current_frame: i32,
    pub frame_step: i32,

    pub delay_remaining: i32,
    pub rate_reload: u16,
    pub frame_timer: CdTimer,
    pub loop_remaining: u8,
    pub first_ai_guard: bool,
    pub constructor_reverse: bool,

    pub inactive: bool,

    #[serde(default)]
    pub paused: bool,

    #[serde(default)]
    pub temporal_paused: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AnimDrawRuntime {

    pub hidden: bool,

    pub special_hidden: bool,

    pub translucency_ramp: u8,

    pub forced_translucent: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct AnimDisplayState {
    pub(super) marked_on_map: bool,
    pub(super) y_sort_adjust: i32,
}

impl AnimDisplayState {
    pub(crate) fn y_sort_adjust(&self) -> i32 {
        self.y_sort_adjust
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AnimRemap {
    ColorScheme(HouseColorIndex),
    House(InternedId),

    ExtraBuildingScheme {
        house: InternedId,
        palette: InternedId,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnimObject {
    pub(super) stable_id: AnimId,
    pub(super) native_unique_id: i32,
    pub(super) type_id: InternedId,

    pub(super) world_coord: AnimWorldCoord,
    pub(super) draw_flags: u32,
    pub(super) z_adjust: i32,

    #[serde(default)]
    pub(super) remap: Option<AnimRemap>,
    pub(super) effective_end: i32,
    pub(super) effective_loop_end: i32,
    pub(super) runtime: AnimRuntime,
    pub(super) draw_runtime: AnimDrawRuntime,

    #[serde(default)]
    pub(super) viewer_hidden: Option<AnimViewerHidden>,

    #[serde(default)]
    pub(super) use_cell_drawer: bool,

    #[serde(default)]
    pub(super) terrain_attached: bool,

    #[serde(default)]
    pub(super) no_effects: bool,

    pub(super) damage_accumulator: NativeF64Bits,

    #[serde(skip)]
    pub(super) in_logic_vector: bool,
    pub(super) owner_entity: Option<u64>,

    #[serde(skip)]
    pub(super) building_slot: Option<(u64, u8)>,

    #[serde(default)]
    pub(super) building_anim: bool,

    #[serde(skip)]
    pub(super) damage_fire_slot: Option<(u64, u8)>,

    #[serde(default)]
    pub(super) completed: bool,
    pub(super) start_sound_active: bool,
    pub(super) stop_sound_id: Option<InternedId>,
    pub(super) display: AnimDisplayState,

    #[serde(default)]
    pub(super) bounce: Option<BounceState>,

    #[serde(default)]
    pub(super) flaming_guy: Option<flaming_guy::FlamingGuyState>,

    #[serde(default)]
    pub(super) owner_house: Option<InternedId>,

    #[serde(default)]
    pub(super) attached_bullet: Option<u64>,

    #[serde(default)]
    pub(super) owner_terrain: Option<u64>,

    #[serde(skip)]
    pub(super) presentation: Option<Option<crate::sim::world::display_layers::DisplayLayer>>,

    #[serde(skip)]
    pub(super) presentation_order: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(super) struct AnimViewerHidden {
    pub(super) viewers: Vec<(InternedId, bool)>,
    pub(super) other_hidden: bool,
}

impl AnimObject {

    pub fn is_presentation(&self) -> bool {
        self.presentation.is_some()
    }

    pub fn presentation_layer(&self) -> Option<crate::sim::world::display_layers::DisplayLayer> {
        self.presentation.flatten()
    }

    pub fn presentation_order(&self) -> u64 {
        self.presentation_order
    }

    pub fn hidden_for(&self, viewer: Option<InternedId>) -> bool {
        if let Some(snapshot) = &self.viewer_hidden {
            return viewer
                .and_then(|viewer| snapshot.viewers.iter().find(|(id, _)| *id == viewer))
                .map_or(snapshot.other_hidden, |(_, hidden)| *hidden);
        }
        self.draw_runtime.hidden
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn draw_runtime_mut_for_test(&mut self) -> &mut AnimDrawRuntime {
        &mut self.draw_runtime
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_building_slot_for_test(&mut self, value: Option<(u64, u8)>) {
        self.building_slot = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_in_logic_vector_for_test(&mut self, value: bool) {
        self.in_logic_vector = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_start_sound_active_for_test(&mut self, value: bool) {
        self.start_sound_active = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_terrain_attached_for_test(&mut self, value: bool) {
        self.terrain_attached = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn runtime_mut_for_test(&mut self) -> &mut AnimRuntime {
        &mut self.runtime
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn world_coord_mut_for_test(&mut self) -> &mut AnimWorldCoord {
        &mut self.world_coord
    }

    pub(crate) fn mark_logic_membership(&mut self, member: bool) {
        self.in_logic_vector = member;
    }

    pub(crate) fn move_with_building(&mut self, coord: AnimWorldCoord) {
        self.world_coord = coord;
    }

    pub(crate) fn enter_building_slot(&mut self, building: u64, slot: u8, z_adjust: i32) {
        self.building_slot = Some((building, slot));
        self.z_adjust = z_adjust;
    }

    pub(crate) fn index_building_slot(&mut self, building: u64, slot: u8) {
        self.building_slot = Some((building, slot));
    }

    pub(crate) fn take_building_slot(&mut self) -> Option<(u64, u8)> {
        self.building_slot.take()
    }

    pub(crate) fn index_damage_fire_slot(&mut self, building: u64, slot: u8) {
        self.damage_fire_slot = Some((building, slot));
    }

    pub(crate) fn clear_slot_indexes(&mut self) {
        self.building_slot = None;
        self.damage_fire_slot = None;
    }

    pub(crate) fn pause(&mut self) {
        self.runtime.paused = true;
    }

    pub(crate) fn resume(&mut self) {
        self.runtime.paused = false;
    }

    pub(crate) fn set_temporal_erase(&mut self, erased: bool) {
        self.runtime.temporal_paused = erased;
        self.draw_runtime.forced_translucent = erased;
    }

    pub(crate) fn temporal_pause(&mut self) {
        self.runtime.temporal_paused = true;
    }

    pub(crate) fn jump_to_frame(&mut self, frame: i32) {
        self.runtime.current_frame = frame;
    }

    pub(crate) fn hold_at_frame(&mut self, frame: i32) {
        self.runtime.current_frame = frame;
        self.runtime.frame_step = 0;
    }

    pub(crate) fn hold_loops(&mut self) {
        self.runtime.loop_remaining = u8::MAX;
    }

    pub(crate) fn end_loops(&mut self) {
        self.runtime.loop_remaining = 0;
    }

    pub const fn stable_id(&self) -> AnimId {
        self.stable_id
    }

    pub const fn native_unique_id(&self) -> i32 {
        self.native_unique_id
    }

    pub const fn type_id(&self) -> InternedId {
        self.type_id
    }

    pub const fn world_coord(&self) -> AnimWorldCoord {
        self.world_coord
    }

    pub const fn draw_flags(&self) -> u32 {
        self.draw_flags
    }

    pub const fn z_adjust(&self) -> i32 {
        self.z_adjust
    }

    pub const fn effective_end(&self) -> i32 {
        self.effective_end
    }

    pub const fn effective_loop_end(&self) -> i32 {
        self.effective_loop_end
    }

    pub const fn runtime(&self) -> &AnimRuntime {
        &self.runtime
    }

    pub const fn draw_runtime(&self) -> AnimDrawRuntime {
        self.draw_runtime
    }

    pub const fn use_cell_drawer(&self) -> bool {
        self.use_cell_drawer
    }

    pub const fn terrain_attached(&self) -> bool {
        self.terrain_attached
    }

    pub const fn in_logic_vector(&self) -> bool {
        self.in_logic_vector
    }

    pub const fn owner_entity(&self) -> Option<u64> {
        self.owner_entity
    }

    pub const fn building_slot(&self) -> Option<(u64, u8)> {
        self.building_slot
    }

    pub const fn damage_fire_slot(&self) -> Option<(u64, u8)> {
        self.damage_fire_slot
    }

    pub const fn start_sound_active(&self) -> bool {
        self.start_sound_active
    }

    pub const fn stop_sound_id(&self) -> Option<InternedId> {
        self.stop_sound_id
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn display(&self) -> &AnimDisplayState {
        &self.display
    }

    pub const fn bounce(&self) -> Option<BounceState> {
        self.bounce
    }

    pub fn remap(&self) -> Option<AnimRemap> {
        self.remap
    }

    pub fn no_effects(&self) -> bool {
        self.no_effects
    }

    pub fn completed(&self) -> bool {
        self.completed
    }

    pub fn is_building_anim(&self) -> bool {
        self.building_anim
    }

    pub(crate) fn mark_building_anim(&mut self, y_sort: i32) {
        self.building_anim = true;
        self.display.y_sort_adjust = y_sort;
    }

    pub(crate) fn enter_ares_firewall_slot(&mut self, building: u64, slot: u8) {
        self.building_anim = true;
        self.building_slot = Some((building, slot));
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn install_building_expiry_fixture(&mut self, marker: bool, completed: bool) {
        self.building_anim = marker;
        self.completed = completed;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn new_unattached_for_test(
        stable_id: AnimId,
        native_unique_id: i32,
        type_id: InternedId,
        world_coord: AnimWorldCoord,
        runtime: AnimRuntime,
    ) -> Self {
        Self {
            stable_id,
            native_unique_id,
            type_id,
            world_coord,
            draw_flags: 0,
            z_adjust: 0,
            remap: None,
            effective_end: 1,
            effective_loop_end: 1,
            runtime,
            draw_runtime: AnimDrawRuntime::default(),
            viewer_hidden: None,
            use_cell_drawer: false,
            terrain_attached: false,
            no_effects: false,
            damage_accumulator: NativeF64Bits::POSITIVE_ZERO,
            in_logic_vector: false,
            owner_entity: None,
            building_slot: None,
            building_anim: false,
            damage_fire_slot: None,
            completed: false,
            start_sound_active: false,
            stop_sound_id: None,
            display: AnimDisplayState::default(),
            bounce: None,
            flaming_guy: None,
            owner_house: None,
            attached_bullet: None,
            owner_terrain: None,
            presentation: None,
            presentation_order: 0,
        }
    }

    #[cfg(test)]
    pub(crate) fn mark_presentation_for_test(&mut self) {
        self.presentation = Some(None);
    }

    #[cfg(test)]
    pub fn owner_house(&self) -> Option<InternedId> {
        self.owner_house
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn attached_bullet(&self) -> Option<u64> {
        self.attached_bullet
    }

    pub(crate) fn expiry_names(&self) -> [Option<u64>; 2] {

        let owner = self.owner_entity.or(self.owner_terrain);
        [owner, self.attached_bullet]
    }

    pub(crate) fn hash_before_display(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        self.stable_id.hash(hasher);
        self.native_unique_id.hash(hasher);
        self.type_id.hash(hasher);
        self.world_coord.hash(hasher);
        self.draw_flags.hash(hasher);
        self.z_adjust.hash(hasher);
        self.remap.hash(hasher);
        self.effective_end.hash(hasher);
        self.effective_loop_end.hash(hasher);
        self.runtime.hash(hasher);
        self.draw_runtime.hash(hasher);
        if let Some(snapshot) = &self.viewer_hidden {
            "AnimViewerHidden".hash(hasher);
            snapshot.hash(hasher);
        }
        self.use_cell_drawer.hash(hasher);
        self.terrain_attached.hash(hasher);
        self.in_logic_vector.hash(hasher);
        self.owner_entity.hash(hasher);
        self.building_slot.hash(hasher);
        self.start_sound_active.hash(hasher);
        self.stop_sound_id.hash(hasher);
        self.completed.hash(hasher);
        self.building_anim.hash(hasher);

        if self.no_effects {
            b"anim-no-effects-v1".hash(hasher);
            self.no_effects.hash(hasher);
        }
        if self.damage_accumulator != NativeF64Bits::ONE {
            b"anim-damage-accumulator-v1".hash(hasher);
            self.damage_accumulator.hash(hasher);
        }

        if self.owner_house.is_some() || self.attached_bullet.is_some() {
            b"anim-owner-house-bullet-v1".hash(hasher);
            self.owner_house.hash(hasher);
            self.attached_bullet.hash(hasher);
        }
        if let Some(state) = &self.flaming_guy {
            b"anim-flaming-guy-v1".hash(hasher);
            state.hash(hasher);
        }
        if let Some(terrain) = self.owner_terrain {
            b"anim-owner-terrain-v1".hash(hasher);
            terrain.hash(hasher);
        }
    }
}

impl std::hash::Hash for AnimObject {
    fn hash<H: std::hash::Hasher>(&self, hasher: &mut H) {
        self.hash_before_display(hasher);
        self.display.hash(hasher);
    }
}

pub(super) fn anim_owner_world_coords(
    owner: &crate::sim::game_entity::GameEntity,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> AnimWorldCoord {
    let centre = crate::sim::movement::ground_pose::object_get_coords(owner, terrain);
    AnimWorldCoord {
        x: centre.x,
        y: centre.y,
        z: centre.z,
    }
}

pub(crate) fn anim_display_sort_key(
    anim: &AnimObject,
    entities: &crate::sim::entity_store::EntityStore,
) -> i32 {
    let owner = anim.owner_entity.and_then(|id| entities.get(id));
    anim_own_sort_term(anim).wrapping_add(owner.map_or(0, anim_owner_sort_term))
}

pub(crate) fn anim_own_sort_term(anim: &AnimObject) -> i32 {
    anim.world_coord
        .x
        .wrapping_add(anim.world_coord.y)
        .wrapping_add(anim.display.y_sort_adjust())
}

pub(crate) fn anim_owner_sort_term(owner: &crate::sim::game_entity::GameEntity) -> i32 {
    let [x, y] = crate::sim::movement::ground_pose::object_center_xy(owner);
    x.wrapping_add(y)
}

pub(crate) fn anim_world_coords(
    anim: &AnimObject,
    entities: &crate::sim::entity_store::EntityStore,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> AnimWorldCoord {
    let Some(owner) = anim.owner_entity.and_then(|id| entities.get(id)) else {
        return anim.world_coord;
    };
    let owner = anim_owner_world_coords(owner, terrain);
    AnimWorldCoord {
        x: anim.world_coord.x.wrapping_add(owner.x),
        y: anim.world_coord.y.wrapping_add(owner.y),
        z: anim.world_coord.z.wrapping_add(owner.z),
    }
}

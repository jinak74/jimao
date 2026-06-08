use std::collections::BTreeMap;

pub use crate::rules::animation_sequence::{
    FacingSlots, FootBodyCadence, LoopMode, SequenceDef, SequenceKind, SequenceSet,
    default_building_sequences, default_infantry_sequences,
};

const INFANTRY_FACING_SLOT_TABLE: [u8; 32] = [
    7, 7, 6, 6, 6, 6, 5, 5, 5, 5, 4, 4, 4, 4, 3, 3, 3, 3, 2, 2, 2, 2, 1, 1, 1, 1, 0, 0, 0, 0, 7, 7,
];

const VEHICLE_FACING_SLOTS: u8 = 8;

fn infantry_facing_step32(facing: u8) -> usize {
    usize::from(crate::util::direction_tables::step32_from_facing16(
        u16::from(facing) << 8,
    ))
}

fn vehicle_facing_slot(facing: u8) -> u16 {
    u16::from((crate::util::direction::direction_from_facing(facing) + 1) & 7)
}

pub fn infantry_facing_slot(facing: u8) -> u16 {
    INFANTRY_FACING_SLOT_TABLE[infantry_facing_step32(facing)] as u16
}

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct Animation {

    sequence: SequenceKind,

    frame_index: u16,

    elapsed_frames: u16,

    finished: bool,
}

impl Animation {

    pub fn new(sequence: SequenceKind) -> Self {
        Self {
            sequence,
            frame_index: 0,
            elapsed_frames: 0,
            finished: false,
        }
    }

    pub fn sequence(&self) -> SequenceKind {
        self.sequence
    }

    pub fn frame_index(&self) -> u16 {
        self.frame_index
    }

    pub fn elapsed_frames(&self) -> u16 {
        self.elapsed_frames
    }

    pub fn finished(&self) -> bool {
        self.finished
    }

    pub fn switch_to(&mut self, sequence: SequenceKind) {
        if self.sequence != sequence {
            self.sequence = sequence;
            self.frame_index = 0;
            self.elapsed_frames = 0;
            self.finished = false;
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_sequence_for_test(&mut self, sequence: SequenceKind) {
        self.sequence = sequence;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_frame_index_for_test(&mut self, frame_index: u16) {
        self.frame_index = frame_index;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_elapsed_frames_for_test(&mut self, elapsed_frames: u16) {
        self.elapsed_frames = elapsed_frames;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_finished_for_test(&mut self, finished: bool) {
        self.finished = finished;
    }
}

fn sequence_set_for_type<'a>(
    sequences: &'a BTreeMap<String, SequenceSet>,
    rules: &crate::rules::ruleset::RuleSet,
    type_name: &str,
) -> Option<&'a SequenceSet> {
    sequences.get(type_name).or_else(|| {
        let canonical = rules.object(type_name)?.id.as_str();
        sequences.get(canonical)
    })
}

pub enum ShpFrameDefinition<'a> {
    Infantry(&'a crate::rules::infantry_sequence::InfantrySequenceEntry),
    Generic(&'a SequenceDef),
}

impl<'a> From<&'a crate::rules::infantry_sequence::InfantrySequenceEntry>
    for ShpFrameDefinition<'a>
{
    fn from(value: &'a crate::rules::infantry_sequence::InfantrySequenceEntry) -> Self {
        Self::Infantry(value)
    }
}

impl<'a> From<&'a SequenceDef> for ShpFrameDefinition<'a> {
    fn from(value: &'a SequenceDef) -> Self {
        Self::Generic(value)
    }
}

pub fn resolve_shp_frame<'a>(
    def: impl Into<ShpFrameDefinition<'a>>,
    facing: u8,
    frame_index: i32,
) -> i32 {
    match def.into() {
        ShpFrameDefinition::Infantry(record) => resolve_shp_frame_parts(
            record.start_frame,
            record.frames_per_facing,
            record.facings,
            i32::from(infantry_facing_slot(facing)),
            frame_index,
        ),
        ShpFrameDefinition::Generic(def) => resolve_generic_shp_frame(def, facing, frame_index),
    }
}

fn resolve_generic_shp_frame(def: &SequenceDef, facing: u8, frame_index: i32) -> i32 {
    let slot = match def.facing_slots {
        FacingSlots::InfantryTable => infantry_facing_slot(facing),
        FacingSlots::VehicleOctant if def.facings == VEHICLE_FACING_SLOTS => {
            vehicle_facing_slot(facing)
        }
        FacingSlots::VehicleOctant => 0,
    };
    resolve_shp_frame_parts(
        i32::from(def.start_frame),
        i32::from(def.frame_count),
        if def.facings <= 1 {
            0
        } else {
            i32::from(def.facing_multiplier)
        },
        i32::from(slot),
        frame_index,
    )
}

fn vehicle_block_frame(def: &SequenceDef, slot: i32, frame_index: i32) -> i32 {
    resolve_shp_frame_parts(
        i32::from(def.start_frame),
        i32::from(def.frame_count),
        i32::from(def.facing_multiplier),
        slot,
        frame_index,
    )
}

fn resolve_shp_frame_parts(
    start: i32,
    count: i32,
    stride: i32,
    slot: i32,
    frame_index: i32,
) -> i32 {
    let within = frame_index % count.max(1);
    let direction = if stride > 0 {
        slot.wrapping_mul(stride)
    } else {
        0
    };
    start.wrapping_add(direction).wrapping_add(within)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct BodyFrameCounter {
    value: u32,
}

impl BodyFrameCounter {

    pub const fn get(self) -> u32 {
        self.value
    }

    fn advance(&mut self) {
        self.value = self.value.wrapping_add(1);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, value: u32) {
        self.value = value;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct UnitFiringCounter {
    value: i32,
}

impl Default for UnitFiringCounter {
    fn default() -> Self {
        Self { value: -1 }
    }
}

impl UnitFiringCounter {

    pub const fn get(self) -> i32 {
        self.value
    }

    fn advance(&mut self) {
        self.value = self.value.wrapping_sub(1).max(-1);
    }

    pub(crate) const fn counting(self) -> bool {
        self.value != -1
    }

    #[cfg(any(test, feature = "test-support"))]

    pub fn set_for_test(&mut self, value: i32) {
        self.value = value;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct UnitDeathCounter {
    value: i32,
}

impl Default for UnitDeathCounter {
    fn default() -> Self {
        Self { value: -1 }
    }
}

impl UnitDeathCounter {
    pub const fn get(self) -> i32 {
        self.value
    }

    pub(crate) const fn running(self) -> bool {
        self.value != -1
    }

    pub(crate) fn start(&mut self) -> bool {
        if self.value != -1 {
            return false;
        }
        self.value = 0;
        true
    }

    pub(crate) fn advance(&mut self, max: i32) -> bool {
        let old = self.value;
        self.value = old.wrapping_add(1);
        max <= old
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, value: i32) {
        self.value = value;
    }
}

pub(crate) fn tick_unit_firing_counter(entity: &mut crate::sim::game_entity::GameEntity) {
    entity.unit_firing_counter.advance();
}

pub(crate) fn commit_unit_firing_counter(
    entity: &mut crate::sim::game_entity::GameEntity,
    firing_frames: i8,
) {
    if firing_frames > 0 {
        entity.unit_firing_counter.value = i32::from(firing_frames) * 2 - 1;
    }
}

pub(crate) fn tick_foot_body_frame_counter(
    entity: &mut crate::sim::game_entity::GameEntity,
    due: bool,
) {
    if due {
        entity.body_frame_counter.advance();
    }
}

pub(crate) fn foot_body_frame_due(
    entity: &crate::sim::game_entity::GameEntity,
    rules: crate::sim::movement::SpeedRules<'_>,
    cadence: FootBodyCadence,
    hover_attack: bool,
    deploy_to_land: bool,
    air_rate: i32,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    binary_frame: u32,
) -> bool {
    if !entity.category().is_foot()
        || entity.death.is_dying()
        || !entity.lifecycle.object_alive()
        || entity.lifecycle.in_limbo()
        || entity.is_falling_down()
    {
        return false;
    }

    if entity.locomotor.is_none()
        || entity.lift.swap_active()
        || entity.is_warped_out()
        || entity.is_warping_in()
    {
        return false;
    }

    if air_rate != 0 && crate::sim::movement::air_movement::current_fly_height(entity, terrain) > 0
    {
        return (binary_frame as i32).wrapping_rem(air_rate) == 0;
    }

    if cadence.walk_rate > 0
        && cadence.idle_rate >= 0
        && (binary_frame as i32) % cadence.walk_rate != 0
        && (cadence.idle_rate == 0 || (binary_frame as i32) % cadence.idle_rate != 0)
    {

        return deploy_to_land
            && crate::sim::movement::air_movement::current_fly_height(entity, terrain) > 0;
    }
    let moving = crate::sim::movement::motion_query::is_moving_now(entity, rules, binary_frame);
    let walking = moving
        || (entity.category() == crate::map::entities::EntityCategory::Unit
            && entity.attack_target.target().is_some()
            && hover_attack
            && !entity.is_fully_deployed());
    (walking && (binary_frame as i32) % cadence.walk_rate == 0)
        || (cadence.idle_rate != 0 && !moving && (binary_frame as i32) % cadence.idle_rate == 0)

        || (deploy_to_land
            && crate::sim::movement::air_movement::current_fly_height(entity, terrain) > 0)
}

pub fn shp_vehicle_facing_slot(facings: i32, facing: u16, disguised: bool, ares: bool) -> i32 {
    if disguised {
        return 0;
    }
    if !ares {
        return if facings == i32::from(VEHICLE_FACING_SLOTS) {
            i32::from(vehicle_facing_slot((facing >> 8) as u8))
        } else {
            0
        };
    }
    let count = u32::try_from(facings).unwrap_or(0);
    crate::util::direction_tables::ares_facing_bucket(count, facing) as i32
}

pub fn resolve_shp_vehicle_body_frame(
    set: &SequenceSet,
    slot: i32,
    body_frame_counter: u32,
    firing_counter: i32,
    death_counter: i32,
    locomotor_is_moving: bool,
    occupation_enabled: bool,
) -> Option<u16> {
    let cadence = set.shp_vehicle_cadence()?;
    if firing_counter >= 0 {
        return u16::try_from(set.shp_vehicle_fire()?.image(slot, firing_counter)).ok();
    }
    let sequence = if locomotor_is_moving || cadence.idle_rate != 0 {
        SequenceKind::Walk
    } else if death_counter >= 0 {
        return u16::try_from(set.shp_vehicle_death()?.image(death_counter)).ok();
    } else if !occupation_enabled {

        return u16::try_from(slot).ok();
    } else {
        SequenceKind::Stand
    };
    let def = set.get(&sequence)?;
    let frame_index = if sequence == SequenceKind::Walk && def.frame_count != 0 {
        (body_frame_counter % u32::from(def.frame_count)) as u16
    } else {
        0
    };
    u16::try_from(vehicle_block_frame(def, slot, i32::from(frame_index))).ok()
}

pub fn advance_animation(
    anim: &mut Animation,
    def: &SequenceDef,
    game_options: &crate::sim::game_options::GameOptions,
) -> Option<SequenceKind> {
    let frame_delay = if def.normalized {
        game_options.normalized_anim_delay(def.frame_delay)
    } else {
        def.frame_delay
    };
    if anim.finished || frame_delay == 0 || def.frame_count == 0 {
        return None;
    }

    anim.elapsed_frames = anim.elapsed_frames.saturating_add(1);

    while anim.elapsed_frames >= frame_delay {
        anim.elapsed_frames -= frame_delay;
        anim.frame_index += 1;

        if anim.frame_index >= def.frame_count {
            match def.loop_mode {
                LoopMode::Loop => {
                    anim.frame_index = 0;
                }
                LoopMode::HoldLast => {
                    anim.frame_index = def.frame_count.saturating_sub(1);
                    anim.finished = true;
                    anim.elapsed_frames = 0;
                    return None;
                }
                LoopMode::TransitionTo(next) => {
                    anim.frame_index = 0;
                    anim.elapsed_frames = 0;
                    return Some(next);
                }
            }
        }
    }

    None
}

fn tick_animations_impl(
    entities: &mut crate::sim::entity_store::EntityStore,
    sequences: &BTreeMap<String, SequenceSet>,
    rules: &crate::rules::ruleset::RuleSet,
    game_options: &crate::sim::game_options::GameOptions,
    interner: &crate::sim::intern::StringInterner,
    binary_frame: u32,
    tick_dying: bool,
) -> Vec<u64> {
    let mut dying_finished: Vec<u64> = Vec::new();

    let animated = |category| {
        matches!(
            category,
            crate::map::entities::EntityCategory::Unit
                | crate::map::entities::EntityCategory::Aircraft
        )
    };
    debug_assert!(
        tick_dying
            || !crate::sim::touch_log::live_read_check_enabled()
            || entities
                .values_of_category(crate::map::entities::EntityCategory::Structure)
                .all(|entity| entity.animation.is_none()),
        "a Structure holds an Animation the frame-end step would not advance"
    );
    entities.for_each_entry_mut(
        |category| tick_dying || animated(category),
        |entry| {
            let id = entry.id();
            let entity = entry.get();
            if entity.death.is_dying() && !tick_dying {
                return;
            }

            if !entity.death.is_dying() && entity.ai_frozen() {
                return;
            }

            if crate::sim::movement::infantry_action::doing_owns_sequence(entity) {
                return;
            }
            if entity.animation.is_none() {

                if entity.death.is_dying() {
                    dying_finished.push(id);
                }
                return;
            }
            let entity = entry.into_mut();
            let type_ref = entity.type_ref();
            let category = entity.category();
            let anim = entity
                .animation
                .as_mut()
                .expect("an animated entity was just read");

            if entity.death.is_dying() {
                if anim.finished {
                    dying_finished.push(id);
                    return;
                }
                let Some(seq_set) =
                    sequence_set_for_type(sequences, rules, interner.resolve(type_ref))
                else {
                    dying_finished.push(id);
                    return;
                };
                let Some(def) = seq_set.get(&anim.sequence) else {
                    dying_finished.push(id);
                    return;
                };
                advance_animation(anim, def, game_options);
                if anim.finished {
                    dying_finished.push(id);
                }
                return;
            }

            let seq_set = sequence_set_for_type(sequences, rules, interner.resolve(type_ref));

            let Some(set) = seq_set else {
                return;
            };
            let Some(def) = set.get(&anim.sequence) else {
                return;
            };

            if category == crate::map::entities::EntityCategory::Unit
                && set.shp_vehicle_cadence().is_some()
                && matches!(anim.sequence, SequenceKind::Stand | SequenceKind::Walk)
            {
                return;
            }

            if let Some(next) = advance_animation(anim, def, game_options) {
                if let Some(facing) = def.completion_facing {
                    snap_completion_facing(&mut entity.body_facing, facing, binary_frame);
                }
                anim.switch_to(next);
            }
        },
    );

    dying_finished
}

#[cfg(any(test, feature = "test-support"))]
pub fn tick_animations(
    entities: &mut crate::sim::entity_store::EntityStore,
    sequences: &BTreeMap<String, SequenceSet>,
    game_options: &crate::sim::game_options::GameOptions,
    interner: &crate::sim::intern::StringInterner,
    binary_frame: u32,
) -> Vec<u64> {
    tick_animations_impl(
        entities,
        sequences,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        game_options,
        interner,
        binary_frame,
        true,
    )
}

pub(crate) fn snap_completion_facing(
    body_facing: &mut crate::sim::movement::FacingClass,
    facing: u8,
    binary_frame: u32,
) {
    body_facing.snap(u16::from(facing) << 8, binary_frame);
}

pub(crate) fn tick_non_dying_animations(
    entities: &mut crate::sim::entity_store::EntityStore,
    sequences: &BTreeMap<String, SequenceSet>,
    rules: &crate::rules::ruleset::RuleSet,
    game_options: &crate::sim::game_options::GameOptions,
    interner: &crate::sim::intern::StringInterner,
    binary_frame: u32,
) {
    let _ = tick_animations_impl(
        entities,
        sequences,
        rules,
        game_options,
        interner,
        binary_frame,
        false,
    );
}

pub(crate) fn tick_dying_animation(
    entity: &mut crate::sim::game_entity::GameEntity,
    sequence_set: Option<&SequenceSet>,
    game_options: &crate::sim::game_options::GameOptions,
    _binary_frame: u32,
) -> bool {
    debug_assert!(entity.death.is_dying());
    let Some(anim) = entity.animation.as_mut() else {
        return true;
    };
    if anim.finished {
        return true;
    }
    let Some(seq_set) = sequence_set else {
        return true;
    };
    let Some(def) = seq_set.get(&anim.sequence) else {
        return true;
    };
    advance_animation(anim, def, game_options);
    anim.finished
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "animation_tests.rs"]
mod tests;

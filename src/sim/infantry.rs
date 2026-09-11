use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::object_type::{Ability, ObjectType};
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::veterancy::has_weapon_ability;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::mission::timer::MissionTimer;
use crate::sim::movement::infantry_action::infantry_do_action;
use crate::sim::movement::infantry_action::infantry_do_action_random_start;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::client_world;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::house_is_human_player;
use crate::sim::world::owner_is_human;
use crate::util::fixed_math::{SIM_ZERO, SimFixed};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct InfantryRuntime {

    psycho: bool,
    fear_level: u16,
    is_prone: bool,

    #[serde(default)]
    idle_action_timer: MissionTimer,

    #[serde(default)]
    cell_entry_blocked: bool,

    #[serde(default)]
    webbed: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WebTimer(i32);

impl GameEntity {

    pub fn web_remaining(&self, frame: i32) -> i32 {
        if !self
            .infantry
            .as_ref()
            .is_some_and(|infantry| infantry.webbed)
        {
            return 0;
        }
        self.seldom.web.0.wrapping_sub(frame).max(0)
    }

    pub fn is_webbed(&self, frame: i32) -> bool {
        self.web_remaining(frame) > 0
    }

    pub(crate) fn web_outlasts_quarter(&self, frame: i32, web_duration: i32) -> bool {
        self.web_remaining(frame) > web_duration / 4
    }

    pub(crate) fn web_end(&self) -> i32 {
        self.seldom.web.0
    }

    pub(crate) fn renew_web(&mut self, frame: i32, duration: i32) {
        if self.infantry.is_none() || self.web_remaining(frame) > duration {
            return;
        }
        self.seldom.web = WebTimer(frame.wrapping_add(duration));
        if let Some(infantry) = self.infantry.as_mut() {
            infantry.webbed = true;
        }
    }
}

impl Default for InfantryRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl InfantryRuntime {
    pub(crate) fn is_psycho(&self) -> bool {
        self.psycho
    }

    pub(crate) fn make_psycho(&mut self) {
        self.psycho = true;
    }

    pub fn fear_level(&self) -> u16 {
        self.fear_level
    }

    pub fn is_prone(&self) -> bool {
        self.is_prone
    }

    pub fn idle_action_timer(&self) -> MissionTimer {
        self.idle_action_timer
    }

    pub fn cell_entry_blocked(&self) -> bool {
        self.cell_entry_blocked
    }

    pub(crate) fn lie_down(&mut self) {
        self.is_prone = true;
    }

    pub(crate) fn stand_up(&mut self) {
        self.is_prone = false;
    }

    pub(crate) fn record_cell_entry(&mut self, blocked: bool) {
        self.cell_entry_blocked = blocked;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_fear_level_for_test(&mut self, fear: u16) {
        self.fear_level = fear;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_is_prone_for_test(&mut self, prone: bool) {
        self.is_prone = prone;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_idle_action_timer_for_test(&mut self, timer: MissionTimer) {
        self.idle_action_timer = timer;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_cell_entry_blocked_for_test(&mut self, blocked: bool) {
        self.cell_entry_blocked = blocked;
    }

    pub fn new() -> Self {
        Self {
            psycho: false,
            fear_level: 0,
            is_prone: false,
            idle_action_timer: MissionTimer::default(),
            cell_entry_blocked: false,
            webbed: false,
        }
    }
}

const MAX_FEAR: u16 = 300;
const FIRST_HIT_FEAR: u16 = 100;

const FEAR_LATCH_CEILING: u16 = 99;
const REPEATED_RED_ADD: u16 = 50;
const REPEATED_YELLOW_ADD: u16 = 25;
const PRONE_THRESHOLD: u16 = 50;

pub fn is_fear_application_blocked(obj: &ObjectType, entity: &GameEntity) -> bool {
    obj.fearless || has_weapon_ability(entity.veterancy.rank_kind(), obj, Ability::Fearless)
}

pub(crate) fn apply_empty_magazine_panic(obj: &ObjectType, entity: &mut GameEntity) -> bool {
    if entity.lifecycle.in_limbo()
        || !obj.fraidycat
        || entity.ammo().is_none_or(|ammo| ammo.current() != 0)
    {
        return false;
    }
    entity
        .infantry
        .as_mut()
        .expect("Infantry FireAt requires its class runtime")
        .fear_level = MAX_FEAR;
    true
}

pub fn can_decay_fear(obj: &ObjectType) -> bool {
    !obj.fearless
}

pub fn apply_panic_force(obj: &ObjectType, entity: &mut GameEntity) {
    if is_fear_application_blocked(obj, entity) {
        return;
    }
    if let Some(infantry) = entity.infantry.as_mut() {
        infantry.fear_level = MAX_FEAR;
    }
}

pub(crate) fn apply_unpanic_force(obj: &ObjectType, entity: &mut GameEntity) {
    if obj.fearless {
        return;
    }
    if let Some(infantry) = entity.infantry.as_mut() {
        infantry.fear_level = 0;
    }
}

pub fn apply_fear_from_damage(
    obj: &ObjectType,
    entity: &mut GameEntity,
    damage_landed: i32,
    damager_present: bool,
    condition_red_ratio: f64,
    condition_yellow_ratio: f64,
) {
    if damage_landed == 0 || entity.health.current() == 0 {
        return;
    }
    let latch = damager_present
        && entity
            .infantry
            .as_ref()
            .is_some_and(|infantry| infantry.fear_level <= FEAR_LATCH_CEILING);

    if !(latch && obj.fraidycat) && is_fear_application_blocked(obj, entity) {
        return;
    }
    let Some(infantry) = entity.infantry.as_mut() else {
        return;
    };

    if latch {
        infantry.fear_level = if obj.fraidycat {
            MAX_FEAR
        } else {
            FIRST_HIT_FEAR
        };
        return;
    }

    let add = repeated_fear_add(
        entity.health.ratio(obj.strength),
        condition_red_ratio,
        condition_yellow_ratio,
    );
    infantry.fear_level = infantry.fear_level.saturating_add(add).min(MAX_FEAR);
}

fn repeated_fear_add(
    ratio: crate::util::native_x87::MaskedX87Value,
    condition_red_ratio: f64,
    condition_yellow_ratio: f64,
) -> u16 {
    use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering, NativeF64Bits};

    let red = X87::load_f64(NativeF64Bits::from_bits(condition_red_ratio.to_bits()));
    let yellow = X87::load_f64(NativeF64Bits::from_bits(condition_yellow_ratio.to_bits()));
    let mut add = if X87::compare(ratio, red) == MaskedX87Ordering::Greater {
        REPEATED_YELLOW_ADD
    } else {
        REPEATED_RED_ADD
    };
    if X87::compare(ratio, yellow) == MaskedX87Ordering::Greater {
        add /= 2;
    }
    add
}

pub(crate) fn infantry_take_web(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut crate::sim::rng::SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    teams: &TeamScriptVm,
    houses: &crate::sim::houses::Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    web: &crate::rules::warhead_type::WarheadWeb,
    rules: &crate::rules::ruleset::RuleSet,
) -> bool {
    let Some(target) = substrate.entities.get(id) else {
        return false;
    };

    if target.infantry.is_none()
        || target.health.current() <= 0
        || interner
            .object_type(target.type_ref(), rules)
            .is_none_or(|object| object.is_web_immune)
    {
        return false;
    }
    let variation = web.duration_variation;
    let extra = rng.next_range_i32_inclusive(variation.wrapping_neg(), variation);
    let duration = web.duration.wrapping_add(extra);
    let frame = session.binary_frame() as i32;
    if let Some(target) = substrate.entities.get_mut(id) {
        target.renew_web(frame, duration);
    }
    let struggle = crate::sim::movement::infantry_action::DO_STRUGGLE;
    if let Err(cause) = infantry_do_action_random_start(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        session,
        debug_tools,
        rng,
        fog,
        alliances,
        lifecycle_test_events,
        sounds,
        teams,
        houses,
        zone_grid,
        path_grid_slot,
        resolved_terrain,
        shared_cell_dummy,
        overlays,
        ares_firestorm,
        triggers,
        id,
        struggle,
        true,
        rules,
    ) {
        log::debug!("infantry {id} Struggle: {cause}");
    }
    true
}

impl crate::sim::world::Simulation {

    pub(crate) fn infantry_fear_turn(
        &mut self,
        id: u64,
        rules: &crate::rules::ruleset::RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<bool, String> {
        let Some(actor) = self.substrate.entities.get(id) else {
            return Ok(false);
        };
        if actor.category() != crate::map::entities::EntityCategory::Infantry {
            return Ok(false);
        }
        let ares = rules.ares_form();

        if ares && actor.deactivated.is_offline() {
            if let Some(infantry) = self
                .substrate
                .entities
                .get_mut(id)
                .and_then(|actor| actor.infantry.as_mut())
                && infantry.fear_level > 0
            {
                infantry.fear_level -= 1;
            }
            return Ok(false);
        }
        let infantry = actor
            .infantry
            .as_ref()
            .ok_or("Infantry fear requires its class runtime")?;
        let object = self
            .object_type(actor.type_ref(), rules)
            .ok_or("Infantry fear requires its native type")?;
        let fraidycat = object.fraidycat;
        if infantry.fear_level > 0 {

            if can_decay_fear(object) {
                self.substrate
                    .entities
                    .get_mut(id)
                    .expect("retained fear receiver")
                    .infantry
                    .as_mut()
                    .expect("retained Infantry runtime")
                    .fear_level -= 1;
            }

            if !ares {
                let refill = self.substrate.entities.get(id).and_then(|actor| {
                    if actor.infantry.as_ref()?.fear_level != 0 || actor.ammo()?.current() != 0 {
                        return None;
                    }
                    let object = self.object_type(actor.type_ref(), rules)?;
                    crate::sim::combat::combat_weapon::is_armed(
                        actor,
                        object,
                        &self.substrate.entities,
                        rules,
                        &self.interner,
                    )
                    .then_some(object.ammo)
                });
                if let Some(type_ammo) = refill {
                    self.substrate
                        .entities
                        .get_mut(id)
                        .expect("retained fear receiver")
                        .ammo_mut()
                        .expect("empty Techno ammo was read above")
                        .refill_empty_from_type(type_ammo);
                }
            }
            let actor = self
                .substrate
                .entities
                .get(id)
                .expect("retained fear receiver");
            let infantry = actor.infantry.as_ref().expect("retained Infantry runtime");
            let fear = infantry.fear_level;
            let prone = infantry.is_prone;
            let doing = actor
                .mission_leaf
                .as_infantry()
                .ok_or("Infantry fear requires its Doing leaf")?
                .doing();

            if !matches!(doing, 27..=30) {
                if prone && fear < PRONE_THRESHOLD {

                    let answer = infantry_do_action(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        self.object_placement_scope_depth(),
                        &mut self.substrate,
                        &mut self.interner,
                        &self.terrain_objects,
                        &self.session,
                        &self.debug_tools,
                        &mut self.scenario_rng,
                        &self.fog,
                        &self.house_alliances,
                        &mut self.lifecycle_test_events,
                        &mut self.sound_events,
                        &self.team_script_vm,
                        &self.houses,
                        self.zone_grid.as_ref(),
                        &self.path_grid,
                        &self.resolved_terrain,
                        &self.shared_cell_dummy,
                        self.overlay_grid.as_ref(),
                        &self.ares_firestorm,
                        &self.trigger_runtime,
                        id,
                        7,
                        false,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, effects);
                    answer?;
                } else if !prone && fear >= PRONE_THRESHOLD {
                    let human = self
                        .houses
                        .get(&actor.owner())
                        .ok_or("Infantry fear requires its native House")?
                        .is_controlled_by_human(self.session.rule_policy());

                    let under_way = human
                        && (actor.navigation.nav_com().is_some()
                            || crate::sim::movement::motion_query::is_moving(actor)
                                .ok_or("Infantry fear requires active IsMoving state")?);

                    let wet = if ares {
                        use crate::rules::terrain_rules::LandType;
                        self.resolved_terrain
                            .as_ref()
                            .and_then(|terrain| {
                                terrain.cell(actor.position.rx(), actor.position.ry())
                            })
                            .is_some_and(|cell| {
                                cell.land_type == LandType::Beach.as_index()
                                    || cell.land_type == LandType::Water.as_index()
                            })
                    } else {
                        false
                    };
                    if !under_way && !fraidycat && !wet {

                        let answer = infantry_do_action(
                            self.playfield_bounds(),
                            self.playfield_size_height(),
                            self.object_placement_scope_depth(),
                            &mut self.substrate,
                            &mut self.interner,
                            &self.terrain_objects,
                            &self.session,
                            &self.debug_tools,
                            &mut self.scenario_rng,
                            &self.fog,
                            &self.house_alliances,
                            &mut self.lifecycle_test_events,
                            &mut self.sound_events,
                            &self.team_script_vm,
                            &self.houses,
                            self.zone_grid.as_ref(),
                            &self.path_grid,
                            &self.resolved_terrain,
                            &self.shared_cell_dummy,
                            self.overlay_grid.as_ref(),
                            &self.ares_firestorm,
                            &self.trigger_runtime,
                            id,
                            5,
                            false,
                            rules,
                        );
                        self.apply_call_follow_ups(rules, effects);
                        answer?;
                    }
                }
            }
        }

        if !fraidycat {
            return Ok(false);
        }
        let Some(actor) = self.substrate.entities.get(id) else {
            return Ok(false);
        };
        let fear = actor
            .infantry
            .as_ref()
            .ok_or("Infantry panic requires its class runtime")?
            .fear_level;
        if fear <= PRONE_THRESHOLD {
            return Ok(false);
        }
        let doing = actor
            .mission_leaf
            .as_infantry()
            .ok_or("Infantry panic requires its Doing leaf")?
            .doing();
        if matches!(doing, 27..=30) || actor.is_falling_down() {
            return Ok(false);
        }

        if crate::sim::movement::motion_query::is_moving(actor)
            .ok_or("Infantry panic requires active IsMoving state")?
            || actor.navigation.nav_com().is_some()
        {
            return Ok(false);
        }
        self.scatter(
            id,
            None,
            crate::sim::movement::ScatterFlags::new(true, false),
            rules,
            registry,
            effects,
        )
    }
}

const IDLE_WAIT_FRACTION_MAX: u32 = 0x7fff_fffe;

const IDLE_ROLL_MAX: u32 = 10;

const IDLE_FACING_MAX: u32 = 7;

const IDLE_FACING_STEP: u8 = crate::util::direction::FACING_UNITS_PER_DIRECTION;

const IDLE_PANIC_FEAR: u16 = 50;

const IDLE_BIASED_TYPE: &str = "COW";

const IDLE_BIAS_THRESHOLD: u32 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IdleAction {

    Nothing,

    Fidget1,

    Fidget2,

    TurnInPlace,
}

fn idle_action_for_roll(roll: u32) -> IdleAction {
    match roll {
        1 | 2 | 7 => IdleAction::Fidget2,
        3..=5 => IdleAction::Fidget1,
        6 | 8..=IDLE_ROLL_MAX => IdleAction::TurnInPlace,
        _ => IdleAction::Nothing,
    }
}

fn idle_action_ready(entity: &GameEntity, frame: u32) -> Result<bool, String> {
    use crate::sim::movement::infantry_action::{DO_GUARD, DO_READY, DO_TREAD};
    let Some(infantry) = entity.infantry.as_ref() else {
        return Ok(false);
    };
    if !infantry.idle_action_timer.due(frame) {
        return Ok(false);
    }
    let moving = crate::sim::movement::motion_query::is_moving(entity)
        .ok_or("Infantry idle action requires represented locomotor motion")?;
    let leaf = entity
        .mission_leaf
        .as_infantry()
        .ok_or("Infantry idle action requires native Doing")?;
    Ok(!moving
        && !infantry.is_prone
        && leaf.firing_sequence_latch() == 0
        && matches!(leaf.doing(), DO_READY | DO_GUARD | DO_TREAD))
}

fn set_idle_facing(entity: &mut GameEntity, facing_index: u8, frame: u32) {
    let facing_byte = facing_index.wrapping_mul(IDLE_FACING_STEP);
    entity.body_facing.snap(u16::from(facing_byte) << 8, frame);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IdleTurn {
    Refused,
    Spent,
    Fidget(i32),
    NullSourceScatter,
}

fn select_idle_action(
    entity: &mut GameEntity,
    object: &ObjectType,
    controlled_by_human: bool,
    frequency: f64,
    rng: &mut crate::sim::rng::SimRng,
    frame: u32,
    ares: bool,
) -> Result<IdleTurn, String> {
    use crate::sim::movement::infantry_action::{DO_IDLE1, DO_IDLE2};
    if !idle_action_ready(entity, frame)? {
        return Ok(IdleTurn::Refused);
    }

    let (wait, _) = crate::util::native_random::minutes_timer_frames(
        crate::util::native_x87::NativeF64Bits::from_bits(frequency.to_bits()),
        rng.next_range_u32_inclusive(0, IDLE_WAIT_FRACTION_MAX),
    );
    let infantry = entity.infantry.as_mut().expect("admitted Infantry");
    infantry.idle_action_timer.defer(frame, wait as u32);

    if object.fraidycat && !controlled_by_human && infantry.fear_level > IDLE_PANIC_FEAR {
        return Ok(IdleTurn::NullSourceScatter);
    }
    let mut roll = rng.next_range_u32_inclusive(0, IDLE_ROLL_MAX);

    let biased_type = if ares {
        if entity.emp_remaining() > 0 {
            roll = frame;
            false
        } else {
            object.techno_combat().roles().is_cow()
        }
    } else {
        object.id.eq_ignore_ascii_case(IDLE_BIASED_TYPE)
    };
    if biased_type && rng.next_range_u32_inclusive(0, IDLE_ROLL_MAX) < IDLE_BIAS_THRESHOLD {
        roll = 8;
    }
    Ok(match idle_action_for_roll(roll) {
        IdleAction::Fidget1 => IdleTurn::Fidget(DO_IDLE1),
        IdleAction::Fidget2 => IdleTurn::Fidget(DO_IDLE2),
        IdleAction::TurnInPlace => {
            let index = rng.next_range_u32_inclusive(0, IDLE_FACING_MAX) as u8;
            set_idle_facing(entity, index, frame);
            if roll == 8 && (biased_type || (object.fraidycat && !controlled_by_human)) {
                IdleTurn::NullSourceScatter
            } else {
                IdleTurn::Spent
            }
        }
        IdleAction::Nothing => IdleTurn::Spent,
    })
}

impl crate::sim::world::Simulation {

    pub(crate) fn infantry_idle_action(
        &mut self,
        id: u64,
        rules: &crate::rules::ruleset::RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<bool, String> {
        let Some(actor) = self.substrate.entities.get(id) else {
            return Ok(false);
        };

        if actor.category() != crate::map::entities::EntityCategory::Infantry {
            return Ok(false);
        }
        let object = self
            .object_type(actor.type_ref(), rules)
            .ok_or("Infantry idle action requires its native type")?;
        let controlled_by_human = owner_is_human(&self.session, &self.houses, actor.owner());
        let turn = select_idle_action(
            self.substrate
                .entities
                .get_mut(id)
                .expect("retained Infantry"),
            object,
            controlled_by_human,
            rules.general.idle_action_frequency,
            &mut self.scenario_rng,
            self.session.binary_frame(),
            rules.ares_form(),
        )?;
        match turn {
            IdleTurn::Refused => return Ok(false),
            IdleTurn::Fidget(action) => {

                let answer = infantry_do_action(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.debug_tools,
                    &mut self.scenario_rng,
                    &self.fog,
                    &self.house_alliances,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &self.team_script_vm,
                    &self.houses,
                    self.zone_grid.as_ref(),
                    &self.path_grid,
                    &self.resolved_terrain,
                    &self.shared_cell_dummy,
                    self.overlay_grid.as_ref(),
                    &self.ares_firestorm,
                    &self.trigger_runtime,
                    id,
                    action,
                    false,
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);
                answer?;
                if action == crate::sim::movement::infantry_action::DO_IDLE2 {
                    infantry_idle_comment(
                        &self.substrate.entities,
                        &self.interner,
                        &self.session,
                        &mut self.main_rng,
                        &self.fog,
                        &self.house_alliances,
                        &mut self.sound_events,
                        &self.houses,
                        self.resolved_terrain.as_ref(),
                        &self.super_weapons,
                        id,
                        rules,
                        effects,
                    );
                }
            }
            IdleTurn::NullSourceScatter => {

                self.scatter(
                    id,
                    None,
                    crate::sim::movement::ScatterFlags::new(true, false),
                    rules,
                    registry,
                    effects,
                )?;
            }
            IdleTurn::Spent => {}
        }
        Ok(true)
    }
}

pub(crate) fn infantry_idle_comment(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &crate::sim::intern::StringInterner,
    session: &ScenarioSession,
    main_rng: &mut crate::sim::rng::SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &crate::sim::houses::Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let Some(actor) = entities.get(id) else {
        return;
    };
    if actor.seldom.selection.is_selected()
        || !house_is_human_player(session, houses, actor.owner())
    {
        return;
    }
    let Some(comment) = interner
        .object_type(actor.type_ref(), rules)
        .and_then(|object| object.voice_comment.first())
    else {
        return;
    };
    if main_rng.next_range_i32_inclusive(0, 2) != 0 {
        return;
    }
    let event = crate::sim::world::SimSoundEvent::voc_at_location(
        rules.sound_name(comment),
        actor,
        terrain,
    );
    sounds.emit(event);
    effects.flush_sound(
        || {
            client_world(
                session,
                interner,
                houses,
                alliances,
                fog,
                terrain,
                entities,
                &*sounds,
                super_weapons,
            )
        },
        rules,
    );
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn tick_idle_actions(
    entities: &mut crate::sim::entity_store::EntityStore,
    order: &[u64],
    houses: &crate::sim::houses::Houses,
    rules: &crate::rules::ruleset::RuleSet,
    interner: &crate::sim::intern::StringInterner,
    rng: &mut crate::sim::rng::SimRng,
    frame: u32,
) -> Vec<(u64, i32)> {
    let mut fidgets = Vec::with_capacity(order.len());
    for &id in order {
        let Some(entity) = entities.get_mut(id) else {
            continue;
        };
        if (entity.lifecycle.in_limbo() && !entity.passenger_role().in_open_transport())
            || !entity.is_active()
            || entity.ai_frozen()
        {
            continue;
        }
        let type_name = interner.resolve(entity.type_ref());
        let Some(obj) = rules.object(type_name) else {
            continue;
        };
        let controlled_by_human = houses.get(&entity.owner()).is_some_and(|house| {
            house.is_controlled_by_human(crate::rules::rule_policy::RulePolicy::stock_campaign())
        });
        if let IdleTurn::Fidget(action) = select_idle_action(
            entity,
            obj,
            controlled_by_human,
            rules.general.idle_action_frequency,
            rng,
            frame,
            rules.ares_form(),
        )
        .expect("native idle fixture requires represented Infantry state")
        {
            fidgets.push((id, action));
        }
    }
    fidgets
}

pub fn is_prone_for_damage(entity: &GameEntity) -> bool {
    entity.infantry.is_some_and(|infantry| infantry.is_prone)
}

pub fn apply_prone_speed(speed: SimFixed, crawls: bool, multiplier: Option<f64>) -> SimFixed {
    if speed <= SIM_ZERO {
        return speed;
    }
    let whole_speed = speed.to_num::<i32>().max(0);
    if let Some(multiplier) = multiplier {
        return SimFixed::from_num((f64::from(whole_speed) * multiplier) as i32);
    }
    let adjusted = if crawls {
        (whole_speed.saturating_mul(2) + 2) / 3
    } else {
        whole_speed + whole_speed / 2
    };
    SimFixed::from_num(adjusted)
}

#[cfg(all(test, tests_sim_h_o))]
#[path = "infantry_damage_fear_tests.rs"]
mod damage_fear_tests;

#[cfg(all(test, tests_sim_h_o))]
mod tests {
    use super::*;
    use crate::map::entities::EntityCategory;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::combat::Health;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::infantry::InfantryRuntime;
    use crate::sim::intern::test_intern;

    fn rules_for(section: &str) -> RuleSet {
        rules_with_art(section, &IniFile::empty())
    }

    fn rules_with_art(section: &str, art: &IniFile) -> RuleSet {
        RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(&format!(
                "[InfantryTypes]\n0=E1\n\n[VehicleTypes]\n\n[AircraftTypes]\n\n[BuildingTypes]\n\n[E1]\nStrength=100\nArmor=flak\nSpeed=4\n{section}\n"
            )),
            art,
        )
        .expect("rules should parse")
    }

    fn infantry_obj(section: &str, crawls: bool) -> crate::rules::object_type::ObjectType {
        let rules = rules_for(section);
        let mut obj = rules.object("E1").expect("E1").clone();
        obj.crawls = crawls;
        obj
    }

    fn infantry(hp: i32) -> GameEntity {
        use crate::sim::mission::state::MissionTestFixture;
        use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};

        let mut e = GameEntity::new_at_frame_zero_for_test(
            1,
            0,
            0,
            0,
            0,
            test_intern("Test"),
            Health::new(hp),
            test_intern("E1"),
            EntityCategory::Infantry,
            0,
            5,
            false,
        );
        e.infantry = Some(InfantryRuntime::new());

        e.lifecycle.set_in_limbo_for_test(false);
        e.mission.apply_test_fixture(MissionTestFixture {
            current: MissionId::from_known(MissionType::Guard),
            suspended: MissionId::NONE,
            queued: MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: 0,
            ai_counter: 0,
            dispatch_timer: MissionDispatchTimer::at_frame(0),
        });
        e
    }

    #[test]
    fn wide_damage_and_live_signed_strength_reach_native_fear_ladder() {
        let mut obj = infantry_obj("", false);
        let mut entity = infantry(100);
        obj.strength = 100;
        apply_fear_from_damage(&obj, &mut entity, 65536, true, 0.25, 0.5);
        assert_eq!(entity.infantry.as_ref().unwrap().fear_level, 100);
        obj.strength = -100;
        apply_fear_from_damage(&obj, &mut entity, 65536, false, 0.25, 0.5);
        assert_eq!(entity.infantry.as_ref().unwrap().fear_level, 150);
        obj.strength = 400;
        apply_fear_from_damage(&obj, &mut entity, 65536, false, 0.25, 0.5);
        assert_eq!(entity.infantry.as_ref().unwrap().fear_level, 200);

        obj.strength = 100;
        apply_fear_from_damage(&obj, &mut entity, 65536, false, 2.0, 0.5);
        assert_eq!(entity.infantry.as_ref().unwrap().fear_level, 225);
    }

    #[test]
    fn hit_inside_the_latch_band_snaps_fear_back_up() {

        let rules = rules_for("");
        let obj = rules.object("E1").unwrap();
        for start in [1u16, 40, FEAR_LATCH_CEILING] {
            let mut e = infantry(90);
            e.infantry.as_mut().unwrap().fear_level = start;
            apply_fear_from_damage(obj, &mut e, 10, true, 0.25, 0.5);
            assert_eq!(
                e.infantry.unwrap().fear_level,
                FIRST_HIT_FEAR,
                "fear {start} should re-latch to {FIRST_HIT_FEAR}"
            );
        }

        let rules = rules_for("Fraidycat=yes\n");
        let obj = rules.object("E1").unwrap();
        let mut e = infantry(90);
        e.infantry.as_mut().unwrap().fear_level = 40;
        apply_fear_from_damage(obj, &mut e, 10, true, 0.25, 0.5);
        assert_eq!(e.infantry.unwrap().fear_level, MAX_FEAR);
    }

    fn fear_fixture(row: &serde_json::Value) -> (crate::sim::world::Simulation, RuleSet) {
        use crate::sim::components::{DriveCoord, NavTargetRef};
        use crate::sim::house_state::HouseState;
        use crate::sim::movement::locomotor::LocomotorState;
        use crate::sim::rng::SimRng;
        use crate::sim::stage::StageClass;
        use crate::sim::timer::CdTimer;
        use crate::sim::world::Simulation;

        let input = &row["input"];
        let before = &row["before"];
        let yes_no = |key: &str, default: bool| {
            if input[key].as_bool().unwrap_or(default) {
                "yes"
            } else {
                "no"
            }
        };
        let records: String = crate::rules::infantry_sequence::NATIVE_SEQUENCE_NAMES
            .iter()
            .enumerate()
            .map(|(action, name)| {
                let absent = input["absent"].as_bool().unwrap_or(false)
                    && input["request"].as_u64() == Some(action as u64);
                format!("{name}=0,{},0\n", if absent { 0 } else { 6 })
            })
            .collect();
        let art = IniFile::from_str(&format!(
            "[E1]\nSequence=FearFixture\nCrawls={}\n[FearFixture]\n{records}",
            yes_no("crawls", true)
        ));
        let mut rules = rules_with_art(
            &format!(
                "Locomotor={{4A582744-9839-11d1-B709-00A024DDAFD1}}\n\
                 Fearless={}\nFraidycat={}\n",
                yes_no("fearless", false),
                yes_no("fraidycat", false)
            ),
            &art,
        );
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));

        assert_eq!(
            rules.object("E1").unwrap().crawls,
            input["crawls"].as_bool().unwrap_or(true),
            "supplied native Crawls input: {}",
            input["name"]
        );
        let mut sim = Simulation::with_seed(31);
        sim.session.set_binary_frame_for_test(100);
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(
                input["game_mode_nonzero"].as_bool().unwrap_or(true),
            ),
        );
        *sim.scenario_rng = SimRng::new(31);
        *sim.main_rng = SimRng::new(31);
        *sim.mapgen_rng = SimRng::new(31);
        let owner = sim.interner.intern("FearOwner");
        let mut house = HouseState::new(
            owner,
            0,
            None,
            input["human"].as_bool().unwrap_or(false),
            0,
            10,
        );
        house.set_player_control_for_test(input["player_control"].as_bool().unwrap_or(false));
        sim.houses.register(house);
        let mut actor = GameEntity::new_at_frame_zero_for_test(
            1,
            0,
            0,
            0,
            0,
            owner,
            Health::new(100),
            sim.interner.intern("E1"),
            EntityCategory::Infantry,
            0,
            5,
            false,
        );
        actor.lifecycle.set_in_limbo_for_test(false);
        actor.set_falling_down_for_test(input["object_is_falling_down"].as_bool().unwrap_or(false));
        actor
            .mission_leaf
            .set_infantry_doing_verified(before["doing"].as_i64().unwrap() as i32)
            .unwrap();
        actor.infantry = Some(InfantryRuntime::new());
        let infantry = actor.infantry.as_mut().unwrap();
        infantry.fear_level = before["fear"].as_u64().unwrap() as u16;
        infantry.is_prone = before["prone"] != 0;
        let mut loco = LocomotorState::from_object_type(rules.object("E1").unwrap(), 100);
        if input["moving"].as_bool().unwrap_or(false) {

            loco.set_walk_destination(Some(DriveCoord {
                x: 2880,
                y: 2624,
                z: 0,
            }));
        }
        actor.locomotor = Some(loco);
        if input["nav"].as_bool().unwrap_or(false) {
            actor
                .navigation
                .set_nav_com_for_test(Some(NavTargetRef::cell(4, 4)));
        }
        actor.install_native_stage_fixture(StageClass::from_native_fixture(
            before["stage"].as_i64().unwrap() as i32,
            before["changed"].as_u64().unwrap() as u8,
            CdTimer::from_raw(
                before["timer_start"].as_i64().unwrap() as i32,
                before["timer_duration"].as_i64().unwrap() as i32,
            ),
            before["rate"].as_i64().unwrap() as i32,
            before["increment"].as_i64().unwrap() as i32,
        ));
        sim.substrate.entities.insert(actor);
        (sim, rules)
    }

    fn assert_native_fear_state(
        entities: &crate::sim::entity_store::EntityStore,
        scenario_rng: &crate::sim::rng::SimRng,
        main_rng: &crate::sim::rng::SimRng,
        mapgen_rng: &crate::sim::rng::SimRng,
        row: &serde_json::Value,
    ) {
        use serde_json::json;
        let expected = &row["after"];
        let name = row["input"]["name"].as_str().unwrap();
        let actor = entities.get(1).unwrap();
        let infantry = actor.infantry.as_ref().unwrap();
        assert_eq!(
            infantry.fear_level,
            expected["fear"].as_u64().unwrap() as u16,
            "{name}: fear"
        );
        assert_eq!(infantry.is_prone, expected["prone"] != 0, "{name}: prone");
        assert_eq!(
            actor.mission_leaf.as_infantry().unwrap().doing(),
            expected["doing"].as_i64().unwrap() as i32,
            "{name}: Doing"
        );
        assert_eq!(
            serde_json::to_value(actor.native_stage()).unwrap(),
            json!({
                "value": expected["stage"], "changed": expected["changed"],
                "timer": {"start_frame": expected["timer_start"], "duration": expected["timer_duration"]},
                "rate": expected["rate"], "increment": expected["increment"],
            }),
            "{name}: retained native stage including refused actions"
        );
        assert_eq!(
            crate::sim::movement::motion_query::is_moving(actor),
            Some(expected["moving"] != 0),
            "{name}: actual motion"
        );
        for (stream, rng) in [
            ("scenario", scenario_rng.native_state_hex()),
            ("main", main_rng.native_state_hex()),
            ("mapgen", mapgen_rng.native_state_hex()),
        ] {
            assert_eq!(
                rng,
                row["rng_after"][stream].as_str().unwrap(),
                "{name}: full {stream} state"
            );
        }
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn retail_weedguy_keeps_the_constructor_crawls() {
        let Some(rules) = retail_e1_rules() else {
            return;
        };
        assert!(rules.object("WEEDGUY").unwrap().crawls);
    }

    #[test]
    fn repeated_hit_adds_by_health_and_clamps() {
        let rules = rules_for("");
        let obj = rules.object("E1").unwrap();
        for (hp, expected) in [(80, 112), (50, 125), (25, 150)] {
            let mut e = infantry(hp);
            e.infantry.as_mut().unwrap().fear_level = 100;
            apply_fear_from_damage(obj, &mut e, 1, true, 0.25, 0.5);
            assert_eq!(e.infantry.unwrap().fear_level, expected);
        }
        let mut e = infantry(25);
        e.infantry.as_mut().unwrap().fear_level = 290;
        apply_fear_from_damage(obj, &mut e, 1, true, 0.25, 0.5);
        assert_eq!(e.infantry.unwrap().fear_level, MAX_FEAR);
    }

    #[test]
    fn fearless_type_and_abilities_block_application() {
        let rules = rules_for("Fearless=yes\n");
        let obj = rules.object("E1").unwrap();
        let mut e = infantry(90);
        apply_fear_from_damage(obj, &mut e, 1, true, 0.25, 0.5);
        apply_panic_force(obj, &mut e);
        assert_eq!(e.infantry.unwrap().fear_level, 0);

        let rules = rules_for("VeteranAbilities=FEARLESS\n");
        let obj = rules.object("E1").unwrap();
        let mut e = infantry(90);
        e.veterancy.set_rank_for_test(100);
        apply_fear_from_damage(obj, &mut e, 1, true, 0.25, 0.5);
        assert_eq!(e.infantry.unwrap().fear_level, 0);

        let rules = rules_for("EliteAbilities=FEARLESS\n");
        let obj = rules.object("E1").unwrap();
        let mut e = infantry(90);
        e.veterancy.set_rank_for_test(200);
        apply_panic_force(obj, &mut e);
        assert_eq!(e.infantry.unwrap().fear_level, 0);
    }

    fn native_rng_state(rng: &crate::sim::rng::SimRng) -> serde_json::Value {
        let state = rng.logical_view();
        serde_json::json!({
            "disabled": state.disabled,
            "index_a": state.index_a,
            "index_b": state.index_b,
            "state": state.words,
        })
    }

    fn retail_e1_rules() -> Option<RuleSet> {
        use crate::rules::native_processing::RulesLayerStack;
        let ini = crate::rules::retail_ini_fixture::retail_ini("rulesmd.ini")?;
        let art = crate::rules::retail_ini_fixture::retail_ini("artmd.ini")?;
        let layers = RulesLayerStack::new(ini);
        let mut rules =
            RuleSet::from_processed_rules(&layers.process_with_fixed_art(&art).unwrap()).unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
        Some(rules)
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn a_frightened_computer_civilian_scatters_on_its_idle_turn() {
        use crate::sim::components::NavTargetRef;
        use crate::sim::movement::infantry_action::DO_READY;
        let Some(rules) = retail_e1_rules() else {
            return;
        };
        assert!(rules.object("CIV1").unwrap().fraidycat);
        let run = |owner: &str| {
            let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x51CE60);
            let civilian = sim
                .spawn_object("CIV1", owner, 10, 10, 0, &rules)
                .expect("CIV1 spawns");
            let frame = sim.session.binary_frame();
            let actor = sim.substrate.entities.get_mut(civilian).unwrap();
            actor
                .mission_leaf
                .set_infantry_doing_verified(DO_READY)
                .unwrap();
            let infantry = actor.infantry.as_mut().unwrap();
            infantry.set_fear_level_for_test(IDLE_PANIC_FEAR + 1);

            infantry.idle_action_timer = crate::sim::mission::MissionTimer::armed(frame, 0);

            let mut replay = sim.scenario_rng.clone();
            let ((), wait) = crate::sim::rng::trace_draws(|| {
                replay.next_range_u32_inclusive(0, IDLE_WAIT_FRACTION_MAX);
            });
            let (admitted, draws) = crate::sim::rng::trace_draws(|| {
                sim.infantry_idle_action(
                    civilian,
                    &rules,
                    None,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .unwrap()
            });
            let nav = sim
                .substrate
                .entities
                .get(civilian)
                .unwrap()
                .navigation
                .nav_com();

            let word =
                |draw: &serde_json::Value| (draw["before_indices"].clone(), draw["value"].clone());
            let scatter_draws =
                (draws.first().map(word) == wait.first().map(word)).then(|| draws.len() - 1);
            (admitted, scatter_draws, nav)
        };
        let (admitted, scatter_draws, nav) = run("Russians");
        assert!(admitted);
        assert!(
            scatter_draws.is_some_and(|draws| draws > 0),
            "the idle wait, then the Scatter's draws: {scatter_draws:?}"
        );
        let Some(NavTargetRef::Cell { rx, ry }) = nav else {
            panic!("no scatter destination: {nav:?}");
        };
        assert!((rx, ry) != (10, 10) && rx.abs_diff(10) <= 1 && ry.abs_diff(10) <= 1);
        assert_eq!(run("Americans").2, None);
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn second_fidget_draws_main_for_a_human_players_voice_comment() {
        use crate::rules::sound_ini::SoundRegistry;
        use crate::sim::movement::infantry_action::DO_READY;
        use crate::sim::rng::SimRng;
        let Some(mut rules) = retail_e1_rules() else {
            return;
        };
        let sounds = SoundRegistry::from_ini(&IniFile::from_str("[SoundList]\n0=Hi\n1=Bye\n"));
        rules
            .bind_type_sound_references(&IniFile::from_str("[E1]\nVoiceComment=Hi,Bye\n"), &sounds);
        assert_eq!(rules.object("E1").unwrap().voice_comment, ["Hi", "Bye"]);

        let scenario_seed = (0..64)
            .find(|&seed| {
                let mut rng = SimRng::new(seed);
                rng.next_range_u32_inclusive(0, IDLE_WAIT_FRACTION_MAX);
                let roll = rng.next_range_u32_inclusive(0, IDLE_ROLL_MAX);
                idle_action_for_roll(roll) == IdleAction::Fidget2
            })
            .unwrap();

        let run = |owner: &str, arena_seed: u64| {
            let mut sim = crate::sim::arena_fixture::rival_arena(&rules, arena_seed);
            let man = sim.spawn_object("E1", owner, 10, 10, 0, &rules).unwrap();
            let frame = sim.session.binary_frame();
            let actor = sim.substrate.entities.get_mut(man).unwrap();
            actor
                .mission_leaf
                .set_infantry_doing_verified(DO_READY)
                .unwrap();
            actor.infantry.as_mut().unwrap().idle_action_timer =
                crate::sim::mission::MissionTimer::armed(frame, 0);
            *sim.scenario_rng = SimRng::new(scenario_seed);
            sim.sound_events.clear_for_test();
            let before = sim.main_rng.clone();
            assert!(
                sim.infantry_idle_action(man, &rules, None, &mut Default::default())
                    .unwrap()
            );
            let comments: Vec<String> = sim
                .sound_events
                .iter()
                .filter_map(|event| match event {
                    crate::sim::world::SimSoundEvent::VocAt { sound_id, .. } => {
                        Some(sound_id.name_in(&rules).to_string())
                    }
                    _ => None,
                })
                .collect();
            (before, sim.main_rng.state(), comments)
        };

        let (mut before, after, comments) = (0..64)
            .map(|arena_seed| run("Americans", arena_seed))
            .find(|(before, ..)| before.clone().next_range_i32_inclusive(0, 2) == 0)
            .unwrap();
        before.next_range_i32_inclusive(0, 2);
        assert_eq!(after, before.state(), "exactly one Main RandomRanged(0, 2)");
        assert_eq!(comments, ["Hi"]);
        let (before, after, comments) = run("Russians", 0);
        assert_eq!(after, before.state(), "no Main draw");
        assert!(comments.is_empty());
    }

    #[test]
    fn prone_speed_rounding_is_exact() {
        assert_eq!(
            apply_prone_speed(SimFixed::from_num(10), true, None),
            SimFixed::from_num(7)
        );
        assert_eq!(
            apply_prone_speed(SimFixed::from_num(11), true, None),
            SimFixed::from_num(8)
        );
        assert_eq!(
            apply_prone_speed(SimFixed::from_num(10), false, None),
            SimFixed::from_num(15)
        );
        assert_eq!(
            apply_prone_speed(SimFixed::from_num(11), false, None),
            SimFixed::from_num(16)
        );
    }

    #[test]
    fn phobos_prone_multiplier_truncates_the_double_product() {
        for (speed, multiplier, expected) in [
            (10, 0.67, 6),
            (11, 0.67, 7),
            (10, 1.5, 15),
            (11, 1.5, 16),
            (3, 0.67, 2),
            (3, 2.0, 6),
            (5, 0.5, 2),

            (1, 0.67, 0),
        ] {
            assert_eq!(
                apply_prone_speed(SimFixed::from_num(speed), true, Some(multiplier)),
                SimFixed::from_num(expected),
                "{speed} x {multiplier}"
            );
        }
        assert_eq!(
            apply_prone_speed(SimFixed::from_num(0), true, Some(0.67)),
            SimFixed::from_num(0)
        );
    }
}

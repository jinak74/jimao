use crate::rules::phobos_shields::ShieldType;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::EntityDamageEvent;
use crate::sim::combat::damage::DefenceDivisors;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::timer::CdTimer;
use crate::sim::world::Simulation;

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub(crate) struct ShieldTimer {
    timer: CdTimer,
    started: bool,
}

impl ShieldTimer {
    fn start(&mut self, frame: i32, duration: i32) {
        self.timer.start(frame, duration);
        self.started = true;
    }

    fn stop(&mut self) {
        self.timer = CdTimer::default();
        self.started = false;
    }

    fn pause(&mut self, frame: i32) {
        if self.started {
            self.timer.pause(frame);
        }
    }

    fn resume_if_paused(&mut self, frame: i32) {
        if self.started && !timer_started(self.timer) {
            self.timer.resume(frame);
        }
    }

    fn has_started(self) -> bool {
        timer_started(self.timer)
    }

    fn completed(self, frame: i32) -> bool {
        self.has_started() && self.timer.expired(frame)
    }

    fn in_progress(self, frame: i32) -> bool {
        self.has_started() && !self.timer.expired(frame)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct ShieldTimers {
    pub(crate) self_healing_combat_restart: ShieldTimer,
    pub(crate) self_healing: ShieldTimer,
    pub(crate) respawn_combat_restart: ShieldTimer,
    pub(crate) respawn: ShieldTimer,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ShieldState {
    type_name: String,
    hp: i32,
    online: bool,
    temporal: bool,
    self_healing_enabled: bool,

    #[cfg_attr(
        not(feature = "phobos"),
        expect(dead_code, reason = "only the Phobos state hash reads it so far")
    )]
    last_break_frame: u32,
    timers: ShieldTimers,
}

impl ShieldState {

    pub(crate) fn new(type_name: String, initial_strength: i32, strength: i32) -> Self {
        Self {
            type_name,
            hp: initial_strength.min(strength),
            online: true,
            temporal: false,
            self_healing_enabled: true,
            last_break_frame: 0,
            timers: ShieldTimers::default(),
        }
    }

    pub fn type_name(&self) -> &str {
        &self.type_name
    }

    pub fn hp(&self) -> i32 {
        self.hp
    }

    pub fn is_active(&self) -> bool {
        self.hp > 0 && self.online
    }

    pub fn online(&self) -> bool {
        self.online
    }

    pub fn broken_non_respawning(&self, ty: &ShieldType) -> bool {
        self.hp <= 0 && ty.respawn() == 0.0
    }
}

fn timer_started(timer: CdTimer) -> bool {
    timer.start_frame() != crate::sim::timer::PAUSED_START_FRAME
}

fn percentage_amount(status: f64, strength: i32) -> i32 {
    if status == 0.0 {
        return 0;
    }
    if (-1.0..=1.0).contains(&status) {
        (f64::from(strength) * status).round() as i32
    } else {
        status.trunc() as i32
    }
}

fn safe_multiply(value: i32, multiplier: f64) -> i32 {
    let product = f64::from(value) * multiplier;
    if product > f64::from(i32::MAX) {
        i32::MAX
    } else if product < f64::from(i32::MIN) {
        i32::MIN
    } else {
        product as i32
    }
}

fn clamp_native(value: i32, min: i32, max: i32) -> i32 {
    if value < min {
        min
    } else if value > max {
        max
    } else {
        value
    }
}

fn shield_armor(
    ty: &ShieldType,
    object: Option<&crate::rules::object_type::ObjectType>,
) -> crate::rules::armor::ArmorId {
    if ty.inherit_armor_from_techno()
        && let Some(object) = object
    {
        let allowed = ty.inherit_armor_allowed().is_empty()
            || ty
                .inherit_armor_allowed()
                .iter()
                .any(|name| name.eq_ignore_ascii_case(&object.id))
                && !ty
                    .inherit_armor_disallowed()
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(&object.id));
        if allowed {
            return object.armor_id();
        }
    }
    crate::rules::armor::armor_index(ty.armor())
}

pub(crate) fn can_target_house(
    warhead: &crate::rules::warhead_type::WarheadType,
    source_house: Option<crate::sim::intern::InternedId>,
    target_owner: crate::sim::intern::InternedId,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &Houses,
) -> bool {
    let Some(source) = source_house else {
        return true;
    };
    if !warhead.affects_neutral
        && houses
            .get(&target_owner)
            .is_some_and(|house| house.multiplay_passive())
    {
        return false;
    }
    let affects_allies = warhead.affects_allies;
    if warhead.affects_owner.unwrap_or(affects_allies) && target_owner == source {
        return true;
    }
    let allied = alliances.is_allied(interner, source, target_owner);
    if affects_allies && allied {
        return target_owner != source;
    }
    warhead.affects_enemies && !allied
}

pub(crate) struct ShieldReceipt {
    pub(crate) remaining: i32,

    pub(crate) shield_damage_positive: bool,
}

pub(crate) fn pre_receive_damage(
    entities: &mut EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    rules: &RuleSet,
    event: &EntityDamageEvent,
    receiver_input: i32,
    divisors: &DefenceDivisors,
) -> Option<ShieldReceipt> {
    let result = shield_stage(
        &*entities,
        interner,
        session,
        alliances,
        houses,
        rules,
        event,
        receiver_input,
        divisors,
    )?;
    if let Some(target) = entities.get_mut(event.target_id) {
        target.seldom.shield = Some(result.state);
    }
    Some(ShieldReceipt {
        remaining: result.remaining,
        shield_damage_positive: result.shield_damage_positive,
    })
}

fn shield_stage(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    rules: &RuleSet,
    event: &EntityDamageEvent,
    receiver_input: i32,
    divisors: &DefenceDivisors,
) -> Option<ShieldStageResult> {

    if event.receiver_flags.ignore_defenses {
        return None;
    }
    let target = entities.get(event.target_id)?;
    let target_type = interner.object_type(target.type_ref(), rules)?;
    let warhead = interner.warhead_type(event.warhead_ref, rules)?;
    let frame = session.binary_frame() as i32;

    let mut state = target.seldom.shield.clone()?;
    let ty = rules.shield_type(state.type_name())?;
    let shield_was_active = state.is_active();

    let mut shield_damage_positive = false;
    let shield_return = (|| {

        let mut remaining = receiver_input;
        if !shield_was_active || state.temporal || receiver_input == 0 {
            return remaining;
        }

        let invulnerable = target.invulnerability.as_ref().is_some_and(|invuln| {
            crate::sim::superweapon::invulnerability::is_invulnerable(
                Some(invuln),
                session.binary_frame(),
            )
        });
        if invulnerable {
            return remaining;
        }

        if can_be_penetrated(&state, ty, warhead) {
            return remaining;
        }
        if target_type.immune {
            return remaining;
        }
        let type_immune = target_type.type_immune
            && entities.get(event.attacker_id).is_some_and(|source| {
                source.type_ref() == target.type_ref() && source.owner() == target.owner()
            });
        if type_immune {
            return remaining;
        }

        let source_house = event.source_house.or_else(|| {
            entities
                .get(event.attacker_id)
                .map(|attacker| attacker.owner())
        });
        let armor = shield_armor(ty, Some(target_type));
        let arms_multiplier = warhead.interaction(armor).multiplier();
        let apply_armor_mult = ty.apply_armor_mult(rules.shield_globals.apply_armor_mult);

        let mut armor_multiplier = 1.0;
        let (shield_damage, health_damage) = if can_target_house(
            warhead,
            source_house,
            target.owner(),
            interner,
            alliances,
            houses,
        ) && !warhead.temporal
        {
            let n_damage = if receiver_input >= 0 {
                let mut n_damage = receiver_input;
                if apply_armor_mult {
                    armor_multiplier = divisor_multiplier(divisors);

                    n_damage = if armor_multiplier == 0.0 {
                        0
                    } else {
                        ((f64::from(n_damage) / armor_multiplier) as i32).max(0)
                    };
                }
                crate::sim::combat::damage::kernel::apply_warhead_damage(
                    n_damage,
                    warhead.cell_spread_f64,
                    warhead.percent_at_max_f64,
                    arms_multiplier,
                    event.distance_leptons,
                    session.no_damage(),
                    rules.combat_damage.max_damage,
                )
            } else {
                -crate::sim::combat::damage::kernel::apply_warhead_damage(
                    -receiver_input,
                    warhead.cell_spread_f64,
                    warhead.percent_at_max_f64,
                    arms_multiplier,
                    event.distance_leptons,
                    session.no_damage(),
                    rules.combat_damage.max_damage,
                )
            };

            let affects = warhead.shield.affects(state.type_name());
            let absorb = if affects {
                warhead
                    .shield
                    .absorb_percent
                    .unwrap_or_else(|| ty.absorb_percent())
            } else {
                ty.absorb_percent()
            };
            let pass = if affects {
                warhead
                    .shield
                    .pass_percent
                    .unwrap_or_else(|| ty.pass_percent())
            } else {
                ty.pass_percent()
            };
            (
                (f64::from(n_damage) * absorb) as i32,
                (f64::from(receiver_input) * pass) as i32,
            )
        } else {
            (0, 0)
        };

        let original_shield_damage = shield_damage;
        let min = warhead
            .shield
            .received_minimum
            .unwrap_or_else(|| ty.received_damage_minimum());
        let max = warhead
            .shield
            .received_maximum
            .unwrap_or_else(|| ty.received_damage_maximum());
        let shield_damage = clamp_native(
            shield_damage,
            safe_multiply(min, warhead.shield.received_min_multiplier),
            safe_multiply(max, warhead.shield.received_max_multiplier),
        );

        if shield_damage > 0 {

            shield_damage_positive = true;
            let residue = shield_damage - state.hp;
            if residue >= 0 {
                if ty.absorb_over_damage() {
                    break_shield(&mut state, ty, frame);
                    remaining = health_damage;
                } else {
                    let verses = f64::from_bits(arms_multiplier.bits());
                    let raw_residue =
                        f64::from(original_shield_damage - state.hp) * armor_multiplier / verses;
                    let actual_residue = raw_residue.max(0.0) as i32;
                    break_shield(&mut state, ty, frame);
                    remaining = actual_residue.wrapping_add(health_damage);
                }
            } else {
                state.hp = -residue;
                remaining = health_damage;
            }
        } else if shield_damage < 0 {
            let lost = ty.strength().wrapping_sub(state.hp);
            if lost == 0 {
                let mut result = receiver_input;
                let verses = f64::from_bits(
                    warhead
                        .interaction(target_type.armor_id())
                        .multiplier()
                        .bits(),
                );
                if f64::from(result) * verses > 0.0 {
                    result = 0;
                }
                remaining = result;
            } else {
                let remain_lost = lost.wrapping_add(shield_damage);
                if remain_lost < 0 {
                    state.hp = ty.strength();
                } else {
                    state.hp = state.hp.wrapping_sub(shield_damage);
                }
                remaining = 0;
            }
        } else {
            remaining = health_damage;
        }
        remaining
    })();

    let remaining = if shield_was_active && shield_return >= 0 {
        shield_return
    } else {
        receiver_input
    };
    let restart = restart_is_due(
        receiver_input,
        remaining,
        shield_was_active,
        warhead,
        restart_armor(&state, ty, warhead, target_type),
    );
    Some(finish_stage(
        state,
        ty,
        frame,
        remaining,
        restart,
        shield_damage_positive,
    ))
}

#[cfg(feature = "phobos")]
pub(crate) fn warhead_armor_for_target(
    interner: &StringInterner,
    rules: &crate::rules::ruleset::RuleSet,
    entity: &crate::sim::game_entity::GameEntity,
    warhead: &crate::rules::warhead_type::WarheadType,
) -> crate::rules::armor::ArmorId {
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return crate::rules::armor::ArmorId::NONE;
    };
    let Some(state) = entity.seldom.shield.as_ref() else {
        return object.armor_id();
    };
    let Some(ty) = rules.shield_type(state.type_name()) else {
        return object.armor_id();
    };
    restart_armor(state, ty, warhead, object)
}

fn can_be_penetrated(
    state: &ShieldState,
    ty: &ShieldType,
    warhead: &crate::rules::warhead_type::WarheadType,
) -> bool {
    if !warhead.shield.penetration_allowed(state.type_name()) {
        return false;
    }
    if warhead.psychedelic {
        !ty.immune_to_berserk()
    } else {
        warhead.shield.penetrate
    }
}

pub(crate) fn warhead_versus_armor(
    target: &crate::sim::game_entity::GameEntity,
    rules: &RuleSet,
    warhead: &crate::rules::warhead_type::WarheadType,
    target_type: &crate::rules::object_type::ObjectType,
) -> crate::rules::armor::ArmorId {
    match target
        .shield()
        .and_then(|state| Some((state, rules.shield_type(state.type_name())?)))
    {
        Some((state, ty)) => restart_armor(state, ty, warhead, target_type),
        None => target_type.armor_id(),
    }
}

fn restart_armor(
    state: &ShieldState,
    ty: &ShieldType,
    warhead: &crate::rules::warhead_type::WarheadType,
    target_type: &crate::rules::object_type::ObjectType,
) -> crate::rules::armor::ArmorId {
    if state.is_active() && !can_be_penetrated(state, ty, warhead) {
        shield_armor(ty, Some(target_type))
    } else {
        target_type.armor_id()
    }
}

fn restart_is_due(
    receiver_input: i32,
    remaining: i32,
    shield_was_active: bool,
    warhead: &crate::rules::warhead_type::WarheadType,
    armor: crate::rules::armor::ArmorId,
) -> bool {
    if shield_was_active && remaining >= 0 && receiver_input > remaining {
        return true;
    }
    if receiver_input <= 0 || warhead.psychedelic {
        return false;
    }
    receiver_input.wrapping_sub(remaining) > 0 || {
        let verses = f64::from_bits(warhead.interaction(armor).multiplier().bits());
        verses * f64::from(receiver_input) >= 1.0
    }
}

struct ShieldStageResult {
    state: ShieldState,
    remaining: i32,

    shield_damage_positive: bool,
}

fn finish_stage(
    mut state: ShieldState,
    ty: &ShieldType,
    frame: i32,
    remaining: i32,
    restart: bool,
    shield_damage_positive: bool,
) -> ShieldStageResult {
    if restart {
        restart_recovery_in_combat(&mut state, ty, frame);
    }
    ShieldStageResult {
        state,
        remaining,
        shield_damage_positive,
    }
}

fn divisor_multiplier(divisors: &DefenceDivisors) -> f64 {
    let house = f64::from(f32::from_bits(divisors.house_type_armor.bits()));
    let unit = f64::from_bits(divisors.unit_armor.bits());
    let rank = divisors
        .rank_armor
        .map_or(1.0, |value| f64::from_bits(value.bits()));
    house * unit * rank
}

fn break_shield(state: &mut ShieldState, ty: &ShieldType, frame: i32) {
    state.hp = 0;
    if ty.respawn() != 0.0 {
        state.timers.respawn.start(frame, ty.respawn_rate());
    }
    state.timers.self_healing.stop();
    state.last_break_frame = frame as u32;
}

fn restart_recovery_in_combat(state: &mut ShieldState, ty: &ShieldType, frame: i32) {
    if ty.respawn_restart_in_combat() {
        let delay = ty.respawn_restart_in_combat_delay();
        if delay > 0 {
            state.timers.respawn_combat_restart.start(frame, delay);
            state.timers.respawn.stop();
        } else if state.hp <= 0 {
            let rate = ty.respawn_rate();
            if rate != 0 {
                state.timers.respawn.start(frame, rate);
            }
        }
    }
    if ty.self_healing_restart_in_combat() {
        let delay = ty.self_healing_restart_in_combat_delay();
        if delay > 0 {
            state.timers.self_healing_combat_restart.start(frame, delay);
            state.timers.self_healing.stop();
        } else if state.hp > 0 {
            let rate = ty.self_healing_rate();
            if rate != 0 {
                state.timers.self_healing.start(frame, rate);
            }
        }
    }
}

pub(crate) fn enter_temporal(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    target: u64,
    frame: i32,
) {
    let Some(state) = substrate
        .entities
        .get_mut_if(target, |entity| {
            entity
                .seldom
                .shield
                .as_ref()
                .is_some_and(|shield| !shield.temporal)
        })
        .and_then(|entity| entity.seldom.shield.as_mut())
    else {
        return;
    };
    state.temporal = true;
    if state.hp <= 0 {
        state.timers.respawn.pause(frame);
    } else {
        state.timers.self_healing.pause(frame);
    }
}

pub(crate) fn tick(
    entities: &mut EntityStore,
    interner: &StringInterner,
    power_states: &PowerStates,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) {
    let frame = binary_frame as i32;
    let Some(entity) = entities.get(id) else {
        return;
    };
    let Some(mut state) = entity.seldom.shield.clone() else {
        return;
    };
    let Some(ty) = rules.shield_type(state.type_name()) else {
        return;
    };

    if entity.lifecycle.in_limbo() || entity.chrono_warp_latch() {
        return;
    }
    if entity.health.current() <= 0
        || !entity.lifecycle.object_alive()
        || entity.sinking.is_active()
    {
        if let Some(entity) = entities.get_mut(id) {
            entity.seldom.shield = None;
        }
        return;
    }

    state.temporal = false;

    if ty.powered() {
        let active = !entity.deactivated.is_offline()
            && crate::sim::power_system::is_building_powered(
                power_states.as_map(),
                rules,
                entity,
                interner,
            );
        if !active {
            if state.online {
                state.online = false;
            }
            if state.hp <= 0 {
                state.timers.respawn.pause(frame);
            } else {
                state.timers.self_healing.pause(frame);
            }
        } else if !state.online {
            state.online = true;
        }
    }

    if state.online && state.self_healing_enabled {

        if state.hp <= 0 {
            state.timers.respawn.resume_if_paused(frame);
            respawn(&mut state, ty, frame);
            self_healing(&mut state, ty, frame);
        } else {
            state.timers.self_healing.resume_if_paused(frame);
            self_healing(&mut state, ty, frame);
        }
    }

    if let Some(entity) = entities.get_mut(id) {
        entity.seldom.shield = Some(state);
    }
}

fn self_healing(state: &mut ShieldState, ty: &ShieldType, frame: i32) {
    if state.hp <= 0 {
        return;
    }
    if state.timers.self_healing_combat_restart.in_progress(frame) {
        return;
    }
    let rate = ty.self_healing_rate();
    if state.timers.self_healing_combat_restart.completed(frame) {
        state.timers.self_healing.start(frame, rate);
        state.timers.self_healing_combat_restart.stop();
    }

    let amount = percentage_amount(ty.self_healing(), ty.strength());
    if amount != 0 {
        if !state.timers.self_healing.has_started() && (state.hp < ty.strength() || amount < 0) {
            state.timers.self_healing.start(frame, rate);
        }
        if state.timers.self_healing.completed(frame) {
            state.hp = state.hp.wrapping_add(amount);
            if state.hp > ty.strength() {
                state.hp = ty.strength();
                state.timers.self_healing.stop();
            } else if state.hp <= 0 {
                break_shield(state, ty, frame);
            } else {
                state.timers.self_healing.start(frame, rate);
            }
        }
    }
}

#[cfg(all(test, tests_sim_p_s, feature = "phobos"))]
#[path = "shield_tests.rs"]
mod tests;

fn respawn(state: &mut ShieldState, ty: &ShieldType, frame: i32) {
    if state.hp > 0 {
        return;
    }
    if state.timers.respawn_combat_restart.in_progress(frame) {
        return;
    }
    let rate = ty.respawn_rate();
    if state.timers.respawn_combat_restart.completed(frame) {
        state.timers.respawn.start(frame, rate);
        state.timers.respawn_combat_restart.stop();
    }
    let amount = percentage_amount(ty.respawn(), ty.strength());
    if amount > 0 {
        if !state.timers.respawn.has_started() {
            state.timers.respawn.start(frame, rate);
        }
        if state.timers.respawn.completed(frame) {
            state.timers.respawn.stop();
            state.hp = amount;
        }
    }
}

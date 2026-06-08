#[cfg(feature = "phobos")]
use crate::rules::attach_effect::ExpireWeaponCondition;
use crate::rules::attach_effect::{AttachEffectType, AttachedAnimFlag};
#[cfg(feature = "phobos")]
use crate::rules::phobos_shields::AffectedHouse;
#[cfg(all(test, tests_sim_a_b, feature = "phobos"))]
use crate::sim::world::Simulation;

#[cfg(feature = "phobos")]
mod combat;
#[cfg(feature = "phobos")]
mod stats;
#[cfg(feature = "phobos")]
mod update;

#[cfg(feature = "phobos")]
pub(crate) use combat::apply_unkillable_clamp;
#[cfg(feature = "phobos")]
pub(crate) use combat::attach_effect_armor_multiplier;
#[cfg(feature = "phobos")]
pub(crate) use combat::weapon_attach_effects_allow;
#[cfg(feature = "phobos")]
pub(crate) use stats::PhobosStatMultipliers;
#[cfg(all(test, tests_sim_a_b, feature = "phobos"))]
pub(crate) use update::DiscardFacts;
#[cfg(feature = "phobos")]
pub(crate) use update::phobos_attach_effects_on_owner_change;
#[cfg(feature = "phobos")]
pub(crate) use update::record_phobos_attach_damage;
#[cfg(feature = "phobos")]
pub(crate) use update::record_phobos_attach_firing;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct AttachEffectParams {

    pub duration_override: i32,

    pub delay: i32,

    pub initial_delay: i32,

    pub recreation_delay: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct AttachEffectInstance {

    pub type_index: usize,
    remaining: i32,
    duration_override: i32,
    delay: i32,
    initial_delay: i32,
    recreation_delay: i32,
    current_delay: i32,
    should_refresh: bool,
    has_initialized: bool,

    source: Option<AttachSource>,

    is_online: bool,

    #[cfg(feature = "phobos")]
    #[serde(default)]
    anim: Option<u64>,

    #[cfg(feature = "phobos")]
    #[serde(default)]
    should_be_discarded: bool,

    #[cfg(feature = "phobos")]
    #[serde(default)]
    firing_count: i32,

    #[cfg(feature = "phobos")]
    #[serde(default)]
    received_damage_count: i32,

    #[cfg(feature = "phobos")]
    #[serde(default)]
    last_sequence_check: Option<crate::rules::animation_sequence::SequenceKind>,

    #[cfg(feature = "phobos")]
    #[serde(default)]
    armor_multiplier_timer: crate::sim::timer::CdTimer,

    #[cfg(feature = "phobos")]
    #[serde(default)]
    reflect_damage_timer: crate::sim::timer::CdTimer,
}

impl AttachEffectInstance {

    pub fn new(type_index: usize, params: AttachEffectParams, effect: &AttachEffectType) -> Self {
        let mut instance = Self {
            type_index,
            remaining: 0,
            duration_override: params.duration_override,
            delay: params.delay,
            initial_delay: params.initial_delay,
            recreation_delay: params.recreation_delay,
            current_delay: 0,
            should_refresh: false,
            has_initialized: false,
            source: None,
            is_online: true,
            #[cfg(feature = "phobos")]
            anim: None,
            #[cfg(feature = "phobos")]
            should_be_discarded: false,
            #[cfg(feature = "phobos")]
            firing_count: 0,
            #[cfg(feature = "phobos")]
            received_damage_count: 0,
            #[cfg(feature = "phobos")]
            last_sequence_check: None,
            #[cfg(feature = "phobos")]
            armor_multiplier_timer: crate::sim::timer::CdTimer::default(),
            #[cfg(feature = "phobos")]
            reflect_damage_timer: crate::sim::timer::CdTimer::default(),
        };
        instance.refresh(effect);
        instance
    }

    pub fn remaining(&self) -> i32 {
        self.remaining
    }

    pub fn current_delay(&self) -> i32 {
        self.current_delay
    }

    pub fn should_refresh(&self) -> bool {
        self.should_refresh
    }

    pub fn has_initialized(&self) -> bool {
        self.has_initialized
    }

    pub fn is_self_owned(&self) -> bool {
        self.source.is_none()
    }

    pub fn animation_phase(&self) -> bool {
        self.initial_delay <= 0
            && self.has_initialized
            && self.current_delay == 0
            && !self.should_refresh
            && self.remaining != 0
    }

    #[cfg(feature = "phobos")]
    pub fn anim(&self) -> Option<u64> {
        self.anim
    }

    pub fn has_expired(&self) -> bool {
        self.delay < 0 && self.remaining == 0
    }

    pub fn reset_if_recreatable(&mut self) -> bool {
        if self.recreation_delay < 0 {
            return false;
        }
        self.remaining = 0;
        self.current_delay = self.recreation_delay;
        self.should_refresh = true;
        true
    }

    fn refresh(&mut self, effect: &AttachEffectType) {
        self.remaining = if self.duration_override != 0 {
            self.duration_override
        } else {
            effect.duration
        };
    }

    pub fn refresh_with(&mut self, duration: i32) {
        self.remaining = duration.max(0);
    }

    pub fn is_online(&self) -> bool {
        self.is_online
    }

    pub fn online_check(&mut self, effect: &AttachEffectType, owner_active: bool) {
        if effect.powered {
            self.is_online = owner_active;
        }
    }

    fn active_ignoring_power(&self, self_owned: bool) -> bool {
        if self_owned || self.delay >= 0 {
            self.initial_delay <= 0
                && self.current_delay == 0
                && self.has_initialized
                && !self.should_refresh
        } else {
            self.remaining > 0
        }
    }

    pub fn is_active(&self, self_owned: bool) -> bool {
        self.is_online && self.active_ignoring_power(self_owned)
    }

    pub fn is_active_ignoring_power(&self, self_owned: bool) -> bool {
        self.active_ignoring_power(self_owned)
    }

    #[cfg(feature = "phobos")]
    pub fn is_flagged_discarded(&self) -> bool {
        self.should_be_discarded
    }

    #[cfg(feature = "phobos")]
    pub(crate) fn mark_discarded(&mut self) {
        self.should_be_discarded = true;
    }

    #[cfg(feature = "phobos")]
    pub(crate) fn clear_discarded(&mut self) {
        self.should_be_discarded = false;
    }

    pub fn animation_state(
        &self,
        effect: &AttachEffectType,
        under_temporal: bool,
    ) -> AttachAnimState {
        let mut state = AttachAnimState {
            show: true,
            paused: false,
            temporal: false,
        };
        let mut apply = |action: AttachedAnimFlag| match action {
            AttachedAnimFlag::None => {}
            AttachedAnimFlag::Hides => state.show = false,
            AttachedAnimFlag::Temporal => state.temporal = true,
            AttachedAnimFlag::Paused => state.paused = true,
            AttachedAnimFlag::PausedTemporal => {
                state.paused = true;
                state.temporal = true;
            }
        };
        if effect.powered && !self.is_online {
            apply(effect.animation_offline_action);
        }
        if under_temporal {
            apply(effect.animation_temporal_action);
        }
        state
    }

    pub fn tick(&mut self, effect: &AttachEffectType, discarded: bool) {
        if self.initial_delay > 0 {
            self.initial_delay -= 1;
            return;
        }
        if !self.has_initialized {
            self.has_initialized = true;
        }
        if self.current_delay > 0 {
            if !discarded {
                self.current_delay -= 1;
                if self.current_delay == 0 {
                    self.should_refresh = true;
                }
            }
            return;
        }
        if self.should_refresh {
            if !discarded {
                self.refresh(effect);
                self.should_refresh = false;
            }
            return;
        }
        if self.remaining > 0 {
            self.remaining -= 1;
        }
        if self.remaining != 0 {
            return;
        }

        if self.delay < 0 {
            return;
        }
        self.current_delay = self.delay;
        if self.delay > 0 || discarded {

            if self.delay == 0 {
                self.should_refresh = true;
            }
        } else {
            self.refresh(effect);
        }
    }
}

#[cfg(feature = "phobos")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AttachEffectWeaponShot {
    pub weapon: String,
    pub invoker: Option<u64>,

    pub house: Option<crate::sim::intern::InternedId>,
}

#[cfg(feature = "phobos")]
impl AttachEffectInstance {

    pub(crate) fn expire_weapon_shot(
        &self,
        effect: &AttachEffectType,
        condition: ExpireWeaponCondition,
        owner: u64,
        owner_house: crate::sim::intern::InternedId,
        active_count: i32,
        ignore_cumulative_count_check: bool,
    ) -> Option<AttachEffectWeaponShot> {
        if effect.cumulative
            && effect.expire_weapon_cumulative_only_once
            && (ignore_cumulative_count_check || active_count >= 1)
        {
            return None;
        }
        self.expire_weapon_shot_identity(effect, condition, owner, owner_house)
    }

    pub(crate) fn expire_weapon_shot_identity(
        &self,
        effect: &AttachEffectType,
        condition: ExpireWeaponCondition,
        owner: u64,
        owner_house: crate::sim::intern::InternedId,
    ) -> Option<AttachEffectWeaponShot> {
        let weapon = effect.expire_weapon.as_ref()?;
        if !effect.expire_weapon_trigger_on.contains(condition) {
            return None;
        }
        if effect.expire_weapon_use_invoker_as_owner {
            return Some(AttachEffectWeaponShot {
                weapon: weapon.clone(),
                invoker: self.source.and_then(|source| source.invoker),
                house: self.source.and_then(|source| source.invoker_house),
            });
        }
        Some(AttachEffectWeaponShot {
            weapon: weapon.clone(),
            invoker: Some(owner),
            house: Some(owner_house),
        })
    }

    pub(crate) fn revenge_weapon_shot(
        &self,
        effect: &AttachEffectType,
        owner: u64,
        owner_house: crate::sim::intern::InternedId,
    ) -> Option<AttachEffectWeaponShot> {
        let weapon = effect.revenge_weapon.as_ref()?;
        if effect.revenge_weapon_use_invoker_as_owner {
            return Some(AttachEffectWeaponShot {
                weapon: weapon.clone(),
                invoker: self.source.and_then(|source| source.invoker),
                house: self.source.and_then(|source| source.invoker_house),
            });
        }
        Some(AttachEffectWeaponShot {
            weapon: weapon.clone(),
            invoker: Some(owner),
            house: Some(owner_house),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AttachAnimState {
    pub show: bool,
    pub paused: bool,
    pub temporal: bool,
}

impl Default for AttachAnimState {
    fn default() -> Self {
        Self {
            show: true,
            paused: false,
            temporal: false,
        }
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub struct AttachSource {
    pub invoker: Option<u64>,
    pub source: Option<u64>,
    #[serde(default)]
    pub invoker_house: Option<crate::sim::intern::InternedId>,
}

impl AttachSource {

    #[cfg(feature = "phobos")]
    pub(crate) fn matches(
        self,
        invoker: Option<u64>,
        warhead: Option<&str>,
        interner: &crate::sim::intern::StringInterner,
    ) -> bool {
        if self.invoker != invoker {
            return false;
        }
        match (self.source, warhead) {
            (None, None) => true,
            (Some(source), Some(warhead)) => interner
                .try_resolve(crate::sim::intern::InternedId::from_index(source as u32))
                .is_some_and(|name| name.eq_ignore_ascii_case(warhead)),
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AttachPolicy {

    pub replace_longer_duration: bool,

    pub cumulative_source_max_count: i32,
    pub cumulative_refresh_all: bool,
    pub cumulative_refresh_all_on_attach: bool,
    pub cumulative_refresh_same_source_only: bool,
}

impl Default for AttachPolicy {

    fn default() -> Self {
        Self {
            replace_longer_duration: false,
            cumulative_source_max_count: -1,
            cumulative_refresh_all: false,
            cumulative_refresh_all_on_attach: false,
            cumulative_refresh_same_source_only: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachOutcome {

    Attached(usize),

    Refreshed,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct AttachEffectList {
    instances: Vec<AttachEffectInstance>,
}

impl AttachEffectList {
    pub fn instances(&self) -> &[AttachEffectInstance] {
        &self.instances
    }

    pub fn is_empty(&self) -> bool {
        self.instances.is_empty()
    }

    pub fn attach(
        &mut self,
        type_index: usize,
        params: AttachEffectParams,
        effect: &AttachEffectType,
        policy: AttachPolicy,
        source: Option<AttachSource>,
    ) -> AttachOutcome {
        let duration = if params.duration_override != 0 {
            params.duration_override
        } else {
            effect.duration
        };
        let mut current_type_count = 0i32;
        let mut current_source_count = 0i32;
        let mut shortest: Option<usize> = None;
        let mut matches: Vec<usize> = Vec::new();

        for index in 0..self.instances.len() {
            let instance = &self.instances[index];
            if instance.type_index != type_index {
                continue;
            }
            current_type_count += 1;
            if !effect.cumulative {
                if policy.replace_longer_duration || duration >= instance.remaining {
                    self.instances[index].refresh_with(duration);
                }
                return AttachOutcome::Refreshed;
            }

            let same_source = instance.source.map(|held| (held.invoker, held.source))
                == source.map(|incoming| (incoming.invoker, incoming.source));
            if same_source {
                current_source_count += 1;
            }
            if !policy.cumulative_refresh_same_source_only || same_source {
                matches.push(index);
                let shorter =
                    shortest.is_none_or(|best| instance.remaining < self.instances[best].remaining);
                if shorter {
                    shortest = Some(index);
                }
            }
        }

        if effect.cumulative {
            let type_capped = effect.cumulative_max_count >= 0
                && current_type_count >= effect.cumulative_max_count;
            let source_capped = policy.cumulative_source_max_count >= 0
                && current_source_count >= policy.cumulative_source_max_count;
            if type_capped || source_capped {
                if policy.cumulative_refresh_all {
                    for index in matches {
                        self.instances[index].refresh_with(duration);
                    }
                } else if let Some(index) = shortest
                    && (policy.replace_longer_duration
                        || duration >= self.instances[index].remaining)
                {
                    self.instances[index].refresh_with(duration);
                }
                return AttachOutcome::Refreshed;
            } else if policy.cumulative_refresh_all && policy.cumulative_refresh_all_on_attach {

                for index in matches {
                    self.instances[index].refresh_with(duration);
                }
            }
        }

        let mut instance = AttachEffectInstance::new(type_index, params, effect);
        instance.source = source;
        self.instances.push(instance);
        AttachOutcome::Attached(self.instances.len() - 1)
    }

    pub fn online_check_all(&mut self, effects: &[AttachEffectType], owner_active: bool) {
        for index in 0..self.instances.len() {
            let type_index = self.instances[index].type_index;
            let Some(effect) = effects.get(type_index) else {
                continue;
            };
            self.instances[index].online_check(effect, owner_active);
        }
    }

    pub fn tick_all(
        &mut self,
        effects: &[AttachEffectType],
        mut discarded: impl FnMut(usize, &AttachEffectInstance, &AttachEffectType) -> bool,
    ) {
        for index in 0..self.instances.len() {
            let type_index = self.instances[index].type_index;
            let Some(effect) = effects.get(type_index) else {
                continue;
            };
            let discarded = discarded(index, &self.instances[index], effect);
            self.instances[index].tick(effect, discarded);
        }
    }
}

#[cfg(feature = "phobos")]
fn paired(list: &[i32], index: usize, default: i32) -> i32 {
    list.get(index)
        .or_else(|| list.last())
        .copied()
        .unwrap_or(default)
}

#[cfg(feature = "phobos")]
pub fn can_attach_effect(
    category: crate::rules::object_type::ObjectCategory,
    invulnerability: Option<&crate::sim::superweapon::invulnerability::InvulnerabilityState>,
    object: &crate::rules::object_type::ObjectType,
    effect: &AttachEffectType,
    frame: u32,
) -> bool {
    if crate::sim::superweapon::invulnerability::is_invulnerable(invulnerability, frame) {

        let kind = invulnerability.expect("active invulnerability").kind();
        let penetrates =
            if kind == crate::sim::superweapon::invulnerability::InvulnKind::ForceShield {
                effect.penetrates_force_shield()
            } else {
                effect.penetrates_iron_curtain
            };
        if !penetrates {
            return false;
        }
    }
    if !effect.affects_target.allows(category) {
        return false;
    }
    if !effect.affect_types.is_empty()
        && !effect
            .affect_types
            .iter()
            .any(|name| name.eq_ignore_ascii_case(&object.id))
    {
        return false;
    }
    !effect
        .ignore_types
        .iter()
        .any(|name| name.eq_ignore_ascii_case(&object.id))
}

#[cfg(feature = "phobos")]
pub fn attach_initial_effects(
    list: &mut AttachEffectList,
    category: crate::rules::object_type::ObjectCategory,
    invulnerability: Option<&crate::sim::superweapon::invulnerability::InvulnerabilityState>,
    object: &crate::rules::object_type::ObjectType,
    rules: &crate::rules::ruleset::RuleSet,
    frame: u32,
    source: Option<AttachSource>,
) -> usize {
    let names = object.attach_effect_attach_types();
    if names.is_empty() {
        return 0;
    }
    let overrides = object.attach_effect_duration_overrides();
    let delays = object.attach_effect_delays();
    let initial_delays = object.attach_effect_initial_delays();
    let recreation_delays = object.attach_effect_recreation_delays();
    let policy = AttachPolicy {
        replace_longer_duration: rules.attach_effect_globals().replace_longer_duration,
        ..AttachPolicy::default()
    };
    let catalog = rules.attach_effect_types();
    let mut attached = 0;
    for (index, name) in names.iter().enumerate() {
        let Some(type_index) = catalog.index_of(name) else {
            continue;
        };
        let effect = &catalog.types()[type_index];
        if !can_attach_effect(category, invulnerability, object, effect, frame) {
            continue;
        }
        let params = AttachEffectParams {
            duration_override: paired(overrides, index, 0),
            delay: paired(delays, index, 0),
            initial_delay: paired(initial_delays, index, 0),
            recreation_delay: paired(recreation_delays, index, -1),
        };
        if let AttachOutcome::Attached(_) = list.attach(type_index, params, effect, policy, source)
        {
            attached += 1;
        }
    }
    attached
}

pub fn scale_i32(value: i32, multiplier: f64) -> i32 {
    cpp_i32(f64::from(value) * multiplier)
}

pub fn divide_i32(value: i32, divisor: f64) -> i32 {
    cpp_i32(f64::from(value) / divisor)
}

fn cpp_i32(value: f64) -> i32 {
    if value.is_nan() || value < f64::from(i32::MIN) || value >= 2_147_483_648.0 {
        i32::MIN
    } else {
        value.trunc() as i32
    }
}

fn safe_multiply(value: i32, multiplier: f64) -> i32 {
    let product = f64::from(value) * multiplier;
    if product > f64::from(i32::MAX) {
        i32::MAX
    } else if product < f64::from(i32::MIN) {
        i32::MIN
    } else {
        cpp_i32(product)
    }
}

#[cfg(feature = "phobos")]
pub(crate) fn range_modifier_source<'a>(
    entity: &'a crate::sim::game_entity::GameEntity,
    entities: Option<&'a crate::sim::entity_store::EntityStore>,
    rules: &crate::rules::ruleset::RuleSet,
    interner: &crate::sim::intern::StringInterner,
) -> &'a crate::sim::game_entity::GameEntity {
    let Some(entities) = entities else {
        return entity;
    };
    let Some(transport_id) = entity.passenger_role().inside_transport_id() else {
        return entity;
    };
    let Some(transport) = entities.get(transport_id) else {
        return entity;
    };
    let Some(kind) = interner.object_type(transport.type_ref(), rules) else {
        return entity;
    };
    let enabled = kind.open_topped_use_transport_range_modifiers().unwrap_or(
        rules
            .attach_effect_globals()
            .open_topped_use_transport_range_modifiers,
    );
    if enabled && kind.open_topped {
        transport
    } else {
        entity
    }
}

#[cfg(not(feature = "phobos"))]
pub(crate) fn range_modifier_source<'a>(
    entity: &'a crate::sim::game_entity::GameEntity,
    _entities: Option<&'a crate::sim::entity_store::EntityStore>,
    _rules: &crate::rules::ruleset::RuleSet,
    _interner: &crate::sim::intern::StringInterner,
) -> &'a crate::sim::game_entity::GameEntity {
    entity
}

pub(crate) fn range_with_attach_effects(
    entity: &crate::sim::game_entity::GameEntity,
    weapon: &str,
    range: i32,
    rules: &crate::rules::ruleset::RuleSet,
) -> i32 {
    const WEAPON_RANGE_ALWAYS_IN_RANGE_LEPTONS: i32 = -512;
    if range == WEAPON_RANGE_ALWAYS_IN_RANGE_LEPTONS {
        return range;
    }
    #[cfg(feature = "phobos")]
    if entity.phobos_stat_multipliers().has_range_modifier {
        let effects = rules.attach_effect_types().types();
        let mut range = range;
        let mut extra_range = 0.0;
        for (_, effect) in entity.phobos_attach_effects().active_effects(effects) {
            if !effect.has_range_modifier() {
                continue;
            }
            if !effect.weapon_range_allow_weapons.is_empty()
                && !effect
                    .weapon_range_allow_weapons
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(weapon))
            {
                continue;
            }
            if effect
                .weapon_range_disallow_weapons
                .iter()
                .any(|name| name.eq_ignore_ascii_case(weapon))
            {
                continue;
            }
            range = safe_multiply(range, effect.weapon_range_multiplier.max(0.0));
            extra_range += effect.weapon_range_extra_range;
        }

        return range
            .wrapping_add(cpp_i32(extra_range * 256.0))
            .max(0);
    }
    #[cfg(not(feature = "phobos"))]
    let _ = (entity, weapon, rules);
    range
}

#[cfg(feature = "phobos")]
fn affects_house(
    flags: AffectedHouse,
    source: Option<crate::sim::intern::InternedId>,
    target: crate::sim::intern::InternedId,
    houses: &crate::sim::houses::Houses,
    alliances: &crate::sim::house_diplomacy::HouseAlliances,
    interner: &crate::sim::intern::StringInterner,
) -> bool {
    let Some(source) = source else {
        return flags.contains(AffectedHouse::ENEMIES);
    };
    crate::sim::combat::can_target_house(flags, source, target, houses, alliances, interner)
}

#[cfg(all(test, tests_sim_a_b, feature = "phobos"))]
mod tests;

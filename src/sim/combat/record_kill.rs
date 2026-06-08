use super::*;
use crate::sim::world::CallFollowUps;

fn award_kill_experience(
    entities: &mut EntityStore,
    houses: &crate::sim::houses::Houses,
    rules: &RuleSet,
    interner: &StringInterner,
    killer_id: u64,
    victim_id: u64,
    points: i32,
    victim_house: Option<&HouseCostFactors>,
) {
    if killer_id == RAD_NO_ATTACKER || killer_id == victim_id {
        return;
    }
    let cost_of = |object: &ObjectType| rules.cost_of(object, victim_house);
    let recipient_cost = |recipient_id: u64, object: &ObjectType| -> i32 {
        if rules.npatch_fixes() {
            let house = entities
                .get(recipient_id)
                .map(|entity| entity.owner())
                .and_then(|owner| houses.get(&owner))
                .map(crate::sim::house_state::HouseState::cost_factors);
            rules.cost_of(object, house.as_ref())
        } else {
            cost_of(object)
        }
    };
    let Some(killer) = entities.get(killer_id) else {
        return;
    };
    let Some(killer_type) = interner.object_type(killer.type_ref(), rules) else {
        return;
    };
    let trainable_cost = |id: u64| -> Option<(u64, i32)> {
        let object = interner.object_type(entities.get(id)?.type_ref(), rules)?;
        object.trainable.then_some((id, recipient_cost(id, object)))
    };

    let open_transporter = killer.passenger_role().open_transport_id();
    let recipient = if let Some(transporter) = open_transporter.and_then(trainable_cost) {
        Some(transporter)
    } else if killer_type.trainable {

        Some((killer_id, recipient_cost(killer_id, killer_type)))
    } else if killer_type.missile_spawn {

        killer
            .seldom
            .spawn_owner_id
            .owner()
            .and_then(trainable_cost)
    } else {

        combat_weapon::firing_occupant_id(killer, killer_type).and_then(|occupant| {
            let occupant_type = interner.object_type(entities.get(occupant)?.type_ref(), rules)?;
            Some((occupant, recipient_cost(occupant, occupant_type)))
        })
    };
    let Some((recipient_id, recipient_cost)) = recipient else {
        return;
    };
    if let Some(recipient) = entities.get_mut(recipient_id) {
        recipient.veterancy.award_kill(
            recipient_cost,
            points,
            true,
            rules.general.veteran_ratio,
            rules.general.veteran_cap,
        );
    }
}

fn award_ares_kill_experience(
    entities: &mut EntityStore,
    houses: &crate::sim::houses::Houses,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    rules: &RuleSet,
    killer_id: u64,
    victim_id: u64,
    points: i32,
) -> Option<u64> {
    use crate::sim::combat::veterancy::VeterancyRank;
    use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF64Bits};

    fn techno_type<'r>(
        entities: &EntityStore,
        interner: &StringInterner,
        rules: &'r RuleSet,
        id: u64,
    ) -> Option<&'r ObjectType> {
        interner.object_type(entities.get(id)?.type_ref(), rules)
    }
    fn product(lhs: NativeF64Bits, rhs: NativeF64Bits) -> NativeF64Bits {
        X87::store_f64_masked_chop(X87::mul(X87::load_f64(lhs), X87::load_f64(rhs)))
    }
    let trainable = |entities: &EntityStore, id: u64| {
        techno_type(entities, interner, rules, id).is_some_and(|object| object.trainable)
    };
    let elite = |entity: &crate::sim::game_entity::GameEntity| {
        entity.veterancy.rank_kind() == VeterancyRank::Elite
    };
    if killer_id == RAD_NO_ATTACKER || killer_id == victim_id {
        return None;
    }
    let mut killer_id = killer_id;
    let mut factor = NativeF64Bits::ONE;

    if let Some(designator) = entities
        .get(killer_id)
        .and_then(crate::sim::game_entity::GameEntity::airstrike_link)
        && let Some(designator_type) = techno_type(entities, interner, rules, designator)
        && designator_type.ares_veterancy().experience_from_airstrike()
    {
        factor = designator_type.ares_veterancy().airstrike_modifier();
        killer_id = designator;
    }
    let killer = entities.get(killer_id)?;
    let killer_type = interner.object_type(killer.type_ref(), rules)?;
    let killer_ext = killer_type.ares_veterancy();
    let killer_house = killer.owner();
    let mut promote_now = false;
    let recipient = if let Some(transporter_id) = killer.passenger_role().open_transport_id() {
        let transporter = entities.get(transporter_id)?;
        let transporter_type = interner.object_type(transporter.type_ref(), rules)?;
        let transporter_ext = transporter_type.ares_veterancy();

        let allied = alliances.is_allied(interner, transporter.owner(), killer_house);
        if (!transporter_type.trainable || transporter_ext.passengers_gain_experience())
            && (elite(transporter) || !allied)
            && killer_type.trainable
        {
            factor = product(transporter_ext.passenger_modifier(), factor);
            Some(killer_id)
        } else if transporter_type.trainable
            && transporter_ext.experience_from_passengers()
            && allied
        {
            Some(transporter_id)
        } else {
            None
        }
    } else if killer_type.gunner {
        let gunner = killer
            .passenger_role()
            .cargo()
            .and_then(|cargo| cargo.passengers().first().copied());
        if killer_type.trainable
            && !elite(killer)
            && (gunner.is_none() || killer_ext.experience_from_passengers())
        {
            Some(killer_id)
        } else if let Some(gunner) = gunner
            && (elite(killer) || !killer_ext.experience_from_passengers())
            && trainable(entities, gunner)
            && killer_ext.passengers_gain_experience()
        {
            factor = product(killer_ext.passenger_modifier(), factor);
            promote_now = true;
            Some(gunner)
        } else {
            None
        }
    } else if killer_type.trainable {
        Some(killer_id)
    } else if killer_type.missile_spawn {
        killer
            .seldom
            .spawn_owner_id
            .owner()
            .filter(|&owner| trainable(entities, owner))
    } else {

        let occupant = combat_weapon::firing_occupant_id(killer, killer_type)
            .filter(|&occupant| trainable(entities, occupant));
        promote_now = occupant.is_some();
        occupant
    };
    let mut recipient = recipient?;

    if !alliances.is_allied(interner, entities.get(recipient)?.owner(), killer_house) {
        return None;
    }

    let mut spawn = None;
    let mut spawn_factor = NativeF64Bits::ONE;
    let mut owner_factor = NativeF64Bits::ONE;
    if let Some(spawner) = entities.get(recipient)?.seldom.spawn_owner_id.owner()
        && let Some(spawner_type) = techno_type(entities, interner, rules, spawner)
        && !spawner_type.missile_spawn
        && spawner_type.trainable
    {
        spawn_factor = spawner_type.ares_veterancy().spawn_modifier();
        owner_factor = spawner_type.ares_veterancy().spawn_owner_modifier();
        spawn = Some(recipient);
        recipient = spawner;
    }
    let add = |entities: &mut EntityStore, id: u64, factor: NativeF64Bits| {
        let Some(entity) = entities.get(id) else {
            return;
        };
        let Some(object) = interner.object_type(entity.type_ref(), rules) else {
            return;
        };

        let factors = houses
            .get(&entity.owner())
            .map(crate::sim::house_state::HouseState::cost_factors);
        let cost = rules.cost_of(object, factors.as_ref());
        let weighted =
            X87::ftol_i32_low_masked(X87::mul(X87::load_i32(points), X87::load_f64(factor)));
        if let Some(entity) = entities.get_mut(id) {
            entity.veterancy.add_ares_kill_experience(
                cost,
                weighted,
                rules.general.veteran_ratio,
                rules.general.veteran_cap,
            );
        }
    };

    let victim_owner = entities
        .get(victim_id)
        .map(crate::sim::game_entity::GameEntity::owner);
    if let Some(controller) = entities
        .get(recipient)
        .and_then(|entity| entity.seldom.mind_control.controller())
        && let Some(controller_owner) = entities
            .get(controller)
            .map(crate::sim::game_entity::GameEntity::owner)
        && victim_owner
            .is_none_or(|victim| !alliances.is_allied(interner, controller_owner, victim))
        && let Some(controller_type) = techno_type(entities, interner, rules, controller)
    {
        let controller_ext = controller_type.ares_veterancy();
        if controller_type.trainable {
            add(
                entities,
                controller,
                product(controller_ext.mind_control_self_modifier(), factor),
            );
        }
        factor = product(controller_ext.mind_control_victim_modifier(), factor);
    }
    add(entities, recipient, product(factor, owner_factor));
    if let Some(spawn) = spawn {
        add(entities, spawn, product(factor, spawn_factor));
    }
    promote_now.then_some(recipient)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum KillCallback {
    Terminal,
    OwnerChange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KillSource {
    Techno(Option<u64>),
    House(Option<InternedId>),
}

impl KillSource {
    fn is_present(self) -> bool {
        match self {
            Self::Techno(source) => source.is_some(),
            Self::House(source) => source.is_some(),
        }
    }
}

fn record_kill_and_award(
    entities: &mut EntityStore,
    houses: &mut crate::sim::houses::Houses,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    victim_id: u64,
    source: KillSource,
    victim_cost: i32,
    callback: KillCallback,
    rules: &RuleSet,
) -> Option<u64> {
    let Some(victim) = entities.get(victim_id) else {
        return None;
    };

    if matches!(source, KillSource::Techno(_)) && victim.tracking_facts().dont_score() {
        return None;
    }
    if rules.ares()
        && let KillSource::Techno(Some(attacker)) = source
    {

        crate::sim::bounty::award(
            entities, houses, interner, alliances, rules, victim_id, attacker,
        );
    }

    let Some(victim) = entities.get(victim_id) else {
        return None;
    };
    let killer_id = match source {
        KillSource::Techno(source) => source,
        KillSource::House(_) => None,
    };

    let killer_owner = match source {
        KillSource::Techno(source) => source
            .and_then(|source| entities.get(source))
            .map(|source| source.owner()),
        KillSource::House(house) => house,
    };
    let victim_owner = victim.owner();
    let victim_type = interner.object_type(victim.type_ref(), rules);
    let insignificant_building = victim.category() == EntityCategory::Structure
        && victim_type.is_some_and(|object| object.insignificant);

    let asker = killer_id
        .and_then(|id| entities.get(id))
        .map(|killer| killer.owner())
        .or(killer_owner);
    let allied = asker.is_some_and(|asker| alliances.is_allied(interner, asker, victim_owner));
    let points =
        super::veterancy::kill_award_points(victim_cost, victim.veterancy.rank_kind(), allied);
    let promote_now = if rules.ares() {
        killer_id.and_then(|killer_id| {
            award_ares_kill_experience(
                entities, houses, interner, alliances, rules, killer_id, victim_id, points,
            )
        })
    } else {
        let victim_house = houses
            .get(&victim_owner)
            .map(crate::sim::house_state::HouseState::cost_factors);
        if let Some(killer_id) = killer_id {
            award_kill_experience(
                entities,
                houses,
                rules,
                interner,
                killer_id,
                victim_id,
                points,
                victim_house.as_ref(),
            );
        }
        None
    };

    if let Some(victim) = entities.get_mut(victim_id) {
        let count_killer = !victim.tracking_facts().dont_score();
        record_kill_credit(
            victim,
            houses,
            killer_owner,
            points,
            insignificant_building,
            count_killer,
            callback,
        );
    }
    promote_now
}

impl crate::sim::world::Simulation {

    pub(crate) fn record_the_kill(
        &mut self,
        victim_id: u64,
        source: KillSource,
        callback: KillCallback,
        mut context: crate::sim::world::UninitContext<'_>,
    ) {
        let rules = context.rules();
        if matches!(source, KillSource::Techno(_))
            && self
                .substrate
                .entities
                .get(victim_id)
                .is_some_and(|victim| victim.category() == EntityCategory::Unit)
        {

            let captor_has_tag = self
                .substrate
                .entities
                .get(victim_id)
                .is_some_and(|victim| victim.seldom.capture_infantry_type_index.get() != -1)
                && self.trigger_runtime.object_tag_is_transferable(victim_id);
            if !captor_has_tag {
                for kind in [7, 48, 29] {

                    if rules.ares()
                        && kind == 7
                        && let KillSource::Techno(Some(destroyer)) = source
                    {
                        raise_ares_destroyed_by_house(
                            &self.substrate.entities,
                            &mut self.substrate.call_follow_ups,
                            victim_id,
                            destroyer,
                        );
                        self.apply_call_follow_ups(rules, context.effects());
                    }
                    if kind != 7 || source.is_present() {
                        self.dispatch_object_tag_event(
                            victim_id,
                            kind,
                            Some(victim_id),
                            None,
                            context.reborrow(),
                        );
                    }
                }
            }
        }
        let Some(victim) = self.substrate.entities.get(victim_id) else {
            return;
        };

        let victim_house = self
            .houses
            .get(&victim.owner())
            .map(HouseState::cost_factors);
        let victim_cost = self
            .interner
            .object_type(victim.type_ref(), rules)
            .map_or(0, |object| rules.cost_of(object, victim_house.as_ref()));
        self.record_kill_tag_prefix(victim_id, source, context.reborrow());

        let promote_now = record_kill_and_award(
            &mut self.substrate.entities,
            &mut self.houses,
            &self.interner,
            &self.house_alliances,
            victim_id,
            source,
            victim_cost,
            callback,
            rules,
        );

        if let Some(recipient) = promote_now {
            self.update_ares_veterancy(recipient, false, false, rules, context.effects());
        }

        #[cfg(any(test, feature = "test-support"))]
        self.trace_lifecycle_for_test(
            crate::sim::world::LifecycleTestEvent::RecordKillBookkeeping {
                stable_id: victim_id,
            },
        );
    }

    fn record_kill_tag_prefix(
        &mut self,
        victim: u64,
        source: KillSource,
        mut context: crate::sim::world::UninitContext<'_>,
    ) {
        if source.is_present() {
            for kind in [6, 4] {
                if self
                    .substrate
                    .entities
                    .get(victim)
                    .is_some_and(|victim| victim.lifecycle.object_alive())
                {
                    self.dispatch_object_tag_event(
                        victim,
                        kind,
                        Some(victim),
                        None,
                        context.reborrow(),
                    );
                }
            }
        }

        if context.rules().ares()
            && let KillSource::House(Some(house)) = source
            && self
                .substrate
                .entities
                .get(victim)
                .is_some_and(|victim| victim.lifecycle.object_alive())
        {
            self.dispatch_object_ares_event(
                victim,
                85,
                Some(crate::sim::trigger_runtime::AresEventSource::House(house)),
                context.reborrow(),
            );
        }

        let Some(entity) = self.substrate.entities.get(victim) else {
            return;
        };
        if !entity.lifecycle.object_alive() || entity.category() == EntityCategory::Unit {
            return;
        }

        if context.rules().ares()
            && let KillSource::Techno(Some(destroyer)) = source
        {
            raise_ares_destroyed_by_house(
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                victim,
                destroyer,
            );
            self.apply_call_follow_ups(context.rules(), context.effects());
        }
        for kind in [7, 48, 29] {
            if kind == 7 && !source.is_present() {
                continue;
            }
            if self
                .substrate
                .entities
                .get(victim)
                .is_some_and(|victim| victim.lifecycle.object_alive())
            {
                self.dispatch_object_tag_event(
                    victim,
                    kind,
                    Some(victim),
                    None,
                    context.reborrow(),
                );
            }
        }
    }
}

fn raise_ares_destroyed_by_house(
    entities: &crate::sim::entity_store::EntityStore,
    call_follow_ups: &mut CallFollowUps,
    victim: u64,
    destroyer: u64,
) {
    let house = entities
        .get(destroyer)
        .map(|destroyer| crate::sim::trigger_runtime::AresEventSource::House(destroyer.owner()));
    call_follow_ups.tag(crate::sim::trigger_runtime::TagNote::ares(
        victim, 85, house,
    ));
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct KillRecord {
    #[serde(skip)]
    killed_by: Option<InternedId>,
    #[serde(default)]
    destruction_recorded: bool,
}

impl KillRecord {

    pub(crate) const fn killer(self) -> Option<InternedId> {
        self.killed_by
    }

    pub(crate) const fn is_recorded(self) -> bool {
        self.destruction_recorded
    }

    pub(crate) fn close(&mut self) {
        self.destruction_recorded = true;
    }

    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn reset_constructed(&mut self) {
        self.destruction_recorded = false;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_killed_by_for_test(&mut self, killer: Option<InternedId>) {
        self.killed_by = killer;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_destruction_recorded_for_test(&mut self, recorded: bool) {
        self.destruction_recorded = recorded;
    }
}

fn record_kill_credit(
    victim: &mut crate::sim::game_entity::GameEntity,
    houses: &mut crate::sim::houses::Houses,
    killer_owner: Option<InternedId>,
    points: i32,
    insignificant_building: bool,
    count_killer: bool,
    callback: KillCallback,
) {
    victim.seldom.kill_record.killed_by = killer_owner;
    if callback == KillCallback::Terminal
        || victim.health.current() == 0
        || killer_owner.is_some()
        || victim.crash.is_crashing()
    {
        victim.seldom.kill_record.destruction_recorded = true;
    }

    if let Some(killer) = killer_owner
        && let Some(house) = houses.get_mut(&killer)
    {
        house.economy_mut().add_score(points);
    }
    if !insignificant_building {
        if (victim.category() != EntityCategory::Structure || victim.building_loss_index() != -1)
            && let Some(house) = houses.get_mut(&victim.owner())
        {
            house.stats_mut().record_loss(victim.category());
        }
        if count_killer
            && let Some(killer) = killer_owner
            && let Some(house) = houses.get_mut(&killer)
        {
            house.stats_mut().record_kill(victim.category());
        }
    }
}

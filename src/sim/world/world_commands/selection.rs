use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::vision::FogState;
use crate::sim::world::CallFollowUps;
use crate::sim::world::selection_voice::selection_voice_request;
use crate::sim::world::world_orders::control_projection;
use crate::sim::world::world_orders::local_techno_controllable;
use crate::sim::world::world_orders::local_techno_controllable_with;
use crate::sim::world::world_orders::techno_player_controllable;
use crate::sim::world::{SimSoundEvent, Simulation};
use std::collections::BTreeSet;

impl Simulation {

    pub fn takes_rally_point(&self, stable_id: u64, owner: &str, rules: &RuleSet) -> bool {
        takes_rally_point(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            stable_id,
            owner,
            rules,
        )
    }
}

pub fn takes_rally_point(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    stable_id: u64,
    owner: &str,
    rules: &RuleSet,
) -> bool {
    entities.get(stable_id).is_some_and(|entity| {
        entity.category() == crate::map::entities::EntityCategory::Structure
            && owner.eq_ignore_ascii_case(interner.resolve(entity.owner()))
    }) && techno_player_controllable(entities, interner, session, houses, stable_id, rules)
}

impl Simulation {
    pub fn local_takes_rally_point(
        &self,
        stable_id: u64,
        viewer: InternedId,
        rules: &RuleSet,
    ) -> bool {
        local_takes_rally_point(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            stable_id,
            viewer,
            rules,
        )
    }
}

pub fn local_takes_rally_point(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    stable_id: u64,
    viewer: InternedId,
    rules: &RuleSet,
) -> bool {
    local_takes_rally_point_with(
        entities,
        interner,
        session,
        houses,
        &control_projection(session, houses),
        stable_id,
        viewer,
        rules,
    )
}

impl Simulation {
    pub fn local_takes_rally_point_with(
        &self,
        control: &super::super::ControlProjection<'_>,
        stable_id: u64,
        viewer: InternedId,
        rules: &RuleSet,
    ) -> bool {
        local_takes_rally_point_with(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            control,
            stable_id,
            viewer,
            rules,
        )
    }
}

pub fn local_takes_rally_point_with(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    control: &super::super::ControlProjection<'_>,
    stable_id: u64,
    viewer: InternedId,
    rules: &RuleSet,
) -> bool {
    if !session.has_custom_control_grants() {
        return takes_rally_point(
            entities,
            interner,
            session,
            houses,
            stable_id,
            interner.resolve(viewer),
            rules,
        );
    }
    entities.get(stable_id).is_some_and(|entity| {
        entity.category() == EntityCategory::Structure
            && local_techno_controllable_with(
                entities, interner, session, houses, control, stable_id, rules,
            )
    })
}

impl Simulation {

    pub(super) fn apply_selection_snapshot(
        &mut self,
        stable_ids: &[u64],
        mut context: super::super::UninitContext<'_>,
    ) -> bool {
        let requested: BTreeSet<u64> = stable_ids.iter().copied().collect();

        self.substrate.entities.for_each_entry_mut(
            |_| true,
            |entry| {
                if !requested.contains(&entry.id()) {
                    entry.into_mut().seldom.selection.deselect();
                }
            },
        );

        for &stable_id in stable_ids {
            self.try_select_object(stable_id, context.reborrow());
        }
        true
    }

    pub fn object_is_selectable(&self, stable_id: u64, rules: &RuleSet) -> bool {
        object_is_selectable(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.fog,
            &self.house_alliances,
            stable_id,
            rules,
        )
    }
}

pub fn object_is_selectable(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    stable_id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(stable_id) else {
        return false;
    };
    if entity.category() != crate::map::entities::EntityCategory::Structure
        && entity.lift.swap_active()
    {
        return false;
    }
    if session.current_house().is_some_and(|house| {
        entity.disguise_hides_house_from(house, Some(fog), Some(alliances), interner)
    }) {
        return false;
    }
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return true;
    };
    object.selectable
}

impl Simulation {

    pub fn can_select_object(&self, stable_id: u64, rules: &RuleSet) -> bool {
        can_select_object(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.fog,
            &self.house_alliances,
            &self.houses,
            stable_id,
            rules,
        )
    }
}

pub fn can_select_object(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    houses: &Houses,
    stable_id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(stable_id) else {
        return false;
    };
    !entity.lifecycle.in_limbo()
        && object_is_selectable(
            entities, interner, session, fog, alliances, stable_id, rules,
        )
        && !(entity.is_mission_only()
            && local_techno_controllable(entities, interner, session, houses, stable_id, rules))
        && !entity.is_warped_out()
}

impl Simulation {

    pub(crate) fn try_select_object(
        &mut self,
        stable_id: u64,
        mut context: super::super::UninitContext<'_>,
    ) -> bool {
        let selected = object_select(
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.interner,
            &self.session,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_outputs,
            &self.houses,
            stable_id,
            false,
            context.reborrow(),
        );
        self.apply_call_follow_ups(context.rules(), context.effects());
        selected
    }

    pub fn techno_select_admits(&self, stable_id: u64) -> bool {
        techno_select_admits(
            &self.substrate.entities,
            &self.session,
            &self.houses,
            stable_id,
        )
    }
}

pub fn techno_select_admits(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    stable_id: u64,
) -> bool {
    entities.get(stable_id).is_some_and(|entity| {
        entity.seldom.discovery.discovered_by_current_house()
            || control_projection(session, houses).native_current_player(entity.owner())
    })
}

impl Simulation {

    pub fn select_unselects_all(&self, first: u64, new: u64) -> bool {
        select_unselects_all(
            &self.substrate.entities,
            &self.session,
            &self.houses,
            first,
            new,
        )
    }
}

pub fn select_unselects_all(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    first: u64,
    new: u64,
) -> bool {
    let control = control_projection(session, houses);
    let joins_selection = |id: u64| {
        entities
            .get(id)
            .is_some_and(|entity| control.can_order(entity.owner()))
    };
    !joins_selection(first) || !joins_selection(new)
}

pub(crate) fn object_deselect(
    entities: &mut EntityStore,
    lifecycle_outputs: &mut crate::sim::world::FrameChannel<crate::sim::world::LifecycleOutput>,
    stable_id: u64,
) {
    if let Some(entity) = entities.get_mut(stable_id) {
        deselect_entity(entity, &mut *lifecycle_outputs);
    }
}

fn object_select(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_outputs: &mut crate::sim::world::FrameChannel<
        crate::sim::world::lifecycle::LifecycleOutput,
    >,
    houses: &Houses,
    stable_id: u64,
    logic: bool,
    context: super::super::UninitContext<'_>,
) -> bool {
    if !can_select_object(
        &*entities,
        interner,
        session,
        fog,
        alliances,
        houses,
        stable_id,
        context.rules(),
    ) || entities
        .get(stable_id)
        .is_some_and(|e| e.seldom.selection.is_selected())
    {
        return false;
    }
    if logic {
        let first = entities
            .values()
            .find(|entity| entity.seldom.selection.is_selected())
            .map(|entity| entity.stable_id());
        if first.is_some_and(|first| {
            select_unselects_all(&*entities, session, houses, first, stable_id)
        }) {

            let outputs = &mut *lifecycle_outputs;
            entities
                .for_each_entry_mut(|_| true, |entry| deselect_entity(entry.into_mut(), outputs));
        }
    }
    let Some(entity) = entities.get_mut(stable_id) else {
        return false;
    };
    entity.seldom.selection.select();
    if logic {
        lifecycle_outputs.emit(super::super::LifecycleOutput::ObjectSelected { stable_id });
    }

    if !session.execution_topology().is_lockstep() {
        call_follow_ups.tag(crate::sim::trigger_runtime::TagNote::object(
            stable_id,
            33,
            Some(stable_id),
            None,
        ));
    }
    true
}

impl Simulation {

    #[cfg(test)]
    pub(crate) fn techno_select(
        &mut self,
        stable_id: u64,
        context: super::super::UninitContext<'_>,
    ) -> bool {
        techno_select(
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.interner,
            &self.session,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_outputs,
            &self.houses,
            stable_id,
            context,
        )
    }
}

pub(crate) fn techno_select(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_outputs: &mut crate::sim::world::FrameChannel<
        crate::sim::world::lifecycle::LifecycleOutput,
    >,
    houses: &Houses,
    stable_id: u64,
    context: super::super::UninitContext<'_>,
) -> bool {
    if !techno_select_admits(&*entities, session, houses, stable_id)
        || !object_select(
            entities,
            call_follow_ups,
            interner,
            session,
            fog,
            alliances,
            lifecycle_outputs,
            houses,
            stable_id,
            true,
            context,
        )
    {
        return false;
    }
    call_follow_ups.push(crate::sim::world::CallFollowUp::SelectTail { id: stable_id });
    true
}

pub(crate) fn techno_select_voice(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    main_rng: &mut SimRng,
    sounds: &mut crate::sim::world::FrameChannel<SimSoundEvent>,
    houses: &Houses,
    stable_id: u64,
    rules: &RuleSet,
    effects: &mut crate::sim::world::FrameEffects<'_>,
) {
    if let Some(sound_id) = selection_voice_request(
        entities,
        interner,
        session,
        &mut *main_rng,
        houses,
        rules,
        stable_id,
        effects.selection_voice_enabled(),
    ) {
        let sound_id = rules.sound_name(sound_id);
        sounds.emit(SimSoundEvent::UnitVoiceRequested {
            owner: stable_id,
            sound_id,
        });
    }
}

fn deselect_entity(
    entity: &mut crate::sim::game_entity::GameEntity,
    outputs: &mut crate::sim::world::FrameChannel<crate::sim::world::LifecycleOutput>,
) {
    if entity.seldom.selection.is_selected() {
        entity.seldom.selection.deselect();
        outputs.emit(crate::sim::world::LifecycleOutput::FollowReleased {
            stable_id: entity.stable_id(),
        });
    }
}

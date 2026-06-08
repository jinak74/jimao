use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::gattling_type::GattlingStages;
use crate::sim::combat::fire_error::FireError;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::vision::FogState;
use crate::sim::world::FrameChannel;
use crate::sim::world::client_world;

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct GattlingState {
    stage: i32,
    value: i32,

    #[serde(skip)]
    report_latch: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Increase {

    pub stage_up: bool,

    pub report: Option<Report>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Report {
    pub weapon_index: i32,
    pub item: u32,
}

impl GattlingState {

    pub fn stage(&self) -> i32 {
        self.stage
    }

    pub fn value(&self) -> i32 {
        self.value
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn report_latch(&self) -> bool {
        self.report_latch
    }

    pub(crate) fn set_stage(&mut self, stage: i32) {
        if stage >= 0 {
            self.stage = stage;
        }
    }

    pub(crate) fn set_value(&mut self, value: i32) {
        if value >= 0 {
            self.value = value;
        }
    }

    pub(crate) fn decrease_value(&mut self, amount: i32) {
        let value = self.value.wrapping_sub(amount);
        self.value = if value < 0 || amount == 0 { 0 } else { value };
    }

    pub(crate) fn idle_decay(&mut self, table: &GattlingStages, elite: bool) {
        self.decrease_value(table.rate_down());
        let stage = self.stage;
        if stage > 0 && self.value < table.threshold(stage, elite) {
            self.set_stage(stage - 1);
        }
    }

    pub fn increase(
        &mut self,
        table: &GattlingStages,
        elite: bool,
        ticks: i32,
        ares_cycle: Option<bool>,
        report_count: impl Fn(i32) -> Option<i32>,
        mut stop: impl FnMut(),
        next_random: impl FnOnce() -> u32,
    ) -> Increase {
        let stages = table.weapon_stages();

        let before = self.value;
        let below_cap = before < table.threshold(stages, elite);
        if below_cap {
            self.value = before.wrapping_add(table.rate_up().wrapping_mul(ticks));
        }
        let tested = match ares_cycle {
            None => before,
            Some(cyclic) => {
                if !below_cap && cyclic {
                    self.value = 0;
                    self.stage = 0;
                    stop();
                    self.report_latch = false;
                }
                self.value
            }
        };
        let mut effects = Increase::default();
        let mut stage = self.stage;
        if stage >= 0
            && stage < stages.wrapping_sub(1)
            && table.threshold(stage + 1, elite) <= tested
        {
            stage += 1;
            self.stage = stage;
            self.report_latch = false;
            effects.stage_up = true;
            stop();
        }
        if !self.report_latch {
            let weapon_index = stage.wrapping_mul(2);

            if let Some(count) = report_count(weapon_index).filter(|&count| count > 0) {
                stop();

                let item = next_random() % count as u32;
                self.report_latch = true;
                effects.report = Some(Report { weapon_index, item });
            }
        }
        effects
    }

    pub(crate) fn update(
        &mut self,
        table: &GattlingStages,
        elite: bool,
        ticks: i32,
        release: impl FnOnce(),
    ) -> bool {

        let released = self.report_latch;
        release();
        self.report_latch = false;
        let step = table.rate_down().wrapping_mul(ticks);
        let value = self.value.wrapping_sub(step);

        self.value = if value < 0 || step == 0 { 0 } else { value };
        if self.stage > 0 && self.value < table.threshold(self.stage, elite) {
            self.stage -= 1;
        }
        released
    }

    pub(crate) fn limbo(&mut self, release: impl FnOnce()) -> bool {
        release();
        std::mem::take(&mut self.report_latch)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn from_fields(stage: i32, value: i32, report_latch: bool) -> Self {
        Self {
            stage,
            value,
            report_latch,
        }
    }

    pub(crate) const fn report_latched(&self) -> bool {
        self.report_latch
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StageCall {
    Increase,
    Update,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UnitFireOutcome {

    NoTarget,

    Code(FireError),
}

pub(crate) fn unit_fire_tail(outcome: UnitFireOutcome) -> StageCall {
    match outcome {
        UnitFireOutcome::Code(
            FireError::Ok | FireError::Facing | FireError::Rearm | FireError::Rotating,
        ) => StageCall::Increase,
        UnitFireOutcome::Code(_) | UnitFireOutcome::NoTarget => StageCall::Update,
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct TurretAnimCounter {
    frame: i32,
}

impl TurretAnimCounter {

    pub const fn frame(self) -> i32 {
        self.frame
    }

    pub(crate) fn advance(&mut self) {
        self.frame = self.frame.wrapping_add(1);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, frame: i32) {
        self.frame = frame;
    }
}

pub(crate) fn unit_turret_anim_advances(
    is_gattling: bool,
    outcome: UnitFireOutcome,
    value_after: i32,
) -> bool {
    if is_gattling {
        value_after > 0
    } else {
        matches!(
            outcome,
            UnitFireOutcome::Code(FireError::Ok | FireError::Rearm)
        )
    }
}

pub(crate) fn is_elite(entity: &crate::sim::game_entity::GameEntity) -> bool {
    entity.veterancy.rank_kind() == crate::sim::combat::veterancy::VeterancyRank::Elite
}

const GATTLING_SOUND_TAG: u64 = 1 << 61;

pub const fn gattling_sound_owner(techno: u64) -> u64 {
    techno | GATTLING_SOUND_TAG
}

pub const fn gattling_sound_techno(owner: u64) -> Option<u64> {
    if owner & GATTLING_SOUND_TAG != 0 {
        Some(owner & !GATTLING_SOUND_TAG)
    } else {
        None
    }
}

impl crate::sim::world::Simulation {

    #[cfg(test)]
    pub(crate) fn unit_fire_update_tail(
        &mut self,
        id: u64,
        outcome: UnitFireOutcome,
        rules: &crate::rules::ruleset::RuleSet,
        effects: &mut crate::sim::world::FrameEffects<'_>,
    ) {
        unit_fire_update_tail(
            &mut self.substrate.entities,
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
            outcome,
            rules,
            effects,
        )
    }
}

pub(crate) fn unit_fire_update_tail(
    entities: &mut EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    main_rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    id: u64,
    outcome: UnitFireOutcome,
    rules: &crate::rules::ruleset::RuleSet,
    effects: &mut crate::sim::world::FrameEffects<'_>,
) {
    let Some((is_gattling, slot0)) = entities.get(id).and_then(|entity| {
        let obj = interner.object_type(entity.type_ref(), rules)?;
        Some((
            obj.is_gattling,
            crate::sim::combat::combat_weapon::weapon_for_index(obj, entity.veterancy.rank(), 0)
                .and_then(|record| record.weapon_id)
                .is_some(),
        ))
    }) else {
        return;
    };

    let outcome = if slot0 {
        outcome
    } else {
        UnitFireOutcome::NoTarget
    };
    if is_gattling {
        match unit_fire_tail(outcome) {
            StageCall::Increase => gattling_increase(
                entities,
                interner,
                session,
                main_rng,
                fog,
                alliances,
                sounds,
                houses,
                terrain,
                super_weapons,
                id,
                rules,
                1,
                effects,
            ),
            StageCall::Update => gattling_update(
                entities,
                interner,
                session,
                fog,
                alliances,
                sounds,
                houses,
                terrain,
                super_weapons,
                id,
                rules,
                1,
                effects,
            ),
        }
    }
    if let Some(entity) = entities.get_mut_if(id, |entity| {
        unit_turret_anim_advances(is_gattling, outcome, entity.gattling.value())
    }) {
        entity.turret_anim_frame.advance();
    }
}

impl crate::sim::world::Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub fn gattling_increase(
        &mut self,
        id: u64,
        rules: &crate::rules::ruleset::RuleSet,
        ticks: i32,
        frame_effects: &mut crate::sim::world::FrameEffects<'_>,
    ) {
        gattling_increase(
            &mut self.substrate.entities,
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
            ticks,
            frame_effects,
        )
    }
}

pub(crate) fn gattling_increase(
    entities: &mut EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    main_rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
    ticks: i32,
    frame_effects: &mut crate::sim::world::FrameEffects<'_>,
) {
    let Some(entity) = entities.get(id) else {
        return;
    };
    let Some(obj) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    let veterancy = entity.veterancy.rank();
    let elite = is_elite(entity);
    let world = crate::sim::world::Simulation::movement_sound_world(entity);
    let mut state = entity.gattling;

    let weapon = |index: i32| {
        crate::sim::combat::combat_weapon::weapon_for_index(obj, veterancy, index)
            .filter(|record| record.weapon_id.is_some())
            .map(|record| record.weapon(rules))
    };
    let owner = gattling_sound_owner(id);
    let ares_cycle = rules.ares().then(|| obj.techno_combat().gattling_cyclic());
    let effects = state.increase(
        &obj.gattling_stages,
        elite,
        ticks,
        ares_cycle,
        |index| weapon(index).map(|weapon| weapon.map_or(0, |weapon| weapon.report_count())),
        || {

            sounds.emit(crate::sim::world::SimSoundEvent::GattlingLoopStop { owner });
            frame_effects.flush_sound(
                || {
                    client_world(
                        session,
                        interner,
                        houses,
                        alliances,
                        fog,
                        terrain,
                        &*entities,
                        &*sounds,
                        super_weapons,
                    )
                },
                rules,
            );
        },
        || main_rng.next_u32(),
    );
    if let Some(entity) = entities.get_mut(id) {
        entity.gattling = state;
    }
    if let Some(report) = effects.report
        && let Some(sound) = weapon(report.weapon_index)
            .flatten()
            .and_then(|weapon| weapon.report_item(report.item as usize))
    {
        sounds.emit(crate::sim::world::SimSoundEvent::GattlingLoop {
            owner,
            sound_id: rules.sound_name(sound),
            world,
        });
        frame_effects.flush_sound(
            || {
                client_world(
                    session,
                    interner,
                    houses,
                    alliances,
                    fog,
                    terrain,
                    &*entities,
                    &*sounds,
                    super_weapons,
                )
            },
            rules,
        );
    }
}

impl crate::sim::world::Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub fn gattling_update(
        &mut self,
        id: u64,
        rules: &crate::rules::ruleset::RuleSet,
        ticks: i32,
        frame_effects: &mut crate::sim::world::FrameEffects<'_>,
    ) {
        gattling_update(
            &mut self.substrate.entities,
            &self.interner,
            &self.session,
            &self.fog,
            &self.house_alliances,
            &mut self.sound_events,
            &self.houses,
            self.resolved_terrain.as_ref(),
            &self.super_weapons,
            id,
            rules,
            ticks,
            frame_effects,
        )
    }
}

pub(crate) fn gattling_update(
    entities: &mut EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
    ticks: i32,
    frame_effects: &mut crate::sim::world::FrameEffects<'_>,
) {
    let Some(entity) = entities.get(id) else {
        return;
    };
    let Some(obj) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    let elite = is_elite(entity);
    let mut state = entity.gattling;
    state.update(&obj.gattling_stages, elite, ticks, || {

        sounds.emit(crate::sim::world::SimSoundEvent::GattlingLoopRelease {
            owner: gattling_sound_owner(id),
        });
        frame_effects.flush_sound(
            || {
                client_world(
                    session,
                    interner,
                    houses,
                    alliances,
                    fog,
                    terrain,
                    &*entities,
                    &*sounds,
                    super_weapons,
                )
            },
            rules,
        );
    });
    if let Some(entity) = entities.get_mut(id) {
        entity.gattling = state;
    }
}

pub(crate) fn gattling_stop_sale_loop(
    entities: &mut EntityStore,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    id: u64,
) {
    let Some(mut state) = entities.get(id).map(|entity| entity.gattling) else {
        return;
    };
    if !state.report_latched() {
        return;
    }
    state.limbo(|| {
        sounds.emit(crate::sim::world::SimSoundEvent::GattlingLoopRelease {
            owner: gattling_sound_owner(id),
        });
    });
    if let Some(entity) = entities.get_mut(id) {
        entity.gattling = state;
    }
}

pub(crate) fn gattling_limbo(
    entities: &mut EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    id: u64,
    mut context: crate::sim::world::UninitContext<'_>,
) {
    let Some(entity) = entities.get(id) else {
        return;
    };
    let mut state = entity.gattling;
    state.limbo(|| {

        sounds.emit(crate::sim::world::SimSoundEvent::GattlingLoopRelease {
            owner: gattling_sound_owner(id),
        });
        let rules = context.rules();
        context.effects().flush_sound(
            || {
                client_world(
                    session,
                    interner,
                    houses,
                    alliances,
                    fog,
                    terrain,
                    &*entities,
                    &*sounds,
                    super_weapons,
                )
            },
            rules,
        );
    });
    if let Some(entity) = entities.get_mut(id) {
        entity.gattling = state;
    }
}

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "gattling_tests.rs"]
mod tests;

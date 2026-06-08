use super::{FrameEffects, Simulation};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::rules::sound_ini::SoundReference;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::radiation::RadiationState;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::world::gap_generator::building_operational_state;
use crate::sim::world::gated::ReceiverFixture;
use crate::sim::world::object_turn::ground_building_in_cell;
use crate::sim::world::planning::PlanningState;

const SLEEP_CAP_FRAMES: u32 = 64;

#[derive(Debug, Default, Clone)]
pub(crate) struct IdleSleep {
    on: bool,
    pub(super) check: bool,

    counted: u64,

    pub(super) steady: u64,

    pub(super) locomotor: u64,

    pub(super) steady_hashed: u32,
}

pub(super) enum SleepVisit {

    Awake,

    Counted,

    Check(Box<SleepCheck>),
}

pub(super) struct SleepCheck {

    what: &'static str,

    expected: GameEntity,

    hash: Option<super::world_hash::StateHashOwners>,
    scenario_rng: u64,
    main_rng: u64,
    logic_len: usize,
    entities: usize,
}

impl IdleSleep {

    pub(super) fn is_on(&self) -> bool {
        self.on
    }
}

impl Simulation {

    pub fn sleep_idle_objects(&mut self, on: bool) {
        sleep_idle_objects(&mut self.substrate.entities, &mut self.idle_sleep, on)
    }
}

pub fn sleep_idle_objects(
    entities: &mut EntityStore,
    idle_sleep: &mut crate::sim::world::idle_sleep::IdleSleep,
    on: bool,
) {
    idle_sleep.on = on;
    if !on {
        entities.wake_all();
    }
}

impl Simulation {

    pub fn sleep_idle_objects_in_match(&mut self) {
        sleep_idle_objects_in_match(&mut self.substrate.entities, &mut self.idle_sleep)
    }
}

pub fn sleep_idle_objects_in_match(
    entities: &mut EntityStore,
    idle_sleep: &mut crate::sim::world::idle_sleep::IdleSleep,
) {
    let off = std::env::var_os("JIMAO_IDLE_SLEEP").is_some_and(|value| value == "0");
    sleep_idle_objects(entities, idle_sleep, !off);
}

impl Simulation {

    pub fn check_idle_sleep(&mut self, on: bool) {
        check_idle_sleep(&mut self.idle_sleep, on)
    }
}

pub fn check_idle_sleep(idle_sleep: &mut crate::sim::world::idle_sleep::IdleSleep, on: bool) {
    idle_sleep.check = on;
}

impl Simulation {

    pub fn idle_sleep_counts(&self) -> (usize, u64) {
        idle_sleep_counts(&self.substrate.entities, &self.idle_sleep)
    }
}

pub fn idle_sleep_counts(
    entities: &EntityStore,
    idle_sleep: &crate::sim::world::idle_sleep::IdleSleep,
) -> (usize, u64) {
    (entities.sleeping_count(), idle_sleep.counted)
}

impl Simulation {

    pub fn steady_ai_visits(&self) -> u64 {
        steady_ai_visits(&self.idle_sleep)
    }
}

pub fn steady_ai_visits(idle_sleep: &crate::sim::world::idle_sleep::IdleSleep) -> u64 {
    idle_sleep.steady
}

impl Simulation {

    pub fn locomotor_rest_visits(&self) -> u64 {
        locomotor_rest_visits(&self.idle_sleep)
    }
}

pub fn locomotor_rest_visits(idle_sleep: &crate::sim::world::idle_sleep::IdleSleep) -> u64 {
    idle_sleep.locomotor
}

impl Simulation {

    pub(super) fn visit_sleeper(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> SleepVisit {
        if !self.idle_sleep.on {
            return SleepVisit::Awake;
        }
        self.substrate.entities.focus(id);
        let Some((wake_at, note)) = self.substrate.entities.sleeps_until(id) else {
            return SleepVisit::Awake;
        };
        let frame = self.session.binary_frame();
        let sleeps_on = frame < wake_at
            && !self.unit_voice_visit_interest.contains(&id)
            && match self.substrate.entities.category_of(id) {
                Some(EntityCategory::Structure) => {
                    self.substrate.entities.owner_of(id).is_some_and(|owner| {
                        power_note(&self.power_states, self.session.binary_frame(), owner) == note
                    })
                }
                Some(EntityCategory::Infantry) => !infantry_disturbed(
                    &self.substrate.occupancy,
                    &self.substrate.entities,
                    &self.substrate.voxel_anims,
                    &self.terrain_objects,
                    &self.receiver_fixture,
                    self.resolved_terrain.as_ref(),
                    &self.radiation,
                    self.session.binary_frame(),
                    id,
                    rules,
                ),
                _ => false,
            };
        if !sleeps_on {
            self.substrate.entities.wake(id);
            return SleepVisit::Awake;
        }
        self.idle_sleep.counted += 1;
        if self.idle_sleep.check {
            self.substrate.entities.wake(id);

            self.substrate
                .entities
                .fit_to_sleep(id, frame.wrapping_sub(1));
            let mut expected = self
                .substrate
                .entities
                .get(id)
                .expect("a sleeper is stored")
                .clone();
            expected.settle_sleep(1);
            return SleepVisit::Check(Box::new(self.sleep_check("idle sleep", id, expected, true)));
        }
        self.substrate.entities.owe_visit(id);

        effects.flush_sound(|| self.client_world(), rules);
        let _ = self.commit_no_fire(rules, effects);
        SleepVisit::Counted
    }

    pub(super) fn sleep_check(
        &mut self,
        what: &'static str,
        id: u64,
        expected: GameEntity,
        hash: bool,
    ) -> SleepCheck {
        let hash = hash.then(|| {
            self.substrate.entities.owe_visit(id);
            let hash = self.state_hash_owners();
            self.substrate.entities.forget_owed(id);
            hash
        });
        SleepCheck {
            what,
            expected,
            hash,
            scenario_rng: self.scenario_rng.state(),
            main_rng: self.main_rng.state(),
            logic_len: self.substrate.logic.len(),
            entities: self.substrate.entities.len(),
        }
    }

    pub(super) fn finish_sleep_check(&self, id: u64, check: SleepCheck) {
        let what = check.what;
        let after = self.substrate.entities.get(id).map(|entity| {
            let mut entity = entity.clone();
            entity.settle_sleep(self.substrate.entities.owed_visits(id));
            entity
        });
        let name = self
            .substrate
            .entities
            .get(id)
            .map(|entity| self.interner.resolve(entity.type_ref()).to_string());
        let frame = self.session.binary_frame();
        assert_eq!(
            self.scenario_rng.state(),
            check.scenario_rng,
            "{what}: {name:?} {id} drew from the Scenario stream on frame {frame}"
        );
        assert_eq!(
            self.main_rng.state(),
            check.main_rng,
            "{what}: {name:?} {id} drew from the Main stream on frame {frame}"
        );
        assert_eq!(
            (self.substrate.logic.len(), self.substrate.entities.len()),
            (check.logic_len, check.entities),
            "{what}: {name:?} {id} changed the object lists on frame {frame}"
        );
        let saved = |entity: &GameEntity| serde_json::to_vec(entity).expect("an entity serializes");

        let value =
            |entity: &GameEntity| serde_json::to_value(entity).expect("an entity serializes");
        let same = after.as_ref().is_some_and(|after| {
            saved(after) == saved(&check.expected) || value(after) == value(&check.expected)
        });
        if !same {
            let differing: Vec<String> = match (after.as_ref().map(value), value(&check.expected)) {
                (Some(serde_json::Value::Object(after)), serde_json::Value::Object(before)) => {
                    before
                        .iter()
                        .filter(|(key, value)| after.get(*key) != Some(value))
                        .map(|(key, value)| format!("{key}: {value} -> {:?}", after.get(key)))
                        .collect()
                }
                _ => vec!["the object is gone".to_string()],
            };
            panic!("{what}: {name:?} {id} changed on frame {frame}: {differing:#?}");
        }
        if let Some(before) = &check.hash {
            let hash = self.state_hash_owners();
            let changed: Vec<&str> = hash
                .iter()
                .zip(before)
                .filter(|(after, before)| after != before)
                .map(|((owner, _), _)| *owner)
                .collect();
            assert!(
                changed.is_empty(),
                "{what}: {name:?} {id} changed the state hash's {changed:?} on frame {frame}"
            );
        }
    }
}

pub(super) fn sleep_after_turn(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    object_custom_sounds: &std::collections::BTreeMap<u64, SoundReference>,
    teams: &TeamScriptVm,
    houses: &Houses,
    idle_sleep: &crate::sim::world::idle_sleep::IdleSleep,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    planning: &PlanningState,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
) {
    if !idle_sleep.on {
        return;
    }
    let sleep = match entities.category_of(id) {
        Some(EntityCategory::Structure) => building_sleep(
            &*entities,
            interner,
            session,
            object_custom_sounds,
            power_states,
            id,
            rules,
        ),
        Some(EntityCategory::Infantry) => infantry_sleep(
            occupancy,
            &*entities,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            fog,
            alliances,
            active_wave_links,
            object_custom_sounds,
            teams,
            houses,
            terrain,
            overlays,
            power_states,
            planning,
            triggers,
            id,
            rules,
        ),
        _ => return,
    };
    let Some((wake_at, note)) = sleep else {
        entities.unfit_to_sleep(id);
        return;
    };

    let frame = session.binary_frame();
    if entities.fit_to_sleep(id, frame) {
        entities.sleep_until(id, wake_at, note);
    }
}

fn power_note(power_states: &PowerStates, binary_frame: u32, owner: InternedId) -> u8 {
    power_states.get(&owner).map_or(0x80, |state| {
        u8::from(state.has_full_power())
            | u8::from(state.blackout_remaining(binary_frame) > 0) << 1
            | u8::from(state.has_drained_power_source()) << 2
    })
}

pub(super) fn extension_steps_unsorted(rules: &RuleSet) -> bool {
    rules.ares() || crate::rules::PHOBOS_ENABLED
}

fn building_sleep(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    object_custom_sounds: &std::collections::BTreeMap<u64, SoundReference>,
    power_states: &PowerStates,
    id: u64,
    rules: &RuleSet,
) -> Option<(u32, u8)> {

    if extension_steps_unsorted(rules)
        || session.uses_local_player_shroud()
        || !session.rule_policy().allows_idle_object_sleep()
    {
        return None;
    }
    let entity = entities.get(id)?;
    let object = interner.object_type(entity.type_ref(), rules)?;

    let plain = object.has_stupid_guard_mode
        && !object.has_factory()
        && object.super_weapon.is_none()
        && object.super_weapon2.is_none()
        && !object.is_gattling
        && !object.has_turret

        && object.ambient_sound.is_none()
        && object.working_sound.is_none()
        && object.not_working_sound.is_none()
        && !object.unit_repair
        && !object.unit_reload
        && !object.refinery
        && !object.infantry_absorb
        && !object.overpowerable
        && !object.gap_generator
        && !object.gate
        && !object.cloakable
        && object.powers_unit.is_none()
        && object.produce_cash_amount == 0;
    if !plain {
        return None;
    }

    let health = entity.health.current();
    let idle = entity.lifecycle.object_alive()
        && !entity.lifecycle.in_limbo()
        && !entity.death.is_dying()
        && health == object.strength
        && entity.estimated_health
            == crate::sim::estimated_health::EstimatedHealth::from_raw(health)
        && entity.mission.current().known() == Some(MissionType::Guard)
        && entity.mission.queued() == MissionId::NONE
        && entity.attack_target.target().is_none()

        && entity.building_ready_latch() == 1
        && entity.flashing.frames() == 0

        && entity.building_power_health_sample() == Some(health)
        && !entity.damage_fires.is_active()
        && entity.damage_fires.anim_ids().iter().all(Option::is_none)
        && entity.airstrike_tint == Default::default()

        && entity.building_art.tint_sample_is_current(
            entity.flashing.flashed(),
            entity.invulnerability.as_ref(),
            &entity.airstrike_tint,
            false,
        )
        && entity.native_stage().rate() == 0
        && !entity.native_stage().changed()
        && entity.invulnerability.is_none()
        && entity.airstrike_link().is_none()
        && entity.emp_remaining() == 0
        && !entity.needs_warp_ai()
        && !entity.temporal.is_warping_someone()
        && entity.bomb().is_none()
        && !entity.constructing_or_selling()
        && entity.building.pending_c4_detonation.pending().is_none()
        && entity.building.pending_building_fire.pending().is_none()
        && entity.capture_manager().is_none()
        && entity.spawn_manager().is_none()
        && entity.slave_manager().is_none()
        && entity.cloak().is_none()
        && entity.rocking.is_none()
        && entity.passenger_role().occupants().is_empty()
        && !entity.berserk.is_active()
        && !entity.deactivated.is_offline()
        && entity.building.tesla_charge.chargers().is_empty()
        && entity.drain.draining_me().is_none()
        && entity.drain.target().is_none()
        && !entity.building.repairing.is_on()
        && entity.parasite.eater().is_none()
        && entity.pending_entry().is_none()
        && !object_custom_sounds.contains_key(&id)
        && !crate::sim::combat::combat_weapon::is_armed(
            entity,
            object,
            entities,
            rules,
            interner,
        )
        && building_operational_state(entities, interner, power_states, session.binary_frame(), id, rules)
            == Some(entity.building.building_last_operational.is_operational());
    if !idle {
        return None;
    }

    let now = session.binary_frame();
    let remaining = entity.mission.dispatch_timer().remaining_if_pending(now)?;
    let frames = u32::try_from(remaining).ok()?.min(SLEEP_CAP_FRAMES);
    let wake_at = now.checked_add(frames)?;

    (wake_at > now.saturating_add(1)).then_some((
        wake_at,
        power_note(power_states, session.binary_frame(), entity.owner()),
    ))
}

fn infantry_disturbed(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    receiver_fixture: &ReceiverFixture,
    terrain: Option<&ResolvedTerrainGrid>,
    radiation_state: &RadiationState,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> bool {

    #[cfg(feature = "phobos")]
    let radiation = {
        let _ = rules;
        true
    };
    #[cfg(not(feature = "phobos"))]
    let radiation = crate::sim::combat::world_receiver::radiation_reaches_foot(
        entities,
        voxel_anims,
        terrain_objects,
        receiver_fixture,
        terrain,
        radiation_state,
        binary_frame,
        rules,
        id,
    );
    radiation
        || entities
            .get(id)
            .is_none_or(|entity| ground_building_in_cell(occupancy, terrain, entity).is_some())
}

fn infantry_sleep(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    object_custom_sounds: &std::collections::BTreeMap<u64, SoundReference>,
    teams: &TeamScriptVm,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    planning: &PlanningState,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
) -> Option<(u32, u8)> {
    use crate::sim::movement::infantry_action::{DO_GUARD, DO_READY};

    if extension_steps_unsorted(rules)
        || session.uses_local_player_shroud()
        || !session.rule_policy().allows_idle_object_sleep()
    {
        return None;
    }
    let entity = entities.get(id)?;
    let object = interner.object_type(entity.type_ref(), rules)?;
    let now = session.binary_frame();
    let infantry = entity.infantry.as_ref()?;
    let leaf = entity.mission_leaf.as_infantry()?;
    let health = entity.health.current();
    let idle = infantry_rests(entity, object)
        && matches!(
            entity.mission.current().known(),
            Some(MissionType::Guard | MissionType::AreaGuard)
        )
        && entity.mission.queued() == MissionId::NONE
        && entity.estimated_health
            == crate::sim::estimated_health::EstimatedHealth::from_raw(health)

        && matches!(leaf.doing(), DO_READY | DO_GUARD)
        && leaf.firing_sequence_latch() == 0
        && infantry.fear_level() == 0
        && !infantry.is_prone()
        && !infantry.is_psycho()
        && entity.seldom.slave.owner().is_none()
        && !entity.seldom.mega_mission.is_attack_move()
        && !crate::sim::movement::motion_query::is_moving_now(
            entity,
            crate::sim::movement::SpeedRules::new(rules, interner, houses),
            now,
        )
        && entity.ion_blast_lift_pixels() == 0
        && entity.flashing.frames() == 0
        && entity.emp_remaining() == 0
        && !entity.temporal.is_warping_someone()
        && !entity.berserk.is_active()
        && !entity.deactivated.is_offline()
        && entity.airstrike_link().is_none()
        && entity.invulnerability.is_none()
        && !object_custom_sounds.contains_key(&id)
        && ground_building_in_cell(occupancy, terrain, entity).is_none();
    if !idle {
        return None;
    }

    let mut frames =
        u32::try_from(entity.mission.dispatch_timer().remaining_if_pending(now)?).ok()?;

    if super::techno_ai::passive_block_acts(
        occupancy,
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        fog,
        alliances,
        active_wave_links,
        teams,
        houses,
        terrain,
        overlays,
        power_states,
        planning,
        id,
        rules,
    ) {
        let timer = entity.passive_scan.timer();
        if timer.due(now) {
            return None;
        }
        frames = frames.min(timer.remaining(now));
    }

    let scatter = (now | 0x3F).wrapping_add(if now & 0x3F == 0x3F { 64 } else { 0 });
    let wake_at = now.checked_add(frames.min(SLEEP_CAP_FRAMES))?.min(scatter);

    (wake_at > now.saturating_add(1)).then_some((wake_at, 0))
}

fn infantry_rests(entity: &crate::sim::game_entity::GameEntity, object: &ObjectType) -> bool {
    object.idle_rate == 0
        && entity.attack_target.target().is_none()
        && entity.navigation.nav_com().is_none()
        && !entity.navigation.destination_setter_owed()
        && entity.health.current() == object.strength
        && !entity.move_sound.is_active()
        && entity.lifecycle.object_alive()
        && !entity.lifecycle.in_limbo()
        && !entity.death.is_dying()
        && !entity.needs_warp_ai()

        && entity.active_tube().is_none()
        && entity.drain.is_idle()
        && !entity.veterancy.rank_changed()
        && !crate::sim::rocking::updates(entity)
        && entity.behind_anim().is_none()
        && !entity.is_falling_down()
        && !entity.falling_edge_pending()
        && entity.bomb().is_none()
        && entity.slave_manager().is_none()
        && entity.capture_manager().is_none()
        && entity.spawn_manager().is_none()
        && entity.cloak().is_none()
        && entity.native_stage().rests()
        && entity.mission_leaf.foot_idle_entry_latch() == 0
        && entity.pending_entry().is_none()
        && entity.parasite.eater().is_none()
}

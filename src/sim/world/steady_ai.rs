use super::Simulation;
use super::techno_ai::{ObjectAiCtx, ObjectAiOutcome};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::rules::sound_ini::SoundReference;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionId;
use crate::sim::occupancy::HiddenOccupationGrid;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::world::LogicVector;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::idle_sleep::IdleSleep;
use crate::sim::world::idle_sleep::extension_steps_unsorted;
use crate::sim::world::planning::PlanningState;
use crate::sim::world::quiet_units::quiet_candidate;

type RestMark = (u64, Option<bool>, bool);

impl Simulation {

    #[cfg(test)]
    pub(super) fn steady(&self, id: u64) -> bool {
        self.substrate.entities.is_steady(id)
    }

    pub(super) fn steady_ai_visit(
        &mut self,
        id: u64,
        rules: &RuleSet,
        ctx: &mut ObjectAiCtx<'_>,
    ) -> ObjectAiOutcome {
        if !self.substrate.entities.is_steady(id)
            || steady_visit_acts(
                self.playfield_bounds(),
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.interner,
                &self.type_tech_levels,
                &self.terrain_objects,
                &self.session,
                &self.fog,
                &self.house_alliances,
                &self.unit_voice_visit_interest,
                &self.active_wave_links,
                &self.team_script_vm,
                &self.houses,
                self.resolved_terrain.as_ref(),
                self.overlay_grid.as_ref(),
                &self.power_states,
                &self.planning,
                id,
                rules,
            )
        {
            return self.object_ai_visit_one_with_effects(id, rules, ctx);
        }
        self.idle_sleep.steady += 1;
        if self.idle_sleep.check {
            let check = self.steady_check(id);
            let outcome = self.object_ai_visit_one_with_effects(id, rules, ctx);
            self.finish_sleep_check(id, check);
            return outcome;
        }

        self.substrate.entities.count_mission_ai_visit(id);
        super::techno_ai::stage_step(
            &mut self.substrate.entities,
            self.session.binary_frame(),
            id,
        );
        ObjectAiOutcome::visited()
    }
}

fn steady_visit_acts(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    unit_voice_visit_interest: &std::collections::BTreeSet<u64>,
    active_wave_links: &ActiveWaveLinks,
    teams: &TeamScriptVm,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    planning: &PlanningState,
    id: u64,
    rules: &RuleSet,
) -> bool {
    use super::techno_ai::{
        allied_target_drops, house_heal_frame, house_heals, illegal_target_drop_frame,
        target_reach_asks,
    };
    let frame = session.binary_frame();
    let Some(entity) = entities.get(id) else {
        return true;
    };
    entity.mission_handler_due(frame)
        || entity
            .estimated_health
            .recovers(entity.health.current(), frame)
        || (entity.passive_scan.timer().due(frame)
            && super::techno_ai::passive_block_acts(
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
            ))
        || unit_voice_visit_interest.contains(&id)
        || (entity.attack_target.target().is_some()
            && (illegal_target_drop_frame(frame)
                || target_reach_asks(teams, id, entity)
                || allied_target_drops(
                    playfield_bounds,
                    entities,
                    interner,
                    type_tech_levels,
                    session,
                    alliances,
                    houses,
                    terrain,
                    id,
                    rules,
                )))
        || (house_heal_frame(frame, rules)
            && interner
                .object_type(entity.type_ref(), rules)
                .is_none_or(|object| house_heals(houses, entity, object, frame, rules)))
}

impl Simulation {

    fn steady_check(&mut self, id: u64) -> super::idle_sleep::SleepCheck {
        let frame = self.session.binary_frame();
        let quiet = self.quiet(id);
        let mut expected = self
            .substrate
            .entities
            .get(id)
            .expect("a steady object is stored")
            .clone();
        expected.settle_sleep(1);
        let now = frame as i32;
        let stage = !quiet && expected.native_stage().advances(now);
        if stage {
            expected.tick_native_stage(now);
        }
        let hash = !stage && self.idle_sleep.steady_hashed != frame.wrapping_add(1);
        if hash {
            self.idle_sleep.steady_hashed = frame.wrapping_add(1);
        }
        self.sleep_check("steady AI", id, expected, hash)
    }
}

pub(super) fn steady_candidate(
    hidden_occupation: &HiddenOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    object_custom_sounds: &std::collections::BTreeMap<u64, SoundReference>,
    idle_sleep: &IdleSleep,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    if !idle_sleep.is_on()
        || !matches!(
            entities.category_of(id),
            Some(EntityCategory::Unit | EntityCategory::Infantry)
        )
        || entities.is_steady(id)
        || object_custom_sounds.contains_key(&id)
        || extension_steps_unsorted(rules)
        || session.uses_local_player_shroud()
        || !session.rule_policy().allows_idle_object_sleep()
    {
        return false;
    }
    let frame = session.binary_frame();
    entities.get(id).is_some_and(|entity| {
        interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| {
                ai_rests(entity, object, frame, rules)

                    && (entity.attack_target.target().is_none()
                        || !super::techno_ai::combat_damage_heals(entities, interner, entity, object, rules))

                    && super::techno_ai::behind_indicator_coord(hidden_occupation, entities, terrain_objects, terrain, id, entity, object)
                        .and_then(super::techno_ai::behind_indicator_cell)
                        .is_none_or(|(rx, ry)| {
                            hidden_occupation.count(rx, ry) == 0
                        })
            })
    })
}

fn resting_candidate_at(
    logic: &LogicVector,
    hidden_occupation: &HiddenOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    object_custom_sounds: &std::collections::BTreeMap<u64, SoundReference>,
    idle_sleep: &IdleSleep,
    terrain: Option<&ResolvedTerrainGrid>,
    index: usize,
    rules: &RuleSet,
    speed: crate::sim::movement::SpeedRules<'_>,
) -> Option<RestMark> {
    let id = *logic.as_slice().get(index)?;
    let quiet = quiet_candidate(
        entities,
        interner,
        idle_sleep,
        session.binary_frame(),
        id,
        rules,
        speed,
    );
    let steady = steady_candidate(
        hidden_occupation,
        entities,
        interner,
        terrain_objects,
        session,
        object_custom_sounds,
        idle_sleep,
        terrain,
        id,
        rules,
    );
    (quiet.is_some() || steady).then_some((id, quiet, steady))
}

pub(super) fn mark_resting_after_pass(
    logic: &LogicVector,
    hidden_occupation: &HiddenOccupationGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    object_custom_sounds: &std::collections::BTreeMap<u64, SoundReference>,
    houses: &Houses,
    idle_sleep: &IdleSleep,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
) {
    if !idle_sleep.is_on() {
        return;
    }
    let marks = {
        let speed = crate::sim::movement::SpeedRules::new(rules, interner, houses);
        crate::sim::parallel::filter_map_indices(logic.len(), |index| {
            resting_candidate_at(
                logic,
                hidden_occupation,
                &*entities,
                interner,
                terrain_objects,
                session,
                object_custom_sounds,
                idle_sleep,
                terrain,
                index,
                rules,
                speed,
            )
        })
    };
    for (id, quiet, steady) in marks {
        if let Some(locomotor_rests) = quiet {
            entities.set_quiet(id);
            if locomotor_rests {
                entities.set_locomotor_resting(id);
            }
        }
        if steady {
            entities.set_steady(id);
        }
    }
}

fn ai_rests(entity: &GameEntity, object: &ObjectType, frame: u32, rules: &RuleSet) -> bool {
    let health = entity.health.current();

    health > 0
        && health <= object.strength
        && (health == object.strength
            || !crate::sim::combat::veterancy::holds_self_heal(entity, object))

        && entity.mission.queued() == MissionId::NONE

        && !super::techno_ai::off_mission_clear_drops(entity)

        && entity.lifecycle.object_alive()
        && !entity.lifecycle.in_limbo()
        && !entity.death.is_dying()
        && entity.active_tube().is_none()

        && !entity.deactivated.is_offline()
        && entity.drain.is_idle()

        && !entity.needs_warp_ai()

        && !entity.unit_death_counter.running()
        && !entity.unit_firing_counter.counting()
        && object.deploys_into.is_none()

        && !object.is_gattling
        && object.ambient_sound.is_none()

        && entity
            .invulnerability
            .as_ref()
            .is_none_or(|curtain| !curtain.updates(frame as i32))

        && !entity.berserk.is_active()
        && !entity.veterancy.rank_changed()
        && !crate::sim::rocking::updates(entity)
        && !entity.voxel_recoil_moves()
        && !GameEntity::charges_turret(object)
        && entity.door_rests()
        && entity.behind_anim().is_none()

        && !entity.is_falling_down()

        && entity.bomb().is_none()
        && entity.slave_manager().is_none()
        && entity.capture_manager().is_none()
        && entity.spawn_manager().is_none()
        && entity.cloak().is_none()
        && !super::techno_ai_cloak::cloak_producer_ticks(entity, object, rules.ares())

        && !entity.flashing.counting()
        && !crate::sim::particles::spawn::damage_sparks_admit(entity, object, rules)
}

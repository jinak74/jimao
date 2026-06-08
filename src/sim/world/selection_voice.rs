use super::Simulation;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::world_orders::control_projection;

#[cfg(all(test, tests_sim_world_p_s))]
#[path = "selection_voice_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_world_p_s))]
#[path = "order_voice_tests.rs"]
mod order_tests;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct DeployVoiceSuppression(bool);

impl DeployVoiceSuppression {

    pub(crate) const fn get(self) -> bool {
        self.0
    }

    pub fn suppress(&mut self) {
        self.0 = true;
    }

    pub(crate) fn clear(&mut self) {
        self.0 = false;
    }
}

impl Simulation {

    pub fn selection_voice_request<'a>(
        &mut self,
        rules: &'a RuleSet,
        entity_id: u64,
        voices_enabled: bool,
    ) -> Option<&'a str> {
        selection_voice_request(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &mut self.main_rng,
            &self.houses,
            rules,
            entity_id,
            voices_enabled,
        )
    }
}

pub fn selection_voice_request<'a>(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    main_rng: &mut SimRng,
    houses: &Houses,
    rules: &'a RuleSet,
    entity_id: u64,
    voices_enabled: bool,
) -> Option<&'a str> {
    let entity = entities.get(entity_id)?;
    let audible_owner = control_projection(session, houses).can_order(entity.owner());
    let passive = houses
        .get(&entity.owner())
        .is_some_and(|house| house.multiplay_passive());
    if !voices_enabled || (!audible_owner && !passive) {
        return None;
    }
    let object = interner.object_type(entity.type_ref(), rules)?;
    let voices = if entity.seldom.slave.owner().is_some() {
        &object.voice_select_enslaved
    } else if entity.deactivated.is_offline() {
        &object.voice_select_deactivated
    } else {
        &object.voice_select
    };
    voice_request_from_list(main_rng, voices, voices_enabled, audible_owner)
}

impl Simulation {

    pub fn order_voice_request<'a>(
        &mut self,
        rules: &'a RuleSet,
        entity_id: u64,
        voice_field: &str,
        target: Option<crate::sim::combat::TargetKind>,
        voices_enabled: bool,
    ) -> Option<&'a str> {
        order_voice_request(
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &mut self.main_rng,
            &self.house_alliances,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            rules,
            entity_id,
            voice_field,
            target,
            voices_enabled,
        )
    }
}

pub fn order_voice_request<'a>(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    main_rng: &mut SimRng,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    rules: &'a RuleSet,
    entity_id: u64,
    voice_field: &str,
    target: Option<crate::sim::combat::TargetKind>,
    voices_enabled: bool,
) -> Option<&'a str> {
    if !voices_enabled {
        return None;
    }
    if voice_field == "VoiceAttack" {
        return attack_voice_request(
            entities,
            interner,
            terrain_objects,
            session,
            main_rng,
            alliances,
            houses,
            terrain,
            overlays,
            rules,
            entity_id,
            target,
            voices_enabled,
        );
    }
    let entity = entities.get(entity_id)?;
    let audible_owner = control_projection(session, houses).can_order(entity.owner());
    let object = interner.object_type(entity.type_ref(), rules)?;

    if voice_field == "VoiceSpecialAttack" {
        return voice_request_from_list(
            main_rng,
            &object.voice_special_attack,
            voices_enabled,
            audible_owner,
        );
    }
    let scalar = match voice_field {
        "VoiceMove" => None,
        "VoiceHarvest" => object.voice_harvest(),
        "VoiceEnter" => object.voice_enter(),
        "VoiceCapture" => object.voice_capture().or(object.voice_enter()),
        _ => return None,
    };
    if let Some(sound) = scalar {
        return crate::sim::world::Simulation::queue_voice_request(
            Some(sound),
            voices_enabled,
            audible_owner,
        );
    }

    voice_request_from_list(main_rng, object.voice_move(), voices_enabled, audible_owner)
}

fn attack_voice_request<'a>(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    main_rng: &mut SimRng,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    rules: &'a RuleSet,
    entity_id: u64,
    target: Option<crate::sim::combat::TargetKind>,
    voices_enabled: bool,
) -> Option<&'a str> {
    use crate::map::resolved_terrain::NativeCellQuery;
    use crate::sim::combat::{combat_weapon, veterancy};

    let entity = entities.get(entity_id)?;
    let audible_owner = control_projection(session, houses).can_order(entity.owner());
    let object = interner.object_type(entity.type_ref(), rules)?;

    let cells = terrain.map(NativeCellQuery::isolated);
    let index = combat_weapon::select_weapon_index_against_in_query(
        rules,
        entity,
        object,
        &combat_weapon::attacker_facts(entity, object),
        target.as_ref(),
        entities,
        terrain_objects,
        overlays,
        session.binary_frame(),
        interner,
        cells.as_ref(),
        Some(alliances),
    )?;

    if index == -1 {
        return None;
    }
    let weapon = combat_weapon::get_weapon(entity, object, index, &*entities, rules, interner);

    if rules.ares() {
        let set = |voice: Option<&'a str>| voice.filter(|voice| !voice.is_empty());
        let repair = weapon.is_some_and(|weapon| weapon.damage < 0);
        let voice = repair
            .then(|| {
                set(object.ares_voice_repair()).or_else(|| {
                    (object.id == "FV")
                        .then(|| set(rules.general.voice_ifv_repair()))
                        .flatten()
                })
            })
            .flatten()
            .or_else(|| {
                veterancy::raw_is_elite(entity.veterancy.raw())
                    .then(|| set(object.voice_attack_override(index, true)))
                    .flatten()
            })
            .or_else(|| set(object.voice_attack_override(index, false)));
        if let Some(sound) = voice {
            return crate::sim::world::Simulation::queue_voice_request(
                Some(sound),
                voices_enabled,
                audible_owner,
            );
        }
        let voices = object.voice_attack();
        if voices.is_empty() {
            return None;
        }
        let index = main_rng.next_range_i32_inclusive(0, voices.len() as i32 - 1);
        return crate::sim::world::Simulation::queue_voice_request(
            voices.get(index as usize).map(String::as_str),
            voices_enabled,
            audible_owner,
        );
    }
    let scalar =
        if weapon.is_some_and(|weapon| weapon.damage < 0) && object.id.eq_ignore_ascii_case("FV") {

            rules.general.voice_ifv_repair()
        } else {
            object.voice_attack_override(index, veterancy::raw_is_elite(entity.veterancy.raw()))
        };
    if let Some(sound) = scalar {
        return crate::sim::world::Simulation::queue_voice_request(
            Some(sound),
            voices_enabled,
            audible_owner,
        );
    }

    voice_request_from_list(
        main_rng,
        object.voice_attack(),
        voices_enabled,
        audible_owner,
    )
}

impl Simulation {

    fn queue_voice_request(
        sound: Option<&str>,
        voices_enabled: bool,
        audible_owner: bool,
    ) -> Option<&str> {
        sound.filter(|sound| voices_enabled && audible_owner && !sound.is_empty())
    }

    pub fn deploy_voice_request<'a>(
        &mut self,
        rules: &'a RuleSet,
        entity_id: u64,
        voices_enabled: bool,
    ) -> Option<&'a str> {
        deploy_voice_request(
            &mut self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            rules,
            entity_id,
            voices_enabled,
        )
    }
}

pub fn deploy_voice_request<'a>(
    entities: &mut EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    rules: &'a RuleSet,
    entity_id: u64,
    voices_enabled: bool,
) -> Option<&'a str> {
    use crate::map::entities::EntityCategory;
    use crate::sim::combat::TargetKind;

    let entity = entities.get(entity_id)?;
    let audible_owner = control_projection(session, houses).can_order(entity.owner());
    let object = interner.object_type(entity.type_ref(), rules)?;
    if entity.category() == EntityCategory::Structure
        && object.resource_gatherer
        && object.resource_destination
        && let Some(TargetKind::Cell(x, y)) = entity.archive_target()
        && crate::sim::miner::ore_scan::cell_is_tiberium_land(
            terrain,
            overlays,
            Some(rules.overlay_registry()),
            (x, y),
        )
        && let Some(sound) = object.voice_harvest()
    {
        return crate::sim::world::Simulation::queue_voice_request(
            Some(sound),
            voices_enabled,
            audible_owner,
        );
    }
    let request = if entity.deploy_voice_suppressed() {
        None
    } else {
        let sound = if entity.category() == EntityCategory::Infantry && entity.is_deployed() {
            object.voice_undeploy()
        } else {
            object.voice_deploy()
        };
        crate::sim::world::Simulation::queue_voice_request(sound, voices_enabled, audible_owner)
    };
    entities
        .get_mut(entity_id)?
        .seldom
        .suppress_deploy_voice
        .clear();
    request
}

fn voice_request_from_list<'a>(
    main_rng: &mut SimRng,
    voices: &'a [String],
    voices_enabled: bool,
    audible_owner: bool,
) -> Option<&'a str> {
    if voices.is_empty() {
        return None;
    }
    let index = (main_rng.next_u32() % voices.len() as u32) as usize;

    crate::sim::world::Simulation::queue_voice_request(
        Some(voices[index].as_str()),
        voices_enabled,
        audible_owner,
    )
}

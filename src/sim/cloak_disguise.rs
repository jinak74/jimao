use std::collections::BTreeMap;

use crate::sim::intern::InternedId;
use crate::sim::rng::SimRng;
use crate::sim::timer::CdTimer;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct StealthAbility {
    granted: bool,
}

pub(crate) fn type_seeds_stealth(
    category: crate::map::entities::EntityCategory,
    object: &crate::rules::object_type::ObjectType,
    ares: bool,
) -> bool {
    use crate::map::entities::EntityCategory;
    object.cloakable
        && (matches!(category, EntityCategory::Unit | EntityCategory::Infantry) || ares)
}

impl StealthAbility {

    pub(crate) fn active(self, type_seed: bool) -> bool {
        type_seed || self.granted
    }

    pub(crate) fn grant(&mut self) {
        self.granted = true;
    }

    pub(crate) fn granted(self) -> bool {
        self.granted
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CloakStepTimer {
    timer: CdTimer,
    speed: i32,
}

impl CloakStepTimer {

    pub fn timer(&self) -> CdTimer {
        self.timer
    }

    pub fn speed(&self) -> i32 {
        self.speed
    }

    const fn started(now: i32, speed: i32) -> Self {
        Self {
            timer: CdTimer::started(now, speed),
            speed,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]

pub struct CloakRuntime {

    state: i32,

    depth: u32,

    step_delta: i32,
    step_timer: CloakStepTimer,

    recloak_delay: CdTimer,

    building_stage: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BuildingFadeEdge {

    Cloaked,

    Uncloaked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CloakTickFacts {
    pub current_frame: i32,

    pub state_zero_head_allows: bool,

    pub can_auto_cloak: bool,

    pub should_uncloak: bool,

    pub health_above_red: bool,
    pub cloaking_speed: i32,
    pub cloak_delay_frames: i32,
    cloaking_stages: i32,
    invisible: bool,
    owned_by_current_house: bool,
    is_building: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisualCharacterQuery {
    force_sensor: bool,
    graphical_client: bool,
    observer_present: bool,
    observer_senses_cell: bool,
    mutually_allied: bool,
    is_campaign: bool,
    map_editor: bool,
}

impl VisualCharacterQuery {

    pub(crate) const fn forced(&self) -> bool {
        self.force_sensor
    }

    pub const fn screen(
        graphical_client: bool,
        observer_present: bool,
        observer_senses_cell: bool,
        mutually_allied: bool,
        is_campaign: bool,
        map_editor: bool,
    ) -> Self {
        Self {
            force_sensor: false,
            graphical_client,
            observer_present,
            observer_senses_cell,
            mutually_allied,
            is_campaign,
            map_editor,
        }
    }

    pub const fn sensor(
        observer_present: bool,
        observer_senses_cell: bool,
        map_editor: bool,
    ) -> Self {
        Self {
            force_sensor: true,
            graphical_client: true,
            observer_present,
            observer_senses_cell,
            mutually_allied: false,
            is_campaign: false,
            map_editor,
        }
    }
}

pub(crate) fn visual_character(
    state: i32,
    progress: i32,
    cloaking_stages: i32,
    invisible: bool,
    is_building: bool,
    owned_by_current_house: bool,
    owner_present: bool,
    query: VisualCharacterQuery,
) -> u8 {
    if invisible && owned_by_current_house {
        return 0;
    }
    if invisible && !query.map_editor {
        return 5;
    }
    if state == 0 || query.map_editor || is_building {
        return 0;
    }
    if state == 2 {
        return hidden_unless_sensed(owned_by_current_house, owner_present, query);
    }
    if progress <= 0 {
        return 0;
    }

    let scaled = if cloaking_stages == 0 {
        0
    } else {
        (i64::from(progress) * 256 / i64::from(cloaking_stages)) as i32
    };
    match scaled {
        ..=63 => 1,
        64..=127 => 2,
        128..=191 => 3,
        _ if !query.force_sensor && owned_by_current_house => 3,
        192..=254 => 4,
        _ => 5,
    }
}

fn hidden_unless_sensed(
    owned_by_current_house: bool,
    owner_present: bool,
    query: VisualCharacterQuery,
) -> u8 {
    if query.force_sensor {
        return if query.observer_present && query.observer_senses_cell {
            3
        } else {
            5
        };
    }
    if !query.graphical_client || owned_by_current_house || query.observer_senses_cell {
        return 3;
    }
    if !query.is_campaign && owner_present && query.observer_present && query.mutually_allied {
        3
    } else {
        5
    }
}

pub(crate) fn building_stage_visual_character(
    stage: u8,
    owned_by_current_house: bool,
    owner_present: bool,
    query: VisualCharacterQuery,
) -> u8 {
    debug_assert!(stage != 0);
    match stage {
        ..=5 => 1,
        6..=10 => 2,
        _ => hidden_unless_sensed(owned_by_current_house, owner_present, query),
    }
}

impl CloakTickFacts {

    pub(crate) fn cloaking_stages(&self) -> i32 {
        self.cloaking_stages
    }

    pub fn new(
        current_frame: i32,
        state_zero_head_allows: bool,
        can_auto_cloak: bool,
        should_uncloak: bool,
        health_above_red: bool,
        cloaking_speed: i32,
        cloak_delay_frames: i32,
        cloaking_stages: i32,
        invisible: bool,
        owned_by_current_house: bool,
        is_building: bool,
    ) -> Self {
        Self {
            current_frame,
            state_zero_head_allows,
            can_auto_cloak,
            should_uncloak,
            health_above_red,
            cloaking_speed,
            cloak_delay_frames,
            cloaking_stages,
            invisible,
            owned_by_current_house,
            is_building,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CloakTickResult {
    pub transitioned: bool,
    pub consumed_scenario_rng: bool,

    pub play_cloak_sound: bool,

    pub began_cloaking: bool,

    pub completed_cloak: bool,

    pub completed_uncloak: bool,
}

impl CloakRuntime {

    pub fn state(&self) -> i32 {
        self.state
    }

    pub fn depth(&self) -> u32 {
        self.depth
    }

    pub fn step_delta(&self) -> i32 {
        self.step_delta
    }

    pub fn step_timer(&self) -> CloakStepTimer {
        self.step_timer
    }

    pub fn recloak_delay(&self) -> CdTimer {
        self.recloak_delay
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_state_for_test(&mut self, state: i32) {
        self.state = state;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_depth_for_test(&mut self, depth: u32) {
        self.depth = depth;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_building_stage_for_test(&mut self, stage: u8) {
        self.building_stage = stage;
    }

    pub fn new(current_frame: i32) -> Self {
        Self {
            state: 0,
            depth: 0,
            step_delta: 0,
            step_timer: CloakStepTimer::started(current_frame, 0),
            recloak_delay: CdTimer::started(current_frame, 0),
            building_stage: 0,
        }
    }

    pub fn building_stage(&self) -> u8 {
        self.building_stage
    }

    pub(crate) fn step_building_fade(&mut self) -> Option<BuildingFadeEdge> {
        match self.state {
            1 if self.building_stage < 15 => {
                self.building_stage += 1;
                if self.building_stage == 15 {
                    self.state = 2;
                    return Some(BuildingFadeEdge::Cloaked);
                }
            }
            3 => {

                self.building_stage = self.building_stage.saturating_sub(1);
                if self.building_stage == 0 {
                    self.state = 0;
                    return Some(BuildingFadeEdge::Uncloaked);
                }
            }
            _ => {}
        }
        None
    }

    pub(crate) fn restart_progress_after_player_load(&mut self, binary_frame: i32) {
        self.depth = 0;
        self.step_delta = 1;
        self.step_timer = CloakStepTimer::started(binary_frame, 0);
    }

    pub fn establish_unlimbo_fully_cloaked(&mut self) {
        self.state = 2;
    }

    fn advance_due_step(&mut self, now: i32) {
        if self.step_timer.speed == 0 || !self.step_timer.timer.expired(now) {
            return;
        }
        self.depth = if self.step_delta < 0 {
            self.depth.saturating_sub(self.step_delta.unsigned_abs())
        } else {
            self.depth.wrapping_add(self.step_delta as u32)
        };
        self.step_timer.timer.start(now, self.step_timer.speed);
    }

    pub fn tick(&mut self, facts: CloakTickFacts, rng: &mut SimRng) -> CloakTickResult {
        let mut result = CloakTickResult {
            transitioned: false,
            consumed_scenario_rng: false,
            play_cloak_sound: false,
            began_cloaking: false,
            completed_cloak: false,
            completed_uncloak: false,
        };
        if self.state == 0 {
            if !facts.state_zero_head_allows || !facts.can_auto_cloak {
                return result;
            }
            let start = if facts.health_above_red {
                true
            } else {
                result.consumed_scenario_rng = true;
                rng.next_range_u32_inclusive(0, 99) < 4
            };
            if start {
                let start = self.start_cloaking(facts.current_frame, facts.cloaking_speed, false);
                result.transitioned = start.transitioned;
                result.play_cloak_sound = start.play_sound;
                result.began_cloaking = start.transitioned;
            }
            return result;
        }

        self.advance_due_step(facts.current_frame);
        match self.state {
            1 => {

                if self.step_timer.speed == 0 {
                    self.step_timer = CloakStepTimer::started(facts.current_frame, 1);
                }
                match visual_character(
                    self.state,
                    self.depth as i32,
                    facts.cloaking_stages,
                    facts.invisible,
                    facts.is_building,
                    facts.owned_by_current_house,
                    true,
                    VisualCharacterQuery::sensor(false, false, false),
                ) {
                    2 if !facts.health_above_red => {
                        result.consumed_scenario_rng = true;
                        if rng.next_range_u32_inclusive(0, 99) <= 9 {
                            let start = self.start_uncloaking(
                                facts.current_frame,
                                facts.cloaking_speed,
                                facts.cloaking_stages,
                                true,
                            );
                            result.transitioned = start.transitioned;
                            result.play_cloak_sound = start.play_sound;
                        }
                    }
                    3 | 5 => {
                        self.state = 2;
                        self.depth = 0;
                        self.step_delta = 0;
                        self.step_timer = CloakStepTimer::started(facts.current_frame, 0);
                        result.transitioned = true;
                        result.completed_cloak = true;
                    }
                    _ => {}
                }
            }
            2 if facts.should_uncloak => {
                let start = self.start_uncloaking(
                    facts.current_frame,
                    facts.cloaking_speed,
                    facts.cloaking_stages,
                    false,
                );
                result.transitioned = start.transitioned;
                result.play_cloak_sound = start.play_sound;
            }
            3 => match visual_character(
                self.state,
                self.depth as i32,
                facts.cloaking_stages,
                facts.invisible,
                facts.is_building,
                facts.owned_by_current_house,
                true,
                VisualCharacterQuery::sensor(false, false, false),
            ) {
                0 => {
                    self.state = 0;
                    self.depth = 0;
                    self.step_delta = 0;
                    self.step_timer = CloakStepTimer::started(facts.current_frame, 0);
                    self.recloak_delay =
                        CdTimer::started(facts.current_frame, facts.cloak_delay_frames);
                    result.transitioned = true;
                    result.completed_uncloak = true;
                }
                1 if facts.can_auto_cloak => {
                    let start =
                        self.start_cloaking(facts.current_frame, facts.cloaking_speed, true);
                    result.transitioned = start.transitioned;
                    result.play_cloak_sound = start.play_sound;
                    result.began_cloaking = start.transitioned;
                }
                _ => {}
            },
            _ => {}
        }
        result
    }

    pub fn is_fully_cloaked(&self) -> bool {
        self.state == 2
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct CloakStore {
    records: BTreeMap<u64, CloakRuntime>,
}

impl ObjectSubstrate {
    pub(crate) fn cloak(&self, id: u64) -> Option<&CloakRuntime> {
        self.cloaks
            .records
            .get(&id)
            .or_else(|| self.entities.get(id)?.cloak())
    }

    pub(crate) fn update_cloak<T>(
        &mut self,
        id: u64,
        update: impl FnOnce(&mut CloakRuntime) -> T,
    ) -> Option<T> {
        if !self.cloaks.records.contains_key(&id) {
            self.import_cloak_cache(id);
        }
        let result = update(self.cloaks.records.get_mut(&id)?);
        let cloak = *self.cloaks.records.get(&id)?;
        if self.entities.get(id).and_then(|entity| entity.cloak()) == Some(&cloak) {
            return Some(result);
        }
        if let Some(entity) = self.entities.get_mut(id) {
            if let Some(cached) = entity.cloak_mut() {
                *cached = cloak;
            } else {
                entity.install_cloak(Some(Box::new(cloak)));
            }
        }
        Some(result)
    }

    pub(crate) fn install_cloak_record(&mut self, id: u64, cloak: CloakRuntime) {
        let Some(entity) = self.entities.get_mut(id) else {
            return;
        };
        self.cloaks.records.insert(id, cloak);
        entity.install_cloak(Some(Box::new(cloak)));
    }

    pub(crate) fn install_cloak_state(&mut self, id: u64, current_frame: i32, fully_cloaked: bool) {
        let Some(mut cloak) = self.cloak(id).copied() else {
            let mut cloak = CloakRuntime::new(current_frame);
            if fully_cloaked {
                cloak.establish_unlimbo_fully_cloaked();
            }
            self.install_cloak_record(id, cloak);
            return;
        };
        if fully_cloaked {
            cloak.establish_unlimbo_fully_cloaked();
            self.install_cloak_record(id, cloak);
        }
    }

    pub(crate) fn install_cloak_if_absent(&mut self, id: u64, current_frame: i32) {
        if self.cloak(id).is_some() {
            return;
        }
        self.install_cloak_record(id, CloakRuntime::new(current_frame));
    }

    pub(crate) fn import_cloak_cache(&mut self, id: u64) {
        if let Some(cloak) = self
            .entities
            .get(id)
            .and_then(|entity| entity.cloak())
            .copied()
        {
            self.cloaks.records.insert(id, cloak);
        }
    }

    pub(crate) fn rebuild_cloaks(&mut self) {
        self.cloaks.records = self
            .entities
            .iter_sorted()
            .filter_map(|(id, entity)| entity.cloak().copied().map(|cloak| (id, cloak)))
            .collect();
        #[cfg(debug_assertions)]
        self.debug_assert_cloaks();
    }

    pub(crate) fn remove_cloak(&mut self, id: u64) {
        self.cloaks.records.remove(&id);
        if let Some(entity) = self.entities.get_mut(id) {
            entity.install_cloak(None);
        }
    }

    #[cfg(debug_assertions)]
    fn debug_assert_cloaks(&self) {
        for (id, entity) in self.entities.iter_sorted() {
            debug_assert_eq!(
                entity.cloak().copied(),
                self.cloaks.records.get(&id).copied(),
                "cloak cache differs from its authoritative record"
            );
        }
        debug_assert_eq!(
            self.cloaks.records.len(),
            self.entities
                .iter_sorted()
                .filter(|(_, entity)| entity.cloak().is_some())
                .count(),
            "cloak table contains a missing entity"
        );
    }
}

pub fn cloak_rejects_candidate(
    candidate_fully_cloaked: bool,
    attacker_house_senses_candidate_cell: bool,
    same_owner: bool,
) -> bool {
    candidate_fully_cloaked && !attacker_house_senses_candidate_cell && !same_owner
}

pub fn is_disguised_to(
    raw_disguised: bool,
    owner_allied_with_observer: bool,
    observer_detects_disguise_at_cell: bool,
    disguised_as_is_observer_or_ally: bool,
    disguised_as_house_present: bool,
) -> bool {
    if !raw_disguised || owner_allied_with_observer || observer_detects_disguise_at_cell {
        return false;
    }
    !disguised_as_house_present || disguised_as_is_observer_or_ally
}

impl crate::sim::game_entity::GameEntity {

    pub fn is_disguised_to(
        &self,
        observer: InternedId,
        fog: Option<&crate::sim::vision::FogState>,
        alliances: Option<&crate::sim::house_diplomacy::HouseAlliances>,
        interner: &crate::sim::intern::StringInterner,
    ) -> bool {
        let Some(disguise) = self.seldom.disguise.as_ref() else {
            return false;
        };

        if matches!(
            self.category(),
            crate::map::entities::EntityCategory::Structure
                | crate::map::entities::EntityCategory::Aircraft
        ) {
            return disguise.disguised;
        }
        let allied = |asker: InternedId, other: InternedId| {
            crate::sim::combat::combat_weapon::is_ally_by_object(alliances, interner, asker, other)
        };
        is_disguised_to(
            disguise.disguised,
            allied(self.owner(), observer),
            fog.is_some_and(|fog| {
                fog.detects_disguise_for_house(observer, self.position.rx(), self.position.ry())
            }),
            disguise
                .disguised_as_house
                .is_some_and(|fake| allied(observer, fake)),
            disguise.disguised_as_house.is_some(),
        )
    }

    pub fn disguise_house(
        &self,
        skip_own: bool,
        current_player: Option<InternedId>,
        owner_allied_with_player: bool,
    ) -> Option<InternedId> {
        use crate::map::entities::EntityCategory;
        let worn = self
            .seldom
            .disguise
            .as_ref()
            .and_then(DisguiseRuntime::house);
        match self.category() {
            EntityCategory::Unit | EntityCategory::Infantry
                if owner_allied_with_player && !skip_own =>
            {
                Some(self.owner())
            }
            EntityCategory::Unit => worn,
            EntityCategory::Infantry => worn.or(current_player),
            EntityCategory::Structure | EntityCategory::Aircraft => None,
        }
    }

    pub fn disguise_hides_house_from(
        &self,
        player: InternedId,
        fog: Option<&crate::sim::vision::FogState>,
        alliances: Option<&crate::sim::house_diplomacy::HouseAlliances>,
        interner: &crate::sim::intern::StringInterner,
    ) -> bool {
        self.disguise_house(true, Some(player), false).is_none()
            && self.is_disguised_to(player, fog, alliances, interner)
    }
}

pub fn disguise_rejects_candidate(
    is_disguised_to_attacker: bool,
    attacker_detects_disguise: bool,
    blink_frames_remaining: i32,
    attacker_house_is_human: bool,
) -> DisguiseGateOutcome {
    if !is_disguised_to_attacker || attacker_detects_disguise {
        return DisguiseGateOutcome::Accept;
    }
    if blink_frames_remaining == 0 {
        return DisguiseGateOutcome::Reject;
    }
    if attacker_house_is_human {
        return DisguiseGateOutcome::Reject;
    }
    DisguiseGateOutcome::AiDetectionRoll
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisguiseGateOutcome {

    Accept,

    Reject,

    AiDetectionRoll,
}

#[path = "cloak_transitions.rs"]
pub(crate) mod transitions;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::capture_manager::update_disguise_ring_visibility;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::ObjectSubstrate;
#[cfg(any(test, feature = "test-support"))]
use transitions::{StartCloakingResult, StartUncloakingResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DisguiseRuntime {
    disguised: bool,
    disguise_creation_frame: u32,
    disguise_type: Option<InternedId>,
    disguised_as_house: Option<InternedId>,
    reveal_timer: CdTimer,

    blink_timer: CdTimer,
}

impl Default for DisguiseRuntime {
    fn default() -> Self {
        Self::new(0)
    }
}

impl crate::sim::game_entity::GameEntity {

    pub(crate) fn disguise_mut(&mut self, frame: u32) -> &mut DisguiseRuntime {
        self.seldom
            .disguise
            .get_or_insert_with(|| DisguiseRuntime::new(frame))
    }
}

impl DisguiseRuntime {
    pub const fn new(construction_frame: u32) -> Self {
        Self {
            disguised: false,
            disguise_creation_frame: 0,
            disguise_type: None,
            disguised_as_house: None,
            reveal_timer: CdTimer::started(construction_frame as i32, 0),
            blink_timer: CdTimer::started(construction_frame as i32, 0),
        }
    }

    pub const fn is_disguised(&self) -> bool {
        self.disguised
    }

    pub const fn creation_frame(&self) -> u32 {
        self.disguise_creation_frame
    }

    pub const fn type_id(&self) -> Option<InternedId> {
        self.disguise_type
    }

    pub const fn house(&self) -> Option<InternedId> {
        self.disguised_as_house
    }

    pub const fn reveal_timer(&self) -> CdTimer {
        self.reveal_timer
    }

    pub const fn blink_timer(&self) -> CdTimer {
        self.blink_timer
    }

    pub(crate) fn hash_state(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        self.disguised.hash(hasher);
        self.disguise_creation_frame.hash(hasher);
        self.disguise_type.hash(hasher);
        self.disguised_as_house.hash(hasher);
        self.reveal_timer.hash(hasher);
        self.blink_timer.hash(hasher);
    }

    pub fn acquire(
        &mut self,
        frame: u32,
        disguise_type: Option<InternedId>,
        house: Option<InternedId>,
    ) {
        self.raise(frame);
        self.disguise_type = disguise_type;
        self.disguised_as_house = house;
    }

    pub(crate) fn wear_from_construction(
        &mut self,
        disguise_type: Option<InternedId>,
        house: InternedId,
    ) {
        self.disguised = true;
        self.disguised_as_house = Some(house);
        self.disguise_type = disguise_type;
    }

    fn raise(&mut self, frame: u32) {
        self.disguised = true;
        self.disguise_creation_frame = frame;
    }

    pub fn clear_unit(&mut self) {
        self.disguised = false;
        self.disguise_type = None;
        self.disguised_as_house = None;
    }

    pub(crate) fn block_reacquisition(&mut self, current_frame: u32, duration: i32) {
        self.reveal_timer.start(current_frame as i32, duration);
    }

    pub(crate) fn receive_damage_reveal(
        &mut self,
        current_frame: u32,
        modified_damage: i32,
        category: crate::map::entities::EntityCategory,
    ) {
        self.clear(category);
        self.block_reacquisition(current_frame, modified_damage.wrapping_shl(1));
    }

    pub(crate) fn clear(&mut self, category: crate::map::entities::EntityCategory) {
        if self.disguised {
            if category == crate::map::entities::EntityCategory::Unit {
                self.clear_unit();
            } else {
                self.disguised = false;
            }
        }
    }

    pub fn reveal_blocks(&self, current_frame: u32) -> bool {
        !self.reveal_timer.expired(current_frame as i32)
    }

    pub(crate) fn start_fire_blink(&mut self, current_frame: u32, duration: i32) {
        self.blink_timer.start(current_frame as i32, duration);
    }

    pub fn blink_remaining(&self, current_frame: u32) -> i32 {
        self.blink_timer.remaining(current_frame as i32)
    }
}

impl crate::sim::world::Simulation {

    pub fn forced_disguise_type(
        &self,
        actor: u64,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Option<InternedId> {
        forced_disguise_type(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            actor,
            rules,
        )
    }
}

pub fn forced_disguise_type(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    actor: u64,
    rules: &crate::rules::ruleset::RuleSet,
) -> Option<InternedId> {
    use crate::map::entities::EntityCategory;
    let entity = entities.get(actor)?;
    if !matches!(
        entity.category(),
        EntityCategory::Infantry | EntityCategory::Unit
    ) {
        return None;
    }
    if let Some(kind) = entity
        .seldom
        .disguise
        .as_ref()
        .and_then(DisguiseRuntime::type_id)
    {
        return Some(kind);
    }
    if entity.category() != EntityCategory::Infantry {
        return None;
    }

    if session.execution_topology().is_lockstep() {
        return None;
    }
    let side = session
        .current_house()
        .and_then(|id| houses.get(&id))
        .map(|house| house.side_index());
    let worn = match side {
        Some(side) => match rules.side_disguise(side) {
            Some(value) => value,
            None => rules.general.infantry_disguises[match side {
                0 => 0,
                1 => 1,
                _ => 2,
            }]
            .as_deref(),
        },
        None => rules.general.infantry_disguises[2].as_deref(),
    };
    worn.and_then(|name| interner.get(name))
}

pub(crate) fn disguise_as(
    entities: &mut EntityStore,
    interner: &crate::sim::intern::StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    firer: u64,
    target: Option<u64>,
    target_present: bool,
    rules: &crate::rules::ruleset::RuleSet,
) {
    use crate::map::entities::EntityCategory;

    let Some(category) = entities.get(firer).map(|e| e.category()) else {
        return;
    };
    let worn = match category {
        EntityCategory::Infantry => {
            let Some(target) = target
                .and_then(|id| entities.get(id))
                .filter(|target| target.category() == EntityCategory::Infantry)
            else {
                return;
            };
            Some(
                match target.seldom.disguise.as_ref().filter(|d| d.is_disguised()) {
                    Some(disguise) => (
                        forced_disguise_type(
                            &*entities,
                            interner,
                            session,
                            houses,
                            target.stable_id(),
                            rules,
                        ),
                        disguise.house().or(session.current_house()),
                    ),
                    None => (Some(target.type_ref()), Some(target.owner())),
                },
            )
        }
        EntityCategory::Structure | EntityCategory::Aircraft if target_present => None,
        EntityCategory::Structure | EntityCategory::Aircraft => return,
        EntityCategory::Unit => {
            log::debug!("UnitClass::DisguiseAs 746670 for {firer} is not ported");
            return;
        }
    };
    let frame = session.binary_frame();

    entities.note_look(firer);
    let disguise = entities
        .get_mut(firer)
        .expect("present firer")
        .disguise_mut(frame);
    match worn {
        Some((kind, house)) => disguise.acquire(frame, kind, house),
        None => disguise.raise(frame),
    }
}

pub(crate) fn update_unit_disguise(
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    session: &ScenarioSession,
    rng: &mut SimRng,
    alliances: &crate::sim::house_diplomacy::HouseAlliances,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) -> Result<(), String> {
    use crate::map::cell_index::NativeCellIdentity;
    use crate::map::entities::EntityCategory;
    use crate::map::resolved_terrain::NativeCellQuery;
    use crate::sim::movement::locomotor::MovementLayer;

    let Some(entity) = substrate.entities.get(id) else {
        return Ok(());
    };
    let Some(object_type) = interner.object_type(entity.type_ref(), rules) else {
        return Ok(());
    };
    if entity.category() != EntityCategory::Unit
        || !object_type.can_disguise
        || object_type.perma_disguise
    {
        return Ok(());
    }
    let frame = session.binary_frame();

    let moving = crate::sim::movement::motion_query::is_moving(entity)
        .ok_or_else(|| format!("UpdateDisguise7468C0: Unit {id} has no locomotor"))?;
    let acquire = !entity
        .seldom
        .disguise
        .as_ref()
        .is_some_and(|d| d.is_disguised())
        && !moving
        && object_type.disguise_when_still
        && entity.seldom.radio_contacts.slot(0).is_none();
    if moving {
        if let Some(disguise) = substrate
            .entities
            .get_mut(id)
            .and_then(|e| e.seldom.disguise.as_mut())
        {
            disguise.clear_unit();
        }
    } else {

        let mut adjacent_enemy = false;
        if (frame as i32) % 8 != 0 {
            let terrain = resolved_terrain
                .ok_or_else(|| format!("UpdateDisguise7468C0: Unit {id} has no resolved map"))?;
            let position =
                crate::sim::movement::ground_pose::position_world_coord(&entity.position);

            let origin = ((position.x / 256) as i16, (position.y / 256) as i16);
            let query = NativeCellQuery::canonical(terrain);
            let current = query.lookup_world(position.x, position.y);
            let layer = if terrain.native_cell_is_concrete_bridge(current) {
                MovementLayer::Bridge
            } else {
                MovementLayer::Ground
            };
            for (dx, dy) in crate::util::direction::DIRECTION_DELTAS {
                let cell = query.lookup((
                    origin.0.wrapping_add(dx as i16),
                    origin.1.wrapping_add(dy as i16),
                ));

                if matches!(cell, NativeCellIdentity::Dummy) {
                    continue;
                }
                let (x, y) = query.coord(cell);
                if let Some(neighbor) = substrate
                    .occupancy
                    .first_category_on_layer(
                        x as u16,
                        y as u16,
                        layer,
                        EntityCategory::Infantry,
                        &substrate.entities,
                    )
                    .and_then(|other| substrate.entities.get(other))
                    && !crate::sim::combat::combat_weapon::is_ally_by_object(
                        Some(alliances),
                        &*interner,
                        entity.owner(),
                        neighbor.owner(),
                    )
                {
                    adjacent_enemy = true;
                    break;
                }
            }
        }
        if adjacent_enemy {
            let state = substrate
                .entities
                .get_mut(id)
                .expect("live disguise owner")
                .disguise_mut(frame);
            state.block_reacquisition(frame, rules.general.infantry_blink_disguise_time);
            state.clear_unit();
        } else if acquire
            && !entity
                .seldom
                .disguise
                .as_ref()
                .is_some_and(|d| d.reveal_blocks(frame))
        {

            let last = rules
                .general
                .default_mirage_disguises
                .len()
                .checked_sub(1)
                .ok_or_else(|| {
                    "UpdateDisguise7468C0: DefaultMirageDisguises is empty".to_owned()
                })?;
            let picked = rng.next_range_i32_inclusive(0, last as i32) as usize;
            let disguise_type = interner.intern(&rules.general.default_mirage_disguises[picked]);
            substrate.entities.note_look(id);
            substrate
                .entities
                .get_mut(id)
                .expect("live disguise owner")
                .disguise_mut(frame)
                .acquire(frame, Some(disguise_type), None);
        }
    }

    update_disguise_ring_visibility(substrate, session, houses, id);
    Ok(())
}

#[cfg(all(test, tests_sim_c_g))]
#[path = "cloak_sound_tests.rs"]
mod sound_tests;

#[cfg(all(test, any(tests_sim_c_g, tests_sim_world_techno)))]
#[path = "mirage_disguise_tests.rs"]
pub(in crate::sim) mod mirage_tests;

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;

    #[test]
    fn cloak_table_owns_writes_and_rebuilds_the_entity_cache() {
        let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::fixture();
        let id = sim
            .construct_object_limbo_at_height(
                "ENGINEER",
                "Americans",
                15,
                15,
                0,
                0,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        sim.substrate
            .install_cloak_record(id, CloakRuntime::new(10));
        sim.substrate.update_cloak(id, |cloak| {
            cloak.set_state_for_test(2);
            cloak.set_depth_for_test(7);
        });
        let cached = sim
            .substrate
            .entities
            .get(id)
            .and_then(|entity| entity.cloak())
            .expect("derived cache");
        assert_eq!((cached.state(), cached.depth()), (2, 7));
        assert_eq!(sim.substrate.cloak(id), Some(cached));

        sim.substrate.cloaks.records.clear();
        sim.substrate.rebuild_cloaks();
        assert_eq!(
            sim.substrate
                .cloak(id)
                .map(|cloak| (cloak.state(), cloak.depth())),
            Some((2, 7))
        );

        sim.substrate.remove_cloak(id);
        assert!(sim.substrate.cloak(id).is_none());
        assert!(
            sim.substrate
                .entities
                .get(id)
                .and_then(|entity| entity.cloak())
                .is_none()
        );
    }

    #[test]
    fn install_cloak_state_applies_fully_cloaked_to_a_new_runtime() {
        let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::fixture();
        let id = sim
            .construct_object_limbo_at_height(
                "ENGINEER",
                "Americans",
                15,
                15,
                0,
                0,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        assert!(sim.substrate.cloak(id).is_none());

        sim.substrate.install_cloak_state(id, 10, true);

        assert_eq!(
            sim.substrate.cloak(id).map(|cloak| cloak.state()),
            Some(2),
            "UnitClass::Unlimbo establishes state 2 on a new runtime"
        );
        assert_eq!(
            sim.substrate
                .entities
                .get(id)
                .and_then(|entity| entity.cloak())
                .map(|cloak| cloak.state()),
            Some(2)
        );
    }

    #[test]
    fn update_cloak_reuses_the_entity_cache_box() {
        let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::fixture();
        let id = sim
            .construct_object_limbo_at_height(
                "ENGINEER",
                "Americans",
                15,
                15,
                0,
                0,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        sim.substrate
            .install_cloak_record(id, CloakRuntime::new(10));
        let before = sim
            .substrate
            .entities
            .get(id)
            .and_then(|entity| entity.cloak())
            .expect("the store installs the cache") as *const CloakRuntime;

        sim.substrate
            .update_cloak(id, |cloak| cloak.set_depth_for_test(7));

        let after = sim
            .substrate
            .entities
            .get(id)
            .and_then(|entity| entity.cloak())
            .expect("the cache survives") as *const CloakRuntime;
        assert_eq!(before, after, "a cloak update reuses the cache allocation");
        assert_eq!(sim.substrate.cloak(id).map(|cloak| cloak.depth()), Some(7));
    }

    #[test]
    fn cloak_transition_vectors() {
        let mut state = CloakRuntime::new(0);
        let mut rng = SimRng::new(1);
        let facts = |frame, can_auto, should_uncloak| CloakTickFacts {
            current_frame: frame,
            state_zero_head_allows: true,
            can_auto_cloak: can_auto,
            should_uncloak,
            health_above_red: true,
            cloaking_speed: 1,
            cloak_delay_frames: 18,
            cloaking_stages: 9,
            invisible: false,
            owned_by_current_house: false,
            is_building: false,
        };
        state.tick(facts(0, true, false), &mut rng);
        assert_eq!(state.state, 1);
        for frame in 1..=5 {
            state.tick(facts(frame, true, false), &mut rng);
        }
        assert_eq!(state.state, 2, "visual state 3 completes active YR cloak");
        state.tick(facts(6, false, true), &mut rng);
        assert_eq!(state.state, 3);
        for frame in 7..=14 {
            state.tick(facts(frame, false, false), &mut rng);
        }
        assert_eq!(state.state, 0);
        assert_eq!(state.recloak_delay.duration(), 18);
    }

    #[test]
    fn a_zero_rate_cloak_stage_restarts_at_the_current_frame() {
        let mut cloak = CloakRuntime::new(0);
        cloak.state = 1;
        let facts = CloakTickFacts {
            current_frame: 50,
            state_zero_head_allows: true,
            can_auto_cloak: true,
            should_uncloak: false,
            health_above_red: true,
            cloaking_speed: 0,
            cloak_delay_frames: 0,
            cloaking_stages: 9,
            invisible: false,
            owned_by_current_house: false,
            is_building: false,
        };
        cloak.tick(facts, &mut SimRng::new(1));
        assert_eq!(cloak.step_timer, CloakStepTimer::started(50, 1));
    }

    fn seed_with_first_roll(mut accept: impl FnMut(u32) -> bool) -> u64 {
        (0..100_000)
            .find(|seed| {
                let mut rng = SimRng::new(*seed);
                accept(rng.next_range_u32_inclusive(0, 99))
            })
            .expect("bounded seed search finds requested roll")
    }

    #[test]
    fn cloak_health_probability_branches_consume_exactly_one_scenario_draw() {
        let facts = |frame| CloakTickFacts {
            current_frame: frame,
            state_zero_head_allows: true,
            can_auto_cloak: true,
            should_uncloak: false,
            health_above_red: false,
            cloaking_speed: 1,
            cloak_delay_frames: 18,
            cloaking_stages: 9,
            invisible: false,
            owned_by_current_house: false,
            is_building: false,
        };

        let seed4 = seed_with_first_roll(|roll| roll < 4);
        let mut actual = SimRng::new(seed4);
        let mut expected = actual.clone();
        assert!(expected.next_range_u32_inclusive(0, 99) < 4);
        let mut cloak = CloakRuntime::new(0);
        let result = cloak.tick(facts(0), &mut actual);
        assert!(result.consumed_scenario_rng && result.transitioned);
        assert_eq!(cloak.state, 1);
        assert_eq!(actual.logical_state(), expected.logical_state());

        let seed4_boundary = seed_with_first_roll(|roll| roll == 4);
        let mut actual = SimRng::new(seed4_boundary);
        let mut cloak = CloakRuntime::new(0);
        let result = cloak.tick(facts(0), &mut actual);
        assert!(result.consumed_scenario_rng && !result.transitioned);
        assert_eq!(cloak.state, 0, "the 4% branch is strict `< 4`");

        let seed10 = seed_with_first_roll(|roll| roll <= 9);
        let mut actual = SimRng::new(seed10);
        let mut expected = actual.clone();
        assert!(expected.next_range_u32_inclusive(0, 99) <= 9);
        let mut cloak = CloakRuntime::new(0);
        cloak.state = 1;
        cloak.depth = 3;
        cloak.step_delta = 1;
        cloak.step_timer = CloakStepTimer::started(0, 1);
        let result = cloak.tick(facts(0), &mut actual);
        assert!(result.consumed_scenario_rng && result.transitioned);
        assert_eq!(cloak.state, 3);
        assert_eq!(actual.logical_state(), expected.logical_state());

        let seed10_boundary = seed_with_first_roll(|roll| roll == 10);
        let mut actual = SimRng::new(seed10_boundary);
        let mut cloak = CloakRuntime::new(0);
        cloak.state = 1;
        cloak.depth = 3;
        cloak.step_delta = 1;
        cloak.step_timer = CloakStepTimer::started(0, 1);
        let result = cloak.tick(facts(0), &mut actual);
        assert!(result.consumed_scenario_rng && !result.transitioned);
        assert_eq!(
            cloak.state, 1,
            "the abort branch is inclusive only through 9"
        );
    }

    #[test]
    fn healthy_autocloak_does_not_advance_scenario_rng() {
        let mut cloak = CloakRuntime::new(0);
        let mut rng = SimRng::new(0xC10A_C001);
        let before = rng.logical_state();
        let result = cloak.tick(
            CloakTickFacts {
                current_frame: 0,
                state_zero_head_allows: true,
                can_auto_cloak: true,
                should_uncloak: false,
                health_above_red: true,
                cloaking_speed: 1,
                cloak_delay_frames: 18,
                cloaking_stages: 9,
                invisible: false,
                owned_by_current_house: false,
                is_building: false,
            },
            &mut rng,
        );
        assert!(result.transitioned && !result.consumed_scenario_rng);
        assert_eq!(rng.logical_state(), before);
    }

    #[test]
    fn cloaking_speed_five_delays_each_progress_step() {
        let mut state = CloakRuntime::new(0);
        let mut rng = SimRng::new(1);
        let facts = |frame| CloakTickFacts {
            current_frame: frame,
            state_zero_head_allows: true,
            can_auto_cloak: true,
            should_uncloak: false,
            health_above_red: true,
            cloaking_speed: 5,
            cloak_delay_frames: 18,
            cloaking_stages: 9,
            invisible: false,
            owned_by_current_house: false,
            is_building: false,
        };
        state.tick(facts(0), &mut rng);
        for frame in 1..5 {
            state.tick(facts(frame), &mut rng);
            assert_eq!(state.depth, 0);
        }
        state.tick(facts(5), &mut rng);
        assert_eq!(state.depth, 1);
    }

    #[test]
    fn decloaked_and_zero_progress_windows_are_opaque_under_a_sensor_grid() {
        let screen = |senses| VisualCharacterQuery::screen(true, true, senses, false, false, false);
        for owned in [true, false] {
            assert_eq!(
                visual_character(0, 0, 1, false, false, owned, true, screen(true)),
                0,
                "a decloaked (state-0) unit is opaque even under a sensor grid (owned={owned})"
            );
        }
        for state in [1, 3] {
            assert_eq!(
                visual_character(state, 0, 1, false, false, false, true, screen(true)),
                0,
                "state {state} at progress 0 is opaque (the CloakingSpeed window)"
            );
        }
        assert_eq!(
            visual_character(2, 0, 1, false, false, false, true, screen(true)),
            3,
            "a fully cloaked sensed unit keeps its 50% ghost"
        );
    }

    #[test]
    fn a_zero_progress_cloaking_speed_window_stays_opaque_until_state_2() {
        let mut cloak = CloakRuntime::new(0);
        let mut rng = SimRng::new(1);
        let screen = |senses| VisualCharacterQuery::screen(true, true, senses, false, false, false);
        let facts = |frame, can_auto| CloakTickFacts {
            current_frame: frame,
            state_zero_head_allows: true,
            can_auto_cloak: can_auto,
            should_uncloak: false,
            health_above_red: true,
            cloaking_speed: 150,
            cloak_delay_frames: 0,
            cloaking_stages: 1,
            invisible: false,
            owned_by_current_house: false,
            is_building: false,
        };
        let body = |c: &CloakRuntime| {
            visual_character(
                c.state(),
                c.depth() as i32,
                1,
                false,
                false,
                false,
                true,
                screen(true),
            )
        };
        cloak.establish_unlimbo_fully_cloaked();
        assert_eq!(cloak.state(), 2);
        assert_eq!(body(&cloak), 3, "a fully cloaked sensed unit is a ghost");
        assert!(cloak.start_uncloaking(0, 150, 1, false).transitioned);
        cloak.tick(facts(1, false), &mut rng);
        assert_eq!(
            cloak.state(),
            0,
            "single-stage uncloak completes in one frame"
        );
        assert_eq!(body(&cloak), 0, "decloaked to fire: opaque");
        cloak.tick(facts(2, true), &mut rng);
        assert_eq!(cloak.state(), 1);
        assert_eq!(cloak.depth(), 0);
        for frame in 3..152 {
            cloak.tick(facts(frame, true), &mut rng);
            assert_eq!(cloak.state(), 1, "frame {frame}: still cloaking");
            assert_eq!(cloak.depth(), 0, "frame {frame}: no step yet");
            assert_eq!(body(&cloak), 0, "frame {frame}: opaque under sensors");
        }
        cloak.tick(facts(152, true), &mut rng);
        assert_eq!(cloak.state(), 2, "cloak completed after 150 frames");
        assert_eq!(body(&cloak), 3, "completed cloak is a sensed ghost again");
    }
}

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::{CommandEnvelope, CommandRecord};
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::vision::FogState;

use super::{FrameChannel, SimSoundEvent, Simulation};

#[derive(Clone, Copy)]
pub struct ClientWorld<'a> {
    session: &'a ScenarioSession,
    interner: &'a StringInterner,
    houses: &'a Houses,
    house_alliances: &'a HouseAlliances,
    fog: &'a FogState,
    resolved_terrain: Option<&'a ResolvedTerrainGrid>,
    entities: &'a EntityStore,
    sound_events: &'a [SimSoundEvent],
    super_weapons: &'a SuperWeapons,
}

impl Simulation {
    pub fn client_world(&self) -> ClientWorld<'_> {
        client_world(
            &self.session,
            &self.interner,
            &self.houses,
            &self.house_alliances,
            &self.fog,
            self.resolved_terrain.as_ref(),
            &self.substrate.entities,
            &self.sound_events,
            &self.super_weapons,
        )
    }
}

pub(crate) fn client_world<'a>(
    session: &'a ScenarioSession,
    interner: &'a StringInterner,
    houses: &'a Houses,
    house_alliances: &'a HouseAlliances,
    fog: &'a FogState,
    resolved_terrain: Option<&'a ResolvedTerrainGrid>,
    entities: &'a EntityStore,
    sound_events: &'a FrameChannel<SimSoundEvent>,
    super_weapons: &'a SuperWeapons,
) -> ClientWorld<'a> {
    ClientWorld {
        session,
        interner,
        houses,
        house_alliances,
        fog,
        resolved_terrain,
        entities,
        sound_events: sound_events.as_slice(),
        super_weapons,
    }
}

impl<'a> ClientWorld<'a> {
    pub fn session(self) -> &'a ScenarioSession {
        self.session
    }

    pub fn interner(self) -> &'a StringInterner {
        self.interner
    }

    pub fn houses(self) -> &'a Houses {
        self.houses
    }

    pub fn house_alliances(self) -> &'a HouseAlliances {
        self.house_alliances
    }

    pub fn fog(self) -> &'a FogState {
        self.fog
    }

    pub fn resolved_terrain(self) -> Option<&'a ResolvedTerrainGrid> {
        self.resolved_terrain
    }

    pub fn entities(self) -> &'a EntityStore {
        self.entities
    }

    pub fn sound_events(self) -> &'a [SimSoundEvent] {
        self.sound_events
    }

    pub fn house_is_human_player(self, owner: InternedId) -> bool {
        super::world_orders::house_is_human_player(self.session, self.houses, owner)
    }

    pub fn local_player_defeated(self) -> bool {
        super::house_defeat::local_player_defeated(self.session, self.houses)
    }

    pub fn control_projection(self) -> super::ControlProjection<'a> {
        super::world_orders::control_projection(self.session, self.houses)
    }

    pub fn encode_plan_commit_record(self, owner: InternedId) -> Option<CommandRecord> {
        super::planning::encode_plan_commit_record(self.session, self.houses, owner)
    }

    pub fn super_weapon_available(self, rules: &RuleSet, owner: InternedId, name: &str) -> bool {
        crate::sim::superweapon::super_weapon_available(
            self.entities,
            self.interner,
            self.session,
            self.houses,
            self.super_weapons,
            rules,
            owner,
            name,
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn super_weapons_for_test(self) -> &'a SuperWeapons {
        self.super_weapons
    }
}

pub trait SoundBoundary {
    fn consume(&mut self, sim: ClientWorld<'_>, rules: &RuleSet, events: &[SimSoundEvent]);
    fn delivered(&self) -> usize;

    fn update_looping_sound(
        &mut self,
        _sim: ClientWorld<'_>,
        _owner: u64,
        _world: crate::sim::anim_class::AnimWorldCoord,
    ) {
    }
}

pub trait TacticalRadarBoundary {
    fn set_available(&mut self, sim: ClientWorld<'_>, rules: &RuleSet, available: bool);
}

pub trait OutcomeWaitBoundary {

    fn apply_prefix_effect(
        &mut self,
        _effect: &crate::sim::trigger_runtime::TriggerEffect,
    ) -> bool {
        false
    }

    fn wait_complete(
        &mut self,
        owner: crate::sim::intern::InternedId,
        kind: crate::sim::house_state::HouseOutcomeKind,
    ) -> bool;
}

pub trait LocalPlanningBoundary {
    fn leave_planning(&mut self, sim: ClientWorld<'_>, rules: &RuleSet) -> Option<CommandEnvelope>;
    fn planning_active(&self) -> bool;
}

#[derive(Debug, thiserror::Error)]
pub enum NetworkCommandError {
    #[error(transparent)]
    Mismatch(#[from] crate::sim::command_queue::ChecksumMismatch),
    #[error(transparent)]
    Interrupted(#[from] super::network_commands::NetworkInterruption),
    #[error("{0}")]
    Unavailable(String),
}

pub trait NetworkCommandBoundary {

    fn exchange_commands(
        &mut self,
        _context: super::network_commands::NetworkQueueContext,
        _queues: &mut super::network_commands::NetworkCommandQueues<'_>,
    ) -> Result<Option<super::network_commands::NetworkQueuePass>, NetworkCommandError> {
        Ok(None)
    }

    fn record_frame_checksum(&mut self, frame: u32, checksum: u32);
    fn compare_frame_info(
        &self,
        record: &crate::sim::command::CommandRecord,
        current_frame: i32,
    ) -> Result<bool, NetworkCommandError>;
}

impl NetworkCommandBoundary for crate::sim::command_queue::FrameChecksumState {
    fn record_frame_checksum(&mut self, frame: u32, checksum: u32) {
        crate::sim::command_queue::FrameChecksumState::record_frame_checksum(self, frame, checksum);
    }

    fn compare_frame_info(
        &self,
        record: &crate::sim::command::CommandRecord,
        current_frame: i32,
    ) -> Result<bool, NetworkCommandError> {
        let info = crate::sim::command_queue::FrameInfo::decode(record).ok_or_else(|| {
            NetworkCommandError::Unavailable("comparison requires FRAMEINFO bytes".to_owned())
        })?;
        crate::sim::command_queue::FrameChecksumState::compare_frame_info(self, info, current_frame)
            .map_err(NetworkCommandError::Mismatch)
    }
}

pub trait FrameClient {
    fn sound(&mut self) -> Option<&mut dyn SoundBoundary> {
        None
    }
    fn tactical_radar(&mut self) -> Option<&mut dyn TacticalRadarBoundary> {
        None
    }
    fn outcome_wait(&mut self) -> Option<&mut dyn OutcomeWaitBoundary> {
        None
    }
    fn local_planning(&mut self) -> Option<&mut dyn LocalPlanningBoundary> {
        None
    }
    fn network_commands(&mut self) -> Option<&mut dyn NetworkCommandBoundary> {
        None
    }

    fn before_logic(&mut self, _sim: &Simulation) {}

    fn command_applied(&mut self, _sim: &Simulation, _command: &CommandRecord, _applied: bool) {}

    fn bounty_text(
        &mut self,
        _sim: ClientWorld<'_>,
        _rules: &RuleSet,
        _text: crate::sim::bounty::BountyText,
    ) {
    }

    fn production_request_cleared(&mut self, _type_id: crate::sim::intern::InternedId) {}
}

#[derive(Default)]
pub struct FrameEffects<'a> {
    sound: Option<&'a mut dyn SoundBoundary>,
    tactical_radar: Option<&'a mut dyn TacticalRadarBoundary>,
    outcome_wait: Option<&'a mut dyn OutcomeWaitBoundary>,
    local_planning: Option<&'a mut dyn LocalPlanningBoundary>,
    selection_voice_suppressed: bool,
    network_commands: Option<&'a mut dyn NetworkCommandBoundary>,
    before_logic: Option<&'a mut dyn FnMut(&Simulation)>,
    command_applied: Option<&'a mut dyn FnMut(&Simulation, &CommandRecord, bool)>,
    bounty_text:
        Option<&'a mut dyn FnMut(ClientWorld<'_>, &RuleSet, crate::sim::bounty::BountyText)>,
    production_factories: &'a [crate::sim::production::ProductionFactoryVisit],
    production_request_cleared: Option<&'a mut dyn FnMut(crate::sim::intern::InternedId)>,
    client: Option<&'a mut dyn FrameClient>,
}

impl<'a> FrameEffects<'a> {
    pub(crate) fn exchange_commands(
        &mut self,
        context: super::network_commands::NetworkQueueContext,
        queues: &mut super::network_commands::NetworkCommandQueues<'_>,
    ) -> Result<Option<super::network_commands::NetworkQueuePass>, NetworkCommandError> {
        self.network().map_or(Ok(None), |boundary| {
            boundary.exchange_commands(context, queues)
        })
    }

    pub const fn empty() -> Self {
        Self {
            sound: None,
            tactical_radar: None,
            outcome_wait: None,
            local_planning: None,
            selection_voice_suppressed: false,
            network_commands: None,
            before_logic: None,
            command_applied: None,
            bounty_text: None,
            production_factories: &[],
            production_request_cleared: None,
            client: None,
        }
    }

    pub fn reborrow(&mut self) -> FrameEffects<'_> {
        FrameEffects {
            sound: self.sound.as_deref_mut().map(|b| b as _),
            tactical_radar: self.tactical_radar.as_deref_mut().map(|b| b as _),
            outcome_wait: self.outcome_wait.as_deref_mut().map(|b| b as _),
            local_planning: self.local_planning.as_deref_mut().map(|b| b as _),
            selection_voice_suppressed: self.selection_voice_suppressed,
            network_commands: self.network_commands.as_deref_mut().map(|b| b as _),
            before_logic: self.before_logic.as_deref_mut().map(|f| f as _),
            command_applied: self.command_applied.as_deref_mut().map(|f| f as _),
            bounty_text: self.bounty_text.as_deref_mut().map(|f| f as _),
            production_factories: self.production_factories,
            production_request_cleared: self
                .production_request_cleared
                .as_deref_mut()
                .map(|f| f as _),
            client: self.client.as_deref_mut().map(|c| c as _),
        }
    }

    pub fn for_sound(sound: &'a mut dyn SoundBoundary) -> Self {
        Self {
            sound: Some(sound),
            ..Self::empty()
        }
    }

    pub fn for_client(client: &'a mut dyn FrameClient) -> Self {
        Self {
            client: Some(client),
            ..Self::empty()
        }
    }

    fn sound(&mut self) -> Option<&mut dyn SoundBoundary> {
        match self.sound.as_deref_mut() {
            Some(sound) => Some(sound),
            None => self.client.as_deref_mut().and_then(FrameClient::sound),
        }
    }

    fn tactical_radar(&mut self) -> Option<&mut dyn TacticalRadarBoundary> {
        match self.tactical_radar.as_deref_mut() {
            Some(radar) => Some(radar),
            None => self
                .client
                .as_deref_mut()
                .and_then(FrameClient::tactical_radar),
        }
    }

    fn outcome_wait(&mut self) -> Option<&mut dyn OutcomeWaitBoundary> {
        match self.outcome_wait.as_deref_mut() {
            Some(wait) => Some(wait),
            None => self
                .client
                .as_deref_mut()
                .and_then(FrameClient::outcome_wait),
        }
    }

    fn local_planning(&mut self) -> Option<&mut dyn LocalPlanningBoundary> {
        match self.local_planning.as_deref_mut() {
            Some(planning) => Some(planning),
            None => self
                .client
                .as_deref_mut()
                .and_then(FrameClient::local_planning),
        }
    }

    fn network(&mut self) -> Option<&mut dyn NetworkCommandBoundary> {
        match self.network_commands.as_deref_mut() {
            Some(network) => Some(network),
            None => self
                .client
                .as_deref_mut()
                .and_then(FrameClient::network_commands),
        }
    }

    pub fn with_tactical_radar(self, boundary: &'a mut dyn TacticalRadarBoundary) -> Self {
        Self {
            tactical_radar: Some(boundary),
            ..self
        }
    }

    pub fn with_bounty_text(
        self,
        boundary: &'a mut dyn FnMut(ClientWorld<'_>, &RuleSet, crate::sim::bounty::BountyText),
    ) -> Self {
        Self {
            bounty_text: Some(boundary),
            ..self
        }
    }

    pub(crate) fn emit_bounty_text(
        &mut self,
        world: ClientWorld<'_>,
        rules: &RuleSet,
        text: crate::sim::bounty::BountyText,
    ) {
        if let Some(boundary) = self.bounty_text.as_deref_mut() {
            boundary(world, rules, text);
        } else if let Some(client) = self.client.as_deref_mut() {
            client.bounty_text(world, rules, text);
        }
    }

    pub(crate) fn set_tactical_radar_available(
        &mut self,
        world: ClientWorld<'_>,
        rules: &RuleSet,
        available: bool,
    ) {
        if let Some(boundary) = self.tactical_radar() {
            boundary.set_available(world, rules, available);
        }
    }

    pub fn with_outcome_wait(self, boundary: &'a mut dyn OutcomeWaitBoundary) -> Self {
        Self {
            outcome_wait: Some(boundary),
            ..self
        }
    }

    pub(crate) fn prefix_effects_consumer(
        &mut self,
    ) -> Option<impl FnMut(&crate::sim::trigger_runtime::TriggerEffect) -> bool + '_> {
        let boundary = self.outcome_wait()?;
        Some(move |effect: &crate::sim::trigger_runtime::TriggerEffect| {
            boundary.apply_prefix_effect(effect)
        })
    }

    pub(crate) fn outcome_wait_complete(
        &mut self,
        owner: crate::sim::intern::InternedId,
        kind: crate::sim::house_state::HouseOutcomeKind,
    ) -> bool {
        self.outcome_wait()
            .is_none_or(|boundary| boundary.wait_complete(owner, kind))
    }

    pub fn with_local_planning(self, boundary: &'a mut dyn LocalPlanningBoundary) -> Self {
        Self {
            local_planning: Some(boundary),
            ..self
        }
    }

    pub fn with_network_commands(self, boundary: &'a mut dyn NetworkCommandBoundary) -> Self {
        Self {
            network_commands: Some(boundary),
            ..self
        }
    }

    pub fn with_before_logic(self, boundary: &'a mut dyn FnMut(&Simulation)) -> Self {
        Self {
            before_logic: Some(boundary),
            ..self
        }
    }

    pub fn with_command_applied(
        self,
        observer: &'a mut dyn FnMut(&Simulation, &CommandRecord, bool),
    ) -> Self {
        Self {
            command_applied: Some(observer),
            ..self
        }
    }

    pub(crate) fn command_applied(
        &mut self,
        sim: &Simulation,
        command: &CommandRecord,
        applied: bool,
    ) {
        if let Some(observer) = self.command_applied.as_deref_mut() {
            observer(sim, command, applied);
        } else if let Some(client) = self.client.as_deref_mut() {
            client.command_applied(sim, command, applied);
        }
    }

    pub fn with_production_strip(
        self,
        visits: &'a [crate::sim::production::ProductionFactoryVisit],
    ) -> Self {
        Self {
            production_factories: visits,
            ..self
        }
    }

    pub fn with_production_request_cleared(
        self,
        clear_request: &'a mut dyn FnMut(crate::sim::intern::InternedId),
    ) -> Self {
        Self {
            production_request_cleared: Some(clear_request),
            ..self
        }
    }

    pub(crate) fn production_factories(
        &self,
    ) -> &'a [crate::sim::production::ProductionFactoryVisit] {
        self.production_factories
    }

    pub(crate) fn clear_production_request(&mut self, type_id: crate::sim::intern::InternedId) {
        if let Some(clear) = self.production_request_cleared.as_deref_mut() {
            clear(type_id);
        } else if let Some(client) = self.client.as_deref_mut() {
            client.production_request_cleared(type_id);
        }
    }

    pub(crate) fn record_frame_checksum(&mut self, frame: u32, checksum: u32) {
        if let Some(boundary) = self.network() {
            boundary.record_frame_checksum(frame, checksum);
        }
    }

    pub(crate) fn compare_frame_info(
        &mut self,
        record: &crate::sim::command::CommandRecord,
        current_frame: i32,
    ) -> Result<bool, NetworkCommandError> {
        self.network()
            .ok_or_else(|| {
                NetworkCommandError::Unavailable(
                    "FRAMEINFO requires the network session checksum owner".to_owned(),
                )
            })?
            .compare_frame_info(record, current_frame)
    }

    pub(crate) fn before_logic(&mut self, sim: &Simulation) {
        if let Some(boundary) = self.before_logic.as_deref_mut() {
            boundary(sim);
        } else if let Some(client) = self.client.as_deref_mut() {
            client.before_logic(sim);
        }
    }

    pub(crate) fn leave_local_planning(
        &mut self,
        world: ClientWorld<'_>,
        rules: &RuleSet,
    ) -> Option<CommandEnvelope> {
        self.local_planning()
            .and_then(|boundary| boundary.leave_planning(world, rules))
    }

    pub(crate) fn local_planning_active(&mut self) -> bool {
        self.local_planning()
            .is_some_and(|boundary| boundary.planning_active())
    }

    pub(crate) fn without_selection_voice(&mut self) -> FrameEffects<'_> {
        FrameEffects {
            selection_voice_suppressed: true,
            ..self.reborrow()
        }
    }

    pub(super) fn selection_voice_enabled(&self) -> bool {
        !self.selection_voice_suppressed
    }

    pub(crate) fn flush_sound<'w>(
        &mut self,
        world: impl FnOnce() -> ClientWorld<'w>,
        rules: &RuleSet,
    ) {
        if let Some(sound) = self.sound() {
            Self::deliver_sound(sound, world(), rules);
        }
    }

    fn deliver_sound(sound: &mut dyn SoundBoundary, world: ClientWorld<'_>, rules: &RuleSet) {
        let events = world.sound_events();
        sound.consume(world, rules, events);
        assert_eq!(sound.delivered(), events.len());
    }

    pub(crate) fn update_looping_sound<'w>(
        &mut self,
        world: impl FnOnce() -> ClientWorld<'w>,
        rules: &RuleSet,
        owner: u64,
        at: crate::sim::anim_class::AnimWorldCoord,
    ) {
        if let Some(sound) = self.sound() {
            let world = world();
            Self::deliver_sound(&mut *sound, world, rules);
            sound.update_looping_sound(world, owner, at);
        }
    }

    pub(crate) fn delivered_sound_events(&mut self) -> usize {
        self.sound().map_or(0, |sound| sound.delivered())
    }
}

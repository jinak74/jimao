use crate::map::entities::EntityCategory;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::InternedId;
use crate::sim::world::Simulation;

use super::UninitContext;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::world::DiscoveryFollowUps;
use crate::sim::world::FrameContinuation;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::master_frame::pending_network_wait;
use crate::sim::world::shroud_refresh::network_player_maps;
use crate::sim::world::shroud_refresh::offline_player_map;
use crate::sim::world::{DiscoveryFollowUp, FrameEffects};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DiscoveryOutcome {

    Known,

    Finished,

    Left(DiscoveryFollowUp),
}

impl Simulation {

    pub(crate) fn discover_building_owner_after_unlimbo(
        &mut self,
        id: u64,
        context: UninitContext<'_>,
    ) {
        let Some(owner) = self
            .substrate
            .entities
            .get(id)
            .filter(|entity| entity.category() == EntityCategory::Structure)
            .map(|entity| entity.owner())
        else {
            return;
        };
        if self
            .houses
            .get(&owner)
            .is_some_and(|house| !house.is_controlled_by_human(self.session.rule_policy()))
        {
            self.discover_techno(id, owner, context);
        }
    }
}

fn network_discovery_view_bit(
    session: &ScenarioSession,
    houses: &Houses,
    viewer: InternedId,
) -> Option<u32> {
    if !session.execution_topology().is_lockstep()
        || !houses.get(&viewer).is_some_and(|house| house.is_human())
    {
        return None;
    }
    let ordinal = houses
        .in_order()
        .filter(|house| house.is_human())
        .position(|house| house.name() == viewer)?;
    Some(
        1_u32
            .checked_shl(ordinal as u32)
            .expect("admitted network human count fits the30-player discovery mask"),
    )
}

impl Simulation {

    pub fn install_watcher(&mut self) {
        install_watcher(&mut self.session)
    }
}

pub fn install_watcher(session: &mut ScenarioSession) {
    session.install_watcher();
}

impl Simulation {

    pub fn follow_house(&mut self, owner: InternedId) -> bool {
        follow_house(
            &mut self.substrate.entities,
            &mut self.session,
            &mut self.houses,
            &self.frame_continuation,
            owner,
        )
    }
}

pub fn follow_house(
    entities: &mut EntityStore,
    session: &mut ScenarioSession,
    houses: &mut Houses,
    frame_continuation_slot: &Option<FrameContinuation>,
    owner: InternedId,
) -> bool {
    let Some(view) = network_discovery_view_bit(&*session, &*houses, owner) else {
        return false;
    };
    let current = session.current_house();
    if !watcher_view_may_change(&*session, frame_continuation_slot)
        || (current == Some(owner) && !session.watcher_observes())
    {
        return false;
    }
    session.show_observer_sidebar(false);
    if current == Some(owner) {
        return true;
    }
    for (house, controlled) in [(current, false), (Some(owner), true)] {
        if let Some(house) = house.and_then(|house| houses.get_mut(&house)) {
            house.assign_player_control(controlled);
        }
    }
    session.install_current_house(Some(owner));
    for entity in entities.values_mut() {
        let owned = entity.owner() == owner;
        entity.seldom.discovery.follow_view(owned, view);
    }
    true
}

impl Simulation {

    pub fn observe(&mut self) -> bool {
        observe(&mut self.session, &self.frame_continuation)
    }
}

pub fn observe(
    session: &mut ScenarioSession,
    frame_continuation_slot: &Option<FrameContinuation>,
) -> bool {
    if !watcher_view_may_change(&*session, frame_continuation_slot) || session.watcher_observes() {
        return false;
    }
    session.show_observer_sidebar(true);
    true
}

fn watcher_view_may_change(
    session: &ScenarioSession,
    frame_continuation_slot: &Option<FrameContinuation>,
) -> bool {
    session.watcher()
        && session.outcome_request().is_none()
        && (frame_continuation_slot.as_ref().is_none()
            || pending_network_wait(frame_continuation_slot))
}

pub(crate) fn shared_owned_by_current_house(
    session: &ScenarioSession,
    entity: &GameEntity,
) -> bool {
    !session.execution_topology().is_lockstep() && entity.seldom.discovery.owned_by_current_house()
}

pub(crate) fn techno_discovered_by_viewer(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    id: u64,
    viewer: InternedId,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    if session.execution_topology().is_lockstep() {
        network_discovery_view_bit(session, houses, viewer)
            .map_or(entity.seldom.discovery.network_other_discovery, |bit| {
                entity.seldom.discovery.network_human_discovery & bit != 0
            })
    } else if session.current_house() == Some(viewer) {
        entity.seldom.discovery.discovered_by_current_house
    } else {
        entity.seldom.discovery.discovered_by_other_house
    }
}

pub(crate) fn update_techno_discovery_from_shroud(
    entities: &mut EntityStore,
    session: &ScenarioSession,
    fog: &FogState,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) {
    if !session.uses_local_player_shroud() {
        return;
    }
    let (Some(player), Some(terrain)) = (session.current_house(), resolved_terrain) else {
        return;
    };
    let Some(entity) = entities.get(id) else {
        return;
    };
    if entity.seldom.discovery.discovered_by_current_house {
        return;
    }
    let coords = crate::sim::movement::ground_pose::object_get_coords(entity, Some(terrain));
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    if !crate::sim::vision::point_is_shrouded(fog, &cells, player, coords) {
        entities
            .get_mut(id)
            .expect("queried Techno remains stored")
            .seldom
            .discovery
            .discovered_by_current_house = true;
    }
}

pub(super) fn record_techno_discovery(
    object_placement_scope_depth: u32,
    entities: &mut EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &mut Houses,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    stable_id: u64,
    viewer: InternedId,
    rules: &RuleSet,
    admitted_network_views: u32,
) -> DiscoveryOutcome {
    let Some(entity) = entities.get(stable_id) else {
        return DiscoveryOutcome::Known;
    };

    let actual_current = Some(viewer) == session.current_house();
    let network = session.execution_topology().is_lockstep();
    let network_view = network_discovery_view_bit(session, &*houses, viewer);
    let current = if network {
        network_view.is_some()
    } else {
        actual_current
    };
    let history = entity.seldom.discovery;
    let actual_view = session
        .current_house()
        .and_then(|view| network_discovery_view_bit(session, &*houses, view));
    let seen = if admitted_network_views != 0 {
        history.network_human_discovery & admitted_network_views == admitted_network_views
    } else if network {
        network_view.map_or(history.network_other_discovery, |bit| {
            history.network_human_discovery & bit != 0
        })
    } else if current {
        history.discovered_by_current_house
    } else {
        history.discovered_by_other_house
    };
    if seen {
        return DiscoveryOutcome::Known;
    }
    let Some(house) = houses.get(&viewer) else {
        return DiscoveryOutcome::Known;
    };
    let controlled = house.is_controlled_by_human(session.rule_policy());
    let owner = entity.owner();

    let owned = if network {
        owner == viewer
    } else {
        history.owned_by_current_house
    };
    let entity = entities.get_mut(stable_id).expect("discovered Techno");
    if admitted_network_views != 0 {

        entity.seldom.discovery.network_human_discovery |= admitted_network_views;
        if actual_view.is_some_and(|bit| admitted_network_views & bit != 0) {
            entity.seldom.discovery.discovered_by_current_house = true;
        }
        if admitted_network_views & !actual_view.unwrap_or(0) != 0 {
            entity.seldom.discovery.discovered_by_other_house = true;
        }
    } else if network {
        if let Some(bit) = network_view {
            entity.seldom.discovery.network_human_discovery |= bit;
        } else {
            entity.seldom.discovery.network_other_discovery = true;
        }
    }
    if !actual_current {

        entity.seldom.discovery.discovered_by_other_house = true;
    }
    if actual_current {
        entity.seldom.discovery.discovered_by_current_house = true;
    }
    if !controlled
        && entity.mission.effective().known()
            == Some(crate::rules::mission_data::MissionType::Ambush)
    {
        crate::sim::mission::authority::queue_entity_mission_deferred(
            entity,
            crate::sim::mission::MissionId::from_known(
                crate::rules::mission_data::MissionType::Hunt,
            ),
        );
    }
    let scenario_initialization = object_placement_scope_active(object_placement_scope_depth);
    if current {

        Simulation::invalidate_house_power(&*houses, &mut *power_states, owner, true);

        if !owned && !scenario_initialization && triggers.object_event_listened(stable_id, 4) {
            return DiscoveryOutcome::Left(DiscoveryFollowUp::TagEvent {
                id: stable_id,
                viewer,
            });
        }
    }
    finish_techno_discovery_body(
        &*entities,
        interner,
        houses,
        stable_id,
        current && !owned,
        rules,
    );
    DiscoveryOutcome::Finished
}

fn finish_techno_discovery_body(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &mut Houses,
    id: u64,
    notify_owner: bool,
    rules: &RuleSet,
) {

    if rules.ares()
        && let Some(owner) = entities.get(id).and_then(|entity| {
            (entity.category() != EntityCategory::Structure
                && rules.is_ares_prerequisite_alternate(
                    entity.category().into(),
                    interner.resolve(entity.type_ref()),
                ))
            .then_some(entity.owner())
        })
    {
        houses.request_house_tech_tree_recheck(owner);
    }

    if notify_owner
        && let Some(owner) = entities.get(id).map(|entity| entity.owner())
        && let Some(house) = houses.get_mut(&owner)
    {

        house.notify_discovered_by_current_house();
    }
}

fn building_discovery_tail(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &mut Houses,
    id: u64,
    viewer: InternedId,
    scenario_initialization: bool,
    rules: &RuleSet,
) -> Option<DiscoveryFollowUp> {
    let entity = entities
        .get(id)
        .filter(|entity| entity.category() == EntityCategory::Structure)?;
    let owner = entity.owner();
    let no_radio = entity.seldom.radio_contacts.is_empty();

    if !scenario_initialization {
        let type_id = interner.resolve(entity.type_ref());
        let type_index = rules
            .building_type_index(type_id)
            .expect("a discovered building belongs to its Type registry");
        if let Some(house) = houses.get_mut(&owner) {
            house.record_built_type(
                crate::rules::object_type::ObjectCategory::Building,
                type_index,
            );
        }
    }
    let construction = Some(crate::rules::mission_data::MissionType::Construction);

    let effective_construction = entity.mission.effective().known() == construction;
    let queued_construction = entity.mission.queued().known() == construction;
    let controlled = houses
        .get(&owner)
        .is_some_and(|house| house.is_controlled_by_human(session.rule_policy()));

    let grand_admitted = if controlled {
        !effective_construction && !queued_construction
    } else {
        viewer == owner && !effective_construction
    };

    houses.request_house_tech_tree_recheck(owner);

    (no_radio && grand_admitted).then_some(DiscoveryFollowUp::GrandOpening {
        id,
        scenario_initialization,
    })
}

fn discover_techno_with_tail(
    object_placement_scope_depth: u32,
    entities: &mut EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &mut Houses,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    viewer: InternedId,
    rules: &RuleSet,
    admitted_network_views: u32,
) -> DiscoveryOutcome {
    match record_techno_discovery(
        object_placement_scope_depth,
        entities,
        interner,
        session,
        houses,
        power_states,
        triggers,
        id,
        viewer,
        rules,
        admitted_network_views,
    ) {
        DiscoveryOutcome::Finished => {
            let scenario_initialization =
                object_placement_scope_active(object_placement_scope_depth);
            building_discovery_tail(
                &*entities,
                interner,
                session,
                houses,
                id,
                viewer,
                scenario_initialization,
                rules,
            )
            .map_or(DiscoveryOutcome::Finished, DiscoveryOutcome::Left)
        }
        outcome => outcome,
    }
}

impl Simulation {

    pub(crate) fn apply_discovery_follow_up(
        &mut self,
        follow_up: DiscoveryFollowUp,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        match follow_up {
            DiscoveryFollowUp::TagEvent { id, viewer } => {
                self.dispatch_object_tag_event(
                    id,
                    4,
                    Some(id),
                    None,
                    UninitContext::new(rules).with_effects(effects),
                );
                finish_techno_discovery_body(
                    &self.substrate.entities,
                    &self.interner,
                    &mut self.houses,
                    id,
                    true,
                    rules,
                );
                if let Some(follow_up) = building_discovery_tail(
                    &self.substrate.entities,
                    &self.interner,
                    &self.session,
                    &mut self.houses,
                    id,
                    viewer,

                    false,
                    rules,
                ) {
                    self.apply_discovery_follow_up(follow_up, rules, effects);
                }
            }
            DiscoveryFollowUp::GrandOpening {
                id,
                scenario_initialization,
            } => self.grand_opening(
                id,
                false,
                scenario_initialization,
                rules,
                Some(rules.overlay_registry()),
                effects,
            ),
        }
    }

    pub(crate) fn discover_techno(
        &mut self,
        id: u64,
        viewer: InternedId,
        context: UninitContext<'_>,
    ) -> bool {
        self.discover_techno_in_views(id, viewer, context, 0)
    }

    fn discover_techno_in_views(
        &mut self,
        id: u64,
        viewer: InternedId,
        mut context: UninitContext<'_>,
        admitted_network_views: u32,
    ) -> bool {
        match discover_techno_with_tail(
            self.object_placement_scope_depth(),
            &mut self.substrate.entities,
            &self.interner,
            &self.session,
            &mut self.houses,
            &mut self.power_states,
            &self.trigger_runtime,
            id,
            viewer,
            context.rules(),
            admitted_network_views,
        ) {
            DiscoveryOutcome::Known => false,
            DiscoveryOutcome::Finished => true,
            DiscoveryOutcome::Left(follow_up) => {
                self.apply_discovery_follow_up(follow_up, context.rules(), context.effects());
                true
            }
        }
    }
}

pub(crate) fn leave_techno_discovery(
    object_placement_scope_depth: u32,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &mut Houses,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    viewer: InternedId,
    rules: &RuleSet,
    admitted_network_views: u32,
) -> bool {
    match discover_techno_with_tail(
        object_placement_scope_depth,
        entities,
        interner,
        session,
        houses,
        power_states,
        triggers,
        id,
        viewer,
        rules,
        admitted_network_views,
    ) {
        DiscoveryOutcome::Known => false,
        DiscoveryOutcome::Finished => true,
        DiscoveryOutcome::Left(follow_up) => {
            discovery_follow_ups.push(follow_up);
            true
        }
    }
}

impl Simulation {

    pub(crate) fn discover_by_player(
        &mut self,
        id: u64,
        cell_put: Option<(u16, u16)>,
        context: UninitContext<'_>,
    ) {
        let Some((viewer, views)) = player_discovery_viewer(
            &self.substrate.entities,
            &self.session,
            &self.fog,
            &self.houses,
            self.resolved_terrain.as_ref(),
            id,
            cell_put,
            context.terrain(),
        ) else {
            return;
        };
        self.discover_techno_in_views(id, viewer, context, views);
    }
}

pub(crate) fn leave_player_discovery(
    object_placement_scope_depth: u32,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    cell: (u16, u16),
    rules: &RuleSet,
) {
    let Some((viewer, views)) = player_discovery_viewer(
        &*entities,
        session,
        fog,
        &*houses,
        terrain,
        id,
        Some(cell),
        None,
    ) else {
        return;
    };
    leave_techno_discovery(
        object_placement_scope_depth,
        &mut *entities,
        &mut *discovery_follow_ups,
        interner,
        session,
        &mut *houses,
        &mut *power_states,
        triggers,
        id,
        viewer,
        rules,
        views,
    );
}

fn player_discovery_viewer(
    entities: &EntityStore,
    session: &ScenarioSession,
    fog: &FogState,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    cell_put: Option<(u16, u16)>,
    terrain: Option<&ResolvedTerrainGrid>,
) -> Option<(InternedId, u32)> {
    if session.execution_topology().is_lockstep() {
        let owner = entities.get(id)?.owner();

        let fresh: Vec<_> = network_player_maps(houses)
            .filter(|&viewer| !techno_discovered_by_viewer(entities, session, houses, id, viewer))
            .collect();
        let viewer = fresh
            .iter()
            .copied()
            .find(|&viewer| viewer != owner)
            .or_else(|| fresh.first().copied())?;
        let mask = fresh.into_iter().fold(0, |mask, viewer| {
            mask | network_discovery_view_bit(session, houses, viewer).expect("represented human")
        });

        return Some((viewer, mask));
    }

    let viewer = offline_player_map(session)?;
    if let Some(cell) = cell_put
        && session.uses_local_player_shroud()
    {
        let terrain = terrain.or(resolved_terrain)?;
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        if crate::sim::vision::cell_is_shrouded(fog, &cells, viewer, cell) {
            return None;
        }
    }
    Some((viewer, 0))
}

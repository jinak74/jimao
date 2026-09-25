use super::Simulation;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::command::{
    CELL_TARGET_KIND, Command, CommandEnvelope, CommandRecord, MEGAMISSION_ACTION_OFFSET,
    MEGAMISSION_AUXILIARY_VALUE_OFFSET, MEGAMISSION_DESTINATION_VALUE_OFFSET, MEGAMISSION_OPCODE,
    MEGAMISSION_PLANNING_OFFSET, MEGAMISSION_SECONDARY_KIND_OFFSET,
    MEGAMISSION_SECONDARY_VALUE_OFFSET, MEGAMISSION_SOURCE_KIND_OFFSET,
    MEGAMISSION_SOURCE_VALUE_OFFSET, MegaMissionOrder, MegaMissionRecord, MegaMissionTarget,
    NULL_TARGET_KIND,
};
use crate::sim::command_queue::DoList;
use crate::sim::command_queue::LocalCommandStage;
use crate::sim::command_queue::NETWORK_COMMAND_CAPACITY;
use crate::sim::command_queue::NETWORK_SOURCE_COMMAND_CAPACITY;
use crate::sim::command_queue::NativeCommandOccupancy;
use crate::sim::components::DriveCoord;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::mega_mission::techno_can_attack_move;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::FrameChannel;
use crate::sim::world::command_schedule::admit_queued_command;
use crate::sim::world::sim_state_access::effective_shared_cell_dummy;
use crate::sim::world::world_commands::command_sender;
use crate::sim::world::world_commands::command_sender_owner;
use crate::sim::world::world_commands::encode_megamission_record;
use crate::sim::world::world_commands::local_grant_source;
use crate::sim::world::world_commands::planning_command_actor_allowed;
use crate::sim::world::world_commands::resolve_command_grant_source;
use crate::sim::world::world_commands::resolve_event_token;
use crate::sim::world::world_commands::techno_select;
use crate::sim::world::world_commands::techno_select_admits;
use crate::sim::world::world_orders::control_projection;
use crate::sim::world::world_orders::house_is_human_player;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::hash::{Hash, Hasher};

#[derive(Debug, Clone, Default, Serialize)]
pub(super) struct PlanningState {
    next_node: u64,
    nodes: BTreeMap<u64, PlanningNode>,

    #[serde(skip)]
    locations: BTreeMap<((u16, u16), i32), Vec<u64>>,
    #[serde(skip)]
    dynamic_nodes: BTreeSet<u64>,
    paths: BTreeMap<u64, PlanningPath>,

    token_order: Vec<u64>,
    #[serde(skip)]
    registered_tokens: BTreeSet<u64>,

    house_charges: [i32; 32],

    #[serde(skip)]
    select_expanding: bool,

    pending_publication: Vec<CommandRecord>,
}

impl<'de> Deserialize<'de> for PlanningState {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct StoredPlanningState {
            next_node: u64,
            nodes: BTreeMap<u64, PlanningNode>,
            paths: BTreeMap<u64, PlanningPath>,
            token_order: Vec<u64>,
            house_charges: [i32; 32],
            pending_publication: Vec<CommandRecord>,
        }
        let stored = StoredPlanningState::deserialize(deserializer)?;
        if crate::util::save_codec::layout::describing() {
            return Ok(Self::default());
        }
        let mut state = Self {
            next_node: stored.next_node,
            nodes: stored.nodes,
            locations: BTreeMap::new(),
            dynamic_nodes: BTreeSet::new(),
            paths: stored.paths,
            token_order: stored.token_order,
            registered_tokens: BTreeSet::new(),
            house_charges: stored.house_charges,
            select_expanding: false,
            pending_publication: stored.pending_publication,
        };
        state.restore_index().map_err(serde::de::Error::custom)?;
        Ok(state)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PlanningNode {
    id: u64,
    frame: i32,

    orders: BTreeMap<u64, VecDeque<PlanningOrder>>,
    member_order: Vec<u64>,
    #[serde(skip)]
    live_members: BTreeMap<usize, u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PlanningOrder {

    position: usize,
    record: CommandRecord,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PlanningPath {
    nodes: Vec<u64>,
    pending: i32,
    loop_start: Option<usize>,
    loop_changed: bool,
    executing: bool,
    current: Option<CommandRecord>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlanningAppend {
    Refused,

    Joined,
    Added,
}

#[derive(Clone, Copy)]
enum PlanningAuthority {
    Stock,
    Source((i8, InternedId)),
}

impl PlanningAuthority {
    fn permits(
        self,
        entities: &EntityStore,
        interner: &StringInterner,
        session: &ScenarioSession,
        houses: &Houses,
        actor: u64,
    ) -> bool {
        match self {
            Self::Stock => true,
            Self::Source(source) => {
                planning_command_actor_allowed(entities, interner, session, houses, source, actor)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanningSelectionCheck {
    Admit,

    Refuse,

    Heterogeneous,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanningPressRefusal {
    InvalidNode,
    NoAircraft,
    NoBuildings,
    NoUnknowns,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanningAppendMessage {
    PostTerminatingCommand,
    PostContinualCommand,
    PostLoop,
    NodeMaximum,
}

#[derive(Debug, Clone)]
pub struct PlanningPathView {
    pub actor_id: u64,
    pub cells: Vec<(u16, u16)>,
    pub loop_start: Option<usize>,
    pub editing: bool,
}

#[derive(Debug, Clone)]
pub struct PlanningDrawGraph {
    pub nodes: Vec<PlanningDrawNode>,
    pub actors: Vec<PlanningDrawActor>,
    pub highlighted_node: Option<u64>,
    pub hovered_coord: Option<DriveCoord>,
    pub highlighted_coord: Option<DriveCoord>,
    pub highlighted_members: Vec<u64>,
}

#[derive(Debug, Clone)]
pub struct PlanningDrawNode {

    pub id: u64,
    pub coord: DriveCoord,
    pub members: Vec<u64>,
    pub incoming: Vec<PlanningDrawSegment>,
    pub loop_segment: Option<PlanningDrawSegment>,
    pub marker_owner: InternedId,
    pub marker_bright: bool,
    pub badge: Option<PlanningBadgeKind>,
}

#[derive(Debug, Clone)]
pub struct PlanningDrawSegment {
    pub source: DriveCoord,
    pub target: DriveCoord,
    pub owner: InternedId,
    pub bright: bool,
}

#[derive(Debug, Clone)]
pub struct PlanningDrawActor {
    pub actor_id: u64,
    pub owner: InternedId,
    pub connection: Option<PlanningDrawSegment>,
    pub badge: Option<PlanningBadgeKind>,
    pub current_leg: Option<PlanningDrawSegment>,
    pub current_badge: Option<PlanningBadgeKind>,
    pub mega_leg: Option<PlanningDrawSegment>,
    pub mega_badge: Option<PlanningBadgeKind>,
    pub marker_only: Option<DriveCoord>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanningBadgeKind {
    AreaGuard,
    AttackMove,
}

impl PlanningPath {

    fn remove_occurrence(&mut self, index: usize) -> u64 {
        if self.nodes.len() == 1 {
            self.pending = -1;
        } else if self.pending > 0 && (index as i32) < self.pending {
            self.pending -= 1;
        }
        if let Some(start) = self.loop_start {
            if index < start {
                self.loop_start = Some(start - 1);
            } else if self.nodes.len() - start - 1 < 3 {
                self.loop_start = None;
            }
        }
        self.nodes.remove(index)
    }

    fn node_at(&self, index: i32) -> Option<u64> {
        let index = usize::try_from(index).ok()?;
        if index < self.nodes.len() {
            return self.nodes.get(index).copied();
        }
        let start = self.loop_start?;
        let length = self.nodes.len().checked_sub(start)?;
        if length == 0 {
            return None;
        }
        self.nodes.get(start + (index - start) % length).copied()
    }

    fn commit(&mut self) {
        self.pending = -1;
        self.loop_changed = false;
    }

    fn consume(&mut self) -> Option<u64> {
        let node = self.node_at(0)?;
        self.nodes.remove(0);
        match self.loop_start {
            Some(0) => self.nodes.push(node),
            Some(start) => self.loop_start = Some(start - 1),
            None => {}
        }
        self.pending = self.pending.saturating_sub(1).max(-1);
        Some(node)
    }
}

impl PlanningState {

    fn restore_index(&mut self) -> Result<(), &'static str> {
        for record in &self.pending_publication {
            if !planning_dispatch_record(record)
                || MegaMissionRecord::decode_planned(record).is_none()
            {
                return Err("invalid pending planning order");
            }
        }
        self.registered_tokens = self.token_order.iter().copied().collect();
        if self.registered_tokens.len() != self.token_order.len()
            || self
                .paths
                .keys()
                .any(|actor| !self.registered_tokens.contains(actor))
        {
            return Err("invalid planning token registration");
        }
        let mut memberships = BTreeMap::<(u64, u64), usize>::new();
        for (&actor, path) in &self.paths {
            if path.pending < -1
                || usize::try_from(path.pending).is_ok_and(|pending| pending > path.nodes.len())
                || path
                    .loop_start
                    .is_some_and(|start| start >= path.nodes.len())
            {
                return Err("invalid planning path cursor");
            }
            if let Some(record) = &path.current
                && !valid_planning_record(record, actor, 2)
            {
                return Err("invalid planning current order");
            }
            for &id in &path.nodes {
                let node = self.nodes.get(&id).ok_or("missing planning node")?;
                if !node.orders.contains_key(&actor) {
                    return Err("invalid planning node membership");
                }
                *memberships.entry((id, actor)).or_default() += 1;
            }
        }
        for (&id, node) in &mut self.nodes {
            if node.id != id || id >= self.next_node || node.orders.is_empty() {
                return Err("invalid planning node identity");
            }
            node.live_members.clear();
            for (&actor, orders) in &node.orders {
                if orders.is_empty() || memberships.get(&(id, actor)) != Some(&orders.len()) {
                    return Err("orphan planning member");
                }
                let mut previous = None;
                for order in orders {
                    if node.member_order.get(order.position) != Some(&actor)
                        || previous.is_some_and(|position| position >= order.position)
                        || node.live_members.insert(order.position, actor).is_some()
                    {
                        return Err("invalid planning member occurrence");
                    }
                    previous = Some(order.position);
                    if !valid_planning_record(&order.record, actor, 1) {
                        return Err("invalid planning node order");
                    }
                }
            }
        }
        for id in self.nodes.keys().copied().collect::<Vec<_>>() {
            self.index_node(id);
        }
        Ok(())
    }

    pub(super) fn hash_state(&self, hasher: &mut impl Hasher) {

        if self.next_node == 0
            && self.nodes.is_empty()
            && self.paths.is_empty()
            && self.token_order.is_empty()
            && self.house_charges.iter().all(|charge| *charge == 0)
            && self.pending_publication.is_empty()
        {
            return;
        }
        b"planning-v1".hash(hasher);
        if !self.pending_publication.is_empty() {
            b"pending-publication".hash(hasher);
            self.pending_publication.len().hash(hasher);
            for record in &self.pending_publication {
                record.as_bytes().hash(hasher);
            }
        }
        self.next_node.hash(hasher);
        self.nodes.len().hash(hasher);
        for node in self.nodes.values() {
            (node.id, node.frame).hash(hasher);
            node.orders.len().hash(hasher);
            node.member_order.hash(hasher);
            for (actor, orders) in &node.orders {
                actor.hash(hasher);
                orders.len().hash(hasher);
                for order in orders {
                    order.position.hash(hasher);
                    order.record.as_bytes().hash(hasher);
                }
            }
        }
        self.paths.len().hash(hasher);
        self.token_order.hash(hasher);
        self.house_charges.hash(hasher);
        for (actor, path) in &self.paths {
            actor.hash(hasher);
            (
                &path.nodes,
                path.pending,
                path.loop_start,
                path.loop_changed,
                path.executing,
            )
                .hash(hasher);
            path.current
                .as_ref()
                .map(CommandRecord::as_bytes)
                .hash(hasher);
        }
    }

    fn remove_member(&mut self, node_id: u64, actor: u64) {
        self.unindex_node(node_id);
        let Some(node) = self.nodes.get_mut(&node_id) else {
            return;
        };
        if let Some(orders) = node.orders.get_mut(&actor) {
            if let Some(order) = orders.pop_front() {
                node.live_members.remove(&order.position);
            }
            if orders.is_empty() {
                node.orders.remove(&actor);
            }
        }
        if node.orders.is_empty() {
            self.remove_node(node_id);
        } else {
            self.index_node(node_id);
        }
    }

    fn register_token(&mut self, actor: u64) {
        if self.registered_tokens.insert(actor) {
            self.token_order.push(actor);
        }
    }

    fn remove_node(&mut self, node_id: u64) {
        self.unindex_node(node_id);
        self.nodes.remove(&node_id);
    }

    fn index_node(&mut self, id: u64) {
        let node = &self.nodes[&id];
        match node.target() {
            Some(MegaMissionTarget::Cell { x, y }) => {
                self.locations
                    .entry(((x as u16, y as u16), node.frame))
                    .or_default()
                    .push(id);
            }
            Some(MegaMissionTarget::Object { .. }) => {
                self.dynamic_nodes.insert(id);
            }
            _ => {}
        }
    }

    fn unindex_node(&mut self, id: u64) {
        let Some(node) = self.nodes.get(&id) else {
            return;
        };
        if let Some(MegaMissionTarget::Cell { x, y }) = node.target() {
            let key = ((x as u16, y as u16), node.frame);
            if let Some(ids) = self.locations.get_mut(&key) {
                ids.retain(|node_id| *node_id != id);
                if ids.is_empty() {
                    self.locations.remove(&key);
                }
            }
        }
        self.dynamic_nodes.remove(&id);
    }
}

impl PlanningNode {
    fn target(&self) -> Option<MegaMissionTarget> {
        self.live_members
            .values()
            .next()
            .and_then(|actor| self.orders.get(actor))
            .and_then(|orders| orders.front())
            .map(|order| &order.record)
            .and_then(planning_record_target)
    }

    fn insert_order(&mut self, actor: u64, record: CommandRecord) {
        let position = self.member_order.len();
        self.member_order.push(actor);
        self.live_members.insert(position, actor);
        self.orders
            .entry(actor)
            .or_default()
            .push_back(PlanningOrder { position, record });
    }

    fn order(&self, actor: u64) -> Option<&CommandRecord> {
        self.orders.get(&actor)?.front().map(|order| &order.record)
    }
}

pub(crate) fn planning_has_remaining_nodes(
    planning: &crate::sim::world::planning::PlanningState,
    actor: u64,
) -> bool {
    planning
        .paths
        .get(&actor)
        .is_some_and(|path| !path.nodes.is_empty())
}

impl Simulation {

    pub(crate) fn reset_planning_after_player_load(&mut self) {
        reset_planning_after_player_load(&mut self.planning)
    }
}

pub(crate) fn reset_planning_after_player_load(
    planning: &mut crate::sim::world::planning::PlanningState,
) {
    *planning = PlanningState::default();
}

impl Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub fn reset_planning_after_player_load_for_test(&mut self) {
        reset_planning_after_player_load_for_test(&mut self.planning)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn reset_planning_after_player_load_for_test(
    planning: &mut crate::sim::world::planning::PlanningState,
) {
    reset_planning_after_player_load(planning);
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn start_empty_planning_path_for_test(
    planning: &mut crate::sim::world::planning::PlanningState,
    actor: u64,
) {
    planning.paths.insert(
        actor,
        PlanningPath {
            nodes: Vec::new(),
            pending: -1,
            loop_start: None,
            loop_changed: false,
            executing: true,
            current: None,
        },
    );
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn has_planning_path_for_test(
    planning: &crate::sim::world::planning::PlanningState,
    actor: u64,
) -> bool {
    planning.paths.contains_key(&actor)
}

impl Simulation {
    pub(crate) fn validate_planning_references(&self) -> Result<(), &'static str> {
        validate_planning_references(
            &self.substrate.entities,
            &self.session,
            &self.houses,
            &self.planning,
        )
    }
}

pub(crate) fn validate_planning_references(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    planning: &crate::sim::world::planning::PlanningState,
) -> Result<(), &'static str> {
    let validate_house = |record: &CommandRecord| {
        command_sender_owner(session, houses, record.house_id())
            .map(|_| ())
            .ok_or("missing planning order house")
    };
    for actor in &planning.token_order {
        entities.get(*actor).ok_or("missing planning token owner")?;
    }
    for (&actor, path) in &planning.paths {
        entities.get(actor).ok_or("missing planning actor")?;
        for record in path.current.iter().chain(
            path.nodes
                .iter()
                .copied()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .flat_map(|id| {
                    planning
                        .nodes
                        .get(&id)
                        .and_then(|node| node.orders.get(&actor))
                        .into_iter()
                        .flatten()
                        .map(|order| &order.record)
                }),
        ) {
            validate_house(record)?;
        }
    }
    for record in &planning.pending_publication {
        validate_house(record)?;
    }
    Ok(())
}

fn planning_header(
    session: &ScenarioSession,
    houses: &Houses,
    owner: InternedId,
    opcode: u8,
) -> Option<CommandRecord> {
    if !houses.contains_key(&owner) {
        return None;
    }
    let house = command_sender(session, houses, owner)?;
    CommandRecord::encode(opcode, i32::from(house), session.binary_frame() as i32, &[]).ok()
}

impl Simulation {
    pub fn encode_planning_order_record(
        &self,
        owner: InternedId,
        command: &Command,
        clicked_cell: Option<(u16, u16)>,
    ) -> Option<CommandRecord> {
        encode_planning_order_record(
            &self.substrate.entities,
            &self.session,
            &self.houses,
            owner,
            command,
            clicked_cell,
        )
    }
}

pub fn encode_planning_order_record(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    owner: InternedId,
    command: &Command,
    clicked_cell: Option<(u16, u16)>,
) -> Option<CommandRecord> {
    let mut record = encode_megamission_record(entities, session, houses, owner, command)?;

    let mut mission = MegaMissionRecord::decode(&record)?;
    if let MegaMissionOrder::Move { target_x, target_y }
    | MegaMissionOrder::AttackMove {
        destination:
            MegaMissionTarget::Cell {
                x: target_x,
                y: target_y,
            },
        ..
    } = mission.order
    {
        let (x, y) = clicked_cell
            .map(|(x, y)| (x as i16, y as i16))
            .unwrap_or((target_x, target_y));
        mission.auxiliary = MegaMissionTarget::Cell { x, y };
        mission.write_into(&mut record).ok()?;
    }
    record.payload_mut()[MEGAMISSION_PLANNING_OFFSET] = 1;
    Some(record)
}

impl Simulation {

    pub fn planning_selection_has_capacity(&self, owner: InternedId, selected: &[u64]) -> bool {
        planning_selection_has_capacity(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            &self.planning,
            owner,
            selected,
        )
    }
}

pub fn planning_selection_has_capacity(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    planning: &crate::sim::world::planning::PlanningState,
    owner: InternedId,
    selected: &[u64],
) -> bool {
    if session.has_custom_control_grants() {
        let Some(authority) = local_planning_authority(session, houses, owner) else {
            return false;
        };
        let mut charges = planning.house_charges;
        for &actor in selected {
            if !authority.permits(entities, interner, session, houses, actor)
                || planning
                    .paths
                    .get(&actor)
                    .is_some_and(|path| !path.nodes.is_empty())
            {
                continue;
            }
            let Some(charge) = entities
                .get(actor)
                .and_then(|entity| houses.index_of(entity.owner()))
                .and_then(|index| charges.get_mut(index))
            else {
                return false;
            };
            *charge = charge.wrapping_add(1);
            if *charge > 0x80 {
                return false;
            }
        }
        return true;
    }
    let player = session.current_house().unwrap_or(owner);
    let retained = houses
        .index_of(player)
        .and_then(|index| planning.house_charges.get(index))
        .copied()
        .unwrap_or(0);
    let additional = selected
        .iter()
        .filter(|actor| {
            entities.contains(**actor)
                && planning
                    .paths
                    .get(*actor)
                    .is_none_or(|path| path.nodes.is_empty())
        })
        .count();
    retained.wrapping_add(additional as i32) <= 0x80
}

impl Simulation {

    pub fn planning_selection_check(&self, selected: &[u64]) -> PlanningSelectionCheck {
        planning_selection_check(&self.substrate.entities, &self.planning, selected)
    }
}

pub fn planning_selection_check(
    entities: &EntityStore,
    planning: &crate::sim::world::planning::PlanningState,
    selected: &[u64],
) -> PlanningSelectionCheck {
    let is_techno = |id: &u64| entities.contains(*id);
    if selected.is_empty() {
        return PlanningSelectionCheck::Admit;
    }
    let Some(&first) = selected.iter().find(|id| is_techno(id)) else {
        return PlanningSelectionCheck::Refuse;
    };
    let has_member =
        |node: &PlanningNode, actor: u64| node.live_members.values().any(|&member| member == actor);
    let compatible = |actor: u64| match (
        planning_tail_node(planning, first),
        planning_tail_node(planning, actor),
    ) {
        (None, None) => true,
        (Some(reference), Some(tail)) => has_member(reference, actor) && has_member(tail, first),
        _ => false,
    };
    if selected
        .iter()
        .all(|&actor| is_techno(&actor) && compatible(actor))
    {
        PlanningSelectionCheck::Admit
    } else {
        PlanningSelectionCheck::Heterogeneous
    }
}

impl Simulation {
    pub fn encode_plan_commit_record(&self, owner: InternedId) -> Option<CommandRecord> {
        encode_plan_commit_record(&self.session, &self.houses, owner)
    }
}

pub fn encode_plan_commit_record(
    session: &ScenarioSession,
    houses: &Houses,
    owner: InternedId,
) -> Option<CommandRecord> {

    planning_header(session, houses, owner, 0x2b)
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn encode_plan_connect_record(
        &self,
        owner: InternedId,
        actor_id: u64,
        cell: (u16, u16),
    ) -> Option<CommandRecord> {
        encode_plan_connect_record(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.terrain_objects,
            &self.session,
            &self.houses,
            self.resolved_terrain.as_ref(),
            &self.planning,
            owner,
            actor_id,
            cell,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn encode_plan_connect_record(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &crate::sim::world::planning::PlanningState,
    owner: InternedId,
    actor_id: u64,
    cell: (u16, u16),
) -> Option<CommandRecord> {
    entities.get(actor_id)?;
    let node = planning_node_id_at_cell(
        entities,
        voxel_anims,
        terrain_objects,
        session,
        houses,
        terrain,
        planning,
        owner,
        cell,
    )?;
    planning_connect_record_to_node(entities, session, houses, planning, owner, actor_id, node)
}

impl Simulation {
    pub fn encode_plan_connect_record_at_screen(
        &self,
        owner: InternedId,
        actor_id: u64,
        point: [i32; 2],
    ) -> Option<CommandRecord> {
        encode_plan_connect_record_at_screen(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.houses,
            self.resolved_terrain.as_ref(),
            &self.planning,
            owner,
            actor_id,
            point,
        )
    }
}

pub fn encode_plan_connect_record_at_screen(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &crate::sim::world::planning::PlanningState,
    owner: InternedId,
    actor_id: u64,
    point: [i32; 2],
) -> Option<CommandRecord> {
    let node = planning_input_node_at_screen(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        houses,
        terrain,
        planning,
        owner,
        Some(actor_id),
        point,
    )?;
    planning_connect_record_to_node(entities, session, houses, planning, owner, actor_id, node)
}

fn planning_connect_record_to_node(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    planning: &crate::sim::world::planning::PlanningState,
    owner: InternedId,
    actor_id: u64,
    node: u64,
) -> Option<CommandRecord> {
    entities.get(actor_id)?;
    let mut record = planning_header(session, houses, owner, 0x2a)?;
    let (value, kind) = MegaMissionTarget::Object {
        id: i32::try_from(actor_id).ok()?,
    }
    .token()
    .ok()?;
    record.payload_mut()[0..4].copy_from_slice(&value.to_le_bytes());
    record.payload_mut()[4] = kind;
    let (value, kind) = planning.nodes[&node].target()?.token().ok()?;
    record.payload_mut()[5..9].copy_from_slice(&value.to_le_bytes());
    record.payload_mut()[9] = kind;
    Some(record)
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn encode_plan_node_delete_record(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &crate::sim::world::planning::PlanningState,
    owner: InternedId,
    cell: (u16, u16),
) -> Option<CommandRecord> {
    let node = planning_node_id_at_cell(
        entities,
        voxel_anims,
        terrain_objects,
        session,
        houses,
        terrain,
        planning,
        owner,
        cell,
    )?;
    planning_delete_record_for_node(session, houses, planning, owner, node)
}

impl Simulation {

    pub fn encode_plan_node_delete_record_for_node(
        &self,
        owner: InternedId,
        node: u64,
    ) -> Option<CommandRecord> {
        encode_plan_node_delete_record_for_node(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            &self.planning,
            owner,
            node,
        )
    }
}

pub fn encode_plan_node_delete_record_for_node(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    planning: &crate::sim::world::planning::PlanningState,
    owner: InternedId,
    node: u64,
) -> Option<CommandRecord> {
    let authority = local_planning_authority(session, houses, owner)?;
    if !planning_node_exists(planning, node)
        || !planning_can_edit_node(
            entities, interner, session, houses, planning, node, authority,
        )
    {
        return None;
    }
    planning_delete_record_for_node(session, houses, planning, owner, node)
}

fn planning_delete_record_for_node(
    session: &ScenarioSession,
    houses: &Houses,
    planning: &crate::sim::world::planning::PlanningState,
    owner: InternedId,
    node: u64,
) -> Option<CommandRecord> {
    let mut record = planning_header(session, houses, owner, 0x2c)?;
    let (value, kind) = planning.nodes[&node].target()?.token().ok()?;
    record.payload_mut()[0..4].copy_from_slice(&value.to_le_bytes());
    record.payload_mut()[4] = kind;
    Some(record)
}

impl Simulation {
    pub fn planning_paths(&self, owner: InternedId) -> Vec<PlanningPathView> {
        planning_paths(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.terrain_objects,
            self.resolved_terrain.as_ref(),
            &self.planning,
            owner,
        )
    }
}

pub fn planning_paths(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &crate::sim::world::planning::PlanningState,
    owner: InternedId,
) -> Vec<PlanningPathView> {
    planning
        .paths
        .iter()
        .filter(|(actor, path)| {
            entities
                .get(**actor)
                .is_some_and(|entity| entity.owner() == owner)
                && !path.nodes.is_empty()
        })
        .map(|(&actor_id, path)| PlanningPathView {
            actor_id,
            cells: path
                .nodes
                .iter()
                .filter_map(|id| {
                    planning_node_coords(
                        entities,
                        voxel_anims,
                        terrain_objects,
                        terrain,
                        planning,
                        *id,
                    )
                    .and_then(coord_cell)
                })
                .collect(),
            loop_start: path.loop_start,
            editing: path.pending >= 0 || path.loop_changed,
        })
        .collect()
}

impl Simulation {

    pub fn planning_draw_graph(
        &self,
        viewer: InternedId,
        hovered_node: Option<u64>,
        retained_highlighted_node: Option<u64>,
    ) -> PlanningDrawGraph {
        planning_draw_graph(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.resolved_terrain.as_ref(),
            &self.shared_cell_dummy,
            &self.planning,
            viewer,
            hovered_node,
            retained_highlighted_node,
        )
    }
}

pub fn planning_draw_graph(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    planning: &crate::sim::world::planning::PlanningState,
    viewer: InternedId,
    hovered_node: Option<u64>,
    retained_highlighted_node: Option<u64>,
) -> PlanningDrawGraph {
    effective_shared_cell_dummy(terrain, shared_cell_dummy).detached(|| {
        build_planning_draw_graph(
            entities,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            alliances,
            houses,
            terrain,
            planning,
            viewer,
            hovered_node,
            retained_highlighted_node,
        )
    })
}

fn build_planning_draw_graph(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &crate::sim::world::planning::PlanningState,
    viewer: InternedId,
    hovered_node: Option<u64>,
    retained_highlighted_node: Option<u64>,
) -> PlanningDrawGraph {
    let mut positions = BTreeMap::new();
    for (&actor, path) in &planning.paths {
        for (index, &node) in path.nodes.iter().enumerate() {
            positions.entry((actor, node)).or_insert(index);
        }
    }
    let custom = session.has_custom_control_grants();
    let control = control_projection(session, houses);
    let visible = |actor: u64| {
        entities.get(actor).is_some_and(|entity| {
            alliances.is_allied(interner, entity.owner(), viewer)
                || (custom
                    && control.can_order(entity.owner())
                    && techno_select_admits(entities, session, houses, actor))
        })
    };
    let record_coord = |record: &CommandRecord| {
        planning_record_target(record).and_then(|target| {
            planning_target_coords(entities, voxel_anims, terrain_objects, terrain, target)
        })
    };
    let mut nodes = Vec::new();
    for node in planning.nodes.values() {
        let mut members: Vec<_> = node.live_members.values().copied().collect();
        if custom {
            members.retain(|&actor| visible(actor));
        }
        let Some(&head) = members.first() else {
            continue;
        };
        if !visible(head) {
            continue;
        }
        let Some(coord) = planning_node_coords(
            entities,
            voxel_anims,
            terrain_objects,
            terrain,
            planning,
            node.id,
        ) else {
            continue;
        };
        let Some(marker_owner) = planning_actor_house(entities, session, houses, head) else {
            continue;
        };
        let mut incoming = Vec::<PlanningDrawSegment>::new();
        let mut groups = BTreeMap::new();
        let mut loop_segment: Option<PlanningDrawSegment> = None;
        for &actor in &members {
            let path = &planning.paths[&actor];
            let index = positions[&(actor, node.id)];
            let Some(owner) = planning_actor_house(entities, session, houses, actor) else {
                continue;
            };
            let previous = path.nodes[(index + path.nodes.len() - 1) % path.nodes.len()];
            if path.nodes.last() != Some(&previous)
                && let Some(source) = planning.nodes[&previous]
                    .order(actor)
                    .and_then(record_coord)
            {
                let key = (source.x, source.y, source.z);
                let bright = path.pending != -1 && index as i32 >= path.pending;
                if let Some(&group) = groups.get(&key) {

                    let segment: &mut PlanningDrawSegment = &mut incoming[group];
                    if segment.bright {
                        segment.owner = owner;
                        segment.bright = bright;
                    }
                } else {
                    groups.insert(key, incoming.len());
                    incoming.push(PlanningDrawSegment {
                        source,
                        target: coord,
                        owner,
                        bright,
                    });
                }
            }
            if path.loop_start == Some(index) {
                let source = path
                    .nodes
                    .last()
                    .and_then(|last| planning.nodes.get(last))
                    .and_then(|node| node.order(actor))
                    .and_then(record_coord);
                if let Some(source) = source {
                    if let Some(segment) = &mut loop_segment {
                        if segment.bright {
                            segment.owner = owner;
                            segment.bright = path.loop_changed;
                        }
                    } else {
                        loop_segment = Some(PlanningDrawSegment {
                            source,
                            target: coord,
                            owner,
                            bright: path.loop_changed,
                        });
                    }
                }
            }
        }

        if loop_segment.as_ref().is_some_and(|segment| {
            groups.contains_key(&(segment.source.x, segment.source.y, segment.source.z))
        }) {
            loop_segment = None;
        }
        let first_path = &planning.paths[&head];
        let marker_bright = !incoming.is_empty()
            || (first_path.pending != -1
                && positions[&(head, node.id)] as i32 >= first_path.pending);
        nodes.push(PlanningDrawNode {
            id: node.id,
            coord,
            members,
            incoming,
            loop_segment,
            marker_owner,
            marker_bright,
            badge: node.order(head).and_then(planning_badge),
        });
    }
    let mut actors = Vec::new();
    for (&actor_id, path) in &planning.paths {
        if !visible(actor_id) {
            continue;
        }
        let Some(&node_id) = path.nodes.first() else {
            continue;
        };
        let Some(record) = planning.nodes[&node_id].order(actor_id) else {
            continue;
        };
        let Some(target) = record_coord(record) else {
            continue;
        };
        let Some(owner) = planning_actor_house(entities, session, houses, actor_id) else {
            continue;
        };

        let Some(entity) = entities.get(actor_id) else {
            continue;
        };
        let actor_coord = crate::sim::movement::ground_pose::object_get_coords(entity, terrain);
        use crate::sim::mission::MissionType;
        let mission = entity.mission.effective().known();

        let area_guard_idle = mission == Some(MissionType::AreaGuard)
            && (entity.category() == crate::map::entities::EntityCategory::Structure
                || (entity.navigation.nav_com().is_none()
                    && entity.attack_target.target().is_none()));
        let current_leg = (mission != Some(MissionType::Guard) && !area_guard_idle)
            .then(|| {
                crate::sim::movement::ground_pose::current_destination_coords(
                    entity,
                    entities,
                    voxel_anims,
                    terrain_objects,
                    terrain,
                )
            })
            .flatten()
            .map(|target| PlanningDrawSegment {
                source: actor_coord,
                target,
                owner,
                bright: false,
            });
        let (has_mega_target, mega_target) = entity.seldom.mega_mission.planning_draw_target();
        let in_limbo = entity.lifecycle.in_limbo();
        let marker_only = if in_limbo {
            current_leg.as_ref().map(|leg| leg.target)
        } else {
            None
        };
        let mega_leg = current_leg
            .as_ref()
            .filter(|_| !in_limbo && has_mega_target)
            .and_then(|leg| {
                let target = planning_mega_target_coords(
                    entities,
                    voxel_anims,
                    terrain_objects,
                    terrain,
                    mega_target?,
                )?;
                Some(PlanningDrawSegment {
                    source: leg.target,
                    target,
                    owner,
                    bright: false,
                })
            });
        let planned_source = current_leg.as_ref().map_or(actor_coord, |leg| leg.target);
        let current_badge = if entity.seldom.mega_mission.is_attack_move() && !has_mega_target {
            Some(PlanningBadgeKind::AttackMove)
        } else if mission == Some(MissionType::AreaGuard) {
            Some(PlanningBadgeKind::AreaGuard)
        } else {
            None
        };
        actors.push(PlanningDrawActor {
            actor_id,
            owner,
            connection: (!(in_limbo && current_leg.is_some())
                && (!has_mega_target || current_leg.is_none()))
            .then_some(PlanningDrawSegment {
                source: planned_source,
                target,
                owner,
                bright: path.pending == 0,
            }),
            badge: planning_badge(record),
            current_leg: if marker_only.is_some() {
                None
            } else {
                current_leg
            },
            current_badge,
            mega_leg,
            mega_badge: has_mega_target.then_some(PlanningBadgeKind::AttackMove),
            marker_only,
        });
    }

    let hovered_node = hovered_node.filter(|id| planning.nodes.contains_key(id));
    let highlighted_node = retained_highlighted_node.filter(|id| planning.nodes.contains_key(id));
    PlanningDrawGraph {
        nodes,
        actors,
        highlighted_node,
        hovered_coord: hovered_node.and_then(|id| {
            planning_node_coords(
                entities,
                voxel_anims,
                terrain_objects,
                terrain,
                planning,
                id,
            )
        }),
        highlighted_coord: highlighted_node.and_then(|id| {
            planning_node_coords(
                entities,
                voxel_anims,
                terrain_objects,
                terrain,
                planning,
                id,
            )
        }),
        highlighted_members: highlighted_node
            .into_iter()
            .flat_map(|id| planning.nodes[&id].live_members.values().copied())
            .collect(),
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn planning_node_at_cell(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &crate::sim::world::planning::PlanningState,
    owner: InternedId,
    cell: (u16, u16),
) -> bool {
    planning_node_id_at_cell(
        entities,
        voxel_anims,
        terrain_objects,
        session,
        houses,
        terrain,
        planning,
        owner,
        cell,
    )
    .is_some()
}

impl Simulation {

    pub fn planning_hover_node(
        &self,
        owner: InternedId,
        selected: &[u64],
        point: [i32; 2],
    ) -> Option<u64> {
        planning_hover_node(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.houses,
            self.resolved_terrain.as_ref(),
            &self.planning,
            owner,
            selected,
            point,
        )
    }
}

pub fn planning_hover_node(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &crate::sim::world::planning::PlanningState,
    owner: InternedId,
    selected: &[u64],
    point: [i32; 2],
) -> Option<u64> {
    planning_input_node_at_screen(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        houses,
        terrain,
        planning,
        owner,
        selected.first().copied(),
        point,
    )
    .filter(|&node| planning_invalid_node_reason(planning, selected, node).is_none())
}

impl Simulation {

    pub fn planning_node_exists(&self, node: u64) -> bool {
        planning_node_exists(&self.planning, node)
    }
}

pub fn planning_node_exists(
    planning: &crate::sim::world::planning::PlanningState,
    node: u64,
) -> bool {
    planning.nodes.contains_key(&node)
}

fn planning_invalid_node_reason(
    planning: &crate::sim::world::planning::PlanningState,
    selected: &[u64],
    node: u64,
) -> Option<u8> {
    for path in selected
        .iter()
        .filter_map(|actor| planning.paths.get(actor))
    {
        if path.loop_start.is_some() {
            return Some(1);
        }
        let Some(index) = path.nodes.iter().position(|id| *id == node) else {
            return Some(5);
        };
        if index + 1 == path.nodes.len() {
            return Some(2);
        }
        if index + 2 == path.nodes.len() {
            return Some(3);
        }
    }
    None
}

impl Simulation {

    pub fn planning_release_refused(&self, selected: &[u64], point: [i32; 2]) -> bool {
        planning_release_refused(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.houses,
            self.resolved_terrain.as_ref(),
            &self.planning,
            selected,
            point,
        )
    }
}

pub fn planning_release_refused(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &crate::sim::world::planning::PlanningState,
    selected: &[u64],
    point: [i32; 2],
) -> bool {
    planning_input_refusal_node(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        houses,
        terrain,
        planning,
        selected,
        point,
    )
    .is_some_and(|node| planning_invalid_node_reason(planning, selected, node).is_some())
}

impl Simulation {

    pub fn planning_press_refusal(
        &self,
        selected: &[u64],
        point: [i32; 2],
    ) -> Option<PlanningPressRefusal> {
        planning_press_refusal(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.houses,
            self.resolved_terrain.as_ref(),
            &self.planning,
            selected,
            point,
        )
    }
}

pub fn planning_press_refusal(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &crate::sim::world::planning::PlanningState,
    selected: &[u64],
    point: [i32; 2],
) -> Option<PlanningPressRefusal> {
    if let Some(node) = planning_input_refusal_node(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        houses,
        terrain,
        planning,
        selected,
        point,
    ) {
        return planning_invalid_node_reason(planning, selected, node)
            .map(|_| PlanningPressRefusal::InvalidNode);
    }
    planning_selection_refusal(entities, selected)
}

impl Simulation {

    pub fn planning_selection_refusal(&self, selected: &[u64]) -> Option<PlanningPressRefusal> {
        planning_selection_refusal(&self.substrate.entities, selected)
    }
}

pub fn planning_selection_refusal(
    entities: &EntityStore,
    selected: &[u64],
) -> Option<PlanningPressRefusal> {
    selected.iter().find_map(
        |&id| match entities.get(id).map(|entity| entity.category()) {
            Some(EntityCategory::Aircraft) => Some(PlanningPressRefusal::NoAircraft),
            Some(EntityCategory::Structure) => Some(PlanningPressRefusal::NoBuildings),
            Some(EntityCategory::Unit | EntityCategory::Infantry) => None,
            _ => Some(PlanningPressRefusal::NoUnknowns),
        },
    )
}

fn local_planning_authority(
    session: &ScenarioSession,
    houses: &Houses,
    owner: InternedId,
) -> Option<PlanningAuthority> {
    if session.has_custom_control_grants() {
        local_grant_source(session, houses)
            .filter(|&(_, primary)| primary == owner)
            .map(PlanningAuthority::Source)
    } else {
        Some(PlanningAuthority::Stock)
    }
}

fn planning_input_refusal_node(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &crate::sim::world::planning::PlanningState,
    selected: &[u64],
    point: [i32; 2],
) -> Option<u64> {
    if session.has_custom_control_grants() {
        let owner = control_projection(session, houses).local_command_house()?;
        planning_input_node_at_screen(
            entities,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            houses,
            terrain,
            planning,
            owner,
            selected.first().copied(),
            point,
        )
    } else {
        planning_node_id_at_screen(
            entities,
            voxel_anims,
            terrain_objects,
            session,
            houses,
            terrain,
            planning,
            None,
            point,
        )
    }
}

impl Simulation {

    pub fn planning_input_node_at_screen(
        &self,
        owner: InternedId,
        actor: Option<u64>,
        point: [i32; 2],
    ) -> Option<u64> {
        planning_input_node_at_screen(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.houses,
            self.resolved_terrain.as_ref(),
            &self.planning,
            owner,
            actor,
            point,
        )
    }
}

pub fn planning_input_node_at_screen(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &crate::sim::world::planning::PlanningState,
    owner: InternedId,
    actor: Option<u64>,
    point: [i32; 2],
) -> Option<u64> {
    let authority = local_planning_authority(session, houses, owner)?;
    match authority {
        PlanningAuthority::Stock => planning_node_id_at_screen(
            entities,
            voxel_anims,
            terrain_objects,
            session,
            houses,
            terrain,
            planning,
            Some(owner),
            point,
        ),
        PlanningAuthority::Source(_) => {
            if actor.is_some_and(|id| !authority.permits(entities, interner, session, houses, id)) {
                return None;
            }
            let group = actor
                .and_then(|id| entities.get(id))
                .map_or(owner, |entity| entity.owner());
            let hit = planning_node_id_at_screen_if(
                entities,
                voxel_anims,
                terrain_objects,
                terrain,
                planning,
                point,
                |node| {
                    planning_can_edit_node(
                        entities, interner, session, houses, planning, node, authority,
                    )
                },
            )?;
            let coord = planning_node_coords(
                entities,
                voxel_anims,
                terrain_objects,
                terrain,
                planning,
                hit,
            )?;
            planning_node_at_coords(
                entities,
                voxel_anims,
                interner,
                terrain_objects,
                session,
                houses,
                terrain,
                planning,
                group,
                coord,
                authority,
            )
        }
    }
}

pub fn planning_node_id_at_screen(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &crate::sim::world::planning::PlanningState,
    owner: Option<InternedId>,
    point: [i32; 2],
) -> Option<u64> {
    planning_node_id_at_screen_if(
        entities,
        voxel_anims,
        terrain_objects,
        terrain,
        planning,
        point,
        |node| {
            owner.is_none()
                || planning_node_house(entities, session, houses, planning, node) == owner
        },
    )
}

fn planning_node_id_at_screen_if(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &crate::sim::world::planning::PlanningState,
    point: [i32; 2],
    allowed: impl Fn(u64) -> bool,
) -> Option<u64> {
    planning
        .nodes
        .values()
        .filter(|node| allowed(node.id))
        .find_map(|node| {
            let coord = planning_node_coords(
                entities,
                voxel_anims,
                terrain_objects,
                terrain,
                planning,
                node.id,
            )?;
            let (x, y) = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
            let (x, y) = (x as i32, y as i32);
            (point[0] >= x - 8 && point[0] < x + 8 && point[1] >= y - 8 && point[1] < y + 8)
                .then_some(node.id)
        })
}

fn planning_tail_node(
    planning: &crate::sim::world::planning::PlanningState,
    actor: u64,
) -> Option<&PlanningNode> {
    let id = planning.paths.get(&actor)?.nodes.last()?;
    planning.nodes.get(id)
}

impl Simulation {

    pub fn planning_select_partners(&self, actor: u64, planning_mode: bool) -> Vec<u64> {
        planning_select_partners(&self.planning, actor, planning_mode)
    }
}

pub fn planning_select_partners(
    planning: &crate::sim::world::planning::PlanningState,
    actor: u64,
    planning_mode: bool,
) -> Vec<u64> {
    if !planning_mode {
        return Vec::new();
    }
    planning_tail_node(planning, actor)
        .map(|node| node.live_members.values().copied().collect())
        .unwrap_or_default()
}

impl Simulation {

    pub(super) fn planning_select_tail_node(
        &mut self,
        actor: u64,
        mut context: super::UninitContext<'_>,
    ) {
        if self.planning.select_expanding {
            return;
        }
        self.planning.select_expanding = true;
        let planning_mode = context.effects().local_planning_active();
        for member in planning_select_partners(&self.planning, actor, planning_mode) {
            let selected = self
                .substrate
                .entities
                .get(member)
                .is_some_and(|entity| entity.seldom.selection.is_selected());
            if !selected {
                techno_select(
                    &mut self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.interner,
                    &self.session,
                    &self.fog,
                    &self.house_alliances,
                    &mut self.lifecycle_outputs,
                    &self.houses,
                    member,
                    context.reborrow(),
                );

                self.apply_call_follow_ups(context.rules(), context.effects());
            }
        }
        self.planning.select_expanding = false;
    }

    pub fn planning_connect_actors(&self, selected: &[u64]) -> Vec<u64> {
        planning_connect_actors(&self.planning, selected)
    }
}

pub fn planning_connect_actors(
    planning: &crate::sim::world::planning::PlanningState,
    selected: &[u64],
) -> Vec<u64> {
    let mut actors = Vec::with_capacity(selected.len());
    let mut seen = BTreeSet::new();
    for &actor in selected {
        if let Some(node) = planning_tail_node(planning, actor) {
            for &member in node.live_members.values() {
                if seen.insert(member) {
                    actors.push(member);
                }
            }
        } else if seen.insert(actor) {
            actors.push(actor);
        }
    }
    actors
}

fn planning_node_coords(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &crate::sim::world::planning::PlanningState,
    id: u64,
) -> Option<DriveCoord> {
    planning_target_coords(
        entities,
        voxel_anims,
        terrain_objects,
        terrain,
        planning.nodes.get(&id)?.target()?,
    )
}

fn planning_node_house(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    planning: &crate::sim::world::planning::PlanningState,
    id: u64,
) -> Option<InternedId> {
    let actor = *planning.nodes.get(&id)?.live_members.values().next()?;
    planning_actor_house(entities, session, houses, actor)
}

fn planning_actor_house(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    actor: u64,
) -> Option<InternedId> {
    let owner = entities.get(actor)?.owner();
    if house_is_human_player(session, houses, owner) {
        session.current_house().or(Some(owner))
    } else {
        Some(owner)
    }
}

fn planning_target_coords(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    target: MegaMissionTarget,
) -> Option<DriveCoord> {
    let kind = match target {
        MegaMissionTarget::Cell { x, y } => {
            crate::sim::combat::TargetKind::Cell(u16::try_from(x).ok()?, u16::try_from(y).ok()?)
        }
        MegaMissionTarget::Object { id } => {
            crate::sim::combat::TargetKind::Entity(u64::try_from(id).ok()?)
        }
        MegaMissionTarget::Null => return None,
    };
    crate::sim::movement::ground_pose::target_get_target_coords(
        kind,
        entities,
        voxel_anims,
        terrain_objects,
        terrain,
    )
}

fn planning_mega_target_coords(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    target: crate::sim::combat::TargetKind,
) -> Option<DriveCoord> {
    let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    crate::sim::movement::ground_pose::target_get_coords(
        target,
        entities,
        voxel_anims,
        terrain_objects,
        cells.as_ref(),
    )
}

fn planning_candidates<'w>(
    entities: &'w EntityStore,
    session: &'w ScenarioSession,
    houses: &'w Houses,
    planning: &'w crate::sim::world::planning::PlanningState,
    owner: InternedId,
    cell: (u16, u16),
) -> impl Iterator<Item = u64> + 'w {
    planning_nodes_at_cell(planning, cell).filter(move |id| {
        planning_node_house(entities, session, houses, planning, *id) == Some(owner)
    })
}

fn planning_nodes_at_cell(
    planning: &crate::sim::world::planning::PlanningState,
    cell: (u16, u16),
) -> impl Iterator<Item = u64> + '_ {
    planning
        .locations
        .range((cell, i32::MIN)..=(cell, i32::MAX))
        .flat_map(|(_, ids)| ids.iter().copied())
        .chain(planning.dynamic_nodes.iter().copied())
}

#[cfg(any(test, feature = "test-support"))]
fn planning_node_id_at_cell(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &crate::sim::world::planning::PlanningState,
    owner: InternedId,
    cell: (u16, u16),
) -> Option<u64> {
    planning_candidates(entities, session, houses, planning, owner, cell)
        .filter(|id| {
            planning_node_coords(
                entities,
                voxel_anims,
                terrain_objects,
                terrain,
                planning,
                *id,
            )
            .and_then(coord_cell)
                == Some(cell)
        })
        .min()
}

fn planning_node_at_coords(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &crate::sim::world::planning::PlanningState,
    owner: InternedId,
    coord: DriveCoord,
    authority: PlanningAuthority,
) -> Option<u64> {
    let cell = coord_cell(coord)?;
    match authority {
        PlanningAuthority::Stock => {
            planning_candidates(entities, session, houses, planning, owner, cell)
                .filter(|id| {
                    planning_node_coords(
                        entities,
                        voxel_anims,
                        terrain_objects,
                        terrain,
                        planning,
                        *id,
                    ) == Some(coord)
                })
                .min()
        }
        PlanningAuthority::Source(_) => planning_nodes_at_cell(planning, cell)
            .filter(|&id| {
                planning_node_coords(
                    entities,
                    voxel_anims,
                    terrain_objects,
                    terrain,
                    planning,
                    id,
                ) == Some(coord)
                    && planning_can_edit_node(
                        entities, interner, session, houses, planning, id, authority,
                    )
            })
            .min_by_key(|&id| {
                (
                    planning_node_house(entities, session, houses, planning, id) != Some(owner),
                    id,
                )
            }),
    }
}

fn planning_can_edit_node(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    planning: &crate::sim::world::planning::PlanningState,
    node: u64,
    authority: PlanningAuthority,
) -> bool {
    match authority {
        PlanningAuthority::Stock => true,
        PlanningAuthority::Source(_) => planning.nodes.get(&node).is_some_and(|node| {
            node.live_members
                .values()
                .all(|&actor| authority.permits(entities, interner, session, houses, actor))
        }),
    }
}

impl Simulation {

    pub(crate) fn planning_detach_actor(&mut self, id: u64) {
        planning_detach_actor(
            &self.substrate.entities,
            &self.session,
            &self.houses,
            &mut self.planning,
            id,
        )
    }
}

pub(crate) fn planning_detach_actor(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    planning: &mut crate::sim::world::planning::PlanningState,
    id: u64,
) {
    if planning_has_remaining_nodes(&*planning, id) {
        clear_planning_token(entities, session, houses, planning, id);
    }
    let Some(path) = planning.paths.get_mut(&id) else {
        return;
    };
    path.executing = false;
    if path.current.is_none() && !path.loop_changed {
        planning.paths.remove(&id);
    }
}

fn clear_planning_token(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    planning: &mut crate::sim::world::planning::PlanningState,
    actor: u64,
) {
    if planning_has_remaining_nodes(&*planning, actor) {
        release_planning_charge(entities, session, houses, planning, actor);
    }
    let Some(path) = planning.paths.get_mut(&actor) else {
        return;
    };
    let nodes = std::mem::take(&mut path.nodes);
    path.pending = -1;
    path.loop_start = None;
    path.loop_changed = false;
    for node in nodes {
        planning.remove_member(node, actor);
    }
}

fn release_planning_charge(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    planning: &mut crate::sim::world::planning::PlanningState,
    actor: u64,
) {
    if let Some(index) = planning_actor_house(entities, session, houses, actor)
        .and_then(|house| houses.index_of(house))
        && let Some(charge) = planning.house_charges.get_mut(index)
    {
        *charge = charge.wrapping_sub(1);
        if *charge < 0 {
            *charge = 0;
        }
    }
}

pub(super) fn initialize_planning_token(
    planning: &mut crate::sim::world::planning::PlanningState,
    actor: u64,
) {
    planning.register_token(actor);
}

pub(super) fn destroy_planning_token(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    planning: &mut crate::sim::world::planning::PlanningState,
    actor: u64,
) {
    planning_detach_actor(entities, session, houses, planning, actor);
    planning.paths.remove(&actor);
    planning.registered_tokens.remove(&actor);
    planning.token_order.retain(|id| *id != actor);
}

pub(super) fn planning_change_owner(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    planning: &mut crate::sim::world::planning::PlanningState,
    actor: u64,
) {
    clear_planning_token(entities, session, houses, planning, actor);
}

pub(super) fn prune_invalid_planning_nodes(
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &mut crate::sim::world::planning::PlanningState,
) {

    for slot in 0..planning.token_order.len() {
        let actor = planning.token_order[slot];
        let Some(path) = planning.paths.get(&actor) else {
            continue;
        };
        let count = path.nodes.len();
        for index in (0..count).rev() {
            let node = planning.paths[&actor].nodes[index];
            let record = planning.nodes.get(&node).and_then(|node| node.order(actor));
            let token = record
                .filter(|record| record.opcode() == MEGAMISSION_OPCODE)
                .and_then(|record| {

                    let offset = if record.payload()[MEGAMISSION_SECONDARY_KIND_OFFSET]
                        != NULL_TARGET_KIND
                    {
                        MEGAMISSION_SECONDARY_VALUE_OFFSET
                    } else {
                        MEGAMISSION_DESTINATION_VALUE_OFFSET
                    };
                    read_target(record, offset)
                });
            let target = match token {
                Some(MegaMissionTarget::Cell { x, y }) => {
                    Some(crate::sim::combat::TargetKind::Cell(x as u16, y as u16))
                }
                Some(MegaMissionTarget::Object { id }) => u64::try_from(id)
                    .ok()
                    .map(crate::sim::combat::TargetKind::Entity),
                _ => None,
            };
            if resolve_event_token(entities, terrain_objects, terrain, target).is_some() {
                continue;
            }
            planning
                .paths
                .get_mut(&actor)
                .expect("the path walked above is still the actor's")
                .remove_occurrence(index);
            planning.remove_member(node, actor);
        }
    }
}

pub(super) fn planning_acknowledge(
    planning: &mut crate::sim::world::planning::PlanningState,
    actor: u64,
) {
    if let Some(path) = planning.paths.get_mut(&actor) {
        path.executing = false;
    }
}

pub(super) fn planning_acknowledge_generated(
    planning: &mut crate::sim::world::planning::PlanningState,
    actor: u64,
    record: &CommandRecord,
) -> bool {
    let Some(path) = planning.paths.get_mut(&actor) else {
        return false;
    };
    if !path.executing
        || !valid_planning_record(record, actor, 2)
        || !path.current.as_ref().is_some_and(|current| {
            current.house_id() == record.house_id() && valid_planning_record(current, actor, 2)
        })
    {
        return false;
    }
    path.executing = false;
    true
}

pub(super) fn apply_planning_record(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::LifecycleOutput>,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &mut crate::sim::world::planning::PlanningState,
    sender: Option<i8>,
    owner_name: crate::sim::intern::InternKey<'_>,
    record: &CommandRecord,
    rules: &crate::rules::ruleset::RuleSet,
) -> bool {
    let Some(owner) = interner.key_id(owner_name) else {
        return false;
    };
    let authority = if session.has_custom_control_grants() {
        let Some(source) = sender
            .filter(|&source| source == record.house_id())
            .and_then(|source| {
                resolve_command_grant_source(interner, session, houses, owner_name, source)
            })
        else {
            return false;
        };
        PlanningAuthority::Source(source)
    } else {
        PlanningAuthority::Stock
    };
    match record.opcode() {
        0x2b => {

            let actors: Vec<_> = planning.paths.keys().copied().collect();
            for actor in actors {
                let permitted = match authority {
                    PlanningAuthority::Stock => {
                        planning_actor_house(&*entities, session, houses, actor) == Some(owner)
                    }
                    PlanningAuthority::Source(_) => {
                        authority.permits(&*entities, interner, session, houses, actor)
                    }
                };
                if !permitted {
                    continue;
                }
                let Some(path) = planning.paths.get_mut(&actor) else {
                    continue;
                };
                let before = !path.nodes.is_empty() && (path.pending == -1 || path.pending > 0);
                path.commit();
                if !before && planning_commit_starts(&*entities, actor) {
                    planning_start_actor(
                        occupancy,
                        &mut *entities,
                        interner,
                        session,
                        houses,
                        terrain,
                        &mut *planning,
                        actor,
                        rules,
                    );
                }
            }
            true
        }
        0x2a => planning_connect(
            &*entities,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            houses,
            terrain,
            planning,
            owner,
            authority,
            record,
            rules,
        ),
        0x2c => {
            let Some(coord) = planning_target_coords(
                &*entities,
                voxel_anims,
                terrain_objects,
                terrain,
                read_target(record, 0).unwrap_or(MegaMissionTarget::Null),
            ) else {
                return false;
            };
            let Some(node) = planning_node_at_coords(
                &*entities,
                voxel_anims,
                interner,
                terrain_objects,
                session,
                houses,
                terrain,
                &*planning,
                owner,
                coord,
                authority,
            ) else {
                return false;
            };

            let next_node = planning.nodes[&node]
                .live_members
                .values()
                .next()
                .and_then(|actor| planning.paths.get(actor))
                .and_then(|path| {
                    let index = path.nodes.iter().position(|id| *id == node)?;
                    path.node_at(i32::try_from(index + 1).ok()?)
                });
            let members: Vec<_> = planning.nodes[&node]
                .live_members
                .values()
                .rev()
                .copied()
                .collect();
            for actor in members {
                let Some(path) = planning.paths.get_mut(&actor) else {
                    continue;
                };
                if let Some(index) = path.nodes.iter().position(|id| *id == node) {
                    path.remove_occurrence(index);
                }
            }
            planning.remove_node(node);
            lifecycle_outputs.emit(super::lifecycle::LifecycleOutput::PlanningNodeDeleted {
                owner,
                node_id: node,
                next_node,
            });
            true
        }
        MEGAMISSION_OPCODE if record.payload()[MEGAMISSION_PLANNING_OFFSET] == 1 => {

            match planning_append(
                &*entities,
                voxel_anims,
                interner,
                terrain_objects,
                session,
                lifecycle_outputs,
                houses,
                terrain,
                planning,
                owner,
                authority,
                record,
            ) {
                PlanningAppend::Refused => false,
                PlanningAppend::Joined => true,
                PlanningAppend::Added => {
                    sounds.emit(super::SimSoundEvent::PlanningNodeAdded { owner });
                    true
                }
            }
        }
        _ => false,
    }
}

fn planning_append(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::LifecycleOutput>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &mut crate::sim::world::planning::PlanningState,
    owner: InternedId,
    authority: PlanningAuthority,
    record: &CommandRecord,
) -> PlanningAppend {
    let Some((order, _)) = MegaMissionRecord::decode_planned(record) else {
        return PlanningAppend::Refused;
    };
    let Ok(actor) = u64::try_from(order.source_id) else {
        return PlanningAppend::Refused;
    };
    let Some(entity) = entities.get(actor) else {
        return PlanningAppend::Refused;
    };
    if !authority.permits(entities, interner, session, houses, actor) {
        return PlanningAppend::Refused;
    }
    let (group, charge_house) = match authority {
        PlanningAuthority::Stock => (owner, session.network_source_house(record.house_id())),
        PlanningAuthority::Source(_) => {

            let actor_house = entity.owner();
            let group = planning
                .paths
                .get(&actor)
                .and_then(|path| path.nodes.last())
                .and_then(|&node| planning_node_house(entities, session, houses, &*planning, node))
                .unwrap_or(actor_house);
            (group, houses.index_of(actor_house))
        }
    };
    let Some(target) = planning_record_target(record) else {
        return PlanningAppend::Refused;
    };
    let Some(coord) =
        planning_target_coords(entities, voxel_anims, terrain_objects, terrain, target)
    else {
        return PlanningAppend::Refused;
    };
    let Some(cell) = coord_cell(coord) else {
        return PlanningAppend::Refused;
    };

    let frame = record.frame_stamp();
    let shared = planning_candidates(entities, session, houses, &*planning, group, cell)
        .filter(|id| {
            planning.nodes[id].frame == frame
                && planning_node_coords(
                    entities,
                    voxel_anims,
                    terrain_objects,
                    terrain,
                    &*planning,
                    *id,
                ) == Some(coord)
                && planning_can_edit_node(
                    entities, interner, session, houses, &*planning, *id, authority,
                )
        })
        .min();
    if let Some(id) = shared
        && planning.nodes[&id]
            .live_members
            .values()
            .any(|&member| member == actor)
    {
        return PlanningAppend::Joined;
    }

    if let PlanningAuthority::Source(_) = authority
        && planning_tail_node(&*planning, actor).is_some_and(|node| {
            node.live_members
                .values()
                .any(|&member| !authority.permits(entities, interner, session, houses, member))
        })
    {
        return PlanningAppend::Refused;
    }

    let refuse = |lifecycle_outputs: &mut FrameChannel<crate::sim::world::LifecycleOutput>,
                  message| {
        lifecycle_outputs
            .emit(super::lifecycle::LifecycleOutput::PlanningAppendRefused { owner, message });
        PlanningAppend::Refused
    };

    if matches!(order.order, MegaMissionOrder::AreaGuard { .. })
        && cell == (entity.position.rx(), entity.position.ry())
    {
        return PlanningAppend::Refused;
    }

    let tail = planning
        .paths
        .get(&actor)
        .and_then(|path| path.nodes.last())
        .and_then(|id| planning.nodes.get(id))
        .and_then(|node| node.order(actor));
    if let Some(tail) = tail {
        let (mission, kind) = (
            tail.payload()[MEGAMISSION_ACTION_OFFSET],
            tail.payload()[MEGAMISSION_SECONDARY_KIND_OFFSET],
        );
        if matches!(mission, 7..=9) {
            return refuse(
                lifecycle_outputs,
                PlanningAppendMessage::PostTerminatingCommand,
            );
        }
        if planning_continual(mission, kind) {
            return refuse(
                lifecycle_outputs,
                PlanningAppendMessage::PostContinualCommand,
            );
        }
    }

    planning.register_token(actor);
    let (count, looped) = planning.paths.get(&actor).map_or((0, false), |path| {
        (path.nodes.len(), path.loop_start.is_some())
    });

    let (mission, kind) = (
        record.payload()[MEGAMISSION_ACTION_OFFSET],
        record.payload()[MEGAMISSION_SECONDARY_KIND_OFFSET],
    );
    let pending = if matches!(mission, 7..=9) || planning_continual(mission, kind) {
        Some(PlanningAppendMessage::PostTerminatingCommand)
    } else {
        (count == 15).then_some(PlanningAppendMessage::NodeMaximum)
    };
    if let Some(message) = pending {
        lifecycle_outputs
            .emit(super::lifecycle::LifecycleOutput::PlanningFramePassQueued { owner, message });
    }
    if looped {
        return refuse(lifecycle_outputs, PlanningAppendMessage::PostLoop);
    }
    if count == 16 {
        return refuse(lifecycle_outputs, PlanningAppendMessage::NodeMaximum);
    }

    let tail_members: Vec<u64> = planning_tail_node(&*planning, actor)
        .map(|node| node.live_members.values().copied().collect())
        .unwrap_or_default();
    let id = if let Some(id) = shared {
        id
    } else {
        let id = planning.next_node;
        planning.next_node += 1;
        planning.nodes.insert(
            id,
            PlanningNode {
                id,
                frame,
                orders: BTreeMap::new(),
                member_order: Vec::new(),
                live_members: BTreeMap::new(),
            },
        );
        id
    };
    planning.unindex_node(id);
    if !planning_has_remaining_nodes(&*planning, actor)
        && let Some(index) = charge_house
        && let Some(charge) = planning.house_charges.get_mut(index)
    {
        *charge = charge.wrapping_add(1);
    }

    let members = if tail_members.is_empty() {
        vec![actor]
    } else {
        tail_members
    };
    for member in members {
        let Ok(source) = i32::try_from(member) else {
            continue;
        };
        let mut member_record = record.clone();
        member_record.payload_mut()
            [MEGAMISSION_SOURCE_VALUE_OFFSET..MEGAMISSION_SOURCE_KIND_OFFSET]
            .copy_from_slice(&source.to_le_bytes());
        planning
            .nodes
            .get_mut(&id)
            .expect("the node found or inserted above")
            .insert_order(member, member_record);
        let path = planning
            .paths
            .entry(member)
            .or_insert_with(|| PlanningPath {
                nodes: Vec::new(),
                pending: 0,
                loop_start: None,
                loop_changed: false,
                executing: false,
                current: None,
            });
        if path.pending == -1 {
            path.pending = path.nodes.len() as i32;
        }
        path.nodes.push(id);
    }
    planning.index_node(id);
    PlanningAppend::Added
}

fn planning_connect(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &mut crate::sim::world::planning::PlanningState,
    owner: InternedId,
    authority: PlanningAuthority,
    record: &CommandRecord,
    rules: &crate::rules::ruleset::RuleSet,
) -> bool {
    let Some(MegaMissionTarget::Object { id }) = read_target(record, 0) else {
        return false;
    };
    let Ok(actor) = u64::try_from(id) else {
        return false;
    };

    let Some(entity) = entities.get(actor) else {
        return false;
    };
    if !authority.permits(entities, interner, session, houses, actor) {
        return false;
    }
    let Some(coord) = read_target(record, 5).and_then(|target| {
        planning_target_coords(entities, voxel_anims, terrain_objects, terrain, target)
    }) else {
        return false;
    };
    let group = match authority {
        PlanningAuthority::Stock => owner,
        PlanningAuthority::Source(_) => entity.owner(),
    };
    let Some(node_id) = planning_node_at_coords(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        houses,
        terrain,
        &*planning,
        group,
        coord,
        authority,
    ) else {
        return false;
    };
    if let Some((path, index)) = planning
        .paths
        .get(&actor)
        .and_then(|path| Some((path, path.nodes.iter().position(|id| *id == node_id)?)))
    {

        if path.nodes[index..].iter().any(|&node| {
            !planning_can_edit_node(
                entities, interner, session, houses, &*planning, node, authority,
            )
        }) {
            return false;
        }
        planning.register_token(actor);
        let path = planning
            .paths
            .get_mut(&actor)
            .expect("the actor's path read above");
        path.loop_start = Some(index);
        path.loop_changed = true;
        planning_promote_patrol(entities, interner, &mut *planning, actor, rules);
        return true;
    }

    if let PlanningAuthority::Stock = authority {
        planning.register_token(actor);
    }
    let node = &planning.nodes[&node_id];
    let Some(source_actor) = node.live_members.values().next().copied() else {
        return false;
    };
    let Some((mut suffix, index, loop_start, loop_anchor)) =
        planning.paths.get(&source_actor).map(|source| {
            let index = source
                .nodes
                .iter()
                .position(|id| *id == node_id)
                .expect("a node's member has the node on its path");
            let loop_start = source.loop_start;
            let wrapped = loop_start.filter(|&start| index >= start);
            let mut suffix = Vec::with_capacity(
                source.nodes.len() - index + wrapped.map(|start| index - start).unwrap_or(0),
            );
            suffix.extend_from_slice(&source.nodes[index..]);
            if let Some(start) = wrapped {
                suffix.extend_from_slice(&source.nodes[start..index]);
            }
            let loop_anchor = loop_start
                .filter(|&start| index < start)
                .map(|start| source.nodes[start]);
            (suffix, index, loop_start, loop_anchor)
        })
    else {
        return false;
    };
    if let PlanningAuthority::Source(_) = authority {
        if suffix.iter().any(|&node| {
            !planning_can_edit_node(
                entities, interner, session, houses, &*planning, node, authority,
            )
        }) {
            return false;
        }
        planning.register_token(actor);
    }
    for node_id in &suffix {
        planning.unindex_node(*node_id);
        let node = planning
            .nodes
            .get_mut(node_id)
            .expect("every node on a path exists (restore_index)");

        let Some(template) = node.order(source_actor) else {
            continue;
        };
        let mut order = template.clone();
        let Ok(id) = i32::try_from(actor) else {
            return false;
        };
        order.payload_mut()[MEGAMISSION_SOURCE_VALUE_OFFSET..MEGAMISSION_SOURCE_KIND_OFFSET]
            .copy_from_slice(&id.to_le_bytes());
        if let PlanningAuthority::Source((sender, _)) = authority {

            order.set_issue_header(MEGAMISSION_OPCODE, i32::from(sender), order.frame_stamp());
        }
        node.insert_order(actor, order);
        planning.index_node(*node_id);
    }
    let path = planning.paths.entry(actor).or_insert_with(|| PlanningPath {
        nodes: Vec::new(),
        pending: 0,
        loop_start: None,
        loop_changed: false,
        executing: false,
        current: None,
    });
    if path.pending == -1 {
        path.pending = path.nodes.len() as i32;
    }
    let clicked_index = path.nodes.len();
    path.nodes.extend(suffix);
    path.loop_start = loop_start.and_then(|start| {
        if index >= start {
            Some(clicked_index)
        } else {
            let anchor = loop_anchor.expect("loop start is a node on the source path");
            path.nodes.iter().position(|id| *id == anchor)
        }
    });
    path.loop_changed = true;
    true
}

fn planning_promote_patrol(
    entities: &EntityStore,
    interner: &StringInterner,
    planning_state: &mut crate::sim::world::planning::PlanningState,
    actor: u64,
    rules: &crate::rules::ruleset::RuleSet,
) {
    let Some(path) = planning_state.paths.get(&actor) else {
        return;
    };
    let Some(start) = path.loop_start else {
        return;
    };
    let enabled = path
        .nodes
        .first()
        .and_then(|id| planning_state.nodes.get(id))
        .is_some_and(|node| {
            node.live_members
                .values()
                .any(|member| techno_can_attack_move(entities, interner, *member, rules))
        });
    if !enabled {
        return;
    }

    let planning = &mut *planning_state;
    let Some(path) = planning.paths.get(&actor) else {
        return;
    };
    for id in &path.nodes[start..] {
        let node = planning
            .nodes
            .get_mut(id)
            .expect("every node on a path exists (restore_index)");
        for orders in node.orders.values_mut() {
            for order in orders {
                if order.record.payload()[MEGAMISSION_ACTION_OFFSET] == 2 {
                    order.record.payload_mut()[MEGAMISSION_ACTION_OFFSET] = 29;
                }
            }
        }
    }
}

fn planning_commit_starts(entities: &EntityStore, actor: u64) -> bool {
    use crate::sim::{combat::TargetKind, mission::MissionType};
    let Some(entity) = entities.get(actor) else {
        return false;
    };
    match entity.mission.effective().known() {
        Some(MissionType::Guard) => true,
        Some(MissionType::Attack) => entity
            .attack_target
            .target()
            .is_some_and(|target| matches!(target, TargetKind::Cell(..))),
        Some(MissionType::AreaGuard) => entity
            .attack_target
            .target()
            .is_none_or(|target| matches!(target, TargetKind::Cell(..))),
        _ => false,
    }
}

impl Simulation {

    pub(crate) fn planning_enter_idle(
        &mut self,
        actor: u64,
        rules: &crate::rules::ruleset::RuleSet,
        aircraft_arrival: bool,
    ) -> bool {
        planning_enter_idle(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            self.resolved_terrain.as_ref(),
            &mut self.planning,
            actor,
            rules,
            aircraft_arrival,
        )
    }
}

pub(crate) fn planning_enter_idle(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &mut crate::sim::world::planning::PlanningState,
    actor: u64,
    rules: &crate::rules::ruleset::RuleSet,
    aircraft_arrival: bool,
) -> bool {
    let Some(entity) = entities.get(actor) else {
        return false;
    };
    let admitted = if entity.category() == crate::map::entities::EntityCategory::Aircraft {
        aircraft_arrival
    } else {
        !entity.is_warping_in()
    };
    admitted
        && planning_start_actor(
            occupancy, entities, interner, session, houses, terrain, planning, actor, rules,
        )
}

pub(crate) fn planning_start_actor(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    planning: &mut crate::sim::world::planning::PlanningState,
    actor: u64,
    rules: &crate::rules::ruleset::RuleSet,
) -> bool {
    let (node_id, mut record) = loop {
        let Some(path) = planning.paths.get(&actor) else {
            return false;
        };
        if path.executing || path.pending == 0 {
            return false;
        }
        let Some(&node_id) = path.nodes.first() else {
            return false;
        };
        let Some(record) = planning
            .nodes
            .get(&node_id)
            .and_then(|node| node.order(actor))
        else {
            return false;
        };
        let sender = record.house_id();
        let owner = command_sender_owner(session, houses, sender);
        if !session.has_custom_control_grants() {
            if owner.is_none() {
                return false;
            }
            break (node_id, record.clone());
        }
        let permitted = owner
            .and_then(|owner| {
                resolve_command_grant_source(interner, session, houses, owner.into(), sender)
            })
            .is_some_and(|source| {
                planning_command_actor_allowed(&*entities, interner, session, houses, source, actor)
            });
        if permitted {
            break (node_id, record.clone());
        }

        let path = planning
            .paths
            .get_mut(&actor)
            .expect("the actor's path read above");
        path.remove_occurrence(0);
        if path.nodes.is_empty() {
            release_planning_charge(&*entities, session, houses, planning, actor);
        }
        planning.remove_member(node_id, actor);
    };

    let _ = mission_queue_exact(
        occupancy,
        entities,
        interner,
        houses,
        terrain,
        session.binary_frame(),
        actor,
        crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Deliberate),
        1,
        session.binary_frame(),
        &crate::sim::mission::authority::LiveReadyInputProvider { rules },
    );
    record.payload_mut()[MEGAMISSION_PLANNING_OFFSET] = 2;

    let path = planning
        .paths
        .get_mut(&actor)
        .expect("the actor's path read above");
    let keep_member = path.loop_start == Some(0);
    path.consume();
    path.current = Some(record.clone());
    path.executing = true;
    if path.nodes.is_empty() {
        release_planning_charge(&*entities, session, houses, planning, actor);
    }

    if !keep_member {
        planning.remove_member(node_id, actor);
    }

    planning.pending_publication.push(record);
    true
}

impl Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub fn publish_planning_commands_for_test(&mut self) {
        publish_planning_commands_for_test(
            &self.session,
            &mut self.pending_commands,
            &self.local_commands,
            &self.dispatch_reserved_slots,
            &mut self.frame_command_admissions,
            &mut self.planning,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn publish_planning_commands_for_test(
    session: &ScenarioSession,
    pending_commands: &mut DoList<
        crate::sim::world::queued_command::QueuedCommand,
        { NETWORK_COMMAND_CAPACITY },
    >,
    local_commands: &LocalCommandStage<
        crate::sim::world::queued_command::QueuedCommand,
        { NETWORK_SOURCE_COMMAND_CAPACITY },
    >,
    dispatch_reserved_slots: &NativeCommandOccupancy,
    frame_command_admissions: &mut Vec<CommandEnvelope>,
    planning: &mut crate::sim::world::planning::PlanningState,
) {
    publish_planning_commands(
        session,
        pending_commands,
        local_commands,
        dispatch_reserved_slots,
        frame_command_admissions,
        planning,
    );
}

pub(super) fn publish_planning_commands(
    session: &ScenarioSession,
    pending_commands: &mut DoList<
        crate::sim::world::queued_command::QueuedCommand,
        { NETWORK_COMMAND_CAPACITY },
    >,
    local_commands: &LocalCommandStage<
        crate::sim::world::queued_command::QueuedCommand,
        { NETWORK_SOURCE_COMMAND_CAPACITY },
    >,
    dispatch_reserved_slots: &NativeCommandOccupancy,
    frame_command_admissions: &mut Vec<CommandEnvelope>,
    planning: &mut crate::sim::world::planning::PlanningState,
) {
    let frame = session.generated_event_frame() as i32;
    while let Some(mut record) = planning.pending_publication.pop() {
        record.set_frame_stamp(frame);
        admit_queued_command(
            session,
            pending_commands,
            local_commands,
            dispatch_reserved_slots,
            frame_command_admissions,
            super::queued_command::QueuedCommand::from_envelope(CommandEnvelope::synchronized(
                record,
                session.tick().saturating_add(2),
            )),

            false,
            crate::sim::command_queue::DoListInsertion::Front,
        );
    }
}

pub(super) fn planning_dispatch_record(record: &CommandRecord) -> bool {
    MegaMissionRecord::planning_flag(record) == Some(2)
}

fn valid_planning_record(record: &CommandRecord, actor: u64, flag: u8) -> bool {
    MegaMissionRecord::decode_planned(record).is_some_and(|(order, planned)| {
        planned == flag && u64::try_from(order.source_id) == Ok(actor)
    })
}

fn planning_badge(record: &CommandRecord) -> Option<PlanningBadgeKind> {
    match record.payload()[MEGAMISSION_ACTION_OFFSET] {
        11 => Some(PlanningBadgeKind::AreaGuard),
        29 => Some(PlanningBadgeKind::AttackMove),
        _ => None,
    }
}

fn planning_record_target(record: &CommandRecord) -> Option<MegaMissionTarget> {
    [
        MEGAMISSION_SECONDARY_VALUE_OFFSET,
        MEGAMISSION_AUXILIARY_VALUE_OFFSET,
        MEGAMISSION_DESTINATION_VALUE_OFFSET,
    ]
    .into_iter()
    .find_map(|offset| {
        read_target(record, offset).filter(|target| *target != MegaMissionTarget::Null)
    })
}

fn planning_continual(mission: u8, kind: u8) -> bool {
    matches!(mission, 1 | 11)
        && (kind == CELL_TARGET_KIND || (mission == 11 && kind == NULL_TARGET_KIND))
}

fn coord_cell(coord: DriveCoord) -> Option<(u16, u16)> {
    Some((
        u16::try_from(coord.x / 256).ok()?,
        u16::try_from(coord.y / 256).ok()?,
    ))
}

pub(super) fn planning_record_actor(record: &CommandRecord) -> Option<u64> {
    match record.opcode() {
        0x2a => match read_target(record, 0)? {
            MegaMissionTarget::Object { id } => u64::try_from(id).ok(),
            _ => None,
        },
        MEGAMISSION_OPCODE => match MegaMissionRecord::decode_planned(record)? {
            (order, 1) => u64::try_from(order.source_id).ok(),
            _ => None,
        },
        _ => None,
    }
}

fn read_target(record: &CommandRecord, offset: usize) -> Option<MegaMissionTarget> {
    let payload = record.payload();
    MegaMissionTarget::from_token(
        i32::from_le_bytes(payload.get(offset..offset + 4)?.try_into().ok()?),
        *payload.get(offset + 4)?,
    )
}

#[cfg(all(test, tests_sim_world_p_s))]
#[path = "planning_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_world_p_s))]
#[path = "planning_mission_tests.rs"]
mod mission_tests;

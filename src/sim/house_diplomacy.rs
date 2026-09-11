use std::collections::BTreeSet;
use std::sync::{Arc, OnceLock};

use crate::map::houses::{
    HouseAllianceMap, HouseRoster, is_allied_with, normalize_house_name, with_house_key,
};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::TargetKind;
use crate::sim::combat::combat_weapon::is_ally_by_object;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_strategy::update_anger_nodes;
use crate::sim::house_threat::rebuild_house_spatial_threat;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::pathfinding::PathGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::touch_log::live_read_check_enabled;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::vision::RevealViewers;
use crate::sim::world::FrameChannel;
use crate::sim::world::LogicVector;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::admit_alliance_sight;
use crate::sim::world::close_alliance_walks;
use crate::sim::world::house_type_is_civilian;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::local_player_defeated;
use crate::sim::world::network_ai_alone;
use crate::sim::world::open_alliance_walks;
use crate::sim::world::release_alliance_sight;
use crate::sim::world::{FrameEffects, ParanoidMaps, Simulation};

pub(crate) enum HouseAllianceAdmission<'a> {
    ScenarioInitialization { roster: &'a HouseRoster },
    Admitted(HouseAllianceMap),
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct HouseAlliances {
    #[serde(serialize_with = "save_graph", deserialize_with = "load_graph")]
    graph: Arc<HouseAllianceMap>,
    #[serde(skip)]
    matrix: OnceLock<Option<Arc<AllyMatrix>>>,
}

fn save_graph<S: serde::Serializer>(
    graph: &Arc<HouseAllianceMap>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serde::Serialize::serialize(&**graph, serializer)
}

fn load_graph<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Arc<HouseAllianceMap>, D::Error> {
    <HouseAllianceMap as serde::Deserialize>::deserialize(deserializer).map(Arc::new)
}

impl std::fmt::Debug for HouseAlliances {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("HouseAlliances").field(&self.graph).finish()
    }
}

impl PartialEq for HouseAlliances {
    fn eq(&self, other: &Self) -> bool {
        self.graph == other.graph
    }
}

impl Eq for HouseAlliances {}

impl HouseAlliances {

    pub(crate) fn detached(&self, from: &StringInterner, to: &StringInterner) -> Self {
        let matrix = OnceLock::new();
        if let Some(built) = self
            .matrix
            .get()
            .and_then(Option::as_deref)
            .filter(|built| built.interner == from.serial())
        {
            let copied = AllyMatrix {
                interner: to.serial(),
                ..built.clone()
            };
            let _ = matrix.set(Some(Arc::new(copied)));
        }
        Self {
            graph: Arc::new((*self.graph).clone()),
            matrix,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn new(graph: HouseAllianceMap) -> Self {
        Self {
            graph: Arc::new(graph),
            matrix: OnceLock::new(),
        }
    }

    pub fn as_map(&self) -> &HouseAllianceMap {
        &self.graph
    }

    pub fn is_allied(
        &self,
        interner: &StringInterner,
        asker: InternedId,
        other: InternedId,
    ) -> bool {
        self.allied_to(interner, other)(asker)
    }

    pub(crate) fn allied_to<'a>(
        &'a self,
        interner: &'a StringInterner,
        other: InternedId,
    ) -> impl Fn(InternedId) -> bool + 'a {
        let other_bit = self
            .matrix(interner)
            .and_then(|matrix| Some((matrix, row_bit(matrix.row(other)?))));
        move |asker| {

            if asker == other {
                return true;
            }
            let Some(allied) = other_bit.and_then(|(matrix, bit)| matrix.holds_bit(asker, bit))
            else {
                return self.by_name(interner, asker, other);
            };
            debug_assert!(
                !live_read_check_enabled() || allied == self.by_name(interner, asker, other),
                "ally matrix differs from the graph: {} -> {}",
                interner.resolve(asker),
                interner.resolve(other),
            );
            allied
        }
    }

    fn by_name(&self, interner: &StringInterner, asker: InternedId, other: InternedId) -> bool {
        is_allied_with(
            &self.graph,
            interner.resolve(asker),
            interner.resolve(other),
        )
    }

    fn matrix(&self, interner: &StringInterner) -> Option<&AllyMatrix> {
        self.matrix
            .get_or_init(|| AllyMatrix::build(&self.graph, interner).map(Arc::new))
            .as_deref()
            .filter(|matrix| matrix.interner == interner.serial())
    }

    fn replace(&mut self, alliances: HouseAllianceMap) {
        self.graph = Arc::new(alliances);
        self.matrix = OnceLock::new();
    }

    fn set_ally_bit(&mut self, owner_key: String, other_key: String, allied: bool) {
        let kept = self.matrix.get_mut().is_none_or(|built| {
            built
                .as_mut()
                .is_some_and(|matrix| Arc::make_mut(matrix).set(&owner_key, &other_key, allied))
        });
        if !kept {
            self.matrix = OnceLock::new();
        }
        let allies = Arc::make_mut(&mut self.graph).entry(owner_key).or_default();
        if allied {
            allies.insert(other_key);
        } else {
            allies.remove(&other_key);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn as_map_mut_for_test(&mut self) -> &mut HouseAllianceMap {
        self.matrix = OnceLock::new();
        Arc::make_mut(&mut self.graph)
    }
}

#[derive(Debug, Clone)]
struct AllyMatrix {

    interner: u64,

    names: Vec<String>,

    rows: Vec<u16>,

    words: usize,

    allies: Vec<u64>,
}

const MAX_MATRIX_ROWS: usize = 4096;
const _: () = assert!(MAX_MATRIX_ROWS < NO_ROW as usize);

const NO_ROW: u16 = u16::MAX;

fn row_bit(row: u16) -> (usize, u64) {
    if row == NO_ROW {
        return (0, 0);
    }
    (usize::from(row) / 64, 1 << (row % 64))
}

impl AllyMatrix {
    fn build(graph: &HouseAllianceMap, interner: &StringInterner) -> Option<Self> {
        let names: BTreeSet<&String> = graph
            .iter()
            .filter(|(_, allies)| !allies.is_empty())
            .flat_map(|(house, allies)| std::iter::once(house).chain(allies))
            .collect();
        if names.len() > MAX_MATRIX_ROWS {
            return None;
        }
        let words = names.len().div_ceil(64);
        let mut matrix = Self {
            interner: interner.serial(),
            allies: vec![0; names.len() * words],
            names: names.into_iter().cloned().collect(),
            rows: Vec::new(),
            words,
        };
        matrix.rows = (0..interner.len() as u32)
            .map(|index| {
                let name = interner.resolve(InternedId::from_index(index));
                with_house_key(name, |key| matrix.name_row(key)).unwrap_or(NO_ROW)
            })
            .collect();
        for (house, allies) in graph {
            for ally in allies {
                matrix.set(house, ally, true);
            }
        }
        if live_read_check_enabled() {
            let housed: Vec<_> = (0..matrix.rows.len() as u32)
                .map(InternedId::from_index)
                .filter(|&id| matrix.row(id) != Some(NO_ROW))
                .collect();
            for &asker in &housed {
                for &other in &housed {
                    assert_eq!(
                        asker == other || matrix.holds(asker, other) == Some(true),
                        is_allied_with(graph, interner.resolve(asker), interner.resolve(other)),
                        "ally matrix built unlike the graph: {} -> {}",
                        interner.resolve(asker),
                        interner.resolve(other),
                    );
                }
            }
        }
        Some(matrix)
    }

    fn name_row(&self, name: &str) -> Option<u16> {
        self.names
            .binary_search_by(|probe| probe.as_str().cmp(name))
            .ok()
            .map(|row| row as u16)
    }

    fn row(&self, id: InternedId) -> Option<u16> {
        self.rows.get(id.index() as usize).copied()
    }

    fn holds(&self, asker: InternedId, other: InternedId) -> Option<bool> {
        let bit = row_bit(self.row(other)?);
        self.holds_bit(asker, bit)
    }

    fn holds_bit(&self, asker: InternedId, (word, mask): (usize, u64)) -> Option<bool> {
        let row = self.row(asker)?;
        let allies = if row == NO_ROW {
            0
        } else {
            self.allies[usize::from(row) * self.words + word]
        };
        Some(allies & mask != 0)
    }

    fn set(&mut self, owner: &str, other: &str, allied: bool) -> bool {
        let (Some(owner), Some(other)) = (self.name_row(owner), self.name_row(other)) else {
            return !allied;
        };
        let (word, mask) = row_bit(other);
        let allies = &mut self.allies[usize::from(owner) * self.words + word];
        if allied {
            *allies |= mask;
        } else {
            *allies &= !mask;
        }
        true
    }
}

impl Simulation {

    pub(crate) fn install_house_alliances(
        &mut self,
        admission: HouseAllianceAdmission<'_>,
        rules: &RuleSet,
    ) {
        install_house_alliances(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &mut self.terrain_objects,
            &self.session,
            &mut self.fog,
            &mut self.house_alliances,
            &mut self.houses,
            &mut self.reveal_viewers,
            &self.path_grid,
            &self.resolved_terrain,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            admission,
            rules,
        )
    }
}

pub(crate) fn install_house_alliances(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    session: &ScenarioSession,
    fog: &mut FogState,
    house_alliances: &mut crate::sim::house_diplomacy::HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    admission: HouseAllianceAdmission<'_>,
    rules: &RuleSet,
) {
    let alliances = match admission {
        HouseAllianceAdmission::Admitted(alliances) => alliances,
        HouseAllianceAdmission::ScenarioInitialization { roster } => {
            assert!(
                substrate.entities.is_empty() && terrain_objects.objects().is_empty(),
                "ScenarioInit diplomacy precedes map objects"
            );
            assert!(
                session.uses_campaign_world(),
                "this ScenarioInit admission is the campaign map-read family"
            );
            assert_eq!(
                roster.houses.len(),
                houses.order().len(),
                "House ReadScenarioINI follows complete House construction"
            );
            roster.alliance_map()
        }
    };
    let changed: Vec<_> = houses
        .order()
        .iter()
        .copied()
        .filter(|owner| {
            let key = normalize_house_name(interner.resolve(*owner));
            house_alliances
                .as_map()
                .get(&key)
                .into_iter()
                .flatten()
                .ne(alliances.get(&key).into_iter().flatten())
        })
        .collect();

    let sight_changed = !changed.is_empty();
    let mut context = crate::sim::world::UninitContext::new(rules);
    if sight_changed {
        release_alliance_sight(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            session,
            fog,
            &*house_alliances,
            houses,
            &*reveal_viewers,
            path_grid_slot,
            resolved_terrain,
            dirty_cells,
            power_states,
            triggers,
            context.reborrow(),
        );
    }
    house_alliances.replace(alliances);
    reveal_viewers.forget();
    for owner in changed {
        rebuild_house_spatial_threat(
            &substrate.entities,
            interner,
            session,
            &*house_alliances,
            &mut *houses,
            resolved_terrain.as_ref(),
            owner,
            rules,
        );
    }
    if sight_changed {
        admit_alliance_sight(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            session,
            fog,
            &*house_alliances,
            houses,
            &*reveal_viewers,
            path_grid_slot,
            resolved_terrain,
            dirty_cells,
            power_states,
            triggers,
            context,
        );
    }
}

impl Simulation {

    pub(crate) fn computer_paranoid(
        &mut self,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {

        if !self.session.rule_policy().paranoid_ignores_allies_allowed()
            && !rules.general.allies_allowed
        {
            return;
        }

        if rules.general.ai_nearest_enemy {
            return;
        }

        if self.session.computer_slot_has_team() {
            return;
        }

        if network_ai_alone(&self.session, &self.houses) {
            return;
        }

        let mut maps = ParanoidMaps::default();

        let mut index = 0;
        while index < self.houses.order().len() {
            let owner = self.houses.order()[index];
            index += 1;
            if !self.houses.get(&owner).is_some_and(|house| {
                !house.is_defeated() && !house.is_controlled_by_human(self.session.rule_policy())
            }) {
                continue;
            }
            let mut peer_index = 0;
            while peer_index < self.houses.order().len() {
                let other = self.houses.order()[peer_index];
                peer_index += 1;
                let Some(peer) = self.houses.get(&other).filter(|peer| !peer.is_defeated()) else {
                    continue;
                };

                let maps = Some(&mut maps);
                if peer.is_controlled_by_human(self.session.rule_policy()) {
                    make_enemy_with(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        self.object_placement_scope_depth(),
                        &mut self.substrate,
                        &self.interner,
                        &self.session,
                        &mut self.fog,
                        &mut self.house_alliances,
                        &mut self.sound_events,
                        &self.projectiles,
                        &self.team_script_vm,
                        &mut self.houses,
                        &mut self.reveal_viewers,
                        &self.path_grid,
                        &self.resolved_terrain,
                        &self.shared_cell_dummy,
                        &mut self.dirty_cells,
                        &mut self.power_states,
                        &self.trigger_runtime,
                        owner,
                        other,
                        rules,
                        effects,
                        false,
                        maps,
                    );
                } else {
                    self.make_ally_with(owner, other, rules, registry, effects, false, maps);
                }
            }
        }
    }

    pub(crate) fn apply_squad_alliances(
        &mut self,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
    ) {
        if self.session.game_mode() != crate::sim::scenario_session::ScenarioGameMode::Jol {
            return;
        }
        self.session.set_fixed_alliance(false);
        let lists = self.session.jol_squad_lists().clone();
        if lists.iter().any(Vec::is_empty) {
            return;
        }
        for list in &lists {
            let mut group = Vec::with_capacity(list.len());
            for name in list {
                for owner in self.houses.order() {
                    let house = &self.houses[owner];
                    if house.is_human()
                        && house.native_scenario_name().is_some_and(|house_name| {
                            crate::util::native_string::crt_strcmpi(house_name, name).is_eq()
                        })
                    {
                        group.push(*owner);
                    }
                }
            }
            if group.len() > 1 {
                for &owner in &group {
                    for &other in &group {
                        if owner != other {
                            self.make_ally(
                                owner,
                                other,
                                rules,
                                registry,
                                &mut FrameEffects::default(),
                                false,
                            );
                        }
                    }
                }
            }
        }
        self.session.set_fixed_alliance(true);
    }

    pub(crate) fn make_ally(
        &mut self,
        owner: InternedId,
        other: InternedId,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
        announce: bool,
    ) {
        self.make_ally_with(owner, other, rules, registry, effects, announce, None);
    }

    fn make_ally_with(
        &mut self,
        owner: InternedId,
        other: InternedId,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
        announce: bool,
        mut paranoid: Option<&mut ParanoidMaps>,
    ) {

        if !can_ally(
            self.object_placement_scope_depth(),
            &self.interner,
            &self.session,
            &self.house_alliances,
            &self.houses,
            owner,
            other,
            rules,
        ) {
            return;
        }
        let mut context = crate::sim::world::UninitContext::new(rules).with_effects(effects);

        let quiet = paranoid.is_some()
            && !self
                .houses
                .get(&owner)
                .is_some_and(|house| house.is_controlled_by_human(self.session.rule_policy()))
            && !may_drop_targets(&self.substrate.logic, &self.substrate.entities, owner);
        let edge_maps = maps_keyed_like(&self.interner, &self.houses, other);
        let walks = open_alliance_walks(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &mut self.fog,
            &self.house_alliances,
            &mut self.houses,
            &self.reveal_viewers,
            &self.path_grid,
            &self.resolved_terrain,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            paranoid.as_deref_mut(),
            edge_maps,
            quiet,
            context.reborrow(),
        );

        Self::set_ally_bit(
            &self.interner,
            &mut self.house_alliances,
            &mut self.reveal_viewers,
            owner,
            other,
            true,
        );
        rebuild_house_spatial_threat(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.house_alliances,
            &mut self.houses,
            self.resolved_terrain.as_ref(),
            owner,
            rules,
        );

        let anger = self
            .houses
            .get(&owner)
            .and_then(|house| house.grudge_scores().get(&other).copied())
            .unwrap_or(0);
        update_anger_nodes(
            &mut self.houses,
            &self.house_alliances,
            &self.interner,
            owner,
            other,
            anger.wrapping_neg(),
            self.session.rule_policy(),
            rules.ares_form(),
            rules.general.ai_nearest_enemy,
        );
        if let Some(house) = self.houses.get_mut(&owner)
            && house.enemy_house() == Some(other)
        {
            house.forget_enemy();
        }
        'live: {
            if self.object_placement_scope_active() {

                break 'live;
            }

            if self.session.rule_policy().permits_paranoid_reactions()
                && rules.general.paranoid
                && self
                    .houses
                    .get(&owner)
                    .is_some_and(|house| house.is_human())
                && self
                    .houses
                    .get(&other)
                    .is_some_and(|house| !house.multiplay_passive())
            {
                self.computer_paranoid(rules, registry, context.effects());
            }

            for id in self.logic_order().to_vec() {
                let Some(entity) = self.substrate.entities.get(id) else {
                    continue;
                };
                if entity.owner() != owner || !entity.is_ai_alive() || entity.lifecycle.in_limbo() {
                    continue;
                }
                let Some(TargetKind::Entity(target)) = entity.attack_target.target() else {
                    continue;
                };
                if let Some(target_owner) = self.substrate.entities.get(target).map(|t| t.owner())
                    && is_ally_by_object(
                        Some(&self.house_alliances),
                        &self.interner,
                        owner,
                        target_owner,
                    )
                {
                    let _ = self.assign_target_represented(id, None, rules, context.effects());
                }
            }
            announce_alliance(
                &self.interner,
                &self.session,
                &self.house_alliances,
                &mut self.sound_events,
                &self.houses,
                owner,
                other,
                true,
                announce,
            );
        }

        close_alliance_walks(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &mut self.fog,
            &self.house_alliances,
            &self.projectiles,
            &self.team_script_vm,
            &mut self.houses,
            &self.reveal_viewers,
            &self.path_grid,
            &self.resolved_terrain,
            &self.shared_cell_dummy,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            walks,
            paranoid,
            context,
        );
    }
}

fn may_drop_targets(logic: &LogicVector, entities: &EntityStore, owner: InternedId) -> bool {
    logic.as_slice().iter().any(|&id| {
        entities.get(id).is_some_and(|entity| {
            entity.owner() == owner
                && entity.is_ai_alive()
                && !entity.lifecycle.in_limbo()
                && matches!(entity.attack_target.target(), Some(TargetKind::Entity(_)))
        })
    })
}

fn maps_keyed_like(
    interner: &StringInterner,
    houses: &Houses,
    house: InternedId,
) -> BTreeSet<InternedId> {
    let key = normalize_house_name(interner.resolve(house));
    houses
        .order()
        .iter()
        .copied()
        .filter(|&peer| normalize_house_name(interner.resolve(peer)) == key)
        .collect()
}

pub(crate) fn make_enemy(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &mut crate::sim::house_diplomacy::HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &ProjectileStore,
    teams: &TeamScriptVm,
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    owner: InternedId,
    other: InternedId,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
    announce: bool,
) {
    make_enemy_with(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        alliances,
        sounds,
        projectiles,
        teams,
        houses,
        reveal_viewers,
        path_grid_slot,
        resolved_terrain,
        shared_cell_dummy,
        dirty_cells,
        power_states,
        triggers,
        owner,
        other,
        rules,
        effects,
        announce,
        None,
    );
}

fn make_enemy_with(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &mut crate::sim::house_diplomacy::HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &ProjectileStore,
    teams: &TeamScriptVm,
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    owner: InternedId,
    other: InternedId,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
    announce: bool,
    mut paranoid: Option<&mut ParanoidMaps>,
) {

    let (Some(house), Some(other_house)) = (houses.get(&owner), houses.get(&other)) else {
        return;
    };

    if !session.rule_policy().uses_campaign_diplomacy()
        && (other_house.multiplay_passive() || house.multiplay_passive())
    {
        return;
    }
    let mut context = crate::sim::world::UninitContext::new(rules).with_effects(effects);

    let mut edge_maps = BTreeSet::new();
    if is_ally_by_object(Some(&*alliances), interner, owner, other) {
        edge_maps = maps_keyed_like(interner, &*houses, other);
        edge_maps.extend(maps_keyed_like(interner, &*houses, owner));
    }
    let walks = open_alliance_walks(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        &*alliances,
        houses,
        &*reveal_viewers,
        path_grid_slot,
        resolved_terrain,
        dirty_cells,
        power_states,
        triggers,
        paranoid.as_deref_mut(),
        edge_maps,
        true,
        context.reborrow(),
    );

    update_anger_nodes(
        &mut *houses,
        &*alliances,
        interner,
        owner,
        other,
        1,
        session.rule_policy(),
        rules.ares_form(),
        rules.general.ai_nearest_enemy,
    );

    if is_ally_by_object(Some(&*alliances), interner, owner, other) {
        Simulation::set_ally_bit(
            interner,
            &mut *alliances,
            &mut *reveal_viewers,
            owner,
            other,
            false,
        );
        rebuild_house_spatial_threat(
            &substrate.entities,
            interner,
            session,
            &*alliances,
            &mut *houses,
            resolved_terrain.as_ref(),
            owner,
            rules,
        );

        let both = is_ally_by_object(Some(&*alliances), interner, other, owner);
        if both {
            Simulation::set_ally_bit(
                interner,
                &mut *alliances,
                &mut *reveal_viewers,
                other,
                owner,
                false,
            );
            rebuild_house_spatial_threat(
                &substrate.entities,
                interner,
                session,
                &*alliances,
                &mut *houses,
                resolved_terrain.as_ref(),
                other,
                rules,
            );
            update_anger_nodes(
                &mut *houses,
                &*alliances,
                interner,
                other,
                other,
                1,
                session.rule_policy(),
                rules.ares_form(),
                rules.general.ai_nearest_enemy,
            );
        }
        if !object_placement_scope_active(object_placement_scope_depth) {
            announce_alliance(
                interner,
                session,
                &*alliances,
                &mut *sounds,
                &*houses,
                owner,
                other,
                false,
                announce && both,
            );
        }
    }

    close_alliance_walks(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        &*alliances,
        projectiles,
        teams,
        houses,
        &*reveal_viewers,
        path_grid_slot,
        resolved_terrain,
        shared_cell_dummy,
        dirty_cells,
        power_states,
        triggers,
        walks,
        paranoid,
        context,
    );
}

fn announce_alliance(
    interner: &StringInterner,
    session: &ScenarioSession,
    alliances: &crate::sim::house_diplomacy::HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    owner: InternedId,
    other: InternedId,
    formed: bool,
    voice: bool,
) {
    let uses_match_diplomacy = !session.rule_policy().uses_campaign_diplomacy();
    let human = houses
        .get(&owner)
        .is_some_and(|house| house.is_controlled_by_human(session.rule_policy()));
    let passive_target = houses
        .get(&other)
        .is_some_and(|house| house.multiplay_passive());
    let line = uses_match_diplomacy && human && (!formed || !passive_target);
    let local = session.current_house();
    let allied = |asker, house| is_ally_by_object(Some(alliances), interner, asker, house);

    let eva = match (voice && line, formed, local) {
        (false, _, _) | (_, _, None) => None,

        (true, true, Some(local)) if allied(other, owner) => {
            if local_player_defeated(session, houses) {
                None
            } else if allied(local, other) && allied(local, owner) {
                Some(crate::sim::world::AllianceEva::Formed)
            } else {
                Some(crate::sim::world::AllianceEva::EnemyFormed)
            }
        }

        (true, true, Some(local)) if local == owner => {
            Some(crate::sim::world::AllianceEva::Requesting)
        }
        (true, true, Some(local)) if local == other => {
            Some(crate::sim::world::AllianceEva::Requested)
        }
        (true, true, _) => None,

        (true, false, Some(local)) if local == owner || local == other => {
            Some(crate::sim::world::AllianceEva::Broken)
        }
        (true, false, _) => None,
    };
    if line || eva.is_some() {
        sounds.emit(crate::sim::world::SimSoundEvent::AllianceChanged {
            owner,
            other,
            formed,
            line,
            eva,
        });
    }
}

fn can_ally(
    object_placement_scope_depth: u32,
    interner: &StringInterner,
    session: &ScenarioSession,
    alliances: &crate::sim::house_diplomacy::HouseAlliances,
    houses: &Houses,
    owner: InternedId,
    other: InternedId,
    rules: &RuleSet,
) -> bool {

    if is_ally_by_object(Some(alliances), interner, owner, other) {
        return false;
    }
    let (Some(house), Some(_)) = (houses.get(&owner), houses.get(&other)) else {
        return false;
    };

    if !session.rule_policy().uses_campaign_diplomacy()
        && house_type_is_civilian(interner, houses, other, rules)
    {
        return false;
    }
    if object_placement_scope_active(object_placement_scope_depth) {

        return true;
    }

    if house.is_defeated() {
        return false;
    }

    let mut live = 0;
    let mut friends = 1;
    for &peer in houses.order() {
        if !houses
            .get(&peer)
            .is_some_and(|peer| !peer.is_defeated() && !peer.multiplay_passive())
        {
            continue;
        }
        live += 1;
        if is_ally_by_object(Some(alliances), interner, owner, peer) {
            friends += 1;
        }
    }
    live != friends
}

impl Simulation {

    fn set_ally_bit(
        interner: &StringInterner,
        house_alliances: &mut HouseAlliances,
        reveal_viewers: &mut RevealViewers,
        owner: InternedId,
        other: InternedId,
        allied: bool,
    ) {
        let owner_key = normalize_house_name(interner.resolve(owner));
        let other_key = normalize_house_name(interner.resolve(other));
        house_alliances.set_ally_bit(owner_key, other_key, allied);
        reveal_viewers.forget();
    }
}

#[cfg(all(test, tests_sim_h_o))]
#[path = "house_diplomacy_tests.rs"]
mod tests;

use std::hash::{Hash, Hasher};

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::object_type::{FactoryType, ObjectCategory, ObjectType};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::rule_policy::AiBasePolicy;
use crate::rules::ruleset::RuleSet;
use crate::sim::ai_base_site::{SiteKey, find_base_building_site, reserved_near};
use crate::sim::ai_unit_choice::{self, UnitChoiceKind};
use crate::sim::base_plan::{BasePlanNode, pack_base_plan_cell, unpack_base_plan_cell};
use crate::sim::build_site::{Flush, can_place_building_at, flush_for_placement};
use crate::sim::cell_rect::CellReservationGrid;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::{PowerState, PowerStates};
use crate::sim::production::ProductionState;
use crate::sim::production::find_factory;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::slave_manager::slave_manager_hand_off;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::cell_overlay;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::terrain_cell_level;
use crate::sim::world::{PlacementEvidence, Simulation};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HouseAiProduction {

    mode: i32,

    building_choice: i32,

    naval_allowed: bool,

    #[serde(default)]
    parallel_reservations: [i32; 5],

    #[serde(default)]
    parallel_factories: [Option<u64>; 5],
}

impl Default for HouseAiProduction {

    fn default() -> Self {
        Self {
            mode: 0,
            building_choice: -1,
            naval_allowed: true,
            parallel_reservations: [0; 5],
            parallel_factories: [None; 5],
        }
    }
}

impl Hash for HouseAiProduction {
    fn hash<H: Hasher>(&self, hasher: &mut H) {

        self.mode.hash(hasher);
        self.building_choice.hash(hasher);
        self.naval_allowed.hash(hasher);
        if self.parallel_reservations != [0; 5] {
            b"npse-parallel-reservations-v1".hash(hasher);
            self.parallel_reservations.hash(hasher);
        }

        if self.parallel_factories != [None; 5] {
            b"phobos-parallel-ai-factories-v1".hash(hasher);
            self.parallel_factories.hash(hasher);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AiFactorySlot {
    Building,
    Infantry,
    Vehicle,
    Navy,
    Aircraft,
}

impl AiFactorySlot {
    const fn index(self) -> usize {
        match self {
            Self::Building => 0,
            Self::Infantry => 1,
            Self::Vehicle => 2,
            Self::Navy => 3,
            Self::Aircraft => 4,
        }
    }

    pub(crate) const fn for_producer(factory_rtti: i32, naval: bool) -> Option<Self> {
        match factory_rtti {
            7 => Some(Self::Building),
            16 => Some(Self::Infantry),
            40 => Some(if naval { Self::Navy } else { Self::Vehicle }),
            3 => Some(Self::Aircraft),
            _ => None,
        }
    }

    pub(crate) const fn for_product(category: ObjectCategory, naval: bool) -> Self {
        match category {
            ObjectCategory::Building => Self::Building,
            ObjectCategory::Infantry => Self::Infantry,
            ObjectCategory::Vehicle => {
                if naval {
                    Self::Navy
                } else {
                    Self::Vehicle
                }
            }
            ObjectCategory::Aircraft => Self::Aircraft,
        }
    }
}

impl HouseAiProduction {
    fn parallel_slot_mut(&mut self, category: ObjectCategory, naval: bool) -> &mut i32 {
        let index = match category {
            ObjectCategory::Aircraft => 0,
            ObjectCategory::Vehicle => {
                if naval {
                    2
                } else {
                    1
                }
            }
            ObjectCategory::Infantry => 3,
            ObjectCategory::Building => 4,
        };
        &mut self.parallel_reservations[index]
    }

    pub(crate) fn reserve_parallel(&mut self, category: ObjectCategory, naval: bool) -> bool {
        let counter = self.parallel_slot_mut(category, naval);
        if *counter > 0 {
            return false;
        }
        *counter = counter.wrapping_add(1);
        true
    }

    pub(crate) fn release_parallel(&mut self, category: ObjectCategory, naval: bool) {
        let counter = self.parallel_slot_mut(category, naval);
        *counter = counter.wrapping_sub(1).max(0);
    }

    pub(crate) fn parallel_factory(&self, slot: AiFactorySlot) -> Option<u64> {
        self.parallel_factories[slot.index()]
    }

    pub(crate) fn set_parallel_factory(&mut self, slot: AiFactorySlot, building: Option<u64>) {
        self.parallel_factories[slot.index()] = building;
    }

    pub(crate) fn clear_parallel_factory(&mut self, slot: AiFactorySlot, building: u64) {
        let entry = &mut self.parallel_factories[slot.index()];
        if *entry == Some(building) {
            *entry = None;
        }
    }

    pub(crate) fn forget_parallel_factory(&mut self, building: u64) -> bool {
        let mut named = false;
        for entry in &mut self.parallel_factories {
            if *entry == Some(building) {
                *entry = None;
                named = true;
            }
        }
        named
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn mode(&self) -> i32 {
        self.mode
    }

    pub(crate) const fn building_choice(&self) -> i32 {
        self.building_choice
    }

    pub(crate) fn clear_building_choice(&mut self) {
        self.building_choice = -1;
    }

    pub(crate) fn forbid_naval(&mut self) {
        self.naval_allowed = false;
    }

    pub(crate) fn set_mode(&mut self, mode: i32) {
        self.mode = mode;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_for_test(&mut self, mode: i32, building_choice: i32, naval_allowed: bool) {
        self.mode = mode;
        self.building_choice = building_choice;
        self.naval_allowed = naval_allowed;
    }
}

pub(crate) fn economy_state_machine(
    interner: &StringInterner,
    session: &ScenarioSession,
    scenario_rng: &mut SimRng,
    houses: &mut Houses,
    power_states: &PowerStates,
    rules: &RuleSet,
    owner: InternedId,
    building_exit: bool,
) {
    let policy = session.rule_policy();
    let Some(house) = houses.get(&owner) else {
        return;
    };
    if house.is_controlled_by_human(policy) || !policy.uses_managed_ai_base() {
        return;
    }
    let mode = house.ai_production().mode;
    let money = crate::sim::credit_income::available_money(houses, owner);
    let cutoff = rules.general.ai_alternate_production_credit_cutoff;
    let next = match mode {
        0 => (money < cutoff).then_some(if building_exit { 2 } else { 1 }),
        1 if money >= cutoff => Some(0),
        1 => building_exit.then_some(2),
        2 if money >= cutoff => Some(0),
        2 => {

            let owns_any = |types: &[String]| {
                types.iter().any(|name| {
                    interner.get(name).is_some_and(|id| {
                        house
                            .tracking()
                            .active_count(crate::map::entities::EntityCategory::Structure, id)
                            > 0
                    })
                })
            };
            let (output, drain) = power_states
                .get(&owner)
                .map_or((0, 0), |power| (power.total_output(), power.total_drain()));
            let may_stay = owns_any(&rules.build_barracks_types)
                && owns_any(&rules.build_weapons_types)
                && drain <= output;
            if may_stay && scenario_rng.next_range_i32_inclusive(0, 1) != 0 {
                None
            } else {
                (!building_exit).then_some(1)
            }
        }
        3 => (money > cutoff).then_some(0),

        _ => None,
    };
    if let Some(next) = next
        && let Some(house) = houses.get_mut(&owner)
    {
        house.ai_production_mut().mode = next;
    }
}

pub(crate) fn update_production_choices(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    teams: &TeamScriptVm,
    houses: &mut Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    owner: InternedId,
    registry: Option<&OverlayTypeRegistry>,
) {
    let policy = session.rule_policy();
    let Some(house) = houses.get(&owner) else {
        return;
    };
    if house.is_controlled_by_human(policy) || house.multiplay_passive() {
        return;
    }
    if (session.binary_frame() as i32) % 8 != 0 {
        return;
    }

    let choose_units = |entities: &EntityStore,
                        interner: &StringInterner,
                        type_tech_levels: &TypeTechLevels,
                        production: &ProductionState,
                        session: &ScenarioSession,
                        debug_tools: &DebugTools,
                        rng: &mut SimRng,
                        teams: &TeamScriptVm,
                        houses: &mut Houses,
                        triggers: &TriggerRuntime,
                        kinds: &[UnitChoiceKind]| {
        for &kind in kinds {
            ai_unit_choice::choose(
                entities,
                interner,
                type_tech_levels,
                production,
                session,
                debug_tools,
                &mut *rng,
                teams,
                &mut *houses,
                triggers,
                rules,
                owner,
                kind,
            );

            if rules.npatch() && kind == UnitChoiceKind::Unit {
                ai_unit_choice::choose(
                    entities,
                    interner,
                    type_tech_levels,
                    production,
                    session,
                    debug_tools,
                    &mut *rng,
                    teams,
                    &mut *houses,
                    triggers,
                    rules,
                    owner,
                    UnitChoiceKind::NavalUnit,
                );
            }
        }
    };
    const ALL: [UnitChoiceKind; 3] = [
        UnitChoiceKind::Unit,
        UnitChoiceKind::Infantry,
        UnitChoiceKind::Aircraft,
    ];

    let mode = if session.rule_policy().uses_managed_ai_base() {
        house.ai_production().mode
    } else {
        0
    };
    match mode {
        0 => {
            choose_building(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                substrate,
                interner,
                type_tech_levels,
                production,
                terrain_objects,
                session,
                debug_tools,
                rng,
                houses,
                zone_grid,
                path_grid,
                terrain,
                overlays,
                power_states,
                triggers,
                rules,
                owner,
                registry,
            );
            choose_units(
                &substrate.entities,
                interner,
                type_tech_levels,
                production,
                session,
                debug_tools,
                rng,
                teams,
                houses,
                triggers,
                &ALL,
            );
        }
        1 => {
            choose_building(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                substrate,
                interner,
                type_tech_levels,
                production,
                terrain_objects,
                session,
                debug_tools,
                rng,
                houses,
                zone_grid,
                path_grid,
                terrain,
                overlays,
                power_states,
                triggers,
                rules,
                owner,
                registry,
            );
            let choice = houses
                .get(&owner)
                .map_or(-1, |house| house.ai_production().building_choice);
            let buildable = rules.building_type_at(choice).is_some_and(|ty| {
                find_factory(
                    &substrate.entities,
                    interner,
                    type_tech_levels,
                    production,
                    session,
                    debug_tools,
                    &*houses,
                    triggers,
                    rules,
                    owner,
                    ty,
                    true,
                    true,
                    true,
                )
                .is_some()
            });
            if !buildable {
                choose_units(
                    &substrate.entities,
                    interner,
                    type_tech_levels,
                    production,
                    session,
                    debug_tools,
                    rng,
                    teams,
                    houses,
                    triggers,
                    &ALL,
                );
            }
        }
        2 => {
            choose_units(
                &substrate.entities,
                interner,
                type_tech_levels,
                production,
                session,
                debug_tools,
                rng,
                teams,
                houses,
                triggers,
                &[UnitChoiceKind::Unit],
            );
            if !unit_choice_is_harvester(interner, &*houses, rules, owner) {
                choose_units(
                    &substrate.entities,
                    interner,
                    type_tech_levels,
                    production,
                    session,
                    debug_tools,
                    rng,
                    teams,
                    houses,
                    triggers,
                    &[UnitChoiceKind::Infantry, UnitChoiceKind::Aircraft],
                );
            }
            let Some(choices) = houses.get(&owner).map(|house| house.ai_unit_choices()) else {
                return;
            };
            let none_chosen = ALL.iter().all(|&kind| choices.get(kind) == -1);
            let unbuildable = ALL.iter().any(|&kind| {
                let index = choices.get(kind);
                index != -1
                    && !rules
                        .type_array_at(kind.category(), index)
                        .is_some_and(|ty| {
                            find_factory(
                                &substrate.entities,
                                interner,
                                type_tech_levels,
                                production,
                                session,
                                debug_tools,
                                &*houses,
                                triggers,
                                rules,
                                owner,
                                ty,
                                true,
                                true,
                                true,
                            )
                            .is_some()
                        })
            });
            if none_chosen || unbuildable {
                choose_building(
                    playfield_bounds,
                    playfield_size_height,
                    object_placement_scope_depth,
                    substrate,
                    interner,
                    type_tech_levels,
                    production,
                    terrain_objects,
                    session,
                    debug_tools,
                    rng,
                    houses,
                    zone_grid,
                    path_grid,
                    terrain,
                    overlays,
                    power_states,
                    triggers,
                    rules,
                    owner,
                    registry,
                );
            }
        }
        _ => {}
    }
}

fn unit_choice_is_harvester(
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
) -> bool {
    let Some(house) = houses.get(&owner) else {
        return false;
    };
    let country_bit = rules.country_owner_mask(interner.resolve(house.house_type_id()));
    crate::sim::ai_buildable::first_owner_compatible_harvester(rules, country_bit)
        .and_then(|harvester| rules.type_array_index(ObjectCategory::Vehicle, &harvester.id))
        .is_some_and(|index| index == house.ai_unit_choices().get(UnitChoiceKind::Unit))
}

pub(crate) fn choose_building(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    houses: &mut Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    owner: InternedId,
    registry: Option<&OverlayTypeRegistry>,
) {
    let Some(house) = houses.get(&owner) else {
        return;
    };

    if house.ai_production().building_choice != -1 || house.build_const_order().is_empty() {
        return;
    }
    let naval_allowed = house.ai_production().naval_allowed;
    let Some(mut index) = find_node(
        substrate,
        session,
        &mut *houses,
        overlays,
        rules,
        owner,
        -1,
        registry,
    ) else {
        return;
    };

    let node_type = plan_node(&*houses, owner, index).type_or_control;
    if !naval_allowed && rules.building_type_at(node_type).is_some_and(|ty| ty.naval) {
        remove_node(&mut *houses, owner, index);
        let Some(next) = find_node(
            substrate,
            session,
            &mut *houses,
            overlays,
            rules,
            owner,
            -1,
            registry,
        ) else {
            return;
        };
        index = next;
    }
    let mut node = plan_node(&*houses, owner, index);

    if node.type_or_control == -3 {
        remove_node(&mut *houses, owner, index);
        scan_base_perimeter(
            playfield_bounds,
            &substrate.occupancy,
            interner,
            terrain_objects,
            session,
            &mut *houses,
            terrain,
            overlays,
            rules,
            owner,
        );
        return;
    }
    let wall_tower = rules.building_type_at(node.type_or_control).filter(|ty| {
        rules
            .general
            .building_types
            .wall_tower
            .as_deref()
            .is_some_and(|name| name.eq_ignore_ascii_case(&ty.id))
    });
    if node.type_or_control == -1 || (wall_tower.is_some() && node.packed_cell == 0) {

        let draw = rng.next_range_i32_inclusive(0, 99);
        let percent = houses.get(&owner).map_or(0, |house| {
            house.difficulty_value(&rules.general.ai_pick_wall_defense_percent)
        });
        if draw < percent && build_walls(interner, substrate, &mut *houses, rules, owner, index) {
            if let Some(house) = houses.get_mut(&owner) {
                house.base_plan_mut().remove_equal(node);
            }
            return;
        }
        if !crate::sim::ai_base_defense::choose_next_production(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            &substrate.occupancy,
            &substrate.raw_cell_occupation,
            &substrate.base_reservations,
            &substrate.entities,
            interner,
            type_tech_levels,
            terrain_objects,
            session,
            debug_tools,
            rng,
            houses,
            zone_grid,
            path_grid,
            terrain,
            overlays,
            rules,
            owner,
            index,
        ) {

            if wall_tower.is_some() {
                remove_node(&mut *houses, owner, index);
            }
            remove_node(&mut *houses, owner, index);
            return;
        }

        node = plan_node(&*houses, owner, index);
    }
    if node.type_or_control == -2 {
        return;
    }
    let Some(ty) = rules.building_type_at(node.type_or_control) else {
        return;
    };
    if let Some(plant) = power_plant_to_splice(
        &substrate.entities,
        interner,
        type_tech_levels,
        production,
        session,
        debug_tools,
        &mut *rng,
        &*houses,
        power_states,
        triggers,
        rules,
        owner,
        ty,
    ) {

        if let Some(house) = houses.get_mut(&owner) {
            house.base_plan_mut().insert(
                index,
                BasePlanNode {
                    type_or_control: plant,
                    packed_cell: 0,
                    filled: false,
                    retry_count: 0,
                },
            );
        }
        return;
    }

    if let Some(house) = houses.get_mut(&owner) {
        house.ai_production_mut().building_choice = node.type_or_control;
    }
}

fn scan_base_perimeter(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &mut Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    owner: InternedId,
) {
    use crate::map::cell_index::NativeCellIdentity;
    use crate::map::resolved_terrain::NativeCellQuery;

    let (Some(house), Some(terrain)) = (houses.get(&owner), resolved_terrain) else {

        return;
    };
    let country = interner.resolve(house.house_type_id());

    let [wall_type, ew_gate, ns_gate] = [
        &rules.concrete_wall_types,
        &rules.ew_gate_types,
        &rules.ns_gate_types,
    ]
    .map(|types| {
        crate::sim::ai_buildable::first_buildable_from_array(
            rules,
            types,
            country,
            house.side_index(),
            session.game_options().super_weapons,
        )
        .and_then(|ty| rules.building_type_index(&ty.id))
    });
    let (x, y, width, height) = house.base_reservation().bounds();
    let grown = (
        x.wrapping_sub(1),
        y.wrapping_sub(1),
        width.wrapping_add(2),
        height.wrapping_add(2),
    );
    let left = grown.0 as i16;
    let top = grown.1 as i16;
    let right = grown.0.wrapping_add(grown.2) as i16;
    let bottom = grown.1.wrapping_add(grown.3).wrapping_sub(1) as i16;
    let cells = NativeCellQuery::canonical(terrain);
    let center = house.base_plan_center();
    let center = cells.lookup((center.0 as i16, center.1 as i16));
    let center_level = i32::from(cells.ground_fields(center).0 as i8);
    let mut nodes = (Vec::new(), Vec::new());

    for (start, end, step, outside, gate_type) in [
        ((left, top), (right, top), (1, 0), (0, -1), ew_gate),
        ((left, bottom), (right, bottom), (1, 0), (0, 1), ew_gate),
        (
            (left, top.wrapping_add(1)),
            (left, bottom),
            (0, 1),
            (-1, 0),
            ns_gate,
        ),
        (
            (right.wrapping_sub(1), top.wrapping_add(1)),
            (right.wrapping_sub(1), bottom),
            (0, 1),
            (1, 0),
            ns_gate,
        ),
    ] {
        let mut cell = start;
        let mut run_start = start;
        let mut run_length = 0;
        let mut soft_breaks = 0;
        while cell != end {

            let current = cells.lookup(cell);
            let outer = cells.lookup((
                cell.0.wrapping_add(outside.0),
                cell.1.wrapping_add(outside.1),
            ));
            let height_clear =
                (i32::from(cells.ground_fields(current).0 as i8) - center_level).abs() <= 2;
            let lands = [cells.land_type(current), cells.land_type(outer)];
            let land_clear = lands.into_iter().all(|land| !matches!(land, 2 | 3 | 8));
            let overlay_clear = cell_overlay(resolved_terrain, overlays, current)
                .overlay_id
                .is_none();
            let building_clear = [current, outer].into_iter().all(|identity| {
                if let NativeCellIdentity::Real(_) = identity {
                    let (x, y) = cells.coord(identity);
                    occupancy
                        .first_building_on_layer(x as u16, y as u16, MovementLayer::Ground)
                        .is_none()
                } else {
                    true
                }
            });
            let terrain_clear = [current, outer].into_iter().all(|identity| {
                if let NativeCellIdentity::Real(_) = identity {
                    let (x, y) = cells.coord(identity);
                    terrain_objects.id_at((x as u16, y as u16)).is_none()
                } else {
                    true
                }
            });
            let slope_clear = cells.ground_fields(current).1 == 0;

            let in_playfield = crate::sim::cell_rect::cell_is_in_playfield_height_aware_in_query(
                (i32::from(cell.0), i32::from(cell.1)),
                playfield_bounds,
                Some(terrain),
                Some(&cells),
            );
            let hard_break =
                !height_clear || !land_clear || !building_clear || !terrain_clear || !in_playfield;
            if !hard_break && overlay_clear && slope_clear {
                if run_length == 0 {
                    run_start = cell;
                }
                run_length += 1;
            } else {

                let gate_allowed = hard_break && soft_breaks == 0;
                if hard_break {
                    soft_breaks = 0;
                } else {
                    soft_breaks += 1;
                }
                if (run_length >= 5 || !gate_allowed)
                    && !append_perimeter_run(
                        &mut nodes,
                        run_start,
                        step,
                        run_length,
                        gate_allowed,
                        (wall_type, gate_type),
                    )
                {
                    return;
                }
                run_length = 0;
            }
            cell = (cell.0.wrapping_add(step.0), cell.1.wrapping_add(step.1));
        }

        if run_length >= 5
            && !append_perimeter_run(
                &mut nodes,
                run_start,
                step,
                run_length,
                true,
                (wall_type, gate_type),
            )
        {
            return;
        }
    }
    let house = houses.get_mut(&owner).expect("retained perimeter owner");

    for node in nodes.0.into_iter().chain(nodes.1) {
        let plan = house.base_plan_mut();
        plan.insert(plan.nodes().len(), node);
    }
    house
        .base_reservation_mut()
        .commit_perimeter_expansion(grown);
}

fn append_perimeter_run(
    nodes: &mut (Vec<BasePlanNode>, Vec<BasePlanNode>),
    mut cell: (i16, i16),
    step: (i16, i16),
    length: i32,
    gate_allowed: bool,
    (wall_type, gate_type): (Option<i32>, Option<i32>),
) -> bool {
    let mut index = 0;
    while index < length {
        let is_gate = gate_allowed && index == length / 2 - 1;
        let Some(type_or_control) = (if is_gate { gate_type } else { wall_type }) else {
            return false;
        };
        let node = BasePlanNode {
            type_or_control,
            packed_cell: pack_base_plan_cell(i32::from(cell.0), i32::from(cell.1)),
            filled: false,
            retry_count: 0,
        };
        let advance = if is_gate {
            nodes.1.push(node);
            3
        } else {
            nodes.0.push(node);
            1
        };
        index += advance;
        cell = (
            cell.0.wrapping_add(step.0.wrapping_mul(advance as i16)),
            cell.1.wrapping_add(step.1.wrapping_mul(advance as i16)),
        );
    }
    true
}

fn power_plant_to_splice(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    houses: &Houses,
    power_states: &PowerStates,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    owner: InternedId,
    ty: &ObjectType,
) -> Option<i32> {
    let side = houses.get(&owner)?.side_index();
    let unpowered = PowerState::default();
    let power = power_states.get(&owner).unwrap_or(&unpowered);
    let drain = ty.power_drain();

    let output = power
        .total_output()
        .wrapping_sub(power.power_surplus(rules));
    let short = power.total_drain().wrapping_add(drain) > output;
    if !short
        || ty.build_const_eligible()
        || drain <= 0
        || power.blackout_remaining(session.binary_frame()) > 0
        || power.has_drained_power_source()
    {
        return None;
    }
    if rules.ares_form() {
        ares_power_plant(
            entities,
            interner,
            type_tech_levels,
            production,
            session,
            debug_tools,
            rng,
            houses,
            triggers,
            rules,
            owner,
            side,
        )
    } else {
        let plants = &rules.general.building_types;
        let index = |name: Option<&str>| name.and_then(|name| rules.building_type_index(name));

        match side {
            0 => index(plants.gdi_power_plant.as_deref()),
            2 => index(plants.third_power_plant.as_deref()),

            _ => index(plants.nod_advanced_power.as_deref())
                .filter(|&advanced| {
                    rules
                        .building_type_at(advanced)
                        .is_some_and(|advanced| advanced.prerequisite.is_empty())
                })
                .or_else(|| index(plants.nod_regular_power.as_deref())),
        }
    }
}

fn ares_power_plant(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    houses: &Houses,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    owner: InternedId,
    side: i32,
) -> Option<i32> {
    use crate::sim::production::{CanBuild, can_build, owns_prerequisites};
    let house = houses.get(&owner)?;
    let candidates = rules.ares_power_plants(interner.resolve(house.house_type_id()), side);
    let buildable: Vec<i32> = candidates
        .iter()
        .copied()
        .filter(|&index| {
            rules.building_type_at(index).is_some_and(|plant| {
                can_build(
                    entities,
                    interner,
                    type_tech_levels,
                    production,
                    session,
                    debug_tools,
                    houses,
                    triggers,
                    rules,
                    owner,
                    plant,
                    false,
                    true,
                ) == CanBuild::Yes
                    && owns_prerequisites(entities, interner, rules, house, plant)
            })
        })
        .collect();
    if buildable.is_empty() {

        return candidates.first().copied();
    }
    let last = buildable.len() as i32 - 1;
    let picked = rng.next_range_i32_inclusive(0, last);
    buildable.get(picked as usize).copied()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BuildingExit {

    Failed,

    TryLater,

    Placed,
}

pub(crate) fn exit_building(
    sim: &mut Simulation,
    rules: &RuleSet,
    factory: u64,
    product: u64,
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> BuildingExit {
    let Some(owner) = sim.substrate.entities.get(factory).map(|yard| yard.owner()) else {
        return BuildingExit::Failed;
    };
    let policy = sim.session.rule_policy();

    if sim
        .houses
        .get(&owner)
        .is_none_or(|house| house.is_controlled_by_human(policy))
    {
        return BuildingExit::Failed;
    }
    let Some(ty) = sim
        .substrate
        .entities
        .get(product)
        .and_then(|object| sim.object_type(object.type_ref(), rules))
    else {
        return BuildingExit::Failed;
    };
    economy_state_machine(
        &sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.houses,
        &sim.power_states,
        rules,
        owner,
        true,
    );
    if let Some(house) = sim.houses.get_mut(&owner) {
        house.ai_production_mut().clear_building_choice();
    }

    let node = rules.building_type_index(&ty.id).and_then(|index| {
        find_node(
            &sim.substrate,
            &sim.session,
            &mut sim.houses,
            sim.overlay_grid.as_ref(),
            rules,
            owner,
            index,
            registry,
        )
    });
    let site = building_site(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.base_reservations,
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &mut sim.houses,
        sim.zone_grid.as_ref(),
        sim.path_grid.as_deref(),
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        rules,
        owner,
        ty,
        node,
    );
    let flush = flush_for_placement(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.interner,
        &sim.terrain_objects,
        &sim.house_alliances,
        &sim.houses,
        sim.overlay_grid.as_ref(),
        rules,
        ty,
        site,
        owner,
    );
    sim.apply_call_follow_ups(rules, effects);
    match flush {
        Flush::Scattered => {

            if let Some(index) = node
                && let Some(house) = sim.houses.get_mut(&owner)
            {
                house.base_plan_mut().count_placement_failure(
                    index,
                    sim.session.rule_policy().ai_base(),
                    rules.general.maximum_building_placement_failures,
                );
            }
            BuildingExit::TryLater
        }
        Flush::Blocked => {
            forget_failed_site(&mut sim.houses, rules, owner, node, site);
            BuildingExit::Failed
        }
        Flush::Clear => {
            if !place_building(sim, rules, owner, ty, product, site, registry, effects) {
                forget_failed_site(&mut sim.houses, rules, owner, node, site);
                return BuildingExit::Failed;
            }
            carry_wall_tower_site(&mut sim.houses, rules, owner, ty, node, site);
            log::info!(
                "{} placed {} at ({}, {})",
                sim.interner.resolve(owner),
                ty.id,
                site.0,
                site.1
            );
            BuildingExit::Placed
        }
    }
}

fn building_site(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    base_reservations: &CellReservationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &mut Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    owner: InternedId,
    ty: &ObjectType,
    node: Option<usize>,
) -> (i16, i16) {
    let node_cell = node
        .map(|index| plan_node(&*houses, owner, index).packed_cell)
        .filter(|&packed| packed != 0);
    if let Some(packed) = node_cell {
        let cell = unpack_base_plan_cell(packed);
        if reserved_near(
            playfield_bounds,
            object_placement_scope_depth,
            occupancy,
            raw_occupation,
            base_reservations,
            entities,
            interner,
            terrain_objects,
            session,
            debug_tools,
            &*houses,
            terrain,
            overlays,
            rules,
            owner,
            ty,
            cell,
        ) {
            return cell;
        }
    }
    let site = find_base_building_site(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        occupancy,
        raw_occupation,
        base_reservations,
        entities,
        interner,
        terrain_objects,
        session,
        debug_tools,
        &*houses,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        rules,
        owner,
        ty,
        SiteKey::Ordinary,
    );
    if let Some(index) = node
        && let Some(house) = houses.get_mut(&owner)
    {
        house.base_plan_mut().assign_site(
            index,
            pack_base_plan_cell(i32::from(site.0), i32::from(site.1)),
        );
    }
    site
}

fn place_building(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    ty: &ObjectType,
    product: u64,
    site: (i16, i16),
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> bool {
    if !can_place_building_at(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        rules,
        registry,
        ty,
        site,
        Some(owner),
        None,
        None,
    ) {
        return false;
    }
    let (Ok(rx), Ok(ry)) = (u16::try_from(site.0), u16::try_from(site.1)) else {
        return false;
    };
    if ty.wall {
        let Some(registry) = registry else {
            return false;
        };
        if sim
            .reveal_constructed_object_at_coord_with_overlay_context(
                product,
                crate::sim::components::DriveCoord {
                    x: i32::from(rx) * 256 + 128,
                    y: i32::from(ry) * 256 + 128,
                    z: 0,
                },
                0,
                PlacementEvidence::EvaluateMark,
                rules,
                Some(registry),
                effects,
            )
            .is_none()
        {
            return false;
        }

        if rules.npatch()
            && let Some(house) = sim.houses.get_mut(&owner)
        {
            house
                .ai_production_mut()
                .release_parallel(ObjectCategory::Building, false);
        }
        crate::sim::production::autofill_walls(sim, rules, registry, ty, (rx, ry), owner, effects);
        return true;
    }
    let z = terrain_cell_level(sim.resolved_terrain.as_ref(), rx, ry).unwrap_or(0);
    if sim
        .reveal_constructed_object_at_height(
            product,
            rx,
            ry,
            0,
            z,
            PlacementEvidence::EvaluateMark,
            rules,
            effects,
        )
        .is_none()
    {
        return false;
    }

    if rules.npatch()
        && let Some(house) = sim.houses.get_mut(&owner)
    {
        house
            .ai_production_mut()
            .release_parallel(ObjectCategory::Building, false);
    }
    sim.note_mission_spawned_entities();
    slave_manager_hand_off(&mut sim.substrate, product);
    sim.apply_call_follow_ups(rules, effects);

    let now = sim.session.binary_frame();
    if let Some(building) = sim.substrate.entities.get_mut(product)
        && building.mission.current() == MissionId::NONE
        && building.mission.queued() == MissionId::from_known(MissionType::Construction)
    {
        crate::sim::mission::authority::commence_entity_mission(building, now);
    }

    if rules.ares_form() {
        sim.ares_build_lines(product, (rx, ry), owner, rules, registry, effects);
    }
    true
}

fn forget_failed_site(
    houses: &mut Houses,
    rules: &RuleSet,
    owner: InternedId,
    node: Option<usize>,
    site: (i16, i16),
) {
    let Some(index) = node else {
        return;
    };
    let node_type = plan_node(houses, owner, index).type_or_control;
    if rules
        .building_type_at(node_type)
        .is_some_and(|ty| ty.wall || ty.gate)
    {
        remove_node(houses, owner, index);
    } else if let Some(house) = houses.get_mut(&owner) {
        house
            .base_plan_mut()
            .clear_failed_site(pack_base_plan_cell(i32::from(site.0), i32::from(site.1)));
    }
}

fn carry_wall_tower_site(
    houses: &mut Houses,
    rules: &RuleSet,
    owner: InternedId,
    ty: &ObjectType,
    node: Option<usize>,
    site: (i16, i16),
) {
    let wall_tower = rules
        .general
        .building_types
        .wall_tower
        .as_deref()
        .is_some_and(|name| name.eq_ignore_ascii_case(&ty.id));

    let (true, Some(index)) = (wall_tower, node) else {
        return;
    };
    let Some(house) = houses.get_mut(&owner) else {
        return;
    };
    let defense = house
        .base_plan()
        .nodes()
        .iter()
        .enumerate()
        .skip(index + 1)
        .find(|(_, next)| {
            rules
                .building_type_at(next.type_or_control)
                .is_some_and(|ty| ty.is_base_defense)
        })
        .map(|(defense, _)| defense);
    if let Some(defense) = defense {
        house.base_plan_mut().assign_site(
            defense,
            pack_base_plan_cell(i32::from(site.0), i32::from(site.1)),
        );
    }
}

pub(crate) fn suggest_new_object<'r>(
    houses: &Houses,
    rules: &'r RuleSet,
    owner: InternedId,
    factory_rtti: i32,
    producer_naval: bool,
) -> Option<&'r ObjectType> {
    let house = houses.get(&owner)?;
    let unit_choice = |kind: UnitChoiceKind| {
        rules.type_array_at(kind.category(), house.ai_unit_choices().get(kind))
    };

    match FactoryType::for_production_rtti(factory_rtti)? {
        FactoryType::BuildingType => rules.building_type_at(house.ai_production().building_choice),
        FactoryType::UnitType => unit_choice(UnitChoiceKind::of(
            ObjectCategory::Vehicle,
            producer_naval,
            rules.npatch(),
        )?),
        FactoryType::InfantryType => unit_choice(UnitChoiceKind::Infantry),
        FactoryType::AircraftType => unit_choice(UnitChoiceKind::Aircraft),
    }
}

pub(crate) fn find_node(
    substrate: &ObjectSubstrate,
    session: &ScenarioSession,
    houses: &mut Houses,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    owner: InternedId,
    wanted: i32,
    registry: Option<&OverlayTypeRegistry>,
) -> Option<usize> {
    let policy = session.rule_policy().ai_base();
    let mut index = 0;

    while index < houses.get(&owner)?.base_plan().nodes().len() {
        let node = plan_node(&*houses, owner, index);
        if wanted == -1 {
            if !node_satisfied(substrate, overlays, rules, owner, &node, registry) {
                if policy == AiBasePolicy::RetainAuthoredNodes || !node.filled {
                    return Some(index);
                }
                if node_may_replan(
                    &substrate.occupancy,
                    &substrate.entities,
                    &*houses,
                    session.binary_frame(),
                    rules,
                    owner,
                    &node,
                ) {
                    if let Some(house) = houses.get_mut(&owner) {
                        house.base_plan_mut().assign_site(index, 0);
                    }
                    return Some(index);
                }
            }
        } else if node.type_or_control == wanted
            && !node_satisfied(substrate, overlays, rules, owner, &node, registry)
        {
            return Some(index);
        }
        index += 1;
    }
    None
}

pub(crate) fn node_satisfied(
    substrate: &ObjectSubstrate,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    owner: InternedId,
    node: &BasePlanNode,
    registry: Option<&OverlayTypeRegistry>,
) -> bool {
    if node_building(substrate, owner, node).is_some() {
        return true;
    }
    let Some(ty) = rules.building_type_at(node.type_or_control) else {
        return false;
    };
    if !ty.wall {
        return false;
    }
    let Some((rx, ry)) = map_cell(node.packed_cell) else {
        return false;
    };

    let wall_overlay = ty
        .to_overlay
        .as_deref()
        .and_then(|name| registry?.id_for_name(name));
    let overlay = overlays.and_then(|grid| grid.cell(rx, ry).overlay_id);
    (wall_overlay.is_some() && overlay == wall_overlay)
        || substrate
            .occupancy
            .first_building_on_layer(rx, ry, MovementLayer::Ground)
            .is_some()
}

pub(crate) fn node_building(
    substrate: &ObjectSubstrate,
    owner: InternedId,
    node: &BasePlanNode,
) -> Option<u64> {
    if node.packed_cell == 0 || node.type_or_control < 0 {
        return None;
    }
    let (rx, ry) = map_cell(node.packed_cell)?;
    let id = substrate
        .occupancy
        .first_building_on_layer(rx, ry, MovementLayer::Ground)?;
    let building = substrate.entities.get(id)?;
    ((building.position.rx(), building.position.ry()) == (rx, ry)
        && building.owner() == owner
        && building.seldom.type_facts.base_plan_type_index() == node.type_or_control)
        .then_some(id)
}

fn node_may_replan(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    houses: &Houses,
    binary_frame: u32,
    rules: &RuleSet,
    owner: InternedId,
    node: &BasePlanNode,
) -> bool {
    if node.type_or_control < 0 {
        return true;
    }
    let Some(ty) = rules.building_type_at(node.type_or_control) else {
        return false;
    };
    let Some(house) = houses.get(&owner) else {
        return false;
    };
    if ty.resource_destination && ty.resource_gatherer {

        return rules
            .ai_slave_miner_number
            .get(house.difficulty().table_index())
            .is_some_and(|&allowed| house.tracking().resource_gatherers() < allowed);
    }

    if ty.primary().is_some() {
        return true;
    }
    if ty.wall {
        let Some((rx, ry)) = map_cell(node.packed_cell) else {
            return false;
        };

        return crate::util::direction::DIRECTION_DELTAS
            .iter()
            .any(|&(dx, dy)| {
                let neighbor = map_cell_offset(rx, ry, dx, dy);
                neighbor
                    .and_then(|(nx, ny)| {
                        occupancy.first_building_on_layer(nx, ny, MovementLayer::Ground)
                    })
                    .and_then(|id| entities.get(id))
                    .is_some_and(|building| building.owner() == owner)
            });
    }
    if ty.power > 0 {
        return true;
    }
    house
        .strategy_emergency()
        .last_building_attack_frame()
        .wrapping_add(rules.general.ai_restrict_replace_time)
        <= binary_frame as i32
}

fn plan_node(houses: &Houses, owner: InternedId, index: usize) -> BasePlanNode {
    houses[&owner].base_plan().nodes()[index]
}

fn build_walls(
    interner: &StringInterner,
    substrate: &ObjectSubstrate,
    houses: &mut Houses,
    rules: &RuleSet,
    owner: InternedId,
    index: usize,
) -> bool {
    let Some(house) = houses.get(&owner) else {
        return false;
    };
    let wall = wall_type(rules, house.side_index());
    let nodes = house.base_plan().nodes();
    let walls = wall_nodes(nodes, index, wall, |at| {
        let building = substrate
            .entities
            .get(node_building(substrate, owner, &nodes[at])?)?;
        let ty = interner.object_type(building.type_ref(), rules)?;
        ty.protect_with_wall.then(|| {
            (
                (building.position.rx() as i16, building.position.ry() as i16),
                crate::sim::ai_base_site::foundation_size(ty),
            )
        })
    });
    let Some((at, walls)) = walls else {
        return false;
    };
    if let Some(house) = houses.get_mut(&owner) {
        for node in walls {
            house.base_plan_mut().insert_after(at, node);
        }
    }
    true
}

fn wall_type(rules: &RuleSet, side_index: i32) -> i32 {
    rules
        .concrete_wall_types
        .iter()
        .filter_map(|id| rules.object_in_category(ObjectCategory::Building, id))
        .find(|ty| ty.planned_for_side(side_index))
        .map_or(-1, |ty| ty.base_plan_type_index)
}

fn wall_nodes(
    nodes: &[BasePlanNode],
    index: usize,
    wall: i32,
    mut protected: impl FnMut(usize) -> Option<((i16, i16), (i32, i32))>,
) -> Option<(usize, Vec<BasePlanNode>)> {
    let (at, (x, y), (width, height)) = (0..index.min(nodes.len().saturating_sub(1)))
        .rev()
        .find_map(|at| {
            let (cell, size) = protected(at)?;
            (nodes[at + 1].type_or_control != wall).then_some((at, cell, size))
        })?;
    let (x, y) = (i32::from(x), i32::from(y));
    let (left, top, right, bottom) = (x - 1, y - 1, x + width, y + height);
    let node = |cx: i32, cy: i32| BasePlanNode {
        type_or_control: wall,
        packed_cell: pack_base_plan_cell(cx, cy),
        filled: false,
        retry_count: 0,
    };
    let mut walls = Vec::new();
    for column in 1..=width {
        walls.push(node(left + column, top));
        walls.push(node(left + column, bottom));
    }
    for row in 1..=height {
        walls.push(node(left, top + row));
        walls.push(node(right, top + row));
    }
    for (cx, cy) in [(left, top), (right, top), (left, bottom), (right, bottom)] {
        walls.push(node(cx, cy));
    }
    Some((at, walls))
}

fn remove_node(houses: &mut Houses, owner: InternedId, index: usize) {
    if let Some(house) = houses.get_mut(&owner) {
        house.base_plan_mut().remove(index);
    }
}

fn map_cell(packed_cell: u32) -> Option<(u16, u16)> {
    let (x, y) = unpack_base_plan_cell(packed_cell);
    Some((u16::try_from(x).ok()?, u16::try_from(y).ok()?))
}

fn map_cell_offset(rx: u16, ry: u16, dx: i32, dy: i32) -> Option<(u16, u16)> {
    let x = u16::try_from(i32::from(rx) + dx).ok()?;
    let y = u16::try_from(i32::from(ry) + dy).ok()?;
    Some((x, y))
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "ai_base_building_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_a_b))]
#[path = "ai_base_perimeter_tests.rs"]
mod perimeter_tests;

use crate::map::entities::EntityCategory;
use crate::rules::object_type::{BuildCategory, FactoryType, ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::InternedId;
use crate::sim::world::Simulation;

use super::can_build::{
    CanBuild, FactoryRoster, can_build, check_build_limit, find_factory, find_factory_among,
};
use super::production_types::*;
use crate::sim::houses::Houses;
use crate::sim::production::ProductionState;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::cost_of;
use crate::sim::world::entity_object_type;
use crate::sim::world::gated::DebugTools;

#[cfg(all(test, tests_sim_production))]
#[path = "construction_options_tests.rs"]
mod construction_options_tests;

pub fn construction_options_for_owner(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
) -> Vec<InternedId> {
    let mut additions = Vec::new();
    let Some(house) = sim.houses.get(&owner) else {
        return additions;
    };
    let selling =
        crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Selling);
    for &id in house.base_projection().buildings() {
        let Some(building) = sim.entities().get(id) else {
            continue;
        };
        if building.is_object_alive()
            && building.health.current() > 0
            && building.mission.effective() != selling
            && building.mission.queued() != selling
            && building.owner() == owner
        {
            append_construction_options(
                &sim.substrate.entities,
                &sim.interner,
                &sim.type_tech_levels,
                &sim.production,
                &sim.session,
                &sim.debug_tools,
                &sim.houses,
                &sim.trigger_runtime,
                rules,
                id,
                &mut additions,
            );
        }
    }
    additions
}

pub fn initial_construction_options(sim: &Simulation, rules: &RuleSet) -> Vec<InternedId> {
    let mut additions = Vec::new();
    for (id, building) in sim.entities().iter_sorted() {
        if building.category() == EntityCategory::Structure {
            append_construction_options(
                &sim.substrate.entities,
                &sim.interner,
                &sim.type_tech_levels,
                &sim.production,
                &sim.session,
                &sim.debug_tools,
                &sim.houses,
                &sim.trigger_runtime,
                rules,
                id,
                &mut additions,
            );
        }
    }
    additions
}

fn append_construction_options(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    building_id: u64,
    additions: &mut Vec<InternedId>,
) {
    let Some(building) = entities.get(building_id) else {
        return;
    };

    let disabled = rules.ares_form() && building.emp_remaining() > 0;
    if session.current_house() != Some(building.owner())
        || building.lifecycle.in_limbo()
        || disabled
        || !building.seldom.discovery.discovered_by_current_house()
        || !building.building_online()
    {
        return;
    }
    let Some(factory) = entity_object_type(interner, building, rules) else {
        return;
    };
    let ids = match factory.factory_type() {
        Some(FactoryType::BuildingType) => &rules.building_ids,
        Some(FactoryType::InfantryType) => &rules.infantry_ids,
        Some(FactoryType::UnitType) => &rules.vehicle_ids,
        Some(FactoryType::AircraftType) => &rules.aircraft_ids,
        None => return,
    };
    for id in ids {
        if let Some(object) = rules.object(id)
            && can_build(
                entities,
                interner,
                type_tech_levels,
                production,
                session,
                debug_tools,
                houses,
                triggers,
                rules,
                building.owner(),
                object,
                false,
                true,
            ) != CanBuild::No
            && let Some(id) = interner.get(id)
        {
            additions.push(id);
        }
    }
}

fn build_option_among(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    owner: Option<InternedId>,
    factories: Option<&FactoryRoster<'_>>,
    type_id: &str,
) -> Option<BuildOption> {
    let obj = rules.object(type_id)?;
    let reason = match owner {
        Some(owner_id) => sidebar_state(
            entities,
            interner,
            type_tech_levels,
            production,
            session,
            debug_tools,
            houses,
            triggers,
            rules,
            owner_id,
            factories,
            obj,
        ),
        None => Some(BuildDisabledReason::NoFactory),
    };
    let type_interned = interner.get(type_id).unwrap_or_default();
    let cost = match owner {
        Some(owner_id) => cost_of(interner, houses, owner_id, obj, rules),
        None => rules.cost_of(obj, None),
    };
    Some(BuildOption {
        type_id: type_interned,
        cost,
        object_category: obj.category,
        queue_category: production_category_for_object(obj),
        enabled: reason.is_none(),
        at_build_limit: owner.is_some_and(|owner| {
            check_build_limit(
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
                obj,
            )
        }),
        reason,
    })
}

#[cfg(test)]
pub(super) fn build_option_for_owner(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    owner: Option<InternedId>,
    type_id: &str,
) -> Option<BuildOption> {
    let factories =
        owner.and_then(|owner| FactoryRoster::of(entities, interner, houses, rules, owner));
    build_option_among(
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
        factories.as_ref(),
        type_id,
    )
}

pub(super) fn strip_keeps(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    owner: InternedId,
    obj: &ObjectType,
) -> bool {
    strip_refusal(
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
        obj,
    )
    .is_none()
}

fn strip_refusal(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    owner: InternedId,
    obj: &ObjectType,
) -> Option<BuildDisabledReason> {
    let factories = FactoryRoster::of(entities, interner, houses, rules, owner);
    strip_refusal_among(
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
        factories.as_ref(),
        obj,
    )
}

fn strip_refusal_among(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    owner: InternedId,
    factories: Option<&FactoryRoster<'_>>,
    obj: &ObjectType,
) -> Option<BuildDisabledReason> {
    let could_build = factories.is_some_and(|factories| {
        find_factory_among(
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
            factories,
            obj,
            true,
            false,
            false,
        )
        .is_some()
    });
    if !could_build {
        Some(BuildDisabledReason::NoFactory)
    } else if can_build(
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
        obj,
        false,
        true,
    ) == CanBuild::No
    {
        Some(BuildDisabledReason::CannotBuild)
    } else {
        None
    }
}

fn sidebar_state(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    owner: InternedId,
    factories: Option<&FactoryRoster<'_>>,
    obj: &ObjectType,
) -> Option<BuildDisabledReason> {
    if let Some(refusal) = strip_refusal_among(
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
        factories,
        obj,
    ) {
        return Some(refusal);
    }
    let ready = factories.is_some_and(|factories| {
        find_factory_among(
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
            factories,
            obj,
            true,
            true,
            true,
        )
        .is_some()
    });
    if !ready {
        return Some(BuildDisabledReason::NoReadyFactory);
    }
    if draw_at_build_limit(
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
        obj,
    ) {
        return Some(BuildDisabledReason::AtBuildLimit);
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CameoDrawState {

    pub enabled: bool,

    pub at_build_limit: bool,
}

pub fn cameo_draw_state(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    obj: &ObjectType,
) -> CameoDrawState {
    CameoDrawState {
        enabled: find_factory(
            &sim.substrate.entities,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.production,
            &sim.session,
            &sim.debug_tools,
            &sim.houses,
            &sim.trigger_runtime,
            rules,
            owner,
            obj,
            true,
            true,
            true,
        )
        .is_some()
            && !draw_at_build_limit(
                &sim.substrate.entities,
                &sim.interner,
                &sim.type_tech_levels,
                &sim.production,
                &sim.session,
                &sim.debug_tools,
                &sim.houses,
                &sim.trigger_runtime,
                rules,
                owner,
                obj,
            ),
        at_build_limit: check_build_limit(
            &sim.substrate.entities,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.production,
            &sim.session,
            &sim.debug_tools,
            &sim.houses,
            &sim.trigger_runtime,
            rules,
            owner,
            obj,
        ),
    }
}

fn draw_at_build_limit(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    owner: InternedId,
    obj: &ObjectType,
) -> bool {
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
        obj,
        false,
        false,
    ) == CanBuild::AtLimit
        || check_build_limit(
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
            obj,
        )
}

pub fn all_build_options_for_owner(
    sim: &Simulation,
    rules: &RuleSet,
    owner: &str,
) -> Vec<BuildOption> {
    let owner = sim.interner.get(owner);

    let factories = owner.and_then(|owner| {
        FactoryRoster::of(
            &sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            rules,
            owner,
        )
    });
    let mut out: Vec<BuildOption> = [
        &rules.building_ids,
        &rules.infantry_ids,
        &rules.vehicle_ids,
        &rules.aircraft_ids,
    ]
    .into_iter()
    .flatten()
    .filter_map(|id| {
        build_option_among(
            &sim.substrate.entities,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.production,
            &sim.session,
            &sim.debug_tools,
            &sim.houses,
            &sim.trigger_runtime,
            rules,
            owner,
            factories.as_ref(),
            id,
        )
    })
    .collect();
    out.sort_by_key(|opt| opt.queue_category);
    out
}

pub fn build_options_for_types(
    sim: &Simulation,
    rules: &RuleSet,
    owner: &str,
    types: impl IntoIterator<Item = InternedId>,
) -> Vec<BuildOption> {
    let owner = sim.interner.get(owner);
    let factories = owner.and_then(|owner| {
        FactoryRoster::of(
            &sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            rules,
            owner,
        )
    });
    let mut out: Vec<BuildOption> = types
        .into_iter()
        .filter_map(|id| {
            let name = sim.interner.try_resolve(id)?;
            build_option_among(
                &sim.substrate.entities,
                &sim.interner,
                &sim.type_tech_levels,
                &sim.production,
                &sim.session,
                &sim.debug_tools,
                &sim.houses,
                &sim.trigger_runtime,
                rules,
                owner,
                factories.as_ref(),
                name,
            )
        })
        .collect();
    out.sort_by_key(|opt| opt.queue_category);
    out
}

pub(super) fn production_category_for_object(
    obj: &crate::rules::object_type::ObjectType,
) -> ProductionCategory {
    match obj.category {
        ObjectCategory::Infantry => ProductionCategory::Infantry,
        ObjectCategory::Vehicle if obj.naval => ProductionCategory::Ship,
        ObjectCategory::Vehicle => ProductionCategory::Vehicle,
        ObjectCategory::Aircraft => ProductionCategory::Aircraft,
        ObjectCategory::Building => match obj.build_cat {
            Some(BuildCategory::Combat) => ProductionCategory::Defense,
            _ => ProductionCategory::Building,
        },
    }
}

pub(crate) fn factory_category_for_building(object: &ObjectType) -> Option<ProductionCategory> {
    Some(match object.factory_type()? {
        FactoryType::BuildingType => ProductionCategory::Building,
        FactoryType::InfantryType => ProductionCategory::Infantry,
        FactoryType::UnitType if object.naval => ProductionCategory::Ship,
        FactoryType::UnitType => ProductionCategory::Vehicle,
        FactoryType::AircraftType => ProductionCategory::Aircraft,
    })
}

pub(super) fn is_production_factory(
    rules: &RuleSet,
    structure_id: &str,
    category: ProductionCategory,
) -> bool {
    let Some(factory_category) = rules
        .object(structure_id)
        .and_then(factory_category_for_building)
    else {
        return false;
    };
    factory_category == category
        || (category == ProductionCategory::Defense
            && factory_category == ProductionCategory::Building)
}

pub fn producer_candidates_for_owner_category(
    entities: &EntityStore,
    rules: &RuleSet,
    owner: &str,
    category: ProductionCategory,
    require_matching_factory: bool,
    interner: &crate::sim::intern::StringInterner,
) -> Vec<(u64, u16, u16, String)> {
    let mut preferred_factories: Vec<(u64, u16, u16, String)> = Vec::new();
    for e in entities.values() {

        if e.death.is_dying() {
            continue;
        }
        if e.lifecycle.in_limbo() {
            continue;
        }
        if !interner.resolve(e.owner()).eq_ignore_ascii_case(owner) {
            continue;
        }
        if e.category() != EntityCategory::Structure {
            continue;
        }
        if e.building_up() {
            continue;
        }
        let type_ref_str = interner.resolve(e.type_ref());
        let is_match = is_production_factory(rules, type_ref_str, category);
        if require_matching_factory && !is_match {
            continue;
        }
        if !require_matching_factory || is_match {
            preferred_factories.push((
                e.stable_id(),
                e.position.rx(),
                e.position.ry(),
                type_ref_str.to_string(),
            ));
        }
    }
    preferred_factories.sort_by_key(|a| a.0);
    preferred_factories
}

pub fn building_base_foundation_cells(
    origin_rx: u16,
    origin_ry: u16,
    foundation: &crate::rules::foundation::Foundation,
) -> Vec<(u16, u16)> {
    use std::collections::BTreeSet;
    let mut cells: BTreeSet<(u16, u16)> = BTreeSet::new();
    for (dx, dy) in foundation.cell_offsets() {
        let rx = origin_rx as i32 + i32::from(dx);
        let ry = origin_ry as i32 + i32::from(dy);
        if rx >= 0 && rx <= u16::MAX as i32 && ry >= 0 && ry <= u16::MAX as i32 {
            cells.insert((rx as u16, ry as u16));
        }
    }

    cells.into_iter().collect()
}

pub fn building_movement_blocking_cells(
    origin: (u16, u16),
    foundation: &crate::rules::foundation::Foundation,
    has_bib: bool,
) -> impl Iterator<Item = (u16, u16)> + '_ {
    let (origin_rx, origin_ry) = origin;
    crate::sim::crew_survival::foundation_cells(origin_rx, origin_ry, foundation).filter(
        move |&(x, y)| {
            !has_bib
                || x.checked_add(1).is_some_and(|east| {
                    let dx = i32::from(east) - i32::from(origin_rx);
                    let dy = i32::from(y) - i32::from(origin_ry);
                    i16::try_from(dx)
                        .ok()
                        .zip(i16::try_from(dy).ok())
                        .is_some_and(|offset| foundation.contains_cell_offset(offset))
                })
        },
    )
}

#[cfg(all(test, tests_sim_production))]
mod footprint_tests {
    use super::*;

    #[test]
    fn movement_blocking_with_bib_drops_east_edge_rectangle() {

        let blocking: Vec<_> =
            building_movement_blocking_cells((10, 20), &"4x3".into(), true).collect();

        assert_eq!(blocking.len(), 9);
        assert!(!blocking.contains(&(13, 20)));
        assert!(!blocking.contains(&(13, 21)));
        assert!(!blocking.contains(&(13, 22)));
        assert!(blocking.contains(&(12, 20)));
        assert!(blocking.contains(&(10, 22)));
    }

    #[test]
    fn static_movement_blocking_keeps_number_rows_out_of_the_grid() {
        let blocking: Vec<_> =
            building_movement_blocking_cells((10, 20), &"4x3".into(), false).collect();
        assert_eq!(blocking.len(), 12);
        assert!(blocking.contains(&(12, 21)));
        assert!(blocking.contains(&(13, 21)));
    }

    #[test]
    fn retail_blocking_cells_match_the_set_rule() {
        use std::collections::BTreeSet;
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
            return;
        };
        let mut bibs = 0;
        for id in &rules.building_ids {
            let object = rules.object(id).expect("listed building");
            bibs += usize::from(object.bib);
            for origin in [(10, 20), (u16::MAX - 1, u16::MAX - 1)] {
                let base: BTreeSet<(u16, u16)> = object
                    .foundation
                    .cell_offsets()
                    .filter_map(|(dx, dy)| {
                        let x = u16::try_from(i32::from(origin.0) + i32::from(dx)).ok()?;
                        let y = u16::try_from(i32::from(origin.1) + i32::from(dy)).ok()?;
                        Some((x, y))
                    })
                    .collect();
                let expected: Vec<_> = base
                    .iter()
                    .copied()
                    .filter(|&(x, y)| {
                        !object.bib || x.checked_add(1).is_some_and(|nx| base.contains(&(nx, y)))
                    })
                    .collect();
                let mut walked: Vec<_> =
                    building_movement_blocking_cells(origin, &object.foundation, object.bib)
                        .collect();
                walked.sort_unstable();
                assert_eq!(walked, expected, "{id} at {origin:?}");
            }
        }
        assert!(bibs > 0, "retail rules list bib buildings");
    }
}

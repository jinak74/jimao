use crate::map::entities::EntityCategory;
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::ai_base_building::{choose_building, find_node, node_building, node_satisfied};
use crate::sim::ai_buildable::{
    first_buildable_from_array, first_owner_compatible, first_owner_compatible_harvester,
};
use crate::sim::ai_unit_choice::UnitChoiceKind;
use crate::sim::base_plan::{BasePlanNode, unpack_base_plan_cell};
use crate::sim::credit_income::available_money;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_state::HouseState;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::production::ProductionState;
use crate::sim::production::{SellOrder, can_sell_building, sell_back, techno_refund};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::cost_of;
use crate::sim::world::{FrameEffects, Simulation};

#[cfg(any(test, feature = "test-support"))]
thread_local! {

    pub(crate) static MANAGE_CALLS: std::cell::Cell<Option<u32>> =
        const { std::cell::Cell::new(None) };
}

struct EconomyTypes<'r> {
    refinery: Option<&'r ObjectType>,
    war_factory: Option<&'r ObjectType>,
    harvester: Option<&'r ObjectType>,
}

impl<'r> EconomyTypes<'r> {
    fn of(
        interner: &StringInterner,
        session: &ScenarioSession,
        rules: &'r RuleSet,
        house: &HouseState,
    ) -> Self {
        let country = interner.resolve(house.house_type_id());
        let super_weapons = session.game_options().super_weapons;
        Self {
            refinery: first_buildable_from_array(
                rules,
                &rules.build_refinery_types,
                country,
                house.side_index(),
                super_weapons,
            ),
            war_factory: first_buildable_from_array(
                rules,
                &rules.build_weapons_types,
                country,
                house.side_index(),
                super_weapons,
            ),
            harvester: first_owner_compatible_harvester(rules, rules.country_owner_mask(country)),
        }
    }
}

fn can_make_money(
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
) -> bool {
    let Some(house) = houses.get(&owner) else {
        return false;
    };
    let tracking = house.tracking();
    let destinations = tracking.resource_destinations() > 0;
    let gatherers = tracking.resource_gatherers() > 0;
    let war_factories = tracking.war_factories() > 0;
    let country_bit = rules.country_owner_mask(interner.resolve(house.house_type_id()));
    let base = !house.build_const_order().is_empty()
        || first_owner_compatible(
            rules,
            &rules.general.base_unit_types,
            ObjectCategory::Vehicle,
            country_bit,
        )
        .and_then(|unit| interner.get(&unit.id))
        .is_some_and(|unit| tracking.active_count(EntityCategory::Unit, unit) != 0);
    if destinations && gatherers {
        return true;
    }
    let money = available_money(houses, owner);
    let types = EconomyTypes::of(interner, session, rules, house);
    let price = |object: &ObjectType| cost_of(interner, houses, owner, object, rules);
    let harvester = types.harvester.map_or(i32::MAX, price);
    let Some(war_factory) = types.war_factory.map(price) else {
        return false;
    };
    let war_factory_and_harvester = war_factory.wrapping_add(harvester);
    match (types.refinery.map(price), types.harvester.is_some()) {
        (None, true) => {
            gatherers
                || (war_factories && money >= harvester)
                || (base && money >= war_factory_and_harvester)
        }
        (None, false) => false,
        (Some(refinery), false) => gatherers || (base && money >= refinery),
        (Some(refinery), true) if destinations => {
            (war_factories && money >= harvester)
                || (base && (money >= war_factory_and_harvester || money >= refinery))
        }
        (Some(refinery), true) => base && money > refinery,
    }
}

pub(crate) fn check_build_need(
    entities: &EntityStore,
    interner: &StringInterner,
    production: &ProductionState,
    session: &ScenarioSession,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
) -> bool {
    let Some(house) = houses.get(&owner) else {
        return false;
    };
    if house.is_controlled_by_human(session.rule_policy())
        || can_make_money(interner, session, houses, rules, owner)
    {
        return false;
    }
    let money = available_money(houses, owner);
    let types = EconomyTypes::of(interner, session, rules, house);
    if house.tracking().resource_destinations() > 0 {
        if refinery_under_construction(entities, interner, rules, house) {
            return false;
        }
        let Some(harvester) = types.harvester else {
            return true;
        };
        let chosen = rules.type_array_index(ObjectCategory::Vehicle, &harvester.id)
            == Some(house.ai_unit_choices().get(UnitChoiceKind::Unit));
        if !chosen {
            return money < cost_of(interner, houses, owner, harvester, rules);
        }
        return balance_owed(interner, production, rules, owner, |object| {
            object.category == ObjectCategory::Vehicle && object.resource_gatherer
        })
        .is_none_or(|owed| money < owed);
    }
    let Some(building) = types.refinery.or(types.war_factory) else {
        return true;
    };
    if house.ai_production().building_choice() == building.base_plan_type_index {
        return balance_owed(interner, production, rules, owner, |object| {
            object.category == ObjectCategory::Building && object.id == building.id
        })
        .is_none_or(|owed| money < owed);
    }
    money < cost_of(interner, houses, owner, building, rules)
}

fn refinery_under_construction(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    house: &HouseState,
) -> bool {
    let refineries: Vec<InternedId> = rules
        .build_refinery_types
        .iter()
        .take(2)
        .filter_map(|id| interner.get(id))
        .collect();
    let construction = MissionId::from_known(MissionType::Construction);
    entities
        .values()
        .filter(|entity| entity.category() == EntityCategory::Structure)
        .take(house.base_projection().buildings().len())
        .any(|building| {
            building.mission.current() == construction && refineries.contains(&building.type_ref())
        })
}

fn balance_owed(
    interner: &StringInterner,
    production: &ProductionState,
    rules: &RuleSet,
    owner: InternedId,
    holds: impl Fn(&ObjectType) -> bool,
) -> Option<i32> {
    production
        .factories()
        .holders_insertion_ordered()
        .map(|(_, factory)| factory)
        .filter(|factory| factory.owner() == owner)
        .find(|factory| {
            factory
                .object()
                .as_ref()
                .and_then(|object| interner.object_type(object.type_id, rules))
                .is_some_and(&holds)
        })
        .map(|factory| factory.balance())
}

#[derive(Clone, Copy)]
enum Rebuild<'r> {
    Harvester(&'r ObjectType),
    Refinery(&'r ObjectType),
    WarFactory(&'r ObjectType),
}

pub(crate) fn manage_build_queue(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    #[cfg(any(test, feature = "test-support"))]
    MANAGE_CALLS.with(|calls| calls.set(calls.get().map(|count| count + 1)));
    let Some(house) = sim.houses.get(&owner) else {
        return;
    };
    let types = EconomyTypes::of(&sim.interner, &sim.session, rules, house);
    let war_factories = house.tracking().war_factories();
    let refinery_and_factory = house.tracking().resource_destinations() > 0 && war_factories > 0;
    let rebuild = match (types.harvester, types.refinery) {
        (Some(harvester), refinery)
            if refinery_and_factory || (refinery.is_none() && war_factories > 0) =>
        {
            Rebuild::Harvester(harvester)
        }
        (_, Some(refinery)) => Rebuild::Refinery(refinery),
        (_, None) if war_factories == 0 => match types.war_factory {
            Some(war_factory) => Rebuild::WarFactory(war_factory),
            None => return,
        },

        (_, None) => return,
    };
    let (Rebuild::Harvester(object) | Rebuild::Refinery(object) | Rebuild::WarFactory(object)) =
        rebuild;
    let price = cost_of(&sim.interner, &sim.houses, owner, object, rules);

    let nodes = sim
        .houses
        .get(&owner)
        .map_or(0, |house| house.base_plan().nodes().len());
    let mut index = nodes as i32 - 1;
    let mut sale = Sale::default();
    let paid = loop {
        let Ok(at) = usize::try_from(index) else {
            break false;
        };
        sell_node(sim, rules, owner, at, &mut sale, registry, effects);
        let balance = sim
            .houses
            .get(&owner)
            .map_or(0, |house| house.economy().credits());
        if balance.wrapping_add(sale.refunds) > price {
            break true;
        }
        index -= 1;
    };
    if paid
        && !restart_production(
            sim,
            rules,
            owner,
            rebuild,
            sale.slot_zero,
            registry,
            effects,
        )
    {
        crate::sim::house_strategy::all_to_hunt(sim, rules, owner, registry, effects);
        return;
    }
    if index <= 0 {
        crate::sim::house_strategy::all_to_hunt(sim, rules, owner, registry, effects);
    }
}

#[derive(Default)]
struct Sale {

    refunds: i32,

    slot_zero: Option<BasePlanNode>,
}

fn sell_node(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    index: usize,
    sale: &mut Sale,
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    let node = sim.houses[&owner].base_plan().nodes()[index];
    let building =
        node_building(&sim.substrate, owner, &node).filter(|&id| can_sell_building(sim, rules, id));
    if let Some(id) = building {
        sell_back(sim, rules, id, SellOrder::Computer, registry, effects);
        let gate = sim
            .substrate
            .entities
            .get(id)
            .and_then(|building| sim.object_type(building.type_ref(), rules))
            .map(|object| object.gate);
        let (Some(gate), Some(refund)) = (
            gate,
            techno_refund(
                &sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &sim.houses,
                rules,
                id,
            ),
        ) else {
            return;
        };
        if gate {
            remove_node(&mut sim.houses, owner, index, sale);
        }
        sale.refunds = sale.refunds.wrapping_add(refund);
        return;
    }
    if !node_satisfied(
        &sim.substrate,
        sim.overlay_grid.as_ref(),
        rules,
        owner,
        &node,
        registry,
    ) {
        return;
    }
    if let Some(overlays) = registry {
        let (x, y) = unpack_base_plan_cell(node.packed_cell);

        sim.sell_wall_at_cell(owner.into(), None, x, y, false, rules, overlays, effects);
    }
    remove_node(&mut sim.houses, owner, index, sale);
}

fn remove_node(houses: &mut Houses, owner: InternedId, index: usize, sale: &mut Sale) {
    let Some(house) = houses.get_mut(&owner) else {
        return;
    };
    let node = house.base_plan().nodes().get(index).copied();
    house.base_plan_mut().remove(index);
    if house.base_plan().nodes().is_empty() {
        sale.slot_zero = node;
    }
}

fn restart_production(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    rebuild: Rebuild<'_>,
    slot_zero: Option<BasePlanNode>,
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> bool {
    crate::sim::production::abandon_house_factories(sim, rules, owner, effects);
    let Some(house) = sim.houses.get_mut(&owner) else {
        return true;
    };
    house.ai_unit_choices_mut().clear_all();
    house.ai_production_mut().clear_building_choice();
    let building = match rebuild {
        Rebuild::Harvester(harvester) => {
            if let Some(index) = rules.type_array_index(ObjectCategory::Vehicle, &harvester.id) {
                house.ai_unit_choices_mut().set(UnitChoiceKind::Unit, index);
            }
            house.ai_production_mut().set_mode(2);
            return true;
        }
        Rebuild::Refinery(building) | Rebuild::WarFactory(building) => building,
    };
    let index = match find_node(
        &sim.substrate,
        &sim.session,
        &mut sim.houses,
        sim.overlay_grid.as_ref(),
        rules,
        owner,
        -1,
        registry,
    ) {
        Some(0) => return false,
        Some(index) => index,

        None => 1,
    };
    let node = BasePlanNode {
        type_or_control: building.base_plan_type_index,
        packed_cell: 0,
        filled: false,
        retry_count: 0,
    };

    let refinery_first = rules
        .build_refinery_types
        .first()
        .and_then(|id| rules.object_in_category(ObjectCategory::Building, id))
        .map(|refinery| refinery.base_plan_type_index);
    let drop_later_same_type =
        matches!(rebuild, Rebuild::WarFactory(_)) && refinery_first == Some(node.type_or_control);
    let Some(house) = sim.houses.get_mut(&owner) else {
        return true;
    };
    house
        .base_plan_mut()
        .insert_rebuild_node(index, node, slot_zero, drop_later_same_type);
    house.ai_production_mut().set_mode(1);
    choose_building(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.production,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &mut sim.scenario_rng,
        &mut sim.houses,
        sim.zone_grid.as_ref(),
        sim.path_grid.as_deref(),
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        &sim.power_states,
        &sim.trigger_runtime,
        rules,
        owner,
        registry,
    );
    true
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "ai_build_need_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_a_b))]
#[path = "ai_build_need_retail_tests.rs"]
mod retail_tests;

use crate::map::entities::EntityCategory;
use crate::rules::object_type::{FactoryType, ObjectCategory, ObjectType};
use crate::rules::prerequisite::{Prerequisite, PrerequisiteGroup};
use crate::rules::rule_policy::DoubleOwnedPolicy;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
#[cfg(feature = "debug-tools")]
use crate::sim::cheats::debug_flags_for;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_state::HouseState;
use crate::sim::house_tracking::HouseTracking;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::production::ProductionState;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::world::FrameChannel;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::determine_house_edge;
use crate::sim::world::entity_object_type;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::house_is_human_player;
use crate::sim::world::{SimSoundEvent, Simulation};

#[cfg(all(test, tests_sim_production))]
#[path = "thief_capture_tests.rs"]
mod thief_capture_tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanBuild {

    No,

    Yes,

    AtLimit,
}

pub(crate) fn can_build(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    owner: InternedId,
    obj: &ObjectType,
    skip_tech: bool,
    count_in_production: bool,
) -> CanBuild {
    #[cfg(feature = "debug-tools")]
    let trainer = debug_flags_for(session, debug_tools, houses, owner);
    #[cfg(feature = "debug-tools")]
    if trainer.tech_all {
        return build_limit(
            entities,
            interner,
            production,
            session,
            houses,
            rules,
            owner,
            obj,
            count_in_production,
        );
    }

    if session.game_options().bans.bans_type(obj) {
        return CanBuild::No;
    }


    if skip_tech {
        return build_limit(
            entities,
            interner,
            production,
            session,
            houses,
            rules,
            owner,
            obj,
            count_in_production,
        );
    }
    let Some(house) = houses.get(&owner) else {
        return CanBuild::No;
    };
    let controlled_by_human = house.is_controlled_by_human(session.rule_policy());
    let ares = rules.ares_form();
    let status = requirements_met(
        entities,
        interner,
        type_tech_levels,
        session,
        debug_tools,
        houses,
        rules,
        owner,
        house,
        obj,
    );
    let bypass_prerequisites = status == RequirementStatus::Overridden;
    if !ares && bypass_prerequisites {
        return build_limit(
            entities,
            interner,
            production,
            session,
            houses,
            rules,
            owner,
            obj,
            count_in_production,
        );
    }

    if status < RequirementStatus::Complete {
        return CanBuild::No;
    }
    if !rules.ares_form() && !controlled_by_human {
        return CanBuild::Yes;
    }
    if !bypass_prerequisites
        && controlled_by_human
        && !owns_prerequisites(entities, interner, rules, house, obj)
    {
        return CanBuild::No;
    }
    if ares {
        match query_factory(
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
            true,
            true,
            false,
            true,
        ) {
            FactorySearch::Missing | FactorySearch::BuildLimitRefused => return CanBuild::No,
            FactorySearch::Offline => return CanBuild::AtLimit,
            FactorySearch::Online(_) | FactorySearch::Primary(_) => {}
        }
    }
    build_limit(
        entities,
        interner,
        production,
        session,
        houses,
        rules,
        owner,
        obj,
        count_in_production,
    )
}

pub(crate) fn buildable_by_player(
    entities: &EntityStore,
    interner: &StringInterner,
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
    if can_build(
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
        return false;
    }

    let Some(house) = houses.get(&owner) else {
        return false;
    };
    match requirements_met(
        entities,
        interner,
        type_tech_levels,
        session,
        debug_tools,
        houses,
        rules,
        owner,
        house,
        obj,
    ) {
        RequirementStatus::Overridden => true,
        RequirementStatus::Complete => owns_prerequisites(entities, interner, rules, house, obj),
        _ => false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum RequirementStatus {

    Unbuildable,

    Forbidden,

    Incomplete,

    Complete,

    Overridden,
}

pub(crate) fn requirements_met(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    house: &HouseState,
    obj: &ObjectType,
) -> RequirementStatus {
    #[cfg(not(feature = "debug-tools"))]
    let _ = houses;
    #[cfg(not(feature = "debug-tools"))]
    let _ = debug_tools;
    #[cfg(feature = "debug-tools")]
    let trainer = debug_flags_for(session, debug_tools, houses, owner);
    #[cfg(not(feature = "debug-tools"))]
    let _ = owner;
    let controlled_by_human = house.is_controlled_by_human(session.rule_policy());
    let override_on_map = obj.prerequisite_override.iter().any(|&entry| {
        if rules.ares_form() {

            prerequisite_on_map(entities, interner, rules, house, entry)
        } else {

            match entry {
                Prerequisite::Building(index) => {
                    buildings_on_map(interner, rules, house, index) > 0
                }
                Prerequisite::Group(_) | Prerequisite::GenericGroup(_) => false,
            }
        }
    });

    let ares = rules.ares_form();
    if ares {
        let prerequisites = obj.techno_combat().prerequisites();
        if !prerequisites.admits_theater(session.theater()) {
            return RequirementStatus::Unbuildable;
        }
        if prerequisites
            .negatives()
            .iter()
            .any(|&entry| prerequisite_on_map(entities, interner, rules, house, entry))
        {
            return RequirementStatus::Forbidden;
        }
        if house.has_ares_reverse_engineered(obj.category, &obj.id) {
            return RequirementStatus::Overridden;
        }
        if !house.has_ares_stolen_techs(prerequisites.required_stolen_techs()) {
            return RequirementStatus::Incomplete;
        }
    }
    if override_on_map
        || crate::sim::secret_lab::house_grants(entities, interner, rules, house, obj)
    {
        return RequirementStatus::Overridden;
    }

    let type_tech_level = type_tech_levels.get(obj);

    if (type_tech_level == -1 && (!rules.ares_form() || controlled_by_human))
        || !house.has_stolen_tech_for(obj)
    {
        return RequirementStatus::Incomplete;
    }
    let house_bit =
        crate::sim::ai_buildable::house_country_bit(rules, interner.resolve(house.house_type_id()));
    let required = obj.required_houses_mask(rules);
    if required != u32::MAX && required & house_bit == 0 {
        return RequirementStatus::Forbidden;
    }

    let forbidden = obj.forbidden_houses_mask(rules);
    if forbidden != u32::MAX && forbidden & house_bit != 0 {
        return RequirementStatus::Forbidden;
    }
    if ares && !crate::sim::factory_owners::qualifies(entities, interner, rules, house, obj) {
        return RequirementStatus::Incomplete;
    }

    if (!rules.ares_form() || session.rule_policy().uses_room_options())
        && !session.game_options().super_weapons
        && obj.category == ObjectCategory::Building
        && let Some(super_weapon) = obj.super_weapon.as_deref()
        && !rules.is_build_tech(&obj.id)
        && rules
            .super_weapon(super_weapon)
            .is_some_and(|super_weapon| super_weapon.disableable_from_shell)
    {
        return RequirementStatus::Forbidden;
    }
    #[cfg(feature = "debug-tools")]
    let exceeds_tech_level = type_tech_level > house.tech_level() && !trainer.tech_boost;
    #[cfg(not(feature = "debug-tools"))]
    let exceeds_tech_level = type_tech_level > house.tech_level();
    if exceeds_tech_level {
        return RequirementStatus::Incomplete;
    }
    RequirementStatus::Complete
}

pub(crate) fn owns_prerequisites(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    house: &HouseState,
    obj: &ObjectType,
) -> bool {
    let on_map = |list: &[Prerequisite]| {
        list.iter()
            .all(|&entry| prerequisite_on_map(entities, interner, rules, house, entry))
    };
    if rules.ares_form() {
        obj.ares_prerequisite_lists().any(on_map)
    } else {
        on_map(obj.prerequisite.as_slice())
    }
}

pub(crate) fn ares_can_be_built_at(
    rules: &RuleSet,
    product: &ObjectType,
    factory: &ObjectType,
) -> bool {
    if product.built_at().is_empty() {
        return !factory.factory_explicit_only();
    }
    rules
        .type_array_index(ObjectCategory::Building, &factory.id)
        .is_some_and(|index| product.built_at().contains(&index))
}

fn prerequisite_on_map(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    house: &HouseState,
    entry: Prerequisite,
) -> bool {
    if rules.ares_form()
        && let Some(group) = rules.ares_prerequisite_group(entry)
    {

        return group.members().iter().any(|member| match *member {
            Prerequisite::Building(index) => {
                specific_prerequisite_on_map(entities, interner, rules, house, index)
            }
            Prerequisite::Group(_) | Prerequisite::GenericGroup(_) => false,
        }) || group.alternates().iter().any(|alternate| {
            interner.get(alternate.id()).is_some_and(|id| {

                house
                    .tracking()
                    .owned_count(EntityCategory::from(alternate.category()), id)
                    != 0
            })
        });
    }
    let group = match entry {
        Prerequisite::Building(index) => {
            return specific_prerequisite_on_map(entities, interner, rules, house, index);
        }
        Prerequisite::Group(group) => group,
        Prerequisite::GenericGroup(_) => return false,
    };
    rules
        .prerequisite_list(group)
        .iter()
        .any(|member| match *member {
            Prerequisite::Building(index) => buildings_on_map(interner, rules, house, index) > 0,

            Prerequisite::Group(_) | Prerequisite::GenericGroup(_) => false,
        })
        || (group == PrerequisiteGroup::Proc
            && rules
                .general
                .prerequisite_proc_alternate
                .as_deref()
                .and_then(|unit| rules.object_in_category(ObjectCategory::Vehicle, unit))
                .and_then(|unit| interner.get(&unit.id))
                .is_some_and(|unit| house.tracking().active_count(EntityCategory::Unit, unit) > 0))
}

fn specific_prerequisite_on_map(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    house: &HouseState,
    index: i32,
) -> bool {
    let Some(building_type) = rules.building_type_at(index) else {
        return false;
    };
    let count = buildings_on_map(interner, rules, house, index);
    if rules.ares_form() && count > 0 {

        return true;
    }
    if building_type.building_upgrade().host().is_none() {
        return !rules.ares_form() && count != 0;
    }
    let Some(type_id) = interner.get(&building_type.id) else {
        return false;
    };
    if rules.ares_form() {

        let Some(host) = building_type
            .building_upgrade()
            .host()
            .and_then(|name| rules.ares_find_building(name))
            .and_then(|index| rules.building_type_at(index))
            .and_then(|host| interner.get(&host.id))
        else {
            return false;
        };
        if house
            .tracking()
            .active_count(EntityCategory::Structure, host)
            <= 0
        {
            return false;
        }
        return matching_installed_upgrades(entities, house, host, type_id)
            .next()
            .is_some();
    }

    let selling = MissionId::from_known(MissionType::Selling);
    house
        .base_projection()
        .buildings()
        .iter()
        .rev()
        .filter_map(|&id| entities.get(id))
        .find(|building| {
            !building.lifecycle.in_limbo()
                && building.building_online()
                && building.mission.current() != selling
                && building.mission.queued() != selling
        })
        .is_some_and(|building| {
            building
                .building_upgrades()
                .types()
                .contains(&Some(type_id))
        })
}

fn buildings_on_map(
    interner: &StringInterner,
    rules: &RuleSet,
    house: &HouseState,
    index: i32,
) -> i32 {
    rules
        .building_type_at(index)
        .and_then(|building| interner.get(&building.id))
        .map_or(0, |type_id| {
            house
                .tracking()
                .active_count(EntityCategory::Structure, type_id)
        })
}

fn matching_installed_upgrades<'a>(
    entities: &'a EntityStore,
    house: &'a HouseState,
    host: InternedId,
    upgrade: InternedId,
) -> impl Iterator<Item = &'a Option<InternedId>> {
    house
        .base_projection()
        .buildings()
        .iter()
        .filter_map(|&id| entities.get(id))
        .filter(move |building| building.type_ref() == host)
        .flat_map(|building| building.building_upgrades().types().iter())
        .filter(move |&&entry| entry == Some(upgrade))
}

fn ares_owned_build_limit_count(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    house: &HouseState,
    obj: &ObjectType,
) -> i32 {
    let tracked = |category, id: &str| {
        interner
            .get(id)
            .map_or(0, |id| house.tracking().owned_count(category, id))
    };
    if obj.category == ObjectCategory::Building
        && let Some(host) = obj.building_upgrade().host()
    {
        let Some((host, upgrade)) = rules
            .ares_find_building(host)
            .and_then(|index| rules.building_type_at(index))
            .and_then(|host| interner.get(&host.id))
            .zip(interner.get(&obj.id))
        else {
            return 0;
        };
        return matching_installed_upgrades(entities, house, host, upgrade)
            .fold(0_i32, |count, _| count.wrapping_add(1));
    }

    let own = tracked(EntityCategory::from(obj.category), &obj.id).wrapping_add(
        captured_vehicle_thief_count(entities, rules, house.name(), obj),
    );
    let converted = match obj.category {
        ObjectCategory::Building => obj
            .undeploys_into
            .as_deref()
            .and_then(|id| rules.object_in_category(ObjectCategory::Vehicle, id)),
        ObjectCategory::Vehicle => obj
            .deploys_into
            .as_deref()
            .and_then(|id| rules.object_in_category(ObjectCategory::Building, id)),
        ObjectCategory::Infantry | ObjectCategory::Aircraft => None,
    };
    own.wrapping_add(converted.map_or(0, |converted| {
        tracked(EntityCategory::from(converted.category), &converted.id)
    }))
}

pub(crate) fn ares_build_limit_remaining(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    obj: &ObjectType,
) -> i32 {
    let limit = obj.build_limit;
    if limit < 0 {
        let produced = rules
            .type_array_index(obj.category, &obj.id)
            .zip(houses.get(&owner))
            .map_or(0, |(index, house)| {
                house.produced_count(obj.category, index)
            });
        limit.wrapping_add(produced).wrapping_neg()
    } else {
        let owned = houses.get(&owner).map_or(0, |house| {
            ares_owned_build_limit_count(entities, interner, rules, house, obj)
        });
        limit.wrapping_sub(owned)
    }
}

fn build_limit(
    entities: &EntityStore,
    interner: &StringInterner,
    production: &ProductionState,
    session: &ScenarioSession,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    obj: &ObjectType,
    count_in_production: bool,
) -> CanBuild {
    let limit = obj.build_limit;
    let ares = rules.ares_form();
    if ares
        && houses.get(&owner).is_some_and(|house| {
            !house.is_controlled_by_human(session.rule_policy())
                && rules.ares_ai_bypasses_build_limit(house.difficulty().table_index())
        })
    {

        return CanBuild::Yes;
    }
    let type_id = interner.get(&obj.id);
    let held_in_factory = || {
        type_id.is_some_and(|type_id| {
            production
                .factories()
                .holders_insertion_ordered()
                .any(|(_, factory)| {
                    factory.owner() == owner
                        && factory.object().is_some_and(|object| {
                            object.type_id == type_id && object.entity_id.is_some()
                        })
                })
        })
    };
    if ares {

        let remaining = ares_build_limit_remaining(entities, interner, houses, rules, owner, obj);
        if limit > 0 && remaining <= 0 {
            return if count_in_production && held_in_factory() {
                CanBuild::Yes
            } else {
                CanBuild::AtLimit
            };
        }
        if remaining > 0 {
            CanBuild::Yes
        } else {
            CanBuild::No
        }
    } else {
        let owned = type_id
            .zip(houses.get(&owner))
            .map_or(0, |(type_id, house)| {
                house
                    .tracking()
                    .owned_count(EntityCategory::from(obj.category), type_id)
            })
            .wrapping_add(captured_vehicle_thief_count(entities, rules, owner, obj));
        let produced = || {
            rules
                .type_array_index(obj.category, &obj.id)
                .zip(houses.get(&owner))
                .map_or(0, |(index, house)| {
                    house.produced_count(obj.category, index)
                })
        };

        if limit < 1 {
            if produced() >= limit.wrapping_abs() {
                return CanBuild::No;
            }
            if obj.category != ObjectCategory::Infantry {
                return CanBuild::Yes;
            }
        }
        if type_id.is_none() || limit < 1 || owned < limit {
            return CanBuild::Yes;
        }
        if !count_in_production || (obj.category == ObjectCategory::Infantry && owned != limit) {
            return CanBuild::AtLimit;
        }
        if held_in_factory() {
            CanBuild::Yes
        } else {
            CanBuild::AtLimit
        }
    }
}

pub(crate) fn check_build_limit(
    entities: &EntityStore,
    interner: &StringInterner,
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
    if rules.ares_form() {
        ares_check_build_limit(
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
    } else {
        stock_check_build_limit(entities, interner, production, houses, rules, owner, obj)
    }
}

fn stock_check_build_limit(
    entities: &EntityStore,
    interner: &StringInterner,
    production: &ProductionState,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    obj: &ObjectType,
) -> bool {
    let strip = primary_factory_category(obj);
    if obj.category == ObjectCategory::Aircraft && obj.airport_bound {
        return airport_docks_full(interner, production, houses, rules, owner, strip);
    }
    let limit = obj.build_limit;
    let type_id = interner.get(&obj.id);
    let queued = type_id.map_or(0, |type_id| {
        production.factories().count_total(owner, strip, type_id)
    });
    if limit < 1 {

        let produced = rules
            .type_array_index(obj.category, &obj.id)
            .zip(houses.get(&owner))
            .map_or(0, |(index, house)| {
                house.produced_count(obj.category, index)
            });
        return produced.wrapping_add(queued) >= limit.wrapping_abs();
    }
    let owned = type_id
        .zip(houses.get(&owner))
        .map_or(0, |(type_id, house)| {
            house
                .tracking()
                .owned_count(EntityCategory::from(obj.category), type_id)
        });
    owned
        .wrapping_add(captured_vehicle_thief_count(entities, rules, owner, obj))
        .wrapping_add(queued)
        >= limit
}

fn ares_check_build_limit(
    entities: &EntityStore,
    interner: &StringInterner,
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
    let strip = primary_factory_category(obj);
    if obj.category == ObjectCategory::Aircraft
        && obj.airport_bound
        && airport_docks_full(interner, production, houses, rules, owner, strip)
    {
        return true;
    }
    let factories = production.factories();
    let queued = interner.get(&obj.id).map_or(0, |type_id| {
        let total = factories.count_total(owner, strip, type_id);
        let held = obj.build_limit > 0
            && factories
                .view(owner, strip)
                .and_then(|factory| factory.object)
                .is_some_and(|object| object.type_id == type_id);
        if held { total.wrapping_sub(1) } else { total }
    });
    ares_build_limit_remaining(entities, interner, houses, rules, owner, obj).wrapping_sub(queued)
        <= 0
        || !matches!(
            query_factory(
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
                true,
                true,
                false,
                true
            ),
            FactorySearch::Online(_) | FactorySearch::Primary(_)
        )
}

pub fn primary_factory_category(obj: &ObjectType) -> super::ProductionCategory {
    match obj.category {
        ObjectCategory::Building => super::ProductionCategory::Building,
        _ => super::production_tech::production_category_for_object(obj),
    }
}

fn airport_docks_full(
    interner: &StringInterner,
    production: &ProductionState,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    strip: super::ProductionCategory,
) -> bool {
    let tracking = houses.get(&owner).map(HouseState::tracking);
    let pads = rules
        .general
        .pad_aircraft_types
        .iter()
        .filter_map(|name| rules.object_in_category(ObjectCategory::Aircraft, name))
        .map(|pad| {
            let type_id = interner.get(&pad.id);
            let on_map = type_id.zip(tracking).map_or(0, |(type_id, tracking)| {
                tracking.active_count(EntityCategory::Aircraft, type_id)
            });
            let in_factory = type_id.map_or(0, |type_id| {
                production.factories().count_total(owner, strip, type_id)
            });
            on_map.wrapping_add(in_factory)
        })
        .fold(0, i32::wrapping_add);
    pads >= tracking.map_or(0, HouseTracking::airport_docks)
}

fn captured_vehicle_thief_count(
    entities: &EntityStore,
    rules: &RuleSet,
    owner: InternedId,
    obj: &ObjectType,
) -> i32 {
    if obj.category == ObjectCategory::Infantry && obj.vehicle_thief {
        rules
            .type_array_index(ObjectCategory::Infantry, &obj.id)
            .map_or(0, |index| {
                entities
                    .values()
                    .filter(|entity| {
                        entity.category() == EntityCategory::Unit
                            && entity.owner() == owner
                            && entity.seldom.capture_infantry_type_index.get() == index
                    })
                    .fold(0i32, |count, _| count.wrapping_add(1))
            })
    } else {
        0
    }
}

impl Simulation {

    pub fn object_find_factory(
        &self,
        rules: &RuleSet,
        object_id: u64,
        skip_busy_airfield: bool,
        require_online: bool,
    ) -> Option<u64> {
        object_find_factory(
            &self.substrate.entities,
            &self.interner,
            &self.type_tech_levels,
            &self.production,
            &self.session,
            &self.debug_tools,
            &self.houses,
            &self.trigger_runtime,
            rules,
            object_id,
            skip_busy_airfield,
            require_online,
        )
    }

    pub fn find_factory(
        &self,
        rules: &RuleSet,
        owner: InternedId,
        obj: &ObjectType,
        skip_busy_airfield: bool,
        require_online: bool,
        require_can_build: bool,
    ) -> Option<u64> {
        find_factory(
            &self.substrate.entities,
            &self.interner,
            &self.type_tech_levels,
            &self.production,
            &self.session,
            &self.debug_tools,
            &self.houses,
            &self.trigger_runtime,
            rules,
            owner,
            obj,
            skip_busy_airfield,
            require_online,
            require_can_build,
        )
    }
}

pub(crate) fn object_find_factory(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    object_id: u64,
    skip_busy_airfield: bool,
    require_online: bool,
) -> Option<u64> {
    let object = entities.get(object_id)?;
    let object_type = entity_object_type(interner, object, rules)?;
    find_factory(
        entities,
        interner,
        type_tech_levels,
        production,
        session,
        debug_tools,
        houses,
        triggers,
        rules,
        object.owner(),
        object_type,
        skip_busy_airfield,
        require_online,
        false,
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AresObjectFactory {

    Missing,

    Unpowered,

    Found(u64),
}

pub fn ares_object_factory(sim: &Simulation, rules: &RuleSet, object_id: u64) -> AresObjectFactory {
    let Some(object) = sim.entities().get(object_id) else {
        return AresObjectFactory::Missing;
    };
    let Some(object_type) = entity_object_type(&sim.interner, object, rules) else {
        return AresObjectFactory::Missing;
    };
    match query_factory(
        &sim.substrate.entities,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.production,
        &sim.session,
        &sim.debug_tools,
        &sim.houses,
        &sim.trigger_runtime,
        rules,
        object.owner(),
        object_type,
        false,
        true,
        false,
        true,
    ) {
        FactorySearch::Online(id) | FactorySearch::Primary(id) => AresObjectFactory::Found(id),
        FactorySearch::Offline => AresObjectFactory::Unpowered,
        FactorySearch::Missing | FactorySearch::BuildLimitRefused => AresObjectFactory::Missing,
    }
}

pub(crate) fn find_factory(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    owner: InternedId,
    obj: &ObjectType,
    skip_busy_airfield: bool,
    require_online: bool,
    require_can_build: bool,
) -> Option<u64> {
    query_factory(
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
        skip_busy_airfield,
        require_online,
        require_can_build,
        false,
    )
    .available_factory()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FactorySearch {
    Missing,
    BuildLimitRefused,
    Offline,
    Online(u64),
    Primary(u64),
}

impl FactorySearch {
    fn available_factory(self) -> Option<u64> {
        match self {
            Self::Online(id) | Self::Primary(id) => Some(id),
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
struct FactoryCandidate<'a> {
    id: u64,
    building: &'a crate::sim::game_entity::GameEntity,
    building_type: &'a ObjectType,
    factory_type: FactoryType,
}

fn factory_candidates<'a>(
    entities: &'a EntityStore,
    interner: &'a StringInterner,
    rules: &'a RuleSet,
    house: &'a HouseState,
) -> impl Iterator<Item = FactoryCandidate<'a>> + 'a {
    let selling = MissionId::from_known(MissionType::Selling);
    house
        .base_projection()
        .buildings()
        .iter()
        .filter_map(move |&id| {
            let building = entities.get(id)?;
            let building_type = entity_object_type(interner, building, rules)?;
            let factory_type = building_type.factory_type()?;
            (!building.lifecycle.in_limbo()
                && building.mission.effective() != selling
                && building.mission.queued() != selling)
                .then_some(FactoryCandidate {
                    id,
                    building,
                    building_type,
                    factory_type,
                })
        })
}

pub(crate) struct FactoryRoster<'a>(Vec<FactoryCandidate<'a>>);

impl<'a> FactoryRoster<'a> {

    pub(crate) fn of(
        entities: &'a EntityStore,
        interner: &'a StringInterner,
        houses: &'a Houses,
        rules: &'a RuleSet,
        owner: InternedId,
    ) -> Option<Self> {
        let house = houses.get(&owner)?;
        Some(Self(
            factory_candidates(entities, interner, rules, house).collect(),
        ))
    }
}

pub(crate) fn find_factory_among(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    owner: InternedId,
    roster: &FactoryRoster<'_>,
    obj: &ObjectType,
    skip_busy_airfield: bool,
    require_online: bool,
    require_can_build: bool,
) -> Option<u64> {
    scan_factories(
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
        roster.0.iter().copied(),
        obj,
        skip_busy_airfield,
        require_online,
        require_can_build,
        false,
    )
    .available_factory()
}

fn query_factory(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    owner: InternedId,
    obj: &ObjectType,
    skip_busy_airfield: bool,
    require_online: bool,
    require_can_build: bool,
    stop_first: bool,
) -> FactorySearch {
    let Some(house) = houses.get(&owner) else {
        return FactorySearch::Missing;
    };
    scan_factories(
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
        factory_candidates(entities, interner, rules, house),
        obj,
        skip_busy_airfield,
        require_online,
        require_can_build,
        stop_first,
    )
}

fn scan_factories<'a>(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    owner: InternedId,
    candidates: impl Iterator<Item = FactoryCandidate<'a>>,
    obj: &ObjectType,
    skip_busy_airfield: bool,
    require_online: bool,
    require_can_build: bool,
    stop_first: bool,
) -> FactorySearch {

    let ares = rules.ares_form();
    if ares
        && require_can_build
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
            owner,
            obj,
            true,
            true,
        ) != CanBuild::Yes
    {
        return FactorySearch::BuildLimitRefused;
    }
    let factory_type = FactoryType::for_category(obj.category);
    let double_owned = session.rule_policy().double_owned();
    let ownable = get_ownable(obj, rules, double_owned);
    let naval_unit = obj.category == ObjectCategory::Vehicle && obj.naval;
    let mut candidate = FactorySearch::Missing;
    for FactoryCandidate {
        id,
        building,
        building_type,
        factory_type: building_factory_type,
    } in candidates
    {
        if building_factory_type == factory_type
            && (rules.ares_form() || !require_online || building.building_online())
            && (rules.ares_form()
                || !require_can_build
                || can_build(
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
                    obj,
                    true,
                    true,
                ) == CanBuild::Yes)
            && ownable & get_ownable(building_type, rules, double_owned) != 0
            && if !skip_busy_airfield
                && obj.category == ObjectCategory::Aircraft
                && !building.seldom.radio_contacts.is_empty()
            {

                building.seldom.radio_contacts.first_free().is_some()
            } else {

                building_type.naval == naval_unit
            }
        {
            if ares {

                if !ares_can_be_built_at(rules, obj, building_type) {
                    continue;
                }

                if require_online
                    && (!building.building_online() || building.deactivated.is_offline())
                {
                    if !matches!(
                        candidate,
                        FactorySearch::Online(_) | FactorySearch::Primary(_)
                    ) {
                        candidate = FactorySearch::Offline;
                    }
                    continue;
                }
            }
            let primary = production.is_primary_factory(id);
            candidate = if primary {
                FactorySearch::Primary(id)
            } else {
                FactorySearch::Online(id)
            };
            if primary || (rules.ares_form() && stop_first) {
                break;
            }
        }
    }
    candidate
}

fn same_primary_group(a: &ObjectType, b: &ObjectType) -> bool {
    a.factory_rtti() == b.factory_rtti() && a.naval == b.naval
}

pub(crate) fn initialize_factory_primary(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    production: &mut ProductionState,
    houses: &mut Houses,
    rules: &RuleSet,
    id: u64,
) {
    let Some(building) = entities.get(id) else {
        return;
    };
    if building.category() != EntityCategory::Structure || building.lifecycle.in_limbo() {
        return;
    }
    let Some(ty) = entity_object_type(interner, building, rules) else {
        return;
    };
    if !ty.has_factory() {
        return;
    }
    let owner = building.owner();

    let keep = houses.get(&owner).is_some_and(|house| {
        house
            .base_projection()
            .buildings()
            .iter()
            .any(|&candidate_id| {
                entities.get(candidate_id).is_some_and(|candidate| {
                    !candidate.lifecycle.in_limbo()
                        && production.is_primary_factory(candidate_id)
                        && entity_object_type(interner, candidate, rules)
                            .is_some_and(|candidate_type| same_primary_group(candidate_type, ty))
                })
            })
    });
    if !keep {
        production.set_primary_factory(id);
    }
    if ty.factory_type() == Some(FactoryType::BuildingType) {
        determine_house_edge(
            playfield_bounds,
            entities,
            interner,
            &*production,
            houses,
            owner,
            id,
            rules,
        );
    }
}

pub fn can_select_factory_primary(
    entities: &EntityStore,
    interner: &StringInterner,
    production: &ProductionState,
    rules: &RuleSet,
    id: u64,
) -> bool {
    entities.get(id).is_some_and(|building| {
        building.category() == EntityCategory::Structure
            && !production.is_primary_factory(id)
            && entity_object_type(interner, building, rules)
                .is_some_and(|ty| !ty.invisible_in_game && ty.has_factory())
    })
}

pub(crate) fn toggle_factory_primary(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    production: &mut ProductionState,
    session: &ScenarioSession,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &mut Houses,
    rules: &RuleSet,
    id: u64,
) -> bool {

    let Some((owner, ty)) = entities.get(id).and_then(|building| {
        if building.category() != EntityCategory::Structure {
            return None;
        }
        let ty = entity_object_type(interner, building, rules)?;
        ty.has_factory().then_some((building.owner(), ty))
    }) else {
        return false;
    };
    if production.is_primary_factory(id) {
        production.clear_primary_factory(id);
    } else {
        let Some(house) = houses.get(&owner) else {
            return false;
        };
        let peers: Vec<_> = house
            .base_projection()
            .buildings()
            .iter()
            .copied()
            .filter(|&peer| {
                entities.get(peer).is_some_and(|candidate| {
                    !candidate.lifecycle.in_limbo()
                        && entity_object_type(interner, candidate, rules)
                            .is_some_and(|peer_type| same_primary_group(peer_type, ty))
                })
            })
            .collect();
        for peer in peers {
            production.clear_primary_factory(peer);
        }
        production.set_primary_factory(id);
        if house_is_human_player(session, &*houses, owner) {
            sounds.emit(SimSoundEvent::HouseEva {
                owner,
                event: "EVA_PrimaryBuildingSelected",
            });
        }
        if ty.factory_type() == Some(FactoryType::BuildingType) {

            determine_house_edge(
                playfield_bounds,
                entities,
                interner,
                &*production,
                houses,
                owner,
                id,
                rules,
            );
        }
    }

    true
}

fn get_ownable(obj: &ObjectType, rules: &RuleSet, policy: DoubleOwnedPolicy) -> u32 {
    if obj.double_owned && policy == DoubleOwnedPolicy::AllCountries {
        return 0x7FFF_FFFF;
    }
    obj.owner_mask(rules)
}

#[cfg(all(test, tests_sim_production))]
#[path = "can_build_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_production))]
#[path = "can_build_produced_history_tests.rs"]
mod produced_history_tests;

#[cfg(all(test, tests_sim_production))]
#[path = "can_build_factory_owners_tests.rs"]
mod factory_owners_tests;

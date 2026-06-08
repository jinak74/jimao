use serde::{Deserialize, Serialize};

use crate::map::entities::EntityCategory;
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::production::ProductionState;
use crate::sim::production::{CanBuild, can_build};
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::trigger_runtime::TriggerRuntime;
#[cfg(all(test, tests_sim_a_b))]
use crate::sim::world::Simulation;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::cost_of;
use crate::sim::world::gated::DebugTools;
use crate::util::native_random::unit_draw_threshold;
use crate::util::native_x87::{NativeF64Bits, X87Chop53};

const PERCENT_SCALE: NativeF64Bits = NativeF64Bits::from_bits(0x3F84_7AE1_47AE_147B);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UnitChoiceKind {
    Unit,
    NavalUnit,
    Infantry,
    Aircraft,
}

impl UnitChoiceKind {

    pub(crate) const fn category(self) -> ObjectCategory {
        match self {
            Self::Unit | Self::NavalUnit => ObjectCategory::Vehicle,
            Self::Infantry => ObjectCategory::Infantry,
            Self::Aircraft => ObjectCategory::Aircraft,
        }
    }

    pub(crate) const fn of(category: ObjectCategory, naval: bool, npatch: bool) -> Option<Self> {
        match category {
            ObjectCategory::Vehicle if npatch && naval => Some(Self::NavalUnit),
            ObjectCategory::Vehicle => Some(Self::Unit),
            ObjectCategory::Infantry => Some(Self::Infantry),
            ObjectCategory::Aircraft => Some(Self::Aircraft),
            ObjectCategory::Building => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HouseAiUnitChoices {
    unit: i32,
    infantry: i32,
    aircraft: i32,

    #[serde(default = "no_choice")]
    naval_unit: i32,
}

fn no_choice() -> i32 {
    -1
}

impl Default for HouseAiUnitChoices {
    fn default() -> Self {
        Self {
            unit: -1,
            infantry: -1,
            aircraft: -1,
            naval_unit: -1,
        }
    }
}

impl HouseAiUnitChoices {
    pub(crate) const fn get(&self, kind: UnitChoiceKind) -> i32 {
        match kind {
            UnitChoiceKind::Unit => self.unit,
            UnitChoiceKind::NavalUnit => self.naval_unit,
            UnitChoiceKind::Infantry => self.infantry,
            UnitChoiceKind::Aircraft => self.aircraft,
        }
    }

    fn slot_mut(&mut self, kind: UnitChoiceKind) -> &mut i32 {
        match kind {
            UnitChoiceKind::Unit => &mut self.unit,
            UnitChoiceKind::NavalUnit => &mut self.naval_unit,
            UnitChoiceKind::Infantry => &mut self.infantry,
            UnitChoiceKind::Aircraft => &mut self.aircraft,
        }
    }

    pub(crate) fn clear_all(&mut self) {
        self.unit = -1;
        self.infantry = -1;
        self.aircraft = -1;
    }

    pub(crate) fn clear(&mut self, kind: UnitChoiceKind) {
        *self.slot_mut(kind) = -1;
    }

    pub(crate) fn set(&mut self, kind: UnitChoiceKind, index: i32) {
        *self.slot_mut(kind) = index;
    }
}

pub(crate) fn choose(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    teams: &TeamScriptVm,
    houses: &mut Houses,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    owner: InternedId,
    kind: UnitChoiceKind,
) {
    let Some(house) = houses.get(&owner) else {
        return;
    };
    if house.ai_unit_choices().get(kind) != -1 {
        return;
    }
    let fill_earliest_percent =
        house.difficulty_value(&rules.general.fill_earliest_team_probability);
    let choice = match matches!(kind, UnitChoiceKind::Unit | UnitChoiceKind::NavalUnit)
        .then(|| harvester_choice(interner, type_tech_levels, session, &*houses, rules, owner))
        .flatten()
    {

        Some(index) => (!rules.npatch()
            || rules
                .type_array_at(ObjectCategory::Vehicle, index)
                .is_some_and(|ty| ty.naval == (kind == UnitChoiceKind::NavalUnit)))
        .then_some(index),
        None => {
            let candidates = candidates(
                entities,
                interner,
                type_tech_levels,
                production,
                session,
                debug_tools,
                teams,
                &*houses,
                triggers,
                rules,
                owner,
                kind,
            );
            pick(
                &candidates,
                fill_earliest_percent,
                rules.ares_form(),
                |low, high| rng.next_range_i32_inclusive(low, high),
            )
        }
    };
    if let Some(index) = choice
        && let Some(house) = houses.get_mut(&owner)
    {
        *house.ai_unit_choices_mut().slot_mut(kind) = index;
    }
}

fn harvester_choice(
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    session: &ScenarioSession,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
) -> Option<i32> {
    let house = houses.get(&owner)?;
    let country_name = interner.resolve(house.house_type_id());
    let country_bit = rules.country_owner_mask(country_name);
    let unit_index = |id: &str| rules.type_array_index(ObjectCategory::Vehicle, id);
    let refinery = crate::sim::ai_buildable::first_buildable_from_array(
        rules,
        &rules.build_refinery_types,
        country_name,
        house.side_index(),
        session.game_options().super_weapons,
    );
    let harvester = crate::sim::ai_buildable::first_owner_compatible_harvester(rules, country_bit);
    harvester_decision(
        &HarvesterFacts {
            harvester: harvester.and_then(|harvester| {
                Some((unit_index(&harvester.id)?, type_tech_levels.get(harvester)))
            }),
            refinery: refinery
                .map(|refinery| refinery.undeploys_into.as_deref().and_then(unit_index)),
            gatherers: house.tracking().resource_gatherers(),
            destinations: house.tracking().resource_destinations(),
            harvesters_per_refinery: house.difficulty_value(&rules.general.harvesters_per_refinery),
            slave_miners: house.difficulty_value(&rules.ai_slave_miner_number),
            current_iq: house.current_iq(),
            iq_harvester: rules.general.iq_harvester,
            no_ore: house.harvester_no_ore(),
            human: house.is_controlled_by_human(session.rule_policy()),
            tech_level: house.tech_level(),
        },
        rules.ares_form(),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct HarvesterFacts {

    harvester: Option<(i32, i32)>,

    refinery: Option<Option<i32>>,

    gatherers: i32,

    destinations: i32,

    harvesters_per_refinery: i32,

    slave_miners: i32,

    current_iq: i32,

    iq_harvester: i32,

    no_ore: bool,

    human: bool,

    tech_level: i32,
}

fn harvester_decision(facts: &HarvesterFacts, ares: bool) -> Option<i32> {
    let Some((harvester, harvester_tech)) = facts.harvester else {
        return (facts.gatherers < facts.slave_miners)
            .then_some(facts.refinery)
            .flatten()
            .flatten();
    };
    let limit = if facts.refinery.is_some() {
        facts
            .harvesters_per_refinery
            .wrapping_mul(facts.destinations)
    } else {
        facts.slave_miners
    };
    let admitted = facts.current_iq >= facts.iq_harvester
        && !facts.no_ore
        && !facts.human
        && facts.gatherers < limit
        && tech_admits(harvester_tech, facts.tech_level, ares);
    admitted.then_some(harvester)
}

fn tech_admits(harvester_tech: i32, house_tech: i32, ares: bool) -> bool {
    if ares {
        harvester_tech <= house_tech
    } else {
        (harvester_tech as u32) <= (house_tech as u32)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Candidate {

    index: i32,

    need: i32,

    earliest: i32,
}

fn candidates(
    entity_store: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    team_script_vm: &TeamScriptVm,
    houses: &Houses,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    owner: InternedId,
    kind: UnitChoiceKind,
) -> Vec<Candidate> {
    let category = kind.category();
    let type_count = rules.type_array_ids(category).len();
    let type_index = |id: InternedId| {
        interner
            .type_array_index(id, category, rules)

            .filter(|&index| {
                !rules.npatch()
                    || category != ObjectCategory::Vehicle
                    || rules
                        .type_array_at(category, index)
                        .is_some_and(|ty| ty.naval == (kind == UnitChoiceKind::NavalUnit))
            })
            .and_then(|index| usize::try_from(index).ok())
            .filter(|&index| index < type_count)
    };
    let vm = team_script_vm;
    let teams: Vec<(i32, Vec<usize>)> = vm
        .teams_in_order()
        .filter(|team| {
            team.owner() == owner
                && team
                    .team_type_id()
                    .is_some_and(|team_type| team.wants_members(vm.reinforce(team_type)))
        })
        .map(|team| {
            let needed = vm
                .needed_types(team, |id| {
                    entity_store
                        .get(id)
                        .map(crate::sim::team_script_vm::member_type_identity)
                })
                .into_iter()
                .filter(|member_type| member_type.category == category)
                .filter_map(|member_type| type_index(member_type.id))
                .collect();
            (team.created_frame(), needed)
        })
        .collect();

    if teams.iter().all(|(_, needed)| needed.is_empty()) {
        return Vec::new();
    }
    let class = EntityCategory::from(category);

    let entities = entity_store;
    let objects = entities
        .owned_ids(owner, class)
        .iter()
        .filter_map(|&id| entities.get(id))
        .filter_map(|entity| Some((type_index(entity.type_ref())?, entity)));
    let money = crate::sim::credit_income::available_money(houses, owner);
    let class_type = |index: usize| rules.type_array_at(category, index as i32);
    tally(
        type_count,
        teams,
        objects,
        |entity| is_recruitable(team_script_vm, rules, entity, owner),
        money,
        |index| {
            class_type(index).map_or(CanBuild::No, |obj| {
                can_build(
                    entity_store,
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
                )
            })
        },
        |index| {
            class_type(index).map_or(i32::MAX, |obj| cost_of(interner, houses, owner, obj, rules))
        },
    )
}

fn tally<T>(
    type_count: usize,
    teams: impl IntoIterator<Item = (i32, Vec<usize>)>,
    objects: impl IntoIterator<Item = (usize, T)>,
    mut recruitable: impl FnMut(T) -> bool,
    money: i32,
    mut can_build: impl FnMut(usize) -> CanBuild,
    mut cost_of: impl FnMut(usize) -> i32,
) -> Vec<Candidate> {
    let mut need = vec![0i32; type_count];
    let mut earliest = vec![i32::MAX; type_count];
    for (created, needed) in teams {
        for index in needed {
            need[index] = need[index].wrapping_add(1);
            earliest[index] = earliest[index].min(created);
        }
    }
    for (index, object) in objects {
        if need[index] > 0 && recruitable(object) {
            need[index] -= 1;
        }
    }
    (0..type_count)
        .filter(|&index| {
            need[index] > 0 && can_build(index) != CanBuild::No && cost_of(index) <= money
        })
        .map(|index| Candidate {
            index: index as i32,
            need: need[index],
            earliest: earliest[index],
        })
        .collect()
}

fn is_recruitable(
    teams: &TeamScriptVm,
    rules: &RuleSet,
    entity: &GameEntity,
    owner: InternedId,
) -> bool {
    entity.owner() == owner
        && entity.is_active()
        && !entity.lifecycle.in_limbo()
        && teams.team_of(entity.stable_id()).is_none()
        && crate::sim::mission::control::mission_recruitable(rules, entity.mission.effective())
        && entity.seldom.base_defense_response.recruitable_a()
}

fn pick(
    candidates: &[Candidate],
    fill_earliest_percent: i32,
    ares: bool,
    mut draw: impl FnMut(i32, i32) -> i32,
) -> Option<i32> {
    type X = X87Chop53;
    let mut most_needed: Vec<i32> = Vec::new();
    let mut best_need = -1;
    let mut earliest: Option<Candidate> = None;
    for &candidate in candidates {
        if best_need == -1 || best_need < candidate.need {
            best_need = candidate.need;
            most_needed.clear();
        }
        most_needed.push(candidate.index);
        if earliest.is_none_or(|first| candidate.earliest < first.earliest) {
            earliest = Some(candidate);
        }
    }

    let earliest_wins = if ares {
        draw(0, 99) < fill_earliest_percent
    } else {
        let roll = draw(0, 0x7FFF_FFFE) as u32;
        let fill = X::store_f64(X::mul(
            X::load_i32(fill_earliest_percent),
            X::load_f64(PERCENT_SCALE).expect("0.01 is finite"),
        ))
        .expect("a percent of 0.01 is a finite double");
        roll < unit_draw_threshold(f64::from_bits(fill.bits()))
    };
    if earliest_wins {
        return earliest.map(|candidate| candidate.index);
    }
    if most_needed.is_empty() {
        return None;
    }
    let slot = draw(0, most_needed.len() as i32 - 1);
    most_needed.get(usize::try_from(slot).ok()?).copied()
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "ai_unit_choice_tests.rs"]
mod tests;

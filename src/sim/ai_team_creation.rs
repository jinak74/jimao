use crate::sim::world::FrameEffects;
use std::hash::{Hash, Hasher};

use serde::{Deserialize, Serialize};

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::MovementZone;
use crate::rules::rule_policy::TeamLimitScope;
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::SuperWeaponKind;
use crate::rules::team_ai_ini::TeamAiDefinitionSource;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_state::HouseState;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::production::ProductionState;
use crate::sim::production::find_factory;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::superweapon::{super_nearly_ready, super_types_with_type};
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::team_script_vm::create_team;
use crate::sim::team_script_vm::team_type_can_recruit;
use crate::sim::team_script_vm::{
    TeamAiTriggerDefinition, TeamAiTriggerOwner, TeamMemberTypeIdentity, TeamTypeDefinition,
};
use crate::sim::timer::CdTimer;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::world::Simulation;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::civilian_side_house;
use crate::sim::world::gated::DebugTools;
use crate::util::native_x87::MaskedX87Chop53;

const PRIORITY_WEIGHT: i32 = 5000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HouseTeamCreation {

    timer: CdTimer,

    ratio: i32,
}

impl Default for HouseTeamCreation {
    fn default() -> Self {
        Self {
            timer: CdTimer::started(0, 1),
            ratio: 100,
        }
    }
}

impl HouseTeamCreation {

    pub(crate) fn set_trigger_ratio(&mut self, value: i32) {
        self.ratio = value;
    }

    pub(crate) fn read_scenario_ratio(&mut self, section: &crate::rules::ini_parser::IniSection) {
        self.ratio = section.read_int("RatioAITriggerTeam", self.ratio);
    }

    pub(crate) fn restart(&mut self, frame: i32, delay: i32) {
        self.timer.start(frame, delay);
    }

    pub(crate) fn hash_state(&self, hasher: &mut impl Hasher) {
        let constructed = Self::default();
        if self.timer != constructed.timer {
            b"house-team-timer-v1".hash(hasher);
            self.timer.hash(hasher);
        }
        if self.ratio != constructed.ratio {
            b"house-ai-trigger-ratio-v1".hash(hasher);
            self.ratio.hash(hasher);
        }
    }

    pub const fn timer(&self) -> CdTimer {
        self.timer
    }

    pub const fn ratio(&self) -> i32 {
        self.ratio
    }
}

pub(crate) fn update_team_creation(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    frame_effects: &mut FrameEffects<'_>,
) {
    let frame = sim.session.binary_frame() as i32;
    let Some(house) = sim.houses.get(&owner) else {
        return;
    };
    if !house.team_creation().timer.expired(frame)
        || house.is_controlled_by_human(sim.session.rule_policy())
        || house.multiplay_passive()
    {
        return;
    }

    let admission = AiTriggerAdmission::resolve(&sim.session, house);
    let team_types = select_team_types(sim, rules, owner, admission, frame_effects);
    for team_type in team_types {
        create_team(
            sim.object_placement_scope_depth(),
            &sim.interner,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.team_script_vm,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            &mut sim.trigger_runtime,
            team_type,
            Some(owner),
            rules,
        );
    }
    if let Some(house) = sim.houses.get_mut(&owner) {
        let delay = house.difficulty_value(&rules.general.team_delays);

        let delay = house
            .personality()
            .and_then(|index| rules.personalities().get(index))
            .map_or(delay, |definition| {
                crate::rules::personality::scale_team_delay(delay, definition.team_delay_percent)
            });
        house.team_creation_mut().restart(frame, delay);
    }
}

fn select_team_types(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    admission: AiTriggerAdmission,
    frame_effects: &mut FrameEffects<'_>,
) -> Vec<InternedId> {
    select_team_types_with(
        sim,
        rules,
        owner,
        |sim, trigger, enemy, defense_full| {
            is_eligible(
                &sim.substrate.entities,
                &sim.interner,
                &sim.type_tech_levels,
                &sim.production,
                &sim.session,
                &sim.debug_tools,
                &sim.team_script_vm,
                &sim.houses,
                sim.zone_grid.as_ref(),
                sim.resolved_terrain.as_ref(),
                &sim.power_states,
                &sim.super_weapons,
                &sim.trigger_runtime,
                rules,
                trigger,
                owner,
                enemy,
                defense_full,
                admission,
            )
        },
        |sim, low, high| sim.scenario_rng.next_range_i32_inclusive(low, high),
        frame_effects,
    )
}

pub(crate) fn select_team_types_with(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    eligible: impl FnMut(&Simulation, &TeamAiTriggerDefinition, Option<InternedId>, bool) -> bool,
    mut draw: impl FnMut(&mut Simulation, i32, i32) -> i32,
    frame_effects: &mut FrameEffects<'_>,
) -> Vec<InternedId> {
    let Some(house) = sim.houses.get(&owner) else {
        return Vec::new();
    };
    let enemy = house.enemy_house();
    let ratio = house.team_creation().ratio;
    let triggers_active = house.ai_activation().ai_triggers_active;
    let team_cap = house.difficulty_value(&rules.general.total_ai_team_cap);
    let max_defensive = house.difficulty_value(&rules.general.maximum_ai_defensive_teams);
    let mut picked = Vec::new();
    let roll = draw(sim, 1, 100);
    if roll <= ratio && triggers_active {
        let (mut teams, defense_teams) = count_teams(&sim.team_script_vm, owner);
        let mut defense_full = false;
        if teams < team_cap || defense_teams < teams / 2 {
            defense_full = max_defensive < defense_teams;
        } else if let Some(oldest) = oldest_defense_team(&sim.team_script_vm, owner) {
            teams -= 1;
            defense_full = true;
            sim.destroy_team(oldest, rules, frame_effects);
        }
        if teams < team_cap {
            picked = draw_ai_trigger(sim, rules, owner, enemy, defense_full, eligible, draw);
        }
    }
    let vm = &sim.team_script_vm;
    let cancelled = vm.teams_in_order().any(|team| {
        team.owner() == owner
            && team.is_forming()
            && team
                .team_type_id()
                .is_some_and(|team_type| picked.contains(&team_type))
    });
    if cancelled {
        return Vec::new();
    }
    for &team_type in &picked {
        sim.team_script_vm.mark_autocreate(team_type);
    }
    picked
}

fn count_teams(team_script_vm: &TeamScriptVm, owner: InternedId) -> (i32, i32) {
    let vm = team_script_vm;
    vm.teams_in_order()
        .filter(|team| team.owner() == owner)
        .fold((0, 0), |(teams, defense), team| {
            let is_defense = team
                .team_type_id()
                .and_then(|id| vm.team_type_definition(id))
                .is_some_and(|team_type| team_type.is_base_defense);
            (teams + 1, defense + i32::from(is_defense))
        })
}

fn oldest_defense_team(teams: &TeamScriptVm, owner: InternedId) -> Option<u64> {
    let vm = teams;
    let mut oldest: Option<(u64, i32)> = None;
    for team in vm.teams_in_order() {
        let is_defense = team
            .team_type_id()
            .and_then(|id| vm.team_type_definition(id))
            .is_some_and(|team_type| team_type.is_base_defense);
        if team.owner() == owner
            && is_defense
            && team.created_frame() < oldest.map_or(i32::MAX, |(_, frame)| frame)
        {
            oldest = Some((team.id(), team.created_frame()));
        }
    }
    oldest.map(|(id, _)| id)
}

fn draw_ai_trigger(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    enemy: Option<InternedId>,
    defense_full: bool,
    mut eligible: impl FnMut(&Simulation, &TeamAiTriggerDefinition, Option<InternedId>, bool) -> bool,
    mut draw: impl FnMut(&mut Simulation, i32, i32) -> i32,
) -> Vec<InternedId> {
    let personality = sim
        .houses
        .get(&owner)
        .and_then(|house| house.personality())
        .and_then(|index| rules.personalities().get(index));
    let mut entries: Vec<(Option<InternedId>, Option<InternedId>, i32)> = Vec::new();
    let mut priority = false;
    let mut total: i32 = 0;
    for (trigger, record) in sim.team_script_vm.ai_triggers_in_order() {
        if !eligible(sim, trigger, enemy, defense_full) {
            continue;
        }

        let native =
            MaskedX87Chop53::ftol_i32_low_masked(MaskedX87Chop53::load_f64(record.weight()));
        let weight = match personality {
            Some(personality) => {
                match personality.effective_weight(
                    sim.interner.resolve(trigger.id),
                    native,
                    PRIORITY_WEIGHT,
                ) {
                    Some(weight) => weight,

                    None => continue,
                }
            }
            None => native,
        };
        if weight == PRIORITY_WEIGHT {
            if !priority {
                priority = true;
                entries.clear();
                total = 0;
            }
        } else if priority {
            continue;
        }
        entries.push((
            trigger.primary_team_type,
            trigger.secondary_team_type,
            weight,
        ));
        total = total.wrapping_add(weight);
    }
    if total == 0 || entries.is_empty() {
        return Vec::new();
    }
    let roll = draw(sim, 1, total) as u32;
    let mut sum: u32 = 0;
    for (primary, secondary, weight) in entries {
        sum = sum.wrapping_add(weight as u32);
        if roll <= sum {
            return primary.into_iter().chain(secondary).collect();
        }
    }
    Vec::new()
}

fn side_admits(trigger_side: i32, house_side: i32, ares: bool) -> bool {
    if ares {
        trigger_side == 0 || house_side == trigger_side - 1
    } else {
        match trigger_side {
            1 => house_side == 0,
            2 => house_side == 1,
            3 => house_side == 2,
            _ => true,
        }
    }
}

#[derive(Clone, Copy)]
struct AiTriggerAdmission {
    uses_house_team_rules: bool,
    difficulty: usize,
}

impl AiTriggerAdmission {
    fn resolve(session: &ScenarioSession, house: &HouseState) -> Self {
        let uses_house_team_rules = session.rule_policy().uses_house_team_rules();

        let difficulty = if uses_house_team_rules {
            2 - house.difficulty().table_index()
        } else {
            session
                .campaign_house_difficulties()
                .map_or(1, |(player, _)| player.table_index())
        };
        Self {
            uses_house_team_rules,
            difficulty,
        }
    }
}

fn is_eligible(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    teams: &TeamScriptVm,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    power_states: &PowerStates,
    super_weapons: &SuperWeapons,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    trigger: &TeamAiTriggerDefinition,
    owner: InternedId,
    enemy: Option<InternedId>,
    defense_full: bool,
    admission: AiTriggerAdmission,
) -> bool {
    let vm = teams;
    let Some(house) = houses.get(&owner) else {
        return false;
    };
    let team_type = |id: Option<InternedId>| id.and_then(|id| vm.team_type_definition(id));
    let primary = team_type(trigger.primary_team_type);
    let secondary = team_type(trigger.secondary_team_type);
    let Some(primary) = primary else {
        return false;
    };
    let base_defense = primary.is_base_defense || secondary.is_some_and(|tt| tt.is_base_defense);
    let (_, defense_teams) = count_teams(teams, owner);
    let defense_admits = defense_gate(
        enemy.is_some(),
        rules.general.use_min_defense_rule,
        defense_teams,
        house.difficulty_value(&rules.general.minimum_ai_defensive_teams),
        base_defense,
        defense_full,
    );
    if !defense_admits {
        return false;
    }
    let global = trigger.source == TeamAiDefinitionSource::FixedAimd;
    if global && session.ignore_global_ai_triggers() {
        return false;
    }
    if !trigger.enabled {
        return false;
    }

    if (admission.uses_house_team_rules && !trigger.multiplayer)
        || !trigger.difficulty_enabled[admission.difficulty]
    {
        return false;
    }
    match trigger.owner {
        None => return false,
        Some(TeamAiTriggerOwner::All) => {}
        Some(TeamAiTriggerOwner::Country(country)) => {
            let house_country = rules.country_index(interner.resolve(house.house_type_id()));
            if house_country != Some(country) {
                return false;
            }
        }
    }
    if !side_admits(trigger.side, house.side_index(), rules.ares_form())
        || house.tech_level() < trigger.threshold
    {
        return false;
    }
    if !condition_holds(
        interner,
        houses,
        power_states,
        super_weapons,
        session.binary_frame(),
        rules,
        trigger,
        owner,
        enemy,
    ) {
        return false;
    }

    let team_types = std::iter::once(primary).chain(secondary);
    team_types
        .clone()
        .all(|tt| zones_admit(houses, zone_grid, terrain, tt, owner, enemy))
        && team_types.clone().all(|tt| {
            factories_admit(
                entities,
                interner,
                type_tech_levels,
                production,
                session,
                debug_tools,
                teams,
                houses,
                triggers,
                rules,
                tt,
                owner,
                !admission.uses_house_team_rules,
            )
        })
        && team_types
            .clone()
            .all(|tt| !vm.at_max_teams(tt.id, owner, TeamLimitScope::PerHouse))
}

pub(crate) fn defense_gate(
    has_enemy: bool,
    use_min_defense_rule: bool,
    defense_teams: i32,
    min_defensive: i32,
    base_defense: bool,
    defense_full: bool,
) -> bool {
    let needs_defense = !has_enemy || (use_min_defense_rule && defense_teams < min_defensive);
    if needs_defense {
        base_defense && !defense_full
    } else {
        !(base_defense && defense_full)
    }
}

fn condition_holds(
    interner: &StringInterner,
    houses: &Houses,
    power_states: &PowerStates,
    super_weapons: &SuperWeapons,
    binary_frame: u32,
    rules: &RuleSet,
    trigger: &TeamAiTriggerDefinition,
    owner: InternedId,
    enemy: Option<InternedId>,
) -> bool {
    let Some(enemy) = enemy else {
        return match trigger.condition {
            -1 => true,
            1 => owned_count_holds(houses, trigger, owner),
            _ => false,
        };
    };
    let power = || {
        power_states
            .get(&enemy)
            .map_or((0, 0), |power| (power.total_output(), power.total_drain()))
    };
    match trigger.condition {
        -1 => true,
        0 => owned_count_holds(houses, trigger, enemy),
        1 => owned_count_holds(houses, trigger, owner),
        2 | 3 => {
            let (output, drain) = power();
            power_condition_holds(trigger.condition, output, drain)
        }
        4 => compare(
            &trigger.comparison_mask,
            crate::sim::credit_income::available_money(houses, enemy),
        ),
        5 => super_weapon_nearly_ready(
            interner,
            super_weapons,
            binary_frame,
            rules,
            owner,
            SuperWeaponKind::IronCurtain,
        ),
        6 => super_weapon_nearly_ready(
            interner,
            super_weapons,
            binary_frame,
            rules,
            owner,
            SuperWeaponKind::ChronoSphere,
        ),
        7 => civilian_side_house(interner, houses, rules)
            .is_some_and(|house| owned_count_holds(houses, trigger, house)),
        _ => false,
    }
}

pub(crate) fn power_condition_holds(condition: i32, output: i32, drain: i32) -> bool {
    let surplus = output.wrapping_sub(drain);
    if condition == 2 {
        surplus < 100
    } else {
        surplus < 0
    }
}

pub(crate) fn compare(mask: &[u8; 32], value: i32) -> bool {
    let word = |at: usize| i32::from_le_bytes(mask[at..at + 4].try_into().expect("four bytes"));
    let amount = word(0);
    match word(4) {
        0 => value < amount,
        1 => value <= amount,
        2 => value == amount,
        3 => value >= amount,
        4 => value > amount,
        5 => value != amount,
        _ => false,
    }
}

fn owned_count_holds(
    houses: &Houses,
    trigger: &TeamAiTriggerDefinition,
    house: InternedId,
) -> bool {
    let count = match (trigger.object_type, houses.get(&house)) {
        (Some(TeamMemberTypeIdentity { category, id }), Some(house)) => house
            .tracking()
            .active_count(EntityCategory::from(category), id),
        _ => 0,
    };
    compare(&trigger.comparison_mask, count)
}

fn super_weapon_nearly_ready(
    interner: &StringInterner,
    super_weapons: &SuperWeapons,
    binary_frame: u32,
    rules: &RuleSet,
    owner: InternedId,
    kind: SuperWeaponKind,
) -> bool {
    super_types_with_type(rules, kind.native_index())
        .next()
        .is_some_and(|type_name| {
            super_nearly_ready(
                interner,
                super_weapons,
                binary_frame,
                rules,
                owner,
                type_name,
            )
        })
}

fn zones_admit(
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    team_type: &TeamTypeDefinition,
    owner: InternedId,
    enemy: Option<InternedId>,
) -> bool {
    let Some(enemy) = enemy else {
        return true;
    };
    if !team_type.base_zone_relation_enforced {
        return true;
    }
    let base_cell = |house: InternedId| {
        let (x, y) = houses
            .get(&house)
            .map_or((0, 0), |house| house.base_origin());
        (i32::from(x), i32::from(y))
    };
    let (own, theirs) = (base_cell(owner), base_cell(enemy));
    let zone = |cell: (i32, i32), movement_zone: MovementZone| {
        zone_grid
            .zip(resolved_terrain)
            .and_then(|(zones, terrain)| {
                zones.get_zone_id_native(
                    terrain,
                    (cell.0 as u16, cell.1 as u16),
                    movement_zone,
                    false,
                )
            })
    };
    let movement_zone = team_type.combined_movement_zone;
    let same_zone = zone(own, movement_zone) == zone(theirs, movement_zone);
    if !team_type.transport_crossing_required {
        return same_zone;
    }
    !same_zone && zone(own, MovementZone::Amphibious) == zone(theirs, MovementZone::Amphibious)
}

fn factories_admit(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    teams: &TeamScriptVm,
    houses: &Houses,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    team_type: &TeamTypeDefinition,
    owner: InternedId,
    allow_recruits_without_factory: bool,
) -> bool {
    let Some(task_force) = teams.task_force_of(team_type.id) else {
        return false;
    };
    task_force.entries.iter().all(|entry| {
        let object = rules.object_in_category(
            entry.member_type.category,
            interner.resolve(entry.member_type.id),
        );

        let ares = rules.ares_form();
        if ares && object.is_none() {
            return false;
        }
        let factory = object.is_some_and(|obj| {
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
                owner,
                obj,
                true,
                true,
                false,
            )
            .is_some()
        });

        let factory = factory
            && (!ares
                || object.is_some_and(|obj| {
                    houses.get(&owner).is_some_and(|house| {
                        rules.ares_ai_bypasses_build_limit(house.difficulty().table_index())
                    }) || crate::sim::production::ares_build_limit_remaining(
                        entities, interner, houses, rules, owner, obj,
                    ) >= entry.count
                }));
        if factory {
            return true;
        }
        if !allow_recruits_without_factory {
            return false;
        }
        (0..entities.foot_registry_len())
            .rev()
            .filter_map(|index| entities.foot_registry_at(index))
            .filter_map(|id| entities.get(id))
            .any(|foot| {
                foot.owner() == owner
                    && crate::sim::team_script_vm::member_type_identity(foot) == entry.member_type
                    && team_type_can_recruit(
                        entities,
                        interner,
                        teams,
                        team_type.id,
                        foot.stable_id(),
                        owner,
                        rules,
                    )
            })
    })
}

#[cfg(all(test, any(tests_sim_a_b, tests_sim_t_z, tests_sim_trigger)))]
#[path = "ai_team_creation_tests.rs"]
pub(crate) mod tests;

#[cfg(all(test, tests_sim_a_b))]
#[path = "ai_team_creation_campaign_tests.rs"]
mod campaign_tests;

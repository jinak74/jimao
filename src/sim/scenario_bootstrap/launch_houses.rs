use super::{
    NativeStartAssignment, NativeStartBounds, PreFillScenarioPrefixPlanError,
    StockOfflinePrefixProjection, ares_place_starting_construction_yard,
    ares_settle_starting_construction_yards, launch_mcv_type_for_country, place_starting_mcv,
    place_unholy_base_units, seed_starting_extra_units_with_overlay_registry,
};
use crate::map::houses::{HouseRoster, normalize_house_name};
use crate::map::map_file::MapFile;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::waypoints::Waypoint;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::house_diplomacy::install_house_alliances;
use crate::sim::house_state::{HouseDifficulty, HouseState};
use crate::sim::intern::StringInterner;
use crate::sim::pathfinding::PathGrid;
use crate::sim::power_system::PowerStates;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::scenario_bootstrap::assign_native_battle_starts;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::scenario_bootstrap::assign_native_cooperative_starts;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::scenario_bootstrap::gather_native_start_positions;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::vision::RevealViewers;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::install_network_timing;
use crate::sim::world::install_jol_start;
use crate::skirmish_launch::{
    LaunchCountry, LaunchStartPosition, LaunchTeam, SkirmishLaunchSession,
};
use crate::util::native_x87::{NativeF64Bits, X87Chop53};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkirmishLaunchApplyResult {
    pub spawned_mcvs: u32,
    pub active_slots: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedSkirmishSlot {
    pub owner_name: String,
    pub(crate) country: LaunchCountry,
    pub color_index: u8,
    pub(crate) start_position: LaunchStartPosition,
    pub(crate) team: LaunchTeam,
    pub is_human: bool,
    pub observer: bool,

    pub controllers: Vec<LaunchController>,

    pub handle: Option<String>,
    pub(crate) difficulty: HouseDifficulty,

    pub commander: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaunchController {

    pub human_index: usize,

    pub source: i8,
}

impl NormalizedSkirmishSlot {

    pub fn source_human_index(&self) -> Option<usize> {
        self.controllers
            .first()
            .map(|controller| controller.human_index)
    }

    pub fn is_controlled_by(&self, human_index: usize) -> bool {
        self.controllers
            .iter()
            .any(|controller| controller.human_index == human_index)
    }

    pub fn team(&self) -> LaunchTeam {
        self.team
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchLaunchDescriptor {
    pub(super) session: SkirmishLaunchSession,
    rule_policy_override: Option<crate::rules::rule_policy::RulePolicy>,
    control_grants: Vec<crate::sim::control_authority::ControlGrant>,
    personal_rules: Option<crate::rules::personal_rules::PersonalRules>,
    network_start: Option<MatchNetworkStart>,

    pub(super) quick_coop_starts: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MatchNetworkStart {
    pub max_ahead_frames: Option<i32>,
    pub tournament: i32,
    pub squad_lists: [Vec<String>; 2],
}

impl MatchNetworkStart {

    pub fn install(&self, sim: &mut Simulation) {
        if let Some(max_ahead_frames) = self.max_ahead_frames {
            install_network_timing(&mut sim.session, max_ahead_frames);
        }
        install_jol_start(&mut sim.session, self.tournament, self.squad_lists.clone());
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnresolvedShellChoice {

    pub ai_slot: Option<usize>,

    pub choice: &'static str,
}

impl std::fmt::Display for UnresolvedShellChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.ai_slot {
            None => write!(f, "local slot still has a random {}", self.choice),
            Some(index) => write!(f, "AI slot {index} still has a random {}", self.choice),
        }
    }
}

impl MatchLaunchDescriptor {

    pub fn from_resolved(session: SkirmishLaunchSession) -> Result<Self, UnresolvedShellChoice> {
        for human in &session.humans {
            if human.slot.country_random {
                return Err(UnresolvedShellChoice {
                    ai_slot: None,
                    choice: "country",
                });
            }
            if human.slot.color_random {
                return Err(UnresolvedShellChoice {
                    ai_slot: None,
                    choice: "color",
                });
            }
        }
        for (index, opponent) in session.opponents.iter().enumerate() {
            if opponent.country_random {
                return Err(UnresolvedShellChoice {
                    ai_slot: Some(index),
                    choice: "country",
                });
            }
            if opponent.color_random {
                return Err(UnresolvedShellChoice {
                    ai_slot: Some(index),
                    choice: "color",
                });
            }
        }
        Ok(Self {
            session,
            rule_policy_override: None,
            control_grants: Vec::new(),
            personal_rules: None,
            network_start: None,
            quick_coop_starts: false,
        })
    }

    pub fn with_rule_policy(mut self, policy: crate::rules::rule_policy::RulePolicy) -> Self {
        self.rule_policy_override = Some(policy);
        self
    }

    pub fn rule_policy_override(&self) -> Option<crate::rules::rule_policy::RulePolicy> {
        self.rule_policy_override
    }

    pub fn with_control_grants(
        mut self,
        grants: Vec<crate::sim::control_authority::ControlGrant>,
    ) -> Self {
        self.control_grants = grants;
        self
    }

    pub(crate) fn control_grants(&self) -> &[crate::sim::control_authority::ControlGrant] {
        &self.control_grants
    }

    pub fn personal_rules(&self) -> Option<&crate::rules::personal_rules::PersonalRules> {
        self.personal_rules.as_ref()
    }

    pub fn set_personal_rules(&mut self, rules: crate::rules::personal_rules::PersonalRules) {
        self.personal_rules = Some(rules);
    }

    pub fn network_start(&self) -> Option<&MatchNetworkStart> {
        self.network_start.as_ref()
    }

    pub fn set_network_start(&mut self, start: MatchNetworkStart) {
        self.network_start = Some(start);
    }

    pub fn with_quick_coop_starts(mut self) -> Self {
        self.quick_coop_starts = true;
        self
    }

    pub fn validate_countries(
        &self,
        rules: &RuleSet,
    ) -> Result<(), PreFillScenarioPrefixPlanError> {
        for slot in normalized_launch_slots(&self.session) {
            if rules.country_name(slot.country.index()).is_none() {
                return Err(PreFillScenarioPrefixPlanError::MissingLaunchCountry {
                    index: slot.country.raw_index(),
                });
            }
        }
        Ok(())
    }

    pub fn session(&self) -> &SkirmishLaunchSession {
        &self.session
    }
}

pub fn initialize_skirmish_launch_houses(
    sim: &mut Simulation,
    house_roster: &HouseRoster,
    rules: &RuleSet,
    descriptor: &MatchLaunchDescriptor,
) {
    let session = descriptor.session();
    assert!(
        sim.houses.is_empty()
            && sim.houses.order().is_empty()
            && sim.entities().is_empty()
            && sim.terrain_objects.objects().is_empty(),
        "skirmish houses must be initialized before map objects"
    );
    let slots = normalized_launch_slots(session);
    sim.session
        .install_game_options(session.options.to_game_options(session.ai_player_count));
    populate_launch_houses(sim, &slots, rules);

    let current_house = slots
        .iter()
        .find(|slot| slot.is_controlled_by(session.local_player_index))
        .map(|slot| {
            let id = sim
                .interner
                .get(&slot.owner_name)
                .expect("created launch house");
            assert!(sim.houses.contains_key(&id));
            id
        });
    sim.session.install_current_house(current_house);

    let scenario_side = slots
        .iter()
        .find(|slot| slot.is_controlled_by(session.local_player_index))
        .map(|slot| {
            let name = rules
                .country_name(slot.country.index())
                .expect("accepted local Country exists");
            rules.country_side_index_raw(name).unwrap_or(0)
        })
        .unwrap_or(0);
    sim.session.install_scenario_side(scenario_side);
    install_shared_house_sources(&mut sim.session, &slots, session.local_player_index);
    let observers = slots
        .iter()
        .filter(|slot| slot.observer)
        .filter_map(|slot| sim.interner.get(&slot.owner_name))
        .collect();
    sim.session
        .install_multiplayer_house_identity(session.mode.class, observers);

    for slot in &slots {
        if let Some(id) = sim.interner.get(&slot.owner_name) {
            sim.houses
                .get_mut(&id)
                .expect("created launch House")
                .assign_player_control(slot.is_controlled_by(session.local_player_index));
        }
    }
    populate_special_houses(sim, house_roster, rules);

}

fn install_shared_house_sources(
    session: &mut ScenarioSession,
    slots: &[NormalizedSkirmishSlot],
    local_player_index: usize,
) {
    let controllers = slots.iter().enumerate().flat_map(|(house, slot)| {
        slot.controllers
            .iter()
            .map(move |controller| (controller, house))
    });
    if controllers
        .clone()
        .all(|(controller, house)| usize::try_from(controller.source) == Ok(house))
    {
        return;
    }
    let mut source_houses = vec![0; controllers.clone().count()];
    let mut local_source = None;
    for (controller, house) in controllers {
        source_houses[controller.source as usize] =
            u8::try_from(house).expect("human Houses come first");
        if controller.human_index == local_player_index {
            local_source = Some(controller.source);
        }
    }
    session.install_shared_house_sources(source_houses, local_source);
}

pub(crate) fn apply_skirmish_launch_alliances(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    scenario_session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &mut HouseAlliances,
    houses: &mut crate::sim::houses::Houses,
    reveal_viewers: &mut RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    session: &SkirmishLaunchSession,
    rules: &RuleSet,
) {
    let slots = normalized_launch_slots(session);
    let rule_policy = scenario_session.rule_policy();
    install_house_alliances(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        scenario_session,
        fog,
        alliances,
        houses,
        reveal_viewers,
        path_grid_slot,
        resolved_terrain,
        dirty_cells,
        power_states,
        triggers,
        crate::sim::house_diplomacy::HouseAllianceAdmission::Admitted(launch_alliance_map(
            &slots,
            rule_policy,
        )),
        rules,
    );
}

#[cfg(any(test, feature = "test-support"))]
pub fn apply_explicit_skirmish_launch_session(
    sim: &mut Simulation,
    map_data: &MapFile,
    house_roster: &HouseRoster,
    rules: &RuleSet,
    resolved_terrain: &ResolvedTerrainGrid,
    descriptor: &MatchLaunchDescriptor,
) -> SkirmishLaunchApplyResult {
    apply_resolved_skirmish_launch_session(
        sim,
        map_data,
        house_roster,
        rules,
        resolved_terrain,
        descriptor,
        None,
        LaunchStartResolution::PostFillTestCompatibility,
    )
}

pub fn apply_pre_fill_scenario_prefix_launch_session(
    sim: &mut Simulation,
    map_data: &MapFile,
    house_roster: &HouseRoster,
    rules: &RuleSet,
    resolved_terrain: &ResolvedTerrainGrid,
    descriptor: &MatchLaunchDescriptor,
    plan: &StockOfflinePrefixProjection,
) -> SkirmishLaunchApplyResult {
    apply_resolved_skirmish_launch_session(
        sim,
        map_data,
        house_roster,
        rules,
        resolved_terrain,
        descriptor,
        Some(rules.overlay_registry()),
        LaunchStartResolution::Prefix(plan),
    )
}

enum LaunchStartResolution<'a> {
    Prefix(&'a StockOfflinePrefixProjection),
    #[cfg(any(test, feature = "test-support"))]
    PostFillTestCompatibility,
}

fn apply_resolved_skirmish_launch_session(
    sim: &mut Simulation,
    map_data: &MapFile,
    house_roster: &HouseRoster,
    rules: &RuleSet,
    resolved_terrain: &ResolvedTerrainGrid,
    descriptor: &MatchLaunchDescriptor,
    overlay_registry: Option<&OverlayTypeRegistry>,
    start_resolution: LaunchStartResolution<'_>,
) -> SkirmishLaunchApplyResult {

    sim.install_playfield_from_map_header(&map_data.header);

    let session = descriptor.session();
    let slots = normalized_launch_slots(session);
    if sim.houses.is_empty() {

        initialize_skirmish_launch_houses(sim, house_roster, rules, descriptor);
    }
    assert_eq!(
        sim.houses.order().len(),
        slots.len() + 2,
        "launch House array must be complete before start assignment"
    );
    for (registered, slot) in sim.houses.order().iter().zip(&slots) {
        assert_eq!(
            sim.interner.resolve(*registered),
            slot.owner_name,
            "participant House order changed after map construction"
        );
    }
    for (registered, expected) in sim.houses.order()[slots.len()..]
        .iter()
        .zip(["Neutral", "Special"])
    {
        assert!(
            sim.interner
                .resolve(*registered)
                .eq_ignore_ascii_case(expected),
            "special House order changed after map construction"
        );
    }

    let bounds = NativeStartBounds::from_session(sim.session(), resolved_terrain);
    let (_starts, start_assignment) = match start_resolution {
        LaunchStartResolution::Prefix(plan) => {

            (
                plan.final_gathered_starts().to_vec(),
                plan.assignment().clone(),
            )
        }
        #[cfg(any(test, feature = "test-support"))]
        LaunchStartResolution::PostFillTestCompatibility => {
            let cooperative = session.mode.class == crate::skirmish_modes::MpModeClass::Cooperative;

            let _first_gather = gather_native_start_positions(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.substrate.occupancy,
                &mut sim.scenario_rng,
                sim.session.binary_frame(),
                &map_data.waypoints,
                slots.len(),
                resolved_terrain,
                bounds,
            );
            let starts = gather_native_start_positions(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.substrate.occupancy,
                &mut sim.scenario_rng,
                sim.session.binary_frame(),
                &map_data.waypoints,
                slots.len(),
                resolved_terrain,
                bounds,
            );
            let assignment = if cooperative {
                let mut header = crate::map::preview::ScenarioStartHeader::default();
                header.read_ini(&map_data.ini);
                sim.session.install_start_header(header);
                let human_start_spots =
                    sim.session.start_header().coop_human_start_spots().max(0) as usize;
                assign_native_cooperative_starts(
                    &mut sim.scenario_rng,
                    session,
                    &starts,
                    human_start_spots,
                )
            } else {
                assign_native_battle_starts(&mut sim.scenario_rng, session, &starts)
            };
            (starts, assignment)
        }
    };
    project_pre_fill_start_assignment(
        &mut sim.interner,
        &mut sim.session,
        &mut sim.houses,
        &slots,
        &start_assignment,
    );
    let assignments = &start_assignment.placements;
    let mut spawned_mcvs = 0;

    let ares = rules.ares_form();

    let unholy = session.mode.class == crate::skirmish_modes::MpModeClass::Unholy;

    let visit_houses = if ares {
        true
    } else {
        session.options.bases || unholy
    };
    if visit_houses {
        for (slot_idx, waypoint) in assignments {
            let Some(slot) = slots.get(*slot_idx) else {
                continue;
            };
            let Some(country) = crate::sim::house_state::house_state_for_owner(
                &sim.houses,
                &slot.owner_name,
                &sim.interner,
            )
            .and_then(|house| house.country())
            .and_then(|name| rules.country_index(sim.interner.resolve(name))) else {
                continue;
            };

            if slot.observer
                || rules
                    .country_name(country)
                    .is_some_and(|name| rules.country_multiplay_passive(name))
            {
                continue;
            }

            let saved_spawn_cell = if ares {
                crate::sim::house_state::house_state_for_owner(
                    &sim.houses,
                    &slot.owner_name,
                    &sim.interner,
                )
                .and_then(|house| house.base_center())
            } else {
                None
            };
            if unholy {
                let (placed, complete) = place_unholy_base_units(
                    sim,
                    &slot.owner_name,
                    waypoint.rx,
                    waypoint.ry,
                    bounds,
                    rules,
                    resolved_terrain,
                    overlay_registry,
                );
                spawned_mcvs += placed;
                if !complete {

                    continue;
                }
            } else if session.options.bases {

                let yard: Option<bool> = if ares {
                    ares_place_starting_construction_yard(
                        sim,
                        &slot.owner_name,
                        bounds,
                        rules,
                        resolved_terrain,
                        overlay_registry,
                    )
                } else {
                    None
                };
                if let Some(placed) = yard {
                    if !placed {

                        continue;
                    }
                    spawned_mcvs += 1;
                } else {

                    let Some(mcv_type) = launch_mcv_type_for_country(
                        LaunchCountry::from_country_index(u32::from(country.0)),
                        rules,
                    ) else {
                        continue;
                    };
                    if place_starting_mcv(
                        sim,
                        mcv_type,
                        &slot.owner_name,
                        waypoint.rx,
                        waypoint.ry,
                        bounds,
                        rules,
                        resolved_terrain,
                        overlay_registry,
                    )
                    .is_some()
                    {
                        spawned_mcvs += 1;
                    } else {
                        log::warn!(
                            "Failed to seed session MCV '{}' for {} at waypoint {} ({},{})",
                            mcv_type,
                            slot.owner_name,
                            waypoint.index,
                            waypoint.rx,
                            waypoint.ry
                        );
                        continue;
                    }
                }
            }
            if ares {
                ares_settle_starting_construction_yards(
                    sim,
                    &slot.owner_name,
                    saved_spawn_cell,
                    rules,
                );
            }
        }

        if spawned_mcvs > 0 {
            log::info!(
                "Seeded {} session skirmish MCV(s) for {} active slot(s)",
                spawned_mcvs,
                slots.len()
            );
        }
    }

    seed_starting_extra_units_with_overlay_registry(
        sim,
        &slots,
        rules,
        resolved_terrain,
        bounds,
        session.options.unit_count,
        map_data
            .special_flags
            .initial_veteran
            .unwrap_or(rules.initial_veteran),
        overlay_registry,
    );

    let _ = sim.scenario_rng.next_range_u32_inclusive(0, 0xffff);

    apply_launch_shroud_option(sim, crate::sim::world::UninitContext::new(rules));

    SkirmishLaunchApplyResult {
        spawned_mcvs,
        active_slots: slots.len(),
    }
}

pub(super) fn project_pre_fill_start_assignment(
    interner: &mut StringInterner,
    session: &mut ScenarioSession,
    houses: &mut crate::sim::houses::Houses,
    slots: &[NormalizedSkirmishSlot],
    start_assignment: &NativeStartAssignment,
) {

    let mut table = Vec::with_capacity(start_assignment.start_table.len());
    for (start_idx, slot_idx) in start_assignment.start_table.iter().enumerate() {
        let Some(slot_idx) = *slot_idx else {
            continue;
        };
        let Some(slot) = slots.get(slot_idx) else {
            continue;
        };
        table.push((start_idx as u32, interner.intern(&slot.owner_name)));
    }
    session.install_start_slot_houses(table);
    assign_launch_base_centers(&*interner, houses, slots, &start_assignment.placements);
}

pub fn apply_launch_shroud_option(
    sim: &mut Simulation,
    context: crate::sim::world::UninitContext<'_>,
) {
    if sim.session.game_options().shroud {
        return;
    }
    sim.reveal_entire_map(None, context);
}

fn assign_launch_base_centers(
    interner: &StringInterner,
    houses: &mut crate::sim::houses::Houses,
    slots: &[NormalizedSkirmishSlot],
    assignments: &[(usize, Waypoint)],
) {
    for (slot_idx, waypoint) in assignments {
        let Some(slot) = slots.get(*slot_idx) else {
            continue;
        };

        if let Some(house) = crate::sim::house_state::house_state_for_owner_mut(
            &mut *houses,
            &slot.owner_name,
            interner,
        ) {
            house.set_base_center((waypoint.rx, waypoint.ry));
        }
    }
}

pub fn normalized_launch_slots(session: &SkirmishLaunchSession) -> Vec<NormalizedSkirmishSlot> {

    let mut used_names: Vec<String> = ["Neutral", "Special"]
        .into_iter()
        .map(normalize_house_name)
        .collect();
    used_names.extend(
        (1..=session.opponents.len())
            .map(|index| normalize_house_name(&format!("Computer{index}"))),
    );
    let mut humans: Vec<_> = session.humans_with_house_leaders().collect();
    humans.sort_by_key(|(index, human, _)| {
        (human.slot.color_index, human.house_source_order(*index))
    });
    let mut slots: Vec<NormalizedSkirmishSlot> =
        Vec::with_capacity(humans.len() + session.opponents.len());

    // Non-leader humans become team members; upper bound is the human count.
    let mut members = Vec::with_capacity(humans.len());
    for (source, (index, human, leader)) in humans.into_iter().enumerate() {
        let controller = LaunchController {
            human_index: index,
            source: i8::try_from(source).expect("at most 96 human nodes"),
        };
        if leader != index {
            members.push((leader, controller));
            continue;
        }
        let mut owner_name = human.name.clone();
        let mut suffix = 0;
        while used_names.contains(&normalize_house_name(&owner_name)) {
            owner_name = if suffix == 0 {
                "Player".into()
            } else {
                format!("Player{suffix}")
            };
            suffix += 1;
        }
        used_names.push(normalize_house_name(&owner_name));
        slots.push(NormalizedSkirmishSlot {
            owner_name,
            country: if human.is_observer() {
                LaunchCountry::America
            } else {
                human.slot.country
            },
            color_index: human.slot.color_index,
            start_position: human.slot.start_position,
            team: human.slot.team,
            is_human: true,
            observer: human.is_observer(),
            controllers: vec![controller],
            handle: Some(human.name.clone()),
            difficulty: HouseDifficulty::Normal,
            commander: None,
        });
    }
    for (leader, controller) in members {
        slots
            .iter_mut()
            .find(|slot| slot.source_human_index() == Some(leader))
            .expect("a shared start's leader builds its House")
            .controllers
            .push(controller);
    }
    for (index, opponent) in session.opponents.iter().enumerate() {
        slots.push(NormalizedSkirmishSlot {
            owner_name: crate::skirmish_launch::computer_house_name(index),
            country: opponent.country,
            color_index: opponent.color_index,
            start_position: opponent.start_position,
            team: opponent.team,
            is_human: false,
            observer: false,
            controllers: Vec::new(),
            handle: None,
            difficulty: HouseDifficulty::from_native(opponent.difficulty.as_i32())
                .expect("native AI difficulty"),
            commander: None,
        });
    }
    slots
}

pub fn populate_special_houses(sim: &mut Simulation, house_roster: &HouseRoster, rules: &RuleSet) {
    for special_name in ["Neutral", "Special"] {
        let definition = house_roster
            .houses
            .iter()
            .find(|house| house.name.eq_ignore_ascii_case(special_name));
        let name = definition.map_or(special_name, |house| house.name.as_str());
        let name_id = sim.interner.intern(name);
        let country_name = definition
            .and_then(|house| house.country.as_deref())
            .unwrap_or(special_name);
        let country_id = Some(sim.interner.intern(country_name));
        let declared_side = definition.and_then(|house| house.side.as_deref());
        let side_idx = crate::sim::house_state::resolve_house_side_index(
            rules,
            Some(country_name),
            declared_side,
            crate::sim::house_state::side_index_from_name(declared_side),
        );

        let mut house = HouseState::new(
            name_id,
            side_idx,
            country_id,
            false,
            0,
            sim.session.game_options().tech_level,
        );

        crate::sim::superweapon::construct_house_supers(
            &mut sim.interner,
            &mut sim.native_unique_ids,
            &mut sim.super_weapons,
            sim.session.binary_frame(),
            rules,
            name_id,
            false,
        );

        house.initialize_scenario_name(
            rules
                .scenario_country_name(Some(country_name))
                .unwrap_or(country_name),
        );

        house.resolve_multiplay_passive(rules, Some(country_name));
        house.project_country_mults(rules, &sim.interner);
        sim.houses.register(house);
    }
}

pub fn populate_launch_houses(
    sim: &mut Simulation,
    slots: &[NormalizedSkirmishSlot],
    rules: &RuleSet,
) {
    let human_count = slots.iter().filter(|slot| slot.is_human).count();

    let feedback = rules.commander_feedback();

    for (slot_index, slot) in slots.iter().enumerate() {
        let name_id = sim.interner.intern(&slot.owner_name);
        let country_name = rules
            .country_name(slot.country.index())
            .expect("accepted launch Country must exist in the canonical Rules registry");
        let country_id = sim.interner.intern(country_name);
        let side_index =
            crate::sim::house_state::resolve_house_side_index(rules, Some(country_name), None, 0);
        let mut house = HouseState::new(
            name_id,
            side_index,
            Some(country_id),
            slot.is_human,
            sim.session.game_options().starting_credits,
            sim.session.game_options().tech_level,
        );

        crate::sim::superweapon::construct_house_supers(
            &mut sim.interner,
            &mut sim.native_unique_ids,
            &mut sim.super_weapons,
            sim.session.binary_frame(),
            rules,
            name_id,
            false,
        );

        let jol_handle = slot
            .handle
            .as_deref()
            .filter(|_| {
                slot.is_human
                    && sim.session.game_mode()
                        == crate::sim::scenario_session::ScenarioGameMode::Jol
            })
            .map(|handle| handle.chars().take(20).collect::<String>());
        house.initialize_scenario_name(match (&jol_handle, slot.is_human) {
            (Some(handle), _) => handle,
            (None, true) => "<human player>",
            (None, false) => "Computer",
        });

        if slot.is_human {
            if let Some(handle) = &slot.handle {
                house.set_ui_name(crate::sim::house_state::HouseUiName::handle(handle));
            }
        } else {
            house.set_ui_name(crate::sim::house_state::HouseUiName::Computer);
        }

        let difficulty = if !slot.is_human && human_count > 1 && rules.general.comp_easy_bonus {
            HouseDifficulty::from_native((slot.difficulty as i32 - 1).max(0))
                .expect("native AI difficulty")
        } else {
            slot.difficulty
        };
        house.set_difficulty(
            difficulty,
            &rules.general,
            rules.country_difficulty_biases(country_name),
            sim.session.rule_policy(),
            sim.houses.order().len() as i32,
            sim.session.binary_frame() as i32,
        );

        if !slot.is_human {
            house.stamp_computer_iq(rules.general.max_iq_levels);

            if slot.team != LaunchTeam::None {
                sim.session.set_computer_slot_has_team();
            }
        }
        house.resolve_multiplay_passive(rules, Some(country_name));
        house.project_country_mults(rules, &sim.interner);

        if !slot.is_human && feedback.personalities {
            let requested = slot
                .commander
                .as_deref()
                .or_else(|| feedback.assigned(&slot.owner_name));
            let personality = crate::rules::personality::personality_for_house(
                rules.personalities(),
                country_name,
                requested,
                slot_index,
            );
            house.set_personality(personality);
            if let Some(definition) = personality
                .and_then(|index| rules.personalities().get(index))
                .filter(|definition| !definition.reserved)
            {

                house.apply_commander_strategy(
                    definition,
                    &rules.general,
                    sim.houses.order().len() as i32,
                    sim.session.binary_frame() as i32,
                );
            }
        }
        sim.houses.register(house);
    }
}

const NATIVE_AI_CM_PERCENT_MULTIPLIER_BITS: u64 = 0x3F84_7AE1_47AE_147B;

pub(crate) fn native_ai_opening_grant(coefficient: i32, money: i32) -> i32 {
    let percent = X87Chop53::load_f64(NativeF64Bits::from_bits(
        NATIVE_AI_CM_PERCENT_MULTIPLIER_BITS,
    ))
    .expect("0.01 is a finite normal double");
    let scaled = X87Chop53::mul(X87Chop53::load_i32(coefficient), percent);
    let product = X87Chop53::mul(scaled, X87Chop53::load_i32(money));
    X87Chop53::ftol_i32_low_masked(product)
}

pub fn apply_skirmish_ai_opening_credits(houses: &mut crate::sim::houses::Houses, rules: &RuleSet) {
    for house in houses.values_mut() {
        if house.is_human() || house.multiplay_passive() {
            continue;
        }
        let coefficient = rules
            .general
            .multiplayer_ai_cm
            .get(house.difficulty().table_index())
            .copied()
            .unwrap_or(0);
        let grant = native_ai_opening_grant(coefficient, house.economy().available_money());
        house.economy_mut().add_credits(grant);
    }
}

pub fn launch_alliance_map(
    slots: &[NormalizedSkirmishSlot],
    policy: crate::rules::rule_policy::RulePolicy,
) -> crate::map::houses::HouseAllianceMap {
    let mut alliances = crate::map::houses::HouseAllianceMap::new();
    for slot in slots {
        alliances
            .entry(normalize_house_name(&slot.owner_name))
            .or_default();
    }
    for left in slots {
        let LaunchTeam::Team(team) = left.team else {
            continue;
        };
        for right in slots {
            if left.owner_name == right.owner_name || right.team != LaunchTeam::Team(team) {
                continue;
            }
            let left_key = normalize_house_name(&left.owner_name);
            let right_key = normalize_house_name(&right.owner_name);
            alliances
                .entry(left_key.clone())
                .or_default()
                .insert(right_key.clone());
            alliances.entry(right_key).or_default().insert(left_key);
        }
    }
    if policy.allies_starting_houses_by_role() {
        for left in slots {
            for right in slots {
                if left.owner_name == right.owner_name || left.is_human != right.is_human {
                    continue;
                }
                let left_key = normalize_house_name(&left.owner_name);
                let right_key = normalize_house_name(&right.owner_name);
                alliances
                    .entry(left_key.clone())
                    .or_default()
                    .insert(right_key.clone());
                alliances.entry(right_key).or_default().insert(left_key);
            }
        }
    }
    alliances
}

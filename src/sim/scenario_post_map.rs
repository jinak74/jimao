use crate::map::houses::HouseRoster;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::rule_policy::RulePolicy;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_make_stuff_up::ares_make_stuff_up_rules;
use crate::sim::ares_tiberium_storage::tiberium_gift;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::crates::CratePlacement;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::install_house_alliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::has_world_follow_ups;
use crate::sim::world::house_by_country_index;
use crate::sim::world::initialize_scenario_sight;
use crate::sim::world::install_bridge_runtime;
use crate::sim::world::opening_view_on_player_technos;
use crate::sim::world::{FrameEffects, Simulation};

pub(crate) struct ScenarioPostMapInput<'a> {
    pub(crate) map_width: u16,
    pub(crate) map_height: u16,

    pub(crate) fill_silos: bool,
    pub(crate) rules: &'a RuleSet,
    pub(crate) overlay_registry: &'a OverlayTypeRegistry,
    pub(crate) house_roster: &'a HouseRoster,

    pub(crate) construction_rules: RulePolicy,
    pub(crate) skirmish_session: Option<&'a crate::sim::scenario_bootstrap::MatchLaunchDescriptor>,

    pub(crate) campaign_map: Option<&'a crate::map::map_file::MapFile>,
    pub(crate) stage_home_global: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScenarioPostMapOutput {
    pub navigation_published: bool,
    pub crates: Option<CratePlacement>,
    pub(crate) ore_twinkle: crate::sim::ore_twinkle::OreTwinkleReceipt,

    pub opening_view_cell: Option<(u16, u16)>,

    pub opening_view_coord: Option<[i32; 3]>,
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) skirmish_order: [Option<ScenarioPostMapStep>; 4],
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScenarioPostMapStep {
    StartupCrates,
    AiOpeningCredits,
    LaunchAlliances,
    SpecialAllies,
}

#[cfg(test)]
thread_local! {

    static BEFORE_SPECIAL_ALLIES: std::cell::RefCell<Option<Box<dyn FnOnce(&Simulation)>>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(crate) fn observe_before_special_allies<R: 'static, T>(
    observe: impl FnOnce(&Simulation) -> R + 'static,
    load: impl FnOnce() -> T,
) -> (T, Option<R>) {
    let seen = std::rc::Rc::new(std::cell::RefCell::new(None));
    let sink = std::rc::Rc::clone(&seen);
    BEFORE_SPECIAL_ALLIES.with_borrow_mut(|hook| {
        assert!(hook.is_none(), "nested Special-House observers");
        *hook = Some(Box::new(move |sim| *sink.borrow_mut() = Some(observe(sim))));
    });
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            BEFORE_SPECIAL_ALLIES.with_borrow_mut(|hook| *hook = None);
        }
    }
    let reset = Reset;
    let result = load();
    drop(reset);
    (result, seen.take())
}

impl Simulation {

    pub(crate) fn finalize_scenario_post_map(
        &mut self,
        input: ScenarioPostMapInput<'_>,
    ) -> Result<ScenarioPostMapOutput, crate::sim::crates::RuntimeOverlayError> {

        let navigation_published = self.rebuild_dynamic_navigation(input.rules);
        let uses_launch_houses = !self.session.uses_campaign_world();

        #[cfg(any(test, feature = "test-support"))]
        let mut skirmish_order = [None; 4];
        let uses_match_crates = input.construction_rules.uses_match_crates();
        let crates =
            if uses_match_crates && (input.skirmish_session.is_some() || !uses_launch_houses) {
                let player_count = crate::sim::crates::human_player_count(&self.houses);
                #[cfg(any(test, feature = "test-support"))]
                {
                    skirmish_order[0] = Some(ScenarioPostMapStep::StartupCrates);
                }
                let placement = crate::sim::crates::place_scenario_start_crates(
                    self,
                    input.rules,
                    input.overlay_registry,
                    player_count,
                )?;

                Some(placement)
            } else {
                None
            };

        if self.session.rule_policy().runs_ai_strategy() {

            let frame = self.session.binary_frame() as i32;
            for house in self.houses.values_mut() {
                house.initialize_enemy_search_timer(frame, &input.rules.general);
            }
        }

        if let Some(descriptor) = input.skirmish_session {
            #[cfg(any(test, feature = "test-support"))]
            {
                skirmish_order[1] = Some(ScenarioPostMapStep::AiOpeningCredits);
            }
            crate::sim::scenario_bootstrap::apply_skirmish_ai_opening_credits(
                &mut self.houses,
                input.rules,
            );
            #[cfg(any(test, feature = "test-support"))]
            {
                skirmish_order[2] = Some(ScenarioPostMapStep::LaunchAlliances);
            }
            crate::sim::scenario_bootstrap::apply_skirmish_launch_alliances(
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
                descriptor.session(),
                input.rules,
            );
        } else {

            if self.session.campaign_mission_counter().is_none() && !uses_launch_houses {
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
                    crate::sim::house_diplomacy::HouseAllianceAdmission::Admitted(
                        input.house_roster.alliance_map(),
                    ),
                    input.rules,
                );
            }
        }
        self.apply_post_map_step_follow_ups(input.rules);

        let player_view = if uses_launch_houses {
            let network = self.session.execution_topology().is_lockstep();
            let cells = self.resolved_terrain.as_ref().map(|terrain| {
                crate::map::resolved_terrain::NativeCellQuery::for_local_input(terrain, network)
            });
            opening_view_on_player_technos(
                &self.substrate.entities,
                &self.session,
                &self.houses,
                cells.as_ref(),
            )
        } else {
            None
        };

        if uses_launch_houses {
            #[cfg(any(test, feature = "test-support"))]
            {
                skirmish_order[3] = Some(ScenarioPostMapStep::SpecialAllies);
            }
            #[cfg(test)]
            {
                let observe = BEFORE_SPECIAL_ALLIES.with_borrow_mut(Option::take);
                if let Some(observe) = observe {
                    observe(self);
                }
            }
            self.ally_special_house_with_every_house(&input);
            self.apply_post_map_step_follow_ups(input.rules);
        }

        if uses_launch_houses {
            Self::assign_secret_lab_production(
                &mut self.interner,
                &mut self.scenario_rng,
                &mut self.substrate,
                input.rules,
            );
        }

        if input.rules.ares() {
            ares_make_stuff_up_rules(
                &mut self.ares_made_up_rules,
                &mut self.scenario_rng,
                input.rules,
            );
        }

        if input.fill_silos {
            fill_silos(
                &self.substrate.entities,
                &self.interner,
                &self.session,
                &mut self.houses,
                input.rules,
            );
        }

        initialize_scenario_sight(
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
            crate::sim::world::UninitContext::new(input.rules),
        );
        self.apply_post_map_step_follow_ups(input.rules);

        if let (Some(terrain), Some(bridges)) =
            (self.resolved_terrain.as_mut(), self.bridge_state.as_ref())
        {
            crate::sim::bridge_state::gap_restamp::restamp_inactive_high_records(
                terrain,
                bridges.endpoint_records(),
                |_, index, flags| {
                    if let Some(index) = index {
                        self.real_cell_bridge_flags_0x1180
                            .set_allocated_cell(index, flags);
                    }
                },
            );
        }

        let ore_twinkle = self.run_post_load_ore_twinkle_pass(
            input.rules,
            input.overlay_registry,
            input.map_width,
            input.map_height,
        )?;

        let opening_view_cell = input.campaign_map.and_then(|map| {
            let incoming = input.stage_home_global.unwrap_or_else(|| {
                self.session
                    .campaign_restart_carry_over()
                    .is_some_and(|record| record.globals()[0])
            });
            let waypoint = if incoming {
                map.basic.alt_home_cell
            } else {
                map.basic.home_cell
            };
            u32::try_from(waypoint.unwrap_or(699)).ok().map(|index| {
                map.waypoints
                    .get(&index)
                    .map_or((0, 0), |waypoint| (waypoint.rx, waypoint.ry))
            })
        });

        self.apply_squad_alliances(input.rules, Some(input.overlay_registry));
        self.apply_post_map_step_follow_ups(input.rules);

        Self::retain_initial_house_technos(&self.substrate, &mut self.houses);

        Ok(ScenarioPostMapOutput {
            navigation_published,
            crates,
            ore_twinkle,
            opening_view_cell: opening_view_cell.or(player_view.map(|(_, cell)| cell)),
            opening_view_coord: player_view.map(|(coord, _)| coord),
            #[cfg(any(test, feature = "test-support"))]
            skirmish_order,
        })
    }

    fn apply_post_map_step_follow_ups(&mut self, rules: &RuleSet) {
        if has_world_follow_ups(&self.substrate.anims, &self.substrate.discovery_follow_ups) {
            self.apply_world_follow_ups(rules, &mut FrameEffects::default());
        }
    }
}

fn fill_silos(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &mut Houses,
    rules: &RuleSet,
) {
    let Some(value) = rules
        .tiberium_types
        .types()
        .first()
        .map(|tiberium| tiberium.value)
    else {
        log::warn!(
            "[Basic] FillSilos=yes, but the rules define no Tiberium type to fill the silos with"
        );
        return;
    };
    for owner in houses.order().to_vec() {
        let Some(gift) = tiberium_gift(entities, interner, session, &*houses, owner, 0, rules)
        else {
            continue;
        };
        let Some(house) = houses.get_mut(&owner) else {
            continue;
        };
        let mut budget = house.economy().available_money();
        let mut free = house.available_storage();
        while budget > value && free > 0 {
            let before = free;
            gift.give(
                house.economy_mut(),
                crate::util::native_x87::NativeF32Bits::ONE,
            );
            if gift.stores() {
                free = house.available_storage();
            }
            budget = budget.wrapping_sub(value);
            if value == 0 && free == before {
                break;
            }
        }
    }
}

impl Simulation {

    fn ally_special_house_with_every_house(&mut self, input: &ScenarioPostMapInput<'_>) {
        let Some(special) = input
            .rules
            .country_index_of_name("Special")
            .and_then(|country| {
                house_by_country_index(&self.interner, &self.houses, country, input.rules)
            })
        else {
            return;
        };
        let order = self.houses.order().to_vec();
        self.with_object_placement_scope(|sim| {
            for owner in order {
                if owner == special {
                    continue;
                }
                sim.make_ally(
                    owner,
                    special,
                    input.rules,
                    Some(input.overlay_registry),
                    &mut FrameEffects::default(),
                    false,
                );
                sim.make_ally(
                    special,
                    owner,
                    input.rules,
                    Some(input.overlay_registry),
                    &mut FrameEffects::default(),
                    false,
                );
            }
        });
    }
}

pub(crate) fn refresh_bridge_runtime_after_crate_mark(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    bridge_state_slot: &mut Option<crate::sim::bridge_state::BridgeRuntimeState>,
) -> bool {
    let Some((destroyable, bridge_strength)) = bridge_state_slot
        .as_ref()
        .map(|state| (state.is_destroyable(), state.bridge_strength()))
    else {
        return false;
    };
    let Some(terrain) = resolved_terrain else {
        return false;
    };
    let (Some(bounds), Some(size_height)) = (playfield_bounds, playfield_size_height) else {
        return false;
    };
    let bridges = crate::sim::bridge_state::BridgeRuntimeState::from_resolved_terrain_with_map_size(
        terrain,
        destroyable,
        bridge_strength,
        (bounds.base, size_height),
    );
    install_bridge_runtime(bridge_state_slot, bridges);
    true
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;

    use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};

    use crate::rules::ini_parser::IniFile;

    use crate::sim::overlay_grid::OverlayGrid;

    const MAP_SIZE: u16 = 8;

    fn post_map_rules_and_overlays() -> (RuleSet, OverlayTypeRegistry) {
        let ini = IniFile::from_str(
            "[General]\n\
             TiberiumGrows=yes\n\
             TiberiumSpreads=yes\n\
             [InfantryTypes]\n\
             [VehicleTypes]\n\
             [AircraftTypes]\n\
             [BuildingTypes]\n\
             [Tiberiums]\n\
             0=Riparius\n\
             [Riparius]\n\
             Image=1\n\
             Growth=2200\n\
             GrowthPercentage=.06\n\
             Spread=2200\n\
             SpreadPercentage=.06\n\
             [OverlayTypes]\n\
             0=TIBCELL\n\
             1=WOOD\n\
             2=WATER\n\
             [TIBCELL]\n\
             Tiberium=yes\n\
             [WOOD]\n\
             Crate=yes\n\
             [WATER]\n\
             Crate=yes\n\
             [CrateRules]\n\
             CrateImg=WOOD\n\
             WoodCrateImg=WOOD\n\
             WaterCrateImg=WATER\n\
             CrateMinimum=1\n\
             CrateMaximum=1\n",
        );
        let ini = crate::rules::tiberium_type::with_tiberium_image_slots(&ini);
        (
            RuleSet::from_ini(&ini).expect("post-map rules"),
            OverlayTypeRegistry::from_ini(&ini, None),
        )
    }

    fn flat_terrain() -> ResolvedTerrainGrid {
        crate::map::resolved_terrain::test_grid(MAP_SIZE, MAP_SIZE, |rx, ry| ResolvedTerrainCell {
            speed_costs: crate::map::resolved_terrain::TEST_OPEN_SPEED_COSTS,
            base_speed_costs: crate::map::resolved_terrain::TEST_OPEN_SPEED_COSTS,
            ..crate::map::resolved_terrain::test_tiberium_cell(rx, ry)
        })
    }

    fn twinkle_rules_and_overlays() -> (RuleSet, OverlayTypeRegistry) {
        let ini = IniFile::from_str(
            "[General]\n\
             OreTwinkle=TWNK1\n\
             TiberiumGrows=no\n\
             TiberiumSpreads=no\n\
             [AudioVisual]\n\
             OreTwinkleChance=2\n\
             [InfantryTypes]\n\
             [VehicleTypes]\n\
             [AircraftTypes]\n\
             [BuildingTypes]\n\
             [Tiberiums]\n\
             0=Riparius\n\
             [Riparius]\n\
             Image=1\n\
             Value=25\n\
             [OverlayTypes]\n\
             0=TIBCELL\n\
             [TIBCELL]\n\
             Tiberium=yes\n",
        );
        let ini = crate::rules::tiberium_type::with_tiberium_image_slots(&ini);
        let mut rules = RuleSet::from_ini(&ini).expect("twinkle rules");
        let mut art = crate::rules::art_data::ArtRegistry::from_ini(&IniFile::from_str(
            "[TWNK1]\nLoopCount=-1\nRandomLoopDelay=120,300\nDetailLevel=2\nHideIfNoOre=true\nRate=450\n",
        ));
        art.bind_anim_frame_count_for_test("TWNK1", 8);
        rules.replace_art_registry_for_test(art);
        (rules, OverlayTypeRegistry::from_ini(&ini, None))
    }

    fn generic_post_map_input<'a>(
        rules: &'a RuleSet,
        overlays: &'a OverlayTypeRegistry,
        house_roster: &'a HouseRoster,
    ) -> ScenarioPostMapInput<'a> {
        ScenarioPostMapInput {
            map_width: MAP_SIZE,
            map_height: MAP_SIZE,
            fill_silos: false,
            rules,
            overlay_registry: overlays,
            house_roster,
            construction_rules: RulePolicy::stock_campaign(),
            skirmish_session: None,
            campaign_map: None,
            stage_home_global: None,
        }
    }

    #[test]
    fn ai_hate_delay_initialization_respects_house_gates_and_campaigns() {
        use crate::sim::house_state::{HouseDifficulty, HouseState};
        use crate::sim::scenario_session::ScenarioGameMode;
        use crate::sim::timer::CdTimer;
        let ini = IniFile::from_str("[General]\nAIHateDelays=-7,0,70\n");
        let rules = RuleSet::from_ini(&ini).unwrap();
        let overlays = OverlayTypeRegistry::from_ini(&ini, None);
        let roster = HouseRoster::default();
        let mut sim = Simulation::new();
        sim.session.set_game_mode(ScenarioGameMode::Skirmish);
        let hard = sim.interner.intern("Hard");
        let easy = sim.interner.intern("Easy");
        let human = sim.interner.intern("Human");
        let passive = sim.interner.intern("Passive");
        for owner in [hard, easy, human, passive] {
            sim.houses
                .register(HouseState::new(owner, 0, None, owner == human, 0, 10));
        }
        sim.houses
            .get_mut(&hard)
            .unwrap()
            .set_difficulty_for_test(HouseDifficulty::Hard);
        sim.houses
            .get_mut(&easy)
            .unwrap()
            .set_difficulty_for_test(HouseDifficulty::Easy);
        sim.houses
            .get_mut(&easy)
            .unwrap()
            .set_player_control_for_test(true);
        sim.houses
            .get_mut(&passive)
            .unwrap()
            .set_multiplay_passive_for_test(true);
        let mut campaign = Simulation::new();
        let campaign_owner = campaign.interner.intern("Campaign");
        campaign
            .houses
            .register(HouseState::new(campaign_owner, 0, None, false, 0, 10));
        campaign.session.set_game_mode(ScenarioGameMode::Campaign);
        sim.session.set_binary_frame_for_test(17);
        sim.finalize_scenario_post_map(generic_post_map_input(&rules, &overlays, &roster))
            .unwrap();
        assert_eq!(
            *sim.houses[&hard].enemy_search_timer(),
            CdTimer::started(17, -7)
        );
        assert_eq!(
            *sim.houses[&easy].enemy_search_timer(),
            CdTimer::started(17, 70)
        );
        assert_eq!(
            *sim.houses[&human].enemy_search_timer(),
            CdTimer::started(0, 0)
        );
        assert_eq!(
            *sim.houses[&passive].enemy_search_timer(),
            CdTimer::started(0, 0)
        );
        campaign
            .finalize_scenario_post_map(generic_post_map_input(&rules, &overlays, &roster))
            .unwrap();
        assert_eq!(
            *campaign.houses[&campaign_owner].enemy_search_timer(),
            CdTimer::started(0, 0)
        );
        let delayed_hash = sim.state_hash();
        sim.houses
            .get_mut(&easy)
            .unwrap()
            .initialize_enemy_search_timer(18, &rules.general);
        assert_ne!(sim.state_hash(), delayed_hash);
    }

    fn special_ally_rules_and_overlays() -> (RuleSet, OverlayTypeRegistry) {
        let ini = IniFile::from_str(
            "[General]\n\
             TiberiumGrows=yes\n\
             TiberiumSpreads=yes\n\
             [MultiplayerDialogSettings]\n\
             AlliesAllowed=yes\n\
             [Sides]\n\
             GDI=Americans\n\
             Nod=Russians\n\
             Civilian=Neutral\n\
             Mutant=Special\n\
             [Countries]\n\
             0=Americans\n\
             1=Russians\n\
             2=Neutral\n\
             3=Special\n\
             [Neutral]\n\
             MultiplayPassive=yes\n\
             [Special]\n\
             MultiplayPassive=yes\n\
             [InfantryTypes]\n\
             [VehicleTypes]\n\
             [AircraftTypes]\n\
             [BuildingTypes]\n\
             [Tiberiums]\n\
             0=Riparius\n\
             [Riparius]\n\
             Image=1\n\
             [OverlayTypes]\n\
             0=TIBCELL\n\
             [TIBCELL]\n\
             Tiberium=yes\n",
        );
        let ini = crate::rules::tiberium_type::with_tiberium_image_slots(&ini);
        (
            RuleSet::from_ini(&ini).expect("special-ally rules"),
            OverlayTypeRegistry::from_ini(&ini, None),
        )
    }

    fn register_special_pass_houses(
        interner: &mut StringInterner,
        houses_owner: &mut Houses,
        rules: &RuleSet,
        houses: &[(&str, &str, bool)],
    ) {
        for &(name, country, human) in houses {
            let id = interner.intern(name);
            let side = rules.country_side_index(country).expect("country side").0;
            let country_id = interner.intern(country);
            let mut house =
                crate::sim::house_state::HouseState::new(id, side, Some(country_id), human, 0, 10);
            house.set_multiplay_passive_for_test(
                crate::sim::house_state::resolve_multiplay_passive(rules, Some(country)),
            );
            houses_owner.register(house);
        }
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn campaign_post_map_skips_random_secret_lab_assignment_on_retail_missions() {
        use crate::map::map_file::MapFile;
        use crate::rules::process_owner::NativeScenarioRulesPrefix;
        use crate::rules::retail_ini_fixture;
        use crate::sim::house_state::HouseState;
        use crate::sim::rng::trace_draws;
        use crate::sim::scenario_session::ScenarioGameMode;

        let Some((_, assets)) = retail_ini_fixture::retail_assets() else {
            return;
        };
        for (filename, reward) in [("SOV05UMD.MAP", "DESO"), ("SOV07TMD.MAP", "GTGCAN")] {
            let map = MapFile::from_bytes(assets.get_ref(filename).expect("retail campaign map"))
                .expect("retail campaign map parses");
            let prefix_name = filename.replace(".MAP", ".INI");
            let prefix = assets.resolve_ref(&prefix_name).map(|_| {
                crate::rules::retail_sources::select_ini(&assets, &prefix_name)
                    .expect("present campaign prefix parses")
                    .ini
            });
            let mut process = retail_ini_fixture::retail_rules_owner(&assets);
            let (rules, processed, art, _) = process
                .load_scenario(
                    NativeScenarioRulesPrefix::Campaign(prefix.as_ref()),
                    &map.ini,
                )
                .expect("production campaign rules reader")
                .into_parts();
            let overlays = OverlayTypeRegistry::from_ini(&processed, Some(&art));
            let lab_type = rules.object("CASLAB").expect("stock Secret Lab");
            assert!(lab_type.secret_lab().enabled());
            assert_eq!(
                lab_type
                    .secret_lab()
                    .production_override()
                    .map(|(_, name)| name),
                Some(reward),
                "{filename}: native map override remains authoritative"
            );
            assert_eq!(
                rules
                    .general
                    .secret_lab_choices()
                    .iter()
                    .map(Vec::len)
                    .sum::<usize>(),
                8
            );
            let labs: Vec<_> = map
                .entities
                .iter()
                .filter(|entity| entity.type_id == "CASLAB")
                .collect();
            assert_eq!(labs.len(), 1, "{filename}: placed stock Secret Lab");
            let mut sim = Simulation::with_seed(1);
            crate::sim::world::install_session_mode(
                &mut sim.session,
                &mut sim.mapgen_rng,
                ScenarioGameMode::Campaign,
            );
            crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
            sim.resolve_type_handles(&rules);
            let owner = sim.interner.intern(&labs[0].owner);
            sim.houses
                .register(HouseState::new(owner, 0, None, false, 0, 10));

            let lab = sim
                .spawn_object("CASLAB", &labs[0].owner, 10, 10, 0, &rules)
                .unwrap();
            let before =
                crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
            let roster = HouseRoster::default();
            let (_, draws) = trace_draws(|| {
                sim.finalize_scenario_post_map(generic_post_map_input(&rules, &overlays, &roster))
                    .unwrap()
            });
            assert!(
                draws.is_empty(),
                "{filename}: campaign skips Post_Map_Init's random reward pass"
            );
            assert_eq!(
                crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
                before,
                "{filename}: all three RNG streams"
            );
            assert_eq!(
                sim.substrate
                    .entities
                    .get(lab)
                    .unwrap()
                    .secret_lab_fallback(),
                None
            );
        }
    }

    #[test]
    fn campaign_opening_view_uses_the_saved_incoming_global_zero() {
        let Some(bytes) = crate::rules::retail_ini_fixture::retail_archive_bytes("SOV07TMD.MAP")
        else {
            return;
        };
        let map = crate::map::map_file::MapFile::from_bytes(&bytes).unwrap();
        assert_eq!(
            (map.basic.home_cell, map.basic.alt_home_cell),
            (Some(17), Some(699))
        );
        let (rules, overlays) = post_map_rules_and_overlays();
        let roster = HouseRoster::default();

        for (incoming, current, expected) in [(true, false, (107, 109)), (false, true, (149, 148))]
        {
            let mut previous = Simulation::new();
            Simulation::set_trigger_variable(
                &previous.session,
                &mut previous.scenario_rng,
                &mut previous.trigger_runtime,
                true,
                0,
                incoming,
            );
            let record = crate::sim::campaign_carry_over::save_campaign_carry_over(
                &previous.session,
                &previous.houses,
                &previous.trigger_runtime,
            );
            let mut sim = Simulation::from_descriptor(&Default::default());
            sim.session
                .initialize_campaign_startup(1, 7, None, 1, record, None)
                .unwrap();
            Simulation::set_trigger_variable(
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.trigger_runtime,
                true,
                0,
                current,
            );
            let saved = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "", 0);
            let mut loaded = crate::sim::snapshot::GameSnapshot::load(&saved)
                .unwrap()
                .sim;
            let before = crate::sim::world::rng_state(
                &loaded.scenario_rng,
                &loaded.main_rng,
                &loaded.mapgen_rng,
            );
            let mut input = generic_post_map_input(&rules, &overlays, &roster);
            input.campaign_map = Some(&map);
            let output = loaded.finalize_scenario_post_map(input).unwrap();
            assert_eq!(
                output.opening_view_cell,
                Some(expected),
                "incoming={incoming}, current={current}"
            );
            assert_eq!(
                output.opening_view_coord, None,
                "campaigns open on HomeCell"
            );
            assert_eq!(
                crate::sim::world::rng_state(
                    &loaded.scenario_rng,
                    &loaded.main_rng,
                    &loaded.mapgen_rng
                ),
                before
            );
        }
    }

    #[test]
    fn post_load_ore_twinkle_pass_rolls_each_resource_cell_in_native_order() {
        use crate::sim::native_identity::build_noncampaign_fresh_id_prefix;
        use crate::sim::ore_twinkle::OreTwinkleReceipt;
        use crate::sim::rng::SimRng;

        let (rules, overlays) = twinkle_rules_and_overlays();
        let seed = 0x0037_7EA5;
        let mut sim = Simulation::with_seed(seed);
        sim.session.set_map_width_for_test(MAP_SIZE);
        sim.session.set_map_height_for_test(MAP_SIZE);
        *sim.resolved_terrain = Some(flat_terrain());
        let mut overlay_grid = OverlayGrid::new(MAP_SIZE, MAP_SIZE);

        let ore_cells: [(u16, u16); 4] = [(7, 7), (3, 7), (7, 2), (5, 4)];
        for (rx, ry) in ore_cells {
            overlay_grid.place_overlay(rx, ry, 0, 3);
        }

        overlay_grid.place_overlay(1, 1, 0, 3);
        *sim.overlay_grid = Some(overlay_grid);
        *sim.native_unique_ids =
            Some(build_noncampaign_fresh_id_prefix(0, 0, 0, 0, 0, 0, 1, 1).into_cursor());
        let native_before = sim
            .native_unique_ids
            .as_ref()
            .expect("native cursor")
            .current_raw();
        let main_before = sim.main_rng.state();
        let roster = HouseRoster::default();

        let output = sim
            .finalize_scenario_post_map(generic_post_map_input(&rules, &overlays, &roster))
            .unwrap();

        let native_order: Vec<(u16, u16)> =
            crate::map::authored_overlay::NativeOverlayMapShape::new(8, 8)
                .recalc_cells()
                .into_iter()
                .filter_map(|(x, y)| {
                    let cell = (u16::try_from(x).ok()?, u16::try_from(y).ok()?);
                    ore_cells.contains(&cell).then_some(cell)
                })
                .collect();
        assert_eq!(native_order, vec![(5, 4), (7, 2), (3, 7), (7, 7)]);
        let mut expected = SimRng::new(seed);
        let mut expected_spawns = Vec::with_capacity(native_order.len());
        for cell in &native_order {
            if expected.next_range_u32_inclusive(0, 1) == 0 {
                expected_spawns.push(*cell);
            }
        }
        assert!(
            !expected_spawns.is_empty() && expected_spawns.len() < native_order.len(),
            "seed must exercise both roll outcomes: {expected_spawns:?}"
        );
        assert_eq!(sim.scenario_rng.state(), expected.state());
        assert_eq!(
            sim.main_rng.state(),
            main_before,
            "Main RNG is absent from this corridor"
        );
        assert_eq!(
            output.ore_twinkle,
            OreTwinkleReceipt {
                resource_cells_rolled: 4,
                spawned: expected_spawns.len() as u32,
                spawn_failures: 0,
                particle_system_id_consumed: true,
            }
        );
        let anims: Vec<((i32, i32, i32), i32, u32)> = sim
            .substrate
            .anims
            .iter()
            .map(|(_, anim)| {
                (
                    (
                        anim.world_coord().x,
                        anim.world_coord().y,
                        anim.world_coord().z,
                    ),
                    anim.native_unique_id(),
                    anim.draw_flags(),
                )
            })
            .collect();
        let expected_anims: Vec<((i32, i32, i32), i32, u32)> = expected_spawns
            .iter()
            .enumerate()
            .map(|(index, (rx, ry))| {
                (
                    (i32::from(*rx) * 256 + 128, i32::from(*ry) * 256 + 128, 0),

                    native_before.wrapping_add(2 + index as u32) as i32,
                    0x600,
                )
            })
            .collect();
        assert_eq!(anims, expected_anims);
    }

    #[test]
    fn post_map_allies_the_special_house_with_every_house_both_ways() {
        let (rules, overlays) = special_ally_rules_and_overlays();
        let mut sim = Simulation::with_seed(7);
        sim.install_session_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
        register_special_pass_houses(
            &mut sim.interner,
            &mut sim.houses,
            &rules,
            &[
                ("A", "Americans", false),
                ("B", "Americans", false),
                ("Special", "Special", false),
            ],
        );
        let roster = HouseRoster::default();
        let output = sim
            .finalize_scenario_post_map(generic_post_map_input(&rules, &overlays, &roster))
            .unwrap();
        let alliances = sim.house_alliances.as_map();
        for other in ["A", "B"] {
            assert!(
                crate::map::houses::are_houses_mutually_allied(alliances, "Special", other),
                "Special must leave mutually allied with {other}"
            );
        }
        assert!(
            !crate::map::houses::is_allied_with(alliances, "A", "B")
                && !crate::map::houses::is_allied_with(alliances, "B", "A"),
            "the Special loop must not ally the other Houses with each other"
        );
        assert_eq!(
            output.skirmish_order,
            [None, None, None, Some(ScenarioPostMapStep::SpecialAllies)],
            "the Special pass records itself after the launch alliances"
        );
    }

    #[test]
    fn post_map_finds_the_special_house_by_country() {
        let (rules, overlays) = special_ally_rules_and_overlays();
        let mut sim = Simulation::with_seed(7);
        sim.install_session_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
        register_special_pass_houses(
            &mut sim.interner,
            &mut sim.houses,
            &rules,
            &[
                ("Special", "Americans", false),
                ("Lab", "Special", false),
                ("A", "Americans", false),
            ],
        );
        let roster = HouseRoster::default();
        sim.finalize_scenario_post_map(generic_post_map_input(&rules, &overlays, &roster))
            .unwrap();
        let alliances = sim.house_alliances.as_map();
        for other in ["Special", "A"] {
            assert!(
                crate::map::houses::are_houses_mutually_allied(alliances, "Lab", other),
                "the Special Country's House must leave allied with {other}"
            );
        }
        assert!(
            !crate::map::houses::is_allied_with(alliances, "Special", "A"),
            "a House only named Special is not the pass's target"
        );
    }

    #[test]
    fn post_map_allies_special_despite_a_single_live_house_leaving_no_enemy() {
        let (rules, overlays) = special_ally_rules_and_overlays();
        let mut sim = Simulation::with_seed(7);
        sim.install_session_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
        register_special_pass_houses(
            &mut sim.interner,
            &mut sim.houses,
            &rules,
            &[("H", "Americans", false), ("Special", "Special", false)],
        );
        let roster = HouseRoster::default();
        sim.finalize_scenario_post_map(generic_post_map_input(&rules, &overlays, &roster))
            .unwrap();
        assert!(crate::map::houses::are_houses_mutually_allied(
            sim.house_alliances.as_map(),
            "Special",
            "H"
        ));
    }

    fn fill_silos_rules(value: Option<i32>, storage: i32) -> RuleSet {
        let tiberium = value.map_or(String::new(), |value| {
            format!("[Tiberiums]\n0=Riparius\n[Riparius]\nValue={value}\n")
        });
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "{tiberium}[BuildingTypes]\n0=SILO\n[SILO]\nStrength=300\nStorage={storage}\n"
        )))
        .unwrap()
    }

    fn fill_silos_house(
        sim: &mut Simulation,
        rules: &RuleSet,
        (name, human, credits, silo): (&str, bool, i32, bool),
    ) -> crate::sim::intern::InternedId {
        let owner = sim.interner.intern(name);
        let cell = 2 + 3 * sim.houses.order().len() as u16;
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, human, credits, 10,
            ));
        if silo {
            sim.spawn_object("SILO", name, cell, cell, 0, rules)
                .unwrap();
        }
        owner
    }

    fn finish_with_fill_silos(sim: &mut Simulation, rules: &RuleSet, fill: bool) {
        let overlays = OverlayTypeRegistry::from_ini(&IniFile::from_str(""), None);
        let roster = HouseRoster::default();
        let mut input = generic_post_map_input(rules, &overlays, &roster);
        input.fill_silos = fill;
        sim.finalize_scenario_post_map(input).unwrap();
    }

    #[test]
    fn ares_fill_silos_fills_a_human_house_silos() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = fill_silos_rules(Some(25), 3);
        let mut sim = Simulation::new();
        sim.install_session_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
        let human = fill_silos_house(&mut sim, &rules, ("Americans", true, 5000, true));
        let computer = fill_silos_house(&mut sim, &rules, ("Russians", false, 5000, true));
        finish_with_fill_silos(&mut sim, &rules, true);
        let stored = |owner| {
            let economy = sim.houses[&owner].economy();
            let store = economy.ares_storage().house_store().total_amount();
            (store, economy.credits(), economy.score())
        };
        assert_eq!(stored(human), (3, 5000, 15));
        assert_eq!(stored(computer), (0, 9975, 995));
    }

    #[test]
    fn fill_silos_ends_with_a_worthless_first_tiberium() {
        let rules = fill_silos_rules(Some(0), 1);
        let mut sim = Simulation::new();
        let owner = fill_silos_house(&mut sim, &rules, ("Americans", false, 100, true));
        finish_with_fill_silos(&mut sim, &rules, true);
        let economy = sim.houses[&owner].economy();
        assert_eq!((economy.credits(), economy.score()), (100, 5));
    }

    #[test]
    fn fill_silos_without_a_tiberium_type_fills_nothing() {
        let rules = fill_silos_rules(None, 1);
        assert!(rules.tiberium_types.types().is_empty());
        let mut sim = Simulation::new();
        let owner = fill_silos_house(&mut sim, &rules, ("Americans", false, 5000, true));
        finish_with_fill_silos(&mut sim, &rules, true);
        let economy = sim.houses[&owner].economy();
        assert_eq!((economy.credits(), economy.score()), (5000, 0));
    }
}

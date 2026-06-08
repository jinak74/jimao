use super::{EngineerBuildingAction, SimSoundEvent, Simulation, entry_test_fixture};
use crate::map::entities::EntityCategory;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::building_art::set_building_anim_slot;
use crate::sim::building_art::set_building_damage_state;
use crate::sim::combat::Health;
use crate::sim::command::Command;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::{HouseState, MatchStatistics};
use crate::sim::intern::InternedId;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};
use crate::sim::movement::run_walk_boundary;
use crate::sim::movement::{ground_pose, locomotor::MovementLayer};
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::CellListInsertion;
use crate::sim::power_system::PowerState;
use crate::sim::rng::{SimRng, trace_draws};
use serde_json::{Value, json};

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().expect("native signed scalar")).unwrap()
}

fn coord(value: &Value) -> DriveCoord {
    DriveCoord {
        x: int(&value[0]),
        y: int(&value[1]),
        z: int(&value[2]),
    }
}

fn install_rng(sim: &mut Simulation, native: &Value) {
    *sim.main_rng = SimRng::from_native_state_hex_for_test(native["main"].as_str().unwrap());
    *sim.mapgen_rng = SimRng::from_native_state_hex_for_test(native["mapgen"].as_str().unwrap());
    *sim.scenario_rng =
        SimRng::from_native_state_hex_for_test(native["scenario"].as_str().unwrap());
}

fn assert_rng(sim: &Simulation, native: &Value, boundary: &str) {
    for (name, rng) in [
        ("main", sim.main_rng.native_state_hex()),
        ("mapgen", sim.mapgen_rng.native_state_hex()),
        ("scenario", sim.scenario_rng.native_state_hex()),
    ] {

        assert!(
            rng == native[name].as_str().unwrap(),
            "{boundary}: full {name} logical state differs"
        );
    }
}

fn install_mission(entity: &mut GameEntity, native: &Value) {
    entity.mission.apply_test_fixture(MissionTestFixture {
        current: MissionId::from_raw(int(&native["current_mission"])),
        suspended: MissionId::NONE,
        queued: MissionId::from_raw(int(&native["queued_mission"])),
        movement_bypass_latch: 0,
        handler_state: 0,
        mission_start_frame: 0,
        ai_counter: 0,

        dispatch_timer: MissionDispatchTimer::from_raw(
            int(&native["mission_timer"][0]),
            int(&native["mission_timer"][2]),
        ),
    });
    entity
        .mission_leaf
        .set_infantry_doing_verified(int(&native["doing"]))
        .unwrap();
}

struct Fixture {
    sim: Simulation,
    rules: RuleSet,
    registry: OverlayTypeRegistry,
    building: u64,
    native_building: i32,
    engineers: Vec<u64>,
    houses: Vec<(i32, InternedId)>,
}

impl Fixture {
    fn new(route: &Value, native: &Value, threshold: &str) -> Self {

        let art = IniFile::from_str(
            "[GAPOWR]\nFoundation=2x2\nActiveAnim=GAPOWR_A\n\
             ActiveAnimDamaged=GAPOWR_AD\nActiveAnimZAdjust=-32\n\
             ActiveAnimYSort=362\nActiveAnimPoweredSpecial=true\n\
             ActiveAnimPowered=false\n[GAPOWR_A]\nImage=GAPOWR_A\n\
             Normalized=yes\nNewTheater=yes\nLayer=ground\nStart=0\n\
             LoopStart=0\nLoopEnd=8\nLoopCount=-1\nRate=220\nDetailLevel=2\n\
             [GAPOWR_AD]\nImage=GAPOWR_A\nNormalized=yes\nLayer=ground\n\
             Start=8\nLoopStart=8\nLoopEnd=16\nLoopCount=-1\nRate=220\n\
             DetailLevel=2\n[ENGINEER]\nSequence=EngineerSequence\n\
             Crawls=yes\nRemapable=yes\nFireUp=2\n[EngineerSequence]\n\
             Ready=0,1,1\nGuard=0,1,1\nWalk=8,6,6\n",
        );
        let name = route["name"].as_str().unwrap();

        let capture_scatter = native["routes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|route| route["name"] == "repair_order_enemy_owner_race")
            .unwrap()["arrivals"][0]["trace"]
            .as_array()
            .unwrap()
            .iter()
            .find(|event| event["kind"] == "scatter_original_mission_control")
            .unwrap()["scatter"]
            .clone();

        let engineer_sight = native["engineer_layers"]
            .as_array()
            .unwrap()
            .iter()
            .rev()
            .find_map(|layer| layer["physical_keys"]["ENGINEER"]["Sight"].as_str())
            .unwrap();

        let extra = format!(
            "[General]\nEngineerCaptureLevel={threshold}\n\
             [Capture]\nScatter={}\n\
             [ENGINEER]\nSight={engineer_sight}\n\
             [AudioVisual]\nConditionYellow=50%\nBuildingRepairedSound=BuildingRepaired\n\
             [Animations]\n82=GAPOWR_A\n83=GAPOWR_AD\n\
             [BuildingTypes]\n0=GAPOWR\n1=CABHUT\n[GAPOWR]\n\
             Strength=750\nCost=800\nPower=200\nCapturable={}\nRepairable=yes\n",
            if capture_scatter == 1 { "yes" } else { "no" },
            if name == "enemy_noncapturable_consumes" {
                "no"
            } else {
                "yes"
            }
        );
        let (mut sim, mut rules, registry) =
            entry_test_fixture::fixture_with_rules_and_fixed_art(&extra, &art);

        let mut sounds = String::from("[SoundList]\n");
        for sound in native["selected_sound_inputs"].as_array().unwrap() {
            sounds.push_str(&format!(
                "{}={}\n",
                int(&sound["fixture_index"]),
                sound["name"].as_str().unwrap()
            ));
        }
        rules.bind_type_sound_references(
            &IniFile::from_str(&extra),
            &crate::rules::sound_ini::SoundRegistry::from_ini(&IniFile::from_str(&sounds)),
        );

        let mut bound_animations = 0;
        for animation in native["native_anim_inputs"].as_array().unwrap() {
            let name = animation["name"].as_str().unwrap();
            if art.section(name).is_none() {
                continue;
            }
            rules.bind_anim_frame_count_for_test(name, int(&animation["raw_shp_frame_count"]));
            bound_animations += 1;
        }
        assert_eq!(bound_animations, 2);
        let owner = sim.interner.intern("Americans");
        let mut houses = Vec::new();
        for (index, house) in route["arrivals"][0]["before"]["houses"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
        {
            let id = if index == 0 {
                owner
            } else {
                sim.interner.intern("Second")
            };
            sim.houses
                .insert_for_test(HouseState::new(id, 0, None, index == 0, 5000, 10));
            houses.push((int(&house["pointer"]), id));
        }
        sim.session.set_current_house_for_test(Some(owner));

        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(
                int(&route["arrivals"][0]["before"]["game_mode"]) != 0,
            ),
        );
        if name == "allied_damaged" {
            sim.house_alliances_mut_for_test()
                .insert("AMERICANS".into(), ["SECOND".into()].into_iter().collect());
            sim.house_alliances_mut_for_test()
                .insert("SECOND".into(), ["AMERICANS".into()].into_iter().collect());
        }
        *sim.native_unique_ids = Some(NativeUniqueIdCursor::test_at_current_value(999));
        let building = sim
            .spawn_object("GAPOWR", "Americans", 10, 10, 0, &rules)
            .unwrap();
        let before = &route["arrivals"][0]["before"]["building"];
        {
            let entity = sim.substrate.entities.get_mut(building).unwrap();
            entity.finish_building_construction_for_test();
            entity.position.put_location(coord(&before["position"]));
            entity.health.set_for_test(int(&before["actual_hp"]));
            entity.estimated_health.reset(int(&before["estimated_hp"]));
            entity
                .building
                .repairing
                .set_for_test(before["paid_repair"] == 1);
            entity.sample_building_health_for_power();
        }
        set_building_anim_slot(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &sim.building_upgrade_art_names,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.expiry_listeners,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &sim.power_states,
            &mut sim.alpha_shapes,
            building,
            3,
            true,
            false,
            0,
            &rules,
        )
        .unwrap();
        set_building_damage_state(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &sim.building_upgrade_art_names,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.expiry_listeners,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &sim.power_states,
            &mut sim.alpha_shapes,
            building,
            true,
            &rules,
        );
        *sim.native_unique_ids = Some(NativeUniqueIdCursor::test_at_current_value(1));
        let mut engineers = Vec::new();
        for (index, command) in route["commands"].as_array().unwrap().iter().enumerate() {
            let id = sim
                .spawn_object("ENGINEER", "Americans", 9, 10 + index as u16, 0, &rules)
                .unwrap();
            assert_eq!(
                command["action"],
                native["original_action_controls"]["own_damaged_action"]
            );
            assert_eq!(
                sim.engineer_building_action(id, building, &rules),
                Some(EngineerBuildingAction::Repair(true))
            );
            assert!(
                (sim.apply_command_with_overlays(
                    crate::sim::command::CommandSender::Player(None),
                    "Americans",
                    &Command::CaptureBuilding {
                        engineer_id: id,
                        target_building_id: building,
                    },
                    &rules,
                    Some(&registry),
                    &mut crate::sim::world::FrameEffects::default()
                ))
                .is_ok()
            );

            sim.substrate.mission_commence_exact(id, 0).unwrap();
            let entity = sim.substrate.entities.get_mut(id).unwrap();
            assert_eq!(
                entity.mission.effective().raw(),
                int(&command["delivered_mission"])
            );
            assert_eq!(
                entity.navigation.nav_com(),
                Some(NavTargetRef::object(building))
            );
            install_mission(entity, &route["before_arrivals"][index]["engineer"]);
            engineers.push(id);
        }
        let new_owner = houses
            .iter()
            .find(|(pointer, _)| *pointer == int(&before["owner"]))
            .unwrap()
            .1;
        if new_owner != owner {

            sim.change_owner_with_rules(
                building,
                new_owner,
                &rules,
                Some(&registry),
                &mut crate::sim::world::FrameEffects::default(),
            );
            let entity = sim.substrate.entities.get_mut(building).unwrap();
            entity
                .building
                .repairing
                .set_for_test(before["paid_repair"] == 1);
            entity.building.has_been_captured.set_for_test(false);

            entity.apply_queued_building_body(0, sim.session.game_options());
        }
        if name == "enemy_selling_refusal" {
            let entity = sim.substrate.entities.get_mut(building).unwrap();
            entity.mission.apply_test_fixture(MissionTestFixture {
                current: MissionId::from_known(MissionType::Selling),
                suspended: MissionId::NONE,
                queued: MissionId::NONE,
                movement_bypass_latch: 0,
                handler_state: 0,
                mission_start_frame: 0,
                ai_counter: 0,
                dispatch_timer: MissionDispatchTimer::at_frame(0),
            });
        } else if name == "enemy_warped_refusal" {
            sim.substrate
                .entities
                .get_mut(building)
                .unwrap()
                .set_temporal_for_test(crate::sim::temporal::TemporalState::warped_by_for_test(
                    0xf001,
                ));
        } else if name == "missing_physical_building" {
            for y in 10..12 {
                for x in 10..12 {
                    sim.substrate.occupancy.remove(x, y, building);
                }
            }
        } else if name == "different_first_physical_building" {

            let other_owner = sim.interner.intern("UnregisteredPrior");
            let type_ref = sim.interner.intern("GAPOWR");
            let other = 90_000;
            let mut entity = GameEntity::new_at_frame_zero_for_test(
                other,
                10,
                10,
                0,
                0,
                other_owner,
                Health::new(374),
                type_ref,
                EntityCategory::Structure,
                0,
                5,
                false,
            );
            entity.lifecycle.set_object_alive_for_test(true);
            entity.lifecycle.set_in_limbo_for_test(false);
            sim.substrate.entities.insert(entity);
            sim.substrate.occupancy.remove(10, 10, building);
            for id in [other, building] {
                sim.substrate.occupancy.add(
                    10,
                    10,
                    id,
                    MovementLayer::Ground,
                    None,
                    CellListInsertion::AppendBuilding,
                );
            }
        }
        for (prior, (_, id)) in route["arrivals"][0]["before"]["houses"]
            .as_array()
            .unwrap()
            .iter()
            .zip(&houses)
        {
            let house = sim.houses.get_mut(id).unwrap();
            house.set_stats_for_test(MatchStatistics::from_totals_for_test(0, 0, 0, 0, 0));
            house.economy_mut().set_score_for_test(0);

            let mut house = serde_json::to_value(&sim.houses[id]).unwrap();
            house["discovered_by_current_house"] =
                json!(prior["first_current_viewer_discovery_1f4"] == 1);
            sim.houses
                .replace_for_test(serde_json::from_value(house).unwrap());
            let mut state = serde_json::to_value(PowerState::default()).unwrap();
            state["total_output"] = prior["power"].clone();
            state["total_drain"] = prior["drain"].clone();
            state["power_dirty"] = json!(prior["dirty"][0] == 1);
            state["radar_dirty"] = json!(prior["dirty"][1] == 1);
            sim.power_states
                .map_mut_for_test()
                .insert(*id, serde_json::from_value(state).unwrap());
        }

        let history = &before["discovery"];
        let discovery = &mut sim
            .substrate
            .entities
            .get_mut(building)
            .unwrap()
            .seldom
            .discovery;
        discovery.set_owned_by_current_house_for_test(history["owned_by_current_house"] == 1);
        discovery
            .set_discovered_by_current_house_for_test(history["discovered_by_current_house"] == 1);
        discovery.set_discovered_by_other_house_for_test(history["discovered_by_other_house"] == 1);
        sim.sound_events.clear_for_test();
        Self {
            sim,
            rules,
            registry,
            building,
            native_building: int(&route["commands"][0]["delivered_destination"]),
            engineers,
            houses,
        }
    }

    fn assert_building(&self, native: &Value, boundary: &str) {
        let entity = self.sim.substrate.entities.get(self.building).unwrap();
        assert_eq!(
            entity.health.current(),
            int(&native["actual_hp"]),
            "{boundary}: actual HP"
        );
        assert_eq!(
            entity.estimated_health.get(),
            int(&native["estimated_hp"]),
            "{boundary}: estimated HP"
        );
        assert_eq!(
            entity.building_power_health_sample(),
            Some(int(&native["sampled_hp"])),
            "{boundary}: retained HP sample"
        );
        assert_eq!(
            entity.building.repairing.is_on(),
            native["paid_repair"] == 1,
            "{boundary}: paid repair"
        );
        assert_eq!(
            entity.building_art.damage_state_active(),
            native["damaged_mode"] == 1,
            "{boundary}: damage mode"
        );
        assert_eq!(
            entity.owner(),
            self.houses
                .iter()
                .find(|(pointer, _)| *pointer == int(&native["owner"]))
                .unwrap()
                .1,
            "{boundary}: owner"
        );
        let history = &native["discovery"];
        assert_eq!(
            entity.seldom.discovery.owned_by_current_house(),
            history["owned_by_current_house"] == 1,
            "{boundary}: native41A owner classification"
        );
        assert_eq!(
            entity.seldom.discovery.discovered_by_current_house(),
            history["discovered_by_current_house"] == 1,
            "{boundary}: native41B current-viewer history"
        );
        assert_eq!(
            entity.seldom.discovery.discovered_by_other_house(),
            history["discovered_by_other_house"] == 1,
            "{boundary}: native41C other-viewer history"
        );
        let object = self.rules.object("GAPOWR").unwrap();
        let dimensions = object.foundation.dimensions();
        assert_eq!(
            [i32::from(dimensions.0), i32::from(dimensions.1)],
            [
                int(&native["foundation_dimensions"][0]),
                int(&native["foundation_dimensions"][1])
            ],
            "{boundary}: ART foundation"
        );
        assert_eq!(
            ground_pose::object_get_coords(entity, self.sim.resolved_terrain.as_ref()),
            coord(&native["get_coords"]),
            "{boundary}: Building GetCoords"
        );
        for slot in native["slots"].as_array().unwrap() {
            let anim = self
                .sim
                .anim(entity.building_art.anim_slots()[3].unwrap())
                .unwrap();
            assert_eq!(
                self.sim.resolve(anim.type_id()),
                slot["type_name"].as_str().unwrap(),
                "{boundary}: active/damaged ART consumer"
            );
        }
    }

    fn assert_houses(&self, native: &Value, boundary: &str) {
        let type_ref = self.sim.interner.get("GAPOWR").unwrap();
        for expected in native.as_array().unwrap() {
            let owner = self
                .houses
                .iter()
                .find(|(pointer, _)| *pointer == int(&expected["pointer"]))
                .unwrap()
                .1;
            let house = &self.sim.houses[&owner];

            let kills: u32 = expected["building_kills_by_house"]
                .as_array()
                .unwrap()
                .iter()
                .map(|n| int(n) as u32)
                .sum();
            assert_eq!(
                house.stats().buildings_killed(),
                kills,
                "{boundary}: capture kills"
            );
            assert_eq!(
                house.stats().buildings_lost(),
                int(&expected["building_losses"]) as u32,
                "{boundary}: capture loss"
            );
            assert_eq!(
                house.economy().score(),
                int(&expected["score"]),
                "{boundary}: shared score"
            );
            assert_eq!(
                house.building_capture_notified(),
                expected["captured_latch"] == 1,
                "{boundary}: trigger latch"
            );
            assert_eq!(
                house.discovered_by_current_house(),
                expected["first_current_viewer_discovery_1f4"] == 1,
                "{boundary}: nativeHouse1F4 current-viewer discovery"
            );
            assert_eq!(
                house
                    .tracking()
                    .owned_count(EntityCategory::Structure, type_ref),
                int(&expected["owned_building_count"]),
                "{boundary}: owned count"
            );
            assert_eq!(
                house
                    .tracking()
                    .active_count(EntityCategory::Structure, type_ref),
                int(&expected["live_building_count"]),
                "{boundary}: live count"
            );
            assert_eq!(
                house.tracking().buildings(),
                int(&expected["tracked_ordinary_buildings"]),
                "{boundary}: tracked buildings"
            );
            let list: Vec<u64> = expected["buildings"]
                .as_array()
                .unwrap()
                .iter()
                .map(|_| self.building)
                .collect();
            assert_eq!(
                house.base_projection().buildings(),
                list,
                "{boundary}: ordered House building list"
            );
            let power = &self.sim.power_states[&owner];
            assert_eq!(
                power.total_output(),
                int(&expected["power"]),
                "{boundary}: cached power"
            );
            assert_eq!(
                power.total_drain(),
                int(&expected["drain"]),
                "{boundary}: cached drain"
            );
            let serialized = serde_json::to_value(power).unwrap();
            assert_eq!(
                serialized["power_dirty"],
                expected["dirty"][0] == 1,
                "{boundary}: power dirty"
            );
            assert_eq!(
                serialized["radar_dirty"],
                expected["dirty"][1] == 1,
                "{boundary}: radar dirty"
            );
        }
    }

    fn prepare_paid_arrival(&mut self, index: usize, native: &Value) -> DriveCoord {
        let id = self.engineers[index];

        let head = DriveCoord::cell(10, 10 + index as u16, 0);
        run_walk_boundary(
            self.sim.playfield_bounds(),
            self.sim.object_placement_scope_depth(),
            &mut self.sim.substrate,
            &self.sim.interner,
            &self.sim.session,
            &self.sim.fog,
            &mut self.sim.lifecycle_test_events,
            &mut self.sim.houses,
            &mut self.sim.zone_grid,
            &mut self.sim.path_grid,
            &self.sim.structure_navigation_cells,
            &mut self.sim.resolved_terrain,
            &mut self.sim.overlay_grid,
            &mut self.sim.power_states,
            &self.sim.trigger_runtime,
            id,
            DriveCoord {
                x: head.x - 16,
                ..head
            },
            &self.rules,
            Some(&self.registry),
        );
        let entity = self.sim.substrate.entities.get_mut(id).unwrap();
        install_mission(entity, &native["engineer"]);
        let locomotor = entity.locomotor.as_mut().unwrap();
        assert_eq!(
            locomotor.walk_is_moving(),
            Some(native["engineer"]["locomotor"]["moving"] == 1)
        );
        locomotor.set_step_head(Some(head));
        install_rng(&mut self.sim, &native["rng"]);
        head
    }

    fn assert_arrival(&self, index: usize, native: &Value, boundary: &str) {
        self.assert_building(&native["building"], boundary);
        self.assert_houses(&native["houses"], boundary);
        let id = self.engineers[index];
        let entity = self.sim.substrate.entities.get(id).unwrap();
        let expected = &native["engineer"];
        assert_eq!(
            entity.health.current(),
            int(&expected["actual_hp"]),
            "{boundary}: Engineer HP"
        );
        assert_eq!(
            entity.lifecycle.object_alive(),
            expected["alive"] == 1,
            "{boundary}: Engineer alive"
        );
        assert_eq!(
            entity.lifecycle.in_limbo(),
            expected["limbo"] == 1,
            "{boundary}: Engineer limbo"
        );
        assert_eq!(
            entity.lifecycle.cell_marked(),
            expected["marked"] == 1,
            "{boundary}: cell mark"
        );
        assert_eq!(
            self.sim.logic_order().contains(&id),
            expected["logic_registered"] == 1,
            "{boundary}: Logic membership"
        );
        assert_eq!(
            entity.native_unique_id(),
            int(&expected["uid"]),
            "{boundary}: retained UID"
        );
        assert_eq!(
            ground_pose::position_world_coord(&entity.position),
            coord(&expected["position"]),
            "{boundary}: physical position"
        );
        assert_eq!(
            entity.mission.current().raw(),
            int(&expected["current_mission"]),
            "{boundary}: current mission"
        );
        assert_eq!(
            entity.mission.queued().raw(),
            int(&expected["queued_mission"]),
            "{boundary}: queued mission"
        );
        if int(&expected["destination"]) == self.native_building {
            assert_eq!(
                entity.navigation.nav_com(),
                Some(NavTargetRef::Object { id: self.building }),
                "{boundary}: retained object NavCom"
            );
        } else {

            assert!(
                matches!(entity.navigation.nav_com(), Some(NavTargetRef::Cell { .. })),
                "{boundary}: Scatter replaces object NavCom with Cell"
            );
        }
        assert_eq!(
            entity.mission.dispatch_timer().start_frame(),
            int(&expected["mission_timer"][0]),
            "{boundary}: mission timer anchor"
        );
        assert_eq!(
            entity.mission.dispatch_timer().delay(),
            int(&expected["mission_timer"][2]),
            "{boundary}: mission timer delay"
        );
        assert_eq!(
            entity.mission_leaf.as_infantry().unwrap().doing(),
            int(&expected["doing"]),
            "{boundary}: Doing"
        );
        let locomotor = entity.locomotor.as_ref().unwrap();
        assert_eq!(
            locomotor.walk_is_moving(),
            Some(expected["locomotor"]["moving"] == 1),
            "{boundary}: moving"
        );
        assert_eq!(locomotor.step_head(), None, "{boundary}: retired paid head");
        let class_count = (0..)
            .take_while(|index| {
                self.sim
                    .substrate
                    .entities
                    .infantry_registry_at(*index)
                    .is_some()
            })
            .count();
        assert_eq!(
            class_count,
            int(&native["infantry_registry_count"]) as usize,
            "{boundary}: retained class registry"
        );
        assert_eq!(
            self.sim.substrate.pending_delete.len(),
            int(&native["pending_delete_count"]) as usize,
            "{boundary}: deferred queue"
        );
        assert_rng(&self.sim, &native["rng"], boundary);
    }
}

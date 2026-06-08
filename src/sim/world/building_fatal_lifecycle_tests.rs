use super::{Simulation, entry_test_fixture};
use crate::map::entities::EntityCategory;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::building_art::set_building_damage_state;
use crate::sim::combat::{EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags, TargetKind};
use crate::sim::components::DriveCoord;
use crate::sim::house_state::{HouseState, MatchStatistics};
use crate::sim::intern::InternedId;
use crate::sim::mission::{MissionDispatchTimer, MissionId};
use crate::sim::movement::ground_pose;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::power_system::{self, PowerState};
use crate::sim::rng::SimRng;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::sim_navigation_rebuild::rebuild_dynamic_navigation;
use crate::util::save_codec;
use serde_json::{Value, json};

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().expect("native scalar")).unwrap()
}

fn coord(value: &Value) -> DriveCoord {
    DriveCoord {
        x: int(&value[0]),
        y: int(&value[1]),
        z: int(&value[2]),
    }
}

fn append_sections(text: &mut String, sections: &Value) {
    for (section, keys) in sections.as_object().expect("retained physical sections") {
        let Some(keys) = keys.as_object() else {
            continue;
        };
        text.push_str(&format!("[{section}]\n"));
        for (key, value) in keys {
            text.push_str(&format!("{key}={}\n", value.as_str().unwrap()));
        }
    }
}

fn assert_rng(sim: &Simulation, native: &Value, boundary: &str) {
    for (name, rng) in [
        ("scenario", sim.scenario_rng.native_state_hex()),
        ("main", sim.main_rng.native_state_hex()),
        ("mapgen", sim.mapgen_rng.native_state_hex()),
    ] {
        assert!(
            rng == native[name].as_str().unwrap(),
            "{boundary}: full {name} state"
        );
    }
}

struct Fixture {
    sim: Simulation,
    rules: RuleSet,
    registry: OverlayTypeRegistry,
    building: u64,
    unit: u64,
    houses: [InternedId; 2],
    receiver_birth_floor: i32,
}

impl Fixture {
    fn hit(&mut self) {
        let wh = self.sim.intern("AP");
        let damage = self.rules.weapon("105mm").unwrap().damage;
        let hit = EntityDamageEvent::direct_receiver(
            self.building,
            damage,
            0,
            RAD_NO_ATTACKER,
            None,
            wh,
            ReceiverCallFlags {
                ignore_defenses: false,
                arg6: false,
            },
        );
        self.sim.commit_noncombat_aoe_hits(
            &self.rules,
            Some(&self.registry),
            &[hit],
            &mut crate::sim::world::FrameEffects::default(),
        );
    }

    fn power_prefix(&mut self) {
        for house in self.houses {
            power_system::assess_house_power(
                self.sim.power_states.get_mut(&house).unwrap(),
                &self.sim.substrate.entities,
                self.sim.houses[&house].base_projection().buildings(),
                &self.rules,
                &self.sim.interner,
                self.sim.session.binary_frame(),
                false,
            );
        }
    }

    fn assert_live_frame(&self, route: &Value, native: &Value, boundary: &str) {
        self.assert_state(native, boundary);
        let building = self.sim.substrate.entities.get(self.building).unwrap();
        let stage = building.native_stage();
        assert_eq!(
            json!({
                "bstate": building.building_body_state().unwrap(),
                "done": building.building_ready_latch(),
                "mission": building.mission.current().raw(),
                "queued": building.mission.queued().raw(),
                "rate": stage.rate(),
                "stage": stage.value(),
                "status": building.mission.handler_state(),
                "timer": [stage.timer().start_frame(), stage.timer().duration()],
            }),
            native["building"]["building"],
            "{boundary}: Building body and mission",
        );
        assert_eq!(
            building.queued_building_body_state().unwrap(),
            int(&native["building"]["queued_bstate"]),
            "{boundary}: queued Building body",
        );
        assert_eq!(
            building.building.building_last_operational.is_operational(),
            native["building"]["old_operational"] == 1,
            "{boundary}: retained operational state",
        );
        assert_eq!(
            building.building_art.actually_placed(),
            native["building"]["placed"] == 1,
            "{boundary}: first-opening state",
        );
        let dispatch = building.mission.dispatch_timer();
        assert_eq!(
            [dispatch.start_frame(), dispatch.delay()],
            [
                int(&native["building"]["mission_timer"][0]),
                int(&native["building"]["mission_timer"][2])
            ],
            "{boundary}: Building dispatch timer",
        );
        assert_eq!(
            building.damage_fires.is_active(),
            native["damage_fire_active_5e8"] == 1,
            "{boundary}: damage-fire state"
        );

        self.assert_graph(route, native, boundary);
        self.assert_attacker(route, native, boundary);
        self.assert_occupation(native, boundary);
    }

    fn assert_graph(&self, route: &Value, native: &Value, boundary: &str) {

        let mut pointers = std::collections::BTreeMap::from([
            (
                route["before"]["attacker"]["target"].as_u64().unwrap(),
                int(&native["id"]),
            ),
            (
                route["before"]["attacker"]["pointer"].as_u64().unwrap(),
                int(&native["attacker"]["id"]),
            ),
            (
                route["shot"]["bullet"].as_u64().unwrap(),
                int(&route["shot"]["bullet_id"]),
            ),
        ]);
        for actor in native["building"]["anims"].as_array().unwrap() {
            pointers.insert(actor["pointer"].as_u64().unwrap(), int(&actor["native_id"]));
        }
        for actor in native["crew"].as_array().unwrap() {
            pointers.insert(actor["pointer"].as_u64().unwrap(), int(&actor["id"]));
        }
        if let Some(stock) = route.get("stock_runtime") {
            for call in stock["calls"].as_array().unwrap() {
                if call["kind"] == "smudge_constructor" {
                    let actor = &call["constructed_object"];
                    pointers.insert(actor["pointer"].as_u64().unwrap(), int(&actor["id"]));
                }
            }
        }
        let native_id = |id| self.native_id(id);
        let expected_logic: Vec<_> = native["building"]["logic"]
            .as_array()
            .unwrap()
            .iter()
            .map(|pointer| pointers[&pointer.as_u64().unwrap()])
            .collect();
        let actual_logic: Vec<_> = self
            .sim
            .logic_order()
            .iter()
            .copied()
            .map(native_id)
            .collect();
        assert_eq!(
            actual_logic, expected_logic,
            "{boundary}: dynamic Logic order"
        );
        let expected_pending: Vec<_> = native["pending"]
            .as_array()
            .unwrap()
            .iter()
            .map(|pointer| pointers[&pointer.as_u64().unwrap()])
            .collect();
        let actual_pending: Vec<_> = self
            .sim
            .substrate
            .pending_delete
            .object_tickets()
            .map(native_id)
            .collect();
        assert_eq!(
            actual_pending, expected_pending,
            "{boundary}: deferred retirement order"
        );
        if let Some(building) = self.sim.substrate.entities.get(self.building) {
            for (slots, key) in [
                (&building.building_art.anim_slots()[..], "slots"),
                (&building.damage_fires.anim_ids()[..], "damage_fire_slots"),
            ] {
                let expected = if key == "slots" {
                    &native["building"][key]
                } else {
                    &native[key]
                };
                let expected: Vec<_> = expected
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|pointer| {
                        let pointer = pointer.as_u64().unwrap();
                        (pointer != 0).then(|| pointers[&pointer])
                    })
                    .collect();
                let actual: Vec<_> = slots.iter().map(|id| id.map(native_id)).collect();
                assert_eq!(actual, expected, "{boundary}: {key}");
            }
        }
        assert_eq!(
            self.sim.substrate.anims.iter().count(),
            native["building"]["anims"].as_array().unwrap().len(),
            "{boundary}: retained Anim count"
        );
        for anim in native["building"]["anims"].as_array().unwrap() {
            let actual = self
                .sim
                .substrate
                .anims
                .iter()
                .map(|(_, a)| a)
                .find(|a| a.native_unique_id() == int(&anim["native_id"]))
                .unwrap();
            let mut runtime = anim["runtime"].clone();
            for key in [
                "first_ai_guard",
                "constructor_reverse",
                "inactive",
                "paused",
            ] {
                runtime[key] = json!(int(&runtime[key]) != 0);
            }
            runtime["frame_timer"] = json!({"start_frame": int(&runtime["frame_timer"][0]),
                "duration": int(&runtime["frame_timer"][1])});

            runtime["temporal_paused"] = json!(false);
            assert_eq!(
                serde_json::to_value(&actual.runtime()).unwrap(),
                runtime,
                "{boundary}: Anim{} runtime",
                actual.native_unique_id()
            );
            let owner = anim["owner_object"].as_u64().unwrap();
            let expected_owner = (owner != 0).then(|| pointers[&owner]);
            assert_eq!(
                actual.owner_entity().map(native_id),
                expected_owner,
                "{boundary}: Anim{} owner",
                actual.native_unique_id()
            );
            assert_eq!(
                actual.z_adjust(),
                int(&anim["z_adjust"]),
                "{boundary}: Anim{} depth",
                actual.native_unique_id()
            );
        }
    }

    fn assert_attacker(&self, route: &Value, native: &Value, boundary: &str) {
        let attacker = self.sim.substrate.entities.get(self.unit).unwrap();
        let expected = &native["attacker"];
        assert_eq!(
            [
                attacker.mission.current().raw(),
                attacker.mission.queued().raw(),
                attacker.mission.handler_state() as i32,
                attacker.mission.ai_counter() as i32
            ],
            [
                int(&expected["current_mission"]),
                int(&expected["queued_mission"]),
                int(&expected["mission_status"]),
                int(&expected["mission_visit_count"])
            ],
            "{boundary}: firer mission and visit count",
        );
        let dispatch = attacker.mission.dispatch_timer();
        assert_eq!(
            [dispatch.start_frame(), dispatch.delay()],
            [
                int(&expected["mission_timer"][0]),
                int(&expected["mission_timer"][2])
            ],
            "{boundary}: firer dispatch timer",
        );
        let target = expected["target"].as_u64().unwrap();
        if target != 0 {
            assert_eq!(
                target,
                route["before"]["attacker"]["target"].as_u64().unwrap()
            );
        }
        assert_eq!(
            attacker.attack_target.target(),
            (target != 0).then_some(TargetKind::Entity(self.building)),
            "{boundary}: firer target expiry",
        );
        assert_eq!(
            [
                attacker.passive_scan.timer().start_frame() as i32,
                attacker.passive_scan.timer().duration() as i32
            ],
            [
                int(&expected["passive_scan_timer"][0]),
                int(&expected["passive_scan_timer"][2])
            ],
            "{boundary}: firer passive targeting timer",
        );
        assert_eq!(
            attacker.body_facing.destination(),
            int(&expected["body_facing_words"][0]) as u16,
            "{boundary}: body facing"
        );
        assert_eq!(
            attacker.barrel_facing.unwrap().destination(),
            int(&expected["turret_facing_words"][0]) as u16,
            "{boundary}: turret facing"
        );
        assert_eq!(
            [
                attacker.seldom.rearm_timer.start_frame(),
                attacker.seldom.rearm_timer.duration()
            ],
            [
                int(&expected["rearm_timer"][0]),
                int(&expected["rearm_timer"][2])
            ],
            "{boundary}: rearm timer"
        );
        assert_eq!(
            attacker.last_fire_frame.frame(),
            i64::from(int(&expected["last_fire_frame"])),
            "{boundary}: firing timestamp"
        );
        assert_eq!(
            attacker.seldom.weapon_burst.index(),
            int(&expected["burst_index"]),
            "{boundary}: retained burst"
        );
    }

    fn assert_occupation(&self, native: &Value, boundary: &str) {
        for (cell, expected) in native["raw_foot_occupation"].as_object().unwrap() {
            let (x, y) = cell.split_once(',').unwrap();
            let (x, y) = (x.parse::<u16>().unwrap(), y.parse::<u16>().unwrap());
            assert_eq!(
                i32::from(self.sim.substrate.raw_cell_occupation.ground_bits(x, y)),
                int(&expected["ground"]),
                "{boundary}: {cell} ground occupation"
            );
            assert_eq!(
                i32::from(self.sim.substrate.raw_cell_occupation.deck_bits(x, y)),
                int(&expected["deck"]),
                "{boundary}: {cell} deck occupation"
            );
        }
    }

    fn assert_state(&self, native: &Value, boundary: &str) {
        let entity = self.sim.substrate.entities.get(self.building).unwrap();
        assert_eq!(
            entity.health.current(),
            int(&native["health"]),
            "{boundary}: actual health"
        );
        assert_eq!(
            entity.building_power_health_sample(),
            Some(int(&native["sampled_health"])),
            "{boundary}: sampled health"
        );
        assert_eq!(
            entity.lifecycle.object_alive(),
            native["alive"] == 1,
            "{boundary}: alive"
        );
        assert_eq!(
            entity.lifecycle.in_limbo(),
            native["limbo"] == 1,
            "{boundary}: limbo"
        );
        assert_eq!(
            entity.lifecycle.cell_marked(),
            native["marked"] == 1,
            "{boundary}: cell mark"
        );
        assert_eq!(
            self.sim
                .substrate
                .pending_delete
                .contains_object(&self.building),
            !native["pending"].as_array().unwrap().is_empty(),
            "{boundary}: pending retirement"
        );
        assert!(
            !object_placement_scope_active(*self.sim.object_placement_scope_depth),
            "{boundary}: escape bracket cleared"
        );
        assert_eq!(
            self.sim.native_unique_ids.as_ref().unwrap().current_raw(),
            int(&native["unique_id_cursor"]) as u32,
            "{boundary}: shared identity cursor"
        );
        let expected = native["building"]["anims"].as_array().unwrap();

        let floor = self.receiver_birth_floor;
        let actual: Vec<_> = self
            .sim
            .substrate
            .anims
            .iter()
            .map(|(_, a)| a)
            .filter(|a| a.native_unique_id() >= floor)
            .collect();
        let expected: Vec<_> = expected
            .iter()
            .filter(|a| int(&a["native_id"]) >= floor)
            .collect();
        assert_eq!(
            actual.len(),
            expected.len(),
            "{boundary}: frame{} receiver Anims; actual{:?}, native{:?}",
            int(&native["frame"]),
            actual
                .iter()
                .map(|anim| (
                    anim.native_unique_id(),
                    self.sim.interner.resolve(anim.type_id())
                ))
                .collect::<Vec<_>>(),
            expected
                .iter()
                .map(|anim| (int(&anim["native_id"]), anim["type_name"].as_str().unwrap()))
                .collect::<Vec<_>>(),
        );
        for (actual, native) in actual.iter().zip(expected) {
            assert_eq!(
                actual.native_unique_id(),
                int(&native["native_id"]),
                "{boundary}: Anim ID"
            );
            assert_eq!(
                self.sim.interner.resolve(actual.type_id()),
                native["type_name"].as_str().unwrap(),
                "{boundary}: Anim type"
            );
            assert_eq!(
                [
                    actual.world_coord().x,
                    actual.world_coord().y,
                    actual.world_coord().z
                ],
                [
                    int(&native["location"][0]),
                    int(&native["location"][1]),
                    int(&native["location"][2])
                ],
                "{boundary}: Anim coordinate"
            );
            assert_eq!(
                i32::from(actual.runtime().delay_remaining),
                int(&native["runtime"]["delay_remaining"]),
                "{boundary}: Anim delay"
            );
            assert_eq!(
                actual.draw_flags(),
                int(&native["draw_flags"]) as u32,
                "{boundary}: Anim flags"
            );
            if let Some(bounce) = &actual.bounce() {
                assert_eq!(
                    bounce.position().map(|v| v.bits()),
                    std::array::from_fn(
                        |i| native["bounce"]["position_bits"][i].as_u64().unwrap() as u32
                    ),
                    "{boundary}: Bounce position"
                );
                assert_eq!(
                    bounce.velocity().map(|v| v.bits()),
                    std::array::from_fn(
                        |i| native["bounce"]["velocity_bits"][i].as_u64().unwrap() as u32
                    ),
                    "{boundary}: Bounce velocity"
                );
            }
        }
        assert_rng(&self.sim, &native["rng"], boundary);
        let crew: Vec<_> = self
            .sim
            .substrate
            .entities
            .values()
            .filter(|e| e.category() == EntityCategory::Infantry)
            .collect();
        assert_eq!(
            crew.len(),
            native["crew"].as_array().unwrap().len(),
            "{boundary}: crew count"
        );
        for (actual, native) in crew.iter().zip(native["crew"].as_array().unwrap()) {
            assert_eq!(
                actual.native_unique_id(),
                int(&native["id"]),
                "{boundary}: crew constructor order"
            );
            assert_eq!(
                actual.health.current(),
                int(&native["health"]),
                "{boundary}: crew health"
            );
            assert_eq!(
                ground_pose::position_world_coord(&actual.position),
                coord(&native["position"]),
                "{boundary}: crew physical location"
            );
            assert_eq!(
                actual.mission.current().raw(),
                int(&native["current_mission"]),
                "{boundary}: crew current mission"
            );
            assert_eq!(
                actual.mission.queued().raw(),
                int(&native["queued_mission"]),
                "{boundary}: crew queued mission"
            );
            let dispatch = actual.mission.dispatch_timer();
            assert_eq!(
                [dispatch.start_frame(), dispatch.delay()],
                [
                    int(&native["mission_timer"][0]),
                    int(&native["mission_timer"][2])
                ],
                "{boundary}: crew dispatch timer",
            );
            assert_eq!(
                actual.mission_leaf.as_infantry().unwrap().doing(),
                int(&native["doing"]),
                "{boundary}: crew Doing"
            );
            assert_eq!(
                actual.locomotor.as_ref().unwrap().step_head(),
                Some(coord(&native["locomotor"]["head"])),
                "{boundary}: immediate Walk head"
            );
            let native_path: Vec<u8> = native["path"]
                .as_array()
                .unwrap()
                .iter()
                .map(|word| int(word) as u8)
                .take_while(|word| *word != u8::MAX)
                .collect();
            assert_eq!(
                actual.navigation.path_replay().remaining_directions(),
                native_path,
                "{boundary}: retained native path head"
            );
            let logic = self.sim.logic_order();
            let crew_slot = logic
                .iter()
                .position(|id| *id == actual.stable_id())
                .unwrap();
            assert!(
                self.sim
                    .substrate
                    .anims
                    .iter()
                    .filter(|(_, a)| a.native_unique_id() >= floor
                        && a.native_unique_id() < actual.native_unique_id()
                        && a.in_logic_vector())
                    .all(|(id, _)| logic.iter().position(|live| live == id).unwrap() < crew_slot),
                "{boundary}: death Anims admitted before crew"
            );
        }
        self.assert_houses(native, boundary);
    }

    fn assert_houses(&self, native: &Value, boundary: &str) {
        let type_ref = self.sim.interner.get("GAPOWR").unwrap();
        for (owner, native) in self.houses.iter().zip(native["houses"].as_array().unwrap()) {
            let house = &self.sim.houses[owner];
            assert_eq!(
                house
                    .tracking()
                    .active_count(EntityCategory::Structure, type_ref),
                int(&native["live_buildings"]),
                "{boundary}: live presence"
            );
            assert_eq!(
                house
                    .tracking()
                    .owned_count(EntityCategory::Structure, type_ref),
                int(&native["owned_buildings"]),
                "{boundary}: retained ownership"
            );
            assert_eq!(
                house.tracking().buildings(),
                int(&native["tracked_buildings"]),
                "{boundary}: tracking"
            );
            assert_eq!(
                house.stats().buildings_lost(),
                int(&native["losses"]) as u32,
                "{boundary}: losses"
            );
            assert_eq!(
                house.economy().score(),
                int(&native["score"]),
                "{boundary}: credit"
            );
            let power = &self.sim.power_states[owner];
            assert_eq!(
                power.total_output(),
                int(&native["power"]),
                "{boundary}: cached power"
            );
            let flags = serde_json::to_value(power).unwrap();
            assert_eq!(
                flags["power_dirty"],
                native["dirty"][0] == 1,
                "{boundary}: power dirty"
            );
            assert_eq!(
                flags["radar_dirty"],
                native["dirty"][1] == 1,
                "{boundary}: radar dirty"
            );
        }
    }

    fn native_id(&self, id: u64) -> i32 {
        self.sim
            .substrate
            .entities
            .get(id)
            .map(|e| e.native_unique_id())
            .or_else(|| {
                self.sim
                    .substrate
                    .anims
                    .get(id)
                    .map(|a| a.native_unique_id())
            })
            .or_else(|| self.sim.projectiles.get(id).map(|p| p.native_unique_id()))
            .or_else(|| {
                self.sim
                    .smudge_grid
                    .as_ref()?
                    .object(id)
                    .map(|s| s.native_unique_id())
            })
            .expect("retained observed native identity")
    }

    fn assert_stock_marks(&self, native: &Value) {
        let grid = self.sim.smudge_grid.as_ref().unwrap();
        let mut actual: Vec<_> = grid
            .iter_occupied()
            .map(|(x, y, cell)| {
                (
                    y,
                    x,
                    i32::from(cell.type_id.unwrap()),
                    i32::from(cell.frame_offset),
                )
            })
            .collect();
        actual.sort();
        let mut expected: Vec<_> = native["smudge_cells"]
            .as_array()
            .unwrap()
            .iter()
            .map(|cell| {
                (
                    int(&cell["cell"][1]) as u16,
                    int(&cell["cell"][0]) as u16,
                    int(&cell["type_index"]),
                    int(&cell["data"]),
                )
            })
            .collect();
        expected.sort();
        assert_eq!(actual, expected, "native persistent footprint");
    }

    fn assert_stock_normal_put(&mut self, route: &Value, native: &Value) {
        self.assert_stock_marks(&native["before"]);
        assert_rng(&self.sim, &native["before"]["rng"], "normal PUT prior");
        let owner_pointer = native["input"]["owner"]["pointer"].as_u64().unwrap();
        let owner_index = route["before"]["houses"]
            .as_array()
            .unwrap()
            .iter()
            .position(|house| house["pointer"].as_u64() == Some(owner_pointer))
            .expect("retained normal-PUT owner");
        let client = &native["client_priors"];
        assert_eq!(client["player_ptr"], native["input"]["owner"]["pointer"]);
        assert_eq!(
            self.sim.session.current_house(),
            Some(self.houses[owner_index])
        );

        self.sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(
                int(&client["game_mode"]) != 0,
            ),
        );
        let owner = self
            .sim
            .interner
            .resolve(self.houses[owner_index])
            .to_owned();
        let type_name = native["input"]["type_name"].as_str().unwrap();
        let rx = u16::try_from(int(&native["input"]["coords"][0])).unwrap();
        let ry = u16::try_from(int(&native["input"]["coords"][1])).unwrap();
        let facing = u8::try_from(int(&native["input"]["facing"])).unwrap();
        let xyz = coord(&native["source_coordinates"]["xyz"]);
        assert_eq!(xyz.z, 0, "selected normal-PUT fixture is flat level zero");

        let id = self
            .sim
            .construct_object_limbo_at_height(
                type_name,
                &owner,
                rx,
                ry,
                facing,
                0,
                &self.rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        assert_eq!(self.native_id(id), int(&native["constructor"]["native_id"]));
        assert_eq!(
            self.sim.substrate.entities.get(id).unwrap().owner(),
            self.houses[owner_index]
        );
        self.assert_stock_put_boundary(id, &native["after_constructor"], "normal PUT constructor");
        let outcome = self
            .sim
            .reveal_constructed_object_at_coord_with_overlay_context(
                id,
                xyz,
                facing,
                super::PlacementEvidence::MarkSucceeded,
                &self.rules,
                Some(&self.registry),
                &mut crate::sim::world::FrameEffects::default(),
            );
        assert_eq!(int(&native["unlimbo"]["result"]) & 255, 1);
        assert_eq!(
            outcome,
            Some(id),
            "whole normal Unlimbo admits the fresh object"
        );
        self.assert_stock_put_boundary(id, &native["after_unlimbo"], "normal PUT Unlimbo");

    }

    fn assert_stock_put_boundary(&self, id: u64, native: &Value, boundary: &str) {
        let actor = self.sim.substrate.entities.get(id).unwrap();
        let expected = &native["building"];
        let location = ground_pose::position_world_coord(&actor.position);
        let timer = actor.mission.dispatch_timer();
        assert_eq!(
            json!({
                "id": actor.native_unique_id(),
                "health": actor.health.current(),
                "sampled_health": actor.building_power_health_sample().unwrap(),
                "alive": u8::from(actor.lifecycle.object_alive()),
                "limbo": u8::from(actor.lifecycle.in_limbo()),
                "marked": u8::from(actor.lifecycle.cell_marked()),
                "logic": u8::from(self.sim.logic_order().contains(&id)),
                "placed": u8::from(actor.building_art.actually_placed()),
                "location": [location.x, location.y, location.z],
                "mission": [actor.mission.current().raw(), actor.mission.suspended().raw(), actor.mission.queued().raw()],
                "mission_timer": [timer.start_frame(), timer.delay()],
            }),
            json!({
                "id": expected["id"], "health": expected["health"],
                "sampled_health": expected["sampled_health"],
                "alive": expected["alive"], "limbo": expected["limbo"],
                "marked": expected["marked"], "logic": expected["logic"],
                "placed": expected["placed"], "location": expected["location"],
                "mission": [&expected["mission"][0], &expected["mission"][1], &expected["mission"][2]],
                "mission_timer": [&expected["mission_timer"][0], &expected["mission_timer"][2]],
            }),
            "{boundary}: normal Building constructor/Unlimbo state",
        );
        let expected_slots: Vec<_> = expected["anim_slots"]
            .as_array()
            .unwrap()
            .iter()
            .map(|pointer| {
                let pointer = pointer.as_u64().unwrap();
                if pointer == 0 {
                    return None;
                }
                let anim = native["anims"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|anim| anim["pointer"].as_u64() == Some(pointer))
                    .unwrap();
                let actual = self
                    .sim
                    .substrate
                    .anims
                    .iter()
                    .map(|(_, anim)| anim)
                    .find(|actual| actual.native_unique_id() == int(&anim["native_id"]))
                    .unwrap();

                let owner = match anim["owner_object"].as_u64().unwrap() {
                    0 => None,
                    pointer if Some(pointer) == expected["pointer"].as_u64() => Some(id),
                    _ => panic!("unretained normal-PUT slot Anim owner"),
                };
                assert_eq!(
                    actual.owner_entity(),
                    owner,
                    "{boundary}: slot Anim Object owner"
                );
                Some(int(&anim["native_id"]))
            })
            .collect();
        let slots: Vec<_> = actor
            .building_art
            .anim_slots()
            .iter()
            .map(|slot| slot.map(|id| self.native_id(id)))
            .collect();
        assert_eq!(
            slots, expected_slots,
            "{boundary}: actual attached-slot Anim identity"
        );
        for expected in native["anims"].as_array().unwrap() {
            let actual = self
                .sim
                .substrate
                .anims
                .iter()
                .map(|(_, anim)| anim)
                .find(|anim| anim.native_unique_id() == int(&expected["native_id"]))
                .unwrap();
            assert_eq!(
                self.sim.interner.resolve(actual.type_id()),
                expected["type_name"],
                "{boundary}: Anim type"
            );
        }
        assert_eq!(
            self.sim.substrate.anims.iter().count(),
            native["anims"].as_array().unwrap().len(),
            "{boundary}: Anim count"
        );
        self.assert_stock_marks(&native["stock"]);
        assert_eq!(
            self.sim.smudge_grid.as_ref().unwrap().object_count(),
            native["stock"]["smudge_object_count"].as_u64().unwrap() as usize,
            "{boundary}: transient Smudge count"
        );
        assert_eq!(
            self.sim.substrate.pending_delete.object_tickets().count(),
            native["stock"]["pending_count"].as_u64().unwrap() as usize,
            "{boundary}: pending count"
        );
        assert_eq!(
            self.sim.native_unique_ids.as_ref().unwrap().current_raw(),
            native["unique_id_cursor"].as_u64().unwrap() as u32,
            "{boundary}: shared cursor"
        );
        let passive = self
            .sim
            .substrate
            .entities
            .get(self.unit)
            .unwrap()
            .passive_scan
            .timer();
        assert_eq!(
            [passive.start_frame() as i32, passive.duration() as i32],
            [
                int(&native["attacker_passive_scan_timer"][0]),
                int(&native["attacker_passive_scan_timer"][2])
            ],
            "{boundary}: surviving attacker passive timer"
        );
        assert_rng(&self.sim, &native["stock"]["rng"], boundary);
    }

}

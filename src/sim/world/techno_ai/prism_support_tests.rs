use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::*;
use crate::map::resolved_terrain::test_flat_ground_grid;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::rules::ruleset::PrismSupportRules;
use crate::sim::combat::TargetKind;
use crate::sim::combat::receiver_fixture::with_building_fire_stub;
use crate::sim::mission::MissionDispatchTimer;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::projectile::{ProjectileCoord, ProjectilePayload};
use crate::sim::timer::{CdTimer, PAUSED_START_FRAME};
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use crate::util::fixed_math::SimFixed;

const FRAME: i32 = 200;

const ORIGIN: [i32; 3] = [3200, 3200, 0];

const IN_RANGE: i32 = 768;
const OUT_OF_RANGE: i32 = 4096;

const DELAY: i32 = 28;

const ROF: i32 = 45;

fn rules(support_range: i32, elite_range: Option<i32>, tower_keys: &str) -> RuleSet {
    let cells = |leptons: i32| f64::from(leptons) / 256.0;
    let elite = elite_range.map_or(String::new(), |range| {
        format!(
            "[PrismSupportElite]\nDamage=200\nROF=45\nRange={}\nProjectile=Beam\nWarhead=Prism\n",
            cells(range)
        )
    });
    let elite_key = if elite_range.is_some() {
        "EliteSecondary=PrismSupportElite\n"
    } else {
        ""
    };
    let tower = format!(
        "Image=TWRART\nStrength=600\nArmor=steel\nFoundation=1x1\nPowered=yes\nPower=-75\n\
         Primary=PrismShot\nSecondary=PrismSupport\n{elite_key}"
    );
    let twr = format!("{tower}{tower_keys}");
    let rules_ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[General]\nPrismType=TWR\nPrismSupportModifier=150%\nPrismSupportMax=8\n\
         PrismSupportDelay=45\n\
         [Guard]\nRate=.030\nAARate=.016\n\
         [Attack]\nRate=.016\nAARate=.016\n\
         [BuildingTypes]\n0=TWR\n1=OTHER\n2=SHED\n\
         [Animations]\n0=GAPRIS_A\n1=GAPRIS_AD\n\
         [TWR]\n{twr}\
         [OTHER]\n{tower}\
         [SHED]\nStrength=1000\nArmor=wood\nFoundation=1x1\n\
         [PrismShot]\nDamage=120\nROF=45\nRange=8\nProjectile=Beam\nWarhead=Prism\n\
         [PrismSupport]\nDamage=200\nROF=45\nRange={}\nProjectile=Beam\nWarhead=Prism\n\
         {elite}\
         [Beam]\nAG=yes\nInviso=yes\n\
         [Prism]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        cells(support_range)
    ));
    let art_ini = IniFile::from_str(
        "[TWRART]\nSpecialAnim=GAPRIS_A\nSpecialAnimDamaged=GAPRIS_AD\n\
         IsAnimDelayedFire=yes\nDelayedFireDelay=28\n\
         [GAPRIS_A]\nStart=0\nEnd=9\nRate=300\n\
         [GAPRIS_AD]\nImage=GAPRIS_A\nStart=10\nEnd=19\nRate=300\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini).unwrap();
    let mut art = crate::rules::art_data::ArtRegistry::from_ini(&art_ini);
    for name in ["GAPRIS_A", "GAPRIS_AD"] {
        art.bind_anim_frame_count_for_test(name, 20);
    }
    rules.install_art_data(art);
    rules
}

fn mission_of(name: &str) -> MissionId {
    match name {
        "none" => MissionId::NONE,
        "attack" => MissionId::from_known(MissionType::Attack),
        "guard" => MissionId::from_known(MissionType::Guard),
        "selling" => MissionId::from_known(MissionType::Selling),
        other => panic!("unexpected mission {other}"),
    }
}

fn delayed_fire(entity: &crate::sim::game_entity::GameEntity) -> (i64, i32) {
    match entity.building.pending_building_fire.pending() {
        None => (0, 0),
        Some(pending) => match pending.fire() {
            DelayedFire::Weapon(_) => (1, pending.remaining_ticks()),
            DelayedFire::SupportBeam { .. } => (2, pending.remaining_ticks()),
        },
    }
}

struct Fixture {
    sim: Simulation,
    rules: RuleSet,
    owner: crate::sim::intern::InternedId,
    buildings: BTreeMap<String, u64>,
    target: u64,

    mode_unheld: BTreeSet<u64>,
}

impl Fixture {
    fn new(input: &Value, first: &str) -> Self {
        let rules = rules(
            input["support_range"]
                .as_i64()
                .map_or(2048, |range| range as i32),
            input["elite_support_range"]
                .as_i64()
                .map(|range| range as i32),
            input["tower_keys"].as_str().unwrap_or(""),
        );
        let mut sim = Simulation::new();
        install_resolved_terrain_for_new_map(
            &mut sim.terrain_objects,
            &mut sim.houses,
            &mut sim.movement_pass_cache,
            &mut sim.resolved_terrain,
            &mut sim.shared_cell_dummy,
            &mut sim.real_cell_bridge_flags_0x1180,
            &mut sim.dynamic_terrain_cells,
            &mut sim.ice_cracks,
            test_flat_ground_grid(48),
        );
        crate::sim::arena_fixture::supply_native_map_keyed(&mut sim, "prism flat ground 48");
        let owner = sim.interner.intern("Americans");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, false, 0, 10,
            ));

        let target_owner = sim.interner.intern("Russians");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                target_owner,
                1,
                None,
                false,
                0,
                10,
            ));
        let mut buildings = BTreeMap::new();
        let mut spawned = Vec::new();
        let towers = input["towers"].as_array().cloned().unwrap_or_default();
        let named =
            std::iter::once((first.to_string(), "TWR", [0; 3])).chain(towers.iter().map(|tower| {
                let offset = tower["offset"].as_array().unwrap();
                let kind = if tower["type"] == "other" {
                    "OTHER"
                } else {
                    "TWR"
                };
                (
                    tower["name"].as_str().unwrap().to_string(),
                    kind,
                    [0, 1, 2].map(|axis| offset[axis].as_i64().unwrap() as i32),
                )
            }));
        for (index, (name, kind, offset)) in named.enumerate() {
            let rx = 2 + 2 * index as u16;
            let id = sim
                .spawn_object(kind, "Americans", rx, 40, 0, &rules)
                .unwrap_or_else(|| panic!("{name} spawns"));
            place(&mut sim, id, offset);
            buildings.insert(name, id);
            spawned.push(id);
        }

        assert_eq!(sim.houses[&owner].base_projection().buildings(), spawned);
        let target = sim
            .spawn_object("SHED", "Russians", 15, 12, 0, &rules)
            .unwrap();

        sim.power_states.map_mut_for_test().clear();
        sim.session.set_binary_frame_for_test(FRAME as u32);
        for &id in &spawned {
            let entity = sim.substrate.entities.get_mut(id).unwrap();
            assert!(
                entity.building_art.anim_slots().iter().all(Option::is_none),
                "the oracle's anim slots start empty"
            );
            entity.mission.apply_test_fixture(MissionTestFixture {
                current: mission_of("guard"),
                suspended: MissionId::NONE,
                queued: MissionId::NONE,
                movement_bypass_latch: 0,
                handler_state: 0,
                mission_start_frame: FRAME as u32,
                ai_counter: 0,
                dispatch_timer: MissionDispatchTimer::from_raw(FRAME, 0),
            });
            entity.mission_leaf.set_building_ready_latch(1);
            entity
                .seldom
                .rearm_timer
                .set_for_test(CdTimer::started(FRAME - 100, 0));
        }
        let mut fixture = Self {
            sim,
            rules,
            owner,
            buildings,
            target,
            mode_unheld: BTreeSet::new(),
        };
        fixture.move_target(IN_RANGE);
        let vector = input["vector"].as_array().or(input["order"].as_array());
        if let Some(vector) = vector {
            let ids = vector
                .iter()
                .map(|name| name.as_str().map_or(u64::MAX, |name| fixture.id(name)))
                .collect();
            fixture
                .sim
                .houses
                .get_mut(&owner)
                .unwrap()
                .base_projection_mut()
                .replace_buildings_for_test(ids);
        }
        fixture
    }

    fn id(&self, name: &str) -> u64 {
        self.buildings[name]
    }

    fn name(&self, id: u64) -> &str {
        self.buildings
            .iter()
            .find_map(|(name, &building)| (building == id).then_some(name.as_str()))
            .unwrap()
    }

    fn apply(&mut self, id: u64, state: &Value) {
        let target = self.target;
        let entity = self.sim.substrate.entities.get_mut(id).unwrap();
        if state["alive"] == false {
            entity.lifecycle.set_object_alive_for_test(false);
        }
        if let Some(health) = state["health"].as_u64() {
            entity.health.set_for_test(health as i32);
        }
        if state["mission"].is_string() || state["queued"].is_string() {
            entity.mission.apply_test_fixture(MissionTestFixture {
                current: mission_of(state["mission"].as_str().unwrap_or("guard")),
                suspended: MissionId::NONE,
                queued: mission_of(state["queued"].as_str().unwrap_or("none")),
                movement_bypass_latch: 0,
                handler_state: 0,
                mission_start_frame: FRAME as u32,
                ai_counter: 0,
                dispatch_timer: MissionDispatchTimer::from_raw(FRAME, 0),
            });
        }
        if let Some(aimed) = state["target"].as_bool() {
            entity
                .attack_target
                .set_for_test(aimed.then(|| TargetKind::Entity(target)));
        }
        if let Some(rearm) = state["rearm"].as_array() {
            let start = rearm[0]
                .as_i64()
                .map_or(PAUSED_START_FRAME, |relative| FRAME + relative as i32);
            entity
                .seldom
                .rearm_timer
                .set_for_test(CdTimer::started(start, rearm[1].as_i64().unwrap() as i32));
        }
        if state["drained"] == true {
            entity.drain.set_draining_me_for_test(Some(u64::MAX));
        }
        if let Some(count) = state["count"].as_i64() {
            entity
                .building
                .prism_support_count
                .set_for_test(count as i32);
        }
        if let Some(veterancy) = state["veterancy"].as_f64() {
            entity
                .veterancy
                .set_rank_for_test((veterancy * 100.0) as u16);
        }
        let countdown = state["countdown"].as_i64().unwrap_or(0) as i32;
        let payload = |axis: usize| state["payload"][axis].as_i64().unwrap_or(0) as i32;
        entity.building.pending_building_fire.set_for_test(
            match state["mode"].as_i64().unwrap_or(0) {
                0 if countdown == 0 => None,
                0 => {
                    self.mode_unheld.insert(id);
                    Some(PendingBuildingFire::new(
                        countdown,
                        DelayedFire::Weapon(WeaponSlot::Primary),
                    ))
                }
                1 => Some(PendingBuildingFire::new(
                    countdown,
                    DelayedFire::Weapon(if payload(0) == 1 {
                        WeaponSlot::Secondary
                    } else {
                        WeaponSlot::Primary
                    }),
                )),
                2 => Some(PendingBuildingFire::new(
                    countdown,
                    DelayedFire::SupportBeam {
                        to: ProjectileCoord::new(payload(0), payload(1), payload(2)),
                    },
                )),
                other => panic!("mode {other} has no JIM state"),
            },
        );
    }

    fn move_target(&mut self, east: i32) {
        let target = self.target;
        place(&mut self.sim, target, [east, 0, 0]);
    }

    fn unpower(&mut self) {
        let mut power_state = crate::sim::power_system::PowerState::default();
        power_state.set_total_output_for_test(0);
        power_state.set_total_drain_for_test(75);
        self.sim
            .power_states
            .map_mut_for_test()
            .insert(self.owner, power_state);
    }

    fn assert_state(&self, id: u64, native: &Value, at: &str) {
        let entity = self.sim.substrate.entities.get(id).unwrap();
        let name = self.name(id);
        let (mode, countdown) = delayed_fire(entity);
        assert_eq!(
            i64::from(entity.building.prism_support_count.count()),
            native["count"].as_i64().unwrap(),
            "{at} {name} count"
        );
        if !self.mode_unheld.contains(&id) {
            assert_eq!(mode, native["mode"].as_i64().unwrap(), "{at} {name} mode");
        }
        assert_eq!(
            i64::from(countdown),
            native["countdown"].as_i64().unwrap(),
            "{at} {name} countdown"
        );
        let rearm = &native["rearm"];
        assert_eq!(
            [
                entity.seldom.rearm_timer.start_frame(),
                entity.seldom.rearm_timer.duration()
            ],
            [0, 1].map(|index| rearm[index].as_i64().unwrap() as i32),
            "{at} {name} rearm"
        );
        if let Some(mission) = native["mission"].as_str() {
            assert_eq!(
                entity.mission.current(),
                mission_of(mission),
                "{at} {name} mission"
            );
        }
        assert_eq!(
            entity.attack_target.target(),
            native["target"]
                .as_str()
                .map(|_| TargetKind::Entity(self.target)),
            "{at} {name} target"
        );
        if let Some(counter) = native["turret_counter"].as_i64() {
            assert_eq!(
                i64::from(entity.turret_anim_frame.frame()),
                counter,
                "{at} {name} +0x148"
            );
        }
    }

    fn scenario_state(&self) -> crate::sim::rng::SimRngLogicalState {
        self.sim.scenario_rng.logical_state()
    }
}

fn place(sim: &mut Simulation, id: u64, offset: [i32; 3]) {
    let [x, y, z] = [0, 1, 2].map(|axis| ORIGIN[axis] + offset[axis]);
    let position = &mut sim.substrate.entities.get_mut(id).unwrap().position;
    position.set_rx_for_test((x >> 8) as u16);
    position.set_ry_for_test((y >> 8) as u16);
    position.set_sub_x_for_test(SimFixed::from_num(x & 0xFF));
    position.set_sub_y_for_test(SimFixed::from_num(y & 0xFF));
    position.set_exact_z_leptons_for_test(Some(z));
}

fn location(sim: &Simulation, id: u64) -> [i32; 3] {
    let coord = crate::sim::movement::ground_pose::position_world_coord(
        &sim.substrate.entities.get(id).unwrap().position,
    );
    [coord.x, coord.y, coord.z]
}

fn slot_anim(sim: &Simulation, id: u64, slot: usize) -> Option<String> {
    sim.substrate
        .entities
        .get(id)
        .unwrap()
        .building_art
        .anim_slots()[slot]
        .map(|anim| {
            sim.interner
                .resolve(sim.anim(anim).unwrap().type_id())
                .to_string()
        })
}

fn pending_fires(fixture: &Fixture) -> BTreeMap<u64, Option<PendingBuildingFire>> {
    fixture
        .buildings
        .values()
        .map(|&id| {
            let entity = fixture.sim.substrate.entities.get(id).unwrap();
            (id, entity.building.pending_building_fire.pending())
        })
        .collect()
}

fn apply_event(fixture: &mut Fixture, action: &str, building: u64) {
    let target = fixture.target;
    match action {

        "acquire" | "lose" => {
            let entity = fixture.sim.substrate.entities.get_mut(building).unwrap();
            entity
                .attack_target
                .set_for_test((action == "acquire").then(|| TargetKind::Entity(target)));
        }

        "stop" => {
            fixture
                .sim
                .assign_target_represented(
                    building,
                    None,
                    &fixture.rules,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .unwrap();
        }
        "out_of_range" => fixture.move_target(OUT_OF_RANGE),
        "in_range" => fixture.move_target(IN_RANGE),
        "unpower" => fixture.unpower(),
        other => panic!("cadence event {other}"),
    }
}

#[test]
fn ares_prism_modifier_retains_percent_across_map_layers_and_scales_one_shot() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let mut layers =
        RulesLayerStack::new(IniFile::from_str("[General]\nPrismSupportModifier=125%\n"));
    layers.push(
        RulesLayerKind::GameMode,
        IniFile::from_str("[General]\nName=Mode without a prism override\n"),
    );
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[General]\nName=Map without a prism override\n"),
    );
    let rules = RuleSet::from_processed_rules(&layers.process().unwrap()).unwrap();
    assert_eq!(rules.general.prism_support.modifier, 125);

    let mut fixture = Fixture::new(&serde_json::json!({}), "master");
    let master = fixture.id("master");

    let modifier = crate::rules::ares_prism_forwarding::PrismForwardingRules::default()
        .support_modifier(rules.general.prism_support.modifier);
    let reserve = |fixture: &mut Fixture, modifier| {
        fixture
            .sim
            .substrate
            .entities
            .get_mut(master)
            .unwrap()
            .seldom
            .ares
            .ares_prism
            .set_modifier_reserve_for_test(modifier);
    };
    reserve(&mut fixture, modifier);
    assert_eq!(
        fixture.sim.substrate.take_support_bonus(master, &rules),
        576
    );
    reserve(&mut fixture, 0);
    assert_eq!(
        fixture.sim.substrate.take_support_bonus(master, &rules),
        256
    );

    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[General]\nPrismSupportModifier=150%\n"),
    );
    let overridden = RuleSet::from_processed_rules(&layers.process().unwrap()).unwrap();
    assert_eq!(overridden.general.prism_support.modifier, 150);
}

fn network(fixture: &Fixture, id: u64) -> crate::sim::world::AresPrismForwarding {
    fixture
        .sim
        .substrate
        .entities
        .get(id)
        .unwrap()
        .seldom
        .ares
        .ares_prism
        .clone()
}

fn ares_attack(fixture: &mut Fixture, id: u64) {
    let target = TargetKind::Entity(fixture.target);
    attack_arm(
        &mut fixture.sim,
        id,
        &fixture.rules,
        target,
        0,
        FireError::Ok,
        &mut ObjectAiCtx::default(),
        &mut false,
    );
}

fn ares_visit(fixture: &mut Fixture, ids: &[u64]) {
    for &id in ids {
        process_delayed_fire(
            &mut fixture.sim,
            id,
            &fixture.rules,
            &mut ObjectAiCtx::default(),
            &mut false,
        );
    }
}

fn ares_beams(fixture: &Fixture) -> Vec<(i32, bool)> {
    fixture
        .sim
        .lifecycle_outputs
        .iter()
        .filter_map(|output| match output {
            crate::sim::world::LifecycleOutput::LaserCreated(birth) => {
                Some((birth.width, birth.supported))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn ares_prism_master_recruits_its_whole_network_in_one_visit() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let input = serde_json::json!({"towers": [
        {"name": "far", "offset": [2304, 0, 0]},
        {"name": "near", "offset": [512, 0, 0]},
        {"name": "out", "offset": [2305, 0, 0]},
        {"name": "other", "type": "other", "offset": [256, 0, 0]},
        {"name": "mid", "offset": [0, 768, 0]},
    ]});
    let mut fixture = Fixture::new(&input, "master");
    let master = fixture.id("master");
    fixture.apply(
        master,
        &serde_json::json!({"mission": "attack", "target": true}),
    );
    let draws = fixture.scenario_state();
    ares_attack(&mut fixture, master);
    assert_eq!(fixture.scenario_state(), draws, "no Scenario draw");
    let supporters = ["near", "mid", "far"].map(|name| fixture.id(name));
    assert_eq!(network(&fixture, master).senders(), supporters);
    assert_eq!(network(&fixture, master).charge_delay(), 1);
    let entity = fixture.sim.substrate.entities.get(master).unwrap();
    assert_eq!(
        entity.building.pending_building_fire.pending(),
        Some(PendingBuildingFire::new(
            DELAY,
            DelayedFire::Weapon(WeaponSlot::Primary)
        ))
    );
    assert_eq!(entity.building.prism_support_count.count(), 1);
    assert_eq!(slot_anim(&fixture.sim, master, 10), None);
    for &id in &supporters {
        let entity = fixture.sim.substrate.entities.get(id).unwrap();
        assert!(
            entity
                .building
                .pending_building_fire
                .pending()
                .is_some_and(|pending| {
                    pending.remaining_ticks() == DELAY
                        && matches!(pending.fire(), DelayedFire::SupportBeam { .. })
                })
        );
        assert_eq!(network(&fixture, id).support_target(), Some(master));
        assert_eq!(network(&fixture, id).charge_delay(), 0);
        assert_eq!(slot_anim(&fixture.sim, id, 10).as_deref(), Some("GAPRIS_A"));
    }
    for name in ["out", "other"] {
        let entity = fixture
            .sim
            .substrate
            .entities
            .get(fixture.id(name))
            .unwrap();
        assert!(
            entity.building.pending_building_fire.pending().is_none(),
            "{name}"
        );
    }

    ares_visit(&mut fixture, &[master]);
    assert_eq!(network(&fixture, master).charge_delay(), 0);
    assert_eq!(
        slot_anim(&fixture.sim, master, 10).as_deref(),
        Some("GAPRIS_A")
    );
    for _ in 0..DELAY {
        ares_visit(&mut fixture, &supporters);
    }
    assert_eq!(ares_beams(&fixture), [(3, false); 3]);

    for &id in &supporters {
        let entity = fixture.sim.substrate.entities.get(id).unwrap();
        assert!(entity.building.pending_building_fire.pending().is_none());
        let reload = entity.ammo_reload_timer();
        assert_eq!([reload.start_frame(), reload.duration()], [FRAME, 45]);
        assert_eq!(entity.seldom.rearm_timer.remaining(FRAME), 0);
    }
    assert!(network(&fixture, master).senders().is_empty());
    assert_eq!(
        fixture
            .sim
            .substrate
            .take_support_bonus(master, &fixture.rules),
        1408
    );
}

#[test]
fn ares_prism_chains_relay_their_reserves_to_the_master() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let input = serde_json::json!({
        "tower_keys": "PrismForwarding.MaxChainLength=2\n",
        "towers": [
            {"name": "end", "offset": [4000, 0, 0]},
            {"name": "link", "offset": [2000, 0, 0]},
        ],
    });
    let mut fixture = Fixture::new(&input, "master");
    let [master, link, end] = ["master", "link", "end"].map(|name| fixture.id(name));
    fixture.apply(
        master,
        &serde_json::json!({"mission": "attack", "target": true}),
    );
    ares_attack(&mut fixture, master);
    assert_eq!(network(&fixture, master).senders(), [link]);
    assert_eq!(network(&fixture, link).senders(), [end]);
    assert_eq!(network(&fixture, end).support_target(), Some(link));
    for (id, delay, links) in [(master, 2, 2), (link, 1, 1), (end, 0, 0)] {
        assert_eq!(network(&fixture, id).charge_delay(), delay);
        let entity = fixture.sim.substrate.entities.get(id).unwrap();
        assert_eq!(entity.building.prism_support_count.count(), links);
    }

    let bytes = crate::sim::snapshot::GameSnapshot::save(&fixture.sim, 1, 2, "prism.map", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    for id in [master, link, end] {
        let entity = restored.substrate.entities.get(id).unwrap();
        assert_eq!(entity.seldom.ares.ares_prism, network(&fixture, id));
    }
    let hash = restored.state_hash();
    restored
        .substrate
        .entities
        .get_mut(end)
        .unwrap()
        .seldom
        .ares
        .ares_prism = Default::default();
    assert_ne!(restored.state_hash(), hash);

    for _ in 0..=DELAY {
        ares_visit(&mut fixture, &[end, link]);
    }
    assert_eq!(ares_beams(&fixture), [(3, false), (5, false)]);
    assert_eq!(
        fixture
            .sim
            .substrate
            .take_support_bonus(master, &fixture.rules),
        ((2 * 150 + 100) * 256) / 100
    );
}

#[test]
fn ares_prism_break_support_and_a_sale_break_up_the_network() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let input = serde_json::json!({
        "tower_keys": "PrismForwarding.BreakSupport=yes\n",
        "towers": [
            {"name": "breaker", "offset": [0, 512, 0]},
            {"name": "loyal", "offset": [512, 0, 0]},
        ],
    });
    let mut fixture = Fixture::new(&input, "master");
    let [master, breaker, loyal] = ["master", "breaker", "loyal"].map(|name| fixture.id(name));
    fixture.apply(
        master,
        &serde_json::json!({"mission": "attack", "target": true}),
    );
    ares_attack(&mut fixture, master);
    assert_eq!(network(&fixture, master).senders(), [breaker, loyal]);
    ares_visit(&mut fixture, &[breaker, loyal]);
    let target = TargetKind::Entity(fixture.target);
    fixture
        .sim
        .substrate
        .entities
        .get_mut(breaker)
        .unwrap()
        .attack_target
        .set_for_test(Some(target));
    assert_eq!(
        fire_error_at(
            &fixture.sim.substrate.occupancy,
            &fixture.sim.substrate.entities,
            &fixture.sim.substrate.voxel_anims,
            &fixture.sim.interner,
            &fixture.sim.terrain_objects,
            &fixture.sim.session,
            &fixture.sim.fog,
            &fixture.sim.house_alliances,
            &fixture.sim.active_wave_links,
            &fixture.sim.houses,
            fixture.sim.resolved_terrain.as_ref(),
            fixture.sim.overlay_grid.as_ref(),
            &fixture.sim.power_states,
            &fixture.rules,
            breaker,
            Some(target),
            0,
            true,
        ),
        FireError::Ok
    );
    ares_attack(&mut fixture, breaker);
    let entity = fixture.sim.substrate.entities.get(breaker).unwrap();
    assert_eq!(
        entity.building.pending_building_fire.pending(),
        Some(PendingBuildingFire::new(
            DELAY - 1,
            DelayedFire::Weapon(WeaponSlot::Primary)
        ))
    );
    assert_eq!(network(&fixture, breaker).support_target(), None);
    assert_eq!(network(&fixture, master).senders(), [loyal]);

    let _ = crate::sim::production::sell_back(
        &mut fixture.sim,
        &fixture.rules,
        master,
        crate::sim::production::SellOrder::Player,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let entity = fixture.sim.substrate.entities.get(master).unwrap();
    assert!(entity.building.pending_building_fire.pending().is_none());
    assert!(network(&fixture, master).senders().is_empty());
    assert_eq!(network(&fixture, loyal).support_target(), None);
    for _ in 1..DELAY {
        ares_visit(&mut fixture, &[loyal]);
    }
    let entity = fixture.sim.substrate.entities.get(loyal).unwrap();
    assert!(entity.building.pending_building_fire.pending().is_none());
    assert!(ares_beams(&fixture).is_empty());
}

#[cfg(not(feature = "ares"))]
#[test]
fn npatch_prism_modifier_stays_stable_across_keyless_general_passes() {
    let rules_layer = || {
        IniFile::from_str(
            "[General]\nNPatch=yes\nPrismSupportModifier=130%\nVehicleParachute=VEHCHUTE\n",
        )
    };
    let modifier = |layers: RulesLayerStack| {
        let rules = RuleSet::from_processed_rules(&layers.process().unwrap()).unwrap();
        assert!(rules.npatch(), "the fixture key turns NPatch on");
        rules.prism_support_modifier()
    };
    let read_once = modifier(RulesLayerStack::new(rules_layer()));
    let mut layers = RulesLayerStack::new(rules_layer());
    layers.push(
        RulesLayerKind::GameMode,
        IniFile::from_str("[General]\nName=Mode without a prism override\n"),
    );
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[General]\nName=Map without a prism override\n"),
    );
    assert_eq!(modifier(layers), read_once);

    let never_named = modifier(RulesLayerStack::new(IniFile::from_str(
        "[General]\nNPatch=yes\nName=No prism key anywhere\nVehicleParachute=VEHCHUTE\n",
    )));
    assert_eq!(never_named, 100);
}

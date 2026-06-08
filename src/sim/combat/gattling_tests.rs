use serde_json::Value;

use super::{GattlingState, UnitFireOutcome};
use crate::rules::gattling_type::GattlingStages;
use crate::sim::combat::fire_error::FireError;
use crate::sim::combat::gattling::gattling_stop_sale_loop;
use crate::sim::movement::ground_pose::foot_set_location_marked;
use crate::sim::rng::SimRng;
use crate::util::native_x87::NativeF32Bits;

fn int(value: &Value) -> i64 {
    value
        .as_i64()
        .unwrap_or_else(|| panic!("integer expected: {value}"))
}

fn i32_of(value: &Value) -> i32 {
    int(value) as i32
}

fn elite_of(value: &Value) -> bool {
    let bits = match value {
        Value::String(hex) => {
            u32::from_str_radix(hex.trim_start_matches("0x"), 16).expect("float bits")
        }
        other => (other.as_f64().expect("veterancy") as f32).to_bits(),
    };
    crate::sim::combat::veterancy::rank_of(NativeF32Bits::from_bits(bits))
        == crate::sim::combat::veterancy::VeterancyRank::Elite
}

struct Type {
    stages: GattlingStages,
    weapons: Vec<Option<Vec<i64>>>,
    elite_weapons: Vec<Option<Vec<i64>>>,
}

impl Type {
    fn of(payload: &Value, input: &Value) -> Self {
        let mut table = payload["types"][input["type"].as_str().unwrap()].clone();
        if let Some(overrides) = input.get("type_overrides").and_then(Value::as_object) {
            for (key, value) in overrides {
                table[key] = value.clone();
            }
        }
        let six = |key: &str| -> [i32; 6] {
            let values: Vec<i32> = table[key].as_array().unwrap().iter().map(i32_of).collect();
            values.try_into().unwrap()
        };
        let weapons = |key: &str| -> Vec<Option<Vec<i64>>> {
            table[key]
                .as_array()
                .unwrap()
                .iter()
                .map(|weapon| {
                    (!weapon.is_null()).then(|| {

                        let items: Vec<i64> = weapon["report"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(int)
                            .collect();
                        match weapon.get("report_count") {
                            Some(count) if int(count) <= 0 => Vec::new(),
                            _ => items,
                        }
                    })
                })
                .collect()
        };
        Self {
            stages: GattlingStages::from_fields(
                i32_of(&table["weapon_stages"]),
                six("stage"),
                six("elite_stage"),
                i32_of(&table["rate_up"]),
                i32_of(&table["rate_down"]),
            ),
            weapons: weapons("weapons"),
            elite_weapons: weapons("elite_weapons"),
        }
    }

    fn report(&self, index: i32, elite: bool) -> Option<&Vec<i64>> {
        let slot = usize::try_from(index).ok()?;
        let elite_slot = elite
            .then(|| self.elite_weapons.get(slot).and_then(Option::as_ref))
            .flatten();
        elite_slot.or_else(|| self.weapons.get(slot).and_then(Option::as_ref))
    }
}

fn unit_fire_rules(is_gattling: bool, slot0: bool) -> crate::rules::ruleset::RuleSet {
    let mut text =
        String::from("[VehicleTypes]\n0=GTNK\n[InfantryTypes]\n[BuildingTypes]\n[AircraftTypes]\n");
    text.push_str(&format!(
        "[GTNK]\nStrength=300\nArmor=light\nTurret=yes\nIsGattling={}\nTurretCount=1\n\
         WeaponCount=6\nWeaponStages=3\nStage1=200\nStage2=400\nStage3=600\n\
         EliteStage1=100\nEliteStage2=200\nEliteStage3=300\nRateUp=1\nRateDown=50\n",
        if is_gattling { "yes" } else { "no" }
    ));
    for slot in 0..6 {
        if slot > 0 || slot0 {
            text.push_str(&format!(
                "Weapon{0}=W{1}\nEliteWeapon{0}=E{1}\n",
                slot + 1,
                slot
            ));
        }
    }
    for slot in 0..6 {
        text.push_str(&format!(
            "[W{slot}]\nDamage=25\nROF=16\nRange=6\nWarhead=WH\nReport=S{}\n\
             [E{slot}]\nDamage=25\nROF=16\nRange=6\nWarhead=WH\nReport=S{}\n",
            slot + 1,
            101 + slot
        ));
    }
    text.push_str("[WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n");
    crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(&text))
        .expect("gattling unit rules")
}

fn fire_error_of(code: i64) -> Option<FireError> {
    Some(match code {
        0 => FireError::Ok,
        1 => FireError::Ammo,
        2 => FireError::Facing,
        3 => FireError::Rearm,
        4 => FireError::Rotating,
        5 => FireError::Illegal,
        6 => FireError::Cant,
        7 => FireError::Moving,
        8 => FireError::Range,
        9 => FireError::Cloaked,
        10 => FireError::Busy,
        11 => FireError::MustDeploy,
        _ => return None,
    })
}

fn spin_rules() -> crate::rules::ruleset::RuleSet {
    let mut text = String::from(
        "[VehicleTypes]\n0=GTNK\n1=POST\n2=HOVR\n[InfantryTypes]\n[BuildingTypes]\n\
         [AircraftTypes]\n\
         [GTNK]\nStrength=300\nArmor=light\nSpeed=6\nTurret=yes\nROT=10\nIsGattling=yes\n\
         TurretCount=1\nWeaponCount=6\nWeaponStages=3\nStage1=200\nStage2=400\nStage3=600\n\
         EliteStage1=100\nEliteStage2=200\nEliteStage3=300\nRateUp=1\nRateDown=50\nSize=3\n\
         Sight=10\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
    );
    for slot in 0..6 {
        text.push_str(&format!("Weapon{}=G{slot}\n", slot + 1));
    }
    text.push_str(
        "[POST]\nStrength=30000\nArmor=heavy\n\
         [HOVR]\nStrength=300\nArmor=light\nSpeed=6\nPassengers=5\nSizeLimit=6\n\
         Locomotor={4A582742-9839-11D1-B709-00A024DDAFD1}\n",
    );
    for slot in 0..6 {
        text.push_str(&format!(
            "[G{slot}]\nDamage=1\nROF=16\nRange=6\nWarhead=WH\nReport=Loop{slot}\n"
        ));
    }
    text.push_str("[WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n");
    crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(&text))
        .expect("spin-up rules")
}

struct Spin {
    sim: crate::sim::world::Simulation,
    rules: crate::rules::ruleset::RuleSet,
    grid: crate::sim::pathfinding::PathGrid,
    tank: u64,
}

impl Spin {

    fn new() -> Self {
        let rules = spin_rules();
        let mut sim = crate::sim::world::Simulation::new();
        for (name, side, human) in [("YuriCountry", 2, true), ("Americans", 0, false)] {
            let id = sim.interner.intern(name);
            sim.houses
                .register(crate::sim::house_state::HouseState::new(
                    id, side, None, human, 0, 10,
                ));
        }
        let grid = crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
        let tank = sim
            .spawn_object("GTNK", "YuriCountry", 10, 10, 0, &rules)
            .expect("spawn GTNK");
        Self {
            sim,
            rules,
            grid,
            tank,
        }
    }

    fn spawn_post(&mut self) -> u64 {
        self.sim
            .spawn_object("POST", "Americans", 13, 10, 0, &self.rules)
            .expect("spawn POST")
    }

    fn order(&mut self, command: crate::sim::command::Command) {
        let owner = self.sim.interner.intern("YuriCountry");
        self.sim
            .queue_command(crate::sim::command::CommandEnvelope::new(
                owner,
                self.sim.session.tick() + 1,
                command,
            ));
        self.tick();
    }

    fn state(&self) -> GattlingState {
        self.sim.substrate.entities.get(self.tank).unwrap().gattling
    }

    fn tick(&mut self) -> (Vec<String>, Vec<crate::sim::world::SimSoundEvent>) {
        self.sim.fire_events.clear_for_test();
        self.sim.sound_events.clear_for_test();
        let commands = self.sim.take_due_commands();
        self.sim
            .advance_tick(&commands, Some(&self.rules), Some(&self.grid), None, 67);
        let fired = self
            .sim
            .fire_events
            .iter()
            .filter(|event| event.attacker_id == self.tank)
            .map(|event| {
                assert!(
                    event.report_sound_id.is_none(),
                    "a gattling type plays no per-shot report"
                );
                self.sim.interner.resolve(event.weapon_id).to_string()
            })
            .collect();
        let sounds = self
            .sim
            .sound_events
            .iter()
            .filter(|event| {
                matches!(
                    event,
                    crate::sim::world::SimSoundEvent::GattlingLoop { .. }
                        | crate::sim::world::SimSoundEvent::GattlingLoopStop { .. }
                        | crate::sim::world::SimSoundEvent::GattlingLoopRelease { .. }
                )
            })
            .cloned()
            .collect();
        (fired, sounds)
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn a_gattling_tank_spins_up_while_it_fights() {
    for ares_way in [false, true] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
        let mut spin = Spin::new();
        let post = spin.spawn_post();
        spin.order(crate::sim::command::Command::Attack {
            attacker_id: spin.tank,
            target_id: post,
        });
        let mut stage_ups = Vec::new();
        let mut weapons_by_stage: std::collections::BTreeMap<
            i32,
            std::collections::BTreeSet<String>,
        > = Default::default();
        let mut loops = Vec::new();
        let mut previous = spin.state();
        for frame in 0..620 {
            let stage_before = spin.state().stage();
            let (fired, sounds) = spin.tick();
            for weapon in fired {
                weapons_by_stage
                    .entry(stage_before)
                    .or_default()
                    .insert(weapon);
            }
            let now = spin.state();
            assert_eq!(
                now.value(),
                (previous.value() + 1).min(600),
                "frame {frame}: one point a frame up to the cap"
            );
            if now.stage() != previous.stage() {
                stage_ups.push((now.stage(), now.value()));
            }
            for sound in sounds {
                match sound {
                    crate::sim::world::SimSoundEvent::GattlingLoop { sound_id, .. } => {
                        loops.push(sound_id.name_in(&spin.rules).to_string());
                    }
                    crate::sim::world::SimSoundEvent::GattlingLoopStop { .. } => {
                        loops.push("stop".to_string());
                    }
                    _ => panic!("frame {frame}: no release while charging"),
                }
            }
            previous = now;
        }

        let stage_ups_at = if ares_way {
            [(1, 200), (2, 400)]
        } else {
            [(1, 201), (2, 401)]
        };
        assert_eq!(stage_ups, stage_ups_at);
        assert_eq!(previous.value(), 600);
        let stage_weapons =
            |stage: i32| -> Vec<String> { weapons_by_stage[&stage].iter().cloned().collect() };
        assert_eq!(stage_weapons(0), ["G0"]);
        assert_eq!(stage_weapons(1), ["G2"]);
        assert_eq!(stage_weapons(2), ["G4"]);

        assert_eq!(
            loops,
            [
                "stop", "Loop0", "stop", "stop", "Loop2", "stop", "stop", "Loop4"
            ]
        );
    }
}

#[test]
fn a_gattling_tank_winds_down_without_a_target() {
    use crate::sim::command::Command;
    let mut spin = Spin::new();
    spin.order(Command::ForceAttackCell {
        attacker_id: spin.tank,
        target_rx: 13,
        target_ry: 10,
    });
    for _ in 0..620 {
        spin.tick();
    }
    assert_eq!((spin.state().stage(), spin.state().value()), (2, 600));
    spin.order(Command::Stop {
        entity_id: spin.tank,
    });
    let mut timeline = Vec::new();
    let mut releases = 0;
    for _ in 0..13 {
        let (fired, sounds) = spin.tick();
        assert!(fired.is_empty());
        releases += sounds
            .iter()
            .filter(|sound| {
                matches!(
                    sound,
                    crate::sim::world::SimSoundEvent::GattlingLoopRelease { .. }
                )
            })
            .count();
        timeline.push((spin.state().stage(), spin.state().value()));
    }

    assert_eq!((timeline[3].0, timeline[4].0), (2, 1));
    assert_eq!((timeline[7].0, timeline[8].0), (1, 0));
    assert_eq!((timeline[10].1, timeline[11].1), (50, 0));
    assert_eq!(releases, timeline.len());
}

#[test]
fn a_gattling_tank_boards_with_its_spin_reset() {
    let mut spin = Spin::new();
    let hover = spin
        .sim
        .spawn_object("HOVR", "YuriCountry", 11, 10, 0, &spin.rules)
        .expect("spawn HOVR");

    let arrival = crate::sim::movement::ground_pose::position_world_coord(
        &spin.sim.substrate.entities.get(hover).unwrap().position,
    );
    foot_set_location_marked(
        spin.sim.playfield_bounds(),
        spin.sim.object_placement_scope_depth(),
        &mut spin.sim.substrate,
        &spin.sim.interner,
        &spin.sim.session,
        &spin.sim.fog,
        &mut spin.sim.lifecycle_test_events,
        &mut spin.sim.houses,
        &mut spin.sim.zone_grid,
        &mut spin.sim.path_grid,
        &spin.sim.structure_navigation_cells,
        &mut spin.sim.resolved_terrain,
        &mut spin.sim.overlay_grid,
        &mut spin.sim.power_states,
        &spin.sim.trigger_runtime,
        spin.tank,
        arrival,
        &spin.rules,
        None,
    );
    {
        let tank = spin.sim.substrate.entities.get_mut(spin.tank).unwrap();
        tank.gattling = GattlingState::from_fields(2, 600, true);
        tank.navigation
            .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::object(hover)));
        tank.mission.set_current_for_test(
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Enter),
            0,
        );
    }
    assert_eq!(
        crate::sim::radio::transmit(
            &mut spin.sim,
            spin.tank,
            hover,
            crate::sim::radio::RadioMessage::Hello,
            crate::sim::radio::RadioPayload::default(),
            &spin.rules,
            &mut crate::sim::world::FrameEffects::default(),
        ),
        crate::sim::radio::RadioResponse::Roger,
    );
    spin.sim.sound_events.clear_for_test();
    spin.sim
        .per_cell_process(
            spin.tank,
            crate::sim::movement::PerCellReason::Arrival,
            &spin.rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let tank = spin.sim.substrate.entities.get(spin.tank).unwrap();
    assert!(tank.passenger_role().is_inside_transport());
    assert_eq!((tank.gattling.stage(), tank.gattling.value()), (0, 0));
    assert_eq!(tank.mission.ai_counter(), 0);
    assert!(!tank.gattling.report_latch());
    let owner = super::gattling_sound_owner(spin.tank);
    assert!(spin.sim.sound_events.iter().any(|event| matches!(
        event,
        crate::sim::world::SimSoundEvent::GattlingLoopRelease { owner: released }
            if *released == owner
    )));
}

#[test]
fn gattling_state_round_trips_and_is_hashed() {
    let mut spin = Spin::new();
    spin.sim
        .substrate
        .entities
        .get_mut(spin.tank)
        .unwrap()
        .gattling = GattlingState::from_fields(1, 321, true);
    let bytes = crate::sim::snapshot::GameSnapshot::save(&spin.sim, 0, 0, "gattling", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .expect("snapshot")
        .sim;
    restored
        .restore_after_snapshot_load()
        .expect("gattling snapshot restores");
    let tank = restored.substrate.entities.get(spin.tank).unwrap();
    assert_eq!((tank.gattling.stage(), tank.gattling.value()), (1, 321));
    assert!(!tank.gattling.report_latch());
    let hashed = restored.state_hash();
    restored
        .substrate
        .entities
        .get_mut(spin.tank)
        .unwrap()
        .gattling = GattlingState::from_fields(1, 322, false);
    assert_ne!(restored.state_hash(), hashed, "the value is hashed");
}

#[test]
fn ares_cycle_hook_tests_the_charged_value_and_restarts_a_cyclic_type() {
    let table =
        GattlingStages::from_fields(3, [50, 100, 150, 0, 0, 0], [50, 100, 150, 0, 0, 0], 10, 5);
    let charge = |value, stage, ares_cycle| {
        let mut state = GattlingState::from_fields(stage, value, true);
        let mut stops = 0;
        let effects = state.increase(
            &table,
            false,
            1,
            ares_cycle,
            |_| Some(0),
            || stops += 1,
            || 0,
        );
        let stage_up = effects.stage_up;
        (
            state.stage(),
            state.value(),
            state.report_latch(),
            stage_up,
            stops,
        )
    };
    assert_eq!(charge(45, 0, None), (0, 55, true, false, 0));
    assert_eq!(charge(45, 0, Some(false)), (1, 55, false, true, 1));
    assert_eq!(charge(150, 2, Some(false)), (2, 150, true, false, 0));
    assert_eq!(charge(150, 2, Some(true)), (0, 0, false, false, 1));
}

#[test]
fn npatch_sale_stops_a_looping_gattling_report() {
    let rules = unit_fire_rules(true, true);
    let mut sim = crate::sim::world::Simulation::new();
    let id = sim
        .spawn_object("GTNK", "Americans", 10, 10, 0, &rules)
        .expect("spawn GTNK");
    sim.substrate.entities.get_mut(id).unwrap().gattling = GattlingState::from_fields(1, 600, true);
    gattling_stop_sale_loop(&mut sim.substrate.entities, &mut sim.sound_events, id);
    assert!(
        !sim.substrate
            .entities
            .get(id)
            .unwrap()
            .gattling
            .report_latched()
    );
    assert!(sim.sound_events.iter().any(|event| matches!(
        event,
        crate::sim::world::SimSoundEvent::GattlingLoopRelease { owner }
            if *owner == crate::sim::combat::gattling::gattling_sound_owner(id)
    )));
}

use std::sync::OnceLock;

use serde_json::{Value, json};

use super::dispatch_foot_mission;
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::combat::receiver_fixture::trace_fire_visits;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::mission::leaf::MissionLeafState;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionTimer};
use crate::sim::movement::ground_pose;
use crate::sim::movement::locomotion::piggyback::{LocomotorRuntimePayload, WalkRuntime};
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::radiation::RadiationState;
use crate::sim::rng::SimRng;
use crate::sim::stage::StageClass;
use crate::sim::timer::CdTimer;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::{ObjectAiCtx, Simulation};

fn signed(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn coordinate(value: &Value) -> DriveCoord {
    DriveCoord {
        x: signed(&value[0]),
        y: signed(&value[1]),
        z: signed(&value[2]),
    }
}

fn nonnull_coordinate(value: &Value) -> Option<DriveCoord> {
    let coord = coordinate(value);
    (coord != DriveCoord { x: 0, y: 0, z: 0 }).then_some(coord)
}

fn supplied_rules(input: &Value) -> RuleSet {
    let name = input["type_id"].as_str().unwrap();
    let mission = MissionId::from_raw(signed(&input["mission"]))
        .known()
        .unwrap();
    let range = f64::from(signed(&input["range"])) / 256.0;
    let secondary_range = input["secondary_range"]
        .as_i64()
        .map_or(range, |value| value as f64 / 256.0);
    let deploy_fire_weapon = i32::from(input["secondary_range"].is_number());
    let jumpjet = input["jumpjet"].as_i64().unwrap_or(0);
    let area_fire = i32::from(!input["secondary_range"].is_number());
    let ini = IniFile::from_str(&format!(
        "[AI]\nBlockagePathDelay={}\n[InfantryTypes]\n0={name}\n\
         [{name}]\nStrength=100\nSpeed=4\n\
         Locomotor={{4A582744-9839-11D1-B709-00A024DDAFD1}}\n\
         MobileFire=yes\nDeployer={}\nDeployedCrushable=no\nDeployFire={}\n\
         UndeployDelay={}\nImmuneToRadiation={}\nDeployFireWeapon={deploy_fire_weapon}\nJumpJet={jumpjet}\n\
         Primary=SUPPLIED0\nSecondary=SUPPLIED1\n\
         [{}]\nRate={}\n\
         [SUPPLIED0]\nDamage=1\nSpeed=50\nROF=50\nAreaFire={area_fire}\n\
         Projectile=SUPPLIED_PROJECTILE\nWarhead=SUPPLIED_WARHEAD\nRange={range}\nRadLevel={}\n\
         [SUPPLIED1]\nDamage=1\nSpeed=50\nROF=50\nAreaFire={area_fire}\n\
         Projectile=SUPPLIED_PROJECTILE\nWarhead=SUPPLIED_WARHEAD\nRange={secondary_range}\nRadLevel={}\n\
         [SUPPLIED_PROJECTILE]\nAA={area_fire}\nAG=yes\n\
         [SUPPLIED_WARHEAD]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        input["blockage_path_delay"],
        input["deployer"],
        input["deploy_fire"],
        input["undeploy_delay"],
        input["immune"],
        mission.ini_section(),
        input["mission_rate"],
        input["rad_level"],
        input["rad_level"],
    ));
    let mut counts = [signed(&input["count"]); 42];
    for row in input["counts"].as_array().unwrap() {
        counts[row[0].as_u64().unwrap() as usize] = signed(&row[1]);
    }
    let mut text = format!("[{name}]\nSequence=SuppliedSequence\n[SuppliedSequence]\n");
    for (action, count) in crate::rules::infantry_sequence::NATIVE_SEQUENCE_NAMES
        .iter()
        .zip(counts)
    {
        text.push_str(&format!("{action}=100,{count},6\n"));
    }
    let art = IniFile::from_str(&text);
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.install_art_data(ArtRegistry::from_ini(&art));
    let object = rules.object(name).unwrap();
    assert_eq!(object.deploy_fire, input["deploy_fire"] != 0);
    assert_eq!(object.immune_to_radiation, input["immune"] != 0);
    assert_eq!(object.undeploy_delay, signed(&input["undeploy_delay"]));
    assert_eq!(
        object.ammo, -1,
        "live Ammo0 is a separate generic Techno owner residual"
    );
    let weapon = rules.weapon("SUPPLIED1").unwrap();
    assert_eq!(
        weapon.range_leptons,
        input["secondary_range"]
            .as_i64()
            .unwrap_or_else(|| input["range"].as_i64().unwrap()) as i32
    );
    assert_eq!(weapon.rad_level, signed(&input["rad_level"]));
    for (action, count) in counts.into_iter().enumerate() {
        assert_eq!(
            rules
                .animation_sequence(name)
                .unwrap()
                .infantry_action(action as i32)
                .unwrap()
                .frames_per_facing,
            count
        );
    }
    rules
}

fn observation<'a>(observations: &'a [Value], phase: &str, row: &Value) -> &'a Value {
    let mut matches = observations.iter().filter(|state| state["phase"] == phase);
    let result = matches
        .next()
        .unwrap_or_else(|| panic!("{}: missing {phase} observation", row["input"]["name"]));
    assert!(
        matches.next().is_none(),
        "{}: duplicate {phase} visit",
        row["input"]["name"]
    );
    result
}

fn rng_streams(sim: &Simulation) -> Value {
    json!({"main": sim.main_rng.native_state_hex(), "scenario": sim.scenario_rng.native_state_hex(), "mapgen": sim.mapgen_rng.native_state_hex()})
}

fn assert_rng(sim: &Simulation, expected: &Value, name: &str) {
    let actual = rng_streams(sim);
    for stream in ["main", "scenario", "mapgen"] {
        assert_eq!(
            actual[stream], expected[stream],
            "{name}: complete {stream} RNG"
        );
    }
}

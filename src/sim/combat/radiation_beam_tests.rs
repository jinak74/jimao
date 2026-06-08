use crate::rules::ini_parser::IniFile;
use crate::rules::retail_ini_fixture::RetailBattleRules;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::Command;
use crate::sim::components::DriveCoord;
use crate::sim::projectile::{ProjectileCoord, ProjectileTarget};
use crate::sim::rng::SimRng;
use crate::sim::vision::FogState;
use crate::sim::world::{LifecycleOutput, Simulation};
use serde_json::Value;

use super::radiation_beam::CopiedBeamMode;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::path_grid_snapshot;

fn integer(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn xyz(value: &Value) -> [i32; 3] {
    std::array::from_fn(|axis| integer(&value[axis]))
}

fn rgb(value: &Value) -> [u8; 3] {
    std::array::from_fn(|channel| u8::try_from(integer(&value[channel])).unwrap())
}

fn coordinate(value: &Value) -> ProjectileCoord {
    let [x, y, z] = xyz(value);
    ProjectileCoord::new(x, y, z)
}

fn assert_selected_inputs(rules: &RuleSet, actor: &str, type_fields: &Value, expected: &Value) {
    let object = rules.object(actor).unwrap();
    assert_eq!(object.primary(), type_fields["primary"].as_str());
    assert_eq!(
        object.elite_primary(),
        type_fields["elite_primary"].as_str()
    );
    assert_eq!(object.strength, integer(&type_fields["strength"]));
    let art = super::fire_coord::firer_art(rules, object).unwrap();
    assert_eq!(
        <[i32; 3]>::from(object.weapon_flh(0, false)),
        xyz(&type_fields["primary_flh"])
    );
    assert_eq!(art.turret_offset, integer(&type_fields["turret_offset"]));
    for (name, expected) in expected["weapons"].as_object().unwrap() {
        let weapon = rules.weapon(name).unwrap();
        assert_eq!(weapon.damage, integer(&expected["damage"]), "{name} Damage");
        assert_eq!(
            weapon.range_leptons,
            integer(&expected["range"]),
            "{name} Range"
        );
        assert_eq!(
            weapon.projectile.as_deref(),
            expected["projectile"].as_str(),
            "{name} Projectile"
        );
        assert_eq!(
            weapon.warhead.as_deref(),
            expected["warhead"].as_str(),
            "{name} Warhead"
        );
        assert_eq!(
            weapon.is_laser,
            expected["is_laser"].as_bool().unwrap(),
            "{name} IsLaser"
        );
        assert_eq!(
            weapon.is_electric_bolt,
            expected["is_electric_bolt"].as_bool().unwrap(),
            "{name} IsElectricBolt"
        );
        assert_eq!(
            weapon.is_rad_beam,
            expected["is_rad_beam"].as_bool().unwrap(),
            "{name} IsRadBeam"
        );
        assert_eq!(
            weapon.is_rad_eruption,
            expected["is_rad_eruption"].as_bool().unwrap(),
            "{name} IsRadEruption"
        );
    }
    for (name, expected) in expected["warheads"].as_object().unwrap() {
        let warhead = rules.warhead(name).unwrap();
        assert_eq!(
            warhead.temporal,
            expected["temporal"].as_bool().unwrap(),
            "{name} Temporal"
        );
        assert_eq!(
            warhead.radiation,
            expected["radiation"].as_bool().unwrap(),
            "{name} Radiation"
        );
    }
}

fn place_native_actor(
    sim: &mut Simulation,
    rules: &RuleSet,
    actor: &str,
    owner: &str,
    at: &Value,
) -> u64 {
    let [x, y, z] = xyz(at);
    let id = sim
        .spawn_object(actor, owner, (x / 256) as u16, (y / 256) as u16, 0, rules)
        .unwrap();
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .position
        .put_location(DriveCoord { x, y, z });
    id
}

fn eruption_rules() -> Option<RetailBattleRules> {
    crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(&IniFile::from_str(
        "[DESO]\nPrimary=RadEruptionWeapon\n\n[RadEruptionWeapon]\nIsRadEruption=yes\nAreaFire=no\n",
    ))
}

#[test]
#[ignore = "slow; CI runs it"]
fn an_eruption_shot_creates_eight_kind2_beams_around_the_firer() {
    let Some(patched) = eruption_rules() else {
        return;
    };
    let rules = &patched.rules;
    let weapon = rules.weapon("RadEruptionWeapon").unwrap();
    assert!(weapon.is_rad_eruption && !weapon.is_rad_beam);
    let warhead = rules.warhead(weapon.warhead.as_deref().unwrap()).unwrap();
    assert_eq!(warhead.cell_spread_f64, 10.0);

    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0xC29D_E500);
    *sim.fog = FogState::new(32, 32);
    let owner = sim.interner.intern("Americans");
    sim.session.set_current_house_for_test(Some(owner));
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let source = sim
        .spawn_object("DESO", "Americans", 16, 16, 64, rules)
        .unwrap();
    let target = sim
        .spawn_object("MTNK", "Russians", 18, 16, 192, rules)
        .unwrap();
    sim.fog.mark_visible_for_owner(owner, 18, 16);
    assert!(sim.apply_command(
        "Americans",
        &Command::Attack {
            attacker_id: source,
            target_id: target
        },
        Some(rules),
    ));
    sim.lifecycle_outputs.clear_for_test();
    let grid = path_grid_snapshot(&sim.path_grid).unwrap();
    for _ in 0..32 {
        sim.advance_tick(&[], Some(rules), Some(&grid), None, 67);
        if !sim
            .fire_events
            .iter()
            .any(|shot| shot.attacker_id == source)
        {
            continue;
        }
        let from = super::world_fire::object_get_coords(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            source,
        )
        .unwrap();
        let births: Vec<_> = sim
            .lifecycle_outputs
            .iter()
            .filter_map(|output| match output {
                LifecycleOutput::RadiationBeamCreated(birth) => Some(*birth),
                _ => None,
            })
            .collect();
        assert_eq!(births.len(), 8);
        for birth in &births {
            assert!(birth.eruption);
            assert_eq!(
                (birth.from, birth.z_adjust, birth.color),
                (from, 0, [0, 255, 0])
            );
        }
        return;
    }
    panic!("the eruption DESO did not fire within 32 ticks");
}

#[test]
fn ares_beam_keys_and_weapon_index_shape_the_copied_beam() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[InfantryTypes]\n0=BEAMER\n1=MARK\n[BEAMER]\nPrimary=TINT\nSecondary=HOUSE\n\
             [MARK]\n[Radiation]\nRadColor=0,255,0\n\
             [TINT]\nIsRadBeam=yes\nBeam.Color=10,20,30\nBeam.Duration=7\nBeam.Amplitude=12.5\n\
             [HOUSE]\nIsRadBeam=yes\nBeam.IsHouseColor=yes\n",
        ),
        &IniFile::from_str("[BEAMER]\nPrimaryFireFLH=0,0,0\nSecondaryFireFLH=200,0,100\n"),
    )
    .unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let source = sim
        .spawn_object("BEAMER", "Americans", 16, 16, 64, &rules)
        .unwrap();
    let target = sim
        .spawn_object("MARK", "Russians", 20, 16, 0, &rules)
        .unwrap();
    let mut birth = |index: i32, weapon: &str| {
        sim.lifecycle_outputs.clear_for_test();
        super::radiation_beam::create(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &mut sim.lifecycle_outputs,
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            sim.session.binary_frame(),
            &rules,
            source,
            ProjectileTarget::Entity(target),
            CopiedBeamMode::Radiation,
            Some((index, rules.weapon(weapon).unwrap())),
        );
        let [LifecycleOutput::RadiationBeamCreated(birth)] = sim.lifecycle_outputs.as_slice()
        else {
            panic!("one copied beam");
        };
        *birth
    };
    let tinted = birth(0, "TINT");
    assert_eq!(tinted.color, [10, 20, 30]);
    assert_eq!(tinted.duration, 7);
    assert_eq!(f64::from_bits(tinted.amplitude.bits()), 12.5);
    assert_eq!(
        tinted.house_color,
        super::radiation_beam::BeamHouseColor::None
    );
    let house = birth(1, "HOUSE");
    assert_eq!((house.duration, house.color), (15, [0, 255, 0]));
    assert_eq!(
        house.house_color,
        super::radiation_beam::BeamHouseColor::House
    );
    assert_ne!(
        house.from,
        birth(0, "HOUSE").from,
        "FireAt's index picks the FLH"
    );
}

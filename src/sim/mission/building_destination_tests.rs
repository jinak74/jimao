use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::Health;
use crate::sim::combat::TargetKind;
use crate::sim::command::Command;
use crate::sim::components::NavTargetRef;
use crate::sim::game_entity::GameEntity;
use crate::sim::mission::MissionId;
use crate::sim::world::Simulation;
use serde_json::Value;

fn rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=FACTORY\n1=BARRACKS\n2=REPAIR\n3=CLONING\n\
         4=CONSTRUCTION_YARD\n5=ORDINARY\n6=AIRCRAFT_FACTORY\n\
         [FACTORY]\nFactory=UnitType\n\
         [BARRACKS]\nFactory=InfantryType\n\
         [REPAIR]\nUnitRepair=yes\n\
         [CLONING]\nCloning=yes\n\
         [CONSTRUCTION_YARD]\nConstructionYard=yes\n\
         [ORDINARY]\nStrength=1000\n\
         [AIRCRAFT_FACTORY]\nFactory=AircraftType\n",
    ))
    .unwrap()
}

fn target(label: &str, shape: u8) -> Option<NavTargetRef> {
    let id = match label {
        "null" => return None,
        "old" => 2,
        "new" => 3,
        _ => panic!("unknown native pointer label {label}"),
    };
    Some(match shape {
        0 => NavTargetRef::cell(40 + id as u16, 41),
        1 => NavTargetRef::object(id),
        _ => unreachable!(),
    })
}

fn fixture(input: &Value, shape: u8) -> Simulation {
    let mut sim = Simulation::new();
    sim.session.set_binary_frame_for_test(100);
    let owner = sim.interner.intern("Americans");
    let type_ref = sim
        .interner
        .intern(&input["profile"].as_str().unwrap().to_uppercase());
    let mut actor = GameEntity::new_at_frame_zero_for_test(
        1,
        10,
        20,
        0,
        0,
        owner,
        Health::new(1000),
        type_ref,
        EntityCategory::Structure,
        0,
        5,
        false,
    );
    actor
        .lifecycle
        .set_in_limbo_for_test(input["limbo"].as_bool().unwrap_or(false));
    actor
        .lifecycle
        .set_object_alive_for_test(input["alive"].as_bool().unwrap_or(true));
    actor
        .seldom
        .tether
        .set_for_test(input["tethered"].as_bool().unwrap_or(false).then_some(4));
    actor.set_archive_target(target("old", shape).map(TargetKind::from));

    actor
        .navigation
        .set_nav_com_for_test(Some(NavTargetRef::cell(70, 71)));
    actor
        .navigation
        .set_nav_com_aux_for_test(Some(NavTargetRef::cell(72, 73)));
    actor
        .navigation
        .set_nav_queue_for_test(vec![NavTargetRef::cell(74, 75)]);
    actor
        .navigation
        .set_pending_destination_setter_for_test(true);
    actor.navigation.path_runtime_mut().start_movement(40, 30);
    sim.substrate.entities.insert(actor);
    sim.substrate
        .mission_assign_exact(
            1,
            MissionId::from_raw(input["mission"].as_i64().unwrap_or(5) as i32),
            70,
        )
        .unwrap();
    sim
}

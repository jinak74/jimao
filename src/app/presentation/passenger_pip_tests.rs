use crate::rules::ruleset::RuleSet;
use crate::sim::command::Command;
use crate::sim::world::Simulation;

const OWNER: &str = "Americans";

fn frames(sim: &Simulation, rules: &RuleSet, transport: u64, hover: Option<u64>) -> Vec<usize> {
    let hash = sim.state_hash();
    let frame = crate::app::presentation::frame::PresentationFrame::of_test(sim, rules);
    let result = super::ui_overlays::scale_pip_draws(
        sim,
        frame.object(transport).unwrap(),
        hover,
        sim.interner().get(OWNER),
        rules,
    )
    .into_iter()
    .map(|pip| pip.frame)
    .collect();
    assert_eq!(
        sim.state_hash(),
        hash,
        "status queries cannot change retained simulation state"
    );
    result
}

pub(super) fn apply_native_size_override_for_test(
    rules: &mut RuleSet,
    size_override: &serde_json::Value,
) {
    let type_name = size_override["type_name"].as_str().unwrap();
    let bits = u64::from_str_radix(size_override["f64_bits"].as_str().unwrap(), 16).unwrap();
    rules.set_object_size_for_test(type_name, f64::from_bits(bits));
    assert_eq!(rules.object(type_name).unwrap().size.to_bits(), bits);
}

#[test]
fn a_slave_shows_the_load_it_carries() {
    use crate::sim::miner::{CargoBale, ResourceType};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let rules = &retail.rules;
    let slave_type = rules.object("SLAV").unwrap();
    assert_eq!(
        (slave_type.pip_scale, slave_type.storage),
        (crate::rules::object_type::PipScale::Tiberium, 4)
    );
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_arena(&mut sim, rules);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let slave = sim.spawn_object("SLAV", OWNER, 16, 16, 64, rules).unwrap();
    assert!(sim.entities().get(slave).unwrap().miner().is_none());
    assert!(sim.apply_command(
        OWNER,
        &Command::Select {
            entity_ids: vec![slave],
            additive: false,
        },
        Some(rules)
    ));
    for (ore, gems, expected) in [
        (0, 0, [0, 0, 0]),
        (1, 0, [2, 0, 0]),
        (3, 0, [2, 2, 0]),
        (4, 0, [2, 2, 2]),
        (2, 2, [5, 5, 2]),
    ] {
        let bale = |resource_type| CargoBale {
            tiberium_type: crate::rules::tiberium_type::TiberiumTypeId(match resource_type {
                ResourceType::Ore => 0,
                ResourceType::Gem => 1,
            }),
            resource_type,
            value: 0,
        };
        let cargo = std::iter::repeat_n(bale(ResourceType::Ore), ore)
            .chain(std::iter::repeat_n(bale(ResourceType::Gem), gems))
            .collect();
        *sim.entity_mut_for_test(slave).unwrap().seldom.slave =
            crate::sim::slave_manager::SlaveLink::for_test(None, cargo);
        assert_eq!(
            frames(&sim, rules, slave, None),
            expected,
            "{ore} ore, {gems} gems"
        );
    }
}

#[test]
fn ares_passenger_pips_clip_an_overfull_hold_and_step_once_after_the_gunner() {
    use crate::rules::ini_parser::IniFile;
    use crate::sim::passenger::{PassengerCargo, PassengerRole};

    let _ares = crate::rules::ares_switch::read_ares_way(true);

    let draws = |carrier_keys: &str| {
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[VehicleTypes]\n0=CARRIER\n1=TANK\n\
             [CARRIER]\nStrength=100\nArmor=heavy\nSpeed=4\nPassengers=3\n\
             PipScale=Passengers\nSizeLimit=4\n{carrier_keys}\
             [TANK]\nStrength=100\nArmor=heavy\nSpeed=4\nSize=4\n"
        )))
        .expect("carrier and passenger rules");
        let mut sim = Simulation::new();
        crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let carrier = sim
            .spawn_object("CARRIER", OWNER, 16, 16, 64, &rules)
            .unwrap();
        let tank = sim.spawn_object("TANK", OWNER, 16, 15, 64, &rules).unwrap();
        let mut cargo = PassengerCargo::new(3, 4.0);
        cargo.board_forced_chain(&[(tank, 4.0)]);
        sim.entity_mut_for_test(carrier)
            .unwrap()
            .set_passenger_role_for_test(PassengerRole::transport(cargo));
        assert!(sim.apply_command(
            OWNER,
            &Command::Select {
                entity_ids: vec![carrier],
                additive: false,
            },
            Some(&rules)
        ));
        let record =
            crate::app::presentation::frame::ObjectRecord::of_test_sim(&sim, &rules, carrier);
        super::ui_overlays::scale_pip_draws(&sim, &record, None, sim.interner().get(OWNER), &rules)
            .into_iter()
            .map(|pip| (pip.frame, pip.slot))
            .collect::<Vec<_>>()
    };
    assert_eq!(draws(""), [(5, 0), (3, 1), (3, 2)]);
    assert_eq!(draws("Gunner=yes\n"), [(5, 0), (3, 2), (3, 3)]);
    assert_eq!(draws("Passengers.BySize=no\n"), [(5, 0), (0, 1), (0, 2)]);
}

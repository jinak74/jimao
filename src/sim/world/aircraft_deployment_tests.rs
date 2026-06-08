use super::{PlacementEvidence, Simulation};
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::snapshot::GameSnapshot;
use crate::sim::world::sim_state_access::retain_process_state_for_load;

fn rules(selectable: bool, landable: bool, weapon: &str, elite: &str) -> RuleSet {
    let yes = |value| if value { "yes" } else { "no" };
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[AircraftTypes]\n0=PLANE\n[InfantryTypes]\n[VehicleTypes]\n[BuildingTypes]\n\
         [PLANE]\nStrength=100\nSpeed=10\nSelectable={}\nLandable={}\nPrimary={}\nElitePrimary={}\n\
         Locomotor={{4A582746-9839-11D1-B709-00A024DDAFD1}}\n\
         [gun]\nDamage=1\n[camera]\nDamage=1\nCamera=yes\n",
        yes(selectable),
        yes(landable),
        if weapon == "none" { "" } else { weapon },
        if elite == "none" { "" } else { elite },
    )))
    .unwrap()
}

#[test]
fn mission_only_survives_snapshot_limbo_and_ordinary_type_reveal() {
    let special = rules(true, true, "camera", "none");
    let normal = rules(true, true, "gun", "none");
    let mut sim = Simulation::new();
    let id = sim
        .spawn_object_at_height("PLANE", "Americans", 10, 10, 0, 0, &special)
        .unwrap();
    assert!(sim.substrate.entities.get(id).unwrap().is_mission_only());
    sim.conceal(id);
    *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    let saved = GameSnapshot::save(&sim, 0, 0, "deployment", 0);
    let mut restored = GameSnapshot::load(&saved).unwrap().sim;
    retain_process_state_for_load(
        &mut restored.substrate.raw_cell_occupation,
        &mut restored.session,
        &mut restored.main_rng,
        &mut restored.mapgen_rng,
        &mut restored.resolved_terrain,
        &mut restored.shared_cell_dummy,
        crate::sim::world::SnapshotProcessState::Live(&sim),
    );
    for world in [&mut sim, &mut restored] {
        assert!(world.substrate.entities.get(id).unwrap().is_mission_only());
        assert!(
            world
                .reveal_constructed_object_at_height(
                    id,
                    11,
                    10,
                    0,
                    0,
                    PlacementEvidence::MarkSucceeded,
                    &normal,
                    &mut crate::sim::world::FrameEffects::default()
                )
                .is_some()
        );
        assert!(
            world.substrate.entities.get(id).unwrap().is_mission_only(),
            "ordinary type cannot clear deployment history"
        );
    }
    assert_eq!(sim.state_hash(), restored.state_hash());
}

#[test]
fn mission_only_has_its_own_hash_fold() {
    let rules = rules(true, true, "gun", "none");
    let mut sim = Simulation::new();
    let id = sim
        .construct_object_limbo_at_height(
            "PLANE",
            "Americans",
            10,
            10,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let before = sim.state_hash();
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .seldom
        .mission_only
        .mark();
    assert_ne!(sim.state_hash(), before);
}

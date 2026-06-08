use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::art_data::{ArtRegistry, BuildingAnimVariantConfig};
use crate::rules::ini_parser::IniFile;
use crate::sim::passenger::PassengerRole;
use serde_json::Value;
use std::collections::BTreeSet;

fn integer(value: &Value) -> i32 {
    value.as_i64().unwrap().try_into().unwrap()
}

fn fixture(input: &Value) -> (Simulation, RuleSet, u64) {
    let mut names = BTreeSet::from(["OLD"]);
    for variants in input["slot_names"].as_object().unwrap().values() {
        for name in variants.as_object().unwrap().values() {
            let name = name.as_str().unwrap();
            if !name.is_empty() {
                names.insert(name);
            }
        }
    }
    let mut rules_text = format!(
        "[BuildingTypes]\n0=B\n[B]\nStrength={}\nCanBeOccupied=yes\nTechLevel=-1\nUpgrades=3\n\
         [InfantryTypes]\n0=E1\n[E1]\nStrength=100\nOccupier=yes\n[Animations]\n",
        integer(&input["strength"]),
    );
    let mut art_text =
        String::from("[B]\nActiveAnim=OLD\nPowerUp1Anim=OLD\nPowerUp2Anim=OLD\nPowerUp3Anim=OLD\n");
    for (index, name) in names.iter().enumerate() {
        rules_text.push_str(&format!("{index}={name}\n"));
        art_text.push_str(&format!("[{name}]\nLoopCount=-1\nRate=150\n"));
    }
    let art_ini = IniFile::from_str(&art_text);
    let mut rules =
        RuleSet::from_ini_with_fixed_art_for_test(&IniFile::from_str(&rules_text), &art_ini)
            .unwrap();
    assert_eq!(
        rules.object("B").unwrap().strength,
        integer(&input["strength"])
    );

    rules.general.condition_yellow = f64::from_bits(
        u64::from_str_radix(input["condition_yellow_bits"].as_str().unwrap(), 16).unwrap(),
    );
    let mut art = ArtRegistry::from_ini(&art_ini);
    for name in names {
        art.bind_anim_frame_count_for_test(name, 40);
    }
    let entry = art.get_mut("B").unwrap();
    let template = entry
        .building_anims
        .iter()
        .find(|config| config.native_slot == 3)
        .unwrap()
        .clone();

    entry.building_anims = (0..21)
        .map(|slot| {
            let mut config = template.clone();
            config.native_slot = slot;
            config
        })
        .collect();
    rules.install_art_data(art);

    rules.set_turret_anim_names_for_test("B", "OLD", "OLD");
    let (mut sim, _, id) = slot_test_fixture();
    for slot in input["live_slots"].as_array().unwrap() {
        let slot = integer(slot) as u8;
        let anim = set_building_anim_slot(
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
            id,
            slot,
            false,
            false,
            0,
            &rules,
        )
        .unwrap();
        sim.substrate
            .anims
            .get_mut(anim)
            .unwrap()
            .runtime_mut_for_test()
            .current_frame = i32::from(slot) + 1;
    }
    if let Some(variants) = input["slot_names"].get("9") {
        rules.set_turret_anim_names_for_test(
            "B",
            variants["normal"].as_str().unwrap(),
            variants["damaged"].as_str().unwrap(),
        );
    }
    let entry = rules.art_entry_mut_for_test("B").unwrap();
    for (slot, variants) in input["slot_names"].as_object().unwrap() {
        let slot: u8 = slot.parse().unwrap();
        let config = entry
            .building_anims
            .iter_mut()
            .find(|config| config.native_slot == slot)
            .unwrap();
        let variant = |key: &str| BuildingAnimVariantConfig {
            anim_type: variants[key].as_str().unwrap().to_owned(),
            loop_start: 0,
            loop_end: 0,
            loop_count: -1,
            rate: 1,
            start_frame: 0,
            ping_pong: false,
        };
        config.anim_type = variants["normal"].as_str().unwrap().to_owned();
        config.damaged_variant = Some(variant("damaged"));
        config.garrisoned_variant = Some(variant("garrisoned"));
    }
    let count = integer(&input["occupant_count"]);
    assert!((0..=1).contains(&count));
    let mut occupants = Vec::new();
    for _ in 0..count {
        let occupant_id = sim.substrate.allocate_stable_id();
        let mut occupant = GameEntity::test_default_of_category(
            occupant_id,
            "E1",
            "A",
            2,
            2,
            EntityCategory::Infantry,
        );
        occupant.set_type_ref_for_test(sim.interner.intern("E1"));
        occupant.set_owner_for_test(sim.interner.intern("A"));
        occupant.set_passenger_role_for_test(PassengerRole::inside_for_test(id, false));
        sim.substrate.entities.insert(occupant);
        occupants.push(occupant_id);
    }
    let building = sim.substrate.entities.get_mut(id).unwrap();
    building
        .passenger_role_mut_for_test()
        .occupants_mut()
        .set_ids_for_test(occupants);
    building.health.set_for_test(integer(&input["current_hp"]));
    building.building_art.damage_state_active = input["retained_damage_state"].as_bool().unwrap();
    (sim, rules, id)
}

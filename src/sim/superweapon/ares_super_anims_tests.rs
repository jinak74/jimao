use super::*;
use crate::map::resolved_terrain::{test_flat_cell, test_grid};
use crate::rules::ini_parser::IniFile;
use crate::sim::building_art::clear_building_anim_slot;
use crate::sim::building_art::set_building_anim_slot;
use crate::sim::house_state::HouseState;
use crate::sim::world::intern_rule_type_ids;
use serde_json::Value;

fn fixture(extra: &str) -> (Simulation, RuleSet, InternedId, u64) {
    let mut text = String::from("[Countries]\n");
    for index in 0..31 {
        text += &format!("{index}=C{index}\n");
    }
    text += "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
        [BuildingTypes]\n0=PROVIDER\n1=SUPPORT\n\
        [PROVIDER]\nStrength=100\nSuperWeapon=SW0\nChargedAnimTime=1\n\
        [SUPPORT]\nStrength=100\n[SuperWeaponTypes]\n0=SW0\n1=SW1\n2=SW2\n";
    for index in 0..3 {
        text += &format!("[SW{index}]\nType=LightningStorm\n");
    }
    text += "[Animations]\n0=SLOT14V0\n1=SLOT15V0\n2=SLOT16V0\n3=SLOT17V0\n";
    let mut ini = crate::sim::arena_fixture::clear_ground_ini(&text);
    ini.merge(&IniFile::from_str(extra));
    let art = IniFile::from_str(
        "[PROVIDER]\nFoundation=1x1\nSuperAnim=SLOT14V0\nSuperAnimTwo=SLOT15V0\nSuperAnimThree=SLOT16V0\nSuperAnimFour=SLOT17V0\n[SUPPORT]\nFoundation=1x1\n[SLOT14V0]\nEnd=1\n[SLOT15V0]\nEnd=1\n[SLOT16V0]\nEnd=1\n[SLOT17V0]\nEnd=1\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));

    for name in ["SLOT14V0", "SLOT15V0", "SLOT16V0", "SLOT17V0"] {
        rules.bind_anim_frame_count_for_test(name, 1);
    }
    let mut sim = Simulation::with_seed(31);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner.intern("C0");
    sim.houses
        .register(HouseState::new(owner, 0, Some(owner), true, 0, 10));
    construct_house_supers(
        &mut sim.interner,
        &mut sim.native_unique_ids,
        &mut sim.super_weapons,
        sim.session.binary_frame(),
        &rules,
        owner,
        false,
    );
    *sim.resolved_terrain = Some(test_grid(16, 16, test_flat_cell));
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    sim.session.set_binary_frame_for_test(9000);
    let building = sim
        .spawn_object_at_height("PROVIDER", "C0", 5, 5, 0, 0, &rules)
        .unwrap();
    clear(&mut sim, building);
    (sim, rules, owner, building)
}

fn clear(sim: &mut Simulation, building: u64) {
    for slot in 14..=17 {
        clear_building_anim_slot(
            &mut sim.substrate,
            &mut sim.terrain_objects,
            &mut sim.fog,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.expiry_listeners,
            sim.smudge_grid.as_ref(),
            &mut sim.alpha_shapes,
            building,
            slot,
        );
    }
}

fn timers(sim: &mut Simulation, owner: InternedId, left: i32) {
    for instance in sim
        .super_weapons
        .map_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .values_mut()
    {
        instance.charge_start_tick = -1;
        instance.charge_duration = left;
    }
}

fn selected(sim: &Simulation, rules: &RuleSet, building: u64) -> Option<usize> {
    let instance = first_available_building_super(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        &sim.super_weapons,
        rules,
        sim.entities().get(building).unwrap(),
    )?;
    let name = sim.interner.resolve(instance.type_id());
    rules.super_weapon_index(name)
}

fn assert_selection(sim: &Simulation, rules: &RuleSet, building: u64, native: &Value) {
    assert_eq!(
        selected(sim, rules, building),
        native["selected"].as_u64().map(|v| v as usize)
    );
}

fn slot_name(sim: &Simulation, building: u64, slot: u8) -> Option<String> {
    let id = sim.entities().get(building)?.building_art.anim_slots()[usize::from(slot)]?;
    Some(sim.interner.resolve(sim.anim(id)?.type_id()).to_string())
}

fn assert_play(sim: &Simulation, building: u64, native: &Value) {
    let play = native["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|event| event["action"] == "play")
        .unwrap();
    let slot = play["slot"].as_u64().unwrap() as u8;
    assert_eq!(
        slot_name(sim, building, slot).as_deref(),
        play["name"].as_str()
    );
}

#[test]
fn ares_super_launch_history_rejects_incomplete_restored_pair() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    use crate::sim::snapshot::{GameSnapshot, SnapshotRestoreError};

    let (mut sim, rules, owner, _) = fixture("");
    let instance = sim
        .super_weapons
        .map_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .values_mut()
        .next()
        .unwrap();

    instance.ares_launch_count = 2;
    instance.ares_charge_origin_frame = None;
    let bytes = GameSnapshot::save(&sim, 0, rules.simulation_config_hash(), "bad-history", 0);
    let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
    assert_eq!(
        restored.restore_after_snapshot_load(),
        Err(SnapshotRestoreError::InvalidSuperWeaponLaunchHistory(
            "nonzero successful-launch count without a last frame"
        ))
    );
}

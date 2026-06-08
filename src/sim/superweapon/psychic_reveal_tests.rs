use super::{OBSERVED, Observed, launch};
use crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::superweapon::chronosphere_tests::{
    charge_super, click, retail_rules_binding, world_with,
};
use crate::sim::world::install_session_admission;
use crate::sim::world::{SimSoundEvent, Simulation};
use serde_json::Value;
use std::collections::BTreeSet;

const REVEAL: &str = "PsychicRevealSpecial";

fn rules(radius: i32) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\n[CombatDamage]\nPsychicRevealRadius={radius}\n\
         [AudioVisual]\nPsychicRevealActivateSound=PsychicRevealActivate\n\
         [InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
         [SuperWeaponTypes]\n0=PsychicRevealSpecial\n\
         [PsychicRevealSpecial]\nType=PsychicReveal\n"
    )))
    .expect("psychic reveal fixture rules")
}

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn coord(value: &Value) -> [i32; 3] {
    [int(&value[0]), int(&value[1]), int(&value[2])]
}

fn ares_scene(range: &str) -> (RuleSet, Simulation, crate::sim::intern::InternedId) {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let ini = IniFile::from_str(&format!(
        "[AudioVisual]\nPsychicRevealActivateSound=RevealCue\n[CombatDamage]\nPsychicRevealRadius=2\n[SuperWeaponTypes]\n0={REVEAL}\n\
         [{REVEAL}]\nType=PsychicReveal\nAction=None\nSW.Range={range}\n",
    ));
    let rules = RuleSet::from_ini_with_fixed_art_and_sounds_for_test(
        &ini,
        &IniFile::empty(),
        &["RevealCue"],
    )
    .unwrap();
    let (rules, mut sim, owner) = world_with(rules, 64, &[]);
    sim.set_playfield_bounds_for_test(Some(crate::sim::cell_rect::PlayfieldBounds {
        base: 24,
        off_fc: -64,
        off_100: -64,
        off_104: 128,
        off_108: 128,
    }));
    sim.set_playfield_size_height_for_test(Some(24));
    charge_super(&mut sim, owner, REVEAL);
    (rules, sim, owner)
}

#[test]
fn ares_whole_map_launch_from_the_cameo_explores_the_playable_diamond() {
    let (rules, mut sim, owner) = ares_scene("-1");
    assert!(rules.super_weapon(REVEAL).unwrap().action.is_none());
    click(&mut sim, &rules, owner, REVEAL, (0, 0));
    assert!(sim.sound_events.iter().any(|event| matches!(event, SimSoundEvent::VocAtCoord { sound_id, .. } if sound_id.name_in(&rules) == "RevealCue")));
    assert!(sim.fog.is_cell_revealed(owner, 40, 25));
    assert!(sim.fog.is_cell_revealed(owner, 12, 18));
    assert!(!sim.fog.is_cell_revealed(owner, 3, 3));
}

#[test]
fn ares_reveal_exclusions_follow_the_admitted_rules_in_network_play() {
    use crate::sim::scenario_session::ScenarioGameMode;
    use crate::skirmish_modes::MpModeClass;

    let class = Some(MpModeClass::Battle);
    let lan = ScenarioGameMode::Lan;
    let local = ScenarioGameMode::Skirmish;
    let stock = lan.stock_rule_policy(class);
    for (mode, policy, reveals_excluded_cell) in [
        (lan, stock, false),
        (lan, stock.with_ares_psychic_reveal_exclusions(false), true),
        (local, local.stock_rule_policy(class), true),
    ] {
        let (rules, mut sim, owner) = ares_scene("3,3");
        install_session_admission(&mut sim.session, &mut sim.mapgen_rng, mode, class, policy);

        *sim.fog = crate::sim::vision::FogState::new(64, 64);
        let sw_type = sim.interner.get(REVEAL).unwrap();
        let sw = rules.super_weapon(REVEAL).unwrap();
        super::ares_launch(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.houses,
            &sim.reveal_viewers,
            sim.resolved_terrain.as_ref(),
            &mut sim.native_allocated_cell_cursor,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.super_weapons,
            &sim.trigger_runtime,
            &rules,
            owner,
            sw_type,
            sw,
            (7, 29),
        );

        assert_eq!(
            sim.fog.is_cell_revealed(owner, 7, 29),
            reveals_excluded_cell
        );
        assert!(sim.fog.is_cell_revealed(owner, 8, 29));
    }
}

#[test]
fn ares_authored_radius_and_rectangle_reveal_only_their_cells() {
    let target = (25, 25);
    let (rules, mut sim, owner) = ares_scene("12");
    click(&mut sim, &rules, owner, REVEAL, target);
    assert!(sim.fog.is_cell_revealed(owner, 36, 25));
    assert!(!sim.fog.is_cell_revealed(owner, 37, 25));

    let (rules, mut sim, owner) = ares_scene("6,2");
    click(&mut sim, &rules, owner, REVEAL, target);
    assert!(sim.fog.is_cell_revealed(owner, 22, 24));
    assert!(!sim.fog.is_cell_revealed(owner, 25, 26));

    let (rules, mut sim, owner) = ares_scene("1e38");
    click(&mut sim, &rules, owner, REVEAL, target);
    assert!(sim.fog.is_cell_revealed(owner, 40, 25));
}

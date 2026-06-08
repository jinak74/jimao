use super::{alert_super_weapon_defense, click_fire};
use crate::map::resolved_terrain::{ResolvedTerrainCell, test_grid};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::house_state::{HouseDifficulty, HouseState};
use crate::sim::rng::SimRng;
use crate::sim::snapshot::validate_ares_state_for_load;
use crate::sim::superweapon::SuperWeaponInstance;
use crate::sim::superweapon::cell_receiver_tests::{test_playfield_bounds, test_terrain_cell};
use crate::sim::superweapon::targeting::super_weapon_target_check;
use crate::sim::superweapon::two_stage::next_paid_super_weapon_selection;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::{SimSoundEvent, Simulation};
use serde_json::Value;

const RULES: &str = "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
    [BuildingTypes]\n0=NAMISL\n1=YARD\n2=BIGYARD\n\
    [SuperWeaponTypes]\n0=NukeSpecial\n1=LightningStormSpecial\n2=SpyPlaneSpecial\n\
    3=PsychicDominatorSpecial\n\
    [NukeSpecial]\nType=MultiMissile\nRechargeTime=1\nAIDefendAgainst=yes\n\
    [LightningStormSpecial]\nType=LightningStorm\nRechargeTime=1\n\
    [SpyPlaneSpecial]\nType=SpyPlane\nRechargeTime=1\n\
    [PsychicDominatorSpecial]\nType=PsychicDominator\nRechargeTime=1\n\
    [NAMISL]\nStrength=1000\nNukeSilo=yes\nSuperWeapon=NukeSpecial\nFoundation=1x1\n\
    [YARD]\nStrength=1000\nFoundation=1x1\n\
    [BIGYARD]\nStrength=1000\nFoundation=4x4\n";
const ART: &str = "[NAMISL]\nFoundation=1x1\n[YARD]\nFoundation=1x1\n[BIGYARD]\nFoundation=4x4\n";
const OWNER: &str = "Americans";

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn flag(value: &Value) -> bool {
    value.as_bool().unwrap()
}

fn cell(value: &Value) -> (u16, u16) {
    (
        u16::try_from(int(&value[0])).unwrap(),
        u16::try_from(int(&value[1])).unwrap(),
    )
}

fn rules() -> RuleSet {
    let art = IniFile::from_str(ART);
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(RULES),
        &art,
    )
    .unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    rules
}

fn sim(rules: &RuleSet, human: bool, levels: &[((u16, u16), u8)]) -> Simulation {
    let mut sim = Simulation::with_seed(23);
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let owner = sim.interner.intern(OWNER);
    sim.houses
        .register(HouseState::new(owner, 0, None, human, 0, 10));
    sim.session.game_options_mut_for_test().super_weapons = true;
    *sim.resolved_terrain = Some(test_grid(64, 64, |x, y| ResolvedTerrainCell {
        level: levels
            .iter()
            .find(|(at, _)| *at == (x, y))
            .map_or(0, |&(_, level)| level),
        ..test_terrain_cell(x, y)
    }));
    sim.set_playfield_bounds_for_test(Some(test_playfield_bounds()));
    crate::sim::arena_fixture::supply_native_map_keyed(&mut sim, ("fire sim", levels.to_vec()));
    sim
}

#[test]
fn npatch_held_sphere_refuses_the_pre_selected_warp() {
    use crate::sim::superweapon::chronosphere_tests::{SOURCE, charge_chronosphere, retail_world};
    use crate::sim::world::FrameEffects;
    let Some((mut rules, mut sim, americans)) = retail_world() else {
        return;
    };
    rules.set_npatch_for_test(true);
    let tank = sim
        .spawn_object_at_height("MTNK", "Americans", 20, 20, 0, 0, &rules)
        .unwrap();
    let sphere = charge_chronosphere(&mut sim, americans);
    let warp = sim.interner.intern("ChronoWarpSpecial");
    assert!(sim.fire_super_weapon(
        &rules,
        americans,
        sphere,
        SOURCE,
        None,
        &mut FrameEffects::default(),
        false
    ));
    let frame = sim.session.binary_frame();
    let held = sim.super_weapons.instance_mut(&americans, &sphere).unwrap();
    assert!(
        held.suspend(true, false, frame),
        "the power drop holds the Sphere"
    );
    let state = |sim: &Simulation| {
        let sphere = &sim.super_weapons[&americans][&sphere];
        (
            sphere.is_ready,
            sphere.is_suspended(),
            sphere.charge_start_tick,
            sphere.charge_duration,
        )
    };
    let before = state(&sim);
    let launched = sim.fire_super_weapon(
        &rules,
        americans,
        warp,
        (40, 40),
        None,
        &mut FrameEffects::default(),
        false,
    );
    assert!(!launched, "the held Sphere refuses the warp");
    assert_eq!(state(&sim), before, "the Sphere keeps its charge and timer");
    assert!(
        !sim.entities().get(tank).unwrap().chrono_warp_latch(),
        "nothing teleports"
    );
}

fn default_build_scene(
    kind: crate::rules::superweapon_type::SuperWeaponKind,
) -> (
    Simulation,
    RuleSet,
    crate::sim::intern::InternedId,
    crate::sim::intern::InternedId,
) {
    use crate::rules::superweapon_type::{
        DeliveryType, GenericWarheadSettings, SuperWeaponKind, UnitDeliveryRules,
    };
    let ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
        "{RULES}\n[Warheads]\n0=Payload\n[Payload]\nCellSpread=1\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
    ));
    let mut rules =
        RuleSet::from_ini_with_fixed_art_for_test(&ini, &IniFile::from_str(ART)).unwrap();
    let sw = rules.super_weapons.get_mut("SpyPlaneSpecial").unwrap();
    sw.kind = kind;
    match kind {
        SuperWeaponKind::GenericWarhead => {
            sw.generic_warhead = Some(GenericWarheadSettings {
                warhead: Some("Payload".into()),
                damage: 75,
            });
        }
        SuperWeaponKind::UnitDelivery => {
            sw.unit_delivery = Some(UnitDeliveryRules {
                types: vec![DeliveryType {
                    category: crate::rules::object_type::ObjectCategory::Building,
                    id: "YARD".into(),
                }],
                ..UnitDeliveryRules::default()
            })
        }
        _ => {}
    }
    let mut sim = sim(&rules, true, &[]);
    sim.session.set_binary_frame_for_test(100);
    let owner = sim.interner.get(OWNER).unwrap();
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .set_preferred_super_weapon_target((20, 20));
    let sw_type = sim.interner.get("SpyPlaneSpecial").unwrap();
    let mut instance = SuperWeaponInstance::new(sw_type, owner, 0);
    instance.is_active = true;
    instance.is_ready = true;
    sim.super_weapons
        .map_mut_for_test()
        .entry(owner)
        .or_default()
        .insert(sw_type, instance);
    (sim, rules, owner, sw_type)
}

#[test]
fn default_build_refuses_forged_extension_launches_before_mutation_or_ai_rng() {
    use crate::rules::superweapon_targeting::TargetReject;
    use crate::rules::superweapon_type::SuperWeaponKind;
    for kind in [
        SuperWeaponKind::GenericWarhead,
        SuperWeaponKind::UnitDelivery,
    ] {
        let (mut sim, rules, owner, sw_type) = default_build_scene(kind);
        let before = sim.state_hash();
        assert_eq!(
            super_weapon_target_check(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &sim.fog,
                &sim.house_alliances,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                &sim.power_states,
                &sim.super_weapons,
                &rules,
                owner,
                sw_type,
                (20, 20),
                false
            ),
            Err(TargetReject::InvalidPayload)
        );
        assert!(!sim.fire_super_weapon(
            &rules,
            owner,
            sw_type,
            (20, 20),
            None,
            &mut crate::sim::world::FrameEffects::default(),
            false,
        ));
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .set_is_human_for_test(false);
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .set_player_control_for_test(false);
        let before_ai = sim.state_hash();
        crate::sim::superweapon::ai_fire::try_fire(
            &mut sim,
            &rules,
            owner,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(before_ai, sim.state_hash(), "{kind:?}");
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .set_is_human_for_test(true);
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .set_player_control_for_test(true);
        assert_eq!(before, sim.state_hash(), "{kind:?}");
        assert!(sim.sound_events.is_empty());
    }
}

#[test]
fn default_build_stock_launch_ignores_extension_money_and_building_tags() {
    use crate::rules::superweapon_type::{SuperWeaponBuildingRequirements, SuperWeaponKind};
    let (mut sim, mut rules, owner, sw_type) = default_build_scene(SuperWeaponKind::PsychicReveal);
    let sw = rules.super_weapons.get_mut("SpyPlaneSpecial").unwrap();
    sw.money_amount = -5000;
    sw.building_requirements = Some(SuperWeaponBuildingRequirements {
        auxiliary: vec!["YARD".into()],
        negative: Vec::new(),
    });
    assert!(crate::sim::superweapon::super_weapon_available(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        &sim.super_weapons,
        &rules,
        owner,
        "SpyPlaneSpecial"
    ));
    let wallet = sim.houses[&owner].economy().available_money();
    assert!(
        crate::sim::superweapon::superweapon_views_for_owner(&sim, &rules, &owner)[0].can_afford
    );
    assert!(sim.fire_super_weapon(
        &rules,
        owner,
        sw_type,
        (20, 20),
        None,
        &mut crate::sim::world::FrameEffects::default(),
        false,
    ));
    assert_eq!(wallet, sim.houses[&owner].economy().available_money());
    assert!(!sim.super_weapons[&owner][&sw_type].is_ready);
    assert!(sim.sound_events.iter().any(|event| matches!(
        event,
        SimSoundEvent::SuperWeaponLaunched { sw_type: fired, .. } if *fired == sw_type
    )));
    rules
        .super_weapons
        .get_mut("SpyPlaneSpecial")
        .unwrap()
        .aux_building = Some("YARD".into());
    assert!(!crate::sim::superweapon::super_weapon_available(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        &sim.super_weapons,
        &rules,
        owner,
        "SpyPlaneSpecial"
    ));
}

#[test]
fn default_build_refuses_forged_paid_commands_and_saved_selection_state() {
    use crate::rules::superweapon_type::SuperWeaponKind;
    use crate::sim::superweapon::PaidSuperWeaponSelection;
    let (mut sim, rules, owner, sw_type) = default_build_scene(SuperWeaponKind::PsychicReveal);
    let selection = PaidSuperWeaponSelection {
        source: sw_type,
        destination: sim.interner.get("NukeSpecial").unwrap(),
        sequence: 7,
    };
    let instance = sim.super_weapons.instance_mut(&owner, &sw_type).unwrap();
    instance.is_ready = false;
    instance.paid_sequence = selection.sequence;
    instance.paid_selection = Some(selection);
    let before = sim.state_hash();

    assert!(
        validate_ares_state_for_load(
            &sim.substrate.entities,
            &sim.super_weapons,
            &sim.unit_deliveries,
            rules.ares()
        )
        .is_err()
    );
    assert_eq!(
        next_paid_super_weapon_selection(&sim.interner, &sim.super_weapons, &rules, owner, sw_type),
        None
    );
    assert!(!sim.fire_super_weapon_selected(
        &rules,
        owner,
        sw_type,
        (20, 20),
        None,
        &mut crate::sim::world::FrameEffects::default(),
        crate::sim::superweapon::SuperWeaponTargetSource::Manual,
        Some(selection),
    ));
    assert!(!Simulation::cancel_paid_super_weapon_selection(
        &mut sim.substrate,
        &mut sim.sound_events,
        &mut sim.super_weapons,
        &rules,
        owner,
        selection,
    ));
    assert_eq!(before, sim.state_hash());
    assert!(sim.sound_events.is_empty());
}

#[test]
fn ares_a_super_still_charged_after_fire_alerts_no_house() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let mut rules = rules();
    rules.general.ai_super_defense_distance = 1_000_000;
    rules.general.ai_super_defense_probability = vec![100, 100, 100];
    for (granted, alerted) in [(false, false), (true, true)] {
        let mut sim = sim(&rules, false, &[]);
        let owner = sim.interner.intern(OWNER);
        sim.spawn_object_at_height("NAMISL", OWNER, 10, 10, 0, 0, &rules)
            .unwrap();
        let sw_type_id = sim.interner.intern("NukeSpecial");
        let mut instance = SuperWeaponInstance::new(sw_type_id, owner, 0);
        instance.is_active = granted;
        instance.is_ready = true;
        sim.super_weapons
            .map_mut_for_test()
            .entry(owner)
            .or_default()
            .insert(sw_type_id, instance);
        sim.fire_super_weapon(
            &rules,
            owner,
            sw_type_id,
            (33, 44),
            None,
            &mut crate::sim::world::FrameEffects::default(),
            false,
        );
        let (_, frame) = sim.houses[&owner].super_weapon_defense();
        assert_eq!(frame != -100, alerted, "granted {granted}");
    }
}

use super::{launch, walk};
use crate::map::houses::{HouseAllianceMap, is_allied_with};
use crate::sim::intern::InternedId;
use crate::sim::superweapon::SuperWeaponInstance;
use crate::sim::superweapon::chronosphere_tests::{
    charge_super, click, retail_rules_binding, step, world_with,
};
use crate::sim::superweapon::invulnerability::InvulnKind;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::assess_power_for_test;
use crate::sim::world::{SimSoundEvent, Simulation};
use serde_json::Value;

const FORCE_SHIELD: &str = "ForceShieldSpecial";

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn coord(value: &Value) -> [i32; 3] {
    std::array::from_fn(|axis| int(&value[axis]))
}

fn events<'a>(row: &'a Value, name: &'a str) -> impl Iterator<Item = &'a Value> + 'a {
    row["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(move |event| event[0] == name)
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_force_shield_shields_allied_buildings_and_fades() {
    let Some(mut rules) = retail_rules_binding(&[("FORCSHLD", 20)]) else {
        return;
    };
    for americans_list_russians in [false, true] {
        let (world_rules, mut sim, _) = world_with(rules, 64, &[]);
        rules = world_rules;
        let russians = sim.interner.intern("Russians");

        sim.houses
            .get_mut(&russians)
            .unwrap()
            .set_is_human_for_test(true);
        if americans_list_russians {
            sim.house_alliances_mut_for_test()
                .entry("AMERICANS".to_string())
                .or_default()
                .insert("RUSSIANS".to_string());
        } else {

            sim.house_alliances_mut_for_test()
                .entry("RUSSIANS".to_string())
                .or_default()
                .insert("AMERICANS".to_string());
        }
        let spawn = |sim: &mut Simulation, kind: &str, owner: &str, at: (u16, u16)| {
            sim.spawn_object_at_height(kind, owner, at.0, at.1, 0, 0, &rules)
                .unwrap()
        };

        spawn(&mut sim, "NATECH", "Russians", (10, 10));

        let west = spawn(&mut sim, "GAPOWR", "Russians", (37, 40));
        let north = spawn(&mut sim, "GAPOWR", "Russians", (40, 36));
        let american = spawn(&mut sim, "GAPOWR", "Americans", (40, 43));
        let far = spawn(&mut sim, "GAPOWR", "Russians", (44, 40));

        assess_power_for_test(
            &mut sim.substrate.entities,
            &sim.interner,
            &mut sim.power_states,
            sim.session.binary_frame(),
            &rules,
        );
        assert!(!sim.power_states[&russians].is_low_power());
        charge_super(&mut sim, russians, FORCE_SHIELD);
        let launch_frame = sim.session.binary_frame();
        click(&mut sim, &rules, russians, FORCE_SHIELD, (40, 40));

        let shield = |sim: &Simulation, id: u64| {
            sim.substrate
                .entities
                .get(id)
                .and_then(|entity| entity.invulnerability.as_ref())
                .map(|state| (state.kind(), state.timer().duration()))
        };
        let shielded = Some((InvulnKind::ForceShield, 500));
        assert_eq!(shield(&sim, west), shielded);
        assert_eq!(shield(&sim, north), shielded);
        assert_eq!(
            shield(&sim, american),
            shielded.filter(|_| americans_list_russians)
        );
        assert_eq!(shield(&sim, far), None);

        let fading = |sim: &Simulation| {
            sim.sound_events
                .iter()
                .filter(|event| {
                    matches!(event, SimSoundEvent::VocAt { sound_id, audible_to: None, rx: 40, ry: 40, world_z_leptons: 0, .. }
                        if sound_id.name_in(&rules) == "ForceShieldFading")
                })
                .count()
        };
        let mut heard = Vec::new();
        while sim.session.binary_frame() < launch_frame + 430 {
            sim.sound_events.clear_for_test();
            let frame = sim.session.binary_frame();
            step(&mut sim, &rules);
            if fading(&sim) > 0 {
                heard.push((frame - launch_frame, fading(&sim)));
            }
        }
        assert_eq!(heard, [(425, 1)]);
    }
}

#[test]
fn a_bridge_cell_walks_from_the_ground_centre() {
    let Some(rules) = retail_rules_binding(&[("FORCSHLD", 20)]) else {
        return;
    };
    let (rules, mut sim, _) = world_with(rules, 64, &[]);
    let terrain = sim.resolved_terrain.as_mut().expect("the world has a map");
    let index = terrain.index(40, 40).unwrap();
    terrain.cells_mut_for_test()[index].bridge_facts.raw_flags =
        crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
    let russians = sim.interner.intern("Russians");

    sim.houses
        .get_mut(&russians)
        .unwrap()
        .set_is_human_for_test(true);
    sim.spawn_object_at_height("NATECH", "Russians", 10, 10, 0, 0, &rules)
        .unwrap();

    let plant = sim
        .spawn_object_at_height("GAPOWR", "Russians", 43, 41, 0, 0, &rules)
        .unwrap();

    assess_power_for_test(
        &mut sim.substrate.entities,
        &sim.interner,
        &mut sim.power_states,
        sim.session.binary_frame(),
        &rules,
    );
    assert!(!sim.power_states[&russians].is_low_power());
    let sw_type = charge_super(&mut sim, russians, FORCE_SHIELD);
    click(&mut sim, &rules, russians, FORCE_SHIELD, (40, 40));

    assert_eq!(
        sim.substrate
            .entities
            .get(plant)
            .and_then(|entity| entity.invulnerability.as_ref())
            .map(|state| state.kind()),
        Some(InvulnKind::ForceShield)
    );
    assert_eq!(
        sim.super_weapons[&russians][&sw_type].fade().1,
        [10368, 10368, 416]
    );
}

#[test]
fn a_grant_keeps_the_countdown_and_releases_the_anim() {
    let Some(rules) = retail_rules_binding(&[("FORCSHLD", 20)]) else {
        return;
    };
    let (rules, mut sim, _) = world_with(rules, 64, &[]);
    let russians = sim.interner.intern("Russians");
    let sw_type = sim.interner.intern(FORCE_SHIELD);
    let anim = super::super::spawn_super_anim(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        "FORCSHLD",
        [10368, 10368, 5],
    )
    .expect("FORCSHLD constructs");
    let mut instance = SuperWeaponInstance::new(sw_type, russians, 0);
    instance.arm_fade(100, [10368, 10368, 416]);
    instance.placement_anim = Some(anim);
    sim.super_weapons
        .map_mut_for_test()
        .entry(russians)
        .or_default()
        .insert(sw_type, instance);
    sim.spawn_object_at_height("NATECH", "Russians", 20, 20, 0, 0, &rules)
        .unwrap();

    super::super::grant_provided_supers(
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &sim.houses,
        &sim.power_states,
        &mut sim.super_weapons,
        &rules,
        russians,
    );

    let instance = &sim.super_weapons[&russians][&sw_type];
    assert!(instance.is_active);
    assert_eq!(instance.fade(), (100, [10368, 10368, 416]));
    assert_eq!(instance.placement_anim(), None);
    assert_eq!(
        sim.substrate
            .anims
            .get(anim)
            .unwrap()
            .runtime()
            .loop_remaining,
        0
    );
}

mod sound_reference_history {
    use std::sync::Arc;

    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::ProcessedRulesLayers;
    use crate::rules::process_owner::{NativeRulesProcessOwner, NativeScenarioRulesPrefix};
    use crate::rules::ruleset::RuleSet;
    use crate::rules::sound_ini::SoundRegistry;
    use crate::sim::command::Command;
    use crate::sim::scenario_session::ScenarioGameMode;
    use crate::sim::superweapon::{construct_house_supers, superweapon_views_for_owner};
    use crate::sim::world::{FrameEffects, SimSoundEvent};

    const SHIELD: &str = "LayeredShield";
    const OWNER: &str = "Americans";

    fn process_owner(language: &str) -> (NativeRulesProcessOwner, Arc<SoundRegistry>) {
        let sounds = Arc::new(SoundRegistry::from_ini(&IniFile::from_str(
            "[SoundList]\n0=RootStart\n1=RootFade\n2=LanguageStart\n3=LanguageFade\n\
             4=MapStart\n5=MapFade\n[SectionOnly]\nSounds=unregistered\n",
        )));
        let owner = NativeRulesProcessOwner::from_cold_start_sources(
            crate::sim::arena_fixture::clear_ground_ini(
                "[Countries]\n0=Americans\n1=Russians\n\
                 [InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
                 [BuildingTypes]\n0=PROVIDER\n\
                 [PROVIDER]\nStrength=1000\nTurret=no\nSight=0\nSuperWeapon=LayeredShield\n\
                 [SuperWeaponTypes]\n0=LayeredShield\n\
                 [LayeredShield]\nType=ForceShield\nAction=ForceShield\nRechargeTime=0.1\n\
                 IsPowered=no\nStartSound=RootStart\nSpecialSound=RootFade\n\
                 [General]\nForceShieldDuration=5\nForceShieldPlayFadeSoundTime=2\n\
                 ForceShieldBlackoutDuration=0\n",
            ),
            Some(IniFile::from_str(language)),
            IniFile::from_str("[PROVIDER]\nFoundation=1x1\n"),
            Arc::clone(&sounds),
            Default::default(),
        )
        .unwrap();
        (owner, sounds)
    }

    fn launch_and_fade(rules: &RuleSet, expected_start: &str, expected_fade: &str) {
        let sw = rules.super_weapon(SHIELD).unwrap();
        assert_eq!(sw.start_sound.as_deref(), Some(expected_start));
        assert_eq!(sw.special_sound.as_deref(), Some(expected_fade));
        let mut sim = crate::sim::arena_fixture::rival_arena(rules, 23);
        crate::sim::world::intern_rule_type_ids(&mut sim.interner, rules);
        sim.resolve_type_handles(rules);
        sim.session.set_game_mode(ScenarioGameMode::Skirmish);
        sim.session.game_options_mut_for_test().super_weapons = true;
        for name in [OWNER, "Russians"] {
            let owner = sim.interner.get(name).unwrap();
            let house = sim.houses.get_mut(&owner).unwrap();
            house.set_is_human_for_test(true);
            house.set_player_control_for_test(true);
            construct_house_supers(
                &mut sim.interner,
                &mut sim.native_unique_ids,
                &mut sim.super_weapons,
                sim.session.binary_frame(),
                rules,
                owner,
                false,
            );
        }
        let owner = sim.interner.get(OWNER).unwrap();
        sim.session.set_current_house_for_test(Some(owner));
        let provider = sim
            .spawn_object("PROVIDER", OWNER, 10, 10, 0, rules)
            .unwrap();
        sim.spawn_object("PROVIDER", "Russians", 27, 27, 0, rules)
            .unwrap();
        sim.recheck_house_tech_tree(owner, rules, &mut Default::default());
        let type_id = sim.interner.get(SHIELD).unwrap();
        assert!(sim.super_weapons[&owner][&type_id].is_active());
        assert!(!sim.super_weapons[&owner][&type_id].is_ready());
        assert!(sw.recharge_time_frames > 0 && sw.recharge_time_frames <= 90);
        for _ in 0..=sw.recharge_time_frames {
            sim.advance_tick(&[], Some(rules), None, None, 33);
        }
        assert!(
            superweapon_views_for_owner(&sim, rules, &owner)
                .iter()
                .any(|view| view.type_id == type_id && view.can_fire)
        );
        sim.sound_events.clear_for_test();
        assert!(
            (sim.apply_command_with_overlays(
                crate::sim::command::CommandSender::Player(None),
                OWNER,
                &Command::LaunchSuperWeapon {
                    sw_type_id: type_id,
                    target_rx: 10,
                    target_ry: 10
                },
                rules,
                None,
                &mut FrameEffects::default(),
            ))
            .is_ok()
        );

        assert_eq!(
            sim.sound_events
                .iter()
                .filter(|event| {
                    matches!(event,
                        SimSoundEvent::SuperWeaponLaunched { owner: actual_owner, sw_type, world }
                            if *actual_owner == owner && *sw_type == type_id
                                && world.to_cell_sub_z().0 == 10 && world.to_cell_sub_z().1 == 10)
                })
                .count(),
            1
        );
        assert!(!sim.super_weapons[&owner][&type_id].is_ready());
        assert_eq!(
            sim.super_weapons[&owner][&type_id].fade(),
            (3, [2688, 2688, 0])
        );
        assert_eq!(
            sim.substrate
                .entities
                .get(provider)
                .unwrap()
                .invulnerability
                .as_ref()
                .unwrap()
                .kind(),
            crate::sim::superweapon::invulnerability::InvulnKind::ForceShield
        );
        let mut fade_visits = Vec::new();
        for visit in 1..=4 {
            sim.sound_events.clear_for_test();
            sim.advance_tick(&[], Some(rules), None, None, 33);
            for event in sim.sound_events.iter() {
                if let SimSoundEvent::VocAt {
                    sound_id,
                    audible_to: None,
                    rx: 10,
                    ry: 10,
                    sub_x,
                    sub_y,
                    world_z_leptons: 0,
                } = event
                {
                    assert_eq!(
                        (*sub_x, *sub_y),
                        (
                            crate::util::lepton::CELL_CENTER_LEPTON,
                            crate::util::lepton::CELL_CENTER_LEPTON
                        )
                    );
                    assert_eq!(sound_id.name_in(&rules), expected_fade);
                    fade_visits.push(visit);
                }
            }
        }
        assert_eq!(
            fade_visits,
            [3],
            "one native countdown edge, no duplicate cue"
        );
    }

    #[test]
    fn force_shield_keeps_fixed_catalog_sounds_across_rejected_and_empty_layers() {

        let (mut owner, sounds) =
            process_owner("[LayeredShield]\nStartSound=UnknownStart\nSpecialSound=UnknownFade\n");
        let mode = IniFile::from_str(
            "[LayeredShield]\nStartSound=\nSpecialSound=\n\
             [SoundList]\n0=ModeOnly\n[ModeOnly]\nSounds=not_loaded\n",
        );
        let map =
            IniFile::from_str("[LayeredShield]\nStartSound=ModeOnly\nSpecialSound=SectionOnly\n");
        let (rules, _, _, _) = owner
            .load_scenario(NativeScenarioRulesPrefix::NonCampaign(Some(&mode)), &map)
            .unwrap()
            .into_parts();
        assert!(Arc::ptr_eq(owner.fixed_sounds(), &sounds));
        assert!(sounds.get("ModeOnly").is_none() && sounds.get("SectionOnly").is_none());
        launch_and_fade(&rules, "RootStart", "RootFade");
    }

    #[test]
    fn force_shield_replacement_sounds_survive_saved_rules_projection_and_drive_fade() {
        let (mut owner, sounds) =
            process_owner("[LayeredShield]\nStartSound=LanguageStart\nSpecialSound=LanguageFade\n");
        let mode = IniFile::from_str(
            "[LayeredShield]\nStartSound= lAnGuAgEsTaRt \nSpecialSound=lAnGuAgEfAdE\n",
        );
        let map = IniFile::from_str("[LayeredShield]\nStartSound=MapStart\nSpecialSound=mApFaDe\n");
        let (rules, _, _, _) = owner
            .load_scenario(NativeScenarioRulesPrefix::NonCampaign(Some(&mode)), &map)
            .unwrap()
            .into_parts();
        assert_eq!(
            rules.super_weapon(SHIELD).unwrap().start_sound.as_deref(),
            Some("MapStart")
        );
        assert_eq!(
            rules.super_weapon(SHIELD).unwrap().special_sound.as_deref(),
            Some("MapFade")
        );

        let bytes =
            crate::util::save_codec::serialize(owner.saved_scenario_rules().unwrap()).unwrap();
        let saved: ProcessedRulesLayers = crate::util::save_codec::deserialize(&bytes).unwrap();
        let restored = owner.project_saved_scenario_rules(&saved).unwrap();
        assert_eq!(
            restored.simulation_config_hash(),
            rules.simulation_config_hash()
        );
        assert!(Arc::ptr_eq(owner.fixed_sounds(), &sounds));
        launch_and_fade(&restored, "MapStart", "MapFade");
    }
}

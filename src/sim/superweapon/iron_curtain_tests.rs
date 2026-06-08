use super::{OBSERVED, Observed, launch};
use crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::combat::{EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags};
use crate::sim::intern::InternedId;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::superweapon::chronosphere_tests::{
    charge_super, click, place, retail_rules_binding, world_with,
};
use crate::sim::superweapon::invulnerability::InvulnKind;
use crate::sim::world::{SimSoundEvent, Simulation};
use serde_json::Value;

const IRON_CURTAIN: &str = "IronCurtainSpecial";

const RULES: &str = "\
[General]\nIronCurtainInvokeAnim=IRONBLST\n\
[CombatDamage]\nC4Warhead=Super\nIronCurtainDuration=750\n\
[InfantryTypes]\n0=E1\n\
[VehicleTypes]\n0=MTNK\n1=CMIN\n2=DLPH\n3=DRON\n\
[AircraftTypes]\n[BuildingTypes]\n0=GAPILL\n\
[SuperWeaponTypes]\n0=IronCurtainSpecial\n\
[IronCurtainSpecial]\nType=IronCurtain\nRechargeTime=5\n\
[E1]\nStrength=125\nArmor=none\nSpeed=4\n\
[MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\n\
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
[CMIN]\nStrength=1000\nArmor=heavy\nSpeed=6\n\
Locomotor={4A582747-9839-11d1-B709-00A024DDAFD1}\n\
[DLPH]\nStrength=200\nArmor=light\nSpeed=8\nOrganic=yes\n\
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
[DRON]\nPrimary=DroneJump\nStrength=100\nArmor=special_1\nSpeed=10\n\
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
[DroneJump]\nDamage=50\nROF=60\nRange=1.83\nProjectile=Invisible\nWarhead=Parasite\n\
[Invisible]\nInviso=yes\n\
[GAPILL]\nStrength=400\nArmor=concrete\n\
[Warheads]\n0=Super\n1=Parasite\n\
[Super]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\nInfDeath=2\n\
[Parasite]\nVerses=100%,100%,100%,100%,100%,100%,0%,0%,0%,0%,0%\nParasite=yes\n";

fn rules(extra: &str) -> RuleSet {
    let mut ini = IniFile::from_str(RULES);
    ini.merge(&IniFile::from_str(extra));
    let mut rules = RuleSet::from_ini(&ini).expect("iron curtain fixture rules");
    let mut art = crate::rules::art_data::ArtRegistry::from_ini(&IniFile::from_str(
        "[IRONBLST]\nRate=450\nTranslucent=yes\n",
    ));
    art.bind_anim_frame_count_for_test("IRONBLST", 12);
    art.set_anim_sounds_for_test("IRONBLST", Some("IronCurtainBlast"), None);
    rules.replace_art_registry_for_test(art);
    rules
}

#[test]
fn waypoint_curtain_uses_ground_spread_order_including_warped_foot() {
    for waypoint_cell in [(40, 40), (552, 39)] {
        let (rules, mut sim, _) = world_with(rules(""), 64, &[((40, 40), 2)]);
        let terrain = sim.resolved_terrain.as_mut().unwrap();
        let index = terrain.index(40, 40).unwrap();
        terrain.cells_mut_for_test()[index].bridge_facts.raw_flags = BRIDGE_FLAG_STRUCTURAL;
        let offsets = [
            (0, 0),
            (1, -1),
            (0, -1),
            (-1, -1),
            (-1, 0),
            (1, 0),
            (-1, 1),
            (0, 1),
            (1, 1),
        ];
        let mut ordered = Vec::new();
        for &(dx, dy) in &offsets {
            let centre = dx == 0 && dy == 0;
            let id = place(
                &mut sim,
                &rules,
                if centre { "CMIN" } else { "MTNK" },
                ((40 + dx) as u16, (40 + dy) as u16),
                if centre { 2 } else { 0 },
                false,
                centre,
            );
            ordered.push(id);
        }
        let bridge = place(&mut sim, &rules, "MTNK", (40, 40), 2, true, false);
        sim.session
            .install_waypoints(&std::collections::HashMap::from([(
                1,
                crate::map::waypoints::Waypoint {
                    index: 1,
                    rx: waypoint_cell.0,
                    ry: waypoint_cell.1,
                },
            )]));
        sim.sound_events.clear_for_test();
        OBSERVED.set(Some(Vec::new()));
        assert!(super::at_waypoint(
            &mut sim,
            &rules,
            1,
            &mut crate::sim::world::FrameEffects::default()
        ));
        let called: Vec<_> = OBSERVED
            .take()
            .unwrap()
            .into_iter()
            .filter_map(|event| match event {
                Observed::Curtain(_, id) => Some(id),
                _ => None,
            })
            .collect();
        assert_eq!(called, ordered);
        for &id in &ordered {
            assert_eq!(curtain(&sim, id).unwrap().1, 750);
        }
        assert!(curtain(&sim, bridge).is_none());
        assert!(sim.entities().get(ordered[0]).unwrap().chrono_warp_latch());
        let anim = sim.substrate.anims.iter().next().unwrap().1;
        assert_eq!(
            [
                anim.world_coord().x,
                anim.world_coord().y,
                anim.world_coord().z
            ],
            [10368, 10368, 213]
        );
        assert_eq!((anim.draw_flags(), anim.z_adjust()), (0x600, 0));
        assert!(!sim.sound_events.iter().any(|event| matches!(
            event,
            SimSoundEvent::SuperWeaponLaunched { .. } | SimSoundEvent::RadarEvent { .. }
        )));
        let saved = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "Waypoint IC", 0);
        let restored = crate::sim::snapshot::GameSnapshot::load(&saved)
            .unwrap()
            .sim;
        for id in ordered {
            assert_eq!(curtain(&restored, id), curtain(&sim, id));
        }
    }
}

#[test]
fn waypoint_curtain_on_a_slope_past_the_table_plays_at_ground_zero() {
    let (rules, mut sim, _) = world_with(rules(""), 64, &[]);
    let terrain = sim.resolved_terrain.as_mut().unwrap();
    let index = terrain.index(40, 40).unwrap();
    terrain.cells_mut_for_test()[index].slope_type = 21;
    sim.session
        .install_waypoints(&std::collections::HashMap::from([(
            1,
            crate::map::waypoints::Waypoint {
                index: 1,
                rx: 40,
                ry: 40,
            },
        )]));
    assert!(super::at_waypoint(
        &mut sim,
        &rules,
        1,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let anim = sim.substrate.anims.iter().next().unwrap().1;
    let coord = anim.world_coord();
    assert_eq!([coord.x, coord.y, coord.z], [10368, 10368, 5]);
}

#[test]
fn waypoint_curtain_calls_existing_infantry_and_organic_receivers_with_null_house() {
    let (rules, mut sim, _) = world_with(rules(""), 64, &[]);
    let infantry = place(&mut sim, &rules, "E1", (40, 40), 0, false, false);
    let organic = place(&mut sim, &rules, "DLPH", (41, 40), 0, false, false);
    let building = place(&mut sim, &rules, "GAPILL", (39, 40), 0, false, false);
    sim.session
        .install_waypoints(&std::collections::HashMap::from([(
            1,
            crate::map::waypoints::Waypoint {
                index: 1,
                rx: 40,
                ry: 40,
            },
        )]));
    OBSERVED.set(Some(Vec::new()));
    assert!(super::at_waypoint(
        &mut sim,
        &rules,
        1,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let damage: Vec<_> = OBSERVED
        .take()
        .unwrap()
        .into_iter()
        .filter_map(|event| match event {
            Observed::ReceiveDamage(event) => Some(event),
            _ => None,
        })
        .collect();
    assert_eq!(damage.len(), 2);
    for (event, id, strength, ignore_defenses) in [
        (&damage[0], infantry, 125, true),
        (&damage[1], organic, 200, false),
    ] {
        assert_eq!(event.target_id, id);
        assert_eq!(event.damage, strength);
        assert_eq!(event.attacker_id, RAD_NO_ATTACKER);
        assert_eq!(event.source_house, None);
        assert_eq!(event.receiver_flags.ignore_defenses, ignore_defenses);
        let entity = sim.entities().get(id).unwrap();
        assert_eq!(entity.health.current(), 0);
        assert!(entity.invulnerability.is_none());
    }

    let corpse = sim.entities().get(infantry).unwrap();
    assert!(corpse.lifecycle.object_alive() && !corpse.death.is_dying());
    assert!(sim.entities().get(organic).unwrap().death.is_dying());
    assert_eq!(curtain(&sim, building).unwrap().1, 750);
}

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn events<'a>(row: &'a Value, name: &'a str) -> impl Iterator<Item = &'a Value> + 'a {
    row["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(move |event| event[0] == name)
}

fn observed_launch(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    cell: (u16, u16),
    sw_type: InternedId,
) -> (bool, Vec<Observed>) {
    OBSERVED.set(Some(Vec::new()));
    let launched = launch(
        sim,
        rules,
        owner,
        cell.0,
        cell.1,
        sw_type,
        &mut crate::sim::world::FrameEffects::default(),
    );
    (launched, OBSERVED.take().unwrap())
}

fn curtain(sim: &Simulation, id: u64) -> Option<(i32, i32, InvulnKind)> {
    sim.substrate
        .entities
        .get(id)
        .and_then(|entity| entity.invulnerability.as_ref())
        .map(|state| {
            (
                state.timer().start_frame(),
                state.timer().duration(),
                state.kind(),
            )
        })
}

fn paralysis(sim: &Simulation, id: u64) -> (i32, i32) {
    let timer = sim.substrate.entities.get(id).unwrap().parasite.paralysis();
    (timer.start_frame(), timer.duration())
}

#[test]
fn the_invoke_anim_plays_its_report() {
    let (rules, mut sim, owner) = world_with(rules(""), 64, &[]);
    let sw_type = charge_super(&mut sim, owner, IRON_CURTAIN);
    assert!(launch(
        &mut sim,
        &rules,
        owner,
        10,
        10,
        sw_type,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert!(sim.sound_events.iter().any(|event| matches!(
        event,
        SimSoundEvent::AnimationStarted { sound_id, .. }
            if sound_id.name_in(&rules).eq_ignore_ascii_case("IronCurtainBlast")
    )));
}

#[test]
fn a_curtained_tank_draws_its_tint_number_in_its_own_ai() {
    let drawing_visits = |curtain: bool| {
        let (rules, mut sim, owner) = world_with(rules(""), 64, &[]);
        let tank = sim
            .spawn_object_at_height("MTNK", "Americans", 10, 10, 0, 0, &rules)
            .unwrap();
        if curtain {
            let sw_type = charge_super(&mut sim, owner, IRON_CURTAIN);
            assert!(launch(
                &mut sim,
                &rules,
                owner,
                10,
                10,
                sw_type,
                &mut crate::sim::world::FrameEffects::default()
            ));
        }
        let mut drawn = Vec::new();
        for visit in 1..=40 {
            let ((), draws) = crate::sim::rng::trace_draws(|| {
                sim.advance_tick(&[], Some(&rules), None, None, 67);
            });
            if draws.iter().any(|draw| draw["logic_object"] == tank) {
                drawn.push(visit);
            }
        }
        drawn
    };
    let mut expected = drawing_visits(false);
    assert!(!expected.contains(&11));
    expected.push(11);
    expected.sort();
    assert_eq!(drawing_visits(true), expected);
}

#[test]
fn curtained_infantry_die_and_announce_each_loss() {
    let (rules, mut sim, owner) = world_with(rules(""), 64, &[]);
    let spawn = |sim: &mut Simulation, kind: &str, at: u16| {
        sim.spawn_object_at_height(kind, "Americans", at, at, 0, 0, &rules)
            .unwrap()
    };
    let first = spawn(&mut sim, "E1", 10);
    let second = spawn(&mut sim, "E1", 11);
    let tank = spawn(&mut sim, "MTNK", 9);
    let sw_type = charge_super(&mut sim, owner, IRON_CURTAIN);
    sim.sound_events.clear_for_test();
    assert!(launch(
        &mut sim,
        &rules,
        owner,
        10,
        10,
        sw_type,
        &mut crate::sim::world::FrameEffects::default()
    ));

    let lost: Vec<InternedId> = sim
        .sound_events
        .iter()
        .filter_map(|event| match event {
            SimSoundEvent::UnitLost { owner, .. } => Some(*owner),
            _ => None,
        })
        .collect();
    assert_eq!(lost, vec![owner, owner]);
    let position = |wanted: fn(&SimSoundEvent) -> bool| {
        sim.sound_events
            .iter()
            .position(wanted)
            .expect("the event was pushed")
    };
    let launched = position(|event| matches!(event, SimSoundEvent::SuperWeaponLaunched { .. }));
    let radar = position(|event| matches!(event, SimSoundEvent::RadarEvent { .. }));
    let first_loss = position(|event| matches!(event, SimSoundEvent::UnitLost { .. }));
    assert!(launched < radar && radar < first_loss);
    for id in [first, second] {
        let infantry = sim.substrate.entities.get(id).unwrap();
        assert!(infantry.lifecycle.object_alive() && infantry.health.current() == 0);
        assert!(infantry.invulnerability.is_none());
    }
    assert!(!sim.substrate.entities.get(tank).unwrap().death.is_dying());
    assert!(curtain(&sim, tank).is_some());
}

#[cfg(feature = "phobos")]
#[test]
fn iron_curtain_effect_on_organics_selects_kill_invulnerable_or_ignore() {
    for (effect, behaviour) in [
        ("", "kill"),
        ("invulnerable", "invulnerable"),
        ("ignore", "ignore"),
    ] {
        let extra = if effect.is_empty() {
            String::new()
        } else {
            format!("[CombatDamage]\nIronCurtain.EffectOnOrganics={effect}\n")
        };
        let (rules, mut sim, owner) = world_with(rules(&extra), 64, &[]);
        let spawn = |sim: &mut Simulation, kind: &str, x: u16| {
            sim.spawn_object_at_height(kind, "Americans", x, 10, 0, 0, &rules)
                .unwrap()
        };
        let infantry = spawn(&mut sim, "E1", 10);
        let dolphin = spawn(&mut sim, "DLPH", 11);
        let sw_type = charge_super(&mut sim, owner, IRON_CURTAIN);
        assert!(launch(
            &mut sim,
            &rules,
            owner,
            10,
            10,
            sw_type,
            &mut crate::sim::world::FrameEffects::default()
        ));
        for id in [infantry, dolphin] {
            let entity = sim.substrate.entities.get(id).unwrap();
            match behaviour {
                "kill" => {
                    assert_eq!(entity.health.current(), 0, "{effect}: killed");
                    assert!(entity.invulnerability.is_none(), "{effect}: not curtained");
                }
                "invulnerable" => {
                    assert!(entity.health.current() > 0, "{effect}: survived");
                    assert!(entity.invulnerability.is_some(), "{effect}: curtained");
                }
                _ => {
                    assert!(entity.health.current() > 0, "ignore: survived");
                    assert!(entity.invulnerability.is_none(), "ignore: untouched");
                }
            }
        }
    }
}

#[cfg(feature = "phobos")]
#[test]
fn type_effect_and_kill_warheads_override_the_globals() {
    let extra = "[CombatDamage]\nIronCurtain.KillOrganicsWarhead=GlobalWH\n\
                 [Warheads]\n2=GlobalWH\n3=TypeWH\n\
                 [GlobalWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
                 [TypeWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
                 [DLPH]\nIronCurtain.KillWarhead=TypeWH\n";
    let (rules, mut sim, owner) = world_with(rules(extra), 64, &[]);
    let infantry = sim
        .spawn_object_at_height("E1", "Americans", 10, 10, 0, 0, &rules)
        .unwrap();
    let dolphin = sim
        .spawn_object_at_height("DLPH", "Americans", 11, 10, 0, 0, &rules)
        .unwrap();
    let sw_type = charge_super(&mut sim, owner, IRON_CURTAIN);
    let (_, observed) = observed_launch(&mut sim, &rules, owner, (10, 10), sw_type);
    let warheads: Vec<String> = observed
        .iter()
        .filter_map(|call| match call {
            Observed::ReceiveDamage(event) => {
                Some(sim.interner.resolve(event.warhead_ref).to_owned())
            }
            _ => None,
        })
        .collect();
    assert_eq!(warheads.len(), 2, "both organics are killed");
    assert!(warheads.iter().any(|name| name == "GlobalWH"));
    assert!(warheads.iter().any(|name| name == "TypeWH"));
    for id in [infantry, dolphin] {
        assert_eq!(sim.substrate.entities.get(id).unwrap().health.current(), 0);
    }

    let invulnerable_rules = self::rules("[E1]\nIronCurtain.Effect=invulnerable\n");
    let (invulnerable_rules, mut sim, owner) = world_with(invulnerable_rules, 64, &[]);
    let infantry = sim
        .spawn_object_at_height("E1", "Americans", 10, 10, 0, 0, &invulnerable_rules)
        .unwrap();
    let sw_type = charge_super(&mut sim, owner, IRON_CURTAIN);
    let (_, observed) = observed_launch(&mut sim, &invulnerable_rules, owner, (10, 10), sw_type);
    assert!(
        !observed
            .iter()
            .any(|call| matches!(call, Observed::ReceiveDamage(_))),
        "the invulnerable type takes no kill"
    );
    let entity = sim.substrate.entities.get(infantry).unwrap();
    assert!(entity.health.current() > 0 && entity.invulnerability.is_some());
}

#[test]
fn retail_iron_curtain_through_production_frames() {
    let Some(rules) = retail_rules_binding(&[]) else {
        return;
    };
    assert_eq!(rules.general.iron_curtain_duration, 750);
    assert_eq!(rules.general.iron_curtain_invoke_anim, "IRONBLST");
    assert_eq!(rules.bridge_warheads.c4_name, "Super");
    let (rules, mut sim, _) = world_with(rules, 64, &[]);
    let russians = sim.interner.intern("Russians");

    sim.houses
        .get_mut(&russians)
        .unwrap()
        .set_is_human_for_test(true);
    let rhino = sim
        .spawn_object_at_height("HTNK", "Russians", 40, 40, 0, 0, &rules)
        .unwrap();
    let conscript = sim
        .spawn_object_at_height("E2", "Russians", 41, 40, 0, 0, &rules)
        .unwrap();
    let sw_type = charge_super(&mut sim, russians, IRON_CURTAIN);
    let launch_frame = sim.session.binary_frame() as i32;
    click(&mut sim, &rules, russians, IRON_CURTAIN, (40, 40));

    let launch: Vec<&SimSoundEvent> = sim
        .sound_events
        .iter()
        .filter(|event| {
            matches!(
                event,
                SimSoundEvent::SuperWeaponLaunched { .. } | SimSoundEvent::RadarEvent { .. }
            )
        })
        .collect();
    assert!(matches!(
        launch.as_slice(),
        [
            SimSoundEvent::SuperWeaponLaunched { owner, sw_type: kind, world },
            SimSoundEvent::RadarEvent { radar },
        ] if *owner == russians
            && *kind == sw_type
            && (world.to_cell_sub_z().0, world.to_cell_sub_z().1) == (40, 40)
            && radar.event_type == crate::sim::radar::RadarEventType::ImpactSilent
            && (radar.rx, radar.ry) == (40, 40)
    ));
    assert_eq!(
        curtain(&sim, rhino),
        Some((launch_frame, 750, InvulnKind::IronCurtain))
    );
    let conscript = sim.substrate.entities.get(conscript).unwrap();
    assert!(conscript.lifecycle.object_alive() && conscript.health.current() == 0);
    assert!(!conscript.death.is_dying());
}

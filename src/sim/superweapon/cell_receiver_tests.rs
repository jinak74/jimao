use super::SuperWeaponInstance;
use crate::map::resolved_terrain::ResolvedTerrainCell;
use crate::rules::terrain_rules::SpeedCostProfile;
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::components::DriveCoord;
use crate::sim::world::effective_shared_cell_dummy;
use crate::sim::world::intern_rule_type_ids;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::overlay_cell_mut_for_test;
use crate::sim::{command::Command, house_state::HouseState, production, world::Simulation};

fn fixture() -> (Simulation, RuleSet) {
    fixture_with_extra("")
}

fn fixture_with_extra(extra: &str) -> (Simulation, RuleSet) {
    fixture_with_art(extra, Some(&terminal_art(3, 3)))
}

fn terminal_art(die1_count: i32, die2_count: i32) -> IniFile {

    let mut art = IniFile::from_str(
        &crate::rules::retail_ini_fixture::GI_ART_EXCERPT
            .replace("Die1=134,15,0", &format!("Die1=134,{die1_count},0"))
            .replace("Die2=149,15,0", &format!("Die2=149,{die2_count},0")),
    );
    art.merge(&IniFile::from_str("[BIG]\nFoundation=3x1\n"));
    art
}

fn fixture_with_art(extra: &str, art: Option<&IniFile>) -> (Simulation, RuleSet) {
    let base = "[Countries]\n0=Americans\n\
         [InfantryTypes]\n0=E1\n1=BRUTE\n2=BOOM\n[VehicleTypes]\n0=MTNK\n\
         [AircraftTypes]\n[BuildingTypes]\n0=GAPILE\n1=BIG\n\
         [SuperWeaponTypes]\n0=IC\n1=GM\n\
         [IC]\nType=IronCurtain\nRechargeTime=1\n\
         [GM]\nType=GeneticConverter\nRechargeTime=1\n\
         [General]\nMutateExplosion=no\n\
         [CombatDamage]\nC4Warhead=Super\nIronCurtainDuration=750\n[SpecialWeapons]\nMutateWarhead=Mutate\n\
         [Warheads]\n0=Super\n1=Mutate\n2=DeathWH\n\
         [Super]\nInfDeath=2\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Mutate]\nInfDeath=9\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [BOOM]\nImage=GI\nStrength=100\nSpeed=4\nExplodes=yes\nDeathWeapon=DeathBoom\n\
         [DeathBoom]\nDamage=400\nWarhead=DeathWH\n\
         [DeathWH]\nCellSpread=1\nPercentAtMax=1\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [BIG]\nStrength=1000\nFoundation=3x1\n\
         [E1]\nImage=GI\nStrength=100\nSpeed=4\nCost=200\nTechLevel=1\nOwner=Americans\n\
         [BRUTE]\nImage=GI\nStrength=200\nSpeed=4\n\
         [MTNK]\nStrength=300\nSpeed=6\n\
         [GAPILE]\nStrength=1000\nFoundation=1x1\nFactory=InfantryType\nOwner=Americans\n";
    let mut ini = crate::sim::arena_fixture::clear_ground_ini(base);
    ini.merge(&IniFile::from_str(extra));
    let mut rules = if let Some(art) = art {
        RuleSet::from_ini_with_fixed_art_for_test(&ini, art).unwrap()
    } else {
        RuleSet::from_ini(&ini).unwrap()
    };
    if let Some(art) = art {
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(art));
        assert_eq!(
            rules
                .animation_sequence("E1")
                .unwrap()
                .infantry_action(0)
                .unwrap()
                .frames_per_facing,
            1,
            "the production catalog must resolve GISequence"
        );
    }
    assert!(!rules.general.mutate_explosion);
    assert_eq!(rules.general.mutate_warhead, "Mutate");
    let mut sim = Simulation::with_seed(23);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, None, true, 50_000, 10));
    sim.session.game_options_mut_for_test().super_weapons = true;
    *sim.resolved_terrain = Some(crate::map::resolved_terrain::test_grid(16, 16, |x, y| {
        test_terrain_cell(x, y)
    }));
    sim.set_playfield_bounds_for_test(Some(test_playfield_bounds()));
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    sim.spawn_object_at_height("GAPILE", "Americans", 10, 10, 0, 0, &rules)
        .unwrap();
    (sim, rules)
}

fn launch_command(sim: &mut Simulation, rules: &RuleSet, name: &str, rx: u16, ry: u16) {
    let owner = sim.interner.intern("Americans");
    let sw_type_id = sim.interner.intern(name);

    let mut instance = SuperWeaponInstance::new(sw_type_id, owner, 0);
    instance.is_active = true;
    instance.charge_start_tick = (sim.session.binary_frame()) as i32;
    instance.charge_duration = 1;
    instance.is_ready = true;
    sim.super_weapons
        .map_mut_for_test()
        .entry(owner)
        .or_default()
        .insert(sw_type_id, instance);

    assert!(
        (sim.apply_command_with_overlays(
            crate::sim::command::CommandSender::Player(None),
            "Americans",
            &Command::LaunchSuperWeapon {
                sw_type_id,
                target_rx: rx,
                target_ry: ry,
            },
            rules,
            None,
            &mut crate::sim::world::FrameEffects::default()
        ))
        .is_ok()
    );
    assert!(
        !sim.super_weapons[&owner][&sw_type_id].is_ready,
        "actual command consumes readiness"
    );
}

fn held_infantry_survives_launch(name: &str) {
    let (mut sim, rules) = fixture();
    let owner = sim.interner.intern("Americans");
    assert!(
        production::enqueue_by_type(
            &mut sim,
            &rules,
            "Americans",
            "E1",
            &mut crate::sim::world::FrameEffects::default(),
            false,
        )
        .is_ok()
    );
    let held = sim
        .production
        .factories()
        .view(owner, production::ProductionCategory::Infantry)
        .unwrap()
        .object
        .unwrap()
        .entity_id
        .unwrap();
    let twin = sim
        .construct_object_limbo_at_height(
            "E1",
            "Americans",
            0,
            0,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();

    sim.substrate
        .entities
        .get_mut(twin)
        .unwrap()
        .position
        .put_location(DriveCoord {
            x: 128,
            y: 128,
            z: 0,
        });
    let marked = sim
        .spawn_object_at_height("E1", "Americans", 1, 1, 0, 0, &rules)
        .unwrap();
    assert!(
        sim.substrate
            .entities
            .get(marked)
            .unwrap()
            .lifecycle
            .cell_marked()
    );
    assert!(
        sim.substrate
            .entities
            .get(held)
            .unwrap()
            .lifecycle
            .in_limbo()
    );
    assert!(!sim.substrate.occupancy.contains_entity(0, 0, held));
    assert!(!sim.substrate.occupancy.contains_entity(0, 0, twin));
    assert!(
        sim.substrate
            .occupancy
            .get(1, 1)
            .unwrap()
            .iter_layer(crate::sim::movement::locomotor::MovementLayer::Ground)
            .any(|member| member.entity_id == marked)
    );
    let before_factory = sim
        .production
        .factories()
        .iter_insertion_ordered()
        .into_iter()
        .cloned()
        .collect::<Vec<_>>();
    launch_command(&mut sim, &rules, name, 0, 0);
    for id in [held, twin] {
        let object = sim
            .substrate
            .entities
            .get(id)
            .expect("unmarked object retained");
        assert_eq!(
            object.health.current(),
            100,
            "{name} must use marked cell membership: {id}"
        );
        assert!(!object.death.is_dying());
        assert!(
            object.lifecycle.in_limbo()
                && !object.lifecycle.cell_marked()
                && !object.seldom.in_logic_vector.is_member()
        );
    }
    assert!(
        sim.substrate
            .entities
            .get(marked)
            .is_none_or(|object| object.health.current() == 0),
        "marked control receives the launch"
    );
    assert_eq!(
        sim.production
            .factories()
            .iter_insertion_ordered()
            .into_iter()
            .cloned()
            .collect::<Vec<_>>(),
        before_factory
    );
    production::validate_restored_factory_state(
        &sim.substrate.entities,
        &sim.interner,
        &sim.production,
        &rules,
    )
    .unwrap();
}

#[test]
fn iron_curtain_command_does_not_damage_factory_held_or_unmarked_infantry() {
    held_infantry_survives_launch("IC");
}

#[test]
fn genetic_converter_per_cell_retires_animated_victim_through_production_frames() {
    animated_mutation_victim_retires(false);
}

#[test]
fn genetic_converter_explosion_retires_animated_victim_through_production_frames() {
    animated_mutation_victim_retires(true);
}

fn animated_mutation_victim_retires(explosion: bool) {
    let (mut sim, mut rules) = fixture_with_extra(
        "[Warheads]\n3=MutationAoE\n[SpecialWeapons]\nMutateExplosionWarhead=MutationAoE\n\
         [MutationAoE]\nCellSpread=1\nPercentAtMax=1\nInfDeath=9\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    );
    rules.general.mutate_explosion = explosion;
    let victim = sim
        .spawn_object_at_height("E1", "Americans", 5, 5, 0, 0, &rules)
        .unwrap();
    let object = sim.substrate.entities.get(victim).unwrap();
    assert_eq!(object.infantry_sprite_pose(), Some((-1, 0)));
    assert!(object.animation.is_none(), "Doing owns the Infantry pose");
    assert!(object.lifecycle.cell_marked() && object.seldom.in_logic_vector.is_member());
    launch_command(&mut sim, &rules, "GM", 5, 5);

    assert!(
        sim.substrate
            .entities
            .get(victim)
            .is_none_or(|object| !object.lifecycle.object_alive())
    );
    assert!(!sim.substrate.occupancy.contains_entity(5, 5, victim));
    assert!(!sim.live_object_order_snapshot().contains(&victim));
    sim.advance_tick(&[], Some(&rules), None, None, 100);
    assert!(sim.substrate.entities.get(victim).is_none());
}

#[test]
fn infantry_effect_only_cleanup_follows_recursive_deaths() {
    use crate::sim::world::LifecycleTestEvent;

    let (mut sim, rules) =
        fixture_with_extra("[Super]\nInfDeath=3\n[DeathWH]\nCellSpread=2\nInfDeath=3\n");
    let parent = sim
        .spawn_object_at_height("BOOM", "Americans", 5, 5, 0, 0, &rules)
        .unwrap();
    let child = sim
        .spawn_object_at_height("E1", "Americans", 7, 5, 0, 0, &rules)
        .unwrap();
    launch_command(&mut sim, &rules, "IC", 5, 5);
    let uninit_order: Vec<_> = sim
        .lifecycle_test_events_for_test()
        .iter()
        .filter_map(|event| match event {
            LifecycleTestEvent::UninitClassPre { stable_id }
                if [parent, child].contains(stable_id) =>
            {
                Some(*stable_id)
            }
            _ => None,
        })
        .collect();

    assert_eq!(uninit_order, [child, parent]);
    for id in [parent, child] {
        let entity = sim.substrate.entities.get(id).unwrap();
        assert!(entity.lifecycle.in_limbo() && !entity.seldom.in_logic_vector.is_member());
    }
    sim.advance_tick(&[], Some(&rules), None, None, 100);
    assert!(!sim.substrate.entities.contains(parent));
    assert!(!sim.substrate.entities.contains(child));
}

#[test]
fn infantry_same_frame_firer_death_keeps_electric_consequences() {
    for inf_death in [2, 3] {
        let mut art = terminal_art(3, 3);

        art.merge(&IniFile::from_str("[GI]\nFireUp=0\n"));
        let (mut sim, rules) = fixture_with_art(
            &format!(
                "[VehicleTypes]\n1=TESLA\n[E1]\nPrimary=Rifle\nSight=8\n\
         [TESLA]\nStrength=300\nSpeed=6\nSight=8\nPrimary=Coil\n\
         [Rifle]\nDamage=1\nROF=50\nRange=10\nProjectile=SlowShot\nSpeed=10\nWarhead=KILL\n\
         [SlowShot]\nImage=none\nROT=1\n\
         [Coil]\nDamage=1000\nROF=50\nRange=10\nWarhead=KILL\nIsElectricBolt=yes\n\
         [Warheads]\n3=KILL\n[KILL]\nInfDeath={inf_death}\nCellSpread=0\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [CombatDamage]\nDefaultSparkSystem=SparkSys\n[ParticleSystems]\n0=SparkSys\n\
         [SparkSys]\nBehavesLike=Spark\nHoldsWhat=Spark\nParticleCap=6\nSparkSpawnFrames=1\nLifetime=200\n\
         [Particles]\n0=Spark\n[Spark]\nBehavesLike=Spark\nMaxEC=500\n",
            ),
            Some(&art),
        );
        let infantry = sim
            .spawn_object_at_height(
                "E1",
                "Americans",
                5,
                5,
                crate::util::direction_tables::facing8_from_delta(1, 0),
                0,
                &rules,
            )
            .unwrap();

        let target_position = &sim.substrate.entities.get(infantry).unwrap().position;
        let tesla_facing = (crate::sim::movement::turret::facing_toward_lepton(
            6,
            5,
            crate::util::lepton::CELL_CENTER_LEPTON,
            crate::util::lepton::CELL_CENTER_LEPTON,
            target_position.rx(),
            target_position.ry(),
            target_position.sub_x(),
            target_position.sub_y(),
        ) >> 8) as u8;
        let tesla = sim
            .spawn_object_at_height("TESLA", "Russians", 6, 5, tesla_facing, 0, &rules)
            .unwrap();

        for (source, target) in [(infantry, tesla), (tesla, infantry)] {
            assert!(crate::sim::combat::install_entity_attack_target_for_test(
                &mut sim.substrate.entities,
                source,
                target
            ));
        }
        let frame = sim
            .advance_app_frame(
                &[],
                &rules,
                67,
                crate::sim::world::TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("fixture frame must complete");
        assert_eq!(
            frame
                .fire_events
                .iter()
                .map(|event| event.attacker_id)
                .collect::<Vec<_>>(),
            [infantry, tesla],
            "Infantry fires before its fatal receiver in the same frame"
        );
        assert_eq!(
            sim.projectiles.iter().filter(|(_, bullet)| {
                bullet.in_logic_vector()
                    && bullet.guidance().is_some_and(|guidance| guidance.rot == 1)
                    && matches!(bullet.target(), crate::sim::projectile::ProjectileTarget::Entity(id) if id == tesla)
            }).count(),
            1,
            "the Rifle bullet must remain live so its removal cannot skip the Tesla bullet"
        );
        if inf_death == 2 {
            let object = sim.substrate.entities.get(infantry).unwrap();
            assert_eq!(
                object.infantry_sprite_pose(),
                Some((12, 0)),
                "queued FireUp must not overwrite the terminal sequence"
            );
        } else {
            assert!(!sim.substrate.entities.contains(infantry));
        }
        assert_eq!(
            sim.particle_systems().len(),
            1,
            "fatal target resolves until spark delivery"
        );
        let spark_id = *sim.particle_systems().iter().next().unwrap().0;
        assert!(sim.live_object_order_snapshot().contains(&spark_id));
        for visit in 1..=3 {
            sim.advance_tick(&[], Some(&rules), None, None, 100);
            assert_eq!(
                sim.substrate.entities.contains(infantry),
                inf_death == 2 && visit < 3
            );

            assert!(
                sim.particle_systems().iter().all(|(id, _)| *id == spark_id),
                "no repeated death discharge"
            );
        }
    }
}

#[test]
fn infantry_receiver_sequences_finish_through_production_frames() {

    for (inf_death, doing) in [(1, 11), (2, 12)] {
        let (mut sim, rules) = fixture_with_extra(&format!("[Super]\nInfDeath={inf_death}\n"));
        let victim = sim
            .spawn_object_at_height("E1", "Americans", 5, 5, 0, 0, &rules)
            .unwrap();
        launch_command(&mut sim, &rules, "IC", 5, 5);
        let object = sim.substrate.entities.get(victim).unwrap();

        assert!(!object.death.is_dying() && object.lifecycle.object_alive());
        assert_eq!(object.health.current(), 0);
        assert_eq!(object.infantry_sprite_pose(), Some((doing, 0)));
        assert_eq!(object.native_stage().rate(), 1);
        assert_eq!(object.native_stage().timer().start_frame(), 0);
        assert_eq!(object.native_stage().timer().duration(), 1);
        for frame in 0..=3 {
            sim.advance_tick(&[], Some(&rules), None, None, 100);
            assert_eq!(
                sim.substrate.entities.contains(victim),
                frame < 3,
                "InfDeath={inf_death}, frame={frame}"
            );
            if frame < 3 {
                let object = sim.substrate.entities.get(victim).unwrap();
                assert_eq!(object.infantry_sprite_pose(), Some((doing, frame)));
                assert!(
                    object.lifecycle.cell_marked() && object.seldom.in_logic_vector.is_member()
                );
            }
        }
        assert!(!sim.substrate.occupancy.contains_entity(5, 5, victim));
        assert!(!sim.live_object_order_snapshot().contains(&victim));
    }
}

#[test]
fn zero_count_death_request_leaves_an_infantryman_the_health_reset_revives() {
    let art = terminal_art(3, 0);
    let (mut sim, rules) = fixture_with_art("", Some(&art));
    let victim = sim
        .spawn_object_at_height("E1", "Americans", 5, 5, 0, 0, &rules)
        .unwrap();
    assert!(sim.infantry_do_action(victim, 0, true, &rules).unwrap());
    let before = *sim.substrate.entities.get(victim).unwrap().native_stage();
    launch_command(&mut sim, &rules, "IC", 5, 5);
    let object = sim.substrate.entities.get(victim).unwrap();

    assert_eq!(object.infantry_sprite_pose(), Some((0, before.value())));
    assert_eq!(*object.native_stage(), before);
    assert_eq!(object.health.current(), 0);
    assert!(
        !object.death.is_dying()
            && object.lifecycle.object_alive()
            && object.lifecycle.cell_marked()
            && object.seldom.in_logic_vector.is_member()
    );
    sim.advance_tick(&[], Some(&rules), None, None, 100);
    let object = sim
        .substrate
        .entities
        .get(victim)
        .expect("the refused death removes no one");
    assert_eq!(object.health.current(), 1);
    assert!(object.is_ai_alive());
}

#[test]
fn genetic_converter_command_uses_selected_bridge_membership() {
    let (mut sim, rules) = fixture();
    let ground = sim
        .spawn_object_at_height("E1", "Americans", 5, 5, 0, 0, &rules)
        .unwrap();
    {
        let cell = sim
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(5, 5)
            .unwrap();
        cell.bridge_facts.raw_flags = crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
        cell.has_bridge_deck = true;
        cell.bridge_walkable = true;
        cell.bridge_deck_level = 4;
    }
    let mut deck = Vec::new();
    for _ in 0..2 {
        let id = sim
            .construct_object_limbo_at_height(
                "E1",
                "Americans",
                5,
                5,
                0,
                4,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        {
            let actor = sim.substrate.entities.get_mut(id).unwrap();
            actor.position.put_location(DriveCoord {
                x: 1408,
                y: 1408,
                z: 416,
            });
            actor.position.set_z_for_test(4);
            actor.set_on_bridge(true);
        }
        assert!(matches!(
            sim.reveal(id),
            crate::sim::world::RevealOutcome::Revealed { .. }
        ));
        deck.push(id);
    }
    launch_command(&mut sim, &rules, "GM", 5, 5);
    assert_eq!(
        sim.substrate.entities.get(ground).unwrap().health.current(),
        100
    );

    for &id in &deck {
        assert!(
            sim.substrate
                .entities
                .get(id)
                .is_none_or(|object| !object.lifecycle.object_alive())
        );
        assert!(!sim.substrate.occupancy.contains_entity(5, 5, id));
    }
}

#[test]
fn iron_curtain_command_forces_authored_strength_and_attributes_retained_deaths() {
    use crate::sim::superweapon::invulnerability::{InvulnKind, apply_invulnerability};
    let (mut sim, rules) = fixture();
    let owner = sim.interner.intern("Americans");
    let enemy = sim.interner.intern("Soviet");
    sim.houses
        .register(HouseState::new(enemy, 1, None, true, 10_000, 10));
    let tank = sim
        .spawn_object_at_height("MTNK", "Americans", 5, 5, 0, 0, &rules)
        .unwrap();
    let over_strength = sim
        .construct_object_limbo_at_height(
            "E1",
            "Soviet",
            5,
            5,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let wounded = sim
        .construct_object_limbo_at_height(
            "E1",
            "Soviet",
            5,
            5,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();

    for id in [over_strength, wounded] {
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .position
            .put_location(DriveCoord::cell(5, 5, 0));
        assert!(matches!(
            sim.reveal(id),
            crate::sim::world::RevealOutcome::Revealed { .. }
        ));
    }

    let frame = sim.session.binary_frame();
    {
        let object = sim.substrate.entities.get_mut(over_strength).unwrap();
        object.health.set_for_test(150);
    }
    {
        let object = sim.substrate.entities.get_mut(wounded).unwrap();
        object.health.set_for_test(40);
        apply_invulnerability(object, frame, 100, InvulnKind::IronCurtain);
    }
    launch_command(&mut sim, &rules, "IC", 5, 5);
    assert_eq!(
        sim.substrate
            .entities
            .get(over_strength)
            .unwrap()
            .health
            .current(),
        50,
        "receiver damage is authored Strength=100 despite actual HP150"
    );
    let dead = sim.substrate.entities.get(wounded).unwrap();
    assert_eq!(
        dead.health.current(),
        0,
        "forced C4 bypasses prior invulnerability"
    );
    assert!(
        !dead.death.is_dying()
            && dead.lifecycle.object_alive()
            && dead.lifecycle.cell_marked()
            && dead.seldom.in_logic_vector.is_member()
    );
    assert_eq!(dead.infantry_sprite_pose(), Some((12, 0)));
    assert_eq!(dead.seldom.kill_record.killer(), Some(owner));

    sim.uninit_with_rules(wounded, &rules);
    assert_eq!(sim.houses[&owner].stats().units_killed(), 1);
    assert_eq!(sim.houses[&enemy].stats().units_lost(), 1);
    assert!(
        sim.substrate
            .entities
            .get(tank)
            .unwrap()
            .invulnerability
            .is_some()
    );
}

#[test]
fn iron_curtain_command_selects_deck_members_and_overlapping_foundation() {
    use crate::sim::movement::locomotor::MovementLayer;
    let (mut sim, rules) = fixture();
    let ground = sim
        .spawn_object_at_height("MTNK", "Americans", 5, 5, 0, 0, &rules)
        .unwrap();
    {
        let cell = sim
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(5, 5)
            .unwrap();
        cell.bridge_facts.raw_flags = crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
        cell.has_bridge_deck = true;
        cell.bridge_walkable = true;
        cell.bridge_deck_level = 4;
    }
    let deck = sim
        .construct_object_limbo_at_height(
            "MTNK",
            "Americans",
            5,
            5,
            0,
            4,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    {
        let actor = sim.substrate.entities.get_mut(deck).unwrap();
        actor.position.put_location(DriveCoord {
            x: 1408,
            y: 1408,
            z: 416,
        });
        actor.position.set_z_for_test(4);
        actor.set_on_bridge(true);
    }
    sim.reveal(deck);
    let big = sim
        .spawn_object_at_height("BIG", "Americans", 2, 4, 0, 0, &rules)
        .unwrap();
    let outside = sim
        .spawn_object_at_height("MTNK", "Americans", 7, 7, 0, 0, &rules)
        .unwrap();
    let twin = sim
        .construct_object_limbo_at_height(
            "MTNK",
            "Americans",
            4,
            4,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    sim.substrate
        .entities
        .get_mut(twin)
        .unwrap()
        .position
        .put_location(DriveCoord {
            x: 1152,
            y: 1152,
            z: 0,
        });
    assert!(
        sim.substrate
            .occupancy
            .get(5, 5)
            .unwrap()
            .iter_layer(MovementLayer::Bridge)
            .any(|member| member.entity_id == deck)
    );
    assert!(sim.substrate.occupancy.contains_entity(4, 4, big));
    assert_eq!(sim.substrate.entities.get(big).unwrap().position.rx(), 2);
    launch_command(&mut sim, &rules, "IC", 5, 5);
    for id in [deck, big] {
        assert!(
            sim.substrate
                .entities
                .get(id)
                .unwrap()
                .invulnerability
                .is_some(),
            "selected member {id}"
        );
    }
    for id in [ground, outside, twin] {
        assert!(
            sim.substrate
                .entities
                .get(id)
                .unwrap()
                .invulnerability
                .is_none(),
            "excluded member {id}"
        );
    }
}

#[test]
fn iron_curtain_command_runs_nested_death_before_the_next_native_cell() {

    for (boomer_x, tank_x, survives) in [(5, 6, false), (6, 5, true)] {
        let (mut sim, rules) = fixture();
        sim.spawn_object_at_height("BOOM", "Americans", boomer_x, 5, 0, 0, &rules)
            .unwrap();
        let tank = sim
            .spawn_object_at_height("MTNK", "Americans", tank_x, 5, 0, 0, &rules)
            .unwrap();
        launch_command(&mut sim, &rules, "IC", 5, 5);
        let object = sim.substrate.entities.get(tank).unwrap();
        assert_eq!(
            object.health.current() > 0,
            survives,
            "center/east receiver ordering"
        );
        assert_eq!(object.invulnerability.is_some(), survives);
    }
}

#[test]
fn iron_curtain_command_uses_packed_aliases_and_stamps_missing_cells() {
    command_uses_packed_aliases_and_stamps_missing_cells("IC", "MTNK");
}

fn command_uses_packed_aliases_and_stamps_missing_cells(name: &str, object_type: &str) {
    for (x, y) in [(512, 1), (u16::MAX, 2)] {
        let (mut sim, rules) = fixture();
        let victim = sim
            .spawn_object_at_height(object_type, "Americans", 0, 2, 0, 0, &rules)
            .unwrap();
        launch_command(&mut sim, &rules, name, x, y);
        let object = sim.substrate.entities.get(victim).unwrap();
        assert!(
            object.invulnerability.is_some(),
            "fixed-stride alias / independent word wrap reaches actual cell (0,2)"
        );
    }
    let (mut sim, rules) = fixture();
    let victim = sim
        .spawn_object_at_height(object_type, "Americans", 5, 5, 0, 0, &rules)
        .unwrap();
    let original_hp = sim.substrate.entities.get(victim).unwrap().health.current();
    let allocated: Vec<_> = (0..16)
        .flat_map(|y| (0..16).map(move |x| (x, y)))
        .filter(|&cell| cell != (5, 5))
        .collect();
    sim.resolved_terrain
        .as_mut()
        .unwrap()
        .test_set_native_allocated_cells(&allocated);
    for mapless in [false, true] {
        if mapless {
            *sim.resolved_terrain = None;
        }
        launch_command(&mut sim, &rules, name, 5, 5);
        let object = sim.substrate.entities.get(victim).unwrap();
        assert_eq!(object.health.current(), original_hp);
        assert!(!object.death.is_dying() && object.invulnerability.is_none());
        assert_eq!(
            effective_shared_cell_dummy(sim.resolved_terrain.as_ref(), &sim.shared_cell_dummy)
                .snapshot()
                .coord,
            if mapless { (6, 6) } else { (5, 5) },
            "missing lookup stamps the process dummy; mapless visits through the final native cell"
        );
    }
}

#[test]
fn iron_curtain_command_observes_native_deck_order_after_nested_bridge_drop_in() {
    use crate::sim::bridge_state::BridgeRuntimeState;
    use crate::sim::movement::locomotor::MovementLayer;
    let (mut sim, rules) = fixture_with_extra("[DeathWH]\nWall=yes\n[DeathBoom]\nDamage=2000\n");
    assert!(rules.warhead("DeathWH").unwrap().wall);

    let span = [(5, 5), (5, 4), (5, 3), (5, 2), (5, 6)];

    for &(x, y) in &span {
        sim.resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(x, y)
            .unwrap()
            .level = 3;
    }
    sim.resolved_terrain
        .as_mut()
        .unwrap()
        .apply_runtime_bridge_mark_stamp(
            crate::map::bridge_facts::BridgeFlagStamp::new((5, 5), 0, true),
            crate::map::bridge_facts::BridgeStampFamily::Nesw,
        );
    for &(x, y) in &span {
        let cell = sim
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(x, y)
            .unwrap();

        cell.level = 3;
        cell.has_bridge_deck = cell.bridge_facts.has_structural_bridge();
        cell.bridge_walkable = cell.has_bridge_deck;
        cell.bridge_deck_level = if cell.has_bridge_deck { 7 } else { 3 };
    }
    sim.resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(5, 5)
        .unwrap()
        .bridge_facts
        .raw_flags |= 0x2000;
    let anchor =
        overlay_cell_mut_for_test(sim.resolved_terrain.as_ref(), &mut sim.overlay_grid, 5, 5);
    anchor.overlay_id = Some(24);
    anchor.overlay_data = 6;
    let state =
        BridgeRuntimeState::from_resolved_terrain(sim.resolved_terrain.as_ref().unwrap(), true, 1);
    *sim.bridge_state = Some(state);

    let tank = sim
        .construct_object_limbo_at_height(
            "MTNK",
            "Americans",
            5,
            5,
            0,
            7,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    {
        let actor = sim.substrate.entities.get_mut(tank).unwrap();
        actor.position.put_location(DriveCoord {
            x: 1408,
            y: 1408,
            z: 728,
        });
        actor.position.set_z_for_test(7);
        actor.set_on_bridge(true);
    }
    sim.reveal(tank);

    sim.substrate
        .entities
        .get_mut(tank)
        .unwrap()
        .health
        .set_for_test(10_000);
    let boomer = sim
        .construct_object_limbo_at_height(
            "BOOM",
            "Americans",
            5,
            5,
            0,
            7,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    {
        let actor = sim.substrate.entities.get_mut(boomer).unwrap();
        actor.position.put_location(DriveCoord {
            x: 1408,
            y: 1408,
            z: 728,
        });
        actor.position.set_z_for_test(7);
        actor.set_on_bridge(true);
    }
    sim.reveal(boomer);
    assert_eq!(
        sim.substrate
            .occupancy
            .get(5, 5)
            .unwrap()
            .snapshot_layer(MovementLayer::Bridge),
        vec![boomer, tank]
    );
    let unmarked = sim
        .construct_object_limbo_at_height(
            "MTNK",
            "Americans",
            5,
            5,
            0,
            7,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    {
        let actor = sim.substrate.entities.get_mut(unmarked).unwrap();
        actor.position.put_location(DriveCoord {
            x: 1408,
            y: 1408,
            z: 728,
        });
        actor.position.set_z_for_test(7);
        actor.set_on_bridge(true);
    }
    launch_command(&mut sim, &rules, "IC", 5, 5);
    let current = sim.substrate.entities.get(boomer).unwrap();
    assert!(
        current.health.current() == 0 && !current.on_bridge(),
        "nested fallout relayers the retained current receiver"
    );
    let recipient = sim.substrate.entities.get(tank).unwrap();
    assert!(!recipient.on_bridge() && recipient.health.current() > 0);
    assert!(
        recipient.invulnerability.is_none(),
        "native deck traversal prepends tank after boomer; current boomer then has no successor"
    );
    let ground = sim
        .substrate
        .occupancy
        .get(5, 5)
        .unwrap()
        .snapshot_layer(MovementLayer::Ground);
    assert_eq!(ground, vec![tank, boomer]);
    let twin = sim.substrate.entities.get(unmarked).unwrap();
    assert!(twin.on_bridge() && twin.lifecycle.in_limbo() && !twin.lifecycle.cell_marked());
    assert_eq!(
        twin.position.z(),
        7,
        "unmarked deck coordinate is not a DropIn recipient"
    );
    assert_eq!(
        sim.substrate
            .occupancy
            .get(5, 5)
            .unwrap()
            .snapshot_layer(MovementLayer::Bridge),
        Vec::<u64>::new()
    );
}

pub(super) fn test_playfield_bounds() -> crate::sim::cell_rect::PlayfieldBounds {
    crate::sim::cell_rect::PlayfieldBounds {
        base: 0,
        off_fc: -100,
        off_100: -100,
        off_104: 200,
        off_108: 200,
    }
}

pub(super) fn test_terrain_cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
    ResolvedTerrainCell {
        speed_costs: SpeedCostProfile {
            foot: Some(crate::util::native_x87::NativeF32Bits::ONE),
            track: Some(crate::util::native_x87::NativeF32Bits::ONE),
            wheel: Some(crate::util::native_x87::NativeF32Bits::ONE),
            hover: Some(crate::util::native_x87::NativeF32Bits::ONE),
            amphibious: Some(crate::util::native_x87::NativeF32Bits::ONE),
            winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
            ..SpeedCostProfile::default()
        },
        base_speed_costs: SpeedCostProfile {
            foot: Some(crate::util::native_x87::NativeF32Bits::ONE),
            track: Some(crate::util::native_x87::NativeF32Bits::ONE),
            wheel: Some(crate::util::native_x87::NativeF32Bits::ONE),
            hover: Some(crate::util::native_x87::NativeF32Bits::ONE),
            amphibious: Some(crate::util::native_x87::NativeF32Bits::ONE),
            winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
            ..SpeedCostProfile::default()
        },
        ..crate::map::resolved_terrain::test_flat_cell(rx, ry)
    }
}

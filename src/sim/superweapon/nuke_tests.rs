use super::SuperWeaponInstance;
use super::chronosphere_tests::{retail_rules_binding, world_with};
use crate::map::lighting::{ParsedLightingProfiles, parse_lighting_profiles};
use crate::map::resolved_terrain::{
    ResolvedTerrainCell, SharedCellDummy, test_flat_cell, test_grid,
};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::SuperWeaponKind;
use crate::sim::anim_class::AnimId;
use crate::sim::anim_class::destroy_anim;
use crate::sim::anim_class::psi_warning_detected_by;
use crate::sim::anim_class::scalar_delete_anim;
use crate::sim::anim_class::scalar_delete_load_terrain_anims;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::house_state::HouseState;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::light_sources::LightingEvent;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::projectile::{
    NukeImpactContext, Projectile, ProjectileCollisionPolicy, ProjectileCoord,
    ProjectileDetonationReason, ProjectilePayload, ProjectileSpawn, ProjectileStore,
    ProjectileTarget, ProjectileTrajectory, ProjectileVelocity, ProjectileVisualState,
    TargetExpiryPolicy,
};
use crate::sim::radar::RadarEventType;
use crate::sim::scenario_session::{ScenarioLightingProfile, ScenarioLightingState};
use crate::sim::timer::CdTimer;
use crate::sim::world::conceal_anim;
use crate::sim::world::effective_shared_cell_dummy;
use crate::sim::world::intern_rule_type_ids;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::set_logic_order_for_test;
use crate::sim::world::{SimSoundEvent, Simulation};
use crate::util::save_codec;
use serde_json::{Value, json};

const TARGET: (u16, u16) = (40, 40);

const NUKE_BALL_FRAMES: i32 = 20;

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn ints(value: &Value) -> Vec<i32> {
    value.as_array().unwrap().iter().map(int).collect()
}

fn coord(value: &Value) -> ProjectileCoord {
    let xyz = ints(value);
    ProjectileCoord::new(xyz[0], xyz[1], xyz[2])
}

fn has_event(row: &Value, name: &str) -> bool {
    row["events"]
        .as_array()
        .unwrap()
        .iter()
        .any(|event| event[0] == name)
}

fn nuke_spawn(
    interner: &mut StringInterner,
    warhead: &str,
    origin: ProjectileCoord,
    weapon: Option<&crate::rules::weapon_type::WeaponType>,
) -> ProjectileSpawn {
    let target = ProjectileCoord::new(origin.x + 10 * 256, origin.y, origin.z);
    ProjectileSpawn {
        native_unique_id: 0,
        line_trail: None,
        flat: false,
        source_id: 0,
        origin,
        target: ProjectileTarget::Cell {
            rx: (target.x / 256) as u16,
            ry: (target.y / 256) as u16,
        },
        initial_target_position: target,
        payload: ProjectilePayload::new(
            600,
            interner.intern(warhead),
            weapon
                .and_then(|weapon| weapon.projectile.as_deref())
                .map(|name| interner.intern(name)),
            weapon.is_some_and(|weapon| weapon.bright),
        )
        .with_installed_weapon(weapon.map(|weapon| interner.intern(&weapon.id))),
        speed_leptons_per_frame: 64,
        velocity: ProjectileVelocity::new(64, 0, 0),
        trajectory: ProjectileTrajectory::Straight,
        guidance: None,
        visual: ProjectileVisualState::new(0, 0, 0),
        arm_frames: 0,
        fuse_frames: None,
        ranged_fuse: false,
        tracks_target: false,
        target_expiry: TargetExpiryPolicy::Expire,
        collision: ProjectileCollisionPolicy::NONE,
    }
}

fn flash_state(lighting: &ScenarioLightingState) -> Vec<i32> {
    let (status, start, duration) = lighting.nuke_flash_for_test();
    vec![status, start, duration]
}

#[test]
fn ares_flash_with_a_negative_duration_never_steps() {
    let mut lighting = ScenarioLightingState::default();
    lighting.set_nuke_flash_for_test(1, 100, -5);
    assert!(!lighting.step_nuke_flash(5000));
    assert_eq!(flash_state(&lighting), [1, 100, -5]);
}

fn launch_rules(types: &[(bool, i32, i32)]) -> RuleSet {
    const SUPERS: [&str; 4] = ["SW0", "SW1", "SW2", "NukeSpecial"];
    let mut rules = String::from(
        "[General]\n[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
         [SuperWeaponTypes]\n0=SW0\n1=SW1\n2=SW2\n3=NukeSpecial\n\
         [SW0]\nType=IronCurtain\n[SW1]\nType=IronCurtain\n[SW2]\nType=IronCurtain\n\
         [NukeSpecial]\nType=MultiMissile\n[BuildingTypes]\n",
    );
    let mut art = String::new();
    for slot in 0..types.len() {
        rules += &format!("{slot}=SILO{slot}\n");
    }
    for (slot, &(silo, weapon, weapon2)) in types.iter().enumerate() {
        rules += &format!("[SILO{slot}]\nStrength=1000\nFoundation=1x1\nNukeSilo={silo}\n");
        for (key, index) in [("SuperWeapon", weapon), ("SuperWeapon2", weapon2)] {
            if let Ok(index) = usize::try_from(index) {
                rules += &format!("{key}={}\n", SUPERS[index]);
            }
        }
        art += &format!("[SILO{slot}]\nFoundation=1x1\n");
    }
    let art = IniFile::from_str(&art);
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(&rules),
        &art,
    )
    .unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    rules
}

fn step(sim: &mut Simulation, rules: &RuleSet) {
    let commands = sim.take_due_commands();
    sim.advance_tick(&commands, Some(rules), None, None, 33);
}

fn run_until(
    sim: &mut Simulation,
    rules: &RuleSet,
    frames: u32,
    mut done: impl FnMut(&Simulation) -> bool,
) -> u32 {
    for frame in 1..=frames {
        step(sim, rules);
        if done(sim) {
            return frame;
        }
    }
    panic!("not reached in {frames} frames");
}

fn bullets_of<'a>(sim: &'a Simulation, weapon: &str) -> Vec<(u64, &'a Projectile)> {
    sim.projectiles
        .iter()
        .filter(|(_, bullet)| {
            bullet
                .payload()
                .installed_weapon()
                .is_some_and(|id| sim.interner.resolve(id) == weapon)
        })
        .map(|(&id, bullet)| (id, bullet))
        .collect()
}

fn psi_warnings(sim: &Simulation) -> Vec<Option<u64>> {
    sim.substrate
        .anims
        .iter()
        .filter(|(_, anim)| sim.interner.resolve(anim.type_id()) == "PSIWARN")
        .map(|(_, anim)| anim.attached_bullet())
        .collect()
}

#[test]
fn retail_nuclear_missile_rises_falls_and_strikes_its_target() {
    let Some(mut rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()
    else {
        return;
    };

    for name in ["PSIWARN", "NUKETO"] {
        rules.bind_anim_frame_count_for_test(name, 20);
    }
    rules.bind_anim_frame_count_for_test("NUKEBALL", NUKE_BALL_FRAMES);

    let nuke = rules.super_weapon("NukeSpecial").unwrap();
    assert_eq!(
        (
            nuke.kind,
            nuke.weapon_type.as_deref(),
            nuke.ai_defend_against,
            nuke.recharge_time_frames
        ),
        (
            SuperWeaponKind::MultiMissile,
            Some("NukeCarrier"),
            true,
            9000
        )
    );
    let silo_type = rules.object("NAMISL").unwrap();
    assert!(silo_type.nuke_silo);
    assert_eq!(silo_type.super_weapon.as_deref(), Some("NukeSpecial"));
    assert_eq!(silo_type.charged_anim_time, 1.0);
    assert_eq!(rules.general.nuke_take_off, "NUKETO");
    assert_eq!(rules.general.ai_super_defense_probability, vec![90, 50, 10]);
    assert_eq!(rules.general.ai_super_defense_distance, 12 * 256);
    let up = rules
        .projectile(
            rules
                .weapon("NukeCarrier")
                .unwrap()
                .projectile
                .as_deref()
                .unwrap(),
        )
        .unwrap();
    assert_eq!(up.detonation_altitude, 20000);
    let payload = rules.weapon("NukePayload").unwrap();
    assert_eq!(
        (
            payload.damage,
            payload.warhead.as_deref(),
            payload.rad_level
        ),
        (600, Some("NUKE"), 500)
    );

    let mut sim = Simulation::with_seed(11);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let russians = sim.interner.intern("Russians");
    let americans = sim.interner.intern("Americans");
    for (id, side, human) in [(russians, 1, true), (americans, 0, false)] {
        sim.houses
            .register(HouseState::new(id, side, None, human, 0, 10));
    }
    {

        let house = sim.houses.get_mut(&americans).unwrap();
        house.set_base_center_for_test(Some((42, 42)));
        house.set_difficulty_for_test(crate::sim::house_state::HouseDifficulty::Hard);
    }
    sim.session.game_options_mut_for_test().super_weapons = true;
    *sim.resolved_terrain = Some(test_grid(
        64,
        64,
        super::cell_receiver_tests::test_terrain_cell,
    ));
    sim.set_playfield_bounds_for_test(Some(super::cell_receiver_tests::test_playfield_bounds()));
    let silo = sim
        .spawn_object_at_height("NAMISL", "Russians", 10, 10, 0, 0, &rules)
        .expect("the silo stands");

    for at in [(20, 10), (24, 10)] {
        sim.spawn_object_at_height("NAPOWR", "Russians", at.0, at.1, 0, 0, &rules)
            .expect("the power plant stands");
    }
    let tank = sim
        .spawn_object_at_height("MTNK", "Americans", TARGET.0, TARGET.1, 0, 0, &rules)
        .unwrap();
    let sw_type: InternedId = sim.interner.intern("NukeSpecial");
    let mut instance = SuperWeaponInstance::new(sw_type, russians, 0);
    instance.is_active = true;
    instance.charge_start_tick = (sim.session.binary_frame()) as i32;
    instance.charge_duration = 9000;
    instance.is_ready = true;
    sim.super_weapons
        .map_mut_for_test()
        .entry(russians)
        .or_default()
        .insert(sw_type, instance);

    sim.queue_command(CommandEnvelope::new(
        russians,
        sim.session.tick() + 1,
        Command::LaunchSuperWeapon {
            sw_type_id: sw_type,
            target_rx: TARGET.0,
            target_ry: TARGET.1,
        },
    ));
    let launch_frame = sim.session.binary_frame() as i32;
    run_until(&mut sim, &rules, 3, |sim| {
        !bullets_of(sim, "NukeCarrier").is_empty()
    });

    let instance = &sim.super_weapons[&russians][&sw_type];
    assert!(!instance.is_ready);
    assert_eq!(instance.charge_duration, 9000);
    assert!(instance.charge_start_tick >= launch_frame);
    assert_eq!(sim.houses[&russians].nuke_target(), TARGET);
    assert!(sim.sound_events.iter().any(|event| matches!(
        event,
        SimSoundEvent::SuperWeaponLaunched { owner, world, .. }
            if *owner == russians && world.to_cell_sub_z().0 == 40 && world.to_cell_sub_z().1 == 40
    )));

    assert_eq!(sim.houses[&americans].super_weapon_defense().0, (42, 42));
    let (missile, _) = bullets_of(&sim, "NukeCarrier")[0];
    assert_eq!(sim.projectiles.get(missile).unwrap().source_id(), silo);

    assert_eq!(
        sim.projectiles.get(missile).unwrap().firer_house(),
        Some(russians)
    );
    assert_eq!(psi_warnings(&sim), vec![Some(missile)]);

    let detected = |sim: &Simulation, viewer| {
        sim.substrate
            .anims
            .iter()
            .filter(|(_, anim)| sim.interner.resolve(anim.type_id()) == "PSIWARN")
            .any(|(_, anim)| {
                psi_warning_detected_by(
                    &sim.substrate.entities,
                    &sim.interner,
                    &sim.house_alliances,
                    sim.resolved_terrain.as_ref(),
                    &sim.shared_cell_dummy,
                    &sim.power_states,
                    sim.session.binary_frame(),
                    viewer,
                    anim,
                    &rules,
                )
            })
    };
    let place = |sim: &mut Simulation, kind, owner, at: (u16, u16)| {
        sim.spawn_object_at_height(kind, owner, at.0, at.1, 0, 0, &rules)
            .expect("the building stands");
        step(sim, &rules);
    };
    place(&mut sim, "NAPOWR", "Americans", (50, 50));

    place(&mut sim, "NAPSIS", "Americans", (60, 40));
    assert!(!detected(&sim, americans), "beyond the radius");
    place(&mut sim, "NAPSIS", "Russians", (50, 40));
    assert!(!detected(&sim, russians), "the launcher's own warning");

    place(&mut sim, "NAPSIS", "Americans", (54, 40));
    assert!(detected(&sim, americans));

    let warning = sim
        .substrate
        .anims
        .iter()
        .find(|(_, anim)| sim.interner.resolve(anim.type_id()) == "PSIWARN")
        .map(|(&id, _)| id)
        .unwrap();
    let on_map = std::mem::replace(
        sim.substrate
            .anims
            .get_mut(warning)
            .unwrap()
            .world_coord_mut_for_test(),
        crate::sim::anim_class::AnimWorldCoord {
            x: -2000,
            y: -2000,
            z: 0,
        },
    );
    let dummy = effective_shared_cell_dummy(sim.resolved_terrain.as_ref(), &sim.shared_cell_dummy)
        .snapshot();
    assert_ne!(dummy.coord, (-7, -7));
    detected(&sim, americans);
    assert_eq!(
        effective_shared_cell_dummy(sim.resolved_terrain.as_ref(), &sim.shared_cell_dummy)
            .snapshot(),
        dummy
    );
    *sim.substrate
        .anims
        .get_mut(warning)
        .unwrap()
        .world_coord_mut_for_test() = on_map;
    assert_eq!(psi_warnings(&sim), vec![Some(missile)]);

    run_until(&mut sim, &rules, 600, |sim| {
        sim.projectiles.get(missile).is_none()
    });
    assert!(psi_warnings(&sim).is_empty());
    let falling = bullets_of(&sim, "NukePayload");
    assert_eq!(falling.len(), 1);
    let (warhead, bullet) = falling[0];
    assert_eq!(
        bullet.target(),
        ProjectileTarget::Cell {
            rx: TARGET.0,
            ry: TARGET.1
        }
    );
    assert_eq!(bullet.source_id(), silo);
    assert_eq!(bullet.firer_house(), Some(russians), "GiantNukeDown");
    assert_eq!(
        [
            bullet.launch_origin().x,
            bullet.launch_origin().y,
            bullet.launch_origin().z
        ],
        [40 * 256 + 128, 40 * 256 + 128, 20000]
    );

    let tank_health = sim.substrate.entities.get(tank).unwrap().health.current();
    sim.sound_events.clear_for_test();
    run_until(&mut sim, &rules, 3000, |sim| {
        sim.projectiles
            .get(warhead)
            .is_some_and(|bullet| bullet.awaiting_anim())
    });

    let impact_frame = sim.session.binary_frame() as i32 - 1;
    let ball = sim
        .projectiles
        .get(warhead)
        .unwrap()
        .awaited_anim()
        .expect("NUKEBALL stands");
    assert_eq!(
        sim.interner.resolve(sim.anim(ball).unwrap().type_id()),
        "NUKEBALL"
    );
    let lighting = sim.session.lighting();
    assert!(lighting.nuke_flash_fading_in());
    assert_eq!(lighting.nuke_flash_for_test(), (1, impact_frame, 30));
    assert_eq!(lighting.selected_profile(), ScenarioLightingProfile::Nuke);
    assert_eq!(lighting.target_ambient(), 200, "the nuke's ambient");
    assert!(sim.sound_events.iter().any(|event| matches!(
        event,
        SimSoundEvent::RadarEvent { radar }
            if radar.event_type == RadarEventType::ImpactSilent
                && (radar.rx, radar.ry) == TARGET
    )));
    assert_eq!(
        sim.substrate.entities.get(tank).unwrap().health.current(),
        tank_health,
        "not yet detonated"
    );

    let ball_live = |sim: &Simulation| {
        sim.anim(ball).is_some() && !sim.substrate.pending_delete.contains_object(&ball)
    };
    let mut flash_changes = Vec::new();
    let mut last = lighting.nuke_flash_for_test().0;
    let (mut ball_ended_after, mut detonated_after) = (None, None);
    for frames in 1..=600 {
        step(&mut sim, &rules);
        let status = sim.session.lighting().nuke_flash_for_test().0;
        if status != last {
            flash_changes.push((frames, status));
            last = status;
        }
        if ball_ended_after.is_none() && !ball_live(&sim) {
            ball_ended_after = Some(frames);
            assert!(sim.anim(ball).is_none(), "natural retirement completed");
            let bullet = sim
                .projectiles
                .get(warhead)
                .expect("the waiting warhead precedes NUKEBALL in Logic");
            assert!(
                bullet.awaiting_anim(),
                "only the next Bullet AI ends the wait"
            );
            assert_eq!(
                sim.substrate.entities.get(tank).unwrap().health.current(),
                tank_health,
                "Anim retirement does not detonate the waiting warhead"
            );

            assert_eq!(
                bullet.awaited_anim(),
                None,
                "NUKEBALL retirement synchronously clears the held reference"
            );
        }
        if detonated_after.is_none() && sim.projectiles.get(warhead).is_none() {
            detonated_after = Some(frames);
        }
        if detonated_after.is_some() && status == 0 {
            break;
        }
    }
    assert_eq!(flash_changes, vec![(31, 2), (47, 0)]);
    assert_eq!(
        sim.session.lighting().selected_profile(),
        ScenarioLightingProfile::Normal
    );
    assert_eq!((ball_ended_after, detonated_after), (Some(20), Some(21)));
    assert!(
        sim.substrate
            .entities
            .get(tank)
            .is_none_or(|entity| entity.death.is_dying() || entity.health.current() == 0),
        "the strike destroys the tank"
    );
    assert!(
        sim.radiation.site_at(TARGET).is_some(),
        "NukePayload's RadLevel"
    );
}

fn impact_waiting_nuke(sim: &mut Simulation, rules: &RuleSet) -> (u64, AnimId) {
    let at = ProjectileCoord::new(8 * 256 + 128, 8 * 256 + 128, 0);
    let id = sim.substrate.allocate_stable_id();
    let mut spawn = nuke_spawn(&mut sim.interner, "NUKE", at, rules.weapon("NukePayload"));

    spawn.target = ProjectileTarget::Cell { rx: 8, ry: 8 };
    spawn.initial_target_position = at;
    sim.admit_projectile(id, spawn);

    let admitted = sim.projectiles.get(id).unwrap().position();
    assert_eq!((admitted.x, admitted.y), (at.x, at.y));
    assert_eq!(sim.projectiles.get(id).unwrap().launch_origin(), at);
    let context = NukeImpactContext::new(&sim.interner, &|| true);
    let impact = sim
        .projectiles
        .get_mut(id)
        .unwrap()
        .nuke_impact(
            &context,
            sim.resolved_terrain.as_ref(),
            &SharedCellDummy::fresh(),
            admitted,
        )
        .unwrap();
    super::nuke::impact(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &mut sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.lighting_sources,
        &mut sim.projectiles,
        &mut sim.waves,
        &sim.houses,
        &sim.effect_anims,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.lightning_storm,
        &sim.psychic_dominator,
        &mut sim.alpha_shapes,
        rules,
        impact,
    );
    let bullet = sim.projectiles.get(id).unwrap();
    assert_eq!(bullet.target(), ProjectileTarget::Cell { rx: 8, ry: 8 });
    assert_eq!(
        bullet.proximity_reference(),
        at,
        "the continuation's strike input"
    );
    assert_eq!(
        bullet.position(),
        admitted,
        "the impact retains its admitted Location"
    );
    assert!(bullet.awaiting_anim());
    let ball = bullet
        .awaited_anim()
        .expect("the real impact constructed NUKEBALL");
    assert_eq!(
        sim.interner.resolve(sim.anim(ball).unwrap().type_id()),
        "NUKEBALL"
    );
    (id, ball)
}

#[test]
fn nuke_awaited_pointer_expiry_is_independent_and_idempotent() {
    for scalable_control in [false, true] {
        let Some(rules) = retail_rules_binding(&[("NUKEBALL", NUKE_BALL_FRAMES)]) else {
            return;
        };
        let (rules, mut sim, _) = world_with(rules, 64, &[]);
        let (id, ball) = impact_waiting_nuke(&mut sim, &rules);
        let before = serde_json::to_value(sim.projectiles.get(id).unwrap()).unwrap();
        let hash = sim.state_hash();
        let sounds = sim.sound_events.len();
        let rng = serde_json::to_value(&sim.scenario_rng).unwrap();
        assert_eq!(
            sim.projectiles.pointer_expired(
                id,
                ball + 1000,
                ProjectileTarget::None,
                scalable_control
            ),
            Some((false, false)),
            "an unrelated Anim changes nothing"
        );
        assert_eq!(
            serde_json::to_value(sim.projectiles.get(id).unwrap()).unwrap(),
            before
        );
        assert_eq!(
            sim.projectiles
                .pointer_expired(id, ball, ProjectileTarget::None, scalable_control),
            Some((true, false)),
            "an awaited-only clear must report a change under either control gate"
        );
        let mut expected = before;
        expected["awaited_anim"] = Value::Null;
        assert_eq!(
            serde_json::to_value(sim.projectiles.get(id).unwrap()).unwrap(),
            expected,
            "the callback changes no timer, velocity, payload, source, target or wait flag"
        );
        assert_eq!(
            sim.projectiles
                .pointer_expired(id, ball, ProjectileTarget::None, scalable_control),
            Some((false, false))
        );
        assert!(
            sim.anim(ball).is_some(),
            "callback alone does not retire the Anim"
        );
        assert_eq!(sim.sound_events.len(), sounds);
        assert_eq!(serde_json::to_value(&sim.scenario_rng).unwrap(), rng);
        assert_ne!(
            sim.state_hash(),
            hash,
            "the held pointer remains hash authority"
        );
    }
}

#[test]
fn nuke_awaited_anim_retirement_routes_release_before_next_bullet_visit() {
    for route in [
        "Destroy",
        "building scalar",
        "terrain scalar",
        "deferred finalizer",
    ] {
        let Some(rules) = retail_rules_binding(&[("NUKEBALL", NUKE_BALL_FRAMES)]) else {
            return;
        };
        let (rules, mut sim, _) = world_with(rules, 64, &[]);
        let tank = sim
            .spawn_object_at_height("MTNK", "Americans", 8, 8, 0, 0, &rules)
            .unwrap();
        let health = sim.substrate.entities.get(tank).unwrap().health.current();
        let (id, ball) = impact_waiting_nuke(&mut sim, &rules);

        sim.substrate
            .entities
            .get_mut(tank)
            .unwrap()
            .attack_target
            .set_for_test(Some(crate::sim::combat::TargetKind::Entity(ball)));
        let rng = serde_json::to_value(&sim.scenario_rng).unwrap();
        let before = sim.projectiles.get(id).unwrap().clone();
        sim.sound_events.clear_for_test();
        match route {
            "Destroy" => {
                destroy_anim(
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
                    ball,
                    &rules,
                );
                assert!(
                    sim.anim(ball).is_some(),
                    "both records exist at the callback"
                );
                assert!(sim.substrate.pending_delete.contains_object(&ball));
                let events = sim.sound_events.len();
                destroy_anim(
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
                    ball,
                    &rules,
                );
                assert_eq!(sim.sound_events.len(), events, "repeat Destroy is inert");
            }
            "building scalar" => scalar_delete_anim(
                &mut sim.substrate,
                &mut sim.terrain_objects,
                &mut sim.fog,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.waves,
                &mut sim.expiry_listeners,
                sim.smudge_grid.as_ref(),
                &mut sim.alpha_shapes,
                ball,
            ),
            "terrain scalar" => {
                sim.substrate
                    .anims
                    .get_mut(ball)
                    .unwrap()
                    .set_terrain_attached_for_test(true);
                assert_eq!(
                    scalar_delete_load_terrain_anims(
                        &mut sim.substrate,
                        &mut sim.terrain_objects,
                        &mut sim.fog,
                        &mut sim.sound_events,
                        &mut sim.projectiles,
                        &mut sim.waves,
                        &mut sim.expiry_listeners,
                        sim.smudge_grid.as_ref(),
                        &mut sim.alpha_shapes
                    ),
                    1
                );
            }
            "deferred finalizer" => {

                conceal_anim(
                    &mut sim.substrate,
                    &mut sim.terrain_objects,
                    &mut sim.projectiles,
                    &mut sim.waves,
                    sim.smudge_grid.as_ref(),
                    ball,
                );
                sim.substrate.pending_delete.queue_object(ball);
                sim.process_pending_delete();
            }
            _ => unreachable!(),
        }
        let bullet = sim
            .projectiles
            .get(id)
            .expect("expiry alone never detonates");
        assert!(bullet.awaiting_anim(), "{route}");
        assert_eq!(bullet.awaited_anim(), None, "{route}");
        assert_eq!(bullet.position(), before.position());
        assert_eq!(bullet.arm_timer(), before.arm_timer());
        assert_eq!(
            sim.substrate
                .entities
                .get(tank)
                .unwrap()
                .attack_target
                .target(),
            Some(crate::sim::combat::TargetKind::Entity(ball)),
            "{route}: no generic Object broadcast"
        );
        assert_eq!(
            sim.substrate.entities.get(tank).unwrap().health.current(),
            health
        );
        assert_eq!(serde_json::to_value(&sim.scenario_rng).unwrap(), rng);
        assert!(
            !sim.sound_events
                .iter()
                .any(|event| matches!(event, SimSoundEvent::RadarEvent { .. }))
        );
        sim.clear_lifecycle_test_events_for_test();
        step(&mut sim, &rules);
        assert!(
            sim.projectiles.get(id).is_none(),
            "{route}: actual next Logic visit retires"
        );
        assert!(
            sim.substrate
                .entities
                .get(tank)
                .is_none_or(|tank| tank.health.current() == 0),
            "{route}: target health {:?}; radiation at the retained strike cell8,8={}",
            sim.substrate
                .entities
                .get(tank)
                .map(|tank| tank.health.current()),
            sim.radiation.site_at((8, 8)).is_some()
        );
        assert!(
            sim.radiation.site_at((8, 8)).is_some(),
            "{route}: actual strike receiver"
        );
        assert_eq!(sim.lifecycle_test_events_for_test().iter().filter(|event| matches!(event,
            crate::sim::world::LifecycleTestEvent::PendingDeleteQueued { stable_id } if *stable_id == id
        )).count(), 1, "{route}: one Bullet retirement");
        step(&mut sim, &rules);
        assert!(sim.projectiles.get(id).is_none());
        assert!(
            !sim.substrate
                .anims
                .iter()
                .any(|(_, anim)| sim.interner.resolve(anim.type_id()) == "NUKEBALL")
        );
        assert!(
            !sim.sound_events
                .iter()
                .any(|event| matches!(event, SimSoundEvent::RadarEvent { .. })),
            "the continuation does not repeat the impact creator"
        );
    }
}

#[test]
fn nuke_awaited_anim_expiry_after_waiter_retirement_is_safe() {
    let Some(rules) = retail_rules_binding(&[("NUKEBALL", NUKE_BALL_FRAMES)]) else {
        return;
    };
    let (rules, mut sim, _) = world_with(rules, 64, &[]);
    let (id, ball) = impact_waiting_nuke(&mut sim, &rules);

    sim.spawn_named_anim(
        &rules,
        "NUKEBALL",
        crate::sim::anim_class::AnimWorldCoord {
            x: 20 * 256,
            y: 20 * 256,
            z: 0,
        },
        1,
        0x600,
        0,
    );
    let unrelated = sim
        .anims()
        .find(|(other, anim)| **other != ball && sim.interner.resolve(anim.type_id()) == "NUKEBALL")
        .map(|(&id, _)| id)
        .unwrap();
    sim.notify_anim_pointer_expired(unrelated);
    assert_eq!(sim.projectiles.get(id).unwrap().awaited_anim(), Some(ball));
    scalar_delete_anim(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.fog,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        sim.smudge_grid.as_ref(),
        &mut sim.alpha_shapes,
        unrelated,
    );
    assert!(sim.retire_non_entity_object(id, crate::sim::world::UninitContext::new(&rules)));
    sim.process_pending_delete();
    assert!(sim.projectiles.get(id).is_none());
    assert!(sim.anim(ball).is_some());
    destroy_anim(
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
        ball,
        &rules,
    );
    sim.process_pending_delete();
    assert!(sim.anim(ball).is_none());
    assert!(sim.projectiles.is_empty());
}

#[test]
fn nuke_shared_anim_waiters_keep_live_cursor_compaction() {
    for spacer in [false, true] {
        let Some(rules) = retail_rules_binding(&[("NUKEBALL", NUKE_BALL_FRAMES)]) else {
            return;
        };
        let (rules, mut sim, _) = world_with(rules, 64, &[]);
        let (early, ball) = impact_waiting_nuke(&mut sim, &rules);
        let (late, unused_ball) = impact_waiting_nuke(&mut sim, &rules);
        sim.projectiles.await_anim(late, Some(ball));
        scalar_delete_anim(
            &mut sim.substrate,
            &mut sim.terrain_objects,
            &mut sim.fog,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.expiry_listeners,
            sim.smudge_grid.as_ref(),
            &mut sim.alpha_shapes,
            unused_ball,
        );
        let middle = if spacer {
            Some(
                sim.spawn_object_at_height("COW", "Americans", 30, 30, 0, 0, &rules)
                    .unwrap(),
            )
        } else {
            None
        };
        let mut order = vec![early, ball];
        order.extend(middle);
        order.push(late);
        set_logic_order_for_test(
            &mut sim.substrate,
            &mut sim.terrain_objects,
            &mut sim.projectiles,
            &mut sim.waves,
            sim.smudge_grid.as_ref(),
            order,
        );

        run_until(&mut sim, &rules, 100, |sim| sim.anim(ball).is_none());
        let first = sim
            .projectiles
            .get(early)
            .expect("earlier waiter already visited");
        assert!(first.awaiting_anim());
        assert_eq!(first.awaited_anim(), None);
        if spacer {
            assert!(
                sim.projectiles.get(late).is_none(),
                "spacer is skipped; later waiter strikes this pass"
            );
        } else {
            let skipped = sim
                .projectiles
                .get(late)
                .expect("adjacent waiter shifted behind live cursor");
            assert!(skipped.awaiting_anim());
            assert_eq!(
                skipped.awaited_anim(),
                None,
                "callback preceded the skipped visit"
            );
        }

        run_until(&mut sim, &rules, 3, |sim| sim.projectiles.is_empty());
        assert!(
            !sim.anims()
                .any(|(_, anim)| sim.interner.resolve(anim.type_id()) == "NUKEBALL")
        );
    }
}

#[test]
fn nuke_awaited_anim_reference_restore_validates_without_wait_flag() {
    let Some(rules) = retail_rules_binding(&[("NUKEBALL", NUKE_BALL_FRAMES)]) else {
        return;
    };
    let (rules, mut sim, _) = world_with(rules, 64, &[]);

    let id = sim.substrate.allocate_stable_id();
    let at = ProjectileCoord::new(8 * 256 + 128, 8 * 256 + 128, 0);
    let spawn = nuke_spawn(&mut sim.interner, "NUKE", at, rules.weapon("NukePayload"));
    sim.admit_projectile(id, spawn);
    assert!(!sim.projectiles.get(id).unwrap().awaiting_anim());
    sim.projectiles.await_anim(id, Some(9999));
    let before = save_codec::serialize(&sim.projectiles).unwrap();
    assert_eq!(
        sim.restore_after_snapshot_load(),
        Err(
            crate::sim::snapshot::SnapshotRestoreError::UnresolvedObjectReference {
                source_registry: "ProjectileStore",
                source_id: id,
                field: "awaited_anim",
                target_registry: "AnimStore",
                target_id: 9999,
            }
        )
    );
    assert_eq!(
        save_codec::serialize(&sim.projectiles).unwrap(),
        before,
        "invalid restore leaves Bullet state atomic"
    );
    let (_, ball) = impact_waiting_nuke(&mut sim, &rules);
    sim.projectiles.await_anim(id, Some(ball));
    sim.restore_after_snapshot_load().unwrap();
    assert!(!sim.projectiles.get(id).unwrap().awaiting_anim());
    assert_eq!(sim.projectiles.get(id).unwrap().awaited_anim(), Some(ball));
    destroy_anim(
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
        ball,
        &rules,
    );
    assert_eq!(
        sim.projectiles.get(id).unwrap().awaited_anim(),
        None,
        "a restored non-waiting holder is indexed independently of the wait flag"
    );
}

#[test]
fn nuke_pending_anim_snapshot_retains_the_notified_null_waiter() {
    let Some(rules) = retail_rules_binding(&[("NUKEBALL", NUKE_BALL_FRAMES)]) else {
        return;
    };
    let mut sim = Simulation::with_seed(17);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let (id, ball) = impact_waiting_nuke(&mut sim, &rules);
    destroy_anim(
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
        ball,
        &rules,
    );
    assert!(sim.anim(ball).is_some());
    assert!(sim.substrate.pending_delete.contains_object(&ball));
    let bytes =
        crate::sim::snapshot::GameSnapshot::save_validated(&sim, 1, 2, "pending nuke anim", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    restored.restore_after_snapshot_load().unwrap();
    crate::sim::arena_fixture::flat_ground(&mut restored, &rules);
    assert!(restored.anim(ball).is_some());
    assert!(restored.substrate.pending_delete.contains_object(&ball));
    let bullet = restored.projectiles.get(id).unwrap();
    assert!(bullet.awaiting_anim());
    assert_eq!(bullet.awaited_anim(), None);
    step(&mut restored, &rules);
    assert!(restored.projectiles.get(id).is_none());
    assert!(restored.anim(ball).is_none());
    assert!(restored.radiation.site_at((8, 8)).is_some());
}

#[test]
fn nuke_natural_retirement_boundary_snapshot_continues_once() {
    let Some(rules) = retail_rules_binding(&[("NUKEBALL", NUKE_BALL_FRAMES)]) else {
        return;
    };
    let mut sim = Simulation::with_seed(17);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let (id, ball) = impact_waiting_nuke(&mut sim, &rules);
    run_until(&mut sim, &rules, 100, |sim| sim.anim(ball).is_none());
    let bullet = sim.projectiles.get(id).unwrap();
    assert!(bullet.awaiting_anim());
    assert_eq!(bullet.awaited_anim(), None);
    let bytes =
        crate::sim::snapshot::GameSnapshot::save_validated(&sim, 1, 2, "nuke retirement", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    restored.restore_after_snapshot_load().unwrap();
    crate::sim::arena_fixture::flat_ground(&mut restored, &rules);

    *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    let frame = sim.session.binary_frame() as i32;
    sim.projectiles.restart_arm_timers_after_load(frame);
    assert_eq!(restored.state_hash(), sim.state_hash());
    for _ in 0..3 {
        step(&mut sim, &rules);
        step(&mut restored, &rules);
        assert_eq!(restored.state_hash(), sim.state_hash());
        assert!(
            sim.projectiles.get(id).is_none(),
            "the first resumed visit strikes once"
        );
    }
    assert!(sim.radiation.site_at((8, 8)).is_some());
}

#[test]
fn retail_nuke_wait_and_flash_survive_save_and_load() {
    let Some(rules) = retail_rules_binding(&[("NUKEBALL", NUKE_BALL_FRAMES)]) else {
        return;
    };
    let mut sim = Simulation::with_seed(17);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let at = ProjectileCoord::new(8 * 256 + 128, 8 * 256 + 128, 0);
    let id = sim.substrate.allocate_stable_id();
    let spawn = nuke_spawn(&mut sim.interner, "NUKE", at, rules.weapon("NukePayload"));
    sim.admit_projectile(id, spawn);

    let context = NukeImpactContext::new(&sim.interner, &|| true);
    let impact = sim
        .projectiles
        .get_mut(id)
        .unwrap()
        .nuke_impact(&context, None, &SharedCellDummy::fresh(), at)
        .unwrap();
    super::nuke::impact(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &mut sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.lighting_sources,
        &mut sim.projectiles,
        &mut sim.waves,
        &sim.houses,
        &sim.effect_anims,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.lightning_storm,
        &sim.psychic_dominator,
        &mut sim.alpha_shapes,
        &rules,
        impact,
    );
    for _ in 0..5 {
        step(&mut sim, &rules);
    }
    assert!(sim.projectiles.get(id).unwrap().awaiting_anim());
    assert!(sim.session.lighting().nuke_flash_fading_in());

    let bytes = crate::sim::snapshot::GameSnapshot::save_validated(&sim, 1, 2, "nuke wait", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    restored.restore_after_snapshot_load().unwrap();

    crate::sim::arena_fixture::flat_ground(&mut restored, &rules);

    *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    let frame = sim.session.binary_frame() as i32;
    sim.projectiles.restart_arm_timers_after_load(frame);
    let wait = |sim: &Simulation| {
        let bullet = sim.projectiles.get(id).unwrap();
        (
            bullet.awaiting_anim(),
            bullet.awaited_anim(),
            bullet.position(),
        )
    };
    assert_eq!(wait(&restored), wait(&sim));
    assert_eq!(restored.session.lighting(), sim.session.lighting());
    assert_eq!(restored.state_hash(), sim.state_hash());
    for frame in 1..=60 {
        step(&mut sim, &rules);
        step(&mut restored, &rules);
        assert_eq!(restored.state_hash(), sim.state_hash(), "frame {frame}");
    }
    assert!(sim.projectiles.get(id).is_none(), "detonated");
    assert_eq!(sim.session.lighting().nuke_flash_for_test().0, 0);
}

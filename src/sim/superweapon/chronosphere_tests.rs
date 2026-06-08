use super::SuperWeaponInstance;
use crate::map::resolved_terrain::test_grid;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::SuperWeaponKind;
use crate::sim::combat::destruction_effects::unit_sinks_on_death;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::superweapon::cell_receiver_tests::test_terrain_cell;
use crate::sim::superweapon::chronosphere::super_placement_anims;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::{SimSoundEvent, Simulation};

pub const SOURCE: (u16, u16) = (21, 21);
const TARGET: (u16, u16) = (40, 40);

fn retail_rules() -> Option<RuleSet> {
    retail_rules_binding(&[
        ("CHRONOAR", 20),
        ("CHRONOTG", 20),
        ("CHRONOFD", 20),
        ("WARPOUT", 20),
        ("CHRONOSK", 20),
    ])
}

pub(crate) fn retail_rules_binding(anims: &[(&str, i32)]) -> Option<RuleSet> {
    let mut rules = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()?;
    for &(name, frames) in anims {
        rules.bind_anim_frame_count_for_test(name, frames);
    }
    Some(rules)
}

pub fn retail_world() -> Option<(RuleSet, Simulation, InternedId)> {
    Some(world_with(retail_rules()?, 64, &[]))
}

pub(crate) fn world_with(
    rules: RuleSet,
    size: u16,
    levels: &[((u16, u16), u8)],
) -> (RuleSet, Simulation, InternedId) {
    world_with_cells(rules, size, ("flat", levels.to_vec()), |x, y| {
        crate::map::resolved_terrain::ResolvedTerrainCell {
            level: levels
                .iter()
                .find(|(at, _)| *at == (x, y))
                .map_or(0, |&(_, level)| level),
            ..test_terrain_cell(x, y)
        }
    })
}

fn world_with_cells(
    rules: RuleSet,
    size: u16,
    terrain_key: (&'static str, Vec<((u16, u16), u8)>),
    cell: impl FnMut(u16, u16) -> crate::map::resolved_terrain::ResolvedTerrainCell,
) -> (RuleSet, Simulation, InternedId) {
    let mut sim = Simulation::with_seed(17);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let americans = sim.interner.intern("Americans");
    let russians = sim.interner.intern("Russians");
    for (id, side, human) in [(americans, 0, true), (russians, 1, false)] {
        sim.houses
            .register(HouseState::new(id, side, None, human, 0, 10));

        for name in &rules.super_weapon_order {
            let type_id = sim.interner.intern(name);
            sim.super_weapons
                .map_mut_for_test()
                .entry(id)
                .or_default()
                .insert(type_id, super::SuperWeaponInstance::new(type_id, id, 0));
        }
    }
    sim.session.game_options_mut_for_test().super_weapons = true;
    sim.session.set_map_width_for_test(size);
    sim.session.set_map_height_for_test(size);
    sim.install_resolved_terrain_for_new_map(test_grid(size, size, cell));
    crate::sim::arena_fixture::supply_native_map_keyed(
        &mut sim,
        ("chronosphere world", size, terrain_key),
    );
    (rules, sim, americans)
}

fn retail_water_world() -> Option<(RuleSet, Simulation, InternedId)> {
    use crate::rules::terrain_rules::{LandType, SpeedCostProfile};
    let float = SpeedCostProfile {
        float: Some(crate::util::native_x87::NativeF32Bits::ONE),
        winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
        ..SpeedCostProfile::default()
    };
    let water = LandType::Water.as_index();
    Some(world_with_cells(
        retail_rules()?,
        64,
        ("water", Vec::new()),
        |x, y| crate::map::resolved_terrain::ResolvedTerrainCell {
            land_type: water,
            base_land_type: water,
            speed_costs: float,
            base_speed_costs: float,
            zone_type: 4,
            ground_walk_blocked: true,
            base_ground_walk_blocked: true,
            base_build_blocked: true,
            ..crate::map::resolved_terrain::test_flat_cell(x, y)
        },
    ))
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, at: (u16, u16)) -> u64 {
    sim.spawn_object_at_height(kind, owner, at.0, at.1, 0, 0, rules)
        .unwrap_or_else(|| panic!("{kind} stands at {at:?}"))
}

pub fn step(sim: &mut Simulation, rules: &RuleSet) {
    let commands = sim.take_due_commands();
    sim.advance_tick(&commands, Some(rules), None, None, 33);
}

pub fn charge_chronosphere(sim: &mut Simulation, owner: InternedId) -> InternedId {
    charge_super(sim, owner, "ChronoSphereSpecial")
}

pub(crate) fn place(
    sim: &mut Simulation,
    rules: &RuleSet,
    kind: &str,
    (x, y): (u16, u16),
    level: u8,
    bridge: bool,
    latch: bool,
) -> u64 {
    let deck = if bridge { 4 } else { 0 };
    let id = sim
        .construct_object_limbo_at_height(
            kind,
            "Americans",
            x,
            y,
            0,
            level + deck,
            rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap_or_else(|| panic!("{kind} constructs at {x},{y}"));
    let frame = sim.session.binary_frame();
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    entity.position.put_location(DriveCoord {
        x: i32::from(x) * 256 + 128,
        y: i32::from(y) * 256 + 128,
        z: i32::from(level + deck) * 104,
    });
    entity.position.set_z_for_test(level + deck);
    entity.set_on_bridge(bridge);
    if latch {
        let owner = entity.owner();
        entity
            .seldom
            .drop_credit
            .set_warped_by_house_for_test(Some(owner));
        entity
            .locomotor
            .as_mut()
            .and_then(|locomotor| locomotor.teleport_runtime_mut())
            .expect("a latched Foot on its Teleport")
            .arm_chrono(crate::sim::movement::teleport_movement::ChronoWarp::new(
                DriveCoord { x: 0, y: 0, z: 0 },
                frame,
            ));
    }
    assert!(matches!(
        sim.reveal_entity_with_rules(id, rules),
        crate::sim::world::RevealOutcome::Revealed { .. }
    ));
    assert_eq!(
        sim.substrate.entities.get(id).unwrap().chrono_warp_latch(),
        latch
    );
    id
}

pub(crate) fn charge_super(sim: &mut Simulation, owner: InternedId, name: &str) -> InternedId {

    sim.houses.get_or_register_for_test(owner, || {
        crate::sim::house_state::HouseState::new(owner, 0, None, true, 0, 10)
    });
    sim.houses
        .get_mut(&owner)
        .expect("supplied launcher's House")
        .take_tech_recheck();
    let sw_type = sim.interner.intern(name);
    let mut instance = SuperWeaponInstance::new(sw_type, owner, 0);
    instance.is_active = true;
    instance.charge_start_tick = (sim.session.binary_frame()) as i32;
    instance.charge_duration = 6300;
    instance.charge_start_tick -= 6300;
    instance.is_ready = true;
    sim.super_weapons
        .map_mut_for_test()
        .entry(owner)
        .or_default()
        .insert(sw_type, instance);
    sw_type
}

pub fn click(sim: &mut Simulation, rules: &RuleSet, owner: InternedId, name: &str, at: (u16, u16)) {
    let sw_type_id = sim.interner.intern(name);
    sim.queue_command(CommandEnvelope::new(
        owner,
        sim.session.tick() + 1,
        Command::LaunchSuperWeapon {
            sw_type_id,
            target_rx: at.0,
            target_ry: at.1,
        },
    ));
    step(sim, rules);
}

fn cell(sim: &Simulation, id: u64) -> (u16, u16) {
    let entity = sim.substrate.entities.get(id).expect("alive");
    (entity.position.rx(), entity.position.ry())
}

fn locomotors(sim: &Simulation, id: u64) -> (LocomotorKind, Option<LocomotorKind>) {
    let locomotor = sim
        .substrate
        .entities
        .get(id)
        .and_then(|entity| entity.locomotor.as_ref())
        .expect("a locomotor");
    (
        locomotor.active_kind(),
        locomotor
            .piggyback()
            .as_ref()
            .map(|stash| stash.active_kind()),
    )
}

fn dead(sim: &Simulation, id: u64) -> bool {
    sim.substrate
        .entities
        .get(id)
        .is_none_or(|entity| entity.health.current() == 0 || entity.death.is_dying())
}

#[test]
fn retail_chrono_rules() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let sphere = rules.super_weapon("ChronoSphereSpecial").unwrap();
    assert_eq!(
        (sphere.kind, sphere.pre_click, sphere.post_click),
        (SuperWeaponKind::ChronoSphere, true, false)
    );
    let warp = rules.super_weapon("ChronoWarpSpecial").unwrap();

    let pre_dependent = if rules.ares() { -1 } else { 3 };
    assert_eq!(
        (
            warp.kind,
            warp.pre_click,
            warp.post_click,
            warp.pre_dependent
        ),
        (SuperWeaponKind::ChronoWarp, false, true, pre_dependent)
    );
    assert_eq!(rules.super_weapon_order[3], "ChronoSphereSpecial");
    assert_eq!(
        rules.super_weapon_order[super::CHRONO_WARP_SELECTION_INDEX],
        "ChronoWarpSpecial"
    );
    let general = &rules.general;
    assert_eq!(general.chrono_delay, 60);
    assert_eq!(
        (
            general.chrono_placement_anim.as_str(),
            general.chrono_blast_anim.as_str(),
            general.chrono_blast_dest_anim.as_str(),
            general.warp_out.name.as_str()
        ),
        ("CHRONOAR", "CHRONOFD", "CHRONOTG", "WARPOUT")
    );
    assert_eq!(rules.bridge_warheads.c4_name, "Super");

    assert!(rules.object("E1").unwrap().organic);
    let cleg = rules.object("CLEG").unwrap();
    assert!(cleg.organic && cleg.teleporter);
    assert!(!rules.object("MTNK").unwrap().organic);
}

#[test]
fn retail_chrono_warp_moves_the_source_block() {
    let Some((rules, mut sim, americans)) = retail_world() else {
        return;
    };
    let tank = spawn(&mut sim, &rules, "MTNK", "Americans", (20, 20));
    let gi = spawn(&mut sim, &rules, "E1", "Americans", (21, 20));
    let legionnaire = spawn(&mut sim, &rules, "CLEG", "Americans", (20, 21));
    let sphere = charge_chronosphere(&mut sim, americans);

    click(&mut sim, &rules, americans, "ChronoSphereSpecial", SOURCE);
    let instance = &sim.super_weapons[&americans][&sphere];
    assert_eq!(instance.chrono_cell(), SOURCE);
    let placement: Vec<_> = super_placement_anims(&sim.substrate.anims, &sim.super_weapons);
    assert_eq!(placement.len(), 1);
    let anim = sim.substrate.anims.get(placement[0].1).unwrap();
    assert_eq!(sim.interner.resolve(anim.type_id()), "CHRONOAR");

    let lift = if rules.ares() { 5 } else { 10 };
    assert_eq!(
        anim.world_coord().z,
        super::deck_coords(sim.resolved_terrain.as_ref(), SOURCE)[2] + lift
    );
    step(&mut sim, &rules);
    assert!(sim.super_weapons[&americans][&sphere].is_ready);

    click(&mut sim, &rules, americans, "ChronoWarpSpecial", TARGET);
    assert!(dead(&sim, gi), "an Organic non-Teleporter takes C4");
    for id in [tank, legionnaire] {
        let entity = sim.substrate.entities.get(id).unwrap();
        assert!(entity.chrono_warp_latch(), "{id} latched");
    }
    assert_eq!(
        locomotors(&sim, tank),
        (LocomotorKind::Teleport, Some(LocomotorKind::Drive))
    );
    assert_eq!(
        locomotors(&sim, legionnaire),
        (LocomotorKind::Teleport, Some(LocomotorKind::Teleport))
    );
    let radar: Vec<_> = sim
        .sound_events
        .iter()
        .filter_map(|event| match event {
            SimSoundEvent::RadarEvent { radar } => Some((radar.rx, radar.ry)),
            _ => None,
        })
        .collect();
    assert_eq!(radar, vec![SOURCE, TARGET]);

    let instance = &sim.super_weapons[&americans][&sphere];
    assert!(!instance.is_ready);
    assert_eq!(instance.charge_duration, 6300);
    assert!(super_placement_anims(&sim.substrate.anims, &sim.super_weapons).is_empty());

    let mut landed = false;
    let mut ended = false;
    for frame in 1..=70 {
        step(&mut sim, &rules);
        let entity = sim.substrate.entities.get(tank).unwrap();
        if !landed && cell(&sim, tank) == (39, 39) {
            landed = true;
            assert_eq!(cell(&sim, legionnaire), (39, 40));
            assert!(entity.is_warping_in());
        }
        if !landed {
            assert_eq!(cell(&sim, tank), (20, 20), "frame {frame}");
            assert_eq!(entity.ai_frozen(), frame >= 1, "frame {frame}");
        }
        if landed && !ended && entity.chrono_warp().is_none() {
            ended = true;
            assert_eq!(locomotors(&sim, tank), (LocomotorKind::Drive, None));
            assert_eq!(
                locomotors(&sim, legionnaire),
                (LocomotorKind::Teleport, None)
            );
        }
    }
    assert!(landed && ended);
    let entity = sim.substrate.entities.get(tank).unwrap();
    assert!(!entity.is_warping_in() && !entity.is_warped_out());
    assert!(entity.navigation.nav_com().is_none());
    assert!(!dead(&sim, tank) && !dead(&sim, legionnaire));
}

#[test]
fn retail_skirmish_chrono_warp_sinks_a_landed_harrier_to_terminal_cleanup() {
    use crate::rules::terrain_rules::{LandType, SpeedCostProfile};
    use crate::sim::movement::{air_movement, ground_pose::position_world_coord};
    use crate::sim::scenario_session::ScenarioGameMode;
    use crate::sim::world::{FrameEffects, TickLane};

    fn frame(sim: &mut Simulation, rules: &RuleSet) {
        let due = sim.take_due_commands();
        sim.advance_app_frame(
            &due,
            rules,
            67,
            TickLane::Ordinary,
            &mut FrameEffects::default(),
        )
        .expect("ordinary skirmish frame");
    }

    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let mut rules = retail.rules;

    for name in ["CHRONOAR", "CHRONOTG", "CHRONOFD", "WARPOUT", "WAKE1"] {
        rules.bind_anim_frame_count_for_test(name, 20);
    }
    let (rules, mut sim, owner) =
        world_with_cells(rules, 64, ("aircraft sink", Vec::new()), |x, y| {
            let mut cell = test_terrain_cell(x, y);
            if (35..=45).contains(&x) && (35..=45).contains(&y) {
                cell.land_type = LandType::Water.as_index();
                cell.base_land_type = cell.land_type;
                cell.speed_costs = SpeedCostProfile {
                    float: Some(crate::util::native_x87::NativeF32Bits::ONE),
                    winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
                    ..Default::default()
                };
                cell.base_speed_costs = cell.speed_costs;
                cell.zone_type = 4;
                cell.ground_walk_blocked = true;
                cell.base_ground_walk_blocked = true;
                cell.base_build_blocked = true;
            }
            cell
        });
    sim.session.set_game_mode(ScenarioGameMode::Skirmish);
    sim.session.set_current_house_for_test(Some(owner));
    sim.set_input_delay_ticks(0);
    *sim.fog = crate::sim::vision::FogState::new(64, 64);
    sim.fog.reveal_all_for_owner(owner);
    spawn(&mut sim, &rules, "GACNST", "Americans", (5, 5));
    spawn(&mut sim, &rules, "NACNST", "Russians", (10, 30));
    for at in [(5, 10), (8, 10), (11, 10)] {
        spawn(&mut sim, &rules, "GAPOWR", "Americans", at);
    }
    spawn(&mut sim, &rules, "GACSPH", "Americans", (15, 10));
    for _ in 0..8 {
        frame(&mut sim, &rules);
    }
    let sphere = sim.interner.intern("ChronoSphereSpecial");
    let instance = &sim.super_weapons[&owner][&sphere];
    assert!(instance.is_active() && !instance.is_suspended());

    let deadline = instance
        .charge_start_tick()
        .wrapping_add(instance.charge_duration())
        .wrapping_add(1);
    sim.session.set_binary_frame_for_test(deadline as u32);
    frame(&mut sim, &rules);
    assert!(sim.super_weapons[&owner][&sphere].is_ready());
    let aircraft = spawn(&mut sim, &rules, "ORCA", "Americans", SOURCE);
    let actor = sim.substrate.entities.get(aircraft).unwrap();
    assert_eq!(
        air_movement::current_fly_height(actor, sim.resolved_terrain.as_ref()),
        0
    );
    assert_eq!(locomotors(&sim, aircraft), (LocomotorKind::Fly, None));
    let losses_before = sim.houses[&owner].stats().units_lost();
    for (name, target) in [
        ("ChronoSphereSpecial", SOURCE),
        ("ChronoWarpSpecial", TARGET),
    ] {
        let sw_type_id = sim.interner.intern(name);
        sim.queue_command(CommandEnvelope::new(
            owner,
            sim.session.tick() + 1,
            Command::LaunchSuperWeapon {
                sw_type_id,
                target_rx: target.0,
                target_ry: target.1,
            },
        ));
        frame(&mut sim, &rules);
    }
    assert!(
        sim.substrate
            .entities
            .get(aircraft)
            .unwrap()
            .chrono_warp_latch()
    );
    let mut observed_sink = false;
    let mut observed_wake = false;
    let mut removed = false;
    for _ in 0..240 {
        let previous = sim.substrate.entities.get(aircraft).map(|actor| {
            (
                actor.sinking.is_active(),
                position_world_coord(&actor.position).z,
            )
        });
        frame(&mut sim, &rules);
        observed_wake |= sim
            .substrate
            .anims
            .iter()
            .any(|(_, anim)| sim.interner.resolve(anim.type_id()) == "WAKE1");
        let Some(actor) = sim.substrate.entities.get(aircraft) else {
            removed = true;
            break;
        };
        if actor.sinking.is_active() {
            if !observed_sink {

                assert_eq!(sim.houses[&owner].stats().units_lost(), losses_before + 1);
            }
            observed_sink = true;
            assert_eq!(cell(&sim, aircraft), TARGET);
            if let Some((true, z)) = previous {
                assert_eq!(position_world_coord(&actor.position).z, z.wrapping_sub(5));
            }
        }
    }
    assert!(
        observed_sink && observed_wake && removed,
        "sink={observed_sink} wake={observed_wake} removed={removed}"
    );
    assert!(!sim.logic_order().contains(&aircraft));
    assert_eq!(sim.houses[&owner].stats().units_lost(), losses_before + 2);
    assert!(
        !sim.substrate
            .occupancy
            .contains_entity(TARGET.0, TARGET.1, aircraft)
    );
}

#[test]
fn retail_chrono_warped_harrier_takes_off_at_its_next_order() {
    use crate::sim::movement::air_movement::current_fly_height;
    let Some((rules, mut sim, americans)) = retail_world() else {
        return;
    };
    let harrier = spawn(&mut sim, &rules, "ORCA", "Americans", SOURCE);
    let height = |sim: &Simulation| {
        let entity = sim.substrate.entities.get(harrier).expect("alive");
        current_fly_height(entity, sim.resolved_terrain.as_ref())
    };
    assert_eq!(height(&sim), 0);
    charge_chronosphere(&mut sim, americans);
    click(&mut sim, &rules, americans, "ChronoSphereSpecial", SOURCE);
    step(&mut sim, &rules);
    click(&mut sim, &rules, americans, "ChronoWarpSpecial", TARGET);
    assert_eq!(
        locomotors(&sim, harrier),
        (LocomotorKind::Teleport, Some(LocomotorKind::Fly))
    );
    for _ in 0..70 {
        step(&mut sim, &rules);
    }
    let entity = sim.substrate.entities.get(harrier).expect("alive");
    assert!(entity.chrono_warp().is_none());
    assert_eq!(locomotors(&sim, harrier), (LocomotorKind::Fly, None));
    assert_eq!((cell(&sim, harrier), height(&sim)), (TARGET, 0));

    let command = Command::Move {
        entity_id: harrier,
        target_rx: TARGET.0 + 8,
        target_ry: TARGET.1,
    };
    assert!(
        (sim.apply_command_with_overlays(
            crate::sim::command::CommandSender::Player(None),
            "Americans",
            &command,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default()
        ))
        .is_ok()
    );
    let mut flew = false;
    for _ in 0..30 {
        step(&mut sim, &rules);
        flew |= height(&sim) > 0;
    }
    assert!(flew, "the warped Harrier takes off");
}

fn chain(sim: &Simulation, id: u64) -> Vec<LocomotorKind> {
    let mut kinds = Vec::new();
    let mut at = sim
        .substrate
        .entities
        .get(id)
        .and_then(|entity| entity.locomotor.as_ref());
    while let Some(locomotor) = at {
        kinds.push(locomotor.active_kind());
        at = locomotor.piggyback().as_deref();
    }
    kinds
}

#[test]
fn retail_chrono_warp_carries_a_driving_chrono_miner() {
    use LocomotorKind::{Drive, Teleport};
    let Some((rules, mut sim, americans)) = retail_world() else {
        return;
    };
    let miner = spawn(&mut sim, &rules, "CMIN", "Americans", (20, 20));
    let order = |sim: &mut Simulation, (rx, ry): (u16, u16)| {
        let command = Command::Move {
            entity_id: miner,
            target_rx: rx,
            target_ry: ry,
        };
        assert!(
            (sim.apply_command_with_overlays(
                crate::sim::command::CommandSender::Player(None),
                "Americans",
                &command,
                &rules,
                None,
                &mut crate::sim::world::FrameEffects::default()
            ))
            .is_ok()
        );
    };
    order(&mut sim, (30, 20));
    step(&mut sim, &rules);
    assert_eq!(chain(&sim, miner), [Drive, Teleport]);
    charge_chronosphere(&mut sim, americans);
    click(&mut sim, &rules, americans, "ChronoSphereSpecial", SOURCE);
    step(&mut sim, &rules);
    let from = cell(&sim, miner);
    click(&mut sim, &rules, americans, "ChronoWarpSpecial", TARGET);
    assert_eq!(chain(&sim, miner), [Teleport, Drive, Teleport]);

    let landing = (TARGET.0 + from.0 - SOURCE.0, TARGET.1 + from.1 - SOURCE.1);
    let mut chains = vec![(chain(&sim, miner), from)];
    let warping = |sim: &Simulation| {
        let entity = sim.substrate.entities.get(miner).unwrap();
        entity.chrono_warp().is_some()
    };
    for _ in 0..80 {
        step(&mut sim, &rules);
        let now = (chain(&sim, miner), cell(&sim, miner));
        let done = !warping(&sim) && now.0 == [Teleport];
        if chains.last() != Some(&now) {
            chains.push(now);
        }
        if done {
            break;
        }
    }
    assert_eq!(
        chains,
        [
            (vec![Teleport, Drive, Teleport], from),
            (vec![Teleport, Drive, Teleport], landing),
            (vec![Drive, Teleport], landing),
            (vec![Teleport], landing),
        ]
    );
    let entity = sim.substrate.entities.get(miner).unwrap();
    assert!(!warping(&sim) && entity.navigation.nav_com().is_none());

    let next = (landing.0 + 4, landing.1);
    order(&mut sim, next);
    let mut drove = false;
    for _ in 0..200 {
        step(&mut sim, &rules);
        drove |= chain(&sim, miner)[0] == Drive && cell(&sim, miner) != landing;
    }
    assert!(drove);
    assert_eq!(
        (chain(&sim, miner), cell(&sim, miner)),
        (vec![Teleport], next)
    );
}

#[test]
fn retail_chrono_warp_forces_a_sailing_ships_track_to_its_landing() {
    use LocomotorKind::{Ship, Teleport};
    let Some((rules, mut sim, americans)) = retail_water_world() else {
        return;
    };
    let ship = spawn(&mut sim, &rules, "DEST", "Americans", (20, 20));
    let command = Command::Move {
        entity_id: ship,
        target_rx: 30,
        target_ry: 20,
    };
    assert!(
        (sim.apply_command_with_overlays(
            crate::sim::command::CommandSender::Player(None),
            "Americans",
            &command,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default()
        ))
        .is_ok()
    );
    charge_chronosphere(&mut sim, americans);
    click(&mut sim, &rules, americans, "ChronoSphereSpecial", SOURCE);
    step(&mut sim, &rules);
    let track = |sim: &Simulation| {
        let locomotor = sim.substrate.entities.get(ship)?.locomotor.as_ref()?;
        let ship = locomotor.selected_ship_runtime()?.retained()?;
        Some((
            ship.track().turn_index(),
            ship.head_to(),
            ship.destination(),
        ))
    };

    for _ in 0..30 {
        if track(&sim).is_some_and(|(turn, _, _)| turn != -1) {
            break;
        }
        step(&mut sim, &rules);
    }
    let (turn, old_head, _) = track(&sim).expect("a sailing destroyer's Ship");
    assert!(
        turn != -1 && old_head.is_some(),
        "on a track when the warp arms"
    );
    let from = cell(&sim, ship);
    click(&mut sim, &rules, americans, "ChronoWarpSpecial", TARGET);
    assert_eq!(chain(&sim, ship), [Teleport, Ship]);

    let landing = (TARGET.0 + from.0 - SOURCE.0, TARGET.1 + from.1 - SOURCE.1);
    let [x, y, z] = super::deck_coords(sim.resolved_terrain.as_ref(), landing);
    let at_landing = Some(DriveCoord { x, y, z });
    let mut ended = false;
    for frame in 0..200 {
        step(&mut sim, &rules);
        let warping = sim
            .substrate
            .entities
            .get(ship)
            .unwrap()
            .chrono_warp()
            .is_some();
        if !ended && !warping {
            ended = true;
            assert_eq!(chain(&sim, ship), [Ship]);
            assert_eq!(track(&sim), Some((-1, at_landing, at_landing)));
            continue;
        }
        if ended {
            assert_eq!(track(&sim), Some((-1, at_landing, None)), "frame {frame}");
            let entity = sim.substrate.entities.get(ship).unwrap();
            assert!(
                crate::sim::movement::motion_query::is_moving(&entity) != Some(true),
                "frame {frame}"
            );
            assert_eq!(cell(&sim, ship), landing, "frame {frame}");
        }
    }
    assert!(ended);
}

#[test]
fn retail_warping_ship_dies_on_an_iron_curtained_landing_without_sinking() {
    let Some((rules, mut sim, americans)) = retail_water_world() else {
        return;
    };
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    sim.session.game_options_mut_for_test().short_game = false;
    let ship = spawn(&mut sim, &rules, "DEST", "Americans", SOURCE);
    let blocker = spawn(&mut sim, &rules, "DEST", "Americans", TARGET);
    spawn(&mut sim, &rules, "SUB", "Russians", (6, 6));
    let initial_health = sim.substrate.entities.get(ship).unwrap().health.current();
    let blocker_health = sim
        .substrate
        .entities
        .get(blocker)
        .unwrap()
        .health
        .current();
    assert!(
        unit_sinks_on_death(
            &sim.substrate.entities,
            &sim.interner,
            sim.resolved_terrain.as_ref(),
            &rules,
            ship
        ),
        "an ordinary destroyer on water sinks"
    );

    charge_super(&mut sim, americans, "IronCurtainSpecial");
    click(&mut sim, &rules, americans, "IronCurtainSpecial", TARGET);
    assert!(super::invulnerability::is_invulnerable(
        sim.substrate
            .entities
            .get(blocker)
            .unwrap()
            .invulnerability
            .as_ref(),
        sim.session.binary_frame(),
    ));
    charge_chronosphere(&mut sim, americans);
    click(&mut sim, &rules, americans, "ChronoSphereSpecial", SOURCE);
    click(&mut sim, &rules, americans, "ChronoWarpSpecial", TARGET);
    let actor = sim.substrate.entities.get(ship).unwrap();
    assert!(
        actor.chrono_warp_latch(),
        "the real destination event armed the warp"
    );
    assert!(
        actor.teleport_state().is_none(),
        "ChronoWarp has its own state owner"
    );

    let mut reached_fatal_collision = false;
    for _ in 0..100 {
        let commands = sim.take_due_commands();
        let output = sim.advance_tick(&commands, Some(&rules), None, None, 33);
        assert!(output.frame_committed, "the skirmish frame advances");
        if sim
            .substrate
            .entities
            .get(ship)
            .is_none_or(|actor| actor.health.current() < initial_health)
        {
            reached_fatal_collision = true;
            assert!(
                sim.substrate
                    .entities
                    .get(ship)
                    .is_none_or(|actor| !actor.sinking.is_active()),
                "the collision must not enter the ordinary ship-sinking arm"
            );
            assert!(
                sim.substrate
                    .entities
                    .get(ship)
                    .is_none_or(|actor| !actor.lifecycle.object_alive()),
                "the warp's fatal receiver uninitializes the ship immediately"
            );
            break;
        }
    }
    assert!(
        reached_fatal_collision,
        "the Chronosphere reached the occupied landing"
    );
    let protected = sim
        .substrate
        .entities
        .get(blocker)
        .expect("the blocker survives");
    assert_eq!(protected.health.current(), blocker_health);
    assert!(super::invulnerability::is_invulnerable(
        protected.invulnerability.as_ref(),
        sim.session.binary_frame(),
    ));
}

#[test]
fn retail_chrono_warp_runs_an_idle_chrono_miner_on_a_tanks_frames() {
    use LocomotorKind::Teleport;
    let Some((rules, mut sim, americans)) = retail_world() else {
        return;
    };
    let miner = spawn(&mut sim, &rules, "CMIN", "Americans", SOURCE);
    let beside = (SOURCE.0 + 1, SOURCE.1);
    let tank = spawn(&mut sim, &rules, "MTNK", "Americans", beside);
    charge_chronosphere(&mut sim, americans);
    click(&mut sim, &rules, americans, "ChronoSphereSpecial", SOURCE);
    click(&mut sim, &rules, americans, "ChronoWarpSpecial", TARGET);
    let state = |sim: &Simulation, id| {
        let entity = sim.substrate.entities.get(id).unwrap();
        entity.chrono_warp().map(|warp| warp.state())
    };
    let mut ended = false;
    for frame in 1..=80 {
        step(&mut sim, &rules);
        let tank_state = state(&sim, tank);
        assert_eq!(state(&sim, miner), tank_state, "frame {frame}");
        let entity = sim.substrate.entities.get(miner).unwrap();
        assert!(entity.navigation.nav_com().is_none(), "frame {frame}");
        let expected = if tank_state.is_some() {
            vec![Teleport, Teleport]
        } else {
            vec![Teleport]
        };
        assert_eq!(chain(&sim, miner), expected, "frame {frame}");
        ended |= tank_state.is_none();
    }
    assert!(ended);
}

#[test]
fn retail_destination_while_warping_in_is_refused_by_the_drive() {
    use LocomotorKind::{Drive, Teleport};
    let Some((rules, mut sim, americans)) = retail_world() else {
        return;
    };
    let miner = spawn(&mut sim, &rules, "CMIN", "Americans", SOURCE);
    charge_chronosphere(&mut sim, americans);
    click(&mut sim, &rules, americans, "ChronoSphereSpecial", SOURCE);
    click(&mut sim, &rules, americans, "ChronoWarpSpecial", TARGET);
    let warping_in = |sim: &Simulation| {
        let entity = sim.substrate.entities.get(miner).unwrap();
        entity.is_warping_in() && !entity.chrono_warp_latch()
    };
    for _ in 0..80 {
        if warping_in(&sim) {
            break;
        }
        step(&mut sim, &rules);
    }
    assert!(warping_in(&sim));
    let next = NavTargetRef::cell(TARGET.0 + 4, TARGET.1);
    sim.set_unit_destination(
        miner,
        next,
        &rules,
        true,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(chain(&sim, miner), [Drive, Teleport, Teleport]);
    assert!(warping_in(&sim));
    let entity = sim.substrate.entities.get(miner).unwrap();
    assert_eq!(entity.navigation.nav_com(), Some(next));
    assert_eq!(
        crate::sim::movement::motion_query::is_moving(entity),
        Some(false)
    );

    let mut chains = vec![chain(&sim, miner)];
    for _ in 0..80 {
        step(&mut sim, &rules);
        assert_eq!(cell(&sim, miner), TARGET);
        let now = chain(&sim, miner);
        if chains.last() != Some(&now) {
            chains.push(now);
        }
    }
    assert_eq!(
        chains,
        [
            vec![Drive, Teleport, Teleport],
            vec![Teleport, Teleport],
            vec![Teleport],
        ]
    );
    let entity = sim.substrate.entities.get(miner).unwrap();
    assert!(entity.chrono_warp().is_none() && !entity.is_warping_in());
    assert!(
        entity.navigation.nav_com().is_none()
            && crate::sim::movement::motion_query::is_moving(&entity) != Some(true)
    );
}

#[test]
fn retail_chrono_warp_telefrags_the_unit_at_the_destination() {
    let Some((rules, mut sim, americans)) = retail_world() else {
        return;
    };
    let tank = spawn(&mut sim, &rules, "MTNK", "Americans", SOURCE);
    let victim = spawn(&mut sim, &rules, "HTNK", "Russians", TARGET);
    charge_chronosphere(&mut sim, americans);
    click(&mut sim, &rules, americans, "ChronoSphereSpecial", SOURCE);
    click(&mut sim, &rules, americans, "ChronoWarpSpecial", TARGET);
    for _ in 0..61 {
        step(&mut sim, &rules);
    }
    assert!(!dead(&sim, victim));
    step(&mut sim, &rules);
    assert!(dead(&sim, victim), "killed on the landing frame");
    assert_eq!(cell(&sim, tank), TARGET);
}

#[test]
fn retail_chrono_warp_onto_the_iron_curtain_kills_the_warper() {
    let Some((rules, mut sim, americans)) = retail_world() else {
        return;
    };
    let tank = spawn(&mut sim, &rules, "MTNK", "Americans", SOURCE);
    let curtained = spawn(&mut sim, &rules, "HTNK", "Russians", TARGET);
    let frame = sim.session.binary_frame();
    crate::sim::superweapon::invulnerability::apply_invulnerability(
        sim.substrate.entities.get_mut(curtained).unwrap(),
        frame,
        10_000,
        crate::sim::superweapon::invulnerability::InvulnKind::IronCurtain,
    );
    charge_chronosphere(&mut sim, americans);
    click(&mut sim, &rules, americans, "ChronoSphereSpecial", SOURCE);
    click(&mut sim, &rules, americans, "ChronoWarpSpecial", TARGET);
    for _ in 0..62 {
        step(&mut sim, &rules);
    }
    assert!(dead(&sim, tank));
    assert!(!dead(&sim, curtained));
}

#[test]
fn ares_iron_curtained_warper_survives_its_own_landing() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let Some((rules, mut sim, americans)) = retail_world() else {
        return;
    };
    let tank = spawn(&mut sim, &rules, "MTNK", "Americans", SOURCE);
    charge_chronosphere(&mut sim, americans);
    click(&mut sim, &rules, americans, "ChronoSphereSpecial", SOURCE);
    click(&mut sim, &rules, americans, "ChronoWarpSpecial", TARGET);
    let frame = sim.session.binary_frame();
    crate::sim::superweapon::invulnerability::apply_invulnerability(
        sim.substrate.entities.get_mut(tank).unwrap(),
        frame,
        10_000,
        crate::sim::superweapon::invulnerability::InvulnKind::IronCurtain,
    );
    for _ in 0..62 {
        step(&mut sim, &rules);
    }
    assert!(!dead(&sim, tank));
    assert_eq!(cell(&sim, tank), TARGET);
}

#[test]
fn ares_chrono_warp_sinks_an_offline_robot_tank_on_water() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    use crate::rules::terrain_rules::{LandType, SpeedCostProfile};
    let Some(rules) = retail_rules() else {
        return;
    };

    let (rules, mut sim, americans) =
        world_with_cells(rules, 64, ("robot sink", Vec::new()), |x, y| {
            let mut cell = test_terrain_cell(x, y);
            if (35..=45).contains(&x) && (35..=45).contains(&y) {
                cell.land_type = LandType::Water.as_index();
                cell.base_land_type = cell.land_type;
                cell.speed_costs = SpeedCostProfile {
                    float: Some(crate::util::native_x87::NativeF32Bits::ONE),
                    winged: Some(crate::util::native_x87::NativeF32Bits::ONE),

                    hover: Some(crate::util::native_x87::NativeF32Bits::ONE),
                    amphibious: Some(crate::util::native_x87::NativeF32Bits::ONE),
                    ..Default::default()
                };
                cell.base_speed_costs = cell.speed_costs;
                cell.zone_type = 4;
                cell.ground_walk_blocked = true;
                cell.base_ground_walk_blocked = true;
                cell.base_build_blocked = true;
            }
            cell
        });
    let robot = spawn(&mut sim, &rules, "ROBO", "Americans", SOURCE);
    sim.substrate
        .entities
        .get_mut(robot)
        .unwrap()
        .deactivated
        .set_for_test(true);
    charge_chronosphere(&mut sim, americans);
    click(&mut sim, &rules, americans, "ChronoSphereSpecial", SOURCE);
    click(&mut sim, &rules, americans, "ChronoWarpSpecial", TARGET);
    let mut sank = false;
    for _ in 0..80 {
        step(&mut sim, &rules);
        if sim
            .substrate
            .entities
            .get(robot)
            .is_none_or(|actor| actor.sinking.is_active())
        {
            sank = true;
            break;
        }
    }
    assert!(sank, "the offline Robot Tank sinks on its water landing");
}

#[test]
fn retail_blocked_chrono_warp_lands_beside_the_building() {
    let Some((rules, mut sim, americans)) = retail_world() else {
        return;
    };
    let tank = spawn(&mut sim, &rules, "MTNK", "Americans", SOURCE);
    spawn(&mut sim, &rules, "GAPOWR", "Russians", TARGET);
    charge_chronosphere(&mut sim, americans);
    click(&mut sim, &rules, americans, "ChronoSphereSpecial", SOURCE);
    click(&mut sim, &rules, americans, "ChronoWarpSpecial", TARGET);
    while sim
        .substrate
        .entities
        .get(tank)
        .is_some_and(|entity| entity.chrono_warp().is_some())
    {
        step(&mut sim, &rules);
    }
    let entity = sim.substrate.entities.get(tank).unwrap();
    assert_eq!(entity.chrono_warp_delay(), 60);
    let at = cell(&sim, tank);
    let footprint = TARGET.0..TARGET.0 + 2;
    assert!(!(footprint.contains(&at.0) && (TARGET.1..TARGET.1 + 2).contains(&at.1)));
    assert!(
        at.0.abs_diff(TARGET.0) <= 2 && at.1.abs_diff(TARGET.1) <= 2,
        "{at:?}"
    );
    assert!(!dead(&sim, tank));
}

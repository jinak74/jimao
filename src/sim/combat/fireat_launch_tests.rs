use crate::rules::ruleset::RuleSet;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::projectile::ProjectileCoord;
use crate::sim::world::Simulation;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::path_grid_snapshot;

#[test]
fn retail_shipyard_target_offset_reaches_effect_coordinate() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = fixture.rules;
    for (name, offset) in [
        ("GAYARD", [300, 200, 0]),
        ("NAYARD", [256, 256, 0]),
        ("YAYARD", [300, 200, 0]),
        ("GAPOWR", [0, 0, 0]),
    ] {
        let mut sim = Simulation::new();
        let id = sim
            .spawn_object(name, "Russians", 10, 20, 0, &rules)
            .unwrap();
        let target = sim.substrate.entities.get(id).unwrap();
        let centre = crate::sim::movement::ground_pose::object_get_coords(target, None);
        assert_eq!(
            super::fire_coord::effect_target_coordinate(
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                sim.resolved_terrain.as_ref(),
                &sim.shared_cell_dummy,
                &rules,
                super::TargetKind::Entity(id)
                    .projectile_target(&sim.terrain_objects, sim.resolved_terrain.as_ref())
            ),
            Some(ProjectileCoord::new(
                centre.x + offset[0],
                centre.y + offset[1],
                centre.z + offset[2]
            )),
            "{name} target point"
        );
    }
}

fn attack_aim_row<'a>(
    corpus: &'a serde_json::Value,
    group: &str,
    name: &str,
) -> &'a serde_json::Value {
    corpus[group]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == name)
        .unwrap_or_else(|| panic!("missing native {group} case {name}"))
}

fn attack_aim_coord(row: &serde_json::Value) -> ProjectileCoord {
    ProjectileCoord::new(
        row[0].as_i64().unwrap() as i32,
        row[1].as_i64().unwrap() as i32,
        row[2].as_i64().unwrap() as i32,
    )
}

fn attack_aim_duel(corpus: &serde_json::Value) -> Option<(Duel, u64, u64)> {
    let mut duel = Duel::new()?;
    let initial = attack_aim_row(corpus, "aim_cases", "stationary_target_aim");
    let source = attack_aim_coord(&initial["input"]["source_xyz"]);
    let target = attack_aim_coord(&initial["input"]["target_xyz"]);
    duel.sim.session.set_map_width_for_test(128);
    duel.sim.session.set_map_height_for_test(128);
    duel.sim
        .install_resolved_terrain_for_new_map(crate::map::resolved_terrain::test_grid(
            128,
            128,
            |rx, ry| {
                let mut cell = crate::map::resolved_terrain::test_clear_cell(rx, ry);
                cell.level = 4;
                cell.speed_costs = crate::map::resolved_terrain::TEST_OPEN_SPEED_COSTS;
                cell.base_speed_costs = cell.speed_costs;
                cell
            },
        ));
    assert!(duel.sim.rebuild_dynamic_navigation(&duel.rules));
    duel.grid = path_grid_snapshot(&duel.sim.path_grid)
        .map(|grid| (*grid).clone())
        .expect("native aim fixture navigation grid");
    let source_id = duel.spawn(
        "MTNK",
        "Americans",
        (source.x / 256) as u16,
        (source.y / 256) as u16,
        128,
    );
    let target_id = duel.spawn(
        "MTNK",
        "Russians",
        (target.x / 256) as u16,
        (target.y / 256) as u16,
        0,
    );
    duel.sim.resolve_type_handles(&duel.rules);
    assert_eq!(duel.location(source_id), source);
    assert_eq!(duel.location(target_id), target);
    duel.sim
        .assign_target_represented(
            source_id,
            Some(super::TargetKind::Entity(target_id)),
            &duel.rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("original Unit Assign_Target receiver");
    Some((duel, source_id, target_id))
}

fn begin_native_aim_motion(duel: &mut Duel, target_id: u64) {

    assert!(duel.sim.set_unit_destination(
        target_id,
        crate::sim::components::NavTargetRef::Cell { rx: 87, ry: 53 },
        &duel.rules,
        true,
        &mut crate::sim::world::FrameEffects::default(),
    ));
    let target = duel.sim.substrate.entities.get_mut(target_id).unwrap();
    target
        .foot_speed
        .set_speed_fraction(crate::util::fixed_math::SIM_ONE);
    assert_eq!(
        crate::sim::movement::motion_query::is_moving(target),
        Some(true)
    );
}

fn assert_read_only_native_aim(duel: &Duel, source_id: u64, row: &serde_json::Value) {
    let hash = duel.sim.state_hash();
    let main_rng = duel.sim.main_rng.logical_state();
    let scenario_rng = duel.sim.scenario_rng.logical_state();
    let tarcom = duel
        .sim
        .substrate
        .entities
        .get(source_id)
        .unwrap()
        .attack_target
        .target();
    let actual = super::aim_coord::led_target_coordinate(
        &duel.sim.substrate.entities,
        &duel.sim.substrate.voxel_anims,
        &duel.sim.interner,
        &duel.sim.terrain_objects,
        &duel.sim.houses,
        duel.sim.resolved_terrain.as_ref(),
        duel.sim.session.binary_frame(),
        &duel.rules,
        source_id,
        tarcom,
    );
    assert_eq!(actual, attack_aim_coord(&row["aim"]), "{}", row["name"]);
    assert_eq!(duel.sim.state_hash(), hash, "{}: query state", row["name"]);
    assert_eq!(
        duel.sim.main_rng.logical_state(),
        main_rng,
        "{}: Main RNG",
        row["name"]
    );
    assert_eq!(
        duel.sim.scenario_rng.logical_state(),
        scenario_rng,
        "{}: Scenario RNG",
        row["name"]
    );
}

#[test]
fn grand_cannon_recoil_state_cannot_change_simulation_hash_or_rng() {
    let Some(mut duel) = Duel::new() else {
        return;
    };
    let cannon = duel.spawn("GTGCAN", "Americans", 20, 20, 64);
    let hash = duel.sim.state_hash();
    let rng = duel.sim.scenario_rng.logical_state();
    let entity = duel.sim.substrate.entities.get_mut(cannon).unwrap();
    entity.fire_voxel_recoil(true);
    entity.update_voxel_recoil();
    assert!(entity.voxel_recoil().1);
    assert_eq!(duel.sim.state_hash(), hash);
    assert_eq!(duel.sim.scenario_rng.logical_state(), rng);
}

struct Duel {
    sim: Simulation,
    rules: RuleSet,
    grid: crate::sim::pathfinding::PathGrid,

    before: std::collections::BTreeSet<u64>,
}

impl Duel {
    fn new() -> Option<Self> {
        let rules = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()?;
        let mut sim = Simulation::new();
        for (name, side, human) in [("Americans", 0, true), ("Russians", 1, true)] {
            let id = sim.interner.intern(name);
            sim.houses
                .register(crate::sim::house_state::HouseState::new(
                    id, side, None, human, 0, 10,
                ));
        }
        let grid = crate::sim::arena_fixture::flat_arena(&mut sim, &rules);

        intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        Some(Self {
            sim,
            rules,
            grid,
            before: std::collections::BTreeSet::new(),
        })
    }

    fn spawn(&mut self, kind: &str, owner: &str, rx: u16, ry: u16, facing: u8) -> u64 {
        let id = self
            .sim
            .spawn_object(kind, owner, rx, ry, facing, &self.rules)
            .unwrap_or_else(|| panic!("spawn {kind}"));
        assert!(
            self.sim
                .object_type(self.sim.entities().get(id).unwrap().type_ref(), &self.rules)
                .is_some(),
            "spawned {kind} must have a bound production type identity"
        );
        id
    }

    fn order(&mut self, owner: &str, command: Command) {
        let owner = self.sim.interner.intern(owner);
        self.sim.queue_command(CommandEnvelope::new(
            owner,
            self.sim.session.tick() + 1,
            command,
        ));
    }

    fn tick(&mut self) {
        self.sim.fire_events.clear_for_test();
        self.before = self.sim.projectiles.iter().map(|(&id, _)| id).collect();
        let commands = self.sim.take_due_commands();
        self.sim
            .advance_tick(&commands, Some(&self.rules), Some(&self.grid), None, 67);
    }

    fn location(&self, id: u64) -> ProjectileCoord {
        let entity = self.sim.substrate.entities.get(id).unwrap();
        ProjectileCoord::new(
            i32::from(entity.position.rx()) * 256 + entity.position.sub_x().to_num::<i32>(),
            i32::from(entity.position.ry()) * 256 + entity.position.sub_y().to_num::<i32>(),
            crate::sim::movement::ground_pose::object_world_z_leptons(
                entity,
                self.sim.resolved_terrain.as_ref(),
            ),
        )
    }

    fn actor_state(&self, id: u64) -> String {
        let Some(actor) = self.sim.substrate.entities.get(id) else {
            return format!("{id}: retired");
        };
        format!(
            "{id}: location={:?}, health={}, mission={:?}, target={:?}, nav={:?}, moving={:?}, fraction={:?}, last_fire={}",
            self.location(id),
            actor.health.current(),
            actor.mission,
            actor.attack_target,
            actor.navigation.nav_com(),
            crate::sim::movement::motion_query::is_moving(actor),
            actor.foot_speed.applied_fraction(),
            actor.last_fire_frame.frame(),
        )
    }

    fn launched_by(&self, firer: u64) -> Option<&crate::sim::projectile::Projectile> {
        self.sim
            .projectiles
            .iter()
            .map(|(_, projectile)| projectile)
            .find(|projectile| {
                projectile.source_id() == firer && !self.before.contains(&projectile.id())
            })
    }
}

#[test]
fn a_moving_rhino_is_led() {
    let Some(mut duel) = Duel::new() else {
        return;
    };
    let grizzly = duel.spawn("MTNK", "Americans", 16, 16, 64);
    let rhino = duel.spawn("HTNK", "Russians", 20, 10, 128);
    duel.order(
        "Russians",
        Command::Move {
            entity_id: rhino,
            target_rx: 20,
            target_ry: 28,
        },
    );
    duel.order(
        "Americans",
        Command::Attack {
            attacker_id: grizzly,
            target_id: rhino,
        },
    );
    let mut moving_frames = 0;
    for _ in 0..240 {
        let moving = duel
            .sim
            .substrate
            .entities
            .get(rhino)
            .is_some_and(|entity| {
                crate::sim::movement::motion_query::is_moving(entity) == Some(true)
            });
        moving_frames += u32::from(moving);
        duel.tick();
        let Some(shell) = duel.launched_by(grizzly) else {
            continue;
        };
        if !moving {
            continue;
        }
        let target = duel.location(rhino);
        let [vx, vy, _] = shell
            .velocity()
            .native()
            .map(|bits| f64::from_bits(bits.bits()));

        let crossing = shell.launch_origin().y as f64
            + vy / vx * (target.x - shell.launch_origin().x) as f64
            - target.y as f64;

        assert!(
            crossing > 100.0,
            "the shell aims {crossing:.1} leptons south of the Rhino"
        );
        return;
    }
    panic!(
        "no shell was launched at the moving Rhino ({moving_frames} moving frames); {}; {}",
        duel.actor_state(grizzly),
        duel.actor_state(rhino),
    );
}

#[test]
fn a_chaos_drone_gasses_its_own_cell() {
    let Some(mut duel) = Duel::new() else {
        return;
    };
    let drone = duel.spawn("CAOS", "Russians", 16, 16, 64);
    let target = duel.spawn("E1", "Americans", 18, 16, 192);
    let near_drone = duel.spawn("E1", "Americans", 14, 16, 64);
    let past_target = duel.spawn("E1", "Americans", 20, 16, 192);
    duel.order(
        "Russians",
        Command::Attack {
            attacker_id: drone,
            target_id: target,
        },
    );
    let berserk = |duel: &Duel, id: u64| {
        duel.sim
            .substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.berserk.is_active())
    };
    for _ in 0..120 {
        duel.tick();
        let Some(shot) = duel
            .sim
            .fire_events
            .iter()
            .find(|event| event.attacker_id == drone)
        else {
            continue;
        };
        assert_eq!(
            shot.target,
            super::TargetKind::Cell(16, 16),
            "the gas is fired at the drone's own cell"
        );
        let actor = duel.sim.substrate.entities.get(drone).unwrap();
        assert_eq!(
            actor.attack_target.target(),
            Some(super::TargetKind::Entity(target)),
            "TarCom keeps the GI"
        );
        for _ in 0..4 {
            if berserk(&duel, near_drone) {
                break;
            }
            duel.tick();
        }
        assert!(
            berserk(&duel, near_drone),
            "the GI beside the drone is gassed"
        );
        assert!(
            !berserk(&duel, past_target),
            "the GI beyond the target, out of the drone's spread, is not"
        );
        return;
    }
    panic!(
        "the drone never fired; {}; {}",
        duel.actor_state(drone),
        duel.actor_state(target)
    );
}

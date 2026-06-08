use super::electric_bolt::{self, ElectricBoltBirth};
use super::{TargetKind, WeaponSlot};
use crate::rules::ini_parser::IniFile;
use crate::rules::retail_ini_fixture::{RetailBattleRules, retail_battle_rules_for_map};
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::present_effect_anims;
use crate::sim::building_art::clear_building_anim_slot;
use crate::sim::building_art::set_building_anim_slot;
use crate::sim::house_state::HouseState;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::native_identity::native_identity_cursor;
use crate::sim::native_identity::next_native_runtime_id;
use crate::sim::particles::spawn::spawn_effect_particle_system;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::rng::SimRng;
use crate::sim::timer::CdTimer;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::path_grid_snapshot;
use crate::sim::world::rng_views;
use crate::sim::world::{DelayedFire, LifecycleOutput, PendingBuildingFire, Simulation, TickLane};
use serde_json::{Value, json};

fn int(value: &Value) -> i32 {
    value.as_i64().unwrap() as i32
}

fn xyz(value: &Value) -> [i32; 3] {
    std::array::from_fn(|axis| int(&value[axis]))
}

fn coord(value: &Value) -> ProjectileCoord {
    let [x, y, z] = xyz(value);
    ProjectileCoord::new(x, y, z)
}

fn restore_rng(sim: &mut Simulation, expected: &Value) {
    *sim.main_rng = SimRng::from_native_state_hex_for_test(expected["main"].as_str().unwrap());
    *sim.scenario_rng =
        SimRng::from_native_state_hex_for_test(expected["scenario"].as_str().unwrap());
    *sim.mapgen_rng = SimRng::from_native_state_hex_for_test(expected["mapgen"].as_str().unwrap());
}

fn assert_rng(sim: &Simulation, expected: &Value, name: &str) {
    assert_eq!(
        sim.main_rng.native_state_hex(),
        expected["main"].as_str().unwrap(),
        "{name} full Main state"
    );
    assert_eq!(
        sim.scenario_rng.native_state_hex(),
        expected["scenario"].as_str().unwrap(),
        "{name} full Scenario state"
    );
    assert_eq!(
        sim.mapgen_rng.native_state_hex(),
        expected["mapgen"].as_str().unwrap(),
        "{name} full MapGen state"
    );
}

fn controlled_rules(retail: &RetailBattleRules, input: &Value) -> RuleSet {
    let mut ini = (*retail.processed_rules).clone();
    let mut art = (*retail.fixed_art).clone();
    let mut controls = format!(
        "[CoilBolt]\nIsLaser={}\nIsElectricBolt={}\nIsAlternateColor={}\n\
         [TESLA]\nTurretCount={}\n",
        input["is_laser"].as_bool().unwrap(),
        input["is_electric_bolt"].as_bool().unwrap(),
        input["alternate"].as_bool().unwrap(),
        int(&input["selector_turret_count"]),
    );
    if input["secondary_weapon_present"] == true {
        controls.push_str(&format!(
            "WeaponCount=2\nWeapon1=CoilBolt\nWeapon2=OPCoilBolt\n\
             [OPCoilBolt]\nIsAlternateColor={}\n",
            input["secondary_alternate"].as_bool().unwrap()
        ));
        let [f1, l1, h1] = xyz(&input["primary_flh"]);
        let [f2, l2, h2] = xyz(&input["secondary_flh"]);
        art.merge(&IniFile::from_str(&format!(
            "[NATSLA]\nWeapon1FLH={f1},{l1},{h1}\nWeapon2FLH={f2},{l2},{h2}\n"
        )));
    } else {
        controls.push_str("Secondary=none\n");
    }
    ini.merge(&IniFile::from_str(&controls));
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.install_art_data(crate::rules::retail_ini_fixture::art_registry(&art));
    rules
}

fn scene(rules: &RuleSet, input: &Value) -> (Simulation, u64, u64) {
    let mut sim = Simulation::new();
    for (index, name) in ["Russians", "Americans"].into_iter().enumerate() {
        let owner = sim.intern(name);
        sim.houses
            .register(HouseState::new(owner, index as u8, None, true, 0, 10));
    }
    sim.install_resolved_terrain_for_new_map(crate::map::resolved_terrain::test_flat_ground_grid(
        64,
    ));
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    let mut place = |kind, owner, at: &Value| {
        let [x, y, z] = xyz(at);
        let id = sim
            .spawn_object(kind, owner, (x / 256) as u16, (y / 256) as u16, 0, rules)
            .unwrap();
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity.position.put_world_xy([x, y]);
        entity.position.set_exact_z_leptons_for_test(Some(z));
        id
    };
    let source = place("TESLA", "Russians", &input["location"]);
    let target = place("GAPOWR", "Americans", &input["target_building"]["location"]);
    sim.resolve_type_handles(rules);
    sim.session
        .set_binary_frame_for_test(int(&input["birth_frame"]) as u32);
    sim.power_states.map_mut_for_test().clear();
    if input["retained_target"].as_bool().unwrap() {
        assert!(super::install_entity_attack_target_for_test(
            &mut sim.substrate.entities,
            source,
            target,
        ));
    }
    sim.substrate
        .entities
        .get_mut(source)
        .unwrap()
        .set_gunner_selection_for_test(int(&input["current_weapon_number"]), 0);
    sim.lifecycle_outputs.clear_for_test();
    (sim, source, target)
}

fn retail_with_bound_animation_assets() -> Option<(
    RetailBattleRules,
    crate::assets::asset_manager::AssetManager,
)> {
    let mut retail = retail_battle_rules_for_map("XMP03T4.MAP")?;
    let (_, assets) = crate::rules::retail_ini_fixture::retail_assets()?;
    let mut roots = crate::rules::effect_asset_catalog::anim_class_roots(&retail.rules);
    roots.extend(retail.rules.art().building_anim_roots());
    roots.extend(
        retail
            .rules
            .general
            .damage_fire_types
            .iter()
            .map(|anim| anim.name.clone()),
    );
    retail
        .rules
        .bind_anim_class_assets(&roots, &assets, "TEM", "TEMPERATE");
    Some((retail, assets))
}

#[test]
fn a_tesla_tank_bolt_names_its_firer_and_follows_its_flh() {
    let Some(retail) = retail_battle_rules_for_map("Hills.mmx") else {
        return;
    };
    let rules = retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x6FD570);
    let tank = sim
        .spawn_object("TTNK", "Russians", 10, 10, 0, &rules)
        .expect("TTNK spawns");
    let target = sim
        .spawn_object("MTNK", "Americans", 13, 10, 0, &rules)
        .expect("MTNK spawns");
    electric_bolt::fired(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        &mut sim.main_rng,
        &mut sim.native_unique_ids,
        &sim.house_alliances,
        &mut sim.lifecycle_outputs,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &sim.effect_anims,
        sim.resolved_terrain.as_ref(),
        &sim.shared_cell_dummy,
        sim.overlay_grid.as_ref(),
        sim.smudge_grid.as_ref(),
        &mut sim.alpha_shapes,
        sim.session.binary_frame(),
        &rules,
        tank,
        TargetKind::Entity(target),
        rules.weapon("TankBolt").unwrap(),
    );
    let birth = sim
        .lifecycle_outputs
        .iter()
        .find_map(|output| match output {
            LifecycleOutput::ElectricBoltCreated(birth) => Some(*birth),
            _ => None,
        })
        .expect("TankBolt builds a bolt");
    let owner = birth.owner.expect("the Unit owns its bolt");
    assert_eq!(
        owner,
        electric_bolt::ElectricBoltOwner {
            unit: tank,
            weapon_index: 0
        }
    );
    assert_eq!(
        electric_bolt::owner_source(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            &rules,
            owner
        ),
        Some(birth.from)
    );

    let entity = sim.substrate.entities.get_mut(tank).unwrap();
    entity.position.set_rx_for_test(11);
    let moved = electric_bolt::owner_source(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        &rules,
        owner,
    )
    .expect("tank present");
    assert_eq!(moved.x, birth.from.x + 256, "the source follows the tank");

    sim.uninit_with_rules(tank, &rules);
    sim.substrate.entities.remove(tank);
    assert_eq!(
        electric_bolt::owner_source(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            &rules,
            owner
        ),
        None
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn a_match_presents_the_retail_bolt_sparks_but_not_a_spark_with_a_warhead() {
    let Some(retail) = retail_battle_rules_for_map("Hills.mmx") else {
        return;
    };
    let Some(warhead) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
        "Hills.mmx",
        &IniFile::from_str("[Spark]\nWarhead=Super\n"),
    ) else {
        return;
    };
    let only = |name: &str| {
        let rules = &retail.rules;
        rules.particle_system_presentation_only(rules.ps_type_id_by_name(name).unwrap())
    };
    assert!(only("SmallGreySSys"));
    assert!(!only("GasCloudSys"));

    let fire = |rules: &RuleSet, present: bool| {
        let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0x6FD570);
        if present {
            present_effect_anims(&mut sim.effect_anims);
        }
        let tank = sim
            .spawn_object("TTNK", "Russians", 10, 10, 0, rules)
            .unwrap();
        let target = sim
            .spawn_object("MTNK", "Americans", 13, 10, 0, rules)
            .unwrap();
        let unique = next_native_runtime_id(&mut sim.native_unique_ids);
        electric_bolt::fired(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            &mut sim.main_rng,
            &mut sim.native_unique_ids,
            &sim.house_alliances,
            &mut sim.lifecycle_outputs,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &sim.effect_anims,
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            sim.overlay_grid.as_ref(),
            sim.smudge_grid.as_ref(),
            &mut sim.alpha_shapes,
            sim.session.binary_frame(),
            rules,
            tank,
            TargetKind::Entity(target),
            rules.weapon("TankBolt").unwrap(),
        );
        let name = |kind| rules.particle_system_type(kind).name.clone();
        let systems = sim.particle_systems();
        let shared: Vec<_> = systems
            .iter()
            .map(|(_, system)| name(system.type_id()))
            .collect();
        let presented: Vec<_> = systems
            .presented_systems()
            .inspect(|&(id, system)| {
                assert_eq!(sim.display_layers().layer_of(id), None);
                assert!(!system.in_logic_vector());
            })
            .map(|(_, system)| name(system.type_id()))
            .collect();
        (
            shared,
            presented,
            next_native_runtime_id(&mut sim.native_unique_ids) - unique - 1,
        )
    };
    let spark = || vec!["SparkSys".to_owned()];
    assert_eq!(fire(&retail.rules, true), (vec![], spark(), 0));
    assert_eq!(fire(&retail.rules, false), (spark(), vec![], 1));
    assert_eq!(fire(&warhead.rules, true), (spark(), vec![], 1));
}

#[test]
fn a_presentation_spark_changes_no_state_hash_and_takes_no_scenario_draw() {
    let Some(retail) = retail_battle_rules_for_map("Hills.mmx") else {
        return;
    };
    let rules = retail.rules;
    let world = || {
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5EED);

        *sim.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
        present_effect_anims(&mut sim.effect_anims);
        sim.spawn_object("MTNK", "Americans", 13, 10, 0, &rules)
            .unwrap();
        sim
    };
    let (mut sparked, mut plain) = (world(), world());
    spawn_effect_particle_system(
        &mut sparked.substrate,
        &sparked.interner,
        &mut sparked.terrain_objects,
        &mut sparked.native_unique_ids,
        &mut sparked.lifecycle_test_events,
        &mut sparked.projectiles,
        &mut sparked.waves,
        &sparked.effect_anims,
        sparked.resolved_terrain.as_ref(),
        &sparked.shared_cell_dummy,
        sparked.smudge_grid.as_ref(),
        &mut sparked.alpha_shapes,
        rules.ps_type_id_by_name("SparkSys").unwrap(),
        glam::IVec3::new(13 * 256 + 128, 10 * 256 + 128, 0),
        None,
        None,
        glam::IVec3::ZERO,
        None,
        &rules,
    );
    let mut sparks = 0usize;
    for _ in 0..3 {
        assert_eq!(sparked.state_hash(), plain.state_hash());
        assert_eq!(
            rng_views(
                &sparked.scenario_rng,
                &sparked.main_rng,
                &sparked.mapgen_rng
            )
            .scenario,
            rng_views(&plain.scenario_rng, &plain.main_rng, &plain.mapgen_rng).scenario
        );
        for sim in [&mut sparked, &mut plain] {
            sim.advance_tick(&[], Some(&rules), None, None, 67);
        }
        sparks = sparks.max(
            sparked
                .particle_systems()
                .presented_systems()
                .map(|(_, system)| system.particles().len())
                .sum(),
        );
    }
    assert_eq!(sparked.state_hash(), plain.state_hash());
    assert!(sparks > 0, "the presentation system ran");
}

#[test]
fn ares_bolt_keys_choose_colors_and_spark_system() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[InfantryTypes]\n0=ZAPPER\n1=MARK\n[ZAPPER]\nPrimary=ZAP\nSecondary=OFF\n[MARK]\n\
         [CombatDamage]\nDefaultSparkSystem=SPARKSYS\n\
         [ParticleSystems]\n0=SPARKSYS\n1=BOLTSYS\n[SPARKSYS]\n[BOLTSYS]\n\
         [ZAP]\nIsElectricBolt=yes\nBolt.Color2=1,2,3\nBolt.ParticleSystem=BOLTSYS\n\
         [OFF]\nIsElectricBolt=yes\nBolt.ParticleSystem=none\n",
    ))
    .unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 11);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let source = sim
        .spawn_object("ZAPPER", "Americans", 16, 16, 64, &rules)
        .unwrap();
    let target = sim
        .spawn_object("MARK", "Russians", 18, 16, 0, &rules)
        .unwrap();
    let mut fire = |weapon: &str| {
        sim.lifecycle_outputs.clear_for_test();
        let before = sim.particle_systems().len();
        electric_bolt::create(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            &mut sim.main_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_outputs,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &sim.effect_anims,
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            sim.smudge_grid.as_ref(),
            &mut sim.alpha_shapes,
            sim.session.binary_frame(),
            &rules,
            source,
            crate::sim::projectile::ProjectileTarget::Entity(target),
            rules.weapon(weapon).unwrap(),
            ProjectileCoord::new(4096, 4096, 0),
            None,
        );
        let [LifecycleOutput::ElectricBoltCreated(birth)] = sim.lifecycle_outputs.as_slice() else {
            panic!("one bolt");
        };
        let colors = birth.colors;
        let spawned: Vec<_> = sim
            .particle_systems()
            .iter()
            .skip(before)
            .map(|(_, system)| system.type_id())
            .collect();
        (colors, spawned)
    };
    assert_eq!(
        fire("ZAP"),
        (
            [None, Some([1, 2, 3]), None],
            vec![rules.ps_type_id_by_name("BOLTSYS").unwrap()]
        )
    );
    assert_eq!(fire("OFF"), ([None; 3], Vec::new()));
}

use super::*;
use crate::map::entities::{EntityCategory, MapEntity};
use crate::rules::ini_parser::IniFile;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::replay::{ReplayHeader, ReplayLog, ReplayRunner};
use crate::sim::world::planning::reset_planning_after_player_load;
use crate::sim::world::sim_frame_upkeep::hash_state_every;
use crate::sim::world::sim_map_services::install_playfield_from_map_header;
use crate::sim::world::sim_navigation_rebuild::rebuild_caches_after_load;
use crate::sim::world::sim_navigation_rebuild::rebuild_dynamic_navigation;
use std::io::Write;

pub(super) fn replay_diagnostic_file(name: &str) -> Option<std::io::BufWriter<std::fs::File>> {
    let root = std::path::PathBuf::from(std::env::var_os("JIMAO_REPLAY_DIAGNOSTICS")?);
    std::fs::create_dir_all(&root).unwrap();
    Some(std::io::BufWriter::new(
        std::fs::File::create(root.join(format!("{name}.jsonl"))).unwrap(),
    ))
}

pub(super) fn record_replay_diagnostic(
    writer: &mut Option<std::io::BufWriter<std::fs::File>>,
    sim: &Simulation,
    result: Option<&TickResult>,
    commands: &[CommandEnvelope],
    draws: &[serde_json::Value],
) {
    let Some(writer) = writer else { return };
    let actors: Vec<_> = sim
        .substrate
        .entities
        .keys_sorted()
        .into_iter()
        .map(|id| sim.substrate.entities.get(id).unwrap())
        .collect();
    let fires: Vec<_> = sim
        .fire_events
        .iter()
        .map(|fire| {
            serde_json::json!({
                "attacker":fire.attacker_id, "target":fire.target,
                "weapon":sim.resolve(fire.weapon_id),
                "position":[fire.fire_coord.x,fire.fire_coord.y,fire.fire_coord.z],
            })
        })
        .collect();
    let retained_path_inputs = serde_json::json!({
        "navigation_present":sim.zone_grid.is_some(),
        "houses":sim.houses.iter().map(|(owner,house)| serde_json::json!({
            "owner":sim.resolve(*owner),
            "spatial_grid_all_zero":house.spatial_threat_values().iter().all(|&value|value==0),
        })).collect::<Vec<_>>(),
        "actors":actors.iter().map(|actor| serde_json::json!({
            "id":actor.stable_id(),
            "coefficient_bits":actor.navigation.path_threat_coefficient().bits(),
            "cached_contribution":actor.cached_spatial_threat(),
            "team_override":sim.team_script_vm.member_avoids_threats(actor.stable_id()),
        })).collect::<Vec<_>>(),
        "team_count":sim.team_script_vm.teams_in_order().count(),

        "engineer_house_attribution":{
            "house_order":sim.houses.order().iter().map(|owner|sim.resolve(*owner)).collect::<Vec<_>>(),
            "current_house":sim.session.current_house().map(|owner|sim.resolve(owner)),
            "houses":sim.houses.iter().map(|(owner,house)|serde_json::json!({
                "owner":sim.resolve(*owner),"stats":house.stats(),"economy":house.economy(),
                "capture_notified":house.building_capture_notified(),
                "discovered_by_current_house":house.discovered_by_current_house(),
                "building_order":house.base_projection().buildings(),
                "eva_funds_timer":house.eva_funds_timer(),"eva_low_power_guard":house.eva_low_power_guard(),
                "repair_delay_bits":house.repair_delay().to_bits(),
                "repair_start_latch":house.repair_start_latch(),"repair_latch_timer":house.repair_latch_timer(),
            })).collect::<Vec<_>>(),
            "power_states":sim.power_states.iter().map(|(owner,state)|serde_json::json!({
                "owner":sim.resolve(*owner),"state":state,
            })).collect::<Vec<_>>(),
            "factory_count":sim.production.factories().len(),
            "factories":sim.production.factories().holders_insertion_ordered()
                .map(|(holder,factory)|serde_json::json!({"holder":holder,"factory":factory})).collect::<Vec<_>>(),
        },

        "lifecycle_hash_attribution":{
            "raw_occupation":format!("{:?}",sim.substrate.raw_cell_occupation),
            "shared_dummy":format!("{:?}",effective_shared_cell_dummy(sim.resolved_terrain.as_ref(), &sim.shared_cell_dummy).snapshot()),
            "shared_dummy_raw_occupation":sim.substrate.raw_cell_occupation.dummy_for_hash(),
            "houses":sim.houses.iter().map(|(owner,house)|serde_json::json!({
                "owner":sim.resolve(*owner),"retained":house,
            })).collect::<Vec<_>>(),
        },
    });
    serde_json::to_writer(
        &mut *writer,
        &serde_json::json!({
            "next_frame":sim.session.binary_frame(),
            "tick_result":result.map(|r| serde_json::json!({"tick":r.tick,
                "committed":r.frame_committed,"executed_commands":r.executed_commands,
                "state_hash":r.state_hash,"terminal_score_finalized":r.terminal_score_finalized})),
            "commands":commands,"entities":actors,"logic_order":sim.logic_order(),
            "planning":sim.planning,
            "fire_events_accumulated":fires,
            "lifecycle_outputs_accumulated":format!("{:?}",sim.lifecycle_outputs),
            "rng":{"scenario":sim.scenario_rng.native_state_hex(),
                "main":sim.main_rng.native_state_hex(),"mapgen":sim.mapgen_rng.native_state_hex()},
            "draws":draws,"retained_path_inputs":retained_path_inputs,
            "source_admissions":sim.fog.sight_admissions_for_test().iter().map(|(&(id,viewer),source)|
                serde_json::json!({"id":id,"viewer":sim.resolve(viewer),"source":source})
            ).collect::<Vec<_>>(),
            "alternate_sight_admissions":sim.fog.alternate_sight_admissions_for_test().iter().map(|(&(id,viewer),source)|
                serde_json::json!({"id":id,"viewer":sim.resolve(viewer),"source":source})
            ).collect::<Vec<_>>(),
            "fog_owners":sim.fog.by_owner().iter().map(|(owner,view)| {
                let mut hash = crate::util::state_hasher::StateHasher::new();
                view.hash_cells(&mut hash);
                serde_json::json!({"owner":sim.resolve(*owner),"digest":std::hash::Hasher::finish(&hash)})
            }).collect::<Vec<_>>(),
            "default_fog_owner_digest":({
                let mut hash = crate::util::state_hasher::StateHasher::new();
                crate::sim::vision::OwnerVisibility::new(sim.fog.width(),sim.fog.height()).hash_cells(&mut hash);
                std::hash::Hasher::finish(&hash)
            }),
        }),
    )
    .unwrap();
    writeln!(writer).unwrap();
    writer.flush().unwrap();
}

pub(super) fn print_replay_summary(name: &str, sim: &Simulation) {
    if std::env::var_os("JIMAO_REPLAY_DIAGNOSTICS").is_none() {
        return;
    }
    let actors: Vec<_> = sim
        .substrate
        .entities
        .keys_sorted()
        .into_iter()
        .map(|id| {
            let e = sim.substrate.entities.get(id).unwrap();
            serde_json::json!({"id":id,"type":sim.resolve(e.type_ref()),
            "health":e.health.current(),"position":e.position,"mission":e.mission,
            "target":e.attack_target,"nav":e.navigation.nav_com(),
            "passive_timer":e.passive_scan.timer(),"last_scan":e.passive_scan.last_scan_frame(),
            "rearm":e.seldom.rearm_timer.timer()})
        })
        .collect();
    println!(
        "[replay observation {name}] {}",
        serde_json::json!({
            "next_frame":sim.session.binary_frame(),"hash":sim.state_hash(),
            "streams":[sim.scenario_rng.state(),sim.main_rng.state(),sim.mapgen_rng.state()],
            "actors":actors,"fire_count":sim.fire_events.len(),
            "hash_owners":sim.hash_owner_diagnostics_for_test(),
            "source_admissions":sim.fog.sight_admissions_for_test().iter().map(|(&(id,viewer),source)|
                serde_json::json!({"id":id,"viewer":sim.resolve(viewer),"source":source})
            ).collect::<Vec<_>>(),
            "alternate_sight_admissions":sim.fog.alternate_sight_admissions_for_test().iter().map(|(&(id,viewer),source)|
                serde_json::json!({"id":id,"viewer":sim.resolve(viewer),"source":source})
            ).collect::<Vec<_>>(),
        })
    );
}

const HARNESS_SEED: u64 = 0xC0FFEE1234;
const HARNESS_TICK_MS: u32 = 67;
const HARNESS_MAP_SIZE: u16 = 64;
const HARNESS_CELL_SIDE: u16 = 2 * HARNESS_MAP_SIZE + 1;
const HARNESS_COORD_SHIFT: u16 = HARNESS_MAP_SIZE / 2;

fn harness_ini() -> IniFile {

    let ini = IniFile::from_str(
        "[InfantryTypes]\n0=E1\n\n\
         [VehicleTypes]\n0=MTNK\n1=HARV\n\n\
         [AircraftTypes]\n\n\
         [BuildingTypes]\n0=GAWEAP\n1=GAREFN\n\n\
         [OverlayTypes]\n0=TIB01\n\n\
         [Tiberiums]\n0=Riparius\n\n\
         [Riparius]\nImage=1\nValue=25\n\n\
         [TIB01]\nTiberium=yes\n\n\
         [Tiberium]\nFoot=100%\nTrack=100%\nWheel=100%\n\n\
         [E1]\nImage=GI\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\nStrength=125\nArmor=flak\nSpeed=4\nPrimary=M60\n\n\
         [MTNK]\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nStrength=300\nArmor=heavy\nSpeed=6\nPrimary=105mm\n\n\
         [HARV]\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nStrength=600\nArmor=heavy\nSpeed=5\nHarvester=yes\nStorage=28\nDock=GAREFN\n\n\
         [GAWEAP]\nStrength=1000\nArmor=wood\nFoundation=4x3\n\n\
         [GAREFN]\nStrength=1000\nArmor=wood\nRefinery=yes\nDockUnload=yes\nFoundation=3x3\n\n\
         [M60]\nDamage=25\nROF=20\nRange=5\nWarhead=SA\n\n\
         [105mm]\nDamage=65\nROF=50\nRange=6\nWarhead=AP\n\n\
         [SA]\nVerses=100%,100%,100%,90%,70%,25%,100%,25%,25%,0%,0%\n\n\
         [AP]\nVerses=100%,100%,90%,75%,75%,75%,60%,30%,20%,0%,0%\n",
    );
    crate::rules::tiberium_type::with_tiberium_image_slots(&ini)
}

fn harness_rules() -> RuleSet {
    let ini = harness_ini();

    let mut art = IniFile::from_str(crate::rules::retail_ini_fixture::GI_ART_EXCERPT);
    art.merge(&IniFile::from_str(
        "[GAWEAP]\nFoundation=4x3\n[GAREFN]\nFoundation=3x3\n",
    ));
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    rules
}

fn harness_overlays() -> OverlayTypeRegistry {
    OverlayTypeRegistry::from_ini(&harness_ini(), None)
}

fn unit(owner: &str, type_id: &str, cx: u16, cy: u16, cat: EntityCategory) -> MapEntity {
    MapEntity {
        owner: owner.to_string(),
        type_id: type_id.to_string(),
        health: 256,
        cell_x: cx,
        cell_y: cy,
        facing: 64,
        category: cat,
        sub_cell: 0,
        veterancy: Some(0),
        high: false,
        mission: None,
        recruitable_a: true,
        recruitable_b: true,
        group: -1,
        follows: None,
        structure_columns: Default::default(),
        structure_ai_sellable: false,
        structure_ai_repairable: false,
        structure_online: true,
        trigger_tag: None,
    }
}

fn seed_scenario(sim: &mut Simulation, rules: &RuleSet, overlays: &OverlayTypeRegistry) {

    *sim.resolved_terrain = Some(crate::map::resolved_terrain::test_flat_ground_grid(
        HARNESS_CELL_SIDE,
    ));
    install_playfield_from_map_header(
        &mut sim.playfield_bounds,
        &mut sim.playfield_size_height,
        &mut sim.playfield_revision,
        &crate::map::map_file::MapHeader {
            theater: "TEMPERATE".into(),
            fill: "Clear".into(),
            level: 0,
            width: u32::from(HARNESS_MAP_SIZE),
            height: u32::from(HARNESS_MAP_SIZE),
            local_left: 2,
            local_top: 2,
            local_width: 60,
            local_height: 56,
        },
    );
    *sim.bridge_state = Some(
        crate::sim::bridge_state::BridgeRuntimeState::from_resolved_terrain_with_map_size(
            sim.resolved_terrain.as_ref().unwrap(),
            true,
            rules.bridge_rules.strength,
            (i32::from(HARNESS_MAP_SIZE), i32::from(HARNESS_MAP_SIZE)),
        ),
    );

    for (owner, side) in [("Americans", 0), ("Soviet", 1)] {
        let id = sim.interner.intern(owner);
        sim.houses.get_or_register_for_test(id, || {
            crate::sim::house_state::HouseState::new(id, side, None, false, 0, 10)
        });
    }
    let mut authored = [
        unit("Americans", "GAWEAP", 3, 3, EntityCategory::Structure),
        unit("Americans", "GAREFN", 3, 10, EntityCategory::Structure),
        unit("Americans", "HARV", 8, 12, EntityCategory::Unit),
        unit("Americans", "MTNK", 10, 8, EntityCategory::Unit),
        unit("Americans", "E1", 11, 9, EntityCategory::Infantry),
        unit("Soviet", "MTNK", 40, 8, EntityCategory::Unit),
        unit("Soviet", "E1", 41, 9, EntityCategory::Infantry),
    ];

    for entity in &mut authored {
        entity.cell_x += HARNESS_COORD_SHIFT;
        entity.cell_y += HARNESS_COORD_SHIFT;
        assert!(map_cell_in_bounds(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            (entity.cell_x as i16, entity.cell_y as i16)
        ));
        assert!(
            sim.playfield_bounds
                .unwrap()
                .contains_geometry_packed(i32::from(entity.cell_x), i32::from(entity.cell_y),)
        );
    }
    sim.spawn_from_map(&authored, Some(rules));

    let tib01 = overlays.id_for_name("TIB01").expect("harness TIB01");
    let mut overlay_grid = OverlayGrid::new(HARNESS_CELL_SIDE, HARNESS_CELL_SIDE);
    let terrain = sim.resolved_terrain.as_mut().expect("installed above");
    for (rx, ry) in [(12, 13), (13, 13), (12, 14), (13, 14)] {
        let (rx, ry) = (rx + HARNESS_COORD_SHIFT, ry + HARNESS_COORD_SHIFT);
        overlay_grid.place_overlay(rx, ry, tib01, 11);

        overlay_grid.recalculate_runtime_cell(terrain, overlays, (rx, ry));
    }
    overlay_grid.take_dirty_cells();
    *sim.overlay_grid = Some(overlay_grid);

    let path = PathGrid::new(HARNESS_CELL_SIDE, HARNESS_CELL_SIDE);
    *sim.zone_grid = Some(
        crate::sim::pathfinding::zone_map::ZoneGrid::build_with_native_map_context(
            &path,
            sim.resolved_terrain.as_ref().unwrap(),
            &[],
            map_size_diamond(sim.playfield_bounds(), sim.playfield_size_height()),
            *sim.playfield_bounds,
        )
        .into(),
    );

    let issuer = sim.interner.intern("ScriptIssuer");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            issuer, 2, None, true, 0, 10,
        ));
}

#[test]
fn cross_house_move_and_stop_execute_and_replay_without_changing_actor_owner() {
    let rules = harness_rules();
    let overlays = harness_overlays();
    let grid = PathGrid::new(HARNESS_CELL_SIDE, HARNESS_CELL_SIDE);
    let mut recorded = Simulation::with_seed(HARNESS_SEED);
    hash_state_every(&mut recorded.state_hash_interval, std::num::NonZeroU64::MIN);
    seed_scenario(&mut recorded, &rules, &overlays);
    let actor_owner = recorded.substrate.entities.get(6).unwrap().owner();
    let issuer = recorded.interner.get("ScriptIssuer").unwrap();
    assert_ne!(actor_owner, issuer);
    let destination = (28 + HARNESS_COORD_SHIFT, 10 + HARNESS_COORD_SHIFT);
    let command = CommandEnvelope::new(
        issuer,
        1,
        Command::Move {
            entity_id: 6,
            target_rx: destination.0,
            target_ry: destination.1,
        },
    );
    let mut replay = ReplayLog::new(ReplayHeader {
        version: 1,
        pixel_conversion_bounds: recorded.session.pixel_conversion_bounds(),
        tick_hz: 15,
        seed: HARNESS_SEED,
        map_name: "cross_house_move".into(),
        rules_hash: 0,
    });
    let result = recorded.advance_tick(
        std::slice::from_ref(&command),
        Some(&rules),
        Some(&grid),
        Some(&overlays),
        HARNESS_TICK_MS,
    );
    assert_eq!(
        recorded
            .substrate
            .entities
            .get(6)
            .unwrap()
            .navigation
            .nav_com(),
        Some(crate::sim::components::NavTargetRef::cell(
            destination.0,
            destination.1
        ))
    );
    replay.record_tick(0, vec![command], result.state_hash);

    let stop = CommandEnvelope::new(issuer, 2, Command::Stop { entity_id: 6 });
    let stopped = recorded.advance_tick(
        std::slice::from_ref(&stop),
        Some(&rules),
        Some(&grid),
        Some(&overlays),
        HARNESS_TICK_MS,
    );
    assert!(
        recorded
            .substrate
            .entities
            .get(6)
            .unwrap()
            .navigation
            .nav_com()
            .is_none()
    );
    replay.record_tick(1, vec![stop], stopped.state_hash);
    let replay: ReplayLog = serde_json::from_slice(&serde_json::to_vec(&replay).unwrap()).unwrap();
    let mut restored = Simulation::with_seed(HARNESS_SEED);
    seed_scenario(&mut restored, &rules, &overlays);
    let hashes = ReplayRunner::run_fixture_with_overlay_registry(
        &mut restored,
        &replay,
        Some(&rules),
        Some(&grid),
        Some(&overlays),
        HARNESS_TICK_MS,
    );
    assert_eq!(hashes, vec![result.state_hash, stopped.state_hash]);
    assert_eq!(restored.state_hash(), recorded.state_hash());
    let actor = restored.substrate.entities.get(6).unwrap();
    assert_eq!(actor.owner(), actor_owner);
    assert!(actor.navigation.nav_com().is_none());
}

const DENSE_SEED: u64 = 0x00BA771E5EED;

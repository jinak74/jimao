use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use jimao::app::telemetry::{DEFAULT_WEB_ROOT, TelemetryServer, TickTimingRing};
use jimao_core::headless_scenario::SIM_TICK_MS;
use jimao_core::map::entities::EntityCategory;
use jimao_core::sim::combat::Health;
use jimao_core::sim::components::DriveCoord;
use jimao_core::sim::house_state::HouseState;
use jimao_core::sim::runtime::{SimResources, SimRuntime};
use jimao_core::sim::telemetry::{SessionContext, TerrainGrid};
use jimao_core::sim::world::Simulation;

const DEFAULT_PER_CATEGORY: u16 = 120;

const DEFAULT_STRUCTURES: u16 = 6;

const STROLL_STEP: f32 = 0.5;

const PROBE_AT: u64 = 45;

const PUBLISH_EVERY: u64 = 2;

const DEFAULT_MAP_SIDE: u16 = 128;

struct Args {
    addr: SocketAddr,
    web_root: PathBuf,
    per_category: u16,
    structures: u16,
    ticks: u64,
    seed: u32,
}

fn parse_args() -> Result<Args, String> {
    let mut addr: SocketAddr = "127.0.0.1:9741".parse().unwrap();
    let mut web_root = PathBuf::from(DEFAULT_WEB_ROOT);
    let mut per_category = DEFAULT_PER_CATEGORY;
    let mut structures = DEFAULT_STRUCTURES;
    let mut ticks = 0u64;
    let mut seed = 0x5EED_0001u32;
    let mut argv = std::env::args().skip(1);
    while let Some(flag) = argv.next() {
        let mut next = |what: &str| argv.next().ok_or(format!("{flag} needs {what}"));
        match flag.as_str() {
            "--addr" => {
                let raw = next("an address")?;
                addr = raw
                    .parse()
                    .map_err(|error| format!("--addr takes an address: {error}"))?;
            }
            "--web" => web_root = PathBuf::from(next("a directory")?),
            "--units" => {
                per_category = next("a count")?
                    .parse()
                    .map_err(|_| "--units takes a count")?
            }
            "--structures" => {
                structures = next("a count")?
                    .parse()
                    .map_err(|_| "--structures takes a count")?
            }
            "--ticks" => {
                ticks = next("a count")?
                    .parse()
                    .map_err(|_| "--ticks takes a count")?;
            }
            "--seed" => {
                let raw = next("a 32-bit value")?;
                seed = raw
                    .strip_prefix("0x")
                    .map(|hex| u32::from_str_radix(hex, 16))
                    .unwrap_or_else(|| raw.parse())
                    .map_err(|_| "--seed takes a u32")?;
            }
            "--help" | "-h" => {
                println!(
                    "usage: telemetry-serve [--addr 127.0.0.1:9741] [--web {DEFAULT_WEB_ROOT}] \
                     [--units 120] [--structures 6] [--ticks 0] [--seed 0x5EED0001]\n\
                     \n\
                     Runs the synthetic two-house simulation headlessly and serves the\n\
                     browser dashboard. --ticks 0 (the default) runs until interrupted."
                );
                std::process::exit(0);
            }
            other => return Err(format!("unrecognised argument {other}")),
        }
    }
    Ok(Args {
        addr,
        web_root,
        per_category,
        structures,
        ticks,
        seed,
    })
}

fn build_world(seed: u32, per_category: u16, structures: u16) -> Simulation {
    let mut sim = Simulation::synthetic(
        u64::from(seed),
        &jimao_core::sim::scenario_session::ScenarioDescriptor {
            map_name: "synthetic.map".to_owned(),
            map_width: DEFAULT_MAP_SIDE,
            map_height: DEFAULT_MAP_SIDE,
            ..Default::default()
        },
    );
    let width = sim.session().map_width();
    let height = sim.session().map_height();
    let homes = [
        (10u16, 10u16),
        (width.saturating_sub(30), height.saturating_sub(30)),
    ];

    let mut rng = u64::from(seed).wrapping_mul(2654435761);
    let mut next_random = move || {
        rng = rng
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((rng >> 33) as u32) & 0xFFFF
    };

    for (index, (owner_name, side)) in [("Americans", 0u8), ("Russians", 1u8)].iter().enumerate() {
        let owner = sim.intern(owner_name);
        let mut house = HouseState::new(owner, *side, None, index == 0, 10_000, 10);

        house.make_multiplay_passive();
        sim.register_house(house);

        let (hx, hy) = homes[index];
        let type_ref = sim.intern("GACNST");
        let infantry_ref = sim.intern("E1");
        let vehicle_ref = sim.intern("HARV");
        let aircraft_ref = sim.intern("MIG");

        for slot in 0..structures {
            sim.insert_synthetic_techno_for_diagnostics(
                hx + (slot % 3) * 2,
                hy + (slot / 3) * 2,
                0,
                0,
                owner,
                Health::new(1000),
                type_ref,
                EntityCategory::Structure,
                0,
                6,
                false,
            );
        }
        let placements = [
            (EntityCategory::Infantry, infantry_ref, false),
            (EntityCategory::Unit, vehicle_ref, true),
            (EntityCategory::Aircraft, aircraft_ref, true),
        ];
        for (category, type_ref, is_voxel) in placements {
            for _ in 0..per_category {
                let spread_x = u16::try_from(next_random() % 40).unwrap_or(0);
                let spread_y = u16::try_from(next_random() % 40).unwrap_or(0);
                let x = (hx + spread_x).min(width.saturating_sub(1));
                let y = (hy + spread_y).min(height.saturating_sub(1));
                sim.insert_synthetic_techno_for_diagnostics(
                    x,
                    y,
                    0,
                    0,
                    owner,
                    Health::new(1000),
                    type_ref,
                    category,
                    0,
                    6,
                    is_voxel,
                );
            }
        }
    }
    sim
}

fn stroll(sim: &mut Simulation, tick: u64, targets: &mut HashMap<u64, (f32, f32)>) {
    let width = u32::from(sim.session().map_width());
    let height = u32::from(sim.session().map_height());
    if width == 0 || height == 0 {
        return;
    }
    let mut rng = u64::from(tick)
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    let mut next_random = move || {
        rng = rng
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (rng >> 33) as u32
    };
    let mut fresh_target = || {
        (
            (next_random() % width) as f32 + 0.5,
            (next_random() % height) as f32 + 0.5,
        )
    };
    let walkers: Vec<(u64, f32, f32)> = sim
        .entities()
        .values()
        .filter(|entity| entity.category() != EntityCategory::Structure)
        .map(|entity| {
            let position = &entity.position;
            (
                entity.stable_id(),
                f32::from(position.rx()) + position.sub_x().to_num::<f32>() / 256.0,
                f32::from(position.ry()) + position.sub_y().to_num::<f32>() / 256.0,
            )
        })
        .collect();
    for (id, cur_x, cur_y) in walkers {
        let target = targets.entry(id).or_insert_with(&mut fresh_target);
        let (dx, dy) = (target.0 - cur_x, target.1 - cur_y);
        let distance = (dx * dx + dy * dy).sqrt();
        let (next_x, next_y) = if distance <= STROLL_STEP {
            *target = fresh_target();
            (cur_x + dx, cur_y + dy)
        } else {
            (
                cur_x + dx / distance * STROLL_STEP,
                cur_y + dy / distance * STROLL_STEP,
            )
        };
        sim.place_synthetic_for_diagnostics(
            id,
            DriveCoord {
                x: (next_x * 256.0) as i32,
                y: (next_y * 256.0) as i32,
                z: 0,
            },
        );
    }
}

fn synthetic_terrain(width: u16, height: u16) -> TerrainGrid {
    const HEX: &[u8; 16] = b"0123456789abcdef";

    const PLATEAU: u8 = 2;
    const LAKE: u8 = 0;

    const CLEAR: u8 = 0;

    const WATER: u8 = 2;

    const RAMP: u8 = 1;

    let w = u32::from(width);
    let h = u32::from(height);

    let lake_x0 = w * 3 / 8;
    let lake_x1 = w * 5 / 8;
    let lake_y0 = h * 3 / 8;
    let lake_y1 = h * 5 / 8;
    let ramp_row = lake_y0.saturating_sub(1);
    let bridge_row = (lake_y0 + lake_y1) / 2;

    let span_x0 = lake_x0.saturating_sub(3);
    let span_x1 = lake_x1 + 3;

    let stride = usize::from(width) * usize::from(height) * 2;
    let mut levels = String::with_capacity(stride);
    let mut land_types = String::with_capacity(stride);
    let mut slope_types = String::with_capacity(stride);
    let mut deck_rises = String::with_capacity(stride);
    let hex = |out: &mut String, value: u8| {
        out.push(HEX[usize::from(value >> 4)] as char);
        out.push(HEX[usize::from(value & 0x0f)] as char);
    };

    for ry in 0..h {
        for rx in 0..w {
            let over_lake = rx >= lake_x0 && rx < lake_x1 && ry >= lake_y0 && ry < lake_y1;
            let level = if over_lake { LAKE } else { PLATEAU };
            let land = if over_lake { WATER } else { CLEAR };

            let slope = if ry == ramp_row && rx >= lake_x0 && rx < lake_x1 {
                RAMP
            } else {
                0
            };

            let deck = if ry == bridge_row && over_lake && rx >= span_x0 && rx < span_x1 {
                PLATEAU - LAKE
            } else {
                0
            };
            hex(&mut levels, level);
            hex(&mut land_types, land);
            hex(&mut slope_types, slope);
            hex(&mut deck_rises, deck);
        }
    }
    TerrainGrid {
        width,
        height,
        levels,
        land_types,
        slope_types,
        deck_rises,
    }
}

fn main() -> Result<(), String> {
    let args = match parse_args() {
        Ok(args) => args,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(2);
        }
    };
    jimao::util::logging::init_stderr_logger("info").map_err(|error| error.to_string())?;

    let mut runtime = SimRuntime {
        simulation: build_world(args.seed, args.per_category, args.structures),
        resources: SimResources::empty().into(),
    };
    let spawned = runtime.simulation.telemetry_snapshot();
    println!(
        "synthetic world: {} entities, {} houses, map {}x{}",
        spawned.entities_total,
        spawned.houses.len(),
        spawned.map_width,
        spawned.map_height
    );

    let server = TelemetryServer::start(args.addr, args.web_root)
        .map_err(|error| format!("telemetry server on {}: {error}", args.addr))?;
    println!("dashboard: {}", server.bootstrap_url());
    println!("Ctrl+C to stop");

    let terrain = synthetic_terrain(spawned.map_width, spawned.map_height);
    let mut last_attached: u64 = 0;

    let mut ring = TickTimingRing::default();
    let mut last_publish = Instant::now();
    let mut tick: u64 = 0;
    let mut stroll_targets: HashMap<u64, (f32, f32)> = HashMap::new();
    let start_positions: Vec<(u64, f32, f32)> = runtime
        .simulation
        .entities()
        .iter_sorted()
        .map(|(id, entity)| {
            (
                id,
                f32::from(entity.position.rx()),
                f32::from(entity.position.ry()),
            )
        })
        .collect();

    loop {
        let frame_started = Instant::now();
        runtime.simulation.set_frame_profiling(server.has_clients());
        runtime
            .advance_frame_for_tooling(&[], SIM_TICK_MS)
            .map_err(|error| format!("frame {tick}: {error}"))?;
        stroll(&mut runtime.simulation, tick, &mut stroll_targets);
        ring.push(frame_started.elapsed().as_secs_f32() * 1000.0);
        tick += 1;

        if tick % PUBLISH_EVERY == 0 && server.has_clients() {
            let mut snapshot = runtime.simulation.telemetry_snapshot();

            for house in &mut snapshot.houses {
                house.passive = false;
            }
            let now = Instant::now();
            let mut timing = ring.summarize(Some(SIM_TICK_MS as f32));

            timing.tick_hz =
                PUBLISH_EVERY as f32 / now.duration_since(last_publish).as_secs_f32().max(1e-3);
            last_publish = now;
            snapshot.timing = Some(timing);

            let sim = &runtime.simulation;
            snapshot.session = Some(SessionContext {
                map_name: sim.session().map_name().to_owned(),
                game_mode: sim.session().game_mode().as_str().to_owned(),
                game_speed: jimao::sim::game_options::clamp_game_speed(
                    sim.session().game_options().game_speed,
                ),
                local_owner: sim
                    .session()
                    .current_house()
                    .map(|owner| sim.interner().resolve(owner).to_owned()),
                local_outcome: sim
                    .session()
                    .current_house()
                    .and_then(|owner| sim.ready_outcome_for_owner(owner))
                    .map(|outcome| outcome.kind),

                build_stamp: concat!("JIMAO ", env!("CARGO_PKG_VERSION")).to_owned(),
            });
            snapshot.profile = runtime.simulation.frame_profile().report();

            let attached = server.attach_generation();
            if attached != last_attached {
                last_attached = attached;
                snapshot.terrain = Some(terrain.clone());
            }
            match serde_json::to_string(&snapshot) {
                Ok(json) => server.publish(json),
                Err(error) => log::warn!("snapshot serialization failed: {error}"),
            }
        }

        if tick == PROBE_AT {
            let moved = start_positions
                .iter()
                .filter(|(id, x, y)| {
                    runtime
                        .simulation
                        .entities()
                        .get(*id)
                        .is_some_and(|entity| {
                            (f32::from(entity.position.rx()) - x).abs() > 0.5
                                || (f32::from(entity.position.ry()) - y).abs() > 0.5
                        })
                })
                .count();
            println!(
                "after {} ticks: {moved}/{} entities moved (structures stay put by design)",
                tick,
                start_positions.len()
            );
        }

        let elapsed = frame_started.elapsed();
        if let Some(remaining) = Duration::from_millis(u64::from(SIM_TICK_MS)).checked_sub(elapsed)
        {
            thread::sleep(remaining);
        }

        if args.ticks != 0 && tick >= args.ticks {
            let timing = ring.summarize(Some(SIM_TICK_MS as f32));
            println!(
                "stopped after {tick} ticks: p50 {:.2} ms, p99 {:.2} ms, budget use {:.0}%",
                timing.p50_ms,
                timing.p99_ms,
                timing.budget_utilization.unwrap_or(0.0) * 100.0
            );
            return Ok(());
        }
    }
}

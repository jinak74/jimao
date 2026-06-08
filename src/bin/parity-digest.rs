use std::path::PathBuf;

use jimao_core::headless_scenario::{self, SIM_TICK_MS};
use jimao_core::map::entities::EntityCategory;
use jimao_core::sim::combat::Health;
use jimao_core::sim::house_state::HouseState;
use jimao_core::sim::parity_digest::ParityDigestSink;
use jimao_core::sim::world::Simulation;

const DEFAULT_TICKS: u64 = 600;

const DEFAULT_SEED: u32 = 0x5EED_0001;

struct Args {
    out: PathBuf,
    ticks: u64,
    seed: u32,
    map: Option<String>,
    ra2_dir: Option<PathBuf>,
}

fn parse_args() -> Result<Args, String> {
    let mut out: Option<PathBuf> = None;
    let mut ticks = DEFAULT_TICKS;
    let mut seed = DEFAULT_SEED;
    let mut map: Option<String> = None;
    let mut ra2_dir: Option<PathBuf> = None;
    let mut argv = std::env::args().skip(1);
    while let Some(flag) = argv.next() {
        let mut next = |what: &str| argv.next().ok_or(format!("{flag} needs {what}"));
        match flag.as_str() {
            "--out" => out = Some(PathBuf::from(next("a path")?)),
            "--ticks" => {
                ticks = next("a count")?
                    .parse()
                    .map_err(|_| "--ticks must be a positive integer".to_string())?;
            }
            "--seed" => {
                let raw = next("a 32-bit value")?;
                let parsed = raw
                    .strip_prefix("0x")
                    .map(|hex| u32::from_str_radix(hex, 16))
                    .unwrap_or_else(|| raw.parse());
                seed =
                    parsed.map_err(|_| "--seed must be a u32 (decimal or 0x-hex)".to_string())?;
            }
            "--map" => map = Some(next("a map file name")?),
            "--ra2-dir" => ra2_dir = Some(PathBuf::from(next("a path")?)),
            other => return Err(format!("unrecognised argument {other}")),
        }
    }
    if map.is_some() && ra2_dir.is_none() {
        return Err("--map also needs --ra2-dir naming the retail install".to_string());
    }
    Ok(Args {
        out: out.ok_or("--out <path> is required".to_string())?,
        ticks,
        seed,
        map,
        ra2_dir,
    })
}

fn build_synthetic_simulation(seed: u32) -> Simulation {
    let mut sim = Simulation::with_seed(u64::from(seed));

    for (index, (owner, side)) in [("Americans", 0u8), ("Russians", 1u8)].iter().enumerate() {
        let owner_id = sim.intern(owner);
        let mut house = HouseState::new(owner_id, *side, None, index == 0, 10_000, 10);

        house.make_multiplay_passive();
        sim.register_house(house);

        let type_ref = sim.intern("GACNST");
        let base_x = 10 + (index as u16) * 20;
        for slot in 0..3u16 {
            sim.insert_synthetic_techno_for_diagnostics(
                base_x + slot * 2,
                12,
                0,
                0,
                owner_id,
                Health::new(1000),
                type_ref,
                EntityCategory::Structure,
                0,
                6,
                false,
            );
        }
    }
    sim
}

fn main() -> Result<(), String> {
    let args = match parse_args() {
        Ok(args) => args,
        Err(error) => {
            eprintln!("{error}");
            eprintln!(
                "usage: parity-digest --out <path.jsonl> [--ticks N] [--seed S] \
                 [--map <file> --ra2-dir <retail path>]"
            );
            std::process::exit(2);
        }
    };

    let mut sink = ParityDigestSink::create(&args.out)
        .map_err(|error| format!("could not open {}: {error}", args.out.display()))?;

    match (&args.map, &args.ra2_dir) {
        (Some(map), Some(ra2_dir)) => {
            let mut scenario = headless_scenario::load(ra2_dir, map, args.seed)?;
            println!(
                "loaded {map} ({}x{}, theater {}) seed 0x{:08X}",
                scenario.sim().session().map_width(),
                scenario.sim().session().map_height(),
                scenario.map.header.theater,
                args.seed
            );
            for _ in 0..args.ticks {
                scenario.tick();
                let digest = scenario.sim().parity_digest();
                sink.write(&digest)
                    .map_err(|error| format!("digest write failed: {error}"))?;
            }
        }
        _ => {

            let mut runtime = jimao_core::sim::runtime::SimRuntime {
                simulation: build_synthetic_simulation(args.seed),
                resources: std::sync::Arc::new(jimao_core::sim::runtime::SimResources::empty()),
            };
            for _ in 0..args.ticks {
                runtime
                    .advance_frame_for_tooling(&[], SIM_TICK_MS)
                    .map_err(|error| error.to_string())?;
                let digest = runtime.simulation.parity_digest();
                sink.write(&digest)
                    .map_err(|error| format!("digest write failed: {error}"))?;
            }
        }
    }

    println!("wrote {} digests to {}", sink.written(), args.out.display());
    Ok(())
}

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use jimao_core::sim::world::Simulation;
use jimao_jol_protocol::{MatchId, PlayerId, Seat, Settings, Start, Tick, VERSION};
use serde::{Deserialize, Serialize};

const TRACE_VERSION: u8 = 1;
const AGGREGATE_OWNER: &str = "fold_before_fog";

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    version: u8,
    protocol: u16,
    match_id: MatchId,
    settings: Settings,
    seats: Vec<(Seat, PlayerId)>,
}

impl From<&Start> for Header {
    fn from(start: &Start) -> Self {
        let mut seats: Vec<_> = start
            .players
            .iter()
            .map(|player| (player.seat, player.id))
            .collect();
        seats.sort_unstable();
        Self {
            version: TRACE_VERSION,
            protocol: VERSION,
            match_id: start.id,
            settings: start.settings.clone(),
            seats,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sample {
    tick: Tick,
    world: u64,
    owners: BTreeMap<String, u64>,
}

pub(super) struct Capture(BufWriter<File>);

impl Capture {
    pub(super) fn open(path: &Path, start: &Start) -> Result<Self> {
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .with_context(|| format!("creating JOL state trace {}", path.display()))?;
        let mut writer = BufWriter::new(file);
        write_record(&mut writer, &Header::from(start))?;
        Ok(Self(writer))
    }

    pub(super) fn record(&mut self, tick: Tick, world: u64, simulation: &Simulation) -> Result<()> {
        let owners = simulation
            .state_hash_owners()
            .into_iter()
            .collect::<BTreeMap<_, _>>();
        #[derive(Serialize)]
        struct SampleRef {
            tick: Tick,
            world: u64,
            owners: BTreeMap<&'static str, u64>,
        }
        write_record(
            &mut self.0,
            &SampleRef {
                tick,
                world,
                owners,
            },
        )
    }
}

fn write_record(mut writer: impl Write, record: &impl Serialize) -> Result<()> {
    serde_json::to_writer(&mut writer, record)?;
    writer.write_all(b"\n")?;
    // 대전이 도중에 종료되어도 마지막으로 적용한 프레임까지 보존한다.
    writer.flush()?;
    Ok(())
}

struct Trace {
    header: Header,
    samples: Vec<Sample>,
}

impl Trace {
    fn read(reader: impl BufRead) -> Result<Self> {
        let mut lines = reader.lines();
        let header: Header = serde_json::from_str(&lines.next().context("missing trace header")??)
            .context("invalid trace header")?;
        ensure!(
            header.version == TRACE_VERSION,
            "unsupported JOL state trace version {}",
            header.version
        );
        let mut samples = Vec::with_capacity(lines.len());
        for (index, line) in lines.enumerate() {
            let sample: Sample = serde_json::from_str(&line?)
                .with_context(|| format!("invalid state trace sample on line {}", index + 2))?;
            ensure!(
                usize::try_from(sample.tick)? == index,
                "state trace expected frame {index}, found {}",
                sample.tick
            );
            ensure!(
                !sample.owners.is_empty(),
                "state trace has no owner digests at frame {index}"
            );
            samples.push(sample);
        }
        ensure!(!samples.is_empty(), "state trace has no initial frame");
        Ok(Self { header, samples })
    }

    fn open(path: &Path) -> Result<Self> {
        let read = || Self::read(BufReader::new(File::open(path)?));
        read().with_context(|| format!("reading JOL state trace {}", path.display()))
    }
}

fn compare(first: &Trace, second: &Trace) -> Result<usize> {
    ensure!(
        first.header == second.header,
        "state traces describe different match contracts"
    );
    for (a, b) in first.samples.iter().zip(&second.samples) {
        ensure!(
            a.owners.keys().eq(b.owners.keys()),
            "state trace owner sets differ at frame {}",
            a.tick
        );
        if a.world == b.world && a.owners == b.owners {
            continue;
        }
        let owners: Vec<_> = a
            .owners
            .iter()
            .zip(&b.owners)
            .filter_map(|((owner, a), (_, b))| {
                (*a != *b && owner != AGGREGATE_OWNER).then_some(owner.as_str())
            })
            .collect();
        let detail = if owners.is_empty() {
            "no individual subsystem identified".into()
        } else {
            owners.join(", ")
        };
        bail!(
            "first state difference at frame {} (world {:016x} / {:016x}), differing subsystems: {detail}",
            a.tick,
            a.world,
            b.world
        );
    }
    ensure!(
        first.samples.len() == second.samples.len(),
        "state traces agree through frame {}, where the shorter trace ends",
        first.samples.len().min(second.samples.len()) - 1
    );
    Ok(first.samples.len() - 1)
}

pub(super) fn compare_files(first: &Path, second: &Path) -> Result<usize> {
    compare(&Trace::open(first)?, &Trace::open(second)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jimao_jol_protocol::Content;

    fn trace(last: Tick, divergence: Option<Tick>) -> Trace {
        let header = Header {
            version: TRACE_VERSION,
            protocol: VERSION,
            match_id: 10,
            settings: Settings {
                map: "Fixture.mmx".into(),
                content: Content {
                    simulation: [1; 32],
                    map: [2; 32],
                    effective_map: [3; 32],
                    terrain: [4; 32],
                    rules: 5,
                    team_ai: [6; 32],
                    extensions: [7; 32],
                },
                slots: 2,
                seed: 77,
                tick_ms: 33,
                input_delay: 2,
                max_lead: 4,
            },
            seats: vec![(0, 1), (1, 2)],
        };
        let samples = (0..=last)
            .map(|tick| {
                let world =
                    u64::from(tick) + u64::from(divergence.is_some_and(|first| tick >= first));
                Sample {
                    tick,
                    world,
                    owners: BTreeMap::from([
                        (AGGREGATE_OWNER.into(), world),
                        ("scenario_rng".into(), world),
                        ("entities".into(), 0),
                    ]),
                }
            })
            .collect();
        Trace { header, samples }
    }

    #[test]
    fn identifies_first_divergent_frame_and_specific_owner_before_incomplete_tail() {
        let error = compare(&trace(64, None), &trace(32, Some(19)))
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("first state difference at frame 19"),
            "{error}"
        );
        assert!(
            error.ends_with("differing subsystems: scenario_rng"),
            "{error}"
        );
    }

    #[test]
    fn distinguishes_matching_complete_trace_from_matching_prefix() {
        assert_eq!(compare(&trace(4, None), &trace(4, None)).unwrap(), 4);
        let error = compare(&trace(4, None), &trace(2, None))
            .unwrap_err()
            .to_string();
        assert!(error.contains("agree through frame 2"), "{error}");
    }

    #[test]
    fn reports_world_only_difference_at_initial_frame_without_a_subsystem_claim() {
        let mut other = trace(2, None);
        other.samples[0].world = u64::MAX;
        let error = compare(&trace(2, None), &other).unwrap_err().to_string();
        assert!(
            error.contains("first state difference at frame 0"),
            "{error}"
        );
        assert!(
            error.ends_with("no individual subsystem identified"),
            "{error}"
        );
    }

    #[test]
    fn requires_matching_contract_and_contiguous_frames() {
        let base = trace(2, None);
        let mut other = trace(2, None);
        other.header.settings.seed = 78;
        assert!(
            compare(&base, &other)
                .unwrap_err()
                .to_string()
                .contains("different match contracts")
        );

        let mut bytes = Vec::new();
        write_record(&mut bytes, &base.header).unwrap();
        write_record(&mut bytes, &base.samples[0]).unwrap();
        write_record(&mut bytes, &base.samples[2]).unwrap();
        let error = Trace::read(bytes.as_slice()).err().unwrap().to_string();
        assert!(error.contains("expected frame 1, found 2"), "{error}");
    }
}

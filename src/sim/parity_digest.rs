use crate::sim::entity_store::EntityStore;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

const SUBCELL_UNITS_PER_CELL: i32 = crate::util::lepton::LEPTONS_PER_CELL_I32;

const FNV1A64_OFFSET_BASIS: u64 = crate::util::fnv::FNV1A64_OFFSET_BASIS;
const FNV1A64_PRIME: u64 = crate::util::fnv::FNV1A64_PRIME;

fn fnv1a64_fold_i32(hash: u64, value: i32) -> u64 {
    let mut result = hash;
    for byte in value.to_le_bytes() {
        result ^= u64::from(byte);
        result = result.wrapping_mul(FNV1A64_PRIME);
    }
    result
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ParityDigest {
    pub tick: u64,
    pub entity_count: u32,
    pub house_count: u32,

    pub house_credits: Vec<i32>,
    pub rng_index_a: i32,
    pub rng_index_b: i32,

    pub entity_state_hash: u64,

    pub scenario_rng_index_a: i32,
    pub scenario_rng_index_b: i32,
}

fn absolute_axis(cell: u16, offset: crate::util::fixed_math::SimFixed) -> i32 {
    i32::from(cell) * SUBCELL_UNITS_PER_CELL + offset.to_num::<i32>()
}

impl ParityDigest {

    pub fn capture(
        tick: u64,
        entities: &EntityStore,
        houses: &crate::sim::houses::Houses,
        rng_index_a: i32,
        rng_index_b: i32,
        scenario_rng_index_a: i32,
        scenario_rng_index_b: i32,
    ) -> Self {
        let mut entity_state_hash = FNV1A64_OFFSET_BASIS;
        let mut entity_count: u32 = 0;
        for entity in entities.values_sorted() {
            entity_state_hash = fnv1a64_fold_i32(entity_state_hash, entity.health.current());
            entity_state_hash = fnv1a64_fold_i32(
                entity_state_hash,
                absolute_axis(entity.position.rx(), entity.position.sub_x()),
            );
            entity_state_hash = fnv1a64_fold_i32(
                entity_state_hash,
                absolute_axis(entity.position.ry(), entity.position.sub_y()),
            );
            entity_count += 1;
        }

        let house_credits: Vec<i32> = houses
            .values()
            .map(|house| house.economy().credits())
            .collect();

        Self {
            tick,
            entity_count,
            house_count: house_credits.len() as u32,
            house_credits,
            rng_index_a,
            rng_index_b,
            entity_state_hash,
            scenario_rng_index_a,
            scenario_rng_index_b,
        }
    }

    pub fn to_json_line(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }
}

pub const PARITY_DIGEST_PATH_ENV: &str = "JIMAO_PARITY_DIGEST";

pub struct ParityDigestSink {
    writer: BufWriter<File>,
    path: PathBuf,
    written: u64,
}

impl ParityDigestSink {

    pub fn from_env() -> std::io::Result<Option<Self>> {
        match std::env::var(PARITY_DIGEST_PATH_ENV) {
            Ok(path) if !path.trim().is_empty() => Self::create(Path::new(path.trim())).map(Some),
            _ => Ok(None),
        }
    }

    pub fn create(path: &Path) -> std::io::Result<Self> {
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent)?;
        }
        Ok(Self {
            writer: BufWriter::new(File::create(path)?),
            path: path.to_path_buf(),
            written: 0,
        })
    }

    pub fn write(&mut self, digest: &ParityDigest) -> std::io::Result<()> {
        let line = digest
            .to_json_line()
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
        self.writer.write_all(line.as_bytes())?;
        self.writer.write_all(b"\n")?;
        self.writer.flush()?;
        self.written += 1;
        Ok(())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn written(&self) -> u64 {
        self.written
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;

    fn empty_digest() -> ParityDigest {
        ParityDigest::capture(
            0,
            &EntityStore::new(),
            &crate::sim::houses::Houses::default(),
            0,
            0,
            0,
            0,
        )
    }

    #[test]
    fn sink_writes_one_contiguous_json_line_per_tick() {

        let path =
            std::env::temp_dir().join(format!("jimao-parity-sink-{}.jsonl", std::process::id()));
        let _ = std::fs::remove_file(&path);

        let mut sink = ParityDigestSink::create(&path).expect("sink opens");
        for tick in 0..3u64 {
            let mut digest = empty_digest();
            digest.tick = tick;
            digest.house_credits = vec![1000 - tick as i32];
            digest.house_count = 1;
            sink.write(&digest).expect("write succeeds");
        }
        assert_eq!(sink.written(), 3);
        assert_eq!(sink.path(), path.as_path());

        let contents = std::fs::read_to_string(&path).expect("file is readable");
        let lines: Vec<&str> = contents.lines().collect();
        assert_eq!(lines.len(), 3, "one line per tick");
        for (expected_tick, line) in lines.iter().enumerate() {
            let parsed: ParityDigest = serde_json::from_str(line).expect("each line parses");
            assert_eq!(parsed.tick, expected_tick as u64);
            assert_eq!(parsed.house_credits, vec![1000 - expected_tick as i32]);
        }
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn absolute_axis_matches_the_shared_sub_cell_convention() {
        use crate::util::fixed_math::SimFixed;

        assert_eq!(absolute_axis(0, SimFixed::from_num(128)), 128);
        assert_eq!(absolute_axis(1, SimFixed::from_num(128)), 384);
        assert_eq!(absolute_axis(10, SimFixed::from_num(0)), 2560);

        assert_eq!(absolute_axis(2, SimFixed::from_num(0.75)), 512);
    }
}

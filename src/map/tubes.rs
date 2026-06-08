#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use crate::map::tube_facts::TubeFact;
use crate::rules::ini_parser::IniFile;
use crate::rules::ini_value::{crt_atoi, strtok};

const MIN_TUBE_FIELDS: usize = 5;

const TUBE_ROW_CAPACITY: usize = 0x200;

const NATIVE_PATH_LOOP_ITERATIONS: usize = 100;
const TUBE_PATH_SENTINEL: i32 = -1;

#[derive(Debug)]
pub(crate) struct RawTubeRecord {
    source_entry_ordinal: usize,
    value: String,
}

#[derive(Debug, Default)]
pub(crate) struct RawTubeSection {
    records: Vec<RawTubeRecord>,
}

impl RawTubeSection {
    pub(crate) fn from_ini(ini: &IniFile) -> Self {
        let Some(section) = ini.section("Tubes") else {
            return Self::default();
        };
        let records = section
            .keys()
            .enumerate()
            .map(|(source_entry_ordinal, key)| RawTubeRecord {
                source_entry_ordinal,
                value: section.read_string(key, "", TUBE_ROW_CAPACITY),
            })
            .collect();
        Self { records }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TubeNativeInit {
    pub source_entry_ordinal: usize,
    pub native_unique_id: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConstructedMapTube {
    pub fact: TubeFact,
    pub native_init: TubeNativeInit,
}

#[derive(Clone, Debug, Default)]
pub struct NativeMapTubeReceipt {
    pub entries: Vec<ConstructedMapTube>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct NativeMapTubes {
    state: NativeMapTubesState,
}

#[derive(Clone, Debug, Default)]
enum NativeMapTubesState {
    #[default]
    Unconstructed,
    Pending(NativeMapTubeReceipt),
    Bound,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NativeMapTubesTakeError {
    NotConstructed,
    AlreadyBound,
}

impl NativeMapTubes {
    pub(crate) fn is_unconstructed(&self) -> bool {
        matches!(self.state, NativeMapTubesState::Unconstructed)
    }

    pub(crate) fn install_receipt(&mut self) -> &mut NativeMapTubeReceipt {
        assert!(self.is_unconstructed(), "one [Tubes] receipt per map read");
        self.state = NativeMapTubesState::Pending(NativeMapTubeReceipt::default());
        let NativeMapTubesState::Pending(receipt) = &mut self.state else {
            unreachable!("fresh Tube receipt was installed immediately above")
        };
        receipt
    }

    pub(crate) fn take_receipt(&mut self) -> Result<NativeMapTubeReceipt, NativeMapTubesTakeError> {
        match std::mem::replace(&mut self.state, NativeMapTubesState::Bound) {
            NativeMapTubesState::Pending(receipt) => Ok(receipt),
            NativeMapTubesState::Bound => Err(NativeMapTubesTakeError::AlreadyBound),
            NativeMapTubesState::Unconstructed => {
                self.state = NativeMapTubesState::Unconstructed;
                Err(NativeMapTubesTakeError::NotConstructed)
            }
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn as_ref(&self) -> Option<&NativeMapTubeReceipt> {
        match &self.state {
            NativeMapTubesState::Pending(receipt) => Some(receipt),
            NativeMapTubesState::Unconstructed | NativeMapTubesState::Bound => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AllocatedTubeParseError {
    #[error("row has {actual} fields; at least {minimum} are required before the path")]
    MissingFixedFields { actual: usize, minimum: usize },
    #[error("path runs out of fields before -1 or the native 100-iteration bound")]
    PathRunsOutBeforeNativeStop,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum TubeConstructionError {
    #[error("[Tubes] source row {ordinal} allocation returned null before native ID assignment")]
    AllocationNull { ordinal: usize },
    #[error("[Tubes] source row {ordinal} failed after native ID {native_unique_id}: {error}")]
    AllocatedRowMalformed {
        ordinal: usize,
        native_unique_id: i32,
        error: AllocatedTubeParseError,
    },
}

pub(crate) fn construct_raw_tube_section(
    section: RawTubeSection,
    receipt: &mut NativeMapTubeReceipt,
    allocate: &mut dyn FnMut(usize) -> bool,
    assign_native_id: &mut dyn FnMut() -> i32,
) -> Result<(), TubeConstructionError> {
    for record in section.records {
        let RawTubeRecord {
            source_entry_ordinal,
            value,
        } = record;
        if !allocate(source_entry_ordinal) {
            return Err(TubeConstructionError::AllocationNull {
                ordinal: source_entry_ordinal,
            });
        }
        let native_unique_id = assign_native_id();
        let fact = parse_allocated_tube_entry(&value).map_err(|error| {
            TubeConstructionError::AllocatedRowMalformed {
                ordinal: source_entry_ordinal,
                native_unique_id,
                error,
            }
        })?;
        receipt.entries.push(ConstructedMapTube {
            fact,
            native_init: TubeNativeInit {
                source_entry_ordinal,
                native_unique_id,
            },
        });
    }
    Ok(())
}

fn parse_allocated_tube_entry(value: &str) -> Result<TubeFact, AllocatedTubeParseError> {
    let fields: Vec<&str> = strtok(value, &[',']).collect();
    if fields.len() < MIN_TUBE_FIELDS {
        return Err(AllocatedTubeParseError::MissingFixedFields {
            actual: fields.len(),
            minimum: MIN_TUBE_FIELDS,
        });
    }

    let entry = (crt_atoi(fields[0]) as u16, crt_atoi(fields[1]) as u16);
    let direction = crt_atoi(fields[2]);
    let exit = (crt_atoi(fields[3]) as u16, crt_atoi(fields[4]) as u16);

    let mut path_steps = Vec::new();
    let mut terminated = false;
    for (slot, raw) in fields.iter().skip(MIN_TUBE_FIELDS).enumerate() {
        let step = crt_atoi(raw);
        if step == TUBE_PATH_SENTINEL {
            terminated = true;
            break;
        }
        if slot + 1 == NATIVE_PATH_LOOP_ITERATIONS {

            terminated = true;
            break;
        }
        path_steps.push(step);
    }
    if !terminated {

        return Err(AllocatedTubeParseError::PathRunsOutBeforeNativeStop);
    }

    Ok(TubeFact::explicit(entry, exit, direction, path_steps))
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;

    #[test]
    fn gsi_04_15_over_long_path_truncates_to_the_native_loop_bound() {
        let mut value = String::from("0,0,2,100,0");
        for _ in 0..105 {
            value.push_str(",2");
        }
        let tube = parse_allocated_tube_entry(&value).expect("gamemd keeps the row");

        assert_eq!(tube.path_len(), 99);
        assert_eq!(tube.entry, (0, 0));
        assert_eq!(tube.exit, (100, 0));
    }

    #[test]
    fn gsi_04_15_sentinel_on_the_final_native_slot_yields_99_steps() {
        let mut value = String::from("0,0,2,100,0");
        for _ in 0..99 {
            value.push_str(",2");
        }
        value.push_str(",-1,7,7");

        assert_eq!(parse_allocated_tube_entry(&value).unwrap().path_len(), 99);
    }

    #[test]
    fn gsi_04_15_raw_atoi_values_and_low16_coordinates_are_preserved() {
        let tube = parse_allocated_tube_entry("-1,65537,9tail,4,2,10,-2,15,-1,6").unwrap();

        assert_eq!(tube.entry, (u16::MAX, 1));
        assert_eq!(tube.direction, 9);
        assert_eq!(tube.path_steps, vec![10, -2, 15]);
    }

    #[test]
    fn gsi_04_15_missing_path_sentinel_is_rejected_safely() {
        assert_eq!(
            parse_allocated_tube_entry("1,2,2,4,2,2,2"),
            Err(AllocatedTubeParseError::PathRunsOutBeforeNativeStop)
        );
    }

}

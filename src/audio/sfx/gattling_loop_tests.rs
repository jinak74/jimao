use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::rng::{MainRng, SimRng, trace_draws};
use serde_json::{Value, json};
use std::fmt::Write;
use std::sync::{Mutex, OnceLock};

fn main_hex<'a>(row: &'a Value, state: &Value) -> &'a str {
    row["complete_rng_states"][state["rng"]["main"].as_str().unwrap()]["bytes"]
        .as_str()
        .unwrap()
}

fn assert_main(actual: String, row: &Value, state: &Value, label: &str) {
    assert_eq!(
        actual,
        main_hex(row, state),
        "{}: {label}: complete Main object",
        row["name"]
    );
}

fn registry(reader: &Value) -> SoundRegistry {
    let mut sections = reader["inherited"]["sound_sections"].clone();
    for (name, values) in reader["sound_sections"].as_object().unwrap() {
        let section = sections
            .as_object_mut()
            .unwrap()
            .entry(name.clone())
            .or_insert_with(|| json!({}));
        section
            .as_object_mut()
            .unwrap()
            .extend(values.as_object().unwrap().clone());
    }
    let mut text = String::new();
    for (name, values) in sections.as_object().unwrap() {
        writeln!(text, "[{name}]").unwrap();
        for (key, value) in values.as_object().unwrap() {
            writeln!(text, "{key}={}", value.as_str().unwrap()).unwrap();
        }
    }
    SoundRegistry::from_ini(&IniFile::from_str(&text))
}

fn assert_reader(registry: &SoundRegistry, reader: &Value) {
    for sound in reader["sounds"]
        .as_array()
        .unwrap()
        .iter()
        .chain(reader["inherited"]["sounds"].as_array().unwrap())
    {
        let entry = registry.get(sound["name"].as_str().unwrap()).unwrap();
        let fields = &sound["fields"];
        for (name, actual) in [
            ("control", i64::from(entry.control)),
            ("type", i64::from(entry.type_flags)),
            ("limit", i64::from(entry.limit)),
            ("priority", i64::from(entry.priority)),
            ("delay_low", i64::from(entry.delay_ms.0)),
            ("delay_high", i64::from(entry.delay_ms.1)),
            ("fshift_low", i64::from(entry.fshift.0)),
            ("fshift_high", i64::from(entry.fshift.1)),
            ("vshift", i64::from(entry.vshift)),
            ("sample_count", entry.sounds.len() as i64),
        ] {
            assert_eq!(
                actual,
                fields[name].as_i64().unwrap(),
                "{} {name}",
                entry.id
            );
        }
        assert_eq!(
            i64::from(entry.volume_linear) << 16,
            fields["volume_fixed16"].as_i64().unwrap(),
            "{} volume",
            entry.id
        );
        for (name, actual) in [
            ("attack", entry.attack),
            ("decay", entry.decay),
            ("loop", entry.loop_count),
            ("range", entry.range),
        ] {
            if let Some(expected) = fields[name].as_i64() {
                assert_eq!(i64::from(actual), expected, "{} {name}", entry.id);
            }
        }
    }
}

fn bytes_from_hex(hex: &str) -> Vec<u8> {
    assert_eq!(hex.len() % 2, 0);
    (0..hex.len())
        .step_by(2)
        .map(|offset| u8::from_str_radix(&hex[offset..offset + 2], 16).unwrap())
        .collect()
}

fn mono_bytes(samples: impl Iterator<Item = f32>) -> Vec<u8> {
    let samples: Vec<_> = samples.collect();
    assert_eq!(samples.len() % 2, 0);
    samples
        .as_chunks::<2>()
        .0
        .iter()
        .flat_map(|pair| {
            assert_eq!(pair[0].to_bits(), pair[1].to_bits(), "mono upmix");
            let scaled = pair[0] * 32768.0;
            let value = scaled as i16;
            assert_eq!(scaled, f32::from(value), "lossless PCM representation");
            value.to_le_bytes()
        })
        .collect()
}

struct DrawObserver {
    main: Arc<MainRng>,
    requests: Arc<Mutex<Vec<Value>>>,
    draws: PlaybackDraws,
}

fn apply_native_stage_report(
    row: &Value,
    boundary: &Value,
    reader: &Value,
    observer: &DrawObserver,
) {
    use crate::rules::gattling_type::GattlingStages;
    use crate::sim::combat::gattling::GattlingState;

    let before = &boundary["before"]["gattling"];
    let after = &boundary["after"]["gattling"];
    let fields: Vec<i32> = reader["layers"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .find_map(|layer| layer["thresholds_rates"].as_array())
        .unwrap()
        .iter()
        .map(|field| field.as_i64().unwrap() as i32)
        .collect();
    let table = GattlingStages::from_fields(
        fields[0],
        fields[1..7].try_into().unwrap(),
        fields[7..13].try_into().unwrap(),
        fields[13],
        fields[14],
    );
    let mut state = GattlingState::from_fields(
        before["stage"].as_i64().unwrap() as i32,
        before["value"].as_i64().unwrap() as i32,
        before["latch"].as_i64().unwrap() != 0,
    );
    let label = boundary["label"].as_str().unwrap();
    let call = row["ordered_calls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|call| call["phase"] == label && call["kind"] == "GattlingIncrease")
        .unwrap();
    let request = boundary["requests"].as_array().unwrap();
    assert_eq!(request.len(), 1, "one original stage report draw");
    let request = &request[0];
    assert_eq!(request["entry"], 0x65c780_u64);
    assert_eq!(request["site"], 0x70dfc6_u64);
    assert_eq!(request["this"], 0x886b88_u64);
    assert!(request["args"].as_array().unwrap().is_empty());

    let reports = reader["weapons"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .find(|weapon| weapon["weapon"] == "AGGattling2")
        .unwrap()["reports"]
        .as_array()
        .unwrap();
    let veterancy = u32::from_le_bytes(
        bytes_from_hex(before["veterancy_hex"].as_str().unwrap())
            .try_into()
            .unwrap(),
    );
    let elite = crate::sim::combat::veterancy::rank_of(
        crate::util::native_x87::NativeF32Bits::from_bits(veterancy),
    ) == crate::sim::combat::veterancy::VeterancyRank::Elite;
    assert!(!elite, "recorded stock stage1 base weapon prerequisite");
    let retained = observer.main.draws();
    let effects = state.increase(
        &table,
        elite,
        call["args"][0].as_i64().unwrap() as i32,
        None,
        |index| {
            assert_eq!(index, 2, "original stage1 ground weapon slot");
            Some(reports.len() as i32)
        },
        || {},
        || {
            assert_eq!(observer.main.native_state_hex(), request["state_before"]);
            let word = retained.next_u32();
            assert_eq!(u64::from(word), request["result"].as_u64().unwrap());
            assert_eq!(observer.main.native_state_hex(), request["state_after"]);
            word
        },
    );
    assert!(effects.stage_up);
    assert_eq!(i64::from(state.stage()), after["stage"].as_i64().unwrap());
    assert_eq!(i64::from(state.value()), after["value"].as_i64().unwrap());
    assert_eq!(state.report_latch(), after["latch"].as_i64().unwrap() != 0);
    let report = effects.report.unwrap();
    let play = row["ordered_calls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|call| call["phase"] == label && call["kind"] == "PlayAtPosition")
        .unwrap();
    assert_eq!(reports[report.item as usize], play["this"]);
    assert_eq!(report.weapon_index, 2);
}

struct HeadlessOutput {
    source: RingSource,
    control: PlaybackControl,
    backend: u64,

    compact_slots: BTreeMap<usize, usize>,
    names: Vec<String>,
    start_cell: Option<StartCell>,
}

struct StartCell {
    cell: MainRng,
    after_start: String,
}

impl Drop for StartCell {

    fn drop(&mut self) {
        if !std::thread::panicking() {
            assert_eq!(
                self.cell.checkpoint().native_state_hex(),
                self.after_start,
                "the retained ring drew Main after its start"
            );
        }
    }
}

fn recorded_boundary<'a>(row: &'a Value, label: &str) -> &'a Value {
    row["boundaries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|boundary| boundary["label"] == label)
        .unwrap()
}

fn native_gattling_sound_facts(row: &Value, boundary: &Value) -> Vec<&'static str> {
    row["ordered_calls"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|call| call["phase"] == boundary["label"])
        .filter_map(|call| match call["kind"].as_str() {

            Some("HandleStopClear")
                if matches!(call["return_pc"].as_u64(), Some(0x70df79 | 0x70dfa1)) =>
            {
                Some("stop")
            }
            Some("HandleRelease") if call["return_pc"] == 0x70e013_u64 => Some("release"),
            Some("PlayAtPosition") if call["return_pc"] == 0x70dfe2_u64 => Some("loop"),
            _ => None,
        })
        .collect()
}

struct RecordingBoundary<'a> {
    delivered: std::cell::Cell<usize>,
    calls: std::cell::Cell<usize>,
    source: std::cell::RefCell<HeadlessOutput>,
    owner: u64,
    entity: u64,
    boundary: &'a Value,
    release: bool,
}

struct OneShotService<'a> {
    entry: &'a SoundEntry,
    main: &'a MainRng,
    draws: PlaybackDraws,
    pending: Option<PendingPlayback>,
    output: Option<HeadlessOutput>,
    compact_slots: BTreeMap<usize, usize>,
    preparations: Vec<Value>,
    observation: Option<playback::PlaybackObservation>,
    delivered: Vec<f32>,
    stops: usize,
}

impl OneShotService<'_> {
    fn pull_quarter(&mut self) -> usize {
        let output = self.output.as_mut().unwrap();
        let quarter = output.source.native_snapshot()["quarter_samples"]
            .as_u64()
            .unwrap() as usize;
        let pcm: Vec<_> = output.source.by_ref().take(quarter).collect();
        let count = pcm.len();
        self.delivered.extend(pcm);
        count
    }
}

#[test]
fn initial_positional_loop_preserves_native_attack_admission() {
    let Some(definitions) = crate::rules::retail_ini_fixture::retail_audio_definitions() else {
        return;
    };
    let Some(mut player) = SfxPlayer::new() else {
        return;
    };
    let registry = definitions.sounds();
    assert!(player.play_animation_sound_spatial(
        79_u64,
        "GattlingGunAttackLoop1",
        SpatialGain::CENTRED_FULL,
        registry,
    ));
    let event = player
        .arbiter
        .validate_loop_handle(HandleOwner::Positional(79));
    assert!(event.is_some());
    assert!(player.arbiter.plays_attack_sample(event.unwrap()));
    player.stop_all();
}

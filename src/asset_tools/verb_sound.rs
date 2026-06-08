use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::asset_tools::report::{ErrorReport, SoundEntry, SoundReport};
use crate::asset_tools::sanitise_name;
use crate::assets::asset_manager::{
    AssetManager, AssetResolutionRef, AudioIndexSources, LoadedAudioIndex, load_audio_index_pair,
};
use crate::assets::audio_bag::{AudioBagEntry, AudioIndex, BagAudio, decode_bag_audio};
use crate::assets::mix_hash::mix_hash;

const BAG_IDX_ENTRY: &str = "audio.idx";
const BAG_DATA_ENTRY: &str = "audio.bag";

const BAG_STRIPPED_EXTENSIONS: [&str; 3] = [".MIX", ".IDX", ".BAG"];

const NO_BAG_IDENTITY: &str = "none";

const NO_BAG_HINT: &str = "AUDIOMD.MIX and AUDIO.MIX carry audio.idx/audio.bag; pass `--bag audiomd` \
                           or `--bag audio` to name one, and `asset archives` lists what is \
                           actually mounted";

pub const DEFAULT_LIMIT: usize = 100;

const DEFAULT_OUT_ROOT: &str = "target/asset";

const SOUND_SUBDIR: &str = "sound";

const FALLBACK_FILE_NAME: &str = "sound";

const PREFIX_HINT_CHARS: usize = 3;

const WAV_HEADER_SIZE: usize = 44;

const WAV_RIFF_PRELUDE: u32 = 36;

const WAV_FMT_CHUNK_SIZE: u32 = 16;

const WAV_FORMAT_PCM: u16 = 1;
const WAV_BITS_PER_SAMPLE: u16 = 16;
const WAV_BYTES_PER_SAMPLE: usize = 2;

const MAX_WAV_DATA_BYTES: usize = (u32::MAX - WAV_RIFF_PRELUDE) as usize;

const MILLIS_PER_SECOND: u64 = 1000;

#[derive(Debug, Clone)]
pub struct SoundOptions {

    pub bag: Option<String>,

    pub prefix: Option<String>,

    pub limit: usize,

    pub offset: usize,

    pub wav: bool,

    pub out: PathBuf,
}

impl Default for SoundOptions {
    fn default() -> Self {
        Self {
            bag: None,
            prefix: None,
            limit: DEFAULT_LIMIT,
            offset: 0,
            wav: false,
            out: PathBuf::from(DEFAULT_OUT_ROOT),
        }
    }
}

struct OpenBag {
    index: AudioIndex,

    identity: String,
    sources: AudioIndexSources,
    additional_sources: Vec<AudioIndexSources>,
}

pub fn sound(
    asset_manager: &AssetManager,
    name: &str,
    opts: &SoundOptions,
) -> Result<SoundReport, ErrorReport> {
    let (bag, mut warnings) = open_bag(asset_manager, opts);
    let Some(bag) = bag else {
        return Err(ErrorReport {
            error: format!("no audio bag could be opened, so {name} cannot be looked up"),
            hint: Some(open_failure_hint(&warnings)),
        });
    };
    let Some((entry, data)) = bag.index.get(name) else {
        return Err(ErrorReport {
            error: format!("no bag entry named {name}"),
            hint: Some(format!(
                "`asset bag-ls --prefix {}` lists neighbouring names; use --bag for an explicit diagnostic override",
                prefix_hint(name)
            )),
        });
    };
    let entry_count = bag.index.len();
    let mut row = metadata_row(entry);
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    let decoded = decode_bag_audio(entry, data);
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    let decoded = decode_bag_audio(entry, &data);
    match decoded {
        Some(audio) => {
            row.decoded_samples = Some(audio.samples_i16.len());
            row.duration_ms =
                duration_ms(audio.samples_i16.len(), audio.channels, audio.sample_rate);
            if row.duration_ms.is_none() {
                warnings.push(format!(
                    "{} declares a sample rate of {} Hz, so its duration is unknown",
                    entry.name, audio.sample_rate
                ));
            }
            if opts.wav {
                match write_wav(&opts.out, &entry.name, &audio) {
                    Ok(path) => row.wav = Some(path),
                    Err(message) => warnings.push(message),
                }
            }
        }
        None => {
            warnings.push(format!(
                "{} ({} bytes, flags {:#04x}) could not be decoded; the index header above is \
                 still exact",
                entry.name, entry.size, entry.flags
            ));
            if opts.wav {
                warnings.push(format!(
                    "no .wav written for {} because the decode produced no samples",
                    entry.name
                ));
            }
        }
    }

    Ok(SoundReport {
        bag: bag.identity,
        sources: Some(bag.sources),
        additional_sources: bag.additional_sources,
        entry_count,
        matched: 1,
        shown: 1,
        entries: vec![row],
        warnings,
    })
}

pub fn bag_ls(
    asset_manager: &AssetManager,
    opts: &SoundOptions,
) -> Result<SoundReport, ErrorReport> {
    let (bag, mut warnings) = open_bag(asset_manager, opts);
    let Some(bag) = bag else {
        warnings.push(format!(
            "no audio bag could be opened, so nothing is listed — {NO_BAG_HINT}"
        ));
        return Ok(SoundReport {
            bag: NO_BAG_IDENTITY.to_string(),
            sources: None,
            additional_sources: Vec::new(),
            entry_count: 0,
            matched: 0,
            shown: 0,
            entries: Vec::new(),
            warnings,
        });
    };

    let (reachable, hidden) = dedupe_by_name(bag.index.entries().iter());
    if hidden > 0 {
        warnings.push(format!(
            "{hidden} duplicate index name(s) omitted from this listing"
        ));
    }

    let prefix_upper = opts.prefix.as_ref().map(|text| text.to_ascii_uppercase());
    let matched = filter_by_prefix(&reachable, prefix_upper.as_deref());
    if matched.is_empty() && prefix_upper.is_some() {
        warnings.push(format!(
            "no entry starts with \"{}\"; run `asset bag-ls` without --prefix to see what the \
             bag holds",
            opts.prefix.as_deref().unwrap_or_default()
        ));
    }
    if opts.limit == 0 {
        warnings.push("--limit 0 shows no rows; pass a positive page size".to_string());
    } else if opts.offset >= matched.len() && !matched.is_empty() {
        warnings.push(format!(
            "--offset {} skips past all {} matching entries",
            opts.offset,
            matched.len()
        ));
    }

    let rows = page(&matched, opts.offset, opts.limit);
    Ok(SoundReport {
        bag: bag.identity,
        sources: Some(bag.sources),
        additional_sources: bag.additional_sources,
        entry_count: reachable.len(),
        matched: matched.len(),
        shown: rows.len(),
        entries: rows.into_iter().map(metadata_row).collect(),
        warnings,
    })
}

fn open_bag(asset_manager: &AssetManager, opts: &SoundOptions) -> (Option<OpenBag>, Vec<String>) {
    let mut warnings = Vec::new();
    let Some(requested) = opts.bag.as_deref() else {
        return match asset_manager.load_audio_index() {
            Ok(Some(loaded)) => (Some(opened_pair(loaded)), warnings),
            Ok(None) => (
                None,
                vec![
                    if asset_manager.ships_ares() {
                        "startup Ares audio catalog has no valid pair"
                    } else {
                        "startup audio.idx/audio.bag pair is unavailable"
                    }
                    .to_owned(),
                ],
            ),
            Err(error) => (None, vec![error.to_string()]),
        };
    };
    let stem = stem_of(requested);
    if stem.is_empty() {
        return (
            None,
            vec![format!("--bag {requested:?} has no name part to open")],
        );
    }
    let archive_name = format!("{stem}.MIX");
    if let Some((source_archive, archive)) = asset_manager.archive_with_source(&archive_name) {
        match (
            archive.get_by_name(BAG_IDX_ENTRY),
            archive.get_by_name(BAG_DATA_ENTRY),
        ) {
            (Some(idx), Some(bag)) => {
                let idx = AssetResolutionRef {
                    bytes: idx,
                    source_archive,
                    entry_id: mix_hash(BAG_IDX_ENTRY),
                };
                let bag = AssetResolutionRef {
                    bytes: bag,
                    source_archive,
                    entry_id: mix_hash(BAG_DATA_ENTRY),
                };
                match load_audio_index_pair(idx, bag) {
                    Ok(loaded) => return (Some(opened_pair(loaded)), warnings),
                    Err(error) => warnings.push(error.to_string()),
                }
            }
            _ => warnings.push(format!(
                "{archive_name} has no complete audio.idx/audio.bag pair"
            )),
        }
    } else {
        warnings.push(format!("{archive_name} is not mounted"));
    }

    let idx_name = format!("{}.idx", stem.to_ascii_lowercase());
    let bag_name = format!("{}.bag", stem.to_ascii_lowercase());
    let (Some(idx), Some(bag)) = (
        crate::asset_tools::locate::locate(asset_manager, &idx_name),
        crate::asset_tools::locate::locate(asset_manager, &bag_name),
    ) else {
        return (None, warnings);
    };
    warnings.extend(idx.catalog_warning());
    warnings.extend(bag.catalog_warning());
    warnings.push(format!(
        "explicit diagnostic pair {idx_name}/{bag_name}; not the production startup pair"
    ));
    let result = load_audio_index_pair(
        AssetResolutionRef {
            bytes: idx.bytes,
            source_archive: &idx.source_archive,
            entry_id: idx.entry_id,
        },
        AssetResolutionRef {
            bytes: bag.bytes,
            source_archive: &bag.source_archive,
            entry_id: bag.entry_id,
        },
    );
    match result {
        Ok(loaded) => (Some(opened_pair(loaded)), warnings),
        Err(error) => {
            warnings.push(error.to_string());
            (None, warnings)
        }
    }
}

fn opened_pair(loaded: LoadedAudioIndex) -> OpenBag {
    let identity = format!(
        "IDX from {}; BAG from {}",
        loaded.sources.idx.source_archive, loaded.sources.bag.source_archive
    );
    let identity = if loaded.additional_sources.is_empty() {
        identity
    } else {
        format!(
            "{identity}; {} additional Ares BAG pair(s), see additional_sources",
            loaded.additional_sources.len()
        )
    };
    OpenBag {
        index: loaded.index,
        sources: loaded.sources,
        additional_sources: loaded.additional_sources,
        identity,
    }
}

fn open_failure_hint(warnings: &[String]) -> String {
    if warnings.is_empty() {
        NO_BAG_HINT.to_string()
    } else {
        format!("{} — {NO_BAG_HINT}", warnings.join("; "))
    }
}

fn stem_of(word: &str) -> String {
    let base = word
        .trim()
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_uppercase();
    for extension in BAG_STRIPPED_EXTENSIONS {
        if let Some(stem) = base.strip_suffix(extension) {
            return stem.to_string();
        }
    }
    base
}

fn dedupe_by_name<'a>(
    entries: impl Iterator<Item = &'a AudioBagEntry>,
) -> (Vec<&'a AudioBagEntry>, usize) {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut kept: Vec<&AudioBagEntry> = Vec::new();
    let mut hidden = 0usize;
    for entry in entries {
        if seen.insert(entry.name.as_str()) {
            kept.push(entry);
        } else {
            hidden += 1;
        }
    }
    (kept, hidden)
}

fn filter_by_prefix<'a>(
    entries: &[&'a AudioBagEntry],
    prefix_upper: Option<&str>,
) -> Vec<&'a AudioBagEntry> {
    let Some(prefix) = prefix_upper else {
        return entries.to_vec();
    };
    entries
        .iter()
        .copied()
        .filter(|entry| has_prefix(&entry.name, prefix))
        .collect()
}

fn has_prefix(name: &str, prefix_upper: &str) -> bool {
    let name = name.as_bytes();
    let prefix = prefix_upper.as_bytes();
    name.len() >= prefix.len() && name[..prefix.len()].eq_ignore_ascii_case(prefix)
}

fn page<'a>(entries: &[&'a AudioBagEntry], offset: usize, limit: usize) -> Vec<&'a AudioBagEntry> {
    entries.iter().copied().skip(offset).take(limit).collect()
}

fn metadata_row(entry: &AudioBagEntry) -> SoundEntry {
    SoundEntry {
        name: entry.name.clone(),
        offset: entry.offset,
        size: entry.size,
        sample_rate: entry.sample_rate,
        channels: entry.channels(),
        is_16bit: entry.is_16bit(),
        is_ima_adpcm: entry.is_ima_adpcm(),
        chunk_size: entry.chunk_size,
        decoded_samples: None,
        duration_ms: None,
        wav: None,
    }
}

fn duration_ms(sample_count: usize, channels: u16, sample_rate: u32) -> Option<u64> {
    if sample_rate == 0 {
        return None;
    }
    let frames = sample_count as u64 / u64::from(channels.max(1));
    Some(frames * MILLIS_PER_SECOND / u64::from(sample_rate))
}

fn write_wav(out: &Path, name: &str, audio: &BagAudio) -> Result<String, String> {
    if audio.sample_rate == 0 {
        return Err(format!(
            "no .wav written for {name}: the index declares a sample rate of 0 Hz, which no \
             player can interpret"
        ));
    }
    let Some(bytes) = wav_bytes(&audio.samples_i16, audio.channels, audio.sample_rate) else {
        return Err(format!(
            "no .wav written for {name}: {} decoded samples at {} Hz cannot be described by a \
             RIFF header",
            audio.samples_i16.len(),
            audio.sample_rate
        ));
    };

    let dir = sound_dir(out);
    std::fs::create_dir_all(&dir).map_err(|err| {
        format!(
            "could not create {}: {err} — pass a writable `--out` root",
            dir.display()
        )
    })?;
    let path = dir.join(format!("{}.wav", sanitise_name(name, FALLBACK_FILE_NAME)));
    std::fs::write(&path, bytes).map_err(|err| {
        format!(
            "could not write {}: {err} — pass a writable `--out` root",
            path.display()
        )
    })?;
    Ok(path.display().to_string())
}

fn wav_bytes(samples: &[i16], channels: u16, sample_rate: u32) -> Option<Vec<u8>> {
    let channels = channels.max(1);
    let data_len = samples.len().checked_mul(WAV_BYTES_PER_SAMPLE)?;
    if data_len > MAX_WAV_DATA_BYTES {
        return None;
    }
    let block_align = channels.checked_mul(WAV_BITS_PER_SAMPLE / 8)?;
    let byte_rate = sample_rate.checked_mul(u32::from(block_align))?;
    let data_len_u32 = data_len as u32;

    let mut out = Vec::with_capacity(WAV_HEADER_SIZE + data_len);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(WAV_RIFF_PRELUDE + data_len_u32).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&WAV_FMT_CHUNK_SIZE.to_le_bytes());
    out.extend_from_slice(&WAV_FORMAT_PCM.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&WAV_BITS_PER_SAMPLE.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len_u32.to_le_bytes());
    for sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    Some(out)
}

fn sound_dir(out: &Path) -> PathBuf {
    let root = std::path::absolute(out).unwrap_or_else(|_| out.to_path_buf());
    root.join(SOUND_SUBDIR)
}

fn prefix_hint(name: &str) -> String {
    let hint: String = name
        .chars()
        .take(PREFIX_HINT_CHARS)
        .collect::<String>()
        .to_ascii_uppercase();
    if hint.is_empty() {
        FALLBACK_FILE_NAME.to_ascii_uppercase()
    } else {
        hint
    }
}

#[cfg(all(test, tests_asset_tools))]
mod tests {
    use super::*;

    fn entry(name: &str, offset: u32, flags: u32) -> AudioBagEntry {
        AudioBagEntry {
            name: name.to_string(),
            offset,
            size: 64,
            sample_rate: 22050,
            flags,
            chunk_size: 0,
        }
    }

    #[test]
    fn mono_wav_header_is_the_exact_44_byte_riff_layout() {

        let wav = wav_bytes(&[0, 1, -1, 32767], 1, 22050).expect("fits a RIFF header");
        assert_eq!(wav.len(), WAV_HEADER_SIZE + 8);
        assert_eq!(
            &wav[..WAV_HEADER_SIZE],
            &[
                b'R', b'I', b'F', b'F',
                0x2C, 0x00, 0x00, 0x00,
                b'W', b'A', b'V', b'E',
                b'f', b'm', b't', b' ',
                0x10, 0x00, 0x00, 0x00,
                0x01, 0x00,
                0x01, 0x00,
                0x22, 0x56, 0x00, 0x00,
                0x44, 0xAC, 0x00, 0x00,
                0x02, 0x00,
                0x10, 0x00,
                b'd', b'a', b't', b'a',
                0x08, 0x00, 0x00, 0x00,
            ][..]
        );
    }

    #[test]
    fn a_zero_channel_count_is_written_as_mono_rather_than_dividing_by_zero() {
        let wav = wav_bytes(&[0, 0], 0, 22050).expect("fits a RIFF header");
        assert_eq!(&wav[22..24], &[0x01, 0x00][..]);
    }

    #[test]
    fn an_absurd_sample_rate_produces_no_file_instead_of_overflowing() {
        assert_eq!(wav_bytes(&[0, 0], 2, u32::MAX), None);
    }

    #[test]
    fn duration_divides_by_channels_before_the_rate() {

        assert_eq!(duration_ms(44_100, 1, 22050), Some(2000));

        assert_eq!(duration_ms(44_100, 2, 22050), Some(1000));

        assert_eq!(duration_ms(10, 1, 22050), Some(0));

        assert_eq!(duration_ms(22_050, 0, 22050), Some(1000));
    }

    #[test]
    fn a_zero_sample_rate_has_no_duration_rather_than_a_made_up_one() {
        assert_eq!(duration_ms(44_100, 1, 0), None);
    }

    #[test]
    fn prefix_filtering_is_case_insensitive_and_anchored() {
        let entries = [
            entry("IGISEA", 0, 0),
            entry("IGIDIE", 64, 0),
            entry("CEVA048", 128, 0),
        ];
        let borrowed: Vec<&AudioBagEntry> = entries.iter().collect();

        let all = filter_by_prefix(&borrowed, None);
        assert_eq!(all.len(), 3);

        let igi = filter_by_prefix(&borrowed, Some("IGI"));
        assert_eq!(igi.len(), 2);
        assert_eq!(igi[0].name, "IGISEA");

        assert_eq!(filter_by_prefix(&borrowed, Some("igi")).len(), 2);

        assert!(filter_by_prefix(&borrowed, Some("EVA")).is_empty());

        assert!(filter_by_prefix(&borrowed, Some("IGISEAXXXX")).is_empty());
    }

    #[test]
    fn paging_skips_then_caps_and_survives_an_offset_past_the_end() {
        let entries: Vec<AudioBagEntry> = (0..5)
            .map(|i| entry(&format!("SND{i}"), i * 64, 0))
            .collect();
        let borrowed: Vec<&AudioBagEntry> = entries.iter().collect();

        let first = page(&borrowed, 0, 2);
        assert_eq!(first.len(), 2);
        assert_eq!(first[0].name, "SND0");

        let second = page(&borrowed, 2, 2);
        assert_eq!(second.len(), 2);
        assert_eq!(second[0].name, "SND2");

        assert_eq!(page(&borrowed, 4, 2).len(), 1);
        assert!(page(&borrowed, 99, 2).is_empty());
        assert!(page(&borrowed, 0, 0).is_empty());
    }

    #[test]
    fn duplicate_index_names_are_listed_once() {
        let entries = [entry("CEVA048", 0, 0), entry("CEVA048", 900, 0)];
        let (kept, hidden) = dedupe_by_name(entries.iter());
        assert_eq!(hidden, 1);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].offset, 0);
    }

    #[test]
    fn every_spelling_of_a_bag_reduces_to_one_stem() {
        for word in [
            "audiomd",
            "AUDIOMD",
            "audiomd.idx",
            "audiomd.bag",
            "AUDIOMD.MIX",
            " audiomd ",
        ] {
            assert_eq!(stem_of(word), "AUDIOMD", "spelling {word}");
        }

        assert!(stem_of("").is_empty());
        assert!(stem_of(".mix").is_empty());
    }

    #[test]
    fn metadata_row_reads_the_flag_bits_into_named_fields() {

        let row = metadata_row(&entry("TEST", 0, 0x0D));
        assert_eq!(row.channels, 2);
        assert!(row.is_16bit);
        assert!(row.is_ima_adpcm);

        assert!(row.decoded_samples.is_none());
        assert!(row.duration_ms.is_none());
        assert!(row.wav.is_none());
    }

    #[test]
    fn audio_archive_fallback_is_whole_pair_and_diagnostics_can_override_it() {
        let dir = crate::assets::asset_manager::test_support::audio_test_install("audio-fallback");
        let md = crate::assets::audio_bag::test_support::build_idx(&[("md_only", 0, 2, 22050, 4)]);
        let base =
            crate::assets::audio_bag::test_support::build_idx(&[("base_only", 0, 2, 22050, 4)]);
        crate::assets::asset_manager::test_support::write_audio_archive(
            &dir,
            "audiomd.mix",
            &md,
            &[1, 2],
        );
        let base_archive = crate::map::source::test_support::make_new_format_mix_bytes(&[
            ("audio.idx", &base),
            ("audio.bag", &[3, 4]),
        ]);
        dir.write_mix("ra2.mix", "audio.mix", &base_archive);
        std::fs::write(dir.path().join("custom.idx"), &base).unwrap();
        std::fs::write(dir.path().join("custom.bag"), [3, 4]).unwrap();
        let manager = AssetManager::new(
            dir.path(),
            crate::assets::asset_manager::MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap();
        let loaded = manager.load_audio_index().unwrap().unwrap();
        assert!(loaded.index.get("md_only").is_some());
        assert!(loaded.index.get("base_only").is_none());
        let explicit = bag_ls(
            &manager,
            &SoundOptions {
                bag: Some("audio".to_owned()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(explicit.entry_count, 1);
        assert!(explicit.entries[0].name.eq_ignore_ascii_case("base_only"));
        assert_eq!(
            explicit.sources.unwrap().idx.source_archive,
            "ra2.mix -> audio.mix"
        );
        let custom = bag_ls(
            &manager,
            &SoundOptions {
                bag: Some("custom".to_owned()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(custom.entry_count, 1);
        assert_eq!(
            custom.sources.unwrap().bag.source_sha256,
            crate::util::sha256::sha256_hex(&[3, 4])
        );

        drop(manager);
        std::fs::remove_file(dir.path().join("audiomd.mix")).unwrap();
        let fallback = AssetManager::new(
            dir.path(),
            crate::assets::asset_manager::MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap();
        let loaded = fallback.load_audio_index().unwrap().unwrap();
        assert!(loaded.index.get("base_only").is_some());
        assert_eq!(loaded.sources.idx.source_archive, "ra2.mix -> audio.mix");
    }
}

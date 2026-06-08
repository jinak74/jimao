use super::test_support::{TestDirectory, audio_test_install};
use super::*;
use crate::assets::audio_bag::{decode_bag_audio, test_support::build_idx};

fn write_archive(dir: &TestDirectory, archive: &str, files: &[(String, Vec<u8>)]) {
    let refs = files
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect::<Vec<_>>();
    std::fs::write(
        dir.path().join(archive),
        crate::map::source::test_support::make_new_format_mix_bytes(&refs),
    )
    .unwrap();
}

fn add_pair(files: &mut Vec<(String, Vec<u8>)>, stem: &str, value: i16, rate: u32) {
    let idx = build_idx(&[("voice", 2, 4, rate, 4)]);
    let mut bag = vec![0xAA, 0xBB];
    bag.extend(value.to_le_bytes());
    bag.extend((-value).to_le_bytes());
    files.push((format!("{stem}.idx"), idx));
    files.push((format!("{stem}.bag"), bag));
}

#[test]
fn audio_bags_missing_base_partial_bad_and_late_pairs_do_not_block_valid_extra() {
    let dir = audio_test_install("multi-audio-partial");
    let mut files = vec![
        ("ares.idx".into(), build_idx(&[])),
        ("audio01.idx".into(), b"short".to_vec()),
        ("audio01.bag".into(), vec![0]),
    ];
    add_pair(&mut files, "audio02", 1234, 11025);
    files.push(("audio03.bag".into(), vec![0]));
    write_archive(&dir, "expandmd20.mix", &files);
    let mut late = Vec::new();
    add_pair(&mut late, "audio04", 4321, 22050);
    write_archive(&dir, "conqmd.mix", &late);
    let manager = AssetManager::new(dir.path(), MediaArchiveMode::STOCK_DIGITAL).unwrap();
    assert!(
        manager.resolve_ref("audio04.idx").is_some(),
        "bulk mount exists later"
    );
    let loaded = manager.load_audio_index().unwrap();
    if manager.ships_ares() {
        let loaded = loaded.unwrap();
        assert_eq!(loaded.sources.idx.entry_id, mix_hash("audio02.idx"));
        assert!(loaded.additional_sources.is_empty());
        let (entry, bytes) = loaded.index.get("voice").unwrap();
        assert_eq!(
            entry.sample_rate, 11025,
            "later bulk pair cannot become a winner"
        );
        assert_eq!(
            decode_bag_audio(entry, bytes).unwrap().samples_i16,
            [1234, -1234]
        );
    } else {
        assert!(loaded.is_none(), "extra bags are absent from a stock game");
    }
}

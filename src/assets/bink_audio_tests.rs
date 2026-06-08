use super::BinkAudioDecoder;
use crate::assets::bink_file::BinkFile;
use crate::assets::mix_archive::MixArchive;
use crate::util::sha256::sha256_hex;
use std::path::Path;

fn unhex(text: &str) -> Vec<u8> {
    text.as_bytes()
        .chunks_exact(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

fn compare_pcm(actual: &[f32], reference: &[u8], context: &str) {
    assert_eq!(actual.len() * 4, reference.len(), "{context}: sample count");
    for (index, (&actual, bytes)) in actual.iter().zip(reference.chunks_exact(4)).enumerate() {
        let expected = f32::from_le_bytes(bytes.try_into().unwrap());
        assert!(
            actual.is_finite() && (actual - expected).abs() <= 2e-7 + expected.abs() * 3e-5,
            "{context} sample {index}: {actual} != FFmpeg {expected}"
        );
    }
}

fn retail_movie_archive() -> Option<MixArchive> {
    let Some(root) = std::env::var_os("RA2_DIR") else {
        assert_ne!(
            std::env::var("JIMAO_REQUIRE_RETAIL_ASSETS").as_deref(),
            Ok("1"),
            "RA2_DIR required"
        );
        eprintln!("SKIPPED: Bink retail audio controls need RA2_DIR");
        return None;
    };
    Some(MixArchive::load(&Path::new(&root).join("MOVIES01.MIX")).unwrap())
}

#[test]
fn retail_final_packet_plays_only_its_declared_audio() {
    let Some(archive) = retail_movie_archive() else {
        return;
    };
    let clip = archive.get_by_name("A02_P01E.BIK").unwrap();
    let file = BinkFile::parse(clip.to_vec().into()).unwrap();
    let mut decoder = BinkAudioDecoder::new(file.header.audio_tracks[0]).unwrap();
    let packets = file.audio_packets(93).unwrap();
    let tail = &packets[0];

    assert_eq!(tail.decoded_bytes, 480);
    assert_eq!(decoder.decode_packet(tail.bytes).unwrap().len(), 240);
}

use super::weapon_offsets::WeaponOffsets;
use crate::rules::ini_parser::IniFile;

fn read(art: &str) -> WeaponOffsets {
    let art = IniFile::from_str(art);
    let mut offsets = WeaponOffsets::default();
    offsets.read_kratos_infantry_flh(art.section("GI").unwrap());
    offsets
}

#[test]
fn prone_offsets_default_to_the_standing_pair_at_z_20() {
    let offsets = read("[GI]\nPrimaryFireFLH=32,8,60\nSecondaryFireFLH=40,4,70\n");
    let piece = offsets.kratos_crawling();

    assert_eq!(piece.flh(0, false, true), [32, 8, 20].into());
    assert_eq!(piece.flh(1, false, true), [40, 4, 20].into());
    assert_eq!(piece.flh(0, false, false), [32, 8, 60].into());
    assert_eq!(piece.flh(1, false, false), [40, 4, 70].into());
}

#[test]
fn elite_rank_reads_its_own_keys_and_the_second_slot_re_reads_the_fire_coordinate() {
    let offsets = read(
        "[GI]\nPrimaryFireFLH=32,8,60\nElitePrimaryFireFLH=50,0,80\n\
         ElitePrimaryCrawlingFLH=11,1,13\nEliteSecondaryFireFLH=60,2,90\n",
    );
    let piece = offsets.kratos_crawling();

    assert_eq!(piece.flh(0, true, true), [11, 1, 13].into());
    assert_eq!(piece.flh(0, true, false), [50, 0, 80].into());

    assert_eq!(piece.flh(1, true, true), [60, 2, 90].into());
    assert_eq!(piece.flh(1, true, false), [60, 2, 90].into());

    assert_eq!(piece.flh(0, false, true), [32, 8, 20].into());

    let offsets = read("[GI]\nPrimaryFireFLH=32,8,60\nSecondaryFireFLH=40,4,70\n");
    let absent = offsets.kratos_crawling();
    assert_eq!(absent.flh(1, true, true), [40, 4, 20].into());
    assert_eq!(absent.flh(1, true, false), [40, 4, 70].into());
}

#[test]
fn each_slot_reads_its_own_prone_key() {
    let offsets = read(
        "[GI]\nPrimaryFireFLH=32,8,60\nSecondaryFireFLH=40,4,70\n\
         SecondaryCrawlingFLH=7,7,7\n",
    );
    let piece = offsets.kratos_crawling();

    assert_eq!(piece.flh(0, false, true), [32, 8, 20].into());
    assert_eq!(piece.flh(1, false, true), [7, 7, 7].into());
}

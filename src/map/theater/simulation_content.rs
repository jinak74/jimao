use super::{AssetManager, MapFile, TheaterData, TmpFile};
use crate::util::sha256::Sha256;

impl TheaterData {
    /// 현재 전장 지형 정의와 대전 중 파생될 수 있는 모든 타일을 식별한다.
    pub fn simulation_content_digest(&self, assets: &AssetManager, map: &MapFile) -> [u8; 32] {
        let mut digest = Sha256::new();
        digest.update(b"JOL terrain content v1\0");
        update_bytes(
            &mut digest,
            map.header.theater.to_ascii_uppercase().as_bytes(),
        );

        let cliffs = &self.cliff_ranges;
        let tiles = &self.rmg_tiles;
        update_tile_ids(
            &mut digest,
            [
                self.bridge_set,
                self.wood_bridge_set,
                self.slope_set_pieces,
                cliffs.cliff_set,
                cliffs.cliff_ramps,
                cliffs.water_cliffs,
                cliffs.destroyable_cliffs,
                cliffs.bridge_set,
                cliffs.wood_bridge_set,
                cliffs.water_caves,
                cliffs.waterfall_east,
                cliffs.waterfall_west,
                cliffs.waterfall_north,
                cliffs.waterfall_south,
                tiles.clear_tile,
                tiles.ramp_base,
                tiles.ramp_smooth,
                tiles.slope_set_pieces,
                tiles.rough_tile,
                tiles.sand_tile,
                tiles.green_tile,
                tiles.clear_to_rough_lat,
                tiles.clear_to_sand_lat,
                tiles.clear_to_green_lat,
                tiles.pave_tile,
                tiles.water_set,
                tiles.shore_pieces,
                tiles.water_bridge,
                tiles.misc_pave_tile,
                tiles.paved_roads,
                tiles.paved_road_ends,
                tiles.medians,
            ],
        );
        update_tile_ids(
            &mut digest,
            self.ice_sets.map_or([None; 3], |sets| sets.map(Some)),
        );
        let rim = &self.high_bridge_rim_tiles;
        digest.update(&rim.base.to_be_bytes());
        for tile in [
            rim.top_left,
            rim.bottom_right,
            rim.top_right,
            rim.bottom_left,
            rim.middle,
        ]
        .into_iter()
        .flatten()
        .chain(self.automatic_tube_bases)
        {
            digest.update(&tile.to_be_bytes());
        }

        let lookup = &self.lookup;
        digest.update(&(lookup.tileset_bounds.len() as u32).to_be_bytes());
        for (index, bounds) in lookup.tileset_bounds.iter().enumerate() {
            digest.update(&bounds.start.to_be_bytes());
            digest.update(&bounds.count.to_be_bytes());
            digest.update(&[
                u8::from(lookup.morphable_flags[index]),
                u8::from(lookup.allow_tiberium_flags[index]),
                u8::from(lookup.allow_burrowing_flags[index]),
                u8::from(lookup.shadow_caster_flags[index]),
            ]);
        }
        digest.update(&(lookup.legacy_tile_index_exceptions.len() as u32).to_be_bytes());
        for exception in &lookup.legacy_tile_index_exceptions {
            digest.update(&exception.legacy_boundary.to_be_bytes());
            digest.update(&exception.delta.to_be_bytes());
        }

        // LAT, 경사면, 다리 재계산은 지도에 처음 배치되지 않은 타일도 사용한다.
        // 등록된 타일과 연속 변형을 엔진의 타일 순서대로 포함한다.
        digest.update(&(lookup.len() as u32).to_be_bytes());
        for (index, pristine) in lookup.entries.iter().enumerate() {
            if let Some(anim) = &lookup.tile_anims[index] {
                digest.update(&[1]);
                update_bytes(&mut digest, anim.anim_name.as_bytes());
                for value in [
                    anim.x_offset,
                    anim.y_offset,
                    anim.attaches_to,
                    anim.z_adjust,
                ] {
                    digest.update(&value.to_be_bytes());
                }
            } else {
                digest.update(&[0]);
            }
            let Some(pristine) = pristine else {
                digest.update(&[0]);
                continue;
            };
            let variants = &lookup.variant_filenames[index];
            digest.update(&[1 + variants.len() as u8]);
            for filename in std::iter::once(pristine).chain(variants) {
                update_bytes(&mut digest, filename.as_bytes());
                #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
                let bytes = assets.get_ref(filename);
                #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
                let shared = assets.get_shared(filename);
                #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
                let bytes = shared.as_deref();
                update_tmp(&mut digest, bytes);
            }
        }
        digest.finalize()
    }
}

fn update_bytes(digest: &mut Sha256, bytes: &[u8]) {
    digest.update(&(bytes.len() as u32).to_be_bytes());
    digest.update(bytes);
}

fn update_tile_ids(digest: &mut Sha256, tiles: impl IntoIterator<Item = Option<u16>>) {
    for tile in tiles {
        digest.update(&tile.map_or(-1, i32::from).to_be_bytes());
    }
}

fn update_tmp(digest: &mut Sha256, bytes: Option<&[u8]>) {
    let Some(bytes) = bytes else {
        digest.update(&[0]);
        return;
    };
    digest.update(&[1]);

    // 원본 지형 헤더의 표시 높이와 손상 상태도 전장 로직에서 읽는다.
    if let Ok(headers) = TmpFile::pristine_header_fields_from_bytes(bytes) {
        digest.update(&[1]);
        digest.update(&(headers.len() as u32).to_be_bytes());
        for (height, has_damaged_data) in headers {
            digest.update(&height.to_be_bytes());
            digest.update(&[u8::from(has_damaged_data)]);
        }
    } else {
        digest.update(&[0]);
    }

    let Ok(tmp) = TmpFile::simulation_metadata_from_bytes(bytes) else {
        digest.update(&[0]);
        return;
    };
    digest.update(&[1]);
    for dimension in [
        tmp.template_width,
        tmp.template_height,
        tmp.tile_width,
        tmp.tile_height,
    ] {
        digest.update(&dimension.to_be_bytes());
    }
    for tile in tmp.tiles {
        let Some(tile) = tile else {
            digest.update(&[0]);
            continue;
        };
        digest.update(&[
            1,
            tile.height,
            tile.terrain_type,
            tile.ramp_type,
            u8::from(tile.has_damaged_data),
        ]);
        digest.update(&tile.relative_extra_y.to_be_bytes());
    }
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;

    fn sample_tile() -> Vec<u8> {
        let mut bytes = Vec::new();
        for field in [1_u32, 1, 4, 2, 20] {
            bytes.extend_from_slice(&field.to_le_bytes());
        }
        bytes.extend([0; 52]);
        bytes.extend([2, 3, 4, 5]);
        bytes
    }

    fn tile_digest(bytes: &[u8]) -> [u8; 32] {
        let mut digest = Sha256::new();
        update_tmp(&mut digest, Some(bytes));
        digest.finalize()
    }

    #[test]
    fn terrain_content_digest_tracks_structure_and_ignores_recoloring() {
        let base = sample_tile();
        assert!(TmpFile::from_bytes(&base).is_ok());
        assert!(TmpFile::simulation_metadata_from_bytes(&base).is_ok());
        let expected = tile_digest(&base);

        let mut recolor = base.clone();
        recolor[63] = 221;
        recolor[72] = 245;
        assert_eq!(tile_digest(&recolor), expected);

        for (offset, value) in [(56, 4), (60, 2), (61, 9), (62, 1)] {
            let mut changed = base.clone();
            changed[offset] = value;
            assert_ne!(tile_digest(&changed), expected);
        }

        let invalid = &base[..75];
        assert!(TmpFile::from_bytes(invalid).is_err());
        assert!(TmpFile::simulation_metadata_from_bytes(invalid).is_err());
        assert_ne!(tile_digest(invalid), expected);
    }
}

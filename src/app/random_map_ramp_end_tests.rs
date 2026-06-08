use super::*;
use crate::map::map_file::MapCell;
use crate::map::rmg::build::{GenerationPoint, generate_map_observed};
use crate::map::rmg::phases::shore::TileBlocks;
use crate::map::rmg::{RmgOptions, Stage};
use std::collections::HashMap;

fn ordinary_recipe(seed: i32, map_type: i32) -> RmgOptions {
    RmgOptions {
        theater: 0,
        map_type,
        resources: 2,
        ruggedness: 35,
        water_amount: 50,
        num_players: 2,
        tiberium: 35,
        vegetation: 30,
        urban_presence: 40,
        urban_enabled: false,
        fair_starts: false,
        seed,
        ..Default::default()
    }
}

fn retail_generation_inputs(
    options: &RmgOptions,
) -> Option<(
    crate::assets::asset_manager::AssetManager,
    PreparedRandomMapGeneration,
    crate::rules::process_owner::NativeRulesProcessOwner,
)> {
    let Some((retail_dir, _)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return None;
    };
    let mut assets = crate::assets::asset_manager::AssetManager::new(
        &retail_dir,
        crate::assets::asset_manager::MediaArchiveMode::STOCK_DIGITAL,
    )
    .expect("retail Generate assets");
    let audio = crate::rules::audio_sources::AudioDefinitions::select(&assets);
    let rules = crate::rules::retail_sources::load_startup_rules(
        &assets,
        std::sync::Arc::clone(audio.sounds()),
        std::sync::Arc::clone(audio.eva()),
    )
    .expect("retail Generate rules");
    let prepared = prepare_random_map_generation(
        &mut assets,
        options,
        crate::app::shell_random_map::RandomMapRulesPreparation::ReadOnly(Some(&rules)),
        None,
    )
    .expect("production Generate preparation");
    Some((assets, prepared, rules))
}

fn introduced_ramp_cells<'a>(
    cells: &'a [MapCell],
    before: &HashMap<(u16, u16), (i32, u8, u8)>,
    ramp_family: &std::ops::Range<i32>,
    end_family: &std::ops::Range<i32>,
    blocks: &dyn TileBlocks,
) -> (Vec<&'a MapCell>, Vec<&'a MapCell>) {
    let changed = |cell: &MapCell| {
        before.get(&(cell.rx, cell.ry)) != Some(&(cell.tile_index, cell.sub_tile, cell.z))
    };
    let stepped = cells
        .iter()
        .filter(|cell| {
            changed(cell)
                && ramp_family.contains(&cell.tile_index)
                && blocks
                    .block(cell.tile_index)
                    .and_then(|block| block.subtiles.get(usize::from(cell.sub_tile)))
                    .and_then(|sub| sub.as_ref())
                    .is_some_and(|sub| sub.slope != 0)
        })
        .collect();
    let ends = cells
        .iter()
        .filter(|cell| changed(cell) && end_family.contains(&cell.tile_index))
        .collect();
    (stepped, ends)
}

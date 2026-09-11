use std::collections::{BTreeSet, HashMap};

use super::current_cell::CurrentRadarCellAuthority;
use super::geometry::NativeRadarSurfaceGeometry;
use super::helpers::{MINIMAP_WIDTH, OverlayPixel, TerrainPixels, set_pixel};
use super::projection::aperture_pixel;
use super::terrain::{NativeRadarCellColors, NativeRadarCellUpdate, NativeRadarTerrainSurface};

pub(crate) struct RadarTerrainUpdateLayers<'a> {

    pub base_rgba: &'a mut Vec<u8>,
    pub terrain_pixels: &'a TerrainPixels,
    pub overlay_pixels: &'a mut Vec<OverlayPixel>,
    pub native_surface: Option<NativeRadarSurfaceGeometry>,
    pub native_terrain: &'a mut Option<NativeRadarTerrainSurface>,

    pub playfield: Option<crate::map::playfield::PlayfieldBounds>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StagedRadarTerrainUpdate {
    observed_generation: u64,
    acknowledge_generation: Option<u64>,
}

impl StagedRadarTerrainUpdate {

    pub(crate) fn finish_with_upload<E>(
        self,
        last_generation: &mut u64,
        upload: impl FnOnce() -> Result<(), E>,
    ) -> Result<Option<u64>, E> {
        upload()?;
        *last_generation = self.observed_generation;
        Ok(self.acknowledge_generation)
    }

    pub(crate) fn finish_infallible(
        self,
        last_generation: &mut u64,
        upload: impl FnOnce(),
    ) -> Option<u64> {
        match self.finish_with_upload(last_generation, || {
            upload();
            Ok::<(), std::convert::Infallible>(())
        }) {
            Ok(generation) => generation,
            Err(never) => match never {},
        }
    }
}

#[derive(Debug, Default)]
pub struct RadarTerrainBacklog {
    cells: Vec<(u16, u16)>,
    index: BTreeSet<(u16, u16)>,
    generation: u64,
}

impl RadarTerrainBacklog {
    pub fn extend(&mut self, cells: impl IntoIterator<Item = (u16, u16)>) {
        let mut changed = false;
        for cell in cells {
            if self.index.insert(cell) {
                self.cells.push(cell);
                changed = true;
            }
        }
        if changed {
            self.generation = self.generation.wrapping_add(1);
        }
    }

    pub fn cells(&self) -> &[(u16, u16)] {
        &self.cells
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn acknowledge(&mut self, generation: u64) -> bool {
        if generation != self.generation || self.cells.is_empty() {
            return false;
        }
        self.cells.clear();
        self.index.clear();
        true
    }

    pub(super) fn clear(&mut self) {
        self.cells.clear();
        self.index.clear();
    }
}

impl AsMut<RadarTerrainBacklog> for RadarTerrainBacklog {
    fn as_mut(&mut self) -> &mut RadarTerrainBacklog {
        self
    }
}

pub(crate) fn stage_radar_terrain_dirty_generation(
    layers: RadarTerrainUpdateLayers<'_>,
    authority: CurrentRadarCellAuthority<'_>,
    structural_bridge_color: [u8; 3],
    overlay_radar_colors: &HashMap<(u8, u8), [u8; 3]>,
    cells: &[(u16, u16)],
    generation: u64,
    last_generation: u64,
) -> StagedRadarTerrainUpdate {
    if generation == last_generation {
        return StagedRadarTerrainUpdate {
            observed_generation: generation,
            acknowledge_generation: None,
        };
    }
    apply_radar_terrain_dirty_cells(
        layers,
        authority,
        structural_bridge_color,
        overlay_radar_colors,
        cells,
    );
    StagedRadarTerrainUpdate {
        observed_generation: generation,
        acknowledge_generation: (!cells.is_empty()).then_some(generation),
    }
}

pub(super) fn apply_radar_terrain_dirty_cells(
    layers: RadarTerrainUpdateLayers<'_>,
    authority: CurrentRadarCellAuthority<'_>,
    structural_bridge_color: [u8; 3],
    overlay_radar_colors: &HashMap<(u8, u8), [u8; 3]>,
    cells: &[(u16, u16)],
) {
    let Some(surface) = layers.native_terrain.as_mut() else {
        apply_mapless_dirty_cells(
            layers,
            authority,
            structural_bridge_color,
            overlay_radar_colors,
            cells,
        );
        return;
    };

    let terrain_brightness = surface.terrain_brightness();

    let playfield = layers.playfield;
    let in_playfield = |&&(rx, ry): &&(u16, u16)| {
        playfield.is_none_or(|bounds| {
            crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                (i32::from(rx), i32::from(ry)),
                Some(bounds),
                authority.resolved_terrain(),
            )
        })
    };
    let changes = cells.iter().filter(in_playfield).filter_map(|&(rx, ry)| {
        let (left, right) = authority.tile_radar_colors(rx, ry, terrain_brightness)?;
        Some(NativeRadarCellUpdate {
            base: NativeRadarCellColors {
                cell: (rx, ry),
                left,
                right,
            },
            override_color: authority
                .source(rx, ry, structural_bridge_color, overlay_radar_colors)
                .map(|(color, _)| color),
        })
    });
    surface.set_cell_states(changes);
}

fn apply_mapless_dirty_cells(
    layers: RadarTerrainUpdateLayers<'_>,
    authority: CurrentRadarCellAuthority<'_>,
    structural_bridge_color: [u8; 3],
    overlay_radar_colors: &HashMap<(u8, u8), [u8; 3]>,
    cells: &[(u16, u16)],
) {
    let mut updates: Vec<Option<OverlayPixel>> = Vec::new();
    let mut slots: HashMap<(u16, u16), usize> = HashMap::with_capacity(cells.len());
    for &(rx, ry) in cells {
        let Some(terrain_pixel) = layers.terrain_pixels.cell(rx, ry).copied() else {
            continue;
        };
        if let Some((x, y)) =
            aperture_pixel(layers.native_surface, (terrain_pixel.px, terrain_pixel.py))
        {
            set_pixel(layers.base_rgba, MINIMAP_WIDTH, x, y, terrain_pixel.color);
        }
        slots.entry((rx, ry)).or_insert_with(|| {
            let source = authority.source(rx, ry, structural_bridge_color, overlay_radar_colors);
            updates.push(source.map(|(color, classification)| OverlayPixel {
                rx,
                ry,
                px: terrain_pixel.px,
                py: terrain_pixel.py,
                color: [color[0], color[1], color[2], 255],
                classification,
            }));
            updates.len() - 1
        });
    }
    let mut placed = vec![false; updates.len()];
    layers.overlay_pixels.retain_mut(|pixel| {
        let Some(&slot) = slots.get(&(pixel.rx, pixel.ry)) else {
            return true;
        };
        let Some(update) = updates[slot] else {
            return false;
        };
        if !placed[slot] {
            *pixel = update;
            placed[slot] = true;
        }
        true
    });
    layers.overlay_pixels.extend(
        updates
            .into_iter()
            .zip(placed)
            .filter_map(|(update, placed)| update.filter(|_| !placed)),
    );
}

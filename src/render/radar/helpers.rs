use crate::map::houses::HouseColorMap;
use crate::rules::house_colors::{HouseColorIndex, HouseColorRamps, NO_REMAP};
use crate::rules::ruleset::RuleSet;
use crate::sim::bridge_state::{ordinary, ramp_repair::Family};
use crate::sim::intern::InternedId;
use crate::sim::vision::FogState;
use std::collections::HashMap;

use super::geometry::{RADAR_APERTURE_HEIGHT, RADAR_APERTURE_WIDTH};
use super::minimap::{MinimapCellRadarSource, MinimapOverlayDatum};

pub(super) const MINIMAP_WIDTH: u32 = RADAR_APERTURE_WIDTH;
pub(super) const MINIMAP_HEIGHT: u32 = RADAR_APERTURE_HEIGHT;

pub(super) const MINIMAP_MARGIN: f32 = 10.0;

pub(super) const MINIMAP_DEPTH: f32 = 0.0;

pub(super) const COLOR_SHROUD: [u8; 4] = [0, 0, 0, 255];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayClassification {
    Ore,
    Gem,
    Wall,
    Bridge,

    TerrainObject,

    Other,
}

#[derive(Clone, Copy)]
pub(super) struct OverlayPixel {
    pub rx: u16,
    pub ry: u16,
    pub px: u32,
    pub py: u32,
    pub color: [u8; 4],
    pub classification: OverlayClassification,
}

#[derive(Clone, Copy)]
pub(super) struct TerrainPixel {
    pub rx: u16,
    pub ry: u16,
    pub px: u32,
    pub py: u32,
    pub color: [u8; 4],
}

#[derive(Debug, Clone)]
pub(super) struct RadarCellIndex(Vec<(u32, usize)>);

impl RadarCellIndex {
    pub fn new(cells: impl IntoIterator<Item = (u16, u16)>) -> Self {
        let mut by_cell: Vec<_> = cells
            .into_iter()
            .enumerate()
            .map(|(slot, (rx, ry))| (Self::key(rx, ry), slot))
            .collect();
        by_cell.sort_unstable();
        by_cell.dedup_by_key(|entry| entry.0);
        Self(by_cell)
    }

    fn key(rx: u16, ry: u16) -> u32 {
        (u32::from(rx) << 16) | u32::from(ry)
    }

    pub fn slot(&self, rx: u16, ry: u16) -> Option<usize> {
        let entry = self
            .0
            .binary_search_by_key(&Self::key(rx, ry), |entry| entry.0)
            .ok()?;
        Some(self.0[entry].1)
    }
}

pub(super) struct TerrainPixels {
    pixels: Vec<TerrainPixel>,
    by_cell: RadarCellIndex,
}

impl TerrainPixels {
    pub fn new(pixels: Vec<TerrainPixel>) -> Self {
        let by_cell = RadarCellIndex::new(pixels.iter().map(|pixel| (pixel.rx, pixel.ry)));
        Self { pixels, by_cell }
    }

    pub fn len(&self) -> usize {
        self.pixels.len()
    }

    pub fn iter(&self) -> std::slice::Iter<'_, TerrainPixel> {
        self.pixels.iter()
    }

    pub fn cell(&self, rx: u16, ry: u16) -> Option<&TerrainPixel> {
        self.by_cell.slot(rx, ry).map(|slot| &self.pixels[slot])
    }
}

pub(crate) fn overlay_classification(
    overlay_id: u8,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> OverlayClassification {
    let flags = overlay_registry.and_then(|registry| registry.flags(overlay_id));
    if flags.is_some_and(|flags| flags.tiberium) {
        let name = overlay_registry
            .and_then(|registry| registry.name(overlay_id))
            .unwrap_or("");
        if name
            .get(..3)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("GEM"))
        {
            OverlayClassification::Gem
        } else {
            OverlayClassification::Ore
        }
    } else if flags.is_some_and(|flags| flags.wall) {
        OverlayClassification::Wall
    } else if crate::rules::overlay_types::is_bridge_overlay_index(overlay_id) {
        OverlayClassification::Bridge
    } else {
        OverlayClassification::Other
    }
}

pub(crate) fn minimap_overlay_datum(
    rx: u16,
    ry: u16,
    overlay_id: u8,
    frame: u8,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    rules: Option<&RuleSet>,
) -> MinimapOverlayDatum {
    let flags = overlay_registry.and_then(|registry| registry.flags(overlay_id));
    let is_tiberium = flags.is_some_and(|flags| flags.tiberium);
    let has_cell_anim = flags.is_some_and(|flags| flags.cell_anim.is_some());
    let classification = overlay_classification(overlay_id, overlay_registry);
    let has_tiberium_type = is_tiberium
        && overlay_registry
            .zip(rules)
            .and_then(|(registry, rules)| {
                match registry.tiberium_type_for_overlay(&rules.tiberium_types, overlay_id) {
                    Ok(class) => class,
                    Err(error) => {
                        log::warn!("Cannot classify radar Tiberium at ({rx},{ry}): {error}");
                        None
                    }
                }
            })
            .is_some();
    MinimapOverlayDatum {
        rx,
        ry,
        classification,
        source: MinimapCellRadarSource::Overlay {
            overlay_id,
            frame,
            is_tiberium,
            has_cell_anim,
            has_tiberium_type,
        },
    }
}

pub(super) fn radar_color_for_cell(
    cell: &crate::map::terrain::TerrainCell,
    radar_color_valid: bool,
    terrain_brightness: f32,
) -> [u8; 4] {
    let (left, _) = radar_colors_for_cell(cell, radar_color_valid, terrain_brightness);
    [left[0], left[1], left[2], 255]
}

pub(super) fn radar_colors_for_cell(
    cell: &crate::map::terrain::TerrainCell,
    radar_color_valid: bool,
    terrain_brightness: f32,
) -> ([u8; 3], [u8; 3]) {
    radar_colors_for_tmp_metadata(
        cell.radar_left,
        cell.radar_right,
        radar_color_valid,
        terrain_brightness,
    )
}

pub(super) fn radar_colors_for_tmp_metadata(
    radar_left: [u8; 3],
    _radar_right: [u8; 3],
    radar_color_valid: bool,
    terrain_brightness: f32,
) -> ([u8; 3], [u8; 3]) {
    if !radar_color_valid {
        return ([60, 60, 60], [60, 60, 60]);
    }

    let color = crate::util::native_color::scale_rgb8(
        radar_left,
        crate::util::native_x87::NativeF32Bits::from_bits(terrain_brightness.to_bits()),
    )
    .expect("radar theater brightness is finite")
    .map(|channel| channel >> 1);
    (color, color)
}

pub(super) fn structural_bridge_radar_color(colors: &HashMap<(u8, u8), [u8; 3]>) -> [u8; 3] {
    colors.get(&(24, 0)).copied().unwrap_or([0, 0, 0])
}

pub(super) fn overlay_radar_color(
    datum: MinimapOverlayDatum,
    colors: &HashMap<(u8, u8), [u8; 3]>,
) -> Option<[u8; 3]> {
    let MinimapCellRadarSource::Overlay {
        overlay_id,
        frame,
        is_tiberium,
        has_cell_anim,
        has_tiberium_type,
    } = datum.source
    else {
        return Some([200, 200, 160]);
    };

    if overlay_id == 239 {
        return None;
    }
    let frame = if [Family::Low, Family::High]
        .into_iter()
        .any(|family| ordinary::standing(i32::from(overlay_id), family))
    {
        1
    } else {
        frame
    };
    if is_tiberium {

        return if has_cell_anim {
            Some(
                colors
                    .get(&(overlay_id, frame))
                    .copied()
                    .unwrap_or([0, 0, 0]),
            )
        } else {
            has_tiberium_type.then_some([170, 170, 130])
        };
    }
    let [r, g, b] = colors
        .get(&(overlay_id, frame))
        .copied()
        .unwrap_or([0, 0, 0]);
    Some([r, g, b])
}

pub(super) fn current_cell_radar_source(
    terrain_object_present: bool,
    structural_bridge_present: bool,
    overlay: Option<MinimapOverlayDatum>,
    structural_bridge_color: [u8; 3],
    colors: &HashMap<(u8, u8), [u8; 3]>,
) -> Option<([u8; 3], OverlayClassification)> {
    if terrain_object_present {
        Some(([200, 200, 160], OverlayClassification::TerrainObject))
    } else if structural_bridge_present {
        Some((structural_bridge_color, OverlayClassification::Bridge))
    } else {
        overlay.and_then(|datum| {
            overlay_radar_color(datum, colors).map(|color| (color, datum.classification))
        })
    }
}

pub(super) fn compute_aspect_fit(world_w: f32, world_h: f32) -> (f32, f32, f32, f32) {
    let width = MINIMAP_WIDTH as f32;
    let height = MINIMAP_HEIGHT as f32;
    let scale = (width / world_w).min(height / world_h);
    let mapped_w = (world_w * scale).min(width);
    let mapped_h = (world_h * scale).min(height);
    let offset_x = (width - mapped_w) * 0.5;
    let offset_y = (height - mapped_h) * 0.5;
    (offset_x, offset_y, mapped_w, mapped_h)
}

pub(super) fn world_to_minimap_pixel(
    world_x: f32,
    world_y: f32,
    origin_x: f32,
    origin_y: f32,
    world_w: f32,
    world_h: f32,
    map_off_x: f32,
    map_off_y: f32,
    map_w: f32,
    map_h: f32,
) -> (u32, u32) {
    let nx: f32 = (world_x - origin_x) / world_w;
    let ny: f32 = (world_y - origin_y) / world_h;
    let max_x: u32 = MINIMAP_WIDTH.saturating_sub(1);
    let max_y: u32 = MINIMAP_HEIGHT.saturating_sub(1);
    let px: u32 = (nx * map_w + map_off_x).clamp(0.0, max_x as f32) as u32;
    let py: u32 = (ny * map_h + map_off_y).clamp(0.0, max_y as f32) as u32;
    (px, py)
}

pub(super) fn set_pixel(rgba: &mut [u8], width: u32, x: u32, y: u32, color: [u8; 4]) {
    let height = (rgba.len() / 4) as u32 / width.max(1);
    if x >= width || y >= height {
        return;
    }
    let offset: usize = ((y * width + x) * 4) as usize;
    if offset + 3 < rgba.len() {
        rgba[offset] = color[0];
        rgba[offset + 1] = color[1];
        rgba[offset + 2] = color[2];
        rgba[offset + 3] = color[3];
    }
}

pub(super) fn owner_dot_color(
    owner: &str,
    house_colors: &HouseColorMap,
    ramps: &HouseColorRamps,
) -> [u8; 4] {

    let index: HouseColorIndex = house_colors.get(owner).copied().unwrap_or(NO_REMAP);
    let [r, g, b] = crate::render::palette_light::house_color_rgb(ramps, index);
    crate::render::native_surface_format::ACTIVE_RETAIL_RGB565_PRESENTATION
        .quantize_rgba8([r, g, b, 255])
}

pub(super) fn cell_visibility_color(
    local_owner: InternedId,
    fog: &FogState,
    pixel: &TerrainPixel,
) -> Option<[u8; 4]> {

    if fog.is_cell_gap_fog(local_owner, pixel.rx, pixel.ry) {
        return Some(dim_color(pixel.color, 0.5));
    }
    if fog.is_cell_revealed(local_owner, pixel.rx, pixel.ry) {
        Some(pixel.color)
    } else {
        None
    }
}

pub(super) fn dim_color(color: [u8; 4], factor: f32) -> [u8; 4] {
    [
        (color[0] as f32 * factor).round().clamp(0.0, 255.0) as u8,
        (color[1] as f32 * factor).round().clamp(0.0, 255.0) as u8,
        (color[2] as f32 * factor).round().clamp(0.0, 255.0) as u8,
        color[3],
    ]
}

pub(super) fn parse_foundation_size(
    foundation: &crate::rules::foundation::Foundation,
) -> (u32, u32) {
    let (w, h) = foundation.dimensions();
    (u32::from(w), u32::from(h))
}

#[cfg(test)]
pub(super) fn minimap_entity_visible(
    local_owner: InternedId,
    fog: &FogState,
    alliances: &crate::map::houses::HouseAllianceMap,
    pos: &crate::sim::components::Position,
    owner: InternedId,
) -> bool {
    let interner = crate::sim::intern::test_interner();
    crate::map::houses::is_allied_with(
        alliances,
        interner.resolve(local_owner),
        interner.resolve(owner),
    ) || fog.is_cell_revealed(local_owner, pos.rx(), pos.ry())
}

#[cfg(test)]
pub(super) fn test_alliances(
    graph: crate::map::houses::HouseAllianceMap,
) -> crate::sim::house_diplomacy::HouseAlliances {
    let mut sim = crate::sim::world::Simulation::new();
    *sim.house_alliances_mut_for_test() = graph;
    sim.house_alliances().clone()
}

pub fn default_minimap_rect(screen_h: f32) -> (f32, f32, f32, f32) {
    let mm_w = MINIMAP_WIDTH as f32;
    let mm_h = MINIMAP_HEIGHT as f32;
    let mm_x = MINIMAP_MARGIN;
    let mm_y = screen_h - mm_h - MINIMAP_MARGIN;
    (mm_x, mm_y, mm_w, mm_h)
}

#[cfg(all(test, tests_render_a_r))]
mod terrain_pixel_tests {
    use super::*;

    #[test]
    fn cell_lookup_preserves_first_source_pixel_and_projection_replacement() {
        let pixel = |rx, ry, red| TerrainPixel {
            rx,
            ry,
            px: 0,
            py: 0,
            color: [red, 0, 0, 255],
        };
        let projection = TerrainPixels::new(vec![
            pixel(u16::MAX, 2, 11),
            pixel(2, u16::MAX, 22),
            pixel(u16::MAX, 2, 33),
        ]);
        assert_eq!(projection.cell(u16::MAX, 2).unwrap().color[0], 11);
        assert_eq!(projection.cell(2, u16::MAX).unwrap().color[0], 22);
        assert!(projection.cell(2, 2).is_none());
        assert_eq!(
            projection
                .iter()
                .map(|pixel| pixel.color[0])
                .collect::<Vec<_>>(),
            [11, 22, 33],
        );
        let projection = TerrainPixels::new(vec![pixel(2, 2, 44)]);
        assert!(projection.cell(u16::MAX, 2).is_none());
        assert_eq!(projection.cell(2, 2).unwrap().color[0], 44);
    }
}

#[cfg(all(test, tests_render_a_r))]
mod radar_color_tests {
    use super::*;
    use crate::map::terrain::TerrainCell;

    fn cell(left: [u8; 3], right: [u8; 3]) -> TerrainCell {
        TerrainCell {
            screen_x: 0.0,
            screen_y: 0.0,
            tile_id: 0,
            sub_tile: 0,
            z: 0,
            rx: 1,
            ry: 1,
            variant: 0,
            tint: [1.0; 3],
            radar_left: left,
            radar_right: right,
        }
    }

    fn overlay(
        overlay_id: u8,
        frame: u8,
        is_tiberium: bool,
        has_cell_anim: bool,
        has_tiberium_type: bool,
    ) -> MinimapOverlayDatum {
        MinimapOverlayDatum {
            rx: 1,
            ry: 1,
            classification: OverlayClassification::Other,
            source: MinimapCellRadarSource::Overlay {
                overlay_id,
                frame,
                is_tiberium,
                has_cell_anim,
                has_tiberium_type,
            },
        }
    }

    #[test]
    fn native_tmp_color_is_identical_truncated_shifted_and_has_explicit_absence() {
        let sample = cell([144, 151, 64], [3, 5, 7]);
        assert_eq!(
            radar_colors_for_cell(
                &sample,
                true,
                crate::map::theater::theater_radar_brightness("TEMPERATE")
            ),
            ([72, 75, 32], [72, 75, 32]),
        );
        assert_eq!(
            radar_colors_for_cell(
                &sample,
                true,
                crate::map::theater::theater_radar_brightness("SNOW")
            ),
            ([57, 60, 25], [57, 60, 25]),
            "x87 144*.8 truncates to 115 before >>1",
        );
        assert_eq!(crate::map::theater::theater_radar_brightness("URBAN"), 1.0);
        assert_eq!(
            radar_colors_for_cell(&cell([0; 3], [9; 3]), true, 1.0),
            ([0; 3], [0; 3]),
            "valid black is not an absence sentinel",
        );
        assert_eq!(
            radar_colors_for_cell(&sample, false, 0.8),
            ([60; 3], [60; 3]),
            "missing TMP subimage bypasses theater math",
        );
    }

    #[test]
    fn native_overlay_color_tree_pins_skip_forced_swap_and_fallbacks() {
        let colors = HashMap::from([
            ((74, 1), [1, 2, 3]),
            ((127, 4), [10, 30, 20]),
            ((147, 4), [40, 50, 60]),
        ]);
        assert_eq!(
            overlay_radar_color(overlay(239, 9, false, false, false), &colors),
            None
        );
        assert_eq!(
            overlay_radar_color(overlay(74, 7, false, false, false), &colors),
            Some([1, 2, 3]),
            "low bridge range forces frame 1",
        );
        assert_eq!(
            overlay_radar_color(overlay(127, 4, false, false, false), &colors),
            Some([10, 30, 20]),
            "the shared header table already applied OverlayType channel order",
        );
        assert_eq!(
            overlay_radar_color(overlay(147, 4, true, true, true), &colors),
            Some([40, 50, 60]),
            "direct tiberium header path bypasses OverlayClass byte swap",
        );
        assert_eq!(
            overlay_radar_color(overlay(10, 2, false, false, false), &colors),
            Some([0, 0, 0]),
            "missing ordinary overlay image is black",
        );
        assert_eq!(
            overlay_radar_color(overlay(102, 11, true, false, true), &colors),
            Some([170, 170, 130]),
            "stock mapped tiberium with no CellAnim is khaki",
        );
        assert_eq!(
            overlay_radar_color(overlay(102, 11, true, false, false), &colors),
            None,
            "unmapped tiberium falls through to TMP terrain",
        );
        let terrain = MinimapOverlayDatum {
            rx: 1,
            ry: 1,
            classification: OverlayClassification::TerrainObject,
            source: MinimapCellRadarSource::TerrainObject,
        };
        assert_eq!(overlay_radar_color(terrain, &colors), Some([200, 200, 160]));

        assert_eq!(
            overlay_radar_color(overlay(147, 3, true, true, true), &colors),
            Some([0, 0, 0]),
            "missing CellAnim frame is black, never khaki",
        );
        let own_shp = HashMap::from([((102, 11), [9, 8, 7])]);
        assert_eq!(
            overlay_radar_color(overlay(102, 11, true, false, true), &own_shp),
            Some([170, 170, 130]),
            "stock no-CellAnim tiberium ignores its own overlay SHP",
        );

        let live_overlay = overlay(127, 4, false, false, false);
        assert_eq!(
            current_cell_radar_source(true, true, Some(live_overlay), [4, 5, 6], &colors),
            Some(([200, 200, 160], OverlayClassification::TerrainObject)),
        );
        assert_eq!(
            current_cell_radar_source(false, true, Some(live_overlay), [4, 5, 6], &colors),
            Some(([4, 5, 6], OverlayClassification::Bridge)),
        );
        assert_eq!(
            current_cell_radar_source(false, false, Some(live_overlay), [4, 5, 6], &colors),
            Some(([10, 30, 20], OverlayClassification::Other)),
            "a dirty visit must use the current OverlayData/header source",
        );
        assert_eq!(
            current_cell_radar_source(false, false, None, [4, 5, 6], &colors),
            None,
            "clearing an overlay restores the selected TMP source",
        );
    }

    #[test]
    fn terminal_bridge_overlays_use_the_current_header_frame_and_preserve_black() {

        let colors = HashMap::from([((100, 1), [11, 22, 33]), ((100, 4), [0, 0, 0])]);
        assert_eq!(
            overlay_radar_color(overlay(100, 1, false, false, false), &colors),
            Some([11, 22, 33]),
        );
        assert_eq!(
            overlay_radar_color(overlay(100, 4, false, false, false), &colors),
            Some([0, 0, 0]),
            "the terminal overlay retains its current frame and valid black",
        );
    }
}

#[cfg(test)]
pub(super) fn test_radar_session(
    mode: crate::sim::scenario_session::ScenarioGameMode,
) -> crate::sim::scenario_session::ScenarioSession {
    use crate::sim::scenario_session::{ScenarioDescriptor, ScenarioSession};
    let mut session = ScenarioSession::from_descriptor(&ScenarioDescriptor::default());
    session.set_game_mode(mode);
    session
}

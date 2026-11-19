use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

use crate::util::native_x87::{NativeF32Bits, NativeF64Bits, X87Chop53, X87Value};

use super::geometry::NativeRadarSurfaceGeometry;
use super::helpers::RadarCellIndex;
use crate::render::native_surface_format::RGB565;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct NativeRadarCellColors {
    pub cell: (u16, u16),
    pub left: [u8; 3],
    pub right: [u8; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct NativeRadarCellUpdate {
    pub base: NativeRadarCellColors,
    pub override_color: Option<[u8; 3]>,
}

pub(super) const DUMMY_CELL: u32 = u32::MAX;
pub(super) const NO_CELL: u32 = u32::MAX - 1;

#[derive(Debug, Clone, Default)]
pub(super) struct RadarShroudLattice {

    raised: Option<HashMap<u32, [u32; 2]>>,
}

impl RadarShroudLattice {
    pub fn new(terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid) -> Self {
        use crate::map::cell_index::NativeCellIdentity;
        let pack = |cell| match cell {
            NativeCellIdentity::Dummy => DUMMY_CELL,
            NativeCellIdentity::Real(index) => {
                let cell = &terrain.cells()[index];
                u32::from(cell.rx) | u32::from(cell.ry) << 16
            }
        };
        let raised = terrain
            .iter()
            .map(|cell| {
                let (first, next) =
                    crate::sim::vision::cell_shroud_lattice(terrain, (cell.rx, cell.ry));
                (
                    u32::from(cell.rx) | u32::from(cell.ry) << 16,
                    [pack(first), next.map_or(NO_CELL, pack)],
                )
            })
            .collect();
        Self {
            raised: Some(raised),
        }
    }

    pub fn texels(&self, pixel_cells: &[u32]) -> Vec<[u32; 2]> {
        pixel_cells
            .iter()
            .map(|&cell| match &self.raised {
                None => [cell, NO_CELL],
                Some(raised) => raised.get(&cell).copied().unwrap_or([DUMMY_CELL, NO_CELL]),
            })
            .collect()
    }
}

#[derive(Debug, Clone)]
pub(super) struct NativeRadarTerrainSurface {
    geometry: NativeRadarSurfaceGeometry,
    terrain_brightness: f32,
    base_cells: Vec<NativeRadarCellColors>,

    base_index: RadarCellIndex,
    overrides: BTreeMap<(u16, u16), [u8; 3]>,
    raw_rgb: Vec<[u8; 3]>,
    generated_rgb565: Vec<u16>,

    sampler: RadarSampler,

    pixel_cells: Vec<u32>,
    lattice: RadarShroudLattice,

    shroud_cells: Vec<[u32; 2]>,

    revision: u64,

    hd: Option<HdTerrain>,
    hd_revision: u64,
}

impl NativeRadarTerrainSurface {
    pub fn new(
        geometry: NativeRadarSurfaceGeometry,
        base_cells: Vec<NativeRadarCellColors>,
        overrides: BTreeMap<(u16, u16), [u8; 3]>,
        terrain_brightness: f32,
        lattice: RadarShroudLattice,
    ) -> Self {
        let raw_size = geometry.raw_size();
        let pixel_cells = geometry.visibility_cells();
        let generated_size = geometry.generated_size();
        let base_index = RadarCellIndex::new(base_cells.iter().map(|base| base.cell));
        let mut surface = Self {
            geometry,
            terrain_brightness,
            base_cells,
            base_index,
            overrides,
            raw_rgb: vec![[0; 3]; area(raw_size)],
            generated_rgb565: vec![0; area(generated_size)],
            sampler: RadarSampler::new(raw_size, generated_size),
            shroud_cells: lattice.texels(&pixel_cells),
            pixel_cells,
            lattice,
            revision: 0,
            hd: None,
            hd_revision: 0,
        };
        surface.rebuild();
        surface
    }

    pub const fn geometry(&self) -> NativeRadarSurfaceGeometry {
        self.geometry
    }

    pub const fn terrain_brightness(&self) -> f32 {
        self.terrain_brightness
    }

    pub fn generated_rgb565(&self) -> &[u16] {
        &self.generated_rgb565
    }

    pub const fn revision(&self) -> u64 {
        self.revision
    }

    pub fn shroud_cells(&self) -> &[[u32; 2]] {
        &self.shroud_cells
    }

    pub fn hd_shroud_cells(&self, scale: u32) -> Vec<[u32; 2]> {
        self.lattice
            .texels(&self.geometry.subdivided(scale).visibility_cells())
    }

    pub fn visibility_cell(&self, (x, y): (i32, i32)) -> (u16, u16) {
        let (width, height) = self.geometry.generated_size();
        if (0..width).contains(&x) && (0..height).contains(&y) {
            let packed = self.pixel_cells[(y * width + x) as usize];
            (packed as u16, (packed >> 16) as u16)
        } else {
            self.geometry.surface_pixel_to_visibility_cell((x, y))
        }
    }

    #[cfg(test)]
    pub(super) fn raw_rgb(&self) -> &[[u8; 3]] {
        &self.raw_rgb
    }

    pub fn set_hd_scale(&mut self, scale: Option<u32>) {
        if self.hd.as_ref().map(|hd| hd.scale) == scale {
            return;
        }
        self.hd = scale.map(|scale| HdTerrain::new(&self.raw_rgb, self.geometry, scale));
        self.hd_revision = self.hd_revision.wrapping_add(1);
    }

    pub fn hd_rgb565(&self) -> Option<(&[u16], u64)> {
        self.hd
            .as_ref()
            .map(|hd| (hd.rgb565.as_slice(), self.hd_revision))
    }

    pub fn set_cell_states(
        &mut self,
        changes: impl IntoIterator<Item = NativeRadarCellUpdate>,
    ) -> bool {
        let mut changed_cells = Vec::new();
        for update in changes {
            let (rx, ry) = update.base.cell;
            let mut changed = false;
            if let Some(slot) = self.base_index.slot(rx, ry) {
                let base = &mut self.base_cells[slot];
                changed |= *base != update.base;
                *base = update.base;
            }
            match update.override_color {
                Some(color) => {
                    changed |= self.overrides.insert(update.base.cell, color) != Some(color);
                }
                None => {
                    changed |= self.overrides.remove(&update.base.cell).is_some();
                }
            }
            if changed {
                changed_cells.push(update.base.cell);
            }
        }
        if changed_cells.is_empty() {
            return false;
        }

        let raw_size = self.geometry.raw_size();
        for &cell in &changed_cells {
            if let Some(slot) = self.base_index.slot(cell.0, cell.1) {
                let base = self.base_cells[slot];
                let (left, right) = self
                    .overrides
                    .get(&cell)
                    .map_or((base.left, base.right), |&color| (color, color));
                let origin = self.geometry.cell_to_raw_pixel(cell);
                if origin.0 == -1 {
                    fill_dirty_left_edge(&mut self.raw_rgb, raw_size, origin.1, right);
                } else {
                    fill_raw_cell(&mut self.raw_rgb, raw_size, origin, left, right);
                }
            }
        }
        let width = raw_size.0;
        for &cell in &changed_cells {
            let (x, y) = self.geometry.cell_to_raw_pixel(cell);
            let columns = x.max(0)..x.saturating_add(2).min(width);
            let rows = y..y.saturating_add(1);
            self.sampler.resample(
                &self.raw_rgb,
                &mut self.generated_rgb565,
                columns.clone(),
                rows.clone(),
            );
            if let Some(hd) = &mut self.hd {
                hd.sampler
                    .resample(&self.raw_rgb, &mut hd.rgb565, columns, rows);
            }
        }
        self.revision = self.revision.wrapping_add(1);
        if self.hd.is_some() {
            self.hd_revision = self.hd_revision.wrapping_add(1);
        }
        true
    }

    fn rebuild(&mut self) {
        self.raw_rgb.fill([0; 3]);
        let raw_size = self.geometry.raw_size();
        for cell in &self.base_cells {
            let (left, right) = self
                .overrides
                .get(&cell.cell)
                .map_or((cell.left, cell.right), |&color| (color, color));
            fill_raw_cell(
                &mut self.raw_rgb,
                raw_size,
                self.geometry.cell_to_raw_pixel(cell.cell),
                left,
                right,
            );
        }
        self.generated_rgb565 = self.sampler.generate(&self.raw_rgb);
        self.revision = self.revision.wrapping_add(1);
    }
}

fn area(size: (i32, i32)) -> usize {
    usize::try_from(size.0)
        .expect("positive radar width")
        .saturating_mul(usize::try_from(size.1).expect("positive radar height"))
}

fn fill_dirty_left_edge(raw: &mut [[u8; 3]], size: (i32, i32), y: i32, right: [u8; 3]) {
    let (width, height) = size;
    if y < 0 || y >= height || width < 1 {
        return;
    }
    if let Some(pixel) = raw.get_mut(y as usize * width as usize + 1) {
        *pixel = right;
    }
}

fn fill_raw_cell(
    raw: &mut [[u8; 3]],
    size: (i32, i32),
    origin: (i32, i32),
    left: [u8; 3],
    right: [u8; 3],
) {
    let (width, height) = size;
    if origin.1 < 0 || origin.1 >= height {
        return;
    }
    let row = origin.1 as usize * width as usize;
    if origin.0 == -1 {
        raw[row] = right;
    } else if origin.0 == width.wrapping_sub(1) {
        raw[row + origin.0 as usize] = left;
    } else if origin.0 >= 0 && origin.0.wrapping_add(1) < width {
        raw[row + origin.0 as usize] = left;
        raw[row + origin.0 as usize + 1] = right;
    }
}

#[derive(Debug, Clone)]
struct RadarSampler {
    raw_width: i32,
    y_step: f32,
    normalization: f32,
    columns: Vec<SampleSpan>,
    column_weights: Vec<Vec<X87Value>>,
    rows: Vec<SampleSpan>,
}

#[derive(Debug, Clone, Copy)]
struct SampleSpan {
    start: f32,

    end: X87Value,
    first: i32,
    last: i32,
}

impl SampleSpan {
    fn weight(self, source: i32, step: f32) -> X87Value {
        if self.last.wrapping_sub(self.first) <= 1 {
            load_f32(step)
        } else if source == self.first {
            X87Chop53::sub(
                X87Chop53::load_i32(source.wrapping_add(1)),
                load_f32(self.start),
            )
        } else if source == self.last.wrapping_sub(1) {
            X87Chop53::sub(self.end, X87Chop53::load_i32(source))
        } else {
            load_f32(1.0)
        }
    }
}

impl RadarSampler {
    fn new(raw_size: (i32, i32), generated_size: (i32, i32)) -> Self {
        let (raw_width, raw_height) = raw_size;
        let (generated_width, generated_height) = generated_size;
        let x_step = store_f32(
            X87Chop53::div(
                X87Chop53::load_i32(raw_width),
                X87Chop53::load_i32(generated_width),
            )
            .expect("positive generated radar width"),
        );
        let y_step_extended = X87Chop53::div(
            X87Chop53::load_i32(raw_height),
            X87Chop53::load_i32(generated_height),
        )
        .expect("positive generated radar height");
        let y_step = store_f32(y_step_extended);
        let normalization = store_f32(
            X87Chop53::div(
                load_f64(NativeF64Bits::ONE),

                X87Chop53::mul(y_step_extended, load_f32(x_step)),
            )
            .expect("positive native radar sample area"),
        );

        let mut columns = Vec::with_capacity(usize::try_from(generated_width).unwrap_or(0));
        let mut column_weights = Vec::with_capacity(columns.capacity());
        let mut x_start = 0.0f32;
        for _ in 0..generated_width {
            let x_end_extended = X87Chop53::add(load_f32(x_start), load_f32(x_step));
            let x_end = store_f32(x_end_extended);
            let span = SampleSpan {
                start: x_start,
                end: load_f32(x_end),
                first: native_ftol(load_f32(x_start)).min(raw_width),
                last: native_ftol(x_end_extended).wrapping_add(1).min(raw_width),
            };
            column_weights.push(
                (span.first..span.last)
                    .map(|source| span.weight(source, x_step))
                    .collect(),
            );
            columns.push(span);
            x_start = x_end;
        }
        let mut rows = Vec::with_capacity(usize::try_from(generated_height).unwrap_or(0));
        let mut y_start = 0.0f32;
        for _ in 0..generated_height {
            let y_end_extended = X87Chop53::add(load_f32(y_start), load_f32(y_step));
            rows.push(SampleSpan {
                start: y_start,
                end: y_end_extended,
                first: native_ftol(load_f32(y_start)).min(raw_height),
                last: native_ftol(y_end_extended).wrapping_add(1).min(raw_height),
            });
            y_start = store_f32(y_end_extended);
        }
        Self {
            raw_width,
            y_step,
            normalization,
            columns,
            column_weights,
            rows,
        }
    }

    fn fill_row_weights(&self, row: SampleSpan, weights: &mut Vec<X87Value>) {
        weights.clear();
        weights.extend((row.first..row.last).map(|source| row.weight(source, self.y_step)));
    }

    fn generate(&self, raw: &[[u8; 3]]) -> Vec<u16> {
        let mut output = Vec::with_capacity(self.columns.len() * self.rows.len());
        let mut y_weights = Vec::new();
        for &row in &self.rows {
            self.fill_row_weights(row, &mut y_weights);
            for column in 0..self.columns.len() {
                output.push(self.sample(raw, column, row, &y_weights));
            }
        }
        output
    }

    fn sample(
        &self,
        raw: &[[u8; 3]],
        column: usize,
        row: SampleSpan,
        y_weights: &[X87Value],
    ) -> u16 {
        let span = self.columns[column];
        let x_weights = &self.column_weights[column];
        let normalization = load_f32(self.normalization);
        let mut accum = [X87Chop53::load_i32(0); 3];
        for (dy, &y_weight) in y_weights.iter().enumerate() {
            let source_y = row.first + dy as i32;
            for (dx, &x_weight) in x_weights.iter().enumerate() {
                let source_x = span.first + dx as i32;
                let weight = X87Chop53::mul(X87Chop53::mul(x_weight, y_weight), normalization);
                let sample = raw[(source_y * self.raw_width + source_x) as usize];
                for channel in 0..3 {
                    accum[channel] = X87Chop53::add(
                        accum[channel],
                        X87Chop53::mul(X87Chop53::load_i32(sample[channel] as i32), weight),
                    );
                }
            }
        }

        RGB565.pack_rgb8([
            channel_to_u8(accum[0]),
            channel_to_u8(accum[1]),
            channel_to_u8(accum[2]),
        ])
    }

    fn resample(&self, raw: &[[u8; 3]], output: &mut [u16], columns: Range<i32>, rows: Range<i32>) {
        let width = self.columns.len();
        let columns = Self::reaching(&self.columns, columns);
        let mut y_weights = Vec::new();
        for row in Self::reaching(&self.rows, rows) {
            self.fill_row_weights(self.rows[row], &mut y_weights);
            for column in columns.clone() {
                output[row * width + column] = self.sample(raw, column, self.rows[row], &y_weights);
            }
        }
    }

    fn reaching(spans: &[SampleSpan], range: Range<i32>) -> Range<usize> {
        spans.partition_point(|span| span.last <= range.start)
            ..spans.partition_point(|span| span.first < range.end)
    }
}

#[derive(Debug, Clone)]
struct HdTerrain {
    scale: u32,
    sampler: RadarSampler,
    rgb565: Vec<u16>,
}

impl HdTerrain {
    fn new(raw: &[[u8; 3]], geometry: NativeRadarSurfaceGeometry, scale: u32) -> Self {
        let sampler = RadarSampler::new(
            geometry.raw_size(),
            geometry.subdivided(scale).generated_size(),
        );
        let rgb565 = sampler.generate(raw);
        Self {
            scale,
            sampler,
            rgb565,
        }
    }
}

fn channel_to_u8(accum: X87Value) -> u8 {
    let biased = X87Chop53::add(accum, load_f64(NativeF64Bits::HALF));
    native_ftol(biased).min(255) as u8
}

fn load_f32(value: f32) -> X87Value {
    X87Chop53::load_f32(NativeF32Bits::from_bits(value.to_bits()))
        .expect("native radar sample f32 remains finite")
}

fn load_f64(value: NativeF64Bits) -> X87Value {
    X87Chop53::load_f64(value).expect("native radar sample f64 remains finite")
}

fn store_f32(value: X87Value) -> f32 {
    f32::from_bits(
        X87Chop53::store_f32(value)
            .expect("native radar sample remains finite")
            .bits(),
    )
}

fn native_ftol(value: X87Value) -> i32 {
    X87Chop53::ftol_i64(value).expect("native radar sample fits i32") as i32
}

#[cfg(all(test, tests_render_a_r))]
#[path = "terrain_tests.rs"]
mod tests;

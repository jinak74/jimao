use super::{HvaFile, Mat4, Vec3, VxlFile};
use crate::util::native_affine::{ftol, load, matrix_product, store, transform_point};
use crate::util::native_x87::X87Chop53 as Fpu;

const ORIENTATIONS: [[i32; 8]; 8] = [
    [0, 3, 1, 4, 1, 1, -1, -1],
    [1, 2, 0, 5, 1, 0, -1, 1],
    [2, 1, 3, 6, 0, 0, 1, 1],
    [3, 0, 2, 7, 0, 1, 1, -1],
    [4, 7, 5, 0, 1, 1, -1, -1],
    [5, 6, 4, 1, 1, 0, -1, 1],
    [6, 5, 7, 2, 0, 0, 1, 1],
    [7, 4, 6, 3, 0, 1, 1, -1],
];

#[derive(Debug, Clone)]
pub(crate) struct RasterParams {
    pub column_steps: [i32; 3],
    pub origin_xy: [u16; 2],
    pub axis_xy: [[i16; 2]; 3],

    pub origin_z: u16,
    pub axis_z: [i16; 3],
    pub sizes: [u8; 3],
    pub reverse: bool,
}

#[derive(Debug)]
pub(super) struct Section {

    pub limb_index: usize,
    #[cfg(test)]
    pub matrix: Mat4,
    #[cfg(test)]
    pub hva_matrix: Option<Mat4>,
    pub corners: [Vec3; 8],
    #[cfg(test)]
    pub minimum: Vec3,
    pub maximum: Vec3,
    pub corner_index: usize,
    pub params: RasterParams,
}

#[derive(Debug)]
pub(super) struct Geometry {
    pub sections: Vec<Section>,

    pub paint_order: Vec<usize>,

    pub use_buffer: bool,

    pub rect: [i32; 6],
}

pub(super) fn prepare_geometry(
    vxl: &VxlFile,
    hva: Option<&HvaFile>,
    frame: u32,
    draw_matrix: Mat4,
    use_buffer: bool,
    section: Option<usize>,
) -> Option<Geometry> {
    let scale = vxl.limbs.first()?.scale;
    let indices = super::section_indices(vxl, section)?;
    let mut sections = Vec::with_capacity(indices.len());
    let mut minimum = Vec3::splat(10000.0);
    let mut maximum = Vec3::splat(-10000.0);
    for index in indices {
        let limb = &vxl.limbs[index];
        let sizes = [limb.size_x, limb.size_y, limb.size_z];
        if sizes.contains(&0) {
            return None;
        }
        let hva_matrix = if let Some(hva) = hva {
            let mut raw = *hva.get_transform(frame, index as u32)?;

            for column in [3, 7, 11] {
                raw[column] = store(Fpu::mul(load(raw[column])?, load(scale)?))?;
            }
            Some(super::hva_to_mat4(&raw, 1.0))
        } else {
            None
        };
        let model = match hva_matrix {
            Some(hva) => matrix_product(draw_matrix, hva)?,
            None => draw_matrix,
        };
        let matrix = matrix_product(Mat4::IDENTITY, model)?;
        let [lo_x, lo_y, lo_z, hi_x, hi_y, hi_z] = limb.bounds;
        let raw_corners = [
            Vec3::new(hi_x, hi_y, lo_z),
            Vec3::new(hi_x, lo_y, lo_z),
            Vec3::new(lo_x, lo_y, lo_z),
            Vec3::new(lo_x, hi_y, lo_z),
            Vec3::new(hi_x, hi_y, hi_z),
            Vec3::new(hi_x, lo_y, hi_z),
            Vec3::new(lo_x, lo_y, hi_z),
            Vec3::new(lo_x, hi_y, hi_z),
        ];
        let mut corners = [Vec3::ZERO; 8];
        let mut lo = Vec3::splat(10000.0);
        let mut hi = Vec3::splat(-10000.0);
        let mut corner_index = 0;
        for (i, corner) in raw_corners.into_iter().enumerate() {
            let mut point = transform_point(matrix, corner)?;
            point.y = -point.y;
            if point.z < lo.z {
                corner_index = i;
            }
            for axis in 0..3 {

                if point[axis] < lo[axis] {
                    lo[axis] = point[axis];
                }
                if point[axis] > hi[axis] {
                    hi[axis] = point[axis];
                }
            }
            corners[i] = point;
        }
        for axis in 0..3 {
            if lo[axis] < minimum[axis] {
                minimum[axis] = lo[axis];
            }
            if hi[axis] > maximum[axis] {
                maximum[axis] = hi[axis];
            }
        }
        sections.push(Section {
            limb_index: index,
            #[cfg(test)]
            matrix,
            #[cfg(test)]
            hva_matrix,
            corners,
            #[cfg(test)]
            minimum: lo,
            maximum: hi,
            corner_index,
            params: RasterParams {
                column_steps: [0; 3],
                origin_xy: [0; 2],
                axis_xy: [[0; 2]; 3],
                origin_z: 0,
                axis_z: [0; 3],
                sizes,
                reverse: corner_index >= 4,
            },
        });
    }
    let mut center = Vec3::ZERO;
    let mut rect = [0i32; 6];
    for axis in 0..3 {
        center[axis] = store(Fpu::mul(
            Fpu::add(load(minimum[axis])?, load(maximum[axis])?),
            load(0.5)?,
        ))?;
        if axis < 2 {
            let extent = ftol(Fpu::sub(load(maximum[axis])?, load(minimum[axis])?))?;
            rect[axis + 4] = extent.checked_add(8)?;
            rect[axis + 2] = 124 - extent / 2;
            rect[axis] = ftol(load(center[axis])?)? - rect[axis + 4] / 2;
        }
    }
    for section in &mut sections {
        let table = ORIENTATIONS[section.corner_index];
        let origin = section.corners[table[0] as usize];
        let [nx, ny, _nz] = section.params.sizes.map(i32::from);
        section.params.column_steps = [
            table[4] * (nx - 1) + table[5] * (ny - 1) * nx,
            table[6],
            table[7] * nx,
        ];

        for axis in 0..if use_buffer { 3 } else { 2 } {
            let centered = Fpu::sub(
                Fpu::add(load(origin[axis])?, load(128.0)?),
                load(center[axis])?,
            );
            let origin_word = ftol(Fpu::mul(centered, load(256.0)?))? as u16;
            match axis {
                2 => section.params.origin_z = origin_word,
                _ => section.params.origin_xy[axis] = origin_word,
            }
            for grid_axis in 0..3 {
                let edge = section.corners[table[grid_axis + 1] as usize];
                let difference = Fpu::sub(load(edge[axis])?, load(origin[axis])?);
                let step = Fpu::div(
                    difference,
                    Fpu::load_i32(i32::from(section.params.sizes[grid_axis])),
                )
                .ok()?;
                let step = ftol(Fpu::mul(step, load(256.0)?))? as i16;
                match axis {
                    2 => section.params.axis_z[grid_axis] = step,
                    _ => section.params.axis_xy[grid_axis][axis] = step,
                }
            }
        }
    }
    let mut paint_order: Vec<usize> = (0..sections.len()).collect();

    for i in 0..paint_order.len() {
        for j in i + 1..paint_order.len() {
            if sections[paint_order[i]].maximum.z > sections[paint_order[j]].maximum.z {
                paint_order.swap(i, j);
            }
        }
    }
    Some(Geometry {
        sections,
        paint_order,
        use_buffer,
        rect,
    })
}

impl Geometry {

    pub fn raster_order(&self) -> impl Iterator<Item = usize> + '_ {
        let last = self.paint_order.len().wrapping_sub(1);
        (0..self.paint_order.len())
            .map(move |step| self.paint_order[if self.use_buffer { last - step } else { step }])
    }

    fn paint(
        &self,
        vxl: &VxlFile,
        pages: &[u8; 256],
        vpl: Option<&super::VplFile>,
        mut emit: impl FnMut(PaintWrite, u8),
    ) -> Option<()> {
        for index in self.raster_order() {
            let section = &self.sections[index];
            paint_section(
                &vxl.limbs[section.limb_index],
                section,
                pages,
                vpl,
                self.use_buffer,
                &mut emit,
            )?;
        }
        Some(())
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct PaintWrite {
    pub address: u16,
    pub color: u8,

    pub depth: f32,

    pub half: u8,
}

pub(crate) struct PreparedDraw {
    pub writes: Vec<PaintWrite>,
    pub rect: [i32; 6],

    #[cfg(test)]
    pub depth_map: Option<Vec<u8>>,
}

fn pair(x: i32, y: i32) -> u32 {
    u32::from(x as u16) | (u32::from(y as u16) << 16)
}

#[derive(Clone, Copy)]
enum Cursor {

    Packed(u32),

    Split([u16; 3]),
}

impl Cursor {

    fn address(self) -> u16 {
        match self {
            Self::Packed(point) => (((point >> 8) & 0xff) | ((point >> 16) & 0xff00)) as u16,
            Self::Split([x, y, _]) => (y & 0xff00) | (x >> 8),
        }
    }

    fn half(self) -> u8 {
        match self {
            Self::Packed(point) => (((point >> 7) & 1) | ((point >> 22) & 2)) as u8,
            Self::Split([x, y, _]) => (((x >> 7) & 1) | ((y >> 6) & 2)) as u8,
        }
    }
}

fn column_offset(body: &[u8], table: usize, column: usize) -> Option<i32> {
    let offset = table.checked_add(column.checked_mul(4)?)?;
    Some(i32::from_le_bytes(
        body.get(offset..offset.checked_add(4)?)?.try_into().ok()?,
    ))
}

fn paint_section(
    limb: &super::VxlLimb,
    section: &Section,
    pages: &[u8; 256],
    vpl: Option<&super::VplFile>,
    use_buffer: bool,
    emit: &mut impl FnMut(PaintWrite, u8),
) -> Option<()> {
    let spans = limb.native_spans.as_ref()?;
    let body = &spans.body;
    let params = &section.params;
    let [nx, ny, nz] = params.sizes.map(usize::from);
    let origin = pair(
        i32::from(params.origin_xy[0]),
        i32::from(params.origin_xy[1]),
    );
    let strides = params
        .axis_xy
        .map(|[x, y]| pair(i32::from(x), i32::from(y)));
    let [dx, dy] = params.axis_xy[2].map(i32::from);
    let split_origin = [params.origin_xy[0], params.origin_xy[1], params.origin_z];
    let split_axes: [[u16; 3]; 3] = std::array::from_fn(|grid| {
        let [x, y] = params.axis_xy[grid];
        [x as u16, y as u16, params.axis_z[grid] as u16]
    });

    let skip_by = |cursor: Cursor, skip: usize| match cursor {
        Cursor::Packed(point) => {
            Cursor::Packed(point.wrapping_add(pair(skip as i32 * dx, skip as i32 * dy)))
        }
        Cursor::Split(words) => Cursor::Split(std::array::from_fn(|c| {
            words[c].wrapping_add((skip as u16).wrapping_mul(split_axes[2][c]))
        })),
    };
    let step = |cursor: Cursor| match cursor {
        Cursor::Packed(point) => Cursor::Packed(point.wrapping_add(strides[2])),
        Cursor::Split(words) => Cursor::Split(std::array::from_fn(|c| {
            words[c].wrapping_add(split_axes[2][c])
        })),
    };
    let orientation = ORIENTATIONS[section.corner_index];
    let corner = section.corners[orientation[0] as usize];

    let depth_steps: [f32; 3] = std::array::from_fn(|axis| {
        (section.corners[orientation[axis + 1] as usize].z - corner.z)
            / f32::from(params.sizes[axis])
    });
    for y in 0..ny {
        for x in 0..nx {
            let column = params.column_steps[0]
                + y as i32 * params.column_steps[2]
                + x as i32 * params.column_steps[1];
            let column = usize::try_from(column).ok()?;
            if column >= nx * ny {
                return None;
            }
            let table = if params.reverse {
                spans.end_offset
            } else {
                spans.start_offset
            };
            let offset = column_offset(body, table, column)?;
            if offset < 0 {
                continue;
            }
            let mut pos = spans.data_offset.checked_add(offset as usize)?;
            let mut cursor = if use_buffer {
                Cursor::Split(std::array::from_fn(|c| {
                    split_origin[c]
                        .wrapping_add(split_axes[1][c].wrapping_mul(y as u16))
                        .wrapping_add(split_axes[0][c].wrapping_mul(x as u16))
                }))
            } else {
                Cursor::Packed(
                    origin
                        .wrapping_add(strides[1].wrapping_mul(y as u32))
                        .wrapping_add(strides[0].wrapping_mul(x as u32)),
                )
            };
            let mut z = 0usize;
            while z < nz {
                let (skip, count) = if params.reverse {
                    let count = usize::from(*body.get(pos)?);
                    pos = pos.checked_sub(1)?;
                    (0, count)
                } else {
                    let skip = usize::from(*body.get(pos)?);
                    let count = usize::from(*body.get(pos.checked_add(1)?)?);
                    pos = pos.checked_add(2)?;
                    (skip, count)
                };
                z = z.checked_add(skip)?;
                if z.checked_add(count)? > nz {
                    return None;
                }

                cursor = skip_by(cursor, skip);
                for _ in 0..count {
                    let (color, normal) = if params.reverse {
                        let normal = *body.get(pos)?;
                        let color = *body.get(pos.checked_sub(1)?)?;
                        pos = pos.checked_sub(2)?;
                        (color, normal)
                    } else {
                        let color = *body.get(pos)?;
                        let normal = *body.get(pos.checked_add(1)?)?;
                        pos = pos.checked_add(2)?;
                        (color, normal)
                    };
                    let color = vpl.map_or(color, |vpl| {
                        vpl.get_palette_index(pages[usize::from(normal)], color)
                    });
                    let write = PaintWrite {
                        address: cursor.address(),
                        half: cursor.half(),
                        color,
                        depth: corner.z
                            + x as f32 * depth_steps[0]
                            + y as f32 * depth_steps[1]
                            + z as f32 * depth_steps[2],
                    };
                    let z_byte = match cursor {
                        Cursor::Packed(_) => 0,
                        Cursor::Split([.., word]) => (word >> 8) as u8,
                    };
                    emit(write, z_byte);
                    cursor = step(cursor);
                    z += 1;
                }
                if params.reverse {

                    pos = pos.checked_sub(1)?;
                    let skip = usize::from(*body.get(pos)?);

                    pos = pos.saturating_sub(1);
                    z = z.checked_add(skip)?;
                    if z > nz {
                        return None;
                    }
                    cursor = skip_by(cursor, skip);
                } else {

                    body.get(pos)?;
                    pos = pos.checked_add(1)?;
                }
            }
        }
    }
    Some(())
}

fn prepare_lit(
    vxl: &VxlFile,
    hva: Option<&HvaFile>,
    params: &super::VxlRenderParams,
) -> Option<(Geometry, [u8; 256])> {
    if params.scale != 1.0
        || super::section_indices(vxl, params.section)?
            .any(|index| vxl.limbs[index].native_spans.is_none())
    {
        return None;
    }
    let draw_matrix =
        super::voxel_params_draw_rotation(params, super::voxel_facing_step(params.facing));
    let geometry = prepare_geometry(
        vxl,
        hva,
        params.frame,
        draw_matrix,
        params.use_buffer,
        params.section,
    )?;

    let normals_mode = vxl.limbs.first()?.normals_mode;
    let rotation = glam::Mat3::from_mat4(draw_matrix);
    Some((geometry, params.lighting.pages(normals_mode, rotation)))
}

pub(crate) fn crop_fits([_, _, x, y, width, height]: [i32; 6]) -> bool {
    x >= 0
        && y >= 0
        && width > 0
        && height > 0
        && x.checked_add(width).is_some_and(|right| right <= 256)
        && y.checked_add(height).is_some_and(|bottom| bottom <= 256)
}

#[inline]
fn store_buffered_depth(map: &mut [u8], address: u16, z: u8) -> bool {
    let first = usize::from(address);
    if z <= map[first] {
        return false;
    }
    map[first] = z;
    if let Some(next) = address.checked_add(1) {
        map[usize::from(next)] = z;
    }
    true
}

#[derive(Clone, Copy)]
struct BufferedVoxel {
    address: u16,
    color: u8,
    z: u8,
}

struct DepthRow {
    start: u16,
    len: u16,
}

impl DepthRow {
    fn addresses(&self) -> std::ops::Range<usize> {
        let start = usize::from(self.start);
        start..start + usize::from(self.len)
    }
}

pub(crate) struct BufferedVoxelRaster {
    rect: [i32; 6],
    voxels: Box<[BufferedVoxel]>,
    clean_rows: Box<[DepthRow]>,
    clean_depth: Box<[u8]>,
}

impl BufferedVoxelRaster {

    pub(crate) const MAX_BYTES: usize = 8 * 1024 * 1024;

    pub(crate) fn prepare(
        vxl: &VxlFile,
        hva: Option<&HvaFile>,
        params: &super::VxlRenderParams,
        vpl: Option<&super::VplFile>,
    ) -> Option<Self> {
        if !params.use_buffer {
            return None;
        }
        let (geometry, pages) = prepare_lit(vxl, hva, params)?;
        if !crop_fits(geometry.rect) {
            return None;
        }

        let max_candidates =
            (Self::MAX_BYTES - 65536 - 256 * size_of::<DepthRow>() - size_of::<Self>())
                / size_of::<BufferedVoxel>();
        let volume = geometry.sections.iter().try_fold(0usize, |sum, section| {
            let [x, y, z] = section.params.sizes.map(usize::from);
            sum.checked_add(x * y * z)
        })?;
        if volume > max_candidates {
            return None;
        }
        let mut voxels = Vec::new();
        let mut clean = vec![0u8; 65536];
        geometry.paint(vxl, &pages, vpl, |write, z| {

            if z != 0 {
                voxels.push(BufferedVoxel {
                    address: write.address,
                    color: write.color,
                    z,
                });
                store_buffered_depth(&mut clean, write.address, z);
            }
        })?;

        let mut clean_rows = Vec::new();
        let mut clean_depth = Vec::new();
        for (y, row) in clean.chunks_exact(256).enumerate() {
            if let (Some(left), Some(right)) = (
                row.iter().position(|&z| z != 0),
                row.iter().rposition(|&z| z != 0),
            ) {
                clean_rows.push(DepthRow {
                    start: (y * 256 + left) as u16,
                    len: (right + 1 - left) as u16,
                });
                clean_depth.extend_from_slice(&row[left..=right]);
            }
        }
        Some(Self {
            rect: geometry.rect,
            voxels: voxels.into_boxed_slice(),
            clean_rows: clean_rows.into_boxed_slice(),
            clean_depth: clean_depth.into_boxed_slice(),
        })
    }

    pub(crate) fn rect(&self) -> [i32; 6] {
        self.rect
    }

    pub(crate) fn bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + std::mem::size_of_val(self.voxels.as_ref())
            + std::mem::size_of_val(self.clean_rows.as_ref())
            + self.clean_depth.len()
    }

    pub(crate) fn apply(&self, depth: &mut super::DepthMap, mut accepted: Option<&mut Vec<u32>>) {
        if accepted.is_none()
            && self
                .clean_rows
                .iter()
                .all(|row| depth[row.addresses()].iter().all(|&z| z == 0))
        {
            let mut source = self.clean_depth.as_ref();
            for row in &self.clean_rows {
                let (values, rest) = source.split_at(usize::from(row.len));
                depth[row.addresses()].copy_from_slice(values);
                source = rest;
            }
            return;
        }
        for voxel in &self.voxels {
            if store_buffered_depth(depth, voxel.address, voxel.z)
                && let Some(accepted) = accepted.as_deref_mut()
            {
                accepted.push(u32::from(voxel.address) | (u32::from(voxel.color) << 16));
            }
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct NativeRaster {
    pub sections: Vec<(usize, RasterParams)>,
    pub pages: [u8; 256],
    pub rect: [i32; 6],
}

pub(super) fn prepare_raster(
    vxl: &VxlFile,
    hva: Option<&HvaFile>,
    params: &super::VxlRenderParams,
) -> Option<NativeRaster> {
    if params.use_buffer {
        return None;
    }
    let (geometry, pages) = prepare_lit(vxl, hva, params)?;
    if !crop_fits(geometry.rect) {
        return None;
    }
    Some(NativeRaster {
        sections: geometry
            .raster_order()
            .map(|index| {
                let section = &geometry.sections[index];
                (section.limb_index, section.params.clone())
            })
            .collect(),
        pages,
        rect: geometry.rect,
    })
}

struct ColumnRuns {
    voxels: Vec<[u8; 2]>,
    runs: Vec<(u8, u16, u16)>,
}

fn forward_runs(body: &[u8], mut pos: usize, nz: usize, scratch: &mut ColumnRuns) -> Option<()> {
    scratch.voxels.clear();
    scratch.runs.clear();
    let mut z = 0usize;
    while z < nz {
        let skip = *body.get(pos)?;
        let count = usize::from(*body.get(pos.checked_add(1)?)?);
        pos = pos.checked_add(2)?;
        z = z.checked_add(usize::from(skip))?;
        if z.checked_add(count)? > nz {
            return None;
        }
        let start = u16::try_from(scratch.voxels.len()).ok()?;
        let len = u16::try_from(count).ok()?;
        for _ in 0..count {
            scratch
                .voxels
                .push([*body.get(pos)?, *body.get(pos.checked_add(1)?)?]);
            pos = pos.checked_add(2)?;
        }
        z += count;
        body.get(pos)?;
        pos = pos.checked_add(1)?;
        scratch.runs.push((skip, start, len));
    }
    Some(())
}

fn backward_matches(body: &[u8], mut pos: usize, nz: usize, forward: &ColumnRuns) -> Option<()> {
    let mut z = 0usize;
    let mut index = forward.runs.len();
    while z < nz {
        if index == 0 {
            return None;
        }
        index -= 1;
        let (expected_skip, start, len) = forward.runs[index];
        let count = usize::from(*body.get(pos)?);
        pos = pos.checked_sub(1)?;
        let len = usize::from(len);
        if z.checked_add(count)? > nz || count != len {
            return None;
        }
        let voxels = &forward.voxels[usize::from(start)..usize::from(start) + len];
        for offset in 0..count {
            let normal = *body.get(pos)?;
            let color = *body.get(pos.checked_sub(1)?)?;
            pos = pos.checked_sub(2)?;
            let [expected_color, expected_normal] = voxels[count - 1 - offset];
            if color != expected_color || normal != expected_normal {
                return None;
            }
        }
        z += count;
        pos = pos.checked_sub(1)?;
        let skip = *body.get(pos)?;
        pos = pos.saturating_sub(1);
        z = z.checked_add(usize::from(skip))?;
        if z > nz || skip != expected_skip {
            return None;
        }
    }
    (index == 0).then_some(())
}

pub(crate) struct SectionVoxels {
    pub voxels: Vec<[u32; 3]>,
    pub skips: Vec<u8>,
}

pub(crate) fn section_voxels(limb: &super::VxlLimb) -> Option<SectionVoxels> {
    let spans = limb.native_spans.as_ref()?;
    let body = &spans.body[..];
    let [nx, ny, nz] = [limb.size_x, limb.size_y, limb.size_z].map(usize::from);
    let column_cap = nz.max(1);
    let body_cap = body.len() / 2;
    let mut voxels = Vec::with_capacity(body_cap);
    let mut skips = Vec::with_capacity(body_cap);
    let mut forward = ColumnRuns {
        voxels: Vec::with_capacity(column_cap),
        runs: Vec::with_capacity(column_cap),
    };
    for column in 0..nx * ny {
        let start = column_offset(body, spans.start_offset, column)?;
        let end = column_offset(body, spans.end_offset, column)?;
        if start < 0 && end < 0 {
            continue;
        }
        forward_runs(
            body,
            spans
                .data_offset
                .checked_add(usize::try_from(start).ok()?)?,
            nz,
            &mut forward,
        )?;
        backward_matches(
            body,
            spans.data_offset.checked_add(usize::try_from(end).ok()?)?,
            nz,
            &forward,
        )?;
        let count: usize = forward.runs.iter().map(|run| usize::from(run.2)).sum();
        if count > 255 || forward.runs.len() > 255 {
            return None;
        }
        let first_skip = u32::try_from(skips.len()).ok()?;
        let run_count = forward.runs.len() as u8;
        skips.extend(forward.runs.iter().map(|run| run.0));
        let mut place = 0u8;
        for (index, &(_, voxel_start, voxel_len)) in forward.runs.iter().enumerate() {
            let voxel_start = usize::from(voxel_start);
            let voxel_len = usize::from(voxel_len);
            for &[color, normal] in &forward.voxels[voxel_start..voxel_start + voxel_len] {
                voxels.push([
                    u32::from_le_bytes([(column % nx) as u8, (column / nx) as u8, color, normal]),
                    u32::from_le_bytes([place, count as u8, index as u8, run_count]),
                    first_skip,
                ]);
                place += 1;
            }
        }
    }
    Some(SectionVoxels { voxels, skips })
}

pub(super) fn prepare_draw(
    vxl: &VxlFile,
    hva: Option<&HvaFile>,
    params: &super::VxlRenderParams,
    vpl: Option<&super::VplFile>,
    depth: Option<&mut super::DepthMap>,
) -> Option<PreparedDraw> {
    let (geometry, pages) = prepare_lit(vxl, hva, params)?;
    let mut writes = Vec::with_capacity(vxl.limbs.iter().map(|limb| limb.voxels.len()).sum());
    let mut clear = Vec::new();
    let mut depth_map = geometry.use_buffer.then(|| match depth {
        Some(map) => &mut map[..],
        None => {
            clear = vec![0u8; 65536];
            &mut clear[..]
        }
    });
    geometry.paint(vxl, &pages, vpl, |write, z| {
        if let Some(map) = depth_map.as_deref_mut() {
            if store_buffered_depth(map, write.address, z) {
                writes.push(write);
                if let Some(next) = write.address.checked_add(1) {
                    writes.push(PaintWrite {
                        address: next,
                        ..write
                    });
                }
            }
        } else {
            writes.push(write);
        }
    })?;
    Some(PreparedDraw {
        writes,
        rect: geometry.rect,
        #[cfg(test)]
        depth_map: depth_map.map(|map| map.to_vec()),
    })
}

impl PreparedDraw {

    pub(crate) fn crop_indices(&self, visibility: &[u8]) -> Option<Vec<u8>> {
        let [_, _, x, y, width, height] = self.rect;
        if visibility.len() != 65536 || !crop_fits(self.rect) {
            return None;
        }
        let mut pixels = Vec::with_capacity((width * height) as usize);
        for row in y..y + height {
            let start = (row * 256 + x) as usize;
            pixels.extend_from_slice(&visibility[start..start + width as usize]);
        }
        Some(pixels)
    }

    pub(crate) fn render_cpu(&self) -> Option<super::VxlSprite> {
        let mut visibility = vec![0u8; 65536];
        let mut depth = vec![f32::NEG_INFINITY; 65536];
        for write in &self.writes {
            let index = usize::from(write.address);
            visibility[index] = write.color;
            depth[index] = if write.color == 0 {
                f32::NEG_INFINITY
            } else {
                write.depth
            };
        }
        let palette_indices = self.crop_indices(&visibility)?;
        let [offset_x, offset_y, x, y, width, height] = self.rect;
        let mut cropped_depth = Vec::with_capacity(palette_indices.len());
        for row in y..y + height {
            let start = (row * 256 + x) as usize;
            cropped_depth.extend_from_slice(&depth[start..start + width as usize]);
        }
        let hd = super::hd_voxels().then(|| std::sync::Arc::new(self.render_hd()));
        Some(super::VxlSprite {
            palette_indices,
            depth: cropped_depth,
            width: width as u32,
            height: height as u32,
            offset_x: offset_x as f32,
            offset_y: offset_y as f32,
            hd,
        })
    }

    fn render_hd(&self) -> super::VxlHd {
        const SIDE: usize = 512;
        let mut visibility = vec![0u8; SIDE * SIDE];
        let mut depth = vec![f32::NEG_INFINITY; SIDE * SIDE];
        for write in &self.writes {
            let x = usize::from(write.address & 0xff) * 2 + usize::from(write.half & 1);
            let y = usize::from(write.address >> 8) * 2 + usize::from(write.half >> 1);
            let z = if write.color == 0 {
                f32::NEG_INFINITY
            } else {
                write.depth
            };
            for (px, py) in [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)] {
                if px < SIDE && py < SIDE {
                    visibility[py * SIDE + px] = write.color;
                    depth[py * SIDE + px] = z;
                }
            }
        }
        let [_, _, x, y, width, height] = self.rect.map(|v| v.max(0) as usize);
        let mut palette_indices = Vec::with_capacity(4 * width * height);
        let mut cropped_depth = Vec::with_capacity(4 * width * height);
        for row in 2 * y..2 * (y + height) {
            let start = (row * SIDE + 2 * x).min(SIDE * SIDE);
            let end = (start + 2 * width).min((row + 1) * SIDE).min(SIDE * SIDE);
            palette_indices.extend_from_slice(&visibility[start..end]);
            cropped_depth.extend_from_slice(&depth[start..end]);
            palette_indices.resize(palette_indices.len() + (2 * width - (end - start)), 0);
            cropped_depth.resize(
                cropped_depth.len() + (2 * width - (end - start)),
                f32::NEG_INFINITY,
            );
        }
        super::VxlHd {
            palette_indices,
            depth: cropped_depth,
        }
    }
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn hd_picture_places_each_store_on_its_half_pixel() {
        let write = |x: u16, y: u16, half: u8, color: u8| PaintWrite {
            address: y << 8 | x,
            color,
            depth: 0.0,
            half,
        };
        let draw = PreparedDraw {

            writes: vec![
                write(1, 1, 3, 5),
                write(0, 0, 0, 7),
                write(3, 3, 0, 9),
                write(3, 3, 0, 0),
            ],
            rect: [0, 0, 0, 0, 4, 4],
            depth_map: None,
        };
        let hd = draw.render_hd();
        assert_eq!(hd.palette_indices.len(), 64);
        let at = |x: usize, y: usize| hd.palette_indices[y * 8 + x];
        for (x, y) in [(3, 3), (4, 3), (3, 4), (4, 4)] {
            assert_eq!(at(x, y), 5);
        }
        for (x, y) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            assert_eq!(at(x, y), 7);
        }
        assert_eq!(at(2, 2), 0);
        assert_eq!(at(5, 5), 0);
        assert_eq!(at(6, 6), 0);
        assert_eq!(at(7, 7), 0);
        assert_eq!(hd.palette_indices.iter().filter(|&&c| c != 0).count(), 8);
    }

    fn bytes(hex: &str) -> Vec<u8> {
        hex.as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    }

    fn words(value: &Value) -> Vec<u32> {
        value
            .as_array()
            .unwrap()
            .iter()
            .map(|word| word.as_u64().unwrap() as u32)
            .collect()
    }

    fn matrix_bits(matrix: Mat4) -> Vec<u32> {
        (0..3)
            .flat_map(|row| (0..4).map(move |col| matrix.col(col)[row].to_bits()))
            .collect()
    }

    fn compare_native_render(
        vxl: &VxlFile,
        hva: Option<&HvaFile>,
        vpl: &super::super::VplFile,
        params: &super::super::VxlRenderParams,
        matrix: Mat4,
        case: &Value,
        label: &str,
    ) -> (usize, usize) {
        let mut backward = 0;
        assert_eq!(
            matrix_bits(matrix),
            words(&case["input_matrix_bits"]),
            "{label} production draw matrix"
        );
        let geometry =
            prepare_geometry(vxl, hva, 0, matrix, params.use_buffer, params.section).unwrap();
        let expected_rect: Vec<i32> = case["rect"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_i64().unwrap() as i32)
            .collect();
        assert_eq!(
            geometry.rect.as_slice(),
            expected_rect,
            "{label} all six crop outputs"
        );
        assert_eq!(
            geometry
                .paint_order
                .iter()
                .map(|i| *i as u32)
                .collect::<Vec<_>>(),
            words(&case["paint_order"]),
            "{label} section exchange order"
        );
        for (index, section) in geometry.sections.iter().enumerate() {
            assert_eq!(
                matrix_bits(section.matrix),
                words(&case["section_matrix_bits"][index]),
                "{label} section {index} matrix"
            );
            if let Some(hva_matrix) = section.hva_matrix {
                assert_eq!(
                    matrix_bits(hva_matrix),
                    words(&case["hva_matrix_bits"][index]),
                    "{label} section {index} globally scaled HVA"
                );
            } else {
                assert!(case["hva_matrix_bits"].as_array().unwrap().is_empty());
            }
            let expected = &case["boxes"][index];
            assert_eq!(
                section.corner_index as u64,
                expected["corner_index"].as_u64().unwrap(),
                "{label} section {index} orientation"
            );
            let extents = [section.minimum, section.maximum]
                .into_iter()
                .flat_map(|v| v.to_array().map(f32::to_bits))
                .collect::<Vec<_>>();
            assert_eq!(
                extents,
                words(&expected["extents_bits"]),
                "{label} section {index} bounds bits"
            );
            let corners = section
                .corners
                .into_iter()
                .flat_map(|v| v.to_array().map(f32::to_bits))
                .collect::<Vec<_>>();
            assert_eq!(
                corners,
                words(&expected["corner_bits"]),
                "{label} section {index} corner bits"
            );
        }
        for (order, index) in geometry.raster_order().enumerate() {
            let params = &geometry.sections[index].params;
            let mut actual = serde_json::json!({
                "entry": match (geometry.use_buffer, params.reverse) {
                    (false, false) => 0x7df9c0,
                    (false, true) => 0x7dfae0,
                    (true, false) => 0x757980,
                    (true, true) => 0x757bf0,
                },
                "column_steps": params.column_steps, "origin_xy": params.origin_xy,
                "axis_xy": params.axis_xy, "sizes": params.sizes,
            });
            if geometry.use_buffer {
                actual["origin_z"] = params.origin_z.into();
                actual["axis_z"] = serde_json::json!(params.axis_z);
            }
            assert_eq!(
                actual, case["raster_params"][order],
                "{label} section {index} live integer parameters"
            );
            backward += usize::from(params.reverse);
        }
        let draw = prepare_draw(vxl, hva, params, Some(vpl), None).unwrap();
        let mut visibility = vec![0u8; 65536];
        let mut zero = 0;
        let mut erased = 0;
        for write in &draw.writes {
            let address = usize::from(write.address);
            if write.color == 0 {
                zero += 1;
                erased += usize::from(visibility[address] != 0);
            }
            visibility[address] = write.color;
        }
        assert_eq!(
            serde_json::json!({"all": draw.writes.len(), "zero": zero, "zero_erases_nonzero": erased}),
            case["write_counts"],
            "{label} all paint events"
        );

        let mut expected = vec![0u8; 65536];
        for pixel in case["pixels"].as_array().unwrap() {
            expected[pixel[0].as_u64().unwrap() as usize] = pixel[1].as_u64().unwrap() as u8;
        }
        assert_eq!(
            visibility, expected,
            "{label} complete native visibility buffer"
        );
        if params.use_buffer {
            let mut expected = vec![0u8; 65536];
            for pixel in case["depth"].as_array().unwrap() {
                expected[pixel[0].as_u64().unwrap() as usize] = pixel[1].as_u64().unwrap() as u8;
            }
            assert!(
                draw.depth_map.as_ref() == Some(&expected),
                "{label} complete native depth map"
            );
        }
        let sprite = super::super::render_vxl(vxl, hva, params, Some(vpl));
        assert_eq!(
            sprite.palette_indices,
            draw.crop_indices(&expected).unwrap(),
            "{label} production CPU crop"
        );
        assert_eq!(
            [
                sprite.offset_x as i32,
                sprite.offset_y as i32,
                sprite.width as i32,
                sprite.height as i32
            ],
            [
                geometry.rect[0],
                geometry.rect[1],
                geometry.rect[4],
                geometry.rect[5]
            ],
            "{label} production sprite metadata"
        );
        assert_eq!(
            super::super::native_vxl_draw_bounds(vxl, hva, params),
            Some([
                geometry.rect[0],
                geometry.rect[1],
                geometry.rect[4],
                geometry.rect[5]
            ]),
            "{label} shared row-Z metadata authority"
        );
        (backward, erased)
    }

}

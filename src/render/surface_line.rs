#[derive(Debug, Clone, Copy)]
pub(crate) struct SurfaceLineViewport {
    pub camera: [i32; 2],
    pub clip: [i32; 4],
    pub z_origin_y: i32,
    pub zoom: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SurfaceLineBlend {

    Mix { rgb: [u8; 3], strength: i32 },

    Brighten { amount: i32 },

    Add([u8; 3]),

    Replace(u16),

    Antialiased {
        rgb: [u8; 3],
        intensity: crate::util::native_x87::NativeF32Bits,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SurfaceLine {
    pub from: [i32; 2],
    pub to: [i32; 2],
    pub z_adjust: [i32; 2],
    pub blend: SurfaceLineBlend,
}

impl SurfaceLine {

    pub(crate) fn follow_camera(&mut self, from: [i32; 2], to: [i32; 2]) {
        let shift = [from[0].wrapping_sub(to[0]), from[1].wrapping_sub(to[1])];
        for point in [&mut self.from, &mut self.to] {
            *point = [
                point[0].wrapping_add(shift[0]),
                point[1].wrapping_add(shift[1]),
            ];
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SurfaceDraw {

    OpaqueRect {
        rect: [i32; 4],
        word: u16,
    },

    GatedOpaqueRect {
        rect: [i32; 4],
        word: u16,
        a_offset: [i32; 2],
    },
    Line(SurfaceLine),

    Wave(crate::render::wave_geometry::WaveDraw),

    Point(crate::render::tactical_compat::PreparedSparkPoint),

    Ellipse {
        center: [i32; 2],
        radius: [i32; 2],
        word: u16,
    },
}

#[path = "surface_line_aa.rs"]
mod antialiased;
#[cfg(test)]
pub(crate) use antialiased::CUBIC_TABLE;
pub(crate) use antialiased::antialiased_line;

pub(crate) const MAX_ELLIPSE_RADIUS_PIXELS: i32 = 1024;

pub(crate) fn ellipse(
    center: [i32; 2],
    radius: [i32; 2],
    clip: [i32; 4],
    mut emit: impl FnMut([i32; 2]),
) {
    if radius
        .iter()
        .any(|value| !(0..=MAX_ELLIPSE_RADIUS_PIXELS).contains(value))
    {
        return;
    }
    let mut pixel = |[x, y]: [i32; 2]| {
        if x >= clip[0] && x < clip[0] + clip[2] && y >= clip[1] && y < clip[1] + clip[3] {
            emit([x, y]);
        }
    };
    let [cx, cy] = center;
    let [rx, ry] = radius;
    let rx2 = rx.wrapping_mul(rx);
    let ry2 = ry.wrapping_mul(ry);
    pixel([cx, cy.wrapping_add(ry)]);
    pixel([cx, cy.wrapping_sub(ry)]);
    let mut x: i32 = 0;
    let mut y = ry;
    let mut dx: i32 = 0;
    let mut dy = rx2.wrapping_mul(ry).wrapping_mul(2);
    let mut decision = (rx2 / 4).wrapping_sub(rx2.wrapping_mul(ry));
    for _ in 0..=rx {
        decision = decision.wrapping_add(dx).wrapping_add(ry2);
        if decision >= 0 {
            dy = dy.wrapping_sub(rx2.wrapping_mul(2));
            decision = decision.wrapping_sub(dy);
            y = y.wrapping_sub(1);
        }
        dx = dx.wrapping_add(ry2.wrapping_mul(2));
        x = x.wrapping_add(1);
        if dx >= dy {
            break;
        }
        pixel([cx.wrapping_add(x), cy.wrapping_add(y)]);
        pixel([cx.wrapping_sub(x), cy.wrapping_sub(y)]);
        pixel([cx.wrapping_add(x), cy.wrapping_sub(y)]);
        pixel([cx.wrapping_sub(x), cy.wrapping_add(y)]);
    }
    pixel([cx.wrapping_add(rx), cy]);
    pixel([cx.wrapping_sub(rx), cy]);
    x = rx;
    y = 0;
    dx = ry2.wrapping_mul(rx).wrapping_mul(2);
    dy = 0;
    decision = (ry2 / 4).wrapping_sub(ry2.wrapping_mul(rx));
    for _ in 0..=ry {
        decision = decision.wrapping_add(dy).wrapping_add(rx2);
        if decision >= 0 {
            dx = dx.wrapping_sub(ry2.wrapping_mul(2));
            decision = decision.wrapping_sub(dx);
            x = x.wrapping_sub(1);
        }
        dy = dy.wrapping_add(rx2.wrapping_mul(2));
        y = y.wrapping_add(1);
        if dy > dx {
            break;
        }
        pixel([cx.wrapping_add(x), cy.wrapping_add(y)]);
        pixel([cx.wrapping_sub(x), cy.wrapping_sub(y)]);
        pixel([cx.wrapping_add(x), cy.wrapping_sub(y)]);
        pixel([cx.wrapping_sub(x), cy.wrapping_add(y)]);
    }
}

pub(crate) fn clip_line(a: &mut [i32; 2], b: &mut [i32; 2], clip: [i32; 4]) -> bool {
    let left = f64::from(clip[0]);
    let top = f64::from(clip[1]);
    let right = f64::from(clip[0] + clip[2]);
    let bottom = f64::from(clip[1] + clip[3]);
    let mut p = a.map(f64::from);
    let mut q = b.map(f64::from);
    let xy = (q[0] - p[0]) / (q[1] - p[1]);
    let yx = (q[1] - p[1]) / (q[0] - p[0]);
    let code = |v: [f64; 2]| -> u8 {
        (if v[0] < left {
            1
        } else if v[0] >= right {
            2
        } else {
            0
        }) | (if v[1] < top {
            8
        } else if v[1] >= bottom {
            4
        } else {
            0
        })
    };
    loop {
        let pc = code(p);
        let qc = code(q);
        if pc | qc == 0 {
            *a = p.map(|v| v as i32);
            *b = q.map(|v| v as i32);
            return true;
        }
        if pc & qc != 0 {
            return false;
        }
        let c = if pc != 0 { pc } else { qc };
        let v = if c & 8 != 0 {
            [(top - p[1]) * xy + p[0], top]
        } else if c & 4 != 0 {
            [(bottom - 1.0 - p[1]) * xy + p[0], bottom - 1.0]
        } else if c & 2 != 0 {
            [right - 1.0, (right - 1.0 - p[0]) * yx + p[1]]
        } else {
            [left, (left - p[0]) * yx + p[1]]
        };
        if c == pc {
            p = v;
        } else {
            q = v;
        }
    }
}

pub(crate) fn patterned_line(
    from: [i32; 2],
    to: [i32; 2],
    pattern: &[u8; 16],
    phase: i32,
    mut emit: impl FnMut([i32; 2]),
) {
    let (from, to, mut phase, direction) = arrange_pattern(from, to, phase);
    walk_line(from, to, |point| {
        if pattern[phase as usize] != 0 {
            emit(point);
        }
        phase = (phase + direction).rem_euclid(16);
    });
}

fn arrange_pattern(
    mut from: [i32; 2],
    mut to: [i32; 2],
    mut phase: i32,
) -> ([i32; 2], [i32; 2], i32, i32) {
    let mut direction = 1;
    if from[0] > to[0] {
        let length = (from[0] - to[0]).max((from[1] - to[1]).abs() + 1);
        phase = phase.wrapping_add(length) % 16;
        direction = -1;
        std::mem::swap(&mut from, &mut to);
    }
    (from, to, phase.rem_euclid(16), direction)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StoreGate {

    All,

    ANonzero,

    AZero,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct SurfaceStroke {

    a: [i32; 2],

    b: [i32; 2],

    word: u32,

    style: u32,
}

const STROKE_SOLID: u32 = 0xFFFF;
const STROKE_BACKWARDS: u32 = 1 << 20;
const STROKE_GATE_SHIFT: u32 = 21;
const STROKE_RECT: u32 = 1 << 23;

impl SurfaceStroke {

    pub(crate) fn solid(from: [i32; 2], to: [i32; 2], word: u16, camera: [i32; 2]) -> Self {
        let (from, to) = if from[0] > to[0] {
            (to, from)
        } else {
            (from, to)
        };
        Self::line(from, to, word, STROKE_SOLID, camera)
    }

    pub(crate) fn patterned(
        from: [i32; 2],
        to: [i32; 2],
        pattern: &[u8; 16],
        phase: i32,
        word: u16,
        gate: StoreGate,
        camera: [i32; 2],
    ) -> Self {
        let (from, to, phase, direction) = arrange_pattern(from, to, phase);
        let mask = pattern
            .iter()
            .enumerate()
            .filter(|(_, lit)| **lit != 0)
            .fold(0, |mask, (index, _)| mask | 1 << index);
        let style = mask
            | (phase as u32) << 16
            | if direction < 0 { STROKE_BACKWARDS } else { 0 }
            | gate_bits(gate);
        Self::line(from, to, word, style, camera)
    }

    fn line(from: [i32; 2], to: [i32; 2], word: u16, style: u32, camera: [i32; 2]) -> Self {
        let world = |p: [i32; 2]| [p[0].wrapping_add(camera[0]), p[1].wrapping_add(camera[1])];
        Self {
            a: world(from),
            b: world(to),
            word: u32::from(word),
            style,
        }
    }

    pub(crate) fn rect(
        rect: [i32; 4],
        word: u16,
        gate: StoreGate,
        camera: [i32; 2],
    ) -> Option<Self> {
        let [left, top, width, height] = rect;
        (width > 0 && height > 0).then(|| Self {
            a: [left.wrapping_add(camera[0]), top.wrapping_add(camera[1])],
            b: [width, height],
            word: u32::from(word),
            style: STROKE_RECT | gate_bits(gate),
        })
    }

    pub(crate) fn push(strokes: &mut Vec<Self>, stroke: Self) {
        if stroke.style & STROKE_RECT != 0
            && let Some(last) = strokes.last_mut()
            && last.style == stroke.style
            && last.word == stroke.word
            && last.a[1] == stroke.a[1]
            && last.b[1] == stroke.b[1]
            && last.a[0].wrapping_add(last.b[0]) == stroke.a[0]
        {
            last.b[0] = last.b[0].wrapping_add(stroke.b[0]);
            return;
        }
        strokes.push(stroke);
    }

    pub(crate) fn word(&self) -> u16 {
        self.word as u16
    }

    #[cfg(test)]
    pub(crate) fn with_word(self, word: u16) -> Self {
        Self {
            word: u32::from(word),
            ..self
        }
    }

    pub(crate) fn gate(&self) -> StoreGate {
        match (self.style >> STROKE_GATE_SHIFT) & 3 {
            1 => StoreGate::ANonzero,
            2 => StoreGate::AZero,
            _ => StoreGate::All,
        }
    }

    pub(crate) fn pixel_count(&self) -> u32 {
        if self.style & STROKE_RECT != 0 {
            return (self.b[0] as u32).saturating_mul(self.b[1] as u32);
        }
        let dx = self.b[0].wrapping_sub(self.a[0]) as u32;
        let dy = self.b[1].wrapping_sub(self.a[1]).unsigned_abs();
        dx.max(dy).saturating_add(u32::from(dx == 0 || dy == 0))
    }

    pub(crate) fn for_each_rect(&self, mut emit: impl FnMut([i32; 4])) {
        if self.style & STROKE_RECT != 0 {
            emit([self.a[0], self.a[1], self.b[0], self.b[1]]);
        } else if self.style & 0xFFFF == STROKE_SOLID {
            solid_line(self.a, self.b, emit);
        } else {
            let mut phase = ((self.style >> 16) & 15) as i32;
            let direction = if self.style & STROKE_BACKWARDS != 0 {
                -1
            } else {
                1
            };
            walk_line(self.a, self.b, |[x, y]| {
                if self.style & 1 << phase != 0 {
                    emit([x, y, 1, 1]);
                }
                phase = (phase + direction).rem_euclid(16);
            });
        }
    }
}

fn gate_bits(gate: StoreGate) -> u32 {
    (match gate {
        StoreGate::All => 0,
        StoreGate::ANonzero => 1,
        StoreGate::AZero => 2,
    }) << STROKE_GATE_SHIFT
}

pub(crate) fn solid_line(mut from: [i32; 2], mut to: [i32; 2], mut emit: impl FnMut([i32; 4])) {
    if from[0] > to[0] {
        std::mem::swap(&mut from, &mut to);
    }
    let dx = to[0].wrapping_sub(from[0]);
    let dy = to[1].wrapping_sub(from[1]).wrapping_abs();
    if dx == 0 || dy == 0 {
        emit([
            from[0],
            from[1].min(to[1]),
            dx.wrapping_add(1),
            dy.wrapping_add(1),
        ]);
        return;
    }
    let horizontal = dx > dy;
    let mut span: Option<[i32; 4]> = None;
    walk_line(from, to, |[x, y]| {
        if let Some(rect) = span.as_mut() {
            if horizontal && y == rect[1] && x == rect[0] + rect[2] {
                rect[2] += 1;
                return;
            }
            if !horizontal && x == rect[0] {
                rect[1] = rect[1].min(y);
                rect[3] += 1;
                return;
            }
            emit(*rect);
        }
        span = Some([x, y, 1, 1]);
    });
    if let Some(rect) = span {
        emit(rect);
    }
}

fn walk_line(mut from: [i32; 2], to: [i32; 2], mut emit: impl FnMut([i32; 2])) {
    let dx = to[0] - from[0];
    let dy = (to[1] - from[1]).abs();
    let y_step = if from[1] > to[1] { -1 } else { 1 };
    let count = dx.max(dy) + i32::from(dx == 0 || dy == 0);
    let mut error = 2 * dx.min(dy) - dx.max(dy);
    for _ in 0..count {
        emit(from);
        if dx > dy {
            if error > 0 {
                from[1] += y_step;
                error -= 2 * dx;
            }
            from[0] += 1;
            error += 2 * dy;
        } else {
            if error > 0 {
                from[0] += 1;
                error -= 2 * dy;
            }
            from[1] += y_step;
            error += 2 * dx;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LinePixel {
    pub point: [i32; 2],
    pub z: u16,

    pub clipped_start_x: i32,
}

fn clipped_z_line(
    from: [i32; 2],
    to: [i32; 2],
    z_adjust: [i32; 2],
    clip: [i32; 4],
) -> Option<([i32; 2], [i32; 2], i32, i32)> {
    if clip[2] <= 0 || clip[3] <= 0 {
        return None;
    }
    let mut a = [from[0].wrapping_add(clip[0]), from[1].wrapping_add(clip[1])];
    let mut b = [to[0].wrapping_add(clip[0]), to[1].wrapping_add(clip[1])];
    let mut za = z_adjust[0];
    let mut zb = z_adjust[1];
    if a[0] > b[0] {
        std::mem::swap(&mut a, &mut b);
        std::mem::swap(&mut za, &mut zb);
    }
    let original_a = a;
    let original_b = b;
    if !clip_line(&mut a, &mut b, clip) {
        return None;
    }

    let length = |a: [i32; 2], b: [i32; 2]| {
        crate::util::native_x87::distance_3d_leptons([a[0], a[1], 0], [b[0], b[1], 0])
    };
    let full_length = if a != original_a || b != original_b {
        length(original_a, original_b)
    } else {
        0
    };
    let clipped_adjust = |distance: i32, delta: i32| {
        use crate::util::native_x87::X87Chop53 as X;
        let ratio = X::div(X::load_i32(distance), X::load_i32(full_length))
            .expect("nonzero clipped line length");
        X::ftol_i64(X::mul(ratio, X::load_i32(delta))).expect("finite clipped line adjustment")
            as i32
    };
    let original_za = za;
    let original_zb = zb;
    if b != original_b {
        let delta = clipped_adjust(length(original_a, b), original_za.wrapping_sub(original_zb));
        zb = if original_za < original_zb {
            original_za.wrapping_add(delta.wrapping_abs())
        } else {
            original_za.wrapping_sub(delta.wrapping_abs())
        };
    }
    if a != original_a {
        let delta = clipped_adjust(length(a, original_b), original_za.wrapping_sub(original_zb));
        za = if original_zb > original_za {
            original_zb.wrapping_sub(delta.wrapping_abs())
        } else {
            original_zb.wrapping_add(delta.wrapping_abs())
        };
    }
    Some((a, b, za, zb))
}

pub(crate) fn rasterize_z_clipped(
    from: [i32; 2],
    to: [i32; 2],
    z_adjust: [i32; 2],
    clip: [i32; 4],
    z_origin_y: i32,
    mut emit: impl FnMut(LinePixel),
) {
    let Some((a, b, za, zb)) = clipped_z_line(from, to, z_adjust, clip) else {
        return;
    };
    let dx = b[0] - a[0];
    let dy = (b[1] - a[1]).abs();
    let dz = zb.wrapping_sub(za).wrapping_abs();
    let y_step = if b[1] < a[1] { -1 } else { 1 };
    let z_step = if zb < za { -1 } else { 1 };
    let dominant = if dz > dx && dz > dy {
        2
    } else if dx > dy {
        0
    } else {
        1
    };
    let lengths = [dx, dy, dz];
    let count = lengths[dominant];
    let mut errors = [-count; 3];
    let mut point = a;
    let mut adjustment = za;
    for _ in 0..count {
        for axis in 0..3 {
            if axis != dominant {
                errors[axis] += 2 * lengths[axis];
            }
        }

        let z = (crate::render::native_z::DEFAULT_Z.wrapping_add(z_origin_y) as u16 as i32)
            .wrapping_sub(point[1])
            .wrapping_sub(clip[1])
            .wrapping_add(adjustment) as u16;
        emit(LinePixel {
            point,
            z,
            clipped_start_x: a[0],
        });
        for (axis, error) in errors.iter_mut().enumerate() {
            if axis == dominant || *error > 0 {
                match axis {
                    0 => point[0] += 1,
                    1 => point[1] += y_step,
                    _ => adjustment += z_step,
                }
                if axis != dominant {
                    *error -= 2 * count;
                }
            }
        }
    }
}

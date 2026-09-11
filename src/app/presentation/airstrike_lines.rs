use crate::render::surface_line::{
    SurfaceDraw, SurfaceLine, SurfaceLineBlend, SurfaceLineViewport,
};
use crate::sim::components::DriveCoord;
use crate::sim::rng::MainRngDraws;

fn wobble(mut target: DriveCoord, wall_ms: u32) -> DriveCoord {
    use crate::util::native_x87::{NativeF64Bits, X87Chop53 as X};
    use crate::util::retail_trig::TrigTable;
    let t = X::load_i32((wall_ms >> 7) as i32);
    let scale = X::load_i32(15);
    let rate = X::load_f64(NativeF64Bits::from_bits(0x3fd7ae147ae147ae)).unwrap();
    let table = TrigTable::embedded();
    let dx = X::ftol_i32_low_masked(X::add(
        X::load_i32(target.x),
        X::mul(table.cos_from_table(X::mul(t, rate)), scale),
    ));
    let dz = X::ftol_i32_low_masked(X::add(
        X::load_i32(target.z),
        X::mul(table.sin_from_table(t), scale),
    ));
    target.x = dx;
    target.z = dz;
    target
}

#[derive(Clone, Copy)]
pub(crate) struct FlareStyle {
    #[cfg(feature = "phobos")]
    pub(crate) color: [u8; 3],
    #[cfg(feature = "phobos")]
    pub(crate) z_adjust: i32,
}

fn shade(main: &MainRngDraws) -> i32 {

    #[cfg(not(feature = "phobos"))]
    let random = main.ranged(190, 270);
    #[cfg(feature = "phobos")]
    let random = main.ranged(745, 1000);
    random
}

#[derive(Debug, Default)]
pub(crate) struct AirstrikeShades {
    shades: Vec<(u64, i32)>,
}

impl AirstrikeShades {

    pub(crate) fn step(&mut self, calls: &[TacticalLineCall], main: &MainRngDraws) {
        self.shades.clear();
        for call in calls {
            if let TacticalLineCall::Designation { id, .. } = *call {
                self.shades.push((id, shade(main)));
            }
        }
    }

    fn get(&self, id: u64) -> Option<i32> {
        self.shades
            .iter()
            .find(|(held, _)| *held == id)
            .map(|&(_, shade)| shade)
    }
}

fn geometry(
    from: DriveCoord,
    to: DriveCoord,
    random: i32,
    style: FlareStyle,
    view: SurfaceLineViewport,
) -> Vec<SurfaceDraw> {
    use crate::util::native_x87::adjust_for_z_standard;
    let project = |p: DriveCoord| {
        let (x, y) = crate::util::lepton::absolute_leptons_to_screen(p.x, p.y, p.z);
        [x as i32 - view.camera[0], y as i32 - view.camera[1]]
    };
    let start = project(from);
    let end = project(to);
    let start_z = (-32i32).wrapping_sub(adjust_for_z_standard(from.z));
    let end_z = (-32i32).wrapping_sub(adjust_for_z_standard(to.z));

    #[cfg(not(feature = "phobos"))]
    let (rgb, dot_word, dot) = {
        let _ = style;
        let rgb = if random <= 255 {
            [random as u8, 0, 0]
        } else {
            [
                255,
                (55 * (random - 256) / 7) as u8,
                (15 * (random - 256) / 7) as u8,
            ]
        };
        (rgb, 0xF800, end[1] < start[1])
    };

    #[cfg(feature = "phobos")]
    let (start_z, end_z) = {
        let z = start_z.min(end_z).wrapping_add(style.z_adjust);
        (z, z)
    };
    #[cfg(feature = "phobos")]
    let (rgb, dot_word, dot) = {
        let percentage = f64::from(random) / 1000.0;
        (
            style
                .color
                .map(|channel| (f64::from(channel) * percentage) as u8),
            crate::render::native_surface_format::RGB565.pack_rgb8(style.color),
            true,
        )
    };
    let mut draws = Vec::with_capacity(16);

    if dot {
        let [x, y] = end;
        for rect in [
            [x - 2, y + 1, 4, 1],
            [x - 2, y, 4, 1],
            [x - 1, y - 1, 1, 4],
            [x, y - 1, 1, 4],
        ] {
            draws.push(SurfaceDraw::OpaqueRect {
                rect,
                word: dot_word,
            });
        }
    }
    let delta = [end[0].wrapping_sub(start[0]), end[1].wrapping_sub(start[1])];
    let axis = if delta[0].wrapping_abs() > delta[1].wrapping_abs() {
        1
    } else {
        0
    };
    let mut previous = start;
    let mut previous_z = start_z;
    let delta_z = end_z.wrapping_sub(start_z);
    for i in 1i32..=4 {
        let next: [i32; 2] =
            std::array::from_fn(|axis| start[axis].wrapping_add(delta[axis].wrapping_mul(i) / 4));

        let next_z = previous_z.wrapping_add(delta_z.wrapping_mul(i) / 4);
        for (offset, strength) in [
            (0, 255 - 255 * (i - 1) / 4),
            (1, 100 - 25 * (i - 1)),
            (-1, 100 - 25 * (i - 1)),
        ] {
            let mut a = previous;
            let mut b = next;
            a[axis] += offset;
            b[axis] += offset;
            draws.push(SurfaceDraw::Line(SurfaceLine {
                from: a,
                to: b,
                z_adjust: [previous_z, next_z],
                blend: SurfaceLineBlend::Mix { rgb, strength },
            }));
        }
        previous = next;
        previous_z = next_z;
    }
    draws
}

#[derive(Clone, Copy)]
pub(crate) enum TacticalLineCall {
    Opaque {
        rect: [i32; 4],
        word: u16,

        a_offset: Option<[i32; 2]>,
    },
    Designation {

        id: u64,
        coords: [DriveCoord; 2],
        style: FlareStyle,
    },
}

pub(crate) fn drain_opaque(
    calls: &mut Vec<TacticalLineCall>,
    strokes: &mut Vec<crate::render::surface_line::SurfaceStroke>,
    camera: [i32; 2],
    a_offset: [i32; 2],
) {
    use crate::render::surface_line::StoreGate;
    for stroke in strokes.drain(..) {

        debug_assert_ne!(stroke.gate(), StoreGate::AZero);
        let a_offset = (stroke.gate() == StoreGate::ANonzero).then_some(a_offset);
        stroke.for_each_rect(|[x, y, width, height]| {
            calls.push(TacticalLineCall::Opaque {
                rect: [x - camera[0], y - camera[1], width, height],
                word: stroke.word(),
                a_offset,
            });
        });
    }
}

pub(crate) fn composite(
    calls: &[TacticalLineCall],
    wall_ms: u32,
    shades: &AirstrikeShades,
    view: SurfaceLineViewport,
) -> Vec<SurfaceDraw> {
    let mut draws = Vec::with_capacity(calls.len());
    for call in calls {
        match *call {
            TacticalLineCall::Opaque {
                rect,
                word,
                a_offset: None,
            } => draws.push(SurfaceDraw::OpaqueRect { rect, word }),
            TacticalLineCall::Opaque {
                rect,
                word,
                a_offset: Some(a_offset),
            } => draws.push(SurfaceDraw::GatedOpaqueRect {
                rect,
                word,
                a_offset,
            }),
            TacticalLineCall::Designation {
                id,
                coords: [from, to],
                style,
            } => {
                if let Some(shade) = shades.get(id) {

                    draws.extend(
                        geometry(from, wobble(to, wall_ms), shade, style, view)
                            .into_iter()
                            .map(|draw| match draw {
                                SurfaceDraw::OpaqueRect { rect, word } => SurfaceDraw::OpaqueRect {
                                    rect: [
                                        rect[0] + view.clip[0],
                                        rect[1] + view.clip[1],
                                        rect[2],
                                        rect[3],
                                    ],
                                    word,
                                },
                                other => other,
                            }),
                    );
                }
            }
        }
    }
    draws
}

#[cfg(all(test, tests_app_presentation))]
#[path = "airstrike_lines_tests.rs"]
mod tests;

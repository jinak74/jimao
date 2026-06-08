use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::map::terrain::iso_to_screen;
use crate::render::batch::SpriteInstance;
use crate::sim::intern::InternedId;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::vision::FogState;

const SPARKLE_DEPTH: f32 = 0.5;

const TILE_WIDTH: f32 = crate::map::terrain::TILE_WIDTH;
const TILE_HEIGHT: f32 = crate::map::terrain::TILE_HEIGHT;

#[derive(Debug, Clone, Copy)]
struct SparkleParams {

    base_rgb: [u8; 3],

    peak_rgb: [u8; 3],

    color_noise_bits: u8,

    lerp_speed_min: u32,

    lerp_speed_max: u32,
}

const WATER: SparkleParams = SparkleParams {
    base_rgb: [40, 40, 80],
    peak_rgb: [158, 158, 224],
    color_noise_bits: 5,
    lerp_speed_min: 3,
    lerp_speed_max: 12,
};

const ORE: SparkleParams = SparkleParams {
    base_rgb: [176, 144, 0],
    peak_rgb: [255, 255, 240],
    color_noise_bits: 0,
    lerp_speed_min: 15,
    lerp_speed_max: 30,
};

const TIMER_INIT_MASK: u32 = 0xFFF;

#[inline]
fn ping_pong_lerp(phase: u32, base: [i32; 3], peak: [i32; 3]) -> [i32; 3] {
    let mut lerp = (phase & 0xFFF) as i32;
    if (phase & 0x1000) != 0 {
        lerp = 0x1000 - lerp;
    }
    let inv = 0x1000 - lerp;

    std::array::from_fn(|i| (base[i] * inv + peak[i] * lerp) >> 12)
}

#[derive(Debug, Clone, Copy, Default)]
struct PixelFx {

    current: [i32; 3],

    phase: i32,

    lerp_speed: i32,

    peak: [i32; 3],

    base: [i32; 3],

    offset: [i32; 2],

    timer: i32,
}

impl PixelFx {

    fn init(&mut self, params: &SparkleParams, rand: &mut CrtRand) {
        let r = rand.next();
        self.offset = [(r & 0x3F) as i32 - 0x1F, ((r >> 5) & 0x1F) as i32 - 0xF];
        self.peak = params.peak_rgb.map(i32::from);
        if params.color_noise_bits != 0 {
            let shift = u32::from(params.color_noise_bits);
            let mask = (1u32 << shift) - 1;
            let r = rand.next();
            self.peak[0] -= (r & mask) as i32;
            self.peak[1] -= ((r >> shift) & mask) as i32;
            self.peak[2] -= ((r >> (2 * shift)) & mask) as i32;
        }
        self.base = params.base_rgb.map(i32::from);
        self.current = self.base;
        self.phase = 0;
        let span = params.lerp_speed_max - params.lerp_speed_min + 1;
        self.lerp_speed = (rand.next() % span + params.lerp_speed_min) as i32;
        self.timer = (rand.next() & TIMER_INIT_MASK) as i32;
    }

    fn tick_timer(&mut self, delta_ms: u32) -> bool {
        self.timer = self.timer.wrapping_sub(delta_ms as i32);
        if self.timer < 1 {
            self.timer = 0;
            return true;
        }
        false
    }

    fn update_color(&mut self, delta_ms: u32) {
        self.phase = self
            .phase
            .wrapping_add(self.lerp_speed.wrapping_mul(delta_ms as i32))
            .min(0x2000);
        let phase = self.phase as u32;
        self.current = ping_pong_lerp(phase, self.base, self.peak);
    }
}

#[derive(Debug, Clone, Copy)]
struct CrtRand(u32);

impl Default for CrtRand {

    fn default() -> Self {
        Self(1)
    }
}

impl CrtRand {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(214_013).wrapping_add(2_531_011);
        (self.0 >> 16) & 0x7FFF
    }
}

#[derive(Debug, Default)]
pub struct PixelFxCells {
    cells: std::collections::HashMap<(u16, u16), PixelFx>,
    rand: CrtRand,
    last_ms: u32,
}

impl PixelFxCells {

    pub fn clear_on_load(&mut self) {
        self.cells.clear();
    }
}

fn sparkle_cells(
    camera: [f32; 2],
    view: [f32; 2],
    map_size: (i32, i32),
) -> impl Iterator<Item = (u16, u16)> {
    let origin = crate::map::terrain::screen_to_plane_leptons(camera[0], camera[1]);
    let start = ((origin.x / 256) as i16).wrapping_sub(2);
    let start_y = (origin.y / 256) as i16;
    let rows = view[1] as i32 / 15 + 17;
    let columns = view[0] as i32 / 60 + 4;
    (0..rows.max(0)).flat_map(move |row| {
        let x = start.wrapping_add((row / 2) as i16);
        let y = start_y.wrapping_add(((row + 1) / 2) as i16);
        (0..columns.max(0)).filter_map(move |column| {
            let cell = (x.wrapping_add(column as i16), y.wrapping_sub(column as i16));
            if !crate::map::playfield::size_diamond_contains(map_size.0, map_size.1, cell) {
                return None;
            }
            Some((u16::try_from(cell.0).ok()?, u16::try_from(cell.1).ok()?))
        })
    })
}

pub struct SparkleInput<'a> {

    pub wall_ms: u32,

    pub enable_extra_animations: bool,

    pub local_owner_id: Option<InternedId>,

    pub sandbox_full_visibility: bool,
    pub resolved_terrain: &'a ResolvedTerrainGrid,
    pub overlays: &'a OverlayGrid,
    pub overlay_registry: &'a crate::rules::overlay_types::OverlayTypeRegistry,
    pub occupancy: &'a OccupancyGrid,
    pub fog: &'a FogState,
    pub camera_x: f32,
    pub camera_y: f32,
    pub viewport_w: f32,
    pub viewport_h: f32,

    pub map_size: (i32, i32),

    pub white_uv_origin: [f32; 2],
    pub white_uv_size: [f32; 2],
}

fn gate_cell(
    rx: u16,
    ry: u16,
    input: &SparkleInput<'_>,
    cells: &NativeCellQuery<'_>,
) -> Option<(bool, &'static SparkleParams)> {
    let cell = input.resolved_terrain.cell(rx, ry)?;
    let has_ore = ore_value_nonzero(rx, ry, input);

    let water = cell.land_type == crate::rules::terrain_rules::LandType::Water.as_index();
    if !water && !has_ore {
        return None;
    }

    if let Some(occ) = input.occupancy.get(rx, ry)
        && !occ.occupants.is_empty()
    {
        return None;
    }

    if !input.sandbox_full_visibility {
        let owner_id = input.local_owner_id?;
        if !input.fog.is_ground_open(owner_id, rx, ry)
            || crate::sim::vision::cell_is_shrouded(input.fog, cells, owner_id, (rx, ry))
        {
            return None;
        }
    }

    if cell.bridge_walkable {
        return None;
    }

    let params: &'static SparkleParams = if has_ore { &ORE } else { &WATER };
    Some((has_ore, params))
}

#[inline]
fn ore_value_nonzero(rx: u16, ry: u16, input: &SparkleInput<'_>) -> bool {
    input
        .overlays
        .cell(rx, ry)
        .overlay_id
        .and_then(|id| input.overlay_registry.flags(id))
        .is_some_and(|f| f.tiberium)
}

fn compute_sparkle_for_cell(
    rx: u16,
    ry: u16,
    delta_ms: u32,
    input: &SparkleInput<'_>,
    cells: &NativeCellQuery<'_>,
    fx: &mut PixelFxCells,
) -> Option<SpriteInstance> {
    let (_is_ore, params) = gate_cell(rx, ry, input, cells)?;
    let PixelFxCells {
        cells: fx_cells,
        rand,
        ..
    } = fx;
    let sparkle = match fx_cells.entry((rx, ry)) {
        std::collections::hash_map::Entry::Vacant(entry) => {
            let mut sparkle = PixelFx::default();
            sparkle.init(params, rand);
            entry.insert(sparkle)
        }
        std::collections::hash_map::Entry::Occupied(entry) => {
            let sparkle = entry.into_mut();
            if sparkle.phase >= 0x2000 {
                sparkle.init(params, rand);
            }
            sparkle
        }
    };
    if !sparkle.tick_timer(delta_ms) {
        return None;
    }

    let cell = input.resolved_terrain.cell(rx, ry)?;
    let (sx_nw, sy_nw) = iso_to_screen(rx, ry, cell.level);
    let x = sx_nw + TILE_WIDTH / 2.0 + sparkle.offset[0] as f32;
    let y = sy_nw + TILE_HEIGHT / 2.0 + sparkle.offset[1] as f32;

    if !(input.camera_x..input.camera_x + input.viewport_w).contains(&x)
        || !(input.camera_y..input.camera_y + input.viewport_h).contains(&y)
    {
        return None;
    }
    sparkle.update_color(delta_ms);
    let channel = |value: i32| value.clamp(0, 255) as f32 / 255.0;

    Some(SpriteInstance {
        position: [x, y],
        size: [1.0, 1.0],
        uv_origin: input.white_uv_origin,
        uv_size: input.white_uv_size,
        depth: SPARKLE_DEPTH,
        tint: sparkle.current.map(channel),
        alpha: 1.0,
        ..Default::default()
    })
}

pub fn build_sparkle_instances(
    input: &SparkleInput<'_>,
    fx: &mut PixelFxCells,
) -> Vec<SpriteInstance> {
    if !input.enable_extra_animations {
        return Vec::new();
    }

    let delta_ms = input.wall_ms.wrapping_sub(fx.last_ms).min(1000);
    fx.last_ms = input.wall_ms;

    let cells = NativeCellQuery::isolated(input.resolved_terrain);
    sparkle_cells(
        [input.camera_x, input.camera_y],
        [input.viewport_w, input.viewport_h],
        input.map_size,
    )
    .filter_map(|(rx, ry)| compute_sparkle_for_cell(rx, ry, delta_ms, input, &cells, fx))
    .collect()
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;

    #[test]
    fn the_walk_reaches_every_cell_centred_in_a_view_away_from_the_map_corner() {

        let (camera, view, size) = ([3000.0, 3300.0], [800.0, 600.0], (200, 200));
        let walked: std::collections::BTreeSet<_> = sparkle_cells(camera, view, size).collect();
        let mut in_view = 0;
        for rx in 0..=400_u16 {
            for ry in 0..=400_u16 {
                let (x, y) = iso_to_screen(rx, ry, 0);
                let (x, y) = (x + TILE_WIDTH / 2.0, y + TILE_HEIGHT / 2.0);
                if (camera[0]..camera[0] + view[0]).contains(&x)
                    && (camera[1]..camera[1] + view[1]).contains(&y)
                {
                    in_view += 1;
                    assert!(walked.contains(&(rx, ry)), "({rx}, {ry}) is in view");
                }
            }
        }
        assert!(in_view > 200, "{in_view} cells in view");
    }

    #[test]
    fn open_water_out_of_every_units_sight_still_sparkles() {

        const SIDE: u16 = 32;
        let cells = (0..SIDE)
            .flat_map(|ry| {
                (0..SIDE).map(move |rx| {
                    let mut cell = crate::map::resolved_terrain::test_smudge_cell(rx, ry);
                    if (rx, ry) == (20, 12) {
                        cell.land_type = crate::rules::terrain_rules::LandType::Water.as_index();
                    }
                    cell
                })
            })
            .collect();
        let terrain = ResolvedTerrainGrid::from_cells(SIDE, SIDE, cells);
        let owner = InternedId::from_index(1);
        let mut fog = FogState::new(SIDE, SIDE);
        fog.reveal_all_for_owner(owner);
        assert!(!fog.is_cell_visible(owner, 20, 12));
        let mut input = SparkleInput {
            wall_ms: 0,
            enable_extra_animations: true,
            local_owner_id: Some(owner),
            sandbox_full_visibility: false,
            resolved_terrain: &terrain,
            overlays: &OverlayGrid::new(SIDE, SIDE),
            overlay_registry: &crate::rules::overlay_types::OverlayTypeRegistry::empty(),
            occupancy: &OccupancyGrid::default(),
            fog: &fog,
            camera_x: 0.0,
            camera_y: 300.0,
            viewport_w: 800.0,
            viewport_h: 600.0,
            map_size: (16, 16),
            white_uv_origin: [0.0; 2],
            white_uv_size: [1.0; 2],
        };

        let mut fx = PixelFxCells::default();
        let passes: Vec<_> = (1..=400)
            .map(|pass| {
                input.wall_ms = pass * 16;
                build_sparkle_instances(&input, &mut fx)
            })
            .collect();
        assert!(passes[0].is_empty(), "the first pass falls in the wait");
        let shown: Vec<_> = passes.into_iter().flatten().collect();
        assert!(!shown.is_empty());
        for sparkle in shown {
            let [x, y] = sparkle.position;
            assert!(
                (x - 240.0).abs() <= 32.0 && (y - 510.0).abs() <= 16.0,
                "({x}, {y})"
            );
        }
    }

    #[test]
    fn a_water_sparkle_shows_only_while_it_pulses() {
        let mut fx = PixelFxCells::default();
        let mut sparkle = PixelFx::default();
        sparkle.init(&WATER, &mut fx.rand);
        let wait = sparkle.timer;
        let pulse_ms = (0x2000 + sparkle.lerp_speed - 1) / sparkle.lerp_speed;
        let mut colours = Vec::new();
        let mut shown_at = Vec::new();
        for ms in 1..=(wait + pulse_ms + 50) {
            if sparkle.phase >= 0x2000 {
                break;
            }
            if sparkle.tick_timer(1) {
                sparkle.update_color(1);
                colours.push(sparkle.current);
                shown_at.push(ms);
            }
        }
        assert_eq!(
            shown_at.first(),
            Some(&wait.max(1)),
            "nothing shows during the wait"
        );
        assert_eq!(colours.last(), Some(&[40, 40, 80]), "the pulse ends dim");
        let brightest = colours.iter().map(|rgb| rgb[2]).max().unwrap();
        assert!(brightest > 190, "{brightest}");
    }

    #[test]
    fn lerp_at_phase_0_is_base() {

        let result = ping_pong_lerp(0, [40, 40, 80], [158, 158, 224]);
        assert_eq!(result, [40, 40, 80]);
    }

    #[test]
    fn lerp_at_phase_0x1000_is_peak() {

        let result = ping_pong_lerp(0x1000, [40, 40, 80], [158, 158, 224]);
        assert_eq!(result, [158, 158, 224]);
    }

    #[test]
    fn lerp_ping_pong_symmetry() {

        let base = [40, 40, 80];
        let peak = [158, 158, 224];
        for x in [1u32, 100, 0x400, 0x800, 0xFFF] {
            let rising = ping_pong_lerp(0x1000 - x, base, peak);
            let falling = ping_pong_lerp(0x1000 + x, base, peak);
            assert_eq!(rising, falling, "asymmetry at x={:#x}", x);
        }
    }
}

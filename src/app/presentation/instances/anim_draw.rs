use super::helpers::{
    apply_shape_z_adjust, compute_sprite_depth_params_lifted, in_view, lifted_z_adjust,
};
use crate::app::presentation::render::draw_plan_lowering::{ObjectPieceInstance, ObjectTexture};
use crate::render::batch::{DepthAxis, SpriteInstance};
use crate::render::draw_state::DrawState;
use crate::render::native_z::{ZGradient, pack_z_gradient, shp_frame_flag};
use crate::render::palette_light::PaletteLight;
use crate::render::sprite_atlas::{ShpSpriteEntry, ShpSpriteKey, SpriteAtlas, tiled_anim_key};
use crate::render::tactical_draw_plan::RenderZPolicy;
use crate::render::terrain_draw::TerrainPiece;
use crate::rules::art_data::AnimTypeRuntimeConfig;

pub(super) struct AnimDrawInput<'a> {
    pub key: &'a ShpSpriteKey,

    pub entry: Option<&'a ShpSpriteEntry>,

    pub point: [f32; 2],

    pub body: SpriteInstance,
    pub config: Option<&'a AnimTypeRuntimeConfig>,

    pub flags: u32,
    pub lift_px: i32,
    pub axis: DepthAxis,
    pub viewport: [f32; 4],
    pub legacy_policy: RenderZPolicy,

    pub bounce_drop_px: Option<i32>,
}

const BOUNCE_SHADOW_FLAGS: u32 = 0x2601;

pub(super) fn anim_bounce_drop_px(
    sim: &crate::sim::world::Simulation,
    anim: &crate::sim::anim_class::AnimObject,
    drawn: [i32; 3],
) -> Option<i32> {
    if anim.bounce().is_none() {
        return None;
    }
    let [x, y, z] = match anim.owner_entity() {
        None => drawn,
        Some(_) => {
            let stored = anim.world_coord();
            [stored.x, stored.y, stored.z]
        }
    };

    let cells = sim
        .resolved_terrain()
        .map(crate::map::resolved_terrain::NativeCellQuery::isolated);
    let height = crate::sim::movement::air_movement::object_height_in_query(
        crate::sim::components::DriveCoord { x, y, z },
        false,
        cells.as_ref(),
    );
    Some(crate::util::native_x87::adjust_for_z_standard(height))
}

fn depth_policy(flags: u32) -> RenderZPolicy {
    if flags & 0x4000 != 0 {
        RenderZPolicy::ReadWrite
    } else if flags & 0x3000 != 0 {
        RenderZPolicy::ReadOnly
    } else {
        RenderZPolicy::None
    }
}

pub(super) fn anim_draw_pieces(
    atlas: &SpriteAtlas,
    input: AnimDrawInput<'_>,
    pieces: &mut impl Extend<ObjectPieceInstance>,
) {

    let tiled = input.config.is_some_and(|config| config.tiled);
    let entry = if tiled {
        atlas.get(&tiled_anim_key(&input.key.type_id, input.key.frame))
    } else {
        input.entry
    };
    let mut body = input.body;
    if let Some(entry) = entry {
        body.position = [
            input.point[0] + entry.offset_x,
            input.point[1] + entry.offset_y,
        ];
        body.size = entry.pixel_size;
        body.uv_origin = entry.uv_origin;
        body.uv_size = entry.uv_size;
        body.source_palette = entry.source_palette;
    }
    let visible = |instance: &SpriteInstance| {
        in_view(
            instance.position[0],
            instance.position[1],
            instance.size[0],
            instance.size[1],
            input.viewport[0],
            input.viewport[1],
            input.viewport[2],
            input.viewport[3],
            200.0,
        )
    };

    if let Some(shadow) =
        bounce_ground_shadow(&input, entry, body).filter(|shadow| visible(&shadow.instance))
    {
        pieces.extend([shadow]);
    }
    if tiled {
        if let Some(entry) = entry {
            let frame_zero = tiled_anim_key(&input.key.type_id, 0);
            let height = atlas
                .get(&frame_zero)
                .map_or(0, |frame| frame.pixel_size[1] as i32);
            pieces.extend(
                tiled_column(&input, entry, body, height)
                    .into_iter()
                    .filter(|tile| visible(&tile.instance)),
            );
        }
        return;
    }

    let flat = input.config.is_some_and(|config| config.flat);
    body.z_gradient = pack_z_gradient(
        if flat {
            ZGradient::Flat
        } else {
            ZGradient::Vertical
        },
        false,
    ) | shp_frame_flag(entry.is_none_or(|entry| entry.extended));
    if flat {

        body.z_adjust -= 1.0;
        body.depth = apply_shape_z_adjust(body.depth, -1, input.axis.world_height);
    }
    if let Some(entry) = entry.filter(|_| visible(&body)) {
        pieces.extend([ObjectPieceInstance {
            target: ObjectTexture::ShpPage(entry.page as usize),
            render_z: input.legacy_policy,
            instance: body,
        }]);
    }

    let Some(config) = input.config.filter(|config| !flat && config.shadow) else {
        return;
    };
    let Some(raw_count) = config.raw_shp_frame_count else {
        return;
    };
    let Ok(frame) = u16::try_from(i32::from(input.key.frame).wrapping_add(raw_count / 2)) else {
        return;
    };
    let mut key = input.key.clone();
    key.frame = frame;
    let Some(entry) = atlas.get(&key) else {
        return;
    };
    let flags = (input.flags & !6) | 0x601;
    let mut shadow = input.body;
    shadow.position = [
        input.point[0] + entry.offset_x,

        input.point[1] + entry.offset_y - config.y_draw_offset as f32,
    ];
    shadow.size = entry.pixel_size;
    shadow.uv_origin = entry.uv_origin;
    shadow.uv_size = entry.uv_size;
    shadow.source_palette = entry.source_palette;
    shadow.draw_state = DrawState::from_native_selector(0, 1);
    shadow.palette_light = shadow
        .palette_light
        .with_brightness(1000)
        .with_colour_word(0);
    shadow.alpha = 1.0;
    shadow.depth = apply_shape_z_adjust(
        compute_sprite_depth_params_lifted(
            input.axis.origin_y,
            input.axis.world_height,
            input.point[1],
            input.lift_px,
        ),
        -2,
        input.axis.world_height,
    );
    shadow.z_adjust = lifted_z_adjust(input.lift_px, -2);
    shadow.z_gradient = pack_z_gradient(ZGradient::Flat, false);
    shadow.zshape_origin = [0.0; 2];
    if visible(&shadow) {
        pieces.extend([ObjectPieceInstance {
            target: ObjectTexture::SpriteAtlasEdit(entry.page as usize, TerrainPiece::Shadow),
            render_z: depth_policy(flags),
            instance: shadow,
        }]);
    }
}

fn bounce_ground_shadow(
    input: &AnimDrawInput<'_>,
    entry: Option<&ShpSpriteEntry>,
    body: SpriteInstance,
) -> Option<ObjectPieceInstance> {
    let (drop, entry) = (input.bounce_drop_px?, entry?);
    let y_draw_offset = input.config.map_or(0, |config| config.y_draw_offset);
    let row = input.point[1] + drop as f32;
    let mut shadow = body;

    shadow.position = [input.point[0] + entry.offset_x, row + entry.offset_y];
    shadow.draw_state = DrawState::from_native_selector(0, 1);
    shadow.palette_light = shadow
        .palette_light
        .with_brightness(1000)
        .with_colour_word(0);
    shadow.alpha = 1.0;
    shadow.depth = apply_shape_z_adjust(
        compute_sprite_depth_params_lifted(
            input.axis.origin_y,
            input.axis.world_height,
            row,
            input.lift_px,
        ),
        0,
        input.axis.world_height,
    );

    shadow.z_adjust = lifted_z_adjust(input.lift_px, y_draw_offset);
    shadow.z_gradient = pack_z_gradient(ZGradient::Flat, false);
    shadow.zshape_origin = [0.0; 2];
    Some(ObjectPieceInstance {
        target: ObjectTexture::SpriteAtlasEdit(entry.page as usize, TerrainPiece::Shadow),
        render_z: depth_policy(BOUNCE_SHADOW_FLAGS),
        instance: shadow,
    })
}

fn tiled_column(
    input: &AnimDrawInput<'_>,
    entry: &ShpSpriteEntry,
    body: SpriteInstance,
    height: i32,
) -> Vec<ObjectPieceInstance> {
    let half = height / 2;
    let mut tile = body;
    tile.palette_light = PaletteLight::plain(53, body.palette_light.brightness())
        .with_colour_word(body.palette_light.colour_word());
    tile.tint = [1.0; 3];
    tile.alpha = 1.0;
    tile.draw_state = DrawState::from_native_selector(0, (input.flags & 6) as u8);
    tile.z_gradient = pack_z_gradient(ZGradient::Vertical, false) | shp_frame_flag(entry.extended);
    let mut tiles = Vec::new();
    for k in 0.. {

        let rise = half + k * height;
        let z = -48 - k * (half + height);
        let row = input.point[1] - rise as f32;
        tile.position = [input.point[0] + entry.offset_x, row + entry.offset_y];
        tile.z_adjust = body.z_adjust + z as f32;
        tile.depth = apply_shape_z_adjust(body.depth, z + rise, input.axis.world_height);
        tiles.push(ObjectPieceInstance {
            target: ObjectTexture::ShpPage(entry.page as usize),
            render_z: input.legacy_policy,
            instance: tile,
        });

        if height <= 0 || !(row >= input.viewport[1]) {
            break;
        }
    }
    tiles
}

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "anim_draw_tests.rs"]
mod tests;

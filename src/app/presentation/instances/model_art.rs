use std::cell::RefCell;
use std::sync::Arc;

use crate::app::presentation::render::draw_plan_lowering::{
    ObjectTexture, PlannedBuildingPieceInstance,
};
use crate::assets::model_file::{Model, ModelPart};
use crate::render::batch::SpriteInstance;
use crate::render::draw_state::DrawState;
use crate::render::model_draw::{
    ModelFrame, ModelImage, ModelLight, ModelNodes, ModelPose, ModelShadow,
};
use crate::render::native_z::{ZGradient, pack_z_gradient};
use crate::render::palette_light::PaletteLight;
use crate::render::tactical_draw_plan::{BlitPolicy, BuildingPieceKind, SpriteEncoding};
use crate::render::terrain_draw::TerrainPiece;
use crate::render::unit_atlas::UnitSpriteEntry;
use crate::rules::house_colors::{HouseColorIndex, NO_REMAP};
use crate::rules::ruleset::RuleSet;
use crate::rules::voxel_asset_catalog::DeclaredModel;

pub(super) fn model_ramp(rules: &RuleSet, house: HouseColorIndex) -> Option<[[u8; 3]; 16]> {
    (house != NO_REMAP).then(|| {
        rules
            .house_color_ramps
            .ramp(house)
            .map(|color| [color.r, color.g, color.b])
    })
}

pub(super) fn part_frame_count(model: &Model, part: ModelPart) -> Option<u32> {
    model
        .part_clip(part)
        .and_then(|clip| model.animations.get(clip))
        .map(|animation| animation.frame_count())
}

struct PoseDraw {
    nodes: ModelNodes,
    ramp: Option<[[u8; 3]; 16]>,
    frames: [u32; 2],
    light: ModelLight,
}

fn model_entry(
    frame: &RefCell<ModelFrame>,
    model: &Arc<DeclaredModel>,
    matrices: [glam::Mat4; 3],
    draw: PoseDraw,
) -> Option<UnitSpriteEntry> {
    let pose = ModelPose {
        model: Arc::clone(model),
        matrices,
        gun: None,
        ramp: draw.ramp,
        frames: draw.frames,
        light: draw.light,
    };
    let image = frame.borrow_mut().request_nodes(pose, draw.nodes)?;
    Some(entry_of(image))
}

fn entry_of(image: ModelImage) -> UnitSpriteEntry {
    let [x, y, width, height] = image.rect;
    UnitSpriteEntry {
        uv_origin: image.uv_origin,
        uv_size: image.uv_size,
        pixel_size: [width as f32, height as f32],
        offset_x: x as f32,
        offset_y: y as f32,
        native_draw_bounds: Some(image.rect),
        page: image.page,
    }
}

pub(super) struct BuildingGunDraw {

    pub turret_facing: u16,
    pub barrel_elevation: u16,

    pub recoil: [f32; 2],

    pub turret_offset: i32,

    pub anchor: [f32; 2],
    pub lift_px: i32,
    pub depth: f32,
    pub tint: [f32; 3],
    pub light: PaletteLight,
    pub colour_word: u16,
    pub draw_state: DrawState,

    pub z_adjust: i32,
    pub house: HouseColorIndex,

    pub frame_counter: i32,
}

pub(super) fn emit_building_gun_model(
    frame: &RefCell<ModelFrame>,
    rules: &RuleSet,
    type_id: &str,
    model: &Arc<DeclaredModel>,
    draw: BuildingGunDraw,
    pieces: &mut Vec<PlannedBuildingPieceInstance>,
) {
    let has_turret = crate::rules::voxel_frame_catalog::building_voxel_names(type_id, Some(rules))
        .is_some_and(|(turret, _)| turret.is_some());
    let facing = crate::render::unit_atlas::canonical_turret_facing(draw.turret_facing);
    let pitch = crate::render::vxl_raster::voxel_facing_step_u16(draw.barrel_elevation) as i8 - 8;
    let [turret, barrel] = crate::render::vxl_raster::building_gun_draw_matrices(
        draw.turret_offset,
        facing,
        pitch,
        draw.recoil,
        has_turret,
    );
    let count = |part| Some(part_frame_count(&model.model, part).unwrap_or(1));
    let frames = super::shp::building_gun_frames(
        draw.frame_counter,
        has_turret.then(|| count(ModelPart::Body)).flatten(),
        count(ModelPart::Barrel(0)),
    );
    let Some(entry) = model_entry(
        frame,
        model,
        [turret, turret, barrel],
        PoseDraw {
            nodes: ModelNodes::BuildingGuns { turret: has_turret },
            ramp: model_ramp(rules, draw.house),
            frames,
            light: ModelLight::Unit,
        },
    ) else {
        return;
    };
    let policy = BlitPolicy::z_read(SpriteEncoding::Voxel);
    pieces.push(PlannedBuildingPieceInstance {
        kind: BuildingPieceKind::PoweredOrActiveOverlay,
        z_bias: 0,
        policy,
        target: ObjectTexture::ShpPage(entry.page),
        instance: SpriteInstance {
            position: [
                draw.anchor[0] + entry.offset_x,
                draw.anchor[1] + entry.offset_y,
            ],
            size: entry.pixel_size,
            uv_origin: entry.uv_origin,
            uv_size: entry.uv_size,

            source_palette: 0,
            depth: draw.depth,
            tint: draw.tint,
            palette_light: draw
                .light
                .with_colour_word(if policy.ors_colour_word(true) {
                    draw.colour_word
                } else {
                    0
                }),
            alpha: 1.0,
            draw_state: draw.draw_state,
            z_adjust: super::helpers::lifted_z_adjust(draw.lift_px, draw.z_adjust),
            z_gradient: pack_z_gradient(ZGradient::Vertical, false),
            ..Default::default()
        },
    });
}

pub(super) fn projectile_model_entry(
    frame: &RefCell<ModelFrame>,
    rules: &RuleSet,
    model: &Arc<DeclaredModel>,
    matrix: glam::Mat4,
    runtime_scheme: i32,
) -> Option<(ObjectTexture, UnitSpriteEntry)> {
    let house = u32::try_from(runtime_scheme)
        .ok()
        .and_then(|scheme| u8::try_from(scheme / 2).ok())
        .map_or(NO_REMAP, HouseColorIndex);
    let entry = model_entry(
        frame,
        model,
        [matrix; 3],
        PoseDraw {
            nodes: ModelNodes::Unit,
            ramp: model_ramp(rules, house),
            frames: [0, 0],
            light: ModelLight::Diffuse,
        },
    )?;
    Some((ObjectTexture::ShpPage(entry.page), entry))
}

pub(super) type DebrisImage = (ObjectTexture, UnitSpriteEntry);

pub(super) fn voxel_anim_model_entry(
    frame: &RefCell<ModelFrame>,
    rules: &RuleSet,
    model: &Arc<DeclaredModel>,
    shared: Option<ModelPart>,
    voxel_index: i32,
    matrix: glam::Mat4,
    remap_row: u32,
) -> Option<(DebrisImage, Option<DebrisImage>)> {

    let node = usize::try_from(voxel_index).ok()?;
    let nodes = shared.map_or(ModelNodes::MeshNode(node), ModelNodes::Part);
    let house = remap_row
        .checked_sub(1)
        .and_then(|row| u8::try_from(row).ok())
        .map_or(NO_REMAP, HouseColorIndex);
    let body = model_entry(
        frame,
        model,
        [matrix; 3],
        PoseDraw {
            nodes,
            ramp: model_ramp(rules, house),
            frames: [0, 0],
            light: ModelLight::Diffuse,
        },
    )?;
    let shadow = frame
        .borrow_mut()
        .request_shadow(ModelShadow {
            model: Arc::clone(model),
            matrix,
            considered_aircraft: false,
            nodes,
        })
        .map(entry_of)
        .map(|entry| {
            (
                ObjectTexture::SpriteAtlasEdit(entry.page, TerrainPiece::Shadow),
                entry,
            )
        });
    Some(((ObjectTexture::ShpPage(body.page), body), shadow))
}

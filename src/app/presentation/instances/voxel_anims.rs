use glam::IVec3;

use super::helpers::{TacticalAdmission, projection_admitted};
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::presentation::render::draw_plan_lowering::{
    NativeDisplayOrder, ObjectPieceInstance, ObjectTexture, PlannedObjects,
};
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::map::houses::HouseColorMap;
use crate::map::lighting::CellLightGrid;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::render::batch::{DepthAxis, SpriteInstance};
use crate::render::draw_state::{DrawState, FX_SHADOW};
use crate::render::native_z::{ZGradient, pack_z_gradient};
use crate::render::palette_light::PaletteLight;
use crate::render::tactical_draw_plan::{RenderZPolicy, SpriteEncoding};
use crate::render::unit_atlas::UnitSpriteEntry;
use crate::rules::house_colors::NO_REMAP;
use crate::rules::voxel_anim_type::VoxelAnimType;
use crate::sim::voxel_anim::VoxelAnimObject;
use crate::sim::world::Simulation;
use crate::ui::game_screen::GameScreen;
use crate::util::lepton::absolute_leptons_to_screen;
use crate::util::native_x87::adjust_for_z_standard;

const VOXEL_Z_GRADIENT: u32 = pack_z_gradient(ZGradient::Flat, false);

#[derive(Debug, Clone, Copy, PartialEq)]
struct PieceGeometry {
    point: [f32; 2],
    z_adjust: i32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct DebrisGeometry {
    body: PieceGeometry,
    shadow: PieceGeometry,
}

fn geometry(location: IVec3, ground_z: i32, deck: Option<i32>) -> DebrisGeometry {
    let (shadow_z, surface_z) = if let Some(deck) = deck.filter(|deck| location.z >= *deck) {
        (deck.wrapping_add(1), deck)
    } else {
        (ground_z, ground_z)
    };
    let (x, y) = absolute_leptons_to_screen(location.x, location.y, location.z);
    let (shadow_x, shadow_y) = absolute_leptons_to_screen(location.x, location.y, shadow_z);
    DebrisGeometry {
        body: PieceGeometry {
            point: [x, y],
            z_adjust: (-2i32).wrapping_sub(adjust_for_z_standard(location.z)),
        },
        shadow: PieceGeometry {
            point: [shadow_x, shadow_y],
            z_adjust: (-4i32).wrapping_sub(adjust_for_z_standard(surface_z)),
        },
    }
}

fn piece_palette(
    piece: &VoxelAnimObject,
    kind: &VoxelAnimType,
    sim: &Simulation,
    house_colors: &HouseColorMap,
    light: &CellLightGrid,
) -> (u32, u32, PaletteLight) {
    let location = piece.world_coord();
    let [x, y] = [location.x, location.y]
        .map(|lepton| lepton.div_euclid(256).clamp(0, i32::from(u16::MAX)) as u16);
    let Some(owner) = piece.owner_house() else {
        let brightness = if kind.is_tiberium {
            light
                .cell_light_at((x, y))
                .map_or(1000, |cell| cell.top_scalar)
        } else {
            1000
        };
        return (0, 1, PaletteLight::plain(53, brightness));
    };
    let scheme = house_colors
        .get(sim.interner().resolve(owner))
        .copied()
        .unwrap_or(NO_REMAP);
    (
        super::units::house_color_to_remap_row(scheme),
        0,
        crate::app::presentation::lighting::body_palette_light(light, (x, y), 0),
    )
}

struct DebrisView<'a> {
    terrain: &'a ResolvedTerrainGrid,
    admission: TacticalAdmission,
    axis: DepthAxis,
}

impl DebrisView<'_> {

    fn admits(&self, piece: &VoxelAnimObject) -> bool {
        let location = piece.world_coord();
        let (x, y) = absolute_leptons_to_screen(location.x, location.y, location.z);
        projection_admitted([x, y], self.admission)
    }
}

pub(crate) fn voxel_anim_visitor<'a>(
    platform: &'a PlatformState,
    renderer: &'a RendererState,
    screen: &'a GameScreen,
    match_state: &'a MatchState,
    process_assets: &'a ProcessAssets,
    persistence: &'a PersistenceState,
    order: &'a NativeDisplayOrder,
) -> Option<impl FnMut(&mut PlannedObjects, u64) + 'a> {
    let (Some(rt), Some(assets)) = (
        match_state.sim_runtime.presentation(),
        process_assets.manager(),
    ) else {
        return None;
    };
    let sim = &rt.simulation;
    let terrain = sim.resolved_terrain()?;
    if sim.voxel_anims().is_empty() {
        return None;
    }
    let rules = &rt.resources.rules;
    let view = DebrisView {
        terrain,
        admission: TacticalAdmission::of_state(
            platform,
            renderer,
            screen,
            match_state,
            persistence,
        ),
        axis: super::helpers::depth_axis(&match_state.match_presentation),
    };
    let presentation = &match_state.match_presentation;
    Some(move |objects: &mut PlannedObjects, id: u64| {

        let Some(piece) = sim.voxel_anims().get(id).filter(|piece| view.admits(piece)) else {
            return;
        };
        let kind = rules.voxel_anim_type(piece.type_id());

        if let Some(debris) = rules.voxel_anim_declared_model(piece.type_id()) {
            let Some(declared) = debris.model.as_ref() else {
                return;
            };
            let palette = piece_palette(
                piece,
                kind,
                sim,
                presentation.effective_house_color_map(),
                presentation.lighting.grid(),
            );
            let remap_row = palette.0;
            voxel_anim_draw_instance(
                id,
                piece,
                kind,
                palette,
                &view,
                order,
                objects,
                |section, matrix| {
                    super::model_art::voxel_anim_model_entry(
                        &renderer.model_frame,
                        rules,
                        declared,
                        debris.shared,
                        section,
                        matrix,
                        remap_row,
                    )
                },
            );
            return;
        }
        let Some(model) = rules.voxel_anim_model(piece.type_id()) else {
            return;
        };
        let palette = piece_palette(
            piece,
            kind,
            sim,
            presentation.effective_house_color_map(),
            presentation.lighting.grid(),
        );
        voxel_anim_draw_instance(
            id,
            piece,
            kind,
            palette,
            &view,
            order,
            objects,

            |section, matrix| {
                let mut images = presentation.voxel_images.borrow_mut();
                let mut cache = renderer.vxl_pose_frame_cache.borrow_mut();
                let depth_tested = images.part_style(false);
                let (body, shadow) =
                    cache.render_tumble(assets, model, section, matrix, depth_tested, None)?;
                if let Some(shadow) = shadow {
                    images.render_shadow(None, false, 0, shadow.native_size());
                }
                let page = |entry: UnitSpriteEntry| (ObjectTexture::UnitPosePage(entry.page), entry);
                if !images.render_part(false, body.native_size()).stale {
                    return Some((page(body), shadow.map(page)));
                }
                let (body, _) = cache.render_tumble(
                    assets,
                    model,
                    section,
                    matrix,
                    true,
                    Some(images.depth_map()),
                )?;
                Some((page(body), shadow.map(page)))
            },
        );
    })
}

fn voxel_anim_draw_instance(
    id: u64,
    piece: &VoxelAnimObject,
    kind: &VoxelAnimType,
    (remap_row, source_palette, palette_light): (u32, u32, PaletteLight),
    view: &DebrisView<'_>,
    order: &NativeDisplayOrder,
    objects: &mut PlannedObjects,
    render: impl FnOnce(i32, glam::Mat4) -> Option<(PieceImage, Option<PieceImage>)>,
) -> Option<()> {
    let parent = order.object_draw(id, SpriteEncoding::Voxel)?;
    let location = piece.world_coord();
    let (ground_z, deck) = super::foot_depth::floor_probe(view.terrain, location.x, location.y)?;
    let geometry = geometry(location, ground_z, deck);
    let matrix = piece.bounce().drawing_matrix().ok().map(|matrix| {
        crate::render::vxl_raster::hva_to_mat4(&matrix.map(|v| f32::from_bits(v.bits())), 1.)
    })?;
    let (body, shadow) = render(kind.voxel_index, matrix)?;
    let depth = crate::render::native_z::depth_for_row(
        geometry.body.point[1] + adjust_for_z_standard(location.z) as f32,
        view.axis.origin_y,
        view.axis.world_height,
    );
    let shadow = shadow.map(|shadow| {

        let draw_state = match shadow.0 {
            ObjectTexture::SpriteAtlasEdit(..) => DrawState::default(),
            _ => DrawState {
                fx_flags: FX_SHADOW,
                ..DrawState::default()
            },
        };
        pose_piece(
            shadow,
            geometry.shadow,
            depth,
            draw_state,
            PaletteLight::default(),
            source_palette,
        )
    });

    let draw_state = if kind.translucent {
        DrawState::translucent(remap_row)
    } else {
        DrawState {
            remap_row,
            ..DrawState::default()
        }
    };
    let body = pose_piece(
        body,
        geometry.body,
        depth,
        draw_state,
        palette_light,
        source_palette,
    );
    objects.object(parent, shadow.into_iter().chain([body]));
    Some(())
}

type PieceImage = super::model_art::DebrisImage;

fn pose_piece(
    (target, entry): PieceImage,
    at: PieceGeometry,
    depth: f32,
    draw_state: DrawState,
    palette_light: PaletteLight,
    source_palette: u32,
) -> ObjectPieceInstance {

    let source_palette = match target {
        ObjectTexture::ShpPage(_) | ObjectTexture::SpriteAtlasEdit(..) => 0,
        _ => source_palette,
    };
    ObjectPieceInstance {
        target,
        render_z: RenderZPolicy::ReadOnly,
        instance: SpriteInstance {
            position: [at.point[0] + entry.offset_x, at.point[1] + entry.offset_y],
            size: entry.pixel_size,
            uv_origin: entry.uv_origin,
            uv_size: entry.uv_size,
            depth,
            tint: crate::map::lighting::DEFAULT_TINT,
            palette_light,
            source_palette,
            alpha: 1.0,
            draw_state,
            z_adjust: at.z_adjust as f32,
            z_gradient: VOXEL_Z_GRADIENT,
            ..Default::default()
        },
    }
}

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "voxel_anims_tests.rs"]
mod tests;

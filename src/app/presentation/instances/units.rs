use super::helpers::{
    EntityDrawBand, compute_sprite_depth, ground_sort_row, in_view, projection_admitted,
    tactical_entity_admission,
};
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::presentation::frame::ObjectRecord;
use crate::app::presentation::render::draw_plan_lowering::{
    NativeDisplayOrder, ObjectPieceInstance, ObjectTexture, PlannedObjects,
};
use crate::app::presentation::render_pose::RenderPose;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::presentation::unit_motion::{AirPose, UnitMotion, UnitSample};
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::map::entities::EntityCategory;
use crate::map::lighting;
use crate::map::terrain::{TILE_HEIGHT, TILE_WIDTH};
use crate::render::batch::SpriteInstance;
use crate::render::draw_state::{DrawState, FX_SHADOW};
use crate::render::native_z::{
    SHP_DRAW_Z_ADJUST_PX, ZGradient, pack_voxel_z_gradient, pack_z_gradient,
};
use crate::render::sprite_atlas::{HARVEST_OVERLAY_IMAGE, ShpPaletteContext, ShpSpriteKey};
use crate::render::tactical_draw_plan::RenderZPolicy;
use crate::render::unit_atlas::PoseTilt;
use crate::render::unit_atlas::{
    UnitSpriteEntry, UnitSpriteKey, VxlLayer, canonical_turret_facing, canonical_unit_facing,
};
use crate::render::unit_pose_cache::VxlPoseFrameCache;
use crate::rules::house_colors::{self, HouseColorIndex};
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::voxel_frame_catalog::{
    NO_SPAWN_ALT_SUFFIX, object_draws_turret_parts, object_voxel_turret_index,
};
#[cfg(test)]
use crate::sim::movement::slope_transition::SLOPE_TRANSITION_FRAMES;
use crate::ui::game_screen::GameScreen;
use std::borrow::Cow;

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "hover_draw_tests.rs"]
mod hover_draw_tests;

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "naval_draw_tests.rs"]
mod naval_draw_tests;

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "unit_body_draw_tests.rs"]
mod unit_body_draw_tests;

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "aircraft_body_point_tests.rs"]
mod aircraft_body_point_tests;

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "voxel_image_draw_tests.rs"]
mod voxel_image_draw_tests;

const NATIVE_TURRET_FIRST_START: u8 = 32;
const NATIVE_TURRET_FIRST_END_EXCLUSIVE: u8 = 160;

fn vxl_body_tint(
    grid: &lighting::CellLightGrid,
    cell: (u16, u16),
    category: EntityCategory,
    extra_light: i32,
) -> [f32; 3] {
    match category {
        EntityCategory::Unit | EntityCategory::Aircraft => grid.body_tint_at(cell, extra_light),
        _ => grid.techno_tint_at(cell),
    }
}

fn no_spawn_alt_type_id<'a>(
    base_type: &'a str,
    object: Option<&'a crate::rules::object_type::ObjectType>,
    docked_spawns: Option<usize>,
) -> Option<Cow<'a, str>> {
    let model = object?.no_spawn_alt_model()?;
    (docked_spawns == Some(0)).then(|| {
        if model.strip_suffix(NO_SPAWN_ALT_SUFFIX) == Some(base_type) {
            Cow::Borrowed(model)
        } else {
            Cow::Owned(format!("{base_type}{NO_SPAWN_ALT_SUFFIX}"))
        }
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UnitRenderSlopeState {
    Stable(u8),
    Transition {
        from_slope: u8,
        to_slope: u8,
        phase_num: i32,
        phase_den: u8,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum UnitTextureSource {
    Stable(usize),
    Pose(usize),

    Styled(usize),
}

impl UnitTextureSource {
    pub(super) fn target(self) -> ObjectTexture {
        match self {
            Self::Stable(page) => ObjectTexture::UnitAtlasPage(page),
            Self::Pose(page) | Self::Styled(page) => ObjectTexture::UnitPosePage(page),
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct VoxelDrawer {
    pub use_buffer: bool,
    pub disable_voxel_cache: bool,
    pub disable_shadow_cache: bool,
}

impl VoxelDrawer {
    pub(super) fn of(rules: Option<&crate::rules::ruleset::RuleSet>, type_id: &str) -> Self {
        let Some(rules) = rules.filter(|rules| rules.object(type_id).is_some()) else {
            return Self::default();
        };

        let entry = rules.art().exact_entry(type_id);
        Self {
            use_buffer: entry.is_some_and(|entry| entry.use_buffer),
            disable_voxel_cache: entry.is_some_and(|entry| entry.disable_voxel_cache),
            disable_shadow_cache: entry.is_some_and(|entry| entry.disable_shadow_cache),
        }
    }
}

pub(crate) struct DepthTestedImages<'a> {

    pub pose_cache: &'a std::cell::RefCell<crate::render::unit_pose_cache::VxlPoseFrameCache>,
    pub assets: &'a crate::assets::asset_manager::AssetManager,
    pub rules: Option<&'a crate::rules::ruleset::RuleSet>,
}

impl<'a> DepthTestedImages<'a> {
    pub(super) fn of(
        vxl_pose_frame_cache: &'a std::cell::RefCell<VxlPoseFrameCache>,
        frontend: &'a FrontendState,
        match_state: &'a MatchState,
        process_assets: &'a ProcessAssets,
    ) -> Option<Self> {
        Some(Self {
            pose_cache: vxl_pose_frame_cache,
            assets: process_assets.manager()?,
            rules: crate::app::state::active_rules(frontend, match_state),
        })
    }

    pub(super) fn render_live(
        &self,
        render: crate::render::voxel_image_cache::PartRender,
        depth: &mut crate::render::vxl_raster::DepthMap,
        key: &UnitSpriteKey,
        tilt: Option<crate::render::unit_atlas::PoseTilt>,
        page: crate::render::unit_pose_cache::LivePage,
    ) -> Option<(UnitSpriteEntry, u32)> {
        if !render.live {
            return None;
        }
        let page = if render.stale {
            page
        } else {
            crate::render::unit_pose_cache::LivePage::None
        };
        self.pose_cache
            .borrow_mut()
            .render_live(self.assets, self.rules, key, tilt, depth, page)
    }
}

pub(super) fn cached_part_entry(
    images: &mut crate::render::voxel_image_cache::VoxelImageCache,
    atlas: &crate::render::unit_atlas::UnitAtlas,
    depth_tested_images: Option<&DepthTestedImages<'_>>,
    drawer: VoxelDrawer,
    image: Option<crate::render::voxel_image_cache::VoxelImageKey>,
    key: &UnitSpriteKey,
) -> Option<(UnitSpriteEntry, UnitTextureSource)> {
    use crate::render::unit_pose_cache::LivePage;
    let (drawn, entry) = atlas_get_with_frame_fallback(atlas, key)?;

    let atlas_style = atlas.raster_style(&drawn).unwrap_or(drawer.use_buffer);
    let variant = |depth_tested: bool| {
        let images = depth_tested_images.filter(|_| depth_tested != atlas_style)?;
        images.pose_cache.borrow_mut().render_styled(
            images.assets,
            images.rules,
            &drawn,
            depth_tested,
        )
    };
    let live = |render, depth: &mut _, page| {
        depth_tested_images?.render_live(render, depth, &drawn, None, page)
    };
    let size = entry.native_size();
    let (depth_tested, stale) = match image.filter(|_| !drawer.disable_voxel_cache) {
        Some(image) => {
            let stored = images.draw(
                image,
                drawer.use_buffer,
                key.barrel_pitch,
                size,
                |render, depth| match live(render, depth, LivePage::Retained) {
                    Some((stale, bytes)) => (Some(stale), bytes),
                    None => (
                        None,
                        variant(render.depth_tested).map_or_else(
                            || atlas.pool_bytes(&drawn).unwrap_or(0),
                            |(_, bytes)| bytes,
                        ),
                    ),
                },
            );
            (stored.depth_tested, stored.stale)
        }
        None => {
            let render = images.render_part(drawer.use_buffer, size);
            let stale = depth_tested_images
                .filter(|_| render.live)
                .and_then(|live| {
                    live.pose_cache.borrow_mut().uncached_body(
                        live.assets,
                        live.rules,
                        &drawn,
                        images.depth_map(),
                        render.stale,
                    )
                });
            (render.depth_tested, stale)
        }
    };
    if let Some(stale) = stale {
        return Some((stale, UnitTextureSource::Styled(stale.page)));
    }
    if depth_tested == atlas_style {
        return Some((entry, UnitTextureSource::Stable(entry.page)));
    }
    let (entry, _) = variant(depth_tested)?;
    Some((entry, UnitTextureSource::Styled(entry.page)))
}

fn clamp_slope_for_render(slope: u8) -> u8 {
    if slope <= 16 { slope } else { 0 }
}

fn terrain_slope_for_render(
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    rx: u16,
    ry: u16,
) -> u8 {
    terrain
        .and_then(|t| t.cell(rx, ry))
        .map(|c| clamp_slope_for_render(c.slope_type))
        .unwrap_or(0)
}

fn unit_shadow_slope(
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
    on_bridge: bool,
    [x, y, _]: [i32; 3],
) -> u8 {

    if on_bridge {
        return 0;
    }
    clamp_slope_for_render(cells.map_or(0, |cells| cells.ground_fields(cells.lookup_world(x, y)).1))
}

fn unit_render_slope_state(
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    entity: &crate::app::presentation::frame::ObjectRecord,
    display_binary_frame: u32,
    band: EntityDrawBand,
    angles: [f32; 2],
) -> UnitRenderSlopeState {
    use crate::rules::locomotor_type::LocomotorKind;

    if let Some(slope_state) = locomotor_render_slope_state(entity, display_binary_frame) {
        return slope_state;
    }
    if entity.on_bridge() || entity.category() == EntityCategory::Aircraft {
        return UnitRenderSlopeState::Stable(0);
    }
    let kind = entity
        .locomotor
        .as_ref()
        .map(|locomotor| locomotor.active_kind());

    if matches!(
        kind,
        Some(
            LocomotorKind::Jumpjet
                | LocomotorKind::Teleport
                | LocomotorKind::Walk
                | LocomotorKind::Tunnel
        )
    ) || band != EntityDrawBand::Ground
    {
        return UnitRenderSlopeState::Stable(0);
    }

    if kind == Some(LocomotorKind::Hover) {

        let slope = if crate::map::voxel_pose::voxel_tilt_applies(angles) {
            0
        } else {
            entity.place.hover_draw_slope
        };
        return UnitRenderSlopeState::Stable(clamp_slope_for_render(slope));
    }

    UnitRenderSlopeState::Stable(terrain_slope_for_render(
        terrain,
        entity.position.rx(),
        entity.position.ry(),
    ))
}

fn locomotor_render_slope_state(
    entity: &crate::app::presentation::frame::ObjectRecord,
    display_binary_frame: u32,
) -> Option<UnitRenderSlopeState> {

    let _ = display_binary_frame;
    entity.pose.slope.map(render_slope_phase)
}

fn render_slope_phase(
    phase: crate::sim::movement::slope_transition::SlopeRenderPhase,
) -> UnitRenderSlopeState {
    match phase {
        crate::sim::movement::slope_transition::SlopeRenderPhase::Stable(slope) => {
            UnitRenderSlopeState::Stable(clamp_slope_for_render(slope))
        }
        crate::sim::movement::slope_transition::SlopeRenderPhase::Transition {
            from_slope,
            to_slope,
            phase_num,
            phase_den,
        } => {
            let from_slope = clamp_slope_for_render(from_slope);
            let to_slope = clamp_slope_for_render(to_slope);
            if from_slope == to_slope {
                UnitRenderSlopeState::Stable(to_slope)
            } else {
                UnitRenderSlopeState::Transition {
                    from_slope,
                    to_slope,
                    phase_num,
                    phase_den,
                }
            }
        }
    }
}

const fn display_binary_frame_for_committed_session(committed_binary_frame: u32) -> u32 {
    committed_binary_frame.wrapping_sub(1)
}

fn aircraft_body_offset_y(
    frame: u32,
    entity: &ObjectRecord,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    object: Option<&crate::rules::object_type::ObjectType>,
) -> f32 {
    if entity.category() != EntityCategory::Aircraft {
        return 0.0;
    }
    let Some((taking_off, landing)) = entity
        .locomotor
        .as_ref()
        .and_then(|l| l.fly_phase_callbacks())
    else {
        return 0.0;
    };
    let Some(object) = object else {
        return 0.0;
    };
    let height = entity.place.flight_height;
    let base = entity.place.landing_base;
    let _ = rules;

    #[cfg(feature = "phobos")]
    let no_wobbles = rules.map_or_else(
        || object.is_dropship(),
        |rules| rules.fly_no_wobbles_for(object),
    );
    #[cfg(not(feature = "phobos"))]
    let no_wobbles = object.is_dropship();
    let delta = crate::render::locomotor_visual::fly_draw_point_y(
        frame, no_wobbles, taking_off, landing, height, base,
    ) as f32;
    delta + delta
}

struct VehicleGeometry {
    pose: RenderPose,
    sample: Option<UnitSample>,
    tilt: Option<PoseTilt>,
    transient_tilt: bool,
    body_offset_y: f32,
    committed_body_offset_y: f32,
    xyz: [i32; 3],
    depth_xyz: [i32; 3],
    shadow_offset: [f32; 2],
    lift_correction: f32,
}

impl VehicleGeometry {
    fn read(
        entity: &ObjectRecord,
        band: EntityDrawBand,
        frame: u32,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        object: Option<&crate::rules::object_type::ObjectType>,
        motion: Option<&UnitMotion>,
        revealed: impl FnOnce() -> bool,
    ) -> Self {
        let motion = motion.filter(|motion| motion.sampling());
        let kind = entity.locomotor.as_ref().map(|l| l.active_kind());
        let native = entity.pose;
        let native_tilt = body_pose_with_angles(
            entity,
            band,
            object.is_some_and(|o| o.tilt_crash_jumpjet),
            native.angles,
            native.rocket_pitch,
            object,
            native.fly_bank_direction,
        );
        let location = entity.hud.location;
        let xyz = [location.x, location.y, location.z];
        let air = matches!(
            (entity.category(), kind),
            (EntityCategory::Aircraft, Some(LocomotorKind::Fly))
                | (EntityCategory::Unit, Some(LocomotorKind::Jumpjet))
        );
        let surface_vehicle = entity.category() == EntityCategory::Unit
            && matches!(kind, Some(LocomotorKind::Ship | LocomotorKind::Hover));
        let native_air = AirPose {
            body_offset_y: aircraft_body_offset_y(frame, entity, rules, object),
            ground_y: if (air || surface_vehicle) && motion.is_some() {
                crate::util::lepton::absolute_leptons_to_screen(xyz[0], xyz[1], 0).1
            } else {
                0.0
            },
            tilt: match native_tilt {
                Some(PoseTilt::FlyNormal { pitch, roll }) => [pitch, roll],
                Some(PoseTilt::Jumpjet(angles)) => angles,
                _ if surface_vehicle => native.angles,
                _ => [0.0; 2],
            },
        };
        let mut result = Self {
            pose: native,
            sample: None,
            tilt: native_tilt,
            transient_tilt: false,
            body_offset_y: native_air.body_offset_y,
            committed_body_offset_y: native_air.body_offset_y,
            xyz,
            depth_xyz: [xyz[0], xyz[1], entity.place.world_z_leptons_off_map],
            shadow_offset: [0.0; 2],
            lift_correction: 0.0,
        };
        let Some((motion, sample)) = motion
            .and_then(|motion| motion.sample(entity, band, native_air).map(|s| (motion, s)))
            .filter(|_| revealed())
        else {
            return result;
        };
        result.sample = Some(sample);
        result.pose = motion.pose(sample, native);
        result.depth_xyz[2] = motion.depth_height(sample, result.depth_xyz[2]);
        if air || surface_vehicle {
            let drawn = motion.air_pose(sample);
            result.xyz = motion.world_coord(sample, xyz);
            result.depth_xyz[..2].copy_from_slice(&result.xyz[..2]);
            result.body_offset_y = drawn.body_offset_y;
            let (projected_x, projected_y) =
                crate::util::lepton::absolute_leptons_to_screen(result.xyz[0], result.xyz[1], 0);

            result.shadow_offset = [
                result.pose.screen[0] - projected_x,
                drawn.ground_y - projected_y,
            ];
            result.lift_correction =
                (drawn.ground_y - native_air.ground_y) - (result.pose.screen[1] - native.screen[1]);
            if surface_vehicle {

                result.pose.angles = drawn.tilt;
            } else if drawn.tilt != native_air.tilt {
                let [pitch, roll] = drawn.tilt;
                result.tilt = if pitch == 0.0 && roll == 0.0 {
                    None
                } else if kind == Some(LocomotorKind::Fly) {
                    Some(PoseTilt::FlyNormal { pitch, roll })
                } else {
                    Some(PoseTilt::Jumpjet(drawn.tilt))
                };

                result.transient_tilt = true;
            }
        }
        result
    }

    fn body_point(&self, physical: [f32; 2]) -> [f32; 2] {
        [physical[0], physical[1] + self.body_offset_y]
    }

    fn align_shadow(&self, ground: &mut [f32; 2]) {
        ground[0] += self.shadow_offset[0];
        ground[1] += self.shadow_offset[1];
    }
}

pub(super) fn body_sort_depth(
    presentation: &MatchPresentationState,
    entity: &crate::app::presentation::frame::ObjectRecord,
    drawn_row_y: f32,
    z: u8,
    lift_correction: f32,
) -> f32 {
    compute_sprite_depth(
        presentation,
        ground_sort_row(entity, drawn_row_y) + lift_correction,
        z,
    )
}

pub(crate) fn build_unit_instances(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
    objects: &mut PlannedObjects,
    display_order: &NativeDisplayOrder,
) {
    let Some(frame) = match_state.sim_runtime.frame() else {
        return;
    };
    let Some(mut visit) = unit_visitor(
        platform,
        renderer,
        frontend,
        match_state,
        process_assets,
        persistence,
        display_order,
    ) else {
        return;
    };
    for (entity, band) in super::helpers::drawn_display_entities(frame) {
        visit(objects, entity, band, None);
    }
}

pub(crate) fn unit_visitor<'a>(
    platform: &'a PlatformState,
    renderer: &'a RendererState,
    frontend: &'a FrontendState,
    match_state: &'a MatchState,
    process_assets: &'a ProcessAssets,
    persistence: &'a PersistenceState,
    display_order: &'a NativeDisplayOrder,
) -> Option<
    impl FnMut(
        &mut PlannedObjects,
        &crate::app::presentation::frame::ObjectRecord,
        EntityDrawBand,
        Option<&mut super::shp::ShpVisit<'_>>,
    ) + 'a,
> {
    let runtime = match_state.sim_runtime.presentation()?;
    let sim = &runtime.simulation;
    let atlas = match_state.match_presentation.unit_atlas.as_ref()?;
    let frame = match_state.sim_runtime.frame()?;
    let z = match_state.input.zoom_level;

    let display_binary_frame =
        display_binary_frame_for_committed_session(sim.session().binary_frame());
    let (cam_x, cam_y, sw, sh) = (
        match_state.input.camera_x,
        match_state.input.camera_y,
        renderer.render_width(&frontend.screen) as f32 / z,
        renderer.render_height(&frontend.screen) as f32 / z,
    );
    let admission = super::helpers::TacticalAdmission::of_state(
        platform,
        renderer,
        &frontend.screen,
        match_state,
        persistence,
    );
    let local_owner = crate::app::input::commands::preferred_local_owner_name(match_state);
    let local_owner_id = local_owner.as_deref().and_then(|o| sim.interner().get(o));
    let ignore_visibility = match_state.sandbox_full_visibility;
    let art_reg: Option<&crate::rules::art_data::ArtRegistry> =
        crate::app::state::active_rules(frontend, match_state).map(|rules| rules.art());

    let model_art = crate::app::state::active_rules(frontend, match_state)
        .filter(|rules| rules.declares_models());
    let terrain = sim.resolved_terrain();

    let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::isolated);
    match_state
        .match_presentation
        .sinking_waterlines
        .borrow_mut()
        .retain(|id| frame.contains(id));

    let surface_view = crate::app::presentation::render::tactical_surface_line_viewport(
        platform,
        renderer,
        &frontend.screen,
        match_state,
        persistence,
    );

    let mut owner_colours: crate::util::lookup_hash::LookupMap<
        crate::sim::intern::InternedId,
        HouseColorIndex,
    > = Default::default();
    let mut drawers: crate::util::lookup_hash::LookupMap<
        crate::sim::intern::InternedId,
        VoxelDrawer,
    > = Default::default();
    let mut models: crate::util::lookup_hash::LookupMap<smol_str::SmolStr, ModelFacts> =
        Default::default();

    let mut pieces = Vec::new();
    let mut cargo_pieces = Vec::new();
    Some(
        move |objects: &mut PlannedObjects,
              entity: &crate::app::presentation::frame::ObjectRecord,
              member_band: EntityDrawBand,
              shp_cargo: Option<&mut super::shp::ShpVisit<'_>>| {

            let mut draw = |entity: &crate::app::presentation::frame::ObjectRecord,
                            carried: Option<CarriedDraw>,
                            pieces: &mut Vec<ObjectPieceInstance>|
             -> Option<DrawnBody> {
                if entity.category() != EntityCategory::Unit && !entity.is_voxel() {
                    return None;
                }
                let band = carried.map_or(member_band, |carried| carried.band);

                let motion = &match_state.match_presentation.unit_motion;

                if carried.is_none() {
                    let distant = if entity.category() == EntityCategory::Unit {
                        !projection_admitted(entity.pose.screen, admission)
                            && !motion
                                .painted_anchor(entity.stable_id())
                                .is_some_and(|p| projection_admitted(p, admission))
                    } else {
                        frame
                            .slot_and_span(entity.stable_id())
                            .is_some_and(|(_, span)| {
                                !in_view(
                                    span.x,
                                    span.top,
                                    TILE_WIDTH,
                                    span.bottom - span.top + TILE_HEIGHT,
                                    cam_x,
                                    cam_y,
                                    sw,
                                    sh,
                                    480.0,
                                )
                            })
                    };
                    if distant {
                        return None;
                    }
                }
                let rules = crate::app::state::active_rules(frontend, match_state);
                let object_type =
                    rules.and_then(|rules| sim.interner().object_type(entity.type_ref(), rules));
                let geometry = VehicleGeometry::read(
                    entity,
                    band,
                    sim.session().binary_frame(),
                    rules,
                    object_type,
                    (carried.is_none() && entity.is_voxel()).then_some(motion),
                    || {
                        ignore_visibility
                            || local_owner_id.is_none_or(|viewer| {
                                super::helpers::cell_revealed(
                                    sim.fog(),
                                    viewer,
                                    (entity.position.rx(), entity.position.ry()),
                                    cells.as_ref(),
                                )
                            })
                    },
                );
                let aircraft_shadow = aircraft_draw_shadow(entity, object_type, terrain, &geometry);
                let render_pose = geometry.pose;

                let anchor = unit_draw_anchor(
                    entity,
                    render_pose.screen,
                    admission,
                    [cam_x, cam_y, sw, sh],
                    aircraft_shadow.as_ref().map(|pose| pose.anchor),
                );
                let sx = match (carried, anchor) {
                    (Some(_), _) => 0.0,
                    (None, Some([sx, _sy])) => sx,
                    (None, None) => return None,
                };
                let sy = render_pose.screen[1] - render_pose.visual_lift;

                let pos = &entity.position;
                let mut observer = entity.seen.observer;
                let Some((type_name, mut body)) = unit_body_draw(
                    entity,
                    sim.interner(),
                    crate::app::state::active_rules(frontend, match_state),
                    band,
                    sim.session().binary_frame(),
                    observer,
                    cells.as_ref(),
                ) else {
                    return None;
                };

                if let Some(tilt) = geometry.tilt {
                    body = BodyDraw::Pose(tilt);
                } else if matches!(body, BodyDraw::Pose(_)) {
                    body = BodyDraw::Composite;
                }

                let no_shadow = carried.is_some()
                    || crate::app::state::active_rules(frontend, match_state)
                        .and_then(|rules| sim.interner().object_type(entity.type_ref(), rules))
                        .is_some_and(|object| object.no_shadow);
                let type_str = type_name.as_ref();

                let declared_model = model_art
                    .and_then(|rules| super::model_units::declared_model_of(rules, type_str));

                let model_object = drawn_model_object(
                    entity,
                    type_str,
                    sim.interner(),
                    crate::app::state::active_rules(frontend, match_state),
                );
                observer.drawn_voxel = Some(true);
                let remap_owner = entity
                    .disguise
                    .as_ref()
                    .filter(|_| {
                        DrawState::draws_disguise(entity, sim.session().binary_frame(), observer)
                    })
                    .and_then(|state| state.house())
                    .unwrap_or(entity.owner());
                let hc: HouseColorIndex = *owner_colours.entry(remap_owner).or_insert_with(|| {
                    match_state
                        .match_presentation
                        .effective_house_color_map()
                        .get(sim.interner().resolve(remap_owner))
                        .copied()
                        .unwrap_or_default()
                });

                let draw_decision = match carried {
                    Some(_) => carried_admission(
                        entity,
                        sim.session().binary_frame(),
                        house_color_to_remap_row(hc),
                        observer,
                    ),
                    None => tactical_entity_admission(
                        super::helpers::TacticalEntityPurpose::Drawing,
                        entity,
                        local_owner_id,
                        sim.fog(),
                        ignore_visibility,
                        sim.session().binary_frame(),
                        house_color_to_remap_row(hc),
                        observer,
                    ),
                }?;

                let slope_state = render_pose
                    .slope
                    .map(render_slope_phase)
                    .unwrap_or_else(|| {
                        unit_render_slope_state(
                            match_state.terrain_template(),
                            entity,
                            display_binary_frame,
                            band,
                            render_pose.angles,
                        )
                    });

                let shadow_slope =
                    unit_shadow_slope(cells.as_ref(), entity.on_bridge(), geometry.xyz);
                let interp_z = pos.z();
                let draw_state = draw_decision.state;
                let extra_light = crate::app::presentation::lighting::body_extra_light(
                    entity,
                    &runtime.resources.rules,
                    sim,
                    cells.as_ref(),
                );
                let tint = vxl_body_tint(
                    match_state.match_presentation.lighting.grid(),
                    (pos.rx(), pos.ry()),
                    entity.category(),
                    extra_light,
                );
                let palette_light = crate::app::presentation::lighting::body_palette_light(
                    match_state.match_presentation.lighting.grid(),
                    (pos.rx(), pos.ry()),
                    extra_light,
                );

                let (body_tint, body_light) =
                    crate::app::presentation::lighting::techno_effect_light(
                        entity,
                        tint,
                        palette_light,
                        sim,
                        crate::app::state::active_rules(frontend, match_state),
                        crate::app::presentation::lighting::TechnoDraw::Voxel,
                    );
                let (body_tint, body_light) =
                    crate::app::presentation::lighting::unit_voxel_effect_light(
                        entity,
                        body_tint,
                        body_light,
                        crate::app::state::active_rules(frontend, match_state),
                        sim,
                        sim.session().binary_frame(),
                    );
                let [center_x, center_y] = match carried {
                    Some(carried) => carried_body_point(carried.point, entity),
                    None => [sx, sy],
                };

                let body_point = geometry.body_point([center_x, center_y]);

                let dock_depth_y_offset: f32 = if entity.miner.is_some()
                    && sim
                        .occupancy()
                        .first_building_on_layer(
                            pos.rx(),
                            pos.ry(),
                            crate::sim::movement::locomotor::MovementLayer::Ground,
                        )
                        .is_some()
                {
                    TILE_HEIGHT
                } else {
                    0.0
                };

                let turret_index =
                    object_voxel_turret_index(model_object, entity.current_turret_index());
                let model = *models
                    .entry(smol_str::SmolStr::new(type_str))
                    .or_insert_with(|| ModelFacts {
                        body_frames: body_frame_count(type_str, &atlas.frame_counts),
                        turret_offset: art_reg
                            .and_then(|art| art.get(type_str))
                            .map_or(0, |entry| entry.turret_offset),
                    });
                let (anim_frame, turret_frame) = animation_frames_of(
                    entity,
                    type_str,
                    model.body_frames,
                    turret_index,
                    &atlas.frame_counts,
                );

                let alpha: f32 = 1.0;

                let drawer_type = super::helpers::unit_draw_type_ref(
                    entity,
                    sim.interner(),
                    crate::app::state::active_rules(frontend, match_state),
                );
                let drawer = *drawers.entry(drawer_type).or_insert_with(|| {
                    VoxelDrawer::of(
                        crate::app::state::active_rules(frontend, match_state),
                        sim.interner().resolve(drawer_type),
                    )
                });

                if let Some(pose) = aircraft_shadow.filter(|_| declared_model.is_none()) {
                    emit_aircraft_shadow_sprite(
                        match_state,
                        atlas,
                        drawer,
                        entity,
                        type_str,
                        anim_frame,
                        pose,
                        geometry.xyz,
                        draw_state,
                        pieces,
                    );
                }

                let body_facing = (render_pose.body >> 8) as u8;
                let mut ground_pose = ground_pose_with_angles(
                    entity,
                    slope_state,
                    sim.session().binary_frame(),
                    render_pose.angles,
                );
                if let Some(ground_pose) = ground_pose.as_mut() {
                    ground_pose.body_facing =
                        crate::render::vxl_raster::voxel_facing_step_u16(render_pose.body) * 8;
                }
                if let Some(declared) = declared_model {
                    let (turret_facing, barrel_elevation) = match body {
                        BodyDraw::Turret { .. } => (render_pose.turret, render_pose.barrel),
                        _ => (render_pose.body, render_pose.barrel),
                    };
                    let shadow = model_shadow_draw(
                        match_state,
                        crate::app::state::active_rules(frontend, match_state),
                        entity,
                        [type_str, sim.interner().resolve(entity.type_ref())],
                        no_shadow,
                        band,
                        aircraft_shadow.as_ref(),
                        &geometry,
                        body_facing,
                        shadow_slope,
                        [center_x, center_y],
                    );
                    super::model_units::emit_model_unit(
                        super::model_units::ModelUnitContext {
                            platform,
                            renderer,
                            frontend,
                            match_state,
                            persistence,
                        },
                        declared,
                        super::model_units::ModelUnitPose {
                            tilt: match body {
                                BodyDraw::Pose(tilt) => Some(tilt),
                                _ => None,
                            },
                            ground: ground_pose,
                            slope_type: stable_slope_for_key(slope_state),
                            slope_blend: slope_blend_for_render_state(slope_state),
                            body_facing,
                            turret_facing: (turret_facing >> 8) as u8,
                            barrel_pitch: crate::render::vxl_raster::voxel_facing_step_u16(
                                barrel_elevation,
                            ) as i8
                                - 8,
                            turret_offset: model.turret_offset,
                            gun: u32::try_from(turret_index).ok(),
                        },
                        super::model_units::ModelUnitDraw {
                            entity,
                            center: body_point,
                            depth_xyz: geometry.depth_xyz,
                            lift_correction: geometry.lift_correction,
                            dock_depth_y_offset,
                            z: interp_z,
                            tint: body_tint,
                            light: body_light,
                            draw_state,
                            house: hc,
                        },
                        shadow,
                        pieces,
                    );
                } else if let BodyDraw::Pose(tilt) = body {
                    let key = UnitSpriteKey {
                        type_id: type_str.into(),
                        turret_index,
                        facing: canonical_unit_facing(body_facing),
                        layer: VxlLayer::Composite,
                        frame: anim_frame,
                        slope_type: stable_slope_for_key(slope_state),
                        barrel_pitch: 0,
                    };

                    let extra = match tilt {
                        PoseTilt::FlyNormal { .. } if geometry.transient_tilt => None,
                        crate::render::unit_atlas::PoseTilt::FlyNormal { pitch, .. } => {
                            use crate::sim::movement::facing_class::RotationDirection;
                            let roll = match render_pose.fly_bank_direction {
                                Some(RotationDirection::Positive) => 1,
                                Some(RotationDirection::Negative) => 2,
                                None => 0,
                            };
                            Some(u32::from(pitch != 0.0) << 2 | roll)
                        }
                        crate::render::unit_atlas::PoseTilt::Rocket(_) => {
                            rocket_draw_key_bits(entity)
                        }
                        _ => None,
                    };
                    let image =
                        extra.map(|extra| crate::render::voxel_image_cache::VoxelImageKey {
                            cache: crate::render::voxel_image_cache::VoxelCache::Body,
                            sprite: key.clone(),
                            extra,
                        });
                    emit_pose_sprite(
                        platform,
                        renderer,
                        frontend,
                        match_state,
                        process_assets,
                        persistence,
                        &geometry,
                        pieces,
                        entity,
                        drawer,
                        image,
                        &key,
                        tilt,
                        body_point,
                        interp_z,
                        body_tint,
                        body_light,
                        draw_state,
                    );
                } else if ground_pose.is_some() || matches!(body, BodyDraw::Turret { .. }) {
                    let (turret_facing, barrel_elevation) = match body {
                        BodyDraw::Turret {
                            turret: _,
                            barrel_elevation: _,
                        } => (render_pose.turret, render_pose.barrel),
                        _ => (render_pose.body, render_pose.barrel),
                    };

                    emit_turret_unit_sprites(
                        no_shadow,
                        &geometry,
                        atlas,
                        drawer,
                        model.turret_offset,
                        entity,
                        type_str,
                        body_facing,
                        turret_facing,
                        turret_index,
                        barrel_elevation,
                        hc,
                        center_x,
                        center_y,
                        platform,
                        renderer,
                        frontend,
                        match_state,
                        process_assets,
                        persistence,
                        interp_z,
                        body_tint,
                        body_light,
                        alpha,
                        draw_state,
                        anim_frame,
                        turret_frame,
                        dock_depth_y_offset,
                        slope_state,
                        shadow_slope,
                        band,
                        ground_pose,
                        pieces,
                    );
                } else {

                    let key: UnitSpriteKey = UnitSpriteKey {
                        type_id: type_str.into(),
                        turret_index: 0,
                        facing: canonical_unit_facing(body_facing),
                        layer: if object_draws_turret_parts(model_object, 0) {
                            VxlLayer::Body
                        } else {
                            VxlLayer::Composite
                        },
                        frame: anim_frame,
                        slope_type: stable_slope_for_key(slope_state),
                        barrel_pitch: 0,
                    };
                    let image = crate::render::voxel_image_cache::VoxelImageKey::new(
                        crate::render::voxel_image_cache::VoxelCache::Body,
                        key.clone(),
                    );
                    if let Some((entry, texture_source)) = voxel_part_entry(
                        &renderer.vxl_pose_frame_cache,
                        frontend,
                        match_state,
                        process_assets,
                        atlas,
                        drawer,
                        Some(image),
                        &key,
                        None,
                    ) {
                        let depth_y: f32 =
                            center_y + entry.offset_y + entry.pixel_size[1] + dock_depth_y_offset;
                        let depth: f32 = body_sort_depth(
                            &match_state.match_presentation,
                            entity,
                            depth_y,
                            interp_z,
                            geometry.lift_correction,
                        );
                        let voxel_adjust = super::foot_depth::unit_z_adjust(
                            &match_state.sim_runtime,
                            entity,
                            true,
                            Some(geometry.depth_xyz),
                        ) as f32;
                        let native_shadow = !matches!(texture_source, UnitTextureSource::Pose(_))
                            && prepare_unit_shadow(
                                &renderer.vxl_pose_frame_cache,
                                &match_state.match_presentation,
                                atlas,
                                entity,
                                type_str,
                                body_facing,
                                no_shadow,
                                slope_state,
                                band,
                                [(entry, texture_source, [0.0, 0.0])],
                            );
                        if !native_shadow {
                            emit_unit_shadow_sprite(
                                &match_state.match_presentation,
                                drawer,
                                false,
                                native_shadow,
                                no_shadow,
                                voxel_adjust,
                                atlas,
                                entity,
                                type_str,
                                body_facing,
                                center_x,
                                center_y,
                                depth,
                                draw_state,
                                shadow_slope,
                                band,
                                pieces,
                            );
                        }
                        let body_center = body_point;
                        let body_depth = body_sort_depth(
                            &match_state.match_presentation,
                            entity,
                            body_center[1]
                                + entry.offset_y
                                + entry.pixel_size[1]
                                + dock_depth_y_offset,
                            interp_z,
                            geometry.lift_correction,
                        );
                        let bounds = composite_draw_bounds([(entry, body_center)]);
                        let (composite_rect, split) =
                            bounds.depth_rect(super::foot_depth::unit_bridge_split(
                                &match_state.sim_runtime,
                                entity,
                                true,
                                geometry.depth_xyz,
                            ));
                        let body_draw_state = unit_body_draw_state(
                            platform,
                            renderer,
                            &frontend.screen,
                            match_state,
                            persistence,
                            entity,
                            draw_state,
                            bounds,
                        );
                        let sprite = SpriteInstance {
                            position: [
                                body_center[0] + entry.offset_x,
                                body_center[1] + entry.offset_y,
                            ],
                            size: entry.pixel_size,
                            uv_origin: entry.uv_origin,
                            uv_size: entry.uv_size,
                            depth: body_depth,
                            tint: body_tint,
                            palette_light: body_light,
                            alpha,
                            draw_state: body_draw_state,
                            z_adjust: voxel_adjust,
                            z_gradient: pack_voxel_z_gradient(ZGradient::Vertical, split),
                            zshape_origin: composite_rect,
                            ..Default::default()
                        };
                        push_unit_sprite(texture_source, sprite, pieces);
                        if native_shadow {
                            emit_unit_shadow_sprite(
                                &match_state.match_presentation,
                                drawer,
                                false,
                                native_shadow,
                                no_shadow,
                                voxel_adjust,
                                atlas,
                                entity,
                                type_str,
                                body_facing,
                                center_x,
                                center_y,
                                depth,
                                draw_state,
                                shadow_slope,
                                band,
                                pieces,
                            );
                        }
                    }
                }

                if declared_model.is_none() {
                    emit_lifted_unit_shadow(
                        &renderer.vxl_pose_frame_cache,
                        frontend,
                        match_state,
                        atlas,
                        drawer,
                        entity,
                        type_str,
                        [center_x, center_y],
                        &geometry,
                        no_shadow,
                        draw_state,
                        band,
                        pieces,
                    );
                }

                if carried.is_none()
                    && let Some(overlay) = harvest_overlay(
                        crate::app::state::active_rules(frontend, match_state),
                        sim,
                        entity,
                    )
                    && let Some((page, instance)) = emit_harvest_overlay(
                        match_state,
                        entity,
                        &overlay,
                        {
                            let arm =
                                harvest_arm_screen_position(entity, sim.session().binary_frame());
                            (
                                arm.0 + render_pose.screen[0] - entity.pose.screen[0],
                                arm.1 + render_pose.screen[1] - entity.pose.screen[1],
                            )
                        },
                        pos.z(),
                        tint,
                        palette_light.brightness(),
                        draw_state,
                    )
                {
                    pieces.push(ObjectPieceInstance {
                        target: ObjectTexture::ShpPage(page),
                        render_z: RenderZPolicy::ReadOnly,
                        instance,
                    });
                }

                Some(DrawnBody {
                    render_pose,
                    sample: geometry.sample,
                    body_point,
                    committed_body_point: [
                        entity.pose.screen[0],
                        entity.pose.screen[1] - entity.pose.visual_lift
                            + geometry.committed_body_offset_y,
                    ],
                    band,
                })
            };
            pieces.clear();
            cargo_pieces.clear();
            let Some(drawn) = draw(entity, None, &mut pieces) else {
                return;
            };
            let render_pose = drawn.render_pose;

            if let Some(cargo) = entity.drawn_cargo.and_then(|cargo| frame.object(cargo)) {
                let carried = CarriedDraw {
                    point: drawn.body_point,
                    band: drawn.band,
                };
                if draw(cargo, Some(carried), &mut cargo_pieces).is_none() {
                    cargo_pieces.clear();

                    if let Some(shp) = shp_cargo {
                        shp(
                            super::shp::ShpDraw::Carried {
                                carrier: drawn.body_point,
                                pieces: &mut cargo_pieces,
                            },
                            cargo,
                        );
                    }
                }
            }

            if !(pieces.is_empty() && cargo_pieces.is_empty()) {
                let parent = display_order.object_draw(
                    entity.stable_id(),
                    crate::render::tactical_draw_plan::SpriteEncoding::Voxel,
                );
                if let Some(parent) = parent {
                    if let Some(sample) = drawn.sample
                        && pieces.iter().any(|p| {
                            let instance = &p.instance;
                            in_view(
                                instance.position[0],
                                instance.position[1],
                                instance.size[0],
                                instance.size[1],
                                admission.corner[0],
                                admission.corner[1],
                                admission.size[0],
                                admission.size[1],
                                0.0,
                            )
                        })
                    {
                        match_state
                            .match_presentation
                            .unit_motion
                            .drawn(entity.stable_id(), sample);
                    }

                    match_state.match_diagnostics.record_actor_draw(
                        sim,
                        entity,
                        sim.session().binary_frame(),
                        drawn.body_point,
                        drawn.committed_body_point,
                        render_pose.body,
                        None,
                    );
                    let planned =
                        objects.object(parent, cargo_pieces.drain(..).chain(pieces.drain(..)));
                    if let Some(rules) = crate::app::state::active_rules(frontend, match_state) {
                        planned.tail_draws =
                            crate::app::presentation::target_lines::target_laser_draws(
                                Some(&match_state.match_presentation.unit_motion),
                                entity,
                                sim,
                                rules,
                                || {
                                    match_state
                                        .match_presentation
                                        .surface_palette(process_assets.manager())
                                },
                                surface_view,
                            );
                    }
                }
            }
        },
    )
}

pub(crate) const CARRIED_DROP_PIXELS: f32 = 14.0;

pub(crate) fn carried_body_point(
    carrier: [f32; 2],
    cargo: &crate::app::presentation::frame::ObjectRecord,
) -> [f32; 2] {
    let drop = if cargo.on_carryall {
        CARRIED_DROP_PIXELS
    } else {
        0.0
    };
    [
        carrier[0],
        carrier[1] - f32::from(cargo.ion_blast_lift_pixels()) + drop,
    ]
}

pub(crate) fn carried_admission(
    cargo: &crate::app::presentation::frame::ObjectRecord,
    binary_frame: u32,
    remap_row: u32,
    observer: crate::render::draw_state::ObserverDrawContext,
) -> Option<crate::render::draw_state::DrawDecision> {
    Some(DrawState::for_entity(
        cargo,
        binary_frame,
        remap_row,
        observer,
    ))
    .filter(|decision| decision.visible)
}

#[derive(Debug, Clone, Copy)]
struct CarriedDraw {
    point: [f32; 2],
    band: EntityDrawBand,
}

struct DrawnBody {
    render_pose: crate::app::presentation::render_pose::RenderPose,
    sample: Option<UnitSample>,

    body_point: [f32; 2],
    committed_body_point: [f32; 2],
    band: EntityDrawBand,
}

#[derive(Clone, Copy)]
struct ModelFacts {
    body_frames: u32,
    turret_offset: i32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum BodyDraw {

    Pose(crate::render::unit_atlas::PoseTilt),

    Turret { turret: u16, barrel_elevation: u16 },

    Composite,
}

fn unit_animation_frames(
    entity: &crate::app::presentation::frame::ObjectRecord,
    model: &str,
    turret_index: i32,
    frame_counts: &VoxelFrameCounts,
) -> (u32, u32) {
    animation_frames_of(
        entity,
        model,
        body_frame_count(model, frame_counts),
        turret_index,
        frame_counts,
    )
}

type VoxelFrameCounts = std::collections::BTreeMap<(smol_str::SmolStr, VxlLayer, i32), u32>;

fn body_frame_count(model: &str, frame_counts: &VoxelFrameCounts) -> u32 {
    let model = smol_str::SmolStr::new(model);
    frame_counts
        .get(&(model.clone(), VxlLayer::Body, 0))
        .or_else(|| frame_counts.get(&(model, VxlLayer::Composite, 0)))
        .copied()
        .unwrap_or(1)
        .max(1)
}

fn animation_frames_of(
    entity: &crate::app::presentation::frame::ObjectRecord,
    model: &str,
    frames: u32,
    turret_index: i32,
    frame_counts: &VoxelFrameCounts,
) -> (u32, u32) {
    animation_frames_with(entity, frames, || {
        frame_counts
            .get(&(
                smol_str::SmolStr::new(model),
                VxlLayer::Turret,
                turret_index,
            ))
            .copied()
    })
}

pub(super) fn animation_frames_with(
    entity: &crate::app::presentation::frame::ObjectRecord,
    frames: u32,
    turret_frames: impl FnOnce() -> Option<u32>,
) -> (u32, u32) {
    let body = ((entity.body_frame_counter.get() as i32) % frames as i32) as u32;
    let turret = if body != 0 || entity.turret_anim_frame.frame() == 0 {
        body
    } else {
        turret_frames()
            .filter(|&frames| frames > 1)
            .map_or(0, |frames| {
                (entity.turret_anim_frame.frame() % frames as i32) as u32
            })
    };
    (body, turret)
}

pub(crate) fn drawn_model_id<'a>(
    entity: &'a crate::app::presentation::frame::ObjectRecord,
    interner: &'a crate::sim::intern::StringInterner,
    rules: Option<&'a crate::rules::ruleset::RuleSet>,
    binary_frame: u32,
    observer: crate::render::draw_state::ObserverDrawContext,
) -> Cow<'a, str> {

    let drawn = entity.type_ref();
    let base_type = interner.resolve(drawn);
    let object = rules.and_then(|rules| interner.object_type(drawn, rules));
    if entity.category() == EntityCategory::Unit
        && entity.is_fully_deployed()
        && let Some(unloading_type) = object.and_then(|object| object.unloading_class.as_deref())
    {
        return Cow::Borrowed(unloading_type);
    }
    let no_spawn_alt = object.is_some_and(crate::rules::object_type::ObjectType::no_spawn_alt);
    if let Some(disguise_type) = entity
        .disguise
        .as_ref()
        .filter(|_| DrawState::draws_disguise(entity, binary_frame, observer))
        .and_then(|disguise| disguise.type_id())
    {
        Cow::Borrowed(interner.resolve(disguise_type))
    } else if let Some(no_spawn_alt_type) = no_spawn_alt_type_id(
        base_type,
        object,
        entity
            .spawn_manager
            .map(|manager| manager.count_docked_spawns()),
    ) {
        no_spawn_alt_type
    } else if let Some(display_override) = (!no_spawn_alt)
        .then_some(entity.display_type_override.image())
        .flatten()
    {
        Cow::Borrowed(interner.resolve(display_override))
    } else {
        Cow::Borrowed(base_type)
    }
}

fn unit_body_draw<'a>(
    entity: &'a crate::app::presentation::frame::ObjectRecord,
    interner: &'a crate::sim::intern::StringInterner,
    rules: Option<&'a crate::rules::ruleset::RuleSet>,
    band: EntityDrawBand,
    binary_frame: u32,
    observer: crate::render::draw_state::ObserverDrawContext,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> Option<(Cow<'a, str>, BodyDraw)> {
    if entity.category() == EntityCategory::Unit && entity.unit_deploying() {
        return None;
    }
    let model = drawn_model_id(entity, interner, rules, binary_frame, observer);
    if !super::helpers::drawn_type_uses_voxel(entity, &model, interner, rules) {
        return None;
    }

    let model = water_image_type(entity, interner, rules, cells).map_or(model, Cow::Borrowed);
    let model_object = drawn_model_object(entity, &model, interner, rules);
    let tilt_crash_jumpjet = model_object.is_some_and(|object| object.tilt_crash_jumpjet);

    let turret_parts = object_draws_turret_parts(model_object, entity.current_turret_index());
    let body = body_draw(entity, band, tilt_crash_jumpjet, turret_parts);
    Some((model, body))
}

pub(super) fn water_image_type<'a>(
    entity: &crate::app::presentation::frame::ObjectRecord,
    interner: &crate::sim::intern::StringInterner,
    rules: Option<&'a crate::rules::ruleset::RuleSet>,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> Option<&'a str> {
    let rules = rules.filter(|rules| rules.ares())?;
    if entity.category() != EntityCategory::Unit || entity.on_bridge() {
        return None;
    }
    let type_ref = entity
        .display_type_override
        .image()
        .unwrap_or(entity.type_ref());
    let object = interner.object_type_in_category(
        type_ref,
        crate::rules::object_type::ObjectCategory::Vehicle,
        rules,
    )?;
    let image = object.water_image()?;
    let cells = cells?;
    let [x, y] = crate::sim::movement::ground_pose::position_world_xy(&entity.position);
    (cells.land_type(cells.lookup_world(x, y))
        == crate::rules::terrain_rules::LandType::Water.as_index() as i32)
        .then_some(image)
}

pub(super) fn drawn_model_object<'r>(
    entity: &crate::app::presentation::frame::ObjectRecord,
    model: &str,
    interner: &crate::sim::intern::StringInterner,
    rules: Option<&'r crate::rules::ruleset::RuleSet>,
) -> Option<&'r crate::rules::object_type::ObjectType> {
    let rules = rules?;
    if model == interner.resolve(entity.type_ref()) {
        interner.object_type(entity.type_ref(), rules)
    } else {
        rules.object(model)
    }
}

fn body_draw(
    entity: &crate::app::presentation::frame::ObjectRecord,
    band: EntityDrawBand,
    tilt_crash_jumpjet: bool,
    turret_parts: bool,
) -> BodyDraw {
    if let Some(tilt) = body_pose(entity, band, tilt_crash_jumpjet) {
        return BodyDraw::Pose(tilt);
    }
    if !turret_parts {
        return BodyDraw::Composite;
    }
    BodyDraw::Turret {

        turret: entity.pose.turret,
        barrel_elevation: entity.pose.barrel,
    }
}

fn body_pose(
    entity: &crate::app::presentation::frame::ObjectRecord,
    band: EntityDrawBand,
    tilt_crash_jumpjet: bool,
) -> Option<crate::render::unit_atlas::PoseTilt> {

    let angles = entity.pose.angles;
    let pitch = entity.pose.rocket_pitch;
    body_pose_with_angles(entity, band, tilt_crash_jumpjet, angles, pitch, None, None)
}

fn normal_fly_pose(
    entity: &crate::app::presentation::frame::ObjectRecord,
    band: EntityDrawBand,
    object: &crate::rules::object_type::ObjectType,
    bank_direction: Option<crate::sim::movement::facing_class::RotationDirection>,
) -> Option<crate::render::unit_atlas::PoseTilt> {
    use crate::render::unit_atlas::PoseTilt;
    use crate::rules::locomotor_type::LocomotorKind;
    if band == EntityDrawBand::Ground || entity.crash.is_crashing() {
        return None;
    }
    let locomotor = entity.locomotor.as_ref()?;
    if locomotor.active_kind() != LocomotorKind::Fly {
        return None;
    }
    let speed = locomotor.current_fly_speed()?;
    let speed = f64::from_bits(speed.bits());
    if !(speed > object.fly_pitch_speed()) {
        return None;
    }
    let pitch = object.fly_pitch_angle_radians();
    let roll = match bank_direction {
        Some(crate::sim::movement::facing_class::RotationDirection::Positive) => {
            object.fly_roll_angle_f32()
        }
        Some(crate::sim::movement::facing_class::RotationDirection::Negative) => {
            -object.fly_roll_angle_f32()
        }
        None => 0.0,
    };
    (pitch != 0.0 || roll != 0.0).then_some(PoseTilt::FlyNormal { pitch, roll })
}

fn body_pose_with_angles(
    entity: &crate::app::presentation::frame::ObjectRecord,
    band: EntityDrawBand,
    tilt_crash_jumpjet: bool,
    angles: [f32; 2],
    pitch: f32,
    object_type: Option<&crate::rules::object_type::ObjectType>,
    bank_direction: Option<crate::sim::movement::facing_class::RotationDirection>,
) -> Option<crate::render::unit_atlas::PoseTilt> {
    use crate::render::unit_atlas::PoseTilt;
    use crate::rules::locomotor_type::LocomotorKind;

    if let Some(object_type) = object_type
        && let Some(tilt) = normal_fly_pose(entity, band, object_type, bank_direction)
    {
        return Some(tilt);
    }
    let locomotor = entity.locomotor.as_ref()?;
    if locomotor.rocket().is_some() {
        return (pitch != 0.0).then_some(PoseTilt::Rocket(pitch));
    }
    entity.rocking.as_ref()?;
    match locomotor.active_kind() {
        LocomotorKind::Fly if entity.crash.is_crashing() && band != EntityDrawBand::Ground => {
            Some(PoseTilt::Fly(angles))
        }
        LocomotorKind::Jumpjet
            if tilt_crash_jumpjet && crate::map::voxel_pose::voxel_tilt_applies(angles) =>
        {
            Some(PoseTilt::Jumpjet(angles))
        }
        _ => None,
    }
}

#[cfg(test)]
fn ground_pose(
    entity: &crate::app::presentation::frame::ObjectRecord,
    slope: UnitRenderSlopeState,
    binary_frame: u32,
) -> Option<crate::render::vxl_raster::GroundPose> {

    ground_pose_with_angles(entity, slope, binary_frame, entity.pose.angles)
}

fn ground_pose_with_angles(
    entity: &crate::app::presentation::frame::ObjectRecord,
    slope: UnitRenderSlopeState,
    binary_frame: u32,
    angles: [f32; 2],
) -> Option<crate::render::vxl_raster::GroundPose> {
    use crate::rules::locomotor_type::LocomotorKind;
    let locomotor = entity.locomotor.as_ref()?;
    let kind = locomotor.active_kind();
    if !matches!(
        kind,
        LocomotorKind::Drive | LocomotorKind::Ship | LocomotorKind::Hover | LocomotorKind::Tunnel
    ) {
        return None;
    }

    let (angles, tunnel_tilt) = if kind == LocomotorKind::Tunnel {
        (
            [0.0, 0.0],
            Some(locomotor.tunnel_runtime()?.draw_tilt(binary_frame)?),
        )
    } else {
        (angles, None)
    };
    (tunnel_tilt.is_some()
        || matches!(slope, UnitRenderSlopeState::Transition { .. })
        || crate::map::voxel_pose::voxel_tilt_applies(angles))
    .then_some(crate::render::vxl_raster::GroundPose {
        angles,
        tunnel_tilt,
        body_facing: crate::render::vxl_raster::voxel_facing_step_u16(
            entity.body_facing_current(binary_frame),
        ) * 8,
        slope_blend: slope_blend_for_render_state(slope),
        turret_offset: 0,
    })
}

fn rocket_draw_key_bits(entity: &crate::app::presentation::frame::ObjectRecord) -> Option<u32> {
    entity.locomotor.as_ref()?.rocket()?.key_bits
}

fn emit_pose_sprite(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
    geometry: &VehicleGeometry,
    pieces: &mut Vec<ObjectPieceInstance>,
    entity: &crate::app::presentation::frame::ObjectRecord,
    drawer: VoxelDrawer,
    image: Option<crate::render::voxel_image_cache::VoxelImageKey>,
    key: &UnitSpriteKey,
    tilt: crate::render::unit_atlas::PoseTilt,
    [center_x, center_y]: [f32; 2],
    z: u8,
    tint: [f32; 3],
    palette_light: crate::render::palette_light::PaletteLight,
    draw_state: DrawState,
) {
    use crate::render::unit_pose_cache::LivePage;
    let Some(live) = DepthTestedImages::of(
        &renderer.vxl_pose_frame_cache,
        frontend,
        match_state,
        process_assets,
    ) else {
        return;
    };
    let mut images = match_state.match_presentation.voxel_images.borrow_mut();
    let image = image.filter(|_| !drawer.disable_voxel_cache);
    let stored = image.as_ref().and_then(|image| images.hit(image));
    let depth_tested = stored.map_or_else(
        || images.part_style(drawer.use_buffer),
        |stored| stored.depth_tested,
    );
    let Some(clean) = renderer.vxl_pose_frame_cache.borrow_mut().render(
        live.assets,
        crate::app::state::active_rules(frontend, match_state),
        key,
        tilt,
        depth_tested,
    ) else {
        return;
    };
    let size = clean.native_size();
    let stale = match (image, stored) {
        (_, Some(stored)) => stored.stale,

        (Some(image), None) => {
            let bytes = atlas_pool_bytes(&match_state.match_presentation, key);
            images
                .draw(
                    image,
                    drawer.use_buffer,
                    0,
                    size,
                    |render, depth| match live.render_live(
                        render,
                        depth,
                        key,
                        Some(tilt),
                        LivePage::Retained,
                    ) {
                        Some((stale, bytes)) => (Some(stale), bytes),
                        None => (None, bytes),
                    },
                )
                .stale
        }
        (None, None) => {
            let render = images.render_part(drawer.use_buffer, size);
            live.render_live(render, images.depth_map(), key, Some(tilt), LivePage::Frame)
                .map(|(stale, _)| stale)
        }
    };
    drop(images);
    let entry = stale.unwrap_or(clean);
    let depth_y = center_y + entry.offset_y + entry.pixel_size[1];
    let depth = body_sort_depth(
        &match_state.match_presentation,
        entity,
        depth_y,
        z,
        geometry.lift_correction,
    );
    let voxel_adjust = super::foot_depth::unit_z_adjust(
        &match_state.sim_runtime,
        entity,
        true,
        Some(geometry.depth_xyz),
    ) as f32;
    let bounds = composite_draw_bounds([(entry, [center_x, center_y])]);
    let (composite_rect, split) = bounds.depth_rect(false);
    pieces.push(ObjectPieceInstance {
        target: ObjectTexture::UnitPosePage(entry.page),
        render_z: RenderZPolicy::ReadOnly,
        instance: SpriteInstance {
            position: [center_x + entry.offset_x, center_y + entry.offset_y],
            size: entry.pixel_size,
            uv_origin: entry.uv_origin,
            uv_size: entry.uv_size,
            source_palette: 0,
            depth,
            tint,
            palette_light,
            alpha: 1.0,
            draw_state: unit_body_draw_state(
                platform,
                renderer,
                &frontend.screen,
                match_state,
                persistence,
                entity,
                draw_state,
                bounds,
            ),
            z_adjust: voxel_adjust,
            z_gradient: pack_voxel_z_gradient(ZGradient::Vertical, split),
            zshape_origin: composite_rect,
        },
    });
}

fn atlas_pool_bytes(presentation: &MatchPresentationState, key: &UnitSpriteKey) -> u32 {
    presentation
        .unit_atlas
        .as_ref()
        .and_then(|atlas| atlas.pool_bytes(key))
        .unwrap_or(0)
}

fn turret_screen_offset(
    turret_offset: i32,
    body_facing: u8,
    slope_state: UnitRenderSlopeState,
) -> (f32, f32) {
    crate::render::vxl_raster::turret_pivot_screen_offset_for_slope_state(
        turret_offset,
        body_facing,
        stable_slope_for_key(slope_state),
        slope_blend_for_render_state(slope_state),
        crate::render::vxl_raster::VxlRenderParams::default().scale,
    )
}

fn turret_images_cached(
    entity: &crate::app::presentation::frame::ObjectRecord,
    slope_state: UnitRenderSlopeState,
) -> bool {
    matches!(slope_state, UnitRenderSlopeState::Stable(_))
        && !(entity.rocking.is_some()
            && crate::map::voxel_pose::voxel_tilt_applies(entity.pose.angles))
}

pub(super) fn native_turret_barrel_order<T>(turret_facing: u16, turret: T, barrel: T) -> [T; 2] {
    let facing_high = (turret_facing >> 8) as u8;
    if (NATIVE_TURRET_FIRST_START..NATIVE_TURRET_FIRST_END_EXCLUSIVE).contains(&facing_high) {
        [turret, barrel]
    } else {
        [barrel, turret]
    }
}

fn atlas_get_with_frame_fallback<'k>(
    atlas: &crate::render::unit_atlas::UnitAtlas,
    key: &'k UnitSpriteKey,
) -> Option<(Cow<'k, UnitSpriteKey>, UnitSpriteEntry)> {
    if let Some(entry) = atlas.get(key) {
        return Some((Cow::Borrowed(key), entry));
    }
    let found = |key: UnitSpriteKey| atlas.get(&key).map(|entry| (Cow::Owned(key), entry));
    let mut candidates = Vec::new();
    if key.frame > 0 {
        candidates.push(UnitSpriteKey {
            frame: 0,
            ..key.clone()
        });
    }
    if key.slope_type != 0 {
        candidates.push(UnitSpriteKey {
            slope_type: 0,
            ..key.clone()
        });
        if key.frame > 0 {
            candidates.push(UnitSpriteKey {
                slope_type: 0,
                frame: 0,
                ..key.clone()
            });
        }
    }
    if let Some(entry) = candidates.into_iter().find_map(found) {
        return Some(entry);
    }

    if key.barrel_pitch != 0 {
        let level = UnitSpriteKey {
            barrel_pitch: 0,
            ..key.clone()
        };
        return atlas_get_with_frame_fallback(atlas, &level)
            .map(|(key, entry)| (Cow::Owned(key.into_owned()), entry));
    }
    None
}

fn stable_slope_for_key(slope_state: UnitRenderSlopeState) -> u8 {
    match slope_state {
        UnitRenderSlopeState::Stable(slope) => slope,
        UnitRenderSlopeState::Transition { to_slope, .. } => to_slope,
    }
}

fn slope_blend_for_render_state(
    slope_state: UnitRenderSlopeState,
) -> Option<crate::map::voxel_pose::VxlSlopeBlend> {
    match slope_state {
        UnitRenderSlopeState::Stable(_) => None,
        UnitRenderSlopeState::Transition {
            from_slope,
            to_slope,
            phase_num,
            phase_den,
        } => Some(crate::map::voxel_pose::VxlSlopeBlend {
            from_slope,
            to_slope,
            phase_num,
            phase_den,
        }),
    }
}

fn voxel_part_entry(
    vxl_pose_frame_cache: &std::cell::RefCell<VxlPoseFrameCache>,
    frontend: &FrontendState,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    atlas: &crate::render::unit_atlas::UnitAtlas,
    drawer: VoxelDrawer,
    image: Option<crate::render::voxel_image_cache::VoxelImageKey>,
    key: &UnitSpriteKey,
    ground_pose: Option<crate::render::vxl_raster::GroundPose>,
) -> Option<(UnitSpriteEntry, UnitTextureSource)> {
    let mut images = match_state.match_presentation.voxel_images.borrow_mut();
    if let Some(pose) = ground_pose {
        let live =
            DepthTestedImages::of(vxl_pose_frame_cache, frontend, match_state, process_assets)?;
        let tilt = crate::render::unit_atlas::PoseTilt::Ground(pose);
        let clean = vxl_pose_frame_cache.borrow_mut().render(
            live.assets,
            crate::app::state::active_rules(frontend, match_state),
            key,
            tilt,
            images.part_style(drawer.use_buffer),
        )?;
        let render = images.render_part(drawer.use_buffer, clean.native_size());
        let entry = live
            .render_live(
                render,
                images.depth_map(),
                key,
                Some(tilt),
                crate::render::unit_pose_cache::LivePage::Frame,
            )
            .map_or(clean, |(stale, _)| stale);
        return Some((entry, UnitTextureSource::Pose(entry.page)));
    }
    cached_part_entry(
        &mut images,
        atlas,
        DepthTestedImages::of(vxl_pose_frame_cache, frontend, match_state, process_assets).as_ref(),
        drawer,
        image,
        key,
    )
}

fn prepare_unit_shadow(
    vxl_pose_frame_cache: &std::cell::RefCell<VxlPoseFrameCache>,
    presentation: &MatchPresentationState,
    atlas: &crate::render::unit_atlas::UnitAtlas,
    entity: &crate::app::presentation::frame::ObjectRecord,
    type_id: &str,
    body_facing: u8,
    no_shadow: bool,
    slope: UnitRenderSlopeState,
    band: EntityDrawBand,
    parts: impl IntoIterator<Item = (UnitSpriteEntry, UnitTextureSource, [f32; 2])>,
) -> bool {
    if !native_shadow_caller_eligible(entity, no_shadow, slope, band) {
        return false;
    }
    let key = shadow_lookup_key(
        UnitSpriteKey {
            type_id: type_id.into(),
            turret_index: 0,
            facing: canonical_unit_facing(body_facing),
            layer: VxlLayer::Shadow,
            frame: 0,
            slope_type: 0,
            barrel_pitch: 0,
        },
        true,
    );
    let flushes = presentation.voxel_images.borrow().flushes();
    let pose_cache = vxl_pose_frame_cache.borrow();

    atlas.prepare_native_shadow_with(&key, flushes, |body| {
        let parts: Vec<_> = parts
            .into_iter()
            .map(
                |(entry, source, offset)| crate::render::unit_atlas::UnitShadowPart {
                    entry,
                    point: [
                        128 + entry.offset_x as i32 + offset[0] as i32,
                        128 + entry.offset_y as i32 + offset[1] as i32,
                    ],
                    posed: !matches!(source, UnitTextureSource::Stable(_)),
                },
            )
            .collect();
        pose_cache.stamp_shadow_parts(atlas, &parts, body)
    })
}

fn native_shadow_caller_eligible(
    entity: &crate::app::presentation::frame::ObjectRecord,
    no_shadow: bool,
    slope: UnitRenderSlopeState,
    band: EntityDrawBand,
) -> bool {
    if !unit_shadow_admitted(entity, no_shadow, band)
        || !entity
            .locomotor
            .as_ref()
            .is_some_and(|l| l.active_kind() == crate::rules::locomotor_type::LocomotorKind::Drive)
        || !matches!(slope, UnitRenderSlopeState::Stable(0))
    {
        return false;
    }
    true
}

fn unit_shadow_admitted(
    entity: &crate::app::presentation::frame::ObjectRecord,
    no_shadow: bool,
    band: EntityDrawBand,
) -> bool {
    entity.category() == EntityCategory::Unit
        && !entity.sinking.is_active()
        && (band == EntityDrawBand::Ground || has_lifted_unit_shadow(entity))

        && entity
            .locomotor
            .as_ref()
            .and_then(crate::app::presentation::frame::LocomotorView::tunnel_has_shadow)
            .is_none_or(|has_shadow| has_shadow)
        && techno_shadow_admitted(entity, no_shadow)
}

fn has_lifted_unit_shadow(entity: &crate::app::presentation::frame::ObjectRecord) -> bool {
    use crate::rules::locomotor_type::LocomotorKind;
    entity.category() == EntityCategory::Unit
        && (entity.is_falling_down()
            || entity.locomotor.as_ref().is_some_and(|l| {
                matches!(
                    l.active_kind(),
                    LocomotorKind::Jumpjet | LocomotorKind::Hover
                )
            }))
}

fn techno_shadow_admitted(
    entity: &crate::app::presentation::frame::ObjectRecord,
    no_shadow: bool,
) -> bool {
    !no_shadow && entity.cloak.as_ref().is_none_or(|cloak| cloak.state() == 0)
}

fn shadow_lookup_key(mut key: UnitSpriteKey, native_shadow: bool) -> UnitSpriteKey {
    key.frame = if native_shadow {
        crate::render::unit_atlas::GROUNDED_SHADOW_FRAME_FLAG
    } else {
        crate::render::unit_atlas::LEGACY_SHADOW_FRAME
    };
    key
}

fn emit_unit_shadow_sprite(
    presentation: &MatchPresentationState,
    drawer: VoxelDrawer,
    posed: bool,
    native_shadow: bool,
    no_shadow: bool,
    voxel_adjust: f32,
    atlas: &crate::render::unit_atlas::UnitAtlas,
    entity: &crate::app::presentation::frame::ObjectRecord,
    type_id: &str,
    body_facing: u8,
    center_x: f32,
    center_y: f32,
    depth: f32,
    draw_state: DrawState,
    shadow_slope: u8,
    band: EntityDrawBand,
    pieces: &mut Vec<ObjectPieceInstance>,
) {

    if !unit_shadow_admitted(entity, no_shadow, band) || has_lifted_unit_shadow(entity) {
        return;
    }
    let key = UnitSpriteKey {
        type_id: type_id.into(),
        turret_index: 0,
        facing: canonical_unit_facing(body_facing),
        layer: VxlLayer::Shadow,
        frame: 0,
        slope_type: shadow_slope,
        barrel_pitch: 0,
    };
    let lookup_key = shadow_lookup_key(key.clone(), native_shadow);
    let Some((drawn, entry)) = [&lookup_key, &key]
        .into_iter()
        .find_map(|drawn| atlas.get(drawn).map(|entry| (drawn, entry)))
    else {
        return;
    };

    let image = if posed {
        crate::render::voxel_image_cache::VoxelImageKey {
            cache: crate::render::voxel_image_cache::VoxelCache::Shadow,
            sprite: UnitSpriteKey {
                facing: 0,
                slope_type: 0,
                ..key.clone()
            },
            extra: 1,
        }
    } else {
        crate::render::voxel_image_cache::VoxelImageKey::new(
            crate::render::voxel_image_cache::VoxelCache::Shadow,
            drawn.clone(),
        )
    };
    draw_voxel_shadow(presentation, atlas, drawer, Some(image), drawn);
    emit_shadow_stencil(
        entry,
        UnitTextureSource::Stable(entry.page),
        [center_x, center_y],
        depth,
        voxel_adjust,
        draw_state,
        pieces,
    );
}

fn draw_voxel_shadow(
    presentation: &MatchPresentationState,
    atlas: &crate::render::unit_atlas::UnitAtlas,
    drawer: VoxelDrawer,
    image: Option<crate::render::voxel_image_cache::VoxelImageKey>,
    drawn: &UnitSpriteKey,
) {
    let image = image.filter(|_| !drawer.disable_shadow_cache);
    let mut images = presentation.voxel_images.borrow_mut();
    if image.as_ref().is_some_and(|image| images.shadow_hit(image)) {
        return;
    }
    let bytes = image
        .as_ref()
        .and_then(|_| atlas.shadow_pool_bytes(drawn))
        .unwrap_or(0);
    let size = atlas.get(drawn).map_or([0; 2], |entry| entry.native_size());
    images.render_shadow(image, drawer.use_buffer, bytes, size);
}

fn emit_shadow_stencil(
    entry: UnitSpriteEntry,
    source: UnitTextureSource,
    anchor: [f32; 2],
    depth: f32,
    voxel_adjust: f32,
    draw_state: DrawState,
    pieces: &mut Vec<ObjectPieceInstance>,
) {
    let mut shadow_state: DrawState = draw_state;
    shadow_state.fx_flags |= FX_SHADOW;
    let sprite = SpriteInstance {
        position: [anchor[0] + entry.offset_x, anchor[1] + entry.offset_y],
        size: entry.pixel_size,
        uv_origin: entry.uv_origin,
        uv_size: entry.uv_size,
        depth,
        tint: lighting::DEFAULT_TINT,
        alpha: 1.0,
        draw_state: shadow_state,

        z_adjust: voxel_adjust,
        z_gradient: VOXEL_Z_GRADIENT,
        ..Default::default()
    };
    push_unit_sprite(source, sprite, pieces);
}

fn lifted_unit_shadow_pose(
    entity: &ObjectRecord,
    terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
    geometry: &VehicleGeometry,
    binary_frame: u32,
) -> Option<crate::render::unit_shadow::UnitShadowPose> {
    let primary_facing = geometry.sample.map_or_else(
        || entity.body_facing_current(binary_frame),
        |_| geometry.pose.body,
    );
    let mut shadow = crate::render::unit_shadow::pose(
        crate::render::unit_shadow::UnitShadowContext {
            xyz: geometry.xyz,
            on_bridge: entity.on_bridge(),
            marked: entity.lifecycle.cell_marked(),
            primary_facing,
        },
        |coord| super::foot_depth::depth_cell(terrain, None, None, coord),
    )?;
    geometry.align_shadow(&mut shadow.anchor);
    shadow.anchor[1] -= f32::from(entity.ion_blast_lift_pixels());
    Some(shadow)
}

fn emit_lifted_unit_shadow(
    vxl_pose_frame_cache: &std::cell::RefCell<VxlPoseFrameCache>,
    frontend: &FrontendState,
    match_state: &MatchState,
    atlas: &crate::render::unit_atlas::UnitAtlas,
    drawer: VoxelDrawer,
    entity: &crate::app::presentation::frame::ObjectRecord,
    type_id: &str,
    body_anchor: [f32; 2],
    geometry: &VehicleGeometry,
    no_shadow: bool,
    draw_state: DrawState,
    band: EntityDrawBand,
    pieces: &mut Vec<ObjectPieceInstance>,
) {
    use crate::render::unit_shadow::UnitShadowMask;
    if !has_lifted_unit_shadow(entity)
        || !unit_shadow_admitted(entity, no_shadow, band)
        || pieces.is_empty()
    {
        return;
    }
    let Some(runtime) = match_state.sim_runtime.presentation() else {
        return;
    };
    let view = runtime.view();
    let Some(terrain) = view.resolved_terrain() else {
        return;
    };
    let Some(pose) =
        lifted_unit_shadow_pose(entity, terrain, geometry, view.session().binary_frame())
    else {
        return;
    };
    let key = pose.key(type_id);

    let keyed_by_mask = crate::app::state::active_rules(frontend, match_state)
        .and_then(|rules| view.interner().object_type(entity.type_ref(), rules))
        .is_some_and(|object| {
            object.balloon_hover
                || matches!(
                    object.speed_type,
                    crate::rules::locomotor_type::SpeedType::Track
                        | crate::rules::locomotor_type::SpeedType::Wheel
                )
        });
    let image = match (keyed_by_mask, pose.mask) {
        (true, UnitShadowMask::Fresh) => None,
        (true, _) => Some(key.clone()),
        (false, _) => Some(UnitSpriteKey {
            frame: 0,
            ..key.clone()
        }),
    };
    draw_voxel_shadow(
        &match_state.match_presentation,
        atlas,
        drawer,
        image.map(|sprite| {
            crate::render::voxel_image_cache::VoxelImageKey::new(
                crate::render::voxel_image_cache::VoxelCache::Shadow,
                sprite,
            )
        }),
        &key,
    );
    let Some(entry) = atlas.get(&key).filter(|e| e.native_draw_bounds.is_some()) else {
        return;
    };
    let (entry, source) = if pose.mask == UnitShadowMask::None {
        (entry, UnitTextureSource::Stable(entry.page))
    } else {
        let parts: Vec<_> = pieces
            .iter()
            .filter_map(|piece| {
                let (page, posed) = match piece.target {
                    ObjectTexture::UnitAtlasPage(page) => (page, false),
                    ObjectTexture::UnitPosePage(page) => (page, true),
                    _ => return None,
                };
                let sprite = &piece.instance;
                Some(crate::render::unit_atlas::UnitShadowPart {
                    entry: UnitSpriteEntry {
                        uv_origin: sprite.uv_origin,
                        uv_size: sprite.uv_size,
                        pixel_size: sprite.size,
                        offset_x: 0.,
                        offset_y: 0.,
                        native_draw_bounds: None,
                        page,
                    },
                    point: [
                        128 + (sprite.position[0] - body_anchor[0]) as i32,
                        128 + (sprite.position[1] - body_anchor[1]) as i32,
                    ],
                    posed,
                })
            })
            .collect();
        let flushes = match_state
            .match_presentation
            .voxel_images
            .borrow()
            .flushes();
        let mut cache = vxl_pose_frame_cache.borrow_mut();
        if pose.mask == UnitShadowMask::Retained {
            if !atlas.prepare_native_shadow_with(&key, flushes, |body| {
                cache.stamp_shadow_parts(atlas, &parts, body)
            }) {
                return;
            }
            (entry, UnitTextureSource::Stable(entry.page))
        } else {
            let Some(entry) = cache.render_unit_shadow(atlas, &key, pose.mask_offset, &parts)
            else {
                return;
            };
            (entry, UnitTextureSource::Pose(entry.page))
        }
    };
    let depth = body_sort_depth(
        &match_state.match_presentation,
        entity,
        pose.anchor[1] + entry.offset_y + entry.pixel_size[1],
        entity.position.z(),
        geometry.lift_correction,
    );
    let z_adjust = super::foot_depth::unit_z_adjust(
        &match_state.sim_runtime,
        entity,
        true,
        Some(geometry.depth_xyz),
    );
    emit_shadow_stencil(
        entry,
        source,
        pose.anchor,
        depth,
        z_adjust as f32,
        draw_state,
        pieces,
    );
}

#[allow(clippy::too_many_arguments)]
fn model_shadow_draw(
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    entity: &crate::app::presentation::frame::ObjectRecord,
    types: [&str; 2],
    no_shadow: bool,
    band: EntityDrawBand,
    aircraft_shadow: Option<&crate::render::aircraft_shadow::AircraftShadowPose>,
    geometry: &VehicleGeometry,
    body_facing: u8,
    shadow_slope: u8,
    body_anchor: [f32; 2],
) -> Option<super::model_units::ModelShadowDraw> {
    use super::model_units::{ModelShadowDraw, ShadowDepth};
    let rules = rules?;
    let considered_aircraft = types
        .into_iter()
        .find_map(|type_id| crate::render::unit_atlas::voxel_shadow_viewer(rules, type_id))?;
    if entity.category() == EntityCategory::Aircraft {
        let pose = aircraft_shadow?;
        return Some(ModelShadowDraw {
            anchor: pose.anchor,
            facing: pose.facing,
            slope: pose.slope,
            considered_aircraft,
            depth: ShadowDepth::Ground,
            z_adjust: super::foot_depth::unit_z_adjust(
                &match_state.sim_runtime,
                entity,
                false,
                Some([geometry.xyz[0], geometry.xyz[1], pose.world_z]),
            ) as f32,
        });
    }
    if !unit_shadow_admitted(entity, no_shadow, band) {
        return None;
    }
    let z_adjust = super::foot_depth::unit_z_adjust(
        &match_state.sim_runtime,
        entity,
        true,
        Some(geometry.depth_xyz),
    ) as f32;
    if has_lifted_unit_shadow(entity) {
        let runtime = match_state.sim_runtime.presentation()?;
        let view = runtime.view();
        let pose = lifted_unit_shadow_pose(
            entity,
            view.resolved_terrain()?,
            geometry,
            view.session().binary_frame(),
        )?;
        return Some(ModelShadowDraw {
            anchor: pose.anchor,
            facing: pose.facing,
            slope: pose.slope,
            considered_aircraft,
            depth: ShadowDepth::Own {
                lift_correction: geometry.lift_correction,
            },
            z_adjust,
        });
    }
    Some(ModelShadowDraw {
        anchor: body_anchor,
        facing: canonical_unit_facing(body_facing),
        slope: shadow_slope,
        considered_aircraft,
        depth: ShadowDepth::Body,
        z_adjust,
    })
}

fn aircraft_draw_shadow(
    entity: &ObjectRecord,
    object: Option<&crate::rules::object_type::ObjectType>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    geometry: &VehicleGeometry,
) -> Option<crate::render::aircraft_shadow::AircraftShadowPose> {
    if entity.category() != EntityCategory::Aircraft || entity.sinking.is_active() {
        return None;
    }
    let object = object?;
    if !techno_shadow_admitted(entity, object.no_shadow) {
        return None;
    }
    let terrain = terrain?;
    let mut shadow = crate::render::aircraft_shadow::pose(
        crate::render::aircraft_shadow::AircraftShadowContext {
            xyz: geometry.xyz,
            on_bridge: entity.on_bridge(),
            locomotor: entity.locomotor.as_ref()?.active_kind(),
            is_dropship: object.is_dropship(),
            primary_facing: geometry.pose.body,
            secondary_facing: geometry.pose.turret,
        },
        |coord| super::foot_depth::depth_cell(terrain, None, None, coord),
    )?;
    geometry.align_shadow(&mut shadow.anchor);
    Some(shadow)
}

fn emit_aircraft_shadow_sprite(
    match_state: &MatchState,
    atlas: &crate::render::unit_atlas::UnitAtlas,
    drawer: VoxelDrawer,
    entity: &crate::app::presentation::frame::ObjectRecord,
    type_id: &str,
    frame: u32,
    pose: crate::render::aircraft_shadow::AircraftShadowPose,
    xyz: [i32; 3],
    draw_state: DrawState,
    pieces: &mut Vec<ObjectPieceInstance>,
) {
    let key = UnitSpriteKey {
        type_id: type_id.into(),
        turret_index: 0,
        facing: pose.facing,
        layer: VxlLayer::Shadow,
        frame,
        slope_type: pose.slope,
        barrel_pitch: 0,
    };

    draw_voxel_shadow(
        &match_state.match_presentation,
        atlas,
        drawer,
        Some(crate::render::voxel_image_cache::VoxelImageKey::new(
            crate::render::voxel_image_cache::VoxelCache::Shadow,
            key.clone(),
        )),
        &key,
    );
    let Some(entry) = atlas
        .get(&key)
        .filter(|entry| entry.native_draw_bounds.is_some())
    else {
        return;
    };
    let depth = compute_sprite_depth(
        &match_state.match_presentation,
        pose.anchor[1] + entry.offset_y + entry.pixel_size[1],
        0,
    );
    let z_adjust = super::foot_depth::unit_z_adjust(
        &match_state.sim_runtime,
        entity,
        false,
        Some([xyz[0], xyz[1], pose.world_z]),
    );
    emit_shadow_stencil(
        entry,
        UnitTextureSource::Stable(entry.page),
        pose.anchor,
        depth,
        z_adjust as f32,
        draw_state,
        pieces,
    );
}

fn push_unit_sprite(
    texture_source: UnitTextureSource,
    sprite: SpriteInstance,
    pieces: &mut Vec<ObjectPieceInstance>,
) {
    pieces.push(ObjectPieceInstance {
        target: texture_source.target(),
        render_z: RenderZPolicy::ReadOnly,
        instance: sprite,
    });
}

fn unit_draw_anchor(
    entity: &crate::app::presentation::frame::ObjectRecord,
    [x, y]: [f32; 2],
    admission: super::helpers::TacticalAdmission,
    render_view: [f32; 4],
    shadow_anchor: Option<[f32; 2]>,
) -> Option<[f32; 2]> {

    let admitted = if entity.category() == EntityCategory::Unit {
        projection_admitted([x, y], admission)
    } else {
        let [cam_x, cam_y, width, height] = render_view;
        let culled_in = |[x, y]: [f32; 2]| {
            in_view(
                x,
                y,
                TILE_WIDTH,
                TILE_HEIGHT,
                cam_x,
                cam_y,
                width,
                height,
                120.0,
            )
        };
        culled_in([x, y]) || shadow_anchor.is_some_and(culled_in)
    };
    admitted.then_some([x, y - f32::from(entity.ion_blast_lift_pixels())])
}

#[derive(Clone, Copy)]
pub(super) struct CompositeDrawBounds {
    pub(super) padded: [f32; 2],
    pub(super) native: Option<[i32; 4]>,
}

impl CompositeDrawBounds {
    fn unit_waterline(
        self,
        cache: &mut crate::render::sinking::SinkingWaterlines,
        id: u64,
        sinking: bool,
    ) -> Option<i16> {
        if let Some([_, y, _, height]) = self.native {
            cache.unit_draw(id, sinking, y.wrapping_add(height))
        } else {

            cache.retained_clip(id)
        }
    }

    fn depth_rect(self, wants_split: bool) -> ([f32; 2], bool) {
        match self.native {
            Some([_, y, _, height]) => ([y as f32, height as f32], wants_split),
            None => (self.padded, false),
        }
    }
}

fn composite_draw_bounds(
    parts: impl IntoIterator<Item = (UnitSpriteEntry, [f32; 2])>,
) -> CompositeDrawBounds {
    let mut top = f32::INFINITY;
    let mut bottom = f32::NEG_INFINITY;
    let mut native = None;
    let mut all_native = true;
    for (entry, anchor) in parts {
        top = top.min(anchor[1] + entry.offset_y);
        bottom = bottom.max(anchor[1] + entry.offset_y + entry.pixel_size[1]);
        if let Some(mut bounds) = entry.native_draw_bounds {

            bounds[0] += anchor[0] as i32;
            bounds[1] += anchor[1] as i32;
            crate::util::rect::union_native_draw_bounds(&mut native, bounds);
        } else {
            all_native = false;
        }
    }
    CompositeDrawBounds {
        padded: if bottom > top {
            [top, bottom - top]
        } else {
            [0.0, 0.0]
        },
        native: all_native.then_some(native).flatten(),
    }
}

pub(super) fn unit_body_draw_state(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    persistence: &PersistenceState,
    entity: &crate::app::presentation::frame::ObjectRecord,
    draw_state: DrawState,
    bounds: CompositeDrawBounds,
) -> DrawState {
    let mut draw_state = composite_draw_state(
        platform,
        renderer,
        screen,
        match_state,
        persistence,
        draw_state,
    );

    if entity.category() == EntityCategory::Unit {
        let mut cache = match_state
            .match_presentation
            .sinking_waterlines
            .borrow_mut();
        let clip =
            bounds.unit_waterline(&mut cache, entity.stable_id(), entity.sinking.is_active());
        crate::render::sinking::apply_waterline_clip(&mut draw_state, clip);
    }
    draw_state
}

fn composite_draw_state(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    persistence: &PersistenceState,
    mut draw_state: DrawState,
) -> DrawState {

    draw_state.fx_params[3] = crate::app::input::camera::tactical_view_height(
        platform,
        renderer,
        screen,
        match_state,
        persistence,
    );
    draw_state
}

fn emit_turret_unit_sprites(
    no_shadow: bool,
    geometry: &VehicleGeometry,
    atlas: &crate::render::unit_atlas::UnitAtlas,
    drawer: VoxelDrawer,
    art_offset: i32,
    entity: &crate::app::presentation::frame::ObjectRecord,
    type_id: &str,
    body_facing: u8,
    turret_facing: u16,
    turret_index: i32,
    barrel_elevation: u16,
    _hc: HouseColorIndex,
    center_x: f32,
    center_y: f32,
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
    z: u8,
    tint: [f32; 3],
    palette_light: crate::render::palette_light::PaletteLight,
    alpha: f32,
    draw_state: DrawState,
    anim_frame: u32,
    turret_frame: u32,
    dock_depth_y_offset: f32,
    slope_state: UnitRenderSlopeState,
    shadow_slope: u8,
    band: EntityDrawBand,
    mut ground_pose: Option<crate::render::vxl_raster::GroundPose>,
    pieces: &mut Vec<ObjectPieceInstance>,
) {
    let slope_type = stable_slope_for_key(slope_state);
    let voxel_adjust = super::foot_depth::unit_z_adjust(
        &match_state.sim_runtime,
        entity,
        true,
        Some(geometry.depth_xyz),
    ) as f32;
    let body_key = UnitSpriteKey {
        type_id: type_id.into(),
        turret_index: 0,
        facing: canonical_unit_facing(body_facing),
        layer: VxlLayer::Body,
        frame: anim_frame,
        slope_type,
        barrel_pitch: 0,
    };
    let turret_key = UnitSpriteKey {
        type_id: type_id.into(),
        turret_index,
        facing: canonical_turret_facing(turret_facing),
        layer: VxlLayer::Turret,
        frame: turret_frame,
        slope_type,
        barrel_pitch: 0,
    };
    let mut barrel_key = UnitSpriteKey {
        type_id: type_id.into(),
        turret_index,
        facing: canonical_turret_facing(turret_facing),
        layer: VxlLayer::Barrel,
        frame: anim_frame,
        slope_type,
        barrel_pitch: 0,
    };

    if let Some(pose) = ground_pose.as_mut() {
        pose.turret_offset = art_offset;
    }
    let (tur_ox, tur_oy) = if ground_pose.is_some() {
        (0., 0.)
    } else {
        turret_screen_offset(art_offset, body_facing, slope_state)
    };

    use crate::render::voxel_image_cache::{VoxelCache, VoxelImageKey};
    let gun_images_cached = ground_pose.is_none() && turret_images_cached(entity, slope_state);
    let gun_image = |cache| {
        gun_images_cached.then(|| VoxelImageKey {
            cache,
            sprite: turret_key.clone(),
            extra: if art_offset != 0 {
                u32::from(canonical_unit_facing(body_facing))
            } else {
                0
            },
        })
    };
    let turret_image = gun_image(VoxelCache::Turret);
    let barrel_image = gun_image(VoxelCache::Barrel);

    let drawn_pitch = crate::render::vxl_raster::voxel_facing_step_u16(barrel_elevation) as i8 - 8;
    barrel_key.barrel_pitch = barrel_image
        .as_ref()
        .filter(|_| !drawer.disable_voxel_cache)
        .and_then(|image| {
            match_state
                .match_presentation
                .voxel_images
                .borrow()
                .hit(image)
        })
        .map_or(drawn_pitch, |stored| stored.barrel_pitch);
    let (barrel_ox, barrel_oy) = if ground_pose.is_some() {
        (0., 0.)
    } else {
        let (x, y) = crate::render::vxl_raster::barrel_pivot_screen_offset(
            art_offset,
            body_facing,
            barrel_key.facing,
            slope_type,
            slope_blend_for_render_state(slope_state),
            barrel_key.barrel_pitch,
        );
        (tur_ox + x, tur_oy + y)
    };

    let body_image = ground_pose
        .is_none()
        .then(|| VoxelImageKey::new(VoxelCache::Body, body_key.clone()));
    let body_entry_opt = voxel_part_entry(
        &renderer.vxl_pose_frame_cache,
        frontend,
        match_state,
        process_assets,
        atlas,
        drawer,
        body_image,
        &body_key,
        ground_pose,
    );
    let entity_depth_y: f32 = match body_entry_opt {
        Some((e, _)) => center_y + e.offset_y + e.pixel_size[1] + dock_depth_y_offset,
        None => center_y + dock_depth_y_offset,
    };
    let entity_depth: f32 = body_sort_depth(
        &match_state.match_presentation,
        entity,
        entity_depth_y,
        z,
        geometry.lift_correction,
    );

    let turret_layers = native_turret_barrel_order(
        turret_facing,
        (&turret_key, turret_image, [tur_ox, tur_oy]),
        (&barrel_key, barrel_image, [barrel_ox, barrel_oy]),
    )
    .map(|(key, image, offset)| {
        voxel_part_entry(
            &renderer.vxl_pose_frame_cache,
            frontend,
            match_state,
            process_assets,
            atlas,
            drawer,
            image,
            key,
            ground_pose,
        )
        .map(|(entry, source)| (entry, source, offset))
    });
    let turret_layers = || turret_layers.iter().flatten().copied();
    let native_shadow = body_entry_opt
        .is_some_and(|(_, source)| !matches!(source, UnitTextureSource::Pose(_)))
        && turret_layers().all(|(_, source, _)| !matches!(source, UnitTextureSource::Pose(_)))
        && prepare_unit_shadow(
            &renderer.vxl_pose_frame_cache,
            &match_state.match_presentation,
            atlas,
            entity,
            type_id,
            body_facing,
            no_shadow,
            slope_state,
            band,
            body_entry_opt
                .into_iter()
                .map(|(entry, source)| (entry, source, [0.0, 0.0]))
                .chain(turret_layers()),
        );
    if !native_shadow {
        emit_unit_shadow_sprite(
            &match_state.match_presentation,
            drawer,
            ground_pose.is_some(),
            native_shadow,
            no_shadow,
            voxel_adjust,
            atlas,
            entity,
            type_id,
            body_facing,
            center_x,
            center_y,
            entity_depth,
            draw_state,
            shadow_slope,
            band,
            pieces,
        );
    }
    let bounds = composite_draw_bounds(
        body_entry_opt
            .into_iter()
            .map(|(entry, _)| (entry, [center_x, center_y]))
            .chain(
                turret_layers().map(|(entry, _, [ox, oy])| (entry, [center_x + ox, center_y + oy])),
            ),
    );
    let (composite_rect, split) = bounds.depth_rect(super::foot_depth::unit_bridge_split(
        &match_state.sim_runtime,
        entity,
        true,
        geometry.depth_xyz,
    ));
    let body_draw_state = unit_body_draw_state(
        platform,
        renderer,
        &frontend.screen,
        match_state,
        persistence,
        entity,
        draw_state,
        bounds,
    );
    if let Some((entry, texture_source)) = body_entry_opt {
        let sprite = SpriteInstance {
            position: [center_x + entry.offset_x, center_y + entry.offset_y],
            size: entry.pixel_size,
            uv_origin: entry.uv_origin,
            uv_size: entry.uv_size,
            source_palette: 0,
            depth: entity_depth,
            tint,
            palette_light,
            alpha,
            draw_state: body_draw_state,
            z_adjust: voxel_adjust,
            z_gradient: pack_voxel_z_gradient(ZGradient::Vertical, split),
            zshape_origin: composite_rect,
        };
        push_unit_sprite(texture_source, sprite, pieces);
    }

    for (entry, texture_source, [ox, oy]) in turret_layers() {
        let sprite = SpriteInstance {
            position: [
                center_x + entry.offset_x + ox,
                center_y + entry.offset_y + oy,
            ],
            size: entry.pixel_size,
            uv_origin: entry.uv_origin,
            uv_size: entry.uv_size,
            source_palette: 0,
            depth: entity_depth,
            tint,
            palette_light,
            alpha,
            draw_state: body_draw_state,
            z_adjust: voxel_adjust,
            z_gradient: pack_voxel_z_gradient(ZGradient::Vertical, split),
            zshape_origin: composite_rect,
        };
        push_unit_sprite(texture_source, sprite, pieces);
    }
    if native_shadow {
        emit_unit_shadow_sprite(
            &match_state.match_presentation,
            drawer,
            ground_pose.is_some(),
            native_shadow,
            no_shadow,
            voxel_adjust,
            atlas,
            entity,
            type_id,
            body_facing,
            center_x,
            center_y,
            entity_depth,
            draw_state,
            shadow_slope,
            band,
            pieces,
        );
    }
}

const STOCK_GATHER_FRAMES_PER_DIR: i32 = 15;

struct HarvestOverlay<'a> {

    type_id: &'a str,
    palette_context: ShpPaletteContext,
    frame: u16,
}

fn harvest_overlay<'a>(
    rules: Option<&'a crate::rules::ruleset::RuleSet>,
    sim: &crate::sim::world::Simulation,
    entity: &crate::app::presentation::frame::ObjectRecord,
) -> Option<HarvestOverlay<'a>> {
    let rules = rules?;
    let object = sim.interner().object_type(entity.type_ref(), rules)?;
    if !object.harvester
        || !entity
            .miner
            .is_some_and(|miner| miner.is_harvesting_at_rest())
        || entity.temporal.is_warped()
        || entity.is_warped_out()
        || entity.is_warping_in()
        || (rules.ares() && entity.is_under_emp())
    {
        return None;
    }
    let frame = sim.session().binary_frame();
    let facing = entity.body_facing_current(frame);
    let counter = entity.body_frame_counter.get();
    #[cfg(feature = "phobos")]
    match gather_animation(rules, object, sim, entity) {
        Ok(Some((anim, frames_per_dir))) => {
            let (type_id, palette_context) = anim
                .map_or((HARVEST_OVERLAY_IMAGE, ShpPaletteContext::Legacy), |anim| {
                    (anim, ShpPaletteContext::Harvest)
                });
            return Some(HarvestOverlay {
                type_id,
                palette_context,
                frame: oregath_frame(counter, frame, facing, frames_per_dir)?,
            });
        }
        Ok(None) => {}
        Err(error) => {
            log::warn!("Cannot draw ore gathering: {error}");
            return None;
        }
    }
    Some(HarvestOverlay {
        type_id: HARVEST_OVERLAY_IMAGE,
        palette_context: ShpPaletteContext::Legacy,
        frame: oregath_frame(counter, frame, facing, STOCK_GATHER_FRAMES_PER_DIR)?,
    })
}

#[cfg(feature = "phobos")]
fn gather_animation<'a>(
    rules: &'a crate::rules::ruleset::RuleSet,
    object: &'a crate::rules::object_type::ObjectType,
    sim: &crate::sim::world::Simulation,
    entity: &crate::app::presentation::frame::ObjectRecord,
) -> Result<Option<(Option<&'a str>, i32)>, crate::rules::overlay_types::TiberiumImageError> {
    let gathering = object.ore_gathering();
    let Some(grid) = sim.overlay_grid() else {
        return Ok(None);
    };
    let Some(resource) = crate::sim::tiberium::tiberium_cell_view(
        grid,
        rules.overlay_registry(),
        &rules.tiberium_types,
        (entity.position.rx(), entity.position.ry()),
    )?
    else {
        return Ok(None);
    };
    Ok((|| {
        let slot = if gathering.tiberiums.is_empty() {
            0
        } else {
            gathering
                .tiberiums
                .iter()
                .position(|index| *index == i32::from(resource.tiberium_type.0))?
        };
        let anim = gathering.anims.get(slot).map(String::as_str);

        let frames = gathering
            .frames_per_dir
            .get(slot)
            .filter(|frames| **frames > 0)
            .copied()
            .unwrap_or(STOCK_GATHER_FRAMES_PER_DIR);
        Some((anim, frames))
    })())
}

fn oregath_frame(
    body_frame_counter: u32,
    frame: u32,
    body_facing: u16,
    frames_per_dir: i32,
) -> Option<u16> {
    let within = (body_frame_counter as i32).wrapping_add(frame as i32) % frames_per_dir;
    let row = 7 - i32::from(crate::util::direction_tables::dir_from_facing16(
        body_facing,
    ));
    u16::try_from(row * frames_per_dir + within).ok()
}

fn harvest_arm_screen_position(
    entity: &crate::app::presentation::frame::ObjectRecord,
    frame: u32,
) -> (f32, f32) {
    let current = entity.body_facing_current(frame);

    let eighth = u16::from(crate::util::direction_tables::dir_from_facing16(current)) << 13;
    crate::render::locomotor_visual::facing_step_screen_position(entity, eighth, 30)
}

fn emit_harvest_overlay(
    match_state: &MatchState,
    entity: &crate::app::presentation::frame::ObjectRecord,
    overlay: &HarvestOverlay<'_>,
    arm: (f32, f32),
    z: u8,
    tint: [f32; 3],
    brightness: i32,
    draw_state: DrawState,
) -> Option<(usize, SpriteInstance)> {
    let sprite_atlas = match_state.match_presentation.sprite_atlas.as_ref()?;
    let key = ShpSpriteKey {
        palette_context: overlay.palette_context,
        type_id: overlay.type_id.into(),
        facing: 0,
        frame: overlay.frame,
        house_color: HouseColorIndex::default(),
    };
    let entry = sprite_atlas.get(&key)?;
    let page = entry.page as usize;
    let (draw_x, draw_y) = arm;
    let depth_y: f32 = draw_y + entry.offset_y + entry.pixel_size[1];
    let depth: f32 = compute_sprite_depth(&match_state.match_presentation, depth_y, z);
    Some((
        page,
        SpriteInstance {
            position: [draw_x + entry.offset_x, draw_y + entry.offset_y],
            size: entry.pixel_size,
            uv_origin: entry.uv_origin,
            uv_size: entry.uv_size,
            source_palette: entry.source_palette,
            depth,
            tint,

            palette_light: crate::render::palette_light::PaletteLight::plain(53, brightness),
            alpha: 1.0,
            draw_state,
            ..harvest_overlay_depth(super::foot_depth::unit_z_adjust(
                &match_state.sim_runtime,
                entity,
                false,
                None,
            ))
        },
    ))
}

fn harvest_overlay_depth(unit_z_adjust: i32) -> SpriteInstance {
    SpriteInstance {
        z_adjust: unit_z_adjust.wrapping_add(SHP_DRAW_Z_ADJUST_PX) as f32,
        z_gradient: pack_z_gradient(ZGradient::Flat, false),
        ..Default::default()
    }
}

const VOXEL_Z_GRADIENT: u32 = pack_z_gradient(ZGradient::Vertical, false);

pub(super) fn house_color_to_remap_row(hc: HouseColorIndex) -> u32 {
    if hc == house_colors::NO_REMAP {
        0
    } else {
        (hc.0 as u32) + 1
    }
}

#[cfg(all(test, tests_app_presentation_instances))]
mod tests {
    use super::*;
    use crate::app::presentation::frame::ObjectRecord;
    use crate::render::unit_atlas::PoseTilt;
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::intern::InternedId;
    use crate::sim::movement::locomotor::LocomotorState;
    use crate::sim::snapshot::GameSnapshot;
    use crate::sim::spawn_manager::{SpawnManagerState, SpawnSlot, SpawnSlotState};
    use crate::sim::timer::CdTimer;
    use crate::sim::world::Simulation;

    #[test]
    fn oregath_steps_one_z_per_row_from_its_top() {
        let depth = harvest_overlay_depth(-15);
        assert_eq!(depth.z_adjust, -17.0);
        let gradient = ZGradient::from_index(depth.z_gradient);
        for row in [0, 1, 2, 23] {
            assert_eq!(
                crate::render::native_z::sprite_row_z(gradient, 100, 24, -17, row),
                crate::render::native_z::DEFAULT_Z - 100 - 17 - row,
            );
        }
    }

    #[test]
    fn oregath_frame_rounds_the_facing_row_and_adds_the_global_frame() {
        assert_eq!(oregath_frame(0, 0, 0x0000, 15), Some(105));
        assert_eq!(oregath_frame(0, 0, 0x0FFF, 15), Some(105));
        assert_eq!(oregath_frame(0, 0, 0x1000, 15), Some(90));
        assert_eq!(oregath_frame(0, 0, 0x2FFF, 15), Some(90));
        assert_eq!(oregath_frame(0, 0, 0x3000, 15), Some(75));
        assert_eq!(oregath_frame(0, 0, 0xEFFF, 15), Some(0));
        assert_eq!(oregath_frame(0, 0, 0xF000, 15), Some(105));

        assert_eq!(oregath_frame(7, 20, 0x2000, 15), Some(102));

        assert_eq!(oregath_frame(u32::MAX - 20, 0, 0xE000, 15), None);
    }

    #[test]
    fn oregath_frame_uses_the_custom_frames_per_facing_row() {
        assert_eq!(oregath_frame(0, 0, 0x0000, 10), Some(70));
        assert_eq!(oregath_frame(3, 24, 0x0000, 10), Some(77));

        assert_eq!(oregath_frame(0, 0, 0x0000, 15), Some(105));
    }

    #[test]
    fn retail_curtain_colour_adds_nothing() {
        let Some(ini) = crate::rules::retail_ini_fixture::retail_ini("rulesmd.ini") else {
            return;
        };
        let index = ini
            .section("AudioVisual")
            .unwrap()
            .read_int("IronCurtainColor", i32::MIN);
        assert_eq!(index, 0);
        let colors = crate::rules::color_add::ColorAddTable::from_ini(&ini);
        assert_eq!(colors.entries()[0].name.as_deref(), Some("None"));
        assert_eq!(colors.entries()[0].rgb, [0, 0, 0]);
    }

    #[test]
    fn vehicle_shadow_active_locomotor_selects_native_or_legacy_companion() {
        let mut entity = GameEntity::test_default(1, "GENERATED", "Americans", 0, 0);
        entity.set_category_for_test(EntityCategory::Unit);
        let key = UnitSpriteKey {
            type_id: "GENERATED".into(),
            turret_index: 0,
            facing: 0,
            layer: VxlLayer::Shadow,
            frame: 0,
            slope_type: 0,
            barrel_pitch: 0,
        };
        for (kind, slope, expected_frame) in [
            (
                LocomotorKind::Drive,
                0,
                crate::render::unit_atlas::GROUNDED_SHADOW_FRAME_FLAG,
            ),
            (
                LocomotorKind::Teleport,
                0,
                crate::render::unit_atlas::LEGACY_SHADOW_FRAME,
            ),
            (
                LocomotorKind::Hover,
                0,
                crate::render::unit_atlas::LEGACY_SHADOW_FRAME,
            ),
            (
                LocomotorKind::Drive,
                1,
                crate::render::unit_atlas::LEGACY_SHADOW_FRAME,
            ),
        ] {
            entity.locomotor = Some(LocomotorState::for_test_kind(kind));
            let eligible = native_shadow_caller_eligible(
                &ObjectRecord::of_test(&entity),
                false,
                UnitRenderSlopeState::Stable(slope),
                EntityDrawBand::Ground,
            );
            assert_eq!(
                shadow_lookup_key(key.clone(), eligible).frame,
                expected_frame
            );
        }
        entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
        let mut cloak = crate::sim::cloak_disguise::CloakRuntime::new(0);
        cloak.set_state_for_test(1);
        entity.set_cloak_for_test(Some(Box::new(cloak)));
        assert!(!native_shadow_caller_eligible(
            &ObjectRecord::of_test(&entity),
            false,
            UnitRenderSlopeState::Stable(0),
            EntityDrawBand::Ground
        ));
    }

    #[test]
    fn a_crashing_body_takes_its_pose_before_the_turret_split() {
        let mut entity = GameEntity::test_default(1, "ORCA", "Americans", 0, 0);
        entity.set_category_for_test(EntityCategory::Aircraft);
        entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Fly));
        entity.ensure_fly_secondary_facing();
        assert_eq!(
            body_draw(
                &ObjectRecord::of_test(&entity),
                EntityDrawBand::Top,
                false,
                false
            ),
            BodyDraw::Composite
        );
        entity.crash.set_crashing_for_test(true);
        entity.rocking = Some({
            let mut value = crate::sim::rocking::RockingState::default();
            value.set_angle_sideways(crate::util::fixed_math::SimFixed::from_num(0.5));
            value.set_angle_forwards_for_test(crate::util::fixed_math::SimFixed::from_num(-0.25));
            value
        });
        for turret_parts in [false, true] {
            assert_eq!(
                body_draw(
                    &ObjectRecord::of_test(&entity),
                    EntityDrawBand::Top,
                    false,
                    turret_parts
                ),
                BodyDraw::Pose(PoseTilt::Fly([0.5, -0.25]))
            );
        }

        assert_eq!(
            body_draw(
                &ObjectRecord::of_test(&entity),
                EntityDrawBand::Ground,
                false,
                false
            ),
            BodyDraw::Composite
        );

        entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Jumpjet));
        assert!(matches!(
            body_draw(
                &ObjectRecord::of_test(&entity),
                EntityDrawBand::Top,
                false,
                true
            ),
            BodyDraw::Turret { .. }
        ));
        assert_eq!(
            body_draw(
                &ObjectRecord::of_test(&entity),
                EntityDrawBand::Ground,
                true,
                true
            ),
            BodyDraw::Pose(PoseTilt::Jumpjet([0.5, -0.25]))
        );

        entity.rocking = Some({
            let mut value = crate::sim::rocking::RockingState::default();
            value.set_angle_sideways(crate::util::fixed_math::SimFixed::from_num(0.004));
            value.set_angle_forwards_for_test(crate::util::fixed_math::SimFixed::from_num(-0.004));
            value
        });
        assert!(matches!(
            body_draw(
                &ObjectRecord::of_test(&entity),
                EntityDrawBand::Top,
                true,
                true
            ),
            BodyDraw::Turret { .. }
        ));
    }

    #[test]
    fn ground_pose_reads_drive_and_ship_roll_or_slope_without_replacing_other_locomotors() {
        for ground_kind in [LocomotorKind::Drive, LocomotorKind::Ship] {
            let mut entity = GameEntity::test_default(1, "DEST", "Americans", 0, 0);
            entity.locomotor = Some(LocomotorState::for_test_kind(ground_kind));
            assert!(
                ground_pose(
                    &ObjectRecord::of_test(&entity),
                    UnitRenderSlopeState::Stable(0),
                    0
                )
                .is_none()
            );
            let transition = UnitRenderSlopeState::Transition {
                from_slope: 0,
                to_slope: 1,
                phase_num: 1,
                phase_den: 3,
            };
            let pose = ground_pose(&ObjectRecord::of_test(&entity), transition, 0)
                .expect("slope transition is uncached even without rocking");
            assert_eq!(pose.angles, [0.; 2]);
            assert_eq!(
                pose.slope_blend.unwrap(),
                crate::map::voxel_pose::VxlSlopeBlend {
                    from_slope: 0,
                    to_slope: 1,
                    phase_num: 1,
                    phase_den: 3,
                }
            );
            entity.rocking = Some(crate::sim::rocking::RockingState::default());
            for roll in [-0.5, 0.5] {
                entity
                    .rocking
                    .as_mut()
                    .unwrap()
                    .set_angle_sideways(crate::util::fixed_math::SimFixed::from_num(roll));
                let pose = ground_pose(
                    &ObjectRecord::of_test(&entity),
                    UnitRenderSlopeState::Stable(0),
                    0,
                )
                .unwrap();
                assert_eq!(pose.angles, [roll, 0.]);
                assert!(pose.slope_blend.is_none());
                assert!(!turret_images_cached(
                    &ObjectRecord::of_test(&entity),
                    UnitRenderSlopeState::Stable(0)
                ));

                assert!(unit_shadow_admitted(
                    &ObjectRecord::of_test(&entity),
                    false,
                    EntityDrawBand::Ground
                ));
                for kind in [
                    LocomotorKind::Fly,
                    LocomotorKind::Jumpjet,
                    LocomotorKind::Rocket,
                ] {
                    entity.locomotor = Some(LocomotorState::for_test_kind(kind));
                    assert!(ground_pose(&ObjectRecord::of_test(&entity), transition, 0).is_none());
                }
                entity.locomotor = Some(LocomotorState::for_test_kind(ground_kind));
            }
            entity
                .rocking
                .as_mut()
                .unwrap()
                .set_angle_sideways(crate::util::fixed_math::SimFixed::ZERO);
            assert!(
                ground_pose(
                    &ObjectRecord::of_test(&entity),
                    UnitRenderSlopeState::Stable(0),
                    0
                )
                .is_none(),
                "release restores ordinary atlas admission"
            );
        }
    }

    #[test]
    fn a_digging_tunnel_body_tilts_the_pose_by_its_dig_progress() {
        use crate::sim::movement::tunnel_movement::{TunnelRuntime, TunnelState};
        use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};

        let mut entity = GameEntity::test_default(1, "DRIL", "Americans", 0, 0);
        let mut locomotor = LocomotorState::for_test_kind(LocomotorKind::Tunnel);
        locomotor.set_tunnel_runtime_for_test(TunnelRuntime::for_test_dig(
            TunnelState::DiggingIn,
            0,
            10,
        ));
        entity.locomotor = Some(locomotor);
        let record = ObjectRecord::of_test(&entity);

        let pose = ground_pose(&record, UnitRenderSlopeState::Stable(0), 5)
            .expect("a digging tunnel draws the pose page");
        assert_eq!(
            pose.angles,
            [0.0, 0.0],
            "the tunnel arm has no roll or slope"
        );
        let tilt = pose.tunnel_tilt.expect("DiggingIn tilts by Y");
        assert!(
            (tilt - FRAC_PI_4).abs() < 1e-6,
            "DiggingIn at half progress tips {tilt:.6} rad"
        );
        assert!(pose.slope_blend.is_none(), "the tunnel arm takes no slope");

        entity
            .locomotor
            .as_mut()
            .unwrap()
            .set_tunnel_runtime_for_test(TunnelRuntime::for_test_dig(TunnelState::DugIn, 0, 10));
        let pose = ground_pose(
            &ObjectRecord::of_test(&entity),
            UnitRenderSlopeState::Stable(0),
            5,
        )
        .unwrap();
        assert!((pose.tunnel_tilt.unwrap() - FRAC_PI_2).abs() < 1e-6);

        entity
            .locomotor
            .as_mut()
            .unwrap()
            .set_tunnel_runtime_for_test(TunnelRuntime::for_test_dig(
                TunnelState::DiggingOut,
                0,
                10,
            ));
        let pose = ground_pose(
            &ObjectRecord::of_test(&entity),
            UnitRenderSlopeState::Stable(0),
            5,
        )
        .unwrap();
        let tilt = pose.tunnel_tilt.unwrap();
        assert!(
            (tilt + FRAC_PI_4).abs() < 1e-6,
            "DiggingOut mirrors the dig-in tilt: {tilt:.6}"
        );

        entity
            .locomotor
            .as_mut()
            .unwrap()
            .set_tunnel_runtime_for_test(TunnelRuntime::for_test_dig(TunnelState::Idle, 0, 10));
        let idle = ObjectRecord::of_test(&entity);
        assert!(ground_pose(&idle, UnitRenderSlopeState::Stable(0), 5).is_none());
        assert_eq!(
            TunnelRuntime::for_test_dig(TunnelState::Idle, 0, 10).draw_tilt(5),
            None
        );
    }

    #[test]
    fn turret_image_key_compares_binary32_angles_with_the_native_gate() {
        let mut entity = GameEntity::test_default(1, "DEST", "Americans", 0, 0);
        entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
        let mut rocking = crate::sim::rocking::RockingState::default();
        rocking.set_angles_native_for_test([0.005, -0.005]);
        entity.rocking = Some(rocking);
        let stable = UnitRenderSlopeState::Stable(0);
        assert!(ground_pose(&ObjectRecord::of_test(&entity), stable, 0).is_none());
        assert!(turret_images_cached(
            &ObjectRecord::of_test(&entity),
            stable
        ));
    }

    #[test]
    fn a_rocket_takes_its_pitched_pose_once_move_to_sets_its_pitch() {
        use crate::rules::missile_spawn::MissileSpawnRules;
        use crate::sim::components::DriveCoord;
        use crate::sim::movement::rocket_movement::move_to;
        let blocks = MissileSpawnRules::default();
        let destination = DriveCoord {
            x: 2560,
            y: 0,
            z: 0,
        };
        let launched = |block| {
            let mut entity = GameEntity::test_default(1, "V3ROCKET", "Russians", 0, 0);
            entity.set_category_for_test(EntityCategory::Aircraft);
            let mut locomotor = LocomotorState::for_test_kind(LocomotorKind::Rocket);
            let rocket = locomotor.rocket_runtime_mut().expect("a Rocket payload");
            assert_eq!(rocket.draw_pitch().to_bits(), 0);
            move_to(rocket, block, destination, 0);
            entity.locomotor = Some(locomotor);
            entity
        };

        let level = launched(&blocks.v3);
        assert_eq!(
            body_draw(
                &ObjectRecord::of_test(&level),
                EntityDrawBand::Top,
                false,
                false
            ),
            BodyDraw::Composite
        );

        let raised = launched(&blocks.cmisl);
        let pitch = raised
            .locomotor
            .as_ref()
            .and_then(|locomotor| locomotor.rocket_runtime())
            .map(|rocket| rocket.draw_pitch())
            .unwrap();
        assert!((pitch - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        for band in [EntityDrawBand::Top, EntityDrawBand::Ground] {
            for turret_parts in [false, true] {
                assert_eq!(
                    body_draw(&ObjectRecord::of_test(&raised), band, false, turret_parts),
                    BodyDraw::Pose(PoseTilt::Rocket(pitch))
                );
            }
        }
    }

    #[test]
    fn unit_vxl_piece_order_matches_native_selector_for_every_facing() {
        for facing in 0..=u16::MAX {
            let native_quadrant = ((((u32::from(facing) >> 13) + 1) >> 1) & 3) as u8;
            let expected = if matches!(native_quadrant, 1 | 2) {
                ["turret", "barrel"]
            } else {
                ["barrel", "turret"]
            };
            assert_eq!(
                native_turret_barrel_order(facing, "turret", "barrel"),
                expected,
                "facing {facing:#06x}, native quadrant {native_quadrant}"
            );
        }
    }

    #[test]
    fn drive_ship_slope_snapshot_uses_production_display_frame_selector() {
        let mut sim = Simulation::with_seed(0);
        sim.session_mut_for_test().set_binary_frame_for_test(51);
        let mut entity = GameEntity::test_default(1, "SHIP", "Americans", 0, 0);
        entity.set_owner_for_test(sim.intern("Americans"));
        entity.set_type_ref_for_test(sim.intern("SHIP"));
        entity.locomotor = Some(LocomotorState::for_test_kind_at_frame(
            LocomotorKind::Ship,
            40,
        ));
        let slope = entity
            .locomotor
            .as_mut()
            .unwrap()
            .active_slope_transition_mut()
            .unwrap();
        slope.snap(4, 40);
        slope.sample_process_entry(9, 49);
        sim.entities_mut_for_test().insert(entity);

        let bytes = GameSnapshot::save(&sim, 1, 2, "slope display selector", 3);
        let restored = GameSnapshot::load(&bytes)
            .expect("current slope snapshot")
            .into_simulation_for_test();
        let display_binary_frame =
            display_binary_frame_for_committed_session(restored.session().binary_frame());
        assert_eq!(display_binary_frame, 50);
        assert_eq!(
            locomotor_render_slope_state(
                crate::app::presentation::frame::PresentationFrame::of_test(
                    &restored,
                    crate::rules::ruleset::RuleSet::empty_for_test(),
                )
                .object(1)
                .unwrap(),
                display_binary_frame,
            ),
            Some(UnitRenderSlopeState::Transition {
                from_slope: 4,
                to_slope: 9,
                phase_num: 1,
                phase_den: SLOPE_TRANSITION_FRAMES,
            }),
            "session frame 51 presents processed frame 50, one third through a timer started at 49"
        );
    }

    fn spawn_manager(states: &[SpawnSlotState]) -> SpawnManagerState {
        let mut manager = SpawnManagerState::for_test(
            InternedId::default(),
            states
                .iter()
                .enumerate()
                .map(|(index, &state)| {
                    SpawnSlot::for_test(
                        (state != SpawnSlotState::Regenerating).then_some(index as u64 + 1),
                        state,
                        CdTimer::default(),
                        true,
                    )
                })
                .collect(),
        );
        manager.set_rates_for_test(400, 0);
        manager.set_update_timer_for_test(CdTimer::started(10, 20));
        manager
    }

    #[test]
    fn gsi_13_07_no_spawn_alt_uses_zero_docked_not_zero_alive() {
        let object = |no_spawn_alt: &str| {
            crate::rules::object_type::ObjectType::from_ini_section(
                "V3",
                crate::rules::ini_parser::IniFile::from_str(&format!(
                    "[V3]\nNoSpawnAlt={no_spawn_alt}\n"
                ))
                .section("V3")
                .expect("section"),
                crate::rules::object_type::ObjectCategory::Vehicle,
            )
        };
        let v3 = object("yes");
        for (state, expects_alt) in [
            (SpawnSlotState::ReadyDocked, false),
            (SpawnSlotState::KamikazeWait, true),
            (SpawnSlotState::InFlight, true),
            (SpawnSlotState::Attacking, true),
            (SpawnSlotState::ComingHome, true),
            (SpawnSlotState::Reloading, false),
            (SpawnSlotState::Regenerating, true),
        ] {
            let manager = spawn_manager(&[state]);
            assert_eq!(
                no_spawn_alt_type_id("V3", Some(&v3), Some(manager.count_docked_spawns()))
                    .as_deref(),
                expects_alt.then_some("V3WO"),
                "state {state:?}"
            );
        }

        let in_flight = spawn_manager(&[SpawnSlotState::InFlight]);
        assert_eq!(in_flight.count_alive_spawns(), 1);
        assert_eq!(
            no_spawn_alt_type_id("V3", Some(&v3), Some(in_flight.count_docked_spawns())).as_deref(),
            Some("V3WO"),
            "a live child away from its dock still selects the empty rack"
        );
        assert_eq!(
            no_spawn_alt_type_id(
                "V3",
                Some(&object("no")),
                Some(in_flight.count_docked_spawns())
            ),
            None
        );
        assert_eq!(no_spawn_alt_type_id("V3", Some(&v3), None), None);
    }
}

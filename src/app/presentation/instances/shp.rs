use super::helpers::{
    ANIM_DRAW_DEPTH_BIAS_PX, apply_shape_z_adjust, compute_sprite_depth_params,
    compute_sprite_depth_params_lifted, depth_axis, ground_sort_row, in_view, lifted_z_adjust,
    tactical_entity_admission,
};
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::presentation::render::draw_plan_lowering::{
    NativeDisplayOrder, ObjectPieceInstance, ObjectTexture, PlannedBuildingPieceInstance,
    PlannedObjects,
};
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::map::entities::EntityCategory;
use crate::render::batch::{DepthAxis, SpriteInstance};
use crate::render::draw_state::DrawState;
use crate::render::native_z::{
    self, SHP_DRAW_Z_ADJUST_PX, ZGradient, ZSHAPE_MAX_FOUNDATION_WIDTH, pack_z_gradient,
};
use crate::render::sprite_atlas::{ShpSpriteKey, building_art_palette_context};
use crate::render::tactical_draw_plan::{BlitPolicy, BuildingPieceKind, SpriteEncoding};
use crate::render::unit_atlas::{UnitSpriteKey, VxlLayer, canonical_turret_facing};
use crate::rules::house_colors::HouseColorIndex;
use crate::sim::animation;
use smol_str::StrExt;

const SHP_TURRET_FRAME_BIAS: u16 = 4;

fn shp_turret_frame(start_frame: u16, heading: u16) -> u16 {
    let step = u16::from(canonical_turret_facing(heading)) >> 3;
    start_frame.saturating_add(
        (step + SHP_TURRET_FRAME_BIAS) % crate::rules::art_data::SHP_TURRET_FACING_FRAMES,
    )
}

pub(crate) struct ShpInputs<'a> {
    pub motion: Option<&'a crate::app::presentation::unit_motion::UnitMotion>,
    pub diagnostics: Option<&'a crate::app::match_diagnostics::MatchDiagnosticsState>,
    pub runtime: &'a crate::sim::runtime::SimRuntime,
    pub frame: &'a crate::app::presentation::frame::PresentationFrame,
    pub atlas: Option<&'a crate::render::sprite_atlas::SpriteAtlas>,
    pub overlay_atlas: Option<&'a crate::render::overlay_atlas::OverlayAtlas>,
    pub unit_atlas: Option<&'a crate::render::unit_atlas::UnitAtlas>,

    pub voxel_images: &'a std::cell::RefCell<crate::render::voxel_image_cache::VoxelImageCache>,

    pub zshape_skips: &'a std::cell::RefCell<crate::render::zshape_skips::ZShapeSkips>,

    pub depth_tested_images: Option<super::units::DepthTestedImages<'a>>,
    pub camera: [f32; 2],
    pub render_size: [u32; 2],
    pub zoom: f32,

    pub building_viewport: crate::app::presentation::target_lines::TacticalViewport,
    pub axis: DepthAxis,
    pub local_owner: Option<&'a str>,
    pub ignore_visibility: bool,
    pub lighting: &'a crate::map::lighting::CellLightGrid,
    pub house_colors: &'a crate::map::houses::HouseColorMap,

    pub building_zshape: Option<(i32, i32)>,

    pub model_frame: Option<&'a std::cell::RefCell<crate::render::model_draw::ModelFrame>>,
}

fn shp_body_tint(
    grid: &crate::map::lighting::CellLightGrid,
    cell: (u16, u16),
    category: EntityCategory,
    extra_light: i32,
) -> [f32; 3] {
    match category {
        EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft => {
            grid.body_tint_at(cell, extra_light)
        }
        EntityCategory::Structure => grid.building_body_tint_at(cell),
    }
}

pub(crate) fn shp_inputs<'a>(
    platform: &PlatformState,
    renderer: &'a RendererState,
    frontend: &'a FrontendState,
    match_state: &'a MatchState,
    process_assets: &'a ProcessAssets,
    persistence: &PersistenceState,
    local_owner: Option<&'a str>,
) -> Option<ShpInputs<'a>> {
    let runtime = match_state.sim_runtime.presentation()?;
    let presentation = &match_state.match_presentation;
    let camera = [match_state.input.camera_x, match_state.input.camera_y];
    let building_viewport = crate::app::presentation::render::tactical_world_view(
        platform,
        renderer,
        &frontend.screen,
        match_state,
        persistence,
    );
    Some(ShpInputs {
        motion: presentation
            .unit_motion
            .sampling()
            .then_some(&presentation.unit_motion),
        diagnostics: match_state
            .match_diagnostics
            .traces_actor_draws()
            .then_some(&match_state.match_diagnostics),
        runtime,
        frame: match_state.sim_runtime.frame()?,
        atlas: presentation.sprite_atlas.as_ref(),
        overlay_atlas: presentation.overlay_atlas.as_ref(),
        unit_atlas: presentation.unit_atlas.as_ref(),
        voxel_images: &presentation.voxel_images,
        zshape_skips: &presentation.zshape_skips,
        depth_tested_images: super::units::DepthTestedImages::of(
            &renderer.vxl_pose_frame_cache,
            frontend,
            match_state,
            process_assets,
        ),
        camera,
        render_size: [
            renderer.render_width(&frontend.screen),
            renderer.render_height(&frontend.screen),
        ],
        zoom: match_state.input.zoom_level,
        building_viewport,
        axis: depth_axis(&match_state.match_presentation),
        local_owner,
        ignore_visibility: match_state.sandbox_full_visibility,
        lighting: presentation.lighting.grid(),
        house_colors: presentation.effective_house_color_map(),
        building_zshape: presentation
            .building_zshape
            .as_ref()
            .map(|zshape| zshape.frame_offset),
        model_frame: Some(&renderer.model_frame),
    })
}

struct ShpPlacement {
    sample: crate::app::presentation::unit_motion::UnitSample,
    screen: [f32; 2],
    coord: [i32; 3],
    height: i32,
    lift_px: i32,
    sort_lift_offset: f32,
    shadow_body_y: f32,
}

impl ShpPlacement {
    fn read(
        entity: &crate::app::presentation::frame::ObjectRecord,
        motion: &crate::app::presentation::unit_motion::UnitMotion,
        layer: crate::render::tactical_draw_plan::TacticalLayer,
        cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
    ) -> Option<Self> {
        let band = super::helpers::layer_draw_band(
            crate::sim::world::display_layers::DisplayLayer::from_index(layer.0)?,
        )?;
        let committed = entity.hud.location;
        let (_, ground_y) =
            crate::util::lepton::absolute_leptons_to_screen(committed.x, committed.y, 0);
        let sample = motion.sample(
            entity,
            band,
            crate::app::presentation::unit_motion::AirPose {
                ground_y,
                ..Default::default()
            },
        )?;
        let screen = motion.pose(sample, entity.pose).screen;
        let ground = motion.air_pose(sample).ground_y;
        let current = [
            committed.x,
            committed.y,
            entity.place.world_z_leptons_off_map,
        ];
        let mut coord = motion.world_coord(sample, current);
        let mut height = entity.place.flight_height;
        if coord != current && entity.position.exact_z_leptons().is_some() {
            let point = crate::sim::components::DriveCoord {
                x: coord[0],
                y: coord[1],
                z: coord[2],
            };
            if height == 0 && band == super::helpers::EntityDrawBand::Ground {

                if let Some(floor) = cells.and_then(|c| {
                    crate::sim::movement::ground_pose::query_surface_z(c, point, entity.on_bridge())
                        .ok()
                }) {
                    coord[2] = floor;
                }
            } else {
                height = crate::sim::movement::air_movement::object_height_in_query(
                    point,
                    entity.on_bridge(),
                    cells,
                );
            }
        }
        let lift_px = if entity.position.exact_z_leptons().is_some() {
            crate::util::native_x87::adjust_for_z_standard(coord[2])
        } else {
            crate::render::locomotor_visual::screen_lift_px(entity)
        };
        Some(Self {
            sample,
            screen,
            coord,
            height,
            lift_px,
            sort_lift_offset: (ground - ground_y) - (screen[1] - entity.pose.screen[1]),
            shadow_body_y: if entity.position.exact_z_leptons().is_some() {
                ground - lift_px as f32
            } else {
                screen[1]
            },
        })
    }
}

impl ShpInputs<'_> {

    fn record_shape<'a>(
        &self,
        entity: &crate::app::presentation::frame::ObjectRecord,
        placement: Option<&ShpPlacement>,
        point: [f32; 2],
        facing: u16,
        frame: u16,
        body: Option<&SpriteInstance>,
        pieces: impl Iterator<Item = &'a ObjectPieceInstance>,
    ) {
        if placement.is_none() && self.diagnostics.is_none() {
            return;
        }
        let view = self.building_viewport;
        let on_screen = |s: &SpriteInstance| {
            in_view(
                s.position[0],
                s.position[1],
                s.size[0],
                s.size[1],
                (view.camera[0] + view.clip[0]) as f32,
                (view.camera[1] + view.clip[1]) as f32,
                view.clip[2] as f32,
                view.clip[3] as f32,
                0.0,
            )
        };
        let body_visible = body.is_some_and(on_screen);
        let mut pieces = pieces;
        if let (Some(motion), Some(placement)) = (self.motion, placement)
            && (body_visible || pieces.any(|p| on_screen(&p.instance)))
        {
            motion.drawn(entity.stable_id(), placement.sample);
        }
        if let Some(diagnostics) = self.diagnostics.filter(|_| body_visible) {
            let native = [
                entity.pose.screen[0],
                entity.pose.screen[1] - entity.pose.visual_lift,
            ];
            diagnostics.record_actor_draw(
                &self.runtime.simulation,
                entity,
                self.runtime.simulation.session().binary_frame(),
                point,
                native,
                facing,
                Some(frame),
            );
        }
    }
}

pub(crate) enum ShpDraw<'a> {

    Member(&'a mut PlannedObjects),

    Carried {
        carrier: [f32; 2],
        pieces: &'a mut Vec<ObjectPieceInstance>,
    },
}

pub(crate) type ShpVisit<'v> =
    dyn FnMut(ShpDraw<'_>, &crate::app::presentation::frame::ObjectRecord) + 'v;

#[cfg(test)]
pub(crate) fn build_shp_instances_from_inputs(
    input: &ShpInputs<'_>,
    ground_objects: &mut PlannedObjects,
    ground_order: &NativeDisplayOrder,
) {
    let mut visit = shp_visitor(input, ground_order);
    for (entity, _) in super::helpers::drawn_display_entities(input.frame) {
        visit(ShpDraw::Member(ground_objects), entity);
    }
}

pub(crate) fn shp_visitor<'a>(
    input: &'a ShpInputs<'a>,
    ground_order: &'a NativeDisplayOrder,
) -> impl FnMut(ShpDraw<'_>, &crate::app::presentation::frame::ObjectRecord) + 'a {
    let runtime = input.runtime;
    let sim = &runtime.simulation;
    let rules = Some(&runtime.resources.rules);
    let atlas = input.atlas;
    let z = input.zoom;
    let (cam_x, cam_y, sw, sh) = (
        input.camera[0],
        input.camera[1],
        input.render_size[0] as f32 / z,
        input.render_size[1] as f32 / z,
    );
    let local_owner = input.local_owner;
    let local_owner_id = local_owner.and_then(|o| sim.interner().get(o));
    let ignore_visibility = input.ignore_visibility;
    let art_reg = rules.map(|rules| rules.art());

    let cells = sim
        .resolved_terrain()
        .map(crate::map::resolved_terrain::NativeCellQuery::isolated);

    let mut owner_colours: crate::util::lookup_hash::LookupMap<
        crate::sim::intern::InternedId,
        HouseColorIndex,
    > = Default::default();
    let mut type_bounds_seen: crate::util::lookup_hash::LookupMap<
        crate::sim::intern::InternedId,
        Option<[i32; 4]>,
    > = Default::default();

    let mut pieces = Vec::new();
    let mut building_pieces = Vec::new();
    move |mut draw: ShpDraw<'_>, entity: &crate::app::presentation::frame::ObjectRecord| {
        let stable_id = entity.stable_id();
        let carrier = match &draw {
            ShpDraw::Carried { carrier, .. } => Some(*carrier),
            ShpDraw::Member(_) => None,
        };

        if carrier.is_some() && entity.category() != EntityCategory::Unit {
            return;
        }

        let shrouded = |cell: (u16, u16)| {
            !ignore_visibility
                && local_owner_id
                    .zip(cells.as_ref())
                    .is_some_and(|(viewer, cells)| {
                        crate::sim::vision::cell_is_shrouded(sim.fog(), cells, viewer, cell)
                    })
        };
        let mobile_shape = carrier.is_none()
            && !entity.is_voxel()
            && matches!(
                entity.category(),
                EntityCategory::Infantry | EntityCategory::Unit
            );

        let (sx, sy) = if let Some(carrier) = carrier {
            let [x, y] = super::units::carried_body_point(carrier, entity);
            (x, y)
        } else {
            let [x, y] = entity.pose.screen;
            if entity.category() == EntityCategory::Structure {
                crate::render::locomotor_visual::building_art_anchor(x, y)
            } else {

                (x, y - f32::from(entity.ion_blast_lift_pixels()))
            }
        };
        let type_bounds = (entity.category() == EntityCategory::Structure)
            .then(|| {
                *type_bounds_seen
                    .entry(entity.type_ref())
                    .or_insert_with(|| {
                        atlas.and_then(|atlas| {
                            atlas.building_type_bounds(sim.interner().resolve(entity.type_ref()))
                        })
                    })
            })
            .flatten();

        let visible = if carrier.is_some() {
            true
        } else if let Some([left, top, width, height]) = type_bounds {

            let view = input.building_viewport;
            let [clip_x, clip_y, clip_width, clip_height] = view.clip.map(|v| v as f32);
            let left = sx - view.camera[0] as f32 + left as f32;
            let top = sy - view.camera[1] as f32 + top as f32;
            clip_x < left + width as f32
                && clip_y < top + height as f32
                && clip_x + clip_width > left
                && clip_y + clip_height > top
        } else {

            in_view(sx, sy, 200.0, 200.0, cam_x, cam_y, sw, sh, 200.0)
        };
        if !visible
            && !(mobile_shape
                && input
                    .motion
                    .and_then(|m| m.painted_anchor(stable_id))
                    .is_some_and(|[x, y]| in_view(x, y, 200.0, 200.0, cam_x, cam_y, sw, sh, 200.0)))
        {
            return;
        }

        let owner_str = sim.interner().resolve(entity.owner());
        let mut observer = entity.seen.observer;

        let active_disguise = entity.disguise.as_ref().filter(|disguise| {
            disguise.is_disguised()
                && DrawState::draws_disguise(entity, sim.session().binary_frame(), observer)
        });
        let type_name = if entity.category() == EntityCategory::Unit {
            if entity.unit_deploying() {
                return;
            }
            super::units::drawn_model_id(
                entity,
                sim.interner(),
                rules,
                sim.session().binary_frame(),
                observer,
            )
        } else {
            std::borrow::Cow::Borrowed(
                active_disguise
                    .and_then(|state| state.type_id())
                    .map(|id| sim.interner().resolve(id))

                    .unwrap_or_else(|| sim.interner().resolve(entity.type_ref())),
            )
        };
        if super::helpers::drawn_type_uses_voxel(entity, type_name.as_ref(), sim.interner(), rules)
        {
            return;
        }

        let type_name = if entity.category() == EntityCategory::Unit {
            super::units::water_image_type(entity, sim.interner(), rules, cells.as_ref())
                .map_or(type_name, std::borrow::Cow::Borrowed)
        } else {
            type_name
        };
        let type_str = type_name.as_ref();

        let object_type = super::units::drawn_model_object(entity, type_str, sim.interner(), rules);

        let render_pose = entity.pose;
        observer.drawn_voxel = Some(false);
        let remap_owner = active_disguise
            .and_then(|state| state.house())
            .map(|id| sim.interner().resolve(id))
            .unwrap_or(owner_str);

        if entity.category() == EntityCategory::Structure && object_type.is_some_and(|o| o.wall) {
            return;
        }
        let pos = &entity.position;
        let remap_owner_id = active_disguise
            .and_then(|state| state.house())
            .unwrap_or(entity.owner());
        let hc: HouseColorIndex = *owner_colours.entry(remap_owner_id).or_insert_with(|| {
            input
                .house_colors
                .get(remap_owner)
                .copied()
                .unwrap_or(crate::rules::house_colors::NO_REMAP)
        });
        let remap_row = super::units::house_color_to_remap_row(hc);
        let admission = match carrier {
            Some(_) => super::units::carried_admission(
                entity,
                sim.session().binary_frame(),
                remap_row,
                observer,
            ),
            None => tactical_entity_admission(
                super::helpers::TacticalEntityPurpose::Drawing,
                entity,
                local_owner_id,
                sim.fog(),
                ignore_visibility,
                sim.session().binary_frame(),
                remap_row,
                observer,
            ),
        };
        let Some(draw_decision) = admission else {
            return;
        };

        let parent = match carrier {
            Some(_) => None,
            None => match ground_order.object_draw(stable_id, SpriteEncoding::Plain) {
                Some(parent) => Some(parent),
                None => return,
            },
        };
        let committed_screen = [sx, sy];
        let placement = mobile_shape
            .then(|| {
                let motion = input.motion?;
                let cell = (pos.rx(), pos.ry());
                let hidden = if cells.is_some() {
                    shrouded(cell)
                } else {

                    !ignore_visibility
                        && local_owner_id.is_some_and(|viewer| {
                            !sim.fog().is_cell_revealed(viewer, cell.0, cell.1)
                        })
                };
                if hidden {
                    return None;
                }
                ShpPlacement::read(entity, motion, parent?.layer, cells.as_ref())
            })
            .flatten();
        let [sx, sy] = placement.as_ref().map_or(committed_screen, |p| p.screen);
        let interp_z = pos.z();

        let lift_px = crate::render::locomotor_visual::screen_lift_px(entity);
        let draw_state = draw_decision.state;
        if entity.category() == EntityCategory::Unit
            && rules.is_some_and(|rules| {
                rules
                    .terrain_object_type_case_insensitive(type_str)
                    .is_some()
            })
        {

            let ShpDraw::Member(ground_objects) = draw else {
                return;
            };
            if let Some((frame, _)) = resolve_object_shp_frame_with_facing(
                Some(runtime),
                rules,
                sim.interner().resolve(entity.type_ref()),
                entity,
                render_pose.body,
                cells.as_ref(),
            ) {
                emit_unit_terrain_body(
                    input,
                    entity,
                    type_str,
                    frame,
                    [sx, sy],
                    placement.as_ref(),
                    draw_decision,
                    cells.as_ref(),
                    ground_order,
                    ground_objects,
                );
            }
            return;
        }
        let Some(atlas) = atlas else { return };

        let is_building_up: bool = entity.category() == EntityCategory::Structure
            && !entity.building_down()
            && entity.in_construction_bstate();
        let is_building_down: bool = entity.category() == EntityCategory::Structure
            && entity.building_down()
            && entity.in_construction_bstate();

        let structure_art = entity.place.structure;
        let image = structure_art.map(|art| {
            art.image[usize::from(rules.is_none_or(|rules| rules.has_buildup(type_str)))]
        });
        let null_image = image == Some(crate::sim::building_art::BuildingImage::Null);
        let draws_buildup =
            image.is_some_and(|image| image != crate::sim::building_art::BuildingImage::Body);
        let unopened_buildup = draws_buildup && !is_building_up && !is_building_down;

        let is_structure = entity.category() == EntityCategory::Structure;
        let art_entry = object_type.filter(|_| is_structure).and_then(|object| {
            art_reg.and_then(|registry| registry.resolve_metadata_entry(type_str, &object.image))
        });
        let structure_entry = match object_type {
            _ if !is_structure => None,
            Some(_) => art_entry,
            None => {
                art_reg.and_then(|registry| registry.resolve_metadata_entry(type_str, type_str))
            }
        };

        let gate_stages = object_type
            .filter(|object| object.gate)
            .map(|_| art_entry.map_or(9, |entry| entry.building_gate_stages));

        let make_frame = |selling: bool| {

            let make_key = smol_str::format_smolstr!("{type_str}_MAKE");
            let total_make_frames: u16 = atlas
                .make_frame_counts
                .get(make_key.as_str())
                .copied()
                .unwrap_or(0);
            if total_make_frames == 0 {
                return (0, None);
            }
            let control = entity.building_construction_control();
            let stage = crate::sim::building_art::body_frame(
                crate::sim::building_art::BodyFrameInput {
                    state: 0,
                    base_frame: entity.construction_stage_value(),
                    selling,
                    buildup: [control[0], control[1]],
                    laser_frame: None,
                    firestorm_frame: None,
                    gate_stages,
                    occupants: None,
                    tech_level: 0,
                    ordinary: [[0, 1]; 4],
                },
                entity.health,
                1,
                0.5,
                0.25,
            );
            let frame = stage.clamp(0, i32::from(total_make_frames) - 1) as u16;
            (frame, Some(make_key))
        };

        let current_frame = match (entity.category(), rules, object_type) {
            (EntityCategory::Structure, Some(_), Some(_))
                if !is_building_up && !is_building_down =>
            {
                structure_art.map(|art| art.current_body_frame)
            }
            _ => None,
        };

        let gate_open_frame = match (rules, object_type, current_frame, gate_stages) {
            (Some(_), Some(_), Some(_), Some(_)) => {
                structure_art.and_then(|art| art.gate_open_body_frame)
            }
            _ => None,
        };
        let mut body_facing = render_pose.body;
        let (shp_frame, make_type_id): (u16, Option<smol_str::SmolStr>) = if is_building_up {
            make_frame(false)
        } else if is_building_down {
            make_frame(true)
        } else {
            match entity.category() {
                EntityCategory::Structure => {
                    let frame = if let Some(current) = current_frame {
                        u16::try_from(gate_open_frame.unwrap_or(current)).unwrap_or(0)
                    } else {
                        0
                    };
                    (
                        frame,
                        unopened_buildup.then(|| smol_str::format_smolstr!("{type_str}_MAKE")),
                    )
                }
                _ => {
                    let Some((frame, facing)) = resolve_object_shp_frame_with_facing(
                        Some(runtime),
                        rules,
                        type_str,
                        entity,
                        render_pose.body,
                        cells.as_ref(),
                    ) else {
                        return;
                    };
                    body_facing = facing;
                    (frame, None)
                }
            }
        };

        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        if is_building_up && let Some(make) = &make_type_id {
            let total = atlas
                .make_frame_counts
                .get(make.as_str())
                .copied()
                .unwrap_or(0);
            for frame in shp_frame..total {
                atlas.want(&ShpSpriteKey {
                    palette_context: crate::render::sprite_atlas::ShpPaletteContext::Legacy,
                    type_id: make.clone(),
                    facing: 0,
                    frame,
                    house_color: hc,
                });
            }

            atlas.warm_type(type_str);
        }

        let unload_art = (entity.category() == EntityCategory::Structure
            && !is_building_up
            && !is_building_down)
            .then(|| rules.zip(art_entry))
            .flatten()
            .and_then(|(rules, art)| factory_unload_art(sim, rules, entity, art));

        let door_body = unload_art.as_ref().and_then(|art| {
            let (name, z_adjust) = art.body?;
            let count = atlas.object_shp_frame_count(name)?;
            Some((
                name.to_ascii_uppercase_smolstr(),
                count / 2,
                z_adjust,
                art.palette,
            ))
        });

        let webbed_image = entity
            .infantry_sprite_pose()
            .filter(|&(doing, _)| doing == crate::rules::infantry_sequence::DO_STRUGGLE)
            .and(rules)
            .and_then(|rules| rules.general.webbed_infantry.as_deref())
            .map(|name| name.to_ascii_uppercase_smolstr());
        let key: ShpSpriteKey = match &door_body {
            Some((name, half, _, palette)) => ShpSpriteKey {
                palette_context: *palette,
                type_id: name.clone(),
                facing: 0,

                frame: shp_frame.min(*half),
                house_color: hc,
            },
            None => ShpSpriteKey {
                palette_context: crate::render::sprite_atlas::ShpPaletteContext::Legacy,
                type_id: webbed_image
                    .unwrap_or_else(|| make_type_id.as_deref().unwrap_or(type_str).into()),
                facing: 0,
                frame: shp_frame,
                house_color: hc,
            },
        };

        let (body_key, entry) = match atlas.get(&key) {
            _ if null_image => (key.clone(), None),
            Some(e) => (key.clone(), Some(e)),
            None if shp_frame != 0
                && entity.category() == EntityCategory::Structure
                && object_type.is_some_and(|o| o.can_be_occupied) =>
            {
                let fallback_key = ShpSpriteKey {
                    palette_context: crate::render::sprite_atlas::ShpPaletteContext::Legacy,
                    type_id: make_type_id.as_deref().unwrap_or(type_str).into(),
                    facing: 0,
                    frame: 0,
                    house_color: hc,
                };
                match atlas.get(&fallback_key) {
                    Some(e) => (fallback_key, Some(e)),
                    None => return,
                }
            }

            None if entity.category() == EntityCategory::Structure => (key.clone(), None),
            None => return,
        };

        let base_depth: f32 = match entity.category() {
            EntityCategory::Structure => {

                let axis = input.axis;
                compute_sprite_depth_params_lifted(axis.origin_y, axis.world_height, sy, lift_px)
            }
            _ => {

                let canvas = entry.map_or([0.0; 4], |entry| entry.canvas_rect);
                let depth_y: f32 = sy + canvas[1] + canvas[3];
                compute_sprite_depth_params(
                    input.axis.origin_y,
                    input.axis.world_height,
                    ground_sort_row(entity, depth_y)
                        + placement.as_ref().map_or(0.0, |p| p.sort_lift_offset),
                    interp_z,
                )
            }
        };
        let depth: f32 = base_depth;
        let extra_light = crate::app::presentation::lighting::body_extra_light(
            entity,
            &runtime.resources.rules,
            sim,
            cells.as_ref(),
        );

        let light_cell = match (entity.category(), entity.scene.radar.navigation_cell_words) {
            (EntityCategory::Infantry, Some((x, y))) => (x as u16, y as u16),
            _ => (pos.rx(), pos.ry()),
        };
        let tint = shp_body_tint(input.lighting, light_cell, entity.category(), extra_light);

        let selected_palette_light = || {
            crate::app::presentation::lighting::body_palette_light(
                input.lighting,
                light_cell,
                extra_light,
            )
        };
        let palette_light = if entity.category() == EntityCategory::Structure {
            let crate::sim::components::DriveCoord { x, y, .. } = entity.hud.get_coords;
            let coords_cell = (
                crate::util::lepton::lepton_to_cell(x) as u16,
                crate::util::lepton::lepton_to_cell(y) as u16,
            );
            crate::app::presentation::lighting::building_palette_light(
                input.lighting,
                (pos.rx(), pos.ry()),
                coords_cell,
                structure_entry,
                gate_open_frame.is_some(),
            )
        } else {
            selected_palette_light()
        };

        let (body_tint, palette_light) = crate::app::presentation::lighting::techno_effect_light(
            entity,
            tint,
            palette_light,
            sim,
            rules,
            crate::app::presentation::lighting::TechnoDraw::Shape,
        );
        let colour_word = match rules {
            Some(rules) => {
                crate::app::presentation::lighting::shp_colour_word(entity, sim, rules, || {
                    let cell = if entity.category() == EntityCategory::Structure {
                        let crate::sim::components::DriveCoord { x, y, .. } = entity.hud.get_coords;
                        ((x / 256) as u16, (y / 256) as u16)
                    } else {
                        (pos.rx(), pos.ry())
                    };
                    shrouded(cell)
                })
            }
            _ => 0,
        };

        let (z_adjust, z_gradient, zshape_origin) = if entity.category()
            == EntityCategory::Structure
        {
            let normal_z_adjust: i32 = match &door_body {
                Some((_, _, z_adjust, _)) => *z_adjust,
                None => structure_entry.map_or(0, |a| a.normal_z_adjust),
            };
            let point_move = building_zshape_point_move(entity, structure_entry);
            let foundation: (u16, u16) = object_type
                .map(|o| o.foundation.dimensions())
                .unwrap_or((1, 1));

            let zshape = input.building_zshape.is_some()
                && foundation.0 <= ZSHAPE_MAX_FOUNDATION_WIDTH
                && gate_open_frame.is_none();
            let origin = native_z::zshape_origin(
                native_z::ZSHAPE_ANCHOR,
                (sx.round() as i32, sy.round() as i32),
                foundation,
                point_move,
                input.building_zshape.unwrap_or_default(),
            );
            (
                lifted_z_adjust(lift_px, normal_z_adjust + SHP_DRAW_Z_ADJUST_PX),
                native_z::pack_building_z_gradient(
                    zshape,
                    entry.is_some_and(|entry| entry.extended),
                ),
                [origin.0 as f32, origin.1 as f32],
            )
        } else {

            let world = super::foot_depth::DepthWorld {
                runtime: Some(runtime),
                frame: Some(input.frame),
            };
            let bridge_fudge = super::foot_depth::shp_unit_bridge_fudge(
                world,
                entity,
                placement.as_ref().map(|p| p.coord),
            );
            (
                super::foot_depth::shp_z_adjust(world, entity, placement.as_ref().map(|p| p.coord))
                    - if bridge_fudge { 16.0 } else { 0.0 },
                pack_z_gradient(
                    if bridge_fudge {
                        ZGradient::Flat
                    } else {
                        ZGradient::Vertical
                    },
                    false,
                ),
                [0.0, 0.0],
            )
        };
        let parent_policy = parent.map_or(BlitPolicy::z_read(SpriteEncoding::Plain), |parent| {
            parent.policy
        });

        let body_policy = if entity.category() == EntityCategory::Structure {
            BlitPolicy::opaque(SpriteEncoding::Plain)
        } else {
            parent_policy
        };
        let body = entry.map(|entry| {
            let mut instance = SpriteInstance {
                position: [sx + entry.offset_x, sy + entry.offset_y],
                size: entry.pixel_size,
                uv_origin: entry.uv_origin,
                uv_size: entry.uv_size,
                source_palette: entry.source_palette,
                depth,
                tint: body_tint,
                palette_light: palette_light.with_colour_word(
                    if body_policy.ors_colour_word(entry.extended) {
                        colour_word
                    } else {
                        0
                    },
                ),
                alpha: 1.0,
                draw_state,
                z_adjust,
                z_gradient: z_gradient | native_z::shp_frame_flag(entry.extended),
                zshape_origin,
            };
            if z_gradient & native_z::Z_GRADIENT_ZSHAPE_FLAG != 0 {
                let skip = native_z::zshape_lead_skip(
                    input.building_viewport.camera[0],
                    instance.position[0],
                );
                instance.draw_state.fx_params[3] = input
                    .zshape_skips
                    .borrow_mut()
                    .slot(atlas, &body_key, entry, skip);
            }
            (ObjectTexture::ShpPage(entry.page as usize), instance)
        });

        building_pieces.clear();
        if entity.category() == EntityCategory::Structure {
            if let Some((target, instance)) = body {
                building_pieces.push(PlannedBuildingPieceInstance {
                    kind: if draws_buildup {
                        BuildingPieceKind::BuildupOrSpecial
                    } else {
                        BuildingPieceKind::Body
                    },
                    z_bias: 0,

                    policy: body_policy,
                    target,
                    instance,
                });

                if let Some(body_entry) = entry
                    && let Some(shadow) = embedded_shp_shadow_piece(
                        atlas,
                        object_type,
                        entity,
                        None,
                        &body_key,
                        body_entry,
                        instance,
                        draw_decision,
                        body_policy,
                    )
                {
                    building_pieces.push(PlannedBuildingPieceInstance {
                        kind: BuildingPieceKind::Shadow,
                        z_bias: 0,
                        policy: body_policy,
                        target: shadow.target,
                        instance: shadow.instance,
                    });
                }
            }
        } else if let Some((target, instance)) = body {
            let actual_type = rules.and_then(|rules| {
                sim.interner().object_type_in_category(
                    entity.type_ref(),
                    entity.category().into(),
                    rules,
                )
            });
            let ares_unit = entity.category() == EntityCategory::Unit
                && rules.is_some_and(crate::rules::ruleset::RuleSet::ares);
            let depth_world = super::foot_depth::DepthWorld {
                runtime: Some(runtime),
                frame: Some(input.frame),
            };

            let turret_start = if entity.category() == EntityCategory::Unit
                && !(ares_unit
                    && DrawState::draws_disguise(entity, sim.session().binary_frame(), observer))
            {
                rules
                    .and_then(|rules| {
                        sim.interner().animation_sequence_in_category(
                            entity.type_ref(),
                            entity.category().into(),
                            rules,
                        )
                    })
                    .and_then(|actual| {
                        ShpUnitLayout::of(
                            actual,
                            rules,
                            Some(sim.interner()),
                            entity,
                            cells.as_ref(),
                        )
                        .turret_start_frame()
                    })
            } else {
                None
            };

            let ares_shadow = (ares_unit
                && ares_shp_unit_shadow_admitted(actual_type, entity, draw_decision))
            .then(|| {
                ares_shp_unit_shadow_piece(
                    atlas,
                    depth_world,
                    entity,
                    placement.as_ref(),
                    &body_key,
                    [sx, sy],
                    instance,
                    parent_policy,
                )
            });
            let skip_embedded_shadow = ares_shadow.is_some();
            let shadow = match entity.category() {
                EntityCategory::Infantry => infantry_air_shadow_piece(
                    atlas,
                    entity,
                    cells.as_ref(),
                    placement.as_ref(),
                    [sx, sy],
                    depth,
                ),
                EntityCategory::Unit if !ares_unit && turret_start.is_some() => {
                    stock_turreted_shp_shadow_piece(
                        atlas,
                        depth_world,
                        entity,
                        placement.as_ref(),
                        &body_key,
                        [sx, sy],
                        instance,
                        parent_policy,
                    )
                }
                _ => ares_shadow.flatten(),
            };

            let turret = turret_start.and_then(|start_frame| {
                let turret_key = ShpSpriteKey {
                    frame: shp_turret_frame(start_frame, render_pose.turret),
                    ..body_key.clone()
                };
                let turret_entry = atlas.get(&turret_key)?;
                let turret_instance = SpriteInstance {
                    position: [sx + turret_entry.offset_x, sy + turret_entry.offset_y],
                    size: turret_entry.pixel_size,
                    uv_origin: turret_entry.uv_origin,
                    uv_size: turret_entry.uv_size,
                    source_palette: turret_entry.source_palette,
                    depth,
                    tint: body_tint,
                    palette_light: palette_light.with_colour_word(
                        if parent_policy.ors_colour_word(turret_entry.extended) {
                            colour_word
                        } else {
                            0
                        },
                    ),
                    alpha: 1.0,
                    draw_state,
                    z_adjust,
                    z_gradient: z_gradient | native_z::shp_frame_flag(turret_entry.extended),
                    zshape_origin,
                };
                Some((turret_entry.page as usize, turret_instance))
            });
            let mut instance = instance;
            let mut turret = turret;
            if turret_start.is_some() {
                shp_unit_composite(
                    depth_world,
                    entity,
                    placement.as_ref().map(|p| p.coord),
                    [
                        Some(&mut instance),
                        turret.as_mut().map(|(_, turret)| turret),
                    ],
                );
            }
            pieces.clear();
            pieces.extend(shadow);
            pieces.push(ObjectPieceInstance {
                target,
                render_z: parent_policy.render_z,
                instance,
            });

            if matches!(
                entity.category(),
                EntityCategory::Unit | EntityCategory::Infantry
            ) && !skip_embedded_shadow
                && turret_start.is_none()
                && let Some(body_entry) = entry
                && let Some(shadow) = embedded_shp_shadow_piece(
                    atlas,
                    actual_type,
                    entity,
                    placement.as_ref().map(|p| (p.height, p.lift_px)),
                    &body_key,
                    body_entry,
                    instance,
                    draw_decision,
                    parent_policy,
                )
            {
                pieces.push(shadow);
            }
            if let Some((page, turret_instance)) = turret {
                pieces.push(ObjectPieceInstance {
                    target: ObjectTexture::ShpPage(page),
                    render_z: parent_policy.render_z,
                    instance: turret_instance,
                });
            }
            match (&mut draw, parent) {
                (ShpDraw::Member(objects), Some(parent)) => {
                    if mobile_shape {
                        input.record_shape(
                            entity,
                            placement.as_ref(),
                            [sx, sy],
                            body_facing,
                            body_key.frame,
                            Some(&instance),
                            pieces.iter(),
                        );
                    }
                    objects.object(parent, pieces.drain(..));
                }
                (ShpDraw::Carried { pieces: cargo, .. }, _) => cargo.extend(pieces.drain(..)),
                (ShpDraw::Member(_), None) => {}
            }
        }

        if entity.category() == EntityCategory::Structure && !is_building_up && !is_building_down {
            if !null_image {

                emit_building_bib(
                    &mut building_pieces,
                    atlas,
                    object_type,
                    structure_entry,
                    BibDraw {
                        entity,
                        decision: draw_decision,
                        frame: current_frame.map_or(0, |frame| u16::try_from(frame).unwrap_or(0)),
                    },
                    hc,
                    sx,
                    sy,
                    lift_px,
                    depth,
                    body_tint,
                    palette_light,
                    colour_word,
                    draw_state,
                );
            }
            if let Some(name) = unload_art.as_ref().and_then(|art| art.under_door)
                && let Some(rules) = rules
            {
                emit_factory_under_door(
                    &mut building_pieces,
                    atlas,
                    rules,
                    object_type,
                    entity,
                    ShpSpriteKey {
                        palette_context: unload_art.as_ref().map_or(
                            crate::render::sprite_atlas::ShpPaletteContext::SelectedScheme,
                            |art| art.palette,
                        ),
                        type_id: name.to_ascii_uppercase_smolstr(),
                        facing: 0,
                        frame: 0,
                        house_color: hc,
                    },
                    [sx, sy],
                    lift_px,
                    depth,
                    body_tint,
                    palette_light,
                    colour_word,
                    draw_state,
                    draw_decision,
                );
            }
        }
        if entity.category() == EntityCategory::Structure {

            let gun_model = object_type
                .filter(|rules_obj| rules_obj.turret_anim_is_voxel)
                .zip(rules)
                .and_then(|(rules_obj, rules)| rules.building_gun_model(&rules_obj.id));
            if let Some(Some(model)) = gun_model
                && let (Some(rules_obj), Some(rules), Some(frame)) =
                    (object_type, rules, input.model_frame)
                && building_voxel_turret_visible(entity, rules_obj.artillary)
            {
                let (tint, light) = crate::app::presentation::lighting::techno_effect_light(
                    entity,
                    tint,
                    selected_palette_light(),
                    sim,
                    Some(rules),
                    crate::app::presentation::lighting::TechnoDraw::Voxel,
                );
                super::model_art::emit_building_gun_model(
                    frame,
                    rules,
                    &rules_obj.id,
                    model,
                    super::model_art::BuildingGunDraw {
                        turret_facing: render_pose.body,
                        barrel_elevation: render_pose.barrel,
                        recoil: render_pose.recoil.0,
                        turret_offset: art_entry.map_or(0, |art| art.turret_offset),
                        anchor: [
                            sx + rules_obj.turret_anim_x as f32,
                            sy + rules_obj.turret_anim_y as f32,
                        ],
                        lift_px,
                        depth,
                        tint,
                        light,
                        colour_word,
                        draw_state,
                        z_adjust: rules_obj.turret_anim_z_adjust,
                        house: hc,
                        frame_counter: entity.turret_anim_frame.frame(),
                    },
                    &mut building_pieces,
                );
            }

            if let Some(rules_obj) = object_type
                && gun_model.is_none()
                && rules_obj.turret_anim_is_voxel
                && building_voxel_turret_visible(entity, rules_obj.artillary)
                && let Some(unit_atlas) = input.unit_atlas
            {
                let turret_offset = art_entry.map_or(0, |art| art.turret_offset);

                let (turret_tint, turret_light) =
                    crate::app::presentation::lighting::techno_effect_light(
                        entity,
                        tint,
                        selected_palette_light(),
                        sim,
                        rules,
                        crate::app::presentation::lighting::TechnoDraw::Voxel,
                    );
                emit_building_turret_vxl(
                    unit_atlas,
                    &mut input.voxel_images.borrow_mut(),
                    input.depth_tested_images.as_ref(),
                    super::units::VoxelDrawer::of(rules, type_str),
                    type_str,
                    render_pose.body,
                    render_pose.barrel,
                    entity.turret_anim_frame.frame(),
                    render_pose.recoil,
                    turret_offset,
                    sx,
                    sy,
                    lift_px,
                    depth,
                    turret_tint,

                    turret_light,
                    colour_word,
                    draw_state,
                    rules_obj.turret_anim_x,
                    rules_obj.turret_anim_y,
                    rules_obj.turret_anim_z_adjust,
                    &mut building_pieces,
                );
            }
        }

        if entity.category() == EntityCategory::Structure
            && let (ShpDraw::Member(objects), Some(parent)) = (&mut draw, parent)
        {
            objects.building(parent, building_pieces.drain(..));
        }
    }
}

fn embedded_shp_shadow_admitted(
    object: Option<&crate::rules::object_type::ObjectType>,
    entity: &crate::app::presentation::frame::ObjectRecord,
    displayed_height: Option<i32>,
    decision: crate::render::draw_state::DrawDecision,
) -> bool {
    matches!(decision.native_visual_state, 0 | 1)
        && !object.is_some_and(|object| object.no_shadow)
        && !(entity.category() == EntityCategory::Unit
            && object.is_some_and(crate::rules::object_type::ObjectType::visceroid))
        && (!matches!(
            entity.category(),
            EntityCategory::Unit | EntityCategory::Infantry
        ) || displayed_height.unwrap_or(entity.place.flight_height) == 0)
}

pub(crate) fn embedded_shp_shadow_piece(
    atlas: &crate::render::sprite_atlas::SpriteAtlas,
    object: Option<&crate::rules::object_type::ObjectType>,
    entity: &crate::app::presentation::frame::ObjectRecord,
    placement: Option<(i32, i32)>,
    body_key: &ShpSpriteKey,
    body_entry: &crate::render::sprite_atlas::ShpSpriteEntry,
    body_instance: SpriteInstance,
    decision: crate::render::draw_state::DrawDecision,
    policy: BlitPolicy,
) -> Option<ObjectPieceInstance> {
    if !embedded_shp_shadow_admitted(
        object,
        entity,
        placement.map(|(height, _)| height),
        decision,
    ) {
        return None;
    }
    let frame_count = atlas.object_shp_frame_count(&body_key.type_id)?;
    if body_key.frame >= frame_count / 2 {
        return None;
    }

    let anchor = [
        body_instance.position[0] - body_entry.offset_x,
        body_instance.position[1] - body_entry.offset_y - carried_shadow_raise(entity),
    ];
    let lift_px = placement.map_or_else(
        || crate::render::locomotor_visual::screen_lift_px(entity),
        |(_, lift)| lift,
    );
    shp_shadow_half(
        atlas,
        body_key,
        frame_count,
        body_instance,
        anchor,

        lifted_z_adjust(lift_px, -4),
        policy,
    )
}

fn shp_shadow_half(
    atlas: &crate::render::sprite_atlas::SpriteAtlas,
    body_key: &ShpSpriteKey,
    frame_count: u16,
    body_instance: SpriteInstance,
    anchor: [f32; 2],
    z_adjust: f32,
    policy: BlitPolicy,
) -> Option<ObjectPieceInstance> {
    let shadow_frame = body_key
        .frame
        .checked_add(frame_count / 2)
        .filter(|&frame| frame < frame_count)?;
    let shadow_entry = atlas.get(&ShpSpriteKey {
        frame: shadow_frame,
        ..body_key.clone()
    })?;
    let mut instance = body_instance;
    instance.position = [
        anchor[0] + shadow_entry.offset_x,
        anchor[1] + shadow_entry.offset_y,
    ];
    instance.size = shadow_entry.pixel_size;
    instance.uv_origin = shadow_entry.uv_origin;
    instance.uv_size = shadow_entry.uv_size;
    instance.source_palette = shadow_entry.source_palette;

    instance.draw_state = DrawState::default();
    instance.palette_light = instance
        .palette_light
        .with_brightness(1000)
        .with_colour_word(0);
    instance.alpha = 1.0;
    instance.z_adjust = z_adjust;
    instance.z_gradient = pack_z_gradient(ZGradient::Flat, false);
    instance.zshape_origin = [0.0, 0.0];
    Some(ObjectPieceInstance {
        render_z: policy.render_z,
        target: ObjectTexture::SpriteAtlasEdit(
            shadow_entry.page as usize,
            crate::render::terrain_draw::TerrainPiece::Shadow,
        ),
        instance,
    })
}

fn ares_shp_unit_shadow_admitted(
    object: Option<&crate::rules::object_type::ObjectType>,
    entity: &crate::app::presentation::frame::ObjectRecord,
    decision: crate::render::draw_state::DrawDecision,
) -> bool {
    matches!(decision.native_visual_state, 0 | 1)
        && entity.cloak.as_ref().is_none_or(|cloak| cloak.state() == 0)
        && !object.is_some_and(|object| object.underwater || object.visceroid())
}

fn ares_shp_unit_shadow_piece(
    atlas: &crate::render::sprite_atlas::SpriteAtlas,
    world: super::foot_depth::DepthWorld<'_>,
    entity: &crate::app::presentation::frame::ObjectRecord,
    placement: Option<&ShpPlacement>,
    body_key: &ShpSpriteKey,
    body_point: [f32; 2],
    body_instance: SpriteInstance,
    policy: BlitPolicy,
) -> Option<ObjectPieceInstance> {
    let terrain = world.runtime?.view().resolved_terrain()?;
    let xyz = placement.map_or(
        [
            entity.hud.location.x,
            entity.hud.location.y,
            entity.place.world_z_leptons,
        ],
        |p| p.coord,
    );
    let fly = entity.locomotor.as_ref().is_some_and(|locomotor| {
        locomotor.active_kind() == crate::rules::locomotor_type::LocomotorKind::Fly
    });
    let point_y =
        crate::render::unit_shadow::shadow_point_y(xyz, entity.on_bridge(), fly, |coord| {
            super::foot_depth::depth_cell(terrain, None, None, coord)
        })?;
    shp_shadow_half(
        atlas,
        body_key,
        atlas.object_shp_frame_count(&body_key.type_id)?,
        body_instance,
        [
            body_point[0],
            placement.map_or(body_point[1], |p| p.shadow_body_y) + point_y as f32
                - carried_shadow_raise(entity),
        ],
        super::foot_depth::unit_z_adjust_in(world, entity, true, placement.map(|p| p.coord))
            .wrapping_sub(2) as f32,
        policy,
    )
}

fn shp_unit_composite(
    world: super::foot_depth::DepthWorld<'_>,
    entity: &crate::app::presentation::frame::ObjectRecord,
    coord: Option<[i32; 3]>,
    parts: [Option<&mut SpriteInstance>; 2],
) {
    let top = parts
        .iter()
        .flatten()
        .map(|part| part.position[1])
        .fold(f32::INFINITY, f32::min);
    let bottom = parts
        .iter()
        .flatten()
        .map(|part| part.position[1] + part.size[1])
        .fold(f32::NEG_INFINITY, f32::max);
    let z_adjust = super::foot_depth::unit_z_adjust_in(world, entity, true, coord) as f32;
    let z_gradient = native_z::pack_voxel_z_gradient(
        ZGradient::Vertical,
        super::foot_depth::unit_bridge_split_in(world, entity, true, coord),
    );
    for part in parts.into_iter().flatten() {
        part.z_adjust = z_adjust;
        part.z_gradient = z_gradient;
        part.zshape_origin = [top, bottom - top];
    }
}

fn stock_turreted_shp_shadow_piece(
    atlas: &crate::render::sprite_atlas::SpriteAtlas,
    world: super::foot_depth::DepthWorld<'_>,
    entity: &crate::app::presentation::frame::ObjectRecord,
    placement: Option<&ShpPlacement>,
    body_key: &ShpSpriteKey,
    body_point: [f32; 2],
    body_instance: SpriteInstance,
    policy: BlitPolicy,
) -> Option<ObjectPieceInstance> {
    shp_shadow_half(
        atlas,
        body_key,
        atlas.object_shp_frame_count(&body_key.type_id)?,
        body_instance,
        [body_point[0], body_point[1] - carried_shadow_raise(entity)],
        super::foot_depth::unit_z_adjust_in(world, entity, true, placement.map(|p| p.coord))
            .wrapping_sub(2) as f32,
        policy,
    )
}

fn carried_shadow_raise(entity: &crate::app::presentation::frame::ObjectRecord) -> f32 {
    if entity.on_carryall {
        super::units::CARRIED_DROP_PIXELS
    } else {
        0.0
    }
}

fn infantry_air_shadow_piece(
    atlas: &crate::render::sprite_atlas::SpriteAtlas,
    entity: &crate::app::presentation::frame::ObjectRecord,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
    placement: Option<&ShpPlacement>,
    body_point: [f32; 2],
    depth: f32,
) -> Option<ObjectPieceInstance> {
    use crate::map::bridge_facts::{BRIDGE_FLAG_DIRECTION_ZERO, BRIDGE_FLAG_STRUCTURAL};
    use crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS;
    use crate::util::native_x87::adjust_for_z_standard;
    let mut height = placement.map_or(entity.place.flight_height, |p| p.height);
    let location_z = placement.map_or(entity.place.world_z_leptons_off_map, |p| p.coord[2]);
    if let Some(cells) = cells {
        let [x, y] = placement.map_or([entity.hud.location.x, entity.hud.location.y], |p| {
            [p.coord[0], p.coord[1]]
        });
        let cell = cells.lookup_world(x, y);
        let flags = cells.flags(cell);
        let deck_lift = if let Some(deck) =
            crate::sim::movement::ground_pose::corrected_deck_z(cells.terrain(), cell)
        {
            if entity.on_bridge() {
                0
            } else {
                deck.wrapping_sub(location_z.wrapping_sub(height))
            }
        } else {
            BRIDGE_DECK_HEIGHT_LEPTONS
        };
        if flags & BRIDGE_FLAG_STRUCTURAL != 0 && height >= deck_lift {
            let direction = if flags & BRIDGE_FLAG_DIRECTION_ZERO != 0 {
                0
            } else {
                6
            };
            let (dx, dy) = crate::util::direction::DIRECTION_DELTAS[direction];
            let (cx, cy) = cells.coord(cell);
            let neighbour = cells.lookup((cx.wrapping_add(dx as i16), cy.wrapping_add(dy as i16)));
            if cells.flags(neighbour) & BRIDGE_FLAG_STRUCTURAL != 0 {
                height = height.wrapping_sub(deck_lift);
            }
        }
    }
    if height <= 0 {
        return None;
    }
    let entry = atlas.infantry_air_shadow()?;
    Some(ObjectPieceInstance {
        target: ObjectTexture::SpriteAtlasEdit(
            entry.page as usize,
            crate::render::terrain_draw::TerrainPiece::Shadow,
        ),
        render_z: crate::render::tactical_draw_plan::RenderZPolicy::ReadOnly,
        instance: SpriteInstance {
            position: [
                body_point[0] + entry.offset_x,
                placement.map_or(body_point[1], |p| p.shadow_body_y)
                    + adjust_for_z_standard(height) as f32
                    + entry.offset_y,
            ],
            size: entry.pixel_size,
            uv_origin: entry.uv_origin,
            uv_size: entry.uv_size,
            source_palette: entry.source_palette,
            depth,
            tint: crate::map::lighting::DEFAULT_TINT,
            palette_light: crate::render::palette_light::PaletteLight::plain(53, 1000),
            alpha: 1.0,
            z_adjust: (-5i32).wrapping_sub(adjust_for_z_standard(location_z.wrapping_sub(height)))
                as f32,
            z_gradient: pack_z_gradient(ZGradient::Flat, false),
            ..Default::default()
        },
    })
}

fn building_voxel_turret_visible(
    entity: &crate::app::presentation::frame::ObjectRecord,
    artillary: bool,
) -> bool {
    use crate::sim::mission::MissionType;
    let current = entity.mission.current().known();
    let queued = entity.mission.queued().known();
    let stage = entity.construction_stage_value();
    let [start, count, _] = entity.building_construction_control();
    let constructing =
        current == Some(MissionType::Construction) || queued == Some(MissionType::Construction);
    artillary
        || !(constructing && stage < start.wrapping_add(count).wrapping_sub(1)
            || current == Some(MissionType::Selling) && stage > 0)
}

pub(super) fn building_gun_frames(
    frame_counter: i32,
    turret: Option<u32>,
    barrel: Option<u32>,
) -> [u32; 2] {
    let frame =
        |count: Option<u32>| count.map_or(0, |count| (frame_counter % count.max(1) as i32) as u32);
    [
        frame(turret),
        if turret.is_some() { 0 } else { frame(barrel) },
    ]
}

fn emit_building_turret_vxl(
    unit_atlas: &crate::render::unit_atlas::UnitAtlas,
    voxel_images: &mut crate::render::voxel_image_cache::VoxelImageCache,
    depth_tested_images: Option<&super::units::DepthTestedImages<'_>>,
    drawer: super::units::VoxelDrawer,
    type_id: &str,
    turret_facing: u16,
    barrel_elevation: u16,
    frame_counter: i32,
    (recoil, recoil_active): ([f32; 2], bool),
    turret_offset: i32,
    building_sx: f32,
    building_sy: f32,
    lift_px: i32,
    building_depth: f32,
    tint: [f32; 3],
    palette_light: crate::render::palette_light::PaletteLight,
    colour_word: u16,
    draw_state: DrawState,
    anim_x: i32,
    anim_y: i32,
    anim_z_adjust: i32,
    pieces: &mut Vec<PlannedBuildingPieceInstance>,
) {
    let frame_count = |layer| {
        unit_atlas
            .frame_counts
            .get(&(type_id.into(), layer, 0))
            .copied()
    };
    let turret_frames = frame_count(VxlLayer::Turret);
    let barrel_frames = frame_count(VxlLayer::Barrel);
    let has_turret = turret_frames.is_some();
    let [turret_frame, barrel_frame] =
        building_gun_frames(frame_counter, turret_frames, barrel_frames);
    let turret_key = UnitSpriteKey {
        type_id: type_id.into(),
        turret_index: 0,
        facing: canonical_turret_facing(turret_facing),
        layer: VxlLayer::Turret,
        frame: turret_frame,
        slope_type: 0,
        barrel_pitch: 0,
    };
    let mut barrel_key = UnitSpriteKey {
        layer: VxlLayer::Barrel,
        frame: barrel_frame,
        ..turret_key.clone()
    };

    use crate::render::voxel_image_cache::{VoxelCache, VoxelImageKey};
    let gun_image = |cache| {
        (!(has_turret && recoil_active)).then(|| {
            let mut sprite = if has_turret { &turret_key } else { &barrel_key }.clone();
            sprite.frame &= 0xff;
            VoxelImageKey::new(cache, sprite)
        })
    };
    let turret_image = gun_image(VoxelCache::Turret);
    let barrel_image = gun_image(VoxelCache::Barrel);
    let pitch = crate::render::vxl_raster::voxel_facing_step_u16(barrel_elevation) as i8 - 8;
    barrel_key.barrel_pitch = barrel_image
        .as_ref()
        .filter(|_| !drawer.disable_voxel_cache)
        .and_then(|image| voxel_images.hit(image))
        .map_or(pitch, |stored| stored.barrel_pitch);
    let offsets = if has_turret {
        crate::render::vxl_raster::building_gun_screen_offsets(
            turret_offset,
            turret_key.facing,
            barrel_key.barrel_pitch,
            recoil,
        )
    } else {
        [[0.0; 2]; 2]
    };
    for (key, image, [ox, oy]) in super::units::native_turret_barrel_order(
        turret_facing,
        (&turret_key, turret_image, offsets[0]),
        (&barrel_key, barrel_image, offsets[1]),
    ) {
        let Some((entry, source)) = super::units::cached_part_entry(
            voxel_images,
            unit_atlas,
            depth_tested_images,
            drawer,
            image,
            key,
        ) else {
            continue;
        };

        let tx = building_sx + anim_x as f32 + entry.offset_x + ox;
        let ty = building_sy + anim_y as f32 + entry.offset_y + oy;

        let policy = BlitPolicy::z_read(SpriteEncoding::Voxel);
        pieces.push(PlannedBuildingPieceInstance {
            kind: BuildingPieceKind::PoweredOrActiveOverlay,
            z_bias: 0,
            policy,
            target: source.target(),
            instance: SpriteInstance {
                position: [tx, ty],
                size: entry.pixel_size,
                uv_origin: entry.uv_origin,
                uv_size: entry.uv_size,
                depth: building_depth,
                tint,

                palette_light: palette_light.with_colour_word(if policy.ors_colour_word(true) {
                    colour_word
                } else {
                    0
                }),
                alpha: 1.0,
                draw_state,

                z_adjust: lifted_z_adjust(lift_px, anim_z_adjust),
                z_gradient: pack_z_gradient(ZGradient::Vertical, false),
                ..Default::default()
            },
        });
    }
}

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "building_turret_visibility_tests.rs"]
mod building_turret_visibility_tests;
#[cfg(all(test, tests_app_presentation_instances))]
#[path = "building_voxel_tests.rs"]
mod building_voxel_tests;

struct FactoryUnloadArt<'a> {

    body: Option<(&'a str, i32)>,

    under_door: Option<&'a str>,

    palette: crate::render::sprite_atlas::ShpPaletteContext,
}

fn factory_unload_art<'a>(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    entity: &crate::app::presentation::frame::ObjectRecord,
    art: &'a crate::rules::art_data::ArtEntry,
) -> Option<FactoryUnloadArt<'a>> {

    let unloading =
        entity.mission.effective().known() == Some(crate::sim::mission::MissionType::Unload);
    if !unloading {
        return None;
    }

    let live_roof = entity
        .place
        .contact0
        .as_ref()
        .and_then(|product| sim.interner().object_type(product.type_ref, rules))
        .is_some_and(|object| object.jumpjet || object.balloon_hover);
    let roof = entity
        .place
        .structure
        .and_then(|art| art.factory_unload_roof)
        .unwrap_or(live_roof);
    let door = &art.factory_door;
    let (body, under_door) = if roof {
        (
            door.roof_deploying.as_deref().map(|name| (name, -40)),
            door.under_roof_door.as_deref(),
        )
    } else {
        (
            door.deploying.as_deref().map(|name| (name, -20)),
            door.under_door.as_deref(),
        )
    };
    Some(FactoryUnloadArt {
        body,
        under_door,
        palette: building_art_palette_context(art),
    })
}

fn emit_factory_under_door(
    pieces: &mut Vec<PlannedBuildingPieceInstance>,
    atlas: &crate::render::sprite_atlas::SpriteAtlas,
    rules: &crate::rules::ruleset::RuleSet,
    object: Option<&crate::rules::object_type::ObjectType>,
    entity: &crate::app::presentation::frame::ObjectRecord,
    mut key: ShpSpriteKey,
    [screen_x, screen_y]: [f32; 2],
    lift_px: i32,
    building_depth: f32,
    tint: [f32; 3],
    palette_light: crate::render::palette_light::PaletteLight,
    colour_word: u16,
    draw_state: DrawState,
    decision: crate::render::draw_state::DrawDecision,
) {
    key.frame = u16::from(object.is_some_and(|object| {
        crate::sim::building_art::requested_damage_state(
            entity.health,
            object.strength,
            rules.general.condition_yellow,
        )
    }));
    let Some(entry) = atlas.get(&key) else {
        return;
    };
    let policy = BlitPolicy::opaque(SpriteEncoding::Plain);
    let instance = SpriteInstance {
        position: [screen_x + entry.offset_x, screen_y + entry.offset_y],
        size: entry.pixel_size,
        uv_origin: entry.uv_origin,
        uv_size: entry.uv_size,
        source_palette: entry.source_palette,
        depth: building_depth,
        tint,
        palette_light: palette_light.with_colour_word(if policy.ors_colour_word(entry.extended) {
            colour_word
        } else {
            0
        }),
        alpha: 1.0,
        draw_state,
        z_adjust: lifted_z_adjust(lift_px, SHP_DRAW_Z_ADJUST_PX),
        z_gradient: pack_z_gradient(ZGradient::Flat, false),
        ..Default::default()
    };
    pieces.push(PlannedBuildingPieceInstance {
        kind: BuildingPieceKind::UnderDoor,
        z_bias: 0,
        policy,
        target: ObjectTexture::ShpPage(entry.page as usize),
        instance,
    });
    if let Some(shadow) = embedded_shp_shadow_piece(
        atlas, object, entity, None, &key, entry, instance, decision, policy,
    ) {
        pieces.push(PlannedBuildingPieceInstance {
            kind: BuildingPieceKind::UnderDoor,
            z_bias: 0,
            policy,
            target: shadow.target,
            instance: shadow.instance,
        });
    }
}

struct BibDraw<'a> {
    entity: &'a crate::app::presentation::frame::ObjectRecord,
    decision: crate::render::draw_state::DrawDecision,

    frame: u16,
}

fn emit_building_bib(
    pieces: &mut Vec<PlannedBuildingPieceInstance>,
    atlas: &crate::render::sprite_atlas::SpriteAtlas,
    object: Option<&crate::rules::object_type::ObjectType>,
    art_entry: Option<&crate::rules::art_data::ArtEntry>,
    draw: BibDraw<'_>,
    house_color: HouseColorIndex,
    screen_x: f32,
    screen_y: f32,
    lift_px: i32,
    building_depth: f32,
    tint: [f32; 3],
    palette_light: crate::render::palette_light::PaletteLight,
    colour_word: u16,
    draw_state: DrawState,
) {
    let Some(art_entry) = art_entry else {
        return;
    };
    let bib_name: &str = match art_entry.bib_shape.as_deref() {
        Some(name) => name,
        None => return,
    };
    let bib_key: ShpSpriteKey = ShpSpriteKey {
        palette_context: building_art_palette_context(art_entry),
        type_id: bib_name.to_uppercase_smolstr(),
        facing: 0,
        frame: draw.frame,
        house_color,
    };
    let Some(bib_entry) = atlas.get(&bib_key) else {
        return;
    };
    let bx: f32 = screen_x + bib_entry.offset_x;
    let by: f32 = screen_y + bib_entry.offset_y;

    let policy = BlitPolicy::opaque(SpriteEncoding::Plain);
    let instance = SpriteInstance {
        position: [bx, by],
        size: bib_entry.pixel_size,
        uv_origin: bib_entry.uv_origin,
        uv_size: bib_entry.uv_size,
        source_palette: bib_entry.source_palette,
        depth: building_depth,
        tint,
        palette_light: palette_light.with_colour_word(
            if policy.ors_colour_word(bib_entry.extended) {
                colour_word
            } else {
                0
            },
        ),
        alpha: 1.0,
        draw_state,
        z_adjust: lifted_z_adjust(lift_px, SHP_DRAW_Z_ADJUST_PX - 1),
        z_gradient: pack_z_gradient(ZGradient::Flat, false),
        ..Default::default()
    };
    pieces.push(PlannedBuildingPieceInstance {
        kind: BuildingPieceKind::Bib,
        z_bias: 0,
        policy,
        target: ObjectTexture::ShpPage(bib_entry.page as usize),
        instance,
    });
    if let Some(shadow) = embedded_shp_shadow_piece(
        atlas,
        object,
        draw.entity,
        None,
        &bib_key,
        bib_entry,
        instance,
        draw.decision,
        policy,
    ) {
        pieces.push(PlannedBuildingPieceInstance {
            kind: BuildingPieceKind::BibShadow,
            z_bias: 0,
            policy,
            target: shadow.target,
            instance: shadow.instance,
        });
    }
}

pub(super) const BUILDING_SLOT_WINDOW_SLACK: f32 = 768.0;

fn building_slot_window(
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    admission: super::helpers::TacticalAdmission,
) -> crate::render::cell_window::CellWindow {
    let slack = BUILDING_SLOT_WINDOW_SLACK;
    let ([left, top], [width, height]) = (admission.corner, admission.size);
    crate::render::cell_window::CellWindow::covering(
        crate::render::cell_window::AnchorBounds {
            left: left - 360.0 - slack,
            top: top - 180.0 - slack,
            right: left + width + 360.0 + slack,
            bottom: top + height + 180.0 + slack,
        },
        terrain.map_or_else(Default::default, |terrain| terrain.level_span()),
    )
}

pub(crate) fn build_building_anim_instances(
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    admission: super::helpers::TacticalAdmission,
    objects: &mut PlannedObjects,
    order: &NativeDisplayOrder,
) {
    let (Some(runtime), Some(atlas), Some(rules)) = (
        match_state.sim_runtime.presentation(),
        match_state.match_presentation.sprite_atlas.as_ref(),
        crate::app::state::active_rules(frontend, match_state),
    ) else {
        return;
    };
    let sim = &runtime.simulation;
    let Some(frame) = match_state.sim_runtime.frame() else {
        return;
    };
    let grid = match_state.match_presentation.lighting.grid();
    let local_owner = crate::app::input::commands::preferred_local_owner_name(match_state);
    let local_owner_id = local_owner
        .as_deref()
        .and_then(|name| sim.interner().get(name));
    let cells = sim
        .resolved_terrain()
        .map(crate::map::resolved_terrain::NativeCellQuery::isolated);
    let shrouded = |cell| {
        !match_state.sandbox_full_visibility
            && local_owner_id
                .zip(cells.as_ref())
                .is_some_and(|(viewer, cells)| {
                    crate::sim::vision::cell_is_shrouded(sim.fog(), cells, viewer, cell)
                })
    };
    let axis = depth_axis(&match_state.match_presentation);
    let zoom = match_state.input.zoom_level;
    let viewport = [
        match_state.input.camera_x,
        match_state.input.camera_y,
        renderer.render_width(&frontend.screen) as f32 / zoom,
        renderer.render_height(&frontend.screen) as f32 / zoom,
    ];
    let admitted_slots = |building| admitted_slot_anims(sim, frame, building, admission);

    let slot_window = building_slot_window(sim.resolved_terrain(), admission);
    let mut anim_types = super::overlays::AnimTypeArts::new(rules, atlas);
    for building in frame.structures() {
        if !slot_window.contains(building.position.rx(), building.position.ry()) {
            debug_assert!(
                admitted_slots(building).iter().all(Option::is_none),
                "the slot window left out a building with a slot Anim in view"
            );
            continue;
        }
        let slot_anims = admitted_slots(building);
        if slot_anims.iter().all(Option::is_none) {
            continue;
        }
        let owner = sim.interner().resolve(building.owner());
        let house_color = match_state
            .match_presentation
            .effective_house_color_map()
            .get(owner)
            .copied()
            .unwrap_or(crate::rules::house_colors::NO_REMAP);
        let mut observer = building.seen.observer;
        observer.drawn_voxel = Some(false);

        let material = DrawState::for_building_slot_anims(
            building,
            sim.session().binary_frame(),
            super::units::house_color_to_remap_row(house_color),
            observer,
        );

        if !material.visible {
            continue;
        }
        let draw_state = material.state;
        let fade_ramp = crate::render::draw_state::building_slot_anim_ramp(
            building,
            material.native_visual_state,
        );
        let cell = (building.position.rx(), building.position.ry());
        let tint = grid.building_body_tint_at(cell);
        let extra_light = crate::app::presentation::lighting::body_extra_light(
            building,
            rules,
            sim,
            cells.as_ref(),
        );
        let selected_palette =
            crate::app::presentation::lighting::body_palette_light(grid, cell, extra_light);
        emit_building_anims(
            objects,
            order,
            atlas,
            rules.art(),
            Some(rules),
            sim.interner().resolve(building.type_ref()),
            house_color,
            tint,
            selected_palette,
            grid,
            cell,
            sim,
            frame,
            local_owner_id,
            building,
            &slot_anims,
            &mut anim_types,
            &|id| {
                anim_colour_word(
                    frontend,
                    match_state,
                    sim,
                    frame,
                    cells.as_ref(),
                    &shrouded,
                    id,
                )
            },
            axis.origin_y,
            axis.world_height,
            viewport,
            draw_state,
            fade_ramp,
            match_state.match_presentation.in_game_options.detail_level as i32,
        );
    }
}

fn building_zshape_point_move(
    entity: &crate::app::presentation::frame::ObjectRecord,
    art: Option<&crate::rules::art_data::ArtEntry>,
) -> (i32, i32) {
    if entity.building_up() || entity.building_down() {
        (0, 0)
    } else {
        art.map_or((0, 0), |art| art.z_shape_point_move)
    }
}

fn slot_anims_hidden_by_sale(building: &crate::app::presentation::frame::ObjectRecord) -> bool {
    building.building_down() && building.in_construction_bstate()
}

fn admitted_slot_anims<'a>(
    sim: &'a crate::sim::world::Simulation,
    frame: &crate::app::presentation::frame::PresentationFrame,
    building: &crate::app::presentation::frame::ObjectRecord,
    admission: super::helpers::TacticalAdmission,
) -> [Option<&'a crate::sim::anim_class::AnimObject>; 21] {
    if slot_anims_hidden_by_sale(building) {
        return [None; 21];
    }
    building.building_art.anim_slots().map(|slot| {
        slot.and_then(|anim| super::overlays::admitted_slot_anim(sim, frame, anim, admission))
    })
}

#[cfg(test)]
fn every_slot_anim<'a>(
    sim: &'a crate::sim::world::Simulation,
    building: &crate::app::presentation::frame::ObjectRecord,
) -> [Option<&'a crate::sim::anim_class::AnimObject>; 21] {
    building
        .building_art
        .anim_slots()
        .map(|slot| slot.and_then(|anim| sim.anim(anim)))
}

fn emit_building_anims(
    objects: &mut PlannedObjects,
    order: &NativeDisplayOrder,
    atlas: &crate::render::sprite_atlas::SpriteAtlas,
    art_reg: &crate::rules::art_data::ArtRegistry,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    building_type: &str,
    house_color: HouseColorIndex,
    tint: [f32; 3],
    attached_palette: crate::render::palette_light::PaletteLight,
    light_grid: &crate::map::lighting::CellLightGrid,
    cell: (u16, u16),
    sim: &crate::sim::world::Simulation,
    presented: &crate::app::presentation::frame::PresentationFrame,
    local_owner_id: Option<crate::sim::intern::InternedId>,
    building: &crate::app::presentation::frame::ObjectRecord,
    slot_anims: &[Option<&crate::sim::anim_class::AnimObject>; 21],
    anim_types: &mut super::overlays::AnimTypeArts<'_>,
    anim_word: &dyn Fn(u64) -> u16,
    origin_y: f32,
    world_height: f32,
    viewport: [f32; 4],
    draw_state: DrawState,
    fade_ramp: u8,
    detail_level: i32,
) {
    let rules_image: &str =
        super::units::drawn_model_object(building, building_type, sim.interner(), rules)
            .map_or(building_type, |o| o.image.as_str());
    let art_entry = match art_reg.resolve_metadata_entry(building_type, rules_image) {
        Some(e) => e,
        None => return,
    };

    for slot in art_entry
        .building_anims
        .iter()
        .map(|anim| anim.native_slot)
        .chain(std::iter::once(9))
    {
        let slot = usize::from(slot);
        let (Some(anim_id), Some(instance)) =
            (building.building_art.anim_slots()[slot], slot_anims[slot])
        else {
            continue;
        };
        let Some(parent) = order.object_draw(anim_id, SpriteEncoding::Plain) else {
            continue;
        };

        if instance.hidden_for(local_owner_id) {
            continue;
        }
        let anim_name = sim.interner().resolve(instance.type_id());
        let art = anim_types.of(instance.type_id(), anim_name);
        let Some(runtime_config) = art.config else {
            continue;
        };
        if !runtime_config.art_body_read && runtime_config.raw_shp_frame_count.is_none() {
            continue;
        }

        let draw_runtime = crate::sim::anim_class::AnimDrawRuntime {
            translucency_ramp: fade_ramp,
            ..instance.draw_runtime()
        };
        let Some(flags) = super::overlays::anim_instance_flags(
            Some(runtime_config),
            instance.draw_flags(),
            instance.runtime().current_frame,
            i32::from(art.frame_count.unwrap_or(0)),
            detail_level,
            draw_runtime,
        ) else {
            continue;
        };
        let alpha = crate::rules::art_data::anim_translucency_source_alpha(flags);

        let Ok(frame) = u16::try_from(
            instance
                .runtime()
                .current_frame
                .wrapping_add(runtime_config.start),
        ) else {
            continue;
        };
        let context =
            crate::render::sprite_atlas::attached_anim_palette_context(Some(runtime_config));
        let anim_key: ShpSpriteKey = ShpSpriteKey {
            palette_context: context,
            type_id: anim_name.into(),
            facing: 0,
            frame,
            house_color: if context == crate::render::sprite_atlas::ShpPaletteContext::GlobalAnim {
                HouseColorIndex(0)
            } else {
                house_color
            },
        };
        let anim_entry = atlas.get(&anim_key);

        let Some(coord) = presented.anim_coord(anim_id) else {
            continue;
        };
        let (screen_x, mut screen_y, _, _, _, mut lift_px) =
            super::overlays::anim_world_render_coords(coord);
        let correction = crate::render::locomotor_visual::building_terrain_correction(i32::from(
            building.position.z() as i8,
        ));
        screen_y -= correction as f32;
        lift_px += correction;

        let z_adjust_px = instance.z_adjust() + ANIM_DRAW_DEPTH_BIAS_PX;
        let anim_depth = apply_shape_z_adjust(
            compute_sprite_depth_params_lifted(origin_y, world_height, screen_y, lift_px),
            z_adjust_px,
            world_height,
        );

        let config = Some(runtime_config);

        let (anim_tint, palette_light) = if config.is_none_or(|c| c.should_use_cell_drawer) {
            if config.is_some_and(|c| c.use_normal_light) {
                (tint, attached_palette.with_brightness(1000))
            } else {
                crate::app::presentation::lighting::building_anim_light(
                    building,
                    tint,
                    attached_palette,
                    sim,
                    rules,
                )
            }
        } else {
            (
                tint,
                crate::app::presentation::lighting::anim_palette_light(
                    light_grid,
                    cell,
                    config,
                    false,
                    instance.remap().as_ref(),
                    1000,
                ),
            )
        };

        let policy = BlitPolicy::z_read(SpriteEncoding::Plain);

        let custom_word = rules.map_or(0, |rules| {
            crate::app::presentation::lighting::custom_tint(building, sim, rules).0
        });
        let palette_light = palette_light.with_colour_word(anim_word(anim_id) | custom_word);

        let (alpha, draw_state) = if flags & 6 != 0
            && anim_entry.is_some_and(|entry| {
                crate::render::sprite_atlas::source_palette_indexed(entry.source_palette)
            })
            && palette_light.rows() != 0
            && draw_state
                == (DrawState {
                    remap_row: draw_state.remap_row,
                    ..DrawState::default()
                }) {
            (
                1.0,
                DrawState::from_native_selector(draw_state.remap_row, (flags & 6) as u8),
            )
        } else {
            (alpha, draw_state)
        };
        objects.object_with(parent, |pieces| {
            super::anim_draw::anim_draw_pieces(
                atlas,
                super::anim_draw::AnimDrawInput {
                    key: &anim_key,
                    entry: anim_entry,
                    point: [screen_x, screen_y],
                    config,
                    flags,
                    lift_px,
                    axis: crate::render::batch::DepthAxis {
                        origin_y,
                        world_height,
                    },
                    viewport,
                    legacy_policy: policy.render_z,
                    bounce_drop_px: super::anim_draw::anim_bounce_drop_px(
                        sim,
                        instance,
                        [coord.x, coord.y, coord.z],
                    ),
                    body: SpriteInstance {
                        depth: anim_depth,
                        tint: anim_tint,
                        palette_light,
                        alpha,
                        draw_state,

                        z_adjust: lifted_z_adjust(
                            lift_px,
                            z_adjust_px + runtime_config.y_draw_offset,
                        ),
                        z_gradient: pack_z_gradient(ZGradient::Vertical, false),
                        ..Default::default()
                    },
                },
                pieces,
            )
        });
    }
}

fn anim_colour_word(
    frontend: &FrontendState,
    match_state: &MatchState,
    sim: &crate::sim::world::Simulation,
    frame: &crate::app::presentation::frame::PresentationFrame,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
    shrouded: &impl Fn((u16, u16)) -> bool,
    anim: u64,
) -> u16 {
    let (Some(rules), Some(cells), Some(coord)) = (
        crate::app::state::active_rules(frontend, match_state),
        cells,
        frame.anim_coord(anim),
    ) else {
        return 0;
    };
    if !sim
        .anim(anim)
        .is_some_and(|object| object.is_building_anim())
    {
        return 0;
    }
    let cell = cells.lookup_world(coord.x, coord.y);
    if matches!(cell, crate::map::cell_index::NativeCellIdentity::Dummy) {
        return 0;
    }
    let (x, y) = cells.coord(cell);
    let cell = (x as u16, y as u16);
    sim.occupancy()
        .first_building_on_layer(
            cell.0,
            cell.1,
            crate::sim::movement::locomotor::MovementLayer::Ground,
        )
        .and_then(|id| frame.object(id))
        .map_or(0, |building| {
            crate::app::presentation::lighting::shp_colour_word(building, sim, rules, || {
                shrouded(cell)
            })
        })
}

fn emit_unit_terrain_body(
    input: &ShpInputs<'_>,
    entity: &crate::app::presentation::frame::ObjectRecord,
    type_id: &str,
    frame: u16,
    point: [f32; 2],
    placement: Option<&ShpPlacement>,
    decision: crate::render::draw_state::DrawDecision,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
    order: &NativeDisplayOrder,
    output: &mut PlannedObjects,
) {
    use crate::render::terrain_draw::TerrainPiece;
    let draw_state = decision.state;
    let Some(atlas) = input.overlay_atlas else {
        return;
    };

    let (body, shadow) = atlas.terrain_pieces(type_id, i32::from(frame));
    let Some(anchor) = body.or(shadow) else {
        return;
    };
    let Some(parent) = order.object_draw(entity.stable_id(), SpriteEncoding::Plain) else {
        return;
    };
    let runtime = input.runtime;
    let sim = &runtime.simulation;
    let grid = input.lighting;
    let Some(cells) = cells else { return };
    let coord = placement.map(|p| p.coord);
    let [x, y, z] = coord.unwrap_or([
        entity.hud.location.x,
        entity.hud.location.y,
        entity.place.world_z_leptons_off_map,
    ]);
    let physical = crate::sim::components::DriveCoord { x, y, z };
    let cell = cells.coord(crate::sim::movement::ground_pose::query_object_cell(
        cells, physical,
    ));
    let cell = (cell.0 as u16, cell.1 as u16);

    let palette_light = crate::render::palette_light::PaletteLight::cell(grid, cell, false);
    let tint = grid.terrain_object_tint_for_type(cell, false);
    let (tint, palette_light) = crate::app::presentation::lighting::techno_effect_light(
        entity,
        tint,
        palette_light,
        sim,
        Some(&runtime.resources.rules),
        crate::app::presentation::lighting::TechnoDraw::Shape,
    );
    let depth = compute_sprite_depth_params(
        input.axis.origin_y,
        input.axis.world_height,
        ground_sort_row(entity, point[1] + anchor.offset_y + anchor.pixel_size[1])
            + placement.map_or(0.0, |p| p.sort_lift_offset),
        entity.position.z(),
    );
    let world = super::foot_depth::DepthWorld {
        runtime: Some(runtime),
        frame: Some(input.frame),
    };
    let bridge_fudge = super::foot_depth::shp_unit_bridge_fudge(world, entity, coord);
    let body_z = super::foot_depth::shp_z_adjust(world, entity, coord)
        - if bridge_fudge { 16.0 } else { 0.0 };
    let shadow_z = lifted_z_adjust(
        placement.map_or_else(
            || crate::render::locomotor_visual::screen_lift_px(entity),
            |p| p.lift_px,
        ),
        -4,
    );
    let shadow_admitted = embedded_shp_shadow_admitted(
        sim.interner()
            .object_type(entity.type_ref(), &runtime.resources.rules),
        entity,
        placement.map(|p| p.height),
        decision,
    );
    let pieces = [
        (
            TerrainPiece::Body,
            body,
            body_z,
            if bridge_fudge {
                ZGradient::Flat
            } else {
                ZGradient::Vertical
            },
            draw_state,
        ),

        (
            TerrainPiece::Shadow,
            shadow,
            shadow_z,
            ZGradient::Flat,
            DrawState::default(),
        ),
    ]
    .map(|(piece, sprite, z_adjust, gradient, material)| {
        let sprite = sprite.filter(|_| piece != TerrainPiece::Shadow || shadow_admitted)?;
        Some(ObjectPieceInstance {
            target: ObjectTexture::TerrainShp(piece),
            render_z: parent.policy.render_z,
            instance: SpriteInstance {
                position: [point[0] + sprite.offset_x, point[1] + sprite.offset_y],
                size: sprite.pixel_size,
                uv_origin: sprite.uv_origin,
                uv_size: sprite.uv_size,
                depth,
                tint,
                palette_light: if piece == TerrainPiece::Shadow {
                    palette_light.with_brightness(1000)
                } else {
                    palette_light
                },
                alpha: 1.0,
                draw_state: material,
                z_adjust,
                z_gradient: pack_z_gradient(gradient, false)
                    | native_z::shp_frame_flag(sprite.extended),
                ..Default::default()
            },
        })
    });
    input.record_shape(
        entity,
        placement,
        point,
        entity.shp_body_facing,
        frame,
        pieces[0].as_ref().map(|p| &p.instance),
        pieces.iter().flatten(),
    );
    output.object(parent, pieces.into_iter().flatten());
}

pub(crate) fn resolve_object_shp_frame(
    frontend: &FrontendState,
    match_state: &MatchState,
    type_id: &str,
    entity: &crate::app::presentation::frame::ObjectRecord,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> Option<u16> {

    let facing = entity.pose.body;
    resolve_object_shp_frame_with_facing(
        match_state.sim_runtime.presentation(),
        crate::app::state::active_rules(frontend, match_state),
        type_id,
        entity,
        facing,
        cells,
    )
    .map(|(frame, _)| frame)
}

struct ShpUnitLayout<'r> {

    layout: &'r crate::rules::animation_sequence::SequenceSet,

    actual: &'r crate::rules::animation_sequence::SequenceSet,

    actual_art: Option<&'r crate::rules::shp_vehicle_sequence::UnitShpReadState>,
    ares: bool,

    limpet_drone: bool,
}

impl<'r> ShpUnitLayout<'r> {
    fn of(
        actual: &'r crate::rules::animation_sequence::SequenceSet,
        rules: Option<&'r crate::rules::ruleset::RuleSet>,
        interner: Option<&crate::sim::intern::StringInterner>,
        entity: &crate::app::presentation::frame::ObjectRecord,
        cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
    ) -> Self {
        use crate::rules::object_type::ObjectCategory;
        let layout = interner
            .and_then(|interner| super::units::water_image_type(entity, interner, rules, cells))
            .and_then(|water| rules?.animation_sequence_in_category(ObjectCategory::Vehicle, water))
            .unwrap_or(actual);
        let actual_type = rules.zip(interner).and_then(|(rules, interner)| {
            interner.object_type_in_category(entity.type_ref(), ObjectCategory::Vehicle, rules)
        });
        let actual_art = rules
            .zip(actual_type)
            .and_then(|(rules, object)| rules.unit_shp_read_state_of(object));
        Self {
            layout,
            actual,
            actual_art,
            ares: rules.is_some_and(crate::rules::ruleset::RuleSet::ares),
            limpet_drone: actual_type.is_some_and(|object| object.is_limpet_drone),
        }
    }

    fn body_frame(&self, entity: &crate::app::presentation::frame::ObjectRecord) -> Option<u16> {
        if self.limpet_drone {

            return u16::try_from(entity.construction_stage_value()).ok();
        }
        let facing = entity.shp_body_facing;
        let facings = self.actual_art.map_or_else(
            || {
                self.actual
                    .get(&animation::SequenceKind::Stand)
                    .map_or(0, |def| i32::from(def.facings))
            },
            crate::rules::shp_vehicle_sequence::UnitShpReadState::facings,
        );
        let disguised = entity
            .disguise
            .as_ref()
            .is_some_and(|disguise| disguise.is_disguised());
        animation::resolve_shp_vehicle_body_frame(
            self.layout,
            animation::shp_vehicle_facing_slot(facings, facing, disguised, self.ares),
            entity.body_frame_counter.get(),
            entity.unit_firing_counter.get(),
            entity.unit_death_counter.get(),

            entity.place.moving == Some(true),
            entity.foot_occupation_enabled,
        )
    }

    fn turret_start_frame(&self) -> Option<u16> {
        if self.limpet_drone {
            return None;
        }
        self.layout.shp_vehicle_turret()?;
        if self.ares {
            self.actual_art?.ares_turret_start_frame()
        } else {
            self.actual
                .shp_vehicle_turret()
                .map(|turret| turret.start_frame)
        }
    }
}

fn resolve_object_shp_frame_with_facing(
    runtime: Option<&crate::sim::runtime::SimRuntime>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    type_id: &str,
    entity: &crate::app::presentation::frame::ObjectRecord,
    facing: u16,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> Option<(u16, u16)> {
    let interner = runtime.map(|runtime| runtime.simulation.interner());
    let type_id = if entity.category() == EntityCategory::Unit {
        interner.map_or(type_id, |interner| interner.resolve(entity.type_ref()))
    } else {
        type_id
    };

    let category = entity.category().into();
    let own_type = interner.filter(|interner| interner.resolve(entity.type_ref()) == type_id);
    let sequence_set = rules.and_then(|rules| match own_type {
        Some(interner) => {
            interner.animation_sequence_in_category(entity.type_ref(), category, rules)
        }
        None => rules.animation_sequence_in_category(category, type_id),
    });
    if entity.category() == EntityCategory::Unit
        && entity.animation.as_ref().is_none_or(|anim_state| {
            matches!(
                anim_state.sequence(),
                animation::SequenceKind::Stand | animation::SequenceKind::Walk
            )
        })
        && let Some(actual) = sequence_set
    {

        return ShpUnitLayout::of(actual, rules, interner, entity, cells)
            .body_frame(entity)
            .map(|frame| (frame, entity.shp_body_facing));
    }
    if let (Some((doing, stage)), Some(set)) = (entity.infantry_sprite_pose(), sequence_set) {

        let selected = if doing == -1 {
            let water = cells.is_some_and(|cells| {
                let cell = cells.lookup((entity.position.rx() as i16, entity.position.ry() as i16));
                cells.land_type(cell) == 2
            });
            if water && !entity.on_bridge() { 16 } else { 0 }
        } else {
            doing
        };
        let record = set.infantry_action(selected)?;
        let facing = rules
            .and_then(|rules| {
                let sim = &runtime?.simulation;
                sim.interner().object_type_in_category(
                    entity.type_ref(),
                    crate::rules::object_type::ObjectCategory::Infantry,
                    rules,
                )
            })
            .filter(|object| object.jumpjet && !object.jumpjet_turn)
            .and(entity.place.jumpjet_target_facing)
            .unwrap_or(facing);

        return u16::try_from(animation::resolve_shp_frame(
            record,
            (facing >> 8) as u8,
            stage,
        ))
        .ok()
        .map(|frame| (frame, facing));
    }
    if let (Some(anim_state), Some(set)) = (entity.animation.as_ref(), sequence_set)
        && let Some(def) = set.get(&anim_state.sequence())
    {
        return u16::try_from(animation::resolve_shp_frame(
            def,
            (facing >> 8) as u8,
            i32::from(anim_state.frame_index()),
        ))
        .ok()
        .map(|frame| (frame, facing));
    }

    Some((animation::infantry_facing_slot((facing >> 8) as u8), facing))
}

#[cfg(all(test, tests_app_presentation_instances))]
mod tests {

    #[test]
    fn an_shp_unit_turret_draws_four_frames_clockwise_of_its_bucket() {
        assert_eq!(super::shp_turret_frame(176, 0), 180, "heading 0");
        assert_eq!(super::shp_turret_frame(176, 128 * 256), 196, "heading 180");
        assert_eq!(
            super::shp_turret_frame(176, 248 * 256),
            179,
            "the last bucket wraps to the ring's fourth frame"
        );
    }

    #[test]
    fn ares_draws_a_sixteen_facing_shp_unit_and_its_turret_block() {
        use crate::map::entities::EntityCategory;
        use crate::rules::ini_parser::IniFile;
        use crate::rules::ruleset::RuleSet;
        use crate::sim::game_entity::GameEntity;

        let mut entity = GameEntity::test_default_of_category(
            1,
            "TANK",
            "Americans",
            0,
            0,
            EntityCategory::Unit,
        );
        let interner = crate::sim::intern::test_interner();
        entity.body_facing = crate::sim::movement::FacingClass::new(0x1000, 0);
        let record = ObjectRecord::of_test(&entity);
        let art = IniFile::from_str("[TANK]\nVoxel=no\nFacings=16\nWalkFrames=4\n");
        let draw = |ares_key: &str| {
            let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
                &IniFile::from_str(&format!(
                    "[VehicleTypes]\n0=TANK\n[TANK]\nStrength=100\nTurret=yes\n{ares_key}"
                )),
                &art,
            )
            .unwrap();
            rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
            let layout = super::ShpUnitLayout::of(
                rules.animation_sequence("TANK").unwrap(),
                Some(&rules),
                Some(&interner),
                &record,
                None,
            );
            (
                rules.ares(),
                layout.body_frame(&record),
                layout.turret_start_frame(),
            )
        };
        assert_eq!(draw(""), (false, Some(0), Some(32)));

        assert_eq!(draw("ImmuneToAbduction=yes\n"), (true, Some(12), Some(64)));
    }

    #[test]
    fn a_limpet_drone_draws_its_stage_and_no_turret() {
        use crate::map::entities::EntityCategory;
        use crate::rules::ini_parser::IniFile;
        use crate::rules::ruleset::RuleSet;
        use crate::sim::game_entity::GameEntity;

        let mut entity = GameEntity::test_default_of_category(
            1,
            "LIMPET",
            "Americans",
            0,
            0,
            EntityCategory::Unit,
        );
        entity.body_facing = crate::sim::movement::FacingClass::new(0x4000, 0);
        entity.set_native_stage_value(7);
        let record = ObjectRecord::of_test(&entity);
        let art = IniFile::from_str("[LIMPET]\nVoxel=no\nFacings=8\n");
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[VehicleTypes]\n0=LIMPET\n[LIMPET]\nStrength=100\nTurret=yes\n\
                 IsLimpetDrone=yes\n",
            ),
            &art,
        )
        .unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
        let interner = crate::sim::intern::test_interner();
        let layout = super::ShpUnitLayout::of(
            rules.animation_sequence("LIMPET").unwrap(),
            Some(&rules),
            Some(&interner),
            &record,
            None,
        );
        assert_eq!(
            (layout.body_frame(&record), layout.turret_start_frame()),
            (Some(7), None)
        );
    }

    #[test]
    fn a_building_near_the_view_stays_in_the_slot_window() {
        let window = super::building_slot_window(
            None,
            crate::app::presentation::instances::TacticalAdmission {
                corner: [0.0, 0.0],
                size: [600.0, 400.0],
            },
        );

        assert!(window.contains(10, 44));

        assert!(!window.contains(10, 120));
    }

    use crate::app::presentation::frame::ObjectRecord;

    #[test]
    fn infantry_draw_selects_the_visual_types_bank_despite_a_building_name_collision() {
        use crate::map::entities::EntityCategory;
        use crate::rules::ini_parser::IniFile;
        use crate::rules::ruleset::RuleSet;
        use crate::sim::game_entity::GameEntity;

        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[InfantryTypes]\n0=SHARED\n1=DISGUISE\n[BuildingTypes]\n0=SHARED\n\
                 [SHARED]\nStrength=100\n[DISGUISE]\nStrength=100\n",
            ),
            &IniFile::from_str(
                "[SHARED]\nSequence=OwnSequence\n[OwnSequence]\nReady=24,1,0\n\
                 [DISGUISE]\nSequence=DisguiseSequence\n[DisguiseSequence]\nReady=42,1,0\n",
            ),
        )
        .unwrap();
        let entity = GameEntity::test_default_of_category(
            1,
            "SHARED",
            "Americans",
            0,
            0,
            EntityCategory::Infantry,
        );
        assert_eq!(entity.infantry_sprite_pose(), Some((-1, 0)));
        assert_eq!(
            rules.object("SHARED").unwrap().category,
            crate::rules::object_type::ObjectCategory::Building
        );
        assert_eq!(
            super::resolve_object_shp_frame_with_facing(
                None,
                Some(&rules),
                "SHARED",
                &ObjectRecord::of_test(&entity),
                0,
                None,
            )
            .map(|(frame, _)| frame),
            Some(24)
        );

        assert_eq!(
            super::resolve_object_shp_frame_with_facing(
                None,
                Some(&rules),
                "DISGUISE",
                &ObjectRecord::of_test(&entity),
                0,
                None,
            )
            .map(|(frame, _)| frame),
            Some(42)
        );
    }

    use crate::sim::building_art::occupied_body_frame;

}

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "building_anim_tests.rs"]
mod building_anim_tests;

#[cfg(test)]
#[path = "building_anim_translucency_gpu_tests.rs"]
mod building_anim_translucency_gpu_tests;
#[cfg(test)]
pub(crate) use building_anim_translucency_gpu_tests::{PLANT_OWNER, SlotScene};

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "building_anim_detail_tests.rs"]
mod building_anim_detail_tests;


#[cfg(all(test, tests_app_presentation_instances))]
#[path = "anim_detail_delay_tests.rs"]
mod anim_detail_delay_tests;

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "building_sale_draw_tests.rs"]
mod building_sale_draw_tests;

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "factory_door_tests.rs"]
mod factory_door_tests;

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "infantry_air_shadow_tests.rs"]
mod infantry_air_shadow_tests;

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "infantry_motion_tests.rs"]
mod infantry_motion_tests;

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "embedded_shadow_tests.rs"]
mod embedded_shadow_tests;

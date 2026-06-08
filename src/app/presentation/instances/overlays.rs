use std::collections::{BTreeMap, HashMap};

use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::state::PlatformState;
use crate::map::terrain::{self, TILE_HEIGHT, TILE_WIDTH};
use crate::render::batch::SpriteInstance;
use crate::render::bridge_atlas::is_high_bridge_body_identity;
use crate::render::native_z::{self, ZGradient, pack_z_gradient};
use crate::render::overlay_atlas::{CRATE_BODY_FRAME, OverlaySpriteKey};
use crate::render::sprite_atlas::ShpSpriteKey;
use crate::render::tactical_draw_plan::{RenderZPolicy, SpriteEncoding};
use crate::rules::art_data::{AnimTypeRuntimeConfig, anim_translucency_source_alpha};
use crate::rules::house_colors::HouseColorIndex;
use crate::rules::overlay_types::OverlayTypeFlags;
use crate::rules::overlay_types::is_bridge_overlay_index;

use super::helpers::{
    ANIM_DRAW_DEPTH_BIAS_PX, TacticalAdmission, apply_shape_z_adjust, compute_sprite_depth_params,
    in_view, projection_admitted,
};

#[cfg(test)]
fn terrain_object_is_render_visible(
    object: &crate::map::overlay::TerrainObject,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    authority: Option<&crate::sim::terrain_object::TerrainObjectStore>,
) -> bool {
    let (Some(rules), Some(terrain_objects)) = (rules, authority) else {
        return true;
    };
    if rules
        .terrain_object_type_case_insensitive(&object.name)
        .is_none()
    {
        return true;
    }
    let Some(stable_id) = terrain_objects.id_at((object.rx, object.ry)) else {
        return false;
    };
    terrain_objects
        .get(stable_id)
        .is_some_and(|terrain| terrain.is_live() && terrain.cell() == (object.rx, object.ry))
}

fn overlay_body_frame(is_crate: bool, overlay_data: u8) -> u8 {
    if is_crate {
        CRATE_BODY_FRAME
    } else {
        overlay_data
    }
}

fn ordinary_overlay_accepts_identity(overlay_id: u8, name: &str) -> bool {
    !is_high_bridge_body_identity(overlay_id, name)
}

fn body_draw_skips_live_identity(overlay_id: u8) -> bool {
    matches!(overlay_id, 0xA7 | 0xB2)
}

struct OverlayBodyDepth {
    render_z: RenderZPolicy,
    z_adjust: f32,
    gradient: ZGradient,
    shape: Option<crate::render::overlay_atlas::OverlayShapeRequest>,
}

fn ordinary_overlay_z(
    overlay_id: u8,
    flags: Option<&OverlayTypeFlags>,
    slope: u8,
    level: u8,
) -> Option<OverlayBodyDepth> {
    let Some(flags) = flags else {
        return Some(OverlayBodyDepth {
            render_z: RenderZPolicy::None,
            z_adjust: 0.0,
            gradient: ZGradient::Flat,
            shape: None,
        });
    };
    let legacy_veins = !flags.tiberium && !flags.wall && overlay_id == 0x7E;
    let shape = if (flags.tiberium || legacy_veins) && slope != 0 {

        if !(1..=4).contains(&slope) {
            return None;
        }
        Some(crate::render::overlay_atlas::OverlayShapeRequest {
            slope,
            offset: if legacy_veins { [30, -2] } else { [0, 0] },
        })
    } else {
        None
    };
    let (gradient, class_term) = if flags.tiberium || legacy_veins {
        (ZGradient::Flat, -2)
    } else if flags.wall {
        (ZGradient::Vertical, -2)
    } else {
        (
            if flags.draw_flat {
                ZGradient::Flat
            } else {
                ZGradient::Vertical
            },
            if flags.draw_flat || flags.is_a_rock {
                -2
            } else {
                -17
            },
        )
    };
    Some(OverlayBodyDepth {
        render_z: RenderZPolicy::ReadWrite,
        z_adjust: native_z::ground_anchored_z_adjust(i32::from(level as i8), class_term) as f32,
        gradient,
        shape,
    })
}

fn rubble_sprite_key(
    live_cell: Option<&crate::sim::overlay_grid::OverlayCell>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
) -> Option<OverlaySpriteKey> {
    let type_id = live_cell?.rubble_building_type?;
    let art = rules?.building_rubble_art(interner?.resolve(type_id))?;
    Some(crate::render::overlay_atlas::rubble_key(
        &art.shp,
        art.body_frame,
    ))
}

pub(super) fn overlay_render_identity(
    static_overlay_id: u8,
    static_overlay_data: u8,
    live_cell: Option<&crate::sim::overlay_grid::OverlayCell>,
) -> Option<(u8, u8)> {
    let Some(live_cell) = live_cell else {
        return Some((static_overlay_id, static_overlay_data));
    };
    if is_bridge_overlay_index(static_overlay_id) {
        return live_cell
            .overlay_id
            .map(|overlay_id| (overlay_id, live_cell.overlay_data));
    }
    (live_cell.overlay_id == Some(static_overlay_id))
        .then_some((static_overlay_id, live_cell.overlay_data))
}

fn overlay_display_identity(
    live_overlay_id: u8,
    overlay_data: u8,
    rx: u16,
    ry: u16,
    slope_type: Option<u8>,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    tiberium_types: Option<&crate::rules::tiberium_type::TiberiumTypeRegistry>,
) -> Option<(u8, u8)> {
    let (Some(overlay_registry), Some(tiberium_types)) = (overlay_registry, tiberium_types) else {
        return Some((live_overlay_id, overlay_data));
    };
    if slope_type.is_none()
        || !overlay_registry
            .flags(live_overlay_id)
            .is_some_and(|flags| flags.tiberium)
    {
        return Some((live_overlay_id, overlay_data));
    }

    let slope = slope_type.unwrap_or(0);
    match overlay_registry.tiberium_display_overlay_id(
        tiberium_types,
        live_overlay_id,
        rx,
        ry,
        slope,
    ) {
        Ok(display) => display.map(|display| (display, overlay_data)),
        Err(error) => {

            log::warn!("Cannot draw Tiberium at ({rx},{ry}): {error}");
            None
        }
    }
}

pub(crate) struct DisplayEffectInputs<'a> {
    pub unit_motion: Option<&'a crate::app::presentation::unit_motion::UnitMotion>,
    pub sim: &'a crate::sim::world::Simulation,

    pub frame: &'a crate::app::presentation::frame::PresentationFrame,
    pub rules: &'a crate::rules::ruleset::RuleSet,
    pub camera: [f32; 2],
    pub render_size: [u32; 2],
    pub tactical: [u32; 4],
    pub zoom: f32,
    pub axis: crate::render::batch::DepthAxis,

    pub z_seed: i32,
    pub atlas: Option<&'a crate::render::sprite_atlas::SpriteAtlas>,

    pub detail: &'a std::cell::RefCell<crate::app::presentation::detail::DetailState>,
    pub detail_level: u32,
    pub lighting: &'a crate::map::lighting::CellLightGrid,
    pub retained_anim_intensities: Option<&'a BTreeMap<u64, i32>>,
    pub house_colors: &'a crate::map::houses::HouseColorMap,
    pub hidden_super_anims: &'a std::collections::BTreeSet<crate::sim::anim_class::AnimId>,

    pub show_hidden: bool,
    pub local_owner: Option<crate::sim::intern::InternedId>,
    pub observe_particles: bool,
}

impl DisplayEffectInputs<'_> {

    pub(crate) fn tactical_admission(&self) -> TacticalAdmission {
        TacticalAdmission::of(self.camera, self.tactical, self.zoom)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AnimDrawPoint {

    owner: Option<u64>,
    pub(crate) center: [f32; 2],
    cell: (u16, u16),
    lift_px: i32,
    drawn_coord: [i32; 3],
}

pub(crate) fn anim_screen_point(
    frame: &crate::app::presentation::frame::PresentationFrame,
    anim: &crate::sim::anim_class::AnimObject,
    id: u64,
) -> Option<AnimDrawPoint> {
    if anim.runtime().delay_remaining != 0 {
        return None;
    }

    let anim_coord = frame.anim_coord(id)?;
    let (center_x, mut center_y, rx, ry, _, mut lift_px) = anim_world_render_coords(anim_coord);
    if let Some(building) = anim.building_slot().and_then(|(id, _)| frame.object(id)) {
        let correction = crate::render::locomotor_visual::building_terrain_correction(i32::from(
            building.position.z() as i8,
        ));
        center_y -= correction as f32;
        lift_px += correction;
    }
    Some(AnimDrawPoint {
        owner: anim.owner_entity(),
        center: [center_x, center_y],
        cell: (rx, ry),
        lift_px,
        drawn_coord: [anim_coord.x, anim_coord.y, anim_coord.z],
    })
}

impl AnimDrawPoint {
    fn for_draw(
        mut self,
        motion: Option<&crate::app::presentation::unit_motion::UnitMotion>,
    ) -> Self {
        if let (Some(owner), Some(motion)) = (self.owner, motion) {
            let [dx, dy] = motion.offset(owner);
            self.center[0] += dx;
            self.center[1] += dy;
        }
        self
    }
}

fn anim_draw_point(
    frame: &crate::app::presentation::frame::PresentationFrame,
    anim: &crate::sim::anim_class::AnimObject,
    id: u64,
    view: TacticalAdmission,
) -> Option<AnimDrawPoint> {
    anim_screen_point(frame, anim, id).filter(|point| projection_admitted(point.center, view))
}

pub(super) fn admitted_slot_anim<'a>(
    sim: &'a crate::sim::world::Simulation,
    frame: &crate::app::presentation::frame::PresentationFrame,
    id: u64,
    view: TacticalAdmission,
) -> Option<&'a crate::sim::anim_class::AnimObject> {
    sim.anim(id)
        .filter(|anim| anim.is_building_anim() && anim_draw_point(frame, anim, id, view).is_some())
}

fn plan_effect_body(
    input: &DisplayEffectInputs<'_>,
    member: &crate::app::presentation::display_members::EffectMember,
    context: &super::particles::ParticleDrawContext,
    objects: &mut crate::app::presentation::render::draw_plan_lowering::PlannedObjects,
    order: &crate::app::presentation::render::draw_plan_lowering::NativeDisplayOrder,
    observations: &mut Option<Vec<super::particles::ParticleDrawObservation>>,
) {
    use crate::app::presentation::display_members::EffectKind;
    let (sim, id) = (input.sim, member.id);
    match member.kind {
        EffectKind::Anim(_) => {}
        EffectKind::Spotlight(_) => {
            if let Some(&light) = input.frame.scene.spotlights.get(&id) {
                super::particles::build_spotlight_instance(
                    input, id, light, context, objects, order,
                );
            }
        }
        EffectKind::ParticleSystem(_) => {
            if let Some(system) = sim.particle_systems().get(id) {
                super::particles::build_particle_system_instance(
                    input, system, context, objects, order,
                );
            }
        }
        EffectKind::Particle(place, _) => {
            if let Some((system, particle)) = sim.particle_systems().display_particle_at(id, place)
            {
                super::particles::build_particle_instance(
                    input,
                    system,
                    particle,
                    context,
                    objects,
                    order,
                    observations,
                );
            }
        }
    }
}

fn passed_by_effect_plans_nothing(
    input: &DisplayEffectInputs<'_>,
    member: &crate::app::presentation::display_members::EffectMember,
    context: &super::particles::ParticleDrawContext,
    order: &crate::app::presentation::render::draw_plan_lowering::NativeDisplayOrder,
) -> bool {
    use crate::app::presentation::display_members::EffectKind;
    let id = member.id;
    if let EffectKind::Anim(_) = member.kind {
        return input.sim.anim(id).is_none_or(|anim| {
            anim_screen_point(input.frame, anim, id).is_none_or(|point| {
                !projection_admitted(
                    point.for_draw(input.unit_motion).center,
                    input.tactical_admission(),
                )
            })
        });
    }
    let mut scratch =
        crate::app::presentation::render::draw_plan_lowering::PlannedObjects::default();
    plan_effect_body(input, member, context, &mut scratch, order, &mut None);
    scratch.is_empty()
}

pub(crate) fn build_display_effect_instances(
    input: &DisplayEffectInputs<'_>,
    ground_objects: &mut crate::app::presentation::render::draw_plan_lowering::PlannedObjects,
    ground_order: &crate::app::presentation::render::draw_plan_lowering::NativeDisplayOrder,
    prepared_building_anims: crate::app::presentation::render::draw_plan_lowering::PlannedObjects,
) -> Option<Vec<super::particles::ParticleDrawObservation>> {

    let (prepared, prepared_sprites) = prepared_building_anims.into_parts();
    let mut prepared_building_anims: BTreeMap<crate::sim::anim_class::AnimId, _> = prepared
        .into_iter()
        .map(|parent| (parent.parent.id, parent))
        .collect();
    let mut observations = input.observe_particles.then(Vec::new);
    let sim = input.sim;
    let context = super::particles::ParticleDrawContext::new(input);
    let z2 = input.zoom;
    let (cam_x, cam_y, sw, sh) = (
        input.camera[0],
        input.camera[1],
        input.render_size[0] as f32 / z2,
        input.render_size[1] as f32 / z2,
    );
    let admission = input.tactical_admission();
    let local_owner = input.local_owner;

    use crate::app::presentation::display_members::EffectKind;

    let mut anim_types = input
        .atlas
        .map(|atlas| AnimTypeArts::new(input.rules, atlas));
    let mut house_schemes: crate::util::lookup_hash::LookupMap<
        crate::sim::intern::InternedId,
        HouseColorIndex,
    > = Default::default();
    for member in input.frame.display_members(sim).effects() {
        let stable_id = member.id;

        let mut member = *member;
        if let EffectKind::Anim(Some(point)) = &mut member.kind {
            *point = point.for_draw(input.unit_motion);
        }
        let member = &member;
        let admitted = member
            .point()
            .is_some_and(|point| projection_admitted(point, admission));
        if !admitted {
            debug_assert!(
                passed_by_effect_plans_nothing(input, member, &context, ground_order),
                "effect {stable_id} was passed by but draws"
            );
            continue;
        }
        let EffectKind::Anim(Some(AnimDrawPoint {
            center: [center_x, center_y],
            cell: (rx, ry),
            lift_px,
            drawn_coord,
            ..
        })) = member.kind
        else {
            plan_effect_body(
                input,
                member,
                &context,
                ground_objects,
                ground_order,
                &mut observations,
            );
            continue;
        };
        let Some(anim) = sim.anim(stable_id) else {
            continue;
        };
        let (Some(atlas), Some(anim_types)) = (input.atlas, anim_types.as_mut()) else {
            continue;
        };

        let is_parachute = anim
            .owner_entity()
            .is_some_and(|owner| input.frame.parachute_animation(owner) == Some(stable_id));
        let type_name: &str = sim.interner().resolve(anim.type_id());

        let is_control_ring = [
            input.rules.mind_control.controlled_anim.as_deref(),
            input.rules.mind_control.perma_controlled_anim.as_deref(),
        ]
        .into_iter()
        .flatten()
        .any(|ring| ring.eq_ignore_ascii_case(type_name));
        if input.rules.npatch_fixes()
            && is_control_ring
            && anim
                .owner_entity()
                .is_some_and(|owner| sim.is_object_cloaked(owner))
        {
            continue;
        }
        let AnimTypeArt {
            config,
            frame_count,
            behind,
        } = anim_types.of(anim.type_id(), type_name);
        if config
            .is_some_and(|config| !config.art_body_read && config.raw_shp_frame_count.is_none())
        {
            continue;
        }
        let is_building_anim = anim.is_building_anim();
        if !crate::sim::anim_class::anim_draw_detail_visible(
            crate::sim::anim_class::AnimDrawDetailInput {
                frame_rate_below_minimum: {
                    let mut detail = input.detail.borrow_mut();
                    detail.frame_rate() < detail.minimum_frame_rate()
                },
                type_detail_level: config.map_or(0, |value| value.detail_level),
                game_detail_level: input.detail_level as i32,

                hidden: match config.is_some_and(|config| config.psi_warning) {
                    true => !input.frame.scene.psi_warnings_detected.contains(&stable_id),

                    false if behind => !input.show_hidden,

                    false => {
                        anim.hidden_for(local_owner)
                            || input.hidden_super_anims.contains(&stable_id)
                    }
                },
                special_hidden: anim.draw_runtime().special_hidden,

                type_special_hide: false,
            },
        ) {
            continue;
        }

        if config.is_none_or(|config| config.should_fog_remove)
            && local_owner.is_some_and(|viewer| sim.fog().is_object_fogged(viewer, stable_id))
        {
            continue;
        }
        if is_building_anim {

            if let Some(parent) = prepared_building_anims.remove(&stable_id) {

                ground_objects.push_from(&prepared_sprites, parent);
            }
            continue;
        }

        let start = config.map_or(0, |config| config.start);
        let Ok(frame) = u16::try_from(anim.runtime().current_frame.wrapping_add(start)) else {
            continue;
        };
        let remap_color = crate::render::sprite_atlas::anim_remap_color_with(anim, |house| {
            *house_schemes.entry(house).or_insert_with(|| {
                crate::render::sprite_atlas::house_scheme(sim.interner(), input.house_colors, house)
            })
        });
        let palette_light = crate::app::presentation::lighting::anim_palette_light(
            input.lighting,
            (rx, ry),
            config,
            anim.use_cell_drawer(),
            anim.remap().as_ref(),
            input
                .retained_anim_intensities
                .and_then(|samples| samples.get(&stable_id))
                .copied()
                .unwrap_or(1000),
        );
        let key = ShpSpriteKey {
            palette_context: if anim.use_cell_drawer() {
                crate::render::sprite_atlas::ShpPaletteContext::AnimCell
            } else if remap_color.is_some() {
                crate::render::sprite_atlas::anim_remap_context(anim)
            } else {
                crate::render::sprite_atlas::ShpPaletteContext::GlobalAnim
            },
            type_id: type_name.into(),
            facing: 0,
            frame,
            house_color: remap_color.unwrap_or(HouseColorIndex(0)),
        };
        let entry = atlas.get(&key);

        let instance_scheme = remap_color.is_some()
            && !anim.use_cell_drawer()
            && entry.is_some_and(|entry| {
                crate::render::sprite_atlas::source_palette_indexed(entry.source_palette)
            });
        let tint = if is_parachute || instance_scheme {
            [1.0; 3]
        } else {
            input.lighting.anim_tint_at((rx, ry), config)
        };
        let Some(flags) = anim_instance_flags(
            config,
            anim.draw_flags(),
            anim.runtime().current_frame,
            i32::from(frame_count.unwrap_or(0)),
            input.detail_level as i32,
            anim.draw_runtime(),
        ) else {
            continue;
        };

        let (alpha, draw_state) = if remap_color.is_none() || instance_scheme {
            (
                1.0,
                crate::render::draw_state::DrawState::from_native_selector(0, (flags & 6) as u8),
            )
        } else {

            (anim_translucency_source_alpha(flags), Default::default())
        };
        let (origin_y, world_height) = (input.axis.origin_y, input.axis.world_height);
        let fire_depth = super::helpers::compute_sprite_depth_params_lifted(
            origin_y,
            world_height,
            center_y,
            lift_px,
        );

        #[cfg(feature = "phobos")]
        let (center_x, center_y) = {
            let offset = attach_effect_draw_offset(input.frame, input.rules, anim);
            (center_x + offset[0], center_y + offset[1])
        };
        debug_assert!(!anim.terrain_attached() || anim.use_cell_drawer());

        let instance = SpriteInstance {
            depth: apply_shape_z_adjust(
                fire_depth,
                anim.z_adjust() + ANIM_DRAW_DEPTH_BIAS_PX,
                world_height,
            ),
            tint,
            palette_light,
            alpha,
            draw_state,

            z_adjust: super::helpers::lifted_z_adjust(
                lift_px,
                anim.z_adjust() + config.map_or(0, |c| c.y_draw_offset) + ANIM_DRAW_DEPTH_BIAS_PX,
            ),
            z_gradient: crate::render::native_z::pack_z_gradient(
                if config.is_some_and(|c| c.flat) {
                    crate::render::native_z::ZGradient::Flat
                } else {
                    crate::render::native_z::ZGradient::Vertical
                },
                false,
            ),
            ..Default::default()
        };
        if let Some(parent) = ground_order.object_draw(anim.stable_id(), SpriteEncoding::Plain) {
            ground_objects.object_with(parent, |pieces| {
                super::anim_draw::anim_draw_pieces(
                    atlas,
                    super::anim_draw::AnimDrawInput {
                        key: &key,
                        entry,
                        point: [center_x, center_y],
                        body: instance,
                        config,
                        flags,
                        lift_px,
                        axis: input.axis,
                        viewport: [cam_x, cam_y, sw, sh],
                        legacy_policy: parent.policy.render_z,
                        bounce_drop_px: super::anim_draw::anim_bounce_drop_px(
                            sim,
                            anim,
                            drawn_coord,
                        ),
                    },
                    pieces,
                )
            });
        }
    }

    super::particles::build_ares_particle_draws(input, &context, ground_objects);
    observations
}

#[cfg(test)]
fn anim_instance_alpha(
    config: Option<&AnimTypeRuntimeConfig>,
    current_frame: i32,
    shp_frame_count: i32,
) -> f32 {
    anim_instance_alpha_with_flags(
        config,
        0,
        current_frame,
        shp_frame_count,
        2,
        crate::sim::anim_class::AnimDrawRuntime::default(),
    )
    .unwrap_or(0.0)
}

#[cfg(test)]
pub(super) fn anim_instance_alpha_with_flags(
    config: Option<&AnimTypeRuntimeConfig>,
    base_flags: u32,
    current_frame: i32,
    shp_frame_count: i32,
    game_detail_level: i32,
    draw_runtime: crate::sim::anim_class::AnimDrawRuntime,
) -> Option<f32> {
    anim_instance_flags(
        config,
        base_flags,
        current_frame,
        shp_frame_count,
        game_detail_level,
        draw_runtime,
    )
    .map(anim_translucency_source_alpha)
}

pub(super) fn anim_instance_flags(
    config: Option<&AnimTypeRuntimeConfig>,
    base_flags: u32,
    current_frame: i32,
    shp_frame_count: i32,
    game_detail_level: i32,
    draw_runtime: crate::sim::anim_class::AnimDrawRuntime,
) -> Option<u32> {
    let result = crate::sim::anim_class::anim_translucency_selection(
        crate::sim::anim_class::AnimTranslucencyInput {
            base_flags,
            forced_translucent: draw_runtime.forced_translucent,
            double_thick: config.is_some_and(|value| value.double_thick),
            translucency_detail_level: config.map_or(0, |value| value.translucency_detail_level),

            game_detail_level,
            translucent_ramp: config.is_some_and(|value| value.translucent),
            current_frame,
            end_frame: config.map_or(shp_frame_count, |value| value.loaded_end(shp_frame_count)),
            explicit_translucency: config.map_or(0, |value| value.translucency),
            instance_ramp: i32::from(draw_runtime.translucency_ramp),
        },
    );
    result.draw.then_some(result.flags)
}

#[derive(Clone, Copy)]
pub(super) struct AnimTypeArt<'a> {
    pub(super) config: Option<&'a AnimTypeRuntimeConfig>,
    pub(super) frame_count: Option<u16>,
    pub(super) behind: bool,
}

pub(super) struct AnimTypeArts<'a> {
    rules: &'a crate::rules::ruleset::RuleSet,
    frame_counts: &'a HashMap<String, u16>,
    types: crate::util::lookup_hash::LookupMap<crate::sim::intern::InternedId, AnimTypeArt<'a>>,
}

impl<'a> AnimTypeArts<'a> {
    pub(super) fn new(
        rules: &'a crate::rules::ruleset::RuleSet,
        atlas: &'a crate::render::sprite_atlas::SpriteAtlas,
    ) -> Self {
        Self {
            rules,
            frame_counts: &atlas.active_anim_frame_counts,
            types: Default::default(),
        }
    }

    pub(super) fn of(&mut self, id: crate::sim::intern::InternedId, name: &str) -> AnimTypeArt<'a> {
        let (rules, frame_counts) = (self.rules, self.frame_counts);
        *self.types.entry(id).or_insert_with(|| AnimTypeArt {
            config: rules.art().anim_runtime_config(name),
            frame_count: presentation_anim_frame_count(frame_counts, name),
            behind: rules
                .general
                .behind
                .as_deref()
                .is_some_and(|behind| behind.eq_ignore_ascii_case(name)),
        })
    }
}

pub(super) fn presentation_anim_frame_count(
    frame_counts: &HashMap<String, u16>,
    type_name: &str,
) -> Option<u16> {
    frame_counts.get(type_name).copied().or_else(|| {
        crate::util::native_string::with_ascii_uppercase(type_name, |canonical| {
            frame_counts.get(canonical).copied()
        })
    })
}

#[cfg(feature = "phobos")]
fn attach_effect_draw_offset(
    frame: &crate::app::presentation::frame::PresentationFrame,
    rules: &crate::rules::ruleset::RuleSet,
    anim: &crate::sim::anim_class::AnimObject,
) -> [f32; 2] {
    let Some(owner) = anim.owner_entity() else {
        return [0.0, 0.0];
    };
    let Some(entity) = frame.object(owner) else {
        return [0.0, 0.0];
    };
    let list = entity.phobos_attach_effects();
    let Some(index) = list
        .instances()
        .iter()
        .position(|instance| instance.anim() == Some(anim.stable_id()))
    else {
        return [0.0, 0.0];
    };
    let [x, y] = list.draw_offset(index, rules.attach_effect_types().types());
    [x as f32, y as f32]
}

pub(super) fn anim_world_render_coords(
    world: crate::sim::anim_class::AnimWorldCoord,
) -> (f32, f32, u16, u16, u8, i32) {
    let (rx, ry, sub_x, sub_y, z) = world.to_cell_sub_z();
    let (screen_x, screen_y) =
        crate::util::lepton::lepton_to_screen_exact_z(rx, ry, sub_x, sub_y, world.z);
    let lift_px = crate::util::native_x87::adjust_for_z_standard(world.z);
    (screen_x, screen_y, rx, ry, z, lift_px)
}

fn ordinary_overlay_palette_light(
    overlay_id: u8,
    flags: Option<&OverlayTypeFlags>,
    light_grid: &crate::map::lighting::CellLightGrid,
    cell: (u16, u16),
) -> crate::render::palette_light::PaletteLight {
    use crate::render::palette_light::PaletteLight;
    match flags {
        Some(f) if f.tiberium => PaletteLight::plain(53, 1000),
        Some(f) if f.wall => {
            crate::app::presentation::lighting::body_palette_light(light_grid, cell, 0)
        }
        _ if overlay_id == 0x7E => PaletteLight::plain(
            53,
            light_grid
                .cell_light_at(cell)
                .map_or(1000, |l| l.common_scalar),
        ),
        _ => PaletteLight::cell(light_grid, cell, false),
    }
}

struct CellOverlayInputs<'a> {
    entries: &'a [crate::map::overlay::OverlayEntry],
    atlas: &'a crate::render::overlay_atlas::OverlayAtlas,
    names: &'a std::collections::BTreeMap<u8, String>,
    live_grid: Option<&'a crate::sim::overlay_grid::OverlayGrid>,
    registry: Option<&'a crate::rules::overlay_types::OverlayTypeRegistry>,

    rules: Option<&'a crate::rules::ruleset::RuleSet>,
    interner: Option<&'a crate::sim::intern::StringInterner>,
    tiberium_types: Option<&'a crate::rules::tiberium_type::TiberiumTypeRegistry>,
    terrain: Option<&'a crate::map::resolved_terrain::ResolvedTerrainGrid>,
    lighting: &'a crate::map::lighting::CellLightGrid,
    camera: [f32; 2],
    viewport: [f32; 2],
    origin_y: f32,
    world_height: f32,

    viewer: Option<crate::sim::intern::InternedId>,
    fog: Option<&'a crate::sim::vision::FogState>,
    fog_of_war: bool,
}

fn build_cell_overlay_bodies(input: &CellOverlayInputs<'_>, bodies: &mut Vec<super::CellBody>) {

    let mut sprites: crate::util::lookup_hash::LookupMap<
        (u8, u8, u8),
        Option<&crate::render::overlay_atlas::OverlaySpriteEntry>,
    > = Default::default();
    for entry in input.entries {
        let Some(static_name) = input.names.get(&entry.overlay_id) else {
            continue;
        };

        if !ordinary_overlay_accepts_identity(entry.overlay_id, static_name) {
            continue;
        }

        let live_overlay_cell = input.live_grid.map(|grid| grid.cell(entry.rx, entry.ry));
        let Some((live_overlay_id, live_overlay_data)) =
            overlay_render_identity(entry.overlay_id, entry.frame, live_overlay_cell)
        else {
            continue;
        };
        if body_draw_skips_live_identity(live_overlay_id) {
            continue;
        }
        let overlay_registry = input.registry;
        let overlay_flags = overlay_registry.and_then(|reg| reg.flags(live_overlay_id));

        if overlay_flags.is_some_and(|flags| flags.wall)
            && super::helpers::translucent_fog_conceals_cell(
                input.viewer,
                input.fog,
                entry.rx,
                entry.ry,
                input.fog_of_war,
                input.terrain,
            )
        {
            continue;
        }
        let slope_type = input
            .terrain
            .and_then(|terrain| terrain.cell(entry.rx, entry.ry))
            .map(|cell| cell.slope_type);
        let Some((display_overlay_id, live_overlay_data)) = overlay_display_identity(
            live_overlay_id,
            live_overlay_data,
            entry.rx,
            entry.ry,
            slope_type,
            overlay_registry,
            input.tiberium_types,
        ) else {
            continue;
        };
        let name = if display_overlay_id == live_overlay_id {
            input.names.get(&live_overlay_id).map(String::as_str)
        } else {
            overlay_registry.and_then(|registry| registry.name(display_overlay_id))
        };
        let Some(name) = name else {
            continue;
        };
        if !ordinary_overlay_accepts_identity(live_overlay_id, name) {
            continue;
        }

        let is_crate: bool = overlay_flags.map(|f| f.crate_type).unwrap_or(false);
        let render_frame: u8 = overlay_body_frame(is_crate, live_overlay_data);
        let rubble_key = if overlay_flags.is_some_and(|f| f.is_rubble) {
            let Some(key) = rubble_sprite_key(live_overlay_cell, input.rules, input.interner)
            else {
                continue;
            };
            Some(key)
        } else {
            None
        };

        let z: u8 = input
            .terrain
            .and_then(|terrain| terrain.cell(entry.rx, entry.ry))
            .map_or(0, |cell| cell.level);
        let (screen_x, screen_y) = terrain::iso_to_screen(entry.rx, entry.ry, z);
        let live_flags = input
            .terrain
            .and_then(|terrain| terrain.cell(entry.rx, entry.ry))
            .map_or(0, |cell| cell.bridge_facts.raw_flags);
        let screen_y: f32 = screen_y
            + super::bridges::cell_overlay_y_offset(live_overlay_id, live_flags, live_overlay_data);

        let cull_margin: f32 = rubble_key
            .as_ref()
            .and_then(|key| input.atlas.get(key))
            .map_or(120.0, |spr| {
                120.0f32.max(spr.pixel_size[0]).max(spr.pixel_size[1])
            });
        if !in_view(
            screen_x,
            screen_y,
            cull_margin,
            cull_margin,
            input.camera[0],
            input.camera[1],
            input.viewport[0],
            input.viewport[1],
            cull_margin,
        ) {
            continue;
        }

        let spr = match &rubble_key {
            Some(key) => input.atlas.get(key),
            None => *sprites
                .entry((live_overlay_id, display_overlay_id, render_frame))
                .or_insert_with(|| {
                    let frame = i32::from(render_frame);
                    let key = if overlay_flags.is_some_and(|flags| flags.tiberium) {
                        crate::render::overlay_atlas::tiberium_image_key(name, frame)
                    } else {
                        OverlaySpriteKey {
                            name: name.to_owned(),
                            frame,
                        }
                    };
                    input.atlas.get(&key)
                }),
        };
        let Some(spr) = spr else {
            continue;
        };
        let depth_z: u8 = z;
        let depth: f32 =
            compute_sprite_depth_params(input.origin_y, input.world_height, screen_y, depth_z);
        let Some(body_z) = ordinary_overlay_z(
            live_overlay_id,
            overlay_flags,
            slope_type.unwrap_or(0),
            depth_z,
        ) else {
            continue;
        };
        let tint: [f32; 3] = input.lighting.overlay_tint_at((entry.rx, entry.ry));
        let palette_light = ordinary_overlay_palette_light(
            live_overlay_id,
            overlay_flags,
            input.lighting,
            (entry.rx, entry.ry),
        );
        let mut instance = SpriteInstance {
            position: [
                screen_x + TILE_WIDTH / 2.0 + spr.offset_x,
                screen_y + TILE_HEIGHT / 2.0 + spr.offset_y,
            ],
            size: spr.pixel_size,
            uv_origin: spr.uv_origin,
            uv_size: spr.uv_size,
            depth,
            tint,
            palette_light,
            alpha: 1.0,
            z_adjust: body_z.z_adjust,
            z_gradient: pack_z_gradient(body_z.gradient, false)
                | native_z::shp_frame_flag(spr.extended),
            ..Default::default()
        };
        if body_z.shape.is_some_and(|shape| {
            !input
                .atlas
                .apply_zshape(shape, spr, input.camera, input.viewport, &mut instance)
        }) {
            continue;
        }
        bodies.push(super::CellBody {
            cell: (entry.rx, entry.ry),
            draw: super::CellBodyDraw {
                atlas: super::CellBodyAtlas::Overlay,
                render_z: body_z.render_z,
            },
            instance,
        });
    }
}

fn overlay_body_window(
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    art: crate::render::cell_window::ArtExtent,
    camera: [f32; 2],
    viewport: [f32; 2],
) -> crate::render::cell_window::CellWindow {
    let margin = 120.0f32.max(art.max_side());
    crate::render::cell_window::CellWindow::covering(
        crate::render::cell_window::AnchorBounds {
            left: camera[0] - 2.0 * margin,
            top: camera[1] - 2.0 * margin,
            right: camera[0] + viewport[0] + margin,
            bottom: camera[1] + viewport[1] + margin
                - super::bridges::BRIDGE_BODY_Y_OFFSET_STATE_9_TO_17,
        },
        terrain.map_or_else(Default::default, |terrain| terrain.level_span()),
    )
}

fn terrain_object_draw_point(
    obj: &crate::sim::terrain_object::TerrainObjectState,
) -> (f32, f32, i32) {
    let coord = obj.world_coord();
    let point = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
    (
        point.0 - TILE_WIDTH / 2.0,
        point.1 - TILE_HEIGHT / 2.0,
        crate::util::native_x87::adjust_for_z_standard(coord.z),
    )
}

const TERRAIN_OBJECT_WINDOW_SLACK: f32 = 64.0;

fn terrain_object_window(
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    camera: [f32; 2],
    viewport: [f32; 2],
) -> crate::render::cell_window::CellWindow {
    let slack = TERRAIN_OBJECT_WINDOW_SLACK;
    crate::render::cell_window::CellWindow::covering(
        crate::render::cell_window::AnchorBounds {
            left: camera[0] - 240.0 - slack,
            top: camera[1] - 240.0 - slack,
            right: camera[0] + viewport[0] + 120.0 + slack,
            bottom: camera[1] + viewport[1] + 120.0 + slack,
        },
        terrain.map_or_else(Default::default, |terrain| terrain.level_span()),
    )
}

pub(crate) fn build_overlay_instances(
    platform: &PlatformState,
    frontend: &FrontendState,
    match_state: &MatchState,
    sw: f32,
    sh: f32,
    bodies: &mut Vec<super::CellBody>,
    ground_objects: &mut crate::app::presentation::render::draw_plan_lowering::PlannedObjects,
    ground_order: &crate::app::presentation::render::draw_plan_lowering::NativeDisplayOrder,
) {
    let atlas = match &match_state.match_presentation.overlay_atlas {
        Some(a) => a,
        None => return,
    };
    let (cam_x, cam_y) = (match_state.input.camera_x, match_state.input.camera_y);
    let (origin_y, world_height) = match_state
        .match_presentation
        .terrain_grid
        .as_ref()
        .map(|g| (g.origin_y, g.world_height))
        .unwrap_or((0.0, 1.0));

    let (viewer, fog, fog_of_war) =
        match_state
            .sim_runtime
            .presentation()
            .map_or((None, None, false), |runtime| {
                let sim = &runtime.simulation;
                let viewer = crate::app::input::commands::preferred_local_owner_name(match_state)
                    .as_deref()
                    .and_then(|name| sim.interner().get(name));
                (
                    viewer.filter(|_| {
                        platform.translucent_fog_enabled() && !match_state.sandbox_full_visibility
                    }),
                    Some(sim.fog()),
                    sim.session().game_options().fog_of_war,
                )
            });
    let terrain = match_state
        .sim_runtime
        .presentation()
        .and_then(|runtime| runtime.simulation.resolved_terrain());

    let window = overlay_body_window(terrain, atlas.art_extent(), [cam_x, cam_y], [sw, sh]);
    let overlays = &match_state.match_presentation.overlays;
    let window_entries: Vec<_> = overlays.entries_in(window).copied().collect();
    let start = bodies.len();
    let input = CellOverlayInputs {
        entries: &window_entries,
        atlas,
        names: &match_state.match_presentation.overlay_names,
        live_grid: match_state
            .sim_runtime
            .presentation()
            .and_then(|runtime| runtime.simulation.overlay_grid()),
        registry: crate::app::state::active_overlay_registry(frontend, match_state),
        rules: crate::app::state::active_rules(frontend, match_state),
        interner: match_state
            .sim_runtime
            .presentation()
            .map(|runtime| runtime.simulation.interner()),
        tiberium_types: crate::app::state::active_rules(frontend, match_state)
            .map(|rules| &rules.tiberium_types),
        terrain,
        lighting: match_state.match_presentation.lighting.grid(),
        camera: [cam_x, cam_y],
        viewport: [sw, sh],
        origin_y,
        world_height,
        viewer,
        fog,
        fog_of_war,
    };
    build_cell_overlay_bodies(&input, bodies);
    if cfg!(debug_assertions) && window != crate::render::cell_window::CellWindow::Whole {
        let mut whole = Vec::new();
        build_cell_overlay_bodies(
            &CellOverlayInputs {
                entries: overlays.as_slice(),
                ..input
            },
            &mut whole,
        );
        let windowed = &bodies[start..];
        assert!(
            windowed.len() == whole.len()
                && windowed.iter().zip(&whole).all(|(a, b)| {
                    a.cell == b.cell
                        && a.draw == b.draw
                        && bytemuck::bytes_of(&a.instance) == bytemuck::bytes_of(&b.instance)
                }),
            "the overlay window changed the overlay bodies"
        );
    }
    static DEBUG_BUCKETS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *DEBUG_BUCKETS.get_or_init(|| std::env::var("RA2_DEBUG_BRIDGE_RENDER_BUCKETS").is_ok()) {
        log::debug!("Cell overlay bodies: {}", bodies.len());
    }

    let Some(sim) = match_state
        .sim_runtime
        .presentation()
        .map(|rt| &rt.simulation)
    else {
        return;
    };

    let tree_window = terrain_object_window(terrain, [cam_x, cam_y], [sw, sh]);
    let tree_in_view = |obj: &crate::sim::terrain_object::TerrainObjectState| {
        let (screen_x, screen_y, _) = terrain_object_draw_point(obj);
        in_view(
            screen_x, screen_y, 120.0, 120.0, cam_x, cam_y, sw, sh, 120.0,
        )
    };

    let mut type_flags: BTreeMap<crate::sim::intern::InternedId, (bool, bool)> = BTreeMap::new();
    let mut type_pieces: BTreeMap<(crate::sim::intern::InternedId, i32), _> = BTreeMap::new();
    for obj in sim.terrain_objects().objects().values() {
        if !obj.is_live() {
            continue;
        }
        let (rx, ry) = obj.cell();
        if !tree_window.contains(rx, ry) {
            debug_assert!(
                !tree_in_view(obj),
                "the tree window left out a tree in view at ({rx}, {ry})"
            );
            continue;
        }

        let (screen_x, screen_y, lift_px) = terrain_object_draw_point(obj);

        if !in_view(
            screen_x, screen_y, 120.0, 120.0, cam_x, cam_y, sw, sh, 120.0,
        ) {
            continue;
        }

        let type_ref = obj.type_ref();
        let name = sim.interner().resolve(type_ref);
        let (is_animated, spawns_tiberium) = *type_flags.entry(type_ref).or_insert_with(|| {
            let terrain_type = crate::app::state::active_rules(frontend, match_state)
                .and_then(|rules| rules.terrain_object_type_case_insensitive(name));
            (
                terrain_type.is_some_and(|terrain_type| terrain_type.is_animated),
                terrain_type.is_some_and(|terrain_type| terrain_type.spawns_tiberium),
            )
        });

        let stage = is_animated.then(|| {
            sim.terrain_objects()
                .animations()
                .get(&obj.stable_id())
                .map_or(0, |animation| animation.current_frame())
        });
        let frame = terrain_draw_frame(stage, obj.health());
        let (body, shadow) = *type_pieces
            .entry((type_ref, frame))
            .or_insert_with(|| atlas.terrain_pieces(name, frame));
        if body.is_none() && shadow.is_none() {
            continue;
        }

        let depth = super::helpers::compute_sprite_depth_params_lifted(
            origin_y,
            world_height,
            screen_y,
            lift_px,
        );
        let tint: [f32; 3] = match_state
            .match_presentation
            .lighting
            .grid()
            .terrain_object_tint_for_type(obj.cell(), spawns_tiberium);

        let light_grid = match_state.match_presentation.lighting.grid();
        let palette_light = if spawns_tiberium {
            crate::render::palette_light::PaletteLight::plain(
                53,
                light_grid
                    .cell_light_at(obj.cell())
                    .map_or(1000, |l| l.top_scalar),
            )
        } else {
            crate::render::palette_light::PaletteLight::cell(light_grid, obj.cell(), false)
        };

        let Some(mut parent) = ground_order.object_draw(obj.stable_id(), SpriteEncoding::Terrain)
        else {
            continue;
        };
        use crate::app::presentation::render::draw_plan_lowering::{
            ObjectPieceInstance, ObjectTexture,
        };
        use crate::render::tactical_draw_plan::RenderZPolicy;
        use crate::render::terrain_draw::TerrainPiece;

        let point = [
            screen_x + TILE_WIDTH / 2.0,
            screen_y + TILE_HEIGHT / 2.0 - if spawns_tiberium { 16.0 } else { 0.0 },
        ];

        let render_z = if is_animated {
            RenderZPolicy::ReadOnly
        } else {
            RenderZPolicy::ReadWrite
        };
        parent.policy.render_z = render_z;
        let pieces = [(TerrainPiece::Body, body), (TerrainPiece::Shadow, shadow)]
            .into_iter()
            .filter_map(|(piece, sprite)| {
                Some(ObjectPieceInstance {
                    target: ObjectTexture::TerrainShp(piece),
                    render_z,
                    instance: native_terrain_instance(
                        sprite?,
                        piece,
                        point,
                        lift_px,
                        depth,
                        tint,
                        palette_light,
                    ),
                })
            });
        ground_objects.object(parent, pieces).static_tree = !is_animated;
    }
}

fn terrain_draw_frame(stage: Option<i32>, health: i32) -> i32 {

    stage.unwrap_or_else(|| i32::from(health < 2))
}

fn native_terrain_instance(
    sprite: &crate::render::overlay_atlas::OverlaySpriteEntry,
    piece: crate::render::terrain_draw::TerrainPiece,
    point: [f32; 2],
    lift_px: i32,
    depth: f32,
    tint: [f32; 3],
    palette_light: crate::render::palette_light::PaletteLight,
) -> SpriteInstance {
    let (gradient, class_z) = match piece {
        crate::render::terrain_draw::TerrainPiece::Body => (2, -12),
        crate::render::terrain_draw::TerrainPiece::Shadow => (0, -3),
    };
    SpriteInstance {
        position: [point[0] + sprite.offset_x, point[1] + sprite.offset_y],
        size: sprite.pixel_size,
        uv_origin: sprite.uv_origin,
        uv_size: sprite.uv_size,
        depth,
        tint,
        palette_light,
        alpha: 1.0,
        z_gradient: gradient | native_z::shp_frame_flag(sprite.extended),
        z_adjust: super::helpers::lifted_z_adjust(lift_px, class_z),
        ..Default::default()
    }
}

pub(crate) fn build_weapon_wave_instances(
    match_state: &MatchState,
    objects: &mut crate::app::presentation::render::draw_plan_lowering::PlannedObjects,
    order: &crate::app::presentation::render::draw_plan_lowering::NativeDisplayOrder,
) {
    let Some(sim) = match_state
        .sim_runtime
        .presentation()
        .map(|rt| &rt.simulation)
    else {
        return;
    };
    let observer = crate::app::input::commands::preferred_local_owner(match_state)
        .as_deref()
        .and_then(|owner| sim.interner().get(owner));
    let camera =
        [match_state.input.camera_x, match_state.input.camera_y].map(|value| value.floor() as i32);
    let rules = &match_state
        .sim_runtime
        .presentation()
        .expect("the wave owner's runtime")
        .resources
        .rules;

    let ares = rules.ares();
    let ares_frame = if ares {
        let Some(frame) = match_state.sim_runtime.frame() else {
            return;
        };
        Some(frame)
    } else {
        None
    };
    let colors = &match_state.match_presentation.house_color_map;
    let blend = move |wave: &crate::sim::wave::Wave| match ares_frame {
        Some(frame) => {
            crate::app::presentation::fire_effects::ares_wave_blend(sim, frame, rules, colors, wave)
        }
        None => crate::render::wave_geometry::WaveBlend::Native,
    };
    for (id, draw) in crate::app::presentation::fire_effects::build_weapon_wave_draws(
        sim, observer, camera, ares, blend,
    ) {
        use crate::app::presentation::render::draw_plan_lowering::ObjectBodyDraw;
        let Some(parent) = order.object_draw(id, SpriteEncoding::Plain) else {
            continue;
        };
        objects.object(parent, []).body_draw = Some(ObjectBodyDraw::Surface(
            crate::render::surface_line::SurfaceDraw::Wave(draw),
        ));
    }

}



#[cfg(all(test, tests_app_presentation_instances))]
#[path = "terrain_render_tests.rs"]
mod terrain_render_tests;

#[cfg(all(test, tests_app_presentation_instances))]
mod tests {

    #[cfg(feature = "phobos")]
    #[test]
    fn attach_effect_draw_offset_accumulates_the_matching_rules() {
        use crate::rules::art_data::ArtRegistry;
        use crate::rules::ini_parser::IniFile;
        use crate::rules::ruleset::RuleSet;

        let ini = IniFile::from_str(
            "[InfantryTypes]\n[AircraftTypes]\n[BuildingTypes]\n[Animations]\n\
             0=GLOW\n[VehicleTypes]\n0=TARGET\n\
             [TARGET]\nStrength=1000\nSpeed=6\nAttachEffect.AttachTypes=MAIN,OTHER\n\
             [AttachEffectTypes]\n0=MAIN\n1=OTHER\n\
             [MAIN]\nDuration=100\nAnimation=GLOW\n\
             Animation.DrawOffset0=4,-3\n\
             Animation.DrawOffset1=10,10\nAnimation.DrawOffset1.RequiredTypes=OTHER\n\
             [OTHER]\nDuration=100\n",
        );
        let art = IniFile::from_str("[GLOW]\nRate=900\nEnd=4\n");
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).expect("rules");
        let mut registry = ArtRegistry::from_ini(&art);
        registry.bind_anim_frame_count_for_test("GLOW", 4);
        rules.install_art_data(registry);
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let target = sim
            .spawn_object("TARGET", "Americans", 20, 20, 0, &rules)
            .expect("spawn");
        sim.advance_tick(&[], Some(&rules), None, Some(rules.overlay_registry()), 22);
        let instances = sim
            .entities()
            .get(target)
            .unwrap()
            .phobos_attach_effects()
            .instances();
        let anim = instances
            .iter()
            .find_map(|instance| instance.anim())
            .expect("MAIN animation");
        assert_eq!(
            super::attach_effect_draw_offset(
                &crate::app::presentation::frame::PresentationFrame::of_test(&sim, &rules),
                &rules,
                sim.anim(anim).unwrap()
            ),
            [14.0, 7.0],
            "the unconditional rule and the OTHER rule add"
        );

        let free_id = sim.interner().get("GLOW").expect("interned anim type");
        let world = sim.anim_absolute_coord(anim).unwrap();
        let (rx, ry, sub_x, sub_y, z) = world.to_cell_sub_z();
        let free = sim
            .spawn_anim_at_world(
                &rules,
                crate::sim::components::AnimClassSpawnDescriptor::new(
                    free_id, rx, ry, sub_x, sub_y, z,
                ),
                world,
            )
            .expect("free anim");
        assert_eq!(
            super::attach_effect_draw_offset(
                &crate::app::presentation::frame::PresentationFrame::of_test(&sim, &rules),
                &rules,
                sim.anim(free).unwrap()
            ),
            [0.0, 0.0],
            "a free animation carries no effect offset"
        );
    }

    #[test]
    fn anim_sprite_is_projected_at_its_exact_height() {
        let at = |z: i32| {
            super::anim_world_render_coords(crate::sim::anim_class::AnimWorldCoord {
                x: 10 * 256 + 128,
                y: 12 * 256 + 128,
                z,
            })
        };
        let (ground, half, level_one) = (at(0), at(52), at(104));
        assert_eq!((ground.0, ground.4), (level_one.0, 0));
        assert_eq!(level_one.4, 1, "104 leptons is height level 1");
        assert!(
            level_one.1 < half.1 && half.1 < ground.1,
            "screen Y rises with exact Z: {} < {} < {}",
            level_one.1,
            half.1,
            ground.1
        );

        assert_eq!(ground.5, 0);
        for lifted in [half, level_one] {
            assert_eq!(lifted.1 + lifted.5 as f32, ground.1);
        }
        assert_eq!(level_one.5, 15, "one level is one 15 px height step");
    }

    use super::{
        anim_instance_alpha, body_draw_skips_live_identity, ordinary_overlay_z,
        overlay_display_identity, overlay_render_identity, terrain_object_is_render_visible,
    };
    use crate::map::overlay::TerrainObject;
    use crate::render::native_z::ZGradient;
    use crate::render::tactical_draw_plan::RenderZPolicy;
    use crate::rules::art_data::ArtRegistry;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::overlay_types::OverlayTypeFlags;
    use crate::rules::overlay_types::OverlayTypeRegistry;
    use crate::rules::ruleset::RuleSet;
    use crate::rules::tiberium_type::TiberiumTypeRegistry;
    use crate::sim::intern::StringInterner;
    use crate::sim::overlay_grid::OverlayCell;
    use crate::sim::terrain_object::{
        TerrainObjectLifecycle, TerrainObjectState, TerrainObjectStore,
    };

    #[test]
    fn body_draw_skips_the_two_retail_dummy_identities() {
        let Some((ini, art_ini)) = crate::rules::retail_ini_fixture::retail_rules_and_art() else {
            return;
        };
        let registry = OverlayTypeRegistry::from_ini(&ini, Some(&art_ini));
        for (overlay_id, name) in [(0xA7, "USELESS"), (0xB2, "VEINHOLEDUMMY")] {
            assert_eq!(registry.name(overlay_id), Some(name));
            assert!(body_draw_skips_live_identity(overlay_id), "{name}");
        }
        for drawn in [0xA6, 0xA8, 0xB1, 0xB3, 0xEF] {
            assert!(!body_draw_skips_live_identity(drawn), "{drawn:#x}");
        }
    }

    #[test]
    fn gsi_04_10_render_visibility_distinguishes_unregistered_live_and_destroyed() {
        let ini = IniFile::from_str(
            "[General]\n\
             FixtureOnly=1\n\
             [InfantryTypes]\n\
             [VehicleTypes]\n0=DUMMY\n\
             [AircraftTypes]\n\
             [BuildingTypes]\n\
             [TerrainTypes]\n0=TREE01\n\
             [DUMMY]\nStrength=100\n\
             [TREE01]\nFixtureOnly=1\n",
        );
        let rules = RuleSet::from_ini(&ini).expect("rules");
        let registered = TerrainObject {
            rx: 4,
            ry: 7,
            name: "TREE01".to_string(),
        };
        let unregistered = TerrainObject {
            rx: 8,
            ry: 9,
            name: "MAPONLY".to_string(),
        };
        let mut terrain_objects = TerrainObjectStore::default();

        assert!(terrain_object_is_render_visible(&registered, None, None));
        assert!(terrain_object_is_render_visible(
            &unregistered,
            Some(&rules),
            Some(&terrain_objects),
        ));
        assert!(!terrain_object_is_render_visible(
            &registered,
            Some(&rules),
            Some(&terrain_objects),
        ));

        let mut interner = StringInterner::default();
        let stable_id = 1;
        terrain_objects
            .cell_index_mut_for_test()
            .insert((4, 7), stable_id);
        terrain_objects.objects_mut_for_test().insert(stable_id, {
            let mut terrain =
                TerrainObjectState::for_test(stable_id, interner.intern("TREE01"), 4, 7);
            terrain.set_health_for_test(10);
            terrain.set_max_health_for_test(10);
            terrain.set_occupation_bits_for_test(7);
            terrain
        });
        assert!(terrain_object_is_render_visible(
            &registered,
            Some(&rules),
            Some(&terrain_objects),
        ));

        terrain_objects
            .objects_mut_for_test()
            .get_mut(&stable_id)
            .unwrap()
            .set_lifecycle_for_test(TerrainObjectLifecycle::Destroyed);
        assert!(!terrain_object_is_render_visible(
            &registered,
            Some(&rules),
            Some(&terrain_objects),
        ));
    }

    #[test]
    fn ordinary_overlay_depth_uses_native_wall_and_nonwall_call_arguments() {

        let registry = OverlayTypeRegistry::from_ini(
            &IniFile::from_str(
                "[OverlayTypes]\n0=WALL\n1=FLAT\n2=UPRIGHT\n3=ROCK\n4=ORE\n\
                 [WALL]\nWall=yes\n[FLAT]\n[UPRIGHT]\nDrawFlat=no\n\
                 [ROCK]\nDrawFlat=no\nIsARock=yes\n[ORE]\nTiberium=yes\nDrawFlat=no\n",
            ),
            None,
        );
        for (id, gradient, class_term) in [
            (0, ZGradient::Vertical, -2),
            (1, ZGradient::Flat, -2),
            (2, ZGradient::Vertical, -17),
            (3, ZGradient::Vertical, -2),
            (4, ZGradient::Flat, -2),
        ] {

            for level in [0u8, 1, 4, 14, 0xFF] {
                let depth = ordinary_overlay_z(id, registry.flags(id), 0, level).unwrap();
                assert_eq!(depth.render_z, RenderZPolicy::ReadWrite);
                assert_eq!(
                    depth.gradient, gradient,
                    "ordinary overlays have no BUILDNGZ"
                );
                assert_eq!(
                    depth.z_adjust as i32,
                    class_term - i32::from(level as i8) * 15
                );
            }
        }
    }

    #[test]
    fn retail_slope_bodies_use_read_write_depth() {

        let Some((ini, art_ini)) = crate::rules::retail_ini_fixture::retail_rules_and_art() else {
            return;
        };
        let registry = OverlayTypeRegistry::from_ini(&ini, Some(&art_ini));
        for name in ["TIB01", "DUMMYOLD"] {
            let id = registry.id_for_name(name).expect("retail overlay");
            assert!(!body_draw_skips_live_identity(id));
            for slope in 0..=4 {
                let depth = ordinary_overlay_z(id, registry.flags(id), slope, 5).unwrap();
                assert_eq!(
                    depth.render_z,
                    RenderZPolicy::ReadWrite,
                    "{name}, slope{slope}"
                );
                assert_eq!(
                    depth.shape.map(|shape| shape.offset),
                    (slope != 0).then_some(if id == 0x7E { [30, -2] } else { [0, 0] }),
                    "{name}, slope{slope}"
                );
            }
        }
    }

    #[test]
    fn vein_flags_do_not_bypass_depth_or_select_a_shape() {

        for flags in [
            OverlayTypeFlags {
                is_veins: true,
                ..Default::default()
            },
            OverlayTypeFlags {
                is_veinhole_monster: true,
                ..Default::default()
            },
        ] {
            for slope in 0..=4 {
                let depth = ordinary_overlay_z(0, Some(&flags), slope, 5).unwrap();
                assert_eq!(depth.render_z, RenderZPolicy::ReadWrite);
                assert!(depth.shape.is_none());
            }
        }
    }

    #[test]
    fn wall_overlay_convert_reads_shroud_a_like_other_overlays() {
        let grid = crate::map::lighting::CellLightGrid::new();
        let wall = OverlayTypeFlags {
            wall: true,
            ..Default::default()
        };
        let light = super::ordinary_overlay_palette_light(0, Some(&wall), &grid, (3, 4));
        assert_eq!(
            (light.rows(), light.brightness()),
            (53, 1000),
            "current-house ColorScheme Convert at the cell scalar"
        );
        let stone = [150, 110, 90];

        assert_eq!(light.rgb565(stone, 100, 2), 0, "unexplored shroud");
        assert_ne!(light.rgb565(stone, 100, 127), 0, "explored ground");
        for other in [
            OverlayTypeFlags::default(),
            OverlayTypeFlags {
                tiberium: true,
                ..Default::default()
            },
        ] {
            let light = super::ordinary_overlay_palette_light(0, Some(&other), &grid, (3, 4));
            assert_eq!(light.rgb565(stone, 100, 2), 0);
        }
    }

    #[test]
    fn x_pal_overlay_arm_keys_on_index_0x7e_not_is_veins() {
        let mut grid = crate::map::lighting::CellLightGrid::new();
        grid.insert_profiled_light((3, 4), [1.5, 0.5, 0.5], 0.75);
        let veins = OverlayTypeFlags {
            is_veins: true,
            ..Default::default()
        };
        assert_eq!(
            super::ordinary_overlay_palette_light(0x7E, None, &grid, (3, 4)),
            crate::render::palette_light::PaletteLight::plain(53, 750)
        );
        assert_eq!(
            super::ordinary_overlay_palette_light(0x7D, Some(&veins), &grid, (3, 4)),
            crate::render::palette_light::PaletteLight::cell(&grid, (3, 4), false)
        );
    }

    #[test]
    fn rubble_draws_only_from_the_cell_recording_a_type_with_art() {
        let mut rules = RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n0=RUIN\n1=BARE\n",
        ))
        .unwrap();
        rules.set_building_rubble_art_for_test(
            "RUIN",
            crate::rules::building_rubble::RubbleArt {
                shp: "ruin.shp".into(),
                body_frame: 3,
                shadow_frame: 7,
                picture: None,
            },
        );
        let mut interner = crate::sim::intern::StringInterner::new();
        let ruin = interner.intern("RUIN");
        let bare = interner.intern("BARE");
        let cell = |rubble_building_type| OverlayCell {
            overlay_id: Some(crate::sim::overlay_grid::RUBBLE_OVERLAY_INDEX),
            overlay_data: 0,
            wall_owner: None,
            rubble_building_type,
        };
        let key = |live: OverlayCell| {
            super::rubble_sprite_key(Some(&live), Some(&rules), Some(&interner))
        };
        assert_eq!(
            key(cell(Some(ruin))),
            Some(crate::render::overlay_atlas::rubble_key("RUIN.SHP", 3))
        );
        assert_eq!(key(cell(None)), None, "other foundation cells");
        assert_eq!(key(cell(Some(bare))), None, "no rubble art bound");
    }

    #[test]
    fn gsi_04_13_low_overlay_renderer_follows_live_identity_through_terminal_collapse() {
        let mut live = OverlayCell {
            overlay_id: Some(0x50),
            overlay_data: 0xA5,
            wall_owner: None,
            rubble_building_type: None,
        };

        assert_eq!(overlay_render_identity(0x4A, 7, None), Some((0x4A, 7)));
        assert_eq!(
            overlay_render_identity(0x4A, 7, Some(&live)),
            Some((0x50, 0xA5)),
            "first-damaged low bridge must select the live overlay variant"
        );

        live.overlay_id = Some(0x64);
        assert_eq!(
            overlay_render_identity(0x4A, 7, Some(&live)),
            Some((0x64, 0xA5)),
            "terminal collapse remains a drawable overlay identity"
        );

        live.overlay_id = Some(0x4D);
        assert_eq!(
            overlay_render_identity(0x4A, 7, Some(&live)),
            Some((0x4D, 0xA5)),
            "repair art must follow the live healthy variant"
        );

        live.overlay_id = None;
        assert_eq!(overlay_render_identity(0x4A, 7, Some(&live)), None);

        live.overlay_id = Some(6);
        assert_eq!(
            overlay_render_identity(5, 3, Some(&live)),
            None,
            "ordinary overlays retain exact identity matching"
        );
    }

    #[test]
    fn resource_display_selection_preserves_live_density_for_flat_and_slope_cells() {
        let mut text = String::from(
            "[Tiberiums]\n0=Riparius\n1=Cruentus\n\
             [Riparius]\nImage=1\n\
             [Cruentus]\nImage=2\n\
             [OverlayTypes]\n",
        );
        let mut resource_names = Vec::new();
        for overlay_id in 0..=121 {
            let name = match overlay_id {
                27..=38 => format!("GEM{:02}", overlay_id - 26),
                102..=121 => format!("TIB{:02}", overlay_id - 101),
                _ => format!("FILL{overlay_id:03}"),
            };
            text.push_str(&format!("{overlay_id}={name}\n"));
            if matches!(overlay_id, 27..=38 | 102..=121) {
                resource_names.push(name);
            }
        }
        for name in resource_names {
            text.push_str(&format!("[{name}]\nTiberium=yes\n"));
        }
        let ini = IniFile::from_str(&text);
        let overlays = OverlayTypeRegistry::from_ini(&ini, None);
        let tiberiums = TiberiumTypeRegistry::from_ini(&ini);
        let tib12 = overlays.id_for_name("TIB12").expect("TIB12");
        let tib01 = overlays.id_for_name("TIB01").expect("TIB01");
        let tib05 = overlays.id_for_name("TIB05").expect("TIB05");
        let tib15 = overlays.id_for_name("TIB15").expect("TIB15");
        let gem12 = overlays.id_for_name("GEM12").expect("GEM12");
        let gem01 = overlays.id_for_name("GEM01").expect("GEM01");
        let non_tiberium = overlays.id_for_name("FILL000").expect("FILL000");

        assert_eq!(
            overlay_display_identity(tib12, 8, 4, 7, Some(0), Some(&overlays), Some(&tiberiums),),
            Some((tib05, 8))
        );
        assert_eq!(
            overlay_display_identity(gem12, 11, 0, 7, Some(0), Some(&overlays), Some(&tiberiums),),
            Some((gem01, 11))
        );
        assert_eq!(
            overlay_display_identity(tib12, 8, 4, 7, Some(2), Some(&overlays), Some(&tiberiums),),
            Some((tib15, 8)),
            "slope2 selects its first extra image without changing live density"
        );
        assert_eq!(
            overlay_display_identity(
                non_tiberium,
                9,
                4,
                7,
                Some(0),
                Some(&overlays),
                Some(&tiberiums),
            ),
            Some((non_tiberium, 9)),
            "non-resource overlays remain unchanged"
        );
        assert_eq!(
            overlay_display_identity(
                tib12,
                8,
                u16::MAX,
                1,
                Some(0),
                Some(&overlays),
                Some(&tiberiums),
            ),
            Some((tib01.checked_sub(1).expect("registered base - 1"), 8)),
            "signed base-relative display selection must not change live density state"
        );
    }

    #[test]
    fn translucent_yes_divides_the_loaded_end_and_wins_over_translucency() {

        let ini = IniFile::from_str(
            "[SMKPUFF]\n\
             Translucent=yes\n\
             Translucency=50\n\
             [SHADOWED]\n\
             Translucent=yes\n\
             Shadow=yes\n\
             [CAPPED]\n\
             Translucent=yes\n\
             End=10\n",
        );
        let mut reg = ArtRegistry::from_ini(&ini);
        reg.bind_anim_frame_count_for_test("SMKPUFF", 10);

        let smoke = reg.anim_runtime_config("SMKPUFF");
        assert_eq!(anim_instance_alpha(smoke, 0, 10), 1.0);
        assert_eq!(anim_instance_alpha(smoke, 9, 10), 0.25);

        let shadowed = reg.anim_runtime_config("SHADOWED");
        assert_eq!(anim_instance_alpha(shadowed, 2, 20), 1.0);
        assert_eq!(anim_instance_alpha(shadowed, 5, 20), 0.5);

        let capped = reg.anim_runtime_config("CAPPED");
        assert_eq!(anim_instance_alpha(capped, 5, 100), 0.5);
    }

    #[test]
    fn rubble_anchor_at_the_cull_margin_stays_in_the_body_window() {
        use crate::render::cell_window::ArtExtent;

        let art = ArtExtent {
            left: -150.0,
            top: -200.0,
            right: 150.0,
            bottom: 40.0,
        };
        let (camera, viewport) = ([0.0, 0.0], [600.0, 400.0]);

        let (rx, ry) = (5, 24);
        let (x, y) = crate::map::terrain::iso_to_screen(rx, ry, 0);
        let y = y + super::super::bridges::cell_overlay_y_offset(
            crate::sim::overlay_grid::RUBBLE_OVERLAY_INDEX,
            0,
            0,
        );
        assert!(super::super::helpers::in_view(
            x,
            y,
            300.0,
            300.0,
            camera[0],
            camera[1],
            viewport[0],
            viewport[1],
            300.0
        ));
        assert!(super::overlay_body_window(None, art, camera, viewport).contains(rx, ry));
    }

    #[test]
    fn a_tree_at_the_cull_limit_stays_in_the_tree_window() {
        use crate::sim::terrain_object::TerrainObjectState;
        let (camera, viewport) = ([0.0f32, 0.0], [600.0f32, 400.0]);
        let window = super::terrain_object_window(None, camera, viewport);
        let in_view = |rx, ry| {
            let tree = TerrainObjectState::for_test(1, Default::default(), rx, ry);
            let (x, y, _) = super::terrain_object_draw_point(&tree);
            super::super::helpers::in_view(
                x,
                y,
                120.0,
                120.0,
                camera[0],
                camera[1],
                viewport[0],
                viewport[1],
                120.0,
            )
        };

        assert!(in_view(5, 12));
        assert!(window.contains(5, 12));
        assert!(!in_view(5, 60));
        assert!(!window.contains(5, 60));
    }
}

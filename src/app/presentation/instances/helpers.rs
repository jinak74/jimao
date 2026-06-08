use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::presentation::frame::ObjectRecord;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::map::entities::EntityCategory;
use crate::map::terrain;
use crate::render::batch::DepthAxis;
use crate::render::native_z;
use crate::sim::components::Position;
use crate::sim::intern::InternedId;
use crate::sim::vision::FogState;
use crate::ui::game_screen::GameScreen;

pub(crate) fn tactical_entity_encounter_order(
    sim: &crate::sim::world::Simulation,
    rules: Option<&crate::rules::ruleset::RuleSet>,
) -> Vec<u64> {
    display_draw_ids(sim, rules)
        .into_iter()
        .filter(|&id| sim.entities().contains(id))
        .collect()
}

pub(crate) fn display_draw_ids(
    sim: &crate::sim::world::Simulation,
    rules: Option<&crate::rules::ruleset::RuleSet>,
) -> Vec<u64> {
    sim.display_draw_order(rules)
        .into_iter()
        .map(|(_, id)| id)
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TacticalEntityPurpose {
    Drawing,

    Extras,

    ScreenSelection,
}

fn disguise_owner_visible(
    sim: crate::sim::world::ClientWorld<'_>,
    entity: &crate::sim::game_entity::GameEntity,
    local_owner_id: Option<InternedId>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    owner_is_allied: bool,
) -> bool {
    #[cfg(feature = "phobos")]
    if let Some(rules) = rules {
        use crate::rules::phobos_shields::AffectedHouse;
        let flags = rules.phobos_draw_globals().disguise_blinking_visibility;
        let campaign = !sim.session().game_mode_nonzero();
        let player_controlled = campaign
            && sim
                .houses()
                .get(&entity.owner())
                .is_some_and(|house| house.is_human() || house.player_control());
        return if player_controlled {
            (flags.contains(AffectedHouse::ALLIES) && owner_is_allied)
                || flags.contains(AffectedHouse::OWNER)
        } else {
            local_owner_id.is_none_or(|observer| {
                crate::sim::combat::can_target_house(
                    flags,
                    observer,
                    entity.owner(),
                    sim.houses(),
                    sim.house_alliances(),
                    sim.interner(),
                )
            })
        };
    }
    let _ = (sim, entity, local_owner_id, rules, owner_is_allied);
    sim.house_is_human_player(entity.owner())
}

pub(crate) fn observer_draw_context(
    sim: crate::sim::world::ClientWorld<'_>,
    entity: &crate::sim::game_entity::GameEntity,
    local_owner: Option<&str>,
    local_owner_id: Option<InternedId>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
) -> crate::render::draw_state::ObserverDrawContext {

    let alliances = sim.house_alliances();
    let owner = entity.owner();
    let owner_name = sim.interner().resolve(owner);
    let observer = local_owner.map(|name| (local_owner_id, name));
    let allied = observer.is_some_and(|observer| match observer {
        (Some(id), _) => alliances.is_allied(sim.interner(), id, owner),
        (None, name) => crate::map::houses::is_allied_with(alliances.as_map(), name, owner_name),
    });
    let object = rules.and_then(|r| sim.interner().object_type(entity.type_ref(), r));
    let disguise_cell = entity
        .seldom
        .disguise
        .as_ref()
        .filter(|disguise| disguise.is_disguised())
        .and(sim.resolved_terrain())
        .map(|terrain| {

            let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(terrain);
            let cell = crate::sim::movement::ground_pose::query_object_cell(
                &cells,
                crate::sim::movement::ground_pose::position_world_coord(&entity.position),
            );
            cells.coord(cell)
        });
    let disguise_owner_visible = disguise_owner_visible(sim, entity, local_owner_id, rules, allied);
    crate::render::draw_state::ObserverDrawContext {
        owner_is_allied: allied,
        owner_is_mutually_allied: allied
            && observer.is_some_and(|observer| match observer {
                (Some(id), _) => alliances.is_allied(sim.interner(), owner, id),
                (None, name) => {
                    crate::map::houses::is_allied_with(alliances.as_map(), owner_name, name)
                }
            }),
        observer_present: local_owner_id.is_some(),
        detects_cloak: local_owner_id
            .is_some_and(|observer| sim.fog().senses_object_for_house(observer, entity)),
        cloaking_stages: rules.map_or_else(
            || crate::rules::ruleset::GeneralRules::default().cloaking_stages,
            |r| {
                object.map_or(r.general.cloaking_stages, |object| {
                    object.cloaking_stages(r.general.cloaking_stages)
                })
            },
        ),
        invisible: object.is_some_and(|obj| {
            obj.invisible
                || (entity.category() == EntityCategory::Structure && obj.invisible_in_game)
        }),
        is_campaign: !sim.session().game_mode_nonzero(),
        owner_is_current_player: sim.house_is_human_player(entity.owner()),
        disguise_owner_visible,
        disguise_cell_present: disguise_cell.is_some(),
        detects_disguise: local_owner_id
            .zip(disguise_cell)
            .is_some_and(|(observer, cell)| {
                sim.fog()
                    .detects_disguise_for_house(observer, cell.0 as u16, cell.1 as u16)
            }),
        drawn_voxel: None,
        double_thick_building: entity.category() == EntityCategory::Structure
            && object.zip(rules).is_some_and(|(obj, rules)| {
                rules
                    .art()
                    .resolve_metadata_entry(sim.interner().resolve(entity.type_ref()), &obj.image)
                    .is_some_and(|art| art.building_double_thick)
            }),
    }
}

pub(super) fn unit_draw_type_ref(
    entity: &ObjectRecord,
    interner: &crate::sim::intern::StringInterner,
    rules: Option<&crate::rules::ruleset::RuleSet>,
) -> InternedId {
    let original = entity.type_ref();
    let Some(rules) = rules else { return original };
    if entity.category() == EntityCategory::Unit
        && interner
            .object_type(original, rules)
            .is_some_and(|object| object.harvester)
        && let Some(unloading) = entity.display_type_override.image()
        && interner.object_type(unloading, rules).is_some()
    {
        unloading
    } else {
        original
    }
}

pub(crate) fn drawn_type_uses_voxel(
    entity: &ObjectRecord,
    type_id: &str,
    interner: &crate::sim::intern::StringInterner,
    rules: Option<&crate::rules::ruleset::RuleSet>,
) -> bool {
    if type_id == interner.resolve(entity.type_ref()) {
        return entity.is_voxel();
    }
    let Some(rules) = rules else {
        return entity.is_voxel();
    };
    if rules
        .terrain_object_type_case_insensitive(type_id)
        .is_some()
    {
        return rules.art().get(type_id).is_some_and(|art| art.voxel);
    }
    rules
        .object(type_id)
        .and_then(|object| rules.art().resolve_metadata_entry(type_id, &object.image))
        .map_or(entity.is_voxel(), |art| art.voxel)
}

pub(crate) fn tactical_entity_admission(
    purpose: TacticalEntityPurpose,
    entity: &ObjectRecord,
    local_owner_id: Option<InternedId>,
    fog: &FogState,
    ignore_visibility: bool,
    current_frame: u32,
    remap_row: u32,
    observer: crate::render::draw_state::ObserverDrawContext,
) -> Option<crate::render::draw_state::DrawDecision> {

    if (entity.category() == EntityCategory::Structure && !entity.lifecycle.object_alive())

        || (purpose != TacticalEntityPurpose::ScreenSelection
            && entity.category() == EntityCategory::Structure
            && !ignore_visibility
            && local_owner_id
                .is_some_and(|viewer| fog.is_object_fogged(viewer, entity.stable_id())))

        || (purpose == TacticalEntityPurpose::Drawing
            && entity.place.structure.is_some_and(|art| art.invisible_in_game))

        || (purpose == TacticalEntityPurpose::Drawing && entity.in_tube)

        || entity.lifecycle.in_limbo()
        || entity.passenger_role.is_inside_transport()

        || (purpose == TacticalEntityPurpose::ScreenSelection
            && entity.category() == EntityCategory::Unit
            && entity.unit_deploying())
    {
        return None;
    }
    let decision = crate::render::draw_state::DrawState::for_entity(
        entity,
        current_frame,
        remap_row,
        observer,
    );
    decision.visible.then_some(decision)
}

pub(crate) fn tactical_screen_entity_encounter_order(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> Vec<u64> {
    tactical_bounded_entity_encounter_order(
        platform,
        renderer,
        screen,
        match_state,
        persistence,
        false,
    )
}

pub(crate) fn tactical_band_preflight_entity_encounter_order(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> Vec<u64> {
    tactical_bounded_entity_encounter_order(
        platform,
        renderer,
        screen,
        match_state,
        persistence,
        true,
    )
}

fn tactical_bounded_entity_encounter_order(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    persistence: &PersistenceState,
    bulk_register_live_buildings: bool,
) -> Vec<u64> {
    let Some(sim) = match_state
        .sim_runtime
        .presentation()
        .map(|rt| &rt.simulation)
    else {
        return Vec::new();
    };
    let local_owner = crate::app::input::commands::preferred_local_owner_name(match_state);

    let Some(frame) = match_state.sim_runtime.frame() else {
        return Vec::new();
    };
    let zoom = match_state.input.zoom_level.max(f32::EPSILON);

    let margin = 32.0 / zoom;

    let (left_px, top_px, width_px, height_px) = crate::app::input::camera::tactical_viewport_px(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        persistence,
    );
    let left = match_state.input.camera_x + left_px as f32 / zoom;
    let top = match_state.input.camera_y + top_px as f32 / zoom;
    let min_x = left - margin;
    let min_y = top - margin;
    let max_x = left + width_px as f32 / zoom + margin;
    let max_y = top + height_px as f32 / zoom + margin;
    let local_owner_id = local_owner
        .as_deref()
        .and_then(|owner| sim.interner().get(owner));

    compose_tactical_screen_entity_encounter_order(
        sim,
        frame,
        &match_state.match_presentation.unit_motion,
        (min_x, min_y, max_x, max_y),
        local_owner_id,
        match_state.sandbox_full_visibility,
        bulk_register_live_buildings,
    )
}

fn compose_tactical_screen_entity_encounter_order(
    sim: &crate::sim::world::Simulation,
    frame: &crate::app::presentation::frame::PresentationFrame,
    unit_motion: &crate::app::presentation::unit_motion::UnitMotion,
    bounds: (f32, f32, f32, f32),
    local_owner_id: Option<InternedId>,
    ignore_visibility: bool,
    bulk_register_live_buildings: bool,
) -> Vec<u64> {
    let (min_x, min_y, max_x, max_y) = bounds;

    let mut candidates: Vec<u64> = frame
        .display_order()
        .ordered()
        .iter()
        .map(|&(_, id)| id)
        .filter(|&id| frame.contains(id))
        .collect();

    if bulk_register_live_buildings {
        candidates.extend(frame.structures().filter_map(|entity| {
            sim.display_layers()
                .layer_of(entity.stable_id())
                .is_none()
                .then_some(entity.stable_id())
        }));
    }
    candidates
        .into_iter()
        .filter(|id| {
            frame.object(*id).is_some_and(|entity| {
                let admitted = if bulk_register_live_buildings
                    && entity.category() == EntityCategory::Structure
                {
                    entity.lifecycle.object_alive() && !entity.lifecycle.in_limbo()
                } else {
                    tactical_entity_admission(
                        TacticalEntityPurpose::ScreenSelection,
                        entity,
                        local_owner_id,
                        sim.fog(),
                        ignore_visibility,
                        sim.session().binary_frame(),
                        0,
                        entity.seen.observer,
                    )
                    .is_some()
                };
                if !admitted {
                    return false;
                }

                let [x, y] = unit_motion.painted_anchor(*id).unwrap_or_else(|| {
                    let [x, y] = entity.pose.screen;
                    [x, y - entity.pose.visual_lift]
                });
                x >= min_x && x <= max_x && y >= min_y && y <= max_y
            })
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CellVisibilityState {
    Visible,
    Shrouded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EntityDrawBand {
    Ground,
    Air,
    Top,
}

pub(crate) fn layer_draw_band(
    layer: crate::sim::world::display_layers::DisplayLayer,
) -> Option<EntityDrawBand> {
    use crate::sim::world::display_layers::DisplayLayer;
    match layer {
        DisplayLayer::GROUND => Some(EntityDrawBand::Ground),
        DisplayLayer::AIR => Some(EntityDrawBand::Air),
        DisplayLayer::TOP => Some(EntityDrawBand::Top),
        _ => None,
    }
}

pub(crate) fn drawn_display_entities(
    frame: &crate::app::presentation::frame::PresentationFrame,
) -> impl Iterator<
    Item = (
        &crate::app::presentation::frame::ObjectRecord,
        EntityDrawBand,
    ),
> {
    frame
        .display_order()
        .ordered()
        .iter()
        .filter_map(|&(layer, id)| Some((frame.object(id)?, layer_draw_band(layer)?)))
}

pub(crate) fn ground_sort_row(entity: &ObjectRecord, drawn_row_y: f32) -> f32 {
    drawn_row_y + crate::render::locomotor_visual::height_lift_px(entity)
}

pub(crate) fn compute_sprite_depth(
    presentation: &MatchPresentationState,
    screen_y: f32,
    z: u8,
) -> f32 {
    let axis = depth_axis(presentation);
    compute_sprite_depth_params(axis.origin_y, axis.world_height, screen_y, z)
}

pub(crate) fn depth_axis(presentation: &MatchPresentationState) -> DepthAxis {
    presentation
        .terrain_grid
        .as_ref()
        .map(|g| DepthAxis {
            origin_y: g.origin_y,
            world_height: g.world_height,
        })
        .unwrap_or(DepthAxis::NONE)
}

pub(crate) fn compute_sprite_depth_params(
    origin_y: f32,
    world_height: f32,
    screen_y: f32,
    z: u8,
) -> f32 {
    let iso_row: f32 = screen_y + f32::from(z as i8) * terrain::HEIGHT_STEP;
    native_z::depth_for_row(iso_row, origin_y, world_height)
}

pub(crate) fn compute_sprite_depth_params_lifted(
    origin_y: f32,
    world_height: f32,
    screen_y: f32,
    lift_px: i32,
) -> f32 {
    native_z::depth_for_row(screen_y + lift_px as f32, origin_y, world_height)
}

pub(crate) fn lifted_z_adjust(lift_px: i32, class_term: i32) -> f32 {
    (class_term - lift_px) as f32
}

pub(crate) const ANIM_DRAW_DEPTH_BIAS_PX: i32 = -2;

pub(crate) fn apply_shape_z_adjust(depth: f32, z_adjust_px: i32, world_height: f32) -> f32 {
    (depth + z_adjust_px as f32 / world_height.max(1.0)).clamp(0.001, 0.999)
}

pub(crate) fn object_shown_to_local_owner(
    local_owner: Option<&str>,
    local_owner_id: Option<InternedId>,
    fog: &FogState,
    alliances: &crate::map::houses::HouseAllianceMap,
    pos: &Position,
    owner: &str,
    current_sight_only: bool,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> bool {
    let Some(local_owner) = local_owner else {
        return true;
    };
    crate::map::houses::is_allied_with(alliances, local_owner, owner)
        || fog.shows_objects_to(
            local_owner_id.unwrap_or_default(),
            pos.rx(),
            pos.ry(),
            current_sight_only,
            terrain,
        )
}

pub(crate) fn translucent_fog_conceals_cell(
    viewer: Option<InternedId>,
    fog: Option<&FogState>,
    rx: u16,
    ry: u16,
    fog_of_war: bool,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> bool {
    let (Some(viewer), Some(fog)) = (viewer, fog) else {
        return false;
    };
    !fog.shows_objects_to(viewer, rx, ry, fog_of_war, terrain)
}

pub(crate) fn translucent_fog_viewer(
    platform: &PlatformState,
    match_state: &MatchState,
    sim: &crate::sim::world::Simulation,
) -> Option<InternedId> {
    if !platform.translucent_fog_enabled() || match_state.sandbox_full_visibility {
        return None;
    }
    let name = crate::app::input::commands::preferred_local_owner_name(match_state)?;
    sim.interner().get(&name)
}

pub(crate) fn translucent_fog_conceals(
    sim: &crate::sim::world::Simulation,
    viewer: InternedId,
    position: &Position,
    owner: InternedId,
) -> bool {
    let interner = sim.interner();
    !object_shown_to_local_owner(
        Some(interner.resolve(viewer)),
        Some(viewer),
        sim.fog(),
        sim.house_alliances().as_map(),
        position,
        interner.resolve(owner),
        sim.session().game_options().fog_of_war,
        sim.resolved_terrain(),
    )
}

pub(crate) fn translucent_fog_conceals_bullet(
    sim: &crate::sim::world::Simulation,
    frame: &crate::app::presentation::frame::PresentationFrame,
    bullet: &crate::sim::projectile::Projectile,
    coord: [i32; 3],
    local_owner: Option<&str>,
    viewer: Option<InternedId>,
    fog_of_war: bool,
) -> bool {
    let source_owner = frame
        .object(bullet.source_id())
        .map(|entity| sim.interner().resolve(entity.owner()));
    let allied = source_owner.is_some_and(|owner| {
        local_owner.is_some_and(|local| {
            crate::map::houses::is_allied_with(sim.house_alliances().as_map(), local, owner)
        })
    });
    if allied {
        return false;
    }
    let cell = lepton_cell(coord[0], coord[1]);
    translucent_fog_conceals_cell(
        viewer,
        Some(sim.fog()),
        cell.0,
        cell.1,
        fog_of_war,
        sim.resolved_terrain(),
    )
}

pub(crate) fn lepton_cell(x: i32, y: i32) -> (u16, u16) {
    (
        (x / 256).clamp(0, i32::from(u16::MAX)) as u16,
        (y / 256).clamp(0, i32::from(u16::MAX)) as u16,
    )
}

pub(crate) fn is_superweapon_effect_anim(
    name: &str,
    general: &crate::rules::ruleset::GeneralRules,
) -> bool {
    name.eq_ignore_ascii_case("NUKEBALL")
        || name.eq_ignore_ascii_case(&general.chrono_placement_anim)
        || name.eq_ignore_ascii_case(&general.chrono_blast_anim)
        || name.eq_ignore_ascii_case(&general.chrono_blast_dest_anim)
        || name.eq_ignore_ascii_case(&general.dominator_first_anim)
        || name.eq_ignore_ascii_case(&general.dominator_second_anim)
        || name.eq_ignore_ascii_case(&general.iron_curtain_invoke_anim)
        || name.eq_ignore_ascii_case(&general.force_shield_invoke_anim)
        || name.eq_ignore_ascii_case(&general.weather_con_bolt_explosion)
        || general
            .weather_con_clouds
            .iter()
            .any(|anim| name.eq_ignore_ascii_case(anim))
        || general
            .weather_con_bolts
            .iter()
            .any(|anim| name.eq_ignore_ascii_case(anim))
}

pub(crate) fn cell_visibility_for_local_owner(
    local_owner_id: Option<InternedId>,
    fog: Option<&FogState>,
    rx: u16,
    ry: u16,
    ignore_visibility: bool,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> CellVisibilityState {
    if ignore_visibility {
        return CellVisibilityState::Visible;
    }
    let Some(local_owner_id) = local_owner_id else {
        return CellVisibilityState::Visible;
    };
    let Some(fog) = fog else {
        return CellVisibilityState::Visible;
    };
    let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::isolated);
    if cell_revealed(fog, local_owner_id, (rx, ry), cells.as_ref()) {
        CellVisibilityState::Visible
    } else {
        CellVisibilityState::Shrouded
    }
}

pub(super) fn cell_revealed(
    fog: &FogState,
    viewer: InternedId,
    cell: (u16, u16),
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> bool {

    cells.map_or_else(
        || fog.is_cell_revealed(viewer, cell.0, cell.1),
        |cells| !crate::sim::vision::cell_is_shrouded(fog, cells, viewer, cell),
    )
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TacticalAdmission {
    pub(crate) corner: [f32; 2],
    pub(crate) size: [f32; 2],
}

impl TacticalAdmission {

    pub(crate) fn at(camera: [f32; 2], origin: [f32; 2], size: [f32; 2]) -> Self {
        Self {
            corner: [camera[0] + origin[0], camera[1] + origin[1]],
            size,
        }
    }

    pub(crate) fn of(camera: [f32; 2], tactical: [u32; 4], zoom: f32) -> Self {
        let [x, y, width, height] = tactical.map(|v| v as f32 / zoom);
        Self::at(camera, [x, y], [width, height])
    }

    pub(crate) fn of_state(
        platform: &PlatformState,
        renderer: &RendererState,
        screen: &GameScreen,
        match_state: &MatchState,
        persistence: &PersistenceState,
    ) -> Self {
        let input = &match_state.input;
        let (x, y, width, height) = crate::app::input::camera::tactical_viewport_px(
            platform,
            renderer,
            screen,
            &match_state.match_presentation,
            persistence,
        );
        Self::of(
            [input.camera_x, input.camera_y],
            [x, y, width, height],
            input.zoom_level,
        )
    }
}

pub(in crate::app::presentation) fn projection_admitted(
    point: [f32; 2],
    view: TacticalAdmission,
) -> bool {
    let [x, y] = [point[0] - view.corner[0], point[1] - view.corner[1]];
    x >= -360.0 && x <= view.size[0] + 360.0 && y >= -180.0 && y <= view.size[1] + 180.0
}

pub(crate) fn in_view(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    cam_x: f32,
    cam_y: f32,
    sw: f32,
    sh: f32,
    m: f32,
) -> bool {
    x + w >= cam_x - m && x <= cam_x + sw + m && y + h >= cam_y - m && y <= cam_y + sh + m
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PassByWindow {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl PassByWindow {
    const MARGIN: f32 = 360.0 + super::shp::BUILDING_SLOT_WINDOW_SLACK;

    pub(crate) fn around(views: impl IntoIterator<Item = [f32; 4]>) -> Self {
        let [left, top, right, bottom] = views.into_iter().fold(
            [
                f32::INFINITY,
                f32::INFINITY,
                f32::NEG_INFINITY,
                f32::NEG_INFINITY,
            ],
            |[left, top, right, bottom], view| {
                [
                    left.min(view[0]),
                    top.min(view[1]),
                    right.max(view[2]),
                    bottom.max(view[3]),
                ]
            },
        );
        Self {
            left: left - Self::MARGIN,
            top: top - Self::MARGIN,
            right: right + Self::MARGIN,
            bottom: bottom + Self::MARGIN,
        }
    }

    pub(crate) fn of(
        platform: &PlatformState,
        renderer: &RendererState,
        screen: &GameScreen,
        match_state: &MatchState,
        persistence: &PersistenceState,
        building_view: Option<crate::app::presentation::target_lines::TacticalViewport>,
    ) -> Self {
        let input = &match_state.input;
        let camera = [input.camera_x, input.camera_y];
        let zoom = input.zoom_level;
        let (centring_width, centring_height) = crate::app::input::camera::tactical_centring_size(
            platform,
            renderer,
            screen,
            &match_state.match_presentation,
            persistence,
        );
        let from_camera = |width: u32, height: u32| {
            [
                camera[0],
                camera[1],
                camera[0] + width as f32 / zoom,
                camera[1] + height as f32 / zoom,
            ]
        };
        let buildings = building_view.map(|view| {
            let [x, y] = view.camera.map(|v| v as f32);
            [x, y, x + view.clip[2] as f32, y + view.clip[3] as f32]
        });
        Self::around(
            [
                from_camera(centring_width, centring_height),
                from_camera(
                    renderer.render_width(screen),
                    renderer.render_height(screen),
                ),
            ]
            .into_iter()
            .chain(buildings),
        )
    }

    pub(crate) fn reaches(
        &self,
        span: crate::app::presentation::display_members::ScreenSpan,
    ) -> bool {
        span.x >= self.left
            && span.x <= self.right
            && span.bottom >= self.top
            && span.top <= self.bottom
    }
}

#[cfg(all(test, tests_app_presentation_instances))]
mod tests {
    use super::*;
    use crate::render::locomotor_visual::screen_position;
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::movement::locomotor::LocomotorState;

    #[test]
    fn a_level_below_zero_keeps_its_ground_row() {

        assert_eq!(
            compute_sprite_depth_params(0.0, 1000.0, 115.0, 0xFF),
            compute_sprite_depth_params(0.0, 1000.0, 100.0, 0)
        );
    }

    const STOCK_FLIGHT_LEVEL_LEPTONS: i32 = 1500;

    #[test]
    fn band_selection_before_drawing_uses_the_lent_frames_display_order() {
        use crate::app::match_runtime::sim_host::SimHost;
        use crate::sim::runtime::SimRuntime;
        use crate::sim::world::Simulation;

        let mut sim = Simulation::new();
        let owner = sim.intern("Americans");
        let tank = sim.intern("MTNK");
        for id in [2, 1] {
            let mut entity = GameEntity::new_at_frame_zero_for_test(
                id,
                10,
                10,
                0,
                0,
                owner,
                crate::sim::combat::Health::new(100),
                tank,
                EntityCategory::Unit,
                0,
                5,
                true,
            );
            entity.lifecycle.set_in_limbo_for_test(true);
            sim.entities_mut_for_test().insert(entity);
            sim.reveal(id);
        }

        let mut host = SimHost::default();
        host.install(Some(SimRuntime::from_simulation(sim)));
        assert!(host.lend(Box::new(|_| Box::new(()))));
        let sim = &host.presentation().unwrap().simulation;
        let frame = host.frame().unwrap();
        let bounds = (-10_000.0, -10_000.0, 10_000.0, 10_000.0);

        let candidates = compose_tactical_screen_entity_encounter_order(
            sim,
            frame,
            &Default::default(),
            bounds,
            Some(owner),
            true,
            true,
        );
        assert_eq!(candidates, [2, 1]);
        let drawn: Vec<_> = frame
            .display_members(sim)
            .objects()
            .iter()
            .map(|member| member.id)
            .collect();
        assert_eq!(drawn, candidates);
        assert!(host.take_job_result().is_some());
    }

    #[test]
    fn item83_equal_tactical_keys_keep_live_registration_order() {
        let mut sim = crate::sim::world::Simulation::new();
        *sim.fog_mut_for_test() = FogState::new(32, 32);
        let owner = sim.intern("Americans");
        let type_ref = sim.intern("E1");

        let entity = |id| {
            GameEntity::new_at_frame_zero_for_test(
                id,
                10,
                10,
                0,
                0,
                owner,
                crate::sim::combat::Health::new(100),
                type_ref,
                EntityCategory::Unit,
                0,
                5,
                true,
            )
        };
        sim.entities_mut_for_test().insert(entity(1));
        sim.entities_mut_for_test().insert(entity(2));
        sim.entity_mut_for_test(2)
            .unwrap()
            .lifecycle
            .set_in_limbo_for_test(true);
        sim.entity_mut_for_test(1)
            .unwrap()
            .lifecycle
            .set_in_limbo_for_test(true);
        sim.reveal(2);
        sim.reveal(1);
        sim.set_logic_order_for_test(vec![1, 2]);
        assert_eq!(tactical_entity_encounter_order(&sim, None), [2, 1]);
        sim.entities_mut_for_test().insert(entity(3));
        sim.set_logic_order_for_test(vec![3, 1, 2]);
        assert_eq!(
            tactical_entity_encounter_order(&sim, None),
            [2, 1],
            "Logic/store membership is insufficient"
        );
        sim.conceal(2);
        assert_eq!(
            tactical_entity_encounter_order(&sim, None),
            [1],
            "conceal removes the pick/render candidate"
        );
        sim.reveal(2);
        assert_eq!(
            tactical_entity_encounter_order(&sim, None),
            [1, 2],
            "resubmission follows retained equal-key members"
        );
    }

    #[test]
    fn owned_invisible_lamp_keeps_its_light_without_drawing_its_body() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = retail.rules;
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 43);
        let owner = sim.interner().get("Americans").unwrap();
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        sim.resolve_type_handles(&rules);
        for (x, name, draws_body) in [(10, "GALITE", true), (12, "INYELWLAMP", false)] {
            let id = sim
                .spawn_object(name, "Americans", x, 10, 0, &rules)
                .unwrap();
            let building = ObjectRecord::of_test_sim(&sim, &rules, id);
            assert!(
                sim.entities()
                    .get(id)
                    .unwrap()
                    .seldom
                    .discovery
                    .owned_by_current_house()
            );
            let body = tactical_entity_admission(
                TacticalEntityPurpose::Drawing,
                &building,
                Some(owner),
                sim.fog(),
                false,
                sim.session().binary_frame(),
                0,
                building.seen.observer,
            );
            assert_eq!(body.is_some(), draws_body, "{name} building sprite");
            assert!(
                sim.lighting_sources().buildings()[&id].active,
                "{name} light"
            );
        }
    }

    #[test]
    fn a_foot_in_a_tube_skips_its_body_and_keeps_its_selectable_entry() {
        use crate::map::tube_facts::TubeId;
        use crate::sim::components::DriveCoord;
        use crate::sim::movement::tube_movement::LowBridgeTubeMovementState;

        let fog = FogState::new(8, 8);
        for (kind, category) in [
            ("MTNK", EntityCategory::Unit),
            ("E1", EntityCategory::Infantry),
        ] {
            let mut actor =
                GameEntity::test_default_of_category(1, kind, "Americans", 2, 2, category);
            actor.lifecycle.set_in_limbo_for_test(false);
            for inside in [false, true] {
                actor.low_bridge_tube_state = inside.then(|| {
                    LowBridgeTubeMovementState::for_test(TubeId(0), 1, DriveCoord::cell(3, 2, 0))
                });
                let record = ObjectRecord::of_test(&actor);
                let admitted = |purpose| {
                    tactical_entity_admission(
                        purpose,
                        &record,
                        Some(actor.owner()),
                        &fog,
                        true,
                        0,
                        0,
                        Default::default(),
                    )
                    .is_some()
                };
                assert_eq!(
                    admitted(TacticalEntityPurpose::Drawing),
                    !inside,
                    "{kind} body"
                );
                assert!(admitted(TacticalEntityPurpose::Extras), "{kind} extras");
                assert!(
                    admitted(TacticalEntityPurpose::ScreenSelection),
                    "{kind} selection"
                );
            }
        }
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn undeployable_building_band_uses_registered_screen_candidates() {
        use crate::app::input::entity_pick::compute_box_selection_snapshot;
        use crate::rules::ini_parser::IniFile;
        use crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch;

        let Some(retail) = retail_battle_rules_for_map_with_patch(
            "Hills.mmx",
            &IniFile::from_str("[GAPILL]\nUndeploysInto=AMCV\n[GAPOWR]\nUndeploysInto=AMCV\n"),
        ) else {
            return;
        };
        let rules = &retail.rules;
        assert!(rules.object("GAPILL").unwrap().is_1x1_with_undeploy());
        assert!(!rules.object("GAPOWR").unwrap().is_1x1_with_undeploy());
        let mut sim = crate::sim::arena_fixture::rival_arena(rules, 1);
        let owner = sim.interner().get("Americans").unwrap();
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        sim.intern_rule_type_ids(rules);
        sim.resolve_type_handles(rules);
        let pill = sim
            .spawn_object("GAPILL", "Americans", 16, 16, 0, rules)
            .unwrap();
        let power = sim
            .spawn_object("GAPOWR", "Americans", 20, 16, 0, rules)
            .unwrap();
        for id in [pill, power] {
            assert!(sim.display_layers().layer_of(id).is_some());
        }
        let bounds = (-1.0e6, -1.0e6, 1.0e6, 1.0e6);
        let frame = crate::app::presentation::frame::PresentationFrame::of_test(&sim, rules);
        let order = |bulk| {
            compose_tactical_screen_entity_encounter_order(
                &sim,
                &frame,
                &Default::default(),
                bounds,
                Some(owner),
                false,
                bulk,
            )
        };
        let ordinary = order(false);
        let preflight = order(true);
        for id in [pill, power] {
            assert!(ordinary.contains(&id), "registered local building {id}");
            assert!(preflight.contains(&id));
        }
        let mutation = compute_box_selection_snapshot(
            sim.entities(),
            &preflight,
            &ordinary,
            &[],
            Some((sim.fog(), sim.house_alliances().as_map())),
            Some("Americans"),
            bounds.0,
            bounds.1,
            bounds.2,
            bounds.3,
            false,
            Some(rules),
            Some(sim.houses()),
            Some(sim.interner()),
        )
        .expect("registered buildings consume the band");

        assert_eq!(mutation.select, [pill]);
        assert!(mutation.clear);
    }

    #[test]
    fn a_deploying_unit_is_not_screen_selectable() {
        use crate::sim::combat::Health;

        let mut sim = crate::sim::world::Simulation::new();
        let owner = sim.intern("Americans");
        let typ = sim.intern("SCHP");
        for id in [1, 2] {
            let mut unit = GameEntity::new_at_frame_zero_for_test(
                id,
                10 + id as u16,
                10,
                0,
                0,
                owner,
                Health::new(100),
                typ,
                EntityCategory::Unit,
                0,
                5,
                true,
            );
            unit.lifecycle.set_in_limbo_for_test(true);
            sim.entities_mut_for_test().insert(unit);
            sim.reveal(id);
        }
        sim.entity_mut_for_test(2)
            .unwrap()
            .set_unit_simple_deploy_for_test(false, true, false);
        let frame = crate::app::presentation::frame::PresentationFrame::of_test(
            &sim,
            crate::rules::ruleset::RuleSet::empty_for_test(),
        );
        let order = compose_tactical_screen_entity_encounter_order(
            &sim,
            &frame,
            &Default::default(),
            (-1.0e6, -1.0e6, 1.0e6, 1.0e6),
            Some(owner),
            true,
            false,
        );
        assert_eq!(order, [1]);
    }

    #[test]
    fn band_preflight_catches_shrouded_enemies() {
        use crate::app::input::entity_pick::compute_box_selection_snapshot;
        use crate::sim::combat::Health;

        let mut sim = crate::sim::world::Simulation::new();
        let local_owner = sim.intern("Americans");
        let enemy_owner = sim.intern("Soviet");
        let mobile_type = sim.intern("E1");
        let building_type = sim.intern("NAPOWR");

        let mut hidden_mobile = GameEntity::new_at_frame_zero_for_test(
            1,
            10,
            10,
            0,
            0,
            enemy_owner,
            Health::new(100),
            mobile_type,
            EntityCategory::Unit,
            0,
            5,
            true,
        );
        let mut hidden_building = GameEntity::new_at_frame_zero_for_test(
            2,
            20,
            20,
            0,
            0,
            enemy_owner,
            Health::new(100),
            building_type,
            EntityCategory::Structure,
            0,
            5,
            false,
        );
        hidden_mobile.lifecycle.set_in_limbo_for_test(false);
        hidden_building.lifecycle.set_in_limbo_for_test(false);
        let mobile_anchor = screen_position(&hidden_mobile);
        let building_anchor = screen_position(&hidden_building);
        sim.entities_mut_for_test().insert(hidden_mobile);
        sim.entities_mut_for_test().insert(hidden_building);
        sim.entity_mut_for_test(1)
            .unwrap()
            .lifecycle
            .set_in_limbo_for_test(true);
        sim.reveal(1);

        let bounds = (
            mobile_anchor.0.min(building_anchor.0) - 32.0,
            mobile_anchor.1.min(building_anchor.1) - 32.0,
            mobile_anchor.0.max(building_anchor.0) + 32.0,
            mobile_anchor.1.max(building_anchor.1) + 32.0,
        );
        let frame = crate::app::presentation::frame::PresentationFrame::of_test(
            &sim,
            crate::rules::ruleset::RuleSet::empty_for_test(),
        );
        let visible = compose_tactical_screen_entity_encounter_order(
            &sim,
            &frame,
            &Default::default(),
            bounds,
            Some(local_owner),
            false,
            false,
        );
        let preflight = compose_tactical_screen_entity_encounter_order(
            &sim,
            &frame,
            &Default::default(),
            bounds,
            Some(local_owner),
            false,
            true,
        );

        assert_eq!(visible, [1], "the shrouded enemy unit still registers");
        assert_eq!(
            preflight,
            [1, 2],
            "the live building joins it in bulk for band preflight"
        );

        let building_box = compute_box_selection_snapshot(
            sim.entities(),
            &preflight,
            &visible,
            &[],
            Some((sim.fog(), sim.house_alliances().as_map())),
            Some("Americans"),
            building_anchor.0 - 1.0,
            building_anchor.1 - 1.0,
            building_anchor.0 + 1.0,
            building_anchor.1 + 1.0,
            false,
            None,
            None,
            Some(sim.interner()),
        )
        .expect("the hidden building must consume a non-Shift band release");
        assert!(building_box.clear);
        assert!(
            building_box.select.is_empty(),
            "bulk registration affects caught-anything only, not band candidates"
        );

        let mobile_box = compute_box_selection_snapshot(
            sim.entities(),
            &preflight,
            &visible,
            &[],
            Some((sim.fog(), sim.house_alliances().as_map())),
            Some("Americans"),
            mobile_anchor.0 - 1.0,
            mobile_anchor.1 - 1.0,
            mobile_anchor.0 + 1.0,
            mobile_anchor.1 + 1.0,
            false,
            None,
            None,
            Some(sim.interner()),
        )
        .expect("a shrouded enemy unit consumes the band release too");
        assert!(mobile_box.clear && mobile_box.select.is_empty());
    }

    #[test]
    fn body_band_follows_retained_display_until_resubmission() {
        use crate::sim::world::Simulation;
        use crate::sim::world::display_layers::DisplayLayer;

        let mut sim = Simulation::new();
        *sim.fog_mut_for_test() = FogState::new(64, 64);
        let owner = sim.intern("Americans");
        let type_ref = sim.intern("BEAG");
        let mut aircraft = GameEntity::new_at_frame_zero_for_test(
            1,
            40,
            40,
            0,
            0,
            owner,
            crate::sim::combat::Health::new(100),
            type_ref,
            EntityCategory::Aircraft,
            0,
            5,
            true,
        );
        aircraft.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Fly));
        aircraft.position.set_exact_z_leptons_for_test(Some(900));
        aircraft.lifecycle.set_in_limbo_for_test(true);
        sim.entities_mut_for_test().insert(aircraft);
        sim.reveal(1);

        sim.entity_mut_for_test(1)
            .unwrap()
            .position
            .set_exact_z_leptons_for_test(Some(900));
        sim.resubmit_entity_display_for_test(1);
        assert_eq!(sim.display_layers().layer_of(1), Some(DisplayLayer::TOP));

        sim.entity_mut_for_test(1)
            .unwrap()
            .position
            .set_exact_z_leptons_for_test(Some(0));
        assert_eq!(
            sim.display_layers().layer_of(1).and_then(layer_draw_band),
            Some(EntityDrawBand::Top)
        );
        let ground = crate::app::presentation::render::draw_plan_lowering::NativeDisplayOrder::new(
            sim.display_layers().members(DisplayLayer::GROUND),
        );
        assert!(
            ground
                .object_draw(1, crate::render::tactical_draw_plan::SpriteEncoding::Voxel)
                .is_none()
        );

        sim.conceal(1);
        assert_eq!(
            sim.display_layers().layer_of(1).and_then(layer_draw_band),
            None
        );
        sim.reveal(1);
        assert_eq!(
            sim.display_layers().layer_of(1).and_then(layer_draw_band),
            Some(EntityDrawBand::Ground)
        );
        let ground = crate::app::presentation::render::draw_plan_lowering::NativeDisplayOrder::new(
            sim.display_layers().members(DisplayLayer::GROUND),
        );
        assert!(
            ground
                .object_draw(1, crate::render::tactical_draw_plan::SpriteEncoding::Voxel)
                .is_some()
        );
    }

    #[test]
    fn a_canopy_keyed_off_the_drawn_row_would_start_a_whole_drop_height_from_its_body() {
        use crate::sim::entity_store::EntityStore;
        use crate::sim::movement::parachute_descent::begin_parachute_descent;

        let mut entities = EntityStore::default();
        let mut gi = GameEntity::test_default(1, "E1", "Americans", 20, 20);
        gi.set_category_for_test(crate::map::entities::EntityCategory::Infantry);
        gi.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Walk));
        entities.insert(gi);
        assert!(begin_parachute_descent(
            &mut entities,
            1,
            STOCK_FLIGHT_LEVEL_LEPTONS
        ));
        let gi = entities.get(1).expect("entity");

        let (_, drawn_y) = screen_position(gi);
        let gi = crate::app::presentation::frame::ObjectRecord::of_test(gi);
        assert_eq!(ground_sort_row(&gi, drawn_y) - drawn_y, 216.0);
    }

    #[test]
    fn translucent_fog_withholds_only_unseen_enemies() {
        use crate::sim::combat::Health;

        let viewer_name = "Americans";
        let viewer = crate::sim::intern::test_intern(viewer_name);
        let enemy = crate::sim::intern::test_intern("Soviet");
        let entity = |owner: InternedId| {
            GameEntity::new_at_frame_zero_for_test(
                1,
                3,
                3,
                0,
                0,
                owner,
                Health::new(100),
                crate::sim::intern::test_intern("E1"),
                EntityCategory::Unit,
                0,
                5,
                true,
            )
        };
        let enemy_entity = entity(enemy);
        let own_entity = entity(viewer);
        let conceal = |fog: &FogState, entity: &GameEntity, owner: &str, fog_of_war: bool| {
            !object_shown_to_local_owner(
                Some(viewer_name),
                Some(viewer),
                fog,
                &Default::default(),
                &entity.position,
                owner,
                fog_of_war,
                None,
            )
        };

        let fog = FogState::new(16, 16);
        assert!(conceal(&fog, &enemy_entity, "Soviet", false));
        assert!(conceal(&fog, &enemy_entity, "Soviet", true));
        assert!(!conceal(&fog, &own_entity, viewer_name, false));
        assert!(translucent_fog_conceals_cell(
            Some(viewer),
            Some(&fog),
            3,
            3,
            false,
            None
        ));

        let mut explored = FogState::new(16, 16);
        explored.set_ground_bits_for_test(viewer, 3, 3, 0x08);
        assert!(explored.is_cell_revealed(viewer, 3, 3));
        assert!(!explored.is_cell_visible(viewer, 3, 3));
        assert!(!conceal(&explored, &enemy_entity, "Soviet", false));
        assert!(conceal(&explored, &enemy_entity, "Soviet", true));
        assert!(!translucent_fog_conceals_cell(
            Some(viewer),
            Some(&explored),
            3,
            3,
            false,
            None
        ));
        assert!(translucent_fog_conceals_cell(
            Some(viewer),
            Some(&explored),
            3,
            3,
            true,
            None
        ));

        explored.mark_visible_for_owner(viewer, 3, 3);
        assert!(!conceal(&explored, &enemy_entity, "Soviet", false));
        assert!(!conceal(&explored, &enemy_entity, "Soviet", true));
    }

    #[test]
    fn a_scout_sees_only_the_defender_in_sight_on_a_raised_gap_field() {
        use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};

        let mut sim = crate::sim::world::Simulation::new();
        let viewer = sim.intern("Russians");
        let enemy = sim.intern("Americans");
        sim.session_mut_for_test()
            .game_options_mut_for_test()
            .fog_of_war = true;
        let terrain = (0..16).flat_map(|y| {
            (0..16).map(move |x| {
                let mut cell = ResolvedTerrainCell::clear_for_test(x, y);
                cell.level = if (x, y) == (10, 10) { 9 } else { 10 };
                cell
            })
        });
        *sim.resolved_terrain_mut_for_test() =
            Some(ResolvedTerrainGrid::from_cells(16, 16, terrain.collect()));
        let mut fog = FogState::new(16, 16);
        fog.mark_visible_for_owner(viewer, 6, 6);
        crate::sim::vision::apply_gap_generators(
            &mut fog,
            sim.house_alliances(),
            &[(enemy, 6, 6, 10)],
            sim.interner(),
        );
        fog.mark_visible_for_owner(viewer, 6, 6);
        *sim.fog_mut_for_test() = fog;

        let hidden = |x, y, level| {
            let position = Position::new(x, y, level, None, Default::default(), Default::default());
            translucent_fog_conceals(&sim, viewer, &position, enemy)
        };
        assert_eq!(
            [hidden(11, 11, 10), hidden(6, 6, 10), hidden(10, 10, 9)],
            [false, true, false]
        );
    }

    #[test]
    fn a_span_on_the_widened_views_edge_reaches_it_and_one_past_does_not() {
        use crate::app::presentation::display_members::ScreenSpan;
        let window = PassByWindow::around([[100., 50., 900., 650.], [100., 50., 1000., 600.]]);
        let margin = PassByWindow::MARGIN;
        let reaches = |x: f32, top: f32, bottom: f32| window.reaches(ScreenSpan { x, top, bottom });
        assert!(reaches(1000. + margin, 300., 300.));
        assert!(!reaches(1001. + margin, 300., 300.));
        assert!(reaches(100. - margin, 300., 300.));
        assert!(!reaches(99. - margin, 300., 300.));
        assert!(reaches(500., -2000. - margin, 50. - margin));
        assert!(!reaches(500., -2000. - margin, 49. - margin));
        assert!(reaches(500., 650. + margin, 2000. + margin));
        assert!(!reaches(500., 651. + margin, 2000. + margin));
    }
}

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "building_warp_draw_tests.rs"]
mod building_warp_draw_tests;

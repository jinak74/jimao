use crate::app::frontend::state::FrontendState;
use crate::app::input::cursor::{
    CursorTargets, current_cursor_feedback_kind, cursor_id_for_feedback,
};
use crate::app::input::entity_pick::HoverObject;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::presentation::frame::{ObjectRecord, PresentationFrame};
use crate::app::presentation::instances::in_view;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::app::types::{CursorId, HoverTargetKind, SoftwareCursorSequence};
use crate::assets::csf_file::{CsfArg, format_csf};
use crate::map::entities::EntityCategory;
use crate::map::houses::HouseColorMap;
use crate::render::batch::{BatchTexture, SpriteInstance};
use crate::render::bit_font::BitFont;
use crate::rules::house_colors::{HouseColorRamps, NO_REMAP};
use crate::rules::ruleset::RuleSet;
use crate::sim::components::{DriveCoord, Position};
use crate::ui::main_menu_dialogs::options::HealthBarMode;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug)]
pub(crate) struct HudFacts {

    pub(crate) get_coords: DriveCoord,

    pub(crate) location: DriveCoord,

    structure: Option<StructureHud>,

    uniform_pips: UniformPips,

    more: Option<Box<HudMore>>,
}

#[derive(Clone, Copy, Debug)]
struct StructureHud {

    sensor_range: i32,

    foundation_leptons: [i32; 2],

    toggled_off: bool,

    shows_production_to_observer: bool,
}

#[derive(Clone, Debug, Default)]
struct HudMore {

    rally_target: Option<DriveCoord>,

    scale_pips: Vec<ScalePipDraw>,

    controller: Option<u64>,

    radial_radius: i32,

    capture_links: Vec<crate::sim::capture_manager::CaptureLinkCoordinates>,
    bomb: Option<HudBomb>,

    digital_values: Vec<Option<(i32, i32)>>,

    super_charges: Vec<crate::sim::superweapon::SuperChargeLine>,

    info: StatusInfo,
}

impl HudMore {
    fn is_empty(&self) -> bool {
        self.rally_target.is_none()
            && self.scale_pips.is_empty()
            && self.controller.is_none()
            && self.radial_radius == 0
            && self.capture_links.is_empty()
            && self.bomb.is_none()
            && self.digital_values.is_empty()
            && self.super_charges.is_empty()
            && self.info.is_empty()
    }
}

#[derive(Clone, Debug)]
struct HudBomb {

    seen_by_observer: bool,

    clock_frame: Option<i32>,

    clock: Option<crate::sim::bomb::BombClock>,

    images: Vec<String>,
}

impl HudBomb {

    fn clock_frame(&self, binary_frame: i32, frames: usize, ares_form: bool) -> Option<i32> {
        if ares_form {
            self.clock?.frame(binary_frame, frames)
        } else {
            self.clock_frame
        }
    }
}

impl HudFacts {

    pub(crate) fn capture(
        entity: &crate::sim::game_entity::GameEntity,
        at: &crate::app::presentation::frame::Capture<'_>,
        location: DriveCoord,
    ) -> Self {
        let sim = at.sim;
        let rules = at.rules();
        let terrain = sim.resolved_terrain();
        let object = at.object_type(entity);
        let id = entity.stable_id();
        let structure = (entity.category() == EntityCategory::Structure).then(|| StructureHud {
            sensor_range: object.map_or(0, |object| {
                object.building_sensor_range(
                    entity.gap_supercharged(),
                    crate::sim::combat::combat_weapon::current_weapon(
                        entity,
                        object,
                        sim.entities(),
                        rules,
                        sim.interner(),
                    )
                    .map(|weapon| weapon.range_leptons),
                    rules.ares(),
                    rules.npatch_fixes(),
                )
            }),
            foundation_leptons: entity.seldom.type_facts.foundation().dimensions_leptons(),
            toggled_off: entity.ares_toggled_off(),
            shows_production_to_observer: at
                .observer_id
                .is_some_and(|viewer| entity.shows_production_to(viewer)),
        });
        let pips = scale_pip_rows(sim, entity, object, rules);
        let more = HudMore {
            rally_target: at.cells.as_ref().and_then(|cells| {
                crate::app::presentation::target_lines::rally_target(entity, sim, cells)
            }),
            scale_pips: pips.individual,
            controller: entity.seldom.mind_control.controller(),

            radial_radius: object
                .filter(|object| {
                    rules.ares()
                        && entity.category() != EntityCategory::Structure
                        && object.has_radial_indicator()
                        && !entity.deactivated.is_offline()
                })
                .map_or(0, |object| {
                    object.ares_techno_radial_radius(
                        crate::sim::combat::combat_weapon::current_weapon(
                            entity,
                            object,
                            sim.entities(),
                            rules,
                            sim.interner(),
                        )
                        .map(|weapon| weapon.range_leptons),
                    )
                }),
            capture_links: if entity.capture_manager().is_some() {
                sim.capture_link_coordinates(id, rules)
            } else if rules.npatch_fixes() && entity.passenger_role().cargo().is_some() {
                sim.selected_capture_link_coordinates(id, rules)
            } else {
                Vec::new()
            },
            bomb: entity.bomb().is_some().then(|| HudBomb {
                seen_by_observer: at
                    .observer_id
                    .is_some_and(|viewer| sim.bomb_seen_by(id, viewer)),
                clock_frame: sim.bomb_clock_frame(id, rules, 0),
                clock: sim.bomb_clock(id, rules),

                images: sim.bomb_images(id, rules).to_vec(),
            }),
            #[cfg(feature = "phobos")]
            digital_values: object
                .filter(|object| !object.digital_display_disable())
                .map_or_else(Vec::new, |object| {
                    rules
                        .digital_display_indices(object)
                        .map(|index| {
                            let display = &rules.digital_display_types().types()[index];
                            crate::sim::digital_display::values_for_display(
                                sim,
                                entity,
                                object,
                                rules,
                                display.info_type,
                                display.info_index,
                                at.observer_id,
                            )
                        })
                        .collect()
                }),
            #[cfg(not(feature = "phobos"))]
            digital_values: Vec::new(),

            super_charges: if entity.category() == EntityCategory::Structure {
                crate::sim::superweapon::building_super_charges(sim, rules, id)
            } else {
                Vec::new()
            },

            info: if at.status_rows
                && at.observer_id.is_some_and(|viewer| {
                    sim.house_alliances()
                        .is_allied(sim.interner(), viewer, entity.owner())
                }) {
                StatusInfo::capture(entity, object, rules, at.binary_frame)
            } else {
                StatusInfo::default()
            },
        };
        Self {
            get_coords: crate::sim::movement::ground_pose::object_get_coords(entity, terrain),
            location,
            structure,
            uniform_pips: pips.uniform,

            more: (!more.is_empty()).then(|| Box::new(more)),
        }
    }

    fn more(&self) -> Option<&HudMore> {
        self.more.as_deref()
    }

    pub(crate) fn scale_pips(&self) -> impl Iterator<Item = ScalePipDraw> + '_ {
        self.more()
            .into_iter()
            .flat_map(|more| more.scale_pips.iter().copied())
            .chain(self.uniform_pips.draws())
    }

    pub(crate) fn rally_target(&self) -> Option<DriveCoord> {
        self.more()?.rally_target
    }

    pub(crate) fn controller(&self) -> Option<u64> {
        self.more().and_then(|more| more.controller)
    }

    pub(crate) fn capture_links(&self) -> &[crate::sim::capture_manager::CaptureLinkCoordinates] {
        self.more().map_or(&[], |more| &more.capture_links)
    }

    pub(crate) fn ares_radial_radius(&self) -> i32 {
        self.more().map_or(0, |more| more.radial_radius)
    }

    pub(crate) fn sensor_range(&self) -> i32 {
        self.structure.map_or(0, |structure| structure.sensor_range)
    }

    fn foundation_leptons(&self) -> [i32; 2] {
        self.structure
            .map_or([0, 0], |structure| structure.foundation_leptons)
    }

    fn bomb(&self) -> Option<&HudBomb> {
        self.more().and_then(|more| more.bomb.as_ref())
    }

    #[cfg(feature = "phobos")]
    pub(crate) fn digital_values(&self) -> &[Option<(i32, i32)>] {
        self.more().map_or(&[], |more| &more.digital_values)
    }

    pub(crate) fn super_charges(&self) -> &[crate::sim::superweapon::SuperChargeLine] {
        self.more().map_or(&[], |more| &more.super_charges)
    }

    pub(crate) fn info_lines(&self) -> impl Iterator<Item = String> {
        self.more()
            .map_or_else(StatusInfo::default, |more| more.info)
            .lines()
    }

    fn toggled_off(&self) -> bool {
        self.structure
            .is_some_and(|structure| structure.toggled_off)
    }

    fn shows_production_to_observer(&self) -> bool {
        self.structure
            .is_some_and(|structure| structure.shows_production_to_observer)
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct StatusInfo {

    reload_seconds: Option<i32>,

    repair: Option<(i32, i32)>,
}

impl StatusInfo {
    fn capture(
        entity: &crate::sim::game_entity::GameEntity,
        object: Option<&crate::rules::object_type::ObjectType>,
        rules: &RuleSet,
        frame: u32,
    ) -> Self {
        use crate::app::presentation::super_timers::FRAMES_PER_SECOND;
        let Some(object) = object else {
            return Self::default();
        };

        let ammo = entity.ammo().map_or(0, |ammo| ammo.current());
        let reload_seconds = (object.ammo > 0 && ammo < object.ammo)
            .then(|| entity.ammo_reload_timer().remaining(frame as i32))
            .filter(|&remaining| remaining > 0)
            .map(|remaining| remaining / FRAMES_PER_SECOND);

        let repair = (entity.category() == EntityCategory::Structure)
            .then(|| crate::sim::production::repair_remaining(entity, object, rules, frame))
            .flatten()
            .map(|(frames, cost)| (frames / FRAMES_PER_SECOND, cost));
        Self {
            reload_seconds,
            repair,
        }
    }

    fn is_empty(&self) -> bool {
        self.reload_seconds.is_none() && self.repair.is_none()
    }

    fn lines(self) -> impl Iterator<Item = String> {
        use crate::app::presentation::super_timers::time_text;
        let reload = self.reload_seconds.and_then(|seconds| {
            let template = crate::i18n::find("JIM:InfoReload")?;
            let time = time_text(seconds);
            Some(crate::i18n::fill(&template, &[("time", &time)]))
        });
        let repair = self.repair.and_then(|(seconds, cost)| {
            let template = crate::i18n::find("JIM:InfoBuildingRepair")?;
            let time = time_text(seconds);
            Some(crate::i18n::fill(
                &template,
                &[("time", &time), ("cost", &cost)],
            ))
        });
        reload.into_iter().chain(repair)
    }
}

const UNIT_PIPS_VEHICLE: u32 = 17;
const UNIT_PIPS_INFANTRY: u32 = 8;

use crate::app::presentation::health_templates::{self, HealthBand, HealthClass, Mark};

pub(crate) fn health_hover_target(hover: Option<HoverObject>) -> Option<u64> {
    let hover = hover?.techno()?;
    match hover.kind {
        HoverTargetKind::FriendlyStructure
        | HoverTargetKind::EnemyStructure
        | HoverTargetKind::FriendlyUnit
        | HoverTargetKind::EnemyUnit => Some(hover.stable_id),
        HoverTargetKind::HiddenEnemy => None,
    }
}

pub(crate) fn status_visibility(selected: bool, hovered: bool) -> (bool, bool) {
    (selected, selected || hovered)
}

fn health_strip_widened(
    sim: &crate::sim::world::Simulation,
    entity: &ObjectRecord,
    mode: HealthBarMode,
    full: bool,
    player: Option<crate::sim::intern::InternedId>,
    ignore_visibility: bool,
) -> bool {
    let wanted = match mode {
        HealthBarMode::Vanilla => false,
        HealthBarMode::Always => true,
        HealthBarMode::AlwaysExceptFull => !full,
    };
    if !wanted {
        return false;
    }
    if ignore_visibility {
        return true;
    }
    if sim
        .houses()
        .get(&entity.owner())
        .is_some_and(|house| house.multiplay_passive())
    {
        return false;
    }
    let Some(viewer) = player else {
        return true;
    };
    sim.fog().shows_objects_to(
        viewer,
        entity.position.rx(),
        entity.position.ry(),
        sim.session().game_options().fog_of_war,
        sim.resolved_terrain(),
    )
}

#[cfg(any(test, feature = "phobos"))]
pub(crate) fn health_bar_drawable(
    sim: &crate::sim::world::Simulation,
    entity: &ObjectRecord,
    hovered_id: Option<u64>,
    local_owner: Option<&str>,
    ares: bool,
) -> bool {
    let player = local_owner.and_then(|owner| sim.interner().get(owner));
    health_bar_drawable_for(sim, entity, hovered_id, player, ares)
}

fn health_bar_drawable_for(
    sim: &crate::sim::world::Simulation,
    entity: &ObjectRecord,
    hovered_id: Option<u64>,
    player: Option<crate::sim::intern::InternedId>,
    ares: bool,
) -> bool {
    let (_, draw_pips) = health_strip_visibility(sim, entity, hovered_id, player, false, ares);
    draw_pips && admitted_techno_observer(sim, entity, player).is_some()
}

fn health_strip_visibility(
    sim: &crate::sim::world::Simulation,
    entity: &ObjectRecord,
    hovered_id: Option<u64>,
    player: Option<crate::sim::intern::InternedId>,
    widened: bool,
    ares: bool,
) -> (bool, bool) {
    let selected = entity.selection.is_selected();

    let selected = if ares {
        selected
            || (entity.category() != crate::map::entities::EntityCategory::Aircraft
                && entity.place.flight_height <= -20
                && player.is_some_and(|player| {
                    sim.fog().has_sensor_for_house(
                        player,
                        entity.position.rx(),
                        entity.position.ry(),
                    )
                }))
    } else {
        selected
    };

    let hovered = (widened || hovered_id == Some(entity.stable_id()))
        && (selected || !(player.is_some() && entity.seen.disguise_hides_house));
    status_visibility(selected, hovered)
}

pub(crate) struct BuildingBarGeometry {

    pub(crate) edge: (i32, i32),

    pub(crate) upper_y: i32,

    pub(crate) num_pips: i32,

    #[cfg(feature = "phobos")]
    pub(crate) height_leptons: i32,
}

impl BuildingBarGeometry {
    pub(crate) fn new(rules: &RuleSet, object: &crate::rules::object_type::ObjectType) -> Self {
        let [width, height, z] = rules.building_dimensions(object);
        let left = (width - width / 2).wrapping_neg();
        let back = height - height / 2;
        let (ax, ay) = crate::util::lepton::project_absolute_lepton_xy(left, back);
        let (_, by) = crate::util::lepton::project_absolute_lepton_xy(left, back.wrapping_neg());
        Self {
            edge: (ax, ay),
            upper_y: ay - crate::util::native_x87::adjust_for_z_standard(z),
            num_pips: (ay - by) / 2,
            #[cfg(feature = "phobos")]
            height_leptons: z,
        }
    }

    pub(crate) fn first_pip(&self, sx: f32, sy: f32) -> (f32, f32) {
        (
            sx + (self.edge.0 + 4 * self.num_pips + 3) as f32,
            sy + (self.upper_y + 4 - 2 * self.num_pips) as f32,
        )
    }
}

#[cfg(feature = "phobos")]
pub(crate) fn foot_select_bracket(sx: f32, sy: f32, infantry: bool) -> [f32; 4] {
    let length = (if infantry {
        UNIT_PIPS_INFANTRY
    } else {
        UNIT_PIPS_VEHICLE
    }) as f32;
    let nudge = if infantry { 1.0 } else { 0.0 };
    [
        sx - length + nudge + 1.0,
        sy - 28.0 + nudge,
        length * 2.0,
        length * 3.0,
    ]
}

fn admitted_techno_observer(
    sim: &crate::sim::world::Simulation,
    entity: &ObjectRecord,
    local_owner_id: Option<crate::sim::intern::InternedId>,
) -> Option<crate::render::draw_state::ObserverDrawContext> {
    sim.display_layers().layer_of(entity.stable_id())?;

    let observer = entity.seen.observer;
    crate::app::presentation::instances::tactical_entity_admission(
        crate::app::presentation::instances::TacticalEntityPurpose::Extras,
        entity,
        local_owner_id,
        sim.fog(),
        false,
        sim.session().binary_frame(),
        0,
        observer,
    )?;
    Some(observer)
}

fn entity_status_pips_drawable(
    sim: &crate::sim::world::Simulation,
    entity: &ObjectRecord,
    hovered_entity_id: Option<u64>,
    current_house_id: Option<crate::sim::intern::InternedId>,
    rules: Option<&RuleSet>,
) -> bool {
    let Some(current_house_id) = current_house_id else {
        return false;
    };
    if !health_bar_drawable_for(
        sim,
        entity,
        hovered_entity_id,
        Some(current_house_id),
        rules.is_some_and(RuleSet::ares),
    ) {
        return false;
    }
    let building_type = (entity.category() == EntityCategory::Structure)
        .then(|| rules.and_then(|rules| sim.interner().object_type(entity.type_ref(), rules)))
        .flatten();
    if building_type
        .is_some_and(|object| object.pip_scale == crate::rules::object_type::PipScale::Tiberium)
    {
        return false;
    }

    building_type.is_some_and(|object| object.can_be_occupied || object.pips_draw_for_all())
        || sim
            .house_alliances()
            .is_allied(sim.interner(), entity.owner(), current_house_id)
}

pub(crate) fn control_group_status_labels(
    sim: &crate::sim::world::Simulation,
    frame: &PresentationFrame,
    control_groups: &[Vec<u64>],
    hovered_entity_id: Option<u64>,
    current_house_id: Option<crate::sim::intern::InternedId>,
    ignore_visibility: bool,
    rules: Option<&RuleSet>,
) -> Vec<(u64, char)> {
    let mut slot_by_id = crate::util::lookup_hash::LookupMap::default();
    for (slot, members) in control_groups.iter().take(10).enumerate() {
        for &stable_id in members {

            slot_by_id.insert(stable_id, slot);
        }
    }

    if slot_by_id.is_empty() {
        return Vec::new();
    }
    let labelled = |stable_id: u64| {
        let slot = *slot_by_id.get(&stable_id)?;
        let entity = frame.object(stable_id)?;
        if entity.sinking.is_active()
            || entity.passenger_role.is_inside_transport()
            || !entity_status_pips_drawable(sim, entity, hovered_entity_id, current_house_id, rules)

            || (entity.category() == EntityCategory::Structure
                && !status_entity_visible_plain(
                    current_house_id,
                    sim.fog(),
                    &entity.position,
                    entity.owner(),
                    ignore_visibility,
                    sim.resolved_terrain(),
                ))
        {
            return None;
        }
        let digit = char::from(b'0' + slot as u8);
        Some((stable_id, digit))
    };

    let order = frame.display_order();
    let mut labels: Vec<_> = slot_by_id
        .keys()
        .filter_map(|&stable_id| Some((order.position(stable_id)?, labelled(stable_id)?)))
        .collect();
    labels.sort_unstable_by_key(|&(position, _)| position);
    labels.into_iter().map(|(_, label)| label).collect()
}

#[derive(Debug, Default)]
pub(crate) struct StatusTextOverlayInstances {
    pub rectangles: Vec<SpriteInstance>,
    pub text: Vec<SpriteInstance>,
}

#[derive(Debug)]
pub(crate) struct StatusTextRun {
    pub rectangles: std::ops::Range<u32>,
    pub text: std::ops::Range<u32>,
}

#[derive(Debug, Default)]
pub(crate) struct BuildingStatusTextInstances {
    pub instances: Vec<SpriteInstance>,
    pub runs: Vec<StatusTextRun>,
}

impl BuildingStatusTextInstances {
    fn push(&mut self, label: StatusTextOverlayInstances) {
        let start = self.instances.len() as u32;
        self.instances.extend(label.rectangles);
        let rectangles_end = self.instances.len() as u32;
        self.instances.extend(label.text);
        self.runs.push(StatusTextRun {
            rectangles: start..rectangles_end,
            text: rectangles_end..self.instances.len() as u32,
        });
    }
}

fn status_text_tint(
    sim: &crate::sim::world::Simulation,
    entity: &ObjectRecord,
    house_color_map: &HouseColorMap,
    house_color_ramps: &HouseColorRamps,
) -> [f32; 3] {
    let owner = sim.interner().resolve(entity.owner());
    let color = house_color_map.get(owner).copied().unwrap_or(NO_REMAP);

    let [red, green, blue] =
        crate::render::palette_light::house_color_rgb(house_color_ramps, color);
    let [red, green, blue, _] =
        crate::render::native_surface_format::ACTIVE_RETAIL_RGB565_PRESENTATION
            .quantize_rgba8([red, green, blue, 255]);
    [red, green, blue].map(|channel| f32::from(channel) / 255.0)
}

pub(crate) fn status_text_instances(
    font: &BitFont,
    text: &str,
    origin: [f32; 2],
    [rect_x, rect_y, rect_width, rect_height]: [i32; 4],
    camera: [f32; 2],
    tint: [f32; 3],
) -> StatusTextOverlayInstances {
    let mut label = StatusTextOverlayInstances::default();
    if rect_width > 0 && rect_height > 0 {
        let rect_x = rect_x as f32 + camera[0];
        let rect_y = rect_y as f32 + camera[1];
        let rect_width = rect_width as f32;
        let rect_height = rect_height as f32;
        label.rectangles.push(SpriteInstance {
            position: [rect_x, rect_y],
            size: [rect_width, rect_height],
            uv_origin: [0.0, 0.0],
            uv_size: [1.0, 1.0],
            tint: [0.0, 0.0, 0.0],
            alpha: 1.0,
            ..Default::default()
        });

        let edges = [
            ([rect_x, rect_y], [rect_width, 1.0]),
            ([rect_x, rect_y + rect_height - 1.0], [rect_width, 1.0]),
            ([rect_x, rect_y + 1.0], [1.0, rect_height - 2.0]),
            (
                [rect_x + rect_width - 1.0, rect_y + 1.0],
                [1.0, rect_height - 2.0],
            ),
        ];
        let count = if rect_height > 2.0 { 4 } else { 2 };
        label.rectangles.extend(
            edges[..count]
                .iter()
                .map(|&(position, size)| SpriteInstance {
                    position,
                    size,
                    uv_origin: [0.0, 0.0],
                    uv_size: [1.0, 1.0],
                    tint,
                    alpha: 1.0,
                    ..Default::default()
                }),
        );
    }
    label.text = font.build_text(text, origin[0], origin[1], 1.0, 0.0, tint, [0.0, 0.0]);
    label
}

pub(crate) fn build_control_group_status_render_instances(
    sim: &crate::sim::world::Simulation,
    frame: &PresentationFrame,
    control_groups: &[Vec<u64>],
    hovered_entity_id: Option<u64>,
    current_house_id: Option<crate::sim::intern::InternedId>,
    ignore_visibility: bool,
    house_color_map: &HouseColorMap,
    house_color_ramps: &HouseColorRamps,
    font: &BitFont,
    camera: [f32; 2],
    sw: f32,
    sh: f32,
    tactical_clip: [i32; 4],
    rules: Option<&RuleSet>,
) -> BTreeMap<u64, StatusTextOverlayInstances> {
    let labels = control_group_status_labels(
        sim,
        frame,
        control_groups,
        hovered_entity_id,
        current_house_id,
        ignore_visibility,
        rules,
    );
    let mut parents = BTreeMap::new();

    let Some(shift) = health_templates::family(Mark::GroupLabel) else {
        return parents;
    };
    for (stable_id, digit) in labels {
        let Some(entity) = frame.object(stable_id) else {
            continue;
        };

        let coord = entity.hud.get_coords;
        let (mut screen_x, mut screen_y) =
            crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
        let building = entity.category() == EntityCategory::Structure;
        if building {

            let [width, height] = rules
                .and_then(|rules| {
                    sim.interner()
                        .object_type(entity.type_ref(), rules)
                        .map(|object| {
                            let [width, height, _] = rules.building_dimensions(object);
                            [width, height]
                        })
                })
                .unwrap_or_else(|| entity.hud.foundation_leptons());
            let (foundation_x, foundation_y) = crate::util::lepton::project_absolute_lepton_xy(
                -(width - width / 2),
                height - height / 2,
            );
            screen_x += foundation_x as f32;
            screen_y += foundation_y as f32;
        }

        let (caller_offset_x, caller_offset_y) = if building { (0.0, 0.0) } else { (-10.0, 10.0) };
        let tail_offset_y = if entity.category() == EntityCategory::Infantry {
            -0x27 as f32
        } else {
            -0x24 as f32
        };
        let text = digit.to_string();
        let (x, y) = health_templates::shifted(
            (
                screen_x + caller_offset_x - 4.0,
                screen_y + caller_offset_y + tail_offset_y,
            ),
            shift,
        );
        let width = font.text_width(&text) as f32;
        let height = font.glyph_height();
        if !in_view(x, y, width, height, camera[0], camera[1], sw, sh, 48.0) {
            continue;
        }
        let tint = status_text_tint(sim, entity, house_color_map, house_color_ramps);

        let measure_rect = font.compute_text_rect(
            &text,
            [
                (x - camera[0]).round() as i32,
                (y - camera[1]).round() as i32,
            ],
            0x49,
            [2, -2],
        );
        let mut clipped = crate::util::rect::clip_rect(measure_rect, tactical_clip);
        if clipped[2] > 0 && clipped[3] > 0 {
            clipped[0] -= 1;
            clipped[2] += 1;
        }

        parents.insert(
            stable_id,
            status_text_instances(font, &text, [x, y], clipped, camera, tint),
        );
    }
    parents
}

pub(crate) fn build_control_group_status_instances(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
    local_owner: Option<&str>,
    hovered_entity_id: Option<u64>,
    sw: f32,
    sh: f32,
) -> BTreeMap<u64, StatusTextOverlayInstances> {
    let (Some(sim), Some(frame), Some(rules)) = (
        match_state
            .sim_runtime
            .presentation()
            .map(|runtime| &runtime.simulation),
        match_state.sim_runtime.frame(),
        crate::app::state::active_rules(frontend, match_state),
    ) else {
        return BTreeMap::new();
    };
    let local_owner_id = local_owner.and_then(|name| sim.interner().get(name));
    let (tactical_x, tactical_y, tactical_width, tactical_height) =
        crate::app::input::camera::tactical_viewport_px(
            platform,
            renderer,
            &frontend.screen,
            &match_state.match_presentation,
            persistence,
        );
    let zoom = match_state.input.zoom_level;
    let tactical_clip = [
        (tactical_x as f32 / zoom).round() as i32,
        (tactical_y as f32 / zoom).round() as i32,
        (tactical_width as f32 / zoom).round() as i32,
        (tactical_height as f32 / zoom).round() as i32,
    ];
    build_control_group_status_render_instances(
        sim,
        frame,
        frame.control_groups(),
        hovered_entity_id,
        local_owner_id,
        match_state.sandbox_full_visibility,
        &match_state.match_presentation.house_color_map,
        &rules.house_color_ramps,
        &renderer.bit_font,
        [match_state.input.camera_x, match_state.input.camera_y],
        sw,
        sh,
        tactical_clip,
        Some(rules),
    )
}

pub(crate) fn build_building_status_render_instances(
    sim: &crate::sim::world::Simulation,
    frame: &PresentationFrame,
    body_opportunities: &BTreeSet<u64>,
    current_house_id: crate::sim::intern::InternedId,
    house_color_map: &HouseColorMap,
    house_color_ramps: &HouseColorRamps,
    font: &BitFont,
    csf: &crate::assets::csf_file::CsfFile,
    camera: [f32; 2],
    zoom: f32,
    tactical_clip: [i32; 4],
    rules: &RuleSet,
    superweapon_building_timers: bool,
    convenience_help: bool,
) -> BuildingStatusTextInstances {
    let mut labels = BuildingStatusTextInstances::default();

    let super_shift = health_templates::family(Mark::SuperLabel);
    let info_shift = health_templates::family(Mark::InfoLabel);
    let status_shift = health_templates::family(Mark::StatusLabel);
    let ares_form = rules.ares_form();

    for entity in frame.structures() {

        if !entity.lifecycle.cell_marked() {
            continue;
        }
        let allied =
            sim.house_alliances()
                .is_allied(sim.interner(), entity.owner(), current_house_id);
        let Some(object) = sim.interner().object_type(entity.type_ref(), rules) else {
            continue;
        };
        let primary = sim.production().is_primary_factory(entity.stable_id());

        let visible = sim.fog().shows_objects_to(
            current_house_id,
            entity.position.rx(),
            entity.position.ry(),
            sim.session().game_options().fog_of_war,
            sim.resolved_terrain(),
        );
        let lines: &[crate::sim::superweapon::SuperChargeLine] =
            if superweapon_building_timers && visible && super_shift.is_some() {
                entity.hud.super_charges()
            } else {
                &[]
            };

        let info_lines: Vec<String> =
            if convenience_help && allied && visible && info_shift.is_some() {
                entity.hud.info_lines().collect()
            } else {
                Vec::new()
            };

        let label = (status_shift.is_some()
            && entity.selection.is_selected()
            && body_opportunities.contains(&entity.stable_id()))
        .then(|| building_status_text(entity, object, allied, primary, ares_form))
        .flatten();
        if label.is_none() && lines.is_empty() && info_lines.is_empty() {
            continue;
        }
        let location = entity.hud.location;

        let (render, _) =
            crate::sim::movement::ground_pose::building_render_order_parts(location, false, false);
        let (x, y) = crate::util::lepton::absolute_leptons_to_screen(render.x, render.y, render.z);
        let anchor = [
            ((x - camera[0]) * zoom).round() as i32,
            ((y - camera[1]) * zoom).round() as i32,
        ];

        if anchor[0] < tactical_clip[0] - 360
            || anchor[0] > tactical_clip[0] + tactical_clip[2] + 360
            || anchor[1] < tactical_clip[1] - 180
            || anchor[1] > tactical_clip[1] + tactical_clip[3] + 180
        {
            continue;
        }
        let tint = status_text_tint(sim, entity, house_color_map, house_color_ramps);

        let line_height = (font.cell_height() as f32 * zoom).round() as i32;
        if let Some(shift) = super_shift {
            for (row, line) in lines.iter().enumerate() {
                let name = super_line_name(sim, rules, csf, line.super_id);
                let seconds =
                    line.left.max(0) / crate::app::presentation::super_timers::FRAMES_PER_SECOND;

                let text = format!(
                    "{}{name} {}",
                    if line.own { "*" } else { "" },
                    crate::app::presentation::super_timers::time_text(seconds),
                );
                let anchor = health_templates::shifted_px(
                    [
                        anchor[0],
                        anchor[1].wrapping_add(line_height.wrapping_mul(row as i32 + 1)),
                    ],
                    shift,
                );
                let measure = font.compute_text_rect(&text, anchor, 0x149, [4, 2]);

                if !rect_overlaps(measure, tactical_clip) {
                    continue;
                }
                let origin = [
                    measure[0].wrapping_add(4) as f32 + camera[0],
                    measure[1].wrapping_add(2) as f32 + camera[1],
                ];
                labels.push(status_text_instances(
                    font, &text, origin, measure, camera, tint,
                ));
            }
        }

        if let Some(shift) = info_shift {
            for (row, text) in info_lines.iter().enumerate() {
                let anchor = health_templates::shifted_px(
                    [
                        anchor[0],
                        anchor[1]
                            .wrapping_add(line_height.wrapping_mul((lines.len() + row + 1) as i32)),
                    ],
                    shift,
                );
                let measure = font.compute_text_rect(text, anchor, 0x149, [4, 2]);
                if !rect_overlaps(measure, tactical_clip) {
                    continue;
                }
                let origin = [
                    measure[0].wrapping_add(4) as f32 + camera[0],
                    measure[1].wrapping_add(2) as f32 + camera[1],
                ];
                labels.push(status_text_instances(
                    font, text, origin, measure, camera, tint,
                ));
            }
        }
        let (Some(label), Some(shift)) = (label, status_shift) else {
            continue;
        };
        let text = match label {
            BuildingStatusText::Primary => {

                let key = if object.foundation.dimensions().0 == 1 {
                    "TXT_PRI"
                } else {
                    "TXT_PRIMARY"
                };
                csf.text(key)
            }
            BuildingStatusText::Power => {

                let (output, drain) = crate::sim::production::power_balance_for_owner(
                    sim,
                    rules,
                    sim.interner().resolve(entity.owner()),
                );
                Cow::Owned(format_csf(
                    &csf.text("TXT_POWER_DRAIN2"),
                    &[
                        CsfArg::Int(i64::from(output)),
                        CsfArg::Int(i64::from(drain)),
                    ],
                ))
            }

            BuildingStatusText::Fake => csf.text("TXT_FAKE"),

            BuildingStatusText::Money => Cow::Owned(format_csf(
                &csf.text("TXT_MONEY_FORMAT_1"),
                &[CsfArg::Int(i64::from(
                    sim.houses()
                        .get(&entity.owner())
                        .map_or(0, |house| house.economy().available_money()),
                ))],
            )),
        };
        let measure = font.compute_text_rect(
            &text,
            health_templates::shifted_px(anchor, shift),
            0x149,
            [4, 2],
        );
        let clipped = crate::util::rect::clip_rect(measure, tactical_clip);

        let origin = [
            measure[0].wrapping_add(4) as f32 + camera[0],
            measure[1].wrapping_add(2) as f32 + camera[1],
        ];
        labels.push(status_text_instances(
            font, &text, origin, clipped, camera, tint,
        ));
    }
    labels
}

fn super_line_name(
    sim: &crate::sim::world::Simulation,
    rules: &RuleSet,
    csf: &crate::assets::csf_file::CsfFile,
    super_id: crate::sim::intern::InternedId,
) -> String {
    let rule_name = sim.interner().resolve(super_id);
    let ui_name = rules
        .super_weapon(rule_name)
        .and_then(|sw| sw.ui_name.as_deref());
    let text = crate::assets::csf_file::type_ui_name(ui_name, Some(csf));
    if text.is_empty() {
        rule_name.to_owned()
    } else {
        text
    }
}

fn rect_overlaps(a: [i32; 4], b: [i32; 4]) -> bool {
    a[0] < b[0].saturating_add(b[2])
        && b[0] < a[0].saturating_add(a[2])
        && a[1] < b[1].saturating_add(b[3])
        && b[1] < a[1].saturating_add(a[3])
}

fn building_status_text(
    entity: &ObjectRecord,
    object: &crate::rules::object_type::ObjectType,
    allied: bool,
    primary: bool,
    ares_form: bool,
) -> Option<BuildingStatusText> {
    if !ares_form {
        return match (allied, primary, object.power > 0) {
            (false, _, _) | (true, false, false) => None,
            (true, true, _) => Some(BuildingStatusText::Primary),
            (true, false, true) => Some(BuildingStatusText::Power),
        };
    }
    let revealed = object.spy_reveals_production() && entity.hud.shows_production_to_observer();
    if !(allied || revealed) {
        return None;
    }
    if object.ares_fake() {
        Some(BuildingStatusText::Fake)
    } else if object.power > 0 {
        Some(BuildingStatusText::Power)
    } else if object.storage > 0 && !allied {
        Some(BuildingStatusText::Money)
    } else if primary && allied {
        Some(BuildingStatusText::Primary)
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BuildingStatusText {
    Primary,
    Power,

    Money,

    Fake,
}

pub(crate) fn build_building_status_instances(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
    body_opportunities: &BTreeSet<u64>,
) -> BuildingStatusTextInstances {
    let (Some(runtime), Some(rules), Some(csf)) = (
        match_state.sim_runtime.presentation(),
        crate::app::state::active_rules(frontend, match_state),
        process_assets.csf.as_ref(),
    ) else {
        return BuildingStatusTextInstances::default();
    };
    let sim = &runtime.simulation;
    let Some(frame) = match_state.sim_runtime.frame() else {
        return BuildingStatusTextInstances::default();
    };

    let Some(current_house) = sim.session().current_house() else {
        return BuildingStatusTextInstances::default();
    };
    let (left, top, width, height) = crate::app::input::camera::tactical_viewport_px(
        platform,
        renderer,
        &frontend.screen,
        &match_state.match_presentation,
        persistence,
    );
    let zoom = match_state.input.zoom_level;
    build_building_status_render_instances(
        sim,
        frame,
        body_opportunities,
        current_house,
        &match_state.match_presentation.house_color_map,
        &rules.house_color_ramps,
        &renderer.bit_font,
        csf,
        [match_state.input.camera_x, match_state.input.camera_y],
        zoom,
        [left as i32, top as i32, width as i32, height as i32],
        rules,
        match_state.match_presentation.superweapon_building_timers,
        match_state.match_presentation.convenience_help,
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SelfHealPip {

    Organic,

    Units,
}

impl SelfHealPip {

    pub(crate) const fn frame(self) -> usize {
        match self {
            Self::Organic => 0x0D,
            Self::Units => 0x14,
        }
    }
}

pub(crate) fn self_heal_pip(
    category: EntityCategory,
    organic: bool,
    self_heal_infantry: i32,
    self_heal_units: i32,
) -> Option<SelfHealPip> {
    let (arm, count) = match category {
        EntityCategory::Infantry => (SelfHealPip::Organic, self_heal_infantry),
        EntityCategory::Unit if organic => (SelfHealPip::Organic, self_heal_infantry),
        EntityCategory::Unit => (SelfHealPip::Units, self_heal_units),
        EntityCategory::Structure | EntityCategory::Aircraft => return None,
    };
    (count > 0).then_some(arm)
}

fn repair_wrench_frame(frame: i32, options: &crate::sim::game_options::GameOptions) -> i32 {
    let cycle = (options.speed_normalize(14) / 4).max(2);
    frame % cycle * 6 / (cycle - 1)
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct StatusViewport {
    pub camera: [f32; 2],
    pub size: [f32; 2],
    pub zoom: f32,

    pub ignore_visibility: bool,
}

impl StatusViewport {
    fn contains(self, instance: &SpriteInstance) -> bool {
        in_view(
            instance.position[0],
            instance.position[1],
            instance.size[0],
            instance.size[1],
            self.camera[0],
            self.camera[1],
            self.size[0],
            self.size[1],
            48.0,
        )
    }
}

#[derive(Debug, Default)]
pub(crate) struct TechnoExtras {

    pub bomb_clock: Option<SpriteInstance>,

    pub bomb_image: Option<usize>,

    pub wrench: Option<SpriteInstance>,

    pub power_off: Option<SpriteInstance>,
    pub rank: Option<SpriteInstance>,

    pub rank_insignia: Option<String>,
    pub background: Option<SpriteInstance>,

    pub shield_background: Option<SpriteInstance>,

    pub fills: Vec<SpriteInstance>,

    pub scale: Vec<SpriteInstance>,

    pub self_heal: Option<SpriteInstance>,

    pub digital_text: Vec<StatusTextOverlayInstances>,

    pub digital_shapes: Vec<(u32, SpriteInstance)>,

    pub info_text: Vec<StatusTextOverlayInstances>,

    pub group: StatusTextOverlayInstances,

    pub talk_bubble: Option<SpriteInstance>,
}

impl TechnoExtras {

    pub(super) fn shift_owner(&mut self, offset: [f32; 2]) {
        if offset == [0.0; 2] {
            return;
        }
        let sprites = self
            .bomb_clock
            .iter_mut()
            .chain(&mut self.wrench)
            .chain(&mut self.power_off)
            .chain(&mut self.rank)
            .chain(&mut self.background)
            .chain(&mut self.shield_background)
            .chain(&mut self.fills)
            .chain(&mut self.scale)
            .chain(&mut self.self_heal)
            .chain(&mut self.talk_bubble)
            .chain(self.digital_shapes.iter_mut().map(|(_, shape)| shape));
        let labels = self
            .digital_text
            .iter_mut()
            .chain(&mut self.info_text)
            .chain(std::iter::once(&mut self.group))
            .flat_map(|label| label.text.iter_mut().chain(&mut label.rectangles));
        for piece in sprites.chain(labels) {
            piece.position[0] += offset[0];
            piece.position[1] += offset[1];
        }
    }

    fn cull_health_to_viewport(&mut self, viewport: StatusViewport) {
        self.background = self.background.take().filter(|pip| viewport.contains(pip));
        self.shield_background = self
            .shield_background
            .take()
            .filter(|pip| viewport.contains(pip));
        self.fills.retain(|pip| viewport.contains(pip));
        self.scale.retain(|pip| viewport.contains(pip));
        self.self_heal = self.self_heal.take().filter(|pip| viewport.contains(pip));
    }
}

fn keep_health_pips_screen_size<'a>(
    instances: impl IntoIterator<Item = &'a mut crate::render::batch::SpriteInstance>,
    anchor: (f32, f32),
    zoom: f32,
) {
    let zoom = if zoom.is_finite() && zoom > 0.0 {
        zoom
    } else {
        1.0
    };
    for instance in instances {
        instance.position[0] = anchor.0 + (instance.position[0] - anchor.0) / zoom;
        instance.position[1] = anchor.1 + (instance.position[1] - anchor.1) / zoom;
        instance.size[0] /= zoom;
        instance.size[1] /= zoom;
    }
}

fn keep_health_strip_screen_size(strip: &mut TechnoExtras, anchor: (f32, f32), zoom: f32) {
    keep_health_pips_screen_size(
        strip
            .background
            .iter_mut()
            .chain(strip.shield_background.iter_mut())
            .chain(strip.fills.iter_mut()),
        anchor,
        zoom,
    );
}

fn unit_strip_pixel_zoom(zoom: f32) -> f32 {

    zoom / (zoom + 1.0 / 64.0).floor().max(1.0)
}

fn unit_strip_middle(strip: &TechnoExtras, first_pip: usize, pips: u32) -> Option<(f32, f32)> {
    let middle = |picture: &SpriteInstance| {
        (
            picture.position[0] + picture.size[0] / 2.0,
            picture.position[1] + picture.size[1] / 2.0,
        )
    };
    match strip.fills.get(first_pip) {
        Some(pip) => {
            let (x, y) = middle(pip);
            Some((x + health_templates::unit_row_half_width(pips), y))
        }
        None => strip.background.as_ref().map(middle),
    }
}

#[cfg(feature = "phobos")]
fn shield_pip_frame(
    building: bool,
    hp: i32,
    ty: &crate::rules::phobos_shields::ShieldType,
    globals: &crate::rules::phobos_shields::ShieldGlobals,
) -> usize {
    let local = ty.pips(building);
    let pips = if local[0] != -1 {
        local
    } else {
        globals.pips(building)
    };
    let strength = f64::from(ty.strength());
    let yellow = ty.condition_yellow(globals.condition_yellow());
    let red = ty.condition_red(globals.condition_red());
    let pick = |fallback: i32| usize::try_from(fallback.max(0)).unwrap_or(0);
    if f64::from(hp) > yellow * strength && pips[0] != -1 {
        pick(pips[0])
    } else if f64::from(hp) > red * strength && (pips[1] != -1 || pips[0] != -1) {
        pick(if pips[1] == -1 { pips[0] } else { pips[1] })
    } else if pips[2] != -1 || pips[0] != -1 {
        pick(if pips[2] == -1 { pips[0] } else { pips[2] })
    } else {
        if building { 5 } else { 16 }
    }
}

#[cfg(feature = "phobos")]
fn shield_bar_instances(
    entity: &ObjectRecord,
    rules: &RuleSet,
    shape: &crate::render::selection_overlay::CenteredShapeStrip,
    pip_board: Option<&crate::render::selection_overlay::CenteredShapeStrip>,
    building: bool,
    length: i32,
    bracket: (f32, f32),
    bracket_delta: f32,
    strip: &mut TechnoExtras,
) {
    let Some(shield) = entity.shield() else {
        return;
    };
    let Some(ty) = rules.shield_type(shield.type_name()) else {
        return;
    };

    if shield.broken_non_respawning(ty) {
        return;
    }
    let globals = rules.shield_globals();
    if shield.hp() <= 0 && ty.pips_hide_if_no_strength() {
        return;
    }
    let strength = ty.strength();
    let total = if shield.is_active() && strength != 0 {
        ((f64::from(shield.hp()) / f64::from(strength) * f64::from(length)).round() as i32)
            .clamp(1, length.max(1))
    } else {
        0
    };
    let frame = shield_pip_frame(building, shield.hp(), ty, globals);
    let depth = if building { 0.0006 } else { 0.0005 };
    let instance = |frame: usize, point: (f32, f32)| {
        shape.instance(frame, point, depth).map(|mut instance| {
            instance.palette_light = crate::render::palette_light::PaletteLight::plain(53, 1000);
            instance
        })
    };
    if building {
        let empty_frame = ty
            .pips_building_empty()
            .or_else(|| globals.pips_building_empty())
            .unwrap_or(0);
        let empty_frame = usize::try_from(empty_frame.max(0)).unwrap_or(0);

        health_templates::shield_pips(
            HealthClass::Building,
            (0..total.max(0))
                .map(|_| frame)
                .chain((total.max(0)..length).map(|_| empty_frame)),
            bracket,
            |frame, point| strip.fills.extend(instance(frame, point)),
        );
        return;
    }
    let base = (bracket.0, bracket.1 + bracket_delta);
    let infantry = entity.category() == EntityCategory::Infantry;
    if entity.selection.is_selected()
        && let Some(board) = pip_board
    {
        let board_frame = if board.frame_count() > 2 { 2 } else { 0 } + usize::from(infantry);
        let offset = length + 1 + if infantry { length + 1 } else { 0 };

        strip.shield_background = health_templates::mark(Mark::ShieldBackground, None, board_frame)
            .and_then(|(board_frame, shift)| {
                board.instance(
                    board_frame,
                    health_templates::shifted((base.0 + offset as f32, base.1), shift),
                    depth,
                )
            })
            .map(|mut instance| {
                instance.palette_light =
                    crate::render::palette_light::PaletteLight::plain(53, 1000);
                instance
            });
    }
    health_templates::shield_pips(
        if infantry {
            HealthClass::Infantry
        } else {
            HealthClass::Vehicle
        },
        (0..total.max(0)).map(|_| frame),
        base,
        |frame, point| strip.fills.extend(instance(frame, point)),
    );
}

#[cfg(feature = "phobos")]
fn phobos_insignia_type<'r>(
    sim: &crate::sim::world::Simulation,
    entity: &ObjectRecord,
    rules: &'r RuleSet,
    observer_id: Option<crate::sim::intern::InternedId>,
    disguised: bool,
) -> Option<&'r crate::rules::object_type::ObjectType> {
    let globals = rules.phobos_draw_globals();
    let is_observer = observer_id.is_some_and(|player| sim.session().is_observer_house(player));
    let allied_with_player = |owner: crate::sim::intern::InternedId| {
        observer_id.is_some_and(|player| {
            sim.house_alliances()
                .is_allied(sim.interner(), owner, player)
        })
    };
    let mut object = sim.interner().object_type(entity.type_ref(), rules)?;
    let mut house = Some(entity.owner());

    let blinking_visible = is_observer
        || observer_id.is_some_and(|player| {
            crate::sim::combat::can_target_house(
                globals.disguise_blinking_visibility,
                player,
                entity.owner(),
                sim.houses(),
                sim.house_alliances(),
                sim.interner(),
            )
        });
    if disguised
        && !blinking_visible
        && let Some(disguise) = entity.disguise.as_ref()
    {
        let mut worn_object = false;
        if let Some(type_id) = disguise.type_id() {
            let name = sim.interner().resolve(type_id);
            if let Some(worn) = rules.object(name) {
                object = worn;
                house = disguise.house();
                worn_object = true;
            }
        }

        if !worn_object && !(is_observer || allied_with_player(entity.owner())) {
            return None;
        }
    }

    let show_enemy = object
        .phobos_insignia
        .show_enemy
        .unwrap_or(globals.enemy_insignia);
    (house.is_some_and(allied_with_player) || is_observer || show_enemy).then_some(object)
}

#[cfg(feature = "phobos")]
fn phobos_insignia_draw<'a>(
    sim: &crate::sim::world::Simulation,
    entity: &ObjectRecord,
    rules: &RuleSet,
    overlay: &'a crate::render::selection_overlay::SelectionOverlay,
    observer_id: Option<crate::sim::intern::InternedId>,
    disguised: bool,
    hovered_id: Option<u64>,
    sx: f32,
    sy: f32,
) -> Option<(
    &'a crate::render::selection_overlay::CenteredShapeStrip,
    usize,
    (f32, f32),
    Option<String>,
)> {
    let globals = rules.phobos_draw_globals();
    if globals.only_on_selected
        && !entity.selection.is_selected()
        && hovered_id != Some(entity.stable_id())
    {
        return None;
    }
    let object = phobos_insignia_type(sim, entity, rules, observer_id, disguised)?;
    use crate::sim::combat::veterancy::{raw_is_elite, raw_is_veteran};
    let raw = entity.veterancy.raw();
    let rank = if raw_is_elite(raw) {
        2
    } else if raw_is_veteran(raw) {
        1
    } else {
        0
    };
    let weapon = object
        .gunner_turrets
        .is_gunner()
        .then(|| entity.current_weapon_number())
        .and_then(|index| usize::try_from(index).ok());
    let passengers = (object.passengers > 0)
        .then(|| {
            let cargo = entity.passenger_role.cargo();
            let index = if object.phobos_passengers_by_size {
                cargo.map_or(0, crate::app::presentation::frame::Cargo::total_size)
            } else {
                cargo.map_or(0, |cargo| cargo.count() as i32)
            };
            index.min(object.passengers)
        })
        .and_then(|index| usize::try_from(index).ok());
    let insignia = object.phobos_insignia.select(weapon, passengers);

    let mut shape = None;
    for layer in &insignia.layers {
        if let Some(found) = layer[rank]
            .iter()
            .rev()
            .find_map(|name| Some((overlay.insignia_shape(name)?, name)))
        {
            shape = Some(found);
        }
    }
    let (shape, custom) = match shape {
        Some((shape, name)) => (shape, Some(name.clone())),
        None => (overlay.pips()?, None),
    };
    let frame = usize::try_from(insignia.frame(rank, custom.is_some())?).ok()?;
    let (mut x, mut y) = (sx, sy);
    match entity.category() {
        EntityCategory::Infantry => {
            x += globals.adjust_infantry[0] as f32;
            y += globals.adjust_infantry[1] as f32;
        }
        EntityCategory::Structure => {
            if let Some(anchor) = globals.buildings_anchor {
                (x, y) = crate::app::presentation::digital_display::building_bracket(
                    entity, object, rules, anchor,
                );
            }
            x += globals.adjust_buildings[0] as f32;
            y += globals.adjust_buildings[1] as f32;
        }
        _ => {
            x += globals.adjust_units[0] as f32;
            y += globals.adjust_units[1] as f32;
        }
    }
    if globals.use_pixel_selection_bracket_delta {
        y += object.pixel_selection_bracket_delta as f32;
    }
    Some((shape, frame, (x, y), custom))
}

#[cfg(not(feature = "phobos"))]
fn ares_insignia_visible(
    sim: &crate::sim::world::Simulation,
    owner: crate::sim::intern::InternedId,
    viewer: Option<crate::sim::intern::InternedId>,
    show_enemy: bool,
) -> bool {
    show_enemy
        || viewer.is_some_and(|viewer| {
            sim.house_alliances()
                .is_allied(sim.interner(), owner, viewer)
                || sim.session().is_observer_house(viewer)
        })
}

#[cfg(not(feature = "phobos"))]
fn stock_rank_frames() -> (usize, usize, usize) {
    if crate::util::ra2_launch::enabled() {
        (13, 14, 18)
    } else {
        (14, 15, 19)
    }
}

fn stock_ammo_pip_frame() -> u8 {
    ammo_pip_frame_for(crate::util::ra2_launch::enabled())
}

fn ammo_pip_frame_for(ra2: bool) -> u8 {
    if ra2 { 12 } else { 13 }
}

#[cfg(not(feature = "phobos"))]
fn ares_insignia_draw<'a>(
    sim: &crate::sim::world::Simulation,
    entity: &ObjectRecord,
    object: &crate::rules::object_type::ObjectType,
    rules: &RuleSet,
    overlay: &'a crate::render::selection_overlay::SelectionOverlay,
    observer_id: Option<crate::sim::intern::InternedId>,
) -> Option<(
    &'a crate::render::selection_overlay::CenteredShapeStrip,
    usize,
    Option<String>,
)> {
    use crate::sim::combat::veterancy::{raw_is_elite, raw_is_veteran};
    let insignia = &object.ares_insignia;
    let show_enemy = insignia
        .show_enemy
        .unwrap_or_else(|| rules.ares_enemy_insignia());
    if !ares_insignia_visible(sim, entity.owner(), observer_id, show_enemy) {
        return None;
    }
    let raw = entity.veterancy.raw();
    let (veteran_frame, elite_frame, _) = stock_rank_frames();
    let (rank, stock_frame) = if raw_is_elite(raw) {
        (2, elite_frame as i32)
    } else if raw_is_veteran(raw) {
        (1, veteran_frame as i32)
    } else {
        (0, -1)
    };
    let custom = insignia.images[rank]
        .iter()
        .rev()
        .find_map(|name| Some((overlay.insignia_shape(name)?, name)));
    let (shape, default_frame, name) = match custom {
        Some((shape, name)) => (shape, 0, Some(name.clone())),
        None => (overlay.pips()?, stock_frame, None),
    };
    let frame = match insignia.frames[rank] {
        frame if frame < 0 => default_frame,
        frame => frame,
    };
    usize::try_from(frame)
        .ok()
        .map(|frame| (shape, frame, name))
}

fn repair_wrench_admitted(
    sim: &crate::sim::world::Simulation,
    entity: &ObjectRecord,
    rules: Option<&RuleSet>,
    local_owner: Option<&str>,
) -> bool {
    let ares_form = rules.is_some_and(RuleSet::ares_form);
    let repairing = entity.category() == EntityCategory::Structure && entity.repairing.is_on();
    if ares_form {
        repairing
            && !entity.is_warped_out()
            && !entity.is_warping_in()
            && (local_owner
                .and_then(|name| sim.interner().get(name))
                .is_none_or(|viewer| {
                    sim.house_alliances()
                        .is_allied(sim.interner(), viewer, entity.owner())
                })
                || (entity.cloak.as_ref().is_none_or(|cloak| cloak.state() == 0)
                    && rules.is_none_or(RuleSet::ares_enemy_wrench)))
    } else {
        repairing
    }
}

fn power_off_marker_admitted(sim: &crate::sim::world::Simulation, entity: &ObjectRecord) -> bool {
    let session = sim.session();
    entity.category() == EntityCategory::Structure
        && entity.hud.toggled_off()
        && (sim.house_is_human_player(entity.owner())
            || session
                .current_house()
                .is_some_and(|player| session.is_observer_house(player)))
}

fn ares_status_marker_frame(
    frame: i32,
    options: &crate::sim::game_options::GameOptions,
    frames: usize,
) -> i32 {
    let cycle = (options.speed_normalize(14) / 4).max(2);
    (frames as i32).wrapping_mul(frame % cycle) / cycle
}

pub(crate) fn techno_extras_for_parent(
    sim: &crate::sim::world::Simulation,
    entity: &ObjectRecord,
    rules: Option<&RuleSet>,
    overlay: &crate::render::selection_overlay::SelectionOverlay,
    hovered_id: Option<u64>,
    local_owner: Option<&str>,
    viewport: StatusViewport,
    health_bars: HealthBarMode,
) -> TechnoExtras {
    let mut strip = TechnoExtras::default();

    if entity.sinking.is_active() || entity.passenger_role.is_inside_transport() {
        return strip;
    }

    let ares_form = rules.is_some_and(RuleSet::ares_form);
    let ares = rules.is_some_and(RuleSet::ares);
    let local_owner_id = local_owner.and_then(|name| sim.interner().get(name));

    let bomb = entity.hud.bomb();
    let bomb_visible = bomb.is_some_and(|bomb| {
        viewport.ignore_visibility || (local_owner.is_some() && bomb.seen_by_observer)
    });
    let repairing = repair_wrench_admitted(sim, entity, rules, local_owner);

    let repairing = if ares_form {
        repairing && overlay.repair_wrench().is_some()
    } else {
        repairing
    };
    let power_off = if ares_form {
        overlay.power_off().is_some() && power_off_marker_admitted(sim, entity)
    } else {
        false
    };
    if (bomb_visible || repairing || power_off)
        && (viewport.ignore_visibility
            || local_owner_id
                .zip(sim.resolved_terrain())
                .is_some_and(|(viewer, terrain)| {
                    let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(terrain);
                    !crate::sim::vision::cell_is_shrouded(
                        sim.fog(),
                        &cells,
                        viewer,
                        (entity.position.rx(), entity.position.ry()),
                    )
                }))
    {

        let render = if entity.category() == EntityCategory::Structure {
            crate::sim::movement::ground_pose::building_render_order_parts(
                entity.hud.location,
                false,
                false,
            )
            .0
        } else {
            entity.hud.get_coords
        };
        let point = crate::util::lepton::absolute_leptons_to_screen(render.x, render.y, render.z);

        let prefix = |shape: &crate::render::selection_overlay::CenteredShapeStrip,
                      mark: Mark,
                      frame: usize,
                      shift: f32| {
            let (frame, offset) = health_templates::mark(mark, None, frame)?;
            let at = health_templates::shifted((point.0 + shift, point.1 + shift), offset);
            let mut instance = shape.instance(frame, at, 0.0)?;

            instance.palette_light = crate::render::palette_light::PaletteLight::plain(1, 1000);
            in_view(
                instance.position[0],
                instance.position[1],
                instance.size[0],
                instance.size[1],
                viewport.camera[0],
                viewport.camera[1],
                viewport.size[0],
                viewport.size[1],
                48.0,
            )
            .then_some(instance)
        };

        let images: &[String] = if ares_form {
            bomb.map_or(&[][..], |bomb| &bomb.images[..])
        } else {
            &[]
        };
        if bomb_visible
            && rules.is_some()
            && let (Some(bomb), Some((image, shape))) = (bomb, overlay.bomb_image(images))
            && let Some(frame) = bomb.clock_frame(
                sim.session().binary_frame() as i32,
                shape.frame_count(),
                ares_form,
            )
            && let Ok(frame) = usize::try_from(frame)
        {
            strip.bomb_clock = prefix(shape, Mark::BombClock, frame, 0.0);
            strip.bomb_image = image;
        }
        let binary_frame = sim.session().binary_frame() as i32;
        let options = sim.session().game_options();
        if repairing && let Some(shape) = overlay.repair_wrench() {
            let frame = if ares_form {
                ares_status_marker_frame(binary_frame, options, shape.frame_count())
            } else {
                repair_wrench_frame(binary_frame, options)
            };

            let shift = if power_off { -7.0 } else { 0.0 };
            if let Ok(frame) = usize::try_from(frame) {
                strip.wrench = prefix(shape, Mark::Wrench, frame, shift);
            }
        }

        if ares_form
            && power_off
            && let Some(shape) = overlay.power_off()
            && let Ok(frame) = usize::try_from(ares_status_marker_frame(
                binary_frame,
                options,
                shape.frame_count(),
            ))
        {
            strip.power_off = prefix(
                shape,
                Mark::PowerOff,
                frame,
                if repairing { 18.0 } else { 0.0 },
            );
        }
    }
    if admitted_techno_observer(sim, entity, local_owner_id).is_none() {
        return strip;
    }

    let coord = entity.hud.get_coords;
    let (sx, sy) = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
    let object = rules.and_then(|rules| sim.interner().object_type(entity.type_ref(), rules));
    let instance = |shape: &crate::render::selection_overlay::CenteredShapeStrip,
                    frame: usize,
                    point: (f32, f32),
                    depth: f32| {
        let mut instance = shape.instance(frame, point, depth)?;

        instance.palette_light = crate::render::palette_light::PaletteLight::plain(53, 1000);
        Some(instance)
    };

    let rank = |shape: &crate::render::selection_overlay::CenteredShapeStrip,
                frame: usize,
                point: (f32, f32)| {
        health_templates::mark(Mark::Rank, Some(HealthClass::of(entity.category())), frame)
            .and_then(|(frame, offset)| {
                instance(
                    shape,
                    frame,
                    health_templates::shifted(point, offset),
                    0.0006,
                )
            })
            .filter(|rank| viewport.contains(rank))
            .map(|mut rank| {
                rank.z_adjust = -2.0;
                rank
            })
    };

    let observer_id = local_owner_id;
    let disguised = observer_id.is_some() && entity.seen.disguised_to_observer;
    let character = entity.seen.visual_character;

    #[cfg(not(feature = "phobos"))]
    if !ares_form && !disguised && character != 5 {
        use crate::sim::combat::veterancy::{raw_is_elite, raw_is_negative, raw_is_veteran};

        let raw = entity.veterancy.raw();
        let (veteran_frame, elite_frame, negative_frame) = stock_rank_frames();
        let frame = if raw_is_veteran(raw) {
            Some(veteran_frame)
        } else if raw_is_elite(raw) {
            Some(elite_frame)
        } else if raw_is_negative(raw) {
            Some(negative_frame)
        } else {
            None
        };
        if let (Some(frame), Some(shape)) = (frame, overlay.pips()) {
            strip.rank = rank(shape, frame, (sx, sy));
        }
    }
    #[cfg(feature = "phobos")]
    if character != 5
        && let Some(rules) = rules
        && let Some((shape, frame, point, insignia)) = phobos_insignia_draw(
            sim,
            entity,
            rules,
            overlay,
            observer_id,
            disguised,
            hovered_id,
            sx,
            sy,
        )
    {
        strip.rank = rank(shape, frame, point);
        strip.rank_insignia = strip.rank.is_some().then_some(insignia).flatten();
    }
    #[cfg(not(feature = "phobos"))]
    if ares_form
        && !disguised
        && character != 5
        && let (Some(rules), Some(object)) = (rules, object)
        && let Some((shape, frame, insignia)) =
            ares_insignia_draw(sim, entity, object, rules, overlay, observer_id)
    {
        strip.rank = rank(shape, frame, (sx, sy));
        strip.rank_insignia = strip.rank.is_some().then_some(insignia).flatten();
    }
    let widened = health_strip_widened(
        sim,
        entity,
        health_bars,
        object.is_some_and(|object| entity.health.is_full(object.strength)),
        observer_id,
        viewport.ignore_visibility,
    );
    let (draw_background, draw_health) =
        health_strip_visibility(sim, entity, hovered_id, observer_id, widened, ares);
    if !draw_health {
        return strip;
    }

    let filled_count = |strength: i32, count: i32| {
        use crate::util::native_x87::MaskedX87Chop53 as X87;
        X87::ftol_i32_low_masked(X87::mul(
            entity.health.ratio(strength),
            X87::load_i32(count),
        ))
        .clamp(1, count)
    };
    if entity.category() == EntityCategory::Structure {
        let (Some(rules), Some(object), Some(shape)) = (rules, object, overlay.pips()) else {
            return strip;
        };

        if ares_form && object.ares_firestorm_wall() {
            return strip;
        }
        let geometry = BuildingBarGeometry::new(rules, object);
        let (ax, ay) = geometry.edge;
        let num_pips = geometry.num_pips;

        if num_pips <= 0 {
            return strip;
        }

        let pip_zoom = viewport.zoom.clamp(f32::MIN_POSITIVE, 1.0);
        let num_pips = if pip_zoom < 1.0 {
            (((num_pips - 1) as f32 * pip_zoom).floor() as i32) + 1
        } else {
            num_pips
        };

        #[cfg(feature = "phobos")]
        {
            let top = geometry.first_pip(sx, sy);
            let bracket = (top.0 - 6.0, top.1 - 3.0);
            shield_bar_instances(
                entity,
                rules,
                shape,
                overlay.pipbrd(),
                true,
                num_pips,
                bracket,
                0.0,
                &mut strip,
            );
        }
        let filled = filled_count(object.strength, num_pips);

        let band = match crate::sim::combat::health_category(
            entity.health.current(),
            object.strength,
            rules.general.condition_red,
            rules.general.condition_yellow,
        ) {
            0 => HealthBand::Red,
            1 => HealthBand::Yellow,
            _ => HealthBand::Green,
        };
        let start = geometry.first_pip(sx, sy);
        strip.fills.reserve(num_pips as usize);

        health_templates::bar(
            HealthClass::Building,
            false,
            Some((band, filled, num_pips)),
            start,
            |pip| {
                strip
                    .fills
                    .extend(instance(shape, pip.frame, pip.point, 0.0006))
            },
        );
        if pip_zoom < 1.0 {
            keep_health_strip_screen_size(&mut strip, start, pip_zoom);
        }

        health_templates::scale_pips(
            HealthClass::Building,
            scale_pip_draws(sim, entity, hovered_id, local_owner_id, rules),
            (sx + ax as f32, sy + ay as f32),
            |frame, point| strip.fills.extend(instance(shape, frame, point, 0.0006)),
        );
        strip.cull_health_to_viewport(viewport);
        return strip;
    }
    let delta = object.map_or(0.0, |object| object.pixel_selection_bracket_delta as f32);
    let infantry = entity.category() == EntityCategory::Infantry;

    let (num_pips, class) = if infantry {
        (UNIT_PIPS_INFANTRY, HealthClass::Infantry)
    } else {
        (UNIT_PIPS_VEHICLE, HealthClass::Vehicle)
    };

    let anchor = (sx, sy + delta);
    if draw_background && let Some(shape) = overlay.pipbrd() {
        health_templates::bar(class, true, None, anchor, |border| {
            strip.background = instance(shape, border.frame, border.point, 0.0006);
        });
    }
    let (Some(rules), Some(object), Some(shape)) = (rules, object, overlay.pips()) else {
        let middle = unit_strip_middle(&strip, strip.fills.len(), num_pips).unwrap_or((sx, sy));
        keep_health_strip_screen_size(&mut strip, middle, unit_strip_pixel_zoom(viewport.zoom));
        strip.cull_health_to_viewport(viewport);
        return strip;
    };

    #[cfg(feature = "phobos")]
    {
        let [left, top, _, _] = foot_select_bracket(sx, sy, infantry);
        let bracket = (left - 1.0, top);
        let type_delta = entity
            .shield()
            .and_then(|shield| rules.shield_type(shield.type_name()))
            .map_or(0.0, |ty| ty.bracket_delta() as f32);
        shield_bar_instances(
            entity,
            rules,
            shape,
            overlay.pipbrd(),
            false,
            num_pips as i32,
            bracket,
            delta + type_delta - 3.0,
            &mut strip,
        );
    }
    let filled = filled_count(object.strength, num_pips as i32) as u32;

    use crate::util::native_x87::MaskedX87Ordering::Greater;
    let band = if entity
        .health
        .compare_ratio(object.strength, rules.general.condition_red)
        != Greater
    {
        HealthBand::Red
    } else if entity
        .health
        .compare_ratio(object.strength, rules.general.condition_yellow)
        != Greater
    {
        HealthBand::Yellow
    } else {
        HealthBand::Green
    };
    strip.fills.reserve(filled as usize);

    let first_pip = strip.fills.len();
    health_templates::bar(
        class,
        false,
        Some((band, filled as i32, num_pips as i32)),
        anchor,
        |pip| {
            strip
                .fills
                .extend(instance(shape, pip.frame, pip.point, 0.0005))
        },
    );

    if let Some(art) = overlay.scale_pips() {
        health_templates::scale_pips(
            class,
            scale_pip_draws(sim, entity, hovered_id, local_owner_id, rules),
            (sx, sy),
            |frame, point| strip.scale.extend(instance(art, frame, point, 0.0004)),
        );
    }

    if entity_status_pips_drawable(sim, entity, hovered_id, observer_id, Some(rules)) {
        let (infantry_heal, unit_heal) =
            sim.houses().get(&entity.owner()).map_or((0, 0), |house| {
                (house.self_heal_infantry(), house.self_heal_units())
            });
        if let Some(arm) =
            self_heal_pip(entity.category(), object.organic, infantry_heal, unit_heal)
        {
            let period = match arm {
                SelfHealPip::Organic => rules.general.self_heal_infantry_frames,
                SelfHealPip::Units => rules.general.self_heal_unit_frames,
            };
            let frame = sim.session().binary_frame() as i32;

            let remainder = frame.checked_rem(period).unwrap_or(i32::MAX);
            let selector = u8::from(remainder <= 5 && entity.health.current() < object.strength);

            strip.self_heal = health_templates::mark(Mark::SelfHeal, Some(class), arm.frame())
                .and_then(|(frame, offset)| {
                    instance(
                        shape,
                        frame,
                        health_templates::shifted((sx, sy), offset),
                        0.0004,
                    )
                })
                .map(|mut instance| {
                    instance.draw_state =
                        crate::render::draw_state::DrawState::from_native_selector(0, selector);
                    instance
                });
        }
    }

    let middle = unit_strip_middle(&strip, first_pip, num_pips).unwrap_or((sx, sy));
    keep_health_strip_screen_size(&mut strip, middle, unit_strip_pixel_zoom(viewport.zoom));
    strip.cull_health_to_viewport(viewport);
    strip
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ScalePipDraw {
    pub slot: usize,
    pub frame: usize,

    pub lift: i16,
}

#[derive(Clone, Copy, Debug, Default)]
struct UniformPips {
    count: u16,
    frame: u8,
    lift: i8,

    gap_after_first: u8,
}

impl UniformPips {
    fn draws(self) -> impl ExactSizeIterator<Item = ScalePipDraw> {
        (0..usize::from(self.count)).map(move |slot| ScalePipDraw {
            slot: if slot == 0 {
                0
            } else {
                slot + usize::from(self.gap_after_first)
            },
            frame: usize::from(self.frame),
            lift: i16::from(self.lift),
        })
    }
}

#[derive(Default)]
struct ScalePipRows {

    individual: Vec<ScalePipDraw>,
    uniform: UniformPips,
}

const PIP_ROW_LIMIT: usize = 256;

pub(super) fn passenger_pip_filler_count(size: f64) -> i32 {
    use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF64Bits};

    let size_minus_one = X87::sub(
        X87::load_f64(NativeF64Bits::from_bits(size.to_bits())),
        X87::load_i32(1),
    );
    X87::ftol_i32_low_masked(size_minus_one)
}

fn ares_passenger_pip_frames(
    sim: &crate::sim::world::Simulation,
    entity: &crate::sim::game_entity::GameEntity,
    object: &crate::rules::object_type::ObjectType,
    rules: &RuleSet,
) -> (Vec<usize>, usize) {
    use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF64Bits};

    let max = usize::try_from(object.pip_max(rules))
        .unwrap_or(0)
        .min(PIP_ROW_LIMIT);
    let pip_of = |id: u64| {
        let passenger = sim.entities().get(id)?;
        let kind = sim.interner().object_type(passenger.type_ref(), rules)?;
        Some((passenger.category(), kind))
    };
    let mut unit_frame = 5;
    let mut by_size = object.ares_passengers_by_size();
    if entity.category() == EntityCategory::Structure {
        if object.absorbs_passengers() {
            unit_frame = 4;
            by_size = false;
        }
        if let Some((max_cap, members)) = sim.ares_tunnel_pip_contents(entity.stable_id(), rules) {
            let count = max.min(max_cap as u32 as usize);
            let mut frames = vec![0; count];
            for (frame, &member) in frames.iter_mut().zip(members) {
                *frame = match pip_of(member) {
                    Some((EntityCategory::Infantry, kind)) => kind.pip() as usize,
                    _ => 4,
                };
            }
            return (frames, 0);
        }
    }
    let mut frames = vec![0; max];
    let mut next = 0;
    let passengers = entity
        .passenger_role()
        .cargo()
        .map_or(&[][..], |cargo| cargo.passengers());
    for &id in passengers.iter().rev() {
        let Some((category, kind)) = pip_of(id) else {
            continue;
        };
        let frame = match category {
            EntityCategory::Infantry => kind.pip() as usize,
            EntityCategory::Unit => unit_frame,
            _ => 1,
        };
        let size = if by_size {
            X87::fistp_i32_masked(X87::load_f64(NativeF64Bits::from_bits(kind.size.to_bits())))
        } else {
            1
        };
        let free = max - next;
        let count = usize::try_from(size).unwrap_or(0).min(free);
        if count > 0 {
            frames[next] = frame;
            frames[next + 1..next + count].fill(3);
            next += count;
        }
    }
    (frames, usize::from(object.gunner))
}

pub(crate) fn scale_pip_draws<'a>(
    sim: &crate::sim::world::Simulation,
    entity: &'a ObjectRecord,
    hovered_id: Option<u64>,
    local_owner_id: Option<crate::sim::intern::InternedId>,
    rules: &RuleSet,
) -> impl Iterator<Item = ScalePipDraw> + 'a {

    let show = !entity.driver_killed()
        && !entity.sinking.is_active()
        && !entity.passenger_role.is_inside_transport()
        && entity_status_pips_drawable(sim, entity, hovered_id, local_owner_id, Some(rules));
    show.then_some(&entity.hud)
        .into_iter()
        .flat_map(HudFacts::scale_pips)
}

fn scale_pip_rows(
    sim: &crate::sim::world::Simulation,
    entity: &crate::sim::game_entity::GameEntity,
    object: Option<&crate::rules::object_type::ObjectType>,
    rules: &RuleSet,
) -> ScalePipRows {
    let mut rows = ScalePipRows::default();
    let Some(object) = object else {
        return rows;
    };
    let building = entity.category() == EntityCategory::Structure;
    let pip = |slot: usize, frame: usize| ScalePipDraw {
        slot,
        frame,
        lift: 0,
    };
    let pips = &mut rows.individual;

    if object.spawns_number > 0
        && let Some(manager) = entity.spawn_manager()
    {
        let docked = manager.count_docked_spawns();
        pips.extend(
            (0..object.spawns_number as usize).map(|slot| pip(slot, usize::from(slot < docked))),
        );
    }

    if building && object.show_occupant_pips && object.max_number_occupants > 0 {
        let occupants = entity.passenger_role().occupants().ids();
        let slots = (object.max_number_occupants as usize).min(PIP_ROW_LIMIT);
        pips.extend((0..slots).map(|slot| {
            let frame = occupants
                .get(slot)
                .and_then(|id| sim.entities().get(*id))
                .and_then(|passenger| sim.interner().object_type(passenger.type_ref(), rules))
                .map_or(6, |passenger| passenger.occupy_pip() as usize);
            pip(slot, frame)
        }));
    }

    if rules.ares()
        && object.passengers > 0
        && object.pip_scale == crate::rules::object_type::PipScale::Passengers
    {
        let (frames, gap_after) = ares_passenger_pip_frames(sim, entity, object, rules);
        pips.extend(frames.into_iter().enumerate().map(|(slot, frame)| {
            pip(
                slot + usize::from(gap_after != 0 && slot >= gap_after),
                frame,
            )
        }));
        return rows;
    }
    if object.passengers > 0 && !rules.ares() {
        let slots = usize::try_from(object.pip_max(rules))
            .unwrap_or(0)
            .min(PIP_ROW_LIMIT);
        let empty = UniformPips {
            count: slots as u16,

            gap_after_first: if object.gunner { 2 } else { 0 },
            ..UniformPips::default()
        };
        let cargo = entity.passenger_role().cargo();
        let absorber = building && object.absorbs_passengers();
        if !absorber && cargo.is_some_and(|cargo| cargo.total_size() > slots as i32) {

            return rows;
        }
        let Some(cargo) = cargo.filter(|cargo| !cargo.passengers().is_empty()) else {
            rows.uniform = empty;
            return rows;
        };
        let row_start = pips.len();
        pips.extend(empty.draws());

        if absorber {
            for (slot, &id) in cargo.passengers().iter().take(slots).enumerate() {
                let Some(passenger) = sim.entities().get(id) else {
                    break;
                };
                let Some(kind) = sim.interner().object_type(passenger.type_ref(), rules) else {
                    break;
                };
                pips[row_start + slot].frame = match passenger.category() {
                    EntityCategory::Infantry => kind.pip() as usize,
                    EntityCategory::Unit => 4,
                    _ => 1,
                };
            }
            return rows;
        }

        let Ok(mut next) = usize::try_from(cargo.total_size()) else {
            return rows;
        };
        for &id in cargo.passengers() {
            let Some(passenger) = sim.entities().get(id) else {
                break;
            };
            let Some(kind) = sim.interner().object_type(passenger.type_ref(), rules) else {
                break;
            };
            let frame = match passenger.category() {
                EntityCategory::Infantry => kind.pip() as usize,
                EntityCategory::Unit => 5,
                _ => 1,
            };

            if matches!(
                passenger.category(),
                EntityCategory::Infantry | EntityCategory::Unit
            ) {
                for _ in 0..passenger_pip_filler_count(kind.size).max(0) {
                    let Some(index) = next.checked_sub(1) else {
                        break;
                    };
                    pips[row_start + index].frame = 3;
                    next = index;
                }
            }
            let Some(index) = next.checked_sub(1) else {
                break;
            };
            pips[row_start + index].frame = frame;
            next = index;
        }
        return rows;
    }
    if object.pip_scale == crate::rules::object_type::PipScale::Ammo {

        if object.pip_wrap() != 0 {
            return rows;
        }
        let filled = entity
            .techno_pip_fill_level(object, rules, None)
            .clamp(0, object.pip_max(rules).max(0))
            .min(PIP_ROW_LIMIT as i32);

        rows.uniform = UniformPips {
            count: filled as u16,
            frame: stock_ammo_pip_frame(),
            lift: -3,
            gap_after_first: 0,
        };
        return rows;
    }
    if object.pip_scale == crate::rules::object_type::PipScale::MindControl {

        let maximum = object.pip_max(rules);
        let slots = usize::try_from(maximum).unwrap_or(0).min(PIP_ROW_LIMIT);
        let manager = entity.capture_manager();

        let effective = sim.capture_effective_count(entity.stable_id(), rules);
        let count = entity.techno_pip_fill_level(object, rules, effective);

        pips.extend(
            (0..slots).map(|slot| pip(slot, usize::from((slot as i64) < i64::from(count)))),
        );

        if let Some(manager) = manager {
            let effective = effective.unwrap_or_else(|| manager.count());
            if let Some(active) = manager.overload_pip_state(effective) {
                pips.push(pip(slots, if active { 3 } else { 4 }));
            }
        }
        return rows;
    }
    if object.pip_scale != crate::rules::object_type::PipScale::Tiberium {
        return rows;
    }

    let bales = entity.storage_bales();
    let gems = bales
        .iter()
        .filter(|bale| bale.resource_type == crate::sim::miner::ResourceType::Gem)
        .count();
    let ore = bales.len() - gems;
    let maximum = object.pip_max(rules);
    let slots = usize::try_from(maximum).unwrap_or(0).min(PIP_ROW_LIMIT);

    let count = |amount: usize| {
        let rounded =
            crate::sim::game_entity::rounded_pip_quantity(amount as i32, object.storage, maximum);
        usize::try_from(rounded).unwrap_or(0).min(slots)
    };
    let gem_pips = count(gems);
    let ore_pips = count(ore).min(slots - gem_pips);
    pips.extend((0..slots).map(|slot| {
        let frame = if slot < gem_pips {
            5
        } else if slot < gem_pips + ore_pips {
            2
        } else {
            0
        };
        pip(slot, frame)
    }));
    rows
}

fn active_cursor_id(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
    targets: &CursorTargets,
) -> Option<CursorId> {
    match_state.match_presentation.software_cursor.as_ref()?;
    let kind = current_cursor_feedback_kind(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
        targets,
    );
    match_state.input.note_shown_cursor(kind);
    let id: CursorId = kind
        .and_then(cursor_id_for_feedback)
        .unwrap_or(CursorId::Default);
    loaded_cursor_sequence(&match_state.match_presentation, id).map(|_| id)
}

fn loaded_cursor_sequence(
    presentation: &MatchPresentationState,
    id: CursorId,
) -> Option<&SoftwareCursorSequence> {
    presentation.software_cursor.as_ref()?.get(id)
}

pub(crate) fn shown_cursor_id(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
) -> Option<CursorId> {
    let targets = CursorTargets::read(platform, frontend, match_state);
    active_cursor_id(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
        &targets,
    )
}

pub(crate) fn static_default_cursor(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
) -> bool {
    if !crate::app::state::use_software_cursor(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
    ) {
        return false;
    }
    let targets = CursorTargets::read(platform, frontend, match_state);
    active_cursor_id(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
        &targets,
    )
    .is_some_and(|id| {
        id == CursorId::Default
            && loaded_cursor_sequence(&match_state.match_presentation, id)
                .is_some_and(|sequence| sequence.interval_ms == 0)
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SoftwareCursorDraw {
    id: CursorId,
    frame: usize,
}

pub(crate) fn build_software_cursor_instances(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
    targets: &CursorTargets,
) -> (Vec<SpriteInstance>, Option<SoftwareCursorDraw>) {
    if !crate::app::state::use_software_cursor(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
    ) || !match_state.input.cursor_visibility.is_visible()
    {
        return (Vec::new(), None);
    }
    let Some(id) = active_cursor_id(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
        targets,
    ) else {
        return (Vec::new(), None);
    };
    let Some(sequence) = loaded_cursor_sequence(&match_state.match_presentation, id) else {
        return (Vec::new(), None);
    };

    let Some(animated) = match_state.input.software_cursor_frame_index(id, sequence) else {
        return (Vec::new(), None);
    };
    let (id, sequence, index) = if id == CursorId::Default
        && crate::app::input::planning_mode::node_at_cursor(
            platform,
            renderer,
            frontend,
            match_state,
            persistence,
        )
        .is_some()
    {

        let Some(cursor) = match_state.match_presentation.software_cursor.as_ref() else {
            return (Vec::new(), None);
        };
        let (small, frame) = cursor.planning_arrow();
        let Some(small_sequence) = cursor.get(small) else {
            return (Vec::new(), None);
        };
        (small, small_sequence, frame)
    } else {
        (id, sequence, animated)
    };
    let Some(frame) = sequence.frames.get(index) else {
        return (Vec::new(), None);
    };
    if crate::app::input::hardware_cursor::takes_cursor(
        platform,
        renderer,
        &frontend.screen,
        &match_state.input,
        id,
        index,
    ) {
        return (Vec::new(), None);
    }

    let sprite = SpriteInstance {
        position: [
            match_state.input.cursor_x + match_state.input.camera_x - sequence.hotspot[0],
            match_state.input.cursor_y + match_state.input.camera_y - sequence.hotspot[1],
        ],
        size: [frame.width, frame.height],
        uv_origin: [0.0, 0.0],
        uv_size: [1.0, 1.0],
        depth: 0.0001,
        tint: [1.0, 1.0, 1.0],
        alpha: 1.0,
        ..Default::default()
    };
    (vec![sprite], Some(SoftwareCursorDraw { id, frame: index }))
}

pub(crate) fn software_cursor_texture(
    presentation: &MatchPresentationState,
    draw: SoftwareCursorDraw,
) -> Option<&BatchTexture> {
    let cursor = presentation.software_cursor.as_ref()?;
    Some(&cursor.get(draw.id)?.frames.get(draw.frame)?.texture)
}

fn status_entity_visible_plain(
    local_owner: Option<crate::sim::intern::InternedId>,
    fog: &crate::sim::vision::FogState,
    pos: &Position,
    entity_owner: crate::sim::intern::InternedId,
    ignore_visibility: bool,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> bool {
    if ignore_visibility {
        return true;
    }
    let Some(local_owner) = local_owner else {
        return true;
    };
    if local_owner == entity_owner {
        return true;
    }
    fog.shows_objects_to(local_owner, pos.rx(), pos.ry(), false, terrain)
}

#[cfg(all(test, tests_app_presentation))]
#[path = "mind_control_pip_tests.rs"]
mod mind_control_pip_tests;

#[cfg(all(test, tests_app_presentation))]
mod tests {

    #[test]
    fn stock_ammo_pip_frame_tracks_the_ra2_strip() {
        assert_eq!(
            super::ammo_pip_frame_for(true),
            12,
            "RA2 conquer.mix green magazine"
        );
        assert_eq!(
            super::ammo_pip_frame_for(false),
            13,
            "YR conqmd.mix green magazine"
        );
    }

    #[test]
    fn convenience_reload_rows_reach_allied_units_and_buildings() {
        use crate::rules::ruleset::RuleSet;
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[VehicleTypes]\n0=AMMO\n[AMMO]\nStrength=100\nAmmo=2\nReload=150\n\
             [BuildingTypes]\n0=AMMOBLDG\n[AMMOBLDG]\nStrength=100\nAmmo=2\nReload=150\n",
        ))
        .unwrap();
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
        let mut spend_one = |name: &str, cell: u16| {
            let id = sim
                .spawn_object(name, "Americans", cell, cell, 0, &rules)
                .unwrap();
            crate::sim::arena_fixture::install_status_ammo_state(
                sim.entities_mut_for_test().get_mut_for_test(id).unwrap(),
                rules.object(name).unwrap(),
                "reloading",
                Some(1),
            );
            id
        };
        let unit = spend_one("AMMO", 8);
        let building = spend_one("AMMOBLDG", 14);
        let player = sim.interner().get("Americans");
        sim.session_mut_for_test()
            .set_current_house_for_test(player);
        let frame = crate::app::presentation::frame::PresentationFrame::of_test_with_status_rows(
            &sim, &rules, true,
        );
        let rows = |id| {
            frame
                .object(id)
                .unwrap()
                .hud
                .info_lines()
                .collect::<Vec<_>>()
        };
        let reload = crate::i18n::fill(
            &crate::i18n::find("JIM:InfoReload").unwrap(),
            &[("time", &super::super::super_timers::time_text(150 / 15))],
        );
        assert_eq!(rows(unit), [reload]);
        assert_eq!(rows(building), rows(unit));
    }

    #[test]
    fn an_empty_gunner_keeps_its_gap_without_allocating_a_hud_box() {
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[VehicleTypes]\n0=BUS\n[BUS]\nStrength=100\nPassengers=3\nPipScale=Passengers\nGunner=yes\n",
        )).unwrap();
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
        let id = sim
            .spawn_object("BUS", "Americans", 8, 8, 0, &rules)
            .unwrap();
        let record = ObjectRecord::of_test_sim(&sim, &rules, id);
        let draws: Vec<_> = record
            .hud
            .scale_pips()
            .map(|p| (p.slot, p.frame, p.lift))
            .collect();
        assert_eq!(draws, [(0, 0, 0), (3, 0, 0), (4, 0, 0)]);
        assert!(
            record.hud.more().is_none(),
            "uniform pips fit in the captured record"
        );
    }

    #[test]
    fn huge_pip_counts_stop_at_the_row_bound() {
        use crate::rules::ruleset::RuleSet;
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[VehicleTypes]\n0=AMMO\n1=BUS\n\
             [AMMO]\nStrength=100\nAmmo=100000\nPipScale=Ammo\n\
             [BUS]\nStrength=100\nPassengers=100000\nPipScale=Passengers\n",
        ))
        .unwrap();
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
        for (name, cell) in [("AMMO", 8), ("BUS", 14)] {
            let id = sim
                .spawn_object(name, "Americans", cell, cell, 0, &rules)
                .unwrap();
            let record = ObjectRecord::of_test_sim(&sim, &rules, id);
            assert_eq!(
                record.hud.scale_pips().count(),
                super::PIP_ROW_LIMIT,
                "{name}"
            );
        }
    }

    #[cfg(not(feature = "phobos"))]
    #[test]
    fn ares_enemy_insignia_checks_the_owners_allies_and_the_observer_house() {
        use super::ares_insignia_visible as visible;
        let mut sim = crate::sim::world::Simulation::new();
        let blue = sim.intern("Blue");
        let red = sim.intern("Red");
        sim.house_alliances_mut_for_test()
            .entry("BLUE".into())
            .or_default()
            .insert("RED".into());

        assert!(visible(&sim, blue, Some(red), false));
        assert!(!visible(&sim, red, Some(blue), false));
        assert!(visible(&sim, red, Some(blue), true));
        assert!(!visible(&sim, red, None, false));

        sim.session_mut_for_test()
            .install_observer_houses_for_test(vec![blue]);
        assert!(visible(&sim, red, Some(blue), false));
    }

    #[cfg(feature = "phobos")]
    #[test]
    fn phobos_enemy_insignia_checks_the_owners_allies_and_the_observer_house() {
        use crate::rules::ruleset::RuleSet;
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[General]\nEnemyInsignia=no\n[BuildingTypes]\n0=POWR\n[POWR]\nStrength=750\n",
        ))
        .unwrap();
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
        let id = sim
            .spawn_object("POWR", "Russians", 8, 8, 0, &rules)
            .unwrap();
        let player = sim.interner().get("Americans");
        let shown = |sim: &crate::sim::world::Simulation, player| {
            let record =
                crate::app::presentation::frame::ObjectRecord::of_test_sim(sim, &rules, id);
            super::phobos_insignia_type(sim, &record, &rules, player, false).is_some()
        };
        assert!(!shown(&sim, player));
        sim.house_alliances_mut_for_test()
            .entry("AMERICANS".into())
            .or_default()
            .insert("RUSSIANS".into());
        assert!(!shown(&sim, player));
        sim.house_alliances_mut_for_test()
            .entry("RUSSIANS".into())
            .or_default()
            .insert("AMERICANS".into());
        assert!(shown(&sim, player));

        let observer = sim.intern("Observer");
        sim.session_mut_for_test()
            .install_observer_houses_for_test(vec![observer]);
        assert!(shown(&sim, Some(observer)));
    }

    #[test]
    fn ares_enemy_wrench_gates_the_enemys_repair_wrench() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        use crate::rules::ruleset::RuleSet;
        let shown = |general: &str| {
            let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&format!(
                "[General]\n{general}[BuildingTypes]\n0=POWR\n[POWR]\nStrength=750\n"
            )))
            .unwrap();
            let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
            let id = sim
                .spawn_object("POWR", "Americans", 8, 8, 0, &rules)
                .unwrap();
            crate::sim::arena_fixture::install_status_repair(
                sim.entity_mut_for_test(id).unwrap(),
                true,
            );
            let record =
                crate::app::presentation::frame::ObjectRecord::of_test_sim(&sim, &rules, id);
            ["Americans", "Russians"].map(|viewer| {
                super::repair_wrench_admitted(&sim, &record, Some(&rules), Some(viewer))
            })
        };
        assert_eq!(shown(""), [true, true]);
        assert_eq!(shown("EnemyWrench=no\n"), [true, false]);
    }

    #[test]
    fn ares_power_off_marker_follows_the_players_toggle() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        use crate::rules::ruleset::RuleSet;
        use crate::sim::command::Command;
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[BuildingTypes]\n0=PLANT\n[PLANT]\nStrength=750\nPower=-50\n",
        ))
        .unwrap();
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
        let player = sim.interner().get("Americans").unwrap();
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(player));
        let own = sim
            .spawn_object("PLANT", "Americans", 8, 8, 0, &rules)
            .unwrap();
        let theirs = sim
            .spawn_object("PLANT", "Russians", 14, 14, 0, &rules)
            .unwrap();
        let mut toggle = |owner: &str, entity_id, on| {
            assert!(sim.apply_command(
                owner,
                &Command::SetBuildingOnLine { entity_id, on },
                Some(&rules)
            ));
        };
        toggle("Americans", own, false);
        toggle("Russians", theirs, false);
        let shown = |sim: &crate::sim::world::Simulation| {
            [own, theirs].map(|id| {
                super::power_off_marker_admitted(
                    sim,
                    &crate::app::presentation::frame::ObjectRecord::of_test_sim(sim, &rules, id),
                )
            })
        };
        assert_eq!(shown(&sim), [true, false]);
        assert!(sim.apply_command(
            "Americans",
            &Command::SetBuildingOnLine {
                entity_id: own,
                on: true
            },
            Some(&rules)
        ));
        assert_eq!(shown(&sim), [false, false]);
    }

    #[cfg(feature = "phobos")]
    #[test]
    fn shield_pip_frames_follow_local_then_global_then_fallback() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::ruleset::RuleSet;

        let local = RuleSet::from_ini(&IniFile::from_str(
            "[ShieldTypes]\n0=S\n[S]\nStrength=100\nPips=20,21,22\nPips.Building=30,31,32\n",
        ))
        .unwrap();
        let ty = local.shield_type("S").unwrap();
        let globals = local.shield_globals();
        assert_eq!(shield_pip_frame(false, 90, ty, globals), 20);
        assert_eq!(shield_pip_frame(false, 40, ty, globals), 21);
        assert_eq!(shield_pip_frame(false, 10, ty, globals), 22);
        assert_eq!(shield_pip_frame(true, 90, ty, globals), 30);
        assert_eq!(shield_pip_frame(true, 10, ty, globals), 32);

        let global = RuleSet::from_ini(&IniFile::from_str(
            "[ShieldTypes]\n0=S\n[S]\nStrength=100\n\
             [AudioVisual]\nPips.Shield=10,11,12\nPips.Shield.Building=40,41,42\n",
        ))
        .unwrap();
        let ty = global.shield_type("S").unwrap();
        let globals = global.shield_globals();
        assert_eq!(shield_pip_frame(false, 90, ty, globals), 10);
        assert_eq!(shield_pip_frame(false, 10, ty, globals), 12);
        assert_eq!(shield_pip_frame(true, 10, ty, globals), 42);

        let bare = RuleSet::from_ini(&IniFile::from_str(
            "[ShieldTypes]\n0=S\n[S]\nStrength=100\n",
        ))
        .unwrap();
        let ty = bare.shield_type("S").unwrap();
        assert_eq!(shield_pip_frame(false, 90, ty, bare.shield_globals()), 16);
        assert_eq!(shield_pip_frame(true, 90, ty, bare.shield_globals()), 5);
    }

    use super::*;
    use crate::app::presentation::frame::PresentationFrame;

    fn frame_of(sim: &crate::sim::world::Simulation) -> PresentationFrame {
        PresentationFrame::of_test(sim, crate::rules::ruleset::RuleSet::empty_for_test())
    }

    #[test]
    fn status_tail_asks_owner_alliance_and_shares_selected_hover_body_admission() {
        use crate::sim::{combat::Health, game_entity::GameEntity, world::Simulation};
        let mut sim = Simulation::new();
        let owner = sim.intern("Owner");
        let viewer = sim.intern("Viewer");
        let type_ref = sim.intern("MIND");
        let mut actor = GameEntity::new_at_frame_zero_for_test(
            1,
            12,
            12,
            0,
            0,
            owner,
            Health::new(500),
            type_ref,
            EntityCategory::Unit,
            0,
            5,
            false,
        );
        actor.lifecycle.set_in_limbo_for_test(false);
        actor.seldom.selection.set_selected_for_test(true);
        sim.entities_mut_for_test().insert(actor);
        sim.resubmit_entity_display_for_test(1);
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(viewer));
        let admitted = |sim: &Simulation, hover| {
            entity_status_pips_drawable(
                sim,
                frame_of(sim).object(1).unwrap(),
                hover,
                Some(viewer),
                None,
            )
        };
        assert!(
            health_bar_drawable(
                &sim,
                frame_of(&sim).object(1).unwrap(),
                None,
                Some("Viewer"),
                false,
            ),
            "enemy health strip has independent admission"
        );
        assert!(!admitted(&sim, None));
        sim.house_alliances_mut_for_test()
            .entry("VIEWER".into())
            .or_default()
            .insert("OWNER".into());
        assert!(
            !admitted(&sim, None),
            "viewer's one-way alliance does not admit owner status"
        );
        sim.house_alliances_mut_for_test().clear();
        sim.house_alliances_mut_for_test()
            .entry("OWNER".into())
            .or_default()
            .insert("VIEWER".into());
        assert!(
            admitted(&sim, None),
            "owner's one-way alliance admits shared pip tail"
        );
        sim.entity_mut_for_test(1)
            .unwrap()
            .seldom
            .selection
            .set_selected_for_test(false);
        assert!(!admitted(&sim, None));
        assert!(
            admitted(&sim, Some(1)),
            "ordinary hover also admits count/self-heal/group tail"
        );
        sim.entity_mut_for_test(1)
            .unwrap()
            .lifecycle
            .set_in_limbo_for_test(true);
        assert!(
            !admitted(&sim, Some(1)),
            "retained Display cannot resurrect limbo feedback"
        );
    }

    #[test]
    fn a_hovered_enemy_mirage_worn_as_terrain_hides_its_health_bar() {
        use crate::sim::{combat::Health, game_entity::GameEntity, world::Simulation};
        let drawable = |category, allied: bool, selected: bool| {
            let mut sim = Simulation::new();
            let player = sim.intern("Player");
            sim.session_mut_for_test()
                .set_current_house_for_test(Some(player));
            let owner = sim.intern("Enemy");
            if allied {
                for (from, to) in [("PLAYER", "ENEMY"), ("ENEMY", "PLAYER")] {
                    sim.house_alliances_mut_for_test()
                        .entry(from.into())
                        .or_default()
                        .insert(to.into());
                }
            }
            *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(32, 32);
            let mut entity = GameEntity::new_at_frame_zero_for_test(
                1,
                20,
                20,
                4,
                0,
                owner,
                Health::new(100),
                sim.intern("MGTK"),
                category,
                0,
                5,
                false,
            );
            entity.lifecycle.set_in_limbo_for_test(false);
            entity.seldom.selection.set_selected_for_test(selected);
            let mut disguise = crate::sim::cloak_disguise::DisguiseRuntime::new(0);
            disguise.acquire(0, None, None);
            entity.seldom.disguise = Some(disguise);
            sim.entities_mut_for_test().insert(entity);
            sim.resubmit_entity_display_for_test(1);
            health_bar_drawable(
                &sim,
                frame_of(&sim).object(1).unwrap(),
                Some(1),
                Some("Player"),
                false,
            )
        };
        assert!(!drawable(EntityCategory::Unit, false, false));
        assert!(drawable(EntityCategory::Unit, false, true));
        assert!(drawable(EntityCategory::Unit, true, false));
        assert!(drawable(EntityCategory::Infantry, false, false));
    }

    #[test]
    fn ares_a_sensed_subterranean_object_draws_its_strip() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        use crate::sim::{combat::Health, game_entity::GameEntity, world::Simulation};
        let draws = |depth: i32, sensed: bool| {
            let mut sim = Simulation::new();
            let player = sim.intern("Player");
            let owner = sim.intern("Enemy");
            *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(32, 32);
            if sensed {
                sim.fog_mut_for_test().increment_sensor_at(player, 20, 20);
            }
            let mut entity = GameEntity::new_at_frame_zero_for_test(
                1,
                20,
                20,
                0,
                0,
                owner,
                Health::new(100),
                sim.intern("DRILL"),
                EntityCategory::Unit,
                0,
                5,
                false,
            );
            entity.position.set_exact_z_leptons_for_test(Some(depth));
            sim.entities_mut_for_test().insert(entity);
            sim.session_mut_for_test()
                .set_current_house_for_test(Some(player));
            let frame = frame_of(&sim);
            let entity = frame.object(1).unwrap();

            health_strip_visibility(&sim, entity, None, Some(player), false, true).1
        };
        assert!(draws(-20, true));
        assert!(!draws(-19, true), "IsSurfaced holds above -20");
        assert!(!draws(-40, false));
    }

    fn widened_strip(owner_name: &str, viewer_name: &str, revealed: bool, passive: bool) -> bool {
        use crate::sim::{
            combat::Health, game_entity::GameEntity, house_state::HouseState, world::Simulation,
        };
        use crate::ui::main_menu_dialogs::options::HealthBarMode::Always;
        let mut sim = Simulation::new();
        let viewer = sim.intern(viewer_name);
        let owner = sim.intern(owner_name);
        sim.houses_mut_for_test()
            .get_or_register_for_test(owner, || {
                let mut house = HouseState::new(owner, 0, None, false, 0, 10);
                house.set_multiplay_passive_for_test(passive);
                house
            });
        *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(32, 32);
        if revealed {
            sim.fog_mut_for_test()
                .reveal_cells_for_owner(viewer, [(20, 20)]);
            assert!(sim.fog().is_cell_revealed(viewer, 20, 20));
            assert!(!sim.fog().is_cell_visible(viewer, 20, 20));
        }
        let mut entity = GameEntity::new_at_frame_zero_for_test(
            1,
            20,
            20,
            4,
            0,
            owner,
            Health::new(100),
            sim.intern("MGTK"),
            EntityCategory::Unit,
            0,
            5,
            false,
        );
        entity.lifecycle.set_in_limbo_for_test(false);
        sim.entities_mut_for_test().insert(entity);
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(viewer));
        let frame = frame_of(&sim);
        let entity = frame.object(1).unwrap();
        let widened = health_strip_widened(&sim, entity, Always, true, Some(viewer), false);
        health_strip_visibility(&sim, entity, None, Some(viewer), widened, false).1
    }

    #[test]
    fn widened_strips_stay_off_shrouded_cells_for_every_house() {

        assert!(!widened_strip("Player", "Player", false, false));
        assert!(!widened_strip("Enemy", "Player", false, false));

        assert!(widened_strip("Enemy", "Player", true, false));
        assert!(widened_strip("Player", "Player", true, false));
    }

    #[test]
    fn passive_houses_have_no_automatic_widened_strips() {
        assert!(!widened_strip("Neutral", "Player", true, true));
        assert!(!widened_strip("Special", "Player", true, true));
        assert!(widened_strip("Enemy", "Player", true, false));
    }

    #[test]
    fn the_health_bar_modes_keep_the_native_hover_and_disguise_arms() {
        use crate::sim::{combat::Health, game_entity::GameEntity, world::Simulation};
        use crate::ui::main_menu_dialogs::options::HealthBarMode::{Always, AlwaysExceptFull};
        let draws = |mode, disguised: bool, explored: bool, hovered: bool| {
            let mut sim = Simulation::new();
            let player = sim.intern("Player");
            let owner = sim.intern("Enemy");
            *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(32, 32);
            if explored {
                sim.fog_mut_for_test()
                    .reveal_cells_for_owner(player, [(20, 20)]);
            }
            let mut entity = GameEntity::new_at_frame_zero_for_test(
                1,
                20,
                20,
                4,
                0,
                owner,
                Health::new(100),
                sim.intern("MGTK"),
                EntityCategory::Unit,
                0,
                5,
                false,
            );
            entity.lifecycle.set_in_limbo_for_test(false);
            if disguised {
                let mut disguise = crate::sim::cloak_disguise::DisguiseRuntime::new(0);
                disguise.acquire(0, None, None);
                entity.seldom.disguise = Some(disguise);
            }
            sim.entities_mut_for_test().insert(entity);
            sim.session_mut_for_test()
                .set_current_house_for_test(Some(player));
            let frame = frame_of(&sim);
            let entity = frame.object(1).unwrap();
            let full = entity.health.is_full(100);
            let widened = health_strip_widened(&sim, entity, mode, full, Some(player), false);
            health_strip_visibility(
                &sim,
                entity,
                hovered.then_some(1),
                Some(player),
                widened,
                false,
            )
            .1
        };

        assert!(draws(Always, false, true, false));
        assert!(!draws(Always, true, true, false), "the Mirage stays a tree");
        assert!(
            !draws(Always, false, false, false),
            "shroud keeps the strip out"
        );
        assert!(
            draws(AlwaysExceptFull, false, true, true),
            "hover still draws"
        );
        assert!(!draws(AlwaysExceptFull, false, true, false));
    }

    #[test]
    #[ignore = "requires retail SOV01 assets"]
    fn sov01_trigger_revealed_time_machine_hover_admits_health_bar() {
        let (retail, _) = crate::rules::retail_ini_fixture::retail_assets().unwrap();
        let mut scene = crate::headless_scenario::load(&retail, "SOV01UMD.MAP", 339173046)
            .expect("retail SOV01 scenario");
        let sim = &mut scene.runtime.simulation;
        let rules = &scene.runtime.resources.rules;
        let id = sim
            .entities()
            .values()
            .find(|entity| {
                sim.resolve(entity.type_ref()) == "CATIME01"
                    && (entity.position.rx(), entity.position.ry()) == (142, 96)
            })
            .expect("authored Neutral time machine")
            .stable_id();
        assert_eq!(rules.object("CATIME01").unwrap().strength, 2500);
        let viewer = sim.session().current_house().unwrap();
        let viewer_name = sim.resolve(viewer).to_owned();
        for waypoint in [63, 66, 71, 99, 100, 114, 437, 647] {
            assert!(sim.trigger_reveal_at_waypoint(
                waypoint,
                crate::sim::world::UninitContext::new(rules)
            ));
        }
        let target = sim.entities().get(id).unwrap();
        let (sx, sy) = crate::render::locomotor_visual::ground_screen_position(&target.position);

        let hover = crate::app::input::entity_pick::hover_target_at_point(
            &*sim,
            sx,
            sy,
            &viewer_name,
            false,
        )
        .expect("revealed time-machine hover");
        assert_eq!(hover.stable_id, id);
        assert!(!target.seldom.selection.is_selected());
        println!(
            "CATIME01 raw_anchor_mapped={} hover={hover:?}",
            sim.fog()
                .is_cell_revealed(viewer, target.position.rx(), target.position.ry())
        );
        let frame = PresentationFrame::of_test(sim, rules);
        let record = frame.object(id).unwrap();
        assert!(health_bar_drawable(
            sim,
            record,
            Some(hover.stable_id),
            Some(&viewer_name),
            rules.ares(),
        ));
        assert!(!health_bar_drawable(
            sim,
            record,
            None,
            Some(&viewer_name),
            rules.ares(),
        ));
    }

    #[test]
    fn unselected_unhovered_unit_draws_nothing_regardless_of_damage() {
        assert_eq!(status_visibility(false, false), (false, false));
        assert_eq!(status_visibility(true, false), (true, true));
        assert_eq!(status_visibility(true, true), (true, true));
        assert_eq!(status_visibility(false, true), (false, true));
    }

    #[test]
    fn the_self_heal_pip_arm_table_matches_the_original() {
        use EntityCategory::{Aircraft, Infantry, Structure, Unit};
        assert_eq!(
            self_heal_pip(Infantry, true, 1, 1),
            Some(SelfHealPip::Organic)
        );

        assert_eq!(self_heal_pip(Unit, true, 1, 1), Some(SelfHealPip::Organic));
        assert_eq!(self_heal_pip(Unit, false, 1, 1), Some(SelfHealPip::Units));

        assert_eq!(self_heal_pip(Aircraft, false, 1, 1), None);
        assert_eq!(self_heal_pip(Structure, false, 1, 1), None);

        assert_eq!(self_heal_pip(Infantry, true, 0, 1), None);
        assert_eq!(self_heal_pip(Infantry, true, -1, 1), None);
        assert_eq!(self_heal_pip(Unit, true, 0, 1), None);
        assert_eq!(self_heal_pip(Unit, false, 1, 0), None);
        assert_eq!(self_heal_pip(Unit, false, 1, -1), None);

        assert_eq!(self_heal_pip(Unit, false, 1, 0), None);
        assert_eq!(self_heal_pip(Unit, false, 0, 1), Some(SelfHealPip::Units));
    }

    #[test]
    fn ra2_shows_garrison_occupant_pips_like_yr() {

        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let before = crate::util::ra2_launch::enabled();
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[InfantryTypes]\n0=E1\n[BuildingTypes]\n0=HOUSE\n\
             [E1]\nStrength=100\n\
             [HOUSE]\nStrength=800\nCanBeOccupied=yes\nMaxNumberOccupants=2\n",
        ))
        .unwrap();
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
        let building = sim
            .spawn_object("HOUSE", "Americans", 12, 12, 0, &rules)
            .unwrap();
        let e1 = sim
            .spawn_object("E1", "Americans", 13, 13, 0, &rules)
            .unwrap();
        let e2 = sim
            .spawn_object("E1", "Americans", 14, 14, 0, &rules)
            .unwrap();
        {
            let b = sim
                .entities_mut_for_test()
                .get_mut_for_test(building)
                .unwrap();
            b.passenger_role_mut_for_test()
                .set_occupants_for_test(vec![e1, e2], 0);
        }
        crate::util::ra2_launch::set(false);
        let yr = ObjectRecord::of_test_sim(&sim, &rules, building)
            .hud
            .scale_pips()
            .count();
        assert!(yr >= 2, "YR draws one pip per occupant slot");

        crate::util::ra2_launch::set(true);
        let ra2 = ObjectRecord::of_test_sim(&sim, &rules, building)
            .hud
            .scale_pips()
            .count();
        assert_eq!(ra2, yr, "RA2 must draw the same occupant pip rows as YR");

        crate::util::ra2_launch::set(before);
    }
}

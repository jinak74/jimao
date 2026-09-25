use crate::app::PlatformState;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::presentation::unit_motion::UnitMotion;
use crate::app::types::HoverTargetKind;
use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::InternedId;
use crate::sim::occupancy::CellObjectMember;
use crate::sim::vision::FogState;
use crate::sim::world::ControlProjection;

pub(crate) trait PickSource: Copy {
    fn entities(&self) -> &EntityStore;
    fn terrain(&self) -> Option<&crate::map::resolved_terrain::ResolvedTerrainGrid> {
        None
    }

    fn painted_anchor(&self, _id: u64) -> Option<[f32; 2]> {
        None
    }

    fn type_invisible(&self, _entity: &crate::sim::game_entity::GameEntity) -> bool {
        false
    }

    fn invisible_in_game_building(&self, _entity: &crate::sim::game_entity::GameEntity) -> bool {
        false
    }
    fn screen_position(&self, entity: &crate::sim::game_entity::GameEntity) -> (f32, f32) {
        crate::render::locomotor_visual::screen_position(entity)
    }

    fn first_ground_cell_object(&self, _cell: (u16, u16)) -> Option<CellObjectMember> {
        None
    }

    fn fog_of_war_cell_building(&self, _cell: (u16, u16)) -> Option<u64> {
        None
    }

    fn conceals(&self, _entity: &crate::sim::game_entity::GameEntity) -> bool {
        false
    }

    fn selection_control(&self) -> Option<ControlProjection<'_>> {
        None
    }
}
impl PickSource for &EntityStore {
    fn entities(&self) -> &EntityStore {
        self
    }
}

pub(crate) trait PickWorld: PickSource {
    fn simulation(&self) -> &crate::sim::world::Simulation;

    fn rules(&self) -> Option<&RuleSet> {
        None
    }
}
impl PickSource for &crate::sim::world::Simulation {
    fn terrain(&self) -> Option<&crate::map::resolved_terrain::ResolvedTerrainGrid> {
        self.resolved_terrain()
    }
    fn entities(&self) -> &EntityStore {
        crate::sim::world::Simulation::entities(self)
    }
    fn first_ground_cell_object(&self, cell: (u16, u16)) -> Option<CellObjectMember> {
        crate::sim::world::Simulation::first_ground_cell_object(self, cell)
    }
    fn fog_of_war_cell_building(&self, cell: (u16, u16)) -> Option<u64> {
        if !self.session().game_options().fog_of_war {
            return None;
        }
        self.occupancy().first_building_on_layer(
            cell.0,
            cell.1,
            crate::sim::movement::locomotor::MovementLayer::Ground,
        )
    }
    fn selection_control(&self) -> Option<ControlProjection<'_>> {
        Some(self.control_projection())
    }
}
impl PickWorld for &crate::sim::world::Simulation {
    fn simulation(&self) -> &crate::sim::world::Simulation {
        self
    }
}

#[derive(Clone, Copy)]
pub(crate) struct PresentedWorld<'a> {
    pub sim: &'a crate::sim::world::Simulation,
    pub rules: Option<&'a RuleSet>,
    pub unit_motion: Option<&'a UnitMotion>,

    pub translucent_viewer: Option<InternedId>,
}
impl PickSource for PresentedWorld<'_> {
    fn terrain(&self) -> Option<&crate::map::resolved_terrain::ResolvedTerrainGrid> {
        self.sim.resolved_terrain()
    }
    fn painted_anchor(&self, id: u64) -> Option<[f32; 2]> {
        self.unit_motion?.painted_anchor(id)
    }
    fn type_invisible(&self, entity: &crate::sim::game_entity::GameEntity) -> bool {
        self.rules
            .and_then(|rules| self.sim.object_type(entity.type_ref(), rules))
            .is_some_and(|object| object.invisible)
    }
    fn invisible_in_game_building(&self, entity: &crate::sim::game_entity::GameEntity) -> bool {
        entity.category() == EntityCategory::Structure
            && self
                .rules
                .and_then(|rules| self.sim.object_type(entity.type_ref(), rules))
                .is_some_and(|object| object.invisible_in_game)
    }
    fn entities(&self) -> &EntityStore {
        self.sim.entities()
    }
    fn screen_position(&self, entity: &crate::sim::game_entity::GameEntity) -> (f32, f32) {
        if let Some([x, y]) = self.painted_anchor(entity.stable_id()) {
            return (x, y);
        }
        let (x, y) = crate::render::locomotor_visual::screen_position(entity);
        (x, y - f32::from(entity.ion_blast_lift_pixels()))
    }
    fn first_ground_cell_object(&self, cell: (u16, u16)) -> Option<CellObjectMember> {
        self.sim.first_ground_cell_object(cell)
    }
    fn fog_of_war_cell_building(&self, cell: (u16, u16)) -> Option<u64> {
        PickSource::fog_of_war_cell_building(&self.sim, cell)
    }
    fn conceals(&self, entity: &crate::sim::game_entity::GameEntity) -> bool {
        self.translucent_viewer.is_some_and(|viewer| {
            crate::app::presentation::instances::translucent_fog_conceals(
                self.sim,
                viewer,
                &entity.position,
                entity.owner(),
            )
        })
    }
    fn selection_control(&self) -> Option<ControlProjection<'_>> {
        Some(self.sim.control_projection())
    }
}
impl PickWorld for PresentedWorld<'_> {
    fn simulation(&self) -> &crate::sim::world::Simulation {
        self.sim
    }
    fn rules(&self) -> Option<&RuleSet> {
        self.rules
    }
}
pub(crate) fn presented<'a>(
    platform: &'a PlatformState,
    frontend: &'a FrontendState,
    match_state: &'a MatchState,
    sim: &'a crate::sim::world::Simulation,
) -> PresentedWorld<'a> {
    PresentedWorld {
        sim,
        rules: crate::app::state::active_rules(frontend, match_state),
        unit_motion: Some(&match_state.match_presentation.unit_motion),
        translucent_viewer: crate::app::presentation::instances::translucent_fog_viewer(
            platform,
            match_state,
            sim,
        ),
    }
}

const PICK_DISTANCE_THRESHOLD: f32 = 200.0;

type HouseStates = crate::sim::houses::Houses;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct SelectionMutation {
    pub(crate) clear: bool,
    pub(crate) deselect: Vec<u64>,
    pub(crate) select: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TypeSelectTapResult {
    pub(crate) mutation: SelectionMutation,
    pub(crate) outcome: crate::app::types::TypeSelectOutcome,
    pub(crate) across_map: bool,
}

pub(crate) fn map_entity_creation_order(entities: &EntityStore) -> Vec<u64> {
    entities.values().map(|entity| entity.stable_id()).collect()
}

const PICK_Y_WEIGHT: f32 = 0.5;

fn pick_distance_sq(dx: f32, dy: f32) -> f32 {
    dx * dx + PICK_Y_WEIGHT * dy * dy
}

pub(crate) fn hover_object_at_point(
    source: impl PickWorld,
    world_x: f32,
    world_y: f32,
    local_owner: &str,
    ignore_visibility: bool,
) -> Option<HoverObject> {
    hover_object_in_frame(
        source,
        None,
        world_x,
        world_y,
        local_owner,
        ignore_visibility,
    )
}

fn hover_object_in_frame(
    source: impl PickWorld,
    frame: Option<&crate::app::presentation::frame::PresentationFrame>,
    world_x: f32,
    world_y: f32,
    local_owner: &str,
    ignore_visibility: bool,
) -> Option<HoverObject> {
    use crate::app::presentation::display_members::ObjectKind;
    let sim = source.simulation();
    let fog = (!ignore_visibility).then_some(sim.fog());
    let pick = |order: &mut dyn Iterator<Item = &u64>| {
        pick_object_at_point(
            source,
            order,
            fog,
            sim.interner().get(local_owner),
            world_x,
            world_y,
            sim.resolved_terrain(),
        )
    };
    let picked = match frame {
        Some(frame) => {
            let picked = pick(
                &mut frame
                    .display_members(sim)
                    .objects()
                    .iter()
                    .filter(|member| match member.kind {
                        ObjectKind::Record { span, .. } => {

                            may_pick(span, world_x, world_y)
                                || source.painted_anchor(member.id).is_some_and(|[x, y]| {
                                    pick_distance_sq(x - world_x, y - world_y)
                                        < PICK_DISTANCE_THRESHOLD
                                })
                        }
                        ObjectKind::Bullet | ObjectKind::Debris => false,
                    })
                    .map(|member| &member.id),
            );

            if cfg!(debug_assertions) {
                let unfiltered = pick(
                    &mut crate::app::presentation::instances::display_draw_ids(sim, source.rules())
                        .iter(),
                );
                assert_eq!(
                    picked, unfiltered,
                    "the pick's pre-filter passed by the object at {world_x}, {world_y}"
                );
            }
            picked
        }
        None => pick(
            &mut crate::app::presentation::instances::display_draw_ids(sim, source.rules()).iter(),
        ),
    };
    let stable_id = match picked? {
        CellObjectMember::Entity(id) => id,
        CellObjectMember::Terrain(id) => return Some(HoverObject::Terrain(id)),
    };
    hover_object_by_id(sim, stable_id, local_owner)
}

fn may_pick(span: crate::app::presentation::display_members::ScreenSpan, x: f32, y: f32) -> bool {
    (span.x - x).abs() < 15.0 && y > span.top - 21.0 && y < span.bottom + 21.0
}

pub(crate) fn cursor_hover_object(
    platform: &PlatformState,
    frontend: &FrontendState,
    match_state: &MatchState,
) -> Option<HoverObject> {
    let host = &match_state.sim_runtime;
    let sim = &host.runtime()?.simulation;
    let frame = (!host.is_lent()).then(|| host.frame()).flatten();
    let owner = crate::app::input::commands::preferred_local_owner_name(match_state)?;
    let (world_x, world_y) = crate::app::match_runtime::sim_tick::screen_point_to_world(
        &match_state.input,
        match_state.input.cursor_x,
        match_state.input.cursor_y,
    );
    tactical_hover_object_at_point(
        presented(platform, frontend, match_state, sim),
        frame,
        world_x,
        world_y,
        &owner,
        match_state.sandbox_full_visibility,
        crate::app::input::campaign_input::is_locked(match_state),
    )
}

fn tactical_hover_object_at_point(
    source: impl PickWorld,
    frame: Option<&crate::app::presentation::frame::PresentationFrame>,
    world_x: f32,
    world_y: f32,
    local_owner: &str,
    ignore_visibility: bool,
    input_locked: bool,
) -> Option<HoverObject> {
    if input_locked {
        return None;
    }
    hover_object_in_frame(
        source,
        frame,
        world_x,
        world_y,
        local_owner,
        ignore_visibility,
    )
}

pub(crate) fn hover_object_by_id(
    sim: &crate::sim::world::Simulation,
    stable_id: u64,
    local_owner: &str,
) -> Option<HoverObject> {
    let entity = sim.entities().get(stable_id)?;
    let is_structure = entity.category() == EntityCategory::Structure;

    let is_friendly = crate::map::houses::is_allied_with(
        sim.house_alliances().as_map(),
        local_owner,
        sim.interner().resolve(entity.owner()),
    );
    let kind = match (is_friendly, is_structure) {
        (true, true) => HoverTargetKind::FriendlyStructure,
        (true, false) => HoverTargetKind::FriendlyUnit,
        (false, true) => HoverTargetKind::EnemyStructure,
        (false, false) => HoverTargetKind::EnemyUnit,
    };
    Some(HoverObject::Techno(HoverTargetKindWithId {
        kind,
        stable_id,
    }))
}

pub(crate) fn hover_target_at_point(
    source: impl PickWorld,
    world_x: f32,
    world_y: f32,
    local_owner: &str,
    ignore_visibility: bool,
) -> Option<HoverTargetKindWithId> {
    hover_object_at_point(source, world_x, world_y, local_owner, ignore_visibility)?.techno()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HoverObject {
    Techno(HoverTargetKindWithId),

    Terrain(u64),
}

impl HoverObject {
    pub(crate) fn techno(self) -> Option<HoverTargetKindWithId> {
        match self {
            Self::Techno(target) => Some(target),
            Self::Terrain(_) => None,
        }
    }

    pub(crate) fn id(self) -> u64 {
        match self {
            Self::Techno(target) => target.stable_id,
            Self::Terrain(id) => id,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HoverTargetKindWithId {
    pub(crate) kind: HoverTargetKind,
    pub(crate) stable_id: u64,
}

#[cfg(test)]
pub(crate) fn compute_click_selection_snapshot(
    entities: &EntityStore,
    encounter_order: &[u64],
    current_selection: &[u64],
    fog: Option<&FogState>,
    local_owner: Option<&str>,
    world_x: f32,
    world_y: f32,
    additive: bool,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
) -> Option<SelectionMutation> {
    compute_click_selection_snapshot_with_playfield(
        entities,
        encounter_order,
        current_selection,
        fog,
        local_owner,
        world_x,
        world_y,
        additive,
        rules,
        interner,
        false,
        None,
    )
}

pub(crate) fn compute_click_selection_snapshot_with_playfield(
    source: impl PickSource,
    encounter_order: &[u64],
    current_selection: &[u64],
    fog: Option<&FogState>,
    local_owner: Option<&str>,
    world_x: f32,
    world_y: f32,
    additive: bool,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
    require_playfield_membership: bool,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> Option<SelectionMutation> {
    let entities = source.entities();
    let Some(picked_sid) = pick_entity_at_point(
        source,
        encounter_order,
        fog,
        local_owner,
        world_x,
        world_y,
        interner,
        terrain,
    ) else {

        return if additive || current_selection.is_empty() {
            None
        } else {
            Some(SelectionMutation {
                clear: true,
                ..Default::default()
            })
        };
    };

    let picked = entities.get(picked_sid)?;
    let type_str = interner.map_or("", |i| i.resolve(picked.type_ref()));

    let player = local_owner.and_then(|owner| interner.and_then(|i| i.get(owner)));
    let admitted = (!current_selection.is_empty()
        || !no_selection_refuses_select(picked, fog, player))
        && static_selection_gate(picked, type_str, rules, require_playfield_membership);

    let selection_is_local =
        first_selected_is_players(source, current_selection, local_owner, interner);

    if !additive || current_selection.is_empty() || !selection_is_local {
        return Some(SelectionMutation {
            clear: true,
            select: admitted.then_some(picked_sid).into_iter().collect(),
            ..Default::default()
        });
    }
    if current_selection.contains(&picked_sid) {
        Some(SelectionMutation {
            deselect: vec![picked_sid],
            ..Default::default()
        })
    } else {
        admitted.then(|| SelectionMutation {
            select: vec![picked_sid],
            ..Default::default()
        })
    }
}

fn first_selected_is_players(
    source: impl PickSource,
    current_selection: &[u64],
    local_owner: Option<&str>,
    interner: Option<&crate::sim::intern::StringInterner>,
) -> bool {
    current_selection
        .first()
        .and_then(|id| source.entities().get(*id))
        .is_some_and(|entity| match (local_owner, interner) {
            (Some(owner), Some(names)) => source
                .selection_control()
                .map(|control| control.can_order(entity.owner()))
                .unwrap_or_else(|| names.resolve(entity.owner()).eq_ignore_ascii_case(owner)),
            _ => true,
        })
}

pub(crate) fn band_rect_contains_drawn_object(
    source: impl PickSource,
    encounter_order: &[u64],
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
) -> bool {
    let entities = source.entities();
    encounter_order.iter().any(|id| {
        let Some(entity) = entities.get(*id) else {
            return false;
        };
        if !entity.lifecycle.object_alive() || entity.lifecycle.in_limbo() {
            return false;
        }
        let (sx, sy) = source.screen_position(entity);
        if !(sx >= min_x && sx <= max_x && sy >= min_y && sy <= max_y) {
            return false;
        }
        if entity.category() == EntityCategory::Structure {

            return !source.invisible_in_game_building(entity);
        }
        !source.conceals(entity)
    })
}

pub(crate) fn pick_admits_object(
    entity: &crate::sim::game_entity::GameEntity,
    fog: Option<&FogState>,
    player: Option<InternedId>,
) -> bool {
    if !entity.lifecycle.object_alive() || entity.lifecycle.in_limbo() {
        return false;
    }
    let (Some(fog), Some(player)) = (fog, player) else {
        return true;
    };

    entity.seldom.discovery.owned_by_current_house()
        || !entity.cloak().is_some_and(|cloak| cloak.is_fully_cloaked())
        || fog.senses_object_for_house(player, entity)
}

fn is_drawn_for_local_owner(
    fog: Option<(&FogState, &crate::map::houses::HouseAllianceMap)>,
    local_owner: Option<&str>,
    entity_owner: &str,
    entity: &crate::sim::game_entity::GameEntity,
    local_owner_id: Option<InternedId>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> bool {
    let Some((fog, alliances)) = fog else {

        return true;
    };
    crate::app::presentation::instances::object_shown_to_local_owner(
        local_owner,
        local_owner_id,
        fog,
        alliances,
        &entity.position,
        entity_owner,
        false,
        terrain,
    )
}

#[cfg(test)]
pub(crate) fn compute_box_selection_snapshot(
    entities: &EntityStore,
    preflight_order: &[u64],
    encounter_order: &[u64],
    current_selection: &[u64],
    fog: Option<(&FogState, &crate::map::houses::HouseAllianceMap)>,
    local_owner: Option<&str>,
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
    additive: bool,
    rules: Option<&RuleSet>,
    houses: Option<&HouseStates>,
    interner: Option<&crate::sim::intern::StringInterner>,
) -> Option<SelectionMutation> {
    compute_box_selection_snapshot_with_playfield(
        entities,
        preflight_order,
        encounter_order,
        current_selection,
        fog,
        local_owner,
        min_x,
        min_y,
        max_x,
        max_y,
        additive,
        rules,
        houses,
        interner,
        false,
    )
}

pub(crate) fn compute_box_selection_snapshot_with_playfield(
    source: impl PickSource,
    preflight_order: &[u64],
    encounter_order: &[u64],
    current_selection: &[u64],
    fog: Option<(&FogState, &crate::map::houses::HouseAllianceMap)>,
    local_owner: Option<&str>,
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
    additive: bool,
    rules: Option<&RuleSet>,
    houses: Option<&HouseStates>,
    interner: Option<&crate::sim::intern::StringInterner>,
    require_playfield_membership: bool,
) -> Option<SelectionMutation> {
    if !band_rect_contains_drawn_object(source, preflight_order, min_x, min_y, max_x, max_y) {
        return None;
    }
    let candidates = entities_in_rect(
        source,
        encounter_order,
        fog.map(|(fog, _)| fog),
        local_owner,
        min_x,
        min_y,
        max_x,
        max_y,
        rules,
        houses,
        interner,
        require_playfield_membership,
    );
    if additive {

        let candidates: Vec<u64> = candidates
            .into_iter()
            .filter(|sid| !current_selection.contains(sid))
            .collect();
        if candidates.is_empty() {
            return None;
        }
        return Some(SelectionMutation {
            select: candidates,
            ..Default::default()
        });
    }
    Some(SelectionMutation {
        clear: true,
        select: candidates,
        ..Default::default()
    })
}

pub(crate) fn compute_type_select_tap_with_playfield(
    source: impl PickSource,
    screen_order: &[u64],
    map_order: &[u64],
    current_selection: &[u64],
    fog: Option<(&FogState, &crate::map::houses::HouseAllianceMap)>,
    local_owner: Option<&str>,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
    across_map: bool,
    require_playfield_membership: bool,
) -> TypeSelectTapResult {
    let entities = source.entities();
    let control = source.selection_control();
    let mut mutation = SelectionMutation::default();
    let drop_single = current_selection.len() == 1
        && entities.get(current_selection[0]).is_some_and(|entity| {
            !type_select_owner_admits(control.as_ref(), local_owner, entity, interner)
        });
    if drop_single {
        mutation.deselect.push(current_selection[0]);
    }
    let selected: &[u64] = if drop_single {
        &[]
    } else {
        current_selection
    };

    let mut seeds: Vec<TypeSelectionSeed> = Vec::new();
    for id in selected.iter().copied() {
        let Some(entity) = entities.get(id) else {
            continue;
        };
        push_type_select_entity_seeds(&mut seeds, entity, rules, interner);
    }
    if seeds.is_empty() {

        return TypeSelectTapResult {
            mutation,
            outcome: crate::app::types::TypeSelectOutcome::Empty,
            across_map: true,
        };
    }

    if !across_map {
        let visible = type_select_candidates(
            source,
            control.as_ref(),
            screen_order,
            &seeds,
            fog,
            local_owner,
            rules,
            interner,
            true,
            require_playfield_membership,
        );
        if visible.iter().any(|id| !selected.contains(id)) {
            mutation.select.extend(type_select_final_admissions(
                entities,
                &visible,
                rules,
                interner,
                require_playfield_membership,
            ));
            return TypeSelectTapResult {
                mutation,
                outcome: crate::app::types::TypeSelectOutcome::Screen,
                across_map: false,
            };
        }
    }

    let map_candidates = type_select_candidates(
        source,
        control.as_ref(),
        map_order,
        &seeds,
        None,
        local_owner,
        rules,
        interner,
        false,
        require_playfield_membership,
    );
    mutation.select.extend(type_select_final_admissions(
        entities,
        &map_candidates,
        rules,
        interner,
        require_playfield_membership,
    ));
    TypeSelectTapResult {
        mutation,
        outcome: crate::app::types::TypeSelectOutcome::Map,
        across_map: true,
    }
}

type TypeSelectionSeed = (InternedId, EntityCategory);

fn type_selection_matches(
    left: TypeSelectionSeed,
    right: TypeSelectionSeed,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
) -> bool {
    if let (Some(rules), Some(interner)) = (rules, interner)
        && rules.ares()
    {
        return rules
            .type_selection_key(left.1.into(), interner.resolve(left.0))
            .eq_ignore_ascii_case(
                rules.type_selection_key(right.1.into(), interner.resolve(right.0)),
            );
    }
    left.0 == right.0
}

fn push_type_select_seed(
    seeds: &mut Vec<TypeSelectionSeed>,
    seed: TypeSelectionSeed,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
) {
    if !seeds
        .iter()
        .any(|&existing| type_selection_matches(existing, seed, rules, interner))
    {
        seeds.push(seed);
    }
}

fn push_type_select_entity_seeds(
    seeds: &mut Vec<TypeSelectionSeed>,
    entity: &crate::sim::game_entity::GameEntity,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
) {
    let own = interner.map_or("", |i| i.resolve(entity.type_ref()));
    push_type_select_seed(
        seeds,
        (entity.type_ref(), entity.category()),
        rules,
        interner,
    );
    if rules.is_none_or(RuleSet::type_select_uses_deploy)
        && let Some(object) = rules.and_then(|r| r.object(own))
    {
        if let Some(deploys_into) = object.deploys_into.as_deref()
            && let Some(type_ref) = interner.and_then(|i| i.get(deploys_into))
        {
            push_type_select_seed(
                seeds,
                (type_ref, EntityCategory::Structure),
                rules,
                interner,
            );
        }
        if let Some(undeploys_into) = object.undeploys_into.as_deref()
            && let Some(type_ref) = interner.and_then(|i| i.get(undeploys_into))
        {
            push_type_select_seed(seeds, (type_ref, EntityCategory::Unit), rules, interner);
        }
    }
}

fn type_select_candidates(
    source: impl PickSource,
    control: Option<&ControlProjection<'_>>,
    source_order: &[u64],
    seeds: &[TypeSelectionSeed],
    fog: Option<(&FogState, &crate::map::houses::HouseAllianceMap)>,
    local_owner: Option<&str>,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
    screen_only: bool,
    require_playfield_membership: bool,
) -> Vec<u64> {
    let entities = source.entities();
    let local_owner_id = local_owner.and_then(|owner| interner.and_then(|i| i.get(owner)));
    source_order
        .iter()
        .filter_map(|id| {
            let entity = entities.get(*id)?;
            let owner = interner.map_or("", |i| i.resolve(entity.owner()));
            let type_id = interner.map_or("", |i| i.resolve(entity.type_ref()));
            if !entity.lifecycle.object_alive()
                || !type_select_owner_admits(control, local_owner, entity, interner)
                || !seeds.iter().any(|&seed| {
                    type_selection_matches(
                        seed,
                        (entity.type_ref(), entity.category()),
                        rules,
                        interner,
                    )
                })
                || (screen_only
                    && entity.category() != EntityCategory::Structure
                    && !is_drawn_for_local_owner(
                        fog,
                        local_owner,
                        owner,
                        entity,
                        local_owner_id,
                        source.terrain(),
                    ))
            {
                return None;
            }
            let dynamic = selection_dynamic_prefix(entity, entities, rules, interner)
                && type_is_selectable(type_id, rules)
                && (!require_playfield_membership || entity.in_playfield());

            let structure_admission = entity.category() == EntityCategory::Structure
                && rules.is_some_and(|rules| rules.structure_type_selectable(type_id));
            (dynamic || structure_admission).then_some(*id)
        })
        .collect()
}

fn type_select_owner_admits(
    control: Option<&ControlProjection<'_>>,
    local_owner: Option<&str>,
    entity: &crate::sim::game_entity::GameEntity,
    interner: Option<&crate::sim::intern::StringInterner>,
) -> bool {
    local_owner.is_none_or(|local| {
        control
            .map(|control| control.can_select(entity.owner()))
            .unwrap_or_else(|| {
                interner
                    .map_or("", |i| i.resolve(entity.owner()))
                    .eq_ignore_ascii_case(local)
            })
    })
}

fn type_select_final_admissions(
    entities: &EntityStore,
    candidates: &[u64],
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
    require_playfield_membership: bool,
) -> Vec<u64> {
    candidates
        .iter()
        .copied()
        .filter(|id| {
            entities.get(*id).is_some_and(|entity| {
                let type_id = interner.map_or("", |i| i.resolve(entity.type_ref()));
                static_selection_gate(entity, type_id, rules, require_playfield_membership)
            })
        })
        .collect()
}

pub(crate) fn compute_type_select_click_mutation_with_playfield(
    source: impl PickSource,
    scope_order: &[u64],
    current_selection: &[u64],
    clicked_id: u64,
    additive: bool,
    local_owner: Option<&str>,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
    require_playfield_membership: bool,
) -> SelectionMutation {
    let Some(clicked) = source.entities().get(clicked_id) else {
        return SelectionMutation::default();
    };
    let clicked_type = (clicked.type_ref(), clicked.category());
    let control = source.selection_control();
    let additive = additive
        && (current_selection.is_empty()
            || first_selected_is_players(source, current_selection, local_owner, interner));
    if additive && current_selection.contains(&clicked_id) {
        return SelectionMutation {
            deselect: matching_type_group(
                source,
                control.as_ref(),
                scope_order,
                clicked_type,
                local_owner,
                rules,
                interner,
                false,
                require_playfield_membership,
            )
            .into_iter()
            .filter(|id| current_selection.contains(id))
            .collect(),
            ..Default::default()
        };
    }
    SelectionMutation {
        clear: !additive,
        select: matching_type_group(
            source,
            control.as_ref(),
            scope_order,
            clicked_type,
            local_owner,
            rules,
            interner,
            true,
            require_playfield_membership,
        ),
        ..Default::default()
    }
}

pub(crate) fn compute_double_click_type_select_with_playfield(
    source: impl PickSource,
    click_order: &[u64],
    screen_order: &[u64],
    fog: Option<(&FogState, &crate::map::houses::HouseAllianceMap)>,
    local_owner: Option<&str>,
    world_x: f32,
    world_y: f32,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
    require_playfield_membership: bool,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> Option<SelectionMutation> {
    let clicked_id = pick_entity_at_point(
        source,
        click_order,
        fog.map(|(fog, _)| fog),
        local_owner,
        world_x,
        world_y,
        interner,
        terrain,
    )?;
    let entities = source.entities();
    let control = source.selection_control();
    let clicked = entities.get(clicked_id)?;
    if !type_select_owner_admits(control.as_ref(), local_owner, clicked, interner) {
        return None;
    }
    let type_id = interner.map_or("", |i| i.resolve(clicked.type_ref()));
    if !static_selection_gate(clicked, type_id, rules, require_playfield_membership) {
        return None;
    }
    let mut seeds = Vec::new();
    push_type_select_entity_seeds(&mut seeds, clicked, rules, interner);
    let visible = type_select_candidates(
        source,
        control.as_ref(),
        screen_order,
        &seeds,
        fog,
        local_owner,
        rules,
        interner,
        true,
        require_playfield_membership,
    );
    let select = type_select_final_admissions(
        entities,
        &visible,
        rules,
        interner,
        require_playfield_membership,
    );
    if select.is_empty() {

        return None;
    }
    Some(SelectionMutation {
        clear: true,
        select,
        ..Default::default()
    })
}

pub(crate) fn compute_type_select_box_mutation_with_playfield(
    source: impl PickSource,
    screen_order: &[u64],
    scope_order: &[u64],
    current_selection: &[u64],
    _fog: Option<&FogState>,
    local_owner: Option<&str>,
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
    additive: bool,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
    require_playfield_membership: bool,
) -> SelectionMutation {
    let entities = source.entities();
    let mut represented_types = Vec::with_capacity(screen_order.len());
    for &id in screen_order {
        let Some(entity) = entities.get(id) else {
            continue;
        };
        let (sx, sy) = source.screen_position(entity);
        if !entity.lifecycle.object_alive()
            || sx < min_x
            || sx > max_x
            || sy < min_y
            || sy > max_y
            || source.conceals(entity)
        {
            continue;
        }
        push_type_select_seed(
            &mut represented_types,
            (entity.type_ref(), entity.category()),
            rules,
            interner,
        );
    }

    let control = source.selection_control();
    let mut select = Vec::with_capacity(represented_types.len());
    for type_ref in represented_types {
        select.extend(matching_type_group(
            source,
            control.as_ref(),
            scope_order,
            type_ref,
            local_owner,
            rules,
            interner,
            true,
            require_playfield_membership,
        ));
    }
    select.retain(|id| !additive || !current_selection.contains(id));
    SelectionMutation {
        clear: !additive,
        select,
        ..Default::default()
    }
}

fn matching_type_group(
    source: impl PickSource,
    control: Option<&ControlProjection<'_>>,
    source_order: &[u64],
    type_ref: TypeSelectionSeed,
    local_owner: Option<&str>,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
    selecting: bool,
    require_playfield_membership: bool,
) -> Vec<u64> {
    source_order
        .iter()
        .filter_map(|id| {
            let entity = source.entities().get(*id)?;
            let type_id = interner.map_or("", |i| i.resolve(entity.type_ref()));
            if !entity.lifecycle.object_alive()
                || entity.lifecycle.in_limbo()
                || !type_selection_matches(
                    (entity.type_ref(), entity.category()),
                    type_ref,
                    rules,
                    interner,
                )
                || !type_select_owner_admits(control, local_owner, entity, interner)
                || (selecting
                    && !static_selection_gate(entity, type_id, rules, require_playfield_membership))
            {
                return None;
            }
            Some(*id)
        })
        .collect()
}

fn entities_in_rect(
    source: impl PickSource,
    encounter_order: &[u64],
    _fog: Option<&FogState>,
    local_owner: Option<&str>,
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
    rules: Option<&RuleSet>,
    _houses: Option<&HouseStates>,
    interner: Option<&crate::sim::intern::StringInterner>,
    require_playfield_membership: bool,
) -> Vec<u64> {
    let entities = source.entities();
    let control = source.selection_control();
    encounter_order
        .iter()
        .filter_map(|entity| {
            let entity = entities.get(*entity)?;

            let (sx, sy) = source.screen_position(entity);
            if !(sx >= min_x && sx <= max_x && sy >= min_y && sy <= max_y) {
                return None;
            }
            let owner_str = interner.map_or("", |i| i.resolve(entity.owner()));
            let type_str = interner.map_or("", |i| i.resolve(entity.type_ref()));
            if !is_local_band_candidate(
                control.as_ref(),
                local_owner,
                owner_str,
                entity,
                type_str,
                rules,
                require_playfield_membership,
            ) {
                return None;
            }
            if !selection_dynamic_prefix(entity, entities, rules, interner) {
                return None;
            }
            Some(entity.stable_id())
        })
        .collect()
}

pub(crate) fn selection_dynamic_prefix(
    entity: &crate::sim::game_entity::GameEntity,
    entities: &EntityStore,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
) -> bool {

    let building = entity.category() == EntityCategory::Structure;

    if building
        && !rules
            .zip(interner)
            .and_then(|(rules, interner)| rules.object(interner.resolve(entity.type_ref())))
            .is_some_and(|object| object.band_selectable())
    {
        return false;
    }
    if entity.seldom.slave.owner().is_some() || entity.deactivated.is_offline() {
        return false;
    }
    let bunker_linked = if building {
        entity.bunker.occupant().is_some()
    } else {
        entity.bunker.link().installed_in().is_some()
    };
    if bunker_linked {
        return false;
    }
    if entity.seldom.tether.partner().is_some()
        && building_covers_cell(entities, entity.position.rx(), entity.position.ry())
    {
        return false;
    }
    true
}

pub(crate) fn is_local_player_selectable_object(
    interner: &crate::sim::intern::StringInterner,
    control: &ControlProjection<'_>,
    rules: Option<&RuleSet>,
    entity: &crate::sim::game_entity::GameEntity,
) -> bool {
    entity.health.current() > 0
        && !entity.lifecycle.in_limbo()
        && entity.in_playfield()
        && entity.category() != EntityCategory::Structure
        && entity.seldom.discovery.discovered_by_current_house()
        && type_is_selectable(interner.resolve(entity.type_ref()), rules)
        && control.can_order(entity.owner())
}

fn building_covers_cell(entities: &EntityStore, rx: u16, ry: u16) -> bool {
    // Only structures can cover a cell; the building registry skips infantry/vehicles.
    for index in 0..entities.building_registry_len() {
        let Some(id) = entities.building_registry_at(index) else {
            continue;
        };
        let Some(candidate) = entities.get(id) else {
            continue;
        };
        if candidate.lifecycle.in_limbo() || !candidate.lifecycle.object_alive() {
            continue;
        }
        if candidate.footprint_contains_cell((rx, ry)) {
            return true;
        }
    }
    false
}

pub(crate) fn pick_entity_at_point<'a>(
    source: impl PickSource,
    encounter_order: impl IntoIterator<Item = &'a u64>,
    fog: Option<&FogState>,
    local_owner: Option<&str>,
    world_x: f32,
    world_y: f32,
    interner: Option<&crate::sim::intern::StringInterner>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> Option<u64> {
    let player = local_owner.and_then(|o| interner.and_then(|i| i.get(o)));
    match pick_object_at_point(
        source,
        encounter_order,
        fog,
        player,
        world_x,
        world_y,
        terrain,
    )? {
        CellObjectMember::Entity(id) => Some(id),
        CellObjectMember::Terrain(_) => None,
    }
}

pub(crate) fn pick_object_at_point<'a>(
    source: impl PickSource,
    encounter_order: impl IntoIterator<Item = &'a u64>,
    fog: Option<&FogState>,
    player: Option<InternedId>,
    world_x: f32,
    world_y: f32,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> Option<CellObjectMember> {
    let entities = source.entities();
    let cells = terrain.map(|terrain| terrain as &dyn crate::map::terrain::TacticalCellLookup);
    let click_cell =
        crate::app::match_runtime::sim_tick::world_point_to_cell(world_x, world_y, cells);
    if let (Some(fog), Some(player)) = (fog, player) {
        let (rx, ry) = click_cell;
        if crate::app::presentation::instances::cell_visibility_for_local_owner(
            Some(player),
            Some(fog),
            rx,
            ry,
            false,
            terrain,
        ) == crate::app::presentation::instances::CellVisibilityState::Shrouded
            || source
                .fog_of_war_cell_building(click_cell)
                .is_some_and(|building| fog.is_object_fogged(player, building))
        {
            return None;
        }
    }
    let mut best: Option<(u64, i32)> = None;

    for &stable_id in encounter_order {
        let Some(entity) = entities.get(stable_id) else {
            continue;
        };

        let (sx, sy) = source.screen_position(entity);
        let distance = pick_distance_sq(sx - world_x, sy - world_y) as i32;
        if distance < PICK_DISTANCE_THRESHOLD as i32
            && best.is_none_or(|(_, best_distance)| distance < best_distance)
            && pick_admits_object(entity, fog, player)
            && !source.conceals(entity)
            && !source.invisible_in_game_building(entity)
        {
            best = Some((entity.stable_id(), distance));
        }
    }

    let picked = if let Some((stable_id, _)) = best {
        Some(CellObjectMember::Entity(stable_id))
    } else {
        match source.first_ground_cell_object(click_cell)? {
            CellObjectMember::Entity(id) => entities
                .get(id)
                .filter(|entity| {
                    pick_admits_object(entity, fog, player) && !source.conceals(entity)
                })
                .map(|_| CellObjectMember::Entity(id)),
            terrain => Some(terrain),
        }
    }?;

    match picked {
        CellObjectMember::Entity(id) => {
            let entity = entities.get(id)?;
            (entity.seldom.discovery.owned_by_current_house()
                || !source.type_invisible(entity) && !faded_out_unsensed(entity, fog, player))
            .then_some(picked)
        }
        CellObjectMember::Terrain(_) => Some(picked),
    }
}

fn faded_out_unsensed(
    entity: &crate::sim::game_entity::GameEntity,
    fog: Option<&FogState>,
    player: Option<InternedId>,
) -> bool {
    entity.category() == EntityCategory::Structure
        && entity.building_cloak_stage() == 15
        && fog
            .zip(player)
            .is_some_and(|(fog, player)| !fog.senses_object_for_house(player, entity))
}

pub(crate) fn no_selection_refuses_select(
    entity: &crate::sim::game_entity::GameEntity,
    fog: Option<&FogState>,
    player: Option<InternedId>,
) -> bool {
    (entity.category() == EntityCategory::Structure
        && fog
            .zip(player)
            .is_some_and(|(fog, player)| fog.is_object_fogged(player, entity.stable_id())))
        || entity.is_mission_only()
}

fn static_selection_gate(
    entity: &crate::sim::game_entity::GameEntity,
    entity_type: &str,
    rules: Option<&RuleSet>,
    require_playfield_membership: bool,
) -> bool {
    entity.lifecycle.object_alive()

        && entity.health.current() > 0
        && !entity.lifecycle.in_limbo()
        && !entity.is_warped_out()

        && (!require_playfield_membership || entity.in_playfield())
        && type_is_selectable(entity_type, rules)
}

fn type_is_selectable(entity_type: &str, rules: Option<&RuleSet>) -> bool {
    rules.is_none_or(|r| r.object(entity_type).is_none_or(|obj| obj.selectable))
}

fn is_local_band_candidate(
    control: Option<&ControlProjection<'_>>,
    local_owner: Option<&str>,
    entity_owner: &str,
    entity: &crate::sim::game_entity::GameEntity,
    entity_type: &str,
    rules: Option<&RuleSet>,
    require_playfield_membership: bool,
) -> bool {
    local_owner.is_none_or(|local| {
        control
            .map(|control| control.can_order(entity.owner()))
            .unwrap_or_else(|| entity_owner.eq_ignore_ascii_case(local))
    }) && static_selection_gate(entity, entity_type, rules, require_playfield_membership)
}

#[cfg(all(test, tests_app_input_d_z))]
#[path = "entity_pick_reveal_tests.rs"]
mod reveal_tests;

#[cfg(all(test, tests_app_input_d_z))]
#[path = "entity_pick_building_type_select_tests.rs"]
mod building_type_select_tests;

#[cfg(all(test, tests_app_input_d_z))]
#[path = "entity_pick_group_as_tests.rs"]
mod group_as_tests;

#[cfg(all(test, tests_app_input_d_z))]
#[path = "entity_pick_invisible_tests.rs"]
mod invisible_tests;

#[cfg(all(test, tests_app_input_d_z))]
#[path = "entity_pick_band_owner_tests.rs"]
mod band_owner_tests;

#[cfg(all(test, tests_app_input_d_z))]
#[path = "entity_pick_double_click_tests.rs"]
mod double_click_tests;

#[cfg(all(test, tests_app_input_d_z))]
mod tests {
    use super::*;

    use crate::sim::combat::Health;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::intern::StringInterner;

    #[test]
    fn locked_tactical_hover_cannot_repick_health_bars() {
        use crate::app::presentation::ui_overlays::{health_bar_drawable, health_hover_target};
        use crate::rules::ini_parser::IniFile;
        use crate::sim::world::Simulation;

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[BuildingTypes]\n0=VISIBLE\n[VISIBLE]\nStrength=100\n",
        ))
        .unwrap();
        let mut sim = Simulation::new();
        sim.resolve_type_handles(&rules);
        let first = sim
            .spawn_object("VISIBLE", "Player", 10, 10, 0, &rules)
            .unwrap();
        let second = sim
            .spawn_object("VISIBLE", "Player", 20, 20, 0, &rules)
            .unwrap();

        let player = sim.interner().get("Player");
        sim.session_mut_for_test()
            .set_current_house_for_test(player);
        let frame = |sim: &Simulation| {
            crate::app::presentation::frame::PresentationFrame::of_test(sim, &rules)
        };
        let point = |sim: &Simulation, id| {
            crate::render::locomotor_visual::screen_position(sim.entities().get(id).unwrap())
        };
        let pick = |sim: &Simulation, id| {
            let (x, y) = point(sim, id);
            tactical_hover_object_at_point(
                sim,
                Some(&frame(sim)),
                x,
                y,
                "Player",
                true,
                sim.session().input_locked(),
            )
        };
        assert_eq!(health_hover_target(pick(&sim, first)), Some(first));
        sim.session_mut_for_test().set_input_locked_for_test(true);
        assert_eq!(pick(&sim, first), None);
        assert_eq!(
            pick(&sim, second),
            None,
            "hidden pointer cannot acquire another object"
        );
        assert!(!health_bar_drawable(
            &sim,
            frame(&sim).object(second).unwrap(),
            health_hover_target(pick(&sim, second)),
            Some("Player"),
            rules.ares(),
        ));
        sim.entity_mut_for_test(first)
            .unwrap()
            .seldom
            .selection
            .set_selected_for_test(true);
        assert!(
            health_bar_drawable(
                &sim,
                frame(&sim).object(first).unwrap(),
                health_hover_target(pick(&sim, first)),
                Some("Player"),
                rules.ares(),
            ),
            "the lock removes hover, not selected health bars"
        );
        let (x, y) = point(&sim, second);
        assert_eq!(
            health_hover_target(hover_object_at_point(&sim, x, y, "Player", true)),
            Some(second),
            "non-input geometric picking remains available",
        );
        sim.session_mut_for_test().set_input_locked_for_test(false);
        assert_eq!(
            health_hover_target(pick(&sim, second)),
            Some(second),
            "unlock uses the current point"
        );
    }

    fn item83_entity(
        id: u64,
        rx: u16,
        ry: u16,
        owner: InternedId,
        type_ref: InternedId,
        category: EntityCategory,
        selected: bool,
    ) -> GameEntity {
        let mut entity = GameEntity::new_at_frame_zero_for_test(
            id,
            rx,
            ry,
            0,
            0,
            owner,
            Health::new(100),
            type_ref,
            category,
            0,
            5,
            category == EntityCategory::Aircraft,
        );
        entity.lifecycle.set_object_alive_for_test(true);
        entity.lifecycle.set_in_limbo_for_test(false);
        entity.seldom.selection.set_selected_for_test(selected);
        entity
    }

    #[test]
    fn a_pick_asks_admission_only_near_the_point() {
        use crate::sim::world::Simulation;

        #[derive(Clone, Copy)]
        struct Counting<'a> {
            sim: &'a Simulation,
            asked: &'a std::cell::Cell<u32>,
        }
        impl PickSource for Counting<'_> {
            fn entities(&self) -> &EntityStore {
                self.sim.entities()
            }
            fn conceals(&self, _entity: &GameEntity) -> bool {
                self.asked.set(self.asked.get() + 1);
                false
            }
        }

        let mut sim = Simulation::new();
        let viewer = sim.intern("viewer");
        let typ = sim.intern("INIT");
        for (id, rx) in [(1, 10), (2, 30), (3, 50)] {
            sim.entities_mut_for_test().insert(item83_entity(
                id,
                rx,
                10,
                viewer,
                typ,
                EntityCategory::Infantry,
                false,
            ));
        }
        let asked = std::cell::Cell::new(0);
        let source = Counting {
            sim: &sim,
            asked: &asked,
        };
        let (x, y) =
            crate::render::locomotor_visual::screen_position(sim.entities().get(1).unwrap());
        assert_eq!(
            pick_object_at_point(source, &[1, 2, 3], None, None, x, y, None),
            Some(CellObjectMember::Entity(1))
        );
        assert_eq!(asked.get(), 1);
    }

    #[test]
    fn cell_fallback_keeps_the_post_pick_cloak_gate() {
        use crate::sim::cloak_disguise::CloakRuntime;
        use crate::sim::world::Simulation;

        let mut sim = Simulation::new();
        let viewer = sim.intern("viewer");
        let other = sim.intern("other");
        let typ = sim.intern("GAPOWR");
        *sim.fog_mut_for_test() = FogState::new(32, 32);
        sim.fog_mut_for_test().reveal_all_for_owner(viewer);
        let mut building = item83_entity(1, 10, 10, other, typ, EntityCategory::Structure, false);
        building.set_cloak_for_test(Some(Box::new(CloakRuntime::new(0))));
        let (x, y) = crate::render::locomotor_visual::screen_position(&building);
        sim.entities_mut_for_test().insert(building);
        sim.occupancy_mut().add(
            10,
            10,
            1,
            crate::sim::movement::locomotor::MovementLayer::Ground,
            None,
            crate::sim::occupancy::CellListInsertion::AppendBuilding,
        );
        sim.resubmit_entity_display_for_test(1);

        for (cloak_state, expected) in [(0, Some(1)), (2, None)] {
            sim.entity_mut_for_test(1)
                .unwrap()
                .cloak_mut_for_test()
                .unwrap()
                .set_state_for_test(cloak_state);
            assert_eq!(
                pick_entity_at_point(
                    &sim,
                    &[1],
                    Some(sim.fog()),
                    Some("viewer"),
                    x + 20.,
                    y,
                    Some(sim.interner()),
                    None,
                ),
                expected
            );
            assert_eq!(
                hover_target_at_point(&sim, x + 20., y, "viewer", false)
                    .map(|hover| hover.stable_id),
                expected
            );
        }
    }

    #[test]
    fn a_building_frozen_in_fog_of_war_refuses_the_pick_on_its_cell() {
        use crate::sim::world::Simulation;

        let mut sim = Simulation::new();
        let viewer = sim.intern("viewer");
        let other = sim.intern("other");
        let typ = sim.intern("GAPOWR");
        *sim.fog_mut_for_test() = FogState::new(32, 32);

        for rx in 8..14 {
            for ry in 8..14 {
                sim.fog_mut_for_test()
                    .set_ground_bits_for_test(viewer, rx, ry, 0x08);
            }
        }
        let building = item83_entity(1, 10, 10, other, typ, EntityCategory::Structure, false);
        let (x, y) = crate::render::locomotor_visual::screen_position(&building);
        sim.entities_mut_for_test().insert(building);
        sim.occupancy_mut().add(
            10,
            10,
            1,
            crate::sim::movement::locomotor::MovementLayer::Ground,
            None,
            crate::sim::occupancy::CellListInsertion::AppendBuilding,
        );
        sim.resubmit_entity_display_for_test(1);
        for (fog_of_war, fogged) in [(true, false), (true, true), (false, true)] {
            sim.session_mut_for_test()
                .game_options_mut_for_test()
                .fog_of_war = fog_of_war;
            sim.fog_mut_for_test()
                .set_object_fogged_for_test(viewer, 1, fogged);
            let case = format!("fog_of_war={fog_of_war} fogged={fogged}");

            for point_x in [x, x + 20.] {
                assert_eq!(
                    hover_target_at_point(&sim, point_x, y, "viewer", false)
                        .map(|hover| hover.stable_id),
                    (!(fog_of_war && fogged)).then_some(1),
                    "{case} x={point_x}"
                );
            }

            let below = (x, y + 18.);
            assert_eq!(
                hover_target_at_point(&sim, below.0, below.1, "viewer", false)
                    .map(|hover| hover.stable_id),
                Some(1),
                "{case}"
            );
            let click = compute_click_selection_snapshot_with_playfield(
                &sim,
                &[1],
                &[],
                Some(sim.fog()),
                Some("viewer"),
                below.0,
                below.1,
                false,
                None,
                Some(sim.interner()),
                false,
                None,
            )
            .unwrap();
            assert_eq!(
                click.select,
                if fogged { vec![] } else { vec![1] },
                "{case}"
            );
            for translucent_viewer in [None, Some(viewer)] {
                let source = PresentedWorld {
                    sim: &sim,
                    rules: None,
                    unit_motion: None,
                    translucent_viewer,
                };
                let (bx, by) = source.screen_position(sim.entities().get(1).unwrap());
                assert!(
                    band_rect_contains_drawn_object(
                        source,
                        &[1],
                        bx - 1.,
                        by - 1.,
                        bx + 1.,
                        by + 1.
                    ),
                    "{case} {translucent_viewer:?}"
                );
            }
        }
    }

    #[test]
    fn translucent_fog_hides_from_the_pickers_what_it_hides_from_the_draw_plan() {
        use crate::app::presentation::instances::{
            TacticalEntityPurpose, tactical_entity_admission, translucent_fog_conceals,
        };
        use crate::sim::world::Simulation;

        let mut sim = Simulation::new();
        let viewer = sim.intern("Americans");
        let ally = sim.intern("British");
        let enemy = sim.intern("Russians");
        let typ = sim.intern("MTNK");

        sim.houses_mut_for_test()
            .register(crate::sim::house_state::HouseState::new(
                viewer, 0, None, true, 0, 10,
            ));
        sim.session_mut_for_test()
            .game_options_mut_for_test()
            .fog_of_war = true;
        sim.house_alliances_mut_for_test()
            .insert("AMERICANS".into(), ["BRITISH".into()].into());
        *sim.fog_mut_for_test() = FogState::new(40, 16);

        for rx in 8..30 {
            for ry in 8..12 {
                sim.fog_mut_for_test()
                    .set_ground_bits_for_test(viewer, rx, ry, 0x08);
            }
        }
        sim.fog_mut_for_test()
            .mark_visible_for_owner(viewer, 21, 10);
        let (alliances, interner) = (sim.house_alliances().clone(), sim.interner().clone());
        crate::sim::vision::apply_gap_generators(
            sim.fog_mut_for_test(),
            &alliances,
            &[(enemy, 25, 10, 1)],
            &interner,
        );

        let cases = [
            (1, 9, viewer, true, true),
            (2, 13, ally, true, true),
            (3, 17, enemy, true, false),
            (4, 21, enemy, true, true),
            (5, 25, enemy, false, false),
        ];
        for &(id, rx, owner, ..) in &cases {
            sim.entities_mut_for_test().insert(item83_entity(
                id,
                rx,
                10,
                owner,
                typ,
                EntityCategory::Unit,
                false,
            ));
            sim.resubmit_entity_display_for_test(id);
        }
        let all: Vec<u64> = cases.iter().map(|case| case.0).collect();
        let frame = crate::app::presentation::frame::PresentationFrame::of_test(
            &sim,
            RuleSet::empty_for_test(),
        );
        for (id, _, _, retail, translucent) in cases {
            let entity = sim.entities().get(id).unwrap();
            assert_eq!(
                !translucent_fog_conceals(&sim, viewer, &entity.position, entity.owner()),
                translucent
            );
            let screen_selected = tactical_entity_admission(
                TacticalEntityPurpose::ScreenSelection,
                frame.object(id).unwrap(),
                Some(viewer),
                sim.fog(),
                false,
                0,
                0,
                Default::default(),
            )
            .is_some();
            assert!(screen_selected, "{id}");
            for (translucent_viewer, shown) in [(None, retail), (Some(viewer), translucent)] {
                let caught = translucent_viewer.is_none() || translucent;
                let source = PresentedWorld {
                    sim: &sim,
                    rules: None,
                    unit_motion: None,
                    translucent_viewer,
                };
                let case = format!("{id} {translucent_viewer:?}");
                let (x, y) = source.screen_position(entity);
                let picked = hover_target_at_point(source, x, y, "Americans", false)
                    .map(|hover| hover.stable_id);
                assert_eq!(picked, shown.then_some(id), "{case}");
                let band =
                    band_rect_contains_drawn_object(source, &[id], x - 1., y - 1., x + 1., y + 1.);
                assert_eq!(band, caught, "{case}");

                let typed = compute_type_select_box_mutation_with_playfield(
                    source,
                    &[id],
                    &all,
                    &[],
                    None,
                    Some("Americans"),
                    x - 1.,
                    y - 1.,
                    x + 1.,
                    y + 1.,
                    false,
                    None,
                    Some(sim.interner()),
                    false,
                );
                assert_eq!(
                    typed.select,
                    if caught { vec![1] } else { vec![] },
                    "{case}"
                );
            }
        }
    }

    #[test]
    fn a_seedless_type_select_tap_turns_the_scope_to_the_map() {
        use crate::sim::world::Simulation;

        let mut sim = Simulation::new();
        let me = sim.intern("me");
        let enemy = sim.intern("enemy");
        let tank = sim.intern("HTNK");
        for (id, owner) in [(1, me), (2, enemy)] {
            sim.entities_mut_for_test().insert(item83_entity(
                id,
                10 + id as u16,
                10,
                owner,
                tank,
                EntityCategory::Unit,
                false,
            ));
        }
        for selection in [&[][..], &[2]] {
            let tap = compute_type_select_tap_with_playfield(
                sim.entities(),
                &[1, 2],
                &[1, 2],
                selection,
                None,
                Some("me"),
                None,
                Some(sim.interner()),
                false,
                false,
            );
            assert_eq!(tap.outcome, crate::app::types::TypeSelectOutcome::Empty);
            assert!(tap.across_map, "selection {selection:?}");
        }
    }

    #[test]
    fn the_frame_pick_keeps_an_object_just_inside_the_ellipse() {
        use crate::app::presentation::frame::PresentationFrame;
        use crate::sim::world::Simulation;

        let mut sim = Simulation::new();
        let viewer = sim.intern("viewer");
        let typ = sim.intern("HTNK");
        let unit = item83_entity(1, 10, 10, viewer, typ, EntityCategory::Unit, false);
        let (x, y) = crate::render::locomotor_visual::screen_position(&unit);
        sim.entities_mut_for_test().insert(unit);
        sim.resubmit_entity_display_for_test(1);
        let frame = PresentationFrame::of_test(&sim, RuleSet::empty_for_test());
        let picked = |frame, dx: f32, dy: f32| {
            hover_object_in_frame(&sim, frame, x + dx, y + dy, "viewer", true)
                .and_then(HoverObject::techno)
                .map(|hover| hover.stable_id)
        };

        for (dx, dy, found) in [
            (14.1, 0., Some(1)),
            (-14.1, 0., Some(1)),
            (0., 19.9, Some(1)),
            (0., -19.9, Some(1)),
            (14.2, 0., None),
            (0., -20., None),
        ] {
            assert_eq!(picked(Some(&frame), dx, dy), found, "{dx}, {dy}");
            assert_eq!(picked(None, dx, dy), found, "{dx}, {dy}");
        }
    }

    #[test]
    fn hover_click_and_band_reach_units_at_their_last_presented_position() {
        use crate::app::presentation::frame::PresentationFrame;
        use crate::app::presentation::instances::EntityDrawBand;
        use crate::rules::locomotor_type::LocomotorKind;
        use crate::sim::components::DriveCoord;
        use crate::sim::movement::locomotor::LocomotorState;
        use crate::sim::world::Simulation;

        for (type_name, category, locomotor, band, height) in [
            (
                "E1",
                EntityCategory::Infantry,
                LocomotorKind::Walk,
                EntityDrawBand::Ground,
                0,
            ),
            (
                "JUMPJET",
                EntityCategory::Infantry,
                LocomotorKind::Jumpjet,
                EntityDrawBand::Air,
                400,
            ),
            (
                "DLPH",
                EntityCategory::Unit,
                LocomotorKind::Ship,
                EntityDrawBand::Ground,
                0,
            ),
            (
                "LCRF",
                EntityCategory::Unit,
                LocomotorKind::Hover,
                EntityDrawBand::Ground,
                0,
            ),
            (
                "MTNK",
                EntityCategory::Unit,
                LocomotorKind::Drive,
                EntityDrawBand::Ground,
                0,
            ),
            (
                "SHAD",
                EntityCategory::Unit,
                LocomotorKind::Jumpjet,
                EntityDrawBand::Air,
                400,
            ),
            (
                "ORCA",
                EntityCategory::Aircraft,
                LocomotorKind::Fly,
                EntityDrawBand::Air,
                1500,
            ),
        ] {
            let mut sim = Simulation::new();
            let owner = sim.intern("viewer");
            let typ = sim.intern(type_name);
            let mut unit = item83_entity(1, 10, 10, owner, typ, category, false);
            unit.set_is_voxel_for_test(category != EntityCategory::Infantry && type_name != "DLPH");
            unit.locomotor = Some(LocomotorState::for_test_kind(locomotor));
            unit.position.put_location(DriveCoord::cell(10, 10, height));
            sim.entities_mut_for_test().insert(unit);
            sim.resubmit_entity_display_for_test(1);
            let rules = RuleSet::empty_for_test();
            let mut motion = UnitMotion::default();
            let mut paint = |sim: &Simulation, tick, phase| {
                let frame = PresentationFrame::of_test(sim, rules);
                let record = frame.object(1).unwrap();
                motion.begin_draw(tick, Some(phase), 1.0);
                let body_offset_y = if locomotor == LocomotorKind::Fly && tick == 1 {
                    4.
                } else {
                    0.
                };
                let air = crate::app::presentation::unit_motion::AirPose {
                    body_offset_y,
                    ..Default::default()
                };
                let sampled = motion.sample(record, band, air).unwrap();
                motion.drawn(1, sampled);
                motion.commit_presented();
                [record.pose.screen[0], record.pose.screen[1] + body_offset_y]
            };
            let start = paint(&sim, 0, 1.0);
            sim.entity_mut_for_test(1)
                .unwrap()
                .position
                .put_location(DriveCoord::cell(11, 9, height));
            let end = paint(&sim, 1, 0.5);
            let (x, y) = ((start[0] + end[0]) * 0.5, (start[1] + end[1]) * 0.5);
            let frame = PresentationFrame::of_test(&sim, rules);
            let source = PresentedWorld {
                sim: &sim,
                rules: None,
                unit_motion: Some(&motion),
                translucent_viewer: None,
            };

            assert_eq!(
                hover_object_in_frame(&sim, Some(&frame), x, y, "viewer", true),
                None
            );
            assert_eq!(
                hover_object_in_frame(source, Some(&frame), x, y, "viewer", true)
                    .map(HoverObject::id),
                Some(1)
            );
            assert_eq!(
                pick_entity_at_point(source, &[1], None, None, x, y, None, None),
                Some(1)
            );
            assert!(band_rect_contains_drawn_object(
                source,
                &[1],
                x - 1.,
                y - 1.,
                x + 1.,
                y + 1.
            ));
        }
    }

    #[test]
    fn the_point_pick_falls_back_to_the_clicked_cells_ground_list_head() {
        use crate::sim::movement::locomotor::MovementLayer;
        use crate::sim::occupancy::CellListInsertion;
        use crate::sim::terrain_object::TerrainObjectState;
        use crate::sim::world::Simulation;

        let mut sim = Simulation::new();
        let viewer = sim.intern("viewer");
        let typ = sim.intern("HTNK");
        let building_type = sim.intern("GAPOWR");
        let unit = item83_entity(1, 10, 10, viewer, typ, EntityCategory::Unit, false);
        let (x, y) = crate::render::locomotor_visual::screen_position(&unit);
        sim.entities_mut_for_test().insert(unit);
        sim.entities_mut_for_test().insert(item83_entity(
            2,
            9,
            9,
            viewer,
            building_type,
            EntityCategory::Structure,
            false,
        ));
        for (id, insertion) in [
            (2, CellListInsertion::AppendBuilding),
            (1, CellListInsertion::PrependNonBuilding),
        ] {
            sim.occupancy_mut()
                .add(10, 10, id, MovementLayer::Ground, None, insertion);
        }
        sim.resubmit_entity_display_for_test(1);

        let (x, y) = (x + 20., y);
        assert_eq!(
            crate::app::match_runtime::sim_tick::world_point_to_cell(x, y, None),
            (10, 10)
        );
        let pick = |sim: &Simulation, x, y| {
            pick_entity_at_point(
                sim,
                &[2, 1],
                None,
                Some("viewer"),
                x,
                y,
                Some(sim.interner()),
                None,
            )
        };
        assert_eq!(pick(&sim, x, y), Some(1));
        assert_eq!(
            hover_target_at_point(&sim, x, y, "viewer", true).map(|hover| hover.stable_id),
            Some(1)
        );

        let tree_type = sim.intern("TREE01");
        let terrain = sim.terrain_objects_mut_for_test();
        terrain.cell_index_mut_for_test().insert((12, 12), 50);
        terrain
            .objects_mut_for_test()
            .insert(50, TerrainObjectState::for_test(50, tree_type, 12, 12));
        let half = crate::util::fixed_math::SimFixed::from_num(128);
        let (x, y) = crate::util::lepton::lepton_to_screen(12, 12, half, half, 0);
        assert_eq!(
            hover_object_at_point(&sim, x, y, "viewer", true),
            Some(HoverObject::Terrain(50))
        );
        assert_eq!(hover_target_at_point(&sim, x, y, "viewer", true), None);
        assert_eq!(pick(&sim, x, y), None);
    }

    #[test]
    fn both_pointer_queries_use_retained_local_ownership_for_cloak_admission() {
        use crate::sim::cloak_disguise::CloakRuntime;
        use crate::sim::world::Simulation;

        for (same_owner, retained_owned, sensed, cloak_state, admitted) in [
            (false, true, false, 2, true),
            (true, false, false, 2, false),
            (false, false, true, 2, true),
            (false, false, false, 2, false),
            (false, false, false, 0, true),
        ] {
            let mut sim = Simulation::new();
            let viewer = sim.intern("viewer");
            let other = sim.intern("other");
            let typ = sim.intern("HTNK");
            sim.session_mut_for_test()
                .set_current_house_for_test(Some(viewer));
            *sim.fog_mut_for_test() = FogState::new(32, 32);
            sim.fog_mut_for_test()
                .reveal_cells_for_owner(viewer, [(10, 10)]);
            if sensed {
                sim.fog_mut_for_test().increment_sensor_at(viewer, 10, 10);
            }
            let owner = if same_owner { viewer } else { other };
            let mut entity = item83_entity(1, 10, 10, owner, typ, EntityCategory::Unit, false);
            entity
                .seldom
                .discovery
                .set_owned_by_current_house_for_test(retained_owned);
            let mut cloak = CloakRuntime::new(0);
            cloak.set_state_for_test(cloak_state);
            entity.set_cloak_for_test(Some(Box::new(cloak)));
            let world = crate::render::locomotor_visual::screen_position(&entity);
            sim.entities_mut_for_test().insert(entity);
            sim.resubmit_entity_display_for_test(1);
            let order =
                crate::app::presentation::instances::tactical_entity_encounter_order(&sim, None);

            let expected = admitted.then_some(1);
            assert_eq!(
                pick_entity_at_point(
                    sim.entities(),
                    &order,
                    Some(sim.fog()),
                    Some("viewer"),
                    world.0,
                    world.1,
                    Some(sim.interner()),
                    None,
                ),
                expected,
                "pointer: owner equality{same_owner}, retained{retained_owned}, sensor{sensed}, cloak{cloak_state}"
            );
            assert_eq!(
                hover_target_at_point(&sim, world.0, world.1, "viewer", false)
                    .map(|target| target.stable_id),
                expected,
                "hover: owner equality{same_owner}, retained{retained_owned}, sensor{sensed}, cloak{cloak_state}"
            );
        }
    }

}

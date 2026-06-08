use crate::app::PlatformState;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::input::commands::PlaceAction;
use crate::app::input::cursor::ActionQuery;
use crate::app::input::dispatch::LeftUp;
use crate::app::input::entity_pick::HoverObject;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::types::{CursorFeedbackKind, CursorId};
use crate::audio::sfx::SfxPlayer;
use crate::render::radar::NativeRadarInputTarget;
use winit::event::MouseButton;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RadarAction {

    Move,

    AttackMove,

    NoMove,

    Enter,

    Attack,

    Harvest,

    Sabotage,

    GuardArea,

    SuperWeapon(RadarSuperWeapon),

    Ares { main: i32, shrouded: i32 },

    AresSuperWeapon { cursor: i32, launch: bool },

    PlaceBeacon,
}

impl RadarAction {

    pub(crate) fn kept(kind: CursorFeedbackKind) -> Option<Self> {
        use CursorFeedbackKind as Kind;
        Some(match kind {
            Kind::Move => Self::Move,
            Kind::AttackMove => Self::AttackMove,
            Kind::Invalid => Self::NoMove,
            Kind::Enter => Self::Enter,
            Kind::EnemyUnit | Kind::EnemyStructure | Kind::EnemyOutOfRange => Self::Attack,
            Kind::Harvest => Self::Harvest,
            Kind::Demolish => Self::Sabotage,
            Kind::GuardArea => Self::GuardArea,

            Kind::Default
            | Kind::Deploy
            | Kind::Select
            | Kind::FriendlyUnit
            | Kind::FriendlyStructure
            | Kind::Grind
            | Kind::EnterTunnel
            | Kind::EngineerDamage
            | Kind::RepairAction(_)
            | Kind::NoDeploy
            | Kind::NoEnter
            | Kind::Tote
            | Kind::Heal
            | Kind::IvanBomb
            | Kind::NoIvanBomb
            | Kind::DisarmBomb
            | Kind::Detonate
            | Kind::WeaponDemolish
            | Kind::AirStrike => return None,

            Kind::PlaceValid
            | Kind::PlaceInvalid
            | Kind::Scroll(_)
            | Kind::ScrollBlocked(_)
            | Kind::Pan
            | Kind::PanBlocked(_)
            | Kind::Minimap(_)
            | Kind::RepairMode(_)
            | Kind::SellMode(_)
            | Kind::TogglePower(_)
            | Kind::PlaceBeacon
            | Kind::SuperWeaponTarget(_)
            | Kind::AresAction(_)
            | Kind::SellUnit => return None,
        })
    }

    pub(crate) fn cursor(self, shrouded: bool, lead_moves_to_shroud: bool) -> CursorId {
        match self {

            Self::Move => CursorId::MinimapMove,

            Self::AttackMove => CursorId::MinimapAttack,
            Self::NoMove if shrouded && lead_moves_to_shroud => CursorId::MinimapMove,
            Self::NoMove => CursorId::MinimapNoMove,

            Self::Attack if shrouded => CursorId::MinimapMove,
            Self::Attack => CursorId::MinimapAttack,

            Self::Harvest | Self::Enter | Self::Sabotage if shrouded => CursorId::DefaultMini,
            Self::Harvest => CursorId::MinimapAttack,
            Self::Enter => CursorId::MinimapEnter,
            Self::Sabotage => CursorId::Demolish,

            Self::GuardArea => CursorId::MinimapGuardArea,
            Self::SuperWeapon(super_weapon) => super_weapon.cursor(),
            Self::Ares {
                main,
                shrouded: under_shroud,
            } => crate::app::input::ares_cursor::cursor_id(
                if shrouded { under_shroud } else { main },
                true,
            ),
            Self::AresSuperWeapon { cursor, .. } => {
                crate::app::input::ares_cursor::cursor_id(cursor, true)
            }

            Self::PlaceBeacon => CursorId::Beacon,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RadarSuperWeapon {

    Nuke,

    LightningStorm,

    ParaDrop,

    AmerParaDrop,

    PsychicDominator,

    SpyPlane,

    PsychicReveal,
}

impl RadarSuperWeapon {

    pub(crate) const fn action_name(self) -> &'static str {
        match self {
            Self::Nuke => "Nuke",
            Self::LightningStorm => "LightningStorm",
            Self::ParaDrop => "ParaDrop",
            Self::AmerParaDrop => "AmerParaDrop",
            Self::PsychicDominator => "PsychicDominator",
            Self::SpyPlane => "SpyPlane",
            Self::PsychicReveal => "PsychicReveal",
        }
    }

    const fn cursor(self) -> CursorId {
        match self {
            Self::Nuke => CursorId::NukeMini,
            Self::LightningStorm => CursorId::LightningStormMini,
            Self::ParaDrop | Self::AmerParaDrop => CursorId::ParadropMini,
            Self::PsychicDominator => CursorId::PsychicDominatorMini,
            Self::SpyPlane => CursorId::SpyPlaneMini,
            Self::PsychicReveal => CursorId::PsychicRevealMini,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Armed {
    Kept(RadarSuperWeapon),

    Dropped,

    Unlisted,
}

const fn armed_action(index: usize) -> Armed {
    match index {
        0 => Armed::Kept(RadarSuperWeapon::Nuke),
        2 => Armed::Kept(RadarSuperWeapon::LightningStorm),
        5 => Armed::Kept(RadarSuperWeapon::ParaDrop),
        6 => Armed::Kept(RadarSuperWeapon::AmerParaDrop),
        7 => Armed::Kept(RadarSuperWeapon::PsychicDominator),
        8 => Armed::Kept(RadarSuperWeapon::SpyPlane),
        11 => Armed::Kept(RadarSuperWeapon::PsychicReveal),
        1 | 9 => Armed::Dropped,
        _ => Armed::Unlisted,
    }
}

pub(crate) fn action(
    query: &ActionQuery<'_>,
    armed: Option<usize>,
    cell: (u16, u16),
    object: Option<HoverObject>,
) -> Option<RadarAction> {

    let ares_super_weapon = armed.and_then(|armed| {
        let vanilla = match armed_action(armed) {
            Armed::Kept(super_weapon) => Some(RadarAction::SuperWeapon(super_weapon)),
            Armed::Dropped | Armed::Unlisted => None,
        };
        crate::app::input::ares_cursor::radar_super_weapon(query, armed, cell, vanilla)
    });
    let action = match armed.map_or(Armed::Unlisted, armed_action) {
        _ if ares_super_weapon.is_some() => ares_super_weapon.flatten(),
        Armed::Kept(super_weapon) => Some(RadarAction::SuperWeapon(super_weapon)),
        Armed::Dropped => None,
        Armed::Unlisted if query.selected.is_empty() => None,
        Armed::Unlisted => {
            let (kind, overrides) = query.selection_action(cell, object);
            kind.and_then(|kind| {

                crate::app::input::ares_cursor::radar_action(
                    query,
                    kind,
                    &overrides,
                    RadarAction::kept(kind),
                )
            })
        }
    };

    if query.planning
        && query
            .sim
            .planning_selection_refusal(query.selected)
            .is_some()
    {
        return None;
    }
    action
}

pub(crate) fn with_minimap_beacon(
    native: Option<RadarAction>,
    enabled: bool,
    beacon_mode: bool,
    nothing_selected: bool,
    super_weapon_armed: bool,
) -> Option<RadarAction> {
    native.or(
        (enabled && beacon_mode && nothing_selected && !super_weapon_armed)
            .then_some(RadarAction::PlaceBeacon),
    )
}

pub(crate) fn minimap_beacon_armed(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> bool {
    persistence.options_profile.minimap_beacons
        && crate::app::input::beacon::mode_active(&match_state.match_presentation)
        && hover(platform, renderer, frontend, match_state, persistence)
            .is_some_and(|hover| hover.action == Some(RadarAction::PlaceBeacon))
}

struct Hover {
    target: NativeRadarInputTarget,
    action: Option<RadarAction>,

    shrouded: bool,
    lead_moves_to_shroud: bool,
}

fn hover(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> Option<Hover> {
    if !crate::app::presentation::sidebar_render::is_cursor_over_minimap(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
    ) {
        return None;
    }
    let target = crate::app::presentation::sidebar_render::minimap_input_target(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
    )?;
    if target.cell == (0, 0) {
        return None;
    }
    let sim = &match_state.sim_runtime.runtime()?.simulation;
    let owner = crate::app::input::commands::preferred_local_owner_name(match_state)?;
    let object = target
        .tracker_hit
        .and_then(|id| crate::app::input::entity_pick::hover_object_by_id(sim, id, &owner));
    let selected = crate::app::input::dispatch::selected_stable_ids_in_order(
        Some(sim),
        crate::app::state::active_rules(frontend, match_state),
        &match_state.input.selection_order,
        match_state.input.selection_order_pending,
    );
    let selected = crate::app::input::context_order::projected_order_selection(
        sim,
        crate::app::state::active_rules(frontend, match_state),
        &selected,
        object
            .and_then(crate::app::input::entity_pick::HoverObject::techno)
            .map(|target| target.stable_id),
    );

    let query = ActionQuery::new(frontend, match_state, sim, &selected, false);
    let armed = match_state
        .input
        .armed_super_weapon_type()
        .and_then(|section| {
            crate::app::state::active_rules(frontend, match_state)?.super_weapon_index(section)
        });
    let action = with_minimap_beacon(
        action(&query, armed, target.cell, object),
        persistence.options_profile.minimap_beacons,
        crate::app::input::beacon::mode_active(&match_state.match_presentation),
        selected.is_empty(),
        match_state.input.armed_super_weapon_type().is_some(),
    );
    Some(Hover {
        target,
        action,
        shrouded: query.cell_shrouded(target.cell),
        lead_moves_to_shroud: query.lead_moves_to_shroud(),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RadarCursor {

    Kept,

    Arrow,

    Mini(CursorId),
}

pub(crate) fn cursor(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> Option<RadarCursor> {
    use crate::app::presentation::sidebar_render as sidebar;
    if !sidebar::is_cursor_over_radar_gadget(platform, renderer, frontend, match_state, persistence)
    {
        return None;
    }
    Some(written_cursor(
        match_state.input.tactical_mouse.left_held(),
        sidebar::minimap_shown(&match_state.match_presentation),
        sidebar::is_cursor_over_minimap(platform, renderer, frontend, match_state, persistence),
        || {
            hover(platform, renderer, frontend, match_state, persistence).map(|hover| {
                hover.action.map_or(CursorId::DefaultMini, |action| {
                    action.cursor(hover.shrouded, hover.lead_moves_to_shroud)
                })
            })
        },
    ))
}

fn written_cursor(
    left_held: bool,
    online: bool,
    over_image: bool,
    pick: impl FnOnce() -> Option<CursorId>,
) -> RadarCursor {
    if left_held || !online {
        return RadarCursor::Kept;
    }
    if !over_image {
        return RadarCursor::Arrow;
    }
    pick().map_or(RadarCursor::Kept, RadarCursor::Mini)
}

pub(crate) fn begin_order_press(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
    button: MouseButton,
) -> bool {
    if !crate::app::presentation::sidebar_render::is_cursor_over_minimap(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
    ) {
        return false;
    }
    match_state.input.begin_minimap_press(button)
}

pub(crate) fn begin_context_press(
    platform: &PlatformState,
    renderer: &mut RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
) {
    if begin_order_press(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
        MouseButton::Left,
    ) && hover(platform, renderer, frontend, match_state, persistence)
        .is_none_or(|hover| hover.action.is_none())
    {
        centre_view_on_pick(platform, renderer, frontend, match_state, persistence);
    }
}

pub(crate) fn finish_order_press(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
    button: MouseButton,
) {
    if !match_state.input.finish_minimap_press(button) {
        return;
    }
    let Some(Hover {
        target,
        action: Some(action),
        ..
    }) = hover(platform, renderer, frontend, match_state, persistence)
    else {
        return;
    };

    if matches!(action, RadarAction::AresSuperWeapon { launch: false, .. }) {
        return;
    }
    let super_weapon = match action {
        RadarAction::SuperWeapon(super_weapon) => {
            Some(PlaceAction::Stock(super_weapon.action_name()))
        }
        RadarAction::AresSuperWeapon { .. } => Some(PlaceAction::Ares),
        _ => None,
    };
    crate::app::input::dispatch::band_box_left_up(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        sfx_player,
        persistence,
        LeftUp::Radar {
            target,
            super_weapon,
            beacon: action == RadarAction::PlaceBeacon,
        },
    );
}

pub(crate) fn centre_view_at_cursor(
    platform: &PlatformState,
    renderer: &mut RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
) {
    if crate::app::presentation::sidebar_render::is_cursor_over_minimap(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
    ) {
        centre_view_on_pick(platform, renderer, frontend, match_state, persistence);
    }
}

fn centre_view_on_pick(
    platform: &PlatformState,
    renderer: &mut RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
) {
    if crate::app::presentation::sidebar_render::minimap_input_target(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
    )
    .is_some_and(|target| target.cell == (0, 0))
    {
        return;
    }
    crate::app::presentation::sidebar_render::update_camera_from_minimap_cursor(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
    );

    renderer.native_z_seed.reset();
}

#[cfg(all(test, tests_app_input_d_z))]
#[path = "radar_tests.rs"]
mod tests;

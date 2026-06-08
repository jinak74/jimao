use crate::app::PlatformState;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::sim_host::SimWrite;
use crate::app::match_runtime::state::MatchState;
use crate::audio::sfx::SfxPlayer;
use crate::sim::intern::InternedId;
use crate::sim::world::Simulation;
use winit::event::MouseButton;
use winit::keyboard::KeyCode;

pub(crate) fn active(match_state: &crate::app::match_runtime::state::MatchState) -> bool {
    let _ = match_state;
    false
}

pub(crate) fn whole_map(match_state: &crate::app::match_runtime::state::MatchState) -> bool {
    active(match_state)
        && match_state
            .sim_runtime
            .runtime()
            .is_some_and(|runtime| runtime.simulation.session().watcher_observes())
}


pub(crate) fn key(
    platform: &PlatformState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    sfx_player: &mut Option<SfxPlayer>,
    code: KeyCode,
    pressed: bool,
    repeat: bool,
) -> bool {
    match code {
        KeyCode::Escape => {
            true
        }
        KeyCode::Tab => {
            if pressed && !repeat {
                follow_next(platform, frontend, match_state, sfx_player);
            }
            true
        }
        _ => false,
    }
}

pub(crate) fn mouse(
    platform: &PlatformState,
    renderer: &mut crate::app::renderer_state::RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    persistence: &crate::app::persistence::PersistenceState,
    button: MouseButton,
    pressed: bool,
) {
    let tactical = &mut match_state.input.tactical_mouse;
    tactical.record_physical_button(button, pressed);
    if !pressed {
        if button == MouseButton::Right {
            let _ = tactical.end_right_press();
        }
        return;
    }
    if crate::app::presentation::sidebar_render::is_cursor_over_minimap(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
    ) {
        if matches!(button, MouseButton::Left | MouseButton::Right) {
            crate::app::input::radar::centre_view_at_cursor(
                platform,
                renderer,
                frontend,
                match_state,
                persistence,
            );
        }
        return;
    }
    match button {
        MouseButton::Right
            if crate::app::input::camera::cursor_over_battlefield(
                platform,
                renderer,
                &frontend.screen,
                match_state,
                persistence,
            ) && match_state.input.tactical_mouse.press_may_arm() =>
        {
            let cursor = (match_state.input.cursor_x, match_state.input.cursor_y);
            match_state.input.tactical_mouse.begin_right_drag(cursor);
        }
        MouseButton::Middle => {
            crate::app::input::camera::middle_press_resets_view_distance(
                platform,
                renderer,
                &frontend.screen,
                match_state,
                persistence,
            );
        }
        _ => {}
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum View {

    Player(InternedId),

    Observer,
}

fn follow_next(
    platform: &PlatformState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    sfx_player: &mut Option<SfxPlayer>,
) {
    let Some(next) = match_state
        .sim_runtime
        .runtime()
        .and_then(|runtime| next_view(&runtime.simulation))
    else {
        return;
    };
    switch_view(platform, frontend, match_state, sfx_player, next);
}

pub(crate) fn begin_on_observers_view(
    platform: &PlatformState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    sfx_player: &mut Option<SfxPlayer>,
) {
    switch_view(platform, frontend, match_state, sfx_player, View::Observer);
    log::info!(
        "Watching from the observer's view: whole map {}",
        whole_map(match_state)
    );
}

fn switch_view(
    platform: &PlatformState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    sfx_player: &mut Option<SfxPlayer>,
    next: View,
) {
    let Some(runtime) = match_state.sim_runtime.write_sim(SimWrite::Presentation) else {
        return;
    };
    if !show(&mut runtime.simulation, next) {
        return;
    }

    match_state
        .match_presentation
        .sidebar_projection
        .model
        .reset_cameo_seed();
    match_state.refresh_relation_colors();
    show_sight(match_state);

    let available = crate::app::presentation::building_anim::local_has_radar(frontend, match_state);
    crate::app::presentation::building_anim::set_local_tactical_radar(
        match_state,
        sfx_player,
        available,
    );
    platform.window.request_redraw();
}

fn show_sight(match_state: &mut crate::app::match_runtime::state::MatchState) {
    match_state.sandbox_full_visibility = whole_map(match_state);
    let presentation = &mut match_state.match_presentation;
    if let Some(shroud) = presentation.shroud_buffer.as_mut() {
        shroud.mark_stale();
    }
    if let Some(minimap) = presentation.minimap.as_mut() {
        minimap.mark_stale();
    }
}

fn next_view(sim: &Simulation) -> Option<View> {
    let players: Vec<InternedId> = sim
        .houses()
        .in_order()
        .filter(|house| {
            house.is_human()
                && !house.is_defeated()
                && !sim.session().is_observer_house(house.name())
        })
        .map(|house| house.name())
        .collect();
    let session = sim.session();
    let first = players.first().map(|&owner| View::Player(owner));
    if session.watcher_observes() {
        return first;
    }
    let current = session.current_house();
    Some(
        match players.iter().position(|owner| Some(*owner) == current) {
            Some(at) => players
                .get(at + 1)
                .map_or(View::Observer, |&owner| View::Player(owner)),
            None => first.unwrap_or(View::Observer),
        },
    )
}

fn show(sim: &mut Simulation, view: View) -> bool {
    match view {
        View::Player(owner) => sim.follow_house(owner),
        View::Observer => sim.observe(),
    }
}

#[cfg(all(test, tests_app_match))]
mod tests {
    use super::*;
    use crate::app::presentation::observer_strip::observer_houses;
    use crate::sim::house_state::HouseState;
    use crate::sim::scenario_session::ScenarioGameMode;

    fn tab(sim: &mut Simulation) -> View {
        let view = next_view(sim).expect("Tab moves on");
        assert!(show(sim, view), "{view:?}");
        view
    }

    #[test]
    fn tab_shows_the_observers_sidebar_after_the_last_player() {
        let mut sim = Simulation::with_seed(1);
        let [ann, bob] = ["Ann", "Bob"].map(|name| {
            let id = sim.intern(name);
            sim.houses_mut_for_test()
                .register(HouseState::new(id, 0, None, true, 0, 10));
            id
        });
        let session = sim.session_mut_for_test();
        session.set_game_mode(ScenarioGameMode::Jol);
        session.set_current_house_for_test(Some(ann));
        sim.install_watcher();
        assert_eq!(tab(&mut sim), View::Player(bob));
        assert_eq!(observer_houses(&sim, bob), None);
        assert_eq!(tab(&mut sim), View::Observer);
        let listed: Vec<_> = observer_houses(&sim, bob)
            .expect("the observer's strip")
            .iter()
            .map(|house| house.house)
            .collect();
        assert_eq!(listed, [ann, bob]);
        assert_eq!(tab(&mut sim), View::Player(ann));
        assert_eq!(observer_houses(&sim, ann), None);
    }
}

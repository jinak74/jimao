use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::session::SessionMode;
use crate::app::match_runtime::state::MatchState;
use crate::sim::world::Simulation;
use crate::ui::shell::game_speed::{MAX_POSITION, SpeedContext};
use crate::ui::shell::in_game_options_state::InGameOptionsState;

pub(crate) fn on_open(frontend: &FrontendState, match_state: &mut MatchState) {
    let mode = match_state.session_mode();
    let world = match_state
        .sim_runtime
        .runtime()
        .map(|runtime| &runtime.simulation);
    init(
        &mut match_state.match_presentation.in_game_options,
        world,
        mode,
        frontend.campaign_speed_control,
    );
    if match_state.jol_match.is_some() {
        match_state.match_presentation.in_game_options.game_speed_hidden = true;
    }
}

fn init(
    options: &mut InGameOptionsState,
    world: Option<&Simulation>,
    mode: SessionMode,
    speed_control: bool,
) {
    let context = if matches!(mode, SessionMode::Lan | SessionMode::Jol) {
        SpeedContext::Network
    } else {
        SpeedContext::Offline
    };
    options.game_speed_hidden = game_speed_hidden(
        mode,
        world.is_some_and(|world| world.local_player_defeated()),
        speed_control,
    );
    options.speed_context = context;
    options.game_speed_fastest = MAX_POSITION as u32;
    crate::app::loading::transitions::mirror_world_speed(options, world);
}


fn game_speed_hidden(mode: SessionMode, local_defeated: bool, speed_control: bool) -> bool {
    (mode == SessionMode::Campaign && !speed_control) || local_defeated
}

#[cfg(all(test, tests_app_input_d_z))]
mod tests {
    use super::*;

    #[test]
    fn gamespeed_row_hides_in_campaign_and_after_local_defeat() {
        assert!(game_speed_hidden(SessionMode::Campaign, false, false));
        assert!(!game_speed_hidden(SessionMode::Campaign, false, true));
        assert!(game_speed_hidden(SessionMode::Campaign, true, true));
        for mode in [SessionMode::Skirmish, SessionMode::Lan, SessionMode::Jol] {
            assert!(!game_speed_hidden(mode, false, false), "{mode:?}");
            assert!(game_speed_hidden(mode, true, true), "{mode:?}");
        }
    }


    #[test]
    fn game_speed_opens_at_the_speed_another_player_set() {
        use crate::sim::command::{Command, CommandEnvelope};
        use crate::sim::house_state::HouseState;
        let mut world = Simulation::new();
        let local = world.intern("Local");
        let other = world.intern("Other");
        for (side, house) in [local, other].into_iter().enumerate() {
            world.houses_mut_for_test().register(HouseState::new(
                house,
                side as i32,
                None,
                true,
                0,
                10,
            ));
        }
        world
            .session_mut_for_test()
            .set_current_house_for_test(Some(local));
        world.session_mut_for_test().set_game_mode(SessionMode::Lan);
        world
            .session_mut_for_test()
            .game_options_mut_for_test()
            .game_speed = 4;

        let mut options = InGameOptionsState::default();
        crate::app::loading::transitions::mirror_world_speed(&mut options, Some(&world));

        world.queue_command(CommandEnvelope::new(
            other,
            1,
            Command::LiveGameSpeed { speed: 1 },
        ));
        let due = world.take_due_commands();
        world.advance_tick(&due, None, None, None, 33);
        assert_eq!(world.session().game_options().game_speed, 1);
        init(&mut options, Some(&world), SessionMode::Lan, false);
        assert_eq!(options.game_speed_position(), 5, "Faster, which Other set");
    }
}

use super::{MatchSession, SessionMode};

#[test]
fn process_start_is_campaign_with_no_participants() {
    let session = MatchSession::default();
    assert_eq!(session.shell_mode(), Some(SessionMode::Campaign));
    assert_eq!(session.local_player_name(), None);
}

#[test]
fn offline_skirmish_launch_pins_the_local_player_name() {
    let mut session = MatchSession::default();
    session.begin_offline(SessionMode::Skirmish, Some("Commander".to_owned()));
    assert_eq!(session.shell_mode(), Some(SessionMode::Skirmish));
    assert_eq!(session.local_player_name(), Some("Commander"));
}

#[test]
fn campaign_launch_replaces_an_outgoing_skirmish_table() {
    let mut session = MatchSession::default();
    session.begin_offline(SessionMode::Skirmish, Some("Commander".to_owned()));
    session.begin_offline(SessionMode::Campaign, None);
    assert_eq!(session.shell_mode(), Some(SessionMode::Campaign));
    assert_eq!(session.local_player_name(), None);
}

#[test]
fn saved_game_restore_hands_the_mode_to_the_restored_world() {
    let mut session = MatchSession::default();
    session.restore_from_save(SessionMode::Skirmish, Some("Saved"));
    assert_eq!(session.shell_mode(), None, "the restored world holds it");
    assert_eq!(session.local_player_name(), Some("Saved"));
    session.restore_from_save(SessionMode::Campaign, None);
    assert_eq!(session.shell_mode(), None);
    assert_eq!(session.local_player_name(), None);
}

#[test]
fn restoring_a_historical_lan_save_hands_the_mode_to_the_world() {
    let mut session = MatchSession::default();
    session.restore_from_save(SessionMode::Lan, Some("Saved"));
    assert_eq!(session.shell_mode(), None);
    assert_eq!(session.local_player_name(), Some("Saved"));
    session.retake_mode_from_world(SessionMode::Lan);
    assert_eq!(session.shell_mode(), Some(SessionMode::Lan));
}

#[test]
fn game_mode_has_one_holder_through_install_shell_writes_and_drop() {
    let mut session = MatchSession::default();
    session.begin_offline(SessionMode::Skirmish, Some("Commander".to_owned()));
    session.hand_mode_to_world(SessionMode::Skirmish);
    assert_eq!(session.shell_mode(), None);

    session.begin_replay(SessionMode::Lan, "Recorded".to_owned());
    assert_eq!(session.shell_mode(), Some(SessionMode::Lan));

    session.hand_mode_to_world(SessionMode::Lan);
    session.retake_mode_from_world(SessionMode::Lan);
    assert_eq!(session.shell_mode(), Some(SessionMode::Lan));
    session.retake_mode_from_world(SessionMode::Skirmish);
    assert_eq!(session.shell_mode(), Some(SessionMode::Lan));
}

#[test]
fn network_modes_route_queue_ai_to_the_multiplayer_body() {
    use crate::sim::world::CommandQueueRoute;
    for (mode, route) in [
        (SessionMode::Campaign, CommandQueueRoute::SinglePlayer),
        (SessionMode::Skirmish, CommandQueueRoute::SinglePlayer),
        (SessionMode::Lan, CommandQueueRoute::Multiplayer),
        (SessionMode::Jol, CommandQueueRoute::Multiplayer),
        (SessionMode::Other, CommandQueueRoute::SinglePlayer),
    ] {
        assert_eq!(
            mode.execution_topology().command_queue_route(),
            route,
            "{mode:?}"
        );
    }
}

#[test]
fn raw_game_mode_mapping_is_writer_proofed() {
    assert_eq!(SessionMode::from_game_mode(0), SessionMode::Campaign);
    assert_eq!(SessionMode::from_game_mode(3), SessionMode::Lan);
    assert_eq!(SessionMode::from_game_mode(4), SessionMode::Jol);
    assert_eq!(SessionMode::from_game_mode(5), SessionMode::Skirmish);
    for raw in [1, 2, -1, 99] {
        assert_eq!(SessionMode::from_game_mode(raw), SessionMode::Other);
    }
    assert!(SessionMode::Lan.is_network());
    assert!(SessionMode::Jol.is_network());
    assert!(!SessionMode::Campaign.is_network());
    assert!(!SessionMode::Skirmish.is_network());
    assert!(!SessionMode::Other.is_network());
}

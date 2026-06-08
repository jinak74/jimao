use std::collections::VecDeque;

use jimao_jol_protocol::{CtrlIn, MAX_CHAT_BYTES, PlayerId, RoomPhase, RoomState};

const VISIBLE_MESSAGES: usize = 6;

#[derive(Default)]
pub(super) struct RoomChat {
    lines: VecDeque<(String, String)>,
    pub(super) open: bool,
    pub(super) error: Option<String>,
}

impl RoomChat {
    pub(super) fn command(text: String) -> Option<CtrlIn> {
        valid(&text).then_some(CtrlIn::Chat { text })
    }

    pub(super) fn receive(&mut self, room: &RoomState, sender: PlayerId, text: String) -> bool {
        let Some(player) = room.players.iter().find(|player| player.id == sender) else {
            return false;
        };
        if room.phase != RoomPhase::Lobby || !valid(&text) {
            return false;
        }
        if self.lines.len() == VISIBLE_MESSAGES {
            self.lines.pop_front();
        }
        self.lines.push_back((player.name.clone(), text));
        true
    }

    pub(super) fn lines(&self) -> impl DoubleEndedIterator<Item = (&str, &str)> {
        self.lines
            .iter()
            .map(|(name, text)| (name.as_str(), text.as_str()))
    }
}

fn valid(text: &str) -> bool {
    text.len() <= MAX_CHAT_BYTES && !text.trim().is_empty() && !text.chars().any(char::is_control)
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn receives_only_current_members_and_bounds_retained_plain_text() {
        let room = RoomState {
            id: 1,
            host: 1,
            revision: 1,
            settings: jimao_jol_protocol::Settings {
                map: "Test.map".into(),
                slots: 2,
                tick_ms: 66,
                input_delay: 1,
                max_lead: 4,
                content: jimao_jol_protocol::Content {
                    simulation: [1; 32],
                    map: [2; 32],
                    effective_map: [3; 32],
                    terrain: [4; 32],
                    rules: 5,
                    team_ai: [6; 32],
                    extensions: [7; 32],
                },
                seed: 1,
            },
            players: vec![jimao_jol_protocol::Player {
                id: 1,
                seat: 0,
                name: "Peer".into(),
                ready: true,
            }],
            phase: RoomPhase::Lobby,
        };
        let mut chat = RoomChat::default();
        for index in 0..=VISIBLE_MESSAGES {
            assert!(chat.receive(&room, 1, index.to_string()));
        }
        assert_eq!(chat.lines().count(), VISIBLE_MESSAGES);
        assert_eq!(chat.lines().next(), Some(("Peer", "1")));
        assert!(!chat.receive(&room, 2, "unexpected".into()));
        assert!(!chat.receive(
            &RoomState {
                phase: RoomPhase::Playing,
                ..room
            },
            1,
            "in game".into()
        ));
    }

    #[test]
    fn submission_uses_utf8_byte_length_and_rejects_control_characters() {
        let exact = "가".repeat(170) + "ab";
        assert_eq!(exact.len(), MAX_CHAT_BYTES);
        assert_eq!(
            RoomChat::command(exact.clone()),
            Some(CtrlIn::Chat { text: exact })
        );
        for bad in ["가".repeat(171), "　 ".into(), "line\nbreak".into()] {
            assert!(RoomChat::command(bad).is_none());
        }
    }
}

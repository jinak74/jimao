use serde::{Serialize, de::DeserializeOwned};
use thiserror::Error;

pub const ALPN: &[u8] = b"jol/4";
pub const VERSION: u16 = 4;
pub const MAX_MESSAGE_BYTES: usize = 256 * 1024;

#[derive(Debug, Error)]
pub enum WireError {
    #[error("JOL message length {0} is out of range")]
    Length(usize),
    #[error("invalid JOL message: {0}")]
    Payload(#[from] serde_json::Error),
}

fn validate_length(length: usize) -> Result<usize, WireError> {
    if !(1..=MAX_MESSAGE_BYTES).contains(&length) {
        return Err(WireError::Length(length));
    }
    Ok(length)
}

pub fn checked_length(prefix: [u8; 4]) -> Result<usize, WireError> {
    validate_length(u32::from_be_bytes(prefix) as usize)
}

pub fn encode_payload<T: Serialize>(message: &T) -> Result<Vec<u8>, WireError> {
    let payload = serde_json::to_vec(message)?;
    validate_length(payload.len())?;
    Ok(payload)
}

pub fn decode_payload<T: DeserializeOwned>(payload: &[u8]) -> Result<T, WireError> {
    validate_length(payload.len())?;
    Ok(serde_json::from_slice(payload)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CtrlIn;

    #[test]
    fn validates_stream_length_before_allocation() {
        assert_eq!(checked_length(32_u32.to_be_bytes()).unwrap(), 32);
        assert!(matches!(checked_length([0; 4]), Err(WireError::Length(0))));
        assert!(checked_length(u32::MAX.to_be_bytes()).is_err());
    }

    #[test]
    fn content_requires_the_current_effective_resource_receipts() {
        let old_content = serde_json::json!({
            "simulation": vec![0; 32],
            "map": vec![1; 32],
            "rules": 2,
        });
        let payload = serde_json::to_vec(&old_content).unwrap();
        assert!(decode_payload::<crate::Content>(&payload).is_err());
    }

    #[test]
    fn start_gate_messages_carry_attempt_and_loaded_content() {
        use crate::{Content, GameIn, RoomPhase};

        let content = Content {
            simulation: [1; 32],
            map: [2; 32],
            effective_map: [3; 32],
            terrain: [4; 32],
            rules: 5,
            team_ai: [6; 32],
            extensions: [7; 32],
        };
        let proof = CtrlIn::StartPrepared {
            room: 2,
            revision: 3,
            attempt: 4,
            content: Some(content),
        };
        assert_eq!(
            decode_payload::<CtrlIn>(&encode_payload(&proof).unwrap()).unwrap(),
            proof
        );
        assert_eq!(
            decode_payload::<CtrlIn>(
                br#"{"message":"start_prepared","room":2,"revision":3,"attempt":4,"content":null}"#
            )
            .unwrap(),
            CtrlIn::StartPrepared {
                room: 2,
                revision: 3,
                attempt: 4,
                content: None
            },
        );
        let loaded = GameIn::Loaded { content };
        assert_eq!(
            decode_payload::<GameIn>(&encode_payload(&loaded).unwrap()).unwrap(),
            loaded
        );
        assert!(decode_payload::<GameIn>(br#"{"message":"loaded"}"#).is_err());
        assert_eq!(
            encode_payload(&RoomPhase::Preparing).unwrap(),
            br#""preparing""#
        );
        assert_eq!(VERSION, 4);
        assert_eq!(ALPN, b"jol/4");
    }

    #[test]
    fn control_codec_rejects_unknown_fields_on_structured_messages() {
        let hello = CtrlIn::Hello {
            version: VERSION,
            name: "Commander".into(),
        };
        assert_eq!(
            decode_payload::<CtrlIn>(&encode_payload(&hello).unwrap()).unwrap(),
            hello
        );
        assert!(
            decode_payload::<CtrlIn>(
                br#"{"message":"hello","version":3,"name":"Commander","trailing":0}"#
            )
            .is_err()
        );
    }
}

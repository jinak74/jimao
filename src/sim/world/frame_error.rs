#[derive(Debug, thiserror::Error)]
#[error(
    "simulation frame {tick} (native {binary_frame}) stopped in a synchronous receiver for entity {entity_id}: {cause}; prior world mutations remain and the frame did not commit"
)]
pub struct FrameAdvanceError {
    pub tick: u64,
    pub binary_frame: u32,
    pub entity_id: u64,
    pub cause: String,
}

impl FrameAdvanceError {
    pub(crate) fn new(tick: u64, binary_frame: u32, entity_id: u64, cause: String) -> Self {
        Self {
            tick,
            binary_frame,
            entity_id,
            cause,
        }
    }
}

pub(super) enum EmptyFrame {
    End,
    Skip,
}

pub(super) fn decoded_blocks<E>(
    text: &str,
    mut remaining: usize,
    empty_frame: EmptyFrame,
    decode: fn(&[u8], &mut [u8]) -> Result<usize, E>,
    check_size: fn(usize, usize) -> Result<(), E>,
) -> impl Iterator<Item = Result<Vec<u8>, E>> {
    let mut bytes = crate::util::base64::packed_section_bytes(text);
    let mut compressed = Vec::new();
    std::iter::from_fn(move || {
        let input_len = usize::from(u16::from_le_bytes([bytes.next()?, bytes.next()?]));
        let output_len = usize::from(u16::from_le_bytes([bytes.next()?, bytes.next()?]));
        if input_len == 0 && output_len == 0 {
            return match empty_frame {
                EmptyFrame::End => None,
                EmptyFrame::Skip => Some(Ok(Vec::new())),
            };
        }
        compressed.clear();
        compressed.extend(bytes.by_ref().take(input_len));
        if compressed.len() < input_len {
            return None;
        }
        Some(check_size(output_len, remaining).and_then(|()| {

            let mut decoded = vec![0; output_len];
            let written = decode(&compressed, &mut decoded)?;
            decoded.truncate(written.min(remaining));
            remaining -= decoded.len();
            Ok(decoded)
        }))
    })
    .fuse()
}

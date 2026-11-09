#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable
    )
)]

#[derive(Debug)]
pub enum LcwError {

    InputTruncated,

    InvalidBackRef { src_index: usize, dest_index: usize },

    OutputOverflow { needed: usize, capacity: usize },
}

impl std::fmt::Display for LcwError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LcwError::InputTruncated => write!(f, "LCW input data truncated"),
            LcwError::InvalidBackRef {
                src_index,
                dest_index,
            } => {
                write!(
                    f,
                    "LCW invalid back-ref: src={} dest={}",
                    src_index, dest_index
                )
            }
            LcwError::OutputOverflow { needed, capacity } => {
                write!(
                    f,
                    "LCW output overflow: need {} bytes, buffer is {}",
                    needed, capacity
                )
            }
        }
    }
}

impl std::error::Error for LcwError {}

pub fn lcw_decompress(src: &[u8], dest: &mut [u8]) -> Result<usize, LcwError> {
    let mut si: usize = 0;
    let mut di: usize = 0;

    loop {
        if si >= src.len() {
            return Ok(di);
        }
        let cmd: u8 = src[si];
        si += 1;

        if (cmd & 0x80) == 0 {

            if si >= src.len() {
                return Err(LcwError::InputTruncated);
            }
            let second: u8 = src[si];
            si += 1;

            let count: usize = (((cmd & 0x70) >> 4) + 3) as usize;
            let distance: usize = (((cmd & 0x0F) as usize) << 8) | second as usize;

            if distance > di {
                return Err(LcwError::InvalidBackRef {
                    src_index: di.wrapping_sub(distance),
                    dest_index: di,
                });
            }
            if di + count > dest.len() {
                return Err(LcwError::OutputOverflow {
                    needed: di + count,
                    capacity: dest.len(),
                });
            }

            copy_forward(dest, di - distance, di, count);
            di += count;
        } else if (cmd & 0x40) == 0 {

            let count: usize = (cmd & 0x3F) as usize;
            if count == 0 {
                return Ok(di);
            }
            if si + count > src.len() {
                return Err(LcwError::InputTruncated);
            }
            if di + count > dest.len() {
                return Err(LcwError::OutputOverflow {
                    needed: di + count,
                    capacity: dest.len(),
                });
            }
            dest[di..di + count].copy_from_slice(&src[si..si + count]);
            si += count;
            di += count;
        } else {

            let lower6: u8 = cmd & 0x3F;

            if lower6 == 0x3E {

                if si + 3 > src.len() {
                    return Err(LcwError::InputTruncated);
                }
                let count: usize = u16::from_le_bytes([src[si], src[si + 1]]) as usize;
                let value: u8 = src[si + 2];
                si += 3;

                if di + count > dest.len() {
                    return Err(LcwError::OutputOverflow {
                        needed: di + count,
                        capacity: dest.len(),
                    });
                }
                dest[di..di + count].fill(value);
                di += count;
            } else if lower6 == 0x3F {

                if si + 4 > src.len() {
                    return Err(LcwError::InputTruncated);
                }
                let count: usize = u16::from_le_bytes([src[si], src[si + 1]]) as usize;
                let abs_pos: usize = u16::from_le_bytes([src[si + 2], src[si + 3]]) as usize;
                si += 4;

                if abs_pos >= di {
                    return Err(LcwError::InvalidBackRef {
                        src_index: abs_pos,
                        dest_index: di,
                    });
                }
                if di + count > dest.len() {
                    return Err(LcwError::OutputOverflow {
                        needed: di + count,
                        capacity: dest.len(),
                    });
                }
                copy_forward(dest, abs_pos, di, count);
                di += count;
            } else {

                let count: usize = lower6 as usize + 3;
                if si + 2 > src.len() {
                    return Err(LcwError::InputTruncated);
                }
                let abs_pos: usize = u16::from_le_bytes([src[si], src[si + 1]]) as usize;
                si += 2;

                if abs_pos >= di {
                    return Err(LcwError::InvalidBackRef {
                        src_index: abs_pos,
                        dest_index: di,
                    });
                }
                if di + count > dest.len() {
                    return Err(LcwError::OutputOverflow {
                        needed: di + count,
                        capacity: dest.len(),
                    });
                }
                copy_forward(dest, abs_pos, di, count);
                di += count;
            }
        }
    }
}

fn copy_forward(dest: &mut [u8], src_idx: usize, dest_idx: usize, count: usize) {
    if count == 0 || src_idx >= dest_idx {
        return;
    }
    let distance = dest_idx - src_idx;
    if distance == 1 {
        let value = dest[src_idx];
        dest[dest_idx..dest_idx + count].fill(value);
        return;
    }
    if src_idx + count <= dest_idx {
        dest.copy_within(src_idx..src_idx + count, dest_idx);
        return;
    }
    let mut done = 0;
    while done < count {
        let n = distance.min(count - done);
        let from = src_idx + done;
        dest.copy_within(from..from + n, dest_idx + done);
        done += n;
    }
}

pub fn decompress_chunks(data: &[u8], maximum_output: usize) -> Result<Vec<u8>, LcwError> {
    let mut result: Vec<u8> = Vec::new();
    let mut offset: usize = 0;

    while offset + 4 <= data.len() {
        let src_len: usize = u16::from_le_bytes([data[offset], data[offset + 1]]) as usize;
        let dst_len: usize = u16::from_le_bytes([data[offset + 2], data[offset + 3]]) as usize;
        offset += 4;

        if offset + src_len > data.len() {
            return Err(LcwError::InputTruncated);
        }

        let start = result.len();
        let end = start
            .checked_add(dst_len)
            .filter(|&end| end <= maximum_output)
            .ok_or(LcwError::OutputOverflow {
                needed: start.saturating_add(dst_len),
                capacity: maximum_output,
            })?;
        result
            .try_reserve_exact(dst_len)
            .map_err(|_| LcwError::OutputOverflow {
                needed: end,
                capacity: result.capacity(),
            })?;
        result.resize(end, 0);
        let written = lcw_decompress(&data[offset..offset + src_len], &mut result[start..end])?;
        result.truncate(start + written);
        offset += src_len;
    }

    Ok(result)
}

pub fn compress_chunks(data: &[u8], block_size: usize) -> Vec<u8> {
    let mut out = Vec::new();
    for block in data.chunks(block_size.clamp(1, 0xFFFF)) {
        let stream = fill_and_literal_stream(block);
        out.extend_from_slice(&(stream.len() as u16).to_le_bytes());
        out.extend_from_slice(&(block.len() as u16).to_le_bytes());
        out.extend_from_slice(&stream);
    }
    out
}

fn same_byte_run(block: &[u8], at: usize) -> usize {
    let value = block[at];
    let splat = u64::from_ne_bytes([value; 8]);
    let mut run = 1usize;
    while let Some(word) = block
        .get(at + run..)
        .and_then(|rest| rest.first_chunk::<8>())
    {
        if u64::from_ne_bytes(*word) != splat {
            break;
        }
        run += 8;
    }
    while block.get(at + run).is_some_and(|&byte| byte == value) {
        run += 1;
    }
    run
}

fn fill_and_literal_stream(block: &[u8]) -> Vec<u8> {
    const MIN_FILL: usize = 4;
    let mut out = Vec::with_capacity(block.len() / 8 + 16);
    let mut literal_start = 0;
    let mut at = 0;
    let flush = |out: &mut Vec<u8>, literals: &[u8]| {
        for run in literals.chunks(0x3F) {
            out.push(0x80 | run.len() as u8);
            out.extend_from_slice(run);
        }
    };
    while at < block.len() {
        let value = block[at];
        let run = same_byte_run(block, at);
        if run >= MIN_FILL {
            flush(&mut out, &block[literal_start..at]);
            out.push(0xFE);
            out.extend_from_slice(&(run as u16).to_le_bytes());
            out.push(value);
            at += run;
            literal_start = at;
        } else {
            at += run;
        }
    }
    flush(&mut out, &block[literal_start..]);
    out.push(0x80);
    out
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    #[test]
    fn test_literal_copy() {

        let src: &[u8] = &[0x83, 0xAA, 0xBB, 0xCC, 0x80];
        let mut dest: [u8; 16] = [0; 16];
        let n: usize = lcw_decompress(src, &mut dest).unwrap();
        assert_eq!(n, 3);
        assert_eq!(&dest[..3], &[0xAA, 0xBB, 0xCC]);
    }

    #[test]
    fn test_rle_fill() {

        let src: &[u8] = &[0xFE, 0x05, 0x00, 0x42, 0x80];
        let mut dest: [u8; 16] = [0; 16];
        let n: usize = lcw_decompress(src, &mut dest).unwrap();
        assert_eq!(n, 5);
        assert_eq!(&dest[..5], &[0x42, 0x42, 0x42, 0x42, 0x42]);
    }

    #[test]
    fn test_relative_backref() {

        let src: &[u8] = &[0x84, 10, 20, 30, 40, 0x00, 0x04, 0x80];
        let mut dest: [u8; 16] = [0; 16];
        let n: usize = lcw_decompress(src, &mut dest).unwrap();
        assert_eq!(n, 7);
        assert_eq!(&dest[..7], &[10, 20, 30, 40, 10, 20, 30]);
    }

    #[test]
    fn test_rle_via_distance_one() {

        let src: &[u8] = &[0x81, 0xFF, 0x20, 0x01, 0x80];
        let mut dest: [u8; 16] = [0; 16];
        let n: usize = lcw_decompress(src, &mut dest).unwrap();
        assert_eq!(n, 6);
        assert_eq!(&dest[..6], &[0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
    }

    #[test]
    fn test_chunk_decompression() {

        let lcw_data: &[u8] = &[0x83, 0xAA, 0xBB, 0xCC, 0x80];
        let mut chunk: Vec<u8> = Vec::new();
        chunk.extend_from_slice(&5u16.to_le_bytes());
        chunk.extend_from_slice(&3u16.to_le_bytes());
        chunk.extend_from_slice(lcw_data);

        let result: Vec<u8> = decompress_chunks(&chunk, 3).unwrap();
        assert_eq!(result, vec![0xAA, 0xBB, 0xCC]);
    }
}

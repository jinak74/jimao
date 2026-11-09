#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable
    )
)]

use std::fmt;

#[derive(Debug)]
pub enum LzoError {
    InputTruncated,
    OutputOverflow,
    InvalidBackRef { distance: usize, output_pos: usize },
}

impl fmt::Display for LzoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LzoError::InputTruncated => write!(f, "LZO: input truncated"),
            LzoError::OutputOverflow => write!(f, "LZO: output buffer overflow"),
            LzoError::InvalidBackRef {
                distance,
                output_pos,
            } => {
                write!(
                    f,
                    "LZO: back-reference distance {} at output pos {}",
                    distance, output_pos
                )
            }
        }
    }
}

impl std::error::Error for LzoError {}

pub fn lzo1x_decompress(src: &[u8], dst: &mut [u8]) -> Result<usize, LzoError> {
    let mut ip: usize = 0;
    let mut op: usize = 0;

    if src.is_empty() {
        return Ok(0);
    }

    let mut cmd: u8 = read_byte(src, &mut ip)?;
    let mut state: usize;

    if cmd > 17 {

        let count: usize = (cmd - 17) as usize;
        copy_literals(src, &mut ip, dst, &mut op, count)?;
        if count < 4 {
            state = count;
            cmd = read_byte(src, &mut ip)?;

        } else {

            state = 4;
            cmd = read_byte(src, &mut ip)?;
            if cmd < 16 {

                let dist: usize =
                    ((cmd >> 2) as usize) + ((read_byte(src, &mut ip)? as usize) << 2) + 2049;
                copy_match(dst, op, dist, 3)?;
                op += 3;
                state = (cmd & 3) as usize;
                if state > 0 {
                    copy_literals(src, &mut ip, dst, &mut op, state)?;
                }
                cmd = read_byte(src, &mut ip)?;

            }

        }
    } else {
        state = 0;

    }

    loop {
        if cmd < 16 {
            if state == 0 {

                let mut length: usize = cmd as usize;
                if length == 0 {
                    length = 15;
                    length += read_vle(src, &mut ip)?;
                }
                length += 3;
                copy_literals(src, &mut ip, dst, &mut op, length)?;

                cmd = read_byte(src, &mut ip)?;
                if cmd < 16 {
                    let dist: usize =
                        ((cmd >> 2) as usize) + ((read_byte(src, &mut ip)? as usize) << 2) + 2049;
                    copy_match(dst, op, dist, 3)?;
                    op += 3;
                    state = (cmd & 3) as usize;
                    if state > 0 {
                        copy_literals(src, &mut ip, dst, &mut op, state)?;
                    }
                    cmd = read_byte(src, &mut ip)?;
                    continue;
                }

            } else {

                let dist: usize =
                    ((cmd >> 2) as usize) + ((read_byte(src, &mut ip)? as usize) << 2) + 1;
                copy_match(dst, op, dist, 2)?;
                op += 2;
                state = (cmd & 3) as usize;
                if state > 0 {
                    copy_literals(src, &mut ip, dst, &mut op, state)?;
                }
                cmd = read_byte(src, &mut ip)?;
                continue;
            }
        }

        let (match_len, dist): (usize, usize);

        if cmd >= 64 {

            let len_part: usize = (cmd >> 5) as usize;
            let dist_lo: usize = ((cmd >> 2) & 7) as usize;
            let dist_hi: usize = read_byte(src, &mut ip)? as usize;
            dist = (dist_hi << 3) + dist_lo + 1;
            match_len = len_part + 1;
        } else if cmd >= 32 {

            let mut length: usize = (cmd & 31) as usize;
            if length == 0 {
                length = 31;
                length += read_vle(src, &mut ip)?;
            }
            match_len = length + 2;
            let word: u16 = read_u16_le_lzo(src, &mut ip)?;
            dist = ((word >> 2) as usize) + 1;
            state = (word & 3) as usize;
            copy_match(dst, op, dist, match_len)?;
            op += match_len;
            if state > 0 {
                copy_literals(src, &mut ip, dst, &mut op, state)?;
            }
            cmd = read_byte(src, &mut ip)?;
            continue;
        } else {

            let mut length: usize = (cmd & 7) as usize;
            if length == 0 {
                length = 7;
                length += read_vle(src, &mut ip)?;
            }
            match_len = length + 2;
            let high_dist: usize = ((cmd as usize) & 8) << 11;
            let word: u16 = read_u16_le_lzo(src, &mut ip)?;
            let low_dist: usize = (word >> 2) as usize;

            if high_dist == 0 && low_dist == 0 {
                return Ok(op);
            }
            dist = high_dist + low_dist + 16384;
            state = (word & 3) as usize;
            copy_match(dst, op, dist, match_len)?;
            op += match_len;
            if state > 0 {
                copy_literals(src, &mut ip, dst, &mut op, state)?;
            }
            cmd = read_byte(src, &mut ip)?;
            continue;
        }

        state = (cmd & 3) as usize;
        copy_match(dst, op, dist, match_len)?;
        op += match_len;
        if state > 0 {
            copy_literals(src, &mut ip, dst, &mut op, state)?;
        }
        cmd = read_byte(src, &mut ip)?;
    }
}

pub fn decompress_chunks(data: &[u8], maximum_output: usize) -> Result<Vec<u8>, LzoError> {
    let mut output: Vec<u8> = Vec::new();
    let mut pos: usize = 0;

    while pos + 4 <= data.len() {
        let src_len: usize = u16::from_le_bytes([data[pos], data[pos + 1]]) as usize;
        let dst_len: usize = u16::from_le_bytes([data[pos + 2], data[pos + 3]]) as usize;
        pos += 4;

        if src_len == 0 && dst_len == 0 {
            break;
        }
        if pos + src_len > data.len() {
            return Err(LzoError::InputTruncated);
        }

        let start = output.len();
        let end = start
            .checked_add(dst_len)
            .filter(|&end| end <= maximum_output)
            .ok_or(LzoError::OutputOverflow)?;
        output
            .try_reserve_exact(dst_len)
            .map_err(|_| LzoError::OutputOverflow)?;
        output.resize(end, 0);
        let written = lzo1x_decompress(&data[pos..pos + src_len], &mut output[start..end])?;
        output.truncate(start + written);
        pos += src_len;
    }

    Ok(output)
}

pub fn compress_chunks(data: &[u8], block_size: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() / 2 + 16);

    for block in data.chunks(block_size.clamp(1, 0xFE00)) {
        let mut stream = lzo1x_stream(block, true);
        if stream.len() > block.len() {
            let literal = lzo1x_stream(block, false);
            if literal.len() < stream.len() {
                stream = literal;
            }
        }
        out.extend_from_slice(&(stream.len() as u16).to_le_bytes());
        out.extend_from_slice(&(block.len() as u16).to_le_bytes());
        out.extend_from_slice(&stream);
    }
    out
}

fn matching_words(block: &[u8], left: usize, right: usize) -> usize {
    let mut length = 0usize;
    while let (Some(ahead), Some(here)) = (
        block
            .get(left + length..)
            .and_then(|bytes| bytes.first_chunk::<8>()),
        block
            .get(right + length..)
            .and_then(|bytes| bytes.first_chunk::<8>()),
    ) {
        if ahead != here {
            break;
        }
        length += 8;
    }
    length
}

fn write_vle(out: &mut Vec<u8>, mut extra: usize) {
    while extra > 255 {
        out.push(0);
        extra -= 255;
    }
    out.push(extra as u8);
}

fn lzo1x_stream(block: &[u8], search_matches: bool) -> Vec<u8> {
    const HASH_BITS: u32 = 13;
    const MIN_MATCH: usize = 3;
    const MAX_DISTANCE: usize = 16384;
    let hash = |at: usize| {
        let group =
            u32::from(block[at]) | u32::from(block[at + 1]) << 8 | u32::from(block[at + 2]) << 16;
        (group.wrapping_mul(0x9E37_79B1) >> (32 - HASH_BITS)) as usize
    };
    let mut seen = vec![usize::MAX; 1 << HASH_BITS];
    let mut out = Vec::with_capacity(block.len() / 2 + 16);

    let mut state_at: Option<usize> = None;
    let mut literals_from = 0;
    let mut at = 0;

    let write_literals = |out: &mut Vec<u8>, state_at: &mut Option<usize>, run: &[u8]| {
        let count = run.len();
        if count == 0 {
            return;
        }
        match *state_at {
            Some(state) if count <= 3 => out[state] |= count as u8,
            _ if out.is_empty() && count <= 238 => out.push(17 + count as u8),
            _ if out.is_empty() || count > 18 => {
                out.push(0);
                write_vle(out, count - 18);
            }
            _ => out.push((count - 3) as u8),
        }
        out.extend_from_slice(run);
        *state_at = None;
    };

    while search_matches && at + MIN_MATCH <= block.len() {
        let slot = hash(at);
        let candidate = seen[slot];
        seen[slot] = at;
        let matches = candidate != usize::MAX
            && at - candidate <= MAX_DISTANCE
            && block[candidate..candidate + MIN_MATCH] == block[at..at + MIN_MATCH];
        if !matches {
            at += 1;
            continue;
        }
        let distance = at - candidate;
        let mut length = MIN_MATCH + matching_words(block, candidate + MIN_MATCH, at + MIN_MATCH);
        while at + length < block.len() && block[candidate + length] == block[at + length] {
            length += 1;
        }
        write_literals(&mut out, &mut state_at, &block[literals_from..at]);
        if length <= 8 && distance <= 2048 {

            state_at = Some(out.len());
            out.push(((length - 1) as u8) << 5 | (((distance - 1) & 7) as u8) << 2);
            out.push(((distance - 1) >> 3) as u8);
        } else {

            if length - 2 <= 31 {
                out.push(32 | (length - 2) as u8);
            } else {
                out.push(32);
                write_vle(&mut out, length - 2 - 31);
            }
            let word = ((distance - 1) << 2) as u16;
            state_at = Some(out.len());
            out.extend_from_slice(&word.to_le_bytes());
        }

        for covered in at + 1..(at + length).min(block.len().saturating_sub(MIN_MATCH - 1)) {
            seen[hash(covered)] = covered;
        }
        at += length;
        literals_from = at;
    }
    write_literals(&mut out, &mut state_at, &block[literals_from..]);
    out.extend_from_slice(&[0x11, 0x00, 0x00]);
    out
}

fn read_byte(src: &[u8], pos: &mut usize) -> Result<u8, LzoError> {
    if *pos >= src.len() {
        return Err(LzoError::InputTruncated);
    }
    let b: u8 = src[*pos];
    *pos += 1;
    Ok(b)
}

fn read_u16_le_lzo(src: &[u8], pos: &mut usize) -> Result<u16, LzoError> {
    if *pos + 2 > src.len() {
        return Err(LzoError::InputTruncated);
    }
    let val: u16 = u16::from_le_bytes([src[*pos], src[*pos + 1]]);
    *pos += 2;
    Ok(val)
}

fn read_vle(src: &[u8], pos: &mut usize) -> Result<usize, LzoError> {
    let mut extra: usize = 0;
    loop {
        let b: u8 = read_byte(src, pos)?;
        if b != 0 {
            return Ok(extra + b as usize);
        }
        extra += 255;
    }
}

fn copy_literals(
    src: &[u8],
    ip: &mut usize,
    dst: &mut [u8],
    op: &mut usize,
    count: usize,
) -> Result<(), LzoError> {
    if *ip + count > src.len() {
        return Err(LzoError::InputTruncated);
    }
    if *op + count > dst.len() {
        return Err(LzoError::OutputOverflow);
    }
    dst[*op..*op + count].copy_from_slice(&src[*ip..*ip + count]);
    *ip += count;
    *op += count;
    Ok(())
}

fn copy_match(dst: &mut [u8], op: usize, distance: usize, count: usize) -> Result<(), LzoError> {
    if distance > op {
        return Err(LzoError::InvalidBackRef {
            distance,
            output_pos: op,
        });
    }
    if op + count > dst.len() {
        return Err(LzoError::OutputOverflow);
    }
    copy_forward(dst, op - distance, op, count);
    Ok(())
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

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    #[test]
    fn test_literal_only_stream() {

        let input: Vec<u8> = vec![
            17 + 5,
            b'H',
            b'e',
            b'l',
            b'l',
            b'o',
            0x11,
            0x00,
            0x00,
        ];
        let mut output: [u8; 64] = [0u8; 64];
        let written: usize = lzo1x_decompress(&input, &mut output).expect("Should decompress");
        assert_eq!(written, 5);
        assert_eq!(&output[..5], b"Hello");
    }

    #[test]
    fn written_chunks_decode_back_at_every_run_length_encoding() {
        for len in [
            1, 2, 3, 4, 18, 19, 238, 239, 255, 529, 0x2000, 0x2001, 20_000,
        ] {
            let data: Vec<u8> = (0..len).map(|i| (i * 7 + i / 3) as u8).collect();
            let chunks = compress_chunks(&data, 0x2000);
            assert_eq!(
                decompress_chunks(&chunks, data.len()).expect("decodes"),
                data,
                "{len}"
            );

            let uncompressed = u16::from_le_bytes([chunks[2], chunks[3]]) as usize;
            assert_eq!(uncompressed, len.min(0x2000));
        }
        assert!(compress_chunks(&[], 0x2000).is_empty());
    }

    #[test]
    fn written_chunks_shrink_repeating_data_and_decode_back() {

        let records: Vec<u8> = (0..3000u16)
            .flat_map(|cell| {
                let [x, y] = cell.to_le_bytes();
                [x, y, 30, 0, 12, 0, 0, 0, (cell % 3) as u8, 2, 0]
            })
            .collect();
        let run = vec![0x5Au8; 20_000];
        let stitched: Vec<u8> = (0..4000usize)
            .flat_map(|i| {
                let gap = i % 4;
                let mut piece = b"ABCDEFGH".to_vec();
                piece.extend(std::iter::repeat_n((i * 31) as u8, gap));
                piece
            })
            .collect();
        let early = b"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaab".to_vec();
        for (name, data, shrinks_to) in [
            ("records", &records, 2),
            ("run", &run, 100),
            ("stitched", &stitched, 2),
            ("early", &early, 2),
        ] {
            let chunks = compress_chunks(data, 0x2000);
            assert_eq!(
                &decompress_chunks(&chunks, data.len()).expect("decodes"),
                data,
                "{name}"
            );
            assert!(
                chunks.len() * shrinks_to < data.len(),
                "{name}: {} bytes from {}",
                chunks.len(),
                data.len()
            );
        }
    }

    #[test]
    fn a_block_of_costly_matches_still_fits_its_frame() {
        let mut state = 0x2545_F491u32;
        let mut noise = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as u8
        };
        let mut data: Vec<u8> = (0..4096).map(|_| noise()).collect();
        while data.len() < 0xFE00 {
            let from = data.len() - 2100;
            data.extend_from_within(from..from + 3);
            data.extend((0..4).map(|_| noise()));
        }
        data.truncate(0xFE00);
        let chunks = compress_chunks(&data, 0xFE00);
        assert_eq!(decompress_chunks(&chunks, data.len()).ok(), Some(data));
    }

    #[test]
    fn test_chunk_wrapper() {

        let lzo_data: Vec<u8> = vec![17 + 3, b'A', b'B', b'C', 0x11, 0x00, 0x00];
        let mut chunks: Vec<u8> = Vec::new();
        let src_len: u16 = lzo_data.len() as u16;
        let dst_len: u16 = 3;
        chunks.extend_from_slice(&src_len.to_le_bytes());
        chunks.extend_from_slice(&dst_len.to_le_bytes());
        chunks.extend_from_slice(&lzo_data);

        let result: Vec<u8> = decompress_chunks(&chunks, 3).expect("Should decompress chunks");
        assert_eq!(result, b"ABC");
    }
}

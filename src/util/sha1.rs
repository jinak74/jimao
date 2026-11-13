pub fn sha1_bytes(bytes: &[u8]) -> [u8; 20] {
    let mut state: [u32; 5] = [
        0x6745_2301,
        0xefcd_ab89,
        0x98ba_dcfe,
        0x1032_5476,
        0xc3d2_e1f0,
    ];
    let (blocks, tail) = bytes.as_chunks::<64>();
    for block in blocks {
        compress(&mut state, block);
    }

    let mut final_block = [0; 64];
    final_block[..tail.len()].copy_from_slice(tail);
    final_block[tail.len()] = 0x80;
    if tail.len() >= 56 {
        compress(&mut state, &final_block);
        final_block.fill(0);
    }
    let bit_length = (bytes.len() as u64).wrapping_mul(8);
    final_block[56..].copy_from_slice(&bit_length.to_be_bytes());
    compress(&mut state, &final_block);

    let mut digest = [0_u8; 20];
    for (chunk, word) in digest.chunks_exact_mut(4).zip(state) {
        chunk.copy_from_slice(&word.to_be_bytes());
    }
    digest
}

fn compress(state: &mut [u32; 5], block: &[u8; 64]) {
    let mut words = [0_u32; 80];
    for (word, chunk) in words.iter_mut().zip(block.as_chunks::<4>().0) {
        *word = u32::from_be_bytes(*chunk);
    }
    for index in 16..80 {
        words[index] =
            (words[index - 3] ^ words[index - 8] ^ words[index - 14] ^ words[index - 16])
                .rotate_left(1);
    }
    fn step(
        a: u32,
        b: u32,
        c: u32,
        d: u32,
        e: u32,
        f: u32,
        k: u32,
        word: u32,
    ) -> (u32, u32, u32, u32, u32) {
        let temp = a
            .rotate_left(5)
            .wrapping_add(f)
            .wrapping_add(e)
            .wrapping_add(k)
            .wrapping_add(word);
        (temp, a, b.rotate_left(30), c, d)
    }
    let [mut a, mut b, mut c, mut d, mut e] = *state;
    for &word in &words[..20] {
        (a, b, c, d, e) = step(a, b, c, d, e, (b & c) | (!b & d), 0x5a82_7999, word);
    }
    for &word in &words[20..40] {
        (a, b, c, d, e) = step(a, b, c, d, e, b ^ c ^ d, 0x6ed9_eba1, word);
    }
    for &word in &words[40..60] {
        (a, b, c, d, e) = step(a, b, c, d, e, (b & c) | (b & d) | (c & d), 0x8f1b_bcdc, word);
    }
    for &word in &words[60..] {
        (a, b, c, d, e) = step(a, b, c, d, e, b ^ c ^ d, 0xca62_c1d6, word);
    }
    for (slot, value) in state.iter_mut().zip([a, b, c, d, e]) {
        *slot = slot.wrapping_add(value);
    }
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::sha1_bytes;

    fn hex(digest: [u8; 20]) -> String {
        digest.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    #[test]
    fn sha1_matches_known_vectors() {
        assert_eq!(
            hex(sha1_bytes(b"")),
            "da39a3ee5e6b4b0d3255bfef95601890afd80709"
        );
        assert_eq!(
            hex(sha1_bytes(b"abc")),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            hex(sha1_bytes(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
        assert_eq!(
            hex(sha1_bytes(b"The quick brown fox jumps over the lazy dog")),
            "2fd4e1c67a2d28fced849ee1bb76e7391b93eb12"
        );
    }

    #[test]
    fn sha1_matches_the_long_known_vector() {

        let digest = sha1_bytes(&vec![b'a'; 1_000_000]);
        assert_eq!(hex(digest), "34aa973cd4c4daa4f61eeb2bdbad27316534016f");
    }

    #[test]
    fn sha1_holds_across_every_block_boundary() {

        for (length, expected) in [
            (1_usize, "11f6ad8ec52a2984abaafd7c3b516503785c2072"),
            (54, "31045e7bb077ff8d188a776b196b980388735dbb"),
            (55, "cef734ba81a024479e09eb5a75b6ddae62e6abf1"),
            (56, "901305367c259952f4e7af8323f480d59f81335b"),
            (57, "025ecbd5d70f8fb3c5457cd96bab13fda305dc59"),
            (63, "0ddc4e0cccd9a12850deb5abb0853a4425559fec"),
            (64, "bb2fa3ee7afb9f54c6dfb5d021f14b1ffe40c163"),
            (65, "78c741ddc482e4cdf8c474a0876347a0905b6233"),
            (119, "4300320394f7ee239bcdce7d3b8bcee173a0cd5c"),
            (120, "ceb2821639c4b6dcb10bce0e522ca2e608ce056d"),
            (128, "150fa3fbdc899bd0b8f95a9fb6027f564d953762"),
        ] {
            let digest = sha1_bytes(&vec![b'x'; length]);
            assert_eq!(hex(digest), expected, "length {length}");
        }
    }
}

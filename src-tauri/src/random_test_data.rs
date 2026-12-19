//! Random data for the tests of what reads other people's data. A test that fails
//! prints the seed; put it in `PARROT_TEST_SEED` to see the same data again.

#[derive(Debug)]
pub struct Random {
    /// Only for the message of a failed test.
    #[allow(dead_code)]
    seed: u64,
    state: u64,
}

impl Random {
    pub fn new() -> Self {
        let seed = match std::env::var("PARROT_TEST_SEED") {
            Ok(seed) => seed.parse().expect("PARROT_TEST_SEED is a number"),
            Err(_) => std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(1, |now| now.as_nanos() as u64),
        };
        Self { seed, state: seed }
    }

    /// SplitMix64.
    fn next(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit.max(1) as u64) as usize
    }

    pub fn bytes(&mut self, longest: usize) -> Vec<u8> {
        (0..self.below(longest + 1))
            .map(|_| self.next() as u8)
            .collect()
    }

    /// Text with many of the characters that are treated in a special way.
    pub fn text(&mut self, longest: usize) -> String {
        const SPECIAL: &[char] = &[
            '<',
            '>',
            '/',
            '\u{1b}',
            '\0',
            '\r',
            '\n',
            '\t',
            '\u{7f}',
            '\u{9b}',
            '\u{200b}',
            '\u{202e}',
            '\u{2066}',
            '\u{feff}',
            '\u{e0041}',
            ' ',
            'a',
            'я',
            '🦜',
        ];
        (0..self.below(longest + 1))
            .map(|_| match self.below(4) {
                0 => char::from_u32(self.below(0x11_0000) as u32).unwrap_or('?'),
                _ => SPECIAL[self.below(SPECIAL.len())],
            })
            .collect()
    }

    /// `good` with a few bytes changed, cut out or put in.
    pub fn damage(&mut self, good: &[u8]) -> Vec<u8> {
        let mut bytes = good.to_vec();
        for _ in 0..=self.below(4) {
            let at = self.below(bytes.len());
            match self.below(4) {
                0 => bytes.truncate(at),
                1 => {
                    let more = self.bytes(8);
                    bytes.splice(at..at, more);
                }
                2 if !bytes.is_empty() => {
                    bytes.remove(at);
                }
                _ if !bytes.is_empty() => bytes[at] = self.next() as u8,
                _ => {}
            }
        }
        bytes
    }
}

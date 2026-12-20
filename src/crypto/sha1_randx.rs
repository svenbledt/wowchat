//! SHA1-based key stream used to derive the Warden RC4 keys from the session key.

use super::sha1;

pub struct Sha1Randx {
    o0: [u8; 20],
    o1: [u8; 20],
    o2: [u8; 20],
    index: usize,
}

impl Sha1Randx {
    #[must_use]
    pub fn new(seed: &[u8]) -> Self {
        let half = seed.len() / 2;
        let mut randx = Self {
            o0: [0; 20],
            o1: sha1(&[&seed[..half]]),
            o2: sha1(&[&seed[half..half * 2]]),
            index: 0,
        };
        randx.fill_up();
        randx
    }

    fn fill_up(&mut self) {
        self.o0 = sha1(&[&self.o1, &self.o0, &self.o2]);
        self.index = 0;
    }

    pub fn generate(&mut self, size: usize) -> Vec<u8> {
        (0..size)
            .map(|_| {
                if self.index >= self.o0.len() {
                    self.fill_up();
                }
                self.index += 1;
                self.o0[self.index - 1]
            })
            .collect()
    }
}

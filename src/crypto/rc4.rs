//! RC4 stream cipher (WotLK+ header encryption and Warden).

#[derive(Clone)]
pub struct Rc4 {
    sbox: [u8; 256],
    i: u8,
    j: u8,
}

impl Rc4 {
    #[must_use]
    pub fn new(key: &[u8]) -> Self {
        let mut sbox = [0u8; 256];
        for (i, slot) in sbox.iter_mut().enumerate() {
            *slot = u8::try_from(i).unwrap_or_default();
        }
        let mut j = 0u8;
        for i in 0..256 {
            j = j.wrapping_add(sbox[i]).wrapping_add(key[i % key.len()]);
            sbox.swap(i, usize::from(j));
        }
        Self { sbox, i: 0, j: 0 }
    }

    pub fn apply(&mut self, data: &mut [u8]) {
        for byte in data {
            self.i = self.i.wrapping_add(1);
            self.j = self.j.wrapping_add(self.sbox[usize::from(self.i)]);
            self.sbox.swap(usize::from(self.i), usize::from(self.j));
            let k = self.sbox
                [usize::from(self.sbox[usize::from(self.i)].wrapping_add(self.sbox[usize::from(self.j)]))];
            *byte ^= k;
        }
    }
}

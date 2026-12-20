//! SRP6 client for the realm (logon) server, ported from SRPClient.scala and its BigNumber.

use num_bigint::BigUint;

use super::sha1;

pub struct SrpProof {
    /// Client public value A as sent on the wire.
    pub a_pub: [u8; 32],
    /// Client proof M1 as sent on the wire.
    pub m1: [u8; 20],
}

pub struct SrpClient {
    a: BigUint,
    big_a: BigUint,
    m: BigUint,
    k: BigUint,
}

/// `BigNumber.asByteArray(size)`: minimal little-endian bytes, zero-padded at the end.
fn le(n: &BigUint, size: usize) -> Vec<u8> {
    let mut bytes = if n.bits() == 0 {
        Vec::new()
    } else {
        n.to_bytes_le()
    };
    if bytes.len() < size {
        bytes.resize(size, 0);
    }
    bytes
}

/// `BigNumber.asByteArray(size, reverse = false)`: minimal big-endian bytes, zero-padded at the end.
fn be_padded_end(n: &BigUint, size: usize) -> Vec<u8> {
    let mut bytes = if n.bits() == 0 {
        Vec::new()
    } else {
        n.to_bytes_be()
    };
    if bytes.len() < size {
        bytes.resize(size, 0);
    }
    bytes
}

fn to_array<const N: usize>(bytes: &[u8]) -> [u8; N] {
    let mut out = [0u8; N];
    let len = bytes.len().min(N);
    out[..len].copy_from_slice(&bytes[..len]);
    out
}

impl SrpClient {
    #[must_use]
    pub fn new() -> Self {
        Self::new_with_a(BigUint::from_bytes_be(&rand::random::<[u8; 19]>()))
    }

    #[must_use]
    pub fn new_with_a(a: BigUint) -> Self {
        Self {
            a,
            big_a: BigUint::default(),
            m: BigUint::default(),
            k: BigUint::default(),
        }
    }

    /// `b`, `g`, `n` and `salt` are in wire order (little endian), as the realm server sends them.
    #[expect(clippy::many_single_char_names, reason = "SRP6 names: a, b, g, n, s, u, x")]
    pub fn step1(
        &mut self,
        account: &[u8],
        password: &str,
        b: &[u8],
        g: &[u8],
        n: &[u8],
        salt: &[u8],
    ) -> SrpProof {
        let (b, g, n, s) = (
            BigUint::from_bytes_le(b),
            BigUint::from_bytes_le(g),
            BigUint::from_bytes_le(n),
            BigUint::from_bytes_le(salt),
        );
        let k = BigUint::from(3u8);

        self.big_a = g.modpow(&self.a, &n);
        let u = BigUint::from_bytes_le(&sha1(&[&le(&self.big_a, 32), &le(&b, 32)]));
        let user = [account, b":", password.to_uppercase().as_bytes()].concat();
        let p = sha1(&[&user]);
        let x = BigUint::from_bytes_le(&sha1(&[&le(&s, 32), &p]));

        let kv = (g.modpow(&x, &n) * &k) % &n;
        let base = (&b + &n - kv) % &n;
        let big_s = base.modpow(&(&self.a + &u * &x), &n);

        let t = le(&big_s, 32);
        let t1: Vec<u8> = (0..16).map(|i| t[i * 2]).collect();
        let t2: Vec<u8> = (0..16).map(|i| t[i * 2 + 1]).collect();
        let (d1, d2) = (sha1(&[&t1]), sha1(&[&t2]));
        let mut vk = [0u8; 40];
        for i in 0..20 {
            vk[i * 2] = d1[i];
            vk[i * 2 + 1] = d2[i];
        }

        let mut hash = sha1(&[&le(&n, 32)]);
        let g_hash = sha1(&[&le(&g, 1)]);
        for (h, gh) in hash.iter_mut().zip(g_hash) {
            *h ^= gh;
        }
        let t4 = sha1(&[account]);

        self.k = BigUint::from_bytes_le(&vk);
        let t3 = BigUint::from_bytes_le(&hash);
        let t4 = BigUint::from_bytes_le(&t4);
        self.m = BigUint::from_bytes_be(&sha1(&[
            &le(&t3, 20),
            &le(&t4, 20),
            &le(&s, 32),
            &le(&self.big_a, 32),
            &le(&b, 32),
            &le(&self.k, 40),
        ]));

        SrpProof {
            a_pub: to_array(&le(&self.big_a, 32)),
            m1: to_array(&be_padded_end(&self.m, 20)),
        }
    }

    #[must_use]
    pub fn session_key(&self) -> [u8; 40] {
        to_array(&le(&self.k, 40))
    }

    /// The proof the server must send back (M2).
    #[must_use]
    pub fn expected_m2(&self) -> [u8; 20] {
        sha1(&[
            &le(&self.big_a, 32),
            &be_padded_end(&self.m, 20),
            &le(&self.k, 40),
        ])
    }
}

impl Default for SrpClient {
    fn default() -> Self {
        Self::new()
    }
}

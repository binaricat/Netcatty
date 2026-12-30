#![expect(
    clippy::as_conversions,
    reason = "bit-width truncating casts in FIPS 46-3 DES bit permutations are intentional"
)]
//! Pure-Rust FIPS 46-3 DES and 3DES-EDE3-CBC implementation for Standard RDP FIPS security.

const INITIAL_PERM: [u8; 64] = [
    58, 50, 42, 34, 26, 18, 10, 2, 60, 52, 44, 36, 28, 20, 12, 4, 62, 54, 46, 38, 30, 22, 14, 6, 64, 56, 48, 40, 32,
    24, 16, 8, 57, 49, 41, 33, 25, 17, 9, 1, 59, 51, 43, 35, 27, 19, 11, 3, 61, 53, 45, 37, 29, 21, 13, 5, 63, 55, 47,
    39, 31, 23, 15, 7,
];

const FINAL_PERM: [u8; 64] = [
    40, 8, 48, 16, 56, 24, 64, 32, 39, 7, 47, 15, 55, 23, 63, 31, 38, 6, 46, 14, 54, 22, 62, 30, 37, 5, 45, 13, 53, 21,
    61, 29, 36, 4, 44, 12, 52, 20, 60, 28, 35, 3, 43, 11, 51, 19, 59, 27, 34, 2, 42, 10, 50, 18, 58, 26, 33, 1, 41, 9,
    49, 17, 57, 25,
];

const EXPANSION: [u8; 48] = [
    32, 1, 2, 3, 4, 5, 4, 5, 6, 7, 8, 9, 8, 9, 10, 11, 12, 13, 12, 13, 14, 15, 16, 17, 16, 17, 18, 19, 20, 21, 20, 21,
    22, 23, 24, 25, 24, 25, 26, 27, 28, 29, 28, 29, 30, 31, 32, 1,
];

const PERM_P: [u8; 32] = [
    16, 7, 20, 21, 29, 12, 28, 17, 1, 15, 23, 26, 5, 18, 31, 10, 2, 8, 24, 14, 32, 27, 3, 9, 19, 13, 30, 6, 22, 11, 4,
    25,
];

const PC1: [u8; 56] = [
    57, 49, 41, 33, 25, 17, 9, 1, 58, 50, 42, 34, 26, 18, 10, 2, 59, 51, 43, 35, 27, 19, 11, 3, 60, 52, 44, 36, 63, 55,
    47, 39, 31, 23, 15, 7, 62, 54, 46, 38, 30, 22, 14, 6, 61, 53, 45, 37, 29, 21, 13, 5, 28, 20, 12, 4,
];

const PC2: [u8; 48] = [
    14, 17, 11, 24, 1, 5, 3, 28, 15, 6, 21, 10, 23, 19, 12, 4, 26, 8, 16, 7, 27, 20, 13, 2, 41, 52, 31, 37, 47, 55, 30,
    40, 51, 45, 33, 48, 44, 49, 39, 56, 34, 53, 46, 42, 50, 36, 29, 32,
];

const SHIFTS: [u32; 16] = [1, 1, 2, 2, 2, 2, 2, 2, 1, 2, 2, 2, 2, 2, 2, 1];

const SBOX: [[u8; 64]; 8] = [
    [
        14, 4, 13, 1, 2, 15, 11, 8, 3, 10, 6, 12, 5, 9, 0, 7, 0, 15, 7, 4, 14, 2, 13, 1, 10, 6, 12, 11, 9, 5, 3, 8, 4,
        1, 14, 8, 13, 6, 2, 11, 15, 12, 9, 7, 3, 10, 5, 0, 15, 12, 8, 2, 4, 9, 1, 7, 5, 11, 3, 14, 10, 0, 6, 13,
    ],
    [
        15, 1, 8, 14, 6, 11, 3, 4, 9, 7, 2, 13, 12, 0, 5, 10, 3, 13, 4, 7, 15, 2, 8, 14, 12, 0, 1, 10, 6, 9, 11, 5, 0,
        14, 7, 11, 10, 4, 13, 1, 5, 8, 12, 6, 9, 3, 2, 15, 13, 8, 10, 1, 3, 15, 4, 2, 11, 6, 7, 12, 0, 5, 14, 9,
    ],
    [
        10, 0, 9, 14, 6, 3, 15, 5, 1, 13, 12, 7, 11, 4, 2, 8, 13, 7, 0, 9, 3, 4, 6, 10, 2, 8, 5, 14, 12, 11, 15, 1, 13,
        6, 4, 9, 8, 15, 3, 0, 11, 1, 2, 12, 5, 10, 14, 7, 1, 10, 13, 0, 6, 9, 8, 7, 4, 15, 14, 3, 11, 5, 2, 12,
    ],
    [
        7, 13, 14, 3, 0, 6, 9, 10, 1, 2, 8, 5, 11, 12, 4, 15, 13, 8, 11, 5, 6, 15, 0, 3, 4, 7, 2, 12, 1, 10, 14, 9, 10,
        6, 9, 0, 12, 11, 7, 13, 15, 1, 3, 14, 5, 2, 8, 4, 3, 15, 0, 6, 10, 1, 13, 8, 9, 4, 5, 11, 12, 7, 2, 14,
    ],
    [
        2, 12, 4, 1, 7, 10, 11, 6, 8, 5, 3, 15, 13, 0, 14, 9, 14, 11, 2, 12, 4, 7, 13, 1, 5, 0, 15, 10, 3, 9, 8, 6, 4,
        2, 1, 11, 10, 13, 7, 8, 15, 9, 12, 5, 6, 3, 0, 14, 11, 8, 12, 7, 1, 14, 2, 13, 6, 15, 0, 9, 10, 4, 5, 3,
    ],
    [
        12, 1, 10, 15, 9, 2, 6, 8, 0, 13, 3, 4, 14, 7, 5, 11, 10, 15, 4, 2, 7, 12, 9, 5, 6, 1, 13, 14, 0, 11, 3, 8, 9,
        14, 15, 5, 2, 8, 12, 3, 7, 0, 4, 10, 1, 13, 11, 6, 4, 3, 2, 12, 9, 5, 15, 10, 11, 14, 1, 7, 6, 0, 8, 13,
    ],
    [
        4, 11, 2, 14, 15, 0, 8, 13, 3, 12, 9, 7, 5, 10, 6, 1, 13, 0, 11, 7, 4, 9, 1, 10, 14, 3, 5, 12, 2, 15, 8, 6, 1,
        4, 11, 13, 12, 3, 7, 14, 10, 15, 6, 8, 0, 5, 9, 2, 6, 11, 13, 8, 1, 4, 10, 7, 9, 5, 0, 15, 14, 2, 3, 12,
    ],
    [
        13, 2, 8, 4, 6, 15, 11, 1, 10, 9, 3, 14, 5, 0, 12, 7, 1, 15, 13, 8, 10, 3, 7, 4, 12, 5, 6, 11, 0, 14, 9, 2, 7,
        11, 4, 1, 9, 12, 14, 2, 0, 6, 10, 13, 15, 3, 5, 8, 2, 1, 14, 7, 4, 10, 8, 13, 15, 12, 9, 0, 3, 5, 6, 11,
    ],
];

fn permute(input: u64, input_bits: u32, table: &[u8]) -> u64 {
    let mut out = 0u64;
    for &pos in table {
        let shift = input_bits - u32::from(pos);
        out = (out << 1) | ((input >> shift) & 1);
    }
    out
}

#[derive(Clone)]
struct DesKey {
    subkeys: [u64; 16],
}

impl DesKey {
    fn new(key: [u8; 8]) -> Self {
        let key_u64 = u64::from_be_bytes(key);
        let perm = permute(key_u64, 64, &PC1);
        let mut c = ((perm >> 28) & 0x0FFF_FFFF) as u32;
        let mut d = (perm & 0x0FFF_FFFF) as u32;
        let mut subkeys = [0u64; 16];

        for (i, &shift) in SHIFTS.iter().enumerate() {
            c = ((c << shift) | (c >> (28 - shift))) & 0x0FFF_FFFF;
            d = ((d << shift) | (d >> (28 - shift))) & 0x0FFF_FFFF;
            let cd = (u64::from(c) << 28) | u64::from(d);
            subkeys[i] = permute(cd, 56, &PC2);
        }

        Self { subkeys }
    }

    fn crypt_block(&self, block: u64, decrypt: bool) -> u64 {
        let ip = permute(block, 64, &INITIAL_PERM);
        let mut left = (ip >> 32) as u32;
        let mut right = ip as u32;

        for round in 0..16 {
            let subkey = if decrypt {
                self.subkeys[15 - round]
            } else {
                self.subkeys[round]
            };
            let expanded = permute(u64::from(right), 32, &EXPANSION) ^ subkey;
            let mut s_out = 0u32;
            for (i, sbox) in SBOX.iter().enumerate() {
                let shift = 42 - i * 6;
                let bits = ((expanded >> shift) & 0x3F) as usize;
                let row = ((bits & 0x20) >> 4) | (bits & 0x01);
                let col = (bits >> 1) & 0x0F;
                s_out = (s_out << 4) | u32::from(sbox[row * 16 + col]);
            }
            let f = permute(u64::from(s_out), 32, &PERM_P) as u32;
            let next_right = left ^ f;
            left = right;
            right = next_right;
        }

        let pre_final = (u64::from(right) << 32) | u64::from(left);
        permute(pre_final, 64, &FINAL_PERM)
    }
}

/// Stateful 3DES-EDE3-CBC cipher whose IV chains continuously across RDP packets
/// per [MS-RDPBCGR] 5.3.6.1.3.
#[derive(Clone)]
pub(crate) struct TripleDesCbc {
    k1: DesKey,
    k2: DesKey,
    k3: DesKey,
    iv: u64,
}

impl TripleDesCbc {
    pub(crate) fn new(key: &[u8; 24], iv: &[u8; 8]) -> Self {
        let mut k1 = [0u8; 8];
        let mut k2 = [0u8; 8];
        let mut k3 = [0u8; 8];
        k1.copy_from_slice(&key[0..8]);
        k2.copy_from_slice(&key[8..16]);
        k3.copy_from_slice(&key[16..24]);
        Self {
            k1: DesKey::new(k1),
            k2: DesKey::new(k2),
            k3: DesKey::new(k3),
            iv: u64::from_be_bytes(*iv),
        }
    }

    /// Encrypts `data` in place. `data.len()` must be a multiple of 8.
    pub(crate) fn encrypt_in_place(&mut self, data: &mut [u8]) {
        debug_assert!(data.len().is_multiple_of(8));
        for chunk in data.chunks_exact_mut(8) {
            let mut block_bytes = [0u8; 8];
            block_bytes.copy_from_slice(chunk);
            let xored = u64::from_be_bytes(block_bytes) ^ self.iv;
            let e1 = self.k1.crypt_block(xored, false);
            let d2 = self.k2.crypt_block(e1, true);
            let e3 = self.k3.crypt_block(d2, false);
            self.iv = e3;
            chunk.copy_from_slice(&e3.to_be_bytes());
        }
    }

    /// Decrypts `data` in place. `data.len()` must be a multiple of 8.
    pub(crate) fn decrypt_in_place(&mut self, data: &mut [u8]) {
        debug_assert!(data.len().is_multiple_of(8));
        for chunk in data.chunks_exact_mut(8) {
            let mut block_bytes = [0u8; 8];
            block_bytes.copy_from_slice(chunk);
            let ct = u64::from_be_bytes(block_bytes);
            let d3 = self.k3.crypt_block(ct, true);
            let e2 = self.k2.crypt_block(d3, false);
            let d1 = self.k1.crypt_block(e2, true);
            let pt = d1 ^ self.iv;
            self.iv = ct;
            chunk.copy_from_slice(&pt.to_be_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn des_nist_known_answer() {
        // FIPS 46-3 / NIST SP 800-17 standard test vector:
        // Key: 0133457799BBCDFF, Plaintext: 0123456789ABCDEF -> Ciphertext: 85E813540F0AB405
        let key = DesKey::new([0x13, 0x34, 0x57, 0x79, 0x9B, 0xBC, 0xDF, 0xF1]);
        let pt = 0x0123_4567_89AB_CDEFu64;
        let ct = key.crypt_block(pt, false);
        assert_eq!(ct, 0x85E8_1354_0F0A_B405u64);
        assert_eq!(key.crypt_block(ct, true), pt);
    }

    #[test]
    fn tdes_cbc_roundtrip_and_chaining() {
        // NIST SP 800-67 / known 3DES-EDE3-CBC vector:
        let key: [u8; 24] = [
            0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF, 0x01, 0x45, 0x67,
            0x89, 0xAB, 0xCD, 0xEF, 0x01, 0x23,
        ];
        let iv: [u8; 8] = [0x12, 0x34, 0x56, 0x78, 0x90, 0xAB, 0xCD, 0xEF];
        let plaintext = b"Now is the time for all ";
        // Expected 3DES-EDE3-CBC output cross-verified against `openssl enc -des-ede3-cbc -nopad`:
        let expected: [u8; 24] = [
            0xF3, 0xC0, 0xFF, 0x02, 0x6C, 0x02, 0x30, 0x89, 0x65, 0x6F, 0xBB, 0x16, 0x9D, 0xEF, 0x7E, 0xDB, 0x30, 0xBA,
            0x36, 0x07, 0x5D, 0x6F, 0x01, 0x76,
        ];

        let mut enc = TripleDesCbc::new(&key, &iv);
        let mut buf = plaintext.to_vec();
        enc.encrypt_in_place(&mut buf);
        assert_eq!(buf.as_slice(), expected.as_slice());

        // Verify continuous CBC chaining across two separate packet calls matches single-shot.
        let mut enc_split = TripleDesCbc::new(&key, &iv);
        let mut p1 = plaintext[0..8].to_vec();
        let mut p2 = plaintext[8..24].to_vec();
        enc_split.encrypt_in_place(&mut p1);
        enc_split.encrypt_in_place(&mut p2);
        assert_eq!([p1.as_slice(), p2.as_slice()].concat().as_slice(), expected.as_slice());

        let mut dec = TripleDesCbc::new(&key, &iv);
        dec.decrypt_in_place(&mut buf);
        assert_eq!(buf.as_slice(), plaintext.as_slice());
    }
}

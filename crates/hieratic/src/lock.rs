//! What Word keeps of the password that ends the protection of a document.
//!
//! It is no encryption: the text stays readable, and whoever can change the
//! file can take the protection out. Word only asks for the password before
//! it lets somebody change what is protected.

use sha2::{Digest, Sha512};

/// How often the password is hashed, as Word does it.
pub(crate) const ROUNDS: u32 = 100_000;
/// The longest password: Word looks at no more characters.
pub(crate) const MAX_PASSWORD: usize = 15;

/// What the upper half of the key begins with, by the length of the password.
const BEGINS: [u16; 15] = [
    0xE1F0, 0x1D0F, 0xCC9C, 0x84C0, 0x110C, 0x0E10, 0xF1CE, 0x313E, 0x1872, 0xE139, 0xD40F, 0x84F9,
    0x280C, 0xA96A, 0x4EC3,
];
/// What each bit of a character adds to the upper half, for the places of a
/// password of 15 characters.
const BITS: [[u16; 7]; 15] = [
    [0xAEFC, 0x4DD9, 0x9BB2, 0x2745, 0x4E8A, 0x9D14, 0x2A09],
    [0x7B61, 0xF6C2, 0xFDA5, 0xEB6B, 0xC6F7, 0x9DCF, 0x2BBF],
    [0x4563, 0x8AC6, 0x05AD, 0x0B5A, 0x16B4, 0x2D68, 0x5AD0],
    [0x0375, 0x06EA, 0x0DD4, 0x1BA8, 0x3750, 0x6EA0, 0xDD40],
    [0xD849, 0xA0B3, 0x5147, 0xA28E, 0x553D, 0xAA7A, 0x44D5],
    [0x6F45, 0xDE8A, 0xAD35, 0x4A4B, 0x9496, 0x390D, 0x721A],
    [0xEB23, 0xC667, 0x9CEF, 0x29FF, 0x53FE, 0xA7FC, 0x5FD9],
    [0x47D3, 0x8FA6, 0x0F6D, 0x1EDA, 0x3DB4, 0x7B68, 0xF6D0],
    [0xB861, 0x60E3, 0xC1C6, 0x93AD, 0x377B, 0x6EF6, 0xDDEC],
    [0x45A0, 0x8B40, 0x06A1, 0x0D42, 0x1A84, 0x3508, 0x6A10],
    [0xAA51, 0x4483, 0x8906, 0x022D, 0x045A, 0x08B4, 0x1168],
    [0x76B4, 0xED68, 0xCAF1, 0x85C3, 0x1BA7, 0x374E, 0x6E9C],
    [0x3730, 0x6E60, 0xDCC0, 0xA9A1, 0x4363, 0x86C6, 0x1DAD],
    [0x3331, 0x6662, 0xCCC4, 0x89A9, 0x0373, 0x06E6, 0x0DCC],
    [0x1021, 0x2042, 0x4084, 0x8108, 0x1231, 0x2462, 0x48C4],
];

/// The password as the 32 bits that older versions of Word kept, which today's
/// Word still hashes in place of the password itself.
fn old_key(password: &str) -> [u8; 4] {
    let signs: Vec<u8> = password
        .encode_utf16()
        .take(MAX_PASSWORD)
        .map(|c| {
            let [low, high] = c.to_le_bytes();
            if low == 0 { high } else { low }
        })
        .collect();
    let mut high = signs.len().checked_sub(1).map_or(0, |n| BEGINS[n]);
    for (sign, bits) in signs.iter().zip(&BITS[MAX_PASSWORD - signs.len()..]) {
        for (i, bit) in bits.iter().enumerate() {
            if sign >> i & 1 == 1 {
                high ^= bit;
            }
        }
    }
    let turn = |v: u16| (v >> 14 & 1) | (v << 1 & 0x7FFF);
    let low = signs
        .iter()
        .rev()
        .fold(0, |low, sign| turn(low) ^ u16::from(*sign));
    let low = turn(low) ^ signs.len() as u16 ^ 0xCE4B;
    (u32::from(high) << 16 | u32::from(low)).to_le_bytes()
}

/// The salt for a document: of its content, so that the same input gives the
/// same file and no two documents show that they share a password.
pub(crate) fn salt(content: &[u8]) -> [u8; 16] {
    let hash = Sha512::new()
        .chain_update(b"hieratic protection")
        .chain_update(content)
        .finalize();
    let mut out = [0; 16];
    out.copy_from_slice(&hash[..16]);
    out
}

/// The hash of a password, as Word compares it.
pub(crate) fn hash(password: &str, salt: &[u8], rounds: u32) -> Vec<u8> {
    let key: Vec<u8> = old_key(password)
        .iter()
        .flat_map(|b| format!("{b:02X}").into_bytes())
        .flat_map(|b| [b, 0])
        .collect();
    let mut hash = Sha512::new()
        .chain_update(salt)
        .chain_update(key)
        .finalize();
    for i in 0..rounds {
        hash = Sha512::new()
            .chain_update(hash)
            .chain_update(i.to_le_bytes())
            .finalize();
    }
    hash.to_vec()
}

/// Bytes in letters and digits.
pub(crate) fn base64(bytes: &[u8]) -> String {
    const SIGNS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for three in bytes.chunks(3) {
        let at = |i: usize| u32::from(three.get(i).copied().unwrap_or(0));
        let all = at(0) << 16 | at(1) << 8 | at(2);
        for i in 0..4 {
            out.push(if i <= three.len() {
                char::from(SIGNS[(all >> (18 - 6 * i) & 63) as usize])
            } else {
                '='
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Salts and hashes that Word itself wrote.
    #[test]
    fn the_hash_is_that_of_word() {
        for (password, salt, expected) in [
            (
                "geheim",
                "beef81c30b2fa5b056d87fa2dddf24b9",
                "9macdoFnNaJPYCADzoBCYPeQXb+CXK5VBxEY8WBRYogS4V6FEFzXuoZlCdzmhMTsMDtlHqafmQqch3B/rZ9sdA==",
            ),
            (
                "Straße-Ωж€ und lang genug",
                "22eee91387d9f85498c8127e1e317d09",
                "nbEkOKDYnfVGGo5GB6XzjTSqiprIq7+YNeaHAGEAGIm9rF2OTQ0YVgFAh7YLZ9eGNZZA02PHQgDJ+CvwjjVXCw==",
            ),
        ] {
            let salt: Vec<u8> = (0..16)
                .map(|i| u8::from_str_radix(&salt[2 * i..2 * i + 2], 16).unwrap())
                .collect();
            assert_eq!(base64(&hash(password, &salt, ROUNDS)), expected);
        }
    }

    #[test]
    fn bytes_become_letters() {
        for (bytes, text) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v")] {
            assert_eq!(base64(bytes.as_bytes()), text);
        }
    }
}

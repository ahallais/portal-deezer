//! Deezer serves tracks in "BF_CBC_STRIPE" form: the file is cut into 2048-byte chunks
//! and every third chunk (0, 3, 6, …) is Blowfish-CBC encrypted with a per-track key and
//! a fixed IV. Everything else, including a short last chunk, is plain. Ciphertext and
//! plaintext have the same length, so byte offsets carry over unchanged.

use blowfish::{
    cipher::{generic_array::GenericArray, BlockDecrypt, KeyInit},
    Blowfish,
};
use md5::{Digest, Md5};

pub const CHUNK: usize = 2048;
const SECRET: &[u8; 16] = b"g4el58wc0zvf9na1";
const IV: [u8; 8] = [0, 1, 2, 3, 4, 5, 6, 7];

/// Per-track key: the two halves of the hex MD5 of the track id, XORed with the secret.
pub fn track_key(track_id: &str) -> [u8; 16] {
    let hex: Vec<u8> = Md5::digest(track_id.as_bytes())
        .iter()
        .flat_map(|b| format!("{b:02x}").into_bytes())
        .collect();
    let mut key = [0u8; 16];
    for i in 0..16 {
        key[i] = hex[i] ^ hex[i + 16] ^ SECRET[i];
    }
    key
}

/// Streaming decryptor. Feed it the file in pieces of any size, starting at a chunk
/// boundary (`first_chunk` is the index of that chunk in the file).
pub struct Stripe {
    cipher: Blowfish,
    buf: Vec<u8>,
    chunk: u64,
}

impl Stripe {
    pub fn new(track_id: &str, first_chunk: u64) -> Self {
        Self {
            cipher: Blowfish::new_from_slice(&track_key(track_id)).expect("16-byte key"),
            buf: Vec::with_capacity(CHUNK),
            chunk: first_chunk,
        }
    }

    fn decrypt_chunk(&self, chunk: &mut [u8]) {
        let mut prev = IV;
        for block in chunk.chunks_exact_mut(8) {
            let mut cipher_text = [0u8; 8];
            cipher_text.copy_from_slice(block);
            self.cipher.decrypt_block(GenericArray::from_mut_slice(block));
            for (b, p) in block.iter_mut().zip(prev) {
                *b ^= p;
            }
            prev = cipher_text;
        }
    }

    /// Returns the plaintext of every chunk completed by `data`.
    pub fn feed(&mut self, mut data: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.buf.len() + data.len());
        while !data.is_empty() {
            let take = (CHUNK - self.buf.len()).min(data.len());
            self.buf.extend_from_slice(&data[..take]);
            data = &data[take..];
            if self.buf.len() == CHUNK {
                let mut chunk = std::mem::replace(&mut self.buf, Vec::with_capacity(CHUNK));
                if self.chunk % 3 == 0 {
                    self.decrypt_chunk(&mut chunk);
                }
                self.chunk += 1;
                out.extend_from_slice(&chunk);
            }
        }
        out
    }

    /// The last, incomplete chunk of the file: always plain.
    pub fn finish(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blowfish::cipher::BlockEncrypt;

    /// The inverse of `Stripe`, to build test files.
    fn encrypt(track_id: &str, plain: &[u8]) -> Vec<u8> {
        let cipher: Blowfish = Blowfish::new_from_slice(&track_key(track_id)).unwrap();
        let mut out = plain.to_vec();
        for (i, chunk) in out.chunks_exact_mut(CHUNK).enumerate() {
            if i % 3 != 0 {
                continue;
            }
            let mut prev = IV;
            for block in chunk.chunks_exact_mut(8) {
                for (b, p) in block.iter_mut().zip(prev) {
                    *b ^= p;
                }
                cipher.encrypt_block(GenericArray::from_mut_slice(block));
                prev.copy_from_slice(block);
            }
        }
        out
    }

    fn sample(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i * 31 % 251) as u8).collect()
    }

    #[test]
    fn key_mixes_both_md5_halves_and_the_secret() {
        // Structural check only; the smoke example checks a real stream.
        let k = track_key("3135556");
        let hex = format!("{:x}", Md5::digest(b"3135556"));
        let h = hex.as_bytes();
        assert_eq!(k[0], h[0] ^ h[16] ^ b'g');
        assert_eq!(k[15], h[15] ^ h[31] ^ b'1');
    }

    #[test]
    fn pieces_of_any_size_give_the_same_result() {
        let plain = sample(CHUNK * 7 + 333);
        let enc = encrypt("42", &plain);
        assert_ne!(enc[..CHUNK], plain[..CHUNK]);
        assert_eq!(enc[CHUNK..CHUNK * 3], plain[CHUNK..CHUNK * 3]);
        for piece in [1usize, 7, 2048, 5000, 100_000] {
            let mut s = Stripe::new("42", 0);
            let mut out = Vec::new();
            for p in enc.chunks(piece) {
                out.extend(s.feed(p));
            }
            out.extend(s.finish());
            assert_eq!(out, plain, "piece size {piece}");
        }
    }

    #[test]
    fn decryption_can_start_at_any_chunk() {
        let plain = sample(CHUNK * 10 + 5);
        let enc = encrypt("42", &plain);
        for first in [1u64, 3, 4, 9, 10] {
            let from = first as usize * CHUNK;
            let mut s = Stripe::new("42", first);
            let mut out = s.feed(&enc[from..]);
            out.extend(s.finish());
            assert_eq!(out, plain[from..], "from chunk {first}");
        }
    }
}

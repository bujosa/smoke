//! Zero-dependency RFC 1952 Gzip encoder using RFC 1951 LZ77 + Fixed-Huffman Deflate.
//!
//! Emits 100% standard `.gz` streams (BTYPE=01 fixed Huffman) compatible with every browser,
//! Node `zlib.gunzipSync`, `curl --compressed`, and Orkalio's 65-line pure-C11 fallback decoder.

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];

const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

struct BitWriter {
    buf: Vec<u8>,
    acc: u32,
    bits: u8,
}

impl BitWriter {
    fn new(cap: usize) -> Self {
        Self {
            buf: Vec::with_capacity(cap),
            acc: 0,
            bits: 0,
        }
    }

    #[inline]
    fn write_lsb(&mut self, val: u32, nbits: u8) {
        self.acc |= val << self.bits;
        self.bits += nbits;
        while self.bits >= 8 {
            self.buf.push((self.acc & 0xFF) as u8);
            self.acc >>= 8;
            self.bits -= 8;
        }
    }

    /// Huffman codes in Deflate are packed MSB-first into the LSB-first bit stream.
    #[inline]
    fn write_msb(&mut self, code: u32, nbits: u8) {
        let mut rev = 0u32;
        for i in 0..nbits {
            rev = (rev << 1) | ((code >> i) & 1);
        }
        self.write_lsb(rev, nbits);
    }

    #[inline]
    fn write_lit_len(&mut self, sym: u16) {
        match sym {
            0..=143 => self.write_msb(0x30 + sym as u32, 8),
            144..=255 => self.write_msb(0x190 + (sym - 144) as u32, 9),
            256..=279 => self.write_msb((sym - 256) as u32, 7),
            280..=287 => self.write_msb(0xC0 + (sym - 280) as u32, 8),
            _ => unreachable!(),
        }
    }

    fn flush_byte(&mut self) {
        if self.bits > 0 {
            self.buf.push((self.acc & 0xFF) as u8);
            self.acc = 0;
            self.bits = 0;
        }
    }
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

#[inline]
fn hash3(data: &[u8], i: usize) -> usize {
    let v = (data[i] as u32) | ((data[i + 1] as u32) << 8) | ((data[i + 2] as u32) << 16);
    ((v.wrapping_mul(0x1E35_A7BD)) >> 17) as usize & 0x7FFF
}

/// Compress `input` into a standard RFC 1952 `.gz` byte vector (Fixed-Huffman Deflate).
pub fn gzip_compress(input: &[u8]) -> Vec<u8> {
    let mut bw = BitWriter::new(input.len() / 2 + 32);
    // RFC 1952 Gzip header: ID1, ID2, CM=deflate, FLG=0, MTIME=0, XFL=0, OS=255
    bw.buf
        .extend_from_slice(&[0x1F, 0x8B, 0x08, 0x00, 0, 0, 0, 0, 0x00, 0xFF]);

    // Single final block, BTYPE=01 (Fixed Huffman)
    bw.write_lsb(1, 1); // BFINAL = 1
    bw.write_lsb(1, 2); // BTYPE = 01

    const HASH_SIZE: usize = 32768;
    const WIN_MASK: usize = 32767;
    const MAX_CHAIN: usize = 32;

    let mut head = vec![u32::MAX; HASH_SIZE];
    let mut prev = vec![u32::MAX; HASH_SIZE];

    let n = input.len();
    let mut i = 0usize;
    while i < n {
        let mut best_len = 0usize;
        let mut best_dist = 0usize;

        if i + 2 < n {
            let h = hash3(input, i);
            let mut cur = head[h];
            prev[i & WIN_MASK] = cur;
            head[h] = i as u32;

            let max_len = (n - i).min(258);
            let mut steps = 0usize;
            while cur != u32::MAX && steps < MAX_CHAIN {
                let pos = cur as usize;
                let dist = i - pos;
                if dist == 0 || dist > 32768 {
                    break;
                }
                if best_len == 0 || input[pos + best_len] == input[i + best_len] {
                    let mut l = 0usize;
                    while l < max_len && input[pos + l] == input[i + l] {
                        l += 1;
                    }
                    if l >= 3 && l > best_len {
                        best_len = l;
                        best_dist = dist;
                        if best_len == max_len {
                            break;
                        }
                    }
                }
                let next = prev[pos & WIN_MASK];
                if next >= cur {
                    break;
                }
                cur = next;
                steps += 1;
            }
        }

        if best_len >= 3 {
            // Emit length code
            let lidx = match LEN_BASE.binary_search(&(best_len as u16)) {
                Ok(idx) => idx,
                Err(idx) => idx - 1,
            };
            bw.write_lit_len(257 + lidx as u16);
            let lextra = LEN_EXTRA[lidx];
            if lextra > 0 {
                bw.write_lsb((best_len as u16 - LEN_BASE[lidx]) as u32, lextra);
            }

            // Emit distance code
            let didx = match DIST_BASE.binary_search(&(best_dist as u16)) {
                Ok(idx) => idx,
                Err(idx) => idx - 1,
            };
            bw.write_msb(didx as u32, 5);
            let dextra = DIST_EXTRA[didx];
            if dextra > 0 {
                bw.write_lsb((best_dist as u16 - DIST_BASE[didx]) as u32, dextra);
            }

            // Insert skipped positions into hash chain so subsequent matches stay dense
            let end = i + best_len;
            let mut k = i + 1;
            while k < end && k + 2 < n {
                let h = hash3(input, k);
                prev[k & WIN_MASK] = head[h];
                head[h] = k as u32;
                k += 1;
            }
            i = end;
        } else {
            bw.write_lit_len(input[i] as u16);
            i += 1;
        }
    }

    // End-of-block symbol 256
    bw.write_lit_len(256);
    bw.flush_byte();

    // RFC 1952 trailer: CRC32 + ISIZE
    bw.buf.extend_from_slice(&crc32(input).to_le_bytes());
    bw.buf.extend_from_slice(&(n as u32).to_le_bytes());
    bw.buf
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    #[test]
    fn gzip_compress_roundtrips_with_node_zlib_and_achieves_high_ratio() {
        let mut sample = String::new();
        for i in 0..80 {
            sample.push_str(&format!(
                "function renderItem_{i}(x){{return __ae_h(\"div\",{{className:\"ae-card ae-row\"}},[\"Item #{i}: \",x.title]);}}\n"
            ));
        }
        let raw = sample.as_bytes();
        let gz = gzip_compress(raw);
        assert!(
            gz.len() * 3 < raw.len(),
            "expected >3x compression, got {} -> {}",
            raw.len(),
            gz.len()
        );

        let mut child = Command::new("node")
            .arg("-e")
            .arg("const z=require('zlib');const chunks=[];process.stdin.on('data',c=>chunks.push(c));process.stdin.on('end',()=>process.stdout.write(z.gunzipSync(Buffer.concat(chunks))));")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("spawn node zlib check");
        {
            use std::io::Write;
            child.stdin.as_mut().unwrap().write_all(&gz).unwrap();
        }
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success());
        assert_eq!(out.stdout, raw);
    }
}

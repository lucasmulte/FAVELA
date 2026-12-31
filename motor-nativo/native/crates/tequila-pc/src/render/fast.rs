//! Maps by numbers of our own or addresses, looked at for every draw: nobody picks such keys to make them collide, so they need no more than
//! a multiplication. (The standard library's way took 3 % of the recording threads.)
use std::hash::{BuildHasherDefault, Hasher};

pub(crate) type Map<K, V> = std::collections::HashMap<K, V, BuildHasherDefault<Sum>>;

#[derive(Clone, Copy)]
pub(crate) struct Sum(u64);

impl Default for Sum {
    #[inline]
    fn default() -> Sum {
        Sum(0x243f_6a88_85a3_08d3)
    }
}

impl Sum {
    /// Both halves of the product count: the low one alone leaves the low bits of an address on 256 bytes empty, which the maps take their
    /// places from.
    #[inline]
    fn add(&mut self, word: u64) {
        let product = u128::from(self.0 ^ word) * 0x9e37_79b9_7f4a_7c15;
        self.0 = product as u64 ^ (product >> 64) as u64;
    }
}

impl Hasher for Sum {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        let (blocks, rem_words) = words.as_chunks::<4>();
        for block in blocks {
            self.add(u64::from_le_bytes(block[0]));
            self.add(u64::from_le_bytes(block[1]));
            self.add(u64::from_le_bytes(block[2]));
            self.add(u64::from_le_bytes(block[3]));
        }
        for w in rem_words {
            self.add(u64::from_le_bytes(*w));
        }
        let tail = match *rest {
            [] => return,
            [a] => u64::from(a),
            [a, b] => u64::from(u16::from_le_bytes([a, b])),
            [a, b, c] => u64::from(u16::from_le_bytes([a, b])) | (u64::from(c) << 16),
            [a, b, c, d] => u64::from(u32::from_le_bytes([a, b, c, d])),
            [a, b, c, d, e] => u64::from(u32::from_le_bytes([a, b, c, d])) | (u64::from(e) << 32),
            [a, b, c, d, e, f] => {
                u64::from(u32::from_le_bytes([a, b, c, d])) | (u64::from(u16::from_le_bytes([e, f])) << 32)
            }
            [a, b, c, d, e, f, g] => {
                u64::from(u32::from_le_bytes([a, b, c, d]))
                    | (u64::from(u16::from_le_bytes([e, f])) << 32)
                    | (u64::from(g) << 48)
            }
            _ => unreachable!(),
        };
        self.add(tail);
    }
    #[inline]
    fn write_u8(&mut self, n: u8) {
        self.add(n.into());
    }
    #[inline]
    fn write_u32(&mut self, n: u32) {
        self.add(n.into());
    }
    #[inline]
    fn write_u64(&mut self, n: u64) {
        self.add(n);
    }
    #[inline]
    fn write_usize(&mut self, n: usize) {
        self.add(n as u64);
    }
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::hash::{BuildHasher, Hash};

    fn sum(key: impl Hash) -> u64 {
        BuildHasherDefault::<Sum>::default().hash_one(key)
    }

    /// How many of 4,096 places 4,096 keys come to, by the low bits: about 63 % of them where the places are as good as thrown.
    fn spread(key: impl Fn(u64) -> u64) -> usize {
        (0..4096).map(|i| key(i) & 4095).collect::<std::collections::HashSet<_>>().len()
    }

    #[test]
    fn keys_a_step_apart_come_to_different_places() {
        for step in [1, 16, 32, 256, 0x1_0000, 0x20_0000] {
            let n = spread(|i| sum(0x1_6800_0000 + i * step));
            assert!(n > 2300, "{n} places for addresses {step} apart");
            let n = spread(|i| sum((0x1_6800_0000 + i * step, 256u32)));
            assert!(n > 2300, "{n} places for pairs {step} apart");
        }
        let mut map = Map::default();
        for i in 0..1000u64 {
            map.insert(Box::<[u32]>::from([i as u32, 7, 9]), i);
        }
        assert!((0..1000u64).all(|i| map.get(&[i as u32, 7, 9][..]) == Some(&i)));
        assert_ne!(sum(&[1u8, 2, 3][..]), sum(&[1u8, 2, 3, 0][..]));
    }

    fn write_reference(sum: &mut Sum, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        words.iter().for_each(|w| sum.add(u64::from_le_bytes(*w)));
        if !rest.is_empty() {
            let mut last = [0; 8];
            last[..rest.len()].copy_from_slice(rest);
            sum.add(u64::from_le_bytes(last));
        }
    }

    #[test]
    fn sum_write_bit_exact_parity_across_lengths_and_alignments() {
        let patterns: [Vec<u8>; 4] = [
            (0..544usize).map(|i| (i.wrapping_mul(73).wrapping_add(19) ^ (i >> 3)) as u8).collect(),
            vec![0x00; 544],
            vec![0xff; 544],
            (0..544usize).map(|i| if i & 1 == 0 { 0x55 } else { 0xAA }).collect(),
        ];
        for (pat_idx, buf) in patterns.iter().enumerate() {
            for align in 0..16usize {
                for len in 0..=512usize {
                    let slice = &buf[align..align + len];
                    let mut fast = Sum::default();
                    fast.write(slice);
                    let mut reference = Sum::default();
                    write_reference(&mut reference, slice);
                    assert_eq!(
                        fast.finish(),
                        reference.finish(),
                        "hash mismatch for pattern={pat_idx} align={align} len={len}"
                    );
                }
            }
        }
        // Multi-call streaming parity with mixed aligned/unaligned chunk lengths.
        let mut fast = Sum::default();
        let mut reference = Sum::default();
        let mut pos = 0usize;
        for &chunk_len in &[0usize, 1, 2, 3, 4, 5, 6, 7, 8, 9, 15, 16, 24, 31, 32, 33, 63, 64, 65, 129] {
            let slice = &patterns[0][pos..pos + chunk_len];
            fast.write(slice);
            write_reference(&mut reference, slice);
            assert_eq!(fast.finish(), reference.finish(), "streaming mismatch after chunk_len={chunk_len}");
            pos += chunk_len;
        }
    }
}

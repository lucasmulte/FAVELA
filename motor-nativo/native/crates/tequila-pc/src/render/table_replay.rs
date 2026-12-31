//! One immutable upload per pipeline and table. Never read upload-heap memory.
#[derive(Default)]
struct Entry {
    words: [u32; 16],
    len: usize,
    packed: bool,
    at: u64,
}

#[derive(Default)]
pub(super) struct Cache([[Entry; 4]; 2]);

impl Cache {
    pub(super) fn clear(&mut self) {
        for entry in self.0.iter_mut().flatten() {
            entry.len = 0;
        }
    }

    #[inline]
    pub(super) fn lookup(
        &self,
        n: usize,
        i: usize,
        packed: bool,
        words: &[u32],
        (base, used): (u64, u64),
    ) -> Option<u64> {
        let e = &self.0[n][i];
        if e.len == 0 || e.len != words.len() || e.packed != packed {
            return None;
        }
        let offset = e.at.checked_sub(base)?;
        if used.checked_sub(offset)? < std::mem::size_of_val(words) as u64 {
            return None;
        }
        (&e.words[..e.len] == words).then_some(e.at)
    }

    #[inline]
    pub(super) fn remember(&mut self, n: usize, i: usize, packed: bool, words: &[u32], at: u64) {
        let e = &mut self.0[n][i];
        e.words[..words.len()].copy_from_slice(words);
        e.len = words.len();
        e.packed = packed;
        e.at = at;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_only() {
        let mut c = Cache::default();
        for len in 1..=16 {
            let mut words = vec![3; len];
            c.remember(1, 3, true, &words, 80);
            assert_eq!(c.lookup(1, 3, true, &words, (64, 80)), Some(80));
            assert_eq!(c.lookup(1, 3, false, &words, (64, 80)), None);
            assert_eq!(c.lookup(0, 3, true, &words, (64, 80)), None);
            assert_eq!(c.lookup(1, 2, true, &words, (64, 80)), None);
            assert_eq!(c.lookup(1, 3, true, &words[1..], (64, 80)), None);
            for j in 0..len {
                words[j] ^= 1;
                assert_eq!(c.lookup(1, 3, true, &words, (64, 80)), None);
                words[j] ^= 1;
            }
        }
    }

    #[test]
    fn lifetime_and_bounds() {
        let mut c = Cache::default();
        assert_eq!(c.lookup(0, 0, false, &[], (0, 0)), None);
        c.remember(0, 0, false, &[4, 5], 256);
        for piece in [(512, 16), (0, 128), (256, 7)] {
            assert_eq!(c.lookup(0, 0, false, &[4, 5], piece), None);
        }
        assert_eq!(c.lookup(0, 0, false, &[4, 5], (256, 8)), Some(256));
        c.clear();
        assert_eq!(c.lookup(0, 0, false, &[4, 5], (256, 8)), None);
    }

    #[test]
    fn replay_matches_fresh_uploads() {
        let mut c = Cache::default();
        let mut heap = Vec::<u32>::new();
        let mut hits = 0;
        for k in 0..50000 {
            if k % 293 == 0 {
                heap.clear();
                c.clear();
            }
            let n = k % 2;
            let i = k / 2 % 4;
            let packed = k / 113 % 2 == 0;
            let words = vec![(k / 37) as u32; 1 + (k / 59) % 16];
            let used = heap.len() as u64 * 4;
            if let Some(at) = c.lookup(n, i, packed, &words, (0, used)) {
                let start = at as usize / 4;
                assert_eq!(&heap[start..start + words.len()], words);
                hits += 1;
            } else {
                c.remember(n, i, packed, &words, used);
                heap.extend_from_slice(&words);
            }
        }
        assert!(hits > 0 && hits < 50000);
    }
}

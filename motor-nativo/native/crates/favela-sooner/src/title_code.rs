//! The title's code named without its bytes: a [`Code`] is its length and its FNV-1a (64-bit), so another build is refused and not broken.
//! (From Mandy's `leonida-core`, `title_code.rs`, GPL-3.0-or-later.)

const fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut i = 0;
    while i < bytes.len() {
        hash = (hash ^ bytes[i] as u64).wrapping_mul(0x0000_0100_0000_01b3);
        i += 1;
    }
    hash
}

/// Code of the title known by its length and its hash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Code {
    len: usize,
    fnv: u64,
}

impl Code {
    pub(crate) const fn new(len: usize, fnv: u64) -> Self {
        Self { len, fnv }
    }

    /// Whether `found` is it.
    pub(crate) fn is(&self, found: &[u8]) -> bool {
        found.len() == self.len && fnv1a(found) == self.fnv
    }

    /// The bytes at `at`, if they are this code.
    ///
    /// # Safety
    /// As many bytes can be read at `at`.
    pub(crate) unsafe fn read(&self, at: usize) -> Option<Vec<u8>> {
        // SAFETY: this function's contract.
        let found = unsafe { std::slice::from_raw_parts(at as *const u8, self.len) };
        self.is(found).then(|| found.to_vec())
    }
}

#[cfg(test)]
impl Code {
    /// The code `bytes` is.
    pub(crate) const fn of(bytes: &[u8]) -> Self {
        Self { len: bytes.len(), fnv: fnv1a(bytes) }
    }

    pub(crate) const fn length(&self) -> usize {
        self.len
    }
}

/// The five bytes of `call target` at `site` (both offsets in the same image).
pub(crate) const fn call_bytes(site: usize, target: usize) -> [u8; 5] {
    let [a, b, c, d] = (target.wrapping_sub(site + 5) as u32).to_le_bytes();
    [0xE8, a, b, c, d]
}

/// The player's own copy of the title, which is only read: the file `TEQUILA_TEST_PROGRAM` names.
/// `None`, and a line that says the test is skipped, without one.
#[cfg(test)]
pub(crate) fn player_copy() -> Option<Vec<u8>> {
    let file = std::env::var_os("TEQUILA_TEST_PROGRAM").and_then(|path| std::fs::read(path).ok());
    if file.is_none() {
        println!("SKIP: TEQUILA_TEST_PROGRAM names no program");
    }
    file
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hash_is_the_published_one_and_a_call_names_its_target() {
        assert_eq!([fnv1a(b""), fnv1a(b"a"), fnv1a(b"foobar")], [0xcbf2_9ce4_8422_2325, 0xaf63_dc4c_8601_ec8c, 0x8594_4171_f739_67e8]);
        assert_eq!(call_bytes(0x1000, 0x2000), [0xE8, 0xFB, 0x0F, 0, 0]);
        assert_eq!(call_bytes(0x1100, 0x1000), [0xE8, 0xFB, 0xFE, 0xFF, 0xFF]);
    }
}

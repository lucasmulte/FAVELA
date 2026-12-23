//! FAVELA (16/12, fa-vegetacao): the uniform cache of a folded wave32 mesh
//! ([`Module::cache_fold_uniforms`], `LARP_FOLD_CACHE_PROGRAMS`). Licensed under
//! GPL-3.0-or-later (see LICENSE), as the fold it works on (larpcity/larp #5449).
//!
//! The fold (`Module::fold_mesh_wave32`) runs a mesh program of 64 to 128 lanes as one warp
//! of 32 that goes round its whole body 2 to 4 times, a pass per 32 lanes. The console
//! computed what does not depend on the lane once per wave, in its scalar unit; folded, every
//! pass computes it again, and in the vegetation meshes of the shadow cascades that is about
//! 30 % of what a group executes: mostly the chain from a constant-buffer word to the host's
//! table lists (`t252`) and shift table (`t253`) to a heap index and a byte offset, two
//! dependent reads and a dozen operations before each of the title's reads.
//!
//! The pass takes that work out of the loop, computes it once before it, and leaves it in
//! thread-group shared memory, which each pass reads back where it was used: a value kept in
//! a register would stay live across the whole loop (these programs already hold ~130-180),
//! one read back from shared memory lives only from its read to its use.
//!
//! Exact by construction: the same operations on the same operands give the same bits, and a
//! shared-memory word read back is the word written. What moves is only what cannot fault or
//! trap wherever it runs: arithmetic without division, constant-buffer rows, the first lane's
//! copy of a value every lane holds, and reads of `t252` (a bounded view: a read past its end
//! returns zeros) and of `t253` at an offset proven inside its 2^21 words, and constant rows of
//! the host's user data (`b0`). No read through a
//! view of the title's moves, so no descriptor is read that the program as made would not
//! read: the title's reads stay where they were, with their operands read back.

use std::collections::{HashMap, HashSet};

use super::*;
use crate::emit::shader::SLOT_STRIDES_COUNT;
#[allow(unused_imports)]
use crate::emit::shader::USER_DATA_SPACE;

/// What one call of [`Module::cache_fold_uniforms`] did (the proof line's counts).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FoldCache {
    /// Instructions taken out of the loop (after [`Self::merged`] were merged away).
    pub moved: u32,
    /// Instructions out of the loop that were the same as another one there, merged.
    pub merged: u32,
    /// Values the loop uses that went into shared memory: its words.
    pub words: u32,
    /// Reads of shared memory the loop makes (one per value and block that uses it).
    pub reloads: u32,
}

/// The bytes of `t253` (`SLOT_SHIFTS`): [`SLOT_STRIDES_COUNT`] words.
const SHIFTS_BYTES: u64 = SLOT_STRIDES_COUNT as u64 * 4;

/// The fewest instructions worth a cache: below this the shared memory, its barrier and the
/// reads back cost about what they save.
const FOLD_CACHE_LEAST: usize = 8;

/// Calls without effect that may move out of the loop, by the start of their name after
/// `dx.op.`: arithmetic, conversions, constant-buffer rows and the group's id. Not the
/// thread ids, inputs, handles (a handle is no value shared memory can hold), size queries
/// (they read a view's descriptor) or anything else the list does not name.
const MOVABLE_CALLS: &[&str] = &[
    "binary.",
    "unary.",
    "unaryBits.",
    "tertiary.",
    "quaternary.",
    "bfi.",
    "dot2.",
    "dot3.",
    "dot4.",
    "legacyF32ToF16",
    "legacyF16ToF32",
    "isSpecialFloat.",
    "makeDouble.",
    "splitDouble.",
    "groupId.",
];

/// Calls whose result is the lane's own (the fold's `lane`, or an input).
const LANE_CALLS: &[&str] = &["flattenedThreadIdInGroup", "threadIdInGroup", "threadId.", "loadInput", "waveGetLaneIndex"];

fn short(name: &str) -> &str {
    name.strip_prefix("dx.op.").unwrap_or(name)
}

impl Module {
    /// The call's `dx.op` name, without the prefix, if `i` is a call.
    fn call_name(&self, i: u32) -> Option<&str> {
        match &self.insts[i as usize].op {
            Op::Call(f, _) => Some(short(self.funcs[*f as usize].name.as_str())),
            _ => None,
        }
    }

    /// Whether a value of `ty` fits a word of shared memory and back: `i32`, `float`, `i1`.
    fn fold_cache_word(&self, ty: Ty) -> bool {
        matches!(self.types[ty.0 as usize], TypeDef::Int(32) | TypeDef::Int(1) | TypeDef::Float)
    }

    /// Whether instruction `i` of the folded loop may be computed out of it, given what its
    /// operands are (`ok`): see the module's documentation for what qualifies.
    fn fold_cache_movable(&self, effects: &[Effect], i: u32) -> bool {
        match &self.insts[i as usize].op {
            // A division may trap (or be undefined) on what a path not taken holds.
            Op::Bin(b, ..) => !matches!(b, Bin::UDiv | Bin::SDiv | Bin::URem),
            Op::Cast(..) | Op::Cmp(..) | Op::Select(..) | Op::Extract(..) => true,
            Op::Call(f, args) => {
                let name = short(self.funcs[*f as usize].name.as_str());
                if name.starts_with("waveReadLaneFirst") {
                    // Of a value every lane holds (the operand check): that value, whatever
                    // lanes run it.
                    return true;
                }
                if name.starts_with("rawBufferLoad") && self.host_slot_read(i, &[SLOT_TABLES]) {
                    // The table lists: a bounded view (zeros past its end).
                    return true;
                }
                if name.starts_with("rawBufferLoad") && self.host_slot_read(i, &[SLOT_SHIFTS]) {
                    // The shift table, a root view without bounds: only at an offset proven
                    // inside its words (the lowering clamps the slot to 2^21 - 1).
                    // (The bytes the read takes: 4 per word up to the mask's highest bit.)
                    let mask = args.get(4).and_then(|&m| self.int_value(m)).unwrap_or(15) as u32 & 15;
                    let bytes = 4 * u64::from(32 - mask.max(1).leading_zeros());
                    return args
                        .get(2)
                        .is_some_and(|&at| u64::from(self.known_u32_max(at, 16)) + bytes <= SHIFTS_BYTES);
                }
                if name.starts_with("cbufferLoadLegacy") {
                    // The host's user data only (`b0`, a buffer the host always binds), at a
                    // constant row: a root CBV of the title's (promoted tables) may name memory
                    // a path not taken never reads.
                    // (And the host's own block of list words, bound whole at every bind.)
                    return self.user_data_row(args)
                        || args.get(2).is_some_and(|&row| self.int_value(row).is_some())
                            && args.get(1).is_some_and(|&h| self.list_block_handle(h));
                }
                effects[*f as usize] == Effect::Pure
                    && MOVABLE_CALLS.iter().any(|p| name.starts_with(p))
                    && !LANE_CALLS.iter().any(|p| name.starts_with(p))
            }
            _ => false,
        }
    }

    /// Whether a `cbufferLoadLegacy(59, handle, row)`'s `args` read the user data (`b0` in
    /// [`USER_DATA_SPACE`], made by binding) at a constant row.
    fn user_data_row(&self, args: &[V]) -> bool {
        let call = |v: V, name: &str| -> Option<Vec<V>> {
            let V::Inst(a) = v else { return None };
            let Op::Call(f, args) = &self.insts[a as usize].op else { return None };
            (self.funcs[*f as usize].name == name).then(|| args.clone())
        };
        let binding = || -> Option<bool> {
            let annotated = call(*args.get(1)?, "dx.op.annotateHandle")?;
            let made = call(*annotated.get(1)?, "dx.op.createHandleFromBinding")?;
            let V::Const(bind) = *made.get(1)? else { return None };
            let Const::Aggregate(fields) = &self.consts[bind as usize].1 else { return None };
            let field = |n: usize| match self.consts[*fields.get(n)? as usize].1 {
                Const::Int(x) => Some(x as u64 & 0xffff_ffff),
                _ => None,
            };
            Some(field(0)? == 0 && field(2)? == u64::from(USER_DATA_SPACE) && field(3)? == 2)
        };
        args.get(2).is_some_and(|&row| self.int_value(row).is_some()) && binding().unwrap_or(false)
    }

    /// The uniform cache of a folded mesh (`LARP_FOLD_CACHE_PROGRAMS`): moves what every
    /// pass of the fold's loop computes alike out of it and leaves the values the loop uses in
    /// thread-group shared memory, read back where they were used. Returns the shared memory
    /// made (`[n x i32]` in address space 3) and the counts, or `None` (the module untouched)
    /// when the module is not a fold's loop or there is too little to move.
    ///
    /// Run right after [`Module::fold_mesh_wave32`], on its shape: block 0 ends in a branch to
    /// the loop's header, whose only join counts the passes (0 from block 0) and which goes on
    /// to the body's entry; the latch goes back to the header or out.
    pub(crate) fn cache_fold_uniforms(&mut self) -> Option<(V, FoldCache)> {
        // ---- The fold's loop ----
        let Some(Term::Br(header)) = self.blocks.first()?.term else {
            return None;
        };
        let hb = &self.blocks[header];
        if hb.phis.len() != 1 {
            return None;
        }
        let Op::Phi(inc) = &self.insts[hb.phis[0] as usize].op else {
            return None;
        };
        if inc.len() != 2 || !inc.iter().any(|x| x.1 == 0) {
            return None;
        }
        let latch = inc.iter().find(|x| x.1 != 0)?.1;
        let Some(Term::Br(entry)) = hb.term else {
            return None;
        };
        if !matches!(self.blocks[latch].term, Some(Term::CondBr(_, h, _)) if h == header) {
            return None;
        }
        // The body: from its entry, not past the latch or the header.
        let mut in_body: HashSet<usize> = HashSet::new();
        let mut stack = vec![entry];
        in_body.insert(entry);
        while let Some(b) = stack.pop() {
            for &s in successors(self.blocks[b].term).iter() {
                if s != latch && s != header && in_body.insert(s) {
                    stack.push(s);
                }
            }
        }
        if in_body.contains(&0) {
            return None;
        }
        let in_loop = |b: usize| b == header || b == latch || in_body.contains(&b);
        // Reverse postorder of the body from its entry: operands before their users.
        let mut post: Vec<usize> = Vec::new();
        let mut seen: HashSet<usize> = HashSet::new();
        let mut walk = vec![(entry, 0usize)];
        seen.insert(entry);
        while let Some(top) = walk.last_mut() {
            let (b, k) = *top;
            top.1 += 1;
            match successors(self.blocks[b].term).get(k) {
                Some(&s) if in_body.contains(&s) && seen.insert(s) => walk.push((s, 0)),
                Some(_) => {}
                None => {
                    post.push(b);
                    walk.pop();
                }
            }
        }
        post.reverse();

        let n = self.insts.len();
        let mut def_block = vec![usize::MAX; n];
        for (b, blk) in self.blocks.iter().enumerate() {
            for &i in blk.phis.iter().chain(&blk.body) {
                def_block[i as usize] = b;
            }
        }
        // Block 0's values that differ by lane: the thread id and what is made of it.
        let mut varying = vec![false; n];
        for &i in &self.blocks[0].body {
            let mut v = self.call_name(i).is_some_and(|s| LANE_CALLS.iter().any(|p| s.starts_with(p)));
            for_each_operand(&self.insts[i as usize].op, |o| {
                if let V::Inst(o) = o
                    && varying[o as usize]
                {
                    v = true;
                }
            });
            varying[i as usize] = v;
        }

        // ---- What every pass computes alike ----
        let effects = self.effects();
        let mut inv = vec![false; n];
        for &b in &post {
            for &i in &self.blocks[b].body {
                if !self.fold_cache_movable(&effects, i) {
                    continue;
                }
                let mut ok = true;
                for_each_operand(&self.insts[i as usize].op, |o| {
                    if let V::Inst(o) = o {
                        let db = def_block[o as usize];
                        ok &= if db == usize::MAX {
                            false
                        } else if in_loop(db) {
                            inv[o as usize]
                        } else {
                            db == 0 && !varying[o as usize]
                        };
                    }
                });
                inv[i as usize] = ok;
            }
        }

        // Users inside the loop of every value (instructions and branch conditions).
        let loop_blocks: Vec<usize> = std::iter::once(header)
            .chain(post.iter().copied())
            .chain(std::iter::once(latch))
            .collect();
        let mut users: HashMap<u32, Vec<u32>> = HashMap::new();
        for &b in &loop_blocks {
            for &u in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                for_each_operand(&self.insts[u as usize].op, |o| {
                    if let V::Inst(o) = o
                        && inv[o as usize]
                    {
                        users.entry(o).or_default().push(u);
                    }
                });
            }
        }
        let cond_of = |blk: &super::super::Block| match blk.term {
            Some(Term::CondBr(V::Inst(c), ..)) => Some(c),
            _ => None,
        };
        // A value a user left in the loop takes must fit a word; one that does not stays in
        // the loop, and so does everything moved that is made of it.
        loop {
            let mut bad: Vec<u32> = Vec::new();
            for &b in &loop_blocks {
                for &u in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                    if inv[u as usize] {
                        continue;
                    }
                    for_each_operand(&self.insts[u as usize].op, |o| {
                        if let V::Inst(o) = o
                            && inv[o as usize]
                            && !self.fold_cache_word(self.insts[o as usize].ty)
                        {
                            bad.push(o);
                        }
                    });
                }
                if let Some(c) = cond_of(&self.blocks[b])
                    && inv[c as usize]
                    && !self.fold_cache_word(self.insts[c as usize].ty)
                {
                    bad.push(c);
                }
            }
            if bad.is_empty() {
                break;
            }
            while let Some(x) = bad.pop() {
                if !inv[x as usize] {
                    continue;
                }
                inv[x as usize] = false;
                if let Some(us) = users.get(&x) {
                    bad.extend(us.iter().copied().filter(|&u| inv[u as usize]));
                }
            }
        }
        let moving: Vec<u32> = post
            .iter()
            .flat_map(|&b| self.blocks[b].body.iter().copied())
            .filter(|&i| inv[i as usize])
            .collect();
        if moving.len() < FOLD_CACHE_LEAST {
            return None;
        }

        // ---- Out of the loop, alike values merged ----
        let mut rep: HashMap<u32, u32> = HashMap::new();
        let mut by_key: HashMap<String, u32> = HashMap::new();
        let mut kept: Vec<u32> = Vec::with_capacity(moving.len());
        for &i in &moving {
            let mut op = self.insts[i as usize].op.clone();
            super::super::map_operands(&mut op, |v| {
                if let V::Inst(o) = *v
                    && let Some(&r) = rep.get(&o)
                {
                    *v = V::Inst(r);
                }
            });
            self.insts[i as usize].op = op;
            let inst = &self.insts[i as usize];
            let key = format!("{:?}|{:?}|{}", inst.ty, inst.op, inst.flags);
            match by_key.get(&key) {
                Some(&r) => {
                    rep.insert(i, r);
                }
                None => {
                    by_key.insert(key, i);
                    kept.push(i);
                }
            }
        }
        let moving_set: HashSet<u32> = moving.iter().copied().collect();
        for &b in &post {
            self.blocks[b].body.retain(|i| !moving_set.contains(i));
        }
        self.blocks[0].body.extend(kept.iter().copied());
        // Every use of a merged instruction names the one kept.
        if !rep.is_empty() {
            for b in 0..self.blocks.len() {
                let ids: Vec<u32> = self.blocks[b].phis.iter().chain(&self.blocks[b].body).copied().collect();
                for id in ids {
                    super::super::map_operands(&mut self.insts[id as usize].op, |v| {
                        if let V::Inst(o) = *v
                            && let Some(&r) = rep.get(&o)
                        {
                            *v = V::Inst(r);
                        }
                    });
                }
                if let Some(Term::CondBr(V::Inst(c), t, f)) = self.blocks[b].term
                    && let Some(&r) = rep.get(&c)
                {
                    self.blocks[b].term = Some(Term::CondBr(V::Inst(r), t, f));
                }
            }
        }
        let kept_set: HashSet<u32> = kept.iter().copied().collect();

        // ---- The values the loop still uses: words of shared memory ----
        let mut words: Vec<u32> = Vec::new();
        let mut word_of: HashMap<u32, u32> = HashMap::new();
        let mut note = |o: u32, words: &mut Vec<u32>| {
            if kept_set.contains(&o) && !word_of.contains_key(&o) {
                word_of.insert(o, words.len() as u32);
                words.push(o);
            }
        };
        for &b in &loop_blocks {
            for &u in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                for_each_operand(&self.insts[u as usize].op, |o| {
                    if let V::Inst(o) = o {
                        note(o, &mut words);
                    }
                });
            }
            if let Some(c) = cond_of(&self.blocks[b]) {
                note(c, &mut words);
            }
        }
        let i32t = self.int(32);
        let arr = self.array(words.len().max(1) as u32, i32t);
        let lds = self.global("lds", arr, 3);
        for (k, &w) in words.iter().enumerate() {
            let ty = self.insts[w as usize].ty;
            let v = match self.types[ty.0 as usize] {
                TypeDef::Float => self.cast(0, Cast::Bitcast, V::Inst(w), i32t),
                TypeDef::Int(1) => self.cast(0, Cast::ZExt, V::Inst(w), i32t),
                _ => V::Inst(w),
            };
            let at = self.i32(k as u32);
            let p = self.element(0, lds, at);
            self.store(0, p, v);
        }
        // One barrier with the shared-memory fence before the loop: a group is one warp, so it
        // only orders the words before their reads.
        let void = self.void();
        let bty = self.func_ty(void, vec![i32t, i32t]);
        self.ptr(bty);
        let barrier = self.function("dx.op.barrier", bty, Some(Attr::NoDuplicate), false);
        let (k80, mode) = (self.i32(80), self.i32(1 | 8));
        self.call(0, barrier, vec![k80, mode]);

        // ---- Reads back: one per value and block, before the block's first use ----
        // (block, word) -> the earliest place in the body (`len` for the end: joins of a
        // successor and the branch).
        let mut need: HashMap<(usize, u32), usize> = HashMap::new();
        for &b in &loop_blocks {
            let blk = &self.blocks[b];
            for &p in &blk.phis {
                if let Op::Phi(inc) = &self.insts[p as usize].op {
                    for &(v, from) in inc {
                        if let V::Inst(o) = v
                            && word_of.contains_key(&o)
                        {
                            let end = self.blocks[from].body.len();
                            let e = need.entry((from, o)).or_insert(end);
                            *e = (*e).min(end);
                        }
                    }
                }
            }
            for (pos, &u) in blk.body.iter().enumerate() {
                for_each_operand(&self.insts[u as usize].op, |o| {
                    if let V::Inst(o) = o
                        && word_of.contains_key(&o)
                    {
                        let e = need.entry((b, o)).or_insert(pos);
                        *e = (*e).min(pos);
                    }
                });
            }
            if let Some(c) = cond_of(blk)
                && word_of.contains_key(&c)
            {
                let end = blk.body.len();
                let e = need.entry((b, c)).or_insert(end);
                *e = (*e).min(end);
            }
        }
        let mut by_block: HashMap<usize, Vec<(usize, u32)>> = HashMap::new();
        for (&(b, o), &pos) in &need {
            by_block.entry(b).or_default().push((pos, o));
        }
        let mut read_back: HashMap<(usize, u32), V> = HashMap::new();
        let mut blocks_sorted: Vec<usize> = by_block.keys().copied().collect();
        blocks_sorted.sort_unstable();
        for b in blocks_sorted {
            let mut wants = by_block.remove(&b).unwrap_or_default();
            // From the last place to the first, so earlier places keep their index; for one
            // place, by word, for a fixed order.
            wants.sort_unstable_by(|x, y| y.0.cmp(&x.0).then(y.1.cmp(&x.1)));
            for (pos, o) in wants {
                let before = self.blocks[b].body.len();
                let at = self.i32(word_of[&o]);
                let p = self.element(b, lds, at);
                let word = self.load(b, p);
                let ty = self.insts[o as usize].ty;
                let v = match self.types[ty.0 as usize] {
                    TypeDef::Float => self.cast(b, Cast::Bitcast, word, ty),
                    TypeDef::Int(1) => {
                        let zero = self.i32(0);
                        self.cmp(b, pred::NE, word, zero)
                    }
                    _ => word,
                };
                let made: Vec<u32> = self.blocks[b].body.split_off(before);
                let tail: Vec<u32> = self.blocks[b].body.split_off(pos);
                self.blocks[b].body.extend(made);
                self.blocks[b].body.extend(tail);
                read_back.insert((b, o), v);
            }
        }
        // Every use in the loop takes its block's read (a join, its predecessor's).
        let made_reads: HashSet<u32> = read_back
            .values()
            .filter_map(|v| if let V::Inst(i) = *v { Some(i) } else { None })
            .collect();
        for &b in &loop_blocks {
            let phis = self.blocks[b].phis.clone();
            for p in phis {
                if let Op::Phi(inc) = &mut self.insts[p as usize].op {
                    for (v, from) in inc.iter_mut() {
                        if let V::Inst(o) = *v
                            && let Some(&r) = read_back.get(&(*from, o))
                        {
                            *v = r;
                        }
                    }
                }
            }
            let body = self.blocks[b].body.clone();
            for u in body {
                if made_reads.contains(&u) {
                    continue;
                }
                super::super::map_operands(&mut self.insts[u as usize].op, |v| {
                    if let V::Inst(o) = *v
                        && let Some(&r) = read_back.get(&(b, o))
                    {
                        *v = r;
                    }
                });
            }
            if let Some(Term::CondBr(V::Inst(c), t, f)) = self.blocks[b].term
                && let Some(&r) = read_back.get(&(b, c))
            {
                self.blocks[b].term = Some(Term::CondBr(r, t, f));
            }
        }
        let stats = FoldCache {
            moved: kept.len() as u32,
            merged: rep.len() as u32,
            words: words.len() as u32,
            reloads: read_back.len() as u32,
        };
        Some((lds, stats))
    }
}

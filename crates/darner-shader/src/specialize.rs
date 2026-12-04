//! Runtime CBV constant specialization and LRU variant cache
//! (`DARNER_CB_SPECIALIZE=1`).
//!
//! When a compute or pixel dispatch binds known static constant-buffer words
//! (for example lighting/shadow feature flags, quality permutation masks, or
//! branch mode toggles), `specialize_dxil_from_module` clones the DXIL module,
//! substitutes those CBV loads with literal constants, collapses constant
//! branches, and prunes dead code so downstream DXC/GPU ISA drops unused paths.

use std::collections::{BTreeMap, HashMap, VecDeque};

use crate::emit::bitcode::Module;

const MAX_VARIANTS_PER_SHADER: usize = 16;
const MAX_TOTAL_VARIANTS: usize = 256;

/// `DARNER_CB_SPECIALIZE=1` (off by default): enables runtime specialization of
/// constant-buffer switch words and bounded LRU variant caching.
pub fn cb_specialize_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("DARNER_CB_SPECIALIZE").is_some_and(|v| v == "1"))
}

/// One static 32-bit word observed in a root/table CBV slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CbvConstantWord {
    pub slot: u8,
    pub dword_offset: u32,
    pub value: u32,
}

/// Canonical cache key identifying a specialized shader variant.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CbvSpecializationKey {
    pub shader_hash: [u8; 16],
    pub words: Vec<CbvConstantWord>,
}

impl CbvSpecializationKey {
    pub fn new(shader_hash: [u8; 16], mut words: Vec<CbvConstantWord>) -> Self {
        words.sort_unstable();
        words.dedup();
        Self { shader_hash, words }
    }
}

/// Tracks constant-buffer dword values observed for a shader draw/dispatch site.
#[derive(Debug, Default, Clone)]
pub struct ObservedCbvSlots {
    observed: BTreeMap<(u8, u32), u32>,
}

impl ObservedCbvSlots {
    pub fn observe_const(&mut self, slot: u8, dword_offset: u32, value: u32) {
        self.observed.insert((slot, dword_offset), value);
    }

    pub fn words(&self) -> Vec<CbvConstantWord> {
        self.observed
            .iter()
            .map(|(&(slot, dword_offset), &value)| CbvConstantWord {
                slot,
                dword_offset,
                value,
            })
            .collect()
    }

    pub fn into_key(self, shader_hash: [u8; 16]) -> CbvSpecializationKey {
        CbvSpecializationKey::new(shader_hash, self.words())
    }
}

/// Result of specializing an IR/DXIL bitcode module against constant CBV words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecializedVariant {
    pub key: CbvSpecializationKey,
    pub bitcode: Vec<u8>,
    pub folded_loads: u32,
    pub pruned_branches: u32,
}

/// Clones `module`, substitutes any matching `(slot, dword_offset)` CBV loads,
/// folds constant branches, and emits compacted bitcode.
pub(crate) fn specialize_bitcode_module(
    module: &Module,
    key: &CbvSpecializationKey,
) -> SpecializedVariant {
    let mut specialized = module.clone();
    let tuples: Vec<(u8, u32, u32)> = key
        .words
        .iter()
        .map(|w| (w.slot, w.dword_offset, w.value))
        .collect();
    let (folded_loads, pruned_branches) = specialized.specialize_cbv_words(&tuples);
    SpecializedVariant {
        key: key.clone(),
        bitcode: specialized.write(),
        folded_loads,
        pruned_branches,
    }
}

/// Bounded per-shader and global LRU cache of specialized shader variants.
#[derive(Debug)]
pub struct SpecializationCache {
    max_per_shader: usize,
    max_total: usize,
    entries: HashMap<CbvSpecializationKey, Vec<u8>>,
    by_shader: HashMap<[u8; 16], VecDeque<CbvSpecializationKey>>,
    global_lru: VecDeque<CbvSpecializationKey>,
}

impl Default for SpecializationCache {
    fn default() -> Self {
        Self::new(MAX_VARIANTS_PER_SHADER, MAX_TOTAL_VARIANTS)
    }
}

impl SpecializationCache {
    pub fn new(max_per_shader: usize, max_total: usize) -> Self {
        Self {
            max_per_shader: max_per_shader.max(1),
            max_total: max_total.max(1),
            entries: HashMap::new(),
            by_shader: HashMap::new(),
            global_lru: VecDeque::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&mut self, key: &CbvSpecializationKey) -> Option<&[u8]> {
        if self.entries.contains_key(key) {
            self.touch_lru(key);
        }
        self.entries.get(key).map(Vec::as_slice)
    }

    pub fn insert(&mut self, key: CbvSpecializationKey, bytes: Vec<u8>) {
        if self.entries.contains_key(&key) {
            self.entries.insert(key.clone(), bytes);
            self.touch_lru(&key);
            return;
        }
        let shader_queue = self.by_shader.entry(key.shader_hash).or_default();
        while shader_queue.len() >= self.max_per_shader {
            if let Some(evict) = shader_queue.pop_front() {
                self.entries.remove(&evict);
                self.global_lru.retain(|k| k != &evict);
            }
        }
        while self.entries.len() >= self.max_total {
            if let Some(evict) = self.global_lru.pop_front() {
                self.entries.remove(&evict);
                if let Some(sq) = self.by_shader.get_mut(&evict.shader_hash) {
                    sq.retain(|k| k != &evict);
                    if sq.is_empty() {
                        self.by_shader.remove(&evict.shader_hash);
                    }
                }
            } else {
                break;
            }
        }
        self.by_shader
            .entry(key.shader_hash)
            .or_default()
            .push_back(key.clone());
        self.global_lru.push_back(key.clone());
        self.entries.insert(key, bytes);
    }

    fn touch_lru(&mut self, key: &CbvSpecializationKey) {
        self.global_lru.retain(|k| k != key);
        self.global_lru.push_back(key.clone());
        if let Some(sq) = self.by_shader.get_mut(&key.shader_hash) {
            sq.retain(|k| k != key);
            sq.push_back(key.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emit::bitcode::{Attr, Bin, Term, pred};

    fn build_branching_cbv_module(slot: u32) -> (Module, u32) {
        let mut m = Module::default();
        let void = m.void();
        let i1t = m.int(1);
        let i8t = m.int(8);
        let i32t = m.int(32);
        let handle = m.named_struct("dx.types.Handle", vec![m.ptr(i8t)]);
        let cb_ret = m.named_struct("dx.types.CBufRet.i32", vec![i32t; 4]);
        let create_ty = m.func_ty(handle, vec![i32t, i32t, i32t, i32t, i1t]);
        let create = m.function("dx.op.createHandle", create_ty, Some(Attr::ReadNone), false);
        let load_ty = m.func_ty(cb_ret, vec![i32t, handle, i32t]);
        let cb_load = m.function(
            "dx.op.cbufferLoadLegacy.i32",
            load_ty,
            Some(Attr::ReadOnly),
            false,
        );
        let sink_ty = m.func_ty(void, vec![i32t]);
        let sink = m.function("dx.op.bufferStore.i32", sink_ty, Some(Attr::NoUnwind), false);
        let main_ty = m.func_ty(void, vec![]);
        m.function("main", main_ty, None, true);

        let entry = m.new_block();
        let taken_blk = m.new_block();
        let skipped_blk = m.new_block();
        let merge_blk = m.new_block();

        let (k57, k2, kslot, k0, k59, kf) = (
            m.i32(57),
            m.i32(2),
            m.i32(slot),
            m.i32(0),
            m.i32(59),
            m.bool(false),
        );
        let h = m.call(entry, create, vec![k57, k2, kslot, k0, kf]);
        let row = m.call(entry, cb_load, vec![k59, h, k0]);
        let switch_word = m.extract(entry, row, 0);
        let cond = m.cmp(entry, pred::EQ, switch_word, m.i32(1));
        m.terminate(entry, Term::CondBr(cond, taken_blk, skipped_blk));

        let taken_val = m.i32(101);
        m.terminate(taken_blk, Term::Br(merge_blk));

        let heavy = m.bin(skipped_blk, Bin::Add, m.i32(200), m.i32(22));
        m.terminate(skipped_blk, Term::Br(merge_blk));

        let phi = m.phi(merge_blk, i32t);
        m.set_phi(phi, vec![(taken_val, taken_blk), (heavy, skipped_blk)]);
        m.call(merge_blk, sink, vec![phi]);
        m.terminate(merge_blk, Term::Ret);
        let baseline_len = m.write().len() as u32;
        (m, baseline_len)
    }

    #[test]
    fn specializes_matching_cbv_slot_and_prunes_dead_branch() {
        let (base, _) = build_branching_cbv_module(0);
        let mut obs = ObservedCbvSlots::default();
        obs.observe_const(0, 0, 1);
        let key = obs.into_key([0xAA; 16]);
        let specialized = specialize_bitcode_module(&base, &key);
        assert!(specialized.folded_loads >= 1);
        assert_eq!(specialized.pruned_branches, 1);

        // Unspecialized or non-matching slot keeps the branch intact.
        let mut wrong_obs = ObservedCbvSlots::default();
        wrong_obs.observe_const(3, 0, 1);
        let wrong_key = wrong_obs.into_key([0xAA; 16]);
        let unspecialized = specialize_bitcode_module(&base, &wrong_key);
        assert_eq!(unspecialized.folded_loads, 0);
        assert_eq!(unspecialized.pruned_branches, 0);
        assert!(specialized.bitcode.len() <= unspecialized.bitcode.len());
    }

    #[test]
    fn specialization_cache_enforces_per_shader_and_global_lru_limits() {
        let mut cache = SpecializationCache::new(2, 3);
        let make_key = |hash: u8, val: u32| {
            CbvSpecializationKey::new(
                [hash; 16],
                vec![CbvConstantWord {
                    slot: 0,
                    dword_offset: 0,
                    value: val,
                }],
            )
        };
        let k1 = make_key(1, 1);
        let k2 = make_key(1, 2);
        let k3 = make_key(1, 3);
        cache.insert(k1.clone(), vec![1]);
        cache.insert(k2.clone(), vec![2]);
        assert!(cache.get(&k1).is_some());
        cache.insert(k3.clone(), vec![3]);
        assert_eq!(cache.len(), 2);
        // k2 was the least-recently-used entry for shader 1 so it evicted first.
        assert!(cache.get(&k2).is_none());
        assert!(cache.get(&k1).is_some());
        assert!(cache.get(&k3).is_some());

        // Global cap evicts oldest across shaders.
        cache.insert(make_key(2, 1), vec![4]);
        cache.insert(make_key(3, 1), vec![5]);
        assert_eq!(cache.len(), 3);
    }
}

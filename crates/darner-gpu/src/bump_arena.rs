//! Thread-local pre-allocated per-frame bump arena (`FrameBumpArena`) for
//! zero-heap-churn hot-path command recording in `draw.rs` and `list/thin.rs`.
//!
//! Each recording thread receives a cache-line-aligned 256 KiB slab ring that
//! grows on demand and rewinds (`reset`) in O(1) without calling `free`/`malloc`.

use std::alloc::{Layout, alloc, dealloc};
use std::cell::RefCell;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

/// Default per-slab capacity (256 KiB, enough for a busy command-list batch).
pub(crate) const DEFAULT_SLAB_BYTES: usize = 256 << 10;

/// Global active frame epoch used to detect frame boundaries lazily on any thread.
static CURRENT_FRAME_EPOCH: AtomicU64 = AtomicU64::new(0);
static TOTAL_ARENA_BYTES: AtomicUsize = AtomicUsize::new(0);
static TOTAL_SLABS_ALLOCATED: AtomicU64 = AtomicU64::new(0);
static TOTAL_RESETS: AtomicU64 = AtomicU64::new(0);

/// Advances the global arena frame epoch; thread-local arenas automatically
/// rewind on their next access in a newer frame.
pub(crate) fn advance_frame_epoch(frame: u64) {
    CURRENT_FRAME_EPOCH.fetch_max(frame, Relaxed);
}

/// Snapshot of `(total_slab_bytes, slabs_allocated, resets)`.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn stats() -> (usize, u64, u64) {
    (
        TOTAL_ARENA_BYTES.load(Relaxed),
        TOTAL_SLABS_ALLOCATED.load(Relaxed),
        TOTAL_RESETS.load(Relaxed),
    )
}

struct Slab {
    ptr: NonNull<u8>,
    layout: Layout,
    cap: usize,
    used: usize,
}

impl Slab {
    fn new(min_bytes: usize) -> Option<Self> {
        let cap = min_bytes.max(DEFAULT_SLAB_BYTES).next_power_of_two();
        let layout = Layout::from_size_align(cap, 64).ok()?;
        // SAFETY: `cap >= DEFAULT_SLAB_BYTES > 0` and alignment 64 is a power of two.
        let raw = unsafe { alloc(layout) };
        let ptr = NonNull::new(raw)?;
        TOTAL_ARENA_BYTES.fetch_add(cap, Relaxed);
        TOTAL_SLABS_ALLOCATED.fetch_add(1, Relaxed);
        Some(Self { ptr, layout, cap, used: 0 })
    }

    #[inline]
    fn try_alloc(&mut self, size: usize, align: usize) -> Option<NonNull<u8>> {
        let base = self.ptr.as_ptr() as usize;
        let aligned = (base + self.used + (align - 1)) & !(align - 1);
        let new_used = (aligned - base).checked_add(size)?;
        if new_used > self.cap {
            return None;
        }
        self.used = new_used;
        // SAFETY: `aligned` is within `[base, base + self.cap)`.
        Some(unsafe { NonNull::new_unchecked(aligned as *mut u8) })
    }

    #[inline]
    fn reset(&mut self) {
        self.used = 0;
    }
}

impl Drop for Slab {
    fn drop(&mut self) {
        TOTAL_ARENA_BYTES.fetch_sub(self.cap, Relaxed);
        // SAFETY: `self.ptr` was allocated with `self.layout` via `std::alloc::alloc`.
        unsafe { dealloc(self.ptr.as_ptr(), self.layout) };
    }
}

/// Reusable linear allocator for short-lived per-draw and per-list slices.
pub(crate) struct FrameBumpArena {
    slabs: Vec<Slab>,
    active: usize,
    frame_epoch: u64,
}

impl Default for FrameBumpArena {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameBumpArena {
    pub(crate) fn new() -> Self {
        Self {
            slabs: Vec::with_capacity(4),
            active: 0,
            frame_epoch: CURRENT_FRAME_EPOCH.load(Relaxed),
        }
    }

    /// Rewinds all slabs to offset 0 while keeping their backing allocations.
    #[inline]
    pub(crate) fn reset(&mut self) {
        for slab in &mut self.slabs {
            slab.reset();
        }
        self.active = 0;
        TOTAL_RESETS.fetch_add(1, Relaxed);
    }

    /// Rewinds if the global frame epoch has advanced past this thread's last use.
    #[inline]
    pub(crate) fn sync_epoch(&mut self) {
        let now = CURRENT_FRAME_EPOCH.load(Relaxed);
        if now > self.frame_epoch {
            self.frame_epoch = now;
            self.reset();
        }
    }

    /// Returns total allocated bytes across all slabs currently held by this arena.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn capacity_bytes(&self) -> usize {
        self.slabs.iter().map(|s| s.cap).sum()
    }

    /// Returns bytes currently consumed since the last `reset`.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn used_bytes(&self) -> usize {
        self.slabs.iter().map(|s| s.used).sum()
    }

    /// Allocates raw bytes aligned to `align` (must be power of two).
    pub(crate) fn alloc_raw(&mut self, size: usize, align: usize) -> Option<NonNull<u8>> {
        let align = align.max(1).next_power_of_two();
        if size == 0 {
            return Some(NonNull::dangling());
        }
        if let Some(slab) = self.slabs.get_mut(self.active)
            && let Some(ptr) = slab.try_alloc(size, align)
        {
            return Some(ptr);
        }
        // Advance through any existing spare slabs before allocating a new slab.
        while self.active + 1 < self.slabs.len() {
            self.active += 1;
            self.slabs[self.active].reset();
            if let Some(ptr) = self.slabs[self.active].try_alloc(size, align) {
                return Some(ptr);
            }
        }
        let mut slab = Slab::new(size.saturating_add(align))?;
        let ptr = slab.try_alloc(size, align)?;
        self.slabs.push(slab);
        self.active = self.slabs.len() - 1;
        Some(ptr)
    }

    /// Copies `src` into arena memory and returns a mutable slice valid until
    /// the arena is next reset or dropped.
    pub(crate) fn copy_slice<T: Copy>(&mut self, src: &[T]) -> Option<&mut [T]> {
        if src.is_empty() {
            return Some(&mut []);
        }
        let bytes = std::mem::size_of_val(src);
        let align = align_of::<T>();
        let ptr = self.alloc_raw(bytes, align)?.as_ptr().cast::<T>();
        // SAFETY: `ptr` is non-null, aligned to `align_of::<T>()`, holds `src.len()`
        // elements, and does not overlap `src`.
        unsafe {
            std::ptr::copy_nonoverlapping(src.as_ptr(), ptr, src.len());
            Some(std::slice::from_raw_parts_mut(ptr, src.len()))
        }
    }
}

thread_local! {
    static TLS_ARENA: RefCell<FrameBumpArena> = RefCell::new(FrameBumpArena::new());
}

/// Runs `f` with the calling thread's persistent [`FrameBumpArena`] (automatically
/// rewound on frame transitions).
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn with_tls_arena<R>(f: impl FnOnce(&mut FrameBumpArena) -> R) -> R {
    TLS_ARENA.with(|arena| {
        let mut arena = arena.borrow_mut();
        arena.sync_epoch();
        f(&mut arena)
    })
}

/// Explicitly rewinds the calling thread's arena (for example, at command-list reset).
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn reset_tls_arena() {
    TLS_ARENA.with(|arena| arena.borrow_mut().reset());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arena_allocates_aligned_slices_and_rewinds_without_realloc() {
        let mut arena = FrameBumpArena::new();
        let s1 = arena.copy_slice(&[1u32, 2, 3, 4]).unwrap();
        assert_eq!(s1, &[1, 2, 3, 4]);
        let initial_cap = arena.capacity_bytes();
        assert!(initial_cap >= DEFAULT_SLAB_BYTES);

        // Large allocation spawns a second slab cleanly.
        let big = vec![0xABu8; DEFAULT_SLAB_BYTES + 1024];
        let s2 = arena.copy_slice(&big).unwrap();
        assert_eq!(s2.len(), big.len());
        assert_eq!(s2[big.len() - 1], 0xAB);
        let grown_cap = arena.capacity_bytes();
        assert!(grown_cap > initial_cap);

        // Reset keeps allocated capacity and rewinds usage to 0.
        arena.reset();
        assert_eq!(arena.used_bytes(), 0);
        assert_eq!(arena.capacity_bytes(), grown_cap);

        let s3 = arena.copy_slice(&[42u64; 8]).unwrap();
        assert_eq!(s3, &[42u64; 8]);
        assert_eq!(arena.capacity_bytes(), grown_cap);
    }

    #[test]
    fn tls_arena_rewinds_when_frame_epoch_advances() {
        advance_frame_epoch(1);
        let used_after_alloc = with_tls_arena(|a| {
            let _ = a.copy_slice(&[7u32; 64]);
            a.used_bytes()
        });
        assert!(used_after_alloc >= 256);
        advance_frame_epoch(2);
        let used_next_frame = with_tls_arena(|a| a.used_bytes());
        assert_eq!(used_next_frame, 0);
    }
}

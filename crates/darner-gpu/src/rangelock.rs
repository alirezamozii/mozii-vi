//! Sharded interval range lock (`DARNER_RANGE_LOCK`, [`crate::watch`]).
//!
//! Replaces the single global `Mutex<State>` bottleneck with 64 cache-line-aligned
//! 64 KiB page-bucket shards plus a lock-free atomic fast path (`ACTIVE_WRITE_SHARDS`
//! + per-shard `AtomicU32` reader counters) for uncontended single-shard reads.
//!
//! Readers of disjoint address ranges operate completely in parallel across
//! independent shards with zero shared-mutex contention, while writers acquire
//! `writer` (preserving single-writer serialization), broadcast `ACTIVE_WRITE_SHARDS`,
//! and wait only on shards whose ranges actually overlap the write set.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};

/// `[start, end)`.
pub(crate) type Range = (usize, usize);

/// The whole address space: what a reader or writer that names no range holds.
pub(crate) const ALL: Range = (0, usize::MAX);

const SHARDS: usize = 64;
const BUCKET_SHIFT: u32 = 16; // 64 KiB page buckets

#[repr(align(64))]
struct CachePaddedAtomicU32(AtomicU32);

impl CachePaddedAtomicU32 {
    const fn new() -> Self {
        Self(AtomicU32::new(0))
    }
}

#[repr(align(64))]
struct Shard {
    state: Mutex<ShardState>,
    changed: Condvar,
}

impl Shard {
    const fn new() -> Self {
        Self {
            state: Mutex::new(ShardState { writing: Vec::new(), reading: Vec::new() }),
            changed: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, ShardState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

struct ShardState {
    /// Sorted, disjoint ranges active in this shard during a write (empty when idle).
    writing: Vec<Range>,
    /// Slow-path / multi-shard readers currently holding ranges overlapping this shard.
    reading: Vec<(Range, u64)>,
}

pub(crate) struct RangeLock {
    shards: [Shard; SHARDS],
    /// Bitmask of shards currently claimed by the single active writer.
    active_write_shards: AtomicU64,
    /// Per-shard fast-path reader counts (lock-free when uncontended single-shard).
    fast_readers: [CachePaddedAtomicU32; SHARDS],
    next_ticket: AtomicU64,
    /// Held by the one active writer.
    writer: Mutex<()>,
}

#[inline]
fn meets(a: Range, b: Range) -> bool {
    a.0 < b.1 && b.0 < a.1
}

#[inline]
fn meets_any(ranges: &[Range], r: Range) -> bool {
    let i = ranges.partition_point(|w| w.1 <= r.0);
    ranges.get(i).is_some_and(|&w| meets(w, r))
}

/// Computes the 64-bit shard mask covered by half-open byte/page range `[r.0, r.1)`.
#[inline]
fn shard_mask(r: Range) -> u64 {
    if r.1 <= r.0 {
        return 1u64 << ((r.0 >> BUCKET_SHIFT) & (SHARDS - 1));
    }
    let first_bucket = r.0 >> BUCKET_SHIFT;
    let last_bucket = (r.1 - 1) >> BUCKET_SHIFT;
    let span = last_bucket.saturating_sub(first_bucket);
    if span >= SHARDS - 1 {
        return u64::MAX;
    }
    let mut mask = 0u64;
    for b in first_bucket..=last_bucket {
        mask |= 1u64 << (b & (SHARDS - 1));
    }
    mask
}

/// Computes the union shard mask across all disjoint write ranges.
fn write_shard_mask(ranges: &[Range]) -> u64 {
    let mut mask = 0u64;
    for &r in ranges {
        mask |= shard_mask(r);
        if mask == u64::MAX {
            break;
        }
    }
    mask
}

/// Sorted, empty ones dropped, those that touch or meet joined.
pub(crate) fn joined(ranges: &[Range]) -> Vec<Range> {
    let mut v: Vec<Range> = ranges.iter().copied().filter(|r| r.1 > r.0).collect();
    v.sort_unstable();
    let mut out: Vec<Range> = Vec::with_capacity(v.len());
    for r in v {
        match out.last_mut() {
            Some(last) if r.0 <= last.1 => last.1 = last.1.max(r.1),
            _ => out.push(r),
        }
    }
    out
}

/// `[at, at + len)`, cut at the end of the address space.
pub(crate) fn range(at: usize, len: usize) -> Range {
    (at, at.saturating_add(len))
}

impl RangeLock {
    pub(crate) const fn new() -> Self {
        RangeLock {
            shards: [const { Shard::new() }; SHARDS],
            active_write_shards: AtomicU64::new(0),
            fast_readers: [const { CachePaddedAtomicU32::new() }; SHARDS],
            next_ticket: AtomicU64::new(1),
            writer: Mutex::new(()),
        }
    }

    #[inline]
    fn try_fast_read(&self, r: Range) -> Option<RangeRead<'_>> {
        let mask = shard_mask(r);
        if mask.count_ones() != 1 {
            return None;
        }
        let shard = mask.trailing_zeros() as usize;
        if self.active_write_shards.load(Ordering::Acquire) & mask != 0 {
            return None;
        }
        self.fast_readers[shard].0.fetch_add(1, Ordering::SeqCst);
        if self.active_write_shards.load(Ordering::SeqCst) & mask == 0 {
            return Some(RangeRead {
                lock: self,
                ticket: 0,
                mask,
                fast_shard: shard as u8,
            });
        }
        // Writer claimed this shard concurrently; roll back cleanly and notify if waiting.
        if self.fast_readers[shard].0.fetch_sub(1, Ordering::SeqCst) == 1
            && self.active_write_shards.load(Ordering::SeqCst) & mask != 0
        {
            let _g = self.shards[shard].lock();
            self.shards[shard].changed.notify_all();
        }
        None
    }

    /// Shares `r` (not empty: an empty range is taken as one byte), waiting
    /// while the writer's ranges meet it.
    pub(crate) fn read(&self, r: Range) -> RangeRead<'_> {
        let r = (r.0, r.1.max(r.0.saturating_add(1)));
        if let Some(fast) = self.try_fast_read(r) {
            return fast;
        }
        let mask = shard_mask(r);
        let ticket = self.next_ticket.fetch_add(1, Ordering::Relaxed);
        loop {
            let mut blocked_shard = None;
            let mut entered_mask = 0u64;
            let mut remaining = mask;
            while remaining != 0 {
                let shard_idx = remaining.trailing_zeros() as usize;
                remaining &= remaining - 1;
                let shard = &self.shards[shard_idx];
                let mut g = shard.lock();
                if meets_any(&g.writing, r) {
                    blocked_shard = Some(shard_idx);
                    // Wait on this blocking shard after releasing earlier entered shards.
                    drop(g);
                    break;
                }
                g.reading.push((r, ticket));
                entered_mask |= 1u64 << shard_idx;
            }
            let Some(blk) = blocked_shard else {
                return RangeRead {
                    lock: self,
                    ticket,
                    mask,
                    fast_shard: u8::MAX,
                };
            };
            // Roll back any already-entered shards in ascending order before blocking.
            self.remove_ticket_from_mask(entered_mask, ticket, false);
            let mut g = self.shards[blk].lock();
            while meets_any(&g.writing, r) {
                g = self.shards[blk].changed.wait(g).unwrap_or_else(|e| e.into_inner());
            }
        }
    }

    /// [`read`](Self::read) if it needs no waiting.
    pub(crate) fn try_read(&self, r: Range) -> Option<RangeRead<'_>> {
        let r = (r.0, r.1.max(r.0.saturating_add(1)));
        if let Some(fast) = self.try_fast_read(r) {
            return Some(fast);
        }
        let mask = shard_mask(r);
        let ticket = self.next_ticket.fetch_add(1, Ordering::Relaxed);
        let mut entered_mask = 0u64;
        let mut remaining = mask;
        while remaining != 0 {
            let shard_idx = remaining.trailing_zeros() as usize;
            remaining &= remaining - 1;
            let mut g = self.shards[shard_idx].lock();
            if meets_any(&g.writing, r) {
                drop(g);
                self.remove_ticket_from_mask(entered_mask, ticket, false);
                return None;
            }
            g.reading.push((r, ticket));
            entered_mask |= 1u64 << shard_idx;
        }
        Some(RangeRead {
            lock: self,
            ticket,
            mask,
            fast_shard: u8::MAX,
        })
    }

    fn remove_ticket_from_mask(&self, mut mask: u64, ticket: u64, notify: bool) {
        while mask != 0 {
            let shard_idx = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            let shard = &self.shards[shard_idx];
            let mut g = shard.lock();
            let wake = if let Some(i) = g.reading.iter().position(|&(_, t)| t == ticket) {
                let (r, _) = g.reading.swap_remove(i);
                notify && meets_any(&g.writing, r)
            } else {
                false
            };
            drop(g);
            if wake {
                shard.changed.notify_all();
            }
        }
    }

    /// Holds `ranges` alone: waits for the writer before, then, with new
    /// readers that meet them kept out, for the readers that meet them.
    pub(crate) fn write(&self, ranges: &[Range]) -> RangeWrite<'_> {
        let writer = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        let ranges = joined(ranges);
        let write_mask = if ranges.is_empty() { 0 } else { write_shard_mask(&ranges) };
        if write_mask != 0 {
            self.active_write_shards.store(write_mask, Ordering::SeqCst);
            let mut m = write_mask;
            while m != 0 {
                let shard_idx = m.trailing_zeros() as usize;
                m &= m - 1;
                let shard = &self.shards[shard_idx];
                let mut g = shard.lock();
                debug_assert!(g.writing.is_empty());
                g.writing = ranges.clone();
                while g.reading.iter().any(|&(r, _)| meets_any(&g.writing, r))
                    || self.fast_readers[shard_idx].0.load(Ordering::SeqCst) > 0
                {
                    g = shard.changed.wait(g).unwrap_or_else(|e| e.into_inner());
                }
            }
        }
        RangeWrite {
            lock: self,
            write_mask,
            _writer: writer,
        }
    }

    /// Readers holding a range now (for tests and counts).
    #[cfg(test)]
    fn readers(&self) -> usize {
        let mut fast = 0usize;
        let mut tickets = std::collections::HashSet::new();
        for i in 0..SHARDS {
            fast += self.fast_readers[i].0.load(Ordering::Relaxed) as usize;
            let g = self.shards[i].lock();
            for &(_, t) in &g.reading {
                tickets.insert(t);
            }
        }
        fast + tickets.len()
    }
}

pub(crate) struct RangeRead<'a> {
    lock: &'a RangeLock,
    ticket: u64,
    mask: u64,
    fast_shard: u8,
}

impl Drop for RangeRead<'_> {
    fn drop(&mut self) {
        if (self.fast_shard as usize) < SHARDS {
            let shard_idx = self.fast_shard as usize;
            let prev = self.lock.fast_readers[shard_idx].0.fetch_sub(1, Ordering::SeqCst);
            if prev == 1 && (self.lock.active_write_shards.load(Ordering::SeqCst) & (1u64 << shard_idx)) != 0 {
                let _g = self.lock.shards[shard_idx].lock();
                self.lock.shards[shard_idx].changed.notify_all();
            }
            return;
        }
        self.lock.remove_ticket_from_mask(self.mask, self.ticket, true);
    }
}

pub(crate) struct RangeWrite<'a> {
    lock: &'a RangeLock,
    write_mask: u64,
    _writer: MutexGuard<'a, ()>,
}

impl Drop for RangeWrite<'_> {
    fn drop(&mut self) {
        let mut m = self.write_mask;
        while m != 0 {
            let shard_idx = m.trailing_zeros() as usize;
            m &= m - 1;
            self.lock.shards[shard_idx].lock().writing.clear();
        }
        if self.write_mask != 0 {
            self.lock.active_write_shards.store(0, Ordering::SeqCst);
            let mut m2 = self.write_mask;
            while m2 != 0 {
                let shard_idx = m2.trailing_zeros() as usize;
                m2 &= m2 - 1;
                self.lock.shards[shard_idx].changed.notify_all();
            }
        }
        // `_writer` goes after this: the next writer begins.
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    #[test]
    fn ranges_are_joined_sorted_and_apart() {
        assert_eq!(joined(&[(10, 20), (0, 5), (5, 7), (15, 30), (40, 40)]), vec![(0, 7), (10, 30)]);
        assert!(meets((0, 10), (9, 11)) && !meets((0, 10), (10, 11)));
    }

    #[test]
    fn joined_overlap_search_matches_the_linear_reference() {
        let ranges = joined(&[(30, 40), (10, 20), (20, 25), (50, 60), (70, 70)]);
        for a in 0..=65 {
            for b in a..=65 {
                let r = (a, b);
                assert_eq!(meets_any(&ranges, r), ranges.iter().any(|&w| meets(w, r)), "{r:?}");
            }
        }
        assert!(!meets_any(&[], ALL));
        assert!(meets_any(&ranges, ALL));
        assert!(!meets_any(&ranges, (usize::MAX, usize::MAX)));
    }

    #[test]
    fn a_reader_apart_from_the_writer_does_not_wait_and_one_that_meets_it_does() {
        let lock = RangeLock::new();
        let w = lock.write(&[(100, 200)]);
        assert!(lock.try_read((0, 100)).is_some());
        assert!(lock.try_read((200, 300)).is_some());
        assert!(lock.try_read((150, 151)).is_none());
        assert!(lock.try_read((0, 101)).is_none());
        assert!(lock.try_read(ALL).is_none());
        drop(w);
        assert!(lock.try_read((150, 151)).is_some());
    }

    #[test]
    fn a_writer_waits_for_readers_that_meet_it_and_not_for_others() {
        let lock = Arc::new(RangeLock::new());
        let apart = lock.read((0, 50));
        let meeting = lock.read((90, 110));
        let done = Arc::new(AtomicBool::new(false));
        let writer = {
            let (lock, done) = (lock.clone(), done.clone());
            std::thread::spawn(move || {
                let _w = lock.write(&[(100, 200)]);
                done.store(true, Ordering::SeqCst);
            })
        };
        std::thread::sleep(Duration::from_millis(50));
        assert!(!done.load(Ordering::SeqCst), "the writer went on past a reader of its range");
        assert!(lock.try_read((150, 160)).is_none());
        assert!(lock.try_read((300, 400)).is_some());
        drop(meeting);
        writer.join().unwrap();
        assert!(done.load(Ordering::SeqCst));
        drop(apart);
        assert_eq!(lock.readers(), 0);
    }

    #[test]
    fn writers_come_one_at_a_time_even_apart() {
        let lock = Arc::new(RangeLock::new());
        let inside = Arc::new(AtomicU32::new(0));
        let threads: Vec<_> = (0..4)
            .map(|k| {
                let (lock, inside) = (lock.clone(), inside.clone());
                std::thread::spawn(move || {
                    for _ in 0..200 {
                        let _w = lock.write(&[(k * 1000, k * 1000 + 10)]);
                        assert_eq!(inside.fetch_add(1, Ordering::SeqCst), 0);
                        std::hint::spin_loop();
                        inside.fetch_sub(1, Ordering::SeqCst);
                    }
                })
            })
            .collect();
        threads.into_iter().for_each(|t| t.join().unwrap());
    }

    fn xorshift(s: &mut u64) -> u64 {
        *s ^= *s << 13;
        *s ^= *s >> 7;
        *s ^= *s << 17;
        *s
    }

    #[test]
    fn a_reader_never_sees_a_page_in_the_middle_of_a_change() {
        const PAGES: usize = 64;
        const GAP: u64 = u64::MAX;
        let lock = Arc::new(RangeLock::new());
        let pages: Arc<Vec<AtomicU64>> = Arc::new((0..PAGES).map(|_| AtomicU64::new(0)).collect());
        let stop = Arc::new(AtomicBool::new(false));
        let during = Arc::new(AtomicU64::new(0));
        let changing = Arc::new(AtomicBool::new(false));
        let readers: Vec<_> = (0..6u64)
            .map(|k| {
                let (lock, pages, stop, during, changing) =
                    (lock.clone(), pages.clone(), stop.clone(), during.clone(), changing.clone());
                std::thread::spawn(move || {
                    let mut s = 0x9e37_79b9_7f4a_7c15u64 ^ (k + 1);
                    let next = xorshift;
                    let mut reads = 0u64;
                    while reads < 100 || !stop.load(Ordering::Relaxed) {
                        let a = (next(&mut s) as usize) % PAGES;
                        let n = 1 + (next(&mut s) as usize) % 8;
                        let r = (a, (a + n).min(PAGES));
                        let _held = if next(&mut s).is_multiple_of(4) {
                            match lock.try_read(r) {
                                Some(held) => held,
                                None => continue,
                            }
                        } else {
                            lock.read(r)
                        };
                        if changing.load(Ordering::SeqCst) {
                            during.fetch_add(1, Ordering::Relaxed);
                        }
                        for _ in 0..2 {
                            for p in r.0..r.1 {
                                assert_ne!(pages[p].load(Ordering::SeqCst), GAP, "page {p} read in its gap");
                            }
                            std::hint::spin_loop();
                        }
                        reads += 1;
                    }
                    reads
                })
            })
            .collect();
        let writers: Vec<_> = (0..2u64)
            .map(|k| {
                let (lock, pages, changing) = (lock.clone(), pages.clone(), changing.clone());
                std::thread::spawn(move || {
                    let mut s = 0x2545_f491_4f6c_dd1du64 ^ (k + 7);
                    let next = xorshift;
                    let started = Instant::now();
                    let mut changes = 0;
                    while changes < 3000 && started.elapsed() < Duration::from_secs(20) {
                        let ranges: Vec<Range> = (0..1 + next(&mut s) % 3)
                            .map(|_| {
                                let a = (next(&mut s) as usize) % PAGES;
                                (a, (a + 1 + (next(&mut s) as usize) % 4).min(PAGES))
                            })
                            .collect();
                        let _w = lock.write(&ranges);
                        changing.store(true, Ordering::SeqCst);
                        for &(a, b) in &ranges {
                            for p in a..b {
                                pages[p].store(GAP, Ordering::SeqCst);
                            }
                        }
                        for _ in 0..20 {
                            std::hint::spin_loop();
                        }
                        for &(a, b) in &ranges {
                            for p in a..b {
                                pages[p].store(changes + 1, Ordering::SeqCst);
                            }
                        }
                        changing.store(false, Ordering::SeqCst);
                        changes += 1;
                    }
                })
            })
            .collect();
        writers.into_iter().for_each(|t| t.join().unwrap());
        stop.store(true, Ordering::Relaxed);
        let reads: u64 = readers.into_iter().map(|t| t.join().unwrap()).sum();
        assert!(reads > 600);
        assert!(during.load(Ordering::Relaxed) > 0, "no read went on during a change apart from it");
        assert_eq!(lock.readers(), 0);
    }

    #[test]
    fn fast_path_disjoint_64k_buckets_scale_without_writer_stall() {
        let lock = Arc::new(RangeLock::new());
        // Writer holds shard 10 exclusively while 8 reader threads hammer shards 0..7 + shard 12.
        let _w = lock.write(&[(10 << BUCKET_SHIFT, (10 << BUCKET_SHIFT) + 4096)]);
        let total_reads = Arc::new(AtomicU64::new(0));
        let workers: Vec<_> = (0..8usize)
            .map(|tid| {
                let lock = lock.clone();
                let total_reads = total_reads.clone();
                let base = tid << BUCKET_SHIFT;
                std::thread::spawn(move || {
                    for _ in 0..1000 {
                        let _g = lock.read((base, base + 4096));
                        total_reads.fetch_add(1, Ordering::Relaxed);
                    }
                })
            })
            .collect();
        workers.into_iter().for_each(|t| t.join().unwrap());
        assert_eq!(total_reads.load(Ordering::Relaxed), 8000);
    }
}

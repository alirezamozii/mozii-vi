//! Partitioned Top-Level Acceleration Structure (PTLAS) planner (`DARNER_HW_RT_PTLAS=1`).
//!
//! Vice City's TLAS mixes tens of thousands of static city-block buildings and
//! terrain chunks (whose transforms never change across hundreds of frames) with
//! a few hundred dynamic actors (vehicles, pedestrians, weapons, moving doors).
//! Rebuilding a monolithic TLAS every frame re-sorts the entire static city.
//!
//! This module classifies instances into a spatial grid of `StaticCity` cells
//! (cached across frames and invalidated only when a cell's instance hash changes)
//! and a compact `DynamicActors` partition rebuilt every frame, matching the
//! DXR 1.2 / NVAPI Partitioned TLAS execution model and exposing pure partition
//! planning helpers so builds on DXR 1.1 drivers still track partition stability
//! and skip redundant work cleanly.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

/// Whether Partitioned TLAS planning & static-cell tracking is enabled
/// (`DARNER_HW_RT_PTLAS=1`, off by default).
pub(crate) fn enabled() -> bool {
    crate::asked_for!("DARNER_HW_RT_PTLAS")
}

/// Spatial cell width in world metres for `StaticCity` partitioning.
pub(crate) const STATIC_CELL_METRES: f32 = 128.0;

/// Which PTLAS partition an instance belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum InstancePartition {
    /// Static building / terrain / prop anchored in world cell `(cx, cz)`.
    StaticCity { cx: i32, cz: i32 },
    /// Moving vehicle, pedestrian, or skinned actor rebuilt every frame.
    DynamicActors,
}

/// Lightweight summary of one TLAS instance for partition classification.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct InstanceSummary {
    pub blas_va: u64,
    /// Translation `(tx, ty, tz)` extracted from the 3x4 row-major transform.
    pub position: [f32; 3],
    /// Whether the underlying BLAS is static (rehydrated or non-updatable) vs dynamic.
    pub blas_is_static: bool,
    /// Stable 64-bit hash of the 3x4 transform matrix + instance ID/mask.
    pub transform_hash: u64,
}

/// Computes the 64-bit FNV-1a hash of an instance's 3x4 transform + metadata words.
pub(crate) fn hash_instance_words(words: &[u32; 16]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &w in words {
        h ^= u64::from(w);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Classifies one instance into either a `StaticCity` spatial cell or `DynamicActors`.
pub(crate) fn classify_instance(inst: &InstanceSummary) -> InstancePartition {
    if !inst.blas_is_static {
        return InstancePartition::DynamicActors;
    }
    let cx = (inst.position[0] / STATIC_CELL_METRES).floor() as i32;
    let cz = (inst.position[2] / STATIC_CELL_METRES).floor() as i32;
    InstancePartition::StaticCity { cx, cz }
}

/// Per-frame PTLAS update plan produced by [`PartitionedTlasPlanner::plan_frame`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PartitionedTlasPlan {
    /// Total instances evaluated this frame.
    pub total_instances: usize,
    /// Static city cells unchanged since the previous frame (reused without rebuild).
    pub reused_static_cells: usize,
    /// Static city cells whose contents changed and must be rebuilt.
    pub dirty_static_cells: Vec<(i32, i32)>,
    /// Static city cells evicted because they no longer contain any instances.
    pub evicted_static_cells: Vec<(i32, i32)>,
    /// Number of dynamic actor instances placed in the per-frame dynamic partition.
    pub dynamic_instances: usize,
}

impl PartitionedTlasPlan {
    /// True if all static city partitions stayed valid and only dynamic actors need rebuilding.
    pub(crate) fn static_partitions_clean(&self) -> bool {
        self.dirty_static_cells.is_empty() && self.evicted_static_cells.is_empty()
    }
}

/// Tracks static spatial cell fingerprints across frames to detect which
/// PTLAS partitions can be reused verbatim vs rebuilt.
pub(crate) struct PartitionedTlasPlanner {
    /// `(cx, cz) -> (instance_count, xor/sum fingerprint of blas_va + transform_hash)`.
    cell_hashes: HashMap<(i32, i32), (usize, u64)>,
    frames_planned: AtomicU64,
    cells_reused_total: AtomicU64,
    cells_rebuilt_total: AtomicU64,
}

impl Default for PartitionedTlasPlanner {
    fn default() -> Self {
        Self::new()
    }
}

impl PartitionedTlasPlanner {
    pub(crate) fn new() -> Self {
        Self {
            cell_hashes: HashMap::new(),
            frames_planned: AtomicU64::new(0),
            cells_reused_total: AtomicU64::new(0),
            cells_rebuilt_total: AtomicU64::new(0),
        }
    }

    /// Computes which static cells changed and how many dynamic instances exist.
    pub(crate) fn plan_frame(&mut self, instances: &[InstanceSummary]) -> PartitionedTlasPlan {
        let mut next_cells: HashMap<(i32, i32), (usize, u64)> = HashMap::new();
        let mut dynamic_instances = 0usize;

        for inst in instances {
            match classify_instance(inst) {
                InstancePartition::DynamicActors => {
                    dynamic_instances += 1;
                }
                InstancePartition::StaticCity { cx, cz } => {
                    let entry = next_cells.entry((cx, cz)).or_insert((0, 0));
                    entry.0 += 1;
                    // Order-independent commutative mixing so instance reordering
                    // inside the same cell does not trigger a false rebuild.
                    let item_hash = inst
                        .blas_va
                        .wrapping_mul(0x9e37_79b9_7f4a_7c15)
                        ^ inst.transform_hash.rotate_left(17);
                    entry.1 = entry.1.wrapping_add(item_hash);
                }
            }
        }

        let mut reused_static_cells = 0usize;
        let mut dirty_static_cells = Vec::new();
        let mut evicted_static_cells = Vec::new();

        for (&cell, &sig) in &next_cells {
            if self.cell_hashes.get(&cell).copied() == Some(sig) {
                reused_static_cells += 1;
            } else {
                dirty_static_cells.push(cell);
            }
        }
        for &old_cell in self.cell_hashes.keys() {
            if !next_cells.contains_key(&old_cell) {
                evicted_static_cells.push(old_cell);
            }
        }

        dirty_static_cells.sort_unstable();
        evicted_static_cells.sort_unstable();
        self.cell_hashes = next_cells;

        self.frames_planned.fetch_add(1, Ordering::Relaxed);
        self.cells_reused_total
            .fetch_add(reused_static_cells as u64, Ordering::Relaxed);
        self.cells_rebuilt_total
            .fetch_add(dirty_static_cells.len() as u64, Ordering::Relaxed);

        PartitionedTlasPlan {
            total_instances: instances.len(),
            reused_static_cells,
            dirty_static_cells,
            evicted_static_cells,
            dynamic_instances,
        }
    }

    /// `(frames_planned, cells_reused_total, cells_rebuilt_total)`.
    #[allow(dead_code)]
    pub(crate) fn stats(&self) -> (u64, u64, u64) {
        (
            self.frames_planned.load(Ordering::Relaxed),
            self.cells_reused_total.load(Ordering::Relaxed),
            self.cells_rebuilt_total.load(Ordering::Relaxed),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn static_inst(blas_va: u64, x: f32, z: f32, hash: u64) -> InstanceSummary {
        InstanceSummary {
            blas_va,
            position: [x, 0.0, z],
            blas_is_static: true,
            transform_hash: hash,
        }
    }

    fn dyn_inst(blas_va: u64, x: f32, z: f32, hash: u64) -> InstanceSummary {
        InstanceSummary {
            blas_va,
            position: [x, 0.0, z],
            blas_is_static: false,
            transform_hash: hash,
        }
    }

    #[test]
    fn static_city_cells_reuse_across_frames_even_when_reordered() {
        let mut planner = PartitionedTlasPlanner::new();
        let frame1 = vec![
            static_inst(0x1000, 10.0, 20.0, 11),
            static_inst(0x2000, 50.0, 30.0, 22),
            static_inst(0x3000, 260.0, -10.0, 33),
            dyn_inst(0x4000, 12.0, 15.0, 44),
        ];
        let p1 = planner.plan_frame(&frame1);
        assert_eq!(p1.reused_static_cells, 0);
        assert_eq!(p1.dirty_static_cells, vec![(0, 0), (2, -1)]);
        assert_eq!(p1.dynamic_instances, 1);
        assert!(!p1.static_partitions_clean());

        // Frame 2: swap order of static instances in cell (0,0), move the dynamic car.
        let frame2 = vec![
            static_inst(0x2000, 50.0, 30.0, 22),
            static_inst(0x1000, 10.0, 20.0, 11),
            static_inst(0x3000, 260.0, -10.0, 33),
            dyn_inst(0x4000, 18.5, 22.0, 99),
        ];
        let p2 = planner.plan_frame(&frame2);
        assert_eq!(p2.reused_static_cells, 2);
        assert!(p2.static_partitions_clean());
        assert_eq!(p2.dynamic_instances, 1);

        // Frame 3: cell (2, -1) streams out; cell (0, 0) stays clean.
        let frame3 = vec![
            static_inst(0x1000, 10.0, 20.0, 11),
            static_inst(0x2000, 50.0, 30.0, 22),
        ];
        let p3 = planner.plan_frame(&frame3);
        assert_eq!(p3.reused_static_cells, 1);
        assert!(p3.dirty_static_cells.is_empty());
        assert_eq!(p3.evicted_static_cells, vec![(2, -1)]);
        assert_eq!(planner.stats(), (3, 3, 2));
    }

    #[test]
    fn instance_word_hash_changes_on_any_transform_or_mask_mutation() {
        let a = [1u32; 16];
        let mut b = a;
        b[12] ^= 0x0100_0000;
        assert_ne!(hash_instance_words(&a), hash_instance_words(&b));
    }
}

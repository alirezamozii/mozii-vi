//! L2-cache-aware compute kernel fusion planner (`DARNER_L2_FUSE=1`).
//!
//! Ada AD106 (RTX 4070 Laptop) provides 32 MiB of on-die L2 cache (`L2_CAPACITY_BYTES`).
//! When adjacent RDNA2 compute dispatches communicate strictly through small
//! producer->consumer UAV intermediates whose combined working set fits inside
//! L2 without indirect argument hazards or cross-group global sync barriers,
//! `plan_compute_fusion` groups them so the runtime can keep intermediates warm
//! in L2 and elide redundant device-wide UAV barriers.

use std::collections::{BTreeSet, HashSet};

/// AD106 (RTX 4070 Laptop) 32 MiB L2 cache capacity.
pub const L2_CAPACITY_BYTES: usize = 32 * 1024 * 1024;

/// `DARNER_L2_FUSE=1` (off by default): enables L2-cache-aware grouping of
/// adjacent producer-consumer compute dispatches.
pub fn l2_fuse_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("DARNER_L2_FUSE").is_some_and(|v| v == "1"))
}

/// Resource access pattern of a compute dispatch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessKind {
    Cbv,
    Srv,
    UavWrite,
    UavReadWrite,
}

/// One resource touched by a [`DispatchNode`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DispatchResource {
    pub resource_id: u64,
    pub access: AccessKind,
    pub working_set_bytes: usize,
}

/// Summary metadata of one compute dispatch submitted in sequence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DispatchNode {
    pub dispatch_id: u32,
    pub shader_hash: [u8; 16],
    pub thread_group: [u32; 3],
    pub groups: [u32; 3],
    pub resources: Vec<DispatchResource>,
    pub has_indirect_args: bool,
    pub has_cross_group_sync: bool,
}

impl DispatchNode {
    fn written_uavs(&self) -> HashSet<u64> {
        self.resources
            .iter()
            .filter(|r| matches!(r.access, AccessKind::UavWrite | AccessKind::UavReadWrite))
            .map(|r| r.resource_id)
            .collect()
    }

    fn read_resources(&self) -> HashSet<u64> {
        self.resources
            .iter()
            .filter(|r| matches!(r.access, AccessKind::Srv | AccessKind::UavReadWrite))
            .map(|r| r.resource_id)
            .collect()
    }
}

/// Group of adjacent dispatches that share an L2-resident producer-consumer
/// dependency chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FusionGroup {
    pub node_indices: Vec<usize>,
    pub shared_uavs: Vec<u64>,
    pub working_set_bytes: usize,
    pub barriers_elided: usize,
}

fn union_working_set<'a>(nodes: impl Iterator<Item = &'a DispatchNode>) -> usize {
    let mut by_id: std::collections::HashMap<u64, usize> = std::collections::HashMap::new();
    for node in nodes {
        for r in &node.resources {
            by_id
                .entry(r.resource_id)
                .and_modify(|sz| *sz = (*sz).max(r.working_set_bytes))
                .or_insert(r.working_set_bytes);
        }
    }
    by_id.values().copied().fold(0usize, usize::saturating_add)
}

/// Groups consecutive [`DispatchNode`] submissions when:
/// 1. Neither dispatch uses indirect args or cross-group global barriers.
/// 2. The successor reads at least one UAV written by the current group.
/// 3. The combined unique working set does not exceed `l2_budget_bytes`.
pub fn plan_compute_fusion(
    dispatches: &[DispatchNode],
    l2_budget_bytes: usize,
) -> Vec<FusionGroup> {
    if dispatches.is_empty() {
        return Vec::new();
    }
    let mut groups = Vec::new();
    let mut cur_indices = vec![0usize];
    let mut cur_written = dispatches[0].written_uavs();
    let mut shared = BTreeSet::new();
    let mut cur_bytes = union_working_set(std::iter::once(&dispatches[0]));

    for idx in 1..dispatches.len() {
        let prev = &dispatches[idx - 1];
        let next = &dispatches[idx];
        let reads = next.read_resources();
        let overlap: Vec<u64> = cur_written.intersection(&reads).copied().collect();
        let candidate_bytes =
            union_working_set(cur_indices.iter().map(|&i| &dispatches[i]).chain(std::iter::once(next)));
        let safe_to_merge = !prev.has_indirect_args
            && !prev.has_cross_group_sync
            && !next.has_indirect_args
            && !next.has_cross_group_sync
            && !overlap.is_empty()
            && candidate_bytes <= l2_budget_bytes;

        if safe_to_merge {
            cur_indices.push(idx);
            shared.extend(overlap);
            cur_written.extend(next.written_uavs());
            cur_bytes = candidate_bytes;
        } else {
            groups.push(FusionGroup {
                barriers_elided: cur_indices.len().saturating_sub(1),
                node_indices: std::mem::take(&mut cur_indices),
                shared_uavs: shared.iter().copied().collect(),
                working_set_bytes: cur_bytes,
            });
            cur_indices.push(idx);
            cur_written = next.written_uavs();
            shared.clear();
            cur_bytes = union_working_set(std::iter::once(next));
        }
    }

    groups.push(FusionGroup {
        barriers_elided: cur_indices.len().saturating_sub(1),
        node_indices: cur_indices,
        shared_uavs: shared.into_iter().collect(),
        working_set_bytes: cur_bytes,
    });
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: u32, resources: Vec<DispatchResource>, indirect: bool) -> DispatchNode {
        DispatchNode {
            dispatch_id: id,
            shader_hash: [id as u8; 16],
            thread_group: [64, 1, 1],
            groups: [120, 1, 1],
            resources,
            has_indirect_args: indirect,
            has_cross_group_sync: false,
        }
    }

    #[test]
    fn merges_producer_consumer_chain_within_ad106_l2_budget() {
        let d0 = node(
            0,
            vec![
                DispatchResource {
                    resource_id: 10,
                    access: AccessKind::Srv,
                    working_set_bytes: 8 << 20,
                },
                DispatchResource {
                    resource_id: 20,
                    access: AccessKind::UavWrite,
                    working_set_bytes: 4 << 20,
                },
            ],
            false,
        );
        let d1 = node(
            1,
            vec![
                DispatchResource {
                    resource_id: 20,
                    access: AccessKind::Srv,
                    working_set_bytes: 4 << 20,
                },
                DispatchResource {
                    resource_id: 30,
                    access: AccessKind::UavWrite,
                    working_set_bytes: 8 << 20,
                },
            ],
            false,
        );
        let plan = plan_compute_fusion(&[d0, d1], L2_CAPACITY_BYTES);
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].node_indices, vec![0, 1]);
        assert_eq!(plan[0].shared_uavs, vec![20]);
        assert_eq!(plan[0].working_set_bytes, 20 << 20);
        assert_eq!(plan[0].barriers_elided, 1);
    }

    #[test]
    fn splits_when_working_set_exceeds_l2_or_indirect_hazard_present() {
        let big0 = node(
            0,
            vec![DispatchResource {
                resource_id: 1,
                access: AccessKind::UavWrite,
                working_set_bytes: 20 << 20,
            }],
            false,
        );
        let big1 = node(
            1,
            vec![
                DispatchResource {
                    resource_id: 1,
                    access: AccessKind::Srv,
                    working_set_bytes: 20 << 20,
                },
                DispatchResource {
                    resource_id: 2,
                    access: AccessKind::UavWrite,
                    working_set_bytes: 16 << 20,
                },
            ],
            false,
        );
        let plan_over = plan_compute_fusion(&[big0, big1], L2_CAPACITY_BYTES);
        assert_eq!(plan_over.len(), 2, "36 MiB > 32 MiB AD106 L2 must not merge");

        let small0 = node(
            0,
            vec![DispatchResource {
                resource_id: 5,
                access: AccessKind::UavWrite,
                working_set_bytes: 2 << 20,
            }],
            false,
        );
        let small1_indirect = node(
            1,
            vec![DispatchResource {
                resource_id: 5,
                access: AccessKind::Srv,
                working_set_bytes: 2 << 20,
            }],
            true,
        );
        let plan_ind = plan_compute_fusion(&[small0, small1_indirect], L2_CAPACITY_BYTES);
        assert_eq!(plan_ind.len(), 2, "indirect dispatch args prevent fusion");
    }
}

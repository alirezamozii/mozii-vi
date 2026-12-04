//! Host D3D12 resource barrier construction (`transition`, `uav_barrier`,
//! `scoped_uav_barriers`) and the Enhanced Barriers translation surface
//! (`DARNER_ENHANCED_BARRIERS=1`, completed in Batch 3).

use super::*;

/// Legacy resource-state transition barrier borrowing `resource` without
/// modifying its COM reference count.
pub(crate) fn transition(
    resource: &ID3D12Resource,
    before: D3D12_RESOURCE_STATES,
    after: D3D12_RESOURCE_STATES,
) -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                // SAFETY: a borrowed pointer; the barrier never releases it.
                pResource: unsafe { std::mem::transmute_copy(resource) },
                Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                StateBefore: before,
                StateAfter: after,
            }),
        },
    }
}

/// Resource-scoped UAV barrier borrowing `resource` without altering its COM refcount.
pub(crate) fn uav_barrier(resource: &ID3D12Resource) -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER {
                // SAFETY: a borrowed pointer; the barrier never releases it.
                pResource: unsafe { std::mem::transmute_copy(resource) },
            }),
        },
    }
}

/// Builds deduplicated resource-scoped UAV barriers (by COM pointer identity),
/// preserving first-seen order.
pub(crate) fn scoped_uav_barriers<'a>(
    resources: impl IntoIterator<Item = &'a ID3D12Resource>,
) -> Vec<D3D12_RESOURCE_BARRIER> {
    let mut seen: Vec<*mut std::ffi::c_void> = Vec::new();
    let mut barriers: Vec<D3D12_RESOURCE_BARRIER> = Vec::new();
    for res in resources {
        let raw = res.as_raw();
        if !seen.contains(&raw) {
            seen.push(raw);
            barriers.push(uav_barrier(res));
        }
    }
    barriers
}

/// Whether Enhanced Barriers (`ID3D12GraphicsCommandList7::Barrier`) should be
/// used instead of legacy `ResourceBarrier` (`DARNER_ENHANCED_BARRIERS=1`,
/// hardware-gated via `Options12::EnhancedBarriersSupported`).
#[inline]
pub(crate) fn enhanced_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        crate::asked_for!("DARNER_ENHANCED_BARRIERS")
            && crate::host::host().is_some_and(|h| h.device_caps().enhanced_barriers)
    })
}

/// Decoded Enhanced Barrier `(Sync, Access, Layout)` tuple for a legacy
/// `D3D12_RESOURCE_STATES` value (including composite read/buffer bitmasks).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EnhancedMapping {
    pub(crate) sync: D3D12_BARRIER_SYNC,
    pub(crate) access: D3D12_BARRIER_ACCESS,
    pub(crate) layout: D3D12_BARRIER_LAYOUT,
}

/// Maps a legacy `D3D12_RESOURCE_STATES` bitmask into Enhanced Barrier
/// `(Sync, Access, Layout)` coordinates for both buffers and textures.
pub(crate) fn map_legacy_state(state: D3D12_RESOURCE_STATES) -> EnhancedMapping {
    if state == D3D12_RESOURCE_STATE_COMMON {
        return EnhancedMapping {
            sync: D3D12_BARRIER_SYNC_NONE,
            access: D3D12_BARRIER_ACCESS_NO_ACCESS,
            layout: D3D12_BARRIER_LAYOUT_COMMON,
        };
    }
    if state == D3D12_RESOURCE_STATE_RENDER_TARGET {
        return EnhancedMapping {
            sync: D3D12_BARRIER_SYNC_RENDER_TARGET,
            access: D3D12_BARRIER_ACCESS_RENDER_TARGET,
            layout: D3D12_BARRIER_LAYOUT_RENDER_TARGET,
        };
    }
    if state == D3D12_RESOURCE_STATE_UNORDERED_ACCESS {
        return EnhancedMapping {
            sync: D3D12_BARRIER_SYNC_ALL_SHADING,
            access: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
            layout: D3D12_BARRIER_LAYOUT_UNORDERED_ACCESS,
        };
    }
    if state == D3D12_RESOURCE_STATE_DEPTH_WRITE {
        return EnhancedMapping {
            sync: D3D12_BARRIER_SYNC_DEPTH_STENCIL,
            access: D3D12_BARRIER_ACCESS_DEPTH_STENCIL_WRITE,
            layout: D3D12_BARRIER_LAYOUT_DEPTH_STENCIL_WRITE,
        };
    }
    if state == D3D12_RESOURCE_STATE_DEPTH_READ {
        return EnhancedMapping {
            sync: D3D12_BARRIER_SYNC_DEPTH_STENCIL,
            access: D3D12_BARRIER_ACCESS_DEPTH_STENCIL_READ,
            layout: D3D12_BARRIER_LAYOUT_DEPTH_STENCIL_READ,
        };
    }
    if state == D3D12_RESOURCE_STATE_COPY_DEST {
        return EnhancedMapping {
            sync: D3D12_BARRIER_SYNC_COPY,
            access: D3D12_BARRIER_ACCESS_COPY_DEST,
            layout: D3D12_BARRIER_LAYOUT_COPY_DEST,
        };
    }
    if state == D3D12_RESOURCE_STATE_COPY_SOURCE {
        return EnhancedMapping {
            sync: D3D12_BARRIER_SYNC_COPY,
            access: D3D12_BARRIER_ACCESS_COPY_SOURCE,
            layout: D3D12_BARRIER_LAYOUT_COPY_SOURCE,
        };
    }
    if state == D3D12_RESOURCE_STATE_RESOLVE_DEST {
        return EnhancedMapping {
            sync: D3D12_BARRIER_SYNC_RESOLVE,
            access: D3D12_BARRIER_ACCESS_RESOLVE_DEST,
            layout: D3D12_BARRIER_LAYOUT_RESOLVE_DEST,
        };
    }
    if state == D3D12_RESOURCE_STATE_RESOLVE_SOURCE {
        return EnhancedMapping {
            sync: D3D12_BARRIER_SYNC_RESOLVE,
            access: D3D12_BARRIER_ACCESS_RESOLVE_SOURCE,
            layout: D3D12_BARRIER_LAYOUT_RESOLVE_SOURCE,
        };
    }
    if state == D3D12_RESOURCE_STATE_SHADING_RATE_SOURCE {
        return EnhancedMapping {
            sync: D3D12_BARRIER_SYNC_PIXEL_SHADING,
            access: D3D12_BARRIER_ACCESS_SHADING_RATE_SOURCE,
            layout: D3D12_BARRIER_LAYOUT_SHADING_RATE_SOURCE,
        };
    }
    if state == D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE {
        return EnhancedMapping {
            sync: D3D12_BARRIER_SYNC_RAYTRACING | D3D12_BARRIER_SYNC_BUILD_RAYTRACING_ACCELERATION_STRUCTURE,
            access: D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_READ,
            layout: D3D12_BARRIER_LAYOUT_COMMON,
        };
    }
    if state == D3D12_RESOURCE_STATE_VERTEX_AND_CONSTANT_BUFFER {
        return EnhancedMapping {
            sync: D3D12_BARRIER_SYNC_VERTEX_SHADING | D3D12_BARRIER_SYNC_ALL_SHADING,
            access: D3D12_BARRIER_ACCESS_VERTEX_BUFFER | D3D12_BARRIER_ACCESS_CONSTANT_BUFFER,
            layout: D3D12_BARRIER_LAYOUT_GENERIC_READ,
        };
    }
    if state == D3D12_RESOURCE_STATE_INDEX_BUFFER {
        return EnhancedMapping {
            sync: D3D12_BARRIER_SYNC_INDEX_INPUT,
            access: D3D12_BARRIER_ACCESS_INDEX_BUFFER,
            layout: D3D12_BARRIER_LAYOUT_GENERIC_READ,
        };
    }
    if state == D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT {
        return EnhancedMapping {
            sync: D3D12_BARRIER_SYNC_EXECUTE_INDIRECT,
            access: D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT,
            layout: D3D12_BARRIER_LAYOUT_GENERIC_READ,
        };
    }
    if state == D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE
        || state == D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE
        || state == (D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE | D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE)
    {
        return EnhancedMapping {
            sync: D3D12_BARRIER_SYNC_ALL_SHADING,
            access: D3D12_BARRIER_ACCESS_SHADER_RESOURCE,
            layout: D3D12_BARRIER_LAYOUT_SHADER_RESOURCE,
        };
    }
    if state == D3D12_RESOURCE_STATE_GENERIC_READ {
        return EnhancedMapping {
            sync: D3D12_BARRIER_SYNC_ALL_SHADING | D3D12_BARRIER_SYNC_COPY | D3D12_BARRIER_SYNC_INDEX_INPUT | D3D12_BARRIER_SYNC_EXECUTE_INDIRECT,
            access: D3D12_BARRIER_ACCESS_SHADER_RESOURCE
                | D3D12_BARRIER_ACCESS_COPY_SOURCE
                | D3D12_BARRIER_ACCESS_VERTEX_BUFFER
                | D3D12_BARRIER_ACCESS_CONSTANT_BUFFER
                | D3D12_BARRIER_ACCESS_INDEX_BUFFER
                | D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT,
            layout: D3D12_BARRIER_LAYOUT_GENERIC_READ,
        };
    }
    if state == D3D12_RESOURCE_STATE_PRESENT {
        return EnhancedMapping {
            sync: D3D12_BARRIER_SYNC_NONE,
            access: D3D12_BARRIER_ACCESS_NO_ACCESS,
            layout: D3D12_BARRIER_LAYOUT_PRESENT,
        };
    }
    // Composite read states (e.g. shader resource + indirect/copy source).
    if (state & !D3D12_RESOURCE_STATE_GENERIC_READ) == D3D12_RESOURCE_STATES(0) {
        let mut sync = D3D12_BARRIER_SYNC_NONE;
        let mut access = D3D12_BARRIER_ACCESS_NO_ACCESS;
        if state.contains(D3D12_RESOURCE_STATE_VERTEX_AND_CONSTANT_BUFFER) {
            sync |= D3D12_BARRIER_SYNC_ALL_SHADING;
            access |= D3D12_BARRIER_ACCESS_VERTEX_BUFFER | D3D12_BARRIER_ACCESS_CONSTANT_BUFFER;
        }
        if state.contains(D3D12_RESOURCE_STATE_INDEX_BUFFER) {
            sync |= D3D12_BARRIER_SYNC_INDEX_INPUT;
            access |= D3D12_BARRIER_ACCESS_INDEX_BUFFER;
        }
        if state.contains(D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE) {
            sync |= D3D12_BARRIER_SYNC_ALL_SHADING;
            access |= D3D12_BARRIER_ACCESS_SHADER_RESOURCE;
        }
        if state.contains(D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE) {
            sync |= D3D12_BARRIER_SYNC_PIXEL_SHADING;
            access |= D3D12_BARRIER_ACCESS_SHADER_RESOURCE;
        }
        if state.contains(D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT) {
            sync |= D3D12_BARRIER_SYNC_EXECUTE_INDIRECT;
            access |= D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT;
        }
        if state.contains(D3D12_RESOURCE_STATE_COPY_SOURCE) {
            sync |= D3D12_BARRIER_SYNC_COPY;
            access |= D3D12_BARRIER_ACCESS_COPY_SOURCE;
        }
        return EnhancedMapping {
            sync,
            access,
            layout: D3D12_BARRIER_LAYOUT_GENERIC_READ,
        };
    }
    EnhancedMapping {
        sync: D3D12_BARRIER_SYNC_ALL,
        access: D3D12_BARRIER_ACCESS_COMMON,
        layout: D3D12_BARRIER_LAYOUT_COMMON,
    }
}

/// Coalesced Enhanced Barrier staging batch shared between `host/barriers.rs`
/// and command-list barrier emission.
#[derive(Default)]
pub(crate) struct EnhancedBatch {
    pub(crate) globals: Vec<D3D12_GLOBAL_BARRIER>,
    pub(crate) buffers: Vec<D3D12_BUFFER_BARRIER>,
    pub(crate) textures: Vec<D3D12_TEXTURE_BARRIER>,
}

impl EnhancedBatch {
    /// Returns true if no barriers are queued in this batch.
    pub(crate) fn is_empty(&self) -> bool {
        self.globals.is_empty() && self.buffers.is_empty() && self.textures.is_empty()
    }

    /// Clears all staged barriers for reuse without releasing capacity.
    pub(crate) fn clear(&mut self) {
        self.globals.clear();
        self.buffers.clear();
        self.textures.clear();
    }

    /// Translates and stages a legacy resource transition (`buffer_known`: `Some(true)`
    /// for buffer, `Some(false)` for texture, `None` queries `GetDesc()`).
    ///
    /// # Safety
    /// `resource` must stay alive until [`Self::flush`] completes on the command list.
    pub(crate) unsafe fn stage_transition(
        &mut self,
        resource: &ID3D12Resource,
        subresource: u32,
        before: D3D12_RESOURCE_STATES,
        after: D3D12_RESOURCE_STATES,
        buffer_known: Option<bool>,
    ) {
        if before == after {
            return;
        }
        let b = map_legacy_state(before);
        let a = map_legacy_state(after);
        let is_buf = buffer_known.unwrap_or_else(|| {
            // SAFETY: live `ID3D12Resource`.
            unsafe { resource.GetDesc() }.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER
        });
        if is_buf {
            self.buffers.push(D3D12_BUFFER_BARRIER {
                SyncBefore: b.sync,
                SyncAfter: a.sync,
                AccessBefore: b.access,
                AccessAfter: a.access,
                // SAFETY: borrowed COM pointer; never dropped here.
                pResource: unsafe { std::mem::transmute_copy(resource) },
                Offset: 0,
                Size: u64::MAX,
            });
        } else {
            let range = if subresource == D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES {
                D3D12_BARRIER_SUBRESOURCE_RANGE {
                    IndexOrFirstMipLevel: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                    NumMipLevels: 0,
                    FirstArraySlice: 0,
                    NumArraySlices: 0,
                    FirstPlane: 0,
                    NumPlanes: 0,
                }
            } else {
                D3D12_BARRIER_SUBRESOURCE_RANGE {
                    IndexOrFirstMipLevel: subresource,
                    NumMipLevels: 1,
                    FirstArraySlice: 0,
                    NumArraySlices: 1,
                    FirstPlane: 0,
                    NumPlanes: 1,
                }
            };
            self.textures.push(D3D12_TEXTURE_BARRIER {
                SyncBefore: b.sync,
                SyncAfter: a.sync,
                AccessBefore: b.access,
                AccessAfter: a.access,
                LayoutBefore: b.layout,
                LayoutAfter: a.layout,
                // SAFETY: borrowed COM pointer; never dropped here.
                pResource: unsafe { std::mem::transmute_copy(resource) },
                Subresources: range,
                Flags: D3D12_TEXTURE_BARRIER_FLAG_NONE,
            });
        }
    }

    /// Emits all staged barrier groups into `list7` and clears the batch.
    ///
    /// # Safety
    /// `list7` must be an open command list and every referenced `ID3D12Resource`
    /// must stay alive for the lifetime of `list7`.
    pub(crate) unsafe fn flush(&mut self, list7: &ID3D12GraphicsCommandList7) {
        if self.is_empty() {
            return;
        }
        let mut groups: [D3D12_BARRIER_GROUP; 3] = [D3D12_BARRIER_GROUP::default(); 3];
        let mut count = 0usize;
        if !self.globals.is_empty() {
            groups[count] = D3D12_BARRIER_GROUP {
                Type: D3D12_BARRIER_TYPE_GLOBAL,
                NumBarriers: self.globals.len() as u32,
                Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: self.globals.as_ptr() },
            };
            count += 1;
        }
        if !self.buffers.is_empty() {
            groups[count] = D3D12_BARRIER_GROUP {
                Type: D3D12_BARRIER_TYPE_BUFFER,
                NumBarriers: self.buffers.len() as u32,
                Anonymous: D3D12_BARRIER_GROUP_0 { pBufferBarriers: self.buffers.as_ptr() },
            };
            count += 1;
        }
        if !self.textures.is_empty() {
            groups[count] = D3D12_BARRIER_GROUP {
                Type: D3D12_BARRIER_TYPE_TEXTURE,
                NumBarriers: self.textures.len() as u32,
                Anonymous: D3D12_BARRIER_GROUP_0 { pTextureBarriers: self.textures.as_ptr() },
            };
            count += 1;
        }
        crate::barstat::enhanced(self.globals.len(), self.buffers.len(), self.textures.len());
        // SAFETY: group pointers point into `self` buffers that stay valid for the call.
        unsafe { list7.Barrier(&groups[..count]) };
        self.clear();
    }
}

thread_local! {
    static TLS_BATCH: std::cell::RefCell<EnhancedBatch> = std::cell::RefCell::new(EnhancedBatch::default());
}

/// Emits legacy `barriers` through Enhanced Barriers (`ID3D12GraphicsCommandList7::Barrier`)
/// when `DARNER_ENHANCED_BARRIERS=1` and hardware supports it; otherwise falls back to
/// `ResourceBarrier` via [`crate::barstat::rb`].
///
/// # Safety
/// `host_list` must be open and every resource referenced by `barriers` must be live.
pub(crate) unsafe fn emit_barriers(host_list: &HostList, barriers: &[D3D12_RESOURCE_BARRIER]) {
    if barriers.is_empty() {
        return;
    }
    if enhanced_enabled()
        && let Some(list7) = host_list.list7()
    {
        let all_supported = barriers.iter().all(|b| {
            matches!(b.Type, D3D12_RESOURCE_BARRIER_TYPE_TRANSITION | D3D12_RESOURCE_BARRIER_TYPE_UAV)
        });
        if all_supported {
            TLS_BATCH.with(|cell| {
                let mut batch = cell.borrow_mut();
                batch.clear();
                for b in barriers {
                    match b.Type {
                        D3D12_RESOURCE_BARRIER_TYPE_TRANSITION => {
                            // SAFETY: union variant matches `b.Type`.
                            let tr = unsafe { &b.Anonymous.Transition };
                            if let Some(res) = tr.pResource.as_ref() {
                                // SAFETY: borrowed live resource for this batch flush.
                                unsafe {
                                    batch.stage_transition(res, tr.Subresource, tr.StateBefore, tr.StateAfter, None);
                                }
                            }
                        }
                        D3D12_RESOURCE_BARRIER_TYPE_UAV => {
                            // SAFETY: union variant matches `b.Type`.
                            let uav = unsafe { &b.Anonymous.UAV };
                            match uav.pResource.as_ref() {
                                None => batch.globals.push(D3D12_GLOBAL_BARRIER {
                                    SyncBefore: D3D12_BARRIER_SYNC_ALL_SHADING,
                                    SyncAfter: D3D12_BARRIER_SYNC_ALL_SHADING,
                                    AccessBefore: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
                                    AccessAfter: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
                                }),
                                Some(res) => {
                                    // SAFETY: live resource; query dimension.
                                    let is_buf = unsafe { res.GetDesc() }.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER;
                                    if is_buf {
                                        batch.buffers.push(D3D12_BUFFER_BARRIER {
                                            SyncBefore: D3D12_BARRIER_SYNC_ALL_SHADING,
                                            SyncAfter: D3D12_BARRIER_SYNC_ALL_SHADING,
                                            AccessBefore: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
                                            AccessAfter: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
                                            // SAFETY: borrowed pointer.
                                            pResource: unsafe { std::mem::transmute_copy(res) },
                                            Offset: 0,
                                            Size: u64::MAX,
                                        });
                                    } else {
                                        batch.textures.push(D3D12_TEXTURE_BARRIER {
                                            SyncBefore: D3D12_BARRIER_SYNC_ALL_SHADING,
                                            SyncAfter: D3D12_BARRIER_SYNC_ALL_SHADING,
                                            AccessBefore: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
                                            AccessAfter: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
                                            LayoutBefore: D3D12_BARRIER_LAYOUT_UNORDERED_ACCESS,
                                            LayoutAfter: D3D12_BARRIER_LAYOUT_UNORDERED_ACCESS,
                                            // SAFETY: borrowed pointer.
                                            pResource: unsafe { std::mem::transmute_copy(res) },
                                            Subresources: D3D12_BARRIER_SUBRESOURCE_RANGE {
                                                IndexOrFirstMipLevel: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                                                ..Default::default()
                                            },
                                            Flags: D3D12_TEXTURE_BARRIER_FLAG_NONE,
                                        });
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
                // SAFETY: `list7` is open and every pointer stays valid through `flush`.
                unsafe { batch.flush(list7) };
            });
            return;
        }
    }
    // SAFETY: caller guarantees `host_list.list` and `barriers` are valid.
    unsafe { crate::barstat::rb(&host_list.list, barriers) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_states_map_to_enhanced_sync_access_layout() {
        let rt = map_legacy_state(D3D12_RESOURCE_STATE_RENDER_TARGET);
        assert_eq!(rt.sync, D3D12_BARRIER_SYNC_RENDER_TARGET);
        assert_eq!(rt.access, D3D12_BARRIER_ACCESS_RENDER_TARGET);
        assert_eq!(rt.layout, D3D12_BARRIER_LAYOUT_RENDER_TARGET);

        let uav = map_legacy_state(D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
        assert_eq!(uav.sync, D3D12_BARRIER_SYNC_ALL_SHADING);
        assert_eq!(uav.access, D3D12_BARRIER_ACCESS_UNORDERED_ACCESS);
        assert_eq!(uav.layout, D3D12_BARRIER_LAYOUT_UNORDERED_ACCESS);

        let copy_dst = map_legacy_state(D3D12_RESOURCE_STATE_COPY_DEST);
        assert_eq!(copy_dst.sync, D3D12_BARRIER_SYNC_COPY);
        assert_eq!(copy_dst.layout, D3D12_BARRIER_LAYOUT_COPY_DEST);

        let indirect = map_legacy_state(D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT);
        assert_eq!(indirect.sync, D3D12_BARRIER_SYNC_EXECUTE_INDIRECT);
        assert_eq!(indirect.access, D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT);
        assert_eq!(indirect.layout, D3D12_BARRIER_LAYOUT_GENERIC_READ);

        let generic = map_legacy_state(D3D12_RESOURCE_STATE_GENERIC_READ);
        assert_eq!(generic.layout, D3D12_BARRIER_LAYOUT_GENERIC_READ);
        assert!(generic.access.contains(D3D12_BARRIER_ACCESS_SHADER_RESOURCE));
        assert!(generic.access.contains(D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT));
    }

    #[test]
    fn composite_read_states_preserve_combined_sync_and_access_flags() {
        let combined = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE | D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT;
        let mapped = map_legacy_state(combined);
        assert_eq!(mapped.layout, D3D12_BARRIER_LAYOUT_GENERIC_READ);
        assert!(mapped.sync.contains(D3D12_BARRIER_SYNC_ALL_SHADING));
        assert!(mapped.sync.contains(D3D12_BARRIER_SYNC_EXECUTE_INDIRECT));
        assert!(mapped.access.contains(D3D12_BARRIER_ACCESS_SHADER_RESOURCE));
        assert!(mapped.access.contains(D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT));
    }

    #[test]
    fn empty_enhanced_batch_reports_empty() {
        let b = EnhancedBatch::default();
        assert!(b.is_empty());
    }
}

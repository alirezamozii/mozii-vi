//! Host residency priority, deferred `MakeResident` coalescing, VRAM budget
//! headroom math, and idle-memory retention helpers.

use super::*;

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn vram_keep(budget: u64, used: u64) -> (u64, u64) {
    vram_keep_below(budget, used, budget / 100 * 90)
}

pub(crate) fn vram_keep_below(budget: u64, used: u64, line: u64) -> (u64, u64) {
    const KEPT_MS: u64 = 600_000;
    const IDLE_MS: u64 = 5_000;
    const SHORT_MS: u64 = 1_500;
    if budget == 0 {
        return (IDLE_MS, u64::MAX);
    }
    let step = budget / 100;
    let aim = line.saturating_sub(5 * step);
    if used < line.saturating_sub(2 * step) {
        (KEPT_MS, u64::MAX)
    } else if used < line + 5 * step {
        (IDLE_MS, used.saturating_sub(aim))
    } else {
        (SHORT_MS, used.saturating_sub(aim))
    }
}

pub(crate) fn vram_idle_ms(video_memory: Option<[u64; 4]>) -> u64 {
    static KEEP: OnceLock<bool> = OnceLock::new();
    let keep = *KEEP.get_or_init(|| std::env::var_os("DARNER_TEXTURE_KEEP").is_none_or(|v| v != "0"));
    vram_idle_for(video_memory, keep)
}

fn vram_idle_for(video_memory: Option<[u64; 4]>, keep: bool) -> u64 {
    const KEPT_MS: u64 = 600_000;
    const LONG_MS: u64 = 30_000;
    const NORMAL_MS: u64 = 5_000;
    const MODERATE_MS: u64 = 2_500;
    const HIGH_MS: u64 = 1_000;
    let Some([budget, used, ..]) = video_memory else {
        return NORMAL_MS;
    };
    if budget == 0 {
        return NORMAL_MS;
    }
    let used_pct = (u128::from(used) * 100) / u128::from(budget);
    if used_pct >= 85 {
        HIGH_MS
    } else if used_pct >= 75 {
        MODERATE_MS
    } else if !keep {
        NORMAL_MS
    } else if used_pct >= 68 {
        LONG_MS
    } else {
        KEPT_MS
    }
}

fn wait_resident() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("DARNER_WAIT_RESIDENT").is_none_or(|v| v != "0"))
}

pub(super) fn wait_resident_buffers() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("DARNER_WAIT_RESIDENT").is_none_or(|v| v != "0" && v != "textures"))
}

pub(crate) fn not_resident() -> D3D12_HEAP_FLAGS {
    if wait_resident() { D3D12_HEAP_FLAG_CREATE_NOT_RESIDENT } else { D3D12_HEAP_FLAG_NONE }
}

pub(crate) fn buffer_not_resident() -> D3D12_HEAP_FLAGS {
    if wait_resident_buffers() { not_resident() } else { D3D12_HEAP_FLAG_NONE }
}

pub(crate) fn buffer_resident(device: &ID3D12Device, object: &impl Interface) -> windows::core::Result<()> {
    if wait_resident_buffers() { resident(device, object) } else { Ok(()) }
}

pub(crate) fn buffer_mapped(device: &ID3D12Device) -> windows::core::Result<()> {
    if wait_resident_buffers() { mapped(device) } else { Ok(()) }
}

struct MappedBarrier<S> {
    needed: std::sync::atomic::AtomicU64,
    done: std::sync::atomic::AtomicU64,
    state: Mutex<S>,
}

impl<S> MappedBarrier<S> {
    const fn new(state: S) -> Self {
        Self {
            needed: std::sync::atomic::AtomicU64::new(0),
            done: std::sync::atomic::AtomicU64::new(0),
            state: Mutex::new(state),
        }
    }

    fn wait<E>(&self, flush: impl FnOnce(&mut S) -> Result<(), E>) -> Result<bool, E> {
        let ticket = self.needed.fetch_add(1, Ordering::AcqRel) + 1;
        if self.done.load(Ordering::Acquire) >= ticket {
            return Ok(false);
        }
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if self.done.load(Ordering::Acquire) >= ticket {
            return Ok(false);
        }
        let covered = self.needed.load(Ordering::Acquire);
        flush(&mut state)?;
        self.done.store(covered, Ordering::Release);
        Ok(true)
    }
}

fn zero_level() -> u8 {
    static LEVEL: OnceLock<u8> = OnceLock::new();
    *LEVEL.get_or_init(|| std::env::var("DARNER_NOT_ZEROED").ok().and_then(|v| v.parse().ok()).unwrap_or(0))
}

pub(crate) fn fresh(level: u8) -> D3D12_HEAP_FLAGS {
    if level != 0 && zero_level() >= level {
        not_resident() | D3D12_HEAP_FLAG_CREATE_NOT_ZEROED
    } else {
        not_resident()
    }
}

struct Aside {
    queue: ID3D12CommandQueue,
    list: ID3D12CommandList,
    fence: ID3D12Fence,
    event: windows::Win32::Foundation::HANDLE,
    value: u64,
    _keep: (ID3D12CommandAllocator, [ID3D12Resource; 2]),
}
// SAFETY: D3D12 objects are free-threaded, the event is waited on by one
// thread at a time (the lock).
unsafe impl Send for Aside {}

static ASIDE: MappedBarrier<Option<Aside>> = MappedBarrier::new(None);
static MAPPED: [std::sync::atomic::AtomicU64; 4] = [const { std::sync::atomic::AtomicU64::new(0) }; 4];
static RESIDENT: [std::sync::atomic::AtomicU64; 3] = [const { std::sync::atomic::AtomicU64::new(0) }; 3];
static HOT: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];
static LATER: OnceLock<Option<(ID3D12Device3, ID3D12Fence)>> = OnceLock::new();
static ASKED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static SETTLED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static LATER_STATS: [std::sync::atomic::AtomicU64; 6] = [const { std::sync::atomic::AtomicU64::new(0) }; 6];

pub(crate) fn mapped(device: &ID3D12Device) -> windows::core::Result<()> {
    if !wait_resident() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let flushed = ASIDE.wait(|aside| -> windows::core::Result<()> {
        // SAFETY: plain object creation; the objects the list names are kept.
        unsafe {
            if aside.is_none() {
                let buffer = |kind: D3D12_HEAP_TYPE, state: D3D12_RESOURCE_STATES| -> windows::core::Result<ID3D12Resource> {
                    let mut made: Option<ID3D12Resource> = None;
                    device.CreateCommittedResource(
                        &D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() },
                        D3D12_HEAP_FLAG_NONE,
                        &D3D12_RESOURCE_DESC {
                            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                            Width: 256,
                            Height: 1,
                            DepthOrArraySize: 1,
                            MipLevels: 1,
                            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                            ..Default::default()
                        },
                        state,
                        None,
                        &mut made,
                    )?;
                    made.ok_or_else(windows::core::Error::empty)
                };
                let from = buffer(D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ)?;
                let to = buffer(D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST)?;
                let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                    Type: D3D12_COMMAND_LIST_TYPE_COPY,
                    ..Default::default()
                })?;
                let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COPY)?;
                let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_COPY, &allocator, None)?;
                list.CopyBufferRegion(&to, 0, &from, 0, 16);
                list.Close()?;
                *aside = Some(Aside {
                    queue,
                    list: list.cast()?,
                    fence: device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?,
                    event: CreateEventW(None, false, false, None)?,
                    value: 0,
                    _keep: (allocator, [from, to]),
                });
            }
            let Some(a) = aside.as_mut() else { return Ok(()) };
            a.queue.ExecuteCommandLists(&[Some(a.list.clone())]);
            a.value += 1;
            a.queue.Signal(&a.fence, a.value)?;
            if a.fence.GetCompletedValue() < a.value {
                a.fence.SetEventOnCompletion(a.value, a.event)?;
                WaitForSingleObject(a.event, INFINITE);
            }
            Ok(())
        }
    })?;
    if reserve::own_wait(true, started) {
        return Ok(());
    }
    if !flushed {
        MAPPED[3].fetch_add(1, Ordering::Relaxed);
        return Ok(());
    }
    let us = started.elapsed().as_micros() as u64;
    crate::prof::record_sync_wait(us);
    MAPPED[0].fetch_add(1, Ordering::Relaxed);
    MAPPED[1].fetch_add(us, Ordering::Relaxed);
    MAPPED[2].fetch_max(us, Ordering::Relaxed);
    let n = MAPPED[0].load(Ordering::Relaxed);
    if n == 1 || n.is_multiple_of(200) {
        let coalesced = MAPPED[3].load(Ordering::Relaxed);
        tracing::info!(
            "new card memory waited for until it is mapped (DARNER_WAIT_RESIDENT=0: not), since the start: {n} times ({coalesced} coalesced), {:.1} ms, the longest {:.1} ms",
            MAPPED[1].load(Ordering::Relaxed) as f64 / 1000.0,
            MAPPED[2].load(Ordering::Relaxed) as f64 / 1000.0
        );
    }
    Ok(())
}

pub(crate) fn with_copy_queue_sync(
    device: &ID3D12Device,
    f: impl FnOnce(&ID3D12CommandQueue),
) -> windows::core::Result<()> {
    use windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};
    let mut aside = ASIDE.state.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: plain queue/fence/event initialization and synchronous fence wait.
    unsafe {
        if aside.is_none() {
            let buffer = |kind: D3D12_HEAP_TYPE, state: D3D12_RESOURCE_STATES| -> windows::core::Result<ID3D12Resource> {
                let mut made: Option<ID3D12Resource> = None;
                device.CreateCommittedResource(
                    &D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() },
                    D3D12_HEAP_FLAG_NONE,
                    &D3D12_RESOURCE_DESC {
                        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                        Width: 256,
                        Height: 1,
                        DepthOrArraySize: 1,
                        MipLevels: 1,
                        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                        ..Default::default()
                    },
                    state,
                    None,
                    &mut made,
                )?;
                made.ok_or_else(windows::core::Error::empty)
            };
            let from = buffer(D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ)?;
            let to = buffer(D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST)?;
            let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                Type: D3D12_COMMAND_LIST_TYPE_COPY,
                ..Default::default()
            })?;
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COPY)?;
            let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_COPY, &allocator, None)?;
            list.CopyBufferRegion(&to, 0, &from, 0, 16);
            list.Close()?;
            *aside = Some(Aside {
                queue,
                list: list.cast()?,
                fence: device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?,
                event: CreateEventW(None, false, false, None)?,
                value: 0,
                _keep: (allocator, [from, to]),
            });
        }
        let Some(a) = aside.as_mut() else { return Ok(()) };
        f(&a.queue);
        a.value += 1;
        a.queue.Signal(&a.fence, a.value)?;
        if a.fence.GetCompletedValue() < a.value {
            a.fence.SetEventOnCompletion(a.value, a.event)?;
            WaitForSingleObject(a.event, INFINITE);
        }
    }
    Ok(())
}

pub(super) fn residency_priority_on() -> bool {
    let on = crate::asked_for!("DARNER_RESIDENCY_PRIORITY");
    static SAID: std::sync::Once = std::sync::Once::new();
    if on {
        SAID.call_once(|| tracing::info!("DARNER_RESIDENCY_PRIORITY=1: render targets, depth and memory shaders write get a high residency priority"));
    }
    on
}

pub(super) fn residency_priority(
    flags: D3D12_RESOURCE_FLAGS,
    kind: D3D12_HEAP_TYPE,
    pool: D3D12_MEMORY_POOL,
) -> Option<D3D12_RESIDENCY_PRIORITY> {
    let written = D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET
        | D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL
        | D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
    let on_card = kind == D3D12_HEAP_TYPE_DEFAULT || (kind == D3D12_HEAP_TYPE_CUSTOM && pool == D3D12_MEMORY_POOL_L1);
    (on_card && (flags & written).0 != 0).then_some(D3D12_RESIDENCY_PRIORITY_HIGH)
}

fn prioritise(device: &ID3D12Device, object: &impl Interface) {
    static GIVEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    if !residency_priority_on() {
        return;
    }
    let Ok(resource) = object.cast::<ID3D12Resource>() else { return };
    let mut heap = D3D12_HEAP_PROPERTIES::default();
    // SAFETY: a live resource; fails for placed and reserved ones.
    if unsafe { resource.GetHeapProperties(Some(&mut heap), None) }.is_err() {
        return;
    }
    // SAFETY: a live resource.
    let flags = unsafe { resource.GetDesc() }.Flags;
    let Some(priority) = residency_priority(flags, heap.Type, heap.MemoryPoolPreference) else { return };
    let (Ok(device1), Ok(pageable)) = (device.cast::<ID3D12Device1>(), resource.cast::<ID3D12Pageable>()) else {
        return;
    };
    let objects = [Some(pageable)];
    // SAFETY: one live object and one priority.
    if unsafe { device1.SetResidencyPriority(1, objects.as_ptr(), &priority) }.is_ok()
        && GIVEN.fetch_add(1, Ordering::Relaxed) == 0
    {
        tracing::info!("render targets, depth and memory shaders write: high residency priority");
    }
}

pub(crate) fn prioritise_target_heap(device: &ID3D12Device, heap: &ID3D12Heap) {
    static GIVEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    if !residency_priority_on() && !residency_high() {
        return;
    }
    let (Ok(device1), Ok(pageable)) = (device.cast::<ID3D12Device1>(), heap.cast::<ID3D12Pageable>()) else {
        return;
    };
    let objects = [Some(pageable)];
    let priority = if residency_high() {
        D3D12_RESIDENCY_PRIORITY_MAXIMUM
    } else {
        D3D12_RESIDENCY_PRIORITY_HIGH
    };
    // SAFETY: one live object and one priority.
    if unsafe { device1.SetResidencyPriority(1, objects.as_ptr(), &priority) }.is_ok()
        && GIVEN.fetch_add(1, Ordering::Relaxed) == 0
    {
        tracing::info!(
            maximum = residency_high(),
            "aliased target / RT heaps: elevated residency priority"
        );
    }
}

pub(crate) fn resident(device: &ID3D12Device, object: &impl Interface) -> windows::core::Result<()> {
    prioritise(device, object);
    if !wait_resident() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let object: ID3D12Pageable = object.cast()?;
    // SAFETY: a live heap or resource of the device's.
    let made = unsafe { device.MakeResident(&[Some(object)]) };
    if reserve::own_wait(false, started) {
        return made;
    }
    let us = started.elapsed().as_micros() as u64;
    crate::prof::record_sync_wait(us);
    RESIDENT[0].fetch_add(1, Ordering::Relaxed);
    RESIDENT[1].fetch_add(us, Ordering::Relaxed);
    RESIDENT[2].fetch_max(us, Ordering::Relaxed);
    static SAID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = RESIDENT[0].load(Ordering::Relaxed);
    if n >= 1000 * (SAID.load(Ordering::Relaxed) + 1) {
        SAID.store(n / 1000, Ordering::Relaxed);
        tracing::info!(
            "new memory waited for (DARNER_WAIT_RESIDENT=0: not), since the start: {n} times, {:.1} ms, the longest {:.1} ms",
            RESIDENT[1].load(Ordering::Relaxed) as f64 / 1000.0,
            RESIDENT[2].load(Ordering::Relaxed) as f64 / 1000.0
        );
    }
    made
}

fn residency_high() -> bool {
    static EXPLICIT: OnceLock<Option<bool>> = OnceLock::new();
    match *EXPLICIT.get_or_init(|| match std::env::var("DARNER_RESIDENCY_HIGH").as_deref() {
        Ok("1") => Some(true),
        Ok("0") => Some(false),
        _ => None,
    }) {
        Some(v) => v,
        None => crate::autotune::residency_high_auto(),
    }
}

pub(crate) fn hot(device: &ID3D12Device, object: &impl Interface) {
    if !residency_high() {
        return;
    }
    let (Ok(device), Ok(object)) = (device.cast::<ID3D12Device1>(), object.cast::<ID3D12Pageable>()) else {
        return;
    };
    // SAFETY: a live heap or resource of the device's, one object and one priority.
    let set = unsafe { device.SetResidencyPriority(1, &Some(object), &D3D12_RESIDENCY_PRIORITY_MAXIMUM) };
    let n = HOT[0].fetch_add(1, Ordering::Relaxed) + 1;
    if set.is_err() {
        HOT[1].fetch_add(1, Ordering::Relaxed);
    }
    if n == 1 || n.is_multiple_of(1000) {
        tracing::info!(
            "card memory shaders use every frame kept on the card before textures (DARNER_RESIDENCY_HIGH), since the start: {n} allocations, {} refused",
            HOT[1].load(Ordering::Relaxed)
        );
    }
}

fn resident_later() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("DARNER_RESIDENT_LATER").is_some_and(|v| v == "1"))
}

pub(crate) fn resident_soon(device: &ID3D12Device, object: &impl Interface, map: bool) -> windows::core::Result<()> {
    if !wait_resident() {
        return Ok(());
    }
    if resident_later()
        && let Some((asker, fence)) = LATER
            .get_or_init(|| {
                // SAFETY: plain creation.
                let made = device.cast::<ID3D12Device3>().and_then(|d| Ok((d, unsafe { device.CreateFence(0, D3D12_FENCE_FLAG_NONE)? })));
                made.inspect_err(|e| tracing::warn!(error = %e, "no EnqueueMakeResident: new memory is waited for where it is made")).ok()
            })
            .as_ref()
    {
        static ASKING: Mutex<()> = Mutex::new(());
        let started = std::time::Instant::now();
        let object: ID3D12Pageable = object.cast()?;
        let _one = ASKING.lock().unwrap_or_else(|e| e.into_inner());
        let value = ASKED.load(Ordering::Relaxed) + 1;
        // SAFETY: a live heap or resource of the device's, our fence.
        unsafe { asker.EnqueueMakeResident(D3D12_RESIDENCY_FLAG_NONE, &[Some(object)], fence, value)? };
        ASKED.store(value, Ordering::Release);
        LATER_STATS[0].fetch_add(1, Ordering::Relaxed);
        LATER_STATS[1].fetch_add(started.elapsed().as_micros() as u64, Ordering::Relaxed);
        return Ok(());
    }
    resident(device, object)?;
    if map { mapped(device) } else { Ok(()) }
}

pub(crate) fn settle() {
    let asked = ASKED.load(Ordering::Acquire);
    if asked != SETTLED.load(Ordering::Acquire) {
        wait_asked(asked);
    }
}

#[cold]
fn wait_asked(asked: u64) {
    static WAITING: Mutex<Option<usize>> = Mutex::new(None);
    let Some(Some((asker, fence))) = LATER.get() else { return };
    let started = std::time::Instant::now();
    let mut event = WAITING.lock().unwrap_or_else(|e| e.into_inner());
    if SETTLED.load(Ordering::Acquire) >= asked {
        return;
    }
    // SAFETY: our fence, an event only this lock's holder waits on.
    unsafe {
        if fence.GetCompletedValue() < asked {
            if event.is_none() {
                *event = CreateEventW(None, false, false, None).ok().map(|e| e.0 as usize);
            }
            match event.map(|e| HANDLE(e as *mut _)) {
                Some(e) if fence.SetEventOnCompletion(asked, e).is_ok() => {
                    WaitForSingleObject(e, INFINITE);
                }
                _ => {
                    while fence.GetCompletedValue() < asked {
                        std::thread::yield_now();
                    }
                }
            }
        }
    }
    if let Ok(device) = asker.cast::<ID3D12Device>()
        && let Err(e) = mapped(&device)
    {
        tracing::warn!(error = %e, "new memory not waited for until it is mapped");
    }
    SETTLED.fetch_max(asked, Ordering::Release);
    let us = started.elapsed().as_micros() as u64;
    crate::prof::record_sync_wait(us);
    let n = LATER_STATS[2].fetch_add(1, Ordering::Relaxed) + 1;
    LATER_STATS[3].fetch_add(us, Ordering::Relaxed);
    LATER_STATS[4].fetch_max(us, Ordering::Relaxed);
    if n == 1 || n.is_multiple_of(200) {
        let ms = |i: usize| LATER_STATS[i].load(Ordering::Relaxed) as f64 / 1000.0;
        tracing::info!(
            "new memory asked to be resident where it is made (DARNER_RESIDENT_LATER=1), since the start: {} times, {:.1} ms asking; waited for before a descriptor slot {n} times, {:.1} ms with the mapping, the longest {:.1} ms; queues waited on the card {} times",
            LATER_STATS[0].load(Ordering::Relaxed),
            ms(1),
            ms(3),
            ms(4),
            LATER_STATS[5].load(Ordering::Relaxed)
        );
    }
}

pub(crate) fn before_send(queue: &ID3D12CommandQueue) {
    let asked = ASKED.load(Ordering::Acquire);
    if asked == 0 {
        return;
    }
    let Some(Some((_, fence))) = LATER.get() else { return };
    // SAFETY: our fence and a live queue.
    unsafe {
        if fence.GetCompletedValue() < asked {
            let _ = queue.Wait(fence, asked);
            LATER_STATS[5].fetch_add(1, Ordering::Relaxed);
        }
    }
}

pub(crate) fn keep_freed() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("DARNER_KEEP_FREED").is_none_or(|v| v != "0"))
}

pub(crate) fn ram_idle_ms(avail_phys: Option<u64>) -> u64 {
    let effective = match (avail_phys, crate::residency::headroom()) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    };
    ram_idle_for(effective, keep_freed() && !crate::residency::limited_host_ram())
}

pub(super) fn ram_idle_for(avail_phys: Option<u64>, keep: bool) -> u64 {
    const GIB: u64 = 1024 * 1024 * 1024;
    const KEPT_MS: u64 = 300_000;
    if keep && avail_phys.is_some_and(|avail| avail >= 12 * GIB) {
        return KEPT_MS;
    }
    const NORMAL_MS: u64 = 10_000;
    const MODERATE_MS: u64 = 5_000;
    const HIGH_MS: u64 = 2_000;
    let Some(avail) = avail_phys else {
        return NORMAL_MS;
    };
    if avail < 2 * GIB {
        HIGH_MS
    } else if avail < 4 * GIB {
        MODERATE_MS
    } else {
        NORMAL_MS
    }
}

pub(crate) fn references(object: &impl Interface) -> u32 {
    type Method = unsafe extern "system" fn(*mut std::ffi::c_void) -> u32;
    let raw = object.as_raw();
    // SAFETY: a live COM object, whose first three methods are those of
    // `IUnknown` (query, add a reference, release one); the pair leaves the
    // count as it was, and the release returns it.
    unsafe {
        let methods = *raw.cast::<*const [Method; 3]>();
        ((*methods)[1])(raw);
        ((*methods)[2])(raw)
    }
}

pub(super) fn idle_reclaim() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("DARNER_IDLE_RECLAIM").is_none_or(|v| v != "0"))
}

pub(super) fn vram_budget_cap() -> Option<u64> {
    static CAP: OnceLock<Option<u64>> = OnceLock::new();
    *CAP.get_or_init(|| {
        let mb = std::env::var("DARNER_VRAM_BUDGET_MB").ok()?.trim().parse::<u64>().ok()?;
        let mb = mb.max(2048);
        tracing::info!(mb, "the card's memory: no more than this is taken as the budget (DARNER_VRAM_BUDGET_MB)");
        Some(mb << 20)
    })
}

const SMALL_CARD_BUDGET: u64 = 7680 << 20;

pub(super) fn small_card_headroom() -> u64 {
    static MB: OnceLock<u64> = OnceLock::new();
    *MB.get_or_init(|| {
        std::env::var("DARNER_SMALL_CARD_HEADROOM_MB")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(512)
            .min(2048)
    }) << 20
}

pub(super) fn planned_budget(system: u64, cap: Option<u64>, headroom: u64) -> u64 {
    if let Some(cap) = cap {
        return system.min(cap);
    }
    if system == 0 || system >= SMALL_CARD_BUDGET || headroom == 0 {
        return system;
    }
    system.saturating_sub(headroom).max(2048 << 20).min(system)
}

#[cfg(test)]
mod tests {
    use super::{planned_budget, residency_priority};
    use windows::Win32::Graphics::Direct3D12::*;

    const MB: u64 = 1 << 20;

    #[test]
    fn small_cards_plan_under_their_budget_others_as_before() {
        assert_eq!(planned_budget(5116 * MB, None, 512 * MB), 4604 * MB);
        assert_eq!(planned_budget(5116 * MB, Some(4096 * MB), 512 * MB), 4096 * MB);
        assert_eq!(planned_budget(5116 * MB, Some(8192 * MB), 512 * MB), 5116 * MB);
        assert_eq!(planned_budget(11_000 * MB, None, 512 * MB), 11_000 * MB);
        assert_eq!(planned_budget(0, None, 512 * MB), 0);
        assert_eq!(planned_budget(5116 * MB, None, 0), 5116 * MB);
        assert_eq!(planned_budget(2300 * MB, None, 512 * MB), 2048 * MB);
        assert_eq!(planned_budget(1500 * MB, None, 512 * MB), 1500 * MB);
    }

    #[test]
    fn memory_the_card_writes_is_kept_first() {
        let high = Some(D3D12_RESIDENCY_PRIORITY_HIGH);
        let own = (D3D12_HEAP_TYPE_DEFAULT, D3D12_MEMORY_POOL_UNKNOWN);
        for flags in [
            D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL,
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL | D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE,
        ] {
            assert_eq!(residency_priority(flags, own.0, own.1), high);
        }
        assert_eq!(residency_priority(D3D12_RESOURCE_FLAG_NONE, own.0, own.1), None);
        let uav = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
        assert_eq!(residency_priority(uav, D3D12_HEAP_TYPE_CUSTOM, D3D12_MEMORY_POOL_L0), None);
        assert_eq!(residency_priority(D3D12_RESOURCE_FLAG_NONE, D3D12_HEAP_TYPE_UPLOAD, D3D12_MEMORY_POOL_UNKNOWN), None);
        assert_eq!(residency_priority(uav, D3D12_HEAP_TYPE_CUSTOM, D3D12_MEMORY_POOL_L1), high);
    }
}

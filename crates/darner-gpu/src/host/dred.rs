//! DRED 1.2 device-removed extraction, breadcrumb/page-fault diagnostics,
//! and lightweight pass/shader-hash tagging for GPU fault attribution.

use std::sync::atomic::AtomicUsize;

use super::*;

/// Ring buffer recording the most recent named pass + shader hash tagged onto
/// command lists, even in non-diagnostics release builds so device-removed
/// logs identify the active pass immediately.
const PASS_RING: usize = 16;

#[derive(Clone, Copy)]
struct PassTag {
    name: &'static str,
    shader_hash: u64,
    list_raw: usize,
}

static PASS_TAG_HEAD: AtomicUsize = AtomicUsize::new(0);
static PASS_TAGS: Mutex<[PassTag; PASS_RING]> = Mutex::new(
    [PassTag { name: "", shader_hash: 0, list_raw: 0 }; PASS_RING],
);

/// Records the active pass name and translated shader hash into the global
/// lock-guarded ring for post-mortem DRED reporting.
pub(crate) fn tag_pass(list: &ID3D12GraphicsCommandList, name: &'static str, shader_hash: u64) {
    let idx = PASS_TAG_HEAD.fetch_add(1, Ordering::Relaxed) % PASS_RING;
    if let Ok(mut ring) = PASS_TAGS.try_lock() {
        ring[idx] = PassTag {
            name,
            shader_hash,
            list_raw: list.as_raw() as usize,
        };
    }
}

/// Formats the last few tagged passes (`name@hash`) for device-removed logs.
pub(crate) fn recent_pass_tags() -> String {
    let Ok(ring) = PASS_TAGS.try_lock() else {
        return String::new();
    };
    let head = PASS_TAG_HEAD.load(Ordering::Relaxed);
    let mut out = String::new();
    let count = head.min(PASS_RING);
    for step in 0..count.min(6) {
        let idx = (head - 1 - step) % PASS_RING;
        let tag = ring[idx];
        if tag.name.is_empty() && tag.shader_hash == 0 {
            continue;
        }
        if !out.is_empty() {
            out.push_str(", ");
        }
        let _ = std::fmt::Write::write_fmt(
            &mut out,
            format_args!("{}@{:#018x}[list={:#x}]", tag.name, tag.shader_hash, tag.list_raw),
        );
    }
    out
}

pub(crate) fn dred_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| cfg!(feature = "diagnostics") && crate::switch::on("DARNER_D3D12_DRED") && !dred_faults() && !dred_light())
}

pub(crate) fn dred_light() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        cfg!(feature = "diagnostics") && std::env::var_os("DARNER_D3D12_DRED").is_some_and(|v| v == "light")
    })
}

pub(crate) fn dred_any() -> bool {
    dred_on() || dred_light() || dred_faults()
}

pub(crate) fn dred_faults() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        cfg!(feature = "diagnostics") && std::env::var_os("DARNER_D3D12_DRED").is_some_and(|v| v == "faults")
    })
}

pub(crate) fn dred_kept() -> (bool, bool) {
    static KEPT: OnceLock<(bool, bool)> = OnceLock::new();
    *KEPT.get_or_init(|| {
        let asked = std::env::var_os("DARNER_D3D12_DRED");
        if asked.as_ref().is_some_and(|v| v == "0") {
            return (false, false);
        }
        let rt_crumbs = asked.is_some_and(|v| v == "1" || v == "light") && crate::hwrt::requested();
        (true, dred_on() || dred_light() || rt_crumbs)
    })
}

#[cfg(feature = "diagnostics")]
#[allow(clippy::type_complexity)]
pub(super) static LIST_NOTES: Mutex<
    std::collections::BTreeMap<
        u32,
        (
            std::sync::Weak<Mutex<Vec<Note>>>,
            std::sync::Weak<Mutex<std::collections::BTreeSet<String>>>,
            std::sync::Weak<Mutex<indirects::Indirects>>,
        ),
    >,
> = Mutex::new(std::collections::BTreeMap::new());

#[cfg(feature = "diagnostics")]
pub(super) fn list_number(name: &str) -> Option<u32> {
    let rest = name.strip_prefix("darner host list ")?;
    let digits = rest.split(' ').next()?;
    (rest.len() == digits.len() || rest[digits.len()..].starts_with(" (")).then(|| digits.parse().ok()).flatten()
}

pub(crate) fn log_removal_context() {
    static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if SAID.swap(true, Ordering::AcqRel) {
        let since = std::time::Instant::now();
        while !DONE.load(Ordering::Acquire) && since.elapsed() < std::time::Duration::from_secs(3) {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        return;
    }
    say_removal_context();
    DONE.store(true, Ordering::Release);
}

fn say_removal_context() {
    tracing::error!("when the host device went: {}", removal_context());
    let tags = recent_pass_tags();
    if !tags.is_empty() {
        tracing::error!("recent pass/shader tags: {tags}");
    }
    let Some(host) = host() else { return };
    // SAFETY: plain queries of a removed device.
    let reason = match unsafe { host.device.GetDeviceRemovedReason() } {
        Ok(()) => "none given (the device says it is not removed)".to_owned(),
        Err(e) => format!("{e}"),
    };
    let (faults, crumbs) = dred_kept();
    let data = host.removal_data(&[]);
    tracing::error!(
        "device removed: {reason}; device-removed data (faulting address kept {faults}, breadcrumbs kept {crumbs}){}",
        if data.is_empty() { "; none: no page fault recorded" } else { &data }
    );
}

impl Host {
    pub(super) fn removal_data(&self, runs: &[&HostList]) -> String {
        let Ok(dred) = self.device.cast::<ID3D12DeviceRemovedExtendedData1>() else {
            return String::new();
        };
        let mut text = String::new();
        let mut fault_va = None;
        // SAFETY: the outputs are the runtime's, valid while the device
        // lives; nodes are walked as linked, histories have their counts.
        unsafe {
            let fault = dred.GetPageFaultAllocationOutput1();
            if fault.as_ref().is_ok_and(|f| f.PageFaultVA == 0) {
                text.push_str("; no page fault (a hang or a reset, not a bad address)");
            }
            if let Ok(fault) = fault
                && fault.PageFaultVA != 0
            {
                let va = fault.PageFaultVA;
                fault_va = Some(va);
                text.push_str(&format!("; page fault at {va:#x}"));
                for (what, head) in [
                    ("inside", fault.pHeadExistingAllocationNode),
                    ("inside freed", fault.pHeadRecentFreedAllocationNode),
                ] {
                    let mut names = Vec::new();
                    let mut node = head;
                    while let Some(n) = node.as_ref()
                        && names.len() < 8
                    {
                        let name = if n.ObjectNameW.is_null() {
                            "unnamed".to_owned()
                        } else {
                            n.ObjectNameW.to_string().unwrap_or_default()
                        };
                        names.push(format!("{name} (type {})", n.AllocationType.0));
                        node = n.pNext;
                    }
                    if !names.is_empty() {
                        text.push_str(&format!("; {what} {names:?}"));
                    }
                }
                text.push_str(&crate::shadow::near(va));
                text.push_str(&crate::descriptor::host::near_heaps(va));
                #[cfg(feature = "diagnostics")]
                text.push_str(&crate::book::at_loss(va));
            }
            if dred_faults() {
                return text;
            }
            if !dred_kept().1 {
                text.push_str("; breadcrumbs not kept in this run");
                return text;
            }
            let crumbs = match dred.GetAutoBreadcrumbsOutput() {
                Ok(crumbs) => crumbs,
                Err(e) => {
                    text.push_str(&format!("; no breadcrumbs ({e})"));
                    return text;
                }
            };
            let mut progress = Vec::new();
            let mut node = crumbs.pHeadAutoBreadcrumbNode;
            while let Some(p) = node.as_ref() {
                let done = p.pLastBreadcrumbValue.as_ref().copied().unwrap_or(0);
                let ours = p.pCommandList.as_ref().map(|l| l.as_raw());
                let index = runs.iter().position(|r| Some(r.list.as_raw()) == ours);
                progress.push(format!("{done}/{} {index:?}", p.BreadcrumbCount));
                node = p.pNext;
            }
            text.push_str(&format!("; breadcrumbs (done/count, list) {progress:?}"));
            let mut plain = crumbs.pHeadAutoBreadcrumbNode;
            while let Some(p) = plain.as_ref() {
                let done = p.pLastBreadcrumbValue.as_ref().copied().unwrap_or(0);
                if done < p.BreadcrumbCount && !p.pCommandHistory.is_null() {
                    let history =
                        std::slice::from_raw_parts(p.pCommandHistory, p.BreadcrumbCount as usize);
                    text.push_str(&format!(
                        "; a list stopped at command {done} of {} (op {})",
                        p.BreadcrumbCount, history[done as usize].0
                    ));
                    let list = p.pCommandList.as_ref().map(|l| l.as_raw());
                    let run = runs.iter().find(|r| Some(r.list.as_raw()) == list);
                    let named = [
                        (!p.pCommandListDebugNameW.is_null()).then(|| p.pCommandListDebugNameW.to_string().unwrap_or_default()),
                        (!p.pCommandListDebugNameA.is_null()).then(|| {
                            std::ffi::CStr::from_ptr(p.pCommandListDebugNameA.cast()).to_string_lossy().into_owned()
                        }),
                    ]
                    .into_iter()
                    .flatten()
                    .next()
                    .unwrap_or_default();
                    text.push_str(&format!(" of \"{named}\""));
                    #[cfg(feature = "diagnostics")]
                    let by_name = list_number(&named).and_then(|n| {
                        let all = LIST_NOTES.lock().unwrap_or_else(|e| e.into_inner());
                        all.get(&n).map(|(notes, pipelines, _)| (notes.upgrade(), pipelines.upgrade()))
                    });
                    #[cfg(feature = "diagnostics")]
                    let indirects = run.map(|r| r.indirects.clone()).or_else(|| {
                        let n = list_number(&named)?;
                        LIST_NOTES.lock().unwrap_or_else(|e| e.into_inner()).get(&n)?.2.upgrade()
                    });
                    #[cfg(not(feature = "diagnostics"))]
                    #[allow(clippy::type_complexity)]
                    let by_name: Option<(Option<()>, Option<std::sync::Arc<Mutex<std::collections::BTreeSet<String>>>>)> = None;
                    #[cfg(feature = "diagnostics")]
                    let noted = run.map(|r| r.notes.clone()).or_else(|| by_name.as_ref().and_then(|b| b.0.clone()));
                    let bound = run.map(|r| r.pipelines.clone()).or_else(|| by_name.as_ref().and_then(|b| b.1.clone()));
                    #[cfg(feature = "diagnostics")]
                    let markers: Vec<(u32, String)> = noted.map_or_else(Vec::new, |notes| {
                        let notes = notes.lock().unwrap_or_else(|e| e.into_inner());
                        history
                            .iter()
                            .enumerate()
                            .filter(|(_, op)| **op == D3D12_AUTO_BREADCRUMB_OP_SETMARKER)
                            .zip(notes.iter())
                            .map(|((at, _), (note, range))| {
                                let place = fault_va.zip(*range).map(|(va, r)| fault_in(va, r));
                                (at as u32, format!("{note}{}", place.unwrap_or_default()))
                            })
                            .collect()
                    });
                    #[cfg(not(feature = "diagnostics"))]
                    let markers: Vec<(u32, String)> = Vec::new();
                    #[cfg(not(feature = "diagnostics"))]
                    let _ = fault_va;
                    if done > 0 {
                        text.push_str(&in_flight(history, &markers, done as usize));
                    }
                    #[cfg(feature = "diagnostics")]
                    if let Some(indirects) = indirects {
                        text.push_str(&indirects_around(history, done as usize, &indirects));
                    }
                    if (done == 0 || markers.is_empty())
                        && let Some(bound) = bound
                    {
                        let pipelines = bound.lock().unwrap_or_else(|e| e.into_inner());
                        text.push_str(&format!(", its pipelines {pipelines:?}"));
                    }
                }
                plain = p.pNext;
            }
        }
        text
    }
}

pub(super) fn last_notes(runs: &[&HostList]) -> String {
    #[cfg(feature = "diagnostics")]
    {
        let mut text = String::new();
        for (i, r) in runs.iter().enumerate() {
            let notes = r.notes.lock().unwrap_or_else(|e| e.into_inner());
            for (n, _) in notes.iter().rev().take(6).rev() {
                text.push_str(&format!("; list {i} of {}, of its {}: {n}", runs.len(), notes.len()));
            }
        }
        text
    }
    #[cfg(not(feature = "diagnostics"))]
    {
        let _ = runs;
        String::new()
    }
}

#[cfg(feature = "diagnostics")]
fn fault_in(va: u64, (start, bytes): (u64, u64)) -> String {
    let end = start + bytes;
    if va < start {
        format!(" (fault {:#x} below its source)", start - va)
    } else if va < end {
        format!(" (fault at source +{:#x})", va - start)
    } else {
        format!(" (fault {:#x} past its source's end)", va - end)
    }
}

#[cfg(feature = "diagnostics")]
fn indirects_around(history: &[D3D12_AUTO_BREADCRUMB_OP], done: usize, all: &indirects::Shared) -> String {
    let indirect = |op: &D3D12_AUTO_BREADCRUMB_OP| *op == D3D12_AUTO_BREADCRUMB_OP_EXECUTEINDIRECT;
    let all = all.lock().unwrap_or_else(|e| e.into_inner());
    let mut text = String::new();
    let mut shown = 0;
    let mesh = |op: &D3D12_AUTO_BREADCRUMB_OP| *op == D3D12_AUTO_BREADCRUMB_OP_DISPATCHMESH;
    for (at, op) in history.iter().enumerate().skip(done.saturating_sub(1)) {
        if shown == 4 || (at > done && *op == D3D12_AUTO_BREADCRUMB_OP_RESOURCEBARRIER) {
            break;
        }
        if !indirect(op) && !mesh(op) {
            continue;
        }
        shown += 1;
        let direct = mesh(op);
        let nth = if direct { indirects::before(history, at, mesh) } else { indirects::before(history, at, indirect) };
        let Some((what, words)) = all.nth(nth, direct) else {
            continue;
        };
        text.push_str(&format!("; command {at} ran {what}"));
        for (word, slot, what) in crate::descriptor::host::describe_slots(words) {
            text.push_str(&format!(", word {word} slot {slot}: {what}"));
        }
    }
    text
}

fn in_flight(history: &[D3D12_AUTO_BREADCRUMB_OP], markers: &[(u32, String)], done: usize) -> String {
    let barrier = |op: &D3D12_AUTO_BREADCRUMB_OP| *op == D3D12_AUTO_BREADCRUMB_OP_RESOURCEBARRIER;
    let from = history[..done].iter().rposition(barrier).map_or(0, |b| b + 1);
    let to = history[done..]
        .iter()
        .position(barrier)
        .map_or(history.len(), |b| (done + b).max(done + 1));
    let mut text = format!(", commands {from}..{to} between its barriers:");
    let mut shown = 0;
    for i in from.max(done.saturating_sub(4))..to {
        let op = history[i];
        if op == D3D12_AUTO_BREADCRUMB_OP_SETMARKER || shown == 12 {
            continue;
        }
        shown += 1;
        let marker = i
            .checked_sub(1)
            .filter(|&m| history[m] == D3D12_AUTO_BREADCRUMB_OP_SETMARKER)
            .and_then(|m| markers.iter().find(|(at, _)| *at as usize == m))
            .map_or("no marker", |(_, s)| s.as_str());
        text.push_str(&format!("; command {i} (op {}): {marker}", op.0));
    }
    text
}

#[cfg(all(test, feature = "diagnostics"))]
mod tests {
    #[test]
    fn a_list_is_found_by_the_number_in_its_name() {
        assert_eq!(super::list_number("darner host list 7"), Some(7));
        assert_eq!(super::list_number("darner host list 158 (debug layer indirect)"), Some(158));
        assert_eq!(super::list_number("darner host list 7x"), None);
        assert_eq!(super::list_number("darner host list 7 x"), None);
        assert_eq!(super::list_number("another list 7"), None);
        assert_eq!(super::list_number(""), None);
    }
}

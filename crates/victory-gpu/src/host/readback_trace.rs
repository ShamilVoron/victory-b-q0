//! Opt-in, per-generation evidence for one large readback resource.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufWriter, Write};
use std::sync::{Mutex, OnceLock};

use crate::shadow::Shadow;

const DEFAULT_SIZE: u64 = 21_045_760;

struct Target {
    start: u64,
    len: u64,
    previous: Vec<u8>,
    valid: Vec<bool>,
}

#[derive(Default)]
struct Current {
    id: u64,
    behind: u64,
    pieces: u64,
    bytes: u64,
    compared: u64,
    changed: u64,
    lanes: u64,
}

struct State {
    out: BufWriter<std::fs::File>,
    declarations: BTreeMap<(u64, u64, u64, String), u64>,
    targets: HashMap<u64, Target>,
    current: Current,
    active_sync: HashMap<u32, (u64, &'static str)>,
    next_sync: u64,
}

fn target_size() -> u64 {
    static SIZE: OnceLock<u64> = OnceLock::new();
    *SIZE.get_or_init(|| {
        std::env::var("VICTORY_READBACK_TRACE_SIZE")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(DEFAULT_SIZE)
    })
}

fn state() -> Option<&'static Mutex<State>> {
    static STATE: OnceLock<Option<Mutex<State>>> = OnceLock::new();
    STATE
        .get_or_init(|| {
            let path = std::env::var_os("VICTORY_READBACK_TRACE")?;
            if path.is_empty() {
                return None;
            }
            let path = std::path::PathBuf::from(path);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).ok()?;
            }
            let file = std::fs::File::create(path).ok()?;
            let mut out = BufWriter::new(file);
            writeln!(
                out,
                "# readback trace v1\ttarget_size={}\tdeclarations=list pipelines, not proof of an individual shader or a guest CPU read",
                target_size()
            )
            .ok()?;
            Some(Mutex::new(State {
                out,
                declarations: BTreeMap::new(),
                targets: HashMap::new(),
                current: Current::default(),
                active_sync: HashMap::new(),
                next_sync: 0,
            }))
        })
        .as_ref()
}

fn wanted(shadow: &Shadow) -> bool {
    shadow.span().1 == target_size()
}

fn target<'a>(state: &'a mut State, shadow: &Shadow) -> &'a mut Target {
    let (start, len) = shadow.span();
    state.targets.entry(shadow.id()).or_insert_with(|| Target {
        start,
        len,
        previous: vec![0; len as usize],
        valid: vec![false; len as usize],
    })
}

pub(crate) fn declared(shadow: &Shadow, address: u64, len: u64, pipelines: String) {
    if !wanted(shadow) {
        return;
    }
    let Some(state) = state() else { return };
    let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
    let target = target(&mut state, shadow);
    let offset = address.saturating_sub(target.start);
    let pipelines = pipelines.replace(['\t', '\n', '\r'], " ");
    *state
        .declarations
        .entry((shadow.id(), offset, len, pipelines))
        .or_default() += 1;
}

pub(crate) fn begin(behind: u64) {
    let Some(state) = state() else { return };
    let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
    state.current.id += 1;
    state.current.behind = behind;
    state.current.pieces = 0;
    state.current.bytes = 0;
    state.current.compared = 0;
    state.current.changed = 0;
    state.current.lanes = 0;
}

#[derive(Debug, Default, PartialEq)]
struct Difference {
    bytes: u64,
    lanes: u64,
    first: Option<usize>,
    last: Option<usize>,
}

fn difference(previous: &[u8], current: &[u8]) -> Difference {
    assert_eq!(previous.len(), current.len());
    let mut out = Difference::default();
    for (at, (&a, &b)) in previous.iter().zip(current).enumerate() {
        if a == b {
            continue;
        }
        out.bytes += 1;
        out.first.get_or_insert(at);
        out.last = Some(at + 1);
    }
    out.lanes = previous
        .chunks_exact(32)
        .zip(current.chunks_exact(32))
        .filter(|(a, b)| a != b)
        .count() as u64;
    out
}

pub(crate) fn piece(shadow: &Shadow, lo: usize, hi: usize, bytes: &[u8]) {
    if !wanted(shadow) || lo >= hi || hi - lo != bytes.len() {
        return;
    }
    let Some(state) = state() else { return };
    let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
    if !state.targets.contains_key(&shadow.id()) {
        target(&mut state, shadow);
    }
    let State { out, targets, current, .. } = &mut *state;
    let Some(target) = targets.get_mut(&shadow.id()) else { return };
    let old = &target.previous[lo..hi];
    let valid = target.valid[lo..hi].iter().all(|&v| v);
    let difference = valid.then(|| difference(old, bytes));
    target.previous[lo..hi].copy_from_slice(bytes);
    target.valid[lo..hi].fill(true);
    current.pieces += 1;
    current.bytes += bytes.len() as u64;
    if let Some(d) = &difference {
        current.compared += bytes.len() as u64;
        current.changed += d.bytes;
        current.lanes += d.lanes;
    }
    let generation = current.id;
    let behind = current.behind;
    let (changed, lanes) = difference.as_ref().map_or((None, None), |d| (Some(d.bytes), Some(d.lanes)));
    let first = difference.as_ref().and_then(|d| d.first);
    let last = difference.as_ref().and_then(|d| d.last);
    let _ = writeln!(
        out,
        "piece\tgeneration={generation}\tbehind={behind}\tshadow={}\tstart={:#x}\toffset={lo:#x}\tbytes={}\tchanged={}\tlanes={}\tfirst={}\tlast={}",
        shadow.id(),
        target.start,
        bytes.len(),
        changed.map_or("cold".into(), |v| v.to_string()),
        lanes.map_or("cold".into(), |v| v.to_string()),
        first.map_or("-".into(), |v| format!("{v:#x}")),
        last.map_or("-".into(), |v| format!("{v:#x}")),
    );
}

pub(crate) fn end(after: u64) {
    let Some(state) = state() else { return };
    let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
    if state.current.pieces == 0 {
        return;
    }
    let declarations = std::mem::take(&mut state.declarations);
    let generation = state.current.id;
    for ((shadow, offset, bytes, pipelines), count) in declarations {
        let _ = writeln!(
            state.out,
            "declare\tgeneration={generation}\tshadow={shadow}\toffset={offset:#x}\tbytes={bytes}\tcount={count}\tpipelines={pipelines}"
        );
    }
    let State { out, current: c, .. } = &mut *state;
    let _ = writeln!(
        out,
        "summary\tgeneration={}\tbehind={}\tafter={after}\tpieces={}\tbytes={}\tcompared={}\tchanged={}\tlanes={}",
        c.id, c.behind, c.pieces, c.bytes, c.compared, c.changed, c.lanes
    );
    let _ = state.out.flush();
}

pub(crate) fn sync_begin(why: &'static str, written: &[(usize, usize)]) {
    let Some(state) = state() else { return };
    let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
    let hits: Vec<_> = state
        .targets
        .values()
        .flat_map(|target| {
            let start = target.start as usize;
            let end = start + target.len as usize;
            written.iter().filter_map(move |&(a, b)| {
                let lo = a.max(start);
                let hi = b.min(end);
                (lo < hi).then_some((target.start, lo - start, hi - lo))
            })
        })
        .collect();
    if hits.is_empty() {
        return;
    }
    state.next_sync += 1;
    let id = state.next_sync;
    let thread = crate::host::thread_id();
    state.active_sync.insert(thread, (id, why));
    for (start, lo, hi) in hits {
        let _ = writeln!(
            state.out,
            "sync_begin\tid={id}\tthread={thread}\twhy={why}\tstart={start:#x}\toffset={lo:#x}\tend={hi:#x}"
        );
    }
}

pub(crate) fn sync_end(us: u64) {
    let Some(state) = state() else { return };
    let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
    let thread = crate::host::thread_id();
    if let Some((id, why)) = state.active_sync.remove(&thread) {
        let _ = writeln!(state.out, "sync_end\tid={id}\tthread={thread}\twhy={why}\tus={us}");
        let _ = state.out.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_changed_bytes_and_lanes() {
        let old = vec![0; 96];
        let mut new = old.clone();
        new[3] = 1;
        new[4] = 2;
        new[35] = 3;
        new[95] = 4;
        assert_eq!(
            difference(&old, &new),
            Difference {
                bytes: 4,
                lanes: 3,
                first: Some(3),
                last: Some(96),
            }
        );
        assert_eq!(difference(&new, &new), Difference::default());
    }
}

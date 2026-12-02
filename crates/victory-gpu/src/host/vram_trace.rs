//! Opt-in per-frame correlation of VRAM pressure, transfers and waits.

use std::io::{BufWriter, Write};
use std::sync::atomic::Ordering;
use std::sync::{Mutex, OnceLock};

#[derive(Default)]
struct Previous {
    map_n: u64,
    map_us: u64,
    resident_n: u64,
    resident_us: u64,
    upload_n: u64,
    upload_bytes: u64,
    evicted_n: u64,
    evicted_bytes: u64,
    remade_n: u64,
    remade_bytes: u64,
    pso_wait_us: u64,
    gpu_wait_us: u64,
}

struct State {
    out: BufWriter<std::fs::File>,
    previous: Previous,
}

fn state() -> Option<&'static Mutex<State>> {
    static STATE: OnceLock<Option<Mutex<State>>> = OnceLock::new();
    STATE
        .get_or_init(|| {
            let path = std::env::var_os("VICTORY_VRAM_TRACE")?;
            if path.is_empty() {
                return None;
            }
            let path = std::path::PathBuf::from(path);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).ok()?;
            }
            let mut out = BufWriter::new(std::fs::File::create(path).ok()?);
            writeln!(out, "ts_ms\tframe\tframe_ms\tbudget_mb\tused_mb\tshared_mb\tfree_blocks_mb\tweighed_mb\tline_mb\tno_room\tmap_n\tmap_us\tresident_n\tresident_us\tupload_n\tupload_bytes\tevicted_n\tevicted_bytes\tremade_n\tremade_bytes\tpso_wait_us\tgpu_wait_us").ok()?;
            Some(Mutex::new(State {
                out,
                previous: Previous::default(),
            }))
        })
        .as_ref()
}

pub(crate) fn frame(frame_ms: f64) {
    let Some(state) = state() else { return };
    let Some(host) = super::host() else { return };
    let Some(memory) = host.video_memory() else { return };
    let Some([_budget, used, blocks, buffers, targets, line]) = crate::resource::room_terms(Some(memory)) else {
        return;
    };
    let weighed = used.saturating_sub(blocks) + buffers + targets;
    let load = |values: &[std::sync::atomic::AtomicU64], i: usize| values[i].load(Ordering::Relaxed);
    let current = Previous {
        map_n: load(&super::MAPPED, 0),
        map_us: load(&super::MAPPED, 1),
        resident_n: load(&super::RESIDENT, 0),
        resident_us: load(&super::RESIDENT, 1),
        upload_n: crate::draw::HEAP_TEXTURES.load(Ordering::Relaxed),
        upload_bytes: crate::draw::HEAP_TEXTURE_BYTES.load(Ordering::Relaxed),
        evicted_n: load(&crate::resource::KINDS, 2),
        evicted_bytes: load(&crate::resource::KINDS, 3),
        remade_n: load(&crate::resource::KINDS, 4),
        remade_bytes: load(&crate::resource::KINDS, 5),
        pso_wait_us: crate::pipeline::waited_us(),
        gpu_wait_us: load(&super::LATE_STATS, 12),
    };
    let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
    let State { out, previous: p } = &mut *state;
    let _ = writeln!(
        out,
        "{}\t{}\t{frame_ms:.3}\t{}\t{}\t{}\t{blocks}\t{weighed}\t{line}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
        super::now_ms(),
        crate::frame::current(),
        memory[0] >> 20,
        memory[1] >> 20,
        memory[3] >> 20,
        u8::from(weighed >= line),
        current.map_n - p.map_n,
        current.map_us - p.map_us,
        current.resident_n - p.resident_n,
        current.resident_us - p.resident_us,
        current.upload_n - p.upload_n,
        current.upload_bytes - p.upload_bytes,
        current.evicted_n - p.evicted_n,
        current.evicted_bytes - p.evicted_bytes,
        current.remade_n - p.remade_n,
        current.remade_bytes - p.remade_bytes,
        current.pso_wait_us - p.pso_wait_us,
        current.gpu_wait_us - p.gpu_wait_us,
    );
    state.previous = current;
    let _ = state.out.flush();
}

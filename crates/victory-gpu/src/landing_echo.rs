//! Avoid the TLS copy only for whole landing pages proved equal by a fresh
//! fault-contained comparison. Masks never survive the current refresh.

use super::KERNEL_PAGE;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        #[cfg(feature = "diagnostics")]
        if crate::copystat::mode() != 0 {
            return false;
        }
        std::env::var_os("VICTORY_BUFFER_ECHO_EQUAL4K").is_some_and(|v| v == "1")
    })
}

#[derive(Default)]
pub(super) struct Stats {
    eligible: u64,
    skipped: u64,
    fallback: u64,
    probe_ns: u64,
}

static TOTALS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

impl Stats {
    /// # Safety
    /// `held` is the caller's exclusive, readable shadow of [from, to).
    pub(super) unsafe fn compare(&mut self, from: usize, to: usize, held: *const u8) -> u32 {
        debug_assert!(to - from <= super::PAGE);
        let started = std::time::Instant::now();
        self.fallback += (to - from) as u64;
        let lead = from.wrapping_neg() & (KERNEL_PAGE - 1);
        let mut equal = 0u32;
        if to - from >= lead + KERNEL_PAGE && is_x86_feature_detected!("avx2") && crate::safecopy::on() {
            // Exclude remaps and book-only aliases during the probe. The
            // ordinary copy runs after this guard and can resolve either.
            if let Some(_guard) = crate::watch::title_memory_reading_now()
                && crate::watch::native_echo_range(from, to - from)
            {
                let end = to - to % KERNEL_PAGE;
                for at in (from + lead..end).step_by(KERNEL_PAGE) {
                    self.eligible += KERNEL_PAGE as u64;
                    // SAFETY: the host holds the matching 4 KiB. A fault on
                    // the title side returns false without materializing it.
                    if unsafe { crate::safecopy::echo_equal_page(at as *const u8, held.add(at - from)) } {
                        equal |= 1 << (at / KERNEL_PAGE - from / KERNEL_PAGE);
                    }
                }
            }
        }
        let skipped = u64::from(equal.count_ones()) * KERNEL_PAGE as u64;
        self.fallback -= skipped;
        self.skipped += skipped;
        self.probe_ns += started.elapsed().as_nanos() as u64;
        equal
    }

    pub(super) fn publish(self) {
        for (counter, value) in TOTALS.iter().zip([self.eligible, self.skipped, self.fallback, self.probe_ns]) {
            counter.fetch_add(value, Ordering::Relaxed);
        }
    }
}

pub(crate) fn report(frames: f64) {
    if enabled() {
        let [eligible_bytes, skipped_bytes, fallback_bytes, probe_ns] =
            TOTALS.each_ref().map(|c| c.swap(0, Ordering::Relaxed));
        tracing::info!(target: "victory_gpu::landing_echo", eligible_bytes, skipped_bytes, fallback_bytes, probe_ns,
            report_frames = frames, "4 KiB landing comparisons");
    }
}

/// Pass adjacent unresolved pages, including both partial edges, to the
/// same stock reader in address order. A zero mask is the original call.
pub(super) fn unmatched(from: usize, to: usize, mut equal: u32, mut fallback: impl FnMut(usize, usize)) {
    let base = from - from % KERNEL_PAGE;
    let mut pending = from;
    while equal != 0 {
        let at = base + equal.trailing_zeros() as usize * KERNEL_PAGE;
        debug_assert!(from <= at && at <= to - KERNEL_PAGE);
        if pending < at {
            fallback(pending, at);
        }
        pending = at + KERNEL_PAGE;
        equal &= equal - 1;
    }
    if pending < to {
        fallback(pending, to);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_keeps_partial_ends_and_groups_adjacent_misses() {
        let p = KERNEL_PAGE;
        for (from, to, mask, expected) in [
            (11, 5 * p + 9, 0b10010, vec![(11, p), (2 * p, 4 * p), (5 * p, 5 * p + 9)]),
            (11, 5 * p + 9, 0, vec![(11, 5 * p + 9)]),
            (p, 4 * p, 0b111, vec![]),
            (p - 3, 17 * p - 3, 1 << 15, vec![(p - 3, 15 * p), (16 * p, 17 * p - 3)]),
        ] {
            let mut seen = Vec::new();
            unmatched(from, to, mask, |a, b| seen.push((a, b)));
            assert_eq!(seen, expected);
        }
    }

    // The remap lock and the SoftViews registration are process-wide.
    fn isolated(name: &str) -> bool {
        if std::env::var_os("VICTORY_TEST_ECHO_CHILD").is_some() {
            return true;
        }
        let test = format!("shadow::landing_echo::tests::{name}");
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &test, "--test-threads=1"])
            .env("VICTORY_TEST_ECHO_CHILD", "1")
            .env("VICTORY_SAFE_COPY", "1")
            .env("VICTORY_BUFFER_ECHO_EQUAL4K", "1")
            .status().unwrap();
        assert!(status.success());
        false
    }

    #[test]
    fn stock_fallback_reads_holes_and_book_only_aliases() {
        if !isolated("stock_fallback_reads_holes_and_book_only_aliases") {
            return;
        }
        use super::super::{Shadow, joined};
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_NOACCESS, PAGE_READWRITE,
            VirtualAlloc, VirtualFree, VirtualProtect,
        };
        assert!(enabled());
        let p = KERNEL_PAGE;
        let len = 4 * p;
        // SAFETY: four private committed pages; native reads may fault on page 1.
        let at = unsafe { VirtualAlloc(std::ptr::null(), len, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) }.cast::<u8>();
        assert!(!at.is_null());
        let mut old = 0;
        let mut side = vec![7u8; len];
        unsafe {
            at.write_bytes(7, len);
            at.add(3 * p - 1).write(8);
            assert_ne!(VirtualProtect(at.add(p).cast(), p, PAGE_NOACCESS, &mut old), 0);
        }
        let from = at.addr();
        let copy = Shadow::unbacked(from as u64, side.as_mut_ptr(), len as u64, true);
        copy.note_landing(0, len);
        copy.take_landed(from, from + len);
        assert_eq!(joined(copy.take_dirty()), [(p, 3 * p)]);
        assert!(side[p..2 * p].iter().all(|&b| b == 0));
        assert_eq!(side[3 * p - 1], 8);
        assert!(side[3 * p..].iter().all(|&b| b == 7));

        // The native bytes on page 0 now match the mirror. A copy-only view
        // instead returns 0xab. A direct equality hit would drop this write.
        crate::watch::use_soft_views(crate::watch::SoftViews {
            materialize: |_, _| false, fault: |_, _| false,
            runs: |at, n| vec![(at, n)],
            read: |_, dst, n| {
                unsafe { dst.write_bytes(0xab, n) };
                (true, n)
            },
        });
        copy.note_landing(0, p);
        copy.take_landed(from, from + p);
        assert_eq!(copy.take_dirty(), [(0, p)]);
        assert!(side[..p].iter().all(|&b| b == 0xab));
        drop(copy);
        unsafe { VirtualFree(at.cast(), 0, MEM_RELEASE) };
    }

    /// CPU-only full landing path. Run this test in separate 0/1 processes.
    #[test]
    #[ignore]
    fn time_real_landed_pages() {
        use super::super::Shadow;
        const LEN: usize = 0x1412200;
        let p = KERNEL_PAGE;
        let pages = LEN.div_ceil(p);
        let mut memory = vec![0x5au8; LEN + p];
        let from = memory.as_mut_ptr().addr().next_multiple_of(p);
        let offset = from - memory.as_ptr().addr();
        let title = &mut memory[offset..offset + LEN];
        let mut side = vec![0x5au8; LEN];
        let copy = Shadow::unbacked(from as u64, side.as_mut_ptr(), LEN as u64, true);
        for scene in ["equal", "cluster", "scattered", "changed"] {
            let dirty = (0..pages).filter(|&i| match scene {
                "equal" => false,
                "cluster" => (i % 1024) < 86,
                "scattered" => i % 12 == 0,
                _ => true,
            }).collect::<Vec<_>>();
            let changed_bytes: usize = dirty.iter().map(|&i| p.min(LEN - i * p)).sum();
            for sample in 0..8 {
                for &page in &dirty {
                    // Exercise distinct offsets while keeping the full pages checked.
                    let at = page * p;
                    let within = (page * 59 + 13) % p.min(LEN - at);
                    title[at + within] ^= 1;
                }
                copy.note_landing(0, LEN);
                let began = std::time::Instant::now();
                copy.take_landed(from, from + LEN);
                let elapsed_ns = began.elapsed().as_nanos();
                assert_eq!(side.as_slice(), title);
                assert_eq!(copy.take_dirty().iter().map(|(a, b)| b - a).sum::<usize>(), changed_bytes);
                if sample >= 2 {
                    println!("ECHO_MEASURE,{},{scene},{sample},{elapsed_ns},{LEN},{changed_bytes}", u8::from(enabled()));
                }
            }
        }
    }

    #[test]
    fn exact_match_then_title_write_and_busy_mapping() {
        if !is_x86_feature_detected!("avx2") || !isolated("exact_match_then_title_write_and_busy_mapping") {
            return;
        }
        let p = KERNEL_PAGE;
        let mut title = vec![7u8; 5 * p];
        let from = title.as_mut_ptr().addr().next_multiple_of(p);
        let offset = from - title.as_ptr().addr();
        let held = vec![7u8; 3 * p];
        let mut stats = Stats::default();
        let check = |stats: &mut Stats| unsafe { stats.compare(from, from + 3 * p, held.as_ptr()) };
        assert_eq!(check(&mut stats), 0b111);
        title[offset + 2 * p - 1] = 8;
        assert_eq!(check(&mut stats), 0b101);
        std::thread::scope(|scope| {
            let (held_tx, held_rx) = std::sync::mpsc::sync_channel(0);
            let (done_tx, done_rx) = std::sync::mpsc::sync_channel(0);
            scope.spawn(move || {
                let _writer = crate::watch::title_memory_remapping();
                held_tx.send(()).unwrap();
                done_rx.recv().unwrap();
            });
            held_rx.recv().unwrap();
            let busy = check(&mut stats);
            done_tx.send(()).unwrap();
            assert_eq!(busy, 0);
        });
        assert_eq!(stats.eligible, (6 * p) as u64);
        assert_eq!(stats.skipped, (5 * p) as u64);
        assert_eq!(stats.fallback, (4 * p) as u64);
    }
}

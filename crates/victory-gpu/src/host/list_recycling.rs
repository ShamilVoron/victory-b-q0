//! The relay has already retired these lists. Decide which CPU thread
//! resets them, without changing the fences or the idle pool's ownership.
use std::sync::atomic::{
    AtomicBool, AtomicU64,
    Ordering::{Acquire, Relaxed, Release},
};

const READY_RESERVE: usize = 48;
const DEFERRED_FLIGHTS: usize = 8;
pub(super) const HELPER_BATCH: usize = 4;

pub(super) fn enabled() -> bool {
    crate::asked_for!("VICTORY_LIST_RECYCLE_ASIDE")
}

pub(super) fn can_defer(ready: Option<usize>, completed: usize) -> bool {
    completed <= DEFERRED_FLIGHTS && ready.is_some_and(|count| count >= READY_RESERVE)
}

pub(super) fn drain_count(total: usize, lag: usize, limit: usize) -> (usize, bool) {
    let completed = total.saturating_sub(lag);
    (completed.min(limit), completed > limit)
}

static ACTIVE: AtomicBool = AtomicBool::new(false);

pub(super) struct Helper;

impl Helper {
    pub(super) fn entered() -> Self {
        ACTIVE.store(true, Release);
        Self
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        ACTIVE.store(false, Release);
    }
}

pub(super) fn active() -> bool {
    ACTIVE.load(Acquire)
}

static COUNTS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

pub(super) fn note_deferred(completed: usize) {
    if completed != 0 {
        COUNTS[0].fetch_add(1, Relaxed);
        COUNTS[3].fetch_max(completed as u64, Relaxed);
    }
}

pub(super) fn note_inline(completed: usize) {
    COUNTS[1].fetch_add(completed as u64, Relaxed);
}

pub(super) fn note_helper(completed: usize) {
    COUNTS[2].fetch_add(completed as u64, Relaxed);
}

pub(super) fn line() {
    if !enabled() {
        return;
    }
    let [
        deferred_calls,
        inline_flights,
        helper_flights,
        max_pending_flights,
    ] = COUNTS.each_ref().map(|count| count.swap(0, Relaxed));
    tracing::info!(
        deferred_calls,
        inline_flights,
        helper_flights,
        max_pending_flights,
        "recycling of settled command lists since the previous frame report"
    );
}

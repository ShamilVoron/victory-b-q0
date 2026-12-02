//! The relay owns these old images. The GPU and CPU reference at a slot always represent
//! the same complete, previously fetched 64 KiB piece, independent of mutable title memory.
use std::collections::{HashMap, HashSet};

pub(super) const PIECE: usize = 64 << 10;
pub(super) const SLOTS: usize = 256;
pub(super) const ENTRY: usize = 36;
const EXCLUDED_SIZE: u64 = 21_045_760;
pub(super) const LIMIT: usize = 64 << 20;
type Key = (u64, usize);

#[derive(Default)]
pub(super) struct Directory {
    keys: HashMap<Key, usize>,
    slots: Vec<(Key, u64, Box<[u8]>)>,
    clock: u64,
}
#[derive(Clone, Copy)]
pub(super) struct Part {
    pub index: usize,
    pub slot: usize,
    pub warm: bool,
}

/// Bounds the cost of repeated dense generations. A skipped fetch uses the
/// ordinary full readback; its old image must be forgotten before probing again.
#[derive(Default)]
pub(super) struct Adaptive {
    skip: u32,
    backoff: u32,
    sparse: u32,
}
impl Adaptive {
    pub(super) fn attempt(&mut self) -> bool {
        if self.skip == 0 { return true; }
        self.skip -= 1;
        false
    }
    /// Called only after a successful, fenced generation and CPU restoration.
    /// Returns true when the reference directory must be invalidated.
    pub(super) fn observe(&mut self, changed: usize, capacity: usize) -> bool {
        // The payload is fixed-size even when only a few records changed. A
        // near-full packet has little upside and risks an overflow retry.
        if capacity > 0 && changed.saturating_mul(100) >= capacity.saturating_mul(85) {
            self.backoff = if self.backoff == 0 { 8 } else { (self.backoff * 2).min(128) };
            self.skip = self.backoff;
            self.sparse = 0;
            true
        } else {
            self.sparse += 1;
            if self.sparse >= 8 { self.backoff = 0; }
            false
        }
    }
    #[cfg(test)]
    pub(super) fn skipped(&self) -> u32 { self.skip }
}
impl Directory {
    /// Retain the allocations but forget every reference generation.
    pub(super) fn invalidate(&mut self) {
        self.keys.clear();
    }
    // Each slot is unique within this dispatch. Reserve all hits before replacing any old keys.
    pub(super) fn select(&mut self, spans: &[(u64, u64, usize, usize)]) -> Vec<Part> {
        let mut unique = HashSet::new();
        let mut candidates = Vec::new();
        for (i, &(id, size, lo, hi)) in spans.iter().enumerate() {
            if size != EXCLUDED_SIZE
                && lo.is_multiple_of(PIECE)
                && hi.checked_sub(lo) == Some(PIECE)
                && unique.insert((id, lo))
            {
                candidates.push((i, (id, lo)));
                if candidates.len() == SLOTS {
                    break;
                }
            }
        }
        if candidates.is_empty() {
            return Vec::new();
        }
        let mut pinned = [false; SLOTS];
        for (_, key) in &candidates {
            if let Some(slot) = self.keys.get(key) {
                pinned[*slot] = true;
            }
        }
        self.clock += 1;
        let mut out = Vec::with_capacity(candidates.len());
        for (index, key) in candidates {
            let (slot, warm) = if let Some(&slot) = self.keys.get(&key) {
                (slot, true)
            } else {
                let slot = if self.slots.len() < SLOTS {
                    self.slots.push((key, 0, vec![0; PIECE].into_boxed_slice()));
                    self.slots.len() - 1
                } else {
                    let slot = self
                        .slots
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| !pinned[*i])
                        .min_by_key(|(_, v)| v.1)
                        .unwrap()
                        .0;
                    self.keys.remove(&self.slots[slot].0);
                    self.slots[slot].0 = key;
                    slot
                };
                self.keys.insert(key, slot);
                (slot, false)
            };
            pinned[slot] = true;
            self.slots[slot].1 = self.clock;
            out.push(Part { index, slot, warm });
        }
        out
    }
    pub(super) fn bytes(&mut self, slot: usize) -> &mut [u8] {
        &mut self.slots[slot].2
    }
}
pub(super) fn captured_layout(spans: &[(u64, u64, usize, usize)]) -> Option<(Vec<usize>, usize)> {
    let mut next = 0usize;
    let mut offsets = Vec::with_capacity(spans.len());
    for &(_, _, lo, hi) in spans {
        offsets.push(next);
        next = next
            .checked_add(hi.checked_sub(lo)?)?
            .checked_next_multiple_of(16)?;
        if next > LIMIT {
            return None;
        }
    }
    Some((offsets, next))
}
pub(super) fn packet_capacity(warm: usize) -> usize {
    warm * PIECE / 8 / ENTRY
}
pub(super) fn patch(
    dir: &mut Directory,
    selected: &[Part],
    packet: &[u8],
) -> Result<(), &'static str> {
    if !packet.len().is_multiple_of(ENTRY) {
        return Err("truncated packet");
    }
    for entry in packet.chunks_exact(ENTRY) {
        let record = u32::from_le_bytes(entry[..4].try_into().unwrap()) as usize;
        let item = selected
            .get(record / (PIECE / 32))
            .filter(|s| s.warm)
            .ok_or("invalid record")?;
        let at = record % (PIECE / 32) * 32;
        dir.bytes(item.slot)[at..at + 32].copy_from_slice(&entry[4..]);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn span(id: u64) -> (u64, u64, usize, usize) {
        (id, 2 * PIECE as u64, 0, PIECE)
    }
    #[test]
    fn adaptive_dense_backoff_and_sparse_recovery() {
        let mut a = Adaptive::default();
        assert!(a.attempt());
        assert!(a.observe(86, 100));
        assert_eq!(a.skipped(), 8);
        for _ in 0..8 { assert!(!a.attempt()); }
        assert!(a.attempt());
        assert!(a.observe(100, 100));
        assert_eq!(a.skipped(), 16);
        for _ in 0..16 { assert!(!a.attempt()); }
        assert!(a.attempt());
        for _ in 0..8 { assert!(!a.observe(20, 100)); }
        assert!(a.observe(90, 100));
        assert_eq!(a.skipped(), 8);
    }
    #[test]
    fn bypass_invalidates_references_even_when_keys_recur() {
        let mut d = Directory::default();
        assert!(!d.select(&[span(7)])[0].warm);
        assert!(d.select(&[span(7)])[0].warm);
        d.invalidate();
        assert!(!d.select(&[span(7)])[0].warm);
    }
    #[test]
    fn whole_pieces_have_distinct_pinned_generations() {
        let mut d = Directory::default();
        let all: Vec<_> = (0..SLOTS as u64).map(span).collect();
        let a = d.select(&all);
        assert_eq!(a.len(), SLOTS);
        assert!(a.iter().all(|p| !p.warm));
        d.bytes(a[0].slot)[0] = 42;
        let mut again = vec![
            span(999),
            span(0),
            span(0),
            (9, EXCLUDED_SIZE, 0, PIECE),
            (88, 131072, 1, PIECE + 1),
        ];
        again.push((99, 131072, 0, PIECE - 1));
        let b = d.select(&again);
        assert_eq!(b.len(), 2);
        assert_ne!(b[0].slot, b[1].slot);
        assert!(!b[0].warm && b[1].warm);
        assert_eq!(d.bytes(b[1].slot)[0], 42);
        assert!(!d.select(&[span(1)])[0].warm); // the earliest unpinned key was replaced
    }
    #[test]
    fn packet_accepts_only_the_captured_warm_piece_and_last_lane() {
        let mut d = Directory::default();
        d.select(&[span(1)]);
        let selected = d.select(&[span(2), span(1)]);
        let mut wire = vec![0x87; ENTRY];
        wire[..4].copy_from_slice(&4095u32.to_le_bytes());
        patch(&mut d, &selected, &wire).unwrap();
        assert_eq!(&d.bytes(selected[1].slot)[PIECE - 32..], &[0x87; 32]);
        for bad in [0u32, 4096] {
            wire[..4].copy_from_slice(&bad.to_le_bytes());
            assert!(patch(&mut d, &selected, &wire).is_err());
        }
        assert!(patch(&mut d, &selected, &wire[..10]).is_err());
    }
    #[test]
    fn captured_offsets_preserve_partial_raw_ranges_and_cap() {
        assert_eq!(
            captured_layout(&[(0, 100, 3, 6), span(12)]),
            Some((vec![0, 16], PIECE + 16))
        );
        assert!(captured_layout(&[(1, 10, 3, 2)]).is_none());
        assert!(captured_layout(&[(1, 100, 0, LIMIT + 1)]).is_none());
        assert_eq!(packet_capacity(77) * ENTRY, 630756);
    }
}

//! A bounded diagnostic replay. Fetched bytes remain untouched.
//! Every key participates in the same eviction policy. A stable sample
//! keeps the bytes required to validate the proposed sparse packet.

use std::collections::{BTreeMap, HashMap};

const PIECE: usize = 64 << 10;
const LANE: usize = 32;
const ENTRY: usize = LANE + size_of::<u32>();
const HEADER: usize = size_of::<u32>();

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
struct Key {
    object: u64,
    offset: usize,
}

impl Key {
    fn sampled(self, mask: u64) -> bool {
        let mut hash = self.object ^ (self.offset / PIECE) as u64;
        hash = (hash ^ (hash >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        hash = (hash ^ (hash >> 27)).wrapping_mul(0x94d049bb133111eb);
        (hash ^ (hash >> 31)) & mask == 0
    }
}

struct Held {
    order: u64,
    sample: Option<Vec<u8>>,
}

#[derive(Debug, Default)]
pub(super) struct Totals {
    pub(super) raw_bytes: u64,
    pub(super) excluded_bytes: u64,
    pub(super) eligible_bytes: u64,
    pub(super) reference_hit_bytes: u64,
    pub(super) sampled_bytes: u64,
    pub(super) sampled_hit_bytes: u64,
    pub(super) reference_wire_bytes: u64,
    pub(super) zero_wire_bytes: u64,
    pub(super) evictions: u64,
    pub(super) mismatches: u64,
}

pub(super) struct Replay {
    capacity: usize,
    skip_resource_bytes: usize,
    sample_mask: u64,
    next: u64,
    held: HashMap<Key, Held>,
    order: BTreeMap<u64, Key>,
    packet: Vec<(u32, [u8; LANE])>,
    pub(super) totals: Totals,
}

impl Replay {
    pub(super) fn new(capacity: usize, skip_resource_bytes: usize, sample_rate: usize) -> Self {
        assert!(capacity > 0 && sample_rate.is_power_of_two());
        Self {
            capacity,
            skip_resource_bytes,
            sample_mask: (sample_rate - 1) as u64,
            next: 0,
            held: HashMap::with_capacity(capacity),
            order: BTreeMap::new(),
            packet: Vec::new(),
            totals: Totals::default(),
        }
    }

    pub(super) fn observe(&mut self, object: u64, resource_bytes: usize, offset: usize, bytes: &[u8]) {
        self.totals.raw_bytes += bytes.len() as u64;
        if bytes.len() != PIECE || !offset.is_multiple_of(PIECE) ||
            resource_bytes == self.skip_resource_bytes
        {
            self.totals.excluded_bytes += bytes.len() as u64;
            return;
        }
        self.totals.eligible_bytes += PIECE as u64;
        let key = Key { object, offset };
        let sampled = key.sampled(self.sample_mask);
        let previous = self.held.remove(&key);
        if let Some(ref previous) = previous {
            self.order.remove(&previous.order);
            self.totals.reference_hit_bytes += PIECE as u64;
        } else if self.held.len() == self.capacity {
            let (_, earliest) = self.order.pop_first().expect("full cache has an oldest piece");
            self.held.remove(&earliest);
            self.totals.evictions += 1;
        }

        let sample = if sampled {
            self.totals.sampled_bytes += PIECE as u64;
            let nonzero = bytes.chunks_exact(LANE)
                .filter(|lane| lane.iter().any(|&byte| byte != 0))
                .count();
            self.totals.zero_wire_bytes += wire_bytes(nonzero) as u64;
            if let Some(mut prior) = previous.and_then(|value| value.sample) {
                self.totals.sampled_hit_bytes += PIECE as u64;
                self.packet.clear();
                for (index, (old, new)) in prior.chunks_exact(LANE).zip(bytes.chunks_exact(LANE)).enumerate() {
                    if old != new {
                        self.packet.push((index as u32, new.try_into().unwrap()));
                    }
                }
                self.totals.reference_wire_bytes += wire_bytes(self.packet.len()) as u64;
                if HEADER + ENTRY * self.packet.len() >= PIECE {
                    prior.copy_from_slice(bytes);
                } else {
                    for (index, lane) in &self.packet {
                        let start = *index as usize * LANE;
                        prior[start..start + LANE].copy_from_slice(lane);
                    }
                    if prior != bytes {
                        self.totals.mismatches += 1;
                        prior.copy_from_slice(bytes);
                    }
                }
                Some(prior)
            } else {
                Some(bytes.to_vec())
            }
        } else {
            None
        };

        self.next += 1;
        self.order.insert(self.next, key);
        self.held.insert(key, Held { order: self.next, sample });
    }
}

fn wire_bytes(lanes: usize) -> usize {
    (HEADER + lanes * ENTRY).min(PIECE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_single_changed_lane_reconstructs_every_byte() {
        let mut replay = Replay::new(4, 0, 1);
        let mut sample = vec![0; PIECE];
        replay.observe(1, 2 * PIECE, 0, &sample);
        sample[511] = 6;
        replay.observe(1, 2 * PIECE, 0, &sample);
        assert_eq!(replay.totals.reference_hit_bytes, PIECE as u64);
        assert_eq!(replay.totals.sampled_hit_bytes, PIECE as u64);
        assert_eq!(replay.totals.reference_wire_bytes, (HEADER + ENTRY) as u64);
        assert_eq!(replay.totals.zero_wire_bytes, (2 * HEADER + ENTRY) as u64);
        assert_eq!(replay.totals.mismatches, 0);
        assert_eq!(replay.held[&Key { object: 1, offset: 0 }].sample.as_ref().unwrap(), &sample);
    }

    #[test]
    fn reuse_after_eviction_and_reallocation_counts_as_raw() {
        let mut replay = Replay::new(2, 0, 1);
        let data = vec![4; PIECE];
        for object in [1, 2, 1, 3, 2] {
            replay.observe(object, PIECE, 0, &data);
        }
        assert_eq!(replay.totals.reference_hit_bytes, PIECE as u64);
        assert_eq!(replay.totals.reference_wire_bytes, HEADER as u64);
        assert_eq!(replay.totals.evictions, 2);
        assert_eq!(replay.held.len(), 2);
        assert_eq!(replay.held.len(), replay.order.len());
    }

    #[test]
    fn partial_and_excluded_resources_never_seed_the_cache() {
        let mut replay = Replay::new(1, 7 * PIECE, 1);
        let data = vec![0; PIECE];
        replay.observe(1, 7 * PIECE, 0, &data);
        replay.observe(2, 8 * PIECE, LANE, &data);
        replay.observe(3, 8 * PIECE, PIECE, &data[..PIECE - LANE]);
        assert_eq!(replay.totals.excluded_bytes, (3 * PIECE - LANE) as u64);
        assert_eq!(replay.totals.eligible_bytes, 0);
        assert!(replay.held.is_empty());
    }

    #[test]
    fn dense_changes_fall_back_to_whole_bytes() {
        let mut replay = Replay::new(2, 0, 1);
        replay.observe(1, PIECE, 0, &vec![9; PIECE]);
        replay.observe(1, PIECE, 0, &vec![8; PIECE]);
        replay.observe(1, PIECE, 0, &vec![8; PIECE]);
        assert_eq!(replay.totals.reference_wire_bytes, (PIECE + HEADER) as u64);
        assert_eq!(replay.totals.zero_wire_bytes, (3 * PIECE) as u64);
        assert_eq!(replay.totals.mismatches, 0);
    }
}

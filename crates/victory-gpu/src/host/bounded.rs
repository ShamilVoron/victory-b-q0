//! Optional exact transport for whole, repeated relay pieces on the renderer's RTX 5060.
//! The relay alone owns this state and retires all work before handing bytes to stock merging.
use super::bounded_layout::{self as layout, Directory, ENTRY, PIECE, SLOTS};
use super::*;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, E_FAIL, WAIT_OBJECT_0};
use windows::core::{Error, Result, s};

type Piece = (std::sync::Arc<crate::shadow::Shadow>, usize, usize, u64);
const COMMON: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_COMMON;
const UAV: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
const DST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_COPY_DEST;
const META_SIZE: usize = SLOTS * 16;
const PACKET_SIZE: usize = SLOTS * PIECE / 8;
fn err() -> Error {
    Error::from_hresult(E_FAIL)
}
pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("VICTORY_BOUNDED_READBACK"))
}
fn buffer(
    d: &ID3D12Device,
    bytes: usize,
    heap: D3D12_HEAP_TYPE,
    flags: D3D12_RESOURCE_FLAGS,
) -> Result<ID3D12Resource> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: bytes as u64,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: flags,
        ..Default::default()
    };
    let state = if heap == D3D12_HEAP_TYPE_UPLOAD {
        D3D12_RESOURCE_STATE_GENERIC_READ
    } else if heap == D3D12_HEAP_TYPE_READBACK {
        DST
    } else {
        COMMON
    };
    let mut out = None;
    let props = if heap == D3D12_HEAP_TYPE_CUSTOM {
        D3D12_HEAP_PROPERTIES {
            Type: heap,
            CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
            MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
            ..Default::default()
        }
    } else {
        D3D12_HEAP_PROPERTIES {
            Type: heap,
            ..Default::default()
        }
    };
    // SAFETY: committed relay-owned allocations. They are resident before use and held through every fence.
    unsafe {
        d.CreateCommittedResource(&props, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut out)?;
    }
    out.ok_or_else(err)
}
fn local(d: &ID3D12Device, n: usize, uav: bool) -> Result<ID3D12Resource> {
    buffer(
        d,
        n,
        D3D12_HEAP_TYPE_DEFAULT,
        if uav {
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS
        } else {
            D3D12_RESOURCE_FLAG_NONE
        },
    )
}
struct Mapped {
    resource: ID3D12Resource,
    address: usize,
}
impl Mapped {
    fn new(d: &ID3D12Device, n: usize, heap: D3D12_HEAP_TYPE) -> Result<Self> {
        let resource = buffer(d, n, heap, D3D12_RESOURCE_FLAG_NONE)?;
        let mut ptr = std::ptr::null_mut();
        let read = D3D12_RANGE {
            Begin: 0,
            End: if heap == D3D12_HEAP_TYPE_READBACK {
                n
            } else {
                0
            },
        };
        // SAFETY: persistent mapping, only the relay reads/writes it after its preceding fence.
        unsafe {
            resource.Map(0, Some(&read), Some(&mut ptr))?;
        }
        if ptr.is_null() {
            return Err(err());
        }
        Ok(Self {
            resource,
            address: ptr as usize,
        })
    }
}
struct List {
    alloc: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    exec: ID3D12CommandList,
}
impl List {
    fn new(d: &ID3D12Device, kind: D3D12_COMMAND_LIST_TYPE) -> Result<Self> {
        // SAFETY: all created from the same adapter and closed before first reset.
        unsafe {
            let alloc = d.CreateCommandAllocator(kind)?;
            let list: ID3D12GraphicsCommandList = d.CreateCommandList(0, kind, &alloc, None)?;
            list.Close()?;
            let exec = list.cast()?;
            Ok(Self { alloc, list, exec })
        }
    }
    fn begin(&self) -> Result<&ID3D12GraphicsCommandList> {
        // SAFETY: the preceding use is retired by the end-to-end copy fence.
        unsafe {
            self.alloc.Reset()?;
            self.list.Reset(&self.alloc, None)?;
        }
        Ok(&self.list)
    }
    fn send(&self, q: &ID3D12CommandQueue) -> Result<()> {
        unsafe {
            self.list.Close()?;
            q.ExecuteCommandLists(&[Some(self.exec.clone())]);
        }
        Ok(())
    }
}
struct Event(HANDLE);
impl Drop for Event {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

#[derive(Default, Clone, Copy)]
pub(super) struct Stats {
    pub logical: u64,
    pub raw: u64,
    pub delta: u64,
    pub fallback: u64,
    pub eligible: u64,
    pub changed: u64,
    pub overflow: u64,
    pub batches: u64,
    pub compressed: u64,
    pub transport_us: u64,
    pub restore_us: u64,
    pub merge_us: u64,
    pub merged: u64,
    pub cold: u64,
}
impl Stats {
    pub(super) fn raw(total: u64) -> Self {
        Self {
            logical: total,
            raw: total,
            batches: 1,
            ..Default::default()
        }
    }
    fn add(&mut self, x: Self) {
        self.logical += x.logical;
        self.raw += x.raw;
        self.delta += x.delta;
        self.fallback += x.fallback;
        self.eligible += x.eligible;
        self.changed += x.changed;
        self.overflow += x.overflow;
        self.batches += x.batches;
        self.compressed += x.compressed;
        self.transport_us += x.transport_us;
        self.restore_us += x.restore_us;
        self.merge_us += x.merge_us;
        self.merged += x.merged;
        self.cold += x.cold;
    }
}
pub(super) struct Telemetry {
    since: Instant,
    counts: Stats,
}
impl Default for Telemetry {
    fn default() -> Self {
        Self {
            since: Instant::now(),
            counts: Stats::default(),
        }
    }
}
impl Telemetry {
    pub(super) fn note(&mut self, x: Stats) {
        self.counts.add(x);
        if self.since.elapsed() < Duration::from_secs(1) {
            return;
        }
        let a = std::mem::take(&mut self.counts);
        self.since = Instant::now();
        tracing::info!(target:"victory_gpu::bounded_readback",batches=a.batches,encoded_batches=a.compressed,
            raw_equivalent_bytes=a.logical,raw_wire_bytes=a.raw,delta_wire_bytes=a.delta,overflow_raw_bytes=a.fallback,
            total_wire_bytes=a.raw+a.delta+a.fallback,warm_eligible_bytes=a.eligible,cold_seed_bytes=a.cold,
            exact_changed_records=a.changed,overflows=a.overflow,transport_us=a.transport_us,restore_us=a.restore_us,
            merge_us=a.merge_us,merged_guest_bytes=a.merged,"bounded relay readback since preceding report");
    }
}
pub(super) struct Transport {
    d: ID3D12Device,
    compute: ID3D12CommandQueue,
    capture: List,
    raw: List,
    encode: List,
    result: List,
    cf: ID3D12Fence,
    ef: ID3D12Fence,
    cursor: u64,
    event: Event,
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
    old: ID3D12Resource,
    packet: ID3D12Resource,
    count: ID3D12Resource,
    meta: Mapped,
    down: Mapped,
    sealed: Option<(ID3D12Resource, usize)>,
    directory: Directory,
    adaptive: layout::Adaptive,
}
impl Transport {
    pub(super) fn new(d: &ID3D12Device) -> Result<Option<Self>> {
        // SAFETY: inspect the real host device, not an environment hint or adapter ordinal.
        unsafe {
            let factory: IDXGIFactory4 = CreateDXGIFactory1()?;
            let ad: IDXGIAdapter1 = factory.EnumAdapterByLuid(d.GetAdapterLuid())?;
            let desc = ad.GetDesc1()?;
            let name = String::from_utf16_lossy(&desc.Description);
            if desc.VendorId != 0x10de || !name.trim_end_matches('\0').ends_with("RTX 5060") {
                return Ok(None);
            }
            let code = super::compile(include_str!("bounded.hlsl"), s!("main"), s!("cs_5_1"))?;
            let root = d.CreateRootSignature(0, &code)?;
            let pso = d.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                CS: D3D12_SHADER_BYTECODE {
                    pShaderBytecode: code.as_ptr().cast(),
                    BytecodeLength: code.len(),
                },
                ..Default::default()
            })?;
            let compute = d.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                Type: D3D12_COMMAND_LIST_TYPE_COMPUTE,
                ..Default::default()
            })?;
            let meta = Mapped::new(d, META_SIZE + 4, D3D12_HEAP_TYPE_UPLOAD)?;
            std::ptr::write_unaligned((meta.address + META_SIZE) as *mut u32, 0);
            let t = Self {
                d: d.clone(),
                compute,
                capture: List::new(d, D3D12_COMMAND_LIST_TYPE_COPY)?,
                raw: List::new(d, D3D12_COMMAND_LIST_TYPE_COPY)?,
                encode: List::new(d, D3D12_COMMAND_LIST_TYPE_COMPUTE)?,
                result: List::new(d, D3D12_COMMAND_LIST_TYPE_COPY)?,
                cf: d.CreateFence(0, D3D12_FENCE_FLAG_NONE)?,
                ef: d.CreateFence(0, D3D12_FENCE_FLAG_NONE)?,
                cursor: 0,
                event: Event(CreateEventW(None, false, false, None)?),
                root,
                pso,
                old: local(d, SLOTS * PIECE, true)?,
                packet: local(d, PACKET_SIZE, true)?,
                count: local(d, 4, true)?,
                meta,
                down: Mapped::new(d, PACKET_SIZE + 4, D3D12_HEAP_TYPE_READBACK)?,
                sealed: None,
                directory: Directory::default(),
                adaptive: layout::Adaptive::default(),
            };
            tracing::info!(target:"victory_gpu::bounded_readback",adapter=%name.trim_end_matches('\0'),slots=SLOTS,
                "bounded readback ready on renderer's adapter");
            Ok(Some(t))
        }
    }
    fn wait(&self, q: &ID3D12CommandQueue, value: u64) -> Result<()> {
        unsafe {
            q.Signal(&self.cf, value)?;
            self.cf.SetEventOnCompletion(value, self.event.0)?;
            if WaitForSingleObject(self.event.0, INFINITE) != WAIT_OBJECT_0
                || self.cf.GetCompletedValue() != value
            {
                return Err(err());
            }
        }
        Ok(())
    }
    // None is returned only before submission, and before touching the directory. The caller can use stock.
    // From capture onward any D3D execution failure is handled like the stock fetch failure.
    pub(super) fn fetch(
        &mut self,
        q: &ID3D12CommandQueue,
        pieces: &[Piece],
        out: &ID3D12Resource,
        mapped: usize,
        total: u64,
        meanwhile: &mut dyn FnMut(),
    ) -> Result<Option<Stats>> {
        let began = Instant::now();
        let spans: Vec<_> = pieces
            .iter()
            .map(|(s, lo, hi, _)| (s.id(), s.span().1, *lo, *hi))
            .collect();
        if !spans.iter().any(|&(_, size, lo, hi)| {
            size != 21_045_760 && lo.is_multiple_of(PIECE) && hi.checked_sub(lo) == Some(PIECE)
        }) {
            return Ok(None);
        }
        if !self.adaptive.attempt() {
            // Stock copies the complete requested generation. Dropping both
            // references makes the next attempt cold, never a stale delta.
            self.directory.invalidate();
            return Ok(None);
        }
        let Some((offsets, required)) = layout::captured_layout(&spans) else {
            return Ok(None);
        };
        if self.sealed.as_ref().is_none_or(|(_, n)| *n < required) {
            let n = required.next_multiple_of(1 << 20);
            let Ok(r) = local(&self.d, n, false) else {
                return Ok(None);
            };
            self.sealed = Some((r, n));
        }
        let sealed = self.sealed.as_ref().unwrap().0.clone();
        let selected = self.directory.select(&spans);
        if selected.is_empty() {
            return Ok(None);
        }
        let warm = selected.iter().filter(|p| p.warm).count();
        let cap = layout::packet_capacity(warm);
        let mut warm_at = vec![false; pieces.len()];
        for (i, p) in selected.iter().enumerate() {
            warm_at[p.index] = p.warm;
            let entry = [offsets[p.index] as u32, p.slot as u32, u32::from(p.warm), 0];
            unsafe {
                std::ptr::copy_nonoverlapping(
                    entry.as_ptr(),
                    (self.meta.address + i * 16) as *mut u32,
                    4,
                );
            }
        }
        self.cursor = self.cursor.checked_add(3).ok_or_else(err)?;
        let seal_fence = self.cursor - 2;
        let final_fence = self.cursor - 1;
        // SAFETY: one relay, no work survives a successful fetch except its persistent, private old images.
        unsafe {
            let list = self.capture.begin()?;
            for ((shadow, lo, hi, _), offset) in pieces.iter().zip(&offsets) {
                list.CopyBufferRegion(
                    &sealed,
                    *offset as u64,
                    &shadow.buffer,
                    *lo as u64,
                    (hi - lo) as u64,
                );
            }
            // End COMMON for concurrent reads by the compute and copy queues.
            list.ResourceBarrier(&[transition(&sealed, DST, COMMON)]);
            self.capture.send(q)?;
            q.Signal(&self.cf, seal_fence)?;
            let list = self.raw.begin()?;
            for (i, (_, lo, hi, at)) in pieces.iter().enumerate() {
                if !warm_at[i] {
                    list.CopyBufferRegion(out, *at, &sealed, offsets[i] as u64, (hi - lo) as u64);
                }
            }
            self.raw.send(q)?;
            let list = self.encode.begin()?;
            self.compute.Wait(&self.cf, seal_fence)?;
            list.CopyBufferRegion(&self.count, 0, &self.meta.resource, META_SIZE as u64, 4);
            list.ResourceBarrier(&[
                transition(&self.count, DST, UAV),
                transition(&self.old, COMMON, UAV),
                transition(&self.packet, COMMON, UAV),
            ]);
            list.SetComputeRootSignature(&self.root);
            list.SetPipelineState(&self.pso);
            let constants = [selected.len() as u32, cap as u32];
            list.SetComputeRoot32BitConstants(0, 2, constants.as_ptr().cast(), 0);
            list.SetComputeRootShaderResourceView(1, sealed.GetGPUVirtualAddress());
            list.SetComputeRootShaderResourceView(2, self.meta.resource.GetGPUVirtualAddress());
            list.SetComputeRootUnorderedAccessView(3, self.old.GetGPUVirtualAddress());
            list.SetComputeRootUnorderedAccessView(4, self.packet.GetGPUVirtualAddress());
            list.SetComputeRootUnorderedAccessView(5, self.count.GetGPUVirtualAddress());
            list.Dispatch((selected.len() * 16) as u32, 1, 1);
            list.ResourceBarrier(&[
                transition(&self.packet, UAV, COMMON),
                transition(&self.count, UAV, COMMON),
                transition(&self.old, UAV, COMMON),
            ]);
            self.encode.send(&self.compute)?;
            self.compute.Signal(&self.ef, seal_fence)?;
            q.Wait(&self.ef, seal_fence)?;
            let list = self.result.begin()?;
            list.CopyBufferRegion(&self.down.resource, 0, &self.count, 0, 4);
            if cap > 0 {
                list.CopyBufferRegion(
                    &self.down.resource,
                    4,
                    &self.packet,
                    0,
                    (cap * ENTRY) as u64,
                );
            }
            self.result.send(q)?;
            // Preserve stock overlap: while the transfer is running, land other kinds of work exactly once.
            meanwhile();
            self.wait(q, final_fence)?;
            let count = std::ptr::read_unaligned(self.down.address as *const u32) as usize;
            if count > warm * (PIECE / 32) {
                return Err(err());
            }
            let overflow = count > cap;
            if overflow {
                let list = self.result.begin()?;
                for p in selected.iter().filter(|p| p.warm) {
                    list.CopyBufferRegion(
                        out,
                        pieces[p.index].3,
                        &sealed,
                        offsets[p.index] as u64,
                        PIECE as u64,
                    );
                }
                self.result.send(q)?;
                self.wait(q, self.cursor)?;
            }
            let transport = began.elapsed();
            let restore = Instant::now();
            if !overflow {
                let payload =
                    std::slice::from_raw_parts((self.down.address + 4) as *const u8, count * ENTRY);
                layout::patch(&mut self.directory, &selected, payload).map_err(|_| err())?;
            }
            for p in &selected {
                let input = (mapped + pieces[p.index].3 as usize) as *mut u8;
                let cache = self.directory.bytes(p.slot);
                if !p.warm || overflow {
                    std::ptr::copy_nonoverlapping(input, cache.as_mut_ptr(), PIECE);
                } else {
                    std::ptr::copy_nonoverlapping(cache.as_ptr(), input, PIECE);
                }
            }
            let eligible = (warm * PIECE) as u64;
            if self.adaptive.observe(count, cap) {
                self.directory.invalidate();
                tracing::debug!(target:"victory_gpu::bounded_readback", changed=count, capacity=cap,
                    "dense readback: using full relay copies until next probe");
            }
            Ok(Some(Stats {
                logical: total,
                raw: total - eligible,
                eligible,
                delta: (4 + cap * ENTRY) as u64,
                fallback: if overflow { eligible } else { 0 },
                changed: count as u64,
                overflow: u64::from(overflow),
                compressed: 1,
                batches: 1,
                cold: ((selected.len() - warm) * PIECE) as u64,
                transport_us: transport.as_micros() as u64,
                restore_us: restore.elapsed().as_micros() as u64,
                ..Default::default()
            }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "uses the physical RTX 5060 without starting the game"]
    fn native_relay_retains_overflow_generation_and_raw_offsets() -> Result<()> {
        use std::sync::Arc;
        // SAFETY: this isolated test owns every native resource, queue and staging byte.
        unsafe {
            let factory: IDXGIFactory4 = CreateDXGIFactory1()?;
            let mut chosen = None;
            for ix in 0.. {
                let Ok(ad) = factory.EnumAdapters1(ix) else {
                    break;
                };
                let desc = ad.GetDesc1()?;
                if String::from_utf16_lossy(&desc.Description)
                    .trim_end_matches('\0')
                    .ends_with("RTX 5060")
                {
                    chosen = Some(ad);
                    break;
                }
            }
            let adapter = chosen.ok_or_else(err)?;
            let mut device = None;
            D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_12_0, &mut device)?;
            let d: ID3D12Device = device.ok_or_else(err)?;
            let q: ID3D12CommandQueue = d.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                Type: D3D12_COMMAND_LIST_TYPE_COPY,
                ..Default::default()
            })?;
            let mut t = Transport::new(&d)?.ok_or_else(err)?;
            const SIZE: usize = 3 * PIECE;
            let gpu = local(&d, SIZE, false)?;
            let upload = Mapped::new(&d, SIZE, D3D12_HEAP_TYPE_UPLOAD)?;
            let overwrite = Mapped::new(&d, SIZE, D3D12_HEAP_TYPE_UPLOAD)?;
            std::ptr::write_bytes(overwrite.address as *mut u8, 0x77, SIZE);
            let put = List::new(&d, D3D12_COMMAND_LIST_TYPE_COPY)?;
            let late = List::new(&d, D3D12_COMMAND_LIST_TYPE_COPY)?;
            let rf: ID3D12Fence = d.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
            let event = Event(CreateEventW(None, false, false, None)?);
            let mut writes = 0u64;
            let mut send = |expected: &[u8]| -> Result<()> {
                std::ptr::copy_nonoverlapping(expected.as_ptr(), upload.address as *mut u8, SIZE);
                put.begin()?
                    .CopyBufferRegion(&gpu, 0, &upload.resource, 0, SIZE as u64);
                put.send(&q)?;
                writes += 1;
                q.Signal(&rf, writes)?;
                rf.SetEventOnCompletion(writes, event.0)?;
                assert_eq!(WaitForSingleObject(event.0, INFINITE), WAIT_OBJECT_0);
                Ok(())
            };
            let s = crate::shadow::Shadow::bounded_test(gpu.clone(), 0x400000, SIZE as u64);
            let other = crate::shadow::Shadow::bounded_test(gpu.clone(), 0x500000, SIZE as u64);
            // Partial raw span first deliberately misaligns the original readback offset.
            let pieces = vec![
                (Arc::clone(&s), 2 * PIECE + 9, 2 * PIECE + 12, 0),
                (Arc::clone(&s), 0, PIECE, 3),
                (Arc::clone(&s), PIECE, 2 * PIECE, (3 + PIECE) as u64),
            ];
            let total = 2 * PIECE + 3;
            let output = Mapped::new(&d, total, D3D12_HEAP_TYPE_CUSTOM)?;
            let mut bytes = vec![0x31u8; SIZE];
            let check = |mapped: usize, expected: &[u8]| {
                let actual = std::slice::from_raw_parts(mapped as *const u8, total);
                assert_eq!(&actual[..3], &expected[2 * PIECE + 9..2 * PIECE + 12]);
                assert_eq!(&actual[3..], &expected[..2 * PIECE]);
            };
            send(&bytes)?;
            let mut calls = 0;
            let cold = t
                .fetch(
                    &q,
                    &pieces,
                    &output.resource,
                    output.address,
                    total as u64,
                    &mut || calls += 1,
                )?
                .unwrap();
            assert_eq!(
                (cold.cold, cold.eligible, cold.overflow),
                (2 * PIECE as u64, 0, 0)
            );
            check(output.address, &bytes);
            bytes[0] = 0x22;
            bytes[2 * PIECE - 1] = 0x88;
            bytes[2 * PIECE + 9] = 0x42;
            send(&bytes)?;
            let sparse = t
                .fetch(
                    &q,
                    &pieces,
                    &output.resource,
                    output.address,
                    total as u64,
                    &mut || calls += 1,
                )?
                .unwrap();
            assert_eq!((sparse.changed, sparse.raw, sparse.overflow), (2, 3, 0));
            check(output.address, &bytes);
            bytes.fill(0x45);
            send(&bytes)?;
            let full = t
                .fetch(
                    &q,
                    &pieces,
                    &output.resource,
                    output.address,
                    total as u64,
                    &mut || {
                        calls += 1;
                        late.begin().unwrap().CopyBufferRegion(
                            &gpu,
                            0,
                            &overwrite.resource,
                            0,
                            SIZE as u64,
                        );
                        late.send(&q).unwrap();
                    },
                )?
                .unwrap();
            assert_eq!(
                (full.changed, full.overflow, full.fallback),
                (4096, 1, 2 * PIECE as u64)
            );
            check(output.address, &bytes);
            // The next generation really did overwrite the title, including its raw tail.
            let next = vec![0x77; SIZE];
            for _ in 0..8 {
                // The host uses the ordinary full relay path for these calls.
                assert!(t.fetch(&q, &pieces, &output.resource, output.address,
                    total as u64, &mut || calls += 1)?.is_none());
            }
            let same = t
                .fetch(
                    &q,
                    &pieces,
                    &output.resource,
                    output.address,
                    total as u64,
                    &mut || calls += 1,
                )?
                .unwrap();
            assert_eq!((same.cold, same.changed), (2 * PIECE as u64, 0));
            check(output.address, &next);
            let quiet = t
                .fetch(
                    &q,
                    &pieces,
                    &output.resource,
                    output.address,
                    total as u64,
                    &mut || calls += 1,
                )?
                .unwrap();
            assert_eq!((quiet.changed, quiet.overflow), (0, 0));
            check(output.address, &next);
            // Reusing numeric offsets on a distinct Shadow must seed a new reference.
            let new_piece = vec![(other, 0, PIECE, 0)];
            let fresh = t
                .fetch(
                    &q,
                    &new_piece,
                    &output.resource,
                    output.address,
                    PIECE as u64,
                    &mut || calls += 1,
                )?
                .unwrap();
            assert_eq!(fresh.cold, PIECE as u64);
            assert_eq!(
                std::slice::from_raw_parts(output.address as *const u8, PIECE),
                &next[..PIECE]
            );
            assert_eq!(calls, 6);
        }
        Ok(())
    }
}

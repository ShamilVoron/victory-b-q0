//! Detile owned BC texture bytes on a separate adapter. A failed or busy
//! producer leaves the caller's destination untouched for the usual CPU path.
use std::sync::Mutex;

use victory_formats::texture::{Dimension, Layout, Swizzle};
use windows::Win32::Foundation::{CloseHandle, E_FAIL, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::{
    Common::DXGI_SAMPLE_DESC, CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1,
};
use windows::Win32::System::Threading::{CreateEventW, ResetEvent, WaitForSingleObject};
use windows::core::{Error, Interface, Result, s};

const LIMIT: usize = 4 << 20;
const AXES: usize = 32 << 10;
const WAIT_MS: u32 = 12;

const GATHER: &str = r#"
#define RS "RootConstants(num32BitConstants=5, b0), SRV(t0), UAV(u0)"
cbuffer Shape : register(b0) { uint width; uint height; uint elemBytes; uint colsAt; uint rowsAt; };
ByteAddressBuffer source : register(t0);
RWByteAddressBuffer linearOut : register(u0);
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (id.x >= width || id.y >= height) return;
    uint offset = source.Load(colsAt + id.x * 4) + source.Load(rowsAt + id.y * 4);
    uint dest = (id.y * width + id.x) * elemBytes;
    if (elemBytes == 8) linearOut.Store2(dest, source.Load2(offset));
    else linearOut.Store4(dest, source.Load4(offset));
}
"#;

struct Plan {
    width: u32,
    height: u32,
    element: u32,
    row_bytes: usize,
    packed: usize,
    // Column deltas then row bases, both nonnegative even in a mip tail.
    axes: Vec<u32>,
}

impl Plan {
    fn new(layout: &Layout, mip: u32, slice: u32, input: usize, out: usize, pitch: usize) -> Option<Self> {
        let d = &layout.desc;
        if d.dimension != Dimension::Tex2d
            || d.block != 4
            || d.samples != 1
            || layout.thick
            || d.swizzle == Swizzle::LINEAR
            || !matches!(d.element_bytes, 8 | 16)
            || input > LIMIT
        {
            return None;
        }
        let m = layout.mips.get(mip as usize)?;
        let (w, h) = (m.width as usize, m.height as usize);
        let row_bytes = w.checked_mul(d.element_bytes as usize)?;
        let packed = row_bytes.checked_mul(h)?;
        if w == 0
            || h == 0
            || w.checked_add(h)? > AXES
            || packed > LIMIT
            || pitch < row_bytes
            || (h - 1).checked_mul(pitch)?.checked_add(row_bytes)? > out
            || layout.bytes_from(mip) > input as u64
        {
            return None;
        }
        let mut axes = Vec::with_capacity(w + h);
        for x in 0..m.width {
            axes.push(u32::try_from(layout.offset(mip, x, 0, slice).ok()?).ok()?);
        }
        let origin = axes[0];
        let minimum = *axes.iter().min()?;
        for col in &mut axes {
            *col -= minimum;
        }
        let max_column = *axes.iter().max()?;
        for y in 0..m.height {
            let at = u32::try_from(layout.offset(mip, 0, y, slice).ok()?).ok()?;
            let row = at.checked_sub(origin - minimum)?;
            if row.checked_add(max_column)?.checked_add(d.element_bytes)? as usize > input {
                return None;
            }
            axes.push(row);
        }
        Some(Self {
            width: m.width,
            height: m.height,
            element: d.element_bytes,
            row_bytes,
            packed,
            axes,
        })
    }
}

enum State {
    New,
    Ready(Box<Worker>),
    Unavailable,
}
static STATE: Mutex<State> = Mutex::new(State::New);

/// The input is a stable snapshot, and the caller holds no remapping guard.
/// True means the secondary actually computed the bytes and they were copied
/// into `out`. Only active BC rows are written, including the clipped last row.
pub(super) fn detile(
    layout: &Layout,
    mip: u32,
    slice: u32,
    tiled: &[u8],
    out: &mut [u8],
    row_pitch: usize,
) -> bool {
    let Ok(mut slot) = STATE.try_lock() else {
        return false;
    };
    if matches!(*slot, State::Unavailable) {
        return false;
    }
    let Some(plan) = Plan::new(layout, mip, slice, tiled.len(), out.len(), row_pitch) else {
        return false;
    };
    if matches!(*slot, State::New) {
        *slot = match Worker::new() {
            Ok(worker) => State::Ready(Box::new(worker)),
            Err(error) => {
                tracing::warn!(%error, "auxiliary texture producer unavailable");
                State::Unavailable
            }
        };
    }
    let State::Ready(worker) = &mut *slot else {
        return false;
    };
    if worker.failed {
        return false;
    }
    match worker.run(&plan, tiled, out, row_pitch) {
        Ok(ready) => ready,
        Err(error) => {
            // A failed queue signal may follow a submitted list. Keep the
            // private resources alive, with no future writes or allocator resets.
            worker.failed = true;
            tracing::warn!(%error, "auxiliary texture producer disabled");
            false
        }
    }
}

struct Worker {
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
    alloc: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
    upload: ID3D12Resource,
    output: ID3D12Resource,
    back: ID3D12Resource,
    fence: ID3D12Fence,
    event: HANDLE,
    value: u64,
    failed: bool,
    first: bool,
}

// SAFETY: the slot mutex protects this private command allocator, event,
// resources and mappings. The fence protects reuse from GPU access.
unsafe impl Send for Worker {}

impl Drop for Worker {
    fn drop(&mut self) {
        // SAFETY: owned event; the process-wide slot lives through all work.
        unsafe {
            let _ = CloseHandle(self.event);
        }
    }
}

fn buffer(
    device: &ID3D12Device,
    heap: D3D12_HEAP_TYPE,
    size: usize,
    state: D3D12_RESOURCE_STATES,
) -> Result<ID3D12Resource> {
    let mut made = None;
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size as u64,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: if heap == D3D12_HEAP_TYPE_DEFAULT {
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS
        } else {
            D3D12_RESOURCE_FLAG_NONE
        },
        ..Default::default()
    };
    // SAFETY: plain creation on the auxiliary device; bounded nonzero size.
    unsafe {
        device.CreateCommittedResource(
            &D3D12_HEAP_PROPERTIES {
                Type: heap,
                CreationNodeMask: 1,
                VisibleNodeMask: 1,
                ..Default::default()
            },
            D3D12_HEAP_FLAG_NONE,
            &desc,
            state,
            None,
            &mut made,
        )?;
    }
    made.ok_or_else(Error::empty)
}

impl Worker {
    fn new() -> Result<Self> {
        let primary = crate::host::host().ok_or_else(|| Error::new(E_FAIL, "primary device unavailable"))?;
        let requested =
            std::env::var("VICTORY_AUX_ADAPTER").unwrap_or_else(|_| "NVIDIA GeForce RTX 3050".into());
        // SAFETY: DXGI enumeration and adapter-local creation. No commands
        // submitted here; the shader bytecode lives through creation.
        unsafe {
            let primary_id = primary.device.GetAdapterLuid();
            let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
            let mut found = None;
            for i in 0.. {
                let Ok(adapter) = factory.EnumAdapters1(i) else {
                    break;
                };
                let desc = adapter.GetDesc1()?;
                let end = desc
                    .Description
                    .iter()
                    .position(|&x| x == 0)
                    .unwrap_or(desc.Description.len());
                let name = String::from_utf16_lossy(&desc.Description[..end]);
                if !name.eq_ignore_ascii_case(requested.trim())
                    || desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0
                {
                    continue;
                }
                if desc.AdapterLuid == primary_id || found.is_some() {
                    return Err(Error::new(E_FAIL, "auxiliary adapter is primary or ambiguous"));
                }
                found = Some(adapter);
            }
            let adapter = found.ok_or_else(|| Error::new(E_FAIL, "named auxiliary adapter not found"))?;
            let mut device: Option<ID3D12Device> = None;
            D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_12_0, &mut device)?;
            let device = device.ok_or_else(Error::empty)?;
            let code = crate::host::compile(GATHER, s!("main"), s!("cs_5_1"))?;
            let root: ID3D12RootSignature = device.CreateRootSignature(0, &code)?;
            let pso = device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                CS: D3D12_SHADER_BYTECODE {
                    pShaderBytecode: code.as_ptr().cast(),
                    BytecodeLength: code.len(),
                },
                ..Default::default()
            })?;
            let queue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                Type: D3D12_COMMAND_LIST_TYPE_COMPUTE,
                ..Default::default()
            })?;
            let alloc: ID3D12CommandAllocator =
                device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COMPUTE)?;
            let list: ID3D12GraphicsCommandList =
                device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_COMPUTE, &alloc, &pso)?;
            list.Close()?;
            let upload = buffer(
                &device,
                D3D12_HEAP_TYPE_UPLOAD,
                LIMIT + 4 * AXES + 4,
                D3D12_RESOURCE_STATE_GENERIC_READ,
            )?;
            let output = buffer(
                &device,
                D3D12_HEAP_TYPE_DEFAULT,
                LIMIT,
                D3D12_RESOURCE_STATE_COMMON,
            )?;
            let back = buffer(
                &device,
                D3D12_HEAP_TYPE_READBACK,
                LIMIT,
                D3D12_RESOURCE_STATE_COPY_DEST,
            )?;
            let fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
            let event = CreateEventW(None, false, false, None)?;
            let id = device.GetAdapterLuid();
            tracing::info!(adapter = %requested, aux_high = id.HighPart, aux_low = id.LowPart,
                primary_high = primary_id.HighPart, primary_low = primary_id.LowPart, "auxiliary BC detile device ready");
            Ok(Self {
                device,
                queue,
                alloc,
                list,
                root,
                pso,
                upload,
                output,
                back,
                fence,
                event,
                value: 0,
                failed: false,
                first: true,
            })
        }
    }

    fn run(&mut self, plan: &Plan, tiled: &[u8], out: &mut [u8], pitch: usize) -> Result<bool> {
        // SAFETY: all offsets were validated by Plan, all mappings use private
        // committed buffers. Retire the last flight before touching any of them.
        unsafe {
            let done = self.fence.GetCompletedValue();
            if done == u64::MAX {
                self.device.GetDeviceRemovedReason()?;
                return Err(Error::new(E_FAIL, "auxiliary fence reported removal"));
            }
            if done < self.value {
                return Ok(false);
            }
            let cols_at = tiled.len().next_multiple_of(4);
            let rows_at = cols_at + plan.width as usize * 4;
            let upload_end = cols_at + plan.axes.len() * 4;
            let empty = D3D12_RANGE { Begin: 0, End: 0 };
            let mut ptr = std::ptr::null_mut();
            self.upload.Map(0, Some(&empty), Some(&mut ptr))?;
            std::ptr::copy_nonoverlapping(tiled.as_ptr(), ptr.cast(), tiled.len());
            std::ptr::copy_nonoverlapping(
                plan.axes.as_ptr().cast::<u8>(),
                ptr.cast::<u8>().add(cols_at),
                plan.axes.len() * 4,
            );
            self.upload.Unmap(
                0,
                Some(&D3D12_RANGE {
                    Begin: 0,
                    End: upload_end,
                }),
            );
            self.alloc.Reset()?;
            self.list.Reset(&self.alloc, &self.pso)?;
            self.list.SetComputeRootSignature(&self.root);
            let constants = [
                plan.width,
                plan.height,
                plan.element,
                cols_at as u32,
                rows_at as u32,
            ];
            self.list
                .SetComputeRoot32BitConstants(0, 5, constants.as_ptr().cast(), 0);
            self.list
                .SetComputeRootShaderResourceView(1, self.upload.GetGPUVirtualAddress());
            self.list
                .SetComputeRootUnorderedAccessView(2, self.output.GetGPUVirtualAddress());
            self.list.ResourceBarrier(&[crate::host::transition(
                &self.output,
                D3D12_RESOURCE_STATE_COMMON,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            )]);
            self.list
                .Dispatch(plan.width.div_ceil(8), plan.height.div_ceil(8), 1);
            self.list.ResourceBarrier(&[crate::host::transition(
                &self.output,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
            )]);
            self.list
                .CopyBufferRegion(&self.back, 0, &self.output, 0, plan.packed as u64);
            self.list.ResourceBarrier(&[crate::host::transition(
                &self.output,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
                D3D12_RESOURCE_STATE_COMMON,
            )]);
            self.list.Close()?;
            let list: ID3D12CommandList = self.list.cast()?;
            ResetEvent(self.event)?;
            self.queue.ExecuteCommandLists(&[Some(list)]);
            self.value += 1;
            self.queue.Signal(&self.fence, self.value)?;
            self.fence.SetEventOnCompletion(self.value, self.event)?;
            match WaitForSingleObject(self.event, WAIT_MS) {
                WAIT_TIMEOUT => return Ok(false),
                WAIT_OBJECT_0 => (),
                _ => return Err(Error::from_thread()),
            }
            let done = self.fence.GetCompletedValue();
            if done == u64::MAX || done < self.value {
                self.device.GetDeviceRemovedReason()?;
                return Ok(false);
            }
            let read = D3D12_RANGE {
                Begin: 0,
                End: plan.packed,
            };
            let mut ptr = std::ptr::null_mut();
            self.back.Map(0, Some(&read), Some(&mut ptr))?;
            let bytes = std::slice::from_raw_parts(ptr.cast::<u8>(), plan.packed);
            for (y, row) in bytes.chunks_exact(plan.row_bytes).enumerate() {
                out[y * pitch..y * pitch + plan.row_bytes].copy_from_slice(row);
            }
            self.back.Unmap(0, Some(&empty));
            if self.first {
                self.first = false;
                tracing::info!(
                    bytes = plan.packed,
                    "first auxiliary detile copied from completed compute dispatch"
                );
            }
            Ok(true)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use victory_formats::texture::Desc;

    #[test]
    #[ignore = "requires two hardware adapters, including VICTORY_AUX_ADAPTER"]
    fn auxiliary_card_detiles_bc_rows_and_preserves_padding() {
        for element_bytes in [8, 16] {
            let layout = Layout::new(&Desc {
                dimension: Dimension::Tex2d,
                width: 767,
                height: 509,
                depth: 1,
                mips: 5,
                element_bytes,
                block: 4,
                samples: 1,
                swizzle: Swizzle::SW_64KB_S,
            })
            .unwrap();
            let tiled: Vec<u8> = (0..layout.size as usize)
                .map(|i| ((i >> 9) ^ (i >> 3) ^ (i * 131)) as u8)
                .collect();
            for (mip, m) in layout.mips.iter().enumerate() {
                let row = m.width as usize * element_bytes as usize;
                let pitch = row.next_multiple_of(256) + 256;
                let bytes = (m.height as usize - 1) * pitch + row;
                let mut expected = vec![0x9d; bytes];
                layout
                    .detile(&tiled, mip as u32, 0, &mut expected, pitch, bytes)
                    .unwrap();
                let mut got = vec![0x9d; bytes];
                let mut completed = false;
                for _ in 0..20 {
                    if detile(&layout, mip as u32, 0, &tiled, &mut got, pitch) {
                        completed = true;
                        break;
                    }
                    assert!(got.iter().all(|&byte| byte == 0x9d));
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                assert!(completed, "auxiliary device produced no result");
                assert_eq!(got, expected);
            }
        }
    }
}

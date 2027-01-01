// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Turns desktop pictures into video colours on the graphics chip's compute queue.
//!
//! A game fills the queue for drawing, and everything else that wants to draw waits in line behind it. The compute
//! queue runs beside it. Only Direct3D 12 can reach that queue, so the textures are shared between the two versions.

use windows::core::{Interface, Result, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, E_FAIL, GENERIC_ALL, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

pub struct Compute {
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    signature: ID3D12RootSignature,
    state: ID3D12PipelineState,
    heap: ID3D12DescriptorHeap,
    fence: ID3D12Fence,
    done: HANDLE,
    count: u64,
    /// The picture last given, so that it is opened only once. Keeping it means that no other one can get its address.
    source: Option<(ID3D11Texture2D, ID3D12Resource)>,
    size: (u32, u32),
    /// Size of a pixel of the result in the picture, and of the picture's own pixels.
    scale: [f32; 4],
    pub realtime: bool,
    /// The result, as the encoder's side knows it.
    target: ID3D11Texture2D,
    _target12: ID3D12Resource,
}

/// A texture that both versions of Direct3D can use.
pub fn shared(dev: &ID3D11Device, w: u32, h: u32, format: DXGI_FORMAT, bind: D3D11_BIND_FLAG) -> Result<ID3D11Texture2D> {
    let d = D3D11_TEXTURE2D_DESC {
        Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: format, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind.0 as u32, MiscFlags: (D3D11_RESOURCE_MISC_SHARED_NTHANDLE.0 | D3D11_RESOURCE_MISC_SHARED.0) as u32, ..Default::default()
    };
    let mut t = None;
    unsafe { dev.CreateTexture2D(&d, None, Some(&mut t))? };
    Ok(t.unwrap())
}

impl Compute {
    /// `from` is the size of the pictures, `w` x `h` that of the result.
    pub fn new(dev: &ID3D11Device, from: (u32, u32), w: u32, h: u32) -> Result<Self> {
        unsafe {
            let adapter = dev.cast::<IDXGIDevice>()?.GetAdapter()?;
            let mut device: Option<ID3D12Device> = None;
            D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_11_0, &mut device)?;
            let device = device.unwrap();
            // The highest priority needs rights that only the system account has.
            let mut made = None;
            for p in [D3D12_COMMAND_QUEUE_PRIORITY_GLOBAL_REALTIME, D3D12_COMMAND_QUEUE_PRIORITY_HIGH] {
                let d = D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_COMPUTE, Priority: p.0, ..Default::default() };
                if let Ok(q) = device.CreateCommandQueue::<ID3D12CommandQueue>(&d) { made = Some((q, p == D3D12_COMMAND_QUEUE_PRIORITY_GLOBAL_REALTIME)); break }
            }
            let (queue, realtime) = made.ok_or(E_FAIL)?;
            let code: &[u8] = if from == (w, h) { include_bytes!(concat!(env!("OUT_DIR"), "/convert.cso")) } else { include_bytes!(concat!(env!("OUT_DIR"), "/shrink.cso")) };
            let signature: ID3D12RootSignature = device.CreateRootSignature(0, code)?;
            let state = device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&signature),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            })?;
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COMPUTE)?;
            let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_COMPUTE, &allocator, &state)?;
            list.Close()?;
            let heap: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, NumDescriptors: 3, Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE, ..Default::default() })?;
            let target = shared(dev, w, h, DXGI_FORMAT_NV12, D3D11_BIND_UNORDERED_ACCESS | D3D11_BIND_RENDER_TARGET)?;
            let target12 = open(&device, &target)?;
            for (i, format) in [(1, DXGI_FORMAT_R8_UNORM), (2, DXGI_FORMAT_R8G8_UNORM)] {
                let d = D3D12_UNORDERED_ACCESS_VIEW_DESC { Format: format, ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D, Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_UAV { MipSlice: 0, PlaneSlice: i as u32 - 1 } } };
                device.CreateUnorderedAccessView(&target12, None, Some(&d), slot(&device, &heap, i));
            }
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
            Ok(Self { queue, allocator, list, signature, state, fence, done: CreateEventW(None, false, false, PCWSTR::null())?, count: 0, source: None, size: (w, h), scale: [from.0 as f32 / w as f32, from.1 as f32 / h as f32, 1.0 / from.0 as f32, 1.0 / from.1 as f32], realtime, target, _target12: target12, heap, device })
        }
    }

    /// `picture` must come from `shared` and be finished. Returns once the result is.
    pub fn convert(&mut self, picture: &ID3D11Texture2D) -> Result<&ID3D11Texture2D> {
        unsafe {
            if self.source.as_ref().is_none_or(|(p, _)| p != picture) {
                let r = open(&self.device, picture)?;
                let d = D3D12_SHADER_RESOURCE_VIEW_DESC { Format: DXGI_FORMAT_B8G8R8A8_UNORM, ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D, Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING, Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() } } };
                self.device.CreateShaderResourceView(&r, Some(&d), slot(&self.device, &self.heap, 0));
                self.source = Some((picture.clone(), r));
            }
            self.allocator.Reset()?;
            self.list.Reset(&self.allocator, &self.state)?;
            self.list.SetDescriptorHeaps(&[Some(self.heap.clone())]);
            self.list.SetComputeRootSignature(&self.signature);
            self.list.SetComputeRootDescriptorTable(0, self.heap.GetGPUDescriptorHandleForHeapStart());
            self.list.SetComputeRoot32BitConstants(1, 4, self.scale.as_ptr().cast(), 0);
            self.list.Dispatch(self.size.0.div_ceil(16), self.size.1.div_ceil(16), 1);
            self.list.Close()?;
            self.queue.ExecuteCommandLists(&[Some(self.list.cast()?)]);
            self.count += 1;
            self.queue.Signal(&self.fence, self.count)?;
            if self.fence.GetCompletedValue() < self.count {
                self.fence.SetEventOnCompletion(self.count, self.done)?;
                if WaitForSingleObject(self.done, 200) != WAIT_OBJECT_0 { return Err(E_FAIL.into()) }
            }
        }
        Ok(&self.target)
    }
}
impl Compute {
    /// The last result.
    pub fn result(&self) -> &ID3D11Texture2D { &self.target }
}
impl Drop for Compute {
    fn drop(&mut self) {
        unsafe { let _ = CloseHandle(self.done); }
    }
}

unsafe fn slot(dev: &ID3D12Device, heap: &ID3D12DescriptorHeap, i: usize) -> D3D12_CPU_DESCRIPTOR_HANDLE {
    D3D12_CPU_DESCRIPTOR_HANDLE { ptr: heap.GetCPUDescriptorHandleForHeapStart().ptr + i * dev.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize }
}
unsafe fn open(dev: &ID3D12Device, t: &ID3D11Texture2D) -> Result<ID3D12Resource> {
    let h = t.cast::<IDXGIResource1>()?.CreateSharedHandle(None, GENERIC_ALL.0, PCWSTR::null())?;
    let mut r = None;
    let ok = dev.OpenSharedHandle(h, &mut r);
    let _ = CloseHandle(h);
    ok?;
    r.ok_or(E_FAIL.into())
}

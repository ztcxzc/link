// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Turns desktop pictures into the encoder's colour format on the graphics chip.

use windows::core::Result;
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;

/// Compiled by build.rs from native/color.hlsl.
macro_rules! shader {
    ($n:literal) => { include_bytes!(concat!(env!("OUT_DIR"), "/", $n, ".cso")) };
}

pub struct Color {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    corner: ID3D11VertexShader,
    /// Shader, target and size of each plane.
    planes: [(ID3D11PixelShader, ID3D11RenderTargetView, D3D11_VIEWPORT); 2],
    target: ID3D11Texture2D,
}

/// A picture in the encoder's format.
pub fn target(device: &ID3D11Device, w: u32, h: u32) -> Result<ID3D11Texture2D> {
    let d = D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_NV12,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
        ..Default::default()
    };
    let mut t = None;
    unsafe { device.CreateTexture2D(&d, None, Some(&mut t))? };
    Ok(t.unwrap())
}

impl Color {
    pub fn new(device: &ID3D11Device, context: &ID3D11DeviceContext, w: u32, h: u32) -> Result<Self> {
        unsafe {
            let target = target(device, w, h)?;
            let plane = |code: &[u8], format, w: u32, h: u32| -> Result<_> {
                let (mut shader, mut view) = (None, None);
                device.CreatePixelShader(code, None, Some(&mut shader))?;
                // The format of the view selects the plane.
                let v = D3D11_RENDER_TARGET_VIEW_DESC { Format: format, ViewDimension: D3D11_RTV_DIMENSION_TEXTURE2D, ..Default::default() };
                device.CreateRenderTargetView(&target, Some(&v), Some(&mut view))?;
                Ok((shader.unwrap(), view.unwrap(), D3D11_VIEWPORT { Width: w as f32, Height: h as f32, MaxDepth: 1.0, ..Default::default() }))
            };
            let planes = [plane(shader!("luma"), DXGI_FORMAT_R8_UNORM, w, h)?, plane(shader!("chroma"), DXGI_FORMAT_R8G8_UNORM, w / 2, h / 2)?];
            let mut corner = None;
            device.CreateVertexShader(shader!("corner"), None, Some(&mut corner))?;
            Ok(Self { device: device.clone(), context: context.clone(), corner: corner.unwrap(), planes, target })
        }
    }

    /// `picture` must have the size given to `new`.
    pub fn convert(&self, picture: &ID3D11Texture2D) -> Result<&ID3D11Texture2D> {
        let c = &self.context;
        unsafe {
            let mut view = None;
            self.device.CreateShaderResourceView(picture, None, Some(&mut view))?;
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.VSSetShader(&self.corner, None);
            c.PSSetShaderResources(0, Some(&[view]));
            for (shader, target, size) in &self.planes {
                c.PSSetShader(shader, None);
                c.RSSetViewports(Some(&[*size]));
                c.OMSetRenderTargets(Some(&[Some(target.clone())]), None);
                c.Draw(3, 0);
            }
            c.OMSetRenderTargets(None, None);
            c.PSSetShaderResources(0, Some(&[None]));
        }
        Ok(&self.target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;

    /// Converts a picture made of 2x2 tiles and returns (Y, U, V) of every tile. Runs without a graphics chip.
    fn convert(tiles: &[[u8; 3]]) -> Vec<(u8, u8, u8)> {
        let (w, h) = (tiles.len() as u32 * 8, 8u32);
        let pixels: Vec<u8> = (0..h).flat_map(|_| (0..w).flat_map(|x| { let [r, g, b] = tiles[x as usize / 8]; [b, g, r, 255] })).collect();
        unsafe {
            let (mut dev, mut ctx) = (None, None);
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_WARP, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx)).unwrap();
            let (dev, ctx) = (dev.unwrap(), ctx.unwrap());
            let d = D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32, ..Default::default() };
            let first = D3D11_SUBRESOURCE_DATA { pSysMem: pixels.as_ptr().cast(), SysMemPitch: w * 4, SysMemSlicePitch: 0 };
            let mut src = None;
            dev.CreateTexture2D(&d, Some(&first), Some(&mut src)).unwrap();
            let c = Color::new(&dev, &ctx, w, h).unwrap();
            let out = c.convert(&src.unwrap()).unwrap();
            let mut d = D3D11_TEXTURE2D_DESC::default();
            out.GetDesc(&mut d);
            (d.Usage, d.BindFlags, d.CPUAccessFlags) = (D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0 as u32);
            let mut copy = None;
            dev.CreateTexture2D(&d, None, Some(&mut copy)).unwrap();
            let copy = copy.unwrap();
            ctx.CopyResource(&copy, out);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut m)).unwrap();
            let p = m.pData as *const u8;
            let at = |row: u32, x: u32| *p.add((row * m.RowPitch + x) as usize);
            (0..tiles.len() as u32).map(|i| (at(4, i * 8 + 4), at(h + 2, i * 8 + 4), at(h + 2, i * 8 + 5))).collect()
        }
    }

    #[test]
    fn greys_stay_grey_and_known_colours_fit_the_standard() {
        let greys: Vec<_> = (0..=255u8).step_by(5).map(|v| [v, v, v]).collect();
        for (t, (y, u, v)) in greys.iter().zip(convert(&greys)) {
            assert_eq!((y, u, v), ((16.0 + 219.0 * t[0] as f32 / 255.0).round() as u8, 128, 128), "grey {}", t[0]);
        }
        // BT.709 values for pure red, green and blue.
        assert_eq!(convert(&[[255, 0, 0], [0, 255, 0], [0, 0, 255]]), [(63, 102, 240), (173, 42, 26), (32, 240, 118)]);
    }
    #[test]
    fn dark_tints_have_no_drift() {
        let mut sum = [0.0f32; 3];
        let tints: Vec<_> = (0..120u8).map(|i| [20 + i % 13, 22 + i % 11, 23 + i % 7]).collect();
        for (t, (y, u, v)) in tints.iter().zip(convert(&tints)) {
            let (l, cb, cr) = ((y as f32 - 16.0) / 219.0, (u as f32 - 128.0) / 224.0, (v as f32 - 128.0) / 224.0);
            let (r, b) = (l + 1.5748 * cr, l + 1.8556 * cb);
            let g = (l - 0.2126 * r - 0.0722 * b) / 0.7152;
            for (s, (x, t)) in sum.iter_mut().zip([r, g, b].iter().zip(t)) { *s += x * 255.0 - *t as f32 }
        }
        for s in sum { assert!((s / 120.0).abs() < 0.25, "{sum:?}") }
    }
}

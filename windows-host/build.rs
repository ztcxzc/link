// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

/// Compiled here, so that the program does not have to load the compiler.
fn shader(entry: &str, model: &str) {
    use windows::core::{PCSTR, s};
    use windows::Win32::Graphics::Direct3D::Fxc::{D3DCompile, D3DCOMPILE_OPTIMIZATION_LEVEL3};
    let source = std::fs::read("native/color.hlsl").unwrap();
    let (e, m) = (std::ffi::CString::new(entry).unwrap(), std::ffi::CString::new(model).unwrap());
    let (mut code, mut errors) = (None, None);
    let r = unsafe { D3DCompile(source.as_ptr().cast(), source.len(), s!("color.hlsl"), None, None, PCSTR(e.as_ptr().cast()), PCSTR(m.as_ptr().cast()), D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &mut code, Some(&mut errors)) };
    let bytes = |b: windows::Win32::Graphics::Direct3D::ID3DBlob| unsafe { std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize()).to_vec() };
    if let Err(x) = r {
        panic!("{entry}: {x} {}", errors.map(|b| String::from_utf8_lossy(&bytes(b)).into_owned()).unwrap_or_default());
    }
    std::fs::write(format!("{}/{entry}.cso", std::env::var("OUT_DIR").unwrap()), bytes(code.unwrap())).unwrap();
}

fn main() {
    shader("corner", "vs_5_0");
    shader("luma", "ps_5_0");
    shader("chroma", "ps_5_0");
    // Loaded when first used: some editions of Windows lack the media parts, and waiting for a tablet needs none of these.
    for dll in ["mfplat", "qwave", "winhttp", "d3d11", "dxgi", "pdh", "dwrite", "dwmapi"] {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{dll}.dll");
    }
    println!("cargo:rustc-link-arg-bins=delayimp.lib");
    println!("cargo:rerun-if-changed=native");
    println!("cargo:rerun-if-changed=res");
    cc::Build::new()
        .cpp(true)
        .std("c++17")
        .static_crt(true)
        .include("third_party/amf")
        .include("third_party/adlx")
        .file("native/amf_shim.cpp")
        .file("native/adlx_shim.cpp")
        .compile("amf_shim");
    winresource::WindowsResource::new()
        .set_icon_with_id("res/app.ico", "1")
        .set_icon_with_id("res/live.ico", "2")
        .set_manifest_file("res/app.manifest")
        .set("ProductName", "LAN Remote")
        .set("FileDescription", "LAN Remote Host")
        .set("LegalCopyright", "")
        .compile()
        .expect("resource compiler");
}

// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Drawing into memory with DirectWrite text. Uses the CPU only, so no graphics driver is loaded.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Gdi::*;

pub type Color = u32;
pub mod col {
    pub const BG: u32 = 0x141617;
    pub const SURFACE: u32 = 0x1B1E20;
    pub const RAISED: u32 = 0x24282B;
    pub const LINE: u32 = 0x30353A;
    pub const TEXT: u32 = 0xE6E8E9;
    pub const MUTED: u32 = 0x9BA3A9;
    pub const OFF: u32 = 0x5F676D;
    pub const ACCENT: u32 = 0x7DB3D9;
    pub const OK: u32 = 0x6FB58A;
    pub const CAUTION: u32 = 0xD9A94E;
    pub const FAULT: u32 = 0xD9675F;
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
pub const fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}
impl Rect {
    pub fn has(&self, p: (f32, f32)) -> bool {
        p.0 >= self.x && p.0 < self.x + self.w && p.1 >= self.y && p.1 < self.y + self.h
    }
    pub fn right(&self) -> f32 { self.x + self.w }
    pub fn bottom(&self) -> f32 { self.y + self.h }
}

/// Size, line height, weight, monospaced.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Style(pub u8, pub u8, pub u16, pub bool);
pub mod st {
    use super::Style;
    pub const PAGE: Style = Style(22, 28, 600, false);
    pub const SECTION: Style = Style(15, 20, 600, false);
    pub const BODY: Style = Style(14, 20, 400, false);
    pub const LONG: Style = Style(14, 22, 400, false);
    pub const MEDIUM: Style = Style(14, 20, 500, false);
    pub const CAPTION: Style = Style(12, 16, 400, false);
    pub const CAPTION_M: Style = Style(12, 16, 500, false);
    pub const READOUT: Style = Style(28, 32, 500, true);
    pub const READOUT_M: Style = Style(18, 24, 500, true);
    pub const MONO: Style = Style(14, 20, 400, true);
    pub const MONO_S: Style = Style(12, 16, 400, true);
    pub const TINY: Style = Style(11, 14, 400, true);
    // Setup and update only.
    pub const STEP: Style = Style(34, 42, 600, false);
    pub const TEXT: Style = Style(17, 26, 400, false);
    pub const ACTION: Style = Style(17, 22, 600, false);
    pub const CHOICE: Style = Style(14, 20, 600, false);
    pub const CODE: Style = Style(96, 104, 500, true);
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Align {
    Left,
    Center,
    Right,
}

pub struct Canvas {
    factory: IDWriteFactory5,
    fonts: IDWriteFontCollection1,
    // Unregistered when the process ends.
    _loader: IDWriteInMemoryFontFileLoader,
    gdi: IDWriteGdiInterop,
    target: IDWriteBitmapRenderTarget,
    params: IDWriteRenderingParams,
    formats: RefCell<HashMap<Style, IDWriteTextFormat>>,
    dots: IDWriteInlineObject,
    bits: *mut u32,
    stride: usize,
    pub size: (i32, i32),
    pub scale: f32,
}

impl Canvas {
    pub fn new(w: i32, h: i32, scale: f32) -> Result<Self> {
        unsafe {
            let factory: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_ISOLATED)?;
            let loader = factory.CreateInMemoryFontFileLoader()?;
            factory.RegisterFontFileLoader(&loader)?;
            let set = factory.CreateFontSetBuilder()?;
            for f in crate::FONTS {
                let file = loader.CreateInMemoryFontFileReference(&factory, f.as_ptr().cast(), f.len() as u32, None)?;
                set.AddFontFile(&file)?;
            }
            let fonts = factory.CreateFontCollectionFromFontSet(&set.CreateFontSet()?)?;
            let gdi = factory.GetGdiInterop()?;
            let params = factory.CreateRenderingParams()?;
            // Grey antialiasing: the window may be shown on a rotated or OLED screen, where colour fringes appear.
            let params: IDWriteRenderingParams = factory.cast::<IDWriteFactory>()?.CreateCustomRenderingParams(params.GetGamma(), params.GetEnhancedContrast(), 0.0, DWRITE_PIXEL_GEOMETRY_FLAT, DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC)?;
            let target = gdi.CreateBitmapRenderTarget(None, w.max(1) as u32, h.max(1) as u32)?;
            let base = factory.CreateTextFormat(w!("Barlow"), &fonts, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, 14.0, w!("en-us"))?;
            let dots = factory.CreateEllipsisTrimmingSign(&base)?;
            let mut c = Self { factory, fonts, _loader: loader, gdi, target, params, formats: RefCell::default(), dots, bits: std::ptr::null_mut(), stride: 0, size: (0, 0), scale };
            c.resize(w, h, scale)?;
            Ok(c)
        }
    }
    pub fn resize(&mut self, w: i32, h: i32, scale: f32) -> Result<()> {
        unsafe {
            let (w, h) = (w.max(1), h.max(1));
            // A fresh target rather than Resize(), which keeps the largest size ever used.
            self.target = self.gdi.CreateBitmapRenderTarget(None, w as u32, h as u32)?;
            self.target.SetPixelsPerDip(scale)?;
            let mut d = DIBSECTION::default();
            let bmp = GetCurrentObject(self.target.GetMemoryDC(), OBJ_BITMAP);
            if GetObjectW(bmp, size_of::<DIBSECTION>() as i32, Some((&mut d as *mut DIBSECTION).cast())) == 0 || d.dsBm.bmBits.is_null() {
                return Err(E_FAIL.into());
            }
            self.bits = d.dsBm.bmBits.cast();
            self.stride = d.dsBm.bmWidthBytes as usize / 4;
            (self.size, self.scale) = ((w, h), scale);
            Ok(())
        }
    }
    pub fn show(&self, dc: HDC) {
        unsafe {
            let _ = GdiFlush();
            let _ = BitBlt(dc, 0, 0, self.size.0, self.size.1, Some(self.target.GetMemoryDC()), 0, 0, SRCCOPY);
        }
    }

    /// The finished picture, for tests.
    #[cfg(test)]
    pub fn pixels(&self) -> Vec<u32> {
        unsafe {
            let _ = GdiFlush();
            (0..self.size.1 as usize).flat_map(|y| std::slice::from_raw_parts(self.bits.add(y * self.stride), self.size.0 as usize)).copied().collect()
        }
    }

    // ---------------------------------------------------------------- shapes

    fn px(&self, v: f32) -> i32 { (v * self.scale).round() as i32 }
    /// Thickness of a hairline in pixels.
    fn hair(&self) -> i32 { (self.scale.round() as i32).max(1) }
    fn row(&mut self, y: i32) -> Option<&mut [u32]> {
        (y >= 0 && y < self.size.1).then(|| unsafe { std::slice::from_raw_parts_mut(self.bits.add(y as usize * self.stride), self.size.0 as usize) })
    }
    fn block(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, c: Color) {
        let (a, b) = (x0.clamp(0, self.size.0) as usize, x1.clamp(0, self.size.0) as usize);
        for y in y0.max(0)..y1.min(self.size.1) {
            if a < b {
                self.row(y).unwrap()[a..b].fill(c);
            }
        }
    }
    fn blend(&mut self, x: i32, y: i32, c: Color, a: f32) {
        if x < 0 || x >= self.size.0 || a <= 0.0 {
            return;
        }
        let Some(r) = self.row(y) else { return };
        let (old, a) = (r[x as usize], (a.min(1.0) * 256.0) as u32);
        let mix = |s: u32| ((((c >> s) & 255) * a + ((old >> s) & 255) * (256 - a)) >> 8) << s;
        r[x as usize] = mix(16) | mix(8) | mix(0);
    }
    pub fn fill(&mut self, r: Rect, c: Color) {
        let (x0, y0, x1, y1) = (self.px(r.x), self.px(r.y), self.px(r.right()), self.px(r.bottom()));
        self.block(x0, y0, x1, y1, c);
    }
    pub fn hline(&mut self, x: f32, y: f32, w: f32, c: Color) {
        let (x0, x1, y, h) = (self.px(x), self.px(x + w), self.px(y), self.hair());
        self.block(x0, y, x1, y + h, c);
    }
    pub fn vline(&mut self, x: f32, y: f32, h: f32, c: Color) {
        let (x, y0, y1, t) = (self.px(x), self.px(y), self.px(y + h), self.hair());
        self.block(x, y0, x + t, y1, c);
    }
    pub fn dashes(&mut self, x: f32, y: f32, w: f32, c: Color) {
        let mut a = x;
        while a < x + w {
            self.hline(a, y, 3.0f32.min(x + w - a), c);
            a += 6.0;
        }
    }
    /// A filled box with a hairline border and corners rounded by 3.
    pub fn panel(&mut self, r: Rect, fill: Color, line: Color) {
        let (x0, y0, x1, y1, t) = (self.px(r.x), self.px(r.y), self.px(r.right()), self.px(r.bottom()), self.hair());
        let rad = 3.0 * self.scale;
        let n = rad.ceil() as i32;
        if x1 - x0 < 2 * n || y1 - y0 < 2 * n {
            return self.block(x0, y0, x1, y1, line);
        }
        self.block(x0 + n, y0, x1 - n, y0 + t, line);
        self.block(x0 + n, y1 - t, x1 - n, y1, line);
        self.block(x0, y0 + n, x0 + t, y1 - n, line);
        self.block(x1 - t, y0 + n, x1, y1 - n, line);
        self.block(x0 + n, y0 + t, x1 - n, y1 - t, fill);
        self.block(x0 + t, y0 + n, x0 + n, y1 - n, fill);
        self.block(x1 - n, y0 + n, x1 - t, y1 - n, fill);
        for j in 0..n {
            for i in 0..n {
                let d = ((rad - i as f32 - 0.5).powi(2) + (rad - j as f32 - 0.5).powi(2)).sqrt();
                let (outer, inner) = ((rad - d + 0.5).clamp(0.0, 1.0), (rad - t as f32 - d + 0.5).clamp(0.0, 1.0));
                for (x, y) in [(x0 + i, y0 + j), (x1 - 1 - i, y0 + j), (x0 + i, y1 - 1 - j), (x1 - 1 - i, y1 - 1 - j)] {
                    self.blend(x, y, line, outer);
                    self.blend(x, y, fill, inner);
                }
            }
        }
    }
    /// Darkens everything drawn so far; used behind dialogs.
    pub fn shade(&mut self, keep: u32) {
        for y in 0..self.size.1 {
            for p in self.row(y).unwrap() {
                *p = ((*p >> 16 & 255) * keep >> 8) << 16 | ((*p >> 8 & 255) * keep >> 8) << 8 | (*p & 255) * keep >> 8;
            }
        }
    }
    pub fn line(&mut self, a: (f32, f32), b: (f32, f32), width: f32, c: Color) {
        let s = self.scale;
        let (ax, ay, bx, by, half) = (a.0 * s, a.1 * s, b.0 * s, b.1 * s, width * s / 2.0);
        let (dx, dy) = (bx - ax, by - ay);
        let len2 = (dx * dx + dy * dy).max(1e-6);
        for y in (ay.min(by) - half - 1.0).floor() as i32..=(ay.max(by) + half + 1.0).ceil() as i32 {
            // Only the part of this row that the line can touch.
            let (lo, hi) = if dy.abs() < 0.01 { (ax.min(bx), ax.max(bx)) } else {
                let at = |yy: f32| ax + ((yy - ay) / dy).clamp(0.0, 1.0) * dx;
                let (p, q) = (at(y as f32 - half - 1.0), at(y as f32 + half + 2.0));
                (p.min(q), p.max(q))
            };
            for x in (lo - half - 2.0).floor() as i32..=(hi + half + 2.0).ceil() as i32 {
                let (px, py) = (x as f32 + 0.5 - ax, y as f32 + 0.5 - ay);
                let t = ((px * dx + py * dy) / len2).clamp(0.0, 1.0);
                let d = ((px - t * dx).powi(2) + (py - t * dy).powi(2)).sqrt();
                self.blend(x, y, c, half - d + 0.5);
            }
        }
    }
    pub fn path(&mut self, p: &[(f32, f32)], width: f32, c: Color) {
        for w in p.windows(2) {
            self.line(w[0], w[1], width, c);
        }
    }

    // ---------------------------------------------------------------- text

    fn layout(&self, s: &str, style: Style, w: f32, h: f32, align: Align, wrap: bool) -> Result<IDWriteTextLayout> {
        unsafe {
            let mut f = self.formats.borrow_mut();
            let f = match f.entry(style) {
                std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::hash_map::Entry::Vacant(e) => {
                    let Style(size, line, weight, mono) = style;
                    let t = self.factory.CreateTextFormat(if mono { w!("IBM Plex Mono") } else { w!("Barlow") }, &self.fonts, DWRITE_FONT_WEIGHT(weight as i32), DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size as f32, w!("en-us"))?;
                    let extra = (line - size) as f32 / 2.0;
                    t.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, line as f32, size as f32 * 0.9 + extra)?;
                    t.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 }, &self.dots)?;
                    e.insert(t)
                }
            };
            let u: Vec<u16> = s.encode_utf16().collect();
            let l = self.factory.CreateTextLayout(&u, &*f, w.max(0.0), h)?;
            l.SetWordWrapping(if wrap { DWRITE_WORD_WRAPPING_WRAP } else { DWRITE_WORD_WRAPPING_NO_WRAP })?;
            l.SetTextAlignment(match align { Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING, Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER, Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING })?;
            Ok(l)
        }
    }
    fn paint(&self, l: &IDWriteTextLayout, x: f32, y: f32, c: Color) {
        let r: IDWriteTextRenderer = Ink { target: self.target.clone(), params: self.params.clone(), color: COLORREF((c & 255) << 16 | c & 0xff00 | c >> 16), scale: self.scale }.into();
        let y = (y * self.scale).round() / self.scale;
        unsafe { let _ = l.Draw(None, &r, x, y); }
    }
    /// One line, cut with an ellipsis where it does not fit.
    pub fn text(&self, s: &str, r: Rect, style: Style, c: Color, align: Align) {
        if s.is_empty() { return }
        if let Ok(l) = self.layout(s, style, r.w, style.1 as f32, align, false) {
            self.paint(&l, r.x, r.y + (r.h - style.1 as f32) / 2.0, c);
        }
    }
    /// Wrapped text. Returns its height.
    pub fn wrapped(&self, s: &str, x: f32, y: f32, w: f32, style: Style, c: Color) -> f32 {
        let Ok(l) = self.layout(s, style, w, 10_000.0, Align::Left, true) else { return 0.0 };
        self.paint(&l, x, y, c);
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe { let _ = l.GetMetrics(&mut m); }
        m.height
    }
    pub fn width(&self, s: &str, style: Style) -> f32 {
        let Ok(l) = self.layout(s, style, 10_000.0, 100.0, Align::Left, false) else { return 0.0 };
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe { let _ = l.GetMetrics(&mut m); }
        m.widthIncludingTrailingWhitespace.ceil()
    }
}

/// Draws the glyphs of a layout. Going through a layout gives other scripts, such as Arabic, their
/// own fonts and joining.
#[implement(IDWriteTextRenderer)]
struct Ink {
    target: IDWriteBitmapRenderTarget,
    params: IDWriteRenderingParams,
    color: COLORREF,
    scale: f32,
}
impl IDWritePixelSnapping_Impl for Ink_Impl {
    fn IsPixelSnappingDisabled(&self, _: *const c_void) -> Result<BOOL> { Ok(false.into()) }
    fn GetCurrentTransform(&self, _: *const c_void, t: *mut DWRITE_MATRIX) -> Result<()> {
        unsafe { *t = DWRITE_MATRIX { m11: 1.0, m22: 1.0, ..Default::default() } };
        Ok(())
    }
    fn GetPixelsPerDip(&self, _: *const c_void) -> Result<f32> { Ok(self.scale) }
}
impl IDWriteTextRenderer_Impl for Ink_Impl {
    fn DrawGlyphRun(&self, _: *const c_void, x: f32, y: f32, mode: DWRITE_MEASURING_MODE, run: *const DWRITE_GLYPH_RUN, _: *const DWRITE_GLYPH_RUN_DESCRIPTION, _: Ref<IUnknown>) -> Result<()> {
        unsafe { self.target.DrawGlyphRun(x, y, mode, run, &self.params, self.color, None) }
    }
    fn DrawUnderline(&self, _: *const c_void, _: f32, _: f32, _: *const DWRITE_UNDERLINE, _: Ref<IUnknown>) -> Result<()> { Ok(()) }
    fn DrawStrikethrough(&self, _: *const c_void, _: f32, _: f32, _: *const DWRITE_STRIKETHROUGH, _: Ref<IUnknown>) -> Result<()> { Ok(()) }
    fn DrawInlineObject(&self, ctx: *const c_void, x: f32, y: f32, o: Ref<IDWriteInlineObject>, side: BOOL, rtl: BOOL, e: Ref<IUnknown>) -> Result<()> {
        // The ellipsis.
        let me: IDWriteTextRenderer = unsafe { self.cast_interface()? };
        unsafe { o.ok()?.Draw(Some(ctx), &me, x, y, side.as_bool(), rtl.as_bool(), e.as_ref()) }
    }
}
trait Again { unsafe fn cast_interface(&self) -> Result<IDWriteTextRenderer>; }
impl Again for Ink_Impl {
    unsafe fn cast_interface(&self) -> Result<IDWriteTextRenderer> { Ok(self.to_interface()) }
}

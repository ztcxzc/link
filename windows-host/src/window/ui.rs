// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Immediate-mode widgets: every frame draws everything, and each control says whether it was used.

use super::canvas::*;

pub struct Popup {
    id: usize,
    at: Rect,
    options: Vec<String>,
    selected: usize,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind { Primary, Plain, Fault }

pub struct Cell<'a>(pub std::borrow::Cow<'a, str>, pub Style, pub Color);
pub fn cell<'a>(t: impl Into<std::borrow::Cow<'a, str>>, s: Style, c: Color) -> Cell<'a> { Cell(t.into(), s, c) }
/// Title, share of the width, alignment.
pub type Column<'a> = (&'a str, f32, Align);

pub struct Ui {
    pub c: Canvas,
    pub mouse: (f32, f32),
    pub down: Option<(f32, f32)>,
    /// Where a finished click began and ended.
    pub click: Option<((f32, f32), (f32, f32))>,
    /// Enter or Space for the focused control.
    pub key: bool,
    pub focus: Option<usize>,
    /// Controls of the last frame; the pointer moving to another one needs a new picture.
    pub hot: Vec<Rect>,
    pub popup: Option<Popup>,
    picked: Option<(usize, usize)>,
    /// Controls outside a dialog do not react while it is open.
    pub blocked: bool,
    count: usize,
    /// Scrolled content outside this part is covered and does not react.
    pub clip: Option<Rect>,
}

impl Ui {
    pub fn new(c: Canvas) -> Self {
        Self { c, mouse: (-1.0, -1.0), down: None, click: None, key: false, focus: None, hot: Vec::new(), popup: None, picked: None, blocked: false, count: 0, clip: None }
    }
    pub fn begin(&mut self) {
        self.hot.clear();
        self.count = 0;
        self.blocked = false;
    }
    /// Draws an open list last, on top of everything. Returns true if another frame is needed.
    pub fn end(&mut self) -> bool {
        let mut again = false;
        if let Some(p) = self.popup.take() {
            let h = p.options.len() as f32 * 28.0 + 8.0;
            let bottom = self.c.size.1 as f32 / self.c.scale;
            let y = if p.at.bottom() + h + 4.0 > bottom { p.at.y - h - 4.0 } else { p.at.bottom() + 4.0 };
            let r = rect(p.at.x, y, p.at.w, h);
            self.c.panel(r, col::RAISED, col::LINE);
            let mut keep = true;
            for (i, o) in p.options.iter().enumerate() {
                let row = rect(r.x + 1.0, r.y + 4.0 + i as f32 * 28.0, r.w - 2.0, 28.0);
                self.hot.push(row);
                if row.has(self.mouse) { self.c.fill(row, col::LINE) }
                self.c.text(o, rect(row.x + 8.0, row.y, row.w - 16.0, row.h), st::MONO_S, if i == p.selected { col::ACCENT } else { col::TEXT }, Align::Left);
                if self.click.is_some_and(|(_, b)| row.has(b)) {
                    self.picked = Some((p.id, i));
                    keep = false;
                }
            }
            if self.click.is_some_and(|(_, b)| !r.has(b)) { keep = false }
            if keep { self.popup = Some(p) } else { again = true }
        }
        self.click = None;
        self.key = false;
        if self.focus.is_some_and(|f| f >= self.count) { self.focus = None }
        again
    }
    pub fn tab(&mut self, back: bool) {
        let n = self.count.max(1);
        self.focus = Some(match self.focus { None if back => n - 1, None => 0, Some(f) => (f + if back { n - 1 } else { 1 }) % n });
    }

    /// Registers a control. Returns (used, pointer over it, held down).
    pub fn control(&mut self, r: Rect) -> (bool, bool, bool) {
        if self.blocked { return (false, false, false) }
        let id = self.count;
        self.count += 1;
        self.hot.push(r);
        let focused = self.focus == Some(id);
        if focused {
            self.c.panel(rect(r.x - 3.0, r.y - 3.0, r.w + 6.0, r.h + 6.0), col::BG, col::ACCENT);
        }
        if self.popup.is_some() { return (false, false, false) }
        let seen = |p: (f32, f32)| r.has(p) && self.clip.is_none_or(|c| c.has(p));
        let used = self.click.is_some_and(|(a, b)| seen(a) && seen(b)) || (focused && self.key);
        let over = seen(self.mouse);
        (used, over, over && self.down.is_some_and(seen))
    }

    pub fn text(&mut self, x: f32, y: f32, s: Style, c: Color, t: &str) -> f32 {
        let w = self.c.width(t, s);
        self.c.text(t, rect(x, y, w + 2.0, s.1 as f32), s, c, Align::Left);
        x + w
    }
    pub fn right(&mut self, x: f32, y: f32, s: Style, c: Color, t: &str) -> f32 {
        let w = self.c.width(t, s);
        self.c.text(t, rect(x - w - 2.0, y, w + 2.0, s.1 as f32), s, c, Align::Right);
        x - w
    }
    pub fn dot(&mut self, x: f32, y: f32, c: Color) { self.c.fill(rect(x, y, 8.0, 8.0), c) }

    pub fn button_width(&mut self, t: &str) -> f32 { self.c.width(t, st::MEDIUM) + 34.0 }
    pub fn button(&mut self, r: Rect, t: &str, kind: Kind) -> bool { self.button_if(r, t, kind, true) }
    pub fn button_if(&mut self, r: Rect, t: &str, kind: Kind, on: bool) -> bool {
        let (used, over, held) = if on { self.control(r) } else { (false, false, false) };
        let (fill, line, ink) = match kind {
            _ if !on => (col::RAISED, col::LINE, col::OFF),
            Kind::Primary => (if held { 0x5F92B8 } else if over { 0x8FC0E2 } else { col::ACCENT }, col::ACCENT, col::BG),
            Kind::Fault => (if held { 0x3A2523 } else if over { col::RAISED } else { col::BG }, col::FAULT, col::FAULT),
            Kind::Plain => (if held { col::LINE } else if over { col::RAISED } else { col::BG }, col::LINE, col::TEXT),
        };
        self.c.panel(r, fill, line);
        let s = match r.h { ..24.0 => st::CAPTION_M, ..36.0 => st::MEDIUM, ..44.0 => st::CHOICE, _ => st::ACTION };
        self.c.text(t, rect(r.x + 4.0, r.y, r.w - 8.0, r.h), s, ink, Align::Center);
        used
    }
    /// A button whose right edge is at `x`. Returns (used, its left edge).
    pub fn button_right(&mut self, x: f32, y: f32, t: &str, kind: Kind, on: bool) -> (bool, f32) {
        let w = self.button_width(t);
        (self.button_if(rect(x - w, y, w, 30.0), t, kind, on), x - w - 8.0)
    }
    /// A row of choices, each as wide as its text. Returns the one chosen now.
    pub fn choice(&mut self, mut x: f32, y: f32, options: &[&str], selected: Option<usize>, off: &dyn Fn(usize) -> bool) -> Option<usize> {
        let mut r = None;
        for (i, o) in options.iter().enumerate() {
            let w = self.c.width(o, st::MONO_S) + 34.0;
            let b = rect(x, y, w, 26.0);
            let on = selected == Some(i);
            let (used, over, _) = if off(i) { (false, false, false) } else { self.control(b) };
            self.c.panel(b, if on || over { col::RAISED } else { col::BG }, if on { col::ACCENT } else { col::LINE });
            self.c.text(o, b, st::MONO_S, if off(i) { col::OFF } else if on { col::ACCENT } else { col::MUTED }, Align::Center);
            if used { r = Some(i) }
            x += w + 8.0;
        }
        r
    }
    /// Joined choices with hairlines between them.
    pub fn segments(&mut self, right: f32, y: f32, options: &[&str], selected: usize) -> (Option<usize>, f32) {
        let ws: Vec<f32> = options.iter().map(|o| self.c.width(o, st::MONO_S) + 18.0).collect();
        let total: f32 = ws.iter().sum();
        let mut x = right - total;
        let mut r = None;
        self.c.panel(rect(x, y, total, 26.0), col::BG, col::LINE);
        for (i, o) in options.iter().enumerate() {
            let b = rect(x, y, ws[i], 26.0);
            let (used, over, _) = self.control(b);
            if i == selected || over { self.c.panel(b, col::RAISED, col::LINE) }
            self.c.text(o, b, st::MONO_S, if i == selected { col::ACCENT } else { col::MUTED }, Align::Center);
            if used { r = Some(i) }
            x += ws[i];
        }
        (r, right - total - 16.0)
    }
    pub fn toggle(&mut self, x: f32, y: f32, on: bool) -> bool {
        let r = rect(x, y, 40.0, 20.0);
        let (used, over, _) = self.control(r);
        self.c.panel(r, if on { col::ACCENT } else if over { col::RAISED } else { col::SURFACE }, if on { col::ACCENT } else { col::LINE });
        self.c.fill(rect(if on { x + 24.0 } else { x + 4.0 }, y + 4.0, 12.0, 12.0), if on { col::BG } else { col::MUTED });
        used
    }
    pub fn select(&mut self, r: Rect, options: &[String], selected: usize) -> Option<usize> {
        let id = self.count;
        let (used, over, _) = self.control(r);
        self.c.panel(r, if over { col::RAISED } else { col::BG }, col::LINE);
        let t = options.get(selected).cloned().unwrap_or_default();
        self.c.text(&t, rect(r.x + 9.0, r.y, r.w - 34.0, r.h), st::MONO_S, col::TEXT, Align::Left);
        let (x, y) = (r.right() - 17.0, r.y + r.h / 2.0);
        self.c.path(&[(x - 4.0, y - 2.0), (x, y + 2.0), (x + 4.0, y - 2.0)], 1.5, col::MUTED);
        if used { self.popup = Some(Popup { id, at: r, options: options.to_vec(), selected }) }
        self.picked.take_if(|p| p.0 == id).map(|p| p.1)
    }
    /// 0 to 1. Returns the new position while it is being dragged.
    pub fn slider(&mut self, r: Rect, v: f32) -> Option<f32> {
        let grab = rect(r.x - 8.0, r.y, r.w + 16.0, r.h);
        self.control(grab);
        let y = r.y + r.h / 2.0;
        let at = |p: (f32, f32)| ((p.0 - r.x) / r.w).clamp(0.0, 1.0);
        let new = if self.blocked || self.popup.is_some() { None } else {
            self.down.filter(|d| grab.has(*d)).map(|_| at(self.mouse)).or(self.click.filter(|(a, _)| grab.has(*a)).map(|(_, b)| at(b)))
        };
        let x = r.x + r.w * new.unwrap_or(v);
        self.c.panel(rect(r.x, y - 2.0, r.w, 4.0), col::RAISED, col::LINE);
        self.c.fill(rect(r.x, y - 1.0, x - r.x, 2.0), col::ACCENT);
        self.c.line((x, y), (x, y), 14.0, col::ACCENT);
        new
    }

    /// A bordered table. Returns the row that was clicked, if `pick`, and the y below it.
    #[allow(clippy::too_many_arguments)]
    pub fn table(&mut self, x: f32, y: f32, w: f32, cols: &[Column], head: f32, row: f32, rows: &[Vec<Cell>], selected: Option<usize>, pick: bool) -> (Option<usize>, f32) {
        let head = if cols.iter().all(|c| c.0.is_empty()) { 0.0 } else { head };
        let h = head + row * rows.len() as f32;
        self.c.panel(rect(x, y, w, h.max(row)), col::SURFACE, col::LINE);
        let mut picked = None;
        let put = |ui: &mut Ui, y: f32, h: f32, i: usize, c: &Cell| {
            let from: f32 = cols[..i].iter().map(|c| c.1).sum();
            ui.c.text(&c.0, rect(x + 16.0 + from * (w - 32.0), y, cols[i].1 * (w - 32.0) - if cols[i].2 == Align::Left { 12.0 } else { 0.0 }, h), c.1, c.2, cols[i].2);
        };
        if head > 0.0 {
            for (i, c) in cols.iter().enumerate() { put(self, y, head, i, &cell(c.0, st::CAPTION_M, col::MUTED)) }
        }
        for (n, r) in rows.iter().enumerate() {
            let ry = y + head + n as f32 * row;
            let area = rect(x + 1.0, ry + 1.0, w - 2.0, row - 1.0);
            let over = if pick { let (used, over, _) = self.control(area); if used { picked = Some(n) } over } else { false };
            if selected == Some(n) || over { self.c.fill(area, col::RAISED) }
            if n > 0 || head > 0.0 { self.c.hline(x + 1.0, ry, w - 2.0, col::LINE) }
            for (i, c) in r.iter().enumerate() { put(self, ry, row, i, c) }
        }
        (picked, y + h.max(row))
    }
    /// Name and value pairs.
    pub fn facts(&mut self, x: f32, y: f32, w: f32, rows: &[(&str, Cell)]) -> f32 {
        self.c.panel(rect(x, y, w, rows.len() as f32 * 37.0), col::SURFACE, col::LINE);
        for (i, (n, v)) in rows.iter().enumerate() {
            let ry = y + i as f32 * 37.0;
            if i > 0 { self.c.hline(x + 1.0, ry, w - 2.0, col::LINE) }
            let left = self.c.width(n, st::CAPTION) + 24.0;
            self.c.text(n, rect(x + 16.0, ry, left, 37.0), st::CAPTION, col::MUTED, Align::Left);
            self.c.text(&v.0, rect(x + 16.0 + left, ry, w - 32.0 - left, 37.0), v.1, v.2, Align::Right);
        }
        y + rows.len() as f32 * 37.0
    }

    /// Lines over a hairline grid. `x` of each point runs from 0 to 1.
    #[allow(clippy::too_many_arguments)]
    pub fn chart(&mut self, r: Rect, frame: bool, left: f32, lines: &[(Color, Vec<(f32, f32)>)], grid: &[(f32, String)], target: Option<f32>, times: &[(f32, String)], verticals: bool) -> Rect {
        if frame { self.c.panel(r, col::SURFACE, col::LINE) }
        let foot = if times.is_empty() { 10.0 } else { 28.0 };
        let p = rect(r.x + left, r.y + 14.0, r.w - left - if frame { 24.0 } else { 0.0 }, r.h - 14.0 - foot);
        let top = grid.iter().map(|g| g.0).fold(0.001, f32::max);
        let y = |v: f32| p.bottom() - (v / top).clamp(0.0, 1.0) * p.h;
        for (v, label) in grid {
            self.c.hline(p.x, y(*v), p.w, col::LINE);
            self.c.text(label, rect(r.x, y(*v) - 8.0, left - 8.0, 16.0), st::TINY, col::MUTED, Align::Right);
        }
        for (i, (at, label)) in times.iter().enumerate() {
            let x = p.x + at * p.w;
            if verticals { self.c.vline(x, p.y, p.h, col::LINE) }
            let (w, a) = (80.0, if i == 0 { Align::Left } else if i + 1 == times.len() { Align::Right } else { Align::Center });
            let tx = match a { Align::Left => x, Align::Right => x - w, Align::Center => x - w / 2.0 };
            self.c.text(label, rect(tx, p.bottom() + 6.0, w, 16.0), st::TINY, col::MUTED, a);
        }
        if let Some(t) = target { self.c.dashes(p.x, y(t), p.w, col::MUTED) }
        for (c, pts) in lines {
            // One point per pixel at most; between them the highest value counts.
            let n = (p.w * self.c.scale / 1.5) as usize;
            let mut out: Vec<(f32, f32)> = Vec::with_capacity(pts.len().min(n));
            let step = pts.len().div_ceil(n.max(1)).max(1);
            for g in pts.chunks(step) {
                out.push((p.x + g[0].0.clamp(0.0, 1.0) * p.w, y(g.iter().map(|q| q.1).fold(0.0, f32::max))));
            }
            // Nothing was measured between sessions; no line pretends otherwise.
            for part in out.chunk_by(|a, b| b.0 - a.0 < p.w * 0.05) {
                self.c.path(part, 1.5, *c);
            }
        }
        p
    }
}

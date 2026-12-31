// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Settings, Open source licenses: this program's license, and the work of others in it with theirs.

use super::canvas::*;
use super::pages::App;
use super::ui::{cell, Kind, Ui};
use crate::view::Page;

/// Written by tools/third-party.py, which also explains the form.
pub static TEXT: &str = include_str!("../../res/licenses.txt");
const RULE: &str = "====================================================================================================";
const LINE: f32 = 16.0;

pub struct License { pub name: &'static str, pub license: &'static str, pub by: &'static str, pub source: &'static str, pub text: &'static str }

pub fn all() -> Vec<License> {
    let mut parts = TEXT.split(RULE).skip(1);
    let mut v = Vec::new();
    while let (Some(head), Some(text)) = (parts.next(), parts.next()) {
        let mut l = head.trim().lines();
        let name = l.next().unwrap_or_default();
        let mut value = |k: &str| l.next().and_then(|x| x.strip_prefix(k)).unwrap_or_default();
        v.push(License { name, license: value("License: "), by: value("By: "), source: value("Source: "), text: text.trim_matches(['\r', '\n']) });
    }
    v
}

/// What the page remembers: the list, and the lines of the open text for a width in characters.
#[derive(Default)]
pub struct Shown { list: Vec<License>, open: Option<usize>, lines: Vec<String>, width: usize }

/// Breaks lines that are too long, at spaces where there are any.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    for l in text.lines() {
        let mut l = l.trim_end();
        while let Some((end, _)) = l.char_indices().nth(width) {
            let cut = l[..end].rfind(' ').filter(|c| !l[..*c].trim().is_empty()).unwrap_or(end);
            out.push(l[..cut].into());
            l = l[cut..].trim_start();
        }
        out.push(l.into());
    }
    out
}

impl App {
    pub(super) fn licenses(&mut self, ui: &mut Ui, a: Rect) -> f32 {
        let (x, w, y) = (a.x + 24.0, (a.w - 49.0).min(848.0), a.y + 24.0);
        // Only what can be seen is drawn; the texts are long.
        let seen = |y: f32, h: f32, c: &Canvas| y + h > 0.0 && y < c.size.1 as f32 / c.scale;
        if self.license.list.is_empty() { self.license.list = all() }
        if let Some(i) = self.license.open {
            let (l, wide) = (&self.license.list[i], ((w - 32.0) / ui.c.width("0", st::MONO_S).max(1.0)) as usize);
            if self.license.width != wide { (self.license.lines, self.license.width) = (wrap(l.text, wide.max(20)), wide) }
            ui.facts(x, y, w, &[("License", cell(l.license, st::BODY, col::TEXT)), ("By", cell(l.by, st::BODY, col::TEXT)), ("Source", cell(l.source, st::MONO_S, col::TEXT))]);
            let p = y + 3.0 * 37.0 + 25.0;
            let h = self.license.lines.len() as f32 * LINE + 32.0;
            for (n, t) in self.license.lines.iter().enumerate() {
                let ly = p + n as f32 * LINE;
                if seen(ly, LINE, &ui.c) { ui.c.text(t, rect(x, ly, w, LINE), st::MONO_S, col::TEXT, Align::Left) }
            }
            return p + h;
        }
        let end = y + ui.c.wrapped("LAN Remote is free software: you may use, change and pass it on under the GNU General Public License, version 3. It contains the work of others, each under its own license. Choose an entry to read it.", x, y, w, st::LONG, col::MUTED) + 20.0;
        let mut chosen = None;
        for (i, l) in self.license.list.iter().enumerate() {
            let r = rect(x, end + i as f32 * 37.0, w, 37.0);
            let (used, over, _) = ui.control(r);
            if used { chosen = Some(i) }
            if !seen(r.y, r.h, &ui.c) { continue }
            if over { ui.c.fill(r, col::RAISED) }
            ui.c.hline(r.x, r.bottom() - 1.0, r.w, col::LINE);
            let half = w / 2.0 - 24.0;
            ui.c.text(l.name, rect(x + 16.0, r.y, half, r.h - 1.0), st::MEDIUM, col::TEXT, Align::Left);
            ui.c.text(l.license, rect(x + w / 2.0, r.y, half, r.h - 1.0), st::MONO_S, col::MUTED, Align::Right);
        }
        if chosen.is_some() { self.open_license(chosen) }
        end + self.license.list.len() as f32 * 37.0 + 24.0
    }
    pub(super) fn open_license(&mut self, i: Option<usize>) {
        (self.license.open, self.license.width) = (i, 0);
        self.to_top();
    }
    pub(super) fn licenses_title(&self) -> &'static str { self.license.open.map_or("Open source licenses", |i| self.license.list[i].name) }
    pub(super) fn licenses_head(&mut self, ui: &mut Ui, r: Rect) {
        ui.text(r.x + 24.0, r.y + 16.0, st::PAGE, col::TEXT, self.licenses_title());
        if ui.button_right(r.right() - 25.0, r.y + 15.0, "Back", Kind::Plain, true).0 { if self.license.open.is_some() { self.open_license(None) } else { self.go(Page::Settings) } }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_license_is_there_with_its_text() {
        let v = all();
        assert!(v.len() > 60, "{}", v.len());
        for l in &v { assert!(!l.name.is_empty() && !l.license.is_empty() && !l.by.is_empty() && l.source.starts_with("https://") && l.text.len() > 80, "{}", l.name) }
        let has = |name: &str, text: &str| assert!(v.iter().any(|l| l.name.starts_with(name) && l.text.contains(text)), "{name}");
        assert_eq!((v[0].name, v[0].license), ("LAN Remote", "GPL-3.0-only"));
        // The complete license, word for word.
        assert!(v[0].text.replace('\r', "").contains(include_str!("../../../LICENSE").replace('\r', "").trim_matches('\n')));
        has("AMD AMF", "Notice Regarding Standards");
        has("AMD ADLX", "Permission is hereby granted");
        has("Barlow", "SIL OPEN FONT LICENSE");
        has("IBM Plex Mono", "Reserved Font Name");
        has("ring", "the fiat-crypto authors");
        has("Rust standard library", "UNICODE LICENSE V3");
        has("Apache License 2.0", "END OF TERMS AND CONDITIONS");
    }
    #[test]
    fn long_lines_break_and_lose_nothing() {
        assert_eq!(wrap("one two three\n\n  four", 8), ["one two", "three", "", "  four"]);
        assert_eq!(wrap("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        let letters = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
        assert_eq!(letters(&wrap(TEXT, 60).concat()), letters(TEXT));
    }
}

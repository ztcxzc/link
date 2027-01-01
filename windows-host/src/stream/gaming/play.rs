// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! The loop that streams a game.
//!
//! Each new picture gets its colours as soon as Windows has it, while the previous one may still wait for its turn;
//! when the turn comes, the newest finished one is encoded, and older ones are forgotten. Sending and repeating
//! happen elsewhere, see `sender`, and so does input, see `stream::input`.

use super::compute::Compute;
use super::encoder::{Base, Encoder};
use super::flow::Flow;
use super::sender::{self, Post, Tally};
use super::{formats, notice};
use crate::ipc::{FromWorker, ToWorker};
use crate::stream::capture::{Capture, Next};
use crate::stream::input::Ear;
use crate::stream::pace::Pace;
use crate::stream::{clock_us, follow, qpc_us, tell, Meter, Session, EVERYWHERE};
use lanremote_proto::control::{spread, ClientStats, EndReason, GamingWishes, HostTiming, Stream};
use lanremote_proto::datagram::Sealer;
use lanremote_proto::fast::{Feedback, Kept, Want};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};

type End = (EndReason, String);

/// A picture that stopped moving is sent this many times more, so that it gets sharp.
const REFINE: u32 = 6;
/// Without a word from the tablet for this long, only a few pictures are sent to find out whether it is back.
const UNHEARD_US: u32 = 200_000;

enum Done { Over, Again, End(End) }

/// What has happened since the last report.
#[derive(Default)]
struct Record { pictures: u32, skipped: u32, bridges: u32, starts: u32, capture: Vec<u32>, colour: Vec<u32>, encode: Vec<u32>, interval: Vec<u32>, since: Option<Instant> }

/// Settings for which everything has to be opened anew.
fn shape(w: &GamingWishes) -> (Option<lanremote_proto::control::Codec>, u16, u16, u8, u8) { (w.codec, w.max_width, w.max_height, w.fps, w.preset) }

impl Session {
    /// Streams until the game is over; then `None`. Everything else ends the session.
    pub(in crate::stream) fn play(&mut self) -> Option<End> {
        let mut name = self.game.now()?;
        tell(&self.out, FromWorker::Playing(Some(name.clone().unwrap_or_default())));
        self.link.gaming.store(true, Relaxed);
        let end = loop {
            match self.play_once(&mut name) {
                Done::Over => break None,
                Done::Again => {}
                Done::End(e) => break Some(e),
            }
        };
        self.link.gaming.store(false, Relaxed);
        *self.link.ear.lock().unwrap() = None;
        tell(&self.out, FromWorker::Playing(None));
        end
    }

    fn play_once(&mut self, name: &mut Option<String>) -> Done {
        let Some(wishes) = self.game.wishes.clone() else { return Done::Over };
        follow();
        let mut cap = match Capture::open(&self.display, wishes.max_width as u32, wishes.max_height as u32) {
            Ok(c) => c,
            Err(_) => {
                // The desktop is switching. The everyday stream knows what to do if that lasts.
                std::thread::sleep(Duration::from_millis(100));
                return match self.commands.try_recv() {
                    Ok(ToWorker::Stop) => Done::End((EndReason::ByHost, String::new())),
                    Ok(ToWorker::Close) | Err(TryRecvError::Disconnected) => Done::End((EndReason::HostClosing, String::new())),
                    Ok(ToWorker::Change(n)) => { self.settings = n; Done::Over }
                    Ok(ToWorker::Display(d)) => { self.display = d; Done::Over }
                    Ok(ToWorker::Gaming(w)) => { self.game.set(w); Done::Over }
                    Ok(ToWorker::Decoders(d)) => { self.decoders = d; Done::Over }
                    _ => Done::Over,
                };
            }
        };
        let ((w, h), (source, rotated)) = (cap.out_size, cap.source());
        let mut flow = Flow::new(wishes.max_bitrate_mbps, wishes.adaptive);
        let mut opened = None;
        for c in formats(&wishes, self.found.on(&cap.device), (w, h), wishes.fps as u32) {
            if self.game.failed.contains(&c) { continue }
            match Encoder::open(&cap.device, c, w, h, wishes.fps as u32, flow.bps(), wishes.preset) {
                Ok(e) => { opened = Some(e); break }
                Err(e) => { self.game.failed.push(c); notice(&self.out, format!("Gaming Mode cannot use {}: {e}", super::encoder::name(c))) }
            }
        }
        let Some(mut enc) = opened else {
            self.game.hopeless = true;
            notice(&self.out, "Gaming Mode is not possible on this PC, so games are streamed like everything else".into());
            return Done::Over;
        };
        let mut compute = if rotated { None } else { Compute::new(&cap.device, source, w, h).map_err(|e| notice(&self.out, format!("Colours on the drawing queue: {}", e.message()))).ok() };
        self.link.set_rect(&cap.rect);
        let r = cap.rect;
        let stream = Stream { codec: enc.codec(), width: w as u16, height: h as u16, screen_width: (r.right - r.left) as u16, screen_height: (r.bottom - r.top) as u16, fps: wishes.fps, attention: EVERYWHERE.load(Relaxed), gaming: true };

        let (post, posts) = channel::<Post>();
        let (give, spare) = channel::<Vec<u8>>();
        let (say, heard) = channel::<Feedback>();
        let tally = Mutex::new(Tally::default());
        *self.link.ear.lock().unwrap() = Some(Ear { feedback: say, repeat: post.clone() });
        tell(&self.out, FromWorker::Changed(stream, enc.name()));
        // It counts the datagrams of the whole session, so the sender gets this very one and gives it back.
        let (video, mut sealer) = (self.video.clone(), std::mem::replace(&mut self.sealer, Sealer::new(&[0; 16])));
        let done = std::thread::scope(|s| {
            let (t, video, sealer) = (&tally, &video, &mut sealer);
            s.spawn(move || {
                unsafe { let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST); }
                sender::run(posts, give, video, sealer, t)
            });
            let done = self.play_loop(&wishes, name, &mut cap, &mut enc, &mut compute, &mut flow, &post, &spare, &heard, t);
            // The sender ends when nobody can post any more.
            *self.link.ear.lock().unwrap() = None;
            drop(post);
            done
        });
        self.sealer = sealer;
        done
    }

    #[allow(clippy::too_many_arguments)]
    fn play_loop(&mut self, wishes: &GamingWishes, name: &mut Option<String>, cap: &mut Capture, enc: &mut Encoder, compute: &mut Option<Compute>, flow: &mut Flow, post: &Sender<Post>, spare: &Receiver<Vec<u8>>, heard: &Receiver<Feedback>, tally: &Mutex<Tally>) -> Done {
        let (began, mut kept, mut want, mut pace) = (Instant::now(), Kept::default(), Want::Fresh, Pace::new(wishes.fps));
        let (mut ready, mut have, mut refine, mut moved) = (None::<(u32, u16)>, false, 0u32, clock_us());
        let (mut due, mut last, mut greeted, mut shape_id) = (clock_us(), None::<u32>, false, self.link.shape.load(Relaxed));
        let (mut meter, mut record) = (Meter::new(), Record { since: Some(began), ..Default::default() });
        // Until when a new start is on its way, and asking for another one changes nothing.
        let (mut coming, mut silent, mut good) = (None::<Instant>, false, 0);
        loop {
            loop {
                match self.commands.try_recv() {
                    Ok(ToWorker::Gaming(n)) => {
                        let same = shape(&n) == shape(wishes);
                        flow.limit(n.max_bitrate_mbps, n.adaptive);
                        enc.set_bitrate(flow.bps());
                        self.game.set(n);
                        if self.game.now().is_none() { return Done::Over }
                        if !same { return Done::Again }
                    }
                    // For the everyday stream, when it goes on.
                    Ok(ToWorker::Change(n)) => self.settings = n,
                    Ok(ToWorker::Decoders(d)) => self.decoders = d,
                    Ok(ToWorker::Display(d)) => if d != self.display { self.display = d; return Done::Again },
                    Ok(ToWorker::Keyframe | ToWorker::Resend { .. } | ToWorker::Stats(_)) => {}
                    Ok(ToWorker::Stop) => return Done::End((EndReason::ByHost, String::new())),
                    Ok(ToWorker::Close) | Err(TryRecvError::Disconnected) => return Done::End((EndReason::HostClosing, String::new())),
                    Err(TryRecvError::Empty) => break,
                }
            }
            match self.game.now() {
                None => return Done::Over,
                Some(n) => if n != *name { *name = n; tell(&self.out, FromWorker::Playing(Some(name.clone().unwrap_or_default()))) },
            }
            let ms = began.elapsed().as_millis() as u64 + 1;
            let mut changed = false;
            while let Ok(f) = heard.try_recv() {
                greeted = true;
                if f.want != Want::Fresh { kept.confirm(f.good); good = f.good }
                want = if f.want != Want::Nothing && coming.is_some_and(|t| Instant::now() < t) { Want::Nothing } else { f.want };
                changed |= flow.hear(&f, ms);
                pace.client(&ClientStats { refresh_us: f.refresh_us, period_us: f.period_us, lead_us: f.lead_us, ..Default::default() });
            }
            let now = clock_us();
            let unheard = now.wrapping_sub(self.link.heard_us.load(Relaxed)) as i32 > UNHEARD_US as i32;
            if unheard && last.is_some() { flow.silence(ms); changed = true }
            if changed { enc.set_bitrate(flow.bps()); }
            let quiet = self.link.silent.load(Relaxed);
            if quiet != silent { silent = quiet; tell(&self.out, FromWorker::Silent(silent)); if !silent { want = Want::Fresh } }

            let still = now.wrapping_sub(moved) >= 2 * pace.interval_us();
            let wants = have && !silent && (greeted || began.elapsed() > Duration::from_millis(1500))
                && ms >= flow.pause && (ready.is_some() || want != Want::Nothing || refine > 0 && still);
            let mut left = (due.wrapping_sub(now) as i32).max(0) as u32;
            if let (true, Some(l)) = (unheard, last) { left = left.max(100_000u32.saturating_sub(now.wrapping_sub(l))) }
            if wants && left < 1000 {
                let (shown, input) = ready.take().map_or((None, self.link.next_input()), |(t, i)| (Some(t), i));
                if shown.is_some() { (refine, moved) = (REFINE, now) } else { refine = refine.saturating_sub(1) }
                // A frame number of 0 would look like "nothing yet".
                self.game.frame = self.game.frame.wrapping_add(1).max(1);
                let frame = self.game.frame;
                let bridge = if want == Want::Bridge && frame.wrapping_sub(good) <= enc.bridge_span() { kept.bridge() } else { None };
                let base = match (want, bridge) { (Want::Nothing, _) if last.is_some() => Base::Previous, (_, Some((slot, _))) => Base::Kept(slot), _ => Base::Nothing };
                let keep = if base == Base::Nothing { kept.start(frame); Some(0) } else { kept.keep(frame) };
                let result = match compute { Some(c) => Ok(c.result()), None => cap.picture().map_err(|e| e.message()) };
                let t0 = clock_us();
                let (data, alone) = match result.and_then(|p| enc.encode(p, base, keep)) {
                    Ok(x) => x,
                    Err(e) => {
                        notice(&self.out, format!("Gaming encoder restarted: {e}"));
                        // Not a single picture means that this format does not work here.
                        if last.is_none() { self.game.failed.push(enc.codec()) }
                        return Done::Again;
                    }
                };
                let t1 = clock_us();
                let captured = shown.map_or(0, |t| t.max(1));
                let back = match (alone, base, bridge) { (true, ..) => 0, (_, Base::Kept(_), Some((_, f))) => frame.wrapping_sub(f) as u16, _ => 1 };
                let mut v = spare.try_recv().unwrap_or_default();
                v.clear();
                v.extend_from_slice(data);
                meter.frame(shown.map(|c| t0.wrapping_sub(c)), t1.wrapping_sub(t0), data.len());
                // A new start is several times as large, and everything depends on it.
                let parity = flow.parity_percent() * if alone { 2 } else { 1 };
                flow.sent(data.len(), ms);
                let _ = post.send(Post::Picture { frame, captured_us: captured, encoded_after_us: t1.wrapping_sub(captured), back, input, parity, data: v });
                if alone {
                    (want, coming) = (Want::Nothing, Some(Instant::now() + Duration::from_millis(40)));
                    record.starts += 1;
                }
                record.bridges += bridge.is_some() as u32;
                record.pictures += 1;
                record.encode.push(t1.wrapping_sub(t0));
                if let Some(l) = last.replace(t1) { record.interval.push(t1.wrapping_sub(l)) }
                pace.encoded(t1.wrapping_sub(t0));
                let on_time = (now.wrapping_sub(due) as i32 + 1000) as u32 <= pace.interval_us();
                due = pace.after(if on_time { due } else { now });
                continue;
            }
            if let Some(m) = meter.report(flow.bps()) { tell(&self.out, FromWorker::Stats(m)) }
            if record.since.is_some_and(|t| t.elapsed() >= Duration::from_secs(1)) { self.report(&mut record, flow, tally) }

            let wait = if wants { (left / 1000).clamp(1, 4) } else { 4 };
            match cap.next(wait) {
                Next::Nothing => {}
                Next::Lost => return Done::Again,
                Next::Update(u) => {
                    if let Some(t) = u.presented {
                        let t0 = clock_us();
                        record.capture.push(t0.wrapping_sub(qpc_us(t)));
                        record.skipped += ready.is_some() as u32;
                        meter.offered += 1;
                        let input = self.link.next_input();
                        if let (Some(c), Some(p)) = (compute.as_mut(), cap.held()) {
                            if let Err(e) = c.convert(p).map(|_| ()) {
                                notice(&self.out, format!("Colours on the drawing queue from now on: {}", e.message()));
                                *compute = None;
                            } else if !cap.give_back() {
                                return Done::Again;
                            }
                        }
                        record.colour.push(clock_us().wrapping_sub(t0));
                        (ready, have) = (Some((qpc_us(t), input)), true);
                    }
                    if let Some(s) = u.shape {
                        shape_id += 1;
                        tell(&self.out, FromWorker::Cursor { id: shape_id, width: s.width as u16, height: s.height as u16, hot_x: s.hot.0 as i16, hot_y: s.hot.1 as i16, rgba: s.rgba });
                        self.link.shape.store(shape_id, Relaxed);
                    }
                    if u.pointer_moved { self.link.report(0) }
                }
            }
        }
    }

    fn report(&self, r: &mut Record, flow: &Flow, tally: &Mutex<Tally>) {
        let seconds = r.since.replace(Instant::now()).map_or(1.0, |t| t.elapsed().as_secs_f64());
        let mut t = std::mem::take(&mut *tally.lock().unwrap());
        let mut input = std::mem::take(&mut *self.link.took.lock().unwrap());
        let timing = HostTiming {
            pictures: r.pictures, skipped: r.skipped, bridges: r.bridges, starts: r.starts, repeated: t.repeated,
            bitrate_kbps: (t.bytes as f64 * 8.0 / seconds / 1000.0) as u32, peak_kbps: t.peak_kbps(), target_kbps: (flow.bps() / 1000) as u32, repair_percent: flow.parity_percent() as u8,
            capture: spread(&mut r.capture), colour: spread(&mut r.colour), encode: spread(&mut r.encode), send: spread(&mut t.took), interval: spread(&mut r.interval), input: spread(&mut input),
        };
        *r = Record { since: r.since, ..Default::default() };
        tell(&self.out, FromWorker::Timing(timing));
    }
}

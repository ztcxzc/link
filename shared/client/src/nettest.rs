// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
//! Network test: echoes over UDP the way input travels, then bulk data over TCP the way files do.

use super::*;

impl Connection {
    /// `sample` gets the packet's number and its round trip in microseconds. Ends early when
    /// `stop` is set; the result then covers what was measured so far.
    pub fn test(mut self, length: Duration, every: Duration, stop: &AtomicBool, mut sample: impl FnMut(u32, u32)) -> Result<TestResult, Error> {
        let mut local = self.stream.local_addr()?;
        local.set_port(0);
        let udp = UdpSocket::bind(local)?;
        say(&mut self.tx, &ToHost::Echo { port: udp.local_addr()?.port() })?;
        let ToClient::Echoing { up, down } = hear(&mut self.rx)? else { return Err(Error::Refused(Refusal::Failed)) };
        let (mut seal, mut open) = (Sealer::new(&up), Opener::new(&down));
        let host = self.stream.peer_addr()?.ip();
        let mut buf = [0u8; 1500];
        // The host speaks first; that also tells us where to answer.
        udp.set_read_timeout(Some(Duration::from_secs(3)))?;
        let to = loop {
            let (n, from) = udp.recv_from(&mut buf)?;
            if from.ip() == host && open.open(&mut buf[..n]).is_some() {
                break from;
            }
        };
        let begin = Instant::now();
        let mut sent: Vec<Instant> = Vec::new();
        let mut rtt: Vec<Option<u32>> = Vec::new();
        let mut out = Vec::with_capacity(256);
        let mut next = begin;
        let end = begin + length;
        loop {
            let now = Instant::now();
            let sending = now < end && !stop.load(Relaxed);
            if !sending && (rtt.iter().all(Option::is_some) || sent.last().is_none_or(|s| now.duration_since(*s) > Duration::from_millis(700))) {
                break;
            }
            if sending && now >= next {
                let n = sent.len() as u32;
                seal.seal(&mut out, |v| {
                    v.extend_from_slice(&n.to_le_bytes());
                    v.resize(v.len() + 100, 0);
                });
                sent.push(Instant::now());
                rtt.push(None);
                let _ = udp.send_to(&out, to);
                next += every;
            }
            let wait = if sending { next.min(end).saturating_duration_since(Instant::now()) } else { Duration::from_millis(50) };
            udp.set_read_timeout(Some(wait.clamp(Duration::from_millis(1), Duration::from_millis(100))))?;
            let Ok((n, from)) = udp.recv_from(&mut buf) else { continue };
            let got = Instant::now();
            if from != to {
                continue;
            }
            let Some(d) = open.open(&mut buf[..n]).filter(|d| d.len() >= 4) else { continue };
            let i = u32::from_le_bytes(d[..4].try_into().unwrap()) as usize;
            if let Some(None) = rtt.get(i) {
                let us = got.duration_since(sent[i]).as_micros() as u32;
                rtt[i] = Some(us);
                sample(i as u32, us);
            }
        }
        let mut r = summary(&rtt);
        if !stop.load(Relaxed) {
            r.mbps = self.throughput(Duration::from_secs(3))?;
        }
        // At most 300 points; each keeps the slowest of the packets it stands for.
        let points = rtt.chunks(rtt.len().div_ceil(300).max(1)).map(|c| c.iter().map(|x| x.unwrap_or(u32::MAX)).max().unwrap_or(0)).collect();
        say(&mut self.tx, &ToHost::Measured(r, points))?;
        Ok(r)
    }

    fn throughput(&mut self, length: Duration) -> Result<u32, Error> {
        say(&mut self.tx, &ToHost::Flood { ms: length.as_millis() as u16 })?;
        let (mut bytes, mut first, mut last) = (0u64, None, Instant::now());
        loop {
            match hear(&mut self.rx)? {
                ToClient::Bulk(b) => {
                    last = Instant::now();
                    // The first block only starts the clock.
                    if first.is_none() { first = Some(last) } else { bytes += b.len() as u64 }
                }
                ToClient::BulkEnd => break,
                _ => {}
            }
        }
        let secs = first.map_or(0.0, |f| last.duration_since(f).as_secs_f64());
        Ok(if secs > 0.1 { (bytes as f64 * 8.0 / secs / 1e6) as u32 } else { 0 })
    }
}

fn summary(rtt: &[Option<u32>]) -> TestResult {
    let ok: Vec<u32> = rtt.iter().flatten().copied().collect();
    let mean = |s: u64, n: usize| (s / n.max(1) as u64) as u32;
    TestResult {
        sent: rtt.len() as u32,
        lost: (rtt.len() - ok.len()) as u32,
        average_us: mean(ok.iter().map(|x| *x as u64).sum(), ok.len()),
        min_us: ok.iter().min().copied().unwrap_or(0),
        max_us: ok.iter().max().copied().unwrap_or(0),
        jitter_us: mean(ok.windows(2).map(|w| w[0].abs_diff(w[1]) as u64).sum(), ok.len().saturating_sub(1)),
        mbps: 0,
        interruptions: rtt.split(Option::is_some).filter(|g| g.len() >= 3).count() as u32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_counts_loss_and_gaps() {
        let r = summary(&[Some(1000), Some(3000), None, Some(2000), None, None, None, Some(2000)]);
        assert_eq!((r.sent, r.lost, r.interruptions), (8, 4, 1));
        assert_eq!((r.average_us, r.min_us, r.max_us, r.jitter_us), (2000, 1000, 3000, 1000));
        assert_eq!(summary(&[None, None]).average_us, 0);
    }
}

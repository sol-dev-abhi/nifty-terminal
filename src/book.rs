//! 10-minute order-book memory per option price: how long size has rested there, its 10-minute
//! average, volume that traded into it, and walls that were pulled before price got there.
//!
//! Kite sends only the top 5 bids / asks, so this only knows prices that were in the top 5 at
//! some point. Memory: a sample per price at most every 5 s for 10 minutes → a few MB for a
//! whole chain.

use std::collections::{HashMap, VecDeque};

use crate::LadderCell;

pub const WINDOW: i64 = 600;
/// A pulled wall stays flagged this long.
pub const PULLED_SHOW: i64 = 180;
/// A wall resting this long is "old" (◷).
pub const OLD_WALL: i64 = 180;
const SAMPLE_EVERY: i64 = 5;

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Hist {
    /// (unix secs, qty resting) — at most one per SAMPLE_EVERY, last WINDOW (+ one older).
    samples: VecDeque<(i64, u32)>,
    /// (unix secs, qty traded while LTP was at this price).
    traded: VecDeque<(i64, u32)>,
    /// Since when size has rested here without a break (0 = nothing resting).
    pub since: i64,
    /// (when, qty) a wall here was pulled (cancelled without trading).
    pub pulled: Option<(i64, u32)>,
}

impl Hist {
    /// Anything worth remembering here (size rested, traded, or a wall was pulled)?
    pub fn has_info(&self) -> bool {
        self.samples.iter().any(|s| s.1 > 0) || !self.traded.is_empty() || self.pulled.is_some() || self.since > 0
    }
    /// Last time anything was seen here (resting size or a trade), unix secs.
    pub fn last_seen(&self) -> i64 {
        let a = self.samples.back().map(|x| x.0).unwrap_or(0);
        let b = self.traded.back().map(|x| x.0).unwrap_or(0);
        a.max(b).max(self.since)
    }
    fn sample(&mut self, now: i64, qty: u32) {
        match self.samples.back_mut() {
            Some(last) if now - last.0 < SAMPLE_EVERY => last.1 = qty,
            _ => self.samples.push_back((now, qty)),
        }
        // keep one sample older than the window so the average knows what was there at its start
        while self.samples.len() > 1 && self.samples[1].0 <= now - WINDOW {
            self.samples.pop_front();
        }
    }

    /// Time-weighted average resting qty over the last 10 minutes (step function).
    pub fn avg(&self, now: i64) -> f64 {
        let start = now - WINDOW;
        let mut acc = 0.0;
        let mut covered = 0i64;
        for (i, &(t, q)) in self.samples.iter().enumerate() {
            let from = t.max(start);
            let to = self.samples.get(i + 1).map(|s| s.0).unwrap_or(now).min(now);
            if to > from {
                acc += q as f64 * (to - from) as f64;
                covered += to - from;
            }
        }
        if covered > 0 { acc / covered as f64 } else { 0.0 }
    }

    pub fn peak(&self, now: i64) -> u32 {
        self.samples.iter().filter(|s| s.0 > now - WINDOW).map(|s| s.1).max().unwrap_or(0)
    }

    pub fn traded(&self, now: i64) -> u32 {
        self.traded.iter().filter(|s| s.0 > now - WINDOW).map(|s| s.1).sum()
    }

    /// A wall that volume traded into and that is still standing: real interest.
    pub fn held(&self, now: i64, qty: u32) -> Option<u32> {
        let (peak, traded) = (self.peak(now), self.traded(now));
        (peak > 0 && traded as f64 >= 0.5 * peak as f64 && qty as f64 >= 0.5 * peak as f64).then_some(traded)
    }

    pub fn pulled_recently(&self, now: i64) -> Option<(i64, u32)> {
        self.pulled.filter(|p| now - p.0 <= PULLED_SHOW)
    }
}

/// Update the memory after the ladder took a new tick.
/// `before` = qty per price before this tick, `book` = after. `ltp_key` / `traded` = the price
/// (paise) and qty that traded since the previous tick. `best` = (best bid, best ask) in paise.
pub fn observe(
    hist: &mut HashMap<i64, Hist>,
    before: &HashMap<i64, (u32, bool)>,
    book: &HashMap<i64, LadderCell>,
    ltp_key: i64,
    traded: u32,
    best: (i64, i64),
    now: i64,
) {
    // "big" = at least 2× the average resting size on that side (before this tick)
    let mean = |bid: bool| {
        let v: Vec<u32> = before.values().filter(|(q, b)| *q > 0 && *b == bid).map(|x| x.0).collect();
        if v.is_empty() { f64::MAX } else { v.iter().sum::<u32>() as f64 / v.len() as f64 }
    };
    let (mean_bid, mean_ask) = (mean(true), mean(false));
    if traded > 0 {
        let h = hist.entry(ltp_key).or_default();
        h.traded.push_back((now, traded));
        while h.traded.front().is_some_and(|s| s.0 <= now - WINDOW) {
            h.traded.pop_front();
        }
    }
    for (k, cell) in book {
        let (b, was_bid) = before.get(k).copied().unwrap_or((0, cell.is_bid));
        let a = cell.qty;
        // only prices in the live book this tick (or that just changed) get a sample
        let live = cell.seen == now;
        if a == b && (!live || hist.get(k).is_some_and(|h| h.samples.back().is_some_and(|s| now - s.0 < SAMPLE_EVERY))) {
            continue;
        }
        let h = hist.entry(*k).or_default();
        h.sample(now, a);
        h.since = if a == 0 { 0 } else if b == 0 || h.since == 0 { now } else { h.since };
        // Pulled: a big level shrank by 60%+ without price trading through it.
        let big = b as f64 >= 2.0 * if was_bid { mean_bid } else { mean_ask };
        let crossed = if was_bid { best.1 > 0 && *k >= best.1 } else { best.0 > 0 && *k <= best.0 };
        let traded_here = if *k == ltp_key { traded } else { 0 };
        if big && !crossed && (a as f64) < 0.4 * b as f64 {
            let drop = b - a;
            if drop as f64 > 1.5 * traded_here as f64 {
                h.pulled = Some((now, drop));
            }
        }
    }
    // Forget what's older than the window everywhere (prices that left the top 5 get no new
    // samples, so they're trimmed here), and drop prices with nothing recent left.
    hist.retain(|_, h| {
        while h.samples.len() > 1 && h.samples[1].0 <= now - WINDOW {
            h.samples.pop_front();
        }
        while h.traded.front().is_some_and(|s| s.0 <= now - WINDOW) {
            h.traded.pop_front();
        }
        h.pulled_recently(now).is_some() || h.samples.back().is_some_and(|s| now - s.0 <= WINDOW) || !h.traded.is_empty()
    });
}

#[cfg(test)]
mod tests {
    use crate::{App, Level, Tick};

    /// Book at mid 100 with 650 everywhere, plus `wall` extra qty on the 3rd bid (99.85).
    fn tick(ltp: f64, wall: u32, volume: u32) -> Tick {
        let mut t = Tick { token: 7, ltp, volume, ..Default::default() };
        for i in 0..5 {
            t.bids[i] = Level { price: 100.0 - 0.05 * (i as f64 + 1.0), qty: 650 + if i == 2 { wall } else { 0 }, orders: 1 };
            t.asks[i] = Level { price: 100.0 + 0.05 * (i as f64 + 1.0), qty: 650, orders: 1 };
        }
        t
    }
    fn hist(app: &App) -> &super::Hist {
        &app.book_hist[&7][&9_985]
    }

    #[test]
    fn wall_age_and_pulled_wall() {
        let mut app = App::new("TEST", "2099-01-01".into(), Vec::new(), 25_000.0);
        let t0 = 1_800_000_000;
        app.update_ladder_at(&tick(100.0, 0, 0), t0);
        for s in 1..=240 {
            app.update_ladder_at(&tick(100.0, 6_500, 0), t0 + s); // a 10× wall rests 4 minutes
        }
        let now = t0 + 240;
        assert_eq!(now - hist(&app).since, 240, "size has rested there since the first tick");
        assert!(hist(&app).avg(now) > 5_000.0);
        // gone without any volume trading at it → pulled
        app.update_ladder_at(&tick(100.0, 0, 0), now + 1);
        assert_eq!(hist(&app).pulled_recently(now + 1).map(|p| p.1), Some(6_500));
        assert!(hist(&app).pulled_recently(now + 1 + super::PULLED_SHOW + 1).is_none());
    }

    #[test]
    fn wall_traded_into_and_still_there_is_held() {
        let mut app = App::new("TEST", "2099-01-01".into(), Vec::new(), 25_000.0);
        let t0 = 1_800_000_000;
        app.update_ladder_at(&tick(100.0, 6_500, 0), t0);
        let mut vol = 0;
        for s in 1..=60 {
            vol += 100; // 6,000 traded at 99.85 over a minute, the wall stays ≥ half
            app.update_ladder_at(&tick(99.85, 6_500 - s as u32 * 30, vol), t0 + s);
        }
        let h = hist(&app);
        assert!(h.pulled.is_none(), "shrinking while trading is not a pull");
        assert_eq!(h.held(t0 + 60, 650 + 6_500 - 1_800), Some(6_000));
    }
}

#[cfg(test)]
mod memory {
    use crate::{App, Level, Tick};

    /// A drifting book for 40 minutes: memory must stay bounded by the 10-minute window.
    #[test]
    fn memory_stays_bounded() {
        let mut app = App::new("TEST", "2099-01-01".into(), Vec::new(), 25_000.0);
        let t0 = 1_800_000_000;
        let mut sizes = Vec::new();
        for s in 0..2_400i64 {
            let mid = 100.0 + (s as f64 / 40.0).sin() * 8.0 + s as f64 * 0.005; // wanders ₹20+
            let mid = (mid / 0.05).round() * 0.05;
            let mut t = Tick { token: 7, ltp: mid, volume: s as u32 * 10, ..Default::default() };
            for i in 0..5 {
                t.bids[i] = Level { price: mid - 0.05 * (i as f64 + 1.0), qty: 650 + (s as u32 * 7 + i as u32 * 13) % 900, orders: 1 };
                t.asks[i] = Level { price: mid + 0.05 * (i as f64 + 1.0), qty: 650 + (s as u32 * 11 + i as u32 * 5) % 900, orders: 1 };
            }
            app.update_ladder_at(&t, t0 + s);
            if s % 600 == 599 {
                let h = &app.book_hist[&7];
                sizes.push(h.values().map(|x| x.samples.len()).sum::<usize>());
            }
        }
        // 4 windows: the last two must not keep growing
        assert!(sizes[3] <= sizes[1] * 12 / 10, "samples kept growing: {sizes:?}");
        assert!(sizes[3] < 5_000, "{sizes:?}");
    }
}

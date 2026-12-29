//! Backtest the signal strategies on past days.
//!
//!   nifty-terminal backtest              last 30 days of real Kite 1-minute data (needs login)
//!   nifty-terminal backtest kite 60      up to 60 days
//!   nifty-terminal backtest demo 20      20 simulated demo days (no login; checks the pipeline)
//!   … add `sensex` for SENSEX
//!
//! How a day is replayed: each 1-minute index candle becomes 4 ticks 15 s apart
//! (open → low → high → close for a green candle, open → high → low → close for a red one) and
//! goes through exactly the same `run_signals` code as the live terminal. The near-month
//! future's 1-minute candles feed the 50 EMA / VWAP / opening-range strategies. Levels = the
//! previous day's high (resistance, DH) and low (support, DL); in demo also the OI walls.
//!
//! How a signal is scored: enter at the price when it fired; then minute by minute, whichever
//! comes first — the signal's TARGET (win) or its EXIT-IF level (loss); if a minute touches
//! both, count the loss (conservative); after 30 minutes, exit at the close. Result in index
//! points, and roughly in ₹ for 1 lot of a Δ 0.45 option minus ₹60 round-trip costs
//! (premium decay and IV changes are NOT modelled — real option P&L will differ).
//!
//! What's missing in Kite history: past option OI (so no OI walls / PCR / ΔOI context for
//! real days) and buy/sell volume (so FLOW can't be tested on real days). Your own recordings
//! fill that in over time.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use anyhow::{anyhow, Result};

use crate::signals::{Signal, STRATEGIES};
use crate::{idx, pts, App, Bar, SrKind, SrLevel};

/// One minute: (unix seconds, open, high, low, close).
pub type Candle = (i64, f64, f64, f64, f64);

pub struct Day {
    pub date: String,
    pub index: Vec<Candle>,
    /// Near-month future, same minutes (volume, and buy/sell split when known).
    pub fut: Vec<Bar>,
    /// Demo days know their OI walls: (call wall, put wall).
    pub walls: Option<(f64, f64)>,
}

#[derive(Clone, Debug)]
pub struct Trade {
    pub date: String,
    pub time: String,
    pub signal: Signal,
    pub result_pts: f64,
    pub how: &'static str, // target · stop · timeout
    pub minutes: usize,
}

const TIMEOUT_MIN: usize = 30;
const DELTA: f64 = 0.45;
const COSTS_PER_LOT: f64 = 60.0;

/// Replay one day; returns every signal with its outcome.
pub fn run_day(day: &Day, prev: Option<(f64, f64)>) -> Vec<Trade> {
    let Some(first) = day.index.first() else { return Vec::new() };
    let mut app = App::new("BACKTEST", String::new(), Vec::new(), first.1);
    app.sig.quiet = true;
    app.playbook = Default::default(); // no peeking at stats learned from later days
    app.levels.clear();
    if let Some((h, l)) = prev {
        app.levels.push(SrLevel { price: h, kind: SrKind::Resistance, tag: "DH".into() });
        app.levels.push(SrLevel { price: l, kind: SrKind::Support, tag: "DL".into() });
    }
    app.bt_walls = Some(day.walls.map(|(c, p)| (Some(c), Some(p))).unwrap_or((None, None)));

    let mut fired: Vec<(usize, Signal)> = Vec::new();
    for (i, c) in day.index.iter().enumerate() {
        // futures candles up to and including this minute (the last one counts as "forming")
        app.fut_bars = day.fut.iter().filter(|b| b.t <= c.0).copied().collect();
        let path = if c.4 >= c.1 { [c.1, c.3, c.2, c.4] } else { [c.1, c.2, c.3, c.4] };
        for (k, p) in path.into_iter().enumerate() {
            let t = c.0 + k as i64 * 15;
            app.spot = p;
            app.record_spot(t, p);
            let before = app.sig.today.1;
            app.run_signals(t * 1000, p);
            if app.sig.today.1 > before {
                fired.push((i, app.sig.log[0].clone()));
            }
        }
    }
    fired.into_iter().map(|(i, s)| score(day, i, s)).collect()
}

/// Walk forward from the minute the signal fired.
fn score(day: &Day, i: usize, s: Signal) -> Trade {
    let dir = if s.buy_call { 1.0 } else { -1.0 };
    let entry = s.spot;
    // a target on the wrong side of entry can't be "hit": only stop / timeout then
    let target_ok = (s.target - entry) * dir > 0.0;
    let stop_ok = (entry - s.invalid) * dir > 0.0;
    let mut out = (day.index.get(i).map(|c| c.4).unwrap_or(entry) - entry) * dir;
    let (mut how, mut mins) = ("timeout", 0);
    for (m, c) in day.index.iter().enumerate().skip(i + 1).take(TIMEOUT_MIN) {
        mins = m - i;
        let (fav, adv) = if s.buy_call { (c.2, c.3) } else { (c.3, c.2) }; // best, worst
        if stop_ok && (adv - s.invalid) * dir <= 0.0 {
            out = (s.invalid - entry) * dir;
            how = "stop";
            break;
        }
        if target_ok && (fav - s.target) * dir >= 0.0 {
            out = (s.target - entry) * dir;
            how = "target";
            break;
        }
        out = (c.4 - entry) * dir;
    }
    let time = chrono::DateTime::from_timestamp_millis(s.at)
        .map(|d| d.with_timezone(&chrono::FixedOffset::east_opt(19_800).unwrap()).format("%H:%M").to_string())
        .unwrap_or_default();
    Trade { date: day.date.clone(), time, signal: s, result_pts: out, how, minutes: mins }
}

/// Rough ₹ for 1 lot: Δ × points × lot size − costs.
pub fn rupees_per_lot(t: &Trade) -> f64 {
    DELTA * t.result_pts * idx().lot as f64 - COSTS_PER_LOT
}

#[derive(Default)]
struct Agg {
    n: u32,
    wins: u32,
    pts: f64,
    win_pts: f64,
    loss_pts: f64,
    rupees: f64,
}

impl Agg {
    fn add(&mut self, t: &Trade) {
        self.n += 1;
        self.pts += t.result_pts;
        self.rupees += rupees_per_lot(t);
        if t.result_pts > 0.0 {
            self.wins += 1;
            self.win_pts += t.result_pts;
        } else {
            self.loss_pts += t.result_pts;
        }
    }
    fn row(&self, name: &str) -> String {
        if self.n == 0 {
            return format!("{name:<22} {:>5}", 0);
        }
        let losses = self.n - self.wins;
        format!(
            "{name:<22} {:>5} {:>6.0}% {:>8.1} {:>9.1} {:>10.1} {:>12}",
            self.n,
            self.wins as f64 / self.n as f64 * 100.0,
            if self.wins > 0 { self.win_pts / self.wins as f64 } else { 0.0 },
            if losses > 0 { self.loss_pts / losses as f64 } else { 0.0 },
            self.pts / self.n as f64,
            format!("₹{:.0}", self.rupees / self.n as f64),
        )
    }
}

/// Text report + CSV of every trade.
pub fn report(trades: &[Trade], days: usize, source: &str) -> (String, String) {
    let mut r = String::new();
    let head = format!(
        "{:<22} {:>5} {:>7} {:>8} {:>9} {:>10} {:>12}",
        "", "sigs", "win", "avg win", "avg loss", "avg pts", "₹/lot/sig"
    );
    let _ = writeln!(r, "\n{} backtest · {source} · {days} day(s) · {} signal(s)\n", idx().name, trades.len());
    let _ = writeln!(r, "BY STRATEGY (first strategy of each signal)\n{head}");
    let mut all = Agg::default();
    for st in STRATEGIES {
        let mut a = Agg::default();
        trades.iter().filter(|t| t.signal.strategy == st).for_each(|t| a.add(t));
        let _ = writeln!(r, "{}", a.row(st.name()));
    }
    trades.iter().for_each(|t| all.add(t));
    let _ = writeln!(r, "{}", all.row("ALL"));

    let _ = writeln!(r, "\nBY SCORE\n{head}");
    for (name, lo, hi) in [("score < 50", 0u8, 49u8), ("score 50–64", 50, 64), ("score 65+", 65, 100)] {
        let mut a = Agg::default();
        trades.iter().filter(|t| t.signal.score >= lo && t.signal.score <= hi).for_each(|t| a.add(t));
        let _ = writeln!(r, "{}", a.row(name));
    }
    let _ = writeln!(r, "\nCONFLUENCE\n{head}");
    for (name, conf) in [("single strategy", false), ("2+ agreeing", true)] {
        let mut a = Agg::default();
        trades.iter().filter(|t| !t.signal.also.is_empty() == conf).for_each(|t| a.add(t));
        let _ = writeln!(r, "{}", a.row(name));
    }
    let _ = writeln!(r, "\nTIME OF DAY\n{head}");
    for (name, lo, hi) in [("09:15–10:30", "09:15", "10:29"), ("10:30–13:30", "10:30", "13:29"), ("13:30–15:30", "13:30", "15:30")] {
        let mut a = Agg::default();
        trades.iter().filter(|t| t.time.as_str() >= lo && t.time.as_str() <= hi).for_each(|t| a.add(t));
        let _ = writeln!(r, "{}", a.row(name));
    }
    let mut how: BTreeMap<&str, u32> = BTreeMap::new();
    trades.iter().for_each(|t| *how.entry(t.how).or_default() += 1);
    let _ = writeln!(r, "\nExits: {}", how.iter().map(|(k, v)| format!("{k} {v}")).collect::<Vec<_>>().join(" · "));
    let _ = writeln!(
        r,
        "₹/lot = Δ{DELTA} × points × lot {} − ₹{COSTS_PER_LOT:.0} costs. Theta / IV not modelled: buying options near expiry\n\
         loses extra to decay, so treat ₹ as optimistic. Past results don't promise future ones.",
        idx().lot
    );

    let mut csv = String::from("date,time,side,strategies,score,entry,exit_if,target,result_pts,exit,minutes,rupees_per_lot,reasons\n");
    for t in trades {
        let s = &t.signal;
        let _ = writeln!(
            csv,
            "{},{},{},{},{},{:.1},{:.1},{:.1},{:.1},{},{},{:.0},\"{}\"",
            t.date,
            t.time,
            s.side(),
            s.names(),
            s.score,
            s.spot,
            s.invalid,
            s.target,
            t.result_pts,
            t.how,
            t.minutes,
            rupees_per_lot(t),
            s.reasons.join(" | ").replace('"', "'")
        );
    }
    (r, csv)
}

// ───────────── data ─────────────

/// `days` simulated demo days (same market model as `demo`).
pub fn demo_days(days: usize) -> Vec<Day> {
    use rand::Rng;
    let mut rng = rand::thread_rng();
    let start = chrono::NaiveDate::from_ymd_opt(2026, 1, 5).unwrap();
    let mut open = idx().demo_spot;
    (0..days)
        .map(|d| {
            let mut sim = crate::sim::Sim::new(open);
            let date = start + chrono::Duration::days(d as i64);
            let t0 = date.and_hms_opt(9, 15, 0).unwrap().and_utc().timestamp() - 19_800; // IST
            let ticks = sim.history(375 * 60, 2, t0 + 375 * 60); // 9:15–15:30 at 2 s
            let mut index: Vec<Candle> = Vec::new();
            let mut fut: Vec<Bar> = Vec::new();
            let basis = crate::kite::demo_basis();
            for chunk in ticks.chunks(30) {
                let t = chunk[0].0 - chunk[0].0.rem_euclid(60);
                let ps: Vec<f64> = chunk.iter().map(|p| p.1).collect();
                let (o, c) = (ps[0], *ps.last().unwrap());
                let h = ps.iter().cloned().fold(f64::MIN, f64::max);
                let l = ps.iter().cloned().fold(f64::MAX, f64::min);
                index.push((t, o, h, l, c));
                let vol = idx().lot as u64 * rng.gen_range(300..2_500) as u64 * if (c - o).abs() > pts(6.0) { 3 } else { 1 };
                let buy = (vol as f64 * (0.5 + (c - o) / pts(30.0)).clamp(0.15, 0.85)) as u64;
                fut.push(Bar { t, o: o + basis, h: h + basis, l: l + basis, c: c + basis, vol, buy, sell: vol - buy });
            }
            open = sim.spot + pts(rng.gen_range(-40.0..40.0)); // overnight gap
            Day { date: date.to_string(), index, fut, walls: Some((sim.call_wall, sim.put_wall)) }
        })
        .collect()
}

/// Real days from Kite: index + near-month future 1-minute candles.
pub async fn kite_days(days: i64) -> Result<Vec<Day>> {
    let creds = crate::kite::Creds::load()?;
    let spot = crate::kite::index_spot(&creds).await?;
    let (_, _, fut) = crate::kite::load_chain(&creds, spot, 1).await?;
    let index = crate::kite::candles(&creds, idx().spot_token, days).await?;
    let futc = match &fut {
        Some(f) => crate::kite::candles(&creds, f.token, days).await.unwrap_or_default(),
        None => Vec::new(),
    };
    if index.is_empty() {
        return Err(anyhow!("Kite returned no candles (is historical data enabled on your Kite Connect app?)"));
    }
    let mut by_day: BTreeMap<String, Day> = BTreeMap::new();
    for (date, t, o, h, l, c, _) in index {
        by_day.entry(date.clone()).or_insert_with(|| Day { date, index: Vec::new(), fut: Vec::new(), walls: None }).index.push((t, o, h, l, c));
    }
    for (date, t, o, h, l, c, v) in futc {
        if let Some(d) = by_day.get_mut(&date) {
            // history has volume but not who was aggressive → buy / sell stay 0 (FLOW can't fire)
            d.fut.push(Bar { t, o, h, l, c, vol: v, buy: 0, sell: 0 });
        }
    }
    Ok(by_day.into_values().collect())
}

/// `nifty-terminal backtest [kite N | demo N] [sensex]`
pub async fn backtest(args: Vec<String>) -> Result<()> {
    let n_after = |key: &str, default: usize| args.iter().position(|a| a == key).map(|i| args.get(i + 1).and_then(|d| d.parse().ok()).unwrap_or(default));
    let (days, source) = if let Some(n) = n_after("demo", 20) {
        println!("Simulating {n} demo day(s) for {}…", idx().name);
        (demo_days(n.clamp(1, 250)), "demo market".to_string())
    } else {
        let n = n_after("kite", 30).unwrap_or(30).clamp(1, 60);
        println!("Downloading {n} day(s) of {} 1-minute candles from Kite…", idx().name);
        (kite_days(n as i64).await?, format!("Kite 1-min, last {n} days"))
    };

    let mut trades = Vec::new();
    let mut prev: Option<(f64, f64)> = None;
    for d in &days {
        let t = run_day(d, prev);
        println!("  {}: {} minutes, {} signal(s)", d.date, d.index.len(), t.len());
        trades.extend(t);
        let (h, l) = d.index.iter().fold((f64::MIN, f64::MAX), |(h, l), c| (h.max(c.2), l.min(c.3)));
        if h > l {
            prev = Some((h, l));
        }
    }
    let (text, csv) = report(&trades, days.len(), &source);
    println!("{text}");
    std::fs::create_dir_all("backtests")?;
    let file = format!(
        "backtests/{}-{}-{}.csv",
        idx().name.to_lowercase(),
        if source.starts_with("demo") { "demo" } else { "kite" },
        crate::now().format("%Y-%m-%d_%H%M")
    );
    std::fs::write(&file, csv)?;
    println!("Every trade: {file}\nEducational only, not investment advice.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signals::Strategy;

    #[test]
    fn scoring_takes_stop_before_target_in_the_same_minute() {
        let s = Signal {
            at: 0,
            strategy: Strategy::WallReject,
            buy_call: true,
            spot: 100.0,
            contract: None,
            premium: 0.0,
            delta: 0.0,
            invalid: 90.0,
            target: 120.0,
            score: 50,
            reasons: vec![],
            also: vec![],
        };
        let day = |c: Vec<Candle>| Day { date: "d".into(), index: c, fut: vec![], walls: None };
        // minute 1 touches both 89 and 121 → counted as a stop
        let t = score(&day(vec![(0, 100.0, 100.0, 100.0, 100.0), (60, 100.0, 121.0, 89.0, 110.0)]), 0, s.clone());
        assert_eq!((t.how, t.result_pts), ("stop", -10.0));
        // clean run to target
        let t = score(&day(vec![(0, 100.0, 100.0, 100.0, 100.0), (60, 100.0, 105.0, 99.0, 104.0), (120, 104.0, 122.0, 103.0, 121.0)]), 0, s.clone());
        assert_eq!((t.how, t.result_pts, t.minutes), ("target", 20.0, 2));
    }

    #[test]
    fn demo_days_run_end_to_end() {
        let days = demo_days(3);
        assert_eq!(days.len(), 3);
        assert_eq!(days[0].index.len(), 375, "9:15 to 15:30");
        let mut prev = None;
        let mut all = Vec::new();
        for d in &days {
            all.extend(run_day(d, prev));
            let (h, l) = d.index.iter().fold((f64::MIN, f64::MAX), |(h, l), c| (h.max(c.2), l.min(c.3)));
            prev = Some((h, l));
        }
        let (text, csv) = report(&all, 3, "test");
        assert!(text.contains("BY STRATEGY") && csv.lines().count() == all.len() + 1);
    }
}

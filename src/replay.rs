//! Replay a real past day from Kite data, faster than real time, with paper trading.
//!
//!   nifty-terminal replay                     latest saved day, from 09:15, 30× speed
//!   nifty-terminal replay 2026-12-11 12:00 x60
//!
//! Keys while replaying:  >  faster   <  slower   space  pause / resume
//!
//! The day file (replays/nifty-YYYY-MM-DD.json) holds what Kite keeps: the index minute by minute,
//! the future in 5-minute bars with OI, and options in 15-minute bars with OI. In between, option
//! prices come from Black-Scholes using the real spot path and each option's own implied volatility
//! (worked out from its real candle closes, then blended over time), and OI / volume are blended
//! linearly between candles. Kite doesn't store order-book depth, so the book is made up (like
//! the demo); everything else on screen is the real day.
//!
//! The whole app runs on a virtual clock set to that day (`crate::now()`), so signals, the
//! 10-minute book memory, the chart and the journal all behave as if it were that day.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{anyhow, Result};
use rand::{rngs::StdRng, Rng, SeedableRng};
use tokio::sync::mpsc::UnboundedSender;

use crate::{bs_price, implied_vol, App, Bar, Contract, Event, Level, Tick};

#[derive(serde::Deserialize, Clone)]
#[allow(dead_code)] // index + note are for people reading the file
pub struct Day {
    pub date: String,
    pub index: String,
    pub prev_close: f64,
    pub expiry: String,
    pub lot: u32,
    #[serde(default)]
    pub note: String,
    /// India VIX that day: the IV of a modelled chain when Kite no longer has the options.
    #[serde(default)]
    pub vix: Option<f64>,
    pub spot: Vec<(i64, f64, f64, f64, f64)>,
    pub fut: Fut,
    pub options: Vec<Opt>,
}

#[derive(serde::Deserialize, Clone)]
pub struct Fut {
    pub token: u32,
    pub symbol: String,
    pub bars: Vec<(i64, f64, f64, f64, f64, u64, u64)>,
}

#[derive(serde::Deserialize, Clone)]
pub struct Opt {
    pub token: u32,
    pub symbol: String,
    pub strike: f64,
    pub is_call: bool,
    pub bars: Vec<(i64, f64, f64, f64, f64, u64, u64)>,
}

pub const DEFAULT_SPEED: f64 = 30.0;
pub const SPEEDS: [f64; 8] = [1.0, 5.0, 15.0, 30.0, 60.0, 120.0, 240.0, 480.0];

/// Linear blend through (time, value) points; flat outside them.
fn blend(pts: &[(i64, f64)], t: f64) -> f64 {
    match pts.iter().position(|p| p.0 as f64 > t) {
        None => pts.last().map(|p| p.1).unwrap_or(0.0),
        Some(0) => pts[0].1,
        Some(i) => {
            let (a, b) = (pts[i - 1], pts[i]);
            a.1 + (b.1 - a.1) * (t - a.0 as f64) / (b.0 - a.0) as f64
        }
    }
}

/// Everything the feed needs, worked out once.
pub struct Model {
    pub day: Day,
    open: i64,  // first minute (unix s)
    close: i64, // end of the last minute
    /// Spot path: every minute's candle as 4 points open → first extreme → second extreme → close.
    path: Vec<(i64, f64)>,
    basis: Vec<(i64, f64)>,
    fut_vol: Vec<(i64, f64)>,
    fut_oi: Vec<(i64, f64)>,
    /// Per option: implied vol, OI and cumulative volume through the day.
    iv: HashMap<u32, Vec<(i64, f64)>>,
    oi: HashMap<u32, Vec<(i64, f64)>>,
    vol: HashMap<u32, Vec<(i64, f64)>>,
    first_px: HashMap<u32, f64>,
    expiry_close: i64,
}

impl Model {
    pub fn new(mut day: Day) -> Result<Self> {
        if day.options.is_empty() {
            // Modelled chain: strikes around the day's range, no candles (priced from IV below).
            let step = crate::idx().step;
            let (lo, hi) = day.spot.iter().fold((f64::MAX, f64::MIN), |a, c| (a.0.min(c.3), a.1.max(c.2)));
            let pad = crate::pts(300.0);
            let mut k = ((lo - pad) / step).floor() * step;
            let mut token = 900_000_000;
            while k <= hi + pad {
                for is_call in [true, false] {
                    token += 1;
                    let symbol = format!("{}{:.0}{}·model", crate::idx().name, k, if is_call { "CE" } else { "PE" });
                    day.options.push(Opt { token, symbol, strike: k, is_call, bars: Vec::new() });
                }
                k += step;
            }
        }
        let open = day.spot.first().ok_or_else(|| anyhow!("no spot data in the day file"))?.0;
        let close = day.spot.last().unwrap().0 + 60;
        let mut path = Vec::new();
        for &(t, o, h, l, c) in &day.spot {
            let (x, y) = if c >= o { (l, h) } else { (h, l) };
            path.extend([(t, o), (t + 20, x), (t + 40, y), (t + 59, c)]);
        }
        let spot_at = |t: i64| blend(&path, t as f64);
        let mut basis = Vec::new();
        let (mut fut_vol, mut fut_oi, mut cum) = (vec![(open, 0.0)], Vec::new(), 0.0);
        for &(t, _, _, _, c, v, oi) in &day.fut.bars {
            let end = (t + 300).min(close);
            basis.push((end, c - spot_at(end - 1)));
            cum += v as f64;
            fut_vol.push((end, cum));
            fut_oi.push((end, oi as f64));
        }
        let expiry_close = chrono::NaiveDate::parse_from_str(&day.expiry, "%Y-%m-%d")?
            .and_hms_opt(15, 30, 0)
            .unwrap()
            .and_local_timezone(crate::home::Ist)
            .single()
            .ok_or_else(|| anyhow!("bad expiry"))?
            .timestamp();
        let years = |t: i64| ((expiry_close - t) as f64 / (365.0 * 86_400.0)).max(1e-6);
        let (mut iv, mut oi, mut vol, mut first_px) = (HashMap::new(), HashMap::new(), HashMap::new(), HashMap::new());
        for o in &day.options {
            let mut ivs = Vec::new();
            let mut last = 0.12;
            let mut solve = |t: i64, px: f64| {
                let v = implied_vol(px, spot_at(t), o.strike, years(t), o.is_call).filter(|v| v.is_finite() && *v > 0.01 && *v < 2.0);
                last = v.unwrap_or(last);
                last
            };
            if let Some(b) = o.bars.first() {
                ivs.push((open, solve(open, b.1)));
                first_px.insert(o.token, b.1);
            } else {
                // modelled: that day's India VIX as the IV (weekly options trade near it)
                let v = day.vix.unwrap_or(13.0) / 100.0;
                ivs.push((open, v));
                first_px.insert(o.token, round_tick(bs_price(spot_at(open), o.strike, years(open), v, o.is_call).max(0.05)));
            }
            let (mut ois, mut vols, mut cum) = (Vec::new(), vec![(open, 0.0)], 0.0);
            for &(t, _, _, _, c, v, oi) in &o.bars {
                let end = (t + 900).min(close);
                if end <= open {
                    continue;
                }
                ivs.push((end, solve(end - 1, c)));
                cum += v as f64;
                vols.push((end, cum));
                ois.push((end, oi as f64));
            }
            iv.insert(o.token, ivs);
            oi.insert(o.token, ois);
            vol.insert(o.token, vols);
        }
        Ok(Model { day, open, close, path, basis, fut_vol, fut_oi, iv, oi, vol, first_px, expiry_close })
    }

    pub fn spot(&self, t: f64) -> f64 {
        blend(&self.path, t)
    }

    pub fn fut_price(&self, t: f64) -> f64 {
        self.spot(t) + blend(&self.basis, t)
    }

    pub fn option_price(&self, o: &Opt, t: f64) -> f64 {
        let years = ((self.expiry_close as f64 - t) / (365.0 * 86_400.0)).max(1e-6);
        let v = blend(&self.iv[&o.token], t);
        round_tick(bs_price(self.spot(t), o.strike, years, v, o.is_call).max(0.05))
    }

    pub fn contracts(&self) -> Vec<Contract> {
        self.day
            .options
            .iter()
            .map(|o| Contract { token: o.token, symbol: o.symbol.clone(), strike: o.strike, is_call: o.is_call, lot: self.day.lot })
            .collect()
    }

    pub fn fut_contract(&self) -> Contract {
        Contract { token: self.day.fut.token, symbol: self.day.fut.symbol.clone(), strike: 0.0, is_call: false, lot: self.day.lot }
    }

    /// 1-minute future candles from the open up to `upto` (for the FUTURES view when starting late).
    fn fut_bars_until(&self, upto: i64) -> Vec<Bar> {
        let lot_vol = |t: i64| (blend(&self.fut_vol, (t + 60) as f64) - blend(&self.fut_vol, t as f64)).max(0.0) as u64;
        self.day
            .spot
            .iter()
            .filter(|c| c.0 + 60 <= upto)
            .map(|&(t, o, h, l, c)| {
                let b = blend(&self.basis, t as f64 + 30.0);
                Bar { t, o: o + b, h: h + b, l: l + b, c: c + b, vol: lot_vol(t), buy: 0, sell: 0 }
            })
            .collect()
    }
}

fn round_tick(x: f64) -> f64 {
    (x * 20.0).round() / 20.0
}

/// Where the day files live.
const HOW: &str = "Save days first: `nifty-terminal login`, then `nifty-terminal fetch 20` (add banknifty or sensex for those). No Kite account? Use `nifty-terminal demo`";

pub fn day_path(date: Option<&str>) -> Result<String> {
    let ix = crate::idx().name.to_lowercase();
    if let Some(d) = date {
        return Ok(format!("replays/{ix}-{d}.json"));
    }
    let mut files: Vec<String> = std::fs::read_dir("replays")
        .map_err(|_| anyhow!("no saved days yet. {HOW}"))?
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|f| f.starts_with(&format!("{ix}-")) && f.ends_with(".json"))
        .collect();
    files.sort();
    files.last().map(|f| format!("replays/{f}")).ok_or_else(|| anyhow!("no saved {ix} day yet. {HOW}"))
}

/// `replay [YYYY-MM-DD] [HH:MM] [xSPEED]` → a ready Slot on the replayed day.
pub fn build(args: &[String]) -> Result<crate::Slot> {
    let date = args.iter().find(|a| a.len() == 10 && a.as_bytes()[4] == b'-').map(|s| s.as_str());
    let path = day_path(date)?;
    let day: Day = serde_json::from_str(&std::fs::read_to_string(&path).map_err(|_| anyhow!("that day isn't saved ({path}). {HOW}"))?)?;
    let model = Model::new(day)?;
    let start = args
        .iter()
        .find_map(|a| chrono::NaiveTime::parse_from_str(a, "%H:%M").ok())
        .and_then(|hm| chrono::NaiveDate::parse_from_str(&model.day.date, "%Y-%m-%d").ok()?.and_time(hm).and_local_timezone(crate::home::Ist).single())
        .map(|d| d.timestamp())
        .unwrap_or(model.open)
        .clamp(model.open, model.close - 60);
    let speed = args.iter().find_map(|a| a.strip_prefix('x')?.parse::<f64>().ok()).unwrap_or(DEFAULT_SPEED);

    crate::set_clock(start * 1000, speed);
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let contracts = model.contracts();
    let mut app = App::new("REPLAY", model.day.expiry.clone(), contracts, model.spot(start as f64));
    app.journal_on = true;
    // `replay DATE optimus`: start with Autobot Optimus already ON (paper only)
    if args.iter().any(|a| a == "optimus") {
        app.bot.on = true;
    }
    app.fut = Some(model.fut_contract());
    fill(&mut app, &model, start);
    app.status = format!(
        "REPLAY {} · {}× · < > speed · space pause · , . ±5 min · {{ }} ±30 min · 0 to 09:15 · book depth is made up",
        model.day.date, speed
    );
    let model = Arc::new(model);
    MODELS.lock().unwrap().insert(crate::idx().name, model.clone());
    crate::spawn_ix(run(model, tx));
    Ok(crate::Slot { ix: crate::idx(), app, rx })
}

/// The feed: ~10 updates a second of real time, each at the virtual clock's moment of the day.
pub async fn run(m: Arc<Model>, tx: UnboundedSender<Event>) {
    let mut rng = StdRng::seed_from_u64(11);
    let mut last_t = 0.0;
    let mut done = false;
    loop {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let t = (crate::now().timestamp_millis() as f64 / 1000.0).min(m.close as f64);
        if t < last_t {
            done = false; // jumped back
        }
        if t == last_t {
            if t >= m.close as f64 && !done {
                done = true;
                let _ = tx.send(Event::Status(format!(
                    "REPLAY finished at 15:30 · run `nifty-terminal review {} demo` for Saarthi's review of this day",
                    m.day.date
                )));
            }
            continue; // paused or finished
        }
        let rising = m.spot(t) >= m.spot(last_t.max(m.open as f64));
        last_t = t;
        for ev in step_events(&m, t, rising, &mut rng) {
            if tx.send(ev).is_err() {
                return;
            }
        }
    }
}

/// Everything the feed says at time `t`: index, future (with a made-up book), every option.
pub fn step_events(m: &Model, t: f64, rising: bool, rng: &mut StdRng) -> Vec<Event> {
    let mut out = vec![Event::Spot(m.spot(t), Some(m.day.prev_close))];

    // Future
    let fp = m.fut_price(t);
    let snap = |x: f64| (x * 10.0).round() / 10.0;
    let (bid0, ask0) = (snap(fp - 0.05), snap(fp + 0.05));
    let lot = m.day.lot;
    let mut ft = Tick { token: m.day.fut.token, close: m.day.prev_close + blend(&m.basis, m.open as f64), ..Default::default() };
    for i in 0..5 {
        ft.bids[i] = Level { price: snap(bid0 - 0.1 * i as f64), qty: lot * rng.gen_range(2..40), orders: rng.gen_range(1..30) };
        ft.asks[i] = Level { price: snap(ask0 + 0.1 * i as f64), qty: lot * rng.gen_range(2..40), orders: rng.gen_range(1..30) };
    }
    ft.ltp = if rng.gen_bool(if rising { 0.7 } else { 0.3 }) { ask0 } else { bid0 };
    ft.volume = blend(&m.fut_vol, t) as u32;
    ft.oi = blend(&m.fut_oi, t) as u32;
    ft.buy_qty = lot * rng.gen_range(5_000..9_000);
    ft.sell_qty = lot * rng.gen_range(5_000..9_000);
    out.push(Event::Tick(ft));

    // Options
    for o in &m.day.options {
        let px = m.option_price(o, t);
        let mut tk = Tick {
            token: o.token,
            ltp: px,
            close: m.first_px.get(&o.token).copied().unwrap_or(px),
            volume: blend(&m.vol[&o.token], t) as u32,
            oi: blend(&m.oi[&o.token], t) as u32,
            ..Default::default()
        };
        let spread = 0.05 * rng.gen_range(1..3) as f64;
        let (mut b, mut a) = (round_tick(px - spread / 2.0).max(0.05), round_tick(px + spread / 2.0).max(0.1));
        if a <= b {
            a = round_tick(b + 0.05);
        }
        for i in 0..5 {
            let depth = 1.0 + i as f64 * 0.6;
            tk.bids[i] = Level { price: b, qty: lot * (rng.gen_range(5.0..60.0) * depth) as u32, orders: rng.gen_range(1..25) };
            tk.asks[i] = Level { price: a, qty: lot * (rng.gen_range(5.0..60.0) * depth) as u32, orders: rng.gen_range(1..25) };
            b = round_tick(b - 0.05).max(0.05);
            a = round_tick(a + 0.05);
        }
        tk.buy_qty = tk.bids.iter().map(|l| l.qty).sum::<u32>() * 6;
        tk.sell_qty = tk.asks.iter().map(|l| l.qty).sum::<u32>() * 6;
        out.push(Event::Tick(tk));
    }
    out
}

/// `>` / `<` / space while replaying. Returns the status line.
pub fn key(c: char) -> Option<String> {
    let speed = crate::clock_speed()?;
    let now = crate::now().timestamp_millis();
    let next = match c {
        '>' => SPEEDS.iter().copied().find(|s| *s > speed).unwrap_or(speed.max(1.0)),
        '<' => SPEEDS.iter().rev().copied().find(|s| *s < speed && *s > 0.0).unwrap_or(1.0),
        '.' | ',' | '}' | '{' | '0' => return None, // jumps go through `seek`
        ' ' if speed == 0.0 => PAUSED_AT.with(|p| p.get()).max(1.0),
        ' ' => {
            PAUSED_AT.with(|p| p.set(speed));
            0.0
        }
        _ => return None,
    };
    crate::set_clock(now, next);
    let at = crate::now().format("%H:%M:%S");
    Some(if next == 0.0 { format!("REPLAY paused at {at} · space to resume") } else { format!("REPLAY {next}× · {at}") })
}

/// The replayed day of each index (NIFTY, BANKNIFTY, SENSEX can replay the same date together).
static MODELS: std::sync::Mutex<std::collections::BTreeMap<&'static str, Arc<Model>>> = std::sync::Mutex::new(std::collections::BTreeMap::new());

/// Chart, futures candles and volume profile as they stood at `t`, straight from the day file;
/// the live order-book memory starts fresh.
fn fill(app: &mut App, m: &Model, t: i64) {
    app.spot_hist.clear();
    let mut s = m.open;
    while s < t {
        app.spot_hist.push_back((s, m.spot(s as f64)));
        s += crate::SAMPLE_SECS;
    }
    app.fut_bars = m.fut_bars_until(t);
    app.spot_bars = prev_day_bars(&m.day.date);
    app.spot_bars.extend(m.day.spot.iter().filter(|c| c.0 + 60 <= t).map(|&(t, o, h, l, c)| crate::Bar { t, o, h, l, c, ..Default::default() }));
    app.fut_profile.clear();
    for b in &app.fut_bars {
        app.fut_profile.entry(crate::profile_bucket(b.c)).or_default().2 += b.vol;
    }
    app.fut_prev = None;
    app.ladder.clear();
    app.book_hist.clear();
    app.ladder_anchor = None;
    app.minutes.retain(|snap| snap.t < t);
    app.sig.rewind(t * 1000);
}

/// The saved session before `date` (real 1-minute candles), to warm up the indicators.
pub fn prev_day_bars(date: &str) -> Vec<crate::Bar> {
    let prefix = format!("{}-", crate::idx().name.to_lowercase());
    let mut names: Vec<String> = std::fs::read_dir("replays")
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with(&prefix) && n.ends_with(".json"))
        .filter(|n| n.trim_start_matches(&prefix).trim_end_matches(".json") < date)
        .collect();
    names.sort();
    let Some(n) = names.last() else { return Vec::new() };
    std::fs::read_to_string(format!("replays/{n}"))
        .ok()
        .and_then(|t| serde_json::from_str::<Day>(&t).ok())
        .map(|d| d.spot.iter().map(|&(t, o, h, l, c)| crate::Bar { t, o, h, l, c, ..Default::default() }).collect())
        .unwrap_or_default()
}

/// 1-minute candles of the last `n` saved sessions before `date`, oldest first (EMA view).
pub fn saved_bars_before(date: &str, n: usize) -> Vec<crate::Bar> {
    let prefix = format!("{}-", crate::idx().name.to_lowercase());
    let mut names: Vec<String> = std::fs::read_dir("replays")
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|f| f.strip_prefix(&prefix).and_then(|f| f.strip_suffix(".json")).is_some_and(|d| d < date))
        .collect();
    names.sort();
    names[names.len().saturating_sub(n)..]
        .iter()
        .filter_map(|f| serde_json::from_str::<Day>(&std::fs::read_to_string(format!("replays/{f}")).ok()?).ok())
        .flat_map(|d| d.spot.into_iter().map(|(t, o, h, l, c)| crate::Bar { t, o, h, l, c, ..Default::default() }))
        .collect()
}

/// A replay app for `date`, `secs` after the open (tests).
#[cfg(test)]
pub fn app_at(date: &str, secs: i64) -> (App, i64) {
    let day: Day = serde_json::from_str(&std::fs::read_to_string(format!("replays/nifty-{date}.json")).unwrap()).unwrap();
    let m = Model::new(day).unwrap();
    let t = m.open + secs;
    crate::set_clock(t * 1000, 0.0);
    let mut app = App::new("REPLAY", m.day.expiry.clone(), m.contracts(), m.spot(t as f64));
    app.fut = Some(m.fut_contract());
    app.sig.quiet = true;
    fill(&mut app, &m, t);
    app.spot = m.spot(t as f64);
    (app, m.open)
}

/// Jump the replay by `secs` (negative = back), or to the open with `secs == i64::MIN`.
/// Keeps the speed (or the pause). Your paper positions stay as they are.
pub fn seek(app: &mut App, secs: i64) -> Option<String> {
    let m = MODELS.lock().unwrap().get(crate::idx().name)?.clone();
    let speed = crate::clock_speed()?;
    let now = crate::now().timestamp();
    let t = if secs == i64::MIN { m.open } else { (now + secs).clamp(m.open, m.close - 1) };
    crate::set_clock(t * 1000, speed);
    fill(app, &m, t);
    let at = crate::now().format("%H:%M");
    let dir = if t < now { "⏪ back" } else { "⏩ forward" };
    Some(format!("REPLAY {dir} to {at} · {}× · , . ±5 min  {{ }} ±30 min  0 to 09:15  < > speed  space pause", speed))
}

/// The date being replayed for the current index.
pub fn replay_date() -> Option<String> {
    MODELS.lock().unwrap().get(crate::idx().name).map(|m| m.day.date.clone())
}

/// After a jump on one index: put this (other) index's screen at the same moment too.
pub fn refill_now(app: &mut App) {
    let Some(m) = MODELS.lock().unwrap().get(crate::idx().name).cloned() else { return };
    let t = crate::now().timestamp().clamp(m.open, m.close - 1);
    fill(app, &m, t);
}

thread_local! {
    static PAUSED_AT: std::cell::Cell<f64> = const { std::cell::Cell::new(DEFAULT_SPEED) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jumping_back_rewinds_the_chart_and_candles() {
        let Ok(text) = std::fs::read_to_string("replays/nifty-2026-12-11.json") else { return };
        let m = Model::new(serde_json::from_str(&text).unwrap()).unwrap();
        let mut app = App::new("REPLAY", m.day.expiry.clone(), m.contracts(), m.spot(m.open as f64));
        let (late, early) = (m.open + 4 * 3600, m.open + 3600);
        fill(&mut app, &m, late);
        let (n_late, bars_late) = (app.spot_hist.len(), app.fut_bars.len());
        fill(&mut app, &m, early);
        assert!(app.spot_hist.len() < n_late && app.fut_bars.len() < bars_late);
        assert!(app.spot_hist.back().unwrap().0 < early);
        assert!(app.fut_bars.iter().all(|b| b.t + 60 <= early));
        fill(&mut app, &m, late); // and forward again
        assert_eq!((app.spot_hist.len(), app.fut_bars.len()), (n_late, bars_late));
    }

    #[test]
    fn old_day_without_options_gets_a_modelled_chain() {
        let Ok(text) = std::fs::read_to_string("replays/nifty-2026-12-11.json") else { return };
        let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
        v["options"] = serde_json::json!([]);
        v["vix"] = serde_json::json!(11.0);
        let m = Model::new(serde_json::from_value(v).unwrap()).unwrap();
        assert!(m.day.options.len() >= 30, "{}", m.day.options.len());
        // the modelled 25900 CE near the close of Friday (spot ≈ 25,920, 2 trading days left)
        let ce = m.day.options.iter().find(|o| o.strike == 25_900.0 && o.is_call).unwrap();
        let p = m.option_price(ce, (m.close - 60) as f64);
        assert!(p > 60.0 && p < 250.0, "modelled ATM call {p}");
    }

    #[test]
    fn friday_file_replays_real_prices() {
        let Ok(text) = std::fs::read_to_string("replays/nifty-2026-12-11.json") else { return };
        let m = Model::new(serde_json::from_str(&text).unwrap()).unwrap();
        // spot follows the real minute candles
        assert!((m.spot(m.open as f64) - m.day.spot[0].1).abs() < 0.01);
        assert!((m.spot((m.close - 1) as f64) - m.day.spot.last().unwrap().4).abs() < 0.5);
        // option prices land close to the real 15-minute closes (same spot, same IV)
        for o in &m.day.options {
            for b in o.bars.iter().filter(|b| b.0 + 900 < m.close) {
                let p = m.option_price(o, (b.0 + 899) as f64);
                assert!((p - b.4).abs() < b.4 * 0.08 + 3.0, "{} at {}: model {p} vs real {}", o.symbol, b.0, b.4);
            }
        }
    }
}

/// Optimus on one saved day, as fast as the computer can go (feed every `step` seconds).
/// Returns the bot's trades and how many signals were shown.
/// One saved day with Optimus on: buying mode or SELL-ONLY, optionally one strategy only.
pub fn simulate_day_with(path: &str, step: i64, sell_only: bool, only: Option<&str>) -> Result<(Vec<crate::bot::BotTrade>, usize)> {
    let day: Day = serde_json::from_str(&std::fs::read_to_string(path).map_err(|e| anyhow!("{path}: {e}"))?)?;
    let m = Model::new(day)?;
    crate::set_clock(m.open * 1000, 0.0);
    let mut app = App::new("REPLAY", m.day.expiry.clone(), m.contracts(), m.spot(m.open as f64));
    app.fut = Some(m.fut_contract());
    app.sig.quiet = true;
    app.bot.on = true;
    app.bot.sell_only = sell_only;
    app.bot.only = only.map(|s| s.to_string());
    fill(&mut app, &m, m.open);
    let mut rng = StdRng::seed_from_u64(11);
    let mut last = m.open as f64;
    let mut t = m.open;
    while t <= m.close {
        crate::set_clock(t * 1000, 0.0);
        let rising = m.spot(t as f64) >= m.spot(last);
        last = t as f64;
        for ev in step_events(&m, t as f64, rising, &mut rng) {
            app.on_event(ev);
        }
        t += step;
    }
    Ok((app.bot.trades.clone(), app.sig.today.1 as usize))
}

/// Rough Zerodha charges for one options round trip (₹): brokerage, STT on the sell,
/// exchange + SEBI fees, GST, stamp duty.
pub fn charges(buy_value: f64, sell_value: f64) -> f64 {
    let brokerage = 40.0;
    let exchange = 0.000_355 * (buy_value + sell_value);
    brokerage + exchange + 0.18 * (brokerage + exchange) + 0.001_5 * sell_value + 0.000_03 * buy_value + 0.000_001 * (buy_value + sell_value)
}

/// Charges for a bot trade: one round trip, two when it had a hedge leg.
pub fn trade_charges(t: &crate::bot::BotTrade) -> f64 {
    let q = t.want as f64;
    let (buy, sell) = if t.short { (t.exit_px.max(0.0) * q, t.entry_px * q) } else { (t.entry_px * q, t.exit_px.max(0.0) * q) };
    let hedge = if t.hedge_token != 0 { charges(t.hedge_entry * q, t.hedge_exit.max(0.0) * q) } else { 0.0 };
    charges(buy, sell) + hedge
}

/// Strategy names inside "BUY CE 50 EMA + VWAP score 65".
fn strategies_of(signal: &str) -> Vec<String> {
    let body = signal.splitn(3, ' ').nth(2).unwrap_or("");
    let body = body.split(" score").next().unwrap_or("");
    body.split(" + ").map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect()
}

fn how_ended(reason: &str) -> String {
    let key = reason.split(':').next().unwrap_or("").split(" +").next().unwrap_or("").split(" from").next().unwrap_or("").trim().to_string();
    if key.starts_with("stop ") && key.ends_with(" hit") {
        "stop hit".into()
    } else if key.starts_with("premium stop") {
        "premium stop".into()
    } else {
        key
    }
}

/// `nifty-terminal optimus-test [N] [sell] [strategies]`:
///   Optimus over the last N saved days (default all); `sell` = SELL-ONLY mode (hedged credit
///   spreads); `strategies` = also run each strategy on its own. Writes reports/optimus-*.md.
pub fn optimus_test(args: &[String]) -> Result<()> {
    use std::fmt::Write as _;
    let inr = crate::ui::inr;
    let n: usize = args.iter().find_map(|a| a.parse().ok()).unwrap_or(usize::MAX);
    let sell = args.iter().any(|a| a == "sell");
    let per_strategy = args.iter().any(|a| a == "strategies");
    let prefix = format!("replays/{}-", crate::idx().name.to_lowercase());
    let mut files: Vec<String> = std::fs::read_dir("replays")?
        .flatten()
        .map(|e| e.path().to_string_lossy().to_string())
        .filter(|p| p.starts_with(&prefix) && p.ends_with(".json"))
        .collect();
    files.sort();
    let files: Vec<String> = files.iter().skip(files.len().saturating_sub(n)).cloned().collect();
    let mode = if sell { "SELL-ONLY (hedged credit spreads)" } else { "BUY options" };
    let mut md = String::new();
    let _ = writeln!(md, "# Autobot Optimus backtest · {} · {mode}\n", crate::idx().name);
    let _ = writeln!(md, "{} saved days · {} lots · paper fills on modelled prices · charges included\n", files.len(), crate::bot::Bot::new("REPLAY", chrono::NaiveDate::MIN).lots);

    // ── the full bot, every day ──
    let _ = std::fs::remove_dir_all("bot-replay");
    let (b0, s0) = (crate::bot::Bot::new("REPLAY", chrono::NaiveDate::MIN), crate::signals::Signals::default());
    let settings = format!("scoring {} · sizing {}", if s0.exp_score { "EXPONENTIAL" } else { "linear" }, b0.size_text());
    let _ = writeln!(md, "{settings}\n");
    println!("Autobot Optimus · {mode} · {} saved day(s) · {settings}\n", files.len());
    println!("{:<11} {:>7} {:>6} {:>5} {:>5} {:>12} {:>10} {:>12}", "day", "signals", "trades", "won", "lost", "bot P&L", "charges", "after costs");
    let _ = writeln!(md, "## Every day\n\n| day | expiry | signals | trades | won | lost | bot P&L | charges | after costs |\n|---|---|---:|---:|---:|---:|---:|---:|---:|");
    let (mut tp, mut tc, mut tt, mut tw, mut days_up) = (0.0, 0.0, 0, 0, 0);
    let mut reasons: std::collections::BTreeMap<String, (u32, f64)> = Default::default();
    let mut strat: std::collections::BTreeMap<String, (u32, u32, f64)> = Default::default();
    let mut expiry: std::collections::BTreeMap<String, (u32, f64, u32)> = Default::default();
    let mut detail = String::new();
    for f in &files {
        let exp = serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(f)?)?["expiry"].as_str().unwrap_or("").to_string();
        let (trades, signals) = simulate_day_with(f, 2, sell, None)?;
        let done: Vec<_> = trades.iter().filter(|t| t.entry_px > 0.0).collect();
        let pnl: f64 = done.iter().map(|t| t.pnl).sum();
        let cost: f64 = done.iter().map(|t| trade_charges(t)).sum();
        let won = done.iter().filter(|t| t.pnl > 0.0).count();
        let date = f.trim_start_matches(&prefix).trim_end_matches(".json").to_string();
        if !done.is_empty() {
            let _ = writeln!(detail, "\n### {date} · {} after costs\n\n| # | time | signal | option | entry | exit | ended | P&L |\n|---|---|---|---|---:|---:|---|---:|", inr(pnl - cost));
        }
        for t in &done {
            let e = reasons.entry(how_ended(&t.reason)).or_default();
            e.0 += 1;
            e.1 += t.pnl;
            for st in strategies_of(&t.signal) {
                let e = strat.entry(st).or_default();
                e.0 += 1;
                e.1 += (t.pnl > 0.0) as u32;
                e.2 += t.pnl - trade_charges(t);
            }
            let hhmm = chrono::DateTime::from_timestamp_millis(t.sent_at)
                .map(|d| d.with_timezone(&chrono::FixedOffset::east_opt(19_800).unwrap()).format("%H:%M").to_string())
                .unwrap_or_default();
            let opt = if t.short { format!("SELL {} / buy {}", t.symbol, t.hedge_symbol) } else { format!("BUY {}", t.symbol) };
            let _ = writeln!(detail, "| {} | {hhmm} | {} | {opt} | {:.2} | {:.2} | {} | {} |", t.id, t.signal, t.entry_px, t.exit_px, t.reason, inr(t.pnl));
        }
        let ex = expiry.entry(exp.clone()).or_default();
        ex.0 += 1;
        ex.1 += pnl - cost;
        ex.2 += (pnl - cost < 0.0) as u32;
        println!("{date:<11} {signals:>7} {:>6} {won:>5} {:>5} {:>12} {:>10} {:>12}", done.len(), done.len() - won, inr(pnl), inr(-cost), inr(pnl - cost));
        let _ = writeln!(md, "| {date} | {exp} | {signals} | {} | {won} | {} | {} | {} | {} |", done.len(), done.len() - won, inr(pnl), inr(-cost), inr(pnl - cost));
        tp += pnl;
        tc += cost;
        tt += done.len();
        tw += won;
        days_up += (pnl - cost > 0.0) as usize;
    }
    let total = format!(
        "TOTAL {tt} trades · won {:.0}% · bot P&L {} · charges ≈ {} · after costs {} · {days_up} of {} days green",
        tw as f64 * 100.0 / tt.max(1) as f64,
        inr(tp),
        inr(-tc),
        inr(tp - tc),
        files.len()
    );
    println!("\n{total}");
    let _ = writeln!(md, "\n**{total}**\n");

    let _ = writeln!(md, "## By strategy (inside the full bot)\n\n| strategy | trades | won | win % | after costs |\n|---|---:|---:|---:|---:|");
    println!("\nBy strategy (a confluence trade counts for each of its strategies):");
    for (k, (n, w, p)) in &strat {
        println!("   {k:<16} {n:>4} trades · won {:>3.0}% · {}", *w as f64 * 100.0 / (*n).max(1) as f64, inr(*p));
        let _ = writeln!(md, "| {k} | {n} | {w} | {:.0}% | {} |", *w as f64 * 100.0 / (*n).max(1) as f64, inr(*p));
    }
    let _ = writeln!(md, "\n## By expiry week\n\n| expiry | days | after costs | red days |\n|---|---:|---:|---:|");
    println!("\nBy expiry week:");
    let neg = expiry.values().filter(|e| e.1 < 0.0).count();
    for (k, (d, p, red)) in &expiry {
        println!("   {k:<11} {d} days · {} · {red} red day(s)", inr(*p));
        let _ = writeln!(md, "| {k} | {d} | {} | {red} |", inr(*p));
    }
    println!("   {neg} of {} expiry weeks lost money", expiry.len());
    let _ = writeln!(md, "\n{neg} of {} expiry weeks lost money.\n", expiry.len());
    let _ = writeln!(md, "## How trades ended\n\n| ended | trades | P&L |\n|---|---:|---:|");
    println!("\nHow trades ended:");
    for (k, (n, p)) in &reasons {
        println!("   {k:<34} {n:>4} · {}", inr(*p));
        let _ = writeln!(md, "| {k} | {n} | {} |", inr(*p));
    }

    // ── each strategy on its own ──
    if per_strategy {
        let _ = writeln!(md, "\n## Each strategy ALONE (bot only takes that strategy's signals)\n\n| strategy | trades | win % | after costs | green days |\n|---|---:|---:|---:|---:|");
        println!("\nEach strategy alone:");
        for st in crate::signals::STRATEGIES.iter().map(|s| s.name()) {
            let _ = std::fs::remove_dir_all("bot-replay");
            let (mut n, mut w, mut p, mut g) = (0, 0, 0.0, 0);
            for f in &files {
                let (trades, _) = simulate_day_with(f, 2, sell, Some(st))?;
                let done: Vec<_> = trades.iter().filter(|t| t.entry_px > 0.0).collect();
                let day: f64 = done.iter().map(|t| t.pnl - trade_charges(t)).sum();
                n += done.len();
                w += done.iter().filter(|t| t.pnl > 0.0).count();
                p += day;
                g += (day > 0.0) as usize;
            }
            println!("   {st:<16} {n:>4} trades · won {:>3.0}% · {} · {g} green days", w as f64 * 100.0 / n.max(1) as f64, inr(p));
            let _ = writeln!(md, "| {st} | {n} | {:.0}% | {} | {g} |", w as f64 * 100.0 / n.max(1) as f64, inr(p));
        }
    }
    let _ = writeln!(md, "\n## Every trade\n{detail}");
    let _ = writeln!(md, "\n---\nOption prices on most days are modelled (Black-Scholes at India VIX), fills at modelled bid/ask, the futures book is made up. Educational only, not investment advice.");
    std::fs::create_dir_all("reports")?;
    let out = format!("reports/optimus-{}{}.md", crate::idx().name.to_lowercase(), if sell { "-sell" } else { "" });
    std::fs::write(&out, md)?;
    println!("\nFull report with every trade: {out}");
    println!("Be careful with this number: modelled option prices, no slippage. Educational only, not investment advice.");
    Ok(())
}

#[cfg(test)]
mod render {
    use super::*;

    #[test]
    #[ignore] // cargo test --release payoff_screen -- --ignored --nocapture
    fn payoff_screen() {
        let day: Day = serde_json::from_str(&std::fs::read_to_string("replays/nifty-2026-12-11.json").unwrap()).unwrap();
        let m = Model::new(day).unwrap();
        crate::set_clock(m.open * 1000, 0.0);
        let mut app = App::new("REPLAY", m.day.expiry.clone(), m.contracts(), m.spot(m.open as f64));
        app.fut = Some(m.fut_contract());
        app.sig.quiet = true;
        fill(&mut app, &m, m.open);
        let mut rng = StdRng::seed_from_u64(11);
        let (mut t, mut last) = (m.open, m.open as f64);
        while t <= m.open + 3 * 3600 {
            crate::set_clock(t * 1000, 0.0);
            let rising = m.spot(t as f64) >= m.spot(last);
            last = t as f64;
            for ev in step_events(&m, t as f64, rising, &mut rng) {
                app.on_event(ev);
            }
            t += 5;
        }
        for which in [2u8, 3, 4, 5] {
            app.payoff_popup = Some(which);
            let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 42)).unwrap();
            term.draw(|f| crate::ui::draw(f, &app)).unwrap();
            let b = term.backend().buffer().clone();
            for y in 0..42 {
                let l: String = (0..160).map(|x| b[(x, y)].symbol().to_string()).collect();
                println!("{l}");
            }
        }
    }

    #[test]
    #[ignore] // reads replays/ from disk: cargo test --release restart_keeps_signals_identical -- --ignored --nocapture
    fn restart_keeps_signals_identical() {
        // A day run straight through vs. the same day "restarted" (from a snapshot, and with no
        // snapshot as a control). Every signal after the restart must be the same (time,
        // strategy, side, score). Score filter and daily cap off → many signals to compare.
        let mut files: Vec<String> = std::fs::read_dir("replays").unwrap().flatten().map(|e| e.path().to_string_lossy().to_string()).filter(|p| p.starts_with("replays/nifty-2026")).collect();
        files.sort();
        let (mut total, mut fresh_diff) = (0, 0);
        for f in files.iter().rev().take(4) {
            for hours in [1.5, 3.0, 4.5] {
                let (n, d) = restart_case(f, (hours * 3600.0) as i64);
                total += n;
                fresh_diff += d;
            }
        }
        println!("TOTAL signals compared after restarts: {total} · a restart WITHOUT the snapshot changed {fresh_diff}");
        assert!(total >= 10, "too few signals to compare");
    }

    /// (signals after the cut, how many differ when restarting with no snapshot)
    fn restart_case(file: &str, after_open: i64) -> (usize, usize) {
        let day: Day = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
        let m = Model::new(day).unwrap();
        let new_app = |t: i64| {
            crate::set_clock(t * 1000, 0.0);
            let mut a = App::new("REPLAY", m.day.expiry.clone(), m.contracts(), m.spot(t as f64));
            a.fut = Some(m.fut_contract());
            a.sig.quiet = true;
            a.sig.min_score = 0;
            a.sig.daily_cap = 0;
            a
        };
        let run = |app: &mut App, rng: &mut StdRng, from: i64, to: i64| {
            let (mut t, mut last) = (from, from as f64);
            while t < to {
                crate::set_clock(t * 1000, 0.0);
                let rising = m.spot(t as f64) >= m.spot(last);
                last = t as f64;
                for ev in step_events(&m, t as f64, rising, rng) {
                    app.on_event(ev);
                }
                t += 5;
            }
        };
        let close = m.open + 6 * 3600 + 900;
        let cut = m.open + after_open;
        let key = |a: &App| -> Vec<String> {
            let mut v: Vec<String> = a.sig.log.iter().filter(|s| s.at >= cut * 1000).map(|s| format!("{} {} {} {}", s.at / 1000 - m.open, s.strategy.name(), s.side(), s.score)).collect();
            v.sort();
            v
        };

        let mut straight = new_app(m.open);
        fill(&mut straight, &m, m.open);
        let mut rng = StdRng::seed_from_u64(7);
        run(&mut straight, &mut rng, m.open, close);

        let mut before = new_app(m.open);
        fill(&mut before, &m, m.open);
        let mut rng = StdRng::seed_from_u64(7);
        run(&mut before, &mut rng, m.open, cut);
        let text = serde_json::to_string(&before.take_snapshot(cut, false)).unwrap();
        // restart: what a live start has without the snapshot (Kite's candles, the saved OI at
        // open / option lows files), then the snapshot
        let mut after = new_app(cut);
        after.spot_bars = before.spot_bars.clone();
        after.oi_open = before.oi_open.clone();
        after.opt_lv = before.opt_lv.clone();
        // control: the same restart, no snapshot (Kite's candles come back, nothing else)
        let mut fresh = new_app(cut);
        fresh.spot_bars = before.spot_bars.clone();
        fresh.oi_open = before.oi_open.clone();
        fresh.opt_lv = before.opt_lv.clone();
        fresh.fut_bars = before.fut_bars.iter().map(|b| crate::Bar { buy: 0, sell: 0, ..*b }).collect();
        fresh.sig.rewind(cut * 1000);
        fresh.sig.log = before.sig.log.clone();
        let mut rng2 = rng.clone();
        after.apply_snapshot(serde_json::from_str(&text).unwrap());
        run(&mut after, &mut rng, cut, close);
        run(&mut fresh, &mut rng2, cut, close);

        let (a, b, c) = (key(&straight), key(&after), key(&fresh));
        let diff_fresh = a.iter().filter(|x| !c.contains(x)).count() + c.iter().filter(|x| !a.contains(x)).count();
        println!("{} cut +{:.1}h: signals after it {} · snapshot restart {} · no-snapshot restart {} ({} different)", &file[8..], after_open as f64 / 3600.0, a.len(), b.len(), c.len(), diff_fresh);
        for x in a.iter().filter(|x| !b.contains(x)) {
            println!("  only straight: {x}");
        }
        for x in b.iter().filter(|x| !a.contains(x)) {
            println!("  only restarted: {x}");
        }
        assert_eq!(a, b, "{file} cut {after_open}");
        (a.len(), diff_fresh)
    }

    #[test]
    #[ignore] // reads replays/ from disk: cargo test --release snapshot_of_a_full_day -- --ignored --nocapture
    fn snapshot_of_a_full_day() {
        // a whole replayed day → snapshot: how big, how slow, and does it load back and draw?
        let day: Day = serde_json::from_str(&std::fs::read_to_string("replays/nifty-2026-12-11.json").unwrap()).unwrap();
        let m = Model::new(day).unwrap();
        crate::set_clock(m.open * 1000, 0.0);
        let mut app = App::new("REPLAY", m.day.expiry.clone(), m.contracts(), m.spot(m.open as f64));
        app.fut = Some(m.fut_contract());
        app.sig.quiet = true;
        fill(&mut app, &m, m.open);
        let mut rng = StdRng::seed_from_u64(11);
        let (mut t, mut last) = (m.open, m.open as f64);
        while t <= m.open + 6 * 3600 + 900 {
            crate::set_clock(t * 1000, 0.0);
            let rising = m.spot(t as f64) >= m.spot(last);
            last = t as f64;
            for ev in step_events(&m, t as f64, rising, &mut rng) {
                app.on_event(ev);
            }
            t += 5;
        }
        let start = std::time::Instant::now();
        let snap = app.take_snapshot(t, false);
        let text = serde_json::to_string(&snap).unwrap();
        let took = start.elapsed();
        println!("snapshot {} KB in {:?} · spot {} ladder tokens {} book tokens {} bars {} vol {} sig {}", text.len() / 1024, took, snap.spot_hist.len(), snap.ladder.len(), snap.book_hist.len(), snap.fut_bars.len(), snap.vol_mins.len(), snap.sig.log.len());
        assert!(took.as_millis() < 200, "too slow for the UI thread: {took:?}");
        let back: crate::snapshot::Snapshot = serde_json::from_str(&text).unwrap();
        let mut b = App::new("REPLAY", m.day.expiry.clone(), m.contracts(), m.spot(t as f64));
        b.fut = Some(m.fut_contract());
        b.apply_snapshot(back);
        assert_eq!(b.fut_bars, app.fut_bars);
        let today = (t + 19_800).div_euclid(86_400);
        let want: std::collections::VecDeque<(i64, f64)> = app.spot_hist.iter().filter(|x| (x.0 + 19_800).div_euclid(86_400) == today).copied().collect();
        // (JSON floats may come back 1 ulp off: compare times exactly, prices to 1e-6)
        assert_eq!(b.spot_hist.len(), want.len(), "today's ticks come back (older days' are left out)");
        assert!(b.spot_hist.iter().zip(&want).all(|(x, y)| x.0 == y.0 && (x.1 - y.1).abs() < 1e-6));
        assert!(!want.is_empty());
        assert_eq!(b.sig.log.len(), app.sig.log.len());
        for v in [crate::View::Full, crate::View::Book, crate::View::Futures, crate::View::Volume, crate::View::Vwap, crate::View::Profile, crate::View::Cycle, crate::View::Dash, crate::View::Orb, crate::View::Ema, crate::View::Glance] {
            b.view = v;
            let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 42)).unwrap();
            term.draw(|f| crate::ui::draw(f, &b)).unwrap();
        }
    }

    /// ALL INDICES (M): replay the same day for every index that has it saved, then draw the
    /// unified screen. DAY=2026-12-11 AT=11:30 cargo test --release unified_screen -- --ignored --nocapture
    #[test]
    #[ignore]
    fn unified_screen() {
        let date = std::env::var("DAY").unwrap_or_else(|_| "2026-12-11".into());
        let at = std::env::var("AT").unwrap_or_else(|_| "11:30".into());
        let mut slots: Vec<(&'static crate::Index, App, Model)> = Vec::new();
        for ix in crate::ALL_INDICES {
            let path = format!("replays/{}-{date}.json", ix.name.to_lowercase());
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            crate::set_thread_index(ix);
            let m = Model::new(serde_json::from_str(&text).unwrap()).unwrap();
            crate::set_clock(m.open * 1000, 0.0);
            let mut app = App::new("REPLAY", m.day.expiry.clone(), m.contracts(), m.spot(m.open as f64));
            app.fut = Some(m.fut_contract());
            app.sig.quiet = true;
            app.lt_levels = crate::levels::levels(&crate::levels::load(), chrono::NaiveDate::parse_from_str(&date, "%Y-%m-%d").unwrap());
            fill(&mut app, &m, m.open);
            slots.push((ix, app, m));
        }
        assert!(slots.len() >= 2, "need at least two indices saved for {date}");
        let (h, mi): (i64, i64) = (at[..2].parse().unwrap(), at[3..].parse().unwrap());
        let end = slots[0].2.open + (h * 60 + mi - (9 * 60 + 15)) * 60;
        let mut rng = StdRng::seed_from_u64(11);
        let mut t = slots[0].2.open;
        let mut last = t as f64;
        while t <= end {
            crate::set_clock(t * 1000, 0.0);
            for (ix, app, m) in slots.iter_mut() {
                crate::set_thread_index(ix);
                let rising = m.spot(t as f64) >= m.spot(last);
                for ev in step_events(m, t as f64, rising, &mut rng) {
                    app.on_event(ev);
                }
            }
            last = t as f64;
            t += 5;
        }
        let rows: Vec<crate::unified::Row> = slots
            .iter()
            .map(|(ix, app, _)| {
                crate::set_thread_index(ix);
                app.unified_row()
            })
            .collect();
        for (w, hgt) in [(160u16, 42u16), (140, 40)] {
            let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, hgt)).unwrap();
            term.draw(|f| crate::unified::draw(f, &rows, "NIFTY", &[], "replay check")).unwrap();
            let b = term.backend().buffer().clone();
            for y in 0..hgt {
                let l: String = (0..w).map(|x| b[(x, y)].symbol().to_string()).collect();
                println!("{l}");
            }
        }
        for r in &rows {
            println!("{} spot {:.1} S {}/3 R {}/3 series {}", r.name, r.spot, r.sup.score(), r.res.score(), r.series.len());
            assert!(r.spot > 0.0 && !r.series.is_empty());
        }
        if std::env::var("JSON").is_ok() {
            let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 42)).unwrap();
            term.draw(|f| crate::unified::draw(f, &rows, "NIFTY", &[], "replay check")).unwrap();
            let b = term.backend().buffer().clone();
            let color = |c: ratatui::style::Color| match c {
                ratatui::style::Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
                other => format!("{other:?}"),
            };
            let mut rows_out = Vec::new();
            for y in 0..42u16 {
                let mut runs: Vec<(String, String, bool, String)> = Vec::new();
                for x in 0..160u16 {
                    let c = &b[(x, y)];
                    let (fg, bg, bold) = (color(c.fg), color(c.bg), c.modifier.contains(ratatui::style::Modifier::BOLD));
                    match runs.last_mut() {
                        Some(r) if r.0 == fg && r.1 == bg && r.2 == bold => r.3.push_str(c.symbol()),
                        _ => runs.push((fg, bg, bold, c.symbol().to_string())),
                    }
                }
                rows_out.push(runs);
            }
            std::fs::write(std::env::var("JSON").unwrap(), serde_json::to_string(&rows_out).unwrap()).unwrap();
        }
    }

    #[test]
    #[ignore] // reads replays/ from disk: cargo test --release day_range_screen -- --ignored --nocapture
    fn day_range_screen() {
        let day: Day = serde_json::from_str(&std::fs::read_to_string("replays/nifty-2026-12-11.json").unwrap()).unwrap();
        let m = Model::new(day).unwrap();
        crate::set_clock(m.open * 1000, 0.0);
        let mut app = App::new("REPLAY", m.day.expiry.clone(), m.contracts(), m.spot(m.open as f64));
        app.fut = Some(m.fut_contract());
        app.sig.quiet = true;
        fill(&mut app, &m, m.open);
        let mut rng = StdRng::seed_from_u64(11);
        let (mut t, mut last) = (m.open, m.open as f64);
        while t <= m.open + 2 * 3600 {
            crate::set_clock(t * 1000, 0.0);
            let rising = m.spot(t as f64) >= m.spot(last);
            last = t as f64;
            for ev in step_events(&m, t as f64, rising, &mut rng) {
                app.on_event(ev);
            }
            t += 5;
        }
        // WL: pretend the previous 4 sessions bottomed at 80% of today's low
        let toks: Vec<(u32, f64)> = app.rows.iter().flat_map(|r| [&r.ce, &r.pe]).flatten().filter_map(|c| app.day_range(&Some(c.clone())).map(|(lo, _)| (c.token, lo * 0.8))).collect();
        for (t, w) in toks {
            app.on_event(crate::Event::WeekLow(t, w));
        }
        app.range_view = true;
        for (w, h) in [(160u16, 42u16), (150, 42), (140, 40), (120, 40)] {
            let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
            term.draw(|f| crate::ui::draw(f, &app)).unwrap();
            let b = term.backend().buffer().clone();
            let (mut head, mut base) = (String::new(), String::new());
            for y in 0..h {
                let l: String = (0..w).map(|x| b[(x, y)].symbol().to_string()).collect();
                if w == 160 {
                    println!("{l}");
                }
                if l.contains("CE WL") {
                    head = l.clone();
                }
                if l.contains("OPTION BASE") {
                    base = l.clone();
                }
            }
            println!("{w}×{h}: {}\n        {}", head.trim_end(), base.trim_end());
            assert!(head.contains("CE WL") && head.contains("PE WL") && head.contains("CE LTP") && head.contains("STRIKE"), "{w}: range columns whole: {head}");
            if !base.is_empty() {
                assert_eq!(base.matches(" WL ").count(), 2, "{w}: CE and PE WL both fit: {base}");
            }
        }
        let atm = app.atm_index();
        let (lo, hi) = app.day_range(&app.rows[atm].ce).expect("range after 2 h of ticks");
        assert!(lo > 0.0 && hi >= lo);
    }

    #[test]
    #[ignore] // reads replays/ from disk: DAY=2026-12-18 cargo test --release vwap_screen -- --ignored --nocapture
    fn vwap_screen() {
        let date = std::env::var("DAY").unwrap_or_else(|_| "2026-12-18".into());
        let day: Day = serde_json::from_str(&std::fs::read_to_string(format!("replays/nifty-{date}.json")).unwrap()).unwrap();
        let m = Model::new(day).unwrap();
        crate::set_clock(m.open * 1000, 0.0);
        let mut app = App::new("REPLAY", m.day.expiry.clone(), m.contracts(), m.spot(m.open as f64));
        app.fut = Some(m.fut_contract());
        app.sig.quiet = true;
        fill(&mut app, &m, m.open);
        let mut rng = StdRng::seed_from_u64(11);
        let (mut t, mut last) = (m.open, m.open as f64);
        // UNTIL=HH:MM renders at that time (default 11:30)
        let until = std::env::var("UNTIL")
            .ok()
            .and_then(|s| chrono::NaiveTime::parse_from_str(&s, "%H:%M").ok())
            .map(|hm| m.open + (chrono::Timelike::hour(&hm) as i64 * 60 + chrono::Timelike::minute(&hm) as i64 - 555) * 60)
            .unwrap_or(m.open + 2 * 3600 + 900)
            .min(m.close - 60);
        while t <= until {
            crate::set_clock(t * 1000, 0.0);
            let rising = m.spot(t as f64) >= m.spot(last);
            last = t as f64;
            for ev in step_events(&m, t as f64, rising, &mut rng) {
                app.on_event(ev);
            }
            t += 5;
        }
        app.view = crate::View::Vwap;
        for (tf, (w, h)) in [(2usize, (160u16, 42u16)), (3, (200, 50)), (0, (140, 40))] {
            app.vw.tf = tf;
            let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
            term.draw(|f| crate::ui::draw(f, &app)).unwrap();
            let b = term.backend().buffer().clone();
            let mut all = String::new();
            for y in 0..h {
                let l: String = (0..w).map(|x| b[(x, y)].symbol().to_string()).collect();
                println!("{l}");
                all += &l;
            }
            assert!(all.contains("WHAT IT MEANS") && all.contains("EVERY TIMEFRAME") && all.contains("OPTIONS vs THEIR OWN VWAP"));
            assert!(all.contains("ZONE") || all.contains("chasing") || all.contains("RICH") || all.contains("against"), "option zones shown");
        }
        // the tour's VWAP step switches here and its box fits
        let step = crate::ui::TOUR.iter().position(|s| s.1.contains("VWAP VIEW")).unwrap();
        app.tour = Some(step);
        app.view = crate::ui::tour_view(step).unwrap();
        assert_eq!(app.view, crate::View::Vwap);
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 42)).unwrap();
        term.draw(|f| crate::ui::draw(f, &app)).unwrap();
        let b = term.backend().buffer().clone();
        let all: Vec<String> = (0..42).map(|y| (0..160).map(|x| b[(x, y)].symbol().to_string()).collect()).collect();
        for l in all.iter().filter(|l| l.contains("Numbers:") || l.contains("VWAP VIEW") || l.contains("at 10:00 called")) {
            println!("{l}");
        }
        assert!(all.iter().any(|l| l.contains("Numbers: nifty-terminal vwap-test")), "last line of the step is visible");
    }

    #[test]
    #[ignore] // reads replays/ from disk: cargo test --release zones_screen -- --ignored --nocapture
    fn zones_screen() {
        let day: Day = serde_json::from_str(&std::fs::read_to_string("replays/nifty-2026-12-11.json").unwrap()).unwrap();
        let m = Model::new(day).unwrap();
        crate::set_clock(m.open * 1000, 0.0);
        let mut app = App::new("REPLAY", m.day.expiry.clone(), m.contracts(), m.spot(m.open as f64));
        app.fut = Some(m.fut_contract());
        app.sig.quiet = true;
        fill(&mut app, &m, m.open);
        let mut rng = StdRng::seed_from_u64(11);
        let (mut t, mut last) = (m.open, m.open as f64);
        while t <= m.open + 4 * 3600 + 15 * 60 {
            crate::set_clock(t * 1000, 0.0);
            let rising = m.spot(t as f64) >= m.spot(last);
            last = t as f64;
            for ev in step_events(&m, t as f64, rising, &mut rng) {
                app.on_event(ev);
            }
            t += 5;
        }
        let w: u16 = std::env::var("W").ok().and_then(|v| v.parse().ok()).unwrap_or(160);
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, 50)).unwrap();
        term.draw(|f| crate::ui::draw(f, &app)).unwrap();
        let b = term.backend().buffer().clone();
        for y in 0..b.area.height.min(42) {
            let l: String = (0..b.area.width).map(|x| b[(x, y)].symbol().to_string()).collect();
            println!("{}", l.chars().take(112).collect::<String>());
        }
    }

    /// Every ZONE HOLD signal on every replay day with real option OI, for all indices, with
    /// the context at the moment it fired and what happened next (target or stop first, within
    /// 60 min). One tab-separated row per signal → OUT (default reports/zone-hold-study.tsv).
    /// `cargo test --release zone_hold_study -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn zone_hold_study() {
        use crate::signals::Strategy;
        use std::io::Write;
        let out = std::env::var("OUT").unwrap_or_else(|_| "reports/zone-hold-study.tsv".into());
        let mut f = std::fs::File::create(&out).unwrap();
        writeln!(f, "ix\tday\ttime\tside\tscore\tspot\tinvalid\ttarget\trisk_pts\treward_pts\tday_pct\tmove30_pts\ttrend15\tfut15\toi_chg_pct\tbounce_pts\toutcome\tmins\tmfe_pts\tmae_pts\tmove15_pts\tmove30after_pts").unwrap();
        for ix in crate::ALL_INDICES {
            crate::set_thread_index(ix);
            let mut files: Vec<String> = std::fs::read_dir("replays").unwrap().flatten()
                .map(|e| e.path().to_string_lossy().to_string())
                .filter(|p| p.starts_with(&format!("replays/{}-2026", ix.name.to_lowercase())))
                .collect();
            files.sort();
            for path in files {
                let day: Day = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
                if day.options.is_empty() {
                    continue; // modelled chain: no real OI, ZONE HOLD can't fire
                }
                let date = day.date.clone();
                let m = Model::new(day).unwrap();
                crate::set_clock(m.open * 1000, 0.0);
                let mut app = App::new("REPLAY", m.day.expiry.clone(), m.contracts(), m.spot(m.open as f64));
                app.fut = Some(m.fut_contract());
                app.sig.quiet = true;
                app.sig.min_score = 0;
                app.sig.daily_cap = 0;
                fill(&mut app, &m, m.open);
                let mut rng = StdRng::seed_from_u64(11);
                let (mut t, mut last) = (m.open, m.open as f64);
                let mut seen: Vec<i64> = Vec::new();
                let mut n = 0;
                while t <= m.close {
                    crate::set_clock(t * 1000, 0.0);
                    let rising = m.spot(t as f64) >= m.spot(last);
                    last = t as f64;
                    for ev in step_events(&m, t as f64, rising, &mut rng) {
                        app.on_event(ev);
                    }
                    let fresh: Vec<crate::signals::Signal> = app.sig.log.iter().chain(app.sig.shadow.iter())
                        .filter(|s| s.strategy == Strategy::ZoneHold && !seen.contains(&s.at))
                        .cloned().collect();
                    for s in fresh {
                        seen.push(s.at);
                        n += 1;
                        let at = s.at / 1000;
                        let dir = if s.buy_call { 1.0 } else { -1.0 };
                        let (_, _, trend, _) = crate::glance::bias(&crate::glance::votes_w(&app, 15));
                        let fut = app.fut_buildup(15).map(|(k, _, _)| format!("{k:?}")).unwrap_or("-".into());
                        let bounce = s.reasons.iter().find_map(|r| r.split("bounced ").nth(1)?.split_whitespace().next()?.parse::<f64>().ok());
                        let oi = s.reasons.iter().find_map(|r| r.split("in the zone ").nth(1)?.split('%').next()?.parse::<f64>().ok());
                        // walk forward up to 60 min: target or stop first?
                        let (mut outcome, mut mins, mut mfe, mut mae) = ("timeout", 60, 0.0f64, 0.0f64);
                        let mut u = at;
                        while u <= (at + 3600).min(m.close) {
                            let x = dir * (m.spot(u as f64) - s.spot);
                            mfe = mfe.max(x);
                            mae = mae.min(x);
                            let px = m.spot(u as f64);
                            if dir * (px - s.target) >= 0.0 { outcome = "target"; mins = (u - at) / 60; break; }
                            if dir * (px - s.invalid) <= 0.0 { outcome = "stop"; mins = (u - at) / 60; break; }
                            u += 1;
                        }
                        let later = |mins: i64| dir * (m.spot(((at + mins * 60).min(m.close)) as f64) - s.spot);
                        let ist = chrono::DateTime::from_timestamp_millis(s.at).unwrap() + chrono::Duration::minutes(330);
                        writeln!(f, "{}\t{date}\t{}\t{}\t{}\t{:.1}\t{:.1}\t{:.1}\t{:.1}\t{:.1}\t{:.2}\t{:.1}\t{trend}\t{fut}\t{}\t{}\t{outcome}\t{mins}\t{mfe:.1}\t{mae:.1}\t{:.1}\t{:.1}",
                            ix.name, ist.format("%H:%M"), s.side(), s.score, s.spot, s.invalid, s.target,
                            (s.spot - s.invalid).abs(), (s.target - s.spot).abs(),
                            (s.spot - m.day.prev_close) / m.day.prev_close * 100.0,
                            dir * (s.spot - m.spot(((at - 1800).max(m.open)) as f64)),
                            oi.map(|v| format!("{v:.1}")).unwrap_or("-".into()),
                            bounce.map(|v| format!("{v:.0}")).unwrap_or("-".into()),
                            later(15), later(30)).unwrap();
                    }
                    t += 2;
                }
                println!("{} {date}: {n} ZONE HOLD", ix.name);
            }
        }
        println!("→ {out}");
    }

    #[test]
    #[ignore] // cargo test --release zone_hold_days -- --ignored --nocapture
    fn zone_hold_days() {
        for d in ["2026-12-10", "2026-12-11"] {
            let day: Day = serde_json::from_str(&std::fs::read_to_string(format!("replays/nifty-{d}.json")).unwrap()).unwrap();
            let m = Model::new(day).unwrap();
            crate::set_clock(m.open * 1000, 0.0);
            let mut app = App::new("REPLAY", m.day.expiry.clone(), m.contracts(), m.spot(m.open as f64));
            app.fut = Some(m.fut_contract());
            app.sig.quiet = true;
            app.sig.min_score = 0;
            app.sig.daily_cap = 0;
            fill(&mut app, &m, m.open);
            let mut rng = StdRng::seed_from_u64(11);
            let (mut t, mut last) = (m.open, m.open as f64);
            while t <= m.close {
                crate::set_clock(t * 1000, 0.0);
                let rising = m.spot(t as f64) >= m.spot(last);
                last = t as f64;
                for ev in step_events(&m, t as f64, rising, &mut rng) {
                    app.on_event(ev);
                }
                t += 2;
            }
            println!("== {d}");
            for s in app.sig.log.iter().rev().filter(|s| s.strategy == crate::signals::Strategy::ZoneHold) {
                let at = chrono::DateTime::from_timestamp_millis(s.at).unwrap() + chrono::Duration::minutes(330);
                let later = |mins: i64| m.spot((s.at / 1000 + mins * 60) as f64);
                println!(
                    "{} {} score {} spot {:.0} → 15m {:+.0} 30m {:+.0} | {}",
                    at.format("%H:%M"),
                    s.side(),
                    s.score,
                    s.spot,
                    later(15) - s.spot,
                    later(30) - s.spot,
                    s.reasons.join(" · ")
                );
            }
        }
    }

    #[test]
    #[ignore]
    fn bot_day_scan() {
        let (trades, n) = simulate_day_with("replays/nifty-2026-12-11.json", 2, false, None).unwrap();
        println!("signals {n}");
        let ist = |ms: i64| (chrono::DateTime::from_timestamp_millis(ms).unwrap() + chrono::Duration::minutes(330)).format("%H:%M").to_string();
        for t in trades {
            println!("{} → {} {} {:?} pnl {:.0} | {}", ist(t.signal_at), if t.closed_at > 0 { ist(t.closed_at) } else { "-".into() }, t.symbol, t.state, t.pnl, t.reason);
        }
    }

    /// Frames for a short demo video: `FRAMES=dir cargo test --release video_frames -- --ignored`.
    /// Replays 11 Dec with Optimus on and flips views / popups on a script. Each frame is one
    /// JSON file of style runs per row, rendered to PNG by a script outside the repo.
    #[test]
    #[ignore]
    fn video_frames() {
        use crate::View;
        let dir = std::env::var("FRAMES").expect("FRAMES=dir");
        std::fs::create_dir_all(&dir).unwrap();
        let day: Day = serde_json::from_str(&std::fs::read_to_string("replays/nifty-2026-12-11.json").unwrap()).unwrap();
        let m = Model::new(day).unwrap();
        crate::set_clock(m.open * 1000, 0.0);
        let mut app = App::new("REPLAY", m.day.expiry.clone(), m.contracts(), m.spot(m.open as f64));
        app.fut = Some(m.fut_contract());
        app.sig.quiet = true;
        app.bot.on = true;
        fill(&mut app, &m, m.open);
        let mut rng = StdRng::seed_from_u64(11);
        let at = |h: i64, mi: i64| m.open + (h * 60 + mi - (9 * 60 + 15)) * 60;
        let (mut t, mut last) = (m.open, m.open as f64);
        let mut advance = |app: &mut App, t: &mut i64, to: i64| {
            while *t < to {
                crate::set_clock(*t * 1000, 0.0);
                let rising = m.spot(*t as f64) >= m.spot(last);
                last = *t as f64;
                for ev in step_events(&m, *t as f64, rising, &mut rng) {
                    app.on_event(ev);
                }
                *t += 2;
            }
        };
        advance(&mut app, &mut t, at(11, 20));
        let (w, h) = (160u16, 42u16);
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
        let mut n = 0;
        let mut captions: Vec<(usize, String)> = Vec::new();
        let color = |c: ratatui::style::Color| match c {
            ratatui::style::Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
            other => format!("{other:?}"),
        };
        // (until, market seconds per frame, view, greeks, popup, caption)
        #[derive(Clone, Copy)]
        enum Pop { None, Bot, Flow }
        let script: Vec<(i64, i64, View, bool, Pop, &str)> = vec![
            (at(11, 23), 4, View::Full, false, Pop::None, "Option chain with OI zones · S = support wall · R = resistance wall · ★ hot spots"),
            (at(11, 25), 4, View::Minimal, false, Pop::None, "v flips views · MINIMAL: chain + price ladder + chart"),
            (at(11, 27), 4, View::Book, false, Pop::None, "BOOK: order-book ladder, liquidity, positions"),
            (at(11, 29), 4, View::Futures, false, Pop::None, "FUTURES: candles, volume, volume profile, walls"),
            (at(11, 30) + 40, 4, View::Full, true, Pop::None, "g swaps OI for Greeks: Θ Δ IV per strike"),
            (at(11, 32), 1, View::Full, false, Pop::None, "Autobot Optimus takes a signal by itself · 10 lots · stop from the order book"),
            (at(11, 35), 4, View::Full, false, Pop::Bot, "T: what the bot bought, why, its stop and target"),
            (at(11, 38), 4, View::Full, false, Pop::Flow, "F: is this level real? volume, book, retests, long-term levels, OI writers"),
            (at(11, 50), 6, View::Full, false, Pop::None, "Bot books profit by itself · what you close stays closed"),
        ];
        for (until, step, view, greeks, pop, cap) in script {
            app.view = view;
            app.greeks_view = greeks;
            app.chain_offset.set(None);
            captions.push((n, cap.to_string()));
            while t < until {
                app.advice_popup = match pop {
                    Pop::None => None,
                    Pop::Bot => Some(app.bot_window()),
                    Pop::Flow => Some(crate::flow::details(&app)),
                };
                app.ladder_centre(); // the live loop does this before every draw
                term.draw(|f| crate::ui::draw(f, &app)).unwrap();
                let b = term.backend().buffer().clone();
                let mut rows = Vec::new();
                for y in 0..h {
                    let mut runs: Vec<(String, String, bool, String)> = Vec::new();
                    let mut skip = 0;
                    for x in 0..w {
                        let c = &b[(x, y)];
                        let sym = c.symbol().to_string();
                        if skip > 0 { skip -= 1; continue; }
                        let wide = if sym.chars().any(|ch| ch as u32 >= 0x1F000) { 2 } else { 1 };
                        if wide > 1 { skip = wide - 1; }
                        let (fg, bg, bold) = (color(c.fg), color(c.bg), c.modifier.contains(ratatui::style::Modifier::BOLD));
                        match runs.last_mut() {
                            Some(r) if r.0 == fg && r.1 == bg && r.2 == bold && wide <= 1 && !r.3.is_empty() => r.3.push_str(&sym),
                            _ => runs.push((fg, bg, bold, sym)),
                        }
                    }
                    rows.push(runs);
                }
                std::fs::write(format!("{dir}/{n:05}.json"), serde_json::to_string(&rows).unwrap()).unwrap();
                n += 1;
                let to = t + step;
                advance(&mut app, &mut t, to);
            }
        }
        // hold the last frame with the result
        captions.push((n, "Paper trading on a replay of NIFTY 11 Dec 2026 · educational only, not investment advice".into()));
        let pnl = app.bot_pnl();
        std::fs::write(format!("{dir}/captions.json"), serde_json::to_string(&(captions, n, pnl)).unwrap()).unwrap();
        println!("{n} frames, bot P&L {pnl:.0}");
        for tr in &app.bot.trades {
            println!("{} {:?} {:.0} {}", tr.symbol, tr.state, tr.pnl, tr.reason);
        }
        for sg in app.sig.log.iter().rev() {
            println!("sig {} {} {}", (sg.at / 1000 - m.open) / 60, sg.side(), sg.score);
        }
    }

    #[test]
    #[ignore] // DAY=2026-12-11 cargo test --release buildup_scan -- --ignored --nocapture
    fn buildup_scan() {
        let d = std::env::var("DAY").unwrap_or("2026-12-11".into());
        let day: Day = serde_json::from_str(&std::fs::read_to_string(format!("replays/nifty-{d}.json")).unwrap()).unwrap();
        let m = Model::new(day).unwrap();
        crate::set_clock(m.open * 1000, 0.0);
        let mut app = App::new("REPLAY", m.day.expiry.clone(), m.contracts(), m.spot(m.open as f64));
        app.fut = Some(m.fut_contract());
        app.sig.quiet = true;
        fill(&mut app, &m, m.open);
        let mut rng = StdRng::seed_from_u64(11);
        let (mut t, mut last) = (m.open, m.open as f64);
        while t <= m.close {
            crate::set_clock(t * 1000, 0.0);
            let rising = m.spot(t as f64) >= m.spot(last);
            last = t as f64;
            for ev in step_events(&m, t as f64, rising, &mut rng) {
                app.on_event(ev);
            }
            if (t - m.open) % 300 == 0 && std::env::var("OPT").is_ok() {
                let hm = (t - m.open) / 60 + 9 * 60 + 15;
                let f = |mm| app.fut_buildup(mm).map(|(k, dp, _)| format!("{}{dp:+.0}", &k.label()[..5])).unwrap_or("-".into());
                let mut o = String::new();
                let atm = app.rows.iter().enumerate().min_by(|a, b| (a.1.strike - app.spot).abs().total_cmp(&(b.1.strike - app.spot).abs())).map(|x| x.0).unwrap_or(0);
                for i in atm.saturating_sub(2)..(atm + 3).min(app.rows.len()) {
                    let r = &app.rows[i];
                    for (c, call) in [(&r.ce, true), (&r.pe, false)] {
                        if let Some((k, dp, _, doi)) = app.opt_buildup(c) {
                            o += &format!(" {:.0}{}:{}({:+.0}%,{:+.0}%)", r.strike, if call { "C" } else { "P" }, crate::buildup::option_label(k, call).0, dp * 100.0, doi * 100.0);
                        }
                    }
                }
                println!("{:02}:{:02} {:.0} 5m {} 15m {} 30m {} |{o}", hm / 60, hm % 60, app.spot, f(5), f(15), f(30));
                t += 2;
                continue;
            }
            if (t - m.open) % 300 == 0 {
                let hm = (t - m.open) / 60 + 9 * 60 + 15;
                let z = app.oi_zones();
                println!(
                    "{:02}:{:02} spot {:.0} fut {:?} S {:?} R {:?}",
                    hm / 60, hm % 60, app.spot,
                    app.fut_buildup(15).map(|(k, dp, doi)| format!("{} {dp:+.0} {:+.2}%", k.label(), doi * 100.0)),
                    z.support.map(|z| z.label()), z.resist.map(|z| z.label())
                );
            }
            t += 2;
        }
    }

    /// Frames for the narrated tour: `PLAN=plan.json FRAMES=dir cargo test --release tour_frames -- --ignored`.
    /// plan.json: [{id, day, at "HH:MM:SS", step (market s per frame), frames, view, popup, greeks, bot, allsig}]
    /// Writes dir/<id>/NNNNN.json (style runs per row, like video_frames).
    #[test]
    #[ignore]
    fn tour_frames() {
        use crate::View;
        let plan: Vec<serde_json::Value> = serde_json::from_str(&std::fs::read_to_string(std::env::var("PLAN").unwrap()).unwrap()).unwrap();
        let dir = std::env::var("FRAMES").unwrap();
        let only = std::env::var("ONLY").ok();
        let (w, h) = (160u16, 42u16);
        /// One frame → rows of style runs (fg, bg, bold, text).
        fn dump(b: &ratatui::buffer::Buffer, w: u16, h: u16, path: &str) {
            let color = |c: ratatui::style::Color| match c {
                ratatui::style::Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
                other => format!("{other:?}"),
            };
            let mut rows = Vec::new();
            for y in 0..h {
                let mut runs: Vec<(String, String, bool, String)> = Vec::new();
                let mut skip = 0;
                for x in 0..w {
                    let c = &b[(x, y)];
                    let sym = c.symbol().to_string();
                    if skip > 0 {
                        skip -= 1;
                        continue;
                    }
                    let wide = if sym.chars().any(|ch| ch as u32 >= 0x1F000) { 2 } else { 1 };
                    if wide > 1 {
                        skip = wide - 1;
                    }
                    let (fg, bg, bold) = (color(c.fg), color(c.bg), c.modifier.contains(ratatui::style::Modifier::BOLD));
                    match runs.last_mut() {
                        Some(r) if r.0 == fg && r.1 == bg && r.2 == bold && wide <= 1 && !r.3.is_empty() => r.3.push_str(&sym),
                        _ => runs.push((fg, bg, bold, sym)),
                    }
                }
                rows.push(runs);
            }
            std::fs::write(path, serde_json::to_string(&rows).unwrap()).unwrap();
        }
        for sc in plan {
            let id = sc["id"].as_str().unwrap().to_string();
            if only.as_ref().is_some_and(|o| !o.split(',').any(|x| x == id)) {
                continue;
            }
            let out = format!("{dir}/{id}");
            let _ = std::fs::remove_dir_all(&out);
            std::fs::create_dir_all(&out).unwrap();
            let at = sc["at"].as_str().unwrap();
            let hms: Vec<i64> = at.split(':').map(|x| x.parse().unwrap()).collect();
            let off = (hms[0] * 3600 + hms[1] * 60 + hms[2]) - (9 * 3600 + 15 * 60);
            let step = sc["step"].as_i64().unwrap_or(2);
            // view "All": the ALL INDICES screen (M), every index replayed side by side
            if sc["view"].as_str() == Some("All") {
                struct One {
                    ix: &'static crate::Index,
                    m: Model,
                    app: App,
                    t: i64,
                    last: f64,
                    rng: StdRng,
                }
                fn adv(s: &mut One, to: i64) {
                    crate::set_thread_index(s.ix);
                    while s.t < to && s.t <= s.m.close {
                        crate::set_clock(s.t * 1000, 0.0);
                        let rising = s.m.spot(s.t as f64) >= s.m.spot(s.last);
                        s.last = s.t as f64;
                        for ev in step_events(&s.m, s.t as f64, rising, &mut s.rng) {
                            s.app.on_event(ev);
                        }
                        s.t += 2;
                    }
                }
                let date = sc["day"].as_str().unwrap();
                let mut all: Vec<One> = Vec::new();
                for ix in crate::ALL_INDICES {
                    let Ok(txt) = std::fs::read_to_string(format!("replays/{}-{date}.json", ix.name.to_lowercase())) else { continue };
                    crate::set_thread_index(ix);
                    let m = Model::new(serde_json::from_str(&txt).unwrap()).unwrap();
                    crate::set_clock(m.open * 1000, 0.0);
                    let mut app = App::new("REPLAY", m.day.expiry.clone(), m.contracts(), m.spot(m.open as f64));
                    app.fut = Some(m.fut_contract());
                    app.sig.quiet = true;
                    fill(&mut app, &m, m.open);
                    let (t, last) = (m.open, m.open as f64);
                    let mut one = One { ix, m, app, t, last, rng: StdRng::seed_from_u64(11) };
                    let to = one.m.open + off;
                    adv(&mut one, to);
                    all.push(one);
                }
                let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
                for n in 0..sc["frames"].as_u64().unwrap() as usize {
                    let rows: Vec<crate::unified::Row> = all
                        .iter()
                        .map(|s| {
                            crate::set_thread_index(s.ix);
                            crate::set_clock(s.t * 1000, 0.0);
                            s.app.unified_row()
                        })
                        .collect();
                    crate::set_thread_index(&crate::NIFTY);
                    term.draw(|f| crate::unified::draw(f, &rows, "NIFTY", &[], "REPLAY · M or Esc to go back")).unwrap();
                    dump(term.backend().buffer(), w, h, &format!("{out}/{n:05}.json"));
                    for s in all.iter_mut() {
                        let to = s.t + step;
                        adv(s, to);
                    }
                }
                crate::set_thread_index(&crate::NIFTY);
                println!("{id}: done");
                continue;
            }
            let day: Day = serde_json::from_str(&std::fs::read_to_string(format!("replays/nifty-{}.json", sc["day"].as_str().unwrap())).unwrap()).unwrap();
            let m = Model::new(day).unwrap();
            let _ = std::fs::remove_dir_all("bot-replay");
            crate::set_clock(m.open * 1000, 0.0);
            let mut app = App::new("REPLAY", m.day.expiry.clone(), m.contracts(), m.spot(m.open as f64));
            app.fut = Some(m.fut_contract());
            app.sig.quiet = true;
            app.bot.on = sc["bot"].as_bool().unwrap_or(false);
            if sc["allsig"].as_bool().unwrap_or(false) {
                app.sig.min_score = 0;
            }
            fill(&mut app, &m, m.open);
            let mut rng = StdRng::seed_from_u64(11);
            let start = m.open + off;
            let (mut t, mut last) = (m.open, m.open as f64);
            let mut advance = |app: &mut App, t: &mut i64, to: i64| {
                while *t < to && *t <= m.close {
                    crate::set_clock(*t * 1000, 0.0);
                    let rising = m.spot(*t as f64) >= m.spot(last);
                    last = *t as f64;
                    for ev in step_events(&m, *t as f64, rising, &mut rng) {
                        app.on_event(ev);
                    }
                    *t += 2;
                }
            };
            advance(&mut app, &mut t, start);
            app.view = match sc["view"].as_str().unwrap_or("Full") {
                "Minimal" => View::Minimal,
                "Book" => View::Book,
                "Futures" => View::Futures,
                "Glance" => View::Glance,
                "Volume" => View::Volume,
                "Vwap" => View::Vwap,
                "Profile" => View::Profile,
                "Cycle" => View::Cycle,
                "Dash" => View::Dash,
                "Orb" => View::Orb,
                "Ema" => View::Ema,
                _ => View::Full,
            };
            app.greeks_view = sc["greeks"].as_bool().unwrap_or(false);
            if let Some(sel) = sc["sel"].as_array() {
                let k = sel[0].as_f64().unwrap();
                if let Some(i) = app.rows.iter().position(|r| (r.strike - k).abs() < 0.5) {
                    app.sel = i;
                    app.sel_call = sel[1].as_str() == Some("CE");
                }
            }
            app.sig.dismissed = false;
            app.chain_offset.set(None);
            // VWAP view candle size: index into 1/3/5/15/30 min
            if let Some(tf) = sc["tf"].as_u64() {
                app.vw.tf = tf as usize;
            }
            // PROFILE view: the 5-day composite
            app.pf.composite = sc["composite"].as_bool().unwrap_or(false);
            // FUTURES view candle size: index into 1/3/5/15 min
            if let Some(t) = sc["ftf"].as_u64() {
                app.fut_tf = t as usize;
            }
            let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
            for n in 0..sc["frames"].as_u64().unwrap() as usize {
                match sc["popup"].as_str() {
                    Some("bot") => app.advice_popup = Some(app.bot_window()),
                    Some("flow") => app.advice_popup = Some(crate::flow::details(&app)),
                    Some("signals") => app.sig.popup = true,
                    _ => {}
                }
                app.ladder_centre();
                term.draw(|f| crate::ui::draw(f, &app)).unwrap();
                dump(term.backend().buffer(), w, h, &format!("{out}/{n:05}.json"));
                let to = t + step;
                advance(&mut app, &mut t, to);
            }
            println!("{id}: done");
        }
    }
}

/// Did the OI zones and the long-term levels hold? Replays every saved day:
/// `cargo test --release zone_validate -- --ignored --nocapture` → reports/zone-validation-nifty.md
#[cfg(test)]
mod zone_check {
    use super::Day;
    use crate::zones::{zones, StrikeOi};

    const AT_MIN: i64 = 45; // zones read at 10:00 (45 min after the open)
    const NEAR: f64 = 15.0; // "tested" = came within 15 pts of the zone edge
    const THROUGH: f64 = 15.0; // "broke" = a 1-minute close 15 pts beyond the far edge

    struct Out { tested: bool, held: bool, when: String, bounce: f64, gap: f64 }

    fn ist(t: i64) -> String {
        (chrono::DateTime::from_timestamp(t, 0).unwrap() + chrono::Duration::minutes(330)).format("%H:%M").to_string()
    }

    /// support=true: price must come DOWN into [lo, hi] and not close below lo − THROUGH.
    fn check(bars: &[(i64, f64, f64, f64, f64)], lo: f64, hi: f64, support: bool) -> Out {
        let hit = bars.iter().position(|b| if support { b.3 <= hi + NEAR } else { b.2 >= lo - NEAR });
        let Some(i) = hit else {
            let last = bars.last().map(|b| b.4).unwrap_or(0.0);
            return Out { tested: false, held: true, when: "-".into(), bounce: 0.0, gap: if support { last - hi } else { lo - last } };
        };
        let broke = bars[i..].iter().find(|b| if support { b.4 < lo - THROUGH } else { b.4 > hi + THROUGH });
        let after = &bars[i..(i + 31).min(bars.len())];
        let bounce = if support {
            after.iter().map(|b| b.2).fold(f64::MIN, f64::max) - bars[i].3.min(hi)
        } else {
            bars[i].2.max(lo) - after.iter().map(|b| b.3).fold(f64::MAX, f64::min)
        };
        match broke {
            Some(b) => Out { tested: true, held: false, when: format!("{} → broke {}", ist(bars[i].0), ist(b.0)), bounce, gap: 0.0 },
            None => Out { tested: true, held: true, when: ist(bars[i].0), bounce, gap: 0.0 },
        }
    }

    #[test]
    #[ignore]
    fn zone_validate() {
        let daily = crate::levels::load();
        let mut files: Vec<_> = std::fs::read_dir("replays").unwrap().filter_map(|e| e.ok())
            .map(|e| e.path()).filter(|p| p.file_name().is_some_and(|f| f.to_string_lossy().starts_with("nifty-"))).collect();
        files.sort();
        let mut md = String::from("# Did the zones hold? NIFTY replay check\n\n\
Zones are read at **10:00** from the option chain's OI, exactly like the ZONES line under the chain.\n\
- **tested** = spot came within 15 pts of the zone. **held** = no 1-minute close more than 15 pts through the far side for the rest of the day.\n\
- **bounce** = best move away from the zone in the 30 minutes after the first test.\n\
- Levels (W/M/SW/Y/52W) inside the day's range: **held** = price touched it (±0.08%) and did not close 0.15% through it within 30 min.\n\n\
| day | S zone (OI) | S result | bounce | R zone (OI) | R result | bounce | levels touched: held / broke |\n|---|---|---|---|---|---|---|---|\n");
        let (mut s_t, mut s_h, mut r_t, mut r_h, mut nooi) = (0, 0, 0, 0, 0);
        let (mut lv_h, mut lv_b) = (std::collections::BTreeMap::<String, (u32, u32)>::new(), 0);
        let mut bounces: Vec<f64> = Vec::new();
        for f in files {
            let Ok(day) = serde_json::from_str::<Day>(&std::fs::read_to_string(&f).unwrap()) else { continue };
            let Some(open) = day.spot.first().map(|b| b.0) else { continue };
            let at = open + AT_MIN * 60;
            let oi_at = |bars: &[(i64, f64, f64, f64, f64, u64, u64)], t: i64| {
                bars.iter().filter(|b| b.0 <= t).last().map(|b| b.6 as f64).unwrap_or(0.0)
            };
            let mut rows: Vec<StrikeOi> = Vec::new();
            for o in &day.options {
                let i = rows.iter().position(|r| r.strike == o.strike).unwrap_or_else(|| {
                    rows.push(StrikeOi { strike: o.strike, ce: 0.0, pe: 0.0, ce_chg: 0.0, pe_chg: 0.0 });
                    rows.len() - 1
                });
                let now = oi_at(&o.bars, at);
                let first = o.bars.first().map(|b| b.6 as f64).unwrap_or(0.0);
                if o.is_call { rows[i].ce = now; rows[i].ce_chg = now - first; } else { rows[i].pe = now; rows[i].pe_chg = now - first; }
            }
            let spot_at = day.spot.iter().filter(|b| b.0 <= at).last().map(|b| b.4).unwrap_or(0.0);
            let rest: Vec<_> = day.spot.iter().copied().filter(|b| b.0 > at).collect();
            let z = zones(&rows, spot_at);
            let cr = |x: f64| format!("{:.2}Cr", x / 1e7);
            let fmt = |o: &Out| if !o.tested { format!("not reached ({:.0} pts away)", o.gap) } else if o.held { format!("✓ held · tested {}", o.when) } else { format!("✗ {}", o.when) };
            let (mut sc, mut sres, mut sb, mut rc, mut rres, mut rb) = ("-".to_string(), "no OI".to_string(), "".to_string(), "-".to_string(), "no OI".to_string(), "".to_string());
            if z.max_total <= 0.0 { nooi += 1; }
            if let Some(s) = z.support.as_ref().filter(|_| z.max_total > 0.0) {
                let o = check(&rest, s.lo, s.hi, true);
                sc = format!("{} ({})", s.label(), cr(s.oi)); sres = fmt(&o);
                if o.tested { s_t += 1; if o.held { s_h += 1; bounces.push(o.bounce); } sb = format!("{:+.0}", o.bounce); }
            }
            if let Some(r) = z.resist.as_ref().filter(|_| z.max_total > 0.0) {
                let o = check(&rest, r.lo, r.hi, false);
                rc = format!("{} ({})", r.label(), cr(r.oi)); rres = fmt(&o);
                if o.tested { r_t += 1; if o.held { r_h += 1; bounces.push(o.bounce); } rb = format!("{:+.0}", o.bounce); }
            }
            // long-term levels
            let date = chrono::NaiveDate::parse_from_str(&day.date, "%Y-%m-%d").unwrap();
            let lv = crate::levels::levels(&daily, date);
            let (dh, dl) = day.spot.iter().fold((f64::MIN, f64::MAX), |a, b| (a.0.max(b.2), a.1.min(b.3)));
            let mut parts = Vec::new();
            for l in lv.iter().filter(|l| l.price <= dh && l.price >= dl) {
                let p = l.price;
                let Some(i) = day.spot.iter().position(|b| b.3 <= p * 1.0008 && b.2 >= p * 0.9992) else { continue };
                if i == 0 { continue; }
                let from_above = day.spot[i - 1].4 > p;
                let win = &day.spot[i..(i + 31).min(day.spot.len())];
                let broke = win.iter().any(|b| if from_above { b.4 < p * 0.9985 } else { b.4 > p * 1.0015 });
                let e = lv_h.entry(l.tf.to_string()).or_insert((0, 0));
                if broke { e.1 += 1; lv_b += 1; } else { e.0 += 1; }
                parts.push(format!("{}{} {:.0}", if broke { "✗" } else { "✓" }, l.tf, p));
            }
            // control: fake levels 0.4% / 0.7% away from each real one, same test
            for l in lv.iter() {
                for k in [0.996, 1.004, 0.993, 1.007] {
                    let p = l.price * k;
                    if p > dh || p < dl || lv.iter().any(|x| (x.price - p).abs() / p < 0.002) { continue; }
                    let Some(i) = day.spot.iter().position(|b| b.3 <= p * 1.0008 && b.2 >= p * 0.9992) else { continue };
                    if i == 0 { continue; }
                    let from_above = day.spot[i - 1].4 > p;
                    let win = &day.spot[i..(i + 31).min(day.spot.len())];
                    let broke = win.iter().any(|b| if from_above { b.4 < p * 0.9985 } else { b.4 > p * 1.0015 });
                    let e = lv_h.entry("~random".to_string()).or_insert((0, 0));
                    if broke { e.1 += 1; } else { e.0 += 1; }
                }
            }
            md += &format!("| {} | {} | {} | {} | {} | {} | {} | {} |\n", day.date, sc, sres, sb, rc, rres, rb, parts.join(" · "));
        }
        let pct = |a: u32, b: u32| if b == 0 { 0.0 } else { 100.0 * a as f64 / b as f64 };
        bounces.sort_by(|a, b| a.total_cmp(b));
        let med = bounces.get(bounces.len() / 2).copied().unwrap_or(0.0);
        let mut sum = format!("\n## Totals\n\n- Support zone tested on {s_t} days, held on {s_h} ({:.0}%).\n- Resistance zone tested on {r_t} days, held on {r_h} ({:.0}%).\n- Median bounce after a held test: {med:.0} pts in 30 min.\n- Days with no real OI (modelled chain, zones skipped): {nooi}.\n- Long-term levels touched inside the day:\n", pct(s_h, s_t), pct(r_h, r_t));
        for (tf, (h, b)) in &lv_h {
            sum += &format!("  - {tf}: held {h}, broke {b} ({:.0}% held)\n", pct(*h, h + b));
        }
        let _ = lv_b;
        sum += "\nEducational only, not investment advice.\n";
        md += &sum;
        std::fs::create_dir_all("reports").unwrap();
        std::fs::write("reports/zone-validation-nifty.md", &md).unwrap();
        println!("{sum}");
    }
}

/// Is the GLANCE summary worth following? Replays every saved day; once a minute from 09:30 it
/// records, for EACH time window (2m · 5m · 15m · 30m · 1h), what GLANCE said (label, strength,
/// PLAN) and what NIFTY did over the next window and the next two windows. Also "trade only the
/// label" rules per window. `cargo test --release glance_validate -- --ignored --nocapture`
///   → reports/glance-backtest-nifty.md + reports/glance-stats.json (read by the dashboard)
#[cfg(test)]
mod glance_check {
    use super::*;
    use crate::glance::{win_label, WINDOWS};
    use std::collections::BTreeMap;

    #[derive(Default, Clone)]
    struct Bucket {
        dir: i32,
        n: u32,
        s1: f64,
        s2: f64,
        hit: u32,
        up: u32,
        down: u32,
    }
    impl Bucket {
        fn add(&mut self, f1: f64, f2: f64, big: f64) {
            self.n += 1;
            self.s1 += f1;
            self.s2 += f2;
            let want = if self.dir == 0 { 1.0 } else { self.dir as f64 };
            self.hit += (f1 * want > 0.0) as u32;
            self.up += (f2 >= big) as u32;
            self.down += (f2 <= -big) as u32;
        }
        fn json(&self, big: f64) -> serde_json::Value {
            let n = self.n.max(1) as f64;
            serde_json::json!({"n": self.n, "dir": self.dir, "avg1": self.s1 / n, "avg2": self.s2 / n, "hit": self.hit as f64 / n, "up": self.up as f64 / n, "down": self.down as f64 / n, "big": big})
        }
        fn row(&self, name: &str) -> String {
            let n = self.n.max(1) as f64;
            format!(
                "| {name} | {} | {:+.1} | {:+.1} | {:.0}% {} | {:.0}% | {:.0}% |",
                self.n,
                self.s1 / n,
                self.s2 / n,
                100.0 * self.hit as f64 / n,
                if self.dir == 0 { "(up)" } else { "" },
                100.0 * self.up as f64 / n,
                100.0 * self.down as f64 / n
            )
        }
    }

    #[derive(Default, Clone, serde::Serialize)]
    struct Rule {
        trades: u32,
        wins: u32,
        pts: f64,
        worst_day: f64,
        red_days: u32,
        days: u32,
    }

    const COST: f64 = 3.0; // index pts per round trip: option spread + charges + slippage at Δ≈0.5

    fn label_dir(l: &str) -> i32 {
        if l.contains("UP") { 1 } else if l.contains("DOWN") { -1 } else { 0 }
    }
    fn plan_dir(c: u8) -> i32 {
        match c {
            3 | 5 => 1,
            4 | 6 => -1,
            _ => 0,
        }
    }
    fn plan_name(c: u8) -> &'static str {
        match c {
            1 => "1 trend DOWN into support (wait)",
            2 => "2 trend UP into resistance (wait)",
            3 => "3 buyers at support",
            4 => "4 sellers at resistance",
            5 => "5 up-trend in open space",
            6 => "6 down-trend in open space",
            _ => "0 no clear side",
        }
    }

    #[test]
    #[ignore]
    fn glance_validate() {
        let mut files: Vec<_> = std::fs::read_dir("replays").unwrap().filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.file_name().is_some_and(|f| f.to_string_lossy().starts_with("nifty-"))).collect();
        files.sort();
        // per window: labels, plans, rules
        let mut labels: BTreeMap<i64, BTreeMap<String, Bucket>> = BTreeMap::new();
        let mut plans: BTreeMap<i64, BTreeMap<u8, Bucket>> = BTreeMap::new();
        let mut rules: BTreeMap<(i64, u8), Rule> = BTreeMap::new();
        let mut day_lines = Vec::new();
        let mut ndays = 0;
        let mut last_day = String::new();
        for f in files {
            let Ok(day) = serde_json::from_str::<Day>(&std::fs::read_to_string(&f).unwrap()) else { continue };
            let date = day.date.clone();
            let Ok(m) = Model::new(day) else { continue };
            ndays += 1;
            last_day = date.clone();
            crate::set_clock(m.open * 1000, 0.0);
            let mut app = App::new("REPLAY", m.day.expiry.clone(), m.contracts(), m.spot(m.open as f64));
            app.fut = Some(m.fut_contract());
            app.sig.quiet = true;
            fill(&mut app, &m, m.open);
            let mut rng = StdRng::seed_from_u64(11);
            let (mut t, mut last) = (m.open, m.open as f64);
            // per window: (t, spot, label, strength, plan)
            let mut snaps: BTreeMap<i64, Vec<(i64, f64, String, i32, u8)>> = BTreeMap::new();
            let mut next_min = m.open + 15 * 60; // from 09:30
            while t <= m.close {
                crate::set_clock(t * 1000, 0.0);
                let rising = m.spot(t as f64) >= m.spot(last);
                last = t as f64;
                for ev in step_events(&m, t as f64, rising, &mut rng) {
                    app.on_event(ev);
                }
                if t >= next_min {
                    next_min += 60;
                    for w in WINDOWS {
                        if t > m.close - 2 * w * 60 {
                            continue;
                        }
                        let v = crate::glance::votes_w(&app, w);
                        let (word, _, st, _) = crate::glance::bias(&v);
                        let (code, _) = crate::glance::plan(&app, st);
                        let label = word.split_whitespace().filter(|x| x.chars().any(|c| c.is_alphabetic())).collect::<Vec<_>>().join(" ");
                        snaps.entry(w).or_default().push((t, app.spot, label, st, code));
                    }
                }
                t += 2;
            }
            let mut cells = Vec::new();
            for w in WINDOWS {
                let big = crate::pts(10.0) * (w as f64 / 15.0).sqrt();
                let sn = snaps.remove(&w).unwrap_or_default();
                for (t0, spot, label, _, code) in &sn {
                    let (f1, f2) = (m.spot((t0 + w * 60) as f64) - spot, m.spot((t0 + 2 * w * 60) as f64) - spot);
                    let b = labels.entry(w).or_default().entry(label.clone()).or_insert_with(|| Bucket { dir: label_dir(label), ..Default::default() });
                    b.add(f1, f2, big);
                    let b = plans.entry(w).or_default().entry(*code).or_insert_with(|| Bucket { dir: plan_dir(*code), ..Default::default() });
                    b.add(f1, f2, big);
                }
                // rules: enter when the label switches on; exit when it weakens below half,
                // flips, after 2 windows, or at the last snapshot
                for th in [3, 7] {
                    let r = rules.entry((w, th as u8)).or_default();
                    let mut pos: Option<(i64, f64, i32)> = None;
                    let mut pnl = 0.0;
                    for (i, (t0, spot, _, st, _)) in sn.iter().enumerate() {
                        if let Some((te, pe, d)) = pos {
                            if st * d < (th + 1) / 2 || t0 - te >= 2 * w * 60 || i == sn.len() - 1 {
                                let p = (spot - pe) * d as f64 - COST;
                                r.trades += 1;
                                r.wins += (p > 0.0) as u32;
                                r.pts += p;
                                pnl += p;
                                pos = None;
                            }
                        }
                        if pos.is_none() && st.abs() >= th && i + 1 < sn.len() {
                            let prev = if i > 0 { sn[i - 1].3 } else { 0 };
                            if prev.abs() < th || prev.signum() != st.signum() {
                                pos = Some((*t0, *spot, st.signum()));
                            }
                        }
                    }
                    r.days += 1;
                    r.red_days += (pnl < 0.0) as u32;
                    r.worst_day = r.worst_day.min(pnl);
                    if th == 3 {
                        cells.push(format!("{pnl:+.0}"));
                    }
                }
            }
            day_lines.push(format!("| {date} | {} |", cells.join(" | ")));
            println!("{date} done");
        }
        let mut md = format!(
            "# Is the GLANCE summary worth following? NIFTY replay check, {ndays} days (last {last_day})\n\n\
             Once a minute from 09:30 on every saved day, for every time window: what GLANCE said, and how far NIFTY\n\
             moved over the next window (w) and the next two windows (2w), in index points. 'went its way' = share of\n\
             times the next-w move was in the label's direction (for SIDEWAYS / no-side rows: share that went up).\n\
             big = a move of 10 pts × √(w/15) or more over 2w.\n\n"
        );
        let mut stats = serde_json::Map::new();
        for w in WINDOWS {
            let big = crate::pts(10.0) * (w as f64 / 15.0).sqrt();
            let wl = win_label(w);
            md += &format!("## Window {wl}\n\n### By direction label\n\n| label | n | avg next {wl} | avg next 2×{wl} | went its way | big up | big down |\n|---|---|---|---|---|---|---|\n");
            let mut lj = serde_json::Map::new();
            for (k, b) in labels.get(&w).into_iter().flatten() {
                md += &(b.row(k) + "\n");
                lj.insert(k.clone(), b.json(big));
            }
            md += &format!("\n### By PLAN\n\n| plan | n | avg next {wl} | avg next 2×{wl} | went its way | big up | big down |\n|---|---|---|---|---|---|---|\n");
            let mut pj = serde_json::Map::new();
            for (k, b) in plans.get(&w).into_iter().flatten() {
                md += &(b.row(plan_name(*k)) + "\n");
                pj.insert(k.to_string(), b.json(big));
            }
            md += &format!("\n### Trading ONLY the label ({COST} pts cost per trade, hold ≤ 2×{wl})\n\n| rule | trades | won | total pts | avg pts | red days | worst day |\n|---|---|---|---|---|---|---|\n");
            let mut rj = serde_json::Map::new();
            for th in [3u8, 7] {
                if let Some(r) = rules.get(&(w, th)) {
                    let name = if th == 3 { "follow UP / DOWN (|s| ≥ 3)" } else { "follow STRONG only (|s| ≥ 7)" };
                    md += &format!("| {name} | {} | {:.0}% | {:+.0} | {:+.1} | {}/{} | {:+.0} |\n", r.trades, 100.0 * r.wins as f64 / r.trades.max(1) as f64, r.pts, r.pts / r.trades.max(1) as f64, r.red_days, r.days, r.worst_day);
                    rj.insert(th.to_string(), serde_json::to_value(r).unwrap());
                }
            }
            md += "\n";
            stats.insert(w.to_string(), serde_json::json!({"labels": lj, "plans": pj, "rules": rj}));
        }
        md += &format!("## Per day: 'follow UP / DOWN' rule, pts per window\n\n| day | {} |\n|---|{}\n", WINDOWS.iter().map(|w| win_label(*w)).collect::<Vec<_>>().join(" | "), "---|".repeat(WINDOWS.len()));
        md += &day_lines.join("\n");
        md += "\n\nMost saved days have MODELLED option prices and OI (Kite drops expired options), so the PCR and price+OI votes are only real on the last few days; the trend, VWAP and EMA votes use real NIFTY / future candles. Educational only, not investment advice.\n";
        std::fs::create_dir_all("reports").unwrap();
        std::fs::write("reports/glance-backtest-nifty.md", &md).unwrap();
        let out = serde_json::json!({"days": ndays, "last_day": last_day, "windows": stats});
        std::fs::write("reports/glance-stats.json", serde_json::to_string_pretty(&out).unwrap()).unwrap();
        println!("{md}");
    }
}

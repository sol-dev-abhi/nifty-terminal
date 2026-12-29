//! Snapshots: in LIVE mode the app saves what it has built up today to
//! `snapshots/<index>-<YYYY-MM-DD>.json` every 30 s and when you quit, so a restart (or a
//! crash) picks up from the last checkpoint instead of starting empty.
//!
//! Saved: the price chart's ticks, ladder + order-book memory (✓ held / ✗ pulled / ◷ old),
//! futures candles with their buy / sell split, volume at price, futures OI trend, book
//! pressure, VOLUME-view minutes, the one-minute market snaps, signals fired today (and their
//! cool-downs), the last level alert, and where you were on screen (view, strike, CE/PE,
//! chain mode, chart window…). Not saved: lots (an order size should never come back by
//! itself) and anything Kite gives again on start (positions, orders, funds, candles).
//!
//! Already kept elsewhere: OI at open (.oi_open_<day>.json), option day lows (optbase),
//! your S/R levels, Optimus trades.
//!
//! After the close (15:31 IST) the app takes the day's FINAL snapshot, stops saving, and
//! cleans up: older days' snapshots, half-written temp files and old .oi_open files go.

use crate::{book, idx, index_file, playbook, signals, volview, App, Bar, LadderCell, View};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, VecDeque};

pub const DIR: &str = "snapshots";
/// Seconds between snapshots.
pub const EVERY: i64 = 30;
/// IST minute of the day after which the final snapshot is taken (15:31).
pub const FINAL_AT: i64 = 15 * 60 + 31;
const VERSION: u32 = 1;

#[derive(Serialize, Deserialize, Default)]
pub struct Snapshot {
    pub version: u32,
    pub index: String,
    /// IST day, YYYY-MM-DD.
    pub day: String,
    pub saved_at: i64,
    /// The end-of-day snapshot (nothing is saved after it that day).
    #[serde(rename = "final")]
    pub is_final: bool,
    pub spot_hist: VecDeque<(i64, f64)>,
    pub ladder: HashMap<u32, HashMap<i64, LadderCell>>,
    pub book_hist: HashMap<u32, HashMap<i64, book::Hist>>,
    pub depth_hist: VecDeque<(i64, f64)>,
    pub fut_bars: Vec<Bar>,
    pub fut_profile: BTreeMap<i64, (u64, u64, u64)>,
    pub fut_oi_hist: VecDeque<(i64, f64, f64)>,
    pub vol_mins: Vec<volview::VolMin>,
    pub minutes: VecDeque<playbook::Snap>,
    pub alert: Option<String>,
    pub sig: signals::SigDay,
    pub ui: Ui,
}

/// Where you were on screen.
#[derive(Serialize, Deserialize, Default)]
pub struct Ui {
    pub view: Option<View>,
    pub strike: f64,
    pub sel_call: bool,
    pub greeks_view: bool,
    pub range_view: bool,
    pub chart_window: usize,
    pub glance_win: usize,
    pub mp_range: usize,
    pub fut_tf: usize,
    pub ladder_step: usize,
    pub book_classic: bool,
}

/// IST calendar day (days since 1970) and minute of the day of a unix time.
fn ist_day(t: i64) -> i64 {
    (t + 19_800).div_euclid(86_400)
}
fn ist_min(t: i64) -> i64 {
    (t + 19_800).rem_euclid(86_400) / 60
}
/// "YYYY-MM-DD" of the IST day of a unix time.
pub fn day_str(t: i64) -> String {
    chrono::DateTime::from_timestamp(t + 19_800, 0).map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default()
}
pub fn file_in(dir: &str, day: &str) -> String {
    format!("{dir}/{}-{day}.json", idx().name.to_lowercase())
}

/// Write via a temp file + rename, so a crash mid-write never leaves a broken snapshot.
fn write_atomic(path: &str, text: &str) -> std::io::Result<()> {
    if let Some(dir) = std::path::Path::new(path).parent() {
        std::fs::create_dir_all(dir)?;
    }
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = format!("{path}.{}-{n}.tmp", std::process::id());
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

/// End-of-day clean-up for this index: other days' snapshots, leftover temp files, and
/// .oi_open files of other days (in `oi_dir`). Returns how many files were removed.
pub fn clean_up(dir: &str, oi_dir: &str, today: &str) -> usize {
    let me = idx().name.to_lowercase();
    let keep = format!("{me}-{today}.json");
    let mut n = 0;
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let mine = name.starts_with(&format!("{me}-"));
        if mine && name != keep && (name.ends_with(".json") || name.ends_with(".tmp")) && std::fs::remove_file(e.path()).is_ok() {
            n += 1;
        }
    }
    // .oi_open_<YYYY-MM-DD>.json (NIFTY) / .oi_open_<YYYY-MM-DD>_sensex.json (SENSEX), same for
    // the weekly-low cache .week_low_<YYYY-MM-DD>.json
    for e in std::fs::read_dir(oi_dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        for prefix in [".oi_open_", ".week_low_"] {
            let Some(day) = name.strip_prefix(prefix).and_then(|r| r.get(..10)) else { continue };
            if day != today && name == index_file(&format!("{prefix}{day}.json")) && std::fs::remove_file(e.path()).is_ok() {
                n += 1;
            }
        }
    }
    n
}

impl App {
    /// Everything worth keeping from today (only today's data, even if the app ran overnight).
    pub fn take_snapshot(&self, now: i64, is_final: bool) -> Snapshot {
        let today = ist_day(now);
        let on_day = |t: i64| ist_day(t) == today;
        // Ladder / book memory is only drawn for the option you look at and the future (walls),
        // never read by the signals: keep it for the future, ATM ± 6 strikes and the selected
        // option, without empty levels. (All 160+ contracts' deep books came to 25 MB.)
        let atm = self.atm_index();
        let mut keep: std::collections::HashSet<u32> = self
            .rows
            .iter()
            .enumerate()
            .filter(|(i, _)| i.abs_diff(atm) <= 6)
            .flat_map(|(_, r)| [&r.ce, &r.pe])
            .flatten()
            .map(|c| c.token)
            .collect();
        keep.extend(self.fut.as_ref().map(|f| f.token));
        keep.extend(self.selected().map(|c| c.token));
        Snapshot {
            version: VERSION,
            index: idx().name.to_string(),
            day: day_str(now),
            saved_at: now,
            is_final,
            spot_hist: self.spot_hist.iter().filter(|x| on_day(x.0)).copied().collect(),
            ladder: self
                .ladder
                .iter()
                .filter(|(tok, _)| keep.contains(tok))
                // only what the book memory still uses (last 10 min): far prices of quiet contracts
                // pile up all day (59k levels → 25 MB) and the app itself forgets them
                .map(|(tok, m)| (*tok, m.iter().filter(|(_, c)| now - c.seen <= book::WINDOW && (c.qty > 0 || c.added > 0)).map(|(p, c)| (*p, *c)).collect::<HashMap<_, _>>()))
                .filter(|(_, m)| !m.is_empty())
                .collect(),
            book_hist: self
                .book_hist
                .iter()
                .filter(|(tok, _)| keep.contains(tok))
                .map(|(tok, m)| (*tok, m.iter().filter(|(_, h)| now - h.last_seen() <= book::WINDOW && h.has_info()).map(|(p, h)| (*p, h.clone())).collect::<HashMap<_, _>>()))
                .filter(|(_, m)| !m.is_empty())
                .collect(),
            depth_hist: self.depth_hist.iter().filter(|x| on_day(x.0)).copied().collect(),
            fut_bars: self.fut_bars.iter().filter(|b| on_day(b.t)).copied().collect(),
            fut_profile: if self.fut_bars.iter().any(|b| !on_day(b.t)) { BTreeMap::new() } else { self.fut_profile.clone() },
            fut_oi_hist: self.fut_oi_hist.iter().filter(|x| on_day(x.0)).copied().collect(),
            vol_mins: self.vol.mins.iter().filter(|m| on_day(m.t)).cloned().collect(),
            minutes: self.minutes.iter().filter(|m| on_day(m.t)).cloned().collect(),
            alert: self.alert.clone(),
            sig: {
                let mut d = self.sig.day_state();
                d.log.retain(|s| on_day(s.at / 1000));
                d.prices.retain(|p| on_day(p.0 / 1000));
                d.oi_hist.retain(|x| on_day(x.0 / 1000));
                d
            },
            ui: Ui {
                view: Some(self.view),
                strike: self.rows.get(self.sel).map(|r| r.strike).unwrap_or(0.0),
                sel_call: self.sel_call,
                greeks_view: self.greeks_view,
                range_view: self.range_view,
                chart_window: self.chart_window,
                glance_win: self.glance_win,
                mp_range: self.mp_range,
                fut_tf: self.fut_tf,
                ladder_step: self.ladder_step,
                book_classic: self.book_classic,
            },
        }
    }

    /// Put a snapshot back (start-up, before any live data arrives).
    pub fn apply_snapshot(&mut self, s: Snapshot) {
        self.snap_last_spot = s.spot_hist.back().map(|x| x.0).unwrap_or(0);
        self.spot_hist = s.spot_hist;
        self.ladder = s.ladder;
        self.book_hist = s.book_hist;
        self.depth_hist = s.depth_hist;
        self.snap_last_bar = s.fut_bars.last().map(|b| b.t).unwrap_or(0);
        self.fut_bars = s.fut_bars;
        self.fut_profile = s.fut_profile;
        self.snap_last_futoi = s.fut_oi_hist.back().map(|x| x.0).unwrap_or(0);
        self.fut_oi_hist = s.fut_oi_hist;
        self.vol.mins = s.vol_mins;
        self.minutes = s.minutes;
        if let Some(m) = self.minutes.back() {
            self.rec_minute = m.t; // don't record the same minute twice
        }
        self.alert = s.alert;
        self.snap_last_sig_ms = s.sig.prices.last().map(|p| p.0).unwrap_or(0);
        self.sig.restore_day(s.sig);
        let u = s.ui;
        if let Some(v) = u.view {
            self.view = v;
        }
        if let Some(i) = self.rows.iter().position(|r| r.strike == u.strike) {
            self.sel = i;
        }
        self.sel_call = u.sel_call;
        (self.greeks_view, self.range_view) = (u.greeks_view, u.range_view && !u.greeks_view);
        self.chart_window = u.chart_window.min(crate::CHART_WINDOWS.len() - 1);
        self.glance_win = u.glance_win.min(crate::glance::WINDOWS.len() - 1);
        self.mp_range = u.mp_range.min(crate::MP_RANGES.len() - 1);
        self.fut_tf = u.fut_tf.min(crate::FUT_TFS.len() - 1);
        self.ladder_step = u.ladder_step.min(crate::LADDER_STEPS.len() - 1);
        self.book_classic = u.book_classic;
        if s.is_final {
            self.snap_final_day = s.day;
        }
    }

    /// Start-up: load today's snapshot if there is one. Returns true if something was restored.
    pub fn restore_snapshot(&mut self, now: i64) -> bool {
        let Some(dir) = self.snap_dir.clone() else { return false };
        let day = day_str(now);
        let path = file_in(&dir, &day);
        let Ok(text) = std::fs::read_to_string(&path) else { return false };
        let snap: Snapshot = match serde_json::from_str(&text) {
            Ok(s) => s,
            Err(e) => {
                self.status = format!("snapshot {path} unreadable ({e}) — starting fresh");
                return false;
            }
        };
        if snap.day != day || snap.index != idx().name {
            return false;
        }
        let ago = (now - snap.saved_at).max(0);
        let at = chrono::DateTime::from_timestamp(snap.saved_at + 19_800, 0).map(|d| d.format("%H:%M:%S").to_string()).unwrap_or_default();
        self.apply_snapshot(snap);
        self.snap_saved = now; // next save in 30 s, not straight away
        self.status = format!("↺ resumed from snapshot {at} ({}m {}s ago) — the gap fills from Kite", ago / 60, ago % 60);
        true
    }

    /// Called every frame: a snapshot every 30 s; after 15:31 IST the final one + clean-up.
    pub fn snapshot_tick(&mut self, now: i64) {
        let Some(dir) = self.snap_dir.clone() else { return };
        let day = day_str(now);
        if self.snap_final_day == day || now - self.snap_saved < EVERY {
            return;
        }
        self.snap_saved = now;
        let is_final = ist_min(now) >= FINAL_AT;
        let snap = self.take_snapshot(now, is_final);
        let Ok(text) = serde_json::to_string(&snap) else { return };
        let path = file_in(&dir, &day);
        self.wait_for_writer();
        if is_final {
            // the last one of the day: write it now (not in the background), then tidy up
            self.snap_final_day = day.clone();
            match write_atomic(&path, &text) {
                Ok(()) => {
                    let n = clean_up(&dir, ".", &day);
                    self.status = format!("📸 final snapshot of the day saved ({} KB) · {n} old files cleaned", text.len() / 1024);
                }
                Err(e) => self.status = format!("final snapshot failed: {e}"),
            }
        } else {
            // write in the background so the screen never waits on the disk
            self.snap_writer = Some(std::thread::spawn(move || {
                let _ = write_atomic(&path, &text);
            }));
        }
    }

    /// Let a background write finish (so an older snapshot can't land after a newer one).
    fn wait_for_writer(&mut self) {
        if let Some(h) = self.snap_writer.take() {
            let _ = h.join();
        }
    }

    /// Quitting: save right now (waits for the write).
    pub fn save_snapshot_now(&mut self, now: i64) {
        let Some(dir) = self.snap_dir.clone() else { return };
        self.wait_for_writer();
        let day = day_str(now);
        if self.snap_final_day == day {
            return; // the final snapshot is already on disk
        }
        if let Ok(text) = serde_json::to_string(&self.take_snapshot(now, false)) {
            let _ = write_atomic(&file_in(&dir, &day), &text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three strikes, CE + PE, no ticks.
    fn chain_app() -> App {
        let mut cs = Vec::new();
        for (i, k) in [25_900.0, 26_000.0, 26_100.0].into_iter().enumerate() {
            for (j, call) in [true, false].into_iter().enumerate() {
                cs.push(crate::Contract { token: 100 + (i * 2 + j) as u32, symbol: format!("T{k}{call}"), strike: k, is_call: call, lot: 65 });
            }
        }
        App::new("TEST", "2099-01-01".into(), cs, 26_000.0)
    }

    fn tmp_dir(name: &str) -> String {
        let d = std::env::temp_dir().join(format!("nifty-snap-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.to_string_lossy().to_string()
    }

    #[test]
    fn snapshot_round_trip_resumes_and_history_fills_the_gap() {
        let dir = tmp_dir("rt");
        // 14 Dec 2026 11:00 IST
        let t0 = chrono::NaiveDate::from_ymd_opt(2026, 12, 14).unwrap().and_hms_opt(11, 0, 0).unwrap().and_utc().timestamp() - 19_800;
        let mut a = chain_app();
        a.snap_dir = Some(dir.clone());
        a.spot_hist = (0..10).map(|i| (t0 + i * 5, 25_900.0 + i as f64)).collect();
        a.fut_bars = vec![
            Bar { t: t0 - 120, o: 1.0, h: 2.0, l: 1.0, c: 2.0, vol: 100, buy: 70, sell: 30 },
            Bar { t: t0 - 60, o: 2.0, h: 3.0, l: 2.0, c: 3.0, vol: 50, buy: 10, sell: 40 },
        ];
        a.fut_profile.insert(7, (80, 70, 0));
        a.ladder.entry(100).or_default().insert(12_345, LadderCell { qty: 500, is_bid: true, seen: t0, added: 900 });
        a.ladder.entry(100).or_default().insert(12_350, LadderCell { qty: 0, is_bid: true, seen: t0, added: 0 }); // empty: skipped
        a.ladder.entry(101).or_default().insert(1, LadderCell { qty: 1, is_bid: true, seen: t0 - 86_400, added: 1 }); // yesterday: dropped
        a.ladder.entry(102).or_default().insert(1, LadderCell { qty: 1, is_bid: true, seen: t0 - 660, added: 1 }); // 11 min ago: forgotten
        a.ladder.entry(555).or_default().insert(1, LadderCell { qty: 1, is_bid: true, seen: t0, added: 1 }); // far from the money: not kept
        a.view = View::Volume;
        a.sel_call = false;
        a.range_view = true;
        a.lots = 300;
        let strike = a.rows[a.sel + 1].strike;
        a.sel += 1;
        a.snapshot_tick(t0);
        a.save_snapshot_now(t0); // quit
        assert!(std::path::Path::new(&file_in(&dir, "2026-12-14")).exists());

        // restart 5 minutes later
        let mut b = chain_app();
        b.snap_dir = Some(dir.clone());
        assert!(b.restore_snapshot(t0 + 300), "{}", b.status);
        assert!(b.status.contains("resumed from snapshot 11:00:00"), "{}", b.status);
        assert_eq!(b.spot_hist.len(), 10);
        assert_eq!(b.fut_bars[0].buy, 70, "buy / sell split survives a restart");
        assert_eq!(b.fut_profile.get(&7), Some(&(80, 70, 0)));
        assert_eq!(b.ladder.len(), 1, "only recent, non-empty levels of contracts near the money");
        assert_eq!(b.ladder[&100].len(), 1);
        assert_eq!(b.ladder[&100][&12_345].added, 900);
        assert_eq!((b.view, b.sel_call, b.range_view), (View::Volume, false, true));
        assert_eq!(b.rows[b.sel].strike, strike);
        assert_ne!(b.lots, 300, "lots never come back by themselves");

        // Kite's history arrives: the restored candles stay, the gap is filled, nothing doubles
        let hist: Vec<Bar> = (-2..5).map(|i| Bar { t: t0 + i * 60, o: 3.0, h: 3.0, l: 3.0, c: 3.0, vol: 60, ..Default::default() }).collect();
        b.on_event(crate::Event::FutBars(hist));
        let ts: Vec<i64> = b.fut_bars.iter().map(|x| x.t - t0).collect();
        assert_eq!(ts, vec![-120, -60, 0, 60, 120, 180, 240]);
        assert_eq!(b.fut_bars[0].buy, 70);
        assert_eq!(b.fut_bars[1].vol, 60, "the half-built last candle is topped up to the full minute");
        // a live tick after the restart, then the index candles arrive: the chart's hole is filled
        b.spot_hist.push_back((t0 + 300, 26_000.0));
        let spot: Vec<Bar> = (0..5).map(|i| Bar { t: t0 + i * 60, c: 25_950.0 + i as f64, ..Default::default() }).collect();
        b.on_event(crate::Event::SpotBars(spot));
        let ts: Vec<i64> = b.spot_hist.iter().map(|x| x.0 - t0).collect();
        assert_eq!(ts, vec![0, 5, 10, 15, 20, 25, 30, 35, 40, 45, 59, 119, 179, 239, 299, 300], "minute closes fill the gap, in order");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn signal_memory_survives_and_the_gap_is_back_filled() {
        let dir = tmp_dir("sig");
        let t0 = chrono::NaiveDate::from_ymd_opt(2026, 12, 14).unwrap().and_hms_opt(11, 0, 0).unwrap().and_utc().timestamp() - 19_800;
        let mut a = chain_app();
        a.snap_dir = Some(dir.clone());
        a.fut = Some(crate::Contract { token: 999, symbol: "FUT".into(), strike: 0.0, is_call: false, lot: 65 });
        for i in 0..60 {
            a.run_signals((t0 - 600 + i * 10) * 1000, 26_000.0 + i as f64);
        }
        a.fut_oi_hist = (0..5).map(|i| (t0 - 300 + i * 60, 26_050.0, 1e7)).collect();
        let n_prices = a.sig.day_state().prices.len();
        a.save_snapshot_now(t0);

        let mut b = chain_app();
        b.snap_dir = Some(dir.clone());
        b.fut = a.fut.clone();
        assert!(b.restore_snapshot(t0 + 240));
        assert_eq!(b.sig.day_state().prices.len(), n_prices, "the engine's last 20 min of prices come back");
        // first live price after the restart, then the 1-minute candles fill the 4-minute hole
        b.run_signals((t0 + 240) * 1000, 26_100.0);
        let bars: Vec<Bar> = (0..4).map(|i| Bar { t: t0 + i * 60, c: 26_060.0 + i as f64, ..Default::default() }).collect();
        b.on_event(crate::Event::SpotBars(bars));
        let p: Vec<i64> = b.sig.day_state().prices.iter().map(|x| x.0 / 1000 - t0).filter(|t| *t >= -10).collect();
        assert_eq!(p, vec![-10, 59, 119, 179, 239, 240], "signal prices: snapshot, then minute closes, then live");
        // futures OI trend: the gap from the future's candles, nothing duplicated
        b.fut_oi_hist.push_back((t0 + 240, 26_100.0, 1.1e7));
        let c: Vec<volview::HistCandle> = (-10..4).map(|i| (t0 + i * 60, 26_070.0, 100, 10_500_000)).collect();
        b.apply_opt_history(999, c, t0 + 240);
        let ft: Vec<i64> = b.fut_oi_hist.iter().map(|x| x.0 - t0).collect();
        assert_eq!(ft, vec![-300, -240, -180, -120, -60, 0, 60, 120, 180, 240]);
        // chain OI ~10 min back from the options' candles (ZONE HOLD after a restart)
        let toks: Vec<u32> = b.rows.iter().flat_map(|r| [&r.ce, &r.pe]).flatten().map(|c| c.token).collect();
        for tok in toks {
            {
                let candles: Vec<volview::HistCandle> = (-15..4).map(|i| (t0 + i * 60, 50.0, 10, 1_000_000 + (i + 15) as u64 * 1000)).collect();
                b.apply_opt_history(tok, candles, t0 + 240);
            }
        }
        let old = b.oi_rows_at(t0 - 360).expect("OI from candles");
        assert_eq!(old[0].ce, 1_000_000.0 + 8.0 * 1000.0, "the candle that had finished by then");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_feed_gap_is_filled_from_history_like_a_restart() {
        let t0 = chrono::NaiveDate::from_ymd_opt(2026, 12, 14).unwrap().and_hms_opt(11, 0, 0).unwrap().and_utc().timestamp() - 19_800;
        let mut a = chain_app();
        let bar = |t: i64, vol: u64, buy: u64| Bar { t, o: 1.0, h: 1.0, l: 1.0, c: 1.0, vol, buy, sell: vol - buy };
        // live candles 11:00–11:02 (11:02 cut short by the drop), feed down, back at 11:05
        a.fut_bars = vec![bar(t0, 100, 60), bar(t0 + 60, 100, 40), bar(t0 + 120, 30, 10)];
        a.spot_bars = vec![bar(t0, 0, 0), bar(t0 + 60, 0, 0), bar(t0 + 120, 0, 0)];
        a.on_event(crate::Event::FeedGap(150));
        a.fut_bars.push(bar(t0 + 300, 20, 5)); // first live candle after the gap
        a.spot_bars.push(bar(t0 + 300, 0, 0));
        let hist: Vec<Bar> = (0..6).map(|i| bar(t0 + i * 60, 90, 0)).collect();
        a.on_event(crate::Event::FutBars(hist.clone()));
        let t: Vec<i64> = a.fut_bars.iter().map(|b| (b.t - t0) / 60).collect();
        assert_eq!(t, vec![0, 1, 2, 3, 4, 5], "11:03 and 11:04 filled, nothing doubled");
        assert_eq!((a.fut_bars[0].vol, a.fut_bars[0].buy), (100, 60), "live candles keep their buy / sell split");
        assert_eq!(a.fut_bars[2].vol, 90, "the candle cut by the drop is topped up");
        assert_eq!(a.fut_bars[5].vol, 20, "the live candle after the gap is kept");
        a.on_event(crate::Event::SpotBars(hist)); // (real clock: all these minutes are over)
        let t: Vec<i64> = a.spot_bars.iter().map(|b| (b.t - t0) / 60).collect();
        assert_eq!(t, vec![0, 1, 2, 3, 4, 5], "NIFTY candles too");
    }

    #[test]
    fn final_snapshot_after_the_close_cleans_old_files_and_stops() {
        let dir = tmp_dir("eod");
        let oi = tmp_dir("eod-oi");
        let t = chrono::NaiveDate::from_ymd_opt(2026, 12, 14).unwrap().and_hms_opt(15, 31, 5).unwrap().and_utc().timestamp() - 19_800;
        for f in ["nifty-2026-12-11.json", "nifty-2026-12-12.json", "nifty-2026-12-14.json.99.tmp", "sensex-2026-12-11.json"] {
            std::fs::write(format!("{dir}/{f}"), "{}").unwrap();
        }
        for f in [".oi_open_2026-12-11.json", ".oi_open_2026-12-14.json", ".oi_open_2026-12-11_sensex.json", ".week_low_2026-12-11.json", ".week_low_2026-12-14.json"] {
            std::fs::write(format!("{oi}/{f}"), "{}").unwrap();
        }
        let mut a = chain_app();
        a.snap_dir = Some(dir.clone());
        // 15:30:59: an ordinary snapshot
        a.snapshot_tick(t - 66);
        assert!(!a.status.contains("final"));
        a.snapshot_tick(t);
        assert!(a.status.contains("final snapshot"), "{}", a.status);
        let snap: Snapshot = serde_json::from_str(&std::fs::read_to_string(file_in(&dir, "2026-12-14")).unwrap()).unwrap();
        assert!(snap.is_final);
        let mut left: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        left.sort();
        assert_eq!(left, vec!["nifty-2026-12-14.json", "sensex-2026-12-11.json"], "only today's final stays (SENSEX's own files are its business)");
        // .oi_open clean-up runs on its own folder
        assert_eq!(clean_up(&dir, &oi, "2026-12-14"), 2);
        let mut left: Vec<String> = std::fs::read_dir(&oi).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        left.sort();
        assert_eq!(left, vec![".oi_open_2026-12-11_sensex.json", ".oi_open_2026-12-14.json", ".week_low_2026-12-14.json"]);
        // nothing more is written that day, also not on quit
        let before = std::fs::metadata(file_in(&dir, "2026-12-14")).unwrap().modified().unwrap();
        a.spot_hist.push_back((t + 100, 1.0));
        a.snapshot_tick(t + 100);
        a.save_snapshot_now(t + 200);
        assert_eq!(std::fs::metadata(file_in(&dir, "2026-12-14")).unwrap().modified().unwrap(), before);
        // a restart after the close restores the final one and doesn't save again
        let mut b = chain_app();
        b.snap_dir = Some(dir.clone());
        assert!(b.restore_snapshot(t + 300));
        assert_eq!(b.snap_final_day, "2026-12-14");
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&oi);
    }

    #[test]
    fn no_snapshot_means_a_normal_fresh_start() {
        let dir = tmp_dir("none");
        let mut a = chain_app();
        a.snap_dir = Some(dir.clone());
        assert!(!a.restore_snapshot(crate::now().timestamp()));
        a.snap_dir = None; // demo / replay: never touches the disk
        a.snapshot_tick(crate::now().timestamp());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

//! ORB view (key R): opening-range and yesterday's high / low breakouts, the three setups that
//! held up in a year of 5-min candles (docs/studies/orb-backtest.md):
//!
//!   A · the 30-min opening range breaks on a 5-min close with volume ≥ 1.5× → wait for a 5-min
//!       retest of the level, then a 5-min close beyond the retest candle → go with it, hold to 15:15
//!   B · yesterday's high / low breaks on a 5-min close with volume ≥ 1.5×, then a 5-min candle closes
//!       back through it → the break failed: trade the other way, stop past the extreme, target 2R
//!   C · yesterday's high / low breaks on a 15-min close with volume → 5-min retest
//!       + confirm, as A. Held on NIFTY only.
//!
//! Volume = futures volume of the breakout candle against the same time slot's median over the last
//! 20 saved days (replays/). Only the first break of each side counts, entries stop at 14:30.
//! `scan` is a pure function of today's 5-min candles, so `nifty-terminal orb-test` runs the very
//! same code over replays/ → reports/orb-stats.json.

use crate::dash::Prev;
use crate::{App, Bar};
use ratatui::{prelude::*, widgets::*};

const RED: Color = Color::Rgb(235, 90, 90);
const GREEN: Color = Color::Rgb(80, 210, 120);
const DIM: Color = Color::DarkGray;
const GOLD: Color = Color::Rgb(240, 200, 80);
const BLUE: Color = Color::Rgb(150, 190, 255);

/// Retest distance and stop buffer, as a share of the level (0.05% ≈ 13 NIFTY pts).
pub const TOL: f64 = 0.0005;
pub const BUF: f64 = 0.0005;
/// Breakout candle's volume against its time slot's usual volume.
pub const VOLX: f64 = 1.5;
/// Last 5-min candle that may trigger an entry (14:30–14:35), and the exit slot (15:15).
pub const LAST_ENTRY: usize = 63;
pub const EOD: usize = 72;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lvl {
    Or30,
    Pd,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    /// retest, then a close beyond the retest candle
    Rtc,
    /// the break fails → the other way
    Fade,
}

pub struct Setup {
    pub key: &'static str,
    pub name: &'static str,
    pub lvl: Lvl,
    pub tf: usize,
    pub mode: Mode,
    pub two_r: bool,
}

pub const SETUPS: [Setup; 3] = [
    Setup { key: "A", name: "30-min OPENING RANGE break (volume) → 5-min retest + confirm → with it", lvl: Lvl::Or30, tf: 5, mode: Mode::Rtc, two_r: false },
    Setup { key: "B", name: "YESTERDAY'S HIGH / LOW break (volume) FAILS → trade the reversal", lvl: Lvl::Pd, tf: 5, mode: Mode::Fade, two_r: true },
    Setup { key: "C", name: "YESTERDAY'S HIGH / LOW 15-min close (volume) → 5-min retest + confirm", lvl: Lvl::Pd, tf: 15, mode: Mode::Rtc, two_r: false },
];

#[derive(Clone, Copy, Debug)]
#[allow(dead_code)] // o: kept for completeness
pub struct C5 {
    pub o: f64,
    pub h: f64,
    pub l: f64,
    pub c: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct Entry {
    pub dir: i8,
    pub slot: usize,
    pub px: f64,
    pub stop: f64,
    pub target: Option<f64>,
}

/// One side (break up / break down) of one setup, as far as today's candles go.
#[derive(Clone, Debug, Default)]
pub struct Track {
    pub up: bool,
    pub level: f64,
    pub ready: bool,
    /// (candle end slot, its close, volume ratio)
    pub broke: Option<(usize, f64, Option<f64>)>,
    pub skip: Option<String>,
    /// (slot, the extreme a close must clear, the extreme the stop goes past)
    pub touch: Option<(usize, f64, f64)>,
    /// the extreme since the break (fade stop)
    pub ext: f64,
    pub entry: Option<Entry>,
    /// (slot, price, why)
    pub exit: Option<(usize, f64, &'static str)>,
}

impl Track {
    /// Points made (closed) or open against `px`.
    pub fn pts(&self, px: f64) -> Option<f64> {
        let e = self.entry?;
        Some((self.exit.map(|x| x.1).unwrap_or(px) - e.px) * e.dir as f64)
    }
}

// ───────────── candles ─────────────

fn ist_min(t: i64) -> i64 {
    (t + 19_800).rem_euclid(86_400) / 60
}
fn ist_day(t: i64) -> i64 {
    (t + 19_800).div_euclid(86_400)
}
fn slot_of(t: i64) -> Option<usize> {
    let m = ist_min(t) - 555;
    (0..375).contains(&m).then_some((m / 5) as usize)
}
/// "HH:MM" when the candle ending at `slot` closes.
pub fn close_time(slot: usize) -> String {
    let m = 555 + 5 * (slot + 1);
    format!("{:02}:{:02}", m / 60, m % 60)
}

/// Today's 5-min candles from 1-min ones: only windows that have ended by `now` (unix seconds).
pub fn fives(spot: &[Bar], now: i64) -> Vec<Option<C5>> {
    let mut out: Vec<Option<C5>> = vec![None; 75];
    let mut start = [0i64; 75];
    for b in spot {
        let Some(s) = slot_of(b.t) else { continue };
        match &mut out[s] {
            Some(c) => {
                c.h = c.h.max(b.h);
                c.l = c.l.min(b.l);
                c.c = b.c;
            }
            None => {
                out[s] = Some(C5 { o: b.o, h: b.h, l: b.l, c: b.c });
                start[s] = b.t - b.t.rem_euclid(300); // 09:15 IST is on a 5-min boundary
            }
        }
    }
    for s in 0..75 {
        if out[s].is_some() && start[s] + 300 > now {
            out[s] = None;
        }
    }
    out
}

/// Futures volume per 5-min slot (1-min or 5-min futures candles).
pub fn slot_vols(fut: &[Bar]) -> [f64; 75] {
    let mut v = [0.0; 75];
    for b in fut {
        if let Some(s) = slot_of(b.t) {
            v[s] += b.vol as f64;
        }
    }
    v
}

fn median(mut x: Vec<f64>) -> f64 {
    x.sort_by(|a, b| a.total_cmp(b));
    let n = x.len();
    if n % 2 == 1 { x[n / 2] } else { (x[n / 2 - 1] + x[n / 2]) / 2.0 }
}

/// Volume of the `tf`-min candle ending at `end` against the same candle on the saved days
/// (≥ 10 of them), else against today's previous hour.
pub fn rel_vol(tf: usize, end: usize, today: &[f64; 75], hist: &[[f64; 75]]) -> Option<f64> {
    let k = tf / 5;
    let a = end + 1 - k;
    let v: f64 = today[a..=end].iter().sum();
    if v <= 0.0 {
        return None;
    }
    let past: Vec<f64> = hist.iter().map(|d| d[a..=end].iter().sum::<f64>()).filter(|x| *x > 0.0).collect();
    if past.len() >= 10 {
        return Some(v / median(past));
    }
    // fallback (demo, or fewer than 10 saved days): the 12 five-min windows before, per candle
    let prev: Vec<f64> = today[a.saturating_sub(12)..a].iter().copied().filter(|x| *x > 0.0).collect();
    (prev.len() >= 6).then(|| v / (prev.iter().sum::<f64>() / prev.len() as f64 * k as f64))
}

// ───────────── the setups ─────────────

/// Both sides of one setup on today's 5-min candles `c5` (None = missing or not closed yet).
pub fn scan(c5: &[Option<C5>], vols: &[f64; 75], hist: &[[f64; 75]], prev: Option<Prev>, s: &Setup) -> [Track; 2] {
    let mut out = [Track { up: true, ..Default::default() }, Track { up: false, ..Default::default() }];
    // the level
    let (ready, hi, lo) = match s.lvl {
        Lvl::Pd => match prev {
            Some(p) if p.high > 0.0 => (None, p.high, p.low),
            _ => return out,
        },
        Lvl::Or30 => {
            let first: Vec<C5> = c5[..6].iter().flatten().copied().collect();
            if first.len() < 6 {
                return out;
            }
            (Some(5), first.iter().map(|c| c.h).fold(f64::MIN, f64::max), first.iter().map(|c| c.l).fold(f64::MAX, f64::min))
        }
    };
    // tf-minute candles: (end slot, close, high, low)
    let k = s.tf / 5;
    let tfc: Vec<(usize, f64, f64, f64)> = (0..75)
        .step_by(k)
        .filter_map(|i| {
            let g: Vec<C5> = c5.get(i..i + k)?.iter().flatten().copied().collect();
            (g.len() == k).then(|| (i + k - 1, g[k - 1].c, g.iter().map(|c| c.h).fold(f64::MIN, f64::max), g.iter().map(|c| c.l).fold(f64::MAX, f64::min)))
        })
        .collect();
    for (side, tr) in out.iter_mut().enumerate() {
        let dr = if side == 0 { 1.0 } else { -1.0 };
        let lvl = if side == 0 { hi } else { lo };
        tr.level = lvl;
        tr.ready = true;
        let mut prev_close = prev.map(|p| p.close).unwrap_or(f64::NAN);
        for &(end, cl, h, l) in &tfc {
            if ready.is_some_and(|r| end <= r) {
                prev_close = cl;
                continue;
            }
            if end > LAST_ENTRY {
                break;
            }
            let crossed = dr * (cl - lvl) > 0.0 && !(dr * (prev_close - lvl) > 0.0);
            prev_close = cl;
            if !crossed {
                continue;
            }
            let rv = rel_vol(s.tf, end, vols, hist);
            tr.broke = Some((end, cl, rv));
            if !rv.is_some_and(|v| v >= VOLX) {
                tr.skip = Some(format!(
                    "broke {} on {} volume: no trade (needs ≥ {VOLX}×; first break only)",
                    close_time(end),
                    rv.map(|v| format!("{v:.2}×")).unwrap_or("unknown".into())
                ));
            } else {
                tr.ext = if dr > 0.0 { h } else { l };
                trigger(c5, tr, dr, end, s);
            }
            break;
        }
        if let Some(e) = tr.entry {
            exit(c5, tr, e);
        }
    }
    out
}

fn trigger(c5: &[Option<C5>], tr: &mut Track, dr: f64, end: usize, s: &Setup) {
    let l = tr.level;
    for j in end + 1..=LAST_ENTRY {
        let Some(b) = c5[j] else { continue };
        tr.ext = if dr > 0.0 { tr.ext.max(b.h) } else { tr.ext.min(b.l) };
        let back = dr * (b.c - l) < -l * BUF;
        if s.mode == Mode::Fade {
            if back {
                let stop = tr.ext + dr * l * BUF;
                let risk = (stop - b.c).abs();
                tr.entry = Some(Entry { dir: -dr as i8, slot: j, px: b.c, stop, target: s.two_r.then(|| b.c - dr * 2.0 * risk) });
                return;
            }
            continue;
        }
        match tr.touch {
            None => {
                if back {
                    tr.skip = Some(format!("closed back through {l:.0} at {} before any retest bounce: no trade", close_time(j)));
                    return;
                }
                let near = if dr > 0.0 { b.l <= l * (1.0 + TOL) } else { b.h >= l * (1.0 - TOL) };
                if near {
                    tr.touch = Some((j, if dr > 0.0 { b.h } else { b.l }, if dr > 0.0 { b.l } else { b.h }));
                }
            }
            Some((_, clear, ext)) => {
                if back {
                    tr.skip = Some(format!("retested, then closed back through {l:.0} at {}: no trade", close_time(j)));
                    return;
                }
                if dr * (b.c - clear) > 0.0 {
                    tr.entry = Some(Entry { dir: dr as i8, slot: j, px: b.c, stop: ext - dr * l * BUF, target: None });
                    return;
                }
            }
        }
    }
}

fn exit(c5: &[Option<C5>], tr: &mut Track, e: Entry) {
    let dr = e.dir as f64;
    for j in e.slot + 1..EOD {
        let Some(b) = c5[j] else { continue };
        if dr * ((if dr > 0.0 { b.l } else { b.h }) - e.stop) <= 0.0 {
            tr.exit = Some((j, e.stop, "stop"));
            return;
        }
        if let Some(t) = e.target {
            if dr * ((if dr > 0.0 { b.h } else { b.l }) - t) >= 0.0 {
                tr.exit = Some((j, t, "2R target"));
                return;
            }
        }
    }
    if let Some(b) = c5[EOD - 1] {
        tr.exit = Some((EOD - 1, b.c, "day-end exit"));
    }
}

// ───────────── saved days ─────────────

/// (date, 5-min futures volume per slot) of every saved day of an index, oldest first.
fn saved_vols(name: &str) -> Vec<(String, [f64; 75])> {
    static CACHE: std::sync::Mutex<Option<(String, Vec<(String, [f64; 75])>)>> = std::sync::Mutex::new(None);
    let mut g = CACHE.lock().unwrap();
    if g.as_ref().map(|x| x.0.as_str()) != Some(name) {
        let mut files: Vec<String> = std::fs::read_dir("replays")
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|f| f.starts_with(&format!("{name}-")) && f.ends_with(".json"))
            .collect();
        files.sort();
        let days = files
            .iter()
            .filter_map(|f| {
                let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(format!("replays/{f}")).ok()?).ok()?;
                Some((v["date"].as_str()?.to_string(), slot_vols(&bars_json(&v["fut"]["bars"]))))
            })
            .collect();
        *g = Some((name.to_string(), days));
    }
    g.as_ref().unwrap().1.clone()
}

/// The last 20 saved days before `date`.
fn hist_before(name: &str, date: &str) -> Vec<[f64; 75]> {
    let all = saved_vols(name);
    let before: Vec<[f64; 75]> = all.into_iter().filter(|(d, _)| d.as_str() < date).map(|x| x.1).collect();
    before[before.len().saturating_sub(20)..].to_vec()
}

fn bars_json(v: &serde_json::Value) -> Vec<Bar> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|b| {
            let a = b.as_array()?;
            let g = |i: usize| a.get(i).and_then(|x| x.as_f64()).unwrap_or(0.0);
            Some(Bar { t: g(0) as i64, o: g(1), h: g(2), l: g(3), c: g(4), vol: g(5) as u64, ..Default::default() })
        })
        .collect()
}

// ───────────── backtest numbers ─────────────

fn year() -> &'static Option<serde_json::Value> {
    static S: std::sync::OnceLock<Option<serde_json::Value>> = std::sync::OnceLock::new();
    S.get_or_init(|| crate::home::report("orb-year.json"))
}
fn saved() -> &'static Option<serde_json::Value> {
    static S: std::sync::OnceLock<Option<serde_json::Value>> = std::sync::OnceLock::new();
    S.get_or_init(|| crate::home::report("orb-stats.json"))
}
fn stat_line(v: &Option<serde_json::Value>, key: &str) -> Option<String> {
    let r = v.as_ref()?.get(crate::idx().name.to_lowercase())?.get(key)?;
    let n = r["n"].as_u64()?;
    if n == 0 {
        return Some("no trades".into());
    }
    Some(format!("n {n} · won {:.0}% · avg {:+.0} pts", r["win"].as_f64()? * 100.0, r["avg_pts"].as_f64()?))
}

// ───────────── the screen ─────────────

fn today_of(b: &[Bar]) -> &[Bar] {
    let Some(last) = b.last() else { return b };
    let d = ist_day(last.t);
    &b[b.partition_point(|x| ist_day(x.t) < d)..]
}

fn date_of(t: i64) -> String {
    chrono::DateTime::from_timestamp(t + 19_800, 0).map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default()
}

fn status(tr: &Track, s: &Setup, px: f64, late: bool) -> (String, Color) {
    let (word, dirw) = if tr.up { ("above", "up") } else { ("below", "down") };
    if !tr.ready {
        return (if s.lvl == Lvl::Or30 { "waiting: the 30-min range sets at 09:45".into() } else { "no yesterday's candles".into() }, DIM);
    }
    if let Some(x) = tr.exit {
        let e = tr.entry.unwrap();
        let p = (x.1 - e.px) * e.dir as f64;
        return (
            format!("{} {} {} at {:.0} → {:+.0} pts ({} {})", if p >= 0.0 { "✓" } else { "✗" }, if e.dir > 0 { "LONG" } else { "SHORT" }, close_time(e.slot), e.px, p, x.2, close_time(x.0)),
            if p >= 0.0 { GREEN } else { RED },
        );
    }
    if let Some(e) = tr.entry {
        let p = (px - e.px) * e.dir as f64;
        let tgt = e.target.map(|t| format!("target {t:.0}")).unwrap_or("hold to 15:15".into());
        return (
            format!("▶ {} since {} at {:.0} · stop {:.0} · {tgt} · now {p:+.0} pts", if e.dir > 0 { "LONG (CE)" } else { "SHORT (PE)" }, close_time(e.slot), e.px, e.stop),
            if e.dir > 0 { GREEN } else { RED },
        );
    }
    if let Some(sk) = &tr.skip {
        return (sk.clone(), DIM);
    }
    let l = tr.level;
    if let Some((end, _, rv)) = tr.broke {
        let v = rv.map(|v| format!("{v:.2}×")).unwrap_or("?".into());
        if late {
            return (format!("broke {} ({v}), no entry by 14:30: nothing today", close_time(end)), DIM);
        }
        return match (s.mode, tr.touch) {
            (Mode::Fade, _) => (
                format!(
                    "broke {dirw} {} ({v} volume) · if a 5-min candle closes back {} {:.0} → {} (stop past {:.0})",
                    close_time(end),
                    if tr.up { "below" } else { "above" },
                    l - if tr.up { 1.0 } else { -1.0 } * l * BUF,
                    if tr.up { "SHORT / PE" } else { "LONG / CE" },
                    tr.ext
                ),
                GOLD,
            ),
            (Mode::Rtc, None) => (format!("broke {dirw} {} ({v} volume) → wait for a 5-min dip back to {l:.0} (±{:.0})", close_time(end), l * TOL), GOLD),
            (Mode::Rtc, Some((j, clear, _))) => (
                format!("retested {} → GO on a 5-min close {word} {clear:.0} ({}), stop past {:.0}", close_time(j), if tr.up { "CE" } else { "PE" }, tr.touch.unwrap().2),
                Color::White,
            ),
        };
    }
    if late {
        return ("no break by 14:30: nothing today".into(), DIM);
    }
    (format!("waiting for a {}-min close {word} {l:.0} ({:+.0} away) on volume ≥ {VOLX}×", s.tf, l - px), DIM)
}

pub fn draw(f: &mut Frame, area: Rect, app: &App) {
    let spot = today_of(&app.spot_bars);
    if spot.is_empty() {
        f.render_widget(Paragraph::new("  no index candles yet: ORB fills from the first minute of trading.").fg(DIM).block(Block::bordered().title(" ORB ")), area);
        return;
    }
    let now = crate::now().timestamp();
    let px = if app.spot > 0.0 { app.spot } else { spot.last().unwrap().c };
    let c5 = fives(spot, now);
    let fut = today_of(&app.fut_bars);
    let vols = slot_vols(fut);
    let name = crate::idx().name.to_lowercase();
    let hist = if app.mode == "DEMO" { Vec::new() } else { hist_before(&name, &date_of(spot[0].t)) };
    let pv = crate::dash::prev(app);
    let last_slot = c5.iter().rposition(|c| c.is_some()).unwrap_or(0);
    let late = last_slot >= LAST_ENTRY;

    let [top, bottom] = Layout::vertical([Constraint::Min(15), Constraint::Length(13)]).areas(area);
    let [lv_a, st_a] = Layout::horizontal([Constraint::Length(58), Constraint::Min(60)]).areas(top);

    // ---- levels
    let mut rows: Vec<Row> = Vec::new();
    for (lab, n) in [("first 5 min", 1), ("first 15 min", 3), ("first 30 min (A)", 6), ("first 60 min", 12)] {
        let g: Vec<C5> = c5[..n].iter().flatten().copied().collect();
        if g.len() < n {
            rows.push(Row::new(vec![Cell::from(lab), Cell::from(format!("sets at {}", close_time(n - 1))).style(Style::new().fg(DIM))]));
            continue;
        }
        let (h, l) = (g.iter().map(|c| c.h).fold(f64::MIN, f64::max), g.iter().map(|c| c.l).fold(f64::MAX, f64::min));
        rows.push(level_row(lab, h, l, px, n == 6));
    }
    if let Some(p) = pv {
        rows.push(level_row("yesterday (B, C)", p.high, p.low, px, true));
        rows.push(Row::new(vec![Cell::from("yesterday's close"), Cell::from(format!("{:.0}", p.close)), Cell::from(""), Cell::from(""), Cell::from(format!("{:+.0}", px - p.close)).style(Style::new().fg(DIM))]));
    }
    rows.push(Row::new(vec![Cell::from(format!("{} NOW", crate::idx().name)).style(Style::new().bold()), Cell::from(format!("{px:.0}")).style(Style::new().bold())]));
    let head = Row::new(["RANGE", "HIGH", "LOW", "WIDTH", "NOW IS"]).style(Style::new().fg(DIM).bold());
    f.render_widget(
        Table::new(rows, [Constraint::Length(18), Constraint::Length(7), Constraint::Length(7), Constraint::Length(6), Constraint::Min(12)])
            .header(head)
            .column_spacing(1)
            .block(Block::bordered().title(" LEVELS · opening ranges + yesterday ")),
        lv_a,
    );

    // ---- setups, live
    let mut lines: Vec<Line> = Vec::new();
    for s in &SETUPS {
        let tr = scan(&c5, &vols, &hist, pv, s);
        lines.push(Line::from(Span::styled(format!(" {} · {}", s.key, s.name), Style::new().fg(GOLD).bold())));
        for t in &tr {
            let (txt, col) = status(t, s, px, late);
            let side = if s.mode == Mode::Fade {
                if t.up { "  high " } else { "  low  " }
            } else if t.up {
                "  ▲ up "
            } else {
                "  ▼ dn "
            };
            lines.push(Line::from(vec![Span::styled(side, Style::new().fg(if t.up { GREEN } else { RED })), Span::styled(txt, Style::new().fg(col))]));
        }
    }
    let vsrc = if hist.len() >= 10 { format!("volume vs the same time on the last {} saved days", hist.len()) } else { "volume vs today's previous hour (fewer than 10 saved days)".into() };
    f.render_widget(
        Paragraph::new(lines).wrap(Wrap { trim: false }).block(
            Block::bordered()
                .title(" SETUPS · live, on closed 5-min candles · first break of each side · entries till 14:30 ")
                .title_bottom(Line::from(Span::styled(format!(" {vsrc} "), Style::new().fg(DIM)))),
        ),
        st_a,
    );

    // ---- backtest + how to trade it
    let mut out: Vec<Line> = Vec::new();
    for s in &SETUPS {
        let y = stat_line(year(), s.key).unwrap_or("no 1-year numbers".into());
        let sv = stat_line(saved(), s.key).unwrap_or("run nifty-terminal orb-test".into());
        out.push(Line::from(vec![
            Span::styled(format!(" {} ", s.key), Style::new().fg(GOLD).bold()),
            Span::styled("1 year (ETF volume): ", Style::new().fg(DIM)),
            Span::raw(y),
            Span::styled(" · saved days (futures volume): ", Style::new().fg(DIM)),
            Span::raw(sv),
        ]));
    }
    for (t, c) in [
        (" Plain breakouts (enter on the break) made ~+2–3 bp a trade: the edge is in the RETEST (A, C) or in the FAILURE (B).", Color::White),
        (" Trades last ~2–2½ h: futures, or ITM / next-week options. On ATM weekly options decay ate ~70% of the edge.", BLUE),
        (" Expect losing runs (A on NIFTY: up to 10 in a row in the year). About half the trades lose: size for that.", GOLD),
        (" C (yesterday's level on a 15-min close) held on NIFTY only; BANKNIFTY / SENSEX lost in the 2nd half of the year.", DIM),
        (" Details: docs/studies/orb-backtest.md · Educational only, not investment advice.", DIM),
    ] {
        out.push(Line::from(Span::styled(t, Style::new().fg(c))));
    }
    f.render_widget(Paragraph::new(out).wrap(Wrap { trim: false }).block(Block::bordered().title(" BACKTEST · HOW TO TRADE IT ")), bottom);
}

fn level_row(lab: &str, h: f64, l: f64, px: f64, key: bool) -> Row<'static> {
    let (now, col) = if px > h {
        (format!("above {:+.0}", px - h), GREEN)
    } else if px < l {
        (format!("below {:+.0}", px - l), RED)
    } else {
        (format!("inside ({:+.0} / {:+.0})", px - h, px - l), DIM)
    };
    let st = if key { Style::new().bold() } else { Style::new() };
    Row::new(vec![
        Cell::from(lab.to_string()).style(st),
        Cell::from(format!("{h:.0}")).style(Style::new().fg(GREEN)),
        Cell::from(format!("{l:.0}")).style(Style::new().fg(RED)),
        Cell::from(format!("{:.0}", h - l)),
        Cell::from(now).style(Style::new().fg(col)),
    ])
}

// ───────────── backtest: nifty-terminal orb-test ─────────────

/// Every saved day (after 21 for the volume baseline): the three setups → reports/orb-stats.json + orb-backtest.md
pub fn orb_test() -> anyhow::Result<()> {
    use std::fmt::Write as _;
    let mut json = serde_json::Map::new();
    let mut md = String::from(
        "# ORB setups on the saved days (futures volume)\n\nMade by `nifty-terminal orb-test` from replays/, running the same code as the ORB screen (key R). \
         Volume = the breakout candle's futures volume against the same slot on the previous 20 saved days; the first 21 days only build that baseline. \
         The 1-year test with ETF volume is in docs/studies/orb-backtest.md.\n\n",
    );
    for ix in ["nifty", "banknifty", "sensex"] {
        let mut files: Vec<String> = std::fs::read_dir("replays")?.flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|f| f.starts_with(&format!("{ix}-")) && f.ends_with(".json")).collect();
        files.sort();
        let mut days: Vec<(String, Vec<Option<C5>>, [f64; 75])> = Vec::new();
        for f in &files {
            let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(format!("replays/{f}"))?)?;
            let c5 = fives(&bars_json(&v["spot"]), i64::MAX);
            if c5.iter().filter(|c| c.is_some()).count() < 70 {
                continue;
            }
            days.push((v["date"].as_str().unwrap_or_default().to_string(), c5, slot_vols(&bars_json(&v["fut"]["bars"]))));
        }
        let mut ixj = serde_json::Map::new();
        let _ = writeln!(md, "## {}\n", ix.to_uppercase());
        for s in &SETUPS {
            let mut tr: Vec<(String, Track)> = Vec::new();
            for i in 21..days.len() {
                let p: Vec<C5> = days[i - 1].1.iter().flatten().copied().collect();
                let prev = Prev { close: p.last().map(|c| c.c).unwrap_or(0.0), high: p.iter().map(|c| c.h).fold(f64::MIN, f64::max), low: p.iter().map(|c| c.l).fold(f64::MAX, f64::min) };
                let hist: Vec<[f64; 75]> = days[i.saturating_sub(20)..i].iter().map(|d| d.2).collect();
                for t in scan(&days[i].1, &days[i].2, &hist, Some(prev), s) {
                    if t.exit.is_some() {
                        tr.push((days[i].0.clone(), t));
                    }
                }
            }
            let pts: Vec<f64> = tr.iter().filter_map(|(_, t)| t.pts(0.0)).collect();
            let n = pts.len();
            let win = pts.iter().filter(|p| **p > 0.0).count() as f64 / n.max(1) as f64;
            let avg = pts.iter().sum::<f64>() / n.max(1) as f64;
            let bp: f64 = tr.iter().filter_map(|(_, t)| Some(t.pts(0.0)? / t.entry?.px * 1e4)).sum::<f64>() / n.max(1) as f64;
            ixj.insert(s.key.into(), serde_json::json!({"n": n, "win": win, "avg_pts": avg, "avg_bp": bp, "total_pts": pts.iter().sum::<f64>()}));
            let _ = writeln!(md, "### {} · {}\n\n{n} trades · won {:.0}% · avg {avg:+.1} pts ({bp:+.1} bp) · total {:+.0} pts\n", s.key, s.name, win * 100.0, pts.iter().sum::<f64>());
            if n > 0 {
                let _ = writeln!(md, "| day | side | entry | price | exit | pts |\n|---|---|---|---:|---|---:|");
                for (d, t) in &tr {
                    let e = t.entry.unwrap();
                    let x = t.exit.unwrap();
                    let _ = writeln!(md, "| {d} | {} | {} | {:.0} | {} {} | {:+.0} |", if e.dir > 0 { "long" } else { "short" }, close_time(e.slot), e.px, x.2, close_time(x.0), t.pts(0.0).unwrap());
                }
                md.push('\n');
            }
            println!("{ix} {}: n {n} won {:.0}% avg {avg:+.1} pts ({bp:+.1} bp)", s.key, win * 100.0);
        }
        ixj.insert("days".into(), serde_json::json!(days.len().saturating_sub(21)));
        json.insert(ix.into(), serde_json::Value::Object(ixj));
    }
    md.push_str("Educational only, not investment advice.\n");
    std::fs::create_dir_all("reports")?;
    std::fs::write("reports/orb-saved-days.md", md)?;
    std::fs::write("reports/orb-stats.json", serde_json::to_string_pretty(&serde_json::Value::Object(json))?)?;
    println!("wrote reports/orb-saved-days.md and reports/orb-stats.json");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 5-min candles from (o, h, l, c), the rest of the day flat at the last close.
    fn day(cs: &[(f64, f64, f64, f64)]) -> Vec<Option<C5>> {
        let mut v: Vec<Option<C5>> = cs.iter().map(|&(o, h, l, c)| Some(C5 { o, h, l, c })).collect();
        let last = cs.last().unwrap().3;
        while v.len() < 75 {
            v.push(Some(C5 { o: last, h: last + 1.0, l: last - 1.0, c: last }));
        }
        v
    }

    #[test]
    fn opening_range_retest_then_confirm_goes_long() {
        // 30-min range 100–110 (scaled ×250 to look like NIFTY), break, dip to the level, close above the dip candle
        let k = 250.0;
        let mut cs: Vec<(f64, f64, f64, f64)> = (0..6).map(|i| if i % 2 == 0 { (102.0, 110.0, 100.0, 105.0) } else { (105.0, 108.0, 101.0, 103.0) }).collect();
        cs.push((105.0, 112.0, 105.0, 111.5)); // slot 6: break above 110
        cs.push((111.5, 112.0, 110.02, 111.0)); // slot 7: retest (low within 0.05% of 110)
        cs.push((111.0, 113.0, 110.8, 112.5)); // slot 8: closes above 112 → long
        cs.push((112.5, 118.0, 112.0, 117.0));
        let c5: Vec<Option<C5>> = day(&cs).into_iter().map(|c| c.map(|c| C5 { o: c.o * k, h: c.h * k, l: c.l * k, c: c.c * k })).collect();
        let mut vols = [100.0; 75];
        vols[6] = 300.0;
        let hist = vec![[100.0; 75]; 12];
        let [up, dn] = scan(&c5, &vols, &hist, None, &SETUPS[0]);
        let e = up.entry.expect("long entry");
        assert_eq!((e.dir, e.slot), (1, 8));
        assert!((e.stop - (110.02 * k - 110.0 * k * BUF)).abs() < 1e-6);
        assert_eq!(up.exit.map(|x| x.2), Some("day-end exit"));
        assert!(up.pts(0.0).unwrap() > 0.0);
        assert!(dn.broke.is_none());
    }

    #[test]
    fn low_volume_break_is_skipped_and_failed_break_fades() {
        let k = 250.0;
        let prev = Prev { close: 104.0 * k, high: 110.0 * k, low: 100.0 * k };
        let mut cs: Vec<(f64, f64, f64, f64)> = vec![(104.0, 106.0, 103.0, 105.0); 3];
        cs.push((105.0, 111.0, 105.0, 110.6)); // slot 3: break above yesterday's high
        cs.push((110.6, 111.5, 109.0, 109.5)); // slot 4: closes back below 110 − 0.05% → short
        cs.push((109.5, 109.6, 104.0, 104.5)); // runs down past 2R
        let c5: Vec<Option<C5>> = day(&cs).into_iter().map(|c| c.map(|c| C5 { o: c.o * k, h: c.h * k, l: c.l * k, c: c.c * k })).collect();
        let hist = vec![[100.0; 75]; 12];
        let mut vols = [100.0; 75];
        // no volume: skipped
        let [up, _] = scan(&c5, &vols, &hist, Some(prev), &SETUPS[1]);
        assert!(up.skip.is_some() && up.entry.is_none());
        // with volume: the failure is traded short, 2R target hit
        vols[3] = 200.0;
        let [up, _] = scan(&c5, &vols, &hist, Some(prev), &SETUPS[1]);
        let e = up.entry.expect("short entry");
        assert_eq!((e.dir, e.slot), (-1, 4));
        assert_eq!(up.exit.map(|x| x.2), Some("2R target"));
    }

    #[test]
    fn unfinished_candles_are_left_out() {
        let t0 = 1_796_960_700; // 09:15 IST
        let bars: Vec<Bar> = (0..12).map(|i| Bar { t: t0 + 60 * i, o: 1.0, h: 1.0, l: 1.0, c: 1.0, ..Default::default() }).collect();
        let c5 = fives(&bars, t0 + 60 * 11 + 30); // 09:26:30: 09:15 and 09:20 closed, 09:25 not
        assert_eq!(c5.iter().filter(|c| c.is_some()).count(), 2);
        assert_eq!(close_time(0), "09:20");
    }
}

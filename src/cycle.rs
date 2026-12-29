//! TIME CYCLES (view Y, signal 10, `nifty-terminal cycle-test`).
//!
//! The index's 15-minute candles are cut into blocks ("cycles") of CYCLE_LEN candles (default 25 = one trading day;
//! 43 until 19 Dec 2026),
//! counted from CYCLE_ANCHOR (default 28 Oct 2026 11:00), forwards and backwards, over trading days
//! only (25 candles a day). The idea being tested: the first 15-minute CLOSE beyond the previous
//! cycle's high (or low) starts a move that keeps going. The backtest also tries every other start
//! time and other lengths, so you can see whether the length / 28 Oct 11:00 is special (it isn't, much).
//! 25 replaced 43 because it held up from more start times on all three indices (NIFTY 96% of
//! starts made money vs 65%; BANKNIFTY 56% vs 37%; SENSEX 76% vs 58%) with twice the breaks.

use crate::{App, Bar};
use ratatui::{
    prelude::*,
    widgets::{Block, Cell, Paragraph, Row, Table, Wrap},
};
use std::collections::{BTreeSet, HashMap};

const GREEN: Color = Color::Rgb(80, 220, 120);
const RED: Color = Color::Rgb(240, 90, 90);
const GOLD: Color = Color::Rgb(240, 200, 80);
const BLUE: Color = Color::Rgb(150, 190, 255);
const DIM: Color = Color::Rgb(120, 120, 130);

pub const PER_DAY: i64 = 25; // 09:15 … 15:15
/// How long a break is followed: 16 candles = 4 hours.
pub const HOLD: usize = 16;

/// One 15-minute candle. `pos` = candles since the anchor (negative before it).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct C15 {
    pub t: i64,
    pub day: i64,
    pub k: i64,
    pub o: f64,
    pub h: f64,
    pub l: f64,
    pub c: f64,
    pub pos: i64,
    pub done: bool,
}

/// A first close beyond the previous cycle's high / low.
#[derive(Clone, Debug, PartialEq)]
pub struct Break {
    pub i: usize,
    pub up: bool,
    pub level: f64,
    pub cycle: i64,
    /// first later candle (within HOLD) that closed back through the level
    pub failed: Option<usize>,
}

fn ist_day(t: i64) -> i64 {
    (t + 19_800).div_euclid(86_400)
}
fn ist_min(t: i64) -> i64 {
    (t + 19_800).rem_euclid(86_400) / 60
}
pub fn hhmm(t: i64) -> String {
    let m = ist_min(t);
    format!("{:02}:{:02}", m / 60, m % 60)
}
pub fn date_of(day: i64) -> String {
    chrono::NaiveDate::from_num_days_from_ce_opt(day as i32 + 719_163).map(|d| d.format("%d %b").to_string()).unwrap_or_default()
}
fn day_of_date(s: &str) -> Option<i64> {
    let d = chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()?;
    Some(chrono::Datelike::num_days_from_ce(&d) as i64 - 719_163)
}

/// (length, anchor IST day, anchor candle 0..24) from CYCLE_LEN / CYCLE_ANCHOR ("YYYY-MM-DD HH:MM").
pub fn cfg() -> (i64, i64, i64) {
    let len = std::env::var("CYCLE_LEN").ok().and_then(|v| v.parse().ok()).filter(|n: &i64| *n >= 5).unwrap_or(25);
    let a = std::env::var("CYCLE_ANCHOR").unwrap_or_else(|_| "2026-10-28 11:00".into());
    let (d, hm) = a.split_once(' ').unwrap_or((&a, "09:15"));
    let day = day_of_date(d).unwrap_or(20_754);
    let (h, m) = hm.split_once(':').and_then(|(h, m)| Some((h.parse::<i64>().ok()?, m.parse::<i64>().ok()?))).unwrap_or((9, 15));
    (len, day, ((h * 60 + m - 555) / 15).clamp(0, PER_DAY - 1))
}

/// 15-minute candles (aligned to 09:15) from 1-minute bars. `now` decides which are finished.
pub fn to15(bars: &[Bar], now: i64) -> Vec<C15> {
    let mut out: Vec<C15> = Vec::new();
    for b in bars {
        let m = ist_min(b.t) - 555;
        if !(0..PER_DAY * 15).contains(&m) {
            continue;
        }
        let (day, k) = (ist_day(b.t), m / 15);
        match out.last_mut() {
            Some(c) if c.day == day && c.k == k => {
                (c.h, c.l, c.c) = (c.h.max(b.h), c.l.min(b.l), b.c);
            }
            _ => out.push(C15 { t: b.t - (m - 15 * k) * 60, day, k, o: b.o, h: b.h, l: b.l, c: b.c, pos: 0, done: false }),
        }
    }
    for c in &mut out {
        c.done = now >= c.t + 900;
    }
    out
}

/// Trading days we know of: the daily history file + whatever days the candles cover.
fn calendar(name: &str, extra: impl Iterator<Item = i64>) -> Vec<i64> {
    static CAL: std::sync::Mutex<Option<HashMap<String, BTreeSet<i64>>>> = std::sync::Mutex::new(None);
    let mut g = CAL.lock().unwrap();
    let map = g.get_or_insert_with(HashMap::new);
    let set = map.entry(name.to_string()).or_insert_with(|| {
        let txt = std::fs::read_to_string(format!("history/{name}-daily.json")).unwrap_or_default();
        let v: serde_json::Value = serde_json::from_str(&txt).unwrap_or_default();
        v.as_array().into_iter().flatten().filter_map(|r| day_of_date(r.get(0)?.as_str()?)).collect()
    });
    let mut s = set.clone();
    s.extend(extra);
    s.into_iter().collect()
}

/// Number every candle from the anchor, counting the candles that exist (like a chart's cycle
/// tool): days we hold count their own candles (a 5-candle special session counts 5), other
/// trading days count 25.
pub fn number(c: &mut [C15], cal: &[i64], anchor_day: i64, anchor_k: i64) {
    let mut cnt: HashMap<i64, i64> = HashMap::new();
    for x in c.iter() {
        *cnt.entry(x.day).or_insert(0) += 1;
    }
    let per = |d: i64| cnt.get(&d).copied().unwrap_or(PER_DAY);
    // candles before each day, from the first calendar day
    let mut off: HashMap<i64, i64> = HashMap::new();
    let mut run = 0;
    let mut days: Vec<i64> = cal.to_vec();
    days.extend(cnt.keys());
    days.push(anchor_day);
    days.sort();
    days.dedup();
    for d in days {
        off.insert(d, run);
        run += per(d);
    }
    // the anchor's place inside its day (its rank among that day's candles when we hold the day)
    let a_in = if cnt.contains_key(&anchor_day) { c.iter().filter(|x| x.day == anchor_day && x.k < anchor_k).count() as i64 } else { anchor_k };
    let a = off[&anchor_day] + a_in;
    let (mut day, mut i) = (i64::MIN, 0);
    for x in c.iter_mut() {
        if x.day != day {
            (day, i) = (x.day, 0);
        }
        x.pos = off[&x.day] + i - a;
        i += 1;
    }
}

pub fn cycle_of(pos: i64, len: i64) -> i64 {
    pos.div_euclid(len)
}

/// First 15-minute close beyond the previous cycle's high / low, once per direction per cycle.
/// The previous cycle must be complete in `c`.
pub fn breaks(c: &[C15], len: i64) -> Vec<Break> {
    let mut hi: HashMap<i64, (f64, f64, i64)> = HashMap::new(); // cycle → (high, low, candles)
    for x in c {
        let e = hi.entry(cycle_of(x.pos, len)).or_insert((f64::MIN, f64::MAX, 0));
        (e.0, e.1, e.2) = (e.0.max(x.h), e.1.min(x.l), e.2 + 1);
    }
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (i, x) in c.iter().enumerate() {
        if !x.done {
            continue;
        }
        let k = cycle_of(x.pos, len);
        let Some(&(ph, pl, n)) = hi.get(&(k - 1)) else { continue };
        if n < len {
            continue;
        }
        for (up, lvl) in [(true, ph), (false, pl)] {
            if (up && x.c > lvl || !up && x.c < lvl) && seen.insert((k, up)) {
                let failed = (i + 1..(i + 1 + HOLD).min(c.len())).find(|&j| c[j].done && if up { c[j].c < lvl } else { c[j].c > lvl });
                out.push(Break { i, up, level: lvl, cycle: k, failed });
            }
        }
    }
    out
}

/// High / low of one cycle in `c` (None when no candle of it is there).
pub fn range(c: &[C15], len: i64, k: i64) -> Option<(f64, f64)> {
    let it = c.iter().filter(|x| cycle_of(x.pos, len) == k);
    let (h, l) = it.fold((f64::MIN, f64::MAX), |a, x| (a.0.max(x.h), a.1.min(x.l)));
    (h > f64::MIN).then_some((h, l))
}

fn replay_days(name: &str) -> Vec<(String, Vec<Bar>)> {
    let mut files: Vec<String> = std::fs::read_dir("replays")
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|f| f.starts_with(&format!("{name}-")) && f.ends_with(".json"))
        .collect();
    files.sort();
    files
        .into_iter()
        .filter_map(|f| {
            let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(format!("replays/{f}")).ok()?).ok()?;
            let bars: Vec<Bar> = v["spot"]
                .as_array()?
                .iter()
                .filter_map(|b| {
                    let a = b.as_array()?;
                    Some(Bar { t: a[0].as_i64()?, o: a[1].as_f64()?, h: a[2].as_f64()?, l: a[3].as_f64()?, c: a[4].as_f64()?, ..Default::default() })
                })
                .collect();
            Some((v["date"].as_str()?.to_string(), bars))
        })
        .collect()
}

/// Every saved day of one index as numbered 15-minute candles (for the backtest).
pub fn saved_series(name: &str, anchor_day: i64, anchor_k: i64) -> Vec<C15> {
    let mut c: Vec<C15> = replay_days(name).iter().flat_map(|(_, b)| to15(b, i64::MAX)).collect();
    let cal = calendar(name, c.iter().map(|x| x.day));
    number(&mut c, &cal, anchor_day, anchor_k);
    c
}

/// The candles the screen and the signal use: earlier days from replays/ (cached per day) and the
/// app's own 1-minute index candles, today from the app. DEMO: only its own made-up days.
pub fn series(app: &App) -> Vec<C15> {
    // every saved day's 15-minute candles, read once per index (all of them: the count of candles
    // since the anchor needs the short special sessions too)
    static SAVED: std::sync::Mutex<Option<(String, Vec<C15>)>> = std::sync::Mutex::new(None);
    let now = crate::now().timestamp();
    let Some(last) = app.spot_bars.last() else { return Vec::new() };
    let today = ist_day(last.t);
    let name = crate::idx().name.to_lowercase();
    let mut prior: Vec<C15> = if app.mode == "DEMO" { Vec::new() } else {
        let mut g = SAVED.lock().unwrap();
        if g.as_ref().map(|x| x.0.as_str()) != Some(name.as_str()) {
            let days: Vec<C15> = replay_days(&name).iter().flat_map(|(_, b)| to15(b, i64::MAX)).collect();
            *g = Some((name.clone(), days));
        }
        g.as_ref().unwrap().1.iter().filter(|x| x.day < today).copied().collect()
    };
    // the app's own earlier days fill what replays/ doesn't have (live: Kite's 5-day warm-up)
    let have: BTreeSet<i64> = prior.iter().map(|x| x.day).collect();
    let mine = to15(&app.spot_bars, now);
    prior.extend(mine.iter().filter(|x| x.day < today && !have.contains(&x.day)).copied());
    prior.sort_by_key(|x| x.t);
    let mut todays: Vec<C15> = mine.into_iter().filter(|x| x.day == today).collect();
    let mut all = prior;
    all.append(&mut todays);
    let (len, ad, ak) = cfg();
    let _ = len;
    let cal = if app.mode == "DEMO" { all.iter().map(|x| x.day).collect::<BTreeSet<_>>().into_iter().collect() } else { calendar(&name, all.iter().map(|x| x.day)) };
    // DEMO: anchor so that today sits a little into a cycle
    let (ad, ak) = if app.mode == "DEMO" { (cal.first().copied().unwrap_or(today), 3) } else { (ad, ak) };
    number(&mut all, &cal, ad, ak);
    all
}

// ───────────── backtest numbers (reports/cycle-stats.json) ─────────────

fn stats() -> &'static Option<serde_json::Value> {
    static S: std::sync::OnceLock<Option<serde_json::Value>> = std::sync::OnceLock::new();
    S.get_or_init(|| crate::home::report("cycle-stats.json"))
}
fn st(path: &[&str]) -> Option<&'static serde_json::Value> {
    let ix = crate::idx().name.to_lowercase();
    let mut v = stats().as_ref()?.get(&ix)?;
    for p in path {
        v = v.get(*p)?;
    }
    Some(v)
}

pub fn draw(f: &mut Frame, area: Rect, app: &App) {
    let (len, ..) = cfg();
    let c = series(app);
    let [top, bottom] = Layout::vertical([Constraint::Min(14), Constraint::Length(11)]).areas(area);
    let [chart_a, side] = Layout::horizontal([Constraint::Percentage(60), Constraint::Percentage(40)]).areas(top);
    let Some(cur) = c.last().copied() else {
        f.render_widget(Paragraph::new("  no index candles yet").fg(DIM).block(Block::bordered().title(" TIME CYCLES ")), area);
        return;
    };
    let k = cycle_of(cur.pos, len);
    let prev = range(&c, len, k - 1);
    let brk = breaks(&c, len);
    let name = crate::idx().name;
    let start_c = c.iter().find(|x| cycle_of(x.pos, len) == k).copied();
    let in_cycle = cur.pos.rem_euclid(len) + 1;

    // ---- chart: one column per 15-minute candle, cycle starts as dotted lines
    let title = format!(" TIME CYCLES · {name} 15m · {len} candles per cycle (CYCLE_LEN) · cycle {k}, candle {in_cycle}/{len} ");
    let block = Block::bordered().title(title);
    let inner = block.inner(chart_a);
    f.render_widget(block, chart_a);
    let axis = 9u16;
    if inner.width > axis + 4 && inner.height > 4 {
        let plot = Rect { x: inner.x + axis, width: inner.width - axis, y: inner.y + 1, height: inner.height - 2 };
        let show = &c[c.len().saturating_sub(plot.width as usize)..];
        let mut hi = show.iter().map(|x| x.h).fold(f64::MIN, f64::max);
        let mut lo = show.iter().map(|x| x.l).fold(f64::MAX, f64::min);
        if let Some((ph, pl)) = prev {
            (hi, lo) = (hi.max(ph), lo.min(pl));
        }
        let span = (hi - lo).max(1.0);
        let rows = plot.height as f64;
        let y_of = |p: f64| plot.y + (((hi - p) / span) * (rows - 1.0)).round().clamp(0.0, rows - 1.0) as u16;
        let first = c.len() - show.len();
        let buf = f.buffer_mut();
        // previous cycle's high / low across the current cycle's columns
        for (i, x) in show.iter().enumerate() {
            let xx = plot.x + i as u16;
            if x.pos.rem_euclid(len) == 0 {
                for y in plot.y..plot.y + plot.height {
                    if let Some(cell) = buf.cell_mut((xx, y)) {
                        cell.set_symbol("┊").set_fg(Color::Rgb(90, 90, 110));
                    }
                }
                buf.set_string(xx, inner.y, format!("{} {}", date_of(x.day), hhmm(x.t)), Style::new().fg(DIM));
            }
            if cycle_of(x.pos, len) == k {
                if let Some((ph, pl)) = prev {
                    buf.set_string(xx, y_of(ph), "─", Style::new().fg(GREEN));
                    buf.set_string(xx, y_of(pl), "─", Style::new().fg(RED));
                }
            }
        }
        for (i, x) in show.iter().enumerate() {
            let xx = plot.x + i as u16;
            let col = if x.c >= x.o { GREEN } else { RED };
            for y in y_of(x.h)..=y_of(x.l) {
                if let Some(cell) = buf.cell_mut((xx, y)) {
                    cell.set_symbol("│").set_fg(col);
                }
            }
            for y in y_of(x.o.max(x.c))..=y_of(x.o.min(x.c)) {
                if let Some(cell) = buf.cell_mut((xx, y)) {
                    cell.set_symbol("█").set_fg(col);
                }
            }
        }
        for b in brk.iter().filter(|b| b.i >= first) {
            let xx = plot.x + (b.i - first) as u16;
            let x = c[b.i];
            let (y, s) = if b.up { (y_of(x.h).saturating_sub(1).max(plot.y), "▲") } else { ((y_of(x.l) + 1).min(plot.y + plot.height - 1), "▼") };
            let col = if b.failed.is_some() { GOLD } else if b.up { GREEN } else { RED };
            buf.set_string(xx, y, s, Style::new().fg(col).bold());
        }
        for p in [hi, (hi + lo) / 2.0, lo] {
            buf.set_string(inner.x, y_of(p), format!("{p:>8.0}"), Style::new().fg(DIM));
        }
        if let Some((ph, pl)) = prev {
            buf.set_string(inner.x, y_of(ph), format!("{ph:>8.0}"), Style::new().fg(Color::Black).bg(GREEN));
            buf.set_string(inner.x, y_of(pl), format!("{pl:>8.0}"), Style::new().fg(Color::Black).bg(RED));
        }
        buf.set_string(
            plot.x,
            inner.y + inner.height - 1,
            "┊ cycle start · ─ previous cycle's high (green) / low (red) · ▲▼ first 15m close beyond · gold = closed back",
            Style::new().fg(DIM),
        );
    }

    // ---- what it means
    let mut lines: Vec<(String, Color)> = Vec::new();
    let ends = start_c.map(|_| {
        let left = len - in_cycle;
        let d = (cur.k + left) / PER_DAY;
        let kk = (cur.k + left) % PER_DAY;
        format!("ends after {left} more candles (≈ {} trading day(s) on, {})", d, hhmm(555 * 60 - 19_800 + kk * 900))
    });
    lines.push((
        format!(
            "CYCLE {k}: started {} {} · candle {in_cycle} of {len} · {}",
            start_c.map(|s| date_of(s.day)).unwrap_or_default(),
            start_c.map(|s| hhmm(s.t)).unwrap_or_default(),
            ends.unwrap_or_default()
        ),
        Color::White,
    ));
    let px = cur.c;
    match prev {
        Some((ph, pl)) => {
            let at = if px > ph { ("ABOVE", GREEN) } else if px < pl { ("BELOW", RED) } else { ("INSIDE", GOLD) };
            lines.push((format!("PREVIOUS CYCLE: high {ph:.0} · low {pl:.0}. {name} {px:.0} is {} it.", at.0), at.1));
            let mine: Vec<&Break> = brk.iter().filter(|b| b.cycle == k).collect();
            if mine.is_empty() {
                lines.push((format!("No break yet this cycle. A 15-min CLOSE above {ph:.0} = buyers' break; below {pl:.0} = sellers'. A wick through doesn't count."), Color::White));
            }
            for b in mine {
                let x = c[b.i];
                let side = if b.up { "BUY (CE side)" } else { "SELL (PE side)" };
                let now_beyond = if b.up { px - b.level } else { b.level - px };
                match b.failed {
                    Some(j) => lines.push((
                        format!("{side}: closed {} {:.0} at {} {}, then a 15-min close back {} it at {}: FAILED. Exit.", if b.up { "above" } else { "below" }, b.level, date_of(x.day), hhmm(x.t + 900), if b.up { "below" } else { "above" }, hhmm(c[j].t + 900)),
                        GOLD,
                    )),
                    None => lines.push((
                        format!(
                            "{side}: 15-min close {:.0} {} {:.0} at {} {} ({:+.0} pts past). Now {now_beyond:+.0} from the level. Stay while no 15-min close back {} {:.0}.",
                            x.c,
                            if b.up { "above" } else { "below" },
                            b.level,
                            date_of(x.day),
                            hhmm(x.t + 900),
                            if b.up { x.c - b.level } else { b.level - x.c },
                            if b.up { "below" } else { "above" },
                            b.level
                        ),
                        if b.up { GREEN } else { RED },
                    )),
                }
            }
        }
        None => lines.push(("PREVIOUS CYCLE: not enough saved days to see it (needs the replays/ days or Kite's warm-up).".into(), DIM)),
    }
    if let (Some(a), Some(r)) = (st(&["all", "4h"]), st(&["rule"])) {
        lines.push((
            format!(
                "Backtest ({len}, saved days): 4h after a break it had kept going {:.0}% (avg {:+.0} pts, n {}). But {:.0}% closed back through the level first; exiting on that close, else after 4h: won {:.0}%, avg {:+.0} pts.",
                a["win"].as_f64().unwrap_or(0.0) * 100.0,
                a["avg"].as_f64().unwrap_or(0.0),
                a["n"].as_u64().unwrap_or(0),
                r["failed"].as_f64().unwrap_or(0.0) * 100.0,
                r["win"].as_f64().unwrap_or(0.0) * 100.0,
                r["avg"].as_f64().unwrap_or(0.0)
            ),
            BLUE,
        ));
    }
    if let (Some(rank), Some(n)) = (st(&["start_rank"]).and_then(|v| v.as_u64()), st(&["starts"]).and_then(|v| v.as_u64())) {
        lines.push((
            format!(
                "Is {len} / this start time special? Its start time ranked {rank} of {n}; {:.0}% of start times made money; on NIFTY every length from ½ to 1½ days (12–37 candles) made money from every start (docs/studies/cycle-sweep.md). The idea (close beyond the last block's range) matters, not the exact numbers.",
                st(&["starts_positive"]).and_then(|v| v.as_f64()).unwrap_or(0.0) * 100.0
            ),
            BLUE,
        ));
    }
    if stats().is_none() {
        lines.push((" (no backtest yet: run  nifty-terminal cycle-test)".into(), DIM));
    }
    lines.push(("Educational only, not investment advice.".into(), DIM));
    let lines: Vec<Line> = lines.into_iter().map(|(t, col)| Line::from(Span::styled(format!(" {t}"), Style::new().fg(col)))).collect();
    f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }).block(Block::bordered().title(" WHAT IT MEANS · cycle + backtest ")), side);

    // ---- recent breaks
    let head = Row::new(["WHEN", "", "LEVEL", "CLOSE", "PAST", "4h LATER", "CLOSED BACK?"]).style(Style::new().fg(DIM).bold());
    let rows: Vec<Row> = brk
        .iter()
        .rev()
        .take(8)
        .map(|b| {
            let x = c[b.i];
            let d = if b.up { 1.0 } else { -1.0 };
            let later = c.get(b.i + HOLD).filter(|y| y.done).map(|y| d * (y.c - x.c));
            Row::new(vec![
                Cell::from(format!("{} {}", date_of(x.day), hhmm(x.t + 900))),
                Cell::from(if b.up { "BUY ▲" } else { "SELL ▼" }).style(Style::new().fg(if b.up { GREEN } else { RED })),
                Cell::from(format!("{:.0}", b.level)),
                Cell::from(format!("{:.0}", x.c)),
                Cell::from(format!("{:+.0}", d * (x.c - b.level))),
                Cell::from(later.map(|v| format!("{v:+.0} pts")).unwrap_or("…".into())).style(Style::new().fg(match later {
                    Some(v) if v > 0.0 => GREEN,
                    Some(_) => RED,
                    None => DIM,
                })),
                Cell::from(match b.failed {
                    Some(j) => format!("yes, {} {}", date_of(c[j].day), hhmm(c[j].t + 900)),
                    None if c.len() > b.i + HOLD => "no: held".into(),
                    None => "not so far".into(),
                })
                .style(Style::new().fg(if b.failed.is_some() { GOLD } else { DIM })),
            ])
        })
        .collect();
    let w = [Constraint::Length(13), Constraint::Length(7), Constraint::Length(7), Constraint::Length(7), Constraint::Length(6), Constraint::Length(10), Constraint::Min(14)];
    f.render_widget(
        Table::new(rows, w).header(head).column_spacing(1).block(Block::bordered().title(" RECENT CYCLE BREAKS · time = the 15-min close ")),
        bottom,
    );
}

/// The break that completed on the 15-minute candle that just closed (for signal 10).
pub fn fresh_break(app: &App) -> Option<(Break, C15)> {
    let (len, ..) = cfg();
    let c = series(app);
    let last_done = c.iter().rposition(|x| x.done)?;
    let now = crate::now().timestamp();
    if now >= c[last_done].t + 900 + 120 {
        return None; // only right after the close
    }
    let b = breaks(&c, len).into_iter().rfind(|b| b.i == last_done)?;
    Some((b, c[last_done]))
}

/// "backtest: 4h kept going 67% …" for the signal's reasons.
pub fn signal_stat() -> Option<String> {
    let a = st(&["all", "4h"])?;
    let r = st(&["rule"])?;
    Some(format!(
        "backtest: 4h later kept going {:.0}% (n {}); exit on a close back through: won {:.0}%, avg {:+.0} pts",
        a["win"].as_f64()? * 100.0,
        a["n"].as_u64()?,
        r["win"].as_f64()? * 100.0,
        r["avg"].as_f64()?
    ))
}

// ───────────── backtest: nifty-terminal cycle-test ─────────────

#[derive(Default, Clone)]
struct Acc(Vec<f64>);
impl Acc {
    fn json(&self) -> serde_json::Value {
        let n = self.0.len();
        let avg = if n > 0 { self.0.iter().sum::<f64>() / n as f64 } else { 0.0 };
        let win = if n > 0 { self.0.iter().filter(|x| **x > 0.0).count() as f64 / n as f64 } else { 0.0 };
        serde_json::json!({"n": n, "avg": (avg * 10.0).round() / 10.0, "win": (win * 1000.0).round() / 1000.0})
    }
    fn txt(&self) -> String {
        let j = self.json();
        format!("{:.0}% · {:+.1} · n {}", j["win"].as_f64().unwrap_or(0.0) * 100.0, j["avg"].as_f64().unwrap_or(0.0), j["n"])
    }
}

/// (4h avg, 4h win, exit-rule total) for a list of breaks.
fn quick(c: &[C15], br: &[Break]) -> (f64, f64, f64, usize) {
    let r: Vec<f64> = br.iter().filter_map(|b| c.get(b.i + HOLD).map(|y| if b.up { y.c - c[b.i].c } else { c[b.i].c - y.c })).collect();
    let avg = if r.is_empty() { 0.0 } else { r.iter().sum::<f64>() / r.len() as f64 };
    let win = if r.is_empty() { 0.0 } else { r.iter().filter(|x| **x > 0.0).count() as f64 / r.len() as f64 };
    let tot: f64 = br.iter().filter_map(|b| rule_pnl(c, b)).sum();
    (avg, win, tot, br.len())
}

/// Exit on a 15-minute close back through the level, else after HOLD candles.
fn rule_pnl(c: &[C15], b: &Break) -> Option<f64> {
    let d = if b.up { 1.0 } else { -1.0 };
    let exit = match b.failed {
        Some(j) => c[j].c,
        None => c.get(b.i + HOLD)?.c,
    };
    Some(d * (exit - c[b.i].c))
}

fn median(mut v: Vec<f64>) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    v[v.len() / 2]
}

pub fn cycle_test() -> anyhow::Result<()> {
    use serde_json::{json, Map, Value};
    let (len, ad, ak) = cfg();
    let mut md = format!(
        "# Time-cycle backtest\n\nMade by `nifty-terminal cycle-test` from the saved days in replays/ (index 1-minute candles → 15-minute). Cycle = {len} candles of 15 minutes counted from {} (CYCLE_LEN / CYCLE_ANCHOR), trading days only. A break = the first 15-minute CLOSE beyond the previous cycle's high or low (once per direction per cycle). Moves are index points from that close, in the break's direction. Read by the CYCLE view (Y) and signal 10.\n\n",
        std::env::var("CYCLE_ANCHOR").unwrap_or_else(|_| "2026-10-28 11:00".into())
    );
    let mut out = Map::new();
    for ix in crate::ALL_INDICES {
        let name = ix.name.to_lowercase();
        let c = saved_series(&name, ad, ak);
        if c.len() < 4 * len as usize {
            continue;
        }
        let br = breaks(&c, len);
        let mut acc: HashMap<(&str, usize), Acc> = HashMap::new();
        let (mut failed, mut rule, mut held_ok, mut held_bad, mut late) = (0usize, Acc::default(), Acc::default(), Acc::default(), Acc::default());
        let drift = (c.last().unwrap().c - c[0].c) / (c.len() - 1) as f64;
        let mut beyond = Acc::default();
        for b in &br {
            let d = if b.up { 1.0 } else { -1.0 };
            let x = c[b.i];
            late.0.push(d * (x.c - b.level));
            for (h, key) in [(4usize, "1h"), (8, "2h"), (16, "4h"), (25, "1d")] {
                if let Some(y) = c.get(b.i + h) {
                    let side = if b.up { "buy" } else { "sell" };
                    acc.entry(("all", h)).or_default().0.push(d * (y.c - x.c));
                    acc.entry((side, h)).or_default().0.push(d * (y.c - x.c));
                    if key == "4h" {
                        beyond.0.push(d * (y.c - x.c) - d * h as f64 * drift);
                        if b.failed.is_some() {
                            held_bad.0.push(d * (y.c - x.c));
                        } else {
                            held_ok.0.push(d * (y.c - x.c));
                        }
                    }
                }
            }
            if c.len() > b.i + HOLD {
                failed += b.failed.is_some() as usize;
                if let Some(p) = rule_pnl(&c, b) {
                    rule.0.push(p);
                }
            }
        }
        // every other start time for this length, and other lengths
        let mut per_start = Vec::new();
        for off in 0..len {
            let mut cc = c.clone();
            for x in &mut cc {
                x.pos -= off;
            }
            per_start.push((off, quick(&cc, &breaks(&cc, len))));
        }
        let me = per_start[0].1;
        let rank = 1 + per_start.iter().filter(|x| x.1 .2 > me.2).count();
        let pos_share = per_start.iter().filter(|x| x.1 .2 > 0.0).count() as f64 / len as f64;
        let mut lens = Vec::new();
        for l in [20i64, 25, 30, 35, 40, 43, 45, 50, 55, 60, 70] {
            let step = (l / 15).max(1);
            let rs: Vec<(f64, f64, f64, usize)> = (0..l)
                .step_by(step as usize)
                .map(|off| {
                    let mut cc = c.clone();
                    for x in &mut cc {
                        x.pos -= off;
                    }
                    quick(&cc, &breaks(&cc, l))
                })
                .collect();
            lens.push((l, median(rs.iter().map(|r| r.0).collect()), median(rs.iter().map(|r| r.1).collect()), median(rs.iter().map(|r| r.2).collect()), median(rs.iter().map(|r| r.3 as f64).collect())));
        }
        let n_done = br.iter().filter(|b| c.len() > b.i + HOLD).count().max(1);
        let days = c.iter().map(|x| x.day).collect::<BTreeSet<_>>().len();
        md += &format!("## {} ({days} days, {} candles, {} breaks)\n\n| after the break | all | buys | sells |\n|---|---|---|---|\n", ix.name, c.len(), br.len());
        for (h, key) in [(4usize, "1 hour"), (8, "2 hours"), (16, "4 hours"), (25, "1 day")] {
            let g = |s: &str| acc.get(&(s, h)).cloned().unwrap_or_default().txt();
            md += &format!("| {key} | {} | {} | {} |\n", g("all"), g("buy"), g("sell"));
        }
        md += &format!(
            "\nThe index drifted {:+.1} pts per 4 hours over these days; 4h move beyond that drift: {}.\n\nClosed back through the level within 4 hours: {:.0}%. Those: 4h {} · never closed back: 4h {}. Entry was a median {:.0} pts past the level.\n\n**Rule: exit on a 15-min close back through the level, else after 4 hours:** {} · total {:+.0} pts.\n\n",
            16.0 * drift,
            beyond.txt(),
            failed as f64 / n_done as f64 * 100.0,
            held_bad.txt(),
            held_ok.txt(),
            median(late.0.clone()),
            rule.txt(),
            rule.0.iter().sum::<f64>()
        );
        md += &format!(
            "**Is the start time special?** Of all {len} start times for {len}-candle cycles, the configured one ranked {rank} by the rule's total ({:+.0} pts; median of all start times {:+.0}); {:.0}% of start times made money with the rule.\n\n| cycle length | 4h avg (median over start times) | 4h win | rule total | breaks |\n|---|---|---|---|---|\n",
            me.2,
            median(per_start.iter().map(|x| x.1 .2).collect()),
            pos_share * 100.0
        );
        for (l, a, w, t, n) in &lens {
            md += &format!("| {l}{} | {a:+.1} | {:.0}% | {t:+.0} | {n:.0} |\n", if *l == len { " ←" } else { "" }, w * 100.0);
        }
        md += "\n";
        let aj = |s: &str, h: usize| acc.get(&(s, h)).cloned().unwrap_or_default().json();
        out.insert(
            name,
            json!({
                "days": days, "breaks": br.len(), "drift_4h": (16.0 * drift * 10.0).round() / 10.0,
                "all": {"1h": aj("all", 4), "2h": aj("all", 8), "4h": aj("all", 16), "1d": aj("all", 25)},
                "buy": {"4h": aj("buy", 16)}, "sell": {"4h": aj("sell", 16)},
                "beyond_drift_4h": beyond.json(),
                "rule": {"failed": (failed as f64 / n_done as f64 * 1000.0).round() / 1000.0, "win": rule.json()["win"], "avg": rule.json()["avg"], "n": rule.0.len(), "total": rule.0.iter().sum::<f64>().round()},
                "start_rank": rank, "starts": len, "starts_positive": (pos_share * 1000.0).round() / 1000.0,
                "lengths": lens.iter().map(|(l, a, w, t, n)| json!({"len": l, "avg4h": (a * 10.0).round() / 10.0, "win4h": (w * 1000.0).round() / 1000.0, "rule_total": t.round(), "n": n})).collect::<Vec<_>>(),
            }),
        );
    }
    md += "Small samples (one break every ~2 days). Educational only, not investment advice.\n";
    std::fs::create_dir_all("reports")?;
    std::fs::write("reports/cycle-stats.json", serde_json::to_string_pretty(&Value::Object(out))?)?;
    std::fs::write("reports/cycle-backtest.md", &md)?;
    println!("{md}\nwrote reports/cycle-stats.json + reports/cycle-backtest.md");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c15(day: i64, k: i64, h: f64, l: f64, c: f64) -> C15 {
        C15 { t: day * 86_400 - 19_800 + 555 * 60 + k * 900, day, k, o: c, h, l, c, pos: 0, done: true }
    }

    #[test]
    fn numbering_counts_trading_days_only() {
        // day 100 complete (25), day 101 a 5-candle special session, day 102 not held (25), day 103
        let mut c: Vec<C15> = (0..25).map(|k| c15(100, k, 1.0, 1.0, 1.0)).collect();
        c.extend((0..5).map(|k| c15(101, k, 1.0, 1.0, 1.0)));
        c.push(c15(103, 0, 1.0, 1.0, 1.0));
        number(&mut c, &[100, 101, 102, 103], 100, 7);
        assert_eq!((c[0].pos, c[24].pos, c[25].pos, c[29].pos, c[30].pos), (-7, 17, 18, 22, 48));
    }

    #[test]
    fn first_close_beyond_the_previous_cycle() {
        // cycles of 3: [10,11,12] high 12 low 9, then a wick above 12 (no), a close above (yes), again (no)
        let mut c = vec![c15(1, 0, 12.0, 9.0, 10.0), c15(1, 1, 11.0, 10.0, 11.0), c15(1, 2, 12.0, 10.0, 12.0)];
        c.push(c15(1, 3, 13.0, 11.0, 11.5)); // wick only
        c.push(c15(1, 4, 13.0, 12.0, 12.5)); // close above 12 → BUY
        c.push(c15(1, 5, 14.0, 12.0, 13.5)); // second close above: not a new break
        c.push(c15(1, 6, 14.0, 11.0, 11.0)); // next cycle: prev = [11.5,12.5,13.5] range 11..14 → close 11 not below 11
        for (i, x) in c.iter_mut().enumerate() {
            x.pos = i as i64;
        }
        let b = breaks(&c, 3);
        assert_eq!(b.len(), 1, "{b:?}");
        assert!(b[0].up && b[0].i == 4 && b[0].level == 12.0);
        assert_eq!(b[0].failed, Some(6), "the close back at 11 < 12 is the failure");
    }

    #[test]
    fn to15_groups_minutes() {
        let t0 = 20_000 * 86_400 - 19_800 + 555 * 60;
        let bars: Vec<Bar> = (0..31).map(|i| Bar { t: t0 + i * 60, o: i as f64, h: i as f64 + 1.0, l: i as f64, c: i as f64, ..Default::default() }).collect();
        let c = to15(&bars, t0 + 1_800);
        assert_eq!(c.len(), 3);
        assert_eq!((c[0].o, c[0].h, c[0].c, c[0].done), (0.0, 15.0, 14.0, true));
        assert!(c[1].done && !c[2].done);
    }

    #[test]
    fn draws_in_demo() {
        let (expiry, contracts, _) = crate::kite::demo_chain();
        let mut app = App::new("DEMO", expiry, contracts, 25_960.0);
        let day = ist_day(crate::now().timestamp()) - 1;
        let t0 = day * 86_400 - 19_800 + 555 * 60;
        app.spot_bars = (0..300).map(|i| Bar { t: t0 + i * 60, o: 25_900.0 + i as f64, h: 25_905.0 + i as f64, l: 25_895.0 + i as f64, c: 25_901.0 + i as f64, ..Default::default() }).collect();
        let backend = ratatui::backend::TestBackend::new(180, 46);
        let mut term = ratatui::Terminal::new(backend).unwrap();
        term.draw(|f| draw(f, f.area(), &app)).unwrap();
        let txt: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        assert!(txt.contains("TIME CYCLES") && txt.contains("WHAT IT MEANS"), "{txt}");
    }
}

#[cfg(test)]
mod debug {
    #[test]
    #[ignore] // DAY=2026-12-10 cargo test --release cycle_debug -- --ignored --nocapture
    fn cycle_debug() {
        let (len, ad, ak) = super::cfg();
        let c = super::saved_series("nifty", ad, ak);
        let day = std::env::var("DAY").unwrap_or_else(|_| "2026-12-10".into());
        let d = super::day_of_date(&day).unwrap();
        for b in super::breaks(&c, len).iter().filter(|b| (c[b.i].day - d).abs() <= 3) {
            let x = c[b.i];
            println!("{} {} cycle {} pos {} {} level {:.0} close {:.0} failed {:?}", super::date_of(x.day), super::hhmm(x.t), b.cycle, x.pos, if b.up { "BUY" } else { "SELL" }, b.level, x.c, b.failed.map(|j| super::hhmm(c[j].t)));
        }
        for k in [15, 16, 17, 18] {
            let s = c.iter().find(|x| super::cycle_of(x.pos, len) == k).unwrap();
            println!("cycle {k} starts {} {} range {:?}", super::date_of(s.day), super::hhmm(s.t), super::range(&c, len, k));
        }
    }
}

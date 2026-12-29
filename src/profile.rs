//! PROFILE view (H): volume at price.
//!
//! Left: the future's volume profile (today, or `t` the last 5 days + today): POC = busiest
//! price, VAH / VAL = the edges of the value area (70% of the volume), HVN / LVN = busy / thin
//! prices, yesterday's POC / VAH / VAL / high / low, VWAP, day high / low, OI walls.
//! Right: what it means, with the backtest numbers (profile-test, breakout-test, session-test).
//! Bottom: the volume profile of four options near the money (kept from ticks: Kite has no
//! option volume-at-price history), with each one's POC, value area, VWAP and price.

use crate::studies::{self, ist_min, nodes, profile};
use crate::{App, Bar, Contract, Tick};
use ratatui::prelude::*;
use ratatui::widgets::*;
use std::collections::{BTreeMap, HashMap};

const RED: Color = Color::Rgb(235, 90, 90);
const GREEN: Color = Color::Rgb(80, 210, 120);
const DIM: Color = Color::DarkGray;
const GOLD: Color = Color::Rgb(240, 200, 80);
const BLUE: Color = Color::Rgb(150, 190, 255);
const VA: Color = Color::Rgb(90, 140, 220);
const OUT: Color = Color::Rgb(85, 95, 110);
const MAG: Color = Color::Rgb(220, 130, 230);

/// Yesterday (the last saved day before today) and the 5-day composite.
#[derive(Clone, Debug)]
pub struct Prior {
    pub date: String,
    pub poc: f64,
    pub val: f64,
    pub vah: f64,
    pub high: f64,
    pub low: f64,
    /// Volume at price over the last saved days (not today), bucket → volume.
    pub comp: BTreeMap<i64, f64>,
    pub comp_days: usize,
    /// Yesterday's final VWAP in SPOT terms (future typical price − that minute's basis), so it
    /// survives a contract roll; add today's basis to draw it on the future.
    pub vwap_spot: Option<f64>,
}

#[derive(Default)]
pub struct ProfState {
    /// `t`: the 5-day composite instead of today only.
    pub composite: bool,
    /// token → (price × 20 → volume, last cumulative volume seen)
    pub opt: HashMap<u32, (BTreeMap<i64, f64>, u32)>,
    prior: std::sync::Mutex<Option<(i64, Option<Prior>)>>,
}

impl App {
    /// Every option tick: add the volume traded since the last tick at its price.
    pub fn track_opt_profile(&mut self, t: &Tick) {
        if t.ltp <= 0.0 {
            return;
        }
        let e = self.pf.opt.entry(t.token).or_insert_with(|| (BTreeMap::new(), t.volume));
        if t.volume > e.1 {
            *e.0.entry((t.ltp * 20.0).round() as i64).or_insert(0.0) += (t.volume - e.1) as f64;
        }
        e.1 = t.volume;
    }

    /// Demo: each option's profile from the made-up 3 hours of history.
    pub fn seed_demo_opt_profile(&mut self, premium: impl Fn(&Contract, f64) -> f64) {
        let spots: Vec<f64> = self.spot_hist.iter().map(|x| x.1).collect();
        let w = crate::idx().lot as f64 * 200.0;
        for r in &self.rows {
            for c in [&r.ce, &r.pe].into_iter().flatten() {
                let mut p = BTreeMap::new();
                for (i, s) in spots.iter().enumerate() {
                    // more volume in the first hour and near the close, like a real day
                    let k = 1.0 + 0.8 * (-(i as f64) / 60.0).exp();
                    *p.entry((premium(c, *s) * 20.0).round() as i64).or_insert(0.0) += w * k;
                }
                self.pf.opt.insert(c.token, (p, 0));
            }
        }
    }
}

fn today(app: &App) -> &[Bar] {
    let b = &app.fut_bars;
    let Some(last) = b.last() else { return b };
    let day = (last.t + 19_800).div_euclid(86_400);
    &b[b.partition_point(|x| (x.t + 19_800).div_euclid(86_400) < day)..]
}

fn bars_of(v: &serde_json::Value) -> Vec<Bar> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|b| {
            let a = b.as_array()?;
            Some(Bar { t: a[0].as_i64()?, o: a[1].as_f64()?, h: a[2].as_f64()?, l: a[3].as_f64()?, c: a[4].as_f64()?, vol: a.get(5).and_then(|v| v.as_u64()).unwrap_or(0), buy: 0, sell: 0 })
        })
        .collect()
}

/// Yesterday + composite from replays/<index>-<date>.json (days before `day`).
pub fn load_prior(day: i64, step: f64) -> Option<Prior> {
    let date = chrono::NaiveDate::from_num_days_from_ce_opt(day as i32 + 719_163)?.format("%Y-%m-%d").to_string();
    let name = crate::idx().name.to_lowercase();
    let mut files: Vec<String> = std::fs::read_dir("replays")
        .ok()?
        .flatten()
        .filter_map(|e| e.file_name().to_str().map(String::from))
        .filter(|f| f.starts_with(&format!("{name}-")) && f.ends_with(".json") && f[name.len() + 1..f.len() - 5] < *date)
        .collect();
    files.sort();
    let last5: Vec<String> = files.iter().rev().take(5).cloned().collect();
    let mut comp = BTreeMap::new();
    let mut y: Option<Prior> = None;
    for (i, f) in last5.iter().enumerate() {
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(format!("replays/{f}")).ok()?).ok()?;
        let b = bars_of(&v["fut"]["bars"]);
        if b.len() < 30 {
            continue;
        }
        let p = profile(&b, step);
        for (k, x) in &p {
            *comp.entry(*k).or_insert(0.0) += x;
        }
        if i == 0 {
            let (poc, val, vah) = studies::va_prices(&p, step)?;
            let high = b.iter().map(|x| x.h).fold(f64::MIN, f64::max);
            let low = b.iter().map(|x| x.l).fold(f64::MAX, f64::min);
            let vwap_spot = spot_vwap(&b, &bars_of(&v["spot"]));
            y = Some(Prior { date: v["date"].as_str().unwrap_or("").into(), poc, val, vah, high, low, comp: BTreeMap::new(), comp_days: 0, vwap_spot });
        }
    }
    let mut y = y?;
    y.comp_days = last5.len();
    y.comp = comp;
    Some(y)
}

/// Demo: a made-up yesterday (today's shape, 0.35% lower), so the view has prior levels.
fn demo_prior(bars: &[Bar], step: f64) -> Option<Prior> {
    let shift = |b: &Bar, k: f64| Bar { h: b.h * k, l: b.l * k, c: b.c * k, o: b.o * k, ..*b };
    let y: Vec<Bar> = bars.iter().map(|b| shift(b, 0.9965)).collect();
    let p = profile(&y, step);
    let (poc, val, vah) = studies::va_prices(&p, step)?;
    let mut comp = p.clone();
    for k in [0.991, 0.995, 1.002] {
        for (b, x) in profile(&bars.iter().map(|b| shift(b, k)).collect::<Vec<_>>(), step) {
            *comp.entry(b).or_insert(0.0) += x;
        }
    }
    Some(Prior {
        date: "yesterday (demo)".into(),
        poc,
        val,
        vah,
        high: y.iter().map(|x| x.h).fold(f64::MIN, f64::max),
        low: y.iter().map(|x| x.l).fold(f64::MAX, f64::min),
        comp,
        comp_days: 4,
        vwap_spot: spot_vwap(&y, &[]).map(|v| v - crate::kite::demo_basis()),
    })
}

/// A day's VWAP in spot terms: each future candle's typical price minus the basis at its close
/// (spot close at the candle's last minute). With no spot candles, the future's own VWAP.
pub fn spot_vwap(fut: &[Bar], spot: &[Bar]) -> Option<f64> {
    let sp: HashMap<i64, f64> = spot.iter().map(|b| (b.t, b.c)).collect();
    let (mut pv, mut v) = (0.0, 0.0);
    for (i, b) in fut.iter().enumerate() {
        let len = fut.get(i + 1).map(|n| n.t - b.t).filter(|d| *d > 0 && *d <= 900).unwrap_or(60);
        let basis = if spot.is_empty() { 0.0 } else {
            match sp.get(&(b.t + len - 60)).or_else(|| sp.get(&b.t)) {
                Some(c) => b.c - c,
                None => continue,
            }
        };
        pv += ((b.h + b.l + b.c) / 3.0 - basis) * b.vol as f64;
        v += b.vol as f64;
    }
    (v > 0.0).then(|| pv / v)
}

/// Yesterday's levels for the day on screen (cached; from replays/, or made up in DEMO).
pub fn yesterday(app: &App) -> Option<Prior> {
    let bars = today(app);
    if bars.is_empty() {
        return None;
    }
    prior(app, bars, crate::profile_step())
}

fn prior(app: &App, bars: &[Bar], step: f64) -> Option<Prior> {
    let day = (bars.last()?.t + 19_800).div_euclid(86_400);
    let mut g = app.pf.prior.lock().ok()?;
    if g.as_ref().map(|x| x.0) != Some(day) {
        let open = bars[0].o;
        let real = load_prior(day, step).filter(|p| (p.poc / open - 1.0).abs() < 0.04);
        let p = if real.is_none() && app.mode == "DEMO" { demo_prior(bars, step) } else { real };
        *g = Some((day, p));
    }
    g.as_ref()?.1.clone()
}

pub fn fmt_vol(v: f64) -> String {
    if v >= 1e7 {
        format!("{:.1}Cr", v / 1e7)
    } else if v >= 1e5 {
        format!("{:.1}L", v / 1e5)
    } else if v >= 1e3 {
        format!("{:.0}K", v / 1e3)
    } else {
        format!("{v:.0}")
    }
}

/// A horizontal bar `frac` of `w` cells wide, in eighths.
fn bar(frac: f64, w: usize) -> String {
    let e = (frac.clamp(0.0, 1.0) * w as f64 * 8.0).round() as usize;
    let mut s = "█".repeat(e / 8);
    if e % 8 > 0 {
        s.push(['▏', '▎', '▍', '▌', '▋', '▊', '▉'][e % 8 - 1]);
    }
    let len = s.chars().count();
    s + &" ".repeat(w.saturating_sub(len))
}

/// Profile rows for display: `rows` rows from the top price down, grouping buckets.
/// Returns (row's low price, row's high price, volume) top first.
fn group(p: &BTreeMap<i64, f64>, step: f64, lo: f64, hi: f64, rows: usize) -> Vec<(f64, f64, f64)> {
    let (k0, k1) = ((lo / step).floor() as i64, (hi / step).floor() as i64);
    let g = (((k1 - k0 + 1) as f64) / rows.max(1) as f64).ceil().max(1.0) as i64;
    let mut out = Vec::new();
    let mut top = k1;
    while top >= k0 && out.len() < rows {
        let bot = top - g + 1;
        let v: f64 = p.range(bot..=top).map(|(_, x)| x).sum();
        out.push((bot as f64 * step, (top + 1) as f64 * step, v));
        top = bot - 1;
    }
    out
}

pub fn draw(f: &mut Frame, area: Rect, app: &App) {
    let bars = today(app);
    let step = crate::profile_step();
    if bars.len() < 2 {
        let msg = "  no futures candles yet: the PROFILE view fills from the first minutes of trading.";
        f.render_widget(Paragraph::new(msg).block(Block::bordered().title(" PROFILE · volume at price ")), area);
        return;
    }
    let [top, bottom] = Layout::vertical([Constraint::Min(14), Constraint::Length(13)]).areas(area);
    let [ladder_a, side] = Layout::horizontal([Constraint::Percentage(47), Constraint::Percentage(53)]).areas(top);

    let fut = bars.last().unwrap().c;
    let tp = profile(bars, step);
    let tva = studies::va_prices(&tp, step);
    let pr = prior(app, bars, step);
    let mut comp = tp.clone();
    if app.pf.composite {
        if let Some(p) = &pr {
            for (k, x) in &p.comp {
                *comp.entry(*k).or_insert(0.0) += x;
            }
        }
    }
    let shown = if app.pf.composite { &comp } else { &tp };
    let sva = studies::va_prices(shown, step);
    let (hvn, lvn) = nodes(shown);
    let (dh, dl) = (bars.iter().map(|b| b.h).fold(f64::MIN, f64::max), bars.iter().map(|b| b.l).fold(f64::MAX, f64::min));
    let (pv, v) = bars.iter().fold((0.0, 0.0), |a, b| (a.0 + (b.h + b.l + b.c) / 3.0 * b.vol as f64, a.1 + b.vol as f64));
    let vwap = if v > 0.0 { pv / v } else { fut };
    let basis = fut - app.spot;
    let yv = crate::vwapview::yday_vwap(app);
    let (cw, pw) = app.oi_walls();

    // ---- the price ladder
    let inner_h = ladder_a.height.saturating_sub(3) as usize;
    let near = |x: f64| (x / fut - 1.0).abs() < 0.012;
    let mut lo = dl.min(fut);
    let mut hi = dh.max(fut);
    if let Some(p) = &pr {
        for x in [p.poc, p.val, p.vah, p.high, p.low] {
            if near(x) {
                lo = lo.min(x);
                hi = hi.max(x);
            }
        }
    }
    if app.pf.composite {
        if let (Some(a), Some(b)) = (shown.keys().next(), shown.keys().last()) {
            lo = lo.min((*a as f64 * step).max(fut * 0.985));
            hi = hi.max(((*b + 1) as f64 * step).min(fut * 1.015));
        }
    }
    let (lo, hi) = (lo - step, hi + step);
    let rows = group(shown, step, lo, hi, inner_h);
    let maxv = rows.iter().map(|r| r.2).fold(0.0, f64::max).max(1.0);
    let wbar = (ladder_a.width as usize).saturating_sub(2 + 8 + 7 + 30).max(8);
    let mut lines: Vec<Line> = vec![Line::from(Span::styled(
        format!(" {:<7} {:<w$} {:>6}  levels", "FUT", "volume at this price", "vol", w = wbar),
        Style::new().fg(DIM),
    ))];
    for &(a, b, vol) in &rows {
        let inr = |x: f64| x >= a && x < b;
        let mut tags: Vec<(String, Color)> = Vec::new();
        if inr(fut) {
            tags.push((format!("◀ FUT {fut:.0}"), Color::White));
        }
        if let Some((poc, val, vah)) = sva {
            if inr(poc) {
                tags.push(("◆ POC".into(), GOLD));
            }
            if inr(vah - 0.01) {
                tags.push(("VAH".into(), VA));
            }
            if inr(val) {
                tags.push(("VAL".into(), VA));
            }
        }
        if inr(vwap) {
            tags.push(("VWAP".into(), BLUE));
        }
        if hvn.iter().any(|k| inr(*k as f64 * step + step / 2.0)) {
            tags.push(("HVN".into(), Color::White));
        }
        if lvn.iter().any(|k| inr(*k as f64 * step + step / 2.0)) {
            tags.push(("LVN".into(), MAG));
        }
        if inr(dh) {
            tags.push(("day H".into(), GREEN));
        }
        if inr(dl) {
            tags.push(("day L".into(), RED));
        }
        if let Some(p) = &pr {
            for (x, t) in [(p.poc, "y-POC"), (p.vah, "y-VAH"), (p.val, "y-VAL"), (p.high, "y-H"), (p.low, "y-L")] {
                if inr(x) {
                    tags.push((t.into(), DIM));
                }
            }
        }
        if yv.is_some_and(|y| inr(y)) {
            tags.push(("y-VWAP".into(), BLUE));
        }
        if let Some(w) = cw.filter(|w| inr(w + basis)) {
            tags.push((format!("CALL WALL {w:.0}"), RED));
        }
        if let Some(w) = pw.filter(|w| inr(w + basis)) {
            tags.push((format!("PUT WALL {w:.0}"), GREEN));
        }
        let in_va = sva.is_some_and(|(_, val, vah)| b > val && a < vah);
        let is_poc = sva.is_some_and(|(poc, ..)| inr(poc));
        let col = if is_poc { GOLD } else if in_va { VA } else { OUT };
        let mut spans = vec![
            Span::styled(format!(" {:<7.0} ", a), if inr(fut) { Style::new().fg(Color::White).bold() } else { Style::new().fg(DIM) }),
            Span::styled(bar(vol / maxv, wbar), Style::new().fg(col)),
            Span::styled(format!(" {:>6}  ", if vol >= 0.5 { fmt_vol(vol) } else { String::new() }), Style::new().fg(DIM)),
        ];
        for (t, c) in tags {
            spans.push(Span::styled(format!("{t} "), Style::new().fg(c).bold()));
        }
        lines.push(Line::from(spans));
    }
    let title = format!(
        " PROFILE · {} · future, {:.0}-pt rows · t: today / 5-day · spot = fut − {basis:.0} ",
        if app.pf.composite { format!("{} days + today", pr.as_ref().map(|p| p.comp_days).unwrap_or(0)) } else { "today".into() },
        rows.first().map(|r| r.1 - r.0).unwrap_or(step)
    );
    f.render_widget(Paragraph::new(lines).block(Block::bordered().title(title)), ladder_a);

    // ---- what it means
    let mut w: Vec<Line> = Vec::new();
    let mut say = |t: String, c: Color| w.push(Line::from(Span::styled(format!(" {t}"), Style::new().fg(c))));
    if let Some((poc, val, vah)) = tva {
        let (txt, c) = if fut > vah {
            (format!("FUT {fut:.0} is ABOVE today's value ({val:.0}–{vah:.0}, POC {poc:.0}): buyers are paying up. A dip back to VAH {vah:.0} is the first test."), GREEN)
        } else if fut < val {
            (format!("FUT {fut:.0} is BELOW today's value ({val:.0}–{vah:.0}, POC {poc:.0}): sellers are pushing. A bounce to VAL {val:.0} is the first test."), RED)
        } else {
            (format!("FUT {fut:.0} is INSIDE today's value ({val:.0}–{vah:.0}, POC {poc:.0}): two-way trade. The edges are where the day decides."), Color::White)
        };
        say(txt, c);
    }
    let ps = studies::profile_stats();
    if let Some(p) = &pr {
        let o = bars[0].o;
        let at = if o > p.vah { "above" } else if o < p.val { "below" } else { "inside" };
        let mut t = format!("Opened {o:.0}, {at} yesterday's value ({}: {:.0}–{:.0}, POC {:.0}).", p.date, p.val, p.vah, p.poc);
        if let Some(r) = ps.and_then(|s| s["open"].get(at)) {
            let n = r["n"].as_u64().unwrap_or(0).max(1) as f64;
            let g = |k: &str| r[k].as_u64().unwrap_or(0) as f64 * 100.0 / n;
            t += &format!(" Backtest: such days closed above it {:.0}% · inside {:.0}% · below {:.0}% (n {n:.0}).", g("above"), g("inside"), g("below"));
        }
        say(t, if at == "above" { GREEN } else if at == "below" { RED } else { Color::White });
    }
    // levels just above and below
    let mut lv: Vec<(f64, String)> = Vec::new();
    if let Some((poc, val, vah)) = tva {
        lv.extend([(poc, "POC".to_string()), (val, "VAL".into()), (vah, "VAH".into())]);
    }
    if let Some(p) = &pr {
        lv.extend([(p.poc, "y-POC".to_string()), (p.val, "y-VAL".into()), (p.vah, "y-VAH".into()), (p.high, "y-high".into()), (p.low, "y-low".into())]);
    }
    if let Some(y) = yv {
        lv.push((y, "y-VWAP".into()));
    }
    for k in &hvn {
        lv.push((*k as f64 * step + step / 2.0, "HVN (busy: slows price)".into()));
    }
    for k in &lvn {
        lv.push((*k as f64 * step + step / 2.0, "LVN (thin: price moves fast)".into()));
    }
    lv.push((vwap, "VWAP".into()));
    let pick = |above: bool| -> String {
        let mut v: Vec<&(f64, String)> = lv.iter().filter(|(x, _)| if above { *x > fut + 1.0 } else { *x < fut - 1.0 }).collect();
        v.sort_by(|a, b| (a.0 - fut).abs().total_cmp(&(b.0 - fut).abs()));
        v.iter().take(3).map(|(x, n)| format!("{n} {x:.0} ({:+.0})", x - fut)).collect::<Vec<_>>().join(" · ")
    };
    say(format!("ABOVE: {}", pick(true)), GREEN);
    say(format!("BELOW: {}", pick(false)), RED);
    if let Some(s) = ps {
        let g = |k: &str| s["levels"].get(k).and_then(|x| Some((x[0].as_u64()?, x[1].as_u64()?)));
        if let (Some(a), Some(b), Some(c), Some(r)) = (g("yesterday's POC"), g("yesterday's VAH"), g("yesterday's VAL"), g("random level (control)")) {
            let pc = |x: (u64, u64)| x.0 as f64 * 100.0 / x.1.max(1) as f64;
            say(
                format!(
                    "Backtest: yesterday's POC / VAH / VAL held {:.0}% / {:.0}% / {:.0}% of first tests vs {:.0}% for random prices (n {}): reference points, not walls.",
                    pc(a), pc(b), pc(c), pc(r), a.1 + b.1 + c.1
                ),
                BLUE,
            );
        }
        if let Some((h, n)) = s["r80"].as_array().and_then(|x| Some((x[0].as_u64()?, x[1].as_u64()?))) {
            say(format!("The \"80% rule\" (back inside yesterday's value → crosses it) worked {h} of {n} times here. Don't count on it."), BLUE);
        }
    }
    // breakouts of the day's high / low
    let brk = studies::live_breaks(bars);
    for br in brk.iter().rev().take(2) {
        let dir = if br.up { "HIGH" } else { "LOW" };
        let best = br.best.0;
        let high = br.vol.is_some_and(|v| v >= 1.5);
        let vol = br.vol.map(|v| format!(", volume {v:.1}×")).unwrap_or_default();
        let m = ist_min(bars[br.at].t);
        let st = studies::bo_row("day's H/L", best, if high { "high volume" } else { "normal volume" });
        let (t, c) = if let Some(j) = br.failed {
            let fm = ist_min(bars[j].t);
            (format!("DAY {dir} {:.0} broken {:02}:{:02}{vol} → closed back {} it at {:02}:{:02}: FAILED.", br.level, m / 60, m % 60, if br.up { "below" } else { "above" }, fm / 60, fm % 60), DIM)
        } else if matches!(best, "2×15m close" | "retest") {
            let what = if best == "retest" { "retest held" } else { "two 15-min closes beyond" };
            let n = st.map(|(n, _, h, r, wn)| format!(": held {h:.0}%, {r:+.1} bp in 1h, win {wn:.0}% (n {n})")).unwrap_or_default();
            (format!("DAY {dir} {:.0} BREAK CONFIRMED ({what}{vol}){n}. Signal 9 BREAKOUT.", br.level), if br.up { GREEN } else { RED })
        } else {
            let n = st.map(|(n, b, ..)| format!(" {b:.0}% of these came back within 15 min (n {n})."));
            (format!("DAY {dir} {:.0} broken {:02}:{:02}, {best} only{vol}.{} Wait for a retest or two 15-min closes.", br.level, m / 60, m % 60, n.unwrap_or_default()), GOLD)
        };
        say(t, c);
    }
    if brk.is_empty() {
        if let Some((n, b, ..)) = studies::bo_row("day's H/L", "1×1m close", "normal volume") {
            say(format!("Day high / low not broken yet. When it is: one 1-min close beyond came back {b:.0}% of the time (n {n}); wait for a retest or two 15-min closes."), DIM);
        }
    }
    // the trend-side ATM option against its own value area
    if !app.rows.is_empty() {
        let up = fut >= vwap;
        let r = &app.rows[app.atm_index()];
        if let Some(con) = if up { &r.ce } else { &r.pe } {
            if let Some((ltp, (poc, val, vah))) = opt_va(app, con) {
                let pos = if ltp > vah { "above VAH" } else if ltp < val { "below VAL" } else { "inside value" };
                let st = ps.and_then(|s| s["opt"].get(format!("trend side|{pos}")));
                let bt = st.map(|x| format!(" Backtest: {:+.1}% an hour later, up {:.0}% (n {}).", x["avg"].as_f64().unwrap_or(0.0), x["up"].as_f64().unwrap_or(0.0) * 100.0 / x["n"].as_f64().unwrap_or(1.0).max(1.0), x["n"]));
                say(
                    format!("{:.0} {} ₹{ltp:.1} is {pos} of its own volume (POC ₹{poc:.1}, value ₹{val:.1}–{vah:.1}).{}", r.strike, if up { "CE" } else { "PE" }, bt.unwrap_or_default()),
                    if pos == "above VAH" { RED } else if pos == "inside value" { GREEN } else { GOLD },
                );
            }
        }
    }
    // session
    if let Some(s) = studies::session_stats().and_then(|s| s.get(crate::idx().name.to_lowercase())) {
        let day = chrono::NaiveDate::from_num_days_from_ce_opt(((bars[0].t + 19_800).div_euclid(86_400)) as i32 + 719_163).unwrap_or_default();
        let lo_ = studies::london_open(day);
        let now = ist_min(bars.last().unwrap().t);
        let n = s["n"].as_u64().unwrap_or(1).max(1);
        let pc = |a: &str, b: &str| s[a].as_u64().unwrap_or(0) as f64 * 100.0 / s[b].as_u64().unwrap_or(1).max(1) as f64;
        let when = if now < lo_ { format!("in {}h {:02}m", (lo_ - now) / 60, (lo_ - now) % 60) } else { "open".into() };
        say(
            format!(
                "SESSION: London opens {:02}:{:02} IST ({when}). The afternoon went the morning's way {:.0}% of {n} days, {:.0}% after a 0.4%+ morning; afternoons moved about half as much ({:.2}% vs {:.2}% in the morning). No jump in range at the London open.",
                lo_ / 60, lo_ % 60, pc("same", "n"), pc("same_big", "n_big"), s["afternoon_pct"].as_f64().unwrap_or(0.0), s["morning_pct"].as_f64().unwrap_or(0.0)
            ),
            BLUE,
        );
    }
    if ps.is_none() || studies::breakout_stats().is_none() {
        say("(no backtest yet: run  nifty-terminal profile-test · breakout-test · session-test)".into(), DIM);
    }
    say("Educational only, not investment advice.".into(), DIM);
    f.render_widget(Paragraph::new(w).wrap(Wrap { trim: false }).block(Block::bordered().title(" WHAT IT MEANS · levels + their backtest ")), side);

    // ---- option profiles: ATM and one OTM, calls and puts
    let cols = Layout::horizontal([Constraint::Ratio(1, 4); 4]).split(bottom);
    if app.rows.is_empty() {
        return;
    }
    let atm = app.atm_index();
    let pick = |i: usize, call: bool| app.rows.get(i).and_then(|r| if call { r.ce.clone() } else { r.pe.clone() });
    let otm_c = (atm + 1).min(app.rows.len() - 1);
    let otm_p = atm.saturating_sub(1);
    for (k, con) in [pick(atm, true), pick(otm_c, true), pick(atm, false), pick(otm_p, false)].into_iter().enumerate() {
        if let Some(con) = con {
            opt_panel(f, cols[k], app, &con);
        }
    }
}

/// (ltp, (POC, VAL, VAH)) of an option's own profile.
fn opt_va(app: &App, con: &Contract) -> Option<(f64, (f64, f64, f64))> {
    let ltp = app.ticks.get(&con.token).map(|t| t.ltp).filter(|x| *x > 0.0)?;
    let raw = &app.pf.opt.get(&con.token)?.0;
    let step = opt_step(raw, 11);
    let p = regroup(raw, step);
    Some((ltp, studies::va_prices(&p, step)?))
}

fn opt_step(raw: &BTreeMap<i64, f64>, rows: usize) -> f64 {
    let (Some(a), Some(b)) = (raw.keys().next(), raw.keys().last()) else { return 1.0 };
    let range = (*b - *a) as f64 / 20.0;
    [0.5, 1.0, 2.0, 2.5, 5.0, 10.0, 20.0, 25.0, 50.0, 100.0].into_iter().find(|s| range / s <= rows as f64).unwrap_or(200.0)
}

fn regroup(raw: &BTreeMap<i64, f64>, step: f64) -> BTreeMap<i64, f64> {
    let mut p = BTreeMap::new();
    for (k, v) in raw {
        *p.entry((*k as f64 / 20.0 / step).floor() as i64).or_insert(0.0) += v;
    }
    p
}

fn opt_panel(f: &mut Frame, area: Rect, app: &App, con: &Contract) {
    let kind = if con.is_call { "CE" } else { "PE" };
    let ltp = app.ticks.get(&con.token).map(|t| t.ltp).unwrap_or(0.0);
    let Some(raw) = app.pf.opt.get(&con.token).map(|x| &x.0).filter(|r| !r.is_empty()) else {
        let b = Block::bordered().title(format!(" {:.0} {kind} ₹{ltp:.1} ", con.strike));
        f.render_widget(Paragraph::new(" no volume seen yet (kept from ticks)").style(Style::new().fg(DIM)).block(b), area);
        return;
    };
    let rows_n = area.height.saturating_sub(2) as usize;
    let step = opt_step(raw, rows_n);
    let p = regroup(raw, step);
    let va = studies::va_prices(&p, step);
    let ov = crate::vwapview::opt_vwap(app, con.token);
    let (Some(k0), Some(k1)) = (p.keys().next().copied(), p.keys().last().copied()) else { return };
    let lo = (k0 as f64 * step).min(ltp);
    let hi = ((k1 + 1) as f64 * step).max(ltp + step * 0.5);
    let rows = group(&p, step, lo, hi, rows_n);
    let maxv = rows.iter().map(|r| r.2).fold(0.0, f64::max).max(1.0);
    let wbar = (area.width as usize).saturating_sub(2 + 7 + 12).max(4);
    let mut lines = Vec::new();
    for &(a, b, vol) in &rows {
        let inr = |x: f64| x >= a && x < b;
        let in_va = va.is_some_and(|(_, val, vah)| b > val && a < vah);
        let is_poc = va.is_some_and(|(poc, ..)| inr(poc));
        let mut tag = String::new();
        if inr(ltp) {
            tag += "◀";
        }
        if is_poc {
            tag += "◆";
        }
        if ov.is_some_and(|v| inr(v)) {
            tag += "V";
        }
        lines.push(Line::from(vec![
            Span::styled(format!("{:>6.1} ", a), if inr(ltp) { Style::new().fg(Color::White).bold() } else { Style::new().fg(DIM) }),
            Span::styled(bar(vol / maxv, wbar), Style::new().fg(if is_poc { GOLD } else if in_va { VA } else { OUT })),
            Span::styled(format!(" {:>5}", if vol >= 0.5 { fmt_vol(vol) } else { String::new() }), Style::new().fg(DIM)),
            Span::styled(format!(" {tag}"), Style::new().fg(Color::White).bold()),
        ]));
    }
    let (pos, col) = match va {
        Some((_, _, vah)) if ltp > vah => ("▲ above value", RED),
        Some((_, val, _)) if ltp < val => ("▼ below value", GOLD),
        Some(_) => ("in value", GREEN),
        None => ("", DIM),
    };
    let title = Line::from(vec![
        Span::raw(format!(" {:.0} {kind} ₹{ltp:.1} ", con.strike)),
        Span::styled(format!("{pos} "), Style::new().fg(col).bold()),
    ]);
    let foot = va.map(|(poc, val, vah)| format!(" ◆POC {poc:.1} · VA {val:.1}–{vah:.1} · V=VWAP ")).unwrap_or_default();
    f.render_widget(Paragraph::new(lines).block(Block::bordered().title(title).title_bottom(Line::from(foot).style(Style::new().fg(DIM)))), area);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn option_profile_counts_volume_between_ticks() {
        let mut app = App::new("DEMO", "2099-01-01".into(), Vec::new(), 25_810.0);
        let mut t = Tick { token: 7, ltp: 100.0, volume: 1000, ..Default::default() };
        app.track_opt_profile(&t);
        t.volume = 1300;
        t.ltp = 101.0;
        app.track_opt_profile(&t);
        t.volume = 1400;
        app.track_opt_profile(&t);
        let p = &app.pf.opt[&7].0;
        assert_eq!(p.get(&2020), Some(&400.0));
        assert_eq!(p.len(), 1);
    }

    #[test]
    fn grouping_keeps_all_volume() {
        let mut p = BTreeMap::new();
        for k in 100..140 {
            p.insert(k, 1.0);
        }
        let g = group(&p, 10.0, 1000.0, 1399.0, 9);
        assert!(g.len() <= 9);
        assert_eq!(g.iter().map(|x| x.2).sum::<f64>(), 40.0);
        assert!(g[0].1 > g.last().unwrap().0);
    }

    #[test]
    fn bar_widths() {
        assert_eq!(bar(1.0, 4), "████");
        assert_eq!(bar(0.0, 3), "   ");
        assert_eq!(bar(0.5, 3).chars().count(), 3);
    }
}

#[cfg(test)]
mod demo_tests {
    use crate::*;

    /// The demo, as `nifty-terminal demo` sets it up, drawn on the PROFILE view.
    #[test]
    fn demo_profile_view_has_levels_and_option_profiles() {
        let mut market = sim::Sim::new(NIFTY.demo_spot);
        let now = crate::now().timestamp();
        let history = market.history(3 * 3600, SAMPLE_SECS, now);
        let (expiry, contracts, _) = kite::demo_chain();
        let mut app = App::new("DEMO", expiry, contracts.clone(), market.spot);
        app.spot_hist = history.into();
        app.fut = Some(kite::demo_future());
        app.seed_demo_futures();
        app.seed_demo_opt_vwap(kite::demo_premium);
        app.seed_demo_opt_profile(kite::demo_premium);
        for c in &contracts {
            app.ticks.insert(c.token, Tick { token: c.token, ltp: kite::demo_premium(c, app.spot), ..Default::default() });
        }
        app.view = View::Profile;
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 42)).unwrap();
        term.draw(|f| crate::ui::draw(f, &app)).unwrap();
        let buf = term.backend().buffer();
        let text: String = (0..42).map(|y| (0..160).map(|x| buf[(x, y)].symbol().to_string()).collect::<String>() + "\n").collect();
        if std::env::var("SHOW").is_ok() {
            println!("{text}");
        }
        for want in ["◆ POC", "VAH", "VAL", "y-POC", "WHAT IT MEANS", "◆POC", "Educational only"] {
            assert!(text.contains(want), "missing {want}\n{text}");
        }
    }
}

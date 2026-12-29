//! DASH view (key D): everything on one screen. Left, every level around the index (VWAP,
//! yesterday's VWAP / close / high / low / mid, today's open / high / low, EMA 20 / 50, the OI
//! walls, max pain, long-term swings, the time cycle's range, Gann Square-of-9). Right, the simple
//! reads, each with how often it called the close in the backtest (`nifty-terminal dash-test` →
//! reports/dash-stats.json), and the verdict of the reads that worked. Bottom, what it means.
//!
//! The reads are pure functions of today's 1-min index candles, today's futures candles and
//! yesterday's close / high / low, so the backtest runs the very same code on replays/.

use crate::{App, Bar};
use ratatui::{prelude::*, widgets::*};

const RED: Color = Color::Rgb(235, 90, 90);
const GREEN: Color = Color::Rgb(80, 210, 120);
const DIM: Color = Color::DarkGray;
const GOLD: Color = Color::Rgb(240, 200, 80);
const BLUE: Color = Color::Rgb(150, 190, 255);
const PURPLE: Color = Color::Rgb(180, 140, 255);

/// A read counts towards the verdict when it was right this often or more in the backtest.
pub const GOOD: f64 = 0.55;

/// (key, name on screen)
pub const READS: [(&str, &str); 10] = [
    ("ymid", "vs yesterday's mid (H+L)/2"),
    ("yclose", "vs yesterday's close"),
    ("open", "vs today's open"),
    ("range", "half of today's range"),
    ("vwap", "future vs today's VWAP"),
    ("first30", "first 30 min direction"),
    ("ema2050", "EMA 20 vs 50 (1m)"),
    ("ema921", "EMA 9 vs 21 (5m)"),
    ("rsi", "RSI 14 vs 50 (5m)"),
    ("st", "Supertrend 10,3 (5m)"),
];

#[derive(Clone, Copy, Debug, Default)]
pub struct Prev {
    pub close: f64,
    pub high: f64,
    pub low: f64,
}

#[derive(Clone, Debug)]
pub struct Read {
    pub key: &'static str,
    pub dir: i8,
    pub why: String,
}

fn ema(xs: &[f64], n: usize) -> Option<f64> {
    if xs.len() < n {
        return None;
    }
    let k = 2.0 / (n as f64 + 1.0);
    Some(xs.iter().skip(1).fold(xs[0], |e, x| x * k + e * (1.0 - k)))
}

fn rsi(xs: &[f64], n: usize) -> Option<f64> {
    if xs.len() < n + 1 {
        return None;
    }
    let (mut g, mut l) = (0.0, 0.0);
    for w in xs[xs.len() - n - 1..].windows(2) {
        let d = w[1] - w[0];
        if d > 0.0 { g += d } else { l -= d }
    }
    Some(if l == 0.0 { 100.0 } else { 100.0 - 100.0 / (1.0 + g / l) })
}

/// Group 1-min candles into `tf`-minute ones from the first candle (complete ones only).
fn group(b: &[Bar], tf: usize) -> Vec<Bar> {
    b.chunks_exact(tf)
        .map(|g| Bar { t: g[0].t, o: g[0].o, h: g.iter().map(|x| x.h).fold(f64::MIN, f64::max), l: g.iter().map(|x| x.l).fold(f64::MAX, f64::min), c: g[tf - 1].c, ..Default::default() })
        .collect()
}

fn supertrend(c: &[Bar], n: usize, m: f64) -> Option<i8> {
    if c.len() < n + 2 {
        return None;
    }
    let tr: Vec<f64> = c.windows(2).map(|w| (w[1].h - w[1].l).max((w[1].h - w[0].c).abs()).max((w[1].l - w[0].c).abs())).collect();
    let (mut d, mut fu, mut fl): (i8, Option<f64>, Option<f64>) = (1, None, None);
    for i in n..c.len() {
        let atr = tr[i - n..i].iter().sum::<f64>() / n as f64;
        let mid = (c[i].h + c[i].l) / 2.0;
        let (u, l) = (mid + m * atr, mid - m * atr);
        fu = Some(match fu { Some(f) if u >= f && c[i - 1].c <= f => f, _ => u });
        fl = Some(match fl { Some(f) if l <= f && c[i - 1].c >= f => f, _ => l });
        if c[i].c > fu.unwrap() {
            d = 1;
        } else if c[i].c < fl.unwrap() {
            d = -1;
        }
    }
    Some(d)
}

/// Futures VWAP of the candles given (typical price × volume).
pub fn vwap(fut: &[Bar]) -> Option<f64> {
    let (pv, v) = fut.iter().fold((0.0, 0.0), |a, b| (a.0 + (b.h + b.l + b.c) / 3.0 * b.vol as f64, a.1 + b.vol as f64));
    (v > 0.0).then(|| pv / v)
}

/// Every read: `spot` = today's 1-min index candles so far, `fut` = today's futures candles so far.
pub fn reads(spot: &[Bar], fut: &[Bar], prev: Option<Prev>) -> Vec<Read> {
    let mut out = Vec::new();
    let Some(last) = spot.last() else { return out };
    let px = last.c;
    let side = |a: f64, b: f64| if a > b { 1 } else if a < b { -1 } else { 0 };
    let word = |d: i8| if d > 0 { "above" } else { "below" };
    if let Some(p) = prev.filter(|p| p.close > 0.0) {
        let mid = (p.high + p.low) / 2.0;
        let d = side(px, mid);
        out.push(Read { key: "ymid", dir: d, why: format!("{} {mid:.0} ({:+.0})", word(d), px - mid) });
        let d = side(px, p.close);
        out.push(Read { key: "yclose", dir: d, why: format!("{} {:.0} ({:+.0})", word(d), p.close, px - p.close) });
    }
    let open = spot[0].o;
    let d = side(px, open);
    out.push(Read { key: "open", dir: d, why: format!("{} {open:.0} ({:+.0})", word(d), px - open) });
    let (hi, lo) = spot.iter().fold((f64::MIN, f64::MAX), |a, b| (a.0.max(b.h), a.1.min(b.l)));
    let mid = (hi + lo) / 2.0;
    let d = side(px, mid);
    out.push(Read { key: "range", dir: d, why: format!("{} half ({lo:.0}–{hi:.0})", if d > 0 { "upper" } else { "lower" }) });
    if let (Some(v), Some(f)) = (vwap(fut), fut.last()) {
        let d = side(f.c, v);
        out.push(Read { key: "vwap", dir: d, why: format!("{} by {:.0}", word(d), (f.c - v).abs()) });
    }
    if spot.len() >= 30 {
        let d = side(spot[29].c, open);
        out.push(Read { key: "first30", dir: d, why: format!("{:+.0} pts by 09:45", spot[29].c - open) });
    }
    let cl: Vec<f64> = spot.iter().map(|b| b.c).collect();
    if let (Some(a), Some(b)) = (ema(&cl, 20), ema(&cl, 50)) {
        let d = side(a, b);
        out.push(Read { key: "ema2050", dir: d, why: format!("20 {a:.0} {} 50 {b:.0}", word(d)) });
    }
    let c5 = group(spot, 5);
    let x5: Vec<f64> = c5.iter().map(|b| b.c).collect();
    if let (Some(a), Some(b)) = (ema(&x5, 9).filter(|_| x5.len() >= 21), ema(&x5, 21)) {
        let d = side(a, b);
        out.push(Read { key: "ema921", dir: d, why: format!("9 {} 21 by {:.0}", word(d), (a - b).abs()) });
    }
    if let Some(r) = rsi(&x5, 14) {
        out.push(Read { key: "rsi", dir: side(r, 50.0), why: format!("RSI {r:.0}") });
    }
    if let Some(d) = supertrend(&c5, 10, 3.0) {
        out.push(Read { key: "st", dir: d, why: (if d > 0 { "up" } else { "down" }).into() });
    }
    out
}

// ───────────── backtest numbers ─────────────

fn stats() -> &'static Option<serde_json::Value> {
    static S: std::sync::OnceLock<Option<serde_json::Value>> = std::sync::OnceLock::new();
    S.get_or_init(|| crate::home::report("dash-stats.json"))
}

/// (right share, n) of one read for the current index.
pub fn hit(key: &str) -> Option<(f64, u64)> {
    let r = stats().as_ref()?.get(crate::idx().name.to_lowercase())?.get("reads")?.get(key)?;
    Some((r["hit"].as_f64()?, r["n"].as_u64()?))
}

/// The verdict's own backtest: when `k` or more good reads agreed (net), how often the close went that way.
fn combo(k: i64) -> Option<(f64, u64)> {
    let r = stats().as_ref()?.get(crate::idx().name.to_lowercase())?.get("combo")?.get(k.min(5).to_string())?;
    Some((r["hit"].as_f64()?, r["n"].as_u64()?))
}

/// Net vote of the reads that were right ≥ GOOD in the backtest: (net, how many counted).
pub fn verdict(rs: &[Read], good: impl Fn(&str) -> bool) -> (i64, usize) {
    let g: Vec<&Read> = rs.iter().filter(|r| good(r.key)).collect();
    (g.iter().map(|r| r.dir as i64).sum(), g.len())
}

// ───────────── the app's inputs ─────────────

fn ist_day(t: i64) -> i64 {
    (t + 19_800).div_euclid(86_400)
}

fn today_of(b: &[Bar]) -> &[Bar] {
    let Some(last) = b.last() else { return b };
    let d = ist_day(last.t);
    &b[b.partition_point(|x| ist_day(x.t) < d)..]
}

/// Yesterday's close / high / low of the index: the app's own earlier day, else the saved days.
pub fn prev(app: &App) -> Option<Prev> {
    let today = ist_day(app.spot_bars.last()?.t);
    let days: Vec<crate::cycle::C15> = crate::cycle::series(app).into_iter().filter(|x| x.day < today).collect();
    let last = days.last()?.day;
    let y: Vec<_> = days.iter().filter(|x| x.day == last).collect();
    let close = if app.spot_close > 0.0 && app.mode != "DEMO" { app.spot_close } else { y.last()?.c };
    Some(Prev { close, high: y.iter().map(|x| x.h).fold(f64::MIN, f64::max), low: y.iter().map(|x| x.l).fold(f64::MAX, f64::min) })
}

/// Gann Square of 9 from `base`: the levels (√base ± k·step)² nearest below and above `px`.
pub fn gann(base: f64, px: f64, step: f64) -> (f64, f64) {
    let r = base.sqrt();
    let k = ((px.sqrt() - r) / step).floor();
    ((r + k * step).powi(2), (r + (k + 1.0) * step).powi(2))
}

// ───────────── the screen ─────────────

pub fn draw(f: &mut Frame, area: Rect, app: &App) {
    let spot = today_of(&app.spot_bars);
    let fut = today_of(&app.fut_bars);
    if spot.is_empty() {
        f.render_widget(Paragraph::new("  no index candles yet: DASH fills from the first minute of trading.").fg(DIM).block(Block::bordered().title(" DASH ")), area);
        return;
    }
    let px = if app.spot > 0.0 { app.spot } else { spot.last().unwrap().c };
    let basis = fut.last().map(|b| b.c - px).unwrap_or(0.0);
    let pv = prev(app);
    let rs = reads(spot, fut, pv);
    let good = |k: &str| hit(k).is_some_and(|(h, n)| h >= GOOD && n >= 30);
    let (net, counted) = verdict(&rs, good);

    let [top, bottom] = Layout::vertical([Constraint::Min(14), Constraint::Length(11)]).areas(area);
    let [lv_a, rd_a] = Layout::horizontal([Constraint::Percentage(45), Constraint::Percentage(55)]).areas(top);

    // ---- levels, high at the top
    let mut items: Vec<(f64, String, Color)> = Vec::new();
    let mut add = |p: f64, tag: String, c: Color| {
        if p > 0.0 && (p / px - 1.0).abs() < 0.02 {
            items.push((p, tag, c));
        }
    };
    if let Some(v) = vwap(fut) {
        add(v - basis, "VWAP (today)".into(), BLUE);
    }
    if let Some(y) = crate::vwapview::yday_vwap(app) {
        add(y - basis, "yesterday's VWAP".into(), PURPLE);
    }
    if let Some(p) = pv {
        add(p.close, "yesterday's close".into(), Color::White);
        add(p.high, "yesterday's high".into(), GREEN);
        add(p.low, "yesterday's low".into(), RED);
        add((p.high + p.low) / 2.0, "yesterday's mid".into(), GOLD);
    }
    let (hi, lo) = spot.iter().fold((f64::MIN, f64::MAX), |a, b| (a.0.max(b.h), a.1.min(b.l)));
    add(spot[0].o, "today's open".into(), Color::White);
    add(hi, "day high".into(), GREEN);
    add(lo, "day low".into(), RED);
    let cl: Vec<f64> = spot.iter().map(|b| b.c).collect();
    if let Some(e) = ema(&cl, 20) {
        add(e, "EMA 20 (1m)".into(), BLUE);
    }
    if let Some(e) = ema(&cl, 50) {
        add(e, "EMA 50 (1m)".into(), BLUE);
    }
    let (cw, pw) = app.oi_walls();
    if let Some(c) = cw {
        add(c, "CALL WALL (most call OI)".into(), RED);
    }
    if let Some(p) = pw {
        add(p, "PUT WALL (most put OI)".into(), GREEN);
    }
    if let Some(m) = app.max_pain() {
        add(m, "max pain ◆".into(), GOLD);
    }
    let (below, above) = crate::levels::around(&app.lt_levels, px);
    for l in [below, above].into_iter().flatten() {
        add(l.price, format!("{} {}", l.tf, l.what), PURPLE);
    }
    let (len, ..) = crate::cycle::cfg();
    let cyc = crate::cycle::series(app);
    if let Some(now_c) = cyc.last() {
        if let Some((h, l)) = crate::cycle::range(&cyc, len, crate::cycle::cycle_of(now_c.pos, len) - 1) {
            add(h, "last cycle's high (Y)".into(), GREEN);
            add(l, "last cycle's low (Y)".into(), RED);
        }
    }
    if let Some(p) = pv {
        let (g1, g2) = gann(p.close, px, 0.25);
        add(g1, "Gann Sq9 45°".into(), DIM);
        add(g2, "Gann Sq9 45°".into(), DIM);
    }
    items.push((px, format!("◀ {} NOW", crate::idx().name), Color::White));
    items.sort_by(|a, b| b.0.total_cmp(&a.0));
    let lines: Vec<Line> = items
        .iter()
        .map(|(p, tag, c)| {
            if tag.starts_with('◀') {
                return Line::from(vec![Span::styled(format!(" {p:>8.0}  {tag} "), Style::new().fg(Color::Black).bg(Color::White).bold())]);
            }
            Line::from(vec![
                Span::styled(format!(" {p:>8.0} "), Style::new().fg(*c).bold()),
                Span::styled(format!("{:>+6.0}  ", p - px), Style::new().fg(DIM)),
                Span::styled(tag.clone(), Style::new().fg(*c)),
            ])
        })
        .collect();
    f.render_widget(Paragraph::new(lines).block(Block::bordered().title(" WHERE IT IS · every level within 2%, high at the top ")), lv_a);

    // ---- reads + backtest
    let head = Row::new(["READ", "NOW", "SAYS", "RIGHT (backtest)"]).style(Style::new().fg(DIM).bold());
    let rows: Vec<Row> = READS
        .iter()
        .filter_map(|(k, name)| {
            let r = rs.iter().find(|r| r.key == *k)?;
            let (says, col) = match r.dir {
                1 => ("▲ UP", GREEN),
                -1 => ("▼ DOWN", RED),
                _ => ("–", DIM),
            };
            let h = hit(k);
            let hs = h.map(|(h, n)| format!("{:.0}% (n {n}){}", h * 100.0, if good(k) { " ✓" } else { "" })).unwrap_or("–".into());
            let hcol = if good(k) { GOLD } else { DIM };
            Some(Row::new(vec![
                Cell::from(*name),
                Cell::from(r.why.clone()).style(Style::new().fg(DIM)),
                Cell::from(says).style(Style::new().fg(col).bold()),
                Cell::from(hs).style(Style::new().fg(hcol)),
            ]))
        })
        .collect();
    let w = [Constraint::Length(27), Constraint::Min(18), Constraint::Length(7), Constraint::Length(17)];
    f.render_widget(
        Table::new(rows, w).header(head).column_spacing(1).block(
            Block::bordered()
                .title(" READS · ✓ = right 55%+ in the backtest, counts in the verdict ")
                .title_bottom(Line::from(Span::styled(" ✓ picked on these days · reads move together: more ✓ adds little ", Style::new().fg(DIM)))),
        ),
        rd_a,
    );

    // ---- what it means
    let mut out: Vec<Line> = Vec::new();
    let (vtxt, vcol) = match net {
        n if n >= 2 => ("UP", GREEN),
        n if n <= -2 => ("DOWN", RED),
        _ => ("MIXED", GOLD),
    };
    let ups = rs.iter().filter(|r| good(r.key) && r.dir > 0).count();
    let mut v = format!(" VERDICT {vtxt}: of the {counted} reads that worked, {ups} say up, {} say down.", counted - ups);
    if net.abs() >= 1 {
        if let Some((h, n)) = combo(net.abs()) {
            v.push_str(&format!(" Backtest: with {}+ net agreeing, the close went that way {:.0}% (n {n}).", net.abs().min(5), h * 100.0));
        }
    }
    out.push(Line::from(Span::styled(v, Style::new().fg(vcol).bold())));
    if stats().is_none() {
        out.push(Line::from(Span::styled(" (no backtest yet: run  nifty-terminal dash-test)", Style::new().fg(DIM))));
    }
    let named = |want_above: bool| {
        items
            .iter()
            .filter(|(p, t, _)| !t.starts_with('◀') && !t.starts_with("Gann") && if want_above { *p > px } else { *p < px })
            .min_by(|a, b| (a.0 - px).abs().total_cmp(&(b.0 - px).abs()))
            .map(|(p, t, _)| format!("{t} {p:.0} ({:+.0})", p - px))
            .unwrap_or("nothing within 2%".into())
    };
    out.push(Line::from(vec![
        Span::styled(" Nearest above: ", Style::new().fg(DIM)),
        Span::styled(named(true), Style::new().fg(RED)),
        Span::styled(" · below: ", Style::new().fg(DIM)),
        Span::styled(named(false), Style::new().fg(GREEN)),
    ]));
    let mut opt = vec![Span::styled(" Options: ", Style::new().fg(DIM))];
    let pcr = app.pcr();
    if pcr > 0.0 {
        opt.push(Span::styled(format!("PCR {pcr:.2} ({}) ", if pcr >= 1.2 { "put writers support" } else if pcr <= 0.8 { "call writers cap" } else { "balanced" }), Style::new().fg(if pcr >= 1.0 { GREEN } else { RED })));
    }
    if let (Some(c), Some(p)) = (cw, pw) {
        opt.push(Span::raw(if p < c { format!("· range by OI {p:.0}–{c:.0} ") } else { format!("· put wall {p:.0} at / above call wall {c:.0}: no clear range ") }));
    }
    if let Some(m) = app.max_pain() {
        opt.push(Span::styled(format!("· max pain {m:.0} ({:+.0}): a pull mostly on expiry day", m - px), Style::new().fg(GOLD)));
    }
    out.push(Line::from(opt));
    if let Some((k, dp, doi)) = app.fut_buildup(15) {
        out.push(Line::from(vec![
            Span::styled(" Volume / OI (future, 15 min): ", Style::new().fg(DIM)),
            Span::styled(k.label(), Style::new().bold()),
            Span::raw(format!(" {dp:+.0} pts, OI {:+.1}%", doi * 100.0)),
        ]));
    }
    // the time cycle: the latest break in this cycle
    if let Some(now_c) = cyc.last() {
        let k = crate::cycle::cycle_of(now_c.pos, len);
        let br = crate::cycle::breaks(&cyc, len);
        let t = match br.iter().rev().find(|b| b.cycle == k) {
            Some(b) => format!(
                "{} break of the last cycle's {} {:.0}{}",
                if b.up { "BUY" } else { "SELL" },
                if b.up { "high" } else { "low" },
                b.level,
                if b.failed.is_some() { ": FAILED (closed back)" } else { ", holding" }
            ),
            None => "no break yet this cycle".into(),
        };
        out.push(Line::from(vec![Span::styled(format!(" Time cycle ({len} × 15m): "), Style::new().fg(DIM)), Span::raw(t)]));
    }
    out.push(Line::from(Span::styled(
        " Gann Square of 9 and RSI / Supertrend are shown for reference: in the backtest they did no better than chance.",
        Style::new().fg(DIM),
    )));
    if crate::idx().name == "BANKNIFTY" {
        out.push(Line::from(Span::styled(" BANKNIFTY: none of these reads beat a coin flip in the backtest.", Style::new().fg(GOLD))));
    }
    out.push(Line::from(Span::styled(" Educational only, not investment advice.", Style::new().fg(DIM))));
    f.render_widget(Paragraph::new(out).wrap(Wrap { trim: false }).block(Block::bordered().title(" WHAT IT MEANS ")), bottom);
}

// ───────────── backtest: nifty-terminal dash-test ─────────────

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

fn ist_min(t: i64) -> i64 {
    (t + 19_800).rem_euclid(86_400) / 60
}

/// Every saved day: the reads at 11:00, 12:00 and 13:00 → was the 15:30 close on that side?
pub fn dash_test() -> anyhow::Result<()> {
    use std::fmt::Write as _;
    let mut json = serde_json::Map::new();
    let mut md = String::from("# DASH reads backtest\n\nMade by `nifty-terminal dash-test` from replays/. Each read is taken at 11:00, 12:00 and 13:00 on every saved day; it is right when the index closes (15:29 candle) on the side it pointed to. The three times are pooled, so the samples overlap: treat ±5–7% as noise.\n\n");
    for ix in ["nifty", "banknifty", "sensex"] {
        let mut files: Vec<String> = std::fs::read_dir("replays")?.flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|f| f.starts_with(&format!("{ix}-")) && f.ends_with(".json")).collect();
        files.sort();
        let mut tally: std::collections::BTreeMap<&str, (u64, u64)> = Default::default();
        let mut combo: std::collections::BTreeMap<i64, (u64, u64)> = Default::default();
        let mut prev: Option<Prev> = None;
        let mut samples: Vec<(Vec<Read>, bool)> = Vec::new();
        for f in &files {
            let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(format!("replays/{f}"))?)?;
            let spot: Vec<Bar> = bars_json(&v["spot"]).into_iter().filter(|b| (555..930).contains(&ist_min(b.t))).collect();
            let fut = bars_json(&v["fut"]["bars"]);
            if spot.len() < 350 {
                prev = None;
                continue;
            }
            let close = spot.last().unwrap().c;
            for at in [660, 720, 780] {
                let Some(k) = spot.iter().position(|b| ist_min(b.t) >= at) else { continue };
                let px = spot[k].c;
                let fu: Vec<Bar> = fut.iter().filter(|b| ist_min(b.t) < at).cloned().collect();
                let rs = reads(&spot[..=k], &fu, prev);
                samples.push((rs, close > px));
            }
            prev = Some(Prev { close, high: spot.iter().map(|b| b.h).fold(f64::MIN, f64::max), low: spot.iter().map(|b| b.l).fold(f64::MAX, f64::min) });
        }
        for (rs, up) in &samples {
            for r in rs.iter().filter(|r| r.dir != 0) {
                let e = tally.entry(r.key).or_default();
                e.1 += 1;
                e.0 += ((r.dir > 0) == *up) as u64;
            }
        }
        let hit_of = |k: &str| tally.get(k).map(|(a, n)| *a as f64 / (*n).max(1) as f64).unwrap_or(0.0);
        let good: Vec<&str> = tally.iter().filter(|(k, (_, n))| *n >= 30 && hit_of(k) >= GOOD).map(|(k, _)| *k).collect();
        for (rs, up) in &samples {
            let (net, _) = verdict(rs, |k| good.contains(&k));
            for kk in 1..=net.abs().min(5) {
                let e = combo.entry(kk).or_default();
                e.1 += 1;
                e.0 += ((net > 0) == *up) as u64;
            }
        }
        let _ = writeln!(md, "## {}\n\n| read | right | n |\n|---|---:|---:|", ix.to_uppercase());
        let mut reads_j = serde_json::Map::new();
        let mut order: Vec<_> = tally.iter().collect();
        order.sort_by(|a, b| hit_of(b.0).total_cmp(&hit_of(a.0)));
        for (k, (a, n)) in order {
            let name = READS.iter().find(|r| r.0 == *k).map(|r| r.1).unwrap_or(k);
            let _ = writeln!(md, "| {name} | {:.1}%{} | {n} |", *a as f64 * 100.0 / (*n).max(1) as f64, if good.contains(k) { " ✓" } else { "" });
            reads_j.insert(k.to_string(), serde_json::json!({"hit": *a as f64 / (*n).max(1) as f64, "n": n}));
        }
        let _ = writeln!(md, "\nVerdict (net vote of the ✓ reads):\n\n| net agreeing | close went that way | n |\n|---|---:|---:|");
        let mut combo_j = serde_json::Map::new();
        for (k, (a, n)) in &combo {
            let _ = writeln!(md, "| {k}+ | {:.1}% | {n} |", *a as f64 * 100.0 / (*n).max(1) as f64);
            combo_j.insert(k.to_string(), serde_json::json!({"hit": *a as f64 / (*n).max(1) as f64, "n": n}));
        }
        md.push('\n');
        json.insert(ix.into(), serde_json::json!({"reads": reads_j, "combo": combo_j, "days": files.len()}));
        println!("{ix}: {} samples, good reads {:?}", samples.len(), good);
    }
    md.push_str("Educational only, not investment advice.\n");
    std::fs::create_dir_all("reports")?;
    std::fs::write("reports/dash-backtest.md", md)?;
    std::fs::write("reports/dash-stats.json", serde_json::to_string_pretty(&serde_json::Value::Object(json))?)?;
    println!("wrote reports/dash-backtest.md and reports/dash-stats.json");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(closes: &[f64]) -> Vec<Bar> {
        let t0 = 1_796_960_700; // 09:15 IST
        closes.iter().enumerate().map(|(i, &c)| Bar { t: t0 + 60 * i as i64, o: c - 0.5, h: c + 1.0, l: c - 1.0, c, vol: 100, ..Default::default() }).collect()
    }

    #[test]
    fn a_rising_day_reads_up() {
        let s = day(&(0..150).map(|i| 25_000.0 + i as f64).collect::<Vec<_>>());
        let rs = reads(&s, &s, Some(Prev { close: 24_990.0, high: 25_050.0, low: 24_950.0 }));
        for k in ["ymid", "yclose", "open", "range", "vwap", "first30", "ema2050", "ema921", "st"] {
            assert_eq!(rs.iter().find(|r| r.key == k).map(|r| r.dir), Some(1), "{k}");
        }
        assert_eq!(verdict(&rs, |_| true).0, rs.iter().map(|r| r.dir as i64).sum::<i64>());
    }

    #[test]
    fn gann_levels_bracket_the_price() {
        let (a, b) = gann(25_000.0, 25_100.0, 0.25);
        assert!(a <= 25_100.0 && 25_100.0 < b, "{a} {b}");
        assert!((b - a - 2.0 * 0.25 * 25_100f64.sqrt()).abs() < 2.0); // ≈ 79 pts apart near 25,000
    }
}

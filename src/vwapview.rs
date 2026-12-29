//! VWAP view (`W`, or `v` until VWAP): where the future trades against its volume-weighted
//! average price (VWAP) on 1 / 3 / 5 / 15 / 30-minute candles (`t`), with ±1σ / ±2σ bands, and
//! what each near-the-money option costs against ITS OWN VWAP (Kite's average traded price),
//! turned into a buy zone. Every rule shown comes with its backtest:
//!
//!     nifty-terminal vwap-test   → reports/vwap-stats.json (read here) + reports/vwap-backtest.md
//!
//! The backtest uses the saved days in replays/ (5-minute future candles, 15-minute option candles
//! with real volume on the recent days), so 1m / 3m show the 5m numbers.

use crate::{App, Bar, Contract, Tick};
use ratatui::{prelude::*, widgets::*};
use std::collections::HashMap;

const RED: Color = Color::Rgb(235, 90, 90);
const GREEN: Color = Color::Rgb(80, 210, 120);
const DIM: Color = Color::DarkGray;
const GOLD: Color = Color::Rgb(240, 200, 80);
const BLUE: Color = Color::Rgb(150, 190, 255);

/// Candle sizes `t` cycles through in this view (minutes).
pub const TFS: [i64; 5] = [1, 3, 5, 15, 30];
/// Bars in the rolling VWAP of each timeframe (20 × 1m = 20 min … 20 × 30m = the whole day).
const ROLL: usize = 20;
/// An option within ±3% of its VWAP on the trend side = buy zone; 10%+ over = too rich.
const NEAR: f64 = 3.0;
const RICH: f64 = 10.0;

/// View state + each option's VWAP when Kite doesn't send its average price (demo / replay).
#[derive(Default)]
pub struct VwapState {
    /// Index into TFS.
    pub tf: usize,
    /// token → (Σ price × qty, Σ qty, last cumulative volume seen)
    pub opt: HashMap<u32, (f64, f64, u32)>,
}

impl App {
    /// Every option tick: keep its own VWAP from the volume traded between ticks.
    pub fn track_opt_vwap(&mut self, t: &Tick) {
        if t.avg > 0.0 || t.ltp <= 0.0 {
            return; // live Kite sends the exchange's own average price
        }
        let e = self.vw.opt.entry(t.token).or_insert((0.0, 0.0, t.volume));
        if t.volume > e.2 {
            let dv = (t.volume - e.2) as f64;
            e.0 += dv * t.ltp;
            e.1 += dv;
        }
        e.2 = t.volume;
    }

    /// Demo: start each option's VWAP from the 3 hours of made-up history, so the premiums
    /// are already above / below their VWAP when the app opens.
    pub fn seed_demo_opt_vwap(&mut self, premium: impl Fn(&Contract, f64) -> f64) {
        let spots: Vec<f64> = self.spot_hist.iter().map(|x| x.1).collect();
        let w = crate::idx().lot as f64 * 200.0;
        for r in &self.rows {
            for c in [&r.ce, &r.pe].into_iter().flatten() {
                let pv: f64 = spots.iter().map(|s| premium(c, *s) * w).sum();
                self.vw.opt.insert(c.token, (pv, w * spots.len() as f64, 0));
            }
        }
    }
}

/// An option's VWAP today: Kite's average traded price, else the one kept from ticks.
pub fn opt_vwap(app: &App, token: u32) -> Option<f64> {
    if let Some(t) = app.ticks.get(&token).filter(|t| t.avg > 0.0) {
        return Some(t.avg);
    }
    app.vw.opt.get(&token).filter(|x| x.1 > 0.0).map(|x| x.0 / x.1)
}

fn ist_min(t: i64) -> i64 {
    (t + 19_800).rem_euclid(86_400) / 60
}
fn hhmm(t: i64) -> String {
    let m = ist_min(t);
    format!("{:02}:{:02}", m / 60, m % 60)
}

/// One candle of the chosen size with the session VWAP and σ at its close.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VBar {
    pub bar: Bar,
    pub vwap: f64,
    pub sd: f64,
}

/// `tf`-minute candles (aligned to 09:15 IST) from 1-minute bars, each with the session VWAP and
/// its volume-weighted σ worked out on the 1-minute bars up to that candle's close.
pub fn candles(bars: &[Bar], tf: i64) -> Vec<VBar> {
    let (mut pv, mut v, mut pv2) = (0.0, 0.0, 0.0);
    let mut out: Vec<VBar> = Vec::new();
    let mut key = i64::MIN;
    for b in bars {
        let tp = (b.h + b.l + b.c) / 3.0;
        let w = b.vol as f64;
        (pv, v, pv2) = (pv + tp * w, v + w, pv2 + tp * tp * w);
        let (vw, sd) = if v > 0.0 { (pv / v, (pv2 / v - (pv / v).powi(2)).max(0.0).sqrt()) } else { (tp, 0.0) };
        let k = (ist_min(b.t) - 555).div_euclid(tf);
        if k != key || out.is_empty() {
            key = k;
            out.push(VBar { bar: *b, vwap: vw, sd });
        } else {
            let last = out.last_mut().unwrap();
            let c = &mut last.bar;
            (c.h, c.l, c.c) = (c.h.max(b.h), c.l.min(b.l), b.c);
            (c.vol, c.buy, c.sell) = (c.vol + b.vol, c.buy + b.buy, c.sell + b.sell);
            (last.vwap, last.sd) = (vw, sd);
        }
    }
    out
}

/// VWAP of only the last `n` candles (a rolling VWAP: its slope = where the money is moving).
pub fn rolling(c: &[VBar], n: usize) -> Option<f64> {
    let s = &c[c.len().saturating_sub(n)..];
    let (pv, v) = s.iter().fold((0.0, 0.0), |a, x| (a.0 + (x.bar.h + x.bar.l + x.bar.c) / 3.0 * x.bar.vol as f64, a.1 + x.bar.vol as f64));
    (v > 0.0).then(|| pv / v)
}

/// The day's futures candles (only the last IST day; the list may hold an older day after a restart).
fn today(app: &App) -> &[Bar] {
    let b = &app.fut_bars;
    let Some(last) = b.last() else { return b };
    let day = (last.t + 19_800).div_euclid(86_400);
    let i = b.partition_point(|x| (x.t + 19_800).div_euclid(86_400) < day);
    &b[i..]
}

/// +1 / −1 when the last candle closed on the other side of VWAP from the two before it.
pub fn fresh_cross(c: &[VBar]) -> Option<i8> {
    let n = c.len();
    if n < 3 {
        return None;
    }
    let side = |x: &VBar| if x.bar.c > x.vwap { 1 } else { -1 };
    let s = side(&c[n - 1]);
    (side(&c[n - 2]) == -s && side(&c[n - 3]) == -s).then_some(s)
}

/// Where the future was at 10:00 against the VWAP (None before 10:00).
pub fn side_at_10(bars: &[Bar]) -> Option<i8> {
    let c = candles(bars, 1);
    let x = c.iter().rev().find(|x| ist_min(x.bar.t) < 600)?;
    c.iter().any(|y| ist_min(y.bar.t) >= 599).then_some(if x.bar.c > x.vwap { 1 } else { -1 })
}

// ───────────── backtest numbers (reports/vwap-stats.json) ─────────────

fn stats() -> &'static Option<serde_json::Value> {
    static S: std::sync::OnceLock<Option<serde_json::Value>> = std::sync::OnceLock::new();
    S.get_or_init(|| crate::home::report("vwap-stats.json"))
}

/// "won 38% · avg −8.8 pts · n 42" for one rule on one timeframe, 60 minutes later.
fn rule_txt(rule: &str, tf: i64, h: &str) -> Option<String> {
    let ix = crate::idx().name.to_lowercase();
    let tfk = tf.max(5).to_string();
    let r = stats().as_ref()?.get("rules")?.get(&ix)?.get(&tfk)?.get(rule)?.get(h)?;
    let n = r["n"].as_u64()?;
    let (win, avg) = (r["win"].as_f64()?, r["avg"].as_f64()?);
    (n >= 10).then(|| format!("won {:.0}%, avg {avg:+.1} pts (n {n}, {tfk}m)", win * 100.0))
}

/// Yesterday's final VWAP, drawn on today's future: Kite's own history of this contract when
/// live, else yesterday's saved day (in spot terms) + today's basis. None with no yesterday.
pub fn yday_vwap(app: &App) -> Option<f64> {
    if let Some(v) = app.prev_vwap_fut {
        return Some(v);
    }
    let fut = today(app).last()?.c;
    let basis = if app.spot > 0.0 { fut - app.spot } else { 0.0 };
    crate::profile::yesterday(app)?.vwap_spot.map(|v| v + basis)
}

/// (win, avg pts, n) for one of the yesterday's-VWAP tests in vwap-stats.json.
fn yday_txt(key: &str) -> Option<(f64, f64, u64)> {
    let ix = crate::idx().name.to_lowercase();
    let r = stats().as_ref()?.get("yday")?.get(&ix)?.get(key)?;
    let n = r["n"].as_u64()?;
    (n >= 10).then(|| (r["win"].as_f64().unwrap_or(0.0), r["avg"].as_f64().unwrap_or(0.0), n))
}

/// What yesterday's VWAP adds: agree with today's VWAP → stronger; disagree → yesterday's side
/// was right more often in the backtest, so be careful with today's side.
pub fn yday_line(fut: f64, vwap: f64, yv: f64) -> (String, Color) {
    let (up, yup) = (fut >= vwap, fut >= yv);
    let side = |u: bool| if u { "ABOVE" } else { "BELOW" };
    let bt = |k: &str| yday_txt(k).map(|(w, a, n)| format!("{:.0}% right, avg {a:+.0} pts to the close (n {n})", w * 100.0)).unwrap_or_default();
    if up == yup {
        let t = bt("agree");
        (
            format!(
                "YESTERDAY'S VWAP {yv:.0}: the future is {} it too, so both VWAPs say {}.{}",
                side(yup),
                if up { "buyers (CE side)" } else { "sellers (PE side)" },
                if t.is_empty() { String::new() } else { format!(" Backtest, going with both: {t}.") }
            ),
            if up { GREEN } else { RED },
        )
    } else {
        let t = bt("disagree_follow_y");
        (
            format!(
                "YESTERDAY'S VWAP {yv:.0}: the future is {} it but {} today's VWAP: MIXED. Yesterday's side ({}) was right more often{}. Smaller size, or wait for them to agree.",
                side(yup),
                side(up),
                if yup { "CE" } else { "PE" },
                if t.is_empty() { String::new() } else { format!(": {t}") }
            ),
            GOLD,
        )
    }
}

fn side10_txt() -> Option<(f64, f64, u64)> {
    let ix = crate::idx().name.to_lowercase();
    let r = stats().as_ref()?.get("side10")?.get(&ix)?;
    Some((r["win"].as_f64()?, r["avg"].as_f64()?, r["n"].as_u64()?))
}

fn opt_txt(kind: &str, bucket: &str) -> Option<String> {
    let r = stats().as_ref()?.get("opt")?.get(kind)?.get(bucket)?.get("60")?;
    let n = r["n"].as_u64()?;
    Some(format!("{:+.1}% in 1h, won {:.0}% (n {n})", r["avg"].as_f64()?, r["win"].as_f64()? * 100.0))
}

/// Is the future above its own day VWAP (1-min candles)? None before the first candle.
pub fn fut_above_vwap(app: &App) -> Option<bool> {
    let c = candles(today(app), 1);
    c.last().map(|l| l.bar.c >= l.vwap)
}

/// Zone of an option's price against its own VWAP. `with` = on the side the future's VWAP favours.
pub fn opt_zone(ltp: f64, vwap: f64, with: bool) -> (&'static str, Color) {
    if vwap <= 0.0 || ltp <= 0.0 {
        return ("–", DIM);
    }
    let gap = (ltp / vwap - 1.0) * 100.0;
    match (with, gap) {
        (true, g) if g < -NEAR => ("DIP BUY", GREEN),
        (true, g) if g <= NEAR => ("BUY ZONE", GREEN),
        (true, g) if g <= RICH => ("chasing", GOLD),
        (true, _) => ("TOO RICH", RED),
        (false, g) if g < -RICH => ("cheap, vs trend", RED),
        (false, _) => ("against trend", DIM),
    }
}

/// What the numbers say, in words. `fut`/`vwap`/`sd` now, the selected timeframe, and its candles.
pub fn advice(fut: f64, vwap: f64, sd: f64, tf: i64, c: &[VBar], side10: Option<i8>, now_min: i64, yv: Option<f64>) -> Vec<(String, Color)> {
    let mut out = Vec::new();
    let z = if sd > 0.0 { (fut - vwap) / sd } else { 0.0 };
    let up = fut >= vwap;
    let lvl = |k: f64| vwap + k * sd;
    out.push((
        format!("FUT {fut:.1} · VWAP {vwap:.1} · {:+.1} pts = {z:+.1}σ", fut - vwap),
        if z > 0.25 { GREEN } else if z < -0.25 { RED } else { GOLD },
    ));
    // 1. day bias: the side at 10:00 was the best guide in the backtest
    match side10 {
        Some(s) => {
            let w = side10_txt().map(|(w, a, n)| format!(": in the backtest the rest of the day went that way {:.0}% of {n} days (avg {:+.0} pts)", w * 100.0, a)).unwrap_or_default();
            out.push((format!("DAY BIAS: at 10:00 the future was {} VWAP{w}.", if s > 0 { "ABOVE" } else { "BELOW" }), if s > 0 { GREEN } else { RED }));
        }
        None if now_min < 600 => out.push(("DAY BIAS: wait for 10:00. The side of VWAP at 10:00 was the best guide to the rest of the day.".into(), Color::White)),
        None => {}
    }
    // 1b. yesterday's VWAP: agreeing with today's makes the bias stronger
    if let Some(y) = yv {
        out.push(yday_line(fut, vwap, y));
    }
    // 2. where price is now
    let zone = if z >= 2.0 {
        format!("STRETCHED above +2σ ({:.0}). Don't fade it with puts: ", lvl(2.0)) + &rule_txt("fade", tf, "60").map(|t| format!("fading +2σ/−2σ {t}.")).unwrap_or("trend days keep going.".into())
    } else if z >= 1.0 {
        format!("Above VWAP, extended (+1σ {:.0}). Don't chase calls here: a dip toward {:.0}–{:.0} is a cheaper price.", lvl(1.0), lvl(0.25), lvl(1.0))
    } else if z > 0.25 {
        "Above VWAP, close to it: the buyers' side, so CE is the trend side.".to_string()
    } else if z >= -0.25 {
        format!("AT VWAP ({vwap:.0}): the decision line. Wait for 2 closes on one side ({tf}m) before picking CE or PE.")
    } else if z > -1.0 {
        "Below VWAP, close to it: the sellers' side, so PE is the trend side.".to_string()
    } else if z > -2.0 {
        format!("Below VWAP, extended (−1σ {:.0}). Don't chase puts here: a bounce toward {:.0}–{:.0} is a cheaper price.", lvl(-1.0), lvl(-1.0), lvl(-0.25))
    } else {
        format!("STRETCHED below −2σ ({:.0}). Don't catch it with calls: ", lvl(-2.0)) + &rule_txt("fade", tf, "60").map(|t| format!("fading ±2σ {t}.")).unwrap_or("trend days keep going.".into())
    };
    out.push((zone, if z.abs() >= 2.0 { GOLD } else if up { GREEN } else { RED }));
    if let Some(t) = rule_txt("pullback", tf, "60") {
        out.push((format!("Buying a pullback to VWAP (after 30 min on one side), {tf}m: {t}. About a coin flip: a better price, not an edge alone."), BLUE));
    }
    // 3. a fresh cross is a coin flip or worse
    if let Some(s) = fresh_cross(c) {
        let t = rule_txt("cross", tf, "60").map(|t| format!(" Backtest of buying a fresh cross: {t}.")).unwrap_or_default();
        out.push((format!("FRESH CROSS {} VWAP on {tf}m: often a whipsaw.{t} Wait for a retest.", if s > 0 { "UP through" } else { "DOWN through" }), GOLD));
    }
    out.push((format!("Bands: −2σ {:.0} · −1σ {:.0} · VWAP {vwap:.0} · +1σ {:.0} · +2σ {:.0}", lvl(-2.0), lvl(-1.0), lvl(1.0), lvl(2.0)), DIM));
    out
}

pub fn draw(f: &mut Frame, area: Rect, app: &App) {
    let tf = TFS[app.vw.tf.min(TFS.len() - 1)];
    let bars = today(app);
    let c = candles(bars, tf);
    let [top, bottom] = Layout::vertical([Constraint::Min(12), Constraint::Length(13)]).areas(area);
    let [chart_a, side] = Layout::horizontal([Constraint::Percentage(58), Constraint::Percentage(42)]).areas(top);
    let [opt_a, mtf_a] = Layout::horizontal([Constraint::Percentage(56), Constraint::Percentage(44)]).areas(bottom);

    let Some(last) = c.last().copied() else {
        let msg = "  no futures candles yet: the VWAP view fills from the first minute of trading.";
        f.render_widget(Paragraph::new(msg).fg(DIM).block(Block::bordered().title(" VWAP ")), area);
        return;
    };
    let fut = last.bar.c;
    let (vwap, sd) = (last.vwap, last.sd);
    let now_min = ist_min(crate::now().timestamp());
    // yesterday's VWAP (drawn only when it is near enough not to squash the chart)
    let yv = yday_vwap(app);
    let y_near = yv.filter(|y| (y / fut - 1.0).abs() < 0.008);

    // ---- chart: future (gold) + VWAP (blue) + ±1σ / ±2σ bands
    let x = |b: &VBar| (ist_min(b.bar.t) - 555) as f64;
    let price: Vec<(f64, f64)> = c.iter().map(|b| (x(b), b.bar.c)).collect();
    let band = |k: f64| -> Vec<(f64, f64)> { c.iter().map(|b| (x(b), b.vwap + k * b.sd)).collect() };
    let (vw, p1, m1, p2, m2) = (band(0.0), band(1.0), band(-1.0), band(2.0), band(-2.0));
    let (lo, hi) = c.iter().fold((f64::MAX, f64::MIN), |a, b| {
        let skip = b.sd == 0.0;
        (a.0.min(b.bar.c).min(if skip { b.vwap } else { b.vwap - 2.0 * b.sd }), a.1.max(b.bar.c).max(if skip { b.vwap } else { b.vwap + 2.0 * b.sd }))
    });
    let (lo, hi) = match y_near {
        Some(y) => (lo.min(y), hi.max(y)),
        None => (lo, hi),
    };
    let pad = ((hi - lo) * 0.05).max(1.0);
    let (x0, x1) = (x(&c[0]), x(&last).max(x(&c[0]) + 1.0));
    let yline: Vec<(f64, f64)> = y_near.map(|y| vec![(x0, y), (x1, y)]).unwrap_or_default();
    fn ds<'a>(d: &'a [(f64, f64)], col: Color, name: &'static str) -> Dataset<'a> {
        Dataset::default().name(name).marker(symbols::Marker::Braille).graph_type(GraphType::Line).style(Style::new().fg(col)).data(d)
    }
    let datasets = vec![
        ds(&p2, Color::Rgb(120, 60, 60), "+2σ"),
        ds(&m2, Color::Rgb(60, 110, 70), "−2σ"),
        ds(&p1, Color::Rgb(90, 90, 90), "±1σ"),
        ds(&m1, Color::Rgb(90, 90, 90), ""),
        ds(&vw, BLUE, "VWAP"),
        ds(&yline, Color::Rgb(170, 120, 230), if y_near.is_some() { "yest VWAP" } else { "" }),
        ds(&price, GOLD, "FUT"),
    ];
    let title = format!(
        " VWAP · future on {tf}m candles (t: 1/3/5/15/30) · {fut:.1} vs VWAP {vwap:.1} ({:+.1}, {:+.1}σ) ",
        fut - vwap,
        if sd > 0.0 { (fut - vwap) / sd } else { 0.0 }
    );
    let chart = Chart::new(datasets)
        .block(Block::bordered().title(title))
        .legend_position(Some(LegendPosition::TopLeft))
        .x_axis(Axis::default().bounds([x0, x1]).labels(vec![Span::raw(hhmm(c[0].bar.t)), Span::raw(hhmm(last.bar.t))]).style(Style::new().fg(DIM)))
        .y_axis(
            Axis::default()
                .bounds([lo - pad, hi + pad])
                .labels(vec![Span::raw(format!("{:.0}", lo)), Span::raw(format!("{vwap:.0}")), Span::raw(format!("{:.0}", hi))])
                .style(Style::new().fg(DIM)),
        );
    f.render_widget(chart, chart_a);

    // ---- what it means (with backtest numbers)
    let side10 = side_at_10(bars);
    let mut lines: Vec<Line> = advice(fut, vwap, sd, tf, &c, side10, now_min, yv)
        .into_iter()
        .map(|(t, col)| Line::from(Span::styled(format!(" {t}"), Style::new().fg(col))))
        .collect();

    // the option to buy on the favoured side, and the price to pay
    let up = fut >= vwap;
    if !app.rows.is_empty() {
        let r = &app.rows[app.atm_index()];
        if let Some(con) = if up { &r.ce } else { &r.pe } {
            let ltp = app.ticks.get(&con.token).map(|t| t.ltp).unwrap_or(0.0);
            if let Some(ov) = opt_vwap(app, con.token).filter(|_| ltp > 0.0) {
                let gap = (ltp / ov - 1.0) * 100.0;
                let (zone, col) = opt_zone(ltp, ov, true);
                lines.push(Line::from(Span::styled(
                    format!(
                        " PREMIUM: {} {:.0} {} ₹{ltp:.1} vs its VWAP ₹{ov:.1} ({gap:+.1}%) → {zone}. Pay up to ₹{:.1} (+{NEAR:.0}%); above ₹{:.1} (+{RICH:.0}%) = chasing.",
                        crate::idx().name,
                        r.strike,
                        if up { "CE" } else { "PE" },
                        ov * (1.0 + NEAR / 100.0),
                        ov * (1.0 + RICH / 100.0),
                    ),
                    Style::new().fg(col).bold(),
                )));
            }
        }
    }
    if let (Some(a), Some(b)) = (opt_txt("aligned", "-3..+3%"), opt_txt("aligned", "+10..+25%")) {
        lines.push(Line::from(Span::styled(format!(" Backtest, ATM option on the VWAP side: bought within ±3% of its VWAP {a} · bought 10–25% over {b}."), Style::new().fg(BLUE))));
    }
    if let Some(a) = opt_txt("against", "-99..-10%") {
        lines.push(Line::from(Span::styled(format!(" The other side's option 10%+ under its VWAP looks cheap but kept falling: {a}."), Style::new().fg(BLUE))));
    }
    if stats().is_none() {
        lines.push(Line::from(Span::styled(" (no backtest yet: run  nifty-terminal vwap-test)", Style::new().fg(DIM))));
    }
    lines.push(Line::from(Span::styled(" Educational only, not investment advice.", Style::new().fg(DIM))));
    f.render_widget(
        Paragraph::new(lines).wrap(Wrap { trim: false }).block(Block::bordered().title(" WHAT IT MEANS · rules + their backtest ")),
        side,
    );

    // ---- option premium vs its own VWAP, ATM ± 3
    let head = Row::new(["CE ZONE", "VWAP", "CE ₹", "gap", "STRIKE", "gap", "PE ₹", "VWAP", "PE ZONE"]).style(Style::new().fg(DIM).bold());
    let mut rows = Vec::new();
    if !app.rows.is_empty() {
        let atm = app.atm_index();
        for i in atm.saturating_sub(3)..=(atm + 3).min(app.rows.len() - 1) {
            let r = &app.rows[i];
            let cell = |con: &Option<Contract>, with: bool| -> [Cell<'static>; 4] {
                let Some(con) = con else { return [Cell::from("–"), Cell::from(""), Cell::from(""), Cell::from("")] };
                let ltp = app.ticks.get(&con.token).map(|t| t.ltp).unwrap_or(0.0);
                let ov = opt_vwap(app, con.token).unwrap_or(0.0);
                let (zone, col) = opt_zone(ltp, ov, with);
                let gap = if ov > 0.0 { (ltp / ov - 1.0) * 100.0 } else { 0.0 };
                [
                    Cell::from(zone).style(Style::new().fg(col)),
                    Cell::from(if ov > 0.0 { format!("{ov:.1}") } else { "–".into() }).style(Style::new().fg(BLUE)),
                    Cell::from(format!("{ltp:.1}")),
                    Cell::from(if ov > 0.0 { format!("{gap:+.0}%") } else { "".into() }).style(Style::new().fg(if gap >= 0.0 { GREEN } else { RED })),
                ]
            };
            let [cz, cv, cl, cg] = cell(&r.ce, up);
            let [pz, pv, pl, pg] = cell(&r.pe, !up);
            let strike = Cell::from(format!("{:.0}", r.strike)).style(if i == atm { Style::new().fg(GOLD).bold() } else { Style::new() });
            rows.push(Row::new(vec![cz, cv, cl, cg, strike, pg, pl, pv, pz]));
        }
    }
    let w = [
        Constraint::Length(15),
        Constraint::Length(7),
        Constraint::Length(7),
        Constraint::Length(5),
        Constraint::Length(7),
        Constraint::Length(5),
        Constraint::Length(7),
        Constraint::Length(7),
        Constraint::Min(10),
    ];
    let src = if app.ticks.values().any(|t| t.avg > 0.0) { "Kite avg price" } else { "kept from ticks" };
    f.render_widget(
        Table::new(rows, w)
            .header(head)
            .column_spacing(1)
            .block(Block::bordered().title(format!(" OPTIONS vs THEIR OWN VWAP ({src}) · trend side: {} (future {} VWAP) ", if up { "CE" } else { "PE" }, if up { "above" } else { "below" }))),
        opt_a,
    );

    // ---- every timeframe at once
    let head = Row::new(["TF", "CLOSE", "vs VWAP", "σ", "20-bar VWAP", "slope", "READ"]).style(Style::new().fg(DIM).bold());
    let mut rows = Vec::new();
    for (i, &m) in TFS.iter().enumerate() {
        let cc = candles(bars, m);
        let Some(l) = cc.last() else { continue };
        let roll = rolling(&cc, ROLL).unwrap_or(l.vwap);
        let before = if cc.len() > 5 { rolling(&cc[..cc.len() - 5], ROLL) } else { None };
        let slope = before.map(|b| roll - b);
        let z = if l.sd > 0.0 { (l.bar.c - l.vwap) / l.sd } else { 0.0 };
        let rising = slope.unwrap_or(0.0) >= 0.0;
        let (read, col) = match (fresh_cross(&cc), l.bar.c >= l.vwap, l.bar.c >= roll, rising) {
            (Some(1), ..) => ("crossed UP: wait for a retest", GOLD),
            (Some(_), ..) => ("crossed DOWN: wait for a retest", GOLD),
            (None, true, true, true) => ("buyers in control", GREEN),
            (None, true, true, false) => ("above, momentum fading", Color::White),
            (None, true, false, _) => ("above VWAP, pulling back", GOLD),
            (None, false, false, false) => ("sellers in control", RED),
            (None, false, false, true) => ("below, selling fading", Color::White),
            (None, false, true, _) => ("below VWAP, bouncing", GOLD),
        };
        let sel = i == app.vw.tf;
        rows.push(
            Row::new(vec![
                Cell::from(format!("{}{m}m", if sel { "▸" } else { " " })),
                Cell::from(format!("{:.1}", l.bar.c)),
                Cell::from(format!("{:+.1}", l.bar.c - l.vwap)).style(Style::new().fg(if l.bar.c >= l.vwap { GREEN } else { RED })),
                Cell::from(format!("{z:+.1}")),
                Cell::from(format!("{roll:.1}")).style(Style::new().fg(BLUE)),
                Cell::from(slope.map(|s| format!("{s:+.1}")).unwrap_or("–".into())).style(Style::new().fg(if rising { GREEN } else { RED })),
                Cell::from(read).style(Style::new().fg(col)),
            ])
            .style(if sel { Style::new().bold() } else { Style::new() }),
        );
    }
    let w = [Constraint::Length(5), Constraint::Length(8), Constraint::Length(8), Constraint::Length(5), Constraint::Length(11), Constraint::Length(6), Constraint::Min(16)];
    f.render_widget(
        Table::new(rows, w)
            .header(head)
            .column_spacing(1)
            .block(Block::bordered().title(" EVERY TIMEFRAME · vs session VWAP + 20-bar VWAP · ▸ chart (t) ")),
        mtf_a,
    );
}

// ───────────── backtest: nifty-terminal vwap-test ─────────────

#[derive(Default, Clone)]
struct Acc(Vec<f64>);
impl Acc {
    fn json(&self) -> serde_json::Value {
        let n = self.0.len();
        let avg = if n > 0 { self.0.iter().sum::<f64>() / n as f64 } else { 0.0 };
        let win = if n > 0 { self.0.iter().filter(|x| **x > 0.0).count() as f64 / n as f64 } else { 0.0 };
        serde_json::json!({"n": n, "avg": (avg * 10.0).round() / 10.0, "win": (win * 1000.0).round() / 1000.0})
    }
}

/// (t, o, h, l, c, vol) rows of a replay file's candles.
fn json_bars(v: &serde_json::Value) -> Vec<Bar> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|b| {
            let a = b.as_array()?;
            Some(Bar { t: a[0].as_i64()?, o: a[1].as_f64()?, h: a[2].as_f64()?, l: a[3].as_f64()?, c: a[4].as_f64()?, vol: a.get(5).and_then(|v| v.as_u64()).unwrap_or(0), buy: 0, sell: 0 })
        })
        .collect()
}

pub const OPT_BUCKETS: [(f64, f64, &str); 6] =
    [(-99.0, -10.0, "-99..-10%"), (-10.0, -3.0, "-10..-3%"), (-3.0, 3.0, "-3..+3%"), (3.0, 10.0, "+3..+10%"), (10.0, 25.0, "+10..+25%"), (25.0, 9e9, "+25..%")];

/// Futures rules per timeframe, side-of-VWAP at 10:00, and options vs their own VWAP.
pub fn backtest() -> anyhow::Result<()> {
    use serde_json::{json, Map, Value};
    let mut side10 = Map::new();
    let mut rules = Map::new();
    let mut yday = Map::new();
    let mut opt: HashMap<(&str, &str, i64), Acc> = HashMap::new();
    let (mut opt_days, mut md) = (0, String::new());
    md += "# VWAP backtest\n\nMade by `nifty-terminal vwap-test` from the saved days in replays/ (5-minute future candles; 15-minute option candles with real volume on the recent days). Read by the VWAP view (W).\n\n";
    for ix in crate::ALL_INDICES {
        let name = ix.name.to_lowercase();
        let mut files: Vec<_> = std::fs::read_dir("replays")?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.file_name().and_then(|f| f.to_str()).is_some_and(|f| f.starts_with(&format!("{name}-")) && f.ends_with(".json")))
            .collect();
        files.sort();
        let mut s10 = Acc::default();
        // yesterday's VWAP etc.: side at 10/11/12/13/14h → the close, in index points
        let mut ya: HashMap<&str, Acc> = HashMap::new();
        let mut prev: Option<(f64, f64)> = None; // (yesterday's spot-terms VWAP, yesterday's close)
        let mut last4: std::collections::VecDeque<(f64, f64)> = std::collections::VecDeque::new(); // (Σpv, Σv) per day
        // rule → tf → horizon(min) → results (index points, in the rule's direction)
        let mut acc: HashMap<(&str, i64, i64), Acc> = HashMap::new();
        let mut days = 0;
        for p in files {
            let Ok(txt) = std::fs::read_to_string(&p) else { continue };
            let Ok(d) = serde_json::from_str::<Value>(&txt) else { continue };
            let fb = json_bars(&d["fut"]["bars"]);
            if fb.len() < 60 {
                continue;
            }
            days += 1;
            // yesterday's VWAP (spot terms, so contract rolls don't matter) vs today's spot
            let spot1 = json_bars(&d["spot"]);
            let spc: HashMap<i64, f64> = spot1.iter().map(|b| (b.t, b.c)).collect();
            let f5: Vec<(i64, f64, f64)> = fb
                .iter()
                .filter_map(|b| {
                    let c = spc.get(&(b.t + 240)).or_else(|| spc.get(&b.t))?;
                    Some((b.t, (b.h + b.l + b.c) / 3.0 - (b.c - c), b.vol as f64))
                })
                .collect();
            let (dpv, dv) = f5.iter().fold((0.0, 0.0), |a, x| (a.0 + x.1 * x.2, a.1 + x.2));
            if let (Some((yv, yc)), Some(close)) = (prev, spot1.last().map(|b| b.c)) {
                let (r_pv, r_v) = last4.iter().fold((0.0, 0.0), |a, x| (a.0 + x.0, a.1 + x.1));
                for ck in [600i64, 660, 720, 780, 840] {
                    let Some(sb) = spot1.iter().rev().find(|b| ist_min(b.t) <= ck) else { continue };
                    let (pv, v) = f5.iter().filter(|x| x.0 + 300 <= sb.t + 60).fold((0.0, 0.0), |a, x| (a.0 + x.1 * x.2, a.1 + x.2));
                    if v <= 0.0 {
                        continue;
                    }
                    let (p, dvw, r5) = (sb.c, pv / v, (r_pv + pv) / (r_v + v));
                    let sg = |l: f64| if p > l { 1.0 } else { -1.0 };
                    let mv = close - p;
                    ya.entry("yvwap").or_default().0.push(sg(yv) * mv);
                    ya.entry("yclose").or_default().0.push(sg(yc) * mv);
                    ya.entry("day").or_default().0.push(sg(dvw) * mv);
                    ya.entry("five_day").or_default().0.push(sg(r5) * mv);
                    if sg(dvw) == sg(yv) {
                        ya.entry("agree").or_default().0.push(sg(dvw) * mv);
                    } else {
                        ya.entry("disagree_day").or_default().0.push(sg(dvw) * mv);
                        ya.entry("disagree_follow_y").or_default().0.push(sg(yv) * mv);
                    }
                }
            }
            if dv > 0.0 {
                prev = spot1.last().map(|b| (dpv / dv, b.c));
                last4.push_back((dpv, dv));
                if last4.len() > 4 {
                    last4.pop_front();
                }
            }
            // the side at 10:00 against the close
            let one = candles(&fb, 5);
            if let Some(i) = one.iter().rposition(|x| ist_min(x.bar.t) + 5 <= 600) {
                let s = if one[i].bar.c > one[i].vwap { 1.0 } else { -1.0 };
                s10.0.push(s * (one.last().unwrap().bar.c - one[i].bar.c));
            }
            for tf in [5i64, 15, 30] {
                let c = candles(&fb, tf);
                let need = (30 / tf).max(2) as usize;
                for i in need..c.len() {
                    if ist_min(c[i].bar.t) + tf >= 15 * 60 + 15 {
                        break;
                    }
                    let (vw, sd, x) = (c[i].vwap, c[i].sd, &c[i].bar);
                    let above = c[i - need..i].iter().all(|y| y.bar.c > y.vwap);
                    let below = c[i - need..i].iter().all(|y| y.bar.c < y.vwap);
                    let mut ev: Vec<(&str, f64)> = Vec::new();
                    if above && x.l <= vw + 0.25 * sd && x.c > vw {
                        ev.push(("pullback", 1.0));
                    }
                    if below && x.h >= vw - 0.25 * sd && x.c < vw {
                        ev.push(("pullback", -1.0));
                    }
                    if sd > 0.0 && x.c > vw + 2.0 * sd {
                        ev.push(("fade", -1.0));
                    }
                    if sd > 0.0 && x.c < vw - 2.0 * sd {
                        ev.push(("fade", 1.0));
                    }
                    if below && x.c > vw {
                        ev.push(("cross", 1.0));
                    }
                    if above && x.c < vw {
                        ev.push(("cross", -1.0));
                    }
                    for (rule, dir) in ev {
                        for h in [30i64, 60] {
                            let k = (h / tf) as usize;
                            if let Some(y) = c.get(i + k) {
                                acc.entry((rule, tf, h)).or_default().0.push(dir * (y.bar.c - x.c));
                            }
                        }
                    }
                }
            }
            // options: ATM call / put against their own VWAP, every 15 min 09:30–14:30
            let opts: Vec<&Value> = d["options"].as_array().into_iter().flatten().filter(|o| o["bars"].as_array().is_some_and(|b| b.len() >= 20)).collect();
            if opts.is_empty() {
                continue;
            }
            opt_days += 1;
            let spot = json_bars(&d["spot"]);
            let ob: HashMap<(i64, bool), Vec<Bar>> =
                opts.iter().map(|o| (((o["strike"].as_f64().unwrap_or(0.0) * 100.0) as i64, o["is_call"].as_bool().unwrap_or(false)), json_bars(&o["bars"]))).collect();
            let mut strikes: Vec<i64> = ob.keys().map(|k| k.0).collect();
            strikes.sort();
            strikes.dedup();
            let mut times: Vec<i64> = ob.values().flatten().map(|b| b.t).collect();
            times.sort();
            times.dedup();
            for t in times {
                let m = ist_min(t);
                if !(570..=870).contains(&m) {
                    continue;
                }
                // spot at the end of this 15-minute candle, and the future's side of its VWAP then
                let Some(sp) = spot.iter().rev().find(|b| b.t < t + 900).map(|b| b.c) else { continue };
                let k = fb.partition_point(|b| b.t + 300 <= t + 900);
                let Some(fl) = candles(&fb[..k], 5).last().copied() else { continue };
                let fut_up = fl.bar.c > fl.vwap;
                let Some(&atm) = strikes.iter().min_by_key(|s| ((**s as f64 / 100.0 - sp).abs() * 100.0) as i64) else { continue };
                for call in [true, false] {
                    let Some(b) = ob.get(&(atm, call)) else { continue };
                    let Some(i) = b.iter().position(|x| x.t == t) else { continue };
                    let (pv, v) = b[..=i].iter().fold((0.0, 0.0), |a, x| (a.0 + (x.h + x.l + x.c) / 3.0 * x.vol as f64, a.1 + x.vol as f64));
                    if v <= 0.0 || b[i].c <= 0.0 {
                        continue;
                    }
                    let gap = (b[i].c / (pv / v) - 1.0) * 100.0;
                    let Some(bk) = OPT_BUCKETS.iter().find(|x| gap >= x.0 && gap < x.1).map(|x| x.2) else { continue };
                    let kind = if fut_up == call { "aligned" } else { "against" };
                    for h in [30i64, 60] {
                        if let Some(y) = b.get(i + (h / 15) as usize) {
                            opt.entry((kind, bk, h)).or_default().0.push((y.c / b[i].c - 1.0) * 100.0);
                        }
                    }
                }
            }
        }
        side10.insert(name.clone(), s10.json());
        let yj = |k: &str| ya.get(k).cloned().unwrap_or_default().json();
        let keys = ["yvwap", "yclose", "day", "five_day", "agree", "disagree_day", "disagree_follow_y"];
        yday.insert(name.clone(), Value::Object(keys.iter().map(|k| (k.to_string(), yj(k))).collect()));
        let mut per_tf = Map::new();
        md += &format!("## {} ({days} days)\n\nSide of VWAP at 10:00 → rest of the day: {}\n\n", ix.name, s10.json());
        md += "| TF | rule | +30 min | +60 min |\n|---|---|---|---|\n";
        for tf in [5i64, 15, 30] {
            let mut r = Map::new();
            for rule in ["pullback", "fade", "cross"] {
                let a30 = acc.get(&(rule, tf, 30)).cloned().unwrap_or_default().json();
                let a60 = acc.get(&(rule, tf, 60)).cloned().unwrap_or_default().json();
                md += &format!("| {tf}m | {rule} | {a30} | {a60} |\n");
                r.insert(rule.into(), json!({"30": a30, "60": a60}));
            }
            per_tf.insert(tf.to_string(), Value::Object(r));
        }
        md += &format!(
            "\nWhich line to trust (side at 10:00, 11:00, 12:00, 13:00, 14:00 → the close; win = went that way):\n\n| line | result |\n|---|---|\n\
             | today's VWAP (resets 09:15) | {} |\n| yesterday's final VWAP | {} |\n| yesterday's close | {} |\n| 5-day VWAP (no reset) | {} |\n\
             | today's + yesterday's VWAP agree | {} |\n| they disagree, follow today's | {} |\n| they disagree, follow yesterday's | {} |\n\n",
            yj("day"), yj("yvwap"), yj("yclose"), yj("five_day"), yj("agree"), yj("disagree_day"), yj("disagree_follow_y")
        );
        rules.insert(name, Value::Object(per_tf));
    }
    let mut o = Map::new();
    md += &format!("## Options vs their own VWAP ({opt_days} days, all indices, ATM, 15-min candles)\n\naligned = CE when the future is above its VWAP, PE when below.\n\n| side | premium vs its VWAP | +30 min | +60 min |\n|---|---|---|---|\n");
    for kind in ["aligned", "against"] {
        let mut k = Map::new();
        for (_, _, bk) in OPT_BUCKETS {
            let a30 = opt.get(&(kind, bk, 30)).cloned().unwrap_or_default().json();
            let a60 = opt.get(&(kind, bk, 60)).cloned().unwrap_or_default().json();
            md += &format!("| {kind} | {bk} | {a30} | {a60} |\n");
            k.insert(bk.into(), json!({"30": a30, "60": a60}));
        }
        o.insert(kind.into(), Value::Object(k));
    }
    md += "\nFutures results are index points (that index's own points) in the rule's direction. Option results are % change of the premium. Educational only, not investment advice.\n";
    let out = json!({"made": crate::now().format("%Y-%m-%d %H:%M").to_string(), "option_days": opt_days, "side10": side10, "rules": rules, "opt": o, "yday": yday});
    std::fs::create_dir_all("reports")?;
    std::fs::write("reports/vwap-stats.json", serde_json::to_string_pretty(&out)?)?;
    std::fs::write("reports/vwap-backtest.md", &md)?;
    println!("{md}\nwrote reports/vwap-stats.json + reports/vwap-backtest.md");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(min: i64, c: f64, vol: u64) -> Bar {
        // 09:15 IST on some day + `min` minutes
        let t = 1_797_565_500 + min * 60;
        Bar { t, o: c, h: c + 1.0, l: c - 1.0, c, vol, buy: 0, sell: 0 }
    }

    #[test]
    fn vwap_and_bands() {
        let bars = vec![bar(0, 100.0, 1), bar(1, 110.0, 1)];
        let c = candles(&bars, 1);
        assert_eq!(c.len(), 2);
        assert!((c[1].vwap - 105.0).abs() < 1e-9);
        assert!((c[1].sd - 5.0).abs() < 1e-9);
        // volume weights: 3× the volume at 110 pulls VWAP to 107.5
        let c = candles(&[bar(0, 100.0, 1), bar(1, 110.0, 3)], 1);
        assert!((c[1].vwap - 107.5).abs() < 1e-9);
    }

    #[test]
    fn timeframes_merge_and_keep_session_vwap() {
        let bars: Vec<Bar> = (0..30).map(|i| bar(i, 100.0 + i as f64, 10)).collect();
        let one = candles(&bars, 1);
        for tf in [3, 5, 15] {
            let c = candles(&bars, tf);
            assert_eq!(c.len(), 30 / tf as usize, "{tf}m");
            assert_eq!(c[0].bar.vol, 10 * tf as u64);
            assert_eq!(c[0].bar.c, 100.0 + (tf - 1) as f64);
            assert!((c.last().unwrap().vwap - one.last().unwrap().vwap).abs() < 1e-9, "same VWAP whatever the candle size");
        }
    }

    #[test]
    fn crosses_and_10am_side() {
        let mk = |closes: &[f64]| -> Vec<VBar> { closes.iter().map(|c| VBar { bar: Bar { c: *c, ..Default::default() }, vwap: 100.0, sd: 1.0 }).collect() };
        assert_eq!(fresh_cross(&mk(&[99.0, 99.0, 101.0])), Some(1));
        assert_eq!(fresh_cross(&mk(&[101.0, 101.0, 99.0])), Some(-1));
        assert_eq!(fresh_cross(&mk(&[99.0, 101.0, 101.0])), None);
        // up all morning: above VWAP at 10:00; before 10:00 there is no answer yet
        let bars: Vec<Bar> = (0..60).map(|i| bar(i, 100.0 + i as f64, 10)).collect();
        assert_eq!(side_at_10(&bars), Some(1));
        assert_eq!(side_at_10(&bars[..30]), None);
    }

    #[test]
    fn option_zones() {
        assert_eq!(opt_zone(101.0, 100.0, true).0, "BUY ZONE");
        assert_eq!(opt_zone(95.0, 100.0, true).0, "DIP BUY");
        assert_eq!(opt_zone(106.0, 100.0, true).0, "chasing");
        assert_eq!(opt_zone(120.0, 100.0, true).0, "TOO RICH");
        assert_eq!(opt_zone(80.0, 100.0, false).0, "cheap, vs trend");
        assert_eq!(opt_zone(100.0, 0.0, true).0, "–");
    }

    #[test]
    fn yesterdays_vwap_agrees_or_mixes() {
        let (t, _) = yday_line(105.0, 100.0, 102.0);
        assert!(t.contains("ABOVE it too") && t.contains("buyers"), "{t}");
        let (t, _) = yday_line(97.0, 100.0, 95.0);
        assert!(t.contains("MIXED") && t.contains("(CE)"), "{t}");
        let (t, _) = yday_line(97.0, 100.0, 99.0);
        assert!(t.contains("BELOW it too") && t.contains("sellers"), "{t}");
    }

    #[test]
    fn spot_vwap_takes_out_the_basis() {
        let b = |t: i64, c: f64, vol: u64| Bar { t, o: c, h: c, l: c, c, vol, buy: 0, sell: 0 };
        let fut = [b(0, 100.0, 1), b(300, 110.0, 1)];
        let spot: Vec<Bar> = (0..10).map(|i| b(i * 60, if i < 5 { 90.0 } else { 100.0 }, 0)).collect();
        // basis 10 both times → spot-terms VWAP = (90 + 100) / 2
        assert!((crate::profile::spot_vwap(&fut, &spot).unwrap() - 95.0).abs() < 1e-9);
        assert!((crate::profile::spot_vwap(&fut, &[]).unwrap() - 105.0).abs() < 1e-9);
    }

    #[test]
    fn advice_reads_the_zone() {
        let a = advice(105.0, 100.0, 2.0, 5, &[], Some(1), 700, None);
        assert!(a[1].0.contains("ABOVE"));
        assert!(a[2].0.starts_with("STRETCHED above"), "{:?}", a[2]);
        let a = advice(100.2, 100.0, 2.0, 5, &[], None, 580, None);
        assert!(a[1].0.contains("wait for 10:00"));
        assert!(a[2].0.starts_with("AT VWAP"));
        let a = advice(97.0, 100.0, 2.0, 15, &[], Some(-1), 700, Some(95.0));
        assert!(a[2].0.contains("MIXED"), "{:?}", a[2]);
        assert!(a[3].0.starts_with("Below VWAP, extended"));
    }

    #[test]
    fn option_vwap_from_ticks() {
        let (expiry, contracts, _) = crate::kite::demo_chain();
        let mut app = App::new("DEMO", expiry, contracts, 25_960.0);
        let tk = |ltp: f64, volume: u32| Tick { token: 1_000, ltp, volume, ..Default::default() };
        for t in [tk(100.0, 1_000), tk(100.0, 2_000), tk(110.0, 5_000)] {
            app.track_opt_vwap(&t);
            app.ticks.insert(t.token, t);
        }
        // first tick = baseline; then 1,000 at 100 and 3,000 at 110 → 107.5
        assert!((opt_vwap(&app, 1_000).unwrap() - 107.5).abs() < 1e-9);
        // live: Kite's own average price wins
        app.ticks.insert(1_000, Tick { token: 1_000, ltp: 110.0, avg: 104.0, ..Default::default() });
        assert_eq!(opt_vwap(&app, 1_000), Some(104.0));
    }

    #[test]
    fn demo_starts_with_option_vwaps() {
        // the same steps as `nifty-terminal demo`
        let mut market = crate::sim::Sim::new(25_960.0);
        let history = market.history(3 * 3600, crate::SAMPLE_SECS, crate::now().timestamp());
        let (expiry, contracts, _) = crate::kite::demo_chain();
        let mut app = App::new("DEMO", expiry, contracts, market.spot);
        app.spot_hist = history.into();
        app.fut = Some(crate::kite::demo_future());
        app.seed_demo_futures();
        app.seed_demo_opt_vwap(crate::kite::demo_premium);
        let r = &app.rows[app.atm_index()];
        let (ce, pe) = (r.ce.clone().unwrap(), r.pe.clone().unwrap());
        let (cv, pv) = (opt_vwap(&app, ce.token).unwrap(), opt_vwap(&app, pe.token).unwrap());
        assert!(cv > 1.0 && pv > 1.0, "{cv} {pv}");
        // live demo ticks then move it, weighted by the volume traded
        let t1 = Tick { token: ce.token, ltp: cv * 2.0, volume: 0, ..Default::default() };
        let t2 = Tick { token: ce.token, ltp: cv * 2.0, volume: 10_000_000, ..Default::default() };
        app.track_opt_vwap(&t1);
        app.track_opt_vwap(&t2);
        assert!(opt_vwap(&app, ce.token).unwrap() > cv);
        assert!(!candles(today(&app), 5).is_empty(), "demo future candles feed the chart");
    }

    #[test]
    fn draws_in_demo() {
        let (expiry, contracts, _) = crate::kite::demo_chain();
        let mut app = App::new("DEMO", expiry, contracts, 25_960.0);
        app.fut_bars = (0..120).map(|i| bar(i, 26_000.0 + (i as f64 / 7.0).sin() * 20.0 + i as f64 * 0.3, 1_000 + i as u64 * 10)).collect();
        app.view = crate::View::Vwap;
        for tf in 0..TFS.len() {
            app.vw.tf = tf;
            let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(200, 50)).unwrap();
            term.draw(|f| crate::ui::draw(f, &app)).unwrap();
            let txt: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
            assert!(txt.contains("VWAP") && txt.contains("EVERY TIMEFRAME") && txt.contains("OPTIONS vs THEIR OWN VWAP"));
        }
    }
}

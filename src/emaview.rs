//! EMA view (key E): only the EMAs. Is price above or below the 9 / 13 / 20 / 50 / 100 / 200 EMA on
//! 1, 3, 5, 15-minute and daily candles, which way is each EMA turning, and what that adds up to:
//! a SHORT-TERM trend (13 / 20) and a LONG-TERM trend (50 / 200).
//!
//! The live price is compared with EMAs of CLOSED candles, so a value never changes mid-candle.
//! A 200 EMA on 15-minute candles needs weeks of history: Kite's 1-minute candles of the last
//! 45 days (`kite::load_ema_hist`), or the saved days in replays/ until those arrive.

use crate::{App, Bar};
use ratatui::{prelude::*, widgets::*};
use std::sync::Arc;

const RED: Color = Color::Rgb(235, 90, 90);
const GREEN: Color = Color::Rgb(80, 210, 120);
const DIM: Color = Color::DarkGray;
const GOLD: Color = Color::Rgb(240, 200, 80);

pub const EMAS: [usize; 6] = [9, 13, 20, 50, 100, 200];
pub const TFS: [i64; 4] = [1, 3, 5, 15];
/// Candles kept per timeframe: plenty for a 200 EMA to settle.
const KEEP: usize = 2500;

/// Closes of the sessions BEFORE today, per timeframe, plus daily closes.
#[derive(Clone, Debug, Default)]
pub struct Hist {
    tf: [Vec<(i64, f64)>; 4], // (candle start, close)
    daily: Vec<f64>,
    daily_to: String,
    from_kite: bool,
}

fn ist_date(t: i64) -> String {
    chrono::DateTime::from_timestamp(t + 19_800, 0).map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default()
}

impl Hist {
    /// `bars` = 1-minute candles; anything from `today` (YYYY-MM-DD) on is dropped.
    pub fn new(bars: &[Bar], today: &str, from_kite: bool) -> Self {
        let past: Vec<Bar> = bars.iter().filter(|b| ist_date(b.t).as_str() < today).cloned().collect();
        let tf = TFS.map(|m| {
            let c = crate::indicators::resample(&past, m, i64::MAX);
            c[c.len().saturating_sub(KEEP)..].iter().map(|b| (b.t, b.c)).collect()
        });
        let days: Vec<_> = crate::levels::load().into_iter().filter(|d| d.0.to_string().as_str() < today).collect();
        Hist { tf, daily_to: days.last().map(|d| d.0.format("%d %b").to_string()).unwrap_or_default(), daily: days.iter().map(|d| d.4).collect(), from_kite }
    }
    /// The demo's made-up past.
    pub fn demo(bars: &[Bar], days: &[crate::levels::Day], today: &str) -> Self {
        Hist { daily: days.iter().map(|d| d.4).collect(), daily_to: days.last().map(|d| d.0.format("%d %b").to_string()).unwrap_or_default(), ..Hist::new(bars, today, false) }
    }
    pub fn is_empty(&self) -> bool {
        self.tf[0].is_empty()
    }
}

/// Kite's history when it has arrived, else the saved days (read from disk once per index + day).
fn hist(app: &App) -> Arc<Hist> {
    if let Some(h) = &app.ema_hist {
        return h.clone();
    }
    if app.mode == "DEMO" {
        return Arc::new(Hist::default()); // the demo's prices are made up: real days don't fit
    }
    type Cache = std::sync::Mutex<std::collections::HashMap<(String, String), Arc<Hist>>>;
    static C: std::sync::OnceLock<Cache> = std::sync::OnceLock::new();
    let today = ist_date(crate::now().timestamp());
    let key = (crate::idx().name.to_string(), today.clone());
    let mut c = C.get_or_init(Default::default).lock().unwrap();
    c.entry(key).or_insert_with(|| Arc::new(Hist::new(&crate::replay::saved_bars_before(&today, 40), &today, false))).clone()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell1 {
    pub ema: f64,
    /// price − EMA
    pub gap: f64,
    /// EMA rising +1 / falling −1 / flat 0 (against 3 candles ago)
    pub slope: i8,
    /// enough candles for the EMA to have settled (2 × its length)
    pub settled: bool,
}

#[derive(Clone, Debug)]
pub struct TfRow {
    pub name: &'static str,
    pub cells: [Option<Cell1>; 6],
    /// candles since 13 crossed 20 / 50 crossed 200 (None = not within the last 100)
    pub cross: [Option<usize>; 2],
}

fn sgn(x: f64) -> i32 {
    if x > 0.0 { 1 } else if x < 0.0 { -1 } else { 0 }
}

pub fn row(name: &'static str, xs: &[f64], px: f64) -> TfRow {
    let es: Vec<Vec<f64>> = EMAS.iter().map(|&n| if xs.len() > n { crate::signals::ema(xs, n) } else { Vec::new() }).collect();
    let mut cells = [None; 6];
    for (i, e) in es.iter().enumerate() {
        let Some(&v) = e.last() else { continue };
        let d = v - e[e.len().saturating_sub(4)];
        let slope = if d.abs() < px * 0.00001 { 0 } else { sgn(d) as i8 };
        cells[i] = Some(Cell1 { ema: v, gap: px - v, slope, settled: xs.len() >= 2 * EMAS[i] });
    }
    let since = |a: usize, b: usize| -> Option<usize> {
        let (a, b) = (&es[a], &es[b]);
        let n = a.len().min(b.len());
        if n < 2 {
            return None;
        }
        let up = a[n - 1] > b[n - 1];
        (1..n.min(100)).find(|k| (a[n - 1 - k] > b[n - 1 - k]) != up).map(|k| k - 1)
    };
    TfRow { name, cells, cross: [since(1, 2), since(3, 5)] }
}

impl TfRow {
    /// Trend of a fast / slow pair: price vs both, fast vs slow, slow's slope. 3 of 4 agreeing = a trend.
    pub fn trend(&self, fast: usize, slow: usize) -> Option<i8> {
        let (f, s) = (self.cells[fast]?, self.cells[slow]?);
        let v = sgn(f.gap) + sgn(s.gap) + sgn(f.ema - s.ema) + s.slope as i32;
        Some(if v >= 2 { 1 } else if v <= -2 { -1 } else { 0 })
    }
    fn above(&self) -> (usize, usize) {
        let c: Vec<_> = self.cells.iter().flatten().collect();
        (c.iter().filter(|c| c.gap > 0.0).count(), c.len())
    }
    fn order(&self) -> i8 {
        let c: Vec<f64> = self.cells.iter().flatten().map(|c| c.ema).collect();
        if c.len() < 6 {
            0
        } else if c.windows(2).all(|w| w[0] > w[1]) {
            1
        } else if c.windows(2).all(|w| w[0] < w[1]) {
            -1
        } else {
            0
        }
    }
}

/// The table: 1 / 3 / 5 / 15 min and daily.
pub fn rows(app: &App) -> Vec<TfRow> {
    let h = hist(app);
    let now = crate::now().timestamp();
    let px = app.spot;
    let mut out = Vec::new();
    for (i, name) in ["1 min", "3 min", "5 min", "15 min"].into_iter().enumerate() {
        let last = h.tf[i].last().map_or(i64::MIN, |x| x.0);
        let mut xs: Vec<f64> = h.tf[i].iter().map(|x| x.1).collect();
        xs.extend(crate::indicators::resample(&app.spot_bars, TFS[i], now).iter().filter(|b| b.t > last).map(|b| b.c));
        out.push(row(name, &xs, px));
    }
    out.push(row("DAILY", &h.daily, px));
    out
}

/// Trend over several timeframes: (−2 down, −1 mostly down, 0 mixed, 1 mostly up, 2 up).
pub fn overall(v: &[Option<i8>]) -> Option<i8> {
    let v: Vec<i32> = v.iter().flatten().map(|&x| x as i32).collect();
    if v.is_empty() {
        return None;
    }
    let (s, n) = (v.iter().sum::<i32>(), v.len() as i32);
    Some((s.signum() * if s.abs() == n { 2 } else if s.abs() * 2 >= n { 1 } else { 0 }) as i8)
}

/// SHORT = 13 / 20 on 1, 3, 5, 15 min. LONG = 50 / 200 on 5 min, 15 min and daily.
pub fn short_long(r: &[TfRow]) -> (Option<i8>, Option<i8>) {
    (overall(&r[..4].iter().map(|x| x.trend(1, 2)).collect::<Vec<_>>()), overall(&r[2..].iter().map(|x| x.trend(3, 5)).collect::<Vec<_>>()))
}

fn word(v: Option<i8>) -> (&'static str, Color) {
    match v {
        Some(2) => ("UP ▲▲", GREEN),
        Some(1) => ("MOSTLY UP ▲", GREEN),
        Some(0) => ("MIXED ◀▶", GOLD),
        Some(-1) => ("MOSTLY DOWN ▼", RED),
        Some(_) => ("DOWN ▼▼", RED),
        None => ("not enough candles", DIM),
    }
}

fn plain(s: Option<i8>, l: Option<i8>) -> &'static str {
    match (s.map(i8::signum), l.map(i8::signum)) {
        (Some(1), Some(1)) => "Short and long term both point UP: the trend agrees with itself.",
        (Some(-1), Some(-1)) => "Short and long term both point DOWN: the trend agrees with itself.",
        (Some(-1), Some(1)) => "A short-term DIP inside a longer UP trend. It can end or become a real turn: the EMAs can't tell which.",
        (Some(1), Some(-1)) => "A short-term BOUNCE inside a longer DOWN trend. It can fade or become a real turn: the EMAs can't tell which.",
        (Some(0), Some(1)) => "Long term UP, short term undecided: price is chopping around its 13 / 20 EMAs.",
        (Some(0), Some(-1)) => "Long term DOWN, short term undecided: price is chopping around its 13 / 20 EMAs.",
        (Some(1), Some(0)) => "Short term UP, but the 50 / 200 EMAs don't agree on a longer trend.",
        (Some(-1), Some(0)) => "Short term DOWN, but the 50 / 200 EMAs don't agree on a longer trend.",
        (Some(_), Some(_)) => "No clear EMA trend: price is moving sideways through its EMAs.",
        _ => "Waiting for more candles.",
    }
}

/// The 50 / 200 trend on daily candles against the one on 15-minute candles.
fn daily_vs_intraday(r: &[TfRow]) -> &'static str {
    match (r[4].trend(3, 5), r[3].trend(3, 5)) {
        (Some(1), Some(-1)) => "50 / 200: DAILY is still UP, 15 min has turned DOWN: a pullback inside the bigger up trend so far.",
        (Some(-1), Some(1)) => "50 / 200: DAILY is still DOWN, 15 min has turned UP: a recovery inside the bigger down trend so far.",
        (Some(1), Some(1)) => "50 / 200: DAILY and 15 min are both UP.",
        (Some(-1), Some(-1)) => "50 / 200: DAILY and 15 min are both DOWN.",
        (Some(_), Some(_)) => "50 / 200: DAILY or 15 min has no clear trend right now.",
        _ => "",
    }
}

fn arrow(s: i8) -> &'static str {
    match s {
        1 => "↗",
        -1 => "↘",
        _ => "→",
    }
}

fn trend_box(f: &mut Frame, area: Rect, title: &str, r: &[TfRow], counted: std::ops::Range<usize>, fast: usize, slow: usize, which: usize, all: Option<i8>) {
    let (w, c) = word(all);
    let (nf, ns) = (EMAS[fast], EMAS[slow]);
    let mut lines = vec![Line::from(vec![Span::styled(format!(" {w} "), Style::new().fg(Color::Black).bg(c).bold())]), Line::from("")];
    for (i, x) in r.iter().enumerate() {
        let grey = !counted.contains(&i);
        let Some(t) = x.trend(fast, slow) else {
            lines.push(Line::from(Span::styled(format!(" {:<7} not enough candles", x.name), Style::new().fg(DIM))));
            continue;
        };
        let (a, b) = (x.cells[fast].unwrap(), x.cells[slow].unwrap());
        let (tw, tc) = match t {
            1 => ("UP   ", GREEN),
            -1 => ("DOWN ", RED),
            _ => ("MIXED", GOLD),
        };
        let side = match (a.gap > 0.0, b.gap > 0.0) {
            (true, true) => "price above both",
            (false, false) => "price below both",
            _ => "price between them",
        };
        let cross = x.cross[which].map(|k| format!(" · crossed {k} candle{} ago", if k == 1 { "" } else { "s" })).unwrap_or_default();
        lines.push(Line::from(vec![
            Span::styled(format!(" {:<7}", x.name), Style::new().fg(if grey { DIM } else { Color::White })),
            Span::styled(tw, if grey { Style::new().fg(tc).add_modifier(Modifier::DIM) } else { Style::new().fg(tc).bold() }),
            Span::styled(format!("  {nf}{} {ns}{} · {nf} {} {ns} · {side}{cross}", arrow(a.slope), arrow(b.slope), if a.ema > b.ema { "above" } else { "below" }), Style::new().fg(if grey { DIM } else { Color::Gray })),
        ]));
    }
    f.render_widget(Paragraph::new(lines).block(Block::bordered().border_style(Style::new().fg(c)).title(title.to_string())), area);
}

pub fn draw(f: &mut Frame, area: Rect, app: &App) {
    let h = hist(app);
    let r = rows(app);
    let px = app.spot;
    let (s, l) = short_long(&r);
    let [top, mid, bot] = Layout::vertical([Constraint::Length(10), Constraint::Length(9), Constraint::Min(6)]).areas(area);

    // ── the table ──
    let head = Row::new(std::iter::once("CANDLES".to_string()).chain(EMAS.iter().map(|n| format!("{n} EMA"))).chain(["ABOVE".into(), "EMA ORDER".into()])).style(Style::new().fg(DIM).bold());
    let body: Vec<Row> = r
        .iter()
        .map(|x| {
            let mut c = vec![Cell::from(x.name).style(Style::new().bold())];
            for e in &x.cells {
                c.push(match e {
                    Some(e) => {
                        let col = if e.gap > 0.0 { GREEN } else { RED };
                        Cell::from(Line::from(vec![
                            Span::styled(format!("{}{}{:.0}", if e.gap > 0.0 { "▲" } else { "▼" }, if e.settled { "" } else { "~" }, e.ema), Style::new().fg(col).bold()),
                            Span::styled(format!(" {:+.0}{}", e.gap, arrow(e.slope)), Style::new().fg(col)),
                        ]))
                    }
                    None => Cell::from("–").style(Style::new().fg(DIM)),
                });
            }
            let (a, n) = x.above();
            c.push(Cell::from(format!("{a} of {n}")).style(Style::new().fg(if n == 0 { DIM } else if a == n { GREEN } else if a == 0 { RED } else { GOLD }).bold()));
            let (o, oc) = match x.order() {
                1 => ("stacked UP", GREEN),
                -1 => ("stacked DOWN", RED),
                _ => ("mixed", DIM),
            };
            c.push(Cell::from(o).style(Style::new().fg(oc)));
            Row::new(c)
        })
        .collect();
    let src = if app.mode == "DEMO" { "history: made up (demo)" } else if h.from_kite { "history: Kite, 45 days" } else if h.is_empty() { "history: today only" } else { "history: saved days" };
    f.render_widget(
        Table::new(body, std::iter::once(Constraint::Length(8)).chain(EMAS.iter().map(|_| Constraint::Fill(3))).chain([Constraint::Fill(3), Constraint::Fill(3)]))
            .header(head.bottom_margin(1))
            .column_spacing(1)
            .block(
                Block::bordered()
                    .title(format!(" {} {px:.1} · PRICE vs EMAs · ▲ above ▼ below (points away) · EMA ↗ rising ↘ falling ", crate::idx().name))
                    .title_bottom(Line::from(Span::styled(format!(" closed candles · {src} · daily to {} ", if h.daily_to.is_empty() { "–" } else { &h.daily_to }), Style::new().fg(DIM))).right_aligned()),
            ),
        top,
    );

    // ── the two trends ──
    let [sa, la] = Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(mid);
    trend_box(f, sa, " SHORT TERM · 13 and 20 EMA (counts 1 / 3 / 5 / 15 min) ", &r, 0..4, 1, 2, 0, s);
    trend_box(f, la, " LONG TERM · 50 and 200 EMA (counts 5 / 15 min + daily) ", &r, 2..5, 3, 5, 1, l);

    // ── plain words + nearest EMAs ──
    let [ta, na] = Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(bot);
    let (sw, sc) = word(s);
    let (lw, lc) = word(l);
    f.render_widget(
        Paragraph::new(vec![
            Line::from(vec![Span::raw(" Short term "), Span::styled(sw, Style::new().fg(sc).bold()), Span::raw(" · long term "), Span::styled(lw, Style::new().fg(lc).bold())]),
            Line::from(format!(" {}", plain(s, l))),
            Line::from(format!(" {}", daily_vs_intraday(&r))),
            Line::from(""),
            Line::from(Span::styled(" A trend needs 3 of 4: price vs the fast EMA, price vs the slow EMA, fast vs slow, slow EMA's slope.", Style::new().fg(DIM))),
            Line::from(Span::styled(" EMAs follow price, so they confirm a move late. Educational only, not investment advice.", Style::new().fg(DIM))),
        ])
        .wrap(Wrap { trim: false })
        .block(Block::bordered().border_style(Style::new().fg(GOLD)).title(Span::styled(" SUMMARY · in plain words ", Style::new().fg(GOLD).bold()))),
        ta,
    );
    let mut near: Vec<(f64, String)> = r.iter().flat_map(|x| x.cells.iter().enumerate().filter_map(move |(i, c)| c.filter(|c| c.settled && EMAS[i] >= 20).map(|c| (c.ema, format!("{} EMA {}", EMAS[i], x.name))))).collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    let n = (na.height.saturating_sub(3) / 2).clamp(1, 5) as usize;
    let split = near.partition_point(|x| x.0 <= px);
    let line = |x: &(f64, String), c: Color| Line::from(vec![Span::styled(format!(" {:>8.0} ", x.0), Style::new().fg(c).bold()), Span::styled(format!("{:>+6.0} pts  ", x.0 - px), Style::new().fg(c)), Span::raw(x.1.clone())]);
    let mut lines: Vec<Line> = near[split..].iter().take(n).rev().map(|x| line(x, RED)).collect();
    lines.push(Line::from(Span::styled(format!(" {px:>8.0}  ◀ {} now", crate::idx().name), Style::new().fg(GOLD).bold())));
    lines.extend(near[..split].iter().rev().take(n).map(|x| line(x, GREEN)));
    f.render_widget(Paragraph::new(lines).block(Block::bordered().title(" NEAREST EMAs · above and below price (20 and longer) ")), na);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rising_market_is_above_every_ema_and_a_falling_one_below() {
        let up: Vec<f64> = (0..500).map(|i| 25_000.0 + i as f64 * 2.0).collect();
        let r = row("1 min", &up, 26_010.0);
        assert_eq!((r.above(), r.order(), r.trend(1, 2), r.trend(3, 5)), ((6, 6), 1, Some(1), Some(1)));
        let dn: Vec<f64> = up.iter().rev().copied().collect();
        let r = row("1 min", &dn, 24_990.0);
        assert_eq!((r.above(), r.order(), r.trend(1, 2), r.trend(3, 5)), ((0, 6), -1, Some(-1), Some(-1)));
    }

    #[test]
    fn short_history_shows_nothing_for_long_emas() {
        let r = row("15 min", &(0..60).map(|i| 25_000.0 + i as f64).collect::<Vec<_>>(), 25_070.0);
        assert!(r.cells[3].is_some_and(|c| !c.settled) && r.cells[5].is_none());
        assert_eq!(r.trend(3, 5), None);
    }

    #[test]
    fn overall_counts_agreement() {
        assert_eq!(overall(&[Some(1), Some(1), Some(1)]), Some(2));
        assert_eq!(overall(&[Some(1), Some(1), Some(0), Some(0)]), Some(1));
        assert_eq!(overall(&[Some(1), Some(-1), Some(0)]), Some(0));
        assert_eq!(overall(&[Some(-1), Some(-1), None]), Some(-2));
        assert_eq!(overall(&[None]), None);
    }

    /// Kite's 45 days against the saved days (needs today's login, read-only):
    /// cargo test --release ema_kite_history -- --ignored --nocapture
    #[tokio::test]
    #[ignore]
    async fn ema_kite_history() {
        let _ = dotenvy::dotenv();
        let c = crate::kite::Creds::load().unwrap();
        let bars: Vec<Bar> = crate::kite::index_minutes(&c, 45).await.unwrap().into_iter().map(|(_, t, h, l, c)| Bar { t, o: c, h, l, c, ..Default::default() }).collect();
        let today = ist_date(chrono::Utc::now().timestamp());
        let (k, d) = (Hist::new(&bars, &today, true), Hist::new(&crate::replay::saved_bars_before(&today, 40), &today, false));
        println!("today {today} · {} 1-min candles from Kite · daily to {}", bars.len(), k.daily_to);
        let last = |h: &Hist, i: usize| h.tf[i].iter().map(|x| x.1).collect::<Vec<_>>();
        for (i, tf) in TFS.iter().enumerate() {
            let (a, b) = (row("", &last(&k, i), 1.0), row("", &last(&d, i), 1.0));
            println!("{tf:>2}m · {} candles · Kite vs saved: {}", k.tf[i].len(), EMAS.iter().enumerate().map(|(j, n)| format!("{n}: {:.1}/{:.1}", a.cells[j].unwrap().ema, b.cells[j].unwrap().ema)).collect::<Vec<_>>().join("  "));
        }
        assert!(k.tf[3].len() >= 400, "enough 15-min candles for a settled 200 EMA");
    }

    /// The 13 / 20 EMA of 3-minute candles is drawn on the chart and listed in GLANCE.
    #[test]
    #[ignore]
    fn ema1320_on_chart_and_glance() {
        let (mut app, _) = crate::replay::app_at("2026-12-22", 3 * 3600 + 100);
        for (v, want) in [(crate::View::Full, "3m EMA 13 20"), (crate::View::Glance, "EMA 13/20 3m")] {
            app.view = v;
            let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(200, 55)).unwrap();
            term.draw(|f| crate::ui::draw(f, &app)).unwrap();
            let b = term.backend().buffer().clone();
            let text: String = (0..55).map(|y| (0..200).map(|x| b[(x, y)].symbol().to_string()).collect::<String>() + "\n").collect();
            assert!(text.contains(want), "{} misses {want}\n{text}", v.name());
            for l in text.lines().filter(|l| l.contains("EMA 13")) {
                println!("{}", l.trim_end());
            }
        }
    }

    /// History + today must equal one straight run over all candles, and never use today's
    /// unfinished candle. Reads replays/: cargo test --release ema_screen -- --ignored --nocapture
    #[test]
    #[ignore]
    fn ema_screen() {
        let day = std::env::var("DAY").unwrap_or_else(|_| "2026-12-22".into());
        let (mut app, open) = crate::replay::app_at(&day, 3 * 3600 + 100);
        app.view = crate::View::Ema;
        let now = open + 3 * 3600 + 100;
        let mut all = crate::replay::saved_bars_before(&day, 40);
        all.extend(app.spot_bars.iter().filter(|b| ist_date(b.t) == day).cloned());
        let r = rows(&app);
        for (i, tf) in TFS.iter().enumerate() {
            let xs: Vec<f64> = crate::indicators::resample(&all, *tf, now).iter().map(|b| b.c).collect();
            for (k, n) in EMAS.iter().enumerate() {
                let want = *crate::signals::ema(&xs, *n).last().unwrap();
                assert!((r[i].cells[k].unwrap().ema - want).abs() < 0.05, "{tf}m {n} EMA {} vs {want}", r[i].cells[k].unwrap().ema);
            }
        }
        for (w, hgt) in [(220, 60), (160, 42), (120, 36)] {
            let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, hgt)).unwrap();
            term.draw(|f| crate::ui::draw(f, &app)).unwrap();
            let b = term.backend().buffer().clone();
            for y in 0..hgt {
                println!("{}", (0..w).map(|x| b[(x, y)].symbol().to_string()).collect::<String>().trim_end());
            }
        }
    }
}

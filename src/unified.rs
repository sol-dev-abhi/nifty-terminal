//! ALL INDICES (press M): NIFTY, BANKNIFTY and SENSEX on one screen, and whether they agree.
//!
//! Banks are the heaviest sector in NIFTY, and SENSEX holds mostly the same large companies, so
//! a NIFTY level means more when the other two sit at the same kind of level. Per index:
//! price, today's range, trend votes (as on GLANCE), futures price + OI, PCR, max pain, OI
//! walls and zones, the order-flow read of the nearest support / resistance, long-term levels
//! and the last signal. Below: all three on one % chart, and a CONFLUENCE score per side.
//!
//! Each index's row is built by the main loop with that index set as the thread index, so
//! point thresholds are scaled for it (`pts`).

use ratatui::{prelude::*, widgets::*};

use crate::App;

const RED: Color = Color::Rgb(235, 90, 90);
const GREEN: Color = Color::Rgb(80, 210, 120);
const DIM: Color = Color::DarkGray;
const GOLD: Color = Color::Rgb(240, 200, 80);
const CYAN: Color = Color::Rgb(90, 210, 230);
const PINK: Color = Color::Rgb(220, 130, 230);

/// One side (support or resistance) of one index, as checks.
#[derive(Clone, Debug, Default)]
pub struct Side {
    /// OI zone (label, distance in points: + = that far away, ≤ near = "at" it)
    pub zone: Option<(String, f64)>,
    pub at_zone: bool,
    /// order-flow read of the best level that side: (level, verdict, yes, of)
    pub flow: Option<(f64, &'static str, usize, usize)>,
    pub flow_ok: bool,
    /// futures 15m not pushing against this side (None = not enough history)
    pub fut_ok: Option<bool>,
}

impl Side {
    /// 0–3: at an OI zone · order flow backs it · futures not pushing through
    pub fn score(&self) -> usize {
        self.at_zone as usize + self.flow_ok as usize + (self.fut_ok == Some(true)) as usize
    }
}

#[derive(Clone, Debug, Default)]
pub struct Row {
    pub name: &'static str,
    pub mode: &'static str,
    pub spot: f64,
    pub prev: f64,
    pub day_lo: f64,
    pub day_hi: f64,
    pub expiry: String,
    /// GLANCE 15-minute trend votes: (word, strength, votes)
    pub trend: (&'static str, i32, usize),
    pub fut: Option<(&'static str, f64, f64)>,
    pub pcr: f64,
    pub max_pain: Option<f64>,
    pub walls: (Option<f64>, Option<f64>),
    pub sup: Side,
    pub res: Side,
    pub lt: (Option<(String, f64)>, Option<(String, f64)>),
    /// % change over the last 15 minutes
    pub mom15: Option<f64>,
    pub signal: Option<String>,
    pub feed: String,
    /// (minutes since 09:15, % from previous close), one point a minute
    pub series: Vec<(f64, f64)>,
    pub near: f64,
}

/// Midnight IST of the day `t` (unix s) falls on, as unix s.
fn ist_midnight(t: i64) -> i64 {
    t - (t + 19_800).rem_euclid(86_400)
}

impl App {
    /// Everything the ALL INDICES screen shows for this index (call with this index set).
    pub fn unified_row(&self) -> Row {
        let now = crate::now().timestamp();
        let day0 = ist_midnight(now);
        let open = day0 + 9 * 3600 + 15 * 60;
        let near = crate::pts(25.0);
        let today: Vec<(i64, f64)> = self.spot_hist.iter().copied().filter(|(t, p)| *t >= day0 && *p > 0.0).collect();
        let (mut lo, mut hi) = today.iter().fold((f64::MAX, f64::MIN), |a, (_, p)| (a.0.min(*p), a.1.max(*p)));
        if self.spot > 0.0 {
            lo = lo.min(self.spot);
            hi = hi.max(self.spot);
        }
        if lo > hi {
            (lo, hi) = (self.spot, self.spot);
        }
        let prev = self.spot_close;
        // one point a minute: the last sample of each minute
        let mut series: Vec<(f64, f64)> = Vec::new();
        if prev > 0.0 {
            let mut last_min = i64::MIN;
            for (t, p) in &today {
                let m = (t - open).div_euclid(60);
                let pt = (m as f64, (p / prev - 1.0) * 100.0);
                if m == last_min {
                    *series.last_mut().unwrap() = pt;
                } else {
                    series.push(pt);
                    last_min = m;
                }
            }
        }
        let mom15 = self.spot_hist.back().and_then(|(t1, p1)| {
            let (_, p0) = self.spot_hist.iter().rev().find(|(t, _)| t1 - t >= 15 * 60)?;
            (*p0 > 0.0).then(|| (p1 / p0 - 1.0) * 100.0)
        });
        let votes = crate::glance::votes_w(self, 15);
        let (word, _, st, n) = crate::glance::bias(&votes);
        let fut = self.fut_buildup(15).map(|(k, dp, doi)| (k.label(), dp, doi));
        let z = self.oi_zones();
        let (fsup, fres) = crate::flow::best(self, now);
        let fut_ok = |support: bool| {
            self.fut_buildup(15).map(|(k, _, _)| {
                !matches!((support, k), (true, crate::buildup::Kind::ShortBuildup) | (false, crate::buildup::Kind::LongBuildup))
            })
        };
        let side = |support: bool| {
            let zone = if support { z.support.as_ref() } else { z.resist.as_ref() };
            let zone = zone.map(|zn| (zn.label(), if support { self.spot - zn.hi } else { zn.lo - self.spot }));
            let read = if support { fsup.as_ref() } else { fres.as_ref() };
            let flow = read.map(|r| {
                let (y, of) = r.score();
                (r.level, r.verdict(), y, of)
            });
            Side {
                at_zone: zone.as_ref().is_some_and(|(_, d)| *d <= near),
                flow_ok: flow.is_some_and(|(lvl, v, _, _)| matches!(v, "likely" | "STRONG") && (self.spot - lvl).abs() <= near * 1.6),
                zone,
                flow,
                fut_ok: fut_ok(support),
            }
        };
        let (below, above) = crate::levels::around(&self.lt_levels, self.spot);
        let signal = self.sig.log.last().filter(|s| s.at / 1000 >= day0).map(|s| {
            let at = chrono::DateTime::from_timestamp(s.at / 1000 + 19_800, 0).map(|d| d.format("%H:%M").to_string()).unwrap_or_default();
            format!("{} · {} {at} · score {}", s.side(), s.strategy.name(), s.score)
        });
        let feed = match self.feed_down {
            Some(since) => format!("FEED DOWN {}s ↻", now - since),
            None => self.mode.to_string(),
        };
        Row {
            name: crate::idx().name,
            mode: self.mode,
            spot: self.spot,
            prev,
            day_lo: lo,
            day_hi: hi,
            expiry: self.expiry.clone(),
            trend: (word, st, n),
            fut,
            pcr: self.pcr(),
            max_pain: self.max_pain(),
            walls: self.oi_walls(),
            sup: side(true),
            res: side(false),
            lt: (below.map(|l| (l.short(), l.price - self.spot)), above.map(|l| (l.short(), l.price - self.spot))),
            mom15,
            signal,
            feed,
            series,
            near,
        }
    }
}

/// The cross-index read for one side: (score, of, line per index).
pub fn side_score(rows: &[Row], support: bool) -> (usize, usize) {
    let got: usize = rows.iter().map(|r| if support { r.sup.score() } else { r.res.score() }).sum();
    (got, rows.len() * 3)
}

/// Plain-English verdict lines.
pub fn verdict(rows: &[Row]) -> Vec<(String, Color)> {
    let mut out = Vec::new();
    if rows.len() < 2 {
        out.push(("Only one index loaded so far — the others load in the background.".into(), DIM));
        return out;
    }
    let (s, of) = side_score(rows, true);
    let (r, _) = side_score(rows, false);
    let at_s: Vec<&str> = rows.iter().filter(|x| x.sup.at_zone).map(|x| x.name).collect();
    let at_r: Vec<&str> = rows.iter().filter(|x| x.res.at_zone).map(|x| x.name).collect();
    let strong = of * 2 / 3;
    if s >= strong && s > r {
        out.push((format!("SUPPORT confluence {s}/{of}: {} at support — bounce (CE) setups have the most backing", join(&at_s)), GREEN));
    } else if r >= strong && r > s {
        out.push((format!("RESISTANCE confluence {r}/{of}: {} at resistance — rejection (PE) setups have the most backing", join(&at_r)), RED));
    } else if !at_s.is_empty() && at_s.len() < rows.len() {
        out.push((format!("Mixed: only {} at support — the others are not confirming the level", join(&at_s)), GOLD));
    } else if !at_r.is_empty() && at_r.len() < rows.len() {
        out.push((format!("Mixed: only {} at resistance — the others are not confirming the level", join(&at_r)), GOLD));
    } else {
        out.push(("No index is at an OI level right now — mid-range, no cross-index setup".into(), DIM));
    }
    // trend agreement
    let ups = rows.iter().filter(|x| x.trend.1 >= 3).count();
    let downs = rows.iter().filter(|x| x.trend.1 <= -3).count();
    out.push(match (ups, downs) {
        (u, 0) if u == rows.len() => (format!("Trend 15m: all {u} UP — a move every index joins"), GREEN),
        (0, d) if d == rows.len() => (format!("Trend 15m: all {d} DOWN — a move every index joins"), RED),
        (u, d) if u > 0 && d > 0 => (format!("Trend 15m: split ({u} up, {d} down) — indices disagree, chop is likely"), GOLD),
        (u, d) => (format!("Trend 15m: {u} up · {d} down · {} sideways", rows.len() - u - d), DIM),
    });
    // leader / divergence on 15-minute momentum
    let mut m: Vec<(&str, f64)> = rows.iter().filter_map(|x| x.mom15.map(|v| (x.name, v))).collect();
    if m.len() >= 2 {
        m.sort_by(|a, b| b.1.total_cmp(&a.1));
        let (top, bot) = (m[0], m[m.len() - 1]);
        let list = m.iter().map(|(n, v)| format!("{n} {v:+.2}%")).collect::<Vec<_>>().join(" · ");
        if top.1 > 0.05 && bot.1 < -0.05 {
            out.push((format!("Divergence 15m: {list} — {} and {} pull opposite ways", top.0, bot.0), GOLD));
        } else {
            let lead = if top.1.abs() >= bot.1.abs() { top } else { bot };
            out.push((format!("15m move: {list} · {} leads", lead.0), DIM));
        }
    }
    out
}

fn join(v: &[&str]) -> String {
    match v.len() {
        0 => "none".into(),
        _ => v.join(" + "),
    }
}

fn colour_of(name: &str) -> Color {
    match name {
        "NIFTY" => GOLD,
        "BANKNIFTY" => CYAN,
        _ => PINK,
    }
}

fn up_down(x: f64) -> Color {
    if x > 0.0 {
        GREEN
    } else if x < 0.0 {
        RED
    } else {
        DIM
    }
}

fn dist(d: f64) -> String {
    format!("{d:+.0}")
}

fn tick(ok: Option<bool>) -> Span<'static> {
    match ok {
        Some(true) => Span::styled("✓", Style::new().fg(GREEN)),
        Some(false) => Span::styled("✗", Style::new().fg(RED)),
        None => Span::styled("·", Style::new().fg(DIM)),
    }
}

fn range_bar(r: &Row, w: usize) -> Vec<Span<'static>> {
    let span = (r.day_hi - r.day_lo).max(1e-9);
    let pos = (((r.spot - r.day_lo) / span) * (w as f64 - 1.0)).round().clamp(0.0, w as f64 - 1.0) as usize;
    let mut s = String::new();
    for i in 0..w {
        s.push(if i == pos { '●' } else { '━' });
    }
    let (a, b) = s.split_at(s.char_indices().nth(pos).map(|(i, _)| i).unwrap_or(0));
    let (dot, rest) = b.split_at(b.chars().next().map(|c| c.len_utf8()).unwrap_or(0));
    vec![
        Span::styled(a.to_string(), Style::new().fg(RED)),
        Span::styled(dot.to_string(), Style::new().fg(Color::White).bold()),
        Span::styled(rest.to_string(), Style::new().fg(GREEN)),
    ]
}

fn side_line(label: &'static str, s: &Side, support: bool) -> Line<'static> {
    let col = if support { GREEN } else { RED };
    let mut v = vec![Span::styled(label, Style::new().fg(col))];
    match &s.zone {
        Some((l, d)) => {
            v.push(Span::raw(format!("{l} ({}) ", dist(if support { -d } else { *d }))));
            if s.at_zone {
                v.push(Span::styled(if support { "AT SUPPORT " } else { "AT RESIST " }, Style::new().fg(Color::Black).bg(col).bold()));
                v.push(Span::raw(" "));
            }
        }
        None => v.push(Span::styled("no OI zone ", Style::new().fg(DIM))),
    }
    v.push(Span::styled(format!("{}/3 ", s.score()), Style::new().fg(if s.score() >= 2 { col } else { DIM }).bold()));
    Line::from(v)
}

fn card(r: &Row, active: bool, width: u16) -> Paragraph<'static> {
    let chg = r.spot - r.prev;
    let pct = if r.prev > 0.0 { chg / r.prev * 100.0 } else { 0.0 };
    let arrow = if chg >= 0.0 { "▲" } else { "▼" };
    let bar_w = (width as usize).saturating_sub(24).clamp(8, 30);
    let mut lines: Vec<Line> = Vec::new();
    lines.push(Line::from(vec![
        Span::styled(format!("{:.2} ", r.spot), Style::new().bold()),
        Span::styled(format!("{arrow} {chg:+.2} ({pct:+.2}%)"), Style::new().fg(up_down(chg)).bold()),
    ]));
    let mut range = vec![Span::styled(format!("day L {:.0} ", r.day_lo), Style::new().fg(DIM))];
    range.extend(range_bar(r, bar_w));
    range.push(Span::styled(format!(" H {:.0}", r.day_hi), Style::new().fg(DIM)));
    lines.push(Line::from(range));
    lines.push(Line::from(Span::styled(format!("prev close {:.2} · expiry {}", r.prev, r.expiry), Style::new().fg(DIM))));
    let tcol = if r.trend.1 >= 3 { GREEN } else if r.trend.1 <= -3 { RED } else { GOLD };
    lines.push(Line::from(vec![
        Span::styled("trend 15m  ", Style::new().fg(DIM)),
        Span::styled(r.trend.0.to_string(), Style::new().fg(tcol).bold()),
        Span::styled(format!(" ({:+}, {} votes)", r.trend.1, r.trend.2), Style::new().fg(DIM)),
    ]));
    lines.push(match r.fut {
        Some((k, dp, doi)) => Line::from(vec![
            Span::styled("FUT 15m    ", Style::new().fg(DIM)),
            Span::styled(k.to_string(), Style::new().bold()),
            Span::raw(format!(" {dp:+.0} pts · OI {:+.1}%", doi * 100.0)),
        ]),
        None => Line::from(Span::styled("FUT 15m    building history", Style::new().fg(DIM))),
    });
    let wall = |w: Option<f64>| w.map(|x| format!("{x:.0} ({})", dist(x - r.spot))).unwrap_or_else(|| "–".into());
    lines.push(Line::from(vec![
        Span::styled("PCR ", Style::new().fg(DIM)),
        Span::raw(format!("{:.2}", r.pcr)),
        Span::styled(" · max pain ", Style::new().fg(DIM)),
        Span::raw(r.max_pain.map(|m| format!("{m:.0}")).unwrap_or_else(|| "–".into())),
        Span::styled(" · mom 15m ", Style::new().fg(DIM)),
        match r.mom15 {
            Some(m) => Span::styled(format!("{m:+.2}%"), Style::new().fg(up_down(m))),
            None => Span::styled("–", Style::new().fg(DIM)),
        },
    ]));
    lines.push(Line::from(vec![
        Span::styled("walls call ", Style::new().fg(DIM)),
        Span::styled(wall(r.walls.0), Style::new().fg(RED)),
        Span::styled(" · put ", Style::new().fg(DIM)),
        Span::styled(wall(r.walls.1), Style::new().fg(GREEN)),
    ]));
    lines.push(side_line("S ", &r.sup, true));
    lines.push(Line::from(vec![
        Span::styled("   zone ", Style::new().fg(DIM)),
        tick(Some(r.sup.at_zone)),
        Span::styled(" flow ", Style::new().fg(DIM)),
        tick(r.sup.flow.map(|_| r.sup.flow_ok)),
        Span::styled(" fut ", Style::new().fg(DIM)),
        tick(r.sup.fut_ok),
        Span::styled(r.sup.flow.map(|(l, v, y, of)| format!("  flow {l:.0} {} {y}/{of}", if v == "not confirmed" { "unconf." } else { v })).unwrap_or_default(), Style::new().fg(DIM)),
    ]));
    lines.push(side_line("R ", &r.res, false));
    lines.push(Line::from(vec![
        Span::styled("   zone ", Style::new().fg(DIM)),
        tick(Some(r.res.at_zone)),
        Span::styled(" flow ", Style::new().fg(DIM)),
        tick(r.res.flow.map(|_| r.res.flow_ok)),
        Span::styled(" fut ", Style::new().fg(DIM)),
        tick(r.res.fut_ok),
        Span::styled(r.res.flow.map(|(l, v, y, of)| format!("  flow {l:.0} {} {y}/{of}", if v == "not confirmed" { "unconf." } else { v })).unwrap_or_default(), Style::new().fg(DIM)),
    ]));
    let lt = |x: &Option<(String, f64)>, c: Color| match x {
        Some((l, d)) => Span::styled(format!("{l} ({}) ", dist(*d)), Style::new().fg(c)),
        None => Span::styled("– ", Style::new().fg(DIM)),
    };
    lines.push(Line::from(vec![Span::styled("long-term ▼ ", Style::new().fg(DIM)), lt(&r.lt.0, GREEN), Span::styled("▲ ", Style::new().fg(DIM)), lt(&r.lt.1, RED)]));
    lines.push(match &r.signal {
        Some(s) => Line::from(vec![Span::styled("signal ⚡ ", Style::new().fg(GOLD)), Span::raw(s.clone())]),
        None => Line::from(Span::styled("signal – none today", Style::new().fg(DIM))),
    });
    let feed_col = if r.feed.starts_with("FEED DOWN") { RED } else { DIM };
    let title = Line::from(vec![
        Span::styled(format!(" {} ", r.name), Style::new().fg(colour_of(r.name)).bold()),
        Span::styled(format!("{} ", r.feed), Style::new().fg(feed_col)),
        if active { Span::styled("◀ active (I) ", Style::new().fg(Color::Black).bg(GOLD)) } else { Span::raw("") },
    ]);
    let border = if active { Style::new().fg(GOLD) } else { Style::new().fg(DIM) };
    Paragraph::new(lines).block(Block::bordered().border_style(border).title(title))
}

fn pct_chart(rows: &[Row]) -> Chart<'_> {
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    let mut x_max: f64 = 375.0;
    for r in rows {
        for (x, y) in &r.series {
            lo = lo.min(*y);
            hi = hi.max(*y);
            x_max = x_max.max(*x);
        }
    }
    if lo > hi {
        (lo, hi) = (-0.5, 0.5);
    }
    lo = lo.min(0.0);
    hi = hi.max(0.0);
    let pad = ((hi - lo) * 0.08).max(0.05);
    let (lo, hi) = (lo - pad, hi + pad);
    let datasets: Vec<Dataset> = rows
        .iter()
        .map(|r| {
            Dataset::default()
                .name(format!("{} {:+.2}%", r.name, r.series.last().map(|p| p.1).unwrap_or(0.0)))
                .marker(symbols::Marker::Braille)
                .graph_type(GraphType::Line)
                .style(Style::new().fg(colour_of(r.name)))
                .data(&r.series)
        })
        .collect();
    let hm = |m: f64| {
        let t = 9 * 60 + 15 + m as i64;
        format!("{:02}:{:02}", t / 60, t % 60)
    };
    // names in the title (a legend box would sit on top of the lines)
    let mut title = vec![Span::styled(" % from previous close · ", Style::new().fg(DIM))];
    for r in rows {
        let last = r.series.last().map(|p| p.1).unwrap_or(0.0);
        title.push(Span::styled(format!("━ {} ", r.name), Style::new().fg(colour_of(r.name)).bold()));
        title.push(Span::styled(format!("{last:+.2}%  "), Style::new().fg(up_down(last))));
    }
    Chart::new(datasets)
        .block(Block::bordered().title(Line::from(title)))
        .legend_position(None)
        .x_axis(Axis::default().bounds([0.0, x_max]).labels([hm(0.0), hm(x_max / 2.0), hm(x_max)]).style(Style::new().fg(DIM)))
        .y_axis(Axis::default().bounds([lo, hi]).labels([format!("{lo:+.2}%"), "0".to_string(), format!("{hi:+.2}%")]).style(Style::new().fg(DIM)))
}

/// Draw the whole ALL INDICES screen. `names` = indices still loading.
pub fn draw(f: &mut Frame, rows: &[Row], active: &str, loading: &[&str], status: &str) {
    let area = f.area();
    let outer = Block::bordered()
        .title(Line::from(vec![
            Span::styled(" ALL INDICES (M) ", Style::new().fg(GOLD).bold()),
            Span::styled("NIFTY · BANKNIFTY · SENSEX — do they agree? ", Style::new().fg(DIM)),
        ]))
        .title_bottom(Line::from(Span::styled(" M / Esc back · I change the active index · q quit ", Style::new().fg(DIM))));
    let inner = outer.inner(area);
    f.render_widget(outer, area);
    let parts = Layout::vertical([Constraint::Length(15), Constraint::Min(6), Constraint::Length(7), Constraint::Length(1)]).split(inner);
    let n = (rows.len() + loading.len()).max(1) as u32;
    let cols = Layout::horizontal((0..n).map(|_| Constraint::Ratio(1, n))).split(parts[0]);
    for (i, r) in rows.iter().enumerate() {
        f.render_widget(card(r, r.name == active, cols[i].width), cols[i]);
    }
    for (j, name) in loading.iter().enumerate() {
        let c = cols[rows.len() + j];
        f.render_widget(
            Paragraph::new(Span::styled("loading… (chain, futures, history)", Style::new().fg(DIM)))
                .block(Block::bordered().border_style(Style::new().fg(DIM)).title(Span::styled(format!(" {name} "), Style::new().fg(colour_of(name)).bold()))),
            c,
        );
    }
    f.render_widget(pct_chart(rows), parts[1]);
    // confluence
    let (s, of) = side_score(rows, true);
    let (r, _) = side_score(rows, false);
    let bar = |x: usize, c: Color| -> Vec<Span<'static>> {
        let w = 27;
        let k = if of > 0 { x * w / of } else { 0 };
        vec![Span::styled("█".repeat(k), Style::new().fg(c)), Span::styled("░".repeat(w - k), Style::new().fg(DIM)), Span::styled(format!(" {x}/{of}  "), Style::new().fg(c).bold())]
    };
    let per = |support: bool| -> String {
        rows.iter().map(|x| format!("{} {}", x.name, if support { x.sup.score() } else { x.res.score() })).collect::<Vec<_>>().join(" · ")
    };
    let mut lines: Vec<Line> = Vec::new();
    let mut l1 = vec![Span::styled(" SUPPORT    ", Style::new().fg(GREEN).bold())];
    l1.extend(bar(s, GREEN));
    l1.push(Span::styled(per(true), Style::new().fg(DIM)));
    lines.push(Line::from(l1));
    let mut l2 = vec![Span::styled(" RESISTANCE ", Style::new().fg(RED).bold())];
    l2.extend(bar(r, RED));
    l2.push(Span::styled(per(false), Style::new().fg(DIM)));
    lines.push(Line::from(l2));
    for (t, c) in verdict(rows) {
        lines.push(Line::from(Span::styled(format!(" {t}"), Style::new().fg(c))));
    }
    lines.push(Line::from(Span::styled(
        " per index, per side: at an OI zone · order flow backs the level · futures 15m not pushing through. Signals add +5 for each other index at the same level.",
        Style::new().fg(DIM),
    )));
    f.render_widget(Paragraph::new(lines).block(Block::bordered().title(" CONFLUENCE ").title_style(Style::new().fg(GOLD))), parts[2]);
    f.render_widget(Paragraph::new(Span::styled(format!(" {status}"), Style::new().fg(DIM))), parts[3]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &'static str, sup: bool, res: bool, trend: i32, mom: f64) -> Row {
        let side = |at: bool| Side { zone: Some(("x".into(), if at { 5.0 } else { 200.0 })), at_zone: at, flow: None, flow_ok: at, fut_ok: Some(true) };
        Row { name, trend: ("", trend, 5), sup: side(sup), res: side(res), mom15: Some(mom), ..Default::default() }
    }

    #[test]
    fn all_three_at_support_is_support_confluence() {
        let rows = vec![row("NIFTY", true, false, 3, 0.1), row("BANKNIFTY", true, false, 3, 0.2), row("SENSEX", true, false, 3, 0.1)];
        let (s, of) = side_score(&rows, true);
        assert_eq!((s, of), (9, 9));
        let v = verdict(&rows);
        assert!(v[0].0.starts_with("SUPPORT confluence 9/9"), "{v:?}");
        assert!(v[1].0.contains("all 3 UP"), "{v:?}");
        assert!(v[2].0.contains("BANKNIFTY leads"), "{v:?}");
    }

    #[test]
    fn one_index_alone_at_support_is_mixed_and_opposite_moves_are_divergence() {
        let rows = vec![row("NIFTY", true, false, 3, 0.2), row("BANKNIFTY", false, false, -3, -0.3), row("SENSEX", false, false, 0, 0.0)];
        let v = verdict(&rows);
        assert!(v[0].0.starts_with("Mixed: only NIFTY at support"), "{v:?}");
        assert!(v[1].0.contains("split"), "{v:?}");
        assert!(v[2].0.starts_with("Divergence 15m"), "{v:?}");
    }
}

//! ui.rs — draws one frame. Pure function of `App`: no state lives here.
//!
//!  ┌ header: NIFTY spot · PCR · max pain · OI walls ───────────────────────┐
//!  │ option chain (OI bars, LTP)        │ order book of selected option   │
//!  │                                    ├─────────────────────────────────┤
//!  │                                    │ liquidity + market-order maths  │
//!  ├ your open orders ───────────────────────────────────────────────────┤

use crate::trade::{Confirm, Ticket};
use crate::{
    profile_bucket, sweep, App, Bar, Contract, Level, SrKind, Tick, View, CHART_WINDOWS, FUT_TFS, LADDER_STALE_SECS,
    LADDER_STEPS, NEAR_POINTS,
};
use ratatui::{prelude::*, widgets::*};

const RED: Color = Color::Rgb(235, 90, 90);
const GREEN: Color = Color::Rgb(80, 210, 120);
const DIM: Color = Color::DarkGray;
/// WL (5-session low) in the chain's range view.
const BLUE_WL: Color = Color::Rgb(120, 160, 255);
const GOLD: Color = Color::Rgb(240, 200, 80);
const BLUE: Color = Color::Rgb(150, 190, 255);
const CALL_TINT: Color = Color::Rgb(55, 24, 28); // faint red: call wall / call OI building
const PUT_TINT: Color = Color::Rgb(20, 48, 30); // faint green: put wall / put OI building
const SELECT: Color = Color::Rgb(230, 120, 230); // the strike you are on

pub fn draw(f: &mut Frame, app: &App) {
    // Each view decides where panels go. A panel that is None is simply not drawn.
    let mut p = Areas::default();
    let [top, rest] = Layout::vertical([Constraint::Length(7), Constraint::Min(10)]).areas(f.area());
    p.header = Some(top);
    match app.view {
        View::Full => {
            let [middle, bottom] = Layout::vertical([Constraint::Min(16), Constraint::Length(9)]).areas(rest);
            let [left, right] = Layout::horizontal([Constraint::Percentage(56), Constraint::Percentage(44)]).areas(middle);
            let [book, liq] = Layout::vertical([Constraint::Min(13), Constraint::Length(6)]).areas(right);
            let [trades, chart] = Layout::horizontal([Constraint::Percentage(48), Constraint::Percentage(52)]).areas(bottom);
            (p.chain, p.book, p.liquidity, p.trades, p.chart) = (Some(left), Some(book), Some(liq), Some(trades), Some(chart));
        }
        View::Minimal => {
            let [middle, bottom] = Layout::vertical([Constraint::Min(12), Constraint::Length(8)]).areas(rest);
            let [left, right] = Layout::horizontal([Constraint::Percentage(54), Constraint::Percentage(46)]).areas(middle);
            (p.chain, p.book, p.chart) = (Some(left), Some(right), Some(bottom));
        }
        View::Book => {
            let [left, right] = Layout::horizontal([Constraint::Percentage(55), Constraint::Percentage(45)]).areas(rest);
            let [liq, trades, chart] =
                Layout::vertical([Constraint::Length(6), Constraint::Min(6), Constraint::Length(9)]).areas(right);
            (p.book, p.liquidity, p.trades, p.chart) = (Some(left), Some(liq), Some(trades), Some(chart));
        }
        View::Futures => {
            let [left, right] = Layout::horizontal([Constraint::Percentage(66), Constraint::Percentage(34)]).areas(rest);
            let [candles, volume] = Layout::vertical([Constraint::Min(10), Constraint::Length(9)]).areas(left);
            let [profile, walls] = Layout::vertical([Constraint::Percentage(55), Constraint::Percentage(45)]).areas(right);
            fut_candles(f, candles, app);
            fut_volume(f, volume, app);
            fut_profile(f, profile, app);
            fut_walls(f, walls, app);
            p.fut = [Some(candles), Some(volume), Some(profile), Some(walls)];
        }
        View::Glance => {
            p.header = None;
            crate::glance::draw(f, f.area(), app);
        }
        View::Volume => crate::volview::draw(f, rest, app),
        View::Vwap => crate::vwapview::draw(f, rest, app),
        View::Profile => crate::profile::draw(f, rest, app),
        View::Cycle => crate::cycle::draw(f, rest, app),
        View::Dash => crate::dash::draw(f, rest, app),
        View::Orb => crate::orb::draw(f, rest, app),
        View::Ema => crate::emaview::draw(f, rest, app),
    }

    if app.view != View::Glance {
        header(f, top, app);
    }
    if let Some(a) = p.chain {
        chain(f, a, app);
    }
    if let Some(a) = p.book {
        if app.book_classic { order_book(f, a, app) } else { ladder(f, a, app) }
    }
    if let Some(a) = p.liquidity {
        liquidity(f, a, app);
    }
    if let Some(a) = p.trades {
        if app.trade.show_orders { my_orders(f, a, app) } else { positions(f, a, app) }
    }
    if let Some(a) = p.chart {
        spot_chart(f, a, app);
    }
    let (left, book_area, liq_area, orders_area, chart_area, fut) = (p.chain, p.book, p.liquidity, p.trades, p.chart, p.fut);

    // Guided tour: thick gold border around the panel being explained + an info box.
    if let Some(step) = app.tour {
        let (panel, title, body) = TOUR[step];
        let target = match panel {
            Panel::Header => Some(top),
            Panel::Chain => left,
            Panel::Book => book_area,
            Panel::Liquidity => liq_area,
            Panel::Orders => orders_area,
            Panel::Chart => chart_area,
            Panel::FutCandles => fut[0],
            Panel::FutVolume => fut[1],
            Panel::FutProfile => fut[2],
            Panel::FutWalls => fut[3],
            Panel::None | Panel::GlanceView | Panel::VolumeView | Panel::VwapView | Panel::ProfileView | Panel::CycleView | Panel::DashView | Panel::OrbView => None,
        };
        if let Some(rect) = target {
            // Left/right/bottom only, so the panel's own title on the top edge stays readable.
            let glow = Block::new()
                .borders(Borders::LEFT | Borders::RIGHT | Borders::BOTTOM)
                .border_type(BorderType::Thick)
                .border_style(Style::new().fg(GOLD).bold());
            f.render_widget(glow, rect);
        }
        // Put the info box on the side away from the highlighted panel.
        let area = f.area();
        let (w, h) = (area.width.min(96), area.height.min(13));
        let x = match panel {
            Panel::Chain | Panel::Orders | Panel::FutCandles | Panel::FutVolume => area.width.saturating_sub(w + 1),
            Panel::Book | Panel::Liquidity | Panel::Chart | Panel::FutProfile | Panel::FutWalls => 1,
            _ => (area.width.saturating_sub(w)) / 2,
        };
        let y = match panel {
            Panel::Orders | Panel::Chart | Panel::FutVolume => 5,
            Panel::GlanceView | Panel::VolumeView => area.height.saturating_sub(h + 1),
            _ => area.height.saturating_sub(h + 1).min(9),
        };
        let footer = format!(" step {}/{} · n next · b back · Esc end tour ", step + 1, TOUR.len());
        popup(f, Rect::new(x, y, w, h), title, body, &footer);
    } else if app.help {
        let area = f.area();
        let (w, h) = (area.width.min(100), area.height.min(40));
        let rect = Rect::new((area.width - w) / 2, (area.height - h) / 2, w, h);
        popup(f, rect, " ? HELP ", HELP, " ? or Esc to close ");
    }

    if let Some(advice) = &app.advice_popup {
        advice_popup(f, advice);
    }
    if let Some(which) = app.payoff_popup {
        crate::payoff::draw(f, app, which);
    }
    if app.paths_popup {
        paths_popup(f, app);
    }
    // Signals: the window (i) or the flash banner for a fresh signal.
    let now_ms = crate::now().timestamp_millis();
    if app.sig.popup {
        signals_popup(f, app, now_ms);
    } else if let Some(s) = app.sig.flash(now_ms) {
        if app.tour.is_none() && !app.help {
            signal_banner(f, s, now_ms);
        }
    }

    // Trading popups go on top of everything.
    if let Some(t) = &app.trade.ticket {
        ticket_popup(f, app, t);
    } else if let Some(c) = &app.trade.confirm {
        confirm_popup(f, app, c);
    }
}

/// Where each panel sits in the current view (None = hidden in this view).
#[derive(Default)]
struct Areas {
    header: Option<Rect>,
    chain: Option<Rect>,
    book: Option<Rect>,
    liquidity: Option<Rect>,
    trades: Option<Rect>,
    chart: Option<Rect>,
    // FUTURES view panels (for the tour highlight)
    fut: [Option<Rect>; 4],
}

/// Indian-style rupees: 1234567.8 → "12,34,568"
pub(crate) fn inr(x: f64) -> String {
    let n = x.abs().round() as i64;
    let digits = n.to_string();
    let (head, tail) = if digits.len() > 3 { digits.split_at(digits.len() - 3) } else { ("", digits.as_str()) };
    let mut out = String::new();
    for (i, ch) in head.chars().enumerate() {
        if i > 0 && (head.len() - i) % 2 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if !head.is_empty() {
        out.push(',');
    }
    out.push_str(tail);
    format!("{}₹{out}", if x < 0.0 { "-" } else { "" })
}

pub(crate) fn greeks_line(app: &App, c: &Contract) -> String {
    match app.greeks(&Some(c.clone())) {
        Some(g) => format!(
            " IV {:.1}% · Δ {:+.2} · Θ {:.1}/day ({} per lot) · Vega {:.1} · Γ {:.4} ",
            g.iv * 100.0,
            g.delta,
            g.theta_day,
            inr(g.theta_day * c.lot as f64),
            g.vega,
            g.gamma
        ),
        None => " IV/Greeks: waiting for a valid price ".into(),
    }
}

// ───────────── NIFTY future: candles, volume, volume-at-price, resting size ─────────────
//
// These draw straight into the screen buffer, cell by cell: `buf.cell_mut((x, y))`.
// That's how you draw anything ratatui has no widget for (here: candlesticks).

const AXIS_W: u16 = 9; // width of the price / volume labels on the left

/// The candles that fit in `width` columns (one column per candle), newest on the right.
fn visible_candles(app: &App, width: u16) -> Vec<Bar> {
    let all = app.fut_candles();
    all[all.len().saturating_sub(width as usize)..].to_vec()
}

fn fut_candles(f: &mut Frame, area: Rect, app: &App) {
    let tick = app.fut.as_ref().and_then(|c| app.ticks.get(&c.token)).cloned().unwrap_or_default();
    let ltp = if tick.ltp > 0.0 { tick.ltp } else { app.fut_bars.last().map(|b| b.c).unwrap_or(0.0) };
    let name = app.fut.as_ref().map(|c| c.symbol.clone()).unwrap_or_else(|| format!("{} FUT", crate::idx().name));
    let title = Line::from(vec![
        Span::styled(format!(" {name} {ltp:.1} "), Style::new().fg(up_down(ltp - tick.close)).bold()),
        Span::styled(format!("· basis {:+.1} ", ltp - app.spot), Style::new().fg(GOLD)),
        Span::styled(
            format!("· day vol {} lots · OI {} · {}m candles (t) ", short(tick.volume as f64 / 65.0), short(tick.oi as f64), FUT_TFS[app.fut_tf]),
            Style::new().fg(DIM),
        ),
    ]);
    let mut pk = vec![Span::styled(" PRICE + OI ", Style::new().fg(Color::Black).bg(GOLD).bold())];
    for m in [5, 15, 30] {
        pk.push(Span::styled(format!(" {m}m "), Style::new().fg(DIM)));
        match app.fut_buildup(m) {
            Some((k, dp, doi)) => {
                pk.push(Span::styled(k.label(), Style::new().fg(kind_color(k)).bold()));
                pk.push(Span::styled(format!(" {dp:+.0}p OI {:+.1}% ", doi * 100.0), Style::new().fg(DIM)));
            }
            None => pk.push(Span::styled("… ", Style::new().fg(DIM))),
        }
    }
    let block = Block::bordered().title(title).title_bottom(Line::from(pk));
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.width <= AXIS_W + 2 || inner.height < 3 {
        return;
    }
    let plot = Rect { x: inner.x + AXIS_W, width: inner.width - AXIS_W, ..inner };
    let bars = visible_candles(app, plot.width);
    if bars.is_empty() {
        f.render_widget(Paragraph::new(" waiting for future prices / history…").style(Style::new().fg(DIM)), plot);
        return;
    }
    let hi = bars.iter().map(|b| b.h).fold(f64::MIN, f64::max).max(ltp);
    let lo = bars.iter().map(|b| b.l).fold(f64::MAX, f64::min).min(ltp);
    let span = (hi - lo).max(1.0);
    let rows = plot.height as f64;
    let y_of = |p: f64| plot.y + (((hi - p) / span) * (rows - 1.0)).round().clamp(0.0, rows - 1.0) as u16;

    let buf = f.buffer_mut();
    for (i, b) in bars.iter().enumerate() {
        let x = plot.x + i as u16;
        let color = if b.c >= b.o { GREEN } else { RED };
        for y in y_of(b.h)..=y_of(b.l) {
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.set_symbol("│").set_fg(color); // wick: high → low
            }
        }
        for y in y_of(b.o.max(b.c))..=y_of(b.o.min(b.c)) {
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.set_symbol("█").set_fg(color); // body: open → close
            }
        }
    }
    for p in [hi, (hi + lo) / 2.0, lo] {
        buf.set_string(inner.x, y_of(p), format!("{p:>8.1}"), Style::new().fg(DIM));
    }
    buf.set_string(inner.x, y_of(ltp), format!("{ltp:>8.1}"), Style::new().fg(Color::Black).bg(GOLD).bold());
}

fn fut_volume(f: &mut Frame, area: Rect, app: &App) {
    let lot = app.fut.as_ref().map(|c| c.lot).unwrap_or(65).max(1) as u64;
    let inner_w = area.width.saturating_sub(2);
    let bars = visible_candles(app, inner_w.saturating_sub(AXIS_W));
    let last = bars.last().copied().unwrap_or_default();
    let title = Line::from(vec![
        Span::raw(" VOLUME (lots) "),
        Span::styled("█ bought at ask ", Style::new().fg(GREEN)),
        Span::styled("█ sold at bid ", Style::new().fg(RED)),
        Span::styled("█ history ", Style::new().fg(DIM)),
        Span::styled(format!("· last candle: B {} / S {} ", last.buy / lot, last.sell / lot), Style::new().bold()),
    ]);
    let block = Block::bordered().title(title);
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.width <= AXIS_W || inner.height < 2 || bars.is_empty() {
        return;
    }
    let plot = Rect { x: inner.x + AXIS_W, width: inner.width - AXIS_W, ..inner };
    let max = bars.iter().map(|b| b.vol).max().unwrap_or(1).max(1) as f64;
    let rows = plot.height as f64;
    let buf = f.buffer_mut();
    for (i, b) in bars.iter().enumerate() {
        if b.vol == 0 {
            continue;
        }
        let x = plot.x + i as u16;
        let total = ((b.vol as f64 / max) * rows).ceil().max(1.0);
        let buy_h = (b.buy as f64 / b.vol as f64 * total).round();
        let sell_h = (b.sell as f64 / b.vol as f64 * total).round().min(total - buy_h);
        // stack from the bottom: bought (green), then sold (red), rest unknown (grey)
        for k in 0..total as u16 {
            let color = if (k as f64) < buy_h { GREEN } else if (k as f64) < buy_h + sell_h { RED } else { DIM };
            let y = plot.y + plot.height - 1 - k;
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.set_symbol("█").set_fg(color);
            }
        }
    }
    buf.set_string(inner.x, plot.y, format!("{:>8}", short(max / lot as f64)), Style::new().fg(DIM));
    buf.set_string(inner.x, plot.y + plot.height - 1, format!("{:>8}", 0), Style::new().fg(DIM));
}

/// Volume at price: at which prices did the most buying and selling happen today?
fn fut_profile(f: &mut Frame, area: Rect, app: &App) {
    let lot = app.fut.as_ref().map(|c| c.lot).unwrap_or(65).max(1) as u64;
    let ltp = app.fut.as_ref().and_then(|c| app.ticks.get(&c.token)).map(|t| t.ltp).filter(|p| *p > 0.0)
        .or(app.fut_bars.last().map(|b| b.c)).unwrap_or(0.0);
    let total = |v: &(u64, u64, u64)| v.0 + v.1 + v.2;
    let poc = app.fut_profile.iter().max_by_key(|(_, v)| total(v)).map(|(k, _)| *k);
    let block = Block::bordered().title(format!(
        " VOLUME AT PRICE (₹{:.0}) · POC {} ",
        crate::profile_step(),
        poc.map(|k| format!("{:.0}", k as f64 * crate::profile_step())).unwrap_or("–".into())
    ));
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.height == 0 || app.fut_profile.is_empty() {
        return;
    }
    let centre = profile_bucket(ltp);
    let n = inner.height as i64;
    let rows: Vec<i64> = (0..n).map(|i| centre + n / 2 - i).collect();
    let max = rows.iter().filter_map(|k| app.fut_profile.get(k)).map(total).max().unwrap_or(1).max(1) as f64;
    let width = inner.width.saturating_sub(8 + 8) as f64;
    let lines: Vec<Line> = rows
        .iter()
        .map(|k| {
            let v = app.fut_profile.get(k).copied().unwrap_or_default();
            let tot = total(&v);
            let len = tot as f64 / max * width;
            let part = |x: u64| if tot > 0 { "█".repeat((x as f64 / tot as f64 * len).round() as usize) } else { String::new() };
            let price_style = if *k == centre { Style::new().fg(Color::Black).bg(GOLD).bold() } else { Style::new().fg(DIM) };
            let mut spans = vec![
                Span::styled(format!("{:>7.0} ", *k as f64 * crate::profile_step()), price_style),
                Span::styled(part(v.0), Style::new().fg(GREEN)),
                Span::styled(part(v.1), Style::new().fg(RED)),
                Span::styled(part(v.2), Style::new().fg(DIM)),
            ];
            if tot > 0 {
                spans.push(Span::raw(format!(" {}", short((tot / lot) as f64))));
            }
            if Some(*k) == poc {
                spans.push(Span::styled(" ◀POC", Style::new().fg(GOLD).bold()));
            }
            Line::from(spans)
        })
        .collect();
    f.render_widget(Paragraph::new(lines), inner);
}

/// Where the big resting orders sit around the price (remembered from the top-5 book).
fn fut_walls(f: &mut Frame, area: Rect, app: &App) {
    let block = Block::bordered().title(format!(" RESTING SIZE (₹{:.0}, lots) · bids ◀ ▶ asks ", crate::wall_step()));
    let inner = block.inner(area);
    f.render_widget(block, area);
    let Some(fut) = &app.fut else { return };
    let Some(mem) = app.ladder.get(&fut.token) else { return };
    let ltp = app.ticks.get(&fut.token).map(|t| t.ltp).unwrap_or(0.0);
    let now = crate::now().timestamp();
    let bucket = |paise: i64| (paise as f64 / 100.0 / crate::wall_step()).floor() as i64;
    let mut sums: std::collections::HashMap<i64, (u32, u32, i64)> = std::collections::HashMap::new();
    for (paise, c) in mem {
        let e = sums.entry(bucket(*paise)).or_default();
        if c.is_bid { e.0 += c.qty } else { e.1 += c.qty }
        e.2 = e.2.max(c.seen);
    }
    let centre = (ltp / crate::wall_step()).floor() as i64;
    let n = inner.height as i64;
    let rows: Vec<i64> = (0..n).map(|i| centre + n / 2 - i).collect();
    let shown: Vec<(u32, u32)> = rows.iter().map(|k| sums.get(k).map(|v| (v.0, v.1)).unwrap_or_default()).collect();
    let max = shown.iter().map(|v| v.0.max(v.1)).max().unwrap_or(1).max(1) as f64;
    let (big_bid, big_ask) = (shown.iter().map(|v| v.0).max().unwrap_or(0), shown.iter().map(|v| v.1).max().unwrap_or(0));
    let side_w = (inner.width.saturating_sub(10) / 2) as usize;
    let bar_w = side_w.saturating_sub(6) as f64;
    let lines: Vec<Line> = rows
        .iter()
        .zip(&shown)
        .map(|(k, (bid, ask))| {
            let stale = sums.get(k).map(|v| now - v.2 > LADDER_STALE_SECS).unwrap_or(true);
            let style = |c: Color| if stale { Style::new().fg(DIM) } else { Style::new().fg(c) };
            let l = |q: u32| q / fut.lot.max(1);
            let bid_txt = if *bid > 0 { format!("{} {}", l(*bid), "█".repeat((*bid as f64 / max * bar_w).round() as usize)) } else { String::new() };
            let ask_txt = if *ask > 0 { format!("{} {}", "█".repeat((*ask as f64 / max * bar_w).round() as usize), l(*ask)) } else { String::new() };
            let price_style = if *k == centre { Style::new().fg(Color::Black).bg(GOLD).bold() } else { Style::new().fg(DIM) };
            let bid_style = if *bid > 0 && *bid == big_bid { Style::new().fg(GREEN).bold().underlined() } else { style(GREEN) };
            let ask_style = if *ask > 0 && *ask == big_ask { Style::new().fg(RED).bold().underlined() } else { style(RED) };
            Line::from(vec![
                Span::styled(format!("{bid_txt:>side_w$}"), bid_style),
                Span::styled(format!(" {:>7.0} ", *k as f64 * crate::wall_step()), price_style),
                Span::styled(ask_txt, ask_style),
            ])
        })
        .collect();
    f.render_widget(Paragraph::new(lines), inner);
}

// ───────────── price ladder ─────────────

#[derive(Default)]
struct Bucket {
    bid: u32,
    ask: u32,
    added_bid: u32,
    added_ask: u32,
    seen: i64,
    /// 10-minute average resting size (book memory)
    avg_bid: f64,
    avg_ask: f64,
    /// ✗ pulled (last 3 min) · ✓ held (traded into, still there) · ◷ wall resting 3+ min
    mark: Option<char>,
}

/// A FIXED price ladder: rows don't move with every tick. Each row remembers the size last
/// seen at that price and how much was ADDED there, so you can watch walls build or vanish.
fn ladder(f: &mut Frame, area: Rect, app: &App) {
    let Some(c) = app.selected() else { return };
    let step = LADDER_STEPS[app.ladder_step];
    let ov = crate::vwapview::opt_vwap(app, c.token);
    let up = crate::vwapview::fut_above_vwap(app);
    let ltp0 = app.ticks.get(&c.token).map(|t| t.ltp).unwrap_or(0.0);
    let mut title = vec![Span::raw(format!(" LADDER {} · ₹{step:.2}/row · z f L ", c.symbol))];
    if let Some(v) = ov.filter(|_| ltp0 > 0.0) {
        let with = up.map(|u| u == app.sel_call).unwrap_or(true);
        let (zone, col) = crate::vwapview::opt_zone(ltp0, v, with);
        title.push(Span::styled(format!("· VWAP ₹{v:.1} ({:+.0}%) {zone} ", (ltp0 / v - 1.0) * 100.0), Style::new().fg(col)));
    }
    let title = Line::from(title);
    let block = Block::bordered()
        .title(title)
        .title_bottom(Line::from(greeks_line(app, c)).style(Style::new().fg(GOLD)));
    let Some((_, centre)) = app.ladder_anchor.filter(|a| a.0 == c.token) else {
        f.render_widget(Paragraph::new(" waiting for prices…").block(block), area);
        return;
    };
    let t = app.ticks.get(&c.token).cloned().unwrap_or_default();
    let now = crate::now().timestamp();
    let idx = |price: f64| (price / step).round() as i64;

    // Fold remembered prices into rows of `step` rupees.
    let mut buckets: std::collections::HashMap<i64, Bucket> = std::collections::HashMap::new();
    let hist = app.book_hist.get(&c.token);
    // a "big" level for the ◷ / ✓ marks: 2× the average live size on its side
    let live_mean = |bid: bool| {
        let v: Vec<u32> = app
            .ladder
            .get(&c.token)
            .into_iter()
            .flatten()
            .filter(|(_, x)| x.is_bid == bid && x.qty > 0 && now - x.seen <= LADDER_STALE_SECS)
            .map(|(_, x)| x.qty)
            .collect();
        if v.is_empty() { f64::MAX } else { v.iter().sum::<u32>() as f64 / v.len() as f64 }
    };
    let (mean_bid, mean_ask) = (live_mean(true), live_mean(false));
    for (paise, cell) in app.ladder.get(&c.token).into_iter().flatten() {
        let b = buckets.entry(idx(*paise as f64 / 100.0)).or_default();
        let h = hist.and_then(|h| h.get(paise));
        let avg = h.map(|h| h.avg(now)).unwrap_or(0.0);
        if cell.is_bid {
            b.bid += cell.qty;
            b.added_bid += cell.added;
            b.avg_bid += avg;
        } else {
            b.ask += cell.qty;
            b.added_ask += cell.added;
            b.avg_ask += avg;
        }
        b.seen = b.seen.max(cell.seen);
        if let Some(h) = h {
            let big = cell.qty as f64 >= 2.0 * if cell.is_bid { mean_bid } else { mean_ask };
            let mark = if h.pulled_recently(now).is_some() {
                Some('✗')
            } else if big && h.held(now, cell.qty).is_some() {
                Some('✓')
            } else if big && h.since > 0 && now - h.since >= crate::book::OLD_WALL {
                Some('◷')
            } else {
                None
            };
            let rank = |m: Option<char>| match m {
                Some('✗') => 3,
                Some('✓') => 2,
                Some(_) => 1,
                None => 0,
            };
            if rank(mark) > rank(b.mark) {
                b.mark = mark;
            }
        }
    }

    let n_rows = area.height.saturating_sub(4) as i64; // borders + header row + walls line
    let top_idx = idx(centre) + n_rows / 2;
    let shown: Vec<i64> = (0..n_rows).map(|i| top_idx - i).collect();
    let max_qty = shown
        .iter()
        .filter_map(|i| buckets.get(i))
        .map(|b| b.bid.max(b.ask).max(b.avg_bid.max(b.avg_ask) as u32))
        .max()
        .unwrap_or(0) as f64;
    // current size █, plus ░ out to the 10-minute average when more used to sit there
    let heat = |now_q: u32, avg: f64, right: bool| {
        let full = bar(now_q as f64, max_qty, 8).chars().count();
        let ghost = ((avg / max_qty.max(1.0)) * 8.0).round() as usize;
        let s = "█".repeat(full) + &"░".repeat(ghost.saturating_sub(full));
        if right { s } else { s.chars().rev().collect() }
    };
    let lot = c.lot.max(1);
    let (ltp_i, bid_i, ask_i) = (idx(t.ltp), idx(t.bids[0].price), idx(t.asks[0].price));
    let vwap_i = ov.map(idx);
    let mine: Vec<_> = app.orders.iter().filter(|o| o.symbol == c.symbol).collect();

    let rows: Vec<Row> = shown
        .iter()
        .map(|&i| {
            let price = i as f64 * step;
            let b = buckets.get(&i);
            let stale = b.map(|b| now - b.seen > LADDER_STALE_SECS).unwrap_or(true);
            let fade = |color: Color| if stale { Style::new().fg(DIM) } else { Style::new().fg(color) };
            let lots = |q: u32| if q > 0 { format!("{}", q / lot) } else { String::new() };
            let added = |q: u32| if q > 0 { format!("+{}", q / lot) } else { String::new() };
            let you = mine
                .iter()
                .filter(|o| idx(o.price) == i)
                .map(|o| format!("{}{}", if o.is_buy { "B" } else { "S" }, o.pending / lot))
                .collect::<Vec<_>>()
                .join(",");
            let (bid, ask) = b.map(|b| (b.bid, b.ask)).unwrap_or((0, 0));
            let mut price_style = Style::new().fg(DIM);
            if i == bid_i {
                price_style = Style::new().fg(GREEN).bold();
            }
            if i == ask_i {
                price_style = Style::new().fg(RED).bold();
            }
            if i == ltp_i {
                price_style = Style::new().fg(Color::Black).bg(GOLD).bold();
            }
            Row::new(vec![
                Cell::from(you).style(Style::new().fg(Color::Cyan).bold()),
                Cell::from(Line::from(added(b.map(|b| b.added_bid).unwrap_or(0))).right_aligned()).style(fade(GOLD)),
                Cell::from(Line::from(lots(bid)).right_aligned()).style(fade(GREEN)),
                Cell::from(Line::from(heat(bid, b.map(|b| b.avg_bid).unwrap_or(0.0), false)).right_aligned()).style(fade(GREEN)),
                Cell::from(Line::from(vec![
                    Span::styled(format!("{price:.2}"), price_style),
                    Span::styled(
                        b.and_then(|b| b.mark).map(String::from).unwrap_or_default(),
                        Style::new().fg(match b.and_then(|b| b.mark) {
                            Some('✗') => GOLD,
                            Some('✓') => Color::Cyan,
                            _ => DIM,
                        }).bold(),
                    ),
                ])
                .centered()),
                Cell::from(heat(ask, b.map(|b| b.avg_ask).unwrap_or(0.0), true)).style(fade(RED)),
                Cell::from(lots(ask)).style(fade(RED)),
                Cell::from(added(b.map(|b| b.added_ask).unwrap_or(0))).style(fade(GOLD)),
                Cell::from(match vwap_i {
                    Some(v) if v == i => "◀ VWAP".to_string(),
                    // off the screen: point to it from the top / bottom row
                    Some(v) if v > i && i == shown[0] => format!("▲{:.0}", v as f64 * step),
                    Some(v) if v < i && Some(&i) == shown.last() => format!("▼{:.0}", v as f64 * step),
                    _ => String::new(),
                })
                .style(Style::new().fg(BLUE).bold()),
            ])
        })
        .collect();
    let widths = [
        Constraint::Length(4),
        Constraint::Length(5),
        Constraint::Length(4),
        Constraint::Length(8),
        Constraint::Length(8),
        Constraint::Length(8),
        Constraint::Length(4),
        Constraint::Length(5),
        Constraint::Length(6),
    ];
    let head = Row::new(["you", "+add", "bids", "", "price", "", "asks", "+add", ""]).style(Style::new().fg(DIM));
    let inner = block.inner(area);
    f.render_widget(block, area);
    let [table_area, walls_area] = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(inner);
    // the ladder needs ≈ 60 columns; spare width on the right shows every option against its VWAP
    const LADDER_W: u16 = 61;
    let (table_area, vwap_area) = if table_area.width >= LADDER_W + 21 {
        let [a, b] = Layout::horizontal([Constraint::Length(LADDER_W), Constraint::Min(21)]).areas(table_area);
        (a, Some(b))
    } else {
        (table_area, None)
    };
    f.render_widget(Table::new(rows, widths).header(head).column_spacing(1), table_area);
    if let Some(a) = vwap_area {
        ladder_vwaps(f, a, app, up);
    }
    f.render_widget(Paragraph::new(walls_line(app, c, &t, now)), walls_area);
}

/// Beside the ladder: each strike's CE and PE premium against its own VWAP (today, from Kite's
/// average price or kept from ticks), around the selected strike. Colours = the W screen's zones.
fn ladder_vwaps(f: &mut Frame, area: Rect, app: &App, up: Option<bool>) {
    if app.rows.is_empty() || area.height < 3 {
        return;
    }
    // 3 widths: prices + VWAP + gap · VWAP + gap · VWAP only (coloured by zone)
    let (wide, gaps) = (area.width >= 54, area.width >= 36);
    let n = area.height.saturating_sub(3) as usize; // separator line + header + note
    let lo = app.sel.saturating_sub(n / 2).min(app.rows.len().saturating_sub(n));
    let atm = app.atm_index();
    let mut rows = Vec::new();
    for i in lo..(lo + n).min(app.rows.len()) {
        let r = &app.rows[i];
        let cells = |con: &Option<Contract>, call: bool| -> Vec<Cell<'static>> {
            let Some(con) = con else { return vec![Cell::from("–"), Cell::from(""), Cell::from("")] };
            let ltp = app.ticks.get(&con.token).map(|t| t.ltp).unwrap_or(0.0);
            let ov = crate::vwapview::opt_vwap(app, con.token).filter(|v| *v > 0.0);
            let with = up.map(|u| u == call).unwrap_or(true);
            let (_, col) = ov.map(|v| crate::vwapview::opt_zone(ltp, v, with)).unwrap_or(("–", DIM));
            let me = i == app.sel && app.sel_call == call;
            let hi = |st: Style| if me { st.bold().reversed() } else { st };
            let mut v = vec![
                Cell::from(Line::from(format!("{ltp:.1}")).right_aligned()).style(hi(Style::new())),
                Cell::from(Line::from(ov.map(|v| format!("{v:.1}")).unwrap_or("–".into())).right_aligned()).style(hi(Style::new().fg(BLUE))),
                Cell::from(Line::from(ov.filter(|_| ltp > 0.0).map(|v| format!("{:+.0}%", (ltp / v - 1.0) * 100.0)).unwrap_or_default()).right_aligned())
                    .style(hi(Style::new().fg(col))),
            ];
            if !gaps {
                v.pop();
                // narrow: colour only the trend side; the other side is grey
                v[1] = v[1].clone().style(hi(Style::new().fg(if with { col } else { DIM })));
            }
            if !wide {
                v.remove(0);
            }
            v
        };
        let strike = Cell::from(Line::from(format!("{:.0}", r.strike)).centered())
            .style(if i == atm { Style::new().fg(GOLD).bold() } else { Style::new().fg(DIM) });
        let mut row = cells(&r.ce, true);
        row.push(strike);
        let mut pe = cells(&r.pe, false);
        pe.reverse();
        row.extend(pe);
        rows.push(Row::new(row));
    }
    let (head, widths): (Vec<&str>, Vec<Constraint>) = if wide {
        (
            vec!["CE ₹", "VWAP", "gap", "STRIKE", "gap", "VWAP", "PE ₹"],
            vec![Constraint::Length(7), Constraint::Length(7), Constraint::Length(5), Constraint::Length(7), Constraint::Length(5), Constraint::Length(7), Constraint::Length(7)],
        )
    } else if gaps {
        (
            vec!["CE VWAP", "gap", "STRIKE", "gap", "PE VWAP"],
            vec![Constraint::Length(7), Constraint::Length(5), Constraint::Length(7), Constraint::Length(5), Constraint::Length(7)],
        )
    } else {
        (vec!["CE V", "STRIKE", "PE V"], vec![Constraint::Length(6), Constraint::Length(6), Constraint::Length(6)])
    };
    let [t_a, note_a] = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(area);
    let src = if app.ticks.values().any(|t| t.avg > 0.0) { "Kite avg" } else { "from ticks" };
    let t = if gaps { format!(" VWAP · each option ({src}) ") } else { " VWAP each option ".to_string() };
    let block = Block::new().borders(Borders::LEFT).border_style(Style::new().fg(DIM)).title(Span::styled(t, Style::new().fg(BLUE)));
    f.render_widget(Table::new(rows, widths).header(Row::new(head).style(Style::new().fg(DIM))).column_spacing(1).block(block), t_a);
    let side = match up {
        Some(true) => "future above VWAP → CE is the trend side",
        Some(false) => "future below VWAP → PE is the trend side",
        None => "trend side: no futures candles yet",
    };
    if !gaps {
        f.render_widget(Paragraph::new(Line::from(vec![Span::styled(" ", Style::new()), Span::styled("buy ", Style::new().fg(GREEN)), Span::styled("chase ", Style::new().fg(GOLD)), Span::styled("rich", Style::new().fg(RED)), Span::styled(match up { Some(true) => " CE", Some(false) => " PE", None => "" }, Style::new().fg(DIM))])), note_a);
        return;
    }
    f.render_widget(Paragraph::new(Line::from(vec![
        Span::styled(" gap: ", Style::new().fg(DIM)),
        Span::styled("buy zone ", Style::new().fg(GREEN)),
        Span::styled("chasing ", Style::new().fg(GOLD)),
        Span::styled("too rich", Style::new().fg(RED)),
        Span::styled(format!(" · {side}"), Style::new().fg(DIM)),
    ])), note_a);
}

/// One line under the ladder: the biggest live bid / ask wall with how long it has rested and
/// whether volume traded into it, plus the latest pulled wall.
pub(crate) fn walls_line(app: &App, c: &crate::Contract, t: &crate::Tick, now: i64) -> Line<'static> {
    let lot = c.lot.max(1);
    let (Some(book), hist) = (app.ladder.get(&c.token), app.book_hist.get(&c.token)) else { return Line::raw("") };
    let mut spans = vec![Span::styled(" walls ", Style::new().fg(DIM))];
    for bid in [true, false] {
        let top = book
            .iter()
            .filter(|(_, x)| x.is_bid == bid && x.qty > 0 && now - x.seen <= LADDER_STALE_SECS)
            .filter(|(k, _)| if bid { **k as f64 / 100.0 <= t.ltp + 0.001 } else { **k as f64 / 100.0 >= t.ltp - 0.001 })
            .max_by_key(|(_, x)| x.qty);
        let Some((k, x)) = top else { continue };
        let h = hist.and_then(|h| h.get(k));
        let age = h.filter(|h| h.since > 0).map(|h| now - h.since).unwrap_or(0);
        let age = if age >= 60 { format!("{}m", age / 60) } else { format!("{age}s") };
        spans.push(Span::styled(
            format!("{} {:.2} {} lots {age}", if bid { "bid" } else { "ask" }, *k as f64 / 100.0, x.qty / lot),
            Style::new().fg(if bid { GREEN } else { RED }),
        ));
        if let Some(tr) = h.and_then(|h| h.held(now, x.qty)) {
            spans.push(Span::styled(format!(" ✓held {}", tr / lot), Style::new().fg(Color::Cyan)));
        }
        spans.push(Span::raw("  "));
    }
    let pulled = hist
        .into_iter()
        .flatten()
        .filter_map(|(k, h)| h.pulled_recently(now).map(|p| (*k, p)))
        .max_by_key(|(_, p)| p.0);
    if let Some((k, (when, q))) = pulled {
        spans.push(Span::styled(
            format!("✗ {} lots pulled at {:.2} {}s ago", q / lot, k as f64 / 100.0, now - when),
            Style::new().fg(GOLD),
        ));
    }
    Line::from(spans)
}

// ───────────── positions & trading popups ─────────────

fn positions(f: &mut Frame, area: Rect, app: &App) {
    let pnl = app.day_pnl();
    let (net_delta, net_theta) = app.net_greeks();
    let sel = app.selected().map(|c| c.symbol.clone()).unwrap_or_default();
    let rows: Vec<Row> = app
        .trade
        .positions
        .iter()
        .map(|p| {
            let ltp = app.position_ltp(p);
            let pl = p.pnl(ltp);
            let lots = p.qty / p.lot.max(1) as i64;
            let style = if p.symbol == sel { Style::new().fg(Color::Cyan) } else { Style::new() };
            // who holds it: 🤖 the bot's lots, the rest are yours
            let bot = app.bot.qty_of(&p.symbol).min(p.qty.max(0)) / p.lot.max(1) as i64;
            let who = match (bot, lots - bot) {
                // flat: say who traded it today
                (0, 0) if app.bot.trades.iter().any(|t| t.symbol == p.symbol) => "🤖 done".to_string(),
                (0, 0) => "closed".to_string(),
                (0, _) => "you".to_string(),
                (b, 0) => format!("🤖{b}"),
                (b, y) => format!("🤖{b} you{y:+}"),
            };
            Row::new(vec![
                Cell::from(p.symbol.clone()).style(style),
                Cell::from(Line::from(format!("{lots:+}")).right_aligned())
                    .style(Style::new().fg(if p.qty > 0 { GREEN } else if p.qty < 0 { RED } else { DIM })),
                Cell::from(who).style(Style::new().fg(if bot > 0 { Color::Magenta } else { DIM })),
                Cell::from(Line::from(format!("{:.2}", p.avg())).right_aligned()),
                Cell::from(Line::from(format!("{ltp:.2}")).right_aligned()),
                Cell::from(Line::from(inr(pl)).right_aligned()).style(Style::new().fg(up_down(pl)).bold()),
            ])
        })
        .collect();
    let mut title = vec![
        Span::raw(format!(" POSITIONS ({}) · ", app.trade.mode_label())),
        Span::styled(format!("P&L {} ", inr(pnl)), Style::new().fg(up_down(pnl)).bold()),
        Span::styled(
            format!("· funds {} ", app.available_funds().map(inr).unwrap_or("…".into())),
            Style::new().fg(Color::Cyan),
        ),
        Span::styled(format!("· Δ {net_delta:+.0} · Θ {}/day · o orders ", inr(net_theta)), Style::new().fg(DIM)),
    ];
    if app.loss_limit_hit() {
        title.insert(0, Span::styled(" 🔒 LOSS LIMIT — exits only ", Style::new().fg(Color::Black).bg(RED).bold()));
    }
    let block = Block::bordered()
        .title(Line::from(title))
        .title_bottom(bot_line(app))
        .title_bottom(Line::from(Span::styled(" B buy · S sell · X exit · Z all · C cancel ", Style::new().fg(DIM))).right_aligned());
    if rows.is_empty() {
        f.render_widget(
            Paragraph::new(" No positions. Select an option in the chain, then B to buy or S to sell.").style(Style::new().fg(DIM)).block(block),
            area,
        );
        return;
    }
    let widths = [Constraint::Length(18), Constraint::Length(5), Constraint::Length(11), Constraint::Length(8), Constraint::Length(8), Constraint::Min(10)];
    let head = Row::new(["symbol", "lots", "who", "avg", "ltp", "P&L"]).style(Style::new().fg(DIM));
    f.render_widget(Table::new(rows, widths).header(head).block(block), area);
}

/// Bottom-left of the positions panel: what Optimus is doing.
fn bot_line(app: &App) -> Line<'static> {
    let b = &app.bot;
    let badge = if b.on {
        Span::styled(" 🤖 OPTIMUS ON ", Style::new().fg(Color::Black).bg(Color::Magenta).bold())
    } else {
        Span::styled(" 🤖 Optimus off (O) ", Style::new().fg(DIM))
    };
    let mut v = vec![badge];
    if b.on || !b.trades.is_empty() {
        let pnl = app.bot_pnl();
        v.push(Span::styled(format!(" {} trades · ", b.trades.iter().filter(|t| t.entry_px > 0.0).count()), Style::new().fg(DIM)));
        v.push(Span::styled(inr(pnl), Style::new().fg(up_down(pnl)).bold()));
        if let Some(t) = b.open() {
            v.push(Span::styled(
                format!(" · {} stop {:.0} tgt {:.0}", t.symbol, t.stop_spot, t.target_spot),
                Style::new().fg(Color::Magenta),
            ));
        }
        v.push(Span::styled(" · T trades ", Style::new().fg(DIM)));
    }
    Line::from(v)
}

// ───────────── signals ─────────────

fn signal_lines(s: &crate::signals::Signal, now_ms: i64, wide: bool) -> Vec<Line<'static>> {
    let color = if s.buy_call { GREEN } else { RED };
    let age = (now_ms - s.at) / 1000;
    let strike = match &s.contract {
        Some(c) => format!("{} @ {:.2}  Δ {:+.2}", c.symbol, s.premium, s.delta),
        None => "no strike within reach".into(),
    };
    let mut lines = vec![
        Line::from(vec![
            Span::styled(format!(" ⚡ {} ", s.side()), Style::new().fg(Color::Black).bg(color).bold()),
            Span::styled(format!(" {} ", s.names()), Style::new().fg(color).bold()),
            if s.also.is_empty() {
                Span::raw("")
            } else {
                Span::styled(format!(" ×{} CONFLUENCE ", s.also.len() + 1), Style::new().fg(Color::Black).bg(GOLD).bold())
            },
            Span::styled(format!(" score {} ", s.score), Style::new().fg(if s.score >= 65 { GREEN } else if s.score < 45 { RED } else { GOLD }).bold()),
            Span::styled(format!(" · {} {:.0} · {age}s ago", crate::idx().name, s.spot), Style::new().fg(DIM)),
        ]),
        Line::from(Span::styled(format!(" {strike}"), Style::new().bold())),
        Line::from(vec![
            Span::styled(format!(" exit if {} {} {:.0}", crate::idx().name, if s.buy_call { "<" } else { ">" }, s.invalid), Style::new().fg(RED)),
            Span::styled(format!(" (prem ≈ {:.1})", s.premium_stop()), Style::new().fg(DIM)),
            Span::styled(format!("  target {:.0}", s.target), Style::new().fg(GREEN)),
            Span::styled(format!(" (prem ≈ {:.1})", s.premium_target()), Style::new().fg(DIM)),
        ]),
    ];
    let why = s.reasons.join(" · ");
    if wide {
        lines.push(Line::from(Span::styled(format!(" why: {why}"), Style::new().fg(DIM))));
    } else {
        lines.push(Line::from(Span::styled(format!(" {why}"), Style::new().fg(DIM))));
    }
    lines
}

/// Bottom-right flash for 90 s after a signal. Suggestion only.
fn signal_banner(f: &mut Frame, s: &crate::signals::Signal, now_ms: i64) {
    let area = f.area();
    let (w, h) = (area.width.min(96), 7);
    let rect = Rect::new(area.width.saturating_sub(w + 1), area.height.saturating_sub(h + 1), w, h);
    let color = if s.buy_call { GREEN } else { RED };
    // blink the border for the first 10 s
    let border = if (now_ms - s.at) < 10_000 && (now_ms / 500) % 2 == 0 { GOLD } else { color };
    let block = Block::bordered()
        .border_type(BorderType::Thick)
        .border_style(Style::new().fg(border))
        .title(" SIGNAL · suggestion only, your call ")
        .title_bottom(Line::from(" e order ticket · u dismiss · i signals ").right_aligned());
    f.render_widget(Clear, rect);
    f.render_widget(Paragraph::new(signal_lines(s, now_ms, true)).wrap(Wrap { trim: false }).block(block), rect);
}

/// `i`: choose strategies and settings, see the recent signals.
fn signals_popup(f: &mut Frame, app: &App, now_ms: i64) {
    use crate::signals::STRATEGIES;
    let rect = centered(f, 104, 30);
    let mut lines: Vec<Line> = vec![Line::from(Span::styled(
        " Suggestions to BUY CE / PE on sudden moves. Each needs a trigger AND a confirmation hold.",
        Style::new().fg(DIM),
    ))];
    lines.push(Line::raw(""));
    for (i, st) in STRATEGIES.iter().enumerate() {
        let on = app.sig.enabled[i];
        lines.push(Line::from(vec![
            Span::styled(format!(" {} [{}] ", i + 1, if on { "x" } else { " " }), Style::new().fg(if on { GREEN } else { DIM }).bold()),
            Span::styled(format!("{:<14}", st.name()), Style::new().bold()),
            Span::styled(st.about(), Style::new().fg(DIM)),
        ]));
    }
    lines.push(Line::raw(""));
    let sigma = app.one_min_sigma().map(|s| format!("{s:.1} pts")).unwrap_or("collecting…".into());
    lines.push(Line::from(vec![
        Span::raw(" h hold "),
        Span::styled(format!("{} s", app.sig.hold_secs), Style::new().fg(GOLD).bold()),
        Span::raw("   d strikes within "),
        Span::styled(format!("±{:.0}", app.sig.reach), Style::new().fg(GOLD).bold()),
        Span::raw("   k sudden move ≥ "),
        Span::styled(format!("{:.0} pts / 60 s", app.sig.spike_pts), Style::new().fg(GOLD).bold()),
        Span::styled(format!("   1-min σ {sigma}"), Style::new().fg(DIM)),
    ]));
    let cap = if app.sig.daily_cap == 0 { "off".to_string() } else { app.sig.daily_cap.to_string() };
    lines.push(Line::from(vec![
        Span::raw(" n min score "),
        Span::styled(if app.sig.min_score == 0 { "off".to_string() } else { app.sig.min_score.to_string() }, Style::new().fg(GOLD).bold()),
        Span::raw("   c max per day "),
        Span::styled(cap, Style::new().fg(GOLD).bold()),
        Span::raw("   3 min gap after each signal"),
        Span::styled(
            format!("   today: {} shown · {} filtered out", app.sig.today.1, app.sig.filtered_today),
            Style::new().fg(DIM),
        ),
    ]));
    lines.push(Line::raw(""));
    if app.sig.log.is_empty() {
        lines.push(Line::from(Span::styled(" No signals yet. They flash bottom-right when one confirms.", Style::new().fg(DIM))));
    }
    for (n, s) in app.sig.log.iter().take(4).enumerate() {
        if n == 0 {
            lines.push(Line::from(Span::styled(" LATEST", Style::new().fg(GOLD).bold())));
            lines.extend(signal_lines(s, now_ms, true));
            lines.push(Line::raw(""));
            if app.sig.log.len() > 1 {
                lines.push(Line::from(Span::styled(" EARLIER", Style::new().fg(DIM).bold())));
            }
        } else {
            let t = chrono::DateTime::from_timestamp_millis(s.at).map(|d| d.with_timezone(&crate::home::Ist).format("%H:%M:%S").to_string()).unwrap_or_default();
            lines.push(Line::from(vec![
                Span::styled(format!(" {t} "), Style::new().fg(DIM)),
                Span::styled(format!("{} ", s.side()), Style::new().fg(if s.buy_call { GREEN } else { RED }).bold()),
                Span::raw(format!("{} · score {} · {} {:.0} · {}", s.names(), s.score, crate::idx().name, s.spot, s.contract.as_ref().map(|c| c.symbol.as_str()).unwrap_or("–"))),
            ]));
        }
    }
    lines.push(Line::raw(""));
    lines.push(Line::from(Span::styled(
        " Keep it a scalp: decide your stop before you enter, and don't add to a loser.",
        Style::new().fg(GOLD),
    )));
    let block = Block::bordered()
        .border_type(BorderType::Thick)
        .border_style(Style::new().fg(Color::Cyan))
        .title(" ⚡ SIGNALS ")
        .title_bottom(Line::from(" 1-9 0 strategies · h hold · d reach · k spike · e ticket for latest · Esc close ").right_aligned());
    f.render_widget(Clear, rect);
    f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }).block(block), rect);
}

/// `w`: possible paths at the nearest support and resistance.
fn paths_popup(f: &mut Frame, app: &App) {
    let rect = centered(f, 120, 24);
    let mut lines: Vec<Line> = vec![Line::from(Span::styled(
        format!(
            " {} {:.0} · playbook: {} learned day(s) · counts from past days, not a forecast",
            crate::idx().name,
            app.spot,
            app.playbook.days.len()
        ),
        Style::new().fg(DIM),
    ))];
    let paths = app.paths();
    if paths.is_empty() {
        lines.push(Line::raw(" No support / resistance yet: walls appear once OI loads; add your own with s / r."));
    }
    // resistance first (it's above), then support
    for (support, block) in paths.iter().rev() {
        lines.push(Line::raw(""));
        let color = if *support { GREEN } else { RED };
        for (i, l) in block.iter().enumerate() {
            let style = match i {
                0 => Style::new().fg(color).bold(),
                2 => Style::new().fg(GOLD).bold(),
                _ => Style::new(),
            };
            lines.push(Line::from(Span::styled(format!(" {l}"), style)));
        }
    }
    lines.push(Line::raw(""));
    lines.push(Line::from(Span::styled(
        " Update after each session:  nifty-terminal learn   (add `kite 30` for 30 days of Kite candles, `sensex` for SENSEX)",
        Style::new().fg(DIM),
    )));
    let block = Block::bordered()
        .border_type(BorderType::Thick)
        .border_style(Style::new().fg(Color::Cyan))
        .title(" w · POSSIBLE PATHS ")
        .title_bottom(Line::from(" w or Esc close ").right_aligned());
    f.render_widget(Clear, rect);
    f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }).block(block), rect);
}

fn advice_popup(f: &mut Frame, advice: &[(String, Vec<String>)]) {
    let rect = centered(f, 124, 34);
    // The same window shows A (advice), T (Optimus) and F (is this level real?): name the right one.
    let first = advice.first().map(|a| a.0.as_str()).unwrap_or("");
    let (head, intro) = if first.starts_with("🤖") {
        (" T · AUTOBOT OPTIMUS · BOT TRADES ".to_string(), " What the bot bought, why, and how each trade ended. Your own trades are never touched.".to_string())
    } else if first.starts_with("SUPPORT") || first.starts_with("RESISTANCE") {
        (" F · IS THIS LEVEL REAL? ".to_string(), " Futures volume, order book, retests, long-term levels and OI writers at the nearest levels.".to_string())
    } else {
        (
            format!(" A · {} · ADVICE FOR TODAY ", crate::review::PERSONA.to_uppercase()),
            format!(" {} — calm, honest, on your side. Built from your last sessions + the live market.", crate::review::PERSONA),
        )
    };
    let mut lines: Vec<Line> = vec![Line::from(Span::styled(intro, Style::new().fg(DIM).italic()))];
    for (title, body) in advice {
        lines.push(Line::raw(""));
        lines.push(Line::from(Span::styled(format!(" {title}"), Style::new().fg(GOLD).bold())));
        for l in body.iter().filter(|l| !l.is_empty()) {
            lines.push(Line::raw(format!("   {l}")));
        }
    }
    lines.push(Line::raw(""));
    lines.push(Line::from(Span::styled(
        " After the session: nifty-terminal review (then learn). Educational only, not investment advice.",
        Style::new().fg(DIM),
    )));
    let block = Block::bordered()
        .border_type(BorderType::Thick)
        .border_style(Style::new().fg(GOLD))
        .title(head)
        .title_bottom(Line::from(" Esc close ").right_aligned());
    f.render_widget(Clear, rect);
    f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }).block(block), rect);
}

fn centered(f: &Frame, w: u16, h: u16) -> Rect {
    let a = f.area();
    let (w, h) = (w.min(a.width), h.min(a.height));
    Rect::new((a.width - w) / 2, (a.height - h) / 2, w, h)
}

fn ticket_popup(f: &mut Frame, app: &App, t: &Ticket) {
    let req = App::ticket_req(t);
    let tick = app.ticks.get(&t.contract.token).cloned().unwrap_or_default();
    let (side, color) = match (t.exit, t.is_buy) {
        (true, true) => ("EXIT · BUY BACK", GREEN),
        (true, false) => ("EXIT · SELL", RED),
        (false, true) => ("BUY", GREEN),
        (false, false) => ("SELL", RED),
    };
    let book = if t.is_buy { &tick.asks } else { &tick.bids };
    let (avg, got, lvls) = sweep(book, req.qty);
    let px = if t.market { avg } else { req.price };
    let on = |yes: bool| if yes { Style::new().fg(Color::Black).bg(color).bold() } else { Style::new().fg(DIM) };

    let mut lines = vec![
        Line::from(vec![
            Span::styled(format!(" {side} "), Style::new().fg(Color::Black).bg(color).bold()),
            Span::styled(format!("  {}", t.contract.symbol), Style::new().bold()),
            Span::styled(
                if t.exit {
                    "     closes your position · LIMIT rests until filled (C cancels) · Tab = MARKET"
                } else if t.is_buy {
                    "     B / S switch side · h hedge on/off"
                } else {
                    "     B / S switch side · sells are always hedged"
                },
                Style::new().fg(DIM),
            ),
        ]),
        Line::from(""),
        Line::from(vec![
            Span::raw(" Lots   "),
            Span::styled(format!("{}", t.lots), Style::new().bold()),
            Span::raw(format!("  ({} qty)", req.qty)),
            Span::styled("   + − 1 · ] [ 10 · } { 100 lots", Style::new().fg(DIM)),
        ]),
        Line::from(vec![
            Span::raw(" Type   "),
            Span::styled(" LIMIT ", on(!t.market)),
            Span::raw(" "),
            Span::styled(" MARKET ", on(t.market)),
            Span::styled("      Tab switches", Style::new().fg(DIM)),
        ]),
        if t.market {
            Line::from(vec![Span::raw(" Price  "), Span::styled("market (Kite auto-protection)", Style::new().fg(DIM))])
        } else {
            Line::from(vec![
                Span::raw(" Price  "),
                Span::styled(format!("{}█", t.price), Style::new().bold()),
                Span::styled("      ↑ ↓ ±0.05 · type a new price", Style::new().fg(DIM)),
            ])
        },
        Line::from(Span::styled(
            format!(" Book   bid {:.2} / ask {:.2} · LTP {:.2}", tick.bids[0].price, tick.asks[0].price, tick.ltp),
            Style::new().fg(DIM),
        )),
        Line::from(Span::styled(
            format!(
                " Value  ≈ {}   · at market: avg {avg:.2} over {lvls} level(s){}",
                inr(px * req.qty as f64),
                if got < req.qty { " ⚠ top-5 can't fill it all" } else { "" }
            ),
            Style::new().fg(DIM),
        )),
    ];
    // Hedge leg + the spread's numbers.
    if t.hedged {
        match app.hedge_plan(t) {
            Some(h) => {
                let (hside, hcol) = if t.is_buy { ("SELL", RED) } else { ("BUY", GREEN) };
                lines.push(Line::from(""));
                lines.push(Line::from(vec![
                    Span::styled(format!(" HEDGE {hside} "), Style::new().fg(Color::Black).bg(hcol).bold()),
                    Span::styled(format!("  {} ≈ {:.2}", h.contract.symbol, h.hedge_prem), Style::new().bold()),
                    Span::styled(format!("   same lots · at market · {}", if t.is_buy { "sent after your buy fills" } else { "bought FIRST" }), Style::new().fg(DIM)),
                ]));
                lines.push(Line::from(Span::styled(format!(" Why    {}", h.why), Style::new().fg(DIM))));
                let net_word = if t.is_buy { "debit" } else { "credit" };
                lines.push(Line::from(vec![
                    Span::raw(format!(" Spread {:.0} wide · {net_word} {:.2} ({:.2} − {:.2}) · breakeven {:.0}", h.width, h.net, h.main_prem, h.hedge_prem, h.breakeven)),
                ]));
                let rr = if h.max_loss > 0.0 { h.max_profit / h.max_loss } else { 0.0 };
                lines.push(Line::from(vec![
                    Span::raw(" At expiry  "),
                    Span::styled(format!("max profit {}", inr(h.max_profit)), Style::new().fg(GREEN).bold()),
                    Span::raw(" · "),
                    Span::styled(format!("max loss {}", inr(h.max_loss)), Style::new().fg(RED).bold()),
                    Span::styled(
                        format!(
                            " · reward/risk {rr:.2}{}",
                            h.pop.map(|p| format!(" · ≈ {:.0}% chance of profit (from Δ)", p * 100.0)).unwrap_or_default()
                        ),
                        Style::new().fg(DIM),
                    ),
                ]));
                if h.max_profit > 0.0 && h.max_loss / h.max_profit >= 5.0 {
                    lines.push(Line::from(Span::styled(
                        format!(" ⚠ one full loss = {:.0} full wins. Decide your exit (e.g. 2× credit) before entering.", h.max_loss / h.max_profit),
                        Style::new().fg(GOLD),
                    )));
                }
            }
            None => lines.push(Line::from(Span::styled(
                " ⚠ HEDGE: no hedge strike with a price in the chain yet — the order can't be sent",
                Style::new().fg(RED).bold(),
            ))),
        }
    } else {
        lines.push(Line::from(Span::styled(" Naked BUY (h adds a hedge: sell a further-OTM option, cheaper, capped profit)", Style::new().fg(DIM))));
    }
    // Capital: what this order ties up vs what's free.
    let (need, exact) = app.ticket_capital(t);
    let mut cap = vec![
        Span::raw(" Capital "),
        Span::styled(format!("needs {}{}", if exact { "" } else { "≈ " }, inr(need)), Style::new().bold()),
        Span::styled(if exact { " (Kite)" } else if t.is_buy { " (premium)" } else { " (rough)" }, Style::new().fg(DIM)),
    ];
    match app.available_funds() {
        Some(avail) => {
            let left = avail - need;
            cap.push(Span::raw(format!(" · available {}", inr(avail))));
            cap.push(Span::styled(
                format!(" · left {}", inr(left)),
                Style::new().fg(if left < 0.0 { RED } else { GREEN }).bold(),
            ));
            if left < 0.0 {
                cap.push(Span::styled(" ⚠ not enough", Style::new().fg(RED).bold()));
            }
        }
        None => cap.push(Span::styled(" · available: loading…", Style::new().fg(DIM))),
    }
    lines.push(Line::from(cap));
    lines.push(Line::from(""));
    let legs_ok = if t.hedged && app.ticket_reqs(t).len() < 2 {
        Err("🛑 no hedge strike with a price — can't build the spread".to_string())
    } else {
        app.ticket_reqs(t).iter().try_for_each(|r| app.check(r))
    };
    match legs_ok {
        Err(e) => lines.push(Line::from(Span::styled(format!(" {e}"), Style::new().fg(RED).bold()))),
        Ok(()) if t.confirming => {
            for (i, r) in app.ticket_reqs(t).iter().enumerate() {
                lines.push(Line::from(Span::styled(format!(" CONFIRM {}: {}", i + 1, r.describe()), Style::new().fg(GOLD).bold())));
            }
            let tag = if app.trade.paper { " PAPER — no real money " } else { " LIVE — REAL MONEY " };
            lines.push(Line::from(vec![
                Span::styled(tag, Style::new().fg(Color::Black).bg(if app.trade.paper { GOLD } else { RED }).bold()),
                Span::styled("   y = send · n = back", Style::new().bold()),
            ]));
        }
        Ok(()) => lines.push(Line::from(Span::styled(" Enter = review  ·  Esc = close", Style::new().fg(DIM)))),
    }
    let rect = centered(f, 104, lines.len() as u16 + 2);
    f.render_widget(Clear, rect);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(color))
        .title(format!(" ORDER TICKET ({}) ", app.trade.mode_label()))
        .style(Style::new().bg(Color::Rgb(20, 20, 30)));
    f.render_widget(Paragraph::new(lines).block(block), rect);
}

fn confirm_popup(f: &mut Frame, app: &App, c: &Confirm) {
    let mut lines: Vec<Line> = match c {
        Confirm::CancelAll => vec![Line::from(" Cancel ALL open orders?")],
        Confirm::CancelSymbol(sym, n) => vec![
            Line::from(format!(" Cancel the {n} open order(s) on {sym}?")),
            Line::from(Span::styled("   y = only these · a = ALL open orders", Style::new().fg(GOLD).bold())),
        ],
        Confirm::Exit(reqs) => {
            let mut v = vec![Line::from(format!(" Exit {} position(s) at MARKET:", reqs.len()))];
            v.extend(reqs.iter().map(|r| Line::from(format!("   • {}", r.describe()))));
            v
        }
        Confirm::Strategy(name, reqs, max_loss) => {
            let mut v = vec![Line::from(Span::styled(format!(" Place {name} at MARKET:"), Style::new().bold()))];
            v.extend(reqs.iter().map(|r| Line::from(format!("   {} {}", if r.is_buy { "1st · hedge" } else { "2nd · sell " }, r.describe()))));
            v.push(Line::from(format!(" Max loss at expiry: {}", max_loss.map(inr).unwrap_or_else(|| "premium paid".into()))));
            v.push(Line::from(Span::styled(" Sells are sent only after every buy has filled.", Style::new().fg(GOLD))));
            v
        }
    };
    let tag = if app.trade.paper { " PAPER " } else { " LIVE — REAL MONEY " };
    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled(tag, Style::new().fg(Color::Black).bg(if app.trade.paper { GOLD } else { RED }).bold()),
        Span::styled("   y = yes · any other key = no", Style::new().bold()),
    ]));
    let rect = centered(f, 70, lines.len() as u16 + 2);
    f.render_widget(Clear, rect);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(RED))
        .title(" CONFIRM ")
        .style(Style::new().bg(Color::Rgb(20, 20, 30)));
    f.render_widget(Paragraph::new(lines).block(block), rect);
}

// ───────────── guided tour & help ─────────────

#[derive(Clone, Copy)]
pub enum Panel {
    None,
    Header,
    Chain,
    Book,
    Liquidity,
    Orders,
    Chart,
    FutCandles,
    FutVolume,
    FutProfile,
    FutWalls,
    /// Whole-screen steps that switch to GLANCE / VOLUME.
    GlanceView,
    VolumeView,
    VwapView,
    ProfileView,
    CycleView,
    DashView,
    OrbView,
}

/// The view a tour step needs (the tour switches to it): FUTURES panels → FUTURES view,
/// other panels → FULL, general steps → leave the view alone.
pub fn tour_view(step: usize) -> Option<View> {
    match TOUR.get(step)?.0 {
        Panel::FutCandles | Panel::FutVolume | Panel::FutProfile | Panel::FutWalls => Some(View::Futures),
        Panel::GlanceView => Some(View::Glance),
        Panel::VolumeView => Some(View::Volume),
        Panel::VwapView => Some(View::Vwap),
        Panel::ProfileView => Some(View::Profile),
        Panel::CycleView => Some(View::Cycle),
        Panel::DashView => Some(View::Dash),
        Panel::OrbView => Some(View::Orb),
        Panel::None => None,
        _ => Some(View::Full),
    }
}

/// The tour script: (panel to highlight, title, text). Edit freely — it's just data.
pub const TOUR: [(Panel, &str, &str); 41] = [
    (Panel::None, " 👋 WELCOME ",
     "This is a guided tour on a FAKE market with PAPER trading, so play with anything.\n\n\
      Keys in the tour:  n / Space = next  ·  b = back  ·  Esc = end tour.\n\
      Every normal key still works while the tour is open, so try what each step says.\n\n\
      Press ? any time for the key list and colour legend."),
    (Panel::Header, " 1 · THE HEADER — the market in one glance ",
     "Line 1: NIFTY price and change from yesterday, then the OI numbers.\n\
      • PCR = put OI ÷ call OI. Above 1 = more puts written = writers expect support below.\n\
      • The chain also has a PCR column for EVERY strike: green ≥ 1.3 = puts rule there (support),\n\
        red ≤ 0.7 = calls rule there (a ceiling).\n\
      • Max pain ◆ = the expiry price where option buyers collect the least.\n\
      • Call wall = most call OI = resistance. Put wall = most put OI = support.\n\n\
      Line 2: view, trading mode, ΔOI added today (same m-range), ATM IV + IV percentile, P&L.\n\
      IVP / IVR vs the last year of India VIX: green < 30 = options cheap, red > 70 = expensive.\n\
      Bottom-left of this box: status messages (order results, errors)."),
    (Panel::Header, " 2 · STRIKE RANGE — press m ",
     "Far-OTM strikes hold OI that rarely matters for this expiry. So PCR, max pain and the\n\
      walls only count strikes AROUND ATM. Press m to cycle the range:\n\n\
      ±5  →  ±10 (default)  →  ±20  →  all\n\n\
      'strikes ±10 (m)' in line 1 shows the current range. Strikes outside it are dimmed in the\n\
      chain. Watch max pain and PCR change as you press m."),
    (Panel::Header, " 3 · YOUR SUPPORT / RESISTANCE ",
     "Line 3 is yours. Try it now:\n\n\
      press  s  → type 25900 → Enter   (adds a support)\n\
      press  r  → type 26050 → Enter   (adds a resistance)\n\n\
      Nearest support below and resistance above, with distance in points. Within 20 pts the\n\
      level lights up as NEAR; crossing one gives a 🔔 alert. d = delete nearest · x = clear all."),
    (Panel::Chain, " 4 · OPTION CHAIN — where the OI walls are ",
     "Each row is a strike: CALLS on the left, PUTS on the right.\n\
      • Gold strike = ATM. ◆ = max pain. S / R = your levels. Dim = outside the m-range.\n\
      • Bars = OI size. Faint red band = call wall, faint green band = put wall.\n\
        ▲ on ΔOI = the strike where that side's OI is being added FASTEST right now.\n\
      • ΔOI: red + on calls = call writers ADDING (resistance stronger). Green + on puts =\n\
        support stronger. A minus = writers leaving, that wall is weakening.\n\n\
      ↑ ↓ move between strikes · ← → (or c / p) pick CE or PE · a jumps back to ATM."),
    (Panel::Chain, " 5 · GREEKS VIEW — press g ",
     "Press g to flip the chain to Greeks (g again to come back).\n\n\
      • IV = how expensive options are. High IV → buying needs a bigger move.\n\
      • Δ delta = ₹ the option moves per 1 NIFTY point (0.50 ≈ ATM).\n\
      • Θ theta = ₹ it LOSES per day just from time. Grows fast near expiry.\n\n\
      The selected option's Greeks incl. Θ PER LOT sit at the bottom of the ladder.\n\
      500 lots × ₹700 = ₹3.5 L lost per day if NIFTY just sits still."),
    (Panel::Chain, " 6 · OI ZONES — the TOTAL OI column ",
     "The chain's last column = TOTAL OI at each strike: █ green = puts, █ red = calls.\n\
      • S = the biggest put wall at/below spot (support), R = biggest call wall above (resistance).\n\
      • ┃ and a tint = the zone around it: strikes with ≥ 60% of the wall's OI. Writers defend a\n\
        band, not one strike. ★ = hot spots (top OI), ◀ = spot.\n\
      • Bottom border: each zone's OI and today's change. + = writers still adding (stronger),\n\
        − = covering (weakening). Gold ★ = a weekly / monthly / swing level sits in the zone.\n\
      Signal 8 ZONE HOLD fires when price tests a zone, holds, and the OI there isn't pulled."),
    (Panel::Book, " 7 · PRICE LADDER — the order book with memory ",
     "Rows are FIXED prices: the ladder doesn't jump around with every tick.\n\
      • bids (green, left) / asks (red, right): lots last seen at that price, with a size bar.\n\
      • +add = lots ADDED at that price while you watched. Big +add = someone building a wall.\n\
      • Gold price = LTP. Bold green / red = best bid / best ask. 'you' = your orders.\n\
      • Dim rows = not in the live top 5 for 20 s (memory, may be gone).\n\
      • ◀ VWAP = the option's own VWAP today (▲/▼ when off screen); title = gap + zone. Spare width:\n\
        every strike's CE / PE VWAP and gap (green buy zone · gold chasing · red too rich).\n\
      • ░ = 10-minute memory: how much USED to sit there. ◷ = big order resting 3+ min (more real),\n\
        ✓ = volume traded into it and it still stands (held), ✗ = pulled before price got there.\n\
        Bottom line: biggest bid / ask wall, how long it has rested, the latest pulled wall.\n\n\
      z = row size ₹0.05 → 0.10 → 0.25 → 0.50 → 1.00 · f = re-centre · L = classic 5-level book."),
    (Panel::Liquidity, " 8 · LIQUIDITY — before you hit MARKET ",
     "Set your size: + / − changes 1 lot, ] / [ changes 10 lots. Try ] five times now.\n\n\
      • MKT BUY / MKT SELL = the AVERAGE price you would really get, and ₹ slippage.\n\
      • ⚠ 'only N lots in top 5' = the visible book can't fill you. A market order would\n\
        sweep deeper at worse prices. Split it or use a limit.\n\
      • Book bar = buyers vs sellers waiting in the whole book."),
    (Panel::Orders, " 9 · PLACE A PAPER ORDER — press B ",
     "Select an option in the chain, then press  B  (buy) or  S  (sell). The ORDER TICKET opens:\n\
      • + − ] [ } { lots ±1 / ±10 / ±100 · Tab LIMIT ⇄ MARKET · ↑ ↓ price ±0.05 or type a new price\n\
      • Enter = review → it shows CONFIRM → y = send · n = back · Esc = close\n\n\
      Here it fills on the fake book (PAPER). Try: B → Enter → y.\n\
      Then watch POSITIONS: lots, average, LTP and live P&L. o switches to open orders."),
    (Panel::Orders, " 10 · EXIT AT YOUR PRICE · CANCEL ",
     "• X = EXIT TICKET with ALL your lots at MARKET: X → Enter → y and you're out. Cursor on\n\
        another strike? Your only position is picked. Tab = LIMIT at the best price (type a price\n\
        or ↑ ↓; it rests until price reaches it, o shows it), − / [ / { = exit only part.\n\
      • C = cancel the selected option's open orders (y), or a = ALL open orders\n\
      • Z = exit EVERY open position at market (panic button)\n\n\
      The positions title shows day P&L, net Δ (your direction in NIFTY qty) and net Θ\n\
      (what time decay costs your whole book per day)."),
    (Panel::Orders, " 11 · SAFETY GUARDS ",
     "Built in, set in .env:\n\
      • MAX_LOTS_PER_ORDER (20 live, 1,000+ on paper) — bigger new orders are refused\n\
      • CAPITAL — a new order needing more margin than your free funds (Kite's own figures) is refused\n\
      • DAILY_LOSS_LIMIT (₹10,000 live, ₹2,00,000 paper) — after that only exits & cancels\n\
      • NO_AVERAGING_DOWN (on) — adding to a losing position is refused\n\
      Exits and cancels are NEVER blocked.\n\n\
      Live trading stays OFF until you add TRADING=on to .env."),
    (Panel::Chart, " 12 · NIFTY CHART ",
     "NIFTY over time with your supports / resistances (green / red) and max pain (gold)\n\
      as flat lines. Title: points moved, high / low.\n\n\
      t switches the window: 15m → 1h → 3h → day.\n\
      Live mode starts recording when the app opens, so open it before 9:15."),
    (Panel::None, " 13 · VIEWS — press v ",
     "v cycles the layouts (V jumps straight to GLANCE and back):\n\n\
      • FULL — everything (this one)\n\
      • MINIMAL — OI chain + range PCR / max pain + S/R + ladder + small chart. No orders.\n\
      • BOOK — big ladder + liquidity + positions + chart, for executing.\n\
      • FUTURES — NIFTY future candles, buy/sell volume, volume at price, resting size.\n\
      • VOLUME (U) — futures + call/put volume and OI every minute, VWAP, a reading per minute.\n\
      • VWAP (W) — future vs VWAP ±1σ/±2σ on 1/3/5/15/30m (t) + each option vs ITS OWN VWAP.\n\
      • GLANCE (V) — one-screen dashboard: DIRECTION, PLAN + its BACKTEST, MAP, ±5 strikes.\n\n\
      Try v now (the tour box stays)."),
    (Panel::FutCandles, " 14 · FUTURES VIEW — candles ",
     "The tour switched to the FUTURES view (v cycles to it any time).\n\n\
      Each candle = 1 minute of the near-month future (t = 3 / 5 / 15-minute candles).\n\
      Green body = closed higher than it opened, red = lower; the thin line = high / low.\n\
      Title: future price, BASIS (future − spot; normally +30…+80, it shrinks into expiry),\n\
      the day's volume in lots and the future's OI. The gold price on the left = now."),
    (Panel::FutCandles, " 15 · PRICE + OI — who is behind the move ",
     "OI = open contracts. Price alone says WHERE, OI says WHO. Bottom of this panel + header:\n\
      • price ↑ OI ↑ = LONG BUILDUP: new buyers. Strong, can continue.\n\
      • price ↓ OI ↑ = SHORT BUILDUP: new sellers. Strong down.\n\
      • price ↑ OI ↓ = SHORT COVERING: old sellers buying back. Fast, but often fades.\n\
      • price ↓ OI ↓ = LONG UNWINDING: old buyers getting out. Weak, often slows down.\n\
      Options read the same way: call price ↓ + call OI ↑ = CALL WRITING (a lid above);\n\
      put price ↓ + put OI ↑ = PUT WRITING (a floor below). Read over 15 min, not one tick.\n\
      WHERE: this panel's bottom border (5 / 15 / 30 min), header line 2, and in the FULL view\n\
      the gold PRICE + OI box under the chain (future + your selected strike's CE and PE)."),
    (Panel::FutVolume, " 16 · WHO WAS AGGRESSIVE — buy vs sell volume ",
     "Every trade has a buyer and a seller; what matters is who CROSSED the spread.\n\
      • Green = traded at the ask → buyers were in a hurry (they lifted offers).\n\
      • Red = traded at the bid → sellers were in a hurry (they hit bids).\n\
      • Grey = history from Kite (no side known).\n\
      Reading it: price up on mostly GREEN = real buying; price up on RED / thin volume = weak,\n\
      likely to fade. A spike down on huge RED that stops falling = sellers exhausted."),
    (Panel::FutProfile, " 17 · VOLUME AT PRICE — where business was done ",
     "How much traded at each price today (green bought / red sold), ₹10 buckets for NIFTY.\n\
      • POC (◀POC) = the busiest price: a magnet; price often returns to it.\n\
      • High-volume zones = acceptance: price tends to slow down and range there.\n\
      • Thin zones = price moved fast through them; it can move fast through them again.\n\
      A zone that was mostly RED and price comes back up into it = sellers may defend it\n\
      (resistance). Mostly GREEN below price = buyers' zone (support)."),
    (Panel::FutWalls, " 18 · RESTING SIZE — the big orders waiting ",
     "Orders that sit in the book (not yet traded), remembered as price moves (₹5 buckets).\n\
      Left = bids (buyers waiting below), right = asks (sellers waiting above). The biggest on\n\
      each side is underlined. Big bids below = a cushion (support); big asks above = a lid.\n\
      Careful: resting orders can be pulled in a second. Trust them more when price reaches\n\
      them AND volume prints there without price getting through (the wall really absorbed)."),
    (Panel::None, " 19 · SIGNALS — press i ",
     "Flash suggestions to BUY CE / PE on sudden moves (bottom-right box + beep). Each one\n\
      needs a trigger AND a confirmation hold (60 / 120 s). 8 strategies: wall reject, wall\n\
      break, spike fade, flow, 50 EMA, VWAP, opening range, zone hold. 2+ agreeing within 5 min =\n\
      ×2 CONFLUENCE (+10 each); a recent opposite signal = CONFLICT (−15).\n\
      e = ticket for the suggested strike (still Enter → y) · u = hide · i = settings + history.\n\
      Suggestions only: the exit-if level is shown BEFORE you enter."),
    (Panel::None, " 20 · POSSIBLE PATHS — press w ",
     "For the nearest support and resistance: how far, how fast price is coming, whether the\n\
      defending OI is building or leaving, and what happened in similar setups on YOUR past\n\
      days: bounce / fake-out then reclaim / break and run. Then plan A (fade) and plan B (break).\n\n\
      The app records a snapshot every minute. After the session run:  nifty-terminal learn\n\
      (add `kite 30` for 30 days of Kite 1-min candles). The more days, the better the odds."),
    (Panel::None, " 21 · NIFTY · BANKNIFTY · SENSEX, CAPITAL ",
     "All three indices load at start and keep running. I switches this terminal between them\n\
      (a signal on a hidden one shows in the status line). M = ALL INDICES: the three side by\n\
      side, one % chart, and a CONFLUENCE score: are they at support / resistance together?\n\
      Start on one with the `banknifty` or `sensex` argument.\n\n\
      The order ticket shows the capital the order needs, what's available and what's left.\n\
      Live: exact from Kite. Paper: from ₹26 L (PAPER_CAPITAL)."),
    (Panel::None, " 22 · SAARTHI, YOUR DAILY ADVISOR — press A ",
     "At the end of every session run:   nifty-terminal review   (demo: review demo)\n\
      It reviews the day: the OI story, how price behaved at walls and levels, which signals\n\
      worked, your trades, what went well, mistakes (revenge trades, size after a loss, held\n\
      losers…) and the map for the next session. Saved in reviews/ as JSON.\n\
      Next session press A: Saarthi turns your last 5 reviews + the live market into a plan:\n\
      today's levels, what has worked, your recurring mistake and today's rules."),
    (Panel::None, " 23 · IS THIS LEVEL REAL? — press F ",
     "Header line 4: the nearest LONG-TERM levels from daily candles: W last week, M last month,\n\
      Y last year, 52W, SW a swing level price came back to 2+ times.\n\
      Line 5 (FLOW): the best support and resistance scored on 5 checks: futures BUYING at the\n\
      level, BIDS stacked in the futures book, HELD 2+ tests, a LONG-TERM level near, put/call\n\
      WRITERS adding. 4 of 5 = STRONG. F shows the reason behind each ✓ / ✗."),
    (Panel::None, " 24 · 🤖 AUTOBOT OPTIMUS — press O ",
     "O → read the rules → y. Optimus takes the signals itself: 2–20 lots sized by score and stop\n\
      risk (step 32), at market, one trade at a\n\
      time, stop at the signal's invalid level tightened by the order flow, target from its own\n\
      past trades (or 18% of the 5-day range). It books at target or when a good move gives back.\n\
      Positions show 🤖 lots vs your lots. What you close stays closed. O again = off (nothing\n\
      is closed). T = its trades and why. Try it on a past day:  replay DATE 09:15 x60 optimus"),
    (Panel::Chain, " 25 · OPTION BASE + BOUNCE CHECK ",
     "Bottom of the PRICE + OI box (FULL view):\n\
      • OPTION BASE: each option's own day low (DL), day high (DH), 5-session low (WL) and ✓n = times\n\
        the DL HELD (price came back to it and bounced). ◀BASE = sitting on that low now. Narrow\n\
        screen: ✓n, then DH are left out (WL stays). g → RANGE shows WL / DL / DH for every strike.\n\
      • BOUNCE @ SUP / RES: NIFTY at the OI zone ✓ · the option that gains (CE at support,\n\
        PE at resistance) on its base ✓ · BANKNIFTY / SENSEX at the same kind of level ✓\n\
        · futures not pushing through ✓. 4+ = BOUNCE LIKELY. Signals add +10 for it."),
    (Panel::None, " 26 · STRATEGY & PAYOFF — press P ",
     "P = payoff screen (like Sensibull). 1 long straddle · 2 long strangle · 3 SHORT STRADDLE +\n\
      hedges (iron fly) · 4 SHORT STRANGLE + hedges (iron condor) · 5 call butterfly · 6 bull put\n\
      spread · 7 bear call spread · 8 your positions. < > = short strikes ±d from ATM, [ ] = hedge\n\
      width w, + / − lots. Every sell has a bought hedge → max loss is fixed (shown in red).\n\
      Enter → review → y PLACES it: hedges first, sells only after every buy filled.\n\
      Chart: green/red = P&L at expiry, cyan = today. STRADDLE CHECK: buy only when options cheap."),
    (Panel::None, " 27 · OPTIMUS SELL-ONLY + REPORTS ",
     "O → s starts Optimus in SELL-ONLY mode: bullish signal → sells a PUT spread (sell the\n\
      strike, buy 4 strikes lower), bearish → sells a CALL spread. Always hedged.\n\
      Signals now also score: futures order book, 10-min futures volume, option on its base,\n\
      BANKNIFTY / SENSEX at the same level (+5 each).\n\
      Reports (terminal): optimus-test [sell] [strategies] → reports/optimus-*.md (every day,\n\
      every trade, per strategy, per expiry) · expiry-stats → how often expiries moved against."),
    (Panel::GlanceView, " 28 · GLANCE — the 10-second view (V) ",
     "Top: price · DIRECTION · key numbers (max pain, PCR, walls, ATM IV, ΔOI calls vs puts).\n\
      t picks the WINDOW: 2m · 5m · 15m · 30m · 1h (gold in the DIRECTION title). Votes: trend\n\
      over the window and 4× it, future vs VWAP, EMA 20/50, price+OI over the window, PCR.\n\
      Agreement COMPOUNDS: strength = 2^(net votes) − 1 → 1, 3, 7, 15, 31, 63. So 3 votes the\n\
      same way = 7 = STRONG; 2 up + 1 down is only 1 (SIDEWAYS). 3+ = UP/DOWN, 7+ = STRONG.\n\
      MAP + STRIKES ±5 (OI, today's Δ, PCR) go LOW → HIGH top to bottom, like the chain."),
    (Panel::GlanceView, " 29 · SUMMARY + PLAN — and does it work? ",
     "SUMMARY says, in words: direction, the PLAN, range, how strong support / resistance are,\n\
      max pain, AT SUPPORT / RESISTANCE with the break level, long-term levels nearby.\n\
      PLAN joins direction + location: e.g. trend DOWN INTO support = don't sell late, wait.\n\
      The blue BACKTEST lines = what NIFTY did next in every past minute with the same label /\n\
      PLAN in the SAME window (all saved days): avg move over the next window and two windows,\n\
      how often it went the label's way, how often it moved big up / down.\n\
      RESULT (61 days): trading ONLY the label LOST after costs on 2m–30m (whipsaw). 1h STRONG made a\n\
      little (+1.3 pts/trade), so 1h is the default. Use GLANCE as context + levels, not as a system."),
    (Panel::VolumeView, " 30 · VOLUME VIEW — who is trading (U) ",
     "One row per minute, newest on top: future price + change, futures VOLUME, ×avg (vs the\n\
      last 20 min), BUY% (traded at the ask), gap to VWAP, CALL / PUT volume near the money\n\
      (ATM ± 2), C/P ratio, ATM CE / PE price, call / put OI change, and a READ:\n\
      STRONG BUYING = up + 1.5× volume + 55%+ at the ask · up on selling volume = weak rise ·\n\
      BIG volume no move = absorption (a wall) · quiet = no one cares, easy to reverse.\n\
      Bottom: totals for 2m · 5m · 15m · 30m · 1h (t picks ▸, its verdict shows) + volume bars.\n\
      Started late? Live, the app fetches today's minute OI + volume from 09:15 (~1 min in the\n\
      background): earlier rows fill in and OI change counts from the real open. Only BUY% stays\n\
      '–' for those rows (Kite's history has no buy / sell split)."),
    (Panel::VwapView, " 31 · VWAP VIEW — what price to pay (W) ",
     "VWAP = the day's average price weighted by volume; it restarts at 09:15 every day.\n\
      Top: future (gold) vs VWAP (blue), ±1σ / ±2σ bands, yesterday's final VWAP (purple); t = candles.\n\
      EVERY TIMEFRAME: each candle size's gap to VWAP, its 20-bar rolling VWAP + slope, a READ.\n\
      OPTIONS: each strike's premium vs ITS OWN VWAP (Kite's average price). On the trend side,\n\
      within ±3% = BUY ZONE, 3–10% over = chasing, 10%+ = TOO RICH. Backtest (31 days, ATM):\n\
      ±3% → about +3.6% an hour later, 10–25% over → about −4.8% (won 1 in 3). The side of VWAP\n\
      at 10:00 called the rest of the day 74% of 54 NIFTY days. Fading ±2σ and fresh crosses lost.\n\
      Numbers: nifty-terminal vwap-test → reports/vwap-backtest.md."),
    (Panel::ProfileView, " 32 · PROFILE VIEW — where the volume traded (H) ",
     "Left: the future's VOLUME AT PRICE today (t = last 5 days + today). ◆ POC = busiest price,\n\
      VAH / VAL = edges of the VALUE AREA (70% of the volume), HVN = busy price (slows price down),\n\
      LVN = thin price (price moves fast through it), y-POC / y-VAH / y-VAL / y-H / y-L = yesterday.\n\
      Backtest (136 days, 3 indices): opened ABOVE yesterday's value → closed above it 69%; BELOW → 68%.\n\
      But yesterday's POC / VAH / VAL held only 46 / 49 / 38% of first tests vs 41% for random prices,\n\
      and the \"80% rule\" worked 10 of 30. Bottom: 4 options' own profiles (◀ price, ◆ POC, V VWAP):\n\
      trend-side ATM inside its value → +2.0% in 1h; above its VAH → −4.0% (up 35%). profile-test."),
    (Panel::ProfileView, " 33 · BREAKOUTS — is it real? (signal 9) ",
     "A touch of the day's high / low came back through within 15 min 85% of the time (NIFTY, n 119);\n\
      one 1-min close beyond: 76%. Two 15-min closes beyond: only 17% came back, 89% still beyond\n\
      15 min later, but the entry is ~30 pts late. A RETEST (back to the level, then through again):\n\
      39% came back, +4.4 bp in 1h, won 62% (n 84). Futures volume ≥ 1.5× at the break helps every\n\
      way (2×15m + volume: +7.9 bp, won 65%, n 23). Signal 9 BREAKOUT fires on the retest or the\n\
      second 15-min close; volume scores it higher. Yesterday / 5-day levels: too few cases yet.\n\
      Numbers: nifty-terminal breakout-test → reports/breakout-backtest.md."),
    (Panel::CycleView, " 34 · TIME CYCLES — break of the last block (Y, signal 10) ",
     "The index's 15-min candles in blocks of 25 = one trading day (CYCLE_LEN), counted from 28 Oct 11:00.\n\
      ┊ = a cycle start; green / red lines = the PREVIOUS cycle's high / low. The first 15-min CLOSE\n\
      above that high (▲) or below that low (▼) is a break. Backtest (NIFTY, 66 days, 60 breaks): 4 h\n\
      later it had kept going 63%, but 55% closed back through the level first (gold).\n\
      Rule: exit on a 15-min close back through the level, else after 4h → won 43%, avg +39 pts.\n\
      25 beat 43 from more start times (NIFTY 96% vs 65% made money); ½–1½ days all work. cycle-test.\n\
      Signal 10 starts OFF (key 0 in the signals window): in the bot replay it came out about even."),
    (Panel::DashView, " 35 · DASH — everything on one screen (D) ",
     "Left: every level within 2%, high at the top: VWAP, yesterday's VWAP / close / high / low / mid,\n\
      today's open / high / low, EMA 20 / 50, call / put wall, max pain, long-term swings, the time\n\
      cycle's range, Gann Square of 9. Right: simple reads, each with how often it called the close\n\
      (dash-test, 11:00 / 12:00 / 13:00 → close). ✓ = right 55%+; the verdict counts only those.\n\
      NIFTY: yesterday's mid 62%, close 61%, open 58%, VWAP 57%. RSI / Supertrend / Gann ≈ chance.\n\
      BANKNIFTY: nothing beat a coin flip. More ✓ agreeing adds little: the reads move together."),
    (Panel::OrbView, " 36 · ORB — opening range + yesterday's high / low (R) ",
     "Three setups that held up on a year of 5-min candles (all 3 indices, both halves of the year):\n\
      A: the 30-min opening range breaks on a 5-min close with volume ≥ 1.5× → wait for a 5-min retest of\n\
      the level, then a close beyond that candle → go with it, hold to 15:15 (NIFTY: won 50%, +25 pts).\n\
      B: yesterday's high / low breaks with volume, then a 5-min close back through it → trade the\n\
      failure the other way, target 2R. C: yesterday's level on a 15-min close → retest: NIFTY only.\n\
      Plain breakouts made ~nothing. Trades last ~2½ h: futures or ITM options, not ATM weeklies."),
    (Panel::None, " 37 · SCORES — agreement compounds ",
     "Each signal starts at 50 + its strategy. Context factors add / subtract (PCR, 2-min flow,\n\
      price+OI, max pain, levels, book, volume, SENSEX, option base).\n\
      SCORE_MODE=exp (default): when MANY factors agree the bonus doubles: net 3 → +5, 4 → +10,\n\
      5 → +20, 6 → +40 (and the same penalty when they disagree). Two strategies firing the same\n\
      way within 5 min: +10, three: +30, four: +70. So one lucky factor can't make a 90, but a\n\
      real confluence jumps to the top. SCORE_MODE=linear = the old +10 per strategy."),
    (Panel::None, " 38 · OPTIMUS SIZING — lots by stop risk ",
     "BOT_SIZING=dynamic (default): each trade risks about BOT_RISK_PER_TRADE (₹10,000) if its stop is\n\
      hit: lots = ₹10,000 ÷ (₹ lost per lot at the stop). Tight stop → more lots, wide stop → fewer.\n\
      Halved after 2 bot losses in a row, never more than the bot's loss room left today, always\n\
      BOT_MIN_LOTS (2) … BOT_MAX_LOTS (20) and under MAX_LOTS_PER_ORDER. T shows the sum per trade.\n\
      Backtest (61 days, buy): this ₹1,70,508 vs fixed 10 lots ₹1,29,213 at a similar worst drawdown.\n\
      Bigger lots for higher SCORES (BOT_SIZE_BY_SCORE=1) did worse (₹37,056): scores 80+ lost."),
    (Panel::None, " 39 · OPTIMUS TIME MODES + CHART INDICATORS ",
     "Backtested on 61 days, 10 lots: buy all day ₹1,29,213 · buy then SELL hedged from 13:00 ₹78,034 ·\n\
      from 12:00 ₹36,081 · from 11:00 ₹24,767 · buy only till 12:00 ₹45,071. So ON = buy all day.\n\
      To try the others: BOT_MIXED=1 + BOT_BUY_UNTIL=13:00 (buy, then hedged sells), or BOT_MIXED=0 +\n\
      BOT_BUY_UNTIL=12:00 (buy only till then). O → s = SELL-ONLY (hedged spreads all day).\n\
      Indicators (EMA 9/21 15m, RSI 3m, Supertrend 15m): best of 7 rules × 4 timeframes, but as score\n\
      factors they CUT the bot to ₹75,783, so they're grey info in GLANCE (IND_FACTORS=1 to score)."),
    (Panel::None, " ✅ HOW TO USE IT IN A TRADE ",
     "1. Before 9:15 → mark supports (s) and resistances (r), pick the strike range (m).\n\
      2. Watch the walls: which side's OI is growing (ΔOI) shows where writers defend.\n\
      3. Price NEAR your level + wall holding → that's your setup zone.\n\
      4. On the ladder, look for +add build-ups; check spread, slippage and Θ per lot.\n\
      5. Decide size and stop BEFORE you enter. Exit with X, cancel with C.\n\n\
      Press n to finish · ? for help any time."),
];

const HELP: &str = "MARKET                                  TRADING (paper in demo)\n\
  ↑ ↓ / j k   strike                        B / S     buy / sell ticket\n\
  ← → / c p   CE / PE   (Tab toggles)       X         exit all lots at MARKET (Tab LIMIT)\n\
  a           jump to ATM                   Z         exit ALL positions\n\
  g           OI → Greeks → WL/DL/DH        C         cancel selected's orders · a all\n\
  m           strike range ±5/10/20/all     o         positions ⇄ orders\n\
  s / r       add support / resistance      + − ] [ } {  lots ±1 / ±10 / ±100\n\
  d / x       delete nearest / clear      TICKET\n\
  t           chart 15m/1h/3h/day           Tab LIMIT⇄MARKET · ↑↓ price\n\
  v V U W H Y D R E views · GLANCE VOLUME VWAP PROFILE CYCLE DASH ORB EMA  Enter review · y send · Esc\n\
  t (FUTURES) candle size 1/3/5/15 min\n\
  t (VWAP)    candle size 1/3/5/15/30 min · W VWAP view: futures vs VWAP, option buy zone\n\
  t (PROFILE) today / 5-day · H PROFILE: volume at price, POC, value area, breakouts, options\n\
  i           signals window · e ticket for latest signal · u dismiss banner\n\
  z / f / L   ladder step / centre / classic · I index NIFTY→BANKNIFTY→SENSEX · M ALL INDICES\n\
  n           guided tour (demo) · q quit (saves a snapshot) · Ctrl-L redraw a garbled screen\n\
  A advice (Saarthi + your style) · F is this level real? · O Optimus on/off · T bot trades\n\
  P strategies: 1 straddle 2 strangle 3 short straddle+hedge 4 short strangle+hedge (condor)\n\
    5 butterfly 6 bull put 7 bear call 8 yours · < > distance · [ ] hedge width · { } ±100 lots · Enter place\n\
  O then s = Optimus SELL-ONLY\n\
REPLAY  < > speed · space pause · , . ±5 min · { } ±30 min · 0 back to 09:15\n\n\
PCR      chain column per strike = PE OI ÷ CE OI · green ≥1.3 puts rule (support) · red ≤0.7 calls rule (ceiling)\n\
ZONES    chain's last column: total OI per strike, █green puts █red calls\n\
         S / R = biggest put / call wall, ┃ = the band around it (≥60% of the wall)\n\
         ★ = top OI strikes · ◀ = spot · bottom border = zone totals · signal 8 ZONE HOLD\n\
COLOURS  red = calls / sellers / resistance · green = puts / buyers / support\n\
         gold = ATM, max pain, LTP, +add build-up · magenta ▶ = selected strike\n\
         faint red / green band = call / put wall · ▲ = where OI is building fastest\n\
         IVP / IVR: green < 30 options cheap · red > 70 options expensive (VIX, 1 year)\n\
         ◆ max pain · S / R your levels · dim = outside range / stale\n\n\
GUARDS (.env)  MAX_LOTS_PER_ORDER · DAILY_LOSS_LIMIT · NO_AVERAGING_DOWN · TRADING=on\n\
OPTIMUS (.env) BOT_LOTS 10 · BOT_MIN_SCORE 60 · BOT_MAX_TRADES 6 · BOT_LOSS_LIMIT 60000\n\
               BOT_SELL_ONLY 1 · BOT_HEDGE_STEPS 4\n\
PRICE + OI box  future 15/30m · selected strike CE/PE today · OPTION BASE · BOUNCE check\n\
REPORTS  optimus-test [sell] [strategies] · expiry-stats  → reports/\n\n\
Educational only, not investment advice.";

/// A box drawn on top of everything else (Clear wipes what is underneath first).
fn popup(f: &mut Frame, rect: Rect, title: &str, body: &str, footer: &str) {
    f.render_widget(Clear, rect);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(GOLD))
        .title(Span::styled(title.to_string(), Style::new().fg(GOLD).bold()))
        .title_bottom(Line::from(Span::styled(footer.to_string(), Style::new().fg(DIM))).right_aligned())
        .style(Style::new().bg(Color::Rgb(20, 20, 30)));
    let text: Vec<Line> = body.lines().map(|l| Line::from(l.to_string())).collect();
    f.render_widget(Paragraph::new(text).wrap(Wrap { trim: false }).block(block), rect);
}

const EMA13: Color = Color::Rgb(90, 200, 255);
const EMA20: Color = Color::Rgb(230, 130, 255);

/// NIFTY line chart with your S/R levels (green/red) and max pain (gold) as flat lines, plus the
/// 13 (blue) and 20 (pink) EMA of 3-minute candles.
pub(crate) fn spot_chart(f: &mut Frame, area: Rect, app: &App) {
    let points = app.chart_points();
    let (label, _) = CHART_WINDOWS[app.chart_window];
    let block_title = format!(" {} {label} (t) ", crate::idx().name);
    if points.len() < 2 {
        let msg = Paragraph::new(" collecting prices… (one point every 2 s)").style(Style::new().fg(DIM));
        f.render_widget(msg.block(Block::bordered().title(block_title)), area);
        return;
    }

    // x = seconds since the first point in the window, y = price
    let t0 = points[0].0;
    let line: Vec<(f64, f64)> = points.iter().map(|(t, p)| ((t - t0) as f64, *p)).collect();
    let x_max = line.last().map(|p| p.0).unwrap_or(1.0).max(1.0);
    let (mut lo, mut hi) = line.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| (lo.min(p.1), hi.max(p.1)));
    let (day_lo, day_hi) = (lo, hi);

    // Flat lines for levels close enough to matter (within 60 pts of the visible range).
    let mut flat: Vec<(Vec<(f64, f64)>, Color)> = Vec::new();
    let mut tagged: Vec<(f64, String, Color)> = Vec::new(); // small labels drawn on tagged lines
    let mut add_flat = |price: f64, color: Color, lo: &mut f64, hi: &mut f64| {
        if price > *lo - 60.0 && price < *hi + 60.0 {
            *lo = lo.min(price);
            *hi = hi.max(price);
            flat.push((vec![(0.0, price), (x_max, price)], color));
            true
        } else {
            false
        }
    };
    for l in &app.levels {
        let color = if l.kind == SrKind::Support { GREEN } else { RED };
        if add_flat(l.price, color, &mut lo, &mut hi) && !l.tag.is_empty() {
            tagged.push((l.price, l.label(), color));
        }
    }
    if let Some(mp) = app.max_pain() {
        add_flat(mp, GOLD, &mut lo, &mut hi);
    }
    // 13 / 20 EMA on 3-minute candles, over the visible time
    let (mut e13, mut e20): (Vec<(f64, f64)>, Vec<(f64, f64)>) = (Vec::new(), Vec::new());
    let emas = crate::indicators::ema1320_lines(&app.spot_bars, crate::now().timestamp());
    let t_end = points.last().unwrap().0;
    for (i, &(t, a, b)) in emas.iter().enumerate() {
        // keep the candle just before the window too, so short windows still show both lines
        let next = emas.get(i + 1).map_or(i64::MAX, |n| n.0);
        if next > t0 && t <= t_end {
            let x = (t.max(t0) - t0) as f64;
            e13.push((x, a));
            e20.push((x, b));
        }
    }
    if let (Some(&(_, a)), Some(&(_, b))) = (e13.last(), e20.last()) {
        e13.push((x_max, a)); // hold the last closed candle's value up to now
        e20.push((x_max, b));
        for v in [a, b] {
            if v > lo - 60.0 && v < hi + 60.0 {
                lo = lo.min(v);
                hi = hi.max(v);
            }
        }
    }
    let pad = ((hi - lo) * 0.05).max(2.0);
    let (lo, hi) = (lo - pad, hi + pad);

    // Datasets borrow the vectors above, so those must live until the chart is drawn.
    let mut datasets: Vec<Dataset> = flat
        .iter()
        .map(|(pts, color)| {
            Dataset::default()
                .marker(symbols::Marker::Braille)
                .graph_type(GraphType::Line)
                .style(Style::new().fg(*color))
                .data(pts)
        })
        .collect();
    for (pts, color) in [(&e13, EMA13), (&e20, EMA20)] {
        datasets.push(Dataset::default().marker(symbols::Marker::Braille).graph_type(GraphType::Line).style(Style::new().fg(color)).data(pts));
    }
    let trend = line.last().unwrap().1 - line[0].1;
    datasets.push(
        Dataset::default()
            .marker(symbols::Marker::Braille)
            .graph_type(GraphType::Line)
            .style(Style::new().fg(if trend >= 0.0 { GREEN } else { RED }).bold())
            .data(&line),
    );

    let hhmm = |t: i64| {
        chrono::DateTime::from_timestamp(t, 0)
            .map(|d| d.with_timezone(&crate::home::Ist).format("%H:%M").to_string())
            .unwrap_or_default()
    };
    let title = Line::from(vec![
        Span::raw(block_title),
        Span::styled(format!("{trend:+.1} pts "), Style::new().fg(up_down(trend)).bold()),
        Span::styled(format!("· H {day_hi:.0} L {day_lo:.0} "), Style::new().fg(DIM)),
        Span::styled(if e13.is_empty() { "" } else { "· 3m EMA 13 " }, Style::new().fg(EMA13)),
        Span::styled(if e20.is_empty() { "" } else { "20 " }, Style::new().fg(EMA20)),
    ]);
    let chart = Chart::new(datasets)
        .block(Block::bordered().title(title))
        .x_axis(
            Axis::default()
                .bounds([0.0, x_max])
                .labels([hhmm(t0), hhmm(points.last().unwrap().0)])
                .style(Style::new().fg(DIM)),
        )
        .y_axis(
            Axis::default()
                .bounds([lo, hi])
                .labels([format!("{lo:.0}"), format!("{hi:.0}")])
                .style(Style::new().fg(DIM)),
        );
    f.render_widget(chart, area);

    // Tag labels ("WR 26100", "DL 25850") at the right end of their line. The plot sits inside
    // the border, above the 2 rows of x-axis line + time labels.
    let inner = Block::bordered().inner(area);
    let plot_h = inner.height.saturating_sub(2);
    if plot_h >= 2 {
        // In a small chart several levels can share one row: join them ("WS 25950 · HR 26000").
        let mut by_row: std::collections::BTreeMap<u16, Vec<(String, Color)>> = Default::default();
        for (price, label, color) in tagged {
            let y = inner.y + (((hi - price) / (hi - lo)) * (plot_h - 1) as f64).round().clamp(0.0, (plot_h - 1) as f64) as u16;
            by_row.entry(y).or_default().push((label, color));
        }
        let buf = f.buffer_mut();
        for (y, labels) in by_row {
            let w = labels.iter().map(|(l, _)| l.chars().count() as u16 + 3).sum::<u16>() + 1;
            if inner.width <= w + 8 {
                continue;
            }
            let mut x = inner.x + inner.width - w;
            for (i, (label, color)) in labels.into_iter().rev().enumerate() {
                let text = format!("{}{label} ", if i == 0 { " " } else { "· " });
                buf.set_string(x, y, &text, Style::new().fg(color).add_modifier(Modifier::DIM));
                x += text.chars().count() as u16;
            }
        }
    }
}

// ───────────── helpers ─────────────

/// 12,34,567 → "12.3L", 1,23,45,678 → "1.23Cr" (Indian units)
pub(crate) fn short(x: f64) -> String {
    match x {
        x if x >= 1e7 => format!("{:.2}Cr", x / 1e7),
        x if x >= 1e5 => format!("{:.1}L", x / 1e5),
        x if x >= 1e3 => format!("{:.1}K", x / 1e3),
        x => format!("{x:.0}"),
    }
}

/// Same as `short` but always with a sign: "+3.2L", "−45.0K"
pub(crate) fn signed(x: f64) -> String {
    if x == 0.0 {
        return "0".into();
    }
    format!("{}{}", if x > 0.0 { "+" } else { "-" }, short(x.abs()))
}

/// `signed`, shortened to fit `w` columns: "+2.21Cr" → "+2.2Cr" → "+2Cr". A table cell cuts
/// text that is too wide (right-aligned cells lose the LEFT end, i.e. the sign).
pub(crate) fn signed_fit(x: f64, w: usize) -> String {
    let s = signed(x);
    if s.chars().count() <= w || x.abs() < 1e5 {
        return s;
    }
    let sign = if x > 0.0 { "+" } else { "-" };
    let (v, unit) = if x.abs() >= 1e7 { (x.abs() / 1e7, "Cr") } else { (x.abs() / 1e5, "L") };
    let one = format!("{sign}{v:.1}{unit}");
    if one.chars().count() <= w { one } else { format!("{sign}{v:.0}{unit}") }
}

fn bar(value: f64, max: f64, width: usize) -> String {
    if max <= 0.0 {
        return String::new();
    }
    "█".repeat(((value / max) * width as f64).round() as usize)
}

fn up_down(change: f64) -> Color {
    if change >= 0.0 { GREEN } else { RED }
}

// ───────────── panels ─────────────

/// " LIVE " (green) · " FEED DOWN 12s ↻ " (red, reconnecting by itself) · " LIVE no data 20s "
/// (gold: connected but nothing arriving during market hours) · " DEMO " etc.
fn feed_badge(app: &App) -> Span<'static> {
    let now = crate::now().timestamp();
    if app.mode != "LIVE" {
        return Span::styled(format!(" {} ", app.mode), Style::new().fg(Color::Black).bg(GOLD));
    }
    if let Some(since) = app.feed_down {
        return Span::styled(format!(" FEED DOWN {}s ↻ ", (now - since).max(0)), Style::new().fg(Color::White).bg(RED).bold());
    }
    let ist = (now + 19_800).rem_euclid(86_400) / 60;
    let open = (9 * 60 + 15..15 * 60 + 30).contains(&ist);
    let quiet = now - app.last_data;
    if open && app.last_data > 0 && quiet >= 15 {
        return Span::styled(format!(" LIVE no data {quiet}s "), Style::new().fg(Color::Black).bg(GOLD).bold());
    }
    Span::styled(" LIVE ", Style::new().fg(Color::Black).bg(GREEN))
}

fn header(f: &mut Frame, area: Rect, app: &App) {
    let chg = app.spot - app.spot_close;
    let pct = if app.spot_close > 0.0 { chg / app.spot_close * 100.0 } else { 0.0 };
    let pcr = app.pcr();
    let (res, sup) = app.oi_walls();
    let fmt = |x: Option<f64>| x.map(|v| format!("{v:.0}")).unwrap_or("–".into());
    // Total OI added today on each side: who is writing more, call sellers or put sellers?
    // ΔOI over the same m-range as PCR / max pain / walls (±5 / ±10 / ±20 strikes / all).
    let (ce_chg, pe_chg) = app.oi_change_in_range();
    let atm_iv = app.atm_iv().map(|v| format!("{:.1}%", v * 100.0)).unwrap_or("–".into());
    // IV percentile: low (<30) = options cheap vs the past year, high (>70) = expensive.
    let ivp_color = |p: f64| if p < 30.0 { GREEN } else if p > 70.0 { RED } else { GOLD };
    let mut iv_spans = vec![Span::raw(" │ ATM IV "), Span::styled(atm_iv, Style::new().bold())];
    match app.vix_ivp() {
        Some((ivp, ivr, _)) => iv_spans.extend([
            Span::raw(" · IVP "),
            Span::styled(format!("{ivp:.0}%"), Style::new().fg(ivp_color(ivp)).bold()),
            Span::raw(" IVR "),
            Span::styled(format!("{ivr:.0}"), Style::new().fg(ivp_color(ivr)).bold()),
            Span::styled(format!(" (VIX {:.2})", app.vix), Style::new().fg(DIM)),
        ]),
        None => iv_spans.push(Span::styled(" · IVP –", Style::new().fg(DIM))),
    }
    if let Some((own, _, days)) = app.own_ivp() {
        iv_spans.push(Span::styled(format!(" · own {own:.0}% ({days}d)"), Style::new().fg(ivp_color(own))));
    }

    let line1 = Line::from(vec![
        Span::styled(format!(" {} ", crate::idx().name), Style::new().bold()),
        Span::styled(format!("{:.2} ", app.spot), Style::new().fg(up_down(chg)).bold()),
        Span::styled(format!("{}{:.2} ({:+.2}%)", if chg >= 0.0 { "▲ +" } else { "▼ " }, chg, pct), Style::new().fg(up_down(chg))),
        Span::styled(format!("   │  strikes {} (m) ", app.range_label()), Style::new().fg(GOLD)),
        Span::raw(" PCR "),
        Span::styled(format!("{pcr:.2}"), Style::new().fg(if pcr >= 1.0 { GREEN } else { RED }).bold()),
        Span::raw("  Max pain "),
        Span::styled(format!("◆ {}", fmt(app.max_pain())), Style::new().fg(GOLD).bold()),
        {
            // Global max pain (all strikes) next to the range one, with the gap between them.
            let (r, g) = (app.max_pain(), app.max_pain_all());
            let txt = match (r, g) {
                (_, None) => String::new(),
                (Some(r), Some(g)) if app.range_label() != "all" && (r - g).abs() > 0.5 => format!(" (all {g:.0}, {:+.0})", g - r),
                (_, Some(_)) if app.range_label() == "all" => String::new(),
                (_, Some(g)) => format!(" (all {g:.0}, same)"),
            };
            Span::styled(txt, Style::new().fg(DIM))
        },
        Span::raw("  Call wall "),
        Span::styled(fmt(res), Style::new().fg(RED).bold()),
        Span::raw("  Put wall "),
        Span::styled(fmt(sup), Style::new().fg(GREEN).bold()),
    ]);
    let line2 = Line::from(vec![
        feed_badge(app),
        Span::styled(format!(" {} (v) ", app.view.name()), Style::new().fg(Color::Black).bg(Color::Cyan)),
        Span::styled(
            format!(" {} ", app.trade.mode_label()),
            Style::new().fg(Color::Black).bg(match app.trade.mode_label() {
                "LIVE TRADING" => RED,
                "PAPER" => GOLD,
                _ => DIM,
            }),
        ),
        Span::raw(format!(" ΔOI{} C ", app.range_label())),
        Span::styled(signed(ce_chg), Style::new().fg(RED).bold()),
        Span::raw(" P "),
        Span::styled(signed(pe_chg), Style::new().fg(GREEN).bold()),
    ]);
    let mut line2 = line2;
    line2.spans.extend(iv_spans);
    line2.spans.push(Span::styled(format!(" │ P&L {}", inr(app.day_pnl())), Style::new().fg(up_down(app.day_pnl())).bold()));
    if let Some((k, dp, doi)) = app.fut_buildup(15) {
        line2.spans.push(Span::raw(" │ FUT 15m "));
        line2.spans.push(Span::styled(k.label(), Style::new().fg(kind_color(k)).bold()));
        line2.spans.push(Span::styled(format!(" {dp:+.0} pts, OI {:+.1}%", doi * 100.0), Style::new().fg(DIM)));
    }
    let line3 = sr_line(app);
    let (line4, line5) = flow_lines(app);
    let keys = " I index · M all · v view · m range · i signals · w paths · A advice · O optimus · B/S · X/Z · ? help · q ";
    // Status messages (order results, errors, saves) show bottom-left of the header in every view.
    let block = Block::bordered()
        .title(format!(" {} TERMINAL · expiry {} ", crate::idx().name, app.expiry))
        .title_bottom(Line::from(Span::styled(format!(" {} ", app.status), Style::new().fg(Color::Cyan))).left_aligned())
        .title_bottom(Line::from(Span::styled(keys, Style::new().fg(DIM))).right_aligned());
    f.render_widget(Paragraph::new(vec![line1, line2, line3, line4, line5]).block(block), area);
}

/// Lines 4–5: long-term levels around price, and the order-flow read of the best support and
/// resistance (see flow.rs).
fn flow_lines(app: &App) -> (Line<'static>, Line<'static>) {
    let (below, above) = crate::levels::around(&app.lt_levels, app.spot);
    let lt = |l: Option<&crate::levels::LtLevel>, color: Color| match l {
        Some(l) => Span::styled(format!("{} ({:+.0}) ", l.long(), l.price - app.spot), Style::new().fg(color)),
        None => Span::styled("– ".to_string(), Style::new().fg(DIM)),
    };
    let line4 = if app.lt_levels.is_empty() {
        Line::from(Span::styled(" LONG-TERM: no daily history (history/<index>-daily.json) — run `nifty-terminal fetch`", Style::new().fg(DIM)))
    } else {
        Line::from(vec![
            Span::styled(" LONG-TERM ▼ ", Style::new().fg(DIM)),
            lt(below, GREEN),
            Span::styled("▲ ", Style::new().fg(DIM)),
            lt(above, RED),
            Span::styled(" W=week M=month Y=year 52W SW=swing tested 2+ times", Style::new().fg(DIM)),
        ])
    };
    let (sup, res) = crate::flow::best(app, crate::now().timestamp());
    let read = |r: Option<crate::flow::Read>| -> Vec<Span<'static>> {
        let Some(r) = r else { return vec![Span::styled("– ".to_string(), Style::new().fg(DIM))] };
        let (yes, of) = r.score();
        let color = if r.support { GREEN } else { RED };
        let strong = r.verdict() == "STRONG";
        let mut v = vec![Span::styled(
            format!("{} {:.0} {} {yes}/{of} ", if r.support { "SUPPORT" } else { "RESIST" }, r.level, r.verdict()),
            if strong { Style::new().fg(Color::Black).bg(color).bold() } else { Style::new().fg(color).bold() },
        )];
        for c in &r.checks {
            let (mark, col) = match c.ok {
                Some(true) => ("✓", color),
                Some(false) => ("✗", DIM),
                None => ("·", DIM),
            };
            v.push(Span::styled(format!("{mark}{} ", c.name), Style::new().fg(col)));
        }
        v
    };
    let mut spans = vec![Span::styled(" FLOW ▼ ", Style::new().fg(DIM))];
    spans.extend(read(sup));
    spans.push(Span::styled(" ▲ ", Style::new().fg(DIM)));
    spans.extend(read(res));
    spans.push(Span::styled(" F details", Style::new().fg(DIM)));
    (line4, Line::from(spans))
}

/// Third header line: the input box while typing, otherwise your nearest S/R and the last alert.
fn sr_line(app: &App) -> Line<'static> {
    if let Some((kind, text)) = &app.input {
        let (label, color) = match kind {
            SrKind::Support => ("SUPPORT", GREEN),
            SrKind::Resistance => ("RESISTANCE", RED),
        };
        return Line::from(vec![
            Span::styled(format!(" New {label} level: "), Style::new().fg(color).bold()),
            Span::styled(format!("{text}█"), Style::new().bold()),
            Span::styled(
                "   prefix (combine): M W D H e.g. WH 25900 → WHS · DH / DL = day high / low · Enter save · Esc",
                Style::new().fg(DIM),
            ),
        ]);
    }
    if app.levels.is_empty() {
        return Line::from(Span::styled(
            " S/R: none yet — press s to add a support, r to add a resistance",
            Style::new().fg(DIM),
        ));
    }
    let (sup, res) = app.nearest_sr();
    // A level within NEAR_POINTS of spot gets a coloured background: "price is AT your level".
    let level = |name: &str, price: Option<f64>, color: Color| -> Span<'static> {
        match price {
            Some(p) => {
                let dist = app.spot - p;
                let near = dist.abs() <= crate::pts(NEAR_POINTS);
                let style = if near { Style::new().fg(Color::Black).bg(color).bold() } else { Style::new().fg(color).bold() };
                let tag = app.level_at_price(p).map(|l| l.tag.clone()).filter(|t| !t.is_empty()).map(|t| format!("[{t}] ")).unwrap_or_default();
                Span::styled(format!(" {name} {tag}{p:.0} ({:+.0} pts){} ", -dist, if near { " NEAR" } else { "" }), style)
            }
            None => Span::styled(format!(" {name} – "), Style::new().fg(DIM)),
        }
    };
    let all = app
        .levels
        .iter()
        .map(|l| l.label().replace(' ', ""))
        .collect::<Vec<_>>()
        .join(" ");
    let mut spans = vec![
        Span::raw(" "),
        level("▼ support", sup, GREEN),
        Span::raw(" "),
        level("▲ resistance", res, RED),
        Span::styled(format!("  │ {all}"), Style::new().fg(DIM)),
    ];
    if let Some(alert) = &app.alert {
        spans.push(Span::styled(format!("  │ 🔔 {alert}"), Style::new().fg(GOLD).bold()));
    }
    Line::from(spans)
}

/// Range view (`g`): which optional columns fit in a chain this wide → (@ %, PCR, zones).
fn range_cols(width: u16) -> (bool, bool, bool) {
    let core = 6 * 6 + 7 + 8 + 7 + 8 + 2; // WL DL DH ×2, LTPs, strike + spacing + borders
    let at = width >= core + 10;
    let pcr = at && width >= core + 10 + 6;
    (at, pcr, pcr && width >= core + 10 + 6 + 15)
}

fn chain(f: &mut Frame, area: Rect, app: &App) {
    // Reserve the bottom of the chain for the PRICE + OI box when there is room.
    let lines = price_oi_lines(app, area.width.saturating_sub(4) as usize);
    let need = lines.len() as u16 + 2;
    let area = if area.height >= 14 + need && area.width > 60 {
        let r = Rect { y: area.y + area.height - need, height: need, ..area };
        let b = Block::bordered()
            .border_style(Style::new().fg(GOLD))
            .title(Span::styled(" PRICE + OI · who is behind the move ", Style::new().fg(GOLD).bold()));
        f.render_widget(Paragraph::new(lines).block(b), r);
        Rect { height: area.height - need, ..area }
    } else {
        area
    };
    let max_oi = app
        .rows
        .iter()
        .flat_map(|r| [app.oi(&r.ce), app.oi(&r.pe)])
        .fold(0.0, f64::max);
    let max_pain = app.max_pain();
    let atm = app.atm_index();
    // Light tints for a quick glance: the call wall / put wall (biggest OI in the m-range)
    // and where each wall is BUILDING fastest (biggest OI added today in the range).
    let (call_wall, put_wall) = app.oi_walls();
    let building = |calls: bool| {
        app.rows
            .iter()
            .enumerate()
            .filter(|(i, _)| app.in_range(*i))
            .map(|(_, r)| (r.strike, app.oi_change(if calls { &r.ce } else { &r.pe })))
            .filter(|(_, chg)| *chg > 0.0)
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(k, _)| k)
    };
    let (call_build, put_build) = (building(true), building(false));
    // OI zones: last column = total OI bar (green puts + red calls), S / R walls, ┃ zone bands.
    let z = app.oi_zones();
    // fixed columns take 62 (54 + 8 gaps) + borders 2 + gap 1; marker, total, ★, ◀ take 11
    let zone_bar_w = (area.width as usize).saturating_sub(68 + 3 + 11).clamp(3, 16);
    let zone_cell = |i: usize, r: &crate::Row| -> Cell<'static> {
        if z.max_total <= 0.0 {
            return Cell::from("");
        }
        let (ce, pe) = (app.oi(&r.ce), app.oi(&r.pe));
        let total = ce + pe;
        let in_r = z.resist.as_ref().is_some_and(|zn| zn.contains(r.strike));
        let in_s = z.support.as_ref().is_some_and(|zn| zn.contains(r.strike));
        let peak = |zn: &Option<crate::zones::Zone>| zn.as_ref().is_some_and(|zn| zn.peak == r.strike);
        let marker = if peak(&z.resist) {
            Span::styled("R", Style::new().fg(Color::Black).bg(RED).bold())
        } else if peak(&z.support) {
            Span::styled("S", Style::new().fg(Color::Black).bg(GREEN).bold())
        } else if in_r {
            Span::styled("┃", Style::new().fg(RED).bold())
        } else if in_s {
            Span::styled("┃", Style::new().fg(GREEN).bold())
        } else {
            Span::raw(" ")
        };
        let len = ((total / z.max_total) * zone_bar_w as f64).round() as usize;
        let pe_len = if total > 0.0 { ((pe / total) * len as f64).round() as usize } else { 0 };
        let hot = z.hot.contains(&r.strike);
        let bg = |st: Style| if in_r { st.bg(CALL_TINT) } else if in_s { st.bg(PUT_TINT) } else { st };
        Cell::from(Line::from(vec![
            marker,
            Span::styled("█".repeat(pe_len), bg(Style::new().fg(GREEN))),
            Span::styled("█".repeat(len - pe_len), bg(Style::new().fg(RED))),
            Span::styled(" ".repeat(zone_bar_w.saturating_sub(len)), bg(Style::new())),
            Span::styled(
                format!(" {:>6}", if total > 0.0 { short(total) } else { String::new() }),
                bg(if hot { Style::new().fg(GOLD).bold() } else { Style::new().fg(DIM) }),
            ),
            Span::styled(if hot { "★" } else { " " }, Style::new().fg(GOLD)),
            Span::styled(if i == atm { "◀" } else { "" }, Style::new().fg(GOLD).bold()),
        ]))
    };
    let sel_style = Style::new().fg(Color::Black).bg(Color::Cyan).bold();
    let right = |text: String| Cell::from(Line::from(text).right_aligned());

    let rows = app.rows.iter().enumerate().map(|(i, r)| {
        let ltp = |t: Option<&Tick>| t.map(|t| format!("{:.2}", t.ltp)).unwrap_or("–".into());
        let selected = i == app.sel;

        // strike text + ◆ for max pain + S / R tags for your levels on this row
        let strike_style = if i == atm {
            Style::new().fg(GOLD).bold()
        } else if !app.in_range(i) {
            Style::new().fg(DIM) // outside the m-range: not counted in max pain / PCR / walls
        } else {
            Style::new().bold()
        };
        // The strike you are on gets its own colour (magenta) and an arrow, so it never gets
        // confused with the ATM strike (gold) or max pain (◆).
        let strike_style = if selected { Style::new().fg(Color::Black).bg(SELECT).bold() } else { strike_style };
        let mut strike = vec![Span::styled(format!("{}{:.0}", if selected { "▶" } else { "" }, r.strike), strike_style)];
        if Some(r.strike) == max_pain {
            strike.push(Span::styled("◆", Style::new().fg(GOLD)));
        }
        for l in app.levels_at(r.strike) {
            // "S" / "R", or with a tag: "WS", "DR", "DH", "DL"
            let text = match l.tag.as_str() {
                "DH" | "DL" => l.tag.clone(),
                t => format!("{t}{}", if l.kind == SrKind::Support { "S" } else { "R" }),
            };
            let bg = if l.kind == SrKind::Support { GREEN } else { RED };
            strike.push(Span::styled(text, Style::new().fg(Color::Black).bg(bg).bold()));
        }
        let ce_style = if selected && app.sel_call { sel_style } else { Style::new() };
        let pe_style = if selected && !app.sel_call { sel_style } else { Style::new() };
        let ce_ltp = right(ltp(app.tick(&r.ce))).style(ce_style);
        let pe_ltp = Cell::from(ltp(app.tick(&r.pe))).style(pe_style);
        let strike = Cell::from(Line::from(strike).centered());

        // Per-strike PCR = put OI ÷ call OI at this strike. >1.3 green: puts dominate (writers
        // defending it as support); <0.7 red: calls dominate (a ceiling).
        let pcr_cell = {
            let (c, p) = (app.oi(&r.ce), app.oi(&r.pe));
            if c <= 0.0 && p <= 0.0 {
                right("–".to_string()).style(Style::new().fg(DIM))
            } else if c <= 0.0 {
                right("∞".to_string()).style(Style::new().fg(GREEN).bold())
            } else {
                let v = p / c;
                let st = if v >= 1.3 { Style::new().fg(GREEN).bold() } else if v <= 0.7 { Style::new().fg(RED).bold() } else { Style::new() };
                right(if v >= 10.0 { format!("{v:.0}") } else { format!("{v:.2}") }).style(st)
            }
        };
        if app.range_view {
            // @%  WL  DL  DH  LTP │ STRIKE │ LTP  DL  DH  WL  @%   (@ = where the price sits: 0% day low,
            // 100% day high; WL = 5-session low, bold when the price is within 5% of it)
            let px = |v: f64| if v >= 1000.0 { format!("{v:.0}") } else { format!("{v:.2}") };
            let wl = |c: &Option<crate::Contract>| -> (String, Style) {
                let ltp = c.as_ref().and_then(|c| app.ticks.get(&c.token)).map(|t| t.ltp).unwrap_or(0.0);
                match app.week_low(c) {
                    Some(w) if ltp > 0.0 && ltp <= w * 1.05 => (px(w), Style::new().fg(BLUE_WL).bold()),
                    Some(w) => (px(w), Style::new().fg(BLUE_WL)),
                    None => ("–".into(), Style::new().fg(DIM)),
                }
            };
            let ((cwl, cwst), (pwl, pwst)) = (wl(&r.ce), wl(&r.pe));
            let (show_at, show_pcr, show_zone) = range_cols(area.width);
            let cols = |c: &Option<crate::Contract>| -> (String, String, String, Style) {
                let ltp = c.as_ref().and_then(|c| app.ticks.get(&c.token)).map(|t| t.ltp).unwrap_or(0.0);
                match app.day_range(c) {
                    Some((lo, hi)) => {
                        let at = if hi > lo { ((ltp - lo) / (hi - lo) * 100.0).clamp(0.0, 100.0) } else { 50.0 };
                        let st = if at <= 10.0 { Style::new().fg(Color::Cyan).bold() } else if at >= 90.0 { Style::new().fg(GOLD).bold() } else { Style::new().fg(DIM) };
                        (px(lo), px(hi), format!("{at:.0}%"), st)
                    }
                    None => ("–".into(), "–".into(), "".into(), Style::new().fg(DIM)),
                }
            };
            let ((clo, chi, cat, cst), (plo, phi, pat, pst)) = (cols(&r.ce), cols(&r.pe));
            let mut cells = Vec::with_capacity(13);
            if show_at {
                cells.push(right(cat).style(cst));
            }
            cells.extend([
                right(cwl).style(cwst),
                right(clo).style(Style::new().fg(Color::Cyan)),
                right(chi).style(Style::new().fg(GOLD)),
                ce_ltp,
                strike,
                pe_ltp,
                Cell::from(plo).style(Style::new().fg(Color::Cyan)),
                Cell::from(phi).style(Style::new().fg(GOLD)),
                Cell::from(pwl).style(pwst),
            ]);
            if show_at {
                cells.push(Cell::from(pat).style(pst));
            }
            if show_pcr {
                cells.push(pcr_cell);
            }
            if show_zone {
                cells.push(zone_cell(i, r));
            }
            Row::new(cells)
        } else if app.greeks_view {
            // Θ  Δ  IV  LTP │ STRIKE │ LTP  IV  Δ  Θ
            let (ce, pe) = (app.greeks(&r.ce), app.greeks(&r.pe));
            let iv = |g: Option<crate::Greeks>| g.map(|g| format!("{:.1}", g.iv * 100.0)).unwrap_or("–".into());
            let delta = |g: Option<crate::Greeks>| g.map(|g| format!("{:+.2}", g.delta)).unwrap_or("–".into());
            let theta = |g: Option<crate::Greeks>| g.map(|g| format!("{:.1}", g.theta_day)).unwrap_or("–".into());
            Row::new(vec![
                right(theta(ce)).style(Style::new().fg(DIM)),
                right(delta(ce)).style(Style::new().fg(RED)),
                right(iv(ce)),
                ce_ltp,
                strike,
                pe_ltp,
                Cell::from(iv(pe)),
                Cell::from(delta(pe)).style(Style::new().fg(GREEN)),
                Cell::from(theta(pe)).style(Style::new().fg(DIM)),
                pcr_cell,
                zone_cell(i, r),
            ])
        } else {
            // bar  OI  ΔOI  LTP │ STRIKE │ LTP  ΔOI  OI  bar
            let (ce_oi, pe_oi) = (app.oi(&r.ce), app.oi(&r.pe));
            let (ce_chg, pe_chg) = (app.oi_change(&r.ce), app.oi_change(&r.pe));
            // OI being added = writers building a wall: red for calls (resistance), green for puts (support)
            let chg_style = |chg: f64, wall: Color| Style::new().fg(if chg > 0.0 { wall } else { DIM });
            let tint = |on: bool, bg: Color, st: Style| if on { st.bg(bg) } else { st };
            let (cw, pw) = (Some(r.strike) == call_wall, Some(r.strike) == put_wall);
            let (cb, pb) = (Some(r.strike) == call_build, Some(r.strike) == put_build);
            Row::new(vec![
                right(bar(ce_oi, max_oi, 4)).style(tint(cw, CALL_TINT, Style::new().fg(RED))),
                right(short(ce_oi)).style(tint(cw, CALL_TINT, if cw { Style::new().bold() } else { Style::new() })),
                right(format!("{}{}", if cb { "▲" } else { "" }, signed_fit(ce_chg, 6 - cb as usize)))
                    .style(tint(cb, CALL_TINT, chg_style(ce_chg, RED).add_modifier(if cb { Modifier::BOLD } else { Modifier::empty() }))),
                ce_ltp,
                strike,
                pe_ltp,
                Cell::from(format!("{}{}", signed_fit(pe_chg, 6 - pb as usize), if pb { "▲" } else { "" }))
                    .style(tint(pb, PUT_TINT, chg_style(pe_chg, GREEN).add_modifier(if pb { Modifier::BOLD } else { Modifier::empty() }))),
                Cell::from(short(pe_oi)).style(tint(pw, PUT_TINT, if pw { Style::new().bold() } else { Style::new() })),
                Cell::from(bar(pe_oi, max_oi, 4)).style(tint(pw, PUT_TINT, Style::new().fg(GREEN))),
                pcr_cell,
                zone_cell(i, r),
            ])
        }
    });

    let widths: Vec<Constraint> = if app.range_view {
        // two more columns (WL); on a narrower chain the @ %, PCR and zone columns go, in that order
        let (show_at, show_pcr, show_zone) = range_cols(area.width);
        let mut w = Vec::new();
        if show_at {
            w.push(Constraint::Length(4));
        }
        w.extend([6, 6, 6, 7, 8, 7, 6, 6, 6].map(Constraint::Length));
        if show_at {
            w.push(Constraint::Length(4));
        }
        if show_pcr {
            w.push(Constraint::Length(5));
        }
        if show_zone {
            w.push(Constraint::Min(14));
        }
        w
    } else {
        vec![
            Constraint::Length(4),
            Constraint::Length(6),
            Constraint::Length(6),
            Constraint::Length(7),
            Constraint::Length(8),
            Constraint::Length(7),
            Constraint::Length(6),
            Constraint::Length(6),
            Constraint::Length(4),
            Constraint::Length(5),
            // the zone column only when it fits; squeezing it would cut the ΔOI signs
            if area.width >= 68 + 3 + 14 { Constraint::Min(14) } else { Constraint::Length(0) },
        ]
    };
    let (head, kind): (Vec<&str>, &str) = if app.range_view {
        let (show_at, show_pcr, show_zone) = range_cols(area.width);
        let mut h = Vec::new();
        if show_at {
            h.push("CE @");
        }
        h.extend(["CE WL", "CE DL", "CE DH", "CE LTP", "STRIKE", "PE LTP", "PE DL", "PE DH", "PE WL"]);
        if show_at {
            h.push("PE @");
        }
        if show_pcr {
            h.push("  PCR");
        }
        if show_zone {
            h.push(" TOTAL OI · zones");
        }
        (h, " CHAIN · RANGE (g) WL 5-day low · DL/DH day · @0%=DL ")
    } else if app.greeks_view {
        (vec!["CE Θ", "CE Δ", "CE IV", "CE LTP", "STRIKE", "PE LTP", "PE IV", "PE Δ", "PE Θ", "  PCR", " TOTAL OI · zones"], " CHAIN · GREEKS (g) ")
    } else {
        (vec!["", "CE OI", "CE ΔOI", "CE LTP", "STRIKE", "PE LTP", "PE ΔOI", "PE OI", "", "  PCR", " TOTAL OI · zones"], " CHAIN · OI (g) ")
    };
    // Title says exactly where you are: "▶ 25950 PE · ATM−1 · LTP 124.35"
    let mut title = vec![Span::raw(kind)];
    if let (Some(r), Some(c)) = (app.rows.get(app.sel), app.selected()) {
        let off = app.sel as i64 - atm as i64;
        let ltp = app.ticks.get(&c.token).map(|t| t.ltp).unwrap_or(0.0);
        title.push(Span::styled(
            format!(
                " ▶ {:.0} {} · {} · LTP {ltp:.2} ",
                r.strike,
                if c.is_call { "CE" } else { "PE" },
                match off {
                    0 => "ATM".to_string(),
                    o if o > 0 => format!("ATM+{o}"),
                    o => format!("ATM{o}"),
                }
            ),
            Style::new().fg(Color::Black).bg(SELECT).bold(),
        ));
    }
    let title = Line::from(title);
    let table = Table::new(rows, widths)
        .header(Row::new(head).style(Style::new().fg(DIM).bold()))
        .column_spacing(1)
        .row_highlight_style(Style::new().bg(Color::Rgb(60, 35, 70)))
        .block(Block::bordered().title(title).title_bottom(zone_summary(app, &z)));
    // Keep the scroll position between frames: the list only scrolls when the selection
    // reaches the top/bottom edge. First frame (or after `a`): centre the selection.
    let visible = area.height.saturating_sub(3) as usize; // borders + header row
    let offset = app.chain_offset.get().unwrap_or(app.sel.saturating_sub(visible / 2));
    let mut state = TableState::default().with_offset(offset).with_selected(Some(app.sel));
    f.render_stateful_widget(table, area, &mut state);
    app.chain_offset.set(Some(state.offset())); // ratatui moved it only if the selection left the screen
}

fn kind_color(k: crate::buildup::Kind) -> Color {
    match k.up() {
        Some(true) => GREEN,
        Some(false) => RED,
        None => DIM,
    }
}

/// Rows of the PRICE + OI box: the future over 15 / 30 min, then today's reading for the
/// selected strike's call and put, in option-writer words.
fn price_oi_lines(app: &App, width: usize) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    for m in [15, 30] {
        let mut l = vec![Span::styled(format!(" {:<16}", format!("FUTURE  {m}m")), Style::new().fg(DIM))];
        match app.fut_buildup(m) {
            Some((k, dp, doi)) => {
                l.push(Span::styled(format!("{:<17}", k.label()), Style::new().fg(kind_color(k)).bold()));
                l.push(Span::styled(format!("{:<20}", format!("{dp:+.0} pts · OI {:+.1}%", doi * 100.0)), Style::new().fg(Color::White)));
                l.push(Span::styled(k.short_meaning(), Style::new().fg(DIM)));
            }
            None => l.push(Span::styled("building history…", Style::new().fg(DIM))),
        }
        out.push(Line::from(l));
    }
    if let Some(r) = app.rows.get(app.sel) {
        for (c, call) in [(&r.ce, true), (&r.pe, false)] {
            let mut l = vec![Span::styled(format!(" {:<16}", format!("{:.0} {} today", r.strike, if call { "CE" } else { "PE" })), Style::new().fg(DIM))];
            match app.opt_buildup(c) {
                Some((k, dp, doi, _)) => {
                    let (name, why) = crate::buildup::option_label(k, call);
                    // for an option, writers adding = red for calls (ceiling), green for puts (floor)
                    let col = match (k, call) {
                        (crate::buildup::Kind::Quiet, _) => DIM,
                        (crate::buildup::Kind::ShortBuildup, true) | (crate::buildup::Kind::ShortCovering, false) => RED,
                        (crate::buildup::Kind::ShortBuildup, false) | (crate::buildup::Kind::ShortCovering, true) => GREEN,
                        (crate::buildup::Kind::LongBuildup, c) | (crate::buildup::Kind::LongUnwinding, c) => if c { GREEN } else { RED },
                    };
                    l.push(Span::styled(format!("{name:<17}"), Style::new().fg(col).bold()));
                    l.push(Span::styled(format!("{:<20}", format!("{:+.0}% · OI {}", dp * 100.0, signed(doi))), Style::new().fg(Color::White)));
                    l.push(Span::styled(why.to_string(), Style::new().fg(DIM)));
                }
                None => l.push(Span::styled("waiting for price / OI…", Style::new().fg(DIM))),
            }
            out.push(Line::from(l));
        }
    }
    // each option's own base at this strike
    if let Some(r) = app.rows.get(app.sel) {
        // CE and PE on one line: drop the held count, then DH, until it fits (WL always stays)
        let parts = |sq: u8| -> Vec<(&str, String, bool)> {
            [(&r.ce, "CE"), (&r.pe, "PE")]
                .into_iter()
                .filter_map(|(c, name)| c.as_ref().map(|c| (name, app.base_text_fit(c, sq).unwrap_or_else(|| "–".into()), app.option_on_base(c).is_some())))
                .collect()
        };
        let len = |p: &[(&str, String, bool)]| 17 + p.iter().map(|(_, t, on)| 3 + t.chars().count() + if *on { 6 } else { 0 } + 2).sum::<usize>();
        let p = (0..=2).map(parts).find(|p| len(p) <= width + 2).unwrap_or_else(|| parts(2));
        let mut l = vec![Span::styled(format!(" {:<16}", "OPTION BASE"), Style::new().fg(DIM))];
        for (name, txt, on) in p {
            l.push(Span::styled(format!("{name} "), Style::new().fg(DIM)));
            l.push(Span::styled(format!("{txt}{}  ", if on { " ◀BASE" } else { "" }), Style::new().fg(if on { GOLD } else { Color::White })));
        }
        out.push(Line::from(l));
    }
    // bounce check at whichever OI zone is closer
    let pick = |sup: bool| app.bounce_check(sup).map(|(lvl, ch)| ((app.spot - lvl).abs(), sup, lvl, ch));
    if let Some((_, sup, lvl, ch)) = [pick(true), pick(false)].into_iter().flatten().min_by(|a, b| a.0.total_cmp(&b.0)) {
        let yes = ch.iter().filter(|c| c.1 == Some(true)).count();
        let known = ch.iter().filter(|c| c.1.is_some()).count();
        let verdict = match yes {
            y if y >= 4 => "BOUNCE LIKELY", // of 5 with both other indices loaded
            3 => "bounce possible",
            _ => "no bounce setup",
        };
        let mut l = vec![
            Span::styled(format!(" {:<16}", format!("BOUNCE @ {}", if sup { "SUP" } else { "RES" })), Style::new().fg(DIM)),
            Span::styled(format!("{lvl:.0} {yes}/{known} {verdict} "), Style::new().fg(if yes >= 3 { GOLD } else { DIM }).bold()),
        ];
        for (t, ok) in ch.iter().skip(1) {
            let (m, c) = match ok { Some(true) => ("✓", GREEN), Some(false) => ("✗", RED), None => ("·", DIM) };
            l.push(Span::styled(format!(" {m} {}", t.split(':').next().unwrap_or(t)), Style::new().fg(c)));
        }
        out.push(Line::from(l));
    }
    let _ = width;
    out
}

/// Bottom border of the chain: "S 25600–700 4.21Cr +1.6Cr │ R 26000 1.64Cr -61K ★SW 26001".
fn zone_summary(app: &App, z: &crate::zones::Zones) -> Line<'static> {
    let one = |zone: &Option<crate::zones::Zone>, tag: &str, color: Color| -> Vec<Span<'static>> {
        let Some(zn) = zone else {
            return vec![Span::styled(format!(" {tag} – "), Style::new().fg(DIM))];
        };
        let mut v = vec![
            Span::styled(format!(" {tag} {} ", zn.label()), Style::new().fg(Color::Black).bg(color).bold()),
            Span::styled(format!(" {}", short(zn.oi)), Style::new().fg(color).bold()),
            // today's OI change over the band: + writers still adding, − covering
            Span::styled(format!(" {}", signed(zn.chg)), Style::new().fg(if zn.chg > 0.0 { color } else { DIM })),
        ];
        let lt = crate::levels::near(&app.lt_levels, (zn.lo + zn.hi) / 2.0, (zn.hi - zn.lo) / 2.0 + 25.0);
        if let Some(l) = lt.first() {
            v.push(Span::styled(format!(" ★{}", l.short()), Style::new().fg(GOLD)));
        }
        v.push(Span::raw(" "));
        v
    };
    if z.max_total <= 0.0 {
        return Line::from(Span::styled(" zones: no OI on this day (modelled options) ", Style::new().fg(DIM)));
    }
    let mut spans = vec![Span::styled(" ZONES", Style::new().fg(DIM))];
    spans.extend(one(&z.support, "S", GREEN));
    spans.push(Span::styled("│", Style::new().fg(DIM)));
    spans.extend(one(&z.resist, "R", RED));
    Line::from(spans)
}

fn order_book(f: &mut Frame, area: Rect, app: &App) {
    let Some(c) = app.selected() else {
        f.render_widget(Block::bordered().title(" ORDER BOOK "), area);
        return;
    };
    let tick = app.ticks.get(&c.token).cloned().unwrap_or_default();
    let max_qty = tick.bids.iter().chain(tick.asks.iter()).map(|l| l.qty).max().unwrap_or(0) as f64;
    let mine: Vec<_> = app.orders.iter().filter(|o| o.symbol == c.symbol).collect();

    // Marks a level if one of YOUR open orders sits at that price.
    let you_at = |price: f64| {
        mine.iter()
            .filter(|o| (o.price - price).abs() < 0.001)
            .map(|o| format!("◀ YOU {} {}", if o.is_buy { "BUY" } else { "SELL" }, o.pending))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let level_row = |l: &Level, color: Color| {
        Row::new(vec![
            Cell::from(Line::from(format!("{}", l.orders)).right_aligned()).style(Style::new().fg(DIM)),
            Cell::from(Line::from(format!("{}", l.qty)).right_aligned()),
            Cell::from(Line::from(format!("{}", l.qty / c.lot.max(1))).right_aligned()).style(Style::new().fg(DIM)),
            Cell::from(Line::from(format!("{:.2}", l.price)).right_aligned()).style(Style::new().fg(color).bold()),
            Cell::from(bar(l.qty as f64, max_qty, 12)).style(Style::new().fg(color)),
            Cell::from(you_at(l.price)).style(Style::new().fg(Color::Cyan).bold()),
        ])
    };

    let mut rows: Vec<Row> = tick.asks.iter().rev().map(|l| level_row(l, RED)).collect();
    let spread = tick.asks[0].price - tick.bids[0].price;
    rows.push(Row::new(vec![
        Cell::from(""),
        Cell::from(""),
        Cell::from(""),
        Cell::from(Line::from(format!("─ {spread:.2} ─")).right_aligned()).style(Style::new().fg(GOLD)),
        Cell::from(Span::styled(format!("LTP {:.2}", tick.ltp), Style::new().fg(DIM))),
        Cell::from(""),
    ]));
    rows.extend(tick.bids.iter().map(|l| level_row(l, GREEN)));

    let chg = tick.ltp - tick.close;
    let title = format!(
        " {} │ LTP {:.2} ({:+.2}) │ lot {} │ vol {} ",
        c.symbol, tick.ltp, chg, c.lot, short(tick.volume as f64)
    );
    let widths = [
        Constraint::Length(5),
        Constraint::Length(8),
        Constraint::Length(5),
        Constraint::Length(9),
        Constraint::Length(13),
        Constraint::Min(10),
    ];
    // columns: orders · qty · lots · price · size bar · your orders
    let greeks = match app.greeks(&Some(c.clone())) {
        Some(g) => format!(
            " IV {:.1}% · Δ {:+.2} · Θ {:.1}/day (₹{:.0} per lot) · Vega {:.1} · Γ {:.4} ",
            g.iv * 100.0,
            g.delta,
            g.theta_day,
            g.theta_day * c.lot as f64,
            g.vega,
            g.gamma
        ),
        None => " IV/Greeks: waiting for a valid price ".into(),
    };
    let block = Block::bordered()
        .title(title)
        .title_bottom(Line::from(greeks).style(Style::new().fg(GOLD)));
    f.render_widget(Table::new(rows, widths).block(block), area);
}

fn liquidity(f: &mut Frame, area: Rect, app: &App) {
    let Some(c) = app.selected() else { return };
    let t = app.ticks.get(&c.token).cloned().unwrap_or_default();
    let want = app.lots * c.lot;

    // Whole-book imbalance: who is waiting more, buyers or sellers?
    let total = (t.buy_qty + t.sell_qty).max(1) as f64;
    let buy_pct = t.buy_qty as f64 / total * 100.0;
    let width = 20usize;
    let filled = ((buy_pct / 100.0) * width as f64).round() as usize;

    let top5_bid: u32 = t.bids.iter().map(|l| l.qty).sum();
    let top5_ask: u32 = t.asks.iter().map(|l| l.qty).sum();

    let impact = |levels: &[Level; 5], is_buy: bool| -> Line {
        let (avg, got, used) = sweep(levels, want);
        let best = levels[0].price;
        if got == 0 {
            return Line::from(" no liquidity");
        }
        let slip = (if is_buy { avg - best } else { best - avg }).max(0.0);
        let color = if got < want { RED } else if slip > 0.0 { GOLD } else { GREEN };
        let mut text = format!(
            " avg {avg:.2}  slip {slip:.2} (₹{:.0})  {used} lvl",
            slip * got as f64
        );
        if got < want {
            text.push_str(&format!("  ⚠ only {} lots in top 5", got / c.lot.max(1)));
        }
        Line::from(vec![
            Span::styled(if is_buy { " MKT BUY " } else { " MKT SELL" }, Style::new().fg(if is_buy { GREEN } else { RED }).bold()),
            Span::styled(text, Style::new().fg(color)),
        ])
    };

    let lines = vec![
        Line::from(vec![
            Span::raw(" Spread "),
            Span::styled(
                format!(
                    "{:.2} ({:.2}%)",
                    t.asks[0].price - t.bids[0].price,
                    if t.ltp > 0.0 { (t.asks[0].price - t.bids[0].price) / t.ltp * 100.0 } else { 0.0 }
                ),
                Style::new().bold(),
            ),
            Span::styled(format!("   OI {}", short(t.oi as f64)), Style::new().fg(DIM)),
            Span::raw(format!(
                "   Top-5 bids {} lots · asks {} lots",
                top5_bid / c.lot.max(1),
                top5_ask / c.lot.max(1)
            )),
        ]),
        Line::from(vec![
            Span::raw(" Book  "),
            Span::styled("█".repeat(filled), Style::new().fg(GREEN)),
            Span::styled("█".repeat(width - filled.min(width)), Style::new().fg(RED)),
            Span::raw(format!(" buyers {buy_pct:.0}%  ({} vs {})", short(t.buy_qty as f64), short(t.sell_qty as f64))),
        ]),
        impact(&t.asks, true),
        impact(&t.bids, false),
    ];
    f.render_widget(
        Paragraph::new(lines).block(Block::bordered().title(format!(" LIQUIDITY · if you hit MARKET for {} lots ({} qty)  [+/- ]/[ ] ", app.lots, want))),
        area,
    );
}

fn my_orders(f: &mut Frame, area: Rect, app: &App) {
    let rows: Vec<Row> = app
        .orders
        .iter()
        .map(|o| {
            Row::new(vec![
                Cell::from(o.symbol.clone()),
                Cell::from(if o.is_buy { "BUY" } else { "SELL" }).style(Style::new().fg(if o.is_buy { GREEN } else { RED }).bold()),
                Cell::from(format!("{}/{}", o.pending, o.qty)),
                // stop-loss orders show their trigger too: "95.00 ⚑94.50"
                Cell::from(if o.trigger > 0.0 { format!("{:.2} ⚑{:.2}", o.price, o.trigger) } else { format!("{:.2}", o.price) }),
                Cell::from(o.status.clone()).style(Style::new().fg(DIM)),
            ])
        })
        .collect();
    let widths = [
        Constraint::Length(18),
        Constraint::Length(4),
        Constraint::Length(10),
        Constraint::Length(14),
        Constraint::Min(6),
    ];
    let head = Row::new(["symbol", "side", "pend/qty", "price", "status"]).style(Style::new().fg(DIM));
    let block = Block::bordered().title(" MY OPEN ORDERS · C cancels the selected option's · then a = all ");
    if rows.is_empty() {
        f.render_widget(Paragraph::new(" No open orders").style(Style::new().fg(DIM)).block(block), area);
    } else {
        f.render_widget(Table::new(rows, widths).header(head).block(block), area);
    }
}

#[cfg(test)]
mod fit_tests {
    #[test]
    fn big_oi_changes_keep_their_sign_in_six_columns() {
        assert_eq!(super::signed_fit(2.21e7, 6), "+2.2Cr");
        assert_eq!(super::signed_fit(-1.34e7, 6), "-1.3Cr");
        assert_eq!(super::signed_fit(2.21e7, 5), "+2Cr");
        assert_eq!(super::signed_fit(79.8e5, 6), "+79.8L");
        assert_eq!(super::signed_fit(5_000.0, 6), "+5.0K");
    }
}

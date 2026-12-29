//! GLANCE view (press v until it says GLANCE): a one-screen dashboard for trading without
//! reading every panel. Price, a direction verdict built from simple votes, a plain-English
//! summary, the support / resistance map with distances, and the few numbers that matter.

use crate::buildup::Kind;
use crate::ui::{inr, short, signed};
use crate::App;
use ratatui::{prelude::*, widgets::*};

const RED: Color = Color::Rgb(235, 90, 90);
const GREEN: Color = Color::Rgb(80, 210, 120);
const DIM: Color = Color::DarkGray;
const GOLD: Color = Color::Rgb(240, 200, 80);

/// Backtest numbers for the summary (reports/glance-stats.json, made by `glance_validate`).
fn stats() -> &'static Option<serde_json::Value> {
    static S: std::sync::OnceLock<Option<serde_json::Value>> = std::sync::OnceLock::new();
    S.get_or_init(|| crate::home::report("glance-stats.json"))
}

/// Past results for this window + label / plan: what NIFTY did next (w and 2w minutes later).
pub fn proof_w(w: i64, kind: &str, key: &str) -> Option<String> {
    let b = stats().as_ref()?.get("windows")?.get(w.to_string())?.get(kind)?.get(key)?;
    let n = b["n"].as_u64()?;
    let wl = win_label(w);
    let w2 = win_label(w * 2);
    let w2 = if w2 == "?" { format!("{}m", w * 2) } else { w2.to_string() };
    (n >= 20).then(|| {
        format!(
            "BACKTEST {wl} ({n} past minutes like this): next {wl} {:+.1} pts, next {w2} {:+.1} pts · went its way {:.0}% · moved ±{:.0}+ up {:.0}% / down {:.0}%",
            b["avg1"].as_f64().unwrap_or(0.0),
            b["avg2"].as_f64().unwrap_or(0.0),
            b["hit"].as_f64().unwrap_or(0.0) * 100.0,
            b["big"].as_f64().unwrap_or(0.0),
            b["up"].as_f64().unwrap_or(0.0) * 100.0,
            b["down"].as_f64().unwrap_or(0.0) * 100.0
        )
    })
}

/// " DIRECTION · 2m 5m [15m] 30m 1h (t) " as styled spans.
pub fn win_strip(app: &App) -> Line<'static> {
    let mut spans = vec![Span::raw(" DIRECTION · window ")];
    for (i, w) in WINDOWS.iter().enumerate() {
        let l = win_label(*w);
        spans.push(if i == app.glance_win { Span::styled(format!("[{l}]"), Style::new().fg(Color::Black).bg(GOLD).bold()) } else { Span::styled(format!(" {l} "), Style::new().fg(DIM)) });
    }
    spans.push(Span::styled(" t ", Style::new().fg(DIM)));
    Line::from(spans)
}

/// The window selected with `t` (minutes).
pub fn win(app: &App) -> i64 {
    WINDOWS[app.glance_win.min(WINDOWS.len() - 1)]
}

/// One reason pushing the bias up (+1), down (−1) or neither (0).
pub struct Vote {
    pub name: &'static str,
    pub dir: i8,
    pub why: String,
}

/// Spot change over the last `mins` minutes, from the chart samples.
fn spot_move(app: &App, mins: i64) -> Option<f64> {
    let (t_now, now) = *app.spot_hist.back()?;
    let past = app.spot_hist.iter().rev().find(|(t, _)| t_now - t >= mins * 60)?;
    Some(now - past.1)
}

/// Futures VWAP from today's 1-minute bars.
pub(crate) fn fut_vwap(app: &App) -> Option<(f64, f64)> {
    let (mut pv, mut v) = (0.0, 0.0);
    for b in &app.fut_bars {
        pv += (b.h + b.l + b.c) / 3.0 * b.vol as f64;
        v += b.vol as f64;
    }
    let last = app.fut_bars.last()?.c;
    (v > 0.0).then(|| (last, pv / v))
}

/// Time windows for GLANCE / VOLUME (minutes); `t` cycles them in those views.
pub const WINDOWS: [i64; 5] = [2, 5, 15, 30, 60];
// 1h: the only window where following the label made money in glance_validate (61 days)
pub const DEFAULT_WIN: usize = 4;

pub fn win_label(w: i64) -> &'static str {
    match w {
        2 => "2m",
        5 => "5m",
        15 => "15m",
        30 => "30m",
        60 => "1h",
        _ => "?",
    }
}

/// (short trend name, its minutes, long trend name, its minutes, price+OI name)
fn win_names(w: i64) -> (&'static str, i64, &'static str, i64, &'static str) {
    match w {
        2 => ("Trend 2 min", 2, "Trend 8 min", 8, "Price + OI 2m"),
        5 => ("Trend 5 min", 5, "Trend 20 min", 20, "Price + OI 5m"),
        30 => ("Trend 30 min", 30, "Trend 2 hours", 120, "Price + OI 30m"),
        60 => ("Trend 1 hour", 60, "Trend 4 hours", 240, "Price + OI 1h"),
        _ => ("Trend 15 min", 15, "Trend 1 hour", 60, "Price + OI 15m"),
    }
}

/// Votes for the window selected with `t`.
pub fn votes(app: &App) -> Vec<Vote> {
    votes_w(app, WINDOWS[app.glance_win.min(WINDOWS.len() - 1)])
}

/// Votes over a `w`-minute window: a move needs ≈ 10 pts per 15 min, scaled by √time.
pub fn votes_w(app: &App, w: i64) -> Vec<Vote> {
    let mut out = Vec::new();
    let (n1, m1, n2, m2, npo) = win_names(w);
    let need = |mins: i64| crate::pts(10.0) * (mins as f64 / 15.0).sqrt();
    let pts = crate::pts(10.0);
    for (name, mins) in [(n1, m1), (n2, m2)] {
        if let Some(d) = spot_move(app, mins) {
            let th = need(mins);
            let dir = if d > th { 1 } else if d < -th { -1 } else { 0 };
            out.push(Vote { name, dir, why: format!("{d:+.0} pts (needs ±{th:.0})") });
        }
    }
    if let Some((last, vw)) = fut_vwap(app) {
        let gap = last - vw;
        let dir = if gap > pts / 2.0 { 1 } else if gap < -pts / 2.0 { -1 } else { 0 };
        out.push(Vote { name: "Future vs VWAP", dir, why: format!("{} VWAP by {:.0}", if gap >= 0.0 { "above" } else { "below" }, gap.abs()) });
    }
    let closes: Vec<f64> = app.fut_bars.iter().map(|b| b.c).collect();
    if closes.len() >= 50 {
        let (e20, e50) = (crate::signals::ema(&closes, 20), crate::signals::ema(&closes, 50));
        let (a, b) = (*e20.last().unwrap(), *e50.last().unwrap());
        let dir = if a > b + pts / 4.0 { 1 } else if a < b - pts / 4.0 { -1 } else { 0 };
        out.push(Vote { name: "EMA 20 vs 50", dir, why: format!("20 {} 50 ({:+.0})", if a >= b { "above" } else { "below" }, a - b) });
    }
    if let Some((k, dp, doi)) = app.fut_buildup(w.max(2)) {
        let dir = match k {
            Kind::LongBuildup | Kind::ShortCovering => 1,
            Kind::ShortBuildup | Kind::LongUnwinding => -1,
            Kind::Quiet => 0,
        };
        out.push(Vote { name: npo, dir, why: format!("{} {dp:+.0} pts OI {:+.1}%", k.label(), doi * 100.0) });
    }
    if app.sig.ind_factors {
        for (name, d, why) in app.indicators() {
            let name: &'static str = match name.as_str() {
                "EMA 9/21 15m" => "EMA 9/21 15m",
                "RSI 55/45 momentum 3m" => "RSI 14 3m",
                "Supertrend 10,3 15m" => "Supertrend 15m",
                _ => "indicator",
            };
            out.push(Vote { name, dir: d, why });
        }
    }
    let pcr = app.pcr();
    if pcr > 0.0 {
        let dir = if pcr >= 1.2 { 1 } else if pcr <= 0.8 { -1 } else { 0 };
        out.push(Vote { name: "PCR (range)", dir, why: format!("{pcr:.2} {}", match dir { 1 => "put writers support", -1 => "call writers cap", _ => "balanced" }) });
    }
    out
}

/// Confluence strength: agreeing votes COMPOUND. net = ups − downs, strength = ±(2^|net| − 1):
/// 1 vote → 1, 2 → 3, 3 → 7, 4 → 15, 5 → 31, 6 → 63. A vote the other way cancels one.
pub fn strength(v: &[Vote]) -> i32 {
    let net: i32 = v.iter().map(|x| x.dir as i32).sum();
    net.signum() * ((1 << net.unsigned_abs().min(6)) - 1)
}

/// (word, colour, strength, of)
pub fn bias(v: &[Vote]) -> (&'static str, Color, i32, usize) {
    let st = strength(v);
    let (w, c) = match st {
        s if s >= 7 => ("STRONG UP ▲▲", GREEN),
        s if s >= 3 => ("UP ▲", GREEN),
        s if s <= -7 => ("STRONG DOWN ▼▼", RED),
        s if s <= -3 => ("DOWN ▼", RED),
        _ => ("SIDEWAYS ◀▶", GOLD),
    };
    (w, c, st, v.len())
}

/// A few plain sentences: where we are, what is likely, what would change it.
pub fn summary(app: &App) -> Vec<String> {
    let v = votes(app);
    let (word, _, s, n) = bias(&v);
    let z = app.oi_zones();
    let spot = app.spot;
    let mut out = Vec::new();
    let ups: Vec<&str> = v.iter().filter(|x| x.dir > 0).map(|x| x.name).collect();
    let downs: Vec<&str> = v.iter().filter(|x| x.dir < 0).map(|x| x.name).collect();
    out.push(format!(
        "Direction {} (strength {s:+} from {n} votes, agreement compounds). Up: {}. Down: {}.",
        word.trim_end_matches(|c: char| !c.is_alphabetic()).trim(),
        if ups.is_empty() { "none".into() } else { ups.join(", ") },
        if downs.is_empty() { "none".into() } else { downs.join(", ") }
    ));
    let (sup, res) = (z.support.clone(), z.resist.clone());
    match (&sup, &res) {
        (Some(su), Some(re)) => out.push(format!(
            "Range: support {} ({:.0} pts below) to resistance {} ({:.0} pts above).",
            su.label(),
            (spot - su.hi).max(0.0),
            re.label(),
            (re.lo - spot).max(0.0)
        )),
        _ => out.push("No OI zones yet (needs the option chain's OI).".into()),
    }
    let strength = |chg: f64| if chg > 0.0 { "writers ADDING, stronger" } else if chg < 0.0 { "writers LEAVING, weaker" } else { "flat" };
    if let Some(su) = &sup {
        out.push(format!("Support {}: {} {} today, {}.", su.label(), short(su.oi), signed(su.chg), strength(su.chg)));
    }
    if let Some(re) = &res {
        out.push(format!("Resistance {}: {} {} today, {}.", re.label(), short(re.oi), signed(re.chg), strength(re.chg)));
    }
    if let Some(mp) = app.max_pain() {
        let d = mp - spot;
        if d.abs() > crate::pts(30.0) {
            out.push(format!("Max pain {mp:.0} is {:.0} pts {}: near expiry price is often pulled toward it.", d.abs(), if d > 0.0 { "above" } else { "below" }));
        } else {
            out.push(format!("Price is near max pain {mp:.0} ({d:+.0}): expect chop around it."));
        }
    }
    let near = |a: f64, b: f64| (a - b).abs() <= crate::pts(25.0);
    if let Some(su) = &sup {
        if spot <= su.hi + crate::pts(25.0) {
            out.push(format!("AT SUPPORT now. Bounce needs buyers: watch the put OI there and the 15m reading. Below {:.0} it is broken.", su.lo - crate::pts(15.0)));
        }
    }
    if let Some(re) = &res {
        if spot >= re.lo - crate::pts(25.0) {
            out.push(format!("AT RESISTANCE now. Rejection needs sellers: watch the call OI there. Above {:.0} it is broken.", re.hi + crate::pts(15.0)));
        }
    }
    let (code, plan) = plan(app, s);
    let label: String = word.split_whitespace().filter(|w| w.chars().any(|c| c.is_alphabetic())).collect::<Vec<_>>().join(" ");
    let mut plan = plan;
    if let Some(p) = proof_w(win(app), "plans", &code.to_string()) {
        plan.push_str(&format!("\n   {p}"));
    }
    if let Some(p) = proof_w(win(app), "labels", &label) {
        out.insert(1, format!("{label}: {p}"));
    }
    out.insert(1, plan);
    let (below, above) = crate::levels::around(&app.lt_levels, spot);
    if let Some(l) = below.filter(|l| near(l.price, spot) || spot - l.price < crate::pts(80.0)) {
        out.push(format!("Long-term {} {:.0} just below ({}).", l.tf, l.price, l.what));
    }
    if let Some(l) = above.filter(|l| l.price - spot < crate::pts(80.0)) {
        out.push(format!("Long-term {} {:.0} just above ({}).", l.tf, l.price, l.what));
    }
    out
}


/// The PLAN: direction (strength) + location (at a zone or in open space).
/// Code: 1 trend down INTO support · 2 trend up INTO resistance · 3 buyers at support ·
/// 4 sellers at resistance · 5 up-trend in open space · 6 down-trend in open space · 0 no side.
pub fn plan(app: &App, s: i32) -> (u8, String) {
    let z = app.oi_zones();
    let spot = app.spot;
    let at_sup = z.support.as_ref().is_some_and(|su| spot <= su.hi + crate::pts(25.0));
    let at_res = z.resist.as_ref().is_some_and(|re| spot >= re.lo - crate::pts(25.0));
    let (code, txt) = match (s, at_sup, at_res) {
        (s, true, _) if s <= -3 => (1, "PLAN: trend DOWN into support. Don't sell late into the floor: wait. Hold + 15m turning = bounce; a close below = next leg down."),
        (s, _, true) if s >= 3 => (2, "PLAN: trend UP into resistance. Don't chase the buy here: wait. Rejection = pullback; a close above = breakout."),
        (s, true, _) if s >= 1 => (3, "PLAN: buyers in control AT support: bounce setups favoured, exit if it closes below the zone."),
        (s, _, true) if s <= -1 => (4, "PLAN: sellers in control AT resistance: rejection setups favoured, exit if it closes above the zone."),
        (s, _, _) if s >= 3 => (5, "PLAN: up-trend in open space: buy dips toward VWAP / support, not spikes. Target the resistance zone."),
        (s, _, _) if s <= -3 => (6, "PLAN: down-trend in open space: sell rallies toward VWAP / resistance. Target the support zone."),
        _ => (0, "PLAN: no clear side. Trade only at the zone edges, or wait."),
    };
    (code, txt.to_string())
}

pub fn draw(f: &mut Frame, area: Rect, app: &App) {
    let [top, mid, bottom] = Layout::vertical([Constraint::Length(5), Constraint::Min(14), Constraint::Length(11)]).areas(area);
    let v = votes(app);
    let (word, col, s, n) = bias(&v);

    // ── top: price · bias · key numbers ──
    let [price_a, bias_a, nums_a] =
        Layout::horizontal([Constraint::Percentage(30), Constraint::Percentage(30), Constraint::Percentage(40)]).areas(top);
    let chg = app.spot - app.spot_close;
    let pct = if app.spot_close > 0.0 { chg / app.spot_close * 100.0 } else { 0.0 };
    let c = if chg >= 0.0 { GREEN } else { RED };
    let (hi, lo) = app.spot_hist.iter().fold((f64::MIN, f64::MAX), |a, x| (a.0.max(x.1), a.1.min(x.1)));
    f.render_widget(
        Paragraph::new(vec![
            Line::from(Span::styled(format!("{:.2}", app.spot), Style::new().fg(c).bold())).centered(),
            Line::from(Span::styled(format!("{}{:.2} ({:+.2}%)", if chg >= 0.0 { "▲ +" } else { "▼ " }, chg, pct), Style::new().fg(c))).centered(),
            Line::from(Span::styled(
                if hi > lo { format!("day H {hi:.0} · L {lo:.0}") } else { String::new() },
                Style::new().fg(DIM),
            ))
            .centered(),
        ])
        .block(Block::bordered().title(format!(" {} · {} · GLANCE (v) ", crate::idx().name, app.mode))),
        price_a,
    );
    f.render_widget(
        Paragraph::new(vec![
            Line::from(Span::styled(format!(" {word} "), Style::new().fg(Color::Black).bg(col).bold())).centered(),
            Line::from(Span::styled(format!("strength {s:+} (max ±{}) · {n} votes", (1 << n.min(6)) - 1), Style::new().fg(col))).centered(),
            Line::from(Span::styled(
                format!("{} up · {} down · {} flat", v.iter().filter(|x| x.dir > 0).count(), v.iter().filter(|x| x.dir < 0).count(), v.iter().filter(|x| x.dir == 0).count()),
                Style::new().fg(DIM),
            ))
            .centered(),
        ])
        .block(Block::bordered().border_style(Style::new().fg(col)).title(win_strip(app))),
        bias_a,
    );
    let pcr = app.pcr();
    let iv = app.atm_iv().map(|x| format!("{:.1}%", x * 100.0)).unwrap_or("–".into());
    let ivp = app.vix_ivp().map(|(p, _, _)| format!("{p:.0}%")).unwrap_or("–".into());
    let (cw, pw) = app.oi_walls();
    let fmt = |x: Option<f64>| x.map(|v| format!("{v:.0}")).unwrap_or("–".into());
    let kv = |k: &str, val: String, col: Color| vec![Span::styled(format!("{k} "), Style::new().fg(DIM)), Span::styled(format!("{val}   "), Style::new().fg(col).bold())];
    let mut l1 = kv("MAX PAIN ◆", fmt(app.max_pain()), GOLD);
    l1.extend(kv("PCR", format!("{pcr:.2}"), if pcr >= 1.0 { GREEN } else { RED }));
    l1.extend(kv("ATM IV", iv, Color::White));
    l1.extend(kv("IVP", ivp, Color::White));
    let mut l2 = kv("CALL WALL", fmt(cw), RED);
    l2.extend(kv("PUT WALL", fmt(pw), GREEN));
    l2.extend(kv("P&L", inr(app.day_pnl()), if app.day_pnl() >= 0.0 { GREEN } else { RED }));
    let (ce_chg, pe_chg) = app.oi_change_in_range();
    let mut l3 = kv("ΔOI today  calls", signed(ce_chg), RED);
    l3.extend(kv("puts", signed(pe_chg), GREEN));
    l3.push(Span::styled(
        if pe_chg > ce_chg { "puts busier → floor" } else { "calls busier → lid" },
        Style::new().fg(if pe_chg > ce_chg { GREEN } else { RED }),
    ));
    f.render_widget(Paragraph::new(vec![Line::from(l1), Line::from(l2), Line::from(l3)]).block(Block::bordered().title(" KEY NUMBERS ")), nums_a);

    // ── middle: votes + summary  |  level map ──
    let [left, right] = Layout::horizontal([Constraint::Percentage(55), Constraint::Percentage(45)]).areas(mid);
    // indicators shown as info (not voting) unless IND_FACTORS=1 made them votes
    let mut info: Vec<(String, i8, String)> = if app.sig.ind_factors { Vec::new() } else { app.indicators() };
    if let Some((d, why)) = app.ema1320() {
        info.insert(0, ("EMA 13/20 3m".into(), d, why));
    }
    let [votes_a, sum_a] = Layout::vertical([Constraint::Length((v.len() + info.len()) as u16 + 2), Constraint::Min(4)]).areas(left);
    let mut vote_lines: Vec<Line> = v
        .iter()
        .map(|x| {
            let (sym, c) = match x.dir {
                1 => ("▲ UP  ", GREEN),
                -1 => ("▼ DOWN", RED),
                _ => ("◀▶ –  ", DIM),
            };
            Line::from(vec![
                Span::styled(format!(" {:<16}", x.name), Style::new().fg(Color::White)),
                Span::styled(format!("{sym}  "), Style::new().fg(c).bold()),
                Span::styled(x.why.clone(), Style::new().fg(DIM)),
            ])
        })
        .collect();
    for (name, d, why) in &info {
        let (sym, c) = match d {
            1 => ("▲ up  ", GREEN),
            -1 => ("▼ down", RED),
            _ => ("◀▶ –  ", DIM),
        };
        vote_lines.push(Line::from(vec![
            Span::styled(format!(" {:<16}", name.replace("55/45 momentum", "14").replace("Supertrend 10,3", "Supertrend")), Style::new().fg(DIM)),
            Span::styled(format!("{sym}  "), Style::new().fg(c)),
            Span::styled(format!("{why} · info, not voting"), Style::new().fg(DIM).italic()),
        ]));
    }
    f.render_widget(Paragraph::new(vote_lines).block(Block::bordered().title(" WHY · each vote · grey = indicator info ")), votes_a);
    let mut sum_lines: Vec<Line> = Vec::new();
    for s in summary(app) {
        let mut parts = s.split('\n');
        let first = parts.next().unwrap_or_default().to_string();
        if first.starts_with("PLAN") {
            sum_lines.push(Line::from(Span::styled(format!(" ➜ {first}"), Style::new().fg(GOLD).bold())));
        } else if first.contains("BACKTEST") {
            sum_lines.push(Line::from(Span::styled(format!(" ≈ {first}"), Style::new().fg(Color::Rgb(150, 190, 255)))));
        } else {
            sum_lines.push(Line::from(format!(" • {first}")));
        }
        for p in parts {
            sum_lines.push(Line::from(Span::styled(format!(" {p}"), Style::new().fg(Color::Rgb(150, 190, 255)))));
        }
    }
    f.render_widget(
        Paragraph::new(sum_lines)
            .wrap(Wrap { trim: false })
            .block(Block::bordered().border_style(Style::new().fg(GOLD)).title(Span::styled(" SUMMARY · in plain words ", Style::new().fg(GOLD).bold()))),
        sum_a,
    );
    let [map_a, strikes_a] = Layout::vertical([Constraint::Min(6), Constraint::Length(15)]).areas(right);
    level_map(f, map_a, app);
    near_strikes(f, strikes_a, app);

    // ── bottom: now (signal / bot / positions) | chart ──
    let [now_a, chart_a] = Layout::horizontal([Constraint::Percentage(40), Constraint::Percentage(60)]).areas(bottom);
    let now = crate::now().timestamp_millis();
    let mut lines = Vec::new();
    match app.sig.log.first() {
        Some(sg) => {
            let age = (now - sg.at) / 60_000;
            let c = if sg.buy_call { GREEN } else { RED };
            lines.push(Line::from(vec![
                Span::raw(" Last signal "),
                Span::styled(format!("{} · {}", sg.side(), sg.strategy.name()), Style::new().fg(c).bold()),
                Span::styled(format!(" · score {} · {age} min ago", sg.score), Style::new().fg(DIM)),
            ]));
            lines.push(Line::from(Span::styled(format!(" exit if NIFTY {:.0} · target {:.0}", sg.invalid, sg.target), Style::new().fg(DIM))));
        }
        None => lines.push(Line::from(Span::styled(" No signal yet today.", Style::new().fg(DIM)))),
    }
    lines.push(Line::from(vec![
        Span::raw(" 🤖 Optimus "),
        if app.bot.on { Span::styled("ON", Style::new().fg(GREEN).bold()) } else { Span::styled("off (O)", Style::new().fg(DIM)) },
        Span::raw(format!("  · trades today {}", app.bot.trades.len())),
    ]));
    let open: Vec<String> = app
        .trade
        .positions
        .iter()
        .filter(|p| p.qty != 0)
        .map(|p| format!("{} {}{}", p.symbol.trim_start_matches(crate::idx().name), if p.qty > 0 { "+" } else { "" }, p.qty / p.lot.max(1) as i64))
        .collect();
    lines.push(Line::from(format!(" Positions: {}", if open.is_empty() { "none".into() } else { open.join(" · ") })));
    lines.push(Line::from(Span::styled(" v next view · i signals · O optimus · P payoff · ? help", Style::new().fg(DIM))));
    f.render_widget(Paragraph::new(lines).block(Block::bordered().title(" NOW ")), now_a);
    crate::ui::spot_chart(f, chart_a, app);
}

/// ±5 strikes around ATM, low → high like the chain: OI, today's change, PCR, tags.
fn near_strikes(f: &mut Frame, area: Rect, app: &App) {
    let atm = app.atm_index();
    let z = app.oi_zones();
    let mp = app.max_pain();
    let lo = atm.saturating_sub(5);
    let hi = (atm + 5).min(app.rows.len().saturating_sub(1));
    let mut lines = vec![Line::from(Span::styled(
        format!(" {:>7} {:>8} {:>7} {:>8} {:>7} {:>6}  ", "STRIKE", "CALL OI", "Δ", "PUT OI", "Δ", "PCR"),
        Style::new().fg(DIM),
    ))];
    for i in lo..=hi {
        let r = &app.rows[i];
        let (c, p) = (app.oi(&r.ce), app.oi(&r.pe));
        let (dc, dp) = (app.oi_change(&r.ce), app.oi_change(&r.pe));
        let pcr = if c > 0.0 { p / c } else { 0.0 };
        let pc = if pcr >= 1.3 { GREEN } else if pcr > 0.0 && pcr <= 0.7 { RED } else { Color::White };
        let mut tags = Vec::new();
        if i == atm {
            tags.push(Span::styled(" ATM", Style::new().fg(GOLD).bold()));
        }
        if Some(r.strike) == mp {
            tags.push(Span::styled(" ◆", Style::new().fg(GOLD)));
        }
        if z.support.as_ref().is_some_and(|s| s.contains(r.strike)) {
            tags.push(Span::styled(" S", Style::new().fg(GREEN).bold()));
        }
        if z.resist.as_ref().is_some_and(|s| s.contains(r.strike)) {
            tags.push(Span::styled(" R", Style::new().fg(RED).bold()));
        }
        let st = if i == atm { Style::new().fg(GOLD).bold() } else { Style::new().bold() };
        let mut spans = vec![
            Span::styled(format!(" {:>7.0}", r.strike), st),
            Span::styled(format!(" {:>8}", short(c)), Style::new().fg(RED)),
            Span::styled(format!(" {:>7}", signed(dc)), Style::new().fg(if dc > 0.0 { RED } else { DIM })),
            Span::styled(format!(" {:>8}", short(p)), Style::new().fg(GREEN)),
            Span::styled(format!(" {:>7}", signed(dp)), Style::new().fg(if dp > 0.0 { GREEN } else { DIM })),
            Span::styled(format!(" {:>6}", if pcr > 0.0 { format!("{pcr:.2}") } else { "–".into() }), Style::new().fg(pc).bold()),
        ];
        spans.extend(tags);
        lines.push(Line::from(spans));
        // spot sits between this strike and the next one
        if let Some(n) = app.rows.get(i + 1) {
            if app.spot >= r.strike && app.spot < n.strike && i < hi {
                lines.push(Line::from(Span::styled(format!(" ◀ NIFTY {:.2}", app.spot), Style::new().fg(Color::Black).bg(Color::White).bold())));
            }
        }
    }
    f.render_widget(Paragraph::new(lines).block(Block::bordered().title(" STRIKES ±5 · low → high · OI · today's Δ · PCR ")), area);
}

/// Price map: every level that matters, sorted by price, with distance from spot.
fn level_map(f: &mut Frame, area: Rect, app: &App) {
    let spot = app.spot;
    let z = app.oi_zones();
    // (price, tag, text, colour)
    let mut items: Vec<(f64, String, String, Color)> = Vec::new();
    if let Some(r) = &z.resist {
        items.push((r.hi, "R ZONE".into(), format!("{} · calls {} {}", r.label(), short(r.oi), signed(r.chg)), RED));
    }
    if let Some(s) = &z.support {
        items.push((s.lo, "S ZONE".into(), format!("{} · puts {} {}", s.label(), short(s.oi), signed(s.chg)), GREEN));
    }
    if let Some(mp) = app.max_pain() {
        items.push((mp, "MAX PAIN ◆".into(), String::new(), GOLD));
    }
    for h in &z.hot {
        if z.resist.as_ref().is_some_and(|r| r.contains(*h)) || z.support.as_ref().is_some_and(|s| s.contains(*h)) {
            continue;
        }
        items.push((*h, "HOT ★".into(), "top total OI".into(), GOLD));
    }
    let (below, above) = crate::levels::around(&app.lt_levels, spot);
    for l in [below, above].into_iter().flatten() {
        items.push((l.price, format!("{} level", l.tf), l.what.clone(), Color::Rgb(180, 140, 255)));
    }
    let (sup, res) = crate::flow::best(app, crate::now().timestamp());
    for r in [sup, res].into_iter().flatten() {
        let (y, n) = r.score();
        items.push((r.level, format!("FLOW {}", if r.support { "S" } else { "R" }), format!("{} {y}/{n}", r.verdict()), if r.support { GREEN } else { RED }));
    }
    items.push((spot, "◀ NIFTY".into(), "now".into(), Color::White));
    // low → high, top to bottom: the same order as the option chain
    items.sort_by(|a, b| a.0.total_cmp(&b.0));
    let lines: Vec<Line> = items
        .iter()
        .map(|(p, tag, text, c)| {
            let d = p - spot;
            let is_spot = tag.starts_with('◀');
            let st = if is_spot { Style::new().fg(Color::Black).bg(Color::White).bold() } else { Style::new().fg(*c).bold() };
            Line::from(vec![
                Span::styled(format!(" {p:>8.0} "), st),
                Span::styled(format!(" {:<11}", tag), Style::new().fg(*c).bold()),
                Span::styled(if is_spot { "        ".into() } else { format!("{d:>+6.0}  ") }, Style::new().fg(if d >= 0.0 { RED } else { GREEN })),
                Span::styled(text.clone(), Style::new().fg(DIM)),
            ])
        })
        .collect();
    f.render_widget(
        Paragraph::new(lines).block(Block::bordered().title(" MAP · low → high like the chain · below spot (green) / above (red) · pts from spot ")),
        area,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(dirs: &[i8]) -> Vec<Vote> {
        dirs.iter().map(|&d| Vote { name: "x", dir: d, why: String::new() }).collect()
    }

    #[test]
    fn agreement_compounds() {
        assert_eq!(strength(&v(&[1, 1, 1, 0, 0, 0])), 7);
        assert_eq!(strength(&v(&[1, 1, -1, 0, 0, 0])), 1);
        assert_eq!(strength(&v(&[-1, -1, -1, -1, 0, 0])), -15);
        assert_eq!(bias(&v(&[1, 1, 1, 0, 0, 0])).0, "STRONG UP ▲▲");
        assert_eq!(bias(&v(&[1, 1, 0, 0, 0, 0])).0, "UP ▲");
        assert_eq!(bias(&v(&[1, 1, -1, 0, 0, 0])).0, "SIDEWAYS ◀▶");
    }
}

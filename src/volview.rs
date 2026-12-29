//! VOLUME view (`v` until VOLUME, or `U`): who is trading, minute by minute.
//! Futures volume (split into buying / selling at the ask / bid), the futures VWAP, and the
//! volume + OI of the CALLS and PUTS near the money (ATM ± 2 strikes), side by side, with a plain
//! reading of each minute. Newest minute on top.

use crate::ui::{short, signed};
use crate::App;
use ratatui::{prelude::*, widgets::*};

const RED: Color = Color::Rgb(235, 90, 90);
const GREEN: Color = Color::Rgb(80, 210, 120);
const DIM: Color = Color::DarkGray;
const GOLD: Color = Color::Rgb(240, 200, 80);
const BLUE: Color = Color::Rgb(150, 190, 255);

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct VolMin {
    pub t: i64,
    pub fut_c: f64,
    pub fut_chg: f64,
    pub fut_vol: u64,
    pub buy: u64,
    pub sell: u64,
    pub vwap: f64,
    /// Calls / puts traded this minute, ATM ± 2 strikes (units).
    pub ce_vol: u64,
    pub pe_vol: u64,
    /// ATM call / put price.
    pub ce_px: f64,
    pub pe_px: f64,
    /// OI now and its change this minute (ATM ± 2).
    pub ce_oi: f64,
    pub pe_oi: f64,
    pub ce_doi: f64,
    pub pe_doi: f64,
    pub atm: f64,
    /// Rebuilt from Kite's history (app started late), not recorded live.
    pub hist: bool,
}

/// One history candle of an option / the future: (unix start of minute, close, volume, OI).
pub type HistCandle = (i64, f64, u64, u64);

#[derive(Default)]
pub struct VolTrack {
    pub mins: Vec<VolMin>,
    minute: i64,
    base: std::collections::HashMap<u32, (u64, f64)>,
    /// Today's minute candles per option token (late-start back-fill).
    pub hist: std::collections::HashMap<u32, Vec<HistCandle>>,
}

/// IST calendar day of a unix time.
fn ist_day(t: i64) -> i64 {
    (t + 19_800).div_euclid(86_400)
}

impl App {
    /// Call on every spot update; does work once a minute.
    pub fn record_vol_minute(&mut self, now: i64) {
        let minute = now - now.rem_euclid(60);
        if minute <= self.vol.minute || self.rows.is_empty() {
            return;
        }
        let first = self.vol.minute == 0;
        self.vol.minute = minute;
        let atm = self.atm_index();
        let (mut ce_vol, mut pe_vol, mut ce_oi, mut pe_oi, mut ce_doi, mut pe_doi) = (0u64, 0u64, 0.0, 0.0, 0.0, 0.0);
        for (i, r) in self.rows.iter().enumerate() {
            let near = i + 2 >= atm && i <= atm + 2;
            for (c, is_ce) in [(&r.ce, true), (&r.pe, false)] {
                let Some(c) = c else { continue };
                let Some(tk) = self.ticks.get(&c.token) else { continue };
                let (cum, oi) = (tk.volume as u64, tk.oi as f64);
                let prev = self.vol.base.insert(c.token, (cum, oi));
                if !near {
                    continue;
                }
                let (dv, doi) = prev.map(|(v, o)| (cum.saturating_sub(v), oi - o)).unwrap_or((0, 0.0));
                if is_ce {
                    (ce_vol, ce_oi, ce_doi) = (ce_vol + dv, ce_oi + oi, ce_doi + doi);
                } else {
                    (pe_vol, pe_oi, pe_doi) = (pe_vol + dv, pe_oi + oi, pe_doi + doi);
                }
            }
        }
        if first {
            return;
        }
        let ended = minute - 60;
        let bar = self.fut_bars.iter().rev().find(|b| b.t == ended).or(self.fut_bars.last()).cloned().unwrap_or_default();
        let vwap = crate::glance::fut_vwap(self).map(|x| x.1).unwrap_or(0.0);
        let prev_c = self.vol.mins.last().map(|m| m.fut_c).unwrap_or(bar.o);
        let r = &self.rows[atm];
        let px = |c: &Option<crate::Contract>| c.as_ref().and_then(|c| self.ticks.get(&c.token)).map(|t| t.ltp).unwrap_or(0.0);
        let m = VolMin {
            t: ended,
            fut_c: bar.c,
            fut_chg: if prev_c > 0.0 { bar.c - prev_c } else { 0.0 },
            fut_vol: bar.vol,
            buy: bar.buy,
            sell: bar.sell,
            vwap,
            ce_vol,
            pe_vol,
            ce_px: px(&r.ce),
            pe_px: px(&r.pe),
            ce_oi,
            pe_oi,
            ce_doi,
            pe_doi,
            atm: r.strike,
            hist: false,
        };
        self.vol.mins.push(m);
        if self.vol.mins.len() > 400 {
            self.vol.mins.remove(0);
        }
    }
}

impl App {
    /// Late start: Kite's minute candles (from 09:15 today) for one contract arrived.
    /// • its first OI today becomes the "OI at open" baseline (OI change is then since the real open),
    /// • the future's last hour feeds the price-vs-OI trend,
    /// • options rebuild the VOLUME view's minutes before the app was running.
    pub fn apply_opt_history(&mut self, token: u32, mut c: Vec<HistCandle>, now: i64) {
        c.retain(|x| ist_day(x.0) == ist_day(now));
        c.sort_by_key(|x| x.0);
        let Some(first) = c.first() else { return };
        if first.3 > 0 {
            self.oi_open.insert(token, first.3 as u32);
            if let Some(path) = &self.oi_file {
                let _ = std::fs::write(path, serde_json::to_string(&self.oi_open).unwrap_or_default());
            }
        }
        if self.fut.as_ref().is_some_and(|f| f.token == token) {
            // before this run's first live point (and after the snapshot's last one, if resumed)
            let live_from = self.fut_oi_hist.iter().find(|h| h.0 > self.snap_last_futoi).map(|h| h.0).unwrap_or(i64::MAX);
            let add: Vec<(i64, f64, f64)> = c
                .iter()
                .map(|x| (x.0 + 60, x.1, x.3 as f64))
                .filter(|x| x.0 > self.snap_last_futoi && x.0 < live_from && now - x.0 <= 3600 && x.2 > 0.0 && x.1 > 0.0)
                .collect();
            if !add.is_empty() {
                self.fut_oi_hist.extend(add);
                self.fut_oi_hist.make_contiguous().sort_by_key(|h| h.0);
            }
            return;
        }
        self.vol.hist.insert(token, c);
        self.rebuild_vol_history(now);
    }

    /// VOLUME-view minutes from history, for every minute before live recording started.
    pub fn rebuild_vol_history(&mut self, now: i64) {
        if self.rows.is_empty() || self.vol.hist.is_empty() {
            return;
        }
        // Fill every minute before this run's live recording that has no live minute yet:
        // the morning before a late start, and the gap while the app was restarting
        // (minutes restored from a snapshot stay as they were).
        let cutoff = if self.vol.minute > 0 { self.vol.minute } else { now - now.rem_euclid(60) };
        let live: std::collections::HashSet<i64> = self.vol.mins.iter().filter(|m| !m.hist).map(|m| m.t).collect();
        let mut times: Vec<i64> = self.vol.hist.values().flatten().map(|x| x.0).filter(|t| *t < cutoff && !live.contains(t)).collect();
        times.sort_unstable();
        times.dedup();
        // (volume this minute, OI, OI a minute before, close) of one contract at minute t
        let at = |tok: u32, t: i64| -> (u64, f64, f64, f64) {
            let Some(v) = self.vol.hist.get(&tok) else { return (0, 0.0, 0.0, 0.0) };
            let i = v.partition_point(|x| x.0 <= t);
            if i == 0 {
                return (0, 0.0, 0.0, 0.0);
            }
            let cur = v[i - 1];
            if cur.0 == t {
                let prev = if i >= 2 { v[i - 2].3 } else { cur.3 };
                (cur.2, cur.3 as f64, prev as f64, cur.1)
            } else {
                (0, cur.3 as f64, cur.3 as f64, cur.1) // no trade this minute: OI unchanged
            }
        };
        let bars = &self.fut_bars;
        let (mut pv, mut vv, mut bi) = (0.0, 0.0, 0usize);
        let mut prev_c: Option<f64> = None;
        let mut out = Vec::new();
        for &t in &times {
            while bi < bars.len() && bars[bi].t <= t {
                let b = &bars[bi];
                pv += (b.h + b.l + b.c) / 3.0 * b.vol as f64;
                vv += b.vol as f64;
                bi += 1;
            }
            let bar = bars[..bi].last().cloned().unwrap_or_default();
            let fut_vol = if bar.t == t { bar.vol } else { 0 };
            let sb = self.spot_bars.partition_point(|b| b.t <= t);
            let spot = self.spot_bars[..sb].last().filter(|b| t - b.t < 300).map(|b| b.c).unwrap_or(self.spot);
            let atm = self
                .rows
                .iter()
                .enumerate()
                .min_by(|a, b| (a.1.strike - spot).abs().total_cmp(&(b.1.strike - spot).abs()))
                .map(|(i, _)| i)
                .unwrap_or(0);
            let mut m = VolMin { t, atm: self.rows[atm].strike, hist: true, ..Default::default() };
            for (i, r) in self.rows.iter().enumerate() {
                if i + 2 < atm || i > atm + 2 {
                    continue;
                }
                for (c, is_ce) in [(&r.ce, true), (&r.pe, false)] {
                    let Some(c) = c else { continue };
                    let (v, oi, prev, px) = at(c.token, t);
                    if is_ce {
                        (m.ce_vol, m.ce_oi, m.ce_doi) = (m.ce_vol + v, m.ce_oi + oi, m.ce_doi + oi - prev);
                    } else {
                        (m.pe_vol, m.pe_oi, m.pe_doi) = (m.pe_vol + v, m.pe_oi + oi, m.pe_doi + oi - prev);
                    }
                    if i == atm {
                        *(if is_ce { &mut m.ce_px } else { &mut m.pe_px }) = px;
                    }
                }
            }
            // change vs the candle before (not the previous filled minute: there may be a gap)
            let before = if bi >= 2 { Some(bars[bi - 2].c) } else { prev_c };
            m.fut_c = bar.c;
            m.fut_chg = if bar.c > 0.0 { bar.c - before.unwrap_or(bar.o) } else { 0.0 };
            m.fut_vol = fut_vol;
            m.vwap = if vv > 0.0 { pv / vv } else { 0.0 };
            if bar.c > 0.0 {
                prev_c = Some(bar.c);
            }
            out.push(m);
        }
        self.vol.mins.retain(|m| !m.hist);
        out.append(&mut self.vol.mins);
        out.sort_by_key(|m| m.t);
        let extra = out.len().saturating_sub(400);
        out.drain(..extra);
        self.vol.mins = out;
    }
}

/// Plain reading of one minute. `avg` = average futures volume of the 20 minutes before.
pub fn read(m: &VolMin, avg: f64) -> (String, Color) {
    let x = if avg > 0.0 { m.fut_vol as f64 / avg } else { 1.0 };
    // candles loaded from history have no buy/sell split → treat as balanced
    let bshare = if m.buy + m.sell == 0 { 0.5 } else { m.buy as f64 / (m.buy + m.sell) as f64 };
    let cp = if m.pe_vol > 0 { m.ce_vol as f64 / m.pe_vol as f64 } else { 9.9 };
    let up = m.fut_chg > 0.0;
    let flat = m.fut_chg.abs() < crate::pts(3.0);
    let calls_writing = m.ce_doi > 0.0 && !up;
    let puts_writing = m.pe_doi > 0.0 && up;
    if x >= 2.0 && flat {
        return (format!("BIG volume {x:.1}× but no move: someone absorbing{}", if bshare > 0.55 { " the buying (sellers hiding)" } else if bshare < 0.45 { " the selling (buyers hiding)" } else { "" }), GOLD);
    }
    if x >= 1.5 && up && bshare >= 0.55 {
        return (format!("STRONG BUYING {x:.1}× vol, {:.0}% at the ask{}", bshare * 100.0, if puts_writing { " + puts being written" } else { "" }), GREEN);
    }
    if x >= 1.5 && !up && !flat && bshare <= 0.45 {
        return (format!("STRONG SELLING {x:.1}× vol, {:.0}% at the bid{}", (1.0 - bshare) * 100.0, if calls_writing { " + calls being written" } else { "" }), RED);
    }
    if up && bshare < 0.45 && !flat {
        return ("up on selling volume: weak rise, may fade".into(), GOLD);
    }
    if !up && !flat && bshare > 0.55 {
        return ("down on buying volume: weak fall, may bounce".into(), GOLD);
    }
    if x < 0.5 {
        return ("quiet: no one interested".into(), DIM);
    }
    if cp >= 1.5 {
        return (format!("calls busier ({cp:.1}× puts){}", if m.ce_doi > 0.0 { ", call OI rising" } else { "" }), if up { GREEN } else { Color::White });
    }
    if cp <= 0.67 {
        return (format!("puts busier ({:.1}× calls){}", 1.0 / cp.max(0.01), if m.pe_doi > 0.0 { ", put OI rising" } else { "" }), if !up { RED } else { Color::White });
    }
    ("normal".into(), DIM)
}

fn sum(ms: &[VolMin]) -> (u64, u64, u64, u64, u64, f64, f64, f64) {
    ms.iter().fold((0, 0, 0, 0, 0, 0.0, 0.0, 0.0), |a, m| {
        (a.0 + m.fut_vol, a.1 + m.buy, a.2 + m.sell, a.3 + m.ce_vol, a.4 + m.pe_vol, a.5 + m.ce_doi, a.6 + m.pe_doi, a.7 + m.fut_chg)
    })
}

pub fn draw(f: &mut Frame, area: Rect, app: &App) {
    let ms = &app.vol.mins;
    let [table_a, bottom] = Layout::vertical([Constraint::Min(10), Constraint::Length(12)]).areas(area);
    let [side, sparks] = Layout::horizontal([Constraint::Length(62), Constraint::Min(30)]).areas(bottom);

    // ---- minute table, newest on top
    let head = Row::new(["TIME", "FUT", "Δ", "VOL", "×avg", "BUY%", "vs VWAP", "CALL VOL", "PUT VOL", "C/P", "CE ₹", "PE ₹", "CE OI Δ", "PE OI Δ", "READ"])
        .style(Style::new().fg(DIM).bold());
    let rows_n = table_a.height.saturating_sub(3) as usize;
    let mut rows = Vec::new();
    for i in (0..ms.len()).rev().take(rows_n) {
        let m = &ms[i];
        let prior = &ms[i.saturating_sub(20)..i];
        let avg = if prior.is_empty() { m.fut_vol as f64 } else { prior.iter().map(|x| x.fut_vol as f64).sum::<f64>() / prior.len() as f64 };
        let x = if avg > 0.0 { m.fut_vol as f64 / avg } else { 1.0 };
        let split = m.buy + m.sell > 0;
        let b = if split { m.buy as f64 / (m.buy + m.sell) as f64 } else { 0.5 };
        let cp = if m.pe_vol > 0 { m.ce_vol as f64 / m.pe_vol as f64 } else { 0.0 };
        let (txt, col) = read(m, avg);
        let tm = chrono::DateTime::from_timestamp(m.t + 19_800, 0).map(|d| d.format("%H:%M").to_string()).unwrap_or_default();
        let gap = m.fut_c - m.vwap;
        rows.push(Row::new(vec![
            Cell::from(tm),
            Cell::from(format!("{:.1}", m.fut_c)),
            Cell::from(format!("{:+.1}", m.fut_chg)).style(Style::new().fg(if m.fut_chg >= 0.0 { GREEN } else { RED })),
            Cell::from(short(m.fut_vol as f64)),
            Cell::from(format!("{x:.1}")).style(if x >= 2.0 { Style::new().fg(GOLD).bold() } else if x < 0.5 { Style::new().fg(DIM) } else { Style::new() }),
            Cell::from(if split { format!("{:.0}%", b * 100.0) } else { "–".into() }).style(Style::new().fg(if b >= 0.55 { GREEN } else if b <= 0.45 { RED } else { Color::White })),
            Cell::from(if m.vwap > 0.0 { format!("{gap:+.1}") } else { "–".into() }).style(Style::new().fg(if gap >= 0.0 { GREEN } else { RED })),
            Cell::from(short(m.ce_vol as f64)).style(Style::new().fg(if cp >= 1.5 { GREEN } else { Color::White })),
            Cell::from(short(m.pe_vol as f64)).style(Style::new().fg(if cp > 0.0 && cp <= 0.67 { RED } else { Color::White })),
            Cell::from(if cp > 0.0 { format!("{cp:.2}") } else { "–".into() }),
            Cell::from(format!("{:.1}", m.ce_px)),
            Cell::from(format!("{:.1}", m.pe_px)),
            Cell::from(signed(m.ce_doi)).style(Style::new().fg(if m.ce_doi > 0.0 { RED } else { DIM })),
            Cell::from(signed(m.pe_doi)).style(Style::new().fg(if m.pe_doi > 0.0 { GREEN } else { DIM })),
            Cell::from(txt).style(Style::new().fg(col)),
        ]));
    }
    let widths = [
        Constraint::Length(5),
        Constraint::Length(8),
        Constraint::Length(6),
        Constraint::Length(6),
        Constraint::Length(4),
        Constraint::Length(4),
        Constraint::Length(7),
        Constraint::Length(8),
        Constraint::Length(7),
        Constraint::Length(4),
        Constraint::Length(6),
        Constraint::Length(6),
        Constraint::Length(7),
        Constraint::Length(7),
        Constraint::Min(20),
    ];
    let title = format!(
        " VOLUME · every minute, newest on top · futures + calls/puts ATM±2 ({}) · ×avg = vs last 20 min · BUY% = traded at the ask ",
        ms.last().map(|m| format!("{:.0}", m.atm)).unwrap_or_default()
    );
    let empty = ms.is_empty();
    f.render_widget(
        Table::new(rows, widths).header(head).column_spacing(1).block(Block::bordered().title(title)),
        table_a,
    );
    if empty {
        f.render_widget(Paragraph::new("  first minute is being recorded… (the table fills once a minute)").fg(DIM), table_a.inner(Margin::new(2, 2)));
    }

    // ---- side: totals for 5 / 15 / 30 min and what they mean
    let mut lines: Vec<Line> = vec![Line::from(Span::styled(" last   FUT buy%  calls:puts  OI Δ C / P", Style::new().fg(DIM)))];
    let mut verdict = Vec::new();
    let sel = crate::glance::win(app) as usize;
    for n in crate::glance::WINDOWS.iter().map(|w| *w as usize) {
        if ms.is_empty() {
            break;
        }
        let s = sum(&ms[ms.len().saturating_sub(n)..]);
        let b = if s.1 + s.2 == 0 { 0.5 } else { s.1 as f64 / (s.1 + s.2) as f64 };
        let cp = if s.4 > 0 { s.3 as f64 / s.4 as f64 } else { 0.0 };
        let lbl = crate::glance::win_label(n as i64);
        lines.push(Line::from(vec![
            if n == sel { Span::styled(format!(" {lbl:>3}▸ "), Style::new().fg(Color::Black).bg(GOLD).bold()) } else { Span::raw(format!(" {lbl:>3}  ")) },
            Span::styled(format!("{:>6.0}%  ", b * 100.0), Style::new().fg(if b >= 0.55 { GREEN } else if b <= 0.45 { RED } else { Color::White }).bold()),
            Span::raw(format!("{:>9}  ", if cp > 0.0 { format!("{cp:.2}") } else { "–".into() })),
            Span::styled(format!("{}", signed(s.5)), Style::new().fg(RED)),
            Span::raw(" / "),
            Span::styled(signed(s.6), Style::new().fg(GREEN)),
        ]));
        if n == sel {
            let pts = s.7;
            verdict.push(match (b >= 0.55, b <= 0.45, pts > 0.0) {
                (true, _, true) => (format!("{lbl}: buyers in futures AND price up {pts:+.0}: real buying."), GREEN),
                (_, true, false) => (format!("{lbl}: sellers in futures AND price down {pts:+.0}: real selling."), RED),
                (true, _, false) => (format!("{lbl}: buying, but price can't rise: sellers absorbing above."), GOLD),
                (_, true, true) => (format!("{lbl}: selling, but price won't fall: buyers absorbing below."), GOLD),
                _ => (format!("{lbl}: balanced ({pts:+.0} pts): no side in control."), Color::White),
            });
            if s.6 > 0.0 && s.6 > s.5 {
                verdict.push(("Put OI growing faster: writers defending below (support).".into(), GREEN));
            } else if s.5 > 0.0 && s.5 > s.6 {
                verdict.push(("Call OI growing faster: writers capping above (resistance).".into(), RED));
            }
        }
    }
    if let Some(m) = ms.last() {
        if m.vwap > 0.0 {
            let above = m.fut_c >= m.vwap;
            verdict.push((format!("Future {:+.0} vs VWAP {:.0}: {}", m.fut_c - m.vwap, m.vwap, if above { "buyers' day so far" } else { "sellers' day so far" }), if above { GREEN } else { RED }));
        }
    }
    for (v, c) in verdict {
        lines.push(Line::from(Span::styled(format!(" {v}"), Style::new().fg(c))));
    }
    lines.push(Line::from(Span::styled(" price+volume+BUY% agree = real · big vol, no move = a wall", Style::new().fg(BLUE))));
    f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }).block(Block::bordered().title(" TOTALS per window · ▸ = selected (t) · what it means ")), side);

    // ---- bottom: sparklines across the session
    let [a, b, c] = Layout::horizontal([Constraint::Ratio(1, 3); 3]).areas(sparks);
    let w = a.width.saturating_sub(2) as usize;
    let tail = &ms[ms.len().saturating_sub(w)..];
    let spark = |f: &mut Frame, r: Rect, data: Vec<u64>, title: String, col: Color| {
        f.render_widget(Sparkline::default().data(&data).style(Style::new().fg(col)).block(Block::bordered().title(title)), r);
    };
    spark(f, a, tail.iter().map(|m| m.fut_vol).collect(), " FUTURES vol/min ".into(), GOLD);
    spark(f, b, tail.iter().map(|m| m.ce_vol).collect(), " CALLS/min ATM±2 ".into(), GREEN);
    spark(f, c, tail.iter().map(|m| m.pe_vol).collect(), " PUTS/min ATM±2 ".into(), RED);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(chg: f64, vol: u64, buy: u64, sell: u64) -> VolMin {
        VolMin { fut_chg: chg, fut_vol: vol, buy, sell, ce_vol: 100, pe_vol: 100, ..Default::default() }
    }

    #[test]
    fn readings() {
        assert!(read(&m(8.0, 3000, 2000, 1000), 1000.0).0.starts_with("STRONG BUYING"));
        assert!(read(&m(-8.0, 3000, 1000, 2000), 1000.0).0.starts_with("STRONG SELLING"));
        assert!(read(&m(0.5, 3000, 1600, 1400), 1000.0).0.starts_with("BIG volume"));
        assert!(read(&m(6.0, 1000, 300, 700), 1000.0).0.starts_with("up on selling"));
        assert!(read(&m(1.0, 300, 150, 150), 1000.0).0.starts_with("quiet"));
        // history candles without a buy/sell split are not called "selling"
        assert!(!read(&m(6.0, 1000, 0, 0), 1000.0).0.contains("selling"));
    }
}

#[cfg(test)]
mod backfill_tests {
    use crate::{kite, App, Bar};
    use chrono::TimeZone;

    #[test]
    fn late_start_fills_oi_baseline_and_volume_from_the_open() {
        let ist = chrono::FixedOffset::east_opt(19_800).unwrap();
        let open = ist.with_ymd_and_hms(2026, 12, 14, 9, 15, 0).unwrap().timestamp();
        let now = open + 15 * 60; // app started at 09:30
        let (expiry, contracts, _) = kite::demo_chain();
        let mut app = App::new("DEMO", expiry, contracts, 25_960.0);
        app.fut = Some(kite::demo_future());
        let atm = app.atm_index();
        let (ce, pe) = (app.rows[atm].ce.clone().unwrap(), app.rows[atm].pe.clone().unwrap());
        app.spot_bars = (0..15).map(|i| Bar { t: open + i * 60, c: 25_960.0, ..Default::default() }).collect();
        app.fut_bars = (0..15).map(|i| Bar { t: open + i * 60, o: 26_000.0, h: 26_010.0, l: 25_990.0, c: 26_000.0 + i as f64, vol: 1_000, ..Default::default() }).collect();
        // the tick baseline (first OI seen at 09:30) is wrong for "since open"
        app.oi_open.insert(ce.token, 99_999);
        let yesterday = (open - 86_400, 50.0, 5, 1);
        let candles = |oi0: u64| -> Vec<super::HistCandle> {
            std::iter::once(yesterday).chain((0..15).map(|i| (open + i * 60, 100.0 + i as f64, 650, oi0 + i as u64 * 130))).collect()
        };
        app.apply_opt_history(ce.token, candles(50_000), now);
        app.apply_opt_history(pe.token, candles(80_000), now);
        let f = app.fut.clone().unwrap();
        app.apply_opt_history(f.token, (0..15).map(|i| (open + i * 60, 26_000.0 + i as f64, 1_000, 9_000_000 + i as u64 * 1_000)).collect(), now);

        assert_eq!(app.oi_open[&ce.token], 50_000, "baseline = OI at 09:15, not when the app started");
        assert_eq!(app.oi_open[&pe.token], 80_000);
        assert_eq!(app.vol.mins.len(), 15, "09:15 … 09:29, yesterday dropped");
        assert!(app.vol.mins.iter().all(|m| m.hist && m.ce_vol == 650 && m.pe_vol == 650));
        assert_eq!(app.vol.mins[0].ce_doi, 0.0);
        assert_eq!(app.vol.mins[5].ce_doi, 130.0, "OI added each minute");
        assert_eq!(app.vol.mins[14].ce_px, 114.0);
        assert!((app.vol.mins[14].vwap - 26_000.0).abs() < 10.0);
        assert_eq!(app.fut_oi_hist.len(), 15, "futures OI trend ready at once");
        // live recording takes over from 09:30 without duplicates
        app.record_vol_minute(now + 5);
        app.record_vol_minute(now + 65);
        assert_eq!(app.vol.mins.len(), 16);
        assert!(!app.vol.mins[15].hist && app.vol.mins[15].t == now);
    }
}

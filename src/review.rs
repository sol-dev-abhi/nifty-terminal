//! End-of-session review and Saarthi, the daily advisor.
//!
//!   nifty-terminal review              today's live session (recordings + your Kite trades)
//!   nifty-terminal review 2026-12-11   a past day
//!   nifty-terminal review demo         today's demo session (paper trades); simulates 3 demo
//!                                      days first if there is no demo recording yet
//!   … add `sensex` for SENSEX
//!
//! A review looks at one day: how the market moved, where OI was written / unwound, how price
//! behaved at walls and levels, which signals worked, your trades (round trips, P&L, hold time),
//! mistakes and good habits, and a map for the next session. Saved as
//! `reviews/<index>[-demo]/<date>.json`. In the terminal, `A` opens Saarthi's advice, built from
//! the last 5 reviews plus the live market.

use std::collections::BTreeMap;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::playbook::{outcome, recording_dir, Outcome, Snap};
use crate::{idx, pts, App};

pub const PERSONA: &str = "Saarthi";

// ───────────── journal (written by the app while it runs) ─────────────

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Entry {
    /// A paper fill (live fills come from Kite's /trades).
    Fill { t: i64, symbol: String, strike: f64, is_call: bool, is_buy: bool, qty: u32, lot: u32, price: f64 },
    /// A signal: shown on screen, or held back by the filters.
    Signal { t: i64, buy_call: bool, strategies: String, score: u8, spot: f64, invalid: f64, target: f64, shown: bool },
}

pub fn journal_dir(demo: bool) -> String {
    format!("journal/{}{}", idx().name.to_lowercase(), if demo { "-demo" } else { "" })
}

fn today() -> String {
    crate::now().format("%Y-%m-%d").to_string()
}

impl App {
    /// Append to today's journal (only in real demo / live runs, never in tests or backtests).
    pub fn journal(&self, e: &Entry) {
        if !self.journal_on {
            return;
        }
        let dir = journal_dir(self.mode != "LIVE");
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        if let (Ok(line), Ok(mut f)) =
            (serde_json::to_string(e), std::fs::OpenOptions::new().create(true).append(true).open(format!("{dir}/{}.jsonl", today())))
        {
            use std::io::Write;
            let _ = writeln!(f, "{line}");
        }
    }
}

// ───────────── the review ─────────────

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Market {
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub high_at: String,
    pub low_at: String,
    pub pcr_open: f64,
    pub pcr_close: f64,
    pub call_wall_open: Option<f64>,
    pub call_wall_close: Option<f64>,
    pub put_wall_open: Option<f64>,
    pub put_wall_close: Option<f64>,
    pub max_pain_close: Option<f64>,
    /// (strike, change in OI) — most call / put OI added and removed during the day.
    pub call_build: Vec<(f64, f64)>,
    pub put_build: Vec<(f64, f64)>,
    pub call_unwind: Vec<(f64, f64)>,
    pub put_unwind: Vec<(f64, f64)>,
    /// Share of futures volume that hit the ask (None when unknown).
    pub fut_buy_share: Option<f64>,
    pub story: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LevelTest {
    pub time: String,
    pub price: f64,
    pub support: bool,
    pub kind: String,
    pub outcome: String,
    pub moved: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SignalResult {
    pub time: String,
    pub side: String,
    pub strategies: String,
    pub score: u8,
    pub shown: bool,
    pub result_pts: f64,
    pub exit: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RoundTrip {
    pub symbol: String,
    pub bullish: bool,
    pub long: bool,
    pub entry_t: i64,
    pub exit_t: i64,
    pub entry: String,
    pub exit: String,
    pub lots: u32,
    pub pnl: f64,
    pub minutes: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Review {
    pub date: String,
    pub index: String,
    pub source: String,
    pub market: Market,
    pub level_tests: Vec<LevelTest>,
    pub signals: Vec<SignalResult>,
    pub trades: Vec<RoundTrip>,
    pub day_pnl: f64,
    /// Short tags so mistakes can be counted across days, plus the full sentence.
    pub mistakes: Vec<(String, String)>,
    pub good: Vec<String>,
    pub missed: Vec<String>,
    pub lessons: Vec<String>,
    /// Map for the next session: (price, why), supports and resistances.
    pub next_supports: Vec<(f64, String)>,
    pub next_resistances: Vec<(f64, String)>,
    pub next_bias: String,
}

fn hhmm(t: i64) -> String {
    chrono::DateTime::from_timestamp(t, 0)
        .map(|d| d.with_timezone(&chrono::FixedOffset::east_opt(19_800).unwrap()).format("%H:%M").to_string())
        .unwrap_or_default()
}

fn max_pain(oi: &[(f64, f64, f64)]) -> Option<f64> {
    oi.iter()
        .map(|k| {
            let pain: f64 = oi.iter().map(|r| r.1 * (k.0 - r.0).max(0.0) + r.2 * (r.0 - k.0).max(0.0)).sum();
            (k.0, pain)
        })
        .filter(|x| x.1 > 0.0)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|x| x.0)
}

fn market(snaps: &[Snap]) -> Market {
    let (first, last) = (&snaps[0], &snaps[snaps.len() - 1]);
    let hi = snaps.iter().max_by(|a, b| a.spot.total_cmp(&b.spot)).unwrap();
    let lo = snaps.iter().min_by(|a, b| a.spot.total_cmp(&b.spot)).unwrap();
    // OI change per strike between the first and last snapshot (strikes in both)
    let open: BTreeMap<i64, (f64, f64)> = first.oi.iter().map(|r| ((r.0 * 100.0) as i64, (r.1, r.2))).collect();
    let mut dce = Vec::new();
    let mut dpe = Vec::new();
    for r in &last.oi {
        if let Some(o) = open.get(&((r.0 * 100.0) as i64)) {
            dce.push((r.0, r.1 - o.0));
            dpe.push((r.0, r.2 - o.1));
        }
    }
    let top = |v: &Vec<(f64, f64)>, up: bool| {
        let mut v: Vec<(f64, f64)> = v.iter().copied().filter(|x| if up { x.1 > 0.0 } else { x.1 < 0.0 }).collect();
        v.sort_by(|a, b| if up { b.1.total_cmp(&a.1) } else { a.1.total_cmp(&b.1) });
        v.truncate(3);
        v
    };
    let (b, s) = snaps.iter().fold((0u64, 0u64), |(b, s), x| (b + x.fut_buy, s + x.fut_sell));
    let mut m = Market {
        open: first.spot,
        high: hi.spot,
        low: lo.spot,
        close: last.spot,
        high_at: hhmm(hi.t),
        low_at: hhmm(lo.t),
        pcr_open: first.pcr,
        pcr_close: last.pcr,
        call_wall_open: first.call_wall,
        call_wall_close: last.call_wall,
        put_wall_open: first.put_wall,
        put_wall_close: last.put_wall,
        max_pain_close: max_pain(&last.oi),
        call_build: top(&dce, true),
        put_build: top(&dpe, true),
        call_unwind: top(&dce, false),
        put_unwind: top(&dpe, false),
        fut_buy_share: (b + s > 0).then(|| b as f64 / (b + s) as f64),
        story: String::new(),
    };
    let chg = m.close - m.open;
    let range = m.high - m.low;
    let where_ = (m.close - m.low) / range.max(1.0);
    let shape = if chg.abs() < 0.25 * range {
        "a range day"
    } else if chg > 0.0 {
        "an up day"
    } else {
        "a down day"
    };
    let pcr_move = m.pcr_close - m.pcr_open;
    m.story = format!(
        "{} {:.0} → {:.0} ({chg:+.0}), {shape}, range {range:.0} (high {:.0} at {}, low {:.0} at {}), closed in the {} of the range. \
         PCR {:.2} → {:.2}{}.{}{}",
        idx().name,
        m.open,
        m.close,
        m.high,
        m.high_at,
        m.low,
        m.low_at,
        if where_ > 0.66 { "top third" } else if where_ < 0.33 { "bottom third" } else { "middle" },
        m.pcr_open,
        m.pcr_close,
        if pcr_move > 0.1 {
            ": put writers got more confident"
        } else if pcr_move < -0.1 {
            ": call writers got more confident"
        } else {
            ""
        },
        match (m.call_wall_open, m.call_wall_close) {
            (Some(a), Some(b)) if a != b => format!(" Call wall moved {a:.0} → {b:.0}."),
            _ => String::new(),
        },
        match (m.put_wall_open, m.put_wall_close) {
            (Some(a), Some(b)) if a != b => format!(" Put wall moved {a:.0} → {b:.0}."),
            _ => String::new(),
        },
    );
    m
}

/// Every arrival at a wall / your level / day high-low, scored like `learn` does.
fn level_tests(snaps: &[Snap]) -> Vec<LevelTest> {
    let prices: Vec<f64> = snaps.iter().map(|s| s.spot).collect();
    let mut out = Vec::new();
    let mut last_hit: BTreeMap<i64, usize> = BTreeMap::new();
    for i in 5..prices.len().saturating_sub(5) {
        let s = &snaps[i];
        let mut lvs: Vec<(f64, bool, String)> = Vec::new();
        if let Some(w) = s.put_wall {
            lvs.push((w, true, "put wall".into()));
        }
        if let Some(w) = s.call_wall {
            lvs.push((w, false, "call wall".into()));
        }
        for (p, sr, tag) in &s.levels {
            lvs.push((*p, sr == "S", if tag.is_empty() { format!("your {sr}") } else { format!("your {tag}{sr}") }));
        }
        for (price, support, kind) in lvs {
            let d = |p: f64| (p - price) * if support { 1.0 } else { -1.0 };
            if !(d(prices[i]) <= pts(12.0) && d(prices[i - 1]) > pts(12.0)) {
                continue;
            }
            let key = (price * 100.0) as i64;
            if last_hit.get(&key).is_some_and(|m| i - m < 30) {
                continue;
            }
            last_hit.insert(key, i);
            let (o, moved) = outcome(&prices, i, price, support);
            out.push(LevelTest {
                time: hhmm(s.t),
                price,
                support,
                kind,
                outcome: match o {
                    Outcome::Bounce => "bounce",
                    Outcome::Fakeout => "fake-out",
                    Outcome::Breakdown => "break",
                    Outcome::Chop => "chop",
                }
                .into(),
                moved,
            });
        }
    }
    out
}

/// Target / exit-if / 30 minutes on 1-minute prices.
fn score_signal(prices: &[(i64, f64)], at: i64, buy_call: bool, spot: f64, invalid: f64, target: f64) -> (f64, String) {
    let dir = if buy_call { 1.0 } else { -1.0 };
    let mut last = spot;
    for &(t, p) in prices.iter().filter(|x| x.0 > at).take(30) {
        let _ = t;
        if (p - invalid) * dir <= 0.0 {
            return ((invalid - spot) * dir, "stop".into());
        }
        if (p - target) * dir >= 0.0 {
            return ((target - spot) * dir, "target".into());
        }
        last = p;
    }
    ((last - spot) * dir, "timeout".into())
}

/// Fills → round trips (flat → position → flat) per symbol.
pub(crate) fn round_trips(fills: &[(i64, String, bool, bool, u32, u32, f64)]) -> Vec<RoundTrip> {
    // (t, symbol, is_call, is_buy, qty, lot, price)
    let mut open: BTreeMap<String, (i64, i64, f64, u32, f64, bool)> = BTreeMap::new(); // qty, entry t, avg, max lots, realised, is_call
    let mut out = Vec::new();
    let mut sorted = fills.to_vec();
    sorted.sort_by_key(|f| f.0);
    for (t, sym, is_call, is_buy, qty, lot, price) in sorted {
        let e = open.entry(sym.clone()).or_insert((0, t, 0.0, 0, 0.0, is_call));
        if e.0 == 0 {
            *e = (0, t, 0.0, 0, 0.0, is_call);
        }
        // a fill bigger than the open position closes it and opens the other way: split it
        if e.0 != 0 && (e.0 > 0) != is_buy && qty as i64 > e.0.abs() {
            let close = e.0.unsigned_abs() as u32;
            let mut both = round_trips_step(&mut open, &mut out, (t, sym.clone(), is_call, is_buy, close, lot, price));
            both.4 = qty - close;
            round_trips_step(&mut open, &mut out, both);
            continue;
        }
        round_trips_step(&mut open, &mut out, (t, sym, is_call, is_buy, qty, lot, price));
    }
    out
}

type Open = BTreeMap<String, (i64, i64, f64, u32, f64, bool)>;

/// One fill applied to the open positions; pushes a round trip when the symbol goes flat.
/// Returns the fill (so a split fill can reuse it).
fn round_trips_step(open: &mut Open, out: &mut Vec<RoundTrip>, f: (i64, String, bool, bool, u32, u32, f64)) -> (i64, String, bool, bool, u32, u32, f64) {
    let (t, sym, is_call, is_buy, qty, lot, price) = f.clone();
    {
        let e = open.entry(sym.clone()).or_insert((0, t, 0.0, 0, 0.0, is_call));
        if e.0 == 0 {
            *e = (0, t, 0.0, 0, 0.0, is_call);
        }
        let signed = if is_buy { qty as i64 } else { -(qty as i64) };
        let was_long = e.0 > 0 || (e.0 == 0 && is_buy);
        if e.0 == 0 || (e.0 > 0) == is_buy {
            // adding: new average
            let total = e.0.abs() + qty as i64;
            e.2 = (e.2 * e.0.abs() as f64 + price * qty as f64) / total as f64;
            e.0 += signed;
        } else {
            // reducing: realise
            let closing = (qty as i64).min(e.0.abs());
            e.4 += (price - e.2) * closing as f64 * if e.0 > 0 { 1.0 } else { -1.0 };
            e.0 += signed;
        }
        e.3 = e.3.max((e.0.unsigned_abs() as u32) / lot.max(1));
        if e.0 == 0 {
            out.push(RoundTrip {
                symbol: sym.clone(),
                bullish: is_call == was_long,
                long: was_long,
                entry_t: e.1,
                exit_t: t,
                entry: hhmm(e.1),
                exit: hhmm(t),
                lots: e.3,
                pnl: e.4,
                minutes: (t - e.1) / 60,
            });
        }
    }
    f
}

/// Mistakes, good habits, lessons. Kind words, concrete rules.
fn coach(r: &mut Review, shown: &[(i64, bool, String)]) {
    let trips = r.trades.clone();
    let lots_median = {
        let mut l: Vec<u32> = trips.iter().map(|t| t.lots).collect();
        l.sort();
        l.get(l.len() / 2).copied().unwrap_or(0)
    };
    for w in trips.windows(2) {
        let (prev, next) = (&w[0], &w[1]);
        if prev.pnl < 0.0 && next.entry_t - prev.exit_t <= 300 {
            r.mistakes.push((
                "revenge".into(),
                format!("{} → re-entered {} within 5 min of a ₹{:.0} loss (revenge-trade risk)", next.entry, next.symbol, -prev.pnl),
            ));
        }
        if prev.pnl < 0.0 && next.lots as f64 > 1.5 * prev.lots.max(1) as f64 {
            r.mistakes.push((
                "size-up".into(),
                format!("{} → {} lots right after a loss on {} lots (median {lots_median})", next.entry, next.lots, prev.lots),
            ));
        }
    }
    let (wins, losses): (Vec<&RoundTrip>, Vec<&RoundTrip>) = trips.iter().partition(|t| t.pnl > 0.0);
    let avg = |v: &[&RoundTrip], f: fn(&RoundTrip) -> f64| if v.is_empty() { 0.0 } else { v.iter().map(|t| f(t)).sum::<f64>() / v.len() as f64 };
    let (win_hold, loss_hold) = (avg(&wins, |t| t.minutes as f64), avg(&losses, |t| t.minutes as f64));
    let (avg_win, avg_loss) = (avg(&wins, |t| t.pnl), avg(&losses, |t| -t.pnl));
    if wins.len() >= 2 && losses.len() >= 2 && loss_hold > 2.0 * win_hold.max(1.0) {
        r.mistakes.push((
            "held-losers".into(),
            format!("losers held {loss_hold:.0} min on average vs winners {win_hold:.0} min — cutting winners, holding losers"),
        ));
    }
    if trips.len() > 10 {
        r.mistakes.push(("overtrading".into(), format!("{} round trips in one session", trips.len())));
    }
    if let Some(big) = losses.iter().max_by(|a, b| b.pnl.total_cmp(&a.pnl).reverse()) {
        if avg_win > 0.0 && -big.pnl > 3.0 * avg_win {
            r.mistakes.push(("big-loss".into(), format!("one loss of ₹{:.0} ({}) = {:.0} average wins", -big.pnl, big.symbol, -big.pnl / avg_win)));
        }
    }
    for t in &trips {
        let against = shown.iter().find(|(at, bull, _)| t.entry_t - at >= 0 && t.entry_t - at <= 300 && *bull != t.bullish);
        if let Some((_, _, name)) = against {
            r.mistakes.push(("against-signal".into(), format!("{} {} went against a {name} signal shown just before", t.entry, t.symbol)));
        }
        let with = shown.iter().any(|(at, bull, _)| t.entry_t - at >= 0 && t.entry_t - at <= 180 && *bull == t.bullish);
        if with && t.pnl > 0.0 {
            r.good.push(format!("{} {}: followed a signal and booked ₹{:.0}", t.entry, t.symbol, t.pnl));
        }
        if hhmm(t.entry_t).as_str() < "09:20" && t.pnl < 0.0 {
            r.mistakes.push(("first-5-min".into(), format!("{} {}: entered in the first 5 minutes and lost ₹{:.0}", t.entry, t.symbol, -t.pnl)));
        }
    }
    if !losses.is_empty() && !wins.is_empty() && avg_loss < avg_win {
        r.good.push(format!("average loss ₹{avg_loss:.0} smaller than average win ₹{avg_win:.0} — good loss control"));
    }
    if trips.is_empty() {
        r.good.push("no trades: staying out is also a position".into());
    } else if trips.len() <= 4 {
        r.good.push(format!("only {} trades — selective", trips.len()));
    }
    if let Some(last) = trips.last() {
        if last.pnl < 0.0 && trips.iter().rev().take(2).all(|t| t.pnl < 0.0) && trips.len() >= 2 {
            r.good.push("you stopped after two losses in a row".into());
        }
    }
    // missed: winning shown signals with no trade in that direction within 5 minutes
    for s in r.signals.iter().filter(|s| s.shown && s.exit == "target") {
        r.missed.push(format!("{} {} ({}, score {}) reached its target, {:+.0} pts", s.time, s.side, s.strategies, s.score, s.result_pts));
    }
    for l in r.level_tests.iter().filter(|l| l.moved >= pts(30.0) && l.outcome != "chop") {
        r.missed.push(format!(
            "{} {} at {:.0} ({}) → {} {:.0} pts",
            l.time,
            if l.support { "support" } else { "resistance" },
            l.price,
            l.kind,
            l.outcome,
            l.moved
        ));
    }
    r.missed.truncate(8);
    let tags: Vec<&str> = r.mistakes.iter().map(|m| m.0.as_str()).collect();
    for (tag, rule) in RULES {
        if tags.contains(tag) {
            r.lessons.push((*rule).to_string());
        }
    }
    if r.lessons.is_empty() && !trips.is_empty() {
        r.lessons.push("Same process tomorrow: levels first, wait for the setup, exit-if decided before entry.".into());
    }
}

/// Mistake tag → the rule Saarthi suggests.
pub const RULES: &[(&str, &str)] = &[
    ("revenge", "After a loss, wait 10 minutes before the next trade. Write down why the next one is different."),
    ("size-up", "Never add size after a loss. Size goes up only after two clean wins."),
    ("held-losers", "Set the exit-if before entering and honour it; let winners run to the target instead."),
    ("overtrading", "Cap the day at 6 trades. Signals filtered to 8 a day already: take the best 3–4."),
    ("big-loss", "Max loss per trade = 1 average win × 2. Use hedged positions for size."),
    ("against-signal", "If you go against a fresh signal, have a reason you can say in one line, or skip."),
    ("first-5-min", "Skip 09:15–09:20: spreads are wide and direction is noise. Mark levels instead."),
];

pub fn review_dir(demo: bool) -> String {
    format!("reviews/{}{}", idx().name.to_lowercase(), if demo { "-demo" } else { "" })
}

fn read_jsonl<T: for<'a> Deserialize<'a>>(path: &str) -> Vec<T> {
    std::fs::read_to_string(path).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

/// Build one day's review from its recording, journal and (live) Kite trades.
pub fn build(date: &str, demo: bool, snaps: &[Snap], journal: &[Entry], kite_fills: &[(i64, String, bool, bool, u32, u32, f64)]) -> Review {
    let mut r = Review {
        date: date.into(),
        index: idx().name.into(),
        source: if demo { "demo".into() } else { "live".into() },
        ..Default::default()
    };
    if snaps.len() < 10 {
        r.market.story = "Not enough recorded minutes for this day.".into();
        return r;
    }
    // minutes before the option chain loaded have no OI — skip them for the OI story
    let with_oi: Vec<Snap> = snaps.iter().filter(|s| s.pcr > 0.0 && !s.oi.is_empty()).cloned().collect();
    r.market = market(if with_oi.len() >= 10 { &with_oi } else { snaps });
    r.level_tests = level_tests(snaps);
    let prices: Vec<(i64, f64)> = snaps.iter().map(|s| (s.t, s.spot)).collect();
    let mut shown = Vec::new();
    for e in journal {
        if let Entry::Signal { t, buy_call, strategies, score, spot, invalid, target, shown: sh } = e {
            let (res, exit) = score_signal(&prices, *t / 1000, *buy_call, *spot, *invalid, *target);
            r.signals.push(SignalResult {
                time: hhmm(*t / 1000),
                side: if *buy_call { "BUY CE" } else { "BUY PE" }.into(),
                strategies: strategies.clone(),
                score: *score,
                shown: *sh,
                result_pts: res,
                exit,
            });
            if *sh {
                shown.push((*t / 1000, *buy_call, strategies.clone()));
            }
        }
    }
    let mut fills: Vec<(i64, String, bool, bool, u32, u32, f64)> = journal
        .iter()
        .filter_map(|e| match e {
            Entry::Fill { t, symbol, is_call, is_buy, qty, lot, price, .. } => Some((*t, symbol.clone(), *is_call, *is_buy, *qty, *lot, *price)),
            _ => None,
        })
        .collect();
    fills.extend_from_slice(kite_fills);
    r.trades = round_trips(&fills);
    r.day_pnl = r.trades.iter().map(|t| t.pnl).sum();
    coach(&mut r, &shown);

    // map for the next session
    let m = &r.market;
    let mut sup = vec![(m.low, "day low (DL)".to_string())];
    let mut res = vec![(m.high, "day high (DH)".to_string())];
    if let Some(w) = m.put_wall_close {
        sup.push((w, "put wall at close".into()));
    }
    if let Some(w) = m.call_wall_close {
        res.push((w, "call wall at close".into()));
    }
    if let Some((k, d)) = m.put_build.first() {
        sup.push((*k, format!("most puts written today (+{})", short(*d))));
    }
    if let Some((k, d)) = m.call_build.first() {
        res.push((*k, format!("most calls written today (+{})", short(*d))));
    }
    sup.sort_by(|a, b| b.0.total_cmp(&a.0));
    res.sort_by(|a, b| a.0.total_cmp(&b.0));
    sup.dedup_by(|a, b| (a.0 - b.0).abs() < 1.0);
    res.dedup_by(|a, b| (a.0 - b.0).abs() < 1.0);
    r.next_supports = sup;
    r.next_resistances = res;
    let bull = (m.pcr_close > 1.1) as i32 + (m.close > m.open) as i32 + m.fut_buy_share.map(|s| (s > 0.55) as i32).unwrap_or(0);
    let bear = (m.pcr_close < 0.85) as i32 + (m.close < m.open) as i32 + m.fut_buy_share.map(|s| (s < 0.45) as i32).unwrap_or(0);
    r.next_bias = match bull - bear {
        2.. => "lean bullish: buy dips into support rather than chase highs".into(),
        ..=-2 => "lean bearish: sell / buy PE on rallies into resistance rather than chase lows".into(),
        _ => "neutral: trade the edges of the range, wait for a clean break".into(),
    };
    r
}

fn short(x: f64) -> String {
    let a = x.abs();
    if a >= 1e5 { format!("{:.1}L", x / 1e5) } else if a >= 1e3 { format!("{:.1}K", x / 1e3) } else { format!("{x:.0}") }
}

// ───────────── `nifty-terminal review` ─────────────

pub async fn review(args: Vec<String>) -> Result<()> {
    let demo = args.iter().any(|a| a == "demo");
    let date = args.iter().find(|a| a.len() == 10 && a.chars().nth(4) == Some('-')).cloned().unwrap_or_else(today);
    let rec = format!("{}/{date}.jsonl", recording_dir(demo));
    let mut snaps: Vec<Snap> = read_jsonl(&rec);
    if demo && load_reviews(true, 3, true).len() < 3 {
        println!("Simulating 3 earlier demo days so the advice has some history…");
        for (d, s, j) in simulate_days(3) {
            save(&build(&d, true, &s, &j, &[]), true)?;
        }
    }
    if demo && snaps.len() < 10 && date == today() {
        println!("No demo recording for today yet: run the demo for 10+ minutes, then `review demo` again.");
        println!("Open the demo and press A for {PERSONA}'s advice. Educational only, not investment advice.");
        return Ok(());
    }
    snaps.sort_by_key(|s| s.t);
    let journal: Vec<Entry> = read_jsonl(&format!("{}/{date}.jsonl", journal_dir(demo)));
    let mut kite_fills = Vec::new();
    if !demo {
        match crate::kite::Creds::load() {
            Ok(creds) if date == today() => match crate::kite::trades(&creds).await {
                Ok(f) => kite_fills = f,
                Err(e) => println!("(couldn't read today's trades from Kite: {e})"),
            },
            _ => {}
        }
    }
    let r = build(&date, demo, &snaps, &journal, &kite_fills);
    let file = save(&r, demo)?;
    print_review(&r);
    println!("\nSaved {file}. Next: `nifty-terminal learn` updates the playbook; tomorrow press A in the terminal.");
    println!("Educational only, not investment advice.");
    Ok(())
}

fn save(r: &Review, demo: bool) -> Result<String> {
    let dir = review_dir(demo);
    std::fs::create_dir_all(&dir)?;
    let file = format!("{dir}/{}.json", r.date);
    std::fs::write(&file, serde_json::to_string_pretty(r)?)?;
    Ok(file)
}

fn print_review(r: &Review) {
    println!("\n══ {PERSONA} · review of {} {} ({}) ══\n", r.index, r.date, r.source);
    println!("{}\n", r.market.story);
    if !r.market.call_build.is_empty() || !r.market.put_build.is_empty() {
        let f = |v: &Vec<(f64, f64)>| v.iter().map(|x| format!("{:.0} {}", x.0, short(x.1))).collect::<Vec<_>>().join(", ");
        println!("OI written:  calls {}  ·  puts {}", f(&r.market.call_build), f(&r.market.put_build));
        if !r.market.call_unwind.is_empty() || !r.market.put_unwind.is_empty() {
            println!("OI removed:  calls {}  ·  puts {}", f(&r.market.call_unwind), f(&r.market.put_unwind));
        }
        println!();
    }
    if !r.level_tests.is_empty() {
        println!("At the levels:");
        for l in &r.level_tests {
            println!("  {} {} {:.0} ({}) → {} {:.0} pts", l.time, if l.support { "S" } else { "R" }, l.price, l.kind, l.outcome, l.moved);
        }
        println!();
    }
    let shown: Vec<&SignalResult> = r.signals.iter().filter(|s| s.shown).collect();
    if !shown.is_empty() {
        let wins = shown.iter().filter(|s| s.result_pts > 0.0).count();
        println!("Signals shown: {} · {} worked ({:.0}%)", shown.len(), wins, wins as f64 / shown.len() as f64 * 100.0);
    }
    println!("Your trades: {} · day P&L ₹{:.0}", r.trades.len(), r.day_pnl + 0.0);
    for t in &r.trades {
        println!("  {}–{} {} {} {} lots ₹{:.0} ({} min)", t.entry, t.exit, if t.long { "long" } else { "short" }, t.symbol, t.lots, t.pnl, t.minutes);
    }
    let list = |title: &str, v: Vec<String>| {
        if !v.is_empty() {
            println!("\n{title}");
            v.iter().for_each(|x| println!("  • {x}"));
        }
    };
    list("Went well:", r.good.clone());
    list("To work on:", r.mistakes.iter().map(|m| m.1.clone()).collect());
    list("Opportunities the day offered:", r.missed.clone());
    list("Rules for next time:", r.lessons.clone());
    println!("\nNext session: {}", r.next_bias);
    println!("  resistances: {}", r.next_resistances.iter().map(|x| format!("{:.0} ({})", x.0, x.1)).collect::<Vec<_>>().join(", "));
    println!("  supports:    {}", r.next_supports.iter().map(|x| format!("{:.0} ({})", x.0, x.1)).collect::<Vec<_>>().join(", "));
}

/// Demo only: simulated days with OI snapshots and the signals the app would have shown.
fn simulate_days(n: usize) -> Vec<(String, Vec<Snap>, Vec<Entry>)> {
    let (_, contracts, _) = crate::kite::demo_chain();
    crate::backtest::demo_days(n)
        .into_iter()
        .map(|day| {
            let mut sim = crate::sim::Sim::new(day.index[0].1);
            let (cw, pw) = day.walls.unwrap_or_default();
            sim.call_wall = cw;
            sim.put_wall = pw;
            let snaps: Vec<Snap> = day
                .index
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let spot = c.4;
                    let drift = 0.85 + 0.3 * i as f64 / day.index.len() as f64; // OI builds through the day
                    let mut strikes: BTreeMap<i64, (f64, f64, f64)> = BTreeMap::new();
                    for k in contracts.iter().filter(|k| (k.strike - spot).abs() <= 10.0 * idx().step) {
                        let e = strikes.entry(k.strike as i64).or_insert((k.strike, 0.0, 0.0));
                        let oi = sim.target_oi(k, spot) * drift;
                        if k.is_call { e.1 = oi } else { e.2 = oi }
                    }
                    let oi: Vec<(f64, f64, f64)> = strikes.into_values().collect();
                    let (ce, pe): (f64, f64) = oi.iter().fold((0.0, 0.0), |a, r| (a.0 + r.1, a.1 + r.2));
                    let wall = |calls: bool| oi.iter().max_by(|a, b| if calls { a.1.total_cmp(&b.1) } else { a.2.total_cmp(&b.2) }).map(|r| r.0);
                    let f = &day.fut[i];
                    Snap {
                        t: c.0,
                        spot,
                        pcr: if ce > 0.0 { pe / ce } else { 0.0 },
                        call_wall: wall(true),
                        put_wall: wall(false),
                        oi,
                        levels: vec![],
                        fut_buy: f.buy,
                        fut_sell: f.sell,
                    }
                })
                .collect();
            let journal: Vec<Entry> = crate::backtest::run_day(&day, None)
                .into_iter()
                .map(|t| Entry::Signal {
                    t: t.signal.at,
                    buy_call: t.signal.buy_call,
                    strategies: t.signal.names(),
                    score: t.signal.score,
                    spot: t.signal.spot,
                    invalid: t.signal.invalid,
                    target: t.signal.target,
                    shown: true,
                })
                .collect();
            (day.date, snaps, journal)
        })
        .collect()
}

// ───────────── Saarthi's advice (A) ─────────────

/// Newest first. Live advice skips today's own review (it's for tomorrow); demo includes it.
pub fn load_reviews(demo: bool, n: usize, include_today: bool) -> Vec<Review> {
    let mut files: Vec<_> = std::fs::read_dir(review_dir(demo)).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    files.sort();
    files
        .iter()
        .rev()
        .filter(|f| f.extension().is_some_and(|e| e == "json"))
        .filter(|f| include_today || f.file_stem().is_some_and(|s| s.to_string_lossy() != today()))
        .take(n)
        .filter_map(|f| serde_json::from_str(&std::fs::read_to_string(f).ok()?).ok())
        .collect()
}

impl App {
    /// The advice window: (heading, lines) blocks, newest review first.
    pub fn advice(&self) -> Vec<(String, Vec<String>)> {
        let demo = self.mode != "LIVE";
        let reviews = load_reviews(demo, 5, demo);
        let mut out = Vec::new();
        // your own style first (nifty-terminal style, from your Console tradebook)
        if let Some(st) = crate::style::load() {
            let pick = |name: &str| st.sections.iter().find(|x| x.0 == name).map(|x| x.1.clone()).unwrap_or_default();
            let mut body: Vec<String> = pick("Keep doing").into_iter().map(|l| format!("✓ {l}")).collect();
            body.extend(pick("Stop doing").into_iter().map(|l| format!("✗ {l}")));
            out.push((format!("Your style ({} closed trades, {} → {})", st.trips, st.from, st.to), body));
        }
        let Some(last) = reviews.first() else {
            out.push((
                "No past sessions reviewed yet".into(),
                vec![
                    "At the end of each session run:".into(),
                    format!("   nifty-terminal review{}", if demo { " demo" } else { "" }),
                    "It reviews the day (OI, levels, signals, your trades) and saves it in reviews/.".into(),
                    format!("Next session, press A and {PERSONA} turns the last 5 reviews into advice."),
                    if demo { "In demo, `review demo` simulates 3 days so you can see it right away.".into() } else { String::new() },
                ],
            ));
            return out;
        };
        // 1) yesterday
        let mut y = vec![last.market.story.clone()];
        if !last.market.call_build.is_empty() {
            y.push(format!(
                "Calls written most at {} · puts written most at {}.",
                last.market.call_build.iter().map(|x| format!("{:.0}", x.0)).collect::<Vec<_>>().join(", "),
                last.market.put_build.iter().map(|x| format!("{:.0}", x.0)).collect::<Vec<_>>().join(", ")
            ));
        }
        out.push((format!("Last session ({})", last.date), y));

        // 2) today's map: yesterday's levels vs live price and live walls
        let mut map = Vec::new();
        let spot = self.spot;
        let near = |v: &Vec<(f64, String)>| {
            v.iter().map(|(p, why)| format!("{p:.0} {why} ({:+.0})", p - spot)).collect::<Vec<_>>().join(" · ")
        };
        // yesterday's levels re-sorted around TODAY's price: a support above price is now resistance
        let mut above: Vec<(f64, String)> = Vec::new();
        let mut below: Vec<(f64, String)> = Vec::new();
        for (p, why, was_support) in last
            .next_resistances
            .iter()
            .map(|x| (x.0, x.1.clone(), false))
            .chain(last.next_supports.iter().map(|x| (x.0, x.1.clone(), true)))
        {
            let flipped = (p > spot) == was_support;
            let why = if flipped { format!("{why}, was {}", if was_support { "support" } else { "resistance" }) } else { why };
            if p > spot { above.push((p, why)) } else { below.push((p, why)) }
        }
        above.sort_by(|a, b| a.0.total_cmp(&b.0));
        below.sort_by(|a, b| b.0.total_cmp(&a.0));
        above.truncate(3);
        below.truncate(3);
        map.push(format!("Resistances: {}", near(&above)));
        map.push(format!("Supports:    {}", near(&below)));
        let (cw, pw) = self.oi_walls();
        let shift = |now: Option<f64>, then: Option<f64>, what: &str| match (now, then) {
            (Some(a), Some(b)) if (a - b).abs() >= 1.0 => Some(format!(
                "{what} wall now {a:.0} (yesterday {b:.0}): writers moved {}",
                if a > b { "UP — bullish shift" } else { "DOWN — bearish shift" }
            )),
            _ => None,
        };
        map.extend(shift(cw, last.market.call_wall_close, "Call"));
        map.extend(shift(pw, last.market.put_wall_close, "Put"));
        let gap = spot - last.market.close;
        if gap.abs() >= pts(40.0) {
            map.push(format!(
                "Opened / trading {gap:+.0} from yesterday's close: {}",
                if gap > 0.0 { "gap up — watch if yesterday's high holds as support" } else { "gap down — watch if yesterday's low acts as resistance" }
            ));
        }
        map.push(format!("Bias from yesterday: {}", last.next_bias));
        out.push(("Today's map".into(), map));

        // 3) what has been working (last 5 sessions)
        let mut work = Vec::new();
        let mut by: BTreeMap<String, (u32, u32)> = BTreeMap::new();
        for s in reviews.iter().flat_map(|r| r.signals.iter()).filter(|s| s.shown) {
            let first = s.strategies.split(" + ").next().unwrap_or("").to_string();
            let e = by.entry(first).or_default();
            e.0 += 1;
            e.1 += (s.result_pts > 0.0) as u32;
        }
        let mut ranked: Vec<_> = by.into_iter().filter(|x| x.1 .0 >= 3).collect();
        ranked.sort_by(|a, b| (b.1 .1 as f64 / b.1 .0 as f64).total_cmp(&(a.1 .1 as f64 / a.1 .0 as f64)));
        if !ranked.is_empty() {
            work.push(format!(
                "Signals over {} session(s): {}",
                reviews.len(),
                ranked.iter().map(|(k, (n, w))| format!("{k} {:.0}% of {n}", *w as f64 / *n as f64 * 100.0)).collect::<Vec<_>>().join(" · ")
            ));
        }
        let mut lv: BTreeMap<&str, (u32, u32, u32)> = BTreeMap::new(); // bounce, fake-out, break
        for l in reviews.iter().flat_map(|r| r.level_tests.iter()) {
            let k = if l.kind.contains("wall") { "OI walls" } else if l.kind.starts_with("your") { "your levels" } else { "other levels" };
            let e = lv.entry(k).or_default();
            match l.outcome.as_str() {
                "bounce" => e.0 += 1,
                "fake-out" => e.1 += 1,
                "break" => e.2 += 1,
                _ => {}
            }
        }
        for (k, (b, f, br)) in lv {
            if b + f + br >= 3 {
                work.push(format!("At {k}: {b} bounces · {f} fake-outs · {br} breaks — {}", if b + f > br { "fading them has worked more often" } else { "breaks have followed through more often" }));
            }
        }
        if work.is_empty() {
            work.push("Not enough sessions yet to say what works — keep reviewing each day.".into());
        }
        out.push(("What has worked lately".into(), work));

        // 4) you
        let mut you = Vec::new();
        let pnl: Vec<String> = reviews.iter().map(|r| format!("{} ₹{:.0}", &r.date[5..], r.day_pnl + 0.0)).collect();
        you.push(format!("P&L: {}", pnl.join(" · ")));
        let mut counts: BTreeMap<String, u32> = BTreeMap::new();
        for m in reviews.iter().flat_map(|r| r.mistakes.iter()) {
            *counts.entry(m.0.clone()).or_default() += 1;
        }
        let mut top: Vec<_> = counts.into_iter().collect();
        top.sort_by(|a, b| b.1.cmp(&a.1));
        for (tag, n) in top.iter().take(2) {
            if let Some((_, rule)) = RULES.iter().find(|r| r.0 == tag) {
                you.push(format!("{n}× '{tag}' lately → {rule}"));
            }
        }
        if let Some(g) = reviews.iter().flat_map(|r| r.good.iter()).next() {
            you.push(format!("Keep doing: {g}"));
        }
        out.push(("You".into(), you));

        // 5) today's rules
        let mut rules = Vec::new();
        let days_left = chrono::NaiveDate::parse_from_str(&self.expiry, "%Y-%m-%d")
            .ok()
            .map(|e| (e - crate::now().date_naive()).num_days());
        if let Some(d) = days_left {
            if d <= 1 {
                rules.push("Expiry day / eve: premiums decay fast; buy only with momentum, hedge every sell, max pain pulls late.".into());
            }
        }
        let ivp = self.vix_ivp().map(|x| x.0);
        if let Some(p) = ivp {
            rules.push(if p < 30.0 {
                format!("IVP {p:.0}: options are cheap — buying is reasonable, selling pays little.")
            } else if p > 70.0 {
                format!("IVP {p:.0}: options are expensive — hedged selling fits better than buying.")
            } else {
                format!("IVP {p:.0}: options are fairly priced.")
            });
        }
        let losing_days = reviews.iter().take(3).filter(|r| r.day_pnl < 0.0).count();
        if losing_days >= 2 {
            rules.push("2 of the last 3 sessions were red: half size today, 3 trades max, stop after 2 losses.".into());
        } else {
            rules.push("Max 6 trades · stop after 2 losses in a row · exit-if decided before every entry.".into());
        }
        out.push(("Today's rules".into(), rules));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_mistakes() {
        let t0 = 1_800_000_000 + 4 * 3600; // ~10:xx IST
        let f = |t: i64, buy: bool, qty: u32, price: f64| (t0 + t, "NIFTY26D1626000CE".to_string(), true, buy, qty, 65, price);
        let fills = vec![
            f(0, true, 650, 100.0),     // buy 10 lots
            f(600, false, 650, 80.0),   // sell → loss 13,000
            f(700, true, 1950, 90.0),   // 100 s later, 30 lots (revenge + size-up)
            f(1300, false, 1950, 95.0), // +9,750
        ];
        let trips = round_trips(&fills);
        assert_eq!(trips.len(), 2);
        assert_eq!((trips[0].pnl, trips[1].pnl), (-13_000.0, 9_750.0));
        assert!(trips[0].bullish && trips[0].long);
        let mut r = Review { trades: trips, ..Default::default() };
        coach(&mut r, &[]);
        let tags: Vec<&str> = r.mistakes.iter().map(|m| m.0.as_str()).collect();
        assert!(tags.contains(&"revenge") && tags.contains(&"size-up"), "{tags:?}");
        assert!(r.lessons.iter().any(|l| l.contains("wait 10 minutes")));
    }

    #[test]
    fn simulated_review_has_a_story_and_a_map() {
        let days = simulate_days(1);
        let (d, s, j) = &days[0];
        let r = build(d, true, s, j, &[]);
        assert!(r.market.story.contains("range") && !r.next_supports.is_empty() && !r.next_resistances.is_empty());
        assert!(r.market.call_wall_close.unwrap() > r.market.put_wall_close.unwrap());
    }
}

#[cfg(test)]
mod render {
    #[test]
    #[ignore] // reads reviews/ from disk: run with --ignored after `review demo`
    fn advice_window() {
        let (expiry, contracts, _) = crate::kite::demo_chain();
        let mut app = crate::App::new("DEMO", expiry, contracts, 25_960.0);
        app.advice_popup = Some(app.advice());
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 46)).unwrap();
        term.draw(|f| crate::ui::draw(f, &app)).unwrap();
        let b = term.backend().buffer().clone();
        for y in 0..b.area.height {
            let l: String = (0..b.area.width).map(|x| b[(x, y)].symbol().to_string()).collect();
            if l.contains('┃') {
                println!("{}", &l.chars().skip(12).take(126).collect::<String>());
            }
        }
    }
}

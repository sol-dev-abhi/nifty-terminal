//! "Is this a real support / resistance?" — confluence of what the futures order flow, price,
//! option writers and the long-term chart say about the nearest level below and above price.
//!
//! Support checks (resistance is the mirror image):
//!   1. BUYING   futures candles that dipped to the level in the last 30 min traded heavy
//!               (≥ 1.3× normal volume) and mostly at the ask (≥ 58% bought by aggressive buyers)
//!   2. BIDS     buy orders resting in the futures book outweigh sell orders (≥ 1.25×, last 5 min)
//!   3. HELD     price came to the level 2+ times in the last hour and no minute closed through it
//!   4. LONG     a weekly / monthly / yearly / 52-week / swing level sits within 25 pts
//!   5. WRITERS  put writers are adding OI at that strike (call writers for resistance)
//!
//! Candidate levels: your S/R, the long-term levels, the OI walls, and the price where the most
//! aggressive futures buying (selling) of the last 30 minutes happened.

use crate::{levels, pts, App};

pub struct Check {
    pub name: &'static str,
    /// None = not available here (e.g. book depth in a replay).
    pub ok: Option<bool>,
    pub why: String,
}

pub struct Read {
    pub support: bool,
    pub level: f64,
    pub from: String,
    pub checks: Vec<Check>,
}

impl Read {
    pub fn score(&self) -> (usize, usize) {
        let known = self.checks.iter().filter(|c| c.ok.is_some()).count();
        (self.checks.iter().filter(|c| c.ok == Some(true)).count(), known)
    }
    pub fn verdict(&self) -> &'static str {
        let (yes, of) = self.score();
        match (yes, of) {
            (y, n) if n > 0 && y * 5 >= n * 4 => "STRONG",
            (y, _) if y >= 3 => "likely",
            (2, _) => "weak",
            _ => "not confirmed",
        }
    }
}

/// Futures minute candles of the last `mins` minutes, moved onto the index (minus the basis).
fn recent_bars(app: &App, now: i64, mins: i64) -> Vec<(f64, f64, f64, u64, u64, u64)> {
    let fut_ltp = app.fut.as_ref().and_then(|f| app.ticks.get(&f.token)).map(|t| t.ltp).unwrap_or(0.0);
    let basis = if fut_ltp > 0.0 { fut_ltp - app.spot } else { 0.0 };
    app.fut_bars
        .iter()
        .filter(|b| b.t >= now - mins * 60)
        .map(|b| (b.h - basis, b.l - basis, b.c - basis, b.vol, b.buy, b.sell))
        .collect()
}

/// Index price with the most net aggressive buying (support) or selling (resistance), last 30 min.
fn flow_zone(app: &App, now: i64, support: bool) -> Option<f64> {
    let step = pts(10.0);
    let mut by: std::collections::HashMap<i64, i64> = Default::default();
    for (h, l, _, _, buy, sell) in recent_bars(app, now, 30) {
        let p = if support { l } else { h };
        let net = if support { buy as i64 - sell as i64 } else { sell as i64 - buy as i64 };
        *by.entry((p / step).round() as i64).or_default() += net;
    }
    by.into_iter().filter(|(_, n)| *n > 0).max_by_key(|(_, n)| *n).map(|(k, _)| k as f64 * step)
}

fn candidates(app: &App, now: i64, support: bool) -> Vec<(f64, String)> {
    let side = |p: f64| if support { p < app.spot && p > app.spot - pts(150.0) } else { p > app.spot && p < app.spot + pts(150.0) };
    let mut c: Vec<(f64, String)> = Vec::new();
    // all your levels count on both sides: a broken resistance often becomes support
    for l in &app.levels {
        c.push((l.price, format!("your {}", l.label())));
    }
    for l in &app.lt_levels {
        c.push((l.price, l.long()));
    }
    let (call_wall, put_wall) = app.oi_walls();
    if let Some(w) = if support { put_wall } else { call_wall } {
        c.push((w, if support { "put wall".into() } else { "call wall".into() }));
    }
    if let Some(z) = flow_zone(app, now, support) {
        c.push((z, if support { "where futures buyers hit hardest".into() } else { "where futures sellers hit hardest".into() }));
    }
    c.retain(|(p, _)| side(*p));
    c
}

/// Score one level.
pub fn assess(app: &App, now: i64, level: f64, support: bool, from: String) -> Read {
    let near = pts(15.0);
    let bars = recent_bars(app, now, 30);
    let mut checks = Vec::new();

    // 1. aggressive buying (selling) where price touched the level
    let avg_vol = bars.iter().map(|b| b.3 as f64).sum::<f64>() / bars.len().max(1) as f64;
    let at: Vec<_> = bars.iter().filter(|b| ((if support { b.1 } else { b.0 }) - level).abs() <= near).collect();
    let (vol, buy, sell) = at.iter().fold((0u64, 0u64, 0u64), |a, b| (a.0 + b.3, a.1 + b.4, a.2 + b.5));
    let sided = buy + sell;
    let share = if sided > 0 { (if support { buy } else { sell }) as f64 / sided as f64 } else { 0.0 };
    let heavy = if at.is_empty() || avg_vol == 0.0 { 0.0 } else { vol as f64 / at.len() as f64 / avg_vol };
    checks.push(Check {
        name: if support { "buying" } else { "selling" },
        ok: if at.is_empty() || sided == 0 { Some(false) } else { Some(heavy >= 1.3 && share >= 0.58) },
        why: if at.is_empty() || sided == 0 {
            "no futures trading at this level yet (last 30 min)".into()
        } else {
            format!(
                "{heavy:.1}× normal volume, {:.0}% {} ",
                share * 100.0,
                if support { "bought at the ask" } else { "sold at the bid" }
            )
        },
    });

    // 2. resting orders in the futures book
    let recent: Vec<f64> = app.depth_hist.iter().filter(|(t, _)| *t >= now - 300).map(|(_, r)| *r).collect();
    if app.mode == "REPLAY" {
        checks.push(Check { name: "book", ok: None, why: "n/a in a replay (Kite keeps no history of the order book)".into() });
    } else if recent.is_empty() {
        checks.push(Check { name: "book", ok: None, why: "no futures book yet".into() });
    } else {
        let r = recent.iter().sum::<f64>() / recent.len() as f64;
        let ok = if support { r >= 1.25 } else { r <= 0.8 };
        checks.push(Check {
            name: if support { "bids" } else { "offers" },
            ok: Some(ok),
            why: if support {
                format!("buy orders {r:.2}× sell orders in the futures book")
            } else {
                format!("sell orders {:.2}× buy orders in the futures book", 1.0 / r.max(0.01))
            },
        });
    }

    // 3. tests that held, from the index path of the last hour (1-minute closes)
    let mut tests = 0;
    let mut away = true;
    let mut broke = false;
    let mut minute = i64::MIN;
    for &(t, p) in app.spot_hist.iter().filter(|(t, _)| *t >= now - 3600) {
        let d = if support { p - level } else { level - p };
        if d <= pts(8.0) && away {
            tests += 1;
            away = false;
        } else if d >= pts(20.0) {
            away = true;
        }
        if t / 60 != minute {
            minute = t / 60;
            // the sample that opens a new minute ≈ the previous minute's close
            if d < -pts(10.0) {
                broke = true;
            }
        }
    }
    checks.push(Check {
        name: "held",
        ok: Some(tests >= 2 && !broke),
        why: if broke {
            format!("price went through it in the last hour ({tests} test(s))")
        } else {
            format!("{tests} test(s) in the last hour{}", if tests >= 2 { ", held" } else { "" })
        },
    });

    // 4. long-term level close by
    let lt = levels::near(&app.lt_levels, level, pts(25.0));
    checks.push(Check {
        name: "long-term",
        ok: Some(!lt.is_empty()),
        why: if lt.is_empty() {
            "no weekly / monthly / yearly level within 25 pts".into()
        } else {
            lt.iter().take(2).map(|l| l.long()).collect::<Vec<_>>().join(", ")
        },
    });

    // 5. option writers at the nearest strike
    let row = app.rows.iter().min_by(|a, b| (a.strike - level).abs().total_cmp(&(b.strike - level).abs()));
    match row.filter(|r| (r.strike - level).abs() <= pts(50.0)) {
        Some(r) => {
            let (ours, theirs) = if support { (&r.pe, &r.ce) } else { (&r.ce, &r.pe) };
            let (d_ours, d_theirs) = (app.oi_change(ours), app.oi_change(theirs));
            let name = if support { "put" } else { "call" };
            checks.push(Check {
                name: "writers",
                ok: Some(d_ours > 0.0 && d_ours > d_theirs),
                why: format!(
                    "{} {name} OI {} today ({} on the other side)",
                    r.strike,
                    crate::ui::signed(d_ours),
                    crate::ui::signed(d_theirs)
                ),
            });
        }
        None => checks.push(Check { name: "writers", ok: None, why: "no strike near this level".into() }),
    }
    Read { support, level, from, checks }
}

/// The best-supported level below and above price (most checks passed, then nearest).
pub fn best(app: &App, now: i64) -> (Option<Read>, Option<Read>) {
    let pick = |support: bool| {
        let mut reads: Vec<Read> = Vec::new();
        for (p, from) in candidates(app, now, support) {
            // merge candidates within 15 pts: keep the first label, add the others
            if let Some(r) = reads.iter_mut().find(|r| (r.level - p).abs() <= pts(15.0)) {
                if !r.from.contains(&from) {
                    r.from = format!("{} + {from}", r.from);
                }
                continue;
            }
            reads.push(assess(app, now, p, support, from));
        }
        reads.into_iter().max_by(|a, b| a.score().0.cmp(&b.score().0).then((b.level - app.spot).abs().total_cmp(&(a.level - app.spot).abs())))
    };
    (pick(true), pick(false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Bar;

    #[test]
    fn heavy_buying_at_a_level_that_held_reads_as_support() {
        let contracts = crate::kite::demo_chain().1;
        let mut app = App::new("DEMO", "2099-01-01".into(), contracts, 25_960.0);
        app.levels.clear();
        app.lt_levels = vec![levels::LtLevel { price: 25_905.0, tf: "W", what: "last week's low".into() }];
        let now = 1_000_000 * 60;
        // index dips to 25,900 twice and bounces; futures (basis 0) trade heavy, mostly bought, at the lows
        for i in 0..40 {
            let t = now - (40 - i) * 60;
            let low = if i == 15 || i == 30 { 25_901.0 } else { 25_950.0 };
            for s in 0..30 {
                app.spot_hist.push_back((t + s * 2, if s == 10 { low } else { 25_955.0 }));
            }
            let (vol, buy, sell) = if low < 25_910.0 { (9_000, 7_000, 2_000) } else { (3_000, 1_500, 1_500) };
            app.fut_bars.push(Bar { t, o: 25_955.0, h: 25_960.0, l: low, c: 25_955.0, vol, buy, sell });
        }
        app.spot = 25_955.0;
        for k in 0..60 {
            app.depth_hist.push_back((now - 300 + k * 5, 1.5));
        }
        let r = assess(&app, now, 25_900.0, true, "test".into());
        let ok: Vec<_> = r.checks.iter().filter(|c| c.ok == Some(true)).map(|c| c.name).collect();
        assert!(ok.contains(&"buying") && ok.contains(&"bids") && ok.contains(&"held") && ok.contains(&"long-term"), "{ok:?}");
        assert_eq!(r.verdict(), "STRONG");
    }
}

/// Text for the F window: every check for the best support and resistance, plus the long-term map.
pub fn details(app: &App) -> Vec<(String, Vec<String>)> {
    let now = crate::now().timestamp();
    let (sup, res) = best(app, now);
    let mut out = Vec::new();
    for r in [sup, res].into_iter().flatten() {
        let (yes, of) = r.score();
        let mut body = vec![format!("from: {}", r.from)];
        for c in &r.checks {
            let mark = match c.ok {
                Some(true) => "✓",
                Some(false) => "✗",
                None => "·",
            };
            body.push(format!("{mark} {:<10} {}", c.name, c.why));
        }
        body.push(match r.verdict() {
            "STRONG" => "Several independent things agree here. Still: decide your exit before you enter, and size small.".into(),
            "likely" => "More for than against. Wait for price to show it (a held test, a bounce) rather than guessing early.".into(),
            _ => "Not enough agreement yet. Treat it as a line to watch, not a reason to trade.".into(),
        });
        out.push((
            format!("{} {:.0} — {} ({yes}/{of} checks, {:+.0} pts from price)", if r.support { "SUPPORT" } else { "RESISTANCE" }, r.level, r.verdict(), r.level - app.spot),
            body,
        ));
    }
    let mut lt: Vec<&levels::LtLevel> = levels::near(&app.lt_levels, app.spot, pts(400.0));
    lt.sort_by(|a, b| b.price.total_cmp(&a.price));
    out.push((
        "Long-term map (within 400 pts)".into(),
        lt.iter().map(|l| format!("{} {:>6.0}  {:+5.0}  {}", if l.price > app.spot { "▲" } else { "▼" }, l.price, l.price - app.spot, l.long())).collect(),
    ));
    if app.mode == "REPLAY" {
        out.push((
            "In a replay".into(),
            vec!["Buying / selling at the ask / bid is estimated from price direction inside Kite's 5-minute futures candles; the book check is off.".into()],
        ));
    }
    out
}

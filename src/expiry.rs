//! Expiry statistics from the saved replay days.
//!
//!   nifty-terminal expiry-stats            every expiry we have days for
//!
//! For each weekly expiry: where NIFTY was when the series started (first saved day of that
//! expiry, at 09:20), where it ended (expiry-day close), and how far it travelled in between.
//! Then two plain option-SELLER trades are priced (Black-Scholes at that day's India VIX):
//!
//!   • WEEK STRADDLE: sell the ATM call + put at 09:20 on the first day, hold to expiry close.
//!   • EXPIRY-DAY STRADDLE: sell the ATM call + put at 09:20 on expiry day, hold to the close.
//!
//! "Moved against" = the close went past the breakeven (strike ± premium collected): the seller
//! lost. The count ("2 of 9 expiries moved against") is the number to respect: one bad expiry
//! can take back several good ones. Real fills, margins and charges will differ.

use std::collections::BTreeMap;

use anyhow::Result;

use crate::replay::Day;
use crate::{bs_price, idx};

pub struct ExpiryRow {
    pub expiry: String,
    pub days: usize,
    pub start: f64,
    pub end: f64,
    pub high: f64,
    pub low: f64,
    pub week: Straddle,
    pub eday: Option<Straddle>,
}

pub struct Straddle {
    pub strike: f64,
    pub premium: f64,
    pub payoff: f64, // what the options are worth at the end
    pub pnl_lot: f64,
}

impl Straddle {
    pub fn against(&self) -> bool {
        self.payoff > self.premium
    }
}

fn sell(spot: f64, end: f64, days_left: f64, vix: f64, lot: f64) -> Straddle {
    let k = (spot / idx().step).round() * idx().step;
    let t = (days_left.max(0.05)) / 365.0;
    let v = vix / 100.0;
    let premium = bs_price(spot, k, t, v, true) + bs_price(spot, k, t, v, false);
    let payoff = (end - k).abs();
    Straddle { strike: k, premium, payoff, pnl_lot: (premium - payoff) * lot }
}

/// 09:20 spot (5 minutes after the open) and the day's close / high / low.
fn day_points(d: &Day) -> Option<(f64, f64, f64, f64)> {
    let c = d.spot.get(5).or(d.spot.first())?;
    let close = d.spot.last()?.4;
    let hi = d.spot.iter().map(|c| c.2).fold(f64::MIN, f64::max);
    let lo = d.spot.iter().map(|c| c.3).fold(f64::MAX, f64::min);
    Some((c.1, close, hi, lo))
}

pub fn load_days() -> Result<Vec<Day>> {
    let prefix = format!("replays/{}-", idx().name.to_lowercase());
    let mut files: Vec<String> = std::fs::read_dir("replays")?
        .flatten()
        .map(|e| e.path().to_string_lossy().to_string())
        .filter(|p| p.starts_with(&prefix) && p.ends_with(".json"))
        .collect();
    files.sort();
    Ok(files.iter().filter_map(|f| serde_json::from_str(&std::fs::read_to_string(f).ok()?).ok()).collect())
}

pub fn rows(days: &[Day]) -> Vec<ExpiryRow> {
    let mut by: BTreeMap<String, Vec<&Day>> = BTreeMap::new();
    for d in days {
        by.entry(d.expiry.clone()).or_default().push(d);
    }
    let mut out = Vec::new();
    for (exp, ds) in by {
        let Ok(exp_date) = chrono::NaiveDate::parse_from_str(&exp, "%Y-%m-%d") else { continue };
        // only finished expiries: the last saved day must be the expiry day itself
        let last = ds.last().unwrap();
        if last.date != exp {
            continue;
        }
        let Some((start, _, _, _)) = day_points(ds[0]) else { continue };
        let Some((e_open, end, _, _)) = day_points(last) else { continue };
        let (mut hi, mut lo) = (f64::MIN, f64::MAX);
        for d in &ds {
            if let Some((_, _, h, l)) = day_points(d) {
                hi = hi.max(h);
                lo = lo.min(l);
            }
        }
        let first = chrono::NaiveDate::parse_from_str(&ds[0].date, "%Y-%m-%d").unwrap_or(exp_date);
        let lot = last.lot as f64;
        // calendar days left, counted to 15:30 on expiry day (≈ 0.26 day from 09:20)
        let week = sell(start, end, (exp_date - first).num_days() as f64 + 0.26, ds[0].vix.unwrap_or(13.0), lot);
        let eday = Some(sell(e_open, end, 0.26, last.vix.unwrap_or(13.0), lot));
        out.push(ExpiryRow { expiry: exp, days: ds.len(), start, end, high: hi, low: lo, week, eday });
    }
    out
}

pub fn report(rows: &[ExpiryRow]) -> String {
    use std::fmt::Write as _;
    let inr = crate::ui::inr;
    let mut s = String::new();
    let _ = writeln!(s, "{} expiries · option-SELLER view · priced at India VIX (modelled) · per 1 lot\n", rows.len());
    let _ = writeln!(
        s,
        "{:<11} {:>4} {:>8} {:>8} {:>7} {:>7} │ {:>14} {:>9} {:>10} │ {:>14} {:>9} {:>10}",
        "expiry", "days", "start", "end", "move", "range", "WEEK straddle", "payoff", "P&L/lot", "EXPIRY-DAY", "payoff", "P&L/lot"
    );
    let (mut wa, mut ea, mut wp, mut ep) = (0, 0, 0.0, 0.0);
    for r in rows {
        let e = r.eday.as_ref().unwrap();
        let flag = |a: bool| if a { "✗ against" } else { "✓" };
        let _ = writeln!(
            s,
            "{:<11} {:>4} {:>8.0} {:>8.0} {:>+7.0} {:>7.0} │ {:>5.0} @{:<6.0}{:>2} {:>9.1} {:>10} │ {:>5.0} @{:<6.0}{:>2} {:>9.1} {:>10}",
            r.expiry, r.days, r.start, r.end, r.end - r.start, r.high - r.low,
            r.week.strike, r.week.premium, "", r.week.payoff, inr(r.week.pnl_lot),
            e.strike, e.premium, "", e.payoff, inr(e.pnl_lot),
        );
        let _ = writeln!(s, "{:>58}{:<26}{:>38}", "", flag(r.week.against()), flag(e.against()));
        wa += r.week.against() as usize;
        ea += e.against() as usize;
        wp += r.week.pnl_lot;
        ep += e.pnl_lot;
    }
    let n = rows.len().max(1);
    let _ = writeln!(s, "\nWEEK straddle:       moved against in {wa} of {} expiries · total {} · avg {} per expiry", rows.len(), inr(wp), inr(wp / n as f64));
    let _ = writeln!(s, "EXPIRY-DAY straddle: moved against in {ea} of {} expiries · total {} · avg {} per expiry", rows.len(), inr(ep), inr(ep / n as f64));
    let worst = rows.iter().map(|r| r.week.pnl_lot).fold(f64::MAX, f64::min);
    let _ = writeln!(s, "Worst single week: {} · i.e. one bad expiry vs the average win — size so you survive it.", inr(worst));
    let _ = writeln!(s, "\nModelled premiums (Black-Scholes at VIX), no charges, no margin cost, held to expiry with no stop.");
    let _ = writeln!(s, "Educational only, not investment advice.");
    s
}

pub fn expiry_stats() -> Result<()> {
    let days = load_days()?;
    let r = rows(&days);
    let text = report(&r);
    print!("{text}");
    std::fs::create_dir_all("reports")?;
    std::fs::write(format!("reports/expiry-stats-{}.txt", idx().name.to_lowercase()), &text)?;
    Ok(())
}

//! `nifty-terminal fetch [N]` — download the last N days (default 60) from Kite for replays,
//! plus two years of daily candles for the long-term levels. Needs `nifty-terminal login` first.
//!
//! What Kite still has for an old day:
//!   • the index, minute by minute                          → real
//!   • the futures contract that is still trading today     → real, but for older days it was then
//!     a far-month contract, so its volume and OI are thinner than the near month's were
//!   • weekly options: only while that expiry is still listed (roughly the last week).
//!     Older days get a modelled chain (Black-Scholes at that day's India VIX), without OI.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{anyhow, Result};
use chrono::{Datelike, NaiveDate, Weekday};

use crate::{idx, kite};

fn sleep() -> tokio::time::Sleep {
    tokio::time::sleep(std::time::Duration::from_millis(380)) // Kite allows ~3 history calls a second
}

/// The expiry on or after `d`: weekly for NIFTY (Tuesday) and SENSEX (Thursday), monthly for
/// BANKNIFTY (the month's last Tuesday). Holidays move real expiries a day earlier; for a
/// modelled chain one day doesn't matter.
pub fn weekly_expiry(d: NaiveDate) -> NaiveDate {
    if idx().name == "BANKNIFTY" {
        return monthly_expiry(d);
    }
    let target = if idx().name == "SENSEX" { Weekday::Thu } else { Weekday::Tue };
    let mut e = d;
    while e.weekday() != target {
        e = e.succ_opt().unwrap();
    }
    e
}

/// The last Tuesday of `d`'s month, or of the next month once that has passed.
pub fn monthly_expiry(d: NaiveDate) -> NaiveDate {
    let last_tue = |y: i32, m: u32| {
        let first_next = if m == 12 { NaiveDate::from_ymd_opt(y + 1, 1, 1) } else { NaiveDate::from_ymd_opt(y, m + 1, 1) }.unwrap();
        let mut e = first_next.pred_opt().unwrap();
        while e.weekday() != Weekday::Tue {
            e = e.pred_opt().unwrap();
        }
        e
    };
    let e = last_tue(d.year(), d.month());
    if e >= d {
        e
    } else if d.month() == 12 {
        last_tue(d.year() + 1, 1)
    } else {
        last_tue(d.year(), d.month() + 1)
    }
}

/// Today is a complete day (and can be saved for replays) once the market has closed.
fn today_closed() -> bool {
    let n = crate::now();
    n.format("%H%M").to_string().as_str() >= "1531"
}

pub async fn fetch(args: Vec<String>) -> Result<()> {
    let creds = kite::Creds::load().map_err(|e| anyhow!("{e}\n→ run `nifty-terminal login` first (once a day)"))?;
    let n: i64 = args.iter().find_map(|a| a.parse().ok()).unwrap_or(60);
    let ix = idx();
    let name = ix.name.to_lowercase();
    std::fs::create_dir_all("history")?;
    std::fs::create_dir_all("replays")?;
    let today = crate::now().date_naive();

    // 1. two years of daily candles → long-term levels
    let daily = kite::history(&creds, ix.spot_token, "day", &format!("{} 00:00:00", today - chrono::Duration::days(730)), &format!("{today} 23:59:59"), false).await?;
    let rows: Vec<(String, f64, f64, f64, f64)> = daily
        .iter()
        .map(|c| (chrono::DateTime::from_timestamp(c.0 + 19_800, 0).unwrap().format("%Y-%m-%d").to_string(), c.1, c.2, c.3, c.4))
        .collect();
    std::fs::write(crate::levels::daily_file(), serde_json::to_string(&rows)?)?;
    println!("daily candles: {} days → {}", rows.len(), crate::levels::daily_file());
    sleep().await;

    // 2. India VIX by day (IV for modelled chains)
    let mut vix: BTreeMap<String, f64> = BTreeMap::new();
    if let Ok((vt, _)) = kite::india_vix(&creds).await {
        sleep().await;
        for c in kite::history(&creds, vt, "day", &format!("{} 00:00:00", today - chrono::Duration::days(n + 10)), &format!("{today} 23:59:59"), false).await.unwrap_or_default() {
            vix.insert(chrono::DateTime::from_timestamp(c.0 + 19_800, 0).unwrap().format("%Y-%m-%d").to_string(), c.4);
        }
    }

    // 3. what is still listed
    let derivs = kite::derivatives(&creds).await?;
    let futs: Vec<_> = derivs.iter().filter(|d| d.4 == "FUT").collect();
    let opt_expiries: BTreeSet<String> = derivs.iter().filter(|d| d.4 == "CE" || d.4 == "PE").map(|d| d.2.clone()).collect();

    // 4. day by day
    // today counts too once the market has closed (its weekly options are still listed → real OI)
    let last_day = if today_closed() { today.to_string() } else { (today - chrono::Duration::days(1)).to_string() };
    let days: Vec<&(String, f64, f64, f64, f64)> = rows.iter().filter(|r| r.0 <= last_day && r.0 >= (today - chrono::Duration::days(n)).to_string()).collect();
    let (mut saved, mut skipped) = (0, 0);
    for (i, r) in days.iter().enumerate() {
        let path = format!("replays/{name}-{}.json", r.0);
        if std::path::Path::new(&path).exists() {
            skipped += 1;
            continue;
        }
        let d = NaiveDate::parse_from_str(&r.0, "%Y-%m-%d")?;
        let (from, to) = (format!("{d} 09:15:00"), format!("{d} 15:30:00"));
        let spot = kite::history(&creds, ix.spot_token, "minute", &from, &to, false).await?;
        sleep().await;
        if spot.is_empty() {
            continue;
        }
        let prev_close = rows.iter().filter(|x| x.0 < r.0).last().map(|x| x.4).unwrap_or(spot[0].1);
        // the soonest future still listed whose expiry is after this day
        let fut = futs.iter().filter(|f| f.2 >= r.0).min_by(|a, b| a.2.cmp(&b.2));
        let fut_bars = match fut {
            Some(f) => {
                let b = kite::history(&creds, f.0, "5minute", &from, &to, true).await.unwrap_or_default();
                sleep().await;
                b
            }
            None => Vec::new(),
        };
        let expiry = weekly_expiry(d);
        // real options if that weekly expiry is still listed (holiday → a day earlier)
        let listed = [expiry, expiry.pred_opt().unwrap()].into_iter().map(|e| e.to_string()).find(|e| opt_expiries.contains(e));
        let mut options = Vec::new();
        if let Some(e) = &listed {
            let (lo, hi) = spot.iter().fold((f64::MAX, f64::MIN), |a, c| (a.0.min(c.3), a.1.max(c.2)));
            let pad = crate::pts(300.0);
            for o in derivs.iter().filter(|o| &o.2 == e && (o.4 == "CE" || o.4 == "PE") && o.3 >= lo - pad && o.3 <= hi + pad) {
                let bars = kite::history(&creds, o.0, "15minute", &from, &to, true).await.unwrap_or_default();
                sleep().await;
                if !bars.is_empty() {
                    options.push(serde_json::json!({"token": o.0, "symbol": o.1, "strike": o.3, "is_call": o.4 == "CE", "bars": bars}));
                }
            }
        }
        let day = serde_json::json!({
            "date": r.0,
            "index": ix.name,
            "prev_close": prev_close,
            "expiry": listed.clone().unwrap_or(expiry.to_string()),
            "lot": fut.map(|f| f.5).unwrap_or(ix.lot),
            "vix": vix.get(&r.0),
            "note": if options.is_empty() {
                "Index: real (Kite minute data). Future: the contract still listed today (thinner then). Options: modelled at that day's India VIX — Kite no longer lists that expiry, so no OI."
            } else {
                "Index, future and options from Kite historical data. Order-book depth is made up."
            },
            "spot": spot.iter().map(|c| (c.0, c.1, c.2, c.3, c.4)).collect::<Vec<_>>(),
            "fut": {"token": fut.map(|f| f.0).unwrap_or(0), "symbol": fut.map(|f| f.1.clone()).unwrap_or_default(), "bars": fut_bars},
            "options": options,
        });
        std::fs::write(&path, serde_json::to_string(&day)?)?;
        saved += 1;
        println!(
            "[{}/{}] {} · {} spot minutes · {} future bars · {}",
            i + 1,
            days.len(),
            r.0,
            spot.len(),
            day["fut"]["bars"].as_array().map(|a| a.len()).unwrap_or(0),
            if options.is_empty() { "options modelled".to_string() } else { format!("{} real options", options.len()) }
        );
    }
    println!("done: {saved} new day(s), {skipped} already saved. Replay one: nifty-terminal replay YYYY-MM-DD");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bank_nifty_expiry_is_the_last_tuesday_of_the_month() {
        let d = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
        assert_eq!(monthly_expiry(d("2026-12-14")), d("2026-12-29"));
        assert_eq!(monthly_expiry(d("2026-12-29")), d("2026-12-29"));
        assert_eq!(monthly_expiry(d("2026-12-30")), d("2027-01-26"));
        assert_eq!(monthly_expiry(d("2026-11-03")), d("2026-11-24"));
    }
}

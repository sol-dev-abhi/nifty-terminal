//! `nifty-terminal style [tradebook.csv …]` — your trading style, from your own fills.
//!
//! Reads Zerodha Console tradebook CSVs (console.zerodha.com → Reports → Tradebook → F&O → export).
//! With no path it uses every tradebook*.csv in this folder and in ~/Downloads.
//! Builds round trips, measures what tends to work and not work FOR YOU, prints it, and saves
//! style.json, which Saarthi's advice (A) shows at the top.

use std::collections::BTreeMap;

use anyhow::{anyhow, Result};
use chrono::{NaiveDate, NaiveDateTime, Timelike};

use crate::levels;
use crate::review::{round_trips, RoundTrip};

pub const FILE: &str = "style.json";

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, Default)]
pub struct Style {
    pub built: String,
    pub from: String,
    pub to: String,
    pub trips: usize,
    pub sections: Vec<(String, Vec<String>)>,
}

/// (unix s, symbol, is_call, is_buy, qty, lot, price)
type Fill = (i64, String, bool, bool, u32, u32, f64);

fn lot_of(sym: &str) -> u32 {
    if sym.starts_with("BANKNIFTY") {
        30
    } else if sym.starts_with("FINNIFTY") {
        65
    } else if sym.starts_with("NIFTY") {
        crate::NIFTY.lot
    } else if sym.starts_with("SENSEX") {
        crate::SENSEX.lot
    } else {
        1
    }
}

/// Read one Console tradebook CSV (also accepts Kite web's tradebook column names).
#[cfg(test)]
pub fn read_csv(path: &str) -> Result<Vec<Fill>> {
    Ok(read_csv_ids(path)?.into_iter().map(|x| x.1).collect())
}

/// Fills with a duplicate key (the whole row; empty if the file has no trade_id column).
pub fn read_csv_ids(path: &str) -> Result<Vec<(String, Fill)>> {
    let mut r = csv::ReaderBuilder::new().flexible(true).from_path(path)?;
    let head: Vec<String> = r.headers()?.iter().map(|h| h.trim().to_lowercase().replace(' ', "_")).collect();
    let col = |names: &[&str]| head.iter().position(|h| names.contains(&h.as_str()));
    let (Some(sym), Some(side), Some(qty), Some(px)) = (
        col(&["symbol", "tradingsymbol", "instrument"]),
        col(&["trade_type", "type", "transaction_type"]),
        col(&["quantity", "qty", "qty."]),
        col(&["price", "avg._price", "average_price"]),
    ) else {
        return Err(anyhow!("{path}: not a Zerodha tradebook (need symbol, trade_type, quantity, price columns)"));
    };
    let time = col(&["order_execution_time", "trade_time", "time", "fill_timestamp"]);
    let date = col(&["trade_date", "date"]);
    let id = col(&["trade_id"]);
    let mut out = Vec::new();
    for row in r.records().flatten() {
        let get = |i: usize| row.get(i).unwrap_or("").trim().to_string();
        let s = get(sym).to_uppercase();
        if !(s.ends_with("CE") || s.ends_with("PE") || s.ends_with("FUT")) {
            continue;
        }
        let stamp = time.map(get).unwrap_or_default().replace('T', " ");
        let at = NaiveDateTime::parse_from_str(&stamp, "%Y-%m-%d %H:%M:%S")
            .or_else(|_| NaiveDateTime::parse_from_str(&format!("{} {}", date.map(get).unwrap_or_default(), stamp), "%Y-%m-%d %H:%M:%S"))
            .ok();
        let Some(at) = at else { continue };
        let (Ok(q), Ok(p)) = (get(qty).replace(',', "").parse::<f64>(), get(px).replace(',', "").parse::<f64>()) else { continue };
        // only a row identical in every column (two overlapping exports) is a duplicate:
        // trade_id alone repeats across genuinely different fills
        let key = if id.is_some() { row.iter().collect::<Vec<_>>().join("|") } else { String::new() };
        out.push((key, (
            at.and_utc().timestamp() - 19_800,
            s.clone(),
            s.ends_with("CE"),
            get(side).to_lowercase().starts_with('b'),
            q.abs() as u32,
            lot_of(&s),
            p,
        )));
    }
    Ok(out)
}

fn ist(t: i64) -> NaiveDateTime {
    chrono::DateTime::from_timestamp(t + 19_800, 0).unwrap().naive_utc()
}

/// Weekly / monthly expiry date written in an option symbol, e.g. NIFTY26D1525900CE → 2026-12-15,
/// NIFTY26DEC26000CE → last Tuesday of Dec 2026 (approximate: monthly = last expiry weekday).
fn expiry_of(sym: &str) -> Option<NaiveDate> {
    let name_len = ["BANKNIFTY", "FINNIFTY", "MIDCPNIFTY", "SENSEX", "BANKEX", "NIFTY"].iter().find(|n| sym.starts_with(**n))?.len();
    let rest = &sym[name_len..];
    let yy: i32 = rest.get(0..2)?.parse().ok()?;
    let year = 2000 + yy;
    let months = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];
    if let Some(m) = months.iter().position(|m| rest.get(2..5) == Some(*m)) {
        // monthly: last Tuesday (NIFTY) / Thursday (SENSEX) of the month
        let next = if m == 11 { NaiveDate::from_ymd_opt(year + 1, 1, 1)? } else { NaiveDate::from_ymd_opt(year, m as u32 + 2, 1)? };
        let mut d = next.pred_opt()?;
        let target = if sym.starts_with("SENSEX") || sym.starts_with("BANKEX") { chrono::Weekday::Thu } else { chrono::Weekday::Tue };
        while chrono::Datelike::weekday(&d) != target {
            d = d.pred_opt()?;
        }
        return Some(d);
    }
    let m = match rest.get(2..3)? {
        c @ ("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9") => c.parse().ok()?,
        "O" => 10,
        "N" => 11,
        "D" => 12,
        _ => return None,
    };
    NaiveDate::from_ymd_opt(year, m, rest.get(3..5)?.parse().ok()?)
}

/// Index price at a moment, from a saved replay day (replays/<index>-DATE.json), if there is one.
fn index_at(t: i64, cache: &mut BTreeMap<String, Vec<(i64, f64)>>) -> Option<f64> {
    let d = ist(t).date().to_string();
    let path = format!("replays/{}-{d}.json", crate::idx().name.to_lowercase());
    let v = cache.entry(d).or_insert_with(|| {
        std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .and_then(|j| j["spot"].as_array().map(|a| a.iter().filter_map(|c| Some((c[0].as_i64()?, c[4].as_f64()?))).collect()))
            .unwrap_or_default()
    });
    v.iter().rev().find(|(m, _)| *m <= t).map(|x| x.1)
}

struct Bucket {
    n: usize,
    won: usize,
    pnl: f64,
}

impl Bucket {
    fn add(&mut self, p: f64) {
        self.n += 1;
        self.pnl += p;
        if p > 0.0 {
            self.won += 1;
        }
    }
    fn line(&self, name: &str) -> String {
        format!("{name:<26} {:>3} trades · {:>3.0}% won · {:>12}", self.n, self.won as f64 * 100.0 / self.n.max(1) as f64, crate::ui::inr(self.pnl))
    }
}

fn bucket() -> Bucket {
    Bucket { n: 0, won: 0, pnl: 0.0 }
}

/// Everything measured, then turned into "keep doing / stop doing" in a kind voice.
pub fn analyse(fills: &[Fill]) -> Style {
    let trips: Vec<RoundTrip> = round_trips(fills);
    let mut s = Style { built: crate::now().format("%Y-%m-%d %H:%M").to_string(), trips: trips.len(), ..Default::default() };
    if trips.is_empty() {
        s.sections.push(("No closed trades found".into(), vec!["The file had no option or futures round trips (buy and sell of the same symbol).".into()]));
        return s;
    }
    s.from = ist(trips.iter().map(|t| t.entry_t).min().unwrap()).date().to_string();
    s.to = ist(trips.iter().map(|t| t.exit_t).max().unwrap()).date().to_string();
    let inr = crate::ui::inr;
    let total: f64 = trips.iter().map(|t| t.pnl).sum();
    let wins: Vec<f64> = trips.iter().filter(|t| t.pnl > 0.0).map(|t| t.pnl).collect();
    let losses: Vec<f64> = trips.iter().filter(|t| t.pnl <= 0.0).map(|t| t.pnl).collect();
    let avg = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64;
    let (avg_win, avg_loss) = (avg(&wins), avg(&losses));
    let mut lots: Vec<u32> = trips.iter().map(|t| t.lots).collect();
    lots.sort();
    let median_lots = lots[lots.len() / 2].max(1);
    let biggest_loss = trips.iter().map(|t| t.pnl).fold(0.0, f64::min);
    let days: BTreeMap<NaiveDate, Vec<&RoundTrip>> = trips.iter().fold(BTreeMap::new(), |mut m, t| {
        m.entry(ist(t.entry_t).date()).or_insert_with(Vec::new).push(t);
        m
    });

    // ── buckets ──
    let mut by_time: BTreeMap<&str, Bucket> = BTreeMap::new();
    let mut by_hold: BTreeMap<&str, Bucket> = BTreeMap::new();
    let mut by_side: BTreeMap<&str, Bucket> = BTreeMap::new();
    let (mut small, mut big) = (bucket(), bucket());
    let (mut expiry_day, mut other_day) = (bucket(), bucket());
    for t in &trips {
        let h = ist(t.entry_t);
        let mins = h.hour() * 60 + h.minute();
        let slot = match mins {
            ..=584 => "1 · 09:15–09:44 open",
            585..=689 => "2 · 09:45–11:29 morning",
            690..=809 => "3 · 11:30–13:29 midday",
            810..=869 => "4 · 13:30–14:29 afternoon",
            _ => "5 · 14:30–15:30 last hour",
        };
        by_time.entry(slot).or_insert_with(bucket).add(t.pnl);
        let hold = match t.minutes {
            ..=4 => "1 · under 5 min",
            5..=29 => "2 · 5–30 min",
            30..=119 => "3 · 30 min – 2 h",
            _ => "4 · over 2 h",
        };
        by_hold.entry(hold).or_insert_with(bucket).add(t.pnl);
        let side = match (t.long, t.symbol.ends_with("FUT"), t.symbol.ends_with("CE")) {
            (_, true, _) => if t.long { "futures long" } else { "futures short" },
            (true, _, true) => "bought calls",
            (true, _, false) => "bought puts",
            (false, _, true) => "sold calls",
            (false, _, false) => "sold puts",
        };
        by_side.entry(side).or_insert_with(bucket).add(t.pnl);
        if t.lots > median_lots * 3 / 2 { &mut big } else { &mut small }.add(t.pnl);
        if expiry_of(&t.symbol) == Some(h.date()) { &mut expiry_day } else { &mut other_day }.add(t.pnl);
    }

    // ── revenge: a new trade within 15 min of closing a loser, with more lots ──
    let mut sorted: Vec<&RoundTrip> = trips.iter().collect();
    sorted.sort_by_key(|t| t.entry_t);
    let mut revenge = bucket();
    for (i, t) in sorted.iter().enumerate() {
        let prev_loser = sorted[..i].iter().filter(|p| p.pnl < 0.0 && p.exit_t <= t.entry_t && t.entry_t - p.exit_t <= 900).max_by_key(|p| p.exit_t);
        if let Some(p) = prev_loser {
            if t.lots > p.lots {
                revenge.add(t.pnl);
            }
        }
    }
    // ── averaging down: buying more of a long option below the average price ──
    // counted once per symbol per minute (one order often fills in many pieces)
    let mut avg_down_at: std::collections::HashSet<(String, i64)> = Default::default();
    let mut pos: BTreeMap<&str, (i64, f64)> = BTreeMap::new();
    let mut fs: Vec<&Fill> = fills.iter().collect();
    fs.sort_by_key(|f| f.0);
    for f in fs {
        let e = pos.entry(f.1.as_str()).or_insert((0, 0.0));
        if f.3 {
            if e.0 > 0 && f.6 < e.1 * 0.9 {
                avg_down_at.insert((f.1.clone(), f.0 / 60));
            }
            if e.0 >= 0 {
                e.1 = (e.1 * e.0 as f64 + f.6 * f.4 as f64) / (e.0 + f.4 as i64) as f64;
            }
            e.0 += f.4 as i64;
        } else {
            e.0 -= f.4 as i64;
            if e.0 <= 0 {
                *e = (e.0, if e.0 < 0 { f.6 } else { 0.0 });
            }
        }
    }
    let avg_down = avg_down_at.len();
    // ── busy days vs calm days ──
    let mut n_per_day: Vec<usize> = days.values().map(|v| v.len()).collect();
    n_per_day.sort();
    let busy_cut = n_per_day[n_per_day.len() / 2].max(3);
    let (mut busy, mut calm) = (bucket(), bucket());
    for v in days.values() {
        let p: f64 = v.iter().map(|t| t.pnl).sum();
        if v.len() > busy_cut { &mut busy } else { &mut calm }.add(p);
    }
    // ── after the day's first loss ──
    let mut after_loss = bucket();
    for v in days.values() {
        let mut v = v.clone();
        v.sort_by_key(|t| t.entry_t);
        if let Some(i) = v.iter().position(|t| t.pnl < 0.0) {
            for t in &v[i + 1..] {
                after_loss.add(t.pnl);
            }
        }
    }
    // ── entries against long-term levels (needs replays/ for the index price at entry) ──
    let lt_days = levels::load();
    let mut cache = BTreeMap::new();
    let (mut into_level, mut clear) = (bucket(), bucket());
    for t in &trips {
        // the index file / levels are for the current index only
        let other = if crate::idx().name == "NIFTY" { t.symbol.starts_with("SENSEX") || t.symbol.starts_with("BANKNIFTY") } else { !t.symbol.starts_with(crate::idx().name) };
        if other {
            continue;
        }
        let (Some(px), false) = (index_at(t.entry_t, &mut cache), lt_days.is_empty()) else { continue };
        let lv = levels::levels(&lt_days, ist(t.entry_t).date());
        let (below, above) = levels::around(&lv, px);
        // bullish entry right under a long-term ceiling, or bearish right above a floor
        let blocked = if t.bullish { above.is_some_and(|l| l.price - px <= crate::pts(30.0)) } else { below.is_some_and(|l| px - l.price <= crate::pts(30.0)) };
        if blocked { &mut into_level } else { &mut clear }.add(t.pnl);
    }

    // ── summary ──
    s.sections.push((
        format!("Your numbers ({} → {}, {} closed trades, {} days)", s.from, s.to, trips.len(), days.len()),
        vec![
            format!("Net {} · won {:.0}% of trades", inr(total), wins.len() as f64 * 100.0 / trips.len() as f64),
            format!("Average win {} vs average loss {} → each win pays {:.2}× a loss", inr(avg_win), inr(avg_loss), avg_win / avg_loss.abs().max(1.0)),
            format!("Usual size {median_lots} lots · biggest single loss {}", inr(biggest_loss)),
            format!(
                "To break even at this payoff you need to win {:.0}% of trades",
                100.0 * avg_loss.abs() / (avg_win + avg_loss.abs()).max(1.0)
            ),
        ],
    ));
    let table = |m: &BTreeMap<&str, Bucket>| m.iter().map(|(k, b)| b.line(k.split(" · ").last().unwrap_or(k))).collect::<Vec<_>>();
    s.sections.push(("When you enter".into(), table(&by_time)));
    s.sections.push(("How long you hold".into(), table(&by_hold)));
    s.sections.push(("What you trade".into(), table(&by_side)));
    let mut habits = vec![
        small.line(&format!("normal size (≤{} lots)", median_lots * 3 / 2)),
        big.line("big size"),
        expiry_day.line("expiry-day trades"),
        other_day.line("other days"),
        calm.line(&format!("days with ≤{busy_cut} trades")).replace(" trades ·", " days ·"),
        busy.line(&format!("days with >{busy_cut} trades")).replace(" trades ·", " days ·"),
        after_loss.line("after the day's 1st loss"),
        revenge.line("bigger re-entry ≤15m after a loss"),
        format!("averaged down (bought more 10%+ below your price): {avg_down} time(s)"),
    ];
    if into_level.n + clear.n > 0 {
        habits.push(into_level.line("into a long-term level"));
        habits.push(clear.line("with room to the next level"));
    }
    s.sections.push(("Habits".into(), habits));

    // ── keep doing / stop doing ──
    let best_of = |m: &BTreeMap<&str, Bucket>| m.iter().filter(|(_, b)| b.n >= 3).max_by(|a, b| a.1.pnl.total_cmp(&b.1.pnl)).map(|(k, b)| (k.split(" · ").last().unwrap_or(k).to_string(), b.pnl));
    let worst_of = |m: &BTreeMap<&str, Bucket>| m.iter().filter(|(_, b)| b.n >= 3).min_by(|a, b| a.1.pnl.total_cmp(&b.1.pnl)).map(|(k, b)| (k.split(" · ").last().unwrap_or(k).to_string(), b.pnl));
    let mut keep = Vec::new();
    let mut stop = Vec::new();
    if let Some((k, p)) = best_of(&by_time).filter(|x| x.1 > 0.0) {
        keep.push(format!("Your best window is {k} ({}). Do most of your trading there.", inr(p)));
    }
    if let Some((k, p)) = worst_of(&by_time).filter(|x| x.1 < 0.0) {
        stop.push(format!("{k} has cost you {}. Watch, don't trade, in that window for two weeks.", inr(p)));
    }
    if let Some((k, p)) = best_of(&by_side).filter(|x| x.1 > 0.0) {
        keep.push(format!("You do best when you have {k} ({}).", inr(p)));
    }
    if let Some((k, p)) = worst_of(&by_side).filter(|x| x.1 < 0.0) {
        stop.push(format!("{k}: {} so far. Pause this kind of trade until you can say why it fails.", inr(p)));
    }
    if let Some((k, p)) = worst_of(&by_hold).filter(|x| x.1 < 0.0) {
        stop.push(format!("Trades held {k} lose most ({}). Decide the exit before you enter.", inr(p)));
    }
    if big.n >= 2 && big.pnl < small.pnl {
        stop.push(format!(
            "Big size has done worse ({} on {} trades) than normal size ({}). Cap every trade at {} lots.",
            inr(big.pnl),
            big.n,
            inr(small.pnl),
            median_lots
        ));
    }
    if revenge.n > 0 && revenge.pnl < 0.0 {
        stop.push(format!(
            "{} time(s) you came back bigger within 15 minutes of a loss: {}. After a loss, 15-minute break, same or smaller size.",
            revenge.n,
            inr(revenge.pnl)
        ));
    }
    if after_loss.n >= 3 && after_loss.pnl < 0.0 {
        stop.push(format!("Trades after the day's first loss: {}. Consider two losses = done for the day.", inr(after_loss.pnl)));
    }
    if busy.n > 0 && busy.pnl < calm.pnl {
        stop.push(format!("Busy days (>{busy_cut} trades) made {} vs calm days {}. Fewer, chosen trades.", inr(busy.pnl), inr(calm.pnl)));
    }
    if expiry_day.n >= 3 && expiry_day.pnl < 0.0 {
        stop.push(format!("Expiry days: {} on {} trades. Half size on expiry day, or sit it out.", inr(expiry_day.pnl), expiry_day.n));
    }
    if avg_down > 0 {
        stop.push(format!("You averaged down {avg_down} time(s). Add to winners, not losers."));
    }
    if into_level.n >= 3 && into_level.pnl < clear.pnl {
        stop.push(format!("Entries straight into a weekly/monthly level: {}. Wait for the break or the rejection.", inr(into_level.pnl)));
    }
    if avg_win < avg_loss.abs() {
        stop.push("Your losses are bigger than your wins. Set the stop when you enter and don't move it away.".into());
    } else {
        keep.push("Your winners are bigger than your losers. That is the hard part, so protect it.".into());
    }
    if keep.is_empty() {
        keep.push("Small size, one setup, written exit: this is the base to rebuild from.".into());
    }
    s.sections.insert(0, ("Keep doing".into(), keep));
    s.sections.insert(1, ("Stop doing".into(), if stop.is_empty() { vec!["Nothing stands out as a repeated mistake.".into()] } else { stop }));
    s
}

pub fn load() -> Option<Style> {
    std::fs::read_to_string(FILE).ok().and_then(|t| serde_json::from_str(&t).ok())
}

pub async fn style(_args: Vec<String>) -> Result<()> {
    // file paths keep their case (main lowercases the other arguments)
    let mut paths: Vec<String> = std::env::args().skip(2).filter(|a| a.to_lowercase().ends_with(".csv")).collect();
    let mut reports: Vec<String> = std::env::args().skip(2).filter(|a| a.to_lowercase().ends_with(".xlsx")).collect();
    if paths.is_empty() && reports.is_empty() {
        let home = std::env::var("HOME").unwrap_or_default();
        for dir in [".".to_string(), format!("{home}/Downloads")] {
            for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let n = e.file_name().to_string_lossy().to_lowercase();
                if n.starts_with("tradebook") && n.ends_with(".csv") {
                    paths.push(e.path().to_string_lossy().into());
                }
                if n.starts_with("pnl-") && n.ends_with(".xlsx") && !n.contains('(') {
                    reports.push(e.path().to_string_lossy().into());
                }
            }
        }
    }
    if paths.is_empty() && !reports.is_empty() {
        // P&L report only: newest file
        reports.sort_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
        let path = reports.last().unwrap();
        let p = crate::pnl::read(path)?;
        println!("{path}: P&L report {} · {} contracts (no trade times — add the tradebook CSV for those)", p.period, p.rows.len());
        let s = crate::pnl::analyse(&p);
        return save_and_print(&s);
    }
    if paths.is_empty() {
        println!("No tradebook found.");
        println!("Download it: console.zerodha.com → Reports → Tradebook → segment F&O → last 30–90 days → CSV.");
        println!("Then: nifty-terminal style ~/Downloads/tradebook-XXXX-FO.csv   (or leave it in Downloads and run `nifty-terminal style`)");
        return Ok(());
    }
    let mut fills = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for p in &paths {
        let f = read_csv_ids(p)?;
        println!("{p}: {} fills", f.len());
        for (id, fill) in f {
            // the same trade in two overlapping exports counts once
            if id.is_empty() || seen.insert(id) {
                fills.push(fill);
            }
        }
    }
    // same fill in two overlapping exports → once
    fills.sort_by_key(|f| f.0);
    let s = analyse(&fills);
    save_and_print(&s)
}

fn save_and_print(s: &Style) -> Result<()> {
    std::fs::write(FILE, serde_json::to_string_pretty(s)?)?;
    println!();
    for (title, body) in &s.sections {
        println!("── {title}");
        for l in body {
            println!("   {l}");
        }
        println!();
    }
    println!("Saved {FILE}. Press A in the terminal: {} will start with this.", crate::review::PERSONA);
    println!("Educational only, not investment advice.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_console_csv_and_spots_revenge_trades() {
        let dir = std::env::temp_dir().join("style-test.csv");
        let rows = "symbol,isin,trade_date,exchange,segment,series,trade_type,auction,quantity,price,trade_id,order_id,order_execution_time\n\
NIFTY26D1525900CE,,2026-12-10,NSE,FO,,buy,false,650,100,1,1,2026-12-10T09:20:00\n\
NIFTY26D1525900CE,,2026-12-10,NSE,FO,,sell,false,650,60,2,2,2026-12-10T09:40:00\n\
NIFTY26D1525900CE,,2026-12-10,NSE,FO,,buy,false,1950,70,3,3,2026-12-10T09:45:00\n\
NIFTY26D1525900CE,,2026-12-10,NSE,FO,,buy,false,1950,50,4,4,2026-12-10T10:00:00\n\
NIFTY26D1525900CE,,2026-12-10,NSE,FO,,sell,false,3900,40,5,5,2026-12-10T10:30:00\n\
NIFTY26D1525800PE,,2026-12-11,NSE,FO,,buy,false,650,80,6,6,2026-12-11T10:00:00\n\
NIFTY26D1525800PE,,2026-12-11,NSE,FO,,sell,false,650,110,7,7,2026-12-11T10:20:00\n";
        std::fs::write(&dir, rows).unwrap();
        let f = read_csv(dir.to_str().unwrap()).unwrap();
        assert_eq!(f.len(), 7);
        assert_eq!(expiry_of("NIFTY26D1525900CE"), NaiveDate::from_ymd_opt(2026, 12, 15));
        assert_eq!(expiry_of("NIFTY26DEC26000CE"), NaiveDate::from_ymd_opt(2026, 12, 29));
        let s = analyse(&f);
        assert_eq!(s.trips, 3);
        let stop = &s.sections[1].1;
        assert!(stop.iter().any(|l| l.contains("came back bigger")), "{stop:?}");
        assert!(stop.iter().any(|l| l.contains("averaged down")), "{stop:?}");
    }
}

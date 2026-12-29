//! Studies on the saved days (replays/ + history/), each a CLI command that writes a report
//! and a small JSON the screens read:
//!
//!   nifty-terminal session-test    reports/session-backtest.md   + reports/session-stats.json
//!   nifty-terminal profile-test    reports/profile-backtest.md   + reports/profile-stats.json
//!   nifty-terminal breakout-test   reports/breakout-backtest.md  + reports/breakout-stats.json
//!
//! SESSION: Kite has only Indian market data, so "Asia hours" vs "London hours" means the Indian
//! day split at the London open (08:00 London = 13:30 IST in winter, 12:30 IST in British summer
//! time). Overnight (US) is the opening gap, from two years of daily candles.
//! PROFILE: volume profile = volume traded at each price. Value area = the 70% of volume around
//! the busiest price (POC). Yesterday's POC / VAH / VAL as levels today, where the open sits
//! against yesterday's value, the "80% rule", and options against their own value area.
//! BREAKOUT: breaks of the day's high/low, yesterday's high/low and the 5-day high/low, with
//! different confirmations (touch, 1/2/3 one-minute closes, 5-min close, 15-min close, two
//! 15-min closes, retest) and with / without high futures volume.

use crate::Bar;
use chrono::{Datelike, NaiveDate, Weekday};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap};

pub fn ist_min(t: i64) -> i64 {
    (t + 19_800).rem_euclid(86_400) / 60
}

fn bars(v: &Value) -> Vec<Bar> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|b| {
            let a = b.as_array()?;
            Some(Bar { t: a[0].as_i64()?, o: a[1].as_f64()?, h: a[2].as_f64()?, l: a[3].as_f64()?, c: a[4].as_f64()?, vol: a.get(5).and_then(|v| v.as_u64()).unwrap_or(0), buy: 0, sell: 0 })
        })
        .collect()
}

/// Saved days of one index, oldest first: (date, file JSON).
fn days(name: &str) -> Vec<(String, Value)> {
    let mut files: Vec<_> = std::fs::read_dir("replays")
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().and_then(|f| f.to_str()).is_some_and(|f| f.starts_with(&format!("{name}-")) && f.ends_with(".json")))
        .collect();
    files.sort();
    files
        .into_iter()
        .filter_map(|p| {
            let d: Value = serde_json::from_str(&std::fs::read_to_string(&p).ok()?).ok()?;
            Some((d["date"].as_str()?.to_string(), d))
        })
        .collect()
}

fn last_sunday(y: i32, m: u32) -> NaiveDate {
    let mut d = NaiveDate::from_ymd_opt(y, m + 1, 1).unwrap_or(NaiveDate::from_ymd_opt(y + 1, 1, 1).unwrap()).pred_opt().unwrap();
    while d.weekday() != Weekday::Sun {
        d = d.pred_opt().unwrap();
    }
    d
}

/// The London open in IST minutes from midnight on `day`: 13:30 (GMT) or 12:30 (BST).
pub fn london_open(day: NaiveDate) -> i64 {
    let bst = day >= last_sunday(day.year(), 3) && day < last_sunday(day.year(), 10);
    if bst { 12 * 60 + 30 } else { 13 * 60 + 30 }
}

// ─────────────────────────── volume profile helpers ───────────────────────────

/// Volume at price: each candle's volume spread evenly over the buckets it traded through.
pub fn profile(bars: &[Bar], step: f64) -> BTreeMap<i64, f64> {
    let mut p = BTreeMap::new();
    for b in bars.iter().filter(|b| b.vol > 0 && b.h >= b.l && step > 0.0) {
        let (lo, hi) = ((b.l / step).floor() as i64, (b.h / step).floor() as i64);
        let n = (hi - lo + 1) as f64;
        for k in lo..=hi {
            *p.entry(k).or_insert(0.0) += b.vol as f64 / n;
        }
    }
    p
}

/// (POC bucket, value-area low bucket, value-area high bucket): start at the busiest price and add
/// the busier pair of buckets above / below until 70% of the volume is inside.
pub fn value_area(p: &BTreeMap<i64, f64>) -> Option<(i64, i64, i64)> {
    let tot: f64 = p.values().sum();
    if tot <= 0.0 {
        return None;
    }
    let poc = *p.iter().max_by(|a, b| a.1.total_cmp(b.1))?.0;
    let (mut lo, mut hi, mut s) = (poc, poc, p[&poc]);
    let g = |k: i64| p.get(&k).copied().unwrap_or(0.0);
    let (min, max) = (*p.keys().next()?, *p.keys().last()?);
    while s < 0.7 * tot && (lo > min || hi < max) {
        let up = g(hi + 1) + g(hi + 2);
        let dn = g(lo - 1) + g(lo - 2);
        if (up >= dn && hi < max) || lo <= min {
            hi += 2;
            s += up;
        } else {
            lo -= 2;
            s += dn;
        }
    }
    Some((poc, lo.max(min), hi.min(max)))
}

/// POC / VAL / VAH as prices: POC = middle of its bucket, VAL = bottom, VAH = top.
pub fn va_prices(p: &BTreeMap<i64, f64>, step: f64) -> Option<(f64, f64, f64)> {
    let (poc, lo, hi) = value_area(p)?;
    Some(((poc as f64 + 0.5) * step, lo as f64 * step, (hi + 1) as f64 * step))
}

/// High-volume nodes (local peaks ≥ 60% of the POC) and low-volume nodes (gaps between them
/// under 25% of the POC), as bucket keys.
pub fn nodes(p: &BTreeMap<i64, f64>) -> (Vec<i64>, Vec<i64>) {
    let max = p.values().cloned().fold(0.0, f64::max);
    if max <= 0.0 {
        return (vec![], vec![]);
    }
    let g = |k: i64| p.get(&k).copied().unwrap_or(0.0);
    let (min, top) = (*p.keys().next().unwrap(), *p.keys().last().unwrap());
    let mut hvn = Vec::new();
    for k in min..=top {
        let s = (g(k - 1) + g(k) + g(k + 1)) / 3.0;
        let (sl, sr) = ((g(k - 2) + g(k - 1) + g(k)) / 3.0, (g(k) + g(k + 1) + g(k + 2)) / 3.0);
        if s >= 0.6 * max && s >= sl && s >= sr && hvn.last().map_or(true, |&h: &i64| k - h > 3) {
            hvn.push(k);
        }
    }
    let mut lvn = Vec::new();
    for w in hvn.windows(2) {
        if let Some(k) = (w[0] + 1..w[1]).min_by(|a, b| g(*a).total_cmp(&g(*b))) {
            if g(k) < 0.25 * max {
                lvn.push(k);
            }
        }
    }
    (hvn, lvn)
}

// ─────────────────────────── stats files ───────────────────────────

fn stats(file: &'static str) -> Option<&'static Value> {
    static S: std::sync::OnceLock<std::sync::Mutex<HashMap<&'static str, &'static Option<Value>>>> = std::sync::OnceLock::new();
    let m = S.get_or_init(Default::default);
    let mut g = m.lock().ok()?;
    let v = *g.entry(file).or_insert_with(|| Box::leak(Box::new(crate::home::report(file))));
    v.as_ref()
}
pub fn session_stats() -> Option<&'static Value> {
    stats("session-stats.json")
}
pub fn profile_stats() -> Option<&'static Value> {
    stats("profile-stats.json")
}
pub fn breakout_stats() -> Option<&'static Value> {
    stats("breakout-stats.json")
}

fn pct(a: u64, n: u64) -> String {
    if n == 0 { "–".into() } else { format!("{:.0}%", a as f64 * 100.0 / n as f64) }
}

// ─────────────────────────── SESSION ───────────────────────────

pub fn session_test() -> anyhow::Result<()> {
    let mut out = Map::new();
    let mut md = String::from("# Asia hours vs London hours\n\nMade by `nifty-terminal session-test`. Kite has only Indian market data, so the Indian day is split at the London open: 13:30 IST in winter, 12:30 IST in British summer time (until the last Sunday of October). Morning = 09:15 → London open (Tokyo / Hong Kong hours), afternoon = London open → 15:30. Overnight (US hours) = the opening gap, from two years of daily candles.\n\n");
    for ix in crate::ALL_INDICES {
        let name = ix.name.to_lowercase();
        let (mut n, mut same, mut nb, mut sb, mut hil, mut lol, mut rp, mut ra, mut rup, mut hs, mut hn) = (0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0.0, 0.0, 0u64, 0u64, 0u64);
        let (mut am, mut aa) = (0.0, 0.0);
        for (date, d) in days(&name) {
            let sp = bars(&d["spot"]);
            if sp.len() < 300 {
                continue;
            }
            let Ok(day) = NaiveDate::parse_from_str(&date, "%Y-%m-%d") else { continue };
            let lo_ = london_open(day);
            let px = |mi: i64| sp.iter().rev().find(|b| ist_min(b.t) <= mi).map(|b| b.c);
            let (Some(at), Some(h1a), Some(h1b)) = (px(lo_ - 1), px(lo_ - 61), px(lo_ + 59)) else { continue };
            let (o, c) = (sp[0].o, sp.last().unwrap().c);
            let (m, a) = (at - o, c - at);
            n += 1;
            same += (m * a > 0.0) as u64;
            am += (m / o).abs() * 100.0;
            aa += (a / o).abs() * 100.0;
            if (m / o).abs() >= 0.004 {
                nb += 1;
                sb += (m * a > 0.0) as u64;
            }
            let hi = sp.iter().max_by(|x, y| x.h.total_cmp(&y.h)).unwrap();
            let lo = sp.iter().min_by(|x, y| x.l.total_cmp(&y.l)).unwrap();
            hil += (ist_min(hi.t) >= lo_) as u64;
            lol += (ist_min(lo.t) >= lo_) as u64;
            let rng = |a0: i64, a1: i64| {
                let w: Vec<&Bar> = sp.iter().filter(|b| (a0..a1).contains(&ist_min(b.t))).collect();
                let h = w.iter().map(|b| b.h).fold(f64::MIN, f64::max);
                let l = w.iter().map(|b| b.l).fold(f64::MAX, f64::min);
                (h - l) / o * 100.0
            };
            let (pre, post) = (rng(lo_ - 30, lo_), rng(lo_, lo_ + 30));
            rp += pre;
            ra += post;
            rup += (post > pre) as u64;
            hn += 1;
            hs += ((at - h1a) * (h1b - at) > 0.0) as u64;
        }
        // overnight gap, from daily candles
        let daily = crate::levels::parse(&std::fs::read_to_string(format!("history/{name}-daily.json")).unwrap_or_default());
        let (mut gu, mut gd) = ([0u64; 3], [0u64; 3]); // n, continued, filled
        for w in daily.windows(2) {
            let (pc, o, h, l, c) = (w[0].4, w[1].1, w[1].2, w[1].3, w[1].4);
            let g = (o / pc - 1.0) * 100.0;
            if g >= 0.2 {
                gu[0] += 1;
                gu[1] += (c > o) as u64;
                gu[2] += (l <= pc) as u64;
            } else if g <= -0.2 {
                gd[0] += 1;
                gd[1] += (c < o) as u64;
                gd[2] += (h >= pc) as u64;
            }
        }
        if n == 0 {
            continue;
        }
        let nf = n as f64;
        out.insert(
            name.clone(),
            json!({"n": n, "same": same, "n_big": nb, "same_big": sb, "hi_london": hil, "lo_london": lol,
                   "morning_pct": am / nf, "afternoon_pct": aa / nf, "range_pre": rp / nf, "range_post": ra / nf, "post_wider": rup,
                   "hour_same": hs, "hour_n": hn, "gap_up": gu, "gap_down": gd, "daily_n": daily.len()}),
        );
        md += &format!(
            "## {} ({n} days)\n\n| question | result |\n|---|---|\n\
             | afternoon went the morning's way | {} of {n} ({}) |\n\
             | … after a big morning (≥ 0.4%) | {sb} of {nb} ({}) |\n\
             | average size: morning / afternoon | {:.2}% / {:.2}% |\n\
             | day's HIGH made after the London open | {hil} of {n} ({}) |\n\
             | day's LOW made after the London open | {lol} of {n} ({}) |\n\
             | 30-min range before / after the London open | {:.2}% / {:.2}% (after wider on {}) |\n\
             | hour before London → hour after, same direction | {hs} of {hn} ({}) |\n\
             | gap up ≥ 0.2% ({} days): closed above the open / filled the gap | {} / {} |\n\
             | gap down ≥ 0.2% ({} days): closed below the open / filled the gap | {} / {} |\n\n",
            ix.name, same, pct(same, n), pct(sb, nb), am / nf, aa / nf, pct(hil, n), pct(lol, n), rp / nf, ra / nf, pct(rup, n), pct(hs, hn),
            gu[0], pct(gu[1], gu[0]), pct(gu[2], gu[0]), gd[0], pct(gd[1], gd[0]), pct(gd[2], gd[0])
        );
    }
    md += "Educational only, not investment advice.\n";
    std::fs::create_dir_all("reports")?;
    std::fs::write("reports/session-stats.json", serde_json::to_string_pretty(&Value::Object(out))?)?;
    std::fs::write("reports/session-backtest.md", &md)?;
    println!("{md}\nwrote reports/session-backtest.md + reports/session-stats.json");
    Ok(())
}

// ─────────────────────────── PROFILE ───────────────────────────

#[derive(Default)]
struct Hit(u64, u64);
impl Hit {
    fn add(&mut self, ok: bool) {
        self.0 += ok as u64;
        self.1 += 1;
    }
}

pub fn profile_test() -> anyhow::Result<()> {
    use rand::{Rng, SeedableRng};
    let mut rng = rand::rngs::StdRng::seed_from_u64(7);
    let mut lv: BTreeMap<&str, Hit> = BTreeMap::new();
    let mut open: BTreeMap<(&str, &str), u64> = BTreeMap::new();
    let mut r80 = Hit::default();
    let mut opt: BTreeMap<(&str, &str), Vec<f64>> = BTreeMap::new();
    let mut pairs = 0;
    let mut per_ix = String::new();
    for ix in crate::ALL_INDICES {
        crate::set_thread_index(ix);
        let step = crate::profile_step();
        let name = ix.name.to_lowercase();
        let ds = days(&name);
        let mut lv_ix: BTreeMap<&str, Hit> = BTreeMap::new();
        for w in ds.windows(2) {
            let (b0, b1) = (bars(&w[0].1["fut"]["bars"]), bars(&w[1].1["fut"]["bars"]));
            if b0.len() < 60 || b1.len() < 60 {
                continue;
            }
            pairs += 1;
            let Some((poc, val, vah)) = va_prices(&profile(&b0, step), step) else { continue };
            let o = b1[0].o;
            let (thr, brk) = (o * 0.0015, o * 0.001);
            // first touch after 09:30 → did it hold: 0.15% away before a 5-min close 0.1% through?
            let test = |level: f64| -> Option<bool> {
                for i in 3..b1.len() - 1 {
                    if b1[i].l <= level && level <= b1[i].h {
                        let from_above = b1[i - 1].c > level;
                        for b in &b1[i + 1..(i + 13).min(b1.len())] {
                            if (from_above && b.c < level - brk) || (!from_above && b.c > level + brk) {
                                return Some(false);
                            }
                            if (from_above && b.h >= level + thr) || (!from_above && b.l <= level - thr) {
                                return Some(true);
                            }
                        }
                        return Some(false);
                    }
                }
                None
            };
            for (k, level) in [("yesterday's POC", poc), ("yesterday's VAH", vah), ("yesterday's VAL", val)] {
                if let Some(ok) = test(level) {
                    lv.entry(k).or_default().add(ok);
                    lv_ix.entry(k).or_default().add(ok);
                }
            }
            let pc = b0.last().unwrap().c;
            for _ in 0..3 {
                if let Some(ok) = test(pc * (1.0 + rng.gen_range(-0.01..0.01))) {
                    lv.entry("random level (control)").or_default().add(ok);
                    lv_ix.entry("random level (control)").or_default().add(ok);
                }
            }
            let c = b1.last().unwrap().c;
            let where_ = |x: f64| if x > vah { "above" } else if x < val { "below" } else { "inside" };
            *open.entry((where_(o), where_(c))).or_default() += 1;
            if where_(o) != "inside" {
                let closes: Vec<&Bar> = b1.iter().skip(5).step_by(6).collect(); // 30-min closes
                for k in 1..closes.len() {
                    let ins = |b: &Bar| val <= b.c && b.c <= vah;
                    if ins(closes[k]) && ins(closes[k - 1]) {
                        let t_in = closes[k].t;
                        let rest = b1.iter().filter(|b| b.t > t_in);
                        let hit = if where_(o) == "above" { rest.clone().any(|b| b.l <= val) } else { rest.clone().any(|b| b.h >= vah) };
                        r80.add(hit);
                        break;
                    }
                }
            }
        }
        // options against their own value area (15-min candles, recent days with real volume)
        for (_, d) in &ds {
            let fb = bars(&d["fut"]["bars"]);
            let sp = bars(&d["spot"]);
            let opts: Vec<&Value> = d["options"].as_array().into_iter().flatten().filter(|o| o["bars"].as_array().is_some_and(|b| b.iter().any(|x| x[5].as_u64().unwrap_or(0) > 0))).collect();
            if fb.len() < 60 || opts.is_empty() {
                continue;
            }
            let ob: HashMap<(i64, bool), Vec<Bar>> = opts.iter().filter_map(|o| Some(((o["strike"].as_f64()? as i64, o["is_call"].as_bool()?), bars(&o["bars"])))).collect();
            let mut ks: Vec<i64> = ob.keys().map(|k| k.0).collect();
            ks.sort();
            ks.dedup();
            let sk = ks.windows(2).map(|w| w[1] - w[0]).min().unwrap_or(50).max(1);
            let times: std::collections::BTreeSet<i64> = ob.values().flatten().map(|b| b.t).collect();
            for t in times {
                let end = t + 900;
                if !(570..=870).contains(&ist_min(end)) {
                    continue;
                }
                let Some(s) = sp.iter().rev().find(|b| b.t + 60 <= end).map(|b| b.c) else { continue };
                let done: Vec<&Bar> = fb.iter().filter(|b| b.t + 300 <= end).collect();
                let (pv, v) = done.iter().fold((0.0, 0.0), |a, b| (a.0 + (b.h + b.l + b.c) / 3.0 * b.vol as f64, a.1 + b.vol as f64));
                let Some(fp) = done.last().map(|b| b.c) else { continue };
                if v <= 0.0 {
                    continue;
                }
                let atm = ((s / sk as f64).round() as i64) * sk;
                for call in [true, false] {
                    let Some(mb) = ob.get(&(atm, call)) else { continue };
                    let hist: Vec<Bar> = mb.iter().filter(|b| b.t <= t).copied().collect();
                    let (Some(now), Some(later)) = (hist.last(), mb.iter().find(|b| b.t == t + 3600)) else { continue };
                    if hist.len() < 3 || now.c <= 0.0 {
                        continue;
                    }
                    let ostep = (now.c * 0.01).max(0.5);
                    let Some((_, oval, ovah)) = va_prices(&profile(&hist, ostep), ostep) else { continue };
                    let aligned = (fp > pv / v) == call;
                    let pos = if now.c < oval { "below VAL" } else if now.c > ovah { "above VAH" } else { "inside value" };
                    opt.entry((if aligned { "trend side" } else { "other side" }, pos)).or_default().push((later.c / now.c - 1.0) * 100.0);
                }
            }
        }
        per_ix += &format!("| {} | {} |\n", ix.name, lv_ix.iter().map(|(k, h)| format!("{k} {}/{} {}", h.0, h.1, pct(h.0, h.1))).collect::<Vec<_>>().join(" · "));
    }
    crate::set_thread_index(&crate::NIFTY);
    let mut md = format!("# Volume profile backtest\n\nMade by `nifty-terminal profile-test` from {pairs} pairs of saved days (5-minute future candles; each candle's volume spread over its high–low). Value area = 70% of the day's volume around the POC (busiest price). Read by the PROFILE view (H).\n\n## Yesterday's levels today (all 3 indices)\n\nFirst touch after 09:30. Held = moved 0.15% away from it before a 5-min close 0.1% through it (within 1 hour).\n\n| level | held |\n|---|---|\n");
    let mut lv_j = Map::new();
    for (k, h) in &lv {
        md += &format!("| {k} | {} of {} ({}) |\n", h.0, h.1, pct(h.0, h.1));
        lv_j.insert(k.to_string(), json!([h.0, h.1]));
    }
    md += &format!("\n| index | per level |\n|---|---|\n{per_ix}\n## Where the open sits against yesterday's value → where the day closed\n\n| open | closed above | inside | below |\n|---|---|---|---|\n");
    let mut open_j = Map::new();
    for w in ["above", "inside", "below"] {
        let g = |c: &str| open.get(&(w, c)).copied().unwrap_or(0);
        let n = g("above") + g("inside") + g("below");
        md += &format!("| {w} value ({n} days) | {} | {} | {} |\n", pct(g("above"), n), pct(g("inside"), n), pct(g("below"), n));
        open_j.insert(w.into(), json!({"above": g("above"), "inside": g("inside"), "below": g("below"), "n": n}));
    }
    md += &format!("\n## The \"80% rule\"\n\nOpened outside yesterday's value, then two 30-min closes back inside → reached the far side of the value area the same day: {} of {} ({}).\n\n## Options against their own value area (ATM, 15-min candles, next 1 hour)\n\n| option | where | n | avg | went up |\n|---|---|---|---|---|\n", r80.0, r80.1, pct(r80.0, r80.1));
    let mut opt_j = Map::new();
    for ((side, pos), r) in &opt {
        let n = r.len();
        let avg = r.iter().sum::<f64>() / n.max(1) as f64;
        let up = r.iter().filter(|x| **x > 0.0).count();
        md += &format!("| {side} | {pos} | {n} | {avg:+.1}% | {} |\n", pct(up as u64, n as u64));
        opt_j.insert(format!("{side}|{pos}"), json!({"n": n, "avg": avg, "up": up}));
    }
    md += "\nTrend side = CE when the future is above its VWAP, PE when below.\n\nEducational only, not investment advice.\n";
    std::fs::create_dir_all("reports")?;
    std::fs::write("reports/profile-stats.json", serde_json::to_string_pretty(&json!({"pairs": pairs, "levels": lv_j, "open": open_j, "r80": [r80.0, r80.1], "opt": opt_j}))?)?;
    std::fs::write("reports/profile-backtest.md", &md)?;
    println!("{md}\nwrote reports/profile-backtest.md + reports/profile-stats.json");
    Ok(())
}

// ─────────────────────────── BREAKOUT ───────────────────────────

/// One break, entered at the confirmation: (+30 min, +60 min in bp = 0.01%, came back through
/// within 15 min, still beyond after 15 min, entry distance past the level in bp).
#[derive(Clone, Copy)]
pub struct Out {
    r30: f64,
    r60: f64,
    back: bool,
    held: bool,
    late: f64,
}

/// The bar index where each confirmation happened, for a break at bar `b` of `lvl`.
pub fn confirmations(sp: &[Bar], b: usize, lvl: f64, up: bool) -> Vec<(&'static str, usize)> {
    let n = sp.len();
    let s = if up { 1.0 } else { -1.0 };
    let beyond = |j: usize| (sp[j].c - lvl) * s > 0.0;
    let mut out = vec![("touch", b)];
    for (k, name) in [(1usize, "1×1m close"), (2, "2×1m close"), (3, "3×1m close")] {
        if let Some(j) = (b + k - 1..(b + 20).min(n)).find(|&j| (j + 1 - k..=j).all(beyond)) {
            out.push((name, j));
        }
    }
    let closes_tf = |j: usize, tf: i64| (ist_min(sp[j].t) - 555 + 1).rem_euclid(tf) == 0;
    for (tf, name) in [(5i64, "5m close"), (15, "15m close")] {
        if let Some(j) = (b..(b + 3 * tf as usize).min(n)).find(|&j| closes_tf(j, tf)) {
            if beyond(j) {
                out.push((name, j));
            }
        }
    }
    let cl: Vec<usize> = (b..(b + 45).min(n)).filter(|&j| closes_tf(j, 15)).take(2).collect();
    if cl.len() == 2 && cl.iter().all(|&j| beyond(j)) {
        out.push(("2×15m close", cl[1]));
    }
    if let Some(&(_, j0)) = out.iter().find(|x| x.0 == "1×1m close") {
        let tol = lvl * 0.0003;
        let mut touched = false;
        for j in j0 + 1..(j0 + 31).min(n) {
            let near = if up { sp[j].l <= lvl + tol } else { sp[j].h >= lvl - tol };
            touched |= near;
            if touched && beyond(j) && !near {
                out.push(("retest", j));
                break;
            }
        }
    }
    out
}

fn outcome(sp: &[Bar], e: usize, lvl: f64, up: bool) -> Out {
    let n = sp.len();
    let s = if up { 1.0 } else { -1.0 };
    let k = 10_000.0 / sp[e].c;
    Out {
        r30: (sp[(e + 30).min(n - 1)].c - sp[e].c) * s * k,
        r60: (sp[(e + 60).min(n - 1)].c - sp[e].c) * s * k,
        back: (e + 1..(e + 16).min(n)).any(|j| (sp[j].c - lvl) * s < 0.0),
        held: (sp[(e + 15).min(n - 1)].c - lvl) * s > 0.0,
        late: (sp[e].c - lvl) * s * k,
    }
}

/// Futures volume of the 5-minute window holding `t`, against the 12 windows before it.
pub fn vol_ratio(fb: &[Bar], t: i64) -> Option<f64> {
    let k = fb.iter().rposition(|b| b.t <= t)?;
    if k < 6 {
        return None;
    }
    let prev: Vec<f64> = fb[k.saturating_sub(12)..k].iter().map(|b| b.vol as f64).collect();
    let avg = prev.iter().sum::<f64>() / prev.len() as f64;
    (avg > 0.0).then(|| fb[k].vol as f64 / avg)
}

pub fn breakout_test() -> anyhow::Result<()> {
    // (index or "ALL", level kind, confirmation, volume) → outcomes
    let mut acc: BTreeMap<(String, &str, &str, &str), Vec<Out>> = BTreeMap::new();
    let mut ndays = Map::new();
    for ix in crate::ALL_INDICES {
        let name = ix.name.to_lowercase();
        let daily = crate::levels::parse(&std::fs::read_to_string(format!("history/{name}-daily.json")).unwrap_or_default());
        let mut nd = 0;
        for (date, d) in days(&name) {
            let (sp, fb) = (bars(&d["spot"]), bars(&d["fut"]["bars"]));
            let Ok(day) = NaiveDate::parse_from_str(&date, "%Y-%m-%d") else { continue };
            let past: Vec<_> = daily.iter().filter(|x| x.0 < day).collect();
            if sp.len() < 300 || fb.len() < 60 || past.len() < 5 {
                continue;
            }
            nd += 1;
            let y = past[past.len() - 1];
            let w5 = &past[past.len() - 5..];
            let (wh, wl) = (w5.iter().map(|x| x.2).fold(f64::MIN, f64::max), w5.iter().map(|x| x.3).fold(f64::MAX, f64::min));
            for (kind, b, lvl, up) in breaks(&sp, y.2, y.3, wh, wl, 61) {
                let vr = vol_ratio(&fb, sp[b].t).unwrap_or(0.0);
                let vol = if vr >= 1.5 { "high volume" } else { "normal volume" };
                for (conf, e) in confirmations(&sp, b, lvl, up) {
                    if e + 60 >= sp.len() {
                        continue;
                    }
                    let o = outcome(&sp, e, lvl, up);
                    if std::env::var("BO_LIST").is_ok() && ix.name == "NIFTY" && conf == "2×15m close" {
                        let (mb, me) = (ist_min(sp[b].t), ist_min(sp[e].t));
                        println!("LIST {date} {kind} {} {lvl:.1} break {:02}:{:02} entry {:02}:{:02} vol {vr:.1} back {} r30 {:+.1} r60 {:+.1}", if up { "UP" } else { "DOWN" }, mb / 60, mb % 60, me / 60, me % 60, o.back, o.r30, o.r60);
                    }
                    for who in [ix.name.to_string(), "ALL".to_string()] {
                        acc.entry((who.clone(), kind, conf, "any volume")).or_default().push(o);
                        acc.entry((who, kind, conf, vol)).or_default().push(o);
                    }
                }
            }
        }
        ndays.insert(ix.name.into(), json!(nd));
    }
    let mut md = String::from("# Breakouts and breakdowns\n\nMade by `nifty-terminal breakout-test` from the saved 1-minute index candles (volume from the 5-minute future). A break = price trades beyond the level, after 09:30. Levels: the day's high / low (standing at least 15 min, after 09:30), yesterday's high / low, the 5-day high / low. Entry = the close of the confirming candle. High volume = the futures 5-min window of the break traded ≥ 1.5× the average of the 12 before it.\n\nColumns: **back** = a 1-min close back through the level within 15 min · **held** = still beyond the level 15 min later · **+30m / +60m** = move from the entry in the break's direction, in bp (0.01%; NIFTY 26000: 1 bp ≈ 2.6 pts) · **win** = +60m above 0 · **late** = how far past the level the entry was (bp).\n\n");
    let mut j = Map::new();
    for who in ["NIFTY", "ALL"] {
        md += &format!("## {}\n\n| level | confirmation | volume | n | back | held | +30m | +60m | win | late |\n|---|---|---|---|---|---|---|---|---|---|\n", if who == "ALL" { "All 3 indices pooled" } else { who });
        for ((w, kind, conf, vol), v) in &acc {
            if w != who || v.len() < 8 {
                continue;
            }
            let n = v.len() as f64;
            let m = |f: fn(&Out) -> f64| v.iter().map(f).sum::<f64>() / n;
            let (back, held) = (v.iter().filter(|o| o.back).count(), v.iter().filter(|o| o.held).count());
            let win = v.iter().filter(|o| o.r60 > 0.0).count();
            md += &format!(
                "| {kind} | {conf} | {vol} | {} | {} | {} | {:+.1} | {:+.1} | {} | {:+.1} |\n",
                v.len(), pct(back as u64, v.len() as u64), pct(held as u64, v.len() as u64), m(|o| o.r30), m(|o| o.r60), pct(win as u64, v.len() as u64), m(|o| o.late)
            );
            j.insert(format!("{w}|{kind}|{conf}|{vol}"), json!({"n": v.len(), "back": back, "held": held, "r30": m(|o| o.r30), "r60": m(|o| o.r60), "win": win, "late": m(|o| o.late)}));
        }
        md += "\n";
    }
    md += "Educational only, not investment advice.\n";
    std::fs::create_dir_all("reports")?;
    std::fs::write("reports/breakout-stats.json", serde_json::to_string_pretty(&json!({"days": ndays, "rows": j}))?)?;
    std::fs::write("reports/breakout-backtest.md", &md)?;
    println!("{md}\nwrote reports/breakout-backtest.md + reports/breakout-stats.json");
    Ok(())
}

/// Every first break of a level in a day: (kind, bar, level, up). The day's high/low must have
/// stood ≥ 15 min and been set after the first 15 min; breaks counted from 09:30 to 15:00.
/// `tail`: minutes that must follow a break (60 in the backtest, to measure it; 0 live).
pub fn breaks(sp: &[Bar], yh: f64, yl: f64, wh: f64, wl: f64, tail: usize) -> Vec<(&'static str, usize, f64, bool)> {
    let mut out = Vec::new();
    let mut seen: Vec<(bool, i64)> = Vec::new();
    let n = sp.len();
    let (mut hi, mut lo) = (f64::MIN, f64::MAX);
    let (mut hi_at, mut lo_at) = (0usize, 0usize);
    for b in 0..n {
        let m = ist_min(sp[b].t);
        if b > 15 && (570..=900).contains(&m) && b + tail < n {
            for (kind, lvl, up) in [("yesterday's H/L", yh, true), ("yesterday's H/L", yl, false), ("5-day H/L", wh, true), ("5-day H/L", wl, false)] {
                let first = if up { hi <= lvl && sp[b].h > lvl } else { lo >= lvl && sp[b].l < lvl };
                if first {
                    out.push((kind, b, lvl, up));
                }
            }
            if m >= 585 {
                for up in [true, false] {
                    let (lvl, at) = if up { (hi, hi_at) } else { (lo, lo_at) };
                    let key = (up, (lvl * 100.0) as i64);
                    let crossed = if up { sp[b].h > lvl } else { sp[b].l < lvl };
                    if crossed && b - at >= 15 && ist_min(sp[at].t) >= 570 && !seen.contains(&key) {
                        seen.push(key);
                        out.push(("day's H/L", b, lvl, up));
                    }
                }
            }
        }
        if sp[b].h > hi {
            hi = sp[b].h;
            hi_at = b;
        }
        if sp[b].l < lo {
            lo = sp[b].l;
            lo_at = b;
        }
    }
    out
}

/// Futures volume of the 5 one-minute candles up to `b`, against the hour before (per 5 min).
pub fn vol_ratio_1m(bars: &[Bar], b: usize) -> Option<f64> {
    if b < 20 {
        return None;
    }
    let now: u64 = bars[b.saturating_sub(4)..=b].iter().map(|x| x.vol).sum();
    let prev = &bars[b.saturating_sub(64)..b.saturating_sub(4)];
    let avg = prev.iter().map(|x| x.vol as f64).sum::<f64>() / prev.len() as f64 * 5.0;
    (avg > 0.0).then(|| now as f64 / avg)
}

/// A live break of today's high / low (on today's 1-min candles, no look-ahead).
#[derive(Clone, Debug)]
pub struct LiveBreak {
    pub up: bool,
    pub level: f64,
    /// Bar index of the first trade beyond the level.
    pub at: usize,
    /// Confirmations reached so far: (name, bar index).
    pub confs: Vec<(&'static str, usize)>,
    pub vol: Option<f64>,
    /// The strongest confirmation reached (see `RANK`) and its bar.
    pub best: (&'static str, usize),
    /// First 1-min close back through the level after `best`: the break failed there.
    pub failed: Option<usize>,
}

/// Confirmations from the strongest (fewest came back) to the weakest, from the backtest.
pub const RANK: [&str; 7] = ["2×15m close", "retest", "15m close", "3×1m close", "2×1m close", "1×1m close", "touch"];

/// Today's breaks of the day's high / low so far, each with the confirmations it has reached.
pub fn live_breaks(today: &[Bar]) -> Vec<LiveBreak> {
    breaks(today, f64::NAN, f64::NAN, f64::NAN, f64::NAN, 0)
        .into_iter()
        .filter(|x| x.0 == "day's H/L")
        .map(|(_, b, level, up)| {
            let confs = confirmations(today, b, level, up);
            let best = RANK.iter().find_map(|r| confs.iter().find(|c| c.0 == *r).copied()).unwrap_or(("touch", b));
            let s = if up { 1.0 } else { -1.0 };
            let failed = (best.1 + 1..today.len()).find(|&j| (today[j].c - level) * s < 0.0);
            LiveBreak { up, level, at: b, confs, vol: vol_ratio_1m(today, b), best, failed }
        })
        .collect()
}

/// (n, came back within 15 min %, held 15 min %, +60 min bp, win %) for one breakout row:
/// NIFTY when it has 20+ cases, else the 3 indices pooled.
pub fn bo_row(kind: &str, conf: &str, vol: &str) -> Option<(u64, f64, f64, f64, f64)> {
    let rows = &breakout_stats()?["rows"];
    let pick = |who: &str| rows.get(format!("{who}|{kind}|{conf}|{vol}")).filter(|r| r["n"].as_u64().unwrap_or(0) >= 20);
    let r = pick("NIFTY").or_else(|| pick("ALL"))?;
    let n = r["n"].as_u64()?;
    let p = |k: &str| r[k].as_u64().unwrap_or(0) as f64 * 100.0 / n as f64;
    Some((n, p("back"), p("held"), r["r60"].as_f64()?, p("win")))
}

/// "held 78% · +6.4 bp in 1h · win 64% (n 45)" for NIFTY (or pooled when NIFTY is thin).
pub fn breakout_txt(kind: &str, conf: &str, vol: &str) -> Option<String> {
    let rows = &breakout_stats()?["rows"];
    let pick = |who: &str| rows.get(format!("{who}|{kind}|{conf}|{vol}")).filter(|r| r["n"].as_u64().unwrap_or(0) >= 20);
    let (who, r) = pick("NIFTY").map(|r| ("NIFTY", r)).or_else(|| pick("ALL").map(|r| ("3 indices", r)))?;
    let n = r["n"].as_u64()?;
    Some(format!(
        "held 15 min {} · {:+.1} bp in 1h · win {} ({who}, n {n})",
        pct(r["held"].as_u64()?, n),
        r["r60"].as_f64()?,
        pct(r["win"].as_u64()?, n)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(t: i64, p: f64, vol: u64) -> Bar {
        Bar { t, o: p, h: p, l: p, c: p, vol, buy: 0, sell: 0 }
    }

    #[test]
    fn value_area_holds_70_percent_around_the_poc() {
        let mut p = BTreeMap::new();
        for (k, v) in [(10, 5.0), (11, 10.0), (12, 40.0), (13, 20.0), (14, 10.0), (15, 5.0), (16, 10.0)] {
            p.insert(k, v);
        }
        let (poc, lo, hi) = value_area(&p).unwrap();
        assert_eq!(poc, 12);
        let inside: f64 = p.range(lo..=hi).map(|(_, v)| v).sum();
        assert!(inside >= 70.0 && lo <= 12 && hi >= 12, "{lo}..{hi} {inside}");
        let (pp, val, vah) = va_prices(&p, 10.0).unwrap();
        assert_eq!(pp, 125.0);
        assert!(val <= 120.0 && vah >= 130.0);
    }

    #[test]
    fn profile_spreads_a_candle_over_its_range() {
        let bar = Bar { t: 0, o: 100.0, h: 129.0, l: 100.0, c: 120.0, vol: 300, buy: 0, sell: 0 };
        let p = profile(&[bar], 10.0);
        assert_eq!(p.len(), 3);
        assert!(p.values().all(|v| (*v - 100.0).abs() < 1e-9));
    }

    #[test]
    fn nodes_find_peaks_and_the_gap_between() {
        let mut p = BTreeMap::new();
        for k in 0..30 {
            let v = if (3..=6).contains(&k) || (20..=23).contains(&k) { 100.0 } else { 5.0 };
            p.insert(k, v);
        }
        let (hvn, lvn) = nodes(&p);
        assert_eq!(hvn.len(), 2, "{hvn:?}");
        assert!(lvn.len() == 1 && lvn[0] > 6 && lvn[0] < 20);
    }

    #[test]
    fn london_open_moves_with_british_summer_time() {
        assert_eq!(london_open(NaiveDate::from_ymd_opt(2026, 12, 18).unwrap()), 13 * 60 + 30);
        assert_eq!(london_open(NaiveDate::from_ymd_opt(2026, 10, 1).unwrap()), 12 * 60 + 30);
        assert_eq!(london_open(NaiveDate::from_ymd_opt(2026, 10, 26).unwrap()), 13 * 60 + 30);
    }

    #[test]
    fn retest_and_two_15m_closes() {
        // 09:15 open; a level at 100 broken at 10:00, retested at 10:04, then away
        let t0 = 1_797_565_500; // 09:15 IST
        let mut sp: Vec<Bar> = (0..120).map(|i| b(t0 + i * 60, 99.0, 0)).collect();
        for (i, x) in sp.iter_mut().enumerate().skip(45) {
            let p = match i {
                45 => 100.5,
                46..=48 => 101.0,
                49 => 100.01,
                _ => 101.5,
            };
            *x = b(x.t, p, 0);
        }
        let c = confirmations(&sp, 45, 100.0, true);
        let get = |k: &str| c.iter().find(|x| x.0 == k).map(|x| x.1);
        assert_eq!(get("1×1m close"), Some(45));
        assert_eq!(get("retest"), Some(50));
        assert!(get("2×15m close").is_some());
    }
}

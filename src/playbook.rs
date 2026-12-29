//! Learn from what happened at supports / resistances, then suggest possible paths.
//!
//! 1. RECORD: while the terminal runs, every minute a snapshot (price, PCR, walls, OI per
//!    strike around ATM, your levels, futures buy/sell) is appended to
//!    `recordings/<index>[-demo]/<date>.jsonl`.
//! 2. LEARN: `nifty-terminal learn` replays every recorded day (and with `kite 30`, also the
//!    last 30 days of 1-minute index candles from Kite, using previous-day high/low and round
//!    numbers as levels). Each time price comes to a level it scores what happened next:
//!       BOUNCE     never closed 5+ pts through, then moved 25+ pts away
//!       FAKE-OUT   broke 5+ pts through, came back within 15 min and moved 15+ pts away
//!       BREAKDOWN  broke through and ran 25+ pts beyond without reclaiming
//!       CHOP       none of the above within 30 min
//!    grouped by the setup: support / resistance, kind of level, approach speed, OI build-up
//!    at that strike, PCR. Saved as `playbook.json` (`playbook_sensex.json`).
//! 3. PATHS (`w`): for the nearest support and resistance it looks up the same setup and
//!    turns the odds into "if this, then that" paths.
//!
//! Statistics from your own past days, not a prediction. Small samples are labelled.

use std::collections::BTreeMap;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::{idx, index_file, pts, App, SrKind};

/// One minute of market state.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Snap {
    pub t: i64,
    pub spot: f64,
    pub pcr: f64,
    pub call_wall: Option<f64>,
    pub put_wall: Option<f64>,
    /// (strike, call OI, put OI) for strikes around ATM.
    pub oi: Vec<(f64, f64, f64)>,
    /// (price, "S"/"R", tag) — your levels.
    pub levels: Vec<(f64, String, String)>,
    pub fut_buy: u64,
    pub fut_sell: u64,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Stats {
    pub n: u32,
    pub bounce: u32,
    pub fakeout: u32,
    pub breakdown: u32,
    pub chop: u32,
    /// Sum of the points moved in the winning direction (for the average).
    pub moved: f64,
}

impl Stats {
    pub fn pct(&self, x: u32) -> f64 {
        if self.n == 0 { 0.0 } else { x as f64 / self.n as f64 * 100.0 }
    }
    pub fn avg_move(&self) -> f64 {
        if self.n == 0 { 0.0 } else { self.moved / self.n as f64 }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Playbook {
    pub days: Vec<String>,
    /// "S|wall|fast|build|bull" → stats (fields can be "*" = any).
    pub stats: BTreeMap<String, Stats>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outcome {
    Bounce,
    Fakeout,
    Breakdown,
    Chop,
}

/// The setup when price arrives at a level.
#[derive(Clone, Debug, PartialEq)]
pub struct Setup {
    pub support: bool,
    pub kind: &'static str,  // wall · level · dayhl · pdhl · round
    pub speed: &'static str, // fast · slow
    pub oi: &'static str,    // build · unwind · flat · na
    pub pcr: &'static str,   // bull · neutral · bear · na
}

impl Setup {
    fn fields(&self) -> [&str; 5] {
        [if self.support { "S" } else { "R" }, self.kind, self.speed, self.oi, self.pcr]
    }
    /// Every generalisation of this setup (fields 1–4 may become "*").
    fn keys(&self) -> Vec<String> {
        let f = self.fields();
        (0..16u8)
            .map(|mask| {
                (0..5).map(|i| if i > 0 && mask & (1 << (i - 1)) != 0 { "*" } else { f[i] }).collect::<Vec<_>>().join("|")
            })
            .collect()
    }
    /// Most specific key first; drop the least important detail first: pcr, oi, speed, kind.
    fn lookup_order(&self) -> Vec<String> {
        let f = self.fields();
        let k = |a: &str, b: &str, c: &str, d: &str| format!("{}|{a}|{b}|{c}|{d}", f[0]);
        vec![
            k(f[1], f[2], f[3], f[4]),
            k(f[1], f[2], f[3], "*"),
            k(f[1], "*", f[3], "*"),
            k(f[1], f[2], "*", "*"),
            k(f[1], "*", "*", "*"),
            k("*", f[2], f[3], "*"),
            k("*", "*", f[3], "*"),
            k("*", "*", "*", "*"),
        ]
    }
}

/// Need at least this many past cases before the odds are shown as odds.
pub const MIN_CASES: u32 = 8;

impl Playbook {
    pub fn load() -> Self {
        std::fs::read_to_string(index_file("playbook.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }
    fn add(&mut self, setup: &Setup, outcome: Outcome, moved: f64) {
        for key in setup.keys() {
            let s = self.stats.entry(key).or_default();
            s.n += 1;
            s.moved += moved;
            match outcome {
                Outcome::Bounce => s.bounce += 1,
                Outcome::Fakeout => s.fakeout += 1,
                Outcome::Breakdown => s.breakdown += 1,
                Outcome::Chop => s.chop += 1,
            }
        }
    }
    /// Best-matching stats with enough cases, and the key that matched.
    pub fn lookup(&self, setup: &Setup) -> Option<(String, Stats)> {
        setup.lookup_order().into_iter().find_map(|k| self.stats.get(&k).filter(|s| s.n >= MIN_CASES).map(|s| (k, *s)))
    }
}

// ───────────── scoring one day ─────────────

/// A level to watch on one minute: (price, is_support, kind, strike OI for the OI check).
struct Lv {
    price: f64,
    support: bool,
    kind: &'static str,
}

fn pcr_bucket(pcr: f64) -> &'static str {
    match pcr {
        p if p <= 0.0 => "na",
        p if p >= 1.2 => "bull",
        p if p <= 0.8 => "bear",
        _ => "neutral",
    }
}

/// OI build-up over the last 15 minutes at the strike nearest `price`, on the side that
/// defends it (puts for a support, calls for a resistance).
fn oi_bucket(snaps: &[Snap], i: usize, price: f64, support: bool) -> &'static str {
    let at = |s: &Snap| -> Option<f64> {
        s.oi.iter().min_by(|a, b| (a.0 - price).abs().total_cmp(&(b.0 - price).abs())).map(|x| if support { x.2 } else { x.1 })
    };
    let (Some(now), Some(then)) = (at(&snaps[i]), at(&snaps[i.saturating_sub(15)])) else { return "na" };
    if then <= 0.0 {
        return "na";
    }
    match (now - then) / then {
        c if c > 0.03 => "build",
        c if c < -0.03 => "unwind",
        _ => "flat",
    }
}

/// What happened in the 30 minutes after price reached `level` at minute `i`.
/// Returns the outcome and the points moved in the decisive direction.
pub fn outcome(prices: &[f64], i: usize, level: f64, support: bool) -> (Outcome, f64) {
    let dir = if support { 1.0 } else { -1.0 }; // +1 = "away from the level, back into the range"
    let rel = |p: f64| (p - level) * dir; // >0 = on the defended side
    let end = (i + 30).min(prices.len() - 1);
    let window = &prices[i..=end];
    match window.iter().position(|p| rel(*p) < -pts(5.0)) {
        None => {
            let best = window.iter().map(|p| rel(*p)).fold(f64::MIN, f64::max);
            if best >= pts(25.0) { (Outcome::Bounce, best) } else { (Outcome::Chop, best.max(0.0)) }
        }
        Some(b) => {
            let after = &window[b..];
            let reclaim = after.iter().take(16).position(|p| rel(*p) > pts(5.0));
            if let Some(r) = reclaim {
                let best = after[r..].iter().map(|p| rel(*p)).fold(f64::MIN, f64::max);
                if best >= pts(15.0) {
                    return (Outcome::Fakeout, best);
                }
            }
            let worst = after.iter().map(|p| -rel(*p)).fold(f64::MIN, f64::max);
            if reclaim.is_none() && worst >= pts(25.0) { (Outcome::Breakdown, worst) } else { (Outcome::Chop, 0.0) }
        }
    }
}

/// Score every arrival at a level in one day of snapshots. `extra` = price-only levels
/// (previous-day high/low) that apply all day.
fn learn_day(pb: &mut Playbook, snaps: &[Snap], extra: &[(f64, bool, &'static str)]) -> usize {
    let prices: Vec<f64> = snaps.iter().map(|s| s.spot).collect();
    let mut last_hit: BTreeMap<i64, usize> = BTreeMap::new(); // level (rounded) → minute
    let mut n = 0;
    for i in 5..prices.len().saturating_sub(10) {
        let s = &snaps[i];
        let round = 2.0 * idx().step;
        let mut lvs: Vec<Lv> = Vec::new();
        if let Some(w) = s.put_wall {
            lvs.push(Lv { price: w, support: true, kind: "wall" });
        }
        if let Some(w) = s.call_wall {
            lvs.push(Lv { price: w, support: false, kind: "wall" });
        }
        for (p, sr, tag) in &s.levels {
            let kind = if tag == "DH" || tag == "DL" { "dayhl" } else { "level" };
            lvs.push(Lv { price: *p, support: sr == "S", kind });
        }
        for (p, sup, kind) in extra {
            lvs.push(Lv { price: *p, support: *sup, kind });
        }
        lvs.push(Lv { price: (prices[i - 1] / round).floor() * round, support: true, kind: "round" });
        lvs.push(Lv { price: (prices[i - 1] / round).ceil() * round, support: false, kind: "round" });

        for lv in lvs {
            // arrival: within 12 pts of the level now, more than 12 pts away a minute ago
            let (d_now, d_before) = ((prices[i] - lv.price) * if lv.support { 1.0 } else { -1.0 }, (prices[i - 1] - lv.price) * if lv.support { 1.0 } else { -1.0 });
            if !(d_now <= pts(12.0) && d_before > pts(12.0)) {
                continue;
            }
            let key = (lv.price * 100.0) as i64;
            if last_hit.get(&key).is_some_and(|m| i - m < 30) {
                continue; // one case per level per 30 minutes
            }
            last_hit.insert(key, i);
            let speed = if (prices[i] - prices[i - 5]).abs() >= pts(25.0) { "fast" } else { "slow" };
            let setup = Setup {
                support: lv.support,
                kind: lv.kind,
                speed,
                oi: if lv.kind == "pdhl" { "na" } else { oi_bucket(snaps, i, lv.price, lv.support) },
                pcr: pcr_bucket(s.pcr),
            };
            let (o, moved) = outcome(&prices, i, lv.price, lv.support);
            pb.add(&setup, o, moved);
            n += 1;
        }
    }
    n
}

// ───────────── recording (inside the app) ─────────────

pub fn recording_dir(demo: bool) -> String {
    format!("recordings/{}{}", idx().name.to_lowercase(), if demo { "-demo" } else { "" })
}

impl App {
    /// Once a minute: remember a snapshot (for paths) and append it to today's recording.
    pub fn record_minute(&mut self, now: i64) {
        let minute = now - now.rem_euclid(60);
        if minute <= self.rec_minute || self.rows.is_empty() {
            return;
        }
        self.rec_minute = minute;
        let atm = self.atm_index();
        let oi = self
            .rows
            .iter()
            .skip(atm.saturating_sub(10))
            .take(21)
            .map(|r| (r.strike, self.oi(&r.ce), self.oi(&r.pe)))
            .collect();
        let (call_wall, put_wall) = self.oi_walls();
        let (fut_buy, fut_sell) = self.fut_bars.last().map(|b| (b.buy, b.sell)).unwrap_or_default();
        let snap = Snap {
            t: minute,
            spot: self.spot,
            pcr: self.pcr(),
            call_wall,
            put_wall,
            oi,
            levels: self.levels.iter().map(|l| (l.price, if l.kind == SrKind::Support { "S" } else { "R" }.to_string(), l.tag.clone())).collect(),
            fut_buy,
            fut_sell,
        };
        let dir = recording_dir(self.mode != "LIVE");
        let file = format!("{dir}/{}.jsonl", crate::now().format("%Y-%m-%d"));
        if !crate::read_only() && std::fs::create_dir_all(&dir).is_ok() {
            if let (Ok(line), Ok(mut f)) = (serde_json::to_string(&snap), std::fs::OpenOptions::new().create(true).append(true).open(&file)) {
                use std::io::Write;
                let _ = writeln!(f, "{line}");
            }
        }
        self.minutes.push_back(snap);
        while self.minutes.len() > 90 {
            self.minutes.pop_front();
        }
    }

    /// The setup at a level right now (same buckets as `learn`).
    fn setup_now(&self, price: f64, support: bool, kind: &'static str) -> Setup {
        let snaps: Vec<Snap> = self.minutes.iter().cloned().collect();
        let five_ago = self.spot_hist.iter().rev().find(|(t, _)| *t <= crate::now().timestamp() - 300).map(|p| p.1);
        Setup {
            support,
            kind,
            speed: match five_ago {
                Some(p) if (self.spot - p).abs() >= pts(25.0) => "fast",
                _ => "slow",
            },
            oi: if snaps.len() > 1 { oi_bucket(&snaps, snaps.len() - 1, price, support) } else { "na" },
            pcr: pcr_bucket(self.pcr()),
        }
    }

    /// Nearest support below and resistance above: OI walls and your levels.
    /// (price, name, kind)
    pub fn nearest_levels(&self) -> (Option<(f64, String, &'static str)>, Option<(f64, String, &'static str)>) {
        let (call_wall, put_wall) = self.oi_walls();
        let mut all: Vec<(f64, String, &'static str, bool)> = Vec::new();
        if let Some(w) = put_wall {
            all.push((w, "put wall".into(), "wall", true));
        }
        if let Some(w) = call_wall {
            all.push((w, "call wall".into(), "wall", false));
        }
        for l in &self.levels {
            let kind = if l.tag == "DH" || l.tag == "DL" { "dayhl" } else { "level" };
            let mine = l.label().split(' ').next().unwrap_or("").to_string(); // "R", "WHS", "DL"
            let name = if l.tag.is_empty() { format!("(your {mine})") } else { format!("(your {mine}: {})", l.tag_name()) };
            all.push((l.price, name, kind, l.kind == SrKind::Support));
        }
        let sup = all.iter().filter(|l| l.3 && l.0 <= self.spot).max_by(|a, b| a.0.total_cmp(&b.0)).map(|l| (l.0, l.1.clone(), l.2));
        let res = all.iter().filter(|l| !l.3 && l.0 >= self.spot).min_by(|a, b| a.0.total_cmp(&b.0)).map(|l| (l.0, l.1.clone(), l.2));
        (sup, res)
    }

    /// Next level beyond `price` in that direction (for "breakdown → next stop").
    fn next_beyond(&self, price: f64, support: bool) -> Option<f64> {
        let (call_wall, put_wall) = self.oi_walls();
        let mut all: Vec<f64> = self.levels.iter().map(|l| l.price).collect();
        all.extend(call_wall);
        all.extend(put_wall);
        let step = 2.0 * idx().step;
        all.push(if support { ((price - 1.0) / step).floor() * step } else { ((price + 1.0) / step).ceil() * step });
        if support {
            all.into_iter().filter(|p| *p < price - pts(5.0)).max_by(|a, b| a.total_cmp(b))
        } else {
            all.into_iter().filter(|p| *p > price + pts(5.0)).min_by(|a, b| a.total_cmp(b))
        }
    }

    /// Odds at a level for signals: (stats) if there's enough history.
    pub fn level_odds(&self, price: f64, support: bool, kind: &'static str) -> Option<Stats> {
        self.playbook.lookup(&self.setup_now(price, support, kind)).map(|x| x.1)
    }

    /// Text for the `w` window: one block per side.
    pub fn paths(&self) -> Vec<(bool, Vec<String>)> {
        let (sup, res) = self.nearest_levels();
        let mut out = Vec::new();
        for (side, support) in [(sup, true), (res, false)] {
            let Some((price, name, kind)) = side else { continue };
            let setup = self.setup_now(price, support, kind);
            let dist = self.spot - price;
            let (word, toward, defenders, attack) =
                if support { ("SUPPORT", "below", "put", "BUY PE") } else { ("RESISTANCE", "above", "call", "BUY CE") };
            let mut lines = vec![format!(
                "{} {word} {price:.0} {name} · {:+.0} pts away · approach {} · {defenders} OI {} · PCR {:.2}",
                if support { "▼" } else { "▲" },
                -dist,
                setup.speed,
                match setup.oi {
                    "build" => "building (writers defending)",
                    "unwind" => "unwinding (defence leaving)",
                    "flat" => "flat",
                    _ => "n/a yet",
                },
                self.pcr()
            )];
            let next = self.next_beyond(price, support);
            let next_txt = next.map(|n| format!("{n:.0}")).unwrap_or("–".into());
            let fade = if support { "BUY CE" } else { "BUY PE" };
            match self.playbook.lookup(&setup) {
                Some((key, s)) => {
                    lines.push(format!(
                        "History ({} similar, match {key}): bounce {:.0}% · fake-out then reclaim {:.0}% · break & run {:.0}% · chop {:.0}% · avg move {:.0} pts",
                        s.n,
                        s.pct(s.bounce),
                        s.pct(s.fakeout),
                        s.pct(s.breakdown),
                        s.pct(s.chop),
                        s.avg_move()
                    ));
                    let defended = s.pct(s.bounce) + s.pct(s.fakeout);
                    let first = if s.fakeout >= s.bounce && s.fakeout >= s.breakdown {
                        format!("most likely: poke {toward} {price:.0} (stop-run) → reclaim → move back")
                    } else if s.bounce >= s.breakdown {
                        format!("most likely: hold {price:.0} and turn")
                    } else {
                        format!("most likely: break {price:.0} and run toward {next_txt}")
                    };
                    lines.push(format!("Path: {first}  (held {defended:.0}% vs broke {:.0}%)", s.pct(s.breakdown)));
                }
                None => {
                    lines.push(format!("History: fewer than {MIN_CASES} similar cases yet — run `nifty-terminal learn` after a few sessions. Rule of thumb:"));
                    lines.push(match setup.oi {
                        "build" => format!("Path: {defenders} writers adding here → a test of {price:.0} usually holds or fakes out first"),
                        "unwind" => format!("Path: {defenders} OI leaving → a clean break of {price:.0} toward {next_txt} is more likely"),
                        _ => format!("Path: no clear OI signal → watch how the first test of {price:.0} closes"),
                    });
                }
            }
            lines.push(format!(
                "  A) reclaim / hold {price:.0} for 1 min after a poke {toward} → {fade} (WALL REJECT), exit if it goes {:.0} {toward} the poke's {}",
                pts(5.0),
                if support { "low" } else { "high" }
            ));
            lines.push(format!(
                "  B) two 1-min closes {:.0}+ pts {toward} {price:.0}, {defenders} OI unwinding → {attack} toward {next_txt} (WALL BREAK)",
                pts(5.0)
            ));
            out.push((support, lines));
        }
        out
    }
}

// ───────────── `nifty-terminal learn` ─────────────

fn read_day(path: &std::path::Path) -> Vec<Snap> {
    std::fs::read_to_string(path).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

/// `nifty-terminal learn [sensex] [demo] [kite [days]]`
pub async fn learn(args: Vec<String>) -> Result<()> {
    let mut pb = Playbook::default();
    let include_demo = args.iter().any(|a| a == "demo");
    let kite_days: Option<i64> =
        args.iter().position(|a| a == "kite").map(|i| args.get(i + 1).and_then(|d| d.parse().ok()).unwrap_or(30).clamp(1, 60));
    println!("Learning {} level reactions…", idx().name);

    // 1) your recorded sessions (with OI)
    let mut dirs = vec![recording_dir(false)];
    if include_demo {
        dirs.push(recording_dir(true));
    }
    for dir in dirs {
        let mut files: Vec<_> = std::fs::read_dir(&dir).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
        files.sort();
        for f in files.iter().filter(|f| f.extension().is_some_and(|e| e == "jsonl")) {
            let snaps = read_day(f);
            let n = learn_day(&mut pb, &snaps, &[]);
            let day = f.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            println!("  {dir}/{day}: {} minutes, {n} level tests", snaps.len());
            pb.days.push(format!("{dir}/{day}"));
        }
    }

    // 2) price-only history from Kite: previous-day high / low and round numbers
    if let Some(days) = kite_days {
        let creds = crate::kite::Creds::load()?;
        let candles = crate::kite::index_minutes(&creds, days).await?;
        let mut by_day: BTreeMap<String, Vec<(i64, f64, f64, f64)>> = BTreeMap::new(); // t, high, low, close
        for c in candles {
            by_day.entry(c.0.clone()).or_default().push((c.1, c.2, c.3, c.4));
        }
        let mut prev: Option<(f64, f64)> = None;
        for (day, mins) in &by_day {
            let snaps: Vec<Snap> = mins.iter().map(|m| Snap { t: m.0, spot: m.3, ..Default::default() }).collect();
            let extra: Vec<(f64, bool, &'static str)> = match prev {
                Some((h, l)) => vec![(h, false, "pdhl"), (l, true, "pdhl"), (h, true, "pdhl"), (l, false, "pdhl")],
                None => vec![],
            };
            let n = learn_day(&mut pb, &snaps, &extra);
            println!("  kite {day}: {} minutes, {n} level tests", snaps.len());
            pb.days.push(format!("kite/{day}"));
            let (h, l) = mins.iter().fold((f64::MIN, f64::MAX), |(h, l), m| (h.max(m.1), l.min(m.2)));
            prev = Some((h, l));
        }
    }

    let file = index_file("playbook.json");
    std::fs::write(&file, serde_json::to_string_pretty(&pb)?)?;
    println!("\nSaved {file} from {} day(s).\n", pb.days.len());
    println!("{:<34} {:>5} {:>7} {:>9} {:>7} {:>6}", "setup (side|kind|speed|oi|pcr)", "cases", "bounce", "fake-out", "break", "chop");
    for (k, s) in pb.stats.iter().filter(|(k, s)| k.matches('*').count() >= 2 && s.n >= MIN_CASES) {
        println!(
            "{k:<34} {:>5} {:>6.0}% {:>8.0}% {:>6.0}% {:>5.0}%",
            s.n,
            s.pct(s.bounce),
            s.pct(s.fakeout),
            s.pct(s.breakdown),
            s.pct(s.chop)
        );
    }
    if pb.days.is_empty() {
        println!("No recordings yet. Run the terminal during market hours (it records every minute), \
                  or add `kite 30` to learn from the last 30 days of Kite candles.");
    }
    println!("\nThese are counts from past days, not predictions. Educational only, not investment advice.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outcomes_are_classified() {
        let lvl = 25_900.0;
        // comes down to 25905, turns, rallies 30 → bounce
        let bounce: Vec<f64> = (0..40).map(|i| if i < 5 { 25_920.0 - i as f64 * 3.0 } else { 25_905.0 + (i - 5) as f64 }).collect();
        assert_eq!(outcome(&bounce, 5, lvl, true).0, Outcome::Bounce);
        // dips to 25885, back above in 3 min, rallies → fake-out
        let mut fake = vec![25_905.0, 25_885.0, 25_890.0, 25_908.0];
        fake.extend((0..30).map(|i| 25_908.0 + i as f64));
        assert_eq!(outcome(&fake, 0, lvl, true).0, Outcome::Fakeout);
        // breaks and keeps falling → breakdown
        let brk: Vec<f64> = (0..40).map(|i| 25_905.0 - i as f64 * 2.0).collect();
        assert_eq!(outcome(&brk, 0, lvl, true).0, Outcome::Breakdown);
        // resistance mirror: pokes above 26100 and falls back hard → fake-out
        let mut r = vec![26_095.0, 26_112.0, 26_096.0];
        r.extend((0..30).map(|i| 26_095.0 - i as f64));
        assert_eq!(outcome(&r, 0, 26_100.0, false).0, Outcome::Fakeout);
    }

    #[test]
    fn lookup_falls_back_to_broader_setups() {
        let mut pb = Playbook::default();
        let s = Setup { support: true, kind: "wall", speed: "fast", oi: "build", pcr: "bull" };
        for _ in 0..MIN_CASES {
            pb.add(&s, Outcome::Fakeout, 30.0);
        }
        let other = Setup { pcr: "bear", ..s.clone() };
        let (key, st) = pb.lookup(&other).unwrap();
        assert_eq!(key, "S|wall|fast|build|*");
        assert_eq!(st.fakeout, MIN_CASES);
    }
}

#[cfg(test)]
mod render {
    use super::*;
    use crate::{kite, sim::Sim, Tick};

    fn demo_app() -> App {
        let mut market = Sim::new(25_960.0);
        let now = crate::now().timestamp();
        let hist = market.history(3 * 3600, 2, now);
        let (expiry, contracts, _) = kite::demo_chain();
        let mut app = App::new("DEMO", expiry, contracts.clone(), market.spot);
        app.spot_hist = hist.into();
        app.fut = Some(kite::demo_future());
        app.seed_demo_futures();
        for c in &contracts {
            let t = Tick { token: c.token, ltp: 100.0, oi: market.target_oi(c, market.spot) as u32, ..Default::default() };
            app.ticks.insert(c.token, t);
        }
        app
    }
    fn dump(app: &App) -> String {
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 46)).unwrap();
        term.draw(|f| crate::ui::draw(f, app)).unwrap();
        let b = term.backend().buffer().clone();
        (0..b.area.height).map(|y| (0..b.area.width).map(|x| b[(x, y)].symbol().to_string()).collect::<String>()).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn paths_window_and_futures_tour_render() {
        let mut app = demo_app();
        app.paths_popup = true;
        let s = dump(&app);
        assert!(s.contains("POSSIBLE PATHS") && s.contains("SUPPORT") && s.contains("RESISTANCE"));
        println!("{s}");
        app.paths_popup = false;
        app.tour = Some(14);
        app.view = crate::ui::tour_view(14).unwrap();
        let s = dump(&app);
        assert!(s.contains("FUTURES VIEW") && s.contains("VOLUME AT PRICE"));
        println!("{s}");
    }
}

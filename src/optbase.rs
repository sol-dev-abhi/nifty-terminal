//! Each option's own support: its day low, how many times price came back to it and bounced
//! ("tests"), and the previous day's low of the same contract (kept in a small file, so the
//! memory survives restarts and the next day).
//!
//! Why: when NIFTY sits on a support AND the call you would buy sits on its own base (it has
//! refused to go lower 2–3 times), sellers of that call are running out. Same for a put at
//! resistance. The two together are a better bounce clue than either alone.

use std::collections::{BTreeMap, HashMap};

use crate::App;

#[derive(Clone, Debug, Default)]
pub struct OptLv {
    pub low: f64,
    pub high: f64,
    /// Times price touched within `NEAR` of the low and then bounced `AWAY` above it.
    pub tests: u32,
    /// Currently away from the low (a new touch counts as a test).
    away: bool,
    /// When the current low was made (unix s).
    pub low_at: i64,
}

const NEAR: f64 = 0.03; // within 3% of the low = touching it
const AWAY: f64 = 0.06; // 6% above = bounced off it

impl OptLv {
    pub fn update(&mut self, px: f64, now: i64) {
        if px <= 0.0 {
            return;
        }
        if self.low <= 0.0 || px < self.low * (1.0 - 0.005) {
            // a real new low resets the count
            if self.low > 0.0 && px < self.low * (1.0 - NEAR) {
                self.tests = 0;
            }
            self.low = px.min(if self.low > 0.0 { self.low } else { px });
            self.low_at = now;
            self.away = false;
        }
        self.low = self.low.min(px);
        self.high = self.high.max(px);
        if px >= self.low * (1.0 + AWAY) {
            self.away = true;
        } else if self.away && px <= self.low * (1.0 + NEAR) {
            self.away = false;
            self.tests += 1;
        }
    }
    /// Price is sitting on the base: near the low, and the low has held at least once.
    pub fn on_base(&self, px: f64) -> bool {
        self.low > 0.0 && px <= self.low * (1.0 + NEAR + 0.01) && self.tests >= 1
    }
}

/// history/opt-lows-<index>.json: { "YYYY-MM-DD": { symbol: [low, high] } }, last 10 days.
fn file() -> String {
    format!("history/opt-lows-{}.json", crate::idx().name.to_lowercase())
}

type Store = BTreeMap<String, HashMap<String, (f64, f64)>>;

fn load() -> Store {
    std::fs::read_to_string(file()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

/// Previous saved day's (low, high) for each symbol, before `today`.
pub fn prev_lows(today: &str) -> HashMap<String, (f64, f64)> {
    load().into_iter().filter(|(d, _)| d.as_str() < today).next_back().map(|(_, m)| m).unwrap_or_default()
}

impl App {
    pub fn opt_lv_update(&mut self, token: u32, px: f64) {
        let now = crate::now().timestamp();
        self.opt_lv.entry(token).or_default().update(px, now);
    }

    /// Save today's lows once a minute (live and demo only; replays don't touch the memory).
    pub fn opt_lv_save(&self) {
        if self.mode == "REPLAY" || self.opt_lv.is_empty() {
            return;
        }
        let today = crate::now().format("%Y-%m-%d").to_string();
        let mut store = load();
        let day = store.entry(today).or_default();
        for (tok, lv) in &self.opt_lv {
            if let Some(c) = self.rows.iter().flat_map(|r| [r.ce.as_ref(), r.pe.as_ref()]).flatten().find(|c| c.token == *tok) {
                day.insert(c.symbol.clone(), (lv.low, lv.high));
            }
        }
        while store.len() > 10 {
            let first = store.keys().next().cloned().unwrap();
            store.remove(&first);
        }
        let _ = std::fs::create_dir_all("history");
        let _ = std::fs::write(file(), serde_json::to_string(&store).unwrap_or_default());
    }

    /// "base 41.10 (tested 2×) · prev-day low 38.20" for an option.
    pub fn base_text(&self, c: &crate::Contract) -> Option<String> {
        self.base_text_fit(c, 0)
    }
    /// `squeeze`: 0 = everything, 1 = without the held count, 2 = also without DH (narrow screens).
    pub fn base_text_fit(&self, c: &crate::Contract, squeeze: u8) -> Option<String> {
        let lv = self.opt_lv.get(&c.token)?;
        let c = Some(c.clone());
        let (lo, hi) = self.day_range(&c).unwrap_or((lv.low, lv.high));
        // short prices (158.2, 16.05) so CE and PE both fit on one line with WL
        let px = |v: f64| if v >= 1000.0 { format!("{v:.0}") } else if v >= 100.0 { format!("{v:.1}") } else { format!("{v:.2}") };
        let mut s = format!("DL {}", px(lo));
        if squeeze < 2 {
            s.push_str(&format!(" DH {}", px(hi)));
        }
        if let Some(wl) = self.week_low(&c) {
            s.push_str(&format!(" WL {}", px(wl)));
        }
        if lv.tests > 0 && squeeze < 1 {
            s.push_str(&format!(" ✓{}", lv.tests)); // DL held (bounced) this many times
        }
        Some(s)
    }

    /// Is this option on its own base right now (day low held, or back at yesterday's low)?
    pub fn option_on_base(&self, c: &crate::Contract) -> Option<String> {
        let px = self.ticks.get(&c.token)?.ltp;
        let lv = self.opt_lv.get(&c.token)?;
        if lv.on_base(px) {
            return Some(format!("{} sits on its base: DL {:.2} held {}×", short_sym(&c.symbol), lv.low, lv.tests));
        }
        if let Some((pl, _)) = self.opt_prev.get(&c.symbol) {
            if px >= *pl && px <= pl * 1.04 && lv.low >= pl * 0.99 {
                return Some(format!("{} sits on yesterday's low {:.2}", short_sym(&c.symbol), pl));
            }
        }
        None
    }

    /// Bounce check at the nearest support (`support = true`) or resistance: index at the
    /// level · the option on the bounce side at its base · the other index at the same kind
    /// of level · futures not pushing through. Returns (level, checks).
    pub fn bounce_check(&self, support: bool) -> Option<(f64, Vec<(String, Option<bool>)>)> {
        let z = self.oi_zones();
        let zone = if support { z.support } else { z.resist }?;
        let lvl = zone.peak;
        let dist = if support { self.spot - zone.hi } else { zone.lo - self.spot };
        let mut checks = Vec::new();
        let near = dist <= crate::pts(25.0);
        checks.push((format!("{} {:.0} from the {} zone", crate::idx().name, dist.max(0.0), if support { "support" } else { "resistance" }), Some(near)));
        // the option that gains from the bounce: CE at support, PE at resistance, near ATM
        let atm = self.rows.iter().min_by(|a, b| (a.strike - self.spot).abs().total_cmp(&(b.strike - self.spot).abs()));
        let opt = atm.and_then(|r| if support { r.ce.clone() } else { r.pe.clone() });
        match opt.as_ref() {
            Some(c) => match self.option_on_base(c) {
                Some(t) => checks.push((t, Some(true))),
                None => checks.push((format!("{} not on a base ({})", short_sym(&c.symbol), self.base_text(c).unwrap_or_else(|| "no low yet".into())), Some(false))),
            },
            None => checks.push(("no ATM option".into(), None)),
        }
        if self.peers.is_empty() {
            checks.push(("other indices: still loading".into(), None));
        }
        for p in &self.peers {
            let at = if support { p.at_support } else { p.at_resist };
            checks.push((format!("{} {} at {}", p.name, if at { "also" } else { "not" }, if support { "support" } else { "resistance" }), Some(at)));
        }
        match self.fut_buildup(15) {
            Some((k, _, _)) => {
                let against = matches!((support, k), (true, crate::buildup::Kind::ShortBuildup) | (false, crate::buildup::Kind::LongBuildup));
                checks.push((format!("futures 15m: {}", k.label()), Some(!against)));
            }
            None => checks.push(("futures 15m: building history".into(), None)),
        }
        Some((lvl, checks))
    }
}

/// "NIFTY26D1525750CE" → "25750 CE".
pub fn short_sym(s: &str) -> String {
    let t = s.trim_end_matches("·model");
    let (body, kind) = t.split_at(t.len().saturating_sub(2));
    let strike: String = body.chars().rev().take_while(|c| c.is_ascii_digit()).collect::<Vec<_>>().into_iter().rev().collect();
    let strike = if strike.len() > 5 { strike[strike.len() - 5..].to_string() } else { strike };
    format!("{strike} {kind}")
}

/// What one index tells the other (filled by the main loop when both are loaded).
#[derive(Clone, Debug, Default)]
pub struct Peer {
    pub name: &'static str,
    pub spot: f64,
    pub at_support: bool,
    pub at_resist: bool,
}

impl App {
    pub fn peer_summary(&self) -> Peer {
        let z = self.oi_zones();
        let near = crate::pts(25.0);
        Peer {
            name: crate::idx().name,
            spot: self.spot,
            at_support: z.support.as_ref().is_some_and(|s| self.spot - s.hi <= near),
            at_resist: z.resist.as_ref().is_some_and(|r| r.lo - self.spot <= near),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_tests_of_the_low() {
        let mut l = OptLv::default();
        for (i, p) in [100.0, 90.0, 80.0, 86.0, 80.5, 87.0, 81.0].iter().enumerate() {
            l.update(*p, i as i64);
        }
        assert_eq!(l.low, 80.0);
        assert_eq!(l.tests, 2);
        assert!(l.on_base(81.0));
        l.update(70.0, 9); // broke the base
        assert_eq!(l.tests, 0);
    }

    #[test]
    fn short_symbol() {
        assert_eq!(short_sym("NIFTY26D1525750CE"), "25750 CE");
        assert_eq!(short_sym("NIFTY25750PE·model"), "25750 PE");
    }
}

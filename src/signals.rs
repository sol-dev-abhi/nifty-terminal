//! Flash BUY CE / BUY PE suggestions for scalping sudden NIFTY moves.
//!
//! Nothing here places orders. A signal only *suggests* a strike; `e` opens the normal
//! order ticket (which still needs Enter → y to send).
//!
//! Every strategy has two steps, like a careful trader:
//!   1. TRIGGER: something sudden happens (a fast spike, a wall is crossed, one-sided flow).
//!   2. CONFIRMATION: the market has to *hold* that idea for `hold_secs` (60/120 s) before
//!      we say anything. Most false moves die in this window, and that is the point.
//!
//! Strategies:
//!   • WALL REJECT: fast spike through the put wall / a support (or call wall / resistance)
//!     that gets reclaimed and holds back inside → fade it (stop-run reversal).
//!   • WALL BREAK:  fast spike through a wall that stays beyond it, with futures flow
//!     agreeing → go with it (breakout continuation).
//!   • SPIKE FADE:  a 1-minute move larger than 2.5× normal 1-minute volatility (a z-score),
//!     that stops making new extremes and starts to retrace → fade it (mean reversion).
//!   • FLOW:        the last 3 minutes of NIFTY futures volume are mostly buyers (or sellers),
//!     volume is above normal, and price makes a new 15-minute high (low) → go with it.
//!
//! WALL REJECT and WALL BREAK are opposite bets on the same trigger. The confirmation decides
//! which one fires: reclaim → REJECT, hold beyond → BREAK. They can never both fire.

use std::collections::{HashMap, VecDeque};

use crate::{pts, App, Bar, Contract, SrKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Strategy {
    WallReject,
    WallBreak,
    SpikeFade,
    Flow,
    EmaCross,
    Vwap,
    Orb,
    ZoneHold,
    Breakout,
    Cycle,
}

pub const STRATEGIES: [Strategy; 10] = [
    Strategy::WallReject,
    Strategy::WallBreak,
    Strategy::SpikeFade,
    Strategy::Flow,
    Strategy::EmaCross,
    Strategy::Vwap,
    Strategy::Orb,
    Strategy::ZoneHold,
    Strategy::Breakout,
    Strategy::Cycle,
];

impl Strategy {
    pub fn name(self) -> &'static str {
        match self {
            Strategy::WallReject => "WALL REJECT",
            Strategy::WallBreak => "WALL BREAK",
            Strategy::SpikeFade => "SPIKE FADE",
            Strategy::Flow => "FLOW",
            Strategy::EmaCross => "50 EMA",
            Strategy::Vwap => "VWAP",
            Strategy::Orb => "OPENING RANGE",
            Strategy::ZoneHold => "ZONE HOLD",
            Strategy::Breakout => "BREAKOUT",
            Strategy::Cycle => "CYCLE",
        }
    }
    pub fn about(self) -> &'static str {
        match self {
            Strategy::WallReject => "spike through a wall / S-R, reclaimed and held → fade it",
            Strategy::WallBreak => "spike through a wall / S-R, holds beyond + flow agrees → go with it",
            Strategy::SpikeFade => "1-min move > 2.5× normal vol, stalls and retraces → fade it",
            Strategy::Flow => "3 min of one-sided futures flow + new 15-min high/low → go with it",
            Strategy::EmaCross => "1-min close crosses the 50 EMA, holds, 9 EMA above/below 21 → go with it",
            Strategy::Vwap => "crosses VWAP after 10+ min on the other side, holds → go with it",
            Strategy::Orb => "breaks the first-15-min high/low, holds → go with it (once a day)",
            Strategy::ZoneHold => "tests the OI support/resistance zone, holds, writers' OI not falling → bounce",
            Strategy::Breakout => "day high/low broken, then a retest holds or two 15-min closes beyond; volume ≥1.5× scores higher",
            Strategy::Cycle => "first 15-min close beyond the previous time cycle's high/low (CYCLE_LEN candles from CYCLE_ANCHOR) → go with it",
        }
    }
    fn index(self) -> usize {
        STRATEGIES.iter().position(|s| *s == self).unwrap_or(0)
    }
}

/// A suggestion. `buy_call` true = BUY CE (expect up), false = BUY PE (expect down).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Signal {
    pub at: i64, // unix ms
    pub strategy: Strategy,
    pub buy_call: bool,
    pub spot: f64,
    pub contract: Option<Contract>,
    pub premium: f64,
    pub delta: f64,
    /// NIFTY level where the idea is wrong (exit if crossed).
    pub invalid: f64,
    /// NIFTY level where the move has probably done its job.
    pub target: f64,
    pub score: u8,
    pub reasons: Vec<String>,
    /// Other strategies that said the same thing within the last 5 minutes (confluence).
    pub also: Vec<Strategy>,
}

impl Signal {
    pub fn side(&self) -> &'static str {
        if self.buy_call { "BUY CE" } else { "BUY PE" }
    }
    /// "WALL REJECT" or "WALL REJECT + 50 EMA + VWAP".
    pub fn names(&self) -> String {
        std::iter::once(self.strategy).chain(self.also.iter().copied()).map(|s| s.name()).collect::<Vec<_>>().join(" + ")
    }
    /// Rough option stop: premium − |Δ| × NIFTY points to the invalidation level.
    pub fn premium_stop(&self) -> f64 {
        (self.premium - self.delta.abs() * (self.spot - self.invalid).abs()).max(0.05)
    }
    pub fn premium_target(&self) -> f64 {
        self.premium + self.delta.abs() * (self.target - self.spot).abs()
    }
}

/// A trigger waiting for confirmation.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Pending {
    strategy: Strategy,
    level: f64,
    level_name: String,
    down: bool,      // the spike went down
    started: i64,    // ms
    origin: f64,     // price just before the spike
    extreme: f64,    // furthest price reached in the spike direction
    extreme_at: i64, // ms
    hold_since: Option<i64>,
    flow_note: String,
}

/// Score bonus for signal 10 CYCLE (env CYCLE_BONUS). With 0 it scores like a plain signal (≈50) and
/// the 60 cut-off hides it, so it needs one to show at all.
pub fn cycle_bonus() -> i32 {
    std::env::var("CYCLE_BONUS").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(10)
}

pub struct Signals {
    /// How agreement adds up: false = linear (+10 per agreeing strategy), true = exponential
    /// (agreement compounds: +10 / +30 / +70 for 2 / 3 / 4 strategies, and a doubling bonus
    /// when many context factors agree). SCORE_MODE=linear|exp in .env.
    pub exp_score: bool,
    /// Chart indicators (EMA 9/21 15m, RSI 3m, Supertrend 15m) as confluence factors:
    /// ±3 each. IND_FACTORS=1 turns them on (off by default: they lowered the backtest).
    pub ind_factors: bool,
    pub enabled: [bool; 10],
    /// 15-min candle start of the last CYCLE signal (so it fires once)
    pub cycle_last: i64,
    /// Confirmation time: the idea must hold this long (`h` in the signals window: 60/120 s).
    pub hold_secs: i64,
    /// Only suggest strikes within this many points of spot (`d`: 100/200).
    pub reach: f64,
    /// A "sudden" move = at least this many NIFTY points in 60 s (`k`: 15/20/30/40).
    pub spike_pts: f64,
    pub popup: bool,
    /// Latest first.
    pub log: Vec<Signal>,
    /// The banner is hidden after `u` (until the next signal).
    pub dismissed: bool,
    /// No terminal bell (backtests).
    pub quiet: bool,
    /// Signals scoring below this are not shown (`n`: off / 50 / 60 / 70). They still count
    /// for confluence, so two weak agreeing ideas can make one strong one.
    pub min_score: u8,
    /// At most this many shown signals per day (`c`: 5 / 8 / 12 / off = 0).
    pub daily_cap: u32,
    /// Shown today: (IST day number, count).
    pub today: (i64, u32),
    /// Filtered out today (below min score, too soon after the last one, or over the cap).
    pub filtered_today: u32,
    /// Recent signals that were filtered out (last 5 min): only used for confluence.
    pub(crate) shadow: Vec<Signal>,
    prices: VecDeque<(i64, f64)>, // every spot update, last 20 minutes
    pending: Vec<Pending>,
    last_fired: HashMap<(Strategy, bool), i64>,
    /// Start time of the last completed 1-min futures candle already checked.
    last_bar: i64,
    /// Opening-range breakout already fired today: [up, down].
    orb_done: [bool; 2],
    /// Chain OI per strike every 15 s, last 30 min (ZONE HOLD compares against ~10 min ago).
    oi_hist: VecDeque<(i64, Vec<crate::zones::StrikeOi>)>,
    /// ZONE HOLD already fired: (support?, zone peak strike, when). Same zone waits 30 min.
    zone_fired: Vec<(bool, f64, i64)>,
}

/// Today's signal state, saved in the snapshot (see `Signals::day_state`).
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct SigDay {
    pub log: Vec<Signal>,
    pub today: (i64, u32),
    pub filtered_today: u32,
    pub orb_done: [bool; 2],
    pub last_fired: Vec<(Strategy, bool, i64)>,
    pub zone_fired: Vec<(bool, f64, i64)>,
    /// The engine's working memory, so signals after a restart see the same past as before:
    /// spot prices (last 20 min), chain OI history (last 30 min, ZONE HOLD looks ~10 min back),
    /// triggers still waiting for confirmation, filtered ideas (confluence), last candle checked.
    #[serde(default)]
    pub prices: Vec<(i64, f64)>,
    #[serde(default)]
    pub oi_hist: Vec<(i64, Vec<crate::zones::StrikeOi>)>,
    #[serde(default)]
    pub pending: Vec<Pending>,
    #[serde(default)]
    pub shadow: Vec<Signal>,
    #[serde(default)]
    pub last_bar: i64,
}

pub const HOLD_CHOICES: [i64; 2] = [60, 120];
/// NIFTY points; × scale for SENSEX (see `pts`).
pub const REACH_CHOICES: [f64; 2] = [100.0, 200.0];
pub const SPIKE_CHOICES: [f64; 4] = [15.0, 20.0, 30.0, 40.0];
pub const MIN_SCORE_CHOICES: [u8; 4] = [0, 50, 60, 70];
/// 0 = no cap.
pub const CAP_CHOICES: [u32; 4] = [5, 8, 12, 0];
/// After a shown signal, nothing else is shown for this long (unless it agrees and scores higher).
const GAP_MS: i64 = 3 * 60_000;

/// Cycle `cur` to the next of `choices` (NIFTY points, scaled for the index).
pub fn next_choice(choices: &[f64], cur: f64) -> f64 {
    let i = choices.iter().position(|v| (pts(*v) - cur).abs() < 1e-6).unwrap_or(0);
    pts(choices[(i + 1) % choices.len()])
}
/// Same strategy + same direction can't fire again for this long.
const COOLDOWN_MS: i64 = 5 * 60_000;
/// A trigger that isn't confirmed in this long is forgotten.
const PENDING_MS: i64 = 5 * 60_000;
/// A signal is shown in the flash banner this long.
pub const BANNER_MS: i64 = 90_000;
/// Signals this close together count as one setup (confluence / conflict).
const CONFLUENCE_MS: i64 = 5 * 60_000;

/// Bonus for `n` strategies agreeing (the new one included). Linear: +10 per extra strategy.
/// Exponential: 10 × (2^(n−1) − 1) → 2: +10, 3: +30, 4: +70 (capped at +70).
pub fn strategy_confluence_bonus(n: usize, exp: bool) -> i32 {
    if n <= 1 {
        return 0;
    }
    if exp { (10 * ((1i32 << (n - 1).min(3)) - 1)).min(70) } else { 10 * (n as i32 - 1) }
}

/// Extra for context factors that agree (a) vs disagree (d), exponential mode only:
/// net 3 → +5, 4 → +10, 5 → +20, 6+ → +40. Net −2 → −5, −3 → −10, −4 → −20, −5 or worse → −40.
pub fn factor_confluence_bonus(a: u32, d: u32, exp: bool) -> i32 {
    if !exp {
        return 0;
    }
    let net = a as i32 - d as i32;
    match net {
        n if n >= 3 => 5 * (1 << (n - 3).min(3)),
        n if n <= -2 => -5 * (1 << (-n - 2).min(3)),
        _ => 0,
    }
}
/// Beyond the level by this much counts as "held beyond" (WALL BREAK).
const BREAK_BUFFER: f64 = 5.0;

impl Default for Signals {
    fn default() -> Self {
        Signals {
            exp_score: std::env::var("SCORE_MODE").map(|v| v.trim() != "linear").unwrap_or(true),
            // Backtest (61 days): Optimus buy ₹1,29,213 without, ₹75,783 with them as factors;
            // sell-only −₹2,620 → −₹23,679. So OFF by default; GLANCE still shows the readings.
            ind_factors: std::env::var("IND_FACTORS").map(|v| v.trim() == "1").unwrap_or(false),
            enabled: {
                let mut e = [true; 10];
                // signal 10 CYCLE starts OFF (key 0 in the signals window, or CYCLE_SIGNAL=1). Bot replay,
                // 66 days: off ₹2,12,264 · on (+10 score) ₹1,80,879, its 13 trades won 46%, -₹42,199 ·
                // +20 ₹1,74,737. The bot's option exits don't suit a 4-hour idea; the screen (Y) stays.
                // With the 25-candle default (19 Dec): on ₹2,14,252, its 23 trades won 61%, +₹7,934: about
                // even with off, so it stays off.
                e[9] = std::env::var("CYCLE_SIGNAL").map(|v| v.trim() == "1").unwrap_or(false);
                e
            },
            cycle_last: 0,
            hold_secs: 60,
            reach: pts(100.0),
            spike_pts: pts(20.0),
            popup: false,
            log: Vec::new(),
            dismissed: false,
            quiet: false,
            min_score: 60,
            daily_cap: 8,
            today: (0, 0),
            filtered_today: 0,
            shadow: Vec::new(),
            prices: VecDeque::new(),
            pending: Vec::new(),
            last_fired: HashMap::new(),
            last_bar: 0,
            orb_done: [false; 2],
            oi_hist: VecDeque::new(),
            zone_fired: Vec::new(),
        }
    }
}

impl Signals {
    /// A replay jumped to `t_ms`: drop signals from after it and start the short-term memory
    /// fresh, so nothing stale fires straight after the jump. Your settings stay.
    pub fn rewind(&mut self, t_ms: i64) {
        self.log.retain(|s| s.at < t_ms);
        self.shadow.clear();
        self.prices.clear();
        self.pending.clear();
        self.last_fired.clear();
        self.oi_hist.clear();
        self.zone_fired.clear();
        let t = t_ms / 1000;
        self.last_bar = t - t.rem_euclid(60) - 60;
        // past 09:45 IST the opening-range breakout is over for the day
        let ist_min = (t + 19_800).rem_euclid(86_400) / 60;
        self.orb_done = [ist_min >= 9 * 60 + 45; 2];
        self.today.1 = self.log.len() as u32;
        self.filtered_today = 0;
        self.dismissed = true;
    }

    /// Today's signal state for the snapshot (snapshot.rs): what fired, counts, cool-downs.
    pub fn day_state(&self) -> SigDay {
        SigDay {
            log: self.log.clone(),
            today: self.today,
            filtered_today: self.filtered_today,
            orb_done: self.orb_done,
            last_fired: self.last_fired.iter().map(|(k, v)| (k.0, k.1, *v)).collect(),
            zone_fired: self.zone_fired.clone(),
            prices: self.prices.iter().copied().collect(),
            oi_hist: self.oi_hist.iter().cloned().collect(),
            pending: self.pending.clone(),
            shadow: self.shadow.clone(),
            last_bar: self.last_bar,
        }
    }
    /// Put back today's signal state after a restart (settings stay as .env / defaults set them).
    pub fn restore_day(&mut self, d: SigDay) {
        self.log = d.log;
        self.today = d.today;
        self.filtered_today = d.filtered_today;
        self.orb_done = d.orb_done;
        self.last_fired = d.last_fired.into_iter().map(|(s, c, t)| ((s, c), t)).collect();
        self.zone_fired = d.zone_fired;
        self.prices = d.prices.into();
        self.oi_hist = d.oi_hist.into();
        self.pending = d.pending;
        self.shadow = d.shadow;
        self.last_bar = d.last_bar;
        self.dismissed = true; // don't flash an old banner on restart
    }

    pub fn on(&self, s: Strategy) -> bool {
        self.enabled[s.index()]
    }
    pub fn toggle(&mut self, i: usize) {
        if let Some(e) = self.enabled.get_mut(i) {
            *e = !*e;
            if !*e {
                let s = STRATEGIES[i];
                self.pending.retain(|p| p.strategy != s);
            }
        }
    }
    /// Price at (or just before) time `t`.
    fn price_at(&self, t: i64) -> Option<f64> {
        self.prices.iter().rev().find(|(pt, _)| *pt <= t).map(|p| p.1)
    }
    /// Time (unix ms) of the last price the engine saw, 0 if none.
    pub fn last_price_ms(&self) -> i64 {
        self.prices.back().map(|p| p.0).unwrap_or(0)
    }
    /// Restart gap: put minute closes (unix ms, price) between the snapshot's last price and
    /// the first live one, so "price 60 s / 10 min ago" has an answer across the gap.
    pub fn fill_price_gap(&mut self, after_ms: i64, closes: &[(i64, f64)]) {
        let live_from = self.prices.iter().find(|p| p.0 > after_ms).map(|p| p.0).unwrap_or(i64::MAX);
        let gap: Vec<(i64, f64)> = closes.iter().copied().filter(|p| p.0 > after_ms && p.0 < live_from).collect();
        if gap.is_empty() {
            return;
        }
        self.prices.extend(gap);
        self.prices.make_contiguous().sort_by_key(|p| p.0);
        let newest = self.prices.back().map(|p| p.0).unwrap_or(0);
        while self.prices.front().is_some_and(|p| newest - p.0 > 20 * 60_000) {
            self.prices.pop_front();
        }
    }
    /// The banner signal, if any is fresh.
    pub fn flash(&self, now: i64) -> Option<&Signal> {
        self.log.first().filter(|s| !self.dismissed && now - s.at < BANNER_MS)
    }
}

impl App {
    /// Support-type levels (put wall + your supports) and resistance-type ones (call wall +
    /// your resistances), each with a name for the reasons line.
    fn signal_levels(&self) -> (Vec<(f64, String)>, Vec<(f64, String)>) {
        let (call_wall, put_wall) = self.oi_walls();
        let mut sup: Vec<(f64, String)> = put_wall.map(|p| (p, "put wall".to_string())).into_iter().collect();
        let mut res: Vec<(f64, String)> = call_wall.map(|p| (p, "call wall".to_string())).into_iter().collect();
        for l in &self.levels {
            let name = if l.tag.is_empty() { l.label() } else { format!("{} ({})", l.label(), l.tag_name()) };
            match l.kind {
                SrKind::Support => sup.push((l.price, name)),
                SrKind::Resistance => res.push((l.price, name)),
            }
        }
        (sup, res)
    }

    /// Standard deviation of 1-minute NIFTY changes over the session (from the 2 s samples).
    pub fn one_min_sigma(&self) -> Option<f64> {
        let pts: Vec<f64> = self.spot_hist.iter().map(|p| p.1).collect();
        let step = 30; // 30 × 2 s = 1 minute
        if pts.len() < step * 15 {
            return None;
        }
        let ch: Vec<f64> = pts.windows(step + 1).step_by(step).map(|w| w[step] - w[0]).collect();
        let mean = ch.iter().sum::<f64>() / ch.len() as f64;
        Some((ch.iter().map(|c| (c - mean).powi(2)).sum::<f64>() / ch.len() as f64).sqrt())
    }

    /// Share of futures volume bought at the ask over the last `mins` 1-minute bars
    /// (None when there is no buy/sell split, e.g. only history candles).
    fn flow_share(&self, mins: usize) -> Option<(f64, u64)> {
        let bars = &self.fut_bars[self.fut_bars.len().saturating_sub(mins)..];
        let (b, s) = bars.iter().fold((0u64, 0u64), |(b, s), x| (b + x.buy, s + x.sell));
        (b + s > 0).then(|| (b as f64 / (b + s) as f64, bars.iter().map(|x| x.vol).sum()))
    }

    /// Call on every NIFTY spot update. `now` = unix ms.
    pub fn run_signals(&mut self, now: i64, price: f64) {
        if price <= 0.0 {
            return;
        }
        let prev = self.sig.prices.back().map(|p| p.1);
        self.sig.prices.push_back((now, price));
        while self.sig.prices.front().is_some_and(|p| now - p.0 > 20 * 60_000) {
            self.sig.prices.pop_front();
        }
        let ago_60 = self.sig.price_at(now - 60_000).unwrap_or(price);
        let move_60 = price - ago_60;
        let have_minute = self.sig.prices.front().is_some_and(|p| now - p.0 >= 55_000);

        // ── 1. triggers ──
        if let (Some(prev), true) = (prev, have_minute) {
            let fast_down = move_60 <= -self.sig.spike_pts;
            let fast_up = move_60 >= self.sig.spike_pts;
            let (sup, res) = self.signal_levels();
            let mut crossed: Vec<(f64, String, bool)> = Vec::new();
            if fast_down {
                crossed.extend(sup.into_iter().filter(|(l, _)| prev >= *l && price < *l).map(|(l, n)| (l, n, true)));
            }
            if fast_up {
                crossed.extend(res.into_iter().filter(|(l, _)| prev <= *l && price > *l).map(|(l, n)| (l, n, false)));
            }
            for (level, level_name, down) in crossed {
                for strategy in [Strategy::WallReject, Strategy::WallBreak] {
                    if self.sig.on(strategy) && !self.sig.pending.iter().any(|p| p.strategy == strategy && p.level == level) {
                        self.sig.pending.push(Pending {
                            strategy,
                            level,
                            level_name: level_name.clone(),
                            down,
                            started: now,
                            origin: ago_60,
                            extreme: price,
                            extreme_at: now,
                            hold_since: None,
                            flow_note: String::new(),
                        });
                    }
                }
            }
        }
        if self.sig.on(Strategy::SpikeFade) && have_minute && !self.sig.pending.iter().any(|p| p.strategy == Strategy::SpikeFade) {
            if let Some(sigma) = self.one_min_sigma() {
                let need = (2.5 * sigma).max(self.sig.spike_pts);
                if move_60.abs() >= need {
                    self.sig.pending.push(Pending {
                        strategy: Strategy::SpikeFade,
                        level: ago_60,
                        level_name: format!("{:.1}σ spike ({move_60:+.0} pts in 60 s, normal ±{sigma:.0})", move_60.abs() / sigma.max(0.1)),
                        down: move_60 < 0.0,
                        started: now,
                        origin: ago_60,
                        extreme: price,
                        extreme_at: now,
                        hold_since: None,
                        flow_note: String::new(),
                    });
                }
            }
        }

        // ── 2. confirmations ──
        let hold_ms = self.sig.hold_secs * 1000;
        let flow3 = self.flow_share(3);
        let mut fire: Vec<(Strategy, bool, f64, f64, Vec<String>)> = Vec::new(); // strategy, buy_call, invalid, target, reasons
        let mut keep: Vec<Pending> = Vec::new();
        for mut p in std::mem::take(&mut self.sig.pending) {
            if now - p.started > PENDING_MS {
                continue;
            }
            let new_extreme = if p.down { price < p.extreme } else { price > p.extreme };
            if new_extreme {
                p.extreme = price;
                p.extreme_at = now;
            }
            let spike = (p.origin - p.extreme).abs();
            match p.strategy {
                Strategy::WallReject => {
                    // back on the right side of the level?
                    let reclaimed = if p.down { price > p.level } else { price < p.level };
                    p.hold_since = if reclaimed { p.hold_since.or(Some(now)) } else { None };
                    if p.hold_since.is_some_and(|h| now - h >= hold_ms) {
                        let reasons = vec![
                            format!("spiked {spike:.0} pts through {} {:.0}", p.level_name, p.level),
                            format!("reclaimed and held {} s", self.sig.hold_secs),
                        ];
                        let invalid = if p.down { p.extreme - pts(5.0) } else { p.extreme + pts(5.0) };
                        fire.push((p.strategy, p.down, invalid, p.origin, reasons));
                        continue;
                    }
                }
                Strategy::WallBreak => {
                    let reclaimed = if p.down { price >= p.level } else { price <= p.level };
                    if reclaimed {
                        continue; // it came back: not a break (that's WALL REJECT's case)
                    }
                    // must sit clearly beyond the level (not just in the 5-pt buffer) the whole time
                    let beyond = if p.down { price < p.level - pts(BREAK_BUFFER) } else { price > p.level + pts(BREAK_BUFFER) };
                    p.hold_since = if beyond { p.hold_since.or(Some(now)) } else { None };
                    if p.hold_since.is_some_and(|h| now - h >= hold_ms) {
                        // futures flow must not be against the break (if we have flow data)
                        let agrees = match flow3 {
                            Some((buy, _)) => {
                                p.flow_note = format!("futures flow {:.0}% {}", if p.down { 100.0 - buy * 100.0 } else { buy * 100.0 }, if p.down { "sellers" } else { "buyers" });
                                if p.down { buy <= 0.5 } else { buy >= 0.5 }
                            }
                            None => true,
                        };
                        if agrees {
                            let reasons = vec![
                                format!("spiked {spike:.0} pts through {} {:.0}", p.level_name, p.level),
                                format!("held beyond it {} s", self.sig.hold_secs),
                                p.flow_note.clone(),
                            ];
                            let invalid = if p.down { p.level + pts(BREAK_BUFFER) } else { p.level - pts(BREAK_BUFFER) };
                            let target = if p.down { p.level - spike.max(pts(30.0)) } else { p.level + spike.max(pts(30.0)) };
                            fire.push((p.strategy, !p.down, invalid, target, reasons));
                        }
                        continue;
                    }
                }
                Strategy::SpikeFade => {
                    // stalled: no new extreme for the hold time, and retraced ≥ 25% of the spike
                    let retrace = (price - p.extreme).abs();
                    if !new_extreme && now - p.extreme_at >= hold_ms.min(60_000).max(45_000) && retrace >= 0.25 * spike {
                        let reasons = vec![
                            p.level_name.clone(),
                            format!("no new {} for {} s, retraced {:.0}%", if p.down { "low" } else { "high" }, (now - p.extreme_at) / 1000, retrace / spike.max(0.1) * 100.0),
                        ];
                        let invalid = if p.down { p.extreme - pts(5.0) } else { p.extreme + pts(5.0) };
                        let target = p.extreme + (p.origin - p.extreme) * 0.6;
                        fire.push((p.strategy, p.down, invalid, target, reasons));
                        continue;
                    }
                }
                Strategy::Flow | Strategy::EmaCross | Strategy::Vwap | Strategy::Orb | Strategy::ZoneHold | Strategy::Breakout | Strategy::Cycle => {}
            }
            keep.push(p);
        }
        self.sig.pending = keep;

        // FLOW has no pending step: its 3 minutes of one-sided volume *is* the confirmation.
        if self.sig.on(Strategy::Flow) {
            if let Some((buy, vol)) = flow3 {
                let day_avg = {
                    let n = self.fut_bars.len().max(1) as f64;
                    self.fut_bars.iter().map(|b| b.vol).sum::<u64>() as f64 / n
                };
                let (hi15, lo15) = self
                    .sig
                    .prices
                    .iter()
                    .filter(|p| now - p.0 <= 20 * 60_000 && now - p.0 > 5_000)
                    .fold((f64::MIN, f64::MAX), |(h, l), p| (h.max(p.1), l.min(p.1)));
                let busy = vol as f64 >= 3.0 * day_avg * 1.5;
                let enough_history = self.sig.prices.front().is_some_and(|p| now - p.0 >= 15 * 60_000);
                if busy && enough_history {
                    let reasons = |side: &str, share: f64, hl: &str, lvl: f64| {
                        vec![
                            format!("3 min futures flow {:.0}% {side}, volume {:.1}× normal", share * 100.0, vol as f64 / (3.0 * day_avg).max(1.0)),
                            format!("new 20-min {hl} {lvl:.0}"),
                        ]
                    };
                    if buy >= 0.65 && price > hi15 {
                        fire.push((Strategy::Flow, true, price - pts(20.0), price + pts(30.0), reasons("buyers", buy, "high", hi15)));
                    } else if buy <= 0.35 && price < lo15 {
                        fire.push((Strategy::Flow, false, price + pts(20.0), price - pts(30.0), reasons("sellers", 1.0 - buy, "low", lo15)));
                    }
                }
            }
        }

        // ZONE HOLD: price tested an OI zone and bounced while the writers kept their OI there.
        self.zone_hold_check(now, price, &mut fire);

        // 50 EMA / VWAP / opening range: checked once per completed 1-min futures candle.
        for (strategy, buy_call, invalid, target, reasons, bonus) in self.bar_signals() {
            fire.push((strategy, buy_call, invalid, target, reasons));
            self.sig_bonus.push((strategy, buy_call, bonus));
        }

        for (strategy, buy_call, invalid, target, reasons) in fire {
            if self.sig.last_fired.get(&(strategy, buy_call)).is_some_and(|t| now - t < COOLDOWN_MS) {
                continue;
            }
            self.sig.last_fired.insert((strategy, buy_call), now);
            let bonus = self.sig_bonus.iter().find(|b| b.0 == strategy && b.1 == buy_call).map(|b| b.2).unwrap_or(0);
            let mut s = self.build_signal(now, strategy, buy_call, invalid, target, reasons, bonus);
            // Confluence: other strategies agreeing in the last 5 minutes make this stronger
            // (+10 each); a recent signal the other way makes it weaker (−15).
            self.sig.shadow.retain(|o| now - o.at <= CONFLUENCE_MS);
            let recent: Vec<&Signal> = self.sig.log.iter().chain(self.sig.shadow.iter()).filter(|o| now - o.at <= CONFLUENCE_MS).collect();
            let mut also: Vec<Strategy> = Vec::new();
            for o in recent.iter().filter(|o| o.buy_call == buy_call) {
                for st in std::iter::once(o.strategy).chain(o.also.iter().copied()) {
                    if st != strategy && !also.contains(&st) {
                        also.push(st);
                    }
                }
            }
            if !also.is_empty() {
                let b = strategy_confluence_bonus(also.len() + 1, self.sig.exp_score);
                s.score = (s.score as i32 + b).min(100) as u8;
                s.reasons.insert(0, format!("CONFLUENCE ×{}: {} agreed in the last 5 min", also.len() + 1, also.iter().map(|x| x.name()).collect::<Vec<_>>().join(", ")));
                s.also = also;
            }
            if let Some(o) = recent.iter().find(|o| o.buy_call != buy_call) {
                s.score = s.score.saturating_sub(15);
                s.reasons.insert(0, format!("CONFLICT: {} {} {} s ago", o.side(), o.strategy.name(), (now - o.at) / 1000));
            }
            self.admit_signal(s, now);
        }
        self.sig_bonus.clear();
    }

    fn zone_hold_check(&mut self, now: i64, price: f64, fire: &mut Vec<(Strategy, bool, f64, f64, Vec<String>)>) {
        use crate::zones;
        let rows = self.oi_rows();
        if !rows.iter().any(|r| r.total() > 0.0) {
            return; // no OI (old replay days with modelled options)
        }
        if self.sig.oi_hist.back().is_none_or(|(t, _)| now - t >= 15_000) {
            self.sig.oi_hist.push_back((now, rows.clone()));
        }
        while self.sig.oi_hist.front().is_some_and(|(t, _)| now - t > 30 * 60_000) {
            self.sig.oi_hist.pop_front();
        }
        // first 15 minutes: opening noise, and OI has barely updated since the open
        let ist_min = (now / 1000 + 19_800).rem_euclid(86_400) / 60;
        if !self.sig.on(Strategy::ZoneHold) || ist_min < 9 * 60 + 30 {
            return;
        }
        // the snapshot closest to 10 minutes ago, at least 8 minutes old; if there's none near
        // (just started, or the app was restarting then) → the chain's OI from Kite's minute candles
        let near = self
            .sig
            .oi_hist
            .iter()
            .filter(|(t, _)| now - t >= 8 * 60_000)
            .min_by_key(|(t, _)| (now - t - 10 * 60_000).abs())
            .filter(|(t, _)| (now - t - 10 * 60_000).abs() <= 2 * 60_000)
            .map(|(_, r)| r.clone());
        let Some(old) = near.or_else(|| self.oi_rows_at(now / 1000 - 600)) else {
            return;
        };
        let old = &old;
        let z = zones::zones(&rows, price);
        let prices: Vec<(i64, f64)> = self.sig.prices.iter().copied().collect();
        self.sig.zone_fired.retain(|f| now - f.2 < 30 * 60_000);
        for (zone, other, support) in [(&z.support, &z.resist, true), (&z.resist, &z.support, false)] {
            let Some(zone) = zone else { continue };
            if self.sig.zone_fired.iter().any(|f| f.0 == support && f.1 == zone.peak) {
                continue;
            }
            let (oi_now, oi_then) = (zones::side_oi(&rows, zone, !support), zones::side_oi(old, zone, !support));
            let Some(h) = zones::zone_hold(zone, support, oi_now, oi_then, &prices, now, price, self.sig.hold_secs * 1000, pts) else {
                continue;
            };
            // target: just before the opposite zone if it is 15–60 pts away, else 30 pts
            let dir = if support { 1.0 } else { -1.0 };
            let target = other
                .as_ref()
                .map(|o| if support { o.lo } else { o.hi } - dir * pts(5.0))
                .filter(|t| (pts(15.0)..=pts(60.0)).contains(&(dir * (t - price))))
                .unwrap_or(price + dir * pts(30.0));
            self.sig.zone_fired.push((support, zone.peak, now));
            fire.push((Strategy::ZoneHold, support, h.invalid, target, h.reasons));
            self.sig_bonus.push((Strategy::ZoneHold, support, h.bonus));
        }
    }

    /// Show a signal (log + banner + bell) unless a filter holds it back: score floor, a 3-minute
    /// gap after the last shown one (unless it agrees and scores higher), the daily cap.
    /// Held-back signals still count for confluence for 5 minutes.
    pub fn admit_signal(&mut self, s: Signal, now: i64) {
        let day = (now / 1000 + 19_800).div_euclid(86_400);
        if self.sig.today.0 != day {
            self.sig.today = (day, 0);
            self.sig.filtered_today = 0;
        }
        let last = self.sig.log.first();
        let too_soon = last.is_some_and(|l| now - l.at < GAP_MS && !(l.buy_call == s.buy_call && s.score > l.score));
        let capped = self.sig.daily_cap > 0 && self.sig.today.1 >= self.sig.daily_cap;
        let shown = !(s.score < self.sig.min_score || too_soon || capped);
        self.journal(&crate::review::Entry::Signal {
            t: now,
            buy_call: s.buy_call,
            strategies: s.names(),
            score: s.score,
            spot: s.spot,
            invalid: s.invalid,
            target: s.target,
            shown,
        });
        if !shown {
            self.sig.filtered_today += 1;
            self.sig.shadow.push(s);
            return;
        }
        self.sig.today.1 += 1;
        self.status = format!("⚡ {} · {} — press e for a ticket, i for signals", s.side(), s.strategy.name());
        self.sig.log.insert(0, s);
        self.sig.log.truncate(30);
        self.sig.dismissed = false;
        // terminal bell: most terminals flash or beep
        use std::io::Write;
        if !self.sig.quiet {
            let _ = std::io::stdout().write_all(b"\x07").and_then(|_| std::io::stdout().flush());
        }
    }

    #[cfg(test)]
    pub fn sig_test_push(&mut self, s: Signal) {
        let at = s.at;
        self.admit_signal(s, at);
    }

    /// Strategies on completed 1-minute futures candles (Kite history fills them from 9:15).
    /// Levels are on the future, so they're shifted by the basis into spot terms.
    /// Returns (strategy, buy_call, invalid, target, reasons, score bonus).
    fn bar_signals(&mut self) -> Vec<(Strategy, bool, f64, f64, Vec<String>, i32)> {
        let mut out = Vec::new();
        let n = self.fut_bars.len();
        if n < 3 {
            return out;
        }
        let done: &[Bar] = &self.fut_bars[..n - 1]; // the last candle is still forming
        let last_t = done[done.len() - 1].t;
        if last_t <= self.sig.last_bar {
            return out;
        }
        self.sig.last_bar = last_t;
        let hold = (self.sig.hold_secs / 60).max(1) as usize; // candles that must hold
        let basis = self.fut_bars[n - 1].c - self.spot;
        let to_spot = |x: f64| x - basis;
        let closes: Vec<f64> = done.iter().map(|b| b.c).collect();
        let len = closes.len();
        // Did the close cross `line` at candle k = len-1-hold, and stay beyond for `hold` candles?
        let crossed_and_held = |line: &[f64], up: bool| -> bool {
            if len < hold + 2 {
                return false;
            }
            let k = len - 1 - hold;
            let (before, at) = ((closes[k - 1], line[k - 1]), (closes[k], line[k]));
            let cross = if up { before.0 <= before.1 && at.0 > at.1 } else { before.0 >= before.1 && at.0 < at.1 };
            cross && (k + 1..len).all(|i| if up { closes[i] > line[i] } else { closes[i] < line[i] })
        };
        let held_flow = |up: bool| -> Option<bool> {
            let (b, s) = done[len - hold..].iter().fold((0u64, 0u64), |(b, s), x| (b + x.buy, s + x.sell));
            (b + s > 0).then_some(if up { b > s } else { s > b })
        };

        // 50 EMA cross, with 9 EMA vs 21 EMA as the trend check.
        if self.sig.on(Strategy::EmaCross) && len >= 52 {
            let (e50, e9, e21) = (ema(&closes, 50), ema(&closes, 9), ema(&closes, 21));
            for up in [true, false] {
                let slope = e50[len - 1] - e50[len - 6];
                // the 50 EMA itself must be turning the same way (≥ 1 pt in 5 min), not flat
                let slope_ok = if up { slope >= pts(1.0) } else { slope <= -pts(1.0) };
                if slope_ok && crossed_and_held(&e50, up) && (if up { e9[len - 1] > e21[len - 1] } else { e9[len - 1] < e21[len - 1] }) {
                    let line = to_spot(e50[len - 1]);
                    out.push((
                        Strategy::EmaCross,
                        up,
                        if up { line - pts(10.0) } else { line + pts(10.0) },
                        if up { self.spot + pts(40.0) } else { self.spot - pts(40.0) },
                        vec![
                            format!("1-min close crossed the 50 EMA ({line:.0}) and held {hold} candle(s)"),
                            format!("9 EMA {} 21 EMA", if up { "above" } else { "below" }),
                            format!("50 EMA slope {}", if slope_ok { "agrees" } else { "flat / against" }),
                        ],
                        if slope_ok { 10 } else { -5 },
                    ));
                }
            }
        }

        // VWAP (futures, volume-weighted) cross after ≥ 10 candles on the other side.
        if self.sig.on(Strategy::Vwap) && len >= 12 + hold {
            let mut cum = (0.0, 0.0);
            let vwap: Vec<f64> = done
                .iter()
                .map(|b| {
                    cum.0 += (b.h + b.l + b.c) / 3.0 * b.vol as f64;
                    cum.1 += b.vol as f64;
                    if cum.1 > 0.0 { cum.0 / cum.1 } else { b.c }
                })
                .collect();
            for up in [true, false] {
                let k = len - 1 - hold;
                let long_other_side = (k - 10..k).all(|i| if up { closes[i] < vwap[i] } else { closes[i] > vwap[i] });
                if long_other_side && crossed_and_held(&vwap, up) {
                    let flow = held_flow(up);
                    if flow == Some(false) {
                        continue; // flow clearly against it
                    }
                    let line = to_spot(vwap[len - 1]);
                    out.push((
                        Strategy::Vwap,
                        up,
                        if up { line - pts(8.0) } else { line + pts(8.0) },
                        if up { self.spot + pts(40.0) } else { self.spot - pts(40.0) },
                        vec![
                            format!("crossed VWAP {line:.0} after 10+ min {}", if up { "below" } else { "above" }),
                            format!("held {hold} candle(s)"),
                            match flow {
                                Some(_) => "futures flow agrees".into(),
                                None => String::new(),
                            },
                        ],
                        if flow == Some(true) { 10 } else { 0 },
                    ));
                }
            }
        }

        // Opening range: high / low of the first 15 minutes of the session.
        if self.sig.on(Strategy::Orb) {
            let first = done[0].t;
            let opening: Vec<&Bar> = done.iter().filter(|b| b.t < first + 15 * 60).collect();
            if opening.len() >= 15 && len > opening.len() + hold {
                let orh = opening.iter().map(|b| b.h).fold(f64::MIN, f64::max);
                let orl = opening.iter().map(|b| b.l).fold(f64::MAX, f64::min);
                for (i, up) in [(0, true), (1, false)] {
                    let line = vec![if up { orh } else { orl }; len];
                    if !self.sig.orb_done[i] && crossed_and_held(&line, up) {
                        self.sig.orb_done[i] = true;
                        let width = orh - orl;
                        let narrow = width < pts(60.0);
                        let (h, l) = (to_spot(orh), to_spot(orl));
                        out.push((
                            Strategy::Orb,
                            up,
                            if up { h - pts(10.0) } else { l + pts(10.0) },
                            if up { h + width } else { l - width },
                            vec![
                                format!("broke the opening range {} {:.0} (range {width:.0} pts)", if up { "high" } else { "low" }, if up { h } else { l }),
                                format!("held {hold} candle(s)"),
                                if narrow { "narrow opening range: breakouts travel further".into() } else { String::new() },
                            ],
                            if narrow { 10 } else { 0 },
                        ));
                    }
                }
            }
        }
        // BREAKOUT of the day's high / low (backtest: `breakout-test`). A touch or one 1-min close
        // beyond came back within 15 min 75–85% of the time, so it fires only on the confirmations
        // that held: a retest (back to the level, then through again) or two 15-min closes beyond.
        if self.sig.on(Strategy::Breakout) {
            let day = (done[len - 1].t + 19_800).div_euclid(86_400);
            let today = &done[done.partition_point(|x| (x.t + 19_800).div_euclid(86_400) < day)..];
            let last = today.len().saturating_sub(1);
            for br in crate::studies::live_breaks(today) {
                for &(conf, j) in &br.confs {
                    if j != last || !matches!(conf, "retest" | "2×15m close") {
                        continue;
                    }
                    let high = br.vol.is_some_and(|v| v >= 1.5);
                    let bonus = match (conf, high) {
                        ("2×15m close", true) => 20,
                        ("2×15m close", false) => 5,
                        ("retest", true) => 10,
                        _ => 0,
                    };
                    let line = to_spot(br.level);
                    let m = crate::studies::ist_min(today[br.at].t);
                    let stat = crate::studies::breakout_txt("day's H/L", conf, if high { "high volume" } else { "normal volume" });
                    out.push((
                        Strategy::Breakout,
                        br.up,
                        if br.up { line - pts(10.0) } else { line + pts(10.0) },
                        if br.up { self.spot + pts(40.0) } else { self.spot - pts(40.0) },
                        vec![
                            format!("broke the day's {} {line:.0} at {:02}:{:02}", if br.up { "high" } else { "low" }, m / 60, m % 60),
                            if conf == "retest" { "came back to it and pushed through again (retest held)".into() } else { "two 15-min closes beyond it".into() },
                            match br.vol {
                                Some(v) => format!("futures volume at the break {v:.1}× normal{}", if high { " (≥ 1.5×)" } else { "" }),
                                None => String::new(),
                            },
                            stat.map(|s| format!("backtest: {s}")).unwrap_or_default(),
                        ],
                        bonus,
                    ));
                }
            }
        }
        // CYCLE: the 15-minute candle that just closed is the first close beyond the previous
        // time cycle's high / low (cycle.rs; levels are on the index itself, no basis).
        if self.sig.on(Strategy::Cycle) {
            if let Some((b, x)) = crate::cycle::fresh_break(self).filter(|(_, x)| x.t != self.sig.cycle_last) {
                self.sig.cycle_last = x.t;
                let (len, ..) = crate::cycle::cfg();
                out.push((
                    Strategy::Cycle,
                    b.up,
                    if b.up { b.level - pts(10.0) } else { b.level + pts(10.0) },
                    if b.up { self.spot + pts(60.0) } else { self.spot - pts(60.0) },
                    vec![
                        format!(
                            "15-min close {:.0} {} the previous time cycle's {} {:.0} (cycle {} of {len} × 15 min)",
                            x.c,
                            if b.up { "above" } else { "below" },
                            if b.up { "high" } else { "low" },
                            b.level,
                            b.cycle
                        ),
                        format!("wrong if a 15-min candle closes back {} {:.0}", if b.up { "below" } else { "above" }, b.level),
                        crate::cycle::signal_stat().unwrap_or_default(),
                    ],
                    cycle_bonus(),
                ));
            }
        }
        out
    }

    /// Pick the strike: within `reach` points of spot, the option whose |Δ| is closest to 0.45
    /// (enough delta to move with NIFTY, still cheap enough), tie-broken by tighter spread.
    pub fn pick_strike(&self, buy_call: bool) -> Option<(Contract, f64, f64)> {
        let reach = self.sig.reach;
        self.rows
            .iter()
            .filter(|r| (r.strike - self.spot).abs() <= reach)
            .filter_map(|r| {
                let c = if buy_call { r.ce.clone() } else { r.pe.clone() }?;
                let t = self.ticks.get(&c.token)?;
                let delta = self.greeks(&Some(c.clone())).map(|g| g.delta).unwrap_or(0.5);
                let spread = if t.asks[0].price > 0.0 && t.bids[0].price > 0.0 { t.asks[0].price - t.bids[0].price } else { 1.0 };
                let cost = (delta.abs() - 0.45).abs() + spread / t.ltp.max(1.0);
                Some((c, t.ltp, delta, cost))
            })
            .min_by(|a, b| a.3.total_cmp(&b.3))
            .map(|(c, ltp, delta, _)| (c, ltp, delta))
    }

    #[allow(clippy::too_many_arguments)]
    fn build_signal(&self, now: i64, strategy: Strategy, buy_call: bool, invalid: f64, target: f64, mut reasons: Vec<String>, bonus: i32) -> Signal {
        reasons.retain(|r| !r.is_empty());
        // Score = how much context agrees. Starts at 50, ±10 per factor, plus the
        // strategy's own check (EMA slope, VWAP flow, narrow opening range…).
        let mut score: i32 = 50 + bonus;
        let (mut n_agree, mut n_against) = (0u32, 0u32);
        let pcr = self.pcr();
        if (buy_call && pcr >= 1.1) || (!buy_call && pcr > 0.0 && pcr <= 0.8) {
            score += 10;
            n_agree += 1;
            reasons.push(format!("range PCR {pcr:.2} agrees"));
        } else if (buy_call && pcr > 0.0 && pcr <= 0.8) || (!buy_call && pcr >= 1.2) {
            score -= 10;
            n_against += 1;
            reasons.push(format!("range PCR {pcr:.2} disagrees"));
        }
        if let Some((buy, _)) = self.flow_share(2) {
            if (buy_call && buy >= 0.55) || (!buy_call && buy <= 0.45) {
                score += 10;
            n_agree += 1;
                reasons.push("last 2 min flow agrees".into());
            } else if (buy_call && buy <= 0.4) || (!buy_call && buy >= 0.6) {
                score -= 10;
            n_against += 1;
                reasons.push("last 2 min flow disagrees".into());
            }
        }
        // Futures price + OI over 15 min: fresh money with the idea, or against it?
        if let Some((k, dp, doi)) = self.fut_buildup(15) {
            if let Some(up) = k.up() {
                let fresh = matches!(k, crate::buildup::Kind::LongBuildup | crate::buildup::Kind::ShortBuildup);
                let pts_ = if fresh { 10 } else { 5 }; // covering / unwinding moves are weaker evidence
                let txt = format!("futures {} ({dp:+.0} pts, OI {:+.1}%, 15 min)", k.label(), doi * 100.0);
                if up == buy_call {
                    score += pts_;
            n_agree += 1;
                    reasons.push(format!("{txt} agrees"));
                } else {
                    score -= pts_;
            n_against += 1;
                    reasons.push(format!("{txt} disagrees"));
                }
            }
        }
        if let Some(mp) = self.max_pain() {
            if (buy_call && mp > self.spot + pts(25.0)) || (!buy_call && mp < self.spot - pts(25.0)) {
                score += 5;
            n_agree += 1;
                reasons.push(format!("max pain {mp:.0} pulls this way"));
            }
        }
        if self.levels.iter().any(|l| l.higher_tf() && (l.price - self.spot).abs() <= pts(30.0)) {
            score += 5;
            n_agree += 1;
            reasons.push("near one of your higher-timeframe levels".into());
        }
        // Your own history at the nearest level (from `learn`): does this kind of level usually
        // hold (good for WALL REJECT / SPIKE FADE) or break (good for WALL BREAK)?
        if matches!(strategy, Strategy::WallReject | Strategy::WallBreak | Strategy::SpikeFade) {
            let (sup, res) = self.nearest_levels();
            // a fade after a down-move or a break down concerns the support; else the resistance
            let at_support = (strategy == Strategy::WallBreak) != buy_call;
            if let Some((price, _, kind)) = if at_support { sup } else { res } {
                if let Some(s) = self.level_odds(price, at_support, kind) {
                    let held = s.pct(s.bounce) + s.pct(s.fakeout);
                    let broke = s.pct(s.breakdown);
                    let agrees = if strategy == Strategy::WallBreak { broke >= 40.0 } else { held >= 60.0 };
                    let against = if strategy == Strategy::WallBreak { broke < 20.0 } else { held < 40.0 };
                    if agrees {
                        score += 10;
            n_agree += 1;
                        reasons.push(format!("your history at this setup: held {held:.0}% / broke {broke:.0}% ({} cases) agrees", s.n));
                    } else if against {
                        score -= 10;
            n_against += 1;
                        reasons.push(format!("your history at this setup: held {held:.0}% / broke {broke:.0}% ({} cases) disagrees", s.n));
                    }
                }
            }
        }
        // Futures ORDER BOOK: are bids (or offers) stacked behind the idea right now?
        if let Some(&(_, ratio)) = self.depth_hist.back() {
            if (buy_call && ratio >= 1.3) || (!buy_call && ratio > 0.0 && ratio <= 0.77) {
                score += 5;
            n_agree += 1;
                reasons.push(format!("futures book {ratio:.2}× buyers:sellers agrees"));
            } else if (buy_call && ratio > 0.0 && ratio <= 0.77) || (!buy_call && ratio >= 1.3) {
                score -= 5;
            n_against += 1;
                reasons.push(format!("futures book {ratio:.2}× buyers:sellers disagrees"));
            }
        }
        // Futures VOLUME over 10 min: who was aggressive (bought at ask vs sold at bid)?
        if let Some((buy, _)) = self.flow_share(10) {
            if (buy_call && buy >= 0.55) || (!buy_call && buy <= 0.45) {
                score += 5;
            n_agree += 1;
                reasons.push(format!("10 min futures volume {:.0}% bought at ask agrees", buy * 100.0));
            } else if (buy_call && buy <= 0.42) || (!buy_call && buy >= 0.58) {
                score -= 5;
            n_against += 1;
                reasons.push(format!("10 min futures volume {:.0}% bought at ask disagrees", buy * 100.0));
            }
        }
        // Chart indicators on NIFTY (each on its backtested timeframe)
        if self.sig.ind_factors {
            let want = if buy_call { 1 } else { -1 };
            for (name, d, why) in self.indicators() {
                if d == want {
                    score += 3;
                    n_agree += 1;
                    reasons.push(format!("{name} agrees ({why})"));
                } else if d == -want {
                    score -= 3;
                    n_against += 1;
                    reasons.push(format!("{name} disagrees ({why})"));
                }
            }
        }
        // 13 / 20 EMA on 3-minute candles: named on every signal; scores only with EMA1320_PTS.
        if let Some((d, why)) = self.ema1320() {
            let p = ema1320_pts();
            let want = if buy_call { 1 } else { -1 };
            if d == want {
                score += p;
                n_agree += (p != 0) as u32;
                reasons.push(format!("3m EMA 13/20 agrees ({why})"));
            } else if d == -want {
                score -= p;
                n_against += (p != 0) as u32;
                reasons.push(format!("3m EMA 13/20 disagrees ({why})"));
            } else {
                reasons.push(format!("3m EMA 13/20 mixed ({why})"));
            }
        }
        // Today's VWAP AND yesterday's final VWAP on the trade's side. As a day bias the side of both
        // was right 64% (NIFTY) vs 42% when they disagreed (reports/vwap-backtest.md), but as a score
        // it made the bot worse (66 days: off ₹2,12,264 · +5 ₹85,975 · +10 ₹1,87,358), so it is OFF
        // unless YVWAP_PTS is set.
        let yp = yvwap_pts();
        if yp != 0 {
            if let (Some((fut, dv)), Some(yv)) = (crate::glance::fut_vwap(self), crate::vwapview::yday_vwap(self)) {
                let (a, b) = (fut >= dv, fut >= yv);
                if a == b && a == buy_call {
                    score += yp;
                    n_agree += 1;
                    reasons.push(format!("today's VWAP {dv:.0} and yesterday's {yv:.0} both agree"));
                } else if a == b {
                    score -= yp;
                    n_against += 1;
                    reasons.push(format!("today's VWAP {dv:.0} and yesterday's {yv:.0} both disagree"));
                }
            }
        }
        // Each other index (BANKNIFTY, SENSEX…) at the same kind of level: +5 each
        for p in &self.peers {
            if (buy_call && p.at_support) || (!buy_call && p.at_resist) {
                score += 5;
            n_agree += 1;
                reasons.push(format!("{} also at {}", p.name, if buy_call { "support" } else { "resistance" }));
            }
        }
        let (contract, premium, delta) = match self.pick_strike(buy_call) {
            Some((c, p, d)) => (Some(c), p, d),
            None => (None, 0.0, 0.0),
        };
        // The option itself sitting on its own base (day low held / yesterday's low)
        if let Some(c) = &contract {
            if let Some(why) = self.option_on_base(c) {
                score += 10;
                n_agree += 1;
                reasons.push(why);
            } else if let Some(lv) = self.opt_lv.get(&c.token) {
                if lv.low_at >= now / 1000 - 60 && lv.tests == 0 && lv.high > lv.low * 1.15 {
                    score -= 5;
                    n_against += 1;
                    reasons.push(format!("{} just made a new day low", crate::optbase::short_sym(&c.symbol)));
                }
            }
        }
        let fb = factor_confluence_bonus(n_agree, n_against, self.sig.exp_score);
        if fb != 0 {
            score += fb;
            reasons.insert(0, format!("{} {n_agree} factors agree, {n_against} disagree → {fb:+}", if fb > 0 { "CONFLUENCE" } else { "AGAINST" }));
        }
        Signal {
            at: now,
            strategy,
            buy_call,
            spot: self.spot,
            contract,
            premium,
            delta,
            invalid,
            target,
            score: score.clamp(0, 100) as u8,
            reasons,
            also: Vec::new(),
        }
    }

    /// `e`: jump the chain to the signal's strike and open a BUY ticket for it.
    pub fn take_signal(&mut self) {
        let Some(s) = self.sig.log.first().cloned() else {
            self.status = "no signal yet".into();
            return;
        };
        let Some(c) = s.contract else {
            self.status = "signal has no strike within range".into();
            return;
        };
        if let Some(i) = self.rows.iter().position(|r| r.strike == c.strike) {
            self.sel = i;
            self.sel_call = c.is_call;
        }
        self.sig.dismissed = true;
        self.open_ticket(true);
    }
}

/// Exponential moving average, same length as `xs` (seeded with the first value).
pub fn ema(xs: &[f64], n: usize) -> Vec<f64> {
    let k = 2.0 / (n as f64 + 1.0);
    let mut out = Vec::with_capacity(xs.len());
    let mut e = xs.first().copied().unwrap_or(0.0);
    for x in xs {
        e = x * k + e * (1.0 - k);
        out.push(e);
    }
    out
}

/// True while the cash market is open: 09:15 to 15:30 IST, Mon–Fri. `now_ms` = unix ms.
/// After 15:30 the exchange still sends a closing print (on 18 Dec 2026 NIFTY's came 80 pts
/// below the last trade), which looked like a crash and fired a false BUY PE. No signals
/// from prices outside the session.
pub fn in_session(now_ms: i64) -> bool {
    let ist = now_ms / 1000 + 19_800;
    let min = ist.rem_euclid(86_400) / 60;
    let weekday = (ist.div_euclid(86_400) + 3).rem_euclid(7); // 1970-01-01 was a Thursday → 0 = Mon
    weekday < 5 && (9 * 60 + 15..15 * 60 + 30).contains(&min)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SrLevel;

    #[test]
    fn session_gate() {
        // 2026-12-18 is a Friday; 09:15 IST = 03:45 UTC
        let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 18).unwrap();
        let at = |h, m| day.and_hms_opt(h, m, 0).unwrap().and_utc().timestamp_millis() - 19_800_000;
        assert!(!in_session(at(9, 14)));
        assert!(in_session(at(9, 15)));
        assert!(in_session(at(15, 29)));
        assert!(!in_session(at(15, 30)));
        assert!(!in_session(at(15, 39))); // the closing print that fired the false BUY PE
        let sat = chrono::NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
        assert!(!in_session(sat.and_hms_opt(10, 0, 0).unwrap().and_utc().timestamp_millis() - 19_800_000));
    }

    fn app_with_support(level: f64) -> App {
        let mut app = App::new("TEST", "2099-01-01".into(), Vec::new(), 25_930.0);
        app.sig.min_score = 0; // test the triggers, not the filter
        app.sig.quiet = true;
        app.levels = vec![SrLevel { price: level, kind: SrKind::Support, tag: "DL".into() }];
        app
    }
    /// Feed one price per second from `from` to `to` seconds (inclusive).
    fn feed(app: &mut App, from: i64, to: i64, price: f64) {
        for t in from..=to {
            app.run_signals(t * 1000, price);
        }
    }

    #[test]
    fn wall_reject_needs_reclaim_and_hold() {
        let mut app = app_with_support(25_900.0);
        feed(&mut app, 0, 60, 25_930.0);
        feed(&mut app, 61, 61, 25_895.0); // −35 in 60 s through the day low → trigger
        assert!(app.sig.log.is_empty());
        feed(&mut app, 62, 100, 25_905.0); // reclaimed, but only 38 s
        assert!(app.sig.log.is_empty(), "not confirmed yet");
        feed(&mut app, 101, 125, 25_905.0); // held > 60 s
        let s = &app.sig.log[0];
        assert_eq!((s.strategy, s.buy_call), (Strategy::WallReject, true));
        assert!(s.invalid < 25_895.0 && s.target > 25_905.0);
        assert_eq!(app.sig.log.len(), 1, "WALL BREAK must not also fire");
    }

    #[test]
    fn wall_break_needs_to_stay_beyond() {
        let mut app = app_with_support(25_900.0);
        feed(&mut app, 0, 60, 25_930.0);
        feed(&mut app, 61, 125, 25_880.0); // broke and stayed 20 pts below for > 60 s
        let s = &app.sig.log[0];
        assert_eq!((s.strategy, s.buy_call), (Strategy::WallBreak, false));
        assert!(s.invalid > 25_900.0, "wrong if it gets back above the level");
    }

    #[test]
    fn slow_drift_through_a_level_is_not_a_signal() {
        let mut app = app_with_support(25_900.0);
        for t in 0..=300 {
            app.run_signals(t * 1000, 25_930.0 - t as f64 * 0.15); // 9 pts a minute
        }
        assert!(app.sig.log.is_empty());
    }

    #[test]
    fn spike_fade_waits_for_the_stall() {
        let mut app = App::new("TEST", "2099-01-01".into(), Vec::new(), 25_930.0);
        app.sig.min_score = 0;
        app.sig.quiet = true;
        for i in 0..900 {
            app.record_spot(i * 2, 25_930.0 + if i % 2 == 0 { 1.0 } else { -1.0 }); // calm session
        }
        app.sig.enabled = [false, false, true, false, false, false, false, false, false, false];
        feed(&mut app, 0, 60, 25_930.0);
        feed(&mut app, 61, 61, 25_890.0);
        feed(&mut app, 62, 62, 25_885.0); // low of the spike
        feed(&mut app, 63, 100, 25_897.0); // bounced 27% but only 38 s since the low
        assert!(app.sig.log.is_empty());
        feed(&mut app, 101, 125, 25_897.0);
        let s = &app.sig.log[0];
        assert_eq!((s.strategy, s.buy_call), (Strategy::SpikeFade, true));
    }
}

#[cfg(test)]
mod bar_tests {
    use super::*;

    fn bars(closes: &[f64], hl: f64) -> Vec<Bar> {
        closes
            .iter()
            .enumerate()
            .map(|(i, c)| Bar { t: 33_300 + i as i64 * 60, o: *c, h: c + hl, l: c - hl, c: *c, vol: 1_000, buy: 0, sell: 0 })
            .collect()
    }
    fn only(s: Strategy) -> [bool; 10] {
        let mut e = [false; 10];
        e[STRATEGIES.iter().position(|x| *x == s).unwrap()] = true;
        e
    }

    #[test]
    fn ema_cross_fires_after_the_hold_candle() {
        let mut app = App::new("TEST", "2099-01-01".into(), Vec::new(), 25_980.0);
        app.sig.enabled = only(Strategy::EmaCross);
        let mut closes = vec![26_000.0; 55];
        closes.extend([25_990.0, 26_030.0]); // dip, then cross above the 50 EMA
        app.fut_bars = bars(&[closes.clone(), vec![26_031.0]].concat(), 2.0); // last = forming
        assert!(app.bar_signals().is_empty(), "crossed, but no hold candle yet");
        closes.push(26_035.0); // holds above
        app.fut_bars = bars(&[closes, vec![26_036.0]].concat(), 2.0);
        let got = app.bar_signals();
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].0, got[0].1), (Strategy::EmaCross, true));
    }

    #[test]
    fn opening_range_breakout_fires_once() {
        let mut app = App::new("TEST", "2099-01-01".into(), Vec::new(), 25_965.0);
        app.sig.enabled = only(Strategy::Orb);
        let mut closes = vec![26_000.0; 15]; // 9:15–9:30, high 26010 / low 25990
        closes.extend([26_005.0, 26_008.0, 26_020.0, 26_025.0]); // breaks 26010, holds
        app.fut_bars = bars(&[closes.clone(), vec![26_026.0]].concat(), 10.0);
        let got = app.bar_signals();
        assert_eq!((got.len(), got[0].0, got[0].1), (1, Strategy::Orb, true));
        // a later candle above the high again doesn't repeat it
        closes.extend([26_005.0, 26_030.0, 26_031.0]);
        app.fut_bars = bars(&[closes, vec![26_032.0]].concat(), 10.0);
        assert!(app.bar_signals().is_empty());
    }
}

#[cfg(test)]
mod render {
    use super::*;

    /// Draws a demo screen with a signal banner and the signals window into a fake 140×45
    /// terminal. `cargo test render -- --nocapture` prints them.
    #[test]
    fn banner_and_window_render() {
        let (expiry, contracts, spot) = crate::kite::demo_chain();
        let mut app = App::new("DEMO", expiry, contracts, spot);
        let now = crate::now().timestamp_millis();
        let s = Signal {
            at: now - 4_000,
            strategy: Strategy::WallReject,
            buy_call: true,
            spot: 25_905.0,
            contract: app.rows.iter().find(|r| r.strike == 25_900.0).and_then(|r| r.ce.clone()),
            premium: 118.5,
            delta: 0.48,
            invalid: 25_880.0,
            target: 25_940.0,
            score: 70,
            reasons: vec!["spiked 38 pts through WHS 25900 (weekly + hourly)".into(), "reclaimed and held 60 s".into(), "range PCR 1.18 agrees".into()],
            also: vec![Strategy::Vwap],
        };
        app.sig.log.push(s);
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 45)).unwrap();
        let dump = |term: &ratatui::Terminal<ratatui::backend::TestBackend>| {
            let b = term.backend().buffer();
            (0..b.area.height)
                .map(|y| (0..b.area.width).map(|x| b[(x, y)].symbol().to_string()).collect::<String>())
                .collect::<Vec<_>>()
                .join("\n")
        };
        term.draw(|f| crate::ui::draw(f, &app)).unwrap();
        let screen = dump(&term);
        assert!(screen.contains("BUY CE") && screen.contains("WALL REJECT"));
        println!("{screen}");
        app.sig.popup = true;
        term.draw(|f| crate::ui::draw(f, &app)).unwrap();
        let screen = dump(&term);
        assert!(screen.contains("SIGNALS") && screen.contains("SPIKE FADE"));
        println!("{screen}");
    }
}

#[cfg(test)]
mod filter_tests {
    use crate::App;

    #[test]
    fn score_floor_gap_and_daily_cap() {
        let mut app = App::new("TEST", "2099-01-01".into(), Vec::new(), 25_930.0);
        app.sig.quiet = true;
        app.sig.daily_cap = 2;
        let t0 = 1_800_000_000_000i64;
        let sig = |at: i64, call: bool, score: u8| crate::signals::Signal {
            at, strategy: crate::signals::Strategy::Flow, buy_call: call, spot: 0.0, contract: None, premium: 0.0,
            delta: 0.0, invalid: 0.0, target: 0.0, score, reasons: vec![], also: vec![],
        };
        // weak → filtered; ok → shown; 1 min later other side → too soon; 4 min later → shown; then capped
        for (dt, call, score, shown) in [(0, true, 40, 0), (0, true, 65, 1), (60, false, 70, 1), (240, false, 70, 2), (500, true, 90, 2)] {
            app.sig_test_push(sig(t0 + dt * 1000, call, score));
            assert_eq!(app.sig.log.len(), shown, "at +{dt}s");
        }
        assert_eq!(app.sig.filtered_today, 3);
    }
}

#[cfg(test)]
mod confluence_tests {
    use super::{factor_confluence_bonus, strategy_confluence_bonus};

    #[test]
    fn agreement_compounds_in_exp_mode() {
        assert_eq!((2..=5).map(|n| strategy_confluence_bonus(n, false)).collect::<Vec<_>>(), vec![10, 20, 30, 40]);
        assert_eq!((2..=5).map(|n| strategy_confluence_bonus(n, true)).collect::<Vec<_>>(), vec![10, 30, 70, 70]);
        assert_eq!(factor_confluence_bonus(5, 0, true), 20);
        assert_eq!(factor_confluence_bonus(3, 0, true), 5);
        assert_eq!(factor_confluence_bonus(2, 0, true), 0);
        assert_eq!(factor_confluence_bonus(0, 3, true), -10);
        assert_eq!(factor_confluence_bonus(5, 0, false), 0);
    }
}

/// Score for the 3-minute 13 / 20 EMA agreeing with a signal: 0 (shown, not scored) unless EMA1320_PTS=5 etc.
fn ema1320_pts() -> i32 {
    static P: std::sync::OnceLock<i32> = std::sync::OnceLock::new();
    *P.get_or_init(|| std::env::var("EMA1320_PTS").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(0))
}

/// Score for today's + yesterday's VWAP agreeing with a signal: 0 (off) unless YVWAP_PTS=5 etc.
fn yvwap_pts() -> i32 {
    static P: std::sync::OnceLock<i32> = std::sync::OnceLock::new();
    *P.get_or_init(|| std::env::var("YVWAP_PTS").ok().and_then(|v| v.parse().ok()).unwrap_or(0))
}

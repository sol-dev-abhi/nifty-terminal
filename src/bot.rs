//! Autobot Optimus — takes the terminal's own BUY CE / BUY PE signals by itself, sets the stop
//! and the profit target, and books the profit. Off until you press O (and confirm with y).
//!
//! What it does, on every price update while it is ON:
//!   ENTRY  a new signal (≤ 20 s old) with score ≥ BOT_MIN_SCORE, 09:20–14:45, no bot trade open,
//!          under BOT_MAX_TRADES today and above the bot's daily loss limit, spread tight →
//!          BUY BOT_LOTS lots (10) of the signal's strike at MARKET. Each signal is used once.
//!   STOP   the signal's "idea is wrong" index level, pulled in to just below the nearest
//!          support where futures buyers / bids / put writers are sitting (flow.rs), and never
//!          more than 30% of the premium. A trade whose stop is further than its target is skipped.
//!   TARGET how far its own past trades usually ran (median best move of the last 20, once it
//!          has 10), or until then ≈ 18% of the average daily range of the last 5 days.
//!   BOOK   at the target · when it gave back 40% of a move that reached 80% of the target ·
//!          stop moved to entry once it reached half the target · after 25 min going nowhere ·
//!          at 15:15.
//!
//! Who owns what: the bot only ever sells the quantity it bought. If you (here or in Kite)
//! sell some of it, the bot's share shrinks to what is left; if it reaches 0 the trade is
//! "closed by you" and that signal is never taken again. Anything you buy yourself is yours.
//! O again turns it OFF: nothing is closed, it just stops buying and stops managing.

use std::collections::HashSet;

use crate::trade::OrderReq;
use crate::{pts, App};

pub const MAX_AGE_MS: i64 = 20_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum State {
    Entering,
    Open,
    Exiting,
    Closed,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct BotTrade {
    pub id: u32,
    pub signal_at: i64,
    pub signal: String,
    pub symbol: String,
    pub token: u32,
    pub lot: u32,
    pub buy_call: bool,
    /// Quantity asked for, and quantity the bot owns now.
    pub want: u32,
    pub qty: u32,
    /// Position qty just before an order was sent (to see what the order added / removed).
    pub baseline: i64,
    pub sent_at: i64,
    pub entry_px: f64,
    pub entry_spot: f64,
    pub stop_spot: f64,
    pub target_spot: f64,
    pub premium_stop: f64,
    /// Best index move in the trade's favour so far (points).
    pub peak: f64,
    pub state: State,
    pub reason: String,
    pub exit_px: f64,
    pub closed_at: i64,
    /// Realised P&L of what the bot sold (or what was left when you closed it).
    pub pnl: f64,
    pub plan: String,
    /// Sell-only mode: this trade SOLD the option (credit spread), with `hedge` bought further out.
    #[serde(default)]
    pub short: bool,
    #[serde(default)]
    pub hedge_symbol: String,
    #[serde(default)]
    pub hedge_token: u32,
    #[serde(default)]
    pub hedge_entry: f64,
    #[serde(default)]
    pub hedge_exit: f64,
    /// Position's traded value / qty on our side just before the entry order (to price this fill alone).
    #[serde(default)]
    pub val0: f64,
    #[serde(default)]
    pub cnt0: u32,
    #[serde(default)]
    pub hval0: f64,
    #[serde(default)]
    pub hcnt0: u32,
}

impl BotTrade {
    /// Index direction the trade wants: +1 up, -1 down.
    pub fn dir(&self) -> f64 {
        if self.buy_call { 1.0 } else { -1.0 }
    }
    /// +1 for a bought option, -1 for a sold one.
    pub fn sgn(&self) -> f64 {
        if self.short { -1.0 } else { 1.0 }
    }
    /// P&L of `q` of the main leg (+ the hedge) at these prices.
    pub fn leg_pnl(&self, ltp: f64, hedge_ltp: f64, q: u32) -> f64 {
        let main = self.sgn() * (ltp - self.entry_px) * q as f64;
        let hedge = if self.hedge_token != 0 && self.hedge_entry > 0.0 { (hedge_ltp - self.hedge_entry) * q as f64 } else { 0.0 };
        main + hedge
    }
}

pub struct Bot {
    pub on: bool,
    /// Waiting for y / n after O.
    pub confirm: bool,
    pub lots: u32,
    pub min_score: u8,
    pub max_trades: u32,
    pub loss_limit: f64,
    pub trades: Vec<BotTrade>,
    pub note: String,
    seen: HashSet<i64>,
    /// Average daily range of the last 5 days (index points), for the first target.
    pub atr5: Option<f64>,
    /// Best moves (points) of its past trades, newest last.
    pub history: Vec<f64>,
    dir: String,
    /// SELL-ONLY mode: bullish signal → sell a put spread, bearish → sell a call spread.
    pub sell_only: bool,
    /// ON mode: buy options until `buy_until`, then sell hedged spreads (BOT_MIXED=1), or only buy
    /// until `buy_until` and nothing after (BOT_MIXED=0). SELL-ONLY ignores both.
    pub mixed: bool,
    /// Minutes after midnight IST (BOT_BUY_UNTIL=HH:MM).
    pub buy_until: i64,
    /// Hedge distance in strikes for sell-only mode.
    pub hedge_steps: usize,
    /// Backtests: only take signals whose strategy name contains this.
    pub only: Option<String>,
    /// Dynamic sizing (BOT_SIZING=dynamic, the default) vs a fixed BOT_LOTS (BOT_SIZING=fixed).
    pub dynamic: bool,
    /// Dynamic sizing bounds (also capped by MAX_LOTS_PER_ORDER).
    pub min_lots: u32,
    pub max_lots: u32,
    /// ₹ the bot may lose on ONE trade if its stop is hit, at full confidence (score 100).
    pub risk_per_trade: f64,
    /// Scale the risk budget with the score (BOT_SIZE_BY_SCORE=1) or not (0 = same ₹ risk each trade).
    pub by_score: bool,
}

/// How many lots to take. Pure so it can be tested and explained.
///   confidence = 0.25 … 1.0, growing EXPONENTIALLY with the score above the minimum
///                (score at the minimum → 25% of the budget, 100 → 100%)
///   budget     = risk_per_trade × confidence, halved after 2 losing bot trades in a row,
///                and never more than what is left of the bot's daily loss limit
///   lots       = budget ÷ (₹ lost per lot if the stop is hit), clamped to [min, max]
#[cfg(test)]
pub fn size_lots(score: u8, min_score: u8, risk_per_lot: f64, risk_per_trade: f64, loss_room: f64, losing_streak: u32, min: u32, max: u32) -> (u32, String) {
    size_lots_by(true, score, min_score, risk_per_lot, risk_per_trade, loss_room, losing_streak, min, max)
}

#[allow(clippy::too_many_arguments)]
pub fn size_lots_by(by_score: bool, score: u8, min_score: u8, risk_per_lot: f64, risk_per_trade: f64, loss_room: f64, losing_streak: u32, min: u32, max: u32) -> (u32, String) {
    let f = ((score as f64 - min_score as f64) / (100.0 - min_score as f64).max(1.0)).clamp(0.0, 1.0);
    let conf = if by_score { 0.25 + 0.75 * ((2f64).powf(3.0 * f) - 1.0) / 7.0 } else { 1.0 };
    let mut budget = risk_per_trade * conf;
    let mut why = format!("score {score} → {:.0}% of ₹{:.0} risk", conf * 100.0, risk_per_trade);
    if losing_streak >= 2 {
        budget *= 0.5;
        why.push_str(", halved after 2 losses in a row");
    }
    if loss_room < budget {
        budget = loss_room.max(0.0);
        why.push_str(", capped by the daily loss room left");
    }
    if risk_per_lot <= 0.0 {
        return (min.max(1), format!("{why} · stop risk unknown → minimum"));
    }
    let raw = (budget / risk_per_lot).floor() as u32;
    let lots = raw.clamp(min.max(1), max.max(min.max(1)));
    (lots, format!("{why} ÷ ₹{risk_per_lot:.0}/lot at the stop = {raw} → {lots} lots"))
}

fn env_or<T: std::str::FromStr>(key: &str, default: T) -> T {
    std::env::var(key).ok().and_then(|v| v.trim().parse().ok()).unwrap_or(default)
}

impl Bot {
    fn clone_settings(&self) -> Bot {
        Bot {
            on: false,
            confirm: false,
            lots: self.lots,
            min_score: self.min_score,
            max_trades: self.max_trades,
            loss_limit: self.loss_limit,
            trades: Vec::new(),
            note: String::new(),
            seen: HashSet::new(),
            atr5: self.atr5,
            history: Vec::new(),
            dir: String::new(),
            sell_only: self.sell_only,
            mixed: self.mixed,
            buy_until: self.buy_until,
            hedge_steps: self.hedge_steps,
            only: None,
            dynamic: self.dynamic,
            min_lots: self.min_lots,
            max_lots: self.max_lots,
            risk_per_trade: self.risk_per_trade,
            by_score: self.by_score,
        }
    }

    /// "12:00"
    pub fn buy_until_text(&self) -> String {
        format!("{:02}:{:02}", self.buy_until / 60, self.buy_until % 60)
    }

    /// What ON does, in words.
    pub fn mode_text(&self) -> String {
        if self.sell_only {
            "SELL-ONLY: hedged credit spreads all day".into()
        } else if self.mixed {
            format!("BUYS options until {}, then SELLS hedged spreads", self.buy_until_text())
        } else {
            format!("BUYS options until {}, nothing new after", self.buy_until_text())
        }
    }

    /// "2–20 lots sized by score & stop risk (₹10,000 per trade)" or "10 lots".
    pub fn size_text(&self) -> String {
        if self.dynamic {
            format!("{}–{} lots, sized by score & stop risk (₹{:.0} at full confidence)", self.min_lots, self.max_lots, self.risk_per_trade)
        } else {
            format!("{} lots", self.lots)
        }
    }

    pub fn new(mode: &str, today: chrono::NaiveDate) -> Self {
        let days = crate::levels::load();
        let recent: Vec<_> = days.iter().filter(|d| d.0 < today).rev().take(5).collect();
        let atr5 = (!recent.is_empty()).then(|| recent.iter().map(|d| d.2 - d.3).sum::<f64>() / recent.len() as f64);
        let dir = if mode == "LIVE" { "bot".to_string() } else { format!("bot-{}", mode.to_lowercase()) };
        let mut b = Bot {
            on: false,
            confirm: false,
            lots: env_or("BOT_LOTS", 10),
            min_score: env_or("BOT_MIN_SCORE", 60),
            max_trades: env_or("BOT_MAX_TRADES", 6),
            loss_limit: env_or("BOT_LOSS_LIMIT", 60_000.0),
            trades: Vec::new(),
            note: String::new(),
            seen: HashSet::new(),
            atr5,
            history: Vec::new(),
            dir,
            sell_only: env_or("BOT_SELL_ONLY", 0u8) == 1,
            // Backtest (61 days, 10 lots): buy all day ₹1,29,213 · buy→sell at 13:00 ₹78,034 ·
            // at 12:00 ₹36,081 · at 11:00 ₹24,767 · buy only till 12:00 ₹45,071. So OFF by default.
            mixed: env_or("BOT_MIXED", 0u8) == 1,
            buy_until: std::env::var("BOT_BUY_UNTIL")
                .ok()
                .and_then(|v| {
                    let (h, m) = v.trim().split_once(':')?;
                    Some(h.parse::<i64>().ok()? * 60 + m.parse::<i64>().ok()?)
                })
                .unwrap_or(14 * 60 + 45),
            hedge_steps: env_or("BOT_HEDGE_STEPS", 4usize),
            only: None,
            dynamic: std::env::var("BOT_SIZING").map(|v| v.trim() != "fixed").unwrap_or(true),
            min_lots: env_or("BOT_MIN_LOTS", 2),
            max_lots: env_or("BOT_MAX_LOTS", 20),
            risk_per_trade: env_or("BOT_RISK_PER_TRADE", 10_000.0),
            by_score: env_or("BOT_SIZE_BY_SCORE", 0u8) == 1,
        };
        if !cfg!(test) {
            b.load(today);
        }
        b
    }

    fn state_file(&self, day: chrono::NaiveDate) -> String {
        format!("{}/state-{day}.json", self.dir)
    }

    /// Today's bot trades (survive a restart) and the best-move history of past days.
    fn load(&mut self, today: chrono::NaiveDate) {
        // a replay starts the day fresh every time; live / paper pick up where they left off
        if self.dir == "bot-replay" {
            let _ = std::fs::remove_file(self.state_file(today));
        } else if let Ok(t) = std::fs::read_to_string(self.state_file(today)) {
            self.trades = serde_json::from_str(&t).unwrap_or_default();
            self.seen = self.trades.iter().map(|t| t.signal_at).collect();
        }
        let mut files: Vec<_> = std::fs::read_dir(&self.dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.to_string_lossy().contains("state-")).collect();
        files.sort();
        for f in files {
            // only days before today (a replay of an older day must not see the future)
            let name = f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if name.trim_start_matches("state-").trim_end_matches(".json") >= today.to_string().as_str() {
                continue;
            }
            let trades: Vec<BotTrade> = std::fs::read_to_string(&f).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
            self.history.extend(trades.iter().filter(|t| t.state == State::Closed && t.entry_px > 0.0 && t.pnl > 0.0).map(|t| t.peak));
        }
        let n = self.history.len();
        self.history.drain(..n.saturating_sub(20));
    }

    fn save(&self) {
        if cfg!(test) {
            return;
        }
        let _ = std::fs::create_dir_all(&self.dir);
        let _ = std::fs::write(self.state_file(crate::now().date_naive()), serde_json::to_string_pretty(&self.trades).unwrap_or_default());
    }

    /// Profit target in index points, and where the number came from.
    pub fn target_pts(&self) -> (f64, String) {
        // floor: never less than 12% of the 5-day average range ("not too small")
        let floor = self.atr5.map(|a| (a * 0.12).max(pts(15.0))).unwrap_or(pts(20.0));
        // learn from the trades that worked: how far did winners usually run?
        let mut wins: Vec<f64> = self.history.iter().copied().filter(|x| *x > 0.0).collect();
        if wins.len() >= 6 {
            wins.sort_by(|a, b| a.total_cmp(b));
            let med = wins[wins.len() / 2];
            let t = (med * 0.8).clamp(floor, pts(80.0));
            return (t, format!("80% of how far its winning trades usually ran ({med:.0} pts, {} trades), floor {floor:.0}", wins.len()));
        }
        match self.atr5 {
            Some(a) => ((a * 0.18).clamp(pts(15.0), pts(60.0)), format!("18% of the 5-day average range ({a:.0} pts)")),
            None => (pts(25.0), "default 25 pts (no daily history yet)".into()),
        }
    }

    pub fn open(&self) -> Option<&BotTrade> {
        self.trades.iter().find(|t| t.state != State::Closed)
    }

    /// Quantity of `symbol` that belongs to the bot.
    pub fn qty_of(&self, symbol: &str) -> i64 {
        self.trades.iter().filter(|t| t.state != State::Closed && t.symbol == symbol).map(|t| t.qty as i64).sum()
    }
}

/// Real-money bot trading needs its own switch, on top of TRADING=on.
fn live_allowed() -> bool {
    std::env::var("BOT_LIVE").is_ok_and(|v| matches!(v.trim().to_lowercase().as_str(), "on" | "true" | "1" | "yes"))
}

impl App {
    fn ltp_or(&self, token: u32, dflt: f64) -> f64 {
        self.ticks.get(&token).map(|x| x.ltp).filter(|x| *x > 0.0).unwrap_or(dflt)
    }

    /// (traded value, qty) on the buy or sell side of a position.
    fn side_totals(&self, symbol: &str, buy: bool) -> (f64, u32) {
        self.trade
            .positions
            .iter()
            .find(|p| p.symbol == symbol)
            .map(|p| if buy { (p.buy_value, p.buy_qty as u32) } else { (p.sell_value, p.sell_qty as u32) })
            .unwrap_or((0.0, 0))
    }

    /// Average price of what was traded on that side since (val0, cnt0).
    fn side_fill(&self, symbol: &str, buy: bool, val0: f64, cnt0: u32) -> Option<f64> {
        let (v, c) = self.side_totals(symbol, buy);
        (c > cnt0).then(|| (v - val0) / (c - cnt0) as f64)
    }

    fn pos_qty(&self, symbol: &str) -> i64 {
        self.trade.positions.iter().find(|p| p.symbol == symbol).map(|p| p.qty).unwrap_or(0)
    }

    /// Realised (closed) + open P&L of the bot's trades today.
    pub fn bot_pnl(&self) -> f64 {
        self.bot
            .trades
            .iter()
            .map(|t| match t.state {
                State::Closed => t.pnl,
                _ => t.pnl + t.leg_pnl(self.ltp_or(t.token, t.entry_px), self.ltp_or(t.hedge_token, t.hedge_entry), t.qty),
            })
            .sum()
    }

    /// O: off → ask to turn on; on → off (nothing is closed).
    pub fn bot_toggle(&mut self) {
        if self.bot.on {
            self.bot.on = false;
            self.status = "🤖 Optimus OFF — open bot trades stay open; you manage them now".into();
            return;
        }
        if !self.trade.paper && !live_allowed() {
            self.status = "🤖 Optimus is paper-only: try it in `demo` or `replay` (BOT_LIVE=on in .env allows real money)".into();
            return;
        }
        self.bot.confirm = true;
        let (tgt, why) = self.bot.target_pts();
        let live = !self.trade.paper;
        self.advice_popup = Some(vec![
            (
                format!("🤖 Autobot Optimus — {}", if live { "REAL ORDERS on your Kite account" } else { "paper trading" }),
                vec![
                    format!("Takes signals scoring ≥ {} by itself: {} at market, one trade at a time.", self.bot.min_score, self.bot.size_text()),
                    format!("y = ON: {} (BOT_MIXED / BOT_BUY_UNTIL) · s = SELL-ONLY: hedged spreads all day.", Bot { sell_only: false, ..self.bot.clone_settings() }.mode_text()),
                    format!("Target now ≈ {tgt:.0} index pts ({why})."),
                    "Stop: the signal's invalidation level, tightened to just below the nearest support where buyers sit; max 30% of premium.".into(),
                    "Books profit at the target, or when a good move gives back 40%; stop to entry at half the target; out after 25 min going nowhere; all out 15:15.".into(),
                    format!(
                        "Stops for the day after {} trades or a bot loss of {} (BOT_MAX_TRADES / BOT_LOSS_LIMIT in .env).",
                        self.bot.max_trades,
                        crate::ui::inr(-self.bot.loss_limit)
                    ),
                    "You can exit any time (X / Z / Kite). Whatever you close stays closed: that signal is not taken again.".into(),
                    "O again = OFF: it stops buying and stops managing; nothing is closed.".into(),
                ],
            ),
            (
                if live { "y = START buying with real money · s = START SELL-ONLY (hedged spreads) · any other key = cancel".into() } else { "y = start (buys options) · s = start SELL-ONLY (sells hedged credit spreads) · any other key = cancel".into() },
                vec!["The signals have not been proven on enough days yet. Run it in replay / paper first and read its trades (T).".into()],
            ),
        ]);
    }

    pub fn bot_confirm(&mut self, yes: bool) {
        self.bot_confirm_mode(yes, false)
    }

    /// y = buying mode, s = sell-only mode.
    pub fn bot_confirm_mode(&mut self, yes: bool, sell_only: bool) {
        self.bot.confirm = false;
        self.advice_popup = None;
        if yes {
            self.bot.on = true;
            self.bot.sell_only = sell_only;
            self.status = format!(
                "🤖 Optimus ON — {} · {} · O to stop · T trades",
                self.bot.mode_text(),
                self.bot.size_text()
            );
        } else {
            self.status = "Optimus stays off".into();
        }
    }

    /// T: the bot's trades today.
    pub fn bot_window(&self) -> Vec<(String, Vec<String>)> {
        let inr = crate::ui::inr;
        let (tgt, why) = self.bot.target_pts();
        let mut out = vec![(
            format!(
                "🤖 Optimus {}{} · {} trade(s) today · bot P&L {}",
                if self.bot.on { "ON" } else { "OFF" },
                if self.bot.sell_only { " SELL-ONLY" } else { "" },
                self.bot.trades.iter().filter(|t| t.entry_px > 0.0).count(),
                inr(self.bot_pnl())
            ),
            vec![format!("Target now {tgt:.0} pts: {why}"), format!("Last decision: {}", if self.bot.note.is_empty() { "–" } else { &self.bot.note })],
        )];
        for t in self.bot.trades.iter().rev() {
            let ltp = self.ticks.get(&t.token).map(|x| x.ltp).unwrap_or(t.entry_px);
            let hhmm = |ms: i64| {
                chrono::DateTime::from_timestamp_millis(ms)
                    .map(|d| d.with_timezone(&chrono::FixedOffset::east_opt(19_800).unwrap()).format("%H:%M:%S").to_string())
                    .unwrap_or_default()
            };
            let state = match t.state {
                State::Entering => if t.short { "selling…" } else { "buying…" }.to_string(),
                State::Open => format!("OPEN {} lots · now {ltp:.2} · {}", t.qty / t.lot.max(1), inr(t.pnl + t.leg_pnl(ltp, self.ltp_or(t.hedge_token, t.hedge_entry), t.qty))),
                State::Exiting => if t.short { "buying back…" } else { "selling…" }.to_string(),
                State::Closed => format!("closed {} · {} · {}", hhmm(t.closed_at), t.reason, inr(t.pnl)),
            };
            out.push((
                format!("#{} {} {} · {}", t.id, hhmm(t.sent_at), t.symbol, state),
                vec![
                    format!("signal: {}", t.signal),
                    if t.short {
                        format!("SOLD {} @ {:.2} (hedge bought {} @ {:.2}) with {} at {:.0}", t.want / t.lot.max(1), t.entry_px, t.hedge_symbol, t.hedge_entry, crate::idx().name, t.entry_spot)
                    } else {
                        format!("bought {} @ {:.2} with {} at {:.0}", t.want / t.lot.max(1), t.entry_px, crate::idx().name, t.entry_spot)
                    },
                    format!("stop {} {:.0} (or premium {:.1}) · target {:.0} · best move {:+.0} pts", crate::idx().name, t.stop_spot, t.premium_stop, t.target_spot, t.peak),
                    t.plan.clone(),
                ],
            ));
        }
        out
    }

    /// Called on every index update.
    pub fn bot_tick(&mut self, now_ms: i64) {
        let before = format!("{:?}", self.bot.trades.iter().map(|t| (t.state, t.qty)).collect::<Vec<_>>());
        self.bot_track(now_ms);
        if self.bot.on {
            self.bot_manage(now_ms);
            self.bot_enter(now_ms);
        }
        let after = format!("{:?}", self.bot.trades.iter().map(|t| (t.state, t.qty)).collect::<Vec<_>>());
        if before != after {
            self.bot.save();
        }
    }

    /// Match what the orders did (or what you did) to the bot's trades.
    fn bot_track(&mut self, now_ms: i64) {
        for i in 0..self.bot.trades.len() {
            let t = self.bot.trades[i].clone();
            // shorts are negative positions: flip so "held" is always ≥ 0
            let actual = self.pos_qty(&t.symbol) * t.sgn() as i64;
            let ltp = self.ltp_or(t.token, t.entry_px);
            let hltp = self.ltp_or(t.hedge_token, t.hedge_entry);
            let mut t2 = t.clone();
            match t.state {
                State::Entering => {
                    let added = (actual - t.baseline * t.sgn() as i64).max(0) as u32;
                    if added >= t.want || (now_ms - t.sent_at > 30_000 && added > 0) {
                        t2.qty = added.min(t.want);
                        t2.state = State::Open;
                        // this order's own fill price: change in the position's traded value / qty
                        t2.entry_px = self.side_fill(&t.symbol, !t.short, t.val0, t.cnt0).unwrap_or(ltp);
                        if t.short {
                            t2.premium_stop = t2.entry_px * 1.40; // sold premium up 40% → out
                            t2.hedge_entry = self.side_fill(&t.hedge_symbol, true, t.hval0, t.hcnt0).unwrap_or(hltp);
                        } else {
                            t2.premium_stop = t2.premium_stop.max(t2.entry_px * 0.70);
                        }
                    } else if now_ms - t.sent_at > 30_000 {
                        t2.state = State::Closed;
                        t2.reason = "buy did not fill".into();
                        t2.closed_at = now_ms;
                    }
                }
                State::Open => {
                    if actual < t.qty as i64 {
                        // you (or Kite) sold some of it
                        let gone = t.qty - actual.max(0) as u32;
                        t2.pnl += t.leg_pnl(ltp, hltp, gone);
                        t2.qty -= gone;
                        if t2.qty == 0 {
                            t2.state = State::Closed;
                            t2.reason = "closed by you".into();
                            t2.exit_px = ltp;
                            t2.closed_at = now_ms;
                        }
                    }
                }
                State::Exiting => {
                    let sold = (t.baseline * t.sgn() as i64 - actual).max(0) as u32;
                    if sold >= t.qty {
                        let px = self.side_fill(&t.symbol, t.short, t.val0, t.cnt0).unwrap_or(ltp);
                        let hpx = if t.hedge_token != 0 { self.side_fill(&t.hedge_symbol, false, t.hval0, t.hcnt0).unwrap_or(hltp) } else { hltp };
                        t2.pnl += t.leg_pnl(px, hpx, t.qty);
                        t2.exit_px = px;
                        t2.hedge_exit = hpx;
                        t2.qty = 0;
                        t2.state = State::Closed;
                        t2.closed_at = now_ms;
                        if !self.trade.paper {
                            t2.reason.push_str(" (exit price ≈ LTP)");
                        }
                    } else if now_ms - t.sent_at > 30_000 {
                        t2.state = State::Open;
                        self.bot.note = format!("#{} exit didn't fill in 30 s — will try again", t.id);
                    }
                }
                State::Closed => {}
            }
            if t2.state == State::Closed && t.state != State::Closed {
                self.status = format!("🤖 #{} {} {} · {}", t.id, t2.symbol, t2.reason, crate::ui::inr(t2.pnl));
                if t2.pnl > 0.0 {
                    self.bot.history.push(t2.peak);
                }
            }
            self.bot.trades[i] = t2;
        }
    }

    fn bot_manage(&mut self, now_ms: i64) {
        let Some(i) = self.bot.trades.iter().position(|t| t.state == State::Open) else { return };
        let t = self.bot.trades[i].clone();
        let fav = (self.spot - t.entry_spot) * t.dir();
        let ltp = self.ticks.get(&t.token).map(|x| x.ltp).unwrap_or(0.0);
        let target = (t.target_spot - t.entry_spot).abs();
        let peak = t.peak.max(fav);
        self.bot.trades[i].peak = peak;
        // stop to entry once half the target is in
        if peak >= target * 0.5 && (t.stop_spot - t.entry_spot) * t.dir() < 0.0 {
            self.bot.trades[i].stop_spot = t.entry_spot + t.dir() * pts(2.0);
            self.bot.note = format!("#{} reached half the target — stop moved to entry", t.id);
        }
        let ist = now_ms / 1000 + 19_800;
        let mins = (ist.rem_euclid(86_400)) / 60;
        let stop = self.bot.trades[i].stop_spot;
        let reason = if fav >= target {
            Some(format!("target +{fav:.0} pts booked"))
        } else if peak >= target * 0.8 && fav <= peak * 0.6 {
            Some(format!("profit protected: gave back from +{peak:.0} to +{fav:.0}"))
        } else if (self.spot - stop) * t.dir() <= 0.0 {
            Some(if (stop - t.entry_spot) * t.dir() >= 0.0 { "stopped at entry".to_string() } else { format!("stop {stop:.0} hit") })
        } else if ltp > 0.0 && ((!t.short && ltp <= t.premium_stop) || (t.short && ltp >= t.premium_stop)) {
            Some(format!("premium stop {:.1} hit", t.premium_stop))
        } else if now_ms - t.sent_at > 25 * 60_000 && peak < target * 0.3 {
            Some("25 min without follow-through".into())
        } else if mins >= 15 * 60 + 15 && !self.mode.starts_with("DEMO") {
            Some("15:15 — out before the close".into())
        } else {
            None
        };
        let Some(reason) = reason else { return };
        let r = OrderReq { symbol: t.symbol.clone(), token: t.token, lot: t.lot, is_buy: t.short, qty: t.qty, market: true, price: 0.0, hedged: true };
        let baseline = self.pos_qty(&t.symbol);
        let (v0, c0) = self.side_totals(&t.symbol, t.short);
        let (hv0, hc0) = self.side_totals(&t.hedge_symbol, false);
        let mut orders = vec![r];
        if t.short && t.hedge_token != 0 {
            // buy back the short first, then sell the hedge
            orders.push(OrderReq { symbol: t.hedge_symbol.clone(), token: t.hedge_token, lot: t.lot, is_buy: false, qty: t.qty, market: true, price: 0.0, hedged: true });
        }
        self.submit(orders);
        let tt = &mut self.bot.trades[i];
        tt.state = State::Exiting;
        tt.baseline = baseline;
        tt.val0 = v0;
        tt.cnt0 = c0;
        tt.hval0 = hv0;
        tt.hcnt0 = hc0;
        tt.sent_at = now_ms;
        tt.reason = reason.clone();
        self.bot.note = format!("#{} selling: {reason}", t.id);
        self.bot_track(now_ms);
    }

    fn bot_enter(&mut self, now_ms: i64) {
        let Some(s) = self.sig.log.first().cloned() else { return };
        if self.bot.seen.contains(&s.at) || now_ms - s.at > MAX_AGE_MS || now_ms < s.at {
            return;
        }
        self.bot.seen.insert(s.at);
        let skip = |app: &mut App, why: String| {
            app.bot.note = format!("skipped {} {} (score {}): {why}", s.side(), s.names(), s.score);
            app.status = format!("🤖 {}", app.bot.note);
        };
        let ist = now_ms / 1000 + 19_800;
        let mins = (ist.rem_euclid(86_400)) / 60;
        let taken = self.bot.trades.iter().filter(|t| t.entry_px > 0.0 || t.state != State::Closed).count() as u32;
        if s.score < self.bot.min_score {
            return skip(self, format!("score below {}", self.bot.min_score));
        }
        // the made-up demo market runs at any hour; live and replays keep market hours
        if !self.mode.starts_with("DEMO") && !(9 * 60 + 20..=14 * 60 + 45).contains(&mins) {
            return skip(self, "only 09:20–14:45".into());
        }
        if let Some(o) = &self.bot.only {
            if !s.names().contains(o.as_str()) {
                return;
            }
        }
        if self.bot.open().is_some() {
            return skip(self, "a bot trade is already open".into());
        }
        if taken >= self.bot.max_trades {
            return skip(self, format!("{} trades today (BOT_MAX_TRADES)", self.bot.max_trades));
        }
        if self.bot_pnl() <= -self.bot.loss_limit {
            return skip(self, "bot daily loss limit reached".into());
        }
        let late = mins >= self.bot.buy_until;
        if late && !self.bot.sell_only && !self.bot.mixed && !self.mode.starts_with("DEMO") {
            return skip(self, format!("buys only until {} (BOT_BUY_UNTIL)", self.bot.buy_until_text()));
        }
        let sell_now = self.bot.sell_only || (self.bot.mixed && late && !self.mode.starts_with("DEMO"));
        let Some(mut c) = s.contract.clone() else { return skip(self, "no strike in reach".into()) };
        // SELL-ONLY: bullish → sell the PUT at that strike (floor), bearish → sell the CALL;
        // hedge = buy the same type `hedge_steps` strikes further out.
        let mut hedge: Option<crate::Contract> = None;
        if sell_now {
            let Some(i) = self.rows.iter().position(|r| (r.strike - c.strike).abs() < 0.5) else { return skip(self, "strike not in the chain".into()) };
            let pick = |r: &crate::Row| if s.buy_call { r.pe.clone() } else { r.ce.clone() };
            let j = if s.buy_call { i.checked_sub(self.bot.hedge_steps) } else { Some(i + self.bot.hedge_steps) };
            let (Some(main), Some(h)) = (pick(&self.rows[i]), j.and_then(|j| self.rows.get(j)).and_then(pick)) else {
                return skip(self, "no hedge strike in the chain".into());
            };
            c = main;
            hedge = Some(h);
        }
        let Some(tk) = self.ticks.get(&c.token).cloned() else { return skip(self, "no price for the strike".into()) };
        let (bid, ask) = (tk.bids[0].price, tk.asks[0].price);
        if bid <= 0.0 || ask <= 0.0 || ask - bid > (ask * 0.01).max(0.5) {
            return skip(self, format!("spread too wide ({bid:.2} / {ask:.2})"));
        }
        let dir = if s.buy_call { 1.0 } else { -1.0 };
        let (target, target_why) = self.bot.target_pts();
        // stop: the signal's invalidation, tightened to just beyond the nearest confirmed level
        let mut stop = s.invalid;
        let mut stop_why = format!("signal invalid at {:.0}", s.invalid);
        let (sup, res) = crate::flow::best(self, now_ms / 1000);
        if let Some(r) = if s.buy_call { sup } else { res } {
            let (yes, _) = r.score();
            let lvl = r.level - dir * pts(8.0);
            let dist = (self.spot - lvl) * dir;
            if yes >= 2 && dist >= pts(10.0) && (lvl - stop) * dir > 0.0 {
                stop = lvl;
                stop_why = format!("just beyond the {} at {:.0} ({}/{} order-flow checks)", if s.buy_call { "support" } else { "resistance" }, r.level, yes, r.score().1);
            }
        }
        let risk = (self.spot - stop) * dir;
        if risk < pts(5.0) {
            return skip(self, "price is already at the stop".into());
        }
        if risk > target * 1.2 {
            return skip(self, format!("stop {risk:.0} pts away vs target {target:.0} — not worth it"));
        }
        let short = hedge.is_some();
        // ₹ lost per lot if the premium stop is hit
        let delta_ = s.delta.abs().max(0.2);
        let prem_stop = if short { bid * 1.40 } else { (ask - delta_ * risk * 1.3).max(ask * 0.70) };
        let mut per_unit = if short { prem_stop - bid } else { ask - prem_stop };
        if let (true, Some(h)) = (short, &hedge) {
            // a hedged sell can't lose more than the strike width minus the credit
            let width = (h.strike - c.strike).abs();
            let h_ask = self.ticks.get(&h.token).map(|t| t.asks[0].price).unwrap_or(0.0);
            per_unit = per_unit.min((width - (bid - h_ask)).max(0.0));
        }
        let (lots, size_why) = if self.bot.dynamic {
            let streak = self.bot.trades.iter().rev().filter(|t| t.state == State::Closed && t.entry_px > 0.0).take_while(|t| t.pnl < 0.0).count() as u32;
            let max = self.bot.max_lots.min(self.max_lots());
            size_lots_by(self.bot.by_score, s.score, self.bot.min_score, per_unit * c.lot as f64, self.bot.risk_per_trade, self.bot.loss_limit + self.bot_pnl(), streak, self.bot.min_lots, max)
        } else {
            (self.bot.lots, format!("fixed {} lots (BOT_SIZING=fixed)", self.bot.lots))
        };
        let qty = lots * c.lot;
        let r = OrderReq { symbol: c.symbol.clone(), token: c.token, lot: c.lot, is_buy: !short, qty, market: true, price: 0.0, hedged: short };
        if let Err(e) = self.check(&r) {
            return skip(self, e);
        }
        let need = if short { per_unit * qty as f64 * 1.1 } else { ask * qty as f64 };
        if let Some(e) = self.capital_check(need, false) {
            return skip(self, e);
        }
        let mut orders = vec![r];
        if let Some(h) = &hedge {
            // hedge first (margin benefit), then the sell
            orders.insert(0, OrderReq { symbol: h.symbol.clone(), token: h.token, lot: h.lot, is_buy: true, qty, market: true, price: 0.0, hedged: false });
        }
        let baseline = self.pos_qty(&c.symbol);
        let (val0, cnt0) = self.side_totals(&c.symbol, !short);
        let (hval0, hcnt0) = hedge.as_ref().map(|h| self.side_totals(&h.symbol, true)).unwrap_or((0.0, 0));
        let id = self.bot.trades.len() as u32 + 1;
        self.bot.trades.push(BotTrade {
            id,
            signal_at: s.at,
            signal: format!("{} {} score {}", s.side(), s.names(), s.score),
            symbol: c.symbol.clone(),
            token: c.token,
            lot: c.lot,
            buy_call: s.buy_call,
            want: qty,
            qty: 0,
            baseline,
            sent_at: now_ms,
            entry_px: 0.0,
            entry_spot: self.spot,
            stop_spot: stop,
            target_spot: self.spot + dir * target,
            premium_stop: prem_stop,
            peak: 0.0,
            state: State::Entering,
            reason: String::new(),
            exit_px: 0.0,
            closed_at: 0,
            pnl: 0.0,
            plan: format!("target {target:.0} pts: {target_why} · stop {risk:.0} pts: {stop_why} · size: {size_why}"),
            short,
            hedge_symbol: hedge.as_ref().map(|h| h.symbol.clone()).unwrap_or_default(),
            hedge_token: hedge.as_ref().map(|h| h.token).unwrap_or(0),
            hedge_entry: 0.0,
            hedge_exit: 0.0,
            val0,
            cnt0,
            hval0,
            hcnt0,
        });
        self.submit(orders);
        self.bot.note = format!("#{id} {} {lots} lots {} — {}", if short { "SELL (hedged)" } else { "BUY" }, c.symbol, s.names());
        self.bot_track(now_ms);
        if let Some(t) = self.bot.trades.last() {
            if t.state == State::Closed {
                self.bot.note = format!("#{id} not filled: {}", self.status);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signals::{Signal, Strategy};
    use crate::{kite, Level, Tick};

    fn app() -> App {
        let (expiry, contracts, _) = kite::demo_chain();
        let mut app = App::new("DEMO", expiry, contracts, 25_960.0);
        app.bot.atr5 = Some(200.0); // target 36 pts
        app.bot.on = true;
        app.bot.dynamic = false; // these tests are about ownership; sizing has its own test
        app.bot.lots = 10;
        price(&mut app, 25_960.0);
        app
    }

    #[test]
    fn on_mode_buys_in_the_morning_and_sells_hedged_after_the_cutoff() {
        let half_past_twelve = T0 + 90 * 60_000; // T0 = 11:00 IST
        // ON (mixed): 11:00 → BUY, 12:30 → hedged SELL
        for (at, short) in [(T0, false), (half_past_twelve, true)] {
            let mut app = self::app();
            app.mode = "REPLAY".into();
            (app.bot.mixed, app.bot.buy_until) = (true, 12 * 60);
            app.sig.log.insert(0, signal(&app, at, true));
            app.bot_tick(at + 1000);
            let t = &app.bot.trades[0];
            assert_eq!(t.short, short, "{} · {}", app.bot.note, t.symbol);
            if short {
                assert!(!t.hedge_symbol.is_empty() && t.symbol.ends_with("PE"), "bullish after 12 → sell a hedged PUT spread: {} / {}", t.symbol, t.hedge_symbol);
            }
        }
        // buy-only (BOT_MIXED=0): nothing new after the cutoff
        let mut app = self::app();
        app.mode = "REPLAY".into();
        (app.bot.mixed, app.bot.buy_until) = (false, 12 * 60);
        app.sig.log.insert(0, signal(&app, half_past_twelve, true));
        app.bot_tick(half_past_twelve + 1000);
        assert!(app.bot.trades.is_empty() && app.bot.note.contains("buys only until 12:00"), "{}", app.bot.note);
        // SELL-ONLY sells in the morning too
        let mut app = self::app();
        app.mode = "REPLAY".into();
        app.bot.sell_only = true;
        app.sig.log.insert(0, signal(&app, T0, false));
        app.bot_tick(T0 + 1000);
        assert!(app.bot.trades[0].short && app.bot.trades[0].symbol.ends_with("CE"), "bearish → sell a call spread");
    }

    #[test]
    fn dynamic_size_follows_score_and_is_explained() {
        let mut app = app();
        app.bot.dynamic = true;
        app.bot.by_score = true;
        let (t0, mut s) = (T0, signal(&app, T0, true));
        s.score = 100;
        app.sig.log.insert(0, s);
        app.bot_tick(t0 + 1000);
        let big = app.bot.trades[0].clone();
        assert!(big.plan.contains("size:"), "{}", big.plan);
        let lots = big.want / big.lot;
        assert!((app.bot.min_lots..=app.bot.max_lots).contains(&lots), "{lots} lots · {}", big.plan);
        let mut app2 = self::app();
        app2.bot.dynamic = true;
        app2.bot.by_score = true;
        let mut s2 = signal(&app2, T0, true);
        s2.score = 60;
        app2.sig.log.insert(0, s2);
        app2.bot_tick(T0 + 1000);
        let small = app2.bot.trades[0].want / app2.bot.trades[0].lot;
        assert!(small < lots, "score 60 → {small} lots, score 100 → {lots} lots");
    }

    /// Smooth option prices around `spot` (Δ ≈ 0.5 at the money).
    fn price(app: &mut App, spot: f64) {
        app.spot = spot;
        let cs: Vec<_> = app.rows.iter().flat_map(|r| [r.ce.clone(), r.pe.clone()]).flatten().collect();
        for c in cs {
            let dist = (c.strike - spot) * if c.is_call { 1.0 } else { -1.0 };
            let p = ((-dist).max(0.0) + 120.0 * (-dist.max(0.0) / 160.0).exp()).max(0.5);
            let lvl = |price: f64| [Level { price, qty: 50_000, orders: 10 }; 5];
            app.ticks.insert(c.token, Tick { token: c.token, ltp: p, bids: lvl(p - 0.05), asks: lvl(p + 0.05), ..Default::default() });
        }
    }

    fn signal(app: &App, at: i64, buy_call: bool) -> Signal {
        let (c, p, d) = app.pick_strike(buy_call).unwrap();
        Signal {
            at,
            strategy: Strategy::Flow,
            buy_call,
            spot: app.spot,
            contract: Some(c),
            premium: p,
            delta: d,
            invalid: app.spot - if buy_call { 20.0 } else { -20.0 },
            target: app.spot + if buy_call { 40.0 } else { -40.0 },
            score: 70,
            reasons: vec![],
            also: vec![],
        }
    }

    // 11:00 IST on 11 Dec 2026, in ms
    const T0: i64 = 1_796_967_000_000;

    #[test]
    fn takes_a_signal_books_the_target_and_never_retakes_it() {
        let mut app = app();
        let t0 = T0;
        let s = signal(&app, t0, true);
        let sym = s.contract.clone().unwrap().symbol;
        app.sig.log.insert(0, s);
        app.bot_tick(t0 + 1000);
        let t = app.bot.trades[0].clone();
        assert_eq!((t.state, t.qty), (State::Open, 10 * 65), "{}", app.bot.note);
        assert_eq!(app.bot.qty_of(&sym), 650);
        // you buy 2 more lots yourself (after a small rise, so it isn't averaging down):
        // the bot still owns only its 10
        price(&mut app, 25_970.0);
        let c = app.contract_by_symbol(&sym).unwrap();
        app.submit(vec![OrderReq { symbol: sym.clone(), token: c.token, lot: 65, is_buy: true, qty: 130, market: true, price: 0.0, hedged: false }]);
        app.bot_tick(t0 + 2000);
        assert_eq!((app.bot.qty_of(&sym), app.pos_qty(&sym)), (650, 780), "{}", app.status);
        // index runs +40 → target (36) booked: the bot sells ITS 650, your 130 stay
        price(&mut app, 26_000.0);
        app.bot_tick(t0 + 60_000);
        let t = app.bot.trades[0].clone();
        assert_eq!(t.state, State::Closed, "{}", app.bot.note);
        assert!(t.reason.contains("target") && t.pnl > 0.0, "{} {}", t.reason, t.pnl);
        assert_eq!(app.pos_qty(&sym), 130);
        // same signal again → ignored
        app.bot_tick(t0 + 61_000);
        assert_eq!(app.bot.trades.len(), 1);
    }

    #[test]
    fn what_you_close_stays_closed() {
        let mut app = app();
        let t0 = T0;
        let s = signal(&app, t0, false);
        let sym = s.contract.clone().unwrap().symbol;
        app.sig.log.insert(0, s);
        app.bot_tick(t0 + 1000);
        assert_eq!(app.bot.qty_of(&sym), 650);
        // you exit it all (X)
        app.ask_exit_all();
        app.trade_key(ratatui::crossterm::event::KeyCode::Char('y'));
        app.bot_tick(t0 + 2000);
        let t = &app.bot.trades[0];
        assert_eq!((t.state, t.reason.as_str()), (State::Closed, "closed by you"));
        app.bot_tick(t0 + 3000);
        assert_eq!(app.bot.trades.len(), 1);
    }

    #[test]
    fn stop_and_off_switch() {
        let mut app = app();
        let s = signal(&app, T0, true);
        app.sig.log.insert(0, s);
        app.bot_tick(T0 + 1000);
        // OFF: nothing is closed even through the stop
        app.bot.on = false;
        price(&mut app, 25_930.0);
        app.bot_tick(T0 + 5000);
        assert_eq!(app.bot.trades[0].state, State::Open);
        // ON again: the stop (25940) is hit → out
        app.bot.on = true;
        app.bot_tick(T0 + 6000);
        let t = &app.bot.trades[0];
        assert_eq!(t.state, State::Closed);
        assert!(t.reason.contains("stop") && t.pnl < 0.0, "{} {}", t.reason, t.pnl);
    }

    #[test]
    fn low_scores_and_late_signals_are_skipped() {
        let mut app = app();
        let mut s = signal(&app, T0, true);
        s.score = 40;
        app.sig.log.insert(0, s);
        app.bot_tick(T0 + 1000);
        assert!(app.bot.trades.is_empty() && app.bot.note.contains("score"));
        let s = signal(&app, T0 + 5000, true);
        app.sig.log.insert(0, s);
        app.bot_tick(T0 + 5000 + MAX_AGE_MS + 1);
        assert!(app.bot.trades.is_empty());
    }
}

#[cfg(test)]
mod size_tests {
    use super::size_lots;

    #[test]
    fn stronger_signals_take_more_risk_exponentially() {
        // ₹1,000 lost per lot at the stop, ₹10,000 budget, plenty of loss room
        let at = |score| size_lots(score, 60, 1_000.0, 10_000.0, 1e9, 0, 2, 20).0;
        assert_eq!(at(60), 2); // 25% → 2.5 → 2
        assert!(at(70) <= at(80) && at(80) <= at(90) && at(90) <= at(100));
        assert_eq!(at(100), 10); // full budget
        // the jump 90 → 100 is bigger than 60 → 70 (exponential, not linear)
        assert!(at(100) - at(90) > at(70) - at(60));
    }

    #[test]
    fn losses_and_limits_shrink_the_size() {
        assert_eq!(size_lots(100, 60, 1_000.0, 10_000.0, 1e9, 2, 2, 20).0, 5, "halved after 2 losses");
        assert_eq!(size_lots(100, 60, 1_000.0, 10_000.0, 3_000.0, 0, 2, 20).0, 3, "daily loss room left");
        assert_eq!(size_lots(100, 60, 100.0, 10_000.0, 1e9, 0, 2, 20).0, 20, "never above max");
        assert_eq!(size_lots(60, 60, 50_000.0, 10_000.0, 1e9, 0, 2, 20).0, 2, "never below min");
    }
}

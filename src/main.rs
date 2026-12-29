//! NIFTY options terminal — live option chain, OI, max pain and 5-level order book.
//!
//! Only 3 files:
//!   main.rs  ← you are here: the data types, the app state, the quant maths, the key loop
//!   kite.rs  ← talks to Zerodha (REST + WebSocket) or runs a fake demo market
//!   ui.rs    ← draws the screen with `ratatui`
//!
//! Run:   cargo run --release -- tour     (guided tour on a fake market — start here!)
//!        cargo run --release -- demo     (fake market, no API key needed)
//!        cargo run --release -- login    (once a day, with a Kite Connect API key)
//!        cargo run --release             (live market)

mod ai;
mod backtest;
mod book;
mod bot;
mod buildup;
mod expiry;
mod glance;
mod home;
mod indicators;
mod volview;
mod vwapview;
mod studies;
mod profile;
mod cycle;
mod dash;
mod orb;
mod emaview;
mod optbase;
mod payoff;
mod fetch;
mod flow;
mod gui;
mod levels;
mod pnl;
mod style;
mod replay;
mod review;
mod kite;
mod playbook;
mod signals;
mod snapshot;
mod unified;
mod sim;
mod trade;
mod ui;
mod zones;

use anyhow::Result;
use ratatui::crossterm::event::{self, Event as KeyEvent, KeyCode, KeyEventKind, KeyModifiers};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    time::Duration,
};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

/// How many strikes to load above and below the at-the-money strike.
const STRIKES_EACH_SIDE: usize = 40;
/// Strike ranges (around ATM) that `m` cycles through for max pain, PCR and OI walls.
/// 0 = every loaded strike. Far-OTM OI rarely matters for this week's expiry, so default is ±10.
pub const MP_RANGES: [usize; 4] = [5, 10, 20, 0];
/// Price step of one ladder row that `z` cycles through (₹).
pub const LADDER_STEPS: [f64; 5] = [0.05, 0.10, 0.25, 0.50, 1.00];
/// Ladder re-centres when LTP gets this many rows from the centre.
const LADDER_HALF: f64 = 9.0;
/// A ladder price not seen in the top 5 for this long is shown dim ("stale memory").
pub const LADDER_STALE_SECS: i64 = 20;

/// Daily ATM IV snapshots (taken after 15:20) are kept here.
const IV_LOG_FILE: &str = "iv_history.json";

/// Futures view: candle sizes in minutes that `t` cycles through.
pub const FUT_TFS: [i64; 4] = [1, 3, 5, 15];
/// Volume-at-price bucket size (NIFTY points).
pub fn profile_step() -> f64 {
    match idx().name {
        "SENSEX" => 25.0,
        "BANKNIFTY" => 20.0,
        _ => 10.0,
    }
}
/// Resting-size (order book memory) bucket size for the future (NIFTY points).
pub fn wall_step() -> f64 {
    match idx().name {
        "SENSEX" => 20.0,
        "BANKNIFTY" => 10.0,
        _ => 5.0,
    }
}

/// One candle of the NIFTY future. `buy` / `sell` = volume traded at the ask / at the bid
/// (estimated from ticks). For candles loaded from history the split is unknown (both 0).
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Bar {
    pub t: i64, // candle start, unix seconds
    pub o: f64,
    pub h: f64,
    pub l: f64,
    pub c: f64,
    pub vol: u64,
    pub buy: u64,
    pub sell: u64,
}

/// Screen layouts that `v` cycles through.
#[derive(Clone, Copy, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub enum View {
    Full,    // everything
    Minimal, // OI chain + range PCR/max pain + S/R + ladder + small chart
    Book,    // big ladder + liquidity + positions, for executing
    Futures, // NIFTY future candles + buy/sell volume + volume-at-price + resting size
    Glance,  // one-screen dashboard: direction, summary, level map, key numbers
    Volume,  // futures + option volume per minute, VWAP, readings
    Vwap,    // future vs VWAP + bands on 1/3/5/15/30m, options vs their own VWAP, backtest
    Profile, // volume at price: POC / value area / HVN / LVN, yesterday's levels, option profiles
    Cycle,   // 15-min time cycles (CYCLE_LEN from CYCLE_ANCHOR): breaks of the previous cycle's high / low
    Dash,    // everything on one screen: every level, the simple reads with their backtest, the verdict
    Orb,     // opening range + yesterday's high / low breakouts: the 3 backtested setups, live
    Ema,     // only the EMAs: price vs 9…200 on 1/3/5/15 min + daily, short- and long-term trend
}
impl View {
    fn next(self) -> Self {
        match self {
            View::Full => View::Minimal,
            View::Minimal => View::Book,
            View::Book => View::Futures,
            View::Futures => View::Volume,
            View::Volume => View::Vwap,
            View::Vwap => View::Profile,
            View::Profile => View::Cycle,
            View::Cycle => View::Dash,
            View::Dash => View::Orb,
            View::Orb => View::Ema,
            View::Ema => View::Glance,
            View::Glance => View::Full,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            View::Full => "FULL",
            View::Minimal => "MINIMAL",
            View::Book => "BOOK",
            View::Futures => "FUTURES",
            View::Glance => "GLANCE",
            View::Volume => "VOLUME",
            View::Vwap => "VWAP",
            View::Profile => "PROFILE",
            View::Cycle => "CYCLE",
            View::Dash => "DASH",
            View::Orb => "ORB",
            View::Ema => "EMA",
        }
    }
}

/// What the ladder remembers about one price of one option.
#[derive(Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct LadderCell {
    pub qty: u32,     // last qty seen at this price
    pub is_bid: bool, // which side it was on
    pub seen: i64,    // unix secs when it was last in the top 5
    pub added: u32,   // total qty ADDED at this price while we watched (build-up)
}
/// Risk-free rate used in Black-Scholes (≈ Indian T-bill yield). Change if rates move.
pub const RISK_FREE: f64 = 0.065;
/// Which index this terminal is for. Chosen once at start: `sensex` on the command line
/// (`nifty-terminal sensex`, `… demo sensex`) or INDEX=sensex in the environment. Run two
/// terminals side by side for both.
pub struct Index {
    pub name: &'static str,
    pub fo: &'static str,         // derivatives exchange: NFO (NSE) or BFO (BSE)
    pub spot_quote: &'static str, // for /quote/ltp (URL-encoded)
    pub spot_key: &'static str,   // key in the reply
    pub spot_token: u32,          // index token on the WebSocket
    pub step: f64,                // strike gap
    pub lot: u32,                 // demo lot (live lots come from Kite's instrument list)
    pub freeze: u32,              // max qty per order before it must be sliced
    pub max_lots: u32,            // default lots ceiling per order (MAX_LOTS_PER_ORDER overrides)
    pub demo_spot: f64,
    /// Point thresholds (spike size, buffers, bucket sizes…) are written for NIFTY;
    /// SENSEX moves ~3.3× as many points, so they are multiplied by this.
    pub scale: f64,
}
pub const NIFTY: Index = Index {
    name: "NIFTY",
    fo: "NFO",
    spot_quote: "NSE:NIFTY%2050",
    spot_key: "NSE:NIFTY 50",
    spot_token: 256_265,
    step: 50.0,
    lot: 65,
    freeze: 1_755,
    max_lots: 1_000,
    demo_spot: 25_960.0,
    scale: 1.0,
};
pub const SENSEX: Index = Index {
    name: "SENSEX",
    fo: "BFO",
    spot_quote: "BSE:SENSEX",
    spot_key: "BSE:SENSEX",
    spot_token: 265,
    step: 100.0,
    lot: 20,
    freeze: 1_000,
    max_lots: 2_500,
    demo_spot: 85_120.0,
    scale: 3.3,
};
/// Bank Nifty: monthly expiry only (last Tuesday), ~2.5× NIFTY's points. Tracked mainly for
/// confluence (banks are the heaviest sector in NIFTY), but it is a full index like the others.
pub const BANKNIFTY: Index = Index {
    name: "BANKNIFTY",
    fo: "NFO",
    spot_quote: "NSE:NIFTY%20BANK",
    spot_key: "NSE:NIFTY BANK",
    spot_token: 260_105,
    step: 100.0,
    lot: 30,
    freeze: 600, // exchange limit 601 → 20 whole lots
    max_lots: 1_000,
    demo_spot: 64_400.0,
    scale: 2.5,
};
/// Every index the terminal knows, in `I` order.
pub const ALL_INDICES: [&Index; 3] = [&NIFTY, &BANKNIFTY, &SENSEX];
/// `sensex` / `banknifty` (or `bank`) on the command line, or INDEX=…, picks the start index.
pub fn index_from_args(args: &[String]) -> &'static Index {
    let env = std::env::var("INDEX").unwrap_or_default().to_lowercase();
    let has = |w: &str| args.iter().any(|a| a == w) || env == w;
    if has("banknifty") || has("bank") {
        &BANKNIFTY
    } else if has("sensex") {
        &SENSEX
    } else {
        &NIFTY
    }
}
/// Does this trading symbol belong to the current index? ("NIFTY…" is not "BANKNIFTY…")
pub fn own_symbol(sym: &str) -> bool {
    sym.starts_with(idx().name)
}
// Both indices can run in ONE terminal (`I` switches), so "which index am I working for?"
// is carried along instead of being one global:
//   • feed tasks (WebSocket, orders, demo) are spawned with a task-local index (`spawn_ix`),
//   • the UI thread sets a thread-local index before it handles one index's events / keys / draw.
// ── clock ──  Everything asks `now()` for the time. Normally that is the real clock; in a
// replay it is a virtual clock on the replayed day that can run faster, slower or pause.
static CLOCK: std::sync::Mutex<Option<(i64, std::time::Instant, f64)>> = std::sync::Mutex::new(None);

pub fn now() -> chrono::DateTime<crate::home::Ist> {
    match *CLOCK.lock().unwrap() {
        None => chrono::Utc::now().with_timezone(&home::Ist),
        Some((virt_ms, at, speed)) => {
            let ms = virt_ms + (at.elapsed().as_secs_f64() * 1000.0 * speed) as i64;
            chrono::DateTime::from_timestamp_millis(ms).unwrap_or_default().with_timezone(&crate::home::Ist)
        }
    }
}

/// Start (or re-anchor) the virtual clock at `virt_ms`, running `speed`× real time (0 = paused).
pub fn set_clock(virt_ms: i64, speed: f64) {
    *CLOCK.lock().unwrap() = Some((virt_ms, std::time::Instant::now(), speed));
}

/// Speed of the virtual clock, or None on the real clock.
pub fn clock_speed() -> Option<f64> {
    CLOCK.lock().unwrap().map(|c| c.2)
}

tokio::task_local! {
    pub static TASK_IX: &'static Index;
}
thread_local! {
    static THREAD_IX: std::cell::Cell<Option<&'static Index>> = const { std::cell::Cell::new(None) };
}
/// The index the current code is working for (NIFTY unless told otherwise).
pub fn idx() -> &'static Index {
    TASK_IX.try_with(|i| *i).ok().or_else(|| THREAD_IX.with(|c| c.get())).unwrap_or(&NIFTY)
}
pub fn set_thread_index(ix: &'static Index) {
    THREAD_IX.with(|c| c.set(Some(ix)));
}
/// `tokio::spawn` that keeps the current index for the new task.
pub fn spawn_ix<F>(f: F)
where
    F: std::future::Future + Send + 'static,
    F::Output: Send + 'static,
{
    tokio::spawn(TASK_IX.scope(idx(), f));
}
/// A NIFTY-sized number of points, scaled for the current index.
pub fn pts(x: f64) -> f64 {
    x * idx().scale
}
/// "levels.json" for NIFTY, "levels_sensex.json" for SENSEX: each index keeps its own files.
pub fn index_file(base: &str) -> String {
    match idx().name {
        "NIFTY" => base.to_string(),
        other => match base.rsplit_once('.') {
            Some((stem, ext)) => format!("{stem}_{}.{ext}", other.to_lowercase()),
            None => format!("{base}_{}", other.to_lowercase()),
        },
    }
}

/// Your support/resistance levels are saved here (the future bot will read the same file).
/// Demo/tour levels go to a separate file so practice never mixes with your real levels.
fn levels_file(mode: &str) -> String {
    index_file(if mode == "LIVE" { "levels.json" } else { "levels_demo.json" })
}
/// NIFTY within this many points of a level → "near" warning (× scale for SENSEX).
pub const NEAR_POINTS: f64 = 20.0;
/// Store one NIFTY price every this many seconds for the chart.
pub const SAMPLE_SECS: i64 = 2;
/// Keep about 6.5 hours (a full session) of samples.
const MAX_SAMPLES: usize = (6.5 * 3600.0) as usize / SAMPLE_SECS as usize;
/// Chart windows that `t` cycles through: (label, seconds). 0 = everything recorded.
pub const CHART_WINDOWS: [(&str, i64); 4] = [("15m", 15 * 60), ("1h", 3600), ("3h", 3 * 3600), ("day", 0)];

// ───────────────────────────── data types ─────────────────────────────

/// One price level of the order book.
#[derive(Clone, Copy, Default, Debug)]
pub struct Level {
    pub price: f64,
    pub qty: u32,
    pub orders: u16,
}

/// Latest market snapshot for one option.
#[derive(Clone, Default, Debug)]
pub struct Tick {
    pub token: u32,
    pub ltp: f64,
    pub close: f64,    // yesterday's close
    pub high: f64,     // today's high / low from the exchange (0 = not sent, e.g. demo)
    pub low: f64,
    pub volume: u32,
    pub oi: u32,       // open interest
    pub avg: f64,      // average traded price today = the exchange's VWAP (0 = not sent)
    pub buy_qty: u32,  // total quantity waiting to BUY (whole book, not just top 5)
    pub sell_qty: u32, // total quantity waiting to SELL
    pub bids: [Level; 5],
    pub asks: [Level; 5],
}

/// A tradable option contract.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Contract {
    pub token: u32,
    pub symbol: String,
    pub strike: f64,
    pub is_call: bool,
    pub lot: u32,
}

/// One of your open orders (read-only view).
#[derive(Clone, Debug)]
pub struct MyOrder {
    pub symbol: String,
    pub is_buy: bool,
    pub qty: u32,
    pub pending: u32,
    pub price: f64,
    pub trigger: f64,
    pub status: String,
}

/// Everything the feeds can tell the UI. Feeds send these through a channel.
pub enum Event {
    Tick(Tick),
    Spot(f64, Option<f64>), // NIFTY last price, previous close
    Orders(Vec<MyOrder>),
    Positions(Vec<trade::Position>), // live only (demo keeps paper positions itself)
    FutBars(Vec<Bar>),               // today's 1-minute future candles from history
    PrevVwap(f64),                   // the future's VWAP on the last session before today (Kite history)
    Index(u32, f64),                 // another index's value (India VIX)
    Funds(f64),                      // available funds (live)
    Margin(String, f64),             // Kite's required capital for a ticket (key, ₹)
    VixHistory(Vec<f64>),            // one year of daily India VIX closes
    /// NIFTY 1-minute candles of the last sessions (live warm-up for the indicators).
    SpotBars(Vec<Bar>),
    /// Earlier sessions for the EMA view.
    EmaHist(std::sync::Arc<emaview::Hist>),
    /// Late start: today's minute candles of one option / the future (token, candles).
    OptHist(u32, Vec<volview::HistCandle>),
    /// Live feed state: None = data flowing, Some(unix s) = down since then (reconnecting).
    Feed(Option<i64>),
    /// The feed is back after this many seconds: history for the gap is on its way.
    FeedGap(i64),
    /// An option's lowest price over the previous 4 sessions (for WL = 5-session low with today).
    WeekLow(u32, f64),
    Status(String),
}

/// A support or resistance level that YOU type in while the market is live.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum SrKind {
    Support,
    Resistance,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct SrLevel {
    pub price: f64,
    pub kind: SrKind,
    /// Optional timeframe tag typed before the price: "W" weekly, "D" daily, "H" hourly,
    /// "M" monthly, "DH" / "DL" day high / day low. Empty = a plain level. (`default` lets
    /// old levels.json files without a tag still load.)
    #[serde(default)]
    pub tag: String,
}

impl SrLevel {
    /// Long name of the tag, for alerts: "W" → "weekly", "WH" → "weekly + hourly".
    pub fn tag_name(&self) -> String {
        match self.tag.as_str() {
            "DH" => "day high".into(),
            "DL" => "day low".into(),
            t => t
                .chars()
                .map(|c| match c {
                    'M' => "monthly",
                    'W' => "weekly",
                    'D' => "daily",
                    'H' => "hourly",
                    _ => "?",
                })
                .collect::<Vec<_>>()
                .join(" + "),
        }
    }
    /// Has a daily-or-bigger timeframe (or is the day high / low).
    pub fn higher_tf(&self) -> bool {
        self.tag == "DH" || self.tag == "DL" || self.tag.contains(['M', 'W', 'D'])
    }
    /// Short label: "WS 25800", "DH 26100"; plain levels → "S 25800".
    pub fn label(&self) -> String {
        let sr = if self.kind == SrKind::Support { "S" } else { "R" };
        match self.tag.as_str() {
            "" => format!("{sr} {:.0}", self.price),
            "DH" | "DL" => format!("{} {:.0}", self.tag, self.price), // already says high / low
            t => format!("{t}{sr} {:.0}", self.price),
        }
    }
}

/// "W 26100", "hw26100", "WHS 25900", "DL 25850.5", "25900" → (tag, price).
/// Letters before the number are the tag:
///   • exactly DH / DL      → day high / day low
///   • otherwise timeframes → any of M W D H, stored biggest-first ("hw" → "WH");
///     a trailing S or R is allowed and ignored (the s / r key already says which).
///     So daily + hourly is typed "HD" or "DHS" (plain "DH" means day high).
pub fn parse_level(text: &str) -> Option<(String, f64)> {
    let text = text.trim();
    let split = text.find(|c: char| c.is_ascii_digit() || c == '.').unwrap_or(text.len());
    let raw: String = text[..split].chars().filter(|c| c.is_ascii_alphabetic()).collect::<String>().to_uppercase();
    let price: f64 = text[split..].trim().parse().ok()?;
    if price <= 0.0 {
        return None;
    }
    if raw == "DH" || raw == "DL" {
        return Some((raw, price));
    }
    let raw = raw.strip_suffix(['S', 'R']).unwrap_or(&raw);
    if raw.chars().any(|c| !"MWDH".contains(c)) {
        return None;
    }
    let tag: String = "MWDH".chars().filter(|c| raw.contains(*c)).collect();
    Some((tag, price))
}

/// One line of the option chain: a strike with its call and put.
pub struct Row {
    pub strike: f64,
    pub ce: Option<Contract>,
    pub pe: Option<Contract>,
}

// ───────────────────────────── app state ─────────────────────────────

pub struct App {
    pub mode: &'static str,
    pub expiry: String,
    pub spot: f64,
    pub spot_close: f64,
    pub rows: Vec<Row>,
    pub ticks: HashMap<u32, Tick>,
    pub orders: Vec<MyOrder>,
    pub status: String,
    pub sel: usize,      // selected row in the chain
    pub sel_call: bool,  // CE (true) or PE (false)
    pub lots: u32,       // lot size for the "what if I hit market" calculator
    pub greeks_view: bool, // `g` cycles the chain: OI → Greeks → day range → OI
    pub range_view: bool,
    /// OI of each contract at the first tick of the day → used for "OI change".
    pub oi_open: HashMap<u32, u32>,
    /// Each option's own low / tests today (optbase.rs) and yesterday's lows by symbol.
    pub opt_lv: HashMap<u32, optbase::OptLv>,
    pub opt_prev: HashMap<String, (f64, f64)>,
    /// Each option's low over the previous 4 sessions (Kite daily candles) → WL with today's low.
    pub opt_week: HashMap<u32, f64>,
    opt_lv_saved: i64,
    /// The other index's state when both are loaded (I): for the bounce check.
    /// The other loaded indices (BANKNIFTY, SENSEX…): are they at support / resistance too?
    pub peers: Vec<optbase::Peer>,
    /// P: strategy & payoff screen (which strategy, 0–3).
    pub payoff_popup: Option<u8>,
    /// Payoff screen: short strikes this many strikes from ATM, hedges this many beyond.
    pub pay_dist: usize,
    pub pay_wing: usize,
    /// Where `oi_open` is saved, so restarting the app keeps the morning baseline (None in demo).
    oi_file: Option<String>,
    /// Your S/R levels (saved to levels.json on every change).
    pub levels: Vec<SrLevel>,
    /// While typing a new level: which kind, and the digits typed so far.
    pub input: Option<(SrKind, String)>,
    /// Last level-cross alert, e.g. "11:02:31 NIFTY broke support 25800 ↓".
    pub alert: Option<String>,
    /// NIFTY price history for the chart: (unix seconds, price). Oldest first.
    pub spot_hist: VecDeque<(i64, f64)>,
    /// NIFTY 1-minute candles (previous session + today) for the chart indicators.
    pub spot_bars: Vec<Bar>,
    /// Closes of the sessions before today for the EMA view (Kite, 45 days; None until loaded).
    pub ema_hist: Option<std::sync::Arc<emaview::Hist>>,
    /// Index into CHART_WINDOWS.
    pub chart_window: usize,
    /// GLANCE / VOLUME time window (index into glance::WINDOWS), `t` in those views.
    pub glance_win: usize,
    /// Guided tour: which step is showing (None = no tour). See ui::TOUR.
    pub tour: Option<usize>,
    /// `?` toggles the help / legend popup.
    pub help: bool,
    /// Index into MP_RANGES: which strikes count for max pain / PCR / OI walls.
    pub mp_range: usize,
    /// Trading state (positions, order ticket, guards). Lives in trade.rs.
    pub trade: trade::Trade,
    pub view: View,
    /// Price-ladder memory: token → (price in paise → cell).
    pub ladder: HashMap<u32, HashMap<i64, LadderCell>>,
    /// 10-minute book memory: token → (price in paise → history). See book.rs.
    pub book_hist: HashMap<u32, HashMap<i64, book::Hist>>,
    /// Last cumulative volume per token (to know what traded between ticks).
    prev_vol: HashMap<u32, u32>,
    pub ladder_step: usize,
    /// (token, centre price) the ladder is fixed on. None → centre on LTP next frame.
    pub ladder_anchor: Option<(u32, f64)>,
    /// `L`: show the classic 5-level book instead of the ladder.
    pub book_classic: bool,
    /// Flash BUY CE / BUY PE suggestions (signals.rs).
    pub sig: signals::Signals,
    /// Per-strategy score bonus for signals being fired this update (signals.rs).
    sig_bonus: Vec<(signals::Strategy, bool, i32)>,
    /// What happened at levels on past days (`learn`), for paths and signal scores.
    pub playbook: playbook::Playbook,
    /// The last 90 one-minute snapshots (also appended to recordings/ on disk).
    pub minutes: VecDeque<playbook::Snap>,
    rec_minute: i64,
    /// VOLUME view: futures + option volume per minute.
    pub vol: volview::VolTrack,
    /// `w`: the possible-paths window.
    pub paths_popup: bool,
    /// `A`: Saarthi's advice, built when opened (reads reviews/ from disk).
    pub advice_popup: Option<Vec<(String, Vec<String>)>>,
    /// Write fills / signals to journal/ (real demo and live runs only).
    pub journal_on: bool,
    /// Backtest only: (call wall, put wall) of the day being replayed.
    pub bt_walls: Option<(Option<f64>, Option<f64>)>,
    /// Chain scroll position, kept between frames so the list doesn't jump.
    /// `Cell` lets ui.rs update it through `&App` (interior mutability). None = centre on selection.
    pub chain_offset: std::cell::Cell<Option<usize>>,
    /// Near-month NIFTY future (None if it couldn't be found).
    pub fut: Option<Contract>,
    /// 1-minute candles of the future, oldest first.
    pub fut_bars: Vec<Bar>,
    /// The future's final VWAP on the session before today (from Kite history; None in demo / replay).
    pub prev_vwap_fut: Option<f64>,
    /// Long-term levels (weekly / monthly / yearly / swing) for today, from daily candles.
    pub lt_levels: Vec<levels::LtLevel>,
    /// Futures book: (time, total buy qty ÷ total sell qty), last 15 minutes.
    pub depth_hist: VecDeque<(i64, f64)>,
    /// The order-flow details window (F).
    pub flow_popup: bool,
    /// Autobot Optimus (O): takes signals by itself.
    pub bot: bot::Bot,
    /// Previous future tick, to tell whether a trade hit the ask (buy) or the bid (sell).
    pub fut_prev: Option<Tick>,
    /// Future (unix s, price, OI) every 30 s, last 60 min: for the price + OI buildup reading.
    pub fut_oi_hist: VecDeque<(i64, f64, f64)>,
    /// Volume at price: bucket index → (bought, sold, unknown side) qty.
    pub fut_profile: BTreeMap<i64, (u64, u64, u64)>,
    /// Index into FUT_TFS.
    pub fut_tf: usize,
    /// VWAP view: candle size + each option's VWAP kept from ticks (demo / replay).
    pub vw: vwapview::VwapState,
    /// PROFILE view: composite toggle + each option's volume at price.
    pub pf: profile::ProfState,
    /// India VIX: token, live value and one year of daily closes (for IV percentile / rank).
    pub vix_token: Option<u32>,
    pub vix: f64,
    pub vix_hist: Vec<f64>,
    /// Our own record of the ATM IV near each day's close (date → IV), LIVE only.
    /// After ~20 trading days this gives an IV percentile of NIFTY ATM options themselves.
    pub atm_iv_log: BTreeMap<String, f64>,
    atm_iv_saved_at: i64,
    /// Snapshots (snapshot.rs): folder (Some in LIVE), last save, day the final one was taken,
    /// last futures candle that came from the snapshot (history fills gaps after it).
    pub snap_dir: Option<String>,
    snap_saved: i64,
    snap_final_day: String,
    snap_last_bar: i64,
    /// Last price-chart tick that came from the snapshot (the gap after it is back-filled).
    snap_last_spot: i64,
    /// Same for the signal engine's prices (unix ms) and the futures OI trend (unix s).
    snap_last_sig_ms: i64,
    snap_last_futoi: i64,
    /// The background write of the last snapshot (joined before the next sync write).
    snap_writer: Option<std::thread::JoinHandle<()>>,
    /// Last time prune_books ran.
    books_pruned: i64,
    /// Live feed down since (unix s), while reconnecting; last time any market data arrived.
    pub feed_down: Option<i64>,
    pub last_data: i64,
}

impl App {
    fn new(mode: &'static str, expiry: String, contracts: Vec<Contract>, spot: f64) -> Self {
        // Group contracts by strike → one Row per strike.
        let mut by_strike: Vec<Row> = Vec::new();
        for c in contracts {
            let row = match by_strike.iter_mut().find(|r| r.strike == c.strike) {
                Some(r) => r,
                None => {
                    by_strike.push(Row { strike: c.strike, ce: None, pe: None });
                    by_strike.last_mut().unwrap()
                }
            };
            if c.is_call { row.ce = Some(c) } else { row.pe = Some(c) }
        }
        by_strike.sort_by(|a, b| a.strike.total_cmp(&b.strike));

        let mut app = App {
            mode,
            expiry,
            spot,
            spot_close: spot,
            rows: by_strike,
            ticks: HashMap::new(),
            orders: Vec::new(),
            status: "starting…".into(),
            sel: 0,
            sel_call: false,
            lots: 10,
            greeks_view: false,
            range_view: false,
            oi_open: HashMap::new(),
            opt_lv: HashMap::new(),
            opt_prev: optbase::prev_lows(&crate::now().format("%Y-%m-%d").to_string()),
            opt_week: HashMap::new(),
            opt_lv_saved: 0,
            peers: Vec::new(),
            payoff_popup: None,
            pay_dist: 2,
            pay_wing: 4,
            oi_file: None,
            levels: std::fs::read_to_string(levels_file(mode))
                .ok()
                .and_then(|t| serde_json::from_str(&t).ok())
                .unwrap_or_default(),
            input: None,
            alert: None,
            spot_hist: VecDeque::new(),
            spot_bars: Vec::new(),
            ema_hist: None,
            chart_window: 0,
            glance_win: glance::DEFAULT_WIN,
            tour: None,
            help: false,
            mp_range: 1, // ±10 strikes
            trade: trade::Trade::new(mode),
            // Starting view: VIEW=minimal / book / full in .env (or the shell). `v` cycles later.
            view: match std::env::var("VIEW").unwrap_or_default().to_lowercase().as_str() {
                "minimal" => View::Minimal,
                "glance" => View::Glance,
                "volume" => View::Volume,
                "vwap" => View::Vwap,
                "profile" => View::Profile,
                "cycle" => View::Cycle,
                "dash" => View::Dash,
                "orb" => View::Orb,
                "ema" => View::Ema,
                "book" => View::Book,
                "futures" => View::Futures,
                _ => View::Full,
            },
            ladder: HashMap::new(),
            book_hist: HashMap::new(),
            prev_vol: HashMap::new(),
            ladder_step: 0,
            ladder_anchor: None,
            book_classic: false,
            chain_offset: std::cell::Cell::new(None),
            sig: signals::Signals::default(),
            sig_bonus: Vec::new(),
            playbook: playbook::Playbook::load(),
            minutes: VecDeque::new(),
            rec_minute: 0,
            vol: Default::default(),
            paths_popup: false,
            advice_popup: None,
            journal_on: false,
            bt_walls: None,
            fut: None,
            fut_bars: Vec::new(),
            prev_vwap_fut: None,
            lt_levels: levels::levels(&levels::load(), crate::now().date_naive()),
            depth_hist: VecDeque::new(),
            flow_popup: false,
            bot: bot::Bot::new(mode, crate::now().date_naive()),
            fut_prev: None,
            fut_oi_hist: VecDeque::new(),
            fut_profile: BTreeMap::new(),
            fut_tf: 0,
            vw: Default::default(),
            pf: Default::default(),
            vix_token: None,
            vix: 0.0,
            vix_hist: Vec::new(),
            atm_iv_log: if mode == "LIVE" {
                std::fs::read_to_string(index_file(IV_LOG_FILE)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
            } else {
                BTreeMap::new()
            },
            atm_iv_saved_at: 0,
            snap_dir: None,
            snap_saved: 0,
            snap_final_day: String::new(),
            snap_last_bar: 0,
            snap_last_spot: 0,
            snap_last_sig_ms: 0,
            snap_last_futoi: 0,
            snap_writer: None,
            books_pruned: 0,
            feed_down: None,
            last_data: 0,
        };
        if mode == "LIVE" {
            let path = index_file(&format!(".oi_open_{}.json", crate::now().format("%Y-%m-%d")));
            if let Ok(text) = std::fs::read_to_string(&path) {
                app.oi_open = serde_json::from_str(&text).unwrap_or_default();
            }
            app.oi_file = Some(path);
        }
        app.sel = app.atm_index();
        app
    }

    fn on_event(&mut self, ev: Event) {
        match ev {
            Event::Tick(t) if Some(t.token) == self.fut.as_ref().map(|f| f.token) => {
                self.last_data = crate::now().timestamp();
                self.on_fut_tick(&t, crate::now().timestamp());
                self.update_ladder(&t);
                self.ticks.insert(t.token, t);
            }
            Event::Index(token, value) => {
                if Some(token) == self.vix_token {
                    self.vix = value;
                }
            }
            Event::VixHistory(h) => self.vix_hist = h,
            Event::SpotBars(mut hist) => {
                // Resumed from a snapshot: the price chart has a hole while the app was down →
                // fill it with the one-minute closes (the tick-by-tick detail of the gap is gone).
                if self.snap_last_sig_ms > 0 {
                    let closes: Vec<(i64, f64)> = hist.iter().map(|b| ((b.t + 59) * 1000, b.c)).collect();
                    self.sig.fill_price_gap(self.snap_last_sig_ms, &closes);
                    self.snap_last_sig_ms = 0;
                }
                if self.snap_last_spot > 0 {
                    let live_from = self.spot_hist.iter().find(|x| x.0 > self.snap_last_spot).map(|x| x.0).unwrap_or(i64::MAX);
                    let gap: Vec<(i64, f64)> = hist.iter().map(|b| (b.t + 59, b.c)).filter(|x| x.0 > self.snap_last_spot && x.0 < live_from).collect();
                    if !gap.is_empty() {
                        self.spot_hist.extend(gap);
                        self.spot_hist.make_contiguous().sort_by_key(|x| x.0);
                        while self.spot_hist.len() > MAX_SAMPLES {
                            self.spot_hist.pop_front();
                        }
                    }
                    self.snap_last_spot = 0;
                }
                // keep what was built live; history fills every minute that's missing (before
                // the start, or while the feed was down), never the minute still forming
                let now = crate::now().timestamp();
                let have: std::collections::HashSet<i64> = self.spot_bars.iter().map(|b| b.t).collect();
                hist.retain(|b| !have.contains(&b.t) && b.t < now - now.rem_euclid(60));
                hist.append(&mut self.spot_bars);
                hist.sort_by_key(|b| b.t);
                self.spot_bars = hist;
            }
            Event::EmaHist(h) => self.ema_hist = Some(h),
            Event::OptHist(token, candles) => self.apply_opt_history(token, candles, crate::now().timestamp()),
            Event::Feed(down) => self.feed_down = down,
            Event::FeedGap(_) => {
                // the feed was down: mark where live data stopped, so the history that's on its
                // way fills exactly the hole (same as after a restart from a snapshot)
                self.snap_last_bar = self.fut_bars.last().map(|b| b.t).unwrap_or(0);
                self.snap_last_spot = self.spot_hist.back().map(|x| x.0).unwrap_or(0);
                self.snap_last_sig_ms = self.sig.last_price_ms();
                self.snap_last_futoi = self.fut_oi_hist.back().map(|x| x.0).unwrap_or(0);
            }
            Event::WeekLow(token, low) => {
                if low > 0.0 {
                    self.opt_week.insert(token, low);
                }
            }
            Event::PrevVwap(v) => self.prev_vwap_fut = (v > 0.0).then_some(v),
            Event::FutBars(mut history) => {
                // Only one IST day of candles: if the newest day here is later than what we hold
                // (history fetched before 09:15 holds the last session), start the day afresh.
                let day = |t: i64| (t + 19_800).div_euclid(86_400);
                let newest = history.iter().chain(self.fut_bars.iter()).map(|b| day(b.t)).max().unwrap_or(0);
                history.retain(|b| day(b.t) == newest);
                if self.fut_bars.first().is_some_and(|b| day(b.t) < newest) {
                    self.fut_bars.retain(|b| day(b.t) == newest);
                    self.fut_profile.clear();
                }
                // Keep candles we already have (built live this run, or restored from the snapshot
                // with their buy/sell split); history fills everything else before this run's
                // first live candle — the morning, and any gap while the app was restarting.
                let live_from = self.fut_bars.iter().find(|b| b.t > self.snap_last_bar).map(|b| b.t).unwrap_or(i64::MAX);
                let have: std::collections::HashSet<i64> = self.fut_bars.iter().map(|b| b.t).collect();
                for h in history.iter().filter(|h| h.t == self.snap_last_bar && h.t < live_from) {
                    // the snapshot's last candle was still forming: top it up to the full minute
                    if let Some(b) = self.fut_bars.iter_mut().find(|b| b.t == h.t).filter(|b| h.vol > b.vol) {
                        self.fut_profile.entry(profile_bucket(h.c)).or_default().2 += h.vol - b.vol;
                        (b.h, b.l, b.c, b.vol) = (b.h.max(h.h), b.l.min(h.l), h.c, h.vol);
                    }
                }
                let mut bars: Vec<Bar> = history.into_iter().filter(|b| b.t < live_from && !have.contains(&b.t)).collect();
                for b in &bars {
                    self.fut_profile.entry(profile_bucket(b.c)).or_default().2 += b.vol;
                }
                bars.append(&mut self.fut_bars);
                bars.sort_by_key(|b| b.t);
                self.fut_bars = bars;
            }
            Event::Tick(t) => {
                // First time we see this contract today → remember its OI as the baseline.
                if t.oi > 0 && !self.oi_open.contains_key(&t.token) {
                    self.oi_open.insert(t.token, t.oi);
                    if let Some(path) = &self.oi_file {
                        let _ = std::fs::write(path, serde_json::to_string(&self.oi_open).unwrap_or_default());
                    }
                }
                self.opt_lv_update(t.token, t.ltp);
                self.update_ladder(&t);
                self.track_opt_vwap(&t);
                self.track_opt_profile(&t);
                self.ticks.insert(t.token, t);
                self.paper_fill_check();
            }
            Event::Spot(ltp, close) => {
                self.last_data = crate::now().timestamp();
                self.check_crossings(self.spot, ltp);
                self.spot = ltp;
                self.record_spot(crate::now().timestamp(), ltp);
                self.update_spot_bar(crate::now().timestamp(), ltp);
                self.log_atm_iv();
                if crate::signals::in_session(crate::now().timestamp_millis()) {
                    self.run_signals(crate::now().timestamp_millis(), ltp);
                }
                self.bot_tick(crate::now().timestamp_millis());
                self.record_minute(crate::now().timestamp());
                self.record_vol_minute(crate::now().timestamp());
                let now_s = crate::now().timestamp();
                if now_s - self.opt_lv_saved >= 60 {
                    self.opt_lv_saved = now_s;
                    self.opt_lv_save();
                }
                if let Some(c) = close.filter(|c| *c > 0.0) {
                    self.spot_close = c;
                }
            }
            Event::Orders(o) => {
                if !self.trade.paper || self.orders.is_empty() {
                    self.orders = o;
                }
            }
            Event::Positions(mut p) => {
                if !self.trade.paper {
                    for pos in &mut p {
                        pos.lot = self.contract_by_symbol(&pos.symbol).map(|c| c.lot).unwrap_or(1);
                    }
                    self.trade.positions = p;
                }
            }
            Event::Status(s) => self.status = s,
            Event::Funds(f) => self.trade.funds = Some(f),
            Event::Margin(key, need) => self.trade.margin_quote = Some((key, need)),
        }
    }

    pub fn selected(&self) -> Option<&Contract> {
        let row = self.rows.get(self.sel)?;
        if self.sel_call { row.ce.as_ref() } else { row.pe.as_ref() }
    }

    pub fn tick(&self, c: &Option<Contract>) -> Option<&Tick> {
        c.as_ref().and_then(|c| self.ticks.get(&c.token))
    }

    pub fn oi(&self, c: &Option<Contract>) -> f64 {
        self.tick(c).map(|t| t.oi as f64).unwrap_or(0.0)
    }

    // ───────────── price ladder (order book with memory) ─────────────

    /// Remember every price that appears in the top 5, how much sits there, and how much
    /// was ADDED over time. Prices inside the visible range that vanished were eaten or
    /// cancelled → set to 0.
    fn update_ladder(&mut self, t: &Tick) {
        self.update_ladder_at(t, crate::now().timestamp());
    }

    fn update_ladder_at(&mut self, t: &Tick, now: i64) {
        let before: HashMap<i64, (u32, bool)> =
            self.ladder.get(&t.token).map(|b| b.iter().map(|(k, c)| (*k, (c.qty, c.is_bid))).collect()).unwrap_or_default();
        self.update_ladder_cells(t, now);
        let traded = match self.prev_vol.insert(t.token, t.volume) {
            Some(prev) if t.volume > prev => t.volume - prev,
            _ => 0,
        };
        let key = |p: f64| (p * 100.0).round() as i64;
        if let Some(book) = self.ladder.get(&t.token) {
            book::observe(
                self.book_hist.entry(t.token).or_default(),
                &before,
                book,
                key(t.ltp),
                traded,
                (key(t.bids[0].price), key(t.asks[0].price)),
                now,
            );
        }
    }

    /// Every minute, every contract: forget ladder / book levels not seen for 10 minutes (the
    /// per-tick clean-up below only runs for busy books on some ticks, so quiet contracts grew).
    pub fn prune_books(&mut self, now: i64) {
        if now - self.books_pruned < 60 {
            return;
        }
        self.books_pruned = now;
        for book in self.ladder.values_mut() {
            book.retain(|_, c| now - c.seen <= book::WINDOW);
            if book.capacity() > 4 * book.len().max(64) {
                book.shrink_to_fit();
            }
        }
        self.ladder.retain(|_, b| !b.is_empty());
        for h in self.book_hist.values_mut() {
            h.retain(|_, x| now - x.last_seen() <= book::WINDOW);
            if h.capacity() > 4 * h.len().max(64) {
                h.shrink_to_fit();
            }
        }
        self.book_hist.retain(|_, h| !h.is_empty());
    }

    fn update_ladder_cells(&mut self, t: &Tick, now: i64) {
        let book = self.ladder.entry(t.token).or_default();
        // Forget prices not in the live book for 10 minutes (they'd only grow all day).
        if book.len() > 200 && now % 15 == 0 {
            book.retain(|_, c| now - c.seen <= book::WINDOW);
            if book.capacity() > 4 * book.len().max(64) {
                book.shrink_to_fit(); // give the memory back after a busy stretch
            }
            if let Some(h) = self.book_hist.get_mut(&t.token) {
                if h.capacity() > 4 * h.len().max(64) {
                    h.shrink_to_fit();
                }
            }
        }
        let key = |p: f64| (p * 100.0).round() as i64;
        // A remembered ask at/below today's best bid (or bid at/above best ask) was traded or
        // pulled when price moved through it — it can't still be resting.
        let (best_bid, best_ask) = (key(t.bids[0].price), key(t.asks[0].price));
        for (k, cell) in book.iter_mut() {
            let crossed = if cell.is_bid { t.asks[0].price > 0.0 && *k >= best_ask } else { t.bids[0].price > 0.0 && *k <= best_bid };
            if crossed && cell.qty > 0 {
                cell.qty = 0;
                cell.seen = now;
            }
        }
        for (levels, is_bid) in [(&t.bids, true), (&t.asks, false)] {
            let visible: Vec<&Level> = levels.iter().filter(|l| l.qty > 0 && l.price > 0.0).collect();
            let (Some(first), Some(last)) = (visible.first(), visible.last()) else { continue };
            let (lo, hi) = (key(first.price.min(last.price)), key(first.price.max(last.price)));
            // inside the visible span but not listed any more → consumed / cancelled. Only levels
            // that still had size: refreshing empty ones kept thousands of them alive in wide
            // (deep ITM) books all day.
            for (k, cell) in book.iter_mut() {
                if cell.qty > 0 && cell.is_bid == is_bid && *k >= lo && *k <= hi && !visible.iter().any(|l| key(l.price) == *k) {
                    cell.qty = 0;
                    cell.seen = now;
                }
            }
            for l in visible {
                let cell = book.entry(key(l.price)).or_default();
                if cell.is_bid != is_bid {
                    *cell = LadderCell { is_bid, ..Default::default() }; // price flipped side
                }
                if l.qty > cell.qty && cell.seen > 0 {
                    cell.added += l.qty - cell.qty;
                }
                cell.qty = l.qty;
                cell.seen = now;
            }
        }
    }

    /// Centre price for the ladder of `token`; re-centres when LTP drifts too far.
    pub fn ladder_centre(&mut self) -> Option<(u32, f64)> {
        let c = self.selected()?.clone();
        let ltp = self.ticks.get(&c.token).map(|t| t.ltp).filter(|p| *p > 0.0)?;
        let step = LADDER_STEPS[self.ladder_step];
        let snap = |p: f64| (p / step).round() * step;
        match self.ladder_anchor {
            Some((tok, centre)) if tok == c.token && (ltp - centre).abs() < LADDER_HALF * step => {}
            _ => self.ladder_anchor = Some((c.token, snap(ltp))),
        }
        self.ladder_anchor
    }

    // ───────────── IV percentile ─────────────

    /// ATM IV = average of the ATM call and put IV (as a fraction, 0.12 = 12%).
    pub fn atm_iv(&self) -> Option<f64> {
        let r = self.rows.get(self.atm_index())?;
        let ivs: Vec<f64> = [self.greeks(&r.ce), self.greeks(&r.pe)].into_iter().flatten().map(|g| g.iv).collect();
        (!ivs.is_empty()).then(|| ivs.iter().sum::<f64>() / ivs.len() as f64)
    }

    /// IV percentile = % of past days when IV was LOWER than now (0–100).
    /// IV rank       = where today sits between the year's low (0) and high (100).
    /// Returns (percentile, rank, days of history).
    pub fn ivp_from(history: &[f64], now: f64) -> Option<(f64, f64, usize)> {
        if history.len() < 20 || now <= 0.0 {
            return None;
        }
        let below = history.iter().filter(|v| **v < now).count() as f64;
        let (lo, hi) = history.iter().fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
        let rank = if hi > lo { ((now - lo) / (hi - lo) * 100.0).clamp(0.0, 100.0) } else { 50.0 };
        Some((below / history.len() as f64 * 100.0, rank, history.len()))
    }

    /// Based on India VIX over the last year (available from day one).
    pub fn vix_ivp(&self) -> Option<(f64, f64, usize)> {
        Self::ivp_from(&self.vix_hist, self.vix)
    }

    /// Based on our own daily ATM IV log (needs ~20 trading days of running the app).
    pub fn own_ivp(&self) -> Option<(f64, f64, usize)> {
        let today = crate::now().format("%Y-%m-%d").to_string();
        let past: Vec<f64> = self.atm_iv_log.iter().filter(|(d, _)| **d != today).map(|(_, v)| *v).collect();
        Self::ivp_from(&past, self.atm_iv()?)
    }

    /// LIVE, after 15:20: remember today's ATM IV (saved at most once a minute).
    fn log_atm_iv(&mut self) {
        let now = crate::now();
        if self.mode != "LIVE" || now.format("%H%M").to_string() < "1520".to_string() {
            return;
        }
        let Some(iv) = self.atm_iv() else { return };
        self.atm_iv_log.insert(now.format("%Y-%m-%d").to_string(), iv);
        if now.timestamp() - self.atm_iv_saved_at >= 60 {
            self.atm_iv_saved_at = now.timestamp();
            let _ = std::fs::write(index_file(IV_LOG_FILE), serde_json::to_string_pretty(&self.atm_iv_log).unwrap_or_default());
        }
    }

    // ───────────── NIFTY future: candles, buy/sell volume, volume at price ─────────────

    /// Kite sends the day's *total* volume; the change since the last tick is what just traded.
    /// Who started the trade? Price at/above the previous best ask → a buyer lifted the offer.
    /// At/below the previous best bid → a seller hit the bid. In between → compare with last price.
    /// (An estimate: exchanges don't tell retail feeds the real aggressor.)
    fn on_fut_tick(&mut self, t: &Tick, now: i64) {
        if t.ltp > 0.0 && t.oi > 0 && self.fut_oi_hist.back().is_none_or(|h| now - h.0 >= 30) {
            self.fut_oi_hist.push_back((now, t.ltp, t.oi as f64));
            while self.fut_oi_hist.front().is_some_and(|h| now - h.0 > 3600) {
                self.fut_oi_hist.pop_front();
            }
        }
        let (mut buy, mut sell) = (0u64, 0u64);
        if let Some(p) = &self.fut_prev {
            if t.volume > p.volume {
                let v = (t.volume - p.volume) as u64;
                if p.asks[0].price > 0.0 && t.ltp >= p.asks[0].price {
                    buy = v;
                } else if p.bids[0].price > 0.0 && t.ltp <= p.bids[0].price {
                    sell = v;
                } else if t.ltp > p.ltp {
                    buy = v;
                } else if t.ltp < p.ltp {
                    sell = v;
                } else {
                    buy = v / 2;
                    sell = v - v / 2;
                }
            }
        }
        let minute = now - now.rem_euclid(60);
        match self.fut_bars.last_mut() {
            Some(b) if b.t == minute => {
                b.h = b.h.max(t.ltp);
                b.l = b.l.min(t.ltp);
                b.c = t.ltp;
                b.vol += buy + sell;
                b.buy += buy;
                b.sell += sell;
            }
            _ if t.ltp > 0.0 => {
                // a new IST day: yesterday's candles (app left running, or history fetched before
                // the open) must not leak into today's VWAP, EMAs, volume profile or day high / low
                let day = |t: i64| (t + 19_800).div_euclid(86_400);
                if self.fut_bars.last().is_some_and(|b| day(b.t) < day(minute)) {
                    self.fut_bars.clear();
                    self.fut_profile.clear();
                }
                self.fut_bars.push(Bar { t: minute, o: t.ltp, h: t.ltp, l: t.ltp, c: t.ltp, vol: buy + sell, buy, sell })
            }
            _ => {}
        }
        if buy + sell > 0 {
            let cell = self.fut_profile.entry(profile_bucket(t.ltp)).or_default();
            cell.0 += buy;
            cell.1 += sell;
        }
        if t.buy_qty > 0 && t.sell_qty > 0 {
            self.depth_hist.push_back((now, t.buy_qty as f64 / t.sell_qty as f64));
            while self.depth_hist.front().is_some_and(|d| d.0 < now - 900) {
                self.depth_hist.pop_front();
            }
        }
        self.fut_prev = Some(t.clone());
    }

    /// Candles merged into the selected timeframe (1/3/5/15 minutes).
    pub fn fut_candles(&self) -> Vec<Bar> {
        let secs = FUT_TFS[self.fut_tf] * 60;
        let mut out: Vec<Bar> = Vec::new();
        for b in &self.fut_bars {
            let start = b.t - b.t.rem_euclid(secs);
            match out.last_mut() {
                Some(m) if m.t == start => {
                    m.h = m.h.max(b.h);
                    m.l = m.l.min(b.l);
                    m.c = b.c;
                    m.vol += b.vol;
                    m.buy += b.buy;
                    m.sell += b.sell;
                }
                _ => out.push(Bar { t: start, ..*b }),
            }
        }
        out
    }

    /// Demo only: made-up earlier sessions ending at `close` (EMAs, cycles, ORB and DASH need
    /// them) and a made-up year of daily candles for the long-term levels.
    fn seed_demo_past(&mut self, close: f64) {
        let today = now().date_naive();
        let mut dates = Vec::new();
        let mut d = today;
        while dates.len() < 260 {
            d = d.pred_opt().unwrap();
            if chrono::Datelike::weekday(&d).number_from_monday() <= 5 {
                dates.push(d);
            }
        }
        dates.reverse();
        // twelve sessions minute by minute, each opening a little away from the last close
        let mut bars: Vec<Bar> = Vec::new();
        let mut market = sim::Sim::new(close);
        for d in &dates[dates.len() - 12..] {
            let t0 = d.and_hms_opt(9, 15, 0).unwrap().and_local_timezone(home::Ist).unwrap().timestamp();
            let gap = pts(rand::Rng::gen_range(&mut rand::thread_rng(), -45.0..45.0));
            market = sim::Sim::new(market.spot + gap);
            for m in 0..375 {
                let p: Vec<f64> = std::iter::once(market.spot).chain((0..6).map(|_| market.step(10.0))).collect();
                let (h, l) = p.iter().fold((f64::MIN, f64::MAX), |a, x| (a.0.max(*x), a.1.min(*x)));
                bars.push(Bar { t: t0 + m * 60, o: p[0], h, l, c: p[6], ..Default::default() });
            }
        }
        let shift = close - bars.last().unwrap().c;
        for b in &mut bars {
            (b.o, b.h, b.l, b.c) = (b.o + shift, b.h + shift, b.l + shift, b.c + shift);
        }
        // daily candles walked backwards from the first of those sessions
        let mut days: Vec<levels::Day> = bars
            .chunks(375)
            .zip(&dates[dates.len() - 12..])
            .map(|(b, d)| levels::Day(*d, b[0].o, b.iter().map(|x| x.h).fold(f64::MIN, f64::max), b.iter().map(|x| x.l).fold(f64::MAX, f64::min), b[374].c))
            .collect();
        let mut rng = rand::thread_rng();
        let mut px = days[0].1;
        for d in dates[..dates.len() - 12].iter().rev() {
            let mut r = |x: f64| px * rand::Rng::gen_range(&mut rng, -x..x);
            let (c, o) = (px + r(0.002), px + r(0.014));
            let (h, l) = (c.max(o) + r(0.006).abs(), c.min(o) - r(0.006).abs());
            days.push(levels::Day(*d, o, h, l, c));
            px = o;
        }
        days.sort_by_key(|d| d.0);
        self.lt_levels = levels::levels(&days, today);
        self.ema_hist = Some(std::sync::Arc::new(emaview::Hist::demo(&bars, &days, &today.to_string())));
        self.spot_bars = bars.split_off(bars.len() - 6 * 375);
    }

    /// Demo only: three hours of fake future candles with a buy/sell split.
    fn seed_demo_futures(&mut self) {
        use rand::Rng;
        let mut rng = rand::thread_rng();
        let basis = kite::demo_basis();
        let pts: Vec<(i64, f64)> = self.spot_hist.iter().copied().collect();
        for chunk in pts.chunks(30) {
            // 30 samples × 2 s = 1 minute
            let (t, first) = chunk[0];
            let prices: Vec<f64> = chunk.iter().map(|p| p.1 + basis).collect();
            let (o, c) = (first + basis, *prices.last().unwrap());
            let vol = idx().lot as u64 * rng.gen_range(300..2_500) as u64 * if (c - o).abs() > 6.0 { 3 } else { 1 };
            let buy_share = (0.5 + (c - o) / 30.0).clamp(0.15, 0.85);
            let buy = (vol as f64 * buy_share) as u64;
            let minute = t - t.rem_euclid(60);
            self.fut_bars.push(Bar {
                t: minute,
                o,
                h: prices.iter().cloned().fold(f64::MIN, f64::max),
                l: prices.iter().cloned().fold(f64::MAX, f64::min),
                c,
                vol,
                buy,
                sell: vol - buy,
            });
            let cell = self.fut_profile.entry(profile_bucket(c)).or_default();
            cell.0 += buy;
            cell.1 += vol - buy;
        }
    }

    // ───────────── price history (chart) ─────────────

    /// Keep one sample every SAMPLE_SECS; in between, just update the latest sample.
    /// Build NIFTY 1-minute candles from the live price.
    pub fn update_spot_bar(&mut self, now: i64, price: f64) {
        if price <= 0.0 {
            return;
        }
        let m = now - now.rem_euclid(60);
        match self.spot_bars.last_mut() {
            Some(b) if b.t == m => {
                b.h = b.h.max(price);
                b.l = b.l.min(price);
                b.c = price;
            }
            Some(b) if b.t > m => {}
            _ => {
                self.spot_bars.push(Bar { t: m, o: price, h: price, l: price, c: price, ..Default::default() });
                if self.spot_bars.len() > 3000 {
                    self.spot_bars.drain(..1000);
                }
            }
        }
    }

    /// The chart indicators now (see indicators.rs).
    pub fn indicators(&self) -> Vec<(String, i8, String)> {
        crate::indicators::read(&self.spot_bars, crate::now().timestamp())
    }

    /// 13 / 20 EMA on 3-minute candles now (see indicators.rs).
    pub fn ema1320(&self) -> Option<(i8, String)> {
        crate::indicators::ema1320(&self.spot_bars, crate::now().timestamp())
    }

    fn record_spot(&mut self, now: i64, price: f64) {
        match self.spot_hist.back_mut() {
            Some(last) if now - last.0 < SAMPLE_SECS => last.1 = price,
            _ => {
                self.spot_hist.push_back((now, price));
                if self.spot_hist.len() > MAX_SAMPLES {
                    self.spot_hist.pop_front(); // VecDeque: cheap removal from the front
                }
            }
        }
    }

    /// Samples inside the selected chart window.
    pub fn chart_points(&self) -> Vec<(i64, f64)> {
        let secs = CHART_WINDOWS[self.chart_window].1;
        let now = self.spot_hist.back().map(|p| p.0).unwrap_or(0);
        self.spot_hist.iter().filter(|p| secs == 0 || now - p.0 <= secs).copied().collect()
    }

    /// Demo only: invent the last 3 hours so the chart isn't empty at start.
    // ───────────── support / resistance ─────────────

    pub fn save_levels(&self) {
        if cfg!(test) {
            return; // tests must never overwrite your saved levels
        }
        let _ = std::fs::write(levels_file(self.mode), serde_json::to_string_pretty(&self.levels).unwrap_or_default());
    }

    pub fn add_level(&mut self, kind: SrKind, text: &str) {
        match parse_level(text) {
            Some((tag, price)) => {
                self.levels.retain(|l| l.price != price); // re-typing a price changes its kind / tag
                let level = SrLevel { price, kind, tag };
                self.status = format!("saved {}", level.label());
                self.levels.push(level);
                self.levels.sort_by(|a, b| a.price.total_cmp(&b.price));
                self.save_levels();
            }
            None => self.status = format!("'{text}' is not a level — try 26100, W 26100 or DL 25850"),
        }
    }

    /// The level saved at this exact price (to show its tag).
    pub fn level_at_price(&self, price: f64) -> Option<&SrLevel> {
        self.levels.iter().find(|l| l.price == price)
    }

    /// Remove the level closest to the current NIFTY price.
    pub fn remove_nearest_level(&mut self) {
        if let Some(i) = (0..self.levels.len())
            .min_by(|&a, &b| (self.levels[a].price - self.spot).abs().total_cmp(&(self.levels[b].price - self.spot).abs()))
        {
            let l = self.levels.remove(i);
            self.save_levels();
            self.status = format!("removed {}", l.label());
        }
    }

    /// Did NIFTY just cross one of your levels? (old and new price on different sides)
    fn check_crossings(&mut self, old: f64, new: f64) {
        if old <= 0.0 {
            return;
        }
        for l in &self.levels {
            let (crossed_up, crossed_down) = (old <= l.price && new > l.price, old >= l.price && new < l.price);
            if crossed_up || crossed_down {
                let up = crossed_up;
                let name = match (l.tag.as_str(), l.kind) {
                    ("DH" | "DL", _) => l.tag_name().to_string(),
                    ("", SrKind::Support) => "support".to_string(),
                    ("", SrKind::Resistance) => "resistance".to_string(),
                    (_, SrKind::Support) => format!("{} support", l.tag_name()),

                    (_, SrKind::Resistance) => format!("{} resistance", l.tag_name()),
                };
                let what = match (l.kind, up) {
                    (SrKind::Resistance, true) => format!("BROKE {name} ↑"),
                    (SrKind::Resistance, false) => format!("back below {name} ↓"),
                    (SrKind::Support, false) => format!("BROKE {name} ↓"),
                    (SrKind::Support, true) => format!("back above {name} ↑"),
                };
                let time = crate::now().format("%H:%M:%S");
                self.alert = Some(format!("{time}  NIFTY {what} {:.0}", l.price));
            }
        }
    }

    /// Nearest support below (or at) spot and nearest resistance above (or at) spot.
    pub fn nearest_sr(&self) -> (Option<f64>, Option<f64>) {
        let sup = self.levels.iter().filter(|l| l.kind == SrKind::Support && l.price <= self.spot).map(|l| l.price).fold(None, |m: Option<f64>, p| Some(m.map_or(p, |m| m.max(p))));
        let res = self.levels.iter().filter(|l| l.kind == SrKind::Resistance && l.price >= self.spot).map(|l| l.price).fold(None, |m: Option<f64>, p| Some(m.map_or(p, |m| m.min(p))));
        (sup, res)
    }

    /// Which of your levels sit on this chain row? (within half a strike gap)
    pub fn levels_at(&self, strike: f64) -> Vec<&SrLevel> {
        let gap = if self.rows.len() > 1 { (self.rows[1].strike - self.rows[0].strike).abs() } else { 50.0 };
        self.levels
            .iter()
            .filter(|l| l.price - strike >= -gap / 2.0 && l.price - strike < gap / 2.0)
            .collect()
    }

    /// OI added (+) or removed (−) since the first tick of the day.
    pub fn oi_change(&self, c: &Option<Contract>) -> f64 {
        match (c, self.tick(c)) {
            (Some(c), Some(t)) => t.oi as f64 - *self.oi_open.get(&c.token).unwrap_or(&t.oi) as f64,
            _ => 0.0,
        }
    }

    /// Years left until expiry (expiry day 15:30). Black-Scholes wants time in years.
    pub fn years_to_expiry(&self) -> f64 {
        let close = chrono::NaiveDate::parse_from_str(self.expiry.get(..10).unwrap_or(""), "%Y-%m-%d")
            .ok()
            .and_then(|d| d.and_hms_opt(15, 30, 0));
        match close {
            Some(close) => ((close - crate::now().naive_local()).num_seconds() as f64 / (365.0 * 86_400.0)).max(1e-6),
            None => 1e-6,
        }
    }

    /// IV + Greeks for one contract, from the mid price (or LTP if the book is empty).
    /// Today's (low, high) of an option: the exchange's numbers live; otherwise what the app has
    /// seen since it started (demo / replay).
    pub fn day_range(&self, c: &Option<Contract>) -> Option<(f64, f64)> {
        let c = c.as_ref()?;
        if let Some(t) = self.ticks.get(&c.token).filter(|t| t.low > 0.0 && t.high >= t.low) {
            return Some((t.low, t.high));
        }
        self.opt_lv.get(&c.token).filter(|l| l.low > 0.0).map(|l| (l.low, l.high.max(l.low)))
    }

    /// WL: the option's lowest price over the last 5 sessions (previous 4 from Kite + today's low).
    pub fn week_low(&self, c: &Option<Contract>) -> Option<f64> {
        let prev = c.as_ref().and_then(|c| self.opt_week.get(&c.token)).copied();
        let today = self.day_range(c).map(|x| x.0);
        match (prev, today) {
            (Some(p), Some(t)) => Some(p.min(t)),
            (p, t) => p.or(t),
        }
    }

    pub fn greeks(&self, c: &Option<Contract>) -> Option<Greeks> {
        let c = c.as_ref()?;
        let t = self.ticks.get(&c.token)?;
        let price = if t.bids[0].price > 0.0 && t.asks[0].price > 0.0 {
            (t.bids[0].price + t.asks[0].price) / 2.0
        } else {
            t.ltp
        };
        greeks(price, self.spot, c.strike, self.years_to_expiry(), c.is_call)
    }

    pub fn atm_index(&self) -> usize {
        self.rows
            .iter()
            .enumerate()
            .min_by(|a, b| (a.1.strike - self.spot).abs().total_cmp(&(b.1.strike - self.spot).abs()))
            .map(|(i, _)| i)
            .unwrap_or(0)
    }

    // ───────────── quant maths ─────────────

    /// Put-Call Ratio = total put OI / total call OI (over the strikes we loaded).
    /// > 1 means more puts written → traders see support below.
    /// Is chain row `i` inside the selected max-pain range (ATM ± n strikes)?
    pub fn in_range(&self, i: usize) -> bool {
        let n = MP_RANGES[self.mp_range];
        n == 0 || i.abs_diff(self.atm_index()) <= n
    }

    /// The rows that count for max pain / PCR / walls.
    pub fn ranged_rows(&self) -> impl Iterator<Item = &Row> {
        self.rows.iter().enumerate().filter(|(i, _)| self.in_range(*i)).map(|(_, r)| r)
    }

    /// OI added today on (calls, puts), summed over the m-range strikes only (ATM ±5 / ±10 /
    /// ±20 / all), the same strikes as PCR, max pain and walls.
    pub fn oi_change_in_range(&self) -> (f64, f64) {
        self.ranged_rows().fold((0.0, 0.0), |(c, p), r| (c + self.oi_change(&r.ce), p + self.oi_change(&r.pe)))
    }

    pub fn range_label(&self) -> String {
        match MP_RANGES[self.mp_range] {
            0 => "all".into(),
            n => format!("±{n}"),
        }
    }

    pub fn pcr(&self) -> f64 {
        let puts: f64 = self.ranged_rows().map(|r| self.oi(&r.pe)).sum();
        let calls: f64 = self.ranged_rows().map(|r| self.oi(&r.ce)).sum();
        if calls > 0.0 { puts / calls } else { 0.0 }
    }

    /// Max pain = the expiry price at which option BUYERS collect the least money,
    /// i.e. where option writers lose the least. For every candidate strike K:
    ///   pain(K) = Σ callOI(s)·max(0, K−s) + Σ putOI(s)·max(0, s−K)
    /// Max pain over the `m` strike range (what the header and chain show by default).
    pub fn max_pain(&self) -> Option<f64> {
        self.max_pain_over(&self.ranged_rows().collect::<Vec<_>>())
    }

    /// Max pain over every strike of the expiry ("global").
    pub fn max_pain_all(&self) -> Option<f64> {
        self.max_pain_over(&self.rows.iter().collect::<Vec<_>>())
    }

    /// For each candidate expiry price K: what all option buyers would collect at K
    /// = Σ call OI × max(K − strike, 0) + Σ put OI × max(strike − K, 0).
    /// Max pain = the K where that payout is smallest (option writers keep the most).
    fn max_pain_over(&self, rows: &[&Row]) -> Option<f64> {
        rows.iter()
            .map(|k| {
                let pain: f64 = rows
                    .iter()
                    .map(|r| {
                        self.oi(&r.ce) * (k.strike - r.strike).max(0.0) + self.oi(&r.pe) * (r.strike - k.strike).max(0.0)
                    })
                    .sum();
                (k.strike, pain)
            })
            .filter(|(_, pain)| *pain > 0.0)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(strike, _)| strike)
    }

    /// Strike with the most call OI (resistance) and most put OI (support).
    pub fn oi_walls(&self) -> (Option<f64>, Option<f64>) {
        if let Some(w) = self.bt_walls {
            return w; // backtest: walls come from the replayed day, not a live chain
        }
        let top = |calls: bool| {
            self.ranged_rows()
                .map(|r| (r.strike, self.oi(if calls { &r.ce } else { &r.pe })))
                .filter(|(_, oi)| *oi > 0.0)
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(s, _)| s)
        };
        (top(true), top(false))
    }

    /// Price + OI on the future over the last `mins` minutes: (kind, points moved, OI change).
    pub fn fut_buildup(&self, mins: i64) -> Option<(buildup::Kind, f64, f64)> {
        let (t1, p1, oi1) = *self.fut_oi_hist.back()?;
        let &(t0, p0, oi0) = self.fut_oi_hist.iter().find(|h| t1 - h.0 <= mins * 60)?;
        if t1 - t0 < mins * 60 / 2 || oi0 <= 0.0 {
            return None; // not enough history yet
        }
        let (dp, doi) = (p1 - p0, (oi1 - oi0) / oi0);
        Some((buildup::classify(dp, doi, pts(10.0), 0.002), dp, doi))
    }

    /// Today's price + OI for one option, against yesterday's close and the morning OI:
    /// (kind, price change as a fraction, OI change in contracts, OI change as a fraction).
    pub fn opt_buildup(&self, c: &Option<Contract>) -> Option<(buildup::Kind, f64, f64, f64)> {
        let t = self.tick(c)?;
        let open = *self.oi_open.get(&c.as_ref()?.token)? as f64;
        if t.close <= 0.0 || t.ltp <= 0.0 || open <= 0.0 {
            return None;
        }
        let dp = (t.ltp - t.close) / t.close;
        let doi = t.oi as f64 - open;
        Some((buildup::classify(dp * 100.0, doi / open, 3.0, 0.02), dp, doi, doi / open))
    }

    /// Support / resistance bands from OI over the m-range (see zones.rs).
    pub fn oi_zones(&self) -> zones::Zones {
        zones::zones(&self.oi_rows(), self.spot)
    }

    /// OI per strike over the m-range, for zones and their history.
    pub fn oi_rows(&self) -> Vec<zones::StrikeOi> {
        self.ranged_rows()
            .map(|r| zones::StrikeOi {
                strike: r.strike,
                ce: self.oi(&r.ce),
                pe: self.oi(&r.pe),
                ce_chg: self.oi_change(&r.ce),
                pe_chg: self.oi_change(&r.pe),
            })
            .collect()
    }

    /// The chain's OI as it was at unix time `t`, from Kite's minute candles (late-start /
    /// restart back-fill). None if most strikes have no candle that old.
    pub fn oi_rows_at(&self, t: i64) -> Option<Vec<zones::StrikeOi>> {
        let at = |c: &Option<Contract>| -> Option<f64> {
            let v = self.vol.hist.get(&c.as_ref()?.token)?;
            let i = v.partition_point(|x| x.0 + 60 <= t); // candles finished by t
            (i > 0 && v[i - 1].3 > 0).then(|| v[i - 1].3 as f64)
        };
        let (mut have, mut all) = (0, 0);
        let rows: Vec<zones::StrikeOi> = self
            .ranged_rows()
            .map(|r| {
                let (ce, pe) = (at(&r.ce), at(&r.pe));
                all += 2;
                have += ce.is_some() as usize + pe.is_some() as usize;
                let open = |c: &Option<Contract>, now: f64| c.as_ref().and_then(|c| self.oi_open.get(&c.token)).map(|o| now - *o as f64).unwrap_or(0.0);
                let (ce, pe) = (ce.unwrap_or(0.0), pe.unwrap_or(0.0));
                zones::StrikeOi { strike: r.strike, ce, pe, ce_chg: open(&r.ce, ce), pe_chg: open(&r.pe, pe) }
            })
            .collect();
        (all > 0 && have * 2 >= all).then_some(rows)
    }
}

// ───────────── Black-Scholes: IV and Greeks ─────────────
//
// Uses NIFTY spot as the underlying and no dividends. Good enough to compare strikes;
// a pro setup would use the synthetic future (spot adjusted by put-call parity).

#[derive(Clone, Copy, Debug)]
pub struct Greeks {
    pub iv: f64,        // implied volatility, e.g. 0.14 = 14%
    pub delta: f64,     // ₹ change in option per ₹1 move in NIFTY
    pub gamma: f64,     // change in delta per ₹1 move in NIFTY
    pub theta_day: f64, // ₹ the option loses per calendar day (time decay)
    pub vega: f64,      // ₹ change in option per 1% change in IV
}

/// Error function (Abramowitz & Stegun 7.1.26, accurate to ~1e-7). Rust's std has no erf.
fn erf(x: f64) -> f64 {
    let t = 1.0 / (1.0 + 0.327_591_1 * x.abs());
    let poly = t * (0.254_829_592 + t * (-0.284_496_736 + t * (1.421_413_741 + t * (-1.453_152_027 + t * 1.061_405_429))));
    let y = 1.0 - poly * (-x * x).exp();
    if x >= 0.0 { y } else { -y }
}
fn norm_cdf(x: f64) -> f64 {
    0.5 * (1.0 + erf(x / std::f64::consts::SQRT_2))
}
pub fn norm_cdf_pub(x: f64) -> f64 {
    norm_cdf(x)
}
fn norm_pdf(x: f64) -> f64 {
    (-0.5 * x * x).exp() / (2.0 * std::f64::consts::PI).sqrt()
}

fn d1_d2(s: f64, k: f64, t: f64, v: f64) -> (f64, f64) {
    let d1 = ((s / k).ln() + (RISK_FREE + 0.5 * v * v) * t) / (v * t.sqrt());
    (d1, d1 - v * t.sqrt())
}

pub fn bs_price(s: f64, k: f64, t: f64, v: f64, is_call: bool) -> f64 {
    let (d1, d2) = d1_d2(s, k, t, v);
    let disc = (-RISK_FREE * t).exp();
    if is_call {
        s * norm_cdf(d1) - k * disc * norm_cdf(d2)
    } else {
        k * disc * norm_cdf(-d2) - s * norm_cdf(-d1)
    }
}

/// Find the volatility that makes Black-Scholes = market price (bisection: slow but never fails).
pub fn implied_vol(price: f64, s: f64, k: f64, t: f64, is_call: bool) -> Option<f64> {
    let (mut lo, mut hi) = (0.005, 5.0);
    if price <= 0.0 || price < bs_price(s, k, t, lo, is_call) || price > bs_price(s, k, t, hi, is_call) {
        return None; // price below intrinsic or absurdly high → no IV
    }
    for _ in 0..80 {
        let mid = 0.5 * (lo + hi);
        if bs_price(s, k, t, mid, is_call) > price { hi = mid } else { lo = mid }
    }
    Some(0.5 * (lo + hi))
}

pub fn greeks(price: f64, s: f64, k: f64, t: f64, is_call: bool) -> Option<Greeks> {
    if s <= 0.0 || t <= 1e-6 {
        return None;
    }
    let v = implied_vol(price, s, k, t, is_call)?;
    let (d1, d2) = d1_d2(s, k, t, v);
    let disc = (-RISK_FREE * t).exp();
    let decay = -s * norm_pdf(d1) * v / (2.0 * t.sqrt());
    let theta_year = if is_call {
        decay - RISK_FREE * k * disc * norm_cdf(d2)
    } else {
        decay + RISK_FREE * k * disc * norm_cdf(-d2)
    };
    Some(Greeks {
        iv: v,
        delta: if is_call { norm_cdf(d1) } else { norm_cdf(d1) - 1.0 },
        gamma: norm_pdf(d1) / (s * v * t.sqrt()),
        theta_day: theta_year / 365.0,
        vega: s * norm_pdf(d1) * t.sqrt() / 100.0,
    })
}

pub fn profile_bucket(price: f64) -> i64 {
    (price / profile_step()).floor() as i64
}

/// "If I hit a MARKET order for `want` qty, what do I really pay?"
/// Walks the book level by level. Returns (average price, qty filled, levels used).
pub fn sweep(levels: &[Level; 5], want: u32) -> (f64, u32, usize) {
    let (mut left, mut cost, mut used) = (want, 0.0, 0);
    for l in levels.iter().filter(|l| l.qty > 0) {
        if left == 0 {
            break;
        }
        let take = left.min(l.qty);
        cost += take as f64 * l.price;
        left -= take;
        used += 1;
    }
    let filled = want - left;
    (if filled > 0 { cost / filled as f64 } else { 0.0 }, filled, used)
}

// ───────────────────────────── main + key loop ─────────────────────────────

/// Set by `mcp`, `show` and `snapshot`: no account data, no order task, no orders (see ai.rs).
pub static READ_ONLY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn read_only() -> bool {
    READ_ONLY.load(std::sync::atomic::Ordering::SeqCst)
}

const HELP: &str = "\
nifty-terminal: live option chain, OI, VWAP and order book for NIFTY, BANKNIFTY and SENSEX

  tour                       guided tour on a simulated market (start here)
  demo                       the whole app on a simulated market, paper trading
  setup                      write your Kite Connect keys to .env
  login                      log in to Kite (once each trading day)
  (nothing)                  live market
  fetch 20                   save the last 20 trading days for replay
  replay 2026-12-18 10:30    replay a saved day (x60 = speed)
  gui [demo]                 the window version

  show VIEW [demo|live]      print one screen as text
  snapshot [demo|live]       print the key numbers as JSON
  mcp [demo|live|replay DATE]  read-only MCP server for AI tools

  learn, review, backtest, style, expiry-stats, *-test    studies (docs/STUDIES.md)
  home                       print the folder with your .env and saved data

Add `banknifty` or `sensex` to any command. Educational only, not investment advice.";

#[tokio::main]
async fn main() -> Result<()> {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    match raw.first().map(String::as_str) {
        Some("help" | "--help" | "-h") => return Ok(println!("{HELP}")),
        Some("version" | "--version" | "-V") => return Ok(println!("nifty-terminal {}", env!("CARGO_PKG_VERSION"))),
        _ => {}
    }
    // every file (.env, token, levels, replays…) lives in one folder: see home.rs
    let home = home::enter()?;
    match raw.first().map(String::as_str) {
        Some("home") => return Ok(println!("{}", home.display())),
        Some("setup") => return home::setup(&home),
        _ => {}
    }
    // `sensex` / `banknifty` anywhere in the arguments (or INDEX=…) → start there. `I` switches later.
    let args: Vec<String> = raw.iter().map(|a| a.to_lowercase()).collect();
    let start: &'static Index = index_from_args(&args);
    let arg = args.iter().find(|a| !matches!(a.as_str(), "sensex" | "nifty" | "banknifty" | "bank")).cloned().unwrap_or_default();
    match arg.as_str() {
        "show" | "snapshot" => return ai::once(args, raw).await,
        "mcp" => return ai::mcp(args).await,
        _ => {}
    }
    if arg == "login" {
        return kite::login().await;
    }
    if arg == "review" {
        return TASK_IX.scope(start, review::review(args.clone())).await;
    }
    if arg == "backtest" {
        return TASK_IX.scope(start, backtest::backtest(args.clone())).await;
    }
    if arg == "learn" {
        return TASK_IX.scope(start, playbook::learn(args.clone())).await;
    }
    if arg == "expiry-stats" {
        return TASK_IX.scope(start, async { expiry::expiry_stats() }).await;
    }
    if arg == "vwap-test" {
        return vwapview::backtest();
    }
    if arg == "session-test" {
        return studies::session_test();
    }
    if arg == "profile-test" {
        return studies::profile_test();
    }
    if arg == "breakout-test" {
        return studies::breakout_test();
    }
    if arg == "cycle-test" {
        return cycle::cycle_test();
    }
    if arg == "dash-test" {
        return dash::dash_test();
    }
    if arg == "orb-test" {
        return orb::orb_test();
    }
    if arg == "optimus-test" {
        return TASK_IX.scope(start, async { replay::optimus_test(&args) }).await;
    }
    if arg == "style" {
        return TASK_IX.scope(start, style::style(args.clone())).await;
    }
    if arg == "fetch" {
        return TASK_IX.scope(start, fetch::fetch(args.clone())).await;
    }
    if arg == "replay" {
        let first = TASK_IX.scope(start, async { replay::build(&args) }).await?;
        // the other indices replay the same date with it, if their day is saved
        let mut others = Vec::new();
        if let Some(d) = TASK_IX.scope(start, async { replay::replay_date() }).await {
            for ix in ALL_INDICES.iter().copied().filter(|i| i.name != start.name) {
                let mut a: Vec<String> = args.iter().filter(|a| *a != "optimus" && !(a.len() == 10 && a.as_bytes()[4] == b'-')).cloned().collect();
                a.push(d.clone());
                if let Ok(s) = TASK_IX.scope(ix, async { replay::build(&a) }).await {
                    others.push(s);
                }
            }
        }
        let mut terminal = ratatui::init();
        let result = run(&mut terminal, first, others, "replay".into());
        ratatui::restore();
        return result;
    }
    if arg == "gui" {
        let mode = if args.iter().any(|a| a == "demo") { "demo" } else { "live" };
        if mode == "demo" {
            home::demo_clock();
        }
        let first = TASK_IX.scope(start, build_slot(mode.to_string(), false)).await?;
        return gui::run(first, mode.to_string());
    }
    let mode = match arg.as_str() {
        "demo" | "tour" => "demo",
        "" | "live" => "live",
        other => anyhow::bail!("unknown command '{other}'\n\n{HELP}"),
    };
    if mode == "demo" {
        home::demo_clock();
    }
    let mut first = TASK_IX.scope(start, build_slot(mode.to_string(), false)).await?;
    if arg == "tour" {
        first.app.tour = Some(0); // start the guided tour
    }
    // `demo optimus`: start the paper demo with Autobot Optimus already ON (never live)
    if mode == "demo" && args.iter().any(|a| a == "optimus") {
        first.app.bot.on = true;
    }

    let mut terminal = ratatui::init();
    let result = run(&mut terminal, first, Vec::new(), mode.to_string());
    ratatui::restore();
    result
}

/// One index's whole world: its app state, the channel its feeds talk on, and which index it is.
pub struct Slot {
    pub ix: &'static Index,
    pub app: App,
    pub rx: UnboundedReceiver<Event>,
}

/// Load an index (demo or live) and start its feeds. Runs with that index as the task index.
pub async fn build_slot(mode: String, quiet: bool) -> Result<Slot> {
    // Feeds → (channel) → UI.  `tx` can be cloned for every producer task.
    let (tx, rx) = unbounded_channel();
    let ix = idx();

    let app = if mode == "demo" {
        // One simulated market drives both the 3 h of history and the live demo feed.
        let mut market = sim::Sim::new(ix.demo_spot);
        let (mut app, contracts, fut) = demo_app(&mut market);
        app.journal_on = true;
        spawn_ix(kite::run_demo(contracts, fut, market, tx));
        app
    } else {
        let creds = kite::Creds::load()?;
        if !quiet {
            println!("Loading {} spot and option chain…", ix.name);
        }
        // network down at start? keep trying (a login / token problem still stops at once)
        let mut tries = 0;
        let (spot, (expiry, contracts, fut)) = loop {
            let r = async {
                let spot = kite::index_spot(&creds).await?;
                anyhow::Ok((spot, kite::load_chain(&creds, spot, STRIKES_EACH_SIDE).await?))
            }
            .await;
            match r {
                Ok(x) => break x,
                Err(e) if kite::is_network(&e) && tries < 360 => {
                    tries += 1;
                    if !quiet {
                        println!("network: {e:#} — trying again in 5 s ({tries}) · Ctrl-C to stop");
                    }
                    tokio::time::sleep(Duration::from_secs(5)).await;
                }
                Err(e) => return Err(e),
            }
        };
        let mut tokens: Vec<u32> = contracts.iter().map(|c| c.token).collect();
        // India VIX for IV percentile: live value on the WebSocket + 1 year of daily closes.
        let vix = kite::india_vix(&creds).await.ok();
        if let Some((vix_token, _)) = vix {
            tokens.push(vix_token);
            spawn_ix(kite::load_vix_history(creds.clone(), vix_token, tx.clone()));
        }
        if let Some(f) = &fut {
            tokens.push(f.token);
            spawn_ix(kite::load_fut_history(creds.clone(), f.token, tx.clone()));
        }
        spawn_ix(kite::load_spot_bars(creds.clone(), tx.clone()));
        spawn_ix(kite::load_ema_hist(creds.clone(), tx.clone()));
        // started after 09:15? fetch today's OI + volume of the future and every option
        spawn_ix(kite::backfill_options(creds.clone(), fut.clone(), contracts.clone(), spot, tx.clone()));
        // each option's low of the previous 4 sessions (WL), cached for the day
        spawn_ix(kite::load_week_lows(creds.clone(), contracts.clone(), spot, tx.clone()));
        let refill = kite::Refill { fut: fut.clone(), contracts: contracts.clone(), spot };
        spawn_ix(kite::run_ws(creds.clone(), tokens, tx.clone(), Some(refill)));
        if !read_only() {
            kite::subscribe_account(creds.clone(), tx.clone()); // one poller for every index
        }
        let mut app = App::new("LIVE", expiry, contracts, spot);
        app.journal_on = true;
        app.fut = fut;
        // pick up today's last snapshot (chart, ladder / book memory, volume, signals, screen)
        app.snap_dir = Some(snapshot::DIR.to_string());
        app.restore_snapshot(crate::now().timestamp());
        if let Some((vix_token, value)) = vix {
            app.vix_token = Some(vix_token);
            app.vix = value;
        }
        // Orders go UI → channel → kite::run_trader (which calls Kite's REST API).
        if !read_only() {
            let (cmd_tx, cmd_rx) = unbounded_channel();
            spawn_ix(kite::run_trader(creds, cmd_rx, tx));
            app.trade.cmd = Some(cmd_tx);
        }
        app
    };
    Ok(Slot { ix, app, rx })
}

fn run(terminal: &mut ratatui::DefaultTerminal, first: Slot, others: Vec<Slot>, mode: String) -> Result<()> {
    let mut slots = vec![first];
    slots.extend(others);
    let mut active = 0;
    // The other indices (NIFTY, BANKNIFTY, SENSEX) load in the background at start, so their
    // levels count for confluence (M shows all of them) and `I` can switch to any of them.
    let (slot_tx, mut slot_rx) = unbounded_channel::<(&'static str, std::result::Result<Slot, String>)>();
    let mut loading: Vec<&'static str> = Vec::new();
    if mode != "replay" {
        for ix in ALL_INDICES.iter().copied().filter(|i| slots.iter().all(|s| s.ix.name != i.name)) {
            loading.push(ix.name);
            let (tx, mode) = (slot_tx.clone(), mode.clone());
            tokio::spawn(TASK_IX.scope(ix, async move {
                let _ = tx.send((ix.name, build_slot(mode, true).await.map_err(|e| format!("{e:#}"))));
            }));
        }
    }
    let mut unified = false;
    let mut refill_others = false;
    let mut bg_seen: i64 = 0;
    loop {
        while let Ok((name, r)) = slot_rx.try_recv() {
            loading.retain(|n| *n != name);
            let note = match r {
                Ok(s) => {
                    let keep = slots[active].ix.name;
                    slots.push(s);
                    // keep `I` order NIFTY → BANKNIFTY → SENSEX, and stay on the same index
                    slots.sort_by_key(|s| ALL_INDICES.iter().position(|i| i.name == s.ix.name));
                    active = slots.iter().position(|s| s.ix.name == keep).unwrap_or(0);
                    format!("{name} loaded · M all indices · I switch")
                }
                Err(e) => format!("couldn't load {name}: {e}"),
            };
            set_thread_index(slots[active].ix);
            slots[active].app.status = note;
        }
        // a replay jump on one index: put the others at the same moment
        if refill_others {
            refill_others = false;
            for (i, s) in slots.iter_mut().enumerate() {
                if i != active {
                    set_thread_index(s.ix);
                    replay::refill_now(&mut s.app);
                }
            }
        }
        // 1) take in everything every index's feeds sent since the last frame (the hidden
        //    index keeps running: its chart, OI, signals stay current)
        for s in slots.iter_mut() {
            set_thread_index(s.ix);
            while let Ok(ev) = s.rx.try_recv() {
                s.app.on_event(ev);
            }
            // every minute forget stale book levels; every 30 s a snapshot to disk; after the
            // close the final one + clean-up
            s.app.prune_books(crate::now().timestamp());
            s.app.snapshot_tick(crate::now().timestamp());
        }
        // the ALL INDICES screen: one row per index, each built with its own index set
        let urows: Vec<unified::Row> = if unified {
            slots
                .iter()
                .map(|s| {
                    set_thread_index(s.ix);
                    s.app.unified_row()
                })
                .collect()
        } else {
            Vec::new()
        };
        // each index tells the others whether it sits at support / resistance (bounce check)
        if slots.len() > 1 {
            let sums: Vec<optbase::Peer> = slots
                .iter()
                .map(|s| {
                    set_thread_index(s.ix);
                    s.app.peer_summary()
                })
                .collect();
            for (i, s) in slots.iter_mut().enumerate() {
                s.app.peers = sums.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, p)| p.clone()).collect();
            }
        }
        // a fresh signal on the hidden index → say so on the visible one
        let now_ms = crate::now().timestamp_millis();
        let bg = slots
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != active)
            .find_map(|(_, s)| s.app.sig.flash(now_ms).filter(|sg| sg.at > bg_seen).map(|sg| (sg.at, format!("⚡ {} {} · {} — press I to switch", s.ix.name, sg.side(), sg.strategy.name()))));
        let n_slots = slots.len();
        let Slot { ix, app, .. } = &mut slots[active];
        let ix: &'static Index = ix;
        set_thread_index(ix);
        if let Some((at, note)) = bg {
            bg_seen = at;
            app.status = note;
        }
        // 2) draw (the ladder may need to re-centre first, which changes state → before draw)
        app.ladder_centre();
        app.request_margin();
        if unified {
            terminal.draw(|f| unified::draw(f, &urows, ix.name, &loading, &app.status))?;
        } else {
            terminal.draw(|f| ui::draw(f, &app))?;
        }
        // 3) handle keys (wait at most 100 ms, so we redraw ~10×/s)
        if event::poll(Duration::from_millis(100))? {
            let ev = event::read()?;
            // The terminal panel was resized (or hidden and shown): repaint everything,
            // or old fragments stay on screen and the numbers look frozen.
            if let KeyEvent::Resize(..) = ev {
                terminal.clear()?;
                continue;
            }
            if let KeyEvent::Key(k) = ev {
                if k.kind != KeyEventKind::Press {
                    continue;
                }
                // Ctrl-L: wipe and repaint the whole screen (works on every screen, even mid-ticket)
                if k.code == KeyCode::Char('l') && k.modifiers.contains(KeyModifiers::CONTROL) {
                    terminal.clear()?;
                    app.status = "screen redrawn (Ctrl-L)".into();
                    continue;
                }
                // ALL INDICES screen: only its own keys (nothing can trade from here)
                if unified {
                    match k.code {
                        KeyCode::Char('c') if k.modifiers.contains(KeyModifiers::CONTROL) => break,
                        KeyCode::Char('q') => break,
                        KeyCode::Char('M') | KeyCode::Esc => unified = false,
                        KeyCode::Char('I') if n_slots > 1 => active = (active + 1) % n_slots,
                        _ => app.status = "ALL INDICES: M or Esc to go back to trade · I picks the active index".into(),
                    }
                    continue;
                }
                // Typing a level? Then keys go to the input box, not to the shortcuts.
                if let Some((kind, mut text)) = app.input.take() {
                    match k.code {
                        // digits for the price, letters for the tag (W, D, H, M, DH, DL)
                        KeyCode::Char(ch) if ch.is_ascii_alphanumeric() || ch == '.' || ch == ' ' => {
                            let ch = ch.to_ascii_uppercase();
                            text.push(ch);
                            app.input = Some((kind, text));
                        }
                        KeyCode::Backspace => {
                            text.pop();
                            app.input = Some((kind, text));
                        }
                        KeyCode::Enter => app.add_level(kind, &text),
                        KeyCode::Esc => {}
                        _ => app.input = Some((kind, text)),
                    }
                    continue;
                }
                // Order ticket / confirm box open? It gets the key first.
                if app.trade_key(k.code) {
                    continue;
                }
                // Tour keys: n / Space / Enter = next, b = back, Esc = end tour.
                // Every other key still works, so you can try what each step describes.
                if let Some(step) = app.tour {
                    match k.code {
                        KeyCode::Char('n') | KeyCode::Char(' ') | KeyCode::Enter => {
                            app.tour = (step + 1 < ui::TOUR.len()).then_some(step + 1);
                            if let Some(v) = app.tour.and_then(ui::tour_view) {
                                app.view = v;
                            }
                            continue;
                        }
                        KeyCode::Char('b') => {
                            app.tour = Some(step.saturating_sub(1));
                            if let Some(v) = app.tour.and_then(ui::tour_view) {
                                app.view = v;
                            }
                            continue;
                        }
                        KeyCode::Esc => {
                            app.tour = None;
                            continue;
                        }
                        _ => {}
                    }
                }
                // Signals window: 1-4 toggle strategies, h hold time, d strike reach, k spike size.
                if app.sig.popup {
                    match k.code {
                        KeyCode::Char(c @ '1'..='9') => app.sig.toggle(c as usize - '1' as usize),
                        KeyCode::Char('0') => app.sig.toggle(9),
                        KeyCode::Char('h') => {
                            let i = signals::HOLD_CHOICES.iter().position(|v| *v == app.sig.hold_secs).unwrap_or(0);
                            app.sig.hold_secs = signals::HOLD_CHOICES[(i + 1) % signals::HOLD_CHOICES.len()];
                        }
                        KeyCode::Char('d') => app.sig.reach = signals::next_choice(&signals::REACH_CHOICES, app.sig.reach),
                        KeyCode::Char('k') => app.sig.spike_pts = signals::next_choice(&signals::SPIKE_CHOICES, app.sig.spike_pts),
                        KeyCode::Char('n') => {
                            let c = &signals::MIN_SCORE_CHOICES;
                            let i = c.iter().position(|v| *v == app.sig.min_score).unwrap_or(0);
                            app.sig.min_score = c[(i + 1) % c.len()];
                        }
                        KeyCode::Char('c') => {
                            let c = &signals::CAP_CHOICES;
                            let i = c.iter().position(|v| *v == app.sig.daily_cap).unwrap_or(0);
                            app.sig.daily_cap = c[(i + 1) % c.len()];
                        }
                        KeyCode::Char('e') => {
                            app.sig.popup = false;
                            app.take_signal();
                        }
                        KeyCode::Esc | KeyCode::Char('i') | KeyCode::Char('q') => app.sig.popup = false,
                        _ => {}
                    }
                    continue;
                }
                if app.bot.confirm {
                    app.bot_confirm_mode(matches!(k.code, KeyCode::Char('y') | KeyCode::Char('s')), matches!(k.code, KeyCode::Char('s')));
                    continue;
                }
                if let Some(which) = app.payoff_popup {
                    match k.code {
                        KeyCode::Esc | KeyCode::Char('P') | KeyCode::Char('q') => app.payoff_popup = None,
                        KeyCode::Char(c @ '1'..='8') => app.payoff_popup = Some(c as u8 - b'1'),
                        KeyCode::Char('[') => app.pay_wing = app.pay_wing.saturating_sub(1).max(1),
                        KeyCode::Char(']') => app.pay_wing = (app.pay_wing + 1).min(12),
                        KeyCode::Char('<') | KeyCode::Char(',') => app.pay_dist = app.pay_dist.saturating_sub(1).max(1),
                        KeyCode::Char('>') | KeyCode::Char('.') => app.pay_dist = (app.pay_dist + 1).min(12),
                        KeyCode::Char('}') => app.lots = (app.lots + 100).min(app.max_lots()),
                        KeyCode::Char('{') => app.lots = app.lots.saturating_sub(100).max(1),
                        KeyCode::Enter => app.ask_place_strategy(which),
                        KeyCode::Char('+') | KeyCode::Char('=') => app.lots = (app.lots + 1).min(app.max_lots()),
                        KeyCode::Char('-') => app.lots = app.lots.saturating_sub(1).max(1),
                        _ => {}
                    }
                    continue;
                }
                if app.advice_popup.is_some() {
                    if matches!(k.code, KeyCode::Esc | KeyCode::Char('A') | KeyCode::Char('F') | KeyCode::Char('T') | KeyCode::Char('q')) {
                        app.advice_popup = None;
                    }
                    continue;
                }
                if app.paths_popup {
                    if matches!(k.code, KeyCode::Esc | KeyCode::Char('w') | KeyCode::Char('q')) {
                        app.paths_popup = false;
                    }
                    continue;
                }
                if app.help && matches!(k.code, KeyCode::Esc | KeyCode::Char('?')) {
                    app.help = false;
                    continue;
                }
                let last = app.rows.len().saturating_sub(1);
                match k.code {
                    KeyCode::Char('c') if k.modifiers.contains(KeyModifiers::CONTROL) => break,
                    KeyCode::Char('q') | KeyCode::Esc => break,
                    KeyCode::Char('?') => app.help = true,
                    // NIFTY → BANKNIFTY → SENSEX in this same terminal (all keep running)
                    KeyCode::Char('I') => {
                        if n_slots > 1 {
                            active = (active + 1) % n_slots;
                        } else if !loading.is_empty() {
                            app.status = format!("still loading {}…", loading.join(", "));
                        } else {
                            app.status = if app.mode == "REPLAY" { "no other index saved for this date (fetch it: nifty-terminal banknifty fetch)".into() } else { "only one index loaded".into() };
                        }
                    }
                    // M = ALL INDICES: NIFTY, BANKNIFTY, SENSEX side by side + confluence
                    KeyCode::Char('M') => unified = true,
                    KeyCode::Char('i') => app.sig.popup = true,
                    KeyCode::Char('w') => app.paths_popup = true,
                    KeyCode::Char('A') => app.advice_popup = Some(app.advice()),
                    KeyCode::Char('F') => app.advice_popup = Some(flow::details(app)),
                    KeyCode::Char('O') => app.bot_toggle(),
                    KeyCode::Char('T') => app.advice_popup = Some(app.bot_window()),
                    KeyCode::Char('P') => app.payoff_popup = Some(if app.trade.positions.iter().any(|p| p.qty != 0) { payoff::POSITIONS } else { 0 }),
                    KeyCode::Char(c @ ('>' | '<' | ' ')) if app.mode == "REPLAY" => {
                        if let Some(msg) = replay::key(c) {
                            app.status = msg;
                        }
                    }
                    KeyCode::Char(c @ ('.' | ',' | '}' | '{' | '0')) if app.mode == "REPLAY" => {
                        let secs = match c {
                            '.' => 300,
                            ',' => -300,
                            '}' => 1800,
                            '{' => -1800,
                            _ => i64::MIN,
                        };
                        if let Some(msg) = replay::seek(app, secs) {
                            app.status = msg;
                            refill_others = true;
                        }
                    }
                    KeyCode::Char('e') => app.take_signal(),
                    KeyCode::Char('u') => app.sig.dismissed = true,
                    KeyCode::Char('n') if app.tour.is_none() && app.mode == "DEMO" => app.tour = Some(0),
                    KeyCode::Up | KeyCode::Char('k') => app.sel = app.sel.saturating_sub(1),
                    KeyCode::Down | KeyCode::Char('j') => app.sel = (app.sel + 1).min(last),
                    KeyCode::Left | KeyCode::Char('h') | KeyCode::Char('c') => app.sel_call = true,
                    KeyCode::Right | KeyCode::Char('l') | KeyCode::Char('p') => app.sel_call = false,
                    KeyCode::Tab => app.sel_call = !app.sel_call,
                    KeyCode::Char('a') => {
                        app.sel = app.atm_index();
                        app.chain_offset.set(None); // re-centre the view on ATM
                    }
                    KeyCode::Char('g') => {
                        // OI → GREEKS → DAY RANGE → OI
                        (app.greeks_view, app.range_view) = match (app.greeks_view, app.range_view) {
                            (false, false) => (true, false),
                            (true, _) => (false, true),
                            (false, true) => (false, false),
                        };
                    }
                    KeyCode::Char('m') => app.mp_range = (app.mp_range + 1) % MP_RANGES.len(),
                    KeyCode::Char('v') => app.view = app.view.next(),
                    // V = jump straight to the GLANCE dashboard, or back to FULL
                    KeyCode::Char('V') => app.view = if app.view == View::Glance { View::Full } else { View::Glance },
                    KeyCode::Char('U') => app.view = if app.view == View::Volume { View::Full } else { View::Volume },
                    KeyCode::Char('W') => app.view = if app.view == View::Vwap { View::Full } else { View::Vwap },
                    KeyCode::Char('H') => app.view = if app.view == View::Profile { View::Full } else { View::Profile },
                    KeyCode::Char('Y') => app.view = if app.view == View::Cycle { View::Full } else { View::Cycle },
                    KeyCode::Char('D') => app.view = if app.view == View::Dash { View::Full } else { View::Dash },
                    KeyCode::Char('R') => app.view = if app.view == View::Orb { View::Full } else { View::Orb },
                    KeyCode::Char('E') => app.view = if app.view == View::Ema { View::Full } else { View::Ema },
                    KeyCode::Char('t') if app.view == View::Profile => {
                        app.pf.composite = !app.pf.composite;
                        app.status = format!("PROFILE: {}", if app.pf.composite { "last 5 saved days + today (composite)" } else { "today only" });
                    }
                    KeyCode::Char('z') => app.ladder_step = (app.ladder_step + 1) % LADDER_STEPS.len(),
                    KeyCode::Char('f') => app.ladder_anchor = None, // re-centre the ladder on LTP
                    KeyCode::Char('L') => app.book_classic = !app.book_classic,
                    KeyCode::Char('o') => app.trade.show_orders = !app.trade.show_orders,
                    KeyCode::Char('B') => app.open_ticket(true),
                    KeyCode::Char('S') => app.open_ticket(false),
                    KeyCode::Char('X') => app.ask_exit_selected(),
                    KeyCode::Char('Z') => app.ask_exit_all(),
                    KeyCode::Char('C') => app.ask_cancel_all(),
                    // In the FUTURES view `t` changes the candle size; elsewhere the chart window.
                    KeyCode::Char('t') if app.view == View::Futures => app.fut_tf = (app.fut_tf + 1) % FUT_TFS.len(),
                    KeyCode::Char('t') if app.view == View::Vwap => {
                        app.vw.tf = (app.vw.tf + 1) % vwapview::TFS.len();
                        app.status = format!("VWAP chart on {}m candles (t cycles 1 · 3 · 5 · 15 · 30)", vwapview::TFS[app.vw.tf]);
                    }
                    KeyCode::Char('t') if matches!(app.view, View::Glance | View::Volume) => {
                        app.glance_win = (app.glance_win + 1) % glance::WINDOWS.len();
                        // the GLANCE chart follows: 2–15 min → 15m chart, 30 min → 1h, 1h → 3h
                        app.chart_window = match glance::WINDOWS[app.glance_win] { w if w <= 15 => 0, 30 => 1, _ => 2 };
                        app.status = format!("window {} (t cycles 2m · 5m · 15m · 30m · 1h)", glance::win_label(glance::WINDOWS[app.glance_win]));
                    }
                    KeyCode::Char('t') => app.chart_window = (app.chart_window + 1) % CHART_WINDOWS.len(),
                    KeyCode::Char('s') => app.input = Some((SrKind::Support, String::new())),
                    KeyCode::Char('r') => app.input = Some((SrKind::Resistance, String::new())),
                    KeyCode::Char('d') => app.remove_nearest_level(),
                    KeyCode::Char('x') => {
                        app.levels.clear();
                        app.alert = None;
                        app.save_levels();
                    }
                    KeyCode::Char('+') | KeyCode::Char('=') => app.lots = (app.lots + 1).min(app.max_lots()),
                    KeyCode::Char('-') => app.lots = app.lots.saturating_sub(1).max(1),
                    KeyCode::Char(']') => app.lots = (app.lots + 10).min(app.max_lots()),
                    KeyCode::Char('[') => app.lots = app.lots.saturating_sub(10).max(1),
                    KeyCode::Char('}') => app.lots = (app.lots + 100).min(app.max_lots()),
                    KeyCode::Char('{') => app.lots = app.lots.saturating_sub(100).max(1),
                    _ => {}
                }
            }
        }
    }
    // quitting: one last snapshot of every loaded index, so the next start resumes from here
    for s in slots.iter_mut() {
        set_thread_index(s.ix);
        s.app.save_snapshot_now(crate::now().timestamp());
    }
    Ok(())
}

/// The DEMO app: 3 hours of simulated history behind every screen (index + futures candles,
/// option VWAPs and profiles, VIX), before the simulated live feed takes over.
fn demo_app(market: &mut sim::Sim) -> (App, Vec<Contract>, Contract) {
    let now = crate::now().timestamp();
    let history = market.history(3 * 3600, SAMPLE_SECS, now);
    let (expiry, contracts, _) = kite::demo_chain();
    let fut = kite::demo_future();
    let mut app = App::new("DEMO", expiry, contracts.clone(), market.spot);
    app.spot_hist = history.into();
    app.seed_demo_past(market.open - pts(40.0)); // the demo's "yesterday's close" (kite::run_demo)
    // 1-min index candles from the same history (DASH, CYCLE and the chart indicators read them)
    for (t, p) in app.spot_hist.clone() {
        app.update_spot_bar(t, p);
    }
    app.fut = Some(fut.clone());
    app.seed_demo_futures();
    app.seed_demo_opt_vwap(kite::demo_premium);
    app.seed_demo_opt_profile(kite::demo_premium);
    app.vix_token = Some(kite::DEMO_VIX_TOKEN);
    app.vix_hist = kite::demo_vix_history();
    (app, contracts, fut)
}

// ───────────────────────────── tests: `cargo test` ─────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::crossterm::event::KeyCode;

    /// Every view of the DEMO draws something real from its first frame (no "waiting" screens).
    /// `cargo test demo_views -- --nocapture` prints them; DUMP=1 shows every screen's text.
    #[test]
    fn demo_views() {
        let mut market = sim::Sim::new(idx().demo_spot);
        let (mut app, _, _) = demo_app(&mut market);
        // give the chain ticks so the walls / max pain exist
        for c in app.rows.iter().flat_map(|r| [r.ce.clone(), r.pe.clone()]).flatten().collect::<Vec<_>>() {
            let ltp = kite::demo_premium(&c, app.spot);
            app.ticks.insert(c.token, Tick { token: c.token, ltp, oi: 50_000 + (c.strike as u32 % 700) * 40, ..Default::default() });
        }
        let views = [View::Full, View::Book, View::Futures, View::Volume, View::Vwap, View::Profile, View::Cycle, View::Dash, View::Orb, View::Ema, View::Glance];
        for v in views {
            app.view = v;
            let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(220, 60)).unwrap();
            term.draw(|f| ui::draw(f, &app)).unwrap();
            let buf = term.backend().buffer().clone();
            let text: String = (0..buf.area.height).map(|y| (0..buf.area.width).map(|x| buf[(x, y)].symbol().to_string()).collect::<String>() + "\n").collect();
            for bad in ["no index candles yet", "no candles yet"] {
                assert!(!text.contains(bad), "{} shows '{bad}' in the demo", v.name());
            }
            if std::env::var("DUMP").is_ok() {
                println!("===== {} =====\n{text}", v.name());
            }
        }
    }

    #[test]
    fn header_oi_change_only_counts_strikes_inside_the_m_range() {
        let (expiry, contracts, _) = kite::demo_chain();
        let mut app = App::new("DEMO", expiry, contracts, 25_960.0);
        app.spot = 25_960.0;
        let atm = app.atm_index();
        // Every strike adds 1,000 OI on each side today; a far strike (12 away) adds 1,00,000.
        let far = if atm >= 12 { atm - 12 } else { atm + 12 };
        assert!(far < app.rows.len(), "demo chain too short for the test");
        let rows: Vec<(usize, Option<Contract>, Option<Contract>)> =
            app.rows.iter().enumerate().map(|(i, r)| (i, r.ce.clone(), r.pe.clone())).collect();
        for (i, ce, pe) in rows {
            let add = if i == far { 100_000 } else { 1_000 };
            for c in [ce, pe].into_iter().flatten() {
                app.oi_open.insert(c.token, 50_000);
                app.ticks.insert(c.token, Tick { token: c.token, oi: 50_000 + add, ..Default::default() });
            }
        }
        let in_range = |app: &App| app.ranged_rows().count() as f64;
        for (k, n) in MP_RANGES.iter().enumerate() {
            app.mp_range = k;
            let (c, p) = app.oi_change_in_range();
            let far_in = app.in_range(far);
            let want = (in_range(&app) - if far_in { 1.0 } else { 0.0 }) * 1_000.0 + if far_in { 100_000.0 } else { 0.0 };
            assert_eq!((c, p), (want, want), "range ±{n}");
            if *n != 0 {
                assert_eq!(in_range(&app) as usize, 2 * n + 1, "±{n} should count {} strikes", 2 * n + 1);
                assert_eq!(far_in, *n >= 12);
            }
        }
        // ±5 and ±10 leave the far strike out; "all" brings it in.
        app.mp_range = 0;
        let five = app.oi_change_in_range().0;
        app.mp_range = 3;
        assert!(app.oi_change_in_range().0 > five + 90_000.0);
    }

    #[test]
    fn implied_vol_recovers_the_input_vol() {
        let (s, k, t) = (26_000.0, 26_100.0, 5.0 / 365.0);
        let price = bs_price(s, k, t, 0.14, false);
        let iv = implied_vol(price, s, k, t, false).unwrap();
        assert!((iv - 0.14).abs() < 1e-6, "iv = {iv}");
    }

    #[test]
    fn put_call_parity_and_deltas() {
        let (s, k, t, v) = (26_000.0, 26_000.0, 7.0 / 365.0, 0.13);
        // C − P = S − K·e^(−rT)
        let lhs = bs_price(s, k, t, v, true) - bs_price(s, k, t, v, false);
        let rhs = s - k * (-RISK_FREE * t).exp();
        assert!((lhs - rhs).abs() < 0.01, "{lhs} vs {rhs}");
        // call delta − put delta = 1
        let c = greeks(bs_price(s, k, t, v, true), s, k, t, true).unwrap();
        let p = greeks(bs_price(s, k, t, v, false), s, k, t, false).unwrap();
        assert!((c.delta - p.delta - 1.0).abs() < 1e-4);
        assert!(c.theta_day < 0.0 && p.theta_day < 0.0, "options lose value every day");
    }

    #[test]
    fn support_break_raises_alert() {
        let mut app = App::new("DEMO", "2099-01-01".into(), Vec::new(), 25_810.0);
        app.levels = vec![SrLevel { price: 25_800.0, kind: SrKind::Support, tag: String::new() }];
        app.check_crossings(25_810.0, 25_805.0);
        assert!(app.alert.is_none(), "no cross yet");
        app.check_crossings(25_805.0, 25_795.0);
        assert!(app.alert.as_deref().unwrap_or("").contains("BROKE support"));
        // (check_crossings doesn't move app.spot, so spot is still 25810 → 25800 is the support below)
        assert_eq!(app.nearest_sr(), (Some(25_800.0), None));
    }

    #[test]
    fn levels_take_a_timeframe_tag() {
        assert_eq!(parse_level("26100"), Some((String::new(), 26_100.0)));
        assert_eq!(parse_level("w 26100"), Some(("W".into(), 26_100.0)));
        assert_eq!(parse_level("DL25850.5"), Some(("DL".into(), 25_850.5)));
        assert_eq!(parse_level("W"), None);
        assert_eq!(parse_level("hw 25900"), Some(("WH".into(), 25_900.0)), "biggest timeframe first");
        assert_eq!(parse_level("WHS 25900"), Some(("WH".into(), 25_900.0)), "trailing S ignored");
        assert_eq!(parse_level("DHS 25900"), Some(("DH".into(), 25_900.0)));
        assert_eq!(parse_level("S 25900"), Some((String::new(), 25_900.0)));
        assert_eq!(parse_level("X 25900"), None);
        let wh = SrLevel { price: 25_900.0, kind: SrKind::Support, tag: "WH".into() };
        assert_eq!((wh.label(), wh.tag_name()), ("WHS 25900".to_string(), "weekly + hourly".to_string()));
        let mut app = App::new("TEST", "2099-01-01".into(), Vec::new(), 25_900.0);
        app.levels = vec![SrLevel { price: 25_850.0, kind: SrKind::Support, tag: "DL".into() }];
        app.check_crossings(25_860.0, 25_840.0);
        assert!(app.alert.as_deref().unwrap().contains("BROKE day low ↓ 25850"), "{:?}", app.alert);
        let w = SrLevel { price: 26_100.0, kind: SrKind::Resistance, tag: "W".into() };
        assert_eq!(w.label(), "WR 26100");
    }

    #[test]
    fn history_keeps_one_sample_per_interval() {
        let mut app = App::new("TEST", "2099-01-01".into(), Vec::new(), 25_000.0);
        app.record_spot(1_000, 25_000.0);
        app.record_spot(1_001, 25_010.0); // same 2-second bucket → updates last sample
        app.record_spot(1_002, 25_020.0); // new sample
        assert_eq!(app.spot_hist.iter().copied().collect::<Vec<_>>(), vec![(1_000, 25_010.0), (1_002, 25_020.0)]);
    }

    /// A one-option app with a simple book: bids 99.95…, asks 100.05… (each level 650 qty).
    fn test_app() -> App {
        let c = Contract { token: 7, symbol: "NIFTYTESTPE".into(), strike: 26_000.0, is_call: false, lot: 65 };
        let mut app = App::new("TEST", "2099-01-01".into(), vec![c], 26_000.0);
        app.trade.guards.trading_on = true;
        app.trade.paper = true;
        app.on_event(Event::Tick(test_tick(100.0, 650)));
        app
    }
    #[test]
    fn stale_book_levels_are_forgotten_every_minute() {
        let mut app = test_app();
        let now = 1_000_000;
        let cell = |seen| LadderCell { qty: 0, is_bid: true, seen, added: 0 };
        let b = app.ladder.entry(9).or_default();
        b.insert(1, cell(now - 30)); // recent: stays
        b.insert(2, cell(now - 700)); // 11+ min: goes
        app.ladder.entry(10).or_default().insert(1, cell(now - 900)); // whole contract goes
        app.prune_books(now);
        assert_eq!(app.ladder[&9].len(), 1);
        assert!(!app.ladder.contains_key(&10));
        // not again within the minute
        app.ladder.entry(10).or_default().insert(1, cell(now - 900));
        app.prune_books(now + 30);
        assert!(app.ladder.contains_key(&10));
        app.prune_books(now + 61);
        assert!(!app.ladder.contains_key(&10));
    }

    fn test_tick(mid: f64, qty: u32) -> Tick {
        let mut t = Tick { token: 7, ltp: mid, ..Default::default() };
        for i in 0..5 {
            t.bids[i] = Level { price: mid - 0.05 * (i as f64 + 1.0), qty, orders: 1 };
            t.asks[i] = Level { price: mid + 0.05 * (i as f64 + 1.0), qty, orders: 1 };
        }
        t
    }
    fn buy(app: &mut App, lots: u32) {
        app.sel_call = false;
        app.sel = 0;
        app.open_ticket(true);
        app.trade.ticket.as_mut().unwrap().lots = lots;
        app.trade.ticket.as_mut().unwrap().market = true;
        app.trade_key(KeyCode::Enter); // review
        app.trade_key(KeyCode::Char('y')); // send
    }

    #[test]
    fn paper_market_buy_walks_the_book() {
        let mut app = test_app();
        buy(&mut app, 15); // 975 qty = 650 @100.05 + 325 @100.10
        let p = &app.trade.positions[0];
        assert_eq!(p.qty, 975);
        assert!((p.avg() - (650.0 * 100.05 + 325.0 * 100.10) / 975.0).abs() < 1e-6);
    }

    #[test]
    fn guards_block_big_orders_and_averaging_down_but_never_exits() {
        let mut app = test_app();
        app.trade.guards.max_lots = Some(10);
        buy(&mut app, 11);
        assert!(app.trade.positions.is_empty(), "11 lots > max 10 must be refused");

        buy(&mut app, 10);
        app.on_event(Event::Tick(test_tick(80.0, 650))); // price falls → position in loss
        buy(&mut app, 5);
        assert_eq!(app.trade.positions[0].qty, 650, "averaging down must be refused");

        app.trade.guards.loss_limit = 1.0; // pretend the loss limit is hit
        app.ask_exit_selected(); // exit ticket, LIMIT at the best bid → fills at once
        app.trade_key(KeyCode::Enter);
        app.trade_key(KeyCode::Char('y'));
        assert_eq!(app.trade.positions[0].qty, 0, "exit must work even after the loss limit: {}", app.status);
    }

    #[test]
    fn ladder_remembers_added_size() {
        let mut app = test_app();
        app.on_event(Event::Tick(test_tick(100.0, 1_300))); // every level doubled
        let cell = app.ladder[&7][&10_005]; // ask at 100.05
        assert_eq!((cell.qty, cell.added, cell.is_bid), (1_300, 650, false));
    }

    #[test]
    fn future_volume_is_split_by_who_hit_whom() {
        let mut app = App::new("TEST", "2099-01-01".into(), Vec::new(), 26_000.0);
        app.fut = Some(Contract { token: 9, symbol: "FUT".into(), strike: 0.0, is_call: false, lot: 65 });
        let tick = |ltp: f64, volume: u32| {
            let mut t = Tick { token: 9, ltp, volume, ..Default::default() };
            t.bids[0] = Level { price: 26_050.0, qty: 650, orders: 1 };
            t.asks[0] = Level { price: 26_050.1, qty: 650, orders: 1 };
            t
        };
        app.on_fut_tick(&tick(26_050.0, 1_000), 600); // first tick: baseline only
        app.on_fut_tick(&tick(26_050.1, 1_650), 610); // traded at the ask → 650 bought
        app.on_fut_tick(&tick(26_050.0, 1_780), 620); // traded at the bid → 130 sold
        app.on_fut_tick(&tick(26_050.0, 1_780), 665); // new minute, no trade
        assert_eq!(app.fut_bars.len(), 2);
        let b = app.fut_bars[0];
        assert_eq!((b.vol, b.buy, b.sell, b.t), (780, 650, 130, 600));
        app.fut_tf = 1; // 3-minute candles merge both
        assert_eq!(app.fut_candles().len(), 1);
    }

    #[test]
    fn a_new_day_starts_the_futures_candles_afresh() {
        let mut app = App::new("TEST", "2099-01-01".into(), Vec::new(), 26_000.0);
        app.fut = Some(Contract { token: 9, symbol: "FUT".into(), strike: 0.0, is_call: false, lot: 65 });
        let tick = |ltp: f64, volume: u32| Tick { token: 9, ltp, volume, ..Default::default() };
        // history fetched before the open: the last session's candles (Friday 18 Dec 2026)
        let fri = 1_797_565_500; // 09:15 IST
        let old: Vec<Bar> = (0..375).map(|i| Bar { t: fri + i * 60, o: 25_700.0, h: 25_710.0, l: 25_690.0, c: 25_700.0, vol: 100_000, buy: 0, sell: 0 }).collect();
        app.on_event(Event::FutBars(old));
        assert_eq!(app.fut_bars.len(), 375);
        // Monday 09:15: the first live candles must not be mixed with Friday's
        let mon = fri + 3 * 86_400;
        app.on_fut_tick(&tick(26_000.0, 1_000), mon);
        app.on_fut_tick(&tick(26_010.0, 2_000), mon + 30);
        assert!(app.fut_bars.iter().all(|b| b.t >= mon), "Friday's candles leaked into Monday");
        let (_, vwap) = crate::glance::fut_vwap(&app).unwrap();
        assert!((vwap - 26_000.0).abs() < 20.0, "Monday's VWAP must not be pulled toward Friday's 25,700: {vwap}");
        // history arriving later for Friday must not come back either
        app.on_event(Event::FutBars(vec![Bar { t: fri, o: 1.0, h: 1.0, l: 1.0, c: 1.0, vol: 1, buy: 0, sell: 0 }]));
        assert!(app.fut_bars.iter().all(|b| b.t >= mon));
        app.on_event(Event::PrevVwap(25_700.0));
        assert_eq!(app.prev_vwap_fut, Some(25_700.0));
    }

    #[test]
    fn iv_percentile_and_rank() {
        let year: Vec<f64> = (1..=100).map(|v| v as f64 / 10.0 + 10.0).collect(); // 10.1 … 20.0
        let (ivp, ivr, n) = App::ivp_from(&year, 12.55).unwrap();
        assert_eq!(n, 100);
        assert!((ivp - 25.0).abs() < 1e-9, "25 of 100 days were lower → {ivp}");
        assert!((ivr - (12.55 - 10.1) / (20.0 - 10.1) * 100.0).abs() < 1e-9);
        assert!(App::ivp_from(&year[..10], 12.0).is_none(), "too little history");
    }

    #[test]
    fn sweep_walks_the_book() {
        let mut asks = [Level::default(); 5];
        asks[0] = Level { price: 100.0, qty: 650, orders: 3 };
        asks[1] = Level { price: 100.5, qty: 650, orders: 2 };
        let (avg, filled, used) = sweep(&asks, 975);
        assert_eq!((filled, used), (975, 2));
        assert!((avg - (650.0 * 100.0 + 325.0 * 100.5) / 975.0).abs() < 1e-9);
    }
}

#[cfg(test)]
mod soak {
    use super::*;

    /// Run the real demo feed into an App for 40 s; print collection sizes every 10 s.
    #[tokio::test]
    #[ignore]
    async fn demo_soak_sizes() {
        let market = sim::Sim::new(25_960.0);
        let (expiry, contracts, _) = kite::demo_chain();
        let mut app = App::new("DEMO", expiry, contracts.clone(), 25_960.0);
        let fut = kite::demo_future();
        app.fut = Some(fut.clone());
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(kite::run_demo(contracts, fut, market, tx));
        let start = std::time::Instant::now();
        let mut next = 10;
        let mut n = 0u64;
        while start.elapsed().as_secs() < 60 {
            if let Ok(Some(ev)) = tokio::time::timeout(std::time::Duration::from_millis(50), rx.recv()).await {
                app.on_event(ev);
                n += 1;
            }
            if start.elapsed().as_secs() >= next {
                next += 10;
                let cells: usize = app.ladder.values().map(|m| m.len()).sum();
                let hist: usize = app.book_hist.values().map(|m| m.len()).sum();
                println!(
                    "{}s events {n} ladder cells {cells} hist prices {hist} spot_hist {} fut_bars {} sig.log {} minutes {} backlog {}",
                    start.elapsed().as_secs(), app.spot_hist.len(), app.fut_bars.len(), app.sig.log.len(), app.minutes.len(), rx.len()
                );
            }
        }
    }
}

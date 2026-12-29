//! trade.rs — positions & P&L, the order ticket, exits, cancel-all and the SAFETY GUARDS.
//!
//! Two brokers behind the same keys:
//!   * DEMO / TOUR → a paper broker right here (fills against the fake order book)
//!   * LIVE        → `Command`s sent to kite.rs, which calls Kite's REST API
//!
//! Live trading is OFF until you add `TRADING=on` to .env.
//!
//! Guards (set in .env, defaults in brackets):
//!   MAX_LOTS_PER_ORDER [1000 NIFTY / 2500 SENSEX]  bigger new orders are refused
//!   CAPITAL: a new order whose margin (Kite's own figure live) is more than your available
//!            funds (Kite /user/margins live, PAPER_CAPITAL paper) is refused
//!   DAILY_LOSS_LIMIT   [200000]   once day P&L ≤ −limit, only exits and cancels are allowed
//!   NO_AVERAGING_DOWN  [on]       adding to a position that is in loss is refused
//! Exits and cancels are never blocked by the guards.
//!
//! Rust idea here: `impl App { … }` in a *different file* than `struct App`. Methods can
//! live wherever they make the most sense.

use crate::{sweep, App, Contract, MyOrder};
use ratatui::crossterm::event::KeyCode;
use tokio::sync::mpsc::UnboundedSender;

/// NIFTY freeze quantity: bigger orders must be split ("autoslice").

/// One position (today's net for one option).
#[derive(Clone, Debug, Default)]
pub struct Position {
    pub symbol: String,
    pub token: u32,
    pub lot: u32,
    pub qty: i64, // + long, − short
    pub buy_qty: i64,
    pub sell_qty: i64,
    pub buy_value: f64,
    pub sell_value: f64,
    pub last_price: f64, // Kite's LTP, used when we have no live tick for it
}

impl Position {
    /// Realised + unrealised P&L at price `ltp` (same formula Kite uses).
    pub fn pnl(&self, ltp: f64) -> f64 {
        self.sell_value - self.buy_value + self.qty as f64 * ltp
    }
    /// Average price of the open side.
    pub fn avg(&self) -> f64 {
        if self.qty >= 0 && self.buy_qty > 0 {
            self.buy_value / self.buy_qty as f64
        } else if self.sell_qty > 0 {
            self.sell_value / self.sell_qty as f64
        } else {
            0.0
        }
    }
}

/// A fully specified order.
#[derive(Clone, Debug)]
pub struct OrderReq {
    pub symbol: String,
    pub token: u32,
    pub lot: u32,
    pub is_buy: bool,
    pub qty: u32,
    pub market: bool,
    pub price: f64, // ignored for MARKET
    /// Opening SELL that goes with a hedge leg (bought first). Naked opening sells are blocked.
    pub hedged: bool,
}

impl OrderReq {
    pub fn describe(&self) -> String {
        format!(
            "{} {} lots ({} qty) {} @ {}",
            if self.is_buy { "BUY" } else { "SELL" },
            self.qty / self.lot.max(1),
            self.qty,
            self.symbol,
            if self.market { "MARKET".to_string() } else { format!("{:.2} LIMIT", self.price) }
        )
    }
}

/// What the UI asks the live broker (kite.rs) to do.
pub enum Command {
    /// One or more orders: every BUY is sent first and must fill before any SELL is sent
    /// (hedge before short when opening, buy back the short before selling the hedge when exiting).
    Sequence(Vec<OrderReq>),
    CancelAll,
    /// Cancel the open orders of one tradingsymbol.
    CancelSymbol(String),
    /// Ask Kite what this order needs (premium + charges for buys, SPAN + exposure for sells).
    /// The String is a key so the answer can be matched to the ticket it was for.
    Margin(String, Vec<OrderReq>),
}

/// The hedge leg the app picks for a ticket, with the spread's numbers.
#[derive(Clone, Debug)]
pub struct HedgePlan {
    pub contract: Contract,
    pub width: f64,
    pub otm: f64,
    pub main_prem: f64,
    pub hedge_prem: f64,
    /// Credit received (sell spread) or debit paid (buy spread), per unit.
    pub net: f64,
    /// ₹ for the whole order.
    pub max_profit: f64,
    pub max_loss: f64,
    pub breakeven: f64,
    /// ≈ chance it ends in profit, from the main leg's delta.
    pub pop: Option<f64>,
    pub why: String,
}

/// Hedge width by how far out of the money the main strike is (NIFTY points, scaled for SENSEX):
/// near ATM → close hedge; far OTM → further hedge (it rarely gets tested, so a far, cheap
/// wing keeps most of the premium).
pub fn base_width(otm: f64) -> f64 {
    let otm = otm / crate::pts(1.0);
    crate::pts(if otm < 100.0 {
        150.0
    } else if otm < 250.0 {
        200.0
    } else if otm < 400.0 {
        250.0
    } else {
        300.0
    })
}

/// The order ticket popup (B / S).
pub struct Ticket {
    pub contract: Contract,
    pub is_buy: bool,
    pub lots: u32,
    pub market: bool,
    pub price: String, // editable text
    fresh: bool,       // first digit typed replaces the pre-filled price
    pub confirming: bool,
    /// Add a hedge leg. Always on for SELL; `h` toggles it for BUY.
    pub hedged: bool,
    /// X: this ticket CLOSES an open position (no hedge leg, side and size fixed by it).
    pub exit: bool,
}

/// "Are you sure?" for actions that skip the ticket.
pub enum Confirm {
    Exit(Vec<OrderReq>),
    CancelAll,
    /// C with open orders on the selected option: (symbol, how many). y = these, a = all.
    CancelSymbol(String, usize),
    /// P → Enter: a whole strategy (name, orders with hedges first, max loss ₹ if known).
    Strategy(String, Vec<OrderReq>, Option<f64>),
}

/// Defaults for real money, on purpose small. Raise them in .env only if you mean to.
pub const LIVE_MAX_LOTS: u32 = 20;
pub const LIVE_LOSS_LIMIT: f64 = 10_000.0;

pub struct Guards {
    pub trading_on: bool,
    /// MAX_LOTS_PER_ORDER from .env; unset = 20 live; the index default on paper.
    pub max_lots: Option<u32>,
    pub loss_limit: f64,
    pub no_avg_down: bool,
}

pub struct Trade {
    pub paper: bool,
    pub positions: Vec<Position>,
    pub ticket: Option<Ticket>,
    pub confirm: Option<Confirm>,
    pub show_orders: bool, // bottom-left panel: positions (false) or orders (true)
    pub guards: Guards,
    /// Live only: channel to the Kite order task.
    pub cmd: Option<UnboundedSender<Command>>,
    /// Live: available funds from Kite (/user/margins), refreshed every ~10 s.
    pub funds: Option<f64>,
    /// Live: Kite's required capital for the ticket's order, as (ticket key, ₹).
    pub margin_quote: Option<(String, f64)>,
    margin_asked: String,
    /// Paper: starting capital (PAPER_CAPITAL in .env, default ₹26 L).
    pub paper_capital: f64,
    /// BUY tickets start hedged (debit spread) when on (HEDGE_BUYS=on; `h` in the ticket).
    pub hedge_buys: bool,
}

fn env_or<T: std::str::FromStr>(key: &str, default: T) -> T {
    std::env::var(key).ok().and_then(|v| v.trim().parse().ok()).unwrap_or(default)
}

impl Trade {
    pub fn new(mode: &str) -> Self {
        let paper = mode != "LIVE";
        let on = |key: &str, default: bool| {
            std::env::var(key).map(|v| matches!(v.trim().to_lowercase().as_str(), "on" | "true" | "1" | "yes")).unwrap_or(default)
        };
        Trade {
            paper,
            positions: Vec::new(),
            ticket: None,
            confirm: None,
            show_orders: false,
            guards: Guards {
                trading_on: paper || on("TRADING", false),
                max_lots: std::env::var("MAX_LOTS_PER_ORDER").ok().and_then(|v| v.trim().parse().ok()).or((!paper).then_some(LIVE_MAX_LOTS)),
                loss_limit: env_or("DAILY_LOSS_LIMIT", if paper { 200_000.0 } else { LIVE_LOSS_LIMIT }),
                no_avg_down: on("NO_AVERAGING_DOWN", true),
            },
            cmd: None,
            funds: None,
            margin_quote: None,
            margin_asked: String::new(),
            paper_capital: env_or("PAPER_CAPITAL", 2_600_000.0),
            hedge_buys: on("HEDGE_BUYS", false),
        }
    }

    pub fn mode_label(&self) -> &'static str {
        match (self.paper, self.guards.trading_on) {
            (true, _) => "PAPER",
            (false, true) => "LIVE TRADING",
            (false, false) => "TRADING OFF",
        }
    }
}

impl App {
    // ───────────── lookups & P&L ─────────────

    pub fn contract_by_symbol(&self, symbol: &str) -> Option<Contract> {
        self.rows
            .iter()
            .flat_map(|r| [&r.ce, &r.pe])
            .flatten()
            .find(|c| c.symbol == symbol)
            .cloned()
    }

    pub fn position_ltp(&self, p: &Position) -> f64 {
        self.ticks.get(&p.token).map(|t| t.ltp).filter(|x| *x > 0.0).unwrap_or(p.last_price)
    }

    pub fn day_pnl(&self) -> f64 {
        self.trade.positions.iter().map(|p| p.pnl(self.position_ltp(p))).sum()
    }

    pub fn loss_limit_hit(&self) -> bool {
        self.day_pnl() <= -self.trade.guards.loss_limit
    }

    /// Whole-portfolio Greeks: net delta in NIFTY-qty terms and theta in ₹/day.
    pub fn net_greeks(&self) -> (f64, f64) {
        self.trade
            .positions
            .iter()
            .filter(|p| p.qty != 0)
            .filter_map(|p| Some((p, self.greeks(&self.contract_by_symbol(&p.symbol))?)))
            .fold((0.0, 0.0), |(d, t), (p, g)| (d + g.delta * p.qty as f64, t + g.theta_day * p.qty as f64))
    }

    fn position(&self, symbol: &str) -> Option<&Position> {
        self.trade.positions.iter().find(|p| p.symbol == symbol)
    }

    // ───────────── guards ─────────────

    /// Does this order only reduce an existing position? (exits are always allowed)
    fn is_exit(&self, r: &OrderReq) -> bool {
        match self.position(&r.symbol) {
            Some(p) if p.qty > 0 => !r.is_buy && r.qty as i64 <= p.qty,
            Some(p) if p.qty < 0 => r.is_buy && r.qty as i64 <= -p.qty,
            _ => false,
        }
    }

    pub fn check(&self, r: &OrderReq) -> Result<(), String> {
        let g = &self.trade.guards;
        if !g.trading_on {
            return Err("🔒 live trading is OFF — add TRADING=on to .env and restart".into());
        }
        if r.qty == 0 {
            return Err("quantity is 0".into());
        }
        if !r.market && r.price <= 0.0 {
            return Err("enter a price".into());
        }
        if self.is_exit(r) {
            return Ok(());
        }
        if !r.is_buy && !r.hedged {
            return Err("🛑 naked sell blocked — sells always go with a hedge (S opens a hedged ticket)".into());
        }
        let lots = r.qty / r.lot.max(1);
        if lots > self.max_lots() {
            return Err(format!("🛑 {lots} lots > your max {} per order (MAX_LOTS_PER_ORDER)", self.max_lots()));
        }
        if self.loss_limit_hit() {
            return Err(format!("🔒 daily loss limit ₹{:.0} hit — only exits and cancels today", g.loss_limit));
        }
        if g.no_avg_down {
            if let Some(p) = self.position(&r.symbol) {
                let adding = (p.qty > 0 && r.is_buy) || (p.qty < 0 && !r.is_buy);
                if adding && p.pnl(self.position_ltp(p)) < 0.0 {
                    return Err("🛑 averaging down blocked — this position is in loss (NO_AVERAGING_DOWN)".into());
                }
            }
        }
        Ok(())
    }

    // ───────────── actions ─────────────

    /// B / S: open the ticket for the option selected in the chain, pre-filled at the best price.
    pub fn open_ticket(&mut self, is_buy: bool) {
        let Some(c) = self.selected().cloned() else { return };
        let t = self.ticks.get(&c.token);
        let best = t.map(|t| if is_buy { t.asks[0].price } else { t.bids[0].price }).filter(|p| *p > 0.0);
        let price = best.or(t.map(|t| t.ltp)).unwrap_or(0.0);
        self.trade.ticket = Some(Ticket {
            contract: c,
            is_buy,
            lots: self.lots,
            market: false,
            price: format!("{price:.2}"),
            fresh: true,
            confirming: false,
            hedged: !is_buy || self.trade.hedge_buys,
            exit: false,
        });
    }

    fn contract_at(&self, strike: f64, is_call: bool) -> Option<Contract> {
        self.rows
            .iter()
            .find(|r| (r.strike - strike).abs() < 0.01)
            .and_then(|r| if is_call { r.ce.clone() } else { r.pe.clone() })
    }

    /// Mid price if the book is two-sided, else LTP.
    fn premium(&self, c: &Contract) -> Option<f64> {
        let t = self.ticks.get(&c.token)?;
        let (b, a) = (t.bids[0].price, t.asks[0].price);
        let p = if b > 0.0 && a > 0.0 { (b + a) / 2.0 } else { t.ltp };
        (p > 0.0).then_some(p)
    }

    /// The hedge leg for this ticket: further OTM, same expiry and type, width by distance
    /// (`base_width`). For a SELL the hedge may cost at most 40% of the premium sold, otherwise
    /// it widens (up to 400) so enough credit is left. The hedge strike must be in the chain
    /// with a price; if not, it steps closer (not below 100).
    pub fn hedge_plan(&self, t: &Ticket) -> Option<HedgePlan> {
        if !t.hedged {
            return None;
        }
        let c = &t.contract;
        let dir = if c.is_call { 1.0 } else { -1.0 };
        let otm = (c.strike - self.spot) * dir;
        let step = crate::idx().step;
        let main_prem = self.premium(c)?;
        let base = base_width(otm);
        let mut width = base;
        let mut why = format!(
            "{:.0} is {} → hedge {:.0} away",
            c.strike,
            if otm <= 0.0 { "ATM / ITM".to_string() } else { format!("{otm:.0} pts OTM") },
            base
        );
        let pick = |w: f64| self.contract_at(c.strike + dir * w, c.is_call).and_then(|h| self.premium(&h).map(|p| (h, p)));
        let mut leg = pick(width);
        if !t.is_buy {
            while let Some((_, hp)) = &leg {
                if *hp <= 0.4 * main_prem || width >= crate::pts(400.0) {
                    break;
                }
                match pick(width + step) {
                    Some(next) => {
                        width += step;
                        leg = Some(next);
                    }
                    None => break,
                }
            }
            if width > base {
                why.push_str(&format!(", widened to {width:.0} so the hedge costs ≤ 40% of the premium"));
            }
        }
        while leg.is_none() && width > crate::pts(100.0) {
            width -= step;
            leg = pick(width);
            why = format!("{why}; no price {:.0} away → {width:.0}", width + step);
        }
        let (contract, hedge_prem) = leg?;
        let qty = (t.lots * c.lot) as f64;
        let net = main_prem - hedge_prem;
        let (max_profit, max_loss) = if t.is_buy { (width - net, net) } else { (net, width - net) };
        let breakeven = c.strike + dir * net;
        let d = self.greeks(&Some(c.clone())).map(|g| g.delta.abs());
        let pop = d.map(|d| if t.is_buy { (d * (1.0 - net / width.max(1.0))).clamp(0.0, 1.0) } else { 1.0 - d });
        Some(HedgePlan {
            contract,
            width,
            otm,
            main_prem,
            hedge_prem,
            net,
            max_profit: max_profit * qty,
            max_loss: max_loss.max(0.0) * qty,
            breakeven,
            pop,
            why,
        })
    }

    /// Every order the ticket sends, BUY legs first.
    pub fn ticket_reqs(&self, t: &Ticket) -> Vec<OrderReq> {
        let mut main = Self::ticket_req(t);
        let Some(h) = self.hedge_plan(t) else { return vec![main] };
        let hedge = OrderReq {
            symbol: h.contract.symbol.clone(),
            token: h.contract.token,
            lot: h.contract.lot,
            is_buy: !t.is_buy,
            qty: main.qty,
            market: true, // the wing goes at market (Kite protection) so the spread isn't left half-done
            price: 0.0,
            hedged: true,
        };
        main.hedged = true;
        if t.is_buy { vec![main, hedge] } else { vec![hedge, main] }
    }

    /// Key that changes whenever the ticket's order changes.
    fn ticket_key(&self, t: &Ticket) -> String {
        let h = self.hedge_plan(t).map(|h| h.contract.symbol).unwrap_or_default();
        format!("{}|{}|{}|{}|{}|{h}", t.contract.symbol, t.is_buy, t.lots, t.market, t.price)
    }

    /// Lots ceiling per order for the index on screen.
    pub fn max_lots(&self) -> u32 {
        self.trade.guards.max_lots.unwrap_or(crate::idx().max_lots).max(1)
    }

    /// Refuse a NEW position that needs more capital than is free. `None` = OK (or funds unknown yet).
    pub fn capital_check(&self, need: f64, exact: bool) -> Option<String> {
        let avail = self.available_funds()?;
        (need > avail).then(|| {
            format!(
                "🛑 needs {} {} but only {} is available — fewer lots ({{ = −100, [ = −10, − = −1)",
                crate::ui::inr(need),
                if exact { "(Kite's margin)" } else { "(estimate)" },
                crate::ui::inr(avail.max(0.0))
            )
        })
    }

    /// Paper: margin a short option roughly needs (SPAN + exposure ≈ 11% of the index value).
    fn rough_short_margin(&self, qty: u32) -> f64 {
        self.spot * qty as f64 * 0.11
    }

    /// Funds still free: Kite's number when live; paper = capital − premium paid for longs
    /// − rough margin for shorts + realised/unrealised P&L.
    pub fn available_funds(&self) -> Option<f64> {
        if !self.trade.paper {
            return self.trade.funds;
        }
        let blocked: f64 = self
            .trade
            .positions
            .iter()
            .map(|p| if p.qty > 0 { p.qty as f64 * p.avg() } else { self.rough_short_margin(p.qty.unsigned_abs() as u32) })
            .sum();
        Some(self.trade.paper_capital - blocked + self.day_pnl())
    }

    /// Capital this ticket needs, and whether it's Kite's exact figure (true) or an estimate.
    pub fn ticket_capital(&self, t: &Ticket) -> (f64, bool) {
        if let Some((key, need)) = &self.trade.margin_quote {
            if *key == self.ticket_key(t) {
                return (*need, true);
            }
        }
        let req = Self::ticket_req(t);
        let price = if req.price > 0.0 { req.price } else { self.ticks.get(&req.token).map(|x| x.ltp).unwrap_or(0.0) };
        match self.hedge_plan(t) {
            // hedged: about the most it can lose (+10% for a sell spread's margin); debit = the debit
            Some(h) if t.is_buy => (h.max_loss, false),
            Some(h) => (h.max_loss * 1.1, false),
            None if req.is_buy => (price * req.qty as f64, false),
            None => (self.rough_short_margin(req.qty), false),
        }
    }

    /// Live: ask Kite for the ticket's exact margin whenever the ticket changes.
    pub fn request_margin(&mut self) {
        let Some(t) = &self.trade.ticket else { return };
        let Some(cmd) = &self.trade.cmd else { return };
        let key = self.ticket_key(t);
        if key != self.trade.margin_asked {
            self.trade.margin_asked = key.clone();
            let _ = cmd.send(Command::Margin(key, self.ticket_reqs(t)));
        }
    }

    pub fn ticket_req(t: &Ticket) -> OrderReq {
        OrderReq {
            symbol: t.contract.symbol.clone(),
            token: t.contract.token,
            lot: t.contract.lot,
            is_buy: t.is_buy,
            qty: t.lots * t.contract.lot,
            market: t.market,
            price: t.price.parse().unwrap_or(0.0),
            hedged: t.exit, // an exit closes a position: it is never a naked new sell
        }
    }

    fn exit_req(&self, p: &Position) -> OrderReq {
        OrderReq {
            symbol: p.symbol.clone(),
            token: p.token,
            lot: p.lot.max(1),
            is_buy: p.qty < 0,
            qty: p.qty.unsigned_abs() as u32,
            market: true,
            price: 0.0,
            hedged: true,
        }
    }

    /// X: open an EXIT ticket for the selected option's position: MARKET by default (Tab = LIMIT
    /// at the best price on the other side), lots = the whole position (− / [ / { for part).
    /// Cursor not on a position? Your only open position is used (with several: pick one).
    pub fn ask_exit_selected(&mut self) {
        let Some(mut c) = self.selected().cloned() else { return };
        if self.position(&c.symbol).is_none_or(|p| p.qty == 0) {
            let open: Vec<Position> = self.trade.positions.iter().filter(|p| p.qty != 0 && crate::own_symbol(&p.symbol)).cloned().collect();
            match open.as_slice() {
                [p] => {
                    c = self
                        .rows
                        .iter()
                        .flat_map(|r| [r.ce.clone(), r.pe.clone()])
                        .flatten()
                        .find(|x| x.symbol == p.symbol)
                        .unwrap_or(Contract {
                            token: p.token,
                            symbol: p.symbol.clone(),
                            strike: 0.0,
                            is_call: p.symbol.ends_with("CE"),
                            lot: p.lot.max(1),
                        });
                }
                [] => {}
                many => {
                    let names: Vec<&str> = many.iter().map(|p| p.symbol.as_str()).collect();
                    self.status = format!("no position in {} — move the cursor to one of: {} (Z exits all)", c.symbol, names.join(", "));
                    return;
                }
            }
        }
        let p = match self.position(&c.symbol).filter(|p| p.qty != 0) {
            Some(p) if p.qty > 0 && self.protects_a_short(&c) => {
                self.status = format!(
                    "🛑 {} is the hedge of a short {} — exit the short first (or Z for all)",
                    c.symbol,
                    if c.is_call { "call" } else { "put" }
                );
                return;
            }
            Some(p) => p.clone(),
            None => {
                self.status = format!("no open position in {}", c.symbol);
                return;
            }
        };
        let is_buy = p.qty < 0; // short → buy back, long → sell
        let t = self.ticks.get(&c.token);
        let best = t.map(|t| if is_buy { t.asks[0].price } else { t.bids[0].price }).filter(|x| *x > 0.0);
        let price = best.or(t.map(|t| t.ltp)).unwrap_or(0.0);
        let lot = if p.lot > 0 { p.lot } else { c.lot.max(1) };
        let lots = (p.qty.unsigned_abs() as u32 / lot).max(1);
        self.trade.ticket = Some(Ticket {
            contract: c,
            is_buy,
            lots,
            market: true,
            price: format!("{price:.2}"),
            fresh: true,
            confirming: false,
            hedged: false,
            exit: true,
        });
    }

    /// Old X: exit at market straight away (kept for the GUI button).
    #[allow(dead_code)]
    pub fn ask_exit_selected_market(&mut self) {
        let Some(c) = self.selected().cloned() else { return };
        match self.position(&c.symbol).filter(|p| p.qty != 0) {
            Some(p) if p.qty > 0 && self.protects_a_short(&c) => {
                self.status = format!(
                    "🛑 {} is the hedge of a short {} — exit the short first (or Z for all)",
                    c.symbol,
                    if c.is_call { "call" } else { "put" }
                );
            }
            Some(p) => self.trade.confirm = Some(Confirm::Exit(vec![self.exit_req(p)])),
            None => self.status = format!("no open position in {}", c.symbol),
        }
    }

    /// Is there a short option of the same type (CE / PE) that this long option is hedging?
    fn protects_a_short(&self, long: &Contract) -> bool {
        self.trade.positions.iter().any(|p| {
            p.qty < 0 && self.contract_by_symbol(&p.symbol).is_some_and(|s| s.is_call == long.is_call)
        })
    }

    /// Z: exit EVERY open position at market.
    pub fn ask_exit_all(&mut self) {
        // only this index's positions: another index's contracts go to another exchange / slicing
        let reqs: Vec<OrderReq> = self.trade.positions.iter().filter(|p| p.qty != 0 && crate::own_symbol(&p.symbol)).map(|p| self.exit_req(p)).collect();
        let others = self.trade.positions.iter().filter(|p| p.qty != 0 && !crate::own_symbol(&p.symbol)).count();
        if reqs.is_empty() {
            self.status = if others > 0 { format!("no open {} positions · {others} on another index: press I to switch there", crate::idx().name) } else { "no open positions".into() };
        } else {
            self.trade.confirm = Some(Confirm::Exit(reqs));
        }
    }

    /// C: cancel the selected option's open orders (a = every open order instead).
    /// With nothing open on the selected option it asks to cancel all.
    pub fn ask_cancel_all(&mut self) {
        let sym = self.selected().map(|c| c.symbol.clone());
        let n = sym.as_ref().map(|s| self.orders.iter().filter(|o| &o.symbol == s).count()).unwrap_or(0);
        self.trade.confirm = Some(match sym {
            Some(s) if n > 0 => Confirm::CancelSymbol(s, n),
            _ => Confirm::CancelAll,
        });
    }

    /// Send orders as one sequence: all BUYs first; SELLs only once the BUYs have filled.
    pub(crate) fn submit(&mut self, mut reqs: Vec<OrderReq>) {
        for r in &reqs {
            if let Err(e) = self.check(r) {
                self.status = e;
                return;
            }
        }
        reqs.sort_by_key(|r| !r.is_buy); // buys first (stable)
        if !self.trade.paper {
            if let Some(cmd) = &self.trade.cmd {
                self.status = format!("⏳ sending {}", reqs.iter().map(|r| r.describe()).collect::<Vec<_>>().join(" → then "));
                let _ = cmd.send(Command::Sequence(reqs));
            }
            return;
        }
        // Paper: same rule — if a BUY rests unfilled, the SELLs are not sent.
        let pair = reqs.len() == 2 && reqs[0].is_buy && !reqs[1].is_buy;
        let mut all_filled = true;
        let mut filled_lots = 0u32;
        let mut msgs = Vec::new();
        for mut r in reqs {
            if !r.is_buy {
                if pair {
                    if filled_lots == 0 {
                        msgs.push(format!("⚠ {} NOT sent: the buy leg is resting unfilled (C cancels it)", r.symbol));
                        continue;
                    }
                    r.qty = r.qty.min(filled_lots * r.lot.max(1));
                } else if !all_filled {
                    msgs.push(format!("⚠ {} NOT sent: a buy leg didn't fill", r.symbol));
                    continue;
                }
            }
            let before = self.position(&r.symbol).map(|p| p.qty).unwrap_or(0);
            let (is_buy, qty, lot, sym) = (r.is_buy, r.qty, r.lot.max(1), r.symbol.clone());
            self.paper_execute(r);
            msgs.push(self.status.clone());
            if is_buy {
                let got = (self.position(&sym).map(|p| p.qty).unwrap_or(0) - before).max(0) as u32;
                filled_lots = got / lot;
                all_filled &= got >= qty;
            }
        }
        self.status = msgs.join(" · ");
    }


    fn run_confirm(&mut self, c: Confirm) {
        match c {
            Confirm::Exit(reqs) => self.submit(reqs),
            Confirm::Strategy(name, reqs, _) => {
                self.submit(reqs);
                if !self.status.starts_with('🔒') && !self.status.starts_with('🛑') {
                    self.status = format!("{name}: {}", self.status);
                }
            }
            Confirm::CancelSymbol(sym, _) => {
                if self.trade.paper {
                    let n = self.orders.iter().filter(|o| o.symbol == sym).count();
                    self.orders.retain(|o| o.symbol != sym);
                    self.status = format!("🧹 cancelled {n} paper orders on {sym}");
                } else if let Some(cmd) = &self.trade.cmd {
                    self.status = format!("⏳ cancelling open orders on {sym}…");
                    let _ = cmd.send(Command::CancelSymbol(sym));
                }
            }
            Confirm::CancelAll => {
                if self.trade.paper {
                    let n = self.orders.len();
                    self.orders.clear();
                    self.status = format!("🧹 cancelled {n} paper orders");
                } else if let Some(cmd) = &self.trade.cmd {
                    self.status = "⏳ cancelling all open orders…".into();
                    let _ = cmd.send(Command::CancelAll);
                }
            }
        }
    }

    /// Keys while the ticket or a confirm box is open. Returns true if the key was used.
    pub fn trade_key(&mut self, code: KeyCode) -> bool {
        if let Some(c) = self.trade.confirm.take() {
            if matches!(c, Confirm::CancelSymbol(..)) && matches!(code, KeyCode::Char('a') | KeyCode::Char('A')) {
                self.run_confirm(Confirm::CancelAll);
            } else if matches!(code, KeyCode::Char('y') | KeyCode::Char('Y')) {
                self.run_confirm(c);
            } else {
                self.status = "cancelled — nothing sent".into();
            }
            return true;
        }
        let Some(mut t) = self.trade.ticket.take() else { return false };

        if t.confirming {
            match code {
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    let (need, exact) = self.ticket_capital(&t);
                    if let Some(e) = (!t.exit).then(|| self.capital_check(need, exact)).flatten() {
                        self.status = e;
                        t.confirming = false;
                        self.trade.ticket = Some(t);
                        return true;
                    }
                    let reqs = self.ticket_reqs(&t);
                    self.submit(reqs);
                    return true; // ticket closes
                }
                KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('N') => t.confirming = false,
                _ => {}
            }
            self.trade.ticket = Some(t);
            return true;
        }

        let tick = 0.05;
        let nudge = |text: &str, by: f64| format!("{:.2}", (text.parse::<f64>().unwrap_or(0.0) + by).max(tick));
        match code {
            KeyCode::Esc => return true, // closes the ticket
            KeyCode::Tab => t.market = !t.market,
            KeyCode::Char('B') | KeyCode::Char('S') | KeyCode::Char('h') | KeyCode::Char('H') if t.exit => {
                self.status = "exit ticket: side and hedge are fixed by your position (Tab = LIMIT ⇄ MARKET)".into();
            }
            KeyCode::Char('B') => {
                t.is_buy = true;
                t.hedged = self.trade.hedge_buys;
            }
            KeyCode::Char('S') => {
                t.is_buy = false;
                t.hedged = true; // sells are always hedged
            }
            KeyCode::Char('h') | KeyCode::Char('H') if t.is_buy => {
                t.hedged = !t.hedged;
                self.trade.hedge_buys = t.hedged; // remembered for the next BUY ticket
            }
            KeyCode::Char('+') | KeyCode::Char('=') => t.lots = (t.lots + 1).min(self.max_lots()),
            KeyCode::Char('-') => t.lots = t.lots.saturating_sub(1).max(1),
            KeyCode::Char(']') => t.lots = (t.lots + 10).min(self.max_lots()),
            KeyCode::Char('[') => t.lots = t.lots.saturating_sub(10).max(1),
            KeyCode::Char('}') => t.lots = (t.lots + 100).min(self.max_lots()),
            KeyCode::Char('{') => t.lots = t.lots.saturating_sub(100).max(1),
            KeyCode::Up => {
                t.price = nudge(&t.price, tick);
                t.fresh = false;
            }
            KeyCode::Down => {
                t.price = nudge(&t.price, -tick);
                t.fresh = false;
            }
            KeyCode::Char(ch) if ch.is_ascii_digit() || ch == '.' => {
                if t.fresh {
                    t.price.clear();
                    t.fresh = false;
                }
                t.price.push(ch);
                t.market = false;
            }
            KeyCode::Backspace => {
                t.price.pop();
                t.fresh = false;
            }
            KeyCode::Enter => {
                let reqs = self.ticket_reqs(&t);
                if t.hedged && reqs.len() < 2 {
                    self.status = "🛑 no hedge strike with a price in the chain — can't build the spread".into();
                } else {
                    let (need, exact) = self.ticket_capital(&t);
                    match reqs.iter().try_for_each(|r| self.check(r)) {
                        Ok(()) => match (!t.exit).then(|| self.capital_check(need, exact)).flatten() {
                            Some(e) => self.status = e,
                            None => t.confirming = true,
                        },
                        Err(e) => self.status = e,
                    }
                }
            }
            _ => {}
        }
        self.trade.ticket = Some(t);
        true
    }

    // ───────────── paper broker (demo / tour) ─────────────

    fn paper_execute(&mut self, r: OrderReq) {
        let Some(t) = self.ticks.get(&r.token).cloned() else {
            self.status = "no price yet for that option".into();
            return;
        };
        let book = if r.is_buy { &t.asks } else { &t.bids };
        let best = book[0].price;
        let crosses = best > 0.0 && (r.market || if r.is_buy { best <= r.price } else { best >= r.price });
        if !crosses {
            // Rests in the book until the market comes to it (checked on every tick).
            self.orders.push(MyOrder {
                symbol: r.symbol.clone(),
                is_buy: r.is_buy,
                qty: r.qty,
                pending: r.qty,
                price: r.price,
                trigger: 0.0,
                status: "OPEN".into(),
            });
            self.status = format!("📄 PAPER order resting: {}", r.describe());
            return;
        }
        // Walk the book like a real marketable order would.
        let (avg, filled, levels) = sweep(book, r.qty);
        let avg = if r.market { avg } else if r.is_buy { avg.min(r.price) } else { avg.max(r.price) };
        self.apply_fill(&r, filled, avg);
        let short = if filled < r.qty { format!(" ⚠ only {filled} of {} filled (top-5 dry)", r.qty) } else { String::new() };
        self.status = format!(
            "📄 PAPER {} {} lots {} @ {avg:.2} ({levels} lvl){short}",
            if r.is_buy { "BOUGHT" } else { "SOLD" },
            filled / r.lot.max(1),
            r.symbol
        );
    }

    fn apply_fill(&mut self, r: &OrderReq, qty: u32, price: f64) {
        if qty == 0 {
            return;
        }
        let i = match self.trade.positions.iter().position(|p| p.symbol == r.symbol) {
            Some(i) => i,
            None => {
                self.trade.positions.push(Position { symbol: r.symbol.clone(), token: r.token, lot: r.lot, ..Default::default() });
                self.trade.positions.len() - 1
            }
        };
        let p = &mut self.trade.positions[i];
        let (q, v) = (qty as i64, qty as f64 * price);
        if r.is_buy {
            p.qty += q;
            p.buy_qty += q;
            p.buy_value += v;
        } else {
            p.qty -= q;
            p.sell_qty += q;
            p.sell_value += v;
        }
        p.last_price = price;
        let c = self.contract_by_symbol(&r.symbol);
        self.journal(&crate::review::Entry::Fill {
            t: crate::now().timestamp(),
            symbol: r.symbol.clone(),
            strike: c.as_ref().map(|c| c.strike).unwrap_or(0.0),
            is_call: c.map(|c| c.is_call).unwrap_or(r.symbol.ends_with("CE")),
            is_buy: r.is_buy,
            qty,
            lot: r.lot,
            price,
        });
    }

    /// Paper only: fill resting limit orders the market has reached.
    pub fn paper_fill_check(&mut self) {
        if !self.trade.paper {
            return;
        }
        let mut filled = Vec::new();
        for (i, o) in self.orders.iter().enumerate() {
            let Some(c) = self.contract_by_symbol(&o.symbol) else { continue };
            let Some(t) = self.ticks.get(&c.token) else { continue };
            let hit = if o.is_buy {
                t.asks[0].price > 0.0 && t.asks[0].price <= o.price
            } else {
                t.bids[0].price > 0.0 && t.bids[0].price >= o.price
            };
            if hit {
                filled.push((i, c));
            }
        }
        for (i, c) in filled.into_iter().rev() {
            let o = self.orders.remove(i);
            let r = OrderReq { symbol: o.symbol, token: c.token, lot: c.lot, is_buy: o.is_buy, qty: o.pending, market: false, price: o.price, hedged: true };
            self.apply_fill(&r, r.qty, r.price);
            self.status = format!("📄 PAPER limit filled: {}", r.describe());
        }
    }
}

#[cfg(test)]
mod hedge_tests {
    use super::*;
    use crate::{kite, Level, Tick};

    /// Demo chain at spot 25960 with smooth, two-sided prices on every strike.
    fn app() -> App {
        let (expiry, contracts, _) = kite::demo_chain();
        let mut app = App::new("DEMO", expiry, contracts.clone(), 25_960.0);
        for c in &contracts {
            let dist = (c.strike - app.spot) * if c.is_call { 1.0 } else { -1.0 };
            let p = ((-dist).max(0.0) + 120.0 * (-dist.max(0.0) / 160.0).exp()).max(0.5);
            let lvl = |price: f64| [Level { price, qty: 50_000, orders: 10 }; 5];
            app.ticks.insert(c.token, Tick { token: c.token, ltp: p, bids: lvl(p - 0.05), asks: lvl(p + 0.05), ..Default::default() });
        }
        app
    }
    fn ticket(app: &App, strike: f64, call: bool, is_buy: bool, hedged: bool) -> Ticket {
        let c = app.contract_at(strike, call).unwrap();
        Ticket { contract: c, is_buy, lots: 2, market: true, price: "0".into(), fresh: true, confirming: false, hedged, exit: false }
    }

    #[test]
    fn ticket_shows_the_hedge() {
        let mut app = app();
        app.trade.ticket = Some(ticket(&app, 26_500.0, true, false, true));
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 46)).unwrap();
        term.draw(|f| crate::ui::draw(f, &app)).unwrap();
        let b = term.backend().buffer().clone();
        let s: String = (0..b.area.height).map(|y| (0..b.area.width).map(|x| b[(x, y)].symbol().to_string()).collect::<String>() + "\n").collect();
        let box_: String = s.lines().filter(|l| l.contains('│') && (l.contains("HEDGE") || l.contains("Spread") || l.contains("expiry") || l.contains("Why") || l.contains("SELL") || l.contains("Capital"))).map(|l| l.to_string() + "\n").collect();
        println!("{box_}");
        assert!(s.contains("HEDGE BUY") && s.contains("26800CE"));
    }

    #[test]
    fn hedge_width_follows_distance() {
        let app = app();
        // far OTM call 26500 (540 pts out) → 300 away = 26800, like a trader would pick
        let h = app.hedge_plan(&ticket(&app, 26_500.0, true, false, true)).unwrap();
        assert_eq!(h.contract.strike, 26_800.0);
        // near ATM put 25950 → close hedge 150 below
        let h = app.hedge_plan(&ticket(&app, 25_950.0, false, false, true)).unwrap();
        assert_eq!(h.contract.strike, 25_800.0);
        assert!(h.net > 0.0 && h.max_loss > 0.0 && (h.max_profit + h.max_loss - h.width * 130.0).abs() < 1.0);
        // hedged BUY: sell a further-OTM call, same rule
        let h = app.hedge_plan(&ticket(&app, 26_100.0, true, true, true)).unwrap();
        assert_eq!(h.contract.strike, 26_300.0);
    }

    #[test]
    fn sells_are_hedged_bought_first_and_naked_sells_blocked() {
        let mut app = app();
        // a naked opening sell is refused by the guard
        let t = ticket(&app, 26_500.0, true, false, false);
        assert!(app.check(&App::ticket_req(&t)).is_err());
        // the hedged ticket: BUY 26800 first, then SELL 26500, same qty
        let t = ticket(&app, 26_500.0, true, false, true);
        let reqs = app.ticket_reqs(&t);
        assert_eq!(reqs.len(), 2);
        assert!(reqs[0].is_buy && reqs[0].symbol.contains("26800") && !reqs[1].is_buy && reqs[1].qty == reqs[0].qty);
        app.submit(reqs);
        let q = |app: &App, s: &str| app.trade.positions.iter().find(|p| p.symbol.contains(s)).map(|p| p.qty).unwrap_or(0);
        assert_eq!((q(&app, "26800CE"), q(&app, "26500CE")), (130, -130), "{}", app.status);
        // the hedge can't be exited alone while the short is open
        let hedge = app.contract_at(26_800.0, true).unwrap();
        assert!(app.protects_a_short(&hedge));
        // exit all: the buy-back goes first, then the hedge is sold
        app.ask_exit_all();
        app.trade_key(KeyCode::Char('y'));
        assert_eq!((q(&app, "26800CE"), q(&app, "26500CE")), (0, 0), "{}", app.status);
    }

    #[test]
    fn exit_ticket_limit_rests_then_cancel_selected_then_market_exit() {
        let mut app = app();
        let q = |app: &App| app.trade.positions.iter().find(|p| p.symbol.contains("26100CE")).map(|p| p.qty).unwrap_or(0);
        app.submit(app.ticket_reqs(&ticket(&app, 26_100.0, true, true, false)));
        assert_eq!(q(&app), 130, "{}", app.status);
        app.sel = app.rows.iter().position(|r| r.strike == 26_100.0).unwrap();
        app.sel_call = true;
        // X opens an EXIT ticket: SELL, MARKET, whole position, no hedge; Tab → LIMIT
        app.ask_exit_selected();
        let t = app.trade.ticket.as_ref().expect("exit ticket");
        assert!(t.exit && !t.is_buy && t.market && t.lots == 2 && !t.hedged);
        app.trade_key(KeyCode::Tab);
        let t = app.trade.ticket.as_mut().unwrap();
        assert!(!t.market);
        t.price = "999.00".into(); // far above the bid: must rest
        app.trade_key(KeyCode::Enter);
        app.trade_key(KeyCode::Char('y'));
        assert_eq!((q(&app), app.orders.len()), (130, 1), "{}", app.status);
        // C on the selected option cancels just its orders
        app.ask_cancel_all();
        assert!(matches!(app.trade.confirm, Some(Confirm::CancelSymbol(_, 1))));
        app.trade_key(KeyCode::Char('y'));
        assert!(app.orders.is_empty(), "{}", app.status);
        // X → Enter → y (MARKET) closes it
        app.ask_exit_selected();
        app.trade_key(KeyCode::Enter);
        app.trade_key(KeyCode::Char('y'));
        assert_eq!(q(&app), 0, "{}", app.status);
    }
}

#[cfg(test)]
mod size_and_capital_tests {
    use crate::{kite, App, Level, Tick};
    use ratatui::crossterm::event::KeyCode;

    fn app() -> App {
        let (expiry, contracts, _) = kite::demo_chain();
        let mut app = App::new("DEMO", expiry, contracts, 25_960.0);
        app.trade.paper = true;
        app.trade.guards.trading_on = true;
        app.trade.guards.max_lots = None;
        let cs: Vec<_> = app.rows.iter().flat_map(|r| [r.ce.clone(), r.pe.clone()]).flatten().collect();
        for c in cs {
            let p = 100.0;
            let lvl = |price: f64| [Level { price, qty: 500_000, orders: 10 }; 5];
            app.ticks.insert(c.token, Tick { token: c.token, ltp: p, bids: lvl(p - 0.05), asks: lvl(p + 0.05), ..Default::default() });
        }
        app
    }

    #[test]
    fn hundred_lot_keys_ceiling_and_capital() {
        let mut app = app();
        assert_eq!(app.max_lots(), 1_000, "NIFTY default ceiling");
        app.lots = 1;
        for _ in 0..15 {
            app.trade_key(KeyCode::Char('}')); // no ticket open: nothing consumed
        }
        // ticket: } = +100, capped at the ceiling
        app.trade.hedge_buys = false;
        app.open_ticket(true);
        assert!(app.trade.ticket.is_some(), "a strike is selected");
        for _ in 0..15 {
            app.trade_key(KeyCode::Char('}'));
        }
        assert_eq!(app.trade.ticket.as_ref().unwrap().lots, 1_000);
        app.trade_key(KeyCode::Char('{'));
        assert_eq!(app.trade.ticket.as_ref().unwrap().lots, 900);
        // 900 lots × 65 × ₹100 ≈ ₹58.5 L > ₹26 L paper capital → refused at review
        app.trade_key(KeyCode::Enter);
        assert!(!app.trade.ticket.as_ref().unwrap().confirming && app.status.contains("needs"), "{}", app.status);
        // 300 lots ≈ ₹19.5 L fits
        for _ in 0..6 {
            app.trade_key(KeyCode::Char('{'));
        }
        app.trade_key(KeyCode::Enter);
        assert!(app.trade.ticket.as_ref().unwrap().confirming, "{}", app.status);
    }
}

#[cfg(test)]
mod exit_key_tests {
    use crate::{kite, App};

    #[test]
    fn x_fills_the_whole_position_at_market_even_off_the_strike() {
        let (expiry, contracts, _) = kite::demo_chain();
        let mut app = App::new("DEMO", expiry, contracts, 25_960.0);
        let atm = app.atm_index();
        let c = app.rows[atm].ce.clone().unwrap();
        app.trade.positions.push(super::Position { symbol: c.symbol.clone(), token: c.token, lot: c.lot, qty: 271 * c.lot as i64, ..Default::default() });
        app.sel = 0; // cursor on another strike
        app.ask_exit_selected();
        let t = app.trade.ticket.as_ref().expect("exit ticket opens for the only position");
        assert!(t.exit && t.market && !t.is_buy, "sell to close, at market");
        assert_eq!(t.lots, 271);
        assert_eq!(t.contract.symbol, c.symbol);
    }
}

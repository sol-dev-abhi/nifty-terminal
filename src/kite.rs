//! kite.rs — everything that talks to the outside world.
//!
//!   * REST (https://api.kite.trade): login, NIFTY spot, instrument list, your orders
//!   * WebSocket (wss://ws.kite.trade): live ticks with 5-level market depth
//!   * Demo feed: a fake market so you can run the terminal without an API key
//!
//! Every function here only *sends* `Event`s into a channel. The UI (main.rs) reads
//! that channel. This is the classic Rust "producer / consumer" pattern: no shared
//! mutable state, no locks.
//!
//! Orders: only `run_trader` sends orders, and only when trade.rs hands it a `Command`
//! (after your confirmation and the safety guards). Everything else here is read-only.

use crate::trade::{Command, OrderReq, Position};
use crate::{idx, pts};
use crate::{Bar, Contract, Event, Level, MyOrder, Tick};
use anyhow::{anyhow, Context, Result};
use futures_util::{SinkExt, StreamExt};
use rand::{rngs::StdRng, Rng, SeedableRng};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, time::Duration};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio_tungstenite::{connect_async, tungstenite::Message};

const API: &str = "https://api.kite.trade";
const TOKEN_FILE: &str = ".kite_token";
/// Kite's instrument token for the NIFTY 50 index.


// ───────────────────────────── credentials & REST ─────────────────────────────

#[derive(Clone)]
pub struct Creds {
    pub api_key: String,
    pub access_token: String,
}

impl Creds {
    /// API key comes from .env, the daily access token from `.kite_token` (written by `login`).
    pub fn load() -> Result<Self> {
        let api_key = std::env::var("KITE_API_KEY").context("KITE_API_KEY missing — run `nifty-terminal setup` (or copy .env.example to .env)")?;
        let access_token = std::env::var("KITE_ACCESS_TOKEN")
            .ok()
            .or_else(|| std::fs::read_to_string(TOKEN_FILE).ok().map(|s| s.trim().to_string()))
            .context("No access token yet — run: cargo run -- login")?;
        Ok(Self { api_key, access_token })
    }

    fn auth_header(&self) -> String {
        format!("token {}:{}", self.api_key, self.access_token)
    }
}

/// One HTTP client for every Kite call, with time limits: on a bad network a request fails
/// after a while instead of hanging forever (which froze order polling and the order queue).
fn http() -> &'static reqwest::Client {
    static C: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(20))
            .tcp_keepalive(Duration::from_secs(15))
            .pool_idle_timeout(Duration::from_secs(30))
            .build()
            .unwrap_or_default()
    })
}

/// A network failure (no connection / no reply), as opposed to Kite saying no.
pub fn is_network(e: &anyhow::Error) -> bool {
    e.chain().any(|c| c.downcast_ref::<reqwest::Error>().is_some_and(|r| r.is_timeout() || r.is_connect() || r.is_request()))
}

/// What an order error means for you: Kite said no / never sent / sent but no answer.
fn order_error(e: &anyhow::Error) -> String {
    let timeout = e.chain().any(|c| c.downcast_ref::<reqwest::Error>().is_some_and(|r| r.is_timeout()));
    let connect = e.chain().any(|c| c.downcast_ref::<reqwest::Error>().is_some_and(|r| r.is_connect()));
    if connect {
        format!("NOT sent (no connection to Kite: {e:#})")
    } else if timeout {
        "⚠ NO REPLY from Kite (network) — it MAY have been placed: check orders / positions before trying again".to_string()
    } else {
        format!("rejected — {e:#}")
    }
}

async fn get(creds: &Creds, path: &str) -> Result<reqwest::Response> {
    let res = http()
        .get(format!("{API}{path}"))
        .header("X-Kite-Version", "3")
        .header("Authorization", creds.auth_header())
        .send()
        .await?;
    if !res.status().is_success() {
        let status = res.status();
        let body = res.text().await.unwrap_or_default();
        return Err(anyhow!("GET {path} → {status}: {body}"));
    }
    Ok(res)
}

/// POST / DELETE with the same headers; turns Kite's {"status":"error","message":…} into an Err.
async fn send(creds: &Creds, req: reqwest::RequestBuilder) -> Result<serde_json::Value> {
    let res = req.header("X-Kite-Version", "3").header("Authorization", creds.auth_header()).send().await?;
    let v: serde_json::Value = res.json().await?;
    if v["status"] == "error" {
        return Err(anyhow!("{}", v["message"].as_str().unwrap_or("unknown error")));
    }
    Ok(v)
}

/// Product for new orders: NRML (carry forward) unless KITE_PRODUCT=MIS in .env.
fn product() -> String {
    std::env::var("KITE_PRODUCT").unwrap_or_else(|_| "NRML".into())
}

/// Kite's autoslice splits an order into freeze-size pieces, up to a limited number of slices; a
/// bigger order is sent as several autoslice orders of at most `SLICES` × freeze qty each.
/// 50 = Kite's own maximum: NIFTY 50 × 1,755 = 87,750 qty = 1,350 lots per order.
const SLICES: u32 = 50;

/// Quantities to send for `qty`: pieces of at most SLICES × freeze, each a whole number of lots.
pub fn order_parts(qty: u32, lot: u32, freeze: u32) -> Vec<u32> {
    let lot = lot.max(1);
    let chunk = (freeze * SLICES / lot).max(1) * lot;
    let mut out = Vec::new();
    let mut left = qty;
    while left > 0 {
        let q = left.min(chunk);
        out.push(q);
        left -= q;
    }
    out
}

pub async fn place_order(creds: &Creds, r: &OrderReq) -> Result<String> {
    let parts = order_parts(r.qty, r.lot, idx().freeze);
    if parts.len() <= 1 {
        return place_one(creds, r).await;
    }
    let mut ids = Vec::new();
    for q in parts {
        let part = OrderReq { qty: q, ..r.clone() };
        match place_one(creds, &part).await {
            Ok(id) => ids.push(id),
            Err(e) if ids.is_empty() => return Err(e),
            // keep the cause (network / Kite) so the message can say what it means
            Err(e) => return Err(e.context(format!("after {} part(s) were sent: {}", ids.len(), ids.join(", ")))),
        }
    }
    Ok(ids.join(", "))
}

async fn place_one(creds: &Creds, r: &OrderReq) -> Result<String> {
    let mut form: Vec<(&str, String)> = vec![
        ("tradingsymbol", r.symbol.clone()),
        ("exchange", idx().fo.into()),
        ("transaction_type", if r.is_buy { "BUY" } else { "SELL" }.into()),
        ("order_type", if r.market { "MARKET" } else { "LIMIT" }.into()),
        ("quantity", r.qty.to_string()),
        ("product", product()),
        ("validity", "DAY".into()),
    ];
    if r.market {
        form.push(("market_protection", "-1".into())); // Kite's automatic price protection
    } else {
        form.push(("price", format!("{:.2}", r.price)));
    }
    if r.qty > idx().freeze {
        form.push(("autoslice", "true".into())); // Kite splits it under the freeze limit
    }
    let v = send(creds, http().post(format!("{API}/orders/regular")).form(&form)).await?;
    Ok(v["data"]["order_id"].as_str().unwrap_or("?").to_string())
}

/// Cancel every order that is still open or waiting for a trigger.
pub async fn cancel_all(creds: &Creds) -> Result<usize> {
    cancel_where(creds, None).await
}

/// Cancel open orders, only those of `symbol` when given.
pub async fn cancel_where(creds: &Creds, symbol: Option<&str>) -> Result<usize> {
    let v: serde_json::Value = get(creds, "/orders").await?.json().await?;
    let mut n = 0;
    for o in v["data"].as_array().into_iter().flatten() {
        if symbol.is_some_and(|s| o["tradingsymbol"].as_str() != Some(s)) {
            continue;
        }
        if matches!(o["status"].as_str(), Some("OPEN" | "TRIGGER PENDING")) {
            let (id, variety) = (o["order_id"].as_str().unwrap_or(""), o["variety"].as_str().unwrap_or("regular"));
            send(creds, http().delete(format!("{API}/orders/{variety}/{id}"))).await?;
            n += 1;
        }
    }
    Ok(n)
}

/// What Kite says these orders need together (basket margin, so a hedged spread gets its
/// margin benefit): premium + charges for buys, SPAN + exposure for sells.
pub async fn order_margin(creds: &Creds, reqs: &[OrderReq]) -> Result<f64> {
    let body: Vec<serde_json::Value> = reqs
        .iter()
        .map(|r| {
            serde_json::json!({
                "exchange": idx().fo,
                "tradingsymbol": r.symbol,
                "transaction_type": if r.is_buy { "BUY" } else { "SELL" },
                "variety": "regular",
                "product": product(),
                "order_type": if r.market { "MARKET" } else { "LIMIT" },
                "quantity": r.qty,
                "price": if r.market { 0.0 } else { r.price },
                "trigger_price": 0,
            })
        })
        .collect();
    if body.len() == 1 {
        let v = send(creds, http().post(format!("{API}/margins/orders")).json(&body)).await?;
        return v["data"][0]["total"].as_f64().ok_or_else(|| anyhow!("no margin in reply"));
    }
    let v = send(creds, http().post(format!("{API}/margins/basket?consider_positions=true")).json(&body)).await?;
    v["data"]["final"]["total"].as_f64().ok_or_else(|| anyhow!("no basket margin in reply"))
}

/// Today's executed trades (read-only): (unix t, symbol, is_call, is_buy, qty, lot, price).
/// Lot is filled from the index (Kite trades don't carry it).
pub async fn trades(creds: &Creds) -> Result<Vec<(i64, String, bool, bool, u32, u32, f64)>> {
    let v: serde_json::Value = get(creds, "/trades").await?.json().await?;
    Ok(v["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| t["exchange"] == idx().fo)
        .filter_map(|t| {
            let sym = t["tradingsymbol"].as_str()?.to_string();
            let ts = t["fill_timestamp"].as_str().or(t["exchange_timestamp"].as_str())?;
            let at = chrono::NaiveDateTime::parse_from_str(ts, "%Y-%m-%d %H:%M:%S").ok()?.and_utc().timestamp() - 19_800;
            Some((
                at,
                sym.clone(),
                sym.ends_with("CE"),
                t["transaction_type"] == "BUY",
                t["quantity"].as_u64()? as u32,
                idx().lot,
                t["average_price"].as_f64()?,
            ))
        })
        .collect())
}

/// Net quantity Kite shows for one symbol right now.
async fn net_qty(creds: &Creds, symbol: &str) -> Result<i64> {
    Ok(positions(creds).await?.iter().find(|p| p.symbol == symbol).map(|p| p.qty).unwrap_or(0))
}

/// Place BUYs first and wait (up to 60 s) until Kite's positions show them filled; only then
/// send the SELLs. A 2-leg spread sells only as many lots as the buy leg got; with more legs
/// (exit all) the sells go only if every buy filled completely. Nothing is retried.
async fn place_sequence(creds: &Creds, reqs: Vec<OrderReq>, tx: &UnboundedSender<Event>) -> String {
    let say = |m: String| {
        let _ = tx.send(Event::Status(m));
    };
    let pair = reqs.len() == 2 && reqs[0].is_buy && !reqs[1].is_buy;
    let (buys, sells): (Vec<_>, Vec<_>) = reqs.into_iter().partition(|r| r.is_buy);
    let mut all_filled = true;
    let mut filled_lots = 0u32;
    for b in &buys {
        let before = if sells.is_empty() {
            0
        } else {
            match net_qty(creds, &b.symbol).await {
                Ok(q) => q,
                Err(e) => return format!("❌ couldn't read positions before {}: {e} — nothing sent", b.symbol),
            }
        };
        match place_order(creds, b).await {
            Ok(id) => say(format!("✅ sent {} → order {id}{}", b.describe(), if sells.is_empty() { "" } else { " · waiting for the fill…" })),
            Err(e) => {
                return format!("❌ {}: {}{}", b.describe(), order_error(&e), if sells.is_empty() { "" } else { " · SELL legs NOT sent" });
            }
        }
        if sells.is_empty() {
            continue;
        }
        let mut got = 0i64;
        for _ in 0..60 {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            if let Ok(q) = net_qty(creds, &b.symbol).await {
                got = q - before;
                if got >= b.qty as i64 {
                    break;
                }
            }
        }
        let got = got.clamp(0, b.qty as i64) as u32;
        filled_lots = got / b.lot.max(1);
        all_filled &= got >= b.qty;
    }
    let mut out = Vec::new();
    for mut s in sells {
        if pair {
            if filled_lots == 0 {
                out.push(format!("⚠ {} NOT sent: the buy leg hasn't filled in 60 s (C cancels it)", s.symbol));
                continue;
            }
            s.qty = s.qty.min(filled_lots * s.lot.max(1));
        } else if !all_filled {
            out.push(format!("⚠ {} NOT sent: a buy leg didn't fill completely in 60 s", s.symbol));
            continue;
        }
        out.push(match place_order(creds, &s).await {
            Ok(id) => format!("✅ sent {} → order {id}", s.describe()),
            Err(e) => format!("❌ {}: {}", s.describe(), order_error(&e)),
        });
    }
    if out.is_empty() { "✅ done".into() } else { out.join(" · ") }
}

/// The index's 1-minute candles for the last `days` days: (IST date, t, high, low, close).
pub async fn index_minutes(creds: &Creds, days: i64) -> Result<Vec<(String, i64, f64, f64, f64)>> {
    let now = crate::now();
    let from = (now - chrono::Duration::days(days)).format("%Y-%m-%d%%2009:15:00");
    let to = now.format("%Y-%m-%d%%20%H:%M:%S");
    let path = format!("/instruments/historical/{}/minute?from={from}&to={to}", idx().spot_token);
    let v: serde_json::Value = get(creds, &path).await?.json().await?;
    if v["status"] == "error" {
        return Err(anyhow!("{}", v["message"].as_str().unwrap_or("historical data error")));
    }
    Ok(v["data"]["candles"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let ts = c[0].as_str()?;
            let t = chrono::DateTime::parse_from_str(ts, "%Y-%m-%dT%H:%M:%S%z").ok()?.timestamp();
            Some((ts[..10].to_string(), t, c[2].as_f64()?, c[3].as_f64()?, c[4].as_f64()?))
        })
        .collect())
}

/// Warm-up for the chart indicators: NIFTY 1-minute candles of the last few sessions.
pub async fn load_spot_bars(creds: Creds, tx: UnboundedSender<Event>) {
    let mut r = index_minutes(&creds, 5).await;
    for wait in [3, 10, 30] {
        if r.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_secs(wait)).await; // network blip: try again
        r = index_minutes(&creds, 5).await;
    }
    match r {
        Ok(c) => {
            let bars = c.into_iter().map(|(_, t, h, l, c)| crate::Bar { t, o: c, h, l, c, ..Default::default() }).collect();
            let _ = tx.send(Event::SpotBars(bars));
        }
        Err(e) => {
            let _ = tx.send(Event::Status(format!("indicator history: {e} (indicators warm up during the day)")));
        }
    }
}

/// 45 days of 1-minute candles for the EMA view (a 200 EMA on 15-min candles needs weeks).
/// Waits first, so it never delays the option history at start. If it fails, the view keeps
/// using the saved days.
pub async fn load_ema_hist(creds: Creds, tx: UnboundedSender<Event>) {
    for wait in [20, 30, 60, 120] {
        tokio::time::sleep(Duration::from_secs(wait)).await;
        let Ok(c) = index_minutes(&creds, 45).await else { continue };
        let bars: Vec<crate::Bar> = c.into_iter().map(|(_, t, h, l, c)| crate::Bar { t, o: c, h, l, c, ..Default::default() }).collect();
        let today = crate::now().format("%Y-%m-%d").to_string();
        let h = crate::emaview::Hist::new(&bars, &today, true);
        if !h.is_empty() {
            let _ = tx.send(Event::EmaHist(std::sync::Arc::new(h)));
            return;
        }
    }
}

/// 1-minute candles of any instrument for the last `days` days (max 60 per Kite request):
/// (IST date, unix t, open, high, low, close, volume).
pub async fn candles(creds: &Creds, token: u32, days: i64) -> Result<Vec<(String, i64, f64, f64, f64, f64, u64)>> {
    let now = crate::now();
    let from = (now - chrono::Duration::days(days)).format("%Y-%m-%d%%2009:15:00");
    let to = now.format("%Y-%m-%d%%20%H:%M:%S");
    let v: serde_json::Value = get(creds, &format!("/instruments/historical/{token}/minute?from={from}&to={to}")).await?.json().await?;
    if v["status"] == "error" {
        return Err(anyhow!("{}", v["message"].as_str().unwrap_or("historical data error")));
    }
    Ok(v["data"]["candles"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let ts = c[0].as_str()?;
            let t = chrono::DateTime::parse_from_str(ts, "%Y-%m-%dT%H:%M:%S%z").ok()?.timestamp();
            Some((ts[..10].to_string(), t, c[1].as_f64()?, c[2].as_f64()?, c[3].as_f64()?, c[4].as_f64()?, c[5].as_u64().unwrap_or(0)))
        })
        .collect())
}

/// Equity funds still available to trade (Kite's "net").
pub async fn funds(creds: &Creds) -> Result<f64> {
    let v: serde_json::Value = get(creds, "/user/margins/equity").await?.json().await?;
    v["data"]["net"].as_f64().ok_or_else(|| anyhow!("no funds in reply"))
}

/// Executes orders the UI hands over, one at a time, and reports back as a status line.
pub async fn run_trader(creds: Creds, mut rx: UnboundedReceiver<Command>, tx: UnboundedSender<Event>) {
    while let Some(cmd) = rx.recv().await {
        let msg = match cmd {
            Command::Sequence(reqs) => place_sequence(&creds, reqs, &tx).await,
            Command::CancelAll => match cancel_all(&creds).await {
                Ok(n) => format!("🧹 cancelled {n} open orders"),
                Err(e) => format!("❌ cancel failed: {e}"),
            },
            Command::CancelSymbol(sym) => match cancel_where(&creds, Some(&sym)).await {
                Ok(n) => format!("🧹 cancelled {n} open orders on {sym}"),
                Err(e) => format!("❌ cancel failed: {e}"),
            },
            Command::Margin(key, r) => {
                match order_margin(&creds, &r).await {
                    Ok(need) => {
                        let _ = tx.send(Event::Margin(key, need));
                    }
                    Err(e) => {
                        let _ = tx.send(Event::Status(format!("margin check: {e}")));
                    }
                }
                continue;
            }
        };
        let _ = tx.send(Event::Status(msg));
    }
}

/// Today's positions from Kite (net view), raw: one call serves every index.
async fn positions_raw(creds: &Creds) -> Result<serde_json::Value> {
    Ok(get(creds, "/portfolio/positions").await?.json().await?)
}

/// This index's positions, fetched now (order checks; the screen uses the shared poller).
async fn positions(creds: &Creds) -> Result<Vec<Position>> {
    Ok(positions_on(&positions_raw(creds).await?, idx().fo))
}

/// The positions on one derivatives exchange (`fo`: NFO for NIFTY / BANKNIFTY, BFO for SENSEX).
fn positions_on(v: &serde_json::Value, fo: &str) -> Vec<Position> {
    v["data"]["net"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["exchange"] == fo)
        .map(|p| Position {
            symbol: p["tradingsymbol"].as_str().unwrap_or("").to_string(),
            token: p["instrument_token"].as_u64().unwrap_or(0) as u32,
            lot: 0, // filled in by the app from the option chain
            qty: p["quantity"].as_i64().unwrap_or(0),
            buy_qty: p["buy_quantity"].as_i64().unwrap_or(0),
            sell_qty: p["sell_quantity"].as_i64().unwrap_or(0),
            buy_value: p["buy_value"].as_f64().unwrap_or(0.0),
            sell_value: p["sell_value"].as_f64().unwrap_or(0.0),
            last_price: p["last_price"].as_f64().unwrap_or(0.0),
        })
        .collect()
}

/// Daily login. YOU log in on Zerodha's own page; this only swaps the
/// `request_token` it gives back for an `access_token` (valid until ~6 AM next day).
pub async fn login() -> Result<()> {
    let api_key = std::env::var("KITE_API_KEY").context("KITE_API_KEY missing: run `nifty-terminal setup` first")?;
    let secret = std::env::var("KITE_API_SECRET").context("KITE_API_SECRET missing: run `nifty-terminal setup` first")?;

    println!("\n1) Open this link and log in to Zerodha yourself:\n");
    println!("   https://kite.zerodha.com/connect/login?v=3&api_key={api_key}\n");
    println!("2) After login the browser jumps to your app's redirect URL.");
    println!("   Paste that whole URL (or just the request_token) here and press Enter:");

    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    let request_token = line
        .trim()
        .split(['?', '&'])
        .find_map(|part| part.strip_prefix("request_token="))
        .unwrap_or(line.trim())
        .to_string();

    // Kite wants sha256(api_key + request_token + api_secret) as proof you own the app.
    let checksum = hex::encode(Sha256::digest(format!("{api_key}{request_token}{secret}")));
    let res: serde_json::Value = http()
        .post(format!("{API}/session/token"))
        .header("X-Kite-Version", "3")
        .form(&[
            ("api_key", api_key.as_str()),
            ("request_token", request_token.as_str()),
            ("checksum", checksum.as_str()),
        ])
        .send()
        .await?
        .json()
        .await?;

    let token = res["data"]["access_token"]
        .as_str()
        .ok_or_else(|| anyhow!("login failed: {res}"))?;
    crate::home::write_private(TOKEN_FILE, token)?;
    println!("\n✅ Logged in. Token saved to {TOKEN_FILE}. Now run:  nifty-terminal  (or: cargo run --release)\n");
    Ok(())
}

/// India VIX: (instrument token, last value). VIX = the market's expected NIFTY volatility
/// for the next 30 days, built from NIFTY option prices — the standard IV gauge in India.
pub async fn india_vix(creds: &Creds) -> Result<(u32, f64)> {
    let v: serde_json::Value = get(creds, "/quote/ltp?i=NSE:INDIA%20VIX").await?.json().await?;
    let d = &v["data"]["NSE:INDIA VIX"];
    Ok((
        d["instrument_token"].as_u64().ok_or_else(|| anyhow!("no INDIA VIX in reply: {v}"))? as u32,
        d["last_price"].as_f64().unwrap_or(0.0),
    ))
}

/// One year of daily India VIX closes → used for IV percentile and IV rank.
pub async fn load_vix_history(creds: Creds, token: u32, tx: UnboundedSender<Event>) {
    let now = crate::now();
    let from = (now - chrono::Duration::days(365)).format("%Y-%m-%d");
    let to = now.format("%Y-%m-%d");
    let path = format!("/instruments/historical/{token}/day?from={from}&to={to}");
    let result: Result<Vec<f64>> = async {
        let v: serde_json::Value = get(&creds, &path).await?.json().await?;
        Ok(v["data"]["candles"].as_array().into_iter().flatten().filter_map(|c| c[4].as_f64()).collect())
    }
    .await;
    match result {
        Ok(closes) => {
            let _ = tx.send(Event::VixHistory(closes));
        }
        Err(e) => {
            let _ = tx.send(Event::Status(format!("VIX history: {e}")));
        }
    }
}

pub async fn index_spot(creds: &Creds) -> Result<f64> {
    let v: serde_json::Value = get(creds, &format!("/quote/ltp?i={}", idx().spot_quote)).await?.json().await?;
    v["data"][idx().spot_key]["last_price"].as_f64().ok_or_else(|| anyhow!("no {} price in reply: {v}", idx().name))
}

#[allow(dead_code)]
async fn nifty_spot(creds: &Creds) -> Result<f64> {
    let v: serde_json::Value = get(creds, "/quote/ltp?i=NSE:NIFTY%2050").await?.json().await?;
    v["data"]["NSE:NIFTY 50"]["last_price"]
        .as_f64()
        .ok_or_else(|| anyhow!("no NIFTY price in reply: {v}"))
}

/// One row of Kite's instrument CSV (we only keep the columns we need).
#[derive(serde::Deserialize)]
struct Instrument {
    instrument_token: u32,
    tradingsymbol: String,
    name: String,
    expiry: String,
    strike: f64,
    lot_size: u32,
    instrument_type: String,
}

/// Download all NFO instruments and keep NIFTY options of the nearest expiry,
/// `each_side` strikes above and below the at-the-money strike, plus the near-month NIFTY future.
pub async fn load_chain(creds: &Creds, spot: f64, each_side: usize) -> Result<(String, Vec<Contract>, Option<Contract>)> {
    let text = get(creds, &format!("/instruments/{}", idx().fo)).await?.text().await?;
    let today = crate::now().format("%Y-%m-%d").to_string();

    let nifty: Vec<Instrument> = csv::Reader::from_reader(text.as_bytes())
        .deserialize()
        .filter_map(|row| row.ok())
        .filter(|i: &Instrument| i.name == idx().name && i.expiry >= today)
        .collect();

    // Near-month future = the FUT with the earliest expiry.
    let future = nifty
        .iter()
        .filter(|i| i.instrument_type == "FUT")
        .min_by(|a, b| a.expiry.cmp(&b.expiry))
        .map(|i| Contract { token: i.instrument_token, symbol: i.tradingsymbol.clone(), strike: 0.0, is_call: false, lot: i.lot_size });

    let options: Vec<Instrument> =
        nifty.into_iter().filter(|i| i.instrument_type == "CE" || i.instrument_type == "PE").collect();

    let expiry = options.iter().map(|i| i.expiry.clone()).min().context("no NIFTY options found")?;

    let mut strikes: Vec<f64> = options.iter().filter(|i| i.expiry == expiry).map(|i| i.strike).collect();
    strikes.sort_by(|a, b| a.total_cmp(b));
    strikes.dedup();
    let atm = strikes
        .iter()
        .enumerate()
        .min_by(|a, b| (a.1 - spot).abs().total_cmp(&(b.1 - spot).abs()))
        .map(|(i, _)| i)
        .unwrap_or(0);
    let keep = &strikes[atm.saturating_sub(each_side)..(atm + each_side + 1).min(strikes.len())];

    let contracts = options
        .into_iter()
        .filter(|i| i.expiry == expiry && keep.contains(&i.strike))
        .map(|i| Contract {
            token: i.instrument_token,
            symbol: i.tradingsymbol,
            strike: i.strike,
            is_call: i.instrument_type == "CE",
            lot: i.lot_size,
        })
        .collect();
    Ok((expiry, contracts, future))
}

/// 1-minute candles (with volume) of the last trading session, from Kite's historical API.
/// Looks back 5 days so it also works on weekends / holidays, then keeps only the latest day.
pub async fn load_fut_history(creds: Creds, token: u32, tx: UnboundedSender<Event>) {
    for wait in [0, 3, 10, 30] {
        tokio::time::sleep(Duration::from_secs(wait)).await;
        if fut_history_once(&creds, token, &tx, wait == 30).await {
            return;
        }
    }
}

/// One try; true when done (or `last` and it failed: then the error is shown).
async fn fut_history_once(creds: &Creds, token: u32, tx: &UnboundedSender<Event>, last: bool) -> bool {
    let creds = creds.clone();
    let now = crate::now();
    let from = (now - chrono::Duration::days(5)).format("%Y-%m-%d%%2009:15:00");
    let to = now.format("%Y-%m-%d%%20%H:%M:%S");
    let path = format!("/instruments/historical/{token}/minute?from={from}&to={to}");
    let result: Result<Vec<Bar>> = async {
        let v: serde_json::Value = get(&creds, &path).await?.json().await?;
        let mut bars: Vec<Bar> = v["data"]["candles"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| {
                // ["2026-12-11T09:15:00+0530", open, high, low, close, volume]
                let t = chrono::DateTime::parse_from_str(c[0].as_str()?, "%Y-%m-%dT%H:%M:%S%z").ok()?.timestamp();
                Some(Bar {
                    t,
                    o: c[1].as_f64()?,
                    h: c[2].as_f64()?,
                    l: c[3].as_f64()?,
                    c: c[4].as_f64()?,
                    vol: c[5].as_u64()?,
                    buy: 0, // history has no buy/sell split → shown grey
                    sell: 0,
                })
            })
            .collect();
        let day = |t: i64| t.div_euclid(86_400);
        // the last session before today: its final VWAP is yesterday's VWAP for today
        let today = day(now.timestamp() + 19_800);
        if let Some(prev) = bars.iter().map(|b| day(b.t + 19_800)).filter(|d| *d < today).max() {
            let (pv, v) = bars.iter().filter(|b| day(b.t + 19_800) == prev).fold((0.0, 0.0), |a, b| (a.0 + (b.h + b.l + b.c) / 3.0 * b.vol as f64, a.1 + b.vol as f64));
            if v > 0.0 {
                let _ = tx.send(Event::PrevVwap(pv / v));
            }
        }
        if let Some(last) = bars.last().map(|b| day(b.t + 19_800)) {
            bars.retain(|b| day(b.t + 19_800) == last); // +5:30 so "day" means an IST day
        }
        Ok(bars)
    }
    .await;
    match result {
        Ok(bars) => {
            let _ = tx.send(Event::Status(format!("futures: loaded {} one-minute candles", bars.len())));
            let _ = tx.send(Event::FutBars(bars));
            true
        }
        Err(e) => {
            if last {
                let _ = tx.send(Event::Status(format!("futures history: {e}")));
            }
            last
        }
    }
}

/// Every index on screen that wants your orders / positions / funds: (its F&O exchange, its channel).
static ACCOUNT_SUBS: std::sync::Mutex<Vec<(&'static str, UnboundedSender<Event>)>> = std::sync::Mutex::new(Vec::new());
static ACCOUNT_POLLER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Join the account poller. Orders, positions and funds belong to the account, not to an
/// index, so ONE task polls them and hands each index its copy. (Three indices each polling
/// every 2 s, on top of their startup loads, ran into Kite's "429 Too Many Requests".)
/// The first caller starts the poller; call it inside the index's task so `idx()` is right.
pub fn subscribe_account(creds: Creds, tx: UnboundedSender<Event>) {
    ACCOUNT_SUBS.lock().unwrap_or_else(|e| e.into_inner()).push((idx().fo, tx));
    if !ACCOUNT_POLLER.swap(true, std::sync::atomic::Ordering::SeqCst) {
        tokio::spawn(poll_orders(creds));
    }
}

/// Send to every subscriber; forget the ones whose screen has gone.
fn fan_out(make: impl Fn(&'static str) -> Event) {
    let mut subs = ACCOUNT_SUBS.lock().unwrap_or_else(|e| e.into_inner());
    subs.retain(|(fo, tx)| tx.send(make(fo)).is_ok());
}

/// Your open orders and positions, refreshed every 2 seconds (REST polling), for every index.
async fn poll_orders(creds: Creds) {
    let mut n: u64 = 0;
    loop {
        if n % 5 == 0 {
            // funds change slowly: every ~10 s is plenty
            if let Ok(f) = funds(&creds).await {
                fan_out(|_| Event::Funds(f));
            }
        }
        n += 1;
        match get(&creds, "/orders").await {
            Ok(res) => {
                if let Ok(v) = res.json::<serde_json::Value>().await {
                    let open: Vec<MyOrder> = v["data"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|o| !matches!(o["status"].as_str(), Some("COMPLETE" | "CANCELLED" | "REJECTED")))
                        .map(|o| MyOrder {
                            symbol: o["tradingsymbol"].as_str().unwrap_or("").to_string(),
                            is_buy: o["transaction_type"] == "BUY",
                            qty: o["quantity"].as_u64().unwrap_or(0) as u32,
                            pending: o["pending_quantity"].as_u64().unwrap_or(0) as u32,
                            price: o["price"].as_f64().unwrap_or(0.0),
                            trigger: o["trigger_price"].as_f64().unwrap_or(0.0),
                            status: o["status"].as_str().unwrap_or("").to_string(),
                        })
                        .collect();
                    fan_out(|_| Event::Orders(open.clone()));
                }
            }
            Err(e) => {
                let msg = format!("orders: {e}");
                fan_out(|_| Event::Status(msg.clone()));
            }
        }
        match positions_raw(&creds).await {
            Ok(v) => fan_out(|fo| Event::Positions(positions_on(&v, fo))),
            Err(e) => {
                let msg = format!("positions: {e}");
                fan_out(|_| Event::Status(msg.clone()));
            }
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

// ───────────────────────────── live WebSocket ─────────────────────────────

/// What to re-fetch after the feed was down a while (the missed minutes come from history).
#[derive(Clone)]
pub struct Refill {
    pub fut: Option<Contract>,
    pub contracts: Vec<Contract>,
    pub spot: f64,
}

/// No message at all (Kite sends a heartbeat every second) for this long = the connection is
/// dead even if the OS hasn't noticed (Wi-Fi drop, sleep, router): reconnect.
const WS_SILENT: Duration = Duration::from_secs(8);
/// Waits between reconnect tries (then stays at the last).
const WS_BACKOFF: [u64; 6] = [1, 2, 3, 5, 10, 15];

/// Keep the WebSocket alive forever: reconnect on its own after any drop, with growing waits.
/// After a gap of 20 s+ the missed minutes are fetched again (futures candles, NIFTY candles;
/// option OI / volume too after 60 s+), so charts, VOLUME and signals have no hole.
/// `tokens` = options, the future and any extra index (VIX). NIFTY spot is always added.
pub async fn run_ws(creds: Creds, tokens: Vec<u32>, tx: UnboundedSender<Event>, refill: Option<Refill>) {
    let url = format!("wss://ws.kite.trade/?api_key={}&access_token={}", creds.api_key, creds.access_token);
    run_ws_at(&url, creds, tokens, tx, refill, WS_SILENT, &WS_BACKOFF).await
}

/// The loop itself, with the address and timings as arguments (tests use a local server).
async fn run_ws_at(url: &str, creds: Creds, tokens: Vec<u32>, tx: UnboundedSender<Event>, refill: Option<Refill>, silent: Duration, backoff: &[u64]) {
    let mut fails = 0usize;
    let mut down_since: Option<i64> = None;
    loop {
        let r = ws_once(url, &creds, &tokens, &tx, &mut down_since, &mut fails, refill.as_ref(), silent).await;
        let now = crate::now().timestamp();
        let since = *down_since.get_or_insert(now);
        let why = match r {
            Ok(()) => "connection closed".to_string(),
            Err(e) => format!("{e:#}"),
        };
        let wait = backoff[fails.min(backoff.len() - 1)];
        fails += 1;
        let _ = tx.send(Event::Feed(Some(since)));
        let _ = tx.send(Event::Status(format!("⚠ feed lost ({why}) — reconnecting in {wait}s (try {fails})")));
        tokio::time::sleep(Duration::from_secs(wait)).await;
    }
}

#[allow(clippy::too_many_arguments)]
async fn ws_once(url: &str, creds: &Creds, tokens: &[u32], tx: &UnboundedSender<Event>, down_since: &mut Option<i64>, fails: &mut usize, refill: Option<&Refill>, silent: Duration) -> Result<()> {
    let (mut ws, _) = tokio::time::timeout(Duration::from_secs(10), connect_async(url)).await.map_err(|_| anyhow!("connect timed out"))??;

    let mut all = tokens.to_vec();
    all.push(idx().spot_token);
    // "full" mode = LTP + OI + volume + 5 best bids/asks.
    ws.send(Message::Text(serde_json::json!({"a": "subscribe", "v": all}).to_string().into())).await?;
    ws.send(Message::Text(serde_json::json!({"a": "mode", "v": ["full", all]}).to_string().into())).await?;

    let mut first = true;
    loop {
        let msg = match tokio::time::timeout(silent, ws.next()).await {
            Err(_) => return Err(anyhow!("no data for {}s", silent.as_secs())),
            Ok(None) => return Ok(()),
            Ok(Some(m)) => m?,
        };
        if first {
            // data flows again: say so, and fetch what was missed while it was down
            first = false;
            *fails = 0;
            let gap = down_since.take().map(|s| crate::now().timestamp() - s);
            let _ = tx.send(Event::Feed(None));
            match gap {
                Some(g) => {
                    let _ = tx.send(Event::Status(format!("live ✅ back after {g}s{}", if g >= 20 { " — filling the gap from Kite" } else { "" })));
                    if g >= 20 {
                        let _ = tx.send(Event::FeedGap(g));
                        if let Some(r) = refill {
                            if let Some(f) = &r.fut {
                                crate::spawn_ix(load_fut_history(creds.clone(), f.token, tx.clone()));
                            }
                            crate::spawn_ix(load_spot_bars(creds.clone(), tx.clone()));
                            if g >= 60 {
                                crate::spawn_ix(backfill_options(creds.clone(), r.fut.clone(), r.contracts.clone(), r.spot, tx.clone()));
                            }
                        }
                    }
                }
                None => {
                    let _ = tx.send(Event::Status(format!("live ✅ {} instruments", all.len())));
                }
            }
        }
        match msg {
            Message::Binary(bytes) => {
                for ev in parse_packets(&bytes) {
                    let _ = tx.send(ev);
                }
            }
            Message::Text(t) if t.contains("error") => {
                let _ = tx.send(Event::Status(format!("kite: {t}")));
            }
            Message::Close(_) => return Ok(()),
            _ => {}
        }
    }
}

// Kite sends big-endian binary. Prices are in paise, so divide by 100.
fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}
fn price_at(b: &[u8], at: usize) -> f64 {
    u32_at(b, at) as i32 as f64 / 100.0
}

/// Message layout: [packet count: u16] then for each packet [length: u16][bytes].
///   * 184-byte packet = option/future in full mode (with depth)
///   *   8 / 28 / 32-byte packet = index (NIFTY spot)
pub fn parse_packets(b: &[u8]) -> Vec<Event> {
    let mut out = Vec::new();
    if b.len() < 4 {
        return out; // 1-byte heartbeat
    }
    let count = u16::from_be_bytes([b[0], b[1]]) as usize;
    let mut off = 2;
    for _ in 0..count {
        if off + 2 > b.len() {
            break;
        }
        let len = u16::from_be_bytes([b[off], b[off + 1]]) as usize;
        off += 2;
        if off + len > b.len() {
            break;
        }
        let p = &b[off..off + len];
        off += len;
        let token = u32_at(p, 0);

        match len {
            8 if token == idx().spot_token => out.push(Event::Spot(price_at(p, 4), None)),
            28 | 32 if token == idx().spot_token => out.push(Event::Spot(price_at(p, 4), Some(price_at(p, 20)))),
            8 | 28 | 32 => out.push(Event::Index(token, price_at(p, 4))), // other indices, e.g. India VIX
            184 => {
                let mut t = Tick {
                    token,
                    ltp: price_at(p, 4),
                    avg: price_at(p, 12),
                    volume: u32_at(p, 16),
                    buy_qty: u32_at(p, 20),
                    sell_qty: u32_at(p, 24),
                    high: price_at(p, 32),
                    low: price_at(p, 36),
                    close: price_at(p, 40),
                    oi: u32_at(p, 48),
                    ..Default::default()
                };
                // depth: 10 entries × 12 bytes from byte 64 → 5 bids then 5 asks
                for i in 0..10 {
                    let o = 64 + i * 12;
                    let level = Level {
                        qty: u32_at(p, o),
                        price: price_at(p, o + 4),
                        orders: u16::from_be_bytes([p[o + 8], p[o + 9]]),
                    };
                    if i < 5 {
                        t.bids[i] = level;
                    } else {
                        t.asks[i - 5] = level;
                    }
                }
                out.push(Event::Tick(t));
            }
            _ => {}
        }
    }
    out
}

// ───────────────────────────── demo mode ─────────────────────────────

/// A fake NIFTY chain so you can learn the UI (and the code) with no API key.
pub fn demo_chain() -> (String, Vec<Contract>, f64) {
    let (ix, mut contracts) = (idx(), Vec::new());
    let atm = (ix.demo_spot / ix.step).round() * ix.step;
    for i in 0..=80 {
        let strike = atm + (i as f64 - 40.0) * ix.step;
        for (j, (kind, is_call)) in [("CE", true), ("PE", false)].into_iter().enumerate() {
            contracts.push(Contract {
                token: 1_000 + (i * 2 + j) as u32,
                symbol: format!("{}26D16{strike:.0}{kind}", ix.name),
                strike,
                is_call,
                lot: ix.lot,
            });
        }
    }
    let expiry = (crate::now() + chrono::Duration::days(5)).format("%Y-%m-%d (demo)").to_string();
    (expiry, contracts, ix.demo_spot)
}

/// Demo NIFTY future (trades ~55 points above spot, like a real near-month future).
pub fn demo_future() -> Contract {
    Contract { token: 999_001, symbol: format!("{}26DECFUT", idx().name), strike: 0.0, is_call: false, lot: idx().lot }
}
pub fn demo_basis() -> f64 {
    pts(55.0)
}
pub const DEMO_VIX_TOKEN: u32 = 264_969;

/// Demo: a year of fake India VIX closes between ~10 and ~22.
pub fn demo_vix_history() -> Vec<f64> {
    let mut rng = StdRng::seed_from_u64(7);
    let mut v: f64 = 14.0;
    (0..250)
        .map(|_| {
            v = (v + rng.gen_range(-0.6..0.6) + (14.0 - v) * 0.03).clamp(9.5, 23.0);
            v
        })
        .collect()
}

fn round_tick(x: f64) -> f64 {
    ((x / 0.05).round() * 0.05).max(0.05)
}

/// Demo option price: Black-Scholes with a volatility "smile" (puts below spot get a
/// higher IV, like the real NIFTY skew) and ~5 days to expiry.
/// Demo option price at a given spot (used to start the demo options' VWAP from history).
pub fn demo_premium(c: &Contract, spot: f64) -> f64 {
    fake_premium(c, spot)
}

fn fake_premium(c: &Contract, spot: f64) -> f64 {
    let m = (c.strike / spot).ln(); // moneyness
    let iv = 0.12 + 1.5 * m * m - 0.15 * m;
    crate::bs_price(spot, c.strike, 5.0 / 365.0, iv, c.is_call).max(0.05)
}

pub async fn run_demo(contracts: Vec<Contract>, fut: Contract, mut market: crate::sim::Sim, tx: UnboundedSender<Event>) {
    let mut rng = StdRng::from_entropy();
    let mut spot = market.spot;
    let close = market.open - pts(40.0);
    let mut fut_volume: u32 = 4_000_000;

    // Calls are written above the market (resistance), puts below it (support): see sim.rs.
    // Start a little under the full shape so the day shows some build-up.
    let mut oi: HashMap<u32, f64> =
        contracts.iter().map(|c| (c.token, market.target_oi(c, spot) * rng.gen_range(0.78..0.92))).collect();
    let mut volume: HashMap<u32, u32> = HashMap::new();
    // Resting size per option price (paise) so the demo book persists like a real one,
    // plus at most one "wall" per option: (price paise, is_bid, qty, will_pull, expires at tick n).
    let mut resting: HashMap<u32, HashMap<i64, u32>> = HashMap::new();
    let mut walls: HashMap<u32, (i64, bool, u32, bool, u64)> = HashMap::new();
    let mut n_tick: u64 = 0;

    let _ = tx.send(Event::Status("demo: fake prices, paper trading".into()));

    loop {
        let new_spot = market.step(0.3);
        let move_ = new_spot - spot;
        spot = new_spot;
        let _ = tx.send(Event::Spot(spot, Some(close)));
        let _ = tx.send(Event::Index(DEMO_VIX_TOKEN, 12.4 + rng.gen_range(-0.15..0.15)));

        // Future: 5-level book at ₹0.10 steps with bigger "walls" near round numbers,
        // and trades that hit the ask more when price rises (buyers in control) and vice versa.
        let fp = spot + demo_basis();
        let snap = |x: f64| (x * 10.0).round() / 10.0;
        let (bid0, ask0) = (snap(fp - 0.05), snap(fp + 0.05));
        let mut ft = Tick { token: fut.token, close: close + demo_basis(), ..Default::default() };
        for i in 0..5 {
            let (bp, ap) = (snap(bid0 - 0.1 * i as f64), snap(ask0 + 0.1 * i as f64));
            let r = pts(25.0);
            let wall = |p: f64| if (p % r) < 0.6 || (p % r) > r - 0.6 { 8 } else { 1 };
            ft.bids[i] = Level { price: bp, qty: fut.lot * rng.gen_range(2..40) * wall(bp), orders: rng.gen_range(1..30) };
            ft.asks[i] = Level { price: ap, qty: fut.lot * rng.gen_range(2..40) * wall(ap), orders: rng.gen_range(1..30) };
        }
        let buyers_win = rng.gen_bool(if move_ > 0.0 { 0.7 } else { 0.3 });
        ft.ltp = if buyers_win { ask0 } else { bid0 };
        fut_volume += fut.lot * rng.gen_range(0..60);
        ft.volume = fut_volume;
        ft.oi = 14_000_000;
        ft.buy_qty = fut.lot * rng.gen_range(5_000..9_000);
        ft.sell_qty = fut.lot * rng.gen_range(5_000..9_000);
        let _ = tx.send(Event::Tick(ft));

        n_tick += 1;
        for c in &contracts {
            let mid = fake_premium(c, spot);
            let tick = 0.05;
            let key = |p: f64| (p * 100.0).round() as i64;
            let best_bid = round_tick(mid - tick * rng.gen_range(1..3) as f64);
            let best_ask = round_tick(best_bid + tick * rng.gen_range(1..3) as f64);
            let mut t = Tick { token: c.token, ltp: round_tick(mid), close: round_tick(fake_premium(c, close)), ..Default::default() };
            let book = resting.entry(c.token).or_default();
            // Walls: now and then someone parks a big order 3–6 ticks away. ~40% get pulled as
            // price comes close (spoof); the rest stand and get traded into, then fade.
            if !walls.contains_key(&c.token) && rng.gen_bool(1.0 / 400.0) {
                let bid = rng.gen_bool(0.5);
                let off = tick * rng.gen_range(3..7) as f64;
                let px = round_tick(if bid { best_bid - off } else { best_ask + off });
                if px > tick {
                    walls.insert(c.token, (key(px), bid, c.lot * rng.gen_range(600..1_500), rng.gen_bool(0.4), n_tick + rng.gen_range(300..900)));
                }
            }
            let mut traded_at_wall = 0;
            if let Some(w) = walls.get_mut(&c.token) {
                let gap = ((w.0 as f64 / 100.0 - mid) / tick).abs();
                if n_tick > w.4 || (w.3 && gap <= 2.0) {
                    walls.remove(&c.token); // expired, or pulled just before price got there
                } else if !w.3 && gap <= 1.0 {
                    traded_at_wall = w.2 / 12; // price leans on the wall: volume prints there
                    w.2 -= w.2 / 25; // it shrinks slowly but holds
                    t.ltp = w.0 as f64 / 100.0;
                }
            }
            let wall = walls.get(&c.token).copied();
            let (mut bid_px, mut ask_px) = (best_bid, best_ask);
            for i in 0..5 {
                let depth_bias = 1.0 + i as f64 * 0.6; // deeper levels usually hold more size
                if i > 0 {
                    bid_px = round_tick(bid_px - tick);
                    ask_px = round_tick(ask_px + tick);
                }
                for (px, is_bid) in [(bid_px, true), (ask_px, false)] {
                    let q = book.entry(key(px)).or_insert_with(|| c.lot * (rng.gen_range(5..120) as f64 * depth_bias) as u32);
                    // resting size drifts a little each tick (orders added / cancelled)
                    *q = ((*q as f64) * rng.gen_range(0.93..1.07)).max(c.lot as f64) as u32;
                    let qty = match wall {
                        Some((k, b, wq, _, _)) if k == key(px) && b == is_bid => wq + *q,
                        _ => *q,
                    };
                    let lvl = Level { price: px, qty, orders: rng.gen_range(1..40) };
                    if is_bid { t.bids[i] = lvl } else { t.asks[i] = lvl }
                }
            }
            if book.len() > 200 {
                let m = key(mid);
                book.retain(|k, _| (k - m).abs() <= 500); // forget prices ₹5+ away
            }
            // OI drifts toward the shape around the CURRENT price (new writing near spot,
            // unwinding where the market no longer cares), plus a little noise.
            let target = market.target_oi(c, spot);
            let o = oi.get_mut(&c.token).unwrap();
            *o = (*o + (target - *o) * 0.000_6 + rng.gen_range(-1.0..1.0) * 0.002 * target).max(0.0);
            t.oi = *o as u32;
            let v = volume.entry(c.token).or_insert(0);
            *v += c.lot * rng.gen_range(0..60) + traded_at_wall;
            t.volume = *v;
            t.buy_qty = c.lot * rng.gen_range(2_000..9_000);
            t.sell_qty = c.lot * rng.gen_range(2_000..9_000);
            let _ = tx.send(Event::Tick(t));
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
}

// ───────────────────────────── history download (fetch) ─────────────────────────────

/// Candles for any instrument: (unix s, open, high, low, close, volume, oi).
/// `interval`: minute, 3minute, 5minute, 15minute, 60minute, day. Dates: "YYYY-MM-DD HH:MM:SS".
pub async fn history(creds: &Creds, token: u32, interval: &str, from: &str, to: &str, oi: bool) -> Result<Vec<(i64, f64, f64, f64, f64, u64, u64)>> {
    let enc = |s: &str| s.replace(' ', "%20");
    let path = format!("/instruments/historical/{token}/{interval}?from={}&to={}{}", enc(from), enc(to), if oi { "&oi=1" } else { "" });
    let v: serde_json::Value = get(creds, &path).await?.json().await?;
    if v["status"] == "error" {
        return Err(anyhow!("{}", v["message"].as_str().unwrap_or("historical data error")));
    }
    Ok(v["data"]["candles"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let t = chrono::DateTime::parse_from_str(c[0].as_str()?, "%Y-%m-%dT%H:%M:%S%z").ok()?.timestamp();
            Some((t, c[1].as_f64()?, c[2].as_f64()?, c[3].as_f64()?, c[4].as_f64()?, c[5].as_u64().unwrap_or(0), c[6].as_u64().unwrap_or(0)))
        })
        .collect())
}

/// Kite allows about 3 historical-data requests a second per API key (both indices share it):
/// every back-fill request waits for its slot here.
static HIST_NEXT: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

async fn hist_turn() {
    let wait = {
        let mut next = HIST_NEXT.lock().unwrap();
        let now = std::time::Instant::now();
        let slot = next.map_or(now, |n| n.max(now));
        *next = Some(slot + std::time::Duration::from_millis(350));
        slot - now
    };
    tokio::time::sleep(wait).await;
}

/// Started after 09:15? Today's minute candles WITH OI for the future and every option in the
/// chain, nearest the money first (~3 a second, so 160 contracts take about a minute; the screen
/// works meanwhile). The UI then measures OI change from the real open and fills the VOLUME view.
pub async fn backfill_options(creds: Creds, fut: Option<Contract>, mut contracts: Vec<Contract>, spot: f64, tx: UnboundedSender<Event>) {
    let now = crate::now();
    let open = now.date_naive().and_hms_opt(9, 16, 0).unwrap();
    if now.naive_local() < open {
        return; // before the open: live ticks give the true starting OI
    }
    let from = format!("{} 09:15:00", now.format("%Y-%m-%d"));
    let to = now.format("%Y-%m-%d %H:%M:%S").to_string();
    contracts.sort_by(|a, b| (a.strike - spot).abs().total_cmp(&(b.strike - spot).abs()));
    let list: Vec<Contract> = fut.into_iter().chain(contracts).collect();
    tokio::time::sleep(std::time::Duration::from_secs(2)).await; // chart / futures / VIX history first
    let n = list.len();
    let mut filled = 0;
    for (i, c) in list.iter().enumerate() {
        let mut got = None;
        for _ in 0..2 {
            hist_turn().await;
            match history(&creds, c.token, "minute", &from, &to, true).await {
                Ok(v) => {
                    got = Some(v);
                    break;
                }
                Err(_) => tokio::time::sleep(std::time::Duration::from_secs(1)).await, // rate limit → once more
            }
        }
        if let Some(v) = got.filter(|v| !v.is_empty()) {
            filled += 1;
            let _ = tx.send(Event::OptHist(c.token, v.into_iter().map(|x| (x.0, x.4, x.5, x.6)).collect()));
        }
        if (i + 1) % 40 == 0 || i + 1 == n {
            let done = if i + 1 == n { " ✓ OI change is from 09:15, VOLUME view filled" } else { "…" };
            let _ = tx.send(Event::Status(format!("back-fill since 09:15: {}/{n} contracts ({filled} with data){done}", i + 1)));
        }
    }
}

/// WL: each option's lowest price over the previous 4 sessions (Kite daily candles), nearest
/// the money first. Cached in .week_low_<day>.json so a restart doesn't ask Kite again.
pub async fn load_week_lows(creds: Creds, mut contracts: Vec<Contract>, spot: f64, tx: UnboundedSender<Event>) {
    let today = crate::now().date_naive();
    let cache = crate::index_file(&format!(".week_low_{}.json", today.format("%Y-%m-%d")));
    let mut lows: std::collections::HashMap<u32, f64> = std::fs::read_to_string(&cache).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    for (t, l) in &lows {
        let _ = tx.send(Event::WeekLow(*t, *l));
    }
    contracts.retain(|c| !lows.contains_key(&c.token));
    if contracts.is_empty() {
        return;
    }
    contracts.sort_by(|a, b| (a.strike - spot).abs().total_cmp(&(b.strike - spot).abs()));
    let from = format!("{} 00:00:00", (today - chrono::Duration::days(14)).format("%Y-%m-%d"));
    let to = format!("{} 23:59:59", (today - chrono::Duration::days(1)).format("%Y-%m-%d"));
    tokio::time::sleep(std::time::Duration::from_secs(3)).await; // chart / futures history first
    for c in &contracts {
        for _ in 0..2 {
            hist_turn().await;
            match history(&creds, c.token, "day", &from, &to, false).await {
                Ok(v) => {
                    // the last 4 sessions before today (a new contract may have fewer)
                    let low = v.iter().rev().take(4).map(|x| x.3).filter(|l| *l > 0.0).fold(f64::INFINITY, f64::min);
                    if low.is_finite() {
                        lows.insert(c.token, low);
                        let _ = tx.send(Event::WeekLow(c.token, low));
                    }
                    break;
                }
                Err(_) => tokio::time::sleep(std::time::Duration::from_secs(1)).await,
            }
        }
    }
    let _ = std::fs::write(&cache, serde_json::to_string(&lows).unwrap_or_default());
}

/// Active futures and options of the current index: (token, symbol, expiry, strike, type, lot).
pub async fn derivatives(creds: &Creds) -> Result<Vec<(u32, String, String, f64, String, u32)>> {
    let text = get(creds, &format!("/instruments/{}", idx().fo)).await?.text().await?;
    Ok(csv::Reader::from_reader(text.as_bytes())
        .deserialize()
        .filter_map(|row| row.ok())
        .filter(|i: &Instrument| i.name == idx().name)
        .map(|i| (i.instrument_token, i.tradingsymbol, i.expiry, i.strike, i.instrument_type, i.lot_size))
        .collect())
}

#[cfg(test)]
mod reconnect_tests {
    use super::*;
    use tokio::net::TcpListener;

    /// A fake Kite feed: 1st connection sends heartbeats, then goes silent but stays open (what a
    /// Wi-Fi drop looks like); 2nd connection works. The app must notice, reconnect by itself and
    /// say so — without anyone pressing anything.
    #[tokio::test]
    async fn silent_connection_is_dropped_and_the_feed_comes_back_on_its_own() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let mut n = 0;
            loop {
                let (sock, _) = listener.accept().await.unwrap();
                n += 1;
                let conn = n;
                tokio::spawn(async move {
                    let mut ws = tokio_tungstenite::accept_async(sock).await.unwrap();
                    let beats = if conn == 1 { 3 } else { 1000 };
                    for _ in 0..beats {
                        if ws.send(Message::Binary(vec![0u8].into())).await.is_err() {
                            return;
                        }
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                    // connection 1: silent but open, forever
                    tokio::time::sleep(Duration::from_secs(3600)).await;
                    drop(ws);
                });
            }
        });
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let creds = Creds { api_key: "k".into(), access_token: "t".into() };
        let url = format!("ws://{addr}/");
        let task = tokio::spawn(async move { run_ws_at(&url, creds, vec![1], tx, None, Duration::from_millis(800), &[0, 1]).await });
        let mut seen = Vec::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while tokio::time::Instant::now() < deadline {
            match tokio::time::timeout(Duration::from_millis(200), rx.recv()).await {
                Ok(Some(Event::Feed(d))) => seen.push(if d.is_some() { "down".to_string() } else { "up".to_string() }),
                Ok(Some(Event::Status(s))) => seen.push(s),
                _ => {}
            }
            if seen.iter().any(|s| s.starts_with("live ✅ back after")) {
                break;
            }
        }
        task.abort();
        println!("{seen:#?}");
        let pos = |p: &str| seen.iter().position(|s| s.contains(p)).unwrap_or_else(|| panic!("no '{p}' in {seen:?}"));
        assert!(pos("live ✅ 2 instruments") < pos("down"), "connected first");
        assert!(pos("down") < pos("no data for 0s"), "the silence is noticed");
        assert!(pos("no data") < pos("live ✅ back after"), "and the feed comes back by itself");
        assert_eq!(seen.last().unwrap().starts_with("live ✅ back after"), true);
    }
}

#[cfg(test)]
mod order_parts_tests {
    #[test]
    fn big_orders_split_into_whole_lots_under_the_slice_limit() {
        // NIFTY: lot 65, freeze 1755 → ≤ 87,750 qty = 1,350 lots per order
        let p = super::order_parts(4_773 * 65, 65, 1_755);
        assert_eq!(p, vec![87_750, 87_750, 87_750, 46_995]);
        assert_eq!(p.iter().sum::<u32>(), 310_245);
        assert!(p.iter().all(|q| q % 65 == 0));
        assert_eq!(super::order_parts(1_350 * 65, 65, 1_755), vec![87_750]);
        assert_eq!(super::order_parts(100 * 65, 65, 1_755), vec![6_500]);
        // SENSEX: lot 20, freeze 1000 → 50,000 qty = 2,500 lots per order
        assert_eq!(super::order_parts(2_500 * 20, 20, 1_000), vec![50_000]);
    }
}

#[cfg(test)]
mod account_poll_tests {
    use super::*;

    #[test]
    fn one_positions_reply_is_split_by_exchange_for_each_index() {
        let v = serde_json::json!({"data": {"net": [
            {"exchange": "NFO", "tradingsymbol": "NIFTY26D2225700CE", "quantity": 130, "instrument_token": 1},
            {"exchange": "NFO", "tradingsymbol": "BANKNIFTY26D2963000PE", "quantity": -30, "instrument_token": 2},
            {"exchange": "BFO", "tradingsymbol": "SENSEX26D1783500CE", "quantity": 40, "instrument_token": 3},
        ]}});
        let nfo: Vec<String> = positions_on(&v, "NFO").into_iter().map(|p| p.symbol).collect();
        let bfo = positions_on(&v, "BFO");
        assert_eq!(nfo, ["NIFTY26D2225700CE", "BANKNIFTY26D2963000PE"]);
        assert_eq!((bfo.len(), bfo[0].qty), (1, 40));
        assert!(positions_on(&serde_json::json!({}), "NFO").is_empty());
    }
}

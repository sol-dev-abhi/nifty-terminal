//! Reading the terminal without the terminal: for AI tools, scripts and screenshots.
//!
//!   nifty-terminal show glance demo        one screen as plain text
//!   nifty-terminal snapshot demo           the key numbers as JSON
//!   nifty-terminal mcp demo                an MCP server on stdin / stdout
//!
//! **Read-only by construction.** `crate::READ_ONLY` is set before anything loads: the order task is
//! never started, your Kite positions, orders and funds are never asked for, nothing is journaled or
//! snapshotted, and the guards refuse every order. There is no tool here that could place one.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};

use crate::{glance, index_from_args, replay, set_thread_index, ui, App, Contract, Index, Slot, View, ALL_INDICES, TASK_IX};

const NOTE: &str = "Educational only, not investment advice. Read-only: this tool cannot place orders.";
const DEFAULT_SIZE: (u16, u16) = (200, 55);
/// MCP versions this server speaks (newest first).
const PROTOCOLS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

pub const VIEWS: [(View, &str); 12] = [
    (View::Full, "option chain, price ladder, liquidity, price + OI and the index chart"),
    (View::Glance, "one-screen summary: direction, the reasons, a plan in plain words, level map"),
    (View::Dash, "every level near price plus ten simple reads, each with its backtested hit rate"),
    (View::Ema, "only the EMAs: price above / below 9…200 on 1, 3, 5, 15 minutes and daily"),
    (View::Vwap, "the future against its VWAP, and each option against its own VWAP"),
    (View::Profile, "volume at price: point of control, value area, thin and busy prices"),
    (View::Orb, "opening range and yesterday's high / low breakouts"),
    (View::Cycle, "15-minute time cycles and breaks of the last cycle's range"),
    (View::Futures, "futures candles, bought / sold volume, volume at price, resting size"),
    (View::Volume, "who is trading, one row per minute"),
    (View::Book, "big price ladder and liquidity"),
    (View::Minimal, "small screen: chain, levels, ladder, chart"),
];

pub fn view_from(name: &str) -> Option<View> {
    VIEWS.iter().map(|(v, _)| *v).find(|v| v.name().eq_ignore_ascii_case(name.trim()))
}

/// `--size 200x55` → (200, 55), kept to something a terminal could really be.
fn parse_size(s: &str) -> Option<(u16, u16)> {
    let (w, h) = s.split_once('x')?;
    Some((w.parse::<u16>().ok()?.clamp(80, 320), h.parse::<u16>().ok()?.clamp(24, 120)))
}

/// Draw the current view into memory (the same code that draws the real screen).
fn draw(app: &mut App, (w, h): (u16, u16)) -> Result<ratatui::buffer::Buffer> {
    app.ladder_centre();
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h))?;
    term.draw(|f| ui::draw(f, app))?;
    Ok(term.backend().buffer().clone())
}

fn text(b: &ratatui::buffer::Buffer) -> String {
    let mut out = String::new();
    for y in 0..b.area.height {
        let line: String = (0..b.area.width).map(|x| b[(x, y)].symbol()).collect();
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

/// Rows of (fg, bg, bold, text): `tools/render_cells.py` turns this into a PNG.
fn cells(b: &ratatui::buffer::Buffer) -> Value {
    use ratatui::style::{Color, Modifier};
    let color = |c: Color| match c {
        Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
        other => format!("{other:?}"),
    };
    let mut rows = Vec::new();
    for y in 0..b.area.height {
        let mut runs: Vec<(String, String, bool, String)> = Vec::new();
        let mut skip = false;
        for x in 0..b.area.width {
            if std::mem::take(&mut skip) {
                continue; // second half of an emoji
            }
            let c = &b[(x, y)];
            skip = c.symbol().chars().any(|ch| ch as u32 >= 0x1F000);
            let (fg, bg, bold) = (color(c.fg), color(c.bg), c.modifier.contains(Modifier::BOLD));
            match runs.last_mut() {
                Some(r) if r.0 == fg && r.1 == bg && r.2 == bold => r.3.push_str(c.symbol()),
                _ => runs.push((fg, bg, bold, c.symbol().to_string())),
            }
        }
        rows.push(runs);
    }
    json!({ "cols": b.area.width, "rows": rows })
}

fn r2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// The key numbers of one index. No account data: positions, orders and funds are never included.
pub fn snapshot(app: &App) -> Value {
    let votes = glance::votes(app);
    let (word, _, strength, _) = glance::bias(&votes);
    let (call_wall, put_wall) = app.oi_walls();
    let z = app.oi_zones();
    let zone = |z: &Option<crate::zones::Zone>| z.as_ref().map(|z| json!({ "from": z.lo, "to": z.hi, "peak_strike": z.peak, "oi": z.oi.round(), "oi_change_today": z.chg.round() }));
    let (dc, dp) = app.oi_change_in_range();
    let mut lt: Vec<_> = app.lt_levels.iter().collect();
    lt.sort_by(|a, b| (a.price - app.spot).abs().total_cmp(&(b.price - app.spot).abs()));
    json!({
        "index": crate::idx().name,
        "mode": app.mode,
        "data": match app.mode { "LIVE" => "live Kite data", "DEMO" => "SIMULATED market, not real prices", _ => "replay of a saved day" },
        "time": crate::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        "feed_down": app.feed_down.is_some(),
        "expiry": app.expiry,
        "spot": r2(app.spot),
        "previous_close": r2(app.spot_close),
        "change": r2(app.spot - app.spot_close),
        "future": glance::fut_vwap(app).map(|(last, vwap)| json!({ "price": r2(last), "vwap": r2(vwap), "side": if last >= vwap { "above VWAP" } else { "below VWAP" } })),
        "strike_range": app.range_label(),
        "pcr": r2(app.pcr()),
        "max_pain": app.max_pain(),
        "call_wall": call_wall,
        "put_wall": put_wall,
        "resistance_zone": zone(&z.resist),
        "support_zone": zone(&z.support),
        "call_oi_change_today": dc.round(),
        "put_oi_change_today": dp.round(),
        "atm_iv_pct": app.atm_iv().map(|v| r2(v * 100.0)),
        "india_vix": (app.vix > 0.0).then(|| r2(app.vix)),
        "direction": { "label": word, "strength": strength, "votes": votes.iter().map(|v| json!({ "name": v.name, "says": match v.dir { 1 => "up", -1 => "down", _ => "flat" }, "why": v.why })).collect::<Vec<_>>() },
        "summary": glance::summary(app),
        "long_term_levels": lt.iter().take(6).map(|l| json!({ "price": r2(l.price), "what": l.what })).collect::<Vec<_>>(),
        "note": NOTE,
    })
}

/// ATM ± `n` strikes.
fn chain(app: &App, n: usize) -> Value {
    let atm = app.atm_index();
    let side = |c: &Option<Contract>| {
        let c = c.as_ref()?;
        let t = app.ticks.get(&c.token)?;
        let g = app.greeks(&Some(c.clone()));
        Some(json!({
            "ltp": r2(t.ltp), "oi": t.oi, "oi_change_today": app.oi_change(&Some(c.clone())).round(), "volume": t.volume,
            "bid": r2(t.bids[0].price), "ask": r2(t.asks[0].price),
            "iv_pct": g.map(|g| r2(g.iv * 100.0)), "delta": g.map(|g| r2(g.delta)), "theta_per_day": g.map(|g| r2(g.theta_day)),
        }))
    };
    let rows: Vec<Value> = app
        .rows
        .iter()
        .enumerate()
        .filter(|(i, _)| i.abs_diff(atm) <= n)
        .map(|(i, r)| json!({ "strike": r.strike, "atm": i == atm, "call": side(&r.ce), "put": side(&r.pe) }))
        .collect();
    json!({ "index": crate::idx().name, "mode": app.mode, "expiry": app.expiry, "spot": r2(app.spot), "strikes": rows, "note": NOTE })
}

fn signals(app: &App, n: usize) -> Value {
    let list: Vec<Value> = app
        .sig
        .log
        .iter()
        .take(n)
        .map(|s| {
            json!({
                "time": chrono::DateTime::from_timestamp_millis(s.at).unwrap_or_default().with_timezone(&crate::home::Ist).format("%H:%M:%S").to_string(),
                "strategies": s.names(), "leans": if s.buy_call { "up (calls)" } else { "down (puts)" }, "score": s.score,
                "spot": r2(s.spot), "wrong_beyond": r2(s.invalid), "target": r2(s.target), "reasons": s.reasons,
            })
        })
        .collect();
    json!({ "index": crate::idx().name, "mode": app.mode, "signals": list,
        "about": "Rule-based readings from the terminal, newest first. They are often wrong; the README shows how each rule tested.", "note": NOTE })
}

fn is_demo(args: &[String]) -> bool {
    !args.iter().any(|a| a == "live" || a == "replay")
}

/// Load one index the way the app does, minus everything that could touch an account.
async fn open(args: &[String], ix: &'static Index) -> Result<Slot> {
    TASK_IX
        .scope(ix, async {
            let mut slot = if args.iter().any(|a| a == "replay") {
                replay::build(args)?
            } else if args.iter().any(|a| a == "live") {
                crate::build_slot("live".into(), true).await?
            } else {
                crate::build_slot("demo".into(), true).await?
            };
            let app = &mut slot.app;
            app.journal_on = false;
            app.snap_dir = None;
            app.trade.cmd = None;
            app.trade.guards.trading_on = false;
            app.bot.on = false;
            app.sig.quiet = true; // no terminal bell on stdout
            Ok(slot)
        })
        .await
}

fn pump(slot: &mut Slot) {
    set_thread_index(slot.ix);
    TASK_IX.sync_scope(slot.ix, || {
        while let Ok(ev) = slot.rx.try_recv() {
            slot.app.on_event(ev);
        }
        slot.app.prune_books(crate::now().timestamp());
    });
}

/// `--name value` or `--name=value`.
fn flag(args: &[String], name: &str) -> Option<String> {
    let i = args.iter().position(|a| a == name || a.starts_with(&format!("{name}=")))?;
    match args[i].split_once('=') {
        Some((_, v)) => Some(v.to_string()),
        None => args.get(i + 1).cloned(),
    }
}

/// `show` and `snapshot`: load, let the feed run a few seconds, print, leave.
pub async fn once(args: Vec<String>, raw: Vec<String>) -> Result<()> {
    crate::READ_ONLY.store(true, Ordering::SeqCst);
    let live = args.iter().any(|a| a == "live");
    let wait = flag(&args, "--wait").and_then(|v| v.parse::<f64>().ok()).unwrap_or(if live { 12.0 } else { 3.0 });
    // demo only: pretend it is another moment (screenshots look like market hours)
    let demo = is_demo(&args);
    if demo {
        crate::home::demo_clock();
    }
    if let Some(at) = flag(&args, "--at").filter(|_| demo) {
        let t = chrono::NaiveDateTime::parse_from_str(&at, "%Y-%m-%dt%H:%M").map_err(|_| anyhow!("--at wants 2026-12-28T12:30"))?;
        let t = t.and_local_timezone(crate::home::Ist).single().ok_or_else(|| anyhow!("--at: no such time"))?;
        crate::set_clock(t.timestamp_millis(), 1.0);
    }
    let view = match args.iter().skip(1).find_map(|a| view_from(a)) {
        Some(v) => v,
        None if args[0] == "show" && args.get(1).is_some_and(|a| !["demo", "live", "replay"].contains(&a.as_str()) && !a.starts_with("--") && index_named(a).is_none()) => {
            bail!("no view called '{}'. Views: {}", args[1], names())
        }
        None => View::Glance,
    };
    let mut slot = open(&args, index_from_args(&args)).await?;
    let end = std::time::Instant::now() + Duration::from_secs_f64(wait.clamp(0.0, 600.0));
    while std::time::Instant::now() < end {
        pump(&mut slot);
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    pump(&mut slot);
    let size = flag(&args, "--size").and_then(|s| parse_size(&s)).unwrap_or(DEFAULT_SIZE);
    let ix = slot.ix;
    TASK_IX.sync_scope(ix, || {
        if args[0] == "snapshot" {
            println!("{}", serde_json::to_string_pretty(&snapshot(&slot.app))?);
            return Ok(());
        }
        slot.app.view = view;
        let b = draw(&mut slot.app, size)?;
        match flag(&raw, "--cells") {
            Some(path) => std::fs::write(path, cells(&b).to_string())?,
            None => print!("{}", text(&b)),
        }
        Ok(())
    })
}

fn names() -> String {
    VIEWS.iter().map(|(v, _)| v.name().to_lowercase()).collect::<Vec<_>>().join(", ")
}

fn index_named(s: &str) -> Option<&'static Index> {
    ALL_INDICES.iter().copied().find(|i| i.name.eq_ignore_ascii_case(s.trim()))
}

// ───────────── MCP (JSON-RPC 2.0, one message per line) ─────────────

fn tools(replay: bool) -> Value {
    let index = json!({ "type": "string", "enum": ["NIFTY", "BANKNIFTY", "SENSEX"], "description": "Which index (default: the one the server was started on)" });
    let ro = json!({ "readOnlyHint": true, "destructiveHint": false, "openWorldHint": false });
    let views: Vec<String> = VIEWS.iter().map(|(v, _)| v.name().to_lowercase()).collect();
    let about = VIEWS.iter().map(|(v, d)| format!("{}: {d}", v.name().to_lowercase())).collect::<Vec<_>>().join("; ");
    let mut t = vec![
        json!({ "name": "market_snapshot", "title": "Market snapshot", "annotations": ro,
            "description": "Key numbers of one index as JSON: spot, future vs VWAP, PCR, max pain, call / put walls, support / resistance zones, IV, VIX, direction votes with reasons, and a plain-words summary. Start here. Check `mode`: DEMO is a simulated market.",
            "inputSchema": { "type": "object", "properties": { "index": index } } }),
        json!({ "name": "option_chain", "title": "Option chain", "annotations": ro,
            "description": "Strikes around the money with price, open interest, today's OI change, volume, best bid / ask, IV, delta and theta for calls and puts.",
            "inputSchema": { "type": "object", "properties": { "index": index, "strikes": { "type": "integer", "minimum": 1, "maximum": 40, "description": "Strikes on each side of the money (default 6)" } } } }),
        json!({ "name": "signals", "title": "Recent signals", "annotations": ro,
            "description": "The terminal's latest rule-based readings with score, reasons and the level where each idea is wrong. Readings, not advice.",
            "inputSchema": { "type": "object", "properties": { "index": index, "limit": { "type": "integer", "minimum": 1, "maximum": 50, "description": "How many (default 10)" } } } }),
        json!({ "name": "screen", "title": "Show a screen", "annotations": ro,
            "description": format!("Any screen of the terminal as plain text, exactly as a person sees it. {about}"),
            "inputSchema": { "type": "object", "required": ["view"], "properties": { "index": index,
                "view": { "type": "string", "enum": views },
                "width": { "type": "integer", "minimum": 80, "maximum": 320 }, "height": { "type": "integer", "minimum": 24, "maximum": 120 } } } }),
    ];
    if replay {
        t.push(json!({ "name": "replay_jump", "title": "Move the replay clock",
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "openWorldHint": false },
            "description": "Replay mode only: jump forwards (+) or back (−) by some minutes in the replayed day.",
            "inputSchema": { "type": "object", "required": ["minutes"], "properties": { "minutes": { "type": "integer", "minimum": -375, "maximum": 375 } } } }));
    }
    Value::Array(t)
}

struct Server {
    args: Vec<String>,
    start: &'static Index,
    slots: HashMap<&'static str, Slot>,
}

impl Server {
    fn replay(&self) -> bool {
        self.args.iter().any(|a| a == "replay")
    }

    fn pump(&mut self) {
        self.slots.values_mut().for_each(pump);
    }

    /// The slot for an index, loading it the first time it is asked for.
    async fn slot(&mut self, a: &Value) -> Result<&mut Slot> {
        let ix = match a["index"].as_str() {
            Some(s) => index_named(s).ok_or_else(|| anyhow!("unknown index '{s}': use NIFTY, BANKNIFTY or SENSEX"))?,
            None => self.start,
        };
        if !self.slots.contains_key(ix.name) {
            let mut args = self.args.clone();
            if self.replay() && !self.slots.is_empty() {
                // a second index joins the running replay at the same date and moment
                args.retain(|x| chrono::NaiveTime::parse_from_str(x, "%H:%M").is_err());
                args.push(crate::now().format("%H:%M").to_string());
            }
            let mut s = open(&args, ix).await?;
            // first load: give the feed a moment, or every number would be zero
            let secs = if self.args.iter().any(|a| a == "live") { 10 } else { 2 };
            for _ in 0..secs * 10 {
                pump(&mut s);
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            self.slots.insert(ix.name, s);
        }
        let s = self.slots.get_mut(ix.name).unwrap();
        pump(s);
        Ok(s)
    }

    async fn call(&mut self, name: &str, a: &Value) -> Result<String> {
        let num = |k: &str, d: u64, max: u64| a[k].as_u64().unwrap_or(d).clamp(1, max) as usize;
        if name == "replay_jump" {
            if !self.replay() {
                bail!("replay_jump works only when the server runs a replay: nifty-terminal mcp replay 2026-12-11");
            }
            let mins = a["minutes"].as_i64().ok_or_else(|| anyhow!("minutes is missing"))?.clamp(-375, 375);
            self.slot(&json!({})).await?;
            let start = self.start.name;
            let s = self.slots.get_mut(start).unwrap();
            let msg = TASK_IX.sync_scope(s.ix, || replay::seek(&mut s.app, mins * 60)).unwrap_or_default();
            for s in self.slots.values_mut().filter(|s| s.ix.name != start) {
                TASK_IX.sync_scope(s.ix, || replay::refill_now(&mut s.app));
            }
            return Ok(format!("{msg} · now {}", crate::now().format("%Y-%m-%d %H:%M")));
        }
        if !["market_snapshot", "option_chain", "signals", "screen"].contains(&name) {
            bail!("no tool called '{name}'");
        }
        let view = match name {
            "screen" => Some(a["view"].as_str().and_then(view_from).ok_or_else(|| anyhow!("view must be one of: {}", names()))?),
            _ => None,
        };
        let s = self.slot(a).await?;
        TASK_IX.sync_scope(s.ix, || {
            let app = &mut s.app;
            Ok(match name {
                "market_snapshot" => serde_json::to_string_pretty(&snapshot(app))?,
                "option_chain" => serde_json::to_string_pretty(&chain(app, num("strikes", 6, 40)))?,
                "signals" => serde_json::to_string_pretty(&signals(app, num("limit", 10, 50)))?,
                _ => {
                    app.view = view.unwrap();
                    let size = (a["width"].as_u64().unwrap_or(200).clamp(80, 320) as u16, a["height"].as_u64().unwrap_or(55).clamp(24, 120) as u16);
                    format!("{}\n{NOTE}", text(&draw(app, size)?))
                }
            })
        })
    }

    /// One request → its reply (None for notifications).
    async fn handle(&mut self, line: &str) -> Option<Value> {
        let msg: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => return Some(json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": format!("parse error: {e}") } })),
        };
        let id = msg.get("id").filter(|i| !i.is_null())?.clone(); // no id = a notification
        let p = &msg["params"];
        let result = match msg["method"].as_str().unwrap_or("") {
            "initialize" => {
                let want = p["protocolVersion"].as_str().unwrap_or("");
                let version = PROTOCOLS.iter().find(|v| **v == want).unwrap_or(&PROTOCOLS[0]);
                json!({
                    "protocolVersion": version,
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "nifty-terminal", "title": "NIFTY Terminal (read-only)", "version": env!("CARGO_PKG_VERSION") },
                    "instructions": "Read-only market data for Indian index options (NIFTY, BANKNIFTY, SENSEX). Call market_snapshot first and always tell the person which mode the data came from: DEMO is simulated. Explain what the numbers show and what would change the picture. Do not give personalised buy or sell advice or promise returns. This server cannot place, change or cancel orders.",
                })
            }
            "ping" => json!({}),
            "tools/list" => json!({ "tools": tools(self.replay()) }),
            "tools/call" => {
                let (text, bad) = match self.call(p["name"].as_str().unwrap_or(""), &p["arguments"]).await {
                    Ok(t) => (t, false),
                    Err(e) => (format!("{e:#}"), true),
                };
                json!({ "content": [{ "type": "text", "text": text }], "isError": bad })
            }
            other => return Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("method not found: {other}") } })),
        };
        Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
    }
}

/// `nifty-terminal mcp [demo | live | replay DATE [HH:MM] [xSPEED]] [banknifty | sensex]`
pub async fn mcp(args: Vec<String>) -> Result<()> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
    crate::READ_ONLY.store(true, Ordering::SeqCst);
    if is_demo(&args) {
        crate::home::demo_clock();
    }
    let mut srv = Server { start: index_from_args(&args), args, slots: HashMap::new() };
    let mut lines = tokio::io::BufReader::new(tokio::io::stdin()).lines();
    let mut out = tokio::io::stdout();
    let mut tick = tokio::time::interval(Duration::from_millis(200));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            line = lines.next_line() => {
                let Some(line) = line? else { return Ok(()) }; // the AI tool closed the pipe
                if line.trim().is_empty() {
                    continue;
                }
                if let Some(reply) = srv.handle(&line).await {
                    out.write_all(format!("{reply}\n").as_bytes()).await?;
                    out.flush().await?;
                }
            }
            _ = tick.tick() => srv.pump(), // keep charts, OI and signals current between questions
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server() -> Server {
        crate::READ_ONLY.store(true, Ordering::SeqCst);
        Server { args: vec!["mcp".into(), "demo".into()], start: &crate::NIFTY, slots: HashMap::new() }
    }

    async fn ask(s: &mut Server, method: &str, params: Value) -> Value {
        s.handle(&json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string()).await.unwrap()
    }

    #[tokio::test]
    async fn mcp_speaks_the_protocol() {
        let mut s = server();
        let r = ask(&mut s, "initialize", json!({ "protocolVersion": "2025-06-18" })).await;
        assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
        assert!(s.handle(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).await.is_none());
        assert_eq!(s.handle("not json").await.unwrap()["error"]["code"], -32700);
        assert_eq!(ask(&mut s, "nope", json!({})).await["error"]["code"], -32601);
    }

    #[tokio::test]
    async fn no_tool_can_trade() {
        let mut s = server();
        let r = ask(&mut s, "tools/list", json!({})).await;
        let names: Vec<&str> = r["result"]["tools"].as_array().unwrap().iter().filter_map(|t| t["name"].as_str()).collect();
        assert_eq!(names, ["market_snapshot", "option_chain", "signals", "screen"]);
        ask(&mut s, "tools/call", json!({ "name": "market_snapshot" })).await;
        let app = &s.slots["NIFTY"].app;
        assert!(!app.trade.guards.trading_on && app.trade.cmd.is_none() && !app.bot.on && !app.journal_on);
        assert!(ask(&mut s, "tools/call", json!({ "name": "place_order" })).await["result"]["isError"].as_bool().unwrap());
    }

    #[tokio::test]
    async fn demo_tools_answer_with_real_numbers() {
        let mut s = server();
        let get = |r: Value| r["result"]["content"][0]["text"].as_str().unwrap().to_string();
        let snap: Value = serde_json::from_str(&get(ask(&mut s, "tools/call", json!({ "name": "market_snapshot" })).await)).unwrap();
        assert_eq!(snap["mode"], "DEMO");
        assert!(snap["spot"].as_f64().unwrap() > 20_000.0 && snap["pcr"].as_f64().unwrap() > 0.0, "{snap}");
        let ch: Value = serde_json::from_str(&get(ask(&mut s, "tools/call", json!({ "name": "option_chain", "arguments": { "strikes": 3 } })).await)).unwrap();
        assert_eq!(ch["strikes"].as_array().unwrap().len(), 7);
        for (v, _) in VIEWS {
            let t = get(ask(&mut s, "tools/call", json!({ "name": "screen", "arguments": { "view": v.name() } })).await);
            assert!(t.contains("NIFTY") && t.len() > 1_000, "{} is empty", v.name());
        }
        let b: Value = serde_json::from_str(&get(ask(&mut s, "tools/call", json!({ "name": "market_snapshot", "arguments": { "index": "BANKNIFTY" } })).await)).unwrap();
        assert_eq!(b["index"], "BANKNIFTY");
    }
}

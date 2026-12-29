# nifty-terminal: instructions for AI tools

Rust terminal app (ratatui) for NIFTY, BANKNIFTY and SENSEX index options. Data: Zerodha Kite Connect,
or a simulated market. This file is for any coding assistant: Claude, ChatGPT / Codex, Cursor, Grok Build
and others. To *use* the app for market questions, read `.claude/skills/nifty-terminal/SKILL.md`.

## Never

- Read, print, copy or commit `.env`, `.kite_token`, or anything from `journal/`, `reviews/`, `recordings/`,
  `snapshots/`, `style.json`. They hold keys and private trades.
- Place orders, or set `TRADING=on` / `BOT_LIVE=on`. Test with `demo` or `replay` (always paper).
- Add an order, position or funds tool to the MCP server. `src/ai.rs` is read-only on purpose, and a test
  (`no_tool_can_trade`) checks it.
- Weaken a guard in `src/trade.rs` or `src/bot.rs` without the maintainer asking for exactly that.
- Commit market data (`replays/`, `history/`): it comes from the exchange through Kite and isn't ours to share.
- Write profit promises or buy / sell advice in the app or the docs.

## Commands

```bash
cargo build --release                    # about a minute the first time
cargo test --release                     # all offline, no keys needed
./target/release/nifty-terminal snapshot demo
./target/release/nifty-terminal show glance demo --size 180x50 --wait 5
./target/release/nifty-terminal mcp demo # JSON-RPC on stdin / stdout
```

`demo`, `tour`, `replay`, `gui` and no argument open a full-screen app. From a tool, use `show` instead: it
draws the same screen as text. A picture: add `--cells out.json`, then `python3 tools/render_cells.py`.

Tests marked `#[ignore]` read saved days from `replays/`, which only exist after `login` and `fetch`.

## Where things are

| File | What |
|---|---|
| `src/main.rs` | types (`Tick`, `Contract`, `Index`), `App` state, quant maths, start-up, key loop |
| `src/kite.rs` | Kite REST and WebSocket, order task, demo feed |
| `src/ui.rs` | the main screens, popups, help and tour texts |
| `src/trade.rs` | tickets, guards, paper broker, positions |
| `src/signals.rs` | signal rules and scores |
| `src/glance.rs`, `dash.rs`, `vwapview.rs`, `profile.rs`, `orb.rs`, `cycle.rs`, `emaview.rs`, `volview.rs` | one screen each |
| `src/zones.rs`, `levels.rs`, `flow.rs`, `buildup.rs` | OI zones, long-term levels, order flow, price + OI |
| `src/replay.rs`, `fetch.rs` | saved days |
| `src/bot.rs` | Autobot Optimus (paper by default) |
| `src/ai.rs` | `mcp`, `show`, `snapshot` |
| `src/home.rs` | data folder, India time, embedded study results |

More: `docs/ARCHITECTURE.md`.

## Conventions

- `idx()` is the index the current code works for (task-local). Spawn with `spawn_ix`, not `tokio::spawn`,
  and scale NIFTY-sized point distances with `pts(…)`.
- Time is `crate::now()` (demo and replay run on a virtual clock) and always India time (`home::Ist`).
  Don't use `chrono::Local` or `Utc::now()` in features.
- Feeds send `Event`s through a channel; only `App::on_event` changes state; `ui::draw` only reads.
- Paths are relative to the data folder, which `home::enter()` makes the current folder.
- A rule shown on screen needs a backtest or the words "not tested". Keep plain, short wording.
- New screen: add a `View`, draw it, add it to `VIEWS` in `src/ai.rs`, the help text, `docs/CONTROLS.md`,
  and the `demo_views` test.
- Before finishing: `cargo test --release`, look at the changed screen with `show`, no new warnings.

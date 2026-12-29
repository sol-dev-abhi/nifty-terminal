# How it works

```
Kite WebSocket ┐
Kite REST      ├─ tasks ──► Event channel ──► App::on_event ──► App (all state) ──► ui::draw ──► terminal
demo / replay  ┘                                                     │
                                                                     ├─► ai.rs: mcp, show, snapshot (read-only)
keys ──► ticket ──► guards ──► review + y ──► Command channel ──► order task (live only, TRADING=on)
```

- **One index = one `Slot`**: its own `App` and channel. Three run at once; the one on screen is drawn, the others keep collecting.
- **`idx()`** tells any function which index it works for. It is task-local, so shared code needs no index parameter. `pts(x)` scales a
  NIFTY-sized distance to the current index.
- **Nothing blocks the screen.** Network tasks only send events. Drawing only reads.
- **One clock.** `now()` is real time when live and a virtual clock in demo and replay, always in India time.
- **Replay** rebuilds ticks from saved candles; option prices come from Black-Scholes with each option's own implied volatility.
- **Snapshots**: live state is saved every 30 seconds, so a restart carries on where it stopped.

The file list is in [AGENTS.md](../AGENTS.md). To read the code, start with `main.rs` (types, then `App`), then `kite.rs`, then one screen such as `emaview.rs`.

## Read-only mode

`mcp`, `show` and `snapshot` set `READ_ONLY` before anything loads. `build_slot` then never starts the order task or asks Kite for the
account; recording and journaling are off; and the guards refuse every order. The test `no_tool_can_trade` fails if someone adds an order tool.

## Screenshots

```bash
nifty-terminal show glance demo --size 180x50 --wait 45 --cells glance.json
python3 tools/render_cells.py glance.json docs/images/glance.png     # pip install pillow fonttools
```

Always use `demo` for pictures in this repository.

## Releases

Change the version in `Cargo.toml`, add it to `CHANGELOG.md`, then push a tag such as `v0.1.1`. GitHub Actions tests, builds the four
downloads and publishes them with checksums.

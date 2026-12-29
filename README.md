# ⚡ nifty-terminal

[![CI](https://github.com/sol-dev-abhi/nifty-terminal/actions/workflows/ci.yml/badge.svg)](https://github.com/sol-dev-abhi/nifty-terminal/actions/workflows/ci.yml)
[![Download](https://img.shields.io/github/v/release/sol-dev-abhi/nifty-terminal?label=download)](https://github.com/sol-dev-abhi/nifty-terminal/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

A free, open-source terminal for **NIFTY, BANKNIFTY and SENSEX options**, written in Rust. Live option
chain, open interest, VWAP, order book and twelve screens that explain what the numbers mean. Practise on
a simulated market or replay a past day, and let ChatGPT, Claude, Cursor or Grok read the screens for you.

![Six screens of the terminal, on the built-in simulated market](docs/images/views.gif)

> **Educational only, not investment advice.** The authors are not SEBI-registered advisers. Most people
> who trade index options lose money. Real orders are **off** by default. Read [the disclaimer](#disclaimer).

## Watch it first

[![Play the full tour](docs/images/tour-play.jpg)](https://sol-dev-abhi.github.io/nifty-terminal/)

▶ **[How to use it: the full tour, 19 minutes, with chapters](https://sol-dev-abhi.github.io/nifty-terminal/)**. The one-minute overview is on the same page.
([Download the tour](https://github.com/sol-dev-abhi/nifty-terminal/releases/download/v0.1.0/nifty-terminal-tour.mp4), 127 MB)

Both use a replayed day with paper trades. Any result you see in them is one past day, not a promise.

## Start in one minute (no account, no keys)

**1. Get it.** [Download the build](https://github.com/sol-dev-abhi/nifty-terminal/releases/latest) for your
computer and unzip it:

| Computer | File |
|---|---|
| Mac, Apple chip (M1 or newer) | `nifty-terminal-macos-arm64.tar.gz` |
| Mac, Intel chip | `nifty-terminal-macos-x86_64.tar.gz` |
| Windows 10 / 11 | `nifty-terminal-windows-x86_64.zip` |
| Linux (glibc 2.35+, OpenSSL 3) | `nifty-terminal-linux-x86_64.tar.gz` |

**2. Run the guided tour** from the unzipped folder, in a terminal window at least 160 columns wide:

```bash
./nifty-terminal tour
```

On Windows: `.\nifty-terminal.exe tour` in [Windows Terminal](https://aka.ms/terminal).

The builds aren't signed, so the first start may be blocked. [What to click, and how to build it
yourself](docs/INSTALL.md).

**3. Then explore.** `./nifty-terminal demo` is the whole app on a simulated market with paper money.
Press `?` for all keys.

## Use live data

The live data comes from **your own** Zerodha account through Kite Connect. You need a Zerodha account
and a Kite Connect app on the **Connect** plan (₹500 a month when this was written; the free Personal plan has no market data).

| Step | What you do |
|---|---|
| 1 | Create the app and copy its API key and secret: **[step-by-step guide with links](docs/KITE_SETUP.md)** |
| 2 | `nifty-terminal setup` and paste the two values. They stay in a private file on your computer |
| 3 | `nifty-terminal login`, once each trading day: open the link, log in at Zerodha, paste back the address you land on |
| 4 | `nifty-terminal` |

No Zerodha account? The demo works fully without one, and [docs/DATA.md](docs/DATA.md) lists the free public sources for
option-chain data and how to plug in another one.

## Screens

| Key | Screen | What it answers |
|---|---|---|
| `v` | **FULL** and others in turn | everything at once: chain, ladder, liquidity, positions, chart |
| `V` | **GLANCE** | which way, why, and what would change it, in plain words |
| `D` | **DASH** | every level near the price, and ten simple reads with their past hit rate |
| `E` | **EMA** | above or below the 9 to 200 EMAs, on five timeframes |
| `W` | **VWAP** | is the future, or this option, cheap or stretched today |
| `H` | **PROFILE** | at which prices most of the volume traded |
| `R` | **ORB** | opening range and yesterday's high / low breakouts |
| `Y` | **CYCLE** | 15-minute time cycles and their breaks |
| `U` | **VOLUME** | who is in a hurry, minute by minute |
| `M` | **ALL INDICES** | NIFTY, BANKNIFTY and SENSEX side by side |

<table>
<tr><td><b>FULL</b><br><img src="docs/images/full.png" alt="Option chain with OI zones, price ladder, liquidity and chart"></td>
<td><b>GLANCE</b><br><img src="docs/images/glance.png" alt="Direction, votes, plain-words summary and level map"></td></tr>
<tr><td><b>VWAP</b><br><img src="docs/images/vwap.png" alt="Future against VWAP bands, options against their own VWAP"></td>
<td><b>DASH</b><br><img src="docs/images/dash.png" alt="All levels and ten reads with backtested hit rates"></td></tr>
<tr><td><b>PROFILE</b><br><img src="docs/images/profile.png" alt="Volume at price for the future and four options"></td>
<td><b>EMA</b><br><img src="docs/images/ema.png" alt="Price against six EMAs on five timeframes"></td></tr>
</table>

All pictures here are the built-in **simulated** market.

## Controls

Press `?` in the app for the full list, or see [docs/CONTROLS.md](docs/CONTROLS.md).

| Look around | | Trade (paper in demo and replay) | |
|---|---|---|---|
| `↑ ↓` | strike | `B` / `S` | buy / sell ticket |
| `← →` | call / put | `+ −` · `] [` · `} {` | lots ±1 · ±10 · ±100 |
| `a` | back to at-the-money | `Enter`, then `y` | review, then send |
| `g` | chain: OI → Greeks → day range | `X` | exit the selected option |
| `m` | how many strikes count for PCR and walls | `Z` | exit everything |
| `t` | time window or candle size | `C` | cancel open orders |
| `i` | signals | `o` | positions / orders |
| `w` | possible paths from past days | `P` | strategies and payoff chart |
| `F` | is this level real? | `s` `r` `d` | add support, add resistance, delete |
| `I` | next index | `q` | quit |

## Replay a past day

```bash
nifty-terminal login
nifty-terminal fetch 20                       # save the last 20 trading days
nifty-terminal replay 2026-12-18 10:30 x60    # date, start time, speed
```

`space` pauses, `<` `>` change speed, `,` `.` jump 5 minutes, `{` `}` jump 30. Trades are always paper.
Saved days stay on your computer: exchange data isn't free to redistribute, so none ships here.

## Use it with ChatGPT, Claude, Cursor, Grok Build…

The app has a built-in **read-only [MCP](https://modelcontextprotocol.io) server**. Your AI tool can read the option
chain, the key numbers and every screen, and explain them. **It cannot place orders and never sees your keys,
positions or funds.**

Ask things like *"What does the NIFTY snapshot show, and what disagrees?"* or *"Explain this VWAP screen to a beginner."*

```bash
claude mcp add nifty-terminal -- /full/path/to/nifty-terminal mcp demo     # Claude Code
codex mcp add nifty-terminal -- /full/path/to/nifty-terminal mcp demo      # ChatGPT desktop + Codex
grok mcp add nifty-terminal -- /full/path/to/nifty-terminal mcp demo       # Grok Build
```

Claude Desktop, Cursor and others take the same thing as JSON:

```json
{ "mcpServers": { "nifty-terminal": { "command": "/full/path/to/nifty-terminal", "args": ["mcp", "demo"] } } }
```

Change `demo` to `live` or to `replay 2026-12-18` for real data. **[Step by step for each tool](docs/AI_TOOLS.md).**
Tools without MCP can run `nifty-terminal snapshot` (JSON) and `nifty-terminal show glance` (text).

Working on the code with an AI? [AGENTS.md](AGENTS.md) tells it how the project works, and the repo carries a ready
[skill](.claude/skills/nifty-terminal/SKILL.md) and MCP settings for Claude Code, Codex and Cursor.

## Safety

- **Real orders are off.** They need `TRADING=on` in `.env`, plus a review and a `y` for every order.
- When on, small limits apply until you change them: 20 lots an order, no new trades after a ₹10,000 loss in a day,
  no adding to a losing position. Exits are never blocked.
- **The auto-trading bot is paper only** unless you also set `BOT_LIVE=on`. It is there to study rules.
- Your keys and the daily token are in files only your user can read, and git ignores them.
- The app talks only to Zerodha's Kite servers. No tracking, no server of ours.

Details and all settings: [docs/CONFIGURATION.md](docs/CONFIGURATION.md).

## What the studies found

Every rule on screen was tested on past days, and the results are shown next to it, good or bad. In short: **most
popular rules are close to a coin flip**, the best simple reads were right about 6 times in 10, and Gann levels did no
better than random. The samples are small. [Read the studies](docs/STUDIES.md).

## Documentation

| | |
|---|---|
| [Install](docs/INSTALL.md) | downloads, first-start warnings, building from source, updating |
| [Kite setup](docs/KITE_SETUP.md) | getting API keys, logging in, common errors |
| [Controls](docs/CONTROLS.md) | every key and command |
| [Settings](docs/CONFIGURATION.md) | `.env`, where your files are, orders and limits |
| [Data](docs/DATA.md) | what comes from where, public sources, limits |
| [AI tools](docs/AI_TOOLS.md) | ChatGPT, Codex, Claude, Cursor, Grok Build, others |
| [Studies](docs/STUDIES.md) | backtests and how to rerun them |
| [Architecture](docs/ARCHITECTURE.md) | how the code fits together |
| [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md) · [Changelog](CHANGELOG.md) | |

## Disclaimer

This software is for education and research. It is not investment advice, a recommendation, or a research report, and
its authors are not registered with SEBI. Signals, scores, "plans" and backtests are rules applied to data; they are often
wrong. Options can lose their whole value, and selling them can lose more. SEBI's own studies found that about nine in ten
individual traders lost money in equity derivatives. If you switch real orders on, every order and every loss
is yours. Not affiliated with Zerodha, NSE or BSE; their names belong to them. No warranty: see [LICENSE](LICENSE).

If trading is hurting you or your family, please talk to someone. In India, Tele-MANAS is free, day and night: **14416**.

## License

[MIT](LICENSE)

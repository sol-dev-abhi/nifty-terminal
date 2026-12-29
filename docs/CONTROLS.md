# Controls

Press `?` in the app for this list, or `n` in the demo for the guided tour.

## Screens

| Key | Screen |
|---|---|
| `v` | next: FULL, MINIMAL, BOOK, FUTURES, … |
| `V` | GLANCE: direction, reasons, plain-words summary, map of levels |
| `D` | DASH: all levels and tested reads |
| `E` | EMA |
| `W` | VWAP |
| `H` | PROFILE: volume at price |
| `R` | ORB: opening range and yesterday's range |
| `Y` | CYCLE: time cycles |
| `U` | VOLUME: one row per minute |
| `M` | all three indices side by side (`Esc` back) |
| `I` | next index: NIFTY → BANKNIFTY → SENSEX |

The same capital letter again goes back to FULL.

## Moving and settings

| Key | |
|---|---|
| `↑ ↓` or `k j` | strike |
| `← →` or `h l` | call / put |
| `a` | back to at-the-money |
| `g` | chain: OI → Greeks → day range |
| `m` | strikes counted for PCR, max pain and walls: ±5, ±10, ±20, all |
| `t` | chart window, candle size, or time window, depending on the screen |
| `z` `f` `L` | ladder: row size, re-centre, classic 5-level book |
| `s` `r` `d` | add a support, add a resistance, delete the nearest one |
| `Ctrl-L` | redraw a garbled screen |
| `?` · `q` | help · quit |

## Windows

| Key | |
|---|---|
| `i` | signals. Inside: `1`–`9` `0` switch rules on and off, `n` minimum score, `c` most per day, `h` hold time |
| `e` · `u` | open a ticket for the latest signal · dismiss it |
| `F` | is this level real? Five checks on the nearest support and resistance |
| `w` | possible paths, from how past days behaved |
| `A` | review of the last sessions and today's map |
| `P` | strategies and payoff. `1`–`7` pick one, `8` your positions, `<` `>` distance, `[` `]` hedge width |
| `O` · `T` | Autobot Optimus on / off (paper only by default) · its trades |

## Trading (paper in demo and replay)

| Key | |
|---|---|
| `B` / `S` | ticket to buy / sell the selected option. Sells always get a hedge |
| `+ −` · `] [` · `} {` | lots ±1 · ±10 · ±100 |
| `Tab` | market / limit |
| `h` | add or remove a hedge on a buy |
| `Enter`, then `y` | review, then send. Any other key cancels |
| `X` | exit the selected option with all its lots |
| `Z` | exit every position of this index |
| `C` | cancel this option's open orders (`a` = all) |
| `o` | positions / open orders |

## Replay

| Key | |
|---|---|
| `space` | pause |
| `<` `>` | slower, faster (1× to 480×) |
| `,` `.` | back, forward 5 minutes |
| `{` `}` | back, forward 30 minutes |
| `0` | back to 09:15 |

## Commands

Add `banknifty` or `sensex` to any of them.

| Command | |
|---|---|
| `nifty-terminal tour` | guided tour |
| `nifty-terminal demo` | simulated market |
| `nifty-terminal setup` · `login` | save your keys · daily login |
| `nifty-terminal` | live |
| `nifty-terminal fetch 20` | save the last 20 trading days, and 2 years of daily candles |
| `nifty-terminal replay 2026-12-18 10:30 x60` | replay a saved day |
| `nifty-terminal gui demo` | the window version (without `demo`: live) |
| `nifty-terminal show VIEW [demo\|live\|replay DATE TIME]` | print one screen as text. `--size 200x55`, `--wait 20` (seconds of data first) |
| `nifty-terminal snapshot [demo\|live\|replay DATE TIME]` | key numbers as JSON |
| `nifty-terminal mcp [demo\|live\|replay DATE]` | MCP server for AI tools |
| `nifty-terminal review` · `learn` · `style` · `backtest` · `*-test` | see [STUDIES.md](STUDIES.md) |
| `nifty-terminal home` · `help` · `version` | |

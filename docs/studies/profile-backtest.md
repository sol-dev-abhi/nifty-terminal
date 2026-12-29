# Volume profile backtest

> About this file: a backtest on a limited number of past days, with rules partly chosen on the same days. Real results are usually worse. Educational only, not investment advice.

Made by `nifty-terminal profile-test` from 136 pairs of saved days (5-minute future candles; each candle's volume spread over its high–low). Value area = 70% of the day's volume around the POC (busiest price). Read by the PROFILE view (H).

## Yesterday's levels today (all 3 indices)

First touch after 09:30. Held = moved 0.15% away from it before a 5-min close 0.1% through it (within 1 hour).

| level | held |
|---|---|
| random level (control) | 80 of 193 (41%) |
| yesterday's POC | 31 of 68 (46%) |
| yesterday's VAH | 34 of 70 (49%) |
| yesterday's VAL | 21 of 55 (38%) |

| index | per level |
|---|---|
| NIFTY | random level (control) 29/72 40% · yesterday's POC 16/25 64% · yesterday's VAH 18/30 60% · yesterday's VAL 4/19 21% |
| BANKNIFTY | random level (control) 30/65 46% · yesterday's POC 9/23 39% · yesterday's VAH 8/18 44% · yesterday's VAL 12/21 57% |
| SENSEX | random level (control) 21/56 38% · yesterday's POC 6/20 30% · yesterday's VAH 8/22 36% · yesterday's VAL 5/15 33% |

## Where the open sits against yesterday's value → where the day closed

| open | closed above | inside | below |
|---|---|---|---|
| above value (45 days) | 69% | 20% | 11% |
| inside value (63 days) | 52% | 19% | 29% |
| below value (28 days) | 18% | 14% | 68% |

## The "80% rule"

Opened outside yesterday's value, then two 30-min closes back inside → reached the far side of the value area the same day: 10 of 30 (33%).

## Options against their own value area (ATM, 15-min candles, next 1 hour)

| option | where | n | avg | went up |
|---|---|---|---|---|
| other side | below VAL | 98 | -2.4% | 53% |
| other side | inside value | 491 | -2.7% | 42% |
| trend side | above VAH | 94 | -4.0% | 35% |
| trend side | inside value | 495 | +2.0% | 49% |

Trend side = CE when the future is above its VWAP, PE when below.

Educational only, not investment advice.

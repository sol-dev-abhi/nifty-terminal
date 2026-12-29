# Opening range and yesterday's high / low breakouts: 1-year backtest

> About this file: a backtest on a limited number of past days, with rules partly chosen on the same days. Real results are usually worse. Educational only, not investment advice.

**Data.** 5-min candles from Kite for NIFTY 50, NIFTY BANK and SENSEX, 19 Dec 2025 → 18 Dec 2026 (246 full days each). Index candles have no volume, and Kite gives no continuous intraday futures. So over the year, "volume" is NIFTYBEES (NIFTY, SENSEX) or BANKBEES (BANKNIFTY) volume. It only loosely tracks futures volume (correlation 0.30–0.44 on the saved days). The setups were re-checked with real futures volume on the saved days (`nifty-terminal orb-test`, below).

**What was tested** (672 settings per index, 2,016 in all):

- **Levels:** the first 5 / 15 / 30 / 60 minutes' high and low, and yesterday's high and low (PD).
- **Trigger:** the first close beyond the level on a 5 / 15 / 30-min candle. Only the first break of each side each day counts.
- **Filters:**
  - none
  - volume: the breakout candle at ≥ 1.5× the same time slot's 20-day median
  - big candle: candle range ≥ 1.5×
  - an opening-range break that is also beyond yesterday's level
- **Entries:**
  - `now`: on the break
  - `rt`: a 5-min retest of the level that closes back beyond it
  - `rtc`: a retest, then a 5-min close beyond the retest candle
  - `fade`: the break fails (a 5-min close back through the level by 0.05%) → trade the other way
- **Stops:** 0.05% past the level, the retest candle, or the extreme since the break (for `fade`).
- **Exits:** 1R, 2R, 15:15, or stop to entry after +1R.
- **Rules:** entries until 14:30. A candle that hits both the stop and the target counts as the stop.
- **Results:** in basis points (bp) of the index. 1 bp ≈ 2.6 NIFTY pts, 5.7 BANKNIFTY pts, 8.3 SENSEX pts.
- **Check on unseen days:** each setting's first half of the year (H1, Dec–Jun) against its second half (H2, Jun–Dec).

## 1. Entering on the break makes almost nothing

| plain break, exit 15:15 | NIFTY | BANKNIFTY | SENSEX |
|---|---:|---:|---:|
| 15-min range, 15-min close | n 262 · won 28% · +2.9 bp | n 254 · 24% · +2.9 | n 253 · 30% · +5.5 |
| 30-min range, 5-min close | n 251 · 20% · +1.4 | n 239 · 22% · +5.9 | n 252 · 20% · +1.9 |
| yesterday's H/L, 15-min close | n 191 · 37% · +0.0 | n 187 · 28% · +2.2 | n 190 · 40% · +3.1 |
| … with volume | n 71 · 44% · +2.8 | n 79 · 35% · +6.9 | n 70 · 44% · +5.4 |

That is 1–7 bp before costs. Most breaks come back first.

## 2. Yesterday's high / low, 15-min close with volume, then a 5-min retest

| entry after the 15-min volume break | NIFTY | BANKNIFTY | SENSEX |
|---|---|---|---|
| on the break | +2.8 bp (n 71) | +6.9 (n 79) | +5.4 (n 70) |
| retest that bounces (`rt`) | +11.6 (n 29) · H1 +18.1 / H2 +8.2 | +5.7 (n 34) · H2 −4.0 | −0.7 (n 23) · H2 −8.3 |
| **retest + confirm (`rtc`)** | **+22.1 (n 18), won 61%, H1 +27.6 / H2 +18.7** | +11.5 (n 17) · H2 −6.7 | +9.0 (n 11) · H2 −5.5 |

- **NIFTY:** the retest + confirm was the best single result: about +53 pts a trade, and both halves of the year were strong.
- **The catch:** only 18 trades in a year, about one every 3 weeks.
- **BANKNIFTY and SENSEX:** it made money in the first half and lost in the second. So it isn't reliable there.

## 3. What held on every index and both halves

Ranked by the worst half on any index, with ≥ 10 trades in each half. 74 of the 672 settings were positive in all 6 halves; luck alone would give about 10. The best two families:

| setup | NIFTY | BANKNIFTY | SENSEX |
|---|---|---|---|
| **A** · 30-min range breaks on a 5-min close (volume) → 5-min retest → close beyond the retest candle → with it, exit 15:15 | n 54 · won 50% · +10.6 bp (+25 pts) · H1 +7.9 / H2 +12.0 | n 52 · 38% · +14.3 (+82) · +17.1 / +10.6 | n 49 · 45% · +12.5 (+97) · +16.8 / +9.4 |
| **B** · yesterday's H/L breaks on a 5-min close (volume) → a 5-min close back through it → the other way, target 2R | n 35 · 49% · +10.3 (+25) · +11.1 / +9.7 | n 53 · 45% · +10.0 (+57) · +9.3 / +10.6 | n 40 · 55% · +17.3 (+135) · +25.3 / +11.4 |

How sturdy they are:
- **Volume threshold 1.2× / 1.5× / 2.0× and retest/buffer distance 0.03% / 0.05% / 0.10%:** A was positive in all 27 combinations across the 3 indices. B was positive in 26 of 27; the one miss was −0.1.
- **Not just the year's trend:** NIFTY was flat over the year (25,911 → 25,808), and longs and shorts both paid on NIFTY and SENSEX. For setup A on NIFTY: longs +10.6 bp, shorts +10.5.

## 4. Why ATM weekly options are the wrong tool

Trades last 2¼–2¾ hours. The option estimate uses ATM delta 0.5, about 1 bp for spread and charges, and decay of about 5 bp of the index per day.

Decay takes about 70% of the edge from an ATM weekly option held for 2–3 hours. Use futures, or an ITM / next-week option (higher delta, slower decay). These are backtest figures on one year of data, not a forecast.

## 5. With real futures volume (saved days, the terminal's own code)

`nifty-terminal orb-test` covers 44 NIFTY days and 23 BANKNIFTY / SENSEX days after a 21-day volume baseline. It is the same code as the ORB screen (key R).

| | NIFTY | BANKNIFTY | SENSEX |
|---|---|---|---|
| A | n 21 · won 67% · +63 pts (+25.9 bp) | n 10 · 50% · +0.9 bp | n 9 · 56% · +17.8 bp |
| B | n 18 · 39% · +4.9 bp | n 11 · 18% · −17.2 bp | n 7 · 57% · +36.4 bp |
| C | n 9 · 44% · +10.8 bp | n 4 · 75% | n 2 |

NIFTY A held up well with real volume. The other cells are too small to judge either way: BANKNIFTY B's 11 trades lost.

## The rules, as tested

1. **Before 09:45:** nothing to do. Note yesterday's high and low.
2. **Setup A:** after 09:45, wait for a 5-min close beyond the 30-min range on volume ≥ 1.5×. Then wait for price to come back to the level (within ~13 NIFTY pts). Enter on the first 5-min close beyond that retest candle. Stop just past the retest candle. Hold to 15:15.
3. **Setup B:** when yesterday's high or low breaks on a volume 5-min close and a 5-min candle then closes back through it, go the other way. Stop just past the extreme since the break. Target 2× the risk.
4. **Setup C (15-min version):** use it on NIFTY only.
5. Take only the first break of each side each day, and no entries after 14:30.
6. **Expect it:** about half the trades lose, with runs of 5–10 losses. Size so that 10 losses in a row are survivable.

Educational only, not investment advice.

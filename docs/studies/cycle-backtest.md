# Time-cycle backtest

> About this file: a backtest on a limited number of past days, with rules partly chosen on the same days. Real results are usually worse. Educational only, not investment advice.

Made by `nifty-terminal cycle-test` from the saved days in replays/ (index 1-minute candles → 15-minute). Cycle = 25 candles of 15 minutes counted from 2026-10-28 11:00 (CYCLE_LEN / CYCLE_ANCHOR), trading days only. A break = the first 15-minute CLOSE beyond the previous cycle's high or low (once per direction per cycle). Moves are index points from that close, in the break's direction. Read by the CYCLE view (Y) and signal 10.

## NIFTY (66 days, 1630 candles, 60 breaks)

| after the break | all | buys | sells |
|---|---|---|---|
| 1 hour | 63% · +25.4 · n 60 | 62% · +39.1 · n 34 | 65% · +7.4 · n 26 |
| 2 hours | 73% · +40.8 · n 60 | 76% · +49.8 · n 34 | 69% · +29.1 · n 26 |
| 4 hours | 63% · +38.3 · n 60 | 68% · +56.7 · n 34 | 58% · +14.2 · n 26 |
| 1 day | 54% · +27.7 · n 59 | 64% · +57.1 · n 33 | 42% · -9.6 · n 26 |

The index drifted +23.0 pts per 4 hours over these days; 4h move beyond that drift: 65% · +35.2 · n 60.

Closed back through the level within 4 hours: 55%. Those: 4h 36% · -41.6 · n 33 · never closed back: 4h 96% · +136.0 · n 27. Entry was a median 12 pts past the level.

**Rule: exit on a 15-min close back through the level, else after 4 hours:** 43% · +38.7 · n 60 · total +2324 pts.

**Is the start time special?** Of all 25 start times for 25-candle cycles, the configured one ranked 2 by the rule's total (+2324 pts; median of all start times +1311); 96% of start times made money with the rule.

| cycle length | 4h avg (median over start times) | 4h win | rule total | breaks |
|---|---|---|---|---|
| 20 | +17.9 | 58% | +1466 | 69 |
| 25 ← | +17.2 | 58% | +1311 | 56 |
| 30 | +23.9 | 57% | +1063 | 47 |
| 35 | +27.9 | 59% | +950 | 40 |
| 40 | +26.7 | 59% | +805 | 34 |
| 43 | +33.7 | 61% | +1032 | 31 |
| 45 | +24.0 | 61% | +773 | 30 |
| 50 | +32.5 | 61% | +393 | 27 |
| 55 | +28.5 | 60% | +459 | 24 |
| 60 | +13.9 | 57% | +413 | 22 |
| 70 | +9.8 | 50% | +192 | 19 |

## BANKNIFTY (45 days, 1105 candles, 39 breaks)

| after the break | all | buys | sells |
|---|---|---|---|
| 1 hour | 49% · +23.6 · n 39 | 50% · +26.4 · n 24 | 47% · +19.2 · n 15 |
| 2 hours | 56% · -6.4 · n 39 | 54% · +8.7 · n 24 | 60% · -30.6 · n 15 |
| 4 hours | 59% · +79.1 · n 39 | 58% · +168.9 · n 24 | 60% · -64.7 · n 15 |
| 1 day | 53% · +34.1 · n 38 | 65% · +227.6 · n 23 | 33% · -262.6 · n 15 |

The index drifted +124.2 pts per 4 hours over these days; 4h move beyond that drift: 59% · +50.4 · n 39.

Closed back through the level within 4 hours: 67%. Those: 4h 42% · -69.6 · n 26 · never closed back: 4h 92% · +376.5 · n 13. Entry was a median 74 pts past the level.

**Rule: exit on a 15-min close back through the level, else after 4 hours:** 31% · +36.5 · n 39 · total +1422 pts.

**Is the start time special?** Of all 25 start times for 25-candle cycles, the configured one ranked 3 by the rule's total (+1422 pts; median of all start times +129); 56% of start times made money with the rule.

| cycle length | 4h avg (median over start times) | 4h win | rule total | breaks |
|---|---|---|---|---|
| 20 | +65.5 | 57% | +236 | 45 |
| 25 ← | +65.9 | 56% | +129 | 37 |
| 30 | +56.7 | 58% | -450 | 32 |
| 35 | +94.0 | 62% | +602 | 27 |
| 40 | +72.9 | 58% | -70 | 24 |
| 43 | +69.4 | 55% | -264 | 22 |
| 45 | +15.7 | 55% | -229 | 21 |
| 50 | +35.5 | 53% | +153 | 19 |
| 55 | +29.6 | 56% | -316 | 17 |
| 60 | +20.9 | 50% | -310 | 16 |
| 70 | +43.7 | 54% | +161 | 13 |

## SENSEX (45 days, 1105 candles, 36 breaks)

| after the break | all | buys | sells |
|---|---|---|---|
| 1 hour | 67% · +97.2 · n 36 | 68% · +123.3 · n 22 | 64% · +56.2 · n 14 |
| 2 hours | 75% · +145.7 · n 36 | 73% · +168.4 · n 22 | 79% · +110.1 · n 14 |
| 4 hours | 61% · +131.0 · n 36 | 68% · +233.0 · n 22 | 50% · -29.2 · n 14 |
| 1 day | 60% · +137.5 · n 35 | 76% · +313.6 · n 21 | 36% · -126.7 · n 14 |

The index drifted +155.0 pts per 4 hours over these days; 4h move beyond that drift: 61% · +96.6 · n 36.

Closed back through the level within 4 hours: 64%. Those: 4h 44% · -36.1 · n 23 · never closed back: 4h 92% · +426.6 · n 13. Entry was a median 52 pts past the level.

**Rule: exit on a 15-min close back through the level, else after 4 hours:** 33% · +47.4 · n 36 · total +1706 pts.

**Is the start time special?** Of all 25 start times for 25-candle cycles, the configured one ranked 8 by the rule's total (+1706 pts; median of all start times +1331); 76% of start times made money with the rule.

| cycle length | 4h avg (median over start times) | 4h win | rule total | breaks |
|---|---|---|---|---|
| 20 | +37.6 | 56% | +894 | 43 |
| 25 ← | +8.0 | 56% | +1331 | 35 |
| 30 | +18.5 | 54% | +722 | 28 |
| 35 | +11.1 | 56% | +624 | 24 |
| 40 | +53.0 | 57% | +801 | 20 |
| 43 | +76.7 | 58% | +668 | 19 |
| 45 | +57.4 | 56% | +520 | 18 |
| 50 | +52.6 | 53% | -234 | 17 |
| 55 | +77.5 | 54% | +379 | 14 |
| 60 | +67.7 | 50% | +93 | 13 |
| 70 | +90.9 | 50% | +298 | 12 |

Small samples (one break every ~2 days). Educational only, not investment advice.

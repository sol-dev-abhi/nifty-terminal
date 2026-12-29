# Breakouts and breakdowns

> About this file: a backtest on a limited number of past days, with rules partly chosen on the same days. Real results are usually worse. Educational only, not investment advice.

Made by `nifty-terminal breakout-test` from the saved 1-minute index candles (volume from the 5-minute future). A break = price trades beyond the level, after 09:30. Levels: the day's high / low (standing at least 15 min, after 09:30), yesterday's high / low, the 5-day high / low. Entry = the close of the confirming candle. High volume = the futures 5-min window of the break traded ≥ 1.5× the average of the 12 before it.

Columns: **back** = a 1-min close back through the level within 15 min · **held** = still beyond the level 15 min later · **+30m / +60m** = move from the entry in the break's direction, in bp (0.01%; NIFTY 26000: 1 bp ≈ 2.6 pts) · **win** = +60m above 0 · **late** = how far past the level the entry was (bp).

## NIFTY

| level | confirmation | volume | n | back | held | +30m | +60m | win | late |
|---|---|---|---|---|---|---|---|---|---|
| 5-day H/L | 1×1m close | any volume | 10 | 60% | 80% | -4.7 | +0.7 | 80% | +1.6 |
| 5-day H/L | 2×1m close | any volume | 9 | 67% | 67% | +0.0 | +9.8 | 89% | +5.0 |
| 5-day H/L | 3×1m close | any volume | 9 | 67% | 67% | -0.6 | +7.4 | 78% | +7.4 |
| 5-day H/L | touch | any volume | 10 | 70% | 80% | -4.2 | +3.3 | 80% | +0.5 |
| day's H/L | 15m close | any volume | 68 | 50% | 69% | +2.0 | +2.0 | 60% | +5.7 |
| day's H/L | 15m close | high volume | 30 | 37% | 77% | +2.8 | +5.8 | 57% | +6.9 |
| day's H/L | 15m close | normal volume | 38 | 61% | 63% | +1.4 | -1.0 | 63% | +4.7 |
| day's H/L | 1×1m close | any volume | 114 | 76% | 54% | +1.6 | +1.8 | 59% | +2.1 |
| day's H/L | 1×1m close | high volume | 45 | 69% | 60% | +2.5 | +4.2 | 58% | +2.5 |
| day's H/L | 1×1m close | normal volume | 69 | 81% | 51% | +1.1 | +0.3 | 59% | +1.9 |
| day's H/L | 2×15m close | any volume | 46 | 17% | 89% | +4.4 | +3.8 | 57% | +11.7 |
| day's H/L | 2×15m close | high volume | 23 | 17% | 91% | +8.4 | +7.9 | 65% | +12.4 |
| day's H/L | 2×15m close | normal volume | 23 | 17% | 87% | +0.5 | -0.2 | 48% | +10.9 |
| day's H/L | 2×1m close | any volume | 107 | 71% | 59% | +1.0 | +2.1 | 56% | +3.6 |
| day's H/L | 2×1m close | high volume | 43 | 63% | 70% | +1.8 | +4.7 | 56% | +4.0 |
| day's H/L | 2×1m close | normal volume | 64 | 77% | 52% | +0.4 | +0.3 | 56% | +3.3 |
| day's H/L | 3×1m close | any volume | 95 | 63% | 63% | +1.4 | +3.5 | 60% | +4.3 |
| day's H/L | 3×1m close | high volume | 41 | 56% | 71% | +2.4 | +5.4 | 59% | +4.4 |
| day's H/L | 3×1m close | normal volume | 54 | 69% | 57% | +0.6 | +2.0 | 61% | +4.2 |
| day's H/L | 5m close | any volume | 63 | 70% | 59% | +0.4 | +0.4 | 59% | +3.5 |
| day's H/L | 5m close | high volume | 32 | 59% | 66% | -1.6 | +2.2 | 56% | +4.4 |
| day's H/L | 5m close | normal volume | 31 | 81% | 52% | +2.5 | -1.4 | 61% | +2.6 |
| day's H/L | retest | any volume | 84 | 39% | 71% | +1.9 | +4.4 | 62% | +7.2 |
| day's H/L | retest | high volume | 36 | 36% | 75% | +3.8 | +5.6 | 61% | +7.5 |
| day's H/L | retest | normal volume | 48 | 42% | 69% | +0.4 | +3.5 | 62% | +7.0 |
| day's H/L | touch | any volume | 119 | 85% | 55% | +2.1 | +1.6 | 56% | +0.6 |
| day's H/L | touch | high volume | 46 | 72% | 65% | +2.8 | +4.0 | 59% | +1.5 |
| day's H/L | touch | normal volume | 73 | 93% | 48% | +1.8 | +0.2 | 55% | +0.1 |
| yesterday's H/L | 15m close | any volume | 9 | 44% | 56% | +7.2 | +8.1 | 78% | +6.3 |
| yesterday's H/L | 1×1m close | any volume | 18 | 78% | 50% | -1.7 | -1.4 | 61% | +2.0 |
| yesterday's H/L | 1×1m close | normal volume | 12 | 75% | 42% | +0.8 | -0.2 | 58% | +2.0 |
| yesterday's H/L | 2×1m close | any volume | 15 | 80% | 53% | +1.4 | +1.8 | 67% | +4.6 |
| yesterday's H/L | 2×1m close | normal volume | 11 | 82% | 36% | -2.8 | -3.5 | 55% | +4.4 |
| yesterday's H/L | 3×1m close | any volume | 14 | 71% | 64% | +1.9 | +3.8 | 71% | +6.6 |
| yesterday's H/L | 3×1m close | normal volume | 10 | 70% | 60% | -4.0 | +0.6 | 60% | +6.4 |
| yesterday's H/L | 5m close | any volume | 8 | 62% | 62% | +9.2 | +9.4 | 75% | +4.0 |
| yesterday's H/L | retest | any volume | 14 | 43% | 64% | +0.6 | -0.1 | 57% | +8.8 |
| yesterday's H/L | retest | normal volume | 10 | 40% | 60% | -5.6 | -3.4 | 50% | +9.0 |
| yesterday's H/L | touch | any volume | 18 | 83% | 50% | -0.2 | +1.0 | 61% | +0.7 |
| yesterday's H/L | touch | normal volume | 12 | 83% | 42% | +3.3 | +2.8 | 58% | +0.2 |

## All 3 indices pooled

| level | confirmation | volume | n | back | held | +30m | +60m | win | late |
|---|---|---|---|---|---|---|---|---|---|
| 5-day H/L | 15m close | any volume | 17 | 59% | 53% | +0.4 | +5.9 | 65% | +7.8 |
| 5-day H/L | 15m close | high volume | 8 | 62% | 50% | -3.3 | +5.0 | 62% | +9.2 |
| 5-day H/L | 15m close | normal volume | 9 | 56% | 56% | +3.8 | +6.6 | 67% | +6.5 |
| 5-day H/L | 1×1m close | any volume | 26 | 58% | 69% | -0.5 | +1.2 | 62% | +2.7 |
| 5-day H/L | 1×1m close | high volume | 13 | 62% | 62% | -4.5 | +0.9 | 69% | +2.3 |
| 5-day H/L | 1×1m close | normal volume | 13 | 54% | 77% | +3.5 | +1.5 | 54% | +3.2 |
| 5-day H/L | 2×15m close | any volume | 9 | 44% | 78% | -0.1 | +4.2 | 78% | +16.0 |
| 5-day H/L | 2×1m close | any volume | 25 | 60% | 64% | -1.0 | +2.1 | 64% | +6.1 |
| 5-day H/L | 2×1m close | high volume | 12 | 58% | 67% | -1.1 | +6.8 | 75% | +5.1 |
| 5-day H/L | 2×1m close | normal volume | 13 | 62% | 62% | -0.9 | -2.2 | 54% | +7.1 |
| 5-day H/L | 3×1m close | any volume | 23 | 61% | 65% | +0.0 | +1.7 | 65% | +8.7 |
| 5-day H/L | 3×1m close | high volume | 12 | 58% | 67% | -1.0 | +4.5 | 75% | +6.7 |
| 5-day H/L | 3×1m close | normal volume | 11 | 64% | 64% | +1.2 | -1.4 | 55% | +10.8 |
| 5-day H/L | 5m close | any volume | 18 | 56% | 72% | +1.5 | +2.6 | 56% | +6.3 |
| 5-day H/L | 5m close | high volume | 9 | 56% | 67% | -2.0 | +4.9 | 56% | +6.3 |
| 5-day H/L | 5m close | normal volume | 9 | 56% | 78% | +5.0 | +0.2 | 56% | +6.3 |
| 5-day H/L | retest | any volume | 20 | 60% | 55% | -1.1 | +0.6 | 55% | +10.3 |
| 5-day H/L | retest | high volume | 11 | 55% | 64% | -1.9 | +1.1 | 55% | +8.9 |
| 5-day H/L | retest | normal volume | 9 | 67% | 44% | -0.1 | +0.1 | 56% | +12.1 |
| 5-day H/L | touch | any volume | 30 | 70% | 67% | -5.4 | -3.5 | 53% | +1.0 |
| 5-day H/L | touch | high volume | 14 | 71% | 64% | -11.4 | -6.3 | 64% | +0.7 |
| 5-day H/L | touch | normal volume | 16 | 69% | 69% | -0.2 | -1.0 | 44% | +1.2 |
| day's H/L | 15m close | any volume | 162 | 46% | 73% | +2.5 | +2.6 | 56% | +6.5 |
| day's H/L | 15m close | high volume | 71 | 35% | 82% | +4.3 | +4.0 | 54% | +7.7 |
| day's H/L | 15m close | normal volume | 91 | 55% | 66% | +1.1 | +1.5 | 57% | +5.5 |
| day's H/L | 1×1m close | any volume | 278 | 74% | 58% | +2.5 | +2.6 | 58% | +2.3 |
| day's H/L | 1×1m close | high volume | 113 | 66% | 65% | +3.9 | +3.5 | 58% | +2.5 |
| day's H/L | 1×1m close | normal volume | 165 | 79% | 53% | +1.6 | +2.1 | 58% | +2.1 |
| day's H/L | 2×15m close | any volume | 116 | 22% | 86% | +3.5 | +3.3 | 56% | +14.0 |
| day's H/L | 2×15m close | high volume | 58 | 17% | 91% | +5.8 | +2.7 | 55% | +14.5 |
| day's H/L | 2×15m close | normal volume | 58 | 28% | 81% | +1.3 | +3.9 | 57% | +13.5 |
| day's H/L | 2×1m close | any volume | 254 | 64% | 63% | +1.6 | +2.4 | 54% | +4.2 |
| day's H/L | 2×1m close | high volume | 108 | 56% | 70% | +2.6 | +2.8 | 56% | +4.6 |
| day's H/L | 2×1m close | normal volume | 146 | 70% | 57% | +0.8 | +2.1 | 52% | +3.9 |
| day's H/L | 3×1m close | any volume | 232 | 57% | 66% | +1.9 | +3.3 | 54% | +5.5 |
| day's H/L | 3×1m close | high volume | 103 | 50% | 71% | +2.6 | +2.9 | 54% | +5.9 |
| day's H/L | 3×1m close | normal volume | 129 | 62% | 62% | +1.3 | +3.6 | 54% | +5.2 |
| day's H/L | 5m close | any volume | 159 | 63% | 62% | +1.2 | +1.3 | 52% | +4.1 |
| day's H/L | 5m close | high volume | 81 | 54% | 67% | +1.3 | +0.8 | 53% | +4.8 |
| day's H/L | 5m close | normal volume | 78 | 72% | 56% | +1.1 | +1.8 | 51% | +3.5 |
| day's H/L | retest | any volume | 207 | 38% | 75% | +2.7 | +4.5 | 56% | +8.0 |
| day's H/L | retest | high volume | 91 | 33% | 80% | +5.3 | +3.1 | 55% | +8.3 |
| day's H/L | retest | normal volume | 116 | 41% | 71% | +0.7 | +5.6 | 56% | +7.7 |
| day's H/L | touch | any volume | 298 | 81% | 54% | +2.8 | +2.3 | 56% | +0.6 |
| day's H/L | touch | high volume | 118 | 71% | 63% | +4.6 | +3.8 | 60% | +1.1 |
| day's H/L | touch | normal volume | 180 | 88% | 49% | +1.7 | +1.4 | 53% | +0.2 |
| yesterday's H/L | 15m close | any volume | 27 | 56% | 52% | +3.2 | +3.9 | 59% | +6.6 |
| yesterday's H/L | 15m close | high volume | 11 | 36% | 64% | +2.3 | +4.7 | 73% | +9.5 |
| yesterday's H/L | 15m close | normal volume | 16 | 69% | 44% | +3.8 | +3.4 | 50% | +4.6 |
| yesterday's H/L | 1×1m close | any volume | 44 | 73% | 55% | +1.7 | +4.6 | 64% | +2.2 |
| yesterday's H/L | 1×1m close | high volume | 17 | 71% | 59% | +1.9 | +7.1 | 71% | +1.6 |
| yesterday's H/L | 1×1m close | normal volume | 27 | 74% | 52% | +1.6 | +3.1 | 59% | +2.5 |
| yesterday's H/L | 2×15m close | any volume | 14 | 14% | 86% | +4.3 | -2.7 | 43% | +21.2 |
| yesterday's H/L | 2×1m close | any volume | 40 | 70% | 62% | +3.1 | +4.4 | 62% | +4.6 |
| yesterday's H/L | 2×1m close | high volume | 15 | 60% | 73% | +6.9 | +11.4 | 80% | +4.5 |
| yesterday's H/L | 2×1m close | normal volume | 25 | 76% | 56% | +0.9 | +0.2 | 52% | +4.7 |
| yesterday's H/L | 3×1m close | any volume | 39 | 67% | 64% | +1.9 | +3.6 | 62% | +6.6 |
| yesterday's H/L | 3×1m close | high volume | 15 | 60% | 60% | +5.8 | +7.7 | 80% | +7.4 |
| yesterday's H/L | 3×1m close | normal volume | 24 | 71% | 67% | -0.6 | +1.0 | 50% | +6.1 |
| yesterday's H/L | 5m close | any volume | 25 | 60% | 56% | +5.0 | +7.6 | 68% | +6.2 |
| yesterday's H/L | 5m close | high volume | 10 | 50% | 70% | +10.2 | +14.4 | 90% | +8.6 |
| yesterday's H/L | 5m close | normal volume | 15 | 67% | 47% | +1.6 | +3.2 | 53% | +4.6 |
| yesterday's H/L | retest | any volume | 37 | 46% | 65% | +1.6 | +1.5 | 59% | +8.4 |
| yesterday's H/L | retest | high volume | 14 | 43% | 64% | +7.1 | +6.8 | 79% | +8.4 |
| yesterday's H/L | retest | normal volume | 23 | 48% | 65% | -1.7 | -1.7 | 48% | +8.3 |
| yesterday's H/L | touch | any volume | 48 | 79% | 46% | +0.3 | +3.3 | 62% | +0.5 |
| yesterday's H/L | touch | high volume | 18 | 72% | 50% | -3.8 | +0.8 | 67% | +0.9 |
| yesterday's H/L | touch | normal volume | 30 | 83% | 43% | +2.7 | +4.9 | 60% | +0.3 |

Educational only, not investment advice.

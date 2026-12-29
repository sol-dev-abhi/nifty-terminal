# Asia hours vs London hours

> About this file: a backtest on a limited number of past days, with rules partly chosen on the same days. Real results are usually worse. Educational only, not investment advice.

Made by `nifty-terminal session-test`. Kite has only Indian market data, so the Indian day is split at the London open: 13:30 IST in winter, 12:30 IST in British summer time (until the last Sunday of October). Morning = 09:15 → London open (Tokyo / Hong Kong hours), afternoon = London open → 15:30. Overnight (US hours) = the opening gap, from two years of daily candles.

## NIFTY (65 days)

| question | result |
|---|---|
| afternoon went the morning's way | 40 of 65 (62%) |
| … after a big morning (≥ 0.4%) | 23 of 33 (70%) |
| average size: morning / afternoon | 0.51% / 0.30% |
| day's HIGH made after the London open | 23 of 65 (35%) |
| day's LOW made after the London open | 24 of 65 (37%) |
| 30-min range before / after the London open | 0.23% / 0.23% (after wider on 48%) |
| hour before London → hour after, same direction | 33 of 65 (51%) |
| gap up ≥ 0.2% (150 days): closed above the open / filled the gap | 51% / 44% |
| gap down ≥ 0.2% (119 days): closed below the open / filled the gap | 53% / 37% |

## BANKNIFTY (44 days)

| question | result |
|---|---|
| afternoon went the morning's way | 25 of 44 (57%) |
| … after a big morning (≥ 0.4%) | 16 of 30 (53%) |
| average size: morning / afternoon | 0.70% / 0.31% |
| day's HIGH made after the London open | 13 of 44 (30%) |
| day's LOW made after the London open | 9 of 44 (20%) |
| 30-min range before / after the London open | 0.31% / 0.30% (after wider on 55%) |
| hour before London → hour after, same direction | 25 of 44 (57%) |
| gap up ≥ 0.2% (139 days): closed above the open / filled the gap | 51% / 50% |
| gap down ≥ 0.2% (135 days): closed below the open / filled the gap | 52% / 48% |

## SENSEX (44 days)

| question | result |
|---|---|
| afternoon went the morning's way | 23 of 44 (52%) |
| … after a big morning (≥ 0.4%) | 14 of 26 (54%) |
| average size: morning / afternoon | 0.57% / 0.30% |
| day's HIGH made after the London open | 14 of 44 (32%) |
| day's LOW made after the London open | 13 of 44 (30%) |
| 30-min range before / after the London open | 0.25% / 0.24% (after wider on 52%) |
| hour before London → hour after, same direction | 21 of 44 (48%) |
| gap up ≥ 0.2% (149 days): closed above the open / filled the gap | 48% / 46% |
| gap down ≥ 0.2% (111 days): closed below the open / filled the gap | 51% / 40% |

Educational only, not investment advice.

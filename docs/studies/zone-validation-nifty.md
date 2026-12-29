# Did the zones hold? NIFTY replay check

> About this file: a backtest on a limited number of past days, with rules partly chosen on the same days. Real results are usually worse. Educational only, not investment advice.

Zones are read at **10:00** from the option chain's OI, exactly like the ZONES line under the chain.
- **tested** = spot came within 15 pts of the zone. **held** = no 1-minute close more than 15 pts through the far side for the rest of the day.
- **bounce** = best move away from the zone in the 30 minutes after the first test.
- Levels (W/M/SW/Y/52W) inside the day's range: **held** = price touched it (±0.08%) and did not close 0.15% through it within 30 min.

| day | S zone (OI) | S result | bounce | R zone (OI) | R result | bounce | levels touched: held / broke |
|---|---|---|---|---|---|---|---|
| 2026-09-15 | - | no OI |  | - | no OI |  | ✓W 23231 · ✓W 23398 · ✓SW 23152 · ✓SW 23290 |
| 2026-09-16 | - | no OI |  | - | no OI |  | ✓SW 23152 |
| 2026-09-17 | - | no OI |  | - | no OI |  | ✓SW 23290 |
| 2026-09-18 | - | no OI |  | - | no OI |  | ✓SW 23290 |
| 2026-09-21 | - | no OI |  | - | no OI |  |  |
| 2026-09-22 | - | no OI |  | - | no OI |  | ✓W 23346 · ✓SW 23290 |
| 2026-09-23 | - | no OI |  | - | no OI |  |  |
| 2026-09-24 | - | no OI |  | - | no OI |  | ✗W 23116 · ✗SW 23086 · ✓SW 23152 |
| 2026-09-25 | - | no OI |  | - | no OI |  | ✓W 23116 · ✓SW 23152 |
| 2026-09-28 | - | no OI |  | - | no OI |  |  |
| 2026-09-29 | - | no OI |  | - | no OI |  |  |
| 2026-09-30 | - | no OI |  | - | no OI |  |  |
| 2026-10-01 | - | no OI |  | - | no OI |  |  |
| 2026-10-05 | - | no OI |  | - | no OI |  | ✓W 22422 · ✓M 22620 |
| 2026-10-06 | - | no OI |  | - | no OI |  |  |
| 2026-10-07 | - | no OI |  | - | no OI |  | ✓M 22570 |
| 2026-10-08 | - | no OI |  | - | no OI |  | ✓W 22217 · ✓W 22422 · ✓52W 22183 · ✓SW 22200 |
| 2026-10-09 | - | no OI |  | - | no OI |  | ✗W 22422 · ✓M 22570 |
| 2026-10-12 | - | no OI |  | - | no OI |  | ✗W 22520 |
| 2026-10-13 | - | no OI |  | - | no OI |  | ✗W 22520 · ✓M 22570 · ✗M 22620 |
| 2026-10-14 | - | no OI |  | - | no OI |  | ✓M 22570 · ✗M 22620 |
| 2026-10-15 | - | no OI |  | - | no OI |  | ✗W 22776 · ✗SW 22776 · ✓SW 22955 |
| 2026-10-16 | - | no OI |  | - | no OI |  | ✗SW 22955 |
| 2026-10-19 | - | no OI |  | - | no OI |  | ✓SW 22955 |
| 2026-10-21 | - | no OI |  | - | no OI |  | ✗SW 22776 · ✓SW 22955 · ✓SW 23086 |
| 2026-10-22 | - | no OI |  | - | no OI |  | ✓SW 22776 |
| 2026-10-23 | - | no OI |  | - | no OI |  | ✗M 22570 · ✗M 22620 |
| 2026-10-26 | - | no OI |  | - | no OI |  | ✗W 22600 · ✗M 22570 · ✗M 22620 |
| 2026-10-27 | - | no OI |  | - | no OI |  | ✓SW 22776 |
| 2026-10-28 | - | no OI |  | - | no OI |  | ✓SW 22776 |
| 2026-10-29 | - | no OI |  | - | no OI |  | ✓SW 22776 · ✓SW 22955 |
| 2026-10-30 | - | no OI |  | - | no OI |  | ✓SW 23086 |
| 2026-11-02 | - | no OI |  | - | no OI |  |  |
| 2026-11-03 | - | no OI |  | - | no OI |  | ✓SW 23698 · ✓SW 23808 |
| 2026-11-04 | - | no OI |  | - | no OI |  | ✗SW 23862 |
| 2026-11-05 | - | no OI |  | - | no OI |  | ✗SW 24506 |
| 2026-11-06 | - | no OI |  | - | no OI |  | ✗SW 24587 · ✗SW 24926 |
| 2026-11-08 | - | no OI |  | - | no OI |  |  |
| 2026-11-09 | - | no OI |  | - | no OI |  | ✗SW 24926 |
| 2026-11-11 | - | no OI |  | - | no OI |  | ✓W 25132 |
| 2026-11-12 | - | no OI |  | - | no OI |  | ✓SW 25350 |
| 2026-11-13 | - | no OI |  | - | no OI |  |  |
| 2026-11-16 | - | no OI |  | - | no OI |  |  |
| 2026-11-17 | - | no OI |  | - | no OI |  | ✓W 25424 · ✓SW 25350 · ✓SW 25462 |
| 2026-11-18 | - | no OI |  | - | no OI |  | ✓W 25144 |
| 2026-11-19 | - | no OI |  | - | no OI |  | ✗W 25424 · ✓SW 25350 · ✓SW 25462 |
| 2026-11-20 | - | no OI |  | - | no OI |  | ✗SW 25462 · ✓SW 25710 |
| 2026-11-23 | - | no OI |  | - | no OI |  | ✗W 25809 · ✗W 25801 · ✓SW 25350 · ✓SW 25462 · ✗SW 25710 |
| 2026-11-25 | - | no OI |  | - | no OI |  | ✓W 25809 · ✓W 25801 · ✗SW 25885 |
| 2026-11-26 | - | no OI |  | - | no OI |  |  |
| 2026-11-27 | - | no OI |  | - | no OI |  | ✓SW 25710 |
| 2026-11-30 | - | no OI |  | - | no OI |  | ✓SW 25885 |
| 2026-12-01 | - | no OI |  | - | no OI |  | ✓SW 25885 |
| 2026-12-02 | - | no OI |  | - | no OI |  | ✓W 25607 · ✓SW 25566 |
| 2026-12-03 | - | no OI |  | - | no OI |  | ✓W 25607 · ✓SW 25566 · ✗SW 25710 |
| 2026-12-04 | - | no OI |  | - | no OI |  | ✓SW 25462 · ✓SW 25566 |
| 2026-12-07 | - | no OI |  | - | no OI |  |  |
| 2026-12-08 | - | no OI |  | - | no OI |  | ✓Y 26130 · ✗SW 26020 |
| 2026-12-09 | 26000 (0.98Cr) | ✗ 10:01 → broke 10:02 | +8 | 26000 (1.08Cr) | ✓ held · tested 10:01 | +77 | ✓SW 25882 · ✓SW 26020 |
| 2026-12-10 | 25900 (0.88Cr) | ✗ 10:01 → broke 10:01 | +58 | 26000 (1.25Cr) | not reached (277 pts away) |  | ✓SW 25726 |
| 2026-12-11 | 25500 (1.66Cr) | not reached (442 pts away) |  | 26000 (1.84Cr) | not reached (58 pts away) |  | ✗W 25699 · ✓SW 25726 · ✓SW 25882 |
| 2026-12-14 | 25900 (1.78Cr) | ✗ 10:01 → broke 10:02 | +55 | 26000 (3.07Cr) | not reached (114 pts away) |  | ✓W 25922 · ✓SW 25882 |
| 2026-12-15 | - | no OI |  | - | no OI |  | ✗W 25922 · ✗SW 25882 |
| 2026-12-16 | 25700–750 (0.94Cr) | ✗ 10:01 → broke 12:31 | +62 | 26000 (1.00Cr) | not reached (348 pts away) |  | ✓SW 25726 |
| 2026-12-17 | 25200 (0.67Cr) | not reached (463 pts away) |  | 25800 (1.25Cr) | not reached (137 pts away) |  | ✓SW 25461 |
| 2026-12-18 | 25600 (1.45Cr) | not reached (208 pts away) |  | 26000 (1.83Cr) | not reached (192 pts away) |  | ✓W 25550 · ✓SW 25558 |
| 2026-12-21 | 25600 (1.81Cr) | ✗ 10:01 → broke 10:09 | +13 | 25600–700 (6.04Cr) | ✓ held · tested 10:01 | +62 | ✓SW 25558 |
| 2026-12-22 | 25300–450 (8.19Cr) | ✗ 10:01 → broke 12:36 | +26 | 25450–600 (14.68Cr) | ✓ held · tested 10:01 | +35 | ✓W 25456 · ✓SW 25350 · ✗SW 25460 |

## Totals

- Support zone tested on 6 days, held on 0 (0%).
- Resistance zone tested on 3 days, held on 3 (100%).
- Median bounce after a held test: 62 pts in 30 min.
- Days with no real OI (modelled chain, zones skipped): 59.
- Long-term levels touched inside the day:
  - 52W: held 1, broke 0 (100% held)
  - M: held 5, broke 6 (45% held)
  - SW: held 47, broke 16 (75% held)
  - W: held 17, broke 11 (61% held)
  - Y: held 1, broke 0 (100% held)
  - ~random: held 119, broke 45 (73% held)

Educational only, not investment advice.

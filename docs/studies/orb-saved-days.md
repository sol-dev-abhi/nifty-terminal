# ORB setups on the saved days (futures volume)

> About this file: a backtest on a limited number of past days, with rules partly chosen on the same days. Real results are usually worse. Educational only, not investment advice.

Made by `nifty-terminal orb-test` from replays/, running the same code as the ORB screen (key R). Volume = the breakout candle's futures volume against the same slot on the previous 20 saved days; the first 21 days only build that baseline. The 1-year test with ETF volume is in reports/orb/orb-backtest.md.

## NIFTY

### A · 30-min OPENING RANGE break (volume) → 5-min retest + confirm → with it

21 trades · won 67% · avg +63.2 pts (+25.9 bp) · total +1327 pts

| day | side | entry | price | exit | pts |
|---|---|---|---:|---|---:|
| 2026-10-16 | long | 11:30 | 23118 | 15:15 close 15:15 | +2 |
| 2026-10-19 | short | 12:25 | 22937 | 15:15 close 15:15 | +63 |
| 2026-10-21 | short | 11:20 | 22917 | 15:15 close 15:15 | +178 |
| 2026-10-26 | long | 12:00 | 22591 | 15:15 close 15:15 | +126 |
| 2026-10-28 | long | 13:00 | 22761 | stop 13:25 | -75 |
| 2026-10-29 | long | 10:20 | 22806 | 15:15 close 15:15 | +134 |
| 2026-10-30 | long | 11:20 | 23023 | 15:15 close 15:15 | -12 |
| 2026-11-06 | long | 12:15 | 24662 | 15:15 close 15:15 | +277 |
| 2026-11-11 | short | 14:15 | 25229 | 15:15 close 15:15 | +103 |
| 2026-11-17 | long | 10:20 | 25399 | 15:15 close 15:15 | +14 |
| 2026-11-19 | long | 10:20 | 25296 | 15:15 close 15:15 | +207 |
| 2026-11-20 | long | 10:45 | 25551 | 15:15 close 15:15 | +234 |
| 2026-11-25 | long | 10:40 | 25839 | stop 12:55 | -83 |
| 2026-11-26 | long | 10:45 | 25934 | stop 11:40 | -63 |
| 2026-11-27 | short | 10:55 | 25754 | 15:15 close 15:15 | +160 |
| 2026-11-30 | long | 12:20 | 25888 | 15:15 close 15:15 | +84 |
| 2026-12-01 | short | 11:00 | 25902 | stop 12:20 | -55 |
| 2026-12-02 | short | 10:10 | 25614 | stop 13:20 | -40 |
| 2026-12-08 | long | 10:10 | 25990 | stop 15:05 | -46 |
| 2026-12-10 | short | 13:20 | 25813 | 15:15 close 15:15 | +73 |
| 2026-12-18 | long | 11:05 | 25751 | 15:15 close 15:15 | +47 |

### B · YESTERDAY'S HIGH / LOW break (volume) FAILS → trade the reversal

18 trades · won 39% · avg +14.5 pts (+4.9 bp) · total +261 pts

| day | side | entry | price | exit | pts |
|---|---|---|---:|---|---:|
| 2026-10-19 | short | 09:25 | 23107 | 2R target 12:10 | +161 |
| 2026-10-22 | long | 10:15 | 22668 | 15:15 close 15:15 | -1 |
| 2026-10-23 | long | 13:45 | 22579 | 15:15 close 15:15 | -62 |
| 2026-10-27 | short | 10:25 | 22700 | stop 12:45 | -116 |
| 2026-10-28 | long | 09:50 | 22653 | stop 10:10 | -124 |
| 2026-11-04 | short | 11:05 | 23786 | 15:15 close 15:15 | -127 |
| 2026-11-13 | long | 09:40 | 25173 | stop 14:25 | -108 |
| 2026-11-16 | short | 09:30 | 25232 | stop 09:55 | -91 |
| 2026-11-18 | long | 10:00 | 25291 | stop 12:40 | -97 |
| 2026-11-19 | long | 09:40 | 25184 | 2R target 12:00 | +183 |
| 2026-11-20 | short | 10:20 | 25500 | stop 10:50 | -56 |
| 2026-11-23 | short | 09:25 | 25784 | 15:15 close 15:15 | +416 |
| 2026-11-26 | short | 11:10 | 25937 | 2R target 13:15 | +102 |
| 2026-11-27 | long | 11:10 | 25751 | stop 11:25 | -53 |
| 2026-12-01 | short | 09:55 | 25973 | 15:15 close 15:15 | -17 |
| 2026-12-03 | long | 13:10 | 25569 | 15:15 close 15:15 | +45 |
| 2026-12-09 | long | 14:30 | 25892 | 15:15 close 15:15 | +16 |
| 2026-12-11 | long | 09:50 | 25718 | 15:15 close 15:15 | +191 |

### C · YESTERDAY'S HIGH / LOW 15-min close (volume) → 5-min retest + confirm

9 trades · won 44% · avg +26.8 pts (+10.8 bp) · total +241 pts

| day | side | entry | price | exit | pts |
|---|---|---|---:|---|---:|
| 2026-10-19 | short | 14:25 | 22854 | 15:15 close 15:15 | -19 |
| 2026-10-21 | short | 11:55 | 22818 | 15:15 close 15:15 | +79 |
| 2026-10-22 | short | 10:05 | 22589 | stop 10:15 | -88 |
| 2026-10-27 | long | 10:05 | 22789 | stop 10:25 | -72 |
| 2026-10-29 | long | 10:25 | 22822 | 15:15 close 15:15 | +119 |
| 2026-11-04 | long | 10:50 | 23860 | stop 11:05 | -58 |
| 2026-11-06 | long | 12:15 | 24662 | 15:15 close 15:15 | +277 |
| 2026-11-30 | long | 13:10 | 25926 | 15:15 close 15:15 | +45 |
| 2026-12-03 | short | 12:35 | 25511 | stop 13:10 | -42 |

## BANKNIFTY

### A · 30-min OPENING RANGE break (volume) → 5-min retest + confirm → with it

10 trades · won 50% · avg +5.9 pts (+0.9 bp) · total +59 pts

| day | side | entry | price | exit | pts |
|---|---|---|---:|---|---:|
| 2026-11-26 | long | 10:50 | 64035 | stop 11:10 | -125 |
| 2026-11-27 | short | 11:30 | 63207 | stop 12:00 | -138 |
| 2026-11-30 | long | 13:05 | 64111 | stop 14:00 | -99 |
| 2026-12-02 | short | 13:45 | 63443 | stop 14:35 | -158 |
| 2026-12-04 | long | 10:20 | 63930 | 15:15 close 15:15 | +312 |
| 2026-12-09 | short | 10:45 | 64045 | stop 11:05 | -161 |
| 2026-12-11 | long | 12:50 | 64221 | 15:15 close 15:15 | +260 |
| 2026-12-14 | short | 10:40 | 64193 | 15:15 close 15:15 | +4 |
| 2026-12-15 | short | 10:15 | 64230 | 15:15 close 15:15 | +54 |
| 2026-12-17 | long | 10:50 | 63467 | 15:15 close 15:15 | +110 |

### B · YESTERDAY'S HIGH / LOW break (volume) FAILS → trade the reversal

11 trades · won 18% · avg -108.8 pts (-17.2 bp) · total -1197 pts

| day | side | entry | price | exit | pts |
|---|---|---|---:|---|---:|
| 2026-11-27 | long | 12:30 | 63367 | stop 14:50 | -236 |
| 2026-11-30 | short | 09:55 | 63871 | stop 12:50 | -191 |
| 2026-12-01 | short | 10:25 | 64151 | stop 12:25 | -478 |
| 2026-12-03 | long | 13:35 | 63274 | 15:15 close 15:15 | -113 |
| 2026-12-04 | short | 12:00 | 64019 | 15:15 close 15:15 | -223 |
| 2026-12-04 | long | 09:25 | 63032 | stop 10:05 | -231 |
| 2026-12-08 | short | 12:05 | 64199 | 15:15 close 15:15 | +7 |
| 2026-12-09 | long | 11:05 | 64247 | 15:15 close 15:15 | -55 |
| 2026-12-10 | long | 14:30 | 64059 | stop 15:10 | -184 |
| 2026-12-11 | short | 14:25 | 64458 | 15:15 close 15:15 | -23 |
| 2026-12-15 | short | 09:45 | 64611 | 2R target 10:35 | +530 |

### C · YESTERDAY'S HIGH / LOW 15-min close (volume) → 5-min retest + confirm

4 trades · won 75% · avg +581.0 pts (+92.6 bp) · total +2324 pts

| day | side | entry | price | exit | pts |
|---|---|---|---:|---|---:|
| 2026-11-17 | long | 09:40 | 61839 | 15:15 close 15:15 | +498 |
| 2026-11-19 | long | 10:15 | 62480 | 15:15 close 15:15 | +541 |
| 2026-11-20 | long | 10:40 | 63227 | 15:15 close 15:15 | +1410 |
| 2026-12-18 | long | 13:05 | 63814 | stop 13:30 | -126 |

## SENSEX

### A · 30-min OPENING RANGE break (volume) → 5-min retest + confirm → with it

9 trades · won 56% · avg +148.5 pts (+17.8 bp) · total +1336 pts

| day | side | entry | price | exit | pts |
|---|---|---|---:|---|---:|
| 2026-11-20 | long | 10:30 | 83093 | 15:15 close 15:15 | +878 |
| 2026-11-26 | long | 10:45 | 84425 | stop 11:30 | -144 |
| 2026-11-27 | short | 11:00 | 83740 | 15:15 close 15:15 | +417 |
| 2026-11-30 | long | 11:50 | 84269 | 15:15 close 15:15 | +396 |
| 2026-12-01 | short | 10:50 | 84384 | stop 12:20 | -173 |
| 2026-12-02 | short | 10:10 | 83452 | stop 13:20 | -131 |
| 2026-12-04 | long | 10:20 | 83858 | 15:15 close 15:15 | +35 |
| 2026-12-10 | short | 13:45 | 84116 | 15:15 close 15:15 | +169 |
| 2026-12-14 | short | 10:55 | 84350 | stop 11:45 | -110 |

### B · YESTERDAY'S HIGH / LOW break (volume) FAILS → trade the reversal

7 trades · won 57% · avg +306.3 pts (+36.4 bp) · total +2144 pts

| day | side | entry | price | exit | pts |
|---|---|---|---:|---|---:|
| 2026-11-18 | long | 09:55 | 82209 | stop 12:40 | -270 |
| 2026-11-23 | short | 09:25 | 83938 | 15:15 close 15:15 | +1498 |
| 2026-11-26 | short | 11:10 | 84437 | 2R target 13:15 | +315 |
| 2026-11-27 | long | 11:10 | 83822 | stop 11:25 | -186 |
| 2026-12-03 | long | 13:10 | 83274 | 15:15 close 15:15 | +118 |
| 2026-12-11 | long | 09:45 | 83844 | 15:15 close 15:15 | +710 |
| 2026-12-17 | long | 12:05 | 83582 | 15:15 close 15:15 | -40 |

### C · YESTERDAY'S HIGH / LOW 15-min close (volume) → 5-min retest + confirm

2 trades · won 0% · avg -163.6 pts (-19.7 bp) · total -327 pts

| day | side | entry | price | exit | pts |
|---|---|---|---:|---|---:|
| 2026-12-03 | short | 12:35 | 83096 | stop 13:10 | -152 |
| 2026-12-17 | short | 11:05 | 83342 | stop 12:05 | -175 |

Educational only, not investment advice.

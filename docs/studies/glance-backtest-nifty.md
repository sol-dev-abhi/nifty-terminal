# Is the GLANCE summary worth following? NIFTY replay check, 68 days (last 2026-12-22)

> About this file: a backtest on a limited number of past days, with rules partly chosen on the same days. Real results are usually worse. Educational only, not investment advice.

Once a minute from 09:30 on every saved day, for every time window: what GLANCE said, and how far NIFTY
moved over the next window (w) and the next two windows (2w), in index points. 'went its way' = share of
times the next-w move was in the label's direction (for SIDEWAYS / no-side rows: share that went up).
big = a move of 10 pts × √(w/15) or more over 2w.

## Window 2m

### By direction label

| label | n | avg next 2m | avg next 2×2m | went its way | big up | big down |
|---|---|---|---|---|---|---|
| DOWN | 2706 | -0.4 | -0.7 | 49%  | 37% | 39% |
| SIDEWAYS | 9928 | +0.0 | -0.0 | 48% (up) | 36% | 36% |
| STRONG DOWN | 4110 | -0.2 | -0.2 | 50%  | 39% | 40% |
| STRONG UP | 4116 | +0.6 | +0.9 | 50%  | 39% | 36% |
| UP | 3111 | +0.1 | +0.6 | 49%  | 36% | 35% |

### By PLAN

| plan | n | avg next 2m | avg next 2×2m | went its way | big up | big down |
|---|---|---|---|---|---|---|
| 0 no clear side | 9798 | +0.0 | +0.0 | 48% (up) | 36% | 36% |
| 1 trend DOWN into support (wait) | 841 | -0.2 | -0.4 | 48% (up) | 37% | 40% |
| 2 trend UP into resistance (wait) | 67 | +0.8 | +0.7 | 48% (up) | 43% | 42% |
| 3 buyers at support | 120 | -1.4 | -1.7 | 42%  | 32% | 52% |
| 4 sellers at resistance | 70 | +1.3 | +2.0 | 50%  | 41% | 30% |
| 5 up-trend in open space | 7113 | +0.4 | +0.8 | 49%  | 38% | 35% |
| 6 down-trend in open space | 5962 | -0.3 | -0.4 | 50%  | 38% | 40% |

### Trading ONLY the label (3 pts cost per trade, hold ≤ 2×2m)

| rule | trades | won | total pts | avg pts | red days | worst day |
|---|---|---|---|---|---|---|
| follow UP / DOWN (|s| ≥ 3) | 3164 | 32% | -6577 | -2.1 | 59/68 | -412 |
| follow STRONG only (|s| ≥ 7) | 2649 | 31% | -4889 | -1.8 | 56/68 | -300 |

## Window 5m

### By direction label

| label | n | avg next 5m | avg next 2×5m | went its way | big up | big down |
|---|---|---|---|---|---|---|
| DOWN | 2566 | -0.2 | -0.5 | 50%  | 35% | 40% |
| SIDEWAYS | 8374 | -0.1 | +0.1 | 49% (up) | 37% | 38% |
| STRONG DOWN | 4894 | -0.5 | -1.4 | 50%  | 39% | 42% |
| STRONG UP | 4966 | +1.2 | +2.2 | 50%  | 40% | 34% |
| UP | 2763 | +0.1 | +0.5 | 49%  | 38% | 36% |

### By PLAN

| plan | n | avg next 5m | avg next 2×5m | went its way | big up | big down |
|---|---|---|---|---|---|---|
| 0 no clear side | 8240 | -0.1 | +0.2 | 49% (up) | 37% | 38% |
| 1 trend DOWN into support (wait) | 858 | -0.6 | -1.6 | 48% (up) | 33% | 43% |
| 2 trend UP into resistance (wait) | 77 | -2.1 | -4.4 | 42% (up) | 34% | 45% |
| 3 buyers at support | 126 | -1.2 | -2.1 | 41%  | 30% | 45% |
| 4 sellers at resistance | 67 | -1.4 | -2.5 | 60%  | 34% | 52% |
| 5 up-trend in open space | 7607 | +0.8 | +1.7 | 50%  | 40% | 35% |
| 6 down-trend in open space | 6588 | -0.4 | -1.1 | 50%  | 38% | 41% |

### Trading ONLY the label (3 pts cost per trade, hold ≤ 2×5m)

| rule | trades | won | total pts | avg pts | red days | worst day |
|---|---|---|---|---|---|---|
| follow UP / DOWN (|s| ≥ 3) | 2108 | 28% | -4927 | -2.3 | 57/68 | -418 |
| follow STRONG only (|s| ≥ 7) | 1943 | 29% | -4210 | -2.2 | 52/68 | -368 |

## Window 15m

### By direction label

| label | n | avg next 15m | avg next 2×15m | went its way | big up | big down |
|---|---|---|---|---|---|---|
| DOWN | 2204 | -3.4 | -3.2 | 55%  | 34% | 42% |
| SIDEWAYS | 6317 | -0.6 | -0.9 | 48% (up) | 37% | 40% |
| STRONG DOWN | 5632 | -1.5 | -3.0 | 52%  | 35% | 43% |
| STRONG UP | 5862 | +2.7 | +4.2 | 53%  | 42% | 34% |
| UP | 2188 | +1.2 | +0.9 | 52%  | 41% | 38% |

### By PLAN

| plan | n | avg next 15m | avg next 2×15m | went its way | big up | big down |
|---|---|---|---|---|---|---|
| 0 no clear side | 6213 | -0.6 | -0.8 | 48% (up) | 37% | 40% |
| 1 trend DOWN into support (wait) | 868 | -3.1 | -3.5 | 42% (up) | 30% | 41% |
| 2 trend UP into resistance (wait) | 72 | -11.8 | -18.0 | 36% (up) | 12% | 56% |
| 3 buyers at support | 113 | +0.6 | +4.9 | 39%  | 37% | 54% |
| 4 sellers at resistance | 45 | -5.4 | -14.8 | 56%  | 13% | 53% |
| 5 up-trend in open space | 7936 | +2.4 | +3.5 | 53%  | 42% | 35% |
| 6 down-trend in open space | 6956 | -1.9 | -3.0 | 52%  | 35% | 43% |

### Trading ONLY the label (3 pts cost per trade, hold ≤ 2×15m)

| rule | trades | won | total pts | avg pts | red days | worst day |
|---|---|---|---|---|---|---|
| follow UP / DOWN (|s| ≥ 3) | 1362 | 27% | -2006 | -1.5 | 42/68 | -417 |
| follow STRONG only (|s| ≥ 7) | 1265 | 29% | -2020 | -1.6 | 44/68 | -399 |

## Window 30m

### By direction label

| label | n | avg next 30m | avg next 2×30m | went its way | big up | big down |
|---|---|---|---|---|---|---|
| DOWN | 2041 | -2.0 | -2.6 | 53%  | 35% | 41% |
| SIDEWAYS | 5296 | -0.3 | +0.4 | 49% (up) | 39% | 39% |
| STRONG DOWN | 5488 | -3.7 | -5.9 | 55%  | 34% | 46% |
| STRONG UP | 5294 | +2.9 | +3.3 | 53%  | 44% | 35% |
| UP | 2048 | +3.7 | +4.5 | 55%  | 42% | 36% |

### By PLAN

| plan | n | avg next 30m | avg next 2×30m | went its way | big up | big down |
|---|---|---|---|---|---|---|
| 0 no clear side | 5188 | -0.3 | +0.4 | 49% (up) | 39% | 38% |
| 1 trend DOWN into support (wait) | 895 | -4.0 | -7.2 | 43% (up) | 28% | 45% |
| 2 trend UP into resistance (wait) | 46 | -20.5 | -35.9 | 30% (up) | 28% | 63% |
| 3 buyers at support | 100 | -1.4 | -10.4 | 34%  | 26% | 66% |
| 4 sellers at resistance | 55 | +7.7 | +12.0 | 44%  | 49% | 47% |
| 5 up-trend in open space | 7262 | +3.2 | +3.9 | 54%  | 43% | 35% |
| 6 down-trend in open space | 6621 | -3.1 | -4.6 | 54%  | 35% | 45% |

### Trading ONLY the label (3 pts cost per trade, hold ≤ 2×30m)

| rule | trades | won | total pts | avg pts | red days | worst day |
|---|---|---|---|---|---|---|
| follow UP / DOWN (|s| ≥ 3) | 951 | 27% | -775 | -0.8 | 36/68 | -349 |
| follow STRONG only (|s| ≥ 7) | 854 | 29% | -1368 | -1.6 | 37/68 | -328 |

## Window 1h

### By direction label

| label | n | avg next 1h | avg next 2×1h | went its way | big up | big down |
|---|---|---|---|---|---|---|
| DOWN | 1809 | -9.2 | -11.5 | 59%  | 34% | 46% |
| SIDEWAYS | 4667 | -0.0 | -2.9 | 49% (up) | 39% | 40% |
| STRONG DOWN | 3966 | -8.8 | -14.6 | 56%  | 34% | 49% |
| STRONG UP | 4013 | +3.0 | +7.7 | 56%  | 45% | 35% |
| UP | 1692 | -6.7 | -2.6 | 46%  | 38% | 40% |

### By PLAN

| plan | n | avg next 1h | avg next 2×1h | went its way | big up | big down |
|---|---|---|---|---|---|---|
| 0 no clear side | 4596 | +0.7 | -2.1 | 49% (up) | 40% | 40% |
| 1 trend DOWN into support (wait) | 690 | -3.3 | -8.2 | 46% (up) | 23% | 43% |
| 2 trend UP into resistance (wait) | 27 | -65.1 | -43.8 | 0% (up) | 0% | 93% |
| 3 buyers at support | 72 | -35.4 | -47.8 | 8%  | 12% | 83% |
| 4 sellers at resistance | 45 | -42.5 | -89.2 | 93%  | 4% | 80% |
| 5 up-trend in open space | 5647 | +0.4 | +5.1 | 53%  | 43% | 36% |
| 6 down-trend in open space | 5070 | -9.6 | -13.9 | 57%  | 36% | 48% |

### Trading ONLY the label (3 pts cost per trade, hold ≤ 2×1h)

| rule | trades | won | total pts | avg pts | red days | worst day |
|---|---|---|---|---|---|---|
| follow UP / DOWN (|s| ≥ 3) | 593 | 29% | +5 | +0.0 | 35/68 | -281 |
| follow STRONG only (|s| ≥ 7) | 451 | 30% | +317 | +0.7 | 35/68 | -167 |

## Per day: 'follow UP / DOWN' rule, pts per window

| day | 2m | 5m | 15m | 30m | 1h |
|---|---|---|---|---|---|
| 2026-09-15 | -134 | -42 | +37 | +8 | +49 |
| 2026-09-16 | -243 | -179 | -115 | -91 | -127 |
| 2026-09-17 | -23 | +36 | +12 | +7 | -18 |
| 2026-09-18 | -144 | -65 | -31 | -64 | -42 |
| 2026-09-21 | -122 | -70 | -18 | -21 | -13 |
| 2026-09-22 | -140 | -49 | -25 | +57 | -35 |
| 2026-09-23 | -108 | -49 | -27 | +36 | +37 |
| 2026-09-24 | -205 | -96 | +2 | +42 | -55 |
| 2026-09-25 | -19 | -1 | +38 | -20 | +1 |
| 2026-09-28 | -143 | -96 | +22 | -77 | -19 |
| 2026-09-29 | -125 | -122 | -80 | +25 | -11 |
| 2026-09-30 | -28 | -121 | -43 | -41 | -60 |
| 2026-10-01 | -104 | +127 | -123 | -7 | +50 |
| 2026-10-05 | -77 | -113 | -188 | -163 | -75 |
| 2026-10-06 | -109 | -67 | -25 | +41 | +47 |
| 2026-10-07 | -75 | -58 | -77 | -107 | -7 |
| 2026-10-08 | +72 | +80 | +84 | +170 | +214 |
| 2026-10-09 | +9 | +33 | +60 | +81 | +14 |
| 2026-10-12 | -77 | -13 | +14 | +82 | +65 |
| 2026-10-13 | -110 | -22 | -30 | -23 | -66 |
| 2026-10-14 | -254 | -163 | -151 | -92 | -135 |
| 2026-10-15 | +50 | +32 | +256 | +200 | +98 |
| 2026-10-16 | -170 | -142 | +33 | -66 | -144 |
| 2026-10-19 | -11 | -196 | -7 | -94 | +146 |
| 2026-10-21 | +45 | +23 | +172 | +231 | +223 |
| 2026-10-22 | -210 | -111 | -39 | -195 | +45 |
| 2026-10-23 | +149 | +110 | +177 | +216 | +246 |
| 2026-10-26 | -88 | +28 | +71 | +132 | +61 |
| 2026-10-27 | -55 | -141 | -12 | -233 | -175 |
| 2026-10-28 | -153 | -127 | -46 | -49 | +86 |
| 2026-10-29 | -148 | -124 | +18 | +104 | +14 |
| 2026-10-30 | -142 | -46 | -53 | -6 | +23 |
| 2026-11-02 | -23 | -14 | +19 | -4 | -27 |
| 2026-11-03 | -152 | -190 | -118 | -28 | +10 |
| 2026-11-04 | +37 | +53 | -101 | +40 | -17 |
| 2026-11-05 | -105 | -154 | -148 | -121 | +15 |
| 2026-11-06 | +44 | +100 | +158 | +11 | +76 |
| 2026-11-08 | -65 | -38 | -58 | +0 | +0 |
| 2026-11-09 | -240 | -114 | -254 | -166 | -176 |
| 2026-11-11 | -97 | -49 | +4 | -30 | -125 |
| 2026-11-12 | -216 | -176 | -175 | -157 | -54 |
| 2026-11-13 | -76 | -175 | +49 | -3 | -30 |
| 2026-11-16 | -142 | -52 | -53 | -61 | -92 |
| 2026-11-17 | -78 | -45 | +38 | +95 | +173 |
| 2026-11-18 | -353 | -266 | -140 | -146 | -102 |
| 2026-11-19 | -87 | +0 | +22 | +100 | +112 |
| 2026-11-20 | -37 | -20 | +57 | +68 | +169 |
| 2026-11-23 | -59 | -88 | +62 | +82 | +129 |
| 2026-11-25 | -43 | -210 | -18 | +91 | +201 |
| 2026-11-26 | -101 | -46 | -35 | +107 | -55 |
| 2026-11-27 | -173 | -224 | -178 | -132 | -69 |
| 2026-11-30 | -73 | -38 | -48 | -12 | +35 |
| 2026-12-01 | +68 | -12 | -24 | -146 | +38 |
| 2026-12-02 | -143 | -75 | -169 | +55 | -16 |
| 2026-12-03 | -138 | -44 | +85 | +191 | -14 |
| 2026-12-04 | -412 | -418 | -417 | -349 | -246 |
| 2026-12-07 | -202 | -221 | -181 | -222 | -281 |
| 2026-12-08 | -225 | -121 | +56 | +13 | +37 |
| 2026-12-09 | -72 | -10 | -7 | -165 | -88 |
| 2026-12-10 | -46 | -33 | -5 | -4 | +51 |
| 2026-12-11 | -22 | -20 | +91 | +9 | +150 |
| 2026-12-14 | -44 | -118 | -71 | -97 | -54 |
| 2026-12-15 | -150 | -52 | -15 | -5 | +2 |
| 2026-12-16 | +63 | -83 | -97 | +19 | -75 |
| 2026-12-17 | -88 | -84 | -109 | +39 | -50 |
| 2026-12-18 | -36 | -8 | -47 | +91 | -40 |
| 2026-12-21 | -85 | -80 | -109 | -27 | -114 |
| 2026-12-22 | -115 | -56 | +21 | +4 | +94 |

Most saved days have MODELLED option prices and OI (Kite drops expired options), so the PCR and price+OI votes are only real on the last few days; the trend, VWAP and EMA votes use real NIFTY / future candles. Educational only, not investment advice.

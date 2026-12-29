# Time-cycle length sweep (prototype: reports/proto/sweep.py)

> About this file: a backtest on a limited number of past days, with rules partly chosen on the same days. Real results are usually worse. Educational only, not investment advice.

Cycle = blocks of N candles from 28 Oct 11:00 (+ every start offset). Break = first close beyond the previous block high/low. Exit on a close back through the level, else after 4 h. Totals in basis points (1 bp ≈ 2.6 NIFTY pts). "best on 1st half → 2nd half" = pick the best (length, offset) on the first half of the days and check it on the unseen second half.

```

NIFTY 5m · H 48 bars (4h) · split at 2026-11-03
  best on 1st half: length 18 (0.24 days) offset 13: 1st half +525 bp (112) → 2nd half +146 bp (115); median 2nd half of all settings +164 bp
  len   18 (0.24 d)  median total   +258 bp  settings > 0:  78%  trades 222
  len   37 (0.49 d)  median total   +499 bp  settings > 0:  92%  trades 119
  len   56 (0.75 d)  median total   +540 bp  settings > 0: 100%  trades 80
  len   75 (1.00 d)  median total   +457 bp  settings > 0: 100%  trades 58
  len   93 (1.24 d)  median total   +345 bp  settings > 0:  93%  trades 48
  len  112 (1.49 d)  median total   +318 bp  settings > 0:  92%  trades 38
  len  129 (1.72 d)  median total   +470 bp  settings > 0:  77%  trades 32
  len  150 (2.00 d)  median total   +228 bp  settings > 0:  69%  trades 28
  len  187 (2.49 d)  median total   +152 bp  settings > 0:  85%  trades 23
  len  225 (3.00 d)  median total    +63 bp  settings > 0:  77%  trades 18
  len  300 (4.00 d)  median total    +15 bp  settings > 0:  50%  trades 14
  len  375 (5.00 d)  median total    +91 bp  settings > 0:  69%  trades 11
  no-cycle channel (last N bars): N 37: +378 bp  N 75: +12 bp  N 150: +158 bp

NIFTY 15m · H 16 bars (4h) · split at 2026-11-03
  best on 1st half: length 6 (0.24 days) offset 4: 1st half +604 bp (97) → 2nd half +38 bp (102); median 2nd half of all settings +106 bp
  len    6 (0.24 d)  median total   +408 bp  settings > 0:  67%  trades 202
  len   12 (0.48 d)  median total   +368 bp  settings > 0: 100%  trades 116
  len   18 (0.72 d)  median total   +586 bp  settings > 0: 100%  trades 78
  len   25 (1.00 d)  median total   +542 bp  settings > 0: 100%  trades 56
  len   31 (1.24 d)  median total   +421 bp  settings > 0: 100%  trades 45
  len   37 (1.48 d)  median total   +302 bp  settings > 0: 100%  trades 37
  len   43 (1.72 d)  median total   +456 bp  settings > 0:  73%  trades 31   <- 43
  len   50 (2.00 d)  median total   +199 bp  settings > 0:  69%  trades 27
  len   62 (2.48 d)  median total   +124 bp  settings > 0:  92%  trades 22
  len   75 (3.00 d)  median total    +83 bp  settings > 0:  85%  trades 17
  len  100 (4.00 d)  median total    -20 bp  settings > 0:  38%  trades 14
  len  125 (5.00 d)  median total    +63 bp  settings > 0:  69%  trades 11
  no-cycle channel (last N bars): N 12: +326 bp  N 25: +123 bp  N 50: +194 bp

NIFTY 30m · H 8 bars (4h) · split at 2026-11-03
  best on 1st half: length 22 (1.76 days) offset 16: 1st half +552 bp (15) → 2nd half -118 bp (14); median 2nd half of all settings +109 bp
  len    3 (0.24 d)  median total    +32 bp  settings > 0:  67%  trades 193
  len    6 (0.48 d)  median total   +285 bp  settings > 0: 100%  trades 114
  len    9 (0.72 d)  median total   +506 bp  settings > 0: 100%  trades 79
  len   13 (1.04 d)  median total   +465 bp  settings > 0: 100%  trades 54
  len   16 (1.28 d)  median total   +294 bp  settings > 0: 100%  trades 44
  len   19 (1.52 d)  median total   +358 bp  settings > 0:  95%  trades 36
  len   22 (1.76 d)  median total   +301 bp  settings > 0:  86%  trades 31
  len   26 (2.08 d)  median total   +280 bp  settings > 0:  69%  trades 26
  len   32 (2.56 d)  median total   +135 bp  settings > 0:  81%  trades 21
  len   39 (3.12 d)  median total    +42 bp  settings > 0:  77%  trades 17
  len   52 (4.16 d)  median total     -3 bp  settings > 0:  46%  trades 14
  len   65 (5.20 d)  median total    -18 bp  settings > 0:  31%  trades 11
  no-cycle channel (last N bars): N 6: -87 bp  N 13: +13 bp  N 26: +144 bp

NIFTY 60m · H 4 bars (4h) · split at 2026-11-03
  best on 1st half: length 12 (1.92 days) offset 11: 1st half +551 bp (13) → 2nd half +324 bp (12); median 2nd half of all settings +129 bp
  len    3 (0.48 d)  median total   +346 bp  settings > 0: 100%  trades 114
  len    5 (0.80 d)  median total   +501 bp  settings > 0: 100%  trades 72
  len    7 (1.12 d)  median total   +499 bp  settings > 0:  86%  trades 51
  len    8 (1.28 d)  median total   +496 bp  settings > 0: 100%  trades 46
  len   10 (1.60 d)  median total   +479 bp  settings > 0: 100%  trades 36
  len   12 (1.92 d)  median total   +490 bp  settings > 0: 100%  trades 29
  len   14 (2.24 d)  median total   +437 bp  settings > 0: 100%  trades 25
  len   17 (2.72 d)  median total   +295 bp  settings > 0:  94%  trades 21
  len   21 (3.36 d)  median total   +177 bp  settings > 0:  90%  trades 17
  len   28 (4.48 d)  median total   +143 bp  settings > 0:  71%  trades 13
  len   35 (5.60 d)  median total    +85 bp  settings > 0:  78%  trades 10
  no-cycle channel (last N bars): N 3: -32 bp  N 7: -28 bp  N 14: +287 bp

BANKNIFTY 5m · H 48 bars (4h) · split at 2026-11-17
  best on 1st half: length 18 (0.24 days) offset 9: 1st half +1230 bp (70) → 2nd half +120 bp (78); median 2nd half of all settings -71 bp
  len   18 (0.24 d)  median total   +766 bp  settings > 0: 100%  trades 147
  len   37 (0.49 d)  median total   +390 bp  settings > 0: 100%  trades 82
  len   56 (0.75 d)  median total   +389 bp  settings > 0:  79%  trades 52
  len   75 (1.00 d)  median total   +215 bp  settings > 0:  92%  trades 40
  len   93 (1.24 d)  median total   +178 bp  settings > 0:  79%  trades 32
  len  112 (1.49 d)  median total   +177 bp  settings > 0:  85%  trades 27
  len  129 (1.72 d)  median total    +98 bp  settings > 0:  77%  trades 23
  len  150 (2.00 d)  median total   +118 bp  settings > 0:  69%  trades 20
  len  187 (2.49 d)  median total     +5 bp  settings > 0:  54%  trades 16
  len  225 (3.00 d)  median total    +51 bp  settings > 0:  69%  trades 13
  len  300 (4.00 d)  median total    -14 bp  settings > 0:  42%  trades 9
  len  375 (5.00 d)  median total    +39 bp  settings > 0:  62%  trades 6
  no-cycle channel (last N bars): N 37: +376 bp  N 75: +39 bp  N 150: +45 bp

BANKNIFTY 15m · H 16 bars (4h) · split at 2026-11-17
  best on 1st half: length 6 (0.24 days) offset 3: 1st half +1040 bp (59) → 2nd half -281 bp (72); median 2nd half of all settings -100 bp
  len    6 (0.24 d)  median total   +447 bp  settings > 0: 100%  trades 131
  len   12 (0.48 d)  median total   +321 bp  settings > 0:  75%  trades 74
  len   18 (0.72 d)  median total    +84 bp  settings > 0:  72%  trades 49
  len   25 (1.00 d)  median total    +45 bp  settings > 0:  62%  trades 38
  len   31 (1.24 d)  median total     -2 bp  settings > 0:  50%  trades 30
  len   37 (1.48 d)  median total    -57 bp  settings > 0:  31%  trades 26
  len   43 (1.72 d)  median total    -26 bp  settings > 0:  33%  trades 22   <- 43
  len   50 (2.00 d)  median total    +20 bp  settings > 0:  62%  trades 19
  len   62 (2.48 d)  median total    +87 bp  settings > 0:  62%  trades 15
  len   75 (3.00 d)  median total     +6 bp  settings > 0:  54%  trades 12
  len  100 (4.00 d)  median total    -24 bp  settings > 0:  46%  trades 7
  len  125 (5.00 d)  median total    -13 bp  settings > 0:  46%  trades 5
  no-cycle channel (last N bars): N 12: +210 bp  N 25: -26 bp  N 50: -22 bp

BANKNIFTY 30m · H 8 bars (4h) · split at 2026-11-17
  best on 1st half: length 3 (0.24 days) offset 2: 1st half +910 bp (58) → 2nd half -538 bp (68); median 2nd half of all settings -124 bp
  len    3 (0.24 d)  median total   +372 bp  settings > 0:  67%  trades 123
  len    6 (0.48 d)  median total   +244 bp  settings > 0:  83%  trades 70
  len    9 (0.72 d)  median total   +186 bp  settings > 0:  67%  trades 48
  len   13 (1.04 d)  median total    -92 bp  settings > 0:  31%  trades 35
  len   16 (1.28 d)  median total   -108 bp  settings > 0:  50%  trades 30
  len   19 (1.52 d)  median total   -131 bp  settings > 0:  32%  trades 25
  len   22 (1.76 d)  median total    +45 bp  settings > 0:  59%  trades 21
  len   26 (2.08 d)  median total    -47 bp  settings > 0:  31%  trades 18
  len   32 (2.56 d)  median total    +37 bp  settings > 0:  56%  trades 14
  len   39 (3.12 d)  median total    +32 bp  settings > 0:  62%  trades 10
  len   52 (4.16 d)  median total    +91 bp  settings > 0:  62%  trades 6
  len   65 (5.20 d)  median total    +28 bp  settings > 0:  62%  trades 5
  no-cycle channel (last N bars): N 6: +35 bp  N 13: -196 bp  N 26: -132 bp

BANKNIFTY 60m · H 4 bars (4h) · split at 2026-11-17
  best on 1st half: length 3 (0.48 days) offset 1: 1st half +863 bp (33) → 2nd half -144 bp (37); median 2nd half of all settings -55 bp
  len    3 (0.48 d)  median total   +459 bp  settings > 0:  67%  trades 69
  len    5 (0.80 d)  median total   +176 bp  settings > 0: 100%  trades 42
  len    7 (1.12 d)  median total   +101 bp  settings > 0:  57%  trades 32
  len    8 (1.28 d)  median total    +26 bp  settings > 0:  62%  trades 30
  len   10 (1.60 d)  median total   +111 bp  settings > 0:  60%  trades 25
  len   12 (1.92 d)  median total   +122 bp  settings > 0:  58%  trades 21
  len   14 (2.24 d)  median total   +111 bp  settings > 0:  57%  trades 17
  len   17 (2.72 d)  median total    +81 bp  settings > 0:  65%  trades 14
  len   21 (3.36 d)  median total    +63 bp  settings > 0:  62%  trades 10
  len   28 (4.48 d)  median total    +98 bp  settings > 0:  71%  trades 6
  len   35 (5.60 d)  median total   +154 bp  settings > 0:  72%  trades 4
  no-cycle channel (last N bars): N 3: +3 bp  N 7: -314 bp  N 14: -141 bp

SENSEX 5m · H 48 bars (4h) · split at 2026-11-17
  best on 1st half: length 18 (0.24 days) offset 8: 1st half +354 bp (72) → 2nd half -273 bp (77); median 2nd half of all settings -27 bp
  len   18 (0.24 d)  median total   -179 bp  settings > 0:  11%  trades 153
  len   37 (0.49 d)  median total    +84 bp  settings > 0:  69%  trades 76
  len   56 (0.75 d)  median total   +126 bp  settings > 0:  79%  trades 48
  len   75 (1.00 d)  median total    +69 bp  settings > 0:  77%  trades 37
  len   93 (1.24 d)  median total    +52 bp  settings > 0:  71%  trades 29
  len  112 (1.49 d)  median total    +60 bp  settings > 0:  77%  trades 23
  len  129 (1.72 d)  median total    +95 bp  settings > 0:  62%  trades 19
  len  150 (2.00 d)  median total     -2 bp  settings > 0:  46%  trades 17
  len  187 (2.49 d)  median total    +24 bp  settings > 0:  54%  trades 14
  len  225 (3.00 d)  median total    -24 bp  settings > 0:  46%  trades 12
  len  300 (4.00 d)  median total     -8 bp  settings > 0:  42%  trades 9
  len  375 (5.00 d)  median total     -4 bp  settings > 0:  46%  trades 7
  no-cycle channel (last N bars): N 37: +27 bp  N 75: -35 bp  N 150: -57 bp

SENSEX 15m · H 16 bars (4h) · split at 2026-11-17
  best on 1st half: length 50 (2.00 days) offset 32: 1st half +315 bp (6) → 2nd half +118 bp (8); median 2nd half of all settings -25 bp
  len    6 (0.24 d)  median total   -365 bp  settings > 0:   0%  trades 144
  len   12 (0.48 d)  median total    -33 bp  settings > 0:  33%  trades 76
  len   18 (0.72 d)  median total   +125 bp  settings > 0:  72%  trades 48
  len   25 (1.00 d)  median total   +171 bp  settings > 0:  77%  trades 35
  len   31 (1.24 d)  median total    +44 bp  settings > 0:  62%  trades 28
  len   37 (1.48 d)  median total    +59 bp  settings > 0:  62%  trades 22
  len   43 (1.72 d)  median total    +56 bp  settings > 0:  60%  trades 19   <- 43
  len   50 (2.00 d)  median total    -12 bp  settings > 0:  46%  trades 17
  len   62 (2.48 d)  median total    +34 bp  settings > 0:  54%  trades 14
  len   75 (3.00 d)  median total    -40 bp  settings > 0:  38%  trades 12
  len  100 (4.00 d)  median total    -23 bp  settings > 0:  38%  trades 9
  len  125 (5.00 d)  median total    -17 bp  settings > 0:  23%  trades 7
  no-cycle channel (last N bars): N 12: +66 bp  N 25: -68 bp  N 50: -130 bp

SENSEX 30m · H 8 bars (4h) · split at 2026-11-17
  best on 1st half: length 26 (2.08 days) offset 16: 1st half +346 bp (6) → 2nd half +258 bp (8); median 2nd half of all settings +70 bp
  len    3 (0.24 d)  median total   -507 bp  settings > 0:  33%  trades 135
  len    6 (0.48 d)  median total   +301 bp  settings > 0:  67%  trades 76
  len    9 (0.72 d)  median total   +245 bp  settings > 0:  89%  trades 48
  len   13 (1.04 d)  median total   +186 bp  settings > 0:  69%  trades 34
  len   16 (1.28 d)  median total   +122 bp  settings > 0:  88%  trades 28
  len   19 (1.52 d)  median total   +139 bp  settings > 0:  95%  trades 21
  len   22 (1.76 d)  median total   +205 bp  settings > 0:  86%  trades 18
  len   26 (2.08 d)  median total    +93 bp  settings > 0:  62%  trades 16
  len   32 (2.56 d)  median total   +142 bp  settings > 0:  88%  trades 13
  len   39 (3.12 d)  median total    +28 bp  settings > 0:  69%  trades 12
  len   52 (4.16 d)  median total    +29 bp  settings > 0:  62%  trades 9
  len   65 (5.20 d)  median total    +29 bp  settings > 0:  69%  trades 7
  no-cycle channel (last N bars): N 6: -297 bp  N 13: -80 bp  N 26: -46 bp

SENSEX 60m · H 4 bars (4h) · split at 2026-11-17
  best on 1st half: length 3 (0.48 days) offset 0: 1st half +630 bp (32) → 2nd half -13 bp (37); median 2nd half of all settings +9 bp
  len    3 (0.48 d)  median total   +577 bp  settings > 0: 100%  trades 71
  len    5 (0.80 d)  median total   +377 bp  settings > 0: 100%  trades 45
  len    7 (1.12 d)  median total   +240 bp  settings > 0:  71%  trades 33
  len    8 (1.28 d)  median total   +176 bp  settings > 0: 100%  trades 29
  len   10 (1.60 d)  median total   +181 bp  settings > 0:  90%  trades 22
  len   12 (1.92 d)  median total   +256 bp  settings > 0:  83%  trades 17
  len   14 (2.24 d)  median total   +130 bp  settings > 0:  79%  trades 16
  len   17 (2.72 d)  median total   +167 bp  settings > 0:  94%  trades 13
  len   21 (3.36 d)  median total    +57 bp  settings > 0:  76%  trades 12
  len   28 (4.48 d)  median total    +29 bp  settings > 0:  64%  trades 9
  len   35 (5.60 d)  median total    -21 bp  settings > 0:  44%  trades 7
  no-cycle channel (last N bars): N 3: +47 bp  N 7: -124 bp  N 14: +79 bp
```

Educational only, not investment advice.

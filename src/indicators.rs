//! Chart indicators on NIFTY 1-minute candles, any timeframe: EMA 9/21 crossover, RSI 14,
//! MACD 12/26/9, Supertrend 10/3. Candles are grouped from the 09:15 open (3m = 09:15, 09:18 …)
//! and only COMPLETED candles are used, so nothing peeks at a candle still forming.
//! `indicator_validate` (cargo test --release indicator_validate -- --ignored) backtests every
//! indicator on every timeframe over all saved days; the best one per indicator is used live
//! (see `BEST`), as GLANCE votes and as signal confluence factors.

use crate::Bar;

/// Unix seconds of a candle's bucket start for a `tf`-minute timeframe, aligned to 09:15 IST.
pub fn bucket(t: i64, tf: i64) -> i64 {
    let off = (t + 19_800 - 33_300).rem_euclid(tf * 60);
    t - off
}

/// `tf`-minute candles from 1-minute ones, only those complete by `now` (unix s).
pub fn resample(bars: &[Bar], tf: i64, now: i64) -> Vec<Bar> {
    let mut out: Vec<Bar> = Vec::new();
    for b in bars {
        let s = bucket(b.t, tf);
        match out.last_mut() {
            Some(o) if o.t == s => {
                o.h = o.h.max(b.h);
                o.l = o.l.min(b.l);
                o.c = b.c;
                o.vol += b.vol;
            }
            _ => out.push(Bar { t: s, o: b.o, h: b.h, l: b.l, c: b.c, vol: b.vol, buy: 0, sell: 0 }),
        }
    }
    while out.last().is_some_and(|o| o.t + tf * 60 > now) {
        out.pop();
    }
    out
}

pub fn ema(xs: &[f64], n: usize) -> Vec<f64> {
    crate::signals::ema(xs, n)
}

/// Wilder's RSI.
pub fn rsi(xs: &[f64], n: usize) -> Option<f64> {
    if xs.len() < n + 1 {
        return None;
    }
    let (mut g, mut l) = (0.0, 0.0);
    for w in xs[..=n].windows(2) {
        let d = w[1] - w[0];
        if d > 0.0 { g += d } else { l -= d }
    }
    g /= n as f64;
    l /= n as f64;
    for w in xs[n..].windows(2) {
        let d = w[1] - w[0];
        g = (g * (n - 1) as f64 + d.max(0.0)) / n as f64;
        l = (l * (n - 1) as f64 + (-d).max(0.0)) / n as f64;
    }
    Some(if l == 0.0 { 100.0 } else { 100.0 - 100.0 / (1.0 + g / l) })
}

/// MACD histogram now and one candle ago.
pub fn macd_hist(xs: &[f64]) -> Option<(f64, f64)> {
    if xs.len() < 35 {
        return None;
    }
    let (e12, e26) = (ema(xs, 12), ema(xs, 26));
    let line: Vec<f64> = e12.iter().zip(&e26).map(|(a, b)| a - b).collect();
    let sig = ema(&line, 9);
    let h: Vec<f64> = line.iter().zip(&sig).map(|(a, b)| a - b).collect();
    Some((h[h.len() - 1], h[h.len() - 2]))
}

/// Supertrend(10, 3): +1 up-trend, −1 down-trend, and the line.
pub fn supertrend(b: &[Bar], n: usize, mult: f64) -> Option<(i8, f64)> {
    if b.len() < n + 2 {
        return None;
    }
    let mut atr = 0.0;
    let (mut up, mut dn, mut dir) = (0.0f64, 0.0f64, 1i8);
    for i in 1..b.len() {
        let tr = (b[i].h - b[i].l).max((b[i].h - b[i - 1].c).abs()).max((b[i].l - b[i - 1].c).abs());
        atr = if i <= n { atr + tr / n as f64 } else { (atr * (n - 1) as f64 + tr) / n as f64 };
        if i < n {
            continue;
        }
        let mid = (b[i].h + b[i].l) / 2.0;
        let (bu, bd) = (mid - mult * atr, mid + mult * atr);
        up = if i == n || b[i - 1].c < up { bu } else { bu.max(up) };
        dn = if i == n || b[i - 1].c > dn { bd } else { bd.min(dn) };
        dir = if b[i].c > dn { 1 } else if b[i].c < up { -1 } else { dir };
    }
    Some((dir, if dir > 0 { up } else { dn }))
}

/// Every indicator rule that is tested. Each returns (+1 up / −1 down / 0 none, reading).
pub const RULES: [&str; 8] = ["EMA 9/21", "EMA 9/21 fresh cross", "RSI 55/45 momentum", "RSI 70/30 reversal", "MACD histogram", "MACD hist turning", "Supertrend 10,3", "EMA 13/20 + price"];
#[cfg_attr(not(test), allow(dead_code))]
pub const TFS: [i64; 4] = [1, 3, 5, 15];

pub fn rule(i: usize, c: &[Bar]) -> Option<(i8, String)> {
    let xs: Vec<f64> = c.iter().map(|b| b.c).collect();
    match i {
        0 | 1 => {
            if xs.len() < 30 {
                return None;
            }
            let (f, s) = (ema(&xs, 9), ema(&xs, 21));
            let d = |k: usize| f[k] - s[k];
            let n = xs.len() - 1;
            let now = if d(n) > 0.0 { 1 } else { -1 };
            if i == 0 {
                return Some((now, format!("9 {} 21 by {:.1}", if now > 0 { "above" } else { "below" }, d(n).abs())));
            }
            // fresh = the cross happened within the last 3 candles
            let fresh = (n.saturating_sub(3)..n).any(|k| (d(k) > 0.0) != (d(n) > 0.0));
            Some(if fresh { (now, format!("crossed {} ≤3 candles ago", if now > 0 { "up" } else { "down" })) } else { (0, "no fresh cross".into()) })
        }
        2 | 3 => {
            let r = rsi(&xs, 14)?;
            let dir = if i == 2 {
                if r >= 55.0 { 1 } else if r <= 45.0 { -1 } else { 0 }
            } else if r >= 70.0 {
                -1
            } else if r <= 30.0 {
                1
            } else {
                0
            };
            Some((dir, format!("RSI {r:.0}")))
        }
        4 | 5 => {
            let (h, p) = macd_hist(&xs)?;
            let dir = if i == 4 {
                if h > 0.0 { 1 } else { -1 }
            } else if h > p && h < 0.0 {
                1 // still below zero but rising: selling pressure fading
            } else if h < p && h > 0.0 {
                -1
            } else {
                0
            };
            Some((dir, format!("hist {h:+.1} ({})", if h >= p { "rising" } else { "falling" })))
        }
        6 => {
            let (d, line) = supertrend(c, 10, 3.0)?;
            Some((d, format!("{} · line {line:.0}", if d > 0 { "up" } else { "down" })))
        }
        7 => {
            if xs.len() < 30 {
                return None;
            }
            let (f, s, c) = (*ema(&xs, 13).last()?, *ema(&xs, 20).last()?, *xs.last()?);
            // the two EMAs AND the last closed candle must agree; price between them = no view
            let dir = if f > s && c > f { 1 } else if f < s && c < f { -1 } else { 0 };
            let side = if f > s { "above" } else { "below" };
            let px = if c > f.max(s) { "price above both" } else if c < f.min(s) { "price below both" } else { "price between them" };
            Some((dir, format!("13 at {f:.0} {side} 20 at {s:.0}, {px}")))
        }
        _ => None,
    }
}

/// 13 and 20 EMA on completed 3-minute candles: (+1 up / −1 down / 0 mixed, reading).
/// Shown in GLANCE, drawn on the chart, and named on every signal (see `ema1320_pts`).
pub fn ema1320(bars: &[Bar], now: i64) -> Option<(i8, String)> {
    rule(7, &resample(bars, 3, now))
}

/// The two lines for the chart: (candle close time, 13 EMA, 20 EMA), completed 3-minute candles.
pub fn ema1320_lines(bars: &[Bar], now: i64) -> Vec<(i64, f64, f64)> {
    let c = resample(bars, 3, now);
    if c.len() < 30 {
        return Vec::new();
    }
    let xs: Vec<f64> = c.iter().map(|b| b.c).collect();
    c.iter().zip(ema(&xs, 13)).zip(ema(&xs, 20)).map(|((b, f), s)| (b.t + 180, f, s)).collect()
}

/// The rules the terminal uses, each on its steadiest timeframe in `indicator_validate`
/// (61 days, Sep–Dec 2026; reports/indicator-backtest-nifty.md). Picked for being positive on
/// EVERY timeframe, not just the single best cell: EMA 9/21 15m hit 53.8%, RSI 55/45 3m 53.1%,
/// Supertrend 15m 53.7%. Left out: MACD (mixed across timeframes), fresh EMA cross (mixed),
/// RSI 70/30 reversal (negative on every timeframe: overbought kept going up).
pub const BEST: [(usize, i64); 3] = [(0, 15), (2, 3), (6, 15)];

/// The indicators the terminal uses now: (name with timeframe, dir, reading).
pub fn read(bars: &[Bar], now: i64) -> Vec<(String, i8, String)> {
    let mut out = Vec::new();
    for (i, tf) in BEST {
        let c = resample(bars, tf, now);
        if let Some((d, why)) = rule(i, &c) {
            out.push((format!("{} {tf}m", RULES[i]), d, why));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bars(closes: &[f64]) -> Vec<Bar> {
        let t0 = 1_796_960_700; // 09:15 IST
        closes.iter().enumerate().map(|(i, &c)| Bar { t: t0 + 60 * i as i64, o: c, h: c + 1.0, l: c - 1.0, c, ..Default::default() }).collect()
    }

    #[test]
    fn resample_groups_from_the_open_and_drops_the_forming_candle() {
        let b = bars(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]);
        let r = resample(&b, 3, b[6].t + 30); // 7th minute still forming
        assert_eq!(r.len(), 2);
        assert_eq!((r[0].o, r[0].c, r[1].c), (1.0, 3.0, 6.0));
    }

    #[test]
    fn indicators_point_the_right_way() {
        let up: Vec<f64> = (0..80).map(|i| 100.0 + i as f64 + (i % 3) as f64 * 0.3).collect();
        let down: Vec<f64> = up.iter().rev().copied().collect();
        let (u, d) = (bars(&up), bars(&down));
        for i in [0usize, 2, 4, 6] {
            assert_eq!(rule(i, &u).unwrap().0, 1, "{} up", RULES[i]);
            assert_eq!(rule(i, &d).unwrap().0, -1, "{} down", RULES[i]);
        }
        assert_eq!((rule(7, &u).unwrap().0, rule(7, &d).unwrap().0), (1, -1), "EMA 13/20");
        // price back between / under the EMAs in an uptrend = no view, not a sell
        let mut dip = up.clone();
        dip.push(up[up.len() - 1] - 9.0);
        assert_eq!(rule(7, &bars(&dip)).unwrap().0, 0, "EMA 13/20 dip");
        assert!(rsi(&up, 14).unwrap() > 70.0);
        assert_eq!(rule(3, &u).unwrap().0, -1, "RSI reversal says overbought");
    }
}

/// Backtest: every rule × timeframe on every saved day's real NIFTY 1-minute candles.
#[cfg(test)]
mod validate {
    use super::*;

    #[test]
    #[ignore]
    fn indicator_validate() {
        let mut files: Vec<_> = std::fs::read_dir("replays").unwrap().filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.file_name().is_some_and(|f| f.to_string_lossy().starts_with("nifty-"))).collect();
        files.sort();
        // all days' candles, in order, so each day starts warmed up by the previous day
        let mut all: Vec<Bar> = Vec::new();
        let mut days: Vec<(String, usize, usize)> = Vec::new(); // (date, first idx, end idx)
        for f in &files {
            let Ok(d) = serde_json::from_str::<crate::replay::Day>(&std::fs::read_to_string(f).unwrap()) else { continue };
            let s = all.len();
            all.extend(d.spot.iter().map(|&(t, o, h, l, c)| Bar { t, o, h, l, c, ..Default::default() }));
            days.push((d.date.clone(), s, all.len()));
        }
        const H: [i64; 3] = [5, 15, 30];
        // stats[rule][tf] = (n, hits15, sum dir-move per horizon)
        let mut st = vec![vec![(0u32, 0u32, [0.0f64; 3]); TFS.len()]; RULES.len()];
        let mut base = (0u32, [0.0f64; 3]);
        for (_, s, e) in &days {
            let open = all[*s].t;
            let close = all[*e - 1].t;
            let price_at = |t: i64| -> Option<f64> { all[*s..*e].iter().rev().find(|b| b.t <= t).map(|b| b.c) };
            let mut t = open + 15 * 60;
            while t + 30 * 60 <= close {
                let lo = s.saturating_sub(400);
                let hist: Vec<Bar> = all[lo..*e].iter().filter(|b| b.t < t).cloned().collect();
                let Some(p0) = price_at(t - 60) else { t += 60; continue };
                let fwd: Vec<f64> = H.iter().map(|h| price_at(t - 60 + h * 60).unwrap_or(p0) - p0).collect();
                base.0 += 1;
                for k in 0..3 {
                    base.1[k] += fwd[k].abs();
                }
                for (ti, tf) in TFS.iter().enumerate() {
                    let c = resample(&hist, *tf, t);
                    let c = &c[c.len().saturating_sub(150)..];
                    for ri in 0..RULES.len() {
                        if let Some((d, _)) = rule(ri, c) {
                            if d == 0 {
                                continue;
                            }
                            let x = &mut st[ri][ti];
                            x.0 += 1;
                            x.1 += (fwd[1] * d as f64 > 0.0) as u32;
                            for k in 0..3 {
                                x.2[k] += fwd[k] * d as f64;
                            }
                        }
                    }
                }
                t += 60;
            }
        }
        let mut md = format!(
            "# Indicator backtest · NIFTY 1-minute candles · {} days ({} → {})\n\n\
             Every minute 09:30 → 14:59: each indicator on each timeframe (completed candles only, warmed up\n\
             with the previous days). When it points up (+1) or down (−1): did NIFTY then move that way?\n\
             avg = average move in the indicator's direction over the next 5 / 15 / 30 min (index pts; random ≈ 0).\n\
             hit = share of times the 15-min move went its way. Typical |move| for comparison: {:.1} / {:.1} / {:.1} pts.\n\n\
             | indicator | tf | n | hit 15m | avg 5m | avg 15m | avg 30m |\n|---|---|---:|---:|---:|---:|---:|\n",
            days.len(),
            days.first().map(|d| d.0.as_str()).unwrap_or(""),
            days.last().map(|d| d.0.as_str()).unwrap_or(""),
            base.1[0] / base.0.max(1) as f64,
            base.1[1] / base.0.max(1) as f64,
            base.1[2] / base.0.max(1) as f64
        );
        let mut best = Vec::new();
        for ri in 0..RULES.len() {
            let mut top: Option<(i64, f64, f64, u32)> = None;
            for (ti, tf) in TFS.iter().enumerate() {
                let (n, h, s) = st[ri][ti];
                let nn = n.max(1) as f64;
                md += &format!("| {} | {tf}m | {n} | {:.1}% | {:+.2} | {:+.2} | {:+.2} |\n", RULES[ri], 100.0 * h as f64 / nn, s[0] / nn, s[1] / nn, s[2] / nn);
                let score = s[1] / nn;
                if n >= 300 && top.is_none_or(|x| score > x.1) {
                    top = Some((*tf, score, 100.0 * h as f64 / nn, n));
                }
            }
            if let Some(b) = top {
                best.push(serde_json::json!({"rule": ri, "name": RULES[ri], "tf": b.0, "avg15": b.1, "hit15": b.2, "n": b.3}));
            }
        }
        md += "\n## Best timeframe per indicator (by average 15-min move in its direction, n ≥ 300)\n\n| indicator | best tf | avg 15m | hit 15m | n |\n|---|---|---:|---:|---:|\n";
        for b in &best {
            md += &format!("| {} | {}m | {:+.2} | {:.1}% | {} |\n", b["name"].as_str().unwrap(), b["tf"], b["avg15"].as_f64().unwrap(), b["hit15"].as_f64().unwrap(), b["n"]);
        }
        md += "\nReal NIFTY index candles (not modelled). No costs. Educational only, not investment advice.\n";
        std::fs::create_dir_all("reports").unwrap();
        std::fs::write("reports/indicator-backtest-nifty.md", &md).unwrap();
        std::fs::write("reports/indicator-best.json", serde_json::to_string_pretty(&best).unwrap()).unwrap();
        println!("{md}");
    }
}

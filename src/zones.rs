//! Support / resistance ZONES from open interest.
//!
//! A single wall strike is a point; writers usually defend a band. We start at the biggest
//! call OI at or above the money (resistance) and the biggest put OI at or below it
//! (support), then widen the band to the neighbouring strikes that hold at least 60% of
//! that peak. Hot spots are strikes whose total OI (calls + puts) is in the top quarter.

/// One strike of the chain, as the zones need it.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct StrikeOi {
    pub strike: f64,
    pub ce: f64,
    pub pe: f64,
    pub ce_chg: f64,
    pub pe_chg: f64,
}

impl StrikeOi {
    pub fn total(&self) -> f64 {
        self.ce + self.pe
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Zone {
    pub lo: f64,
    pub hi: f64,
    /// The strike with the most OI on the zone's side.
    pub peak: f64,
    /// OI on the zone's side (calls for resistance, puts for support), summed over the band.
    pub oi: f64,
    /// OI added (+) or removed (−) today over the band: + means writers are still building it.
    pub chg: f64,
}

impl Zone {
    pub fn contains(&self, strike: f64) -> bool {
        strike >= self.lo && strike <= self.hi
    }
    pub fn label(&self) -> String {
        let (lo, hi) = (self.lo.round() as i64, self.hi.round() as i64);
        match () {
            _ if lo == hi => format!("{lo}"),
            // 25600–25700 → "25600–700": same thousands, keep it short for the side panel
            _ if lo / 1000 == hi / 1000 => format!("{lo}–{:03}", hi % 1000),
            _ => format!("{lo}–{hi}"),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Zones {
    pub resist: Option<Zone>,
    pub support: Option<Zone>,
    pub max_total: f64,
    /// Strikes with total OI ≥ 75% of the biggest.
    pub hot: Vec<f64>,
}

/// Share of the peak a neighbour needs to join the zone.
const JOIN: f64 = 0.6;
const HOT: f64 = 0.75;

/// `rows` must be sorted by strike (either direction is fine).
pub fn zones(rows: &[StrikeOi], spot: f64) -> Zones {
    let mut rows: Vec<StrikeOi> = rows.iter().copied().filter(|r| r.total() > 0.0).collect();
    rows.sort_by(|a, b| a.strike.total_cmp(&b.strike));
    if rows.is_empty() {
        return Zones::default();
    }
    let atm = rows
        .iter()
        .enumerate()
        .min_by(|a, b| (a.1.strike - spot).abs().total_cmp(&(b.1.strike - spot).abs()))
        .map(|(i, _)| i)
        .unwrap_or(0);

    let band = |calls: bool| -> Option<Zone> {
        let side = |r: &StrikeOi| if calls { r.ce } else { r.pe };
        let chg = |r: &StrikeOi| if calls { r.ce_chg } else { r.pe_chg };
        // Resistance looks from ATM upwards, support from ATM downwards.
        let idx: Vec<usize> = if calls { (atm..rows.len()).collect() } else { (0..=atm).collect() };
        let peak_i = *idx.iter().max_by(|a, b| side(&rows[**a]).total_cmp(&side(&rows[**b])))?;
        let peak = side(&rows[peak_i]);
        if peak <= 0.0 {
            return None;
        }
        let (first, last) = (*idx.first()?, *idx.last()?);
        let (mut lo, mut hi) = (peak_i, peak_i);
        while lo > first && side(&rows[lo - 1]) >= JOIN * peak {
            lo -= 1;
        }
        while hi < last && side(&rows[hi + 1]) >= JOIN * peak {
            hi += 1;
        }
        let span = &rows[lo..=hi];
        Some(Zone {
            lo: rows[lo].strike,
            hi: rows[hi].strike,
            peak: rows[peak_i].strike,
            oi: span.iter().map(side).sum(),
            chg: span.iter().map(chg).sum(),
        })
    };

    let max_total = rows.iter().map(|r| r.total()).fold(0.0, f64::max);
    Zones {
        resist: band(true),
        support: band(false),
        max_total,
        hot: rows.iter().filter(|r| r.total() >= HOT * max_total).map(|r| r.strike).collect(),
    }
}

/// OI on one side summed over `zone`'s strikes in an older snapshot of the chain.
pub fn side_oi(rows: &[StrikeOi], zone: &Zone, calls: bool) -> f64 {
    rows.iter().filter(|r| zone.contains(r.strike)).map(|r| if calls { r.ce } else { r.pe }).sum()
}

/// What a ZONE HOLD signal needs back from the check.
#[derive(Debug)]
pub struct Hold {
    pub invalid: f64,
    pub reasons: Vec<String>,
    pub bonus: i32,
}

/// OI in the zone may fall at most this much over the look-back and still count as held.
pub const MAX_OI_DROP: f64 = 0.03;
/// Writers adding at least this much make the signal stronger.
pub const OI_ADDING: f64 = 0.02;

/// ZONE HOLD: price tested the zone in the last 15 minutes, made no new extreme for `hold_ms`,
/// bounced away from it, and the writers' OI in the zone is not being pulled
/// (fell less than 3% since `oi_then`). `support` true → BUY CE off support; false → BUY PE
/// off resistance. `prices` = (ms, spot), oldest first. `p` scales NIFTY points (SENSEX ≈ 3.3×).
#[allow(clippy::too_many_arguments)]
pub fn zone_hold(
    zone: &Zone,
    support: bool,
    oi_now: f64,
    oi_then: f64,
    prices: &[(i64, f64)],
    now: i64,
    price: f64,
    hold_ms: i64,
    p: impl Fn(f64) -> f64,
) -> Option<Hold> {
    if oi_then <= 0.0 || oi_now <= 0.0 {
        return None;
    }
    let window: Vec<&(i64, f64)> = prices.iter().filter(|(t, _)| now - t <= 15 * 60_000).collect();
    // the extreme towards the zone: lowest price for support, highest for resistance
    let ext = window.iter().copied().fold(None::<(i64, f64)>, |best, &(t, x)| match best {
        Some((_, b)) if (support && x >= b) || (!support && x <= b) => best,
        _ => Some((t, x)),
    })?;
    let (t_ext, ext) = ext;
    // (distance into the zone side: + means towards / through it)
    let dir = if support { -1.0 } else { 1.0 };
    let edge = if support { zone.hi } else { zone.lo }; // the near edge price meets first
    let far = if support { zone.lo } else { zone.hi };
    let touched = dir * (ext - edge) >= -p(10.0);
    let broken = dir * (ext - far) > p(15.0) || dir * (price - far) > 0.0;
    let held_long = now - t_ext >= hold_ms;
    let bounce = -dir * (price - ext);
    let still_near = dir * (price - edge) >= -p(40.0);
    if !touched || broken || !held_long || bounce < p(8.0) || !still_near {
        return None;
    }
    let ch = (oi_now - oi_then) / oi_then;
    if ch < -MAX_OI_DROP {
        return None;
    }
    let (who, side) = if support { ("put", "support") } else { ("call", "resistance") };
    let bonus = if ch >= OI_ADDING { 10 } else { 0 };
    let invalid = if support { ext.min(zone.lo) - p(10.0) } else { ext.max(zone.hi) + p(10.0) };
    Some(Hold {
        invalid,
        reasons: vec![
            format!(
                "tested {side} zone {} ({} {ext:.0}), held {} s, bounced {bounce:.0} pts",
                zone.label(),
                if support { "low" } else { "high" },
                (now - t_ext) / 1000
            ),
            format!(
                "{who} OI in the zone {:+.1}% in 10 min: {}",
                ch * 100.0,
                if ch >= OI_ADDING { "writers adding — defended" } else { "writers holding, not covering" }
            ),
        ],
        bonus,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sup() -> Zone {
        Zone { lo: 25600.0, hi: 25700.0, peak: 25700.0, oi: 4e7, chg: 0.0 }
    }
    /// 15 min of prices: falls from 25760 into the zone (low 25695 at minute 6), then climbs.
    fn dip_and_bounce(now: i64) -> Vec<(i64, f64)> {
        (0..=15)
            .map(|m| {
                let x = if m <= 6 { 25760.0 - 65.0 * m as f64 / 6.0 } else { 25695.0 + 3.0 * (m - 6) as f64 };
                (now - (15 - m) * 60_000, x)
            })
            .collect()
    }

    #[test]
    fn support_that_holds_with_steady_put_oi_says_buy_ce() {
        let now = 1_000_000_000_000;
        let prices = dip_and_bounce(now);
        let h = zone_hold(&sup(), true, 4.1e7, 4.0e7, &prices, now, 25722.0, 60_000, |x| x).unwrap();
        assert_eq!(h.bonus, 10); // +2.5%: writers adding
        assert!(h.invalid < 25600.0);
        // OI pulled 5% → no signal; a flat 1% dip still counts as held
        assert!(zone_hold(&sup(), true, 3.8e7, 4.0e7, &prices, now, 25722.0, 60_000, |x| x).is_none());
        assert_eq!(zone_hold(&sup(), true, 3.96e7, 4.0e7, &prices, now, 25722.0, 60_000, |x| x).unwrap().bonus, 0);
    }

    #[test]
    fn no_signal_without_a_test_a_bounce_or_after_a_break() {
        let now = 1_000_000_000_000;
        let prices = dip_and_bounce(now);
        // price back under the zone = broken
        assert!(zone_hold(&sup(), true, 4e7, 4e7, &prices, now, 25590.0, 60_000, |x| x).is_none());
        // the low was only just made: not held long enough
        let mut fresh = prices.clone();
        fresh.push((now - 10_000, 25690.0));
        assert!(zone_hold(&sup(), true, 4e7, 4e7, &fresh, now, 25700.0, 60_000, |x| x).is_none());
        // never came near the zone
        let high: Vec<(i64, f64)> = prices.iter().map(|(t, x)| (*t, x + 100.0)).collect();
        assert!(zone_hold(&sup(), true, 4e7, 4e7, &high, now, 25822.0, 60_000, |x| x).is_none());
    }

    #[test]
    fn resistance_mirror_says_buy_pe() {
        let now = 1_000_000_000_000;
        let res = Zone { lo: 26000.0, hi: 26100.0, peak: 26000.0, oi: 3e7, chg: 0.0 };
        let prices: Vec<(i64, f64)> = dip_and_bounce(now).iter().map(|(t, x)| (*t, 51700.0 - x)).collect(); // peak 26005
        let h = zone_hold(&res, false, 3e7, 3e7, &prices, now, 51700.0 - 25722.0, 60_000, |x| x).unwrap();
        assert!(h.invalid > 26100.0 && h.bonus == 0);
    }

    fn s(strike: f64, ce: f64, pe: f64) -> StrikeOi {
        StrikeOi { strike, ce, pe, ce_chg: ce / 10.0, pe_chg: -pe / 20.0 }
    }

    #[test]
    fn walls_widen_into_bands_on_the_right_side_of_spot() {
        let rows = [
            s(25700.0, 1e5, 40e5),
            s(25750.0, 1e5, 70e5),
            s(25800.0, 2e5, 100e5), // put peak
            s(25850.0, 3e5, 50e5),  // 50% of peak: not in the band
            s(25900.0, 9e5, 30e5),
            s(25950.0, 20e5, 20e5), // ATM
            s(26000.0, 45e5, 8e5),
            s(26050.0, 30e5, 4e5),
            s(26100.0, 80e5, 2e5),  // call peak
            s(26150.0, 50e5, 1e5),
            s(26200.0, 60e5, 1e5),
            s(26250.0, 20e5, 0.0),
        ];
        let z = zones(&rows, 25960.0);
        let r = z.resist.unwrap();
        assert_eq!((r.lo, r.hi, r.peak), (26100.0, 26200.0, 26100.0));
        assert!(r.chg > 0.0);
        let sup = z.support.unwrap();
        assert_eq!((sup.lo, sup.hi, sup.peak), (25750.0, 25800.0, 25800.0));
        assert!(sup.chg < 0.0);
        assert_eq!(z.hot, vec![25800.0, 26100.0]);
        assert_eq!(sup.label(), "25750–800");
        assert_eq!(Zone { lo: 25950.0, hi: 26050.0, peak: 26000.0, oi: 0.0, chg: 0.0 }.label(), "25950–26050");
    }

    #[test]
    fn no_oi_means_no_zones() {
        let z = zones(&[s(26000.0, 0.0, 0.0)], 26000.0);
        assert!(z.resist.is_none() && z.support.is_none());
    }
}

//! Demo market: a NIFTY-like price path and an option-chain OI that behaves like the real one.
//!
//! Price:
//!   • normal noise sized like NIFTY (a 1-minute move is ~±9 points, not ±50),
//!   • every few minutes an "impulse" (a sudden 25–70 point push over 30–90 s),
//!   • at the OI walls the market reacts like it usually does: mostly rejects, sometimes
//!     fakes out (pokes through, then reverses), sometimes breaks and runs.
//!
//! OI:
//!   • calls are written ABOVE spot (peak at the call wall), puts BELOW (peak at the put wall),
//!     in-the-money strikes hold little OI, round strikes hold more,
//!   • OI slowly drifts toward that shape around the *current* price, so as the market moves,
//!     new OI builds near the new price — and ΔOI shows it.

use std::collections::VecDeque;

use rand::{rngs::StdRng, Rng, SeedableRng};

use crate::{idx, pts, Contract};

pub struct Sim {
    rng: StdRng,
    pub spot: f64,
    pub open: f64,
    pub call_wall: f64,
    pub put_wall: f64,
    /// Queued pushes: (points per second, seconds left).
    impulses: VecDeque<(f64, f64)>,
    /// Seconds until a wall may react again (so one approach = one reaction).
    wall_cooldown: f64,
}

impl Sim {
    pub fn new(open: f64) -> Self {
        let big = 2.0 * idx().step; // walls sit on "round" strikes (100s for NIFTY)
        Sim {
            rng: StdRng::from_entropy(),
            spot: open,
            open,
            call_wall: ((open + pts(300.0)) / big).round() * big,
            put_wall: ((open - pts(200.0)) / big).round() * big,
            impulses: VecDeque::new(),
            wall_cooldown: 0.0,
        }
    }

    /// Standard normal random number (Box–Muller; `rand` 0.8 has no Normal without an extra crate).
    fn normal(&mut self) -> f64 {
        let (u1, u2): (f64, f64) = (self.rng.gen_range(1e-12..1.0), self.rng.gen_range(0.0..1.0));
        (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
    }

    fn push(&mut self, points: f64, secs: f64) {
        self.impulses.push_back((points / secs, secs));
    }

    /// Advance the market by `dt` seconds; returns the new spot.
    pub fn step(&mut self, dt: f64) -> f64 {
        // 1) noise: ~9 pts standard deviation per minute
        let sigma_per_sec = pts(7.0) / 60f64.sqrt();
        let mut d = self.normal() * sigma_per_sec * dt.sqrt();
        // a gentle pull back toward the open (markets drift, they don't wander forever)
        d -= (self.spot - self.open) * 0.000_35 * dt;

        // 2) the current impulse, if any
        if let Some((rate, left)) = self.impulses.front_mut() {
            let used = dt.min(*left);
            d += *rate * used;
            *left -= used;
            if *left <= 1e-9 {
                self.impulses.pop_front();
            }
        } else if self.rng.gen_bool((dt / 900.0).min(1.0)) {
            // 3) a new sudden move roughly every 15 minutes
            let size = pts(self.rng.gen_range(20.0..55.0)) * if self.rng.gen_bool(0.5) { 1.0 } else { -1.0 };
            let secs = self.rng.gen_range(30.0..90.0);
            self.push(size, secs);
        }

        // 4) walls: when price reaches one, the writers defend it — usually
        self.wall_cooldown = (self.wall_cooldown - dt).max(0.0);
        if self.wall_cooldown == 0.0 {
            for (wall, above) in [(self.call_wall, true), (self.put_wall, false)] {
                let near = if above { self.spot >= wall - pts(4.0) && self.spot < wall + pts(2.0) } else { self.spot <= wall + pts(4.0) && self.spot > wall - pts(2.0) };
                if near {
                    let away = if above { -1.0 } else { 1.0 }; // direction back into the range
                    self.impulses.clear();
                    let roll: f64 = self.rng.gen_range(0.0..1.0);
                    let mut r = |lo: f64, hi: f64| self.rng.gen_range(lo..hi);
                    let plan: Vec<(f64, f64)> = if roll < 0.55 {
                        // rejection
                        vec![(away * pts(r(20.0, 45.0)), r(40.0, 120.0))]
                    } else if roll < 0.80 {
                        // fake-out: poke through, stall, then snap back
                        vec![(-away * pts(r(10.0, 22.0)), r(20.0, 50.0)), (0.0, r(20.0, 60.0)), (away * pts(r(30.0, 55.0)), r(40.0, 90.0))]
                    } else {
                        // real break: run through and keep going
                        vec![(-away * pts(r(35.0, 70.0)), r(60.0, 150.0))]
                    };
                    for (p, secs) in plan {
                        self.push(p, secs);
                    }
                    self.wall_cooldown = 600.0;
                }
            }
        }
        self.spot += d;
        self.spot
    }

    /// `secs` of history, one sample every `every` seconds, ending at "now" (unix seconds).
    /// Starts at the open and returns the path; `self.spot` is where it ended.
    pub fn history(&mut self, secs: i64, every: i64, now: i64) -> Vec<(i64, f64)> {
        let n = secs / every;
        (0..n)
            .map(|i| {
                let p = self.step(every as f64);
                (now - (n - i) * every, p)
            })
            .collect()
    }

    /// The OI a strike "should" have with the market at `spot` (the shape OI drifts toward).
    pub fn target_oi(&self, c: &Contract, spot: f64) -> f64 {
        let step = idx().step;
        let round = if (c.strike / (10.0 * step)).fract().abs() < 1e-9 {
            1.9
        } else if (c.strike / (2.0 * step)).fract().abs() < 1e-9 {
            1.35
        } else {
            1.0
        };
        let g = |x: f64, w: f64| (-(x / w).powi(2)).exp();
        let (wall, near, itm) = if c.is_call {
            (c.strike - self.call_wall, c.strike - (spot + pts(100.0)), (spot - c.strike).max(0.0))
        } else {
            (c.strike - self.put_wall, c.strike - (spot - pts(100.0)), (c.strike - spot).max(0.0))
        };
        // far OTM still has a little; the wall has the most; just-OTM builds as price comes near
        let shape = 0.35 + 6.0 * g(wall, pts(140.0)) + 2.6 * g(near, pts(260.0));
        let itm_cut = (-itm / pts(120.0)).exp();
        1_000_000.0 * shape * itm_cut * round
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_market_looks_like_nifty() {
        let mut sim = Sim::new(25_960.0);
        let fine = sim.history(6 * 3600, 2, 0); // a full day at the demo's 2 s pace…
        let path: Vec<(i64, f64)> = fine.iter().step_by(30).copied().collect(); // …as 1-minute closes
        let moves: Vec<f64> = path.windows(2).map(|w| w[1].1 - w[0].1).collect();
        let sigma = (moves.iter().map(|m| m * m).sum::<f64>() / moves.len() as f64).sqrt();
        let (hi, lo) = path.iter().fold((f64::MIN, f64::MAX), |(h, l), p| (h.max(p.1), l.min(p.1)));
        println!("1-min σ {sigma:.1} pts · day range {:.0} pts · walls {} / {}", hi - lo, sim.put_wall, sim.call_wall);
        assert!((5.0..15.0).contains(&sigma), "1-minute moves like NIFTY's, got σ {sigma:.1}");
        assert!(hi - lo < 450.0, "day range {:.0} too wild", hi - lo);

        // OI shape: biggest call OI above spot, biggest put OI below spot, ITM small
        let spot = sim.spot;
        let strikes: Vec<f64> = (0..=80).map(|i| (spot / 50.0).round() * 50.0 + (i as f64 - 40.0) * 50.0).collect();
        let oi = |call: bool, k: f64| sim.target_oi(&Contract { token: 0, symbol: String::new(), strike: k, is_call: call, lot: 65 }, spot);
        let top = |call: bool| strikes.iter().copied().max_by(|a, b| oi(call, *a).total_cmp(&oi(call, *b))).unwrap();
        let (cw, pw) = (top(true), top(false));
        println!("spot {spot:.0}: max call OI at {cw}, max put OI at {pw}");
        assert!(cw > spot && pw < spot, "call wall above, put wall below");
        assert!(oi(false, spot + 900.0) < oi(false, pw) * 0.1, "deep ITM puts hold little OI");
    }
}

//! Price + open interest together: who is behind a move.
//!
//! | price | OI | name           | meaning                                              |
//! |-------|----|----------------|------------------------------------------------------|
//! |  up   | up | LONG BUILDUP   | new buyers opening positions: strong, can continue   |
//! | down  | up | SHORT BUILDUP  | new sellers opening positions: strong down           |
//! |  up   |down| SHORT COVERING | old sellers buying back: sharp, but can fade         |
//! | down  |down| LONG UNWINDING | old buyers selling out: weak, often slows down       |
//!
//! For an OPTION the same table reads from the option's own price and OI: call price down +
//! call OI up = call writing (resistance above); put price down + put OI up = put writing
//! (support below).

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    LongBuildup,
    ShortBuildup,
    ShortCovering,
    LongUnwinding,
    Quiet,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::LongBuildup => "LONG BUILDUP",
            Kind::ShortBuildup => "SHORT BUILDUP",
            Kind::ShortCovering => "SHORT COVERING",
            Kind::LongUnwinding => "LONG UNWINDING",
            Kind::Quiet => "quiet",
        }
    }
    pub fn meaning(self) -> &'static str {
        match self {
            Kind::LongBuildup => "price ↑ OI ↑: new longs, a strong move up",
            Kind::ShortBuildup => "price ↓ OI ↑: new shorts, a strong move down",
            Kind::ShortCovering => "price ↑ OI ↓: shorts buying back, sharp but can fade",
            Kind::LongUnwinding => "price ↓ OI ↓: longs exiting, weak, often slows down",
            Kind::Quiet => "price or OI barely moved",
        }
    }
    /// Short words for tight spaces.
    pub fn short_meaning(self) -> &'static str {
        match self {
            Kind::LongBuildup => "new buyers · strong up",
            Kind::ShortBuildup => "new sellers · strong down",
            Kind::ShortCovering => "shorts buying back · can fade",
            Kind::LongUnwinding => "longs exiting · weak",
            Kind::Quiet => "no clear side",
        }
    }
    /// Some(true) up, Some(false) down, None quiet.
    pub fn up(self) -> Option<bool> {
        match self {
            Kind::LongBuildup | Kind::ShortCovering => Some(true),
            Kind::ShortBuildup | Kind::LongUnwinding => Some(false),
            Kind::Quiet => None,
        }
    }
}

/// `dp` = price change in points, `doi` = OI change as a fraction (0.01 = +1%).
/// Below `min_pts` or `min_oi` it is too small to name.
pub fn classify(dp: f64, doi: f64, min_pts: f64, min_oi: f64) -> Kind {
    if dp.abs() < min_pts || doi.abs() < min_oi {
        return Kind::Quiet;
    }
    match (dp > 0.0, doi > 0.0) {
        (true, true) => Kind::LongBuildup,
        (false, true) => Kind::ShortBuildup,
        (true, false) => Kind::ShortCovering,
        (false, false) => Kind::LongUnwinding,
    }
}

/// The same four boxes, said in option-writer language for one option.
pub fn option_label(k: Kind, call: bool) -> (&'static str, &'static str) {
    match (k, call) {
        (Kind::ShortBuildup, true) => ("CALL WRITING", "selling calls: ceiling above"),
        (Kind::ShortBuildup, false) => ("PUT WRITING", "selling puts: floor below"),
        (Kind::ShortCovering, true) => ("CALL SHORT COVER", "writers exit: ceiling breaks ↑"),
        (Kind::ShortCovering, false) => ("PUT SHORT COVER", "writers exit: floor breaks ↓"),
        (Kind::LongBuildup, true) => ("CALL BUYING", "fresh bets on a rise"),
        (Kind::LongBuildup, false) => ("PUT BUYING", "fresh bets on a fall"),
        (Kind::LongUnwinding, true) => ("CALL LONGS EXIT", "buyers giving up"),
        (Kind::LongUnwinding, false) => ("PUT LONGS EXIT", "buyers giving up"),
        (Kind::Quiet, _) => ("quiet", "price or OI barely moved"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_four_quadrants() {
        assert_eq!(classify(30.0, 0.01, 10.0, 0.002), Kind::LongBuildup);
        assert_eq!(classify(-30.0, 0.01, 10.0, 0.002), Kind::ShortBuildup);
        assert_eq!(classify(30.0, -0.01, 10.0, 0.002), Kind::ShortCovering);
        assert_eq!(classify(-30.0, -0.01, 10.0, 0.002), Kind::LongUnwinding);
        assert_eq!(classify(4.0, 0.01, 10.0, 0.002), Kind::Quiet);
        assert_eq!(classify(40.0, 0.0005, 10.0, 0.002), Kind::Quiet);
    }
}

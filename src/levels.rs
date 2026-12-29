//! Long-term support / resistance from daily candles (history/<index>-daily.json).
//!
//! For "today" (the real date, or the replayed day) it finds, from the days BEFORE today:
//!   W  last week's high / low / close          M  last month's high / low / close
//!   Y  last year's high / low / close          52W  52-week high / low
//!   SW swing levels: daily turning points that price came back to 2+ times in the past year
//! and says which of them sit near a price.

use chrono::{Datelike, NaiveDate};

#[derive(Clone, Copy, Debug)]
#[allow(dead_code)] // the open is kept for completeness
pub struct Day(pub NaiveDate, pub f64, pub f64, pub f64, pub f64); // date, open, high, low, close

#[derive(Clone, Debug)]
pub struct LtLevel {
    pub price: f64,
    /// "W", "M", "Y", "52W" or "SW".
    pub tf: &'static str,
    /// e.g. "last week's low", "swing ×4 (last 23 Nov)".
    pub what: String,
}

impl LtLevel {
    pub fn short(&self) -> String {
        format!("{} {:.0}", self.tf, self.price)
    }
    pub fn long(&self) -> String {
        format!("{} {:.0} ({})", self.tf, self.price, self.what)
    }
}

pub fn daily_file() -> String {
    format!("history/{}-daily.json", crate::idx().name.to_lowercase())
}

pub fn load() -> Vec<Day> {
    std::fs::read_to_string(daily_file()).map(|t| parse(&t)).unwrap_or_default()
}

/// The file is a list of ["YYYY-MM-DD", open, high, low, close].
pub fn parse(text: &str) -> Vec<Day> {
    let raw: Vec<(String, f64, f64, f64, f64)> = serde_json::from_str(text).unwrap_or_default();
    raw.into_iter()
        .filter_map(|(d, o, h, l, c)| Some(Day(NaiveDate::parse_from_str(&d, "%Y-%m-%d").ok()?, o, h, l, c)))
        .collect()
}

fn hlc<'a>(days: impl Iterator<Item = &'a Day>) -> Option<(f64, f64, f64)> {
    let mut out: Option<(f64, f64, f64)> = None;
    for d in days {
        out = Some(match out {
            None => (d.2, d.3, d.4),
            Some((h, l, _)) => (h.max(d.2), l.min(d.3), d.4),
        });
    }
    out
}

/// All long-term levels for `today`, using only days before it.
pub fn levels(days: &[Day], today: NaiveDate) -> Vec<LtLevel> {
    let past: Vec<&Day> = days.iter().filter(|d| d.0 < today).collect();
    let mut out = Vec::new();
    let mut push3 = |tf: &'static str, name: &str, x: Option<(f64, f64, f64)>| {
        if let Some((h, l, c)) = x {
            out.push(LtLevel { price: h, tf, what: format!("{name} high") });
            out.push(LtLevel { price: l, tf, what: format!("{name} low") });
            out.push(LtLevel { price: c, tf, what: format!("{name} close") });
        }
    };
    let week = today.iso_week();
    let last_week = past.iter().rev().map(|d| d.0.iso_week()).find(|w| *w != week);
    push3("W", "last week's", last_week.and_then(|w| hlc(past.iter().copied().filter(|d| d.0.iso_week() == w))));
    let month = (today.year(), today.month());
    let last_month = past.iter().rev().map(|d| (d.0.year(), d.0.month())).find(|m| *m != month);
    push3("M", "last month's", last_month.and_then(|m| hlc(past.iter().copied().filter(|d| (d.0.year(), d.0.month()) == m))));
    push3("Y", &format!("{}'s", today.year() - 1), hlc(past.iter().copied().filter(|d| d.0.year() == today.year() - 1)));
    let year_ago = today - chrono::Duration::days(365);
    if let Some((h, l, _)) = hlc(past.iter().copied().filter(|d| d.0 >= year_ago)) {
        out.push(LtLevel { price: h, tf: "52W", what: "52-week high".into() });
        out.push(LtLevel { price: l, tf: "52W", what: "52-week low".into() });
    }
    out.extend(swings(&past, year_ago));
    out
}

/// Daily turning points (a high above / low below the 2 days each side) in the past year,
/// grouped when within 0.3% of each other, kept when price came back to them 2+ times.
fn swings(past: &[&Day], since: NaiveDate) -> Vec<LtLevel> {
    let d: Vec<&Day> = past.iter().copied().filter(|x| x.0 >= since).collect();
    let mut pts: Vec<(f64, NaiveDate)> = Vec::new();
    for i in 2..d.len().saturating_sub(2) {
        let around = [d[i - 2], d[i - 1], d[i + 1], d[i + 2]];
        if around.iter().all(|x| x.2 < d[i].2) {
            pts.push((d[i].2, d[i].0));
        }
        if around.iter().all(|x| x.3 > d[i].3) {
            pts.push((d[i].3, d[i].0));
        }
    }
    pts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut groups: Vec<Vec<(f64, NaiveDate)>> = Vec::new();
    for p in pts {
        match groups.last_mut() {
            Some(g) if (p.0 - g[0].0).abs() / g[0].0 < 0.003 => g.push(p),
            _ => groups.push(vec![p]),
        }
    }
    groups
        .into_iter()
        .filter_map(|g| {
            let price = g.iter().map(|p| p.0).sum::<f64>() / g.len() as f64;
            // touches: turning points in the group + other days whose high or low came within 0.15%
            let near = |x: f64| (x - price).abs() / price < 0.0015;
            let touches = d.iter().filter(|x| near(x.2) || near(x.3)).count().max(g.len());
            let last = g.iter().map(|p| p.1).max()?;
            (touches >= 2).then(|| LtLevel { price, tf: "SW", what: format!("swing ×{touches}, last {}", last.format("%-d %b")) })
        })
        .collect()
}

/// Levels within `within` points of `price`, nearest first.
pub fn near(levels: &[LtLevel], price: f64, within: f64) -> Vec<&LtLevel> {
    let mut v: Vec<&LtLevel> = levels.iter().filter(|l| (l.price - price).abs() <= within).collect();
    v.sort_by(|a, b| (a.price - price).abs().total_cmp(&(b.price - price).abs()));
    v
}

/// Nearest long-term level below and above `price`.
pub fn around(levels: &[LtLevel], price: f64) -> (Option<&LtLevel>, Option<&LtLevel>) {
    let below = levels.iter().filter(|l| l.price < price).max_by(|a, b| a.price.total_cmp(&b.price));
    let above = levels.iter().filter(|l| l.price > price).min_by(|a, b| a.price.total_cmp(&b.price));
    (below, above)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn friday_sees_last_weeks_and_months_levels() {
        let Ok(t) = std::fs::read_to_string("history/nifty-daily.json") else { return };
        let days = parse(&t);
        let today = NaiveDate::from_ymd_opt(2026, 12, 11).unwrap();
        let lv = levels(&days, today);
        let find = |what: &str| lv.iter().find(|l| l.what == what).map(|l| l.price);
        // week of 30 Nov – 4 Dec 2026: high 26150.55 (30 Nov), low 25457.15 (4 Dec)
        assert_eq!(find("last week's high"), Some(26150.55));
        assert_eq!(find("last week's low"), Some(25457.15));
        // November 2026
        assert_eq!(find("last month's high"), Some(26150.55));
        assert!(lv.iter().any(|l| l.tf == "SW"));
        assert!(lv.iter().all(|l| l.price > 20_000.0 && l.price < 28_000.0));
    }
}

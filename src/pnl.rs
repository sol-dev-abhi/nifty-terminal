//! Zerodha Console "P&L" report (.xlsx: Reports → P&L → F&O). One row per contract, no times:
//! enough for where the money went (charges, index, expiry, calls vs puts, size, cut losses vs
//! cut winners). The tradebook (style.rs) adds times: time of day, revenge trades, holding time.

use std::collections::BTreeMap;
use std::io::Read;

use anyhow::{anyhow, Result};

use crate::style::Style;

pub struct Pnl {
    pub period: String,
    pub charges: f64,
    pub charge_lines: Vec<(String, f64)>,
    pub realized: f64,
    /// symbol, quantity, buy value, sell value, realised P&L
    pub rows: Vec<(String, f64, f64, f64, f64)>,
}

fn unescape(s: &str) -> String {
    s.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'")
}

fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in s.chars() {
        match c {
            '<' => inside = true,
            '>' => inside = false,
            _ if !inside => out.push(c),
            _ => {}
        }
    }
    unescape(&out)
}

/// Text between `open…>` and `close`, for each occurrence.
fn blocks<'a>(s: &'a str, open: &str, close: &str) -> Vec<(&'a str, &'a str)> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(i) = rest.find(open) {
        let after = &rest[i + open.len()..];
        // the tag must end here (e.g. "<c " or "<row " / "<si>")
        let Some(gt) = after.find('>') else { break };
        let attrs = &after[..gt];
        if attrs.ends_with('/') {
            out.push((attrs, ""));
            rest = &after[gt + 1..];
            continue;
        }
        let body_start = &after[gt + 1..];
        let Some(end) = body_start.find(close) else { break };
        out.push((attrs, &body_start[..end]));
        rest = &body_start[end + close.len()..];
    }
    out
}

/// Rows of the first sheet as strings.
pub fn sheet_rows(path: &str) -> Result<Vec<Vec<String>>> {
    let mut z = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    let mut read = |name: &str| -> Result<String> {
        let mut s = String::new();
        z.by_name(name)?.read_to_string(&mut s)?;
        Ok(s)
    };
    let shared: Vec<String> = read("xl/sharedStrings.xml").map(|x| blocks(&x, "<si", "</si>").into_iter().map(|b| strip_tags(b.1)).collect()).unwrap_or_default();
    let sheet = read("xl/worksheets/sheet1.xml")?;
    Ok(blocks(&sheet, "<row", "</row>")
        .into_iter()
        .map(|(_, row)| {
            blocks(row, "<c ", "</c>")
                .into_iter()
                .filter_map(|(attrs, body)| {
                    let v = body.split("<v>").nth(1)?.split("</v>").next()?;
                    Some(if attrs.contains("t=\"s\"") { shared.get(v.parse::<usize>().ok()?)?.clone() } else { unescape(v) })
                })
                .collect::<Vec<String>>()
        })
        .filter(|r| !r.is_empty())
        .collect())
}

pub fn read(path: &str) -> Result<Pnl> {
    let rows = sheet_rows(path)?;
    let num = |s: &str| s.replace(',', "").parse::<f64>().unwrap_or(0.0);
    let mut p = Pnl { period: String::new(), charges: 0.0, charge_lines: Vec::new(), realized: 0.0, rows: Vec::new() };
    let mut in_charges = false;
    let mut in_table = false;
    for r in &rows {
        let first = r[0].as_str();
        if first.starts_with("P&L Statement") {
            p.period = first.split(" from ").nth(1).unwrap_or("").to_string();
        } else if first == "Charges" && r.len() == 2 && !in_charges {
            p.charges = num(&r[1]);
        } else if first == "Realized P&L" && r.len() == 2 {
            p.realized = num(&r[1]);
        } else if first == "Account Head" {
            in_charges = true;
        } else if first == "Symbol" {
            in_charges = false;
            in_table = true;
        } else if in_charges && r.len() == 2 && num(&r[1]) > 0.0 {
            p.charge_lines.push((first.trim_end_matches(" - Z").to_string(), num(&r[1])));
        } else if in_table && r.len() >= 6 {
            p.rows.push((first.to_string(), num(&r[2]), num(&r[3]), num(&r[4]), num(&r[5])));
        }
    }
    if p.rows.is_empty() {
        return Err(anyhow!("{path}: no contract rows — is this the Console P&L report?"));
    }
    Ok(p)
}

/// "NIFTY 8 Dec" / "SENSEX Nov (monthly)" from an option symbol.
fn expiry_label(sym: &str) -> String {
    let ix = if sym.starts_with("SENSEX") { "SENSEX" } else if sym.starts_with("BANKNIFTY") { "BANKNIFTY" } else { "NIFTY" };
    let rest = &sym[ix.len()..];
    let months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    match rest.get(2..3) {
        Some(c) if c.chars().all(|c| c.is_ascii_digit() || "OND".contains(c)) && rest.get(3..5).is_some_and(|d| d.chars().all(|c| c.is_ascii_digit())) => {
            let m = match c {
                "O" => 10,
                "N" => 11,
                "D" => 12,
                d => d.parse().unwrap_or(1),
            };
            format!("{ix} {} {}", rest[3..5].trim_start_matches('0'), months[m - 1])
        }
        _ => format!("{ix} {} (monthly)", rest.get(2..5).map(|m| m[..1].to_string() + &m[1..].to_lowercase()).unwrap_or_default()),
    }
}

pub fn analyse(p: &Pnl) -> Style {
    let inr = crate::ui::inr;
    let lakh = |x: f64| format!("₹{:.1}L", x / 1e5);
    let rows = &p.rows;
    let gross: f64 = rows.iter().map(|r| r.4).sum();
    let bought: f64 = rows.iter().map(|r| r.2).sum();
    let net = gross - p.charges;
    let winners: Vec<_> = rows.iter().filter(|r| r.4 > 0.0).collect();
    let losers: Vec<_> = rows.iter().filter(|r| r.4 < 0.0).collect();
    let pct = |g: &[&(String, f64, f64, f64, f64)]| 100.0 * g.iter().map(|r| r.4).sum::<f64>() / g.iter().map(|r| r.2).sum::<f64>().max(1.0);
    let (win_pct, loss_pct) = (pct(&winners), pct(&losers));
    let brokerage = p.charge_lines.iter().find(|c| c.0.starts_with("Brokerage")).map(|c| c.1).unwrap_or(0.0);
    let orders = (brokerage / 20.0).round();

    let mut s = Style { built: crate::now().format("%Y-%m-%d %H:%M").to_string(), trips: rows.len(), ..Default::default() };
    let mut period = p.period.split(" to ");
    s.from = period.next().unwrap_or("").to_string();
    s.to = period.next().unwrap_or("").to_string();

    // groups
    let group = |key: &dyn Fn(&str) -> String| {
        let mut m: BTreeMap<String, (f64, f64, usize)> = BTreeMap::new();
        for r in rows {
            let e = m.entry(key(&r.0)).or_default();
            e.0 += r.4;
            e.1 += r.2;
            e.2 += 1;
        }
        m
    };
    let by_ix = group(&|s| if s.starts_with("SENSEX") { "SENSEX".into() } else { "NIFTY".into() });
    let by_side = group(&|s| if s.ends_with("CE") { "calls (CE)".into() } else if s.ends_with("PE") { "puts (PE)".into() } else { "futures".into() });
    let by_exp = group(&|s| expiry_label(s));
    let line = |k: &str, v: &(f64, f64, usize)| format!("{k:<22} {:>10}  on {:>8} traded · {} contracts", lakh(v.0), lakh(v.1), v.2);

    let worst_exp = by_exp.iter().min_by(|a, b| a.1 .0.total_cmp(&b.1 .0));
    let best_exp = by_exp.iter().max_by(|a, b| a.1 .0.total_cmp(&b.1 .0));
    let mut sorted: Vec<_> = rows.iter().collect();
    sorted.sort_by(|a, b| a.4.total_cmp(&b.4));
    let big_losses: Vec<_> = sorted.iter().filter(|r| r.4 < -1_000_000.0).collect();

    // keep / stop
    let mut keep = Vec::new();
    let mut stop = Vec::new();
    if p.charges > 0.0 {
        stop.push(format!(
            "Charges took {} of your {} gross profit ({:.0}%){}. Fewer, bigger-reason trades: every round trip costs STT + exchange fees on both sides.",
            lakh(p.charges),
            lakh(gross),
            100.0 * p.charges / gross.abs().max(1.0),
            if orders > 0.0 { format!(", about {orders:.0} executed orders") } else { String::new() }
        ));
    }
    if loss_pct.abs() > win_pct {
        stop.push(format!(
            "Losing contracts lost {:.0}% of the money put in; winning ones made {:.0}%. Losses run about {:.1}× further than wins: set the stop before entry and keep it.",
            loss_pct.abs(),
            win_pct,
            loss_pct.abs() / win_pct.max(0.1)
        ));
    }
    if let Some((k, v)) = worst_exp.filter(|x| x.1 .0 < 0.0) {
        stop.push(format!(
            "{k} expiry alone: {} on {} traded. One bad expiry undid weeks: cap the loss per day (e.g. 2% of capital) and stop when hit.",
            lakh(v.0),
            lakh(v.1)
        ));
    }
    if !big_losses.is_empty() {
        stop.push(format!(
            "{} contracts lost over ₹10L each ({}). Position size is the risk, not the strike.",
            big_losses.len(),
            big_losses.iter().take(4).map(|r| format!("{} {}", r.0, lakh(r.4))).collect::<Vec<_>>().join(", ")
        ));
    }
    if let (Some(n), Some(sx)) = (by_ix.get("NIFTY"), by_ix.get("SENSEX")) {
        let (good, bad, gv, bv) = if n.0 >= sx.0 { ("NIFTY", "SENSEX", n, sx) } else { ("SENSEX", "NIFTY", sx, n) };
        if bv.0 < 0.0 {
            stop.push(format!("{bad}: {} vs {good}: {}. Trade {good} only for the next month.", lakh(bv.0), lakh(gv.0)));
        }
        keep.push(format!("{good} is where you make money ({} on {} traded).", lakh(gv.0), lakh(gv.1)));
    }
    if let Some((k, v)) = best_exp.filter(|x| x.1 .0 > 0.0) {
        keep.push(format!("Your best expiry was {k} ({}). Replay those days (nifty-terminal replay) and write down what you did right.", lakh(v.0)));
    }
    let monthly: f64 = by_exp.iter().filter(|(k, _)| k.contains("monthly")).map(|(_, v)| v.0).sum();
    if monthly < 0.0 {
        stop.push(format!("Monthly-expiry options: {}. Stick to the weekly you know.", lakh(monthly)));
    }
    keep.push(format!(
        "{:.0}% of contracts closed green ({} of {}). Your entries are often right: the leak is size, charges and the big losers.",
        100.0 * winners.len() as f64 / rows.len() as f64,
        winners.len(),
        rows.len()
    ));
    s.sections.push(("Keep doing".into(), keep));
    s.sections.push(("Stop doing".into(), stop));

    // numbers
    let mut nums = vec![
        format!("Gross realised {} − charges {} = net {}", inr(gross), inr(p.charges), inr(net)),
        format!("Bought {} worth of options in the period", lakh(bought)),
        format!(
            "{} winning contracts made {} ({:.1}% on money in) · {} losing contracts lost {} ({:.1}%)",
            winners.len(),
            lakh(winners.iter().map(|r| r.4).sum()),
            win_pct,
            losers.len(),
            lakh(losers.iter().map(|r| r.4).sum()),
            loss_pct
        ),
    ];
    if !p.charge_lines.is_empty() {
        let mut c = p.charge_lines.clone();
        c.sort_by(|a, b| b.1.total_cmp(&a.1));
        nums.push(format!("Charges: {}", c.iter().take(4).map(|(k, v)| format!("{k} {}", lakh(*v))).collect::<Vec<_>>().join(" · ")));
    }
    s.sections.push((format!("Your numbers ({} → {}, {} contracts)", s.from, s.to, rows.len()), nums));
    s.sections.push(("By index".into(), by_ix.iter().map(|(k, v)| line(k, v)).collect()));
    s.sections.push(("Calls vs puts".into(), by_side.iter().map(|(k, v)| line(k, v)).collect()));
    let mut exp: Vec<_> = by_exp.iter().collect();
    exp.sort_by(|a, b| a.1 .0.total_cmp(&b.1 .0));
    s.sections.push(("By expiry (worst first)".into(), exp.iter().map(|(k, v)| line(k, v)).collect()));
    s.sections.push((
        "Biggest losers / winners".into(),
        sorted
            .iter()
            .take(5)
            .chain(sorted.iter().rev().take(5))
            .map(|r| format!("{:<22} {:>9}  ({:+.0}% of {} in)", r.0, lakh(r.4), 100.0 * r.4 / r.2.max(1.0), lakh(r.2)))
            .collect(),
    ));
    s.sections.push((
        "Not in this report".into(),
        vec!["Times of trades. The tradebook export (Console → Reports → Tradebook) adds time of day, holding time, revenge re-entries and averaging down.".into()],
    ));
    s
}

#[cfg(test)]
mod tests {
    #[test]
    fn expiry_labels() {
        assert_eq!(super::expiry_label("NIFTY26D0826000CE"), "NIFTY 8 Dec");
        assert_eq!(super::expiry_label("SENSEX26N1982200PE"), "SENSEX 19 Nov");
        assert_eq!(super::expiry_label("NIFTY26NOV25500PE"), "NIFTY Nov (monthly)");
    }
}

//! P: STRATEGY & PAYOFF screen (Sensibull-style), with a long-straddle check.
//!
//!   1 LONG STRADDLE            buy ATM CE + ATM PE                 big move either way
//!   2 LONG STRANGLE            buy CE +d, PE −d                    cheaper, needs a bigger move
//!   3 SHORT STRADDLE + hedges  sell ATM CE + PE, buy CE/PE ±w     = IRON FLY, NIFTY stays put
//!   4 SHORT STRANGLE + hedges  sell CE +d / PE −d, buy ±(d+w)     = IRON CONDOR, stays in a range
//!   5 CALL BUTTERFLY           buy CE −w, sell 2 × ATM CE, buy +w  cheap bet NIFTY pins at ATM
//!   6 BULL PUT SPREAD          sell PE −d, buy PE −(d+w)           credit, wins if NIFTY holds up
//!   7 BEAR CALL SPREAD         sell CE +d, buy CE +(d+w)           credit, wins if NIFTY stays down
//!   8 YOUR POSITIONS           whatever you hold now
//! d = short-strike distance from ATM in strikes (< / >), w = hedge width in strikes ([ / ]).
//! + / − = ±1 lot, { / } = ±100 lots (up to MAX_LOTS_PER_ORDER).
//! Every sell has a bought hedge, so max loss is always fixed. Enter → review → y places it:
//! the hedges (buys) go first, the sells only once every buy has filled.
//!
//! For each: the payoff at expiry (and "today" from Black-Scholes at each leg's IV), max profit,
//! max loss, breakevens, the chance of profit (lognormal at the ATM IV), net Δ / Θ / Vega.
//! The STRADDLE CHECK says when buying a straddle has the odds on its side: options cheap
//! (low IV percentile), the market coiled (quiet futures, small range so far), and OI walls
//! close on both sides (a squeeze: when one breaks, it moves fast).

use ratatui::{prelude::*, widgets::*};

use crate::{bs_price, norm_cdf_pub, App, Contract};

pub const NAMES: [&str; 8] = [
    "LONG STRADDLE",
    "LONG STRANGLE",
    "SHORT STRADDLE + hedges (IRON FLY)",
    "SHORT STRANGLE + hedges (IRON CONDOR)",
    "CALL BUTTERFLY",
    "BULL PUT SPREAD (credit, hedged)",
    "BEAR CALL SPREAD (credit, hedged)",
    "YOUR POSITIONS",
];
pub const POSITIONS: u8 = 7;

#[derive(Clone, Debug)]
pub struct Leg {
    pub c: Contract,
    /// + bought, − sold (quantity, not lots)
    pub qty: i64,
    pub px: f64,
    pub iv: f64,
}

pub struct Payoff {
    pub legs: Vec<Leg>,
    pub net: f64, // premium paid (+) / received (−), ₹
    pub max_profit: Option<f64>,
    pub max_loss: Option<f64>,
    pub breakevens: Vec<f64>,
    pub pop: f64,
    pub delta: f64,
    pub theta: f64,
    pub vega: f64,
    pub expiry_curve: Vec<(f64, f64)>,
    pub today_curve: Vec<(f64, f64)>,
    pub range: (f64, f64),
}

impl App {
    fn leg(&self, c: &Option<Contract>, lots: i64) -> Option<Leg> {
        let c = c.clone()?;
        let t = self.ticks.get(&c.token)?;
        let px = if lots > 0 { t.asks[0].price.max(t.ltp) } else { t.bids[0].price.max(0.0).max(t.ltp * 0.995) };
        let iv = self.greeks(&Some(c.clone())).map(|g| g.iv).or(self.atm_iv()).unwrap_or(0.13);
        Some(Leg { qty: lots * c.lot as i64, c, px, iv })
    }

    pub fn strategy_legs(&self, which: u8) -> Vec<Leg> {
        let lots = self.lots.max(1) as i64;
        let atm = self.atm_index() as isize;
        // +n = n strikes HIGHER, whichever way the rows are sorted
        let asc = self.rows.first().map(|r| r.strike).unwrap_or(0.0) <= self.rows.last().map(|r| r.strike).unwrap_or(0.0);
        let row = |n: isize| {
            let i = atm + if asc { n } else { -n };
            (i >= 0).then(|| self.rows.get(i as usize)).flatten()
        };
        let (d, w) = (self.pay_dist.max(1) as isize, self.pay_wing.max(1) as isize);
        let ce = |n: isize, q: i64| row(n).and_then(|r| self.leg(&r.ce, q));
        let pe = |n: isize, q: i64| row(n).and_then(|r| self.leg(&r.pe, q));
        let mut legs: Vec<Option<Leg>> = match which {
            0 => vec![ce(0, lots), pe(0, lots)],
            1 => vec![ce(d, lots), pe(-d, lots)],
            2 => vec![ce(w, lots), pe(-w, lots), ce(0, -lots), pe(0, -lots)],
            3 => vec![ce(d + w, lots), pe(-d - w, lots), ce(d, -lots), pe(-d, -lots)],
            4 => vec![ce(-w, lots), ce(w, lots), ce(0, -2 * lots)],
            5 => vec![pe(-d - w, lots), pe(-d, -lots)],
            6 => vec![ce(d + w, lots), ce(d, -lots)],
            _ => {
                return self
                    .trade
                    .positions
                    .iter()
                    .filter(|p| p.qty != 0)
                    .filter_map(|p| {
                        let c = self.contract_by_symbol(&p.symbol)?;
                        let iv = self.greeks(&Some(c.clone())).map(|g| g.iv).or(self.atm_iv()).unwrap_or(0.13);
                        Some(Leg { c, qty: p.qty, px: p.avg(), iv })
                    })
                    .collect()
            }
        };
        // a missing leg (strike outside the loaded chain) would leave a sell unhedged: show nothing
        if legs.iter().any(|l| l.is_none()) {
            legs.clear();
        }
        legs.into_iter().flatten().collect()
    }

    /// The orders that open strategy `which` (not for YOUR POSITIONS). Buys = hedges go first;
    /// every sell is covered by a buy of the same type, so it is marked hedged.
    pub fn strategy_orders(&self, which: u8) -> Vec<crate::trade::OrderReq> {
        if which >= POSITIONS {
            return Vec::new();
        }
        let mut v: Vec<_> = self
            .strategy_legs(which)
            .into_iter()
            .map(|l| crate::trade::OrderReq {
                symbol: l.c.symbol.clone(),
                token: l.c.token,
                lot: l.c.lot,
                is_buy: l.qty > 0,
                qty: l.qty.unsigned_abs() as u32,
                market: true,
                price: 0.0,
                hedged: l.qty < 0,
            })
            .collect();
        v.sort_by_key(|r| !r.is_buy);
        v
    }

    /// Enter on the payoff screen: review box, y sends.
    pub fn ask_place_strategy(&mut self, which: u8) {
        let reqs = self.strategy_orders(which);
        if reqs.is_empty() {
            self.status = if which >= POSITIONS { "that's your positions — pick 1–7 to place a strategy".into() } else { "can't build it: a strike is outside the loaded chain (try a smaller distance / width)".into() };
            return;
        }
        let p = self.payoff(&self.strategy_legs(which));
        let max_loss = p.as_ref().and_then(|p| p.max_loss);
        // capital: a debit needs the debit; a hedged credit needs about its max loss (+10%)
        let need = p.as_ref().map(|p| if p.net > 0.0 { p.net } else { max_loss.unwrap_or(0.0).abs() * 1.1 }).unwrap_or(0.0);
        if let Some(e) = self.capital_check(need, false) {
            self.status = e;
            return;
        }
        self.payoff_popup = None;
        self.trade.confirm = Some(crate::trade::Confirm::Strategy(NAMES[which as usize].to_string(), reqs, max_loss));
    }

    pub fn payoff(&self, legs: &[Leg]) -> Option<Payoff> {
        if legs.is_empty() || self.spot <= 0.0 {
            return None;
        }
        let t = self.years_to_expiry();
        let iv = self.atm_iv().unwrap_or(0.13);
        let em = self.spot * iv * t.sqrt(); // 1 standard deviation to expiry
        let half = (em * 3.0).max(self.spot * 0.03);
        let (lo, hi) = (self.spot - half, self.spot + half);
        let n = 240;
        let at_expiry = |s: f64| -> f64 {
            legs.iter().map(|l| l.qty as f64 * ((if l.c.is_call { (s - l.c.strike).max(0.0) } else { (l.c.strike - s).max(0.0) }) - l.px)).sum()
        };
        let today = |s: f64| -> f64 { legs.iter().map(|l| l.qty as f64 * (bs_price(s, l.c.strike, t, l.iv, l.c.is_call) - l.px)).sum() };
        let xs: Vec<f64> = (0..=n).map(|i| lo + (hi - lo) * i as f64 / n as f64).collect();
        let expiry_curve: Vec<(f64, f64)> = xs.iter().map(|&s| (s, at_expiry(s))).collect();
        let today_curve: Vec<(f64, f64)> = xs.iter().map(|&s| (s, today(s))).collect();
        let mut breakevens = Vec::new();
        for w in expiry_curve.windows(2) {
            if (w[0].1 <= 0.0) != (w[1].1 <= 0.0) {
                let (a, b) = (w[0], w[1]);
                breakevens.push(a.0 + (b.0 - a.0) * (-a.1) / (b.1 - a.1));
            }
        }
        // unbounded sides: a net long call (put) leg count makes profit / loss open-ended
        let calls: i64 = legs.iter().filter(|l| l.c.is_call).map(|l| l.qty).sum();
        let puts_far = at_expiry(0.01);
        let max_profit = if calls > 0 { None } else { Some(expiry_curve.iter().map(|p| p.1).fold(f64::MIN, f64::max).max(puts_far)) };
        let max_loss = if calls < 0 { None } else { Some(expiry_curve.iter().map(|p| p.1).fold(f64::MAX, f64::min).min(puts_far)) };
        // chance of profit at expiry: lognormal with the ATM IV
        let cdf = |s: f64| {
            let d = ((s / self.spot).ln() + 0.5 * iv * iv * t) / (iv * t.sqrt());
            norm_cdf_pub(d)
        };
        let mut pop = 0.0;
        for w in expiry_curve.windows(2) {
            if (w[0].1 + w[1].1) / 2.0 > 0.0 {
                pop += cdf(w[1].0) - cdf(w[0].0);
            }
        }
        if expiry_curve.first().is_some_and(|p| p.1 > 0.0) {
            pop += cdf(lo);
        }
        if expiry_curve.last().is_some_and(|p| p.1 > 0.0) {
            pop += 1.0 - cdf(hi);
        }
        let (mut delta, mut theta, mut vega) = (0.0, 0.0, 0.0);
        for l in legs {
            if let Some(g) = self.greeks(&Some(l.c.clone())) {
                delta += g.delta * l.qty as f64;
                theta += g.theta_day * l.qty as f64;
                vega += g.vega * l.qty as f64;
            }
        }
        Some(Payoff {
            net: legs.iter().map(|l| l.px * l.qty as f64).sum(),
            legs: legs.to_vec(),
            max_profit,
            max_loss,
            breakevens,
            pop: pop.clamp(0.0, 1.0),
            delta,
            theta,
            vega,
            expiry_curve,
            today_curve,
            range: (lo, hi),
        })
    }

    /// Does a LONG straddle have the odds on its side now? (score 0–3, reasons)
    pub fn straddle_check(&self) -> (u8, Vec<(String, bool)>) {
        let mut out = Vec::new();
        let ivp = self.vix_ivp().or(self.own_ivp()).map(|x| x.0);
        out.push(match ivp {
            Some(p) => (format!("options cheap: IV percentile {p:.0} (want < 35)"), p < 35.0),
            None => ("IV percentile unknown (needs VIX history)".into(), false),
        });
        let quiet = self.fut_buildup(30).is_some_and(|(k, _, _)| k == crate::buildup::Kind::Quiet);
        let (dlo, dhi) = self.fut_bars.iter().fold((f64::MAX, f64::MIN), |a, b| (a.0.min(b.l), a.1.max(b.h)));
        let day_range = if dhi > dlo { dhi - dlo } else { 0.0 };
        let coiled = quiet && day_range > 0.0 && day_range < crate::pts(110.0);
        out.push((format!("market coiled: futures 30m {} · range so far {day_range:.0} pts", if quiet { "quiet" } else { "moving" }), coiled));
        let z = self.oi_zones();
        let squeeze = match (&z.support, &z.resist) {
            (Some(s), Some(r)) => {
                let w = r.lo - s.hi;
                (format!("OI walls {:.0} / {:.0} only {w:.0} pts apart (squeeze)", s.peak, r.peak), w <= crate::pts(250.0))
            }
            _ => ("OI walls not both found".into(), false),
        };
        out.push(squeeze);
        (out.iter().filter(|x| x.1).count() as u8, out)
    }
}

pub fn draw(f: &mut Frame, app: &App, which: u8) {
    let inr = crate::ui::inr;
    let area = f.area();
    let (w, h) = (area.width.min(150), area.height.min(38));
    let rect = Rect::new((area.width - w) / 2, (area.height - h) / 2, w, h);
    f.render_widget(Clear, rect);
    let gold = Color::Rgb(240, 200, 80);
    let block = Block::bordered()
        .border_style(Style::new().fg(gold))
        .title(Span::styled(format!(" 📈 STRATEGY & PAYOFF · {} · {} lot(s) ", NAMES[which as usize], app.lots.max(1)), Style::new().fg(gold).bold()))
        .title_bottom(
            Line::from(format!(
                " 1–7 strategy · 8 yours · < > short strikes ±{} · [ ] hedge width {} · + − ±1 · {{ }} ±100 lots · Enter place · P/Esc close ",
                app.pay_dist.max(1),
                app.pay_wing.max(1)
            ))
            .right_aligned(),
        );
    let inner = block.inner(rect);
    f.render_widget(block, rect);
    let cols = Layout::horizontal([Constraint::Min(60), Constraint::Length(58)]).split(inner);
    let legs = app.strategy_legs(which);
    let Some(p) = app.payoff(&legs) else {
        let msg = if which >= POSITIONS {
            " no open positions yet".to_string()
        } else {
            format!(
                " can't build it: a strike {} strikes from ATM is outside the loaded chain or has no price yet.\n Press {{ or [ to bring the strikes closer (now ±{} short, {} hedge width).",
                app.pay_dist.max(1) + app.pay_wing.max(1),
                app.pay_dist.max(1),
                app.pay_wing.max(1)
            )
        };
        f.render_widget(Paragraph::new(msg), inner);
        return;
    };
    // chart
    let (ymin, ymax) = p
        .expiry_curve
        .iter()
        .chain(p.today_curve.iter())
        .fold((f64::MAX, f64::MIN), |a, q| (a.0.min(q.1), a.1.max(q.1)));
    let pad = (ymax - ymin).max(1.0) * 0.08;
    let zero: Vec<(f64, f64)> = vec![(p.range.0, 0.0), (p.range.1, 0.0)];
    let spot_line: Vec<(f64, f64)> = vec![(app.spot, ymin - pad), (app.spot, ymax + pad)];
    let green: Vec<(f64, f64)> = p.expiry_curve.iter().copied().filter(|q| q.1 >= 0.0).collect();
    let red: Vec<(f64, f64)> = p.expiry_curve.iter().copied().filter(|q| q.1 < 0.0).collect();
    let ds = vec![
        Dataset::default().marker(symbols::Marker::Braille).data(&zero).graph_type(GraphType::Line).style(Style::new().fg(Color::DarkGray)),
        Dataset::default().marker(symbols::Marker::Braille).data(&spot_line).graph_type(GraphType::Line).style(Style::new().fg(gold)),
        Dataset::default().name("today (T+0)").marker(symbols::Marker::Braille).data(&p.today_curve).graph_type(GraphType::Line).style(Style::new().fg(Color::Cyan)),
        Dataset::default().name("at expiry · profit").marker(symbols::Marker::Braille).data(&green).graph_type(GraphType::Scatter).style(Style::new().fg(Color::Green)),
        Dataset::default().name("at expiry · loss").marker(symbols::Marker::Braille).data(&red).graph_type(GraphType::Scatter).style(Style::new().fg(Color::Red)),
    ];
    let xl = |x: f64| Span::raw(format!("{x:.0}"));
    let chart = Chart::new(ds)
        .x_axis(Axis::default().bounds([p.range.0, p.range.1]).labels(vec![xl(p.range.0), xl(app.spot), xl(p.range.1)]).style(Style::new().fg(Color::DarkGray)))
        .y_axis(
            Axis::default()
                .bounds([ymin - pad, ymax + pad])
                .labels(vec![Span::raw(inr(ymin)), Span::raw("₹0"), Span::raw(inr(ymax))])
                .style(Style::new().fg(Color::DarkGray)),
        )
        .legend_position(Some(LegendPosition::TopLeft));
    f.render_widget(chart, cols[0]);
    // stats
    let mut lines: Vec<Line> = Vec::new();
    let h1 = |t: &str| Line::from(Span::styled(t.to_string(), Style::new().fg(gold).bold()));
    lines.push(h1("LEGS"));
    for l in &p.legs {
        let side = if l.qty > 0 { ("BUY ", Color::Green) } else { ("SELL", Color::Red) };
        lines.push(Line::from(vec![
            Span::styled(format!(" {} ", side.0), Style::new().fg(side.1).bold()),
            Span::raw(format!("{:>3} lot {:<10} @ {:>7.2}  IV {:.1}%", l.qty.abs() / l.c.lot.max(1) as i64, crate::optbase::short_sym(&l.c.symbol), l.px, l.iv * 100.0)),
        ]));
    }
    lines.push(Line::raw(""));
    lines.push(h1("NUMBERS"));
    let kv = |k: &str, v: String, c: Color| Line::from(vec![Span::styled(format!(" {k:<18}"), Style::new().fg(Color::DarkGray)), Span::styled(v, Style::new().fg(c).bold())]);
    lines.push(kv(if p.net >= 0.0 { "premium paid" } else { "premium received" }, inr(p.net.abs()), Color::White));
    lines.push(kv("max profit", p.max_profit.map(inr).unwrap_or_else(|| "unlimited".into()), Color::Green));
    lines.push(kv("max loss", p.max_loss.map(inr).unwrap_or_else(|| "UNLIMITED".into()), Color::Red));
    lines.push(kv("breakevens", p.breakevens.iter().map(|b| format!("{b:.0} ({:+.0})", b - app.spot)).collect::<Vec<_>>().join("  "), Color::White));
    lines.push(kv("chance of profit", format!("{:.0}% (at expiry, ATM IV)", p.pop * 100.0), gold));
    lines.push(kv("net Δ / Θ / Vega", format!("{:+.0} / {}/day / {:+.0}", p.delta, inr(p.theta), p.vega), Color::White));
    let t = app.years_to_expiry();
    let em = app.spot * app.atm_iv().unwrap_or(0.13) * t.sqrt();
    lines.push(kv("expected move", format!("±{em:.0} pts to expiry (1 SD)"), Color::White));
    lines.push(Line::raw(""));
    let (score, why) = app.straddle_check();
    lines.push(h1(&format!(
        "STRADDLE CHECK {score}/3 · {}",
        match score {
            3 => "LONG STRADDLE has the odds",
            2 => "possible — small size",
            _ => "not now: buying decay",
        }
    )));
    for (t, ok) in why {
        lines.push(Line::from(Span::styled(format!(" {} {t}", if ok { "✓" } else { "✗" }), Style::new().fg(if ok { Color::Green } else { Color::Red }))));
    }
    lines.push(Line::raw(""));
    lines.push(Line::from(Span::styled(
        if which >= POSITIONS {
            " Your open positions as one payoff.".to_string()
        } else {
            format!(" Enter → review → y places it ({}): hedges first, sells only after they fill.", if app.trade.paper { "PAPER" } else { "LIVE" })
        },
        Style::new().fg(gold),
    )));
    lines.push(Line::from(Span::styled(" Long options lose Θ every day; short ones lose fast on a big move. Educational only.", Style::new().fg(Color::DarkGray))));
    f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), cols[1]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{kite, Level, Tick};

    fn app() -> App {
        let (expiry, contracts, _) = kite::demo_chain();
        let mut app = App::new("DEMO", expiry, contracts, 25_960.0);
        app.trade.paper = true;
        app.trade.guards.trading_on = true;
        let spot = 25_960.0;
        app.spot = spot;
        let cs: Vec<_> = app.rows.iter().flat_map(|r| [r.ce.clone(), r.pe.clone()]).flatten().collect();
        for c in cs {
            let dist = (c.strike - spot) * if c.is_call { 1.0 } else { -1.0 };
            let p = ((-dist).max(0.0) + 120.0 * (-dist.max(0.0) / 160.0).exp()).max(0.5);
            let lvl = |price: f64| [Level { price, qty: 50_000, orders: 10 }; 5];
            app.ticks.insert(c.token, Tick { token: c.token, ltp: p, bids: lvl(p - 0.05), asks: lvl(p + 0.05), ..Default::default() });
        }
        app
    }

    #[test]
    fn every_short_is_hedged_and_loss_is_capped() {
        let app = app();
        let expect_legs = [2, 2, 4, 4, 3, 2, 2];
        for which in 0..7u8 {
            let legs = app.strategy_legs(which);
            assert_eq!(legs.len(), expect_legs[which as usize], "{}", NAMES[which as usize]);
            for typ in [true, false] {
                let sold: i64 = legs.iter().filter(|l| l.c.is_call == typ && l.qty < 0).map(|l| -l.qty).sum();
                let bought: i64 = legs.iter().filter(|l| l.c.is_call == typ && l.qty > 0).map(|l| l.qty).sum();
                assert!(bought >= sold, "{}: {} sold {sold} vs bought {bought}", NAMES[which as usize], if typ { "calls" } else { "puts" });
            }
            let p = app.payoff(&legs).unwrap();
            assert!(p.max_loss.is_some_and(|l| l < 0.0), "{} max loss {:?}", NAMES[which as usize], p.max_loss);
        }
        // iron condor: sells 2 strikes out, hedges 4 beyond
        let ic = app.strategy_legs(3);
        let atm = app.rows[app.atm_index()].strike;
        let step = app.rows[1].strike - app.rows[0].strike;
        assert!(ic.iter().any(|l| l.qty < 0 && l.c.is_call && (l.c.strike - (atm + 2.0 * step)).abs() < 0.5));
        assert!(ic.iter().any(|l| l.qty > 0 && !l.c.is_call && (l.c.strike - (atm - 6.0 * step)).abs() < 0.5));
    }

    #[test]
    fn placing_sends_hedges_first_and_fills_on_paper() {
        let mut app = app();
        app.lots = 2;
        let reqs = app.strategy_orders(3);
        assert!(reqs[0].is_buy && reqs[1].is_buy && !reqs[2].is_buy && !reqs[3].is_buy);
        assert!(reqs.iter().filter(|r| !r.is_buy).all(|r| r.hedged));
        app.ask_place_strategy(3);
        assert!(matches!(app.trade.confirm, Some(crate::trade::Confirm::Strategy(..))));
        app.trade_key(ratatui::crossterm::event::KeyCode::Char('y'));
        let open: Vec<_> = app.trade.positions.iter().filter(|p| p.qty != 0).collect();
        assert_eq!(open.len(), 4, "{}", app.status);
        assert_eq!(open.iter().map(|p| p.qty).sum::<i64>(), 0, "2 lots bought + 2 lots sold on each side");
        // your positions now show the same capped payoff
        let p = app.payoff(&app.strategy_legs(POSITIONS)).unwrap();
        assert!(p.max_loss.is_some());
    }
}

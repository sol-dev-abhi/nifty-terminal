//! Desktop window (egui) over the same engine as the terminal.
//!
//!   nifty-terminal gui           live
//!   nifty-terminal gui demo      demo market, paper trading
//!   … add `sensex` to start on SENSEX; `G` in the terminal opens this window too.
//!
//! Nothing is re-implemented: the window owns the same `App` (data, signals, guards, paper
//! broker, Kite orders) and every button goes through the same code as the terminal keys —
//! the order ticket literally sends the ticket's keys (B / S / + / Tab / h / Enter / y).

use std::sync::mpsc;
use std::time::Duration;

use eframe::egui::{self, Color32, RichText};
use egui_plot::{Bar, BarChart, BoxElem, BoxPlot, BoxSpread, HLine, Line, Plot, PlotPoints};
use ratatui::crossterm::event::KeyCode;

use crate::{build_slot, idx, set_thread_index, App, Index, Slot, SrKind, LADDER_STEPS, NIFTY, SENSEX, TASK_IX};

const GREEN: Color32 = Color32::from_rgb(90, 200, 120);
const RED: Color32 = Color32::from_rgb(235, 95, 95);
const GOLD: Color32 = Color32::from_rgb(235, 190, 80);
const DIM: Color32 = Color32::from_rgb(140, 140, 150);
const CALL_TINT: Color32 = Color32::from_rgb(70, 30, 34);
const PUT_TINT: Color32 = Color32::from_rgb(24, 60, 36);

pub fn run(first: Slot, mode: String) -> anyhow::Result<()> {
    let handle = tokio::runtime::Handle::current();
    let title = format!("{} · {}", first.ix.name, if mode == "demo" { "DEMO (paper)" } else { "LIVE" });
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1680.0, 1000.0]).with_title(title),
        ..Default::default()
    };
    let (slot_tx, slot_rx) = mpsc::channel();
    let gui = Gui {
        slots: vec![first],
        active: 0,
        mode,
        handle,
        slot_tx,
        slot_rx,
        loading: false,
        level_text: String::new(),
        tab: Tab::Spot,
        show_signals: false,
    };
    tokio::task::block_in_place(|| eframe::run_native("nifty-terminal", options, Box::new(|_| Ok(Box::new(gui)))))
        .map_err(|e| anyhow::anyhow!("GUI: {e}"))
}

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Spot,
    Futures,
}

struct Gui {
    slots: Vec<Slot>,
    active: usize,
    mode: String,
    handle: tokio::runtime::Handle,
    slot_tx: mpsc::Sender<Result<Slot, String>>,
    slot_rx: mpsc::Receiver<Result<Slot, String>>,
    loading: bool,
    level_text: String,
    tab: Tab,
    show_signals: bool,
}

impl eframe::App for Gui {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        ctx.request_repaint_after(Duration::from_millis(150));
        if let Ok(r) = self.slot_rx.try_recv() {
            self.loading = false;
            match r {
                Ok(s) => {
                    self.slots.push(s);
                    self.active = self.slots.len() - 1;
                }
                Err(e) => self.slots[self.active].app.status = format!("couldn't load the other index: {e}"),
            }
        }
        // same as the terminal: drain every index's feed, then work on the visible one
        for s in self.slots.iter_mut() {
            set_thread_index(s.ix);
            while let Ok(ev) = s.rx.try_recv() {
                s.app.on_event(ev);
            }
        }
        let ix = self.slots[self.active].ix;
        set_thread_index(ix);
        let switch = {
            let app = &mut self.slots[self.active].app;
            app.ladder_centre();
            app.request_margin();
            header(ctx, app, ix, self.loading, &mut self.show_signals)
        };
        if switch {
            self.switch_index();
        }
        let app = &mut self.slots[self.active].app;
        positions_panel(ctx, app);
        egui::SidePanel::left("chain").default_width(560.0).resizable(true).show(ctx, |ui| chain(ui, app, &mut self.level_text));
        egui::SidePanel::right("ladder").default_width(420.0).resizable(true).show(ctx, |ui| ladder(ui, app));
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.tab, Tab::Spot, format!("{} chart", idx().name));
                ui.selectable_value(&mut self.tab, Tab::Futures, "Futures: candles + buy/sell volume");
            });
            match self.tab {
                Tab::Spot => spot_chart(ui, app),
                Tab::Futures => futures_chart(ui, app),
            }
        });
        signal_banner(ctx, app);
        signals_window(ctx, app, &mut self.show_signals);
        ticket_window(ctx, app);
        confirm_window(ctx, app);
        paths_window(ctx, app);
        advice_window(ctx, app);
    }
}

impl Gui {
    fn switch_index(&mut self) {
        let cur = self.slots[self.active].ix;
        if let Some(i) = self.slots.iter().position(|s| s.ix.name != cur.name) {
            self.active = i;
        } else if !self.loading {
            self.loading = true;
            let other: &'static Index = if cur.name == "NIFTY" { &SENSEX } else { &NIFTY };
            let (tx, mode) = (self.slot_tx.clone(), self.mode.clone());
            self.handle.spawn(TASK_IX.scope(other, async move {
                let _ = tx.send(build_slot(mode, true).await.map_err(|e| e.to_string()));
            }));
        }
    }
}

fn inr(x: f64) -> String {
    let n = x.abs().round() as i64;
    let d = n.to_string();
    let (head, tail) = if d.len() > 3 { d.split_at(d.len() - 3) } else { ("", d.as_str()) };
    let mut out = String::new();
    for (i, c) in head.chars().enumerate() {
        if i > 0 && (head.len() - i) % 2 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if !head.is_empty() {
        out.push(',');
    }
    format!("{}₹{out}{tail}", if x < 0.0 { "-" } else { "" })
}

fn short(x: f64) -> String {
    let a = x.abs();
    if a >= 1e7 {
        format!("{:.1}Cr", x / 1e7)
    } else if a >= 1e5 {
        format!("{:.1}L", x / 1e5)
    } else if a >= 1e3 {
        format!("{:.1}K", x / 1e3)
    } else {
        format!("{x:.0}")
    }
}

fn plain(line: ratatui::text::Line) -> String {
    line.spans.iter().map(|s| s.content.as_ref()).collect()
}

/// IST minutes since midnight, for chart x values.
fn ist_min(t: i64) -> f64 {
    ((t + 19_800).rem_euclid(86_400)) as f64 / 60.0
}

fn hhmm(x: f64) -> String {
    let m = x.round() as i64;
    format!("{:02}:{:02}", (m / 60).rem_euclid(24), m.rem_euclid(60))
}

// ───────────── header ─────────────

/// Returns true when the index switch was clicked.
fn header(ctx: &egui::Context, app: &mut App, ix: &Index, loading: bool, show_signals: &mut bool) -> bool {
    let mut switch = false;
    egui::TopBottomPanel::top("header").show(ctx, |ui| {
        let chg = app.spot - app.spot_close;
        let (cw, pw) = app.oi_walls();
        let pcr = app.pcr();
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{} {:.2}", ix.name, app.spot)).size(20.0).strong().color(if chg >= 0.0 { GREEN } else { RED }));
            ui.label(RichText::new(format!("{chg:+.2} ({:+.2}%)", chg / app.spot_close.max(1.0) * 100.0)).color(if chg >= 0.0 { GREEN } else { RED }));
            ui.separator();
            if ui.button(format!("strikes {} ↻", app.range_label())).on_hover_text("m: range for PCR / max pain / walls / ΔOI").clicked() {
                app.mp_range = (app.mp_range + 1) % crate::MP_RANGES.len();
            }
            ui.label(RichText::new(format!("PCR {pcr:.2}")).strong().color(if pcr >= 1.0 { GREEN } else { RED }));
            let mp = app.max_pain().map(|x| format!("{x:.0}")).unwrap_or("–".into());
            let all = match (app.max_pain(), app.max_pain_all()) {
                (Some(r), Some(g)) if (r - g).abs() > 0.5 && app.range_label() != "all" => format!(" (all {g:.0}, {:+.0})", g - r),
                _ => String::new(),
            };
            ui.label(RichText::new(format!("Max pain ◆ {mp}{all}")).color(GOLD));
            ui.label(RichText::new(format!("Call wall {}", cw.map(|x| format!("{x:.0}")).unwrap_or("–".into()))).color(RED));
            ui.label(RichText::new(format!("Put wall {}", pw.map(|x| format!("{x:.0}")).unwrap_or("–".into()))).color(GREEN));
            ui.separator();
            let iv = app.atm_iv().map(|v| format!("ATM IV {:.1}%", v * 100.0)).unwrap_or_default();
            let ivp = app.vix_ivp().map(|(p, r, _)| format!(" · IVP {p:.0} IVR {r:.0}")).unwrap_or_default();
            ui.label(format!("{iv}{ivp} · VIX {:.2}", app.vix));
        });
        ui.horizontal(|ui| {
            let (mode_txt, mode_col) = if app.mode == "LIVE" { ("LIVE", RED) } else { ("PAPER", GOLD) };
            ui.label(RichText::new(format!(" {mode_txt} ")).background_color(mode_col).color(Color32::BLACK).strong());
            let pnl = app.day_pnl();
            ui.label(RichText::new(format!("P&L {}", inr(pnl))).strong().color(if pnl >= 0.0 { GREEN } else { RED }));
            if let Some(f) = app.available_funds() {
                ui.label(format!("funds {}", inr(f)));
            }
            ui.separator();
            let other = if ix.name == "NIFTY" { "SENSEX" } else { "NIFTY" };
            if ui.button(if loading { format!("loading {other}…") } else { format!("⇄ {other}") }).clicked() {
                switch = true;
            }
            if ui.button("⚡ Signals").clicked() {
                *show_signals = !*show_signals;
            }
            if ui.button("🧭 Paths").clicked() {
                app.paths_popup = !app.paths_popup;
            }
            if ui.button("🙏 Advice").clicked() {
                app.advice_popup = if app.advice_popup.is_some() { None } else { Some(app.advice()) };
            }
            ui.separator();
            ui.label(RichText::new(&app.status).color(DIM));
        });
        if let Some(a) = &app.alert {
            ui.label(RichText::new(a).color(GOLD).strong());
        }
    });
    switch
}

// ───────────── chain ─────────────

fn chain(ui: &mut egui::Ui, app: &mut App, level_text: &mut String) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("Option chain · expiry {}", app.expiry)).strong());
        if ui.small_button("ATM").clicked() {
            app.sel = app.atm_index();
            app.chain_offset.set(None);
        }
    });
    // your levels
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(level_text).hint_text("e.g. 25900 or WH 25900").desired_width(130.0));
        if ui.button("+ support").clicked() {
            app.add_level(SrKind::Support, &level_text.to_uppercase());
            level_text.clear();
        }
        if ui.button("+ resistance").clicked() {
            app.add_level(SrKind::Resistance, &level_text.to_uppercase());
            level_text.clear();
        }
        if ui.button("− nearest").clicked() {
            app.remove_nearest_level();
        }
    });
    let lv: Vec<String> = app.levels.iter().map(|l| l.label()).collect();
    ui.label(RichText::new(if lv.is_empty() { "no levels yet".into() } else { lv.join("  ") }).color(DIM).small());
    ui.separator();

    let (cw, pw) = app.oi_walls();
    let mp = app.max_pain();
    let max_oi = app.ranged_rows().map(|r| app.oi(&r.ce).max(app.oi(&r.pe))).fold(0.0, f64::max).max(1.0);
    let atm = app.atm_index();
    let rows: Vec<(usize, f64, Option<crate::Contract>, Option<crate::Contract>)> =
        app.rows.iter().enumerate().map(|(i, r)| (i, r.strike, r.ce.clone(), r.pe.clone())).collect();
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        egui::Grid::new("chain").num_columns(7).spacing([10.0, 2.0]).striped(true).show(ui, |ui| {
            for h in ["CE OI", "CE ΔOI", "CE LTP", "STRIKE", "PE LTP", "PE ΔOI", "PE OI"] {
                ui.label(RichText::new(h).color(DIM).small());
            }
            ui.end_row();
            for (i, strike, ce, pe) in rows {
                let in_range = app.in_range(i);
                let dim = |c: Color32| if in_range { c } else { c.gamma_multiply(0.45) };
                let (cur_sel, cur_call) = (app.sel, app.sel_call);
                let selected = |call: bool| cur_sel == i && cur_call == call;
                // CE OI bar (right-aligned), tinted on the call wall
                let ce_oi = app.oi(&ce);
                oi_bar(ui, ce_oi, max_oi, true, Some(strike) == cw, dim(RED));
                let d = app.oi_change(&ce);
                ui.label(RichText::new(if d == 0.0 { String::new() } else { format!("{}{}", if d > 0.0 { "+" } else { "" }, short(d)) }).color(dim(if d >= 0.0 { RED } else { DIM })));
                let ltp = app.tick(&ce).map(|t| t.ltp).unwrap_or(0.0);
                if ui.selectable_label(selected(true), RichText::new(format!("{ltp:.2}")).color(dim(Color32::WHITE))).clicked() {
                    app.sel = i;
                    app.sel_call = true;
                }
                let mut s = format!("{strike:.0}");
                if Some(strike) == mp {
                    s.push_str(" ◆");
                }
                for l in app.levels.iter().filter(|l| (l.price - strike).abs() < 0.5) {
                    s.push_str(&format!(" {}", l.label().split(' ').next().unwrap_or("")));
                }
                ui.label(RichText::new(s).strong().color(if i == atm { GOLD } else { dim(Color32::LIGHT_GRAY) }));
                let ltp = app.tick(&pe).map(|t| t.ltp).unwrap_or(0.0);
                if ui.selectable_label(selected(false), RichText::new(format!("{ltp:.2}")).color(dim(Color32::WHITE))).clicked() {
                    app.sel = i;
                    app.sel_call = false;
                }
                let d = app.oi_change(&pe);
                ui.label(RichText::new(if d == 0.0 { String::new() } else { format!("{}{}", if d > 0.0 { "+" } else { "" }, short(d)) }).color(dim(if d >= 0.0 { GREEN } else { DIM })));
                oi_bar(ui, app.oi(&pe), max_oi, false, Some(strike) == pw, dim(GREEN));
                ui.end_row();
            }
        });
    });
}

fn oi_bar(ui: &mut egui::Ui, oi: f64, max: f64, right_align: bool, wall: bool, color: Color32) {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(110.0, 15.0), egui::Sense::hover());
    let p = ui.painter();
    if wall {
        p.rect_filled(rect, 2.0, if right_align { CALL_TINT } else { PUT_TINT });
    }
    let w = (oi / max).clamp(0.0, 1.0) as f32 * (rect.width() - 36.0);
    let bar = if right_align {
        egui::Rect::from_min_size(egui::pos2(rect.right() - w, rect.top() + 3.0), egui::vec2(w, rect.height() - 6.0))
    } else {
        egui::Rect::from_min_size(egui::pos2(rect.left(), rect.top() + 3.0), egui::vec2(w, rect.height() - 6.0))
    };
    p.rect_filled(bar, 1.0, color.gamma_multiply(0.8));
    let (pos, align) = if right_align {
        (egui::pos2(rect.left() + 1.0, rect.center().y), egui::Align2::LEFT_CENTER)
    } else {
        (egui::pos2(rect.right() - 1.0, rect.center().y), egui::Align2::RIGHT_CENTER)
    };
    p.text(pos, align, short(oi), egui::FontId::proportional(11.0), Color32::LIGHT_GRAY);
    if wall {
        resp.on_hover_text(if right_align { "call wall: most call OI = resistance" } else { "put wall: most put OI = support" });
    }
}

// ───────────── charts ─────────────

fn spot_chart(ui: &mut egui::Ui, app: &mut App) {
    ui.horizontal(|ui| {
        for (i, (name, _)) in crate::CHART_WINDOWS.iter().enumerate() {
            if ui.selectable_label(app.chart_window == i, *name).clicked() {
                app.chart_window = i;
            }
        }
        ui.label(RichText::new("green = support · red = resistance · gold = max pain · dashed = OI walls").color(DIM).small());
    });
    let pts: Vec<[f64; 2]> = app.chart_points().iter().map(|(t, p)| [ist_min(*t), *p]).collect();
    let (cw, pw) = app.oi_walls();
    let mp = app.max_pain();
    let levels: Vec<(f64, bool, String)> = app.levels.iter().map(|l| (l.price, l.kind == SrKind::Support, l.label())).collect();
    let (lo, hi) = pts.iter().fold((f64::MAX, f64::MIN), |(l, h), p| (l.min(p[1]), h.max(p[1])));
    Plot::new("spot")
        .x_axis_formatter(|m, _| hhmm(m.value))
        .label_formatter(|_, v| format!("{} · {:.2}", hhmm(v.x), v.y))
        .allow_scroll(false)
        .show(ui, |plot| {
            plot.line(Line::new(PlotPoints::from(pts)).color(Color32::from_rgb(120, 180, 255)).width(1.8).name(idx().name));
            // only lines near the visible price range, so the chart doesn't squash
            let near = |y: f64| y > lo - (hi - lo) * 0.6 - 30.0 && y < hi + (hi - lo) * 0.6 + 30.0;
            for (p, sup, name) in levels.into_iter().filter(|l| near(l.0)) {
                plot.hline(HLine::new(p).color(if sup { GREEN } else { RED }).width(1.2).name(name));
            }
            if let Some(m) = mp.filter(|m| near(*m)) {
                plot.hline(HLine::new(m).color(GOLD).width(1.0).name(format!("max pain {m:.0}")));
            }
            for (w, c, n) in [(cw, RED, "call wall"), (pw, GREEN, "put wall")] {
                if let Some(w) = w.filter(|w| near(*w)) {
                    plot.hline(HLine::new(w).color(c.gamma_multiply(0.6)).style(egui_plot::LineStyle::dashed_loose()).name(format!("{n} {w:.0}")));
                }
            }
        });
}

fn futures_chart(ui: &mut egui::Ui, app: &mut App) {
    ui.horizontal(|ui| {
        for (i, m) in crate::FUT_TFS.iter().enumerate() {
            if ui.selectable_label(app.fut_tf == i, format!("{m}m")).clicked() {
                app.fut_tf = i;
            }
        }
        ui.label(
            RichText::new("candles: green up / red down · volume: green = bought at the ask (aggressive buyers), red = sold at the bid, grey = history")
                .color(DIM)
                .small(),
        );
    });
    let bars = app.fut_candles();
    let mins = crate::FUT_TFS[app.fut_tf] as f64;
    let lot = app.fut.as_ref().map(|f| f.lot.max(1)).unwrap_or(1) as f64;
    let h = ui.available_height();
    let candles: Vec<BoxElem> = bars
        .iter()
        .map(|b| {
            let x = ist_min(b.t) + mins / 2.0;
            let up = b.c >= b.o;
            let (lo, hi) = (b.o.min(b.c), b.o.max(b.c));
            BoxElem::new(x, BoxSpread::new(b.l, lo, (lo + hi) / 2.0, hi.max(lo + 0.05), b.h))
                .box_width(mins * 0.7)
                .whisker_width(0.0)
                .fill(if up { GREEN } else { RED })
                .stroke(egui::Stroke::new(1.0, if up { GREEN } else { RED }))
        })
        .collect();
    let link = egui::Id::new("fut-x");
    Plot::new("fut")
        .height(h * 0.68)
        .x_axis_formatter(|m, _| hhmm(m.value))
        .link_axis(link, [true, false])
        .allow_scroll(false)
        .show(ui, |plot| plot.box_plot(BoxPlot::new(candles).name("future")));
    let mut sells = Vec::new();
    let mut buys = Vec::new();
    let mut hist = Vec::new();
    for b in &bars {
        let x = ist_min(b.t) + mins / 2.0;
        let (buy, sell) = (b.buy as f64 / lot, b.sell as f64 / lot);
        if buy + sell == 0.0 {
            hist.push(Bar::new(x, b.vol as f64 / lot).width(mins * 0.7).fill(DIM));
        } else {
            sells.push(Bar::new(x, sell).width(mins * 0.7).fill(RED));
            buys.push(Bar::new(x, buy).base_offset(sell).width(mins * 0.7).fill(GREEN));
        }
    }
    Plot::new("fut-vol")
        .height(ui.available_height())
        .x_axis_formatter(|m, _| hhmm(m.value))
        .link_axis(link, [true, false])
        .allow_scroll(false)
        .show(ui, |plot| {
            plot.bar_chart(BarChart::new(hist).name("history (no side)"));
            plot.bar_chart(BarChart::new(sells).name("sold at bid (lots)"));
            plot.bar_chart(BarChart::new(buys).name("bought at ask (lots)"));
        });
}

// ───────────── ladder ─────────────

fn ladder(ui: &mut egui::Ui, app: &mut App) {
    let Some(c) = app.selected().cloned() else { return };
    let step = LADDER_STEPS[app.ladder_step];
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("Ladder {}", c.symbol)).strong());
        if ui.small_button(format!("₹{step:.2}/row")).clicked() {
            app.ladder_step = (app.ladder_step + 1) % LADDER_STEPS.len();
            app.ladder_anchor = None;
        }
        if ui.small_button("centre").clicked() {
            app.ladder_anchor = None;
        }
    });
    ui.horizontal(|ui| {
        if ui.add(egui::Button::new(RichText::new("  BUY  ").strong().color(Color32::BLACK)).fill(GREEN)).clicked() {
            app.open_ticket(true);
        }
        if ui.add(egui::Button::new(RichText::new("  SELL (hedged)  ").strong().color(Color32::BLACK)).fill(RED)).clicked() {
            app.open_ticket(false);
        }
        ui.label(RichText::new("click a bid price = BUY limit there · ask price = SELL limit").color(DIM).small());
    });
    let Some((_, centre)) = app.ladder_anchor.filter(|a| a.0 == c.token) else {
        ui.label("waiting for prices…");
        return;
    };
    let t = app.ticks.get(&c.token).cloned().unwrap_or_default();
    let now = crate::now().timestamp();
    let idx_of = |p: f64| (p / step).round() as i64;
    #[derive(Default, Clone, Copy)]
    struct B {
        bid: u32,
        ask: u32,
        add_bid: u32,
        add_ask: u32,
        avg_bid: f64,
        avg_ask: f64,
        seen: i64,
        mark: Option<char>,
    }
    let mut buckets: std::collections::HashMap<i64, B> = Default::default();
    let hist = app.book_hist.get(&c.token);
    for (paise, cell) in app.ladder.get(&c.token).into_iter().flatten() {
        let b = buckets.entry(idx_of(*paise as f64 / 100.0)).or_default();
        let h = hist.and_then(|h| h.get(paise));
        let avg = h.map(|h| h.avg(now)).unwrap_or(0.0);
        if cell.is_bid {
            b.bid += cell.qty;
            b.add_bid += cell.added;
            b.avg_bid += avg;
        } else {
            b.ask += cell.qty;
            b.add_ask += cell.added;
            b.avg_ask += avg;
        }
        b.seen = b.seen.max(cell.seen);
        if let Some(h) = h {
            let m = if h.pulled_recently(now).is_some() {
                Some('✗')
            } else if h.held(now, cell.qty).is_some() && cell.qty > 0 {
                Some('✓')
            } else if h.since > 0 && now - h.since >= crate::book::OLD_WALL {
                Some('◷')
            } else {
                None
            };
            if m.is_some() && b.mark != Some('✗') {
                b.mark = m;
            }
        }
    }
    let half = 14i64;
    let top = idx_of(centre) + half;
    let shown: Vec<i64> = (0..2 * half).map(|i| top - i).collect();
    let max_q = shown.iter().filter_map(|i| buckets.get(i)).map(|b| b.bid.max(b.ask) as f64).fold(1.0, f64::max);
    let lot = c.lot.max(1);
    let (ltp_i, bid_i, ask_i) = (idx_of(t.ltp), idx_of(t.bids[0].price), idx_of(t.asks[0].price));
    let mut click: Option<(bool, f64)> = None;
    egui::Grid::new("ladder").num_columns(7).spacing([6.0, 1.0]).show(ui, |ui| {
        for h in ["+add", "bids", "", "price", "", "asks", "+add"] {
            ui.label(RichText::new(h).color(DIM).small());
        }
        ui.end_row();
        for i in shown {
            let price = i as f64 * step;
            let b = buckets.get(&i).copied().unwrap_or_default();
            let stale = now - b.seen > crate::LADDER_STALE_SECS;
            let col = |c: Color32| if stale { c.gamma_multiply(0.4) } else { c };
            let lots = |q: u32| if q > 0 { format!("{}", q / lot) } else { String::new() };
            ui.label(RichText::new(if b.add_bid > 0 { format!("+{}", b.add_bid / lot) } else { String::new() }).color(col(GOLD)).small());
            if ui.add(egui::Label::new(RichText::new(lots(b.bid)).color(col(GREEN))).sense(egui::Sense::click())).clicked() {
                click = Some((true, price));
            }
            depth_bar(ui, b.bid as f64, b.avg_bid, max_q, true, col(GREEN));
            let mut ptxt = RichText::new(format!("{price:.2}{}", b.mark.map(String::from).unwrap_or_default())).monospace();
            ptxt = if i == ltp_i {
                ptxt.background_color(GOLD).color(Color32::BLACK).strong()
            } else if i == bid_i {
                ptxt.color(GREEN).strong()
            } else if i == ask_i {
                ptxt.color(RED).strong()
            } else {
                ptxt.color(DIM)
            };
            let resp = ui.add(egui::Label::new(ptxt).sense(egui::Sense::click()));
            if resp.clicked() {
                click = Some((price <= t.ltp, price)); // below LTP → buy limit, above → sell limit
            }
            depth_bar(ui, b.ask as f64, b.avg_ask, max_q, false, col(RED));
            if ui.add(egui::Label::new(RichText::new(lots(b.ask)).color(col(RED))).sense(egui::Sense::click())).clicked() {
                click = Some((false, price));
            }
            ui.label(RichText::new(if b.add_ask > 0 { format!("+{}", b.add_ask / lot) } else { String::new() }).color(col(GOLD)).small());
            ui.end_row();
        }
    });
    if let Some((buy, price)) = click {
        app.open_ticket(buy);
        if let Some(tk) = app.trade.ticket.as_mut() {
            tk.price = format!("{price:.2}");
            tk.market = false;
        }
    }
    ui.separator();
    ui.label(RichText::new("█ now · ░ 10-min average · ◷ resting 3+ min · ✓ traded into and held · ✗ pulled").color(DIM).small());
    ui.label(RichText::new(plain(crate::ui::walls_line(app, &c, &t, now))).color(Color32::LIGHT_GRAY).small());
    ui.label(RichText::new(crate::ui::greeks_line(app, &c)).color(GOLD).small());
}

fn depth_bar(ui: &mut egui::Ui, q: f64, avg: f64, max: f64, right_align: bool, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(80.0, 13.0), egui::Sense::hover());
    let p = ui.painter();
    let w = |v: f64| (v / max).clamp(0.0, 1.0) as f32 * rect.width();
    let mk = |width: f32| {
        if right_align {
            egui::Rect::from_min_size(egui::pos2(rect.right() - width, rect.top() + 2.0), egui::vec2(width, rect.height() - 4.0))
        } else {
            egui::Rect::from_min_size(egui::pos2(rect.left(), rect.top() + 2.0), egui::vec2(width, rect.height() - 4.0))
        }
    };
    if avg > q {
        p.rect_filled(mk(w(avg)), 1.0, color.gamma_multiply(0.25));
    }
    p.rect_filled(mk(w(q)), 1.0, color);
}

// ───────────── positions ─────────────

fn positions_panel(ctx: &egui::Context, app: &mut App) {
    egui::TopBottomPanel::bottom("positions").resizable(true).default_height(170.0).show(ctx, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Positions ({})", app.trade.mode_label())).strong());
            let (d, th) = app.net_greeks();
            ui.label(RichText::new(format!("net Δ {d:+.0} · Θ {}/day", inr(th))).color(DIM));
            if ui.button("Exit ALL at market").clicked() {
                app.ask_exit_all();
            }
            if ui.button("Cancel all orders").clicked() {
                app.ask_cancel_all();
            }
        });
        let mut exit: Option<String> = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::Grid::new("pos").num_columns(6).striped(true).spacing([18.0, 3.0]).show(ui, |ui| {
                for h in ["symbol", "lots", "avg", "LTP", "P&L", ""] {
                    ui.label(RichText::new(h).color(DIM).small());
                }
                ui.end_row();
                for p in app.trade.positions.clone() {
                    let ltp = app.position_ltp(&p);
                    let pl = p.pnl(ltp);
                    let lots = p.qty / p.lot.max(1) as i64;
                    ui.label(&p.symbol);
                    ui.label(RichText::new(format!("{lots:+}")).color(if p.qty > 0 { GREEN } else if p.qty < 0 { RED } else { DIM }));
                    ui.label(format!("{:.2}", p.avg()));
                    ui.label(format!("{ltp:.2}"));
                    ui.label(RichText::new(inr(pl)).strong().color(if pl >= 0.0 { GREEN } else { RED }));
                    if p.qty != 0 && ui.small_button("Exit").clicked() {
                        exit = Some(p.symbol.clone());
                    }
                    ui.end_row();
                }
            });
            if app.trade.positions.is_empty() {
                ui.label(RichText::new("No positions. Click an LTP in the chain, then BUY / SELL (or click a ladder price).").color(DIM));
            }
        });
        if let Some(sym) = exit {
            select_symbol(app, &sym);
            app.ask_exit_selected();
        }
    });
}

fn select_symbol(app: &mut App, sym: &str) {
    for (i, r) in app.rows.iter().enumerate() {
        if r.ce.as_ref().is_some_and(|c| c.symbol == sym) {
            (app.sel, app.sel_call) = (i, true);
        }
        if r.pe.as_ref().is_some_and(|c| c.symbol == sym) {
            (app.sel, app.sel_call) = (i, false);
        }
    }
}

// ───────────── ticket & confirm (through the same keys as the terminal) ─────────────

fn ticket_window(ctx: &egui::Context, app: &mut App) {
    let Some(t) = app.trade.ticket.as_ref() else { return };
    let (is_buy, confirming, market, lots, hedged) = (t.is_buy, t.confirming, t.market, t.lots, t.hedged);
    let symbol = t.contract.symbol.clone();
    let mut key: Option<KeyCode> = None;
    let mut open = true;
    egui::Window::new(format!("Order ticket · {}", app.trade.mode_label()))
        .collapsible(false)
        .open(&mut open)
        .default_width(560.0)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.selectable_label(is_buy, RichText::new(" BUY ").color(GREEN).strong()).clicked() {
                    key = Some(KeyCode::Char('B'));
                }
                if ui.selectable_label(!is_buy, RichText::new(" SELL ").color(RED).strong()).clicked() {
                    key = Some(KeyCode::Char('S'));
                }
                ui.label(RichText::new(&symbol).strong());
            });
            ui.horizontal(|ui| {
                ui.label("Lots");
                for (txt, k) in [("−10", '['), ("−1", '-')] {
                    if ui.button(txt).clicked() {
                        key = Some(KeyCode::Char(k));
                    }
                }
                ui.label(RichText::new(format!("{lots}")).size(18.0).strong());
                for (txt, k) in [("+1", '+'), ("+10", ']')] {
                    if ui.button(txt).clicked() {
                        key = Some(KeyCode::Char(k));
                    }
                }
            });
            ui.horizontal(|ui| {
                if ui.selectable_label(!market, "LIMIT").clicked() && market {
                    key = Some(KeyCode::Tab);
                }
                if ui.selectable_label(market, "MARKET").clicked() && !market {
                    key = Some(KeyCode::Tab);
                }
                if !market {
                    if let Some(tk) = app.trade.ticket.as_mut() {
                        ui.label("price");
                        ui.add(egui::TextEdit::singleline(&mut tk.price).desired_width(80.0));
                    }
                }
                if let Some(tick) = app.ticks.get(&app.trade.ticket.as_ref().map(|t| t.contract.token).unwrap_or(0)) {
                    ui.label(RichText::new(format!("bid {:.2} / ask {:.2} · LTP {:.2}", tick.bids[0].price, tick.asks[0].price, tick.ltp)).color(DIM));
                }
            });
            if is_buy {
                let mut h = hedged;
                if ui.checkbox(&mut h, "hedge this buy (sell a further-OTM option: cheaper, capped profit)").changed() {
                    key = Some(KeyCode::Char('h'));
                }
            } else {
                ui.label(RichText::new("Sells are always hedged.").color(DIM));
            }
            if let Some(t) = app.trade.ticket.as_ref() {
                if t.hedged {
                    match app.hedge_plan(t) {
                        Some(h) => {
                            ui.separator();
                            ui.label(RichText::new(format!("HEDGE {} {} ≈ {:.2} · {}", if is_buy { "SELL" } else { "BUY" }, h.contract.symbol, h.hedge_prem, if is_buy { "after your buy fills" } else { "bought FIRST" })).strong());
                            ui.label(RichText::new(&h.why).color(DIM));
                            ui.label(format!("{:.0} wide · {} {:.2} · breakeven {:.0}", h.width, if is_buy { "debit" } else { "credit" }, h.net, h.breakeven));
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(format!("max profit {}", inr(h.max_profit))).color(GREEN).strong());
                                ui.label(RichText::new(format!("max loss {}", inr(h.max_loss))).color(RED).strong());
                                if let Some(p) = h.pop {
                                    ui.label(RichText::new(format!("≈ {:.0}% chance of profit (from Δ)", p * 100.0)).color(DIM));
                                }
                            });
                            if h.max_profit > 0.0 && h.max_loss / h.max_profit >= 5.0 {
                                ui.label(RichText::new(format!("⚠ one full loss = {:.0} full wins — decide your exit before entering", h.max_loss / h.max_profit)).color(GOLD));
                            }
                        }
                        None => {
                            ui.label(RichText::new("⚠ no hedge strike with a price yet — can't send").color(RED));
                        }
                    }
                }
                ui.separator();
                let (need, exact) = app.ticket_capital(t);
                let avail = app.available_funds();
                ui.label(format!(
                    "Capital needs {}{}{}",
                    if exact { "" } else { "≈ " },
                    inr(need),
                    avail.map(|a| format!(" · available {} · left {}", inr(a), inr(a - need))).unwrap_or_default()
                ));
                let check = app.ticket_reqs(t).iter().try_for_each(|r| app.check(r));
                match check {
                    Err(e) => {
                        ui.label(RichText::new(e).color(RED).strong());
                    }
                    Ok(()) if confirming => {
                        for (i, r) in app.ticket_reqs(t).iter().enumerate() {
                            ui.label(RichText::new(format!("CONFIRM {}: {}", i + 1, r.describe())).color(GOLD).strong());
                        }
                        let tag = if app.trade.paper { " PAPER — no real money " } else { " LIVE — REAL MONEY " };
                        ui.label(RichText::new(tag).background_color(if app.trade.paper { GOLD } else { RED }).color(Color32::BLACK).strong());
                        ui.horizontal(|ui| {
                            if ui.add(egui::Button::new(RichText::new("Send").strong()).fill(if is_buy { GREEN } else { RED })).clicked() {
                                key = Some(KeyCode::Char('y'));
                            }
                            if ui.button("Back").clicked() {
                                key = Some(KeyCode::Char('n'));
                            }
                        });
                    }
                    Ok(()) => {
                        if ui.button(RichText::new("Review order").strong()).clicked() {
                            key = Some(KeyCode::Enter);
                        }
                    }
                }
            }
        });
    if !open {
        key = Some(KeyCode::Esc);
    }
    if let Some(k) = key {
        app.trade_key(k);
    }
}

fn confirm_window(ctx: &egui::Context, app: &mut App) {
    let Some(c) = app.trade.confirm.as_ref() else { return };
    let lines: Vec<String> = match c {
        crate::trade::Confirm::CancelAll => vec!["Cancel ALL open orders?".into()],
        crate::trade::Confirm::CancelSymbol(sym, n) => vec![format!("Cancel the {n} open order(s) on {sym}? (a = all)")],
        crate::trade::Confirm::Exit(reqs) => {
            let mut v = vec![format!("Exit {} position(s) at MARKET (buy-backs first):", reqs.len())];
            v.extend(reqs.iter().map(|r| format!("• {}", r.describe())));
            v
        }
        crate::trade::Confirm::Strategy(name, reqs, _) => {
            let mut v = vec![format!("Place {name} at MARKET (hedges first):")];
            v.extend(reqs.iter().map(|r| format!("• {}", r.describe())));
            v
        }
    };
    let mut answer: Option<bool> = None;
    egui::Window::new("Are you sure?").collapsible(false).show(ctx, |ui| {
        for l in &lines {
            ui.label(l);
        }
        ui.label(RichText::new(if app.trade.paper { "PAPER" } else { "LIVE — REAL MONEY" }).color(if app.trade.paper { GOLD } else { RED }).strong());
        ui.horizontal(|ui| {
            if ui.button("Yes").clicked() {
                answer = Some(true);
            }
            if ui.button("No").clicked() {
                answer = Some(false);
            }
        });
    });
    if let Some(yes) = answer {
        app.trade_key(if yes { KeyCode::Char('y') } else { KeyCode::Esc });
    }
}

// ───────────── signals, paths, advice ─────────────

fn signal_banner(ctx: &egui::Context, app: &mut App) {
    let now = crate::now().timestamp_millis();
    let Some(s) = app.sig.flash(now).cloned() else { return };
    let col = if s.buy_call { GREEN } else { RED };
    let mut take = false;
    let mut hide = false;
    egui::Window::new(RichText::new(format!("⚡ {} · {}", s.side(), s.names())).color(col).strong())
        .anchor(egui::Align2::RIGHT_BOTTOM, [-20.0, -190.0])
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            ui.label(RichText::new(format!("score {}{}", s.score, if s.also.is_empty() { String::new() } else { format!(" · ×{} CONFLUENCE", s.also.len() + 1) })).strong());
            if let Some(c) = &s.contract {
                ui.label(format!("{} ≈ {:.2} · Δ {:.2}", c.symbol, s.premium, s.delta));
            }
            ui.label(format!("exit if {} {:.0} (≈ {:.2}) · target {:.0} (≈ {:.2})", crate::idx().name, s.invalid, s.premium_stop(), s.target, s.premium_target()));
            for r in s.reasons.iter().take(5) {
                ui.label(RichText::new(format!("• {r}")).color(DIM).small());
            }
            ui.horizontal(|ui| {
                take = ui.button("Open ticket").clicked();
                hide = ui.button("Hide").clicked();
            });
            ui.label(RichText::new("A suggestion, not an order. Educational only.").color(DIM).small());
        });
    if take {
        app.take_signal();
    }
    if hide {
        app.sig.dismissed = true;
    }
}

fn signals_window(ctx: &egui::Context, app: &mut App, open: &mut bool) {
    egui::Window::new("⚡ Signals").open(open).default_width(620.0).show(ctx, |ui| {
        for (i, st) in crate::signals::STRATEGIES.iter().enumerate() {
            let mut on = app.sig.enabled[i];
            if ui.checkbox(&mut on, RichText::new(st.name()).strong()).on_hover_text(st.about()).changed() {
                app.sig.toggle(i);
            }
        }
        ui.horizontal(|ui| {
            ui.label("min score");
            for v in crate::signals::MIN_SCORE_CHOICES {
                ui.selectable_value(&mut app.sig.min_score, v, if v == 0 { "off".into() } else { v.to_string() });
            }
            ui.label("  max / day");
            for v in crate::signals::CAP_CHOICES {
                ui.selectable_value(&mut app.sig.daily_cap, v, if v == 0 { "off".into() } else { v.to_string() });
            }
        });
        ui.label(RichText::new(format!("today: {} shown · {} filtered out · 3 min gap after each", app.sig.today.1, app.sig.filtered_today)).color(DIM));
        ui.separator();
        for s in app.sig.log.iter().take(8) {
            let t = chrono::DateTime::from_timestamp_millis(s.at).map(|d| d.with_timezone(&crate::home::Ist).format("%H:%M").to_string()).unwrap_or_default();
            ui.label(RichText::new(format!("{t} {} {} · score {}", s.side(), s.names(), s.score)).color(if s.buy_call { GREEN } else { RED }));
        }
        if app.sig.log.is_empty() {
            ui.label(RichText::new("No signals yet.").color(DIM));
        }
    });
}

fn paths_window(ctx: &egui::Context, app: &mut App) {
    if !app.paths_popup {
        return;
    }
    let mut open = true;
    let paths = app.paths();
    egui::Window::new("🧭 Possible paths").open(&mut open).default_width(760.0).show(ctx, |ui| {
        ui.label(RichText::new(format!("playbook: {} learned day(s) · counts from past days, not a forecast", app.playbook.days.len())).color(DIM));
        for (support, block) in paths.iter().rev() {
            ui.separator();
            for (i, l) in block.iter().enumerate() {
                let t = RichText::new(l);
                ui.label(match i {
                    0 => t.strong().color(if *support { GREEN } else { RED }),
                    2 => t.strong().color(GOLD),
                    _ => t,
                });
            }
        }
        if paths.is_empty() {
            ui.label("No support / resistance yet.");
        }
    });
    if !open {
        app.paths_popup = false;
    }
}

fn advice_window(ctx: &egui::Context, app: &mut App) {
    let Some(advice) = app.advice_popup.clone() else { return };
    let mut open = true;
    egui::Window::new(format!("🙏 {} · advice for today", crate::review::PERSONA)).open(&mut open).default_width(820.0).show(ctx, |ui| {
        ui.label(RichText::new("Calm, honest, on your side. Built from your last sessions + the live market.").italics().color(DIM));
        egui::ScrollArea::vertical().max_height(620.0).show(ui, |ui| {
            for (title, body) in &advice {
                ui.add_space(6.0);
                ui.label(RichText::new(title).strong().color(GOLD));
                for l in body.iter().filter(|l| !l.is_empty()) {
                    ui.label(l);
                }
            }
        });
        ui.separator();
        ui.label(RichText::new("After the session: nifty-terminal review, then learn. Educational only, not investment advice.").color(DIM).small());
    });
    if !open {
        app.advice_popup = None;
    }
}

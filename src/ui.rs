//! The screen. Drawn on a 1920x1080 canvas and scaled to fit.
use crate::{audio::*, pad, player::{self, Player}, tuning::{self, Settings}};
use eframe::egui::{self, Color32, FontFamily, FontId, Key, Painter, Pos2, Rect, Stroke, StrokeKind, vec2};
use std::{sync::{Arc, mpsc::{Receiver, Sender, channel}}, thread, time::{Duration, Instant}};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act { Left, Right, Up, Down, Louder, Quieter, Test, All, Toggle, Unit, Formats, Connected, Reset, Back }

const fn rgb(r: u8, g: u8, b: u8) -> Color32 { Color32::from_rgb(r, g, b) }
const BG: Color32 = rgb(14, 20, 27);
const PANEL: Color32 = rgb(23, 32, 42);
const LINE: Color32 = rgb(51, 69, 87);
const TEXT: Color32 = rgb(237, 242, 247);
const DIM: Color32 = rgb(148, 168, 189);
const HOT: Color32 = rgb(245, 143, 38);
const SEL: Color32 = rgb(89, 179, 255);
const GOOD: Color32 = rgb(92, 204, 133);

/// Slow work, done in order off the screen's thread.
enum Job { Look, Push(Settings, Output), On(Settings, Output), Turn(bool, Settings, Output), Format(String, Settings, bool) }
struct Seen { engine: Engine, out: Option<Output>, on: bool, formats: Vec<Format>, note: Option<String>, done: bool }

fn worker(jobs: Receiver<Job>, seen: Sender<Seen>, want: Option<String>, ctx: egui::Context) {
    let engine = Engine::detect();
    while let Ok(job) = jobs.recv() {
        let (mut note, look) = (None, matches!(job, Job::Look));
        match job {
            Job::Look => {}
            Job::Push(s, o) => note = s.push(&o, &engine).err(),
            Job::On(s, o) => note = s.turn_on(&o, &engine).err(),
            Job::Turn(on, s, o) => if on { note = s.turn_on(&o, &engine).err() } else { tuning::turn_off() },
            Job::Format(profile, s, was_on) => if let Some(o) = Output::find(want.as_deref()) {
                if was_on { tuning::turn_off(); }
                let done = ok(&["pactl", "set-card-profile", &o.device, &profile]);
                thread::sleep(Duration::from_millis(1200));
                note = Some(if done { "Output format changed." } else { "This format could not be used." }.into());
                if was_on && let Some(o) = Output::find(want.as_deref()) && let Err(e) = s.turn_on(&o, &engine) { note = Some(e); }
            },
        }
        let out = Output::find(want.as_deref());
        let on = out.as_ref().is_some_and(tuning::active);
        let formats = if want.is_some() { vec![] } else { out.as_ref().map_or(vec![], Output::formats) };
        if seen.send(Seen { engine: engine.clone(), out, on, formats, note, done: !look }).is_err() { return; }
        ctx.request_repaint();
    }
}

pub struct App {
    s: Settings, out: Option<Output>, engine: Engine, on: bool, formats: Vec<Format>,
    sel: usize, menu: Option<usize>, note: String, busy: bool, started: bool,
    push_at: Option<Instant>, look_at: Instant,
    player: Player, jobs: Sender<Job>, seen: Receiver<Seen>, acts: Receiver<Act>,
}

pub fn run_app(want: Option<String>, windowed: bool) -> Result<(), String> {
    let o = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("Speaker Tuner").with_app_id("speaker-tuner")
            .with_inner_size([1280.0, 720.0]).with_fullscreen(!windowed),
        ..Default::default()
    };
    eframe::run_native("speaker-tuner", o, Box::new(move |cc| Ok(Box::new(App::new(cc, want))))).map_err(|e| format!("Could not open a window: {e}"))
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, want: Option<String>) -> App {
        let mut f = egui::FontDefinitions::default();
        for (n, b) in [("noto", &include_bytes!("../assets/NotoSans-Regular.ttf")[..]), ("bold", &include_bytes!("../assets/NotoSans-Bold.ttf")[..])] {
            f.font_data.insert(n.into(), Arc::new(egui::FontData::from_static(b)));
            f.families.insert(FontFamily::Name(n.into()), vec![n.into()]);
        }
        cc.egui_ctx.set_fonts(f);
        let ((jobs, jrx), (stx, seen), (atx, acts)) = (channel(), channel(), channel());
        let c = cc.egui_ctx.clone();
        thread::spawn(move || worker(jrx, stx, want, c));
        let c = cc.egui_ctx.clone();
        pad::watch(move |a| { let _ = atx.send(a); c.request_repaint(); });
        let _ = jobs.send(Job::Look);
        let c = cc.egui_ctx.clone();
        App { s: Settings::load(), out: None, engine: Engine::Smart, on: false, formats: vec![], sel: 0, menu: None, note: String::new(),
              busy: false, started: false, push_at: None, look_at: Instant::now() + Duration::from_secs(3),
              player: Player::new(move || c.request_repaint()), jobs, seen, acts }
    }
    fn job(&mut self, j: Job) { self.busy = true; let _ = self.jobs.send(j); }

    fn act(&mut self, a: Act, ctx: &egui::Context) {
        if let Some(i) = self.menu {
            let n = self.formats.len().max(1);
            match a {
                Act::Up => self.menu = Some((i + n - 1) % n),
                Act::Down => self.menu = Some((i + 1) % n),
                Act::Test => {
                    self.menu = None;
                    if let Some(f) = self.formats.get(i).filter(|f| !f.current).cloned() {
                        self.player.stop();
                        self.note = "Changing the format…".into();
                        let (s, on) = (self.s.clone(), self.on);
                        self.job(Job::Format(f.profile, s, on));
                    }
                }
                Act::Back | Act::Formats => self.menu = None,
                _ => {}
            }
            return;
        }
        if a == Act::Back { ctx.send_viewport_cmd(egui::ViewportCommand::Close); return; }
        let Some(o) = self.out.clone() else { return };
        let c = o.chans[self.sel].clone();
        let n = o.chans.len();
        if !self.busy { self.note.clear(); }
        let step = if self.s.metric() { 0.05 } else { 0.3048 / 4.0 };
        let soon = Some(Instant::now() + Duration::from_millis(250));
        match a {
            Act::Left => self.sel = (self.sel + n - 1) % n,
            Act::Right => self.sel = (self.sel + 1) % n,
            Act::Up => { self.s.change(&o, &c, step, 0.0); self.push_at = soon }
            Act::Down => { self.s.change(&o, &c, -step, 0.0); self.push_at = soon }
            Act::Louder => { self.s.change(&o, &c, 0.0, 0.5); self.push_at = soon }
            Act::Quieter => { self.s.change(&o, &c, 0.0, -0.5); self.push_at = soon }
            Act::Reset => { self.s.reset(&o); self.push_at = soon; self.note = "Every speaker is back to default.".into() }
            Act::Connected => if self.s.flip_connected(&o, &c) { self.push_at = soon } else { self.note = "At least one speaker has to stay connected.".into() },
            Act::Unit => { self.s.unit = if self.s.metric() { "ft" } else { "m" }.into(); if let Err(e) = self.s.save() { self.note = format!("Could not save: {e}"); } }
            Act::Test => { self.play(&o, vec![c]); }
            Act::All => if self.player.now().is_some() { self.player.stop() } else { self.play(&o, o.chans.clone()) },
            Act::Toggle => if !self.busy {
                self.note = if self.on { "Turning tuning off…" } else { "Turning tuning on…" }.into();
                self.push_at = None;
                self.job(Job::Turn(!self.on, self.s.clone(), o));
            },
            Act::Formats => match self.formats.len() {
                0 => self.note = "This output has no other formats.".into(),
                _ => self.menu = Some(self.formats.iter().position(|f| f.current).unwrap_or(0)),
            },
            Act::Back => {}
        }
    }
    fn play(&self, o: &Output, c: Vec<String>) {
        let through = if self.on && self.engine == Engine::Separate { NODE } else { &o.name };
        self.player.play(o, through, c);
    }

    fn update(&mut self, ctx: &egui::Context) {
        while let Ok(x) = self.seen.try_recv() {
            let moved = self.started && (self.out.as_ref().map(|o| (&o.name, &o.raw)) != x.out.as_ref().map(|o| (&o.name, &o.raw)));
            if moved { self.sel = 0; self.menu = None; self.player.stop(); }
            (self.engine, self.out, self.on, self.formats, self.started) = (x.engine, x.out, x.on, x.formats, true);
            if x.done { self.busy = false; if let Some(n) = x.note { self.note = n } else if self.note.ends_with('…') { self.note.clear() } }
            // The same output can come back with more or fewer channels; the running filter must match it.
            if moved && self.on && let Some(o) = self.out.clone() { self.job(Job::On(self.s.clone(), o)); }
        }
        while let Ok(a) = self.acts.try_recv() { self.act(a, ctx); }
        let pressed: Vec<Act> = ctx.input(|i| i.events.iter().filter_map(|e| match e {
            egui::Event::Key { key, pressed: true, repeat, .. } => key_act(*key).filter(|a| !repeat || matches!(a, Act::Up | Act::Down | Act::Louder | Act::Quieter)),
            _ => None,
        }).collect());
        for a in pressed { self.act(a, ctx); }
        let now = Instant::now();
        if self.push_at.is_some_and(|t| now >= t) && let Some(o) = self.out.clone() { self.push_at = None; let _ = self.jobs.send(Job::Push(self.s.clone(), o)); }
        if now >= self.look_at { self.look_at = now + Duration::from_secs(3); if self.player.now().is_none() && !self.busy { let _ = self.jobs.send(Job::Look); } }
        let next = self.push_at.map_or(self.look_at, |t| t.min(self.look_at));
        ctx.request_repaint_after(next.saturating_duration_since(now) + Duration::from_millis(5));
    }
}

fn key_act(k: Key) -> Option<Act> {
    Some(match k {
        Key::ArrowLeft => Act::Left, Key::ArrowRight => Act::Right, Key::ArrowUp => Act::Up, Key::ArrowDown => Act::Down,
        Key::Enter => Act::Test, Key::Space => Act::All, Key::T => Act::Toggle, Key::U => Act::Unit, Key::F => Act::Formats,
        Key::N => Act::Connected, Key::R => Act::Reset, Key::Plus | Key::Equals => Act::Louder, Key::Minus => Act::Quieter,
        Key::Escape | Key::Q => Act::Back, _ => return None,
    })
}

struct Canvas<'a> { p: &'a Painter, o: Pos2, k: f32 }
impl Canvas<'_> {
    fn at(&self, x: f32, y: f32) -> Pos2 { self.o + vec2(x, y) * self.k }
    /// Text with its baseline at y. Returns its width.
    fn text(&self, x: f32, y: f32, s: &str, size: f32, col: Color32, bold: bool, align: f32, max: f32) -> f32 {
        let font = FontId::new(size * self.k, FontFamily::Name(if bold { "bold" } else { "noto" }.into()));
        let mut t = s.to_string();
        let mut g = self.p.layout_no_wrap(t.clone(), font.clone(), col);
        while g.size().x > max * self.k && t.chars().count() > 4 {
            let keep = t.chars().count() - 2;
            t = t.chars().take(keep).collect::<String>().trim_end_matches(['…', ' ']).to_string() + "…";
            g = self.p.layout_no_wrap(t.clone(), font.clone(), col);
        }
        let w = g.size().x;
        self.p.galley(self.at(x, y) - vec2(w * align, 1.069 * size * self.k), g, col);
        w / self.k
    }
    fn say(&self, x: f32, y: f32, s: &str, size: f32, col: Color32) { self.text(x, y, s, size, col, false, 0.0, 9e9); }
    fn rect(&self, x: f32, y: f32, w: f32, h: f32, fill: Color32, edge: Option<(Color32, f32)>) {
        let r = Rect::from_min_size(self.at(x, y), vec2(w, h) * self.k);
        self.p.rect_filled(r, 14.0 * self.k, fill);
        if let Some((c, lw)) = edge { self.p.rect_stroke(r, 14.0 * self.k, Stroke::new(lw * self.k, c), StrokeKind::Middle); }
    }
    fn line(&self, a: (f32, f32), b: (f32, f32), w: f32, c: Color32) { self.p.line_segment([self.at(a.0, a.1), self.at(b.0, b.1)], Stroke::new(w * self.k, c)); }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _f: &mut eframe::Frame) { self.update(ctx); }
    fn ui(&mut self, ui: &mut egui::Ui, _f: &mut eframe::Frame) {
        let r = ui.ctx().content_rect();
        let p = ui.ctx().layer_painter(egui::LayerId::background());
        p.rect_filled(r, 0.0, BG);
        let k = (r.width() / 1920.0).min(r.height() / 1080.0);
        let c = Canvas { p: &p, o: r.min + (r.size() - vec2(1920.0, 1080.0) * k) / 2.0, k };
        self.draw(&c);
    }
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        player::cleanup(&self.player);
        if self.push_at.is_some() && let Some(o) = &self.out && let Err(e) = self.s.push(o, &self.engine) { eprintln!("{e}"); }
    }
}

impl App {
    fn draw(&self, c: &Canvas) {
        c.text(60.0, 84.0, "Speaker Tuner", 46.0, TEXT, true, 0.0, 9e9);
        let Some(o) = &self.out else {
            c.say(60.0, 200.0, if self.started { "No sound output found." } else { "Looking for your speakers…" }, 34.0, TEXT);
            if let (true, Engine::Off(why)) = (self.started, &self.engine) { c.say(60.0, 250.0, why, 26.0, HOT); }
            return;
        };
        c.text(1860.0, 82.0, &o.layout(), 40.0, HOT, true, 1.0, 9e9);
        self.room(c, o);
        self.info(c, o);
        self.selected(c, o);
        let mut x = 60.0;
        let keys: &[(&str, &str)] = if self.menu.is_some() { &[("D-pad", "Choose"), ("A", "Use this format"), ("B", "Cancel")] } else {
            &[("A", "Test"), ("X", "Test all"), ("Y", "Tuning on/off"), ("D-pad", "Speaker / distance"), ("L1 R1", "Level"), ("L3", "Not connected"),
              ("Menu", "Format"), ("View", "m/ft"), ("R3", "Reset"), ("B", "Exit")] };
        for (key, what) in keys {
            x += c.text(x, 1030.0, key, 21.0, SEL, true, 0.0, 9e9) + 8.0;
            x += c.text(x, 1030.0, what, 21.0, DIM, false, 0.0, 9e9) + 26.0;
        }
        if let Some(i) = self.menu { self.formats(c, i); }
    }

    fn room(&self, c: &Canvas, o: &Output) {
        let (x, y, w, h) = (60.0, 120.0, 1080.0, 850.0);
        c.rect(x, y, w, h, PANEL, None);
        let (cx, cy) = (x + w / 2.0, y + h / 2.0 + 10.0);
        let far = o.chans.iter().map(|s| self.s.get(o, s).distance).fold(0.1, f64::max);
        let side = o.chans.iter().any(|s| s == "side-left");
        let now = self.player.now();
        let spots: Vec<(f32, f32)> = o.chans.iter().enumerate().map(|(i, s)| {
            let a = match s.as_str() { "rear-left" if side => -148.0, "rear-right" if side => 148.0, "front-left" => -40.0, "front-right" => 40.0,
                                       _ => spk(s).map_or(360.0 * i as f32 / o.chans.len() as f32, |k| k.angle) }.to_radians();
            let r = 330.0 * (0.42 + 0.58 * (self.s.get(o, s).distance / far) as f32);
            (cx + r * 1.28 * a.sin(), cy - r * a.cos())
        }).collect();
        for (i, (s, at)) in o.chans.iter().zip(&spots).enumerate() {
            let hot = now.as_ref() == Some(s);
            if self.s.get(o, s).connected || hot { c.line((cx, cy), *at, if hot { 5.0 } else { 2.5 }, if hot { HOT } else if i == self.sel { SEL } else { LINE }); }
        }
        c.p.circle_filled(c.at(cx, cy), 44.0 * c.k, TEXT);
        c.p.add(egui::Shape::convex_polygon(vec![c.at(cx - 14.0, cy - 40.0), c.at(cx, cy - 64.0), c.at(cx + 14.0, cy - 40.0)], TEXT, Stroke::NONE));
        c.text(cx, cy + 9.0, "You", 25.0, BG, true, 0.5, 9e9);
        for (i, (s, (px, py))) in o.chans.iter().zip(&spots).enumerate() {
            let (hot, me, sel) = (now.as_ref() == Some(s), self.s.get(o, s), i == self.sel);
            c.rect(px - 104.0, py - 40.0, 208.0, 80.0, if hot { HOT } else { BG }, Some((if sel { SEL } else { LINE }, if sel { 5.0 } else { 2.0 })));
            c.text(*px, py - 5.0, label(s), 24.0, if hot { BG } else if me.connected { TEXT } else { DIM }, true, 0.5, 196.0);
            let below = if me.connected { self.s.show(me.distance) } else { "Not connected".into() };
            c.text(*px, py + 25.0, &below, 22.0, if hot { BG } else { DIM }, false, 0.5, 196.0);
        }
        c.say(x + 26.0, y + h - 24.0, "Not to scale. The lit speaker should be the one you hear.", 21.0, DIM);
    }

    fn info(&self, c: &Canvas, o: &Output) {
        let (x, y, w) = (1170.0, 120.0, 690.0);
        c.rect(x, y, w, 440.0, PANEL, None);
        c.text(x + 28.0, y + 48.0, "What the computer is sending", 28.0, TEXT, true, 0.0, 9e9);
        let mut f = o.spec.split_whitespace();
        let bits: String = f.next().unwrap_or("").chars().skip_while(|c| !c.is_ascii_digit()).take_while(char::is_ascii_digit).collect();
        let khz = f.next_back().and_then(|r| r.trim_end_matches("Hz").parse::<f64>().ok()).unwrap_or(0.0) / 1000.0;
        let mut rows = vec![("Output", o.desc.clone()), ("Format", format!("{} channels, {khz} kHz, {bits}-bit", o.raw.len())),
                            ("Channel order", o.raw.iter().map(|s| pw(s)).collect::<Vec<_>>().join(" ")), ("Volume", o.volume.clone())];
        if let Some(h) = &o.hdmi {
            rows.push(("Connected to", if h.name.is_empty() { "unnamed".into() } else { h.name.clone() }));
            rows.push(("It accepts", format!("up to {} channels uncompressed", h.pcm)));
            rows.push(("Also accepts", if h.formats.is_empty() { "nothing else listed".into() } else { h.formats.join(", ") }));
        }
        for (i, (n, v)) in rows.iter().enumerate() {
            let yy = y + 104.0 + i as f32 * 49.0;
            c.say(x + 28.0, yy, n, 23.0, DIM);
            c.text(x + 220.0, yy, v, 23.0, TEXT, false, 0.0, w - 245.0);
        }
    }

    fn selected(&self, c: &Canvas, o: &Output) {
        let (x, y, w) = (1170.0, 580.0, 690.0);
        let s = &o.chans[self.sel];
        let me = self.s.get(o, s);
        c.rect(x, y, w, 390.0, PANEL, None);
        c.text(x + 28.0, y + 50.0, label(s), 32.0, SEL, true, 0.0, 9e9);
        if me.connected {
            for (i, (n, v)) in [("Distance", self.s.show(me.distance)), ("Delay", format!("{:.2} ms", self.s.delay(o, s) * 1000.0)), ("Level", format!("{:.1} dB", me.trim))].iter().enumerate() {
                let xx = x + 28.0 + i as f32 * 218.0;
                c.say(xx, y + 104.0, n, 23.0, DIM);
                c.text(xx, y + 150.0, v, 36.0, TEXT, true, 0.0, 9e9);
            }
        } else {
            c.say(x + 28.0, y + 104.0, "Not connected. While tuning is on, its sound", 25.0, TEXT);
            c.say(x + 28.0, y + 140.0, "plays from the nearest speakers instead.", 25.0, TEXT);
        }
        let (msg, col) = match &self.engine {
            Engine::Off(_) => ("Tuning isn't available here. The speaker test still works.", TEXT),
            _ if self.on => ("Tuning is ON", GOOD),
            _ => ("Tuning is OFF. Press Y to use these settings.", TEXT),
        };
        c.rect(x + 28.0, y + 186.0, w - 56.0, 62.0, BG, Some((if self.on { GOOD } else { LINE }, 2.0)));
        c.text(x + 48.0, y + 226.0, msg, 23.0, col, self.on, 0.0, w - 90.0);
        let lines: Vec<&str> = if !self.note.is_empty() { vec![&self.note] } else {
            match &self.engine {
                Engine::Off(why) => vec![why],
                Engine::Separate if self.on => vec!["Your sound now goes to an output called Speaker Tuner.", "If a game is silent or untuned, choose that output in it."],
                _ => vec!["Measure from your head to each speaker. Closer speakers wait,", "so every sound arrives together. If your receiver already has", "speaker distances set, use one or the other, not both."],
            }
        };
        for (i, l) in lines.iter().enumerate() { c.text(x + 28.0, y + 290.0 + i as f32 * 32.0, l, 21.0, if self.note.is_empty() { DIM } else { HOT }, false, 0.0, w - 50.0); }
    }

    fn formats(&self, c: &Canvas, at: usize) {
        let show = self.formats.len().min(10);
        let first = at.saturating_sub(show - 1);
        let h = 130.0 + show as f32 * 66.0;
        let (x, y, w) = (460.0, (1080.0 - h) / 2.0, 1000.0);
        c.p.rect_filled(Rect::from_min_size(c.at(-4000.0, -4000.0), vec2(12000.0, 12000.0) * c.k), 0.0, Color32::from_black_alpha(150));
        c.rect(x, y, w, h, PANEL, Some((SEL, 2.0)));
        c.text(x + 34.0, y + 62.0, "Output format", 32.0, TEXT, true, 0.0, 9e9);
        for (row, (i, f)) in self.formats.iter().enumerate().skip(first).take(show).enumerate() {
            let yy = y + 92.0 + row as f32 * 66.0;
            c.rect(x + 24.0, yy, w - 48.0, 58.0, BG, Some((if i == at { SEL } else { LINE }, if i == at { 4.0 } else { 1.0 })));
            c.text(x + 48.0, yy + 38.0, &f.name, 25.0, TEXT, i == at, 0.0, 640.0);
            let tag = if f.current { "In use" } else if f.loses_mic { "Turns the microphone off" } else { "" };
            c.text(x + w - 48.0, yy + 38.0, tag, 21.0, if f.current { GOOD } else { HOT }, false, 1.0, 9e9);
        }
    }
}

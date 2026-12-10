//! Widgets dibujados con Cairo (espejo de ui/widgets/*.py): carátula, ecualizador, gráficas y clima.
use crate::util::mono;
use gtk::cairo::{Context, LineCap, LinearGradient, Operator};
use gtk::gdk::prelude::GdkContextExt;
use gtk::gdk_pixbuf::{InterpType, Pixbuf};
use gtk::{glib, prelude::*, Align, DrawingArea};
use std::cell::{Cell, RefCell};
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};
use std::rc::Rc;

pub type Rgb = (f64, f64, f64);
pub const GREEN: Rgb = (0.19, 0.82, 0.35);

pub fn rrect(cr: &Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -FRAC_PI_2, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, FRAC_PI_2);
    cr.arc(x + r, y + h - r, r, FRAC_PI_2, PI);
    cr.arc(x + r, y + r, r, PI, 3.0 * FRAC_PI_2);
    cr.close_path();
}

fn size(w: &DrawingArea) -> (f64, f64) {
    (w.allocated_width() as f64, w.allocated_height() as f64)
}

fn area(px_w: i32, px_h: i32) -> DrawingArea {
    let a = DrawingArea::new();
    a.set_size_request(px_w, px_h);
    a.set_valign(Align::Center);
    a
}

/// Los errores de Cairo no tienen remedio dentro de un «draw».
fn on_draw(a: &DrawingArea, f: impl Fn(&DrawingArea, &Context) -> Result<(), gtk::cairo::Error> + 'static) {
    a.connect_draw(move |w, cr| {
        let _ = f(w, cr);
        glib::Propagation::Proceed
    });
}

// ── carátula ──
#[derive(Clone)]
pub struct Art {
    pub area: DrawingArea,
    px: i32,
    src: Rc<RefCell<Option<Pixbuf>>>,
    scaled: Rc<RefCell<Option<Pixbuf>>>,
}

impl Art {
    pub fn new(px: i32, radius: f64) -> Self {
        let a = Self { area: area(px, px), px, src: Rc::default(), scaled: Rc::default() };
        let scaled = a.scaled.clone();
        on_draw(&a.area, move |w, cr| {
            let s = px as f64;
            rrect(cr, 0.0, 0.0, s, s, radius);
            cr.clip();
            if let Some(pb) = &*scaled.borrow() {
                let sf = w.scale_factor() as f64;
                cr.scale(1.0 / sf, 1.0 / sf);
                cr.set_source_pixbuf(pb, 0.0, 0.0);
                return cr.paint();
            }
            cr.set_source_rgb(0.17, 0.17, 0.18);
            cr.paint()?;
            cr.set_source_rgb(0.55, 0.55, 0.58);
            cr.arc(s * 0.42, s * 0.66, s * 0.12, 0.0, TAU);
            cr.fill()?;
            cr.rectangle(s * 0.50, s * 0.26, s * 0.06, s * 0.42);
            cr.fill()?;
            cr.move_to(s * 0.56, s * 0.26);
            cr.curve_to(s * 0.66, s * 0.30, s * 0.72, s * 0.36, s * 0.66, s * 0.48);
            cr.curve_to(s * 0.66, s * 0.40, s * 0.62, s * 0.36, s * 0.56, s * 0.36);
            cr.close_path();
            cr.fill()
        });
        a
    }

    pub fn set_pixbuf(&self, pb: Option<&Pixbuf>) {
        if self.src.borrow().as_ref() == pb {
            return;
        }
        *self.src.borrow_mut() = pb.cloned();
        *self.scaled.borrow_mut() = pb.and_then(|p| {
            let (w, h, sf) = (p.width(), p.height(), self.area.scale_factor());
            let side = w.min(h);
            p.new_subpixbuf((w - side) / 2, (h - side) / 2, side, side)
                .scale_simple(self.px * sf, self.px * sf, InterpType::Bilinear)
        });
        self.area.queue_draw();
    }
}

fn to_hsv((r, g, b): Rgb) -> (f64, f64, f64) {
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    if d == 0.0 {
        return (0.0, 0.0, max);
    }
    let h = if max == r { ((g - b) / d).rem_euclid(6.0) } else if max == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 };
    (h / 6.0, d / max, max)
}

fn from_hsv(h: f64, s: f64, v: f64) -> Rgb {
    let f = |n: f64| {
        let k = (n + h * 6.0).rem_euclid(6.0);
        v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    (f(5.0), f(3.0), f(1.0))
}

/// Color llamativo de una carátula (barras y brillo), legible sobre negro.
pub fn vivid_color(pb: Option<&Pixbuf>, fallback: Rgb) -> Rgb {
    let Some(p) = pb.and_then(|p| p.scale_simple(12, 12, InterpType::Bilinear)) else { return fallback };
    let (bytes, n, stride) = (p.read_pixel_bytes(), p.n_channels() as usize, p.rowstride() as usize);
    let mut buckets = [[0.0f64; 4]; 13];
    for y in 0..12 {
        for x in 0..12 {
            let i = y * stride + x * n;
            let c = |k: usize| bytes[i + k] as f64 / 255.0;
            let (h, s, v) = to_hsv((c(0), c(1), c(2)));
            if v >= 0.15 {
                let w = s * v;
                let b = &mut buckets[(h * 12.0) as usize];
                for (acc, val) in b.iter_mut().zip([1.0, h, s, v]) {
                    *acc += val * w;
                }
            }
        }
    }
    let [w, h, s, v] = buckets.into_iter().reduce(|a, b| if b[0] > a[0] { b } else { a }).unwrap();
    if w <= 0.0 || s / w < 0.18 {
        return fallback;
    }
    from_hsv(h / w, (s / w).clamp(0.5, 0.85), (v / w).max(0.88))
}

// ── barras de audio ──
pub fn resample(levels: &[f64], n: usize) -> Vec<f64> {
    if levels.is_empty() {
        return vec![0.0; n];
    }
    let last = levels.len() - 1;
    (0..n).map(|j| {
        let p = j as f64 * last as f64 / (n.max(2) - 1) as f64;
        let i = (p as usize).min(last);
        let f = p - i as f64;
        levels[i] * (1.0 - f) + levels[(i + 1).min(last)] * f
    }).collect()
}

/// Ecualizador de la píldora (`Bars::pill`) o espectro grande del reproductor (`Bars::spectrum`).
#[derive(Clone)]
pub struct Bars {
    pub area: DrawingArea,
    pub color: Rc<Cell<Rgb>>,
    playing: Rc<Cell<bool>>,
    ticking: Rc<Cell<bool>>,
}

type Levels = fn() -> Option<Vec<f64>>;

impl Bars {
    fn new(area: DrawingArea) -> Self {
        let b = Self { area, color: Rc::new(Cell::new(GREEN)), playing: Rc::default(), ticking: Rc::default() };
        let c = b.clone();
        b.area.connect_map(move |_| c.start());
        b
    }

    pub fn pill(levels: Levels) -> Self {
        let b = Self::new(area(22, 16));
        let (color, playing, shown) = (b.color.clone(), b.playing.clone(), RefCell::new([0.0f64; 4]));
        on_draw(&b.area, move |_, cr| {
            let (w, h, gap) = (22.0, 16.0, 3.0);
            let (t, bw) = (mono(), (w - gap * 3.0) / 4.0);
            let (r, g, bl) = color.get();
            cr.set_source_rgb(r, g, bl);
            let real = if playing.get() { levels().filter(|l| !l.is_empty()).map(|l| resample(&l, 4)) } else { None };
            for i in 0..4 {
                let fi = i as f64;
                let hh = match &real {
                    Some(l) => {
                        let s = &mut shown.borrow_mut()[i];
                        *s += (l[i] - *s) * if l[i] > *s { 0.55 } else { 0.18 };
                        3.0 + (h - 3.0) * *s
                    }
                    None if playing.get() => {
                        let v = 0.5 + 0.5 * (t * (6.0 + fi * 1.7) + fi * 1.3).sin() * (t * (2.3 + fi * 0.9)).sin();
                        (h * (0.25 + 0.75 * v.abs())).max(3.0)
                    }
                    None => 3.0,
                };
                let (x, y, r) = (fi * (bw + gap), (h - hh) / 2.0, bw / 2.0);
                cr.new_sub_path();
                cr.arc(x + r, y + r, r, PI, 0.0);
                cr.arc(x + r, y + hh - r, r, 0.0, PI);
                cr.close_path();
                cr.fill()?;
            }
            Ok(())
        });
        b
    }

    pub fn spectrum(h: i32, levels: Levels) -> Self {
        let a = DrawingArea::new();
        a.set_hexpand(true);
        a.set_size_request(-1, h);
        let b = Self::new(a);
        let (color, playing, shown) = (b.color.clone(), b.playing.clone(), RefCell::new(Vec::<f64>::new()));
        on_draw(&b.area, move |wd, cr| {
            const BW: f64 = 4.0;
            const GAP: f64 = 3.0;
            let (w, h) = size(wd);
            let side = (((w / 2.0 + GAP) / (BW + GAP)) as usize).max(2);
            let mut sh = shown.borrow_mut();
            sh.resize(side, 0.0);
            let t = mono();
            let real = if playing.get() { levels().filter(|l| !l.is_empty()).map(|l| resample(&l, side)) } else { None };
            let ((r, g, bl), cx, cy) = (color.get(), w / 2.0, h / 2.0);
            for (j, s) in sh.iter_mut().enumerate() {
                let fj = j as f64;
                let tgt = match &real {
                    Some(l) => l[j] * (0.82 + 0.18 * (t * (5.0 + fj * 0.7) + fj * 1.9).sin()),
                    None if playing.get() => 0.25 + 0.2 * (t * (3.0 + fj * 0.4) + fj).sin(),
                    None => 0.0,
                };
                *s += (tgt - *s) * if tgt > *s { 0.5 } else { 0.15 };
                let hh = 3.0 + (h - 3.0) * s.min(1.0);
                let a = 1.0 - 0.55 * fj / (side - 1) as f64;
                for sgn in [1.0, -1.0] {
                    let x = cx + sgn * (GAP / 2.0 + fj * (BW + GAP)) - if sgn > 0.0 { 0.0 } else { BW };
                    if x < 0.0 || x + BW > w {
                        continue;
                    }
                    let y0 = cy - hh / 2.0;
                    let gr = LinearGradient::new(0.0, y0, 0.0, y0 + hh);
                    gr.add_color_stop_rgba(0.0, (r + 0.25).min(1.0), (g + 0.25).min(1.0), (bl + 0.25).min(1.0), a);
                    gr.add_color_stop_rgba(0.5, r, g, bl, a);
                    gr.add_color_stop_rgba(1.0, r * 0.6, g * 0.6, bl * 0.6, a * 0.8);
                    cr.set_source(&gr)?;
                    let rad = BW / 2.0;
                    cr.new_sub_path();
                    cr.arc(x + rad, y0 + rad, rad, PI, 0.0);
                    cr.arc(x + rad, y0 + hh - rad, rad, 0.0, PI);
                    cr.close_path();
                    cr.fill()?;
                }
            }
            Ok(())
        });
        b
    }

    /// El tic solo vive mientras suena y se ve.
    fn start(&self) {
        if !self.playing.get() || !self.area.is_mapped() || self.ticking.replace(true) {
            return;
        }
        let me = self.clone();
        self.area.add_tick_callback(move |a, _| {
            if me.playing.get() && a.is_mapped() {
                a.queue_draw();
                return glib::ControlFlow::Continue;
            }
            me.ticking.set(false);
            glib::ControlFlow::Break
        });
    }

    pub fn set_playing(&self, on: bool) {
        if self.playing.replace(on) != on {
            self.start();
            self.area.queue_draw();
        }
    }
}

// ── puntos de privacidad: cámara, micrófono, novedades ──
pub struct Dots {
    pub area: DrawingArea,
    st: Rc<Cell<[bool; 3]>>,
}

impl Dots {
    pub fn new() -> Self {
        let d = Self { area: area(1, 8), st: Rc::default() };
        d.area.set_halign(Align::Center);
        let st = d.st.clone();
        on_draw(&d.area, move |a, cr| {
            let (w, h) = size(a);
            let n = st.get().iter().filter(|b| **b).count() as f64;
            let mut x = (w - (n * 8.0 + (n - 1.0).max(0.0) * 4.0)) / 2.0;
            for (on, (r, g, b)) in st.get().into_iter().zip([GREEN, (1.0, 0.62, 0.04), (0.04, 0.52, 1.0)]) {
                if on {
                    cr.set_source_rgb(r, g, b);
                    cr.arc(x + 4.0, h / 2.0, 4.0, 0.0, TAU);
                    cr.fill()?;
                    x += 12.0;
                }
            }
            Ok(())
        });
        d
    }

    /// Devuelve cuántos puntos se ven.
    pub fn set(&self, st: [bool; 3]) -> i32 {
        let n = st.iter().filter(|b| **b).count() as i32;
        if self.st.replace(st) != st {
            self.area.set_size_request((n * 12 - 4).max(1), 8);
            self.area.queue_draw();
        }
        n
    }
}

/// Barra de rango mín–máx de un día, relativa al rango de la semana.
pub fn temp_bar(lo: f64, hi: f64, wlo: f64, whi: f64) -> DrawingArea {
    let a = area(80, 6);
    on_draw(&a, move |w, cr| {
        let (w, h) = size(w);
        let span = (whi - wlo).max(1e-6);
        let bar = |x0: f64, x1: f64| {
            let r = h / 2.0;
            cr.new_sub_path();
            cr.arc(x0 + r, r, r, FRAC_PI_2, 3.0 * FRAC_PI_2);
            cr.arc((x0 + r).max(x1 - r), r, r, -FRAC_PI_2, FRAC_PI_2);
            cr.close_path();
        };
        bar(0.0, w);
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.14);
        cr.fill()?;
        let (x0, x1) = ((lo - wlo) / span * w, (hi - wlo) / span * w);
        let g = LinearGradient::new(0.0, 0.0, w, 0.0);
        g.add_color_stop_rgb(0.0, 0.39, 0.82, 1.0);
        g.add_color_stop_rgb(0.55, 0.19, 0.82, 0.35);
        g.add_color_stop_rgb(1.0, 1.0, 0.62, 0.04);
        bar(x0, x1.max(x0 + h));
        cr.set_source(&g)?;
        cr.fill()
    });
    a
}

/// Línea con relleno de una serie de valores.
pub struct Spark {
    pub area: DrawingArea,
    data: Rc<RefCell<Vec<f64>>>,
}

impl Spark {
    pub fn new((r, g, b): Rgb, h: i32) -> Self {
        let s = Self { area: DrawingArea::new(), data: Rc::default() };
        s.area.set_size_request(-1, h);
        let d = s.data.clone();
        on_draw(&s.area, move |a, cr| {
            let (v, (w, h)) = (d.borrow(), size(a));
            if v.len() < 2 {
                return Ok(());
            }
            let line = || v.iter().enumerate().for_each(|(i, x)| cr.line_to(i as f64 * w / (v.len() - 1) as f64, h - 1.0 - x * (h - 2.0)));
            cr.move_to(0.0, h);
            line();
            cr.line_to(w, h);
            cr.close_path();
            cr.set_source_rgba(r, g, b, 0.22);
            cr.fill()?;
            line();
            cr.set_source_rgb(r, g, b);
            cr.set_line_width(1.6);
            cr.stroke()
        });
        s
    }

    pub fn set<'a>(&self, values: impl Iterator<Item = &'a f64>, lo: f64, hi: f64) {
        *self.data.borrow_mut() = values.map(|v| (v.clamp(lo, hi) - lo) / (hi - lo).max(1e-6)).collect();
        self.area.queue_draw();
    }
}

// ── iconos del clima ──
const SUN: Rgb = (1.0, 0.84, 0.04);
const MOON: Rgb = (0.93, 0.93, 0.95);
const WHITE: Rgb = (0.95, 0.95, 0.97);
const GREY: Rgb = (0.64, 0.64, 0.68);
const DARK: Rgb = (0.42, 0.42, 0.46);

#[derive(Clone)]
pub struct WeatherIcon {
    pub area: DrawingArea,
    kind: Rc<RefCell<String>>,
}

impl WeatherIcon {
    pub fn new(px: i32, animated: bool) -> Self {
        let w = Self { area: area(px, px), kind: Rc::new(RefCell::new("cloudy".into())) };
        w.area.set_halign(Align::Center);
        let k = w.kind.clone();
        on_draw(&w.area, move |a, cr| {
            let (w, h) = size(a);
            let s = w.min(h);
            cr.translate((w - s) / 2.0, (h - s) / 2.0);
            cr.scale(s, s);
            draw_weather(cr, &k.borrow(), animated.then(mono))
        });
        if animated {
            let ticking = Rc::new(Cell::new(false));
            w.area.connect_map(move |a| {
                if !ticking.replace(true) {
                    let t = ticking.clone();
                    a.add_tick_callback(move |a, _| {
                        a.queue_draw();
                        t.set(a.is_mapped());
                        if a.is_mapped() { glib::ControlFlow::Continue } else { glib::ControlFlow::Break }
                    });
                }
            });
        }
        w
    }

    pub fn set_kind(&self, kind: &str) {
        if *self.kind.borrow() != kind {
            *self.kind.borrow_mut() = kind.into();
            self.area.queue_draw();
        }
    }
}

fn rgb(cr: &Context, (r, g, b): Rgb) {
    cr.set_source_rgb(r, g, b);
}

fn sun(cr: &Context, cx: f64, cy: f64, r: f64, t: f64) -> Result<(), gtk::cairo::Error> {
    rgb(cr, SUN);
    cr.arc(cx, cy, r, 0.0, TAU);
    cr.fill()?;
    cr.set_line_width(r * 0.28);
    cr.set_line_cap(LineCap::Round);
    for i in 0..8 {
        let a = i as f64 * FRAC_PI_4 + t * 0.4;
        cr.move_to(cx + a.cos() * r * 1.45, cy + a.sin() * r * 1.45);
        cr.line_to(cx + a.cos() * r * 1.85, cy + a.sin() * r * 1.85);
    }
    cr.stroke()
}

fn moon(cr: &Context, cx: f64, cy: f64, r: f64) -> Result<(), gtk::cairo::Error> {
    cr.push_group();
    rgb(cr, MOON);
    cr.arc(cx, cy, r, 0.0, TAU);
    cr.fill()?;
    cr.set_operator(Operator::Clear);
    cr.arc(cx + r * 0.55, cy - r * 0.35, r * 0.82, 0.0, TAU);
    cr.fill()?;
    cr.pop_group_to_source()?;
    cr.paint()
}

fn cloud(cr: &Context, dx: f64, dy: f64, k: f64, color: Rgb) -> Result<(), gtk::cairo::Error> {
    cr.save()?;
    cr.translate(dx, dy);
    cr.scale(k, k);
    rgb(cr, color);
    for (x, y, r) in [(0.32, 0.56, 0.16), (0.52, 0.45, 0.22), (0.72, 0.57, 0.15)] {
        cr.arc(x, y, r, 0.0, TAU);
        cr.fill()?;
    }
    let (r, x0, x1, y0, y1) = (0.08, 0.16, 0.87, 0.52, 0.72);
    cr.new_sub_path();
    cr.arc(x1 - r, y1 - r, r, 0.0, FRAC_PI_2);
    cr.arc(x0 + r, y1 - r, r, FRAC_PI_2, PI);
    cr.line_to(x0, y0);
    cr.line_to(x1, y0);
    cr.close_path();
    cr.fill()?;
    cr.restore()
}

/// `time` = None: icono quieto.
fn draw_weather(cr: &Context, kind: &str, time: Option<f64>) -> Result<(), gtk::cairo::Error> {
    let t = time.unwrap_or(0.0);
    let drops = |n: usize, len: f64| {
        cr.set_source_rgb(0.39, 0.82, 1.0);
        cr.set_line_width(0.055);
        cr.set_line_cap(LineCap::Round);
        for i in 0..n {
            let x = 0.3 + i as f64 * (0.42 / (n - 1) as f64);
            let ph = time.map_or(0.35 + 0.3 * (i % 2) as f64, |t| (t * 1.6 + i as f64 * 0.37) % 1.0);
            let y = 0.66 + ph * 0.22;
            cr.move_to(x, y);
            cr.line_to(x - len * 0.35, y + len);
        }
        cr.stroke()
    };
    match kind {
        "clear" => sun(cr, 0.5, 0.5, 0.2, t),
        "clear-night" => {
            moon(cr, 0.48, 0.52, 0.27)?;
            rgb(cr, MOON);
            for (x, y, r) in [(0.8, 0.22, 0.03), (0.86, 0.5, 0.02)] {
                cr.arc(x, y, r * (1.0 + 0.4 * (t * 2.0 + x * 9.0).sin()), 0.0, TAU);
                cr.fill()?;
            }
            Ok(())
        }
        "partly" | "partly-night" => {
            if kind == "partly" {
                sun(cr, 0.36, 0.34, 0.15, t)?;
            } else {
                moon(cr, 0.36, 0.34, 0.19)?;
            }
            cloud(cr, 0.12, 0.14, 0.86, WHITE)
        }
        "fog" => {
            cloud(cr, 0.0, -0.1, 0.9, GREY)?;
            rgb(cr, WHITE);
            cr.set_line_width(0.06);
            cr.set_line_cap(LineCap::Round);
            for (i, y) in [(0.0, 0.7), (1.0, 0.82)] {
                let off = (t * 1.2 + i).sin() * 0.04;
                cr.move_to(0.2 + off + i * 0.08, y);
                cr.line_to(0.8 + off - i * 0.04, y);
            }
            cr.stroke()
        }
        "drizzle" => {
            cloud(cr, 0.0, -0.14, 0.95, WHITE)?;
            drops(3, 0.08)
        }
        "rain" => {
            cloud(cr, 0.0, -0.14, 0.95, GREY)?;
            drops(4, 0.13)
        }
        "heavy-rain" => {
            cloud(cr, 0.0, -0.14, 0.95, DARK)?;
            drops(5, 0.17)
        }
        "storm" => {
            cloud(cr, 0.0, -0.16, 0.95, DARK)?;
            drops(2, 0.12)?;
            let flash = if time.is_none() || t % 2.4 > 0.25 { 1.0 } else { 0.35 };
            cr.set_source_rgba(SUN.0, SUN.1, SUN.2, flash);
            for (x, y) in [(0.55, 0.5), (0.4, 0.72), (0.52, 0.72), (0.44, 0.94), (0.66, 0.66), (0.54, 0.66), (0.62, 0.5)] {
                cr.line_to(x, y);
            }
            cr.close_path();
            cr.fill()
        }
        "snow" => {
            cloud(cr, 0.0, -0.14, 0.95, WHITE)?;
            for (i, x) in [0.32, 0.5, 0.68].into_iter().enumerate() {
                let fi = i as f64;
                let ph = time.map_or(0.3 + 0.35 * (i % 2) as f64, |t| (t * 0.6 + fi * 0.33) % 1.0);
                cr.arc(x + (t * 2.0 + fi).sin() * 0.02, 0.72 + ph * 0.2, 0.045, 0.0, TAU);
                cr.fill()?;
            }
            Ok(())
        }
        _ => {
            cloud(cr, -0.06, -0.05, 0.78, GREY)?;
            cloud(cr, 0.06, 0.04, 0.92, WHITE)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colores_y_niveles() {
        for c in [(1.0, 0.0, 0.0), (0.2, 0.7, 0.4), (0.1, 0.1, 0.9)] {
            let (h, s, v) = to_hsv(c);
            let (r, g, b) = from_hsv(h, s, v);
            assert!((r - c.0).abs() + (g - c.1).abs() + (b - c.2).abs() < 1e-9, "{c:?}");
        }
        assert_eq!(resample(&[0.0, 1.0], 3), [0.0, 0.5, 1.0]);
        assert_eq!(resample(&[], 2), [0.0, 0.0]);
        assert_eq!(resample(&[0.3], 1), [0.3]);
    }
}

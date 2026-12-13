//! La ventana de la isla: forma, animación, arrastre, píldora compacta, tarjetas y páginas.
use crate::core::{core, Event, Kind, Live};
use crate::pages::{self, Page, PageName};
use crate::services::{audio, downloads::fmt_size, media::Volume};
use crate::ui::bubbles::{activities, rects, ring, slots, Act};
use crate::ui::dock::{dock_xy, drop_position, layer_layout, nearest_edge, vertical};
use crate::ui::draw::{rrect, vivid_color, Art, Bars, Dots, Rgb, WeatherIcon, GREEN};
use crate::ui::pill::{pick_pill, PillState};
use crate::ui::style::*;
use crate::ui::w::*;
use crate::util::{fmt_secs, hm, mono, pct, wall};
use gtk::cairo::{Context, LinearGradient, Operator};
use gtk::glib::{ControlFlow, Propagation, SourceId};
use gtk::{gdk, glib, pango, prelude::*, Align, IconSize, Label, LevelBar, Orientation, Stack};
use gtk_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, OnceCell, RefCell};
use std::time::Duration;

const BLUE: Rgb = (0.35, 0.45, 0.95);

#[derive(Clone, Copy)]
struct Drag {
    start: (f64, f64),
    moving: bool,
    off: (f64, f64),
    center: (f64, f64),
}

struct Bubble {
    w: Stack,
    img: gtk::Image,
    art: Art,
    count: Label,
}

pub struct Win {
    pub gtk: gtk::Window,
    pub monitor: gdk::Monitor,
    pub hover: Cell<bool>,
    pub page: Cell<PageName>,
    pub art_color: Cell<Rgb>,
    pub clocks: RefCell<Vec<Label>>,
    pages: OnceCell<Vec<Page>>,
    closed: Cell<bool>,
    view: Cell<&'static str>,
    pending: Cell<Option<&'static str>>,
    hover_src: RefCell<Option<SourceId>>,
    // animación
    cur: Cell<[f64; 2]>,
    target: Cell<[i32; 2]>,
    vel: Cell<[f64; 2]>,
    poff: Cell<[f64; 2]>,
    pvel: Cell<[f64; 2]>,
    anim: Cell<bool>,
    // arrastre y colocación
    vertical: Cell<bool>,
    drag: Cell<Option<Drag>>,
    polling: Cell<bool>,
    drag_end: Cell<f64>,
    tap_t: Cell<f64>,
    last_xy: Cell<(i32, i32)>,
    applied: Cell<(i32, i32)>,
    layout: Cell<Option<[Option<i32>; 4]>>,
    x11_geo: Cell<(i32, i32, i32, i32)>,
    nav_t: Cell<f64>,
    inside: Cell<bool>,
    card_hold: Cell<bool>,
    acts: RefCell<Vec<Act>>,
    shown: RefCell<Vec<&'static str>>,
    bubbles: RefCell<Vec<Act>>,
    bub_ext: Cell<i32>,
    /// espacio alrededor para la sombra de las tarjetas (izq, arr, der, abj)
    pad: Cell<[i32; 4]>,
    card_rgb: Cell<Rgb>,
    art_seen: RefCell<Option<gtk::gdk_pixbuf::Pixbuf>>,
    glow: Cell<f64>,
    glow_drawn: Cell<f64>,
    glow_on: Cell<bool>,
    glow_tick: Cell<bool>,
    /// índice para rotar entre agentes con consumo de tokens
    tok_rot_idx: Cell<usize>,
    // widgets
    gdrag: gtk::GestureDrag,
    stack: Stack,
    outer: gtk::Box,
    bub_box: gtk::Box,
    bub: Vec<Bubble>,
    c_box: gtk::Box,
    c_time: Label,
    c_left: Stack,
    c_icon: gtk::Image,
    c_art: Art,
    c_center: Stack,
    c_label: Label,
    c_level: LevelBar,
    c_right: Stack,
    c_rlabel: Label,
    c_eq: Bars,
    c_dots: Dots,
    c_wicon: WeatherIcon,
    /// progreso de tokens en la píldora minimizada (entre la hora y el clima)
    c_tok: gtk::Box,
    c_tok_bar: LevelBar,
    c_tok_lb: Label,
    k_left: Stack,
    k_icon: gtk::Image,
    k_art: Art,
    k_app: Label,
    k_title: Label,
    k_body: Label,
    k_hint: Label,
    a_sub: Label,
}

/// Lo que se ve en la píldora cerrada.
struct Compact<'a> {
    /// "", "icon" o "art"
    left: &'a str,
    icon: &'a str,
    accent: Option<&'a str>,
    text: &'a str,
    level: Option<f64>,
    /// "", "label" o "eq"
    right: &'a str,
    right_text: &'a str,
    right_accent: Option<&'a str>,
    xalign: f32,
    text_accent: Option<&'a str>,
    weather: Option<&'a str>,
    clock: bool,
    /// muestra el progreso de tokens del agente activo (píldora minimizada)
    tokens: bool,
}

impl Default for Compact<'_> {
    fn default() -> Self {
        Self { left: "icon", icon: "", accent: None, text: "", level: None, right: "", right_text: "", right_accent: None,
               xalign: 0.0, text_accent: None, weather: None, clock: true, tokens: false }
    }
}

pub fn level_bar() -> LevelBar {
    let l = LevelBar::for_interval(0.0, 1.0);
    l.set_valign(Align::Center);
    for off in ["low", "high", "full"] {
        l.remove_offset_value(Some(off));
    }
    l
}

fn card_color(ev: &Event) -> Rgb {
    if ev.pixbuf.is_some() {
        return vivid_color(ev.pixbuf.as_ref(), BLUE);
    }
    if ev.accent.is_some() {
        return ring(ev.accent);
    }
    let app = ev.app.to_lowercase();
    const COLORS: [(&str, Rgb); 11] = [
        ("teams", (0.38, 0.39, 0.85)), ("outlook", (0.06, 0.47, 0.85)), ("correo", (0.06, 0.47, 0.85)), ("github", (0.62, 0.66, 0.78)),
        ("pomodoro", (1.0, 0.27, 0.23)), ("grabación", (1.0, 0.27, 0.23)), ("fallido", (1.0, 0.27, 0.23)),
        ("recordatorio", (0.04, 0.52, 1.0)), ("descarga", (0.04, 0.52, 1.0)), ("medio", (1.0, 0.62, 0.04)), ("captura", (0.6, 0.62, 0.7)),
    ];
    COLORS.iter().find(|(k, _)| app.contains(k)).map_or(BLUE, |c| c.1)
}

/// «14:05» (o «3:58 pm») → («14», «05»), para apilarla en la píldora vertical.
fn split_hm(t: &str) -> Option<(&str, &str)> {
    let t = t.strip_suffix(" am").or_else(|| t.strip_suffix(" pm")).unwrap_or(t);
    let (a, b) = t.split_once(':')?;
    let digits = |s: &str| s.bytes().all(|c| c.is_ascii_digit());
    ((1..=2).contains(&a.len()) && b.len() == 2 && digits(a) && digits(b)).then_some((a, b))
}

fn fmt_tok(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.0}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

fn provider_label(p: &str) -> &str {
    match p {
        "claude" => "Claude",
        "opencode" => "OpenCode",
        "codex" => "Codex",
        "vscode" => "VS Code",
        other => other,
    }
}

impl Win {
    pub fn create(monitor: &gdk::Monitor) -> &'static Win {
        let c = core();
        let win = gtk::Window::new(gtk::WindowType::Toplevel);
        win.set_title("Isla dinámica");
        c.app.add_window(&win);
        win.set_decorated(false);
        win.set_app_paintable(true);
        if let Some(v) = WidgetExt::screen(&win).and_then(|s| s.rgba_visual()) {
            win.set_visual(Some(&v));
        }
        if c.layer {
            win.init_layer_shell();
            win.set_namespace("isla-dinamica");
            win.set_monitor(monitor);
            win.set_layer(Layer::Overlay);
            win.set_exclusive_zone(-1); // ignora la zona reservada por los paneles: queda encima
            win.set_keyboard_mode(KeyboardMode::OnDemand);
        } else {
            win.set_type_hint(gdk::WindowTypeHint::Dock);
            win.set_keep_above(true);
            win.stick();
            win.set_skip_taskbar_hint(true);
            win.set_skip_pager_hint(true);
            win.set_accept_focus(true);
            win.set_resizable(false);
        }

        // ── píldora compacta ──
        let c_box = hbox(9);
        c_box.margins(14, 0, 14, 0);
        let c_time = fixed("", "c-time", 0.0);
        c_time.set_no_show_all(true);
        c_box.add_(&c_time);
        let (c_left, c_icon, c_art) = (Stack::new(), gtk::Image::new(), Art::new(22, 6.0));
        c_left.add_named(&c_icon, "icon");
        c_left.add_named(&c_art.area, "art");
        c_box.add_(&c_left);
        let (c_center, c_label, c_level) = (Stack::new(), label("", "c-text"), level_bar());
        c_center.set_hexpand(true);
        c_center.add_named(&c_label, "label");
        c_center.add_named(&c_level, "level");
        c_box.fill(&c_center);
        let (c_right, c_rlabel, c_eq) = (Stack::new(), fixed("", "c-text", 1.0), Bars::pill(audio::levels));
        c_right.add_named(&c_rlabel, "label");
        c_right.add_named(&c_eq.area, "eq");
        // Progreso de tokens: se coloca antes que el clima (a su izquierda).
        let c_tok = hbox(5);
        let c_tok_bar = level_bar();
        c_tok_bar.set_size_request(34, -1);
        c_tok_bar.set_halign(Align::Center);
        c_tok_bar.style_context().add_class("tokbar");
        let c_tok_lb = fixed("", "time-small", 0.0);
        c_tok.add_(&c_tok_bar);
        c_tok.add_(&c_tok_lb);
        c_tok.show_all();
        c_tok.set_no_show_all(true);
        c_tok.set_visible(false);

        let c_dots = Dots::new();
        c_dots.area.set_no_show_all(true);
        c_box.end(&c_dots.area);
        c_box.end(&c_right);
        let c_wicon = WeatherIcon::new(18, false);
        c_wicon.area.set_no_show_all(true);
        c_box.end(&c_wicon.area);
        c_box.end(&c_tok); // queda a la izquierda del clima, entre la hora y él

        // ── tarjeta de aviso ──
        let card = hbox(12);
        card.margins(14, 12, 18, 12);
        let (k_left, k_icon, k_art) = (Stack::new(), gtk::Image::new(), Art::new(42, 10.0));
        k_icon.set_pixel_size(30);
        k_left.set_valign(Align::Center);
        k_left.add_named(&k_icon, "icon");
        k_left.add_named(&k_art.area, "art");
        card.add_(&k_left);
        let txt = vbox(1);
        txt.set_valign(Align::Center);
        let (k_app, k_title) = (label("", "dim small"), label("", "subtitle"));
        let (k_body, k_hint) = (multi("", "artist", 2), label("Clic para abrir", "time-small"));
        k_hint.set_no_show_all(true);
        for l in [&k_app, &k_title, &k_body, &k_hint] {
            txt.add_(l);
        }
        card.fill(&txt);
        let close = button("close", &icon_px("window-close-symbolic", 12), "Cerrar", move || {
            *core().event.borrow_mut() = None;
            for w in core().wins() {
                w.card_hold.set(false);
            }
            core().refresh();
        });
        close.set_valign(Align::Start);
        card.end(&close);

        // ── alarma ──
        let alert = hbox(12);
        alert.margins(18, 0, 14, 0);
        let bell = icon_sized("alarm-symbolic", IconSize::LargeToolbar);
        set_accent(&bell, Some("orange"));
        alert.add_(&bell);
        let atxt = vbox(0);
        atxt.set_valign(Align::Center);
        atxt.add_(&label("¡Tiempo cumplido!", "title"));
        let a_sub = label("", "artist");
        atxt.add_(&a_sub);
        alert.fill(&atxt);
        let ok = text_button("chip", "OK", || core().dismiss_alert());
        ok.set_valign(Align::Center);
        alert.end(&ok);

        // ── contenedores ──
        let stack = Stack::new();
        stack.set_hhomogeneous(false);
        stack.set_vhomogeneous(false);
        stack.set_transition_type(gtk::StackTransitionType::Crossfade);
        stack.set_transition_duration(150);
        stack.set_size_request(130, H);
        stack.add_named(&c_box, "compact");
        stack.add_named(&card, "card");
        stack.add_named(&alert, "alert");
        let outer = hbox(0);
        outer.add_(&stack);
        let bub_box = hbox(BUB_GAP);
        bub_box.set_no_show_all(true);
        let bub: Vec<Bubble> = (0..=BUB_MAX).map(|_| {
            let b = Bubble { w: Stack::new(), img: gtk::Image::new(), art: Art::new(20, 10.0), count: fixed("", "bub-count", 0.5) };
            b.w.set_size_request(H, H);
            b.art.area.set_halign(Align::Center);
            b.w.add_named(&b.img, "icon");
            b.w.add_named(&b.art.area, "art");
            b.w.add_named(&b.count, "count");
            b.img.show();
            b.art.area.show();
            b.count.show();
            b.w.set_no_show_all(true);
            bub_box.add_(&b.w);
            b
        }).collect();
        outer.add_(&bub_box);
        let ev = gtk::EventBox::new();
        ev.set_visible_window(false);
        ev.add(&outer);
        win.add(&ev);

        let gdrag = gtk::GestureDrag::new(&win);
        let w: &'static Win = Box::leak(Box::new(Win { // shortcut: una ventana por monitor conectado, no se libera al desconectarlo
            gtk: win, monitor: monitor.clone(), hover: Cell::default(), page: Cell::new("home"), art_color: Cell::new(GREEN),
            clocks: RefCell::default(), pages: OnceCell::new(), closed: Cell::default(), view: Cell::new(""), pending: Cell::default(),
            hover_src: RefCell::default(), cur: Cell::new([130.0, H as f64]), target: Cell::new([130, H]), vel: Cell::default(),
            poff: Cell::default(), pvel: Cell::default(), anim: Cell::default(), vertical: Cell::default(), drag: Cell::default(),
            polling: Cell::default(), drag_end: Cell::default(), tap_t: Cell::default(), last_xy: Cell::default(), applied: Cell::default(),
            layout: Cell::default(), x11_geo: Cell::default(), nav_t: Cell::default(), inside: Cell::default(), card_hold: Cell::default(),
            acts: RefCell::default(), shown: RefCell::default(), bubbles: RefCell::default(), bub_ext: Cell::default(), pad: Cell::default(),
            card_rgb: Cell::new(BLUE), art_seen: RefCell::default(), glow: Cell::default(), glow_drawn: Cell::default(),
            glow_on: Cell::default(), glow_tick: Cell::default(), tok_rot_idx: Cell::default(), gdrag, stack, outer, bub_box, bub, c_box, c_time, c_left, c_icon, c_art,
            c_center, c_label, c_level, c_right, c_rlabel, c_eq, c_dots, c_wicon, c_tok, c_tok_bar, c_tok_lb,
            k_left, k_icon, k_art, k_app, k_title, k_body, k_hint, a_sub,
        }));
        w.connect(&ev);
        let pages = pages::build(w);
        for p in &pages {
            w.stack.add_named(&p.root, p.name);
        }
        let _ = w.pages.set(pages);
        w.set_vertical(vertical(c.dock.get().0));
        w.place();
        w.gtk.show_all();
        w.refresh();

        // Iniciar rotación de tokens cada 5 segundos (solo si hay múltiples agentes)
        crate::util::every(5000, || {
            for w in core().wins() {
                w.rotate_tokens_pill();
            }
        });

        w
    }

    fn connect(&'static self, ev: &gtk::EventBox) {
        use gdk::EventMask as M;
        ev.add_events(M::SCROLL_MASK | M::BUTTON_RELEASE_MASK | M::BUTTON_PRESS_MASK | M::BUTTON1_MOTION_MASK);
        ev.connect_scroll_event(|_, e| {
            let up = match e.direction() {
                gdk::ScrollDirection::Up => true,
                gdk::ScrollDirection::Down => false,
                _ => return Propagation::Proceed,
            };
            if !["compact", "card"].contains(&self.view.get()) {
                return Propagation::Proceed;
            }
            Volume::step(up);
            Propagation::Stop
        });
        ev.connect_button_release_event(|_, e| self.on_click(e));
        // gesto en fase de captura: ve el clic antes que cualquier hijo y lo reclama al empezar a mover
        self.gdrag.set_button(1);
        self.gdrag.set_propagation_phase(gtk::PropagationPhase::Capture);
        self.gdrag.connect_drag_begin(|_, _, _| {
            let (x, y, _) = self.pointer();
            self.drag.set(Some(Drag { start: (x, y), moving: false, off: (0.0, 0.0), center: (0.0, 0.0) }));
            // los hijos con ventana propia se tragan el movimiento: se consulta el ratón mientras siga pulsado
            if !self.polling.replace(true) {
                glib::timeout_add_local(Duration::from_millis(12), || self.drag_poll());
            }
        });
        self.gdrag.connect_drag_end(|_, dx, dy| {
            let d = self.drag.take();
            if d.is_some_and(|d| d.moving) {
                self.drop();
            } else if dx.hypot(dy) < DRAG_MIN && mono() - self.drag_end.get() >= 0.3 {
                self.tap();
            }
        });
        self.gtk.add_events(M::ENTER_NOTIFY_MASK | M::LEAVE_NOTIFY_MASK | M::BUTTON_PRESS_MASK);
        self.gtk.connect_enter_notify_event(|_, e| {
            if e.detail() != gdk::NotifyType::Inferior {
                self.on_enter();
            }
            Propagation::Proceed
        });
        self.gtk.connect_leave_notify_event(|_, e| {
            if e.detail() != gdk::NotifyType::Inferior {
                self.on_leave();
            }
            Propagation::Proceed
        });
        self.gtk.connect_button_press_event(|w, _| {
            if !core().layer {
                if let Some(g) = w.window() {
                    g.focus(gdk::ffi::GDK_CURRENT_TIME as u32); // en X11 una ventana DOCK no recibe el teclado sin pedirlo
                }
            }
            Propagation::Proceed
        });
        for (i, b) in self.bub.iter().enumerate() {
            b.w.connect_button_release_event(move |_, e| self.bubble_clicked(i, e));
        }
        self.gtk.connect_draw(|_, cr| {
            let _ = self.paint(cr);
            Propagation::Proceed
        });
        self.gtk.connect_realize(|w| {
            if let Some(c) = w.frame_clock() {
                c.connect_after_paint(|_| self.applied.set(self.last_xy.get()));
            }
        });
    }

    pub fn close(&self) {
        self.closed.set(true);
        if let Some(s) = self.hover_src.take() {
            s.remove();
        }
        unsafe { self.gtk.destroy() };
    }

    fn pages(&self) -> &[Page] {
        self.pages.get().map_or(&[], |p| p)
    }

    // ── páginas ──
    pub fn go(&'static self, page: PageName) {
        self.page.set(page);
        self.nav_t.set(mono());
        self.opened(page);
        self.refresh();
    }

    fn opened(&self, page: PageName) {
        if let Some(f) = self.pages().iter().find(|p| p.name == page).and_then(|p| p.open.as_ref()) {
            f();
        }
    }

    pub fn collapse_then(&'static self, f: impl FnOnce()) {
        self.set_hover(false, None);
        f();
    }

    // ── animación tipo resorte ──
    fn kick(&'static self) {
        if !self.anim.replace(true) {
            glib::timeout_add_local(Duration::from_millis(16), || {
                let go = !self.closed.get() && self.anim_step();
                self.anim.set(go);
                if go { ControlFlow::Continue } else { ControlFlow::Break }
            });
        }
    }

    fn anim_step(&self) -> bool {
        let (mut cur, mut vel, mut poff, mut pvel) = (self.cur.get(), self.vel.get(), self.poff.get(), self.pvel.get());
        let target = self.target.get().map(f64::from);
        let mut moving = false;
        for i in 0..2 {
            let d = target[i] - cur[i];
            vel[i] = vel[i] * 0.66 + d * 0.15;
            cur[i] += vel[i];
            pvel[i] = pvel[i] * 0.66 - poff[i] * 0.15;
            poff[i] += pvel[i];
            moving |= [d, vel[i], poff[i], pvel[i]].iter().any(|v| v.abs() > 0.5);
        }
        if !moving {
            (cur, vel, poff, pvel) = (target, [0.0; 2], [0.0; 2], [0.0; 2]);
        }
        self.cur.set(cur);
        self.vel.set(vel);
        self.poff.set(poff);
        self.pvel.set(pvel);
        if !moving || (cur[0] >= target[0] * 0.8 && cur[1] >= target[1] * 0.8) {
            if let Some(p) = self.pending.take() {
                self.stack.set_visible_child_name(p);
            }
        }
        let (w, h) = self.size();
        let ext = self.bub_ext.get();
        if self.vertical.get() {
            self.stack.set_size_request(w, (h - ext).max(1));
        } else {
            self.stack.set_size_request((w - ext).max(1), h);
        }
        let p = self.pad.get();
        self.gtk.resize(w + p[0] + p[2], h + p[1] + p[3]);
        self.place();
        self.gtk.queue_draw();
        moving
    }

    fn size(&self) -> (i32, i32) {
        let [w, h] = self.cur.get();
        ((w.round() as i32).max(1), (h.round() as i32).max(1))
    }

    /// `size` sin las burbujas; las añade aquí según lo que no cabe en la píldora.
    fn show(&'static self, name: &'static str, size: (i32, i32)) {
        let c = core();
        let mut size = size;
        let vert = self.vertical.get();
        if name == "compact" {
            let n = {
                let p = c.audio.privacy.borrow();
                self.c_dots.set([!p.0.is_empty(), !p.1.is_empty(), false])
            };
            self.c_dots.area.set_visible(n > 0);
            if vert {
                let nat = self.c_box.preferred_height_for_width(H).1;
                let low = if self.c_center.visible_child_name().as_deref() == Some("level") { 150 } else { 84 };
                size = (H, (nat + 4).min(300).max(low));
            } else if n > 0 {
                size.0 += n * 12 + 6;
            }
        }
        self.set_pad(name == "card");
        let bub = if name == "compact" { slots(&self.acts.borrow(), &self.shown.borrow(), BUB_MAX, c.feature("bub_more")) } else { vec![] };
        let ext = bub.len() as i32 * (H + BUB_GAP);
        if *self.bubbles.borrow() != bub || bub.iter().any(|b| b.art) {
            self.set_bubbles(bub);
        }
        if vert {
            size.1 += ext;
        } else {
            size.0 += ext;
        }
        let view = self.view.get();
        if name != view {
            let cur = self.cur.get();
            let grow = size.1 as f64 > cur[1] + 4.0 || size.0 as f64 > cur[0] + 40.0;
            if grow && !view.is_empty() {
                self.pending.set(Some(name));
            } else {
                self.pending.set(None);
                self.stack.set_visible_child_name(name);
            }
            self.view.set(name);
        }
        if [size.0, size.1] != self.target.get() {
            self.target.set([size.0, size.1]);
            self.kick();
        }
    }

    // ── colocación y arrastre ──
    fn mon_size(&self) -> (f64, f64) {
        let g = self.monitor.geometry();
        (g.width() as f64, g.height() as f64)
    }

    /// Ratón relativo a la ventana (en Wayland no hay coordenadas globales) y si el botón 1 sigue pulsado.
    fn pointer(&self) -> (f64, f64, bool) {
        let dev = WidgetExt::display(&self.gtk).default_seat().and_then(|s| s.pointer());
        match (self.gtk.window(), dev) {
            (Some(w), Some(d)) => {
                let (_, x, y, m) = w.device_position(&d);
                (x as f64, y as f64, m.contains(gdk::ModifierType::BUTTON1_MASK))
            }
            _ => (-1.0, -1.0, false),
        }
    }

    fn target_xy(&self) -> (f64, f64) {
        let (edge, pos) = core().dock.get();
        let [w, h] = self.cur.get();
        dock_xy(edge, pos, (w.round().max(1.0), h.round().max(1.0)), self.mon_size(), self.drag.get().filter(|d| d.moving).map(|d| d.center))
    }

    fn place(&self) {
        let (x, y) = self.target_xy();
        let (w, h) = self.size();
        let (mw, mh) = self.mon_size();
        let (mw, mh) = (mw as i32, mh as i32);
        let ([pl, pt, pr, pb], poff) = (self.pad.get(), self.poff.get());
        let (w, h) = (w + pl + pr, h + pt + pb);
        let x = ((x + poff[0]).round() as i32 - pl).min(mw - w).max(0);
        let y = ((y + poff[1]).round() as i32 - pt).min(mh - h).max(0);
        self.last_xy.set((x, y));
        if !self.gtk.is_realized() {
            self.applied.set((x, y));
        }
        if core().layer {
            let moving = self.drag.get().is_some_and(|d| d.moving);
            let l = layer_layout((!moving).then_some(core().dock.get().0), x, y, w, h, mw, mh);
            if self.layout.replace(Some(l)) != Some(l) {
                for (e, m) in [Edge::Top, Edge::Right, Edge::Bottom, Edge::Left].into_iter().zip(l) {
                    self.gtk.set_anchor(e, m.is_some());
                    self.gtk.set_layer_shell_margin(e, m.unwrap_or(0));
                }
            }
        } else {
            let g = self.monitor.geometry();
            let geo = (g.x() + x, g.y() + y, w, h);
            if self.x11_geo.replace(geo) != geo {
                self.gtk.move_(geo.0, geo.1);
                self.gtk.resize(w, h);
            }
        }
    }

    pub fn dock_changed(&'static self) {
        self.set_vertical(vertical(core().dock.get().0));
        self.refresh();
        self.place();
        self.kick();
    }

    fn cursor(&self, name: Option<&str>) {
        if let Some(w) = self.gtk.window() {
            w.set_cursor(name.and_then(|n| gdk::Cursor::from_name(&w.display(), n)).as_ref());
        }
    }

    fn drag_poll(&'static self) -> ControlFlow {
        let (x, y, pressed) = self.pointer();
        match self.drag.get() {
            Some(_) if pressed => {
                self.drag_move(x, y);
                return ControlFlow::Continue;
            }
            Some(d) => {
                self.drag.set(None);
                if d.moving {
                    self.drop();
                }
            }
            None => {}
        }
        self.polling.set(false);
        ControlFlow::Break
    }

    fn drag_move(&'static self, lx: f64, ly: f64) {
        let Some(mut d) = self.drag.get() else { return };
        let (ax, ay) = (self.applied.get().0 as f64, self.applied.get().1 as f64);
        if !d.moving {
            if (lx - d.start.0).hypot(ly - d.start.1) < DRAG_MIN {
                return;
            }
            if self.pages().iter().any(|p| p.typing.as_ref().is_some_and(|f| f())) {
                return self.drag.set(None);
            }
            self.gdrag.set_state(gtk::EventSequenceState::Claimed); // que ningún botón reciba el clic
            // en la píldora se agarra por donde se pulsó; si estaba abierta, se cierra bajo el ratón
            if self.view.get() == "compact" {
                let [w, h] = self.cur.get();
                d.off = (d.start.0 - w / 2.0, d.start.1 - h / 2.0);
            }
            d.moving = true;
            self.poff.set([0.0; 2]);
            self.pvel.set([0.0; 2]);
            self.cursor(Some("grabbing"));
            d.center = (ax + lx - d.off.0, ay + ly - d.off.1);
            self.drag.set(Some(d));
            if let Some(s) = self.hover_src.take() {
                s.remove();
            }
            if self.hover.get() {
                self.set_hover(false, None);
            }
        }
        d.center = (ax + lx - d.off.0, ay + ly - d.off.1);
        self.drag.set(Some(d));
        let (mw, mh) = self.mon_size();
        let v = vertical(nearest_edge(d.center.0, d.center.1, mw, mh));
        if v != self.vertical.get() {
            self.set_vertical(v);
            self.refresh();
        }
        self.place();
        self.gtk.queue_draw();
    }

    fn drop(&'static self) {
        self.drag_end.set(mono());
        self.cursor(None);
        let (mw, mh) = self.mon_size();
        let [w, h] = self.cur.get();
        let (x0, y0) = (self.last_xy.get().0 as f64, self.last_xy.get().1 as f64);
        let (edge, pos) = drop_position(x0 + w / 2.0, y0 + h / 2.0, mw, mh);
        core().set_dock(edge, pos);
        // que viaje con suavidad desde donde se soltó hasta el borde
        let (tx, ty) = self.target_xy();
        self.poff.set([x0 - tx, y0 - ty]);
        self.pvel.set([0.0; 2]);
        self.layout.set(None);
        self.place();
        self.kick();
    }

    // ── ratón ──
    fn hover_later(&'static self, ms: u64, f: impl FnOnce() + 'static) {
        let id = glib::timeout_add_local_once(Duration::from_millis(ms), || {
            self.hover_src.take();
            f();
        });
        if let Some(old) = self.hover_src.replace(Some(id)) {
            old.remove();
        }
    }

    fn on_enter(&'static self) {
        self.inside.set(true);
        if self.drag.get().is_some_and(|d| d.moving) || mono() - self.drag_end.get() < 0.4 {
            return; // recién soltada: no abrir
        }
        self.hover_later(110, || self.set_hover(true, None));
    }

    fn on_leave(&'static self) {
        self.inside.set(false);
        if self.drag.get().is_some_and(|d| d.moving) {
            return;
        }
        // 8 s si se achicó al cambiar de página y el ratón quedó fuera, o si espera una confirmación
        let wait = mono() - self.nav_t.get() < 1.5 || self.pages().iter().any(|p| p.waiting.as_ref().is_some_and(|f| f()));
        let ms = if wait { 8000 } else if self.page.get() == "home" { 1000 } else { 3000 };
        self.hover_later(ms, || {
            let writing = self.gtk.focused_widget().is_some_and(|w| w.is::<gtk::Entry>() && w.has_focus());
            if !writing && !self.inside.get() {
                self.set_hover(false, None);
            }
        });
    }

    /// `bubble`: clic en esa burbuja, abre su página. Sin él, pasar sobre una burbuja solo deja el tooltip.
    pub fn set_hover(&'static self, on: bool, bubble: Option<usize>) {
        if let Some(s) = self.hover_src.take() {
            s.remove();
        }
        let c = core();
        if on {
            if let Some(i) = bubble {
                let Some(page) = self.bubbles.borrow().get(i).map(|a| a.page) else { return };
                self.page.set(page);
                self.nav_t.set(mono());
                self.opened(page);
            }
            if !self.hover.get() {
                if bubble.is_none() && self.bubble_at().is_some() {
                    return;
                }
                c.radios.refresh();
                let live = c.event.borrow().as_ref().is_some_and(|e| mono() < e.until);
                self.card_hold.set(self.view.get() == "card" && live);
            }
        }
        self.hover.set(on);
        if !on {
            if self.card_hold.replace(false) {
                // al salir de la notificación, unos segundos más antes de cerrarla
                if let Some(e) = c.event.borrow_mut().as_mut() {
                    e.until = e.until.max(mono() + 3.0);
                }
                crate::util::after(3100, || core().refresh());
            }
            self.page.set("home");
            for f in self.pages().iter().filter_map(|p| p.collapse.as_ref()) {
                f();
            }
        }
        self.refresh();
    }

    /// Clic sin arrastrar visto por el gesto: burbuja → su página; píldora → Inicio.
    fn tap(&'static self) {
        if self.view.get() == "compact" {
            self.tap_t.set(mono());
            self.set_hover(true, self.bubble_at());
        }
    }

    /// ¿Ese clic ya lo trató el gesto?
    fn tapped(&self) -> bool {
        mono() - self.tap_t.get() < 0.3
    }

    fn bubble_clicked(&'static self, i: usize, e: &gdk::EventButton) -> Propagation {
        if e.button() != 1 || (!self.tapped() && mono() - self.drag_end.get() < 0.3) {
            return Propagation::Proceed;
        }
        if !self.tapped() {
            self.set_hover(true, Some(i));
        }
        Propagation::Stop
    }

    fn on_click(&'static self, e: &gdk::EventButton) -> Propagation {
        if e.button() != 1 {
            return Propagation::Proceed;
        }
        if self.drag.take().is_some_and(|d| d.moving) {
            self.drop();
            return Propagation::Stop;
        }
        if mono() - self.drag_end.get() < 0.3 {
            return Propagation::Stop;
        }
        match self.view.get() {
            "card" => {
                let act = core().event.borrow().as_ref().and_then(|e| e.action.clone());
                let Some(act) = act else { return Propagation::Proceed };
                *core().event.borrow_mut() = None;
                self.card_hold.set(false);
                act();
                core().refresh();
            }
            "compact" if !self.tapped() => self.set_hover(true, self.bubble_at()),
            "compact" => {}
            _ => return Propagation::Proceed,
        }
        Propagation::Stop
    }

    // ── burbujas ──
    fn bubble_at(&self) -> Option<usize> {
        if self.view.get() != "compact" {
            return None;
        }
        let (x, y, _) = self.pointer();
        let ([w, h], s, g) = (self.cur.get(), H as f64, BUB_GAP as f64 / 2.0);
        rects(self.bubbles.borrow().len(), w, h, self.vertical.get()).iter()
            .position(|(bx, by)| (bx - g..=bx + s + g).contains(&x) && (by - g..=by + s + g).contains(&y))
    }

    fn set_bubbles(&self, acts: Vec<Act>) {
        for (i, b) in self.bub.iter().enumerate() {
            let Some(a) = acts.get(i) else {
                b.w.hide();
                continue;
            };
            b.w.set_visible_child_name(if a.count > 0 {
                b.count.set_text(&format!("+{}", a.count));
                "count"
            } else if a.art {
                b.art.set_pixbuf(core().art.borrow().as_ref());
                "art"
            } else {
                set_icon(&b.img, &a.icon, IconSize::Menu);
                set_accent(&b.img, a.accent);
                "icon"
            });
            b.w.set_tooltip_text(Some(&a.tooltip()));
            b.w.show();
        }
        let (any, v) = (!acts.is_empty(), self.vertical.get());
        self.bub_box.set_visible(any);
        self.bub_box.set_margin_top(if v && any { BUB_GAP } else { 0 });
        self.bub_box.set_margin_start(if !v && any { BUB_GAP } else { 0 });
        self.bub_ext.set(acts.len() as i32 * (H + BUB_GAP));
        *self.bubbles.borrow_mut() = acts;
        self.gtk.queue_draw();
    }

    // ── dibujo ──
    // shortcut: sin compositor (X11 pelado) el fondo sale negro; recortar la ventana con shape_combine_region si hace falta
    fn paint(&self, cr: &Context) -> Result<(), gtk::cairo::Error> {
        cr.set_operator(Operator::Clear);
        cr.paint()?;
        cr.set_operator(Operator::Over);
        let [pl, pt, pr, pb] = self.pad.get();
        let (mut w, mut h) = ((self.gtk.allocated_width() - pl - pr) as f64, (self.gtk.allocated_height() - pt - pb) as f64);
        cr.save()?;
        cr.translate(pl as f64, pt as f64);
        if self.pad.get() != [0; 4] {
            self.paint_card(cr, w, h)?;
            return cr.restore();
        }
        let ext = self.bub_ext.get() as f64;
        if ext > 0.0 {
            self.paint_bubbles(cr, w, h)?;
            if self.vertical.get() {
                h = (h - ext).max(1.0);
            } else {
                w = (w - ext).max(1.0);
            }
        }
        rrect(cr, 0.0, 0.0, w, h, (w / 2.0).min(h / 2.0).min(30.0));
        cr.set_source_rgb(0.0, 0.0, 0.0);
        cr.fill_preserve()?;
        let g = self.glow.get();
        if g > 0.02 {
            let (r, gr, b) = self.c_eq.color.get();
            cr.set_source_rgba(r, gr, b, 0.10 + 0.6 * g);
            cr.set_line_width(1.5);
        } else {
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.07);
            cr.set_line_width(1.0);
        }
        cr.stroke()?;
        cr.restore()
    }

    fn paint_bubbles(&self, cr: &Context, w: f64, h: f64) -> Result<(), gtk::cairo::Error> {
        use std::f64::consts::{FRAC_PI_2, TAU};
        let acts = self.bubbles.borrow();
        for ((x, y), a) in rects(acts.len(), w, h, self.vertical.get()).into_iter().zip(acts.iter()) {
            let r = H as f64 / 2.0;
            let (cx, cy) = (x + r, y + r);
            cr.new_sub_path();
            cr.arc(cx, cy, r, 0.0, TAU);
            cr.set_source_rgb(0.0, 0.0, 0.0);
            cr.fill_preserve()?;
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.07);
            cr.set_line_width(1.0);
            cr.stroke()?;
            if let Some(p) = a.progress {
                cr.set_line_width(2.5);
                cr.set_source_rgba(1.0, 1.0, 1.0, 0.12);
                cr.arc(cx, cy, r - 3.0, 0.0, TAU);
                cr.stroke()?;
                let (rr, gg, bb) = ring(a.accent);
                cr.set_source_rgb(rr, gg, bb);
                cr.arc(cx, cy, r - 3.0, -FRAC_PI_2, -FRAC_PI_2 + TAU * p.clamp(0.0, 1.0));
                cr.stroke()?;
            }
        }
        Ok(())
    }

    /// Sombra suave y un degradado del color de la app sobre el negro.
    fn paint_card(&self, cr: &Context, w: f64, h: f64) -> Result<(), gtk::cairo::Error> {
        let r = (w / 2.0).min(h / 2.0).min(30.0);
        let (dx, dy) = match core().dock.get().0 {
            "bottom" => (0.0, -5.0),
            "left" => (5.0, 0.0),
            "right" => (-5.0, 0.0),
            _ => (0.0, 5.0),
        };
        let (rr, gg, bb) = self.card_rgb.get();
        for i in (1..=12).rev() {
            let k = i as f64;
            rrect(cr, dx - k, dy - k, w + 2.0 * k, h + 2.0 * k, r + k);
            cr.set_source_rgba(rr * 0.25, gg * 0.25, bb * 0.25, 0.11 * (1.0 - k / 13.0).powf(1.6));
            cr.fill()?;
        }
        rrect(cr, 0.0, 0.0, w, h, r);
        cr.set_source_rgb(0.0, 0.0, 0.0);
        cr.fill_preserve()?;
        let g = LinearGradient::new(0.0, 0.0, w, h);
        g.add_color_stop_rgba(0.0, rr, gg, bb, 0.42);
        g.add_color_stop_rgba(0.45, rr, gg, bb, 0.10);
        g.add_color_stop_rgba(1.0, rr, gg, bb, 0.0);
        cr.set_source(&g)?;
        cr.fill_preserve()?;
        let top = LinearGradient::new(0.0, 0.0, 0.0, h);
        top.add_color_stop_rgba(0.0, 1.0, 1.0, 1.0, 0.07);
        top.add_color_stop_rgba(0.5, 1.0, 1.0, 1.0, 0.0);
        cr.set_source(&top)?;
        cr.fill_preserve()?;
        let border = LinearGradient::new(0.0, 0.0, w, 0.0);
        border.add_color_stop_rgba(0.0, rr, gg, bb, 0.55);
        border.add_color_stop_rgba(1.0, 1.0, 1.0, 1.0, 0.06);
        cr.set_source(&border)?;
        cr.set_line_width(1.2);
        cr.stroke()
    }

    fn set_pad(&'static self, on: bool) {
        let pad = match core().dock.get().0 {
            _ if !on => [0; 4],
            "bottom" => [16, 24, 16, 4],
            "left" => [4, 16, 24, 16],
            "right" => [24, 16, 4, 16],
            _ => [16, 4, 16, 24],
        };
        if self.pad.replace(pad) != pad {
            self.outer.margins(pad[0], pad[1], pad[2], pad[3]);
            self.layout.set(None);
            self.kick();
        }
    }

    /// Mientras suena algo, el borde de la píldora brilla al ritmo.
    fn set_glow(&'static self, on: bool) {
        self.glow_on.set(on);
        if on && !self.glow_tick.replace(true) {
            self.gtk.add_tick_callback(|w, _| {
                if !self.glow_on.get() {
                    self.glow_tick.set(false);
                    self.glow.set(0.0);
                    w.queue_draw();
                    return ControlFlow::Break;
                }
                let lv = audio::METER.lock().unwrap().level;
                let g = self.glow.get();
                let g = g + (lv - g) * if lv > g { 0.5 } else { 0.12 };
                self.glow.set(g);
                if (g - self.glow_drawn.get()).abs() > 0.04 {
                    self.glow_drawn.set(g);
                    w.queue_draw();
                }
                ControlFlow::Continue
            });
        }
    }

    // ── píldora ──
    fn set_vertical(&self, v: bool) {
        if self.vertical.replace(v) == v {
            return;
        }
        let o = if v { Orientation::Vertical } else { Orientation::Horizontal };
        for b in [&self.outer, &self.bub_box, &self.c_box] {
            b.set_orientation(o);
        }
        if v {
            self.c_box.margins(0, 12, 0, 12);
        } else {
            self.c_box.margins(14, 0, 14, 0);
        }
        self.c_center.set_hexpand(!v);
        self.c_center.set_vexpand(v);
        self.c_level.set_orientation(o);
        self.c_level.set_inverted(v);
        self.c_level.set_halign(if v { Align::Center } else { Align::Fill });
        self.c_level.set_valign(if v { Align::Fill } else { Align::Center });
    }

    /// Texto de la píldora; en vertical se apila o se gira para que quepa.
    fn vtext(&self, lb: &Label, text: &str, max: usize) {
        if !self.vertical.get() {
            lb.set_angle(0.0);
            lb.set_justify(gtk::Justification::Left);
            lb.set_ellipsize(if *lb == self.c_label { pango::EllipsizeMode::End } else { pango::EllipsizeMode::None });
            return lb.set_text(text);
        }
        lb.set_ellipsize(pango::EllipsizeMode::None); // GTK ignora el giro si hay elipsis
        lb.set_justify(gtk::Justification::Center);
        let n = text.chars().count();
        let (angle, t) = if let Some((a, b)) = split_hm(text) {
            (0.0, format!("{a}\n{b}"))
        } else if n <= 3 {
            (0.0, text.to_owned())
        } else if n <= max {
            (90.0, text.to_owned())
        } else {
            (90.0, text.chars().take(max - 1).collect::<String>().trim_end().to_owned() + "…")
        };
        lb.set_angle(angle);
        lb.set_text(&t);
    }

    /// Consumo DIARIO del agente en uso: el de la sesión actualizada más
    /// recientemente (Claude u OpenCode). Barra + consumido/límite/restante.
    fn refresh_tokens_pill(&self) {
        self.refresh_tokens_pill_for_source(None);
    }

    /// Refresca la píldora de tokens para un agente específico (o rota si es None).
    fn refresh_tokens_pill_for_source(&self, source_override: Option<&str>) {
        let c = core();
        let r = c.tokens.report.borrow();
        let qs = c.tokens_provider_quotas();

        // Filtrar sesiones con consumo real
        let agents: Vec<_> = r.sessions.iter()
            .filter(|s| s.input + s.output > 0)
            .collect();

        if agents.is_empty() {
            return self.c_tok.set_visible(false);
        }

        // Determinar qué agente mostrar
        let (source, updated) = if let Some(src) = source_override {
            // Buscar el agente específico
            match agents.iter().find(|s| s.source == src) {
                Some(s) => (s.source.clone(), s.updated),
                None => return self.c_tok.set_visible(false),
            }
        } else {
            // Rotar: usar el índice actual
            let idx = self.tok_rot_idx.get() % agents.len();
            let s = agents[idx];
            (s.source.clone(), s.updated)
        };

        let Some(q) = qs.iter().find(|q| q.provider == source) else {
            return self.c_tok.set_visible(false);
        };

        // Diario; si ese agente no tuviera límite diario, se usa el semanal.
        let (pct, spent, limit) = if q.daily_limit > 0 {
            (q.daily_pct, q.daily_spent, q.daily_limit)
        } else if q.weekly_limit > 0 {
            (q.weekly_pct, q.weekly_spent, q.weekly_limit)
        } else {
            return self.c_tok.set_visible(false);
        };

        self.c_tok_bar.set_value((pct / 100.0).clamp(0.0, 1.0));
        let restante = limit.saturating_sub(spent);
        let activa = wall() - updated <= 900.0;
        let punto = if activa { "●" } else { "○" };
        self.c_tok_lb.set_text(&format!(
            "{} {} {} / {} · quedan {}",
            punto, provider_label(&source), fmt_tok(spent), fmt_tok(limit), fmt_tok(restante)
        ));
    }

    /// Avanza al siguiente agente con consumo de tokens.
    fn rotate_tokens_pill(&self) {
        let c = core();
        let r = c.tokens.report.borrow();
        let agents: Vec<_> = r.sessions.iter()
            .filter(|s| s.input + s.output > 0)
            .collect();

        if agents.len() <= 1 {
            return; // No hay nada que rotar
        }

        self.tok_rot_idx.set((self.tok_rot_idx.get() + 1) % agents.len());
        self.refresh_tokens_pill_for_source(None);
    }

    fn compact(&self, p: Compact) {
        // En la píldora horizontal va entre la hora y el clima; en vertical no cabe.
        let tok = p.tokens && !self.vertical.get();
        self.c_tok.set_visible(tok);
        if tok {
            self.refresh_tokens_pill();
        }
        self.c_time.set_visible(p.clock);
        if p.clock {
            self.vtext(&self.c_time, &hm(), 8);
        }
        self.c_wicon.area.set_visible(p.weather.is_some());
        if let Some(k) = p.weather {
            self.c_wicon.set_kind(k);
        }
        if p.left == "icon" {
            set_icon(&self.c_icon, p.icon, IconSize::Menu);
            set_accent(&self.c_icon, p.accent);
        }
        if !p.left.is_empty() {
            self.c_left.set_visible_child_name(p.left);
        }
        self.c_left.set_visible(!p.left.is_empty());
        if let Some(l) = p.level {
            self.c_level.set_value(l);
            self.c_center.set_visible_child_name("level");
        } else {
            self.vtext(&self.c_label, p.text, 16);
            self.c_label.set_xalign(if self.vertical.get() { 0.5 } else { p.xalign });
            set_accent(&self.c_label, p.text_accent);
            self.c_center.set_visible_child_name("label");
        }
        if p.right == "label" {
            self.vtext(&self.c_rlabel, p.right_text, 10);
            set_accent(&self.c_rlabel, p.right_accent);
        }
        if !p.right.is_empty() {
            self.c_right.set_visible_child_name(p.right);
        }
        self.c_right.set_visible(!p.right.is_empty());
    }

    fn natural(&self) -> i32 {
        self.c_box.preferred_width().1 + 4
    }

    fn fit(&'static self, lo: i32, hi: i32) {
        self.show("compact", (self.natural().min(hi).max(lo), H));
    }

    /// Ancho fijo más el de la hora.
    fn wide(&'static self, w: i32) {
        let extra = if self.vertical.get() || !self.c_time.get_visible() { 0 } else { self.c_time.preferred_width().1 + 9 };
        self.show("compact", (w + extra, H));
    }

    fn height(&self, name: &str, width: i32) -> i32 {
        self.stack.child_by_name(name).map_or(H, |c| c.preferred_height_for_width(width).1)
    }

    fn show_event(&'static self, ev: &Event) {
        match ev.kind {
            Kind::Card => {
                if ev.pixbuf.is_some() {
                    self.k_art.set_pixbuf(ev.pixbuf.as_ref());
                } else {
                    set_icon(&self.k_icon, if ev.icon.is_empty() { "dialog-information-symbolic" } else { &ev.icon }, IconSize::Dnd);
                }
                self.k_left.set_visible_child_name(if ev.pixbuf.is_some() { "art" } else { "icon" });
                self.k_app.set_text(&if ev.app.is_empty() { hm() } else { format!("{}  ·  {}", ev.app, hm()) });
                let rgb = card_color(ev);
                if self.card_rgb.replace(rgb) != rgb {
                    self.gtk.queue_draw();
                }
                self.k_title.set_text(&ev.title);
                self.k_body.set_text(&ev.body);
                self.k_body.set_visible(!ev.body.is_empty());
                let hold = self.card_hold.get();
                self.k_body.set_lines(if hold { 10 } else { 2 });
                self.k_hint.set_visible(hold && ev.action.is_some());
                self.show("card", (W_CARD, self.height("card", W_CARD)));
            }
            Kind::Volume => {
                let (v, muted) = (ev.value, ev.muted);
                let icon = if muted || v == 0.0 { "audio-volume-muted-symbolic" } else if v < 0.34 { "audio-volume-low-symbolic" }
                           else if v < 0.67 { "audio-volume-medium-symbolic" } else { "audio-volume-high-symbolic" };
                let right = if muted { "Silencio".into() } else { format!("{}%", pct(v)) };
                self.compact(Compact { icon, level: Some(if muted { 0.0 } else { v }), right: "label", right_text: &right, ..Default::default() });
                self.wide(290);
            }
            Kind::Pill => {
                self.compact(Compact { icon: &ev.icon, accent: ev.accent, text: &ev.text, right: if ev.right.is_empty() { "" } else { "label" },
                                       right_text: &ev.right, right_accent: ev.right_accent, ..Default::default() });
                self.fit(200, 400);
            }
        }
    }

    /// Dibuja lo que toca; devuelve si el ecualizador se mueve.
    fn draw_pill(&'static self, key: &str, l: &Live) -> bool {
        let c = core();
        let hide_bubbles = || *self.shown.borrow_mut() = self.acts.borrow().iter().map(|a| a.key).collect();
        let event = c.event.borrow().clone();
        match key {
            "alert" => {
                self.a_sub.set_text(&format!("Temporizador de {}", fmt_secs(c.timer_total.get())));
                self.show("alert", (360, 64));
            }
            "card_hold" => {
                if let Some(e) = c.event.borrow_mut().as_mut() {
                    e.until = e.until.max(mono() + 2.0); // sigue abierta mientras el ratón esté encima
                }
                self.show_event(&event.unwrap_or_default());
            }
            "expanded" => {
                let p = self.page.get();
                self.show(p, (W_EXP, self.height(p, W_EXP).min(580)));
            }
            "event" => {
                hide_bubbles();
                self.show_event(&event.unwrap_or_default());
            }
            "call" => {
                *self.shown.borrow_mut() = vec!["call"];
                let since = c.audio.snapshot().call.map_or(0.0, |x| mono() - x.1);
                self.compact(Compact { icon: "call-start-symbolic", accent: Some("green"), text: &format!("En llamada · {}", fmt_secs(since)),
                                       text_accent: Some("green"), right: "eq", ..Default::default() });
                self.c_eq.color.set(GREEN);
                self.fit(200, 360);
                return true;
            }
            "media" => {
                *self.shown.borrow_mut() = vec!["media"];
                let title = l.media.as_ref().map_or("", |m| &m.title);
                self.compact(Compact { left: "art", text: title, right: "eq", ..Default::default() });
                self.wide(300);
                return true;
            }
            "pomodoro" => {
                *self.shown.borrow_mut() = vec!["pomo"];
                let p = c.pomo.borrow();
                let acc = Some(p.phase.accent());
                let text = format!("{}  {}", p.phase.label(), fmt_secs(p.left()));
                self.compact(Compact { icon: "timer-symbolic", accent: acc, text: &text, text_accent: acc,
                                       right: if p.running { "" } else { "label" }, right_text: "En pausa", ..Default::default() });
                self.fit(190, 360);
            }
            "recording" => {
                *self.shown.borrow_mut() = vec!["rec"];
                self.compact(Compact { icon: "media-record-symbolic", accent: Some("red"), text: "Grabando", text_accent: Some("red"), right: "label",
                                       right_text: &fmt_secs(c.recorder.elapsed()), right_accent: Some("red"), ..Default::default() });
                self.wide(190);
            }
            "reminder" => {
                *self.shown.borrow_mut() = vec!["reminder"];
                let Some(r) = c.reminders.next() else { return false };
                self.compact(Compact { icon: "alarm-symbolic", accent: Some("blue"), text: &r.text, right: "label", right_text: &fmt_secs(r.at - wall()),
                                       right_accent: Some("blue"), ..Default::default() });
                self.fit(200, 380);
            }
            "download" => {
                *self.shown.borrow_mut() = vec!["download"];
                let Some(d) = c.downloads.main() else { return false };
                let n = c.downloads.active.borrow().len();
                let text = if n > 1 { format!("{} (+{})", d.name, n - 1) } else { d.name.clone() };
                let rate = if d.speed > 1024.0 { format!("{}/s", fmt_size(d.speed as u64)) } else { fmt_size(d.size) };
                self.compact(Compact { icon: "folder-download-symbolic", accent: Some("blue"), text: &text, right: "label", right_text: &rate,
                                       right_accent: Some("blue"), ..Default::default() });
                self.wide(300);
            }
            "audio" => {
                *self.shown.borrow_mut() = vec!["audio"];
                let o = c.audio.snapshot().outputs;
                let text = match o.len() {
                    0 => String::new(),
                    1 => o[0].clone(),
                    n => format!("{} (+{})", o[0], n - 1),
                };
                self.compact(Compact { icon: "audio-speakers-symbolic", text: &text, right: "eq", ..Default::default() });
                self.c_eq.color.set(GREEN);
                self.fit(190, 340);
                return true;
            }
            "timer" => {
                *self.shown.borrow_mut() = vec!["timer"];
                self.compact(Compact { icon: "alarm-symbolic", accent: Some("orange"), text: &fmt_secs(l.timer_left.unwrap_or(0.0)), xalign: 0.5,
                                       text_accent: Some("orange"), ..Default::default() });
                self.wide(170);
            }
            _ => {
                let dot = c.unread.get() > 0;
                let d = c.weather.data.borrow();
                let wd = d.as_ref().filter(|_| c.feature("weather"));
                let temp = wd.map_or(String::new(), |d| format!("{:.0}°", d.temp));
                self.compact(Compact {
                    left: if dot { "icon" } else { "" }, icon: "preferences-system-notifications-symbolic", accent: Some("red"),
                    text: &hm(), xalign: if wd.is_some() { 0.0 } else { 0.5 }, right: if wd.is_some() { "label" } else { "" },
                    right_text: &temp, weather: wd.map(|d| d.kind.as_str()), clock: false, tokens: true, ..Default::default()
                });
                let low = match (wd.is_some(), dot) {
                    (true, true) => 209,
                    (true, false) => 189,
                    (false, true) => 150,
                    _ => 130,
                };
                self.show("compact", (self.natural().max(low), H));
            }
        }
        false
    }

    // ── decide qué mostrar ──
    pub fn refresh(&'static self) {
        if self.closed.get() {
            return;
        }
        let (c, now) = (core(), mono());
        let l = c.live();
        {
            let art = c.art.borrow();
            if *self.art_seen.borrow() != *art {
                *self.art_seen.borrow_mut() = art.clone();
                self.art_color.set(vivid_color(art.as_ref(), GREEN));
            }
            self.c_art.set_pixbuf(art.as_ref());
        }
        for p in self.pages() {
            if let Some(f) = &p.live {
                f(&l);
            }
            if let Some(f) = &p.fill {
                let key: Vec<u64> = p.watch.iter().map(|k| c.ver(k)).collect();
                if p.seen.replace(Some(key.clone())) != Some(key) {
                    f();
                }
            }
        }
        if self.hover.get() {
            let t = hm();
            for k in self.clocks.borrow().iter() {
                k.set_text(&t);
            }
            if l.playing && self.page.get() == "home" {
                audio::want_detail();
            }
        }
        let acts = activities(c, &l);
        let (card, live) = c.event.borrow().as_ref().map_or((false, false), |e| (e.kind == Kind::Card, now < e.until));
        let r = c.tokens.report.borrow();
        let tokens_activity = r.sessions.iter().any(|s| s.input + s.output > 0);
        let st = PillState {
            alert: now < c.alert_until.get(), card_hold: self.card_hold.get() && card, hover: self.hover.get(), presence_warning: false,
            event: live, activities: acts.iter().map(|a| a.key).collect(), playing: l.playing, pomodoro: c.pomo.borrow().active,
            recording: c.recorder.active(), timer: l.timer_left.is_some(), tokens_activity,
        };
        *self.acts.borrow_mut() = acts;
        self.shown.borrow_mut().clear();
        self.c_eq.color.set(if l.playing { self.art_color.get() } else { GREEN });
        let eq = self.draw_pill(pick_pill(&st), &l);
        self.c_eq.set_playing(eq);
        self.set_glow(eq && self.view.get() == "compact" && audio::levels().is_some());
    }

    /// Solo para comparar con el original: deja la isla en la página `page`.
    #[cfg(debug_assertions)]
    pub fn force(&'static self, page: PageName) {
        self.hover.set(true);
        self.go(page);
    }
}

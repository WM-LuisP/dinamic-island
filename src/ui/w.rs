//! Fábricas de widgets: etiquetas, iconos, botones, filas (espejo de ui/gtk.py y pages/base.py).
use super::draw::Art;
use super::style::ACCENTS;
use gtk::gdk_pixbuf::Pixbuf;
use gtk::{pango, prelude::*, Align, Box as GBox, Button, IconSize, Image, Label, Orientation, Widget};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

pub fn set_accent(w: &impl IsA<Widget>, accent: Option<&str>) {
    for a in ACCENTS {
        set_class(w, a, accent == Some(a));
    }
}

pub fn set_class(w: &impl IsA<Widget>, cls: &str, on: bool) {
    let c = w.style_context();
    if on {
        c.add_class(cls);
    } else {
        c.remove_class(cls);
    }
}

fn classes(w: &impl IsA<Widget>, cls: &str) {
    for c in cls.split_whitespace() {
        w.style_context().add_class(c);
    }
}

/// Sin recorte con «…».
pub fn fixed(text: &str, cls: &str, xalign: f32) -> Label {
    let l = Label::new(Some(text));
    l.set_xalign(xalign);
    classes(&l, cls);
    l
}

pub fn label_x(text: &str, cls: &str, xalign: f32) -> Label {
    let l = fixed(text, cls, xalign);
    l.set_ellipsize(pango::EllipsizeMode::End);
    l
}

pub fn label(text: &str, cls: &str) -> Label {
    label_x(text, cls, 0.0)
}

pub fn multi(text: &str, cls: &str, lines: i32) -> Label {
    let l = label(text, cls);
    l.set_line_wrap(true);
    l.set_line_wrap_mode(pango::WrapMode::WordChar);
    l.set_lines(lines);
    l
}

const FALLBACKS: &[(&str, &[&str])] = &[
    ("dark-mode-symbolic", &["weather-clear-night-symbolic"]),
    ("caffeine-cup-full-symbolic", &["display-brightness-symbolic", "weather-clear-symbolic"]),
    ("emblem-ok-symbolic", &["object-select-symbolic"]),
    ("emblem-synchronizing-symbolic", &["view-refresh-symbolic"]),
    ("money-symbolic", &["accessories-calculator-symbolic"]),
    ("system-suspend-symbolic", &["media-playback-pause-symbolic"]),
    ("timer-symbolic", &["alarm-symbolic", "preferences-system-time-symbolic"]),
    ("utilities-system-monitor-symbolic", &["computer-symbolic"]),
];

/// El icono si el tema lo tiene; si no, el primer sustituto que exista.
pub fn icon_name(name: &str) -> String {
    thread_local!(static CACHE: RefCell<HashMap<String, String>> = RefCell::default());
    CACHE.with(|c| {
        c.borrow_mut().entry(name.to_owned()).or_insert_with(|| {
            let theme = gtk::IconTheme::default();
            let alt = FALLBACKS.iter().find(|f| f.0 == name).map_or(&[][..], |f| f.1);
            std::iter::once(name).chain(alt.iter().copied())
                .find(|n| theme.as_ref().is_some_and(|t| t.has_icon(n)))
                .unwrap_or(name).to_owned()
        }).clone()
    })
}

pub fn set_icon(img: &Image, name: &str, size: IconSize) {
    img.set_from_icon_name(Some(&icon_name(name)), size);
}

pub fn icon_sized(name: &str, size: IconSize) -> Image {
    Image::from_icon_name(Some(&icon_name(name)), size)
}

pub fn icon(name: &str) -> Image {
    icon_sized(name, IconSize::Menu)
}

pub fn icon_px(name: &str, px: i32) -> Image {
    let i = icon(name);
    i.set_pixel_size(px);
    i
}

pub fn button(cls: &str, child: &impl IsA<Widget>, tip: &str, cb: impl Fn() + 'static) -> Button {
    let b = Button::new();
    classes(&b, cls);
    b.add(child);
    b.connect_clicked(move |_| cb());
    if !tip.is_empty() {
        b.set_tooltip_text(Some(tip));
    }
    b
}

pub fn text_button(cls: &str, text: &str, cb: impl Fn() + 'static) -> Button {
    let b = Button::with_label(text);
    classes(&b, cls);
    b.connect_clicked(move |_| cb());
    b
}

pub fn vbox(spacing: i32) -> GBox {
    GBox::new(Orientation::Vertical, spacing)
}

pub fn hbox(spacing: i32) -> GBox {
    GBox::new(Orientation::Horizontal, spacing)
}

pub trait Pack {
    fn add_(&self, w: &impl IsA<Widget>);
    fn fill(&self, w: &impl IsA<Widget>);
    fn end(&self, w: &impl IsA<Widget>);
    fn margins(&self, l: i32, t: i32, r: i32, b: i32);
}

impl Pack for GBox {
    fn add_(&self, w: &impl IsA<Widget>) {
        self.pack_start(w, false, false, 0);
    }
    fn fill(&self, w: &impl IsA<Widget>) {
        self.pack_start(w, true, true, 0);
    }
    fn end(&self, w: &impl IsA<Widget>) {
        self.pack_end(w, false, false, 0);
    }
    fn margins(&self, l: i32, t: i32, r: i32, b: i32) {
        self.set_margin_start(l);
        self.set_margin_top(t);
        self.set_margin_end(r);
        self.set_margin_bottom(b);
    }
}

pub fn clear(b: &GBox) {
    for c in b.children() {
        b.remove(&c);
    }
}

pub fn empty(b: &GBox, text: &str) {
    let l = label_x(text, "dim", 0.5);
    l.set_margin_top(10);
    l.set_margin_bottom(10);
    b.add_(&l);
}

pub fn scroller(child: &impl IsA<Widget>, max_h: i32) -> gtk::ScrolledWindow {
    let s = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    s.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    s.set_propagate_natural_height(true);
    s.set_max_content_height(max_h);
    s.add(child);
    s
}

/// Interruptor que refleja un estado real: `set` no dispara el callback.
#[derive(Clone)]
pub struct Switch {
    pub w: gtk::Switch,
    quiet: Rc<Cell<bool>>,
}

impl Switch {
    pub fn new(cb: impl Fn(bool) + 'static) -> Self {
        let (w, quiet) = (gtk::Switch::new(), Rc::new(Cell::new(false)));
        let q = quiet.clone();
        w.connect_active_notify(move |s| {
            if !q.get() {
                cb(s.is_active());
            }
        });
        Self { w, quiet }
    }

    pub fn set(&self, on: bool) {
        self.quiet.set(true);
        self.w.set_active(on);
        self.quiet.set(false);
    }
}

#[derive(Default)]
pub struct Row<'a> {
    pub icon: &'a str,
    pub title: &'a str,
    pub sub: &'a str,
    pub accent: Option<&'a str>,
    pub pixbuf: Option<&'a Pixbuf>,
    pub extra: Vec<Widget>,
}

/// Fila de lista: icono o imagen, título, subtítulo, clic y botones extra.
pub fn row(r: Row, cb: Option<Box<dyn Fn()>>) -> GBox {
    let inner = hbox(10);
    if let Some(pb) = r.pixbuf {
        let a = Art::new(32, 8.0);
        a.set_pixbuf(Some(pb));
        inner.add_(&a.area);
    } else if !r.icon.is_empty() {
        inner.add_(&icon_px(r.icon, 24));
    }
    let txt = vbox(0);
    txt.set_valign(Align::Center);
    txt.add_(&label(r.title, "subtitle"));
    if !r.sub.is_empty() {
        let s = multi(r.sub, "dim", 2);
        set_accent(&s, r.accent);
        txt.add_(&s);
    }
    inner.fill(&txt);
    let out = hbox(4);
    match cb {
        Some(cb) => out.fill(&button("row", &inner, "", cb)),
        None => {
            inner.margins(8, 6, 0, 6);
            out.fill(&inner);
        }
    }
    for w in r.extra {
        w.set_valign(Align::Center);
        out.add_(&w);
    }
    out
}

/// Casilla redonda de ajuste rápido: el círculo conmuta y el nombre abre el detalle.
#[derive(Clone)]
pub struct Tile {
    pub w: GBox,
    img: Image,
    btn: Button,
    sub: Label,
}

impl Tile {
    pub fn new(ic: &str, title: &str, toggle: impl Fn() + 'static, open: Option<Box<dyn Fn()>>) -> Self {
        let w = vbox(3);
        w.set_halign(Align::Center);
        let img = icon_px(ic, 24);
        let btn = button("tile", &img, title, toggle);
        btn.set_halign(Align::Center);
        w.add_(&btn);
        match open {
            Some(f) => w.add_(&text_button("link", &format!("{title} ›"), f)),
            None => w.add_(&label_x(title, "dim small", 0.5)),
        }
        let sub = label_x("", "time-small", 0.5);
        sub.set_max_width_chars(11);
        w.add_(&sub);
        Self { w, img, btn, sub }
    }

    pub fn set(&self, on: bool, sub: &str, ic: Option<&str>) {
        set_class(&self.btn, "on", on);
        if let Some(n) = ic {
            set_icon(&self.img, n, IconSize::LargeToolbar);
            self.img.set_pixel_size(24);
        }
        self.sub.set_text(sub);
    }
}

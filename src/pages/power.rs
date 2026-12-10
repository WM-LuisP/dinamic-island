//! Energía: bloquear, salir, suspender, reiniciar y apagar (las peligrosas piden un segundo clic).
use super::{page_box, Page};
use crate::core::{core, Live};
use crate::services::power as sys;
use crate::ui::w::*;
use crate::util::after;
use crate::window::Win;
use gtk::{prelude::*, Align};
use std::cell::Cell;
use std::rc::Rc;

pub fn power(w: &'static Win) -> Page {
    let root = page_box(w, "Energía", None, "home");
    // acción que espera el segundo clic, y cuántas van: un aviso viejo no debe cancelar una confirmación nueva
    let wait: Rc<Cell<(&'static str, u32)>> = Rc::new(Cell::new(("", 0)));
    let row = hbox(8);
    row.set_halign(Align::Center);
    let hint = label_x("", "dim small", 0.5);
    let acts: [(&'static str, &str, &'static str, fn(), bool); 5] = [
        ("lock", "system-lock-screen-symbolic", "Bloquear", sys::lock, false),
        ("logout", "system-log-out-symbolic", "Salir", sys::logout, true),
        ("suspend", "system-suspend-symbolic", "Suspender", sys::suspend, false),
        ("reboot", "system-reboot-symbolic", "Reiniciar", sys::reboot, true),
        ("off", "system-shutdown-symbolic", "Apagar", sys::poweroff, true),
    ];
    let buttons: Vec<_> = acts.into_iter().map(|(key, ic, txt, cb, confirm)| {
        let inner = vbox(4);
        inner.add_(&icon_px(ic, 22));
        let lb = fixed(txt, "small", 0.5);
        inner.add_(&lb);
        let wait = wait.clone();
        let b = button("big", &inner, "", move || {
            let (cur, n) = wait.get();
            if confirm && cur != key {
                wait.set((key, n + 1));
                let w2 = wait.clone();
                after(8000, move || {
                    if w2.get() == (key, n + 1) {
                        w2.set(("", n + 1));
                        core().refresh();
                    }
                });
                return w.refresh();
            }
            wait.set(("", n));
            w.collapse_then(cb);
        });
        row.add_(&b);
        (key, b, lb, txt)
    }).collect();
    root.add_(&row);
    root.add_(&hint);
    let w1 = wait.clone();
    let live = move |_: &Live| {
        let cur = w1.get().0;
        for (key, b, lb, txt) in &buttons {
            set_class(b, "confirm", cur == *key);
            lb.set_text(if cur == *key { "¿Seguro?" } else { txt });
        }
        hint.set_text(if cur.is_empty() { "" } else { "Vuelve a pulsar para confirmar" });
    };
    let w2 = wait.clone();
    Page {
        name: "power", root, live: Some(Box::new(live)), collapse: Some(Box::new(move || w2.set(("", w2.get().1)))),
        waiting: Some(Box::new(move || !wait.get().0.is_empty())), ..Default::default()
    }
}

//! Geometría pura del acople a los bordes (espejo de ui/dock.py).
use super::style::GAP;

pub const SNAP: f64 = 0.06;

pub fn vertical(edge: &str) -> bool {
    matches!(edge, "left" | "right")
}

pub fn nearest_edge(cx: f64, cy: f64, mw: f64, mh: f64) -> &'static str {
    [("top", cy), ("bottom", mh - cy), ("left", cx), ("right", mw - cx)]
        .into_iter().reduce(|a, b| if b.1 < a.1 { b } else { a }).unwrap().0
}

/// Esquina de una isla de w×h pegada a `edge`; con `center` (arrastre) se centra ahí. No se sale de la pantalla.
pub fn dock_xy(edge: &str, pos: f64, (w, h): (f64, f64), (mw, mh): (f64, f64), center: Option<(f64, f64)>) -> (f64, f64) {
    let g = GAP as f64;
    let (cx, cy) = center.unwrap_or(match edge {
        "bottom" => (pos * mw, mh - g - h / 2.0),
        "left" => (g + w / 2.0, pos * mh),
        "right" => (mw - g - w / 2.0, pos * mh),
        _ => (pos * mw, g + h / 2.0),
    });
    ((cx - w / 2.0).min(mw - w - g).max(g), (cy - h / 2.0).min(mh - h - g).max(g))
}

/// Al soltar: borde más cercano y posición relativa (cerca del medio queda centrada).
pub fn drop_position(cx: f64, cy: f64, mw: f64, mh: f64) -> (&'static str, f64) {
    let edge = nearest_edge(cx, cy, mw, mh);
    let pos = if vertical(edge) { cy / mh } else { cx / mw };
    (edge, if (pos - 0.5).abs() <= SNAP { 0.5 } else { pos })
}

/// Margen por borde anclado: [arriba, derecha, abajo, izquierda]; None = sin anclar. `edge` = None al arrastrar.
pub fn layer_layout(edge: Option<&str>, x: i32, y: i32, w: i32, h: i32, mw: i32, mh: i32) -> [Option<i32>; 4] {
    let mid_x = (2 * x + w - mw).abs() <= 2;
    let mid_y = (2 * y + h - mh).abs() <= 2;
    match edge {
        Some("top") if mid_x => [Some(y), None, None, None],
        Some("bottom") if mid_x => [None, None, Some(mh - y - h), None],
        Some("left") if mid_y => [None, None, None, Some(x)],
        Some("right") if mid_y => [None, Some(mw - x - w), None, None],
        Some("bottom") => [None, None, Some(mh - y - h), Some(x)],
        Some("right") => [Some(y), Some(mw - x - w), None, None],
        _ => [Some(y), None, None, Some(x)],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acople() {
        let m = (1920.0, 1080.0);
        assert_eq!(dock_xy("top", 0.5, (130.0, 34.0), m, None), (895.0, 6.0));
        assert_eq!(dock_xy("right", 1.0, (34.0, 100.0), m, None), (1880.0, 974.0));
        assert_eq!(drop_position(950.0, 20.0, m.0, m.1), ("top", 0.5));
        assert_eq!(drop_position(10.0, 270.0, m.0, m.1), ("left", 0.25));
        assert_eq!(layer_layout(Some("top"), 895, 6, 130, 34, 1920, 1080), [Some(6), None, None, None]);
        assert_eq!(layer_layout(None, 895, 6, 130, 34, 1920, 1080), [Some(6), None, None, Some(895)]);
        assert_eq!(layer_layout(Some("right"), 1880, 10, 34, 100, 1920, 1080), [Some(10), Some(6), None, None]);
    }
}

//! Mapa de rectángulos (algoritmo "squarified").

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// `sizes` debe venir de mayor a menor. Devuelve un rectángulo por tamaño.
pub fn layout(sizes: &[u64], w: f64, h: f64) -> Vec<Rect> {
    let total: f64 = sizes.iter().map(|&s| s as f64).sum();
    let mut out = Vec::with_capacity(sizes.len());
    if total <= 0.0 {
        out.resize(sizes.len(), Rect { x: 0.0, y: 0.0, w: 0.0, h: 0.0 });
        return out;
    }
    let areas: Vec<f64> = sizes.iter().map(|&s| s as f64 * w * h / total).collect();
    let mut free = Rect { x: 0.0, y: 0.0, w, h };
    let mut i = 0;
    while i < areas.len() {
        let side = free.w.min(free.h);
        let mut sum = areas[i];
        let mut end = i + 1;
        while end < areas.len()
            && worst(areas[i], areas[end], sum + areas[end], side) <= worst(areas[i], areas[end - 1], sum, side)
        {
            sum += areas[end];
            end += 1;
        }
        let thick = if side > 0.0 { sum / side } else { 0.0 };
        let mut at = 0.0;
        for &a in &areas[i..end] {
            let len = if thick > 0.0 { a / thick } else { 0.0 };
            out.push(if free.w >= free.h {
                Rect { x: free.x, y: free.y + at, w: thick, h: len }
            } else {
                Rect { x: free.x + at, y: free.y, w: len, h: thick }
            });
            at += len;
        }
        if free.w >= free.h {
            free.x += thick;
            free.w = (free.w - thick).max(0.0);
        } else {
            free.y += thick;
            free.h = (free.h - thick).max(0.0);
        }
        i = end;
    }
    out
}

fn worst(max: f64, min: f64, sum: f64, side: f64) -> f64 {
    let (s2, l2) = (sum * sum, side * side);
    if s2 <= 0.0 || l2 <= 0.0 || min <= 0.0 {
        return f64::INFINITY;
    }
    (l2 * max / s2).max(s2 / (l2 * min))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn areas_are_proportional_and_inside() {
        let sizes = [600, 300, 200, 50, 50, 3, 1, 0];
        let total: u64 = sizes.iter().sum();
        let r = layout(&sizes, 900.0, 400.0);
        assert_eq!(r.len(), sizes.len());
        for (r, s) in r.iter().zip(sizes) {
            assert!((r.w * r.h - s as f64 * 360_000.0 / total as f64).abs() < 0.01);
            assert!(r.x >= -1e-6 && r.y >= -1e-6 && r.x + r.w <= 900.001 && r.y + r.h <= 400.001);
        }
    }

    #[test]
    fn handles_empty() {
        assert!(layout(&[], 10.0, 10.0).is_empty());
        assert_eq!(layout(&[0, 0], 10.0, 10.0).len(), 2);
    }
}

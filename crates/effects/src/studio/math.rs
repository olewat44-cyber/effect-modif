//! Small vector and matrix maths for the 3D Studio renderer.
//!
//! Matrices are row-major 4×4 (`m[row][col]`), applied to column vectors: `p' = M · p`.
//! Points and vectors are `[f64; 3]`. Only what the renderer needs is here, so the effect stays
//! inside the `effects` crate's layer (it may not depend on `effectcraft-model` or `render`).

pub type V3 = [f64; 3];
/// Row-major 4×4 transform.
pub type M4 = [[f64; 4]; 4];

pub const IDENTITY: M4 = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];

pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn mul(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
pub fn len(a: V3) -> f64 {
    dot(a, a).sqrt()
}
/// `a` scaled to unit length; `[0, 0, -1]` for a zero vector (a sensible default facing).
pub fn norm(a: V3) -> V3 {
    let l = len(a);
    if l.is_finite() && l > 1e-12 { mul(a, 1.0 / l) } else { [0.0, 0.0, -1.0] }
}
pub fn lerp(a: V3, b: V3, t: f64) -> V3 {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}
pub fn finite(a: V3) -> bool {
    a.iter().all(|v| v.is_finite())
}

pub fn mat_mul(a: &M4, b: &M4) -> M4 {
    let mut o = [[0.0; 4]; 4];
    for (i, row) in o.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v = (0..4).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    o
}

pub fn translate(t: V3) -> M4 {
    let mut m = IDENTITY;
    m[0][3] = t[0];
    m[1][3] = t[1];
    m[2][3] = t[2];
    m
}

pub fn scale(s: V3) -> M4 {
    let mut m = IDENTITY;
    m[0][0] = s[0];
    m[1][1] = s[1];
    m[2][2] = s[2];
    m
}

pub fn rotate_x(deg: f64) -> M4 {
    let (s, c) = deg.to_radians().sin_cos();
    let mut m = IDENTITY;
    m[1][1] = c;
    m[1][2] = -s;
    m[2][1] = s;
    m[2][2] = c;
    m
}

pub fn rotate_y(deg: f64) -> M4 {
    let (s, c) = deg.to_radians().sin_cos();
    let mut m = IDENTITY;
    m[0][0] = c;
    m[0][2] = s;
    m[2][0] = -s;
    m[2][2] = c;
    m
}

pub fn rotate_z(deg: f64) -> M4 {
    let (s, c) = deg.to_radians().sin_cos();
    let mut m = IDENTITY;
    m[0][0] = c;
    m[0][1] = -s;
    m[1][0] = s;
    m[1][1] = c;
    m
}

/// Model space (+Y up, +Z towards the viewer, as the primitives are built) → scene space
/// (effect space: +Y down, +Z away from the viewer, as the composition camera expects).
pub fn model_to_scene() -> M4 {
    scale([1.0, -1.0, -1.0])
}

/// Rotation X, then Y, then Z (degrees), as the object's Rotation property.
pub fn euler(x: f64, y: f64, z: f64) -> M4 {
    mat_mul(&rotate_z(z), &mat_mul(&rotate_y(y), &rotate_x(x)))
}

/// Transform a point.
pub fn apply(m: &M4, p: V3) -> V3 {
    let mut o = [0.0; 3];
    for (i, v) in o.iter_mut().enumerate() {
        *v = m[i][0] * p[0] + m[i][1] * p[1] + m[i][2] * p[2] + m[i][3];
    }
    o
}

/// Transform a direction (no translation).
pub fn apply_dir(m: &M4, p: V3) -> V3 {
    [
        m[0][0] * p[0] + m[0][1] * p[1] + m[0][2] * p[2],
        m[1][0] * p[0] + m[1][1] * p[1] + m[1][2] * p[2],
        m[2][0] * p[0] + m[2][1] * p[1] + m[2][2] * p[2],
    ]
}

/// Inverse of a 3×3 matrix (`None` when singular).
pub fn inv3(m: [[f64; 3]; 3]) -> Option<[[f64; 3]; 3]> {
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    if !det.is_finite() || det.abs() < 1e-12 {
        return None;
    }
    let d = 1.0 / det;
    Some([
        [
            (m[1][1] * m[2][2] - m[1][2] * m[2][1]) * d,
            (m[0][2] * m[2][1] - m[0][1] * m[2][2]) * d,
            (m[0][1] * m[1][2] - m[0][2] * m[1][1]) * d,
        ],
        [
            (m[1][2] * m[2][0] - m[1][0] * m[2][2]) * d,
            (m[0][0] * m[2][2] - m[0][2] * m[2][0]) * d,
            (m[0][2] * m[1][0] - m[0][0] * m[1][2]) * d,
        ],
        [
            (m[1][0] * m[2][1] - m[1][1] * m[2][0]) * d,
            (m[0][1] * m[2][0] - m[0][0] * m[2][1]) * d,
            (m[0][0] * m[1][1] - m[0][1] * m[1][0]) * d,
        ],
    ])
}

/// sRGB (as the colour properties store it) → linear light.
pub fn srgb_to_linear(v: f64) -> f64 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

/// Linear light → sRGB.
pub fn linear_to_srgb(v: f64) -> f64 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

/// The ray parameter where `origin + t·dir` meets the plane `n·p = d` (`None` when parallel).
pub fn ray_plane(origin: V3, dir: V3, n: V3, d: f64) -> Option<f64> {
    let den = dot(n, dir);
    (den.abs() > 1e-9).then(|| (d - dot(n, origin)) / den)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_and_scale_compose_in_order() {
        // A point at (1, 0, 0) scaled by 2 and turned 90° about Z ends at (0, 2, 0).
        let m = mat_mul(&rotate_z(90.0), &scale([2.0, 2.0, 2.0]));
        let p = apply(&m, [1.0, 0.0, 0.0]);
        assert!((p[0]).abs() < 1e-9 && (p[1] - 2.0).abs() < 1e-9);
    }

    #[test]
    fn model_up_maps_to_scene_up() {
        // +Y in model space is up; scene space has Y down.
        let p = apply(&model_to_scene(), [0.0, 10.0, 0.0]);
        assert!((p[1] + 10.0).abs() < 1e-9);
    }

    #[test]
    fn inverse_of_identity_is_identity() {
        let i = inv3([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]).expect("invertible");
        assert_eq!(i, [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
    }
}

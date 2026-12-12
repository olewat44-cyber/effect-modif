//! The 3D Studio primitives: cube, sphere, plane, cylinder, cone and torus as triangle meshes
//! with per-vertex normals, in **model space** (+Y up, +Z towards the viewer, centred on the
//! origin, measured in composition pixels).
//!
//! The meshes are built here rather than imported from `effectcraft-model` because the effects
//! crate sits below it in the workspace layering (`cargo xtask layers`); they are parametric and
//! small, and the renderer only needs positions, normals and indices.

use std::sync::{Arc, Mutex};

use super::math::V3;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Kind {
    #[default]
    Cube,
    Sphere,
    Plane,
    Cylinder,
    Cone,
    Torus,
}

impl Kind {
    pub const ALL: [Kind; 6] = [Kind::Cube, Kind::Sphere, Kind::Plane, Kind::Cylinder, Kind::Cone, Kind::Torus];
    pub fn label(self) -> &'static str {
        match self {
            Kind::Cube => "Cube",
            Kind::Sphere => "Sphere",
            Kind::Plane => "Plane",
            Kind::Cylinder => "Cylinder",
            Kind::Cone => "Cone",
            Kind::Torus => "Torus",
        }
    }
    pub fn index(self) -> u32 {
        Kind::ALL.iter().position(|k| *k == self).unwrap_or(0) as u32
    }
    pub fn from_index(i: u32) -> Kind {
        Kind::ALL.get(i as usize).copied().unwrap_or_default()
    }
    pub fn from_name(s: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.label().eq_ignore_ascii_case(s.trim()))
    }
    /// Closed shapes hide their back faces; a plane is seen from both sides.
    pub fn double_sided(self) -> bool {
        matches!(self, Kind::Plane)
    }
}

/// Dimensions (composition pixels) and tessellation of a primitive.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    pub size: [f64; 3],
    pub radius: f64,
    pub tube: f64,
    pub height: f64,
    pub segments: u32,
    pub rings: u32,
}

impl Default for Params {
    fn default() -> Self {
        Params { size: [300.0; 3], radius: 150.0, tube: 50.0, height: 300.0, segments: 48, rings: 24 }
    }
}

/// A triangle mesh in model space.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub pos: Vec<V3>,
    pub nrm: Vec<V3>,
    pub idx: Vec<u32>,
    /// Axis-aligned bounds in model space, filled by [`mesh`]; used for camera culling.
    pub min: V3,
    pub max: V3,
}

impl Mesh {
    pub fn triangles(&self) -> usize {
        self.idx.len() / 3
    }
    fn vert(&mut self, p: V3, n: V3) -> u32 {
        self.pos.push(p);
        self.nrm.push(n);
        (self.pos.len() - 1) as u32
    }
    fn tri(&mut self, a: u32, b: u32, c: u32) {
        self.idx.extend([a, b, c]);
    }
    fn quad(&mut self, a: u32, b: u32, c: u32, d: u32) {
        self.tri(a, b, c);
        self.tri(a, c, d);
    }
}

const TAU: f64 = std::f64::consts::TAU;
const PI: f64 = std::f64::consts::PI;

/// Build the mesh of `kind`. Tessellation is clamped to 3..=128 segments and 2..=64 rings so a
/// hostile or animated value cannot ask for an unbounded mesh.
pub fn mesh(kind: Kind, pr: &Params) -> Mesh {
    let seg = pr.segments.clamp(3, 128);
    let rings = pr.rings.clamp(2, 64);
    let mut m = Mesh::default();
    match kind {
        Kind::Cube => {
            let [w, h, d] = pr.size.map(|v| v.abs() * 0.5);
            // (normal, u axis, v axis) per face.
            let faces: [([f64; 3], [f64; 3], [f64; 3]); 6] = [
                ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
                ([0.0, 0.0, -1.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
                ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
                ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
                ([0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
                ([0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
            ];
            let half = [w, h, d];
            for (n, u, v) in faces {
                let at = |su: f64, sv: f64| -> V3 { [0, 1, 2].map(|k| (n[k] + u[k] * su + v[k] * sv) * half[k]) };
                let i0 = m.vert(at(-1.0, -1.0), n);
                let i1 = m.vert(at(1.0, -1.0), n);
                let i2 = m.vert(at(1.0, 1.0), n);
                let i3 = m.vert(at(-1.0, 1.0), n);
                // Wound counter-clockwise seen from outside: (i0, i1, i2, i3) when u × v points
                // along +n, the other way round otherwise.
                let outward = super::math::dot(super::math::cross(u, v), n) > 0.0;
                if outward {
                    m.quad(i0, i1, i2, i3);
                } else {
                    m.quad(i0, i3, i2, i1);
                }
            }
        }
        Kind::Plane => {
            let (w, h) = (pr.size[0].abs() * 0.5, pr.size[1].abs() * 0.5);
            let n = [0.0, 0.0, 1.0];
            let i0 = m.vert([-w, -h, 0.0], n);
            let i1 = m.vert([w, -h, 0.0], n);
            let i2 = m.vert([w, h, 0.0], n);
            let i3 = m.vert([-w, h, 0.0], n);
            m.quad(i0, i1, i2, i3);
        }
        Kind::Sphere => {
            let r = pr.radius.abs();
            for j in 0..=rings {
                let th = PI * j as f64 / rings as f64;
                let (st, ct) = if j == 0 {
                    (0.0, 1.0)
                } else if j == rings {
                    (0.0, -1.0)
                } else {
                    th.sin_cos()
                };
                for i in 0..=seg {
                    let ph = TAU * (i % seg) as f64 / seg as f64;
                    let n = [st * ph.sin(), ct, st * ph.cos()];
                    m.vert([n[0] * r, n[1] * r, n[2] * r], n);
                }
            }
            let row = seg + 1;
            for j in 0..rings {
                for i in 0..seg {
                    let a = j * row + i;
                    let (b, c, d) = (a + row, a + row + 1, a + 1);
                    if j != 0 {
                        m.tri(a, b, d);
                    }
                    if j != rings - 1 {
                        m.tri(d, b, c);
                    }
                }
            }
        }
        Kind::Torus => {
            let (rr, tr) = (pr.radius.abs(), pr.tube.abs());
            for j in 0..=rings {
                let v = TAU * (j % rings) as f64 / rings as f64;
                for i in 0..=seg {
                    let u = TAU * (i % seg) as f64 / seg as f64;
                    // The ring lies in the XZ plane, so +Y is the hole's axis.
                    let (cu, su, cv, sv) = (u.cos(), u.sin(), v.cos(), v.sin());
                    let n = [cv * su, sv, cv * cu];
                    let p = [(rr + tr * cv) * su, tr * sv, (rr + tr * cv) * cu];
                    m.vert(p, n);
                }
            }
            let row = seg + 1;
            for j in 0..rings {
                for i in 0..seg {
                    let a = j * row + i;
                    m.quad(a, a + 1, a + row + 1, a + row);
                }
            }
        }
        Kind::Cylinder | Kind::Cone => {
            let r = pr.radius.abs();
            let h = pr.height.abs() * 0.5;
            let top_r = if kind == Kind::Cone { 0.0 } else { r };
            // The cone's side normal tilts with its slope.
            let (ny, nk) = {
                let s = (r - top_r) / (2.0 * h).max(1e-6);
                let l = (1.0 + s * s).sqrt();
                (s / l, 1.0 / l)
            };
            let base = m.pos.len() as u32;
            for i in 0..=seg {
                let a = TAU * (i % seg) as f64 / seg as f64;
                let (s, c) = a.sin_cos();
                let n = [s * nk, ny, c * nk];
                m.vert([s * top_r, h, c * top_r], n);
                m.vert([s * r, -h, c * r], n);
            }
            for i in 0..seg {
                let t0 = base + 2 * i;
                let (b0, t1, b1) = (t0 + 1, t0 + 2, t0 + 3);
                if kind == Kind::Cone {
                    m.tri(t0, b0, b1);
                } else {
                    m.quad(t0, b0, b1, t1);
                }
            }
            // Caps.
            let caps: &[(f64, f64)] = if kind == Kind::Cone { &[(-1.0, r)] } else { &[(1.0, r), (-1.0, r)] };
            for &(side, rad) in caps {
                let n = [0.0, side, 0.0];
                let c = m.vert([0.0, h * side, 0.0], n);
                let first = m.pos.len() as u32;
                for i in 0..=seg {
                    let a = TAU * (i % seg) as f64 / seg as f64;
                    let (s, co) = a.sin_cos();
                    m.vert([s * rad, h * side, co * rad], n);
                }
                for i in 0..seg {
                    let (p0, p1) = (first + i, first + i + 1);
                    if side > 0.0 {
                        m.tri(c, p0, p1);
                    } else {
                        m.tri(c, p1, p0);
                    }
                }
            }
        }
    }
    // Model-space bounds for the renderer's camera culling (built once per cached mesh).
    if let Some(first) = m.pos.first() {
        m.min = *first;
        m.max = *first;
        for p in &m.pos[1..] {
            for k in 0..3 {
                m.min[k] = m.min[k].min(p[k]);
                m.max[k] = m.max[k].max(p[k]);
            }
        }
    }
    m
}

/// Cache of built meshes, keyed by shape and tessellation: every frame of every object of the
/// same shape reuses one mesh (16 entries is enough for the objects one scene edits at a time).
struct Cache {
    entries: Vec<(u64, Arc<Mesh>)>,
}

static CACHE: Mutex<Cache> = Mutex::new(Cache { entries: Vec::new() });

fn hash_bits(h: &mut u64, v: f64) {
    *h ^= v.to_bits();
    *h = h.wrapping_mul(0x0100_0000_01b3);
}

fn hash_u32(h: &mut u64, v: u32) {
    *h ^= u64::from(v);
    *h = h.wrapping_mul(0x0100_0000_01b3);
}

/// The mesh of a primitive, built once per distinct shape, size and tessellation.
pub fn mesh_for(kind: Kind, pr: &Params) -> Arc<Mesh> {
    let mut key = 0xcbf2_9ce4_8422_2325u64;
    hash_u32(&mut key, kind.index());
    for v in [pr.size[0], pr.size[1], pr.size[2], pr.radius, pr.tube, pr.height] {
        hash_bits(&mut key, v);
    }
    hash_u32(&mut key, pr.segments.clamp(3, 128));
    hash_u32(&mut key, pr.rings.clamp(2, 64));
    if let Ok(c) = CACHE.lock()
        && let Some((_, mesh)) = c.entries.iter().find(|(k, _)| *k == key)
    {
        return mesh.clone();
    }
    let mesh = Arc::new(mesh(kind, pr));
    if let Ok(mut c) = CACHE.lock() {
        c.entries.push((key, mesh.clone()));
        if c.entries.len() > 16 {
            c.entries.remove(0);
        }
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_primitive_has_triangles_and_matching_normals() {
        for kind in Kind::ALL {
            let m = mesh(kind, &Params::default());
            assert!(!m.idx.is_empty(), "{kind:?} has triangles");
            assert_eq!(m.pos.len(), m.nrm.len(), "{kind:?} normals");
            assert_eq!(m.idx.len() % 3, 0, "{kind:?} triangles");
            assert!(m.idx.iter().all(|i| (*i as usize) < m.pos.len()), "{kind:?} indices");
            for n in &m.nrm {
                assert!((super::super::math::len(*n) - 1.0).abs() < 1e-6, "{kind:?} unit normals");
            }
        }
    }

    #[test]
    fn the_sphere_is_centred_on_the_origin() {
        let m = mesh(Kind::Sphere, &Params::default());
        let r = 150.0;
        for p in &m.pos {
            assert!((super::super::math::len(*p) - r).abs() < 1e-6, "on the sphere: {p:?}");
        }
    }
}

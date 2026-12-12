//! A small software rasteriser for the 3D Studio effect: perspective (or orthographic)
//! projection, near-plane clipping, a per-sample depth buffer, 2×2 supersampling when asked,
//! and a metallic-roughness shading model (Lambert diffuse with a GGX/Smith/Schlick specular,
//! ambient hemisphere and emission) in linear light, written back as premultiplied sRGB.
//!
//! The camera is a 3×4 matrix (rows X, Y, W) from scene space (effect-space pixels, +Y down,
//! +Z away from the viewer) to effect-space pixels, which is exactly the form the composition
//! camera reaches an effect in (`EffectHost::comp_scene`). A preview camera of the editor is
//! built in the same form, so the final render and the editor preview share one rasteriser.

use std::sync::{Arc, Mutex};

use super::math::{self, V3};
use super::mesh;
use super::scene::{Material, Scene};

/// A projection from scene space to effect-space pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// Rows X, Y, W: `[x, y, z, 1]` columns.
    pub m: [[f64; 4]; 3],
    /// Added after the perspective divide (the composition camera already includes the comp
    /// origin, so it adds nothing).
    pub offset: [f64; 2],
    /// Where the camera is in scene space (for reflections and shading).
    pub eye: V3,
    /// X and Y are already pixels (no look-at distance): an orthographic view.
    pub ortho: bool,
}

impl Camera {
    /// The composition camera, as `EffectHost::comp_scene` hands it over (`camera` is None on the
    /// host when it knows no camera, so callers fall back to [`Camera::perspective`]).
    pub fn from_comp(m: &[[f64; 4]; 3]) -> Camera {
        let a: [[f64; 3]; 3] = std::array::from_fn(|i| [m[i][0], m[i][1], m[i][2]]);
        let eye = match math::inv3(a) {
            Some(inv) => {
                let t = [-m[0][3], -m[1][3], -m[2][3]];
                std::array::from_fn(|i| (0..3).map(|k| inv[i][k] * t[k]).sum())
            }
            None => [0.0, 0.0, -1e9],
        };
        Camera { m: *m, offset: [0.0, 0.0], eye, ortho: false }
    }

    /// A camera at `eye` looking at `target`, `width` pixels of frame and a vertical field of
    /// view of `fov` degrees. Scene space has Y down, so the up hint is `[0, -1, 0]`.
    pub fn perspective(eye: V3, target: V3, fov: f64, width: f64, height: f64) -> Camera {
        let forward = math::norm(math::sub(target, eye));
        let world_up = [0.0, -1.0, 0.0];
        let mut right = math::cross(forward, world_up);
        if math::len(right) < 1e-6 {
            // Looking straight up or down: any horizontal right will do.
            right = math::cross(forward, [0.0, 0.0, 1.0]);
        }
        let right = math::norm(right);
        let up = math::cross(right, forward);
        let focal = (height * 0.5) / (fov.clamp(1.0, 170.0).to_radians() * 0.5).tan();
        let mut m = [[0.0; 4]; 3];
        for k in 0..3 {
            m[0][k] = focal * right[k];
            m[1][k] = -focal * up[k];
            m[2][k] = forward[k];
        }
        m[0][3] = -focal * math::dot(right, eye);
        m[1][3] = focal * math::dot(up, eye);
        m[2][3] = -math::dot(forward, eye);
        Camera { m, offset: [width * 0.5, height * 0.5], eye, ortho: false }
    }

    /// An orthographic camera: `zoom` effect-space pixels per scene pixel.
    pub fn orthographic(eye: V3, target: V3, zoom: f64, width: f64, height: f64) -> Camera {
        let forward = math::norm(math::sub(target, eye));
        let mut right = math::cross(forward, [0.0, -1.0, 0.0]);
        if math::len(right) < 1e-6 {
            right = math::cross(forward, [0.0, 0.0, 1.0]);
        }
        let right = math::norm(right);
        let up = math::cross(right, forward);
        let z = zoom.max(1e-6);
        let mut m = [[0.0; 4]; 3];
        for k in 0..3 {
            m[0][k] = z * right[k];
            m[1][k] = -z * up[k];
            m[2][k] = forward[k];
        }
        m[0][3] = -z * math::dot(right, eye);
        m[1][3] = z * math::dot(up, eye);
        m[2][3] = -math::dot(forward, eye);
        Camera { m, offset: [width * 0.5, height * 0.5], eye, ortho: true }
    }

    /// Depth of a point along the view direction.
    fn depth(&self, p: V3) -> f64 {
        self.m[2][0] * p[0] + self.m[2][1] * p[1] + self.m[2][2] * p[2] + self.m[2][3]
    }

    /// Where a scene point lands in effect-space pixels, and its depth.
    pub fn project(&self, p: V3) -> Option<([f64; 2], f64)> {
        let w = self.depth(p);
        let x = self.m[0][0] * p[0] + self.m[0][1] * p[1] + self.m[0][2] * p[2] + self.m[0][3];
        let y = self.m[1][0] * p[0] + self.m[1][1] * p[1] + self.m[1][2] * p[2] + self.m[1][3];
        if self.ortho {
            return Some(([x + self.offset[0], y + self.offset[1]], w));
        }
        if w <= 1e-6 || w.is_nan() {
            return None;
        }
        Some(([x / w + self.offset[0], y / w + self.offset[1]], w))
    }
}

/// Effect-space pixels → output pixels of the image being rendered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub scale: f64,
    pub offset: [f64; 2],
}

/// What to draw and how.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// Samples per axis (1 or 2).
    pub aa: u32,
    /// `None` = transparent background.
    pub background: Option<[f64; 3]>,
    pub ambient: f64,
    pub light: V3,
    pub light_intensity: f64,
    /// Draw the viewport grid on the `y = 0` ground plane (an editor aid; the final render leaves it
    /// off).
    pub grid: bool,
    /// Interaction preview: use a cheaper shading model (no specular) so the viewport stays
    /// responsive at full resolution. Never set for the final render.
    pub fast_shading: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options { aa: 1, background: None, ambient: 0.25, light: [0.4, -0.6, -0.7], light_intensity: 1.0, grid: false, fast_shading: false }
    }
}

/// A vertex in scene space, with its model-space normal.
#[derive(Clone, Copy, Debug)]
struct Vertex {
    p: V3,
    n: V3,
    /// 1-based index into the scene's objects (0 = background).
    id: u32,
}

/// Render `scene` through `camera` into a `w` × `h` image. Returns premultiplied sRGB pixels
/// (row-major) and, per pixel, the 1-based index of the object drawn there (0 = background).
pub fn render(scene: &Scene, camera: &Camera, screen: &Screen, w: u32, h: u32, opts: &Options) -> (Vec<[f32; 4]>, Vec<u32>) {
    let (w, h) = (w.max(1) as usize, h.max(1) as usize);
    let aa = opts.aa.clamp(1, 2) as usize;
    let samples = aa * aa;
    let mut color = vec![[0.0f32; 4]; w * h];
    // Weighted alpha of the samples that reached each pixel (material opacity, not just coverage).
    let mut cover = vec![0.0f32; w * h];
    let mut ids = vec![0u32; w * h];
    let mut depth = vec![f32::INFINITY; w * h * samples];
    // Every object's vertices in scene space, in draw order.
    let mut verts: Vec<Vertex> = vec![];
    let mut draw: Vec<(std::sync::Arc<mesh::Mesh>, Material, usize)> = vec![];
    for (oi, object) in scene.objects.iter().enumerate() {
        if !object.visible {
            continue;
        }
        let world = scene.world_matrix(object);
        let mesh = mesh::mesh_for(object.kind, &object.params);
        // Skip objects whose model-space bounds are completely outside the viewport. The test is
        // conservative: any corner behind the camera keeps the object, so nothing near an edge
        // or behind the near plane is dropped.
        if culled(camera, &world, mesh.min, mesh.max, screen, (w, h)) {
            continue;
        }
        let mat = scene.material_for(object);
        let at = verts.len();
        for (p, n) in mesh.pos.iter().zip(mesh.nrm.iter()) {
            verts.push(Vertex { p: math::apply(&world, *p), n: math::norm(math::apply_dir(&world, *n)), id: oi as u32 + 1 });
        }
        draw.push((mesh, mat, at));
    }
    for (mesh, mat, at) in &draw {
        for t in mesh.idx.as_chunks::<3>().0 {
            let (a, b, c) = (verts[at + t[0] as usize], verts[at + t[1] as usize], verts[at + t[2] as usize]);
            draw_triangle(&[a, b, c], mat, camera, screen, &mut color, &mut depth, &mut cover, &mut ids, (w, h), aa, opts);
        }
    }
    // Resolve the samples and encode.
    let bg = opts.background.map(|c| [math::srgb_to_linear(c[0]), math::srgb_to_linear(c[1]), math::srgb_to_linear(c[2])]);
    let inv = 1.0 / samples as f32;
    let mut out = vec![[0.0f32; 4]; w * h];
    for (i, c) in color.iter().enumerate() {
        let n = cover[i];
        let a = (n * inv).clamp(0.0, 1.0);
        let mut lin = [0.0f64; 3];
        if n > 0.0 {
            let k = 1.0 / n;
            for ch in 0..3 {
                lin[ch] = f64::from(c[ch] * k);
            }
        }
        if let Some(b) = bg {
            for (ch, v) in lin.iter_mut().enumerate() {
                *v = *v * f64::from(a) + b[ch] * f64::from(1.0 - a);
            }
        }
        let alpha = if bg.is_some() { 1.0 } else { a };
        let mut px = [0.0f32; 4];
        for ch in 0..3 {
            px[ch] = math::linear_to_srgb(lin[ch]) as f32;
        }
        px[3] = alpha;
        // Premultiplied, as the effect buffer expects.
        px[0] *= alpha;
        px[1] *= alpha;
        px[2] *= alpha;
        out[i] = px;
    }
    if opts.grid {
        draw_grid(&mut out, camera, screen, (w, h));
    }
    (out, ids)
}

/// True when every model-space bound corner projects outside the viewport. Any corner behind
/// the camera returns false (keep), so the test never hides a partially visible object.
fn culled(camera: &Camera, world: &math::M4, min: V3, max: V3, screen: &Screen, (w, h): (usize, usize)) -> bool {
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for i in 0..8 {
        let c = [if i & 1 == 0 { min[0] } else { max[0] }, if i & 2 == 0 { min[1] } else { max[1] }, if i & 4 == 0 { min[2] } else { max[2] }];
        // A corner behind the camera means the bounding box may still cross the near plane.
        let Some((s, _)) = camera.project(math::apply(world, c)) else { return false };
        let x = s[0] * screen.scale + screen.offset[0];
        let y = s[1] * screen.scale + screen.offset[1];
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }
    max_x < 0.0 || min_x > w as f64 || max_y < 0.0 || min_y > h as f64
}

/// Cached world-space grid segments for one step size. The set only changes when the adaptive
/// step changes (zoom), so orbit and pan reuse it instead of rebuilding the lines each frame.
static GRID_CACHE: Mutex<Option<(u64, Arc<Vec<(V3, V3, bool, u8)>>)>> = Mutex::new(None);

/// The grid's line segments (start, end, major, axis) for `step`. `axis` is 0 = none, 1 = X axis
/// (red), 2 = Z axis (blue).
fn grid_segments(step: f64) -> Arc<Vec<(V3, V3, bool, u8)>> {
    let key = step.to_bits();
    if let Ok(c) = GRID_CACHE.lock()
        && let Some((k, segs)) = c.as_ref()
        && *k == key
    {
        return segs.clone();
    }
    let n = 30;
    let e = f64::from(n) * step;
    let mut segs = Vec::with_capacity((2 * n as usize + 1) * 2);
    for k in -n..=n {
        let t = f64::from(k) * step;
        // Major lines every fifth step stay visible; the two centre axes are the brightest.
        let major = k == 0 || k % 5 == 0;
        // Ground plane is Y = 0 (X-Z plane). Lines of constant X vary Z (X axis = red when k == 0).
        segs.push(([t, 0.0, -e], [t, 0.0, e], major, if k == 0 { 1 } else { 0 }));
        // Lines of constant Z vary X (Z axis = blue when k == 0).
        segs.push(([-e, 0.0, t], [e, 0.0, t], major, if k == 0 { 2 } else { 0 }));
    }
    let segs = Arc::new(segs);
    if let Ok(mut c) = GRID_CACHE.lock() {
        *c = Some((key, segs.clone()));
    }
    segs
}

/// Draw the editor's grid: lines on the `y = 0` ground plane, only into pixels nothing was drawn on (so
/// it reads as the ground grid behind the scene without touching the objects).
fn draw_grid(out: &mut [[f32; 4]], camera: &Camera, screen: &Screen, (w, h): (usize, usize)) {
    // Adaptive step so the grid stays usable at different zoom levels.
    let sp = screen.scale.max(1e-6);
    let mut step = 100.0f64;
    while step * sp < 40.0 {
        step *= 10.0;
    }
    while step * sp > 400.0 {
        step /= 10.0;
    }
    // axis: 0 = none, 1 = X axis (red), 2 = Z axis (blue)
    let mut line = |a: V3, b: V3, major: bool, axis: u8| {
        let Some((a, b)) = clip_line(camera, a, b) else { return };
        let px = |p: V3| camera.project(p).map(|(s, _)| [s[0] * screen.scale + screen.offset[0], s[1] * screen.scale + screen.offset[1]]);
        let (Some(pa), Some(pb)) = (px(a), px(b)) else { return };
        let (r, g, bcol, al) = if axis == 1 {
            (0.95f32, 0.35f32, 0.35f32, 0.75f32)
        } else if axis == 2 {
            (0.35f32, 0.55f32, 0.95f32, 0.75f32)
        } else if major {
            (0.75f32, 0.75f32, 0.78f32, 0.55f32)
        } else {
            (0.40f32, 0.40f32, 0.42f32, 0.35f32)
        };
        let dx = pb[0] - pa[0];
        let dy = pb[1] - pa[1];
        let steps = dx.abs().max(dy.abs()).ceil().clamp(1.0, 8192.0) as usize;
        for i in 0..=steps {
            let t = i as f64 / steps as f64;
            let x = (pa[0] + dx * t).floor();
            let y = (pa[1] + dy * t).floor();
            if x < 0.0 || y < 0.0 || x >= w as f64 || y >= h as f64 {
                continue;
            }
            let idx = y as usize * w + x as usize;
            if out[idx][3] > 0.0 {
                continue;
            }
            out[idx] = [r * al, g * al, bcol * al, al];
        }
    };
    for (a, b, major, axis) in grid_segments(step).iter().copied() {
        line(a, b, major, axis);
    }
}

/// Cut a scene-space segment at the camera plane (`W > 0`); `None` if it is entirely behind.
fn clip_line(camera: &Camera, a: V3, b: V3) -> Option<(V3, V3)> {
    if camera.ortho {
        return Some((a, b));
    }
    let w = |p: V3| camera.m[2][0] * p[0] + camera.m[2][1] * p[1] + camera.m[2][2] * p[2] + camera.m[2][3];
    let (wa, wb) = (w(a), w(b));
    let near = 1e-6;
    match (wa > near, wb > near) {
        (true, true) => Some((a, b)),
        (false, false) => None,
        (true, false) => {
            let t = (near - wa) / (wb - wa);
            Some((a, math::lerp(a, b, t)))
        }
        (false, true) => {
            let t = (near - wa) / (wb - wa);
            Some((math::lerp(a, b, t), b))
        }
    }
}

/// Clip a triangle against the camera's near plane (`W > 0`), then rasterise it sample by sample.
#[allow(clippy::too_many_arguments)]
fn draw_triangle(
    tri: &[Vertex; 3],
    mat: &Material,
    camera: &Camera,
    screen: &Screen,
    color: &mut [[f32; 4]],
    depth: &mut [f32],
    cover: &mut [f32],
    ids: &mut [u32],
    size: (usize, usize),
    aa: usize,
    opts: &Options,
) {
    // Clip in scene space against W = 0 (the camera plane); perspective only.
    let mut poly: Vec<Vertex> = Vec::with_capacity(4);
    if camera.ortho {
        poly.extend_from_slice(tri);
    } else {
        let w_of = |v: &Vertex| camera.m[2][0] * v.p[0] + camera.m[2][1] * v.p[1] + camera.m[2][2] * v.p[2] + camera.m[2][3];
        let w: Vec<f64> = tri.iter().map(w_of).collect();
        let near = 1e-6;
        for i in 0..3 {
            let j = (i + 1) % 3;
            let (wi, wj) = (w[i], w[j]);
            if wi > near {
                poly.push(tri[i]);
            }
            if (wi > near) != (wj > near) {
                let t = (near - wi) / (wj - wi);
                poly.push(Vertex { p: math::lerp(tri[i].p, tri[j].p, t), n: math::lerp(tri[i].n, tri[j].n, t), id: tri[i].id });
            }
        }
    }
    if poly.len() < 3 {
        return;
    }
    for k in 1..poly.len() - 1 {
        let fan = [poly[0], poly[k], poly[k + 1]];
        raster(&fan, mat, camera, screen, color, depth, cover, ids, size, aa, opts);
    }
}

/// One clipped triangle (scene-space vertices) into the buffers.
#[allow(clippy::too_many_arguments)]
fn raster(
    vs: &[Vertex; 3],
    mat: &Material,
    camera: &Camera,
    screen: &Screen,
    color: &mut [[f32; 4]],
    depth: &mut [f32],
    cover: &mut [f32],
    ids: &mut [u32],
    (w, h): (usize, usize),
    aa: usize,
    opts: &Options,
) {
    // Screen positions and 1/W per vertex.
    let mut sx = [0.0f64; 3];
    let mut sy = [0.0f64; 3];
    let mut inv_w = [0.0f64; 3];
    for i in 0..3 {
        let wv = camera.depth(vs[i].p);
        if !camera.ortho && (wv <= 1e-6 || wv.is_nan()) {
            return;
        }
        let x = camera.m[0][0] * vs[i].p[0] + camera.m[0][1] * vs[i].p[1] + camera.m[0][2] * vs[i].p[2] + camera.m[0][3];
        let y = camera.m[1][0] * vs[i].p[0] + camera.m[1][1] * vs[i].p[1] + camera.m[1][2] * vs[i].p[2] + camera.m[1][3];
        let (ex, ey) = if camera.ortho { (x + camera.offset[0], y + camera.offset[1]) } else { (x / wv + camera.offset[0], y / wv + camera.offset[1]) };
        sx[i] = ex * screen.scale + screen.offset[0];
        sy[i] = ey * screen.scale + screen.offset[1];
        inv_w[i] = if camera.ortho { 1.0 } else { 1.0 / wv };
    }
    let area = (sx[1] - sx[0]) * (sy[2] - sy[0]) - (sx[2] - sx[0]) * (sy[1] - sy[0]);
    if !area.is_finite() || area.abs() < 1e-12 {
        return;
    }
    let min_x = sx.iter().copied().fold(f64::INFINITY, f64::min).floor();
    let max_x = sx.iter().copied().fold(f64::NEG_INFINITY, f64::max).ceil();
    let min_y = sy.iter().copied().fold(f64::INFINITY, f64::min).floor();
    let max_y = sy.iter().copied().fold(f64::NEG_INFINITY, f64::max).ceil();
    if !(min_x.is_finite() && min_y.is_finite() && max_x.is_finite() && max_y.is_finite()) {
        return;
    }
    let x0 = (min_x.max(0.0) as usize).min(w);
    let x1 = (max_x.max(0.0) as usize).min(w);
    let y0 = (min_y.max(0.0) as usize).min(h);
    let y1 = (max_y.max(0.0) as usize).min(h);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let step = 1.0 / aa as f64;
    for py in y0..y1 {
        for px in x0..x1 {
            for si in 0..aa {
                for sj in 0..aa {
                    let fx = px as f64 + (si as f64 + 0.5) * step;
                    let fy = py as f64 + (sj as f64 + 0.5) * step;
                    // Barycentric coordinates in screen space.
                    let (b0, b1, b2) = bary([sx[0], sy[0]], [sx[1], sy[1]], [sx[2], sy[2]], [fx, fy], area);
                    if b0 < 0.0 || b1 < 0.0 || b2 < 0.0 {
                        continue;
                    }
                    let iw = b0 * inv_w[0] + b1 * inv_w[1] + b2 * inv_w[2];
                    if iw <= 0.0 || iw.is_nan() {
                        continue;
                    }
                    let di = (py * w + px) * aa * aa + si * aa + sj;
                    if iw <= f64::from(depth[di]) {
                        continue;
                    }
                    depth[di] = iw as f32;
                    let wp = |k: usize| {
                        // Perspective-correct attributes (orthographic weights are already affine).
                        if camera.ortho {
                            b0 * vs[0].p[k] + b1 * vs[1].p[k] + b2 * vs[2].p[k]
                        } else {
                            (b0 * vs[0].p[k] * inv_w[0] + b1 * vs[1].p[k] * inv_w[1] + b2 * vs[2].p[k] * inv_w[2]) / iw
                        }
                    };
                    let wn = |k: usize| {
                        if camera.ortho {
                            b0 * vs[0].n[k] + b1 * vs[1].n[k] + b2 * vs[2].n[k]
                        } else {
                            (b0 * vs[0].n[k] * inv_w[0] + b1 * vs[1].n[k] * inv_w[1] + b2 * vs[2].n[k] * inv_w[2]) / iw
                        }
                    };
                    let p = [wp(0), wp(1), wp(2)];
                    let n = math::norm([wn(0), wn(1), wn(2)]);
                    let rgb = shade(mat, p, n, camera.eye, opts);
                    let a = mat.opacity.clamp(0.0, 1.0);
                    let idx = py * w + px;
                    cover[idx] += a as f32;
                    let c = &mut color[idx];
                    c[0] += rgb[0] as f32 * a as f32;
                    c[1] += rgb[1] as f32 * a as f32;
                    c[2] += rgb[2] as f32 * a as f32;
                    ids[idx] = vs[0].id;
                }
            }
        }
    }
}

/// Barycentric coordinates of `p` in the triangle `a, b, c`, given its signed `area`.
fn bary(a: [f64; 2], b: [f64; 2], c: [f64; 2], p: [f64; 2], area: f64) -> (f64, f64, f64) {
    let l0 = ((b[0] - p[0]) * (c[1] - p[1]) - (c[0] - p[0]) * (b[1] - p[1])) / area;
    let l1 = ((c[0] - p[0]) * (a[1] - p[1]) - (a[0] - p[0]) * (c[1] - p[1])) / area;
    (l0, l1, 1.0 - l0 - l1)
}

/// Metallic-roughness shading of one sample, linear light 0..1.
fn shade(mat: &Material, p: V3, n: V3, eye: V3, opts: &Options) -> [f64; 3] {
    let base = [math::srgb_to_linear(mat.base[0]), math::srgb_to_linear(mat.base[1]), math::srgb_to_linear(mat.base[2])];
    let mut nn = math::norm(n);
    let v = math::norm(math::sub(eye, p));
    // Two-sided: a face seen from behind is lit on that side.
    if math::dot(nn, v) < 0.0 {
        nn = math::mul(nn, -1.0);
    }
    let l = opts.light;
    let ndl = math::dot(nn, l).max(0.0);
    let up = math::dot(nn, [0.0, -1.0, 0.0]).max(0.0);
    // Interaction preview: Lambert diffuse plus ambient and emission only. This skips the GGX /
    // Smith / Schlick specular, the most expensive part per sample, but keeps every object and
    // the grid visible. The full model returns after the drag ends.
    if opts.fast_shading {
        let mut out = [0.0f64; 3];
        for ch in 0..3 {
            let diffuse = base[ch] / std::f64::consts::PI;
            let key = diffuse * ndl * opts.light_intensity;
            let ambient = opts.ambient * base[ch] * (0.55 + 0.45 * up);
            let emission = if mat.emission_strength > 0.0 { math::srgb_to_linear(mat.emission[ch]) * mat.emission_strength } else { 0.0 };
            out[ch] = (key + ambient + emission).clamp(0.0, 1.0);
        }
        return out;
    }
    let ndv = math::dot(nn, v).max(1e-3);
    let h = math::norm(math::add(l, v));
    let ndh = math::dot(nn, h).max(0.0);
    let rough = mat.roughness.clamp(0.02, 1.0);
    let alpha = rough * rough;
    let a2 = alpha * alpha;
    let den = ndh * ndh * (a2 - 1.0) + 1.0;
    let d = a2 / (std::f64::consts::PI * den * den);
    let k = alpha * 0.5;
    let gv = ndv / (ndv * (1.0 - k) + k);
    let gl = ndl / (ndl * (1.0 - k) + k);
    let mut out = [0.0f64; 3];
    for ch in 0..3 {
        let f0 = 0.04 * (1.0 - mat.metallic) + base[ch] * mat.metallic;
        let f = f0 + (1.0 - f0) * (1.0 - ndv).powi(5);
        let spec = d * gv * gl * f / (4.0 * ndv * ndl).max(1e-4);
        let kd = (1.0 - f) * (1.0 - mat.metallic);
        let diffuse = kd * base[ch] / std::f64::consts::PI;
        let key = (diffuse + spec) * ndl * opts.light_intensity;
        // Hemisphere ambient: brighter above, dimmer below.
        let up = math::dot(nn, [0.0, -1.0, 0.0]).max(0.0);
        let ambient = opts.ambient * base[ch] * (0.55 + 0.45 * up);
        let emission = if mat.emission_strength > 0.0 { math::srgb_to_linear(mat.emission[ch]) * mat.emission_strength } else { 0.0 };
        out[ch] = (key + ambient + emission).clamp(0.0, 1.0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::scene::{Material, Object, Scene};

    fn cube_scene() -> Scene {
        Scene {
            objects: vec![Object {
                uid: 7,
                name: "Cube 1".into(),
                visible: true,
                position: [0.0, 0.0, 0.0],
                rotation: [0.0; 3],
                scale: [100.0; 3],
                kind: mesh::Kind::Cube,
                params: mesh::Params::default(),
                parent: 0,
                material: 3,
            }],
            materials: vec![Material { uid: 3, ..Default::default() }],
            settings: Default::default(),
        }
    }

    #[test]
    fn a_cube_covers_the_middle_of_the_frame() {
        let cam = Camera::perspective([0.0, 0.0, -1000.0], [0.0, 0.0, 0.0], 50.0, 100.0, 100.0);
        let (px, ids) = render(&cube_scene(), &cam, &Screen { scale: 1.0, offset: [0.0, 0.0] }, 100, 100, &Options::default());
        assert_eq!(px.len(), 100 * 100);
        let middle = px[50 * 100 + 50];
        assert!(middle[3] > 0.5, "the cube's front face is drawn at the centre: {middle:?}");
        assert_eq!(ids[50 * 100 + 50], 1, "the object id is written");
        assert_eq!(px[0][3], 0.0, "the corners stay transparent");
    }

    #[test]
    fn hidden_objects_are_not_drawn() {
        let mut scene = cube_scene();
        scene.objects[0].visible = false;
        let cam = Camera::perspective([0.0, 0.0, -1000.0], [0.0, 0.0, 0.0], 50.0, 100.0, 100.0);
        let (px, ids) = render(&scene, &cam, &Screen { scale: 1.0, offset: [0.0, 0.0] }, 64, 64, &Options::default());
        assert!(px.iter().all(|p| p[3] == 0.0), "nothing is drawn");
        assert!(ids.iter().all(|i| *i == 0));
    }

    #[test]
    fn an_opaque_background_fills_the_frame() {
        let cam = Camera::perspective([0.0, 0.0, -1000.0], [0.0, 0.0, 0.0], 50.0, 10.0, 10.0);
        let opts = Options { background: Some([1.0, 0.0, 0.0]), ..Default::default() };
        let (px, _) = render(&Scene::default(), &cam, &Screen { scale: 1.0, offset: [0.0, 0.0] }, 8, 8, &opts);
        assert!(px.iter().all(|p| (p[3] - 1.0).abs() < 1e-6 && p[0] > 0.9), "red everywhere");
    }
}

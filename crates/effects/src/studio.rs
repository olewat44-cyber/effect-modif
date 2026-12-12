//! 3D Studio: an integrated 3D scene on any layer, rendered into the layer through the
//! composition camera.
//!
//! The effect holds its scene as nested property groups (see [`scene`]), so objects, materials,
//! transforms and the effect's own settings save with the project and can be keyframed. Each
//! frame the scene is rasterised on the CPU ([`raster`]) from the primitives of [`mesh`], through
//! the **composition camera** the renderer hands effects (`EffectHost::comp_scene`): moving or
//! animating the comp camera moves the scene, and the effect keeps no render camera of its own.
//!
//! The editor (`3D Studio` in the Effect Controls panel) previews the same scene with its own
//! navigation camera; that camera is temporary and is not stored in the project.
//!
//! Limitations (reported in `3D_STUDIO_STAGE1_REPORT.md`): the render path is the CPU
//! rasteriser, not a wgpu pipeline; there are no shadow maps, textures, environment maps or
//! transparency sorting yet. Shadows, textures and the GPU path are the next stage.

pub mod math;
pub mod mesh;
pub mod perf;
pub mod raster;
pub mod scene;

use effectcraft_keyframe::Value;
use effectcraft_project::ParamUi;
use effectcraft_raster::Image;

use crate::{Buf, EffectCtx, EffectSpec, Params, p, slider};

pub use scene::{Material, Object, Scene};

/// Effect id of 3D Studio.
pub const ID: &str = "ec.3d.studio";

/// Quality options (Effects Controls' Quality popup; the editor's toolbar too).
pub const QUALITY: [&str; 4] = ["Draft", "Low", "Medium", "High"];

/// Background options.
pub const BACKGROUNDS: [&str; 2] = ["Transparent", "Color"];

pub fn specs() -> Vec<EffectSpec> {
    vec![EffectSpec {
        id: ID,
        name: "3D Studio",
        category: "3D",
        params: vec![
            p("quality", "Quality", Value::Enum(2), popup(&QUALITY)),
            p("ambient", "Ambient Light", Value::Scalar(25.0), slider(0.0, 100.0, 0.0, 100.0, 0)),
            p("lightIntensity", "Light Intensity", Value::Scalar(100.0), slider(0.0, 400.0, 0.0, 200.0, 0)),
            p("lightAzimuth", "Light Azimuth", Value::Scalar(40.0), ParamUi::Angle),
            p("lightElevation", "Light Elevation", Value::Scalar(40.0), slider(-90.0, 90.0, -90.0, 90.0, 1)),
            p("background", "Background", Value::Enum(0), popup(&BACKGROUNDS)),
            p("backgroundColor", "Background Color", Value::Color([0.0, 0.0, 0.0, 1.0]), ParamUi::Color),
        ],
        render,
        gpu: false,
        float: true,
    }]
}

fn popup(opts: &[&str]) -> ParamUi {
    ParamUi::Popup { options: opts.iter().map(|s| s.to_string()).collect() }
}

/// Render scale divisor and samples per axis of a quality choice. Draft and Low render fewer
/// pixels than the layer (a big saving on this machine class); Medium and High supersample.
pub fn quality_of(params: &Params) -> (u32, u32) {
    match params.get("quality").map(Value::as_enum).unwrap_or(2) {
        0 => (3, 1),
        1 => (2, 1),
        3 => (1, 2),
        _ => (2, 2),
    }
}

/// The camera the composition camera gives the effect, or the default comp view when the host
/// knows none (a comp without a camera layer still has a view; the host reports it).
pub fn comp_camera(ctx: &EffectCtx, layer_size: [f64; 2]) -> raster::Camera {
    let [lw, lh] = layer_size;
    let lw = lw.max(1.0);
    let lh = lh.max(1.0);
    // The host hands the comp camera over already rebased into this layer's effect space (see
    // `FxHost::comp_scene`). Reject the degenerate cases the engine's preview rejects too: a
    // non-finite matrix, an orthographic camera (its W row is constant, so it carries no depth
    // for the rasteriser) or a camera that does not look at the layer plane. Fall back to the
    // default perspective view instead of drawing nothing.
    if let Some(m) = ctx.env.host.and_then(|h| h.comp_scene()).and_then(|s| s.camera) {
        if m.iter().flatten().all(|v| v.is_finite()) && !(m[2][0].abs() < 1e-12 && m[2][1].abs() < 1e-12 && m[2][2].abs() < 1e-12) {
            let camera = raster::Camera::from_comp(&m);
            let centre = [lw * 0.5, lh * 0.5, 0.0];
            let w = camera.m[2][0] * centre[0] + camera.m[2][1] * centre[1] + camera.m[2][2] * centre[2] + camera.m[2][3];
            if w > 1e-3 {
                return camera;
            }
        }
    }
    let d = lw.max(lh).max(1.0) * 2.0;
    raster::Camera::perspective([lw * 0.5, lh * 0.5, -d], [lw * 0.5, lh * 0.5, 0.0], 50.0, lw, lh)
}

/// The editor's navigation camera: an orbit around `target` (`yaw`/`pitch` in degrees,
/// `distance` in effect-space pixels), in the effect-space pixel frame `width` × `height`.
pub fn view_camera(yaw: f64, pitch: f64, distance: f64, target: math::V3, width: f64, height: f64, ortho: bool) -> raster::Camera {
    let pitch = pitch.clamp(-89.0, 89.0);
    let (sy, cy) = yaw.to_radians().sin_cos();
    let (sp, cp) = pitch.to_radians().sin_cos();
    // Scene space is Y down and +Z away from the viewer, so the view direction at yaw 0,
    // pitch 0 is +Z and the eye sits at -Z (the side the comp camera looks from).
    let forward = [cp * sy, -sp, cp * cy];
    let distance = distance.max(1.0);
    let eye = math::sub(target, math::mul(forward, distance));
    if ortho {
        // About the perspective view's frame height at this distance (40° vertical).
        let zoom = height.max(1.0) / (2.0 * distance * 20.0f64.to_radians().tan());
        raster::Camera::orthographic(eye, target, zoom, width, height)
    } else {
        raster::Camera::perspective(eye, target, 40.0, width, height)
    }
}

fn render(ctx: &EffectCtx, buf: Buf) -> Buf {
    let scene = scene::parse(ctx.params);
    let (bw, bh) = (buf.img.width, buf.img.height);
    if bw == 0 || bh == 0 {
        return buf;
    }
    let (div, aa) = quality_of(ctx.params);
    let iw = bw.div_ceil(div).max(1);
    let ih = bh.div_ceil(div).max(1);
    let camera = comp_camera(ctx, ctx.layer_size);
    let screen = raster::Screen { scale: buf.scale / f64::from(div), offset: [buf.offset[0] / f64::from(div), buf.offset[1] / f64::from(div)] };
    let opts = raster::Options {
        aa,
        background: scene.settings.background,
        ambient: scene.settings.ambient,
        light: scene.settings.light,
        light_intensity: scene.settings.light_intensity,
        grid: false,
        fast_shading: false,
    };
    let (px, _ids) = raster::render(&scene, &camera, &screen, iw, ih, &opts);
    let mut img = Image::new(bw, bh);
    if iw == bw && ih == bh {
        for (dst, src) in img.data.iter_mut().zip(px.iter()) {
            *dst = *src;
        }
        return Buf { img, offset: buf.offset, scale: buf.scale };
    }
    // Upscale the low-quality render: each output pixel samples the internal image bilinearly.
    let src = Image { width: iw, height: ih, data: px };
    let k = f64::from(div);
    let sw = f64::from(iw);
    let sh = f64::from(ih);
    for y in 0..bh {
        for x in 0..bw {
            let sx = ((f64::from(x) + 0.5) / k).clamp(0.0, sw);
            let sy = ((f64::from(y) + 0.5) / k).clamp(0.0, sh);
            img.data[(y * bw + x) as usize] = src.sample_bilinear_clamped(sx, sy);
        }
    }
    Buf { img, offset: buf.offset, scale: buf.scale }
}

/// A rendered editor preview: premultiplied sRGB pixels and the object id per pixel (1-based
/// index into `scene.objects`, 0 for the background).
pub struct Preview {
    pub width: u32,
    pub height: u32,
    pub px: Vec<[f32; 4]>,
    pub ids: Vec<u32>,
}

/// Render a preview of `scene` through `camera`, `screen`-mapped to `w` × `h`.
#[allow(clippy::too_many_arguments)]
pub fn preview(scene: &Scene, camera: &raster::Camera, screen: &raster::Screen, w: u32, h: u32, aa: u32, grid: bool, fast_shading: bool) -> Preview {
    let opts = raster::Options {
        aa,
        background: scene.settings.background,
        ambient: scene.settings.ambient,
        light: scene.settings.light,
        light_intensity: scene.settings.light_intensity,
        grid,
        fast_shading,
    };
    let (px, ids) = raster::render(scene, camera, screen, w, h, &opts);
    Preview { width: w, height: h, px, ids }
}

/// The eight-bit RGBA bytes of a preview (what the editor uploads as a texture).
pub fn preview_rgba(p: &Preview) -> Vec<u8> {
    let mut out = Vec::with_capacity(p.px.len() * 4);
    for c in &p.px {
        for v in c {
            out.push((v.clamp(0.0, 1.0) * 255.0).round() as u8);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quality_choices_get_cheaper_as_they_go_down() {
        let mut params = Params::default();
        params.values.insert("quality".into(), Value::Enum(0));
        assert_eq!(quality_of(&params), (3, 1));
        params.values.insert("quality".into(), Value::Enum(3));
        assert_eq!(quality_of(&params), (1, 2));
    }

    #[test]
    fn an_empty_scene_renders_nothing() {
        let cam = raster::Camera::perspective([0.0, 0.0, -500.0], [0.0, 0.0, 0.0], 50.0, 100.0, 100.0);
        let p = preview(&Scene::default(), &cam, &raster::Screen { scale: 1.0, offset: [0.0, 0.0] }, 16, 16, 1, false, false);
        assert_eq!(p.px.len(), 256);
        assert!(p.px.iter().all(|c| c[3] == 0.0));
    }
}

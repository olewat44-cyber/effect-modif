//! The 3D Studio editor window: a scene outliner on the left, the 3D viewport in the middle,
//! object and material properties on the right, a toolbar on top and the timeline area at the
//! bottom (keyframes are edited in the Timeline through Effect Controls for now).
//!
//! Every edit runs an engine command (`studio.*`), so each is one undo step and the project's
//! own save path stores the scene. The viewport previews the scene with the same rasteriser the
//! effect renders with, either through the composition camera (what the final render shows) or
//! through the editor's temporary orbit camera, which is never stored in the project.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use egui::{Color32, Rect, Sense, TextureOptions, pos2, vec2};
use serde_json::json;

use crate::EffectcraftApp;
use crate::i18n::tr;
use crate::theme::Tokens;
use effectcraft_engine::commands::studio::View;

/// Shapes offered by Add Object.
const SHAPES: [&str; 6] = ["Cube", "Sphere", "Plane", "Cylinder", "Cone", "Torus"];
/// Gizmo modes.
const MODES: [&str; 3] = ["Move", "Rotate", "Scale"];
/// Preview field of view of the editor camera (degrees).
const FOV: f64 = 40.0;

#[derive(Clone)]
struct StudioState {
    layer: u64,
    effect: u64,
    selection: Vec<u64>,
    /// 0 Move, 1 Rotate, 2 Scale.
    mode: u32,
    /// Preview through the composition camera (true) or the editor camera.
    comp_camera: bool,
    ortho: bool,
    yaw: f64,
    pitch: f64,
    distance: f64,
    /// Orbit centre of the editor camera (scene space); [0, 0, 0] is the layer's centre.
    target: [f64; 3],
    grid: bool,
    shape: u32,
    /// Viewport only: the outliner and the properties are hidden.
    fullscreen: bool,
    /// The camera has been framed on the scene once (the first time the editor opens on it).
    framed: bool,
}

impl StudioState {
    fn new(layer: u64, effect: u64) -> StudioState {
        StudioState {
            layer,
            effect,
            selection: vec![],
            mode: 0,
            // The editor opens on its own orbit camera: it always frames the scene, whatever the
            // composition camera does. The composition camera is one click away.
            comp_camera: false,
            ortho: false,
            yaw: 35.0,
            pitch: 20.0,
            distance: 1200.0,
            target: [0.0; 3],
            grid: true,
            shape: 0,
            fullscreen: false,
            framed: false,
        }
    }
}

#[derive(Clone)]
struct CachedPreview {
    key: u64,
    tex: egui::TextureHandle,
    ids: Vec<u32>,
    /// How long the render and its upload took (milliseconds), shown under the viewport.
    ms: f32,
    /// Scene space → image pixels, for the gizmo overlay.
    view: View,
}

fn scene_cache_id() -> egui::Id {
    egui::Id::unique("studio-scene-info")
}

/// The effect's scene, evaluated once per project revision.
///
/// The outliner, the properties and the picking used to run `studio.scene` up to four times a
/// frame, and each run flattened every parameter and parsed the whole scene. They now share one
/// result. A command bumps the session revision, so the next call evaluates the new scene.
fn scene_info(app: &mut EffectcraftApp, ctx: &egui::Context, st: &StudioState) -> Result<serde_json::Value, String> {
    let key = (app.session.revision, st.layer, st.effect);
    if let Some((k, v)) = ctx.data(|d| d.get_temp::<((u64, u64, u64), serde_json::Value)>(scene_cache_id()))
        && k == key
    {
        return Ok(v);
    }
    let v = app.session.execute("studio.scene", json!({"layer": st.layer, "effect": st.effect})).map_err(|e| e.to_string())?;
    ctx.data_mut(|d| d.insert_temp(scene_cache_id(), (key, v.clone())));
    Ok(v)
}

fn state_id() -> egui::Id {
    egui::Id::unique("studio-editor")
}

fn preview_id() -> egui::Id {
    egui::Id::unique("studio-preview")
}

/// Open the editor on `effect` (a 3D Studio effect's uid on `layer`).
pub fn open(ctx: &egui::Context, layer: u64, effect: u64) {
    let mut st = StudioState::new(layer, effect);
    // Keep the selection and the camera when the same scene is reopened.
    if let Some(old) = ctx.data(|d| d.get_temp::<StudioState>(state_id()))
        && old.layer == layer
        && old.effect == effect
    {
        st = old;
    }
    ctx.data_mut(|d| d.insert_temp(state_id(), st));
}

fn run(app: &mut EffectcraftApp, ctx: &egui::Context, id: &str, p: serde_json::Value) {
    if let Err(e) = crate::menus::invoke(app, ctx, id, p) {
        app.ui.status = e;
    }
}

/// A numeric field.
fn component(ui: &mut egui::Ui, v: f64, speed: f64, suffix: &str) -> Option<f64> {
    let mut x = v;
    let r = ui.add(egui::DragValue::new(&mut x).speed(speed).suffix(suffix));
    r.changed().then_some(x)
}

/// A three-component row: X, Y, Z fields.
fn vec3_row(ui: &mut egui::Ui, label: &str, v: [f64; 3], speed: f64, suffix: &str) -> Option<[f64; 3]> {
    let mut out = v;
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(label);
        for i in 0..3 {
            if let Some(n) = component(ui, out[i], speed, suffix) {
                out[i] = n;
                changed = true;
            }
        }
    });
    changed.then_some(out)
}

fn rgba(c: &serde_json::Value) -> [f32; 3] {
    let a = c.as_array().cloned().unwrap_or_default();
    let f = |i: usize| a.get(i).and_then(serde_json::Value::as_f64).unwrap_or(0.0) as f32;
    [f(0), f(1), f(2)]
}

fn num(v: &serde_json::Value, k: &str, d: f64) -> f64 {
    v.get(k).and_then(serde_json::Value::as_f64).unwrap_or(d)
}

fn arr3(v: Option<&serde_json::Value>) -> [f64; 3] {
    match v.and_then(serde_json::Value::as_array) {
        Some(a) => [
            a.first().and_then(serde_json::Value::as_f64).unwrap_or(0.0),
            a.get(1).and_then(serde_json::Value::as_f64).unwrap_or(0.0),
            a.get(2).and_then(serde_json::Value::as_f64).unwrap_or(0.0),
        ],
        None => [0.0; 3],
    }
}

/// The world distance one screen pixel covers at the camera's target.
fn world_per_pixel(distance: f64, viewport_h: f32) -> f64 {
    let h = f64::from(viewport_h).max(1.0);
    2.0 * distance * (FOV.to_radians() * 0.5).tan() / h
}

/// Render (or reuse) the viewport preview. Returns the texture and object ids.
fn preview(
    app: &EffectcraftApp,
    ctx: &egui::Context,
    st: &StudioState,
    w: u32,
    h: u32,
    aa: u32,
    fast_shading: bool,
) -> Option<(egui::TextureHandle, Vec<u32>, f32, View)> {
    let mut hs = DefaultHasher::new();
    app.session.revision.hash(&mut hs);
    st.layer.hash(&mut hs);
    st.effect.hash(&mut hs);
    // Comp time: an animated composition camera must invalidate the cached preview even when the
    // project revision is unchanged.
    if let Some(cid) = app.session.active_comp_id() {
        app.session.time_of(cid).0.hash(&mut hs);
    }
    st.comp_camera.hash(&mut hs);
    st.ortho.hash(&mut hs);
    st.yaw.to_bits().hash(&mut hs);
    st.pitch.to_bits().hash(&mut hs);
    st.distance.to_bits().hash(&mut hs);
    for c in st.target {
        c.to_bits().hash(&mut hs);
    }
    st.grid.hash(&mut hs);
    w.hash(&mut hs);
    h.hash(&mut hs);
    aa.hash(&mut hs);
    fast_shading.hash(&mut hs);
    let key = hs.finish();
    if let Some(c) = ctx.data(|d| d.get_temp::<CachedPreview>(preview_id()))
        && c.key == key
    {
        return Some((c.tex, c.ids, c.ms, c.view));
    }
    let req = effectcraft_engine::commands::studio::PreviewRequest {
        layer: st.layer,
        effect: st.effect,
        width: w,
        height: h,
        aa,
        comp_camera: st.comp_camera,
        yaw: st.yaw,
        pitch: st.pitch,
        distance: st.distance,
        target: st.target,
        ortho: st.ortho,
        grid: st.grid,
        fast_shading,
    };
    let started = std::time::Instant::now();
    let (bytes, ids, view) = effectcraft_engine::commands::studio::preview(&app.session, &req)?;
    let img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &bytes);
    // Upload into the texture the panel already holds: `load_texture` would create a new GPU
    // texture (and free the old one) every time the camera or the scene changes.
    let tex = match ctx.data(|d| d.get_temp::<CachedPreview>(preview_id())) {
        Some(mut c) => {
            c.tex.set(img, TextureOptions::LINEAR);
            c.tex
        }
        None => ctx.load_texture("studio-preview", img, TextureOptions::LINEAR),
    };
    let ms = started.elapsed().as_secs_f64() as f32 * 1000.0;
    ctx.data_mut(|d| d.insert_temp(preview_id(), CachedPreview { key, tex: tex.clone(), ids: ids.clone(), ms, view }));
    Some((tex, ids, ms, view))
}

/// Draw the editor window (called every frame by the app; does nothing when it is closed).
pub fn show(app: &mut EffectcraftApp, ctx: &egui::Context) {
    let Some(mut st) = ctx.data(|d| d.get_temp::<StudioState>(state_id())) else { return };
    let mut open = true;
    let t = app.tokens;
    let mut done = false;
    // Keep the editor inside the available display area.
    let screen = ctx.content_rect();
    let max_w = (screen.width() - 40.0).max(760.0);
    let max_h = (screen.height() - 40.0).max(480.0);
    egui::Window::new(tr("3D Studio"))
        .open(&mut open)
        .default_size(vec2(1180.0_f32.min(max_w), 720.0_f32.min(max_h)))
        .min_size(vec2(760.0, 480.0))
        .max_size(vec2(max_w, max_h))
        .resizable(true)
        .show(ctx, |ui| {
            done = toolbar(app, ctx, ui, &mut st);
            // Escape leaves the fullscreen viewport (it does not close the window).
            if st.fullscreen && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                st.fullscreen = false;
            }
            ui.separator();
            // One scene evaluation per frame, shared by the outliner, the viewport and the
            // properties: it is the same scene, and evaluating it three times cost a frame.
            let scene = scene_info(app, ctx, &st);
            // The first time the editor opens on a scene, frame it: the camera then sees the whole
            // layer whatever its size, so an object at the layer centre is on screen at once.
            if !st.framed {
                let (lw, lh) = match scene.as_ref() {
                    Ok(v) => (num(v, "width", 1920.0), num(v, "height", 1080.0)),
                    Err(_) => (1920.0, 1080.0),
                };
                let (lw, lh) = (lw.max(16.0), lh.max(16.0));
                st.target = [lw * 0.5, lh * 0.5, 0.0];
                st.distance = (lw.max(lh) * 1.15).clamp(20.0, 200_000.0);
                st.framed = true;
            }
            if st.fullscreen {
                // The viewport takes the room: the outliner and the properties are hidden, the
                // scene, the selection and the camera are untouched.
                let size = ui.available_size();
                viewport(app, ctx, ui, &t, &mut st, size, &scene);
            } else {
                ui.horizontal_top(|ui| {
                    outliner(app, ctx, ui, &t, &mut st, &scene);
                    ui.separator();
                    let avail = ui.available_size();
                    let outliner_w = 200.0_f32;
                    let right_w = 268.0_f32.min(avail.x * 0.34);
                    let view_w = (avail.x - outliner_w - right_w - 24.0).max(160.0);
                    viewport(app, ctx, ui, &t, &mut st, vec2(view_w, (avail.y - 34.0).max(120.0)), &scene);
                    ui.separator();
                    properties(app, ctx, ui, &t, &mut st, right_w, &scene);
                });
            }
            ui.separator();
            ui.label(
                egui::RichText::new(tr(
                    "Animation: keyframe Position, Rotation and Scale on the effect's properties in Effect Controls; the Timeline shows them.",
                ))
                .font(Tokens::ui(11.0))
                .color(t.text_dim),
            );
        });
    if !open || done {
        ctx.data_mut(|d| d.remove::<StudioState>(state_id()));
        ctx.data_mut(|d| d.remove::<CachedPreview>(preview_id()));
        app.ui.status = tr("3D Studio closed. The scene is saved with the project.").to_string();
    } else {
        ctx.data_mut(|d| d.insert_temp(state_id(), st));
    }
}

/// The top toolbar. Returns true when Done was clicked (the window closes).
fn toolbar(app: &mut EffectcraftApp, ctx: &egui::Context, ui: &mut egui::Ui, st: &mut StudioState) -> bool {
    let mut done = false;
    ui.horizontal_wrapped(|ui| {
        egui::ComboBox::from_id_salt("studio-add-shape").selected_text(SHAPES[st.shape as usize % SHAPES.len()]).show_ui(ui, |ui| {
            for (i, name) in SHAPES.iter().enumerate() {
                ui.selectable_value(&mut st.shape, i as u32, *name);
            }
        });
        if ui.button(tr("Add Object")).clicked() {
            let shape = SHAPES[st.shape as usize % SHAPES.len()];
            match crate::menus::invoke(app, ctx, "studio.addObject", json!({"layer": st.layer, "effect": st.effect, "shape": shape})) {
                Ok(v) => {
                    if let Some(uid) = v.get("object").and_then(serde_json::Value::as_u64)
                        && uid != 0
                    {
                        st.selection = vec![uid];
                        if let Some(name) = v.get("name").and_then(serde_json::Value::as_str) {
                            app.ui.status = format!("{name} added to the scene.");
                        }
                    }
                }
                Err(e) => app.ui.status = e,
            }
        }
        ui.separator();
        egui::ComboBox::from_id_salt("studio-mode").selected_text(tr(MODES[st.mode as usize % MODES.len()])).show_ui(ui, |ui| {
            for (i, name) in MODES.iter().enumerate() {
                ui.selectable_value(&mut st.mode, i as u32, tr(name));
            }
        });
        ui.separator();
        egui::ComboBox::from_id_salt("studio-view").selected_text(if st.ortho { tr("Orthographic") } else { tr("Perspective") }).show_ui(ui, |ui| {
            ui.selectable_value(&mut st.ortho, false, tr("Perspective"));
            ui.selectable_value(&mut st.ortho, true, tr("Orthographic"));
        });
        // The composition camera is the render camera; the editor camera is only for navigation.
        if ui.selectable_label(st.comp_camera, tr("Composition Camera")).on_hover_text(tr("The final render always uses the composition camera")).clicked() {
            st.comp_camera = true;
        }
        if ui.selectable_label(!st.comp_camera, tr("Editor Camera")).clicked() {
            st.comp_camera = false;
        }
        ui.checkbox(&mut st.grid, tr("Grid"));
        // Fullscreen viewport: the outliner and the properties hide, the viewport takes the room.
        let fs = if st.fullscreen { tr("Exit Fullscreen") } else { tr("Fullscreen") };
        if ui.button(fs).on_hover_text(tr("Hide the outliner and the properties; Escape leaves it")).clicked() {
            st.fullscreen = !st.fullscreen;
        }
        ui.separator();
        if ui.button(tr("Add Material")).clicked() {
            run(app, ctx, "studio.addMaterial", json!({"layer": st.layer, "effect": st.effect}));
        }
        ui.separator();
        if ui.button(tr("Save Project")).clicked() {
            run(app, ctx, "file.save", json!({}));
        }
        if ui.button(tr("Done")).clicked() {
            done = true;
        }
    });
    done
}

fn outliner(app: &mut EffectcraftApp, ctx: &egui::Context, ui: &mut egui::Ui, t: &Tokens, st: &mut StudioState, scene: &Result<serde_json::Value, String>) {
    let info = match scene {
        Ok(v) => v.clone(),
        Err(e) => {
            ui.label(egui::RichText::new(e.as_str()).color(t.warning));
            return;
        }
    };
    let objects = info.get("objects").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    ui.vertical(|ui| {
        ui.set_width(198.0);
        ui.label(egui::RichText::new(tr("Outliner")).strong());
        let mut pick: Option<(u64, bool)> = None;
        let mut toggle: Option<(u64, bool)> = None;
        egui::ScrollArea::vertical().id_salt("studio-outliner").max_height(ui.available_height() - 64.0).show(ui, |ui| {
            for o in &objects {
                let uid = o.get("object").and_then(serde_json::Value::as_u64).unwrap_or(0);
                let name = o.get("name").and_then(serde_json::Value::as_str).unwrap_or("Object");
                let visible = o.get("visible").and_then(serde_json::Value::as_bool).unwrap_or(true);
                let depth = if o.get("parent").and_then(serde_json::Value::as_u64).unwrap_or(0) != 0 { 1 } else { 0 };
                ui.horizontal(|ui| {
                    ui.add_space(f64::from(depth) as f32 * 12.0);
                    if ui.selectable_label(visible, if visible { "◉" } else { "○" }).on_hover_text(tr("Visible")).clicked() {
                        toggle = Some((uid, !visible));
                    }
                    let sel = st.selection.contains(&uid);
                    if ui.selectable_label(sel, name).clicked() {
                        pick = Some((uid, ui.input(|i| i.modifiers.command || i.modifiers.shift)));
                    }
                });
            }
            if objects.is_empty() {
                ui.label(egui::RichText::new(tr("No objects. Use Add Object.")).color(t.text_dim));
            }
        });
        ui.separator();
        ui.horizontal(|ui| {
            if ui.button(tr("Duplicate")).clicked() && !st.selection.is_empty() {
                let objects = st.selection.clone();
                run(app, ctx, "studio.duplicateObjects", json!({"layer": st.layer, "effect": st.effect, "objects": objects}));
            }
            if ui.button(tr("Delete")).clicked() && !st.selection.is_empty() {
                let objects = st.selection.clone();
                run(app, ctx, "studio.removeObjects", json!({"layer": st.layer, "effect": st.effect, "objects": objects}));
                st.selection.clear();
            }
        });
        match pick {
            Some((uid, true)) => {
                if let Some(i) = st.selection.iter().position(|u| *u == uid) {
                    st.selection.remove(i);
                } else {
                    st.selection.push(uid);
                }
            }
            Some((uid, false)) => st.selection = vec![uid],
            None => {}
        }
        if let Some((uid, v)) = toggle {
            run(app, ctx, "studio.setObject", json!({"layer": st.layer, "effect": st.effect, "object": uid, "visible": v}));
        }
    });
}

/// The 3D viewport: the preview image, click to select, drag to move (Move), turn (Rotate) or
/// resize (Scale) the selected objects; right-drag orbits, middle-drag pans, the wheel zooms.
fn viewport(
    app: &mut EffectcraftApp,
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    t: &Tokens,
    st: &mut StudioState,
    size: egui::Vec2,
    scene: &Result<serde_json::Value, String>,
) {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    ui.painter().rect_filled(rect, 2.0, Color32::from_rgb(0x20, 0x20, 0x22));
    let scroll = if resp.hovered() { ui.input(|i| i.smooth_scroll_delta.y) } else { 0.0 };
    // The viewport always renders at its full size. Interaction only lowers the shading cost,
    // never the resolution, so grid lines and object edges stay sharp during orbit, pan and zoom.
    let interacting = resp.dragged() || scroll.abs() > 0.0;
    let w = (rect.width().max(16.0) as u32).min(960);
    let h = (rect.height().max(16.0) as u32).min(720);
    let aa = 1;
    let Some((tex, ids, ms, view)) = preview(app, ctx, st, w, h, aa, interacting) else {
        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, tr("Nothing to preview"), Tokens::ui(12.0), t.text_dim);
        return;
    };
    let img_rect = Rect::from_min_max(rect.min, rect.min + vec2(w as f32, h as f32));
    ui.painter().image(tex.id(), img_rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    ui.painter().text(
        img_rect.left_bottom() - vec2(0.0, 12.0),
        egui::Align2::LEFT_BOTTOM,
        format!("{w} × {h}  ·  {}  ·  {ms:.1} ms", if st.comp_camera { tr("Composition Camera") } else { tr("Editor Camera") }),
        Tokens::ui(10.0),
        t.text_dim,
    );
    // Diagnostics while the pointer is over the viewport: where the last preview's time went.
    if resp.hovered() {
        let s = effectcraft_engine::effects::studio::perf::last();
        ui.painter().text(
            img_rect.left_bottom() - vec2(0.0, 2.0),
            egui::Align2::LEFT_BOTTOM,
            format!(
                "scene {:.1} · camera {:.1} · setup {:.1} · raster {:.1} · grid {:.1} · resolve {:.1} ms · {} tri · {} obj",
                s.eval_us, s.camera_us, s.setup_us, s.raster_us, s.grid_us, s.resolve_us, s.triangles, s.objects
            ),
            Tokens::ui(9.0),
            t.text_dim,
        );
    }
    // The transform gizmo: an editor overlay drawn with the painter, so it never reaches the
    // preview image, the final render or an export. It appears only while one object is selected.
    let gizmo = if st.selection.len() == 1 { scene.as_ref().ok().and_then(|s| gizmo_for(s, &view, st.selection[0], img_rect.min)) } else { None };
    // The image is drawn one point per pixel, so a screen point off its corner is an image pixel.
    let mode = st.mode;
    let image_pos = |p: egui::Pos2| p - img_rect.min.to_vec2();
    let gizmo_hit = |p: egui::Pos2| gizmo.as_ref().and_then(|g| g.hit(image_pos(p), mode));
    // Picking.
    let pick_at = |p: egui::Pos2| -> Option<u64> {
        let x = ((p.x - img_rect.min.x) / img_rect.width() * w as f32).floor();
        let y = ((p.y - img_rect.min.y) / img_rect.height() * h as f32).floor();
        if x < 0.0 || y < 0.0 || x >= w as f32 || y >= h as f32 {
            return None;
        }
        let id = ids.get(y as usize * w as usize + x as usize).copied().unwrap_or(0);
        (id > 0).then_some(u64::from(id))
    };
    // Orbit / pan with the right and middle buttons.
    if resp.dragged_by(egui::PointerButton::Secondary) {
        let d = resp.drag_delta();
        // Dragging right orbits the camera to the right; dragging down looks down.
        st.yaw += f64::from(d.x) * 0.4;
        st.pitch = (st.pitch - f64::from(d.y) * 0.3).clamp(-89.0, 89.0);
    }
    if resp.dragged_by(egui::PointerButton::Middle) {
        // Pan: move the orbit centre with the pointer along the view plane.
        let d = resp.drag_delta();
        let (sy, cy) = st.yaw.to_radians().sin_cos();
        let (sp, cp) = st.pitch.to_radians().sin_cos();
        let right = [cy, 0.0, -sy];
        let down = [sp * sy, cp, sp * cy];
        let wpp = world_per_pixel(st.distance, rect.height());
        for k in 0..3 {
            st.target[k] -= right[k] * f64::from(d.x) * wpp;
            st.target[k] -= down[k] * f64::from(d.y) * wpp;
        }
    }
    if resp.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll.abs() > 0.0 {
            st.distance = (st.distance * (-f64::from(scroll) / 400.0).exp()).clamp(20.0, 200_000.0);
        }
    }
    if resp.clicked()
        && let Some(pointer) = resp.interact_pointer_pos()
        && gizmo_hit(pointer).is_none()
    {
        match pick_at(pointer) {
            Some(id) => {
                let add = ui.input(|i| i.modifiers.command || i.modifiers.shift);
                // The preview's ids are 1-based indices into the scene's objects.
                if let Some(uid) = scene.as_ref().ok().and_then(|s| s.get("objects")?.as_array()?.get(id as usize - 1)?.get("object")?.as_u64()) {
                    if add {
                        if let Some(i) = st.selection.iter().position(|u| *u == uid) {
                            st.selection.remove(i);
                        } else {
                            st.selection.push(uid);
                        }
                    } else {
                        st.selection = vec![uid];
                    }
                }
            }
            None if !ui.input(|i| i.modifiers.command || i.modifiers.shift) => st.selection.clear(),
            None => {}
        }
    }
    // Dragging: transform the selection when starting on a selected object, otherwise orbit the
    // editor camera (left mouse drag orbits).
    // Latch whether this drag started on a selected object, so a transform keeps going even
    // when the pointer leaves the object during the drag.
    if resp.drag_started() {
        // A gizmo handle starts a transform drag; anything else starts the object drag or an orbit.
        let grabbed = resp.interact_pointer_pos().and_then(|p| gizmo_hit(p));
        match (grabbed, gizmo.as_ref()) {
            (Some(axis), Some(g)) => {
                let p = resp.interact_pointer_pos().unwrap_or(g.centre);
                let angle = f64::from(p.y - g.centre.y).atan2(f64::from(p.x - g.centre.x));
                ctx.data_mut(|d| d.insert_temp(gizmo_drag_id(), GizmoDrag { uid: g.uid, mode, axis, angle }));
                ctx.data_mut(|d| d.insert_temp(egui::Id::unique("studio-drag-on-selected"), false));
            }
            _ => {
                let started_on_selected = if !st.selection.is_empty() {
                    resp.interact_pointer_pos()
                        .and_then(|p| pick_at(p))
                        .map(|id| {
                            scene
                                .as_ref()
                                .ok()
                                .and_then(|s| s.get("objects")?.as_array()?.get(id as usize - 1)?.get("object")?.as_u64())
                                .map(|uid| st.selection.contains(&uid))
                                .unwrap_or(false)
                        })
                        .unwrap_or(false)
                } else {
                    false
                };
                ctx.data_mut(|d| d.insert_temp(egui::Id::unique("studio-drag-on-selected"), started_on_selected));
            }
        }
    }
    let hit_selected = ctx.data(|d| d.get_temp::<bool>(egui::Id::unique("studio-drag-on-selected"))).unwrap_or(false);
    if !resp.dragged() {
        ctx.data_mut(|d| d.remove::<bool>(egui::Id::unique("studio-drag-on-selected")));
    }
    // A gizmo drag owns the primary button until it ends: it must not orbit the camera too.
    let gizmo_drag = ctx.data(|d| d.get_temp::<GizmoDrag>(gizmo_drag_id()));
    if !resp.dragged() {
        ctx.data_mut(|d| d.remove::<GizmoDrag>(gizmo_drag_id()));
    }
    if let Some(drag) = gizmo_drag
        && resp.dragged_by(egui::PointerButton::Primary)
        && let Some(g) = &gizmo
    {
        gizmo_transform(app, ctx, st, g, drag, resp.drag_delta(), resp.interact_pointer_pos());
    }
    if gizmo_drag.is_none() && resp.dragged_by(egui::PointerButton::Primary) {
        let d = resp.drag_delta();
        if d.length() > 0.0 {
            let hit_selected = hit_selected;
            if hit_selected {
                let (sy, cy) = st.yaw.to_radians().sin_cos();
                let right = [cy, 0.0, -sy];
                let down = [0.0, 1.0, 0.0];
                let forward = [st.pitch.to_radians().cos() * sy, -st.pitch.to_radians().sin(), st.pitch.to_radians().cos() * cy];
                let wpp = world_per_pixel(st.distance, rect.height());
                let shift = ui.input(|i| i.modifiers.shift);
                let scene = scene.as_ref().ok();
                for uid in st.selection.clone() {
                    let Some(o) = scene
                        .and_then(|s| s.get("objects"))
                        .and_then(|v| v.as_array())
                        .and_then(|a| a.iter().find(|o| o.get("object").and_then(serde_json::Value::as_u64) == Some(uid)))
                    else {
                        continue;
                    };
                    match st.mode {
                        1 => {
                            let rotation = [
                                arr3(o.get("rotation"))[0] + f64::from(d.y) * 0.5,
                                arr3(o.get("rotation"))[1] + f64::from(d.x) * 0.5,
                                arr3(o.get("rotation"))[2],
                            ];
                            run(
                                app,
                                ctx,
                                "studio.setObject",
                                json!({"layer": st.layer, "effect": st.effect, "object": uid, "rotation": rotation, "merge": format!("studio-rotate-{uid}")}),
                            );
                        }
                        2 => {
                            let s0 = arr3(o.get("scale"));
                            let f = (1.0 + f64::from(-d.y) * 0.005).clamp(0.05, 20.0);
                            let scale = [s0[0] * f, s0[1] * f, s0[2] * f];
                            run(
                                app,
                                ctx,
                                "studio.setObject",
                                json!({"layer": st.layer, "effect": st.effect, "object": uid, "scale": scale, "merge": format!("studio-scale-{uid}")}),
                            );
                        }
                        _ => {
                            let p0 = arr3(o.get("position"));
                            let mut p = [0.0; 3];
                            for k in 0..3 {
                                let nudge = right[k] * f64::from(d.x) * wpp + down[k] * f64::from(d.y) * wpp;
                                let depth = if shift { forward[k] * f64::from(d.y) * wpp } else { 0.0 };
                                p[k] = p0[k] + nudge + depth;
                            }
                            run(
                                app,
                                ctx,
                                "studio.setObject",
                                json!({"layer": st.layer, "effect": st.effect, "object": uid, "position": p, "merge": format!("studio-move-{uid}")}),
                            );
                        }
                    }
                }
            } else {
                // Orbit.
                st.yaw += f64::from(d.x) * 0.4;
                st.pitch = (st.pitch - f64::from(d.y) * 0.3).clamp(-89.0, 89.0);
            }
        }
    }
    // Delete key removes the selection.
    if resp.hovered() && ui.input(|i| i.key_pressed(egui::Key::Delete)) && !st.selection.is_empty() {
        let objects = st.selection.clone();
        run(app, ctx, "studio.removeObjects", json!({"layer": st.layer, "effect": st.effect, "objects": objects}));
        st.selection.clear();
    }
    // The axis indicator: follows the editor camera orientation, independent of the
    // composition camera. Positive ends are marked with a dot and a label so the
    // positive and negative directions stay distinguishable.
    let axis_center = rect.left_top() + vec2(24.0, 24.0);
    let cam = effectcraft_engine::effects::studio::view_camera(st.yaw, st.pitch, st.distance, [0.0, 0.0, 0.0], 100.0, 100.0, st.ortho);
    let norm3 = |v: [f64; 3]| -> [f64; 3] {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        if l > 1e-12 { [v[0] / l, v[1] / l, v[2] / l] } else { [0.0, 0.0, 1.0] }
    };
    let rx = norm3([cam.m[0][0], cam.m[0][1], cam.m[0][2]]);
    let ry = norm3([cam.m[1][0], cam.m[1][1], cam.m[1][2]]);
    let dot3 = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let proj = |w: [f64; 3]| -> egui::Vec2 { vec2(dot3(rx, w) as f32, dot3(ry, w) as f32) };
    let scale = 16.0_f32;
    let axes: [([f64; 3], Color32, &str); 3] = [
        ([1.0, 0.0, 0.0], Color32::from_rgb(0xd0, 0x50, 0x50), "X"),
        ([0.0, 1.0, 0.0], Color32::from_rgb(0x60, 0xc0, 0x60), "Y"),
        ([0.0, 0.0, 1.0], Color32::from_rgb(0x50, 0x80, 0xe0), "Z"),
    ];
    for (v, color, label) in axes {
        let d = proj(v) * scale;
        let pos_end = axis_center + d;
        let neg_end = axis_center - d;
        let dim = Color32::from_rgba_premultiplied(color.r() / 2, color.g() / 2, color.b() / 2, 120);
        ui.painter().line_segment([neg_end, axis_center], egui::Stroke::new(1.0, dim));
        ui.painter().line_segment([axis_center, pos_end], egui::Stroke::new(1.5, color));
        ui.painter().circle_filled(pos_end, 2.5, color);
        ui.painter().text(pos_end + vec2(3.0, -3.0), egui::Align2::LEFT_BOTTOM, label, Tokens::ui(9.0), color);
    }
    // The gizmo itself, over the image: arms for Move and Scale, rings for Rotate. It is a painter
    // overlay, so it is never part of the preview image or of any render.
    if let Some(g) = &gizmo {
        let painter = ui.painter();
        if st.mode == 1 {
            for i in 0..3 {
                let pts = ring_points(g, i);
                if pts.len() > 1 {
                    let hot = gizmo_drag.is_some_and(|d| d.axis == i);
                    painter.add(egui::Shape::line(pts, egui::Stroke::new(if hot { 3.5 } else { 1.8 }, gizmo_color(i))));
                }
            }
        } else {
            for i in 0..3 {
                let Some(end) = g.end(i) else { continue };
                let hot = gizmo_drag.is_some_and(|d| d.axis == i);
                painter.line_segment([g.centre, end], egui::Stroke::new(if hot { 3.5 } else { 2.0 }, gizmo_color(i)));
                painter.circle_filled(end, if hot { 6.0 } else { 5.0 }, gizmo_color(i));
                painter.text(end + vec2(8.0, -8.0), egui::Align2::LEFT_BOTTOM, axis_label(i), Tokens::ui(10.0), gizmo_color(i));
            }
        }
        if st.mode == 2 {
            let hot = gizmo_drag.is_some_and(|d| d.axis == 3);
            painter.circle_filled(g.centre, if hot { 8.0 } else { 6.0 }, Color32::from_rgb(0xf0, 0xd0, 0x60));
            painter.circle_stroke(g.centre, if hot { 8.0 } else { 6.0 }, egui::Stroke::new(1.5, Color32::WHITE));
        } else {
            painter.circle_filled(g.centre, 2.5, Color32::WHITE);
        }
    }
}

// ------------------------------------------------------------------ transform gizmo

/// Screen length of a gizmo arm (image pixels): the gizmo keeps the same size at every zoom.
const GIZMO_ARM: f32 = 90.0;
/// How close the pointer must be to a handle to grab it (image pixels).
const GIZMO_HIT: f32 = 9.0;
/// The three scene axes, as unit vectors.
const GIZMO_AXES: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// Handle colour of an axis: X red, Y green, Z blue, as the axis indicator.
fn gizmo_color(i: usize) -> Color32 {
    match i {
        0 => Color32::from_rgb(0xe0, 0x54, 0x54),
        1 => Color32::from_rgb(0x62, 0xc8, 0x62),
        _ => Color32::from_rgb(0x58, 0x94, 0xf0),
    }
}

fn axis_label(i: usize) -> &'static str {
    match i {
        0 => "X",
        1 => "Y",
        _ => "Z",
    }
}

fn gizmo_drag_id() -> egui::Id {
    egui::Id::unique("studio-gizmo-drag")
}

/// A gizmo drag in progress: which object, which mode, which axis, and the pointer's angle around
/// the object at the previous frame (for the rotate rings).
#[derive(Clone, Copy)]
struct GizmoDrag {
    uid: u64,
    mode: u32,
    axis: usize,
    angle: f64,
}

/// The transform gizmo of one object, in screen points.
struct Gizmo {
    uid: u64,
    position: [f64; 3],
    rotation: [f64; 3],
    scale: [f64; 3],
    centre: egui::Pos2,
    /// Per axis: the screen direction of one scene pixel along it, and how many image pixels that
    /// is. `None` when the axis points at the camera and has no screen direction.
    axes: [Option<(egui::Vec2, f64)>; 3],
    /// The preview view and the image's corner, for the rotate rings.
    view: View,
    origin: egui::Pos2,
}

impl Gizmo {
    /// The screen position of an axis handle's end.
    fn end(&self, axis: usize) -> Option<egui::Pos2> {
        let (dir, _) = self.axes[axis]?;
        Some(self.centre + dir * GIZMO_ARM)
    }

    /// Which handle is under `p` for `mode` (0 Move, 1 Rotate, 2 Scale). In Scale mode a handle
    /// at the gizmo's centre performs uniform scaling (axis index 3).
    fn hit(&self, p: egui::Pos2, mode: u32) -> Option<usize> {
        // Uniform-scale centre handle (Scale mode only).
        if mode == 2 && (p - self.centre).length() <= GIZMO_HIT + 2.0 {
            return Some(3);
        }
        let mut best: Option<(usize, f32)> = None;
        for i in 0..3 {
            let d = if mode == 1 {
                let pts = ring_points(self, i);
                if pts.len() < 2 {
                    continue;
                }
                pts.windows(2).map(|w| dist_to_segment(p, w[0], w[1])).fold(f32::INFINITY, f32::min)
            } else {
                let Some(end) = self.end(i) else { continue };
                dist_to_segment(p, self.centre, end)
            };
            if d <= GIZMO_HIT && best.is_none_or(|(_, bd)| d < bd) {
                best = Some((i, d));
            }
        }
        best.map(|(i, _)| i)
    }
}

/// Distance from `p` to the segment `a`–`b`.
fn dist_to_segment(p: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let ab = b - a;
    let len2 = ab.length_sq();
    if len2 <= 1e-9 {
        return (p - a).length();
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    (p - (a + ab * t)).length()
}

/// The gizmo of `uid` on the preview image; `origin` is the image's top-left corner. The gizmo sits
/// on the object's own Position (its parent's rotation and scale are not applied).
fn gizmo_for(scene: &serde_json::Value, view: &View, uid: u64, origin: egui::Pos2) -> Option<Gizmo> {
    let objects = scene.get("objects")?.as_array()?;
    let o = objects.iter().find(|o| o.get("object").and_then(serde_json::Value::as_u64) == Some(uid))?;
    let position = arr3(o.get("position"));
    let c = view.project(position)?;
    let centre = origin + vec2(c[0] as f32, c[1] as f32);
    let mut axes = [None; 3];
    // Forty scene pixels along the axis, projected: its screen direction and size there.
    for (i, axis) in GIZMO_AXES.iter().enumerate() {
        let q = [position[0] + axis[0] * 40.0, position[1] + axis[1] * 40.0, position[2] + axis[2] * 40.0];
        let Some(p) = view.project(q) else { continue };
        let d = vec2(p[0] as f32 - c[0] as f32, p[1] as f32 - c[1] as f32);
        let len = d.length();
        if len > 0.5 {
            axes[i] = Some((d / len, f64::from(len) / 40.0));
        }
    }
    Some(Gizmo { uid, position, rotation: arr3(o.get("rotation")), scale: arr3(o.get("scale")), centre, axes, view: *view, origin })
}

/// A rotation ring of `g` around `axis`, as a screen polyline sized at about 70 image pixels.
fn ring_points(g: &Gizmo, axis: usize) -> Vec<egui::Pos2> {
    let ppu = g.axes.iter().flatten().map(|(_, s)| *s).fold(0.0f64, f64::max).max(1e-6);
    let r = 70.0 / ppu;
    let (e1, e2) = match axis {
        0 => ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
        1 => ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        _ => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
    };
    let mut pts = Vec::with_capacity(65);
    for i in 0..=64 {
        let a = std::f64::consts::TAU * f64::from(i) / 64.0;
        let (sa, ca) = a.sin_cos();
        let p = [g.position[0] + r * (ca * e1[0] + sa * e2[0]), g.position[1] + r * (ca * e1[1] + sa * e2[1]), g.position[2] + r * (ca * e1[2] + sa * e2[2])];
        let Some(s) = g.view.project(p) else { return Vec::new() };
        pts.push(g.origin + vec2(s[0] as f32, s[1] as f32));
    }
    pts
}

/// One frame of a gizmo drag: move, turn or scale the dragged object along its axis. The drag is
/// merged into one undo step (`studio-gizmo-<uid>`), so a whole drag undoes at once.
fn gizmo_transform(
    app: &mut EffectcraftApp,
    ctx: &egui::Context,
    st: &StudioState,
    g: &Gizmo,
    drag: GizmoDrag,
    delta: egui::Vec2,
    pointer: Option<egui::Pos2>,
) {
    if drag.uid != g.uid {
        return;
    }
    let merge = format!("studio-gizmo-{}", g.uid);
    match drag.mode {
        // Rotate: the pointer's angle around the object turns it around the ring's axis.
        1 => {
            let Some(p) = pointer else { return };
            let a = f64::from(p.y - g.centre.y).atan2(f64::from(p.x - g.centre.x));
            let mut d = a - drag.angle;
            while d > std::f64::consts::PI {
                d -= std::f64::consts::TAU;
            }
            while d < -std::f64::consts::PI {
                d += std::f64::consts::TAU;
            }
            ctx.data_mut(|c| c.insert_temp(gizmo_drag_id(), GizmoDrag { angle: a, ..drag }));
            if d.abs() < 1e-7 {
                return;
            }
            // Scene Y and image Y both point down, so the same turn on screen is positive about X
            // and Z and negative about Y.
            let mut r = g.rotation;
            r[drag.axis] += d.to_degrees() * if drag.axis == 1 { -1.0 } else { 1.0 };
            run(app, ctx, "studio.setObject", json!({"layer": st.layer, "effect": st.effect, "object": g.uid, "rotation": r, "merge": merge}));
        }
        // Scale: drag out along the axis to grow, in along it to shrink. Axis 3 scales X, Y and Z
        // together (the centre handle), preserving the object's proportions.
        2 => {
            if drag.axis == 3 {
                let f = (1.0 + f64::from(-delta.y) / 80.0).clamp(0.05, 20.0);
                let mut s = g.scale;
                for k in 0..3 {
                    s[k] = (s[k] * f).clamp(-100_000.0, 100_000.0);
                }
                run(app, ctx, "studio.setObject", json!({"layer": st.layer, "effect": st.effect, "object": g.uid, "scale": s, "merge": merge}));
            } else {
                let Some((dir, _)) = g.axes[drag.axis] else { return };
                let f = (1.0 + f64::from(delta.x * dir.x + delta.y * dir.y) / 80.0).clamp(0.05, 20.0);
                let mut s = g.scale;
                s[drag.axis] = (s[drag.axis] * f).clamp(-100_000.0, 100_000.0);
                run(app, ctx, "studio.setObject", json!({"layer": st.layer, "effect": st.effect, "object": g.uid, "scale": s, "merge": merge}));
            }
        }
        // Move: the pointer's travel along the axis, in scene pixels.
        _ => {
            let Some((dir, ppu)) = g.axes[drag.axis] else { return };
            let along = f64::from(delta.x * dir.x + delta.y * dir.y) / ppu.max(1e-9);
            if !along.is_finite() || along == 0.0 {
                return;
            }
            let mut p = g.position;
            p[drag.axis] += along;
            run(app, ctx, "studio.setObject", json!({"layer": st.layer, "effect": st.effect, "object": g.uid, "position": p, "merge": merge}));
        }
    }
}

fn properties(
    app: &mut EffectcraftApp,
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    t: &Tokens,
    st: &mut StudioState,
    width: f32,
    scene: &Result<serde_json::Value, String>,
) {
    let info = match scene {
        Ok(v) => v.clone(),
        Err(e) => {
            ui.label(egui::RichText::new(e.as_str()).color(t.warning));
            return;
        }
    };
    let objects = info.get("objects").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let materials = info.get("materials").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let settings = info.get("settings").cloned().unwrap_or_default();
    ui.vertical(|ui| {
        ui.set_width(width.max(180.0));
        egui::ScrollArea::vertical().id_salt("studio-props").show(ui, |ui| {
            ui.label(egui::RichText::new(tr("Properties")).strong());
            let selected = st.selection.first().and_then(|u| objects.iter().find(|o| o.get("object").and_then(serde_json::Value::as_u64) == Some(*u))).cloned();
            match selected {
                Some(o) => {
                    let uid = o.get("object").and_then(serde_json::Value::as_u64).unwrap_or(0);
                    let mut name = o.get("name").and_then(serde_json::Value::as_str).unwrap_or("").to_string();
                    ui.horizontal(|ui| {
                        ui.label(tr("Name"));
                        let r = ui.add(egui::TextEdit::singleline(&mut name).desired_width(140.0));
                        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            run(app, ctx, "studio.setObject", json!({"layer": st.layer, "effect": st.effect, "object": uid, "name": name}));
                        }
                    });
                    let shape = o.get("shape").and_then(serde_json::Value::as_str).unwrap_or("Cube");
                    ui.horizontal(|ui| {
                        ui.label(tr("Shape"));
                        egui::ComboBox::from_id_salt("studio-props-shape").selected_text(shape).show_ui(ui, |ui| {
                            for name in SHAPES {
                                if ui.selectable_label(shape == name, tr(name)).clicked() {
                                    run(app, ctx, "studio.setObject", json!({"layer": st.layer, "effect": st.effect, "object": uid, "shape": name}));
                                }
                            }
                        });
                    });
                    if let Some(p) = vec3_row(ui, tr("Position"), arr3(o.get("position")), 1.0, " px") {
                        run(
                            app,
                            ctx,
                            "studio.setObject",
                            json!({"layer": st.layer, "effect": st.effect, "object": uid, "position": p, "merge": format!("studio-pos-{uid}")}),
                        );
                    }
                    if let Some(r) = vec3_row(ui, tr("Rotation"), arr3(o.get("rotation")), 0.5, "°") {
                        run(
                            app,
                            ctx,
                            "studio.setObject",
                            json!({"layer": st.layer, "effect": st.effect, "object": uid, "rotation": r, "merge": format!("studio-rot-{uid}")}),
                        );
                    }
                    if let Some(s) = vec3_row(ui, tr("Scale"), arr3(o.get("scale")), 0.5, " %") {
                        run(
                            app,
                            ctx,
                            "studio.setObject",
                            json!({"layer": st.layer, "effect": st.effect, "object": uid, "scale": s, "merge": format!("studio-scl-{uid}")}),
                        );
                    }
                    if let Some(sz) = vec3_row(ui, tr("Size"), arr3(o.get("size")), 1.0, " px") {
                        run(
                            app,
                            ctx,
                            "studio.setObject",
                            json!({"layer": st.layer, "effect": st.effect, "object": uid, "size": sz, "merge": format!("studio-size-{uid}")}),
                        );
                    }
                    // Shape dimensions.
                    ui.horizontal(|ui| {
                        ui.label(tr("Radius"));
                        if let Some(v) = component(ui, num(&o, "radius", 150.0), 1.0, " px") {
                            run(
                                app,
                                ctx,
                                "studio.setObject",
                                json!({"layer": st.layer, "effect": st.effect, "object": uid, "radius": v, "merge": format!("studio-rad-{uid}")}),
                            );
                        }
                        ui.label(tr("Height"));
                        if let Some(v) = component(ui, num(&o, "height", 300.0), 1.0, " px") {
                            run(
                                app,
                                ctx,
                                "studio.setObject",
                                json!({"layer": st.layer, "effect": st.effect, "object": uid, "height": v, "merge": format!("studio-hei-{uid}")}),
                            );
                        }
                    });
                    // Material.
                    let current = o.get("material").and_then(serde_json::Value::as_u64).unwrap_or(0);
                    let label = materials
                        .iter()
                        .find(|m| m.get("material").and_then(serde_json::Value::as_u64) == Some(current))
                        .and_then(|m| m.get("name"))
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("None");
                    ui.horizontal(|ui| {
                        ui.label(tr("Material"));
                        egui::ComboBox::from_id_salt("studio-props-material").selected_text(label).show_ui(ui, |ui| {
                            for m in &materials {
                                let mu = m.get("material").and_then(serde_json::Value::as_u64).unwrap_or(0);
                                let name = m.get("name").and_then(serde_json::Value::as_str).unwrap_or("Material");
                                if ui.selectable_label(mu == current, name).clicked() {
                                    run(app, ctx, "studio.setObject", json!({"layer": st.layer, "effect": st.effect, "object": uid, "material": mu}));
                                }
                            }
                        });
                    });
                    // Parenting.
                    let parent = o.get("parent").and_then(serde_json::Value::as_u64).unwrap_or(0);
                    let plabel = objects
                        .iter()
                        .find(|x| x.get("object").and_then(serde_json::Value::as_u64) == Some(parent))
                        .and_then(|x| x.get("name"))
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("None");
                    ui.horizontal(|ui| {
                        ui.label(tr("Parent"));
                        egui::ComboBox::from_id_salt("studio-props-parent").selected_text(plabel).show_ui(ui, |ui| {
                            if ui.selectable_label(parent == 0, "None").clicked() {
                                run(app, ctx, "studio.setObject", json!({"layer": st.layer, "effect": st.effect, "object": uid, "parent": 0}));
                            }
                            for other in &objects {
                                let ou = other.get("object").and_then(serde_json::Value::as_u64).unwrap_or(0);
                                if ou == uid {
                                    continue;
                                }
                                let name = other.get("name").and_then(serde_json::Value::as_str).unwrap_or("Object");
                                if ui.selectable_label(parent == ou, name).clicked() {
                                    run(app, ctx, "studio.setObject", json!({"layer": st.layer, "effect": st.effect, "object": uid, "parent": ou}));
                                }
                            }
                        });
                    });
                    ui.separator();
                    // The object's material.
                    if let Some(m) = materials.iter().find(|m| m.get("material").and_then(serde_json::Value::as_u64) == Some(current)).cloned() {
                        material_editor(app, ctx, ui, st, &m);
                    }
                }
                None => {
                    ui.label(egui::RichText::new(tr("Select an object to edit it.")).color(t.text_dim));
                }
            }
            ui.separator();
            ui.label(egui::RichText::new(tr("Scene")).strong());
            let mut ambient = num(&settings, "ambient", 25.0);
            if ui.add(egui::Slider::new(&mut ambient, 0.0..=100.0).text(tr("Ambient"))).changed() {
                run(app, ctx, "studio.setScene", json!({"layer": st.layer, "effect": st.effect, "ambient": ambient, "merge": "studio-scene"}));
            }
            let mut intensity = num(&settings, "lightIntensity", 100.0);
            if ui.add(egui::Slider::new(&mut intensity, 0.0..=400.0).text(tr("Light Intensity"))).changed() {
                run(app, ctx, "studio.setScene", json!({"layer": st.layer, "effect": st.effect, "lightIntensity": intensity, "merge": "studio-scene"}));
            }
            let mut azimuth = num(&settings, "lightAzimuth", 40.0);
            if ui.add(egui::Slider::new(&mut azimuth, -180.0..=180.0).text(tr("Light Azimuth"))).changed() {
                run(app, ctx, "studio.setScene", json!({"layer": st.layer, "effect": st.effect, "lightAzimuth": azimuth, "merge": "studio-scene"}));
            }
            let mut elevation = num(&settings, "lightElevation", 40.0);
            if ui.add(egui::Slider::new(&mut elevation, -90.0..=90.0).text(tr("Light Elevation"))).changed() {
                run(app, ctx, "studio.setScene", json!({"layer": st.layer, "effect": st.effect, "lightElevation": elevation, "merge": "studio-scene"}));
            }
            let background = settings.get("background").and_then(serde_json::Value::as_u64).unwrap_or(0);
            ui.horizontal(|ui| {
                ui.label(tr("Background"));
                egui::ComboBox::from_id_salt("studio-bg").selected_text(if background == 0 { tr("Transparent") } else { tr("Color") }).show_ui(ui, |ui| {
                    if ui.selectable_label(background == 0, tr("Transparent")).clicked() {
                        run(app, ctx, "studio.setScene", json!({"layer": st.layer, "effect": st.effect, "background": 0}));
                    }
                    if ui.selectable_label(background != 0, tr("Color")).clicked() {
                        run(app, ctx, "studio.setScene", json!({"layer": st.layer, "effect": st.effect, "background": 1}));
                    }
                });
            });
            if background != 0 {
                let mut c = rgba(&settings.get("backgroundColor").cloned().unwrap_or_default());
                if ui.color_edit_button_rgb(&mut c).changed() {
                    run(
                        app,
                        ctx,
                        "studio.setScene",
                        json!({"layer": st.layer, "effect": st.effect, "backgroundColor": [c[0], c[1], c[2]], "merge": "studio-scene"}),
                    );
                }
            }
            ui.separator();
            ui.label(egui::RichText::new(tr("Materials")).strong());
            for m in &materials {
                let name = m.get("name").and_then(serde_json::Value::as_str).unwrap_or("Material");
                ui.horizontal(|ui| {
                    ui.label(name);
                    if materials.len() > 1 && ui.small_button("✕").clicked() {
                        let mu = m.get("material").and_then(serde_json::Value::as_u64).unwrap_or(0);
                        run(app, ctx, "studio.removeMaterial", json!({"layer": st.layer, "effect": st.effect, "material": mu}));
                    }
                });
            }
        });
    });
}

fn material_editor(app: &mut EffectcraftApp, ctx: &egui::Context, ui: &mut egui::Ui, st: &StudioState, m: &serde_json::Value) {
    let mu = m.get("material").and_then(serde_json::Value::as_u64).unwrap_or(0);
    let name = m.get("name").and_then(serde_json::Value::as_str).unwrap_or("Material");
    ui.label(egui::RichText::new(name).strong());
    let mut base = rgba(&m.get("baseColor").cloned().unwrap_or_default());
    ui.horizontal(|ui| {
        ui.label(tr("Base Color"));
        if ui.color_edit_button_rgb(&mut base).changed() {
            run(
                app,
                ctx,
                "studio.setMaterial",
                json!({"layer": st.layer, "effect": st.effect, "material": mu, "baseColor": [base[0], base[1], base[2]], "merge": "studio-mat"}),
            );
        }
    });
    let mut metallic = num(m, "metallic", 0.0);
    if ui.add(egui::Slider::new(&mut metallic, 0.0..=1.0).text(tr("Metallic"))).changed() {
        run(app, ctx, "studio.setMaterial", json!({"layer": st.layer, "effect": st.effect, "material": mu, "metallic": metallic, "merge": "studio-mat"}));
    }
    let mut roughness = num(m, "roughness", 0.45);
    if ui.add(egui::Slider::new(&mut roughness, 0.02..=1.0).text(tr("Roughness"))).changed() {
        run(app, ctx, "studio.setMaterial", json!({"layer": st.layer, "effect": st.effect, "material": mu, "roughness": roughness, "merge": "studio-mat"}));
    }
    let mut opacity = num(m, "opacity", 100.0);
    if ui.add(egui::Slider::new(&mut opacity, 0.0..=100.0).text(tr("Opacity"))).changed() {
        run(app, ctx, "studio.setMaterial", json!({"layer": st.layer, "effect": st.effect, "material": mu, "opacity": opacity, "merge": "studio-mat"}));
    }
    let mut emission = rgba(&m.get("emissionColor").cloned().unwrap_or_default());
    ui.horizontal(|ui| {
        ui.label(tr("Emission"));
        if ui.color_edit_button_rgb(&mut emission).changed() {
            run(app, ctx, "studio.setMaterial", json!({"layer": st.layer, "effect": st.effect, "material": mu, "emissionColor": [emission[0], emission[1], emission[2]], "merge": "studio-mat"}));
        }
    });
    let mut strength = num(m, "emissionStrength", 0.0);
    if ui.add(egui::Slider::new(&mut strength, 0.0..=20.0).text(tr("Emission Strength"))).changed() {
        run(
            app,
            ctx,
            "studio.setMaterial",
            json!({"layer": st.layer, "effect": st.effect, "material": mu, "emissionStrength": strength, "merge": "studio-mat"}),
        );
    }
}

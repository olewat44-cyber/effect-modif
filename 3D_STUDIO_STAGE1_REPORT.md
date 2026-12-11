# EffectCraft 3D Studio — Stage 1 report

Date: 2026-12-11
Version: EffectCraft 0.26.0
Status: **Stage 1 implemented in source; not compiled, not run, cloud build not executed.**
Read the “Cloud build results” and “Known bugs / unverified work” sections before treating
anything here as working.

---

## 1. Existing architecture discovered

| Area | Finding |
|---|---|
| Crates | `project` (data + `PropGroup`/`Property` tree), `keyframe` (values, keys), `time` (`Tick`, 254 016 000 000 per second), `raster` (`Image`), `effects` (effect registry, `EffectSpec`, `EffectCtx`), `render` (composition eval, `EffectHost`), `engine` (commands + `Session`), `ui-egui` (panels, windows), `gpu` (wgpu compositor). |
| Effects on layers | An effect is a `PropGroup` with `GroupKind::Effect { effect }` inside `layer.props.effects`. Every parameter is a `Property`; nested twirl-down groups are ordinary `PropGroup`s. |
| Parameters seen by an effect | `effects::flatten_params(&group, &mut |prop| ctx.value(layer, prop))` produces a flat `Params` map with `#index/` group prefixes and `@match` / `@uid` / `@name` keys. This is the same path Puppet and Paint use for their mesh/paint data. |
| Cameras | A comp has one active camera layer (`comps`, one-/two-node, animated). `render::EvalCtx` exposes `camera()` (comp-space view-projection `Mat4`), `world_matrix(layer)` and `layer_to_comp(layer)`; `EffectHost::comp_scene()` hands effects a 3×4 matrix of rows X, Y, W mapping **effect pixels → effect pixels**, with +Z away from the camera. `card3d.rs` already renders 3D cards through exactly this matrix. |
| Advanced 3D | The composition renderer already has a comp-level `advanced_3d` path (`crates/model`, `gpu/adv3d`) for 3D layers and cameras. It is a different system (whole-comp, wgpu) and was left untouched, so the per-effect scene could not reuse it without a layer-rule violation (`effects` is L2 and may not depend on `model`/`render`). |
| Layer rules | `cargo xtask layers`: nothing below L5 depends on egui/eframe/winit/rfd/cpal; L0–L4 build for wasm32. `effects` may depend on `raster`, `keyframe`, `project`; it may **not** depend on `render` or `model`. |
| UI | Panels are `egui` functions called from `app/frame.rs`; dialogs are `egui::Window`s; actions go through `crate::menus::invoke(app, ctx, "command.id", json!{…})`, i.e. through registered engine commands (the automation path). |

## 2. Design decisions

1. **The scene is effect data, not a new document.** Objects and materials are `PropGroup`s
   inside the effect instance, exactly like Puppet’s deform groups. This gives `.ecproj` save/load,
   undo/redo, keyframing and public-API access with no schema change and no migration, and old
   projects keep working.
2. **One camera: the composition camera.** The render path reads `EffectHost::comp_scene()`; there
   is no render camera of its own. The editor’s orbit camera exists only inside the preview call
   and is never serialised.
3. **Self-contained rasteriser in `effects`.** Because `effects` cannot depend on `render`/`model`,
   the rasteriser lives in `crates/effects/src/studio/` and takes only a 3×4 camera matrix, a
   screen mapping and a scene. This is a documented duplication of projection plumbing, not of the
   composition renderer.
4. **CPU first, GPU later.** The effect is registered with `gpu: false` (and is listed as
   *Partial* in `catalog.rs`). Stage 1 favours a correct, portable, memory-bounded path that also
   works where the wgpu compositor is unavailable; a wgpu pipeline can be added behind the same
   `Camera` + `Scene` interface without changing the scene format or the commands.
5. **The editor is a stateless-by-command UI.** Every edit is a `studio.*` command, so the editor,
   the automation interface and the CLI do the same things and each edit is one undo step.

## 3. New modules created

| File | Contents |
|---|---|
| `crates/effects/src/studio.rs` | Effect spec `ec.3d.studio` (Quality, Ambient Light, Light Intensity, Light Azimuth, Light Elevation, Background, Background Colour), `QUALITY`/`BACKGROUNDS`, `quality_of`, `comp_camera` (fallback view when the host knows no camera), `view_camera` (editor orbit/ortho camera), `render` (effect entry: internal render at the preset scale, then bilinear upscale), `preview` + `preview_rgba` (editor preview through the same rasteriser). |
| `crates/effects/src/studio/math.rs` | `V3`/`M4`, mat4 multiply, translate/scale/rotate X-Y-Z, `euler`, `model_to_scene` (model +Y up → scene +Y down, +Z away), `apply`/`apply_dir`, `inv3`, sRGB↔linear, lerp, plane ray helper. |
| `crates/effects/src/studio/mesh.rs` | `Kind` (Cube, Sphere, Plane, Cylinder, Cone, Torus), `Params` (size, radius, tube, height, segments, rings), `Mesh` (positions, normals, indices), generators, and `mesh_for` with a 16-entry `Mutex` cache so dragging an object reuses geometry. |
| `crates/effects/src/studio/scene.rs` | `Settings`, `Material`, `Object`, `Scene`; `parse(&Params)` (tolerant: missing/malformed values fall back), `settings`, `scene_group`, `material_group`, `object_group`, `objects`/`materials` iterators, hidden `parent`/`material` uid properties. |
| `crates/effects/src/studio/raster.rs` | `Camera` (`from_comp`, `perspective`, `orthographic`, `project`, `depth`), `Screen`, `Options`, near-plane clipping, per-sample depth buffer, 2×2 supersampling, perspective-correct attributes, GGX/Smith/Schlick PBR with ambient + emission, object-id buffer, viewport grid, premultiplied sRGB output. |
| `crates/engine/src/cmd/studio.rs` | `studio.add`, `addObject`, `removeObjects`, `duplicateObjects`, `setObject`, `addMaterial`, `setMaterial`, `removeMaterial`, `setScene`, query `studio.scene`, and `pub fn preview(PreviewRequest)` for the editor. |
| `crates/ui-egui/src/panels/studio.rs` | The editor window: toolbar (shape picker + Add Object, Move/Rotate/Scale, Perspective/Orthographic, Composition/Editor camera, Grid, Add Material, Save Project, Done), outliner (visibility eyes, multi-select, Duplicate/Delete), viewport (live preview, picking, drag manipulation, orbit/pan/zoom, axis indicator), properties (name, shape, position/rotation/scale/size, radius/height, material, parent), material editor, scene settings, materials list. |
| `docs/3d-studio.md` | User documentation. |
| `3D_STUDIO_STAGE1_REPORT.md` | This report. |

## 4. Files and modules modified

- `crates/effects/src/lib.rs` — `pub mod studio;`, `studio::specs()` added to the registry, and a
  new **3D** category placed before **3D Channel**.
- `crates/effects/src/catalog.rs` — `ec.3d.studio` listed in `PARTIAL` with what is missing (CPU
  only, no shadow maps, textures, environment maps, transparency sorting).
- `crates/engine/src/cmd.rs` — `pub mod studio;` and `v.extend(studio::specs())`.
- `crates/ui-egui/src/panels.rs` — `pub mod studio;`.
- `crates/ui-egui/src/app/frame.rs` — `panels::studio::show(self, &ctx)` after the dialogs.
- `crates/ui-egui/src/panels/effect_controls/panel.rs` — **Open 3D Studio…** button for every
  `ec.3d.studio` instance, which highlights the effect and opens the editor.
- `docs/effects.md` — regenerated counts (309 effects, 2 992 → 2 999 parameters, 1 partial) and the
  new **3D** table row. `README.md` — the effect count 308 → 309 (three places).
- `crates/project`, `crates/keyframe`, `Cargo.toml`, `Cargo.lock` — **unchanged**. No new
  dependencies, no schema change, no licence or notice changes.

## 5. Rendering architecture

```
composition frame
  └ layer buffer (Image, premultiplied)
      └ effects::render (ec.3d.studio)
          scene::parse(params)               ← objects, materials, settings
          comp_camera(ctx)  ← EffectHost::comp_scene()  (rows X, Y, W; effect px → effect px)
          raster::render(scene, camera, screen, w/div, h/div, opts)
              per object: world matrix (parent chain, ≤16) → mesh_for(kind, params) → triangles
              near-plane clip → screen-space barycentrics → depth (1/W) → PBR shade
              resolve AA → grid (preview only) → premultiplied sRGB
          upscale (bilinear) when div > 1 → layer buffer → normal compositing
```

- **Camera integration.** `comp_camera` calls `ctx.env.host.comp_scene()`; the 3×4 matrix is used
  directly (position, rotation, focal length, projection type, camera animation and comp size all
  come from it, because it is the composition camera’s own view-projection). `Camera::from_comp`
  only *inverts* that matrix to recover the eye position for shading. If a host reports no camera
  (e.g. a render path without comp camera), a documented default perspective view of the layer is
  used — the effect never invents a different *render* camera while one is available, and the
  editor camera is never used for the final render.
- **Shading.** Metallic-roughness: GGX distribution, Smith visibility, Schlick Fresnel, Lambert
  diffuse, one key light (azimuth/elevation/intensity in the effect’s parameters), hemisphere
  ambient, emission (colour × strength). Linear light internally, sRGB at the end.
- **Quality.** Draft = 1/3 scale, 1 sample; Low = 1/2 scale, 1 sample; Medium = 1/2 scale, 2×2
  samples; High = full scale, 2×2 samples. The heavy path (supersampling) is opt-in.

## 6. Camera integration findings

- The public hook effects already have for comp-camera 3D is `EffectHost::comp_scene()`
  (`render/src/fx_host.rs`), returning `Option<Scene>` with `camera: Option<[[f64; 4]; 3]>`. It is
  built exactly as `card3d.rs` expects: comp-camera × world matrix, rows X/Y/W, brought back
  through the inverse of `layer_to_comp`. Nothing had to change in `render`.
- Two-node cameras, animated cameras, focal length/FOV, pixel aspect and comp size are all already
  baked into that matrix, so 3D Studio follows them automatically; a test composition with a
  camera move is the recommended manual check.
- What is *not* available through that hook: the near/far planes and the camera’s own depth of
  field, so Stage 1 clips at the camera plane (`W ≈ 0`) only.
- The editor’s navigation camera is constructed in the same 3×4 form (`Camera::perspective` /
  `orthographic`), which is why one rasteriser serves both.

## 7. Scene serialization design

```
effects/#1 (GroupKind::Effect "ec.3d.studio")
  Quality, Ambient Light, … , Background Colour                     (effect parameters)
  #1 Scene                                   (GroupKind::Plain, match "scene")
     #1 Cube 1                               (GroupKind::Indexed, match "object")
        Visible, Position, Rotation, Scale, Shape, Size, Radius,
        Tube Radius, Height, Segments, Rings, Parent, Material       (properties)
     #2 Material 1                           (GroupKind::Indexed, match "material")
        Base Color, Metallic, Roughness, Opacity, Emission Color,
        Emission Strength
```

- Written by `scene::scene_group` / `object_group` / `material_group` using
  `effectcraft_project::build::Ids`, so uids are globally unique and never reused.
- Read back by `scene::parse` from `flatten_params`, matching on `@match` and using `@uid` for
  identity, so ids and hierarchy survive save/load and undo.
- `parent` and `material` are hidden static-only properties holding the target group’s **uid** as a
  scalar; 0 means “none” / “first material”. Missing targets are tolerated (`material_for` falls
  back, `world_matrix` stops at a missing parent, cycles stop after 16 levels).
- Malformed or future data (unknown `@match`, wrong value type, missing fields) falls back to
  defaults instead of failing: a damaged scene still opens.
- No `.ecproj` schema change, so older and newer projects stay compatible both ways.

## 8. Implemented features

- Effect **3D Studio** in a new **3D** category, addable to any layer; **Open 3D Studio…** in
  Effect Controls.
- Editor window (resizable, `.open()` close, Done, Save Project) with top toolbar, left outliner,
  centre viewport, right properties, bottom timeline area note.
- Six primitives with per-object parameters (size, radius, tube, height, segments, rings) and a
  cached mesh builder.
- Transform (position/rotation/scale), visibility, unique ids, names, material reference, parenting
  (parent chain applied to the world matrix), duplication (fresh uids), deletion (children are
  unparented, materials unassigned).
- Selection: outliner (Ctrl/Shift multi-select) and viewport picking through the object-id buffer.
- Viewport navigation: orbit, pan, zoom, perspective/orthographic, grid, world axis indicator,
  composition-camera / editor-camera switch.
- Material system: Base Color, Metallic, Roughness, Opacity, Emission Color, Emission Strength;
  multiple materials, assignment per object, deletion with fallback.
- Scene settings: Quality, Ambient Light, Light Intensity, Light Azimuth, Light Elevation,
  Background (Transparent/Colour) + Background Colour.
- Real-time rasteriser with PBR shading, depth testing, AA at Medium/High, near-plane clipping,
  transparent background, and preview reuse (cached by project revision + camera state).
- Scene persistence inside `.ecproj`; each edit is one undo step with merge keys so a drag is one
  step.
- Commands and a query for everything the editor does (`studio.*`), so automation can do the same.

## 9. Features not implemented (Stage 1 scope cut)

- **Transform gizmos as drawn handles** (arrows/rings/boxes). Manipulation is mode + drag in the
  viewport with an axis indicator; there are no clickable gizmo handles yet.
- **Shadows**, shadow maps or AO; **textures / image maps**; **environment / HDRI**; **reflection
  probes**; **bloom**; **depth of field**; **motion blur**.
- **GPU (wgpu) pipeline.** The effect runs on the CPU rasteriser; `gpu: false`.
- **Lights as objects** (only one built-in key light), **area/point/spot** lights.
- **Node editor**, procedural textures, **3D text**, **FBX import**, **instancing**, **nulls**,
  **render layers**, **material presets**.
- **Animation UI inside the editor.** Position/Rotation/Scale can be keyframed in Effect Controls
  (they are ordinary properties) and the timeline shows them; the editor’s own timeline strip is a
  placeholder.
- **Transparency sorting**: material opacity is a per-sample alpha, not a sorted blend, so a
  transparent object does not blend over an object behind it.
- **Adaptive resolution**: quality is a user choice; there is no automatic scale drop on slow
  frames. The preview is capped at 960×720.
- **Automation ids for every editor control** (only the Open button has one).

## 10. Known bugs / unverified work

**Nothing in this change has been compiled or executed.** The development machine is excluded from
local compilation by the cloud-build policy, and no cloud run was possible (see §12). Therefore:

- Type/borrow errors are possible in all new and modified files. A `rustfmt` parse of every new
  file succeeds (syntax only), which is the only automated check that was run.
- The scene group being `GroupKind::Plain` inside the effect is intentional, but Effect Controls
  will show the whole scene (objects, materials) as twirl-down groups; this is unverified visually.
- Dragging objects while the **Composition Camera** view is active uses the editor camera’s
  right/forward axes, so a drag can move an object along a direction that looks “off” in that view.
  Drag in **Editor Camera** view for predictable axes; fix the mapping to the comp camera next.
- The outliner indents one level only; deeper hierarchies are not visualised as a tree.
- After Add Object the selection is not updated from the command result (selection stays empty).
- Undo merges drags by uid; a very long drag may produce one large step.
- Effect Controls shows the nested scene properties; no custom presentation (collapsing, read-only
  uid properties) was added yet.
- The README/`docs/effects.md` counts were updated by hand to match the registry (309 effects,
  2 999 parameters); the `effects_doc_is_current` test would confirm the exact text.
- No unit tests were run; the new modules carry tests (`math`, `mesh`, `raster`, `studio`) but their
  outcome is unknown.

## 11. Performance considerations (design, not measurements)

- Internal resolution is `1/div` of the layer before upscale: Draft renders 1/9 of the pixels of
  High at the same layer size, and AA multiplies samples (2×2 = 4×) only at Medium/High.
- Meshes are cached per `(kind, params)` in a 16-entry `Mutex` cache, so interaction does not
  rebuild geometry; buffers (`depth`, `color`, `cover`) are allocated once per frame and reused
  inside the frame, never per triangle.
- Every object is one depth-tested, clipped triangle pass with a single shading evaluation per
  sample; no shadows, no textures, no CPU/GPU synchronisation (there is no GPU work at all).
- The preview is capped at 960×720 and cached by a hash of project revision + camera + size, so an
  idle editor redraws nothing; the rasteriser runs on the calling thread (no threads to manage).
- On the target machine (Celeron N3060, HD Graphics 400, 8 GB) the expected cost is dominated by
  the pixel count; nothing was measured. If it is too slow, Draft + transparent background + Zero
  objects outside the camera frame (no frustum culling yet beyond clipping) is the mitigation.
- **Not implemented yet from the low-end list:** frustum culling of whole objects, adaptive
  viewport resolution, instancing, texture resolution scaling (no textures), and VRAM budgeting
  (no VRAM use). Graceful degradation is therefore limited to quality choice and the CPU path,
  which cannot run out of VRAM and cannot crash for lack of it.

## 12. Cloud build results

**No cloud build was run. No local build was run.** Report exactly as required:

- The workspace has `.github/workflows/ci.yml` (`workflow_dispatch`, push to `main`, pull
  requests) which runs `cargo xtask ci` through `storytold/craft-common-actions`, including a
  Windows job; that is the intended cloud path and no workflow change was needed (a feature PR
  should not change `.github/workflows/`).
- The local clone is a fork (`origin` → `olewat44-cyber/effect-modif`) and **no commit, branch or
  push was made**, so no run exists. Triggering one needs either a push to that fork and a GitHub
  Actions run, or a PR into the upstream repository.
- To get a build: commit this change on a branch, push it, then run
  `gh workflow run ci.yml --ref <branch>` (or open a PR) and keep the run’s logs and artifacts.
  Alternatively run the same gates on a machine that is not this laptop:
  `cargo xtask ci --affected`.
- Until such a run is green, **Stage 1 acceptance item 10 (“cloud build succeeds”) is not met**,
  and items 1–11 below can only be checked by hand.

## 13. Manual test steps (once a build exists)

1. Build/run the app; open or create a composition (e.g. 1920×1080, 30 fps).
2. Add a Solid layer and position it at the comp centre.
3. Effect ▸ 3D or Effects & Presets ▸ 3D ▸ **3D Studio**. The layer shows a grey cube (or
   transparent background if the camera cannot see it), and Effect Controls lists Quality, Ambient
   Light, Light Intensity, Light Azimuth, Light Elevation, Background and Background Colour.
4. Click **Open 3D Studio…** — the editor window opens with the cube in the outliner.
5. Add a Sphere, a Torus and a Plane; select them, drag in the viewport, switch Move/Rotate/Scale;
   check the outliner selection and the properties panel follow.
6. Orbit (right drag), pan (middle drag), zoom (wheel), switch Perspective/Orthographic, toggle
   Grid and the editor camera.
7. Change Base Color, Metallic, Roughness, Opacity and Emission; add a second material and assign
   it to one object.
8. Add a camera layer to the comp, animate its position and orientation: the **Composition
   Camera** view of the scene must move with it, and the layer in the comp must match that view.
9. Change the comp resolution/aspect: the rendered scene must follow.
10. In Effect Controls, keyframe an object’s Position (the scene group’s object Position property)
    at two times; scrub the timeline; the object must move.
11. Save the project (Ctrl/Cmd+S), close the app, reopen it: objects, materials, transforms,
    parenting and the setup must be back. Undo/redo each edit once.
12. Check a project saved before this change still opens and renders (no schema change).

## 14. Recommended next stage (Stage 2)

1. **Compile and green CI**; then fix whatever the compiler reports (highest priority).
2. GPU path: a wgpu pipeline behind the same `Camera` + `Scene` interface, chosen by a
   `Renderer` parameter, keeping the CPU path as fallback (and for `wasm`).
3. Shadow map (one directional light), then textures + UVs, then environment/HDRI lighting.
4. Transform gizmos (drawn handles with hit testing) and correct drag axes in the comp-camera view.
5. Adaptive viewport resolution + object-level frustum culling + a VRAM/quality budget for the
   low-end target.
6. Timeline integration: keyframe buttons per object property in the editor, animation playback in
   the viewport.
7. Then: lights as objects, instancing, nulls, 3D text, node editor, FBX import (documented
   limitations).

## 15. Important modified files

New:
- `crates/effects/src/studio.rs`
- `crates/effects/src/studio/{math.rs, mesh.rs, scene.rs, raster.rs}`
- `crates/engine/src/cmd/studio.rs`
- `crates/ui-egui/src/panels/studio.rs`
- `docs/3d-studio.md`
- `3D_STUDIO_STAGE1_REPORT.md`

Modified:
- `crates/effects/src/lib.rs`
- `crates/effects/src/catalog.rs`
- `crates/engine/src/cmd.rs`
- `crates/ui-egui/src/panels.rs`
- `crates/ui-egui/src/app/frame.rs`
- `crates/ui-egui/src/panels/effect_controls/panel.rs`
- `docs/effects.md`
- `README.md`

Unchanged on purpose: `Cargo.toml`, `Cargo.lock`, `crates/project`, `crates/keyframe`,
`crates/render`, `crates/gpu`, licenses and notices.

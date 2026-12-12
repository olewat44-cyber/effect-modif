# EffectCraft 3D Studio — Stage 1.3.1

Critical bug fixes and targeted performance work on the existing 3D Studio. No new features, no
UI redesign, no dependency changes. Everything below is left uncommitted and unpushed.

**Not verified:** this stage was done by static code inspection only. No `cargo build`, `cargo check`,
`cargo test` or runtime measurement was run (that is a rule of this stage). Cloud compilation and
the manual tests below are still to be done. No benchmark number in this report is measured.

---

## 1. Root cause of the primitive creation failure

**The Add Object command needed a scene that the effect did not have yet.**

`studio.addObject` (and every other scene command) required the effect's `Scene` group:

```rust
let sc = fx.sub_mut(scene::SCENE).ok_or_else(|| bad(CMD, "the scene is gone"))?;
```

Only `studio.add` built that group (it pushes a `Scene`, a `Material 1` and a `Cube 1`). A 3D Studio
effect added the normal way — Effect ▸ 3D Studio in Effect Controls, i.e. `effect.apply` →
`effectcraft_effects::instantiate` — contains **only the effect's own parameters**. It has no `Scene`
group, because the scene is not a declared effect parameter.

So the real sequence on a freshly applied effect was:

1. Studio window opens on the effect (its uid is correct, `studio.scene` succeeds).
2. `studio.scene` finds no `scene` group, so it returns an empty object list. The Outliner shows
   "No objects. Use Add Object." and the viewport shows an empty grid. Everything looks ready.
3. Clicking Add Object runs `studio.addObject`, which fails at `fx.sub_mut(SCENE)` with
   "the scene is gone".
4. `Session::edit` sees an `Err` from its closure and leaves the project untouched.

So the click changed no scene data at all: no object, no UID, no selection, no Outliner row, no
preview change. The same held for Add Material and Duplicate (nothing to duplicate).

The button path itself was correct: `Add Object` → `crate::menus::invoke("studio.addObject")` →
`run_engine` → `Session::execute` → `add_object`. The bug was in the scene data, not the wiring.

## 2. How creation works now

`crates/engine/src/cmd/studio.rs`:

- **`ensure_scene(ids, fx)`** — returns the effect's `Scene` group, and creates it (`scene::scene_group`)
  when the effect has none. Used by `add_object`, `add_material`, `remove_material`.
- **`ensure_material(ids, sc)`** — returns the first material uid, and creates `Material 1` when the
  scene has no material, so a new object always has a material to point at.
- **`add_object`** now:
  - creates the scene and the first material on demand,
  - allocates the object group through `Ids`, so `proj.next_id` advances and the uid is unique,
  - names it by shape and count (`Cube 1`, `Cube 2`, …) unless `name` is given,
  - places it at the layer centre, stepped 24 px down and right per existing object, so a second and
    third object are visible instead of buried inside the first,
  - selects it (`selected_props`), selects the layer (`selected_layers`) and returns
    `{layer, effect, object, name}`,
  - bumps the session revision through `Session::edit`, which is what makes the Outliner and the
    viewport redraw on the next call.
- **`no_scene(cmd)`** — one clear message for commands that still need an existing scene
  (`setObject`, `removeObjects`, `duplicateObjects`, `removeMaterial`), and `target()` now says
  "apply it from the Effects panel, or run studio.add" when a layer has no 3D Studio effect.

Because the scene lives in the effect's property tree, new objects save with the project and each
creation is one undo step (`Add 3D Object`), and redo/undo restore them with the rest of the effect.

All six shapes go through the same path — `SHAPES` in the editor: Cube, Sphere, Plane, Cylinder,
Cone, Torus. `mesh::Kind::from_name` accepts any of them by label; an unknown name is an explicit
error, not a silent cube.

## 3. Performance findings (static inspection, no profiler)

The Stage 1.3 code still re-did a lot of work per frame. What the code does, in the order a preview
runs:

| Stage | What it did | Finding |
| --- | --- | --- |
| UI interaction | `studio.scene` executed up to **4× per frame** (outliner, properties, click picking, drag start, drag) | Each call re-evaluated the whole effect and re-parsed the scene. Pure overhead, multiplied during orbit. |
| Camera | one camera matrix, plus a `view_camera` for the axis indicator | Cheap. |
| Scene traversal | `flatten_params` + `scene::parse` + `world_matrix` per object | Needed, but was repeated by the UI as above. |
| Mesh / cache | `mesh::mesh_for` — mutex + linear scan of ≤16 entries | Cheap, kept. |
| Culling | 8 corners × `project` per object | Cheap, kept. |
| Clipping + raster | `draw_triangle` allocated **two `Vec`s per triangle** (`poly`, `w`) | Thousands of heap allocations per frame on a 10–20 object scene. |
| Inner loop | 2 divisions per barycentric weight, 6 divisions per sample for attributes | Divisions dominate the sample loop. |
| Shading | `srgb_to_linear` (a `powf`) **per channel per sample**, `powi(5)` per channel, `up` and `emission` re-evaluated per channel | The most expensive per-pixel work, and most of it was loop-invariant. |
| Depth | `f32` compare + store per sample | Already minimal, kept. |
| Buffers | `color`, `cover`, `ids`, `depth`, `out` freshly allocated (≈15 MB at 960×720) every render | Allocation + zeroing per frame, and per drag frame. |
| Texture | `ctx.load_texture` created a **new** GPU texture for every new frame | New GPU allocation and free per orbit step. |
| Grid | segments memoised by step (Stage 1.3) | Kept; the segments are already reused. |

The interaction path is therefore dominated by (a) repeated scene evaluation, (b) per-sample shading
and division work, (c) per-frame buffer and texture churn.

## 4. Optimizations implemented, and why

`crates/effects/src/studio/raster.rs`

1. **Prepared material** (`Prepared`, `Prepared::new`): base colour and emission converted to linear
   light **once per object**, not once per sample. Removes 3 `powf` per shaded sample; the keys and
   the two-sided test are unchanged, so the picture is the same.
2. **One Fresnel power and one specular denominator per sample** instead of three of each
   (`shade`). Same formula, fewer `powi`/divide operations.
3. **Barycentrics with a precomputed `1/area`**, and attribute interpolation with **one reciprocal
   per sample** (`raster`): vertex attributes are pre-multiplied by `1/W` once per triangle, so the
   inner loop is adds and multiplies; the per-sample `1/iw` divides position and normal together.
4. **No heap in the triangle path** (`draw_triangle`): the clipped polygon is `[Vertex; 4]` on the
   stack (a triangle clipped by one plane has at most four vertices) and the three depths are an
   array.
5. **Reused scratch buffers** (`SCRATCH` thread-local `Buffers`): colour, coverage, id and depth
   buffers are kept between previews and only cleared, so a frame at the same size allocates nothing.
6. **Grid segments** stay memoised (Stage 1.3) and are fetched once per frame.

`crates/ui-egui/src/panels/studio.rs`

7. **One `studio.scene` per frame** (`scene_info`, cached in egui temp data by
   `(revision, layer, effect)`): the outliner, the viewport picking and the properties share it. The
   cache is keyed by the session revision, so any command invalidates it — no stale scene.
8. **Texture reuse**: the cached `TextureHandle` is updated with `set()` instead of `load_texture()`,
   so the GPU texture is uploaded into, not re-created, on every camera or scene change.

`crates/effects/src/studio/perf.rs` (new, no dependencies)

9. **Lightweight instrumentation**: `Stats { eval_us, camera_us, setup_us, raster_us, grid_us,
   resolve_us, triangles, samples, objects }`, written by the engine command (`eval_us`,
   `camera_us`) and the rasteriser (the rest), read with `perf::last()`. It costs a handful of
   `Instant::now()` calls per preview — never per pixel, because a per-sample timer would distort
   what it measures. The viewport shows the breakdown whenever the pointer is over it, next to
   `W × H · Camera · ms`.

### What each counter covers

| Counter | Covers |
| --- | --- |
| `eval_us` | comp/layer lookup, `EvalCtx`, `flatten_params`, `scene::parse` |
| `camera_us` | `comp_camera`/`view_camera` and the screen mapping |
| `setup_us` | `world_matrix`, mesh cache lookup, culling, vertex transform |
| `raster_us` | near-plane clipping, barycentrics, depth test, shading (shading is **inside** this, see limitations) |
| `grid_us` | the editor grid |
| `resolve_us` | sample resolve, background, sRGB encode, premultiply |
| `triangles`, `samples`, `objects` | workload, so a time can be read against what produced it |

## 5. Fixed resolution is preserved

Unchanged from Stage 1.3 and re-checked by reading the code:

- The viewport renders at `w × h` taken from the actual widget rectangle
  (`(rect.width() as u32).min(960)`, same for height). There is no half-resolution branch anywhere:
  `rw`/`rh` no longer exist.
- `aa = 1` at the preview; the grid is drawn into the same full-resolution image, so grid lines stay
  one pixel wide and sharp.
- Interaction only sets `fast_shading`, which changes `shade()` (Lambert + ambient + emission, no
  specular) and nothing else. Resolution, grid, culling and geometry are identical.
- `fast_shading` is part of the preview cache key, so the full model is rendered again as soon as
  the drag or scroll stops, with no flicker and no leftover low-quality frame.
- The final composition render (`studio::render`) always passes `fast_shading: false`, and the grid
  is never drawn there.

## 6. Preserved behaviour

Orbit (right drag and left drag away from an object), pan (middle drag), zoom (wheel), the ±89°
pitch clamp, 360° yaw, the composition camera toggle, the grid on the X–Z plane at `y = 0`, the red X
and blue Z axes, the camera axis indicator, picking, move/rotate/scale, mesh caching, and the
conservative frustum culling are all unchanged. The editor camera stays independent of the
composition camera. No other EffectCraft system was touched.

## 7. Files changed

| File | Change |
| --- | --- |
| `crates/engine/src/cmd/studio.rs` | `ensure_scene`, `ensure_material`, `no_scene`; `add_object` creates the scene/material, offsets the default position, returns the name; diagnostics; preview timing |
| `crates/effects/src/studio/raster.rs` | `Prepared` material, faster `shade`, branch-free ortho path, `1/area`, per-sample reciprocal, stack clipping, scratch buffers, timings |
| `crates/effects/src/studio/perf.rs` | new: `Stats`, `store`, `last`, `ms` |
| `crates/effects/src/studio.rs` | `pub mod perf` |
| `crates/ui-egui/src/panels/studio.rs` | `scene_info` (one evaluation per frame), texture `set()` reuse (with `mut` binding for `E0596`), timing readout, create feedback |

## 7a. Compile fix (cloud build round 1)

**Error:** `E0596: cannot borrow c.tex as mutable, as c is not declared as mutable` at
`crates/ui-egui/src/panels/studio.rs:226-227`.

**Cause:** the texture-reuse branch of `preview()` bound the cached value as
`Some(c) => { c.tex.set(img, TextureOptions::LINEAR); c.tex }`. `TextureHandle::set` needs a mutable
borrow of the handle, so the binding must be mutable. The other branch (`None =>
ctx.load_texture(...)`) does not borrow a cached value and needs no change.

**Fix (minimal):** `Some(c)` → `Some(mut c)`. The texture caching itself is unchanged: the same
`TextureHandle` is still updated in place and reused, and no clone, allocation or `unsafe` was
added.

**Verified:** `rustfmt --edition 2024` on the file, exit 0 (it parses). Not verified: the build — no
local `cargo` run is allowed; the next cloud build confirms it.

## 8. Tests performed

- Reading the whole creation pipeline: UI callback → `menus::invoke` → `run_engine` →
  `Session::execute` → `add_object` → `Node` push → `proj.next_id` → revision bump → `studio.scene`.
- Reading the whole preview pipeline: `PreviewRequest` → `engine::preview` → `scene::parse` →
  `studio::preview` → `raster::render` → `preview_rgba` → texture.
- `rustfmt --edition 2024` on all changed files: exit 0 (so the files parse).
- `git status`: five modified files, one new file, nothing committed or pushed.

## 9. Tests not performed

- **No compile or clippy run** (not allowed in this stage). Type errors are possible and must be
  fixed from the cloud build.
- **No runtime test.** Not verified: that a primitive is created on a freshly applied effect, that
  it is selected and appears in the Outliner and viewport at once, and that the picture is unchanged.
- **No measurements.** The counters exist, but no number has been read from a running build. The
  Test A/B/C (1, 10, 20 primitives) procedure below has not been run.

### Test procedure for the next step

1. Apply 3D Studio to a 1920×1080 comp layer (empty effect), open the 3D Studio window.
2. Add all six shapes. Each must appear, be selected, show in the Outliner, and get a unique UID
   (`studio.scene` lists them).
3. Undo six times, redo six times; save, close, reopen the project — the objects must come back.
4. Orbit, pan and zoom with the pointer over the viewport: read `scene/camera/setup/raster/grid/
   resolve` in the bottom-left readout. Record them for 1, 10 and 20 objects, still and moving.
5. Compare with Fast Shading off/on (drag vs rest) to estimate the shading share of `raster_us`.
6. Check the grid stays sharp, object edges stay clean, and the frame returns to full quality when
   the drag stops.

## 10. Remaining limitations

- The preview is still a CPU rasteriser at full resolution on one thread. On a Celeron N3060 at
  960×720 the sample loop remains the cost; the changes remove avoidable work, they do not make the
  loop cheap.
- Per-sample shading time is not separated from `raster_us` (a per-sample timer would cost more than
  it measures). The Fast Shading comparison is the honest way to estimate it.
- Coverage is still order-dependent: objects are drawn in scene order with a depth test but without
  sorting, and opacity is accumulated rather than blended, as before.
- The grid is redrawn per frame into the colour buffer (its line set is cached). A separate cached
  image would need invalidation on every camera move, so it is not worth it.
- TAA, shadows, textures and a GPU path remain out of scope for this stage.
- Low-end hardware was not available for measurement; no claim is made about the frame rate.

## 11. Ideas considered and skipped

| Idea | Why skipped |
| --- | --- |
| Render during interaction at lower resolution | Explicitly forbidden; the viewport must keep its full size and the grid must stay sharp. |
| Multi-threaded tile rendering | Large change to the renderer and its buffer ownership; would need real measurements first. |
| GPU (`wgpu`) preview path | Architecture change, out of scope for a bug-fix stage. |
| Caching the parsed scene between frames | Duplicates the project's revision logic and risks a stale scene. |
| Removing frustum culling | Profiling is not available; with 20 objects it is cheap, and it is correct. |
| `unsafe` SIMD in the inner loop | Correctness risk and unmeasurable here; the arithmetic changes made first are safe and testable. |
| Sorting triangles front-to-back | Would change nothing for opaque draws with a depth test, and transparency sorting is a later stage. |

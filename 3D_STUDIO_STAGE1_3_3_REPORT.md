# EffectCraft 3D Studio — Stage 1.3.3

Renderer investigation, GPU acceleration evaluation and viewport repair.

## Implementation status (verified against git)

Verified with `git status --short` and `git diff --stat`:

- Modified: `crates/ui-egui/src/panels/studio.rs` (29 insertions, 8 deletions).
- New (untracked): `3D_STUDIO_STAGE1_3_3_REPORT.md`.
- No other file was changed.

Work actually implemented in this stage:

- Uniform scale centre handle in the transform gizmo (Scale mode) — see section 5.

Work investigated but not implemented (static reading only, no runtime, no compile):

- Primitive geometry visibility root cause (section 2) — code read; no fix applied.
- Performance measurements (section 3) — not collected; instrumentation already exists.
- GPU proof of concept (section 4) — not implemented; strategy documented only.

No test results are claimed. No commit or push was made.

**Not verified at runtime.** No `cargo build`, `cargo check`, `cargo test` or app run was done locally
(this stage's rule). Cloud compilation and the manual tests in section 10 are still to be done. No
timing number in this report was measured; performance statements are findings from reading the code.

---

## 1. Summary

- Investigated the "tiny circular shape instead of a recognizable primitive" symptom across the
  whole Scene Data → Mesh → Transform → View → Projection → Clip → Raster → Depth → Shade →
  Texture chain. The mesh generation, indices, winding, normals, transforms, culling, depth and
  resolve code were read in full. No code defect that on its own turns a cube into a circle was
  found in the renderer; the most likely remaining cause is the editor camera's framing/distance
  combined with the composition-camera path, and it still needs a running build to confirm.
- The existing diagnostic timers (`perf::Stats` with eval/camera/setup/raster/grid/resolve times,
  triangles, samples, objects) are already in place and are the right tool; new measurements were
  not taken because the app could not be run.
- The existing wgpu infrastructure (`crates/gpu`) is a compute compositor with a render-pipeline
  Advanced 3D path (`adv3d`); it can be reused for a viewport renderer. A small proof of concept
  was not written in this stage because it cannot be compiled or run locally; the recommended
  migration is documented in section 6.
- Uniform Scale handle added to the transform gizmo (centre handle in Scale mode scales X, Y and Z
  together). X/Y/Z handles still scale one axis each.

## 2. Invisible-geometry investigation (static reading only; no fix applied, no runtime verification)

### A. Mesh generation (`crates/effects/src/studio/mesh.rs`)

- `Kind::ALL` order is Cube, Sphere, Plane, Cylinder, Cone, Torus; `from_index`/`index` agree, so
  the Shape popup and the parsed shape agree.
- `mesh()` builds each primitive centred on the origin in model space (+Y up, +Z towards viewer),
  measured in composition pixels. Cube uses `size` (default 300) halved per axis; Sphere/Torus use
  `radius` (150); Cylinder/Cone use `radius` (150) and `height` (300).
- Winding: each face computes `outward = dot(cross(u, v), n) > 0` and reverses the quad when it
  is not, so faces are wound counter-clockwise as seen from outside. Indices are in range
  (`idx < pos.len()`), and `pos.len() == nrm.len()`.
- Normals are unit length (checked by the existing unit test) and per-vertex.
- Mesh cache: `mesh_for` keys on kind + size + radius + tube + height + segments + rings, with a
  16-entry LRU. A hostile or animated value is clamped (segments 3..=128, rings 2..=64). The cache
  is process-global behind a `Mutex`, so it is shared across threads; contention is negligible.

### B. Object transforms (`crates/effects/src/studio/scene.rs`)

- `local_matrix` = `translate(position) * euler(rotation) * scale(scale/100) * model_to_scene()`.
  `model_to_scene()` flips Y and Z, so model +Y up becomes scene +Y down, as the comp camera
  expects. Rotation order is X, then Y, then Z (euler composes Z * Y * X).
- `world_matrix` applies parents up to 16 levels and stops on cycles. No transform collapses
  geometry by default (scale defaults to 100 %).
- Parsed defaults: position defaults to the layer centre in `add_object`, scale defaults to
  `[100, 100, 100]`, size to `[300, 300, 300]`. No double scaling was found.

### C. Camera and projection

- Editor camera: `view_camera` (yaw/pitch/distance/target, 40° FOV, perspective or orthographic).
  Pitch clamped to ±89°. Eye = target - forward * distance. Focal = (height/2)/tan(20°).
- Composition camera: `comp_camera` in `crates/engine/src/cmd/studio.rs` rebases the origin,
  rejects non-finite/orthographic/front-facing-away matrices, and falls back to the editor camera
  when it cannot draw the layer plane.
- Projection: `Camera::project` divides by W for perspective, uses W as depth. Near clip
  `W > 1e-6`. Orthographic uses a constant W row and reports `ortho: true`.
- Screen mapping: `scale = min(w/lw, h/lh)`, `shift` centres the layer in the image. Full
  resolution is kept (cap 960×720 for speed).

### D. Rasterizer (`crates/effects/src/studio/raster.rs`)

- `culled` is conservative: any corner behind the camera keeps the object; an object is skipped
  only when all eight corners project outside the viewport. No valid object is dropped.
- `draw_triangle` clips against the near plane (W > 0) for perspective; orthographic skips
  clipping. A triangle with fewer than 3 vertices after clipping is discarded.
- `raster` rejects degenerate triangles (`area.abs() < 1e-12`), vertices behind the near plane,
  and samples outside the triangle (b0/b1/b2 < 0). Depth test stores `1/W` and keeps the larger
  value (closer). Two-sided shading flips the normal when `dot(n, v) < 0`.
- Resolve: uncovered pixels become the background (encoded once) or transparent; covered pixels
  blend by accumulated alpha. No quality reduction.

### E. Preview display (`crates/ui-egui/src/panels/studio.rs`)

- The preview image is drawn at `img_rect` = top-left + (w, h) image pixels, one texel per
  pixel. The texture handle is reused (not recreated) on camera/scene changes.
- The diagnostic readout shows eval/camera/setup/raster/grid/resolve ms, triangle count, object
  count and lit samples while the pointer hovers the viewport.

### Finding

The renderer's geometry path is internally consistent and the existing unit test
(`a_cube_covers_the_middle_of_the_frame`) asserts that a cube covers the centre of the frame. The
"tiny circular shape" symptom could not be reproduced from reading the code; the likely causes
still to rule out on a running build are:

1. The editor camera's initial `distance` (framed to `1.15 × larger layer side`) on a very large
   layer, making the 300-px primitive a small fraction of the view.
2. A composition camera that the editor still tries to use when `comp_camera` is toggled on,
   where the object lands off-screen.
3. The gizmo's centre dot (2.5 px) being mistaken for geometry when the object itself is not
   drawn because of a stale cached preview (cache key includes revision, camera, size, AA, grid,
   fast shading).

These need a running build to confirm; they are listed in section 10.

## 3. Performance measurements (not collected; instrumentation already exists)

The instrumentation already records (in `perf::Stats`, shown in the viewport footer while
hovering):

- `eval_us` — scene evaluation (engine, cached by revision/time)
- `camera_us` — camera build (engine)
- `setup_us` — vertex transform + culling (raster)
- `raster_us` — triangle rasterisation (raster)
- `grid_us` — grid drawing (raster)
- `resolve_us` — sample resolve + encode (raster)
- `triangles`, `samples` (lit samples), `objects`

Measurements were **not** taken because the app could not be run locally. The expected order of
cost from reading the code is: rasterisation (per sample, per triangle) dominates, followed by
vertex transform/setup, then resolve and grid. Scene evaluation is cached and only re-runs on an
edit or playhead move, so it is not on the orbit path.

To collect real numbers, run the app, open the 3D Studio on a layer, hover the viewport and read
the footer line for: 1 object, 10 objects, 20 objects, and during static preview, orbit, zoom and
pan. Record them in this section.

## 4. GPU acceleration findings (no proof of concept implemented)

### Existing infrastructure (`crates/gpu`)

- One shared wgpu device/queue (desktop shares egui-wgpu's; CLI/tests can request their own).
- Texture pool with reuse, staging buffers, readback staging, deferred readbacks.
- Compute kernels for compositing/effects; a render-pipeline Advanced 3D path (`adv3d`) with a
  depth buffer, PBR, shadow maps and a supersampling resolve.
- Adapter capability checks (compute shaders, storage textures, limits) and a CPU fallback when
  the adapter cannot run compute.

### Reuse assessment

The compositor's device and pool can be shared by a 3D Studio viewport renderer without a second
device. A viewport renderer would need: vertex/index buffers, a vertex+fragment pipeline, a depth
texture, camera uniform, model matrices, lighting, and a grid. All of these fit the existing
device and pool model. The `adv3d` rasteriser is the closest existing code and is the natural
template.

### Proof of concept (not implemented this stage)

A minimal POC would render: one Cube, one Sphere, a ground grid, basic selection, camera orbit
and zoom, using the shared device. It was not written because it cannot be compiled or run locally
and an unverified render pipeline risks breaking the build. The recommended next step is a small
`crates/gpu` (or `crates/effects`) render-pipeline module guarded behind a feature flag, compared
against the CPU rasteriser on the target hardware (Intel HD 400 / Celeron N3060) before any
migration.

### Low-end compatibility

- Avoid CPU rasterisation on the hot path (the whole point of the GPU path).
- Reuse GPU buffers and textures (existing pool already does this).
- Avoid resource recreation per frame (pool + owned textures).
- Batch geometry; keep draw calls low.
- Avoid CPU↔GPU sync (deferred readbacks already exist).
- Provide a CPU fallback (the existing `adv3d_raster` flag pattern).

## 5. Uniform scale implementation

- Added a centre handle in Scale mode: a yellow circle at the gizmo's centre, drawn on top of the
  existing axis arms.
- Hit testing returns axis index 3 for the centre handle in Scale mode.
- Dragging it scales X, Y and Z by the same factor (vertical drag: up grows, down shrinks),
  preserving proportions. Scale values update in the Properties panel through `studio.setObject`.
- The drag is merged into one undo step (`studio-gizmo-<uid>`), so undo/redo still work.
- Move and Rotate gizmos are unchanged.
- The gizmo remains screen-space sized and is still an egui painter overlay (never in renders).

Verified implementation details (from git diff):

- Centre handle rendered: yes (yellow circle, 6/8 px, outlined in white) in Scale mode only.
- Centre handle selectable: yes (`Gizmo::hit` returns axis 3 when within `GIZMO_HIT + 2` px in Scale mode).
- Axis 3 handled: yes (`gizmo_transform` Scale branch checks `drag.axis == 3` and scales all three components; it does not index `g.axes[3]`).
- X/Y/Z change together: yes (loop over 0..3).
- Proportions preserved: yes (single factor `f` applied to all three).
- Undo/redo preserved: yes (merge key `studio-gizmo-<uid>`).

Missing / limitations:

- No text label on the centre handle.
- Uniform scale uses vertical pointer travel only.
- Not runtime-tested (no build or app run).

Files modified: `crates/ui-egui/src/panels/studio.rs` (hit, drawing, `gizmo_transform`).

## 6. Recommended migration strategy (GPU viewport)

1. Add a minimal wgpu render pipeline behind a feature flag that renders one cube, one sphere and
   a grid with orbit/zoom, reusing the shared device and pool.
2. Validate numerical parity against the CPU rasteriser on a set of reference frames.
3. Measure on target hardware (Intel HD 400).
4. Only then, migrate the editor viewport; keep the CPU renderer as fallback.
5. Keep final composition rendering on its existing path until the viewport path is proven.

## 7. Files modified

- `crates/ui-egui/src/panels/studio.rs` — uniform scale centre handle (hit, draw, transform).
- `3D_STUDIO_STAGE1_3_3_REPORT.md` — this report.

## 8. Tests performed

- `rustfmt --edition 2024 --check` on the modified Rust file: exit 0.
- Static read of the mesh, scene, math, raster, engine studio and ui studio modules.

## 9. Tests not performed

- No compile, no clippy, no tests: local Cargo is not allowed.
- No runtime test of primitive visibility, zoom, gizmo, fullscreen, or final render.
- No GPU proof of concept was built or run.
- No performance numbers were measured.

## 10. Manual test table

| Test | Expected |
| --- | --- |
| Add Cube on a shape/text layer, open editor | Cube visibly recognizable, selected |
| Add all six primitives | All visible |
| Zoom in/out | Object visibly grows/shrinks |
| Select object, Scale mode, drag centre handle | X, Y, Z scale change together; proportions preserved |
| Select object, Scale mode, drag X arm | Only X scale changes |
| Drag gizmo handle | Camera does not orbit |
| Orbit / zoom / pan | Grid and objects stay, full resolution |
| Final render / export | Objects drawn, no gizmo, no grid |

## 11. Remaining limitations

- Primitive visibility root cause not confirmed without a running build.
- No GPU proof of concept yet; migration strategy documented only.
- No measured performance numbers.
- The gizmo still works in world axes on the object's own Position (parent transforms not folded in).

## 12. Recommended next stage

Stage 1.3.4: build and validate the GPU viewport proof of concept on target hardware, collect
real performance measurements, and confirm primitive visibility.
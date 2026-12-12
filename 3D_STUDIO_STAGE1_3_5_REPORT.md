# EffectCraft 3D Studio — Stage 1.3.5

Sphere depth/transparency fix, Composition Camera integration and performance diagnosis.

**Not verified at runtime.** No `cargo build`, `cargo check`, `cargo test` or app run was done locally.
Cloud compilation and the manual tests in section 9 are still to be done.

---

## 1. Sphere root cause

The rasteriser has no backface culling: it draws every triangle, including back-facing ones.
A triangle whose screen-space signed area is negative was rasterised with a negative
`inv_area`. That inverts the barycentric signs, so the inside-test rejects real interior
pixels and the interpolation produces garbage. For the Cube this is rarely visible because its
six large faces rarely project as small negative-area triangles. The Sphere has many small
triangles, including side-on and near-degenerate ones, so the garbage shows up as transparent
or see-through patches.

The depth buffer itself is not the cause (it was fixed in Stage 1.3.4); the Sphere's material
opacity defaults to 1.0 and is correct.

## 2. Sphere fix and affected files

- `crates/effects/src/studio/raster.rs`: when a triangle's screen-space area is negative, swap
  vertices 1 and 2 (screen positions, `1/W`, positions and normals) so the area becomes positive
  before computing barycentrics. This keeps the double-sided Plane working and makes every
  closed primitive (including the Sphere) rasterise correctly. No per-primitive special case.

Other primitives retain their existing behaviour.

## 3. Composition Camera architecture findings

Two camera paths exist, by design:

- Editor Camera (`view_camera` in `crates/effects/src/studio.rs`, driven by the editor's
  yaw/pitch/distance/target): used for viewport navigation. It is temporary and is not stored.
- Composition Camera: the comp's camera, brought into the layer's effect space by the host
  (`FxHost::comp_scene`, which already rebases by the effect origin). The final render always
  uses it (`render` calls `comp_camera(ctx, ctx.layer_size)`). The editor can preview it with
  the "Composition Camera" toggle.

The preview (engine `comp_camera`) and the final render (effects `comp_camera`) must agree.
The engine's version rejects non-finite matrices, orthographic cameras (constant W row) and
cameras that do not look at the layer plane, falling back to the editor view. The effects'
version previously accepted all of those, so a comp camera that is orthographic or off-plane
produced a broken or empty final render.

## 4. Camera integration changes

- `crates/effects/src/studio.rs` (`comp_camera`): added the same finite / orthographic /
  centre-in-front checks as the engine's preview version, falling back to the default
  perspective view when they fail. This makes the final render robust and consistent with the
  preview.
- `crates/ui-egui/src/panels/studio.rs` (preview cache key): added the active composition
  time to the cache key, so an animated composition camera invalidates the cached preview
  instead of showing a stale frame.

No Editor Camera navigation behaviour was changed. The fallback behaviour is preserved.

## 5. Performance instrumentation findings

The existing `perf::Stats` instrumentation covers:

- `eval_us`: comp/layer lookup, parameter evaluation, scene parse (engine `preview`).
- `camera_us`: editor or composition camera plus the screen mapping (engine `preview`).
- `setup_us`: world matrices, mesh cache lookups, frustum culling, vertex transforms (rasteriser).
- `raster_us`: near-plane clipping, triangle rasterisation, depth test, shading (rasteriser).
- `grid_us`: editor grid (rasteriser).
- `resolve_us`: sample resolve, background, sRGB encode, premultiply (rasteriser).
- `triangles`, `samples` (depth-tested), `objects` (after culling).

The readout is shown in the editor viewport (ms per phase). No new diagnostic system was added.

## 6. Actual measurements

None collected: no local build or run was performed. The numbers must come from the viewport
diagnostic readout during the user's manual test. The instrumentation is ready to report them.

## 7. Remaining performance bottlenecks

By code inspection, the largest costs on this hardware class are:

- `raster_us`: full-resolution CPU rasterisation at 1..2 samples per pixel, with per-sample
  shading (GGX/Smith/Schlick in the static path). This is the dominant cost.
- `resolve_us`: per-pixel resolve and sRGB conversion.
- `setup_us`: per-object mesh cache is effective, but `world_matrix` is recomputed for every
  object every frame and frustum culling projects all 8 corners per object.
- `eval_us`: scene re-parse only happens when the cache key (layer, effect, revision, time)
  changes; orbit/zoom reuse the cached scene. Camera movement alone does not re-evaluate.

Quality settings already reduce resolution/samples (Draft 3x, Low 2x, Medium 2x2, High 1x2).
No change was made to quality defaults.

## 8. GPU migration assessment

The bottleneck is CPU rasterisation (shading plus resolve), not scene evaluation or matrix work.
The existing wgpu infrastructure (the `gpu` crate, `classic3d`, shaders under
`crates/gpu/src/shaders`) could host a future proof of concept, but migration is out of scope
for this stage and was not started. The CPU rasteriser remains the active path.

## 9. Manual testing instructions

1. Apply 3D Studio to a layer, open the editor, Add Cube and Add Sphere side by side.
2. Expected: the Sphere is opaque and occludes the Cube behind it; objects in front stay visible.
3. Add a second Sphere behind the first: depth sorting should be correct.
4. Toggle "Composition Camera": move or animate the comp camera; the objects should follow.
5. Confirm the final render (outside the editor) uses the comp camera and matches the preview.
6. Read the viewport diagnostic (ms per phase) during orbit and zoom; note the largest phase.
7. Exercise all six primitives, Move/Rotate/Scale gizmos (including the centre uniform-scale
   handle), undo/redo, fullscreen and final render/export.

## 10. Known limitations

- No runtime verification of any change.
- Performance numbers not collected; to be taken from the readout.
- Orthographic comp cameras still fall back to the default perspective view (unchanged).
- No GPU migration performed.
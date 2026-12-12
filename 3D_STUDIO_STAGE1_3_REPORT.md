# EffectCraft 3D Studio — Stage 1.3 report

Date: 2026-12-12
Version: EffectCraft 0.26.0
Scope: Smart viewport performance optimization without preview resolution reduction.

## 1. Identified performance bottlenecks

Investigated before changing anything:

- **Interaction resolution reduction.** `crates/ui-egui/src/panels/studio.rs` halved the preview
  width and height while dragging or scrolling (`(w / 2)`, `(h / 2)`). This caused pixelated grid
  lines and blurry object edges. Removing it raises the per-frame pixel count by up to 4×.
- **Full PBR shading per sample.** `shade()` in `raster.rs` computes GGX/Smith/Schlick specular
  for every covered sample. This is the most expensive per-pixel work and is unnecessary while
  the camera moves.
- **No frustum culling.** `render()` transformed every vertex of every visible mesh into scene
  space and iterated every triangle, even for objects fully outside the viewport.
- **Grid line rebuild.** `draw_grid()` regenerated all grid segments every frame.
- **Mesh cache.** Already present: `mesh::mesh_for` keys built meshes by shape, size, tessellation
  and reuse. Object transforms are not part of the key, so moving, rotating or scaling an object
  does not rebuild geometry. No change was needed for correctness; only cached bounds were added.
- **Preview dirty state.** Already present: the editor cache key includes the session revision,
  camera parameters, viewport size, AA and grid. Unchanged frames reuse the texture.

## 2. Files modified

- `crates/ui-egui/src/panels/studio.rs` — removed interaction resolution halving; threads the
  interaction flag as fast shading; cache key includes it.
- `crates/engine/src/cmd/studio.rs` — `PreviewRequest.fast_shading`; passes it to the rasteriser.
- `crates/effects/src/studio.rs` — `preview(...)` takes `fast_shading`; final render stays full.
- `crates/effects/src/studio/raster.rs` — `Options.fast_shading`, fast shading path, conservative
  frustum culling, memoised grid segments.
- `crates/effects/src/studio/mesh.rs` — cached model-space bounds (`min`, `max`) on built meshes.
- `3D_STUDIO_STAGE1_3_REPORT.md` — this report.

## 3. Optimizations implemented

### Fixed viewport resolution

- The viewport now always renders at `w × h` from the viewport rectangle (`w`, `h` capped at
  960 × 720). The `(w / 2, h / 2)` interaction path was deleted.
- No other adaptive-resolution code exists in the preview path. A search of the modified editor
  file shows no remaining `rw`/`rh` or `/ 2` reduction. The final composition render never used
  the editor preview size, so it is unaffected.

### Adaptive shading quality during interaction

- `Options.fast_shading` selects a cheaper shading model: Lambert diffuse plus ambient and
  emission. GGX/Smith/Schlick specular is skipped. Object visibility, the grid and the axis
  indicator are untouched.
- The flag flows UI → `PreviewRequest` → `studio::preview` → `raster::Options`.
- It is set only while a drag or scroll is active. When interaction ends, `fast_shading` goes
  false and the full model renders again.
- The flag is part of the editor cache key, so a texture rendered in fast mode is never reused
  as a final frame. The mode changes only once at the start and once at the end of a gesture,
  so there is no per-frame flicker.
- No expensive optional features were added. Nothing currently disabled was disabled.

### Mesh caching

- Existing cache retained: `mesh_for` keys by shape, size, radius, tube, height, segments and
  rings. Transforms (position, rotation, scale) are excluded, so object movement never rebuilds
  the mesh.
- Added the model-space AABB (`min`, `max`) to each built mesh, computed once at build time and
  used by the culling test. No extra per-frame vertex scans.

### Grid optimization

- Grid line segments are now memoised by the adaptive zoom step (`GRID_CACHE`). Orbit and pan
  reuse the same segment list; only a zoom that changes the step rebuilds it.
- Major/minor lines, X/Z axis colours, Y = 0 orientation and the adaptive step are preserved.
- The grid is still drawn only into pixels no object covered, so overdraw stays low.

### Frustum culling

- `render()` now computes each object's model-space AABB corners in scene space and projects
  them. An object is skipped only when all eight corners project outside the viewport.
- The test is conservative: any corner behind the camera keeps the object, so partially visible
  objects and objects crossing the near plane are never hidden.
- Culling runs per render, so it follows camera movement immediately. Culled objects still keep
  their scene index, so picking ids stay correct.
- The final composition render uses the same function; culling removes only geometry that
  cannot produce pixels, so output is unchanged.

## 4. Cache invalidation strategy

- **Mesh cache:** invalidated only when shape/dimension/tessellation values change, because
  those are the only inputs in the key. Transforms cannot invalidate it.
- **Grid cache:** one entry keyed by the adaptive step. A zoom that changes the step replaces it.
- **Preview texture:** keyed by session revision, layer, effect, camera mode, ortho, yaw, pitch,
  distance, target, grid, width, height, AA and fast shading. Any relevant change misses the
  cache; unchanged frames reuse the texture.

## 5. Dirty-state handling

- The existing revision-based cache already prevents recomputing unchanged scenes. No new state
  system was added.
- Camera changes (yaw, pitch, distance, target, ortho, comp/editor mode) are in the key, so the
  viewport updates immediately.
- Object, material and scene edits advance the session revision, so they refresh rendering.
- Animation playback advances the revision per frame, so playback continues to update.

## 6. Remaining limitations

- The rasteriser still allocates its colour, cover, depth and vertex buffers per render. Reusing
  them across frames would need a stateful render context; skipped to keep the change small.
- Culling uses an axis-aligned box, so a rotated object near the screen edge may be kept even
  when the exact mesh is off-screen. This is conservative, never incorrect.
- No GPU path; the renderer is still the CPU rasteriser.
- Local Cargo build/check was not run. Cloud compilation and manual testing are required.
- No claim of verified compilation, runtime behaviour or measured speed-up is made.

## 7. Optimizations investigated but intentionally skipped

- **Buffer reuse across frames:** would reduce allocations but requires a renderer-owned scratch
  buffer and changes the stateless `render` API. Not proportionate to this stage.
- **Finer occlusion or screen-space culling:** no evidence in the code that it is a bottleneck;
  AABB culling covers the clear case.
- **Caching the resolved RGBA bytes in the engine:** the editor already caches the texture by
  revision, so a second cache would duplicate memory on an 8 GB target.
- **Disabling AA:** AA is already 1 in the viewport; the final render keeps its own setting.

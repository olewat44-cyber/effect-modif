# EffectCraft 3D Studio — Stage 1.3.4

Primitive visibility investigation and fix.

**Not verified at runtime.** No `cargo build`, `cargo check`, `cargo test` or app run was done locally
(this stage's rule). Cloud compilation and the manual tests in section 9 are still to be done.

---

## 1. Exact root cause

The 3D primitive geometry was invisible because the depth buffer was initialised to
`f32::INFINITY` while the depth test keeps the sample with the **largest** stored value
(the buffer stores `1/W`, and a closer point has a smaller `W` and therefore a larger `1/W`).

In `crates/effects/src/studio/raster.rs`:

- `buf.depth[..sample_count].fill(f32::INFINITY);`
- test: `if iw <= f64::from(depth[di]) { continue; }`

With the buffer starting at `INFINITY`, every sample's `iw` (≈ 1/distance, a small positive
number) satisfies `iw <= INFINITY`, so every sample is skipped. No triangle is ever drawn; the
viewport shows only the editor overlays (the gizmo centre dot and the grid), which is the reported
"tiny circular shape". Zooming does not help because the geometry is never drawn, not because the
camera is wrong.

The correct initial value for a "keep the largest `1/W`" buffer is `0.0`: the first sample
(`iw > 0`) then passes `iw <= 0.0` (false) and is drawn, and later samples replace it only when
they are closer.

This is a one-line-class fix (two occurrences: the resize default and the fill). It does not
touch the camera, the transforms, the mesh generation or the projection.

## 2. Files modified

- `crates/effects/src/studio/raster.rs`: depth buffer initial value changed from `f32::INFINITY`
  to `0.0` (resize default and per-frame fill).
- `3D_STUDIO_STAGE1_3_4_REPORT.md`: this report.

No other file was changed. The uniform-scale gizmo and all other Stage 1.3.x work are untouched.

## 3. Rendering pipeline findings

Traced for one Cube, end to end:

1. Creation: `studio.addObject` writes an object group with `visible=true`, `position` at the
   layer centre, `scale=[100,100,100]`, `shape=Cube`, `size=[300,300,300]`. `scene::parse` reads
   the same match ids. Verified by key-by-key comparison.
2. Mesh: `mesh::mesh(Kind::Cube, …)` builds 24 vertices and 12 triangles, centred on the origin,
   300 units across; normals unit length; winding counter-clockwise as seen from outside. Verified
   by the existing unit tests' assertions.
3. Transform: `local_matrix = T * R * S * model_to_scene()`; `world_matrix` applies parents.
   No collapse or double scaling. Verified by reading.
4. Scene evaluation and cache: `SceneCache` keyed by (layer, effect, revision, time). Verified.
5. Camera: editor camera frames the layer centre; projection is perspective with `1/W` depth.
   Verified.
6. Projection / world-to-camera: standard look-at; `Camera::project` divides by W. Verified.
7. Clipping: near plane `W > 1e-6`; triangles with all vertices behind are dropped. Verified.
8. Rasterisation: barycentric test with `b0,b1,b2 >= 0`; degenerate triangles (`area < 1e-12`)
   dropped. Verified.
9. Depth buffer: stores `1/W`; **was** initialised to `INFINITY`, which made every sample fail
   `iw <= depth` and be skipped. **This was the defect.** Fixed.
10. Shading: Lambert/PBR in linear light; fast shading during interaction. Verified.
11. Resolve: uncovered pixels become background/transparent; covered pixels blend by alpha. Verified.
12. Presentation: texture uploaded into the reused handle and drawn at `img_rect`. Verified.

## 4. Primitive verification status

All six primitives (Cube, Sphere, Plane, Cylinder, Cone, Torus) use the same rasterisation path
and the same depth buffer. The fix applies to all of them. Mesh generation for each was read and
found consistent (indices in range, normals unit length, winding outward). Not executed.

## 5. Camera verification status

- Editor Camera: frames the layer centre; distance = `1.15 × larger layer side`, clamped. Verified
  by reading.
- Composition Camera: rebases origin, rejects non-finite/orthographic/away-facing matrices, falls
  back to the editor camera. Verified by reading.
- Zoom changes `distance`, which changes the perspective divide and therefore the object size.
  Verified by reading (previously reported as "not working" because the object never drew).

## 6. Performance considerations

This is a correctness fix only. The change replaces an `INFINITY` fill with a `0.0` fill; cost is
identical. No new allocations, no new per-frame work. All existing optimisations (scene cache,
mesh cache, reused buffers, fast shading, frustum culling, fixed preview resolution) are preserved.

## 7. Remaining limitations

- Orthographic composition cameras carry no depth in the rasteriser; the editor keeps its orbit view
  in that case (unchanged).
- The gizmo works in world axes on the object's own Position; parent transforms are not folded in.
- No runtime verification: the fix is by code inspection only.

## 8. Manual test instructions for the user

1. Apply 3D Studio to a shape or text layer, open the editor, Add Cube.
2. Expected: the Cube is visibly recognisable (not a tiny circle), selected, in the Outliner.
3. Add all six primitives; each should be visible.
4. Zoom in and out: the object should visibly grow and shrink.
5. Select an object; Move/Rotate/Scale gizmos should still work, including the centre uniform-scale
   handle.
6. Drag a gizmo handle: the camera must not orbit.
7. Composition Camera toggle: should show the comp camera's view.
8. Fullscreen then Escape: panels hide and return; scene and camera unchanged.
9. Final render/export: objects drawn, no gizmo, no grid.

## 9. Verified vs. not tested

- Verified through code inspection: depth-buffer initial value and comparison; mesh generation;
  transforms; camera; rasteriser; resolve; presentation.
- Verified through actual execution: nothing (no local build or run).
- Not tested: runtime visibility of any primitive; zoom behaviour; gizmo interaction; fullscreen;
  final render/export.
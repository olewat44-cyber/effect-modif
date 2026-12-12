# EffectCraft 3D Studio — Stage 1.3.2

Viewport rendering fix, interaction performance, transform gizmo, fullscreen viewport and the
"Open 3D Studio" button placement. No renderer rewrite, no new dependency, no new stage features.

**Not verified at runtime.** This stage was written and read through by hand. No `cargo build`,
`cargo check`, `cargo test` or app run was done locally (that is a rule of this stage); cloud
compilation and the manual tests in section 9 are still to be done. No number in this report was
measured; every performance statement below is a finding from reading the code.

---

## 1. Root cause: primitives listed in the Outliner but invisible in the viewport

The Outliner and the renderer do read the same scene data. `studio.scene` (the Outliner) and
`studio.preview` (the renderer) both run `flatten_params` → `scene::parse`. So the object existed
and parsed with a valid shape, size, scale and visibility. The fault was in the **camera the
preview used**, not in the objects.

The editor preview defaulted to `comp_camera: true`, and the engine kept its **own copy** of the
composition-camera mapping (`comp_camera()` in `crates/engine/src/cmd/studio.rs`). That copy was a
duplicate of `crates/render/src/fx_host.rs::comp_scene`, and it drifted from it in ways that make
the preview show nothing, while the Outliner still lists the objects:

1. **Missing effect-space origin.** The host returns `comp_scene(...)?.rebased(self.origin)`. The
   engine copy never rebased. For any layer whose effect bounds do not start at the layer's own
   origin — a shape, a text layer or an adjustment layer, where the effect space starts half a comp
   up and to the left — the camera viewed a scene shifted by that origin, so the objects landed
   outside the frame.
2. **No orthographic handling.** `raster::Camera::from_comp` always treated the matrix as
   perspective. An orthographic comp camera has a constant W row, so every sample got the same
   depth, `iw <= depth[di]` rejected almost every fragment, and nearly nothing was drawn.
3. **No check that the layer plane is in front of the camera.** When the composed camera rows give
   `W <= 0` at the layer (a camera layer pointing away from the layer, a rotated 3D layer), every
   triangle is clipped at the near plane and every grid line with it: an empty viewport with no
   warning.

Each of these silently produces an empty picture while `studio.scene` still reports the objects,
which is exactly the reported symptom. Which of the three the reporter hit could not be confirmed
without a running build; the fix covers all three.

### Fixes

- `crates/engine/src/cmd/studio.rs` — `comp_camera()` now takes the effect bounds **origin** and
  rebases the rows exactly like `CompScene::rebased`, rejects a matrix with non-finite values,
  rejects an orthographic camera (constant W row) and rejects a camera with `W <= 1e-3` at the
  layer centre. When it returns `None`, the preview uses the editor's orbit camera instead of
  drawing an empty frame.
- `crates/ui-egui/src/panels/studio.rs` — the editor now **opens on the Editor Camera** (its own
  orbit camera), which by construction looks at the layer centre where new objects are placed. The
  Composition Camera is still one click away in the toolbar and still shows what the final render
  sees.
- The editor **frames the scene** the first time it opens on it: target = layer centre, distance =
  1.15 × the larger layer side. A new object at the centre is therefore on screen whatever the
  layer size.
- The preview now returns the projection it used (`View`), so the gizmo is placed on the same image
  the rasteriser drew, for both cameras.

The final composition render is untouched: it goes through
`crates/effects/src/studio.rs::render` → `comp_camera(ctx, layer_size)`, which already used the
host's `comp_scene` (with `rebased`). It never used the editor preview path.

## 2. Files and functions modified

| File | Function | Change |
| --- | --- | --- |
| `crates/engine/src/cmd/studio.rs` | `comp_camera` | origin rebase, finiteness/ortho/front checks, returns a `raster::Camera` |
| | `editor_camera` | new: the editor's orbit camera, layer centre by default |
| | `preview` | parsed-scene cache, camera selection, returns `(rgba, ids, View)` |
| | `SceneCache`, `PARSED` | new: scene cached by (layer, effect, revision, time) |
| | `View` | new: scene → image projection for the editor overlay |
| `crates/effects/src/studio/raster.rs` | `render` | resolve loop skips uncovered pixels and encodes the background once |
| `crates/ui-egui/src/panels/studio.rs` | `StudioState` | `fullscreen`, `framed`; opens on the Editor Camera |
| | `CachedPreview`, `preview` | carry and cache the `View` |
| | `show` | frames the scene once, Escape leaves fullscreen, fullscreen layout |
| | `toolbar` | Fullscreen / Exit Fullscreen button |
| | `viewport` | gizmo build, hit test, drag, drawing; click guard; no orbit during a gizmo drag |
| | `Gizmo`, `GizmoDrag`, `gizmo_for`, `ring_points`, `gizmo_transform`, `dist_to_segment` | new gizmo |
| `crates/ui-egui/src/panels/effect_controls/panel.rs` | effect header block | "Open 3D Studio..." moved above the effect rows |

## 3. Rendering pipeline fixes

Object creation → engine scene data → `scene::parse` → mesh cache → world matrix → camera →
`culled` → clipping → raster → resolve → texture. Each stage was read in this order:

- **Creation → data**: `studio.addObject` writes an object group with `visible`, `position`,
  `rotation`, `scale`, `shape`, `size`, `radius`, `tube`, `height`, `segments`, `rings`, `parent`,
  `material`. `scene::parse` reads the same match ids back. Verified by key by key.
- **Shape**: `mesh::Kind::index` / `from_index` agree with the `Shape` popup order, so a new Cube
  builds a cube.
- **Size and scale**: defaults are 300 px and 100 %, and `local_matrix` applies
  `position · rotation · scale · model_to_scene`.
- **Coordinate system**: model space has +Y up and +Z towards the viewer; `model_to_scene()` flips
  both, so the object sits on the layer plane with +Y down, as the comp camera expects.
- **Frustum culling**: conservative and unchanged (an object is skipped only when all eight corners
  project outside the viewport, and any corner behind the camera keeps it).
- **Depth**: unchanged; samples start at `INFINITY` and store `1/W`.
- **Preview invalidation**: the cache key includes the session revision, the camera, the viewport
  size, AA, grid and fast shading, so an added object always re-renders.
- **Stale scene data**: the new `SceneCache` is keyed by (layer, effect, revision, time), so it can
  never outlive an edit or a playhead move.
- **Materials**: a new object points at the scene's first material (created on demand), whose base
  colour is 0.8 grey and opacity 100 %. No fully transparent material is possible from the default
  path.
- **Texture update**: unchanged from 1.3.1 — the same `TextureHandle` is updated with `set()`.

## 4. Performance findings

Order of cost in a preview, from the code:

| Work | Per | Finding |
| --- | --- | --- |
| `flatten_params` + `scene::parse` | every preview (so every orbit frame) | Rebuilt hundreds of keys and strings each frame for a scene that a camera move does not change. **Fixed**: cached by revision/time. |
| Scene-space vertex transform | every vertex every frame | Needed (the camera changed). Kept. |
| Mesh cache | every object | `Mutex` + short linear scan of ≤ 16 entries. Cheap, kept. |
| Triangle raster | every sample | Barycentrics, one reciprocal, depth test. Already tightened in 1.3.1. |
| Shading | every covered sample | Most expensive per-pixel work; `fast_shading` (no specular) is used only while dragging. Kept. |
| Resolve | every pixel | Three `linear_to_srgb` (`powf`) calls per pixel even where nothing was drawn. **Fixed**: uncovered pixels are the background (encoded once) or transparent, no `powf`. |
| Grid | every frame | Line set memoised; drawn only into uncovered pixels. Kept. |
| Texture upload | every new frame | Reuses the handle (1.3.1). Kept. |
| Knee: GPU upload | every frame | ~2.7 MB at 960 × 720; unavoidable at full resolution. |

No resolution is reduced anywhere: `w`/`h` still come from the viewport rectangle (capped at
960 × 720), AA stays 1, the grid stays one pixel wide, and the final render keeps its own quality
and `fast_shading: false`.

## 5. Transform gizmo

- **Modes**: Move, Rotate, Scale, picked in the toolbar (unchanged combo box, `st.mode`).
- **Visibility**: drawn only while exactly one object is selected.
- **Placement**: at the object's Position, projected with the same `View` the preview used, so it
  follows the object through moves, orbit, pan and zoom, and in both camera modes.
- **Screen-space size**: arms are a constant 90 image pixels; the per-axis scale (image pixels per
  scene pixel) is measured by projecting 40 scene pixels along the axis, so a drag converts pointer
  travel back into scene pixels at the object's true depth.
- **Move**: red X, green Y, blue Z arms; dragging an arm moves the object along that axis.
- **Rotate**: three rings (X red, Y green, Z blue), drawn by projecting 65 points of each circle.
  Dragging a ring turns the object around its axis by the change of the pointer angle around the
  object centre.
- **Scale**: the same three arms; dragging out along an axis grows that axis, dragging in shrinks
  it, clamped to 5 %–2000 % per drag.
- **Picking**: a handle within 9 px wins over object picking, and a click on a handle never changes
  the selection.
- **No camera orbit**: while a gizmo drag is active the primary-button path is skipped, so the
  camera does not turn.
- **Properties and undo**: every drag frame runs `studio.setObject` with the merge key
  `studio-gizmo-<uid>`, so the Properties panel updates and one undo step removes the whole drag.
- **Never in a render**: the gizmo is drawn with the egui painter over the texture. It is not part
  of the preview image, of `studio::render`, of an export or of an image sequence.

Limitation: the gizmo sits on the object's own Position and moves along the scene axes. A parented
object's parent rotation and scale are not folded into the gizmo, and the axes are world axes, not
the object's local axes.

## 6. Fullscreen viewport

- New toolbar button `Fullscreen` / `Exit Fullscreen` (next to the Grid checkbox).
- In fullscreen the Outliner and the Properties are hidden and the viewport takes the whole window
  body; the toolbar and the footer note stay, so the button to leave is always visible.
- `Escape` also leaves fullscreen. It does not close the window and does not touch the project.
- The scene, the selection, the camera (yaw, pitch, distance, target, ortho) and the composition
  camera toggle are kept: they live in `StudioState`, which is not recreated.
- The 3D Studio window itself is the same window; nothing is recreated.
- The preview is still capped at 960 × 720 pixels for speed, so a very large window shows the image
  at its top-left. The layout, not the pixel budget, is what expands.

## 7. "Open 3D Studio" button

`crates/ui-egui/src/panels/effect_controls/panel.rs`: the button used to be drawn after
`group_rows`, i.e. under every parameter. It is now drawn right below the effect header and the
effect's own editor, before `group_rows`, so it sits above the scene and object properties. The
button, its command (`prop.select` plus `panels::studio::open`), its accessibility entry
(`effectControls.effect.<uid>.openStudio`) and its layout row height are unchanged; it is drawn once.

## 8. Tests performed

- Read the whole creation → parse → render pipeline in the four files above and checked the match
  ids of every object property against `scene::parse`.
- Compared `comp_camera` with `FxHost::comp_scene` and `CompScene::rebased`, line by line; the
  origin rebase is now the same code.
- Checked the depth convention (`1/W`, `INFINITY` start), the near clip (`W > 1e-6`) and the
  culling rule, which are unchanged.
- `rustfmt --edition 2024` on the four changed Rust files: exit 0 (they parse and are formatted).
- `git status`, `git remote -v`, `git branch --show-current` before the commit.

## 9. Tests not performed

- **No compile, no clippy, no tests**: local Cargo is not allowed. Type errors are possible and must
  be fixed from the cloud build.
- **No runtime test** of any item in the request table: Add Cube, all six primitives, selection and
  gizmo, move/rotate/scale, orbit/zoom/pan, fullscreen and Escape, save and reload, and the final
  composition render. None of these is claimed to work; only the code path was read.
- **No measurement**: the diagnostic readout shows the per-phase times, but no number was read from
  a running build, so no speedup is claimed.

### What to test on the first cloud build

| Test | Expected |
| --- | --- |
| Apply 3D Studio to a shape or text layer, open the editor, Add Cube | Cube visible at once, selected, in the Outliner |
| Add all six primitives | All visible, one behind another stepped down and right |
| Select an object, Move mode, drag the red arm | Object moves along X; Position fields update |
| Rotate mode, drag the Y ring | Object turns around Y |
| Scale mode, drag the blue arm | Object's Z scale changes |
| Drag a gizmo arm | The camera does not orbit |
| Orbit / zoom / pan over empty space | Grid and objects stay, full resolution |
| Click "Composition Camera" | The comp camera's view; if the comp camera cannot see the layer, the orbit view is kept |
| Fullscreen, then Escape | Panels hide, then come back; scene and camera unchanged |
| Effect Controls | "Open 3D Studio..." above the effect's parameters |
| Final render and export | Objects drawn, no gizmo, no grid |

## 10. Remaining issues

- The preview is still a single-threaded CPU rasteriser at full resolution; the two changes above
  remove work, they do not make the sample loop cheap. On the target low-end machine the sample loop
  remains the cost, and a GPU path is a later stage.
- The scene cache is per thread and holds one scene; two editors on two effects alternate misses.
  That is deliberate — one entry costs no memory and covers the normal case.
- Orthographic composition cameras are not previewed through the comp camera; the editor keeps its
  orbit view (the rasteriser carries only one W row, so it has no depth for an ortho camera).
- The gizmo works in world axes on the object's own Position; parent transforms are not folded in.
  Rotate rings are sized from the largest axis scale, so a ring seen edge-on is short.
- The viewport image is capped at 960 × 720 even in fullscreen; the panels hide, the pixel budget
  does not grow.
- The stage-1.3.1 limitation stands: coverage is order-dependent (depth test, no sorting), and
  there are no shadows, textures or environment maps.

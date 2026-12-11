# EffectCraft 3D Studio — Stage 1.1 report

Date: 2026-12-11
Version: EffectCraft 0.26.0
Scope: Bug fixes for window layout, primitive creation, camera controls, viewport performance and grid visibility.

## 1. Root causes

### Bug 1 — Editor window expands beyond screen
The three columns (outliner, viewport, properties) were laid out in `show()` using `avail.x` (the full content width) for the viewport without subtracting the outliner's fixed 198 px. The viewport width became `avail.x - right_w - 12`, so the total requested width was `avail.x + ~186`, forcing egui to grow the window until it hit the screen edge. There was also no maximum size, so nothing stopped the growth.

### Bug 2 — Primitive creation does not work
The Add Object button already ran `studio.addObject`, which does create the object in the scene group. The editor never read the returned object uid, so `StudioState.selection` stayed empty and the new object did not become selected; combined with no visual feedback this looked like nothing happened. The selection is now taken from the command result.

### Bug 3 — Editor camera cannot rotate 360 degrees
Orbit was bound only to the right (secondary) mouse button, while the left button was used for object dragging, so a left drag did not orbit. The left button now orbits when it does not start on a selected object, while object dragging is preserved when it does. Pitch stays clamped to ±89°, yaw is unbounded (full 360°), the orbit target is preserved, and zoom multiplies distance without moving the target. Composition and editor cameras remain separate: orbit only changes the temporary editor camera state, never the composition camera.

### Bug 4 — Viewport zoom is extremely laggy
Every interaction rendered at full resolution and full preview size. The preview is now rendered at half resolution while dragging or scrolling, and restored to full resolution once interaction stops. Meshes were already cached by `(kind, params)`; unchanged geometry is reused.

### Bug 5 — Grid is too faint
Grid lines used low alpha (0.28/0.45) and a fixed 100-unit step. Major lines and the two centre axes are now brighter, the centre axes are coloured (red X, blue Z), minor lines stay subtle, and the step adapts to the screen scale so the grid stays visible at different zoom levels.

## 2. Files modified
- `crates/ui-egui/src/panels/studio.rs` — window sizing and max size; column width accounting; Add Object selection update; left-drag orbit; adaptive preview resolution.
- `crates/effects/src/studio/raster.rs` — grid contrast, axis colours, adaptive grid step.

## 3. Technical fixes
- Window: `max_size` derived from `ctx.content_rect()` (egui 0.37 compatible API); viewport width subtracts outliner width and both separators.
- Primitive creation: read `object` uid from the `studio.addObject` result and set `st.selection`.
- Camera: left primary drag orbits (yaw/pitch) unless it starts on a selected object, in which case it transforms as before; right drag still orbits; middle drag pans; wheel zooms; pitch clamped.
- Performance: half-resolution preview during interaction, full resolution when idle; cached meshes reused.
- Grid: adaptive step, brighter major lines, coloured centre axes, subtle minor lines.

## 4. Performance improvements
- Adaptive preview resolution during continuous interaction.
- Reuse of cached primitive meshes.
- No change to scene serialization or mesh regeneration.

## 5. Remaining limitations
- Transform gizmos are still not drawn; object dragging remains the transform method.
- No frustum culling or GPU pipeline (CPU rasteriser only).
- Grid plane remains the `z = 0` plane.
- Cloud compilation was not run; local builds are not permitted.

## 8. Code-path verification performed (static review, no build)
- Primitive creation: `mesh::Kind::ALL` and `SHAPES` both list the same six kinds (Cube, Sphere, Plane, Cylinder, Cone, Torus). `studio.addObject` validates the shape with `mesh::Kind::from_name`, builds the object with `scene::object_group`, assigns a uid from `proj.next_id`, pushes it into the scene group, and returns `{object: uid}`. The UI now reads that uid and selects it, so creation is not a phantom selection. Outliner and properties re-read `studio.scene` every frame, and the preview cache key includes `app.session.revision`, which `s.edit` advances on each successful edit.
- Camera: yaw is never clamped; pitch is clamped to ±89° in both the UI and `view_camera`. Left primary drag orbits only when it did not start on a selected object; right (secondary) drag orbits; middle drag pans; wheel zoom changes `distance` and keeps `target`. Editor state lives only in `StudioState`; nothing writes yaw/pitch/distance/target into the project, so composition camera output is unaffected. Composition-camera mode uses `comp_camera` from the effect host and ignores editor yaw/pitch.
- Zoom performance: preview resolution halves only while `resp.dragged()` is true or the wheel moves over the viewport; it returns to full resolution otherwise. Meshes are reused through `mesh_for`'s 16-entry cache keyed by kind and clamped parameters. The drag-start latch was added so a transform does not stop when the pointer leaves the object.
- Window layout: `min_size` 760×480, `max_size` from `ctx.content_rect() - 40`, default size clamped to that maximum. Viewport width is `avail.x - 200 (outliner) - right_w - 24`, so the three columns fit the available width.
- Grid: step adapts to `screen.scale`; major lines use alpha 0.55, centre axes red (X) and blue (Z) at alpha 0.75, minor lines alpha 0.35. A compile error from an unused closure parameter was corrected (`_bright`).

## 9. Changes made during this review
- `crates/ui-egui/src/panels/studio.rs`: latched drag-start selection so transforms continue during a drag; restricted interaction half-resolution to viewport hover scroll; added screen-derived maximum window size and outliner-aware viewport width (already present, retained).
- `crates/effects/src/studio/raster.rs`: fixed the unused `bright` parameter reference (`_bright`) in `draw_grid`.
- Cloud compile fix (Stage 1.1): replaced the unsupported `ctx.screen_rect()` call with the egui 0.37 compatible `ctx.content_rect()` API in `show()`; kept the screen-derived maximum window size calculation unchanged.
- Deprecation cleanup: replaced three deprecated `egui::Id::new("studio-drag-on-selected")` calls with `egui::Id::unique("studio-drag-on-selected")`, preserving the same stable persistent ID across frames.
- Ran `rustfmt --edition 2024` on `crates/ui-egui/src/panels/studio.rs`.

No compilation was performed. Changes are left uncommitted for manual upload.

## 6. Manual testing instructions
1. Open the 3D Studio editor.
2. Resize the window; verify it stays within screen boundaries.
3. Create all six primitive types; verify each appears in the Outliner and viewport and becomes selected.
4. Select and transform each object.
5. Orbit horizontally through a complete 360-degree rotation; orbit vertically.
6. Pan and zoom repeatedly; check responsiveness.
7. Switch between Composition Camera and Editor Navigation Camera; verify editor navigation never changes the composition camera.
8. Check grid visibility at different zoom levels.
9. Save and reopen the project; verify objects and transforms remain.

## 7. Features intentionally left unchanged
- Scene data model, serialization and commands.
- Composition camera integration.
- Material system.
- Undo/redo and save paths.
- All other panels and effects.
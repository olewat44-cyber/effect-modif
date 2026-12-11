# EffectCraft 3D Studio — Stage 1.2 report

Date: 2026-12-11
Version: EffectCraft 0.26.0
Scope: Viewport navigation, coordinate system consistency, axis indicator, grid visibility, performance.

## 1. Modified files

- `crates/ui-egui/src/panels/studio.rs` — orbit direction, axis indicator follows the editor camera.
- `crates/effects/src/studio/raster.rs` — grid moved to the Y = 0 ground plane, major/minor lines, axis colours.
- `3D_STUDIO_STAGE1_2_REPORT.md` — this report.

## 2. Original causes

- The grid was drawn on the `z = 0` plane, which faces the viewer instead of reading as a horizontal ground plane. The scene uses `+Y` down, so the ground plane is `Y = 0` (the X-Z plane).
- Orbit yaw/pitch signs were inverted relative to drag direction, so dragging felt backwards.
- The axis indicator was three static line segments and never reflected camera rotation.
- Grid major/minor distinction was weak: only the two centre axes were bright; every other line used the same minor colour.
- Preview already halved resolution during interaction; no change was needed there.

## 3. Changes made

- Orbit: dragging right increases yaw, dragging down decreases pitch (looks down). Pitch stays clamped to ±89°, yaw is unbounded.
- Grid: now drawn on `Y = 0`. Lines of constant X vary Z (X axis red when `k == 0`); lines of constant Z vary X (Z axis blue when `k == 0`). Every fifth step is a major line; other lines are minor. Origin is the crossing of the two centre axes.
- Axis indicator: built from the editor camera's view matrix basis, so X, Y, Z rotate with the camera. Positive ends carry a dot and a label; negative halves are dimmer.
- Performance: no new caching systems. Existing mesh cache and adaptive preview resolution are retained.

## 4. Camera coordinate convention

- Scene space: `+X` right, `+Y` down, `+Z` away from the viewer.
- Model space: `+Y` up, `+Z` toward the viewer; `model_to_scene()` flips Y and Z.
- Editor camera: yaw around Y, pitch around the camera's right axis. `forward = [cos(pitch)*sin(yaw), -sin(pitch), cos(pitch)*cos(yaw)]`. Eye = target - forward * distance.
- Raster camera: `world_up = [0, -1, 0]`; right = cross(forward, world_up); up = cross(right, forward).
- Composition camera is separate and untouched by editor navigation.

## 5. Axis indicator

- Uses `view_camera(...)` to obtain the camera matrix, then normalises its three rows to get right, up (from the Y row, negated) and forward.
- Each world axis vector is projected through those basis vectors into 2D and drawn from a fixed corner point.
- Positive ends are marked with a filled dot and a letter; negative halves are dimmer, so positive and negative directions are distinguishable.
- Updates every frame, so it follows orbiting immediately.

## 6. Performance notes

- No scene reconstruction was added during orbit, pan or zoom beyond what already existed.
- Mesh cache (`mesh_for`) is reused.
- Preview renders at half resolution while dragging or scrolling and restores full resolution when idle.
- No background threads or new caching systems were introduced.

## 7. Remaining limitations

- Transform gizmos are still not drawn; dragging remains the transform method.
- No frustum culling or GPU pipeline (CPU rasteriser only).
- Cloud compilation was not run; local builds are not permitted.
- Manual testing is required to confirm orbit feel, grid visibility and indicator rotation.
- No claim of verified runtime behaviour or performance is made.

## 8. Build fix (crate path)

- `crates/ui-egui/src/panels/studio.rs` line 558 referenced `effectcraft_effects::studio::view_camera`, but `effectcraft-ui-egui` does not depend on `effectcraft-effects`. The function is owned by `effectcraft-effects` and re-exported through `effectcraft-engine` as `effectcraft_engine::effects`. The call now uses `effectcraft_engine::effects::studio::view_camera`, the same path the rest of the file uses for `effectcraft_engine::effects::studio::ID`. No dependency was added and the function was not duplicated.
# 3D Studio

The 3D Studio effect (`ec.3d.studio`, category **3D**) puts a small 3D scene on any layer of a
composition and renders it through the **composition camera** into that layer.

## Workflow

1. Select a layer (a Solid is the usual choice) and add **3D Studio** (Effect ▸ 3D ▸ 3D Studio, or
   the Effects & Presets panel).
2. In Effect Controls, click **Open 3D Studio…**. The editor window opens on that effect.
3. Add objects (Cube, Sphere, Plane, Cylinder, Cone, Torus), select them in the outliner or by
   clicking in the viewport, and move, turn or resize them with the toolbar mode and a drag in the
   viewport.
4. Edit the object's material (Base Color, Metallic, Roughness, Opacity, Emission Color, Emission
   Strength) and the scene's light and background.
5. **Done** closes the editor. The scene is stored in the effect's properties, so it saves with the
   project (Ctrl/Cmd+S) and is editable again after reopening it.

## Viewport controls

| Action | Input |
|---|---|
| Select / add to selection | Left click / Ctrl or Shift + left click |
| Move, Rotate or Scale the selection | Choose the mode in the toolbar, then left drag |
| Move along the view direction | Shift + drag in Move mode |
| Orbit the editor camera | Right drag |
| Pan the editor camera | Middle drag |
| Zoom | Mouse wheel |
| Perspective / Orthographic | Toolbar popup |
| Grid | Toolbar checkbox |
| Composition camera view | Toolbar **Composition Camera** |

**Composition Camera** shows exactly what the final render shows: the composition's camera, its
animation, projection and the composition size. **Editor Camera** is a temporary orbit view for
navigation only; it is never stored in the project and it never affects the render.

## Render

The effect rasterises its scene on the CPU into the layer's buffer:

- quality presets **Draft / Low / Medium / High** (render scale 1/3, 1/2, 1/2, 1, with 1×, 1×, 2×,
  2× samples per axis), set in the effect's Quality parameter or the editor toolbar;
- near-plane clipping, a per-sample depth buffer, 2×2 anti-aliasing at Medium and High;
- metallic-roughness shading (GGX/Smith/Schlick) with one key light, hemisphere ambient and
  emission, in linear light, written back premultiplied;
- transparent or coloured background; the effect has no shadows, textures, environment maps or
  transparency sorting yet (see `3D_STUDIO_STAGE1_REPORT.md`).

## Commands (automation)

`studio.add`, `studio.addObject`, `studio.removeObjects`, `studio.duplicateObjects`,
`studio.setObject`, `studio.addMaterial`, `studio.setMaterial`, `studio.removeMaterial`,
`studio.setScene`, and the query `studio.scene` (objects, materials and settings at a time).
Every command takes `layer?` (default: the active layer) and `effect?` (default: the layer's first
3D Studio effect). Object and material references are group uids.

## Stored data

```
3D Studio (effect)
  Quality, Ambient Light, Light Intensity, Light Azimuth, Light Elevation, Background, Background Colour
  Scene
    Cube 1, Sphere 1, …          Visible, Position, Rotation, Scale, Shape, Size, Radius,
                                 Tube Radius, Height, Segments, Rings, Parent, Material
    Material 1, …                Base Color, Metallic, Roughness, Opacity,
                                 Emission Color, Emission Strength
```

Because the scene is made of effect properties, it saves in `.ecproj`, undoes as one step per
edit, and Position / Rotation / Scale can be keyframed in Effect Controls like any other
parameter. Projects made before this effect existed open unchanged: no schema change was needed.

## Limits

FBX import, lights as objects, environment/HDRI, a node editor, 3D text, node-based shading and a
GPU pipeline are later stages; the scene, material and command layout leaves room for them.

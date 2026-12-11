//! The 3D Studio scene: objects, materials and the scene's lighting, stored as nested property
//! groups inside the effect instance.
//!
//! ```text
//! 3D Studio                     (effect `ec.3d.studio`: Quality, Ambient, Light …, Background)
//!   Scene                       (match `scene`)
//!     Cube 1                    (match `object`: Visible, Position, Rotation, Scale, Shape,
//!                                Size, Radius, Tube, Height, Segments, Rings, Parent, Material)
//!     Material 1                (match `material`: Base Color, Metallic, Roughness, Opacity,
//!                                Emission Color, Emission Strength)
//! ```
//!
//! Because the scene lives in the effect's property tree, it saves with the project like any
//! other parameter, and the Transform properties can be keyframed and take expressions later.
//! An object references its parent and its material by group uid (`Parent`, `Material`).

use effectcraft_keyframe::Value;
use effectcraft_project::build::Ids;
use effectcraft_project::{GroupKind, ParamUi, PropGroup, Property};

use super::mesh;
use super::math::{self, V3};
use crate::{Params, slider};

/// Match id of the scene group.
pub const SCENE: &str = "scene";
/// Match id of an object group.
pub const OBJECT: &str = "object";
/// Match id of a material group.
pub const MATERIAL: &str = "material";

/// Scene-wide settings of the effect, from its own parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// Ambient light (0..1).
    pub ambient: f64,
    /// Key light intensity (1 = 100 %).
    pub light_intensity: f64,
    /// Unit vector towards the key light, scene space.
    pub light: V3,
    /// `None` = transparent background; else the opaque background colour (linear 0..1, alpha 1).
    pub background: Option<[f64; 3]>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { ambient: 0.25, light_intensity: 1.0, light: [0.4, -0.6, -0.7], background: None }
    }
}

/// One material of the scene (PBR metallic-roughness).
#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    pub uid: u64,
    pub name: String,
    /// sRGB 0..1.
    pub base: [f64; 3],
    pub metallic: f64,
    pub roughness: f64,
    pub opacity: f64,
    /// sRGB 0..1.
    pub emission: [f64; 3],
    pub emission_strength: f64,
}

impl Default for Material {
    fn default() -> Self {
        Material {
            uid: 0,
            name: "Material".into(),
            base: [0.8, 0.8, 0.8],
            metallic: 0.0,
            roughness: 0.45,
            opacity: 1.0,
            emission: [0.0; 3],
            emission_strength: 0.0,
        }
    }
}

/// One object of the scene.
#[derive(Clone, Debug, PartialEq)]
pub struct Object {
    pub uid: u64,
    pub name: String,
    pub visible: bool,
    /// Scene space: effect-space pixels, +Y down, +Z away from the viewer.
    pub position: V3,
    /// Degrees, applied X then Y then Z.
    pub rotation: V3,
    /// Percent.
    pub scale: V3,
    pub kind: mesh::Kind,
    pub params: mesh::Params,
    /// Parent object's group uid (0 = none).
    pub parent: u64,
    /// Material group uid (0 = the first material).
    pub material: u64,
}

impl Object {
    /// The object's local transform: model → scene, including its parent's transform.
    pub fn local_matrix(&self) -> math::M4 {
        let r = math::euler(self.rotation[0], self.rotation[1], self.rotation[2]);
        let s = math::scale([self.scale[0] / 100.0, self.scale[1] / 100.0, self.scale[2] / 100.0]);
        math::mat_mul(&math::translate(self.position), &math::mat_mul(&r, &math::mat_mul(&s, &math::model_to_scene())))
    }
}

/// A parsed scene.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub objects: Vec<Object>,
    pub materials: Vec<Material>,
    pub settings: Settings,
}

impl Scene {
    pub fn material_for(&self, object: &Object) -> Material {
        self.materials.iter().find(|m| m.uid == object.material && object.material != 0).or_else(|| self.materials.first()).cloned().unwrap_or_default()
    }

    /// An object's transform in scene space, with its parents applied (cycles and deep chains
    /// stop at 16 levels).
    pub fn world_matrix(&self, object: &Object) -> math::M4 {
        let mut m = object.local_matrix();
        let mut parent = object.parent;
        let mut seen = 0;
        while parent != 0 && seen < 16 {
            let Some(p) = self.objects.iter().find(|o| o.uid == parent) else { break };
            m = math::mat_mul(&p.local_matrix(), &m);
            parent = p.parent;
            seen += 1;
        }
        m
    }

    pub fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }
}

fn f(p: &Params, k: &str, d: f64) -> f64 {
    p.get(k).map(Value::as_f64).unwrap_or(d)
}

fn v3(p: &Params, k: &str, d: V3) -> V3 {
    p.get(k).map(Value::as_vec3).unwrap_or(d)
}

/// A three-component value that tolerates a single number (uniform scale).
fn v3u(p: &Params, k: &str, d: V3) -> V3 {
    match p.get(k) {
        Some(Value::Vec3(v)) => *v,
        Some(v) => {
            let s = v.as_f64();
            [s, s, s]
        }
        None => d,
    }
}

fn b(p: &Params, k: &str, d: bool) -> bool {
    p.get(k).map(Value::as_bool).unwrap_or(d)
}

fn u32_of(p: &Params, k: &str, d: u32) -> u32 {
    match p.get(k) {
        Some(v) => v.as_f64().clamp(0.0, 4096.0) as u32,
        None => d,
    }
}

fn uid_of(p: &Params, k: &str) -> u64 {
    p.get(k).map(|v| v.as_f64().max(0.0) as u64).unwrap_or(0)
}

fn color3(p: &Params, k: &str, d: [f64; 3]) -> [f64; 3] {
    match p.get(k) {
        Some(Value::Color(c)) => [c[0].clamp(0.0, 1.0), c[1].clamp(0.0, 1.0), c[2].clamp(0.0, 1.0)],
        _ => d,
    }
}

/// The scene's settings from the effect's own parameters.
pub fn settings(p: &Params) -> Settings {
    let ambient = (f(p, "ambient", 25.0) / 100.0).clamp(0.0, 1.0);
    let light_intensity = (f(p, "lightIntensity", 100.0) / 100.0).clamp(0.0, 4.0);
    let az = f(p, "lightAzimuth", 40.0).to_radians();
    let el = f(p, "lightElevation", 40.0).to_radians();
    let light = math::norm([el.cos() * az.sin(), -el.sin(), -el.cos() * az.cos()]);
    let background = match p.get("background").map(Value::as_enum).unwrap_or(0) {
        0 => None,
        _ => Some(color3(p, "backgroundColor", [0.0, 0.0, 0.0])),
    };
    Settings { ambient, light_intensity, light, background }
}

/// Parse the scene out of flattened effect parameters. Missing or malformed values fall back to
/// the defaults, so a damaged or future project still opens and renders what it can.
pub fn parse(p: &Params) -> Scene {
    let mut scene = Scene { settings: settings(p), ..Default::default() };
    for pre in p.groups("") {
        if p.s(&format!("{pre}@match")) != SCENE {
            continue;
        }
        for g in p.groups(&pre) {
            let m = p.s(&format!("{g}@match")).to_string();
            let uid = f(p, &format!("{g}@uid"), 0.0) as u64;
            let name = p.s(&format!("{g}@name")).to_string();
            let key = |k: &str| format!("{g}{k}");
            match m.as_str() {
                OBJECT => {
                    let kind = mesh::Kind::from_index(p.get(&key("shape")).map(Value::as_enum).unwrap_or(0));
                    let d = mesh::Params::default();
                    scene.objects.push(Object {
                        uid,
                        name,
                        visible: b(p, &key("visible"), true),
                        position: v3(p, &key("position"), [0.0; 3]),
                        rotation: v3(p, &key("rotation"), [0.0; 3]),
                        scale: v3u(p, &key("scale"), [100.0; 3]),
                        kind,
                        params: mesh::Params {
                            size: v3(p, &key("size"), d.size),
                            radius: f(p, &key("radius"), d.radius),
                            tube: f(p, &key("tube"), d.tube),
                            height: f(p, &key("height"), d.height),
                            segments: u32_of(p, &key("segments"), d.segments),
                            rings: u32_of(p, &key("rings"), d.rings),
                        },
                        parent: uid_of(p, &key("parent")),
                        material: uid_of(p, &key("material")),
                    });
                }
                MATERIAL => {
                    let base = color3(p, &key("baseColor"), [0.8; 3]);
                    let emission = color3(p, &key("emissionColor"), [0.0; 3]);
                    scene.materials.push(Material {
                        uid,
                        name,
                        base,
                        metallic: f(p, &key("metallic"), 0.0).clamp(0.0, 1.0),
                        roughness: f(p, &key("roughness"), 0.45).clamp(0.02, 1.0),
                        opacity: (f(p, &key("opacity"), 100.0) / 100.0).clamp(0.0, 1.0),
                        emission,
                        emission_strength: f(p, &key("emissionStrength"), 0.0).clamp(0.0, 20.0),
                    });
                }
                _ => {}
            }
        }
    }
    scene
}

fn hidden(ids: &mut Ids, m: &str, v: Value) -> Property {
    let mut p = ids.prop(m, m, v).with_ui(ParamUi::Hidden);
    p.static_only = true;
    p
}

fn point3(ids: &mut Ids, m: &str, name: &str, v: V3) -> Property {
    ids.prop(m, name, Value::Vec3(v)).with_ui(ParamUi::Point3)
}

fn pixels(ids: &mut Ids, m: &str, name: &str, v: f64, max: f64) -> Property {
    ids.prop(m, name, Value::Scalar(v)).with_ui(slider(0.0, max, 0.0, max.min(2000.0), 1))
}

/// A new, empty scene group.
pub fn scene_group(ids: &mut Ids) -> PropGroup {
    let mut g = ids.group(SCENE, "Scene");
    // Plain (not Indexed): the scene is one group that is not renamed, reordered or deleted.
    g.kind = GroupKind::Plain;
    g
}

/// A new material group with a fresh uid.
pub fn material_group(ids: &mut Ids, name: &str, base: [f64; 3]) -> PropGroup {
    let mut g = ids.group(MATERIAL, name);
    g.kind = GroupKind::Indexed;
    g.children.push(ids.prop("baseColor", "Base Color", Value::Color([base[0], base[1], base[2], 1.0])).with_ui(ParamUi::Color).into());
    g.children.push(ids.prop("metallic", "Metallic", Value::Scalar(0.0)).with_ui(slider(0.0, 1.0, 0.0, 1.0, 2)).into());
    g.children.push(ids.prop("roughness", "Roughness", Value::Scalar(0.45)).with_ui(slider(0.02, 1.0, 0.02, 1.0, 2)).into());
    g.children.push(ids.prop("opacity", "Opacity", Value::Scalar(100.0)).with_ui(percent_ui()).into());
    g.children.push(ids.prop("emissionColor", "Emission Color", Value::Color([0.0, 0.0, 0.0, 1.0])).with_ui(ParamUi::Color).into());
    g.children
        .push(ids.prop("emissionStrength", "Emission Strength", Value::Scalar(0.0)).with_ui(slider(0.0, 20.0, 0.0, 5.0, 2)).into());
    g
}

fn percent_ui() -> ParamUi {
    slider(0.0, 100.0, 0.0, 100.0, 0)
}

/// A new object group.
pub fn object_group(ids: &mut Ids, name: &str, kind: mesh::Kind, position: V3, material: u64) -> PropGroup {
    let mut g = ids.group(OBJECT, name);
    g.kind = GroupKind::Indexed;
    g.children.push(ids.prop("visible", "Visible", Value::Bool(true)).with_ui(ParamUi::Checkbox).into());
    g.children.push(point3(ids, "position", "Position", position).into());
    g.children.push(point3(ids, "rotation", "Rotation", [0.0; 3]).with_ui(ParamUi::Angle).into());
    g.children.push(point3(ids, "scale", "Scale", [100.0; 3]).into());
    let options: Vec<String> = mesh::Kind::ALL.iter().map(|k| k.label().to_string()).collect();
    let mut shape = ids.prop("shape", "Shape", Value::Enum(kind.index())).with_ui(ParamUi::Popup { options });
    shape.hold_only = true;
    g.children.push(shape.into());
    let d = mesh::Params::default();
    g.children.push(ids.prop("size", "Size", Value::Vec3(d.size)).with_ui(ParamUi::Point3).into());
    g.children.push(pixels(ids, "radius", "Radius", d.radius, 5000.0).into());
    g.children.push(pixels(ids, "tube", "Tube Radius", d.tube, 5000.0).into());
    g.children.push(pixels(ids, "height", "Height", d.height, 5000.0).into());
    let mut seg = ids.prop("segments", "Segments", Value::Scalar(f64::from(d.segments))).with_ui(slider(3.0, 128.0, 3.0, 96.0, 0));
    seg.static_only = true;
    g.children.push(seg.into());
    let mut rings = ids.prop("rings", "Rings", Value::Scalar(f64::from(d.rings))).with_ui(slider(2.0, 64.0, 2.0, 48.0, 0));
    rings.static_only = true;
    g.children.push(rings.into());
    g.children.push(hidden(ids, "parent", Value::Scalar(0.0)).into());
    g.children.push(hidden(ids, "material", Value::Scalar(material as f64)).into());
    g
}

/// The scene objects of a 3D Studio effect instance.
pub fn objects(fx: &PropGroup) -> impl Iterator<Item = &PropGroup> {
    fx.sub(SCENE).into_iter().flat_map(|s| s.groups()).filter(|g| g.match_id == OBJECT)
}

/// The scene materials of a 3D Studio effect instance.
pub fn materials(fx: &PropGroup) -> impl Iterator<Item = &PropGroup> {
    fx.sub(SCENE).into_iter().flat_map(|s| s.groups()).filter(|g| g.match_id == MATERIAL)
}

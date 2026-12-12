//! 3D Studio: add the effect, and edit its scene (objects, materials and the scene's lighting)
//! as property groups. Every edit is one undo step, and because the scene lives in the effect's
//! property tree it saves with the project.
//!
//! The editor window (`crates/ui-egui/src/panels/studio.rs`) drives these commands through
//! [`crate::Session::execute`] and draws its preview with [`preview`].

use effectcraft_effects::studio::{self, mesh, scene};
use effectcraft_keyframe::Value as KV;
use effectcraft_project::build::Ids;
use effectcraft_project::{ItemId, LayerId, Node, PropGroup, Uid};
use serde_json::{Value, json};

use super::{CommandSpec, b_p, bad, f_p, layer_mut, layer_p, merge_p, str_p};
use crate::{EngineError, Result, Session, cmd};

fn is_studio(g: &PropGroup) -> bool {
    matches!(&g.kind, effectcraft_project::GroupKind::Effect { effect } if effect == studio::ID)
}

/// The 3D Studio effects of a layer, in stack order.
fn effects_of(l: &effectcraft_project::Layer) -> impl Iterator<Item = &PropGroup> {
    l.effects().into_iter().flat_map(|fx| fx.groups().filter(|g| is_studio(g)))
}

/// The effect the command works on: its `effect` uid, else the layer's first 3D Studio effect.
fn target(s: &Session, cid: ItemId, lid: LayerId, p: &Value, cmd: &str) -> Result<Uid> {
    let l = s.project.comp(cid).and_then(|c| c.layer(lid)).ok_or(EngineError::NoComp)?;
    match p.get("effect").and_then(Value::as_u64) {
        Some(u) => effects_of(l).find(|g| g.uid == u).map(|g| g.uid).ok_or_else(|| bad(cmd, format!("no 3D Studio effect {u} on this layer"))),
        None => effects_of(l)
            .next()
            .map(|g| g.uid)
            .ok_or_else(|| bad(cmd, "the layer has no 3D Studio effect (apply it from the Effects panel, or run studio.add)")),
    }
}

/// The effect's scene group, made when the effect has none.
///
/// A 3D Studio effect applied from the Effects panel has no scene children yet (`studio.add`
/// builds a starting scene, `effect.apply` does not). Every scene edit goes through here, so the
/// first object, material or setting creates the scene instead of failing with "the scene is
/// gone" and leaving the click with no effect.
fn ensure_scene<'a>(ids: &mut Ids, fx: &'a mut PropGroup) -> &'a mut PropGroup {
    if !fx.children.iter().any(|c| matches!(c, Node::Group(g) if g.match_id == scene::SCENE)) {
        let g = scene::scene_group(ids);
        fx.children.push(g.into());
    }
    fx.sub_mut(scene::SCENE).expect("the scene group exists")
}

/// The first material of the scene, made when there is none (a new object needs one).
fn ensure_material(ids: &mut Ids, sc: &mut PropGroup) -> u64 {
    if let Some(g) = sc.groups().find(|g| g.match_id == scene::MATERIAL) {
        return g.uid;
    }
    let mat = scene::material_group(ids, "Material 1", [0.8, 0.8, 0.8]);
    let uid = mat.uid;
    sc.children.push(mat.into());
    uid
}

/// The error for a scene edit on an effect that has no scene: the first Add Object creates one.
fn no_scene(cmd: &str) -> EngineError {
    bad(cmd, "the 3D Studio effect has no scene yet (Add Object creates one)")
}

fn pt3(v: Option<&Value>) -> Option<[f64; 3]> {
    let a = v?.as_array()?;
    Some([a.first()?.as_f64()?, a.get(1)?.as_f64()?, a.get(2)?.as_f64()?])
}

fn effect_bounds(s: &Session, cid: ItemId, lid: LayerId) -> Result<[f64; 2]> {
    let comp = s.project.comp(cid).ok_or(EngineError::NoComp)?;
    let l = comp.layer(lid).ok_or(EngineError::NoComp)?;
    Ok(effectcraft_render::effect_bounds(&s.project, comp, l).0)
}

/// `studio.add`: add a 3D Studio effect to a layer with a starting scene (a cube and a material).
fn add(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "studio.add";
    let (cid, lid) = layer_p(s, p, CMD)?;
    let size = effect_bounds(s, cid, lid)?;
    let shape = match str_p(p, "shape") {
        Some(name) => {
            mesh::Kind::from_name(name).ok_or_else(|| bad(CMD, format!("unknown shape `{name}` (Cube | Sphere | Plane | Cylinder | Cone | Torus)")))?
        }
        None => mesh::Kind::Cube,
    };
    let position = pt3(p.get("position")).unwrap_or([size[0] * 0.5, size[1] * 0.5, 0.0]);
    let base = p
        .get("baseColor")
        .and_then(|v| v.as_array())
        .and_then(|a| Some([a.first()?.as_f64()?, a.get(1)?.as_f64()?, a.get(2)?.as_f64()?]))
        .unwrap_or([0.8, 0.8, 0.8]);
    let empty = b_p(p, "emptyScene").unwrap_or(false);
    let out = s.edit("Add 3D Studio", merge_p(p), |proj, st| {
        let mut next = proj.next_id;
        let spec = effectcraft_effects::find(studio::ID).ok_or_else(|| EngineError::Other("the 3D Studio effect is missing".into()))?;
        let mut ids = Ids(&mut next);
        let l = layer_mut(proj, cid, lid)?;
        let fxg = l.props.sub_mut("effects").ok_or_else(|| bad(CMD, "this layer has no effects"))?;
        let n = fxg.groups().filter(|g| is_studio(g)).count();
        let name = if n == 0 { spec.name.to_string() } else { format!("{} {}", spec.name, n + 1) };
        let mut g = effectcraft_effects::instantiate(spec, &mut ids, &name, size);
        let fx_uid = g.uid;
        let mut sc = scene::scene_group(&mut ids);
        let mat = scene::material_group(&mut ids, "Material 1", base);
        let mat_uid = mat.uid;
        sc.children.push(mat.into());
        let obj_uid = if empty {
            0
        } else {
            let obj = scene::object_group(&mut ids, &format!("{} 1", shape.label()), shape, position, mat_uid);
            let u = obj.uid;
            sc.children.push(obj.into());
            u
        };
        g.children.push(sc.into());
        fxg.children.push(g.into());
        proj.next_id = next;
        st.selected_layers = vec![lid];
        st.selected_props = vec![(lid, fx_uid)];
        Ok((fx_uid, obj_uid, mat_uid))
    })?;
    Ok(json!({"layer": lid.0, "effect": out.0, "object": out.1, "material": out.2}))
}

/// Add an object to the scene (`studio.addObject`).
fn add_object(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "studio.addObject";
    let (cid, lid) = layer_p(s, p, CMD)?;
    let fx_uid = target(s, cid, lid, p, CMD)?;
    let kind = match str_p(p, "shape") {
        Some(name) => mesh::Kind::from_name(name).ok_or_else(|| bad(CMD, format!("unknown shape `{name}`")))?,
        None => mesh::Kind::Cube,
    };
    let size = effect_bounds(s, cid, lid)?;
    let position = pt3(p.get("position"));
    let name = str_p(p, "name").map(str::to_string);
    let material = p.get("material").and_then(Value::as_u64).unwrap_or(0);
    let out = s.edit("Add 3D Object", merge_p(p), |proj, st| {
        let mut next = proj.next_id;
        let l = layer_mut(proj, cid, lid)?;
        let mut ids = Ids(&mut next);
        let fx = l.props.find_group_mut(fx_uid).ok_or_else(|| bad(CMD, "the 3D Studio effect is gone"))?;
        let sc = ensure_scene(&mut ids, fx);
        let n = sc.groups().filter(|g| g.match_id == scene::OBJECT).count();
        let name = name.unwrap_or_else(|| format!("{} {}", kind.label(), n + 1));
        let material = if material == 0 { ensure_material(&mut ids, sc) } else { material };
        // Without a position the object lands at the layer's centre, stepped down and right for
        // each object already there, so a new object is never hidden inside an older one.
        let position = position.unwrap_or_else(|| {
            let k = n as f64;
            [size[0] * 0.5 + k * 24.0, size[1] * 0.5 + k * 24.0, 0.0]
        });
        let obj = scene::object_group(&mut ids, &name, kind, position, material);
        let uid = obj.uid;
        sc.children.push(obj.into());
        proj.next_id = next;
        st.selected_layers = vec![lid];
        st.selected_props = vec![(lid, uid)];
        Ok((uid, name))
    })?;
    Ok(json!({"layer": lid.0, "effect": fx_uid, "object": out.0, "name": out.1}))
}

/// The uids a command names in `objects` (or its single `object`).
fn object_keys(p: &Value, cmd: &str) -> Result<Vec<Uid>> {
    let mut out: Vec<Uid> = vec![];
    if let Some(v) = p.get("object").and_then(Value::as_u64) {
        out.push(v);
    }
    if let Some(Value::Array(a)) = p.get("objects") {
        for v in a {
            let u = v.as_u64().ok_or_else(|| bad(cmd, "`objects` must be an array of object uids"))?;
            if !out.contains(&u) {
                out.push(u);
            }
        }
    }
    if out.is_empty() {
        return Err(bad(cmd, "missing `object` (a uid) or `objects` (uids)"));
    }
    Ok(out)
}

/// Remove objects (`studio.removeObjects`).
fn remove_objects(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "studio.removeObjects";
    let (cid, lid) = layer_p(s, p, CMD)?;
    let fx_uid = target(s, cid, lid, p, CMD)?;
    let keys = object_keys(p, CMD)?;
    let n = s.edit("Delete 3D Objects", merge_p(p), |proj, st| {
        let l = layer_mut(proj, cid, lid)?;
        let fx = l.props.find_group_mut(fx_uid).ok_or_else(|| bad(CMD, "the 3D Studio effect is gone"))?;
        let sc = fx.sub_mut(scene::SCENE).ok_or_else(|| no_scene(CMD))?;
        let before = sc.children.len();
        sc.children.retain(|c| !(c.match_id() == scene::OBJECT && keys.contains(&c.uid())));
        // Children of a deleted object lose their parent rather than pointing at nothing.
        for c in sc.children.iter_mut() {
            if let Node::Group(g) = c
                && g.match_id == scene::OBJECT
                && let Some(pr) = g.get_mut("parent")
                && let KV::Scalar(v) = pr.value
                && keys.contains(&(v as u64))
            {
                pr.value = KV::Scalar(0.0);
            }
        }
        st.selected_props.retain(|(_, u)| !keys.contains(u));
        Ok(before.saturating_sub(sc.children.len()))
    })?;
    Ok(json!({"removed": n}))
}

/// Duplicate objects with fresh uids (`studio.duplicateObjects`); the copies keep their material.
fn duplicate_objects(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "studio.duplicateObjects";
    let (cid, lid) = layer_p(s, p, CMD)?;
    let fx_uid = target(s, cid, lid, p, CMD)?;
    let keys = object_keys(p, CMD)?;
    let copies = s.edit("Duplicate 3D Objects", merge_p(p), |proj, st| {
        let mut next = proj.next_id;
        let l = layer_mut(proj, cid, lid)?;
        let fx = l.props.find_group_mut(fx_uid).ok_or_else(|| bad(CMD, "the 3D Studio effect is gone"))?;
        let sc = fx.sub_mut(scene::SCENE).ok_or_else(|| no_scene(CMD))?;
        let mut made = vec![];
        for key in &keys {
            let Some(i) = sc.children.iter().position(|c| c.uid() == *key && c.match_id() == scene::OBJECT) else { continue };
            let Some(orig) = sc.children[i].as_group().cloned() else { continue };
            let mut copy = orig;
            copy.reassign_uids(&mut next);
            copy.name = format!("{} copy", copy.name);
            let uid = copy.uid;
            sc.children.insert(i + 1, Node::Group(copy));
            made.push(uid);
        }
        proj.next_id = next;
        st.selected_props = made.iter().map(|u| (lid, *u)).collect();
        Ok(made)
    })?;
    Ok(json!({"objects": copies}))
}

/// Edit an object's properties (`studio.setObject`). Values are set at the current time, so a
/// keyframed object gets a key at the playhead.
fn set_object(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "studio.setObject";
    let (cid, lid) = layer_p(s, p, CMD)?;
    let fx_uid = target(s, cid, lid, p, CMD)?;
    let key = p.get("object").and_then(Value::as_u64).ok_or_else(|| bad(CMD, "missing `object` (a uid)"))?;
    let comp_time = s.time_of(cid);
    let lt = s.project.comp(cid).and_then(|c| c.layer(lid)).map(|l| l.layer_time(comp_time)).unwrap_or_default();
    let shape = match str_p(p, "shape") {
        Some(name) => Some(mesh::Kind::from_name(name).ok_or_else(|| bad(CMD, format!("unknown shape `{name}`")))?),
        None => None,
    };
    let mut set = vec![];
    let mut push = |k: &str, v: Option<KV>| {
        if let Some(v) = v {
            set.push((k.to_string(), v));
        }
    };
    push("visible", b_p(p, "visible").map(KV::Bool));
    push("position", pt3(p.get("position")).map(KV::Vec3));
    push("rotation", pt3(p.get("rotation")).map(KV::Vec3));
    push("scale", pt3(p.get("scale")).map(KV::Vec3));
    push("size", pt3(p.get("size")).map(KV::Vec3));
    for (k, m) in [("radius", "radius"), ("tube", "tube"), ("height", "height"), ("segments", "segments"), ("rings", "rings")] {
        push(m, f_p(p, k).map(KV::Scalar));
    }
    push("parent", p.get("parent").and_then(Value::as_u64).map(|u| KV::Scalar(u as f64)));
    push("material", p.get("material").and_then(Value::as_u64).map(|u| KV::Scalar(u as f64)));
    push("shape", shape.map(|k| KV::Enum(k.index())));
    let name = str_p(p, "name").map(str::to_string);
    if set.is_empty() && name.is_none() {
        return Err(bad(
            CMD,
            "nothing to set (name, visible, shape, position, rotation, scale, size, radius, tube, height, segments, rings, parent, material)",
        ));
    }
    s.edit("Edit 3D Object", merge_p(p), |proj, st| {
        let l = layer_mut(proj, cid, lid)?;
        let fx = l.props.find_group_mut(fx_uid).ok_or_else(|| bad(CMD, "the 3D Studio effect is gone"))?;
        let sc = fx.sub_mut(scene::SCENE).ok_or_else(|| no_scene(CMD))?;
        let g = sc
            .children
            .iter_mut()
            .find(|c| c.uid() == key && c.match_id() == scene::OBJECT)
            .and_then(Node::as_group_mut)
            .ok_or_else(|| bad(CMD, format!("no 3D object {key}")))?;
        if let Some(n) = &name {
            g.name = n.clone();
        }
        for (k, v) in &set {
            if let Some(pr) = g.children.iter_mut().find_map(|c| match c {
                Node::Prop(pr) if pr.match_id == *k => Some(pr),
                _ => None,
            }) {
                pr.set_value_at(lt, v.clone());
            }
        }
        st.selected_props = vec![(lid, key)];
        Ok(())
    })?;
    Ok(Value::Null)
}

/// Add a material (`studio.addMaterial`).
fn add_material(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "studio.addMaterial";
    let (cid, lid) = layer_p(s, p, CMD)?;
    let fx_uid = target(s, cid, lid, p, CMD)?;
    let base = p
        .get("baseColor")
        .and_then(|v| v.as_array())
        .and_then(|a| Some([a.first()?.as_f64()?, a.get(1)?.as_f64()?, a.get(2)?.as_f64()?]))
        .unwrap_or([0.8, 0.8, 0.8]);
    let name = str_p(p, "name").map(str::to_string);
    let uid = s.edit("Add 3D Material", merge_p(p), |proj, st| {
        let mut next = proj.next_id;
        let l = layer_mut(proj, cid, lid)?;
        let fx = l.props.find_group_mut(fx_uid).ok_or_else(|| bad(CMD, "the 3D Studio effect is gone"))?;
        let mut ids = Ids(&mut next);
        let sc = ensure_scene(&mut ids, fx);
        let n = sc.groups().filter(|g| g.match_id == scene::MATERIAL).count();
        let name = name.unwrap_or_else(|| format!("Material {}", n + 1));
        let mat = scene::material_group(&mut ids, &name, base);
        let uid = mat.uid;
        sc.children.push(mat.into());
        proj.next_id = next;
        st.selected_props = vec![(lid, uid)];
        Ok(uid)
    })?;
    Ok(json!({"layer": lid.0, "effect": fx_uid, "material": uid}))
}

/// Edit a material (`studio.setMaterial`).
fn set_material(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "studio.setMaterial";
    let (cid, lid) = layer_p(s, p, CMD)?;
    let fx_uid = target(s, cid, lid, p, CMD)?;
    let key = p.get("material").and_then(Value::as_u64).ok_or_else(|| bad(CMD, "missing `material` (a uid)"))?;
    let color = |k: &str| -> Option<KV> {
        let a = p.get(k)?.as_array()?;
        let r = a.first()?.as_f64()?;
        let g = a.get(1)?.as_f64()?;
        let b = a.get(2)?.as_f64()?;
        let al = a.get(3).and_then(Value::as_f64).unwrap_or(1.0);
        Some(KV::Color([r, g, b, al]))
    };
    let mut set = vec![];
    for (k, v) in [
        ("metallic", f_p(p, "metallic").map(KV::Scalar)),
        ("roughness", f_p(p, "roughness").map(KV::Scalar)),
        ("opacity", f_p(p, "opacity").map(KV::Scalar)),
        ("emissionStrength", f_p(p, "emissionStrength").map(KV::Scalar)),
        ("baseColor", color("baseColor")),
        ("emissionColor", color("emissionColor")),
    ] {
        if let Some(v) = v {
            set.push((k, v));
        }
    }
    let name = str_p(p, "name").map(str::to_string);
    if set.is_empty() && name.is_none() {
        return Err(bad(CMD, "nothing to set (name, baseColor, metallic, roughness, opacity, emissionColor, emissionStrength)"));
    }
    s.edit("Edit 3D Material", merge_p(p), |proj, st| {
        let l = layer_mut(proj, cid, lid)?;
        let fx = l.props.find_group_mut(fx_uid).ok_or_else(|| bad(CMD, "the 3D Studio effect is gone"))?;
        let sc = fx.sub_mut(scene::SCENE).ok_or_else(|| no_scene(CMD))?;
        let g = sc
            .children
            .iter_mut()
            .find(|c| c.uid() == key && c.match_id() == scene::MATERIAL)
            .and_then(Node::as_group_mut)
            .ok_or_else(|| bad(CMD, format!("no 3D material {key}")))?;
        if let Some(n) = &name {
            g.name = n.clone();
        }
        for (k, v) in &set {
            if let Some(pr) = g.get_mut(k) {
                pr.value = v.clone();
            }
        }
        st.selected_props = vec![(lid, key)];
        Ok(())
    })?;
    Ok(Value::Null)
}

/// Remove a material (`studio.removeMaterial`); objects using it fall back to the first material.
fn remove_material(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "studio.removeMaterial";
    let (cid, lid) = layer_p(s, p, CMD)?;
    let fx_uid = target(s, cid, lid, p, CMD)?;
    let key = p.get("material").and_then(Value::as_u64).ok_or_else(|| bad(CMD, "missing `material` (a uid)"))?;
    s.edit("Delete 3D Material", merge_p(p), |proj, st| {
        let l = layer_mut(proj, cid, lid)?;
        let fx = l.props.find_group_mut(fx_uid).ok_or_else(|| bad(CMD, "the 3D Studio effect is gone"))?;
        let sc = fx.sub_mut(scene::SCENE).ok_or_else(|| no_scene(CMD))?;
        let before = sc.children.len();
        sc.children.retain(|c| !(c.match_id() == scene::MATERIAL && c.uid() == key));
        for c in sc.children.iter_mut() {
            if let Node::Group(g) = c
                && g.match_id == scene::OBJECT
                && let Some(pr) = g.get_mut("material")
                && matches!(&pr.value, KV::Scalar(v) if *v as u64 == key)
            {
                pr.value = KV::Scalar(0.0);
            }
        }
        st.selected_props.retain(|(_, u)| *u != key);
        Ok(before.saturating_sub(sc.children.len()))
    })?;
    Ok(Value::Null)
}

/// The scene's own settings (`studio.setScene`): Quality, Ambient, the key light, Background.
fn set_scene(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "studio.setScene";
    let (cid, lid) = layer_p(s, p, CMD)?;
    let fx_uid = target(s, cid, lid, p, CMD)?;
    let mut set = vec![];
    let quality = match (p.get("quality").and_then(Value::as_u64), str_p(p, "quality")) {
        (Some(i), _) => Some(i.min(3)),
        (None, Some(name)) => studio::QUALITY.iter().position(|q| q.eq_ignore_ascii_case(name)).map(|i| i as u64),
        _ => None,
    };
    if let Some(q) = quality {
        set.push(("quality", KV::Enum(q as u32)));
    }
    let background = match (p.get("background").and_then(Value::as_u64), str_p(p, "background")) {
        (Some(i), _) => Some(i.min(1)),
        (None, Some(name)) => studio::BACKGROUNDS.iter().position(|b| b.eq_ignore_ascii_case(name)).map(|i| i as u64),
        _ => None,
    };
    if let Some(bg) = background {
        set.push(("background", KV::Enum(bg as u32)));
    }
    for (k, m) in [("ambient", "ambient"), ("lightIntensity", "lightIntensity"), ("lightAzimuth", "lightAzimuth"), ("lightElevation", "lightElevation")] {
        if let Some(v) = f_p(p, k) {
            set.push((m, KV::Scalar(v)));
        }
    }
    if let Some(a) = p.get("backgroundColor").and_then(|v| v.as_array())
        && let (Some(r), Some(g), Some(b)) = (a.first().and_then(Value::as_f64), a.get(1).and_then(Value::as_f64), a.get(2).and_then(Value::as_f64))
    {
        set.push(("backgroundColor", KV::Color([r, g, b, 1.0])));
    }
    if set.is_empty() {
        return Err(bad(CMD, "nothing to set (quality, ambient, lightIntensity, lightAzimuth, lightElevation, background, backgroundColor)"));
    }
    s.edit("3D Studio Scene Settings", merge_p(p), |proj, st| {
        let l = layer_mut(proj, cid, lid)?;
        let fx = l.props.find_group_mut(fx_uid).ok_or_else(|| bad(CMD, "the 3D Studio effect is gone"))?;
        for (k, v) in &set {
            if let Some(pr) = fx.get_mut(k) {
                pr.value = v.clone();
            }
        }
        st.selected_props = vec![(lid, fx_uid)];
        Ok(())
    })?;
    Ok(Value::Null)
}

/// The effect's scene at the current time (`studio.scene`), for the editor and for agents.
fn scene_info(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "studio.scene";
    let (cid, lid) = layer_p(s, p, CMD)?;
    let comp = s.project.comp(cid).ok_or(EngineError::NoComp)?.clone();
    let layer = comp.layer(lid).ok_or(EngineError::NoComp)?.clone();
    let fx_uid = target(s, cid, lid, p, CMD)?;
    let t = match p.get("time").and_then(Value::as_f64) {
        Some(secs) => effectcraft_time::Tick::from_seconds_f64(secs),
        None => s.time_of(cid),
    };
    let ctx = effectcraft_render::EvalCtx::new(&s.project, cid, &comp, t);
    let g = layer.props.find_group(fx_uid).ok_or_else(|| bad(CMD, "the 3D Studio effect is gone"))?;
    let params = effectcraft_effects::flatten_params(g, &mut |pr| ctx.value(&layer, pr));
    let scene = scene::parse(&params);
    let [w, h] = effectcraft_render::effect_bounds(&s.project, &comp, &layer).0;
    let objects: Vec<Value> = scene
        .objects
        .iter()
        .map(|o| {
            json!({
                "object": o.uid,
                "name": o.name,
                "visible": o.visible,
                "shape": o.kind.label(),
                "position": o.position,
                "rotation": o.rotation,
                "scale": o.scale,
                "size": o.params.size,
                "radius": o.params.radius,
                "tube": o.params.tube,
                "height": o.params.height,
                "segments": o.params.segments,
                "rings": o.params.rings,
                "parent": o.parent,
                "material": o.material,
            })
        })
        .collect();
    let materials: Vec<Value> = scene
        .materials
        .iter()
        .map(|m| {
            json!({
                "material": m.uid,
                "name": m.name,
                "baseColor": m.base,
                "metallic": m.metallic,
                "roughness": m.roughness,
                "opacity": m.opacity,
                "emissionColor": m.emission,
                "emissionStrength": m.emission_strength,
            })
        })
        .collect();
    Ok(json!({
        "layer": lid.0,
        "effect": fx_uid,
        "width": w,
        "height": h,
        "objects": objects,
        "materials": materials,
        "settings": {
            "quality": g.get("quality").map(|pr| ctx.value(&layer, pr).as_enum()).unwrap_or(2),
            "ambient": params.get("ambient").map(KV::as_f64).unwrap_or(25.0),
            "lightIntensity": params.get("lightIntensity").map(KV::as_f64).unwrap_or(100.0),
            "lightAzimuth": params.get("lightAzimuth").map(KV::as_f64).unwrap_or(40.0),
            "lightElevation": params.get("lightElevation").map(KV::as_f64).unwrap_or(40.0),
            "background": params.get("background").map(KV::as_enum).unwrap_or(0),
            "backgroundColor": params.get("backgroundColor").map(KV::as_color).unwrap_or([0.0, 0.0, 0.0, 1.0]),
        },
    }))
}

/// What the editor asks for in [`preview`].
#[derive(Clone, Copy, Debug)]
pub struct PreviewRequest {
    pub layer: u64,
    pub effect: u64,
    pub width: u32,
    pub height: u32,
    /// Samples per axis (1 or 2).
    pub aa: u32,
    /// Draw through the composition camera (the final render) instead of the editor's own view.
    pub comp_camera: bool,
    pub yaw: f64,
    pub pitch: f64,
    pub distance: f64,
    pub target: [f64; 3],
    pub ortho: bool,
    /// Draw the viewport grid (an editor aid; never in the final render).
    pub grid: bool,
    /// Interaction preview: cheaper shading at full resolution (never the final render).
    pub fast_shading: bool,
}

impl Default for PreviewRequest {
    fn default() -> Self {
        PreviewRequest {
            layer: 0,
            effect: 0,
            width: 320,
            height: 180,
            aa: 1,
            comp_camera: true,
            yaw: 35.0,
            pitch: 20.0,
            distance: 1200.0,
            target: [0.0; 3],
            ortho: false,
            grid: true,
            fast_shading: false,
        }
    }
}

/// The composition camera in the effect's pixel space, as `EffectHost::comp_scene` builds it and
/// [`effectcraft_effects::CompScene::rebased`] moves it into effect space: the comp camera's view
/// of the layer brought back through the inverse of how the layer composites.
///
/// `None` when the result cannot draw the layer plane: no invertible layer transform, a matrix
/// with no finite values, an orthographic comp camera (its W row is constant, so it carries no
/// depth for the rasteriser) or a camera that does not look at the layer plane. The editor then
/// shows its own view instead of an empty picture.
fn comp_camera(ctx: &effectcraft_render::EvalCtx, layer: &effectcraft_project::Layer, size: [f64; 2], origin: [f64; 2]) -> Option<studio::raster::Camera> {
    let world = ctx.world_matrix(layer);
    let (cam, _, _) = ctx.camera();
    let p = (cam * world).0;
    let back = ctx.layer_to_comp(layer).0.inverse()?.0;
    let rows = [p[0], p[1], p[3]];
    let mut m: [[f64; 4]; 3] = std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| back[i][k] * rows[k][j]).sum()));
    // Effect space starts at the effect's origin, not at the layer's: a shape, text or adjustment
    // layer's effect bounds begin half a comp above and left of the layer's own origin. Without
    // this the camera views a scene that is shifted by that origin.
    if origin != [0.0; 2] {
        for row in m.iter_mut() {
            row[3] += row[0] * origin[0] + row[1] * origin[1];
        }
        let w = m[2];
        for (row, o) in m.iter_mut().zip(origin) {
            for (v, wv) in row.iter_mut().zip(w) {
                *v -= o * wv;
            }
        }
    }
    if m.iter().flatten().any(|v| !v.is_finite()) {
        return None;
    }
    // An orthographic camera has a constant W: the rasteriser would compare every sample against
    // the same depth and keep only the first triangle.
    if m[2][0].abs() < 1e-12 && m[2][1].abs() < 1e-12 && m[2][2].abs() < 1e-12 {
        return None;
    }
    let camera = studio::raster::Camera::from_comp(&m);
    let centre = [size[0] * 0.5, size[1] * 0.5, 0.0];
    let w = camera.m[2][0] * centre[0] + camera.m[2][1] * centre[1] + camera.m[2][2] * centre[2] + camera.m[2][3];
    (w > 1e-3).then_some(camera)
}

/// The editor's own orbit camera, framing `target` (the layer centre when the editor asks for the
/// default) through the layer's pixel frame.
fn editor_camera(r: &PreviewRequest, lw: f64, lh: f64) -> studio::raster::Camera {
    let target = if r.target == [0.0; 3] { [lw * 0.5, lh * 0.5, 0.0] } else { r.target };
    studio::view_camera(r.yaw, r.pitch, r.distance, target, lw, lh, r.ortho)
}

/// The parsed scene of the last preview, kept between previews: a camera move does not change the
/// scene, and flattening every property and parsing it again cost time on every orbit frame.
struct SceneCache {
    /// layer, effect, project revision, time.
    key: (u64, u64, u64, i64),
    scene: scene::Scene,
}

thread_local! {
    static PARSED: std::cell::RefCell<Option<SceneCache>> = std::cell::RefCell::new(None);
}

/// How a preview's scene space maps into the preview image: the rasteriser's camera and the
/// effect-space → image mapping. The editor places the transform gizmo with it, on the same image
/// the rasteriser drew.
#[derive(Clone, Copy, Debug)]
pub struct View {
    /// Rows X, Y, W, as [`studio::raster::Camera`].
    pub m: [[f64; 4]; 3],
    pub offset: [f64; 2],
    pub ortho: bool,
    /// Effect-space pixels → image pixels.
    pub scale: f64,
    pub shift: [f64; 2],
}

impl View {
    /// Where a scene point lands in the preview image (pixels); `None` behind a perspective
    /// camera or for a non-finite point.
    pub fn project(&self, p: [f64; 3]) -> Option<[f64; 2]> {
        let dot = |r: [f64; 4]| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3];
        let (x, y, w) = (dot(self.m[0]), dot(self.m[1]), dot(self.m[2]));
        let (x, y) = if self.ortho {
            (x, y)
        } else {
            if !(w > 1e-6) || !w.is_finite() {
                return None;
            }
            (x / w, y / w)
        };
        let sx = (x + self.offset[0]) * self.scale + self.shift[0];
        let sy = (y + self.offset[1]) * self.scale + self.shift[1];
        (sx.is_finite() && sy.is_finite()).then_some([sx, sy])
    }
}

/// Render the editor's preview: RGBA bytes, the 1-based object index per pixel (0 = nothing) and
/// the [`View`] the rasteriser used. `None` when the layer or effect is gone. Everything is
/// computed on the calling thread; the editor caches the result until the project or the camera
/// changes.
///
/// The parsed scene is cached by `(layer, effect, revision, time)`, so an orbit, pan or zoom reuses
/// it: only a project edit or the playhead re-evaluates and re-parses the scene.
pub fn preview(s: &Session, r: &PreviewRequest) -> Option<(Vec<u8>, Vec<u32>, View)> {
    let started = std::time::Instant::now();
    let cid = s.active_comp_id()?;
    let comp = s.project.comp(cid)?.clone();
    let layer = comp.layer(LayerId(r.layer))?.clone();
    let t = s.time_of(cid);
    let key = (r.layer, r.effect, s.revision, t.0);
    let reused = PARSED.with(|c| c.borrow_mut().take());
    let entry = match reused {
        Some(c) if c.key == key => c,
        _ => {
            let g = layer.props.find_group(r.effect)?;
            let params = {
                let ctx = effectcraft_render::EvalCtx::new(&s.project, cid, &comp, t);
                effectcraft_effects::flatten_params(g, &mut |pr| ctx.value(&layer, pr))
            };
            SceneCache { key, scene: scene::parse(&params) }
        }
    };
    let eval_us = studio::perf::ms(started);
    let cam_started = std::time::Instant::now();
    let ([lw, lh], origin) = effectcraft_render::effect_bounds(&s.project, &comp, &layer);
    let (lw, lh) = (lw.max(1.0), lh.max(1.0));
    let camera = if r.comp_camera {
        let ctx = effectcraft_render::EvalCtx::new(&s.project, cid, &comp, t);
        comp_camera(&ctx, &layer, [lw, lh], origin).unwrap_or_else(|| editor_camera(r, lw, lh))
    } else {
        editor_camera(r, lw, lh)
    };
    let (w, h) = (r.width.clamp(16, 4096), r.height.clamp(16, 4096));
    let scale = (f64::from(w) / lw).min(f64::from(h) / lh);
    let shift = [(f64::from(w) - lw * scale) * 0.5, (f64::from(h) - lh * scale) * 0.5];
    let screen = studio::raster::Screen { scale, offset: shift };
    let camera_us = studio::perf::ms(cam_started);
    let p = studio::preview(&entry.scene, &camera, &screen, w, h, r.aa, r.grid, r.fast_shading);
    // The rasteriser published its own phases; add the two the engine owns.
    studio::perf::store(studio::perf::Stats { eval_us, camera_us, ..studio::perf::last() });
    PARSED.with(|c| *c.borrow_mut() = Some(entry));
    let view = View { m: camera.m, offset: camera.offset, ortho: camera.ortho, scale, shift };
    Some((studio::preview_rgba(&p), p.ids, view))
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "studio.add",
            "3D Studio",
            ["Layer", "New"],
            None,
            "{layer?, shape?: Cube | Sphere | Plane | Cylinder | Cone | Torus (Cube), position?: [x, y, z] (effect space: the layer's centre), baseColor?: [r, g, b] (0.8), emptyScene?}",
            super::has_comp,
            add
        ),
        cmd!(
            "studio.addObject",
            "Add 3D Object",
            [],
            None,
            "{layer?, effect?: uid, shape?: Cube | Sphere | Plane | Cylinder | Cone | Torus, name?, position?: [x, y, z] (the layer's centre), material?: uid}",
            super::has_comp,
            add_object
        ),
        cmd!("studio.removeObjects", "Delete 3D Objects", [], None, "{layer?, effect?: uid, object?: uid, objects?: [uid…]}", super::has_comp, remove_objects),
        cmd!(
            "studio.duplicateObjects",
            "Duplicate 3D Objects",
            [],
            None,
            "{layer?, effect?: uid, object?: uid, objects?: [uid…]}",
            super::has_comp,
            duplicate_objects
        ),
        cmd!(
            "studio.setObject",
            "Edit 3D Object",
            [],
            None,
            "{layer?, effect?: uid, object: uid, name?, visible?, shape?, position?: [x, y, z], rotation?: [x, y, z] (°), scale?: [x, y, z] (%), size?: [x, y, z] (px), radius?, tube?, height?, segments?, rings?, parent?: uid, material?: uid, merge?}",
            super::has_comp,
            set_object
        ),
        cmd!("studio.addMaterial", "Add 3D Material", [], None, "{layer?, effect?: uid, name?, baseColor?: [r, g, b] (0.8)}", super::has_comp, add_material),
        cmd!(
            "studio.setMaterial",
            "Edit 3D Material",
            [],
            None,
            "{layer?, effect?: uid, material: uid, name?, baseColor?: [r, g, b], metallic? (0..1), roughness? (0.02..1), opacity? (%), emissionColor?: [r, g, b], emissionStrength? (0..20)}",
            super::has_comp,
            set_material
        ),
        cmd!("studio.removeMaterial", "Delete 3D Material", [], None, "{layer?, effect?: uid, material: uid}", super::has_comp, remove_material),
        cmd!(
            "studio.setScene",
            "3D Studio Scene Settings",
            [],
            None,
            "{layer?, effect?: uid, quality?: Draft | Low | Medium | High | 0..3, ambient? (%), lightIntensity? (%), lightAzimuth? (°), lightElevation? (°, -90..90), background?: Transparent | Color | 0..1, backgroundColor?: [r, g, b]}",
            super::has_comp,
            set_scene
        ),
        crate::query!("studio.scene", "3D Studio Scene", "{layer?, effect?: uid, time? (s)}", scene_info),
    ]
}

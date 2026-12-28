//! The physics library's meshes: zombie.core.physics.Bullet.initPhysicsMeshes, over the `physicsShape` scripts (the
//! raised road ramps) and the vehicle scripts' mesh shapes.
use std::collections::HashMap;
use std::path::Path;

use crate::java;
use crate::native::assimp;
use crate::org::joml::matrix4f::Matrix4f;
use crate::org::joml::quaternionf::Quaternionf;
use crate::zombie::core::math::pz_math;
use crate::zombie::core::skinnedmodel::model::jassimp::processed_ai_scene::{
    ProcessedAiScene, ProcessedAiSceneParams,
};
use crate::zombie::core::skinnedmodel::model::jassimp::LoadMode;
use crate::zombie::scripting::objects::vehicle_script::VehicleScript;
use crate::zombie::scripting::script_manager::ScriptManager;
use crate::zombie::scripting::script_parser;

/// zombie.scripting.objects.PhysicsShapeScript
#[derive(Clone, Debug, PartialEq)]
pub struct PhysicsShapeScript {
    pub mesh_name: String,
    pub translate: [f32; 3],
    pub rotate: [f32; 3],
    pub scale: f32,
    pub post_process: Option<String>,
    pub all_meshes: bool,
}

impl PhysicsShapeScript {
    /// zombie.scripting.objects.PhysicsShapeScript.Load; `total_file` is the script's `physicsShape name { .. }`
    pub fn load(total_file: &str) -> Self {
        let mut s = PhysicsShapeScript {
            mesh_name: String::new(),
            translate: [0.0; 3],
            rotate: [0.0; 3],
            scale: 1.0,
            post_process: None,
            all_meshes: false,
        };
        let parsed = script_parser::parse(total_file);
        let Some(block) = parsed.children.first() else {
            return s;
        };
        let vector = |v: &str, into: &mut [f32; 3]| {
            for (to, from) in into.iter_mut().zip(v.split(' ')) {
                *to = pz_math::try_parse_float(Some(from), 0.0);
            }
        };
        let is_true = |v: &str| v.eq_ignore_ascii_case("true");
        let mut undo_core_scale = false;
        for value in &block.values {
            let k = java::trim(value.get_key());
            let v = java::trim(value.get_value());
            if k.eq_ignore_ascii_case("mesh") {
                s.mesh_name = v.to_string();
            } else if k.eq_ignore_ascii_case("translate") {
                vector(v, &mut s.translate);
            } else if k.eq_ignore_ascii_case("rotate") {
                vector(v, &mut s.rotate);
            } else if k.eq_ignore_ascii_case("scale") {
                s.scale = v.parse().unwrap_or(s.scale);
            } else if k.eq_ignore_ascii_case("allMeshes") {
                s.all_meshes = is_true(v);
            } else if k.eq_ignore_ascii_case("postProcess") {
                s.post_process = Some(v.to_string());
            } else if k.eq_ignore_ascii_case("undoCoreScale") {
                undo_core_scale = is_true(v);
            }
        }
        if undo_core_scale {
            s.scale *= 0.666_666_7;
        }
        s
    }
}

/// A mesh of a loaded shape: zombie.core.physics.PhysicsShape.OneMesh
pub struct OneMesh {
    pub transform: Option<Matrix4f>,
    pub points: Vec<f32>,
}

/// zombie.core.physics.FileTask_LoadPhysicsShape and PhysicsShape.onLoadedX
pub fn load_meshes(root: &Path, script: &PhysicsShapeScript) -> Result<Vec<OneMesh>, String> {
    let (file, mesh_name) = match script.mesh_name.split_once('|') {
        Some((f, m)) => (f, Some(m.to_string())),
        None => (script.mesh_name.as_str(), None),
    };
    // FileTask_AbstractLoadModel.getExtensionType
    let mods = crate::zombie::modding::loaded_mods::of(root);
    let (path, bytes) = ["fbx", "glb", "x"]
        .iter()
        .find_map(|ext| {
            let path = mods.path(root, &format!("media/models_X/{file}.{ext}"));
            let bytes = std::fs::read(&path).ok()?;
            Some((path, bytes))
        })
        .ok_or_else(|| format!("no model file for {file}"))?;
    let mut steps = vec![
        "FIND_INSTANCES",
        "MAKE_LEFT_HANDED",
        "LIMIT_BONE_WEIGHTS",
        "TRIANGULATE",
        "OPTIMIZE_MESHES",
        "REMOVE_REDUNDANT_MATERIALS",
        "JOIN_IDENTICAL_VERTICES",
    ];
    let path = path.to_string_lossy();
    // handlePostProcessFlags: not for a .x file
    if !path.ends_with(".x") {
        for flag in script.post_process.iter().flat_map(|p| p.split(';')) {
            if let Some(name) = flag.strip_prefix('+') {
                if !steps.contains(&name) {
                    steps.push(name);
                }
            } else if let Some(name) = flag.strip_prefix('-') {
                steps.retain(|s| *s != name);
            }
        }
    }
    let scene = assimp::import_file(&path, &bytes, &steps.join(","))?;
    let mut params = ProcessedAiSceneParams::create(&scene);
    params.mode = LoadMode::StaticMesh;
    params.mesh_name = mesh_name;
    params.all_meshes = script.all_meshes;
    let processed = ProcessedAiScene::process(&params)?;
    Ok(processed
        .static_meshes
        .iter()
        .map(|m| {
            let va = &m.vertices_unskinned;
            let points = (0..va.num_vertices)
                .flat_map(|j| (0..3).map(move |n| va.get_element_float(j, 0, n)))
                .collect();
            let transform = m.transform.as_ref().map(|t| Matrix4f {
                m00: t.m00,
                m01: t.m01,
                m02: t.m02,
                m03: t.m03,
                m10: t.m10,
                m11: t.m11,
                m12: t.m12,
                m13: t.m13,
                m20: t.m20,
                m21: t.m21,
                m22: t.m22,
                m23: t.m23,
                m30: t.m30,
                m31: t.m31,
                m32: t.m32,
                m33: t.m33,
                properties: 0,
            });
            OneMesh { transform, points }
        })
        .collect())
}

/// org.joml.Matrix4f.transpose
fn transposed(m: &Matrix4f) -> Matrix4f {
    Matrix4f {
        m00: m.m00,
        m01: m.m10,
        m02: m.m20,
        m03: m.m30,
        m10: m.m01,
        m11: m.m11,
        m12: m.m21,
        m13: m.m31,
        m20: m.m02,
        m21: m.m12,
        m22: m.m22,
        m23: m.m32,
        m30: m.m03,
        m31: m.m13,
        m32: m.m23,
        m33: m.m33,
        properties: 0,
    }
}

/// org.joml.Matrix4f.scaling(s)
fn scaling(s: f32) -> Matrix4f {
    Matrix4f {
        m00: s,
        m11: s,
        m22: s,
        // PROPERTY_AFFINE
        properties: 2,
        ..Matrix4f::default()
    }
}

/// zombie.core.physics.Bullet.translationRotateScale (org.joml.Matrix4f.translationRotateScale)
pub fn translation_rotate_scale([tx, ty, tz]: [f32; 3], rotate: [f32; 3], s: f32) -> Matrix4f {
    let [rx, ry, rz] = rotate.map(|r| r * (std::f64::consts::PI / 180.0) as f32);
    let q = Quaternionf::rotation_xyz(rx, ry, rz);
    let [qx, qy, qz, qw] = q.to_array();
    let (dqx, dqy, dqz) = (qx + qx, qy + qy, qz + qz);
    let (q00, q11, q22) = (dqx * qx, dqy * qy, dqz * qz);
    let (q01, q02, q03) = (dqx * qy, dqx * qz, dqx * qw);
    let (q12, q13, q23) = (dqy * qz, dqy * qw, dqz * qw);
    Matrix4f {
        m00: s - (q11 + q22) * s,
        m01: (q01 + q23) * s,
        m02: (q02 - q13) * s,
        m03: 0.0,
        m10: (q01 - q23) * s,
        m11: s - (q22 + q00) * s,
        m12: (q12 + q03) * s,
        m13: 0.0,
        m20: (q02 + q13) * s,
        m21: (q12 - q03) * s,
        m22: s - (q11 + q00) * s,
        m23: 0.0,
        m30: tx,
        m31: ty,
        m32: tz,
        m33: 1.0,
        properties: 2,
    }
}

/// zombie.core.physics.Bullet.transformPhysicsMeshPoints(xfrm, points, false)
pub fn transform_points(m: &Matrix4f, points: &[f32]) -> Vec<f32> {
    points
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|p| {
            let (x, y, z) = (p[0], p[1], p[2]);
            // org.joml.Vector3f.mulPosition, fma without `joml.useMathFma`
            [
                m.m00 * x + (m.m10 * y + (m.m20 * z + m.m30)),
                m.m01 * x + (m.m11 * y + (m.m21 * z + m.m31)),
                m.m02 * x + (m.m12 * y + (m.m22 * z + m.m32)),
            ]
        })
        .collect()
}

/// The points of a `physicsShape` mesh as the library gets them
pub fn shape_points(script: &PhysicsShapeScript, mesh: &OneMesh) -> Vec<f32> {
    let mut m = translation_rotate_scale(script.translate, script.rotate, script.scale);
    if let Some(t) = &mesh.transform {
        m.mul(&transposed(t));
    }
    transform_points(&m, &mesh.points)
}

/// The points of a vehicle script's mesh shape (type 3)
pub fn vehicle_shape_points(
    model_scale: f32,
    script: &PhysicsShapeScript,
    mesh: &OneMesh,
) -> Vec<f32> {
    let mut xfrm = scaling(model_scale);
    xfrm.mul(&translation_rotate_scale(
        script.translate,
        script.rotate,
        script.scale,
    ));
    if let Some(t) = &mesh.transform {
        xfrm.mul(&transposed(t));
    }
    transform_points(&xfrm, &mesh.points)
}

/// zombie.scripting.ScriptManager.getAllPhysicsShapes: (full type, script), in the list's order
pub fn all_physics_shapes(scripts: &ScriptManager) -> Vec<(String, PhysicsShapeScript)> {
    let mut out = Vec::new();
    for module in &scripts.module_list {
        let Some(names) = module.names.get("physicsShape") else {
            continue;
        };
        let all: Vec<&str> = names.iter().map(String::as_str).collect();
        // loadData's HashMap order, then the scriptMap's
        let loaded: Vec<&str> = java::hash_map_order(&all).iter().map(|i| all[*i]).collect();
        for i in java::hash_map_order(&loaded) {
            let name = loaded[i];
            let key = ("physicsShape".to_string(), name.to_string());
            let mut script = PhysicsShapeScript::load("");
            // a later body of the name loads over the earlier one
            if let Some(body) = module.bodies.get(&key).and_then(|b| b.last()) {
                script = PhysicsShapeScript::load(body);
            }
            out.push((format!("{}.{name}", module.name), script));
        }
    }
    out
}

/// What Bullet.initPhysicsMeshes tells the library
#[derive(Default)]
pub struct PhysicsMeshes {
    /// definePhysicsMesh: id, bCompoundShape, points
    pub shapes: Vec<(i32, bool, Vec<f32>)>,
    /// defineVehiclePhysicsMesh: the vehicle script, the shape's number, points
    pub vehicles: Vec<(String, i32, Vec<f32>)>,
    /// Bullet.physicsShapeNameToIndex
    pub names: HashMap<String, i32>,
    /// The meshes that could not be loaded
    pub errors: Vec<String>,
}

/// zombie.core.physics.Bullet.initPhysicsMeshes
pub fn init_physics_meshes(scripts: &ScriptManager, vehicles: &[VehicleScript]) -> PhysicsMeshes {
    let mut out = PhysicsMeshes::default();
    let Some(root) = scripts.game_root.as_deref() else {
        return out;
    };
    let all = all_physics_shapes(scripts);
    let mut count = 0;
    for (full_type, script) in &all {
        match load_meshes(root, script) {
            Ok(meshes) => {
                for mesh in &meshes {
                    let points = shape_points(script, mesh);
                    out.shapes.push((count, meshes.len() > 1, points));
                }
                out.names.insert(full_type.clone(), count);
                count += 1;
            }
            Err(e) => out.errors.push(format!("{full_type}: {e}")),
        }
    }
    for vehicle in vehicles {
        for (j, shape) in vehicle.physics_shapes.iter().enumerate() {
            if shape.r#type != 3 {
                continue;
            }
            let Some(name) = shape.physics_shape_script.as_deref() else {
                continue;
            };
            // ScriptManager.getPhysicsShape
            let full = if name.contains('.') {
                name.to_string()
            } else {
                format!("Base.{name}")
            };
            let Some((_, script)) = all.iter().find(|(n, _)| *n == full) else {
                continue;
            };
            let Ok(meshes) = load_meshes(root, script) else {
                continue;
            };
            for mesh in meshes.iter().filter(|m| !m.points.is_empty()) {
                let points = vehicle_shape_points(vehicle.get_model_scale(), script, mesh);
                out.vehicles
                    .push((vehicle.get_full_name(), 1 + j as i32, points));
            }
        }
    }
    out
}

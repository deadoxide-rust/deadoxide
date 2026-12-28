//! pz-dump physicsmeshes: the points of every physicsShape of the game's script, as Bullet.initPhysicsMeshes hands them
//! to the library (PhysicsMeshesProbe prints the original's).
use std::fmt::Write;
use std::path::Path;

use zomboid_engine::zombie::core::physics::physics_meshes::{
    load_meshes, shape_points, vehicle_shape_points, PhysicsShapeScript,
};

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("physicsmeshes") if a.len() == 3 => physicsmeshes(Path::new(&a[2])),
        _ => return None,
    })
}

fn physicsmeshes(root: &Path) -> Result<String, String> {
    let file = root.join("media/scripts/generated/models_isoobject_physicsShape.txt");
    let text = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
    let mut out = String::new();
    for (at, _) in text.match_indices("physicsShape ") {
        let end = text[at..].find('}').ok_or("unclosed script")?;
        let body = &text[at..=at + end];
        let name = body.split_whitespace().nth(1).ok_or("no name")?;
        let script = PhysicsShapeScript::load(body);
        for mesh in load_meshes(root, &script)? {
            for (what, points) in [
                ("mesh", shape_points(&script, &mesh)),
                ("vehicle", vehicle_shape_points(1.82, &script, &mesh)),
            ] {
                let _ = write!(out, "{name} {what}");
                for p in points {
                    let _ = write!(out, " {:x}", p.to_bits());
                }
                out.push('\n');
            }
        }
    }
    Ok(out)
}

//! zombie.scripting.objects.RagdollScript and PhysicsHitReactionScript: what `media/scripts/ragdolls` and
//! `media/scripts/generated/physics` give the physics library and the shots.
use std::io;

use crate::java::{hash_map_order, parse_float, parse_int};
use crate::native::bullet_bridge::BulletBridge;
use crate::zombie::scripting::script_parser::{self, Block, BlockElement};
use crate::zombie::zomboid_file_system::ZomboidFileSystem;

/// RagdollScript's four lists, each entry as `upload*` writes it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RagdollScript {
    pub body_dynamics: Vec<[f32; 8]>,
    pub constraints: Vec<[f32; 22]>,
    pub anchors: Vec<[f32; 5]>,
    pub body_part_info: Vec<[f32; 10]>,
}

/// The files that hold `ragdoll` blocks, in the order `ScriptManager` reads them (by name).
const FILES: [&str; 4] = [
    "media/scripts/ragdolls/ragdoll_anchors.txt",
    "media/scripts/ragdolls/ragdoll_bodydynamics.txt",
    "media/scripts/ragdolls/ragdoll_bodypartinfo.txt",
    "media/scripts/ragdolls/ragdoll_constraints.txt",
];
const HIT_REACTIONS: &str = "media/scripts/generated/physics/physics_hit_reactions.txt";

fn read(fs: &ZomboidFileSystem, path: &str) -> io::Result<String> {
    let bytes = crate::vfs::read(&fs.open_path(path))
        .map_err(|e| io::Error::new(e.kind(), format!("{path}: {e}")))?;
    String::from_utf8(bytes)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("{path}: {e}")))
}

/// The blocks of the given type in the file's modules, with their ids.
fn blocks(text: &str, kind: &str) -> Vec<(String, Block)> {
    let file = script_parser::parse(&script_parser::strip_comments(text));
    let modules = file.children.into_iter();
    modules
        .flat_map(|m| m.children)
        .filter(|b| b.r#type == kind)
        .map(|b| (b.id.clone().unwrap_or_default(), b))
        .collect()
}

/// `element.asValue().string.split("=")`: the key and the value, trimmed.
fn values(b: &Block) -> impl Iterator<Item = (&str, &str)> {
    b.elements.iter().filter_map(|e| match e {
        BlockElement::Value(v) => Some((
            crate::java::trim(v.get_key()),
            crate::java::trim(v.get_value()),
        )),
        BlockElement::Block(_) => None,
    })
}

fn number(v: &str) -> Result<f32, String> {
    parse_float(v).ok_or_else(|| format!("java.lang.NumberFormatException: {v:?}"))
}
fn integer(v: &str) -> Result<f32, String> {
    Ok(parse_int(v).ok_or_else(|| format!("java.lang.NumberFormatException: {v:?}"))? as f32)
}
fn flag(v: &str) -> f32 {
    f32::from(u8::from(v.eq_ignore_ascii_case("true")))
}
/// BaseScriptObject.LoadVector3
fn vector3(v: &str, to: &mut [f32]) -> Result<(), String> {
    let mut parts = v.split(' ');
    for t in to.iter_mut().take(3) {
        *t = number(parts.next().unwrap_or(""))?;
    }
    Ok(())
}

impl RagdollScript {
    /// The scripts of the installed game. ScriptBucket.LoadScripts: the blocks in the order of the bucket's `HashMap`.
    pub fn load(fs: &ZomboidFileSystem) -> io::Result<Self> {
        let mut all = Vec::new();
        for path in FILES {
            all.extend(blocks(&read(fs, path)?, "ragdoll"));
        }
        let names: Vec<&str> = all.iter().map(|b| b.0.as_str()).collect();
        let mut out = RagdollScript::default();
        for i in hash_map_order(&names) {
            out.load_block(&all[i].0, &all[i].1)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        }
        Ok(out)
    }

    /// RagdollScript.Load
    fn load_block(&mut self, id: &str, b: &Block) -> Result<(), String> {
        if id.contains("_constraint") {
            let mut p = [0.0; 22];
            for (k, v) in values(b) {
                match k {
                    "joint" => p[0] = integer(v)?,
                    "constraintType" => p[1] = integer(v)?,
                    "constraintPartA" => p[2] = integer(v)?,
                    "constraintPartB" => p[3] = integer(v)?,
                    "constraintAxisA" => vector3(v, &mut p[4..])?,
                    "constraintAxisB" => vector3(v, &mut p[7..])?,
                    "constraintPositionOffsetA" => vector3(v, &mut p[10..])?,
                    "constraintPositionOffsetB" => vector3(v, &mut p[13..])?,
                    "constraintLimit" => vector3(v, &mut p[16..])?,
                    "constraintLimitExtended" => vector3(v, &mut p[19..])?,
                    _ => {}
                }
            }
            self.constraints.push(p);
        } else if id.contains("_anchor") {
            let mut p = [0.0; 5];
            for (k, v) in values(b) {
                match k {
                    "bone" => p[0] = integer(v)?,
                    "bodyPart" => p[1] = integer(v)?,
                    "reverse" => p[2] = flag(v),
                    "original" => p[3] = flag(v),
                    "enabled" => p[4] = flag(v),
                    _ => {}
                }
            }
            self.anchors.push(p);
        } else if id.contains("_bodypartinfo") {
            let mut p = [0.0; 10];
            for (k, v) in values(b) {
                match k {
                    "part" => p[0] = integer(v)?,
                    "calculateLength" => p[1] = flag(v),
                    "radius" => p[2] = number(v)?,
                    "height" => p[3] = number(v)?,
                    "gap" => p[4] = number(v)?,
                    "shape" => p[5] = integer(v)?,
                    "mass" => p[6] = number(v)?,
                    "offset" => vector3(v, &mut p[7..])?,
                    _ => {}
                }
            }
            self.body_part_info.push(p);
        } else if id.contains("_bodydynamics") {
            let mut p = [0.0; 8];
            for (k, v) in values(b) {
                match k {
                    "part" => p[0] = integer(v)?,
                    "linearDamping" => p[1] = number(v)?,
                    "angularDamping" => p[2] = number(v)?,
                    "deactivationTime" => p[3] = number(v)?,
                    "linearSleepingThreshold" => p[4] = number(v)?,
                    "angularSleepingThreshold" => p[5] = number(v)?,
                    "friction" => p[6] = number(v)?,
                    "rollingFriction" => p[7] = number(v)?,
                    _ => {}
                }
            }
            self.body_dynamics.push(p);
        }
        Ok(())
    }

    /// RagdollScript.toBullet
    pub fn to_bullet(&self, b: &mut BulletBridge, live_update: bool) -> io::Result<()> {
        b.define_ragdoll_body_dynamics(self.body_dynamics.as_flattened(), live_update)?;
        b.define_ragdoll_constraints(self.constraints.as_flattened(), live_update)?;
        b.define_ragdoll_anchors(self.anchors.as_flattened(), live_update)?;
        b.define_ragdoll_body_part_info(self.body_part_info.as_flattened(), live_update)
    }
}

/// zombie.core.physics.PhysicsHitReaction: `id` is the ammo type's path (`bullets_9mm`) or the type of the thing that
/// blows up (`PipeBomb`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PhysicsHitReaction {
    pub id: String,
    pub impulse: [f32; 11],
    pub upward_impulse: [f32; 11],
}

/// PhysicsHitReactionScript.physicsHitReactionList
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PhysicsHitReactionScript(pub Vec<PhysicsHitReaction>);

impl PhysicsHitReactionScript {
    pub fn load(fs: &ZomboidFileSystem) -> io::Result<Self> {
        Self::parse(&read(fs, HIT_REACTIONS)?)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    /// PhysicsHitReactionScript.loadPhysicsHitReaction: the values go in the order they are written, whatever part
    /// their names say. (No id is there twice, so the order of the list does not matter.)
    fn parse(text: &str) -> Result<Self, String> {
        const OUTSIDE: &str = "java.lang.ArrayIndexOutOfBoundsException: PhysicsHitReaction";
        let mut list = Vec::new();
        for (id, b) in blocks(text, "physicsHitReaction") {
            let (mut forward, mut upward) = (0, 0);
            let mut r = PhysicsHitReaction {
                id,
                ..Default::default()
            };
            for (k, v) in values(&b) {
                if k.contains("impulse_") {
                    *r.impulse.get_mut(forward).ok_or(OUTSIDE)? = number(v)?;
                    forward += 1;
                } else if k.contains("upwardImpulse_") {
                    *r.upward_impulse.get_mut(upward).ok_or(OUTSIDE)? = number(v)?;
                    upward += 1;
                }
            }
            list.push(r);
        }
        Ok(PhysicsHitReactionScript(list))
    }

    /// PhysicsHitReactionScript.getImpulse and getUpwardImpulse; `id` with or without its module.
    pub fn get_impulses(&self, part: usize, id: &str) -> (f32, f32) {
        let id = id.rsplit(['.', ':']).next().unwrap_or(id);
        let found = self.0.iter().find(|r| r.id == id);
        found.map_or((80.0, 40.0), |r| (r.impulse[part], r.upward_impulse[part]))
    }
}

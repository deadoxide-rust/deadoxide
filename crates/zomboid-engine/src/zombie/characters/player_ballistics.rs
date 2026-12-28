//! Ragdoll collision geometry for the local game's animated human targets.
//! Native reference: PZBulletNoOpenGL64.so, PZBallisticsTarget/RagdollBuilder/
//! Ragdoll. The client asks the game's own library (`core/physics/ballistics.rs`)
//! while it answers; this direct body-shape intersection is what it falls back
//! to without it: no adjusting target AABB, spread, terrain/vehicle ray world,
//! aim assistance or damage calculation.
use crate::zombie::{
    core::skinnedmodel::{
        animation::{animation_clips::AnimationClips, pose::SkeletonPose},
        model::skinning_data::SkinningData,
    },
    zomboid_file_system::ZomboidFileSystem,
};

type Vec3 = [f64; 3];
type Quat = [f64; 4];

/// BallisticsTarget.update and BallisticsController.update: native Bullet
/// coordinates are (iso x, iso z * 2.44949F, iso y).
pub const HEIGHT_SCALE: f32 = 2.44949;
fn iso_to_native(p: [f32; 3]) -> Vec3 {
    [p[0] as f64, (p[2] * HEIGHT_SCALE) as f64, p[1] as f64]
}
pub fn native_to_iso(p: Vec3) -> [f32; 3] {
    [
        p[0] as f32,
        p[2] as f32,
        (p[1] / HEIGHT_SCALE as f64) as f32,
    ]
}

fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn mul(a: Vec3, b: f64) -> Vec3 {
    [a[0] * b, a[1] * b, a[2] * b]
}
fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn unit(a: Vec3) -> Option<Vec3> {
    let l = dot(a, a).sqrt();
    (l.is_finite() && l > 0.0).then(|| mul(a, 1.0 / l))
}
fn finite(a: Vec3) -> bool {
    a.iter().all(|x| x.is_finite())
}
const IDENTITY: Quat = [0.0, 0.0, 0.0, 1.0];
fn quat_unit(q: Quat) -> Option<Quat> {
    let len = q.iter().map(|x| x * x).sum::<f64>().sqrt();
    (len.is_finite() && len > 0.0).then(|| q.map(|x| x / len))
}
fn quat_mul(a: Quat, b: Quat) -> Quat {
    let av = [a[0], a[1], a[2]];
    let bv = [b[0], b[1], b[2]];
    let v = add(add(mul(av, b[3]), mul(bv, a[3])), cross(av, bv));
    [v[0], v[1], v[2], a[3] * b[3] - dot(av, bv)]
}
fn quat_inverse(q: Quat) -> Quat {
    [-q[0], -q[1], -q[2], q[3]]
}
fn rotate(q: Quat, p: Vec3) -> Vec3 {
    let v = [q[0], q[1], q[2]];
    let t = mul(cross(v, p), 2.0);
    add(add(p, mul(t, q[3])), cross(v, t))
}
fn axis_angle(axis: Vec3, radians: f32) -> Quat {
    let (s, c) = ((radians as f64) * 0.5).sin_cos();
    [axis[0] * s, axis[1] * s, axis[2] * s, c]
}
/// Bullet shortestArcQuat from the fixed Y-up vector. Ragdoll's non-original
/// anchor path explicitly uses the direction from its bone to the body center,
/// negated for reverse anchors.
fn up_to(direction: Vec3) -> Quat {
    let Some(to) = unit(direction) else {
        return IDENTITY;
    };
    let d = to[1];
    // btPlaneSpace1 for up=(0,1,0) yields (-1,0,0).
    if d < -1.0 + f64::EPSILON {
        return [-1.0, 0.0, 0.0, 0.0];
    }
    let s = (2.0 * (1.0 + d)).sqrt();
    quat_unit([to[2] / s, 0.0, -to[0] / s, s * 0.5]).unwrap_or(IDENTITY)
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Transform {
    origin: Vec3,
    rotation: Quat,
}
impl Transform {
    const ID: Self = Self {
        origin: [0.0; 3],
        rotation: IDENTITY,
    };
    fn apply(self, p: Vec3) -> Vec3 {
        add(self.origin, rotate(self.rotation, p))
    }
    fn inverse_apply(self, p: Vec3) -> Vec3 {
        rotate(quat_inverse(self.rotation), sub(p, self.origin))
    }
    fn compose(self, child: Self) -> Self {
        Self {
            origin: self.apply(child.origin),
            rotation: quat_mul(self.rotation, child.rotation),
        }
    }
    fn inverse(self) -> Self {
        let rotation = quat_inverse(self.rotation);
        Self {
            origin: rotate(rotation, mul(self.origin, -1.0)),
            rotation,
        }
    }
}

/// zombie.core.physics.RagdollBodyPart ordinals, also the native array indexes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum BodyPart {
    Pelvis = 0,
    Spine = 1,
    Head = 2,
    LeftUpperLeg = 3,
    LeftLowerLeg = 4,
    RightUpperLeg = 5,
    RightLowerLeg = 6,
    LeftUpperArm = 7,
    LeftLowerArm = 8,
    RightUpperArm = 9,
    RightLowerArm = 10,
}
impl BodyPart {
    pub const ALL: [Self; 11] = [
        Self::Pelvis,
        Self::Spine,
        Self::Head,
        Self::LeftUpperLeg,
        Self::LeftLowerLeg,
        Self::RightUpperLeg,
        Self::RightLowerLeg,
        Self::LeftUpperArm,
        Self::LeftLowerArm,
        Self::RightUpperArm,
        Self::RightLowerArm,
    ];
    pub fn ordinal(self) -> usize {
        self as usize
    }
    /// PZBallistics::getBodyPartTargetPriority (native 0x69a70).
    pub fn camera_priority(self) -> u8 {
        match self {
            Self::Head => 0,
            Self::Spine => 1,
            Self::Pelvis => 2,
            _ => 3,
        }
    }
}

/// SkeletonBone.java enum numbering, not imported mesh bone indices.
pub(crate) const BONE_NAMES: [&str; 35] = [
    "Dummy01",
    "Bip01",
    "Bip01_Pelvis",
    "Bip01_Spine",
    "Bip01_Spine1",
    "Bip01_Neck",
    "Bip01_Head",
    "Bip01_L_Clavicle",
    "Bip01_L_UpperArm",
    "Bip01_L_Forearm",
    "Bip01_L_Hand",
    "Bip01_L_Finger0",
    "Bip01_L_Finger1",
    "Bip01_R_Clavicle",
    "Bip01_R_UpperArm",
    "Bip01_R_Forearm",
    "Bip01_R_Hand",
    "Bip01_R_Finger0",
    "Bip01_R_Finger1",
    "Bip01_BackPack",
    "Bip01_L_Thigh",
    "Bip01_L_Calf",
    "Bip01_L_Foot",
    "Bip01_L_Toe0",
    "Bip01_R_Thigh",
    "Bip01_R_Calf",
    "Bip01_R_Foot",
    "Bip01_R_Toe0",
    "Bip01_DressFront",
    "Bip01_DressFront02",
    "Bip01_DressBack",
    "Bip01_DressBack02",
    "Bip01_Prop1",
    "Bip01_Prop2",
    "Translation_Data",
];
// RagdollBuilder::createBonePairs: native rodata 0x129d28..0x129d78.
const BONE_PAIRS: [[usize; 2]; 11] = [
    [4, 5],
    [5, 6],
    [5, 6],
    [20, 21],
    [21, 22],
    [24, 25],
    [25, 26],
    [8, 9],
    [9, 10],
    [14, 15],
    [15, 16],
];
// Ragdoll::rigidBodyToBone exported data at 0x14ea00.
const RIGID_BODY_TO_BONE: [usize; 11] = [2, 4, 6, 20, 21, 24, 25, 8, 9, 14, 15];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BodyShape {
    /// btCapsuleShape(radius,height), cylinder height excludes the spherical caps.
    Capsule {
        radius: f64,
        cylinder_height: f64,
    },
    /// btBoxShape(btVector3(radius,radius,radius)); height is unused.
    Box {
        half_extent: f64,
    },
    Sphere {
        radius: f64,
    },
}
#[derive(Debug, Clone, Copy)]
struct PartInfo {
    calculate_length: bool,
    radius: f64,
    height: f64,
    gap: f64,
    shape: u8,
    offset: Vec3,
}
#[derive(Debug, Clone, Copy)]
struct Anchor {
    bone: usize,
    reverse: bool,
    original: bool,
}
#[derive(Debug, Clone, Copy)]
struct PartGeometry {
    shape: BodyShape,
    offset: Vec3,
    anchor: Transform,
    bone: usize,
}

fn read_game(fs: &ZomboidFileSystem, path: &str) -> Result<String, String> {
    let bytes = crate::vfs::read(&fs.open_path(path)).map_err(|e| format!("{path}: {e}"))?;
    String::from_utf8(bytes).map_err(|e| format!("{path}: {e}"))
}
fn script_blocks(text: &str) -> Result<Vec<std::collections::HashMap<&str, &str>>, String> {
    let mut blocks = Vec::new();
    let mut body = None;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with("ragdoll ") {
            if body.is_some() {
                return Err("nested ragdoll script".into());
            }
            body = Some(std::collections::HashMap::new());
        } else if line == "}" {
            if let Some(b) = body.take() {
                blocks.push(b);
            }
        } else if let Some(b) = body.as_mut() {
            if let Some((key, val)) = line.split_once('=') {
                if b.insert(key.trim(), val.trim().trim_end_matches(',').trim())
                    .is_some()
                {
                    return Err(format!("duplicate ragdoll field {key}"));
                }
            }
        }
    }
    if body.is_some() {
        return Err("unfinished ragdoll script block".into());
    }
    Ok(blocks)
}
type Block<'a> = std::collections::HashMap<&'a str, &'a str>;
fn field<'a>(b: &Block<'a>, key: &str) -> Result<&'a str, String> {
    b.get(key)
        .copied()
        .ok_or_else(|| format!("missing ragdoll field {key}"))
}
fn int(b: &Block<'_>, key: &str) -> Result<usize, String> {
    field(b, key)?
        .parse()
        .map_err(|_| format!("invalid ragdoll integer {key}"))
}
fn flag(b: &Block<'_>, key: &str) -> Result<bool, String> {
    field(b, key)?
        .parse()
        .map_err(|_| format!("invalid ragdoll bool {key}"))
}
fn float(b: &Block<'_>, key: &str) -> Result<f64, String> {
    let v = field(b, key)?
        .parse::<f32>()
        .map_err(|_| format!("invalid ragdoll float {key}"))?;
    if !v.is_finite() {
        return Err(format!("nonfinite ragdoll float {key}"));
    }
    Ok(v as f64)
}
fn parse_parts(text: &str) -> Result<[PartInfo; 11], String> {
    let mut parts = [None; 11];
    for b in script_blocks(text)? {
        let part = int(&b, "part")?;
        let slot = parts.get_mut(part).ok_or("ragdoll part out of range")?;
        let shape = u8::try_from(int(&b, "shape")?).map_err(|_| "invalid ragdoll shape")?;
        let radius = float(&b, "radius")?;
        let height = float(&b, "height")?;
        let gap = float(&b, "gap")?;
        let offset = field(&b, "offset")?
            .split_whitespace()
            .map(|s| s.parse::<f32>())
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| "invalid ragdoll offset")?;
        if slot.is_some()
            || radius <= 0.0
            || height < 0.0
            || gap < 0.0
            || shape > 2
            || offset.len() != 3
            || offset.iter().any(|v| !v.is_finite())
        {
            return Err(format!("invalid/duplicate ragdoll part {part}"));
        }
        *slot = Some(PartInfo {
            calculate_length: flag(&b, "calculateLength")?,
            radius,
            height,
            gap,
            shape,
            offset: [offset[0] as f64, offset[1] as f64, offset[2] as f64],
        });
    }
    let parts = parts
        .into_iter()
        .collect::<Option<Vec<_>>>()
        .ok_or("missing ragdoll body part")?;
    parts
        .try_into()
        .map_err(|_| "invalid ragdoll body part count".into())
}
fn parse_anchors(text: &str) -> Result<[Option<Anchor>; 11], String> {
    let mut anchors = [None; 11];
    for b in script_blocks(text)? {
        let bone = int(&b, "bone")?;
        let part = int(&b, "bodyPart")?;
        if bone >= BONE_NAMES.len() || part >= 11 {
            return Err("ragdoll anchor index out of range".into());
        }
        if !flag(&b, "enabled")? {
            continue;
        }
        if anchors[part].is_some() || RIGID_BODY_TO_BONE[part] != bone {
            return Err(format!(
                "unsupported multiple or non-native body anchor {part}"
            ));
        }
        anchors[part] = Some(Anchor {
            bone,
            reverse: flag(&b, "reverse")?,
            original: flag(&b, "original")?,
        });
    }
    Ok(anchors)
}

/// RagdollBuilder.initializeRagdollPose and BallisticsTarget.getBoneTransforms
/// send local translation as -position * 1.5F and local rotation unchanged.
fn java_local(position: [f32; 3], q: [f32; 4]) -> Result<Transform, String> {
    let origin = position.map(|x| (-x * 1.5) as f64);
    let rotation = quat_unit(q.map(f64::from)).ok_or("invalid ragdoll bone quaternion")?;
    if !finite(origin) {
        return Err("nonfinite ragdoll bone position".into());
    }
    Ok(Transform { origin, rotation })
}
fn build_absolute(
    local: &[Transform; 35],
    parents: &[Option<usize>; 35],
    root: Transform,
) -> Result<[Transform; 35], String> {
    let mut absolute = [Transform::ID; 35];
    absolute[0] = root; // native updateSkeletonBoneTransforms replaces index 0 with setAxis
    let mut ready = [false; 35];
    ready[0] = true;
    for _ in 1..35 {
        for i in 1..35 {
            if ready[i] {
                continue;
            }
            if let Some(p) = parents[i] {
                if ready[p] {
                    absolute[i] = absolute[p].compose(local[i]);
                    ready[i] = true;
                }
            } else {
                // Optional SkeletonBone absent from Human: Java writes identity.
                absolute[i] = local[i];
                ready[i] = true;
            }
        }
    }
    if ready.iter().any(|r| !*r) {
        return Err("cyclic native ragdoll skeleton hierarchy".into());
    }
    Ok(absolute)
}
/// One optional skinning-bone index per ballistics bone.
type BoneSlots = [Option<usize>; 35];

fn skeleton_indices(skin: &SkinningData) -> Result<(BoneSlots, BoneSlots), String> {
    let mut indices = [None; 35];
    let mut parents = [None; 35];
    for (i, name) in BONE_NAMES.iter().enumerate() {
        if let Some(&id) = skin.bone_indices.get(name) {
            let id = usize::try_from(id).map_err(|_| "negative Human bone index")?;
            if id >= skin.num_bones() {
                return Err(format!("invalid Human bone {name}"));
            }
            indices[i] = Some(id);
        }
    }
    for (i, id) in indices.iter().enumerate() {
        if let Some(id) = id {
            let parent = skin.skeleton_hierarchy[*id];
            if parent >= 0 {
                parents[i] = Some(
                    indices
                        .iter()
                        .position(|v| *v == Some(parent as usize))
                        .ok_or_else(|| format!("unmapped parent of {}", BONE_NAMES[i]))?,
                );
            }
        }
    }
    if indices[0].is_none() || parents[0].is_some() {
        return Err("unexpected native Human root".into());
    }
    for id in BONE_PAIRS
        .iter()
        .flatten()
        .copied()
        .chain(RIGID_BODY_TO_BONE)
    {
        if indices[id].is_none() {
            return Err(format!("missing ragdoll bone {}", BONE_NAMES[id]));
        }
        let mut p = id;
        let mut steps = 0;
        while p != 0 {
            p = parents[p]
                .ok_or_else(|| format!("disconnected ragdoll bone {}", BONE_NAMES[id]))?;
            steps += 1;
            if steps >= 35 {
                return Err("cyclic Human skeleton".into());
            }
        }
    }
    Ok((indices, parents))
}

/// Native RagdollBuilder::createBodyPartShape plus reference-pose anchoring.
#[derive(Debug, Clone)]
pub struct BallisticsGeometry {
    indices: [Option<usize>; 35],
    parents: [Option<usize>; 35],
    bone_count: usize,
    parts: [PartGeometry; 11],
}
impl BallisticsGeometry {
    /// Reads the actual installed ragdoll scripts and Bob_TPose. The
    /// AnimationClips library must use the same Human skeleton as the target pose.
    pub fn load(fs: &ZomboidFileSystem, clips: &AnimationClips) -> Result<Self, String> {
        let skin = clips
            .skinning_data()
            .ok_or("ballistics requires Human keyframes")?;
        let (indices, parents) = skeleton_indices(skin)?;
        let info = parse_parts(&read_game(
            fs,
            "media/scripts/ragdolls/ragdoll_bodypartinfo.txt",
        )?)?;
        let anchors = parse_anchors(&read_game(
            fs,
            "media/scripts/ragdolls/ragdoll_anchors.txt",
        )?)?;
        let tpose = clips.get_full_required("Bob_TPose")?;
        let mut local = [Transform::ID; 35];
        for (i, index) in indices.iter().enumerate() {
            if let Some(index) = index {
                // RagdollBuilder.getBoneTransforms takes keyframes[1].
                let frames = tpose.get_bone_frames_at(*index);
                let f = frames.get(1).ok_or_else(|| {
                    format!("Bob_TPose missing second keyframe for {}", BONE_NAMES[i])
                })?;
                let p = f.position.ok_or("T-pose frame without position")?;
                let q = f.rotation.ok_or("T-pose frame without rotation")?;
                local[i] = java_local([p.x, p.y, p.z], [q.x, q.y, q.z, q.w])?;
            }
        }
        // RagdollController.getRagdollLocalRotation (Y -pi then Z -pi/2).
        let pi = std::f32::consts::PI;
        let root = Transform {
            origin: [0.0; 3],
            rotation: quat_mul(
                axis_angle([0.0, 1.0, 0.0], -pi),
                axis_angle([0.0, 0.0, 1.0], -pi * 0.5),
            ),
        };
        let reference = build_absolute(&local, &parents, root)?;
        let mut parts = [PartGeometry {
            shape: BodyShape::Sphere { radius: 0.0 },
            offset: [0.0; 3],
            anchor: Transform::ID,
            bone: 0,
        }; 11];
        for i in 0..11 {
            let p = info[i];
            let pair = BONE_PAIRS[i];
            let a = reference[pair[0]].origin;
            let b = reference[pair[1]].origin;
            let delta = sub(a, b);
            let height = if p.calculate_length {
                dot(delta, delta).sqrt() - p.gap
            } else {
                p.height
            };
            let shape = match p.shape {
                0 if height >= 0.0 => BodyShape::Capsule {
                    radius: p.radius,
                    cylinder_height: height,
                },
                1 => BodyShape::Box {
                    half_extent: p.radius,
                },
                2 => BodyShape::Sphere { radius: p.radius },
                _ => return Err(format!("invalid native capsule length for part {i}")),
            };
            let bone = RIGID_BODY_TO_BONE[i];
            let anchor = if let Some(anchor) = anchors[i] {
                if anchor.original {
                    return Err("original=true ragdoll anchor not ported".into());
                }
                let bone_pose = reference[anchor.bone];
                // Ragdoll::updateBodyPart places the reference rigid body at
                // the bone-pair midpoint. Ragdoll::anchorBoneToBodyPart's
                // non-original branch then averages that origin with the
                // anchor bone origin; its orientation is shortest arc from
                // Y-up to body-minus-bone (or negated for reverse).
                let body_center = mul(add(a, b), 0.5);
                let direction = sub(body_center, bone_pose.origin);
                let anchored = Transform {
                    origin: mul(add(body_center, bone_pose.origin), 0.5),
                    rotation: up_to(if anchor.reverse {
                        mul(direction, -1.0)
                    } else {
                        direction
                    }),
                };
                bone_pose.inverse().compose(anchored)
            } else {
                // Ragdoll::loadAnchors initializes bone-to-body transforms to
                // identity. The disabled Head anchor leaves this untouched.
                Transform::ID
            };
            parts[i] = PartGeometry {
                shape,
                offset: p.offset,
                anchor,
                bone,
            };
        }
        Ok(Self {
            indices,
            parents,
            bone_count: skin.num_bones(),
            parts,
        })
    }

    /// BallisticsTarget.updateSkeleton: evaluate the current local animation
    /// transforms in the native axis frame. animation_angle is AnimationPlayer
    /// .getAngle(), NOT getRenderedAngle() (subtract pi/2 from the latter).
    pub fn target(
        &self,
        pose: &SkeletonPose,
        position: [f32; 3],
        animation_angle: f32,
    ) -> Result<BallisticTarget, String> {
        if pose.local_prs.len() != self.bone_count
            || !animation_angle.is_finite()
            || position.iter().any(|p| !p.is_finite())
        {
            return Err("invalid ballistics pose or position".into());
        }
        let mut local = [Transform::ID; 35];
        for (i, index) in self.indices.iter().enumerate() {
            if let Some(index) = index {
                let p = pose.local_prs[*index];
                local[i] = java_local(
                    [p.position.x, p.position.y, p.position.z],
                    [p.rotation.x, p.rotation.y, p.rotation.z, p.rotation.w],
                )?;
            }
        }
        let pi = std::f32::consts::PI;
        // PZBallisticsTarget::setAxis: qZ(third)*qY(second)*qX(first).
        let axis = quat_mul(
            axis_angle([0.0, 0.0, 1.0], pi),
            quat_mul(
                axis_angle([0.0, 1.0, 0.0], -pi * 0.5 + animation_angle),
                axis_angle([1.0, 0.0, 0.0], -pi * 0.5),
            ),
        );
        let absolute = build_absolute(
            &local,
            &self.parents,
            Transform {
                origin: iso_to_native(position),
                rotation: axis,
            },
        )?;
        Ok(self.target_from_absolute(&absolute))
    }

    fn target_from_absolute(&self, bones: &[Transform; 35]) -> BallisticTarget {
        let parts = std::array::from_fn(|i| {
            let p = self.parts[i];
            let body = bones[p.bone].compose(p.anchor);
            // createBodyPartShape wraps the primitive in a compound with
            // its script translation, in rigid body's local coordinates.
            let transform = body.compose(Transform {
                origin: p.offset,
                rotation: IDENTITY,
            });
            BodyCollider {
                part: BodyPart::ALL[i],
                shape: p.shape,
                transform,
            }
        });
        BallisticTarget { parts }
    }

    /// The native primitive shape at the specified body-part ordinal.
    pub fn shape(&self, part: BodyPart) -> BodyShape {
        self.parts[part.ordinal()].shape
    }
}

#[derive(Debug, Clone, Copy)]
pub struct BallisticRay {
    pub start: Vec3,
    pub end: Vec3,
}
impl BallisticRay {
    pub fn from_iso_segment(start: [f32; 3], end: [f32; 3]) -> Self {
        Self {
            start: iso_to_native(start),
            end: iso_to_native(end),
        }
    }
    pub fn from_native_segment(start: Vec3, end: Vec3) -> Self {
        Self { start, end }
    }

    /// BallisticsController.getMuzzlePositionAtCharacterPlane, followed by
    /// the Java coordinate conversion and PZBallistics::getTargets segment.
    /// Attachment position/direction must be obtained from the actual model.
    pub fn from_muzzle(
        attachment: [f32; 3],
        direction: [f32; 3],
        character: [f32; 3],
        range: f32,
    ) -> Result<Self, String> {
        if !range.is_finite() || range <= 0.0 {
            return Err("invalid ballistics range".into());
        }
        let a = attachment.map(f64::from);
        let c = character.map(f64::from);
        let d = unit(direction.map(f64::from)).ok_or("invalid muzzle direction")?;
        if !finite(a) || !finite(c) {
            return Err("invalid muzzle/character position".into());
        }
        let on_plane = sub(a, mul(d, dot(sub(a, c), d)));
        let start = iso_to_native(on_plane.map(|v| v as f32));
        let native_direction =
            unit(iso_to_native(direction)).ok_or("invalid native muzzle direction")?;
        Ok(Self {
            start,
            end: add(start, mul(native_direction, range as f64)),
        })
    }

    /// BallisticsController.initialize camera quaternion rotationYXZ(pi/4,
    /// -pi/6,0); PZBallistics::getCameraTargets casts +/-150 about the ground
    /// reticle position along camera -Z (rodata 0x128f98).
    /// This is only the ray, not native camera-target adjustment/selection.
    pub fn from_camera_reticle_iso(x: f32, y: f32) -> Self {
        let pi = std::f32::consts::PI;
        let q = quat_mul(
            axis_angle([0.0, 1.0, 0.0], pi * 0.25),
            axis_angle([1.0, 0.0, 0.0], -pi / 6.0),
        );
        let direction = rotate(q, [0.0, 0.0, -1.0]);
        let center = iso_to_native([x, y, 0.0]);
        Self {
            start: sub(center, mul(direction, 150.0)),
            end: add(center, mul(direction, 150.0)),
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BallisticHit {
    pub part: BodyPart,
    pub fraction: f64,
    pub position: Vec3,
}
impl BallisticHit {
    pub fn iso_position(self) -> [f32; 3] {
        native_to_iso(self.position)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct BodyCollider {
    pub part: BodyPart,
    pub shape: BodyShape,
    transform: Transform,
}
impl BodyCollider {
    pub fn center(&self) -> Vec3 {
        self.transform.origin
    }
    pub fn rotation(&self) -> Quat {
        self.transform.rotation
    }
    /// Ideal analytic intersection of the convex Bullet primitive and a
    /// finite ray segment. Bullet's GJK numerical tolerances and starting
    /// inside semantics have not been oracle-verified.
    pub fn intersect(&self, ray: BallisticRay) -> Option<BallisticHit> {
        if !finite(ray.start) || !finite(ray.end) {
            return None;
        }
        let p = self.transform.inverse_apply(ray.start);
        let d = sub(self.transform.inverse_apply(ray.end), p);
        if dot(d, d) == 0.0 {
            return None;
        }
        let t = match self.shape {
            BodyShape::Box { half_extent } => box_hit(p, d, half_extent),
            BodyShape::Sphere { radius } => sphere_hit(p, d, [0.0; 3], radius),
            BodyShape::Capsule {
                radius,
                cylinder_height,
            } => capsule_hit(p, d, radius, cylinder_height * 0.5),
        }?;
        Some(BallisticHit {
            part: self.part,
            fraction: t,
            position: add(ray.start, mul(sub(ray.end, ray.start), t)),
        })
    }
}

#[derive(Debug, Clone)]
pub struct BallisticTarget {
    parts: [BodyCollider; 11],
}
impl BallisticTarget {
    pub fn parts(&self) -> &[BodyCollider; 11] {
        &self.parts
    }
    /// Direct body-part ray intersections. Sorted by entry fraction, then
    /// stable native ordinal on ties. Does not include adjusting target AABB.
    pub fn raycast_all(&self, ray: BallisticRay) -> Vec<BallisticHit> {
        let mut hits: Vec<_> = self.parts.iter().filter_map(|p| p.intersect(ray)).collect();
        hits.sort_by(|a, b| a.fraction.total_cmp(&b.fraction).then(a.part.cmp(&b.part)));
        hits
    }
    /// Nearest actual shape intersection, no synthetic center/radius test.
    pub fn raycast(&self, ray: BallisticRay) -> Option<BallisticHit> {
        self.parts
            .iter()
            .filter_map(|p| p.intersect(ray))
            .min_by(|a, b| a.fraction.total_cmp(&b.fraction).then(a.part.cmp(&b.part)))
    }
}

fn box_hit(p: Vec3, d: Vec3, h: f64) -> Option<f64> {
    let mut lo = 0.0f64;
    let mut hi = 1.0f64;
    for i in 0..3 {
        if d[i] == 0.0 {
            if p[i].abs() > h {
                return None;
            }
        } else {
            let a = (-h - p[i]) / d[i];
            let b = (h - p[i]) / d[i];
            lo = lo.max(a.min(b));
            hi = hi.min(a.max(b));
            if lo > hi {
                return None;
            }
        }
    }
    Some(lo)
}
fn quadratic_roots(a: f64, b: f64, c: f64) -> Option<[f64; 2]> {
    if a <= 0.0 {
        return None;
    }
    let disc = b * b - a * c;
    if disc < 0.0 {
        return None;
    }
    let s = disc.sqrt();
    Some([(-b - s) / a, (-b + s) / a])
}
fn sphere_hit(p: Vec3, d: Vec3, center: Vec3, r: f64) -> Option<f64> {
    let p = sub(p, center);
    let c = dot(p, p) - r * r;
    if c <= 0.0 {
        return Some(0.0);
    }
    quadratic_roots(dot(d, d), dot(p, d), c)?
        .into_iter()
        .find(|t| (0.0..=1.0).contains(t))
}
fn capsule_hit(p: Vec3, d: Vec3, r: f64, h: f64) -> Option<f64> {
    let axis_y = p[1].clamp(-h, h);
    let radial = sub(p, [0.0, axis_y, 0.0]);
    if dot(radial, radial) <= r * r {
        return Some(0.0);
    }
    // Union of the finite Y-axis cylinder and its two endpoint spheres.
    // Full spheres are safe here: their inner halves are inside the cylinder.
    let cylinder = quadratic_roots(
        d[0] * d[0] + d[2] * d[2],
        p[0] * d[0] + p[2] * d[2],
        p[0] * p[0] + p[2] * p[2] - r * r,
    )
    .into_iter()
    .flatten()
    .find(|t| (0.0..=1.0).contains(t) && (p[1] + d[1] * t).abs() <= h);
    [
        cylinder,
        sphere_hit(p, d, [0.0, h, 0.0], r),
        sphere_hit(p, d, [0.0, -h, 0.0], r),
    ]
    .into_iter()
    .flatten()
    .min_by(f64::total_cmp)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finite_ray_intersects_actual_convex_primitives() {
        let capsule = BodyCollider {
            part: BodyPart::LeftUpperArm,
            shape: BodyShape::Capsule {
                radius: 0.055,
                cylinder_height: 0.3,
            },
            transform: Transform::ID,
        };
        let horizontal = BallisticRay::from_native_segment([-1.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        assert!((capsule.intersect(horizontal).unwrap().fraction - 0.4725).abs() < 1e-12);
        let cap = BallisticRay::from_native_segment([0.0, 1.0, 0.0], [0.0, 0.0, 0.0]);
        assert!((capsule.intersect(cap).unwrap().fraction - 0.795).abs() < 1e-12);
        assert!(capsule
            .intersect(BallisticRay::from_native_segment(
                [-1.0, 0.0, 0.056],
                [1.0, 0.0, 0.056]
            ))
            .is_none());
        assert!(capsule
            .intersect(BallisticRay::from_native_segment(
                [-1.0, 0.0, 0.0],
                [-0.1, 0.0, 0.0]
            ))
            .is_none());
        let cube = BodyCollider {
            part: BodyPart::Head,
            shape: BodyShape::Box { half_extent: 0.1 },
            transform: Transform {
                origin: [2.0, 0.0, 0.0],
                rotation: axis_angle([0.0, 1.0, 0.0], std::f32::consts::FRAC_PI_4),
            },
        };
        let hit = cube
            .intersect(BallisticRay::from_native_segment(
                [1.0, 0.0, 0.0],
                [3.0, 0.0, 0.0],
            ))
            .unwrap();
        assert!((hit.position[0] - (2.0 - 0.1 * 2.0f64.sqrt())).abs() < 1e-7);
        assert_eq!(hit.part, BodyPart::Head);
    }
    #[test]
    fn native_camera_and_muzzle_segments() {
        let ray = BallisticRay::from_camera_reticle_iso(8.0, 9.0);
        let d = sub(ray.end, ray.start);
        assert!((dot(d, d).sqrt() - 300.0).abs() < 1e-9);
        assert!(ray.start[1] > 0.0 && ray.end[1] < 0.0);
        assert!((ray.start[0] + ray.end[0] - 16.0).abs() < 1e-10);
        let shot =
            BallisticRay::from_muzzle([2.0, 3.0, 0.5], [1.0, 0.0, 0.0], [1.0, 3.0, 0.0], 5.0)
                .unwrap();
        assert_eq!(shot.start, iso_to_native([1.0, 3.0, 0.5]));
        assert_eq!(shot.end, iso_to_native([6.0, 3.0, 0.5]));
    }
    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_ragdoll_collision_assets() {
        let path = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&path)).unwrap();
        let (clips, _) = AnimationClips::load_with_keyframes(&fs, "Human").unwrap();
        let geometry = BallisticsGeometry::load(&fs, &clips).unwrap();
        assert_eq!(
            geometry.shape(BodyPart::Head),
            BodyShape::Box {
                half_extent: 0.1f32 as f64
            }
        );
        assert_eq!(
            geometry.shape(BodyPart::LeftLowerArm),
            BodyShape::Capsule {
                radius: 0.055f32 as f64,
                cylinder_height: 0.3f32 as f64
            }
        );
        let tpose = clips.get_full_required("Bob_TPose").unwrap();
        let skin = clips.skinning_data().unwrap();
        let mut local = vec![
            crate::zombie::core::skinnedmodel::animation::pose::BonePose::default();
            skin.num_bones()
        ];
        for index in geometry.indices.into_iter().flatten() {
            let f = tpose.bone_frame(index, 1);
            local[index].position = f.position.unwrap();
            local[index].rotation = f.rotation.unwrap();
        }
        let pose = SkeletonPose {
            local_prs: local,
            local_transforms: vec![],
            model_transforms: vec![],
            blend_weights: vec![],
        };
        let target = geometry.target(&pose, [10.0, 20.0, 1.0], 0.0).unwrap();
        for collider in target.parts() {
            let p = collider.center();
            assert!(finite(p), "{:?}", collider.part);
            let ray = BallisticRay::from_native_segment(
                add(p, [-1.0, 0.0, 0.0]),
                add(p, [1.0, 0.0, 0.0]),
            );
            assert!(collider.intersect(ray).is_some(), "{:?}", collider.part);
            let moved = geometry.target(&pose, [11.0, 22.0, 2.0], 0.0).unwrap();
            let offset = sub(moved.parts()[collider.part.ordinal()].center(), p);
            assert!((offset[0] - 1.0).abs() < 1e-6 && (offset[2] - 2.0).abs() < 1e-6);
            assert!((offset[1] - HEIGHT_SCALE as f64).abs() < 1e-6);
        }
        let head = target.parts()[BodyPart::Head.ordinal()].center();
        let pelvis = target.parts()[BodyPart::Pelvis.ordinal()].center();
        eprintln!(
            "native head={head:?} pelvis={pelvis:?} all={:?}",
            target.parts()
        );
        assert!(head[1] > pelvis[1], "native model must be upright");
        assert!(target
            .raycast(BallisticRay::from_native_segment(
                add(head, [-1.0, 0.0, 0.0]),
                add(head, [1.0, 0.0, 0.0])
            ))
            .is_some());
    }
}

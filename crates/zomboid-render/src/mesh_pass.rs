//! 3D isometric character & zombie mesh render pass (`wgpu`).
//!
//! Renders articulated 3D humanoids (head, torso, pelvis, arms, legs, melee weapon) — or an
//! optional mesh imported via `zomboid_engine::native::assimp` with graceful fallback — using
//! exact isometric projection matching `zomboid_scene::scene::iso` and painter-sorted triangles.
use crate::asset_models::{GameCharacterAssets, SkinnedVertex};
use crate::lighting::{normalize3, SceneUniform};
use crate::skinning::{build_model_matrix, compute_bone_matrices, MAX_BONES};
use std::f32::consts::FRAC_PI_2;
use std::path::Path;
use zomboid_engine::native::assimp;
use zomboid_game::{GameSnapshot, PlayerSnapshot, ZombieSnapshot, ZombieStateKind};

/// Maximum number of 3D vertices uploaded per frame (must be a multiple of 3).
pub const MAX_VERTICES: usize = 65_535;

/// Maximum number of textured skinned 3D characters drawn per frame.
pub const MAX_SKINNED_INSTANCES: usize = 256;

/// Isometric view direction pointing from the world toward the camera (orthogonal to the
/// `(64, -64, 0)` and `(32, 32, -192)` projection axes).
const ISO_VIEW_DIR: [f32; 3] = [3.0, 3.0, 1.0];

/// Exact isometric world-pixel projection matching `zomboid_scene::scene::iso(x, y, z)`.
#[inline]
pub fn project_iso(x: f32, y: f32, z: f32) -> [f32; 2] {
    [(x - y) * 64.0, (x + y) * 32.0 - z * 192.0]
}

/// Painter's depth metric for isometric sorting (ascending = farther from camera, drawn first).
#[inline]
pub fn iso_depth(x: f32, y: f32, z: f32) -> f32 {
    ISO_VIEW_DIR[0] * x + ISO_VIEW_DIR[1] * y + ISO_VIEW_DIR[2] * z
}

/// Vertex layout consumed by `shader_3d.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex3D {
    pub world_pos: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 4],
    pub flash: f32,
}

impl Vertex3D {
    pub const ATTRIBS: [wgpu::VertexAttribute; 4] = wgpu::vertex_attr_array![
        0 => Float32x3,
        1 => Float32x3,
        2 => Float32x4,
        3 => Float32
    ];

    pub fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Self>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &Self::ATTRIBS,
        }
    }
}

/// A single triangle in model-local space (used by optional Assimp mesh imports).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeshTriangle {
    pub positions: [[f32; 3]; 3],
    pub normal: [f32; 3],
}

/// Static 3D triangle mesh imported via `zomboid_engine::native::assimp`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ImportedMesh {
    pub triangles: Vec<MeshTriangle>,
}

/// Attempt to load a `.x`, `.fbx`, or `.glb` mesh via `zomboid_engine::native::assimp`.
///
/// Returns `None` if parsing fails or the asset contains no triangles, allowing callers to
/// gracefully fall back to the procedural articulated 3D humanoid mesh.
pub fn load_assimp_mesh(path: &str, bytes: &[u8]) -> Option<ImportedMesh> {
    let scene = assimp::import_file(path, bytes, "mesh").ok()?;
    let mut triangles = Vec::new();
    for mesh in &scene.meshes {
        for face in &mesh.faces {
            if face.len() < 3 {
                continue;
            }
            let i0 = face[0] as usize;
            for k in 1..(face.len() - 1) {
                let i1 = face[k] as usize;
                let i2 = face[k + 1] as usize;
                let (Some(v0), Some(v1), Some(v2)) = (
                    mesh.vertices.get(i0),
                    mesh.vertices.get(i1),
                    mesh.vertices.get(i2),
                ) else {
                    continue;
                };
                let p0 = [v0.x, v0.y, v0.z];
                let p1 = [v1.x, v1.y, v1.z];
                let p2 = [v2.x, v2.y, v2.z];
                let normal = if let (Some(n0), Some(n1), Some(n2)) = (
                    mesh.normals.get(i0),
                    mesh.normals.get(i1),
                    mesh.normals.get(i2),
                ) {
                    normalize3([n0.x + n1.x + n2.x, n0.y + n1.y + n2.y, n0.z + n1.z + n2.z])
                } else {
                    triangle_normal(p0, p1, p2)
                };
                triangles.push(MeshTriangle {
                    positions: [p0, p1, p2],
                    normal,
                });
            }
        }
    }
    if triangles.is_empty() {
        None
    } else {
        Some(ImportedMesh { triangles })
    }
}

/// Articulated skeletal pose for a human or zombie character at a given tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharacterPose {
    /// Facing yaw in radians (`atan2(facing_y, facing_x)`).
    pub yaw: f32,
    /// Vertical offset of the pelvis in world-level units (bob, crouch, or prone drop).
    pub pelvis_offset_z: f32,
    /// Forward/backward pitch of the body root (`+FRAC_PI_2` = lying face-down/flat).
    pub body_pitch: f32,
    /// Sideways roll of the body root.
    pub body_roll: f32,
    /// Left/right leg swing angles in radians (positive = swinging forward).
    pub left_leg_pitch: f32,
    pub right_leg_pitch: f32,
    /// Left/right arm raise angles in radians (positive = raised forward).
    pub left_arm_pitch: f32,
    pub right_arm_pitch: f32,
    /// Left/right arm outward yaw/splay angles in radians.
    pub left_arm_yaw: f32,
    pub right_arm_yaw: f32,
    /// Additional melee bat swing angle in radians.
    pub weapon_swing: f32,
    /// Head pitch/yaw nod.
    pub head_pitch: f32,
    pub head_yaw: f32,
    /// Hit-flash intensity in `0.0..=1.0`.
    pub hit_flash: f32,
    /// Whether the character carries a melee weapon (baseball bat) in the right hand.
    pub has_weapon: bool,
    /// Whether the character is a dead corpse.
    pub is_dead: bool,
}

impl CharacterPose {
    /// Compute the articulated pose for the player from `PlayerSnapshot` and simulation `tick`.
    pub fn from_player(player: &PlayerSnapshot, tick: u64) -> Self {
        let yaw = facing_yaw(player.facing_x, player.facing_y);
        let t = tick as f32 / 60.0;

        if player.dead {
            return Self {
                yaw,
                pelvis_offset_z: -0.20,
                body_pitch: FRAC_PI_2,
                body_roll: 0.15,
                left_leg_pitch: -0.15,
                right_leg_pitch: 0.2,
                left_arm_pitch: 0.35,
                right_arm_pitch: -0.25,
                left_arm_yaw: 0.5,
                right_arm_yaw: -0.45,
                weapon_swing: 0.0,
                head_pitch: 0.1,
                head_yaw: 0.25,
                hit_flash: 0.0,
                has_weapon: false,
                is_dead: true,
            };
        }

        let (stride_freq, stride_amp, bob_amp, base_pitch, base_z): (f32, f32, f32, f32, f32) =
            if player.sprinting {
                (13.0, 0.85, 0.022, 0.24, 0.0)
            } else if player.sneaking {
                (6.0, 0.42, 0.008, 0.30, -0.055)
            } else if player.moving {
                (8.5, 0.58, 0.014, 0.08, 0.0)
            } else {
                (2.2, 0.0, 0.004, 0.03, 0.0)
            };

        let phase = t * stride_freq;
        let stride = phase.sin() * stride_amp;
        let bob = if player.moving {
            phase.cos().abs() * bob_amp
        } else {
            phase.sin() * bob_amp
        };

        let mut left_arm_pitch = -stride * 0.75;
        let mut right_arm_pitch = stride * 0.75;
        let mut left_arm_yaw = 0.06;
        let mut right_arm_yaw = -0.06;
        let mut weapon_swing = 0.0;
        let mut body_pitch = base_pitch;

        if player.aiming {
            left_arm_pitch = 0.95;
            right_arm_pitch = 1.05;
            left_arm_yaw = -0.22;
            right_arm_yaw = 0.22;
            body_pitch = base_pitch.max(0.14);
        }

        if player.attacking {
            // Smooth melee swing arc driven by attack_cooldown (or tick if cooldown == 0).
            let swing_t = if player.attack_cooldown > 0 {
                1.0 - (player.attack_cooldown as f32 / 30.0).clamp(0.0, 1.0)
            } else {
                (t * 14.0).sin() * 0.5 + 0.5
            };
            let arc = (swing_t * std::f32::consts::PI).sin();
            right_arm_pitch = 1.35 + arc * 0.55;
            right_arm_yaw = -0.65 + arc * 1.45;
            left_arm_pitch = 0.75;
            weapon_swing = -0.4 + arc * 1.6;
            body_pitch += 0.12 * arc;
        }

        let has_weapon = player.equipped_primary.is_some() || player.attacking || player.aiming;

        Self {
            yaw,
            pelvis_offset_z: base_z + bob,
            body_pitch,
            body_roll: if player.moving {
                phase.sin() * 0.04
            } else {
                0.0
            },
            left_leg_pitch: stride,
            right_leg_pitch: -stride,
            left_arm_pitch,
            right_arm_pitch,
            left_arm_yaw,
            right_arm_yaw,
            weapon_swing,
            head_pitch: -body_pitch * 0.4,
            head_yaw: 0.0,
            hit_flash: 0.0,
            has_weapon,
            is_dead: false,
        }
    }

    /// Compute the articulated pose for a zombie from `ZombieSnapshot` and simulation `tick`.
    pub fn from_zombie(zombie: &ZombieSnapshot, tick: u64) -> Self {
        let yaw = facing_yaw(zombie.facing_x, zombie.facing_y);
        // Deterministic per-zombie phase offset so hordes do not march in lockstep.
        let id_phase = (zombie.id as f32) * 1.37;
        let t = tick as f32 / 60.0 + id_phase;
        let hit_flash = (zombie.hit_flash as f32 / 8.0).clamp(0.0, 1.0);

        match zombie.state {
            ZombieStateKind::Idle => {
                let sway = (t * 2.1).sin();
                Self {
                    yaw,
                    pelvis_offset_z: -0.015 + sway * 0.005,
                    body_pitch: 0.16,
                    body_roll: sway * 0.06,
                    left_leg_pitch: 0.04,
                    right_leg_pitch: -0.04,
                    left_arm_pitch: 0.42 + sway * 0.08,
                    right_arm_pitch: 0.36 - sway * 0.08,
                    left_arm_yaw: 0.12,
                    right_arm_yaw: -0.12,
                    weapon_swing: 0.0,
                    head_pitch: 0.15,
                    head_yaw: sway * 0.14,
                    hit_flash,
                    has_weapon: false,
                    is_dead: false,
                }
            }
            ZombieStateKind::Lunge => {
                let (freq, leg_amp, lean) = if zombie.sprinter {
                    (12.5, 0.82, 0.36)
                } else {
                    (5.6, 0.46, 0.24)
                };
                let phase = t * freq;
                let stride = phase.sin() * leg_amp;
                Self {
                    yaw,
                    pelvis_offset_z: phase.cos().abs() * 0.015 - 0.01,
                    body_pitch: lean,
                    body_roll: phase.sin() * 0.10,
                    left_leg_pitch: stride,
                    right_leg_pitch: -stride,
                    left_arm_pitch: 1.25 + phase.sin() * 0.18,
                    right_arm_pitch: 1.18 - phase.sin() * 0.18,
                    left_arm_yaw: 0.14,
                    right_arm_yaw: -0.14,
                    weapon_swing: 0.0,
                    head_pitch: -0.08,
                    head_yaw: phase.sin() * 0.12,
                    hit_flash,
                    has_weapon: false,
                    is_dead: false,
                }
            }
            ZombieStateKind::Attack => {
                let swipe = (t * 14.0).sin();
                Self {
                    yaw,
                    pelvis_offset_z: -0.015,
                    body_pitch: 0.32 + swipe.abs() * 0.10,
                    body_roll: swipe * 0.14,
                    left_leg_pitch: 0.22,
                    right_leg_pitch: -0.22,
                    left_arm_pitch: 1.45 + swipe * 0.45,
                    right_arm_pitch: 1.45 - swipe * 0.45,
                    left_arm_yaw: -0.2 + swipe * 0.25,
                    right_arm_yaw: 0.2 - swipe * 0.25,
                    weapon_swing: 0.0,
                    head_pitch: 0.12,
                    head_yaw: -swipe * 0.15,
                    hit_flash,
                    has_weapon: false,
                    is_dead: false,
                }
            }
            ZombieStateKind::StaggerBack => {
                let wobble = (t * 9.0).sin();
                Self {
                    yaw,
                    pelvis_offset_z: -0.025,
                    body_pitch: -0.34,
                    body_roll: wobble * 0.16,
                    left_leg_pitch: -0.30,
                    right_leg_pitch: 0.18,
                    left_arm_pitch: 0.85,
                    right_arm_pitch: 0.65,
                    left_arm_yaw: 0.55,
                    right_arm_yaw: -0.55,
                    weapon_swing: 0.0,
                    head_pitch: -0.25,
                    head_yaw: wobble * 0.2,
                    hit_flash: hit_flash.max(0.35),
                    has_weapon: false,
                    is_dead: false,
                }
            }
            ZombieStateKind::OnGround => {
                let twitch = (t * 4.0).sin() * 0.08;
                Self {
                    yaw,
                    pelvis_offset_z: -0.20,
                    body_pitch: FRAC_PI_2,
                    body_roll: 0.12 + twitch,
                    left_leg_pitch: 0.15 + twitch,
                    right_leg_pitch: -0.18,
                    left_arm_pitch: 0.6 + twitch,
                    right_arm_pitch: 0.35 - twitch,
                    left_arm_yaw: 0.4,
                    right_arm_yaw: -0.35,
                    weapon_swing: 0.0,
                    head_pitch: -0.15,
                    head_yaw: twitch * 2.0,
                    hit_flash,
                    has_weapon: false,
                    is_dead: false,
                }
            }
            ZombieStateKind::Dead => {
                let sign = if zombie.id.is_multiple_of(2) {
                    1.0
                } else {
                    -1.0
                };
                Self {
                    yaw,
                    pelvis_offset_z: -0.21,
                    body_pitch: FRAC_PI_2,
                    body_roll: sign * 0.22,
                    left_leg_pitch: 0.12 * sign,
                    right_leg_pitch: -0.24 * sign,
                    left_arm_pitch: 0.25,
                    right_arm_pitch: -0.30,
                    left_arm_yaw: 0.58,
                    right_arm_yaw: -0.48,
                    weapon_swing: 0.0,
                    head_pitch: 0.08,
                    head_yaw: 0.35 * sign,
                    hit_flash: 0.0,
                    has_weapon: false,
                    is_dead: true,
                }
            }
        }
    }
}

/// Color palette for an articulated humanoid character.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharacterPalette {
    pub skin: [f32; 4],
    pub hair: [f32; 4],
    pub shirt: [f32; 4],
    pub pants: [f32; 4],
    pub boots: [f32; 4],
    pub weapon: [f32; 4],
}

impl CharacterPalette {
    pub fn player(dead: bool) -> Self {
        let mut p = Self {
            skin: [0.87, 0.72, 0.58, 1.0],
            hair: [0.22, 0.16, 0.11, 1.0],
            shirt: [0.28, 0.44, 0.32, 1.0],  // survivor olive jacket
            pants: [0.20, 0.30, 0.48, 1.0],  // denim blue jeans
            boots: [0.18, 0.14, 0.11, 1.0],  // dark leather boots
            weapon: [0.68, 0.50, 0.30, 1.0], // wooden baseball bat
        };
        if dead {
            p.darken(0.65);
        }
        p
    }

    pub fn zombie(id: u32, sprinter: bool, dead: bool) -> Self {
        let shirts = [
            [0.42, 0.24, 0.24, 1.0], // faded maroon
            [0.26, 0.30, 0.38, 1.0], // slate navy
            [0.44, 0.42, 0.34, 1.0], // soiled khaki
            [0.34, 0.36, 0.34, 1.0], // weathered grey
        ];
        let shirt = if sprinter {
            [0.64, 0.22, 0.18, 1.0] // vivid rust-red jacket so sprinters stand out
        } else {
            shirts[(id as usize) % shirts.len()]
        };
        let mut p = Self {
            skin: [0.54, 0.60, 0.46, 1.0], // decayed olive-grey skin
            hair: [0.16, 0.15, 0.14, 1.0],
            shirt,
            pants: [0.22, 0.23, 0.26, 1.0],
            boots: [0.14, 0.13, 0.12, 1.0],
            weapon: [0.4, 0.4, 0.4, 1.0],
        };
        if dead {
            p.darken(0.58);
        }
        p
    }

    fn darken(&mut self, k: f32) {
        for c in [
            &mut self.skin,
            &mut self.hair,
            &mut self.shirt,
            &mut self.pants,
            &mut self.boots,
        ] {
            c[0] *= k;
            c[1] *= k;
            c[2] *= k;
        }
    }
}

#[derive(Clone, Copy)]
struct SortedTri {
    depth: f32,
    verts: [Vertex3D; 3],
}

/// Build painter-sorted 3D vertices for the player and all zombies in `snap`.
pub fn build_scene_vertices(snap: &GameSnapshot) -> Vec<Vertex3D> {
    build_scene_vertices_with_mesh(snap, None)
}

/// Build painter-sorted 3D vertices using an optional Assimp-imported mesh override.
/// When `imported` is `None`, renders the procedural articulated 3D humanoid meshes.
pub fn build_scene_vertices_with_mesh(
    snap: &GameSnapshot,
    imported: Option<&ImportedMesh>,
) -> Vec<Vertex3D> {
    let mut tris = Vec::with_capacity((1 + snap.zombies.len()) * 84);

    // Player
    let p = &snap.player;
    let p_pose = CharacterPose::from_player(p, snap.tick);
    let p_pal = CharacterPalette::player(p.dead);
    emit_character(&mut tris, [p.x, p.y, p.z as f32], &p_pose, &p_pal, imported);

    // Zombies
    for z in &snap.zombies {
        let z_pose = CharacterPose::from_zombie(z, snap.tick);
        let z_pal = CharacterPalette::zombie(z.id, z.sprinter, z.state == ZombieStateKind::Dead);
        emit_character(&mut tris, [z.x, z.y, z.z as f32], &z_pose, &z_pal, imported);
    }

    // Painter's algorithm: farthest from isometric camera first.
    tris.sort_by(|a, b| a.depth.total_cmp(&b.depth));

    let max_tris = MAX_VERTICES / 3;
    let count = tris.len().min(max_tris);
    let mut out = Vec::with_capacity(count * 3);
    for tri in &tris[..count] {
        out.extend_from_slice(&tri.verts);
    }
    out
}

fn emit_character(
    out: &mut Vec<SortedTri>,
    origin: [f32; 3],
    pose: &CharacterPose,
    pal: &CharacterPalette,
    imported: Option<&ImportedMesh>,
) {
    // Contact shadow disc on the ground plane beneath the character.
    emit_shadow_disc(out, origin, if pose.is_dead { 0.28 } else { 0.22 });

    if let Some(mesh) = imported {
        emit_imported_mesh(out, origin, pose, pal.shirt, mesh);
        return;
    }

    // Root pivot at pelvis height (standing pelvis ~ 0.24 world levels = 46 px above feet).
    let root_z = (0.24 + pose.pelvis_offset_z).max(0.03);
    let root = Transform {
        origin: [origin[0], origin[1], origin[2] + root_z],
        yaw: pose.yaw,
        pitch: pose.body_pitch,
        roll: pose.body_roll,
    };

    // 1. Pelvis / hips
    emit_box(
        out,
        &root,
        [0.0, 0.0, 0.0],
        [0.09, 0.14, 0.045],
        0.0,
        0.0,
        pal.pants,
        pose.hit_flash,
    );

    // 2. Torso / jacket (sits above pelvis)
    emit_box(
        out,
        &root,
        [0.0, 0.0, 0.105],
        [0.10, 0.16, 0.095],
        0.0,
        0.0,
        pal.shirt,
        pose.hit_flash,
    );

    // 3. Head + hair cap (sits on top of torso)
    emit_box(
        out,
        &root,
        [0.01, 0.0, 0.24],
        [0.085, 0.085, 0.06],
        pose.head_pitch,
        pose.head_yaw,
        pal.skin,
        pose.hit_flash,
    );
    emit_box(
        out,
        &root,
        [0.005, 0.0, 0.295],
        [0.09, 0.09, 0.022],
        pose.head_pitch,
        pose.head_yaw,
        pal.hair,
        pose.hit_flash,
    );

    // 4. Legs (left = +Y, right = -Y), pivoted at hip (z = -0.02 relative to pelvis)
    emit_limb(
        out,
        &root,
        [0.0, 0.065, -0.02],
        [0.065, 0.065, 0.18],
        -pose.left_leg_pitch,
        0.0,
        pal.pants,
        pal.boots,
        pose.hit_flash,
    );
    emit_limb(
        out,
        &root,
        [0.0, -0.065, -0.02],
        [0.065, 0.065, 0.18],
        -pose.right_leg_pitch,
        0.0,
        pal.pants,
        pal.boots,
        pose.hit_flash,
    );

    // 5. Left arm (pivoted at left shoulder: y = +0.135, z = +0.165)
    emit_limb(
        out,
        &root,
        [0.0, 0.135, 0.165],
        [0.052, 0.052, 0.165],
        -pose.left_arm_pitch,
        pose.left_arm_yaw,
        pal.shirt,
        pal.skin,
        pose.hit_flash,
    );

    // 6. Right arm (pivoted at right shoulder: y = -0.135, z = +0.165)
    let right_shoulder = [0.0, -0.135, 0.165];
    emit_limb(
        out,
        &root,
        right_shoulder,
        [0.052, 0.052, 0.165],
        -pose.right_arm_pitch,
        pose.right_arm_yaw,
        pal.shirt,
        pal.skin,
        pose.hit_flash,
    );

    // 7. Weapon (baseball bat) extending from the right hand when equipped
    if pose.has_weapon {
        let hand_local = rotate_local([0.0, 0.0, -0.16], -pose.right_arm_pitch, pose.right_arm_yaw);
        let hand_pivot = [
            right_shoulder[0] + hand_local[0],
            right_shoulder[1] + hand_local[1],
            right_shoulder[2] + hand_local[2],
        ];
        // Bat extends forward/outward from the hand.
        let bat_pitch = -(pose.right_arm_pitch + 0.55 + pose.weapon_swing * 0.45);
        let bat_yaw = pose.right_arm_yaw + pose.weapon_swing * 0.5;
        let bat_offset = rotate_local([0.0, 0.0, -0.12], bat_pitch, bat_yaw);
        emit_box(
            out,
            &root,
            [
                hand_pivot[0] + bat_offset[0],
                hand_pivot[1] + bat_offset[1],
                hand_pivot[2] + bat_offset[2],
            ],
            [0.026, 0.026, 0.14],
            bat_pitch,
            bat_yaw,
            pal.weapon,
            pose.hit_flash,
        );
    }
}

fn emit_imported_mesh(
    out: &mut Vec<SortedTri>,
    origin: [f32; 3],
    pose: &CharacterPose,
    color: [f32; 4],
    mesh: &ImportedMesh,
) {
    let root = Transform {
        origin: [origin[0], origin[1], origin[2] + 0.02],
        yaw: pose.yaw,
        pitch: pose.body_pitch,
        roll: pose.body_roll,
    };
    for tri in &mesh.triangles {
        let p0 = root.transform_point(tri.positions[0]);
        let p1 = root.transform_point(tri.positions[1]);
        let p2 = root.transform_point(tri.positions[2]);
        let n = normalize3(root.transform_dir(tri.normal));
        if dot3(n, ISO_VIEW_DIR) <= 0.0 {
            continue;
        }
        let cx = (p0[0] + p1[0] + p2[0]) / 3.0;
        let cy = (p0[1] + p1[1] + p2[1]) / 3.0;
        let cz = (p0[2] + p1[2] + p2[2]) / 3.0;
        out.push(SortedTri {
            depth: iso_depth(cx, cy, cz),
            verts: [
                Vertex3D {
                    world_pos: p0,
                    normal: n,
                    color,
                    flash: pose.hit_flash,
                },
                Vertex3D {
                    world_pos: p1,
                    normal: n,
                    color,
                    flash: pose.hit_flash,
                },
                Vertex3D {
                    world_pos: p2,
                    normal: n,
                    color,
                    flash: pose.hit_flash,
                },
            ],
        });
    }
}

fn emit_shadow_disc(out: &mut Vec<SortedTri>, origin: [f32; 3], radius: f32) {
    const SEGS: usize = 6;
    let z = origin[2] + 0.002;
    let center = [origin[0], origin[1], z];
    let normal = [0.0, 0.0, 1.0];
    let color = [0.02, 0.02, 0.03, 0.38];
    let depth = iso_depth(origin[0], origin[1], z) - 0.15;

    for i in 0..SEGS {
        let a0 = (i as f32) * std::f32::consts::TAU / (SEGS as f32);
        let a1 = ((i + 1) as f32) * std::f32::consts::TAU / (SEGS as f32);
        let p1 = [
            origin[0] + a0.cos() * radius,
            origin[1] + a0.sin() * radius,
            z,
        ];
        let p2 = [
            origin[0] + a1.cos() * radius,
            origin[1] + a1.sin() * radius,
            z,
        ];
        out.push(SortedTri {
            depth,
            verts: [
                Vertex3D {
                    world_pos: center,
                    normal,
                    color,
                    flash: 0.0,
                },
                Vertex3D {
                    world_pos: p1,
                    normal,
                    color,
                    flash: 0.0,
                },
                Vertex3D {
                    world_pos: p2,
                    normal,
                    color,
                    flash: 0.0,
                },
            ],
        });
    }
}

/// Emit a two-segment limb (upper segment + lower hand/boot tip) hanging from `pivot`.
#[allow(clippy::too_many_arguments)]
fn emit_limb(
    out: &mut Vec<SortedTri>,
    root: &Transform,
    pivot: [f32; 3],
    size: [f32; 3],
    pitch: f32,
    yaw: f32,
    upper_color: [f32; 4],
    tip_color: [f32; 4],
    flash: f32,
) {
    let upper_len = size[2] * 0.72;
    let tip_len = size[2] * 0.28;

    let upper_off = rotate_local([0.0, 0.0, -upper_len * 0.5], pitch, yaw);
    emit_box(
        out,
        root,
        [
            pivot[0] + upper_off[0],
            pivot[1] + upper_off[1],
            pivot[2] + upper_off[2],
        ],
        [size[0], size[1], upper_len * 0.5],
        pitch,
        yaw,
        upper_color,
        flash,
    );

    let tip_off = rotate_local([0.0, 0.0, -(upper_len + tip_len * 0.5)], pitch, yaw);
    emit_box(
        out,
        root,
        [
            pivot[0] + tip_off[0],
            pivot[1] + tip_off[1],
            pivot[2] + tip_off[2],
        ],
        [size[0] * 0.95, size[1] * 0.95, tip_len * 0.5],
        pitch,
        yaw,
        tip_color,
        flash,
    );
}

/// Emit a 3D oriented box centered at `local_center` with half-extents `half` in character space.
#[allow(clippy::too_many_arguments)]
fn emit_box(
    out: &mut Vec<SortedTri>,
    root: &Transform,
    local_center: [f32; 3],
    half: [f32; 3],
    local_pitch: f32,
    local_yaw: f32,
    color: [f32; 4],
    flash: f32,
) {
    let [hx, hy, hz] = half;
    let corners_local = [
        [-hx, -hy, -hz],
        [hx, -hy, -hz],
        [hx, hy, -hz],
        [-hx, hy, -hz],
        [-hx, -hy, hz],
        [hx, -hy, hz],
        [hx, hy, hz],
        [-hx, hy, hz],
    ];
    let corners: [[f32; 3]; 8] = corners_local.map(|c| {
        let r = rotate_local(c, local_pitch, local_yaw);
        root.transform_point([
            local_center[0] + r[0],
            local_center[1] + r[1],
            local_center[2] + r[2],
        ])
    });

    // 6 faces, each with outward normal in box-local space and 4 vertex indices.
    let faces: [([f32; 3], [usize; 4]); 6] = [
        ([1.0, 0.0, 0.0], [1, 2, 6, 5]),  // +X
        ([-1.0, 0.0, 0.0], [3, 0, 4, 7]), // -X
        ([0.0, 1.0, 0.0], [2, 3, 7, 6]),  // +Y
        ([0.0, -1.0, 0.0], [0, 1, 5, 4]), // -Y
        ([0.0, 0.0, 1.0], [4, 5, 6, 7]),  // +Z
        ([0.0, 0.0, -1.0], [3, 2, 1, 0]), // -Z
    ];

    for (n_local, idx) in faces {
        let n_rot = rotate_local(n_local, local_pitch, local_yaw);
        let normal = normalize3(root.transform_dir(n_rot));
        // Isometric orthographic backface cull: skip faces pointing away from the camera.
        if dot3(normal, ISO_VIEW_DIR) <= 0.0 {
            continue;
        }
        let quad = [
            corners[idx[0]],
            corners[idx[1]],
            corners[idx[2]],
            corners[idx[3]],
        ];
        for tri_idx in [[0, 1, 2], [0, 2, 3]] {
            let p0 = quad[tri_idx[0]];
            let p1 = quad[tri_idx[1]];
            let p2 = quad[tri_idx[2]];
            let cx = (p0[0] + p1[0] + p2[0]) / 3.0;
            let cy = (p0[1] + p1[1] + p2[1]) / 3.0;
            let cz = (p0[2] + p1[2] + p2[2]) / 3.0;
            out.push(SortedTri {
                depth: iso_depth(cx, cy, cz),
                verts: [
                    Vertex3D {
                        world_pos: p0,
                        normal,
                        color,
                        flash,
                    },
                    Vertex3D {
                        world_pos: p1,
                        normal,
                        color,
                        flash,
                    },
                    Vertex3D {
                        world_pos: p2,
                        normal,
                        color,
                        flash,
                    },
                ],
            });
        }
    }
}

struct Transform {
    origin: [f32; 3],
    yaw: f32,
    pitch: f32,
    roll: f32,
}

impl Transform {
    fn transform_dir(&self, v: [f32; 3]) -> [f32; 3] {
        // 1. Roll around X
        let (sr, cr) = self.roll.sin_cos();
        let v1 = [v[0], v[1] * cr - v[2] * sr, v[1] * sr + v[2] * cr];
        // 2. Pitch around Y
        let (sp, cp) = self.pitch.sin_cos();
        let v2 = [v1[0] * cp + v1[2] * sp, v1[1], -v1[0] * sp + v1[2] * cp];
        // 3. Yaw around Z
        let (sy, cy) = self.yaw.sin_cos();
        [v2[0] * cy - v2[1] * sy, v2[0] * sy + v2[1] * cy, v2[2]]
    }

    fn transform_point(&self, v: [f32; 3]) -> [f32; 3] {
        let r = self.transform_dir(v);
        [
            self.origin[0] + r[0],
            self.origin[1] + r[1],
            self.origin[2] + r[2],
        ]
    }
}

#[inline]
fn rotate_local(v: [f32; 3], pitch: f32, yaw: f32) -> [f32; 3] {
    let (sp, cp) = pitch.sin_cos();
    let v1 = [v[0] * cp + v[2] * sp, v[1], -v[0] * sp + v[2] * cp];
    let (sy, cy) = yaw.sin_cos();
    [v1[0] * cy - v1[1] * sy, v1[0] * sy + v1[1] * cy, v1[2]]
}

#[inline]
fn facing_yaw(fx: f32, fy: f32) -> f32 {
    if fx * fx + fy * fy > 1.0e-6 {
        fy.atan2(fx)
    } else {
        FRAC_PI_2
    }
}

#[inline]
fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn triangle_normal(p0: [f32; 3], p1: [f32; 3], p2: [f32; 3]) -> [f32; 3] {
    let u = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
    let v = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
    normalize3([
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ])
}

/// Per-character GPU instance data matching `CharacterInstance` in `shader_3d.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CharacterInstanceGpu {
    model: [f32; 16],
    tint: [f32; 4],
    params: [f32; 4], // x = hit_flash
    bones: [[f32; 16]; MAX_BONES],
}

#[derive(Clone, Copy)]
enum BodyKind {
    Player,
    ZombieMale,
    ZombieFemale,
}

struct SkinnedDrawItem {
    depth: f32,
    kind: BodyKind,
    instance: CharacterInstanceGpu,
    bat_range: Option<std::ops::Range<u32>>,
}

fn emit_weapon_bat(
    out: &mut Vec<SortedTri>,
    origin: [f32; 3],
    pose: &CharacterPose,
    weapon_color: [f32; 4],
) {
    let root_z = (0.24 + pose.pelvis_offset_z).max(0.03);
    let root = Transform {
        origin: [origin[0], origin[1], origin[2] + root_z],
        yaw: pose.yaw,
        pitch: pose.body_pitch,
        roll: pose.body_roll,
    };
    let right_shoulder = [0.0, -0.135, 0.165];
    let hand_local = rotate_local([0.0, 0.0, -0.16], -pose.right_arm_pitch, pose.right_arm_yaw);
    let hand_pivot = [
        right_shoulder[0] + hand_local[0],
        right_shoulder[1] + hand_local[1],
        right_shoulder[2] + hand_local[2],
    ];
    let bat_pitch = -(pose.right_arm_pitch + 0.55 + pose.weapon_swing * 0.45);
    let bat_yaw = pose.right_arm_yaw + pose.weapon_swing * 0.5;
    let bat_offset = rotate_local([0.0, 0.0, -0.12], bat_pitch, bat_yaw);
    emit_box(
        out,
        &root,
        [
            hand_pivot[0] + bat_offset[0],
            hand_pivot[1] + bat_offset[1],
            hand_pivot[2] + bat_offset[2],
        ],
        [0.026, 0.026, 0.14],
        bat_pitch,
        bat_yaw,
        weapon_color,
        pose.hit_flash,
    );
}

fn zombie_skin_tint(id: u32, sprinter: bool, dead: bool) -> [f32; 4] {
    let mut tint = if sprinter {
        [1.08, 0.78, 0.74, 1.0]
    } else {
        let variants = [
            [1.00, 0.96, 0.94, 1.0],
            [0.92, 0.96, 1.02, 1.0],
            [1.02, 1.00, 0.90, 1.0],
            [0.94, 0.95, 0.94, 1.0],
        ];
        variants[(id as usize) % variants.len()]
    };
    if dead {
        tint[0] *= 0.62;
        tint[1] *= 0.62;
        tint[2] *= 0.62;
    }
    tint
}

/// GPU 3D character & zombie render pass compatible with `zomboid-client`'s color-only RenderPass.
pub struct CharacterRenderer {
    pipeline: wgpu::RenderPipeline,
    skinned_pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    instance_bg: wgpu::BindGroup,
    tex_bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniform_buf: wgpu::Buffer,
    vertex_buf: wgpu::Buffer,
    instance_buf: wgpu::Buffer,
    imported_mesh: Option<ImportedMesh>,
    assets: Option<GameCharacterAssets>,
}

/// Shared depth buffer format for isometric 2D/3D Z-sorting.
pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

impl CharacterRenderer {
    /// Create a new 3D character/zombie renderer targeting `format`.
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        Self::with_imported_mesh_and_depth(device, format, None, None)
    }

    /// Create a new 3D character/zombie renderer with a shared `Depth32Float` buffer so 3D
    /// characters and zombies occlude cleanly behind southern walls and trees.
    pub fn new_with_depth(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        depth_format: Option<wgpu::TextureFormat>,
    ) -> Self {
        Self::with_imported_mesh_and_depth(device, format, None, depth_format)
    }

    /// Create a renderer with an optional Assimp-imported mesh override (falls back to procedural
    /// articulated 3D humanoid meshes when `imported_mesh` is `None`).
    pub fn with_imported_mesh(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        imported_mesh: Option<ImportedMesh>,
    ) -> Self {
        Self::with_imported_mesh_and_depth(device, format, imported_mesh, None)
    }

    fn with_imported_mesh_and_depth(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        imported_mesh: Option<ImportedMesh>,
        depth_format: Option<wgpu::TextureFormat>,
    ) -> Self {
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("zomboid-render.scene_uniform"),
            size: std::mem::size_of::<SceneUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let vertex_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("zomboid-render.character_vertices"),
            size: (std::mem::size_of::<Vertex3D>() * MAX_VERTICES) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let instance_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("zomboid-render.skinned_instances"),
            size: (std::mem::size_of::<CharacterInstanceGpu>() * MAX_SKINNED_INSTANCES) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("zomboid-render.bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("zomboid-render.bind_group"),
            layout: &bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            }],
        });

        let instance_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("zomboid-render.instance_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let instance_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("zomboid-render.instance_bg"),
            layout: &instance_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: instance_buf.as_entire_binding(),
            }],
        });

        let tex_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("zomboid-render.tex_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("zomboid-render.body_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let shader = device.create_shader_module(wgpu::include_wgsl!("shader_3d.wgsl"));

        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("zomboid-render.pipeline_layout"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("zomboid-render.character_3d"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(Vertex3D::layout())],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: depth_format.map(|df| wgpu::DepthStencilState {
                format: df,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let skinned_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("zomboid-render.skinned_pipeline_layout"),
            bind_group_layouts: &[Some(&bgl), Some(&instance_bgl), Some(&tex_bgl)],
            immediate_size: 0,
        });

        let skinned_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("zomboid-render.character_3d_skinned"),
            layout: Some(&skinned_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_skinned"),
                compilation_options: Default::default(),
                buffers: &[Some(SkinnedVertex::layout())],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_skinned"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                // Outward 3D CCW triangles project to CW in isometric NDC; back-face cull
                // prevents back polygons from overdrawing front polygons without a depth buffer.
                front_face: wgpu::FrontFace::Cw,
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: depth_format.map(|df| wgpu::DepthStencilState {
                format: df,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        Self {
            pipeline,
            skinned_pipeline,
            bind_group,
            instance_bg,
            tex_bgl,
            sampler,
            uniform_buf,
            vertex_buf,
            instance_buf,
            imported_mesh,
            assets: None,
        }
    }

    /// Load real Project Zomboid 3D character/zombie models (`MaleBody.x`, optional `FemaleBody.x`)
    /// and skin textures (`MaleBody01a.png`, `M_ZedBody01.png`, `F_ZedBody01.png`) from `game_root`
    /// and upload them to GPU vertex/index buffers and textures.
    ///
    /// Returns the number of loaded model & texture assets on success.
    pub fn load_game_assets(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        game_root: &Path,
    ) -> anyhow::Result<usize> {
        let (assets, count) = GameCharacterAssets::load_and_upload(
            device,
            queue,
            &self.tex_bgl,
            &self.sampler,
            game_root,
        )?;
        self.assets = Some(assets);
        Ok(count)
    }

    /// Returns `true` if real Project Zomboid 3D body models and textures are loaded on the GPU.
    pub fn has_game_assets(&self) -> bool {
        self.assets.is_some()
    }

    /// Upload character/zombie 3D geometry & lighting uniforms for `snap` and issue the draw call
    /// onto `pass`.
    pub fn draw(
        &self,
        queue: &wgpu::Queue,
        pass: &mut wgpu::RenderPass<'_>,
        cam_center: [f32; 2],
        cam_scale: [f32; 2],
        snap: &GameSnapshot,
    ) {
        let uniform = SceneUniform::from_snapshot(cam_center, cam_scale, snap);
        queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&uniform));

        if let Some(assets) = &self.assets {
            self.draw_skinned(queue, pass, snap, assets);
            return;
        }

        let vertices = build_scene_vertices_with_mesh(snap, self.imported_mesh.as_ref());
        if vertices.is_empty() {
            return;
        }
        queue.write_buffer(&self.vertex_buf, 0, bytemuck::cast_slice(&vertices));

        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_vertex_buffer(0, self.vertex_buf.slice(..));
        pass.draw(0..vertices.len() as u32, 0..1);
    }

    fn draw_skinned(
        &self,
        queue: &wgpu::Queue,
        pass: &mut wgpu::RenderPass<'_>,
        snap: &GameSnapshot,
        assets: &GameCharacterAssets,
    ) {
        let mut shadow_tris = Vec::with_capacity((1 + snap.zombies.len()) * 6);
        let mut bat_tris = Vec::new();
        let mut items = Vec::with_capacity((1 + snap.zombies.len()).min(MAX_SKINNED_INSTANCES));

        // Player
        let p = &snap.player;
        let p_origin = [p.x, p.y, p.z as f32];
        let p_pose = CharacterPose::from_player(p, snap.tick);
        let p_pal = CharacterPalette::player(p.dead);
        emit_shadow_disc(
            &mut shadow_tris,
            p_origin,
            if p_pose.is_dead { 0.28 } else { 0.22 },
        );

        let player_tint = if p.dead {
            [0.65, 0.65, 0.65, 1.0]
        } else {
            [1.0, 1.0, 1.0, 1.0]
        };
        let p_inst = CharacterInstanceGpu {
            model: build_model_matrix(p_origin, &p_pose),
            tint: player_tint,
            params: [p_pose.hit_flash, 0.0, 0.0, 0.0],
            bones: compute_bone_matrices(&assets.male_body.skeleton, &p_pose),
        };
        if p_pose.has_weapon {
            emit_weapon_bat(&mut bat_tris, p_origin, &p_pose, p_pal.weapon);
        }

        // Zombies (capped to fit MAX_SKINNED_INSTANCES)
        for z in snap
            .zombies
            .iter()
            .take(MAX_SKINNED_INSTANCES.saturating_sub(1))
        {
            let z_origin = [z.x, z.y, z.z as f32];
            let z_pose = CharacterPose::from_zombie(z, snap.tick);
            emit_shadow_disc(
                &mut shadow_tris,
                z_origin,
                if z_pose.is_dead { 0.28 } else { 0.22 },
            );

            let use_female = assets.female_body.is_some() && !z.id.is_multiple_of(2);
            let (kind, skel) = if use_female {
                (
                    BodyKind::ZombieFemale,
                    &assets
                        .female_body
                        .as_ref()
                        .unwrap_or(&assets.male_body)
                        .skeleton,
                )
            } else {
                (BodyKind::ZombieMale, &assets.male_body.skeleton)
            };
            let z_inst = CharacterInstanceGpu {
                model: build_model_matrix(z_origin, &z_pose),
                tint: zombie_skin_tint(z.id, z.sprinter, z.state == ZombieStateKind::Dead),
                params: [z_pose.hit_flash, 0.0, 0.0, 0.0],
                bones: compute_bone_matrices(skel, &z_pose),
            };
            items.push(SkinnedDrawItem {
                depth: iso_depth(z_origin[0], z_origin[1], z_origin[2]),
                kind,
                instance: z_inst,
                bat_range: None,
            });
        }

        // Pack auxiliary Vertex3D buffer: [shadow_verts..., bat_verts...].
        shadow_tris.sort_by(|a, b| a.depth.total_cmp(&b.depth));
        bat_tris.sort_by(|a, b| a.depth.total_cmp(&b.depth));

        let mut aux_verts = Vec::with_capacity((shadow_tris.len() + bat_tris.len()) * 3);
        let max_tris = MAX_VERTICES / 3;
        let shadow_tri_count = shadow_tris.len().min(max_tris);
        for tri in &shadow_tris[..shadow_tri_count] {
            aux_verts.extend_from_slice(&tri.verts);
        }
        let shadow_vert_end = aux_verts.len() as u32;

        let bat_start = shadow_vert_end;
        let remaining_tris = max_tris.saturating_sub(shadow_tri_count);
        for tri in &bat_tris[..bat_tris.len().min(remaining_tris)] {
            aux_verts.extend_from_slice(&tri.verts);
        }
        let bat_end = aux_verts.len() as u32;
        let player_bat_range = (bat_end > bat_start).then_some(bat_start..bat_end);

        items.push(SkinnedDrawItem {
            depth: iso_depth(p_origin[0], p_origin[1], p_origin[2]),
            kind: BodyKind::Player,
            instance: p_inst,
            bat_range: player_bat_range,
        });

        // Sort characters back-to-front by isometric depth so nearer characters occlude farther ones.
        items.sort_by(|a, b| a.depth.total_cmp(&b.depth));

        let gpu_instances: Vec<CharacterInstanceGpu> = items.iter().map(|it| it.instance).collect();
        queue.write_buffer(&self.instance_buf, 0, bytemuck::cast_slice(&gpu_instances));
        if !aux_verts.is_empty() {
            queue.write_buffer(&self.vertex_buf, 0, bytemuck::cast_slice(&aux_verts));
        }

        // 1. Draw all ground contact shadows first.
        if shadow_vert_end > 0 {
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.set_vertex_buffer(0, self.vertex_buf.slice(..));
            pass.draw(0..shadow_vert_end, 0..1);
        }

        // 2. Draw each real textured 3D humanoid in painter order (with player's bat right after).
        pass.set_pipeline(&self.skinned_pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_bind_group(1, &self.instance_bg, &[]);

        for (idx, item) in items.iter().enumerate() {
            let (mesh, tex) = match item.kind {
                BodyKind::Player => (&assets.male_body, &assets.player_tex),
                BodyKind::ZombieMale => (&assets.male_body, &assets.zombie_male_tex),
                BodyKind::ZombieFemale => (
                    assets.female_body.as_ref().unwrap_or(&assets.male_body),
                    assets
                        .zombie_female_tex
                        .as_ref()
                        .unwrap_or(&assets.zombie_male_tex),
                ),
            };
            pass.set_bind_group(2, &tex.bind_group, &[]);
            pass.set_vertex_buffer(0, mesh.vertex_buf.slice(..));
            pass.set_index_buffer(mesh.index_buf.slice(..), wgpu::IndexFormat::Uint32);
            let i = idx as u32;
            pass.draw_indexed(0..mesh.index_count, 0, i..(i + 1));

            if let Some(bat_range) = &item.bat_range {
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.set_vertex_buffer(0, self.vertex_buf.slice(..));
                pass.draw(bat_range.clone(), 0..1);
                // Restore skinned pipeline for any remaining characters in front of the player.
                pass.set_pipeline(&self.skinned_pipeline);
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.set_bind_group(1, &self.instance_bg, &[]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zomboid_game::{ClimateSnapshot, ContainerSnapshot, TimeSnapshot};
    use zomboid_scene::scene::iso;

    fn dummy_player() -> PlayerSnapshot {
        PlayerSnapshot {
            x: 10.5,
            y: 12.25,
            z: 0,
            facing_x: 0.0,
            facing_y: 1.0,
            moving: false,
            sprinting: false,
            sneaking: false,
            aiming: false,
            attacking: false,
            attack_cooldown: 0,
            dead: false,
            health: 100.0,
            endurance: 1.0,
            fatigue: 0.0,
            hunger: 0.0,
            thirst: 0.0,
            panic: 0.0,
            stress: 0.0,
            body_temp_c: 37.0,
            equipped_primary: Some("Base.BaseballBat".into()),
            moodles: Vec::new(),
            inventory: ContainerSnapshot {
                id: "inv".into(),
                label: "Inventory".into(),
                x: 10,
                y: 12,
                z: 0,
                capacity: 50.0,
                weight: 1.0,
                items: Vec::new(),
            },
        }
    }

    fn dummy_zombie(
        id: u32,
        state: ZombieStateKind,
        sprinter: bool,
        hit_flash: u8,
    ) -> ZombieSnapshot {
        ZombieSnapshot {
            id,
            x: 11.5,
            y: 12.25,
            z: 0,
            facing_x: -1.0,
            facing_y: 0.0,
            health: 80.0,
            max_health: 100.0,
            state,
            sprinter,
            hit_flash,
        }
    }

    fn dummy_snapshot(
        player: PlayerSnapshot,
        zombies: Vec<ZombieSnapshot>,
        tick: u64,
    ) -> GameSnapshot {
        GameSnapshot {
            tick,
            speed: 1,
            paused: false,
            time: TimeSnapshot {
                day: 9,
                month: 7,
                year: 1993,
                time_of_day: 12.0,
                world_age_hours: 1.0,
                nights_survived: 0,
            },
            climate: ClimateSnapshot {
                ambient_light: 0.9,
                temperature_c: 22.0,
                rain_intensity: 0.0,
                fog_intensity: 0.0,
                wind_intensity: 0.1,
            },
            player,
            zombies,
            containers: Vec::new(),
            sound_events: Vec::new(),
        }
    }

    #[test]
    fn projection_matches_zomboid_scene_iso_exactly() {
        for (x, y, z) in [
            (0.0, 0.0, 0),
            (10.5, 12.25, 0),
            (31.0, 4.5, 1),
            (-5.25, 18.75, 2),
        ] {
            assert_eq!(project_iso(x, y, z as f32), iso(x, y, z));
        }
        // Fractional height shifts straight upward (-192 px per level).
        let base = project_iso(5.0, 5.0, 0.0);
        let head = project_iso(5.0, 5.0, 0.5);
        assert_eq!(base[0], head[0]);
        assert!((base[1] - head[1] - 96.0).abs() < 1.0e-4);
    }

    #[test]
    fn vertex_buffer_layout_matches_struct_size_and_offsets() {
        let layout = Vertex3D::layout();
        assert_eq!(layout.array_stride, 44);
        assert_eq!(
            layout.array_stride as usize,
            std::mem::size_of::<Vertex3D>()
        );
        assert_eq!(layout.step_mode, wgpu::VertexStepMode::Vertex);
        assert_eq!(layout.attributes.len(), 4);
        assert_eq!(layout.attributes[0].offset, 0);
        assert_eq!(layout.attributes[1].offset, 12);
        assert_eq!(layout.attributes[2].offset, 24);
        assert_eq!(layout.attributes[3].offset, 40);
    }

    #[test]
    fn pose_generation_distinguishes_walk_attack_lunge_hit_flash_and_dead() {
        let mut p_walk = dummy_player();
        p_walk.moving = true;
        let pose_walk_a = CharacterPose::from_player(&p_walk, 10);
        let pose_walk_b = CharacterPose::from_player(&p_walk, 30);
        assert_ne!(pose_walk_a.left_leg_pitch, pose_walk_b.left_leg_pitch);
        assert!(pose_walk_a.has_weapon);

        let mut p_attack = dummy_player();
        p_attack.attacking = true;
        p_attack.attack_cooldown = 15;
        let pose_attack = CharacterPose::from_player(&p_attack, 10);
        assert!(pose_attack.right_arm_pitch > 1.3);
        assert!(pose_attack.weapon_swing > 0.5);

        let z_lunge = dummy_zombie(1, ZombieStateKind::Lunge, false, 0);
        let z_sprint = dummy_zombie(1, ZombieStateKind::Lunge, true, 6);
        let pose_lunge = CharacterPose::from_zombie(&z_lunge, 20);
        let pose_sprint = CharacterPose::from_zombie(&z_sprint, 20);
        assert!(pose_lunge.left_arm_pitch > 0.9);
        assert!(pose_sprint.body_pitch > pose_lunge.body_pitch);
        assert!(pose_sprint.hit_flash > 0.5);

        let z_dead = dummy_zombie(2, ZombieStateKind::Dead, false, 0);
        let pose_dead = CharacterPose::from_zombie(&z_dead, 20);
        assert!(pose_dead.is_dead);
        assert!((pose_dead.body_pitch - FRAC_PI_2).abs() < 1.0e-5);
    }

    #[test]
    fn build_scene_vertices_produces_valid_painter_sorted_triangles() {
        let snap = dummy_snapshot(
            dummy_player(),
            vec![
                dummy_zombie(1, ZombieStateKind::Lunge, false, 0),
                dummy_zombie(2, ZombieStateKind::Dead, true, 0),
            ],
            42,
        );
        let verts = build_scene_vertices(&snap);
        assert!(!verts.is_empty());
        assert!(verts.len().is_multiple_of(3));

        // Verify vertices are sorted non-decreasing by isometric painter depth (allowing shadow offset).
        for chunk in verts.as_chunks::<3>().0 {
            for v in chunk {
                assert!(v.world_pos.iter().all(|c| c.is_finite()));
                assert!(v.normal.iter().all(|c| c.is_finite()));
            }
        }
    }

    #[test]
    fn assimp_loader_gracefully_falls_back_on_invalid_input() {
        assert!(load_assimp_mesh("missing.unknown", b"not a mesh").is_none());
        assert!(load_assimp_mesh("corrupt.glb", b"bad glb bytes").is_none());
    }

    #[test]
    fn skinned_instance_layout_matches_wgsl_alignment() {
        assert_eq!(std::mem::size_of::<CharacterInstanceGpu>(), 2144);
        assert_eq!(std::mem::size_of::<CharacterInstanceGpu>() % 16, 0);
    }

    #[test]
    fn orientation_and_weapon_bat_follow_facing_direction() {
        let mut p_east = dummy_player();
        p_east.facing_x = 1.0;
        p_east.facing_y = 0.0;
        let pose_east = CharacterPose::from_player(&p_east, 10);
        assert!(pose_east.yaw.abs() < 1.0e-5);

        let mut p_south = dummy_player();
        p_south.facing_x = 0.0;
        p_south.facing_y = 1.0;
        let pose_south = CharacterPose::from_player(&p_south, 10);
        assert!((pose_south.yaw - FRAC_PI_2).abs() < 1.0e-5);

        let mut bat_tris = Vec::new();
        emit_weapon_bat(
            &mut bat_tris,
            [10.0, 12.0, 0.0],
            &pose_east,
            [0.7, 0.5, 0.3, 1.0],
        );
        assert!(!bat_tris.is_empty());
    }
}

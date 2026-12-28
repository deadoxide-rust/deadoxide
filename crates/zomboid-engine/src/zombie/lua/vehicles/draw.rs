//! What a vehicle looks like in a frame, for the renderer: zombie.vehicles.BaseVehicle.updateTransform (the matrices
//! of its models) and the fields of zombie.core.skinnedmodel.model.VehicleModelInstance (the 27 zones of the mask
//! texture that are lit, damaged, missing or bloody).
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use super::geometry::Quad;
use super::part::item_stats;
use super::vehicle::VehicleObject;
use super::Cx;
use crate::org::joml::matrix3f::Matrix3f;
use crate::org::joml::matrix4f::Matrix4f;
use crate::org::joml::quaternionf::Quaternionf;
use crate::org::joml::vector3f::Vector3f;
use crate::zombie::core::math::pz_math;
use crate::zombie::core::physics::transform::Transform;
use crate::zombie::iso::vector2::Vector2;
use crate::zombie::lua::exposer::Fail;
use crate::zombie::lua::new_game_player::{client, shared};
use crate::zombie::scripting::model_script::ModelScript;
use crate::zombie::scripting::objects::vehicle_script::{Skin, VehicleScript};

/// A model script by its name
type ModelOf<'a> = &'a dyn Fn(&str) -> Option<Arc<ModelScript>>;

/// Sixteen flags of the zones, sent transposed: zone `4 * column + row` of the mask is at `4 * row + column`
pub type Zones = [f32; 16];

/// The matrices of zombie.core.skinnedmodel.model.VehicleModelInstance; `1` holds zones 1 to 16, `2` zones 17 to 27.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Overlays {
    pub uninstall: [Zones; 2],
    pub lights: [Zones; 2],
    pub damage1: [Zones; 2],
    pub damage2: [Zones; 2],
    pub blood1: [Zones; 2],
    pub blood2: [Zones; 2],
}

/// A model of a vehicle: its model script and its `renderTransform`, without the mesh's own transform.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelDraw {
    pub model: Arc<ModelScript>,
    pub transform: Matrix4f,
}

/// A vehicle as it is drawn; `models[0]` is the body.
#[derive(Clone, Debug, PartialEq)]
pub struct VehicleDraw {
    pub id: i16,
    pub at: [f32; 3],
    /// `jniTransform.origin.y`
    pub height: f32,
    pub models: Vec<ModelDraw>,
    pub skin: Skin,
    pub overlays: Overlays,
    /// `textureRustA`, and `painColor`
    pub rust: f32,
    pub paint: [f32; 3],
    /// `shadowCoord`, its corners 2, 1, 4, 3 as `renderShadow` gives them
    pub shadow: Quad,
    /// The squares isIntersectingSquare finds under it, for couldSeeIntersectedSquare
    pub squares: Vec<[i32; 2]>,
    /// What getLocalPos turns a world place with: the inverse transform and the physics world's offset
    pub local: Transform,
    pub offset: [f32; 2],
    /// The player sits in it, or in the one that tows it (`bForceSeen`)
    pub force_seen: bool,
}

impl VehicleDraw {
    /// zombie.vehicles.BaseVehicle.getLocalPos (the height is not read)
    pub fn local_pos(&self, x: f32, y: f32) -> [f32; 3] {
        let at = Vector3f::new(x - self.offset[0], 0.0, y - self.offset[1]);
        let v = self.local.transform(&at);
        [v.x, v.y, v.z]
    }
}

/// org.joml.Matrix4f.translationRotateScale
fn translation_rotate_scale(t: [f32; 3], q: &Quaternionf, s: [f32; 3]) -> Matrix4f {
    let r = Matrix3f::rotation(q).0;
    let mut m = Matrix4f::default();
    // rotationXYZ marks the matrix as affine for `mul`
    m.rotation_xyz(0.0, 0.0, 0.0);
    (m.m00, m.m01, m.m02) = (r[0][0] * s[0], r[0][1] * s[0], r[0][2] * s[0]);
    (m.m10, m.m11, m.m12) = (r[1][0] * s[1], r[1][1] * s[1], r[1][2] * s[1]);
    (m.m20, m.m21, m.m22) = (r[2][0] * s[2], r[2][1] * s[2], r[2][2] * s[2]);
    (m.m30, m.m31, m.m32) = (t[0], t[1], t[2]);
    m
}

fn product(a: &Matrix4f, b: &Matrix4f) -> Matrix4f {
    let mut m = *a;
    m.mul(b);
    m
}

/// `rotationXYZ` of a script's degrees
fn rotation(r: Vector3f, yz: f32) -> Quaternionf {
    const RAD: f32 = (std::f64::consts::PI / 180.0) as f32;
    Quaternionf::rotation_xyz(r.x * RAD, r.y * RAD * yz, r.z * RAD * yz)
}

impl VehicleObject {
    /// zombie.vehicles.BaseVehicle.updateTransform. NOT PORTED: a part's model on an attachment of its parent part
    /// (the hood ornament and the spare tire of two vehicles), which is left out; the lift of a wheel on a corpse.
    fn update_transform(
        &self,
        script: &VehicleScript,
        model_of: ModelOf,
    ) -> Option<Vec<ModelDraw>> {
        const ONE: Quaternionf = Quaternionf {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            w: 1.0,
        };
        let body = script.models.first()?;
        // ModelManager.addVehicle: "Failed to find vehicle model"
        let model = model_of(body.file.as_ref()?)?;
        let scale = body.scale;
        let mut rot = self.jni_transform.get().get_rotation();
        rot.y *= -1.0;
        rot.z *= -1.0;
        let chassis = translation_rotate_scale([0.0; 3], &rot, [1.0; 3]);
        let o = body.offset;
        let at = [-o.x, o.y, o.z];
        // `invertX` is false in every model script of the game
        let s = scale * model.scale;
        let own = translation_rotate_scale(at, &rotation(body.rotate, 1.0), [s; 3]);
        let vehicle = product(&chassis, &translation_rotate_scale(at, &ONE, [scale; 3]));
        let mut out = vec![ModelDraw {
            model,
            transform: product(&chassis, &own),
        }];
        let wheels = self.wheel_info.get();
        for info in self.models.borrow().iter() {
            let Some(m) = info
                .part
                .script(|p| p.models.as_ref()?.get(info.script_model).cloned())
                .flatten()
            else {
                continue;
            };
            let wheel = usize::try_from(info.wheel_index).ok();
            let on_parent = info.part.script(|p| p.parent.is_some()) == Some(true);
            if wheel.is_none() && on_parent && m.attachment_name_parent.is_some() {
                continue;
            }
            let name = m.file.as_ref().unwrap_or(&info.model_script);
            let Some(model) = model_of(name) else {
                continue;
            };
            let yz = if wheel.is_none() { -1.0 } else { 1.0 };
            let s = m.scale * model_of(&info.model_script).map_or(1.0, |m| m.scale);
            let at = [-m.offset.x, m.offset.y, m.offset.z];
            let own = translation_rotate_scale(at, &rotation(m.rotate, yz), [s; 3]);
            let transform = match wheel.and_then(|i| Some((wheels.get(i)?, script.wheels.get(i)?)))
            {
                None => own,
                Some((w, sw)) => {
                    let o = sw.offset;
                    let y = if w.suspension_length == 0.0 {
                        o.y / scale
                    } else {
                        (o.y + script.suspension_rest_length - w.suspension_length) / scale
                    };
                    let at = [-(o.x / scale), y, o.z / scale];
                    let mut m = translation_rotate_scale(at, &ONE, [1.0; 3]);
                    let turn = Quaternionf::rotation_xyz(0.0, -w.steering, 0.0);
                    let roll = Quaternionf::rotation_xyz(w.rotation, 0.0, 0.0);
                    m.mul(&translation_rotate_scale([0.0; 3], &turn, [1.0; 3]));
                    m.mul(&translation_rotate_scale([0.0; 3], &roll, [1.0; 3]));
                    product(&m, &own)
                }
            };
            out.push(ModelDraw {
                model,
                transform: product(&vehicle, &transform),
            });
        }
        Some(out)
    }

    fn has_item(&self, id: &str) -> bool {
        self.part(id)
            .is_some_and(|p| p.get_inventory_item().is_some())
    }

    /// zombie.vehicles.BaseVehicle.checkDamage and checkDamage2, of the zones `side`
    fn check_damage(
        &self,
        cx: &mut Cx,
        o: &mut Overlays,
        side: usize,
        id: &str,
        zone: usize,
        mut black: bool,
    ) -> Result<(), Fail> {
        let part = self.part(id);
        let window_model = |p: &std::rc::Rc<super::part::VehiclePartObject>| {
            p.get_id().is_some_and(|i| i.starts_with("Window"))
                && p.get_script_model_by_id("Default").is_some()
        };
        if side == 0 && black && part.as_ref().is_some_and(window_model) {
            black = false;
        }
        o.damage1[side][zone] = 0.0;
        o.damage2[side][zone] = 0.0;
        o.uninstall[side][zone] = 0.0;
        let Some(part) = part else {
            return Ok(());
        };
        if let Some(item) = part.get_inventory_item() {
            let condition = item_stats(cx, &item)?.condition;
            if (40..60).contains(&condition) {
                o.damage1[side][zone] = 1.0;
            }
            if condition < 40 {
                o.damage2[side][zone] = 1.0;
            }
            let open = part.window.borrow().as_ref().is_some_and(|w| w.open.get());
            if open && black {
                o.uninstall[side][zone] = 1.0;
            }
        } else if black {
            o.uninstall[side][zone] = 1.0;
        }
        Ok(())
    }

    /// zombie.vehicles.BaseVehicle.doDamageOverlay: doDoorDamage, doWindowDamage, doOtherBodyWorkDamage
    fn damage_overlay(&self, cx: &mut Cx, o: &mut Overlays) -> Result<(), Fail> {
        // the first of two parts that the vehicle has
        let first = |a: &'static str, b: &'static str| match (self.part(a), self.part(b)) {
            (Some(_), _) => Some(a),
            (None, Some(_)) => Some(b),
            _ => None,
        };
        self.check_damage(cx, o, 0, "DoorFrontLeft", 1, true)?;
        self.check_damage(cx, o, 0, "DoorFrontRight", 8, true)?;
        for (a, b, zone) in [
            ("DoorRearLeft", "DoorMiddleLeft", 5),
            ("DoorRearRight", "DoorMiddleRight", 12),
        ] {
            if let Some(id) = first(a, b) {
                self.check_damage(cx, o, 0, id, zone, true)?;
            }
        }
        self.check_damage(cx, o, 0, "WindowFrontLeft", 2, true)?;
        self.check_damage(cx, o, 0, "WindowFrontRight", 9, true)?;
        for (a, b, zone) in [
            ("WindowRearLeft", "WindowMiddleLeft", 6),
            ("WindowRearRight", "WindowMiddleRight", 13),
        ] {
            if let Some(id) = first(a, b) {
                self.check_damage(cx, o, 0, id, zone, true)?;
            }
        }
        self.check_damage(cx, o, 0, "Windshield", 10, true)?;
        self.check_damage(cx, o, 0, "WindshieldRear", 14, true)?;
        for zone in [0, 3, 11] {
            self.check_damage(cx, o, 0, "EngineDoor", zone, false)?;
        }
        self.check_damage(cx, o, 1, "EngineDoor", 6, true)?;
        for zone in [4, 7, 15] {
            self.check_damage(cx, o, 0, "TruckBed", zone, false)?;
        }
        if let Some(id) = first("TrunkDoor", "DoorRear") {
            self.check_damage(cx, o, 1, id, 10, true)?;
            let door = self.part(id);
            if door.as_ref().and_then(|d| d.script(|p| p.has_lights_rear)) == Some(true) {
                // checkUninstall2
                let missing = !self.has_item(id);
                for zone in [12, 1, 5, 9] {
                    o.uninstall[1][zone] = if missing { 1.0 } else { 0.0 };
                }
            }
        }
        Ok(())
    }

    /// zombie.vehicles.BaseVehicle.doBloodOverlay (`s_PartToMaskMap` is never filled: a part's own blood is not
    /// drawn)
    fn blood_overlay(&self, o: &mut Overlays) {
        const FRONT: [&[usize]; 2] = [&[0, 10], &[6, 4, 8]];
        const REAR: [&[usize]; 2] = [&[4, 14], &[10, 12, 1, 5, 9]];
        const LEFT: [&[usize]; 2] = [&[11, 1, 5, 15, 2, 6], &[]];
        const RIGHT: [&[usize]; 2] = [&[3, 8, 12, 7, 9, 13], &[]];
        // doBloodOverlayAux
        const AUX: [&[usize]; 2] = [
            &[0, 4, 7, 15, 3, 8, 12, 11, 1, 5, 10, 14, 9, 13, 2, 6],
            &[6, 4, 8, 10, 12, 1, 5, 9, 0],
        ];
        let blood = self.blood_intensity.borrow();
        for (id, zones) in [
            ("Front", FRONT),
            ("Rear", REAR),
            ("Left", LEFT),
            ("Right", RIGHT),
        ] {
            let intensity = f32::from(blood.get(id).copied().unwrap_or(0) as u8) / 100.0;
            for (side, zones) in zones.iter().enumerate() {
                for &z in *zones {
                    o.blood1[side][z] = intensity;
                }
            }
        }
        for (side, zones) in AUX.iter().enumerate() {
            for &z in *zones {
                o.blood2[side][z] = 1.0;
            }
        }
    }

    /// zombie.vehicles.BaseVehicle.updateLights, the zones that shine
    fn lights_overlay(
        &self,
        cx: &mut Cx,
        script: &VehicleScript,
        o: &mut Overlays,
    ) -> Result<(), Fail> {
        let on = |b: bool| if b { 1.0 } else { 0.0 };
        if self.window_lights_on.get() {
            let has = |id| self.has_item(id);
            let l = &mut o.lights[0];
            l[10] = on(has("Windshield"));
            l[14] = on(has("WindshieldRear"));
            l[2] = on(has("WindowFrontLeft"));
            l[6] = on(has("WindowMiddleLeft") | has("WindowRearLeft"));
            l[9] = on(has("WindowFrontRight"));
            l[13] = on(has("WindowMiddleRight") | has("WindowRearRight"));
        }
        let charged = self.get_battery_charge(cx)? > 0.0;
        if self.headlights_on.get() && charged {
            let l = &mut o.lights[1];
            l[4] = on(self.has_item("HeadlightRight"));
            l[8] = on(self.has_item("HeadlightLeft"));
            l[12] = on(self.has_item("HeadlightRearRight"));
            l[1] = on(self.has_item("HeadlightRearLeft"));
        }
        let mut stop = self.stoplights_on.get() && charged;
        if self.script_name.borrow().contains("Trailer") {
            let by = self.towed_by.borrow().upgrade();
            if let Some(by) = by.filter(|by| by.stoplights_on.get()) {
                stop |= by.get_battery_charge(cx)? > 0.0;
            }
        }
        o.lights[1][5] = on(stop);
        o.lights[1][9] = on(stop);
        if script.lightbar.enable && self.lightbar_lights_mode.get() != 0 && charged {
            let light = self.lightbar_light(cx.world().now_ms.get());
            o.lights[1][13] = on(light == 2);
            o.lights[1][2] = on(light == 1);
        }
        Ok(())
    }

    /// zombie.vehicles.LightbarLightsMode.set
    pub fn set_lightbar_lights_mode(&self, now_ms: i64, v: i32) {
        self.lightbar_lights_mode.set(v.clamp(0, 3));
        if (1..=3).contains(&v) {
            self.lightbar_lights_start.set(now_ms);
        }
    }

    /// zombie.vehicles.LightbarLightsMode.update and getLightTexIndex: 0 dark, 1 one side, 2 the other
    pub fn lightbar_light(&self, now_ms: i64) -> i32 {
        let d = now_ms - self.lightbar_lights_start.get();
        match self.lightbar_lights_mode.get() {
            1 => match d % 1000 {
                50..450 => 1,
                550..950 => 2,
                _ => 0,
            },
            2 => match d % 1000 {
                50..250 | 300..500 => 1,
                550..750 | 800.. => 2,
                _ => 0,
            },
            3 => match d % 300 {
                25..125 => 1,
                175..275 => 2,
                _ => 0,
            },
            _ => 0,
        }
    }

    /// zombie.core.skinnedmodel.ModelManager.addVehicle, the skin: `getTextures` when the index is out of the skins
    fn skin(&self, script: &VehicleScript) -> Skin {
        let i = usize::try_from(self.skin_index.get()).ok();
        match i.and_then(|i| script.skins.get(i)) {
            None => script.textures.clone(),
            // BaseVehicle.LoadAllVehicleTextures
            Some(skin) => {
                let mut skin = skin.clone();
                skin.copy_missing_from(&script.textures);
                skin
            }
        }
    }

    /// The vehicle for this frame. None: it has no model.
    pub fn draw(&self, cx: &mut Cx, model_of: ModelOf) -> Result<Option<VehicleDraw>, Fail> {
        let Some(script) = self.script() else {
            return Ok(None);
        };
        let Some(models) = self.update_transform(&script, model_of) else {
            return Ok(None);
        };
        let Some(polys) = self.polys(cx) else {
            return Ok(None);
        };
        let mut overlays = Overlays::default();
        self.damage_overlay(cx, &mut overlays)?;
        self.blood_overlay(&mut overlays);
        self.lights_overlay(cx, &script, &mut overlays)?;
        let transform = self.jni_transform.get();
        let (x, y, z) = self.xyz();
        let [s1, s2, s3, s4] = polys.shadow;
        let edge = |of: fn(&Vector2) -> f32| {
            let v = polys.poly.map(|p| of(&p));
            let min = v.into_iter().fold(f32::INFINITY, f32::min);
            let max = v.into_iter().fold(f32::NEG_INFINITY, f32::max);
            pz_math::fastfloor(min)..max.ceil() as i32
        };
        let under = pz_math::fastfloor(z);
        let mut squares = Vec::new();
        for sy in edge(|p| p.y) {
            for sx in edge(|p| p.x) {
                if self.is_intersecting_square(cx, sx, sy, under) {
                    squares.push([sx, sy]);
                }
            }
        }
        let mine = cx.world().player_vehicle.borrow().clone();
        let force_seen = mine.is_some_and(|v| {
            std::ptr::eq(&*v, self)
                || v.towing
                    .borrow()
                    .upgrade()
                    .is_some_and(|t| std::ptr::eq(&*t, self))
        });
        Ok(Some(VehicleDraw {
            id: self.vehicle_id.get(),
            at: [x, y, z],
            height: transform.origin.y,
            models,
            skin: self.skin(&script),
            overlays,
            rust: if script.wheels.is_empty() {
                0.0
            } else {
                self.rust.get()
            },
            paint: self.color.get(),
            shadow: [s2, s1, s4, s3],
            squares,
            local: transform.inverse(),
            offset: cx.world().offset.get(),
            force_seen,
        }))
    }
}

/// Every vehicle of the cell, as it is drawn now. `models` keeps each model script met.
pub fn draw_all(
    cx: &mut Cx,
    models: &mut HashMap<String, Option<Arc<ModelScript>>>,
) -> Result<Vec<VehicleDraw>, Fail> {
    let models = RefCell::new(models);
    let c = client(cx.s)?;
    let scripts = &shared(&c)?.scripts;
    let model_of = |name: &str| {
        if let Some(m) = models.borrow().get(name) {
            return m.clone();
        }
        let module = scripts.get_module("Base");
        let full = module.and_then(|m| scripts.resolve_model_script(m, Some(name)));
        let mut all = scripts.models.iter().flatten();
        let found = full.and_then(|full| all.find(|m| m.get_full_type() == full));
        let found = found.map(|m| Arc::new(m.clone()));
        models.borrow_mut().insert(name.into(), found.clone());
        found
    };
    let all = cx.world().vehicles.borrow().clone();
    let mut out = Vec::with_capacity(all.len());
    for v in all {
        out.extend(v.draw(cx, &model_of)?);
    }
    Ok(out)
}

//! zombie.core.skinnedmodel.model.ItemModelRenderer and WorldItemModelDrawer: the 3D model of an item on the ground, up
//! to what is given to the graphics card. Loading the files and drawing are the caller's.
//!
//! NOT PORTED: the attached parts of a weapon (`initWeaponParts`), the picture kept between frames (`WorldItemAtlas`:
//! the model is drawn each frame), the placement ghost (`ExtendedPlacementDrawer`), the highlight. The contents of a
//! fluid container are the caller's to give.
use crate::org::joml::matrix4f::Matrix4f;
use crate::org::lwjgl::util::vector::matrix4f::Matrix4f as MeshMatrix;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::LuaValue;
use crate::zombie::core::colors::Colors;
use crate::zombie::core::skinnedmodel::population::clothing_item::ClothingItem;
use crate::zombie::core::skinnedmodel::visual::item_visual::ItemVisual;
use crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemKind, ItemType};
use crate::zombie::iso::iso_grid_square::IsoGridSquare;
use crate::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager;
use crate::zombie::lua::fluid_container::fluid_of_components;
use crate::zombie::scripting::item::{Item, Value};
use crate::zombie::scripting::model_script::{ModelAttachment, ModelScript};
use crate::zombie::scripting::script_manager::ScriptManager;

/// WorldItemModelDrawer.CLIPPING_Z_OFFSET
const CLIPPING_Z_OFFSET: f32 = 0.00175;
/// WorldItemModelDrawer.CARPET_DELTA_Z
const CARPET_DELTA_Z: f32 = 0.003;
/// WorldItemModelDrawer.ROTTEN_FOOD_COLOR
const ROTTEN_FOOD_COLOR: [f32; 3] = [0.5, 0.5, 0.5];

/// `(float) (Math.PI / 180.0)`
const DEGREES: f32 = (std::f64::consts::PI / 180.0) as f32;

/// What a fluid container holds: `getFilledRatio()` and `getColor()`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fluid {
    pub filled_ratio: f32,
    pub color: [f32; 3],
}

/// FluidContainer.getFilledRatio and getColor of saved components: the colours of the fluids by their share. The
/// colour of a fluid is its script's (`ColorReference`, else `R`, `G`, `B`; Fluid.Init) unless the container saved one.
pub fn fluid_look(
    scripts: &ScriptManager,
    colors: &Colors,
    components: &[(i16, Vec<u8>)],
) -> Option<Fluid> {
    let container = fluid_of_components(components)?;
    let sum = container.fluids.iter().rev().fold(0.0f32, |s, f| s + f.1);
    let mut color = [0.0f32; 3];
    for ((name, amount), saved) in container.fluids.iter().zip(&container.colors) {
        let share = if sum > 0.0 { amount / sum } else { 0.0 };
        let of = saved.or_else(|| script_color(scripts, colors, name))?;
        for (c, of) in color.iter_mut().zip(of) {
            *c += of * share;
        }
    }
    Some(Fluid {
        filled_ratio: container.filled_ratio(),
        color: if sum > 0.0 { color } else { [1.0; 3] },
    })
}

/// zombie.scripting.objects.FluidDefinitionScript.Load, the colour alone
fn script_color(scripts: &ScriptManager, colors: &Colors, fluid: &str) -> Option<[f32; 3]> {
    let key = ("fluid".to_string(), fluid.to_string());
    let body = (scripts.module_list.iter())
        .find_map(|m| m.bodies.get(&key))?
        .last()?;
    let parsed = crate::zombie::scripting::script_parser::parse(body);
    let block = parsed.children.first()?;
    let mut color = [0.0, 0.0, 1.0];
    let mut reference = None;
    for v in &block.values {
        let value = crate::java::trim(v.get_value());
        match crate::java::trim(v.get_key()).to_lowercase().as_str() {
            "colorreference" => reference = colors.get_color_by_name(value),
            "r" => color[0] = crate::java::parse_float(value)?,
            "g" => color[1] = crate::java::parse_float(value)?,
            "b" => color[2] = crate::java::parse_float(value)?,
            _ => {}
        }
    }
    Some(reference.map_or(color, |c| [c.r, c.g, c.b]))
}

/// The model ItemModelRenderer.renderMain chooses for an item, before its mesh is known.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemModel {
    pub mesh_name: String,
    pub texture_name: String,
    pub shader_name: String,
    pub is_static: bool,
    pub tint: [f32; 3],
    pub hue: f32,
    pub blood_level: f32,
    pub fluid: Option<Fluid>,
    /// Whether the TINT texture beside the model's one is asked for: only for a `WorldStaticModel`.
    pub world_static: bool,
    /// `cullFace`: the OpenGL face, 0 and -1 for none.
    pub cull_face: i32,
    /// `angle`, in degrees
    pub angle: [f32; 3],
    weapon_fix: bool,
    attachment: Attached,
    scale: f32,
    world_scale: f32,
}

#[derive(Clone, Debug, PartialEq)]
enum Attached {
    None,
    World(ModelAttachment),
    /// a hat without a model script: laid down by its own mesh
    Head,
}

fn text<'a>(script: &'a Item, field: &str) -> Option<&'a str> {
    match script.get(field) {
        Some(Value::Str(Some(v))) => Some(v.as_str()),
        _ => None,
    }
}

/// The entry of a `;` list of the script that is not in the fields (`WeaponSpritesByIndex`...), and whether it has one.
fn by_index<'a>(script: &'a Item, key: &str, index: i32) -> (bool, Option<&'a str>) {
    let Some((_, list)) = script.unported.iter().rev().find(|(k, _)| k == key) else {
        return (false, None);
    };
    let entry = usize::try_from(index)
        .ok()
        .and_then(|i| list.split(';').nth(i))
        .map(crate::java::trim);
    (true, entry)
}

fn mod_data<'a>(item: &'a InventoryItem, key: &str) -> Option<&'a str> {
    match item.table.as_ref()?.rawget(&LuaValue::String(key.into())) {
        Some(LuaValue::String(s)) => Some(s),
        _ => None,
    }
}

/// zombie.inventory.InventoryItem.getWorldStaticItem. `Flatpack` is compared by identity in the original (interned
/// strings of Lua code are the same object).
pub fn get_world_static_item<'a>(item: &'a InventoryItem, script: &'a Item) -> Option<&'a str> {
    if mod_data(item, "Flatpack") == Some("true") {
        return Some("Flatpack");
    }
    mod_data(item, "worldStaticModel")
        .or_else(|| by_index(script, "worldstaticmodelsbyindex", item.model_index).1)
        .or_else(|| text(script, "worldStaticModel"))
}

/// zombie.inventory.types.HandWeapon.getStaticModel
fn get_static_model<'a>(item: &InventoryItem, script: &'a Item) -> Option<&'a str> {
    if item.model_index != -1 {
        if let (true, model) = by_index(script, "weaponspritesbyindex", item.model_index) {
            return model;
        }
    }
    text(script, "staticModel").or_else(|| text(script, "weaponSprite"))
}

/// zombie.core.skinnedmodel.model.ItemModelRenderer.itemHasModel, of a HandWeapon
pub fn weapon_has_model(scripts: &ScriptManager, item: &InventoryItem, script: &Item) -> bool {
    let world = get_world_static_item(item, script).filter(|n| !n.is_empty());
    world
        .or_else(|| get_static_model(item, script))
        .is_some_and(|name| scripts.get_model_script(name).is_some())
}

fn is_clothing(item: &InventoryItem) -> bool {
    matches!(
        item.item_type,
        ItemType::Clothing | ItemType::AlarmClockClothing
    )
}

/// The clothing branch's condition: worn on the head, with a look, and no cosmetic but for the eyes.
fn on_head(script: &Item, clothing: Option<&ClothingItem>, visual: Option<&ItemVisual>) -> bool {
    let cosmetic = matches!(script.get("cosmetic"), Some(Value::Bool(true)));
    let eyes = || {
        let at = script
            .unported
            .iter()
            .rev()
            .find(|(k, _)| k == "bodylocation");
        at.is_some_and(|(_, l)| {
            let l = l.trim();
            l.strip_prefix("base:")
                .unwrap_or(l)
                .eq_ignore_ascii_case("eyes")
        })
    };
    visual.is_some()
        && clothing
            .and_then(|c| c.attach_bone.as_deref())
            .is_some_and(|b| b.eq_ignore_ascii_case("Bip01_Head"))
        && (!cosmetic || eyes())
}

/// zombie.core.skinnedmodel.model.ItemModelRenderer.renderMain: the model an item on the ground is drawn with; None
/// (`NoModel`) for one drawn as a picture. `clothing`: `item.getClothingItem()`.
pub fn choose(
    scripts: &ScriptManager,
    item: &InventoryItem,
    script: &Item,
    clothing: Option<&ClothingItem>,
    fluid: Option<Fluid>,
) -> Option<ItemModel> {
    let model = |name: &str| scripts.get_model_script(name);
    let color = [item.color_red, item.color_green, item.color_blue];
    let angle = [
        item.world_x_rotation,
        item.world_z_rotation,
        item.world_y_rotation,
    ];
    let from_script = |m: &ModelScript, texture: Option<&str>| {
        Some(ItemModel {
            mesh_name: m.mesh_name.clone()?,
            texture_name: texture?.to_string(),
            shader_name: m.get_shader_name().to_string(),
            is_static: m.is_static,
            tint: color,
            hue: 1.0,
            blood_level: 0.0,
            fluid,
            world_static: true,
            cull_face: m.cull_face,
            angle,
            weapon_fix: false,
            attachment: m
                .get_attachment_by_id("world")
                .map_or(Attached::None, |a| Attached::World(a.clone())),
            scale: m.scale,
            world_scale: item.world_scale,
        })
    };
    if let Some(name) = get_world_static_item(item, script).filter(|n| !n.is_empty()) {
        let mut chosen = model(name)?;
        let mut tint = color;
        if fluid.is_some_and(|f| f.filled_ratio > 0.5) {
            chosen = model(&format!("{name}_Fluid")).unwrap_or(chosen);
        }
        if let ItemKind::Food(food) = &item.kind {
            if food.cooked {
                chosen = model(&format!("{name}Cooked")).unwrap_or(chosen);
            }
            if food.burnt {
                chosen = model(&format!("{name}Burnt")).unwrap_or(chosen);
            }
            if food.age >= food.off_age_max as f32 {
                match model(&format!("{name}Rotten")) {
                    Some(rotten) => chosen = rotten,
                    None => tint = ROTTEN_FOOD_COLOR,
                }
            }
        }
        let mut texture = chosen.get_texture_name();
        if is_clothing(item) || clothing.is_some() {
            // InventoryItem.getVisual makes one for an item that has none yet
            let none = ItemVisual::default();
            let (clothing, visual) = (clothing?, item.visual.as_ref().unwrap_or(&none));
            let base = pick(&clothing.base_textures, visual.base_texture);
            let choice = pick(&clothing.texture_choices, visual.texture_choice);
            texture =
                chosen
                    .texture_name
                    .as_deref()
                    .or(match clothing.texture_choices.is_empty() {
                        true => base,
                        false => choice,
                    });
            if !item.custom_color {
                tint = get_tint(clothing, visual);
            }
        }
        return Some(ItemModel {
            tint,
            ..from_script(chosen, texture)?
        });
    }
    if is_clothing(item) {
        let visual = item.visual.as_ref();
        if !on_head(script, clothing, visual) {
            return None;
        }
        let (clothing, visual) = (clothing?, visual?);
        let mesh = clothing.male_model.as_deref();
        return Some(ItemModel {
            mesh_name: mesh.filter(|m| !m.trim().is_empty())?.to_string(),
            texture_name: pick(&clothing.texture_choices, visual.texture_choice)?.to_string(),
            shader_name: clothing.shader.clone().unwrap_or_default(),
            is_static: clothing.is_static,
            // ItemVisual.getTint asks the item first
            tint: match item.custom_color {
                true => [item.col[0], item.col[1], item.col[2]],
                false => get_tint(clothing, visual),
            },
            // ItemVisual.getHue
            hue: match clothing.allow_random_hue && visual.hue.is_finite() {
                true => visual.hue,
                false => 0.0,
            },
            blood_level: 0.0,
            fluid: None,
            world_static: false,
            cull_face: -1,
            angle,
            weapon_fix: false,
            attachment: Attached::Head,
            scale: 1.0,
            world_scale: 1.0,
        });
    }
    let ItemKind::Weapon(weapon) = &item.kind else {
        return None;
    };
    let chosen = model(get_static_model(item, script)?)?;
    Some(ItemModel {
        blood_level: weapon.blood_level,
        fluid: None,
        world_static: false,
        weapon_fix: true,
        ..from_script(chosen, chosen.get_texture_name())?
    })
}

/// ItemVisual.getTextureChoice, getBaseTexture. PLACEHOLDER: a choice not made yet is drawn from `OutfitRNG` there; here
/// it is the first one.
fn pick(textures: &[String], index: i32) -> Option<&str> {
    usize::try_from(index)
        .ok()
        .and_then(|i| textures.get(i))
        .or_else(|| textures.first())
        .map(String::as_str)
}

/// ItemVisual.getTint, for an item without a colour of its own. PLACEHOLDER: as `pick`, a tint not drawn yet is white.
fn get_tint(clothing: &ClothingItem, visual: &ItemVisual) -> [f32; 3] {
    match visual.tint {
        Some(t) if clothing.allow_random_tint => t.map(|c| c as f32 / 255.0),
        _ => [1.0; 3],
    }
}

/// ModelInstanceRenderData.makeAttachmentTransform
fn make_attachment_transform(a: &ModelAttachment) -> Matrix4f {
    let mut m = translation(a.offset);
    let [x, y, z] = a.rotate;
    m.rotate_xyz(x * DEGREES, y * DEGREES, z * DEGREES);
    scale(&mut m, a.scale);
    m
}

/// org.joml.Matrix4f.translation: the identity moved, properties 26 (affine, translation, orthonormal).
fn translation([x, y, z]: [f32; 3]) -> Matrix4f {
    Matrix4f {
        m30: x,
        m31: y,
        m32: z,
        properties: 26,
        ..Matrix4f::default()
    }
}

/// org.joml.Matrix4f.scale(float): the first three columns; the result is affine if it was, and orthonormal only if it
/// was and the scale is 1 (then `invert` takes the formula of a rotation).
fn scale(m: &mut Matrix4f, s: f32) {
    for v in [
        &mut m.m00, &mut m.m01, &mut m.m02, &mut m.m03, &mut m.m10, &mut m.m11, &mut m.m12,
        &mut m.m13, &mut m.m20, &mut m.m21, &mut m.m22, &mut m.m23,
    ] {
        *v *= s;
    }
    m.properties &= if s.abs() == 1.0 { 2 | 16 } else { 2 };
}

impl ItemModel {
    /// zombie.core.skinnedmodel.model.ItemModelRenderer.init and the scales renderMain adds: the `transform` of the
    /// mesh. `min_x`: `model.mesh.minXyz.x`, `mesh`: `model.mesh.transform`.
    pub fn transform(&self, min_x: f32, mesh: Option<&MeshMatrix>) -> Matrix4f {
        use std::f32::consts::{FRAC_PI_2, PI};
        let mut transform = Matrix4f::default();
        if self.weapon_fix {
            transform.rotate_xyz(0.0, PI, FRAC_PI_2);
        }
        let attachment = match &self.attachment {
            Attached::None => None,
            Attached::World(a) => Some(make_attachment_transform(a)),
            Attached::Head => {
                let mut m = translation([min_x, 0.0, 0.0]);
                m.rotate_xyz(FRAC_PI_2, 0.0, -FRAC_PI_2);
                Some(m)
            }
        };
        if let Some(mut a) = attachment {
            a.invert();
            transform.mul(&a);
        }
        // ModelInstanceRenderData.postMultiplyMeshTransform: the LWJGL matrix, transposed
        if let Some(m) = mesh {
            transform.mul(&Matrix4f {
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
            });
        }
        if self.scale != 1.0 {
            scale(&mut transform, self.scale);
        }
        if self.world_scale != 1.0 {
            scale(&mut transform, self.world_scale);
        }
        transform
    }

    /// The direction of the one light of ItemModelRenderer.renderModel, in the space of `transform`.
    pub fn light_direction(&self) -> [f32; 3] {
        // org.joml.Vector3f(0, 5, -2).rotateY(toRadians(angle.y)); Shader.setLight negates its x (y and z change place
        // on the way in and back)
        let angle = f64::from(self.angle[1]).to_radians() as f32;
        let (sin, cos) = angle.sin_cos();
        [2.0 * sin, 5.0, -2.0 * cos]
    }
}

/// The height WorldItemModelDrawer.renderMain draws a model at, for an item at `z`.
pub fn adjusted_z(z: f32, on_carpet: bool) -> f32 {
    let mut adjusted = CLIPPING_Z_OFFSET;
    if on_carpet {
        adjusted += CARPET_DELTA_Z;
    }
    z + adjusted
}

/// zombie.iso.objects.IsoWorldInventoryObject.getSurfaceAlpha: an item on a piece of furniture fades with it. `alpha`: the
/// opacity of an object of the square, by its index.
pub fn get_surface_alpha(
    square: &IsoGridSquare,
    sprites: &IsoSpriteManager,
    alias: &TilePropertyAliasMap,
    zoff: f32,
    alpha: impl Fn(usize) -> f32,
) -> f32 {
    let mut out = 1.0f32;
    if zoff > 0.01 {
        let mut has_surface = false;
        for (i, object) in square.objects.iter().enumerate() {
            // IsoObject.getSurfaceOffsetNoTable
            let props = object.sprite.map(|s| &sprites.sprite(s).properties);
            let offset = props.map_or(0.0, |p| {
                p.get_surface(alias) as f32
                    + object.render_y_offset
                    + p.get_item_height(alias) as f32
            });
            if offset > 0.0 && !props.is_some_and(|p| p.is_surface_offset(alias)) {
                if !has_surface {
                    has_surface = true;
                    out = 0.0;
                }
                out = out.max(alpha(i));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(attachment: Attached) -> ItemModel {
        ItemModel {
            mesh_name: String::new(),
            texture_name: String::new(),
            shader_name: String::new(),
            is_static: true,
            tint: [1.0; 3],
            hue: 1.0,
            blood_level: 0.0,
            fluid: None,
            world_static: true,
            cull_face: -1,
            angle: [0.0; 3],
            weapon_fix: false,
            attachment,
            scale: 1.0,
            world_scale: 1.0,
        }
    }

    /// The `world` attachment is the point of the model that lies on the ground: it lands on the origin.
    #[test]
    fn the_world_attachment_lands_on_the_origin() {
        let at = ModelAttachment {
            id: "world".into(),
            offset: [0.1, -0.2, 0.3],
            rotate: [90.0, 20.0, 0.0],
            scale: 1.0,
            bone: None,
        };
        let mut m = model(Attached::World(at));
        m.scale = 2.0;
        let t = m.transform(0.0, None);
        // the scale is applied to the mesh first: the attachment at half its offset
        let p = [0.05, -0.1, 0.15];
        for (r, d) in [
            ([t.m00, t.m10, t.m20], t.m30),
            ([t.m01, t.m11, t.m21], t.m31),
            ([t.m02, t.m12, t.m22], t.m32),
        ] {
            let v: f32 = r.iter().zip(p).map(|(a, b)| a * b).sum();
            assert!((v + d).abs() < 1e-5, "{}", v + d);
        }
    }

    /// The light stays above whatever way the item is turned.
    #[test]
    fn the_light_turns_with_the_item() {
        let mut m = model(Attached::None);
        assert_eq!(m.light_direction(), [0.0, 5.0, -2.0]);
        m.angle[1] = 90.0;
        let d = m.light_direction();
        assert!((d[0] - 2.0).abs() < 1e-5 && d[1] == 5.0 && d[2].abs() < 1e-5);
    }
}

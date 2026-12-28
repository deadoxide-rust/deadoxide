//! Ordinary held models: ModelManager.addStaticForcedTex and
//! AnimatedModelInstanceRenderData.transformToParent. The caller selects the
//! original eligible hand item and handles action overrides, hide flags,
//! replacement masks and duplicate item identity.
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use zomboid_engine::zombie::modding::loaded_mods;
use zomboid_engine::{
    native::assimp,
    org::lwjgl::util::vector::matrix4f::Matrix4f,
    zombie::{
        core::skinnedmodel::{
            animation::pose::SkeletonPose,
            model::{
                jassimp::{
                    processed_ai_scene::{ProcessedAiScene, ProcessedAiSceneParams},
                    LoadMode,
                },
                skinning_data::SkinningData,
                vertex_buffer_object::VertexArray,
            },
            population::clothing_item::ClothingItem,
            visual::item_visual::ItemVisual,
        },
        inventory::runtime::item::LiveItem,
        scripting::{
            item::{Item, Value},
            model_script::ModelScript,
            script_manager::ScriptManager,
            script_parser::{self, Block},
        },
        util::pz_xml_util::parse_xml,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hand {
    Primary,
    Secondary,
}
impl Hand {
    pub fn bone(self) -> &'static str {
        match self {
            Self::Primary => "Bip01_Prop1",
            Self::Secondary => "Bip01_Prop2",
        }
    }
}

/// HandWeapon.getStaticModel: the live model index takes precedence over
/// staticModel and weaponSprite. The factory already selects this index.
fn held_model_name(script: &Item, index: i32) -> Result<&str, String> {
    if index != -1 {
        if let Some((_, list)) = script
            .unported
            .iter()
            .rev()
            .find(|(k, _)| k == "weaponspritesbyindex")
        {
            return usize::try_from(index)
                .ok()
                .and_then(|i| zomboid_engine::java::split_char(list, ';').get(i).copied())
                .map(zomboid_engine::java::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    format!(
                        "{}: invalid WeaponSpritesByIndex index {index}",
                        script.full_name()
                    )
                });
        }
    }
    let field = |name| match script.get(name) {
        Some(Value::Str(Some(v))) => Some(v.as_str()),
        _ => None,
    };
    field("staticModel")
        .or_else(|| field("weaponSprite"))
        .ok_or_else(|| {
            format!(
                "{}: weapon model missing (index {index})",
                script.full_name()
            )
        })
}

#[derive(Clone, Debug)]
struct Attachment {
    bone: Option<String>,
    matrix: Matrix4f,
}

#[derive(Clone, Debug)]
pub(super) struct RigidBinding {
    bone: String,
    local: Matrix4f,
}

#[derive(Clone, Debug)]
pub(super) enum EquipmentBinding {
    Rigid(RigidBinding),
    Skinned(std::sync::Arc<SkinningData>),
}

impl RigidBinding {
    pub(super) fn matrix(
        &self,
        pose: &SkeletonPose,
        skin: &SkinningData,
    ) -> Result<Matrix4f, String> {
        let index = skin
            .bone_indices
            .get(&self.bone)
            .copied()
            .ok_or_else(|| format!("equipment attachment bone missing: {}", self.bone))?;
        let bone = pose
            .model_transforms
            .get(index as usize)
            .ok_or("equipment pose bone missing")?;
        Ok(compose(bone, &self.local))
    }
}

/// A mesh as ModelMesh holds it.
pub(crate) struct StaticMesh {
    pub vertices: VertexArray,
    pub elements: Vec<i32>,
    pub transform: Option<Matrix4f>,
    pub min_x: f32,
}

/// CPU assets; uploaded only when the caller changes the effective loadout.
#[derive(Clone)]
pub struct EquipmentVisual {
    pub(super) vertices: std::sync::Arc<VertexArray>,
    pub(super) elements: std::sync::Arc<[i32]>,
    pub(super) rgba: Vec<u8>,
    pub(super) size: (u32, u32),
    pub(super) binding: EquipmentBinding,
}

/// The engine's LWJGL field layout represents row-vector transforms; its
/// mul(local,parent) corresponds to conventional parent * local as used by
/// the CPU vertex transform and the original transposed JOML render matrix.
fn compose(parent: &Matrix4f, local: &Matrix4f) -> Matrix4f {
    Matrix4f::mul(local, parent)
}

fn scaling(s: f32) -> Matrix4f {
    Matrix4f {
        m00: s,
        m11: s,
        m22: s,
        ..Matrix4f::new()
    }
}

fn attachment_matrix(offset: [f32; 3], rotate: [f32; 3], scale: f32) -> Matrix4f {
    // ModelInstanceRenderData.makeAttachmentTransform: translation,
    // JOML rotateXYZ (Rx * Ry * Rz), then uniform scale.
    let [x, y, z] = rotate.map(|d| d * (std::f64::consts::PI / 180.0) as f32);
    let ((sx, cx), (sy, cy), (sz, cz)) = (x.sin_cos(), y.sin_cos(), z.sin_cos());
    let rx = Matrix4f {
        m11: cx,
        m12: -sx,
        m21: sx,
        m22: cx,
        ..Matrix4f::new()
    };
    let ry = Matrix4f {
        m00: cy,
        m02: sy,
        m20: -sy,
        m22: cy,
        ..Matrix4f::new()
    };
    let rz = Matrix4f {
        m00: cz,
        m01: -sz,
        m10: sz,
        m11: cz,
        ..Matrix4f::new()
    };
    let translation = Matrix4f {
        m03: offset[0],
        m13: offset[1],
        m23: offset[2],
        ..Matrix4f::new()
    };
    compose(
        &compose(&compose(&compose(&translation, &rx), &ry), &rz),
        &scaling(scale),
    )
}

fn attachment(block: &Block) -> Result<Attachment, String> {
    let value = |key| block.get_value(key).map(|v| v.get_value().trim());
    let vec3 = |key| -> Result<[f32; 3], String> {
        let Some(value) = value(key) else {
            return Ok([0.; 3]);
        };
        let fields = value
            .split_whitespace()
            .map(str::parse::<f32>)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("attachment {key}: {e}"))?;
        fields
            .try_into()
            .map_err(|_| format!("attachment {key}: expected three numbers"))
    };
    let offset = vec3("offset")?;
    let rotation = vec3("rotate")?;
    let scale = value("scale")
        .map(str::parse::<f32>)
        .transpose()
        .map_err(|e| e.to_string())?
        .unwrap_or(1.);
    if offset.iter().chain(rotation.iter()).any(|f| !f.is_finite())
        || !scale.is_finite()
        || scale <= 0.
    {
        return Err("invalid attachment transform".into());
    }
    Ok(Attachment {
        bone: value("bone").filter(|v| !v.is_empty()).map(str::to_owned),
        matrix: attachment_matrix(offset, rotation, scale),
    })
}

/// Only the script fields discarded by ModelScript::load are recovered here.
/// Keep exact full model names and reject ambiguous definitions instead of
/// selecting a random duplicate. No changes to the engine script manager.
pub struct EquipmentAssetLoader {
    root: PathBuf,
    body: String,
    female: bool,
    models: Arc<ModelScripts>,
}

/// The `model` blocks of `media/scripts` by full name.
type ModelScripts = HashMap<String, Vec<Block>>;
/// The game folder, the ids of the mods loaded over it, and their models.
type HeldScripts = (PathBuf, Vec<String>, Arc<ModelScripts>);
/// The last folder's, read once for every loader of the process (they are immutable game files).
static MODEL_SCRIPTS: Mutex<Option<HeldScripts>> = Mutex::new(None);

fn script_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    for entry in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        if kind.is_dir() {
            script_files(&entry.path(), out)?;
        } else if kind.is_file()
            && entry
                .path()
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("txt"))
        {
            out.push(entry.path());
        }
    }
    Ok(())
}

/// The file of a model script's mesh, and the mesh to take from it (`file|mesh`)
pub(crate) fn mesh_path(root: &Path, name: &str) -> Result<(PathBuf, Option<String>), String> {
    let (raw, selection) = name
        .split_once('|')
        .map_or((name, None), |(a, b)| (a, Some(b.to_owned())));
    let raw = raw.strip_prefix("x:").unwrap_or(raw);
    let media = if raw.starts_with("media/") {
        raw.to_owned()
    } else {
        format!("media/models_X/{raw}")
    };
    if raw.contains('.') || raw.starts_with("media/") {
        if let Ok(path) = asset_path(root, &media) {
            return Ok((path, selection));
        }
    }
    for ext in ["fbx", "glb", "x"] {
        if let Ok(path) = asset_path(root, &format!("{media}.{ext}")) {
            return Ok((path, selection));
        }
    }
    Err(format!("unsupported or missing equipment mesh {name}"))
}

pub(crate) fn asset_path(root: &Path, relative: &str) -> Result<PathBuf, String> {
    if let Some(of_mod) = loaded_mods::of(root).file(relative) {
        return Ok(of_mod.into());
    }
    let mut path = root.to_path_buf();
    for component in relative.replace('\\', "/").split('/') {
        if component.is_empty() || component == "." || component == ".." || component.contains(':')
        {
            return Err(format!("invalid equipment asset path {relative:?}"));
        }
        let direct = path.join(component);
        if direct.exists() {
            path = direct;
            continue;
        }
        let mut found = None;
        for entry in std::fs::read_dir(&path).map_err(|e| format!("{}: {e}", path.display()))? {
            let entry = entry.map_err(|e| e.to_string())?;
            if entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(component)
                && found.replace(entry.path()).is_some()
            {
                return Err(format!("ambiguous equipment path {relative}"));
            }
        }
        path = found.ok_or_else(|| format!("equipment asset not found: {relative}"))?;
    }
    Ok(path)
}

impl EquipmentAssetLoader {
    /// ModelInstance.getAttachmentWorldPosition uses parentBone model
    /// transform and the script muzzle attachment (not the render mesh).
    pub(crate) fn live_muzzle(
        &self,
        scripts: &ScriptManager,
        item: &LiveItem,
        pose: &SkeletonPose,
        skin: &SkinningData,
        position: [f32; 3],
        angle: f32,
    ) -> Result<([f32; 3], [f32; 3]), String> {
        let script = scripts
            .items
            .get(item.script)
            .ok_or("missing muzzle item script")?;
        let name = held_model_name(script, item.model_index)?;
        let module = scripts
            .get_module(&script.module)
            .ok_or("missing muzzle module")?;
        let full = scripts
            .resolve_model_script(module, Some(name))
            .ok_or("missing muzzle model script")?;
        let muzzle = self
            .named_attachment(&full, "muzzle")?
            .ok_or("missing actual muzzle attachment")?;
        if muzzle.bone.is_some() {
            return Err("unsupported bone-bound muzzle".into());
        }
        let index = skin
            .bone_indices
            .get(Hand::Primary.bone())
            .ok_or("missing weapon Prop1 bone")?;
        let bone = pose
            .model_transforms
            .get(*index as usize)
            .ok_or("missing animated Prop1")?;
        let m = compose(bone, &muzzle.matrix);
        // Model.vectorToWorldCoords. BallisticRay projects this raw
        // attachment position onto the character plane exactly once.
        let transform = |v: [f32; 3]| {
            let (sin, cos) = f64::from(angle).sin_cos();
            let (x, z) = (-f64::from(v[0]), f64::from(v[2]));
            [
                (x * cos - z * sin) as f32 * 1.5,
                (x * sin + z * cos) as f32 * 1.5,
                v[1] * 0.61237234,
            ]
        };
        let origin = transform([m.m03, m.m13, m.m23]);
        let mut direction = transform([m.m02, m.m12, m.m22]);
        let len = direction.iter().map(|v| v * v).sum::<f32>().sqrt();
        if !len.is_finite() || len <= 0.0 {
            return Err("invalid animated muzzle direction".into());
        }
        for v in &mut direction {
            *v /= len;
        }
        let start = std::array::from_fn(|i| position[i] + origin[i]);
        Ok((start, direction))
    }

    pub fn load_live_held(
        &self,
        scripts: &ScriptManager,
        item: &LiveItem,
        hand: Hand,
    ) -> Result<EquipmentVisual, String> {
        let script = scripts
            .items
            .get(item.script)
            .ok_or("held item script missing")?;
        let name = held_model_name(script, item.model_index)?;
        self.load_named_held(scripts, &script.module, name, hand)
    }

    /// The model script `name` as `module` sees it, in a hand.
    pub fn load_named_held(
        &self,
        scripts: &ScriptManager,
        module: &str,
        name: &str,
        hand: Hand,
    ) -> Result<EquipmentVisual, String> {
        self.load_named_attached(scripts, module, name, hand.bone())
    }

    /// The model script `name` as `module` sees it, at an attachment of the body (`rifle_back`, `belt_left`) or at a
    /// hand's bone.
    pub fn load_named_attached(
        &self,
        scripts: &ScriptManager,
        module: &str,
        name: &str,
        place: &str,
    ) -> Result<EquipmentVisual, String> {
        let at = scripts.get_module(module).ok_or("weapon module missing")?;
        let full = scripts
            .resolve_model_script(at, Some(name))
            .ok_or_else(|| format!("{module}: held model {name} unresolved"))?;
        let model = scripts
            .models
            .iter()
            .flatten()
            .find(|m| m.get_full_type() == full)
            .ok_or_else(|| format!("{module}: model script {full} unavailable"))?;
        self.load_held(model, place)
    }

    fn model_scripts(root: &Path) -> Result<Arc<ModelScripts>, String> {
        let mut held = MODEL_SCRIPTS.lock().unwrap_or_else(|p| p.into_inner());
        let mods = loaded_mods::of(root);
        let same = |h: &&HeldScripts| h.0 == root && h.1 == mods.ids;
        if let Some((_, _, models)) = held.as_ref().filter(same) {
            return Ok(models.clone());
        }
        let mut files = Vec::new();
        script_files(&root.join("media/scripts"), &mut files)?;
        files.sort();
        // the loaded mods' after them; one of the path of a file already there takes its place
        let of_mods = mods.files_by_mod("media/scripts/", ".txt");
        for mut list in of_mods {
            list.sort_unstable();
            for rel in list {
                let file = mods.path(root, rel);
                let known = files.iter().position(|p| {
                    let of_game = p.strip_prefix(root).unwrap_or(p).to_string_lossy();
                    p == &file || of_game.replace('\\', "/").eq_ignore_ascii_case(rel)
                });
                match known {
                    Some(i) => files[i] = file,
                    None => files.push(file),
                }
            }
        }
        let mut models = ModelScripts::new();
        for path in files {
            let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let source = String::from_utf8_lossy(&bytes);
            if !source.contains("model") {
                continue;
            }
            let parsed = script_parser::parse(&script_parser::strip_comments(&source));
            for module in parsed.children.into_iter().filter(|b| b.r#type == "module") {
                let Some(name) = module.id else {
                    continue;
                };
                for model in module.children.into_iter().filter(|b| b.r#type == "model") {
                    if let Some(id) = &model.id {
                        models
                            .entry(format!("{name}.{id}"))
                            .or_default()
                            .push(model);
                    }
                }
            }
        }
        let models = Arc::new(models);
        *held = Some((root.to_owned(), mods.ids.clone(), models.clone()));
        Ok(models)
    }

    pub fn new(root: &Path, female: bool) -> Result<Self, String> {
        let body = if female {
            "Base.FemaleBody"
        } else {
            "Base.MaleBody"
        }
        .to_owned();
        let loader = Self {
            root: root.to_owned(),
            body,
            female,
            models: Self::model_scripts(root)?,
        };
        loader.model(&loader.body)?;
        Ok(loader)
    }

    fn model(&self, name: &str) -> Result<&Block, String> {
        let models = self
            .models
            .get(name)
            .ok_or_else(|| format!("equipment model script not found: {name}"))?;
        if models.len() != 1 {
            return Err(format!("ambiguous equipment model script: {name}"));
        }
        Ok(&models[0])
    }

    fn named_attachment(&self, model: &str, name: &str) -> Result<Option<Attachment>, String> {
        let mut found = None;
        for b in &self.model(model)?.children {
            if b.r#type == "attachment" && b.id.as_deref() == Some(name) {
                if found.is_some() {
                    return Err(format!("duplicate equipment attachment {model}.{name}"));
                }
                found = Some(attachment(b)?);
            }
        }
        Ok(found)
    }

    /// The mesh `name` of an unskinned model, and its `minXyz.x`.
    pub(crate) fn load_static_mesh(&self, name: &str) -> Result<StaticMesh, String> {
        let (path, selection) = mesh_path(&self.root, name)?;
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let imported = assimp::import_file(&path.to_string_lossy(), &bytes, "mesh")?;
        let mut params = ProcessedAiSceneParams::create(&imported);
        params.mode = LoadMode::StaticMesh;
        params.mesh_name = selection;
        let mut processed = ProcessedAiScene::process(&params)?;
        let mesh = processed.static_meshes.pop().ok_or("no static mesh")?;
        Ok(StaticMesh {
            min_x: mesh.min_xyz[0],
            vertices: mesh.vertices_unskinned,
            elements: mesh.elements,
            transform: mesh.transform,
        })
    }

    /// The caller must supply the resolved original ModelScript, not a UI
    /// icon or WorldStaticModel. Only the ordinary basicEffect static path.
    pub fn load_held(&self, model: &ModelScript, place: &str) -> Result<EquipmentVisual, String> {
        if !model.enabled
            || !model.is_static
            || !model.scale.is_finite()
            || model.scale <= 0.
            || model
                .shader_name
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty() && s != "basicEffect")
        {
            return Err(format!("unsupported held model {}", model.get_full_type()));
        }
        let name = model
            .mesh_name
            .as_deref()
            .filter(|n| !n.trim().is_empty())
            .ok_or("held model has no mesh")?;
        let texture = model
            .texture_name
            .as_deref()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or(name);
        let (path, selection) = mesh_path(&self.root, name)?;
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let imported = assimp::import_file(&path.to_string_lossy(), &bytes, "mesh")?;
        let mut params = ProcessedAiSceneParams::create(&imported);
        params.mode = LoadMode::StaticMesh;
        params.mesh_name = selection;
        let mut processed = ProcessedAiScene::process(&params)?;
        let mesh = processed.static_meshes.pop().ok_or("no actual held mesh")?;
        if !processed.static_meshes.is_empty() {
            return Err("multiple held meshes unsupported".into());
        }
        let texture = asset_path(&self.root, &format!("media/textures/{texture}.png"))?;
        let bytes = std::fs::read(&texture).map_err(|e| format!("{}: {e}", texture.display()))?;
        let (rgba, w, h) = zomboid_content::atlas::decode_png(&bytes)?;
        // Body attachment overrides the implicit Prop bone. The held item's
        // self attachment (if present) is multiplied, not inverted: original
        // invertAttachmentSelfTransform defaults to false.
        let parent = self.named_attachment(&self.body, place)?;
        let self_attachment = self.named_attachment(&model.get_full_type(), place)?;
        let bone = parent
            .as_ref()
            .and_then(|a| a.bone.clone())
            .unwrap_or_else(|| place.to_owned());
        let mut local = parent.map_or_else(Matrix4f::new, |a| a.matrix);
        if let Some(a) = self_attachment {
            local = compose(&local, &a.matrix);
        }
        if let Some(m) = mesh.transform {
            local = compose(&local, &m);
        }
        local = compose(&local, &scaling(model.scale));
        Ok(EquipmentVisual {
            vertices: mesh.vertices_unskinned.into(),
            elements: mesh.elements.into(),
            rgba,
            size: (w, h),
            binding: EquipmentBinding::Rigid(RigidBinding { bone, local }),
        })
    }

    /// Original OutfitManager clothing XML, without changing OutfitRNG.
    pub fn load_clothing_item(&self, name: &str) -> Result<ClothingItem, String> {
        if name.is_empty() || name.contains(['/', '\\', ':', '.']) {
            return Err(format!("invalid clothing item name {name:?}"));
        }
        let path = asset_path(
            &self.root,
            &format!("media/clothing/clothingItems/{name}.xml"),
        )?;
        ClothingItem::from_xml(&parse_xml(&path)?)
    }

    /// Resolve an XML-provided Human hair/beard model and texture to the existing skinned equipment path.
    pub fn load_menu_feature(
        &self,
        model: &str,
        texture: &str,
        tint: [u8; 3],
        skinning: &SkinningData,
    ) -> Result<EquipmentVisual, String> {
        let placeholder = ClothingItem::default();
        let visual = self.load_worn_geometry(&placeholder, model, skinning)?;
        let (mut rgba, w, h) = self.load_menu_texture(texture)?;
        tint_texture(&mut rgba, tint);
        Ok(visual.with_texture(rgba, (w, h)))
    }

    fn load_menu_texture(&self, name: &str) -> Result<(Vec<u8>, u32, u32), String> {
        let path = asset_path(&self.root, &format!("media/textures/{name}.png"))?;
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        zomboid_content::atlas::decode_png(&bytes)
    }

    /// PopTemplateManager.addClothingItem: actual gendered model and texture,
    /// either rigid attached to the specified bone or skinned to the Human
    /// animation skeleton. Only clean, unmasked models with neutral colors
    /// are supported; texture-only clothes or smart compositing are not.
    pub fn load_worn(
        &self,
        clothing: &ClothingItem,
        visual: &ItemVisual,
        skinning: &SkinningData,
    ) -> Result<EquipmentVisual, String> {
        let dirty = [
            visual.blood,
            visual.dirt,
            visual.holes,
            visual.basic_patches,
            visual.denim_patches,
            visual.leather_patches,
        ]
        .iter()
        .flatten()
        .any(|parts| parts.iter().any(|&p| p != 0));
        if clothing.failed
            || !clothing.masks.is_empty()
            || clothing.masks_folder.as_deref() != Some("none")
            || !clothing.base_textures.is_empty()
            || clothing
                .decal_group
                .as_deref()
                .is_some_and(|s| !s.is_empty())
            || clothing
                .hat_category
                .as_deref()
                .is_some_and(|s| !s.is_empty())
            || clothing.allow_random_hue
            || clothing.allow_random_tint
            || dirty
            || visual.decal.as_deref().is_some_and(|s| !s.is_empty())
            || !visual.alternate_model_name.is_empty()
            || visual.tint.is_some_and(|t| t != [255; 3])
            || (visual.hue.is_finite() && visual.hue != 0.)
            || clothing
                .shader
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty() && s != "basicEffect")
        {
            return Err("unsupported worn item texture composition, mask, variant or tint".into());
        }
        let name = if self.female {
            &clothing.female_model
        } else {
            &clothing.male_model
        };
        let name = name
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .ok_or("worn item has no actual model")?;
        let texture = match clothing.texture_choices.as_slice() {
            [only] if visual.texture_choice <= 0 => only,
            choices => choices
                .get(
                    usize::try_from(visual.texture_choice)
                        .map_err(|_| "worn item requires resolved texture choice")?,
                )
                .ok_or("invalid worn texture choice")?,
        };
        let texture = asset_path(&self.root, &format!("media/textures/{texture}.png"))?;
        let bytes = std::fs::read(&texture).map_err(|e| format!("{}: {e}", texture.display()))?;
        let (rgba, w, h) = zomboid_content::atlas::decode_png(&bytes)?;
        let mesh = self.load_worn_geometry(clothing, name, skinning)?;
        Ok(mesh.with_texture(rgba, (w, h)))
    }

    /// PopTemplateManager.addClothingItem, mesh-only path. The outfit
    /// compositor resolves texture choices, color and CharacterMask first.
    pub(crate) fn load_worn_geometry(
        &self,
        clothing: &ClothingItem,
        name: &str,
        skinning: &SkinningData,
    ) -> Result<EquipmentVisual, String> {
        if clothing.failed
            || clothing
                .shader
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty() && s != "basicEffect")
        {
            return Err("unsupported clothing model shader".into());
        }
        let (path, selection) = mesh_path(&self.root, name)?;
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let imported = assimp::import_file(&path.to_string_lossy(), &bytes, "mesh")?;
        let mut params = ProcessedAiSceneParams::create(&imported);
        params.mesh_name = selection;
        let (vertices, elements, binding) =
            if let Some(bone) = clothing.attach_bone.as_deref().filter(|s| !s.is_empty()) {
                params.mode = LoadMode::StaticMesh;
                let mut processed = ProcessedAiScene::process(&params)?;
                let mesh = processed
                    .static_meshes
                    .pop()
                    .ok_or("no actual worn static mesh")?;
                // The same body attachment lookup as held items, but no self
                // ModelScript is installed by PopTemplateManager.newStaticInstance.
                let parent = self.named_attachment(&self.body, bone)?;
                let bound_bone = parent
                    .as_ref()
                    .and_then(|a| a.bone.clone())
                    .unwrap_or_else(|| bone.to_owned());
                let mut local = parent.map_or_else(Matrix4f::new, |a| a.matrix);
                if let Some(m) = mesh.transform {
                    local = compose(&local, &m);
                }
                (
                    mesh.vertices_unskinned,
                    mesh.elements,
                    EquipmentBinding::Rigid(RigidBinding {
                        bone: bound_bone,
                        local,
                    }),
                )
            } else {
                // FileTask_LoadMesh uses the shared animation mesh's SkinningData.
                // For FBX the original also supplies its 0.01/-PI/2 modifiers.
                params.skinned_to = Some(skinning);
                if path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("fbx"))
                {
                    use zomboid_engine::org::lwjgl::util::vector::{
                        quaternion::Quaternion, vector4f::Vector4f,
                    };
                    let mut q = Quaternion::new();
                    q.set_from_axis_angle(&Vector4f::of(1., 0., 0., -std::f32::consts::FRAC_PI_2));
                    params.anim_bones_scale_modifier = 0.01;
                    params.anim_bones_rotate_modifier = Some(q);
                }
                let processed = ProcessedAiScene::process(&params)?;
                let mesh = processed
                    .skinned_mesh
                    .ok_or("no actual worn skinned mesh")?;
                let sk = processed
                    .skeleton
                    .ok_or("worn skinned mesh has no skeleton")?;
                let skin = SkinningData::new(
                    sk.clips,
                    sk.bind_pose,
                    sk.inv_bind_pose,
                    &sk.skin_offset_matrices,
                    sk.skeleton_hierarchy,
                    sk.bone_indices,
                )?;
                // The original basicEffect.vert uses the skin palette directly,
                // unlike basicEffect_static.vert's per-instance mesh transform.
                (
                    mesh.vertices,
                    mesh.elements,
                    EquipmentBinding::Skinned(std::sync::Arc::new(skin)),
                )
            };
        Ok(EquipmentVisual {
            vertices: vertices.into(),
            elements: elements.into(),
            rgba: Vec::new(),
            size: (0, 0),
            binding,
        })
    }
}

impl EquipmentVisual {
    /// Logical immutable payload; shared active references may outlive cache eviction.
    pub(crate) fn cache_bytes(&self) -> usize {
        let mut n = self.vertices.buffer.capacity()
            + self.elements.len() * std::mem::size_of::<i32>()
            + self.rgba.capacity();
        if let EquipmentBinding::Skinned(skin) = &self.binding {
            n += (skin.bind_pose.capacity()
                + skin.inverse_bind_pose.capacity()
                + skin.bone_offset.capacity())
                * std::mem::size_of::<Matrix4f>();
            n += skin.skeleton_hierarchy.capacity() * std::mem::size_of::<i32>();
            n += skin
                .bone_indices
                .iter()
                .map(|(key, _)| key.len() + std::mem::size_of::<(String, i32)>())
                .sum::<usize>();
            for (name, clip) in skin.animation_clips.iter() {
                n += name.len() + clip.name.capacity() + std::mem::size_of_val(clip);
                n += clip
                    .get_keyframes()
                    .iter()
                    .map(|k| {
                        std::mem::size_of_val(k) + k.bone_name.as_ref().map_or(0, String::capacity)
                    })
                    .sum::<usize>();
                n += (0..60)
                    .map(|i| clip.bone_frame_count(i) * std::mem::size_of::<usize>())
                    .sum::<usize>()
                    + 60 * std::mem::size_of::<Vec<usize>>();
            }
        }
        n
    }

    pub(crate) fn with_texture(mut self, rgba: Vec<u8>, size: (u32, u32)) -> Self {
        self.rgba = rgba;
        self.size = size;
        self
    }
}

pub(crate) fn tint_texture(rgba: &mut [u8], tint: [u8; 3]) {
    for pixel in rgba.as_chunks_mut::<4>().0.iter_mut() {
        for channel in 0..3 {
            pixel[channel] =
                ((u16::from(pixel[channel]) * u16::from(tint[channel]) + 127) / 255) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn original_attachment_order_translation_rotation_scale() {
        let a = attachment_matrix([1., 2., 3.], [0., 90., 0.], 2.);
        assert!((a.m02 - 2.).abs() < 1e-5);
        assert!((a.m20 + 2.).abs() < 1e-5);
        assert_eq!([a.m03, a.m13, a.m23], [1., 2., 3.]);
        let child = attachment_matrix([0., 0., 1.], [0.; 3], 1.);
        let c = compose(&a, &child);
        assert!((c.m03 - 3.).abs() < 1e-5);
        assert!((c.m23 - 3.).abs() < 1e-5);
    }
    #[test]
    #[ignore = "requires installed original game assets"]
    fn actual_hammer_hand_mesh_and_texture() {
        use zomboid_engine::zombie::{
            inventory::runtime::world::{Scripts, World},
            sandbox_options::SandboxOptions,
        };
        let root = PathBuf::from(std::env::var("DEADOXIDE_GAME_ROOT").expect("game root"));
        let loader = EquipmentAssetLoader::new(&root, false).unwrap();
        let manager = ScriptManager::load(&root).unwrap();
        let scripts = Scripts::new(&manager);
        let mut world = World::new(&scripts, SandboxOptions::default(), 1.0, 17);
        for (item_type, variants) in [
            ("Base.Hammer", &[(0, "Hammer"), (1, "HammerForged")][..]),
            ("Base.Crowbar", &[(0, "Crowbar"), (1, "CrowbarForged")][..]),
            ("Base.Plank", &[(-1, "Plank")][..]),
        ] {
            let id = world.create_item(item_type).unwrap().unwrap();
            let item = &mut world.items[id];
            let script = &manager.items[item.script];
            assert!(variants.iter().any(|(index, _)| *index == item.model_index));
            for &(index, name) in variants {
                item.model_index = index;
                assert_eq!(held_model_name(script, index).unwrap(), name);
                for hand in [Hand::Primary, Hand::Secondary] {
                    let visual = loader.load_live_held(&manager, item, hand).unwrap();
                    assert!(visual.vertices.num_vertices > 0);
                    assert!(!visual.elements.is_empty());
                    assert_eq!(
                        visual.rgba.len(),
                        (visual.size.0 * visual.size.1 * 4) as usize
                    );
                    assert!(
                        matches!(visual.binding,EquipmentBinding::Rigid(ref b) if b.bone==hand.bone())
                    );
                }
            }
        }
    }

    /// The food, books and tools the timed actions put in the hands: how many of the game's items with a static model
    /// can be drawn.
    #[test]
    #[ignore = "requires installed original game assets"]
    fn actual_static_models_in_the_hand() {
        let root = PathBuf::from(std::env::var("PZ_ROOT").expect("game root"));
        let loader = EquipmentAssetLoader::new(&root, false).unwrap();
        let manager = ScriptManager::load(&root).unwrap();
        let mut names = std::collections::BTreeSet::new();
        for script in &manager.items {
            if let Some(Value::Str(Some(name))) = script.get("staticModel") {
                names.insert(name.clone());
            }
        }
        for name in ["PaintBrush", "MapInHand", "GunMagazine", "BleachBottle"] {
            names.insert(name.to_string());
        }
        let mut bad = std::collections::BTreeMap::<String, Vec<String>>::new();
        for name in &names {
            if let Err(e) = loader.load_named_held(&manager, "Base", name, Hand::Secondary) {
                let short = e.split([':', '/']).next().unwrap_or("").replace(name, "*");
                bad.entry(short).or_default().push(format!("{name}: {e}"));
            }
        }
        for (why, list) in &bad {
            println!("{} x {why}: {:?}", list.len(), &list[..list.len().min(4)]);
        }
        let failed: usize = bad.values().map(Vec::len).sum();
        println!("{} models, {failed} not drawn", names.len());
        assert!(names.len() > 500 && failed * 50 < names.len(), "{failed}");
        // every place of the hotbar is on the body: the bone of its attachment, not a bone of its own name
        let text =
            std::fs::read_to_string(root.join("media/lua/shared/NPCs/AttachedLocations.lua"));
        let text = text.unwrap();
        let places: Vec<&str> = text
            .lines()
            .skip_while(|l| !l.contains("getGroup(\"Human\")"))
            .filter(|l| !l.trim_start().starts_with("--"))
            .filter_map(|l| l.split("setAttachmentName(\"").nth(1)?.split('"').next())
            .collect();
        let mut missing = Vec::new();
        for place in &places {
            let v = loader.load_named_attached(&manager, "Base", "BaseballBat", place);
            match v.map(|v| v.binding) {
                Ok(EquipmentBinding::Rigid(b)) if b.bone != *place => {}
                _ => missing.push(*place),
            }
        }
        println!(
            "{} places, without one on the body: {missing:?}",
            places.len()
        );
        assert!(places.len() > 40 && missing.is_empty());
    }

    #[test]
    #[ignore = "requires installed original game assets"]
    fn actual_maskless_worn_meshes() {
        let root = PathBuf::from(std::env::var("DEADOXIDE_GAME_ROOT").expect("game root"));
        let loader = EquipmentAssetLoader::new(&root, false).unwrap();
        let (path, _) = mesh_path(&root, "Skinned/MaleBody").unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let scene = assimp::import_file(&path.to_string_lossy(), &bytes, "mesh").unwrap();
        let sk = ProcessedAiScene::process(&ProcessedAiSceneParams::create(&scene))
            .unwrap()
            .skeleton
            .unwrap();
        let skin = SkinningData::new(
            sk.clips,
            sk.bind_pose,
            sk.inv_bind_pose,
            &sk.skin_offset_matrices,
            sk.skeleton_hierarchy,
            sk.bone_indices,
        )
        .unwrap();
        let visual = ItemVisual {
            texture_choice: 0,
            ..Default::default()
        };
        let glasses = loader.load_clothing_item("Glasses_Aviators").unwrap();
        let glasses = loader.load_worn(&glasses, &visual, &skin).unwrap();
        assert!(matches!(glasses.binding,EquipmentBinding::Rigid(ref b) if b.bone=="Bip01_Head"));
        assert!(glasses.vertices.num_vertices > 0 && !glasses.elements.is_empty());
        let bag = loader.load_clothing_item("Bag_Satchel").unwrap();
        let bag = loader.load_worn(&bag, &visual, &skin).unwrap();
        assert!(matches!(bag.binding, EquipmentBinding::Skinned(_)));
        assert!(bag.vertices.num_vertices > 0 && !bag.elements.is_empty());
        let texture_only = loader.load_clothing_item("Shoes_TrainerTINT").unwrap();
        assert!(loader.load_worn(&texture_only, &visual, &skin).is_err());
    }
}

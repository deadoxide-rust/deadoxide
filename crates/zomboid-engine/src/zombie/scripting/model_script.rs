//! zombie.scripting.objects.ModelScript: the `model` script fields that loading sets (bone weights, `invertX`,
//! `postProcess`, `animationsMesh` and the renderer-side state are not ported yet).
use super::item::parse_float;
use super::script_parser;
use crate::java;

/// zombie.scripting.objects.ModelAttachment: a named place on a model.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelAttachment {
    pub id: String,
    pub offset: [f32; 3],
    pub rotate: [f32; 3],
    pub scale: f32,
    pub bone: Option<String>,
}

/// zombie.scripting.objects.ModelScript
#[derive(Clone, Debug, PartialEq)]
pub struct ModelScript {
    pub module: String,
    /// BaseScriptObject.getScriptObjectName: the bucket key, set once.
    pub script_object_name: String,
    /// ModelScript.name: set by InitLoadPP, cleared by `reset`, so a model defined twice has the full type `Module.null`.
    pub name: Option<String>,
    pub enabled: bool,
    pub debug_only: bool,
    pub mesh_name: Option<String>,
    pub texture_name: Option<String>,
    pub shader_name: Option<String>,
    pub is_static: bool,
    pub scale: f32,
    pub attachments: Vec<ModelAttachment>,
    /// The OpenGL face (1028 front, 1029 back), 0 for none, -1 when the script names none.
    pub cull_face: i32,
    /// The `animationsMesh` whose clips the model's skeleton plays
    pub animations_mesh: Option<String>,
}

impl ModelScript {
    pub fn new(module: &str, name: &str) -> Self {
        ModelScript {
            module: module.to_string(),
            script_object_name: name.to_string(),
            name: Some(name.to_string()),
            enabled: true,
            debug_only: false,
            mesh_name: None,
            texture_name: None,
            shader_name: None,
            is_static: true,
            scale: 1.0,
            attachments: Vec::new(),
            cull_face: -1,
            animations_mesh: None,
        }
    }

    /// zombie.scripting.objects.ModelScript.getFullType
    pub fn get_full_type(&self) -> String {
        format!("{}.{}", self.module, self.name.as_deref().unwrap_or("null"))
    }

    /// zombie.scripting.objects.ModelScript.reset (`name` too; `enabled`/`debugOnly` are not reset).
    pub fn reset(&mut self) {
        self.name = None;
        self.mesh_name = None;
        self.texture_name = None;
        self.shader_name = None;
        self.is_static = true;
        self.scale = 1.0;
        self.cull_face = -1;
    }

    /// zombie.scripting.objects.ModelScript.getTextureName: the mesh's name where the script gives no texture.
    pub fn get_texture_name(&self) -> Option<&str> {
        self.texture_name
            .as_deref()
            .filter(|t| !java::trim(t).is_empty())
            .or(self.mesh_name.as_deref())
    }

    /// zombie.scripting.objects.ModelScript.getShaderName
    pub fn get_shader_name(&self) -> &str {
        self.shader_name
            .as_deref()
            .filter(|s| !java::trim(s).is_empty())
            .unwrap_or("basicEffect")
    }

    /// zombie.scripting.objects.ModelScript.getAttachmentById
    pub fn get_attachment_by_id(&self, id: &str) -> Option<&ModelAttachment> {
        self.attachments.iter().find(|a| a.id == id)
    }

    /// zombie.scripting.objects.ModelScript.Load: `Err` where the original throws (`scale` or an attachment's
    /// `offset`/`rotate` that `Float.parseFloat` rejects).
    pub fn load(&mut self, body: &str) -> Result<(), String> {
        let parsed = script_parser::parse(body);
        let block = parsed
            .children
            .first()
            .ok_or("java.lang.IndexOutOfBoundsException: no model block")?;
        // BaseScriptObject.LoadCommonBlock
        for value in &block.values {
            let (key, val) = (java::trim(value.get_key()), java::trim(value.get_value()));
            if !key.is_empty() && !val.is_empty() {
                if java::equals_ignore_case(key, "enabled") {
                    self.enabled = java::equals_ignore_case(val, "true");
                } else if java::equals_ignore_case(key, "debugOnly") {
                    self.debug_only = java::equals_ignore_case(val, "true");
                }
            }
        }
        // zombie.scripting.objects.ModelScript.LoadAttachment -> LoadVector3f: three floats split on " ".
        for child in &block.children {
            if child.r#type != "attachment" {
                continue;
            }
            let id = child.id.as_deref().unwrap_or_default();
            let at = match self.attachments.iter().position(|a| a.id == id) {
                Some(at) => at,
                None => {
                    self.attachments.push(ModelAttachment {
                        id: id.to_string(),
                        offset: [0.0; 3],
                        rotate: [0.0; 3],
                        scale: 1.0,
                        bone: None,
                    });
                    self.attachments.len() - 1
                }
            };
            for value in &child.values {
                let (k, v) = (java::trim(value.get_key()), java::trim(value.get_value()));
                if k == "bone" {
                    self.attachments[at].bone = (!v.is_empty()).then(|| v.to_string());
                } else if k == "scale" {
                    // PZMath.tryParseFloat, ModelAttachment.setScale
                    self.attachments[at].scale = parse_float(v).unwrap_or(1.0).max(0.01);
                }
                if k == "offset" || k == "rotate" {
                    let ss: Vec<&str> = v.split(' ').collect();
                    if ss.len() < 3 {
                        return Err(format!(
                            "java.lang.ArrayIndexOutOfBoundsException: {k} = {v}"
                        ));
                    }
                    let mut vector = [0.0; 3];
                    for (n, s) in vector.iter_mut().zip(&ss[..3]) {
                        *n = parse_float(s)
                            .ok_or_else(|| format!("java.lang.NumberFormatException: {k} = {v}"))?;
                    }
                    if k == "offset" {
                        self.attachments[at].offset = vector;
                    } else {
                        self.attachments[at].rotate = vector;
                    }
                }
            }
        }
        let mut undo_core_scale = false;
        for value in &block.values {
            let (k, v) = (java::trim(value.get_key()), java::trim(value.get_value()));
            if java::equals_ignore_case(k, "mesh") {
                self.mesh_name = Some(v.to_string());
            } else if java::equals_ignore_case(k, "scale") {
                self.scale = parse_float(v)
                    .ok_or_else(|| format!("java.lang.NumberFormatException: scale = {v}"))?;
            } else if java::equals_ignore_case(k, "shader") {
                self.shader_name = Some(v.to_string());
            } else if java::equals_ignore_case(k, "static") {
                self.is_static = java::equals_ignore_case(v, "true");
            } else if java::equals_ignore_case(k, "texture") {
                self.texture_name = Some(v.to_string());
            } else if java::equals_ignore_case(k, "cullFace") {
                // CullFace.BACK, FRONT, NONE
                if java::equals_ignore_case(v, "Back") {
                    self.cull_face = 1029;
                } else if java::equals_ignore_case(v, "Front") {
                    self.cull_face = 1028;
                } else if java::equals_ignore_case(v, "None") {
                    self.cull_face = 0;
                }
            } else if java::equals_ignore_case(k, "animationsMesh") {
                // StringUtils.discardNullOrWhitespace
                self.animations_mesh = (!v.is_empty()).then(|| v.to_string());
            } else if java::equals_ignore_case(k, "undoCoreScale") {
                undo_core_scale = java::equals_ignore_case(v, "true");
            }
        }
        if undo_core_scale {
            self.scale *= 0.6666667;
        }
        Ok(())
    }
}

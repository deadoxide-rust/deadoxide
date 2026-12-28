//! zombie.ui.UI3DModel: a UIElement that shows a character model (the main menu's avatar).
use std::cell::RefCell;
use std::rc::Rc;

use super::ui_element::{get_absolute_x, get_absolute_y, UIElement, UIElementObject};
use crate::java_nio::ByteBufferWriter;
use crate::se::krka::kahlua::vm::object::{JavaClass, TableRef, Userdata};
use crate::zombie::characters::hair_outfit_definitions::VisualFail;
use crate::zombie::characters::survivor_desc::SurvivorDesc;
use crate::zombie::core::immutable_color::ImmutableColor;
use crate::zombie::core::skinnedmodel::population::outfit_rng::OutfitRng;
use crate::zombie::core::skinnedmodel::visual::human_visual::{
    HumanVisual, LiveHumanVisual, VisualRefs,
};
use crate::zombie::core::skinnedmodel::visual::item_visual::ItemVisual;
use crate::zombie::lua::animals::avatar::{AvatarDraw, AvatarModel};
use crate::zombie::lua::exposer::class_named;

/// zombie.core.skinnedmodel.advancedanimation.AnimatedModel, the fields UI3DModel's simple setters write. Not
/// ported: the AdvancedAnimator, the action context, the model data past `HumanVisual.copyFrom` (see
/// `set_survivor_desc`; `setOutfitName`, `setCharacter`), the variables and the rendering; the constructor's `uid`
/// (a random UUID: unused by the UI).
#[derive(Clone, Debug, PartialEq)]
pub struct AnimatedModel {
    pub outfit_name: Option<String>,
    /// `female` / `zombie`: set with the outfit name (setOutfitName)
    pub female: bool,
    pub zombie: bool,
    pub state: Option<String>,
    /// `angle` (a Vector2)
    pub angle: (f32, f32),
    pub isometric: bool,
    pub animate: bool,
    appearance: Option<AvatarAppearance>,
}

impl Default for AnimatedModel {
    fn default() -> Self {
        AnimatedModel {
            outfit_name: None,
            female: false,
            zombie: false,
            state: None,
            angle: (0.0, 0.0),
            isometric: true,
            animate: true,
            appearance: None,
        }
    }
}

impl AnimatedModel {
    pub(crate) fn appearance(&self) -> Option<&AvatarAppearance> {
        self.appearance.as_ref()
    }

    /// The looks AnimatedModel.setCharacter copied (`outfitName` becomes null).
    pub(crate) fn set_appearance(&mut self, looks: AvatarAppearance) {
        self.outfit_name = None;
        self.appearance = Some(looks);
    }

    /// zombie.core.skinnedmodel.advancedanimation.AnimatedModel.setSurvivorDesc: copy the live descriptor and
    /// worn visuals. Lazy source values are resolved in HumanVisual.copyFrom's order. With no populated skin
    /// registry that copy throws at getSkinTexture, as in the original headless menu probe.
    pub fn set_survivor_desc(
        &mut self,
        desc: &mut SurvivorDesc,
        worn: &[ItemVisual],
        rng: &mut OutfitRng,
        refs: &VisualRefs,
    ) -> Result<(), VisualFail> {
        self.outfit_name = None;
        self.appearance = None;
        let mut base_visual = LiveHumanVisual::default();
        base_visual.copy_from(&mut desc.human_visual, desc.female, rng, refs)?;
        let skin = base_visual.get_skin_texture(desc.female, rng, refs)?;
        let hair = refs
            .hair_styles
            .and_then(|styles| {
                if desc.female {
                    styles.find_female_style(base_visual.hair_model.as_deref())
                } else {
                    styles.find_male_style(base_visual.hair_model.as_deref())
                }
            })
            .and_then(|style| {
                MenuAvatarFeature::from_style(
                    style.model.as_deref(),
                    style.texture.as_deref(),
                    base_visual.hair_color,
                )
            });
        let beard = refs
            .beard_styles
            .and_then(|styles| styles.find_style(base_visual.beard_model.as_deref()))
            .and_then(|style| {
                MenuAvatarFeature::from_style(
                    style.model.as_deref(),
                    style.texture.as_deref(),
                    base_visual.beard_color.or(base_visual.hair_color),
                )
            });
        self.appearance = Some(AvatarAppearance {
            saved: None,
            female: desc.female,
            skin,
            hair,
            beard,
            clothing: worn
                .iter()
                .filter(|item| !item.clothing_item_name.is_empty())
                .map(MenuAvatarClothing::from)
                .collect(),
        });
        Ok(())
    }
}

/// The fields of zombie.ui.UI3DModel besides its UIElement part. Not ported: the three render `drawers`.
#[derive(Clone, Debug, PartialEq)]
pub struct UI3DModel {
    pub animated_model: AnimatedModel,
    /// `dir` (an IsoDirections, by name; null after setDirection(null))
    pub dir: Option<&'static str>,
    pub do_ext: bool,
    pub next_ext: i64,
    pub zoom: f32,
    pub y_offset: f32,
    pub x_offset: f32,
}

impl UI3DModel {
    /// zombie.ui.UI3DModel(KahluaTable): `super(table)` and the field initialisers (`dir = IsoDirections.E`,
    /// `nextExt = -1`). OutfitManager.addClothingItemListener(this) only feeds the animated model: not modelled.
    pub fn new(table: Option<TableRef>) -> (UIElement, UI3DModel) {
        (
            UIElement::new(table),
            UI3DModel {
                animated_model: AnimatedModel::default(),
                dir: Some("E"),
                do_ext: false,
                next_ext: -1,
                zoom: 0.0,
                y_offset: 0.0,
                x_offset: 0.0,
            },
        )
    }
}

/// A UI3DModel as a Lua value: its UIElement part (which every UIElement method uses) and its own fields.
pub struct UI3DModelObject {
    pub element: UIElementObject,
    pub model: RefCell<UI3DModel>,
    pub avatar: RefCell<AvatarModel>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub(crate) struct AvatarAppearance {
    /// of a character in the world: its visual and what it wears, with blood, dirt, holes and wounds
    pub(crate) saved: Option<Rc<SavedLook>>,
    pub(crate) female: bool,
    pub(crate) skin: String,
    pub(crate) hair: Option<MenuAvatarFeature>,
    pub(crate) beard: Option<MenuAvatarFeature>,
    pub(crate) clothing: Vec<MenuAvatarClothing>,
}

/// The visuals AnimatedModel.setCharacter copies from the character. Two are the same when they are saved the same.
#[derive(Debug)]
pub struct SavedLook {
    pub human: HumanVisual,
    pub worn: Vec<ItemVisual>,
    bytes: Vec<u8>,
}

impl SavedLook {
    pub fn new(human: HumanVisual, worn: Vec<ItemVisual>) -> Result<Self, String> {
        let mut w = ByteBufferWriter::new();
        human.save(&mut w)?;
        for item in &worn {
            item.save(&mut w)?;
        }
        Ok(SavedLook {
            human,
            worn,
            bytes: w.bytes().to_vec(),
        })
    }
}

impl PartialEq for SavedLook {
    fn eq(&self, other: &Self) -> bool {
        self.bytes == other.bytes
    }
}

impl Eq for SavedLook {}

impl std::hash::Hash for SavedLook {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.bytes.hash(state);
    }
}

/// Installed mesh and texture selected by a HumanVisual hair or beard style.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MenuAvatarFeature {
    pub model: String,
    pub texture: String,
    pub tint: [u8; 3],
}

impl MenuAvatarFeature {
    pub(crate) fn from_style(
        model: Option<&str>,
        texture: Option<&str>,
        color: Option<ImmutableColor>,
    ) -> Option<Self> {
        let model = model.filter(|name| !name.is_empty())?;
        let texture = texture.filter(|name| !name.is_empty())?;
        let color = color.unwrap_or(ImmutableColor::WHITE);
        Some(Self {
            model: model.to_owned(),
            texture: texture.to_owned(),
            tint: [color.r, color.g, color.b].map(|value| (value.clamp(0.0, 1.0) * 255.0) as u8),
        })
    }
}

/// Installed clothing XML name and the current item visual choices.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MenuAvatarClothing {
    pub asset: String,
    pub tint: [u8; 3],
    pub texture_choice: Option<usize>,
    pub base_texture: Option<usize>,
}

impl From<&ItemVisual> for MenuAvatarClothing {
    fn from(visual: &ItemVisual) -> Self {
        Self {
            asset: visual.clothing_item_name.clone(),
            tint: visual
                .tint
                .unwrap_or([255; 3])
                .map(|channel| channel.clamp(0, 255) as u8),
            texture_choice: usize::try_from(visual.texture_choice).ok(),
            base_texture: usize::try_from(visual.base_texture).ok(),
        }
    }
}

/// An avatar queued between two menu sprites. Pixels are relative to the menu canvas.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuAvatar {
    pub rect: [i32; 4],
    /// `AnimatedModel.animate`: the idle animation runs
    pub animate: bool,
    /// An animal, drawn in place of a person
    pub animal: Option<AvatarDraw>,
    pub saved: Option<Rc<SavedLook>>,
    pub female: bool,
    pub skin_texture: String,
    pub hair: Option<MenuAvatarFeature>,
    pub beard: Option<MenuAvatarFeature>,
    pub clothing: Vec<MenuAvatarClothing>,
    pub angle: (f32, f32),
    pub isometric: bool,
    pub zoom: f32,
    pub offset: (f32, f32),
    pub direction: Option<&'static str>,
    pub draw_index: usize,
}

impl UI3DModelObject {
    /// zombie.ui.UI3DModel.render: snapshot the drawer's placement and the current model for the desktop host.
    pub(crate) fn menu_avatar(
        &self,
        draw_index: usize,
        animal: Option<AvatarDraw>,
    ) -> Option<MenuAvatar> {
        let model = self.model.borrow();
        let looks = model.animated_model.appearance.as_ref();
        let looks = looks.filter(|_| animal.is_none()).cloned();
        if looks.is_none() && animal.is_none() {
            return None;
        }
        let appearance = looks.unwrap_or_default();
        let rect = {
            let x = get_absolute_x(&self.element);
            let y = get_absolute_y(&self.element);
            let element = self.element.0.borrow();
            [
                x as i32,
                y as i32,
                element.width as i32,
                element.height as i32,
            ]
        };
        (rect[2] > 0 && rect[3] > 0).then(|| MenuAvatar {
            rect,
            animate: model.animated_model.animate,
            animal,
            saved: appearance.saved,
            female: appearance.female,
            skin_texture: appearance.skin,
            hair: appearance.hair,
            beard: appearance.beard,
            clothing: appearance.clothing,
            angle: model.animated_model.angle,
            isometric: model.animated_model.isometric,
            zoom: model.zoom,
            offset: (model.x_offset, model.y_offset),
            direction: model.dir,
            draw_index,
        })
    }
}

impl Userdata for UI3DModelObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.ui.UI3DModel")
    }
    /// Object.toString, as for UIElementObject.
    fn java_to_string(&self) -> String {
        format!(
            "zombie.ui.UI3DModel@{:x}",
            crate::zombie::lua::exposed_methods::hash(self)
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

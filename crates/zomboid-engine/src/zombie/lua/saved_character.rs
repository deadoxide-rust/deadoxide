//! Desktop appearance of a player read by IsoPlayer.load.
use std::path::Path;

use super::character_spawn::SelectedCharacter;
use crate::zombie::characters::iso_player::IsoPlayer;
use crate::zombie::core::skinnedmodel::population::{
    beard_styles::BeardStyles, clothing_decals::ClothingDecals, clothing_item::ClothingItem,
    hair_styles::HairStyles, outfit_rng::OutfitRng,
};
use crate::zombie::core::skinnedmodel::visual::{
    human_visual::{LiveHumanVisual, VisualRefs},
    item_visual::ItemVisual,
};
use crate::zombie::inventory::runtime::{visual::Visual, world::Scripts};
use crate::zombie::scripting::script_manager::ScriptManager;
use crate::zombie::ui::ui_3d_model::AnimatedModel;

impl SelectedCharacter {
    /// zombie.core.skinnedmodel.population.PopTemplateManager.populateCharacterModelSlot:
    /// resolve the saved owner's visual and its worn inventory items against the installed assets.
    pub fn from_saved_player(
        root: &Path,
        player: &IsoPlayer,
        manager: &ScriptManager,
    ) -> Result<(Self, Vec<ItemVisual>), String> {
        let scripts = Scripts::new_with_clothing(manager, root)?;
        Self::from_worn_items(
            player,
            |full_type| {
                scripts
                    .find_item(full_type)
                    .and_then(|i| scripts.clothing_item(i))
            },
            scripts.decals.as_ref(),
            HairStyles::init(root).as_ref(),
            BeardStyles::init(root).as_ref(),
        )
    }

    /// `from_saved_player` over assets already loaded; `clothing` is `Item.getClothingItemAsset` of a full type.
    pub(super) fn from_worn_items<'a>(
        player: &IsoPlayer,
        clothing: impl Fn(&str) -> Option<&'a ClothingItem>,
        decals: Option<&ClothingDecals>,
        hair: Option<&HairStyles>,
        beards: Option<&BeardStyles>,
    ) -> Result<(Self, Vec<ItemVisual>), String> {
        let character = &player.character;
        let mut descriptor = character
            .descriptor
            .clone()
            .ok_or("saved player has no descriptor")?;
        descriptor.human_visual = LiveHumanVisual::from(&character.visual);

        let mut rng = OutfitRng::default();
        let mut worn = Vec::new();
        let mut hat = None;
        let mut mask = None;
        let mut hide_head = false;
        // WornItems.getItemVisuals calls InventoryItem.getVisual in body-location order.
        let saved: Vec<_> = player
            .worn_items
            .iter()
            .filter_map(|(_, index)| character.saved_items.get(*index)?.as_ref())
            .collect();
        // Bandages.update: the wounds of now (the locations Bandage and Wound come first), without those healed since
        // the save
        let wounds = character.body_damage.wound_models(descriptor.female);
        let new = wounds
            .iter()
            .filter(|w| !saved.iter().any(|item| item.full_type == **w))
            .map(|w| (w, None));
        let kept = saved.iter().filter(|item| {
            let is_model = ["Base.Bandage_", "Base.Wound_"]
                .iter()
                .any(|p| item.full_type.starts_with(p));
            !is_model || wounds.contains(&item.full_type)
        });
        for (full_type, item) in new.chain(kept.map(|item| (&item.full_type, Some(*item)))) {
            let Some(asset) = clothing(full_type) else {
                continue;
            };
            let mut visual = if let Some(visual) = item.and_then(|item| item.visual.as_ref()) {
                visual.clone()
            } else {
                let mut picked = Visual::default();
                picked.pick_uninitialized_values(asset, &mut rng, decals, false)?;
                ItemVisual {
                    full_type: full_type.clone(),
                    tint: picked
                        .tint
                        .map(|c| [c.r, c.g, c.b].map(|v| (v * 255.0) as i32)),
                    hue: picked.hue,
                    base_texture: picked.base_texture,
                    texture_choice: picked.texture_choice,
                    decal: picked.decal,
                    ..Default::default()
                }
            };
            visual.clothing_item_name = asset.mame.clone().unwrap_or_default();
            // InventoryItem.getVisual refreshes this from the owner. An ordinary
            // worn item has no hand replacement and the item field defaults to null.
            visual.alternate_model_name.clear();
            if let Some(item) = item.filter(|item| item.custom_color) {
                visual.tint = Some(
                    [item.color_red, item.color_green, item.color_blue]
                        .map(|value| (value * 255.0) as i32),
                );
            }
            if hat.is_none() && asset.is_hat() {
                hat = asset.hat_category.as_deref();
            }
            if mask.is_none() && asset.is_mask() {
                mask = asset.hat_category.as_deref();
            }
            hide_head |= asset.masks.contains(&0);
            worn.push(visual);
        }

        let (female_skins, male_skins) = super::character_spawn::human_skins();
        let refs = VisualRefs {
            hair_styles: hair,
            beard_styles: beards,
            hair_common_colors: &[],
            female_skins: &female_skins,
            male_skins: &male_skins,
        };
        let mut model = AnimatedModel::default();
        model
            .set_survivor_desc(&mut descriptor, &worn, &mut rng, &refs)
            .map_err(|error| format!("saved player appearance: {error:?}"))?;
        let appearance = model.appearance().ok_or("missing saved appearance")?;
        let mut selected = Self {
            descriptor,
            traits: character.traits.known_traits.clone(),
            // a saved character's XP is in its save (no applyTraits)
            trait_xp: Vec::new(),
            skin_texture: appearance.skin.clone(),
            hair: appearance.hair.clone(),
            beard: appearance.beard.clone(),
            clothing: appearance.clothing.clone(),
            worn: Vec::new(),
        };
        if hide_head {
            selected.hair = None;
            selected.beard = None;
        } else {
            if let (Some(category), Some(styles)) = (hat, hair) {
                selected.hair = styles
                    .alternate_for_hat(
                        selected.descriptor.female,
                        selected.descriptor.human_visual.hair_model.as_deref(),
                        category,
                    )
                    .and_then(|style| {
                        crate::zombie::ui::ui_3d_model::MenuAvatarFeature::from_style(
                            style.model.as_deref(),
                            style.texture.as_deref(),
                            selected.descriptor.human_visual.hair_color,
                        )
                    });
            }
            if mask.is_some_and(|category| category.contains("nobeard")) {
                selected.beard = None;
            }
        }
        Ok((selected, worn))
    }
}

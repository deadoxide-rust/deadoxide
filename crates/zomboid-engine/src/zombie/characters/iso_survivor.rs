//! zombie.characters.IsoSurvivor(SurvivorDesc, IsoCell, int, int, int), with the part of its superclasses'
//! construction (IsoLivingCharacter, IsoGameCharacter, IsoMovingObject, IsoObject) that draws, creates an item or
//! sets a field the Lua can reach. The main menu runs it as `IsoSurvivor.new(desc, nil, 0, 0, 0)`
//! (CharacterCreationMain:createAvatar). Not modelled (they draw nothing and the Lua reads none of it): the sprite
//! and its animation, the sound emitter (null for a survivor), the state machine, chat element, path finder, the
//! anim-state trigger file watcher, the ECS components, the variable and anim-event callbacks, the grappleable.
use std::cell::RefCell;
use std::rc::Rc;

use crate::java::JavaRandom;
use crate::zombie::core::color::Color;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::core::skinnedmodel::population::outfit_rng::OutfitRng;
use crate::zombie::game_window::ClientStartup;
use crate::zombie::inventory::inventory_item_factory::{create_item, CreatedItem};

/// zombie.inventory.ItemContainer as a character's `inventory` uses it here: `explored` and the items, in order.
#[derive(Debug, Default)]
pub struct CharacterInventory {
    pub explored: bool,
    pub items: Vec<CreatedItem>,
}

/// The counters the constructors take ids from: `IsoMovingObject.idCount` and `IsoGameCharacter.instanceId`.
#[derive(Debug, Default)]
pub struct CharacterIds {
    pub moving_object_id_count: i32,
    pub game_character_instance_id: i32,
}

#[derive(Debug)]
pub struct IsoSurvivor {
    /// IsoMovingObject.id (`idCount++`)
    pub id: i32,
    /// IsoGameCharacter.instancename (`getClass().getSimpleName() + instanceId`)
    pub instancename: String,
    /// `patienceMin` 20, `patienceMax` 150 (field initialisers), `patience` drawn by the constructor
    pub patience: i32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub last_x: f32,
    pub last_y: f32,
    pub next_x: f32,
    pub next_y: f32,
    pub offset_x: f32,
    pub offset_y: f32,
    pub inventory: Rc<RefCell<CharacterInventory>>,
    /// IsoLivingCharacter.bareHands (`InventoryItemFactory.CreateItem("Base.BareHands")`, a field initialiser)
    pub bare_hands: Option<CreatedItem>,
    pub outline_on_mouseover: bool,
    /// InitSpriteParts: `legsSprite.name = desc.getTorso()`, `useParts = true`
    pub legs_sprite_name: Option<String>,
    pub use_parts: bool,
    pub speak_colour: Color,
    /// `finder.maxSearchDistance`
    pub finder_max_search_distance: i32,
    pub neightbour_update: i32,
    /// `wornItems` and `attachedItems`: the body-location group names of `new WornItems(group)` and
    /// `new AttachedItems(group)` (no item worn or attached); `None` until initWornItems/initAttachedItems.
    pub worn_items_group: Option<String>,
    pub attached_items_group: Option<String>,
    /// `wornClothingCanRagdoll` (false until onWornItemsChanged)
    pub worn_clothing_can_ragdoll: bool,
}

impl IsoSurvivor {
    /// zombie.characters.IsoSurvivor(SurvivorDesc desc, IsoCell cell, int x, int y, int z) up to its two events
    /// (`triggerEventGarbage("OnCreateSurvivor", this)`, `("OnCreateLivingCharacter", this, descriptor)`), which the
    /// caller fires, then calls `after_events`. `torso` is `desc.getTorso()`. The superclass chain, in order:
    /// IsoObject() (alpha arrays, ECS components), IsoMovingObject(null, false) (`id = idCount++`, the sprite),
    /// IsoGameCharacter's field initialisers (`inventory = new ItemContainer()`, `speakColour` white, ...) and
    /// constructor (`instancename`, no emitter for a survivor, `patience = Rand.Next(patienceMin, patienceMax)`, the
    /// position, `inventory.setExplored(true)`), IsoLivingCharacter's field initialiser `bareHands`. The original's
    /// `cell` is null here (`IsoWorld.instance.CurrentCell` too: the menu has no world), so a position other than
    /// 0,0,0 would throw in `getCell().addMovingObject(this)`: `Err`, not ported. `setFemale(desc.isFemale())` runs
    /// before `descriptor` is set and so changes nothing; `desc.setInstance(this)` is the caller's (the descriptor's
    /// back reference is not modelled); Dressup does nothing (`wornItems` is still null).
    #[allow(clippy::too_many_arguments)] // the original constructor's parameters plus the explicit singletons
    pub fn new<R: JavaRandom>(
        startup: &ClientStartup,
        rand: &mut RandAbstract<R>,
        outfit_rng: &mut OutfitRng,
        ids: &mut CharacterIds,
        torso: &str,
        x: i32,
        y: i32,
        z: i32,
    ) -> Result<IsoSurvivor, String> {
        let (x, y, z) = (x as f32, y as f32, z as f32);
        // IsoMovingObject(IsoSprite, boolean)
        let id = ids.moving_object_id_count;
        ids.moving_object_id_count = id.wrapping_add(1);
        // IsoGameCharacter(IsoCell, float, float, float)
        let instancename = format!("IsoSurvivor{}", ids.game_character_instance_id);
        ids.game_character_instance_id = ids.game_character_instance_id.wrapping_add(1);
        if x != 0.0 || y != 0.0 || z != 0.0 {
            return Err(
                "not ported: IsoSurvivor at a position other than 0,0,0 (getCell().addMovingObject)".into(),
            );
        }
        let patience = rand.next_range(20, 150);
        // `inventory.parent = this; inventory.setExplored(true)`
        let inventory = CharacterInventory {
            explored: true,
            items: Vec::new(),
        };
        // the field initialiser of IsoLivingCharacter runs after IsoGameCharacter's constructor
        let bare_hands = create_item(startup, rand, outfit_rng, "Base.BareHands")?;
        // IsoSurvivor(SurvivorDesc, IsoCell, int, int, int)
        let speak_colour = Color::from_ints(
            rand.next(200) + 55,
            rand.next(200) + 55,
            rand.next(200) + 55,
            255,
        );
        let neightbour_update = rand.next(20);
        Ok(IsoSurvivor {
            id,
            instancename,
            patience,
            x: x + 0.5,
            y: y + 0.5,
            z,
            // setLastX(setNextX(x))
            last_x: x,
            last_y: y,
            next_x: x,
            next_y: y,
            offset_x: 0.0,
            offset_y: 0.0,
            inventory: Rc::new(RefCell::new(inventory)),
            bare_hands,
            outline_on_mouseover: true,
            legs_sprite_name: Some(torso.to_string()),
            use_parts: true,
            speak_colour,
            finder_max_search_distance: 120,
            neightbour_update,
            worn_items_group: None,
            attached_items_group: None,
            worn_clothing_can_ragdoll: false,
        })
    }

    /// The end of the constructor, after its events: `initWornItems("Human")` (a new WornItems over
    /// `BodyLocations.getGroup`, then onWornItemsChanged: nothing worn has the NO_RAGDOLL tag, so
    /// `wornClothingCanRagdoll` becomes true; its debug line is log only) and `initAttachedItems("Human")`. The groups
    /// themselves are the caller's (`getGroup` makes a missing one).
    pub fn after_events(&mut self, body_location_group: &str, attached_location_group: &str) {
        self.worn_items_group = Some(body_location_group.to_string());
        self.worn_clothing_can_ragdoll = true;
        self.attached_items_group = Some(attached_location_group.to_string());
    }
}

/// zombie.inventory.ItemContainer.AddItem(String) on a character's inventory (`parent` an IsoGameCharacter, no
/// world cell): `ScriptManager.FindItem(type)` (null: logged, null), an obsolete script gives null, else
/// `InventoryItemFactory.CreateItem(type)` added at the end. Food heat and the fluid container's item heat are not
/// ported (the item classes `create_item` refuses).
pub fn add_item<R: JavaRandom>(
    startup: &ClientStartup,
    rand: &mut RandAbstract<R>,
    outfit_rng: &mut OutfitRng,
    inventory: &RefCell<CharacterInventory>,
    item_type: &str,
) -> Result<Option<CreatedItem>, String> {
    let Some(script) = startup.find_item(item_type) else {
        return Ok(None);
    };
    if startup.is_obsolete(script) {
        return Ok(None);
    }
    let item = create_item(startup, rand, outfit_rng, item_type)?;
    if let Some(item) = &item {
        inventory.borrow_mut().items.push(item.clone());
    }
    Ok(item)
}

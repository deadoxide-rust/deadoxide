//! media/lua/shared/Items/SpawnItems.lua (`SpawnItems.OnNewGame`, run by the OnNewGame event of a new
//! single-player character) with the Java it calls: `ItemCodeOnCreate.onCreateIDCard*` (the OnCreate of the ID
//! cards and the passport), `InventoryItem.nameAfterDescriptor` and `IsoGameCharacter.createKeyRing`.
//!
//! Not ported (an `Err`/skip, labelled where it happens): the sandbox StarterKit bag (`SandboxVars.StarterKit`),
//! the multiplayer `SpawnItems` server option, a DogTag already in the inventory, and the map-specific grants of
//! the Darkwallow Lake, Bunker and Ranch maps (they need world squares and vehicles).
use super::item::{ContainerId, ItemId, Kind, LiveItem};
use super::world::World;
use crate::java::Random;
use crate::java_formatter::FormatArg;
use crate::zombie::characters::survivor_factory::SurvivorFactory;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::core::translator::Translator;
use crate::zombie::inventory::item_picker_roll::script_str;

/// `SpawnItems.SpecialKeyRingChance`
const SPECIAL_KEY_RING_CHANCE: i64 = 1;

/// The character `SpawnItems.OnNewGame` reads. `traits` are the known traits in `CharacterTraits.getKnownTraits`
/// order and `profession` the profession, both as their lower-case ids without the `base:` module.
pub struct SpawnCharacter<'a> {
    pub forename: &'a str,
    pub surname: &'a str,
    pub profession: Option<&'a str>,
    pub traits: &'a [String],
    /// `IsoWorld.instance.metaGrid.getRoomAt(x, y, z).getBuilding().getKeyId()` at the character, if any.
    pub building_key: Option<i32>,
}

/// What the Java and Lua of the event reach beyond the inventory: `SurvivorFactory`'s name lists and `Translator`.
pub struct SpawnHost<'a> {
    pub survivors: &'a SurvivorFactory,
    pub translator: &'a mut Translator,
}

/// `SpawnItems.TraitKeyRings` (CharacterTrait id, key ring types), in the table's order.
const TRAIT_KEY_RINGS: &[(&str, &[&str])] = &[
    (
        "adrenalinejunkie",
        &["KeyRing_EightBall", "KeyRing_Panther"],
    ),
    ("axeman", &["KeyRing_PineTree"]),
    ("brave", &["KeyRing_Panther"]),
    ("brawler", &["KeyRing_EightBall", "KeyRing_Panther"]),
    ("burglar", &["KeyRing_EightBall", "KeyRing_Panther"]),
    ("cook", &["KeyRing_Hotdog"]),
    ("cook2", &["KeyRing_Hotdog"]),
    ("desensitized", &["KeyRing_Panther"]),
    ("dextrous", &["KeyRing_Kitty"]),
    ("fishing", &["KeyRing_Bass"]),
    ("gardener", &["KeyRing_Bug"]),
    ("graceful", &["KeyRing_Kitty"]),
    ("heartyappetite", &["KeyRing_Hotdog"]),
    ("herbalist", &["KeyRing_PineTree"]),
    ("herbalist_prof", &["KeyRing_PineTree"]),
    ("hiker", &["KeyRing_PineTree"]),
    ("hunter", &["KeyRing_PineTree"]),
    ("irongut", &["KeyRing_Hotdog"]),
    (
        "mechanics",
        &[
            "KeyRing_EagleFlag",
            "KeyRing_EightBall",
            "KeyRing_Panther",
            "KeyRing_Sexy",
        ],
    ),
    ("nightvision", &["KeyRing_Kitty"]),
    ("outdoorsman", &["KeyRing_PineTree"]),
    ("formerscout", &["KeyRing_PineTree"]),
    (
        "smoker",
        &["KeyRing_EightBall", "KeyRing_Panther", "KeyRing_Sexy"],
    ),
    (
        "speeddemon",
        &[
            "KeyRing_EagleFlag",
            "KeyRing_EightBall",
            "KeyRing_Panther",
            "KeyRing_Sexy",
        ],
    ),
    ("thickskinned", &["KeyRing_Panther"]),
    ("weakstomach", &["KeyRing_StinkyFace"]),
    ("wildernessknowledge", &["KeyRing_PineTree"]),
];

/// `SpawnItems.ProfessionKeyRings` (CharacterProfession id, key ring types).
const PROFESSION_KEY_RINGS: &[(&str, &[&str])] = &[
    ("burgerflipper", &["KeyRing_Spiffos"]),
    ("carpenter", &["KeyRing_EagleFlag", "KeyRing_PineTree"]),
    ("constructionworker", &["KeyRing_EagleFlag"]),
    ("electrician", &["KeyRing_EagleFlag"]),
    ("engineer", &["KeyRing_EagleFlag"]),
    ("farmer", &["KeyRing_EagleFlag"]),
    ("fireofficer", &["KeyRing_EagleFlag"]),
    ("fisherman", &["KeyRing_Bass"]),
    ("mechanics", &["KeyRing_EagleFlag", "KeyRing_Panther"]),
    ("metalworker", &["KeyRing_EagleFlag", "KeyRing_Panther"]),
    ("nurse", &["KeyRing_Kitty", "KeyRing_RainbowStar"]),
    ("parkranger", &["KeyRing_PineTree"]),
    ("policeofficer", &["KeyRing_EagleFlag"]),
    (
        "repairman",
        &[
            "KeyRing_EagleFlag",
            "KeyRing_EightBall",
            "KeyRing_Panther",
            "KeyRing_Sexy",
        ],
    ),
    ("veteran", &["KeyRing_EagleFlag"]),
];

fn text(translator: &mut Translator, key: &str, args: &[&str]) -> Result<String, String> {
    let args: Vec<FormatArg> = args
        .iter()
        .map(|a| FormatArg::Str((*a).to_owned()))
        .collect();
    translator.get_text(key, &args)
}

/// `InventoryItem.setName`: the name is cut to 256 characters.
fn set_name(w: &mut World, item: ItemId, name: String) {
    w.items[item].name = name.chars().take(256).collect();
}

impl World<'_> {
    /// `ItemContainer.AddItem(String type)` for a script whose `OnCreate` is `ItemCodeOnCreate.onCreateRandomColor` or
    /// one of its ID card functions: `InventoryItemFactory.CreateItem` draws the item, then `initialiseItem` runs the OnCreate (here
    /// natively), then the container takes the item. Any other OnCreate stays unported (`add_item_type`).
    pub fn add_item_type_native_on_create(
        &mut self,
        c: ContainerId,
        type_name: &str,
        host: &mut SpawnHost,
    ) -> Result<Option<ItemId>, String> {
        let Some(si) = self.scripts.find_item(type_name) else {
            return Ok(None);
        };
        let on_create =
            script_str(self.scripts.item(si), "luaCreate").map(|f| crate::java::trim(f).to_owned());
        let Some(on_create) = on_create else {
            return self.add_item_type(c, type_name);
        };
        // ItemCodeOnCreate.onCreateRandomColor(item): setCustomColor(item, Colors.GetRandomColor())
        if on_create == "ItemCodeOnCreate.onCreateRandomColor" && !self.scripts.is_obsolete(si) {
            let colors = crate::zombie::core::colors::Colors::new();
            let mut on_create = |item: &mut LiveItem, rand: &mut RandAbstract<Random>| {
                let pick = rand.next_range(0, colors.get_colors_count() as i32 - 1);
                let color = colors
                    .get_color_from_index(pick)
                    .ok_or("Colors.GetRandomColor out of range")?;
                let color = colors.color_at(color);
                item.col = [color.r, color.g, color.b, color.a];
                (item.color_red, item.color_green, item.color_blue) = (color.r, color.g, color.b);
                item.custom_color = true;
                Ok(())
            };
            let item = self.create_item_with_on_create(type_name, &mut on_create)?;
            return Ok(item.map(|item| self.take_created(c, item)));
        }
        let female = match on_create.as_str() {
            "ItemCodeOnCreate.onCreateIDCard" => None,
            "ItemCodeOnCreate.onCreateIDCardFemale" => Some(true),
            "ItemCodeOnCreate.onCreateIDCardMale" => Some(false),
            other => return Err(format!("not ported: OnCreate ({other})")),
        };
        if self.scripts.is_obsolete(si) {
            return Ok(None);
        }
        // ItemCodeOnCreate.onCreateIDCard(item), run by `initialiseItem` inside the factory, before the item id is drawn
        let mut on_create = |item: &mut LiveItem, rand: &mut RandAbstract<Random>| {
            // `Rand.NextBool(2)` for the unspecified one
            let female = match female {
                Some(f) => f,
                None => rand.next_bool(2),
            };
            let forename = host.survivors.get_random_forename(female, rand)?;
            let surname = host.survivors.get_random_surname(rand)?;
            let name = text(
                host.translator,
                "IGUI_ItemWithDisplayName",
                &[&item.name, &format!("{forename} {surname}")],
            )?;
            item.name = name.chars().take(256).collect();
            // `if (item instanceof Literature literature) literature.setLockedBy(String.valueOf(Rand.Next(1000000)))`
            if let Kind::Literature(l) = &mut item.kind {
                l.locked_by = Some(rand.next(1_000_000).to_string());
            }
            Ok(())
        };
        let Some(item) = self.create_item_with_on_create(type_name, &mut on_create)? else {
            return Ok(None);
        };
        Ok(Some(self.take_created(c, item)))
    }

    /// The container's side of `ItemContainer.AddItem` for a new item.
    fn take_created(&mut self, c: ContainerId, item: ItemId) -> ItemId {
        self.items[item].container = Some(c);
        self.containers[c].items.push(item);
        self.add_to_process_items(item);
        item
    }
}

/// `InventoryItem.nameAfterDescriptor(desc)`: `Translator.getText(displayName) + ": " + forename + " " + surname`.
/// The display name is the script's (`originalName`: the name before any `setName`; an already translated text comes
/// back from `Translator.getText` unchanged).
fn name_after_descriptor(w: &mut World, item: ItemId, who: &SpawnCharacter) {
    let name = format!(
        "{}: {} {}",
        w.items[item].original_name, who.forename, who.surname
    );
    set_name(w, item, name);
}

/// `SpawnItems.GenerateSpecialKeyRing`: every trait's key rings, then the profession's.
fn generate_special_key_ring(who: &SpawnCharacter, key_rings: &mut Vec<&'static str>) {
    for t in who.traits {
        if let Some((_, rings)) = TRAIT_KEY_RINGS.iter().find(|(id, _)| *id == t.as_str()) {
            key_rings.extend(rings.iter());
        }
    }
    let Some(p) = who.profession else { return };
    if let Some((_, rings)) = PROFESSION_KEY_RINGS.iter().find(|(id, _)| *id == p) {
        key_rings.extend(rings.iter());
    }
}

/// `IsoGameCharacter.createKeyRing(ItemKey)`: the key ring with its name; 40% of the time (`Rand`), a character in a
/// building gets a `Base.Key1` of that building in it.
fn create_key_ring(
    w: &mut World,
    root: ContainerId,
    key_ring: &str,
    who: &SpawnCharacter,
    host: &mut SpawnHost,
) -> Result<ItemId, String> {
    let ring = w
        .add_item_type(root, &format!("Base.{key_ring}"))?
        .ok_or_else(|| format!("missing key ring Base.{key_ring}"))?;
    let name = text(
        host.translator,
        "IGUI_KeyRingName",
        &[who.forename, who.surname],
    )?;
    set_name(w, ring, name);
    if w.rand.next(100) < 40 {
        if let Some(building_key) = who.building_key {
            let inner = match w.items[ring].kind {
                Kind::KeyRing {
                    container: Some(c), ..
                } => c,
                _ => return Err("key ring without a container".into()),
            };
            let key = w
                .add_item_type(inner, "Base.Key1")?
                .ok_or("missing Base.Key1")?;
            w.set_key_id(key, building_key);
        }
    }
    Ok(ring)
}

/// SpawnItems.OnNewGame(playerObj, square) for a single-player game on an ordinary map. `lua_rand` is
/// `RandLua.INSTANCE` (what `ZombRand` draws); `w.rand` is `Rand` (what the Java it calls draws).
pub fn on_new_game(
    w: &mut World,
    root: ContainerId,
    who: &SpawnCharacter,
    host: &mut SpawnHost,
    lua_rand: &mut RandAbstract<Random>,
) -> Result<(), String> {
    // add an ID card: ZombRand(100) < SpecialKeyRingChance gives a passport
    let id_type = if lua_rand.next_long(100) < SPECIAL_KEY_RING_CHANCE {
        "Base.Passport"
    } else {
        "Base.IDcard"
    };
    if let Some(card) = w.add_item_type_native_on_create(root, id_type, host)? {
        name_after_descriptor(w, card, who);
    }
    if who.traits.iter().any(|t| t == "speeddemon")
        && lua_rand.next_long(100) < SPECIAL_KEY_RING_CHANCE
    {
        let ticket = w
            .add_item_type_native_on_create(root, "Base.SpeedingTicket", host)?
            .ok_or("missing Base.SpeedingTicket")?;
        name_after_descriptor(w, ticket, who);
    }
    if let Some(p) = who.profession {
        // add a badge if a character has a suitable profession
        if matches!(p, "parkranger" | "policeofficer" | "fireofficer") {
            let badge = w
                .add_item_type_native_on_create(root, "Base.Badge", host)?
                .ok_or("missing Base.Badge")?;
            name_after_descriptor(w, badge, who);
        }
        // add a pager if a character is a doctor
        if p == "doctor" {
            w.add_item_type_native_on_create(root, "Base.Pager", host)?;
        }
    }
    let mut key_rings: Vec<&'static str> = Vec::new();
    if lua_rand.next_long(100) < SPECIAL_KEY_RING_CHANCE {
        generate_special_key_ring(who, &mut key_rings);
    }
    if key_rings.is_empty() {
        key_rings.push("KeyRing");
    }
    let pick = lua_rand.next_long(key_rings.len() as i64) as usize;
    create_key_ring(w, root, key_rings[pick], who, host)?;
    Ok(())
}

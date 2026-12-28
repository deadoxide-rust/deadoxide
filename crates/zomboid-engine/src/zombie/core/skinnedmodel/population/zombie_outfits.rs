//! Ordinary default zombie outfit branch, based on installed Lua definitions,
//! clothing.xml, script item links and ClothingItem XML. Special zone selection,
//! and blood/dirt/hole generation are not simulated here.
use super::{
    clothing_decals::ClothingDecals, clothing_item::ClothingItem,
    clothing_item_reference::ClothingItemReference, outfit_manager::OutfitManager,
    outfit_rng::OutfitRng,
};
use crate::{
    java::JavaRandom,
    zombie::{
        core::{
            random::rand_abstract::RandAbstract, skinnedmodel::visual::item_visual::ItemVisual,
        },
        file_guid_table::FileGuidTable,
        persistent_outfits::{Outfitter, PersistentOutfits, FEMALE_BIT, NO_HAT_BIT},
        scripting::{item::Value, script_manager::ScriptManager},
    },
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug)]
pub struct OutfitGarment {
    pub asset: ClothingItem,
    pub visual: ItemVisual,
    pub location: String,
}
#[derive(Clone, Debug)]
pub struct DressedZombie {
    pub name: String,
    pub persistent_id: i32,
    pub female: bool,
    pub garments: Vec<OutfitGarment>,
    pub hair_color: [i32; 3],
    pub hair_model: String,
    pub beard_model: Option<String>,
}
#[derive(Clone, Debug)]
struct Choice {
    name: String,
    chance: f32,
    gender: Option<String>,
    room: Option<String>,
}
#[derive(Clone, Debug)]
struct ScriptLink {
    full_type: String,
    location: String,
    chance_to_fall: i32,
}
pub struct ZombieOutfits {
    root: PathBuf,
    manager: OutfitManager,
    guids: FileGuidTable,
    persistent: PersistentOutfits,
    decals: Option<ClothingDecals>,
    choices: Vec<Choice>,
    defaults: HashMap<String, Vec<String>>,
    links: HashMap<String, ScriptLink>,
    locations: Vec<String>,
    exclusive: HashSet<(String, String)>,
    multi: HashSet<String>,
    styles: StyleAssets,
    underwear: UnderwearAssets,
    world_age_days: f32,
}
fn normalized(s: &str) -> String {
    s.rsplit(':')
        .next()
        .unwrap_or(s)
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}
fn quoted(s: &str) -> Option<String> {
    let s = s.trim();
    s.strip_prefix('"')?.split('"').next().map(str::to_owned)
}
fn active_lines(s: &str) -> impl Iterator<Item = &str> {
    s.lines()
        .map(|l| l.split("--").next().unwrap_or("").trim())
        .filter(|l| !l.is_empty())
}
fn parse_choices(s: &str) -> Result<Vec<Choice>, String> {
    let mut choices = Vec::new();
    for l in active_lines(s) {
        let Some(rest) = l.strip_prefix("table.insert(ZombiesZoneDefinition.Default,") else {
            continue;
        };
        let body = rest
            .trim()
            .strip_prefix('{')
            .and_then(|r| r.split('}').next())
            .ok_or("unsupported default outfit table")?;
        let fields: HashMap<_, _> = body
            .split(',')
            .filter_map(|f| f.split_once('='))
            .map(|(k, v)| (k.trim(), v.trim()))
            .collect();
        let name = fields
            .get("name")
            .and_then(|v| quoted(v))
            .ok_or("default outfit name")?;
        let chance = fields
            .get("chance")
            .and_then(|v| v.parse::<f32>().ok())
            .filter(|v| v.is_finite() && *v >= 0.)
            .ok_or("default outfit chance")?;
        choices.push(Choice {
            name,
            chance,
            gender: fields.get("gender").and_then(|v| quoted(v)),
            room: fields.get("room").and_then(|v| quoted(v)),
        });
    }
    if choices.is_empty() {
        return Err("no authored default zombie outfit choices".into());
    }
    Ok(choices)
}
fn parse_defaults(s: &str) -> Result<HashMap<String, Vec<String>>, String> {
    let mut out = HashMap::new();
    let mut group = String::new();
    for l in active_lines(s) {
        if let Some(rest) = l.strip_prefix("DefaultClothing.") {
            group = rest.split('=').next().unwrap_or("").trim().into();
            continue;
        }
        if let Some((key, rhs)) = l.split_once('=') {
            let Some(body) = rhs
                .trim()
                .strip_prefix('{')
                .and_then(|r| r.split('}').next())
            else {
                continue;
            };
            let list = body.split(',').filter_map(quoted).collect::<Vec<_>>();
            if !group.is_empty() {
                out.insert(format!("{group}.{}", key.trim()), list);
            }
        }
    }
    if out.is_empty() {
        return Err("missing DefaultClothing definitions".into());
    }
    Ok(out)
}
fn slots(s: &str) -> (Vec<String>, HashSet<(String, String)>, HashSet<String>) {
    let mut order = Vec::new();
    let mut exclusive = HashSet::new();
    let mut multi = HashSet::new();
    for l in active_lines(s) {
        let args: Vec<_> = l
            .split("ItemBodyLocation.")
            .skip(1)
            .map(|v| {
                normalized(
                    v.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                        .next()
                        .unwrap_or(""),
                )
            })
            .collect();
        if l.starts_with("group:getOrCreateLocation(")
            && args.len() == 1
            && !order.contains(&args[0])
        {
            order.push(args[0].clone());
        }
        if l.starts_with("group:setExclusive(") && args.len() == 2 {
            exclusive.insert((args[0].clone(), args[1].clone()));
            exclusive.insert((args[1].clone(), args[0].clone()));
        }
        if l.starts_with("group:setMultiItem(") && args.len() == 1 && l.contains(", true") {
            multi.insert(args[0].clone());
        }
    }
    (order, exclusive, multi)
}
impl ZombieOutfits {
    pub fn load<R: JavaRandom>(
        root: &Path,
        scripts: &ScriptManager,
        persistent_bytes: Option<&[u8]>,
        rand: &mut RandAbstract<R>,
    ) -> Result<Self, String> {
        let mods = crate::zombie::modding::loaded_mods::of(root);
        let read = |rel: &str| {
            std::fs::read_to_string(mods.path(root, rel)).map_err(|e| format!("{rel}: {e}"))
        };
        let manager = OutfitManager::init(root)?.ok_or("missing clothing.xml")?;
        let guids = FileGuidTable::of_game_and_mods(root)?;
        let mut persistent = PersistentOutfits::default();
        persistent.init(&manager, false, &mut |n| rand.next(n));
        if let Some(bytes) = persistent_bytes {
            persistent.load(bytes)?;
        }
        let choices = parse_choices(&read("media/lua/shared/NPCs/ZombiesZoneDefinition.lua")?)?;
        let defaults = parse_defaults(&read("media/lua/shared/Definitions/DefaultClothing.lua")?)?;
        let (locations, exclusive, multi) =
            slots(&read("media/lua/shared/NPCs/BodyLocations.lua")?);
        if locations.is_empty() {
            return Err("missing original body locations".into());
        }
        let mut links = HashMap::new();
        for i in scripts.all_items() {
            let item = &scripts.items[i];
            let Some(Value::Str(Some(name))) = item.get("clothingItem") else {
                continue;
            };
            let Some((_, location)) = item
                .unported
                .iter()
                .find(|(k, _)| k == "bodylocation")
                .or_else(|| item.unported.iter().find(|(k, _)| k == "canbeequipped"))
            else {
                continue;
            };
            links.insert(
                name.clone(),
                ScriptLink {
                    full_type: item.full_name(),
                    location: normalized(location),
                    chance_to_fall: match item.get("chanceToFall") {
                        Some(Value::I32(v)) => *v,
                        _ => 0,
                    },
                },
            );
        }
        if links.is_empty() {
            return Err("no clothing script item links".into());
        }
        Ok(Self {
            root: root.into(),
            manager,
            guids,
            persistent,
            decals: ClothingDecals::init(root),
            choices,
            defaults,
            links,
            locations,
            exclusive,
            multi,
            styles: StyleAssets::load(root)?,
            underwear: UnderwearAssets::parse(&read(
                "media/lua/shared/Definitions/UnderwearDefinition.lua",
            )?)?,
            world_age_days: 0.0,
        })
    }
    /// PersistentOutfits.getOutfitNames: exactly the table used for descriptor IDs.
    pub fn population_outfit_names(&self) -> &[String] {
        &self.persistent.outfit_names
    }

    pub fn set_world_age_days(&mut self, days: f32) {
        self.world_age_days = days;
    }
    /// Default-zone getRandomDefaultOutfit: weighted gender/room filter and
    /// two original Rand.Next(float) draws. Special zones are caller-owned.
    pub fn dress_default<R: JavaRandom>(
        &mut self,
        female: bool,
        room: Option<&str>,
        no_black_clothes: bool,
        rand: &mut RandAbstract<R>,
        outfit_rng: &mut OutfitRng,
    ) -> Result<DressedZombie, String> {
        let eligible: Vec<_> = self
            .choices
            .iter()
            .filter(|c| {
                c.gender
                    .as_ref()
                    .is_none_or(|g| g.eq_ignore_ascii_case(if female { "female" } else { "male" }))
                    && c.room
                        .as_ref()
                        .is_none_or(|r| room.is_some_and(|n| r.contains(n)))
            })
            .collect();
        let total = eligible.iter().map(|c| c.chance).sum::<f32>();
        let _ = rand.next_float(0., 100.);
        let choice = rand.next_float(0., total);
        let mut subtotal = 0.;
        let mut selected = None;
        for c in eligible {
            subtotal += c.chance;
            if choice < subtotal {
                selected = Some(c.name.clone());
                break;
            }
        }
        let list = if female {
            &self.manager.female_outfits
        } else {
            &self.manager.male_outfits
        };
        let name = selected
            .filter(|n| self.manager.get_specific_outfit(female, n).is_some())
            .or_else(|| {
                if list.is_empty() {
                    None
                } else {
                    Some(list[rand.next(list.len() as i32) as usize].name.clone())
                }
            })
            .ok_or("no original outfit for sex")?;
        self.dress_named(&name, female, no_black_clothes, rand, outfit_rng)
    }
    /// zombie.characters.IsoGameCharacter.dressInPersistentOutfit
    pub fn dress_named<R: JavaRandom>(
        &mut self,
        name: &str,
        female: bool,
        no_black_clothes: bool,
        rand: &mut RandAbstract<R>,
        outfit_rng: &mut OutfitRng,
    ) -> Result<DressedZombie, String> {
        let pick = |n: i32| rand.next(n);
        let id = if female {
            self.persistent.pick_outfit_female(name, &mut { pick })
        } else {
            self.persistent.pick_outfit_male(name, &mut { pick })
        };
        self.dress_persistent(id, no_black_clothes, rand, outfit_rng)
    }
    pub fn dress_persistent<R: JavaRandom>(
        &mut self,
        id: i32,
        no_black_clothes: bool,
        rand: &mut RandAbstract<R>,
        rng: &mut OutfitRng,
    ) -> Result<DressedZombie, String> {
        let id = self.persistent.get_outfit(id, &mut |n| rand.next(n));
        if id == 0 {
            return Err("invalid persistent outfit id".into());
        }
        let female = id & FEMALE_BIT != 0;
        let plain = id & !FEMALE_BIT & !NO_HAT_BIT;
        let data = self
            .persistent
            .all
            .get((plain >> 16) as usize)
            .ok_or("persistent outfit index")?;
        if data.outfitter != Outfitter::ApplyOutfit {
            return Err("custom persistent outfit not ported".into());
        }
        let name = data.outfit_name.clone();
        if data.use_seed {
            rng.set_seed(
                *self
                    .persistent
                    .seeds
                    .get(((plain & 65535) - 1) as usize)
                    .ok_or("persistent outfit variant")?,
            );
        }
        let outfit = self
            .manager
            .get_specific_outfit(female, &name)
            .ok_or("missing authored outfit")?
            .clone_outfit();
        let mut garments = self.random_underwear(female, no_black_clothes, rng)?;
        let mut selected = Vec::new();
        for r in &outfit.items {
            if let Some((_, Some(g))) = self.randomize_ref(r, no_black_clothes, rng)? {
                selected.push(g);
            }
        }
        // Outfit.Randomize: color, female haircut, male haircut, beard (both
        // sexes consume all four selections).
        let (hair_color, female_hair, male_hair, beard) =
            self.styles.randomize(&name, self.world_age_days, rng);
        let hair_model = if female { female_hair } else { male_hair };
        let beard_model = (!female).then_some(beard);
        let _ = rng.random_immutable_color(no_black_clothes, false);
        let _ = rng.random_immutable_color(no_black_clothes, false);
        if rng.next(4) == 0 {
            let _ = rng.next(200);
        }
        let _ = rng.next(16);
        let tshirt = rng.next(2) == 0;
        let decal = rng.next(4) == 0;
        let _ = rng.pick_random(&outfit.top_textures);
        let _ = rng.pick_random(&outfit.pants_textures);
        let torso_visible = !selected
            .iter()
            .any(|g| g.asset.masks.iter().any(|m| matches!(m, 1 | 12 | 13)));
        if outfit.pants {
            let key = if outfit.allow_pants_hue {
                "Pants.hue"
            } else if outfit.allow_pants_tint {
                "Pants.tint"
            } else {
                "Pants.texture"
            };
            if let Some(g) = self.default_garment(key, no_black_clothes, rng)? {
                self.insert(&mut garments, g);
            }
        }
        if outfit.top {
            let group = if tshirt {
                if decal && torso_visible && outfit.allow_tshirt_decal {
                    "TShirtDecal"
                } else {
                    "TShirt"
                }
            } else {
                "Vest"
            };
            let key = format!(
                "{group}.{}",
                if outfit.allow_top_tint {
                    "tint"
                } else {
                    "texture"
                }
            );
            if let Some(g) = self.default_garment(&key, no_black_clothes, rng)? {
                self.insert(&mut garments, g);
            }
        }
        for g in selected {
            let spawn_with = g.asset.spawn_with.clone();
            let visual = g.visual.clone();
            self.insert(&mut garments, g);
            for sub in spawn_with {
                let guid = format!("game-{sub}");
                if let Some(mut item) = self.randomize_guid(&guid, 1., no_black_clothes, rng)? {
                    item.visual.hue = visual.hue;
                    item.visual.tint = visual.tint;
                    item.visual.base_texture = visual.base_texture;
                    item.visual.texture_choice = visual.texture_choice;
                    if visual.decal.is_some() {
                        item.visual.decal = visual.decal.clone();
                    }
                    self.insert(&mut garments, item);
                }
            }
        }
        if id & NO_HAT_BIT != 0 {
            garments.retain(|g| {
                !self
                    .links
                    .get(&g.visual.clothing_item_name)
                    .is_some_and(|l| l.chance_to_fall > 0)
            });
        }
        Ok(DressedZombie {
            name,
            persistent_id: id,
            female,
            garments,
            hair_color,
            hair_model,
            beard_model,
        })
    }
    fn random_underwear(
        &mut self,
        female: bool,
        no_black: bool,
        rng: &mut OutfitRng,
    ) -> Result<Vec<OutfitGarment>, String> {
        let mut result = Vec::new();
        if rng.next(100) > self.underwear.base_chance {
            return Ok(result);
        }
        let options: Vec<_> = self
            .underwear
            .choices
            .iter()
            .filter(|d| d.female == female)
            .collect();
        let total = options.iter().map(|d| d.chance).sum::<i32>();
        if total <= 0 {
            return Ok(result);
        }
        let roll = rng.next(total);
        let mut subtotal = 0;
        let Some(choice) = options
            .into_iter()
            .find(|d| {
                subtotal += d.chance;
                roll < subtotal
            })
            .cloned()
        else {
            return Ok(result);
        };
        let bottom = self.underwear_item(&choice.bottom, no_black, rng)?;
        let bottom_tint = bottom.as_ref().and_then(|g| g.visual.tint);
        if let Some(g) = bottom {
            self.insert(&mut result, g);
        }
        if !choice.tops.is_empty() {
            let total = choice
                .tops
                .iter()
                .fold(0i32, |a, (_, c)| (a as f32 + *c) as i32);
            let roll = rng.next(total);
            let mut subtotal = 0i32;
            if let Some((name, _)) = choice.tops.iter().find(|(_, c)| {
                subtotal = (subtotal as f32 + *c) as i32;
                roll < subtotal
            }) {
                // Java draws tint matching after addClothingItem if script exists.
                let script_exists = self
                    .links
                    .values()
                    .any(|l| l.full_type.rsplit('.').next() == Some(name.as_str()));
                if script_exists {
                    let mut top = self.underwear_item(name, no_black, rng)?;
                    let same = rng.next(100) < 60;
                    if let Some(ref mut g) = top {
                        if same && bottom_tint.is_some() {
                            g.visual.tint = bottom_tint;
                        }
                    }
                    if let Some(g) = top {
                        self.insert(&mut result, g);
                    }
                }
            }
        }
        Ok(result)
    }
    fn underwear_item(
        &mut self,
        name: &str,
        no_black: bool,
        rng: &mut OutfitRng,
    ) -> Result<Option<OutfitGarment>, String> {
        let Some(asset_name) = self
            .links
            .iter()
            .find(|(_, l)| l.full_type.rsplit('.').next() == Some(name))
            .map(|(n, _)| n.clone())
        else {
            return Ok(None);
        };
        let path = format!("media/clothing/clothingItems/{asset_name}.xml");
        let Some(guid) = self.guids.get_guid_from_file_path(&path).map(str::to_owned) else {
            return Ok(None);
        };
        self.randomize_guid(&guid, 1.0, no_black, rng)
    }
    fn default_garment(
        &mut self,
        key: &str,
        no_black: bool,
        rng: &mut OutfitRng,
    ) -> Result<Option<OutfitGarment>, String> {
        let list = self
            .defaults
            .get(key)
            .ok_or_else(|| format!("missing original DefaultClothing {key}"))?;
        let Some(name) = rng.pick_random(list) else {
            return Ok(None);
        };
        let path = format!("media/clothing/clothingItems/{name}.xml");
        let guid = self
            .guids
            .get_guid_from_file_path(&path)
            .ok_or_else(|| format!("missing clothing GUID {path}"))?
            .to_owned();
        self.randomize_guid(&guid, 1., no_black, rng)
    }
    fn randomize_ref(
        &mut self,
        r: &ClothingItemReference,
        no_black: bool,
        rng: &mut OutfitRng,
    ) -> Result<Option<(String, Option<OutfitGarment>)>, String> {
        let mut subs = Vec::new();
        for child in &r.sub_items {
            subs.push(
                self.randomize_ref(child, no_black, rng)?
                    .map(|(guid, _)| guid),
            );
        }
        let picked = if subs.is_empty() {
            r.item_guid.clone()
        } else {
            let i = rng.next((subs.len() + 1) as i32) as usize;
            if i == 0 {
                r.item_guid.clone()
            } else {
                subs[i - 1].clone()
            }
        };
        let Some(guid) = picked else {
            return Ok(None);
        };
        let garment = self.randomize_guid(&guid, r.probability, no_black, rng)?;
        Ok(Some((guid, garment)))
    }
    fn randomize_guid(
        &mut self,
        guid: &str,
        probability: f32,
        no_black: bool,
        rng: &mut OutfitRng,
    ) -> Result<Option<OutfitGarment>, String> {
        let Some(asset) = self
            .manager
            .get_clothing_item(guid, &self.guids, &self.root)
            .cloned()
        else {
            return Ok(None);
        };
        if asset.failed {
            return Ok(None);
        }
        let active = rng.next_float(0., 1.) <= probability;
        let hue = if asset.allow_random_hue {
            rng.next(200) as f32 / 100. - 1.
        } else {
            0.
        };
        let tint = if asset.allow_random_tint {
            let c = rng.random_immutable_color(no_black, false);
            [c.r, c.g, c.b].map(|v| (v * 255.) as i32)
        } else {
            [255; 3]
        };
        let base_texture = rng
            .pick_random_index(asset.base_textures.len())
            .map_or(-1, |i| i as i32);
        let texture_choice = rng
            .pick_random_index(asset.texture_choices.len())
            .map_or(-1, |i| i as i32);
        let decal = match (asset.decal_group.as_deref(), &self.decals) {
            (Some(g), Some(d)) if !g.trim().is_empty() => d.get_random_decal(g, rng)?,
            _ => None,
        };
        if !active {
            return Ok(None);
        }
        let Some(name) = asset.mame.as_ref() else {
            return Ok(None);
        };
        let Some(link) = self.links.get(name) else {
            return Ok(None);
        };
        if !self.locations.contains(&link.location) {
            return Ok(None);
        }
        let visual = ItemVisual {
            full_type: link.full_type.clone(),
            clothing_item_name: name.clone(),
            tint: Some(tint),
            base_texture,
            texture_choice,
            hue,
            decal,
            ..Default::default()
        };
        Ok(Some(OutfitGarment {
            asset,
            visual,
            location: link.location.clone(),
        }))
    }
    /// The garment of an item somebody wears already, as it looks: `ItemVisual.getClothingItem`
    pub fn garment_of(&mut self, visual: &ItemVisual, location: &str) -> Option<OutfitGarment> {
        let name = &visual.clothing_item_name;
        let path = format!("media/clothing/clothingItems/{name}.xml");
        let guid = self.guids.get_guid_from_file_path(&path)?.to_owned();
        let asset = self
            .manager
            .get_clothing_item(&guid, &self.guids, &self.root)
            .filter(|a| !a.failed)?
            .clone();
        let link = self.links.get(name).map(|l| l.location.clone());
        Some(OutfitGarment {
            asset,
            visual: visual.clone(),
            location: link.unwrap_or_else(|| normalized(location)),
        })
    }
    fn insert(&self, garments: &mut Vec<OutfitGarment>, g: OutfitGarment) {
        garments.retain(|old| {
            (old.location != g.location || self.multi.contains(&g.location))
                && !self
                    .exclusive
                    .contains(&(g.location.clone(), old.location.clone()))
        });
        let index = self
            .locations
            .iter()
            .position(|l| l == &g.location)
            .unwrap_or(usize::MAX);
        let i = garments
            .iter()
            .position(|old| {
                self.locations
                    .iter()
                    .position(|l| l == &old.location)
                    .unwrap_or(usize::MAX)
                    > index
            })
            .unwrap_or(garments.len());
        garments.insert(i, g);
    }
}

#[derive(Clone, Debug, Default)]
struct UnderwearChoice {
    female: bool,
    chance: i32,
    bottom: String,
    tops: Vec<(String, f32)>,
}
struct UnderwearAssets {
    base_chance: i32,
    choices: Vec<UnderwearChoice>,
}
impl UnderwearAssets {
    fn parse(text: &str) -> Result<Self, String> {
        let mut out = Self {
            base_chance: 50,
            choices: Vec::new(),
        };
        let mut current = None;
        for l in active_lines(text) {
            if let Some(rest) = l.strip_prefix("UnderwearDefinition.baseChance") {
                out.base_chance = rest
                    .trim()
                    .trim_start_matches('=')
                    .trim()
                    .trim_end_matches(';')
                    .parse()
                    .map_err(|_| "invalid underwear base chance")?;
            } else if l.starts_with("UnderwearDefinition.") && l.ends_with("= {") {
                current = Some(UnderwearChoice::default());
            } else if let Some(ref mut d) = current {
                if l == "}" {
                    let d = current.take().ok_or("missing underwear definition")?;
                    out.choices.push(d);
                } else if let Some(rest) = l.strip_prefix("chanceToSpawn") {
                    d.chance = rest
                        .trim()
                        .trim_start_matches('=')
                        .trim()
                        .trim_end_matches(',')
                        .parse()
                        .map_err(|_| "invalid underwear chance")?;
                } else if let Some(rest) = l.strip_prefix("gender") {
                    d.female =
                        quoted(rest.trim().trim_start_matches('=')).as_deref() == Some("female");
                } else if let Some(rest) = l.strip_prefix("bottom") {
                    d.bottom = quoted(rest.trim().trim_start_matches('='))
                        .ok_or("invalid underwear bottom")?;
                } else if let Some(body) = l.strip_prefix("{name=") {
                    let (name, chance) = body.split_once(',').ok_or("invalid underwear top")?;
                    let name = quoted(name).ok_or("underwear top name")?;
                    let chance = chance
                        .trim()
                        .strip_prefix("chance=")
                        .ok_or("underwear top chance")?
                        .split('}')
                        .next()
                        .ok_or("underwear top chance")?
                        .parse()
                        .map_err(|_| "underwear top chance")?;
                    d.tops.push((name, chance));
                }
            }
        }
        if out.choices.is_empty() {
            return Err("missing original underwear definitions".into());
        }
        Ok(out)
    }
}
struct StyleAssets {
    male: Vec<String>,
    female: Vec<String>,
    beards: Vec<String>,
    colors: Vec<[i32; 3]>,
    restrictions: Vec<HashMap<String, String>>,
    outfits: Vec<HashMap<String, String>>,
}
fn chance_strings(s: &str) -> Vec<(String, f32)> {
    let mut out = Vec::new();
    let mut total = 0;
    for pair in s.split(';').filter(|p| !p.is_empty()) {
        if let Some((name, chance)) = pair.split_once(':') {
            if let Ok(c) = chance.parse::<f32>() {
                total = (total as f32 + c) as i32;
                out.push((name.to_owned(), c));
            }
        }
    }
    if total < 100 {
        out.push(("random".into(), (100 - total) as f32));
    }
    out
}
fn choose_style(s: &str, rng: &mut OutfitRng) -> Option<String> {
    if s.trim().is_empty() {
        return None;
    }
    let choice = rng.next_float(0., 100.);
    let mut subtotal = 0.;
    for (name, c) in chance_strings(s) {
        subtotal += c;
        if choice < subtotal {
            return Some(name);
        }
    }
    None
}
impl StyleAssets {
    fn load(root: &Path) -> Result<Self, String> {
        use super::beard_styles::BeardStyles;
        use super::hair_styles::{HairStyle, HairStyles};
        let mods = crate::zombie::modding::loaded_mods::of(root);
        let hairs = HairStyles::init(root).ok_or("missing hairStyles.xml")?;
        let beards = BeardStyles::init(root).ok_or("missing beardStyles.xml")?;
        let read =
            |p: &str| std::fs::read_to_string(mods.path(root, p)).map_err(|e| format!("{p}: {e}"));
        let valid = |styles: &[HairStyle]| {
            (styles.iter())
                .filter(|s| !s.no_choose)
                .map(|s| s.name.clone())
                .collect::<Vec<_>>()
        };
        let male = valid(&hairs.male_styles);
        let female = valid(&hairs.female_styles);
        // the first one is the unnamed style BeardStyles.init puts there
        let beard_list = beards.styles.iter().map(|s| s.name.clone()).collect();
        let mut colors = Vec::new();
        let creation = read("media/lua/shared/NPCs/MainCreationMethods.lua")?;
        for l in active_lines(&creation) {
            if let Some(a) = l.strip_prefix("SurvivorDesc.addHairColor(ColorInfo.new(") {
                let values = a
                    .split(',')
                    .take(3)
                    .map(|v| {
                        v.trim()
                            .strip_suffix("/255")
                            .ok_or("unsupported original hair color")?
                            .parse::<i32>()
                            .map_err(|_| "invalid hair color")
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                if values.len() == 3 {
                    colors.push([values[0], values[1], values[2]]);
                }
            }
        }
        if male.is_empty() || female.is_empty() || colors.is_empty() {
            return Err("missing original hair styles/colors".into());
        }
        let definitions = read("media/lua/shared/Definitions/HairOutfitDefinitions.lua")?;
        let mut restrictions = Vec::new();
        let mut outfits = Vec::new();
        let mut cat = HashMap::new();
        for l in active_lines(&definitions) {
            if l.starts_with("local cat =") {
                cat.clear();
            } else if let Some(rest) = l.strip_prefix("cat.") {
                if let Some((key, value)) = rest.split_once('=') {
                    cat.insert(
                        key.trim().to_owned(),
                        quoted(value)
                            .unwrap_or_else(|| value.trim().trim_end_matches(';').to_owned()),
                    );
                }
            } else if l.starts_with("table.insert(HairOutfitDefinitions.haircutDefinition,") {
                restrictions.push(std::mem::take(&mut cat));
            } else if l.starts_with("table.insert(HairOutfitDefinitions.haircutOutfitDefinition,") {
                outfits.push(std::mem::take(&mut cat));
            }
        }
        Ok(Self {
            male,
            female,
            beards: beard_list,
            colors,
            restrictions,
            outfits,
        })
    }
    fn hair(
        &self,
        name: &str,
        styles: &[String],
        key: &str,
        age: f32,
        rng: &mut OutfitRng,
    ) -> String {
        let valid = styles
            .iter()
            .filter(|style| {
                !self.restrictions.iter().any(|r| {
                    r.get("name") == Some(*style)
                        && (!r
                            .get("onlyFor")
                            .is_some_and(|o| o.split(',').any(|n| n == name))
                            || age
                                < r.get("minWorldAge")
                                    .and_then(|n| n.parse::<f32>().ok())
                                    .unwrap_or(0.0))
                })
            })
            .cloned()
            .collect::<Vec<_>>();
        let Some(mut hair) = rng.pick_random(&valid) else {
            return String::new();
        };
        for def in self
            .outfits
            .iter()
            .filter(|d| d.get("outfit").is_some_and(|n| n == name))
        {
            if let Some(value) = def.get(key).or_else(|| def.get("haircut")) {
                if let Some(chosen) = choose_style(value, rng) {
                    hair = match chosen.as_str() {
                        "null" => String::new(),
                        "random" => rng.pick_random(&valid).unwrap_or_default(),
                        _ => chosen,
                    };
                    break;
                }
            }
        }
        hair
    }
    fn randomize(
        &self,
        name: &str,
        age: f32,
        rng: &mut OutfitRng,
    ) -> ([i32; 3], String, String, String) {
        let mut color = self.colors[rng.next(self.colors.len() as i32) as usize];
        for def in self
            .outfits
            .iter()
            .filter(|d| d.get("outfit").is_some_and(|n| n == name))
        {
            if let Some(value) = def.get("haircutColor").and_then(|v| choose_style(v, rng)) {
                if value == "random" {
                    color = self.colors[rng.next(self.colors.len() as i32) as usize];
                } else {
                    let c = value
                        .split(',')
                        .filter_map(|x| x.parse::<f32>().ok())
                        .collect::<Vec<_>>();
                    if c.len() == 3 {
                        color = [c[0], c[1], c[2]].map(|v| (v * 255.) as i32);
                    }
                }
                break;
            }
        }
        let female = self.hair(name, &self.female, "femaleHaircut", age, rng);
        let male = self.hair(name, &self.male, "maleHaircut", age, rng);
        let mut beard = rng.pick_random(&self.beards).unwrap_or_default();
        for def in self
            .outfits
            .iter()
            .filter(|d| d.get("outfit").is_some_and(|n| n == name))
        {
            if let Some(value) = def.get("beard").and_then(|v| choose_style(v, rng)) {
                beard = match value.as_str() {
                    "null" => String::new(),
                    "random" => rng.pick_random(&self.beards).unwrap_or_default(),
                    _ => value,
                };
                break;
            }
        }
        (color, female, male, beard)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn authored_tables_preserve_room_and_sex_filters() {
        let lua="--table.insert(ZombiesZoneDefinition.Default,{name = \"ignore\", chance=200});\ntable.insert(ZombiesZoneDefinition.Default,{name = \"Generic01\", chance=20});\ntable.insert(ZombiesZoneDefinition.Default,{name = \"DressLong\", chance=3, gender=\"female\", room=\"bedroom\"});";
        let c = parse_choices(lua).unwrap();
        assert_eq!(c.len(), 2);
        assert_eq!(c[1].room.as_deref(), Some("bedroom"));
        assert_eq!(c[1].gender.as_deref(), Some("female"));
        let d = parse_defaults(
            "DefaultClothing.Pants = {\nhue = { \"Trousers_DefaultTEXTURE_HUE\" },\n}",
        )
        .unwrap();
        assert_eq!(d["Pants.hue"], vec!["Trousers_DefaultTEXTURE_HUE"]);
    }
    #[test]
    #[ignore = "requires installed Project Zomboid (PZ_ROOT)"]
    fn original_default_outfits_have_real_script_items_and_reproduce_seed() -> Result<(), String> {
        use crate::java::Random;
        let root = PathBuf::from(std::env::var_os("PZ_ROOT").ok_or("PZ_ROOT")?);
        let scripts = ScriptManager::load(&root)?;
        let mut rand = RandAbstract::new(Random::new(12345));
        let mut rng = OutfitRng::default();
        let mut outfits = ZombieOutfits::load(&root, &scripts, None, &mut rand)?;
        for female in [false, true] {
            let mut dressed = 0;
            for _ in 0..12 {
                let a = outfits.dress_default(female, None, false, &mut rand, &mut rng)?;
                let b = outfits.dress_persistent(a.persistent_id, false, &mut rand, &mut rng)?;
                assert_eq!(a.name, b.name);
                assert_eq!(a.female, b.female);
                assert_eq!(a.hair_model, b.hair_model);
                assert_eq!(a.hair_color, b.hair_color);
                assert_eq!(a.beard_model, b.beard_model);
                assert_eq!(
                    a.garments.iter().map(|g| &g.visual).collect::<Vec<_>>(),
                    b.garments.iter().map(|g| &g.visual).collect::<Vec<_>>()
                );
                for g in &a.garments {
                    assert!(!g.visual.full_type.is_empty());
                    assert_eq!(
                        g.asset.mame.as_deref(),
                        Some(g.visual.clothing_item_name.as_str())
                    );
                }
                if !a.garments.is_empty() {
                    dressed += 1;
                }
            }
            assert!(dressed > 8, "default outfit selection repeatedly naked");
        }
        Ok(())
    }
}

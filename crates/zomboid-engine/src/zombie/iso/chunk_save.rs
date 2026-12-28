//! Loading a chunk from a save (`map/<wx>/<wy>.bin`): zombie.iso.IsoChunk.LoadFromDiskOrBufferInternal,
//! zombie.iso.IsoGridSquare.load, zombie.iso.IsoObject.load and the `load` of each zombie.iso.objects class a vanilla
//! save holds. Object state that the scene already models (door open, window smashed, ...) goes into `ObjectKind`;
//! the rest of what the save carries is kept in `ObjectSave` / `SquareSave` / `ChunkSave`.
use super::iso_chunk::IsoChunk;
use super::iso_directions::IsoDirections;
use super::iso_grid_square::IsoGridSquare;
use super::iso_meta_grid::IsoMetaGrid;
use super::iso_object::{
    IsoCurtain, IsoDoor, IsoObject, IsoThumpable, IsoTree, IsoWindow, ObjectKind,
};
use super::objects::iso_dead_body::IsoDeadBody;
use super::sprite::iso_sprite_manager::{IsoSpriteManager, SpriteRef};
use super::sprite_details::iso_flag_type::IsoFlagType as F;
use crate::java::{self, JavaRandom};
use crate::java_nio::{
    read_string, unpack_byte_to_float_unit, BitHeaderRead, ByteBlock, ByteBuffer, ByteBufferWriter,
    HeaderSize,
};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::{KahluaTable, LuaValue};
use crate::zombie::core::properties::iso_property_type as pt;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::core::skinnedmodel::visual::human_visual::HumanVisual;
use crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
use crate::zombie::erosion::erosion_data;
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemFactory};
use crate::zombie::inventory::item_container::ItemContainer;
use crate::zombie::radio::devices::device_data::DeviceData;
use crate::zombie::scripting::item::parse_float;
use crate::zombie::world::dictionary_data::DictionaryData;

/// The highest world version this build reads (`IsoChunk.LoadFromDiskOrBufferInternal` refuses newer chunks).
pub const WORLD_VERSION: i32 = 253;

/// What chunk loading reads from the running game.
pub struct SaveLoadContext<'a, R: JavaRandom> {
    /// `IsoSpriteManager.instance`. Mutable: loading a window rewrites flags of its sprites, an overlay sprite name
    /// creates its sprite.
    pub sprites: &'a mut IsoSpriteManager,
    pub alias: &'a TilePropertyAliasMap,
    /// `WorldDictionary`: object-name and sprite-name ids.
    pub dictionary: &'a DictionaryData,
    /// `InventoryItemFactory.CreateItem(short)` and `ScriptManager.FindItem(..).getObsolete()`
    pub items: &'a dyn ItemFactory,
    /// `IsoWorld.instance.getMetaGrid()`: room ids of the squares.
    pub meta_grid: &'a mut IsoMetaGrid,
    /// `Rand`, drawn when a square's room creates its building.
    pub rand: &'a mut RandAbstract<R>,
    /// `IsoLot.InfoHeaders.containsKey(header of the chunk's 256x256 cell)`: only then do squares get room ids.
    pub has_lot_header: bool,
}

/// zombie.iso.IsoFloorBloodSplat as saved.
#[derive(Clone, Debug, PartialEq)]
pub struct FloorBloodSplat {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub r#type: i32,
    /// As saved; `IsoChunk::age_blood` clamps it to the world age.
    pub world_age: f32,
    pub index: i32,
}

/// The chunk-level part of a chunk save that the scene does not use.
#[derive(Clone, Debug, PartialEq)]
pub struct ChunkSave {
    pub world_version: i32,
    /// The saved length or CRC differs from the bytes read (the original only logs this).
    pub length_mismatch: bool,
    pub crc_mismatch: bool,
    /// Bytes of the file left after the load (the original does not look at them).
    pub unread: usize,
    pub blending_done_full: bool,
    pub blending_modified: [bool; 4],
    pub blending_done_partial: bool,
    pub blending_depth: [i8; 4],
    pub attachments_done_full: bool,
    pub attachments_state: [bool; 5],
    /// zombie.iso.IsoChunk.attachmentsPartial: SquareCoord (x, y, z)
    pub attachments_partial: Option<Vec<(i32, i32, i32)>>,
    pub floor_blood_splats: Vec<FloorBloodSplat>,
    pub erosion: erosion_data::Chunk,
    pub generators_touching_this_chunk: Option<Vec<(i32, i32, i32)>>,
    pub loot_respawn_hour: i32,
    pub spawned_rooms: Vec<i64>,
}

impl Default for ChunkSave {
    /// The field initialisers of zombie.iso.IsoChunk (`blendingDepth` is `BlendDirection.*.defaultDepth`).
    fn default() -> Self {
        ChunkSave {
            world_version: 0,
            length_mismatch: false,
            crc_mismatch: false,
            unread: 0,
            blending_done_full: false,
            blending_modified: [false; 4],
            blending_done_partial: false,
            blending_depth: [7, 0, 7, 0],
            attachments_done_full: true,
            attachments_state: [true; 5],
            attachments_partial: None,
            floor_blood_splats: Vec::new(),
            erosion: erosion_data::Chunk {
                e_tick_stamp: -1,
                epoch: -1,
                ..erosion_data::Chunk::default()
            },
            generators_touching_this_chunk: None,
            loot_respawn_hour: -1,
            spawned_rooms: Vec::new(),
        }
    }
}

/// The square-level part of a chunk save that the scene does not use.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SquareSave {
    pub erosion: erosion_data::Square,
    pub overlay_done: bool,
    pub burnt_out: bool,
    pub have_sheet_rope: bool,
    /// Saved trap location; original load discards it at runtime. Retained for native export.
    pub trap_position: Option<(i32, i32, i32)>,
    pub mod_data: Option<KahluaTable>,
    /// zombie.iso.IsoGridSquare.worldObjects: indices into `objects`.
    pub world_objects: Vec<usize>,
    /// zombie.iso.IsoGridSquare.staticMovingObjects (only corpses in vanilla saves).
    pub static_moving_objects: Vec<IsoDeadBody>,
    /// The `vis` byte (`setIsSeen` per player; ignored by clients and servers).
    pub vis: i8,
}

/// An attached sprite (zombie.iso.sprite.IsoSpriteInstance) as saved.
#[derive(Clone, Debug, PartialEq)]
pub struct AttachedSave {
    pub flip: bool,
    pub copy_target_alpha: bool,
    pub multiply_object_alpha: bool,
    /// offX, offY, offZ, tintr, tintg, tintb (`None`: 0, 0, 0, 1, 1, 1)
    pub data: Option<[f32; 6]>,
    pub alpha: Option<f32>,
}

/// zombie.iso.IsoWallBloodSplat: a blood overlay on a wall.
#[derive(Clone, Debug, PartialEq)]
pub struct WallBloodSplat {
    /// As saved; `None` for an "overlay_blood_*" attached sprite, which the original dates to the current world age.
    pub world_age: Option<f32>,
    pub sprite: Option<SpriteRef>,
}

/// zombie.iso.objects.IsoLightSwitch, the saved fields.
#[derive(Clone, Debug, PartialEq)]
pub struct LightSwitchSave {
    pub light_room: bool,
    pub room_id: i64,
    pub activated: bool,
    /// `activated` came from `room.def.lightsActive` (the square has a room and the switch lights it).
    pub activated_from_room: bool,
    pub can_be_modified: bool,
    pub use_battery: bool,
    pub has_battery: bool,
    pub bulb_item: Option<String>,
    pub power: f32,
    pub delta: f32,
    pub primary: [f32; 3],
    pub last_minute_stamp: i64,
    pub bulb_burn_minutes: i32,
    pub street_light: bool,
}

impl Default for LightSwitchSave {
    /// The field initialisers of zombie.iso.objects.IsoLightSwitch.
    fn default() -> Self {
        LightSwitchSave {
            light_room: false,
            room_id: -1,
            activated: false,
            activated_from_room: false,
            can_be_modified: false,
            use_battery: false,
            has_battery: false,
            bulb_item: Some("Base.LightBulb".into()),
            power: 0.0,
            delta: 2.5e-4,
            primary: [1.0; 3],
            last_minute_stamp: -1,
            bulb_burn_minutes: -1,
            street_light: false,
        }
    }
}

/// zombie.iso.objects.IsoMannequin, the saved fields (its container is the object's first container).
#[derive(Clone, Debug, PartialEq)]
pub struct MannequinSave {
    pub dir: i32,
    pub init: bool,
    pub female: bool,
    pub zombie: bool,
    pub skeleton: bool,
    pub mannequin_script_name: String,
    pub pose: String,
    pub human_visual: HumanVisual,
    /// (body location, index into the saved items)
    pub worn_items: Vec<(String, i16)>,
}

impl Default for MannequinSave {
    /// A mannequin made from the map, before `addToWorld`. NOT PORTED: `initOutfit` (script, pose, clothes); a file
    /// written in this state has `init` false, so the original dresses the mannequin when it loads the chunk.
    fn default() -> Self {
        MannequinSave {
            dir: IsoDirections::N.ordinal() as i32,
            init: false,
            female: false,
            zombie: false,
            skeleton: false,
            mannequin_script_name: String::new(),
            pose: String::new(),
            human_visual: HumanVisual::default(),
            worn_items: Vec::new(),
        }
    }
}

/// zombie.iso.objects.IsoWorldInventoryObject, the saved fields.
#[derive(Clone, Debug, PartialEq)]
pub struct WorldInventorySave {
    pub xoff: f32,
    pub yoff: f32,
    pub zoff: f32,
    pub offset_x: f32,
    pub offset_y: f32,
    pub item: Option<InventoryItem>,
    pub raw_item: Vec<u8>,
    pub drop_time: f64,
    pub ignore_remove_sandbox: bool,
    pub extended_placement: bool,
}

/// The saved fields of the object's class beyond what `ObjectKind` holds.
#[derive(Clone, Debug, PartialEq)]
pub enum ClassSave {
    None,
    Door {
        health: i32,
        max_health: i32,
        key_id: i32,
        has_curtain: bool,
        curtain_open: bool,
        curtain_inside: bool,
    },
    Window {
        health: i32,
        max_health: i32,
    },
    Curtain {
        health: i32,
        barricade_strength: i32,
    },
    LightSwitch(LightSwitchSave),
    Barbecue {
        lit: bool,
        last_update_time: f32,
        minutes_since_extinguished: i32,
        normal: Option<SpriteRef>,
        no_tank: Option<SpriteRef>,
    },
    Fireplace {
        fuel_amount_minutes: i32,
        lit: bool,
        last_update_time: f32,
        minutes_since_extinguished: i32,
    },
    /// zombie.iso.objects.IsoCompost
    Compost {
        compost: f32,
        last_updated: f32,
        health: i32,
        max_health: i32,
    },
    Stove {
        activated: bool,
        seconds_timer: i32,
        max_temperature: f32,
        first_turn_on: bool,
        broken: bool,
    },
    Generator(GeneratorSave),
    /// zombie.iso.objects.IsoFire
    Fire(Box<super::iso_fire::IsoFire>),
    Trap(Box<TrapSave>),
    /// zombie.iso.objects.IsoCarBatteryCharger
    Charger(Box<ChargerSave>),
    /// zombie.iso.objects.IsoFeedingTrough
    FeedingTrough(super::objects::animal_objects::FeedingTroughSave),
    /// zombie.iso.objects.IsoHutch
    Hutch(super::objects::animal_objects::HutchSave),
    /// zombie.iso.objects.IsoAnimalTrack
    AnimalTrack(Box<super::objects::animal_objects::AnimalTrackSave>),
    /// ClothingWasherLogic
    Washer {
        activated: bool,
        last_update: f32,
    },
    /// ClothingDryerLogic
    Dryer {
        activated: bool,
    },
    /// IsoCombinationWasherDryer: `dryer` selects the active logic.
    WasherDryer {
        dryer: bool,
        washer_activated: bool,
        washer_last_update: f32,
        dryer_activated: bool,
    },
    WaveSignal(Option<DeviceData>),
    Mannequin(Box<MannequinSave>),
    WorldInventory(Box<WorldInventorySave>),
}

/// The saved fields of a zombie.iso.objects.IsoTrap.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrapSave {
    pub sensor_range: i32,
    pub fire_starting_chance: i32,
    pub fire_starting_energy: i32,
    pub fire_range: i32,
    pub explosion_power: i32,
    pub explosion_range: i32,
    pub explosion_duration: i32,
    pub explosion_start_time: f32,
    pub smoke_range: i32,
    pub noise_range: i32,
    pub noise_duration: i32,
    pub noise_start_time: f32,
    pub extra_damage: f32,
    pub remote_control_id: i32,
    pub timer_before_explosion: i32,
    pub count_down_sound: Option<String>,
    pub explosion_sound: Option<String>,
    /// `weapon`, and the bytes `saveWithSize` writes of it
    pub item: Option<Box<InventoryItem>>,
    pub raw_item: Vec<u8>,
    /// not saved
    pub instant_explosion: bool,
}

impl TrapSave {
    /// zombie.iso.objects.IsoTrap.isExploding
    pub fn is_exploding(&self) -> bool {
        self.explosion_duration > 0 && self.explosion_start_time > 0.0
    }

    /// zombie.iso.objects.IsoTrap.save, after IsoObject's part
    pub fn save(&self, w: &mut ByteBufferWriter) {
        for v in [
            self.sensor_range,
            self.fire_starting_chance,
            self.fire_starting_energy,
            self.fire_range,
            self.explosion_power,
            self.explosion_range,
            self.explosion_duration,
        ] {
            w.put_int(v);
        }
        w.put_float(self.explosion_start_time);
        w.put_int(self.smoke_range);
        w.put_int(self.noise_range);
        w.put_int(self.noise_duration);
        w.put_float(self.noise_start_time);
        w.put_float(self.extra_damage);
        w.put_int(self.remote_control_id);
        w.put_int(self.timer_before_explosion);
        crate::java_nio::write_string(w, self.count_down_sound.as_deref());
        crate::java_nio::write_string(w, self.explosion_sound.as_deref());
        if self.raw_item.is_empty() {
            w.put(0);
        } else {
            w.put(1);
            w.put_bytes(&self.raw_item);
        }
    }
}

/// zombie.iso.objects.IsoTrap.load, after IsoObject's part.
fn load_trap<R: JavaRandom>(
    b: &mut ByteBuffer,
    world_version: i32,
    ctx: &mut SaveLoadContext<R>,
) -> Result<TrapSave, String> {
    let mut v = TrapSave {
        sensor_range: b.get_int()?,
        fire_starting_chance: b.get_int()?,
        fire_starting_energy: b.get_int()?,
        fire_range: b.get_int()?,
        explosion_power: b.get_int()?,
        explosion_range: b.get_int()?,
        ..TrapSave::default()
    };
    if world_version >= 219 {
        v.explosion_duration = b.get_int()?;
        v.explosion_start_time = b.get_float()?;
    }
    v.smoke_range = b.get_int()?;
    v.noise_range = b.get_int()?;
    v.noise_duration = b.get_int()?;
    v.noise_start_time = b.get_float()?;
    v.extra_damage = b.get_float()?;
    v.remote_control_id = b.get_int()?;
    v.timer_before_explosion = b.get_int()?;
    v.count_down_sound = Some(read_string(b)?);
    let sound = read_string(b)?;
    v.explosion_sound = Some(match sound.as_str() {
        "bigExplosion" => "BigExplosion".to_string(),
        "smallExplosion" => "SmallExplosion".to_string(),
        "feedback" => "NoiseTrapExplosion".to_string(),
        _ => sound,
    });
    if b.get()? != 0 {
        let start = b.position();
        let factory = RandItems::new(ctx.items, &mut *ctx.rand);
        v.item = InventoryItem::load_item(b, world_version, &factory)?.map(Box::new);
        if v.item.is_some() {
            v.raw_item = b.array()[start..b.position()].to_vec();
        }
    }
    Ok(v)
}

/// An item an object keeps, and the bytes `saveWithSize` writes of it.
#[derive(Clone, Debug, PartialEq)]
pub struct SavedItem {
    pub item: InventoryItem,
    pub raw: Vec<u8>,
}

/// The saved fields of a zombie.iso.objects.IsoCarBatteryCharger.
#[derive(Clone, Debug, PartialEq)]
pub struct ChargerSave {
    pub item: Option<SavedItem>,
    pub battery: Option<SavedItem>,
    pub activated: bool,
    pub last_update: f32,
    pub charge_rate: f32,
}

impl Default for ChargerSave {
    /// The field initialisers.
    fn default() -> Self {
        ChargerSave {
            item: None,
            battery: None,
            activated: false,
            last_update: -1.0,
            charge_rate: 0.166_666_67,
        }
    }
}

impl ChargerSave {
    /// zombie.iso.objects.IsoCarBatteryCharger.save, after IsoObject's part
    pub fn save(&self, w: &mut ByteBufferWriter) {
        for item in [&self.item, &self.battery] {
            match item {
                Some(v) => {
                    w.put(1);
                    w.put_bytes(&v.raw);
                }
                None => w.put(0),
            }
        }
        w.put(i8::from(self.activated));
        w.put_float(self.last_update);
        w.put_float(self.charge_rate);
    }
}

/// `if (bb.get() != 0) InventoryItem.loadItem(bb, worldVersion)`
fn load_saved_item<R: JavaRandom>(
    b: &mut ByteBuffer,
    world_version: i32,
    ctx: &mut SaveLoadContext<R>,
) -> Result<Option<SavedItem>, String> {
    if b.get()? == 0 {
        return Ok(None);
    }
    let start = b.position();
    let factory = RandItems::new(ctx.items, &mut *ctx.rand);
    let item = InventoryItem::load_item(b, world_version, &factory)?;
    let raw = b.array()[start..b.position()].to_vec();
    Ok(item.map(|item| SavedItem { item, raw }))
}

/// The saved fields of a zombie.iso.objects.IsoGenerator.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GeneratorSave {
    pub connected: bool,
    pub activated: bool,
    pub fuel: f32,
    pub condition: i32,
    pub last_hour: i32,
    /// `totalPowerUsing`, saved as `totalPowerDraw` in the mod data
    pub total_power_using: f32,
}

impl Default for GeneratorSave {
    fn default() -> Self {
        GeneratorSave {
            connected: false,
            activated: false,
            fuel: 0.0,
            condition: 0,
            last_hour: -1,
            total_power_using: 0.0,
        }
    }
}

/// The part of zombie.iso.IsoObject that only saves set.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectSave {
    pub sprite_id: i32,
    pub attached: Vec<AttachedSave>,
    pub wall_blood_splats: Vec<WallBloodSplat>,
    pub name: Option<String>,
    pub sprite_name: Option<String>,
    pub custom_color: Option<[f32; 3]>,
    pub do_not_sync: bool,
    /// The object's container, then its secondary containers.
    pub containers: Vec<ItemContainer>,
    pub mod_data: Option<KahluaTable>,
    pub special_tooltip: bool,
    pub key_id: i32,
    pub uses_external_water_source: bool,
    pub sheet_rope_health: Option<f32>,
    pub overlay_sprite: Option<SpriteRef>,
    pub overlay_sprite_color: Option<[f32; 4]>,
    pub moved_thumpable: bool,
    /// GameEntity components: (component id, raw bytes after the id).
    pub components: Vec<(i16, Vec<u8>)>,
    pub sprite_model_name: Option<String>,
    /// IsoObject.isUnplugged
    pub unplugged: bool,
    pub class: ClassSave,
}

impl Default for ObjectSave {
    fn default() -> Self {
        ObjectSave {
            sprite_id: -1,
            attached: Vec::new(),
            wall_blood_splats: Vec::new(),
            name: None,
            sprite_name: None,
            custom_color: None,
            do_not_sync: false,
            containers: Vec::new(),
            mod_data: None,
            special_tooltip: false,
            key_id: -1,
            uses_external_water_source: false,
            sheet_rope_health: None,
            overlay_sprite: None,
            overlay_sprite_color: None,
            moved_thumpable: false,
            components: Vec::new(),
            sprite_model_name: None,
            unplugged: false,
            class: ClassSave::None,
        }
    }
}

/// zombie.iso.IsoChunk.readFlags
fn read_flags<const N: usize>(b: &mut ByteBuffer) -> Result<[bool; N], String> {
    let val = i32::from(b.get()?);
    let mut ret = [false; N];
    let mut pow = 1;
    for r in &mut ret {
        *r = val & pow == pow;
        pow *= 2;
    }
    Ok(ret)
}

/// zombie.entity.GameEntity.loadEntity: a count, then one ByteBlock per component. The component loads are not
/// ported; each block is kept as (component id, bytes) and skipped as `safelyForceSkipOnEnd` allows.
pub fn load_entity(b: &mut ByteBuffer) -> Result<Vec<(i16, Vec<u8>)>, String> {
    let count = b.get()?;
    let mut out = Vec::new();
    for _ in 0..count.max(0) {
        let block = ByteBlock::start(b)?;
        let start = b.position();
        let id = b.get_short()?;
        block.skip_and_end(b)?;
        let end = b.position();
        out.push((id, b.array().get(start + 2..end).unwrap_or(&[]).to_vec()));
    }
    Ok(out)
}

/// zombie.iso.objects.IsoWindow.load (sprite part): the closed sprite gets the window flags of its side and lends its
/// properties and type to the smashed, open and glass-removed sprites.
pub fn window_sprites(
    sm: &mut IsoSpriteManager,
    north: bool,
    closed: Option<SpriteRef>,
    others: [Option<SpriteRef>; 3],
) {
    let Some(closed) = closed else { return };
    {
        let p = &mut sm.sprite_mut(closed).properties;
        if north {
            p.set(F::cutN);
            p.set(F::windowN);
        } else {
            p.set(F::cutW);
            p.set(F::windowW);
        }
    }
    for other in others.into_iter().flatten() {
        if other != closed {
            let props = sm.sprite(closed).properties.clone();
            let tile_type = sm.sprite(closed).tile_type;
            let o = sm.sprite_mut(other);
            o.properties.add_properties(&props);
            o.tile_type = tile_type;
        }
    }
}

/// `input.get() != 0 ? IsoSprite.getSprite(manager, input.getInt())` (`None`: the flag byte was 0).
fn optional_sprite(
    b: &mut ByteBuffer,
    sm: &IsoSpriteManager,
) -> Result<Option<Option<SpriteRef>>, String> {
    Ok(if b.get()? != 0 {
        Some(sm.get_sprite_by_id(b.get_int()?))
    } else {
        None
    })
}

/// The load's item factory with the load's `Rand`: an item load's `InventoryItemFactory.CreateItem(short)` draws
/// (`ItemFactory::load_create_item`), and so does `Key.setKeyId(-1)` (`rand_next`).
struct RandItems<'a, R: JavaRandom> {
    items: &'a dyn ItemFactory,
    rand: std::cell::RefCell<&'a mut RandAbstract<R>>,
}

impl<'a, R: JavaRandom> RandItems<'a, R> {
    fn new(items: &'a dyn ItemFactory, rand: &'a mut RandAbstract<R>) -> Self {
        RandItems {
            items,
            rand: std::cell::RefCell::new(rand),
        }
    }
}

impl<R: JavaRandom> ItemFactory for RandItems<'_, R> {
    fn create_item(
        &self,
        registry_id: i16,
    ) -> Option<crate::zombie::inventory::inventory_item::ItemTemplate> {
        self.items.create_item(registry_id)
    }
    fn is_obsolete(&self, full_type: &str) -> bool {
        self.items.is_obsolete(full_type)
    }
    fn media_data_from_index(&self, index: i16) -> Option<String> {
        self.items.media_data_from_index(index)
    }
    fn rand_next(&self, max: i32) -> Option<i32> {
        Some(self.rand.borrow_mut().next(max))
    }
    fn create_item_drawing(
        &self,
        registry_id: i16,
        rand: &mut dyn crate::zombie::inventory::inventory_item_factory::ItemRand,
    ) -> Result<Option<crate::zombie::inventory::inventory_item::ItemTemplate>, String> {
        self.items.create_item_drawing(registry_id, rand)
    }
    /// The creation draws of an item the chunk load reads, from the load's `Rand`.
    fn load_create_item(
        &self,
        registry_id: i16,
    ) -> Result<Option<crate::zombie::inventory::inventory_item::ItemTemplate>, String> {
        let mut rand = self.rand.borrow_mut();
        self.items.create_item_drawing(registry_id, &mut **rand)
    }
}

fn nfe(v: &str) -> String {
    format!("java.lang.NumberFormatException: For input string: \"{v}\"")
}

impl IsoObject {
    /// zombie.iso.IsoObject.factoryFromFileInput (ByteBuffer): the serialise flag and the class id. `Ok(None)` for an
    /// object saved as "not serialised". Class ids without a factory make a plain IsoObject, as the original does
    /// outside debug mode; classes whose load is not ported are `Err`.
    pub fn factory_from_file_input(b: &mut ByteBuffer) -> Result<Option<ObjectKind>, String> {
        if b.get()? == 0 {
            return Ok(None);
        }
        let class_id = b.get()?;
        Ok(Some(match class_id {
            6 => ObjectKind::IsoWorldInventoryObject,
            7 => ObjectKind::IsoJukebox,
            8 => ObjectKind::IsoCurtain(IsoCurtain::default()),
            9 => ObjectKind::IsoRadio,
            10 => ObjectKind::IsoTelevision,
            12 => ObjectKind::IsoBarbecue {
                has_propane_tank: false,
                fuel_amount_minutes: 0,
            },
            13 => ObjectKind::IsoClothingDryer,
            14 => ObjectKind::IsoClothingWasher,
            15 => ObjectKind::IsoFireplace,
            16 => ObjectKind::IsoStove,
            17 => ObjectKind::IsoDoor(IsoDoor::default()),
            18 => ObjectKind::IsoThumpable(Box::default()),
            20 => ObjectKind::IsoBrokenGlass,
            19 => ObjectKind::IsoTrap,
            21 => ObjectKind::IsoCarBatteryCharger,
            22 => ObjectKind::IsoGenerator,
            32 => ObjectKind::IsoFire,
            23 => ObjectKind::IsoCompost,
            24 => ObjectKind::IsoMannequin,
            26 => ObjectKind::IsoWindow(IsoWindow::default()),
            27 => ObjectKind::IsoBarricade(super::iso_object::IsoBarricade {
                direction: IsoDirections::N,
                plank_health: [0; 4],
                metal_health: 0,
                metal_bar_health: 0,
            }),
            28 => ObjectKind::IsoTree(IsoTree::default()),
            29 => ObjectKind::IsoLightSwitch,
            34 => ObjectKind::IsoCombinationWasherDryer,
            37 => ObjectKind::IsoFeedingTrough,
            38 => ObjectKind::IsoHutch,
            39 => ObjectKind::IsoAnimalTrack,
            40 => ObjectKind::IsoButcherHook,
            41 => ObjectKind::IsoWindowFrame { north: false },
            0 | 25 | 42.. | i8::MIN..=-1 => ObjectKind::IsoObject,
            _ => {
                return Err(format!(
                    "loading saved objects of class id {class_id} is not ported"
                ))
            }
        }))
    }

    /// zombie.iso.IsoObject.load, then the subclass part (IsoWorldInventoryObject has its own format).
    /// `square_room`: `square.getRoom()` of the square being loaded.
    pub fn load<R: JavaRandom>(
        &mut self,
        b: &mut ByteBuffer,
        world_version: i32,
        ctx: &mut SaveLoadContext<R>,
        square_room: Option<usize>,
    ) -> Result<(), String> {
        // IsoBarricade overrides save/load entirely: no IsoObject sprite or
        // BitHeader prefix. Its sprite is derived from the native health.
        if let ObjectKind::IsoBarricade(barricade) = &mut self.kind {
            barricade.direction = IsoDirections::from_index(i32::from(b.get()?));
            let count = b.get()?;
            if count < 0 {
                return Err("invalid barricade plank count".into());
            }
            #[allow(clippy::needless_range_loop)]
            // reads all `count` shorts, keeps the first 4 (as the Java loop)
            for i in 0..count as usize {
                let health = i32::from(b.get_short()?);
                if i < 4 {
                    barricade.plank_health[i] = health;
                }
            }
            barricade.metal_health = i32::from(b.get_short()?);
            barricade.metal_bar_health = i32::from(b.get_short()?);
            let name = barricade
                .sprite_name()
                .ok_or("unsupported destroyed/non-cardinal saved barricade")?;
            self.sprite = Some(
                *ctx.sprites
                    .named_map
                    .get(&name)
                    .ok_or_else(|| format!("missing native barricade sprite {name}"))?,
            );
            return Ok(());
        }
        if matches!(self.kind, ObjectKind::IsoWorldInventoryObject) {
            return self.load_world_inventory_object(b, world_version, ctx);
        }
        let mut s = ObjectSave::default();
        // IsoChunk.Fix2x leaves ids alone while a chunk loads (`fixed2x` is set first).
        let id = b.get_int()?;
        s.sprite_id = id;
        self.sprite = if id == -1 {
            Some(ctx.sprites.get_sprite(""))
        } else {
            ctx.sprites.get_sprite_by_id(id)
        };
        let header = BitHeaderRead::alloc_read(HeaderSize::Byte, b)?;
        if !header.equals(0) {
            if header.has_flags(1)? {
                let child = if header.has_flags(2)? {
                    1
                } else {
                    i32::from(b.get()?) & 255
                };
                for _ in 0..child {
                    if self.attached_anim_sprite.is_none() {
                        self.attached_anim_sprite = Some(Vec::new());
                    }
                    let spr = ctx.sprites.get_sprite_by_id(b.get_int()?);
                    let flags = i32::from(b.get()?);
                    let data = if flags & 2 != 0 {
                        let (x, y, z) = (b.get_float()?, b.get_float()?, b.get_float()?);
                        let r = unpack_byte_to_float_unit(b.get()?);
                        let g = unpack_byte_to_float_unit(b.get()?);
                        let bl = unpack_byte_to_float_unit(b.get()?);
                        Some([x, y, z, r, g, bl])
                    } else {
                        None
                    };
                    let alpha = if flags & 16 != 0 {
                        Some(b.get_float()?)
                    } else {
                        None
                    };
                    if let Some(spr) = spr {
                        if ctx
                            .sprites
                            .sprite(spr)
                            .name
                            .as_deref()
                            .is_some_and(|n| n.starts_with("overlay_blood_"))
                        {
                            s.wall_blood_splats.push(WallBloodSplat {
                                world_age: None,
                                sprite: Some(spr),
                            });
                        } else {
                            if let Some(a) = self.attached_anim_sprite.as_mut() {
                                a.push(spr);
                            }
                            s.attached.push(AttachedSave {
                                flip: flags & 4 != 0,
                                // reset() sets copyTargetAlpha; flag 8 only sets it again.
                                copy_target_alpha: true,
                                multiply_object_alpha: flags & 16 != 0,
                                data,
                                alpha,
                            });
                        }
                    }
                }
            }
            if header.has_flags(4)? {
                let flags = i32::from(b.get()?);
                if flags & 2 != 0 {
                    s.name = Some("Grass".into());
                } else if flags & 4 != 0 {
                    s.name = ctx
                        .dictionary
                        .get_object_name_from_id(b.get()?)
                        .map(str::to_string);
                } else if flags & 8 != 0 {
                    s.name = Some(read_string(b)?);
                }
                if flags & 16 != 0 {
                    s.sprite_name = ctx
                        .dictionary
                        .get_sprite_name_from_id(b.get_int()?, ctx.sprites)
                        .map(str::to_string);
                } else if flags & 32 != 0 {
                    s.sprite_name = Some(read_string(b)?);
                }
            }
            if header.has_flags(8)? {
                let r = unpack_byte_to_float_unit(b.get()?);
                let g = unpack_byte_to_float_unit(b.get()?);
                let bl = unpack_byte_to_float_unit(b.get()?);
                s.custom_color = Some([r, g, bl]);
            }
            s.do_not_sync = header.has_flags(16)?;
            self.outline_on_mouseover = header.has_flags(32)?;
            if header.has_flags(64)? {
                self.load_extra(b, world_version, ctx, &mut s)?;
            }
        }
        if self.sprite.is_none() {
            self.sprite = Some(ctx.sprites.create_sprite(s.sprite_name.as_deref()));
        }
        self.load_class(b, world_version, ctx, square_room, &mut s)?;
        self.save = Some(Box::new(s));
        Ok(())
    }

    /// zombie.iso.IsoObject.load, the part under header flag 64 (a short BitHeader of optional state).
    fn load_extra<R: JavaRandom>(
        &mut self,
        b: &mut ByteBuffer,
        world_version: i32,
        ctx: &mut SaveLoadContext<R>,
        s: &mut ObjectSave,
    ) -> Result<(), String> {
        let bits = BitHeaderRead::alloc_read(HeaderSize::Short, b)?;
        if bits.has_flags(1)? {
            let count = b.get()?;
            for _ in 0..count.max(0) {
                // IsoWallBloodSplat.load
                let world_age = b.get_float()?;
                let sprite = ctx.sprites.get_sprite_by_id(b.get_int()?);
                s.wall_blood_splats.push(WallBloodSplat {
                    world_age: Some(world_age),
                    sprite,
                });
            }
        }
        if bits.has_flags(2)? {
            let n = b.get()?;
            for _ in 0..n.max(0) {
                let mut c = ItemContainer {
                    capacity: 50,
                    ..ItemContainer::default()
                };
                c.load(b, world_version, &RandItems::new(ctx.items, &mut *ctx.rand))?;
                s.containers.push(c);
            }
        }
        if bits.has_flags(4)? {
            s.mod_data = Some(KahluaTable::load(b, world_version)?);
        }
        s.special_tooltip = bits.has_flags(8)?;
        if bits.has_flags(16)? {
            s.key_id = b.get_int()?;
        }
        s.uses_external_water_source = bits.has_flags(32)?;
        if bits.has_flags(64)? {
            s.sheet_rope_health = Some(b.get_float()?);
        }
        if bits.has_flags(128)? {
            self.render_y_offset = b.get_float()?;
        }
        if bits.has_flags(256)? {
            let name = if bits.has_flags(512)? {
                Some(read_string(b)?)
            } else {
                ctx.dictionary
                    .get_sprite_name_from_id(b.get_int()?, ctx.sprites)
                    .map(str::to_string)
            };
            if let Some(name) = name.filter(|n| !n.is_empty()) {
                let spr = ctx.sprites.get_sprite(&name);
                ctx.sprites.sprite_mut(spr).name = Some(name);
                s.overlay_sprite = Some(spr);
            }
        }
        if bits.has_flags(1024)? {
            let c = [b.get()?, b.get()?, b.get()?, b.get()?].map(unpack_byte_to_float_unit);
            if s.overlay_sprite.is_some() {
                s.overlay_sprite_color = Some(c);
            }
        }
        s.moved_thumpable = bits.has_flags(2048)?;
        if bits.has_flags(4096)? {
            s.components = load_entity(b)?;
        }
        if bits.has_flags(8192)? {
            s.sprite_model_name = Some(read_string(b)?);
        }
        s.unplugged = bits.has_flags(16384)?;
        Ok(())
    }

    /// The `load` of the zombie.iso.objects class after `super.load`.
    fn load_class<R: JavaRandom>(
        &mut self,
        b: &mut ByteBuffer,
        world_version: i32,
        ctx: &mut SaveLoadContext<R>,
        square_room: Option<usize>,
        s: &mut ObjectSave,
    ) -> Result<(), String> {
        let sprite = self.sprite;
        s.class = match &mut self.kind {
            // zombie.iso.objects.IsoCurtain.load
            ObjectKind::IsoCurtain(c) => {
                c.open = b.get()? != 0;
                c.north = b.get()? != 0;
                let health = b.get_int()?;
                let barricade_strength = b.get_int()?;
                let other = ctx.sprites.get_sprite_by_id(b.get_int()?);
                if c.open {
                    c.closed_sprite = other;
                    c.open_sprite = sprite;
                } else {
                    c.open_sprite = other;
                    c.closed_sprite = sprite;
                }
                ClassSave::Curtain {
                    health,
                    barricade_strength,
                }
            }
            // zombie.iso.objects.IsoDoor.load
            ObjectKind::IsoDoor(d) => {
                d.open = b.get()? != 0;
                d.locked = b.get()? != 0;
                d.north = b.get()? != 0;
                let health = b.get_int()?;
                let max_health = b.get_int()?;
                d.closed_sprite = ctx.sprites.get_sprite_by_id(b.get_int()?);
                d.open_sprite = ctx.sprites.get_sprite_by_id(b.get_int()?);
                self.outline_on_mouseover = true;
                let key_id = b.get_int()?;
                d.key_id = key_id;
                d.locked_by_key = b.get()? != 0;
                let f = i32::from(b.get()?);
                let has_curtain = f & 1 != 0;
                ClassSave::Door {
                    health,
                    max_health,
                    key_id,
                    has_curtain,
                    curtain_open: has_curtain && f & 2 != 0,
                    curtain_inside: has_curtain && f & 4 != 0,
                }
            }
            // zombie.iso.objects.IsoThumpable.load
            ObjectKind::IsoThumpable(t) => {
                **t = IsoThumpable::default();
                let bits = BitHeaderRead::alloc_read(HeaderSize::Long, b)?;
                self.outline_on_mouseover = true;
                if !bits.equals(0) {
                    t.open = bits.has_flags(1i64 << 0)?;
                    t.locked = bits.has_flags(1i64 << 1)?;
                    t.north = bits.has_flags(1i64 << 2)?;
                    if bits.has_flags(1i64 << 3)? {
                        t.max_health = b.get_int()?;
                    }
                    if bits.has_flags(1i64 << 4)? {
                        t.health = b.get_int()?;
                    } else {
                        t.health = t.max_health;
                    }
                    if bits.has_flags(1i64 << 5)? {
                        t.closed_sprite = ctx.sprites.get_sprite_by_id(b.get_int()?);
                    }
                    if bits.has_flags(1i64 << 6)? {
                        t.open_sprite = ctx.sprites.get_sprite_by_id(b.get_int()?);
                    }
                    if bits.has_flags(1i64 << 7)? {
                        t.thump_dmg = b.get_int()?;
                    }
                    t.is_door = bits.has_flags(1i64 << 9)?;
                    t.is_door_frame = bits.has_flags(1i64 << 10)?;
                    t.is_corner = bits.has_flags(1i64 << 11)?;
                    t.is_stairs = bits.has_flags(1i64 << 12)?;
                    t.is_container = bits.has_flags(1i64 << 13)?;
                    t.is_floor = bits.has_flags(1i64 << 14)?;
                    t.can_barricade = bits.has_flags(1i64 << 15)?;
                    t.can_pass_through = bits.has_flags(1i64 << 16)?;
                    t.dismantable = bits.has_flags(1i64 << 17)?;
                    t.can_be_plastered = bits.has_flags(1i64 << 18)?;
                    t.paintable = bits.has_flags(1i64 << 19)?;
                    if bits.has_flags(1i64 << 20)? {
                        t.cross_speed = b.get_float()?;
                    }
                    if bits.has_flags(1i64 << 21)? {
                        t.table = Some(KahluaTable::load(b, world_version)?);
                    }
                    if bits.has_flags(1i64 << 22)? {
                        t.mod_data = Some(KahluaTable::load(b, world_version)?);
                    }
                    t.block_all_the_square = bits.has_flags(1i64 << 23)?;
                    t.is_thumpable = bits.has_flags(1i64 << 24)?;
                    t.is_hoppable = bits.has_flags(1i64 << 25)?;
                    if bits.has_flags(1i64 << 26)? {
                        t.light_source_life = b.get_int()?;
                    }
                    if bits.has_flags(1i64 << 27)? {
                        t.light_source_radius = b.get_int()?;
                    }
                    if bits.has_flags(1i64 << 28)? {
                        t.light_source_x_offset = b.get_int()?;
                    }
                    if bits.has_flags(1i64 << 29)? {
                        t.light_source_y_offset = b.get_int()?;
                    }
                    if bits.has_flags(1i64 << 30)? {
                        t.light_source_fuel_id = Some(b.get_short()?);
                    }
                    if bits.has_flags(1i64 << 31)? {
                        t.life_delta = b.get_float()?;
                    }
                    if bits.has_flags(1i64 << 32)? {
                        t.life_left = b.get_float()?;
                    }
                    if bits.has_flags(1i64 << 33)? {
                        t.key_id = b.get_int()?;
                    }
                    t.locked_by_key = bits.has_flags(1i64 << 34)?;
                    t.locked_by_padlock = bits.has_flags(1i64 << 35)?;
                    t.can_be_lock_by_padlock = bits.has_flags(1i64 << 36)?;
                    if bits.has_flags(1i64 << 37)? {
                        t.locked_by_code = b.get_int()?;
                    }
                    if bits.has_flags(1i64 << 38)? {
                        t.thump_sound = match read_string(b)?.as_str() {
                            "thumpa2" => "ZombieThumpGeneric".into(),
                            "metalthump" => "ZombieThumpMetal".into(),
                            other => other.to_owned(),
                        };
                    }
                    if bits.has_flags(1i64 << 39)? {
                        t.last_update_hours = b.get_float()?;
                    }
                    t.have_fuel = bits.has_flags(1i64 << 40)?;
                    t.light_source_on = bits.has_flags(1i64 << 41)?;
                    if bits.has_flags(1i64 << 42)? {
                        t.build_materials = Some(KahluaTable::load(b, world_version)?);
                    }
                }
                if world_version < 248 {
                    if let Some(data) = &mut t.mod_data {
                        let mut migrated = Vec::new();
                        for (key, value) in &data.entries {
                            if let LuaValue::String(key) = key {
                                if let Some(material) = key.strip_prefix("need:") {
                                    t.build_materials
                                        .get_or_insert_with(KahluaTable::default)
                                        .rawset(LuaValue::String(material.into()), value.clone());
                                    migrated.push(LuaValue::String(key.clone()));
                                }
                            }
                        }
                        for key in migrated {
                            data.rawset_nil(&key);
                        }
                    }
                }
                ClassSave::None
            }
            // zombie.iso.objects.IsoWindow.load
            ObjectKind::IsoWindow(w) => {
                w.open = b.get()? != 0;
                w.north = b.get()? != 0;
                let health = b.get_int()?;
                w.locked = b.get()? != 0;
                w.perma_locked = b.get()? != 0;
                w.smashed = b.get()? != 0;
                w.glass_removed = b.get()? != 0;
                if let Some(s) = optional_sprite(b, ctx.sprites)? {
                    w.open_sprite = s;
                }
                if let Some(s) = optional_sprite(b, ctx.sprites)? {
                    w.closed_sprite = s;
                }
                if let Some(s) = optional_sprite(b, ctx.sprites)? {
                    w.smashed_sprite = s;
                }
                if let Some(s) = optional_sprite(b, ctx.sprites)? {
                    w.glass_removed_sprite = s;
                }
                let max_health = b.get_int()?;
                w.health = health;
                w.max_health = max_health;
                window_sprites(
                    ctx.sprites,
                    w.north,
                    w.closed_sprite,
                    [w.smashed_sprite, w.open_sprite, w.glass_removed_sprite],
                );
                ClassSave::Window { health, max_health }
            }
            // zombie.iso.objects.IsoWindowFrame.load
            ObjectKind::IsoWindowFrame { north } => {
                *north = b.get()? != 0;
                ClassSave::None
            }
            // zombie.iso.objects.IsoTree.load
            ObjectKind::IsoTree(t) => {
                t.log_yield = i32::from(b.get()?);
                t.damage = i32::from(b.get()?) * 10;
                if let Some(v) =
                    sprite.and_then(|s| ctx.sprites.sprite(s).properties.get(ctx.alias, "tree"))
                {
                    t.size = java::parse_int(v).ok_or_else(|| nfe(v))?.clamp(1, 8);
                }
                ClassSave::None
            }
            // zombie.iso.objects.IsoLightSwitch.load
            ObjectKind::IsoLightSwitch => ClassSave::LightSwitch(load_light_switch(
                b,
                world_version,
                ctx,
                sprite,
                square_room,
            )?),
            // zombie.iso.objects.IsoBarbecue.load
            ObjectKind::IsoBarbecue {
                has_propane_tank,
                fuel_amount_minutes,
            } => {
                *has_propane_tank = b.get()? != 0;
                *fuel_amount_minutes = b.get_int()?;
                let lit = b.get()? != 0;
                let last_update_time = b.get_float()?;
                let minutes_since_extinguished = b.get_int()?;
                let normal = optional_sprite(b, ctx.sprites)?.flatten();
                let no_tank = optional_sprite(b, ctx.sprites)?.flatten();
                ClassSave::Barbecue {
                    lit,
                    last_update_time,
                    minutes_since_extinguished,
                    normal,
                    no_tank,
                }
            }
            // zombie.iso.objects.IsoCompost.load: the container (if any) becomes a "composter", then compost and
            // lastUpdated, health and maxHealth from world version 213 (else the field initialisers, 100)
            ObjectKind::IsoCompost => {
                if let Some(c) = s.containers.first_mut() {
                    c.r#type = "composter".to_string();
                }
                let compost = b.get_float()?;
                let last_updated = b.get_float()?;
                let (health, max_health) = if world_version >= 213 {
                    (b.get_int()?, b.get_int()?)
                } else {
                    (100, 100)
                };
                ClassSave::Compost {
                    compost,
                    last_updated,
                    health,
                    max_health,
                }
            }
            // zombie.iso.objects.IsoFireplace.load
            ObjectKind::IsoFireplace => ClassSave::Fireplace {
                fuel_amount_minutes: b.get_int()?,
                lit: b.get()? != 0,
                last_update_time: b.get_float()?,
                minutes_since_extinguished: b.get_int()?,
            },
            // zombie.iso.objects.IsoStove.load
            ObjectKind::IsoStove => ClassSave::Stove {
                activated: b.get()? != 0,
                seconds_timer: b.get_int()?,
                max_temperature: b.get_float()?,
                first_turn_on: b.get()? != 0,
                broken: b.get()? != 0,
            },
            // zombie.iso.objects.IsoFire.load
            ObjectKind::IsoFire => {
                ClassSave::Fire(Box::new(super::iso_fire::IsoFire::load(b, world_version)?))
            }
            // zombie.iso.objects.IsoGenerator.load
            ObjectKind::IsoGenerator => ClassSave::Generator(GeneratorSave {
                total_power_using: s
                    .mod_data
                    .as_ref()
                    .and_then(|t| crate::zombie::lua::generator::total_power_draw(&t.entries))
                    .unwrap_or(0.0),
                connected: b.get()? != 0,
                activated: b.get()? != 0,
                fuel: b.get_float()?.min(10.0),
                condition: b.get_int()?,
                last_hour: b.get_int()?,
            }),
            ObjectKind::IsoTrap => ClassSave::Trap(Box::new(load_trap(b, world_version, ctx)?)),
            // zombie.iso.objects.IsoCarBatteryCharger.load
            ObjectKind::IsoCarBatteryCharger => ClassSave::Charger(Box::new(ChargerSave {
                item: load_saved_item(b, world_version, ctx)?,
                battery: load_saved_item(b, world_version, ctx)?,
                activated: b.get()? != 0,
                last_update: b.get_float()?,
                charge_rate: b.get_float()?,
            })),
            // zombie.iso.objects.IsoFeedingTrough.load: a slave has no container
            ObjectKind::IsoFeedingTrough => {
                let v = super::objects::animal_objects::FeedingTroughSave::load(b)?;
                if v.is_slave() {
                    s.containers.clear();
                }
                ClassSave::FeedingTrough(v)
            }
            // zombie.iso.objects.IsoHutch.load
            ObjectKind::IsoHutch => {
                let v = super::objects::animal_objects::HutchSave::load(b, world_version)?;
                if let Some(m) = v.master.as_deref() {
                    self.sprite = Some(ctx.sprites.get_sprite(&m.sprite_name));
                }
                ClassSave::Hutch(v)
            }
            // zombie.iso.objects.IsoAnimalTrack.load
            ObjectKind::IsoAnimalTrack => ClassSave::AnimalTrack(Box::new(
                super::objects::animal_objects::AnimalTrackSave::load(b)?,
            )),
            // zombie.iso.objects.IsoClothingWasher.load -> ClothingWasherLogic.load
            ObjectKind::IsoClothingWasher => ClassSave::Washer {
                activated: b.get()? != 0,
                last_update: b.get_float()?,
            },
            // zombie.iso.objects.IsoClothingDryer.load -> ClothingDryerLogic.load
            ObjectKind::IsoClothingDryer => ClassSave::Dryer {
                activated: b.get()? != 0,
            },
            // zombie.iso.objects.IsoCombinationWasherDryer.load
            ObjectKind::IsoCombinationWasherDryer => ClassSave::WasherDryer {
                dryer: b.get()? != 0,
                washer_activated: b.get()? != 0,
                washer_last_update: b.get_float()?,
                dryer_activated: b.get()? != 0,
            },
            // zombie.iso.objects.IsoWaveSignal.load (IsoRadio, IsoTelevision; IsoTelevision.load then drops the
            // overlay sprite)
            ObjectKind::IsoRadio | ObjectKind::IsoTelevision => {
                // without saved data the object keeps its `new DeviceData(this)`
                let d = if b.get()? != 0 {
                    Some(DeviceData::load(b)?)
                } else {
                    Some(DeviceData::new())
                };
                if matches!(self.kind, ObjectKind::IsoTelevision) {
                    s.overlay_sprite = None;
                }
                ClassSave::WaveSignal(d)
            }
            // zombie.iso.objects.IsoMannequin.load
            ObjectKind::IsoMannequin => {
                ClassSave::Mannequin(Box::new(load_mannequin(b, world_version, ctx, s)?))
            }
            ObjectKind::IsoBarricade(_) => {
                return Err("loading saved barricades is not ported".into())
            }
            // IsoJukebox has no load of its own
            ObjectKind::IsoObject
            | ObjectKind::IsoJukebox
            | ObjectKind::IsoBrokenGlass
            | ObjectKind::IsoButcherHook
            | ObjectKind::IsoWorldInventoryObject => ClassSave::None,
        };
        Ok(())
    }

    /// zombie.iso.objects.IsoWorldInventoryObject.load (does not call IsoObject.load). On a dedicated server the
    /// object's sprite is an unnamed sprite without a texture.
    fn load_world_inventory_object<R: JavaRandom>(
        &mut self,
        b: &mut ByteBuffer,
        world_version: i32,
        ctx: &mut SaveLoadContext<R>,
    ) -> Result<(), String> {
        let (xoff, yoff, zoff) = (b.get_float()?, b.get_float()?, b.get_float()?);
        let offset_x = b.get_float()?;
        let offset_y = b.get_float()?;
        self.sprite = Some(ctx.sprites.create_sprite(None));
        let item_start = b.position();
        let item =
            InventoryItem::load_item(b, world_version, &RandItems::new(ctx.items, &mut *ctx.rand))?;
        let item_end = b.position();
        let raw_item = if item.is_some() && item_end > item_start {
            b.array()[item_start..item_end].to_vec()
        } else {
            Vec::new()
        };
        let mut w = WorldInventorySave {
            xoff,
            yoff,
            zoff,
            offset_x,
            offset_y,
            item,
            raw_item,
            drop_time: 0.0,
            ignore_remove_sandbox: false,
            extended_placement: false,
        };
        let mut components = Vec::new();
        if w.item.is_none() {
            b.get_double()?;
            BitHeaderRead::alloc_read(HeaderSize::Byte, b)?;
        } else {
            w.drop_time = b.get_double()?;
            let bits = BitHeaderRead::alloc_read(HeaderSize::Byte, b)?;
            w.ignore_remove_sandbox = bits.has_flags(1)?;
            if bits.has_flags(2)? {
                components = load_entity(b)?;
            }
            w.extended_placement = bits.has_flags(4)?;
        }
        self.save = Some(Box::new(ObjectSave {
            components,
            class: ClassSave::WorldInventory(Box::new(w)),
            ..ObjectSave::default()
        }));
        Ok(())
    }
}

/// zombie.iso.objects.IsoLightSwitch.load after `super.load`. The light source it creates is not modelled.
fn load_light_switch<R: JavaRandom>(
    b: &mut ByteBuffer,
    world_version: i32,
    ctx: &mut SaveLoadContext<R>,
    sprite: Option<SpriteRef>,
    square_room: Option<usize>,
) -> Result<LightSwitchSave, String> {
    let mut l = LightSwitchSave {
        light_room: b.get()? != 0,
        ..LightSwitchSave::default()
    };
    if world_version < 206 {
        return Err("light switches of world versions before 206 are not ported".into());
    }
    l.room_id = b.get_long()?;
    l.activated = b.get()? != 0;
    l.can_be_modified = b.get()? != 0;
    if l.can_be_modified {
        l.use_battery = b.get()? != 0;
        l.has_battery = b.get()? != 0;
        l.bulb_item = if b.get()? != 0 {
            Some(read_string(b)?)
        } else {
            None
        };
        l.power = b.get_float()?;
        l.delta = b.get_float()?;
        l.primary = [b.get_float()?, b.get_float()?, b.get_float()?];
    }
    l.last_minute_stamp = b.get_long()?;
    l.bulb_burn_minutes = b.get_int()?;
    let props = sprite.map(|s| &ctx.sprites.sprite(s).properties);
    l.street_light = props.is_some_and(|p| p.has_str(ctx.alias, "streetlight"));
    match square_room {
        Some(room) if l.light_room => {
            l.activated = ctx
                .meta_grid
                .room(ctx.meta_grid.iso_rooms[room].def)
                .lights_active;
            l.activated_from_room = true;
        }
        _ => {
            if let Some(p) = props.filter(|p| p.has_str(ctx.alias, pt::RED_LIGHT)) {
                if !l.can_be_modified {
                    let f = |name: &str| -> Result<f32, String> {
                        let v = p.get(ctx.alias, name).unwrap_or("null");
                        Ok(parse_float(v).ok_or_else(|| nfe(v))? / 255.0)
                    };
                    l.primary = [f(pt::RED_LIGHT)?, f(pt::GREEN_LIGHT)?, f(pt::BLUE_LIGHT)?];
                }
            }
        }
    }
    Ok(l)
}

/// zombie.iso.objects.IsoMannequin.load after `super.load`: the mannequin's container is the object's first container
/// (a new explored "mannequin" container if the object part had none), emptied and then loaded when saved.
fn load_mannequin<R: JavaRandom>(
    b: &mut ByteBuffer,
    world_version: i32,
    ctx: &mut SaveLoadContext<R>,
    s: &mut ObjectSave,
) -> Result<MannequinSave, String> {
    let dir = i32::from(b.get()?);
    let init = b.get()? != 0;
    let female = b.get()? != 0;
    let zombie = b.get()? != 0;
    let skeleton = b.get()? != 0;
    let mannequin_script_name = read_string(b)?;
    let pose = read_string(b)?;
    let human_visual = HumanVisual::load(b)?;
    if s.containers.is_empty() {
        s.containers.push(ItemContainer {
            r#type: "mannequin".into(),
            explored: true,
            capacity: 50,
            ..ItemContainer::default()
        });
    }
    let c = &mut s.containers[0];
    c.items.clear();
    let mut worn_items = Vec::new();
    if b.get()? != 0 {
        c.id = b.get_int()?;
        c.load(b, world_version, &RandItems::new(ctx.items, &mut *ctx.rand))?;
        let n = b.get()?;
        for _ in 0..n.max(0) {
            let location = read_string(b)?;
            worn_items.push((location, b.get_short()?));
        }
    }
    Ok(MannequinSave {
        dir,
        init,
        female,
        zombie,
        skeleton,
        mannequin_script_name,
        pose,
        human_visual,
        worn_items,
    })
}

impl IsoGridSquare {
    /// zombie.iso.IsoGridSquare.load (ByteBuffer, int, false). World items are kept whatever their drop time (the
    /// sandbox's world-item removal is not applied); items whose script is obsolete are dropped as in the original.
    pub fn load<R: JavaRandom>(
        &mut self,
        b: &mut ByteBuffer,
        world_version: i32,
        ctx: &mut SaveLoadContext<R>,
    ) -> Result<(), String> {
        let mut s = SquareSave {
            erosion: erosion_data::Square::load(b)?,
            ..SquareSave::default()
        };
        let header = BitHeaderRead::alloc_read(HeaderSize::Byte, b)?;
        if !header.equals(0) {
            if header.has_flags(1)? {
                let objs = if header.has_flags(2)? {
                    2
                } else if header.has_flags(4)? {
                    3
                } else if header.has_flags(8)? {
                    i32::from(b.get_short()?)
                } else {
                    1
                };
                for _ in 0..objs {
                    let flags_obj = i32::from(b.get()?);
                    let b_special = flags_obj & 2 != 0;
                    let b_world = flags_obj & 4 != 0;
                    let Some(kind) = IsoObject::factory_from_file_input(b)? else {
                        continue;
                    };
                    let mut obj = IsoObject::new(kind, None);
                    let room = if self.room_id == -1 { None } else { self.room };
                    obj.load(b, world_version, ctx, room)?;
                    if let Some(ObjectSave {
                        class: ClassSave::WorldInventory(w),
                        ..
                    }) = obj.save.as_deref()
                    {
                        let Some(item) = w.item.as_ref() else {
                            continue;
                        };
                        if ctx.items.is_obsolete(&item.full_type) {
                            continue;
                        }
                    }
                    let dropped_window = matches!(obj.kind, ObjectKind::IsoWindow(_))
                        && obj
                            .sprite
                            .and_then(|sp| ctx.sprites.sprite(sp).name.as_deref())
                            .is_some_and(|n| {
                                n == "walls_special_01_8" || n == "walls_special_01_9"
                            });
                    if !dropped_window {
                        obj.special = b_special;
                        if b_world {
                            s.world_objects.push(self.objects.len());
                        }
                        self.objects.push(obj);
                    }
                }
            }
            s.overlay_done = header.has_flags(16)?;
            self.have_roof = header.has_flags(32)?;
            if header.has_flags(64)? {
                let bits = BitHeaderRead::alloc_read(HeaderSize::Byte, b)?;
                if bits.has_flags(1)? {
                    let n = b.get_short()?;
                    for _ in 0..n.max(0) {
                        if b.get()? == 0 {
                            continue;
                        }
                        let class_id = b.get()?;
                        if class_id != 11 {
                            return Err(format!("loading static moving objects of class id {class_id} is not ported"));
                        }
                        s.static_moving_objects.push(IsoDeadBody::load(
                            b,
                            world_version,
                            ctx.items,
                        )?);
                    }
                }
                if bits.has_flags(2)? {
                    s.mod_data = Some(KahluaTable::load(b, world_version)?);
                }
                s.burnt_out = bits.has_flags(4)?;
                if bits.has_flags(8)? {
                    s.trap_position = Some((b.get_int()?, b.get_int()?, b.get_int()?));
                }
                s.have_sheet_rope = bits.has_flags(16)?;
            }
        }
        s.vis = b.get()?;
        self.save = Some(Box::new(s));
        Ok(())
    }
}

impl IsoChunk {
    /// zombie.iso.IsoChunk.LoadFromDiskOrBuffer: the chunk, or `Err` for a "black chunk" (no square at (0,0,0) and
    /// none at (7,7,0)).
    pub fn load_from_disk_or_buffer<R: JavaRandom>(
        data: &[u8],
        wx: i32,
        wy: i32,
        ctx: &mut SaveLoadContext<R>,
    ) -> Result<IsoChunk, String> {
        let ch = Self::load_from_buffer(data, wx, wy, ctx)?;
        if ch.get_grid_square(0, 0, 0).is_none() && ch.get_grid_square(7, 7, 0).is_none() {
            return Err(format!("black chunk {wx},{wy}"));
        }
        Ok(ch)
    }

    /// zombie.iso.IsoChunk.LoadFromDiskOrBufferInternal: a whole chunk save. Length and CRC mismatches are recorded,
    /// as the original's sanity check logs them. Saved vehicles are not ported (`Err` if the chunk has any).
    pub fn load_from_buffer<R: JavaRandom>(
        data: &[u8],
        wx: i32,
        wy: i32,
        ctx: &mut SaveLoadContext<R>,
    ) -> Result<IsoChunk, String> {
        let mut b = ByteBuffer::wrap(data);
        if b.get()? != 0 {
            return Err("debug saves are not ported".into());
        }
        let world_version = b.get_int()?;
        if world_version > WORLD_VERSION {
            return Err(format!(
                "unknown world version {world_version} while reading chunk {wx},{wy}"
            ));
        }
        let len = b.get_int()?;
        let crc = b.get_long()?;
        let mut c = ChunkSave {
            world_version,
            length_mismatch: i64::from(len) != data.len() as i64,
            crc_mismatch: crc != i64::from(java::crc32(data.get(17..).unwrap_or(&[]))),
            ..ChunkSave::default()
        };
        if world_version >= 209 {
            c.blending_done_full = b.get()? != 0;
        }
        if world_version >= 210 {
            c.blending_modified = read_flags::<4>(&mut b)?;
            c.blending_done_partial = b.get()? != 0;
            if c.blending_modified != [false; 4] && c.blending_done_partial {
                for d in &mut c.blending_depth {
                    *d = b.get()?;
                }
            }
        }
        if world_version >= 214 {
            c.attachments_done_full = b.get()? != 0;
            c.attachments_state = read_flags::<5>(&mut b)?;
        }
        if world_version >= 221 {
            let count = b.get_short()?;
            if count != 0 {
                let mut v = Vec::new();
                for _ in 0..count {
                    // SquareCoord.load
                    // WorldGen SquareCoord.save writes all three coordinates as int32.
                    v.push((b.get_int()?, b.get_int()?, b.get_int()?));
                }
                c.attachments_partial = Some(v);
            }
        }
        let (max_level, min_level) = if world_version >= 206 {
            (b.get_int()?, b.get_int()?)
        } else {
            (7, 0)
        };
        let mut ch = IsoChunk::new(wx, wy);
        ch.set_min_max_level(min_level, max_level);
        let n = b.get_int()?;
        for _ in 0..n {
            // IsoFloorBloodSplat.load
            let x = (i32::from(b.get()?) & 255) as f32 / 255.0 * 8.0;
            let y = (i32::from(b.get()?) & 255) as f32 / 255.0 * 8.0;
            let z = (i32::from(b.get()?) & 255) as f32 / 255.0 * 8.0;
            let r#type = i32::from(b.get()?);
            let world_age = b.get_float()?;
            let index = i32::from(b.get()?);
            c.floor_blood_splats.push(FloorBloodSplat {
                x,
                y,
                z,
                r#type,
                world_age,
                index,
            });
        }
        for x in 0..8 {
            for y in 0..8 {
                let flags = if world_version >= 206 {
                    b.get_long()?
                } else {
                    i64::from(b.get()?) << 32
                };
                for zz in min_level..=max_level {
                    if flags & (1i64 << (zz + 32)) == 0 {
                        continue;
                    }
                    let mut gs = IsoGridSquare::new(x + wx * 8, y + wy * 8, zz);
                    if ctx.has_lot_header {
                        // setRoomID: the room (and its building) is created on first contact.
                        let room_id = ctx
                            .meta_grid
                            .get_room_at(gs.x, gs.y, gs.z)
                            .map_or(-1, |r| ctx.meta_grid.room(r).id);
                        gs.room_id = room_id;
                        if room_id != -1 {
                            let rand = &mut *ctx.rand;
                            gs.room = ctx.meta_grid.get_room_by_id(room_id, &mut |n| rand.next(n));
                        }
                        if let Some(id) = ctx
                            .meta_grid
                            .get_empty_outside_at(gs.x, gs.y, gs.z)
                            .map(|r| ctx.meta_grid.room(r).id)
                        {
                            let rand = &mut *ctx.rand;
                            gs.roof_hide_building = ctx
                                .meta_grid
                                .get_room_by_id(id, &mut |n| rand.next(n))
                                .map(|r| ctx.meta_grid.iso_rooms[r].building);
                        }
                    }
                    gs.load(&mut b, world_version, ctx)?;
                    gs.fix_stackable_objects(ctx.sprites, ctx.alias);
                    ch.set_square(x, y, zz, Some(gs));
                }
            }
        }
        c.erosion = erosion_data::Chunk::load(&mut b)?;
        // IsoChunk.getErosionData() owns this state after loading. Keep the
        // runtime field in sync so a later save writes live erosion data.
        ch.erosion = c.erosion.clone();
        ch.erosion.set(wx, wy);
        let count = b.get_short()?;
        if count > 0 {
            let mut v = Vec::new();
            for _ in 0..count {
                v.push((b.get_int()?, b.get_int()?, i32::from(b.get()?)));
            }
            c.generators_touching_this_chunk = Some(v);
        }
        if b.get_short()? > 0 {
            return Err(format!(
                "chunk {wx},{wy}: loading saved vehicles is not ported"
            ));
        }
        c.loot_respawn_hour = b.get_int()?;
        if world_version < 206 {
            return Err("spawned rooms of world versions before 206 are not ported".into());
        }
        let rooms = b.get_short()?;
        for _ in 0..rooms.max(0) {
            // addSpawnedRoom
            let id = b.get_long()?;
            if !c.spawned_rooms.contains(&id) {
                c.spawned_rooms.push(id);
            }
        }
        c.unread = b.remaining();
        ch.save = Some(Box::new(c));
        Ok(ch)
    }
}

use super::chunk_save::ObjectSave;
use super::sprite::iso_sprite_manager::{IsoSpriteManager, SpriteRef};
use super::sprite_details::iso_flag_type::IsoFlagType;
use super::sprite_details::iso_object_type::IsoObjectType;
use crate::java;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTable;
use crate::zombie::core::properties::iso_property_type as pt;
use crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
use crate::zombie::inventory::item_picker_roll::{LootContainer, LootSquare};

/// zombie.iso.objects.IsoDoor: the fields set when the map loader creates a door.
#[derive(Clone, Debug, PartialEq)]
pub struct IsoDoor {
    pub open: bool,
    pub north: bool,
    pub locked: bool,
    pub locked_by_key: bool,
    pub key_id: i32,
    pub closed_sprite: Option<SpriteRef>,
    pub open_sprite: Option<SpriteRef>,
}

impl Default for IsoDoor {
    fn default() -> Self {
        Self {
            open: false,
            north: false,
            locked: false,
            locked_by_key: false,
            key_id: -1,
            closed_sprite: None,
            open_sprite: None,
        }
    }
}

/// zombie.iso.objects.IsoThumpable: persisted class state (world version 249).
#[derive(Clone, Debug, PartialEq)]
pub struct IsoThumpable {
    pub open: bool,
    pub locked: bool,
    pub north: bool,
    pub max_health: i32,
    pub health: i32,
    pub closed_sprite: Option<SpriteRef>,
    pub open_sprite: Option<SpriteRef>,
    pub thump_dmg: i32,
    pub is_door: bool,
    pub is_door_frame: bool,
    pub is_corner: bool,
    pub is_stairs: bool,
    pub is_container: bool,
    pub is_floor: bool,
    pub can_barricade: bool,
    pub can_pass_through: bool,
    pub dismantable: bool,
    pub can_be_plastered: bool,
    pub paintable: bool,
    pub cross_speed: f32,
    pub table: Option<KahluaTable>,
    pub mod_data: Option<KahluaTable>,
    pub block_all_the_square: bool,
    pub is_thumpable: bool,
    pub is_hoppable: bool,
    pub light_source_life: i32,
    pub light_source_radius: i32,
    pub light_source_x_offset: i32,
    pub light_source_y_offset: i32,
    pub light_source_fuel_id: Option<i16>,
    pub life_delta: f32,
    pub life_left: f32,
    pub key_id: i32,
    pub locked_by_key: bool,
    pub locked_by_padlock: bool,
    pub can_be_lock_by_padlock: bool,
    pub locked_by_code: i32,
    pub thump_sound: String,
    pub break_sound: String,
    pub last_update_hours: f32,
    pub have_fuel: bool,
    pub light_source_on: bool,
    pub build_materials: Option<KahluaTable>,
}

impl IsoThumpable {
    /// zombie.iso.objects.IsoThumpable.isLockedToCharacter: container admission, not ToggleDoorActual.
    pub fn is_locked_to_character(&self, keys: &[i32]) -> bool {
        self.locked_by_code > 0
            || (self.locked_by_padlock && (self.key_id == -1 || !keys.contains(&self.key_id)))
    }

    /// zombie.iso.objects.IsoThumpable.getBreakSound
    pub fn get_break_sound(
        &self,
        sprite: Option<SpriteRef>,
        sm: &IsoSpriteManager,
        alias: &TilePropertyAliasMap,
    ) -> &'static str {
        if !self.break_sound.is_empty()
            && !crate::java::equals_ignore_case(&self.break_sound, "BreakObject")
        {
            // Callers needing custom string break_sound can read `self.break_sound` directly;
            // `get_break_sound_str` below returns `&str` without losing custom names.
            return Self::get_break_furniture_sound(sprite, sm, alias);
        }
        Self::get_break_furniture_sound(sprite, sm, alias)
    }

    /// zombie.iso.objects.IsoThumpable.getBreakSound (returns custom sound name when overridden)
    pub fn get_break_sound_str<'a>(
        &'a self,
        sprite: Option<SpriteRef>,
        sm: &IsoSpriteManager,
        alias: &TilePropertyAliasMap,
    ) -> &'a str {
        if !self.break_sound.is_empty()
            && !crate::java::equals_ignore_case(&self.break_sound, "BreakObject")
        {
            &self.break_sound
        } else {
            Self::get_break_furniture_sound(sprite, sm, alias)
        }
    }

    /// zombie.iso.objects.IsoThumpable.GetBreakFurnitureSound
    pub fn get_break_furniture_sound(
        sprite: Option<SpriteRef>,
        sm: &IsoSpriteManager,
        alias: &TilePropertyAliasMap,
    ) -> &'static str {
        let Some(spr) = sprite else {
            return "BreakFurniture";
        };
        let props = &sm.sprite(spr).properties;
        if props.get(alias, "MoveType") == Some("Vegitation") {
            return "BreakPlant";
        }
        if let Some(sink_type) = props.get(alias, "SinkType") {
            return match sink_type.to_ascii_lowercase().as_str() {
                "ceramic" => "BreakFurnitureCeramic",
                "metal" => "BreakFurnitureMetal",
                _ => "BreakFurniture",
            };
        }
        if let Some(fence_low) = props.get(alias, "FenceTypeLow") {
            return match fence_low.to_ascii_lowercase().as_str() {
                "barbwire" | "metal" | "metalgate" => "BreakFurnitureMetal",
                _ => "BreakFurniture",
            };
        }
        if let Some(fence_high) = props.get(alias, "FenceTypeHigh") {
            return match fence_high.to_ascii_lowercase().as_str() {
                "metal" | "metalgate" => "BreakFurnitureMetal",
                _ => "BreakFurniture",
            };
        }
        match props.get(alias, "MaterialType") {
            Some(s) if crate::java::equals_ignore_case(s, "Ceramic") => "BreakFurnitureCeramic",
            Some(s)
                if crate::java::equals_ignore_case(s, "Metal")
                    || crate::java::equals_ignore_case(s, "Metal_Large")
                    || crate::java::equals_ignore_case(s, "Metal_Light")
                    || crate::java::equals_ignore_case(s, "Metal_Solid") =>
            {
                "BreakFurnitureMetal"
            }
            _ => "BreakFurniture",
        }
    }
}

impl Default for IsoThumpable {
    fn default() -> Self {
        Self {
            open: false,
            locked: false,
            north: false,
            max_health: 500,
            health: 500,
            closed_sprite: None,
            open_sprite: None,
            thump_dmg: 8,
            is_door: false,
            is_door_frame: false,
            is_corner: false,
            is_stairs: false,
            is_container: false,
            is_floor: false,
            can_barricade: false,
            can_pass_through: false,
            dismantable: false,
            can_be_plastered: false,
            paintable: false,
            cross_speed: 1.0,
            table: None,
            mod_data: None,
            block_all_the_square: false,
            is_thumpable: true,
            is_hoppable: false,
            light_source_life: -1,
            light_source_radius: -1,
            light_source_x_offset: 0,
            light_source_y_offset: 0,
            light_source_fuel_id: None,
            life_delta: 0.0,
            life_left: -1.0,
            key_id: -1,
            locked_by_key: false,
            locked_by_padlock: false,
            can_be_lock_by_padlock: false,
            locked_by_code: 0,
            thump_sound: "ZombieThumpGeneric".into(),
            break_sound: "BreakObject".into(),
            last_update_hours: -1.0,
            have_fuel: false,
            light_source_on: false,
            build_materials: None,
        }
    }
}

/// zombie.iso.objects.IsoWindow: the fields set when the map loader creates a window. `smashed` is the original's
/// `destroyed` (`isSmashed()`).
#[derive(Clone, Debug, PartialEq)]
pub struct IsoWindow {
    pub north: bool,
    pub open: bool,
    pub locked: bool,
    pub perma_locked: bool,
    pub smashed: bool,
    pub glass_removed: bool,
    pub health: i32,
    pub max_health: i32,
    pub closed_sprite: Option<SpriteRef>,
    pub open_sprite: Option<SpriteRef>,
    pub smashed_sprite: Option<SpriteRef>,
    pub glass_removed_sprite: Option<SpriteRef>,
}

impl Default for IsoWindow {
    fn default() -> Self {
        Self {
            north: false,
            open: false,
            locked: false,
            perma_locked: false,
            smashed: false,
            glass_removed: false,
            health: 50,
            max_health: 50,
            closed_sprite: None,
            open_sprite: None,
            smashed_sprite: None,
            glass_removed_sprite: None,
        }
    }
}

/// Native IsoBarricade: independent plank, sheet-metal and bar health.
#[derive(Clone, Debug, PartialEq)]
pub struct IsoBarricade {
    pub direction: super::iso_directions::IsoDirections,
    pub plank_health: [i32; 4],
    pub metal_health: i32,
    pub metal_bar_health: i32,
}

impl IsoBarricade {
    pub fn num_planks(&self) -> usize {
        self.plank_health.iter().filter(|h| **h > 0).count()
    }
    pub fn is_wooden(&self) -> bool {
        self.metal_health <= 0 && self.metal_bar_health <= 0
    }
    pub fn blocks_vision(&self) -> bool {
        self.metal_health > 0 || self.num_planks() > 2
    }
    /// IsoBarricade.chooseSprite, including the original metal damage threshold.
    pub fn sprite_name(&self) -> Option<String> {
        use super::iso_directions::IsoDirections as D;
        let dir = self.direction;
        if !dir.is_cardinal() {
            return None;
        }
        if self.metal_health > 0 {
            let base = match dir {
                D::W => 24,
                D::N => 25,
                D::E => 28,
                D::S => 29,
                _ => unreachable!(),
            };
            Some(format!(
                "constructedobjects_01_{}",
                base + if self.metal_health <= 2500 { 2 } else { 0 }
            ))
        } else if self.metal_bar_health > 0 {
            Some(format!(
                "constructedobjects_01_{}",
                match dir {
                    D::W => 55,
                    D::N => 53,
                    D::E => 52,
                    D::S => 54,
                    _ => unreachable!(),
                }
            ))
        } else if self.num_planks() > 0 {
            let base = match dir {
                D::W => 8,
                D::N => 9,
                D::E => 0,
                D::S => 1,
                _ => unreachable!(),
            };
            Some(format!(
                "carpentry_01_{}",
                base + (self.num_planks() - 1) * 2
            ))
        } else {
            None
        }
    }
}

/// zombie.iso.objects.IsoCurtain
#[derive(Clone, Debug, Default, PartialEq)]
pub struct IsoCurtain {
    pub north: bool,
    pub open: bool,
    pub closed_sprite: Option<SpriteRef>,
    pub open_sprite: Option<SpriteRef>,
}

/// zombie.iso.objects.IsoTree
#[derive(Clone, Debug, PartialEq)]
pub struct IsoTree {
    pub size: i32,
    pub log_yield: i32,
    pub damage: i32,
}

impl IsoTree {
    /// zombie.iso.objects.IsoTree.initTree, from the sprite's `tree` property
    pub fn init_tree(tree: Option<&str>) -> Result<IsoTree, String> {
        let size = match tree {
            Some(v) => crate::java::parse_int(v)
                .ok_or_else(|| {
                    format!("java.lang.NumberFormatException: For input string: \"{v}\"")
                })?
                .clamp(1, 8),
            None => 4,
        };
        let log_yield = super::cell_loader::LOGS_PER_SIZE[(size - 1) as usize];
        Ok(IsoTree {
            size,
            log_yield,
            damage: ((log_yield - 1) * 80).max(40),
        })
    }
}

impl Default for IsoTree {
    /// The field initialisers of zombie.iso.objects.IsoTree.
    fn default() -> Self {
        IsoTree {
            size: 4,
            log_yield: 1,
            damage: 500,
        }
    }
}

/// The Java class of a world object. Subclass state that the loader does not touch is not modelled yet.
#[derive(Clone, Debug, PartialEq)]
pub enum ObjectKind {
    IsoObject,
    IsoDoor(IsoDoor),
    IsoThumpable(Box<IsoThumpable>),
    IsoWindow(IsoWindow),
    IsoWindowFrame {
        north: bool,
    },
    IsoCurtain(IsoCurtain),
    IsoBarricade(IsoBarricade),
    IsoLightSwitch,
    IsoFireplace,
    IsoCombinationWasherDryer,
    IsoClothingDryer,
    IsoClothingWasher,
    IsoStove,
    /// zombie.iso.objects.IsoGenerator
    IsoGenerator,
    /// zombie.iso.objects.IsoTrap
    IsoTrap,
    /// zombie.iso.objects.IsoCarBatteryCharger (state in `IsoObject::save`)
    IsoCarBatteryCharger,
    /// zombie.iso.objects.IsoCompost
    IsoCompost,
    /// zombie.iso.objects.IsoBarbecue
    IsoBarbecue {
        has_propane_tank: bool,
        fuel_amount_minutes: i32,
    },
    IsoJukebox,
    IsoRadio,
    IsoTelevision,
    IsoMannequin,
    IsoTree(IsoTree),
    /// zombie.iso.objects.IsoWorldInventoryObject: an item lying on the floor (state in `IsoObject::save`).
    IsoWorldInventoryObject,
    IsoBrokenGlass,
    /// zombie.iso.objects.IsoFire (state in `IsoObject::save`)
    IsoFire,
    /// zombie.iso.objects.IsoFeedingTrough, IsoHutch and IsoAnimalTrack (state in `IsoObject::save`)
    IsoFeedingTrough,
    IsoHutch,
    IsoAnimalTrack,
    /// zombie.iso.IsoButcherHook
    IsoButcherHook,
}

impl ObjectKind {
    /// `getClass().getSimpleName()` of the original object.
    pub fn class_name(&self) -> &'static str {
        match self {
            ObjectKind::IsoObject => "IsoObject",
            ObjectKind::IsoDoor(_) => "IsoDoor",
            ObjectKind::IsoThumpable(_) => "IsoThumpable",
            ObjectKind::IsoWindow(_) => "IsoWindow",
            ObjectKind::IsoWindowFrame { .. } => "IsoWindowFrame",
            ObjectKind::IsoCurtain(_) => "IsoCurtain",
            ObjectKind::IsoBarricade(_) => "IsoBarricade",
            ObjectKind::IsoLightSwitch => "IsoLightSwitch",
            ObjectKind::IsoFireplace => "IsoFireplace",
            ObjectKind::IsoCombinationWasherDryer => "IsoCombinationWasherDryer",
            ObjectKind::IsoClothingDryer => "IsoClothingDryer",
            ObjectKind::IsoClothingWasher => "IsoClothingWasher",
            ObjectKind::IsoStove => "IsoStove",
            ObjectKind::IsoGenerator => "IsoGenerator",
            ObjectKind::IsoTrap => "IsoTrap",
            ObjectKind::IsoCarBatteryCharger => "IsoCarBatteryCharger",
            ObjectKind::IsoCompost => "IsoCompost",
            ObjectKind::IsoBarbecue { .. } => "IsoBarbecue",
            ObjectKind::IsoJukebox => "IsoJukebox",
            ObjectKind::IsoRadio => "IsoRadio",
            ObjectKind::IsoTelevision => "IsoTelevision",
            ObjectKind::IsoMannequin => "IsoMannequin",
            ObjectKind::IsoTree(_) => "IsoTree",
            ObjectKind::IsoWorldInventoryObject => "IsoWorldInventoryObject",
            ObjectKind::IsoFire => "IsoFire",
            ObjectKind::IsoFeedingTrough => "IsoFeedingTrough",
            ObjectKind::IsoHutch => "IsoHutch",
            ObjectKind::IsoAnimalTrack => "IsoAnimalTrack",
            ObjectKind::IsoButcherHook => "IsoButcherHook",
            ObjectKind::IsoBrokenGlass => "IsoBrokenGlass",
        }
    }
}

/// The initial `ItemContainer.capacity`.
const ITEM_CONTAINER_CAPACITY: i32 = 50;

/// `Integer.parseInt` of a capacity property.
fn parse_capacity(v: &str) -> Result<i32, String> {
    java::parse_int(v)
        .ok_or_else(|| format!("java.lang.NumberFormatException: For input string: \"{v}\""))
}

/// zombie.iso.IsoObject: an object standing on a square. Owned by its `IsoGridSquare`.
#[derive(Clone, Debug, PartialEq)]
pub struct IsoObject {
    pub kind: ObjectKind,
    pub sprite: Option<SpriteRef>,
    /// zombie.iso.IsoObject.attachedAnimSprite: overlay sprites drawn with this object (`None` until the first one).
    pub attached_anim_sprite: Option<Vec<SpriteRef>>,
    /// zombie.iso.IsoObject.tile (setTile): the tile name the object was created from.
    pub tile: Option<String>,
    pub render_y_offset: f32,
    pub tintr: f32,
    pub tintg: f32,
    pub tintb: f32,
    pub outline_on_mouseover: bool,
    /// zombie.iso.IsoObject.rerouteCollide is set (a window took over this wall's collision).
    pub reroute_collide: bool,
    /// The object is also in `IsoGridSquare.specialObjects`.
    pub special: bool,
    /// zombie.iso.IsoObject.name (`getName`/`setName`): what the erosion code marks its objects with.
    pub name: Option<String>,
    /// zombie.iso.IsoObject.damage (field initialiser 100) and `partialThumpDmg` (0.0).
    pub damage: i16,
    pub partial_thump_dmg: f32,
    /// What a save loaded for this object beyond the fields above (`None` for objects the map loader made).
    pub save: Option<Box<ObjectSave>>,
    /// zombie.iso.IsoObject.container, then `secondaryContainers`, of an object the map loader made (a saved object's
    /// are in `save`). Empty: `container == null`, which has no secondary container either.
    pub containers: Vec<LootContainer>,
}

impl IsoObject {
    /// The id of the item an IsoWorldInventoryObject holds.
    pub fn floor_item_id(&self) -> Option<i32> {
        match self.save.as_ref().map(|s| &s.class) {
            Some(super::chunk_save::ClassSave::WorldInventory(w)) => w.item.as_ref().map(|i| i.id),
            _ => None,
        }
    }

    pub fn new(kind: ObjectKind, sprite: Option<SpriteRef>) -> Self {
        IsoObject {
            kind,
            sprite,
            attached_anim_sprite: None,
            tile: None,
            render_y_offset: 0.0,
            tintr: 1.0,
            tintg: 1.0,
            tintb: 1.0,
            outline_on_mouseover: false,
            reroute_collide: false,
            special: false,
            name: None,
            damage: 100,
            partial_thump_dmg: 0.0,
            save: None,
            containers: Vec::new(),
        }
    }

    /// zombie.iso.IsoObject.createContainersFromSpriteProperties: the container the sprite's `container`,
    /// `ContainerCapacity` and `ContainerPosition` describe and the `Freezer` one next to it (or instead of it).
    /// Nothing for an object that has a container, loaded or made. IsoFeedingTrough (slave troughs get none) and
    /// IsoStackedWasherDryer (its override adds a washer and a dryer) are not made by CellLoader: NOT PORTED.
    pub fn create_containers_from_sprite_properties(
        &mut self,
        sm: &IsoSpriteManager,
        alias: &TilePropertyAliasMap,
        square: (i32, i32, i32),
    ) -> Result<(), String> {
        let Some(sprite) = self.sprite else {
            return Ok(());
        };
        if !self.containers.is_empty()
            || self.save.as_ref().is_some_and(|s| !s.containers.is_empty())
        {
            return Ok(());
        }
        let p = &sm.sprite(sprite).properties;
        let container_type = p.get(alias, pt::CONTAINER);
        if matches!(
            container_type,
            Some("fruitbusha" | "fruitbushb" | "fruitbushc" | "fruitbushd" | "fruitbushe" | "corn")
        ) {
            return Ok(());
        }
        let new = |name: &str, capacity| {
            let (x, y, z) = square;
            LootContainer::new(
                name,
                capacity,
                Some(LootSquare {
                    x,
                    y,
                    z,
                    room: None,
                }),
            )
        };
        if p.has(IsoFlagType::container) {
            // `new ItemContainer(null, ..)` of a flag without a value is not modelled (the type is read by every use)
            let mut c = new(
                container_type.ok_or("java.lang.NullPointerException: container type")?,
                ITEM_CONTAINER_CAPACITY,
            );
            self.outline_on_mouseover = true;
            if let Some(v) = p.get(alias, pt::CONTAINER_CAPACITY) {
                c.capacity = parse_capacity(v)?;
            }
            c.container_position = p.get(alias, pt::CONTAINER_POSITION).map(str::to_string);
            self.containers.push(c);
        }
        if p.has_str(alias, "Freezer") {
            let mut freezer = new("freezer", 15);
            if let Some(v) = p.get(alias, "FreezerCapacity") {
                freezer.capacity = parse_capacity(v)?;
            }
            freezer.freezer_position = p.get(alias, "FreezerPosition").map(str::to_string);
            self.containers.push(freezer);
        }
        Ok(())
    }

    /// The container the constructors of zombie.iso.objects.IsoBarbecue and IsoFireplace make when the sprite has a
    /// `ContainerCapacity`: of the sprite's `container` type, else of `default_type`.
    pub fn create_heater_container(
        &mut self,
        sm: &IsoSpriteManager,
        alias: &TilePropertyAliasMap,
        square: (i32, i32, i32),
        default_type: &str,
    ) -> Result<(), String> {
        let Some(sprite) = self.sprite else {
            return Ok(());
        };
        let p = &sm.sprite(sprite).properties;
        let Some(capacity) = p.get(alias, pt::CONTAINER_CAPACITY) else {
            return Ok(());
        };
        let name = if p.has(IsoFlagType::container) {
            p.get(alias, pt::CONTAINER)
                .ok_or("java.lang.NullPointerException: container type")?
        } else {
            default_type
        };
        let (x, y, z) = square;
        self.containers.push(LootContainer::new(
            name,
            parse_capacity(capacity)?,
            Some(LootSquare {
                x,
                y,
                z,
                room: None,
            }),
        ));
        Ok(())
    }

    /// zombie.iso.objects.IsoDoor.ToggleDoorSilent: flips a door between open and closed and shows the matching
    /// sprite. No effect on other objects. Barricades are not modelled. The caller recalculates the square afterwards.
    pub fn toggle_door_silent(&mut self) -> bool {
        let ObjectKind::IsoDoor(d) = &mut self.kind else {
            return false;
        };
        d.open = !d.open;
        self.sprite = if d.open {
            d.open_sprite
        } else {
            d.closed_sprite
        };
        true
    }

    /// zombie.iso.IsoObject.hasProperty (IsoFlagType)
    pub fn has_property(&self, sm: &IsoSpriteManager, flag: IsoFlagType) -> bool {
        self.sprite
            .is_some_and(|s| sm.sprite(s).properties.has(flag))
    }
    /// zombie.iso.IsoObject.hasProperty (IsoPropertyType)
    pub fn has_property_str(
        &self,
        sm: &IsoSpriteManager,
        alias: &TilePropertyAliasMap,
        name: &str,
    ) -> bool {
        self.sprite
            .is_some_and(|s| sm.sprite(s).properties.has_str(alias, name))
    }
    /// zombie.iso.IsoObject.getType
    pub fn get_type(&self, sm: &IsoSpriteManager) -> IsoObjectType {
        self.sprite
            .map_or(IsoObjectType::MAX, |s| sm.sprite(s).tile_type)
    }
    /// zombie.iso.IsoObject.isWallSE
    pub fn is_wall_se(&self, sm: &IsoSpriteManager) -> bool {
        self.has_property(sm, IsoFlagType::WallSE)
    }
    /// zombie.iso.IsoObject.isTableSurface
    pub fn is_table_surface(&self, sm: &IsoSpriteManager, alias: &TilePropertyAliasMap) -> bool {
        self.sprite
            .is_some_and(|s| sm.sprite(s).properties.is_table(alias))
    }
    /// zombie.iso.IsoObject.getSurfaceOffset
    pub fn get_surface_offset(&self, sm: &IsoSpriteManager, alias: &TilePropertyAliasMap) -> f32 {
        match self.sprite {
            Some(s) if self.is_table_surface(sm, alias) => {
                sm.sprite(s).properties.get_surface(alias) as f32
            }
            _ => 0.0,
        }
    }
    /// zombie.iso.IsoObject.attachedAnimSprite.add(IsoSpriteInstance.get(spr))
    pub fn attach(&mut self, spr: SpriteRef) {
        self.attached_anim_sprite
            .get_or_insert_with(|| Vec::with_capacity(4))
            .push(spr);
    }

    /// zombie.iso.IsoObject.isFloor
    pub fn is_floor(&self, sm: &IsoSpriteManager) -> bool {
        self.has_property(sm, IsoFlagType::solidfloor)
    }

    /// zombie.iso.IsoObject.isWallN
    pub fn is_wall_n(&self, sm: &IsoSpriteManager) -> bool {
        self.has_property(sm, IsoFlagType::WallN) || self.has_property(sm, IsoFlagType::WallNTrans)
    }

    /// zombie.iso.IsoObject.isWallW
    pub fn is_wall_w(&self, sm: &IsoSpriteManager) -> bool {
        self.has_property(sm, IsoFlagType::WallW) || self.has_property(sm, IsoFlagType::WallWTrans)
    }

    /// zombie.iso.IsoObject.isWall
    pub fn is_wall(&self, sm: &IsoSpriteManager) -> bool {
        self.is_wall_n(sm) || self.is_wall_w(sm)
    }

    /// zombie.iso.IsoObject.isStairsNorth
    pub fn is_stairs_north(&self, sm: &IsoSpriteManager) -> bool {
        matches!(
            self.get_type(sm),
            IsoObjectType::stairsTN | IsoObjectType::stairsMN | IsoObjectType::stairsBN
        )
    }

    /// zombie.iso.IsoObject.isStairsWest
    pub fn is_stairs_west(&self, sm: &IsoSpriteManager) -> bool {
        matches!(
            self.get_type(sm),
            IsoObjectType::stairsTW | IsoObjectType::stairsMW | IsoObjectType::stairsBW
        )
    }

    /// zombie.iso.IsoObject.isStairsObject
    pub fn is_stairs_object(&self, sm: &IsoSpriteManager) -> bool {
        self.is_stairs_north(sm) || self.is_stairs_west(sm)
    }

    /// zombie.iso.IsoObject.getHoppableDirection (`Some(true)` = NORTH_SOUTH, `Some(false)` = EAST_WEST)
    pub fn hoppable_direction(&self, sm: &IsoSpriteManager) -> Option<bool> {
        if self.has_property(sm, IsoFlagType::HoppableN) {
            Some(true)
        } else if self.has_property(sm, IsoFlagType::HoppableW) {
            Some(false)
        } else {
            None
        }
    }

    /// zombie.iso.IsoObject.isHoppable
    pub fn is_hoppable(&self, sm: &IsoSpriteManager) -> bool {
        self.hoppable_direction(sm).is_some()
    }

    /// zombie.iso.IsoObject.isTallHoppable
    pub fn is_tall_hoppable(&self, sm: &IsoSpriteManager) -> bool {
        self.has_property(sm, IsoFlagType::TallHoppableN)
            || self.has_property(sm, IsoFlagType::TallHoppableW)
    }
}

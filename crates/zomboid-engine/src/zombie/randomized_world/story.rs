//! `zombie.randomizedWorld.RandomizedWorldBase` and the state of its three story bases
//! (`randomizedBuilding.RandomizedBuildingBase`, `randomizedZoneStory.RandomizedZoneStoryBase`,
//! `randomizedVehicleStory.RandomizedVehicleStoryBase`): one value per story object, built by `constructors.rs`.
//!
//! Ownership, not behaviour, is restructured: a Java story object is a `RandomizedStory`; the instance fields the four
//! bases declare are typed fields, and every field a subclass declares (item lists, `deadSurvivorsStory`, the table
//! stories' `rooms`...) is an explicit `JavaValue` in `extra`, in declaration order. Those subclass fields feed the
//! stories' `randomize*` bodies, which are NOT PORTED (see docs/COMPATIBILITY.md, randomizedWorld).

/// A Java field value of a story subclass, as the constructors leave it.
#[derive(Clone, Debug, PartialEq)]
pub enum JavaValue {
    Int(i32),
    Bool(bool),
    Float(f32),
    Str(String),
    /// `null` (an object reference no constructor sets: a String, an IsoObject...).
    Null,
    /// `ArrayList` / `List`, in insertion order.
    List(Vec<JavaValue>),
    /// `HashMap`, in insertion order (Java's own iteration order is the hash order; readers that iterate must say so).
    Map(Vec<(JavaValue, JavaValue)>),
    /// A story object held by another (RBBasic.deadSurvivorsStory).
    Story(Box<RandomizedStory>),
    /// A new object of a nested helper class (RVSUtilityVehicle.params), by its Java binary class name. PLACEHOLDER:
    /// its fields (all null / 0 / false after construction) are not modelled; the bodies that fill them are not ported.
    Object(&'static str),
}

impl JavaValue {
    pub fn str(s: &str) -> Self {
        JavaValue::Str(s.to_string())
    }
}

/// zombie.randomizedWorld.RandomizedWorldBase's instance fields.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct WorldBaseFields {
    pub minimum_days: i32,
    pub maximum_days: i32,
    pub minimum_rooms: i32,
    pub unique: bool,
    pub rvs_vehicle_key_added_to_zombie: bool,
    pub is_rat: bool,
    pub name: Option<String>,
    /// `protected String debugLine = "";`
    pub debug_line: String,
    pub really_always_force: bool,
}

/// zombie.randomizedWorld.randomizedBuilding.RandomizedBuildingBase's instance fields (the RDS and table stories extend it).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct BuildingFields {
    pub chance: i32,
    pub always_do: bool,
}

/// zombie.randomizedWorld.randomizedZoneStory.RandomizedZoneStoryBase's instance fields.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ZoneStoryFields {
    pub always_do: bool,
    pub chance: i32,
    pub min_zone_width: i32,
    pub min_zone_height: i32,
    /// `public final ArrayList<String> zoneType = new ArrayList<>();`
    pub zone_type: Vec<String>,
}

/// zombie.randomizedWorld.randomizedVehicleStory.RandomizedVehicleStoryBase's instance fields.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct VehicleStoryFields {
    pub chance: i32,
    pub horizontal_zone: bool,
    pub zone_width: i32,
    pub min_x: i32,
    pub min_y: i32,
    pub max_x: i32,
    pub max_y: i32,
    pub min_zone_width: i32,
    pub min_zone_height: i32,
    pub needs_pavement: bool,
    pub needs_dirt: bool,
    pub needs_region: bool,
    pub needs_farmland: bool,
    pub needs_rural_vegetation: bool,
    pub not_town: bool,
}

/// Which of the three bases a story extends (`World`: RandomizedWorldBase itself, or randomizedRanch).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoryKind {
    World,
    Building,
    Zone,
    Vehicle,
}

#[derive(Clone, Debug, PartialEq)]
pub enum KindFields {
    World,
    Building(BuildingFields),
    Zone(ZoneStoryFields),
    Vehicle(VehicleStoryFields),
}

/// One story object of `zombie.randomizedWorld`.
#[derive(Clone, Debug, PartialEq)]
pub struct RandomizedStory {
    /// The class chain from `RandomizedWorldBase` to the object's class (simple names).
    pub chain: &'static [&'static str],
    pub base: WorldBaseFields,
    pub kind: KindFields,
    /// The fields the subclasses declare: (declaring class, field name, value), in declaration order.
    pub extra: Vec<(&'static str, &'static str, JavaValue)>,
}

impl RandomizedStory {
    /// The base part of `new X()`: every field of RandomizedWorldBase and of the story's base class at its Java
    /// default or initializer (`debugLine = ""`, `zoneType = new ArrayList<>()`).
    pub fn new(kind: StoryKind, chain: &'static [&'static str]) -> Self {
        RandomizedStory {
            chain,
            base: WorldBaseFields::default(),
            kind: match kind {
                StoryKind::World => KindFields::World,
                StoryKind::Building => KindFields::Building(BuildingFields::default()),
                StoryKind::Zone => KindFields::Zone(ZoneStoryFields::default()),
                StoryKind::Vehicle => KindFields::Vehicle(VehicleStoryFields::default()),
            },
            extra: Vec::new(),
        }
    }

    /// The object's class (simple name).
    pub fn class_name(&self) -> &'static str {
        self.chain.last().copied().unwrap_or("RandomizedWorldBase")
    }

    /// Whether the object is an instance of `class` (simple name).
    pub fn is_instance_of(&self, class: &str) -> bool {
        self.chain.contains(&class)
    }

    pub fn building(&self) -> Option<&BuildingFields> {
        match &self.kind {
            KindFields::Building(b) => Some(b),
            _ => None,
        }
    }
    pub fn zone(&self) -> Option<&ZoneStoryFields> {
        match &self.kind {
            KindFields::Zone(z) => Some(z),
            _ => None,
        }
    }
    pub fn vehicle(&self) -> Option<&VehicleStoryFields> {
        match &self.kind {
            KindFields::Vehicle(v) => Some(v),
            _ => None,
        }
    }

    /// For the generated constructors: the object is a building story (the generator checked the class chain).
    pub(super) fn building_mut(&mut self) -> &mut BuildingFields {
        match &mut self.kind {
            KindFields::Building(b) => b,
            _ => unreachable!("constructors.rs sets building fields on a building story only"),
        }
    }
    pub(super) fn zone_mut(&mut self) -> &mut ZoneStoryFields {
        match &mut self.kind {
            KindFields::Zone(z) => z,
            _ => unreachable!("constructors.rs sets zone story fields on a zone story only"),
        }
    }
    pub(super) fn vehicle_mut(&mut self) -> &mut VehicleStoryFields {
        match &mut self.kind {
            KindFields::Vehicle(v) => v,
            _ => unreachable!("constructors.rs sets vehicle story fields on a vehicle story only"),
        }
    }

    /// `this.<field> = v` on a subclass field (the field initializer adds it, later assignments replace it).
    pub(super) fn set_extra(&mut self, class: &'static str, field: &'static str, v: JavaValue) {
        if let Some(e) = self.extra.iter_mut().find(|e| e.0 == class && e.1 == field) {
            e.2 = v;
        } else {
            self.extra.push((class, field, v));
        }
    }
    fn extra_slot(&mut self, class: &'static str, field: &'static str) -> &mut JavaValue {
        let i = match self.extra.iter().position(|e| e.0 == class && e.1 == field) {
            Some(i) => i,
            None => {
                self.extra.push((class, field, JavaValue::Null));
                self.extra.len() - 1
            }
        };
        &mut self.extra[i].2
    }
    /// `this.<list>.add(v)`.
    pub(super) fn extra_push(&mut self, class: &'static str, field: &'static str, v: JavaValue) {
        if let JavaValue::List(l) = self.extra_slot(class, field) {
            l.push(v);
        }
    }
    /// `this.<map>.put(k, v)`.
    pub(super) fn extra_put(
        &mut self,
        class: &'static str,
        field: &'static str,
        k: JavaValue,
        v: JavaValue,
    ) {
        if let JavaValue::Map(m) = self.extra_slot(class, field) {
            if let Some(e) = m.iter_mut().find(|e| e.0 == k) {
                e.1 = v;
            } else {
                m.push((k, v));
            }
        }
    }

    /// A subclass field's value.
    pub fn extra(&self, field: &str) -> Option<&JavaValue> {
        self.extra.iter().rev().find(|e| e.1 == field).map(|e| &e.2)
    }

    /// RBBasic.getSurvivorStories: the dead survivor stories RBBasic's constructor made (empty for another class).
    pub fn survivor_stories(&self) -> Vec<&RandomizedStory> {
        match self.extra("deadSurvivorsStory") {
            Some(JavaValue::List(l)) => l
                .iter()
                .filter_map(|v| match v {
                    JavaValue::Story(s) => Some(&**s),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    /// zombie.randomizedWorld.RandomizedWorldBase.getName
    pub fn get_name(&self) -> Option<&str> {
        self.base.name.as_deref()
    }

    /// zombie.randomizedWorld.RandomizedWorldBase.isTimeValid: `world_age_days_since_begin` is
    /// `GameTime.getInstance().getWorldAgeDaysSinceBegin()` (a double the original narrows to float). `force` is unused
    /// there too. `!(a > b)` is the original's (it is not `a <= b` for a NaN age).
    #[allow(clippy::neg_cmp_op_on_partial_ord)]
    pub fn is_time_valid(&self, _force: bool, world_age_days_since_begin: f64) -> bool {
        let b = &self.base;
        if b.minimum_days == 0 && b.maximum_days == 0 {
            true
        } else {
            let world_age_days = world_age_days_since_begin as f32;
            if b.minimum_days > 0 && world_age_days < b.minimum_days as f32 {
                false
            } else {
                b.maximum_days <= 0 || !(world_age_days > b.maximum_days as f32)
            }
        }
    }

    /// zombie.randomizedWorld.randomizedBuilding.RandomizedBuildingBase.getChance(IsoGridSquare): the "Rat Infested
    /// House" story weighs `SandboxOptions.getCurrentRatIndex() / 10` (at least 1 only when negative, as the original
    /// writes it), "Trashed Building" weighs `SandboxOptions.getCurrentLootedChance(sq)`, every other its `chance`.
    /// The two sandbox values are the caller's (`SandboxOptions::get_current_rat_index` / `get_current_looted_chance`).
    /// zombie.randomizedWorld.randomizedVehicleStory.RandomizedVehicleStoryBase.getChance: the plain `chance`.
    /// A zone story has a public `chance` field and no getter: that field.
    pub fn get_chance(&self, current_rat_index: i32, current_looted_chance: i32) -> i32 {
        match &self.kind {
            KindFields::Building(b) => {
                if self.base.name.as_deref() == Some("Rat Infested House") {
                    let mut rat_factor = current_rat_index / 10;
                    if rat_factor < 0 {
                        rat_factor = 1;
                    }
                    rat_factor
                } else if self.base.name.as_deref() == Some("Trashed Building") {
                    current_looted_chance
                } else {
                    b.chance
                }
            }
            KindFields::Zone(z) => z.chance,
            KindFields::Vehicle(v) => v.chance,
            KindFields::World => 0,
        }
    }

    /// RandomizedBuildingBase.isAlwaysDo / RandomizedZoneStoryBase.alwaysDo.
    pub fn is_always_do(&self) -> bool {
        match &self.kind {
            KindFields::Building(b) => b.always_do,
            KindFields::Zone(z) => z.always_do,
            _ => false,
        }
    }

    /// zombie.randomizedWorld.randomizedVehicleStory.RandomizedVehicleStoryBase.getMinZoneWidth
    pub fn get_min_zone_width(&self) -> i32 {
        let w = self.vehicle().map_or(0, |v| v.min_zone_width);
        if w <= 0 {
            10
        } else {
            w
        }
    }

    /// zombie.randomizedWorld.randomizedVehicleStory.RandomizedVehicleStoryBase.getMinZoneHeight
    pub fn get_min_zone_height(&self) -> i32 {
        let h = self.vehicle().map_or(0, |v| v.min_zone_height);
        if h <= 0 {
            5
        } else {
            h
        }
    }

    /// Every instance field as (declaring class, Java field name, value), the base classes' first: what a reflective
    /// dump of the Java object reads (the oracle's `randomizedworld` case).
    pub fn fields(&self) -> Vec<(&'static str, &'static str, JavaValue)> {
        use JavaValue::{Bool, Int, List, Null, Str};
        let b = &self.base;
        let mut out = vec![
            ("RandomizedWorldBase", "minimumDays", Int(b.minimum_days)),
            ("RandomizedWorldBase", "maximumDays", Int(b.maximum_days)),
            ("RandomizedWorldBase", "minimumRooms", Int(b.minimum_rooms)),
            ("RandomizedWorldBase", "unique", Bool(b.unique)),
            (
                "RandomizedWorldBase",
                "rvsVehicleKeyAddedToZombie",
                Bool(b.rvs_vehicle_key_added_to_zombie),
            ),
            ("RandomizedWorldBase", "isRat", Bool(b.is_rat)),
            (
                "RandomizedWorldBase",
                "name",
                b.name.clone().map_or(Null, Str),
            ),
            (
                "RandomizedWorldBase",
                "debugLine",
                Str(b.debug_line.clone()),
            ),
            (
                "RandomizedWorldBase",
                "reallyAlwaysForce",
                Bool(b.really_always_force),
            ),
        ];
        match &self.kind {
            KindFields::World => {}
            KindFields::Building(k) => {
                const C: &str = "RandomizedBuildingBase";
                out.push((C, "chance", Int(k.chance)));
                out.push((C, "alwaysDo", Bool(k.always_do)));
            }
            KindFields::Zone(k) => {
                const C: &str = "RandomizedZoneStoryBase";
                out.push((C, "alwaysDo", Bool(k.always_do)));
                out.push((C, "chance", Int(k.chance)));
                out.push((C, "minZoneWidth", Int(k.min_zone_width)));
                out.push((C, "minZoneHeight", Int(k.min_zone_height)));
                out.push((
                    C,
                    "zoneType",
                    List(k.zone_type.iter().map(|z| Str(z.clone())).collect()),
                ));
            }
            KindFields::Vehicle(k) => {
                const C: &str = "RandomizedVehicleStoryBase";
                for (n, v) in [
                    ("chance", Int(k.chance)),
                    ("horizontalZone", Bool(k.horizontal_zone)),
                    ("zoneWidth", Int(k.zone_width)),
                    ("minX", Int(k.min_x)),
                    ("minY", Int(k.min_y)),
                    ("maxX", Int(k.max_x)),
                    ("maxY", Int(k.max_y)),
                    ("minZoneWidth", Int(k.min_zone_width)),
                    ("minZoneHeight", Int(k.min_zone_height)),
                    ("needsPavement", Bool(k.needs_pavement)),
                    ("needsDirt", Bool(k.needs_dirt)),
                    ("needsRegion", Bool(k.needs_region)),
                    ("needsFarmland", Bool(k.needs_farmland)),
                    ("needsRuralVegetation", Bool(k.needs_rural_vegetation)),
                    ("notTown", Bool(k.not_town)),
                ] {
                    out.push((C, n, v));
                }
            }
        }
        out.extend(self.extra.iter().cloned());
        out
    }
}

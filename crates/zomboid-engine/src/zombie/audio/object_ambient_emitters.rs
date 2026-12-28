//! zombie.audio.ObjectAmbientEmitters: the hum of fridges, the machines, lamps and clocks, dripping taps, tents and trees.
//! zombie.audio.TreeSoundManager: the rustle of the bushes a character walks through.
use std::collections::HashMap;

use crate::fmod::fmod::fmod_sound_emitter::ParameterId;
use crate::zombie::audio::ambient_walls::{
    own_emitter, start_if_silent, stop_or_trigger, AmbientWorld,
};
use crate::zombie::audio::audio_system::{AudioSystem, EmitterId};
use crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
use crate::zombie::iso::chunk_save::ClassSave;
use crate::zombie::iso::iso_grid_square::IsoGridSquare;
use crate::zombie::iso::iso_object::{IsoObject, ObjectKind};
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;
use crate::zombie::iso::sprite_details::iso_object_type::IsoObjectType;

/// ObjectAmbientEmitters.PowerPolicy
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PowerPolicy {
    NotRequired,
    InteriorHydro,
    ExteriorOk,
    StreetLight,
}

/// ObjectAmbientEmitters.powerPolicyMap
fn power_policy(sound: &str) -> PowerPolicy {
    match sound {
        "FactoryMachineAmbiance"
        | "HotdogMachineAmbiance"
        | "JukeboxAmbiance"
        | "ControlStationAmbiance"
        | "ClockAmbiance"
        | "ArcadeMachineAmbiance" => PowerPolicy::InteriorHydro,
        "PayPhoneAmbiance" | "NeonLightAmbiance" | "NeonSignAmbiance" | "GasPumpAmbiance"
        | "LightBulbAmbiance" | "PylonTowerAmbience" => PowerPolicy::ExteriorOk,
        "StreetLightAmbiance" => PowerPolicy::StreetLight,
        _ => PowerPolicy::NotRequired,
    }
}

/// ObjectAmbientEmitters.PerObjectLogic
#[derive(Clone, Debug, PartialEq)]
enum Logic {
    FridgeHum(u8),
    WaterDrip,
    Tent,
    Tree,
    Ambient(String),
}

const FRIDGES: [&str; 6] = [
    "FridgeHumA",
    "FridgeHumB",
    "FridgeHumC",
    "FridgeHumD",
    "FridgeHumE",
    "FridgeHumF",
];

impl Logic {
    fn sound(&self) -> &str {
        match self {
            Logic::FridgeHum(i) => FRIDGES[usize::from(*i)],
            Logic::WaterDrip => "WaterDrip",
            Logic::Tent => "TentAmbiance",
            Logic::Tree => "TreeAmbiance",
            Logic::Ambient(s) => s,
        }
    }
}

/// What the power and the water of the world decide.
#[derive(Clone, Copy, Debug)]
pub struct Supplies {
    /// SandboxOptions.doesPowerGridExist. PLACEHOLDER: `isNoPower` (the derelict places) and the generators.
    pub grid_power: bool,
    pub water: bool,
    /// GameTime.getNight
    pub night: f32,
}

/// An object with an emitter: its square, its place in the square's list, and its tile (another object there is another
/// one).
#[derive(Clone, Debug, PartialEq)]
struct AmbientObject {
    at: (i32, i32, i32),
    index: usize,
    sprite: Option<crate::zombie::iso::sprite::iso_sprite_manager::SpriteRef>,
    light_switch: bool,
    logic: Logic,
}

impl AmbientObject {
    fn get<'a>(&self, w: &'a AmbientWorld) -> Option<(&'a IsoGridSquare, &'a IsoObject)> {
        let s = w.square(self.at.0, self.at.1, self.at.2)?;
        let o = s.objects.get(self.index)?;
        (matches!(self.logic, Logic::Ambient(_)) || o.sprite == self.sprite).then_some((s, o))
    }

    fn same(&self, o: &AmbientObject) -> bool {
        self.at == o.at && self.index == o.index
    }
}

/// zombie.iso.IsoObject.getFacingPosition
fn facing_position(w: &AmbientWorld, s: &IsoGridSquare, o: &IsoObject) -> (f32, f32) {
    let (x, y) = (s.x as f32, s.y as f32);
    let has = |f| {
        o.sprite
            .is_some_and(|sp| w.sprites.sprite(sp).properties.has(f))
    };
    let edges = if o.get_type(w.sprites) == IsoObjectType::wall {
        if has(F::collideN) && has(F::collideW) {
            return (x, y);
        }
        [
            (F::collideN, (x + 0.5, y)),
            (F::collideW, (x, y + 0.5)),
            (F::DoorWallN, (x + 0.5, y)),
            (F::DoorWallW, (x, y + 0.5)),
        ]
    } else {
        [
            (F::attachedN, (x + 0.5, y)),
            (F::attachedS, (x + 0.5, y + 1.0)),
            (F::attachedW, (x, y + 0.5)),
            (F::attachedE, (x + 1.0, y + 0.5)),
        ]
    };
    edges
        .iter()
        .find(|(f, _)| has(*f))
        .map_or((x + 0.5, y + 0.5), |e| e.1)
}

/// zombie.inventory.ItemContainer.isSquarePowered
fn is_square_powered(w: &AmbientWorld, s: &IsoGridSquare, p: Supplies) -> bool {
    let in_room = |dx: i32, dy: i32| {
        w.square(s.x + dx, s.y + dy, s.z)
            .is_some_and(|b| b.room.is_some())
    };
    p.grid_power
        && (s.room.is_some() || in_room(0, -1) || in_room(0, 1) || in_room(-1, 0) || in_room(1, 0))
}

/// `getContainerByEitherType("fridge", "freezer") != null`
fn has_fridge(o: &IsoObject) -> bool {
    let cold = |t: &str| t == "fridge" || t == "freezer";
    o.containers.iter().any(|c| cold(&c.type_name))
        || o.save
            .as_ref()
            .is_some_and(|s| s.containers.iter().any(|c| cold(&c.r#type)))
}

impl AmbientObject {
    /// PerObjectLogic.shouldPlaySound, with `getObjectIndex() != -1`
    fn should_play(&self, w: &AmbientWorld, p: Supplies) -> bool {
        let Some((s, o)) = self.get(w) else {
            return false;
        };
        match &self.logic {
            Logic::FridgeHum(_) => has_fridge(o) && is_square_powered(w, s, p),
            Logic::WaterDrip => p.water,
            Logic::Tent | Logic::Tree => true,
            Logic::Ambient(sound) => {
                if let Some(ClassSave::LightSwitch(l)) = o.save.as_ref().map(|s| &s.class) {
                    if !l.activated {
                        return false;
                    }
                }
                let building = || w.meta.get_associated_building_at(s.x, s.y).is_some();
                match power_policy(sound) {
                    PowerPolicy::NotRequired => true,
                    PowerPolicy::InteriorHydro => p.grid_power && (s.room.is_some() || building()),
                    PowerPolicy::ExteriorOk => p.grid_power,
                    PowerPolicy::StreetLight => p.grid_power && p.night >= 0.5,
                }
            }
        }
    }
}

struct Slot {
    object: Option<AmbientObject>,
    emitter: Option<EmitterId>,
    instance: i64,
    playing: bool,
    /// ParameterCurrentZone of a tree
    zone: Option<ParameterId>,
}

impl Slot {
    fn stop_playing(&mut self, a: &mut AudioSystem) {
        let Some(id) = self.emitter.filter(|_| self.instance != 0) else {
            return;
        };
        if matches!(&self.object, Some(o) if o.logic == Logic::Tree) {
            let (e, core) = a.emitter(id);
            e.stop_or_trigger_sound_by_name(core, "BirdInTree");
        }
        stop_or_trigger(a, id, self.instance);
        self.instance = 0;
    }

    fn play_sound(
        &mut self,
        a: &mut AudioSystem,
        at: (f32, f32),
        object: AmbientObject,
        zone: f32,
    ) {
        let id = *self.emitter.get_or_insert_with(|| own_emitter(a));
        let pos = (at.0, at.1, object.at.2 as f32);
        let (instance, new) = start_if_silent(a, id, pos, object.logic.sound(), self.instance);
        self.instance = instance;
        if new {
            match &object.logic {
                Logic::Tree => {
                    let p = *self
                        .zone
                        .get_or_insert_with(|| a.core.new_local_parameter("CurrentZone"));
                    a.core.parameters[p].next = zone;
                    let (e, core) = a.emitter(id);
                    e.add_parameter(p);
                    e.play_sound(core, "BirdInTree");
                }
                // PLACEHOLDER: "SinkType" stays at the event's own value
                Logic::FridgeHum(_) | Logic::Ambient(_) => {
                    // the grid gives the power: no generator
                    let (e, core) = a.emitter(id);
                    let powered = !matches!(&object.logic, Logic::Ambient(s) if power_policy(s) == PowerPolicy::NotRequired);
                    if powered {
                        e.set_parameter_value_by_name(core, instance, "Generator", 0.0);
                    }
                    if object.light_switch {
                        // a switch that is off does not play
                        e.set_parameter_value_by_name(core, instance, "LightSwitch", 1.0);
                    }
                }
                Logic::WaterDrip | Logic::Tent => {}
            }
        }
        self.object = Some(object);
        self.playing = true;
        let (e, core) = a.emitter(id);
        e.tick(core);
    }
}

/// zombie.audio.parameters.ParameterCurrentZone's label
fn current_zone(kind: Option<&str>) -> f32 {
    match kind {
        Some("DeepForest") => 1.0,
        Some("Farm") => 2.0,
        Some("Nav") => 4.0,
        Some("TownZone") => 5.0,
        Some("TrailerPark") => 6.0,
        Some("Vegitation") => 7.0,
        Some(t) if t.ends_with("Forest") => 3.0,
        _ => 0.0,
    }
}

/// zombie.audio.ObjectAmbientEmitters: 16 slots for the nearest objects.
pub struct ObjectAmbientEmitters {
    slots: [Slot; 16],
    /// IsoChunk.objectEmitterData of the chunks around the player
    chunks: HashMap<(i32, i32), Vec<AmbientObject>>,
}

impl Default for ObjectAmbientEmitters {
    fn default() -> Self {
        ObjectAmbientEmitters {
            slots: std::array::from_fn(|_| Slot {
                object: None,
                emitter: None,
                instance: 0,
                playing: false,
                zone: None,
            }),
            chunks: HashMap::new(),
        }
    }
}

impl ObjectAmbientEmitters {
    /// IsoObject.addToWorld's emitters of a chunk. PLACEHOLDER: the choices (one tree of 40, one tap of 15, the hum of a
    /// fridge) are `Rand` draws of the chunk's load in the original; here `pick` draws them from another generator, so
    /// that the world's stream stays what the oracles measured.
    fn chunk_objects(
        w: &AmbientWorld,
        alias: &TilePropertyAliasMap,
        (wx, wy): (i32, i32),
        p: Supplies,
        pick: &mut dyn FnMut(i32) -> i32,
    ) -> Vec<AmbientObject> {
        let mut out = Vec::new();
        for z in -32..32 {
            for i in 0..64 {
                let at = (wx * 8 + i % 8, wy * 8 + i / 8, z);
                let Some(s) = w.square(at.0, at.1, z) else {
                    continue;
                };
                for (index, o) in s.objects.iter().enumerate() {
                    let sprite = o.sprite.map(|sp| w.sprites.sprite(sp));
                    let tent = sprite.is_some_and(|s| {
                        s.name
                            .as_deref()
                            .is_some_and(|n| n.starts_with("camping_01"))
                            && matches!(s.tile_sheet_index, 0 | 3)
                    });
                    let ambient = sprite.and_then(|s| s.properties.get(alias, "AmbientSound"));
                    let logic = if has_fridge(o) && is_square_powered(w, s, p) {
                        Some(Logic::FridgeHum(pick(6) as u8))
                    } else if p.water
                        && sprite.is_some_and(|s| s.properties.has(F::waterPiped))
                        && pick(15) == 0
                    {
                        Some(Logic::WaterDrip)
                    } else if tent {
                        Some(Logic::Tent)
                    } else if matches!(o.kind, ObjectKind::IsoTree(_)) && pick(40) == 0 {
                        Some(Logic::Tree)
                    } else {
                        // ChunkData.addObject keeps the first logic of an object
                        ambient.map(|s| Logic::Ambient(s.to_string()))
                    };
                    out.extend(logic.map(|logic| AmbientObject {
                        at,
                        index,
                        sprite: o.sprite,
                        light_switch: matches!(o.kind, ObjectKind::IsoLightSwitch),
                        logic,
                    }));
                }
            }
        }
        out
    }

    /// ObjectAmbientEmitters.update for the player on (x, y)
    #[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
    pub fn update(
        &mut self,
        a: &mut AudioSystem,
        w: &AmbientWorld,
        alias: &TilePropertyAliasMap,
        p: Supplies,
        (x, y): (f32, f32),
        pick: &mut dyn FnMut(i32) -> i32,
        listener_distance_squared: impl Fn(f32, f32, f32) -> f32,
    ) {
        let (cx, cy) = ((x / 8.0).floor() as i32, (y / 8.0).floor() as i32);
        self.chunks
            .retain(|&(wx, wy), _| (wx - cx).abs() <= 3 && (wy - cy).abs() <= 3);
        // one new chunk per update: the walk over its squares is not felt
        let missing = (-3..=3)
            .flat_map(|dy| (-3..=3).map(move |dx| (cx + dx, cy + dy)))
            .find(|c| !self.chunks.contains_key(c) && w.square(c.0 * 8, c.1 * 8, 0).is_some());
        if let Some(c) = missing {
            let objects = Self::chunk_objects(w, alias, c, p, pick);
            self.chunks.insert(c, objects);
        }
        for s in &mut self.slots {
            s.playing = false;
        }
        let mut objects: Vec<(f32, (f32, f32), &AmbientObject)> = Vec::new();
        for o in self.chunks.values().flatten() {
            // addObject: 30 tiles for what needs power, 15 for the rest
            let powered = matches!(&o.logic, Logic::Ambient(s) if power_policy(s) != PowerPolicy::NotRequired);
            let max = if powered { 30.0f32 } else { 15.0 };
            let (dx, dy) = (o.at.0 as f32 + 0.5 - x, o.at.1 as f32 + 0.5 - y);
            if dx * dx + dy * dy > max * max || !o.should_play(w, p) {
                continue;
            }
            if let Some((s, object)) = o.get(w) {
                let at = facing_position(w, s, object);
                objects.push((listener_distance_squared(at.0, at.1, o.at.2 as f32), at, o));
            }
        }
        objects.sort_by(|a, b| {
            let place = |o: &AmbientObject| (o.at, o.index);
            a.0.total_cmp(&b.0)
                .then_with(|| place(a.2).cmp(&place(b.2)))
        });
        objects.truncate(self.slots.len());
        let zone = |o: &AmbientObject| {
            let chunk = w.meta.get_chunk_data_from_tile(o.at.0, o.at.1);
            let kind = chunk.and_then(|c| {
                c.zones().iter().rev().find_map(|r| {
                    let z = &w.meta.zones[r.0 as usize];
                    let inside =
                        (z.x..z.x + z.w).contains(&o.at.0) && (z.y..z.y + z.h).contains(&o.at.1);
                    z.type_.as_deref().filter(|_| inside)
                })
            });
            current_zone(kind)
        };
        let mut new = Vec::new();
        for (_, at, o) in objects {
            let slot = self
                .slots
                .iter_mut()
                .find(|s| s.object.as_ref().is_some_and(|q| q.same(o)));
            match slot {
                Some(s) => s.play_sound(a, at, o.clone(), zone(o)),
                None => new.push((at, o)),
            }
        }
        for (at, o) in new {
            let Some(s) = self.slots.iter_mut().find(|s| !s.playing) else {
                break;
            };
            if s.object.is_some() {
                s.stop_playing(a);
                s.object = None;
            }
            s.play_sound(a, at, o.clone(), zone(o));
        }
        for s in self.slots.iter_mut().filter(|s| !s.playing) {
            s.stop_playing(a);
            s.object = None;
        }
    }

    /// ObjectAmbientEmitters.Reset
    pub fn reset(&mut self, a: &mut AudioSystem) {
        for s in &mut self.slots {
            s.stop_playing(a);
            s.object = None;
            s.playing = false;
        }
        self.chunks.clear();
    }
}

#[derive(Default)]
struct TreeSlot {
    sound_time: i64,
    square: Option<(i32, i32, i32)>,
    playing: bool,
    emitter: Option<EmitterId>,
    instance: i64,
}

impl TreeSlot {
    fn play_sound(&mut self, a: &mut AudioSystem, q: (i32, i32, i32), ms: i64) {
        let id = *self.emitter.get_or_insert_with(|| own_emitter(a));
        let (e, core) = a.emitter(id);
        e.set_pos(q.0 as f32 + 0.5, q.1 as f32 + 0.5, q.2 as f32);
        if !e.is_playing_name("Bushes") {
            self.instance = e.play_sound(core, "Bushes");
            e.set_parameter_value_by_name(core, self.instance, "Occlusion", 0.0);
        }
        self.square = Some(q);
        self.playing = true;
        self.sound_time = ms;
        e.tick(core);
    }

    fn stop_playing(&mut self, a: &mut AudioSystem) {
        let Some(id) = self.emitter else { return };
        if self.instance != 0 {
            stop_or_trigger(a, id, self.instance);
            self.instance = 0;
        } else {
            let (e, core) = a.emitter(id);
            if !e.is_empty() {
                e.tick(core);
            }
        }
    }
}

/// zombie.audio.TreeSoundManager
#[derive(Default)]
pub struct TreeSoundManager {
    squares: Vec<(i32, i32, i32)>,
    slots: [TreeSlot; 10],
}

impl TreeSoundManager {
    /// TreeSoundManager.addSquare, from IsoMovingObject.doTreeNoises
    pub fn add_square(&mut self, q: (i32, i32, i32)) {
        if !self.squares.contains(&q) {
            self.squares.push(q);
        }
    }

    pub fn update(
        &mut self,
        a: &mut AudioSystem,
        ms: i64,
        listener_distance_squared: impl Fn(f32, f32, f32) -> f32,
    ) {
        for s in &mut self.slots {
            s.playing = false;
        }
        let distance = |q: &(i32, i32, i32)| {
            listener_distance_squared(q.0 as f32 + 0.5, q.1 as f32 + 0.5, q.2 as f32)
        };
        let mut squares = std::mem::take(&mut self.squares);
        squares.sort_by(|a, b| distance(a).total_cmp(&distance(b)));
        squares.truncate(self.slots.len());
        squares.retain(|q| distance(q) <= 400.0);
        let (known, new): (Vec<_>, Vec<_>) = squares
            .into_iter()
            .partition(|q| self.slots.iter().any(|s| s.square == Some(*q)));
        for q in known {
            if let Some(s) = self.slots.iter_mut().find(|s| s.square == Some(q)) {
                s.play_sound(a, q, ms);
            }
        }
        for q in new {
            if let Some(s) = self.slots.iter_mut().find(|s| !s.playing) {
                s.play_sound(a, q, ms);
            }
        }
        for s in &mut self.slots {
            if !s.playing && s.sound_time <= ms - 1000 {
                s.stop_playing(a);
                s.square = None;
            }
        }
    }
}

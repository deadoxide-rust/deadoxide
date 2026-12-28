//! zombie.iso.LightingJNI.checkLights, the part that hands the native library its lights: the room lights of the rooms
//! that have a light switch (`IsoRoomLight`, made by `IsoLightSwitch.chunkLoaded` and `IsoRoom.createLights`) and the placed
//! lamps (`IsoLightSource` of light switches and of objects whose sprite has `lightR/G/B`), as the `addRoomLight` and
//! `addLight` arguments of the library ([`RoomLight`], [`GlobalLight`]); `lighting_colour::colour_pass` consumes them.
//! What moves is handed in by whoever holds it ([`MovingLights`]): the torches of the players and the vehicles, and the
//! lamps of the lightbars and of the televisions that are on.
//!
//! The room-light and `addLight` conversions follow the Java text of `checkLights` (the library side is proven by the
//! `lightingcolor` oracle). What the world feed does NOT model (PLACEHOLDER, see docs/COMPATIBILITY.md): generators
//! (`haveElectricity` is false everywhere, so after the grid shuts off every light is out), `isFascia` squares in
//! `IsoLightSwitch.hasFasciaAdjacentToBuildingSquare`, `isSquarePowered` of plain light objects (approximated by a grid
//! and a building square), fire light sources (a fireplace that burns has its own,
//! as it was saved: nothing here burns its fuel), the order of the cell's lamppost
//! list and of its room lights (the chunk load order), and the bulb burn-out of switches.
use super::chunk_save::{ClassSave, LightSwitchSave};
use super::iso_chunk::GeneratorRange;
use super::iso_chunk::IsoChunk;
use super::iso_grid_square::{GetSquare, IsoGridSquare};
use super::iso_meta_grid::IsoMetaGrid;
use super::iso_object::{IsoObject, ObjectKind};
use super::lighting_colour::{GlobalLight, RoomLight, Torch};
use super::lighting_native::LEVEL_OFFSET;
use super::sprite::iso_sprite_manager::IsoSpriteManager;
use crate::zombie::core::properties::iso_property_type as pt;
use crate::zombie::core::properties::property_container::PropertyContainer;
use crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
use std::collections::HashSet;

/// The power inputs of `checkLights`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightPower {
    /// `IsoWorld.isHydroPowerOn()`: `SandboxOptions.doesPowerGridExist()` (world age in days <= ElecShutModifier)
    pub hydro: bool,
    /// `GameTime.getNight()`
    pub night: f32,
    /// IsoGenerator's ranges, and SandboxOptions.allowExteriorGenerator
    pub generators: GeneratorRange,
    pub exterior_generators: bool,
}

impl LightPower {
    /// zombie.iso.IsoGridSquare.haveElectricity
    fn generated(&self, chunks: &[&IsoChunk], sq: &IsoGridSquare) -> bool {
        self.generated_at(chunks, (sq.x, sq.y, sq.z))
            && (self.exterior_generators
                || !sq.has(super::sprite_details::iso_flag_type::IsoFlagType::exterior))
    }
    fn generated_at(&self, chunks: &[&IsoChunk], (x, y, z): (i32, i32, i32)) -> bool {
        let (wx, wy) = (x.div_euclid(8), y.div_euclid(8));
        chunks
            .iter()
            .find(|c| (c.wx, c.wy) == (wx, wy))
            .is_some_and(|c| c.is_generator_powering_square((x, y, z), self.generators))
    }
}

/// The lights of one frame, in the order `checkLights` would hand them to the library.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LightFeed {
    pub lamps: Vec<GlobalLight>,
    pub rooms: Vec<RoomLight>,
    /// the room (`IsoMetaGrid.iso_rooms` index) of each entry of `rooms`: `IsoRoomLight.room`, what
    /// `IsoRoom.findRoomLightByID` searches
    pub room_of: Vec<usize>,
    pub torches: Vec<Torch>,
}

impl LightFeed {
    /// The feed with the lights that move. `window` as in [`check_lights`].
    pub fn with_moving(mut self, moving: &MovingLights, window: (i32, i32, i32, i32)) -> Self {
        let id = self.lamps.last().map_or(LAMP_ID, |l| l.id + 1);
        for (id, l) in (id..).zip(&moving.lamps) {
            self.lamps.extend(l.add_light(id, window));
        }
        self.torches.clone_from(&moving.torches);
        self
    }
}

/// The lights of `checkLights` that are not in the squares.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MovingLights {
    pub lamps: Vec<Lamp>,
    /// `LightingJNI.torches`
    pub torches: Vec<Torch>,
}

impl MovingLights {
    /// The torches of zombie.iso.LightingJNI.checkLights: one that was there is updated in its place, a new one goes to the
    /// end and one that is not in `now` is dropped, so the library's order is the one they were switched on in.
    pub fn check_torches(&mut self, now: &[Torch]) {
        self.torches.retain(|t| now.iter().any(|n| n.id == t.id));
        for n in now {
            match self.torches.iter_mut().find(|t| t.id == n.id) {
                Some(t) => *t = *n,
                None => self.torches.push(*n),
            }
        }
    }
}

/// What a torch takes from the item in a hand or attached to the body: InventoryItem.getLightDistance, getLightStrength,
/// isTorchCone and getTorchDot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightItem {
    pub distance: i32,
    pub strength: f32,
    pub cone: bool,
    pub dot: f32,
}

/// zombie.iso.LightingJNI.checkPlayerTorches with TorchInfo.set(IsoPlayer, InventoryItem): the first four of
/// `getActiveLightItems`. `look`: IsoGameCharacter.getLookVector.
pub fn player_torches(
    items: &[LightItem],
    player_index: i32,
    [x, y, z]: [f32; 3],
    look: [f32; 2],
) -> Vec<Torch> {
    let torch = |(item, i): (&LightItem, i32)| Torch {
        id: player_index * 4 + i,
        x,
        y,
        z: z + LEVEL_OFFSET as f32,
        r: 1.0,
        g: 0.8235294,
        b: 0.7058824,
        angle_x: look[0],
        angle_y: look[1],
        dist: item.distance as f32,
        strength: item.strength,
        cone: item.cone,
        dot: item.dot,
        focusing: 0,
    };
    items.iter().take(4).zip(1..).map(torch).collect()
}

/// The first lamp's id. The original's `IsoLightSource.nextId` starts at 1 and soon passes the players' torches (1..16); the
/// ids here are given again for each window, so they start after those.
const LAMP_ID: i32 = 17;

/// zombie.iso.objects.IsoLightSwitch's fields a lamp needs.
struct Switch {
    can_be_modified: bool,
    use_battery: bool,
    has_battery: bool,
    has_bulb: bool,
    power: f32,
    primary: [f32; 3],
    activated: bool,
    street_light: bool,
    light_room: bool,
    /// the save carried this object (`IsoLightSwitch.load`), else `CellLoader` made it
    saved: bool,
}

fn switch_of(
    o: &IsoObject,
    sq: &IsoGridSquare,
    sm: &IsoSpriteManager,
    alias: &TilePropertyAliasMap,
    rooms_active: &dyn Fn(usize) -> bool,
) -> Switch {
    let props = o.sprite.map(|s| &sm.sprite(s).properties);
    let has_red = props.is_some_and(|p| p.has_str(alias, pt::RED_LIGHT));
    let street = props.is_some_and(|p| p.has_str(alias, pt::STREETLIGHT));
    if let Some(ClassSave::LightSwitch(l)) = o.save.as_deref().map(|s| &s.class) {
        let l: &LightSwitchSave = l;
        return Switch {
            can_be_modified: l.can_be_modified,
            use_battery: l.use_battery,
            has_battery: l.has_battery,
            has_bulb: l.bulb_item.is_some(),
            power: l.power,
            primary: l.primary,
            activated: l.activated,
            street_light: street,
            light_room: l.light_room,
            saved: true,
        };
    }
    // IsoLightSwitch(cell, sq, sprite, roomId): lightRoom when the sprite has no light colour; activated from the room
    let light_room = !has_red;
    let activated = match sq.room {
        Some(r) if light_room => rooms_active(r),
        _ => true,
    };
    Switch {
        can_be_modified: false,
        use_battery: false,
        has_battery: false,
        has_bulb: true,
        power: 0.0,
        primary: [1.0; 3],
        activated,
        street_light: street,
        light_room,
        saved: false,
    }
}

/// `Float.parseFloat(prop) / 255.0F` of a light colour property.
fn channel(p: &PropertyContainer, alias: &TilePropertyAliasMap, name: &str) -> f32 {
    p.get(alias, name)
        .and_then(crate::java::parse_float)
        .unwrap_or(0.0)
        / 255.0
}

/// A light source before its `addLight` conversion (`IsoLightSource`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lamp {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub rgb: [f32; 3],
    pub radius: i32,
    pub active: bool,
}

impl Lamp {
    /// zombie.iso.LightingJNI.checkLights: `IsoLightSource.isInBounds`, then
    /// `addLight(id, x, y, z + 32, min(radius, 20), clamp(r * 2, 0, 1) ..., active)`
    fn add_light(
        &self,
        id: i32,
        (xmin, ymin, xmax, ymax): (i32, i32, i32, i32),
    ) -> Option<GlobalLight> {
        let l = self;
        (l.x >= xmin && l.x < xmax && l.y >= ymin && l.y < ymax).then(|| GlobalLight {
            id,
            x: l.x,
            y: l.y,
            z: l.z + LEVEL_OFFSET,
            radius: l.radius.min(20),
            r: (l.rgb[0] * 2.0).clamp(0.0, 1.0),
            g: (l.rgb[1] * 2.0).clamp(0.0, 1.0),
            b: (l.rgb[2] * 2.0).clamp(0.0, 1.0),
            active: l.active,
        })
    }
}

/// zombie.iso.objects.IsoFireplace.calcLightRadius: `(int) Lerp(1, 8, min(fuel, 60) / 60)`
fn fire_radius(fuel_minutes: i32) -> i32 {
    (1.0f32 + (8.0 - 1.0) * ((fuel_minutes as f32).min(60.0) / 60.0)) as i32
}

/// zombie.iso.IsoGridSquare `getRoom() != null ? true : getRoofHideBuilding() != null`
fn is_building_square(sq: Option<&IsoGridSquare>) -> bool {
    sq.is_some_and(|s| s.room.is_some() || s.roof_hide_building.is_some())
}

/// What `checkLights` builds from the loaded squares. `chunks` are the chunks of the player's window and `window` is
/// `(xmin, ymin, xmax, ymax)` in tiles (`IsoChunkMap.getWorldXMinTiles` ...), `get` finds any loaded square.
pub fn check_lights(
    meta: &IsoMetaGrid,
    sm: &IsoSpriteManager,
    alias: &TilePropertyAliasMap,
    chunks: &[&IsoChunk],
    window: (i32, i32, i32, i32),
    get: &dyn GetSquare,
    power: LightPower,
) -> LightFeed {
    let mut chunks: Vec<&IsoChunk> = chunks.to_vec();
    chunks.sort_by_key(|c| (c.wy, c.wx));
    let (xmin, ymin, xmax, ymax) = window;
    let rooms_active = |r: usize| meta.room(meta.iso_rooms[r].def).lights_active;
    let mut feed = LightFeed::default();
    let mut lamps: Vec<Lamp> = Vec::new();
    // rooms that have a light switch: IsoRoom.hasLightSwitches (a loaded switch of the room, or a MetaObject of type 7)
    let mut with_switch: HashSet<usize> = HashSet::new();
    // the rooms with a switch a generator gives electricity to, asked without grid power
    let mut generated_rooms: Vec<usize> = Vec::new();
    if !power.hydro {
        for c in &chunks {
            for z in c.get_min_level()..=c.get_max_level() {
                for sq in c.get_squares_for_level(z).iter().flatten() {
                    let is = |o: &IsoObject| matches!(o.kind, ObjectKind::IsoLightSwitch);
                    if let Some(r) = sq.room.filter(|_| sq.objects.iter().any(is)) {
                        if power.generated(&chunks, sq) {
                            generated_rooms.push(r);
                        }
                    }
                }
            }
        }
    }
    let mut seen_rooms: Vec<usize> = Vec::new();
    // asked once: nearly every object is turned away by it
    let red = alias.get_id_from_property_name(pt::RED_LIGHT);
    for c in &chunks {
        let mut chunk_rooms: Vec<usize> = Vec::new();
        for x in 0..8 {
            for y in 0..8 {
                for z in c.get_min_level()..=c.get_max_level() {
                    let Some(sq) = c
                        .get_squares_for_level(z)
                        .get((x + y * 8) as usize)
                        .and_then(|s| s.as_deref())
                    else {
                        continue;
                    };
                    for o in &sq.objects {
                        collect_object(
                            o,
                            sq,
                            sm,
                            alias,
                            red,
                            get,
                            power,
                            &chunks,
                            &rooms_active,
                            &mut lamps,
                            &mut with_switch,
                        );
                    }
                    if let Some(r) = sq.room {
                        if !chunk_rooms.contains(&r) {
                            chunk_rooms.push(r);
                            let def = meta.room(meta.iso_rooms[r].def);
                            if def.objects.iter().any(|m| m.r#type == 7) {
                                with_switch.insert(r);
                            }
                        }
                    }
                }
            }
        }
        for r in chunk_rooms {
            if with_switch.contains(&r) && !seen_rooms.contains(&r) {
                seen_rooms.push(r);
                let def = meta.room(meta.iso_rooms[r].def);
                for rect in &def.rects {
                    feed.room_of.push(r);
                    feed.rooms.push(RoomLight {
                        id: 100000 + feed.rooms.len() as i32 + 1,
                        x: rect.x,
                        y: rect.y,
                        z: def.level + LEVEL_OFFSET,
                        width: rect.w,
                        height: rect.h,
                        // checkLights: `roomLight.active = roomLight.room.def.lightsActive`, then without grid power
                        // only a switch with a generator's electricity keeps it
                        active: def.lights_active && (power.hydro || generated_rooms.contains(&r)),
                    });
                }
            }
        }
    }
    // IsoRoomLight.isInBounds: the rectangle widened by 5 touches the window
    let in_bounds = |l: &RoomLight| {
        l.x - 5 < xmax && l.x + l.width + 5 > xmin && l.y - 5 < ymax && l.y + l.height + 5 > ymin
    };
    let keep: Vec<bool> = feed.rooms.iter().map(in_bounds).collect();
    let mut k = keep.iter();
    feed.room_of.retain(|_| *k.next().unwrap_or(&false));
    feed.rooms.retain(in_bounds);
    for (l, id) in lamps.iter().zip(LAMP_ID..) {
        feed.lamps.extend(l.add_light(id, window));
    }
    feed
}

#[allow(clippy::too_many_arguments)]
fn collect_object(
    o: &IsoObject,
    sq: &IsoGridSquare,
    sm: &IsoSpriteManager,
    alias: &TilePropertyAliasMap,
    red: Option<usize>,
    get: &dyn GetSquare,
    power: LightPower,
    chunks: &[&IsoChunk],
    rooms_active: &dyn Fn(usize) -> bool,
    lamps: &mut Vec<Lamp>,
    with_switch: &mut HashSet<usize>,
) {
    let Some(sprite) = o.sprite else { return };
    let props = &sm.sprite(sprite).properties;
    let has_rgb = || {
        red.is_some_and(|red| props.has_id(red))
            && props.has_str(alias, pt::GREEN_LIGHT)
            && props.has_str(alias, pt::BLUE_LIGHT)
    };
    let radius_prop = || {
        props
            .get(alias, pt::LIGHT_RADIUS)
            .and_then(crate::java::parse_int)
            .filter(|r| *r > 0)
    };
    let rgb = |p: &PropertyContainer| {
        [
            channel(p, alias, pt::RED_LIGHT),
            channel(p, alias, pt::GREEN_LIGHT),
            channel(p, alias, pt::BLUE_LIGHT),
        ]
    };
    match &o.kind {
        ObjectKind::IsoLightSwitch => {
            let s = switch_of(o, sq, sm, alias, rooms_active);
            if s.light_room {
                if let Some(r) = sq.room {
                    with_switch.insert(r);
                }
                return;
            }
            // the lamp: CellLoader (radius 10) or IsoLightSwitch.createLightSource (radius 8)
            let radius = radius_prop().unwrap_or(if s.saved { 8 } else { 10 });
            let colour = if s.can_be_modified {
                s.primary
            } else {
                rgb(props)
            };
            // the source starts active (CellLoader) or `activated` (createLightSource), then checkLights moves it
            let mut active = if s.saved { s.activated } else { true };
            // IsoLightSwitch.canSwitchLight
            let electricity_around = if power.hydro {
                // hasElectricityAround with the grid: a building square, or a street light, or a building square next to it
                is_building_square(Some(sq))
                    || s.street_light
                    || (-1..=0).any(|dz| {
                        (-1..=1).any(|dx| {
                            (-1..=1).any(|dy| {
                                (dx, dy, dz) != (0, 0, 0)
                                    && is_building_square(get.get_grid_square(
                                        sq.x + dx,
                                        sq.y + dy,
                                        sq.z + dz,
                                    ))
                            })
                        })
                    })
            } else {
                false
            } || (-1..=0).any(|dz| {
                (0..9).any(|i| {
                    get.get_grid_square(sq.x + i % 3 - 1, sq.y + i / 3 - 1, sq.z + dz)
                        .is_some_and(|q| power.generated(chunks, q))
                })
            });
            let mut has_power = s.has_bulb
                && ((!s.use_battery && electricity_around)
                    || (s.can_be_modified && s.use_battery && s.has_battery && s.power > 0.0));
            if s.street_light && (power.night < 0.5 || !power.hydro) {
                has_power = false;
            }
            if active && !has_power {
                active = false;
            } else if !active && has_power && s.activated {
                active = true;
            }
            lamps.push(Lamp {
                x: sq.x,
                y: sq.y,
                z: sq.z,
                rgb: colour,
                radius,
                active,
            });
        }
        // zombie.iso.objects.IsoFireplace.updateLightSource of one that burns (IsoObject.fireColor, calcLightRadius)
        ObjectKind::IsoFireplace => {
            if let Some(ClassSave::Fireplace {
                fuel_amount_minutes,
                lit: true,
                ..
            }) = o.save.as_ref().map(|v| &v.class)
            {
                lamps.push(Lamp {
                    x: sq.x,
                    y: sq.y,
                    z: sq.z,
                    rgb: [0.51, 0.27, 0.18],
                    radius: fire_radius(*fuel_amount_minutes),
                    active: true,
                });
            }
        }
        // zombie.iso.objects.IsoFire.update: the lamppost of a fire (not of a smoke)
        ObjectKind::IsoFire => {
            if let Some(ClassSave::Fire(f)) = o.save.as_ref().map(|v| &v.class) {
                if let (false, Some(radius)) = (f.smoke, f.light) {
                    lamps.push(Lamp {
                        x: sq.x,
                        y: sq.y,
                        z: sq.z,
                        rgb: [0.61, 0.175, 0.0],
                        radius,
                        active: true,
                    });
                }
            }
        }
        ObjectKind::IsoObject | ObjectKind::IsoThumpable(_) if has_rgb() => {
            // IsoObject.addLightSourceToWorld: not hydro powered; active = checkObjectPowered (PLACEHOLDER below)
            let street = props.has_str(alias, pt::STREETLIGHT);
            let active = if street {
                power.night >= 0.5 && power.hydro
            } else {
                (power.hydro && is_building_square(Some(sq))) || power.generated(chunks, sq)
            };
            lamps.push(Lamp {
                x: sq.x,
                y: sq.y,
                z: sq.z,
                rgb: rgb(props),
                radius: radius_prop().unwrap_or(10),
                active,
            });
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: (i32, i32, i32, i32) = (0, 0, 72, 72);

    fn item(distance: i32) -> LightItem {
        LightItem {
            distance,
            strength: 1.0,
            cone: true,
            dot: 0.96,
        }
    }

    #[test]
    fn a_fire_lights_further_with_more_fuel() {
        assert_eq!([0, 30, 60, 600].map(fire_radius), [1, 4, 8, 8]);
    }

    #[test]
    fn a_torch_keeps_its_place_until_it_goes_out() {
        let at = |d| player_torches(&[item(d), item(d), item(d)], 0, [1.0, 2.0, 0.0], [1.0, 0.0]);
        let three = at(10);
        assert_eq!(three.iter().map(|t| t.id).collect::<Vec<_>>(), [1, 2, 3]);
        assert_eq!(three[0].z, 32.0);
        let mut lights = MovingLights::default();
        lights.check_torches(&three[1..]);
        lights.check_torches(&at(5));
        let now: Vec<_> = lights.torches.iter().map(|t| (t.id, t.dist)).collect();
        assert_eq!(now, [(2, 5.0), (3, 5.0), (1, 5.0)]);
        lights.check_torches(&three[2..]);
        assert_eq!(lights.torches, three[2..]);
    }

    #[test]
    fn a_player_has_four_torches_at_most() {
        let items = [item(1); 6];
        let ids = player_torches(&items, 1, [0.0; 3], [0.0; 2]);
        assert_eq!(ids.iter().map(|t| t.id).collect::<Vec<_>>(), [5, 6, 7, 8]);
    }

    #[test]
    fn a_moving_lamp_joins_the_placed_ones_inside_the_window() {
        let lamp = Lamp {
            x: 71,
            y: 10,
            z: 0,
            rgb: [0.0, 0.25, 1.0],
            radius: 8,
            active: true,
        };
        let far = Lamp { x: 72, ..lamp };
        let placed = lamp.add_light(20, WINDOW).expect("in the window");
        let moving = MovingLights {
            lamps: vec![far, lamp],
            torches: Vec::new(),
        };
        let feed = LightFeed {
            lamps: vec![placed],
            ..LightFeed::default()
        };
        let lamps = feed.with_moving(&moving, WINDOW).lamps;
        assert_eq!(lamps.len(), 2);
        let l = lamps[1];
        assert_eq!((l.id, l.x, l.z, l.r, l.g, l.b), (22, 71, 32, 0.0, 0.5, 1.0));
    }
}

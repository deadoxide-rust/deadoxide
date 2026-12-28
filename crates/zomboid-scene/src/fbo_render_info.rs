//! The static part of FBORenderCell.calculateObjectRenderInfo. Dynamic
//! lighting, cutaway flags, wind deformation, water and moving models are
//! separate original passes; they are not manufactured by this classifier.
use super::*;
use std::sync::Arc;
use zomboid_engine::zombie::core::skinnedmodel::model::item_model_renderer::weapon_has_model;
use zomboid_engine::zombie::iso::chunk_save::ClassSave;
use zomboid_engine::zombie::iso::iso_object::IsoObject;
use zomboid_engine::zombie::iso::objects::object_render_effects::{
    WindEffect, EFFECTS_COUNT, TYPE_COUNT,
};
use zomboid_engine::zombie::iso::sprite::iso_sprite::IsoSprite;
use zomboid_engine::zombie::scripting::script_parser::{parse, Block};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StaticRenderLayer {
    Floor,
    MinusFloor,
    MinusFloorSE,
    TranslucentFloor,
    Translucent,
    TranslucentSE,
    WorldItem,
}
/// The chunks (wx, wy) the last update changed, and those it removed.
pub type ChangedChunks<'a> = (&'a [(i32, i32)], &'a [(i32, i32)]);

/// Where a sprite takes its light from, when its depth kind and layer alone do not say it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SpriteLight {
    /// the shaper of its wall or floor kind, else the `lightInfo` of its square
    #[default]
    Square,
    /// `IsoSprite.forceAmbient` (`IsoObject.prepareToRender`, main sprite only): the ambient light, seen or not
    Ambient,
    /// `IsoFlagType.unlit` (`IsoSprite.renderCurrentAnim`): full bright
    Unlit,
    /// `FloorShaperDiamond` (`diamondFloor` or `water` floors): the quad is the diamond itself, one light at each tip
    Diamond,
    /// attached to a wall: the colours of its owner's north, west or corner wall (`IsoObject.renderAttachedSprites`)
    OnWallN,
    OnWallW,
    OnWallNW,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StaticRenderInfo {
    pub layer: StaticRenderLayer,
    pub alpha: f32,
    pub depth_flags: u8,
    /// Candidate from IsoSprite.getParentSpriteDepthTextureToUse. Caller
    /// must check child own map first, and require a nonempty parent map.
    pub parent_depth: Option<String>,
    /// attached to a W or N wall (`WallShaperWhole`): the parent's map comes before its own (`IsoSprite.renderCurrentAnim_FBORender`);
    /// a corner wall goes through `setupTileDepthWall`, own map first
    pub parent_depth_first: bool,
    /// IsoSprite.startTileDepthShader's z2-z for generic sprite draws.
    pub depth_z_offset: f32,
    /// TileSeamManager.Tiles ordinal bit mask. Only ordinary dry,
    /// resident, non-cutaway main sprites qualify in this static path.
    pub seams: u8,
    /// Original renderJoinedRoofTile draws these neighbour instances
    /// before this main sprite, in E/S/belowE/belowS order.
    pub roof_joins: Vec<usize>,
    /// Index of the owning object in its square's object list, and the sprite's place in the object's sequence
    /// (0 = main sprite, then overlay, then attached): the wall cutaway replaces the draw of a cut wall object.
    pub object: u32,
    pub sprite_index: u8,
    pub light: SpriteLight,
    /// `IsoObject.windRenderEffects`: 1 + the effect's place in the table of the wind effects, 0 without one
    pub wind: u8,
}

/// Whether the main sprite of an object is a west and a north wall (or door frame).
pub(super) fn wall_sides(s: &IsoSprite) -> (bool, bool) {
    (
        s.cut_w || matches!(s.tile_type, IsoObjectType::doorW | IsoObjectType::doorFrW),
        s.cut_n || matches!(s.tile_type, IsoObjectType::doorN | IsoObjectType::doorFrN),
    )
}

/// The light source of `sprite`: the main sprite of its object, or attached to an object with a (west, north) wall sprite.
/// PLACEHOLDER: the `* 1.2` of a snow-covered roof.
pub(super) fn sprite_light(sprite: &IsoSprite, main: bool, on_wall: (bool, bool)) -> SpriteLight {
    let p = &sprite.properties;
    if main && (p.has(IsoFlagType::diamondFloor) || p.has(IsoFlagType::water)) {
        return SpriteLight::Diamond;
    }
    // drawn by renderAttachedSpritesWithNoWallLighting, without the shaper
    if !p.has(IsoFlagType::NoWallLighting) {
        let north = p.has(IsoFlagType::attachedN) || p.has(IsoFlagType::WindowN);
        let west = p.has(IsoFlagType::attachedW) || p.has(IsoFlagType::WindowW);
        match on_wall {
            (true, true) if north => return SpriteLight::OnWallN,
            (true, true) if west => return SpriteLight::OnWallW,
            (true, true) => return SpriteLight::OnWallNW,
            (true, false) => return SpriteLight::OnWallW,
            (false, true) => return SpriteLight::OnWallN,
            _ => {}
        }
    }
    if p.has(IsoFlagType::unlit) {
        SpriteLight::Unlit
    } else if main && sprite.force_ambient {
        SpriteLight::Ambient
    } else {
        SpriteLight::Square
    }
}

/// TileGeometryFile.Tileset.initSpriteProperties, indexed by actual sprite name.
#[derive(Default)]
pub struct StaticRenderFlags {
    flags: HashMap<String, u8>,
    roofs: HashMap<String, RoofJoin>,
    /// Core.getOptionDoWindSpriteEffects; the caches are cleared by whoever changes it
    pub wind: bool,
    /// IsoObject.objectRenderEffects by square and index: `StaticRenderInfo::wind` of a hit tree or door. Whoever changes
    /// it calls `StaticRenderInfoCache::forget` for the chunk.
    pub effects: HashMap<(i32, i32, i32, usize), u8>,
}
#[derive(Default)]
struct RoofJoin {
    master: Option<String>,
    joins: [Vec<String>; 4],
}
impl StaticRenderFlags {
    pub fn load(root: &Path) -> Result<Self, String> {
        let path = root.join("media/tileGeometry.txt");
        let bytes = vfs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let source = std::str::from_utf8(&bytes).map_err(|e| e.to_string())?;
        let mut result = Self::parse(source)?;
        let seam_path = root.join("media/seams.txt");
        let seam_bytes =
            vfs::read(&seam_path).map_err(|e| format!("{}: {e}", seam_path.display()))?;
        result.roofs =
            Self::parse_roofs(std::str::from_utf8(&seam_bytes).map_err(|e| e.to_string())?)?;
        Ok(result)
    }
    pub fn get(&self, name: &str) -> u8 {
        self.flags.get(name).copied().unwrap_or(0)
    }
    fn parse(source: &str) -> Result<Self, String> {
        // Original files contain block comments before tile definitions.
        // Strip them in a single pass instead of repeatedly shifting a large
        // character vector. The existing ScriptParser handles the grammar.
        let mut clean = String::with_capacity(source.len());
        let mut tail = source;
        while let Some((before, comment)) = tail.split_once("/*") {
            clean.push_str(before);
            tail = comment
                .split_once("*/")
                .ok_or("unclosed tile geometry comment")?
                .1;
        }
        clean.push_str(tail);
        let parsed = parse(&clean);
        let root = parsed
            .children
            .first()
            .filter(|b| b.r#type == "tileGeometry")
            .ok_or("missing tileGeometry block")?;
        fn value<'a>(b: &'a Block, key: &str) -> Option<&'a str> {
            b.get_value(key).map(|v| v.get_value().trim())
        }
        if !matches!(value(root, "VERSION"), Some("1" | "2")) {
            return Err("unsupported tileGeometry VERSION".into());
        }
        let mut flags = HashMap::new();
        for set in root.children.iter().filter(|b| b.r#type == "tileset") {
            let name = value(set, "name").ok_or("missing tileset name")?;
            for tile in set.children.iter().filter(|b| b.r#type == "tile") {
                let Some(props) = tile.children.iter().find(|b| b.r#type == "properties") else {
                    continue;
                };
                let mut bits = 0;
                for (key, bit) in [
                    ("UseObjectDepthTexture", 1),
                    ("Translucent", 2),
                    ("OpaquePixelsOnly", 4),
                ] {
                    if value(props, key).is_some_and(|s| s.eq_ignore_ascii_case("true")) {
                        bits |= bit;
                    }
                }
                if bits == 0 {
                    continue;
                }
                let (x, y) = value(tile, "xy")
                    .and_then(|s| s.split_once('x'))
                    .ok_or("missing tile xy")?;
                let x: i32 = x.parse().map_err(|_| "invalid tile column")?;
                let y: i32 = y.parse().map_err(|_| "invalid tile row")?;
                let i = y
                    .checked_mul(8)
                    .and_then(|v| v.checked_add(x))
                    .ok_or("tile xy overflow")?;
                *flags.entry(format!("{name}_{i}")).or_default() |= bits;
            }
        }
        Ok(Self {
            wind: false,
            effects: HashMap::new(),
            flags,
            roofs: HashMap::new(),
        })
    }
    fn parse_roofs(source: &str) -> Result<HashMap<String, RoofJoin>, String> {
        let mut clean = String::with_capacity(source.len());
        let mut tail = source;
        while let Some((before, comment)) = tail.split_once("/*") {
            clean.push_str(before);
            tail = comment
                .split_once("*/")
                .ok_or("unclosed roof seam comment")?
                .1;
        }
        clean.push_str(tail);
        let parsed = parse(&clean);
        let root = parsed
            .children
            .first()
            .filter(|b| b.r#type == "seams")
            .ok_or("missing seams block")?;
        if root.get_value("VERSION").map(|v| v.get_value().trim()) != Some("1") {
            return Err("unsupported seams VERSION".into());
        }
        let mut result = HashMap::new();
        for set in root.children.iter().filter(|b| b.r#type == "tileset") {
            let name = set
                .get_value("name")
                .ok_or("missing seam tileset name")?
                .get_value()
                .trim();
            for tile in set.children.iter().filter(|b| b.r#type == "tile") {
                let (x, y) = tile
                    .get_value("xy")
                    .and_then(|v| v.get_value().trim().split_once('x'))
                    .ok_or("invalid seam tile xy")?;
                let x: i32 = x.parse().map_err(|_| "invalid seam tile column")?;
                let y: i32 = y.parse().map_err(|_| "invalid seam tile row")?;
                let index = y
                    .checked_mul(8)
                    .and_then(|v| v.checked_add(x))
                    .ok_or("seam tile xy overflow")?;
                let mut data = RoofJoin::default();
                for child in &tile.children {
                    if let Some(i) = ["east", "south", "belowEast", "belowSouth"]
                        .iter()
                        .position(|&n| n == child.r#type)
                    {
                        data.joins[i] = child
                            .values
                            .iter()
                            .map(|v| v.get_key().trim())
                            .filter(|v| !v.is_empty())
                            .map(str::to_owned)
                            .collect();
                    } else if child.r#type == "properties" {
                        data.master = child
                            .get_value("master")
                            .map(|v| v.get_value().trim().to_owned());
                    }
                }
                result.insert(format!("{name}_{index}"), data);
            }
        }
        Ok(result)
    }
    fn roof<'a>(&'a self, name: &'a str) -> Option<(&'a str, &'a RoofJoin)> {
        let data = self.roofs.get(name)?;
        if let Some(master) = data.master.as_deref() {
            Some((master, self.roofs.get(master)?))
        } else {
            Some((name, data))
        }
    }
}

fn dry_seam_mask(
    state: &SceneState,
    square: &IsoGridSquare,
    index: usize,
    layer: StaticRenderLayer,
) -> u8 {
    use IsoFlagType as F;
    let south_edge = square.y.rem_euclid(8) == 7;
    let east_edge = square.x.rem_euclid(8) == 7;
    if !south_edge && !east_edge {
        return 0;
    }
    if !matches!(
        layer,
        StaticRenderLayer::Floor | StaticRenderLayer::MinusFloor
    ) {
        return 0;
    }
    let Some(object) = square.objects.get(index) else {
        return 0;
    };
    let Some(sprite) = object.sprite.map(|s| state.world.sprites.sprite(s)) else {
        return 0;
    };
    let props = &sprite.properties;
    let south = if south_edge {
        state.get_grid_square(square.x, square.y + 1, square.z)
    } else {
        None
    };
    let east = if east_edge {
        state.get_grid_square(square.x + 1, square.y, square.z)
    } else {
        None
    };
    let mut mask = 0;
    if layer == StaticRenderLayer::Floor
        && square.get_floor(&state.world.sprites) == Some(index)
        && !square.has(F::water)
    {
        let dry_floor =
            |s: &IsoGridSquare| !s.has(F::water) && s.get_floor(&state.world.sprites).is_some();
        let variant = if props.has(F::FloorHeightTwoThirds) {
            6
        } else if props.has(F::FloorHeightOneThird) {
            4
        } else {
            0
        };
        if south.is_some_and(dry_floor) {
            mask |= 1 << variant;
        }
        if east.is_some_and(dry_floor) {
            mask |= 1 << (variant + 1);
        }
    } else if layer == StaticRenderLayer::MinusFloor
        && !props.has(F::HoppableN)
        && !props.has(F::HoppableW)
        && sprite.tileset_name.as_deref() != Some("walls_logs")
        && !(sprite.tileset_name.as_deref() == Some("carpentry_02")
            && (80..=82).contains(&sprite.tile_sheet_index))
    {
        // Plain W/N wall shapers only; NW uses two distinct original
        // half-wall draw calls (not a single ordinary sprite).
        let adjacent_wall = |s: &IsoGridSquare, north: bool| {
            s.has(if north { F::WallN } else { F::WallW })
                || s.has(F::WallNW)
                || s.has(if north { F::DoorWallN } else { F::DoorWallW })
                || s.objects
                    .iter()
                    .any(|o| matches!(o.kind,ObjectKind::IsoWindowFrame{north:n} if n==north))
        };
        if !props.has(F::WallNW) {
            if (props.has(F::WallW) || props.has(F::WindowW))
                && south.is_some_and(|s| adjacent_wall(s, false))
            {
                mask |= 1 << 2;
            }
            if (props.has(F::WallN) || props.has(F::WindowN))
                && east.is_some_and(|s| adjacent_wall(s, true))
            {
                mask |= 1 << 3;
            }
        }
    }
    mask
}

fn classify(
    world: &IsoWorld,
    object: &IsoObject,
    flags: &StaticRenderFlags,
) -> (StaticRenderLayer, f32) {
    use IsoFlagType as F;
    use StaticRenderLayer::*;
    let sprite = object.sprite.map(|s| world.sprites.sprite(s));
    let has = |f| sprite.is_some_and(|s| s.properties.has(f));
    let se = match &object.kind {
        ObjectKind::IsoBarricade(b) => matches!(b.direction, IsoDirections::S | IsoDirections::E),
        ObjectKind::IsoCurtain(_) => sprite.is_some_and(|s| {
            matches!(
                s.tile_type,
                IsoObjectType::curtainS | IsoObjectType::curtainE
            )
        }),
        _ => has(F::attachedS) || has(F::attachedE),
    };
    if matches!(object.kind, ObjectKind::IsoWorldInventoryObject) {
        return (WorldItem, 1.0);
    }
    // zombie.iso.objects.IsoCarBatteryCharger.render: only its items are drawn
    if matches!(object.kind, ObjectKind::IsoCarBatteryCharger) {
        return (WorldItem, 0.0);
    }
    // zombie.iso.objects.IsoTrap.render: a device with a model is drawn as its item, not as its placed sprite
    if let Some(ClassSave::Trap(t)) = object.save.as_ref().map(|s| &s.class) {
        let shown_as_item = t.item.as_ref().is_some_and(|item| {
            let script = world.scripts.item(&item.full_type);
            script.is_some_and(|script| weapon_has_model(&world.scripts, item, script))
        });
        if shown_as_item {
            return (WorldItem, 0.0);
        }
    }
    if has(F::transparentFloor) {
        return (TranslucentFloor, 1.0);
    }
    if object_in_floor_pass(world, object)
        && sprite.is_none_or(|s| {
            s.properties
                .get_sloped_surface_direction(&world.alias)
                .is_none()
        })
    {
        return (Floor, 1.0);
    }
    // calculateObjectTargetAlpha: open ordinary doors are translucent.
    let open_door = matches!(&object.kind,ObjectKind::IsoDoor(d) if d.open)
        && !sprite.is_some_and(|s| s.properties.has_str(&world.alias, "GarageDoor"));
    let alpha = if open_door { 0.6 } else { 1.0 };
    let window_or_trans_door = matches!(object.kind, ObjectKind::IsoWindow(_))
        || matches!(object.kind, ObjectKind::IsoDoor(_))
            && sprite.is_some_and(|s| s.properties.has_str(&world.alias, "doorTrans"));
    let tile_translucent =
        sprite.is_some_and(|s| s.name.as_deref().is_some_and(|n| flags.get(n) & 2 != 0));
    let vegetation = sprite.is_some_and(|s| s.is_bush || s.can_be_removed || s.attached_floor);
    // MinusFloorSE is considered before Translucent, but it excludes
    // windows, translucent doors, and vegetation. A geometry translucent
    // flag alone does not skip the MinusFloorSE predicate.
    let layer =
        if se && !window_or_trans_door && !vegetation && !object_in_floor_pass(world, object) {
            if tile_translucent || open_door {
                TranslucentSE
            } else {
                MinusFloorSE
            }
        } else if window_or_trans_door
            || tile_translucent
            || open_door
            || matches!(object.kind, ObjectKind::IsoTree(_))
        {
            Translucent
        } else {
            MinusFloor
        };
    (layer, alpha)
}

/// zombie.iso.IsoObject.checkMoveWithWind and what FBORenderCell.isObjectRenderLayer_MinusFloor / _Translucent make of its
/// effect: a plant that moves is drawn every frame, not into its chunk's texture. The original hands the 15 effects of a type
/// out in the order the objects enter the world (`getNextWindEffect`); here the place of the object picks one, so that it
/// keeps it when its chunk is classified again.
fn wind_effect(
    state: &SceneState,
    (x, y, z): (i32, i32, i32),
    index: usize,
    object: &IsoObject,
    layer: StaticRenderLayer,
    flags: &StaticRenderFlags,
) -> (StaticRenderLayer, u8) {
    // getObjectRenderEffectsToApply: the object's own effect comes before the wind's
    if let Some(slot) = flags.effects.get(&(x, y, z, index)) {
        if matches!(
            layer,
            StaticRenderLayer::MinusFloor | StaticRenderLayer::Translucent
        ) {
            return (StaticRenderLayer::Translucent, *slot);
        }
    }
    let sprite = object.sprite.map(|s| state.world.sprites.sprite(s));
    let Some(sprite) = sprite.filter(|s| flags.wind && s.move_with_wind) else {
        return (layer, 0);
    };
    if !matches!(
        layer,
        StaticRenderLayer::MinusFloor | StaticRenderLayer::Translucent
    ) || !(1..=TYPE_COUNT as i32).contains(&sprite.wind_type)
    {
        return (layer, 0);
    }
    // a plant against the wall of a building stands still
    let sheltered = |dx: i32, dy: i32, side: (i32, i32), north: bool| {
        state.get_grid_square(x + dx, y + dy, z).is_some()
            && state
                .get_grid_square(x + side.0, y + side.1, z)
                .is_some_and(|q| {
                    !q.has(IsoFlagType::exterior)
                        && q.get_wall(&state.world.sprites, north).is_some()
                })
    };
    if sheltered(-1, 0, (-1, 1), true) || sheltered(0, -1, (1, -1), false) {
        return (layer, 0);
    }
    let tree = matches!(object.kind, ObjectKind::IsoTree(_)) || sprite.is_bush;
    let at = x.wrapping_mul(7).wrapping_add(y.wrapping_mul(13));
    let effect = WindEffect {
        tree,
        id: sprite.wind_type as usize - 1,
        index: at
            .wrapping_add(index as i32)
            .rem_euclid(EFFECTS_COUNT as i32) as usize,
    };
    (StaticRenderLayer::Translucent, 1 + effect.slot() as u8)
}

impl Scene {
    pub fn fbo_object_info(
        &self,
        square: (i32, i32, i32),
        index: usize,
        flags: &StaticRenderFlags,
    ) -> Option<StaticRenderInfo> {
        let state = self.state.as_ref()?;
        let object = state
            .get_grid_square(square.0, square.1, square.2)?
            .objects
            .get(index)?;
        let (layer, alpha) = classify(&state.world, object, flags);
        let (layer, wind) = wind_effect(state, square, index, object, layer, flags);
        let depth_flags = object
            .sprite
            .and_then(|s| state.world.sprites.sprite(s).name.as_deref())
            .map_or(0, |n| flags.get(n));
        Some(StaticRenderInfo {
            layer,
            alpha,
            depth_flags,
            parent_depth: None,
            parent_depth_first: false,
            depth_z_offset: 0.,
            seams: 0,
            roof_joins: Vec::new(),
            object: index as u32,
            sprite_index: 0,
            light: object.sprite.map_or(SpriteLight::Square, |s| {
                sprite_light(state.world.sprites.sprite(s), true, (false, false))
            }),
            wind,
        })
    }

    /// Recover owner classification in the exact same square/object/sprite
    /// order as rebuild and present_chunk. Room filtering keeps whole squares.
    pub fn fbo_render_info(
        &self,
        flags: &StaticRenderFlags,
    ) -> Result<Vec<StaticRenderInfo>, String> {
        let state = self
            .state
            .as_ref()
            .ok_or("FBO classification requires resident scene")?;
        if self.meta.len() != self.instances.len() {
            return Err("FBO metadata misalignment".into());
        }
        let mut out = Vec::with_capacity(self.instances.len());
        let mut mains = HashMap::new();
        let mut links = Vec::new();
        let mut start = 0;
        while start < self.meta.len() {
            let (x, y, z, _) = self.meta[start];
            let end = start + self.meta[start..].partition_point(|m| (m.0, m.1, m.2) == (x, y, z));
            let square = state
                .get_grid_square(x, y, z)
                .ok_or("FBO square not resident")?;
            let info = self.classify_fbo_square(state, square, flags);
            if info.sprites.len() != end - start {
                return Err(format!("FBO sprite ownership differs at {x},{y},{z}"));
            }
            append_square((x, y, z), &info, &mut out, &mut mains, &mut links);
            start = end;
        }
        resolve_roof_links(&mut out, &mains, &links);
        Ok(out)
    }

    /// Cache metadata only within this scene and immutable geometry flags.
    /// Never cache global instance indices: publication may move them.
    pub fn fbo_render_info_cached(
        &self,
        flags: &StaticRenderFlags,
        cache: &mut StaticRenderInfoCache,
    ) -> Result<Vec<StaticRenderInfo>, String> {
        let chunks = self.fbo_chunks_cached(flags, cache)?;
        let mut ordered: Vec<_> = chunks
            .iter()
            .flat_map(|chunk| chunk.sprites.iter())
            .collect();
        ordered.sort_unstable_by_key(|s| s.identity.painter_order());
        if ordered.len() != self.instances.len() {
            return Err("FBO metadata misalignment".into());
        }
        let indices: HashMap<_, _> = ordered
            .iter()
            .enumerate()
            .map(|(i, s)| (s.identity, i))
            .collect();
        Ok(ordered
            .into_iter()
            .map(|sprite| {
                let mut info = sprite.info.clone();
                info.roof_joins.extend(
                    sprite
                        .roof_joins
                        .iter()
                        .filter_map(|id| indices.get(id).copied()),
                );
                info
            })
            .collect())
    }

    /// Chunk-local data in painter order. A stream publication reads only
    /// changed chunk presentations; unchanged chunks retain the same Arc.
    /// Roof identities refer to rendered ordinals in the target square, so
    /// moving unrelated global offsets cannot invalidate the links.
    pub fn fbo_chunks_cached(
        &self,
        flags: &StaticRenderFlags,
        cache: &mut StaticRenderInfoCache,
    ) -> Result<Vec<Arc<FboRenderChunk>>, String> {
        self.update_fbo_chunks(flags, cache, usize::MAX)?;
        Ok(cache.chunks.values().cloned().collect())
    }

    /// Classifies one stale chunk ahead of `fbo_chunks_cached`, which then finds it done and still reports it changed:
    /// a publication's work can so be spread over several frames. False: no chunk is stale.
    pub fn warm_fbo_chunk(
        &self,
        flags: &StaticRenderFlags,
        cache: &mut StaticRenderInfoCache,
    ) -> Result<bool, String> {
        if self.presentation_bands.flat_levels.is_none() {
            return Ok(false);
        }
        self.update_fbo_chunks(flags, cache, 1)
    }

    /// Classifies up to `limit` stale chunks; true when more may be stale.
    fn update_fbo_chunks(
        &self,
        flags: &StaticRenderFlags,
        cache: &mut StaticRenderInfoCache,
        limit: usize,
    ) -> Result<bool, String> {
        let state = self
            .state
            .as_ref()
            .ok_or("FBO classification requires resident scene")?;
        if self.meta.len() != self.instances.len() || self.depth_kind.len() != self.instances.len()
        {
            return Err("FBO metadata misalignment".into());
        }
        let mut removed: Vec<_> = cache
            .chunks
            .keys()
            .filter(|&&key| !state.chunk_index.contains_key(&key))
            .copied()
            .collect();
        removed.sort_unstable();
        let mut changed: Vec<_> = state
            .chunk_index
            .keys()
            .filter(|&&(wx, wy)| {
                let revision = self.fbo_chunk_revision(wx, wy);
                revision == 0
                    || cache
                        .chunks
                        .get(&(wx, wy))
                        .is_none_or(|chunk| chunk.revision != revision)
            })
            .copied()
            .collect();
        changed.sort_unstable();
        if limit != usize::MAX {
            // a chunk without a revision is always stale: once per publication is enough
            changed.retain(|&(wx, wy)| {
                self.fbo_chunk_revision(wx, wy) != 0 || !cache.warmed.contains(&(wx, wy))
            });
        }
        let more = changed.len() > limit;
        changed.truncate(limit);
        // Fixed-region scenes and room filters publish only the flat stream.
        // Group it once, only when at least one of these chunks is stale.
        let mut fallback = HashMap::<(i32, i32), Vec<RenderEntry>>::new();
        let flat = self.presentation_bands.flat_levels.is_none();
        let needs_flat: HashSet<_> = changed
            .iter()
            .filter(|&&key| flat || !self.presentations.contains_key(&key))
            .copied()
            .collect();
        if !needs_flat.is_empty() {
            for (i, &meta) in self.meta.iter().enumerate() {
                let key = (meta.0.div_euclid(8), meta.1.div_euclid(8));
                if needs_flat.contains(&key) {
                    fallback.entry(key).or_default().push((
                        self.instances[i],
                        meta,
                        self.depth_kind[i],
                    ));
                }
            }
        }
        let mut replacements = Vec::with_capacity(changed.len());
        for &key in &changed {
            let mut sprites = Vec::new();
            let mut square_count = 0;
            if needs_flat.contains(&key) {
                let entries = fallback.remove(&key).unwrap_or_default();
                let mut start = 0;
                while start < entries.len() {
                    let (_, (x, y, z, _), _) = entries[start];
                    let end = start
                        + entries[start..]
                            .partition_point(|(_, m, _)| (m.0, m.1, m.2) == (x, y, z));
                    self.append_fbo_chunk_square(
                        state,
                        flags,
                        (x, y, z),
                        entries[start..end].iter().copied(),
                        &mut sprites,
                    )?;
                    square_count += 1;
                    start = end;
                }
            } else if let Some(part) = self.presentations.get(&key) {
                for (&z, sprites_of_level) in &part.levels {
                    for entries in
                        sprites_of_level.chunk_by(|a, b| (a.1 .0, a.1 .1) == (b.1 .0, b.1 .1))
                    {
                        let (x, y, ..) = entries[0].1;
                        self.append_fbo_chunk_square(
                            state,
                            flags,
                            (x, y, z),
                            entries.iter().map(|&(i, m, _, k)| (i, m, k)),
                            &mut sprites,
                        )?;
                        square_count += 1;
                    }
                }
            }
            let mut placements = HashSet::new();
            let depth_usage = sprites
                .iter()
                .filter_map(|sprite| {
                    let i = &sprite.instance;
                    let placement = (
                        i.layer.round() as u32,
                        (i.uv[0] * self.atlas.width as f32).round() as u32,
                        (i.uv[1] * self.atlas.height as f32).round() as u32,
                    );
                    placements.insert(placement).then_some(FboDepthUsage {
                        placement,
                        identity: sprite.identity,
                        kind: sprite.depth_kind,
                    })
                })
                .collect::<Vec<_>>();
            replacements.push((
                key,
                Arc::new(FboRenderChunk {
                    key,
                    revision: self.fbo_chunk_revision(key.0, key.1),
                    sprites: sprites.into(),
                    depth_usage: depth_usage.into(),
                    square_count,
                }),
            ));
        }
        // Publish only after every newly classified square validated.
        if limit != usize::MAX {
            cache.warmed.extend(changed);
            cache.chunks.extend(replacements);
            return Ok(more);
        }
        for key in &removed {
            cache.chunks.remove(key);
        }
        cache.last_misses = replacements.iter().map(|(_, c)| c.square_count).sum();
        for (key, chunk) in replacements {
            cache.chunks.insert(key, chunk);
        }
        cache.last_hits =
            cache.chunks.values().map(|c| c.square_count).sum::<usize>() - cache.last_misses;
        let mut warmed = std::mem::take(&mut cache.warmed);
        warmed.retain(|key| cache.chunks.contains_key(key));
        warmed.extend(changed);
        cache.last_changed = warmed.into_iter().collect();
        cache.last_removed = removed;
        Ok(false)
    }

    fn append_fbo_chunk_square(
        &self,
        state: &SceneState,
        flags: &StaticRenderFlags,
        coords: (i32, i32, i32),
        entries: impl Iterator<Item = RenderEntry>,
        out: &mut Vec<FboRenderSprite>,
    ) -> Result<(), String> {
        let (x, y, z) = coords;
        let square = state
            .get_grid_square(x, y, z)
            .ok_or("FBO square not resident")?;
        let info = self.classify_fbo_square(state, square, flags);
        let expected = info.sprites.len();
        let base = out.len();
        let mut entries = entries;
        for (ordinal, info) in info.sprites.into_iter().enumerate() {
            let (instance, square, depth_kind) = entries
                .next()
                .ok_or_else(|| format!("FBO sprite ownership differs at {x},{y},{z}"))?;
            out.push(FboRenderSprite {
                instance,
                square,
                depth_kind,
                info,
                identity: FboSpriteIdentity {
                    square: coords,
                    ordinal,
                },
                roof_joins: Vec::new(),
            });
        }
        if entries.next().is_some() {
            return Err(format!("FBO sprite ownership differs at {x},{y},{z}"));
        }
        for (index, owner) in info.links {
            debug_assert!(index < expected);
            let (tx, ty, tz, _) = owner;
            if let Some(range) = self.roof_owner_ordinals(state, flags, owner) {
                out[base + index]
                    .roof_joins
                    .extend(range.map(|ordinal| FboSpriteIdentity {
                        square: (tx, ty, tz),
                        ordinal,
                    }));
            }
        }
        Ok(())
    }

    // Same atlas-visible object span as classify_fbo_square's mains; no
    // recursive classification of the linked roof or its own neighbours.
    fn roof_owner_ordinals(
        &self,
        state: &SceneState,
        flags: &StaticRenderFlags,
        (x, y, z, owner): RoofOwner,
    ) -> Option<std::ops::Range<usize>> {
        let square = state.get_grid_square(x, y, z)?;
        let mut start = 0;
        for (index, object) in square.objects.iter().enumerate() {
            let overlay = overlay_sprite(object);
            let count = object
                .sprite
                .iter()
                .chain(overlay.iter())
                .chain(object.attached_anim_sprite.iter().flatten())
                .filter(|&&spr| {
                    state
                        .world
                        .sprites
                        .sprite(spr)
                        .name
                        .as_ref()
                        .is_some_and(|n| self.atlas.sprites.contains_key(n))
                })
                .count();
            if index == owner {
                let name = state.world.sprites.sprite(object.sprite?).name.as_deref()?;
                return (self.atlas.sprites.contains_key(name) && flags.roof(name).is_some())
                    .then_some(start..start + count);
            }
            start += count;
        }
        None
    }

    fn classify_fbo_square(
        &self,
        state: &SceneState,
        square: &IsoGridSquare,
        flags: &StaticRenderFlags,
    ) -> SquareInfo {
        let (x, y, z) = (square.x, square.y, square.z);
        let mut out = Vec::new();
        let mut mains = Vec::new();
        let mut joins = Vec::new();
        for (object_index, object) in square.objects.iter().enumerate() {
            let (layer, alpha) = classify(&state.world, object, flags);
            let (layer, wind) = wind_effect(state, (x, y, z), object_index, object, layer, flags);
            let overlay = overlay_sprite(object);
            let attached_start =
                usize::from(object.sprite.is_some()) + usize::from(overlay.is_some());
            let owner_sprite = object.sprite.map(|s| state.world.sprites.sprite(s));
            let owner_wall = owner_sprite.map_or((false, false), wall_sides);
            let mut roof_main = None;
            for (sprite_index, spr) in object
                .sprite
                .iter()
                .chain(overlay.iter())
                .chain(object.attached_anim_sprite.iter().flatten())
                .enumerate()
            {
                let sprite = state.world.sprites.sprite(*spr);
                let Some(name) = sprite.name.as_deref() else {
                    continue;
                };
                if self.atlas.sprites.contains_key(name) {
                    let depth_flags = flags.get(name);
                    // setupTileDepth tests floor before parent lookup;
                    // setupTileDepthWall permits the same parent lookup
                    // for wall-attached sprites. Trees/items skip it.
                    let props = &sprite.properties;
                    let wall_overlay = props.has(IsoFlagType::WallOverlay)
                        && (props.has(IsoFlagType::attachedN) || props.has(IsoFlagType::attachedW));
                    let floor = props.has(IsoFlagType::solidfloor)
                        || props.has(IsoFlagType::FloorOverlay)
                        || sprite_in_floor_pass(sprite);
                    // What is attached to a wall goes through its WallShaper: setupTileDepthWall has no floor test.
                    let main = sprite_index == 0 && object.sprite == Some(*spr);
                    let light = sprite_light(
                        sprite,
                        main,
                        if sprite_index >= attached_start {
                            owner_wall
                        } else {
                            (false, false)
                        },
                    );
                    let whole = matches!(
                        light,
                        SpriteLight::OnWallN | SpriteLight::OnWallW | SpriteLight::OnWallNW
                    );
                    let parent_depth = if (depth_flags & 1 != 0 || wall_overlay)
                        && (!floor || whole)
                        && !matches!(
                            object.kind,
                            ObjectKind::IsoTree(_) | ObjectKind::IsoWorldInventoryObject
                        ) {
                        object
                            .sprite
                            .filter(|s| s != spr)
                            .and_then(|s| state.world.sprites.sprite(s).name.clone())
                    } else {
                        None
                    };
                    let seams = if main {
                        dry_seam_mask(state, square, object_index, layer)
                    } else {
                        0
                    };
                    if main && flags.roof(name).is_some() {
                        roof_main = Some(out.len());
                        if layer == StaticRenderLayer::MinusFloor {
                            joins.push((out.len(), name));
                        }
                    }
                    // Generic renderCurrentAnim path subtracts z2-z
                    // from both depth bounds. Whole/NW wall shapers do not.
                    let depth_z_offset = if whole || owner_wall == (true, true) {
                        0.
                    } else {
                        object.render_y_offset / 96.
                    };
                    out.push(StaticRenderInfo {
                        layer,
                        alpha,
                        depth_flags,
                        parent_depth,
                        parent_depth_first: whole && owner_wall != (true, true),
                        depth_z_offset,
                        seams,
                        roof_joins: Vec::new(),
                        object: object_index as u32,
                        sprite_index: sprite_index as u8,
                        light,
                        wind,
                    });
                }
            }
            if let Some(main) = roof_main {
                mains.push((object_index, main..out.len()));
            }
        }
        let mut links = Vec::new();
        for (index, name) in joins {
            let Some((_, roof)) = flags.roof(name) else {
                continue;
            };
            for (dir, (dx, dy, dz)) in [(1, 0, 0), (0, 1, 0), (1, 0, -1), (0, 1, -1)]
                .into_iter()
                .enumerate()
            {
                if roof.joins[dir].is_empty()
                    || dir == 0 && x.rem_euclid(8) != 7
                    || dir == 1 && y.rem_euclid(8) != 7
                {
                    continue;
                }
                let Some(neighbor) = state.get_grid_square(x + dx, y + dy, z + dz) else {
                    continue;
                };
                for (oi, obj) in neighbor.objects.iter().enumerate() {
                    let Some(rhs) = obj
                        .sprite
                        .and_then(|s| state.world.sprites.sprite(s).name.as_deref())
                    else {
                        continue;
                    };
                    let Some((master, _)) = flags.roof(rhs) else {
                        continue;
                    };
                    if !roof.joins[dir].iter().any(|n| n == master) {
                        continue;
                    }
                    let (_, alpha) = classify(&state.world, obj, flags);
                    if alpha < 1.0 {
                        continue;
                    }
                    links.push((index, (x + dx, y + dy, z + dz, oi)));
                    break;
                }
            }
        }
        SquareInfo {
            sprites: out,
            mains,
            links,
        }
    }
}

type RoofOwner = (i32, i32, i32, usize);
type RenderEntry = (Instance, (i32, i32, i32, i32), SpriteDepthKind);

/// Stable until this square's rendered sprite sequence changes. Consumers
/// ignore links to absent identities (e.g. room-filtered target squares).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FboSpriteIdentity {
    pub square: (i32, i32, i32),
    pub ordinal: usize,
}
impl FboSpriteIdentity {
    pub fn painter_order(self) -> (i32, i32, i32, usize) {
        (self.square.2, self.square.1, self.square.0, self.ordinal)
    }
}
pub struct FboRenderSprite {
    pub instance: Instance,
    pub square: (i32, i32, i32, i32),
    pub depth_kind: SpriteDepthKind,
    /// Legacy roof_joins is empty; use the stable identities below.
    pub info: StaticRenderInfo,
    pub identity: FboSpriteIdentity,
    pub roof_joins: Vec<FboSpriteIdentity>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FboDepthUsage {
    pub placement: (u32, u32, u32),
    pub identity: FboSpriteIdentity,
    pub kind: SpriteDepthKind,
}
pub struct FboRenderChunk {
    pub key: (i32, i32),
    pub revision: u64,
    pub sprites: Arc<[FboRenderSprite]>,
    /// First occurrence of each atlas placement in this chunk.
    pub depth_usage: Arc<[FboDepthUsage]>,
    square_count: usize,
}
struct SquareInfo {
    sprites: Vec<StaticRenderInfo>,
    mains: Vec<(usize, std::ops::Range<usize>)>,
    links: Vec<(usize, RoofOwner)>,
}
/// Static owner/attachment/seam decisions, with roof links in world
/// coordinates. The caller must reset when changing Scene or geometry flags.
#[derive(Default)]
pub struct StaticRenderInfoCache {
    chunks: BTreeMap<(i32, i32), Arc<FboRenderChunk>>,
    last_hits: usize,
    last_misses: usize,
    last_changed: Vec<(i32, i32)>,
    /// chunks `warm_fbo_chunk` classified, not reported by `last_changed_chunks` yet
    warmed: std::collections::BTreeSet<(i32, i32)>,
    last_removed: Vec<(i32, i32)>,
}
impl StaticRenderInfoCache {
    pub fn last_counts(&self) -> (usize, usize) {
        (self.last_hits, self.last_misses)
    }
    pub fn last_changed_chunks(&self) -> ChangedChunks<'_> {
        (&self.last_changed, &self.last_removed)
    }
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    /// The chunk is classified again at the next look.
    pub fn forget(&mut self, chunk: (i32, i32)) {
        self.chunks.remove(&chunk);
    }
}
fn append_square(
    (x, y, z): (i32, i32, i32),
    info: &SquareInfo,
    out: &mut Vec<StaticRenderInfo>,
    mains: &mut HashMap<RoofOwner, std::ops::Range<usize>>,
    links: &mut Vec<(usize, RoofOwner)>,
) {
    let base = out.len();
    out.extend_from_slice(&info.sprites);
    for (oi, range) in &info.mains {
        mains.insert((x, y, z, *oi), (base + range.start)..(base + range.end));
    }
    links.extend(
        info.links
            .iter()
            .map(|(index, owner)| (base + index, *owner)),
    );
}
fn resolve_roof_links(
    out: &mut [StaticRenderInfo],
    mains: &HashMap<RoofOwner, std::ops::Range<usize>>,
    links: &[(usize, RoofOwner)],
) {
    for (index, owner) in links {
        if let Some(range) = mains.get(owner) {
            out[*index].roof_joins.extend(range.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn geometry_flags_use_tile_coordinates_and_original_bits() {
        let f = StaticRenderFlags::parse(
            r#"tileGeometry {
          VERSION = 2,
          tileset {
            name = furniture,
            /* ignored */
            tile {
              xy = 2x3,
              properties {
                Translucent = true, OpaquePixelsOnly = true, UseObjectDepthTexture = true,
              }
            }
          }
        }"#,
        )
        .unwrap();
        assert_eq!(f.get("furniture_26"), 7);
        assert_eq!(f.get("furniture_2"), 0);
    }
    #[test]
    fn roof_links_remap_after_global_instance_order_changes() {
        let sprite = StaticRenderInfo {
            layer: StaticRenderLayer::MinusFloor,
            alpha: 1.,
            depth_flags: 0,
            parent_depth: None,
            parent_depth_first: false,
            depth_z_offset: 0.,
            seams: 0,
            roof_joins: vec![],
            object: 0,
            sprite_index: 0,
            light: SpriteLight::Square,
            wind: 0,
        };
        let anchor = SquareInfo {
            sprites: vec![sprite.clone()],
            mains: vec![(0, 0..1)],
            links: vec![(0, (8, 0, 1, 2))],
        };
        let target = SquareInfo {
            sprites: vec![sprite.clone(), sprite.clone()],
            mains: vec![(2, 0..2)],
            links: vec![],
        };
        for (prefix, show_target) in [(0, true), (4, true), (7, false)] {
            let mut out = vec![sprite.clone(); prefix];
            let mut mains = HashMap::new();
            let mut links = Vec::new();
            append_square((7, 0, 1), &anchor, &mut out, &mut mains, &mut links);
            if show_target {
                append_square((8, 0, 1), &target, &mut out, &mut mains, &mut links);
            }
            resolve_roof_links(&mut out, &mains, &links);
            assert_eq!(
                out[prefix].roof_joins,
                if show_target {
                    vec![prefix + 1, prefix + 2]
                } else {
                    vec![]
                }
            );
            assert!(anchor.sprites[0].roof_joins.is_empty());
        }
    }
    #[test]
    fn chunk_metadata_preserves_real_roof_links_order_and_visibility() {
        let mut scene = super::super::low_fence_tests::fixture();
        let state = scene.state.as_mut().unwrap();
        let mut refs = Vec::new();
        scene.atlas.width = 16;
        scene.atlas.height = 16;
        for (ax, name) in [
            (0, "roofs_0"),
            (1, "roofs_1"),
            (2, "roof_attachment"),
            (3, "prefix"),
        ] {
            let spr = state.world.sprites.add_sprite(name);
            state.world.sprites.sprite_mut(spr).name = Some(name.into());
            refs.push(spr);
            scene.atlas.sprites.insert(
                name.into(),
                zomboid_content::atlas::Sprite {
                    layer: 0,
                    ax,
                    ay: 0,
                    w: 1,
                    h: 1,
                    off_x: 0,
                    off_y: 0,
                    orig_w: 1,
                    orig_h: 1,
                },
            );
        }
        let [anchor, target, attachment, prefix]: [SpriteRef; 4] = refs.try_into().unwrap();
        state.chunks.clear();
        state.chunk_index.clear();
        for (wx, x, objects) in [
            (
                -2,
                -16,
                vec![IsoObject::new(ObjectKind::IsoObject, Some(prefix))],
            ),
            (
                0,
                7,
                vec![IsoObject::new(ObjectKind::IsoObject, Some(anchor))],
            ),
            (
                1,
                8,
                vec![IsoObject::new(ObjectKind::IsoObject, Some(prefix)), {
                    let mut roof = IsoObject::new(ObjectKind::IsoObject, Some(target));
                    roof.attached_anim_sprite = Some(vec![attachment]);
                    roof
                }],
            ),
        ] {
            let mut chunk = IsoChunk::new(wx, 0);
            let mut square = IsoGridSquare::new(x, 0, 0);
            square.objects = objects;
            square.recalc_properties(&state.world.sprites);
            chunk.set_square(x.rem_euclid(8), 0, 0, Some(square));
            chunk.set_loaded();
            state.chunk_index.insert((wx, 0), state.chunks.len());
            state.chunks.push(chunk);
        }
        let flags = StaticRenderFlags {
            wind: false,
            effects: HashMap::new(),
            flags: HashMap::new(),
            roofs: HashMap::from([
                (
                    "roofs_0".into(),
                    RoofJoin {
                        master: None,
                        joins: [vec!["roofs_1".into()], vec![], vec![], vec![]],
                    },
                ),
                ("roofs_1".into(), RoofJoin::default()),
            ]),
        };
        let mut cache = StaticRenderInfoCache::default();
        let assert_reference = |scene: &Scene, cache: &mut StaticRenderInfoCache| {
            let chunks = scene.fbo_chunks_cached(&flags, cache).unwrap();
            let mut sprites = chunks
                .iter()
                .flat_map(|c| c.sprites.iter())
                .collect::<Vec<_>>();
            sprites.sort_unstable_by_key(|s| s.identity.painter_order());
            assert_eq!(sprites.len(), scene.instances.len());
            for (i, s) in sprites.into_iter().enumerate() {
                assert_eq!(
                    bytemuck::bytes_of(&s.instance),
                    bytemuck::bytes_of(&scene.instances[i])
                );
                assert_eq!(s.square, scene.meta[i]);
                assert_eq!(s.depth_kind, scene.depth_kind[i]);
            }
            let actual = scene.fbo_render_info_cached(&flags, cache).unwrap();
            assert_eq!(actual, scene.fbo_render_info(&flags).unwrap());
            actual
        };
        scene.rebuild();
        let initial = assert_reference(&scene, &mut cache);
        assert_eq!(initial[1].roof_joins, vec![3, 4]);
        let keys = scene
            .state
            .as_ref()
            .unwrap()
            .chunk_index
            .keys()
            .copied()
            .collect::<HashSet<_>>();
        scene.update_stream_presentations(&keys, false);
        scene.compose_stream_instances(&keys, &keys);
        assert_eq!(assert_reference(&scene, &mut cache), initial);
        let chunks = scene.fbo_chunks_cached(&flags, &mut cache).unwrap();
        let anchor_chunk = chunks.iter().find(|c| c.key == (0, 0)).unwrap().clone();
        let expected = [
            FboSpriteIdentity {
                square: (8, 0, 0),
                ordinal: 1,
            },
            FboSpriteIdentity {
                square: (8, 0, 0),
                ordinal: 2,
            },
        ];
        assert_eq!(anchor_chunk.sprites[0].roof_joins, expected);
        // Evict an unrelated earlier chunk. The anchor Arc and links remain
        // unchanged while both target global indices move by one.
        let state = scene.state.as_mut().unwrap();
        state.chunks.retain(|c| c.wx != -2);
        state.chunk_index = state
            .chunks
            .iter()
            .enumerate()
            .map(|(i, c)| ((c.wx, c.wy), i))
            .collect();
        scene.presentations.remove(&(-2, 0));
        let touched = HashSet::from([(-2, 0)]);
        scene.compose_stream_instances(&touched, &touched);
        let chunks = scene.fbo_chunks_cached(&flags, &mut cache).unwrap();
        assert!(Arc::ptr_eq(
            &anchor_chunk,
            chunks.iter().find(|c| c.key == (0, 0)).unwrap()
        ));
        assert_eq!(cache.last_changed_chunks(), (&[][..], &[(-2, 0)][..]));
        assert_eq!(
            assert_reference(&scene, &mut cache)[0].roof_joins,
            vec![2, 3]
        );
        // A room filter hides the target square, so its stable identities
        // are absent from the render view and no duplicate is emitted.
        scene.rooms.insert((7, 0, 0), 1);
        assert_eq!(scene.retain_rooms(7.5, 0.5, 0, false, None), Some(1));
        let filtered = assert_reference(&scene, &mut cache);
        assert_eq!(filtered.len(), 1);
        assert!(filtered[0].roof_joins.is_empty());
        scene.compose_stream_instances(&HashSet::new(), &HashSet::new());
        assert_eq!(
            assert_reference(&scene, &mut cache)[0].roof_joins,
            vec![2, 3]
        );
        // Remove the actual neighbour: the source chunk must be reclassified
        // and its previously valid roof identities disappear.
        let state = scene.state.as_mut().unwrap();
        state.chunks.retain(|c| c.wx != 1);
        state.chunk_index = state
            .chunks
            .iter()
            .enumerate()
            .map(|(i, c)| ((c.wx, c.wy), i))
            .collect();
        scene.presentations.remove(&(1, 0));
        let touched = HashSet::from([(1, 0)]);
        scene.compose_stream_instances(&touched, &touched);
        let chunks = scene.fbo_chunks_cached(&flags, &mut cache).unwrap();
        assert_eq!(cache.last_changed_chunks(), (&[(0, 0)][..], &[(1, 0)][..]));
        assert!(chunks[0].sprites[0].roof_joins.is_empty());
        assert!(assert_reference(&scene, &mut cache)[0]
            .roof_joins
            .is_empty());
    }
    #[test]
    fn roof_master_and_direction_lists_use_original_seam_grammar() {
        let roofs=StaticRenderFlags::parse_roofs(r#"seams {
          VERSION = 1,
          tileset {
            name = roofs,
            tile { xy = 0x0, east { roofs_1, } south { roofs_2, } belowEast { roofs_3, } belowSouth { roofs_4, } }
            tile { xy = 1x0, properties { master = roofs_0, } }
          }
        }"#).unwrap();
        let f = StaticRenderFlags {
            wind: false,
            effects: HashMap::new(),
            flags: HashMap::new(),
            roofs,
        };
        let (master, roof) = f.roof("roofs_1").unwrap();
        assert_eq!(master, "roofs_0");
        assert_eq!(
            roof.joins,
            [
                vec!["roofs_1".to_owned()],
                vec!["roofs_2".to_owned()],
                vec!["roofs_3".to_owned()],
                vec!["roofs_4".to_owned()]
            ]
        );
    }
}

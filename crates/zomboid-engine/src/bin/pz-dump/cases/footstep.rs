//! pz-dump footstep: the port's ParameterFootstepMaterial / ParameterFootstepMaterial2 over the vanilla tile
//! definitions, pairs with tests/original_probe/FootstepProbe.java (same sprites, same crafted cases, same lines).

use std::fmt::Write as _;
use std::path::Path;
use zomboid_engine::zombie::audio::footstep::{
    footstep_material, footstep_material2, ListeningPlayer,
};
use zomboid_engine::zombie::core::properties::iso_property_type::FOOTSTEP_MATERIAL;
use zomboid_engine::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
use zomboid_engine::zombie::iso::iso_grid_square::IsoGridSquare;
use zomboid_engine::zombie::iso::iso_object::{IsoObject, ObjectKind};
use zomboid_engine::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager;
use zomboid_engine::zombie::iso::sprite_details::iso_object_type::IsoObjectType;

struct Ctx<'a> {
    sm: &'a IsoSpriteManager,
    alias: &'a TilePropertyAliasMap,
    num_listeners: i32,
    players: Vec<Option<ListeningPlayer>>,
    z: f32,
}

impl Ctx<'_> {
    fn materials(&self, sq: Option<&IsoGridSquare>, puddles: f32) -> String {
        let (m, _) = footstep_material(
            self.num_listeners,
            &self.players,
            self.z,
            sq,
            false,
            self.sm,
            self.alias,
        );
        let m2 = footstep_material2(sq, puddles, self.sm);
        format!("{} {}", m.label(), m2.label())
    }
    fn object(&self, sq: &mut IsoGridSquare, name: &str) -> Result<(), String> {
        let r = *self
            .sm
            .named_map
            .get(name)
            .ok_or_else(|| format!("no sprite {name}"))?;
        sq.objects
            .push(IsoObject::new(ObjectKind::IsoObject, Some(r)));
        Ok(())
    }
}

/// FootstepProbe.listed
fn listed(sm: &IsoSpriteManager, alias: &TilePropertyAliasMap, name: &str) -> bool {
    let s = sm.sprite(sm.named_map[name]);
    let stairs = matches!(
        s.tile_type,
        IsoObjectType::stairsTN
            | IsoObjectType::stairsMN
            | IsoObjectType::stairsBN
            | IsoObjectType::stairsTW
            | IsoObjectType::stairsMW
            | IsoObjectType::stairsBW
    );
    let set = matches!(
        s.tileset_name.as_deref(),
        Some("d_trash_1") | Some("trash_01") | Some("d_floorleaves_1")
    );
    stairs || set || s.properties.has_str(alias, FOOTSTEP_MATERIAL)
}

const CARPET: &str = "floors_interior_carpet_01_0";
const STAIRS: &str = "fixtures_stairs_01_0";
const GRASS: &str = "blends_natural_01_16";
const WALL: &str = "walls_exterior_house_01_0";
const TRASH: &str = "trash_01_0";
const LEAVES: &str = "d_floorleaves_1_0";

pub fn footstep(root: &Path) -> Result<String, String> {
    let (sm, alias, _) = crate::common::load_tile_definitions(root)?;
    let mut c = Ctx {
        sm: &sm,
        alias: &alias,
        num_listeners: 1,
        players: vec![None],
        z: 0.0,
    };
    let mut sb = String::new();
    let _ = writeln!(sb, "LISTENERS 1 1");
    let mut names: Vec<&String> = sm
        .named_map
        .keys()
        .filter(|n| listed(&sm, &alias, n))
        .collect();
    names.sort();
    for name in names {
        let mut sq = IsoGridSquare::new(4000, 4000, 0);
        c.object(&mut sq, name)?;
        let _ = writeln!(sb, "SPRITE {name} {}", c.materials(Some(&sq), 0.0));
    }
    let mut n = 0;
    let mut line = |sb: &mut String, s: String| {
        let _ = writeln!(sb, "CASE {n} {s}");
        n += 1;
    };
    let sq = |names: &[&str], c: &Ctx| -> Result<IsoGridSquare, String> {
        let mut sq = IsoGridSquare::new(4000, 4000, 0);
        for name in names {
            c.object(&mut sq, name)?;
        }
        Ok(sq)
    };
    line(&mut sb, c.materials(None, 0.0));
    line(&mut sb, c.materials(Some(&sq(&[], &c)?), 0.0));
    line(&mut sb, c.materials(Some(&sq(&[WALL], &c)?), 0.0));
    line(&mut sb, c.materials(Some(&sq(&[STAIRS], &c)?), 0.0));
    line(&mut sb, c.materials(Some(&sq(&[CARPET, GRASS], &c)?), 0.0));
    line(&mut sb, c.materials(Some(&sq(&[GRASS, CARPET], &c)?), 0.0));
    line(&mut sb, c.materials(Some(&sq(&[CARPET, STAIRS], &c)?), 0.0));
    let mut s = sq(&[], &c)?;
    s.objects.push(IsoObject::new(ObjectKind::IsoObject, None));
    line(&mut sb, c.materials(Some(&s), 0.0));
    let mut s = sq(&[CARPET], &c)?;
    let mut glass = IsoObject::new(
        ObjectKind::IsoBrokenGlass,
        sm.named_map.get("brokenglass_1_0").copied(),
    );
    glass.special = true;
    s.objects.push(glass);
    line(&mut sb, c.materials(Some(&s), 0.0));
    line(
        &mut sb,
        c.materials(Some(&sq(&[CARPET, TRASH, LEAVES], &c)?), 0.0),
    );
    line(&mut sb, c.materials(Some(&sq(&[LEAVES, TRASH], &c)?), 0.0));
    for p in [-1f32, 0.1, 0.10001, 0.5, 0.50001, 1.0] {
        line(&mut sb, c.materials(Some(&sq(&[GRASS], &c)?), p));
    }
    let carpet = sq(&[CARPET], &c)?;
    let player = |z: f32| {
        Some(ListeningPlayer {
            is_character: false,
            z,
            deaf: false,
        })
    };
    let me = |z: f32| {
        Some(ListeningPlayer {
            is_character: true,
            z,
            deaf: false,
        })
    };
    for (z, oz) in [
        (1f32, 0f32),
        (1.0, 0.99),
        (1.0, 1.0),
        (0.0, 1.0),
        (0.5, -0.5),
        (2.5, 1.75),
    ] {
        c.z = z;
        c.players = vec![me(z), player(oz)];
        line(&mut sb, c.materials(Some(&carpet), 0.0));
    }
    c.num_listeners = 2;
    c.z = 1.0;
    c.players = vec![me(1.0), player(0.0)];
    line(&mut sb, c.materials(Some(&carpet), 0.0));
    c.num_listeners = 1;
    c.players = vec![me(1.0), None, player(0.0)];
    line(&mut sb, c.materials(Some(&carpet), 0.0));
    Ok(sb)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("footstep") if a.len() == 3 => footstep(Path::new(&a[2])),
        _ => return None,
    })
}

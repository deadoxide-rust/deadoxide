//! pz-dump fences: `BrokenFences` and `BentFences` on a 16x16 grid.

use std::fmt::Write as _;
use std::path::Path;

/// Oracle case `fences` matching `tests/original_probe/FencesProbe.java` (`BrokenFences` + `BentFences`).
pub fn fences(root: &Path) -> Result<String, String> {
    use std::collections::HashMap;
    use zomboid_engine::java::Random;
    use zomboid_engine::se::krka::kahlua::vm::object::Object;
    use zomboid_engine::zombie::characters::iso_zombie_hit::item_model_index_count;
    use zomboid_engine::zombie::characters::iso_zombie_sp::Sq;
    use zomboid_engine::zombie::characters::iso_zombie_thump::{
        recalc_all_with_neighbours, SquaresMut, FENCE_DROPS,
    };
    use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
    use zomboid_engine::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
    use zomboid_engine::zombie::iso::bent_fences::{BentFenceConfig, BentFences, ThumpData};
    use zomboid_engine::zombie::iso::broken_fences::{
        BrokenFences, DroppedFenceItem, FenceContext, FenceEventLog,
    };
    use zomboid_engine::zombie::iso::iso_directions::IsoDirections;
    use zomboid_engine::zombie::iso::iso_grid_square::{GetSquare, IsoGridSquare};
    use zomboid_engine::zombie::iso::iso_object::{IsoObject, IsoThumpable, ObjectKind};
    use zomboid_engine::zombie::iso::iso_world::IsoWorld;
    use zomboid_engine::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager;
    use zomboid_engine::zombie::lua::exposed_methods::singleton;
    use zomboid_engine::zombie::lua::exposed_world::{BentFencesObject, BrokenFencesObject};
    use zomboid_engine::zombie::lua::exposer::class_named;
    use zomboid_engine::zombie::lua::lua_manager::{run_lua, LuaManager};
    use zomboid_engine::zombie::scripting::script_manager::ScriptManager;

    const OX: i32 = 8000;
    const OY: i32 = 8000;
    const FLOOR_TILE: &str = "floors_exterior_natural_01_24";

    let scripts = ScriptManager::load(root)?;
    let game_sounds = std::rc::Rc::new(scripts.game_sounds.clone());
    let (sprites, alias) = IsoWorld::load_tile_sprites(root, &scripts)?;
    let dropped_items: Vec<(String, Option<i32>)> = scripts
        .items
        .iter()
        .filter(|i| FENCE_DROPS.contains(&i.full_name().as_str()))
        .map(|i| (i.full_name(), item_model_index_count(i)))
        .collect();

    // Load original BrokenFences.lua and BentFences.lua through Kahlua
    let mut lm = LuaManager::init(root).map_err(|e| format!("LuaManager::init: {e:?}"))?;
    for rel in [
        "media/lua/server/Items/BrokenFences.lua",
        "media/lua/server/Items/BentFences.lua",
    ] {
        let abs = root.join(rel).to_string_lossy().into_owned();
        run_lua(&lm.loader, &lm.platform, &lm.env, &mut lm.thread, &abs)
            .map_err(|e| format!("run_lua {rel}: {e:?}"))?;
    }
    let broken: BrokenFences = {
        let obj = singleton(&lm.statics, class_named("zombie.iso.BrokenFences"));
        let Object::Userdata(u) = obj else {
            return Err("missing BrokenFences singleton".into());
        };
        let bfo = u
            .as_any()
            .downcast_ref::<BrokenFencesObject>()
            .ok_or("BrokenFences downcast failed")?;
        let src = bfo.0.borrow();
        BrokenFences {
            unbroken_map: src.unbroken_map.clone(),
            broken_left_map: src.broken_left_map.clone(),
            broken_right_map: src.broken_right_map.clone(),
            all_map: src.all_map.clone(),
        }
    };
    let bent: BentFences = {
        let obj = singleton(&lm.statics, class_named("zombie.iso.BentFences"));
        let Object::Userdata(u) = obj else {
            return Err("missing BentFences singleton".into());
        };
        let bfo = u
            .as_any()
            .downcast_ref::<BentFencesObject>()
            .ok_or("BentFences downcast failed")?;
        let cloned = bfo.0.borrow().clone();
        cloned
    };

    struct SandboxGrid {
        squares: Vec<IsoGridSquare>,
    }
    impl SandboxGrid {
        fn new() -> Self {
            let mut squares = Vec::with_capacity(256);
            for ly in 0..16 {
                for lx in 0..16 {
                    squares.push(IsoGridSquare::new(OX + lx, OY + ly, 0));
                }
            }
            SandboxGrid { squares }
        }
        fn idx(x: i32, y: i32, z: i32) -> Option<usize> {
            if z != 0 {
                return None;
            }
            let lx = x - OX;
            let ly = y - OY;
            if (0..16).contains(&lx) && (0..16).contains(&ly) {
                Some((ly * 16 + lx) as usize)
            } else {
                None
            }
        }
        fn clear(&mut self, with_floor: bool, sm: &IsoSpriteManager, alias: &TilePropertyAliasMap) {
            let floor_spr = sm.named_map.get(FLOOR_TILE).copied();
            for sq in &mut self.squares {
                sq.objects.clear();
                sq.properties_dirty = true;
                if with_floor {
                    let mut fl = IsoObject::new(ObjectKind::IsoObject, floor_spr);
                    fl.tile = Some(FLOOR_TILE.to_string());
                    sq.objects.push(fl);
                }
            }
            self.recalc(sm, alias);
        }
        fn recalc(&mut self, sm: &IsoSpriteManager, alias: &TilePropertyAliasMap) {
            for sq in &mut self.squares {
                sq.recalc_properties(sm);
            }
            for ly in 0..16 {
                for lx in 0..16 {
                    recalc_all_with_neighbours(self, (OX + lx, OY + ly, 0), sm, alias);
                }
            }
        }
        fn put_tile(&mut self, lx: i32, ly: i32, name: &str, sm: &IsoSpriteManager) -> usize {
            let spr = sm.named_map.get(name).copied();
            let mut o = IsoObject::new(ObjectKind::IsoObject, spr);
            o.tile = Some(name.to_string());
            let sq = &mut self.squares[(ly * 16 + lx) as usize];
            let idx = sq.objects.len();
            sq.objects.push(o);
            idx
        }
        fn put_thumpable(
            &mut self,
            lx: i32,
            ly: i32,
            name: &str,
            north: bool,
            sm: &IsoSpriteManager,
        ) -> usize {
            let spr = sm.named_map.get(name).copied();
            let th = IsoThumpable {
                north,
                closed_sprite: spr,
                ..IsoThumpable::default()
            };
            let mut o = IsoObject::new(ObjectKind::IsoThumpable(Box::new(th)), spr);
            o.outline_on_mouseover = true;
            let sq = &mut self.squares[(ly * 16 + lx) as usize];
            let idx = sq.objects.len();
            sq.objects.push(o);
            idx
        }
    }
    impl GetSquare for SandboxGrid {
        fn get_grid_square(&self, x: i32, y: i32, z: i32) -> Option<&IsoGridSquare> {
            Self::idx(x, y, z).map(|i| &self.squares[i])
        }
    }
    impl SquaresMut for SandboxGrid {
        fn get_grid_square_mut(&mut self, x: i32, y: i32, z: i32) -> Option<&mut IsoGridSquare> {
            Self::idx(x, y, z).map(|i| &mut self.squares[i])
        }
    }

    let dump_grid = |sb: &mut String,
                     grid: &SandboxGrid,
                     sm: &IsoSpriteManager,
                     rand: &RandAbstract<Random>,
                     log: &FenceEventLog,
                     tag: &str,
                     x0: i32,
                     y0: i32,
                     x1: i32,
                     y1: i32| {
        let _ = writeln!(sb, "STATE {tag} draws={}", rand.id());
        let mut dropped_by_sq: HashMap<(i32, i32, i32), Vec<&DroppedFenceItem>> = HashMap::new();
        for d in &log.dropped {
            dropped_by_sq.entry((d.x, d.y, d.z)).or_default().push(d);
        }
        for ly in y0..=y1 {
            for lx in x0..=x1 {
                let sq = grid.get_grid_square(OX + lx, OY + ly, 0).expect("sq");
                let mut wio_cursor = 0usize;
                let wio_list = dropped_by_sq
                    .get(&(OX + lx, OY + ly, 0))
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                let mut objs = String::new();
                for (i, o) in sq.objects.iter().enumerate() {
                    if i > 0 {
                        objs.push(';');
                    }
                    if matches!(o.kind, ObjectKind::IsoWorldInventoryObject) {
                        let d = wio_list[wio_cursor];
                        wio_cursor += 1;
                        let _ = write!(
                            objs,
                            "WIO({},{},{},{},{})",
                            d.item_type,
                            d.item_id,
                            d.xoff.to_bits() as i32,
                            d.yoff.to_bits() as i32,
                            d.world_z_rotation.to_bits() as i32
                        );
                    } else {
                        let sn = o
                            .sprite
                            .and_then(|s| sm.sprite(s).name.as_deref())
                            .unwrap_or("null");
                        let _ = write!(objs, "{}({},d={})", o.kind.class_name(), sn, o.damage);
                    }
                }
                let _ = writeln!(
                    sb,
                    "SQ {lx},{ly} cm={:08x} pm={:08x} vm={:08x} objs=[{objs}]",
                    sq.collide_matrix as u32, sq.path_matrix as u32, sq.vision_matrix as u32
                );
            }
        }
    };

    let dump_thump_data = |sb: &mut String, tag: &str, td: ThumpData| {
        let _ = writeln!(
            sb,
            "THUMPDATA {tag} total={} stage={} stages={} req={} health={} mult={:08x} to={} bent={}",
            td.total_thumpers,
            td.bend_stage,
            td.stages,
            td.thumpers_to_damage,
            td.health,
            td.damage_multiplier.to_bits(),
            td.direction_to_bend.map_or("null", |d| d.name()),
            td.direction_bent.map_or("null", |d| d.name()),
        );
    };

    let find_first_sprite_with_material = |mat: &str| -> Option<String> {
        let mut names: Vec<&String> = sprites.named_map.keys().collect();
        names.sort();
        for name in names {
            let spr = sprites.named_map[name];
            let p = &sprites.sprite(spr).properties;
            if p.get(&alias, "Material") == Some(mat)
                || p.get(&alias, "Material2") == Some(mat)
                || p.get(&alias, "Material3") == Some(mat)
            {
                return Some(name.clone());
            }
        }
        None
    };

    let mut sb = String::new();
    let mut grid = SandboxGrid::new();
    let mut rand: RandAbstract<Random>;
    let mut log: FenceEventLog;

    macro_rules! mk_ctx {
        () => {
            FenceContext {
                sm: &sprites,
                alias: &alias,
                dropped_items: &dropped_items,
                game_sounds: Some(&game_sounds),
                server: false,
                rand: &mut rand,
                log: Some(&mut log),
            }
        };
    }

    // 1. SECTION broken_dirs
    let _ = writeln!(sb, "SECTION broken_dirs");
    let card = [
        IsoDirections::N,
        IsoDirections::S,
        IsoDirections::W,
        IsoDirections::E,
    ];
    for (d, &dir) in card.iter().enumerate() {
        grid.clear(true, &sprites, &alias);
        log = FenceEventLog::default();
        let tile = if d < 2 {
            "fencing_01_5"
        } else {
            "fencing_01_4"
        };
        let f = grid.put_tile(4, 4, tile, &sprites);
        grid.recalc(&sprites, &alias);
        rand = RandAbstract::new(Random::new(100 + d as i64));
        broken.destroy_fence(&mut grid, OX + 4, OY + 4, 0, f, dir, &mut mk_ctx!())?;
        dump_grid(
            &mut sb,
            &grid,
            &sprites,
            &rand,
            &log,
            &format!("dir_{}", dir.name()),
            3,
            3,
            5,
            5,
        );
    }

    // 2. SECTION broken_no_floor
    let _ = writeln!(sb, "SECTION broken_no_floor");
    grid.clear(true, &sprites, &alias);
    log = FenceEventLog::default();
    grid.get_grid_square_mut(OX + 4, OY + 3, 0)
        .expect("sq")
        .objects
        .clear();
    let f = grid.put_tile(4, 4, "fencing_01_5", &sprites);
    grid.recalc(&sprites, &alias);
    rand = RandAbstract::new(Random::new(200));
    broken.destroy_fence(
        &mut grid,
        OX + 4,
        OY + 4,
        0,
        f,
        IsoDirections::N,
        &mut mk_ctx!(),
    )?;
    dump_grid(
        &mut sb,
        &grid,
        &sprites,
        &rand,
        &log,
        "no_floor_N",
        3,
        3,
        5,
        5,
    );

    // 3. SECTION broken_cascade_n
    let _ = writeln!(sb, "SECTION broken_cascade_n");
    grid.clear(true, &sprites, &alias);
    log = FenceEventLog::default();
    let fn1 = grid.put_tile(2, 4, "fencing_01_33", &sprites);
    grid.put_tile(3, 4, "fencing_01_32", &sprites);
    let fn3 = grid.put_tile(4, 4, "fencing_01_33", &sprites);
    grid.put_tile(5, 4, "fencing_01_32", &sprites);
    grid.recalc(&sprites, &alias);
    rand = RandAbstract::new(Random::new(300));
    broken.destroy_fence(
        &mut grid,
        OX + 4,
        OY + 4,
        0,
        fn3,
        IsoDirections::S,
        &mut mk_ctx!(),
    )?;
    dump_grid(
        &mut sb,
        &grid,
        &sprites,
        &rand,
        &log,
        "cascade_n_step1",
        2,
        3,
        5,
        5,
    );
    broken.destroy_fence(
        &mut grid,
        OX + 2,
        OY + 4,
        0,
        fn1,
        IsoDirections::N,
        &mut mk_ctx!(),
    )?;
    dump_grid(
        &mut sb,
        &grid,
        &sprites,
        &rand,
        &log,
        "cascade_n_step2",
        2,
        3,
        5,
        5,
    );

    // 4. SECTION broken_cascade_w
    let _ = writeln!(sb, "SECTION broken_cascade_w");
    grid.clear(true, &sprites, &alias);
    log = FenceEventLog::default();
    let fw1 = grid.put_tile(4, 2, "fencing_01_35", &sprites);
    grid.put_tile(4, 3, "fencing_01_34", &sprites);
    let fw3 = grid.put_tile(4, 4, "fencing_01_35", &sprites);
    grid.put_tile(4, 5, "fencing_01_34", &sprites);
    grid.recalc(&sprites, &alias);
    rand = RandAbstract::new(Random::new(400));
    broken.destroy_fence(
        &mut grid,
        OX + 4,
        OY + 4,
        0,
        fw3,
        IsoDirections::E,
        &mut mk_ctx!(),
    )?;
    dump_grid(
        &mut sb,
        &grid,
        &sprites,
        &rand,
        &log,
        "cascade_w_step1",
        3,
        2,
        5,
        5,
    );
    broken.destroy_fence(
        &mut grid,
        OX + 4,
        OY + 2,
        0,
        fw1,
        IsoDirections::W,
        &mut mk_ctx!(),
    )?;
    dump_grid(
        &mut sb,
        &grid,
        &sprites,
        &rand,
        &log,
        "cascade_w_step2",
        3,
        2,
        5,
        5,
    );

    // 5. SECTION broken_nw_corner
    let _ = writeln!(sb, "SECTION broken_nw_corner");
    grid.clear(true, &sprites, &alias);
    log = FenceEventLog::default();
    let f_north_above = grid.put_tile(4, 3, "fencing_01_34", &sprites);
    let f_corner = grid.put_tile(4, 4, "fencing_01_36", &sprites);
    let f_east = grid.put_tile(5, 4, "fencing_01_32", &sprites);
    grid.put_tile(4, 5, "fencing_01_34", &sprites);
    grid.recalc(&sprites, &alias);
    rand = RandAbstract::new(Random::new(500));
    broken.destroy_fence(
        &mut grid,
        OX + 4,
        OY + 3,
        0,
        f_north_above,
        IsoDirections::E,
        &mut mk_ctx!(),
    )?;
    dump_grid(
        &mut sb,
        &grid,
        &sprites,
        &rand,
        &log,
        "nw_after_north",
        3,
        3,
        5,
        5,
    );
    broken.destroy_fence(
        &mut grid,
        OX + 5,
        OY + 4,
        0,
        f_east,
        IsoDirections::S,
        &mut mk_ctx!(),
    )?;
    dump_grid(
        &mut sb,
        &grid,
        &sprites,
        &rand,
        &log,
        "nw_after_east",
        3,
        3,
        5,
        5,
    );
    broken.destroy_fence(
        &mut grid,
        OX + 4,
        OY + 4,
        0,
        f_corner,
        IsoDirections::S,
        &mut mk_ctx!(),
    )?;
    dump_grid(
        &mut sb,
        &grid,
        &sprites,
        &rand,
        &log,
        "nw_after_corner",
        3,
        3,
        5,
        5,
    );

    // 6. SECTION broken_materials
    let _ = writeln!(sb, "SECTION broken_materials");
    let fence_tiles = [
        "fencing_01_1",
        "fencing_01_24",
        "fencing_01_41",
        "carpentry_02_41",
        "carpentry_02_45",
        "carpentry_02_49",
        "fencing_01_73",
        "fencing_01_8",
    ];
    for (i, &tile) in fence_tiles.iter().enumerate() {
        grid.clear(true, &sprites, &alias);
        log = FenceEventLog::default();
        let f = grid.put_tile(4, 4, tile, &sprites);
        grid.recalc(&sprites, &alias);
        rand = RandAbstract::new(Random::new(600 + i as i64));
        broken.destroy_fence(
            &mut grid,
            OX + 4,
            OY + 4,
            0,
            f,
            IsoDirections::S,
            &mut mk_ctx!(),
        )?;
        dump_grid(
            &mut sb,
            &grid,
            &sprites,
            &rand,
            &log,
            &format!("mat_{tile}"),
            4,
            4,
            4,
            4,
        );
    }
    let mats = [
        "Wood",
        "MetalBars",
        "MetalWire",
        "MetalPlates",
        "MetalScrap",
        "Nails",
        "Screws",
    ];
    for (i, &mat) in mats.iter().enumerate() {
        let sp_name = find_first_sprite_with_material(mat);
        let _ = writeln!(
            sb,
            "MATSPRITE {mat}={}",
            sp_name.as_deref().unwrap_or("null")
        );
        if let Some(sp) = sp_name {
            grid.clear(true, &sprites, &alias);
            log = FenceEventLog::default();
            let o_idx = grid.put_tile(4, 4, &sp, &sprites);
            grid.recalc(&sprites, &alias);
            let obj_copy =
                grid.get_grid_square(OX + 4, OY + 4, 0).expect("sq").objects[o_idx].clone();
            rand = RandAbstract::new(Random::new(700 + i as i64));
            for _ in 0..4 {
                broken.add_items(&obj_copy, &mut grid, OX + 4, OY + 4, 0, &mut mk_ctx!())?;
            }
            dump_grid(
                &mut sb,
                &grid,
                &sprites,
                &rand,
                &log,
                &format!("additems_{mat}"),
                4,
                4,
                4,
                4,
            );
        }
    }

    // 7. SECTION broken_thumpable
    let _ = writeln!(sb, "SECTION broken_thumpable");
    grid.clear(true, &sprites, &alias);
    log = FenceEventLog::default();
    let th = grid.put_thumpable(4, 4, "carpentry_02_41", true, &sprites);
    grid.recalc(&sprites, &alias);
    rand = RandAbstract::new(Random::new(800));
    broken.destroy_fence(
        &mut grid,
        OX + 4,
        OY + 4,
        0,
        th,
        IsoDirections::N,
        &mut mk_ctx!(),
    )?;
    dump_grid(
        &mut sb,
        &grid,
        &sprites,
        &rand,
        &log,
        "thumpable_broken",
        3,
        3,
        5,
        5,
    );

    // 8. SECTION bent_stages_collapse
    let _ = writeln!(sb, "SECTION bent_stages_collapse");
    let cfg = BentFenceConfig {
        fence_thumpers_required: 50,
        fence_damage_multiplier: 1.5,
    };
    grid.clear(true, &sprites, &alias);
    log = FenceEventLog::default();
    let chain_n = [
        "fencing_01_56",
        "fencing_01_57",
        "fencing_01_56",
        "fencing_01_57",
        "fencing_01_56",
        "fencing_01_57",
    ];
    let mut cn_idx = [0usize; 6];
    for (i, &t) in chain_n.iter().enumerate() {
        cn_idx[i] = grid.put_tile(2 + i as i32, 6, t, &sprites);
    }
    grid.put_tile(4, 5, "fencing_01_5", &sprites);
    grid.recalc(&sprites, &alias);
    let mut zc: HashMap<(i32, i32, i32), i32> = HashMap::new();
    zc.insert((OX + 4, OY + 6, 0), 1);
    zc.insert((OX + 4, OY + 7, 0), 1);
    zc.insert((OX + 4, OY + 5, 0), 1);
    {
        let g = Sq(&grid);
        let sq = g.get_grid_square(OX + 5, OY + 6, 0).expect("sq");
        let obj = &sq.objects[cn_idx[3]];
        let _ = writeln!(
            sb,
            "FLAGS stage0 unbent={} bent={} bendable={}",
            bent.is_unbent_object(&sprites, &g, sq, obj),
            bent.is_bent_object(&sprites, &g, sq, obj),
            bent.is_bendable_fence(&sprites, &g, sq, obj)
        );
        let td = bent.get_thump_data(&sprites, &g, sq, obj, cfg, |x, y, z| {
            zc.get(&(x, y, z)).copied().unwrap_or(0)
        });
        dump_thump_data(&mut sb, "stage0_S2_N1", td);
        zc.insert((OX + 4, OY + 4, 0), 1);
        zc.insert((OX + 5, OY + 5, 0), 1);
        let td2 = bent.get_thump_data(&sprites, &g, sq, obj, cfg, |x, y, z| {
            zc.get(&(x, y, z)).copied().unwrap_or(0)
        });
        dump_thump_data(&mut sb, "stage0_S2_N3", td2);
    }
    rand = RandAbstract::new(Random::new(900));
    bent.bend_fence(
        &mut grid,
        OX + 5,
        OY + 6,
        0,
        cn_idx[3],
        IsoDirections::N,
        &broken,
        &mut mk_ctx!(),
    )?;
    {
        let g = Sq(&grid);
        let sq = g.get_grid_square(OX + 5, OY + 6, 0).expect("sq");
        let obj = &sq.objects[cn_idx[3]];
        let _ = writeln!(
            sb,
            "FLAGS stage1 unbent={} bent={}",
            bent.is_unbent_object(&sprites, &g, sq, obj),
            bent.is_bent_object(&sprites, &g, sq, obj)
        );
        let td = bent.get_thump_data(&sprites, &g, sq, obj, cfg, |_, _, _| 0);
        dump_thump_data(&mut sb, "stage1", td);
    }
    dump_grid(
        &mut sb,
        &grid,
        &sprites,
        &rand,
        &log,
        "bent_n_stage1",
        2,
        3,
        7,
        7,
    );

    bent.bend_fence(
        &mut grid,
        OX + 5,
        OY + 6,
        0,
        cn_idx[3],
        IsoDirections::N,
        &broken,
        &mut mk_ctx!(),
    )?;
    dump_grid(
        &mut sb,
        &grid,
        &sprites,
        &rand,
        &log,
        "bent_n_stage2",
        2,
        3,
        7,
        7,
    );

    bent.bend_fence(
        &mut grid,
        OX + 5,
        OY + 6,
        0,
        cn_idx[3],
        IsoDirections::N,
        &broken,
        &mut mk_ctx!(),
    )?;
    {
        let g = Sq(&grid);
        let sq = g.get_grid_square(OX + 5, OY + 6, 0).expect("sq");
        let obj = &sq.objects[cn_idx[3]];
        let sq45 = g.get_grid_square(OX + 4, OY + 5, 0).expect("sq45");
        let _ = writeln!(
            sb,
            "FLAGS stage3 unbent={} bent={} collapsed45={}",
            bent.is_unbent_object(&sprites, &g, sq, obj),
            bent.is_bent_object(&sprites, &g, sq, obj),
            bent.get_collapsed_fence(&sprites, sq45).is_some()
        );
    }
    dump_grid(
        &mut sb,
        &grid,
        &sprites,
        &rand,
        &log,
        "bent_n_stage3_collapse",
        2,
        3,
        7,
        7,
    );

    bent.unbend_fence(
        &mut grid,
        OX + 5,
        OY + 6,
        0,
        cn_idx[3],
        &broken,
        &mut mk_ctx!(),
    )?;
    dump_grid(
        &mut sb,
        &grid,
        &sprites,
        &rand,
        &log,
        "bent_n_after_unbend",
        2,
        3,
        7,
        7,
    );

    bent.reset_fence(&mut grid, OX + 5, OY + 6, 0, cn_idx[3], &sprites, &alias);
    dump_grid(
        &mut sb,
        &grid,
        &sprites,
        &rand,
        &log,
        "bent_n_after_reset",
        2,
        3,
        7,
        7,
    );

    // 9. SECTION bent_opposite_smash
    let _ = writeln!(sb, "SECTION bent_opposite_smash");
    grid.clear(true, &sprites, &alias);
    log = FenceEventLog::default();
    for (i, &t) in chain_n.iter().enumerate() {
        cn_idx[i] = grid.put_tile(2 + i as i32, 6, t, &sprites);
    }
    grid.recalc(&sprites, &alias);
    rand = RandAbstract::new(Random::new(1000));
    bent.bend_fence(
        &mut grid,
        OX + 5,
        OY + 6,
        0,
        cn_idx[3],
        IsoDirections::N,
        &broken,
        &mut mk_ctx!(),
    )?;
    bent.bend_fence(
        &mut grid,
        OX + 5,
        OY + 6,
        0,
        cn_idx[3],
        IsoDirections::S,
        &broken,
        &mut mk_ctx!(),
    )?;
    dump_grid(
        &mut sb,
        &grid,
        &sprites,
        &rand,
        &log,
        "opposite_smash",
        2,
        5,
        7,
        7,
    );

    // 10. SECTION bent_blocked_collapse
    let _ = writeln!(sb, "SECTION bent_blocked_collapse");
    grid.clear(true, &sprites, &alias);
    log = FenceEventLog::default();
    for (i, &t) in chain_n.iter().enumerate() {
        cn_idx[i] = grid.put_tile(2 + i as i32, 6, t, &sprites);
    }
    grid.put_tile(4, 4, "walls_exterior_house_01_32", &sprites);
    grid.recalc(&sprites, &alias);
    rand = RandAbstract::new(Random::new(1100));
    for _ in 0..3 {
        bent.bend_fence(
            &mut grid,
            OX + 5,
            OY + 6,
            0,
            cn_idx[3],
            IsoDirections::N,
            &broken,
            &mut mk_ctx!(),
        )?;
    }
    dump_grid(
        &mut sb,
        &grid,
        &sprites,
        &rand,
        &log,
        "blocked_collapse",
        2,
        3,
        7,
        7,
    );

    // 11. SECTION bent_wood_debris
    let _ = writeln!(sb, "SECTION bent_wood_debris");
    grid.clear(true, &sprites, &alias);
    log = FenceEventLog::default();
    let mut wd_idx = [0usize; 3];
    for (i, slot) in wd_idx.iter_mut().enumerate() {
        *slot = grid.put_tile(4 + i as i32, 6, "fencing_01_73", &sprites);
    }
    grid.recalc(&sprites, &alias);
    rand = RandAbstract::new(Random::new(1200));
    bent.bend_fence(
        &mut grid,
        OX + 5,
        OY + 6,
        0,
        wd_idx[1],
        IsoDirections::N,
        &broken,
        &mut mk_ctx!(),
    )?;
    dump_grid(
        &mut sb,
        &grid,
        &sprites,
        &rand,
        &log,
        "wood_stage1",
        3,
        5,
        7,
        7,
    );
    bent.bend_fence(
        &mut grid,
        OX + 5,
        OY + 6,
        0,
        wd_idx[1],
        IsoDirections::N,
        &broken,
        &mut mk_ctx!(),
    )?;
    dump_grid(
        &mut sb,
        &grid,
        &sprites,
        &rand,
        &log,
        "wood_stage2_debris",
        3,
        5,
        7,
        7,
    );

    // 12. SECTION bent_west_corner
    let _ = writeln!(sb, "SECTION bent_west_corner");
    grid.clear(true, &sprites, &alias);
    log = FenceEventLog::default();
    let chain_w = [
        "fencing_01_60",
        "fencing_01_58",
        "fencing_01_59",
        "fencing_01_58",
        "fencing_01_59",
        "fencing_01_58",
    ];
    let mut cw_idx = [0usize; 6];
    for (i, &t) in chain_w.iter().enumerate() {
        cw_idx[i] = grid.put_tile(6, 2 + i as i32, t, &sprites);
    }
    grid.recalc(&sprites, &alias);
    rand = RandAbstract::new(Random::new(1300));
    for _ in 0..3 {
        bent.bend_fence(
            &mut grid,
            OX + 6,
            OY + 5,
            0,
            cw_idx[3],
            IsoDirections::W,
            &broken,
            &mut mk_ctx!(),
        )?;
    }
    dump_grid(
        &mut sb,
        &grid,
        &sprites,
        &rand,
        &log,
        "west_corner_collapse",
        3,
        2,
        7,
        7,
    );

    // 13. SECTION bent_disabled
    let _ = writeln!(sb, "SECTION bent_disabled");
    let cfg_dis = BentFenceConfig {
        fence_thumpers_required: 0,
        fence_damage_multiplier: 1.5,
    };
    grid.clear(true, &sprites, &alias);
    for (i, slot) in wd_idx.iter_mut().enumerate() {
        *slot = grid.put_tile(4 + i as i32, 6, "fencing_01_73", &sprites);
    }
    grid.recalc(&sprites, &alias);
    let _ = writeln!(sb, "ENABLED={}", BentFences::is_enabled(cfg_dis));
    {
        let g = Sq(&grid);
        let sq = g.get_grid_square(OX + 5, OY + 6, 0).expect("sq");
        let td = bent.get_thump_data(
            &sprites,
            &g,
            sq,
            &sq.objects[wd_idx[1]],
            cfg_dis,
            |_, _, _| 0,
        );
        dump_thump_data(&mut sb, "disabled", td);
    }

    Ok(sb)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("fences") if a.len() == 3 => fences(Path::new(&a[2])),
        _ => return None,
    })
}

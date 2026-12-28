//! The erosion data the original wrote in single player (each square draws from its own `RandLocation`) against the one the
//! port gives the same chunks when it makes them. Needs PZ_ROOT and PZ_ORIGINAL_SAVE (a new save of the original game).
use std::path::{Path, PathBuf};

use zomboid_engine::zombie::game_time::GameTime;
use zomboid_engine::zombie::iso::iso_grid_square::GetSquare;
use zomboid_engine::zombie::sandbox_options::SandboxOptions;
use zomboid_scene::scene::{self, erosion::ErosionStart, Scene};

fn copy_without_map(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        if e.file_type()?.is_file() {
            std::fs::copy(e.path(), to.join(e.file_name()))?;
        }
    }
    Ok(())
}

/// The square's erosion bytes and the names of its objects' sprites.
fn square(sc: &Scene, x: i32, y: i32) -> Option<(Vec<u8>, Vec<String>)> {
    let st = sc.state.as_ref()?;
    let sq = st.get_grid_square(x, y, 0)?;
    let mut bytes = Vec::new();
    let of_file = sq.save.as_ref().map(|s| &s.erosion);
    if let Some(e) = sq.erosion.as_deref().or(of_file) {
        e.save(&mut bytes);
    }
    let names = sq.objects.iter().map(|o| {
        let name = o
            .sprite
            .and_then(|s| st.world.sprites.sprite(s).name.clone());
        name.unwrap_or_default()
    });
    Some((bytes, names.collect()))
}

#[test]
#[ignore = "needs a save of the original game: PZ_ROOT and PZ_ORIGINAL_SAVE"]
fn the_erosion_of_new_chunks_is_the_originals() {
    let root = PathBuf::from(std::env::var_os("PZ_ROOT").expect("PZ_ROOT"));
    let save = PathBuf::from(std::env::var_os("PZ_ORIGINAL_SAVE").expect("PZ_ORIGINAL_SAVE"));
    let (px, py) = (8032.0f32, 0.0f32);
    let at = std::env::var("PZ_ORIGINAL_AT").unwrap_or_else(|_| format!("{px},{py}"));
    let mut at = at.split(',').map(|v| v.parse::<f32>().expect("x,y"));
    let (x, y) = (at.next().expect("x"), at.next().expect("y"));

    let copy = std::env::temp_dir().join(format!("pz-erosion-{}", std::process::id()));
    copy_without_map(&save, &copy).expect("copy of the save");
    let mut sandbox = SandboxOptions::new();
    sandbox
        .load(&std::fs::read(save.join("map_sand.bin")).expect("map_sand.bin"))
        .expect("sandbox");
    let time = zomboid_content::save::load_game_time(&save.join("map_t.bin")).expect("map_t.bin");
    let clock = GameTime {
        time_of_day: time.time_of_day,
        day: time.day_index,
        month: time.month_index,
        year: time.year,
        ..Default::default()
    };
    println!("{}-{}-{}", clock.year, clock.month, clock.day);
    let start = ErosionStart {
        sandbox,
        clock,
        lua: None,
    };
    let original =
        scene::load_streaming(&root, Some(&save), x, y, 4, false).expect("the original's chunks");
    let made = scene::load_streaming_with_menu(
        &root,
        Some(&copy),
        x,
        y,
        4,
        true,
        None,
        None,
        None,
        Some(start),
    )
    .expect("the port's chunks");
    std::fs::remove_dir_all(&copy).expect("the copy goes away");

    let (mut squares, mut other_data, mut other_objects, mut placeholders) = (0, 0, 0, 0);
    let (cx, cy) = ((x / 8.0) as i32 * 8, (y / 8.0) as i32 * 8);
    for sx in cx - 32..cx + 40 {
        for sy in cy - 32..cy + 40 {
            let (Some(a), Some(b)) = (square(&original, sx, sy), square(&made, sx, sy)) else {
                continue;
            };
            if a.0.first().is_none_or(|f| f & 1 == 0) {
                continue;
            }
            squares += 1;
            let raw = |names: &[String]| names.iter().any(|n| n.starts_with("vegetation_trees"));
            if raw(&b.1) {
                println!("{sx},{sy} placeholder tree, original {a:02x?} port {b:02x?}");
            }
            placeholders += usize::from(raw(&b.1) && !raw(&a.1));
            if a.0 != b.0 {
                other_data += 1;
                if other_data <= 40 {
                    println!("{sx},{sy} data\n  original {a:02x?}\n  port     {b:02x?}");
                }
            } else if a.1 != b.1 {
                other_objects += 1;
                if other_objects <= 12 {
                    println!(
                        "{sx},{sy} objects\n  original {:?}\n  port     {:?}",
                        a.1, b.1
                    );
                }
            }
        }
    }
    println!("squares {squares}, other data {other_data}, other objects {other_objects}, placeholder trees {placeholders}");
    assert!(squares > 1000);
    assert_eq!(placeholders, 0);
    // the stories of the houses and roads are drawn by chance
    assert!(other_data * 100 < squares, "{other_data} of {squares}");
}

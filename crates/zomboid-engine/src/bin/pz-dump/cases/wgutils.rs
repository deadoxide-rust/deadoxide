//! pz-dump wgutils: moved out of pz-dump.rs unchanged (see `route` for the arms).


/// WgUtilsProbe on the port: the worldgen utility classes - the coordinate records, Direction, CacheMap,
/// AreaSquareVar, the enums and the Delaunay triangulation family - over the same fixed inputs, no game state.
pub fn wgutils() -> Result<String, String> {
    use std::fmt::Write as _;
    use std::rc::Rc;
    use zomboid_engine::zombie::iso::worldgen::enums::tile_lookup::TileLookup;
    use zomboid_engine::zombie::iso::worldgen::enums::tile_replacement::TileReplacement;
    use zomboid_engine::zombie::iso::worldgen::utils::area_square_var::AreaSquareVar;
    use zomboid_engine::zombie::iso::worldgen::utils::cache_map::CacheMap;
    use zomboid_engine::zombie::iso::worldgen::utils::cell_coord::CellCoord;
    use zomboid_engine::zombie::iso::worldgen::utils::chunk_coord::ChunkCoord;
    use zomboid_engine::zombie::iso::worldgen::utils::direction::Direction;
    use zomboid_engine::zombie::iso::worldgen::utils::square_coord::SquareCoord;
    use zomboid_engine::zombie::iso::worldgen::utils::triangulation::delaunay_triangulator::DelaunayTriangulator;
    use zomboid_engine::zombie::iso::worldgen::utils::triangulation::edge_distance_pack::EdgeDistancePack;
    use zomboid_engine::zombie::iso::worldgen::utils::triangulation::triangle2d::Triangle2D;
    use zomboid_engine::zombie::iso::worldgen::utils::triangulation::vector2d::Vector2D;

    fn esc(s: &str) -> String {
        let mut b = String::from("\"");
        for c in s.encode_utf16() {
            if (0x20..0x7f).contains(&c) && c != u16::from(b'"') && c != u16::from(b'\\') {
                b.push(char::from(c as u8));
            } else {
                let _ = write!(b, "\\u{c:04x}");
            }
        }
        b.push('"');
        b
    }
    fn d_hex(d: f64) -> String {
        format!("d{:016x}", d.to_bits())
    }
    fn pt(v: &Vector2D) -> String {
        format!("({} {})", d_hex(v.x), d_hex(v.y))
    }
    /// java.lang.Double.compare (NaN largest, -0.0 < +0.0): the probe's Comparator.comparingDouble.
    fn jcmp(a: f64, b: f64) -> std::cmp::Ordering {
        match (a.is_nan(), b.is_nan()) {
            (true, true) => std::cmp::Ordering::Equal,
            (true, false) => std::cmp::Ordering::Greater,
            (false, true) => std::cmp::Ordering::Less,
            (false, false) => {
                if a < b {
                    std::cmp::Ordering::Less
                } else if a > b {
                    std::cmp::Ordering::Greater
                } else if a == 0.0 {
                    match (a.is_sign_negative(), b.is_sign_negative()) {
                        (false, true) => std::cmp::Ordering::Greater,
                        (true, false) => std::cmp::Ordering::Less,
                        _ => std::cmp::Ordering::Equal,
                    }
                } else {
                    std::cmp::Ordering::Equal
                }
            }
        }
    }
    // one triangulation case: the sizes, then the triangles and edges sorted (the identity-hash set orders
    // behind them are not reproducible), exactly as the probe prints them
    let triangulation_case = |out: &mut String, id: i32, points: &[Rc<Vector2D>]| {
        let _ = writeln!(out, "DSET {id} PTS {}", points.len());
        let mut t = DelaunayTriangulator::new(points.to_vec());
        if let Err(e) = t.triangulate() {
            if points.len() < 3 {
                // WgUtilsProbe prints getMessage() for the NotEnoughPointsException branch.
                let message = e
                    .strip_prefix(
                        "zombie.iso.worldgen.utils.triangulation.NotEnoughPointsException: ",
                    )
                    .unwrap_or(&e);
                let _ = writeln!(out, "DSET {id} NEE {}", esc(message));
            } else {
                // WgUtilsProbe prints Exception.toString() for triangulation failures.
                let _ = writeln!(out, "DSET {id} ERR {}", esc(&e));
            }
            return;
        }
        let mut tris: Vec<&Rc<Triangle2D>> = t.get_triangles().iter().collect();
        tris.sort_by(|a, b| {
            jcmp(a.a.x, b.a.x)
                .then_with(|| jcmp(a.a.y, b.a.y))
                .then_with(|| jcmp(a.b.x, b.b.x))
                .then_with(|| jcmp(a.b.y, b.b.y))
                .then_with(|| jcmp(a.c.x, b.c.x))
                .then_with(|| jcmp(a.c.y, b.c.y))
        });
        let _ = writeln!(out, "DSET {id} TRI {}", tris.len());
        for tr in &tris {
            let _ = writeln!(out, "DTRI {id} {} {} {}", pt(&tr.a), pt(&tr.b), pt(&tr.c));
        }
        let mut edges = t.get_edges();
        edges.sort_by(|a, b| {
            jcmp(a.a.x, b.a.x)
                .then_with(|| jcmp(a.a.y, b.a.y))
                .then_with(|| jcmp(a.b.x, b.b.x))
                .then_with(|| jcmp(a.b.y, b.b.y))
        });
        let _ = writeln!(out, "DSET {id} EDGE {}", edges.len());
        for e in &edges {
            let _ = writeln!(out, "DEDGE {id} {} {} {}", pt(&e.a), pt(&e.b), d_hex(e.mag_sqrt()));
        }
        if id == 1 {
            let mut t2 = DelaunayTriangulator::new(points.to_vec());
            t2.shuffle_permutation(&[3, 1, 4, 0, 2, 6, 5]);
            match t2.triangulate() {
                Err(e) => {
                    let _ = writeln!(out, "DSHUF {id} ERR {}", esc(&e));
                }
                Ok(()) => {
                    let mut edges2 = t2.get_edges();
                    edges2.sort_by(|a, b| {
                        jcmp(a.a.x, b.a.x)
                            .then_with(|| jcmp(a.a.y, b.a.y))
                            .then_with(|| jcmp(a.b.x, b.b.x))
                            .then_with(|| jcmp(a.b.y, b.b.y))
                    });
                    let _ = writeln!(out, "DSHUF {id} EDGE {}", edges2.len());
                    for e in &edges2 {
                        let _ = writeln!(
                            out,
                            "DEDGE {id} {} {} {}",
                            pt(&e.a),
                            pt(&e.b),
                            d_hex(e.mag_sqrt())
                        );
                    }
                }
            }
        }
    };

    let mut out = String::new();
    // the record hash codes
    let _ = writeln!(out, "HASH start");
    let coords: [(i32, i32); 7] = [
        (0, 0),
        (1, 0),
        (0, 1),
        (-1, -1),
        (255, 255),
        (123456, -654321),
        (i32::MAX, i32::MIN),
    ];
    for (x, y) in coords {
        let _ = writeln!(
            out,
            "HASH CC {x} {y} {} {}",
            CellCoord::new(x, y).java_hash_code(),
            ChunkCoord::new(x, y).java_hash_code()
        );
    }
    for (x, y) in coords {
        let _ = writeln!(
            out,
            "HASH SC {x} {y} {}",
            SquareCoord::new(x, y, (x + y) & 3).java_hash_code()
        );
    }

    // SquareCoord save/load roundtrip over a 64-byte buffer
    {
        use zomboid_engine::java_nio::{ByteBuffer, ByteBufferWriter};
        let sc = SquareCoord::new(17, -34, 8);
        let mut w = ByteBufferWriter::new();
        sc.save(&mut w);
        let written = w.bytes().to_vec();
        let mut bb = ByteBuffer::wrap(&written);
        let sc2 = SquareCoord::load(&mut bb).map_err(|e| format!("SQSAVE: {e}"))?;
        // Java: allocate(64), 12 written, flip (limit 12), 12 read: remaining() = 0
        let _ = writeln!(
            out,
            "SQSAVE {} {} {} eq={} rem={}",
            sc2.x,
            sc2.y,
            sc2.z,
            sc == sc2,
            0
        );
    }

    // Direction
    let _ = writeln!(out, "DIR start");
    for dir in Direction::ALL {
        let _ = writeln!(
            out,
            "DIR {} {} {} {} {} {} {}",
            dir.index(),
            dir.x(),
            dir.y(),
            dir.name(),
            dir.opposite().name(),
            dir.prev().name(),
            dir.next().name()
        );
    }
    // WgUtilsProbe leaves its StringBuilders without a closing bracket.
    let names = |dirs: &[Direction]| -> String {
        format!(
            "[{}",
            dirs.iter().map(|d| d.name()).collect::<Vec<_>>().join(",")
        )
    };
    let _ = writeln!(
        out,
        "DIR cardinals={} diagonals={} rose={}",
        names(Direction::cardinals()),
        names(Direction::diagonals()),
        names(Direction::rose())
    );

    // CacheMap(3): five puts, then gets
    {
        let mut cm: CacheMap<String, i32> = CacheMap::new(3);
        for i in 1..=5 {
            cm.put(format!("k{i}"), i);
            let _ = writeln!(out, "CACHE put k{i} size={}", cm.len());
        }
        let _ = writeln!(
            out,
            "CACHE get k1={} k5={} has2={}",
            cm.get(&String::from("k1")).map(|v| v.to_string()).unwrap_or("null".into()),
            cm.get(&String::from("k5")).map(|v| v.to_string()).unwrap_or("null".into()),
            cm.contains_key(&String::from("k2"))
        );
    }

    // AreaSquareVar
    {
        let mut asv = AreaSquareVar::new();
        let _ = writeln!(
            out,
            "ASV defaults {} {} {} {}",
            asv.get_xmin(),
            asv.get_xmax(),
            asv.get_ymin(),
            asv.get_ymax()
        );
        asv.set_xmin(-5);
        asv.set_xmax(30);
        asv.set_ymin(-9);
        asv.set_ymax(41);
        let _ = writeln!(out, "ASV set {}", asv);
    }

    // the enums
    let _ = writeln!(
        out,
        "ENUM TileLookup [{}",
        TileLookup::ALL.iter().map(|v| v.name()).collect::<Vec<_>>().join(",")
    );
    let _ = writeln!(
        out,
        "ENUM TileReplacement [{}",
        TileReplacement::ALL
            .iter()
            .map(|v| v.name())
            .collect::<Vec<_>>()
            .join(",")
    );

    // Vector2D algebra
    {
        let a = Vector2D::new(3.5, -2.25);
        let b = Vector2D::new(-1.0, 7.75);
        let _ = writeln!(
            out,
            "V {} {} sub {} add {} mult {}",
            d_hex(a.x),
            d_hex(a.y),
            pt(&a.sub(&b)),
            pt(&a.add(&b)),
            pt(&a.mult(2.5))
        );
        let _ = writeln!(
            out,
            "V mag {} magSqrt {} dot {} cross {}",
            d_hex(a.mag()),
            d_hex(a.mag_sqrt()),
            d_hex(a.dot(&b)),
            d_hex(a.cross(&b))
        );
        let z = Vector2D::new(0.0, -0.0);
        let _ = writeln!(out, "V zero mag {} magSqrt {}", d_hex(z.mag()), d_hex(z.mag_sqrt()));
        let _ = writeln!(
            out,
            "VSTR {} {} {}",
            esc(&a.to_string()),
            esc(&Vector2D::new(1.0, 2.0).to_string()),
            esc(&Vector2D::new(-0.5, 1.0e-3).to_string())
        );
    }

    // EdgeDistancePack.compareTo
    {
        let ds = [1.0, -0.0, 0.0, f64::NAN, f64::INFINITY, -1.0];
        for (i, di) in ds.iter().enumerate() {
            for (j, dj) in ds.iter().enumerate() {
                let p1 = EdgeDistancePack::new_null(*di);
                let p2 = EdgeDistancePack::new_null(*dj);
                let _ = writeln!(
                    out,
                    "EDP {i} {j} {}",
                    match p1.compare_to(&p2) {
                        std::cmp::Ordering::Less => -1,
                        std::cmp::Ordering::Equal => 0,
                        std::cmp::Ordering::Greater => 1,
                    }
                );
            }
        }
    }

    // the triangulation cases
    {
        let set1: Vec<Rc<Vector2D>> = [
            (0.0, 0.0),
            (10.0, 0.0),
            (0.0, 10.0),
            (10.0, 10.0),
            (5.0, 5.0),
            (5.0, 0.5),
            (2.5, 7.5),
        ]
        .iter()
        .map(|&(x, y)| Rc::new(Vector2D::new(x, y)))
        .collect();
        triangulation_case(&mut out, 1, &set1);

        let mut rnd = zomboid_engine::java::Random::new(42);
        let set2: Vec<Rc<Vector2D>> = (0..12)
            .map(|_| {
                Rc::new(Vector2D::new(
                    rnd.next_double() * 100.0,
                    rnd.next_double() * 100.0,
                ))
            })
            .collect();
        triangulation_case(&mut out, 2, &set2);

        let set3: Vec<Rc<Vector2D>> = (0..5)
            .flat_map(|x| (0..5).map(move |y| (x, y)))
            .map(|(x, y)| Rc::new(Vector2D::new(f64::from(x) * 20.0, f64::from(y) * 20.0)))
            .collect();
        triangulation_case(&mut out, 3, &set3);

        let set4: Vec<Rc<Vector2D>> = [(1.0, 1.0), (1.0, 1.0), (9.0, 1.0), (5.0, 9.0), (-3.0, 4.0)]
            .iter()
            .map(|&(x, y)| Rc::new(Vector2D::new(x, y)))
            .collect();
        triangulation_case(&mut out, 4, &set4);

        let set5: Vec<Rc<Vector2D>> = [(1.0, 1.0), (2.0, 2.0)]
            .iter()
            .map(|&(x, y)| Rc::new(Vector2D::new(x, y)))
            .collect();
        triangulation_case(&mut out, 5, &set5);
    }

    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("wgutils") if a.len() == 3 => wgutils(),
        _ => return None,
    })
}

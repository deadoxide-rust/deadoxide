//! Oracle case `mapclipper` (tests/original_probe/ClipperProbe.java): the same polygons through the ported Clipper.
use std::fmt::Write;

use zomboid_engine::java::Random;
use zomboid_engine::zombie::vehicles::clipper::Clipper;

const BB: usize = 1 << 20;

fn floats(out: &mut String, v: &[f32]) {
    for f in v {
        let _ = write!(out, " {:x}", f.to_bits());
    }
}

fn dump(out: &mut String, c: &mut Clipper, ct: i32, delta: f64, jt: i32) -> Result<(), String> {
    let n = c.generate_polygons(ct, delta, jt)?;
    let _ = writeln!(out, "gen {ct} {:x} {jt} = {n}", delta.to_bits());
    let err = |e: zomboid_engine::zombie::vehicles::clipper::JavaException| e.0.to_string();
    for i in 0..n {
        let p = c.get_polygon(i, BB).map_err(err)?;
        let _ = write!(out, " p {}", p.len() / 2);
        floats(out, &p);
        let t = c.triangulate(i, BB).map_err(err)?;
        let _ = write!(out, "\n t {}", t.len() / 2);
        floats(out, &t);
        let (points, indices) = c.triangulate2(i, BB).map_err(err)?;
        let _ = write!(out, "\n t2 {}", indices.len());
        if indices.len() >= 3 {
            let _ = write!(out, " {}", points.len() / 2);
            floats(out, &points);
            for k in indices {
                let _ = write!(out, " {k}");
            }
        }
        out.push('\n');
    }
    Ok(())
}

/// ClipperProbe.SHAPES: the first float of a path is its kind (0 subject, 1 clip, 2 open subject).
const SHAPES: &[&[&[f32]]] = &[
    &[&[0., 0., 0., 10., 0., 10., 10., 0., 10.]],
    &[&[0., 0., 0., 0., 10., 10., 10., 10., 0.]],
    &[&[
        0., 0., 0., 10., 0., 10., 10., 8., 10., 8., 2., 2., 2., 2., 10., 0., 10.,
    ]],
    &[
        &[0., 0., 0., 10., 0., 10., 10., 0., 10.],
        &[1., 3., 3., 7., 3., 7., 7., 3., 7.],
    ],
    &[
        &[0., 0., 0., 20., 0., 20., 20., 0., 20.],
        &[1., 2., 2., 18., 2., 18., 18., 2., 18.],
        &[0., 5., 5., 15., 5., 15., 15., 5., 15.],
    ],
    &[&[0., 0., 0., 10., 10., 10., 0., 0., 10.]],
    &[
        &[0., 0., 0., 10., 0., 10., 10., 0., 10.],
        &[0., 10.001, 0., 20., 0., 20., 10., 10.001, 10.],
    ],
    &[
        &[0., 0., 0., 10., 0., 10., 10., 0., 10.],
        &[0., 10., 10., 20., 10., 20., 20., 10., 20.],
    ],
    &[
        &[0., 0., 0., 10., 0., 10., 10., 0., 10.],
        &[0., 5., 5., 15., 5., 15., 15., 5., 15.],
        &[1., 8., -2., 12., -2., 12., 12., 8., 12.],
    ],
    &[&[
        0., 1.5, 2.25, 200.125, 3.5, 201., 6.75, 90., 5.5, 40.3, 80.7, 36.1, 81.2, 86., 4.2, 2., 5.,
    ]],
    &[&[0., 0., 0., 100., 1., 0., 2.]],
    &[&[0., 0., 0., 100., 20., 0., 40.]],
    &[&[
        0., 0., 0., 5., 0., 10., 0., 10., 10., 5., 10., 0., 10., 0., 5.,
    ]],
    &[&[0., 0., 0., 0.004, 0., 0.004, 0.004, 0., 0.004]],
    &[
        &[0., 0., 0., 256., 0., 256., 256., 0., 256.],
        &[
            1., -768., -768., 1024., -768., 1024., 1024., -768., 1024., -768., 0., 0., 0., 0.,
            256., 256., 256., 256., 0., -768., 0.,
        ],
    ],
    &[
        &[2., -5., 5., 15., 5., 15., 20.],
        &[1., 0., 0., 10., 0., 10., 10., 0., 10.],
    ],
    &[&[2., 0., 0., 30., 0.], &[0., 40., 0., 50., 0., 50., 10.]],
];

const DELTAS: [f64; 17] = [
    0.0, 1.0, 1.0, 2.0, 4.0, 4.0, 6.0, -0.5, -4.0, 0.0004, 0.0005, 0.0025, 0.0035, -0.0025, 0.0125,
    100.0, -100.0,
];

fn pairs(p: &[f32]) -> Vec<(f32, f32)> {
    p.as_chunks::<2>().0.iter().map(|p| (p[0], p[1])).collect()
}

fn coord(r: &mut Random, mode: i32) -> f32 {
    match mode {
        0 => r.next_int_bound(12) as f32,
        1 => r.next_int_bound(2048) as f32 / 8.0,
        _ => r.next_float() * 300.0 - 20.0,
    }
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    (a.get(1)? == "mapclipper").then(run)
}

fn run() -> Result<String, String> {
    let mut out = String::new();
    let mut c = Clipper::new();
    for (s, shape) in SHAPES.iter().enumerate() {
        c.clear();
        let _ = writeln!(out, "shape {s}");
        for path in *shape {
            c.add_path(&pairs(&path[1..]), path[0] == 1.0, path[0] != 2.0);
        }
        for ct in 0..=4 {
            dump(&mut out, &mut c, ct, 0.0, 0)?;
        }
        for jt in 0..=3 {
            for delta in DELTAS {
                dump(&mut out, &mut c, 3, delta, jt)?;
            }
        }
    }
    let deltas = [
        0.0, 0.0, 0.0025, 0.7, 1.0, 2.0, 4.0, 6.0, -0.3, -1.0, -3.0, 25.0,
    ];
    let mut r = Random::new(12345);
    for case in 0..1500 {
        c.clear();
        let _ = writeln!(out, "random {case}");
        let mode = r.next_int_bound(3);
        let paths = 1 + r.next_int_bound(4);
        for i in 0..paths {
            let kind = if i == 0 { 0 } else { r.next_int_bound(8) };
            let len = 2 * (3 + r.next_int_bound(7));
            let p = if r.next_int_bound(3) == 0 {
                let x = coord(&mut r, mode);
                let y = coord(&mut r, mode);
                let w = 1.0 + coord(&mut r, mode) / 2.0;
                let h = 1.0 + coord(&mut r, mode) / 2.0;
                vec![x, y, x + w, y, x + w, y + h, x, y + h]
            } else {
                (0..len).map(|_| coord(&mut r, mode)).collect()
            };
            c.add_path(&pairs(&p), (1..=4).contains(&kind), kind != 7);
        }
        let ct = if r.next_int_bound(4) == 0 {
            1 + r.next_int_bound(4)
        } else {
            3
        };
        let delta = deltas[r.next_int_bound(deltas.len() as i32) as usize];
        let jt = r.next_int_bound(4);
        dump(&mut out, &mut c, ct, delta, jt)?;
    }
    Ok(out)
}

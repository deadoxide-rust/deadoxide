//! pz-dump animatedtexture: pairs with tests/original_probe/AnimatedTextureProbe.java (see its header for the format).
//! The ImageData APNG decode of the three loading-screen files and of three synthetic APNGs (built here with the same
//! bytes as the probe's), then AnimatedTexture.render's frame selection over a fixed sequence of render times.

use std::fmt::Write as _;
use std::path::Path;
use zomboid_engine::java;
use zomboid_engine::zombie::core::textures::animated_texture::{
    AnimatedTexture, AnimatedTextureId,
};
use zomboid_engine::zombie::core::textures::image_data::ImageData;

const START: i64 = 1_000_000;
const DELTAS: [i64; 45] = [
    0, 16, 16, 17, 33, 100, 250, 500, 999, 1001, 20, 20, 20, 20, 2500, 7, 7, 7, 40, 40, 40, 40, 40,
    40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 1, 1, 1, 1, 1,
];
/// {w, h, x, y, dispose, blend} of the synthetic frames
const SYNTH: [[u32; 6]; 4] = [
    [5, 3, 0, 0, 0, 0],
    [3, 2, 1, 1, 1, 1],
    [2, 2, 2, 0, 2, 0],
    [4, 3, 0, 0, 0, 1],
];

fn be(v: u32) -> [u8; 4] {
    v.to_be_bytes()
}

fn chunk(o: &mut Vec<u8>, ty: &[u8; 4], data: &[u8]) {
    o.extend_from_slice(&be(data.len() as u32));
    o.extend_from_slice(ty);
    o.extend_from_slice(data);
    let mut c = ty.to_vec();
    c.extend_from_slice(data);
    o.extend_from_slice(&be(java::crc32(&c)));
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &d in data {
        a = (a + u32::from(d)) % 65521;
        b = (b + a) % 65521;
    }
    b << 16 | a
}

/// A zlib stream of stored (uncompressed) deflate blocks.
fn zlib_stored(raw: &[u8]) -> Vec<u8> {
    let mut o = vec![0x78, 0x01];
    let mut pos = 0;
    loop {
        let n = (raw.len() - pos).min(65535);
        let last = pos + n >= raw.len();
        o.push(u8::from(last));
        o.extend_from_slice(&(n as u16).to_le_bytes());
        o.extend_from_slice(&(!(n as u16)).to_le_bytes());
        o.extend_from_slice(&raw[pos..pos + n]);
        pos += n;
        if pos >= raw.len() {
            break;
        }
    }
    o.extend_from_slice(&be(adler32(raw)));
    o
}

fn rows(f: u32, w: u32, h: u32) -> Vec<u8> {
    let mut raw = Vec::new();
    for y in 0..h {
        raw.push(0);
        for x in 0..w {
            raw.push((f * 53 + x * 29 + y * 11) as u8);
            raw.push((x * 71 + y * 37 + f * 5) as u8);
            raw.push((x * 13 + y * 101 + f * 77) as u8);
            raw.push((((x + y * 3 + f) % 4) * 85) as u8);
        }
    }
    raw
}

fn synthetic(num: u16, den: u16) -> Vec<u8> {
    let mut o = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10];
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&be(5));
    ihdr.extend_from_slice(&be(3));
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(&mut o, b"IHDR", &ihdr);
    let mut actl = Vec::new();
    actl.extend_from_slice(&be(SYNTH.len() as u32));
    actl.extend_from_slice(&be(0));
    chunk(&mut o, b"acTL", &actl);
    let mut seq = 0;
    for (f, s) in SYNTH.iter().enumerate() {
        let mut fctl = Vec::new();
        fctl.extend_from_slice(&be(seq));
        seq += 1;
        for v in &s[..4] {
            fctl.extend_from_slice(&be(*v));
        }
        fctl.extend_from_slice(&num.to_be_bytes());
        fctl.extend_from_slice(&den.to_be_bytes());
        fctl.extend_from_slice(&[s[4] as u8, s[5] as u8]);
        chunk(&mut o, b"fcTL", &fctl);
        let z = zlib_stored(&rows(f as u32, s[0], s[1]));
        if f == 0 {
            chunk(&mut o, b"IDAT", &z);
        } else {
            let mut fd = be(seq).to_vec();
            seq += 1;
            fd.extend_from_slice(&z);
            chunk(&mut o, b"fdAT", &fd);
        }
    }
    chunk(&mut o, b"IEND", &[]);
    o
}

fn file(sb: &mut String, name: &str, bytes: &[u8]) {
    let _ = write!(sb, "file {name}");
    let mut d = match ImageData::from_png(bytes) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("{name}: {e}");
            sb.push_str(" ERROR\n");
            return;
        }
    };
    let _ = writeln!(
        sb,
        " {} {} {} {} {}",
        d.width,
        d.height,
        d.width_hw,
        d.height_hw,
        d.frames.len()
    );
    for (i, f) in d.frames.iter().enumerate() {
        let a = &f.apng_frame;
        let _ = writeln!(
            sb,
            "frame {i} {} {} {} {} {} {} {} {} {} {:x}",
            a.sequence_number,
            a.width,
            a.height,
            a.x_offset,
            a.y_offset,
            a.delay_num,
            a.delay_den,
            a.dispose_op,
            a.blend_op,
            java::crc32(&f.data)
        );
    }
    let mut id = AnimatedTextureId::new(name);
    id.set_image_data(&mut d);
    let mut at = AnimatedTexture::new(id);
    let mut time = START;
    for delta in DELTAS {
        time += delta;
        let _ = writeln!(sb, "render {time}");
        at.render(
            time,
            [10, 20, 196, 217],
            [1.0, 1.0, 1.0, 0.66],
            &mut |t, [x, y, w, h], [r, g, b, a]| {
                let _ = writeln!(
                    sb,
                    "draw {} {x} {y} {w} {h} {r:.2} {g:.2} {b:.2} {a:.2}",
                    t.borrow().name
                );
            },
        );
        let _ = writeln!(sb, "next {}", at.frame_number());
    }
}

fn animatedtexture(root: &Path) -> Result<String, String> {
    let mut sb = String::new();
    for n in ["MaleWalk2.png", "MaleSprint06.png", "MaleDoor.png"] {
        let path = format!("media/ui/Progress/{n}");
        let file_path = root.join(&path);
        let bytes =
            std::fs::read(&file_path).map_err(|e| format!("{}: {e}", file_path.display()))?;
        file(&mut sb, &path, &bytes);
    }
    file(&mut sb, "synthetic/delay-3-100.png", &synthetic(3, 100));
    file(&mut sb, "synthetic/delay-0-100.png", &synthetic(0, 100));
    file(&mut sb, "synthetic/delay-5-0.png", &synthetic(5, 0));
    Ok(sb)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("animatedtexture") if a.len() == 4 => animatedtexture(Path::new(&a[2])),
        _ => return None,
    })
}

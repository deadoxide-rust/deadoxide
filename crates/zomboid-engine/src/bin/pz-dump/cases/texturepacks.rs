//! pz-dump texturepacks, texturepacks-all: moved out of pz-dump.rs unchanged (see `route` for the arms).

use std::fmt::Write as _;
use std::path::Path;
use zomboid_engine::java;

/// One decoded image as TexturePacksProbe prints it: size, power-of-two size, CRC32 of the w x h RGBA pixels and the
/// mask (cells set, CRC32 of the 0/1 cells row by row).
fn texture_line(sb: &mut String, tag: &str, name: &str, bytes: &[u8]) {
    use zomboid_engine::zombie::core::textures::image_data::ImageData;
    let _ = write!(sb, "{tag} {name}");
    match ImageData::from_png_mask(bytes, true) {
        Ok(d) => {
            let (w, h, whw) = (d.width as usize, d.height as usize, d.width_hw as usize);
            let mut rows = Vec::with_capacity(w * h * 4);
            for y in 0..h {
                rows.extend_from_slice(&d.data[y * whw * 4..y * whw * 4 + w * 4]);
            }
            let _ = write!(
                sb,
                " {} {} {} {} {:x}",
                d.width,
                d.height,
                d.width_hw,
                d.height_hw,
                java::crc32(&rows)
            );
            match &d.mask {
                None => sb.push_str(" -"),
                Some(m) => {
                    let cells: Vec<u8> = m.iter().map(|&v| v as u8).collect();
                    let set = m.iter().filter(|&&v| v).count();
                    let _ = write!(sb, " {set} {:x}", java::crc32(&cells));
                }
            }
        }
        Err(e) => {
            eprintln!("{tag} {name}: {e}");
            sb.push_str(" ERROR");
        }
    }
    sb.push('\n');
}

/// Pairs with TexturePacksProbe.java: every media/texturepacks/*.pack through TexturePackDevice.initMetaData, the
/// pages of the packs named in `decode` ("all" or a comma list) decoded as FileTask_LoadPackImage decodes them, then
/// every .png under `png_dir` as FileTask_LoadImageData decodes it.
fn texturepacks(root: &Path, decode: &str, png_dir: &str) -> Result<String, String> {
    use zomboid_engine::zombie::file_system::texture_pack_device::TexturePackDevice;
    let all = decode == "all";
    let wanted: std::collections::HashSet<&str> = decode.split(',').collect();
    let pack_dir = root.join("media/texturepacks");
    let mut packs: Vec<String> = std::fs::read_dir(&pack_dir)
        .map_err(|e| format!("{}: {e}", pack_dir.display()))?
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| {
            e.file_name()
                .to_str()?
                .strip_suffix(".pack")
                .map(str::to_string)
        })
        .collect();
    packs.sort_by(|a, b| java::string_compare_to(a, b));
    let mut sb = String::new();
    for name in &packs {
        let p = pack_dir.join(format!("{name}.pack"));
        let bytes = std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        let d = match TexturePackDevice::init_meta_data(name, &bytes) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("{name}: {e}");
                let _ = writeln!(sb, "P {name} ERROR");
                continue;
            }
        };
        if d.end as usize != bytes.len() {
            eprintln!("{name}: read to {} of {}", d.end, bytes.len());
        }
        let _ = writeln!(
            sb,
            "P {name} {} {} {}",
            d.version,
            d.pages.len(),
            d.submap.len()
        );
        for page in &d.pages {
            let _ = writeln!(
                sb,
                "G {} {} {} {}",
                page.name,
                page.has_alpha as u8,
                page.png_start,
                page.sub.len()
            );
            for s in &page.sub {
                let _ = writeln!(
                    sb,
                    "S {} {} {} {} {} {} {} {} {}",
                    s.name, s.x, s.y, s.w, s.h, s.ox, s.oy, s.fx, s.fy
                );
            }
            if all || wanted.contains(name.as_str()) {
                let stream = d.create_stream(&bytes, &page.name).unwrap_or(&[]);
                texture_line(&mut sb, "I", &page.name, stream);
            }
        }
    }
    let base = root.join(png_dir);
    let mut pngs = Vec::new();
    let mut stack = vec![(base.clone(), String::new())];
    while let Some((dir, rel)) = stack.pop() {
        for e in std::fs::read_dir(&dir)
            .map_err(|e| format!("{}: {e}", dir.display()))?
            .flatten()
        {
            let n = e.file_name().to_string_lossy().into_owned();
            let r = if rel.is_empty() {
                n.clone()
            } else {
                format!("{rel}/{n}")
            };
            if e.path().is_dir() {
                stack.push((e.path(), r));
            } else if n.ends_with(".png") {
                pngs.push(r);
            }
        }
    }
    pngs.sort_by(|a, b| java::string_compare_to(a, b));
    for r in &pngs {
        let p = base.join(r);
        let bytes = std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        texture_line(&mut sb, "F", r, &bytes);
    }
    Ok(sb)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("texturepacks" | "texturepacks-all") if a.len() == 6 => {
            texturepacks(Path::new(&a[2]), &a[4], &a[5])
        }
        _ => return None,
    })
}

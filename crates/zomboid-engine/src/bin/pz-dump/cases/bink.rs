//! pz-dump bink: moved out of pz-dump.rs unchanged (see `route` for the arms).

use std::fmt::Write as _;
use std::path::Path;

/// A video decoded by the port (pairs with BinkProbe.java): per frame the RGBA buffer
/// `BinkVideo::GetCurrentFrame` hands VideoTexture, its size and FNV-1a 64 digest, and `isEndOfVideo` after the
/// frame (true on the last one). The SDK tables come from the player's `bink2w64.dll or natives/libbink64.so`.
pub fn bink(root: &Path, video: &str, frames: &str) -> Result<String, String> {
    use zomboid_engine::native::bink::video::{BinkTables, BinkVideo};
    use zomboid_engine::native::bink::BinkFile;
    let read =
        |p: std::path::PathBuf| std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()));
    let lib = read(root.join(zomboid_engine::native::bink::video::SDK_PATH))?;
    let b = read(root.join(video))?;
    let f = BinkFile::parse(&b)?;
    let n: usize = frames.parse().map_err(|e| format!("frames: {e}"))?;
    let mut v = BinkVideo::new(
        BinkTables::from_sdk(&lib)?,
        f.header.width as usize,
        f.header.height as usize,
    );
    let mut out = String::from("open 1\n");
    // past the last frame BinkNextFrame goes back to frame 0 (measured: frames 1800-1802 equal 0-2)
    for (i, p) in f.frames.iter().cycle().take(n).enumerate() {
        let pkt = b
            .get(p.offset as usize..(p.offset + p.len) as usize)
            .ok_or("bink: packet past the file")?;
        v.decode_frame(f.video_packet(pkt)?).map_err(|e| format!("frame {i}: {e}"))?;
        let px = v.rgba();
        let h = px.iter().fold(0xcbf29ce484222325u64, |h, &x| {
            (h ^ x as u64).wrapping_mul(0x100000001b3)
        });
        let end = (i + 1) % f.frames.len() == 0;
        let _ = writeln!(out, "frame {i} size={} fnv={h:016x} end={end}", px.len());
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("bink" | "binktown" | "binkmode" | "binkguide") if a.len() == 5 => bink(Path::new(&a[2]), &a[3], &a[4]),
        _ => return None,
    })
}

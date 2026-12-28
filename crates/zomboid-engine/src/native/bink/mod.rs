//! Bink 1 video, what the game's RAD SDK (`natives/libBink2x64.so`, called through `libbink64.so` by
//! zombie.core.textures.VideoTexture) decodes for the main menu's background. Written from the public format
//! description (MultimediaWiki "Bink Container"), not from the SDK; checked against the SDK with `BinkProbe`.
//! So far: the container (header and frame index). Not ported: the video bitstream.

pub mod video;

/// The 44-byte file header (little-endian).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinkHeader {
    /// The revision letter after "BIK" (b, d, f, g, h, i)
    pub revision: u8,
    /// The file size not counting the first 8 bytes
    pub file_size: u32,
    pub frames: u32,
    pub largest_frame: u32,
    pub width: u32,
    pub height: u32,
    pub fps_dividend: u32,
    pub fps_divider: u32,
    /// Bits 28-31 scaling, bit 20 alpha plane, bit 17 grayscale
    pub video_flags: u32,
    pub audio_tracks: u32,
}

/// One frame's packet: its absolute offset and length in the file, and the keyframe flag (bit 0 of its index entry).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FramePacket {
    pub offset: u32,
    pub len: u32,
    pub keyframe: bool,
}

/// A Bink 1 file: its header and the frame index.
#[derive(Debug)]
pub struct BinkFile {
    pub header: BinkHeader,
    pub frames: Vec<FramePacket>,
}

fn u32_at(b: &[u8], p: usize) -> Result<u32, String> {
    b.get(p..p + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| format!("bink: truncated at {p}"))
}

impl BinkFile {
    /// The header, the audio track headers (4 + 4 + 4 bytes per track, skipped) and the `frames + 1` index entries
    /// (absolute offsets; a frame's length is the next offset minus its own).
    pub fn parse(b: &[u8]) -> Result<BinkFile, String> {
        if b.get(0..3) != Some(b"BIK") {
            return Err("bink: not a Bink 1 file".into());
        }
        let header = BinkHeader {
            revision: b[3],
            file_size: u32_at(b, 4)?,
            frames: u32_at(b, 8)?,
            largest_frame: u32_at(b, 12)?,
            width: u32_at(b, 20)?,
            height: u32_at(b, 24)?,
            fps_dividend: u32_at(b, 28)?,
            fps_divider: u32_at(b, 32)?,
            video_flags: u32_at(b, 36)?,
            audio_tracks: u32_at(b, 40)?,
        };
        let index = 44 + 12 * header.audio_tracks as usize;
        let n = header.frames as usize;
        let mut frames = Vec::with_capacity(n);
        let mut cur = u32_at(b, index)?;
        for i in 0..n {
            let next = u32_at(b, index + 4 * (i + 1))?;
            let (start, end) = (cur & !1, next & !1);
            if end < start {
                return Err(format!("bink: frame {i} ends before it starts"));
            }
            frames.push(FramePacket {
                offset: start,
                len: end - start,
                keyframe: cur & 1 != 0,
            });
            cur = next;
        }
        Ok(BinkFile { header, frames })
    }

    /// The video part of a frame's packet: each audio track comes first, a u32 byte count and that many bytes.
    pub fn video_packet<'a>(&self, packet: &'a [u8]) -> Result<&'a [u8], String> {
        let mut rest = packet;
        for _ in 0..self.header.audio_tracks {
            let len = u32_at(rest, 0)? as usize;
            rest = rest
                .get(4..)
                .and_then(|r| r.get(len..))
                .ok_or("bink: audio runs past its packet")?;
        }
        Ok(rest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The menu video of the installed game: the index must tile the file exactly, from the end of the index to the
    /// header's own file size (+8), and its first frame is a keyframe.
    #[test]
    fn menu_video_index_tiles_the_file() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let Ok(b) = std::fs::read(root.join("media/videos/title_screen_background.bik")) else {
            eprintln!("SKIPPED: no game install next to the repo");
            return;
        };
        let f = BinkFile::parse(&b).expect("parse");
        assert_eq!(f.header.revision, b'i');
        assert_eq!(f.frames.len() as u32, f.header.frames);
        let index_end = 44 + 12 * f.header.audio_tracks + 4 * (f.header.frames + 1);
        assert_eq!(f.frames[0].offset, index_end);
        assert!(f.frames[0].keyframe);
        let last = f.frames.last().expect("frames");
        assert_eq!(last.offset + last.len, f.header.file_size + 8);
        assert_eq!(b.len() as u32, f.header.file_size + 8);
        assert!(f
            .frames
            .windows(2)
            .all(|w| w[0].offset + w[0].len == w[1].offset));
        assert!(f.frames.iter().all(|p| p.len <= f.header.largest_frame));
    }
}

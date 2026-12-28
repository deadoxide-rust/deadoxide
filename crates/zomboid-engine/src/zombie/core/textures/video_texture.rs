//! zombie.core.textures.VideoTexture over the port's Bink decoder (zomboid_engine::native::bink::video) instead of
//! the SDK's JNI natives: `getOrCreate`, `isValid`, `RenderFrame` and the texture it draws. The RGBA the natives hand
//! glTexImage2D is `rgba` (bit-exact with the SDK: `sh tools/oracle.sh bink`); a renderer uploads it as the TextureID
//! named by the texture's `data_path`. As `processFrameAsync` does, a thread decodes one frame ahead; it reads each
//! frame from the file as it comes (the videos are up to 87 MB).
use std::cell::RefCell;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};

use crate::native::bink::video::{BinkTables, BinkVideo};
use crate::native::bink::BinkFile;
use crate::zombie::core::textures::texture::{Texture, TextureRef};

/// A gap between two calls after which the video goes on from where it was, instead of catching up.
const STOPPED_MS: i64 = 1000;

pub struct VideoTexture {
    /// The Texture part: `Texture(width, height, 0)` with xStart/yStart 0 and xEnd/yEnd 1; `data_path` is the file.
    pub texture: TextureRef,
    /// The size of a decoded frame
    pub size: (usize, usize),
    /// Asks for the frame that many frames on, into the buffer given
    ask: Sender<(usize, Vec<u8>)>,
    decoded: Receiver<Vec<u8>>,
    /// The number (from 0) of the frame asked for and not shown yet
    asked: Option<usize>,
    /// That frame, once decoded
    ahead: Option<Vec<u8>>,
    /// The buffer of the frame before the shown one
    spare: Vec<u8>,
    fps: (u32, u32),
    start_ms: Option<i64>,
    last_ms: i64,
    /// The RGBA of the last shown frame (`getCurrentFrameData`) and its number from 1 (0: none yet).
    pub rgba: Vec<u8>,
    pub serial: u64,
    /// Not the original's: show this frame and stay on it (repeatable screenshots against a capture of the real menu).
    pub hold: Option<usize>,
}

impl std::fmt::Debug for VideoTexture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VideoTexture")
            .field("path", &self.texture.borrow().data_path)
            .field("serial", &self.serial)
            .finish()
    }
}

/// The file's header, track headers and frame index.
fn read_index(file: &mut std::fs::File) -> Option<BinkFile> {
    let mut head = vec![0u8; 44];
    file.read_exact(&mut head).ok()?;
    let at = |p: usize| u32::from_le_bytes([head[p], head[p + 1], head[p + 2], head[p + 3]]) as u64;
    let rest = 12 * at(40) + 4 * (at(8) + 1);
    if &head[..3] != b"BIK" || rest > file.metadata().ok()?.len() {
        return None;
    }
    file.take(rest).read_to_end(&mut head).ok()?;
    BinkFile::parse(&head).ok()
}

/// The decoder's thread: until the video is dropped or a frame fails. BinkNextFrame after the last frame goes back to
/// frame 0 (measured, frames 1800-1802 of BinkProbe equal frames 0-2).
fn decode(
    mut file: std::fs::File,
    mut video: BinkVideo,
    index: BinkFile,
    asks: Receiver<(usize, Vec<u8>)>,
    done: Sender<Vec<u8>>,
) {
    let mut packet = Vec::new();
    let mut next = 0;
    for (count, mut rgba) in asks {
        for _ in 0..count {
            let p = index.frames[next];
            packet.resize(p.len as usize, 0);
            let read = file
                .seek(SeekFrom::Start(p.offset.into()))
                .and_then(|_| file.read_exact(&mut packet));
            let shown = read
                .map_err(|e| e.to_string())
                .and_then(|()| video.decode_frame(index.video_packet(&packet)?));
            if let Err(e) = shown {
                eprintln!("video frame {next}: {e}");
                return;
            }
            next = (next + 1) % index.frames.len();
        }
        video.rgba_into(&mut rgba);
        if done.send(rgba).is_err() {
            return;
        }
    }
}

impl VideoTexture {
    /// zombie.core.textures.VideoTexture.getOrCreate(String, int, int): `<root>/media/videos/<filename>` opened
    /// (`LoadVideoFile`; the SDK's tables from `<root>/bink2w64.dll or natives/libbink64.so`); `None` where the original logs "Unable
    /// to load video texture" and remembers the failure (the caller keeps that).
    pub fn get_or_create(
        root: &Path,
        filename: &str,
        width: i32,
        height: i32,
    ) -> Option<VideoTexture> {
        let path = root.join("media/videos").join(filename);
        let mut file = std::fs::File::open(&path).ok()?;
        let lib = std::fs::read(root.join(crate::native::bink::video::SDK_PATH)).ok()?;
        let f = read_index(&mut file).filter(|f| !f.frames.is_empty())?;
        let tables = BinkTables::from_sdk(&lib).ok()?;
        let size = (f.header.width as usize, f.header.height as usize);
        let fps = (f.header.fps_dividend, f.header.fps_divider.max(1));
        let video = BinkVideo::new(tables, size.0, size.1);
        let (ask, asks) = channel();
        let (done, decoded) = channel();
        std::thread::Builder::new()
            .name("video".into())
            .spawn(move || decode(file, video, f, asks, done))
            .ok()?;
        let texture = Texture {
            name: path.to_string_lossy().into_owned(),
            width,
            height,
            split_x: -1,
            split_y: -1,
            split_w: 0,
            split_h: 0,
            offset_x: 0,
            offset_y: 0,
            width_orig: width,
            height_orig: height,
            data_path: path.to_string_lossy().into_owned(),
            ready: true,
            x_start: 0.0,
            y_start: 0.0,
            x_end: 1.0,
            y_end: 1.0,
            width_hw: width,
            height_hw: height,
        };
        Some(VideoTexture {
            texture: Rc::new(RefCell::new(texture)),
            size,
            ask,
            decoded,
            asked: None,
            ahead: None,
            spare: Vec::new(),
            fps,
            start_ms: None,
            last_ms: 0,
            rgba: Vec::new(),
            serial: 0,
            hold: None,
        })
    }

    /// zombie.core.textures.VideoTexture.isValid: `binkId >= 0`, always for an opened video.
    pub fn is_valid(&self) -> bool {
        true
    }

    /// Asks the thread for frame `number`, which comes after the shown one.
    fn ask(&mut self, number: usize) {
        let count = number + 1 - self.serial as usize;
        if self
            .ask
            .send((count, std::mem::take(&mut self.spare)))
            .is_ok()
        {
            self.asked = Some(number);
        }
    }

    fn show(&mut self, number: usize, frame: Vec<u8>) {
        self.spare = std::mem::replace(&mut self.rgba, frame);
        self.serial = number as u64 + 1;
        self.asked = None;
    }

    /// zombie.core.textures.VideoTexture.RenderFrame. PLACEHOLDER: the SDK's pacing (isReadyForNewFrame,
    /// shouldSkipFrame) is not measured; here the frame due by the host clock since the first call (`fps` of the header)
    /// is shown, at most 4 frames after the one before. The first frame is waited for (processFrameAsyncWait).
    pub fn render_frame(&mut self, now_ms: i64) {
        if self.serial == 0 {
            let number = self.hold.unwrap_or(0);
            self.ask(number);
            if let Ok(frame) = self.decoded.recv() {
                self.show(number, frame);
            }
            (self.start_ms, self.last_ms) = (Some(now_ms), now_ms);
        }
        if self.hold.is_some() || self.serial == 0 {
            return;
        }
        let gap = now_ms - std::mem::replace(&mut self.last_ms, now_ms);
        let start = self.start_ms.get_or_insert(now_ms);
        if gap > STOPPED_MS {
            *start += gap;
        }
        let due = ((now_ms - *start).max(0) as u64 * self.fps.0 as u64 / (1000 * self.fps.1 as u64))
            as usize;
        if let Some(number) = self.asked {
            if self.ahead.is_none() {
                self.ahead = self.decoded.try_recv().ok();
            }
            if number <= due {
                if let Some(frame) = self.ahead.take() {
                    self.show(number, frame);
                }
            }
        }
        if self.asked.is_none() {
            let shown = self.serial as usize;
            self.ask((due + 1).clamp(shown, shown + 3));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A town's video as the map screen plays it: the frames go on with the clock and stand while nobody draws it.
    #[test]
    fn a_video_follows_the_clock_and_waits_while_hidden() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let Some(mut v) = VideoTexture::get_or_create(&root, "Muldraugh.bik", 1920, 1080) else {
            eprintln!("SKIPPED: no game install next to the repo");
            return;
        };
        v.render_frame(1000);
        assert_eq!((v.serial, v.rgba.len()), (1, 1920 * 1088 * 4));
        let first = v.rgba.clone();
        let mut now = 1000;
        while now < 1400 {
            now += 10;
            v.render_frame(now);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        // 25 frames a second: frame 10 is due after 400 ms, the decoder may be one or two behind
        assert!((8..=11).contains(&v.serial), "{}", v.serial);
        assert!(v.rgba != first);
        let shown = v.serial;
        v.render_frame(now + 60_000);
        assert!(v.serial <= shown + 1);
    }
}

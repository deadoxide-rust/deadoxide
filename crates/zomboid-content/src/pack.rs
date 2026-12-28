//! Texture packs (`media/texturepacks/*.pack`). Layout from bytes + TexturePackDevice control flow (build 25485521):
//! Optional header: "PZPK" + u32 version (0 or 1); absent = version 0. v0: raw PNG then 0xDEADBEEF marker; v1: u32 png_len then PNG.
//! u32 page_count; per page: str name, u32 entry_count, u32 has_alpha,
//! entry_count x { str name, i32 x,y,w,h, offx,offy, origw,origh }, then either a raw PNG (walked to IEND) or u32 0xDEADBEEF, u32 png_len, png bytes.
//! str = u32 len + bytes. All integers little-endian.
use std::ops::Range;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct SubTexture {
    pub name: Arc<str>,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub off_x: i32,
    pub off_y: i32,
    pub orig_w: i32,
    pub orig_h: i32,
}

#[derive(Debug)]
pub struct Page {
    pub name: String,
    pub has_alpha: bool,
    pub entries: Vec<SubTexture>,
    pub png: Range<usize>,
}

#[derive(Debug)]
pub enum PackError {
    Truncated(&'static str),
    BadMagic(usize, u32),
    NotPng(usize),
    Trailing(usize),
    Io(String),
}

type ReadAt = Box<dyn FnMut(usize, usize) -> std::io::Result<Vec<u8>>>;

/// A pack read piece by piece: its index first, then the pages asked for (Tiles2x.pack alone has 271 MB).
pub struct PackFile {
    len: usize,
    /// (offset, length) -> those bytes, fewer when the file ends first
    read: ReadAt,
}

impl From<Vec<u8>> for PackFile {
    fn from(b: Vec<u8>) -> Self {
        Self {
            len: b.len(),
            read: Box::new(move |at, n| {
                let at = at.min(b.len());
                Ok(b[at..at.saturating_add(n).min(b.len())].to_vec())
            }),
        }
    }
}

impl PackFile {
    pub fn open(path: &std::path::Path) -> std::io::Result<Self> {
        use std::io::{Read, Seek, SeekFrom};
        let mut file = std::fs::File::open(path)?;
        Ok(Self {
            len: file.metadata()?.len() as usize,
            read: Box::new(move |at, n| {
                file.seek(SeekFrom::Start(at as u64))?;
                let mut out = Vec::new();
                (&mut file).take(n as u64).read_to_end(&mut out)?;
                Ok(out)
            }),
        })
    }

    pub fn read(&mut self, range: Range<usize>) -> Result<Vec<u8>, PackError> {
        let out =
            (self.read)(range.start, range.len()).map_err(|e| PackError::Io(e.to_string()))?;
        if out.len() != range.len() {
            return Err(PackError::Truncated("range"));
        }
        Ok(out)
    }

    /// The pages of the pack; their pixels stay in the file.
    pub fn pages(&mut self) -> Result<Vec<Page>, PackError> {
        parse(R {
            file: self,
            window: Vec::new(),
            base: 0,
            p: 0,
        })
    }
}

/// Bytes read at once for the index: a page's names and rectangles are a few KB, then its PNG is skipped.
const WINDOW: usize = 32 * 1024;

struct R<'a> {
    file: &'a mut PackFile,
    window: Vec<u8>,
    base: usize,
    p: usize,
}
impl R<'_> {
    /// `n` bytes at `p`; None: past the end.
    fn get(&mut self, p: usize, n: usize) -> Result<Option<&[u8]>, PackError> {
        let Some(end) = p.checked_add(n).filter(|end| *end <= self.file.len) else {
            return Ok(None);
        };
        if p < self.base || end > self.base + self.window.len() {
            let n = n.max(WINDOW).min(self.file.len - p);
            self.window = self.file.read(p..p + n)?;
            self.base = p;
        }
        Ok(self.window.get(p - self.base..end - self.base))
    }
    fn u32(&mut self, w: &'static str) -> Result<u32, PackError> {
        let s = self.get(self.p, 4)?.ok_or(PackError::Truncated(w))?;
        let v = u32::from_le_bytes(s.try_into().unwrap());
        self.p += 4;
        Ok(v)
    }
    fn str(&mut self, w: &'static str) -> Result<String, PackError> {
        let n = self.u32(w)? as usize;
        let s = self.get(self.p, n)?.ok_or(PackError::Truncated(w))?;
        let s = String::from_utf8_lossy(s).into_owned();
        self.p += n;
        Ok(s)
    }
}

/// End offset of a PNG that starts at `start` (walks chunks to IEND).
fn png_end(r: &mut R<'_>, start: usize) -> Result<usize, PackError> {
    let mut p = start + 8;
    loop {
        let h = r.get(p, 8)?.ok_or(PackError::Truncated("png chunk"))?;
        let len = u32::from_be_bytes(h[..4].try_into().unwrap()) as usize;
        let last = &h[4..8] == b"IEND";
        p += 12 + len;
        if last {
            return Ok(p);
        }
    }
}

pub fn parse_pack(b: &[u8]) -> Result<Vec<Page>, PackError> {
    PackFile::from(b.to_vec()).pages()
}

fn parse(mut r: R<'_>) -> Result<Vec<Page>, PackError> {
    let mut version = 0;
    if r.get(0, 4)?.is_some_and(|b| b == b"PZPK") {
        r.p = 4;
        version = r.u32("version")?;
        if version > 1 {
            return Err(PackError::Truncated("unsupported PZPK version"));
        }
    }
    let pages = r.u32("page count")?;
    let mut out = Vec::new();
    for _ in 0..pages {
        let name = r.str("page name")?;
        let n = r.u32("entry count")?;
        let has_alpha = r.u32("alpha")? != 0;
        let mut entries = Vec::with_capacity(n as usize);
        for _ in 0..n {
            let name = r.str("entry name")?;
            let mut v = [0i32; 8];
            for x in &mut v {
                *x = r.u32("entry field")? as i32;
            }
            entries.push(SubTexture {
                name: name.into(),
                x: v[0],
                y: v[1],
                w: v[2],
                h: v[3],
                off_x: v[4],
                off_y: v[5],
                orig_w: v[6],
                orig_h: v[7],
            });
        }
        let (start, end) = if version >= 1 {
            let len = r.u32("png len")? as usize;
            (r.p, r.p + len)
        } else {
            let s = r.p;
            (s, png_end(&mut r, s)?)
        };
        if end > r.file.len {
            return Err(PackError::Truncated("png"));
        }
        let magic = [0x89, b'P', b'N', b'G'];
        if end < start + 4 || r.get(start, 4)?.is_none_or(|b| b != magic) {
            return Err(PackError::NotPng(start));
        }
        r.p = end;
        if r.get(r.p, 4)?
            .is_some_and(|b| b == 0xDEAD_BEEFu32.to_le_bytes())
        {
            r.p += 4;
        }
        out.push(Page {
            name,
            has_alpha,
            entries,
            png: start..end,
        });
    }
    if r.p != r.file.len {
        return Err(PackError::Trailing(r.file.len - r.p));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pack of `version` whose pages have more names and pixels than one window.
    fn pack(version: u32) -> (Vec<u8>, Vec<Vec<u8>>) {
        let int = |b: &mut Vec<u8>, n: u32| b.extend(n.to_le_bytes());
        let mut b = b"PZPK".to_vec();
        int(&mut b, version);
        int(&mut b, 3);
        let mut pngs = Vec::new();
        for page in 0..3u32 {
            let name = format!("page{page}");
            int(&mut b, name.len() as u32);
            b.extend(name.as_bytes());
            int(&mut b, 1500);
            int(&mut b, page & 1);
            for i in 0..1500u32 {
                let name = format!("tile_{page}_{i}");
                int(&mut b, name.len() as u32);
                b.extend(name.as_bytes());
                (0..8).for_each(|n| int(&mut b, i + n));
            }
            let mut png = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10];
            for (kind, len) in [(b"IDAT", 40_000 * page), (b"IDAT", 7), (b"IEND", 0)] {
                png.extend(len.to_be_bytes());
                png.extend(kind);
                png.resize(png.len() + len as usize + 4, page as u8);
            }
            if version == 1 {
                int(&mut b, png.len() as u32);
            }
            b.extend(&png);
            if version == 0 {
                int(&mut b, 0xDEAD_BEEF);
            }
            pngs.push(png);
        }
        (b, pngs)
    }

    #[test]
    fn a_pack_read_in_pieces_has_every_page() {
        for version in [0, 1] {
            let (bytes, pngs) = pack(version);
            let name = format!("zomboid-pack-{}-{version}", std::process::id());
            let path = std::env::temp_dir().join(name);
            std::fs::write(&path, &bytes).unwrap();
            let mut read = PackFile::open(&path).unwrap();
            let pages = read.pages().unwrap();
            assert_eq!(pages.len(), 3);
            for (n, (page, png)) in pages.iter().zip(&pngs).enumerate() {
                assert_eq!(page.name, format!("page{n}"));
                assert_eq!((page.has_alpha, page.entries.len()), (n == 1, 1500));
                let last = &page.entries[1499];
                assert_eq!(&*last.name, format!("tile_{n}_1499"));
                assert_eq!((last.x, last.orig_h), (1499, 1506));
                assert_eq!(&read.read(page.png.clone()).unwrap(), png);
            }
            drop(read);
            std::fs::remove_file(&path).unwrap();
            assert!(parse_pack(&bytes[..bytes.len() - 5]).is_err(), "cut short");
            let longer = [&bytes[..], &[0; 3]].concat();
            assert!(matches!(parse_pack(&longer), Err(PackError::Trailing(3))));
        }
    }
}

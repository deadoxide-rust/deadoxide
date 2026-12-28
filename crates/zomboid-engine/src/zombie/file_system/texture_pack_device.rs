//! zombie.fileSystem.TexturePackDevice: the table of contents of a `media/texturepacks/<name>.pack` (pages, their
//! sub-textures and where each page's PNG starts), read by `initMetaData`, and the stream `createStream` opens on a
//! page (`TexturePackInputStream`), which `FileTask_LoadPackImage` hands to `new ImageData(InputStream, mask)`.
//! The static readers are zombie.core.textures.TexturePackPage's (`readInt`, `readIntByte`, `ReadString`).

/// zombie.core.textures.TexturePackPage.SubTextureInfo: one sub-texture of a page (`fx`/`fy` are the original size).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubTextureInfo {
    pub w: i32,
    pub h: i32,
    pub x: i32,
    pub y: i32,
    pub ox: i32,
    pub oy: i32,
    pub fx: i32,
    pub fy: i32,
    pub name: String,
}

/// zombie.fileSystem.TexturePackDevice.Page
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub name: String,
    pub has_alpha: bool,
    pub png_start: i64,
    pub sub: Vec<SubTextureInfo>,
}

/// zombie.fileSystem.TexturePackDevice: `version` (-1 before `initMetaData`), the pages in file order and
/// `pagemap`/`submap` (name to the page's index and to (page index, sub index); a later name replaces an earlier one, as
/// `HashMap.put` does). `end` is the stream position after the last page (not a field of the original: the measure of
/// how much of the file the reader consumed).
#[derive(Clone, Debug, Default)]
pub struct TexturePackDevice {
    pub name: String,
    pub version: i32,
    pub pages: Vec<Page>,
    pub pagemap: std::collections::HashMap<String, usize>,
    pub submap: std::collections::HashMap<String, (usize, usize)>,
    pub end: i64,
}

/// TexturePackDevice.PositionInputStream over the file's bytes, with TexturePackPage's static `chl1..chl4` (the last four
/// bytes `readInt`/`readIntByte` saw), which `readIntByte` continues from.
struct PositionInputStream<'a> {
    b: &'a [u8],
    pos: usize,
    mark: usize,
    chl: [i32; 4],
}

impl PositionInputStream<'_> {
    /// java.io.InputStream.read: -1 at the end.
    fn read(&mut self) -> i32 {
        match self.b.get(self.pos) {
            Some(&c) => {
                self.pos += 1;
                c as i32
            }
            None => -1,
        }
    }

    /// zombie.core.textures.TexturePackPage.readInt(InputStream): little-endian; EOFException if any byte is missing.
    fn read_int(&mut self) -> Result<i32, String> {
        let ch1 = self.read();
        let ch2 = self.read();
        let ch3 = self.read();
        let ch4 = self.read();
        self.chl = [ch1, ch2, ch3, ch4];
        if (ch1 | ch2 | ch3 | ch4) < 0 {
            return Err("java.io.EOFException".into());
        }
        Ok(ch1
            .wrapping_shl(0)
            .wrapping_add(ch2 << 8)
            .wrapping_add(ch3 << 16)
            .wrapping_add(ch4.wrapping_shl(24)))
    }

    /// zombie.core.textures.TexturePackPage.readIntByte: the int made of the last three bytes seen and one new one.
    fn read_int_byte(&mut self) -> Result<i32, String> {
        let ch1 = self.chl[1];
        let ch2 = self.chl[2];
        let ch3 = self.chl[3];
        let ch4 = self.read();
        self.chl = [ch1, ch2, ch3, ch4];
        if (ch1 | ch2 | ch3 | ch4) < 0 {
            return Err("java.io.EOFException".into());
        }
        Ok(ch1
            .wrapping_shl(0)
            .wrapping_add(ch2.wrapping_shl(8))
            .wrapping_add(ch3.wrapping_shl(16))
            .wrapping_add(ch4.wrapping_shl(24)))
    }

    /// zombie.core.textures.TexturePackPage.ReadString: an int length, then that many bytes, each `(char) read()`
    /// (Latin-1; a byte past the end is `(char) -1`, U+FFFF).
    fn read_string(&mut self) -> Result<String, String> {
        let size = self.read_int()?;
        let mut v = String::new();
        for _ in 0..size {
            let c = self.read();
            v.push(char::from_u32(c as u16 as u32).unwrap_or('\u{FFFD}'));
        }
        Ok(v)
    }

    /// TexturePackDevice.skipInput: skips `length` bytes. At the end of the file the original's loop never ends
    /// (`skip` keeps returning 0); the port reports it instead.
    fn skip_input(&mut self, length: i64) -> Result<i64, String> {
        if length <= 0 {
            return Ok(0);
        }
        let left = (self.b.len() - self.pos) as i64;
        if left < length {
            return Err(format!(
                "skipInput past the end ({length} > {left}): the original loops forever"
            ));
        }
        self.pos += length as usize;
        Ok(length)
    }
}

impl TexturePackDevice {
    /// zombie.fileSystem.TexturePackDevice.initMetaData over the bytes of `<name>.pack`: the optional `PZPK` magic and
    /// version (1 only), the page count, then every page (`readPage`); `pages`, `pagemap` and `submap` filled in order.
    pub fn init_meta_data(name: &str, bytes: &[u8]) -> Result<TexturePackDevice, String> {
        let mut d = TexturePackDevice {
            name: name.to_string(),
            version: -1,
            ..Default::default()
        };
        let mut input = PositionInputStream {
            b: bytes,
            pos: 0,
            mark: 0,
            chl: [0; 4],
        };
        input.mark = input.pos;
        let m1 = input.read();
        let m2 = input.read();
        let m3 = input.read();
        let m4 = input.read();
        if m1 == 80 && m2 == 90 && m3 == 80 && m4 == 75 {
            d.version = input.read_int()?;
            // the original: `version < 1 || version > 1` (VERSION1..VERSION_LATEST)
            if d.version != 1 {
                return Err(format!(
                    "java.io.IOException: invalid .pack file version {}",
                    d.version
                ));
            }
        } else {
            input.pos = input.mark;
            d.version = 0;
        }
        let count = input.read_int()?;
        for _ in 0..count {
            let page = d.read_page(&mut input)?;
            let index = d.pages.len();
            d.pagemap.insert(page.name.clone(), index);
            for (s, sub) in page.sub.iter().enumerate() {
                d.submap.insert(sub.name.clone(), (index, s));
            }
            d.pages.push(page);
        }
        d.end = input.pos as i64;
        Ok(d)
    }

    /// zombie.fileSystem.TexturePackDevice.readPage: name, entry count, mask flag, the entries (name then x, y, w, h,
    /// ox, oy, fx, fy), `pngStart`, then the PNG skipped: by its length (version 1) or by scanning for 0xDEADBEEF
    /// (version 0).
    fn read_page(&self, input: &mut PositionInputStream) -> Result<Page, String> {
        let name = input.read_string()?;
        let num_entries = input.read_int()?;
        let b_mask = input.read_int()? != 0;
        let mut page = Page {
            name,
            has_alpha: b_mask,
            png_start: -1,
            sub: Vec::new(),
        };
        for _ in 0..num_entries {
            let entry_name = input.read_string()?;
            let a = input.read_int()?;
            let b = input.read_int()?;
            let c = input.read_int()?;
            let d = input.read_int()?;
            let e = input.read_int()?;
            let f = input.read_int()?;
            let g = input.read_int()?;
            let h = input.read_int()?;
            page.sub.push(SubTextureInfo {
                x: a,
                y: b,
                w: c,
                h: d,
                ox: e,
                oy: f,
                fx: g,
                fy: h,
                name: entry_name,
            });
        }
        page.png_start = input.pos as i64;
        if self.version == 0 {
            loop {
                let id = input.read_int_byte()?;
                if id == -559038737 {
                    break;
                }
            }
        } else {
            let id = input.read_int()?;
            input.skip_input(id as i64)?;
        }
        Ok(page)
    }

    /// zombie.fileSystem.TexturePackDevice.TexturePackInputStream: the bytes a page's stream yields, from `pngStart`
    /// (past the int length in version 1) to the end of the file, as the original's FileInputStream does. `None` is the
    /// FileNotFoundException of an unknown page.
    pub fn create_stream<'a>(&self, bytes: &'a [u8], page: &str) -> Option<&'a [u8]> {
        let p = &self.pages[*self.pagemap.get(page)?];
        let mut start = p.png_start as usize;
        if self.version >= 1 {
            start += 4;
        }
        bytes.get(start..)
    }

    /// zombie.fileSystem.TexturePackDevice.isAlpha
    pub fn is_alpha(&self, page: &str) -> Option<bool> {
        self.pagemap.get(page).map(|&i| self.pages[i].has_alpha)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put_int(b: &mut Vec<u8>, v: i32) {
        b.extend(v.to_le_bytes());
    }
    fn put_str(b: &mut Vec<u8>, s: &str) {
        put_int(b, s.len() as i32);
        b.extend(s.as_bytes());
    }

    #[test]
    fn version_1_and_version_0_pages() {
        let mut b = b"PZPK".to_vec();
        put_int(&mut b, 1);
        put_int(&mut b, 1);
        put_str(&mut b, "page");
        put_int(&mut b, 1);
        put_int(&mut b, 1);
        put_str(&mut b, "sub");
        for v in 1..=8 {
            put_int(&mut b, v);
        }
        let png_start = b.len() as i64;
        put_int(&mut b, 3);
        b.extend([7, 8, 9]);
        let d = TexturePackDevice::init_meta_data("t", &b).unwrap();
        assert_eq!(
            (d.version, d.pages.len(), d.pages[0].png_start, d.end),
            (1, 1, png_start, b.len() as i64)
        );
        assert_eq!((d.pages[0].sub[0].x, d.pages[0].sub[0].fy), (1, 8));
        assert_eq!(d.create_stream(&b, "page"), Some(&[7u8, 8, 9][..]));

        let mut b = Vec::new();
        put_int(&mut b, 1);
        put_str(&mut b, "p0");
        put_int(&mut b, 0);
        put_int(&mut b, 0);
        b.extend([1, 2, 0xEF, 0xBE, 0xAD, 0xDE, 5]);
        let d = TexturePackDevice::init_meta_data("t", &b).unwrap();
        assert_eq!((d.version, d.end), (0, b.len() as i64 - 1));
    }
}

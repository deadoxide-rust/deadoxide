//! zombie.radio.media.MediaData: one CD or tape the Lua registers, its texts (translation keys) and its lines.

/// zombie.radio.media.MediaData.MediaLineData
#[derive(Clone, Debug, PartialEq)]
pub struct MediaLineData {
    /// the translation key; also `getTextGuid`
    pub text: Option<String>,
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub codes: Option<String>,
}

impl MediaLineData {
    /// `MediaLineData(text, r, g, b, codes)`: black becomes white; `new Color(r, g, b)` does not clamp.
    pub fn new(text: Option<String>, r: f32, g: f32, b: f32, codes: Option<String>) -> Self {
        let (r, g, b) = if r == 0.0 && g == 0.0 && b == 0.0 {
            (1.0, 1.0, 1.0)
        } else {
            (r, g, b)
        };
        MediaLineData {
            text,
            r,
            g,
            b,
            codes,
        }
    }
}

/// zombie.radio.media.MediaData
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaData {
    pub id: String,
    pub item_display_name: Option<String>,
    pub title: Option<String>,
    pub subtitle: Option<String>,
    pub author: Option<String>,
    pub extra: Option<String>,
    pub index: i16,
    pub category: Option<String>,
    pub spawning: i32,
    pub lines: Vec<MediaLineData>,
}

impl MediaData {
    /// `getLine(index)`: null outside the list.
    pub fn get_line(&self, index: i32) -> Option<&MediaLineData> {
        self.lines.get(usize::try_from(index).ok()?)
    }

    /// `getMediaType()`: see `get_media_type_for_category`.
    pub fn get_media_type(&self) -> i8 {
        super::recorded_media::get_media_type_for_category(self.category.as_deref())
    }
}

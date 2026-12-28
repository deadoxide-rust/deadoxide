//! zombie.ChunkMapFilenames: the save's `map/<wx>/<wy>.bin` file names and the cache of the `<wx>` folders made.
//!
//! Ported: the fields and `clear`. Not ported: the constructor's directory listing and `getFilename`/`getDir`
//! (the chunk loader builds the paths in `iso_chunk_load`).
use std::collections::HashSet;
use std::path::PathBuf;

/// zombie.ChunkMapFilenames
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChunkMapFilenames {
    pub dir_file: Option<PathBuf>,
    pub cache_dir: Option<String>,
    pub wx_folders: HashSet<i32>,
}

impl ChunkMapFilenames {
    /// zombie.ChunkMapFilenames.clear
    pub fn clear(&mut self) {
        self.dir_file = None;
        self.cache_dir = None;
        self.wx_folders.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ChunkMapFilenames.clear (decompiled/zombie/ChunkMapFilenames.java): dirFile = null; cacheDir = null; wxFolders.clear()
    #[test]
    fn clear_empties_every_field() {
        let mut f = ChunkMapFilenames {
            dir_file: Some(PathBuf::from("map/x")),
            cache_dir: Some("cache".into()),
            wx_folders: HashSet::from([1, 2, 3]),
        };
        f.clear();
        assert_eq!(f, ChunkMapFilenames::default());
    }
}

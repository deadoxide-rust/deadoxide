//! The clips of the human skeleton as far as the animator's timing goes (each clip's name and duration, built with
//! `AnimationClip`): `media/anims_X/<animationDirectory>/**.X`,
//! each file read the way `ImportedSkeleton.processAnimation` reads an Assimp `aiAnimation`.
//!
//! The keyframes (bone poses) are read only on demand, by `with_keyframes`: the animator's state, its variables and the
//! random draws do not depend on them, the deferred (root) movement of a track does. A clip's keyframes come from
//! `FileTask_LoadAnimation.loadX` (the file imported with `MAKE_LEFT_HANDED | REMOVE_REDUNDANT_MATERIALS`, processed in
//! `AnimationOnly` mode skinned to the `Human` animation mesh's skeleton), once per file.
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use super::animation_clip::AnimationClip;
use crate::native::assimp;
use crate::zombie::core::skinnedmodel::model::jassimp::imported_skinned_mesh::ImportedSkinnedMesh;
use crate::zombie::core::skinnedmodel::model::jassimp::processed_ai_scene::{
    ProcessedAiScene, ProcessedAiSceneParams,
};
use crate::zombie::core::skinnedmodel::model::jassimp::LoadMode;
use crate::zombie::core::skinnedmodel::model::skinning_data::SkinningData;
use crate::zombie::zomboid_file_system::ZomboidFileSystem;

/// One `AnimationSet` of an `.X` file as Assimp's X importer hands it to `ImportedSkeleton.processAnimation`:
/// `aiAnimation.getName()`, `getDuration()` (ticks) and `getTicksPerSecond()`.
#[derive(Clone, Debug, PartialEq)]
pub struct XAnimation {
    pub name: String,
    pub duration_ticks: f64,
    pub ticks_per_second: f64,
}

#[derive(Debug, PartialEq)]
enum Tok {
    Open,
    Close,
    Word(String),
}

/// A DirectX text `.X` file's tokens: braces and words; `;` and `,` separate; `//` and `#` start a comment; a quoted
/// string is one word (as Assimp's XFileParser reads them).
fn tokenize(text: &str) -> Vec<Tok> {
    let b = text.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    while i < b.len() {
        let c = b[i];
        match c {
            b' ' | b'\t' | b'\r' | b'\n' | b';' | b',' => i += 1,
            b'#' => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'/') => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'{' => {
                out.push(Tok::Open);
                i += 1;
            }
            b'}' => {
                out.push(Tok::Close);
                i += 1;
            }
            b'"' => {
                let start = i + 1;
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += 1;
                }
                out.push(Tok::Word(
                    String::from_utf8_lossy(&b[start..i.min(b.len())]).into_owned(),
                ));
                i += 1;
            }
            _ => {
                let start = i;
                while i < b.len()
                    && !matches!(
                        b[i],
                        b' ' | b'\t' | b'\r' | b'\n' | b';' | b',' | b'{' | b'}'
                    )
                {
                    i += 1;
                }
                out.push(Tok::Word(
                    String::from_utf8_lossy(&b[start..i]).into_owned(),
                ));
            }
        }
    }
    out
}

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
}

impl Parser {
    fn skip_block(&mut self) -> Result<(), String> {
        // positioned after `{`
        let mut depth = 1usize;
        while depth > 0 {
            match self.toks.get(self.pos) {
                Some(Tok::Open) => depth += 1,
                Some(Tok::Close) => depth -= 1,
                Some(Tok::Word(_)) => {}
                None => return Err("X file: unexpected end of file in a block".into()),
            }
            self.pos += 1;
        }
        Ok(())
    }

    /// `kind [name] {` at the current position: the kind, the name (empty when none) and the position after `{`.
    fn head(&mut self) -> Result<Option<(String, String)>, String> {
        let Some(Tok::Word(kind)) = self.toks.get(self.pos) else {
            return match self.toks.get(self.pos) {
                None => Ok(None),
                Some(_) => Err("X file: a data object does not start with its type".into()),
            };
        };
        let kind = kind.clone();
        self.pos += 1;
        let mut name = String::new();
        if let Some(Tok::Word(n)) = self.toks.get(self.pos) {
            name = n.clone();
            self.pos += 1;
        }
        match self.toks.get(self.pos) {
            Some(Tok::Open) => {
                self.pos += 1;
                Ok(Some((kind, name)))
            }
            _ => Err(format!("X file: no '{{' after {kind} {name}")),
        }
    }

    fn number(&mut self) -> Result<f64, String> {
        match self.toks.get(self.pos) {
            Some(Tok::Word(w)) => {
                self.pos += 1;
                w.parse::<f64>()
                    .map_err(|_| format!("X file: {w:?} is not a number"))
            }
            _ => Err("X file: a number was expected".into()),
        }
    }

    /// An `AnimationKey` body (after `{`): `type; count; (time; n; values...)*`. Returns the key type and the last key's
    /// time (`None` for no key).
    fn animation_key(&mut self) -> Result<(i64, Option<f64>), String> {
        let key_type = self.number()? as i64;
        let count = self.number()? as usize;
        let mut last = None;
        for _ in 0..count {
            let time = self.number()?;
            let n = self.number()? as usize;
            for _ in 0..n {
                self.number()?;
            }
            last = Some(time);
        }
        match self.toks.get(self.pos) {
            Some(Tok::Close) => self.pos += 1,
            _ => return Err("X file: AnimationKey is not closed".into()),
        }
        Ok((key_type, last))
    }

    /// An `Animation` body (after `{`): the longest-lasting key sequence of the bone (XFileImporter::CreateAnimations:
    /// the matrix keys when there are any, else the rotation, scale and position keys).
    fn animation(&mut self) -> Result<f64, String> {
        let mut trafo: Option<f64> = None;
        let mut separate: Option<f64> = None;
        loop {
            match self.toks.get(self.pos) {
                Some(Tok::Close) => {
                    self.pos += 1;
                    break;
                }
                Some(Tok::Open) => {
                    // a reference to the animated frame: `{ Name }`
                    self.pos += 1;
                    self.skip_block()?;
                }
                Some(Tok::Word(_)) => {
                    let (kind, _) = self.head()?.ok_or("X file: unexpected end of file")?;
                    if kind == "AnimationKey" {
                        let (t, last) = self.animation_key()?;
                        if let Some(l) = last {
                            match t {
                                3 | 4 => trafo = Some(trafo.map_or(l, |x: f64| x.max(l))),
                                _ => separate = Some(separate.map_or(l, |x: f64| x.max(l))),
                            }
                        }
                    } else {
                        self.skip_block()?;
                    }
                }
                None => return Err("X file: unexpected end of file in Animation".into()),
            }
        }
        Ok(trafo.or(separate).unwrap_or(0.0))
    }
}

/// The animations of an `.X` file as Assimp's XFileImporter creates them (`aiAnimation`: name, duration = the last
/// key time over the file's animated bones, ticks per second from `AnimTicksPerSecond`).
pub fn read_x_animations(text: &str) -> Result<Vec<XAnimation>, String> {
    let body = text
        .get(16..)
        .ok_or("X file: shorter than its 16 byte header")?;
    if !text.starts_with("xof ") {
        return Err("X file: no xof header".into());
    }
    let mut p = Parser {
        toks: tokenize(body),
        pos: 0,
    };
    let mut ticks_per_second = 0.0f64;
    let mut sets: Vec<(String, f64)> = Vec::new();
    while let Some((kind, name)) = p.head()? {
        match kind.as_str() {
            "AnimTicksPerSecond" => {
                ticks_per_second = p.number()?;
                match p.toks.get(p.pos) {
                    Some(Tok::Close) => p.pos += 1,
                    _ => return Err("X file: AnimTicksPerSecond is not closed".into()),
                }
            }
            "AnimationSet" => {
                let mut duration = 0.0f64;
                loop {
                    match p.toks.get(p.pos) {
                        Some(Tok::Close) => {
                            p.pos += 1;
                            break;
                        }
                        Some(Tok::Word(_)) => {
                            let (k, _) = p.head()?.ok_or("X file: unexpected end of file")?;
                            if k == "Animation" {
                                duration = duration.max(p.animation()?);
                            } else {
                                p.skip_block()?;
                            }
                        }
                        _ => return Err("X file: unexpected token in AnimationSet".into()),
                    }
                }
                sets.push((name, duration));
            }
            _ => p.skip_block()?,
        }
    }
    Ok(sets
        .into_iter()
        .map(|(name, duration_ticks)| XAnimation {
            name,
            duration_ticks,
            ticks_per_second,
        })
        .collect())
}

/// ImportedSkeleton.processAnimation: the clip's name (the Assimp name after a '|', trimmed) and its duration
/// `(float) duration / (float) ticksPerSecond`.
pub fn clip_of(a: &XAnimation) -> AnimationClip {
    let mut name = a.name.as_str();
    if let Some(p) = name.find('|') {
        if p > 0 {
            name = &name[p + 1..];
        }
    }
    let duration = a.duration_ticks as f32;
    AnimationClip::new(
        duration / (a.ticks_per_second as f32),
        &[],
        crate::java::trim(name),
        false,
    )
}

/// The `animationClips` of the human skeleton's `SkinningData` (ModelManager: `animationsMesh Human` of
/// `media/scripts/generated/animations_meshes.txt` names the directories `Bob`, `Kate` and `Zombie`; each file's
/// animations are put in by name, a later one replacing an earlier of the same name).
#[derive(Clone, Debug, Default)]
pub struct AnimationClips {
    pub clips: HashMap<String, Rc<AnimationClip>>,
    /// The `.X` file each clip name is defined in.
    sources: HashMap<String, PathBuf>,
    /// The keyframe loader (`with_keyframes`); without it a clip is its name and duration only.
    loader: Option<Rc<KeyframeLoader>>,
}

/// The `Human` animation mesh's skeleton and the files' clips loaded so far.
#[derive(Debug)]
struct KeyframeLoader {
    skin: Arc<SkinningData>,
    /// Retain the normal-mesh import for the future renderer instead of importing Human twice.
    mesh: Option<ImportedSkinnedMesh>,
    files: RefCell<HashMap<PathBuf, HashMap<String, Rc<AnimationClip>>>>,
    /// The files `preload` imported that nothing has asked for yet.
    preloaded: Arc<Mutex<HashMap<PathBuf, FileClips>>>,
}

/// The clips of one animation file, by name.
type FileClips = HashMap<String, AnimationClip>;

/// FileTask_LoadAnimation.loadX: the clips of an animation file, numbered by `skin`'s bones.
fn import_clips(path: &Path, skin: &SkinningData) -> Result<FileClips, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let scene = assimp::import_file(&path.to_string_lossy(), &bytes, "anim")
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let mut params = ProcessedAiSceneParams::create(&scene);
    params.mode = LoadMode::AnimationOnly;
    params.skinned_to = Some(skin);
    let processed =
        ProcessedAiScene::process(&params).map_err(|e| format!("{}: {e}", path.display()))?;
    let skeleton = processed
        .skeleton
        .ok_or_else(|| format!("{}: no skeleton in the animation file", path.display()))?;
    Ok(skeleton
        .clips
        .iter()
        .map(|(key, clip)| (key.to_string(), clip.clone()))
        .collect())
}

impl AnimationClips {
    /// `skinningData.animationClips.get(name)`: the name and duration clip, whatever `with_keyframes` was told.
    pub fn get(&self, name: &str) -> Option<&Rc<AnimationClip>> {
        self.clips.get(name)
    }

    /// Whether `with_keyframes` was called: tracks then carry the deferred bone's keyframes.
    pub fn has_keyframes(&self) -> bool {
        self.loader.is_some()
    }

    /// The exact animation mesh skeleton used to number every full clip.
    /// None for a metadata-only clip library.
    pub fn skinning_data(&self) -> Option<&SkinningData> {
        self.loader.as_ref().map(|l| l.skin.as_ref())
    }

    /// Shared immutable skeleton identity for AnimationPlayer's pose lifetime. Cloning the
    /// library or this handle does not copy the skeleton or re-import the mesh.
    pub fn shared_skinning_data(&self) -> Option<Arc<SkinningData>> {
        self.loader.as_ref().map(|l| Arc::clone(&l.skin))
    }

    /// The skinned mesh already imported by with_keyframes, with the same bone indices as
    /// skinning_data(). None if the import did not contain skinned geometry.
    pub fn skinned_mesh(&self) -> Option<&ImportedSkinnedMesh> {
        self.loader.as_ref().and_then(|l| l.mesh.as_ref())
    }

    /// `skinningData.getBone(name).index`: the bone of the animation mesh's skeleton (`None` without keyframes loaded,
    /// or for a bone the skeleton does not have).
    pub fn bone_index(&self, name: &str) -> Option<i32> {
        self.loader
            .as_ref()
            .and_then(|l| l.skin.bone_indices.get(name).copied())
    }

    /// `skinningData.animationClips.get(name)` with its keyframes: the first request of a file imports it
    /// (`FileTask_LoadAnimation.loadX`). `Ok(None)` is a clip no file defines.
    pub fn get_full(&self, name: &str) -> Result<Option<Rc<AnimationClip>>, String> {
        let Some(loader) = &self.loader else {
            return Ok(self.clips.get(name).cloned());
        };
        let Some(path) = self.sources.get(name) else {
            return Ok(self.clips.get(name).cloned());
        };
        if !loader.files.borrow().contains_key(path) {
            let ready = loader
                .preloaded
                .lock()
                .ok()
                .and_then(|mut m| m.remove(path));
            let clips = match ready {
                Some(clips) => clips,
                None => import_clips(path, &loader.skin)?,
            };
            let by_name = clips.into_iter().map(|(k, c)| (k, Rc::new(c))).collect();
            loader.files.borrow_mut().insert(path.clone(), by_name);
        }
        let files = loader.files.borrow();
        Ok(files
            .get(path)
            .and_then(|f| f.get(name))
            .cloned()
            .or_else(|| self.clips.get(name).cloned()))
    }

    /// Import the files of these clips on a thread of its own, as the original's `FileTask_LoadAnimation` tasks do, so that
    /// `get_full` finds them made: importing one on the game's thread takes longer than a frame. Scheduling only: a file
    /// asked for before its turn is imported there.
    pub fn preload(&self, names: &[&str]) -> std::io::Result<()> {
        let Some(loader) = &self.loader else {
            return Ok(());
        };
        let mut paths: Vec<PathBuf> = Vec::new();
        for path in names.iter().filter_map(|n| self.sources.get(*n)) {
            if !paths.contains(path) && !loader.files.borrow().contains_key(path) {
                paths.push(path.clone());
            }
        }
        let (skin, preloaded) = (Arc::clone(&loader.skin), Arc::clone(&loader.preloaded));
        std::thread::Builder::new()
            .name("animation-preload".into())
            .spawn(move || {
                for path in paths {
                    // the library is gone
                    if Arc::strong_count(&preloaded) == 1 {
                        return;
                    }
                    // a file that fails is imported again, and its error returned, by `get_full`
                    if let Ok(clips) = import_clips(&path, &skin) {
                        if let Ok(mut m) = preloaded.lock() {
                            m.insert(path, clips);
                        }
                    }
                }
            })
            .map(|_| ())
    }

    /// Strict visual playback query. Unlike get_full's legacy metadata fallback, a missing
    /// asset or duration-only clip is an error, never an identity-pose substitute.
    pub fn get_full_required(&self, name: &str) -> Result<Rc<AnimationClip>, String> {
        if !self.has_keyframes() {
            return Err("AnimationClips: load with_keyframes before visual playback".into());
        }
        let clip = self
            .get_full(name)?
            .ok_or_else(|| format!("AnimationClips: unknown clip {name}"))?;
        if clip.get_keyframes().is_empty() {
            return Err(format!("AnimationClips: no imported keyframes for {name}"));
        }
        Ok(clip)
    }

    /// Make `get_full` load keyframes: the skeleton of `animationsMesh <mesh>`'s `meshFile`, processed as a `Normal`
    /// mesh (`FileTask_LoadMesh.loadX`: its steps `FIND_INSTANCES | MAKE_LEFT_HANDED | LIMIT_BONE_WEIGHTS | TRIANGULATE
    /// | OPTIMIZE_MESHES | REMOVE_REDUNDANT_MATERIALS | JOIN_IDENTICAL_VERTICES`) gives the bone indices every clip is
    /// numbered by.
    pub fn with_keyframes(mut self, fs: &ZomboidFileSystem, mesh: &str) -> Result<Self, String> {
        let script =
            std::fs::read_to_string(fs.get_media_file("scripts/generated/animations_meshes.txt"))
                .map_err(|e| format!("animations_meshes.txt: {e}"))?;
        let mesh_file = animations_mesh_file(&script, mesh)?;
        let path = fs.get_media_file(&format!("models_X/{mesh_file}.x"));
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let scene = assimp::import_file(&path.to_string_lossy(), &bytes, "mesh")
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let processed = ProcessedAiScene::process(&ProcessedAiSceneParams::create(&scene))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let sk = processed
            .skeleton
            .ok_or_else(|| format!("{}: no skeleton in the animations mesh", path.display()))?;
        let skin = SkinningData::new(
            sk.clips,
            sk.bind_pose,
            sk.inv_bind_pose,
            &sk.skin_offset_matrices,
            sk.skeleton_hierarchy,
            sk.bone_indices,
        )?;
        self.loader = Some(Rc::new(KeyframeLoader {
            skin: Arc::new(skin),
            mesh: processed.skinned_mesh,
            files: RefCell::new(HashMap::new()),
            preloaded: Arc::default(),
        }));
        Ok(self)
    }

    /// Load clip metadata and the matching animation mesh in one call, retaining lazy
    /// per-file keyframe loading and the duplicate-name diagnostic of load().
    pub fn load_with_keyframes(
        fs: &ZomboidFileSystem,
        mesh: &str,
    ) -> Result<(Self, Vec<String>), String> {
        let (clips, duplicates) = Self::load(fs, mesh)?;
        Ok((clips.with_keyframes(fs, mesh)?, duplicates))
    }

    /// `load_with_keyframes`, or the clips something on this thread still holds for the same files: the original has
    /// one set, the `Human` model's in ModelManager.
    pub fn shared_with_keyframes(fs: &ZomboidFileSystem, mesh: &str) -> Result<Rc<Self>, String> {
        let live = SHARED.with_borrow(|held| {
            held.iter()
                .find(|(files, name, _)| Arc::ptr_eq(files, fs.active_files()) && name == mesh)
                .and_then(|(_, _, clips)| clips.upgrade())
        });
        if let Some(clips) = live {
            return Ok(clips);
        }
        let clips = Rc::new(Self::load_with_keyframes(fs, mesh)?.0);
        SHARED.with_borrow_mut(|held| {
            held.retain(|(_, _, clips)| clips.strong_count() > 0);
            held.push((
                fs.active_files().clone(),
                mesh.to_owned(),
                Rc::downgrade(&clips),
            ));
        });
        Ok(clips)
    }

    /// The clips of `animationsMesh <mesh>`'s `animationDirectory` lines. Files are read in path order: the original
    /// loads them asynchronously, so which of two files with the same animation name wins is UNKNOWN (the game's
    /// files have none: `duplicates` lists them).
    pub fn load(
        fs: &ZomboidFileSystem,
        mesh: &str,
    ) -> Result<(AnimationClips, Vec<String>), String> {
        let script =
            std::fs::read_to_string(fs.get_media_file("scripts/generated/animations_meshes.txt"))
                .map_err(|e| format!("animations_meshes.txt: {e}"))?;
        let dirs = animation_directories(&script, mesh)?;
        let mut clips = AnimationClips::default();
        let mut duplicates = Vec::new();
        for dir in dirs {
            let root = fs.get_media_file(&format!("anims_X/{dir}"));
            let mut files = Vec::new();
            walk(&root, &mut files)?;
            files.sort();
            // The files are read and parsed on worker threads (plain data out), then merged in path order, so which
            // file wins a duplicate name is the same as with the sequential loop.
            let parsed = read_x_files_preparsed(&files)?;
            for (f, animations) in files.into_iter().zip(parsed) {
                for a in animations {
                    let clip = clip_of(&a);
                    if clips.clips.contains_key(&clip.name) {
                        duplicates.push(clip.name.clone());
                    }
                    clips.sources.insert(clip.name.clone(), f.clone());
                    clips.clips.insert(clip.name.clone(), Rc::new(clip));
                }
            }
        }
        Ok((clips, duplicates))
    }
}

/// The `.X` metadata parsed in this process, by path, with the file's stamp when it was read. A later `load` (the player,
/// the zombie renderer and the menu avatar each load the clips) takes it from here instead of reading the 2,209 files
/// (~500 MB) again. Scheduling and caching only: an entry is the `read_x_animations` of the same bytes, and an entry whose
/// file changed since (length or modification time) is parsed again.
/// `.X` metadata by path, with the stamp of the file it was parsed from.
type XMemo = HashMap<PathBuf, (FileStamp, Vec<XAnimation>)>;

static PARSED: Mutex<Option<XMemo>> = Mutex::new(None);

/// The clips `shared_with_keyframes` gave: the file map they came from, the mesh, the clips.
type SharedClips = (
    Arc<HashMap<String, String>>,
    String,
    std::rc::Weak<AnimationClips>,
);
thread_local! {
    static SHARED: RefCell<Vec<SharedClips>> = const { RefCell::new(Vec::new()) };
}

/// A file's length and modification time (seconds, nanoseconds since the Unix epoch): what the caches check before
/// reusing a parse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileStamp {
    len: u64,
    secs: u64,
    nanos: u32,
}

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let m = std::fs::metadata(path).ok()?;
    let t = m
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    Some(FileStamp {
        len: m.len(),
        secs: t.as_secs(),
        nanos: t.subsec_nanos(),
    })
}

/// Read and parse, on a thread of its own, the `.X` files `load(fs, mesh)` will read, so that load takes them parsed
/// (a window client starts this while its loading screen is up). The returned handle ends when they are parsed.
pub fn preparse_x_files(
    fs: &ZomboidFileSystem,
    mesh: &str,
) -> Result<std::thread::JoinHandle<()>, String> {
    let script =
        std::fs::read_to_string(fs.get_media_file("scripts/generated/animations_meshes.txt"))
            .map_err(|e| format!("animations_meshes.txt: {e}"))?;
    let mut files = Vec::new();
    for dir in animation_directories(&script, mesh)? {
        let root = fs.get_media_file(&format!("anims_X/{dir}"));
        let mut more = Vec::new();
        walk(&root, &mut more)?;
        files.extend(more);
    }
    std::thread::Builder::new()
        .name("x-preparse".into())
        .spawn(move || {
            // a file that fails is parsed again (and its error returned) by load
            let _ = read_x_files_preparsed(&files);
        })
        .map_err(|e| format!("x-preparse thread: {e}"))
}

/// `read_x_files_parallel` through the caches: this process's `PARSED`, then the disk cache (`x_cache_path`), then a
/// parse of the files neither holds with an unchanged stamp. New parses are added to both.
fn read_x_files_preparsed(files: &[PathBuf]) -> Result<Vec<Vec<XAnimation>>, String> {
    let stamps: Vec<Option<FileStamp>> = files.iter().map(|f| file_stamp(f)).collect();
    let lookup = |memo: &XMemo| -> Vec<Option<Vec<XAnimation>>> {
        files
            .iter()
            .zip(&stamps)
            .map(|(f, s)| match (memo.get(f), s) {
                (Some((cached, a)), Some(s)) if cached == s => Some(a.clone()),
                _ => None,
            })
            .collect()
    };
    let mut taken = {
        let mut memo = PARSED.lock().map_err(|e| e.to_string())?;
        let memo = memo.get_or_insert_with(HashMap::new);
        let mut taken = lookup(memo);
        if taken.iter().any(Option::is_none) {
            if let Some(disk) = x_cache_path().and_then(|p| read_x_cache(&p)) {
                for (path, entry) in disk {
                    memo.entry(path).or_insert(entry);
                }
                taken = lookup(memo);
            }
        }
        taken
    };
    let missing: Vec<usize> = (0..files.len()).filter(|&i| taken[i].is_none()).collect();
    if missing.is_empty() {
        return Ok(taken.into_iter().flatten().collect());
    }
    let paths: Vec<PathBuf> = missing.iter().map(|&i| files[i].clone()).collect();
    let parsed = read_x_files_parallel(&paths)?;
    if let Ok(mut memo) = PARSED.lock() {
        let memo = memo.get_or_insert_with(HashMap::new);
        for (&i, a) in missing.iter().zip(&parsed) {
            if let Some(s) = stamps[i] {
                memo.insert(files[i].clone(), (s, a.clone()));
            }
        }
        if let Some(p) = x_cache_path() {
            if let Err(e) = write_x_cache(&p, memo) {
                eprintln!("animation metadata cache {}: {e}", p.display());
            }
        }
    }
    for (i, a) in missing.into_iter().zip(parsed) {
        taken[i] = Some(a);
    }
    Ok(taken.into_iter().flatten().collect())
}

/// Where the `.X` metadata cache lives: `ZOMBOID_RS_CACHE` if set (empty: no disk cache), else the user's cache folder
/// (`%LOCALAPPDATA%` on Windows, `$XDG_CACHE_HOME` or `~/.cache` elsewhere) under `zomboid-rs`. Never the game folder.
fn x_cache_path() -> Option<PathBuf> {
    let dir = match std::env::var_os("ZOMBOID_RS_CACHE") {
        Some(d) if d.is_empty() => return None,
        Some(d) => PathBuf::from(d),
        None => {
            let base = if cfg!(windows) {
                std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
            } else {
                std::env::var_os("XDG_CACHE_HOME")
                    .map(PathBuf::from)
                    .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
            };
            base?.join("zomboid-rs")
        }
    };
    Some(dir.join("x_animations.v1.bin"))
}

const X_CACHE_MAGIC: &[u8; 8] = b"PZXANIM1";

fn read_x_cache(path: &Path) -> Option<XMemo> {
    let bytes = std::fs::read(path).ok()?;
    decode_x_cache(&bytes)
}

/// The cache's bytes: the magic, then per file its path, stamp and animations (name, duration and ticks per second as
/// the bits of the f64, so a cached value is the parsed one exactly). `None` for anything malformed.
fn decode_x_cache(bytes: &[u8]) -> Option<XMemo> {
    struct R<'a>(&'a [u8]);
    impl R<'_> {
        fn take(&mut self, n: usize) -> Option<&[u8]> {
            if self.0.len() < n {
                return None;
            }
            let (a, b) = self.0.split_at(n);
            self.0 = b;
            Some(a)
        }
        fn u32(&mut self) -> Option<u32> {
            Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
        }
        fn u64(&mut self) -> Option<u64> {
            Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
        }
        fn string(&mut self) -> Option<String> {
            let n = self.u32()? as usize;
            String::from_utf8(self.take(n)?.to_vec()).ok()
        }
    }
    let mut r = R(bytes);
    if r.take(8)? != X_CACHE_MAGIC {
        return None;
    }
    let files = r.u32()?;
    let mut out = HashMap::new();
    for _ in 0..files {
        let path = PathBuf::from(r.string()?);
        let stamp = FileStamp {
            len: r.u64()?,
            secs: r.u64()?,
            nanos: r.u32()?,
        };
        let n = r.u32()?;
        let mut anims = Vec::new();
        for _ in 0..n {
            anims.push(XAnimation {
                name: r.string()?,
                duration_ticks: f64::from_bits(r.u64()?),
                ticks_per_second: f64::from_bits(r.u64()?),
            });
        }
        out.insert(path, (stamp, anims));
    }
    r.0.is_empty().then_some(out)
}

fn encode_x_cache(memo: &XMemo) -> Vec<u8> {
    let mut entries: Vec<(&str, &(FileStamp, Vec<XAnimation>))> = memo
        .iter()
        .filter_map(|(p, e)| Some((p.to_str()?, e)))
        .collect();
    entries.sort_by(|a, b| a.0.cmp(b.0));
    let mut out = X_CACHE_MAGIC.to_vec();
    let put_str = |out: &mut Vec<u8>, s: &str| {
        out.extend_from_slice(&(s.len() as u32).to_le_bytes());
        out.extend_from_slice(s.as_bytes());
    };
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for (path, (stamp, anims)) in entries {
        put_str(&mut out, path);
        out.extend_from_slice(&stamp.len.to_le_bytes());
        out.extend_from_slice(&stamp.secs.to_le_bytes());
        out.extend_from_slice(&stamp.nanos.to_le_bytes());
        out.extend_from_slice(&(anims.len() as u32).to_le_bytes());
        for a in anims {
            put_str(&mut out, &a.name);
            out.extend_from_slice(&a.duration_ticks.to_bits().to_le_bytes());
            out.extend_from_slice(&a.ticks_per_second.to_bits().to_le_bytes());
        }
    }
    out
}

/// Write the cache through a temporary file and a rename, so a reader never sees half a file.
fn write_x_cache(path: &Path, memo: &XMemo) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&tmp, encode_x_cache(memo))?;
    std::fs::rename(&tmp, path)
}

/// `read_x_animations` of every file, in the order of `files`; the files are read and parsed on up to
/// `available_parallelism` scoped threads (the first error in file order is returned, as the sequential loop would).
fn read_x_files_parallel(files: &[PathBuf]) -> Result<Vec<Vec<XAnimation>>, String> {
    let read_one = |f: &PathBuf| -> Result<Vec<XAnimation>, String> {
        let text = std::fs::read(f).map_err(|e| format!("{}: {e}", f.display()))?;
        let text = String::from_utf8_lossy(&text).into_owned();
        read_x_animations(&text).map_err(|e| format!("{}: {e}", f.display()))
    };
    let threads = std::thread::available_parallelism()
        .map_or(1, std::num::NonZeroUsize::get)
        .min(files.len().max(1));
    if threads <= 1 {
        return files.iter().map(read_one).collect();
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    type Slot = std::sync::Mutex<Option<Result<Vec<XAnimation>, String>>>;
    let results: Vec<Slot> = files.iter().map(|_| std::sync::Mutex::new(None)).collect();
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(f) = files.get(i) else { break };
                let r = read_one(f);
                if let Ok(mut slot) = results[i].lock() {
                    *slot = Some(r);
                }
            });
        }
    });
    results
        .into_iter()
        .map(|m| {
            m.into_inner()
                .map_err(|e| e.to_string())?
                .ok_or_else(|| "animation file worker stopped".to_string())?
        })
        .collect()
}

fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) -> Result<(), String> {
    let rd = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for e in rd {
        let p = e.map_err(|e| e.to_string())?.path();
        if p.is_dir() {
            walk(&p, out)?;
        } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("x")) {
            out.push(p);
        }
    }
    Ok(())
}

/// The `meshFile = <path>,` line of `animationsMesh <mesh> { ... }` in a script (`AnimationsMesh.Load`).
fn animations_mesh_file(script: &str, mesh: &str) -> Result<String, String> {
    let mut inside = false;
    for line in script.lines() {
        let l = line.trim();
        if !inside {
            inside = l == format!("animationsMesh {mesh}");
            continue;
        }
        if l == "}" {
            break;
        }
        if let Some(rest) = l.strip_prefix("meshFile") {
            let v = rest
                .trim_start()
                .trim_start_matches('=')
                .trim()
                .trim_end_matches(',');
            return Ok(v.trim().to_string());
        }
    }
    Err(format!(
        "animations_meshes.txt: no meshFile for animationsMesh {mesh}"
    ))
}

/// The `animationDirectory = <dir>,` lines of `animationsMesh <mesh> { ... }` in a script (`AnimationsMesh.Load`).
fn animation_directories(script: &str, mesh: &str) -> Result<Vec<String>, String> {
    let mut dirs = Vec::new();
    let mut inside = false;
    let mut found = false;
    for line in script.lines() {
        let l = line.trim();
        if !inside {
            if l == format!("animationsMesh {mesh}") {
                inside = true;
                found = true;
            }
            continue;
        }
        if l == "}" {
            break;
        }
        if let Some(rest) = l.strip_prefix("animationDirectory") {
            let v = rest
                .trim_start()
                .trim_start_matches('=')
                .trim()
                .trim_end_matches(',');
            dirs.push(v.trim().to_string());
        }
    }
    if !found {
        return Err(format!("animations_meshes.txt: no animationsMesh {mesh}"));
    }
    Ok(dirs)
}

#[cfg(test)]
mod tests {
    use super::super::keyframe::Keyframe;
    use super::super::{animation_player::AnimationPlayer, animation_track::AnimationTrack};
    use super::*;
    use crate::java::JavaHashMap;
    use crate::org::lwjgl::util::vector::{
        matrix4f::Matrix4f, quaternion::Quaternion, vector3f::Vector3f,
    };

    #[test]
    fn x_cache_round_trips_exact_values_and_rejects_damage() {
        let mut memo = HashMap::new();
        let stamp = FileStamp {
            len: 123,
            secs: 1_700_000_000,
            nanos: 42,
        };
        let anims = vec![
            XAnimation {
                name: "Bob_Idle|Idle ".into(),
                duration_ticks: 0.1 + 0.2,
                ticks_per_second: 4800.0,
            },
            XAnimation {
                name: "".into(),
                duration_ticks: f64::MIN_POSITIVE,
                ticks_per_second: -0.0,
            },
        ];
        memo.insert(
            PathBuf::from("media/anims_X/Bob/a.X"),
            (stamp, anims.clone()),
        );
        memo.insert(PathBuf::from("media/anims_X/Bob/b.X"), (stamp, Vec::new()));
        let bytes = encode_x_cache(&memo);
        let back = decode_x_cache(&bytes).unwrap();
        assert_eq!(back, memo);
        let (_, a) = &back[&PathBuf::from("media/anims_X/Bob/a.X")];
        assert_eq!(a[1].ticks_per_second.to_bits(), (-0.0f64).to_bits());
        assert!(decode_x_cache(&bytes[..bytes.len() - 1]).is_none());
        let mut extra = bytes.clone();
        extra.push(0);
        assert!(decode_x_cache(&extra).is_none());
        assert!(decode_x_cache(b"PZXANIM0\0\0\0\0").is_none());
    }

    /// The clips imported ahead of use are the ones a request on the game's thread imports.
    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn preloaded_clips_equal_clips_imported_on_request() {
        use crate::zombie::characters::player_controller::PlayerLocomotionAssets;
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(Path::new(&root)).unwrap();
        let ahead = PlayerLocomotionAssets::load(&fs).unwrap();
        ahead.preload_movement_clips().unwrap();
        let preloaded = &ahead.clips.loader.as_ref().unwrap().preloaded;
        // the thread holds the other handle
        while Arc::strong_count(preloaded) > 1 {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let names: Vec<String> = (preloaded.lock().unwrap().values())
            .flat_map(|clips| clips.keys().cloned())
            .collect();
        assert!(names.iter().any(|n| n == "Bob_Idle"), "{names:?}");
        let (plain, _) = AnimationClips::load_with_keyframes(&fs, "Human").unwrap();
        for n in &names {
            assert_eq!(
                ahead.clips.get_full_required(n).unwrap(),
                plain.get_full_required(n).unwrap(),
                "{n}"
            );
        }
        assert!(preloaded.lock().unwrap().is_empty());
        println!("{} clips", names.len());
    }

    #[test]
    fn visual_clip_queries_reject_metadata_and_missing_assets() {
        let mut clips = AnimationClips::default();
        let metadata = Rc::new(AnimationClip::new(1.0, &[], "idle", false));
        clips.clips.insert("idle".into(), metadata.clone());
        assert!(Rc::ptr_eq(
            &clips.get_full("idle").unwrap().unwrap(),
            &metadata
        ));
        assert!(clips.get_full_required("idle").is_err());
        assert!(clips.skinning_data().is_none());
        assert!(clips.shared_skinning_data().is_none());
        assert!(clips.skinned_mesh().is_none());

        let mut names = JavaHashMap::default();
        names.put("root".into(), 0);
        let skin = Arc::new(
            SkinningData::new(
                JavaHashMap::default(),
                vec![Matrix4f::new()],
                vec![Matrix4f::new()],
                &[Matrix4f::new()],
                vec![-1],
                names,
            )
            .unwrap(),
        );
        let path = PathBuf::from("already-imported.x");
        let mut key = Keyframe::with(
            &Vector3f::of(5.0, 0.0, 0.0),
            &Quaternion::new(),
            &Vector3f::of(1.0, 1.0, 1.0),
        );
        key.time = 0.0;
        let full = Rc::new(AnimationClip::new(1.0, &[key], "idle", false));
        let mut cached = HashMap::new();
        cached.insert("idle".to_string(), full.clone());
        clips.sources.insert("idle".to_string(), path.clone());
        clips.loader = Some(Rc::new(KeyframeLoader {
            skin: skin.clone(),
            mesh: None,
            files: RefCell::new(HashMap::from([(path, cached)])),
            preloaded: Arc::default(),
        }));
        assert!(Arc::ptr_eq(
            &clips.clone().shared_skinning_data().unwrap(),
            &skin
        ));
        assert!(Rc::ptr_eq(&clips.get_full_required("idle").unwrap(), &full));
        let mut track = AnimationTrack::alloc(0);
        track.start_clip(clips.get_full_required("idle").unwrap(), true, 5.0);
        track.set_blend_weight(0.5);
        let mut player = AnimationPlayer::default();
        let pose = player
            .update_standard_pose_from_clips(&clips, &[track], true)
            .unwrap();
        assert_eq!(pose.model_transforms[0].m03, 5.0);
        assert_eq!(
            player
                .standard_skin_transforms(clips.skinning_data().unwrap())
                .unwrap()[0]
                .m03,
            5.0
        );
        assert!(clips.get_full_required("absent").is_err());
        clips.clips.insert("metadata_only".into(), metadata);
        assert!(clips.get_full_required("metadata_only").is_err());
    }
}

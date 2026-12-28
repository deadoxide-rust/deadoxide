//! The Lua file API over the cache folder: zombie.Lua.LuaManager.GlobalObject's `cacheFileExists`, `getFileReader`
//! and `getFileWriter` with the `java.io.BufferedReader` and `LuaManager$GlobalObject$LuaFileWriter` objects they
//! return, the LastStand and sandbox preset folders, and `getVideo`. Same conventions as `exposed_methods`.
use std::cell::RefCell;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::exposed_methods::{bool_arg, ret, ret_str, string_arg_nn, ud, want_args, with_this};
use super::exposer::{class_named, Fail, Imp, JavaStatics};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Throwable, Userdata};

/// zombie.network.Server's class (not in the exposed table: no server object reaches Lua in the measured cases).
static SERVER_CLASS: JavaClass = JavaClass {
    name: "zombie.network.Server",
    superclass: Some(&crate::se::krka::kahlua::vm::object::classes::OBJECT),
    interfaces: &[],
};

/// zombie.network.Server as a Lua value.
pub struct ServerObject(pub RefCell<crate::zombie::network::server::Server>);

impl Userdata for ServerObject {
    fn class(&self) -> &'static JavaClass {
        &SERVER_CLASS
    }
    /// Object.toString
    fn java_to_string(&self) -> String {
        format!(
            "zombie.network.Server@{:x}",
            super::exposed_methods::hash(self)
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// zombie.core.textures.VideoTexture as a Lua value; its player opens at the first `RenderFrame`.
pub struct VideoTextureObject {
    pub width: i32,
    pub height: i32,
    /// The Texture it is (VideoTexture extends Texture), as the UI draws it: see `video_texture`.
    pub tex: crate::zombie::core::textures::texture::TextureRef,
    filename: String,
    pub player: RefCell<VideoPlayer>,
}

/// The decoder behind a VideoTextureObject.
#[derive(Default)]
pub enum VideoPlayer {
    #[default]
    Closed,
    Open(Box<crate::zombie::core::textures::video_texture::VideoTexture>),
    /// Not a video the port's decoder reads
    Failed,
}

/// zombie.core.textures.VideoTexture(String, int, int, boolean): `super(width, height, 0)` (Texture(TextureID,
/// null): no name, the TextureID made at that size, so ready), then xStart 0, yStart 0, xEnd 1, yEnd 1.
pub fn video_texture(
    width: i32,
    height: i32,
) -> crate::zombie::core::textures::texture::TextureRef {
    let pow2 = |v: i32| {
        let mut p = 1;
        while p < v {
            p <<= 1;
        }
        p
    };
    Rc::new(RefCell::new(
        crate::zombie::core::textures::texture::Texture {
            name: "null".to_string(),
            width,
            height,
            split_x: 0,
            split_y: 0,
            split_w: 0,
            split_h: 0,
            offset_x: 0,
            offset_y: 0,
            width_orig: width,
            height_orig: height,
            data_path: String::new(),
            ready: true,
            x_start: 0.0,
            y_start: 0.0,
            x_end: 1.0,
            y_end: 1.0,
            width_hw: pow2(width),
            height_hw: pow2(height),
        },
    ))
}

impl Userdata for VideoTextureObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.core.textures.VideoTexture")
    }
    /// Texture.toString (the name is null for a video)
    fn java_to_string(&self) -> String {
        format!(
            "VideoTexture{{ name:\"null\", w:{}, h:{} }}",
            self.width, self.height
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// LuaManager.GlobalObject.getLastStandPlayersDirectory
const LAST_STAND: &str = "LastStand";

/// zombie.Lua.LuaManager.getLuaCacheDir: `<cache dir>/Lua`, made (mkdir) when missing.
pub fn lua_cache_dir(s: &Rc<JavaStatics>) -> Result<PathBuf, Fail> {
    let dir = Path::new(&s.cache_dir()?).join("Lua");
    if !dir.exists() {
        let _ = std::fs::create_dir(&dir);
    }
    Ok(dir)
}

/// zombie.Lua.LuaManager.GlobalObject.hasRelativePath: `StringUtils.containsDoubleDot(path)` (a warning is logged).
pub(crate) fn has_relative_path(s: &Rc<JavaStatics>, path: &str) -> bool {
    if path.contains("..") || path.contains("\u{0}.\u{0}.") {
        s.loader
            .borrow_mut()
            .log
            .push("Lua: relative paths not allowed".to_string());
        true
    } else {
        false
    }
}

/// `filename.replace("/", File.separator).replace("\\", File.separator)` (the separator is "/" on this platform).
fn to_native(filename: &str) -> String {
    let sep = std::path::MAIN_SEPARATOR.to_string();
    filename.replace(['/', '\\'], &sep)
}

/// `java.io.BufferedReader` over a UTF-8 `InputStreamReader`, as `getFileReader` makes it: the text is decoded when
/// the reader is made (malformed input becomes U+FFFD; UNKNOWN whether the JDK replaces the same ranges).
pub struct BufferedReaderObject {
    text: String,
    pos: RefCell<usize>,
    closed: RefCell<bool>,
}

impl Userdata for BufferedReaderObject {
    fn class(&self) -> &'static JavaClass {
        class_named("java.io.BufferedReader")
    }
    fn java_to_string(&self) -> String {
        format!(
            "java.io.BufferedReader@{:x}",
            super::exposed_methods::hash(self)
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl BufferedReaderObject {
    /// java.io.BufferedReader.readLine: the text up to a `\n`, `\r` or `\r\n` (not included); null at the end of the
    /// stream; an IOException ("Stream closed") once closed.
    fn read_line(&self) -> Result<Option<String>, Fail> {
        if *self.closed.borrow() {
            return Err(Fail::Java(Throwable::Java {
                class: "java.io.IOException",
                message: Some("Stream closed".to_string()),
            }));
        }
        let mut pos = self.pos.borrow_mut();
        let rest = &self.text[*pos..];
        if rest.is_empty() {
            return Ok(None);
        }
        let (line, skip) = match rest.find(['\n', '\r']) {
            Some(i) => {
                let skip = if rest[i..].starts_with("\r\n") { 2 } else { 1 };
                (&rest[..i], i + skip)
            }
            None => (rest, rest.len()),
        };
        *pos += skip;
        Ok(Some(line.to_string()))
    }
}

/// `LuaManager.GlobalObject.LuaFileWriter` over `PrintWriter(OutputStreamWriter(FileOutputStream(file, append),
/// UTF-8))`. The file is opened (truncated unless appending) when the writer is made; the text written goes to the
/// file when the writer is closed (UNKNOWN: the original's encoder buffer is flushed earlier when it fills, and a
/// writer that is never closed loses its last buffer).
pub struct LuaFileWriterObject {
    file: RefCell<Option<std::fs::File>>,
    buffer: RefCell<Vec<u8>>,
}

impl Userdata for LuaFileWriterObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.Lua.LuaManager$GlobalObject$LuaFileWriter")
    }
    fn java_to_string(&self) -> String {
        format!(
            "zombie.Lua.LuaManager$GlobalObject$LuaFileWriter@{:x}",
            super::exposed_methods::hash(self)
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl LuaFileWriterObject {
    /// PrintWriter.write(String): a closed writer ignores the write (the error is only flagged).
    fn write(&self, text: &str) {
        if self.file.borrow().is_some() {
            self.buffer.borrow_mut().extend_from_slice(text.as_bytes());
        }
    }

    /// PrintWriter.close.
    fn close(&self) {
        if let Some(mut f) = self.file.borrow_mut().take() {
            let _ = f.write_all(&self.buffer.borrow());
            self.buffer.borrow_mut().clear();
        }
    }
}

/// The Lua-exposed file globals.
pub fn global(name: &str) -> Option<Imp> {
    Some(match name {
        // LuaManager.GlobalObject.getVideo(filename, width, height): null for a relative path, else
        // VideoTexture.getOrCreate (`media/videos/<filename>`; one object per path, `successfullyLoaded`), kept in
        // LuaManager.videoTextures. A file that exists counts as opened (measured in
        // luagame's state: `getVideo("Apocalypse.bik", 1920, 658)` gives `VideoTexture{ name:"null", w:1920, h:658 }`);
        // a missing one gives null (openVideo's -1, UNKNOWN: not measured).
        "getVideo" => |s, _, cf, n| {
            want_args(n, false, 3)?;
            let filename = string_arg_nn(cf, 0)?;
            let (width, height) = (
                super::exposed_methods::int_arg(cf, 1)?,
                super::exposed_methods::int_arg(cf, 2)?,
            );
            if has_relative_path(s, &filename) {
                return ret(cf, Object::Nil);
            }
            let path = s.loader.borrow().media_file(&format!("videos/{filename}"));
            if let Some(v) = s.state.video_textures.borrow().get(&path) {
                return ret(cf, ud(v.clone()));
            }
            if !Path::new(&path).exists() {
                return ret(cf, Object::Nil);
            }
            let tex = video_texture(width, height);
            tex.borrow_mut().data_path = path.clone();
            let v = Rc::new(VideoTextureObject {
                width,
                height,
                tex,
                filename,
                player: RefCell::default(),
            });
            s.state.video_textures.borrow_mut().insert(path, v.clone());
            ret(cf, ud(v))
        },
        // LuaManager.GlobalObject.deleteAllGameModeSaves(gameMode): ZomboidFileSystem.getGameModeCacheDir with
        // Core.gameMode set to it (`<cache>/Saves` made when missing, then `/<gameMode>`) deleted by walkFileTree
        // (files, then each folder after its contents; a failure is logged and the walk goes on), Core.gameMode
        // restored afterwards
        "deleteAllGameModeSaves" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let mode = super::exposed_methods::mode_arg(cf, 0)?;
            if !matches!(
                std::path::Path::new(&mode)
                    .components()
                    .collect::<Vec<_>>()
                    .as_slice(),
                [std::path::Component::Normal(_)]
            ) || mode.contains(['/', '\\', ':'])
                || mode.trim_end_matches(['.', ' ']).is_empty()
            {
                return Err(super::exposed_methods::npe());
            }
            let saves = Path::new(&s.cache_dir()?).join("Saves");
            let _ = std::fs::create_dir_all(&saves);
            let dir = saves.join(mode);
            if dir.exists() {
                let _ = std::fs::remove_dir_all(&dir);
            }
            Ok(0)
        },
        // LuaManager.GlobalObject.openURl
        "openUrl" => |_, _, cf, n| {
            want_args(n, false, 1)?;
            let url = super::exposed_methods::string_arg(cf, 0)?;
            if let Some(url) = url.filter(|u| is_indie_stone_url(u)) {
                open_url(&url);
            }
            Ok(0)
        },
        // LuaManager.GlobalObject.isDesktopOpenSupported: `return true`
        "isDesktopOpenSupported" => |_, _, cf, n| {
            want_args(n, false, 0)?;
            super::exposed_methods::ret_bool(cf, true)
        },
        // LuaManager.GlobalObject.getModDirectoryTable: a new table 1..n of getMods(), ZomboidFileSystem's
        // getAllModFolders (listed once; the startup's file system is not mutable here, so a listing not made yet
        // is made without being kept: the same folders, listed again on the next call)
        "getModDirectoryTable" => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let client = s.state.client.borrow().clone().ok_or_else(|| {
                Fail::Lua(Throwable::runtime(
                    "not ported: getModDirectoryTable without a client's startup",
                ))
            })?;
            let mods = client.fs.peek_all_mod_folders();
            let t = s.platform.new_table();
            for (i, m) in mods.iter().enumerate() {
                KahluaTableImpl::rawset(&t, Object::Number((i + 1) as f64), Object::str(m));
            }
            ret(cf, Object::Table(t))
        },
        // LuaManager.GlobalObject.saveModsFile: ZomboidFileSystem.saveModsFile, `<cache>/mods` made when missing and
        // ActiveModsFile.write of ActiveMods.getById("default") to `<cache>/mods/default.txt` (Core.noSave is false
        // in the client); a failure is logged, not thrown
        "saveModsFile" => |s, _, _, n| {
            want_args(n, false, 0)?;
            let dir = PathBuf::from(s.cache_dir()?).join("mods");
            if !dir.is_dir() {
                let _ = std::fs::create_dir_all(&dir);
            }
            let path = dir.join("default.txt");
            let mods = {
                let mut all = super::exposed_mods::active_mods(s);
                let i = all
                    .get_by_id("default")
                    .map_err(|e| Fail::Lua(Throwable::runtime(format!("{e:?}"))))?;
                all.get(i).clone()
            };
            crate::zombie::modding::active_mods_file::write(&path.to_string_lossy(), &mods);
            Ok(0)
        },
        // LuaManager.GlobalObject.getServerList: AccountDBHelper.getInstance().getServerList() into a new table,
        // `table.rawset((double)count, server)` from 1
        "getServerList" => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let cache = PathBuf::from(s.cache_dir()?);
            let servers = s
                .state
                .account_db_helper
                .borrow_mut()
                .get_server_list(&cache)
                .map_err(|e| Fail::Lua(Throwable::runtime(e)))?;
            let t = s.platform.new_table();
            for (i, server) in servers.into_iter().enumerate() {
                KahluaTableImpl::rawset(
                    &t,
                    Object::Number((i + 1) as f64),
                    ud(Rc::new(ServerObject(RefCell::new(server)))),
                );
            }
            ret(cf, Object::Table(t))
        },
        // LuaManager.GlobalObject.getLastStandPlayersDirectory
        "getLastStandPlayersDirectory" => |_, _, cf, n| {
            want_args(n, false, 0)?;
            ret_str(cf, Some(LAST_STAND))
        },
        // LuaManager.GlobalObject.getLastStandPlayerFileNames: `<cache>/Lua/LastStand` (made with mkdir when
        // missing), each non-directory `.txt` of `listFiles()` (the platform's directory order) as "LastStand/<name>"
        "getLastStandPlayerFileNames" => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let dir = lua_cache_dir(s)?.join(LAST_STAND);
            if !dir.exists() {
                let _ = std::fs::create_dir(&dir);
            }
            // listFiles() of a folder that could not be made is null: the for loop's NullPointerException
            let entries = std::fs::read_dir(&dir).map_err(|_| super::exposed_methods::npe())?;
            let mut v = Vec::new();
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if !e.path().is_dir() && name.ends_with(".txt") {
                    v.push(Object::str(&format!(
                        "{LAST_STAND}{}{name}",
                        std::path::MAIN_SEPARATOR
                    )));
                }
            }
            ret(
                cf,
                ud(Rc::new(super::exposed_methods::ArrayListObject(
                    RefCell::new(v),
                ))),
            )
        },
        // LuaManager.GlobalObject.getSandboxPresets: the `.cfg` files of LuaManager.getSandboxCacheDir
        // (`<cache>/Sandbox Presets`, made with mkdir when missing; the for loop's NullPointerException when it
        // cannot be listed), each name with ".cfg" replaced by "", sorted (Collections.sort, String.compareTo)
        "getSandboxPresets" => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let dir = Path::new(&s.cache_dir()?).join("Sandbox Presets");
            if !dir.exists() {
                let _ = std::fs::create_dir(&dir);
            }
            let entries = std::fs::read_dir(&dir).map_err(|_| super::exposed_methods::npe())?;
            let mut names: Vec<Vec<u16>> = entries
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.ends_with(".cfg"))
                .map(|n| n.replace(".cfg", "").encode_utf16().collect())
                .collect();
            names.sort();
            let v = names
                .iter()
                .map(|n| Object::str(&String::from_utf16_lossy(n)))
                .collect();
            ret(
                cf,
                ud(Rc::new(super::exposed_methods::ArrayListObject(
                    RefCell::new(v),
                ))),
            )
        },
        // LuaManager.GlobalObject.cacheFileExists: `<cache>/Lua/<filename>` exists
        "cacheFileExists" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let filename = string_arg_nn(cf, 0)?;
            let path = lua_cache_dir(s)?.join(to_native(&filename));
            super::exposed_methods::ret_bool(cf, path.exists())
        },
        // LuaManager.GlobalObject.getFileReader(String, boolean)
        "getFileReader" => |s, _, cf, n| {
            want_args(n, false, 2)?;
            let filename = string_arg_nn(cf, 0)?;
            let create = bool_arg(cf, 1)?;
            if has_relative_path(s, &filename) {
                return ret(cf, Object::Nil);
            }
            let path = lua_cache_dir(s)?.join(to_native(&filename));
            if !path.exists() && create {
                std::fs::File::create(&path).map_err(|e| {
                    Fail::Java(Throwable::Java {
                        class: "java.io.IOException",
                        message: Some(e.to_string()),
                    })
                })?;
            }
            if !path.exists() {
                return ret(cf, Object::Nil);
            }
            let text = match std::fs::read(&path) {
                Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
                // FileInputStream failing is logged and a null reader returned
                Err(_) => return ret(cf, Object::Nil),
            };
            ret(
                cf,
                ud(Rc::new(BufferedReaderObject {
                    text,
                    pos: RefCell::new(0),
                    closed: RefCell::new(false),
                })),
            )
        },
        // LuaManager.GlobalObject.getFileWriter(String, boolean createIfNull, boolean append): only the extensions
        // of ALLOWED_FILE_EXTENSIONS ("ini", "cfg", "txt", "log", "json"); the folders are made
        "getFileWriter" => |s, _, cf, n| {
            want_args(n, false, 3)?;
            let filename = string_arg_nn(cf, 0)?;
            let create = bool_arg(cf, 1)?;
            let append = bool_arg(cf, 2)?;
            // ZomboidFileSystem.getFileExtension: the text after the last '.' of the file name
            let name = filename.rsplit(['/', '\\']).next().unwrap_or("");
            let extension = name.rfind('.').map_or("", |i| &name[i + 1..]);
            if has_relative_path(s, &filename)
                || !["ini", "cfg", "txt", "log", "json"].contains(&extension)
            {
                return ret(cf, Object::Nil);
            }
            let path = lua_cache_dir(s)?.join(to_native(&filename));
            if let Some(dir) = path.parent() {
                if !dir.exists() {
                    let _ = std::fs::create_dir_all(dir);
                }
            }
            if !path.exists() && create {
                let _ = std::fs::File::create(&path);
            }
            let file = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .append(append)
                .truncate(!append)
                .open(&path);
            match file {
                Ok(f) => ret(
                    cf,
                    ud(Rc::new(LuaFileWriterObject {
                        file: RefCell::new(Some(f)),
                        buffer: RefCell::new(Vec::new()),
                    })),
                ),
                // the FileNotFoundException is logged and null returned
                Err(_) => ret(cf, Object::Nil),
            }
        },
        _ => return None,
    })
}

/// zombie.Lua.GameFile.file: only the enum selects a file under the Lua cache.
fn game_file(s: &Rc<JavaStatics>, file: &super::exposer::JavaEnum) -> Result<PathBuf, Fail> {
    let name = match file.name {
        "CHEAT_PANEL" => "CheatPanel.ini",
        "EMOTES" => "emote.ini",
        "ENTITY_LAYOUT" => "entityLayout.ini",
        "FORAGE_MISSING_ITEMS_LOG" => "forageMissingItems.log",
        "HOST" => "host.ini",
        "INVITED" => "invited.ini",
        "KEYS" => "keys.ini",
        "KEYS_B42" => "keysB42.ini",
        "LAYOUT" => "layout.ini",
        "LUA_GLOBALS_LOG" => "LuaGlobals.log",
        "MOD_LIST_SETTINGS" => "pz_modlist_settings.cfg",
        "MOD_OPTIONS" => "ModOptions.ini",
        "SAVED_BUILDS" => "saved_builds.txt",
        "SAVED_OUTFITS" => "saved_outfits.txt",
        "STATISTICS_DEBUG_LOG" => "statisticsDebug.log",
        _ => {
            return Err(Fail::Lua(Throwable::runtime(
                "invalid GameFile".to_string(),
            )))
        }
    };
    Ok(lua_cache_dir(s)?.join(name))
}

/// The methods of the reader and writer objects.
pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        "zombie.Lua.GameFile" => Some(match name {
            "exists" => |s, _, cf, n| {
                want_args(n, true, 0)?;
                with_this!(cf, super::exposer::JavaEnum, file, {
                    super::exposed_methods::ret_bool(cf, game_file(s, file)?.exists())
                })
            },
            "lines" => |s, _, cf, n| {
                want_args(n, true, 0)?;
                with_this!(cf, super::exposer::JavaEnum, file, {
                    let bytes = std::fs::read(game_file(s, file)?).unwrap_or_default();
                    let text = String::from_utf8_lossy(&bytes)
                        .replace("\r\n", "\n")
                        .replace('\r', "\n");
                    let lines = text.lines().map(Object::str).collect();
                    ret(
                        cf,
                        ud(Rc::new(super::exposed_methods::ArrayListObject(
                            RefCell::new(lines),
                        ))),
                    )
                })
            },
            "writer" => |s, _, cf, n| {
                want_args(n, true, 0)?;
                with_this!(cf, super::exposer::JavaEnum, file, {
                    let path = game_file(s, file)?;
                    match std::fs::File::create(path) {
                        Ok(f) => ret(
                            cf,
                            ud(Rc::new(LuaFileWriterObject {
                                file: RefCell::new(Some(f)),
                                buffer: RefCell::new(Vec::new()),
                            })),
                        ),
                        Err(_) => ret(cf, Object::Nil),
                    }
                })
            },
            _ => return None,
        }),
        "zombie.core.textures.VideoTexture" => Some(match name {
            // VideoTexture.RenderFrame: the Bink natives decode the next frame and the upload is queued on the render
            // context (RenderThread.queueInvokeOnRenderContext; here the host's, `MenuSession::videos`), so the main
            // thread's TextureDraw list is unchanged.
            "RenderFrame" => |s, _, cf, n| {
                want_args(n, true, 0)?;
                with_this!(cf, VideoTextureObject, v, {
                    let mut player = v.player.borrow_mut();
                    if matches!(*player, VideoPlayer::Closed) {
                        let root = s.loader.borrow().game_root().to_path_buf();
                        *player =
                            crate::zombie::core::textures::video_texture::VideoTexture::get_or_create(
                                &root, &v.filename, v.width, v.height,
                            )
                            .map_or(VideoPlayer::Failed, |p| VideoPlayer::Open(Box::new(p)));
                    }
                    if let VideoPlayer::Open(p) = &mut *player {
                        p.render_frame(s.platform.current_time_millis.get());
                    }
                    Ok(0)
                })
            },
            _ => return None,
        }),
        "java.io.BufferedReader" => Some(match name {
            // BufferedReader.readLine
            "readLine" => |_, _, cf, n| {
                want_args(n, true, 0)?;
                with_this!(cf, BufferedReaderObject, r, {
                    let line = r.read_line()?;
                    ret_str(cf, line.as_deref())
                })
            },
            // BufferedReader.close
            "close" => |_, _, cf, n| {
                want_args(n, true, 0)?;
                with_this!(cf, BufferedReaderObject, r, {
                    *r.closed.borrow_mut() = true;
                    Ok(0)
                })
            },
            _ => return None,
        }),
        "zombie.Lua.LuaManager$GlobalObject$LuaFileWriter" => Some(match name {
            // LuaFileWriter.write(String)
            "write" => |_, _, cf, n| {
                want_args(n, true, 1)?;
                with_this!(cf, LuaFileWriterObject, w, {
                    // PrintWriter.write(null String) is a NullPointerException
                    let text = string_arg_nn(cf, 1)?;
                    w.write(&text);
                    Ok(0)
                })
            },
            // LuaFileWriter.writeln(String): the text, then System.lineSeparator()
            "writeln" => |_, _, cf, n| {
                want_args(n, true, 1)?;
                with_this!(cf, LuaFileWriterObject, w, {
                    let text = string_arg_nn(cf, 1)?;
                    w.write(&text);
                    w.write(crate::java::line_separator());
                    Ok(0)
                })
            },
            // LuaFileWriter.close
            "close" => |_, _, cf, n| {
                want_args(n, true, 0)?;
                with_this!(cf, LuaFileWriterObject, w, {
                    w.close();
                    Ok(0)
                })
            },
            _ => return None,
        }),
        _ => None,
    }
}

/// zombie.Lua.LuaManager.isIndieStoneUrl
fn is_indie_stone_url(url: &str) -> bool {
    [
        "https://steamcommunity.com",
        "https://projectzomboid.com",
        "https://theindiestone.com",
        "https://pzwiki.net",
    ]
    .iter()
    .any(|site| {
        url.strip_prefix(site)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    })
}

/// zombie.network.DesktopBrowser.openURL (an IOException is logged and changes nothing)
fn open_url(url: &str) {
    use std::process::Command;
    if cfg!(windows) {
        let _ = Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
            .spawn();
        return;
    }
    for browser in [
        "google-chrome",
        "firefox",
        "mozilla",
        "epiphany",
        "konqueror",
        "netscape",
        "opera",
        "links",
        "lynx",
        "chromium",
        "brave-browser",
    ] {
        let found = Command::new("which").arg(browser).output();
        if found.is_ok_and(|o| !o.stdout.is_empty()) {
            let _ = Command::new(browser).arg(url).spawn();
            return;
        }
    }
}

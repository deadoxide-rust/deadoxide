//! pz-dump chatinit: the chat a loading world starts (pairs with ChatInitProbe.java).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use zomboid_engine::java::float_to_string;
use zomboid_engine::zombie::lua::exposed_colors;

use super::luaitems::session;

fn chatinit(
    root: &Path,
    scratch: &str,
    save: &Path,
    lines: &Path,
    textures: &str,
) -> Result<String, String> {
    let s = session(root, scratch, save)?;
    let statics = s.lm.statics.clone();
    let client = statics.state.client.borrow().clone();
    let client = client.ok_or("no client startup")?;
    let mut out = String::from("== chat\n");
    // GameWindow.setTexturePackLookup: what the item scripts and the Lua brought in is forgotten
    client.textures.borrow_mut().set_texture_pack_lookup();
    for name in textures.split(',') {
        let found = (client.textures.borrow_mut()).get_shared_texture(&client.fs, Some(name));
        let _ = writeln!(out, "TEXTURE {name} {}", found.is_some());
    }
    let mut icons = statics.state.chat_icons.borrow_mut();
    // the session's own load filled it: allowedChatIconsFull is never cleared
    *icons = Default::default();
    icons.init_allowed_chat_icons(client.textures.borrow().collect_all_icons());
    for (map, icons) in [
        ("allowedChatIcons", &icons.allowed_chat_icons),
        ("allowedChatIconsFull", &icons.allowed_chat_icons_full),
    ] {
        for (k, v) in icons.iter().collect::<BTreeMap<_, _>>() {
            let _ = writeln!(out, "{map} {k} = {v}");
        }
    }
    let mut m = statics.state.chat_manager.borrow_mut();
    m.init_single_player("Bob");
    let _ = writeln!(
        out,
        "MANAGER {} {} {} {}",
        m.single_player_mode,
        m.stage == zomboid_engine::zombie::chat::chat_manager::Stage::Working,
        m.my_nickname.as_deref().unwrap_or("null"),
        m.current_player_name
    );
    for (name, chat) in [
        ("generalChat", &m.general_chat),
        ("sayChat", &m.say_chat),
        ("shoutChat", &m.shout_chat),
        ("factionChat", &None),
        ("safehouseChat", &None),
        ("radioChat", &m.radio_chat),
        ("adminChat", &m.admin_chat),
        ("serverChat", &None),
    ] {
        let Some(c) = chat else {
            let _ = writeln!(out, "CHAT {name} null");
            continue;
        };
        let s = &c.settings;
        let _ = write!(
            out,
            "CHAT {name} {} {} {:?} {} {:?} {:?}",
            c.id,
            c.chat_type.get_title_id(),
            c.mode,
            s.unique,
            s.font,
            s.font_size
        );
        for b in [
            s.bold,
            s.allow_images,
            s.allow_chat_icons,
            s.allow_colors,
            s.allow_fonts,
            s.allow_bbcode,
            s.equalize_line_heights,
            s.show_author,
            s.show_timestamp,
            s.show_chat_title,
            s.use_only_active_tab,
        ] {
            let _ = write!(out, " {b}");
        }
        let k = s.font_color;
        for f in [s.range, s.get_zombie_attraction_range(), k.r, k.g, k.b, k.a] {
            let _ = write!(out, " {}", float_to_string(f));
        }
        let _ = writeln!(out, " {}", c.custom_tag.unwrap_or("null"));
    }
    let colors = exposed_colors::state(&statics).colors.clone();
    for line in std::fs::read_to_string(lines)
        .map_err(|e| e.to_string())?
        .lines()
    {
        let bubble = icons.parse_string_for_chat_bubble(line, &colors);
        let log = icons.parse_string_for_chat_log(line, &colors, &mut |name| {
            let t = (client.textures.borrow_mut()).get_shared_texture(&client.fs, Some(name))?;
            let t = t.borrow();
            Some((t.width, t.height))
        });
        let _ = writeln!(out, "BUBBLE {bubble}\nLOG {log}");
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    match a {
        [_, case, root, scratch, save, lines, textures] if case == "chatinit" => Some(chatinit(
            Path::new(root),
            scratch,
            Path::new(save),
            Path::new(lines),
            textures,
        )),
        _ => None,
    }
}

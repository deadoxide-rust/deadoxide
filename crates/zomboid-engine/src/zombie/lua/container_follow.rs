//! What the menu session's Lua changed in the containers of the map and of the player, on its way to the world scene
//! and the save (in the original both are the one IsoWorld), and the sprite a filled shelf shows
//! (zombie.iso.ContainerOverlays.updateContainerOverlaySprite).
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use super::client_boot::MenuSession;
use super::exposed_boot::worn_set_item;
use super::exposed_doors::{change_at, on, room_index, with_room, WorldRequest};
use super::exposed_methods::npe;
use super::exposed_player::{script_of, MapObjectObject};
use super::exposed_world::{the, ContainerOverlaysObject};
use super::exposer::{Fail, JavaStatics};
use super::floor_items::with_factory;
use super::item_place::not_ported;
use crate::java_nio::ByteBuffer;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::inventory::inventory_item::ItemKind;
use crate::zombie::inventory::item_container::ItemContainer;
use crate::zombie::inventory::item_picker_roll::script_complex;
use crate::zombie::inventory::runtime::dress_up::PlayerInventoryBlob;
use crate::zombie::iso::chunk_save::{ClassSave, MannequinSave, WORLD_VERSION};
use crate::zombie::iso::container_overlays::{ContainerOverlay, ContainerOverlayEntry};
use crate::zombie::iso::iso_object::ObjectKind;
use crate::zombie::scripting::objects::resource_location::ResourceLocation;
use crate::zombie::util::location_rng::LocationRng;
use crate::zombie::util::string_utils::is_null_or_whitespace;

/// The player's items, `leftHandItem`, `rightHandItem` and the worn items (indexes into `saved_items`).
pub type GivenInventory = (
    ItemContainer,
    Option<usize>,
    Option<usize>,
    Vec<(ResourceLocation, usize)>,
);

thread_local! {
    /// The squares where a container was flagged as changed or a table was asked for since the last look: only they
    /// are looked at each frame, not every square Lua knows
    static TOUCHED: RefCell<BTreeSet<(i32, i32, i32)>> = const { RefCell::new(BTreeSet::new()) };
}

/// The square at `at` has something for the next `changed_containers`.
pub(super) fn touch(at: (i32, i32, i32)) {
    TOUCHED.with_borrow_mut(|t| t.insert(at));
}

/// Every container of the map that changed since the last call becomes a request to the world scene.
pub(super) fn changed_containers(s: &Rc<JavaStatics>) {
    let mut found = Vec::new();
    let touched: Vec<_> = {
        let squares = s.state.squares.borrow();
        let touched = TOUCHED.take().into_iter();
        touched
            .filter_map(|at| Some((at, squares.get(&at)?.clone())))
            .collect()
    };
    for (at, q) in &touched {
        let mut here = Vec::new();
        q.changed_containers(&mut here);
        found.extend(here.into_iter().map(|c| (*at, c)));
    }
    changed_corpses(s);
    if let Err(e) = super::building::changed_mod_data(s, &touched) {
        eprintln!("a table of the map is not written: {e:?}");
        // the squares after the failed one are looked at the next time
        touched.iter().for_each(|(at, _)| touch(*at));
    }
    for (at, (index, number, c)) in found {
        let mut not_written = Vec::new();
        let made = with_factory(s, |factory| {
            let c = c.c.borrow();
            let (raw, _) = c.save_items(factory, &mut not_written)?;
            Ok(ItemContainer {
                id: c.id,
                container_position: c.container_position.clone(),
                draw_clean: c.draw_clean,
                ..ItemContainer::from_saved_bytes(&raw, factory)?
            })
        });
        tell_not_written(s, at, not_written);
        match made {
            // a look inside (`setDrawDirty`, a list made) is no change
            Ok(now) if now.raw == c.c.borrow().raw => {}
            Ok(now) => {
                let class = mannequin_wears(s, at, index, &c.c.borrow().raw, &now);
                let old = std::mem::replace(&mut c.c.borrow_mut().raw, now.raw.clone());
                let mut older = c.older.borrow_mut();
                older.retain(|r| *r != now.raw);
                older.push(old);
                drop(older);
                match class {
                    Ok(Some(class)) => {
                        let class = Box::new(class);
                        let r = WorldRequest::Class { at, index, class };
                        s.state.world_requests.borrow_mut().push(r);
                    }
                    Ok(None) => {}
                    Err(e) => {
                        eprintln!("the mannequin at {at:?} is not written: {e:?}");
                        continue;
                    }
                }
                s.state
                    .world_requests
                    .borrow_mut()
                    .push(WorldRequest::Container {
                        at,
                        index,
                        number,
                        container: Box::new(now),
                    });
            }
            Err(e) => eprintln!("the container at {at:?} is not written: {e:?}"),
        }
    }
}

/// What a mannequin wears after its container changed, as its `save` leaves it: `checkClothing` for the items that are
/// gone, then `setWornItem` of each item of the container. None: the object is no mannequin.
fn mannequin_wears(
    s: &Rc<JavaStatics>,
    at: (i32, i32, i32),
    index: usize,
    before: &[u8],
    now: &ItemContainer,
) -> Result<Option<ClassSave>, Fail> {
    let grid = s.state.world_grid.borrow().clone().ok_or_else(npe)?;
    let mannequin = {
        let mut grid = grid.borrow_mut();
        let q = grid.square_mut(at).ok_or_else(npe)?;
        let o = q.objects.get(index).ok_or_else(npe)?;
        if !matches!(o.kind, ObjectKind::IsoMannequin) {
            return Ok(None);
        }
        match o.save.as_ref().map(|v| &v.class) {
            Some(ClassSave::Mannequin(m)) => (**m).clone(),
            _ => MannequinSave::default(),
        }
    };
    let mut worn: Vec<(ResourceLocation, i32)> = Vec::new();
    if !before.is_empty() {
        let was = with_factory(s, |f| {
            ItemContainer::default().load(&mut ByteBuffer::wrap(before), WORLD_VERSION, f)
        })?;
        for (location, i) in &mannequin.worn_items {
            let item = usize::try_from(*i).ok().and_then(|i| was.get(i)?.as_ref());
            let item = item.filter(|w| now.items.iter().any(|i| i.id == w.id));
            if let (Some(item), Ok(location)) = (item, ResourceLocation::of(location)) {
                worn.push((location, item.id));
            }
        }
    }
    let client = s.state.client.borrow().clone();
    let shared = client.as_ref().and_then(|c| c.shared.get());
    let scripts = &shared.ok_or_else(npe)?.scripts;
    let group = s.state.body_locations.borrow_mut().get_group("Human")?;
    for item in now.items.iter().filter(|i| i.visual.is_some()) {
        let key = match item.kind {
            ItemKind::Clothing(..) => "bodylocation",
            ItemKind::Container(_) => "canbeequipped",
            _ => continue,
        };
        let script = script_of(scripts, item).map_err(|e| not_ported(&e))?;
        let location = script_complex(script, key).map(crate::java::trim);
        if let Some(location) = location.and_then(|l| ResourceLocation::of(l).ok()) {
            worn_set_item(&group, &mut worn, location, Some(item.id), |a, b| a == b)?;
        }
    }
    let saved = |id: i32| now.items.iter().position(|i| i.id == id);
    let class = ClassSave::Mannequin(Box::new(MannequinSave {
        worn_items: worn
            .into_iter()
            .map(|(l, id)| (l.to_string(), saved(id).map_or(-1, |i| i as i16)))
            .collect(),
        ..mannequin
    }));
    let left = class.clone();
    change_at(s, at, index, |o| {
        o.save.get_or_insert_default().class = left;
    })?;
    Ok(Some(class))
}

fn tell_not_written(s: &JavaStatics, at: (i32, i32, i32), not_written: Vec<String>) {
    for e in not_written {
        // once: Lua looks into the same container each frame
        if !s
            .state
            .unsaved_items
            .borrow_mut()
            .insert(format!("{at:?} {e}"))
        {
            continue;
        }
        eprintln!("an item of the container at {at:?} is saved without its last changes: {e}");
    }
}

/// The same of the corpses' containers.
fn changed_corpses(s: &JavaStatics) {
    let near: Vec<_> = (s.state.corpses.borrow().values().flatten().cloned()).collect();
    for o in near {
        let Some(corpse) = o.corpse.as_ref().filter(|c| !c.waits()) else {
            continue;
        };
        let Some(c) = o.containers(s).ok().and_then(|c| c.first().cloned()) else {
            continue;
        };
        if !c.changed.take() {
            continue;
        }
        let mut not_written = Vec::new();
        let made = corpse.request(s, o.at, &c, &mut not_written);
        tell_not_written(s, o.at, not_written);
        match made {
            Ok(r) => {
                let WorldRequest::Corpse { body, .. } = &r else {
                    continue;
                };
                let raw = body.container.as_ref().map(|c| c.raw.clone());
                // a look inside is no change
                if raw.as_ref() == Some(&c.c.borrow().raw) {
                    continue;
                }
                c.c.borrow_mut().raw = raw.unwrap_or_default();
                s.state.world_requests.borrow_mut().push(r);
            }
            Err(e) => eprintln!("the corpse at {:?} is not written: {e:?}", o.at),
        }
    }
}

impl MenuSession {
    /// zombie.characters.IsoPlayer.save, its inventory part: what the player carries, wears and holds in the session,
    /// when that is not what the last call gave.
    pub fn changed_inventory(&mut self) -> Option<PlayerInventoryBlob> {
        let p = self.world_load.player0.clone()?;
        let ip = p.player.borrow();
        let c = &ip.character;
        // a new game's inventory is read back from the save first
        if c.inventory.items.is_empty() && c.saved_items.is_empty() {
            return None;
        }
        let now = (
            c.inventory.clone(),
            c.left_hand,
            c.right_hand,
            ip.worn_items.clone(),
        );
        if self.world_load.inventory_given.as_ref() == Some(&now) {
            return None;
        }
        let mut not_written = Vec::new();
        let made = with_factory(&self.lm.statics, |factory| {
            c.inventory.save_items(factory, &mut not_written)
        });
        let blob = match made {
            Ok((container, saved)) => {
                // `saved_items` is `items` with the ones that could not be created
                let in_items = |i: usize| {
                    let before = c.saved_items.get(..i)?;
                    c.saved_items.get(i)?.as_ref()?;
                    Some(before.iter().filter(|o| o.is_some()).count())
                };
                let index = |i: Option<usize>| i.and_then(in_items).map_or(-1, |i| i as i32);
                let in_saved = |i: Option<usize>| {
                    let at = i.and_then(in_items);
                    let at = at.and_then(|i| saved.iter().position(|s| *s == i));
                    at.map_or(-1, |i| i as i16)
                };
                Some(PlayerInventoryBlob {
                    container,
                    left_hand: index(c.left_hand),
                    right_hand: index(c.right_hand),
                    worn: ip
                        .worn_items
                        .iter()
                        .map(|(l, i)| (l.to_string(), in_saved(Some(*i))))
                        .collect(),
                    primary: in_saved(c.left_hand),
                    secondary: in_saved(c.right_hand),
                })
            }
            Err(e) => {
                eprintln!("the player's inventory is not written: {e:?}");
                None
            }
        };
        drop(ip);
        for e in not_written {
            eprintln!("an item of the player is saved without its last changes: {e}");
        }
        self.world_load.inventory_given = Some(now);
        blob
    }
}

/// zombie.iso.ContainerOverlays.ContainerOverlay.pickRandom, with getEntries
fn pick_random(
    overlay: &ContainerOverlay,
    room: &str,
    (x, y, z): (i32, i32, i32),
) -> Option<ContainerOverlayEntry> {
    let entries: Vec<&ContainerOverlayEntry> = overlay
        .entries
        .iter()
        .filter(|e| {
            e.room
                .as_ref()
                .is_some_and(|r| crate::java::equals_ignore_case(r, room))
        })
        .collect();
    if entries.is_empty() {
        return None;
    }
    let n = LocationRng::default().next_int_at(entries.len() as i32, x, y, z);
    entries.get(n as usize).map(|e| (*e).clone())
}

/// zombie.iso.ContainerOverlays.updateContainerOverlaySprite, then IsoObject.setOverlaySprite with no colour
pub(super) fn update_container_overlay_sprite(
    s: &Rc<JavaStatics>,
    obj: &Rc<dyn Userdata>,
) -> Result<(), Fail> {
    let class = obj.class().name;
    if class.ends_with(".IsoStove") || class.ends_with(".IsoFeedingTrough") {
        return Ok(());
    }
    let o = obj
        .as_any()
        .downcast_ref::<MapObjectObject>()
        .ok_or_else(npe)?;
    let count = o
        .containers(s)?
        .first()
        .map_or(0, |c| c.c.borrow().items.len());
    let (sprite, room) = on(s, o, |q, o, _, t| {
        let sprite = o.sprite.and_then(|r| t.sprites.sprite(r).name.clone());
        Ok((sprite, room_index(q)))
    })?;
    let room = room
        .map(|r| with_room(s, r, |r| r.name.clone()))
        .transpose()?;
    let mut overlay_sprite_name = None;
    if let (Some(sprite), true) = (sprite, count > 0) {
        let overlay = match the(s, "zombie.iso.ContainerOverlays") {
            Object::Userdata(u) => u
                .as_any()
                .downcast_ref::<ContainerOverlaysObject>()
                .and_then(|c| c.0.borrow().overlay_map.get(&sprite).cloned()),
            _ => None,
        };
        if let Some(overlay) = overlay {
            let entry = pick_random(&overlay, room.as_deref().unwrap_or("other"), o.at)
                .or_else(|| pick_random(&overlay, "other", o.at));
            if let Some(entry) = entry {
                overlay_sprite_name = entry.many_items;
                if entry.few_items.is_some() && count < 7 {
                    overlay_sprite_name = entry.few_items;
                }
            }
        }
    }
    let name = overlay_sprite_name.filter(|n| !is_null_or_whitespace(Some(n)));
    let name = match name {
        Some(n) if super::instance_item::shared_texture(s, &n)?.is_none() => None,
        n => n,
    };
    set_overlay_sprite(s, o, name)
}

/// zombie.iso.IsoObject.setOverlaySprite(String, -1, -1, -1, -1, true)
pub(super) fn set_overlay_sprite(
    s: &Rc<JavaStatics>,
    o: &MapObjectObject,
    name: Option<String>,
) -> Result<(), Fail> {
    let same = on(s, o, |_, o, _, t| {
        let save = o.save.as_ref();
        let now = save.and_then(|v| v.overlay_sprite);
        let same_color = save.is_none_or(|v| v.overlay_sprite_color.is_none());
        Ok(match (&name, now) {
            (None, now) => now.is_none(),
            (Some(n), Some(r)) => same_color && t.sprites.sprite(r).name.as_ref() == Some(n),
            _ => false,
        })
    })?;
    if same {
        return Ok(());
    }
    let sprite = match &name {
        Some(n) => {
            let tables = s.state.world_tables.borrow().clone().ok_or_else(npe)?;
            let mut tables = tables.borrow_mut();
            let Some(Ok(t)) = tables.as_mut() else {
                return Err(npe());
            };
            Some(t.sprites.get_sprite(n))
        }
        None => None,
    };
    let (at, index) = (o.at, o.index.get());
    change_at(s, at, index, |o| {
        let save = o.save.get_or_insert_default();
        save.overlay_sprite = sprite;
        save.overlay_sprite_color = None;
    })?;
    s.state
        .world_requests
        .borrow_mut()
        .push(WorldRequest::Overlay { at, index, name });
    Ok(())
}

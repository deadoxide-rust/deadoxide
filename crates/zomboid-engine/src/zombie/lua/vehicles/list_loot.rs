//! The containers of a building a story fills from a list of its own (`ItemPickerJava.rooms`): RBSafehouse and
//! RandomizedBuildingBase.spawnItemsInContainers. The list is rolled where the tables are, away from the frame.
use super::basic_building::{Run, Seen};
use super::zone_story_host::method;
use super::Cx;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::inventory::item_container::ItemContainer;
use crate::zombie::lua::container_follow::update_container_overlay_sprite;
use crate::zombie::lua::exposed_doors::At;
use crate::zombie::lua::exposer::Fail;
use crate::zombie::lua::floor_items::with_factory;
use crate::zombie::lua::item_place::loose_item;
use std::rc::Rc;

/// A container of the map to be filled from a list.
pub struct ListRequest {
    pub list: &'static str,
    pub at: At,
    pub container_type: String,
    pub capacity: i32,
    container: Rc<dyn Userdata>,
    /// The object that has it
    holder: Rc<dyn Userdata>,
    /// It loses what it has first
    emptied: bool,
    /// updateOverlaySprite after it
    overlay: bool,
}

impl ListRequest {
    /// ItemPickerJava.fillContainerType(list, container, "", null), and explored. `None`: the list knows no such
    /// container, which is left alone.
    pub fn fill(&self, cx: &mut Cx, loot: Option<&[u8]>) -> Result<(), Fail> {
        let Some(raw) = loot else { return Ok(()) };
        let made = with_factory(cx.s, |f| ItemContainer::from_saved_bytes(raw, f))?;
        if self.emptied {
            method(cx, &self.container, "removeAllItems", &[])?;
        }
        for item in made.items {
            let item = Object::Userdata(loose_item(item)?);
            method(cx, &self.container, "AddItem", &[item])?;
        }
        if self.overlay {
            update_container_overlay_sprite(cx.s, &self.holder)?;
        }
        let explored = [Object::Boolean(true)];
        method(cx, &self.container, "setExplored", &explored)?;
        Ok(())
    }
}

impl Run<'_, '_, '_> {
    fn ask_list(
        &mut self,
        at: At,
        o: &Seen,
        list: &'static str,
        emptied: bool,
        overlay: bool,
    ) -> Result<(), Fail> {
        let (Some(container), Some(kind)) = (self.container(at, o)?, o.container.clone()) else {
            return Ok(());
        };
        let holder = self.held(at, o)?;
        let capacity = match method(self.h.cx, &container, "getCapacity", &[])? {
            Object::Number(n) => n as i32,
            _ => 0,
        };
        self.h.cx.world().lists.borrow_mut().push(ListRequest {
            list,
            at,
            container_type: kind,
            capacity,
            container,
            holder,
            emptied,
            overlay,
        });
        Ok(())
    }

    /// The loot of RBSafehouse.randomizeBuilding, of one object
    pub(super) fn safehouse_loot(&mut self, at: At, o: &Seen) -> Result<(), Fail> {
        let own = self.b.rooms.iter().any(|r| r.holds(at));
        if o.container.is_none() || !own || self.next(100)? > 70 {
            return Ok(());
        }
        // GameTime.getWorldAgeDaysSinceBegin
        let since = self.h.cx.sandbox_int("TimeSinceApo")?;
        let days = (self.h.cx.world_age_hours() / 24.0 + f64::from((since - 1) * 30)) as i32;
        // ZombiesStageDefinitions.daysLate, daysEarly
        let list = match days {
            90.. => "SafehouseLoot_Late",
            10.. => "SafehouseLoot_Mid",
            _ => "SafehouseLoot",
        };
        self.ask_list(at, o, list, self.not_filled(at), true)
    }

    /// zombie.randomizedWorld.randomizedBuilding.RandomizedBuildingBase.spawnItemsInContainers
    pub(super) fn list_in_containers(
        &mut self,
        list: &'static str,
        chance: i32,
    ) -> Result<(), Fail> {
        for at in self.squares() {
            for o in self.look(at)? {
                if self.next(100)? <= chance
                    && o.container.is_some()
                    && self.b.rooms.iter().any(|r| r.holds(at))
                {
                    self.ask_list(at, &o, list, true, false)?;
                }
            }
        }
        Ok(())
    }
}

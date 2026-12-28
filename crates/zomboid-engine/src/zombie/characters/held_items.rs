//! What the hands of the session's player hold, as the simulated player fights with it. The session's item is the one
//! that counts: the simulated player gets a copy (`PlayerInventory::mirror_hands`), and what a blow or a shot does to
//! the weapon goes back as `CombatNews`, which the session's Lua and item code answer.
use super::player_equipment::HandSlot;
use super::player_inventory::PlayerInventory;
use super::player_runtime::LocalPlayer;
use crate::zombie::game_time::GameTime;
use crate::zombie::inventory::item_picker_roll::{script_bool, script_str};
use crate::zombie::inventory::runtime::item::{FirearmData, LiveItem, ToolHead};
use crate::zombie::inventory::runtime::Scripts;
use crate::zombie::inventory::types::hand_weapon::HandWeaponSave;
use crate::zombie::sandbox_options::SandboxOptions;
use crate::zombie::scripting::item::Item;

#[derive(Clone, Debug, PartialEq)]
pub struct HeldItem {
    pub id: i32,
    pub full_type: String,
    pub condition: i32,
    pub condition_max: i32,
    pub current_ammo_count: i32,
    /// InventoryItem.getSharpness, None without the attribute
    pub sharpness: Option<f32>,
    /// the head's condition and its maximum
    pub head: Option<(i32, i32)>,
    /// the fields of a HandWeapon, with what its parts changed
    pub weapon: Option<Box<HandWeaponSave>>,
}

/// The primary hand, then the secondary; the same item in both is told twice.
pub type HeldHands = [Option<HeldItem>; 2];

/// What the simulated player did with the weapon of the first hand.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CombatEvent {
    /// IsoLivingCharacter.AttemptAttack(chargeDelta): the hook `Attack`, whose Lua asks for the attack
    Attack(f32),
    /// SwipeStatePlayer.enter
    Swing,
    /// CombatManager.attackCollisionCheck: `OnWeaponSwingHitPoint`
    HitPoint,
    /// processMaintenanceCheck's damageCheck, of one hit
    MeleeWear,
    /// attackCollisionCheck's damageCheck of a firearm
    FirearmWear,
    /// SwipeStatePlayer.exit of an attack that reached its contact: a broken weapon leaves the hands
    Finished,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CombatNews {
    /// 1 for the first
    pub number: u32,
    /// the id of the weapon
    pub item: i32,
    pub event: CombatEvent,
}

impl HeldItem {
    fn give(&self, item: &mut LiveItem, script: &Item) {
        item.id = self.id;
        item.condition = self.condition;
        item.condition_max = self.condition_max;
        item.broken = self.condition <= 0;
        item.current_ammo_count = self.current_ammo_count;
        item.sharpness = self.sharpness;
        item.tool_head = self.head.map(|(condition, max)| ToolHead {
            condition,
            max,
            times_repaired: 0,
        });
        item.weapon_script_info = self.weapon.is_some();
        item.firearm = (self
            .weapon
            .as_ref()
            .filter(|_| script_bool(script, "isAimedFirearm")))
        .map(|w| FirearmData {
            magazine_type: script_str(script, "magazineType")
                .unwrap_or_default()
                .into(),
            have_chamber: script_bool(script, "haveChamber"),
            contains_clip: w.contains_clip,
            round_chambered: w.round_chambered,
            spent_round_chambered: w.spent_round_chambered,
            jammed: w.is_jammed,
        });
        item.mirror = Some(Box::new(self.clone()));
    }
}

impl PlayerInventory {
    /// The hands hold copies of `hands`; a copy that no hand holds leaves the inventory. An item that cannot be made
    /// leaves its hand empty and is told in the answer.
    pub fn mirror_hands(
        &mut self,
        scripts: &Scripts<'_>,
        sandbox: &SandboxOptions,
        time: &GameTime,
        equipped_multiplier: f64,
        hands: &HeldHands,
    ) -> Result<Vec<String>, String> {
        let root = self.root;
        self.with_equipment_world(scripts, sandbox, time, equipped_multiplier, |w, e| {
            let mut handles = [None; 2];
            let mut failed = Vec::new();
            w.session = true;
            for (slot, held) in hands.iter().enumerate() {
                let Some(held) = held else { continue };
                if slot == 1 && hands[0].as_ref().is_some_and(|h| h.id == held.id) {
                    handles[1] = handles[0];
                    continue;
                }
                let known = w.items.iter().position(|i| {
                    i.mirror.is_some() && i.id == held.id && i.full_type == held.full_type
                });
                let made = match known {
                    Some(i) => Ok(Some(i)),
                    None => w.create_item(&held.full_type),
                };
                let id = match made {
                    Ok(Some(id)) => id,
                    Ok(None) => {
                        failed.push(format!("{}: no such item", held.full_type));
                        continue;
                    }
                    Err(e) => {
                        failed.push(format!("{}: {e}", held.full_type));
                        continue;
                    }
                };
                let script = w.scripts.item(w.items[id].script);
                held.give(&mut w.items[id], script);
                if w.items[id].container != Some(root) {
                    w.items[id].container = Some(root);
                    w.containers[root].items.push(id);
                }
                handles[slot] = Some(id);
            }
            w.session = false;
            for (slot, id) in [HandSlot::Primary, HandSlot::Secondary]
                .into_iter()
                .zip(handles)
            {
                e.set_hand(w, root, slot, id)?;
            }
            for id in w.containers[root].items.clone() {
                if w.items[id].mirror.is_some() && !handles.contains(&Some(id)) {
                    w.remove_item(root, id)?;
                }
            }
            Ok(failed)
        })
    }
}

impl LocalPlayer {
    /// The id of the session's weapon in the first hand.
    pub fn mirrored_weapon(&self) -> Option<i32> {
        let item = (self.inventory.items()).get(self.inventory.equipment().primary()?)?;
        (item.mirror.as_ref())
            .filter(|m| m.weapon.is_some())
            .map(|m| m.id)
    }

    /// Tells the session what happened to its weapon; nothing for a weapon of the port's own inventory.
    pub fn tell_combat(&mut self, event: CombatEvent) {
        let Some(item) = self.mirrored_weapon() else {
            return;
        };
        if self.combat_news.len() == 64 {
            self.combat_news.remove(0);
        }
        self.combat_news.push(CombatNews {
            number: self.combat_news.last().map_or(0, |n| n.number) + 1,
            item,
            event,
        });
    }
}

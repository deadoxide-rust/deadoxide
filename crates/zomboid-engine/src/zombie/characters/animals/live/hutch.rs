//! zombie.iso.objects.IsoHutch: the animals inside, the nest boxes and the dirt. Only the master object has this
//! state; the sprites of the others follow [`Effect::HutchDoors`]. Position maps are `HashMap<Integer, ...>` in the
//! original, whose order for these small numbers is the ascending one kept here.
use std::collections::BTreeMap;

use super::ground::{Cx, Effect, EggHatch, ItemKey, Key, Square};
use super::LiveAnimals;
use crate::java;
use crate::java_nio::{write_string, ByteBufferWriter};
use crate::zombie::characters::animals::animal_gene::check_genetic_disorder;
use crate::zombie::characters::animals::iso_animal::IsoAnimal;

/// `NestBox.maxEggs`
const MAX_EGGS: usize = 10;

/// What the code reads of a definition of `HutchDefinitions.hutchs`
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HutchDef {
    pub name: String,
    pub max_animals: i32,
    pub max_nest_box: i32,
    pub enter_spot: (i32, i32),
}

/// zombie.iso.objects.IsoHutch.NestBox
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NestBox {
    pub animal: Option<Key>,
    pub eggs: Vec<ItemKey>,
}

/// The fields of the master zombie.iso.objects.IsoHutch
#[derive(Clone, Debug, PartialEq)]
pub struct IsoHutch {
    /// `getSquare()`, `savedX`, `savedY`, `savedZ`
    pub square: Square,
    pub def: HutchDef,
    pub open: bool,
    pub open_egg_hatch: bool,
    pub animal_inside: BTreeMap<i32, Key>,
    /// `deadBodiesInside`: the animals whose body lies there
    pub dead_bodies_inside: BTreeMap<i32, Key>,
    pub animal_outside: Vec<Key>,
    pub last_hour_check: i32,
    pub exit_timer: f32,
    pub nest_boxes: Vec<NestBox>,
    pub nest_box_dirt: f32,
    pub hutch_dirt: f32,
}

impl IsoHutch {
    /// zombie.iso.objects.IsoHutch(sq, north, mainSprite, def, null)
    pub fn new(square: Square, def: HutchDef) -> Self {
        let boxes = usize::try_from(def.max_nest_box + 1).unwrap_or(0);
        IsoHutch {
            square,
            def,
            open: false,
            open_egg_hatch: false,
            animal_inside: BTreeMap::new(),
            dead_bodies_inside: BTreeMap::new(),
            animal_outside: Vec::new(),
            last_hour_check: -1,
            exit_timer: 0.0,
            nest_boxes: vec![NestBox::default(); boxes],
            nest_box_dirt: 0.0,
            hutch_dirt: 0.0,
        }
    }

    /// zombie.iso.objects.IsoHutch.haveRoomForNewEggs
    pub fn have_room_for_new_eggs(&self) -> bool {
        self.nest_boxes.iter().any(|n| n.eggs.len() < MAX_EGGS)
    }

    /// `getSquare() + (getEnterSpotX(), getEnterSpotY())`
    pub fn entry(&self) -> Square {
        let (x, y, z) = self.square;
        (x + self.def.enter_spot.0, y + self.def.enter_spot.1, z)
    }

    /// Drops the handles to animals that left the game
    pub(super) fn forget(&mut self, gone: &[Key]) {
        self.animal_inside.retain(|_, k| !gone.contains(k));
        self.dead_bodies_inside.retain(|_, k| !gone.contains(k));
        self.animal_outside.retain(|k| !gone.contains(k));
        for nest in &mut self.nest_boxes {
            nest.animal = nest.animal.filter(|k| !gone.contains(k));
        }
    }
}

impl LiveAnimals {
    /// zombie.iso.objects.IsoHutch.update of a master hutch
    pub fn update_hutch(&mut self, sq: Square, cx: &mut Cx) -> Result<(), String> {
        let hour = cx.tick.env.hour;
        let Some(h) = self.hutches.get_mut(&sq) else {
            return Ok(());
        };
        let hour_grow = hour != h.last_hour_check;
        h.last_hour_check = hour;
        let prob = (8000 - h.animal_inside.len() as i32 * 100).max(4500);
        if !h.animal_inside.is_empty() && cx.rand.next_bool(prob) {
            h.hutch_dirt = java::math_min_f32(h.hutch_dirt + 1.0, 100.0);
        }
        for (position, id) in h.animal_inside.clone() {
            if self.get(id).is_none() {
                continue;
            }
            if self.a(id).nest_box > -1 {
                if let Some(h) = self.hutches.get_mut(&sq) {
                    h.animal_inside.remove(&position);
                }
                continue;
            }
            self.m(id).animal.data.hutch_position = position;
            self.update_animal_inside(sq, id, hour_grow, cx)?;
            let body = self.hutches[&sq].dead_bodies_inside.contains_key(&position);
            if self.a(id).is_dead() && !body {
                self.lay_body(sq, position, id);
            }
        }
        for i in 0..self.hutches[&sq].nest_boxes.len() {
            let Some(id) = self.hutches[&sq].nest_boxes[i].animal else {
                continue;
            };
            let nest = self.a(id).nest_box;
            let known = usize::try_from(nest)
                .ok()
                .filter(|n| *n < self.hutches[&sq].nest_boxes.len());
            let Some(nest) = known else {
                continue;
            };
            self.update_animal_inside(sq, id, hour_grow, cx)?;
            if self.a(id).animal.health <= 0.0 {
                if let Some(h) = self.hutches.get_mut(&sq) {
                    h.nest_boxes[nest].animal = None;
                }
                self.m(id).nest_box = -1;
                self.add_animal_inside(sq, id, cx)?;
                break;
            }
        }
        let mult = cx.mult();
        let Some(h) = self.hutches.get_mut(&sq) else {
            return Ok(());
        };
        if h.exit_timer > 0.0 {
            h.exit_timer = java::math_max_f32(0.0, h.exit_timer - mult);
        } else if !h.animal_inside.is_empty() {
            let inside: Vec<Key> = h.animal_inside.values().copied().collect();
            let alive = inside
                .into_iter()
                .filter(|k| self.get(*k).is_some_and(|a| !a.is_dead()));
            let (roosters, hens): (Vec<Key>, Vec<Key>) = alive.partition(|k| {
                let a = &self.a(*k).animal;
                !a.female && !a.is_baby()
            });
            let choices = if roosters.is_empty() { hens } else { roosters };
            if !choices.is_empty() {
                let i = cx.rand.next_range(0, choices.len() as i32) as usize;
                self.check_animal_exit_hutch(sq, choices[i], cx);
            }
        }
        // NestBox.update
        for i in 0..self.hutches[&sq].nest_boxes.len() {
            for egg in self.hutches[&sq].nest_boxes[i].eggs.clone() {
                // the shell stays in the nest and its hours start again, as in the original
                if let Some(hatch) = cx.ground.update_egg(egg)? {
                    let baby = self.hatch(&hatch, (0, 0, 0), cx)?;
                    self.add_animal_inside(sq, baby, cx)?;
                }
            }
        }
        Ok(())
    }

    /// zombie.inventory.types.Food.checkEggHatch: the baby of a fertilized egg
    pub fn hatch(&mut self, egg: &EggHatch, at: Square, cx: &mut Cx) -> Result<Key, String> {
        let env = cx.tick.env;
        let (kind, breed) = (egg.animal.as_str(), Some(egg.breed.as_str()));
        let mut baby = IsoAnimal::new_of_breed(at, kind, breed, cx.defs, &env, cx.rand)?;
        baby.full_genome = Default::default();
        for gene in &egg.genome {
            let name = gene.name.clone().unwrap_or_default();
            baby.full_genome.put(name, gene.clone());
        }
        baby.attach_back_to_mother = egg.mother_id;
        check_genetic_disorder(&baby.full_genome, &mut baby.genetic_disorder);
        Ok(self.insert(baby))
    }

    /// `deadBodiesInside.put(position, new IsoDeadBody(animal, false, false))`
    fn lay_body(&mut self, sq: Square, position: i32, id: Key) {
        if let Some(h) = self.hutches.get_mut(&sq) {
            h.dead_bodies_inside.insert(position, id);
        }
        self.effects.push(Effect::DiedInHutch {
            animal: id,
            hutch: sq,
            position,
        });
    }

    /// zombie.iso.objects.IsoHutch.updateAnimalInside
    fn update_animal_inside(
        &mut self,
        sq: Square,
        id: Key,
        hour_grow: bool,
        cx: &mut Cx,
    ) -> Result<(), String> {
        if self.a(id).is_dead() {
            return Ok(());
        }
        let env = cx.tick.env;
        let mult = cx.mult();
        if self.a(id).nest_box > -1 {
            let a = self.m(id);
            let left = java::math_max_f32(0.0, a.egg_timer_in_hutch as f32 - mult) as i32;
            a.egg_timer_in_hutch = left;
            if cx.rand.next_bool(300) {
                if let Some(h) = self.hutches.get_mut(&sq) {
                    h.nest_box_dirt = java::math_min_f32(h.nest_box_dirt + 1.0, 100.0);
                }
            }
            if left <= 0 {
                self.hutch_add_egg(sq, id, cx)?;
            }
        }
        if (self.a(id).animal.adef).is_inside_hutch_time(None, env.hour) {
            self.update_stress(id, cx);
        } else {
            self.m(id).animal.change_stress(mult / 15000.0);
        }
        // updateAnimalHealthInside
        let h = &self.hutches[&sq];
        let (hutch_dirt, open) = (h.hutch_dirt, h.open);
        let dirt = if self.a(id).nest_box > -1 {
            h.nest_box_dirt
        } else {
            hutch_dirt
        };
        if dirt > 20.0 && cx.rand.next_bool(250 - dirt as i32) {
            let a = &mut self.m(id).animal;
            a.set_health(a.health - 0.01 * (dirt / 1000.0) * mult);
        }
        if hour_grow {
            self.update_health(id);
        }
        if self.a(id).animal.health <= 0.0 {
            self.kill_animal_in_hutch(sq, id);
        }
        self.check_eggs(id, env.calendar_millis, env.month, false, cx)?;
        if !hour_grow {
            return Ok(());
        }
        let resting = self.a(id).hutch.is_some() || self.a(id).is_animal_sitting();
        let a = &mut self.m(id).animal;
        a.check_fertilized_time();
        if hutch_dirt < 20.0 {
            let health = a.health + a.get_health_loss(Some(1.0));
            a.set_health(java::math_min_f32(1.0, health));
        }
        a.hours_survived += 1.0;
        a.update_hunger_and_thirst(&env, false, resting);
        if open {
            self.check_killed_by_meta_predator(id, env.hour, cx)?;
        }
        let a = &mut self.m(id).animal;
        if a.data.age != a.get_days_survived() {
            let modifier = IsoAnimal::get_age_grow_modifier(&env);
            a.data.age = (a.get_days_survived() as f32 + (modifier - 1.0)) as i32;
            a.hours_survived = f64::from(a.data.age.wrapping_mul(24));
            self.grow_up(id, false, cx)?;
        }
        Ok(())
    }

    /// zombie.iso.objects.IsoHutch.doMeta
    pub fn hutch_do_meta(&mut self, sq: Square, hours: i32, cx: &mut Cx) {
        let Some(h) = self.hutches.get_mut(&sq) else {
            return;
        };
        for _ in 0..hours {
            let prob = (25 - (h.animal_inside.len() + h.animal_outside.len()) as i32).min(10);
            if cx.rand.next_bool(prob) {
                h.hutch_dirt = java::math_min_f32(h.hutch_dirt + 1.0, 100.0);
            }
            if cx.rand.next_bool(prob) {
                h.nest_box_dirt = java::math_min_f32(h.nest_box_dirt + 1.0, 100.0);
            }
        }
    }

    /// zombie.iso.objects.IsoHutch.killAnimal
    pub fn kill_animal_in_hutch(&mut self, sq: Square, id: Key) {
        let a = &mut self.m(id).animal;
        a.set_health(0.0);
        let position = a.data.hutch_position;
        self.lay_body(sq, position, id);
    }

    /// zombie.iso.objects.IsoHutch.checkAnimalExitHutch
    fn check_animal_exit_hutch(&mut self, sq: Square, id: Key, cx: &mut Cx) -> bool {
        let Some((open, entry)) = self.hutches.get(&sq).map(|h| (h.open, h.entry())) else {
            return false;
        };
        let a = self.m(id);
        if a.is_dead() {
            return false;
        }
        let mut exit = false;
        let forced = &mut a.behavior.forced_outside_hutch;
        if *forced > 0 && cx.tick.env.calendar_millis > *forced {
            exit = true;
            *forced = 0;
        }
        let outside = !a.animal.adef.is_inside_hutch_time(None, cx.tick.env.hour);
        if a.behavior.forced_outside_hutch == 0 && outside && open && a.nest_box == -1 {
            exit = true;
        }
        if !exit || !open || !cx.ground.loaded(entry) || a.nest_box > -1 {
            return false;
        }
        self.release_animal(sq, id, cx);
        let timer = cx.rand.next_float(200.0, 300.0);
        if let Some(h) = self.hutches.get_mut(&sq) {
            h.exit_timer = timer;
        }
        true
    }

    /// zombie.iso.objects.IsoHutch.releaseAnimal: at the entry spot, when that square is loaded
    pub fn release_animal(&mut self, sq: Square, id: Key, cx: &mut Cx) {
        let Some(entry) = self.hutches.get(&sq).map(IsoHutch::entry) else {
            return;
        };
        if !cx.ground.loaded(entry) {
            return;
        }
        let a = self.m(id);
        a.hutch = None;
        a.animal.data.preferred_hutch_position = -1;
        a.animal.data.enter_hutch_timer_after_destroy = 300;
        (a.animal.x, a.animal.y, a.animal.z) = (entry.0 as f32, entry.1 as f32, entry.2 as f32);
        a.animal.state_event_delay_timer = 0.0;
        let position = std::mem::replace(&mut a.animal.data.hutch_position, -1);
        self.add_to_world(id);
        if let Some(h) = self.hutches.get_mut(&sq) {
            h.animal_inside.remove(&position);
            h.animal_outside.push(id);
        }
    }

    /// zombie.iso.objects.IsoHutch.removeAnimal: a hand took it, or its body
    pub fn hutch_remove_animal(&mut self, sq: Square, id: Key) {
        let a = self.m(id);
        a.hutch = None;
        let position = std::mem::replace(&mut a.animal.data.hutch_position, -1);
        if let Some(h) = self.hutches.get_mut(&sq) {
            h.animal_inside.remove(&position);
            h.dead_bodies_inside.remove(&position);
        }
    }

    /// `eggTime = now + Rand.Next(0, 86400)` of an animal that leaves its nest box
    fn next_egg_time(&mut self, id: Key, cx: &mut Cx) {
        let now = (cx.tick.env.calendar_millis / 1000) as i32;
        let wait = cx.rand.next_range(0, 86400);
        let a = self.m(id);
        a.nest_box = -1;
        a.animal.data.egg_time = i64::from(now.wrapping_add(wait));
    }

    /// zombie.iso.objects.IsoHutch.tryFindAndRemoveAnimalFromNestBox
    pub fn try_find_and_remove_animal_from_nest_box(&mut self, sq: Square, id: Key, cx: &mut Cx) {
        let animal_id = self.a(id).animal.animal_id;
        let boxes = self.hutches.get(&sq).map_or(0, |h| h.nest_boxes.len());
        for i in 0..boxes {
            let inside = self.hutches[&sq].nest_boxes[i].animal;
            if let Some(other) = inside.filter(|k| self.a(*k).animal.animal_id == animal_id) {
                self.next_egg_time(other, cx);
                if let Some(h) = self.hutches.get_mut(&sq) {
                    h.nest_boxes[i].animal = None;
                }
            }
        }
    }

    /// zombie.iso.objects.IsoHutch.addAnimalInNestBox
    pub fn add_animal_in_nest_box(&mut self, sq: Square, id: Key, cx: &mut Cx) -> bool {
        let Some(h) = self.hutches.get_mut(&sq) else {
            return false;
        };
        let free =
            (h.nest_boxes.iter()).position(|n| n.animal.is_none() && n.eggs.len() < MAX_EGGS);
        let Some(i) = free else {
            return false;
        };
        h.nest_boxes[i].animal = Some(id);
        let timer = cx.rand.next_range(350, 600);
        let a = self.m(id);
        a.hutch = Some(sq);
        a.nest_box = i as i32;
        a.egg_timer_in_hutch = timer;
        a.animal.item_id = 0;
        let position = std::mem::replace(&mut a.animal.data.hutch_position, -1);
        if let Some(h) = self.hutches.get_mut(&sq) {
            h.animal_inside.remove(&position);
        }
        true
    }

    /// zombie.iso.objects.IsoHutch.addEgg, with removeAnimalFromNestBox
    fn hutch_add_egg(&mut self, sq: Square, id: Key, cx: &mut Cx) -> Result<(), String> {
        let egg = self.create_egg(id, cx)?;
        let nest = usize::try_from(self.a(id).nest_box).unwrap_or(usize::MAX);
        let nest_box = (self.hutches.get_mut(&sq)).and_then(|h| h.nest_boxes.get_mut(nest));
        let nest_box = nest_box.ok_or("java.lang.NullPointerException: IsoHutch.NestBox")?;
        nest_box.eggs.extend(egg);
        nest_box.animal = None;
        self.next_egg_time(id, cx);
        self.add_animal_inside(sq, id, cx)?;
        Ok(())
    }

    /// zombie.iso.objects.IsoHutch.addMetaEgg
    pub fn add_meta_egg(&mut self, sq: Square, id: Key, cx: &mut Cx) -> Result<bool, String> {
        let free = self.hutches.get(&sq).and_then(|h| {
            (h.nest_boxes.iter()).position(|n| n.animal.is_none() && n.eggs.len() < MAX_EGGS)
        });
        let Some(i) = free else {
            return Ok(false);
        };
        let egg = self.create_egg(id, cx)?;
        if let Some(h) = self.hutches.get_mut(&sq) {
            h.nest_boxes[i].eggs.extend(egg);
        }
        Ok(true)
    }

    /// zombie.iso.objects.IsoHutch.toggleDoor
    pub fn toggle_hutch_door(&mut self, sq: Square) {
        // the animals outside are called by `call_animals_to_hutch`, which needs the world
        if let Some(h) = self.hutches.get_mut(&sq) {
            h.open = !h.open;
            let open = h.open;
            self.effects.push(Effect::HutchDoors {
                hutch: sq,
                open,
                egg_hatch: false,
            });
        }
    }

    /// The loop of zombie.iso.objects.IsoHutch.toggleDoor for a hutch that opened
    pub fn call_animals_to_hutch(&mut self, sq: Square, cx: &mut Cx) {
        let Some(h) = self.hutches.get(&sq).filter(|h| h.open) else {
            return;
        };
        for id in h.animal_outside.clone() {
            if self.get(id).is_some() {
                self.call_to_hutch(id, Some(sq), false, cx);
            }
        }
    }

    /// zombie.iso.objects.IsoHutch.toggleEggHatchDoor
    pub fn toggle_egg_hatch_door(&mut self, sq: Square) {
        if let Some(h) = self.hutches.get_mut(&sq) {
            h.open_egg_hatch = !h.open_egg_hatch;
            let open = h.open_egg_hatch;
            self.effects.push(Effect::HutchDoors {
                hutch: sq,
                open,
                egg_hatch: true,
            });
        }
    }

    /// zombie.iso.objects.IsoHutch.isHutchPositionOccupied
    fn is_hutch_position_occupied(&self, h: &IsoHutch, position: i32) -> bool {
        h.animal_inside.contains_key(&position)
            || h.dead_bodies_inside.contains_key(&position)
            || self.check_nest_box_pref_position(h, position)
    }

    /// zombie.iso.objects.IsoHutch.checkNestBoxPrefPosition
    fn check_nest_box_pref_position(&self, h: &IsoHutch, position: i32) -> bool {
        h.nest_boxes.iter().filter_map(|n| n.animal).any(|k| {
            self.get(k)
                .is_some_and(|a| a.animal.data.preferred_hutch_position == position)
        })
    }

    /// zombie.iso.objects.IsoHutch.addAnimalInside, with pickRandomUnoccupiedHutchPosition
    pub fn add_animal_inside(&mut self, sq: Square, id: Key, cx: &mut Cx) -> Result<bool, String> {
        let h = self.hutches.get(&sq);
        let h = h.ok_or("java.lang.NullPointerException: IsoHutch")?;
        if h.animal_inside.values().any(|k| *k == id) {
            return Ok(false);
        }
        let mut position = self.a(id).animal.data.preferred_hutch_position;
        if position == -1 {
            position = cx.rand.next_range(0, h.def.max_animals);
        }
        if self.is_hutch_position_occupied(h, position) {
            let choices: Vec<i32> = (0..h.def.max_animals)
                .filter(|i| !self.is_hutch_position_occupied(h, *i))
                .collect();
            if choices.is_empty() {
                self.m(id).animal.data.preferred_hutch_position = position;
                return Ok(false);
            }
            position = choices[cx.rand.next(choices.len() as i32) as usize];
        }
        self.place_in_hutch(sq, id, position);
        Ok(true)
    }

    fn place_in_hutch(&mut self, sq: Square, id: Key, position: i32) {
        if let Some(h) = self.hutches.get_mut(&sq) {
            h.animal_inside.insert(position, id);
        }
        let a = self.m(id);
        a.hutch = Some(sq);
        a.animal.data.preferred_hutch_position = position;
        a.animal.data.hutch_position = position;
        a.animal.item_id = 0;
    }

    /// zombie.iso.objects.IsoHutch.addAnimalInsideFirstFreePosition
    fn add_animal_inside_first_free_position(&mut self, sq: Square, id: Key) -> bool {
        let Some(h) = self.hutches.get(&sq) else {
            return false;
        };
        for use_nest_position in [false, true] {
            let free = (0..h.def.max_animals).find(|i| {
                !h.animal_inside.contains_key(i)
                    && !h.dead_bodies_inside.contains_key(i)
                    && (use_nest_position || !self.check_nest_box_pref_position(h, *i))
            });
            if let Some(position) = free {
                self.place_in_hutch(sq, id, position);
                return true;
            }
        }
        false
    }

    /// The end of zombie.iso.objects.IsoHutch.load: the saved animals go back inside. `nests` are the animals and the
    /// eggs of the nest boxes, in order.
    pub fn load_hutch(
        &mut self,
        hutch: IsoHutch,
        animals: Vec<IsoAnimal>,
        nests: Vec<(Vec<ItemKey>, Option<IsoAnimal>)>,
        cx: &mut Cx,
    ) -> Result<(), String> {
        let sq = hutch.square;
        self.hutches.insert(sq, hutch);
        let animals: Vec<Key> = animals.into_iter().map(|a| self.insert(a)).collect();
        for (i, (eggs, animal)) in nests.into_iter().enumerate() {
            let animal = animal.map(|a| self.insert(a));
            if let Some(k) = animal {
                self.m(k).nest_box = i as i32;
            }
            if let Some(nest) = self
                .hutches
                .get_mut(&sq)
                .and_then(|h| h.nest_boxes.get_mut(i))
            {
                *nest = NestBox { animal, eggs };
            }
        }
        for id in animals {
            if !self.add_animal_inside(sq, id, cx)?
                && !self.add_animal_inside_first_free_position(sq, id)
            {
                // "can't place animal into hutch: no free position": it is lost, as in the original
                self.m(id).deleted = true;
            }
        }
        Ok(())
    }

    /// zombie.iso.objects.IsoHutch.save of a master, after `IsoObject.save`: `save_egg` writes one egg with its size
    /// (`InventoryItem.saveWithSize`)
    pub fn save_hutch(
        &self,
        sq: Square,
        sprite_name: &str,
        output: &mut ByteBufferWriter,
        now_millis: i64,
        save_egg: &mut dyn FnMut(ItemKey, &mut ByteBufferWriter) -> Result<(), String>,
    ) -> Result<(), String> {
        let h = self.hutches.get(&sq);
        let h = h.ok_or("java.lang.NullPointerException: IsoHutch")?;
        for _ in 0..3 {
            output.put_int(0);
        }
        write_string(output, Some(sprite_name));
        output.put(i8::from(h.open));
        output.put(i8::from(h.open_egg_hatch));
        output.put_int(sq.0);
        output.put_int(sq.1);
        output.put_int(sq.2);
        let position = output.position();
        output.put_int(0);
        let start = output.position();
        output.put(h.animal_inside.len() as i8);
        for id in h.animal_inside.values() {
            self.a(*id).animal.save(output, true, now_millis);
        }
        let end = output.position();
        output.set_position(position)?;
        output.put_int((end - start) as i32);
        output.set_position(end)?;
        output.put_float(h.hutch_dirt);
        output.put_float(h.nest_box_dirt);
        output.put(h.nest_boxes.len() as i8);
        for nest in &h.nest_boxes {
            output.put(nest.eggs.len() as i8);
            for egg in &nest.eggs {
                save_egg(*egg, output)?;
            }
            output.put(i8::from(nest.animal.is_some()));
            if let Some(id) = nest.animal {
                self.a(id).animal.save(output, false, now_millis);
            }
        }
        Ok(())
    }

    /// zombie.iso.objects.IsoHutch.releaseAllAnimals and dropAllEggs, then the hutch is no more
    /// (`removeHutchObject` of the master)
    pub fn remove_hutch(&mut self, sq: Square, cx: &mut Cx) -> Result<(), String> {
        let Some(h) = self.hutches.get(&sq) else {
            return Ok(());
        };
        for id in h.animal_inside.values().copied().collect::<Vec<_>>() {
            self.release_animal(sq, id, cx);
        }
        let Some(h) = self.hutches.remove(&sq) else {
            return Ok(());
        };
        for egg in h.nest_boxes.into_iter().flat_map(|n| n.eggs) {
            let at = (cx.rand.next_float(0.0, 0.8), cx.rand.next_float(0.0, 0.8));
            cx.ground.drop_egg(egg, sq, at)?;
        }
        for zone in &mut self.zones {
            zone.hutchs.retain(|h| *h != sq);
        }
        Ok(())
    }
}

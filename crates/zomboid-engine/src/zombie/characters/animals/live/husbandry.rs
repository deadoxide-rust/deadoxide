//! zombie.characters.animals.datas.AnimalData on a live animal: hunger and what it eats, eggs, milk, births, growth,
//! and the hours nobody saw. The numbers are in [`super::super::animal_data`]; here is what touches others.
use super::behavior::BaseAnimalBehavior;
use super::ground::{Cx, Effect, FertileEgg, ItemKey, ItemKind, Key, Replacement, Square, Store};
use super::{square_dist, LiveAnimals};
use crate::java;
use crate::java_calendar::compute_fields;
use crate::zombie::characters::animals::animal_data::HUNGER_PER_DRAINABLE_USE;
use crate::zombie::characters::animals::animal_gene::{
    check_genetic_disorder, init_genes_from_parents,
};
use crate::zombie::characters::animals::iso_animal::IsoAnimal;
use crate::zombie::characters::stats::CharacterStat;
use CharacterStat::{Hunger, Thirst};

const HOUR_MILLIS: i64 = 3_600_000;

impl LiveAnimals {
    /// zombie.characters.animals.datas.AnimalData.update
    pub fn update_data(&mut self, id: Key, cx: &mut Cx) -> Result<(), String> {
        let (hour_grow, grow_up) = self.m(id).animal.advance_age(&cx.tick.env);
        if hour_grow {
            self.hour_grow(id, false, cx)?;
        }
        if grow_up {
            self.grow_up(id, false, cx)?;
        }
        // checkStages
        if let Some(stage) = self.a(id).animal.stage_to_grow() {
            let stage = stage.ok_or("java.lang.NullPointerException: AnimalDefinitions")?;
            self.grow(id, &stage, cx)?;
        }
        for _ in 0..self.m(id).animal.check_pregnancy(&cx.tick.env, cx.rand) {
            self.add_baby(id, cx)?;
        }
        self.m(id).animal.plan_egg(&cx.tick.env, cx.rand);
        Ok(())
    }

    /// zombie.characters.animals.datas.AnimalData.growUp
    pub fn grow_up(&mut self, id: Key, meta: bool, cx: &mut Cx) -> Result<(), String> {
        self.m(id).animal.grow_up(&cx.tick.env)?;
        self.check_poop(id, meta, false, cx)?;
        self.m(id).animal_to_inseminate.clear();
        Ok(())
    }

    /// The square of a dung or a feather: a free one of the zone in the catch-up, else the animal's own
    fn droppings_square(&self, id: Key, meta: bool, cx: &mut Cx) -> Option<Square> {
        let mut sq = None;
        if meta {
            let mut check = 1000;
            while check > 0 && !sq.is_some_and(|s| cx.ground.is_free(s, false)) {
                sq = self.get_random_square_in_zone(id, cx);
                check -= 1;
            }
        }
        sq.or(self.a(id).current)
    }

    /// zombie.characters.animals.datas.AnimalData.checkPoop
    pub fn check_poop(
        &mut self,
        id: Key,
        meta: bool,
        force: bool,
        cx: &mut Cx,
    ) -> Result<(), String> {
        let a = self.a(id);
        let dung = a.animal.adef.dung.clone().filter(|d| !d.is_empty());
        if !force
            && (cx.rand.next(100) > 60
                || a.animal.wild
                || a.d_zone.is_none()
                || dung.is_none()
                || a.hutch.is_some()
                || cx.rand.next(100) > a.animal.adef.dung_chance_per_day)
        {
            return Ok(());
        }
        let zones = a.connected_d_zone.iter().filter_map(|z| self.zone(*z));
        let dungs: i32 = zones.map(|z| z.nb_of_dung).sum();
        if !force && a.d_zone.is_some_and(|z| dungs > self.full_zone_size(z) / 2) {
            return Ok(());
        }
        let mut size = if a.animal.is_baby() { 0.3 } else { 1.0 };
        size *= a.animal.data.size / a.animal.get_max_size();
        let dung = dung.ok_or("java.lang.NullPointerException: AnimalDefinitions.dung")?;
        match self.droppings_square(id, meta, cx) {
            Some(sq) => cx.ground.drop_item(&dung, Some(size), sq, (0.0, 0.0)),
            None => Ok(()),
        }
    }

    /// zombie.characters.animals.datas.AnimalData.dropFeather
    pub fn drop_feather(&mut self, id: Key, meta: bool, cx: &mut Cx) -> Result<(), String> {
        let a = self.a(id);
        let feather = a.animal.data.breed.feather_item.clone();
        let (Some(zone), false, None) = (a.d_zone, a.animal.wild, a.hutch) else {
            return Ok(());
        };
        let Some(feather) = feather.filter(|f| !f.is_empty()) else {
            return Ok(());
        };
        let zones = a.connected_d_zone.iter().filter_map(|z| self.zone(*z));
        let feathers: i32 = zones.map(|z| z.nb_of_feather).sum();
        if feathers > self.full_zone_size(zone) / 2 || cx.rand.next(100) >= 1 {
            return Ok(());
        }
        match self.droppings_square(id, meta, cx) {
            Some(sq) => cx.ground.drop_item(&feather, None, sq, (0.0, 0.0)),
            None => Ok(()),
        }
    }

    /// zombie.characters.animals.datas.AnimalData.hourGrow
    pub fn hour_grow(&mut self, id: Key, meta: bool, cx: &mut Cx) -> Result<(), String> {
        let env = cx.tick.env;
        let a = self.m(id);
        a.ignored_trough.clear();
        if a.animal.data.last_impregnate_time > 0 {
            a.animal.data.last_impregnate_time -= 1;
        }
        let resting = a.hutch.is_some() || a.is_animal_sitting();
        a.animal.update_hunger_and_thirst(&env, meta, resting);
        self.drop_feather(id, meta, cx)?;
        self.update_health(id);
        if meta {
            self.eat_and_drink_after_meta(id, cx)?;
        }
        let a = self.m(id);
        let has_babies = a.babies.as_ref().is_some_and(|b| !b.is_empty());
        a.animal.update_milk(&env, has_babies, cx.rand);
        if a.animal.data.breed.wool_type.is_some() && a.animal.get_max_wool() > 0.0 {
            let wool = a.animal.data.wool_qty + a.animal.get_wool_inc(&env);
            let wool = java::math_min_f32(a.animal.get_max_wool(), wool);
            a.animal.set_wool_quantity(wool, false);
        }
        self.find_female_to_inseminate(id, None, cx);
        if meta {
            // `fertilize` empties the list, so only the first gets its chance, as in the original
            let mut i = 0;
            while let Some(female) = self.a(id).animal_to_inseminate.get(i).copied() {
                self.fertilize(female, Some(id), false, cx)?;
                i += 1;
            }
            self.m(id).animal_to_inseminate.clear();
        }
        let zone_size = self.a(id).d_zone.map(|z| self.full_zone_size(z));
        let a = self.m(id);
        a.animal.small_enclosure =
            zone_size.is_some_and(|size| size < a.animal.adef.min_enclosure_size);
        if !meta {
            self.check_eggs(id, env.calendar_millis, env.month, false, cx)?;
        }
        let a = &mut self.m(id).animal;
        a.check_fertilized_time();
        a.check_old();
        a.update_weight();
        Ok(())
    }

    /// zombie.characters.animals.datas.AnimalData.updateHealth
    pub fn update_health(&mut self, id: Key) {
        let hutch = self.a(id).hutch;
        let dirt = hutch.and_then(|h| Some(self.hutches.get(&h)?.hutch_dirt));
        self.m(id).animal.update_health(dirt);
    }

    /// zombie.characters.animals.datas.AnimalData.getRegionHutch
    pub fn get_region_hutch(&self, id: Key) -> Option<Square> {
        let a = self.a(id);
        let types = a.animal.adef.hutches.as_ref()?;
        for zone in &a.connected_d_zone {
            for hutch in self.hutchs_connected(*zone) {
                if types.contains(&self.hutches.get(&hutch)?.def.name) {
                    return Some(hutch);
                }
            }
        }
        None
    }

    /// zombie.characters.animals.datas.AnimalData.checkEggs: `millis` and `month` (from 0) are the calendar's
    pub fn check_eggs(
        &mut self,
        id: Key,
        millis: i64,
        month: i32,
        meta: bool,
        cx: &mut Cx,
    ) -> Result<(), String> {
        if !(self.m(id).animal).egg_is_due(&cx.tick.env, millis, month, meta) {
            return Ok(());
        }
        let hutch = if self.a(id).animal.adef.hutches.is_some() && self.a(id).hutch.is_none() {
            self.get_region_hutch(id)
        } else {
            None
        };
        let hutch = hutch.filter(|sq| {
            (self.hutches.get(sq)).is_some_and(|h| h.open && h.have_room_for_new_eggs())
        });
        let laid = match hutch {
            Some(hutch) if meta => {
                if !self.add_meta_egg(hutch, id, cx)? {
                    self.add_egg(id, true, cx)?;
                }
                true
            }
            Some(_) => {
                self.call_to_hutch(id, None, true, cx);
                false
            }
            None => self.add_egg(id, false, cx)?,
        };
        if laid {
            let data = &mut self.m(id).animal.data;
            data.eggs_today = data.eggs_today.wrapping_add(1);
            data.egg_time = 0;
        }
        Ok(())
    }

    /// zombie.characters.animals.IsoAnimal.createEgg: `None` for an egg type that is no item
    pub fn create_egg(&mut self, id: Key, cx: &mut Cx) -> Result<Option<ItemKey>, String> {
        let a = &mut self.m(id).animal;
        let kind = a.adef.egg_type.clone().unwrap_or_default();
        let Some(egg) = cx.ground.create_egg(&kind)? else {
            return Ok(None);
        };
        let hung_mod = 1.0f32 + a.get_egg_gene_mod() / 2.0;
        let mut base_hung = 0.07f32;
        base_hung *= hung_mod;
        base_hung -= base_hung * 2.0;
        if a.data.fertilized {
            let male = a.data.male_genome.as_ref();
            let hatch = FertileEgg {
                hunger: base_hung,
                time_to_hatch: a.adef.time_to_hatch,
                animal: a.adef.baby_type.clone().unwrap_or_default(),
                breed: a.data.breed.name.clone().unwrap_or_default(),
                genome: init_genes_from_parents(&a.full_genome, male, cx.defs.genome, cx.rand)?,
                mother_id: a.animal_id,
            };
            cx.ground.fertilize_egg(egg, &hatch)?;
        }
        if a.data.clutch_size > 0 {
            a.data.clutch_size -= 1;
        }
        Ok(Some(egg))
    }

    /// zombie.characters.animals.IsoAnimal.addEgg
    pub fn add_egg(&mut self, id: Key, meta: bool, cx: &mut Cx) -> Result<bool, String> {
        if self.a(id).animal.has_disorder("noeggs") {
            return Ok(false);
        }
        if let Some(hutch) = self.a(id).hutch {
            return Ok(self.add_animal_in_nest_box(hutch, id, cx));
        }
        let egg = self.create_egg(id, cx)?;
        let egg = egg.ok_or("java.lang.NullPointerException: IsoAnimal.createEgg")?;
        let a = self.a(id);
        let drop_at = if let Some(vehicle) = a.vehicle {
            if cx.ground.egg_in_vehicle(egg, vehicle)? {
                None
            } else {
                let sq = cx.ground.vehicle_square(vehicle);
                Some(sq.ok_or("java.lang.NullPointerException: BaseVehicle.getSquare")?)
            }
        } else if a.in_container {
            cx.ground.egg_in_container(egg, a.animal.animal_id)?;
            None
        } else if meta && !a.connected_d_zone.is_empty() {
            // a square of the zone is drawn, and the egg still falls on the animal's own, as in the original
            let found = self.get_random_square_in_zone(id, cx).is_some();
            self.a(id).current.filter(|_| found)
        } else {
            a.current
        };
        if let Some(sq) = drop_at {
            let at = (cx.rand.next_float(0.0, 0.5), cx.rand.next_float(0.0, 0.5));
            cx.ground.drop_egg(egg, sq, at)?;
        }
        Ok(true)
    }

    /// zombie.characters.animals.datas.AnimalData.eatAndDrinkAfterMeta and eatAndDrinkAfterMetaVehicle
    fn eat_and_drink_after_meta(&mut self, id: Key, cx: &mut Cx) -> Result<(), String> {
        if self.a(id).vehicle.is_some() {
            if self.a(id).animal.is_baby() {
                return Ok(());
            }
            let mut iteration = 0;
            while iteration < 50 && self.a(id).hunger() >= 0.1 {
                iteration += 1;
                if !self.eat_from_trailer(id, cx)? {
                    return Ok(());
                }
            }
            return Ok(());
        }
        let mut iteration = 0;
        while iteration < 50 && self.a(id).hunger() >= 0.1 {
            iteration += 1;
            let a = self.a(id);
            let milk = if a.animal.is_baby() && a.animal.adef.eat_from_mother {
                a.mother.filter(|m| {
                    (self.get(*m))
                        .is_some_and(|m| m.exists() && f64::from(m.animal.data.milk_qty) > 0.1)
                })
            } else {
                None
            };
            if let Some(mother) = milk {
                self.m(id).animal.stats.remove(Hunger, 0.2);
                let left = self.a(mother).animal.data.milk_qty - cx.rand.next_float(0.1, 0.3);
                (self.m(mother).animal).set_milk_quantity(&cx.tick.env, left, cx.rand);
            } else if !self.eat_in_zones(id, cx)? {
                break;
            }
        }
        let mut iteration = 0;
        while iteration < 50 && self.a(id).thirst() >= 0.1 {
            iteration += 1;
            if !self.drink_in_zones(id, cx)? {
                return Ok(());
            }
        }
        Ok(())
    }

    /// The zones' loop of eatAndDrinkAfterMeta for the food: only the first item on the ground of a zone is looked at
    fn eat_in_zones(&mut self, id: Key, cx: &mut Cx) -> Result<bool, String> {
        let mut found = false;
        for zone in self.a(id).connected_d_zone.clone() {
            let Some(zone) = self.zone(zone) else {
                continue;
            };
            if zone.troughs.is_empty() && zone.food_on_ground.is_empty() {
                break;
            }
            let troughs = zone.troughs.clone();
            let first = zone.food_on_ground.first().copied();
            if let Some(food) = first.filter(|_| self.a(id).animal.adef.eat_type_trough.is_some()) {
                if self.eats_by_type(id, food, cx) {
                    self.m(id).eat_from_ground = Some(food);
                }
                if self.a(id).eat_from_ground.is_some() {
                    self.eat(id, cx)?;
                    found = true;
                }
            }
            for trough in troughs {
                if self.can_eat_from_trough(id, trough, cx).is_some() {
                    self.m(id).eat_from_trough = Some(trough);
                    self.eat(id, cx)?;
                    found = true;
                    break;
                }
            }
        }
        Ok(found)
    }

    /// The zones' loop of eatAndDrinkAfterMeta for the water: it goes on to the next zone only after a trough
    fn drink_in_zones(&mut self, id: Key, cx: &mut Cx) -> Result<bool, String> {
        let mut found = false;
        for zone in self.a(id).connected_d_zone.clone() {
            let Some(zone) = self.zone(zone) else {
                break;
            };
            if let Some(river) = zone.near_water_squares.first().copied() {
                self.m(id).drink_from_river = Some(river);
                self.drink(id, cx);
                return Ok(true);
            }
            if cx.tick.puddles_size > 0.13 {
                let a = self.m(id);
                a.drink_from_puddle = a.current;
                self.drink(id, cx);
                return Ok(true);
            }
            let troughs = zone.troughs.clone();
            if let Some(trough) = troughs
                .into_iter()
                .find(|t| cx.ground.trough_water(*t) > 0.0)
            {
                self.m(id).drink_from_trough = Some(trough);
                self.drink(id, cx);
                found = true;
            }
            if !found {
                break;
            }
        }
        Ok(found)
    }

    /// Whether an item is of a type of `eatTypeTrough`, by its food type or its feed type: the test of eatFromVehicle
    /// and of eatAndDrinkAfterMeta, stricter than canEatFromTrough's
    fn eats_by_type(&self, id: Key, item: ItemKey, cx: &Cx) -> bool {
        let Some(f) = cx.ground.item(item, None) else {
            return false;
        };
        let types = self.a(id).animal.adef.eat_type_trough.as_ref();
        types.is_some_and(|types| {
            types.iter().any(|t| {
                let feed = f.feed_type.as_ref() == Some(t);
                match &f.kind {
                    ItemKind::Food { food_type, .. } => food_type.as_ref() == Some(t) || feed,
                    ItemKind::Drainable { .. } => feed,
                    ItemKind::Other => false,
                }
            })
        })
    }

    /// zombie.characters.animals.datas.AnimalData.eatFromVehicle
    pub fn eat_from_trailer(&mut self, id: Key, cx: &mut Cx) -> Result<bool, String> {
        let vehicle = self.a(id).vehicle;
        let vehicle = vehicle.ok_or("java.lang.NullPointerException: IsoAnimal.getVehicle")?;
        let items = cx.ground.items_in(Store::Vehicle(vehicle));
        let edible =
            (items.unwrap_or_default().into_iter()).find(|item| self.eats_by_type(id, *item, cx));
        let Some(item) = edible else {
            return Ok(false);
        };
        self.eat_item(id, item, false, cx)?;
        Ok(true)
    }

    /// zombie.characters.animals.datas.AnimalData.resetEatingCheck
    pub fn reset_eating_check(&mut self, id: Key) {
        let a = self.m(id);
        a.drink_from_puddle = None;
        a.drink_from_river = None;
        a.drink_from_trough = None;
        a.eat_from_trough = None;
        a.eat_from_ground = None;
        a.moving_to_food = None;
        a.animal.data.eating_grass = false;
        a.vars.clear("idleAction");
    }

    /// zombie.characters.animals.datas.AnimalData.canEatFromTrough
    pub fn can_eat_from_trough(&self, id: Key, trough: Square, cx: &Cx) -> Option<ItemKey> {
        let items = cx.ground.items_in(Store::Trough(trough))?;
        items.into_iter().find(|item| {
            cx.ground.item(*item, None).is_some_and(|f| {
                !matches!(f.kind, ItemKind::Food { rotten: true, .. }) && self.can_eat_this(id, &f)
            })
        })
    }

    /// `idleAction` = `eat` with one of the eating animations
    fn eat_again(&mut self, id: Key, cx: &mut Cx) {
        let a = self.m(id);
        a.set_str("idleAction", "eat");
        let kinds = a.animal.adef.eating_type_nbr;
        if kinds > 0 {
            let n = cx.rand.next_range(1, kinds + 1);
            a.set_str("eatingAnim", &format!("eat{n}"));
        }
    }

    /// `resetEatingCheck(); setStateEventDelayTimer(0)`
    fn done_eating(&mut self, id: Key) {
        self.reset_eating_check(id);
        self.m(id).animal.state_event_delay_timer = 0.0;
    }

    /// The end of the four `drink...`: sated or `empty`, it stops; still thirsty, it drinks again
    fn after_drinking(&mut self, id: Key, empty: bool, cx: &mut Cx) {
        let thirst = self.a(id).thirst();
        if thirst < 0.1 || empty {
            self.done_eating(id);
        } else if thirst > 0.1 {
            self.eat_again(id, cx);
        }
    }

    /// zombie.characters.animals.datas.AnimalData.drinkFromGround
    pub fn drink_from_ground(&mut self, id: Key, cx: &mut Cx) -> Result<(), String> {
        let a = self.m(id);
        let item = a.eat_from_ground;
        let item = item.ok_or("java.lang.NullPointerException: IsoAnimal.eatFromGround")?;
        let boost = a.animal.adef.thirst_boost;
        cx.ground.remove_fluid(item, 2.0 / boost);
        a.animal.stats.remove(Thirst, 0.2 * boost);
        let has_fluid = cx.ground.item(item, None).is_some_and(|f| f.pure_water);
        self.after_drinking(id, !has_fluid, cx);
        Ok(())
    }

    /// zombie.characters.animals.datas.AnimalData.drink, with drinkFromRiver and drinkFromPuddle
    pub fn drink(&mut self, id: Key, cx: &mut Cx) {
        let a = self.m(id);
        let boost = a.animal.adef.thirst_boost;
        if a.drink_from_river.is_some() || a.drink_from_puddle.is_some() {
            a.animal.stats.remove(Thirst, 0.2 * boost);
            self.after_drinking(id, false, cx);
        } else if let Some(trough) = a.drink_from_trough {
            if cx.ground.trough_water(trough) > 0.0 {
                let amount = cx.rand.next_float(0.4, 0.6) / boost;
                cx.ground.trough_drink(trough, amount);
                a.animal.stats.remove(Thirst, 0.2 * boost);
                let empty = cx.ground.trough_water(trough) <= 0.0;
                self.after_drinking(id, empty, cx);
            }
        }
    }

    /// `zone.foodOnGround.remove(item.getWorldItem())` in every zone of the animal
    fn forget_food(&mut self, id: Key, item: ItemKey) {
        for zone in self.a(id).connected_d_zone.clone() {
            if let Some(zone) = self.zones.iter_mut().find(|z| z.id == zone) {
                if let Some(i) = zone.food_on_ground.iter().position(|f| *f == item) {
                    zone.food_on_ground.remove(i);
                }
            }
        }
    }

    /// zombie.characters.animals.datas.AnimalData.eatItem
    pub fn eat_item(
        &mut self,
        id: Key,
        item: ItemKey,
        on_ground: bool,
        cx: &mut Cx,
    ) -> Result<(), String> {
        let trough = cx.ground.trough_of(item);
        let a = self.m(id);
        let milk_type = a.animal.data.breed.milk_type.clone();
        let milk_type = milk_type.as_deref();
        let hunger_boost = a.animal.adef.hunger_boost;
        let thirst_boost = a.animal.adef.thirst_boost;
        let Some(mut facts) = cx.ground.item(item, milk_type) else {
            return Err("java.lang.NullPointerException: InventoryItem".into());
        };
        while facts.milk > 0.0 && (a.hunger() > 0.1 || a.thirst() > 0.1) {
            a.animal.stats.remove(Hunger, 0.2);
            a.animal.stats.remove(Thirst, 0.2);
            let drunk = (cx.rand).next_float(0.2 / hunger_boost, 0.5 / hunger_boost);
            cx.ground.remove_fluid(item, drunk);
            match cx.ground.item(item, milk_type) {
                Some(f) => facts = f,
                None => break,
            }
        }
        // `replaceOnUse` when it lies in a container; on the ground nothing takes its place
        match facts.kind {
            ItemKind::Food {
                hunger_change,
                hung_change,
                thirst_change,
                ..
            } => {
                let hung_reduce = a.hunger() / hunger_boost;
                if hunger_change.abs() <= hung_reduce {
                    let hunger = a.hunger() + hunger_change * hunger_boost;
                    a.animal.stats.set(Hunger, hunger);
                    a.animal.stats.add(Thirst, thirst_change);
                    cx.ground.eat_up(item, on_ground, Replacement::OnUse)?;
                    if on_ground {
                        self.forget_food(id, item);
                    }
                } else {
                    let thirst_left = thirst_change.abs() - a.thirst() / thirst_boost;
                    a.animal.stats.reset(Hunger);
                    a.animal.stats.add(Thirst, thirst_change * thirst_boost);
                    let hung_change = hung_change * ((hunger_change + hung_reduce) / hunger_change);
                    let thirst_change = if thirst_change.abs() > 0.0 {
                        if thirst_left > 0.0 {
                            -thirst_left
                        } else {
                            0.0
                        }
                    } else {
                        thirst_change
                    };
                    cx.ground.set_food(item, hung_change, thirst_change);
                    if f64::from(hung_change) > -0.01 {
                        cx.ground.eat_up(item, false, Replacement::OnUse)?;
                    }
                }
            }
            ItemKind::Drainable { uses } => {
                let hung_reduce = a.hunger();
                let hung_on_food = uses as f32 * HUNGER_PER_DRAINABLE_USE;
                if hung_on_food.abs() <= hung_reduce {
                    a.animal.stats.remove(Hunger, hung_on_food);
                    for _ in 0..uses {
                        cx.ground.use_drainable(item)?;
                        a.animal.stats.remove(Hunger, 0.1);
                    }
                    if on_ground {
                        self.forget_food(id, item);
                    } else {
                        cx.ground.eat_up(item, false, Replacement::OnDeplete)?;
                    }
                } else {
                    let using = java::math_round_f32(hung_reduce / HUNGER_PER_DRAINABLE_USE);
                    for _ in 0..using {
                        cx.ground.use_drainable(item)?;
                    }
                    a.animal.stats.reset(Hunger);
                }
            }
            ItemKind::Other => {}
        }
        if let Some(trough) = trough {
            cx.ground.trough_eaten(trough);
        }
        Ok(())
    }

    /// zombie.characters.animals.datas.AnimalData.eat
    pub fn eat(&mut self, id: Key, cx: &mut Cx) -> Result<(), String> {
        let trigger = self.a(id).animal.adef.thirst_hunger_trigger;
        if let Some(food) = self.a(id).eat_from_ground {
            if cx.ground.item(food, None).and_then(|f| f.square).is_none() {
                self.m(id).eat_from_ground = None;
                return Ok(());
            }
            self.eat_item(id, food, true, cx)?;
            self.reset_eating_check(id);
            self.set_doing_behavior(id, false);
            if self.a(id).hunger() >= trigger {
                self.check_behavior(id, cx)?;
            } else {
                self.reset_behavior_action(id);
                self.m(id).animal.state_event_delay_timer = 0.0;
            }
            return Ok(());
        }
        if let Some(trough) = self.a(id).eat_from_trough {
            let Some(item) = self.can_eat_from_trough(id, trough, cx) else {
                self.done_eating(id);
                return Ok(());
            };
            self.eat_item(id, item, false, cx)?;
            if self.a(id).hunger() < 0.1 {
                self.done_eating(id);
            } else {
                // the animation is drawn twice above the trigger, as in the original
                if self.a(id).hunger() > trigger {
                    self.eat_again(id, cx);
                }
                self.eat_again(id, cx);
            }
            return Ok(());
        }
        let mother = self.a(id).mother.filter(|m| {
            let Some(mom) = self.get(*m) else {
                return false;
            };
            matches!((mom.current, self.a(id).current), (Some(m), Some(c)) if square_dist(c, m) <= 2.0)
                && mom.animal.have_enough_milk_to_feed_from()
        });
        if let Some(mother) = mother {
            let a = &mut self.m(id).animal;
            a.stats.remove(Hunger, 0.2);
            a.stats.remove(Thirst, 0.2);
            let boost = a.adef.hunger_boost;
            let drunk = cx.rand.next_float(0.2 / boost, 0.5 / boost);
            let mom = &mut self.m(mother).animal;
            let left = mom.data.milk_qty - drunk;
            mom.set_milk_quantity(&cx.tick.env, left, cx.rand);
            let enough = mom.have_enough_milk_to_feed_from();
            let a = self.m(id);
            if a.hunger() < 0.1 || a.thirst() < 0.1 || !enough {
                self.done_eating(id);
                self.m(mother).behavior.block_movement = false;
            } else if f64::from(a.hunger()) > 0.05 {
                a.set_str("idleAction", "eat");
                a.set_str("eatingAnim", "feed");
            }
            return Ok(());
        }
        if self.a(id).animal.data.eating_grass {
            self.m(id).animal.stats.remove(Hunger, 0.15);
            if let Some(sq) = self.a(id).current {
                cx.ground.remove_grass(sq);
            }
            if self.a(id).hunger() > 0.0 {
                self.set_doing_behavior(id, false);
                self.check_behavior(id, cx)?;
            }
            self.reset_eating_check(id);
        }
        Ok(())
    }

    /// zombie.characters.animals.datas.AnimalData.callToTrough
    pub fn call_to_trough(&mut self, id: Key, trough: Square, cx: &mut Cx) {
        if !self.a(id).exists() {
            return;
        }
        self.stop_all_movement_now(id, cx);
        let a = self.m(id);
        a.face((trough.0 as f32 + 0.5, trough.1 as f32 + 0.5));
        if a.animal.data.trough_path_timer <= -1 {
            a.animal.data.trough_path_timer = cx.rand.next_range(100, 400);
        }
        a.trough_to_check = Some(trough);
    }

    /// zombie.characters.animals.datas.AnimalData.findFemaleToInseminate: the calendar is not read
    pub fn find_female_to_inseminate(&mut self, id: Key, _calendar: Option<i64>, cx: &Cx) {
        let a = self.a(id);
        if a.current.is_none()
            || !a.animal_to_inseminate.is_empty()
            || !a.animal.can_look_for_a_mate()
        {
            return;
        }
        let mate = a.animal.adef.mate.clone();
        let mut found = Vec::new();
        for zone in &a.connected_d_zone {
            for other in self.animals_in_zone(*zone) {
                let o = self.a(other);
                if other != id
                    && o.animal.kind == mate
                    && (o.animal).can_be_pregnant(&cx.tick.env, o.current.is_some())
                {
                    found.push(other);
                }
            }
        }
        self.m(id).animal_to_inseminate = found;
    }

    /// zombie.characters.animals.datas.AnimalData.tryInseminateInMeta
    fn try_inseminate_in_meta(&mut self, id: Key, cx: &mut Cx) -> Result<(), String> {
        if self.a(id).animal.female {
            return Ok(());
        }
        self.find_female_to_inseminate(id, None, cx);
        let females = &self.a(id).animal_to_inseminate;
        if females.is_empty() {
            return Ok(());
        }
        let female = females[cx.rand.next_range(0, females.len() as i32) as usize];
        self.fertilize(female, Some(id), false, cx)
    }

    /// zombie.characters.animals.IsoAnimal.fertilize
    pub fn fertilize(
        &mut self,
        female: Key,
        male: Option<Key>,
        force: bool,
        cx: &mut Cx,
    ) -> Result<(), String> {
        let Some(male) = male else {
            return self.m(female).animal.fertilize(None, force, cx.rand);
        };
        let mut father = self.a(male).animal.clone();
        let r = (self.m(female).animal).fertilize(Some(&mut father), force, cx.rand);
        let m = self.m(male);
        m.animal.data.last_impregnate_time = father.data.last_impregnate_time;
        if !force {
            m.animal_to_inseminate.clear();
        }
        r
    }

    /// zombie.characters.animals.IsoAnimal.addBaby
    pub fn add_baby(&mut self, id: Key, cx: &mut Cx) -> Result<Option<Key>, String> {
        let baby = (self.m(id).animal).add_baby(cx.defs, &cx.tick.env, cx.rand)?;
        let Some(baby) = baby else {
            return Ok(None);
        };
        let baby = self.insert(baby);
        let vehicle = self.a(id).vehicle;
        if vehicle.is_some() {
            // BaseVehicle.addAnimalInTrailer: the animals of a trailer are those that have it as their vehicle
            self.m(baby).vehicle = vehicle;
        } else {
            self.add_to_world(baby);
        }
        self.set_mother(baby, id);
        Ok(Some(baby))
    }

    /// zombie.characters.animals.IsoAnimal.checkForChickenpocalypse
    pub fn check_for_chickenpocalypse(&mut self, id: Key, replacing: Option<Key>) -> bool {
        let Some(sq) = self.a(id).current else {
            return false;
        };
        let animal_id = self.a(id).animal.animal_id;
        let twin = self.iter().any(|(k, a)| {
            k != id
                && Some(k) != replacing
                && a.animal.animal_id == animal_id
                && a.current.is_some_and(|c| {
                    (sq.0 - 4..sq.0 + 4).contains(&c.0)
                        && (sq.1 - 4..sq.1 + 4).contains(&c.1)
                        && c.2 == sq.2
                })
        });
        if twin {
            self.delete(id);
        }
        twin
    }

    /// zombie.characters.animals.datas.AnimalData.grow: the animal is deleted and another takes its place
    fn grow(&mut self, id: Key, new_type: &str, cx: &mut Cx) -> Result<(), String> {
        if let Some(mother) = self.a(id).mother {
            self.remove_baby(mother, id);
        }
        let old = self.a(id).animal.clone();
        let def = cx.defs.get_def(new_type);
        let def = def.ok_or("java.lang.NullPointerException: AnimalDefinitions")?;
        let name = old.data.breed.name.as_deref().unwrap_or_default();
        let breed = def.get_breed_by_name(name).cloned();
        let at = self.a(id).tile();
        let mut grown = IsoAnimal::new(at, new_type, breed, false, cx.defs, &cx.tick.env, cx.rand)?;
        grown.data.age = old.data.age;
        grown.hours_survived = f64::from(old.data.age.wrapping_mul(24));
        grown.data.current_stage_nbr = old.data.current_stage_nbr + 1;
        grown.data.attached_tree = old.data.attached_tree;
        grown.stats.set(Hunger, old.stats.get(Hunger));
        grown.stats.set(Thirst, old.stats.get(Thirst));
        grown.player_acceptance_list = old.player_acceptance_list.clone();
        grown.stress_level = old.stress_level;
        grown.full_genome = old.full_genome.clone();
        check_genetic_disorder(&grown.full_genome, &mut grown.genetic_disorder);
        grown.init_size()?;
        grown.custom_name = old.custom_name.clone();
        grown.female = old.female;
        grown.animal_id = old.animal_id;
        let new = self.insert(grown);
        let (player, vehicle, in_container) = {
            let a = self.a(id);
            (a.attached_player, a.vehicle, a.in_container)
        };
        let a = self.m(new);
        a.attached_player = player;
        a.vehicle = vehicle;
        let on_water = (self.a(id).current).is_some_and(|sq| cx.ground.has_water(sq));
        if self.check_for_chickenpocalypse(id, Some(new)) || on_water {
            self.delete(new);
            return Ok(());
        }
        // the ratio of the old animal's sizes, against its own bounds
        let (min, max) = (old.get_min_size(), old.get_max_size());
        let mut size_delta = (old.data.size - min) / (max - min);
        let a = &mut self.m(new).animal;
        if f64::from(size_delta) > 0.7 {
            size_delta -= 0.7;
            a.set_size(a.data.size * (1.0 + size_delta));
        }
        a.invincible = old.invincible;
        if vehicle.is_some() {
            self.effects.push(Effect::Grown { from: id, to: new });
            self.delete(id);
        } else if in_container {
            // the item goes away and the grown animal is added nowhere, as in the original
            self.delete(id);
            self.delete(new);
        } else {
            self.delete(id);
            self.add_to_world(new);
        }
        Ok(())
    }

    /// zombie.characters.animals.IsoAnimal.unloaded
    pub fn unloaded(&mut self, id: Key, calendar_millis: i64) {
        let a = &mut self.m(id).animal;
        a.time_since_last_update = calendar_millis;
        if let Some(tree) = a.data.attached_tree.take() {
            a.attach_back_to_tree = Some(tree);
        }
    }

    /// zombie.characters.animals.datas.AnimalData.setAttachedPlayer (the rope in the hand is the host's)
    pub fn set_attached_player(&mut self, id: Key, player: Option<i32>) {
        self.m(id).attached_player = player;
    }

    /// zombie.characters.animals.datas.AnimalData.setAttachedTree
    pub fn set_attached_tree(&mut self, id: Key, tree: Option<(i32, i32)>) {
        self.m(id).animal.data.attached_tree = tree;
    }

    /// zombie.characters.animals.IsoAnimal.updateStatsAway: the hours the animal was not seen. Its clock is the UTC
    /// one, as zombie.util.PZCalendar's here (see `lua::exposed_calendar`).
    pub fn update_stats_away(&mut self, id: Key, hours: i32, cx: &mut Cx) -> Result<(), String> {
        self.m(id).animal.from_meta = false;
        if self.a(id).animal.wild {
            return Ok(());
        }
        self.m(id).zone_check_timer = 0.0;
        self.check_zone(id, cx);
        let env = cx.tick.env;
        let a = &mut self.m(id).animal;
        let new_hours =
            a.hours_survived + f64::from(hours as f32 * IsoAnimal::get_age_grow_modifier(&env));
        a.hours_survived = new_hours;
        a.data.last_hour_check = env.hour;
        a.data.age = (new_hours / 24.0) as i32;
        for _ in 0..hours {
            self.hour_grow(id, true, cx)?;
            let a = &mut self.m(id).animal;
            a.time_since_last_update += HOUR_MILLIS;
            let millis = a.time_since_last_update;
            let time = compute_fields(millis);
            self.try_inseminate_in_meta(id, cx)?;
            if time.hour_of_day == 0 {
                self.grow_up(id, true, cx)?;
            }
            self.check_eggs(id, millis, time.month, true, cx)?;
            if self.check_killed_by_meta_predator(id, time.hour_of_day, cx)? {
                return Ok(());
            }
        }
        self.m(id).animal.init_data(&env)
    }

    /// zombie.characters.animals.IsoAnimal.debugAgeAway
    pub fn debug_age_away(&mut self, id: Key, hours: i32, cx: &mut Cx) -> Result<(), String> {
        let a = &mut self.m(id).animal;
        a.hours_survived += f64::from(hours);
        a.data.last_hour_check = cx.tick.env.hour;
        let mut millis = cx.tick.env.calendar_millis - i64::from(hours) * HOUR_MILLIS;
        for _ in 0..hours {
            self.hour_grow(id, true, cx)?;
            millis += HOUR_MILLIS;
            let hour = compute_fields(millis).hour_of_day;
            if self.check_killed_by_meta_predator(id, hour, cx)? {
                return Ok(());
            }
        }
        Ok(())
    }

    /// zombie.characters.animals.IsoAnimal.checkKilledByMetaPredator
    pub fn check_killed_by_meta_predator(
        &mut self,
        id: Key,
        hour: i32,
        cx: &mut Cx,
    ) -> Result<bool, String> {
        let a = &self.a(id).animal;
        if !cx.tick.env.sandbox.meta_predator
            || a.adef.enter_hutch_time == 0 && a.adef.exit_hutch_time == 0
            || !a.adef.is_inside_hutch_time(Some(hour), cx.tick.env.hour)
        {
            return Ok(false);
        }
        let mut chance = if a.is_baby() { 45 } else { 90 };
        if !a.female {
            chance = 150;
        }
        if !cx.rand.next_bool(chance) {
            return Ok(false);
        }
        let hutch = (self.a(id).hutch).filter(|h| self.hutches.get(h).is_some_and(|h| h.open));
        if let Some(sq) = hutch {
            self.kill_animal_in_hutch(sq, id);
            let more = cx.rand.next_range(10, 20) as f32;
            let entry = self.hutches.get_mut(&sq).map(|h| {
                h.hutch_dirt += more;
                (sq.0 + h.def.enter_spot.0, sq.1 + h.def.enter_spot.1, sq.2)
            });
            if let Some(entry) = entry.filter(|sq| cx.ground.loaded(*sq)) {
                self.blood_splats(entry, 20, 8, cx);
            }
        } else {
            if let Some(sq) = self.a(id).current {
                self.blood_splats(sq, 20, 8, cx);
            }
            self.hit_consequences(id, None, false, 666.0, cx)?;
        }
        Ok(true)
    }

    /// zombie.characters.animals.IsoAnimal.forceWanderNow
    pub fn force_wander_now(&mut self, id: Key) {
        self.m(id).animal.state_event_delay_timer = 0.0;
    }

    /// A fresh behaviour, as `initType` leaves it (an animal taken out of an item or a trailer)
    pub fn reset_behavior(&mut self, id: Key) {
        self.m(id).behavior = BaseAnimalBehavior::default();
    }
}

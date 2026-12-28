//! The Rust side of PlayerInventoryProbe.java: ordinary main inventory and container primitives.
use std::{fmt::Write, path::Path};
use zomboid_engine::zombie::{
    characters::{
        body_damage::body_damage::BodyDamage,
        moodles::moodles::Moodles,
        player_inventory::{self, PlayerInventory},
        traits::character_traits::CharacterTraits,
    },
    game_time::GameTime,
    inventory::runtime::{ContainerId, ItemId, Scripts, World},
    sandbox_options::SandboxOptions,
    scripting::{
        objects::{moodle_type::MoodleType, resource_location::ResourceLocation},
        script_manager::ScriptManager,
    },
    zomboid_globals::ZomboidGlobals,
};

fn f(value: f32) -> String {
    format!("{:x}", value.to_bits())
}

fn b(value: bool) -> u8 {
    u8::from(value)
}

fn weight(world: &mut World<'_>, item: ItemId, value: f32) {
    let item = &mut world.items[item];
    item.set_actual_weight(value);
    item.set_weight(value);
    item.custom_weight = true;
}

fn create(world: &mut World<'_>, name: &str, id: i32, value: f32) -> Result<ItemId, String> {
    let item = world
        .create_item(name)?
        .ok_or_else(|| format!("missing script {name}"))?;
    world.items[item].id = id;
    weight(world, item, value);
    Ok(item)
}

struct Fixture<'w, 's> {
    out: String,
    world: &'w mut World<'s>,
    main: ContainerId,
    box_id: ContainerId,
    floor: ContainerId,
    a: ItemId,
    b: ItemId,
    c: ItemId,
    max_weight: i32,
    traits: CharacterTraits,
    moodles: Moodles,
    body: BodyDamage,
}

impl<'w, 's> Fixture<'w, 's> {
    fn new(world: &'w mut World<'s>, main: ContainerId) -> Result<Self, String> {
        let box_id = world.new_container("crate", 5);
        let floor = world.new_container("floor", 10);
        let a = create(world, "Base.Bandage", 101, 3.125)?;
        let b = create(world, "Base.BandageDirty", 101, 2.5)?;
        let c = create(world, "Base.BookAiming1", 103, 6.25)?;
        let mut fixture = Self {
            out: String::new(),
            world,
            main,
            box_id,
            floor,
            a,
            b,
            c,
            max_weight: 8,
            traits: CharacterTraits::default(),
            moodles: Moodles::new(),
            body: BodyDamage::new(true),
        };
        for item in [a, b, c] {
            let alias = fixture.alias(item);
            let it = &fixture.world.items[item];
            let _ = writeln!(
                fixture.out,
                "ITEM {alias} {} {} {} {}",
                it.id,
                it.full_type,
                fixture.world.category(item),
                f(fixture.world.unequipped_weight(item))
            );
        }
        Ok(fixture)
    }

    fn alias(&self, item: ItemId) -> &'static str {
        if item == self.a {
            "a"
        } else if item == self.b {
            "b"
        } else if item == self.c {
            "c"
        } else {
            unreachable!("unexpected item in fixture")
        }
    }

    fn owner(&self, container: Option<ContainerId>) -> &'static str {
        match container {
            None => "-",
            Some(c) if c == self.main => "M",
            Some(c) if c == self.box_id => "B",
            Some(c) if c == self.floor => "F",
            _ => unreachable!("unexpected container in fixture"),
        }
    }

    fn items(&self, container: ContainerId) -> String {
        let items = &self.world.containers[container].items;
        if items.is_empty() {
            "-".into()
        } else {
            items
                .iter()
                .map(|&item| self.alias(item))
                .collect::<Vec<_>>()
                .join(",")
        }
    }

    fn heavy_level(&mut self, carried: f32) -> Result<i32, String> {
        self.moodles
            .update_heavy_load(carried, self.max_weight, &self.body, false)?;
        Ok(self.moodles.get_moodle_level(MoodleType::HeavyLoad))
    }

    fn state(&mut self, label: &str) -> Result<(), String> {
        let carried = player_inventory::carry_weight(self.world, self.main)?;
        let level = self.heavy_level(carried)?;
        let main = self.items(self.main);
        let box_items = self.items(self.box_id);
        let floor = self.items(self.floor);
        let ao = self.owner(self.world.items[self.a].container);
        let bo = self.owner(self.world.items[self.b].container);
        let co = self.owner(self.world.items[self.c].container);
        let _ = writeln!(
            self.out,
            "STATE {label} {} {} {level} {main} {box_items} {floor} {ao} {bo} {co}",
            self.max_weight,
            f(carried)
        );
        Ok(())
    }

    fn add(&mut self, label: &str, dest: ContainerId, item: ItemId) -> Result<(), String> {
        // Java AddItem performs implicit removal only after checking the destination ID.
        let result = self.world.add_item(dest, item)?;
        let owner = self.owner(Some(dest));
        let incoming = self.alias(item);
        let returned = self.alias(result);
        let _ = writeln!(self.out, "ADD {label} {owner} {incoming} {returned}");
        self.state(label)
    }

    fn check(&mut self, label: &str, dest: ContainerId, item: ItemId) -> Result<(), String> {
        let owner = self.owner(Some(dest));
        let alias = self.alias(item);
        let capacity = self.world.container_capacity(dest);
        let effective =
            player_inventory::effective_capacity(self.world, self.main, dest, &self.traits)?;
        let max = player_inventory::max_weight(self.world, self.main, dest, self.max_weight)?;
        let contents = self.world.container_contents_weight(dest);
        let occupied = player_inventory::carry_weight(self.world, dest)?;
        let available = max - occupied;
        let free = player_inventory::free_capacity(self.world, self.main, dest, &self.traits)?;
        let allowed = self.world.is_item_allowed(dest, item);
        let room_item =
            player_inventory::has_room_for_item(self.world, self.main, dest, item, &self.traits)?;
        let room_weight = player_inventory::has_room_for_weight(
            self.world,
            self.main,
            dest,
            self.world.unequipped_weight(item),
            &self.traits,
        )?;
        let contains = self.world.containers[dest].items.contains(&item);
        let contains_id = self.world.contains_id(dest, self.world.items[item].id);
        // ItemContainer.isRemoveItemAllowed: non-null item, either no parent
        // or the ordinary IsoGameCharacter's inherited allow-removal callback.
        let _ = writeln!(
            self.out,
            "CHECK {label} {owner} {alias} {capacity} {effective} {} {} {} {} {} {} {} {} {} {} {} 1",
            f(max),
            f(contents),
            f(occupied),
            f(available),
            f(free),
            b(free <= 0.0),
            b(allowed),
            b(room_item),
            b(room_weight),
            b(contains),
            b(contains_id)
        );
        Ok(())
    }

    fn run(mut self) -> Result<String, String> {
        let (main, box_id, floor, a, b_item, c) =
            (self.main, self.box_id, self.floor, self.a, self.b, self.c);
        self.state("initial")?;
        self.check("initial", main, a)?;
        self.check("initial", box_id, a)?;
        self.add("box_a", box_id, a)?;
        self.add("take_a", main, a)?;
        self.add("box_b", box_id, b_item)?;
        self.check("duplicate", main, b_item)?;
        self.add("duplicate", main, b_item)?;
        self.world.remove_item(main, b_item)?;
        self.state("remove_alias")?;
        self.add("repeat", main, a)?;
        self.add("take_c", main, c)?;
        self.check("overweight", main, b_item)?;
        self.check("too_big", box_id, c)?;
        self.world.set_only_accept_category(box_id, "lItErAtUrE");
        self.check("category_reject", box_id, b_item)?;
        self.check("category_accept", box_id, c)?;
        self.add("unchecked_big", box_id, c)?;
        self.check("overfull", box_id, a)?;
        self.add("to_floor", floor, a)?;
        self.add("take_b", main, b_item)?;
        self.check("after_transfer", main, a)?;
        self.world.remove_item(box_id, c)?;
        self.state("remove_c")?;
        self.world.set_only_accept_category(box_id, "");
        self.add("box_a_again", box_id, a)?;
        for n in 0..4 {
            self.traits
                .set(ResourceLocation::of("Organized")?, n & 1 != 0);
            self.traits
                .set(ResourceLocation::of("Disorganized")?, n & 2 != 0);
            let label = format!("traits{n}");
            self.check(&label, main, c)?;
            self.check(&label, box_id, b_item)?;
            self.check(&label, floor, c)?;
        }
        self.traits.set(ResourceLocation::of("Organized")?, false);
        self.traits
            .set(ResourceLocation::of("Disorganized")?, false);
        self.world.remove_item(main, b_item)?;
        self.world.remove_item(box_id, a)?;
        self.state("empty")?;

        self.world.add_item(main, a)?;
        let weights = [
            7.99f32, 8.0, 8.01, 9.99, 10.0, 10.01, 11.99, 12.0, 12.01, 13.99, 14.0, 14.01, 49.994,
            49.995, 49.996, 50.0, 50.01, 60.0,
        ];
        for (n, value) in weights.into_iter().enumerate() {
            weight(self.world, a, value);
            let carried = player_inventory::carry_weight(self.world, main)?;
            let level = self.heavy_level(carried)?;
            let capacity = self.world.container_capacity(main);
            let max = player_inventory::max_weight(self.world, main, main, self.max_weight)?;
            let free = player_inventory::free_capacity(self.world, main, main, &self.traits)?;
            let room_zero =
                player_inventory::has_room_for_weight(self.world, main, main, 0.0, &self.traits)?;
            let _ = writeln!(
                self.out,
                "WEIGHT {n} {} {} {} {level} {capacity} {} {} {} {}",
                f(self.world.actual_weight(a)),
                self.max_weight,
                f(carried),
                f(free),
                f(max - carried),
                b(free <= 0.0),
                b(room_zero)
            );
        }
        Ok(self.out)
    }
}

pub fn playerinventory(root: &Path) -> Result<String, String> {
    let manager = ScriptManager::load(root)?;
    let scripts = Scripts::new(&manager);
    let globals = ZomboidGlobals::load_from_game(root)?;
    let mut inventory = PlayerInventory::new(0);
    let main = inventory.root;
    inventory.with_world(
        &scripts,
        &SandboxOptions::default(),
        &GameTime::default(),
        globals.field("equippedOrWornEncumbranceMultiplier"),
        |world| Fixture::new(world, main)?.run(),
    )
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("playerinventory") if a.len() == 3 => playerinventory(Path::new(&a[2])),
        _ => return None,
    })
}

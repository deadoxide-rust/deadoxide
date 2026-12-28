//! A melee hit on the single-player zombie: `IsoZombie.Hit`, `IsoGameCharacter.Hit`/`processHitDamage`/
//! `hitConsequences`, `IsoZombie.hitConsequences`, `CombatManager.processHit` and the states a hit leads to.
//!
//! The wielder is the player stand-in of the headless world. Its values the chain reads were measured through the
//! oracle (`tests/original_probe/ZombieAiProbe.java`, `PZ_HITINFO`): no traits, full endurance, `knockbackAttackMod`
//! 1, weapon level 0, `Strength` level 0 (`getShovingMod` 0.75), not shoving, not aiming at the floor, facing west
//! `(-1, 0)`, both hands empty (`isItemInBothHands` false), `ZombieHitReaction` unset.
//!
//! A device's explosion is `explode_sp`; a bullet's reaction is `player_firearm_hit`.
//!
//! NOT PORTED (UNKNOWN, each an `Err`): ranged and explosive weapons through the melee entry, a shove, traits, perk
//! levels, a Sharpness other than the scripts' 1.0, the `Kill`/`die` path until the corpse is ported, the wielder's
//! XP (`AddXP` of the knock-back bonus is invisible to the zombie), the `OnHitZombie` Lua handler's texture damage
//! (visual only; it draws no random number in any scenario measured), the wall blood splats a hit leaves
//! (`IsoWallBloodSplat` objects: their random draws are reproduced, the objects are not kept).
use super::iso_zombie::{IsoZombie, ZombieState, ZombieWorld};
use super::iso_zombie_sp::{SpRead, Sq};
use crate::java;
use crate::zombie::core::math::pz_math;
use crate::zombie::core::physics::ragdoll_controller::CombatDamage;
use crate::zombie::core::skinnedmodel::population::outfit_rng::OutfitRng;
use crate::zombie::iso::iso_directions::IsoDirections;
use crate::zombie::iso::iso_grid_square::IsoGridSquare;
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType;
use crate::zombie::iso::vector2::Vector2;
use crate::zombie::scripting::item::{Item, Value};
use crate::zombie::scripting::objects::resource_location::ResourceLocation;

/// `CombatConfigKey` defaults (`CombatConfig` of a game that never changed them).
const GLOBAL_MELEE_DAMAGE_REDUCTION_MULTIPLIER: f32 = 0.15;
const BASE_WEAPON_DAMAGE_MULTIPLIER: f32 = 0.3;
const WEAPON_LEVEL_DAMAGE_MULTIPLIER_INCREMENT: f32 = 0.1;
const NON_PLAYER_RECEIVED_DAMAGE_MULTIPLIER: f32 = 1.5;
const DAMAGE_PENALTY_ONE_HANDED_TWO_HANDED_WEAPON_MULTIPLIER: f32 = 0.5;

/// What the player stand-in answers the hit chain with (measured, see the module comment).
const WIELDER_SHOVING_MOD: f32 = 0.75;
const WIELDER_ENDURANCE: f32 = 1.0;
const WIELDER_KNOCKBACK_ATTACK_MOD: f32 = 1.0;
const WIELDER_WEAPON_LEVEL: i32 = 0;
const WIELDER_FORWARD: (f32, f32) = (-1.0, 0.0);

/// `BodyPartType` ordinals the hit reads.
const BODY_PART_TORSO_UPPER: i32 = 6;
const BODY_PART_TORSO_LOWER: i32 = 7;
/// `BloodBodyPartType` ordinals `applyBlood` draws between.
const BLOOD_UPPER_ARM_L: i32 = 4;
const BLOOD_GROIN: i32 = 10;

/// What `ClothingItemReference.randomize` reads of a damage texture's clothing item (the file
/// `media/clothing/clothingItems/<name>.xml`): which draws it makes.
#[derive(Clone, Debug)]
pub struct DamageAsset {
    /// `ClothingItem.mame`, the file's name
    pub name: String,
    pub base_textures: usize,
    pub texture_choices: usize,
    pub allow_random_hue: bool,
    pub allow_random_tint: bool,
    /// a decal group is named
    pub decal_group: bool,
}

/// zombie.inventory.types.HandWeapon, the fields the hit chain reads, made from the item script
/// (`Item.InstanceItem`'s weapon branch, `HandWeapon.setScriptItem`).
#[derive(Clone, Debug)]
pub struct HitWeapon {
    /// `moduleDotType`
    pub full_name: String,
    /// `weaponCategories` (`Categories = base:blunt;...`)
    pub categories: Vec<ResourceLocation>,
    /// `isMelee`: `!weaponCategories.isEmpty()`
    pub melee: bool,
    /// `isExplosive`: `"Explosives".equals(displayCategory)`
    pub explosive: bool,
    pub ranged: bool,
    pub push_back_mod: f32,
    pub knock_back_on_no_death: bool,
    pub splat_blood_on_no_death: bool,
    /// `getSplatNumber()`: the script's `SplatNumber` (default 2), the blood splats of a kill
    pub splat_number: i32,
    /// `getCriticalDamageMultiplier()`: the script's `critDmgMultiplier` times the Sharpness multiplier
    pub critical_damage_multiplier: f32,
    /// `hitAngleMod`, radians
    pub hit_angle_mod: f32,
    pub two_hand_weapon: bool,
    /// `getDamageCategory()`: the script's `DamageCategory` ("Slash", "Blunt" ...), which `DamageModelDefinitions` reads
    pub damage_category: Option<String>,
    /// `getAmmoType()`
    pub ammo_type: Option<String>,
    /// `getPhysicsObject()`
    pub physics_object: Option<String>,
    /// `isDamageMakeHole()`
    pub damage_make_hole: bool,
    /// The size of the `WeaponSpritesByIndex` list, else the larger of the `StaticModelsByIndex` and
    /// `WorldStaticModelsByIndex` lists (`InventoryItem.synchWithVisual` picks `modelIndex = Rand.Next(size)`).
    pub model_index_count: Option<i32>,
}

impl HitWeapon {
    /// Item.InstanceItem (weapon branch) for the hit chain's fields. `Err` for what the port does not model.
    pub fn from_item(item: &Item) -> Result<HitWeapon, String> {
        Self::from_item_mode(item, false, false)
    }
    /// The live firearm path; the melee oracle keeps rejecting ranged scripts.
    pub fn from_live_pistol(item: &Item) -> Result<Self, String> {
        Self::from_item_mode(item, true, false)
    }
    /// The weapon of an IsoTrap
    pub fn from_explosive(item: &Item) -> Result<Self, String> {
        Self::from_item_mode(item, false, true)
    }
    fn from_item_mode(
        item: &Item,
        allow_pistol: bool,
        allow_explosive: bool,
    ) -> Result<HitWeapon, String> {
        let f = |name: &str| match item.get(name) {
            Some(Value::F32(v)) => Ok(*v),
            _ => Err(format!("Item field {name} is not a float")),
        };
        let b = |name: &str| match item.get(name) {
            Some(Value::Bool(v)) => Ok(*v),
            _ => Err(format!("Item field {name} is not a boolean")),
        };
        let mut categories = Vec::new();
        let mut sharpness: Option<f32> = None;
        for (key, val) in &item.unported {
            match key.as_str() {
                "categories" => {
                    for part in val.split(';') {
                        categories.push(ResourceLocation::of(part.trim())?);
                    }
                }
                "sharpness" => {
                    sharpness = Some(
                        crate::java::parse_float(val)
                            .ok_or_else(|| format!("{}: Sharpness {val}", item.full_name()))?,
                    )
                }
                _ => {}
            }
        }
        let explosive =
            matches!(item.get("displayCategory"), Some(Value::Str(Some(s))) if s == "Explosives");
        let ranged = b("ranged")?;
        if (ranged && !allow_pistol) || (explosive && !allow_explosive) {
            return Err(format!(
                "{}: a ranged or explosive weapon's hit (ballistics) is not ported",
                item.full_name()
            ));
        }
        // `hasSharpness()`: the script's Sharpness attribute; its multiplier is `(value + 1) / 2`, measured for the
        // scripts' 1.0 only
        let mut critical_damage_multiplier = f("critDmgMultiplier")?;
        if let Some(s) = sharpness {
            if s != 1.0 {
                return Err(format!(
                    "{}: a Sharpness of {s} is not measured (UNKNOWN)",
                    item.full_name()
                ));
            }
            critical_damage_multiplier *= (s + 1.0f32) / 2.0f32;
        }
        let model_index_count = item_model_index_count(item);
        Ok(HitWeapon {
            full_name: item.full_name(),
            melee: !categories.is_empty(),
            categories,
            explosive,
            ranged,
            push_back_mod: f("pushBackMod")?,
            knock_back_on_no_death: b("knockBackOnNoDeath")?,
            splat_blood_on_no_death: b("splatBloodOnNoDeath")?,
            splat_number: match item.get("splatNumber") {
                Some(Value::I32(v)) => *v,
                _ => return Err("Item field splatNumber is not an integer".to_string()),
            },
            critical_damage_multiplier,
            // `(float) Math.toRadians(hitAngleMod)`
            hit_angle_mod: f64::from(f("hitAngleMod")?).to_radians() as f32,
            two_hand_weapon: b("twoHandWeapon")?,
            ammo_type: {
                let named = item.unported.iter().find(|(k, _)| k == "ammotype");
                named.map(|(_, v)| v.trim().to_string())
            },
            physics_object: match item.get("physicsObject") {
                Some(Value::Str(Some(s))) => Some(s.clone()),
                _ => None,
            },
            damage_category: match item.get("damageCategory") {
                Some(Value::Str(Some(s))) => Some(s.clone()),
                _ => None,
            },
            damage_make_hole: b("damageMakeHole")?,
            model_index_count,
        })
    }

    /// InventoryItemFactory.CreateItem(type) -> Item.InstanceItem: the random draws of making the item. The outfit
    /// seed `OutfitRNG.setSeed(Rand.Next(Integer.MAX_VALUE))` (put back afterwards), then `synchWithVisual`'s `modelIndex = Rand.Next(size)`
    /// when the script lists weapon sprites or static models by index, then `item.id = Rand.Next(2146250223)`. (The
    /// item configurator and `initialiseItem` draw nothing for the weapons measured.)
    pub fn create_item_draws(&self, world: &mut ZombieWorld) {
        // `seed = OutfitRNG.getSeed(); OutfitRNG.setSeed(Rand.Next(MAX)); item.synchWithVisual(); OutfitRNG.setSeed(seed)`:
        // `LocationRNG.getSeed` is the seeding state (not the generator's position), so the outfit generator restarts
        // from the seed it had, 2 splitmix steps on
        let seed = world.outfit_rng.get_seed();
        let outfit_seed = world.rand.next(i32::MAX);
        world.outfit_rng.set_seed(i64::from(outfit_seed));
        if let Some(n) = self.model_index_count {
            let _ = world.rand.next(n);
        }
        world.outfit_rng.set_seed(seed);
        let _ = world.rand.next(2146250223);
    }

    /// HandWeapon.isOfWeaponCategory(base:<path>)
    pub fn is_of_category(&self, path: &str) -> bool {
        self.categories
            .iter()
            .any(|c| c.namespace == "base" && c.path == path)
    }

    /// HandWeapon.getStaggerBackTimeMod(wielder, target) for a zombie target and the stand-in wielder:
    /// `pushBackMod * getKnockbackMod(wielder) * wielder.getShovingMod()`, 0 for a small blade.
    pub fn stagger_back_time_mod(&self) -> f32 {
        if self.is_of_category("smallblade") {
            0.0
        } else {
            // getKnockbackMod: 2.0 for an axe at Axe level 6 or more (the stand-in has level 0)
            self.push_back_mod * 1.0f32 * WIELDER_SHOVING_MOD
        }
    }
}

/// Item.InstanceItem -> synchWithVisual: the size of the list `modelIndex = Rand.Next(size)` picks from, if any: the
/// weapon sprites by index, else the static models or world static models by index (the lists are kept only when
/// non-empty).
pub fn item_model_index_count(item: &Item) -> Option<i32> {
    let (mut weapon_sprites, mut static_models, mut world_static_models) = (None, None, None);
    let count = |val: &str| crate::java::split_char(val, ';').len() as i32;
    for (key, val) in &item.unported {
        match key.as_str() {
            "weaponspritesbyindex" => weapon_sprites = Some(count(val)),
            "staticmodelsbyindex" => static_models = Some(count(val)),
            "worldstaticmodelsbyindex" => world_static_models = Some(count(val)),
            _ => {}
        }
    }
    weapon_sprites.or(match (static_models, world_static_models) {
        (Some(a), Some(b)) => Some(i32::max(a, b)),
        (a, b) => a.or(b),
    })
}

/// IsoMovingObject.getVectorFromDirection(vec, dir)
fn vector_from_direction(dir: IsoDirections) -> Vector2 {
    let (x, y) = match dir {
        IsoDirections::S => (0.0, 1.0),
        IsoDirections::N => (0.0, -1.0),
        IsoDirections::E => (1.0, 0.0),
        IsoDirections::W => (-1.0, 0.0),
        IsoDirections::NW => (-1.0, -1.0),
        IsoDirections::NE => (1.0, -1.0),
        IsoDirections::SW => (-1.0, 1.0),
        IsoDirections::SE => (1.0, 1.0),
    };
    let mut v = Vector2::new(x, y);
    v.normalize();
    v
}

/// IsoUtils.DistanceToSquared(fromX, fromY, toX, toY): `(float) (pow(dx, 2.0) + pow(dy, 2.0))`
fn distance_to_squared(from_x: f32, from_y: f32, to_x: f32, to_y: f32) -> f32 {
    let dx = f64::from(to_x - from_x);
    let dy = f64::from(to_y - from_y);
    (dx * dx + dy * dy) as f32
}

/// `IsoGridSquare.testCollideAdjacent(null, x, y, z)`: no mover, so no special object is asked; the stored collide
/// matrix (`useSlowCollision` false) and the `-1` marker decide.
fn test_collide_adjacent_no_mover(sq: &IsoGridSquare, x: i32, y: i32, z: i32) -> bool {
    if sq.collide_matrix == -1 {
        return true;
    }
    if !((-1..=1).contains(&x) && (-1..=1).contains(&y) && (-1..=1).contains(&z)) {
        return true;
    }
    sq.collide_matrix & (1 << ((x + 1) + (y + 1) * 3 + (z + 1) * 9)) != 0
}

impl IsoZombie {
    /// zombie.characters.IsoZombie.Hit(weapon, wielder, damageSplit, bIgnoreDamage, modDelta, bRemote) for a melee
    /// hit by the player stand-in. Draws as the original: the body part, `NextBool(7)`, the crit head, then
    /// `IsoGameCharacter.Hit` (see `hit_character`), then the stagger back when the zombie is close and attacking.
    pub fn hit(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
        weapon: &HitWeapon,
        damage_split: f32,
        modifiers: HitModifiers,
    ) -> Result<f32, String> {
        let mut body_part = world
            .rand
            .next_range(BODY_PART_TORSO_UPPER, BODY_PART_TORSO_LOWER + 1);
        if world.rand.next_bool(7) {
            body_part = BODY_PART_HEAD;
        }
        if rd.world.player.critical_hit && world.rand.next_bool(3) {
            body_part = BODY_PART_HEAD;
        }
        self.on_hit_zombie(world, rd, weapon, body_part)?;
        self.sp.last_hit_part = body_part;
        let damage = self.hit_character(world, rd, weapon, damage_split, modifiers)?;
        self.time_since_seen_flesh = 0.0;
        let dist_to_proper = {
            let m = &self.character.moving;
            let p = &rd.world.player;
            let sq = distance_to_squared(m.x, m.y, p.x, p.y);
            f64::from(sq).sqrt() as f32
        };
        if !self.is_dead()
            && !self.on_floor
            && !modifiers.ignore_damage
            && dist_to_proper <= 0.9
            && matches!(
                self.current_state,
                Some(ZombieState::Attack) | Some(ZombieState::Lunge)
            )
        {
            self.sp.hit_force = 0.5;
            self.change_state(ZombieState::StaggerBack, world, rd)?;
        }
        Ok(damage)
    }

    /// zombie.characters.IsoGameCharacter.addVisualDamage -> addBodyVisualFromItemType("Base." + texture)
    pub fn add_visual_damage(
        &mut self,
        outfit_rng: &mut OutfitRng,
        asset: &DamageAsset,
    ) -> Result<(), String> {
        // ClothingItemReference.randomize: `active = OutfitRNG.Next(0, 1) <= probability`, the hue and tint, the
        // picked base texture and texture choice, the decal
        let _ = outfit_rng.next_float(0.0, 1.0);
        if asset.allow_random_hue || asset.allow_random_tint || asset.decal_group {
            return Err(format!(
                "addVisualDamage: the clothing item {} has a random hue, tint or decal (not ported)",
                asset.name
            ));
        }
        let base_texture = outfit_rng
            .pick_random_index(asset.base_textures)
            .map_or(-1, |i| i as i32);
        let texture_choice = outfit_rng
            .pick_random_index(asset.texture_choices)
            .map_or(-1, |i| i as i32);
        // isDuplicateBodyVisual: the same clothing item, texture choice and base texture
        let visuals = &mut self.character.human_visual.body_visuals;
        let duplicate = visuals.iter().any(|v| {
            v.clothing_item_name == asset.name
                && v.texture_choice == texture_choice
                && v.base_texture == base_texture
        });
        if !duplicate {
            visuals.push(
                crate::zombie::core::skinnedmodel::visual::item_visual::ItemVisual {
                    full_type: format!("Base.{}", asset.name),
                    clothing_item_name: asset.name.clone(),
                    base_texture,
                    texture_choice,
                    ..Default::default()
                },
            );
        }
        Ok(())
    }

    /// LuaEventManager.triggerEvent("OnHitZombie", zombie, wielder, bodyPart, weapon): the game's one handler,
    /// `DamageModelDefinitions.OnHitZombie` (media/lua/shared/Definitions/DamageModelDefinitions.lua). Its table has
    /// one row for every body part a melee hit picks (torso, head) and critical state, all for the damage category
    /// "Slash", so a slashing weapon always has exactly one texture to put on the zombie (`ZombRand(1, 2)` is the Lua
    /// generator `RandLua`, whose position the port does not track: UNKNOWN, not read anywhere). The texture is a
    /// body visual drawn with `ClothingItemReference.randomize` (the `OutfitRNG` probability, hue, tint, base texture,
    /// texture choice and decal draws of its clothing item) and, for a weapon that makes holes, three holes.
    fn on_hit_zombie(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
        weapon: &HitWeapon,
        body_part: i32,
    ) -> Result<(), String> {
        // DamageModelDefinitions.addDefinition(texture, bodyPart, {"Slash"}, criticalHit)
        const DEFINITIONS: [(&str, i32, bool); 6] = [
            ("ZedDmg_BELLY_Slash", BODY_PART_TORSO_LOWER, false),
            ("ZedDmg_BELLY_Skin", BODY_PART_TORSO_LOWER, true),
            ("ZedDmg_CHEST_Slash", BODY_PART_TORSO_UPPER, false),
            ("ZedDmg_BELLY_Skin", BODY_PART_TORSO_UPPER, true),
            ("ZedDmg_HEAD_Slash", BODY_PART_HEAD, false),
            ("ZedDmg_HEAD_Skin", BODY_PART_HEAD, true),
        ];
        if weapon.damage_category.as_deref() != Some("Slash") {
            return Ok(());
        }
        let crit = rd.world.player.critical_hit;
        // checkCrit: a row with `criticalHit` needs a critical hit, one without needs none
        let mut possible = DEFINITIONS
            .iter()
            .filter(|(_, part, row_crit)| *part == body_part && *row_crit == crit);
        let Some((texture, _, _)) = possible.next() else {
            return Ok(());
        };
        if possible.next().is_some() {
            return Err(
                "OnHitZombie: more than one damage texture (ZombRand is not tracked)".into(),
            );
        }
        // IsoGameCharacter.addVisualDamage -> addBodyVisualFromItemType("Base." + texture)
        let asset = rd
            .world
            .damage_assets
            .get(*texture)
            .ok_or_else(|| format!("OnHitZombie: the clothing item {texture} is not loaded"))?;
        self.add_visual_damage(&mut world.outfit_rng, asset)?;
        // `weapon:isDamageMakeHole()`: three `addHole(BloodBodyPartType.FromIndex(BodyPartType.ToIndex(part)))`: with
        // nothing worn the hole goes on the HumanVisual (`setHole`: -1)
        if weapon.damage_make_hole {
            for _ in 0..3 {
                self.character.human_visual.holes[body_part as usize] = -1;
            }
        }
        Ok(())
    }

    /// `IsoZombie.Hit` with the single-player world's read view made as `tick_sp` makes it.
    pub fn hit_sp(
        &mut self,
        world: &mut ZombieWorld,
        squares: &dyn crate::zombie::iso::iso_grid_square::GetSquare,
        weapon: &HitWeapon,
        damage_split: f32,
    ) -> Result<f32, String> {
        let spw = world
            .sp
            .clone()
            .ok_or("IsoZombie.Hit: the world has no single-player part")?;
        let rd = SpRead::new(squares, &spw);
        let damage = self.hit(world, &rd, weapon, damage_split, HitModifiers::default())?;
        rd.check()?;
        Ok(damage)
    }

    /// zombie.iso.objects.IsoTrap.explosion of a zombie on the square, then CombatManager.processInstantExplosion.
    /// `weapon` of `HitWeapon::from_explosive`; `modifiers` has the thrower's facts; `part` is
    /// RagdollBodyPart.getRandomPart, drawn from a java.util.Random the original seeds by the clock.
    pub fn explode_sp(
        &mut self,
        world: &mut ZombieWorld,
        squares: &dyn crate::zombie::iso::iso_grid_square::GetSquare,
        weapon: &HitWeapon,
        (power, extra_damage): (i32, f32),
        part: usize,
        modifiers: HitModifiers,
    ) -> Result<f32, String> {
        let spw = world.sp.clone().ok_or("blast: no single-player world")?;
        let rd = SpRead::new(squares, &spw);
        let power = power.min(100) as f32 / 20.0;
        let split = world.rand.next_float(power, power * 2.0) + extra_damage;
        let damage = self.hit(world, &rd, weapon, split, modifiers)?;
        // processInstantExplosion: setUsePhysicHitReaction(!canRagdoll()), then the settings' draw replaces it
        self.sp.use_physic_hit_reaction = world.rand.next_float(0.0, 100.0) <= 100.0;
        self.sp.hit_reaction = "ShotChest".into();
        self.add_ballistics_target(world, &rd);
        // createCombatData
        if self.sp.anim_player.is_some() && self.can_ragdoll(&rd) {
            let named = weapon.ammo_type.clone();
            self.sp.combat_damage = Some(CombatDamage {
                body_part: part,
                // a trap read from the save has no target square: the original throws before the impulse
                source: named
                    .or_else(|| weapon.physics_object.clone())
                    .filter(|_| modifiers.attack_target.is_some()),
                from: modifiers.attack_target.unwrap_or_default(),
            });
        }
        rd.check()?;
        Ok(damage)
    }

    /// zombie.iso.objects.IsoTrap.smoke of a zombie on the square
    pub fn smoke_sp(
        &mut self,
        world: &mut ZombieWorld,
        squares: &dyn crate::zombie::iso::iso_grid_square::GetSquare,
    ) -> Result<(), String> {
        let spw = world.sp.clone().ok_or("smoke: no single-player world")?;
        let rd = SpRead::new(squares, &spw);
        self.sp.target = false;
        self.change_state(ZombieState::Idle, world, &rd)?;
        rd.check()
    }

    /// Live wielder attributes, using the same native hit pipeline as hit_sp.
    /// Named hit reactions and clothing defence remain outside this entry point.
    pub fn hit_live_sp(
        &mut self,
        world: &mut ZombieWorld,
        squares: &dyn crate::zombie::iso::iso_grid_square::GetSquare,
        weapon: &HitWeapon,
        damage_split: f32,
        modifiers: HitModifiers,
    ) -> Result<f32, String> {
        let spw = world.sp.clone().ok_or("live hit: no single-player world")?;
        let rd = SpRead::new(squares, &spw);
        let damage = self.hit(world, &rd, weapon, damage_split, modifiers)?;
        rd.check()?;
        Ok(damage)
    }

    /// IsoGameCharacter.isDead: `health <= 0`
    pub fn is_dead(&self) -> bool {
        self.character.health <= 0.0
    }

    /// zombie.characters.IsoGameCharacter.Hit(weapon, wielder, damageSplit, bIgnoreDamage, modDelta, bRemote) for a
    /// zombie target.
    fn hit_character(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
        weapon: &HitWeapon,
        mut damage_split: f32,
        modifiers: HitModifiers,
    ) -> Result<f32, String> {
        if weapon.melee && !modifiers.ignore_damage {
            self.sp.hit_time += 1;
            if self.sp.hit_time >= 4 && !modifiers.remote {
                damage_split *= (self.sp.hit_time as f32 - 2.0f32) * 1.5f32;
            }
        }
        // `player.isDoShove() && !wielder.isAimAtFloor()`: the stand-in does not shove
        // OnWeaponHitCharacter, OnPlayerGetDamage, LuaHookManager.TriggerHook("WeaponHitCharacter"): no handler
        // changes anything (no random draw measured)
        // HandWeapon.getStaggerBackTimeMod: preserve Java multiplication order and the live wielder's perks.
        self.sp.stagger_time_mod = if weapon.is_of_category("smallblade") {
            0.0
        } else {
            weapon.push_back_mod
                * if weapon.is_of_category("axe") && modifiers.wielder.weapon_level >= 6 {
                    2.0
                } else {
                    1.0
                }
                * modifiers.wielder.shoving_mod
        };
        // Record the hit sound for the headless oracle; the live sound manager owns actual sound dispatch.
        self.sp.world_sound_made = true;
        self.calculate_hit_direction(weapon, rd, modifiers.attack_target);
        // setAttackedBy(wielder): the stand-in
        let damage = if modifiers.remote {
            damage_split
        } else {
            self.process_hit_damage(weapon, rd, damage_split, modifiers)
        };
        self.hit_consequences(world, rd, weapon, modifiers, damage)?;
        Ok(damage)
    }

    /// IsoGameCharacter.calculateHitDirection: from the wielder through the zombie, scaled by the push back and
    /// turned by `hitAngleMod`.
    fn calculate_hit_direction(
        &mut self,
        weapon: &HitWeapon,
        rd: &SpRead,
        attack_target: Option<[f32; 3]>,
    ) {
        let m = &self.character.moving;
        let p = &rd.world.player;
        let mut dir = Vector2::new(m.x, m.y);
        // `handWeapon.getAttackTargetSquare(null)` is null for a hand weapon that is not a trap
        let from = attack_target.map_or((p.x, p.y), |a| (a[0], a[1]));
        dir.x -= from.0;
        dir.y -= from.1;
        dir.normalize();
        dir.x *= weapon.push_back_mod;
        dir.y *= weapon.push_back_mod;
        dir.rotate(weapon.hit_angle_mod);
        self.sp.hit_dir = dir;
    }

    /// IsoGameCharacter.processHitDamage: the damage and (as a side effect) the hit force.
    fn process_hit_damage(
        &mut self,
        weapon: &HitWeapon,
        rd: &SpRead,
        damage_split: f32,
        modifiers: HitModifiers,
    ) -> f32 {
        let p = &rd.world.player;
        let mut damage = damage_split * modifiers.mod_delta;
        if weapon.explosive {
            // processInstantExplosionHitDamage
            return damage;
        }
        let mut dmg_test = damage;
        if modifiers.ignore_damage {
            dmg_test = damage / 2.7f32;
        }
        let mut f = dmg_test * modifiers.wielder.shoving_mod;
        if f > 1.0 {
            f = 1.0;
        }
        self.sp.hit_force = f;
        if !weapon.ranged && modifiers.wielder.strong {
            self.sp.hit_force *= 1.4;
        }
        if !weapon.ranged && modifiers.wielder.weak {
            self.sp.hit_force *= 0.6;
        }
        let mut del = modifiers.wielder.endurance;
        del *= WIELDER_KNOCKBACK_ATTACK_MOD;
        if del < 0.5 {
            del *= 1.3f32;
            if del < 0.4 {
                del = 0.4;
            }
            self.sp.hit_force *= del;
        }
        // `wielder instanceof IsoPlayer && !bIgnoreDamage`
        if !modifiers.ignore_damage {
            self.sp.hit_force *= 2.0f32;
        }
        // Floor shoves do not receive the standing behind-target damage bonus.
        if !modifiers.ignore_damage
            && (modifiers.floor_stomp.is_none() || modifiers.floor_weapon_attack)
        {
            let m = &self.character.moving;
            let mut o_pos = Vector2::new(m.x, m.y);
            o_pos.x -= p.x;
            o_pos.y -= p.y;
            let dir = vector_from_direction(self.character.forward_iso_direction());
            o_pos.normalize();
            let dot = o_pos.x * dir.x + o_pos.y * dir.y;
            if dot > -0.3f32 {
                damage *= 1.5f32;
            }
        }
        // CombatManager.applyPlayerReceivedDamageModifier: the zombie is no IsoPlayer
        damage *= NON_PLAYER_RECEIVED_DAMAGE_MULTIPLIER;
        // CombatManager.applyWeaponLevelDamageModifier
        let weapon_level = modifiers.wielder.weapon_level.clamp(0, 10);
        damage *= BASE_WEAPON_DAMAGE_MULTIPLIER
            + weapon_level as f32 * WEAPON_LEVEL_DAMAGE_MULTIPLIER_INCREMENT;
        // IsoGameCharacter.processHitDamage: armed prone attacks have a
        // distinct multiplier, in addition to the ordinary critical roll.
        if modifiers.floor_weapon_attack && !modifiers.ignore_damage && !weapon.ranged {
            damage *= f32::max(5.0, weapon.critical_damage_multiplier);
        }
        if p.critical_hit && !modifiers.ignore_damage {
            damage *= f32::max(2.0f32, weapon.critical_damage_multiplier);
        }
        // CombatManager.applyOneHandedDamagePenalty: `isItemInBothHands(weapon)` is false (empty hands)
        let using_two_handed_incorrectly = weapon.two_hand_weapon && !modifiers.wielder.both_hands;
        damage
            * if using_two_handed_incorrectly {
                DAMAGE_PENALTY_ONE_HANDED_TWO_HANDED_WEAPON_MULTIPLIER
            } else {
                1.0
            }
    }

    /// IsoGameCharacter.hitConsequences, then IsoZombie.hitConsequences (the zombie's override calls super first).
    fn hit_consequences(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
        weapon: &HitWeapon,
        modifiers: HitModifiers,
        mut damage: f32,
    ) -> Result<(), String> {
        // IsoZombie.hitConsequences: `!isOnlyJawStab() || isCloseKilled()` (the jaw stab flag is never set here)
        if !modifiers.ignore_damage {
            // applyGlobalDamageReductionMultipliers
            if weapon.melee {
                damage *= GLOBAL_MELEE_DAMAGE_REDUCTION_MULTIPLIER;
            }
            // CombatManager.applyDamage -> `isInvulnerable()` is false -> IsoGameCharacter.applyDamage
            self.character.health -= damage;
            if self.character.health < 0.0 {
                self.character.health = 0.0;
            }
        }
        if self.is_dead() {
            // `!isOnKillDone()`: wielder.setZombieKills(+1), then `Kill(weapon, wielder)` (no server, no client)
            if !self.sp.on_kill_done {
                self.sp.counted_kill = true;
                self.kill(world, rd, Some(weapon))?;
            }
        } else {
            if weapon.splat_blood_on_no_death {
                self.splat_blood(world, rd, 2, 0.2f32)?;
            }
            // `!weapon.isRanged() && knockBackOnNoDeath`: wielder.xp.AddXP(Strength, 2.0F), invisible to the zombie
        }
        // IsoZombie.hitConsequences
        let anim = self
            .anim
            .as_mut()
            .ok_or("IsoZombie.hitConsequences: no animator")?;
        anim.action_context.report_event("wasHit");
        let mut reaction_critical = rd.world.player.critical_hit;
        if !modifiers.remote {
            if let Some(part) = modifiers.ranged_part {
                let shot = super::iso_zombie_shot::Shot {
                    part,
                    critical_chance: modifiers.ranged_critical_chance,
                    forward: modifiers.wielder.forward,
                };
                self.sp.stagger_back = false;
                reaction_critical = self.process_shot(world, rd, weapon, shot)?.1;
            } else {
                self.process_hit(world, weapon, rd, modifiers.wielder.forward)?;
            }
            if let Some(location) = modifiers.floor_stomp {
                self.sp.stagger_back = false;
                self.sp.hit_reaction = "Floor".into();
                self.sp.floor_hit_head = match location {
                    FloorHit::Head(n) => n,
                    _ => 0,
                };
            }
        }
        // setTarget(wielder): `GameClient.client` is false
        self.sp.target = true;
        // `!GameServer.server && !GameClient.client`: setKnockedDown(crit || onFloor || alwaysKnockedDown), the zombie is never always knocked down
        self.sp.knocked_down = reaction_critical || self.on_floor;
        self.check_climb_over_fence_hit(rd);
        self.check_climb_through_window_hit(rd);
        // Standing shove is not a crawler-conversion attack.
        if !modifiers.ignore_damage && self.should_become_crawler(world, rd, modifiers.floor_stomp)
        {
            self.sp.become_crawler = true;
        }
        Ok(())
    }

    /// `getVariableBoolean(key)` / `isVariable(key, value)` of a climbing state's variable
    fn climb_variable(&self, rd: &SpRead, key: &str, value: &str) -> bool {
        self.sp_get_variable(key, rd)
            .and_then(|v| v.get_value_string())
            .is_some_and(|v| java::equals_ignore_case(&v, value))
    }

    /// zombie.characters.IsoZombie.checkClimbOverFenceHit
    fn check_climb_over_fence_hit(&mut self, rd: &SpRead) {
        if !self.on_floor
            && self.current_state == Some(ZombieState::ClimbFence)
            && self.climb_variable(rd, "ClimbFenceStarted", "true")
            && !self.climb_variable(rd, "ClimbFenceOutcome", "fall")
            && !self.climb_variable(rd, "ClimbFenceFlopped", "true")
        {
            if let Some(p) = self.sp.climb.fence {
                self.climb_fence_window_hit(p.end.0, p.end.1);
            }
        }
    }

    /// zombie.characters.IsoZombie.checkClimbThroughWindowHit
    fn check_climb_through_window_hit(&mut self, rd: &SpRead) {
        if !self.on_floor
            && self.current_state == Some(ZombieState::ClimbWindow)
            && self.climb_variable(rd, "ClimbWindowStarted", "true")
            && !self.climb_variable(rd, "ClimbWindowOutcome", "fall")
            && !self.climb_variable(rd, "ClimbWindowFlopped", "true")
        {
            if let Some(p) = self.sp.climb.window {
                self.climb_fence_window_hit(p.end.0, p.end.1);
            }
        }
    }

    /// zombie.characters.IsoZombie.climbFenceWindowHit: onto the far square, down on the front
    fn climb_fence_window_hit(&mut self, end_x: i32, end_y: i32) {
        use crate::zombie::iso::iso_directions::IsoDirections;
        let dir = self.character.forward_iso_direction();
        let m = &mut self.character.moving;
        match dir {
            IsoDirections::W => {
                m.x = end_x as f32 + 0.9f32;
                self.sp.next_x = m.x;
                self.sp.last_x = m.x;
            }
            IsoDirections::E => {
                m.x = end_x as f32 + 0.1f32;
                self.sp.next_x = m.x;
                self.sp.last_x = m.x;
            }
            IsoDirections::N => {
                m.y = end_y as f32 + 0.9f32;
                self.sp.next_y = m.y;
                self.sp.last_y = m.y;
            }
            IsoDirections::S => {
                m.y = end_y as f32 + 0.1f32;
                self.sp.next_y = m.y;
                self.sp.last_y = m.y;
            }
            _ => {}
        }
        self.sp.stagger_back = false;
        self.sp.knocked_down = true;
        self.on_floor = true;
        self.sp.fall_on_front = true;
        self.sp.hit_reaction = "FenceWindow".into();
    }

    /// IsoZombie.shouldBecomeCrawler(attacker): the player stand-in, neither shoving nor aiming at the floor.
    fn should_become_crawler(
        &mut self,
        world: &mut ZombieWorld,
        _rd: &SpRead,
        floor: Option<FloorHit>,
    ) -> bool {
        if self.sp.become_crawler {
            return true;
        }
        if self.crawling {
            return false;
        }
        // Core.lastStand is false
        if self.is_dead() {
            return false;
        }
        // isCloseKilled() is false; `!player.isAimAtFloor() && player.isDoShove()` is false
        world.rand.next_bool(match floor {
            Some(FloorHit::Legs) => 7,
            Some(_) => 15,
            None => 30,
        })
    }

    /// zombie.CombatManager.processHit(weapon, wielder, target) for a melee weapon: the draws of
    /// `setUsePhysicHitReaction`, `calculateShotDirection` and `applyBlood`, then the hit reaction.
    fn process_hit(
        &mut self,
        world: &mut ZombieWorld,
        weapon: &HitWeapon,
        rd: &SpRead,
        player_fwd: (f32, f32),
    ) -> Result<(), String> {
        // HitReaction.fromString(wielder.getVariableString("ZombieHitReaction")): unset -> NONE
        // setUsePhysicHitReaction: `canRagdoll()` (the zombie has its animation player and a state that allows it: not
        // while it climbs), then
        // RagdollSettingsManager.usePhysicHitReaction: `Rand.Next(0.0F, 100.0F)`; only a ranged weapon uses it
        let can_ragdoll = self.sp.anim_player.is_some() && self.can_ragdoll(rd);
        if !can_ragdoll {
            self.sp.use_physic_hit_reaction = false;
        } else {
            let _chance = world.rand.next_float(0.0, 100.0);
            // only a ranged weapon uses the result (a ranged weapon is an `Err` in `HitWeapon::from_item`)
            self.sp.use_physic_hit_reaction = false;
        }
        // calculateShotDirection(wielder, target)
        self.calculate_shot_direction(world, player_fwd);
        // applyBlood with HitReaction.NONE: the default branch
        // (a blunt weapon and any weapon that is not unarmed draw the same random body part)
        // (`addBlood(part, false, !blunt, true)`: a blunt weapon splashes, any other bites)
        if weapon.is_of_category("blunt") || !weapon.is_of_category("unarmed") {
            let part = world.rand.next_range(BLOOD_UPPER_ARM_L, BLOOD_GROIN);
            let blunt = weapon.is_of_category("blunt");
            self.add_blood(
                &mut world.outfit_rng,
                rd.world.clothing_degradation,
                Some(part as usize),
                false,
                !blunt,
                true,
            );
        }
        // `target instanceof IsoZombie && getEatBodyTarget() != null`: the reaction is ON_KNEES or EATING (it replaces any
        // other, `hitReaction != NONE`: no stagger back); `getEatBodyTarget()` is the zombie's own field, not the
        // variable that reads and updates it
        if self.sp.eat.get().target.is_some() {
            let on_knees = {
                let ctx = self.anim.as_ref().map(|a| &a.action_context);
                self.sp_variable_boolean(ctx, "onknees", rd)
            };
            self.sp.hit_reaction = if on_knees { "OnKnees" } else { "Eating" }.to_string();
            // getBodyPart(default): the spine, no draw; createCombatData: `usePhysicHitReaction()` is false
            return Ok(());
        }
        // `hitReaction == FLOOR`: no
        // hitReaction == NONE: setStaggerBack(true), setHitReaction("")
        self.sp.stagger_back = true;
        self.sp.hit_reaction = String::new();
        // createCombatData: `usePhysicHitReaction()` is false
        Ok(())
    }

    /// CombatManager.calculateShotDirection(wielder, target): the angle between the wielder's and the zombie's
    /// forward directions decides which draw is made.
    fn calculate_shot_direction(&mut self, world: &mut ZombieWorld, player_fwd: (f32, f32)) {
        let zombie_fwd = (
            f64::from(self.character.forward_direction.x),
            f64::from(self.character.forward_direction.y),
        );
        let cross_product =
            f64::from(player_fwd.0) * zombie_fwd.1 - f64::from(player_fwd.1) * zombie_fwd.0;
        let cross_product_sign = if cross_product >= 0.0 { 1.0 } else { -1.0 };
        let dot_product =
            f64::from(player_fwd.0) * zombie_fwd.0 + f64::from(player_fwd.1) * zombie_fwd.1;
        let mut angle_between = crate::java_fdlibm::acos(dot_product) * cross_product_sign;
        if angle_between < 0.0 {
            angle_between += std::f64::consts::PI * 2.0;
        }
        let deg = angle_between.to_degrees();
        // the result is not read by a melee hit; only the draws matter
        if deg < 45.0 || (180.0..225.0).contains(&deg) {
            let _ = world.rand.next(9);
        } else if (45.0..90.0).contains(&deg)
            || (135.0..180.0).contains(&deg)
            || (225.0..270.0).contains(&deg)
            || deg >= 315.0
        {
            let _ = world.rand.next(4);
        }
    }

    /// IsoGameCharacter.splatBlood(dist, alpha) -> IsoGridSquare.splatBlood: the draws of the wall splats on the
    /// west and north walls within `dist` squares (the `IsoWallBloodSplat` objects themselves are not kept).
    pub(crate) fn splat_blood(
        &mut self,
        world: &mut ZombieWorld,
        rd: &SpRead,
        dist: i32,
        _alpha: f32,
    ) -> Result<(), String> {
        let Some(cur) = self.sp.current else {
            return Ok(());
        };
        let g = Sq(rd.squares);
        let _ = &g;
        let sq_at = |x: i32, y: i32, z: i32| rd.squares.get_grid_square(x, y, z);
        let this = sq_at(cur.0, cur.1, cur.2);
        let mut n = this;
        let mut w = this;
        let (tx, ty, tz) = (
            pz_math::fastfloor(cur.0 as f32),
            pz_math::fastfloor(cur.1 as f32),
            pz_math::fastfloor(cur.2 as f32),
        );
        for d_use in 0..dist {
            if n.is_some() {
                n = sq_at(tx, ty - d_use, tz);
            }
            if w.is_some() {
                w = sq_at(tx - d_use, ty, tz);
            }
            if let Some(ws) = w {
                if test_collide_adjacent_no_mover(ws, -1, 0, 0) {
                    self.splat_wall(world, rd, ws, true);
                    w = None;
                }
            }
            if let Some(ns) = n {
                if test_collide_adjacent_no_mover(ns, 0, -1, 0) {
                    self.splat_wall(world, rd, ns, false);
                    n = None;
                }
            }
        }
        Ok(())
    }

    /// The west (`west` true) or north wall part of `IsoGridSquare.splatBlood`'s loop body: which squares the splat
    /// covers and the sprite id, as draws.
    fn splat_wall(&mut self, world: &mut ZombieWorld, rd: &SpRead, sq: &IsoGridSquare, west: bool) {
        let sq_at = |x: i32, y: i32, z: i32| rd.squares.get_grid_square(x, y, z);
        // the neighbours the square's `n/s/e/w` pointers hold: the loaded squares (UNKNOWN across a blocked path)
        let (off_x, off_y) = if west { (0, 1) } else { (1, 0) };
        // west: min from `getS()`, max from `getN()`; north: min from `getW()`, max from `getE()`
        let (lo_dx, lo_dy, hi_dx, hi_dy) = if west { (0, 1, 0, -1) } else { (-1, 0, 1, 0) };
        let (tx, ty) = if west { (-1, 0) } else { (0, -1) };
        let mut min = 0;
        let mut max = 0;
        if sq_at(sq.x + lo_dx, sq.y + lo_dy, sq.z)
            .is_some_and(|s| test_collide_adjacent_no_mover(s, tx, ty, 0))
        {
            min = -1;
        }
        if sq_at(sq.x + hi_dx, sq.y + hi_dy, sq.z)
            .is_some_and(|s| test_collide_adjacent_no_mover(s, tx, ty, 0))
        {
            max = 1;
        }
        let range = max - min;
        let mut do_two = false;
        let mut start_use = 0;
        let mut end_use = 0;
        if range > 0 && world.rand.next(2) == 0 {
            do_two = true;
            if range > 1 {
                if world.rand.next(2) == 0 {
                    start_use = -1;
                    end_use = 0;
                } else {
                    start_use = 0;
                    end_use = 1;
                }
            } else {
                start_use = min;
                end_use = max;
            }
        }
        let mut off_z = world.rand.next(100) as f32 / 300.0f32;
        let a = sq_at(sq.x + off_y * start_use, sq.y + off_x * start_use, sq.z);
        let b = sq_at(sq.x + off_y * end_use, sq.y + off_x * end_use, sq.z);
        let (cut, hoppable) = if west {
            (IsoFlagType::cutW, IsoFlagType::HoppableW)
        } else {
            (IsoFlagType::cutN, IsoFlagType::HoppableN)
        };
        match (a, b) {
            (Some(a), Some(b))
                if a.has(cut)
                    && b.has(cut)
                    && !a.properties.has(IsoFlagType::WallSE)
                    && !b.properties.has(IsoFlagType::WallSE)
                    && !a.has(hoppable)
                    && !b.has(hoppable) => {}
            _ => do_two = false,
        }
        if do_two {
            let mut id = (if west { 24 } else { 28 }) + world.rand.next(2) * 2;
            if world.rand.next(2) == 0 {
                id += 8;
            }
            let _ = id;
        } else {
            let id = match world.rand.next(3) {
                0 => (if west { 0 } else { 4 }) + world.rand.next(4),
                1 => (if west { 8 } else { 12 }) + world.rand.next(4),
                _ => (if west { 16 } else { 20 }) + world.rand.next(4),
            };
            if (west && (id == 17 || id == 19)) || (!west && (id == 20 || id == 22)) {
                off_z = 0.0;
            }
            let _ = off_z;
        }
    }

    /// StateMachine.changeState(state, null, false) for one of the states a hit leads to: leave the current one,
    /// enter the new one.
    pub(crate) fn change_state(
        &mut self,
        state: ZombieState,
        world: &mut ZombieWorld,
        rd: &SpRead,
    ) -> Result<(), String> {
        self.change_root_state(Some(state), world, rd)
    }

    /// zombie.ai.states.StaggerBackState.enter: `stateEventDelayTimer = getMaxStaggerTime` (no network).
    pub(crate) fn stagger_back_enter(&mut self) {
        // getMaxStaggerTime: `35 * hitForce * staggerTimeMod`, clamped to 20..30
        let time = 35.0f32 * self.sp.hit_force * self.sp.stagger_time_mod;
        self.character.moving.state_event_delay_timer = time.clamp(20.0, 30.0);
    }

    /// zombie.ai.states.StaggerBackState.execute: `getAnimationPlayer().setTargetToAngle()`
    pub(crate) fn stagger_back_execute(&mut self) {
        if let Some(p) = self.sp.anim_player.as_mut() {
            p.target_angle = p.angle;
        }
    }

    /// zombie.ai.states.StaggerBackState.exit: `setStaggerBack(false)`, `setShootable(true)`,
    /// `setDeferredMovementEnabled(true)`.
    pub(crate) fn stagger_back_exit(&mut self) {
        self.sp.stagger_back = false;
        self.sp.deferred_movement_enabled = true;
    }
}

/// `BodyPartType.Head` ordinal
const BODY_PART_HEAD: i32 = 8;

/// The flags and factors `IsoZombie.Hit` is called with (`bIgnoreDamage`, `modDelta`, `bRemote`).
#[derive(Clone, Copy, Debug)]
pub struct HitWielder {
    pub shoving_mod: f32,
    pub endurance: f32,
    pub strong: bool,
    pub weak: bool,
    pub weapon_level: i32,
    pub both_hands: bool,
    pub forward: (f32, f32),
}
impl Default for HitWielder {
    fn default() -> Self {
        Self {
            shoving_mod: WIELDER_SHOVING_MOD,
            endurance: WIELDER_ENDURANCE,
            strong: false,
            weak: false,
            weapon_level: WIELDER_WEAPON_LEVEL,
            both_hands: false,
            forward: WIELDER_FORWARD,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub enum FloorHit {
    Head(i32),
    Body,
    Legs,
}
#[derive(Clone, Copy, Debug)]
pub struct HitModifiers {
    pub floor_stomp: Option<FloorHit>,
    pub floor_weapon_attack: bool,
    /// `Shot.part`
    pub ranged_part: Option<u8>,
    pub ranged_critical_chance: i32,
    pub ignore_damage: bool,
    pub mod_delta: f32,
    pub remote: bool,
    pub wielder: HitWielder,
    /// handWeapon.getAttackTargetSquare: only a trap's weapon has one
    pub attack_target: Option<[f32; 3]>,
}

impl Default for HitModifiers {
    fn default() -> Self {
        HitModifiers {
            floor_stomp: None,
            floor_weapon_attack: false,
            ranged_part: None,
            ranged_critical_chance: 0,
            ignore_damage: false,
            mod_delta: 1.0,
            remote: false,
            wielder: HitWielder::default(),
            attack_target: None,
        }
    }
}

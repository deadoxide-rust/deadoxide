//! Live stock detachable-magazine semiautomatic operations at the original Lua animation events.
//! The caller owns the animation, primary-hand check, XP, and sounds.
use super::player_equipment::owned_item;
use crate::zombie::inventory::inventory_item::ItemType;
use crate::zombie::inventory::item_picker_roll::firearm::ammo_item_key;
use crate::zombie::inventory::item_picker_roll::{
    script_complex, script_float, script_int, script_str,
};
use crate::zombie::inventory::runtime::item::{
    is_detachable_magazine, is_detachable_semiauto, FirearmData,
};
use crate::zombie::inventory::runtime::{ContainerId, ItemId, World};

#[derive(Clone, Copy, Debug, Default)]
pub struct JamContext {
    pub multiplier: f32,
    pub aiming: i32,
    pub strength: i32,
    pub panic: i32,
    pub stress: i32,
    pub drunk: i32,
    pub dextrous: bool,
    pub all_thumbs: bool,
}

/// HandWeapon.isContainsClip/isRoundChambered/isJammed, validated against the live item.
pub fn state(world: &World<'_>, gun: ItemId) -> Result<FirearmData, String> {
    let item = world.items.get(gun).ok_or("unknown firearm")?;
    let s = item.firearm.as_ref().ok_or("not ported: firearm class")?;
    let script = world.scripts.item(item.script);
    if !is_detachable_semiauto(&item.full_type)
        || item.item_type != ItemType::Weapon
        || item.ammo_item.as_deref()
            != script_complex(script, "ammotype")
                .map(crate::java::trim)
                .and_then(ammo_item_key)
        || script_str(script, "magazineType") != Some(s.magazine_type.as_str())
        || !s.have_chamber
        || item.max_ammo != script_int(script, "maxAmmo")
        || item.max_ammo <= 0
        || !(0..=item.max_ammo).contains(&item.current_ammo_count)
        || (!s.contains_clip && item.current_ammo_count != 0)
        || (s.round_chambered && s.spent_round_chambered)
    {
        return Err("unsupported firearm state".into());
    }
    validate_family(world, item)?;
    Ok(s.clone())
}

/// Validate cross-script magazine/ammunition identity before a gun enters the arena.
pub(crate) fn validate_family(
    world: &World<'_>,
    item: &crate::zombie::inventory::runtime::LiveItem,
) -> Result<(), String> {
    let gun = item.firearm.as_ref().ok_or("missing firearm state")?;
    if !is_detachable_magazine(&gun.magazine_type) {
        return Err("unsupported magazine script".into());
    }
    let mag_id = world
        .scripts
        .find_item(&gun.magazine_type)
        .ok_or("missing magazine script")?;
    let mag = world.scripts.item(mag_id);
    let ammo_type = item
        .ammo_item
        .as_deref()
        .ok_or("missing firearm ammunition")?;
    let ammo_id = world
        .scripts
        .find_item(ammo_type)
        .ok_or("missing ammunition script")?;
    if world.script_class(mag_id)? != ItemType::Normal
        || world.script_class(ammo_id)? != ItemType::Normal
        || mag.has_components()
        || world.scripts.item(ammo_id).has_components()
        || script_complex(mag, "ammotype")
            .map(crate::java::trim)
            .and_then(ammo_item_key)
            != Some(ammo_type)
        || script_int(mag, "maxAmmo") != item.max_ammo
        || !script_complex(mag, "guntype").is_some_and(|s| {
            s.split(';')
                .any(|name| name.trim() == item.full_type.as_str())
        })
    {
        return Err("incompatible firearm magazine/ammunition scripts".into());
    }
    Ok(())
}

pub(crate) fn magazine(world: &World<'_>, id: ItemId) -> Result<i32, String> {
    let item = world.items.get(id).ok_or("unknown magazine")?;
    validate_magazine(world, item)
}

pub(crate) fn validate_magazine(
    world: &World<'_>,
    item: &crate::zombie::inventory::runtime::LiveItem,
) -> Result<i32, String> {
    let script = world.scripts.item(item.script);
    if !is_detachable_magazine(&item.full_type)
        || item.item_type != ItemType::Normal
        || item.ammo_item.is_none()
        || item.ammo_item.as_deref()
            != script_complex(script, "ammotype")
                .map(crate::java::trim)
                .and_then(ammo_item_key)
        || item.max_ammo != script_int(script, "maxAmmo")
        || item.max_ammo <= 0
        || !(0..=item.max_ammo).contains(&item.current_ammo_count)
    {
        return Err("unsupported magazine state".into());
    }
    let names = script_complex(script, "guntype").ok_or("missing magazine GunType")?;
    for name in names.split(';').map(str::trim) {
        let gun_id = world
            .scripts
            .find_item(name)
            .ok_or("missing magazine owner script")?;
        let gun = world.scripts.item(gun_id);
        if !is_detachable_semiauto(name)
            || world.script_class(gun_id)? != ItemType::Weapon
            || script_str(gun, "magazineType") != Some(item.full_type.as_str())
            || script_complex(gun, "ammotype")
                .map(crate::java::trim)
                .and_then(ammo_item_key)
                != item.ammo_item.as_deref()
            || script_int(gun, "maxAmmo") != item.max_ammo
        {
            return Err("incompatible magazine owner script".into());
        }
    }
    Ok(item.current_ammo_count)
}

/// ISLoadBulletsInMagazine.animEvent('InsertBullet'): consume one loose round.
pub fn load_magazine_round(
    world: &mut World<'_>,
    root: ContainerId,
    mag: ItemId,
    round: ItemId,
) -> Result<(), String> {
    owned_item(world, root, mag)?;
    let count = magazine(world, mag)?;
    if count >= world.items[mag].max_ammo {
        return Err("magazine full".into());
    }
    let ammo = owned_item(world, root, round)?;
    if Some(ammo.full_type.as_str()) != world.items[mag].ammo_item.as_deref()
        || ammo.item_type != ItemType::Normal
    {
        return Err("wrong ammunition".into());
    }
    if world.current_uses(round) > 1 {
        let uses = world.current_uses(round) - 1;
        world.set_current_uses(round, uses);
    } else {
        world.remove_item(root, round)?;
    }
    world.items[mag].current_ammo_count = count + 1;
    Ok(())
}

/// ISUnloadBulletsFromMagazine.animEvent('RemoveBullet'): restore one loose round.
pub fn unload_magazine_round(
    world: &mut World<'_>,
    root: ContainerId,
    mag: ItemId,
) -> Result<ItemId, String> {
    owned_item(world, root, mag)?;
    let count = magazine(world, mag)?;
    if count == 0 {
        return Err("magazine empty".into());
    }
    let ammo = world.items[mag]
        .ammo_item
        .clone()
        .ok_or("missing ammunition type")?;
    let round = world
        .add_item_type(root, &ammo)?
        .ok_or("missing ammunition script")?;
    world.items[mag].current_ammo_count = count - 1;
    Ok(round)
}

/// ISInsertMagazine.loadAmmo: remove the physical magazine and transfer its round count.
pub fn insert_magazine(
    world: &mut World<'_>,
    root: ContainerId,
    gun: ItemId,
    mag: ItemId,
) -> Result<(), String> {
    owned_item(world, root, gun)?;
    owned_item(world, root, mag)?;
    let mut s = state(world, gun)?;
    if s.contains_clip {
        return Err("magazine already inserted".into());
    }
    let count = magazine(world, mag)?;
    if world.items[mag].full_type != s.magazine_type
        || world.items[mag].max_ammo != world.items[gun].max_ammo
        || world.items[mag].ammo_item != world.items[gun].ammo_item
    {
        return Err("wrong firearm magazine".into());
    }
    world.remove_item(root, mag)?;
    world.items[gun].current_ammo_count = count;
    s.contains_clip = true;
    world.items[gun].firearm = Some(s);
    Ok(())
}

/// ISEjectMagazine.unloadAmmo: instantiate a fresh magazine, preserving the chamber.
pub fn eject_magazine(
    world: &mut World<'_>,
    root: ContainerId,
    gun: ItemId,
) -> Result<ItemId, String> {
    owned_item(world, root, gun)?;
    let mut s = state(world, gun)?;
    if !s.contains_clip {
        return Err("no magazine inserted".into());
    }
    let count = world.items[gun].current_ammo_count;
    let mag = world
        .add_item_type(root, &s.magazine_type)?
        .ok_or("missing magazine script")?;
    world.items[mag].current_ammo_count = count;
    world.items[gun].current_ammo_count = 0;
    s.contains_clip = false;
    world.items[gun].firearm = Some(s);
    Ok(mag)
}

/// ISReloadWeaponAction.canRack, for the admitted external magazine pistol.
pub fn can_rack(world: &World<'_>, gun: ItemId) -> Result<bool, String> {
    let s = state(world, gun)?;
    Ok(s.jammed
        || s.round_chambered
        || s.spent_round_chambered
        || world.items[gun].current_ammo_count > 0)
}

/// HandWeapon.checkJam: original condition, skill, and sandbox modifier, with world RNG.
fn check_jam(
    world: &mut World<'_>,
    gun: ItemId,
    s: &mut FirearmData,
    ctx: JamContext,
    racking: bool,
) {
    let item = &world.items[gun];
    let chance = script_float(world.scripts.item(item.script), "jamGunChance") * ctx.multiplier;
    if chance == 0.0 {
        return;
    }
    let limp =
        !racking && ((ctx.aiming < 3 && ctx.strength < 5) || (ctx.aiming < 5 && ctx.strength < 3));
    let modifier = 8.0 * (item.condition as f32 / item.condition_max as f32);
    let chance = (chance
        + (if limp { 0.5 } else { 0.0 })
        + (item.condition_max - item.condition) as f32 / modifier)
        * 0.01;
    if world.rand.next_float(0.0, 1.0) < chance {
        s.jammed = true;
    }
}

/// HandWeapon.checkUnJam: true when the weapon remains jammed.
fn check_unjam(world: &mut World<'_>, gun: ItemId, s: &mut FirearmData, ctx: JamContext) -> bool {
    let item = &world.items[gun];
    let modifier = 8.0 * (item.condition as f32 / item.condition_max as f32);
    let mut chance =
        8.0 - ctx.aiming as f32 * 0.5 + ((ctx.panic + ctx.stress + ctx.drunk) * 3) as f32;
    if ctx.dextrous {
        chance -= 2.0;
    }
    if ctx.all_thumbs {
        chance += 2.0;
    }
    let chance =
        1.0 - (chance.max(1.0) + (item.condition_max - item.condition) as f32 / modifier) * 0.01;
    if world.rand.next_float(0.0, 1.0) < chance {
        s.jammed = false;
    }
    s.jammed
}

/// ISRackFirearm.start/ejectSpentRounds: remove the spent cartridge before the animation event.
pub fn begin_rack(world: &mut World<'_>, root: ContainerId, gun: ItemId) -> Result<(), String> {
    owned_item(world, root, gun)?;
    let mut s = state(world, gun)?;
    s.spent_round_chambered = false;
    world.items[gun].firearm = Some(s);
    Ok(())
}

/// ISRackFirearm.rackBullet: return a live chamber round and feed another if present.
pub fn rack_with_context(
    world: &mut World<'_>,
    root: ContainerId,
    gun: ItemId,
    ctx: JamContext,
) -> Result<(), String> {
    owned_item(world, root, gun)?;
    let mut s = state(world, gun)?;
    if s.jammed && check_unjam(world, gun, &mut s, ctx) {
        world.items[gun].firearm = Some(s);
        return Ok(());
    }
    if !s.jammed && s.round_chambered {
        let ammo = world.items[gun]
            .ammo_item
            .clone()
            .ok_or("missing ammunition type")?;
        world
            .add_item_type(root, &ammo)?
            .ok_or("missing ammunition script")?;
    }
    s.round_chambered = false;
    s.jammed = false;
    if world.items[gun].current_ammo_count >= 1 {
        s.round_chambered = true;
        world.items[gun].current_ammo_count -= 1;
        check_jam(world, gun, &mut s, ctx, true);
    }
    world.items[gun].firearm = Some(s);
    Ok(())
}

/// Full rack operation for the default no-jam sandbox (animation adapters should use the split events).
pub fn rack(world: &mut World<'_>, root: ContainerId, gun: ItemId) -> Result<(), String> {
    begin_rack(world, root, gun)?;
    rack_with_context(world, root, gun, JamContext::default())
}

/// ISReloadWeaponAction.onShoot: discharge the chamber and feed the next round.
/// A dry or jammed weapon produces no shot and does not consume ammunition.
pub fn fire_round_with_context(
    world: &mut World<'_>,
    root: ContainerId,
    gun: ItemId,
    ctx: JamContext,
) -> Result<bool, String> {
    let item = owned_item(world, root, gun)?;
    let mut s = state(world, gun)?;
    if item.broken || s.jammed || !s.round_chambered {
        return Ok(false);
    }
    s.round_chambered = false;
    s.spent_round_chambered = true;
    // The admitted stock semiautomatics do not require manual racking or retain spent rounds.
    s.spent_round_chambered = false;
    if world.items[gun].current_ammo_count >= 1 {
        s.round_chambered = true;
        world.items[gun].current_ammo_count -= 1;
        check_jam(world, gun, &mut s, ctx, false);
    }
    world.items[gun].firearm = Some(s);
    Ok(true)
}

/// CombatManager.checkForConditionLoss + InventoryItem.damageCheck(0,1,false,true,owner).
/// Called at the end of the original combat hit processing, not unconditionally on every shot.
pub fn firearm_condition_loss(
    world: &mut World<'_>,
    root: ContainerId,
    gun: ItemId,
    process_condition_loss: bool,
    ranged_weapon_empty: bool,
) -> Result<bool, String> {
    owned_item(world, root, gun)?;
    state(world, gun)?;
    let item = &world.items[gun];
    if item.condition <= 0 || !(process_condition_loss || ranged_weapon_empty) {
        return Ok(false);
    }
    let chance = script_int(world.scripts.item(item.script), "conditionLowerChance");
    if world.rand.next_bool(chance) {
        let item = &mut world.items[gun];
        item.set_condition_no_sound(item.condition - 1);
        return Ok(true);
    }
    Ok(false)
}

/// Default no-jam sandbox convenience; use fire_round_with_context for live player stats.
pub fn fire_round(world: &mut World<'_>, root: ContainerId, gun: ItemId) -> Result<bool, String> {
    fire_round_with_context(world, root, gun, JamContext::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::java_nio::{ByteBuffer, ByteBufferWriter};
    use crate::zombie::inventory::runtime::Scripts;
    use crate::zombie::sandbox_options::SandboxOptions;
    use crate::zombie::scripting::script_manager::ScriptManager;

    #[test]
    #[ignore = "requires installed Project Zomboid 42.21 scripts"]
    fn actual_detachable_semiauto_families_and_native_roundtrip() {
        let path = std::path::PathBuf::from(std::env::var_os("PZ_ROOT").expect("PZ_ROOT"));
        let manager = ScriptManager::load(&path).unwrap();
        let scripts = Scripts::new(&manager);
        let mut world = World::new(&scripts, SandboxOptions::default(), 0.3, 17);
        let root = world.new_container("inventory", 50);
        let families = [
            ("Pistol", "9mmClip", "Bullets9mm", 15),
            ("Pistol2", "45Clip", "Bullets45", 7),
            ("Pistol3", "44Clip", "Bullets44", 8),
            ("AssaultRifle2", "M14Clip", "308Bullets", 20),
            ("JS14_Rifle", "JS14_Clip", "556Bullets", 20),
            ("TrapperCarbine", "45Clip", "Bullets45", 7),
        ];
        for (gun_type, mag_type, ammo_type, capacity) in families {
            let gun_type = format!("Base.{gun_type}");
            let mag_type = format!("Base.{mag_type}");
            let ammo_type = format!("Base.{ammo_type}");
            let gun = world.add_item_type(root, &gun_type).unwrap().unwrap();
            let mag = world.add_item_type(root, &mag_type).unwrap().unwrap();
            let s = state(&world, gun).unwrap();
            assert_eq!(s.magazine_type, mag_type);
            assert_eq!(world.items[gun].max_ammo, capacity);
            assert_eq!(
                world.items[gun].ammo_item.as_deref(),
                Some(ammo_type.as_str())
            );
            assert!(!s.round_chambered);
            let wrong_ammo = if ammo_type == "Base.Bullets9mm" {
                "Base.Bullets45"
            } else {
                "Base.Bullets9mm"
            };
            let wrong = world.add_item_type(root, wrong_ammo).unwrap().unwrap();
            assert!(load_magazine_round(&mut world, root, mag, wrong).is_err());
            assert_eq!(world.items[wrong].container, Some(root));
            let wrong_mag = if mag_type == "Base.9mmClip" {
                "Base.45Clip"
            } else {
                "Base.9mmClip"
            };
            let wrong = world.add_item_type(root, wrong_mag).unwrap().unwrap();
            assert!(insert_magazine(&mut world, root, gun, wrong).is_err());
            assert_eq!(world.items[wrong].container, Some(root));
            for _ in 0..3 {
                let loose = world.add_item_type(root, &ammo_type).unwrap().unwrap();
                load_magazine_round(&mut world, root, mag, loose).unwrap();
            }
            insert_magazine(&mut world, root, gun, mag).unwrap();
            rack(&mut world, root, gun).unwrap();
            assert_eq!(world.items[gun].current_ammo_count, 2);
            assert!(state(&world, gun).unwrap().round_chambered);
            let mut bytes = ByteBufferWriter::new();
            world.save_item_with_size(gun, &mut bytes).unwrap();
            let mut restored = World::new(&scripts, SandboxOptions::default(), 0.3, 19);
            let mut input = ByteBuffer::wrap(bytes.bytes());
            let loaded = restored.load_item(&mut input, 253).unwrap().unwrap();
            assert_eq!(input.remaining(), 0);
            assert_eq!(
                state(&restored, loaded).unwrap(),
                state(&world, gun).unwrap()
            );
            assert_eq!(restored.items[loaded].current_ammo_count, 2);
            assert!(fire_round(&mut world, root, gun).unwrap());
            let mag = eject_magazine(&mut world, root, gun).unwrap();
            assert_eq!(world.items[mag].full_type, mag_type);
            assert_eq!(world.items[mag].current_ammo_count, 1);
            let mut bytes = ByteBufferWriter::new();
            world.save_item_with_size(mag, &mut bytes).unwrap();
            let loaded = restored
                .load_item(&mut ByteBuffer::wrap(bytes.bytes()), 253)
                .unwrap()
                .unwrap();
            assert_eq!(restored.items[loaded].current_ammo_count, 1);
            let loose = unload_magazine_round(&mut world, root, mag).unwrap();
            assert_eq!(world.items[loose].full_type, ammo_type);
            assert!(fire_round(&mut world, root, gun).unwrap());
            assert!(!fire_round(&mut world, root, gun).unwrap());
            // Original CombatManager performs the condition roll only for a hit or the ranged-empty state.
            let condition = world.items[gun].condition;
            let mut expected = world.rand.clone();
            assert!(!firearm_condition_loss(&mut world, root, gun, false, false).unwrap());
            assert_eq!(world.rand.id(), expected.id());
            assert_eq!(world.rand.rand, expected.rand);
            let chance = script_int(
                world.scripts.item(world.items[gun].script),
                "conditionLowerChance",
            );
            let reduced = expected.next_bool(chance);
            assert_eq!(
                firearm_condition_loss(&mut world, root, gun, true, false).unwrap(),
                reduced
            );
            assert_eq!(world.items[gun].condition, condition - i32::from(reduced));
            assert_eq!(world.rand.id(), expected.id());
            assert_eq!(world.rand.rand, expected.rand);
            // Corrupt capacity is rejected before serializing any item bytes.
            world.items[mag].current_ammo_count = capacity + 1;
            assert!(world
                .save_item_with_size(mag, &mut ByteBufferWriter::new())
                .is_err());
        }
        // Exercise the actual zero-condition transition using the original
        // condition denominator and a seed with a successful next roll.
        let gun = world.add_item_type(root, "Base.Pistol").unwrap().unwrap();
        world.items[gun].set_condition_no_sound(1);
        let chance = script_int(
            world.scripts.item(world.items[gun].script),
            "conditionLowerChance",
        );
        let seed = (0..10000)
            .find(|&seed| {
                let mut rng = crate::zombie::core::random::rand_abstract::RandAbstract::new(
                    crate::java::Random::new(seed),
                );
                rng.next_bool(chance)
            })
            .unwrap();
        world.rand = crate::zombie::core::random::rand_abstract::RandAbstract::new(
            crate::java::Random::new(seed),
        );
        assert!(firearm_condition_loss(&mut world, root, gun, true, false).unwrap());
        assert_eq!(world.items[gun].condition, 0);
        assert!(world.items[gun].broken);
        assert_eq!(world.items[gun].container, Some(root));
        assert!(!fire_round(&mut world, root, gun).unwrap());
    }

    #[test]
    #[ignore = "requires installed Project Zomboid 42.21 scripts"]
    fn actual_pistol_rounds_and_magazine_conservation() {
        let path = std::path::PathBuf::from(std::env::var_os("PZ_ROOT").expect("PZ_ROOT"));
        let manager = ScriptManager::load(&path).unwrap();
        let scripts = Scripts::new(&manager);
        let mut world = World::new(&scripts, SandboxOptions::default(), 0.3, 17);
        let root = world.new_container("inventory", 20);
        let gun = world.add_item_type(root, "Base.Pistol").unwrap().unwrap();
        let mag = world.add_item_type(root, "Base.9mmClip").unwrap().unwrap();
        assert!(!fire_round(&mut world, root, gun).unwrap());
        for _ in 0..3 {
            let bullet = world
                .add_item_type(root, "Base.Bullets9mm")
                .unwrap()
                .unwrap();
            load_magazine_round(&mut world, root, mag, bullet).unwrap();
            assert_eq!(world.items[bullet].container, None);
        }
        insert_magazine(&mut world, root, gun, mag).unwrap();
        assert_eq!(world.items[mag].container, None);
        assert!(!state(&world, gun).unwrap().round_chambered);
        rack(&mut world, root, gun).unwrap();
        assert_eq!(world.items[gun].current_ammo_count, 2);
        assert!((world.contents_weight(gun) - 0.26).abs() < 1e-6);
        // The native frame must preserve the detachable magazine and separate
        // chamber bit, independently from the base currentAmmoCount field.
        let mut bytes = crate::java_nio::ByteBufferWriter::new();
        world.save_item_with_size(gun, &mut bytes).unwrap();
        let mut restored = World::new(&scripts, SandboxOptions::default(), 0.3, 19);
        let loaded = restored
            .load_item(&mut crate::java_nio::ByteBuffer::wrap(bytes.bytes()), 253)
            .unwrap()
            .unwrap();
        assert_eq!(
            state(&restored, loaded).unwrap(),
            state(&world, gun).unwrap()
        );
        assert_eq!(restored.items[loaded].current_ammo_count, 2);
        assert!(fire_round(&mut world, root, gun).unwrap());
        let mag = eject_magazine(&mut world, root, gun).unwrap();
        assert_eq!(world.items[mag].current_ammo_count, 1);
        let loose = unload_magazine_round(&mut world, root, mag).unwrap();
        assert_eq!(world.items[mag].current_ammo_count, 0);
        load_magazine_round(&mut world, root, mag, loose).unwrap();
        assert!(state(&world, gun).unwrap().round_chambered);
        assert!(fire_round(&mut world, root, gun).unwrap());
        assert!(!fire_round(&mut world, root, gun).unwrap());
        insert_magazine(&mut world, root, gun, mag).unwrap();
        rack(&mut world, root, gun).unwrap();
        rack(&mut world, root, gun).unwrap();
        assert!(!state(&world, gun).unwrap().round_chambered);
        assert_eq!(
            world.containers[root]
                .items
                .iter()
                .filter(|&&id| world.items[id].full_type == "Base.Bullets9mm")
                .count(),
            1
        );
    }
}

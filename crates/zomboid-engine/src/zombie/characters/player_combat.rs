//! Bounded local, standing, unarmed shove. The caller supplies current world
//! visibility and target facts, animation samples and RNG-visible inputs.
//! Prone/stomp, grapple, held weapons, vehicles, PvP, armor effects, scripted
//! hooks and full CombatManager RNG/event ordering are not implemented here.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShoveOwner {
    pub position: [f32; 3],
    pub forward: [f32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShoveTarget {
    pub id: usize,
    pub position: [f32; 3],
    /// World-space head sample (midpoint of Head and HeadNub, or original
    /// head-axis sample). None means the bounded center-only approximation.
    pub head: Option<[f32; 3]>,
    pub pelvis: Option<[f32; 3]>,
    /// Original prone dress-front bone (or axis fallback).
    pub prone_end: Option<[f32; 3]>,
    pub standing: bool,
    pub shootable: bool,
    pub dead: bool,
    pub fake_dead: bool,
    pub grapple_only: bool,
    pub lunging_at_owner: bool,
    pub resident: bool,
    /// LosUtil.Blocked/ClearThroughClosedDoor, windowBlockedTo or transparent wall.
    pub blocked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShoveWeapon {
    pub max_range: f32,
    pub min_angle: f32,
    pub max_angle: f32,
    pub push_back_mod: f32,
    pub hit_angle_mod: f32,
}

impl ShoveWeapon {
    /// Installed generated/items/weapon.txt Base.BareHands and Item/HandWeapon defaults.
    pub const BARE_HANDS: Self = Self {
        max_range: 1.1,
        min_angle: 0.5,
        max_angle: 1.0,
        push_back_mod: 0.5,
        hit_angle_mod: 0.0,
    };

    /// zombie.scripting.objects.Item.InstanceItem: read the actual loaded
    /// BareHands definition. MaxAngle remains the HandWeapon constructor's
    /// default; HitAngleMod is converted from script degrees to radians.
    pub fn from_bare_hands_item(
        item: &crate::zombie::scripting::item::Item,
    ) -> Result<Self, String> {
        use crate::zombie::scripting::item::Value;
        if item.module != "Base" || item.name != "BareHands" || !item.enabled {
            return Err("standing shove requires enabled Base.BareHands".into());
        }
        for field in ["ranged", "rangeFalloff", "twoHandWeapon"] {
            if !matches!(item.get(field), Some(Value::Bool(false))) {
                return Err(format!("unsupported Base.BareHands {field}"));
            }
        }
        let weapon = Self {
            max_range: bare_hands_float(item, "maxRange")?,
            min_angle: bare_hands_float(item, "minAngle")?,
            max_angle: 1.0,
            push_back_mod: bare_hands_float(item, "pushBackMod")?,
            hit_angle_mod: (f64::from(bare_hands_float(item, "hitAngleMod")?).to_radians()) as f32,
        };
        if weapon.max_range <= 0.0
            || !(-1.0..=1.0).contains(&weapon.min_angle)
            || weapon.push_back_mod < 0.0
        {
            return Err("invalid Base.BareHands range, angle or pushback".into());
        }
        Ok(weapon)
    }

    /// zombie.CombatManager.attackCollisionCheck passes both float values to Rand.Next(float,float).
    pub fn bare_hands_damage_bounds(
        item: &crate::zombie::scripting::item::Item,
    ) -> Result<(f32, f32), String> {
        Self::from_bare_hands_item(item)?;
        let min = bare_hands_float(item, "minDamage")?;
        let max = bare_hands_float(item, "maxDamage")?;
        if min < 0.0 || max < min {
            return Err("invalid Base.BareHands damage bounds".into());
        }
        Ok((min, max))
    }
}

fn bare_hands_float(
    item: &crate::zombie::scripting::item::Item,
    field: &str,
) -> Result<f32, String> {
    match item.get(field) {
        Some(crate::zombie::scripting::item::Value::F32(v)) if v.is_finite() => Ok(*v),
        _ => Err(format!("invalid Base.BareHands {field}")),
    }
}

impl Default for ShoveWeapon {
    fn default() -> Self {
        Self::BARE_HANDS
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShoveHit {
    pub id: usize,
    pub dot: f32,
    pub dist_sq: f32,
    pub point: [f32; 3],
}

fn length_sq(v: [f32; 2]) -> f32 {
    v[0] * v[0] + v[1] * v[1]
}
fn delta(a: [f32; 3], b: [f32; 3]) -> [f32; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

// IsoUtils.DistanceToSquared uses Math.pow on float differences, with the
// double sum rounded only once. Vector2.lengthSq is separately float-only.
fn iso_dist_sq(v: [f32; 2], dz: f32) -> f32 {
    let (x, y, z) = (v[0] as f64, v[1] as f64, dz as f64);
    (x * x + y * y + z * z) as f32
}

/// zombie.iso.Vector2.normalize: preserves vectors already within the unit tolerance.
fn normalize(v: [f32; 2]) -> [f32; 2] {
    let len_sq = length_sq(v);
    if (len_sq - 1.0).abs() < 1e-5 {
        v
    } else if len_sq == 0.0 {
        [0.0; 2]
    } else {
        let len = len_sq.sqrt();
        [v[0] / len, v[1] / len]
    }
}

/// zombie.CombatManager.getNearestTargetPosAndDot: the best dot and closest
/// point are independent reductions. Strict distance comparisons preserve
/// the original head, pelvis, center tie order.
pub fn nearest_shove_point(owner: ShoveOwner, target: &ShoveTarget) -> ShoveHit {
    let forward = normalize(owner.forward);
    let dz = owner.position[2].floor() * 3.0 - target.position[2].floor() * 3.0;
    let mut point = target.position;
    let mut best_dist = f32::MAX;
    let mut best_dot = f32::NEG_INFINITY;
    let third = if target.standing || target.head.is_none() || target.prone_end.is_none() {
        Some(target.position)
    } else {
        target.prone_end
    };
    for candidate in [target.head, target.pelvis, third].into_iter().flatten() {
        let offset = delta(candidate, owner.position);
        let unit = normalize(offset);
        let dot = (unit[0] * forward[0] + unit[1] * forward[1]).clamp(-1.0, 1.0);
        best_dot = best_dot.max(dot);
        let dist = iso_dist_sq(offset, dz);
        if dist < best_dist {
            best_dist = dist;
            point = candidate;
        }
    }
    // calcHitListShove uses the selected point's z for the final sort key.
    let sort_dz = owner.position[2].floor() * 3.0 - point[2].floor() * 3.0;
    ShoveHit {
        id: target.id,
        dot: best_dot,
        dist_sq: iso_dist_sq(delta(point, owner.position), sort_dz),
        point,
    }
}

/// zombie.CombatManager.calcHitListShove / calculateHitInfoList and
/// IsoGameCharacter.isMeleeAttackRange: single bare-hand standing target.
/// Caller provides objects in cell iteration order, excluding the owner.
pub fn select_shove_target(
    owner: ShoveOwner,
    weapon: ShoveWeapon,
    targets: &[ShoveTarget],
) -> Option<ShoveHit> {
    if !owner
        .position
        .into_iter()
        .chain(owner.forward)
        .all(f32::is_finite)
    {
        return None;
    }
    let mut best: Option<ShoveHit> = None;
    for target in targets {
        if !target.resident
            || target.blocked
            || !target.standing
            || !target.shootable
            || target.dead
            || target.fake_dead
            || target.grapple_only
            || !target
                .position
                .into_iter()
                .chain(target.head.into_iter().flatten())
                .chain(target.pelvis.into_iter().flatten())
                .all(f32::is_finite)
        {
            continue;
        }
        if iso_dist_sq(delta(target.position, owner.position), 0.0) > 9.0
            || (target.position[2] - owner.position[2]).abs() >= 0.5
        {
            continue;
        }
        let hit = nearest_shove_point(owner, target);
        if hit.dot < weapon.min_angle || hit.dot > weapon.max_angle {
            continue;
        }
        let dist = iso_dist_sq(delta(hit.point, owner.position), 0.0);
        let mut range = weapon.max_range;
        if dist < 4.0 && target.lunging_at_owner {
            range += 0.2;
        }
        if dist >= range * range {
            continue;
        }
        // MeleeTargetComparator for two standing targets compares distance only.
        if best.is_none_or(|old| hit.dist_sq < old.dist_sq) {
            best = Some(hit);
        }
    }
    best
}

/// zombie.characters.IsoGameCharacter.getShovingMod/getHittingMod: table, not a lerp.
pub fn strength_modifier(level: i32) -> f32 {
    match level {
        1 => 0.8,
        2 => 0.85,
        3 => 0.9,
        4 => 0.95,
        5 => 1.0,
        6 => 1.05,
        7 => 1.1,
        8 => 1.15,
        9 => 1.2,
        10 => 1.25,
        _ => 0.75,
    }
}

/// zombie.characters.IsoPlayer.calculateCritChance and CombatManager attack
/// setup: unarmed shove against a standing zombie, default combat config.
/// `from_behind` is the original isBehind result; `target_has_target` is
/// whether the zombie already has a target at attack initiation.
pub fn shove_critical_chance(
    strength: i32,
    endurance_level: i32,
    heavy_load_level: i32,
    panic_level: i32,
    from_behind: bool,
    target_has_target: bool,
) -> f32 {
    let mut chance = 35.0f32;
    chance -= (endurance_level * 5) as f32;
    chance -= (heavy_load_level * 5) as f32;
    chance -= panic_level as f32 * 1.3;
    chance += (strength * 2) as f32;
    // calculateCritChance returns int before CombatManager adds its bonus.
    let mut chance = chance as i32 as f32;
    if from_behind {
        chance += if target_has_target { 5.0 } else { 30.0 };
    }
    chance
}

/// zombie.inventory.types.HandWeapon.getStaggerBackTimeMod and
/// zombie.ai.states.StaggerBackState.getMaxStaggerTime: bare hands vs zombie.
pub fn shove_stagger_time(hit_force: f32, strength: i32) -> f32 {
    let stagger_mod = 0.5 * strength_modifier(strength);
    (35.0 * hit_force * stagger_mod).clamp(20.0, 30.0)
}

/// zombie.CombatManager.attackCollisionCheck: melee center distance / max range,
/// doubled; very close targets use 1.0. BareHands has RangeFalloff=false.
pub fn shove_range_delta(owner: ShoveOwner, weapon: ShoveWeapon, target: &ShoveTarget) -> f32 {
    let mut range = length_sq(delta(target.position, owner.position)).sqrt() / weapon.max_range;
    range *= 2.0;
    if range < 0.3 {
        range = 1.0;
    }
    range
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShoveDamageInput {
    /// Original Rand.Next(0.2F,0.4F) draw for bare hands.
    pub rolled_damage: f32,
    pub strength: i32,
    pub arms_pain: f32,
    pub trait_damage_modifier: f32,
    pub panic_level: i32,
    pub stress_level: i32,
    pub endurance_level: i32,
    pub tired_level: i32,
    /// Already calculated total defense for the rolled hit body part.
    pub total_defense: f32,
}

/// zombie.CombatManager.attackCollisionCheck / applyTotalDefense: single ordinary
/// standing BareHands hit, no head/leg floor modifiers. Draw ordering lives
/// with caller; this pure function does not fabricate an RNG stream.
pub fn shove_damage_split(input: ShoveDamageInput) -> f32 {
    let mut damage = input.rolled_damage * strength_modifier(input.strength);
    if input.arms_pain > 10.0 {
        damage /= (input.arms_pain / 10.0).clamp(1.0, 30.0);
    }
    damage *= input.trait_damage_modifier;
    let mut split = damage / 0.5;
    if input.panic_level > 1 {
        split -= input.panic_level as f32 * 0.1;
    }
    if input.stress_level > 1 {
        split -= input.stress_level as f32 * 0.1;
    }
    if split < 0.0 {
        split = 0.1;
    }
    fn fatigue(level: i32) -> f32 {
        match level {
            1 => 0.5,
            2 => 0.2,
            3 => 0.1,
            4 => 0.05,
            _ => 1.0,
        }
    }
    split *= fatigue(input.endurance_level);
    split *= fatigue(input.tired_level);
    split * (1.0 - input.total_defense / 100.0).abs()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShoveForceInput {
    pub damage_split: f32,
    pub range_delta: f32,
    pub strength: i32,
    pub endurance: f32,
    pub strong: bool,
    pub weak: bool,
    pub critical: bool,
    pub always_knocked_down: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShoveOutcome {
    pub hit_direction: [f32; 2],
    pub hit_force: f32,
    pub knocked_down: bool,
    pub ignore_damage: bool,
}

/// zombie.characters.IsoGameCharacter.Hit / calculateHitDirection /
/// processHitDamage and IsoZombie.hitConsequences: standing player shove
/// sets ignore damage, scales modDelta by 1.5, and does not remove health.
/// Normal local zombie only, no remote, hook or avoidDamage branch.
pub fn resolve_shove(
    owner: ShoveOwner,
    weapon: ShoveWeapon,
    target: &ShoveTarget,
    input: ShoveForceInput,
) -> ShoveOutcome {
    let unit = normalize(delta(target.position, owner.position));
    let x = unit[0] * weapon.push_back_mod;
    let y = unit[1] * weapon.push_back_mod;
    let (sin, cos) = (weapon.hit_angle_mod as f64).sin_cos();
    let hit_direction = [
        (x as f64 * cos - y as f64 * sin) as f32,
        (x as f64 * sin + y as f64 * cos) as f32,
    ];
    let damage = input.damage_split * (input.range_delta * 1.5);
    let mut hit_force = (damage / 2.7) * strength_modifier(input.strength);
    if hit_force > 1.0 {
        hit_force = 1.0;
    }
    if input.strong {
        hit_force *= 1.4;
    }
    if input.weak {
        hit_force *= 0.6;
    }
    // ConnectSwing sets knockbackAttackMod=1 in ordinary shove.
    let mut del = input.endurance;
    if del < 0.5 {
        del *= 1.3;
        if del < 0.4 {
            del = 0.4;
        }
        hit_force *= del;
    }
    ShoveOutcome {
        hit_direction,
        hit_force,
        knocked_down: input.critical || input.always_knocked_down,
        ignore_damage: true,
    }
}

/// Scoped ordinary blunt-weapon swing data, read from the actual equipped
/// HandWeapon script. No firearm, spear, knife, charge or floor-attack fallback.
#[derive(Clone, Debug)]
pub struct MeleeWeapon {
    /// SwingAnim Spear: WeaponType.SPEAR in both hands
    pub spear: bool,
    pub hit: super::iso_zombie_hit::HitWeapon,
    pub target: ShoveWeapon,
    pub min_range: f32,
    pub weapon_length: f32,
    pub damage: (f32, f32),
    pub base_speed: f32,
    pub critical_chance: f32,
    pub endurance_mod: f32,
    pub uses_endurance: bool,
    pub range_falloff: bool,
    pub always_knockdown: bool,
    pub max_hits: i32,
}

impl MeleeWeapon {
    /// Item.InstanceItem and HandWeapon getters.
    pub fn from_item(item: &crate::zombie::scripting::item::Item) -> Result<Self, String> {
        use crate::zombie::scripting::item::Value;
        if !item.enabled {
            return Err("unsupported live melee weapon".into());
        }
        let f = |name: &str| match item.get(name) {
            Some(Value::F32(v)) if v.is_finite() => Ok(*v),
            _ => Err(format!("invalid melee script float {name}")),
        };
        let b = |name: &str| match item.get(name) {
            Some(Value::Bool(v)) => Ok(*v),
            _ => Err(format!("invalid melee script bool {name}")),
        };
        let hit = super::iso_zombie_hit::HitWeapon::from_item(item)?;
        // NOT PORTED: a weapon without categories (GridlePan, Morningstar_Scrap_Short), whose hit has no place
        if !hit.melee {
            return Err("unsupported melee attack category".into());
        }
        let result = Self {
            spear: matches!(item.get("swingAnim"), Some(Value::Str(Some(s))) if s.eq_ignore_ascii_case("Spear")),
            target: ShoveWeapon {
                max_range: f("maxRange")?,
                min_angle: f("minAngle")?,
                max_angle: 1.0,
                push_back_mod: hit.push_back_mod,
                hit_angle_mod: hit.hit_angle_mod,
            },
            min_range: f("minRange")?,
            weapon_length: f("weaponLength")?,
            damage: (f("minDamage")?, f("maxDamage")?),
            base_speed: f("baseSpeed")?,
            critical_chance: f("criticalChance")?,
            endurance_mod: f("enduranceMod")?,
            uses_endurance: b("useEndurance")?,
            range_falloff: b("rangeFalloff")?,
            always_knockdown: b("alwaysKnockdown")?,
            max_hits: match item.get("maxHitCount") {
                Some(Value::I32(n)) => *n,
                _ => return Err("missing maxHitCount".into()),
            },
            hit,
        };
        if result.damage.0 < 0.0
            || result.damage.1 < result.damage.0
            || result.target.max_range <= 0.0
            || result.min_range < 0.0
            || result.weapon_length < 0.0
            || result.base_speed <= 0.0
            || result.max_hits <= 0
        {
            return Err("invalid melee weapon dimensions".into());
        }
        Ok(result)
    }

    /// HandWeapon.getRangeMod, by the level of the weapon's `skill_perk`.
    pub fn target_range(&self, blunt_level: i32) -> ShoveWeapon {
        let mut target = self.target;
        if self.trains_its_reach() && blunt_level >= 7 {
            target.max_range *= 1.2;
        }
        target
    }

    /// The categories getRangeMod, getDamageMod and getFatigueMod know
    fn trains_its_reach(&self) -> bool {
        ["blunt", "axe", "spear"]
            .iter()
            .any(|c| self.hit.is_of_category(c))
    }

    /// IsoGameCharacter.getWeaponLevel: the axe's level is the skill's, every other category adds its skill to -1.
    pub fn weapon_level(&self, perk_level: impl Fn(&str) -> i32) -> i32 {
        let mut level = -1;
        if self.hit.is_of_category("axe") {
            level = perk_level("Axe");
        }
        for (category, perk) in [
            ("spear", "Spear"),
            ("smallblade", "SmallBlade"),
            ("longblade", "LongBlade"),
            ("blunt", "Blunt"),
            ("smallblunt", "SmallBlunt"),
        ] {
            if self.hit.is_of_category(category) {
                level += perk_level(perk);
            }
        }
        level.clamp(0, 10)
    }

    /// The weapon as the session's item has it now.
    pub fn follow(&mut self, held: &crate::zombie::inventory::types::hand_weapon::HandWeaponSave) {
        self.target.max_range = held.max_range;
        self.damage = (held.min_damage, held.max_damage);
    }

    pub fn skill_perk(&self) -> &'static str {
        for (category, perk) in [
            ("smallblunt", "SmallBlunt"),
            ("axe", "Axe"),
            ("longblade", "LongBlade"),
            ("smallblade", "SmallBlade"),
            ("spear", "Spear"),
        ] {
            if self.hit.is_of_category(category) {
                return perk;
            }
        }
        "Blunt"
    }

    /// CombatManager.calculateHitInfoList, ordinary standing targets only.
    /// No transparent-wall penetration or unverified floor bone sample.
    pub fn select(
        &self,
        owner: ShoveOwner,
        targets: &[ShoveTarget],
        blunt: i32,
        multihit: bool,
    ) -> Vec<ShoveHit> {
        let range = self.target_range(blunt);
        let mut selected = Vec::new();
        for target in targets {
            if let Some(hit) = select_shove_target(owner, range, std::slice::from_ref(target)) {
                selected.push(hit);
            }
        }
        selected.sort_by(|a, b| a.dist_sq.total_cmp(&b.dist_sq));
        selected.truncate(if multihit { self.max_hits as usize } else { 1 });
        selected
    }

    /// Original automatic prone target range/cone. A standing target has
    /// priority in the desktop bridge, as in calculateAttackVars.
    pub fn select_prone(
        &self,
        owner: ShoveOwner,
        targets: &[ShoveTarget],
        skill: i32,
    ) -> Option<ShoveHit> {
        let range = self.target_range(skill);
        targets
            .iter()
            .filter(|t| {
                !t.standing
                    && t.resident
                    && !t.blocked
                    && t.shootable
                    && !t.dead
                    && !t.fake_dead
                    && !t.grapple_only
                    && (t.position[2] - owner.position[2]).abs() < 0.5
                    && iso_dist_sq(delta(t.position, owner.position), 0.0) <= 9.0
            })
            .map(|t| nearest_shove_point(owner, t))
            .filter(|h| {
                h.dist_sq < range.max_range * range.max_range
                    && h.dot >= range.min_angle / 1.5
                    && h.dot <= range.max_angle
            })
            .min_by(|a, b| a.dist_sq.total_cmp(&b.dist_sq))
    }

    /// zombie.CombatManager.calculateAttackVars: a standing target inside
    /// MinRange converts the swing into a shove. The separate knife jaw-stab
    /// branch is outside the ordinary standing swing implementation.
    pub fn needs_close_shove(
        &self,
        owner: ShoveOwner,
        targets: &[ShoveTarget],
        skill: i32,
    ) -> bool {
        self.select(owner, targets, skill, false)
            .first()
            .is_some_and(|h| h.dist_sq < self.min_range * self.min_range)
    }

    /// IsoPlayer.calculateCritChance; ordinary local melee zombie target.
    pub fn critical(&self, facts: MeleeCritFacts) -> f32 {
        if self.always_knockdown {
            return 100.0;
        }
        let mut chance = self.critical_chance;
        if self.hit.two_hand_weapon && !facts.both_hands {
            chance -= chance / 3.0;
        }
        if facts.charge_time < 2.0 {
            chance -= chance / 5.0;
        }
        chance += facts.skill as f32 * 3.0;
        chance -= (facts.endurance * 5) as f32;
        chance -= (facts.heavy_load * 5) as f32;
        chance -= facts.panic as f32 * 1.3;
        if facts.toughness == 1 {
            chance -= 6.0;
        }
        if facts.toughness == 3 {
            chance += 6.0;
        }
        let mut chance = chance.clamp(10.0, 90.0) as i32 as f32;
        // Equipped ordinary weapon: ADDITIONAL_CRITICAL_HIT_CHANCE_DEFAULT.
        if facts.from_behind {
            chance += 5.0;
        }
        chance
    }

    /// CombatManager.ConnectSwing: first/second/... standing melee targets.
    /// The native target receives this split and range factor, not an invented
    /// health subtraction. No defense is assumed by this helper: caller supplies it.
    pub fn damage_split(
        &self,
        input: ShoveDamageInput,
        blunt_level: i32,
        both_hands: bool,
        hit_index: usize,
    ) -> f32 {
        let category_mod = if self.trains_its_reach() {
            if blunt_level >= 7 {
                1.2
            } else if blunt_level >= 3 {
                1.1
            } else {
                1.0
            }
        } else {
            1.0
        };
        let mut damage = input.rolled_damage * (category_mod * strength_modifier(input.strength));
        if self.hit.two_hand_weapon && !both_hands && self.damage.1 > self.damage.0 {
            damage -= self.damage.0;
        }
        if input.arms_pain > 10.0 {
            damage /= (input.arms_pain / 10.0).clamp(1.0, 30.0);
        }
        damage *= input.trait_damage_modifier;
        let mut split = damage / ((hit_index + 1) as f32 * 0.5);
        if input.panic_level > 1 {
            split -= input.panic_level as f32 * 0.1;
        }
        if input.stress_level > 1 {
            split -= input.stress_level as f32 * 0.1;
        }
        if split < 0.0 {
            split = 0.1;
        }
        let fatigue = |level| match level {
            1 => 0.5,
            2 => 0.2,
            3 => 0.1,
            4 => 0.05,
            _ => 1.0,
        };
        split *= fatigue(input.endurance_level);
        split *= fatigue(input.tired_level);
        split * (1.0 - input.total_defense / 100.0).abs()
    }
    /// CombatManager.ConnectSwing uses getMaxRange(owner), without getRangeMod.
    pub fn range_delta(&self, owner: ShoveOwner, target: &ShoveTarget, _blunt: i32) -> f32 {
        if self.range_falloff {
            2.0
        } else {
            shove_range_delta(owner, self.target, target)
        }
    }
    /// CombatManager.processWeaponEndurance, and the base of applyMeleeEnduranceLoss.
    /// The latter uses actual weight rather than getEffectiveWeight.
    pub fn endurance_cost(
        &self,
        weight: f32,
        fitness: i32,
        blunt: i32,
        both_hands: bool,
        effective: bool,
    ) -> f32 {
        if !self.uses_endurance {
            return 0.0;
        }
        let weight = if effective { weight.max(1.0) } else { weight };
        let fatigue = [
            1.0, 0.95, 0.92, 0.89, 0.87, 0.85, 0.83, 0.81, 0.79, 0.77, 0.75,
        ]
        .get(fitness as usize)
        .copied()
        .unwrap_or(1.0);
        let weapon_fatigue = if self.trains_its_reach() && blunt >= 8 {
            0.8
        } else {
            1.0
        };
        let penalty = if self.hit.two_hand_weapon && !both_hands {
            weight / 1.5 / 10.0
        } else {
            0.0
        };
        (weight * 0.18 * weapon_fatigue * fatigue * self.endurance_mod * 0.3 + penalty) * 0.04
    }
}

/// BloodClothingType.coveredParts, using BloodBodyPartType ordinals.
/// Coverage is a set for defense: the original breaks after the first
/// matching entry per garment, even if authored BloodLocation overlaps.
pub fn blood_clothing_covers(name: &str, part: usize) -> Result<bool, String> {
    let parts: &[usize] = match name {
        "Apron" => &[6, 7, 11, 12],
        "ShirtNoSleeves" | "JumperNoSleeves" => &[6, 7, 17],
        "Shirt" => &[6, 7, 17, 4, 5],
        "ShirtLongSleeves" | "Jumper" => &[6, 7, 17, 4, 5, 2, 3],
        "Jacket" => &[6, 7, 17, 4, 5, 2, 3, 9],
        "LongJacket" => &[6, 7, 17, 4, 5, 2, 3, 9, 10, 11, 12],
        "ShortsShort" => &[10, 11, 12],
        "Trousers" => &[10, 11, 12, 13, 14],
        "Shoes" => &[15, 16],
        "FullHelmet" | "Head" => &[8],
        "Bag" => &[17],
        "Hands" => &[0, 1],
        "Neck" => &[9],
        "Groin" => &[10],
        "UpperBody" => &[6],
        "LowerBody" => &[7],
        "LowerLegs" => &[13, 14],
        "UpperLegs" => &[11, 12],
        "LowerArms" => &[2, 3],
        "UpperArms" => &[4, 5],
        "Hand_L" => &[0],
        "Hand_R" => &[1],
        "ForeArm_L" => &[2],
        "ForeArm_R" => &[3],
        "UpperArm_L" => &[4],
        "UpperArm_R" => &[5],
        "UpperLeg_L" => &[11],
        "UpperLeg_R" => &[12],
        "LowerLeg_L" => &[13],
        "LowerLeg_R" => &[14],
        "Foot_L" => &[15],
        "Foot_R" => &[16],
        _ => return Err(format!("unknown BloodClothingType {name}")),
    };
    Ok(parts.contains(&part))
}

pub fn script_covers_body_part(
    script: &crate::zombie::scripting::item::Item,
    part: usize,
) -> Result<bool, String> {
    use crate::zombie::inventory::item_picker_roll::script_complex;
    let Some(loc) = script_complex(script, "bloodlocation") else {
        return Ok(false);
    };
    for name in loc.split(';').map(str::trim).filter(|n| !n.is_empty()) {
        if blood_clothing_covers(name, part)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// IsoGameCharacter.getBodyPartClothingDefense / Clothing.getDefForPart for
/// the native zombie's original outfit visuals (no inventory-backed patch).
/// The original creates a fresh Clothing instance when ItemVisual has no
/// item. This projects that instance's script defense without fabricating
/// inventory objects. Its factory RNG and later armor damage are separate.
pub fn outfit_clothing_defense<'a>(
    garments: impl IntoIterator<
        Item = (
            &'a crate::zombie::scripting::item::Item,
            &'a crate::zombie::core::skinnedmodel::visual::item_visual::ItemVisual,
        ),
    >,
    part: usize,
    ranged: bool,
    armor_factor: f32,
    max_defense: i32,
) -> Result<f32, String> {
    use crate::zombie::inventory::{
        inventory_item::ItemType,
        item_picker_roll::{script_complex, script_float, script_int, script_item_type},
    };
    if part >= 18 {
        return Err("invalid blood body part".into());
    }
    let (mut scratch, mut bite) = (0.0f32, 0.0f32);
    for (script, visual) in garments {
        if !matches!(
            script_item_type(script)?,
            ItemType::Clothing | ItemType::AlarmClockClothing
        ) || script_int(script, "conditionMax") <= 0
            || !script_covers_body_part(script, part)?
            || visual.holes.as_ref().is_some_and(|h| h[part] != 0)
        {
            continue;
        }
        // A visual-only zombie item does not have the original ClothingPatch map.
        let defense = |key: &str| -> Result<f32, String> {
            match script_complex(script, key) {
                Some(value) => value
                    .trim()
                    .parse::<f32>()
                    .map(|v| v.min(100.0))
                    .map_err(|_| format!("invalid {key} for {}", script.full_name())),
                None => Ok(0.0),
            }
        };
        let neck = if part == 9 {
            script_float(script, "neckProtectionModifier").min(1.0)
        } else {
            1.0
        };
        scratch += defense(if ranged {
            "bulletdefense"
        } else {
            "scratchdefense"
        })? * neck;
        bite += defense(if ranged {
            "bulletdefense"
        } else {
            "bitedefense"
        })? * neck;
    }
    Ok(
        ((scratch.min(100.0) * 0.5 + bite.min(100.0)) * armor_factor)
            .min(max_defense.min(100) as f32),
    )
}

/// Space selects a prone target within the original automatic stomp distance.
pub fn select_stomp_target(
    owner: ShoveOwner,
    weapon: ShoveWeapon,
    targets: &[ShoveTarget],
) -> Option<ShoveHit> {
    if select_shove_target(owner, weapon, targets).is_some() {
        return None;
    }
    targets
        .iter()
        .filter(|t| {
            !t.standing
                && t.resident
                && !t.blocked
                && t.shootable
                && !t.dead
                && !t.fake_dead
                && !t.grapple_only
                && (t.position[2] - owner.position[2]).abs() < 0.5
        })
        .map(|t| nearest_shove_point(owner, t))
        .filter(|h| {
            h.dist_sq < 0.6 * 0.6 && h.dot >= weapon.min_angle / 1.5 && h.dot <= weapon.max_angle
        })
        .min_by(|a, b| a.dist_sq.total_cmp(&b.dist_sq))
}

/// CombatManager.DoSwingCollisionBoneCheck: ten samples over the original
/// 0.3-tile stomp ray, tested against the actual target's world-space bones.
pub fn stomp_bone_hit(owner: ShoveOwner, bones: [[f32; 2]; 6]) -> Option<usize> {
    floor_weapon_bone_hit(owner, bones, 0.3)
}
/// CombatManager.DoSwingCollisionBoneCheck uses weaponLength + 0.5 for
/// armed attacks and 0.3 for the distinct stomp path.
pub fn floor_weapon_bone_hit(owner: ShoveOwner, bones: [[f32; 2]; 6], reach: f32) -> Option<usize> {
    let dir = normalize(owner.forward);
    bones
        .iter()
        .enumerate()
        .find(|(i, p)| {
            let threshold = [0.28f32, 0.28, 0.13, 0.13, 0.23, 0.23][*i];
            (1..=10).any(|step| {
                let d = reach * step as f32 / 10.0;
                length_sq([
                    p[0] - owner.position[0] - dir[0] * d,
                    p[1] - owner.position[1] - dir[1] * d,
                ]) < threshold * threshold
            })
        })
        .map(|(i, _)| i)
}
pub fn stomp_damage(
    roll: f32,
    strength: i32,
    shoe_power: f32,
    endurance: i32,
    tired: i32,
    bone: usize,
) -> f32 {
    // The original floor shove overrides the earlier panic/stress-adjusted split.
    let d = (roll + strength as f32 * 0.2) * shoe_power;
    let fatigue = |level| match level {
        1 => 0.5,
        2 => 0.2,
        3 => 0.1,
        4 => 0.05,
        _ => 1.0,
    };
    d * fatigue(endurance)
        * fatigue(tired)
        * match bone {
            0 => 3.0,
            1 => 1.0,
            _ => 0.05,
        }
}

#[derive(Clone, Copy, Debug)]
pub struct MeleeCritFacts {
    pub both_hands: bool,
    pub charge_time: f32,
    pub skill: i32,
    pub endurance: i32,
    pub heavy_load: i32,
    pub panic: i32,
    pub toughness: i32,
    pub from_behind: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    fn owner() -> ShoveOwner {
        ShoveOwner {
            position: [0.0; 3],
            forward: [1.0, 0.0],
        }
    }
    fn target(id: usize, x: f32, y: f32) -> ShoveTarget {
        ShoveTarget {
            id,
            position: [x, y, 0.0],
            head: None,
            pelvis: None,
            prone_end: None,
            standing: true,
            shootable: true,
            dead: false,
            fake_dead: false,
            grapple_only: false,
            lunging_at_owner: false,
            resident: true,
            blocked: false,
        }
    }
    #[test]
    fn standing_shove_cone_range_blockage_and_stable_ties() {
        let w = ShoveWeapon::BARE_HANDS;
        let mut blocked = target(1, 0.2, 0.0);
        blocked.blocked = true;
        let mut prone = target(2, 0.3, 0.0);
        prone.standing = false;
        let mut high = target(3, 0.4, 0.0);
        high.position[2] = 0.5;
        assert_eq!(
            select_shove_target(
                owner(),
                w,
                &[
                    blocked,
                    prone,
                    high,
                    target(4, -0.2, 0.0),
                    target(5, 1.1, 0.0)
                ]
            ),
            None
        );
        assert_eq!(
            select_shove_target(owner(), w, &[target(8, 0.7, 0.0), target(7, 0.7, 0.0)])
                .unwrap()
                .id,
            8
        );
        let mut lunge = target(9, 1.2, 0.0);
        lunge.lunging_at_owner = true;
        assert_eq!(select_shove_target(owner(), w, &[lunge]).unwrap().id, 9);
    }
    #[test]
    fn close_swing_routes_to_shove_only_for_admitted_standing_target() {
        // Ordinary Base.Hammer source fields: MinRange=.61, MaxRange=1.1,
        // MinAngle=.67. A nearby blocked/behind target must not force a shove.
        let mut item = crate::zombie::scripting::item::Item::new("Base", "Hammer");
        item.load("item Hammer { Categories = base:smallblunt, SwingAnim = Bat, BaseSpeed = 1.0, MinRange = 0.61, MaxRange = 1.1, MinAngle = 0.67, MinDamage = 0.5, MaxDamage = 1.0, MaxHitcount = 1, }").unwrap();
        let w = MeleeWeapon::from_item(&item).unwrap();
        assert!(w.needs_close_shove(owner(), &[target(0, 0.60, 0.0)], 0));
        assert!(!w.needs_close_shove(owner(), &[target(0, 0.61, 0.0)], 0));
        let mut blocked = target(1, 0.2, 0.0);
        blocked.blocked = true;
        let mut prone = target(2, 0.3, 0.0);
        prone.standing = false;
        assert!(!w.needs_close_shove(
            owner(),
            &[blocked, prone, target(3, -0.3, 0.0), target(4, 0.9, 0.0)],
            0
        ));
    }
    #[test]
    fn skilled_range_affects_admission_but_not_contact_range_delta() {
        let mut item = crate::zombie::scripting::item::Item::new("Base", "Crowbar");
        item.load("item Crowbar { Categories = base:blunt, SwingAnim = Bat, BaseSpeed = 1.0, MaxRange = 1.1, MinRange = 0.61, MinAngle = 0.67, MinDamage = 0.5, MaxDamage = 1.0, MaxHitcount = 1, RangeFalloff = false, }").unwrap();
        let w = MeleeWeapon::from_item(&item).unwrap();
        let t = target(0, 1.2, 0.0);
        assert!(w.select(owner(), &[t], 6, false).is_empty());
        assert_eq!(w.select(owner(), &[t], 7, false).len(), 1);
        assert!((w.range_delta(owner(), &t, 7) - 2.4 / 1.1).abs() < 1e-6);
    }
    #[test]
    fn original_clothing_coverage_defense_and_holes() {
        use crate::zombie::{
            core::skinnedmodel::visual::item_visual::ItemVisual, scripting::item::Item,
        };
        let mut jacket = Item::new("Base", "TestJacket");
        for (key, value) in [
            ("ItemType", "base:clothing"),
            ("BloodLocation", "Jacket;Neck"),
            ("ScratchDefense", "20"),
            ("BiteDefense", "10"),
            ("BulletDefense", "30"),
            ("NeckProtectionModifier", "0.5"),
            ("ConditionMax", "10"),
        ] {
            jacket.do_param(key, value).unwrap();
        }
        let mut visual = ItemVisual::default();
        assert_eq!(
            outfit_clothing_defense([(&jacket, &visual)], 6, false, 2.0, 85).unwrap(),
            40.0
        );
        assert_eq!(
            outfit_clothing_defense([(&jacket, &visual)], 9, false, 2.0, 85).unwrap(),
            20.0
        );
        assert_eq!(
            outfit_clothing_defense([(&jacket, &visual)], 6, true, 2.0, 85).unwrap(),
            85.0
        );
        assert_eq!(
            outfit_clothing_defense([(&jacket, &visual)], 15, false, 2.0, 85).unwrap(),
            0.0
        );
        let mut holes = [0; 18];
        holes[6] = -1;
        visual.holes = Some(holes);
        assert_eq!(
            outfit_clothing_defense([(&jacket, &visual)], 6, false, 2.0, 85).unwrap(),
            0.0
        );
    }

    #[test]
    fn stomp_admission_and_sampled_bones() {
        let w = ShoveWeapon::BARE_HANDS;
        let mut prone = target(1, 0.3, 0.0);
        prone.standing = false;
        assert_eq!(select_stomp_target(owner(), w, &[prone]).unwrap().id, 1);
        assert!(select_stomp_target(owner(), w, &[prone, target(2, 0.5, 0.0)]).is_none());
        prone.blocked = true;
        assert!(select_stomp_target(owner(), w, &[prone]).is_none());
        prone.blocked = false;
        prone.dead = true;
        assert!(select_stomp_target(owner(), w, &[prone]).is_none());
        let mut bones = [[2.0, 2.0]; 6];
        assert_eq!(stomp_bone_hit(owner(), bones), None);
        bones[3] = [0.3, 0.0];
        assert_eq!(stomp_bone_hit(owner(), bones), Some(3));
        bones[0] = [0.3, 0.0];
        assert_eq!(stomp_bone_hit(owner(), bones), Some(0));
        assert!((stomp_damage(0.8, 5, 0.5, 1, 2, 0) - 0.27).abs() < 1e-6);
    }
    #[test]
    fn nearest_sample_and_maximum_dot_are_independent() {
        let mut t = target(1, 0.9, 0.0);
        t.head = Some([0.2, 0.6, 0.0]);
        t.pelvis = Some([0.8, 0.1, 0.0]);
        let h = select_shove_target(owner(), ShoveWeapon::BARE_HANDS, &[t]).unwrap();
        assert_eq!(h.point, [0.2, 0.6, 0.0]);
        assert_eq!(h.dot, 1.0);
    }
    #[test]
    fn shove_force_caps_before_traits_and_uses_endurance_floor() {
        let mut f = ShoveForceInput {
            damage_split: 4.0,
            range_delta: 1.0,
            strength: 5,
            endurance: 1.0,
            strong: true,
            weak: false,
            critical: true,
            always_knocked_down: false,
        };
        let t = target(1, 0.8, 0.0);
        let h = resolve_shove(owner(), ShoveWeapon::BARE_HANDS, &t, f);
        assert_eq!(h.hit_direction, [0.5, 0.0]);
        assert_eq!(h.hit_force, 1.4);
        assert!(h.ignore_damage && h.knocked_down);
        f.endurance = 0.1;
        f.critical = false;
        let h = resolve_shove(owner(), ShoveWeapon::BARE_HANDS, &t, f);
        assert!((h.hit_force - 0.56).abs() < 1e-6);
        assert!(!h.knocked_down);
    }
    #[test]
    fn shove_crit_and_stagger_use_original_order_and_limits() {
        assert_eq!(shove_critical_chance(5, 0, 0, 0, false, false), 45.0);
        assert_eq!(shove_critical_chance(5, 1, 2, 3, true, false), 56.0);
        assert_eq!(shove_critical_chance(5, 1, 2, 3, true, true), 31.0);
        assert_eq!(shove_stagger_time(0.1, 5), 20.0);
        assert_eq!(shove_stagger_time(2.0, 10), 30.0);
        assert_eq!(shove_stagger_time(1.4, 5), 24.5);
    }
    #[test]
    fn bare_hands_definition_reads_script_fields_and_rejects_other_modes() {
        let mut item = crate::zombie::scripting::item::Item::new("Base", "BareHands");
        item.load("item BareHands { MaxRange = 1.1, MinAngle = 0.5, PushBackMod = 0.5, MinDamage = 0.2, MaxDamage = 0.4, }").unwrap();
        assert_eq!(
            ShoveWeapon::from_bare_hands_item(&item).unwrap(),
            ShoveWeapon::BARE_HANDS
        );
        assert_eq!(
            ShoveWeapon::bare_hands_damage_bounds(&item).unwrap(),
            (0.2, 0.4)
        );
        item.set("ranged", crate::zombie::scripting::item::Value::Bool(true));
        assert!(ShoveWeapon::from_bare_hands_item(&item).is_err());
    }
}

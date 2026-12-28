//! zombie.ai.ZombieGroupManager and zombie.characters.ZombieGroup: zombie rally-group formation, leader spread-out,
//! and member rallying around the leader.
use crate::java::Random;
use crate::zombie::characters::iso_zombie::{IsoZombie, ZombieState};
use crate::zombie::characters::iso_zombie_sp::{SpRead, Sq};
use crate::zombie::core::math::pz_math;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::iso::iso_grid_square::GetSquare;
use crate::zombie::iso::vector2::Vector2;

/// The `SandboxOptions.instance.zombieConfig` rally settings `ZombieGroupManager` and `ZombieGroup` read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZombieGroupConfig {
    pub rally_group_size: i32,
    pub rally_group_size_variance: i32,
    pub rally_travel_distance: i32,
    pub rally_group_separation: i32,
    pub rally_group_radius: i32,
}

impl Default for ZombieGroupConfig {
    fn default() -> Self {
        ZombieGroupConfig {
            rally_group_size: 20,
            rally_group_size_variance: 50,
            rally_travel_distance: 20,
            rally_group_separation: 15,
            rally_group_radius: 3,
        }
    }
}

/// The zombies of the cell, by the number a group knows them by. A live world leaves empty places.
pub trait Herd {
    fn find(&self, zid: usize) -> Option<&IsoZombie>;
    fn find_mut(&mut self, zid: usize) -> Option<&mut IsoZombie>;
    fn count(&self) -> usize;
}

impl Herd for [IsoZombie] {
    fn find(&self, zid: usize) -> Option<&IsoZombie> {
        self.get(zid)
    }
    fn find_mut(&mut self, zid: usize) -> Option<&mut IsoZombie> {
        self.get_mut(zid)
    }
    fn count(&self) -> usize {
        self.len()
    }
}

impl Herd for [Option<IsoZombie>] {
    fn find(&self, zid: usize) -> Option<&IsoZombie> {
        self.get(zid)?.as_ref()
    }
    fn find_mut(&mut self, zid: usize) -> Option<&mut IsoZombie> {
        self.get_mut(zid)?.as_mut()
    }
    fn count(&self) -> usize {
        self.len()
    }
}

/// The group `gi` left the list: the later ones moved down by one.
fn renumber<H: Herd + ?Sized>(zombies: &mut H, gi: usize) {
    for zid in 0..zombies.count() {
        if let Some(z) = zombies.find_mut(zid) {
            z.sp.sense.group_id = z.sp.sense.group_id.map(|id| id - usize::from(id > gi));
        }
    }
}

fn place<H: Herd + ?Sized>(zombies: &H, zid: usize) -> Option<(f32, f32, f32)> {
    let m = &zombies.find(zid)?.character.moving;
    Some((m.x, m.y, m.z))
}

/// zombie.characters.ZombieGroup
#[derive(Clone, Debug)]
pub struct ZombieGroup {
    pub members: Vec<usize>,
    pub last_spread_out_time: f32,
    pub ideal_size_factor: f32,
    pub randomizer: i32,
    pub negative_value: bool,
}

impl ZombieGroup {
    /// zombie.characters.ZombieGroup.<init>: field initialisers draw `randomizer` and `negativeValue`.
    pub fn new(rally_group_size_variance: i32, rand: &mut RandAbstract<Random>) -> Self {
        let randomizer = rand.next(rally_group_size_variance);
        let negative_value = rand.next_bool(2);
        ZombieGroup {
            members: Vec::new(),
            last_spread_out_time: 0.0,
            ideal_size_factor: 1.0,
            randomizer,
            negative_value,
        }
    }

    /// zombie.characters.ZombieGroup.reset
    pub fn reset(&mut self, rand: &mut RandAbstract<Random>) {
        self.members.clear();
        self.last_spread_out_time = -1.0;
        self.ideal_size_factor = 1.0;
        let mut random = rand.next(self.randomizer);
        if rand.next_bool(2) {
            random *= -1;
        }
        self.ideal_size_factor += random as f32 / 100.0;
        if self.ideal_size_factor < 0.01 {
            self.ideal_size_factor = 0.01;
        }
    }

    /// zombie.characters.ZombieGroup.getLeader
    pub fn leader(&self) -> Option<usize> {
        self.members.first().copied()
    }

    /// zombie.characters.ZombieGroup.isEmpty
    pub fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    /// zombie.characters.ZombieGroup.size
    pub fn size(&self) -> usize {
        self.members.len()
    }
}

/// zombie.iso.IsoUtils.DistanceToSquared(float, float, float, float)
fn dist_sq_2d(x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    let dx = f64::from(x2 - x1);
    let dy = f64::from(y2 - y1);
    (dx * dx + dy * dy) as f32
}

/// zombie.ai.ZombieGroupManager
#[derive(Clone, Debug)]
pub struct ZombieGroupManager {
    pub groups: Vec<ZombieGroup>,
    pub free_groups: Vec<ZombieGroup>,
    pub tick_count: f32,
}

impl Default for ZombieGroupManager {
    fn default() -> Self {
        ZombieGroupManager {
            groups: Vec::new(),
            free_groups: Vec::new(),
            tick_count: 30.0,
        }
    }
}

impl ZombieGroupManager {
    /// zombie.ai.ZombieGroupManager.Reset
    pub fn reset(&mut self) {
        self.free_groups.append(&mut self.groups);
    }

    /// zombie.ai.ZombieGroupManager.shouldBeInGroup
    pub fn should_be_in_group(
        zombie: &IsoZombie,
        config: &ZombieGroupConfig,
        squares: &dyn GetSquare,
        is_forest_zone: bool,
    ) -> bool {
        if config.rally_group_size <= 1 {
            return false;
        }
        // NOT PORTED: the option `Core.isZombieGroupSound` (its default, true, is assumed), `isUseless`,
        // `VirtualZombieManager.isReused` and `isReanimatedForGrappleOnly` (no such zombie is made here).
        if zombie.is_dead()
            || zombie.sp.landing.fake_dead
            || zombie.sp.sit_against_wall
            || zombie.sp.target
        {
            return false;
        }
        // `zombie.getCurrentBuilding() != null` (room != null on current square)
        if let Some((cx, cy, cz)) = zombie.sp.current {
            if squares
                .get_grid_square(cx, cy, cz)
                .is_some_and(|sq| sq.room.is_some())
            {
                return false;
            }
        }
        !is_forest_zone
    }

    /// zombie.ai.ZombieGroupManager.preupdate
    pub fn preupdate<H: Herd + ?Sized>(
        &mut self,
        thirty_fps_mult: f32,
        config: &ZombieGroupConfig,
        zombies: &mut H,
        squares: &dyn GetSquare,
        is_forest_zone: impl Fn(&IsoZombie) -> bool,
    ) {
        self.tick_count += thirty_fps_mult;
        if self.tick_count >= 30.0 {
            self.tick_count = 0.0;
        }
        let rally_dist = config.rally_travel_distance as f32;
        let mut gi = 0usize;
        while gi < self.groups.len() {
            // ZombieGroup.update
            let mut mi = 0usize;
            while mi < self.groups[gi].members.len() {
                let zid = self.groups[gi].members[mi];
                let mut dist_sq = 0.0f32;
                if mi > 0 {
                    let lid = self.groups[gi].members[0];
                    if let (Some(l), Some(m)) = (place(zombies, lid), place(zombies, zid)) {
                        dist_sq = dist_sq_2d(l.0, l.1, m.0, m.1);
                    }
                }
                let ok = zombies.find(zid).is_some_and(|z| {
                    z.sp.sense.group_id == Some(gi)
                        && dist_sq <= rally_dist * rally_dist
                        && Self::should_be_in_group(z, config, squares, is_forest_zone(z))
                });
                if !ok {
                    if let Some(z) = zombies.find_mut(zid) {
                        if z.sp.sense.group_id == Some(gi) {
                            z.sp.sense.group_id = None;
                        }
                    }
                    self.groups[gi].members.remove(mi);
                } else {
                    mi += 1;
                }
            }
            if self.groups[gi].is_empty() {
                let empty = self.groups.remove(gi);
                self.free_groups.push(empty);
                renumber(zombies, gi);
            } else {
                gi += 1;
            }
        }
    }

    fn remove_from_group<H: Herd + ?Sized>(&mut self, zid: usize, gid: usize, zombies: &mut H) {
        if let Some(g) = self.groups.get_mut(gid) {
            if let Some(pos) = g.members.iter().position(|&m| m == zid) {
                g.members.remove(pos);
            }
        }
        if let Some(z) = zombies.find_mut(zid) {
            z.sp.sense.group_id = None;
        }
    }

    fn add_to_group<H: Herd + ?Sized>(&mut self, zid: usize, gid: usize, zombies: &mut H) {
        if self.groups[gid].members.contains(&zid) {
            return;
        }
        if let Some(old) = zombies.find(zid).and_then(|z| z.sp.sense.group_id) {
            self.remove_from_group(zid, old, zombies);
        }
        self.groups[gid].members.push(zid);
        if let Some(z) = zombies.find_mut(zid) {
            z.sp.sense.group_id = Some(gid);
        }
    }

    /// zombie.ai.ZombieGroupManager.findNearestGroup
    fn find_nearest_group<H: Herd + ?Sized>(
        &mut self,
        x: f32,
        y: f32,
        z: f32,
        config: &ZombieGroupConfig,
        zombies: &mut H,
    ) -> Option<usize> {
        let mut nearest: Option<usize> = None;
        let mut min_dist = f32::MAX;
        let rally_dist = config.rally_travel_distance as f32;
        let mut i = 0usize;
        while i < self.groups.len() {
            let ideal_size =
                ((config.rally_group_size as f32 * self.groups[i].ideal_size_factor) as i32).max(1);
            if self.groups[i].is_empty() {
                self.groups.remove(i);
                renumber(zombies, i);
                continue;
            }
            let leader = place(zombies, self.groups[i].members[0]);
            if let Some((lx, ly, _)) = leader.filter(|l| {
                pz_math::fastfloor(l.2) == pz_math::fastfloor(z)
                    && (self.groups[i].size() as i32) < ideal_size
            }) {
                let dist = dist_sq_2d(x, y, lx, ly);
                if dist < rally_dist * rally_dist && dist < min_dist {
                    min_dist = dist;
                    nearest = Some(i);
                }
            }
            i += 1;
        }
        nearest
    }

    /// zombie.ai.ZombieGroupManager.update(IsoZombie)
    #[allow(clippy::too_many_arguments)]
    pub fn update<H: Herd + ?Sized>(
        &mut self,
        zid: usize,
        zombies: &mut H,
        config: &ZombieGroupConfig,
        world_age_hours: f32,
        player_hours_survived: f64,
        rand: &mut RandAbstract<Random>,
        rd: &SpRead,
        is_forest_zone: bool,
        is_valid_chunk: impl Fn(i32, i32) -> bool,
    ) -> Result<(), String> {
        let Some(zombie) = zombies.find(zid) else {
            return Ok(());
        };
        let group_id = zombie.sp.sense.group_id;
        if !Self::should_be_in_group(zombie, config, rd.squares, is_forest_zone) {
            if let Some(gid) = group_id {
                self.remove_from_group(zid, gid, zombies);
            }
            return Ok(());
        }
        if self.tick_count != 0.0 {
            return Ok(());
        }
        let m = &zombie.character.moving;
        let (zx, zy, zz) = (m.x, m.y, m.z);
        if group_id.is_none() {
            let nearest = self.find_nearest_group(zx, zy, zz, config, zombies);
            if let Some(gid) = nearest {
                self.add_to_group(zid, gid, zombies);
            } else {
                let group = if let Some(mut g) = self.free_groups.pop() {
                    g.reset(rand);
                    g
                } else {
                    ZombieGroup::new(config.rally_group_size_variance, rand)
                };
                let gid = self.groups.len();
                self.groups.push(group);
                self.add_to_group(zid, gid, zombies);
                return Ok(());
            }
        }
        let Some(gid) = zombies.find(zid).and_then(|z| z.sp.sense.group_id) else {
            return Ok(());
        };
        if zombies.find(zid).and_then(|z| z.current_state) != Some(ZombieState::Idle) {
            return Ok(());
        }
        let Some(lid) = self.groups[gid].leader() else {
            return Ok(());
        };
        if zid == lid {
            let last = self.groups[gid].last_spread_out_time.min(world_age_hours);
            self.groups[gid].last_spread_out_time = last;
            if last + 0.083_333_336f32 > world_age_hours {
                return Ok(());
            }
            self.groups[gid].last_spread_out_time = world_age_hours;
            let sep = config.rally_group_separation as f32;
            let mut c = Vector2::new(0.0, 0.0);
            for (oi, other) in self.groups.iter().enumerate() {
                if oi == gid {
                    continue;
                }
                let Some((ox, oy, oz)) = other.leader().and_then(|l| place(zombies, l)) else {
                    continue;
                };
                if pz_math::fastfloor(oz) != pz_math::fastfloor(zz) {
                    continue;
                }
                let dist = dist_sq_2d(zx, zy, ox, oy);
                if dist <= sep * sep {
                    c.x = c.x - ox + zx;
                    c.y = c.y - oy + zy;
                }
            }
            let (steps, out_x, out_y, out_z) = Self::line_clear_collide_count(
                rd,
                pz_math::fastfloor(zx + c.x),
                pz_math::fastfloor(zy + c.y),
                pz_math::fastfloor(zz),
                pz_math::fastfloor(zx),
                pz_math::fastfloor(zy),
                pz_math::fastfloor(zz),
                10,
                &is_valid_chunk,
            );
            if steps >= 1 && player_hours_survived >= 2.0 && out_x >= 0.0 && out_y >= 0.0 {
                let cx = pz_math::fastfloor(out_x) / 8;
                let cy = pz_math::fastfloor(out_y) / 8;
                if is_valid_chunk(cx, cy) {
                    let at = [out_x + 0.5, out_y + 0.5, out_z].map(pz_math::fastfloor);
                    Self::walk_to(zombies, zid, at, rd)?;
                }
            }
        } else {
            let Some((lx, ly, lz)) = place(zombies, lid) else {
                return Ok(());
            };
            let member_dist = config.rally_group_radius;
            let dist_sq = dist_sq_2d(zx, zy, lx, ly);
            if dist_sq >= (member_dist * member_dist) as f32 && player_hours_survived >= 2.0 {
                let rand_x =
                    pz_math::fastfloor(lx + rand.next_range(-member_dist, member_dist) as f32);
                let rand_y =
                    pz_math::fastfloor(ly + rand.next_range(-member_dist, member_dist) as f32);
                if rand_x >= 0 && rand_y >= 0 && is_valid_chunk(rand_x / 8, rand_y / 8) {
                    Self::walk_to(zombies, zid, [rand_x, rand_y, pz_math::fastfloor(lz)], rd)?;
                }
            }
        }
        Ok(())
    }

    /// `zombie.pathToLocation(..)` and what `update` does once the zombie walks
    fn walk_to<H: Herd + ?Sized>(
        zombies: &mut H,
        zid: usize,
        [x, y, z]: [i32; 3],
        rd: &SpRead,
    ) -> Result<(), String> {
        let Some(zombie) = zombies.find_mut(zid) else {
            return Ok(());
        };
        zombie.path_to_location(x, y, z, rd)?;
        if matches!(
            zombie.current_state,
            Some(ZombieState::PathFind | ZombieState::WalkToward)
        ) {
            let p = &zombie.path;
            zombie.sp.last_heard_sound =
                Some([p.target_x, p.target_y, p.target_z].map(pz_math::fastfloor));
            zombie.allow_repath_delay = 400.0;
        }
        Ok(())
    }

    /// zombie.ai.ZombieGroupManager.lineClearCollideCount
    #[allow(clippy::too_many_arguments)]
    fn line_clear_collide_count(
        rd: &SpRead,
        x1: i32,
        y1: i32,
        z1: i32,
        mut x0: i32,
        mut y0: i32,
        mut z0: i32,
        return_min: i32,
        is_valid_chunk: &impl Fn(i32, i32) -> bool,
    ) -> (i32, f32, f32, f32) {
        let mut l = 0i32;
        let mut dy = y1 - y0;
        let mut dx = x1 - x0;
        let mut dz = z1 - z0;
        let mut t = 0.5f32;
        let mut t2 = 0.5f32;
        let mut b = rd.squares.get_grid_square(x0, y0, z0);
        let mut out = (x0 as f32, y0 as f32, z0 as f32);
        let g = Sq(rd.squares);
        if dx.abs() > dy.abs() && dx.abs() > dz.abs() {
            let mut m = dy as f32 / dx as f32;
            let mut m2 = dz as f32 / dx as f32;
            t += y0 as f32;
            t2 += z0 as f32;
            dx = if dx < 0 { -1 } else { 1 };
            m *= dx as f32;
            m2 *= dx as f32;
            while x0 != x1 {
                x0 += dx;
                t += m;
                t2 += m2;
                let ty = pz_math::fastfloor(t);
                let tz = pz_math::fastfloor(t2);
                let a = rd.squares.get_grid_square(x0, ty, tz);
                if let (Some(a_sq), Some(b_sq)) = (a, b) {
                    if a_sq.test_collide_adjacent_simple(
                        &rd.world.sprites,
                        &rd.world.alias,
                        &g,
                        b_sq.x - a_sq.x,
                        b_sq.y - a_sq.y,
                        b_sq.z - a_sq.z,
                        is_valid_chunk,
                    ) {
                        return (l, out.0, out.1, out.2);
                    }
                }
                b = a;
                out = (x0 as f32, ty as f32, tz as f32);
                l += 1;
                if l >= return_min {
                    return (l, out.0, out.1, out.2);
                }
            }
        } else if dy.abs() >= dx.abs() && dy.abs() > dz.abs() {
            let mut m = dx as f32 / dy as f32;
            let mut m2 = dz as f32 / dy as f32;
            t += x0 as f32;
            t2 += z0 as f32;
            dy = if dy < 0 { -1 } else { 1 };
            m *= dy as f32;
            m2 *= dy as f32;
            while y0 != y1 {
                y0 += dy;
                t += m;
                t2 += m2;
                let tx = pz_math::fastfloor(t);
                let tz = pz_math::fastfloor(t2);
                let a = rd.squares.get_grid_square(tx, y0, tz);
                if let (Some(a_sq), Some(b_sq)) = (a, b) {
                    if a_sq.test_collide_adjacent_simple(
                        &rd.world.sprites,
                        &rd.world.alias,
                        &g,
                        b_sq.x - a_sq.x,
                        b_sq.y - a_sq.y,
                        b_sq.z - a_sq.z,
                        is_valid_chunk,
                    ) {
                        return (l, out.0, out.1, out.2);
                    }
                }
                b = a;
                out = (tx as f32, y0 as f32, tz as f32);
                l += 1;
                if l >= return_min {
                    return (l, out.0, out.1, out.2);
                }
            }
        } else {
            let mut m = dx as f32 / dz as f32;
            let mut m2 = dy as f32 / dz as f32;
            t += x0 as f32;
            t2 += y0 as f32;
            dz = if dz < 0 { -1 } else { 1 };
            m *= dz as f32;
            m2 *= dz as f32;
            while z0 != z1 {
                z0 += dz;
                t += m;
                t2 += m2;
                let tx = pz_math::fastfloor(t);
                let ty = pz_math::fastfloor(t2);
                let a = rd.squares.get_grid_square(tx, ty, z0);
                if let (Some(a_sq), Some(b_sq)) = (a, b) {
                    if a_sq.test_collide_adjacent_simple(
                        &rd.world.sprites,
                        &rd.world.alias,
                        &g,
                        b_sq.x - a_sq.x,
                        b_sq.y - a_sq.y,
                        b_sq.z - a_sq.z,
                        is_valid_chunk,
                    ) {
                        return (l, out.0, out.1, out.2);
                    }
                }
                b = a;
                out = (tx as f32, ty as f32, z0 as f32);
                l += 1;
                if l >= return_min {
                    return (l, out.0, out.1, out.2);
                }
            }
        }
        (l, out.0, out.1, out.2)
    }
}

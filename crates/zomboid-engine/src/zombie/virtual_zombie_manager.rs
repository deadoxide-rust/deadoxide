//! zombie.VirtualZombieManager: the zombies waiting to be used again. NOT PORTED: everything that takes one from there
//! (`createRealZombieAlways`) or gives one back; the drawn zombies of the desktop client make their own.
use std::collections::VecDeque;

use crate::java::JavaRandom;
use crate::zombie::characters::iso_zombie::{IsoZombie, ZombieWorld};

/// zombie.VirtualZombieManager
#[derive(Default)]
pub struct VirtualZombieManager {
    reusable_zombies: VecDeque<IsoZombie>,
}

impl VirtualZombieManager {
    /// VirtualZombieManager.maxRealZombies: `SandboxOptions.updateFromLua` ends by writing this over what it chose
    pub const MAX_REAL_ZOMBIES: usize = 1;

    /// zombie.VirtualZombieManager.init, out of a client's game and with zombies enabled. `inactive` is
    /// `GameTime.isZombieInactivityPhase()`. The emitter `init` takes from the update list is not modelled.
    pub fn init<R: JavaRandom>(
        &mut self,
        world: &mut ZombieWorld<R>,
        inactive: bool,
    ) -> Result<(), String> {
        for _ in 0..Self::MAX_REAL_ZOMBIES {
            // addToReusable
            let zombie = IsoZombie::new_with_inactivity(world, inactive)?;
            self.reusable_zombies.push_back(zombie);
        }
        Ok(())
    }

    /// The zombies of `reusableZombies`, the next one to be used first
    pub fn reusable_zombies(&self) -> impl Iterator<Item = &IsoZombie> {
        self.reusable_zombies.iter()
    }

    /// zombie.VirtualZombieManager.Reset
    pub fn reset(&mut self) {
        self.reusable_zombies.clear();
    }
}

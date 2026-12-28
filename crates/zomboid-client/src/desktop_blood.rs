//! The blood the step spilled on the ground: the zombies', the thrown flesh's and the player's own, sent as one change of
//! the world (`WorldRequest::Blood`), so that a fight costs one message a step however much it bleeds.
use super::DesktopPlayer;
use zomboid_engine::zombie::iso::floor_blood::Spill;
use zomboid_engine::zombie::lua::exposed_doors::WorldRequest;

impl DesktopPlayer {
    pub(super) fn spill_blood(&mut self, world_age: f32) {
        let mut spills = Vec::new();
        if let Some(world) = self.combat.world.as_mut() {
            spills.append(&mut world.floor_blood);
            for g in std::mem::take(&mut world.giblets) {
                g.fall(&mut world.rand, &mut spills);
            }
        }
        // IsoGameCharacter.splatBloodFloor and splatBloodFloorBig: where the player stands
        let mut own = self.controller.live_body().take_floor_blood();
        own.append(&mut self.combat.player_blood);
        let m = &self.controller.player.base.moving;
        let at = [m.x, m.y, m.z];
        spills.extend(own.into_iter().map(|kind| Spill { at, kind }));
        if !spills.is_empty() {
            crate::session_ui::push_blood(&spills);
            crate::session_ui::push_world_requests(vec![WorldRequest::Blood { spills, world_age }]);
        }
    }
}

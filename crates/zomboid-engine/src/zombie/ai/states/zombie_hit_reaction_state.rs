//! ZombieHitReactionState: ordinary non-ragdoll local hit reactions.
//! Actual AnimSet events and action transitions drive this state; no
//! fabricated timeout or replacement stagger animation.
use crate::{
    java,
    zombie::{
        characters::{
            iso_zombie::{IsoZombie, ZombieWorld},
            iso_zombie_sp::SpRead,
        },
        core::skinnedmodel::advancedanimation::anim_event::AnimEvent,
        iso::iso_directions::IsoDirections,
    },
};

impl IsoZombie {
    pub(crate) fn hit_reaction_enter(&mut self) -> Result<(), String> {
        self.sp.collide_while_hit = true;
        self.sp.hit_reaction_turn_to_player = false;
        self.sp.hit_reaction_timer = 0.0;
        self.sp_clear_variable("onknees")?;
        if self.sp.sit_against_wall {
            self.sp.hit_reaction.clear();
        }
        Ok(())
    }

    pub(crate) fn hit_reaction_execute(&mut self, multiplier: f32) -> Result<(), String> {
        self.sp.hit_reaction_timer += multiplier;
        if self.sp.hit_reaction_turn_to_player {
            let mut dir = IsoDirections::from_angle_xy(self.sp.hit_dir.x, self.sp.hit_dir.y);
            if !self.sp.hit_from_behind {
                dir = dir.rot180();
            }
            // IsoGameCharacter.setDir changes the iso direction. Its
            // animation direction is kept by the normal animation update.
            self.character.moving.dir = dir as i32;
        } else if let Some(p) = self.sp.anim_player.as_mut() {
            p.target_angle = p.angle;
        }
        Ok(())
    }

    pub(crate) fn hit_reaction_exit(&mut self, world: &mut ZombieWorld) -> Result<(), String> {
        self.sp.collide_while_hit = true;
        // setTarget(target) does not change target identity in local SP.
        if self.sp.target {
            self.allow_repath_delay = 0.0;
        }
        self.sp.stagger_back = false;
        if !self.is_dead() {
            self.sp.hit_reaction.clear();
        }
        self.set_eat_body_target(&mut world.rand, None, false);
        self.sp.sit_against_wall = false;
        self.sp.shootable = true;
        Ok(())
    }

    pub(crate) fn hit_reaction_anim_event(
        &mut self,
        event: &AnimEvent,
        _rd: &SpRead,
    ) -> Result<(), String> {
        let Some(name) = event.event_name.as_deref() else {
            return Ok(());
        };
        let value = event
            .parameter_value
            .as_deref()
            .is_some_and(|s| java::equals_ignore_case(s, "true"));
        match name.to_ascii_lowercase().as_str(){
            "fallonfront"=>self.sp.fall_on_front=value,
            "collide" if self.speed_type==1=>self.sp.collide_while_hit=false,
            "zombieturntoplayer"=>self.sp.hit_reaction_turn_to_player=value,
            "cancelknockdown" if value=>self.sp.knocked_down=false,
            "knockdown"=>{self.on_floor=true;self.sp.knocked_down=true;},
            // RunOver is a hit from a vehicle: none exists here
            "setstate" => if !self.is_dead() {
                self.sp.notes.state = crate::zombie::audio::zombie_sounds::ZombieState::Hit;
            },
            "activeanimfinishing"=>{},
            "dodeath" if value&&!self.is_dead()=>return Err("ZombieHitReactionState.DoDeath: animation-driven lethal attack attribution not ported".into()),
            "playdeathsound"=>return Err("ZombieHitReactionState.PlayDeathSound: lethal weapon sound attribution not ported".into()),
            "splatblood"=>return Err("ZombieHitReactionState.SplatBlood: animation blood/giblet lifecycle not ported".into()),
            _=>{},
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zombie::iso::iso_grid_square::GetSquare;
    #[test]
    #[ignore = "requires original Project Zomboid 42.21 assets (PZ_ROOT)"]
    fn real_zombie_bite_defended_reaction_finishes() -> Result<(), String> {
        use crate::{
            java::Random,
            zombie::{
                characters::{
                    action::action_group::ActionGroups,
                    iso_zombie::{Lore, ZombieAnimAssets, ZombieState},
                    iso_zombie_sp::{PlayerStandIn, SinglePlayerWorld},
                    survivor_factory::SurvivorFactory,
                },
                core::{
                    random::rand_abstract::RandAbstract,
                    skinnedmodel::{
                        advancedanimation::{
                            advanced_animator::load_defaults, animation_set::AnimationSets,
                        },
                        animation::animation_clips::AnimationClips,
                        population::outfit_rng::OutfitRng,
                    },
                    tile_property_alias_map::TilePropertyAliasMap,
                },
                game_sounds::GameSounds,
                iso::{
                    iso_grid_square::IsoGridSquare, sprite::iso_sprite_manager::IsoSpriteManager,
                    sprite_details::iso_flag_type::IsoFlagType,
                },
                zomboid_file_system::ZomboidFileSystem,
            },
        };
        use std::{collections::HashMap, path::PathBuf, rc::Rc};
        struct Grid(HashMap<(i32, i32, i32), IsoGridSquare>);
        impl GetSquare for Grid {
            fn get_grid_square(&self, x: i32, y: i32, z: i32) -> Option<&IsoGridSquare> {
                self.0.get(&(x, y, z))
            }
        }
        let root = PathBuf::from(std::env::var_os("PZ_ROOT").ok_or("PZ_ROOT")?);
        let fs = ZomboidFileSystem::init(&root)?;
        let (clips, _) = AnimationClips::load_with_keyframes(&fs, "Human")?;
        let (motion_scale, rotation_scale) = load_defaults(&fs)?;
        let mut groups = ActionGroups::default();
        let mut sets = AnimationSets::default();
        let assets = ZombieAnimAssets {
            action_group: groups.get_action_group_rc(&fs, "zombie"),
            anim_set: sets.get_animation_set_rc(&fs, "zombie", false)?,
            crawler_action_group: groups.get_action_group_rc(&fs, "zombie-crawler"),
            crawler_anim_set: sets.get_animation_set_rc(&fs, "zombie-crawler", false)?,
            clips: Rc::new(clips),
            motion_scale,
            rotation_scale,
        };
        let mut grid = Grid(HashMap::new());
        for y in 11656..11688 {
            for x in 8272..8296 {
                let mut square = IsoGridSquare::new(x, y, 0);
                square.properties.set(IsoFlagType::solidfloor);
                square.collide_matrix = 0;
                grid.0.insert((x, y, 0), square);
            }
        }
        let mut outfit_rng = OutfitRng::default();
        outfit_rng.set_seed(12345);
        let mut world = ZombieWorld {
            player_combat: None,
            floor_blood: Vec::new(),
            giblets: Vec::new(),
            rand: RandAbstract::new(Random::new(12345)),
            outfit_rng,
            lore: Lore {
                speed: 2,
                sprinter_percentage: 33,
                strength: 2,
                cognition: 3,
                door_opening_percentage: 33,
                crawl_under_vehicle: 5,
                memory: 2,
                sight: 2,
                hearing: 2,
                active_only: 1,
                zombies_fall_damage: 1.0,
                disable_fake_dead: 1,
            },
            survivors: SurvivorFactory {
                female_forenames: vec!["Test".into()],
                male_forenames: vec!["Test".into()],
                surnames: vec!["Fixture".into()],
            },
            survivor_id_count: 0,
            multiplier: 1.6,
            raining: false,
            anim_assets: Some(assets),
            sp: Some(SinglePlayerWorld {
                player: PlayerStandIn {
                    x: 8290.5,
                    y: 11685.5,
                    z: 0.,
                    width: 0.24,
                    health: 1.,
                    critical_hit: false,
                    dead: Default::default(),
                },
                bodies: Default::default(),
                could_see: false,
                sound_disabled: false,
                damage_assets: Default::default(),
                clothing_degradation: 3,
                loaded_chunks: (1034..1037)
                    .flat_map(|x| (1457..1461).map(move |y| (x, y)))
                    .collect(),
                alias: Rc::new(TilePropertyAliasMap::default()),
                sprites: Rc::new(IsoSpriteManager::new()),
                zombie_object_id: 1,
                game_sounds: Some(Rc::new(GameSounds::default())),
                blood_level: 3,
                corpses: Default::default(),
                thump: Default::default(),
                thump_no_chasing: false,
                trigger_house_alarm: false,
                zombies_fence_lunge: true,
                fence_thumpers_required: 3,
                fence_damage_multiplier: 1.0,
                broken_fences: None,
                bent_fences: None,
                bent_fence_tiles: None,
                crowd: Default::default(),
                square_zombies: Default::default(),
                attackers: Vec::new(),
                vehicles: Default::default(),
                dropped_items: None,
                ragdolls: None,
            }),
        };
        let mut actor = IsoZombie::new(&mut world)?;
        actor.enable_live_pathfinding();
        actor.place(8280.5, 11670.5, 0.);
        actor.sp.current = Some((8280, 11670, 0));
        actor
            .character
            .set_forward_iso_direction(IsoDirections::E)?;
        actor.tick_live_visual_sp(&mut world, &grid, 1.0)?;
        assert_eq!(actor.current_state, Some(ZombieState::Idle));

        // Exactly the fields PlayerHitReactionState.PushAwayZombie / Defend
        // write on the attacker. The real action graph chooses the reaction.
        actor.sp.hit_force = 0.03;
        actor.sp.stagger_back = true;
        actor.sp.hit_reaction = "BiteDefended".into();
        let mut saw_reaction = false;
        let mut saw_clip = false;
        let mut finished = false;
        for _ in 0..180 {
            actor.tick_live_visual_sp(&mut world, &grid, 1.0)?;
            if actor.current_state == Some(ZombieState::HitReaction) {
                saw_reaction = true;
                let a = &actor.anim.as_ref().unwrap().animator;
                saw_clip |= a
                    .root_layer()
                    .get_live_anim_nodes()
                    .iter()
                    .any(|n| n.is_active() && a.node_anim_name(n) == "Zombie_Bite_Defended");
                assert!(
                    !actor.on_floor,
                    "ordinary defended bite is not a floor reaction"
                );
                assert!(!actor.sp.fall_on_front);
            } else if saw_reaction {
                finished = true;
                assert!(actor.sp.hit_reaction.is_empty());
                assert!(!actor.sp.stagger_back);
                assert!(actor.sp.collide_while_hit && actor.sp.shootable);
                assert!(actor.sp.hit_reaction_timer > 0.0);
                break;
            }
        }
        assert!(saw_reaction&&saw_clip&&finished,"actual bite defense must select and leave original graph: {saw_reaction}/{saw_clip}/{finished}");
        Ok(())
    }
}

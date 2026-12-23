//! Native single-player combat bridge. Live actors share the same health,
//! movement and hit-reaction state as melee targets. Diagnostic traces
//! retain lazy construction; the live population is still provisional.
use super::DesktopPlayer;
use std::{rc::Rc,collections::HashMap,path::Path};
use zomboid_engine::{java::Random,zombie::{
    characters::{
        action::action_group::ActionGroups,
        iso_zombie::{IsoZombie,Lore,ZombieWorld,ZombieAnimAssets,ZombieState},
        iso_zombie_sp::{SinglePlayerWorld,PlayerStandIn},
        iso_zombie_hit::{HitModifiers,HitWielder,HitWeapon,FloorHit,DamageAsset},
        survivor_factory::SurvivorFactory,
        player_combat::{self,MeleeWeapon,MeleeCritFacts,ShoveOwner,ShoveTarget,ShoveDamageInput},
        player_controller::{MeleeRequest,MeleeContact,PlayerHitReaction,PlayerHitReactionContactKind,PlayerFrameTime},
        body_damage::{body_part::BodySandbox,body_update::{LiveWoundFacts,LiveWoundOutcome},
            zombie_attack::{self,AttackSide,ZombieContactFacts,ZombieDefenseFacts,ZombieAttackFacts}},

        stats::CharacterStat,
    },
    core::{random::rand_abstract::RandAbstract,translator::Translator,
        skinnedmodel::{advancedanimation::animation_set::AnimationSets,population::{outfit_rng::OutfitRng,clothing_item::ClothingItem}}},
    scripting::objects::moodle_type::MoodleType,
    sandbox_options::Value,
    zomboid_file_system::ZomboidFileSystem,
}};
use zomboid_scene::{scene::{Scene,Mover},sim::Zombie};
use zomboid_engine::zombie::characters::iso_zombie_thump::LiveThumpBatch;
#[path="desktop_population.rs"]
mod population;

/// ZombiePopulationManager.sitAgainstWall: original order is significant
/// because PZArrayUtil.pickRandom indexes this list with a Rand draw.
fn sitting_directions(wall:i32)->Vec<zomboid_engine::zombie::iso::iso_directions::IsoDirections>{
    use zomboid_engine::zombie::iso::iso_directions::IsoDirections as D;
    let mut dirs=Vec::new();
    for (bits,dir) in [(5,D::SE),(9,D::SW),(6,D::NE),(10,D::NW),(1,D::S),(2,D::N),(4,D::E),(8,D::W)]{
        if wall&bits==bits{dirs.push(dir);}
    }
    dirs
}

/// DamageModelDefinitions.lua's five distinct ordinary Slash textures (six
/// authored rows, with BELLY_Skin shared by both critical torso locations); the original
/// ClothingItem XML supplies all randomization inputs. The animation-side
/// OnHitZombie port rejects unported Lua variants rather than substituting a
/// fake texture or consuming a different number of OutfitRNG draws.
fn original_zombie_damage_assets(root:&Path)->Result<Rc<HashMap<String,DamageAsset>>,String>{
    const TEXTURES:[&str;5]=[
        "ZedDmg_BELLY_Slash","ZedDmg_BELLY_Skin","ZedDmg_CHEST_Slash",
        "ZedDmg_HEAD_Slash","ZedDmg_HEAD_Skin",
    ];
    let mut assets=HashMap::new();
    for name in TEXTURES{
        let path=root.join(format!("media/clothing/clothingItems/{name}.xml"));
        let xml=zomboid_engine::zombie::util::pz_xml_util::parse_xml(&path)?;
        let item=ClothingItem::from_xml(&xml)?;
        if item.failed{return Err(format!("damage texture asset failed: {name}"));}
        assets.insert(name.to_owned(),DamageAsset{
            name:name.to_owned(),base_textures:item.base_textures.len(),texture_choices:item.texture_choices.len(),
            allow_random_hue:item.allow_random_hue,allow_random_tint:item.allow_random_tint,
            decal_group:item.decal_group.as_deref().is_some_and(|d|!d.is_empty()),
        });
    }
    Ok(Rc::new(assets))
}

#[derive(Default)]
pub(super) struct DesktopCombat {
    population:Option<population::DesktopPopulation>,
    pub(super) world:Option<ZombieWorld>,
    pub(super) actors:Vec<Option<IsoZombie>>,
    live:bool,
    pub(super) suspended:std::collections::HashSet<usize>,
    hours_survived:f64,
    wound_effects:Option<LiveWoundOutcome>,
    pub(super) climate:Option<zomboid_engine::zombie::iso::weather::climate_live::LiveClimate>,
    paths:Option<crate::desktop_zombie_paths::ResidentZombiePaths>,
    pub(super) profiling:bool,
    pub(super) sim_profile:crate::frame_profile::SimulationProfile,
    pub(super) sounds:zomboid_engine::zombie::characters::iso_zombie::iso_zombie_sound::WorldSounds,
    hearing:std::collections::HashMap<usize,zomboid_engine::zombie::characters::iso_zombie::iso_zombie_sound::HearingState>,
    hearing_math:Option<Random>,
    outfits:Option<zomboid_engine::zombie::core::skinnedmodel::population::zombie_outfits::ZombieOutfits>,
    /// WorldStreamer must publish this exact native mutation before the next
    /// AI tick can inspect the same door/window object again.
    thump_batch:Option<LiveThumpBatch>,
    thump_inflight:Option<LiveThumpBatch>,
    thump_waiting:bool,
}

impl DesktopPlayer {
    fn equipped_melee(&self,scene:&Scene)->Option<(usize,i32,f32,bool,MeleeWeapon)>{
        let inv=&self.controller.player.inventory;
        let i=inv.equipment().primary()?;
        let item=inv.items().get(i)?;
        if item.container!=Some(inv.root)||!inv.containers().get(inv.root)?.items.contains(&i)||item.condition<=0{return None;}
        let mut weapon=MeleeWeapon::from_item(scene.state.as_ref()?.world.scripts.items.get(item.script)?).ok()?;
        if let Some(sharpness)=item.sharpness{
            let maximum=item.tool_head.as_ref().map_or(item.condition as f32/item.condition_max as f32,|h|h.condition as f32/h.max as f32);
            weapon.hit.critical_damage_multiplier*=(sharpness.min(maximum)+1.0)/2.0;
        }
        Some((i,item.id,item.actual_weight,inv.equipment().secondary()==Some(i),weapon))
    }
    pub(super) fn melee_targets(&self,scene:&Scene,zombies:&[Zombie],forward:[f32;2])->(ShoveOwner,Vec<ShoveTarget>){
        let pos=self.collision.position();
        let owner=ShoveOwner{position:[pos.x,pos.y,pos.z],forward};
        let targets=zombies.iter().enumerate().filter(|(_,z)|
            !z.population_inactive&&z.z==pos.z.floor() as i32&&(z.x-pos.x).abs()<=3.0&&(z.y-pos.y).abs()<=3.0
        ).map(|(id,z)|{
            let actor=self.combat.actors.get(id).and_then(Option::as_ref).filter(|_|z.native_owned);
            let standing=actor.map_or(!z.combat_prone,|a|!a.is_prone());
            let head=actor.and_then(|a|{
                let h=a.live_bone_world("Bip01_Head",0.0)?;
                Some(if let Some(n)=a.live_bone_world("Bip01_HeadNub",0.0){std::array::from_fn(|i|(h[i]+n[i])*0.5)}
                else {a.live_bone_world("Bip01_Head",0.075).unwrap_or(h)})
            });
            ShoveTarget{
                id,position:[z.x,z.y,z.z as f32],head,pelvis:actor.and_then(|a|a.live_bone_world("Bip01_Pelvis",0.0)),standing,
                prone_end:actor.filter(|_|!standing).and_then(|a|a.live_bone_world("Bip01_DressFrontNub",0.0).or_else(||a.live_bone_world("Bip01_DressFront02",0.2))),
                shootable:!z.combat_dead&&(!z.native_owned||actor.is_some_and(|a|a.sp.shootable&&!a.sp.population_virtualization_pending)&&!self.combat.suspended.contains(&id)),dead:z.combat_dead,fake_dead:false,grapple_only:false,
                lunging_at_owner:actor.is_some_and(|a|a.sp.target&&a.current_state==Some(ZombieState::Lunge)),resident:scene.current_square(z.x,z.y,z.z as f32).is_some(),
                blocked:!scene.ordinary_shove_path(pos,Mover{x:z.x,y:z.y,z:z.z as f32}),
            }
        }).collect();
        (owner,targets)
    }
    pub(super) fn prepare_melee_request(&mut self,scene:&Scene,zombies:&[Zombie],aim:Option<zomboid_engine::zombie::iso::vector2::Vector2>,attack:bool){
        if !attack||self.controller.melee_active(){return;}
        let Some(mut aim)=aim else{return;};
        aim.normalize();
        let Some((item,native_id,_,both_hands,weapon))=self.equipped_melee(scene) else{return;};
        let (owner,targets)=self.melee_targets(scene,zombies,[aim.x,aim.y]);
        let p=&self.controller.player;
        let skill=p.perk_level(weapon.skill_perk());
        let blunt=skill;
        let mut hits=weapon.select(owner,&targets,blunt,false);
        let floor_target=if hits.is_empty(){weapon.select_prone(owner,&targets,skill).map(|h|{hits.push(h);h.id})}else{None};
        // Close-target shove is selected by the input bridge before this
        // request is submitted. Automatic prone targeting uses the original default.
        let chance=hits.first().map(|h|{
            let z=&zombies[h.id];
            let dx=z.x-owner.position[0];let dy=z.y-owner.position[1];
            let len=(dx*dx+dy*dy).sqrt();
            let behind=len>0.0&&(dx*z.heading.cos()+dy*z.heading.sin())/len>0.6;
            weapon.critical(MeleeCritFacts{both_hands,charge_time:p.charge_time,skill,
                endurance:p.moodles.get_moodle_level(MoodleType::Endurance),
                heavy_load:p.moodles.get_moodle_level(MoodleType::HeavyLoad),panic:p.moodles.get_moodle_level(MoodleType::Panic),
                toughness:self.assets.inventory_sandbox().get_int("ZombieLore.Toughness").unwrap_or(2),from_behind:behind})
        });
        self.controller.set_melee_request(Some(MeleeRequest{floor_target,item,native_id,skill,
            base_speed:weapon.base_speed*if weapon.hit.two_hand_weapon&&!both_hands{0.77}else{1.0},
            speed_multiplier:1.0,critical_chance:chance}));
    }

    /// CombatManager.calculateAttackVars: the original treats an aimed attack
    /// with bare hands, or an ordinary swing inside MinRange, as a shove.
    pub(super) fn attack_requests_shove(&self,scene:&Scene,zombies:&[Zombie],aim:Option<zomboid_engine::zombie::iso::vector2::Vector2>,attack:bool,weapon_type:&str)->bool {
        if !attack||self.controller.melee_active()||self.controller.stomp_active(){return false;}
        let Some(mut dir)=aim else{return false;};
        if weapon_type.is_empty()||weapon_type=="unarmed" {return true;}
        dir.normalize();
        let Some((_,_,_,_,weapon))=self.equipped_melee(scene) else{return false;};
        let (owner,targets)=self.melee_targets(scene,zombies,[dir.x,dir.y]);
        weapon.needs_close_shove(owner,&targets,self.controller.player.perk_level(weapon.skill_perk()))
    }
    pub(crate) fn init_combat_world(&mut self,scene:&Scene)->Result<(),String>{
        if self.combat.world.is_some(){return Ok(());}
        let st=scene.state.as_ref().ok_or("no native combat scene")?;
        let root=&self.equipment_root;
        let fs=ZomboidFileSystem::init(root)?;
        let mut tr=Translator::new(root);
        tr.languages.init(root);
        tr.load_files().map_err(|e|format!("combat translation: {e:?}"))?;
        let lua=std::fs::read_to_string(root.join("media/lua/shared/NPCs/MainCreationMethods.lua")).map_err(|e|e.to_string())?;
        let survivors=SurvivorFactory::from_main_creation_methods(&lua,&mut |k|tr.get_text(k,&[]))?;
        let mut groups=ActionGroups::default();
        let mut sets=AnimationSets::default();
        let anim_assets=ZombieAnimAssets{
            action_group:groups.get_action_group_rc(&fs,"zombie"),
            anim_set:sets.get_animation_set_rc(&fs,"zombie",false)?,
            crawler_action_group:groups.get_action_group_rc(&fs,"zombie-crawler"),
            crawler_anim_set:sets.get_animation_set_rc(&fs,"zombie-crawler",false)?,
            clips:self.assets.clips.clone(),motion_scale:self.assets.motion_scale,rotation_scale:self.assets.rotation_scale,
        };
        let pos=self.collision.position();
        let mut outfit_rng=OutfitRng::default();
        outfit_rng.set_seed(0x434f4d424154);
        let sandbox=self.assets.inventory_sandbox();
        // The live world must use the installed fence registry rather than
        // silently treating every original fence as non-bendable.
        let bent_fences_file=root.join("media/lua/server/Items/BentFences.lua");
        let bent_fences_source=std::fs::read_to_string(&bent_fences_file)
            .map_err(|e|format!("{}: {e}",bent_fences_file.display()))?;
        let bent_fence_tiles=Rc::new(bent_fences_source.split('"').skip(1).step_by(2)
            .map(str::to_string).collect::<std::collections::HashSet<_>>());
        let dropped_items=Rc::new(st.world.scripts.items.iter()
            .filter(|item|zomboid_engine::zombie::characters::iso_zombie_thump::DOOR_DROPS.contains(&item.full_name().as_str()))
            .map(|item|(item.full_name(),zomboid_engine::zombie::characters::iso_zombie_hit::item_model_index_count(item)))
            .collect());
        let damage_assets=original_zombie_damage_assets(root)?;
        let sandbox_bool=|name:&str|match sandbox.get(name){
            Some(Value::Boolean(value))=>Ok(*value),
            _=>Err(format!("missing original sandbox boolean {name}")),
        };
        self.combat.world=Some(ZombieWorld{
            // The live player controller owns body damage; do not create a
            // competing headless PlayerCombat instance in the zombie world.
            player_combat:None,
            rand:RandAbstract::new(Random::new(0x434f4d424154)),
            outfit_rng,lore:Lore::from_sandbox(sandbox)?,survivors,survivor_id_count:0,multiplier:1.6,raining:false,
            anim_assets:Some(anim_assets),
            sp:Some(SinglePlayerWorld{
                player:PlayerStandIn{x:pos.x,y:pos.y,z:pos.z,width:0.24,health:1.0,critical_hit:false,dead:Default::default()},
                bodies:Default::default(),could_see:false,sound_disabled:false,
                damage_assets,
                clothing_degradation:sandbox.get_int("ClothingDegradation").ok_or("missing ClothingDegradation")?,
                loaded_chunks:st.chunks.iter().map(|c|(c.wx,c.wy)).collect(),
                alias:Rc::new(st.world.alias.clone()),sprites:Rc::new(st.world.sprites.clone()),
                zombie_object_id:1,game_sounds:Some(Rc::new(st.world.scripts.game_sounds.clone())),
                blood_level:sandbox.get_int("BloodLevel").ok_or("missing BloodLevel")?,corpses:Default::default(),
                thump:Default::default(),
                thump_no_chasing:sandbox_bool("ZombieLore.ThumpNoChasing")?,
                trigger_house_alarm:sandbox_bool("ZombieLore.TriggerHouseAlarm")?,
                zombies_fence_lunge:sandbox_bool("ZombieLore.ZombiesFenceLunge")?,
                fence_thumpers_required:sandbox.get_int("ZombieLore.FenceThumpersRequired").ok_or("missing ZombieLore.FenceThumpersRequired")?,
                fence_damage_multiplier:match sandbox.get("ZombieLore.FenceDamageMultiplier"){Some(zomboid_engine::zombie::sandbox_options::Value::Double(d))=>*d as f32,_=>1.0},
                broken_fences:None,bent_fences:None,
                bent_fence_tiles:Some(bent_fence_tiles),
                crowd:Default::default(),square_zombies:Default::default(),attackers:Vec::new(),dropped_items:Some(dropped_items),
            }),
        });
        Ok(())
    }
    fn sync_combat_world(&mut self,scene:&Scene,critical:bool){
        if let Some(sp)=self.combat.world.as_mut().and_then(|w|w.sp.as_mut()){
            let pos=self.collision.position();
            sp.player.x=pos.x;sp.player.y=pos.y;sp.player.z=pos.z;sp.player.critical_hit=critical;
            sp.player.health=if self.controller.player.is_dead(){0.0}else{self.controller.player.base.health};
            sp.player.dead.set(self.controller.player.is_dead());
            if let Some(st)=scene.state.as_ref(){
                if !sp.loaded_chunks.iter().copied().eq(st.chunks.iter().map(|c|(c.wx,c.wy))){
                    sp.loaded_chunks=st.chunks.iter().map(|c|(c.wx,c.wy)).collect();
                }
                // Streaming appends sprite handles; a stale copied registry
                // cannot safely interpret a newly resident object's sprite.
                if sp.sprites.named_map.len()!=st.world.sprites.named_map.len()
                    || sp.sprites.int_map.len()!=st.world.sprites.int_map.len(){
                    sp.sprites=Rc::new(st.world.sprites.clone());
                }
            }
        }
    }
    /// The existing provisional spawn list is not the original population manager.
    /// Admit resident actors once; never let a live actor run the marker AI as well.
    pub(crate) fn init_live_zombies(&mut self,scene:&Scene,zombies:&mut[Zombie],clock:Option<&zomboid_scene::sim::GameClock>,save_dir:Option<&std::path::Path>)->Result<(),String>{
        self.init_combat_world(scene)?;
        let st=scene.state.as_ref().ok_or("missing native scene")?;
        let days=(Self::inventory_clock(clock).get_world_age_hours()/24.0).max(0.0) as i32;
        let world=self.combat.world.as_mut().ok_or("missing native world")?;
        // Renderer has no weather shader. Core default fog quality is zero.
        self.combat.climate=Some(crate::desktop_climate::init_desktop_climate(
            &self.equipment_root,st,clock,self.assets.inventory_sandbox(),save_dir,"Apocalypse",0,false,&mut world.rand)?);
        self.combat.paths=Some(crate::desktop_zombie_paths::ResidentZombiePaths::new(scene)?);
        // Independent java.lang.Math.random stream, deterministic in this local run.
        self.combat.hearing_math=Some(Random::new(0x48454152494e47));
        let saved_outfits=save_dir.map(|d|d.join("z_outfits.bin")).filter(|p|p.is_file()).map(std::fs::read).transpose().map_err(|e|e.to_string())?;
        let mut outfits=zomboid_engine::zombie::core::skinnedmodel::population::zombie_outfits::ZombieOutfits::load(&self.equipment_root,&st.world.scripts,saved_outfits.as_deref(),&mut world.rand)?;
        outfits.set_world_age_days(days as f32);
        self.combat.outfits=Some(outfits);
        let no_black=matches!(self.assets.inventory_sandbox().get("NoBlackClothes"),Some(Value::Boolean(true)));
        self.combat.live=true;
        world.sp.as_ref().ok_or("missing live zombie scene")?.thump.borrow_mut().enable_live_scene_bridge();
        self.combat.actors.resize_with(zombies.len(),||None);
        for (id,z) in zombies.iter_mut().enumerate(){
            if z.population_inactive{continue;}
            z.native_owned=true;
            z.pending_move=Some([0.0,0.0]);
            if scene.current_square(z.x,z.y,z.z as f32).is_none(){continue;}
            let mut actor=crate::desktop_zombies::prepare_live_actor_with_age(world,st,z,id,days)?;
            crate::desktop_zombies::dress_live_actor(&mut actor,world,st,self.combat.outfits.as_mut().ok_or("missing live outfit manager")?,no_black)?;
            actor.enable_live_player_attack_contacts();
            actor.enable_live_pathfinding();
            crate::desktop_zombies::sync_live_marker(&actor,z);
            self.combat.actors[id]=Some(actor);
        }
        Ok(())
    }

    pub(crate) fn fresh_world_clock(&self)->Result<zomboid_scene::sim::GameClock,String>{
        let s=self.assets.inventory_sandbox();
        let get=|n:&str|s.get_int(n).ok_or_else(||format!("missing sandbox {n}"));
        Ok(zomboid_scene::sim::GameClock{
            time:match get("StartTime")?{1=>7.0,3=>12.0,4=>14.0,5=>17.0,6=>21.0,7=>0.0,8=>2.0,9=>5.0,_=>9.0},
            year:1993+get("StartYear")?-1,
            month:u8::try_from(get("StartMonth")?-1).map_err(|e|e.to_string())?,
            day:u8::try_from(get("StartDay")?-1).map_err(|e|e.to_string())?,
            minutes_per_day:zomboid_content::sandbox::day_length_minutes(u8::try_from(get("DayLength")?).map_err(|e|e.to_string())?)
                .ok_or("unsupported DayLength")? as f32,
            effective_multiplier:1.6,nights_survived:0,
        })
    }

    pub(crate) fn resident_visual_actor(&self,id:usize)->Option<&IsoZombie>{
        if !self.combat.live{return None;}
        self.combat.actors.get(id)?.as_ref().filter(|a|!a.sp.died_body&&!a.sp.population_virtualization_pending)
    }

    pub(crate) fn live_zombie_actors(&self)->impl Iterator<Item=(usize,&IsoZombie)>{
        self.combat.actors.iter().enumerate().filter(move |_|self.combat.live)
            .filter_map(|(i,a)|a.as_ref().map(|a|(i,a)))
    }

    /// A population slot is stable while referenced by combat. Avoid reusing
    /// an evicted slot during an outstanding player attack or hit animation.
    pub(crate) fn population_actor_slot(&self,zombies:&[Zombie])->usize{
        if self.controller.hit_reaction_active()||self.controller.melee_active()||self.controller.stomp_active()||self.controller.firearm_active()||self.combat.thump_waiting{return zombies.len();}
        zombies.iter().enumerate().find(|(id,z)|z.population_inactive&&self.combat.actors.get(*id).is_none_or(Option::is_none))
            .map_or(zombies.len(),|(id,_)|id)
    }

    /// Install an already-constructed original actor (including indoor room
    /// allocation) in the foreground's stable marker/actor slot table.
    pub(crate) fn insert_population_actor(&mut self,zombies:&mut Vec<Zombie>,mut actor:IsoZombie)->Result<usize,String>{
        if !self.combat.live{return Err("native population requires initialized live combat".into());}
        let id=self.population_actor_slot(zombies);
        if id>=self.combat.actors.len(){self.combat.actors.resize_with(id+1,||None);}
        if self.combat.actors[id].is_some(){return Err("population actor slot already occupied".into());}
        let m=&actor.character.moving;
        let dir=actor.character.forward_direction;
        let mut marker=Zombie::new(m.x,m.y,m.z.floor() as i32,dir.y.atan2(dir.x));
        marker.native_owned=true;
        actor.sp.population_managed=true;
        crate::desktop_zombies::sync_live_marker(&actor,&mut marker);
        marker.native_pushable=!actor.is_prone();
        if id==zombies.len(){zombies.push(marker);}else{zombies[id]=marker;}
        self.combat.hearing.remove(&id);
        self.combat.suspended.remove(&id);
        self.combat.actors[id]=Some(actor);
        Ok(id)
    }

    /// ZombiePopulationManager.addZombieStanding/addZombieMoving. The host
    /// performs persistent-ID, player-spawn and new-chunk admission before
    /// invoking this constructor. Native unsupported states fail explicitly.
    pub(crate) fn admit_population_actor(&mut self,scene:&Scene,zombies:&mut Vec<Zombie>,record:&zomboid_engine::native::population_bridge::SpawnRecord,clock:Option<&zomboid_scene::sim::GameClock>)->Result<usize,String>{
        use zomboid_engine::zombie::{characters::iso_zombie_sp::SpRead,iso::{iso_directions::IsoDirections,iso_grid_square::GetSquare,sprite_details::iso_flag_type::IsoFlagType as F}};
        if !self.combat.live{return Err("native population requires initialized live combat".into());}
        if ![record.x,record.y,record.z].into_iter().all(f32::is_finite)||record.direction>=8{return Err("invalid native population position/direction".into());}
        if record.state & !63 !=0{return Err(format!("unknown native zombie state bits: {}",record.state));}
        if record.state & 8 !=0{return Err("native fake-dead zombie admission not ported".into());}
        if record.state & 32 !=0{return Err("native grapple-only zombie admission not ported".into());}
        let st=scene.state.as_ref().ok_or("missing native population scene")?;
        let square=[record.x.floor() as i32,record.y.floor() as i32,record.z.floor() as i32];
        let [x,y,z]=square;
        let sq=st.get_grid_square(x,y,z).ok_or("native population square is not resident")?;
        if !sq.treat_as_solid_floor(&st.world.alias){return Err("native population square has no solid floor".into());}
        let slot=self.population_actor_slot(zombies);
        let days=(Self::inventory_clock(clock).get_world_age_hours()/24.0).max(0.0) as i32;
        let toughness=self.assets.inventory_sandbox().get_int("ZombieLore.Toughness").ok_or("missing ZombieLore.Toughness")?;
        let no_black=matches!(self.assets.inventory_sandbox().get("NoBlackClothes"),Some(Value::Boolean(true)));
        self.sync_combat_world(scene,false);
        let world=self.combat.world.as_mut().ok_or("missing native combat world")?;
        let moving=record.path_target_x!=i32::MIN;
        let mut sit=None;
        if !moving && record.state & 2 ==0 && world.rand.next(3)==0{
            // Java scans this exact 6x6 range, in x-major order, before
            // createRealZombieAlways, requiring an outdoor, unoccupied wall.
            'candidate:for dx in -3..3{for dy in -3..3{
                let (sx,sy)=(x+dx,y+dy);
                let Some(wall)=st.get_grid_square(sx,sy,z)else{continue;};
                let occupied=zombies.iter().any(|m|!m.population_inactive&&!m.combat_dead&&m.z==z&&m.x.floor() as i32==sx&&m.y.floor() as i32==sy);
                let p=self.collision.position();
                let occupied=occupied||(p.z.floor() as i32==z&&p.x.floor() as i32==sx&&p.y.floor() as i32==sy);
                if !wall.is_free(true,occupied)||wall.room_id!=-1{continue;}
                let north=wall.has(F::WallN)||wall.has(F::WallNW);
                let west=wall.has(F::WallW)||wall.has(F::WallNW);
                let east=st.get_grid_square(sx+1,sy,z).is_some_and(|s|s.has(F::WallW)||s.has(F::WallNW));
                let south=st.get_grid_square(sx,sy+1,z).is_some_and(|s|s.has(F::WallN)||s.has(F::WallNW));
                let wall_type=i32::from(north)|2*i32::from(south)|4*i32::from(west)|8*i32::from(east);
                if wall_type!=0&&!zomboid_engine::zombie::pathfind::line_clear_collide_main::is_not_clear_old(st,&st.world.alias,record.x,record.y,sx as f32+0.5,sy as f32+0.5,z,2)?{
                    sit=Some(([sx,sy,z],wall_type));
                    break 'candidate;
                }
            }}
        }
        // VirtualZombieManager.createZombieOutsideWorld draws the one-element choice.
        let _=world.rand.next(1);
        let mut actor=crate::desktop_zombies::construct_population_actor(world,st,self.combat.outfits.as_mut().ok_or("missing live outfit manager")?,sit.map_or(square,|(p,_)|p),IsoDirections::from_index(i32::from(record.direction)),record.descriptor_id,slot,days,toughness,no_black)?;
        if let Some(([sx,sy,sz],wall_type))=sit{
            actor.place(sx as f32+0.5,sy as f32+0.5,sz as f32);
            actor.sp.sit_against_wall=true;
            let dirs=sitting_directions(wall_type);
            let dir=dirs[world.rand.next(dirs.len() as i32) as usize];
            actor.character.set_forward_iso_direction(dir)?;
            let forward=actor.character.forward_direction;
            actor.sp.anim_player.get_or_insert_with(Default::default).set_target_and_current_direction(forward.x,forward.y);
        }else{
            actor.place(record.x,record.y,z as f32);
        }
        if record.state & 2 !=0{
            actor.crawling=true;
            actor.sp.can_walk=record.state & 4 !=0;
            actor.on_floor=true;
            actor.sp.fall_on_front=true;
            actor.walk_variant="ZombieWalk".into();
            actor.do_zombie_stats(world)?;
        }
        if record.state & 1 !=0{actor.can_crawl_under_vehicle=record.state & 16 !=0;}
        if moving&&((record.path_target_x as f32-record.x).abs()>1.0||(record.path_target_y as f32-record.y).abs()>1.0){
            if record.path_target_y==i32::MIN{return Err("invalid native moving target".into());}
            actor.allow_repath_delay=-1.0;
            let sp=world.sp.as_ref().ok_or("missing native path world")?;
            actor.path_to_location(record.path_target_x,record.path_target_y,0,&SpRead::new(st,sp))?;
        }
        self.insert_population_actor(zombies,actor)
    }

    /// ZombieStateFlags.intFromZombie and removeChunkFromWorld. The caller
    /// supplies native persistent identity and clears path targets for indoor
    /// rooms when unloading (the metadata survives chunk eviction).
    pub(crate) fn export_population_actor(&self,id:usize,persistent_id:i32)->Result<zomboid_engine::native::population_bridge::SpawnRecord,String>{
        let actor=self.combat.actors.get(id).and_then(Option::as_ref).ok_or("missing population actor")?;
        let m=&actor.character.moving;
        let descriptor_id=actor.sp.live_outfit.as_ref().ok_or("missing population persistent outfit")?.persistent_id;
        let state=1|if actor.crawling{2}else{0}|if actor.sp.can_walk{4}else{0}|if actor.can_crawl_under_vehicle{16}else{0};
        let (path_target_x,path_target_y)=if m.z.floor()==0.0&&matches!(actor.current_state,Some(ZombieState::WalkToward|ZombieState::PathFind)){
            (actor.path.target_x.floor() as i32,actor.path.target_y.floor() as i32)
        }else{(i32::MIN,i32::MIN)};
        Ok(zomboid_engine::native::population_bridge::SpawnRecord{x:m.x,y:m.y,z:m.z,direction:actor.character.forward_iso_direction().ordinal() as u8,descriptor_id,state,path_target_x,path_target_y,persistent_id})
    }

    pub(crate) fn population_actor_chunk(&self,id:usize)->Result<(i32,i32),String>{
        let actor=self.combat.actors.get(id).and_then(Option::as_ref).ok_or("missing population actor")?;
        actor.sp.live_outfit.as_ref().ok_or("missing population persistent outfit")?;
        let m=&actor.character.moving;
        Ok(((m.x.floor() as i32).div_euclid(8),(m.y.floor() as i32).div_euclid(8)))
    }

    pub(crate) fn population_actor_dead(&self,id:usize)->Result<bool,String>{
        Ok(self.combat.actors.get(id).and_then(Option::as_ref).ok_or("missing population actor")?.is_dead())
    }

    pub(crate) fn population_virtualization_pending(&self,id:usize)->bool{
        self.combat.actors.get(id).and_then(Option::as_ref).is_some_and(|a|a.sp.population_virtualization_pending)
    }

    /// Actual indoor room triggers share the combat world's Rand stream. The
    /// constructor borrows that same stream at the exact selection point,
    /// then gives it back for the Java final-position draws.
    pub(crate) fn populate_indoor(&mut self,scene:&mut Scene,zombies:&mut Vec<Zombie>,clock:Option<&zomboid_scene::sim::GameClock>,lifecycle:&mut zomboid_scene::scene::population::PopulationLifecycle)->Result<Vec<usize>,String>{
        use zomboid_scene::scene::population::PopulationRules;
        if !self.combat.live{return Err("indoor population requires initialized live combat".into());}
        self.sync_combat_world(scene,false);
        let pos=self.collision.position();
        let player_square=[pos.x.floor() as i32,pos.y.floor() as i32,pos.z.floor() as i32];
        let days=(Self::inventory_clock(clock).get_world_age_hours()/24.0).max(0.0) as i32;
        let sandbox=self.assets.inventory_sandbox();
        let toughness=sandbox.get_int("ZombieLore.Toughness").ok_or("missing ZombieLore.Toughness")?;
        let count=sandbox.get_int("Zombies").ok_or("missing sandbox Zombies")?;
        let no_black=matches!(sandbox.get("NoBlackClothes"),Some(Value::Boolean(true)));
        let rules=PopulationRules{zombies_disabled:count==6,client:false,last_stand:false,tutorial:false,zombies:count};
        let st=scene.state.as_mut().ok_or("missing native indoor scene")?;
        let world=self.combat.world.as_mut().ok_or("missing combat world")?;
        let outfits=self.combat.outfits.as_mut().ok_or("missing live outfit manager")?;
        // The empty events and unknown bit provider are deliberate: only the
        // real current-building FBO trigger and chunk lifecycle are available.
        lifecycle.observe(st,player_square,[],rules);
        let mut rand=std::mem::replace(&mut world.rand,RandAbstract::new(Random::new(0)));
        let mut next_slot=zombies.len();
        let update=lifecycle.process_with_scene(st,rules,&mut rand,|_|None,|st,rand,square,dir|{
            std::mem::swap(&mut world.rand,rand);
            let result=crate::desktop_zombies::construct_indoor_population_actor(world,st,outfits,square,dir,next_slot,days,toughness,no_black);
            std::mem::swap(&mut world.rand,rand);
            if result.is_ok(){next_slot+=1;}
            result.map(Some)
        });
        world.rand=rand;
        for err in update.errors{log::warn!("native indoor population: {err}");}
        let mut admitted=Vec::with_capacity(update.spawned.len());
        for mut spawned in update.spawned{
            spawned.actor.place(spawned.position[0],spawned.position[1],spawned.position[2]);
            admitted.push(self.insert_population_actor(zombies,spawned.actor)?);
        }
        Ok(admitted)
    }

    /// Retire the real object without shifting any actor index. The host
    /// returns the live record to PZPopMan, or releases a dead persistent ID,
    /// before calling this. Pending path results are request-ID matched.
    pub(crate) fn evict_population_actor(&mut self,zombies:&mut[Zombie],id:usize)->Result<(),String>{
        let marker=zombies.get_mut(id).ok_or("missing population marker")?;
        let slot=self.combat.actors.get_mut(id).ok_or("missing population actor slot")?;
        if slot.take().is_none(){return Err("population actor already evicted".into());}
        self.combat.hearing.remove(&id);
        self.combat.suspended.remove(&id);
        marker.population_inactive=true;
        marker.native_owned=true;
        marker.native_pushable=false;
        marker.combat_reacting=false;
        marker.pending_move=Some([0.0,0.0]);
        Ok(())
    }

    /// An engine-authoritative thump batch must be applied on the actual
    /// resident scene, never on the render-only marker or a second AI world.
    /// Taking the batch does not release its publication barrier.
    pub(crate) fn take_zombie_thump_batch(&mut self)->Option<LiveThumpBatch>{
        let batch=self.combat.thump_batch.take()?;
        self.combat.thump_inflight=Some(batch.clone());
        Some(batch)
    }

    /// Only call after the exact native scene mutation was committed, or
    /// after its FIFO stream snapshot was accepted by the foreground scene.
    pub(crate) fn acknowledge_zombie_thump(&mut self)->Result<(),String>{
        if !self.combat.thump_waiting {return Err("unexpected zombie thump publication acknowledgement".into());}
        if self.combat.thump_batch.is_some(){return Err("zombie thump batch not submitted".into());}
        let batch=self.combat.thump_inflight.take().ok_or("no inflight native thump batch")?;
        // Removing wooden barricades shifts neighboring ordinal handles.
        // The actor keeps the same original object reference after rebase.
        for actor in self.combat.actors.iter_mut().flatten(){actor.rebase_live_thump_target(&batch);}
        self.combat.thump_waiting=false;
        Ok(())
    }

    pub(crate) fn zombie_renderers(&self,root:&std::path::Path)->Result<crate::desktop_zombies::ZombieRenderers,String>{
        crate::desktop_zombies::ZombieRenderers::new(root,self.assets.clips.clone())
    }

    pub(super) fn target_has_target(&self,id:usize,diagnostic:bool)->bool{
        if self.combat.live{self.combat.actors.get(id).and_then(Option::as_ref).is_some_and(|a|a.sp.target)}else{diagnostic}
    }

    // The admitted live worn items are clean glasses/nose accessories, with
    // no scratch/bite coverage. Do not treat unknown armor as bare skin.
    fn ordinary_wound_clothing(&self)->bool{
        let inv=&self.controller.player.inventory;
        inv.equipment().worn().iter().all(|w|inv.items().get(w.item).is_some_and(|i|
            i.clothing().is_some_and(|c|c.bite_defense==0.0&&c.scratch_defense==0.0&&c.blood_level==0.0&&c.dirtiness==0.0)))
    }

    fn wound_facts(&self,time:PlayerFrameTime)->LiveWoundFacts{
        let p=&self.controller.player;
        let s=self.assets.inventory_sandbox();
        let effects=self.combat.wound_effects;
        LiveWoundFacts{multiplier:time.multiplier,thirty_fps_multiplier:time.thirty_fps_multiplier,
            lock_fps:1.0/time.real_seconds,hours_survived:self.combat.hours_survived,
            mortality:s.get_int("ZombieLore.Mortality").unwrap_or(5),
            injury_severity:s.get_int("InjurySeverity").unwrap_or(2),
            resilient:p.has_trait("Resilient"),prone_to_illness:p.has_trait("ProneToIllness"),
            asleep:p.asleep,current_square:p.current_square.is_some(),
            reduce_infection_power:effects.map_or(0.0,|o|o.reduce_infection_power),
            pain_effect:effects.map_or(0.0,|o|o.pain_effect),..Default::default()}
    }

    pub(super) fn prepare_live_wounds(&mut self,time:PlayerFrameTime){
        if !self.combat.live||self.controller.player.is_dead(){return;}
        // GameTime.update: local player's survival hours accumulate by the
        // actual game-day duration, independent of world age.
        let minutes=30.0/time.delta_minutes_per_day;
        self.combat.hours_survived+=(1.0/minutes/60.0*time.multiplier/2.0) as f64;
        if self.ordinary_wound_clothing(){
            self.controller.set_live_wound_facts(self.wound_facts(time));
        }
    }

    pub(super) fn finish_live_wounds(&mut self){
        if let Some(o)=self.controller.take_live_wound_outcome(){self.combat.wound_effects=Some(o);}
    }

    pub(super) fn apply_native_separation(&mut self,scene:&Scene,zombies:&mut[Zombie]){
        if !self.combat.live{return;}
        for (id,z) in zombies.iter_mut().enumerate(){
            if z.population_inactive||!z.native_owned||!z.native_pushable||z.combat_dead{continue;}
            let Some([dx,dy])=z.pending_move.take()else{continue;};
            if dx==0.0&&dy==0.0{continue;}
            let Some(actor)=self.combat.actors.get_mut(id).and_then(Option::as_mut)else{continue;};
            let mut m=Mover{x:z.x,y:z.y,z:z.z as f32};
            scene.move_character(&mut m,dx,dy);
            if let Some(sq)=scene.current_square(m.x,m.y,m.z){
                actor.place(m.x,m.y,m.z);
                actor.sp.current=Some(sq);
                crate::desktop_zombies::sync_live_marker(actor,z);
            }
        }
    }

    pub(super) fn finish_zombie_reaction_contacts(&mut self,zombies:&mut[Zombie]){
        for c in self.controller.take_hit_reaction_contacts(){
            let Some(actor)=self.combat.actors.get_mut(c.attacker).and_then(Option::as_mut)else{continue;};
            if actor.is_dead(){continue;}
            // PlayerHitReactionState.animEvent, targeting attackedBy.
            match c.kind{
                PlayerHitReactionContactKind::PushAwayZombie=>{actor.sp.hit_force=0.03;actor.sp.stagger_back=true;},
                PlayerHitReactionContactKind::Defend=>actor.sp.hit_reaction="BiteDefended".into(),
            }
            if let Some(z)=zombies.get_mut(c.attacker){crate::desktop_zombies::sync_live_marker(actor,z);}
        }
    }

    fn surrounding_attackers(&self,include_crawlers:bool)->i32{
        let p=self.collision.position();
        self.combat.actors.iter().flatten().filter(|a|{
            let m=&a.character.moving;
            a.sp.target&&!a.is_dead()&&matches!(a.current_state,Some(ZombieState::Attack|ZombieState::Lunge))
                &&(include_crawlers||!a.crawling)&&m.z.floor()==p.z.floor()
                &&(m.x-p.x).powi(2)+(m.y-p.y).powi(2)<0.80999994
        }).count() as i32
    }

    fn receive_zombie_contact(&mut self,scene:&Scene,id:usize,c:zomboid_engine::zombie::ai::states::attack_state::ZombieAttackContact,defense:bool,time:PlayerFrameTime)->Result<(),String>{
        let pos=self.collision.position();
        let p=&self.controller.player;
        let forward=p.base.forward_direction;
        let side=zombie_attack::attack_side([pos.x,pos.y],[forward.x,forward.y],[c.position[0],c.position[1]]);
        let behind={
            let mut d=zomboid_engine::zombie::iso::vector2::Vector2::new(pos.x-c.position[0],pos.y-c.position[1]);
            d.normalize();d.x*forward.x+d.y*forward.y>0.6
        };
        let skill=self.equipped_melee(scene).map_or(0,|(_,_,_,_,w)|p.perk_level(w.skill_perk()));
        let attackers=self.surrounding_attackers(false);
        let sb=self.assets.inventory_sandbox();
        let strength=sb.get_int("ZombieLore.Strength").ok_or("missing ZombieLore.Strength")?;
        let moodle=|m|p.moodles.get_moodle_level(m);
        if defense{
            let facts=ZombieDefenseFacts{side,crawling:c.crawling,surrounding_attackers:attackers,knife_death:false,
                weapon_level:skill,fitness:p.perk_level("Fitness"),strength:p.perk_level("Strength"),
                endurance:moodle(MoodleType::Endurance),heavy_load:moodle(MoodleType::HeavyLoad),
                tired:moodle(MoodleType::Tired),drunk:moodle(MoodleType::Drunk),lore_strength:strength};
            if zombie_attack::test_zombie_defense(&mut self.rng,facts)&&c.reaction=="Bite"{
                self.controller.request_hit_reaction(id,PlayerHitReaction::BiteDefended,behind)?;
            }
            return Ok(());
        }
        if !self.ordinary_wound_clothing(){return Err("native zombie damage: unsupported clothing coverage".into());}
        let facts=ZombieContactFacts{player_position:[pos.x,pos.y,pos.z],zombie_position:c.position,side,
            crawling:c.crawling,player_dead:p.is_dead(),player_on_floor:p.on_floor,
            attack_type_active:self.controller.melee_active(),aim_at_floor:self.controller.stomp_active(),
            do_shove:self.controller.shove_active(),blocked:!scene.ordinary_shove_path(pos,Mover{x:c.position[0],y:c.position[1],z:c.position[2]})};
        if !zombie_attack::attack_contact_admitted(&mut self.rng,facts){return Ok(());}
        let reaction=match (c.reaction.as_str(),side){
            ("Bite",AttackSide::Left)=>PlayerHitReaction::BiteRight,
            ("Bite",AttackSide::Right)=>PlayerHitReaction::BiteLeft,
            ("Bite",_)=>PlayerHitReaction::Bite,
            ("CrawlerBite",AttackSide::Left)=>PlayerHitReaction::CrawlerBiteRight,
            ("CrawlerBite",AttackSide::Right)=>PlayerHitReaction::CrawlerBiteLeft,
            ("CrawlerBite",_)=>PlayerHitReaction::CrawlerBite,
            _=>return Err(format!("unsupported zombie attack reaction {:?}",c.reaction)),
        };
        let drag_down_attackers=self.surrounding_attackers(matches!(sb.get("ZombieLore.ZombiesCrawlersDragDown"),Some(Value::Boolean(true))));
        let facts=ZombieAttackFacts{side,weapon_level:skill,surrounding_attackers:attackers,drag_down_attackers,
            lore_strength:strength,rear_vulnerability:sb.get_int("RearVulnerability").ok_or("missing RearVulnerability")?,
            drag_down_enabled:matches!(sb.get("ZombieLore.ZombiesDragDown"),Some(Value::Boolean(true))),
            thick_skinned:p.has_trait("ThickSkinned"),thin_skinned:p.has_trait("ThinSkinned"),
            fast_healer:p.has_trait("FastHealer"),slow_healer:p.has_trait("SlowHealer"),crawling:c.crawling,inactive:c.inactive,
            body_sandbox:BodySandbox{transmission:sb.get_int("ZombieLore.Transmission").ok_or("missing Transmission")?,
                mortality:sb.get_int("ZombieLore.Mortality").ok_or("missing Mortality")?,
                injury_severity:sb.get_int("InjurySeverity").ok_or("missing InjurySeverity")?},
            ..Default::default()};
        // The target's actual graph is admitted before mutating the body.
        self.controller.request_hit_reaction(id,reaction,behind)?;
        let wound=self.wound_facts(time);
        let p=&mut self.controller.player;
        let out=p.body_damage.apply_zombie_attack(&mut p.stats,&mut self.rng,facts)?;
        let updated=p.body_damage.tick_live_wounds(&mut p.stats,&p.moodles,&mut self.rng,wound)?;
        self.combat.wound_effects=Some(updated);
        if let Some(actor)=self.combat.actors.get_mut(id).and_then(Option::as_mut){
            actor.sp.attack_did_damage=out.attack_did_damage;
            actor.sp.hit_dir=zomboid_engine::zombie::iso::vector2::Vector2::new(c.position[0]-pos.x,c.position[1]-pos.y);
            actor.sp.hit_dir.normalize();
        }
        log::info!("native zombie {id} contact: {:?}, part={:?}, damage={}, health={}",out.kind,out.part,out.damage,p.body_damage.overall_body_health);
        if updated.dead{p.base.health=0.0;}
        if out.drag_down{self.controller.request_zombie_drag_down(id,behind)?;}
        Ok(())
    }

    /// IsoZombie.Hit / IsoGameCharacter.Hit: ordinary standing shove sets
    /// ignoreDamage and multiplies the range delta by 1.5. Use the same
    /// native actor and reaction graph as a weapon hit, including knockdown.
    pub(super) fn resolve_native_shove(&mut self,scene:&Scene,marker:&mut Zombie,owner:ShoveOwner,target:ShoveTarget,split:f32,critical:bool)->Result<f32,String>{
        if marker.population_inactive{return Ok(0.0);}
        self.init_combat_world(scene)?;
        self.sync_combat_world(scene,critical);
        let st=scene.state.as_ref().ok_or("no native combat scene")?;
        let bare=st.world.scripts.items.iter().find(|i|i.module=="Base"&&i.name=="BareHands").ok_or("missing Base.BareHands")?;
        let weapon=HitWeapon::from_item(bare)?;
        let id=target.id;
        if self.combat.actors.len()<=id{self.combat.actors.resize_with(id+1,||None);}
        let world=self.combat.world.as_mut().ok_or("missing combat world")?;
        let slot=&mut self.combat.actors[id];
        if let Some(sp)=world.sp.as_mut(){sp.zombie_object_id=(id+1) as i32;}
        // Diagnostic traces can replace a marker with a fresh Zombie at the
        // same index. Do not transfer the old actor's health/fall state.
        if slot.is_none()||(!marker.native_owned&&marker.combat_health.is_none()){*slot=Some(IsoZombie::new(world)?);}
        let actor=slot.as_mut().ok_or("missing native shove actor")?;
        if !marker.native_owned{
            actor.place(marker.x,marker.y,marker.z as f32);
            actor.sp.current=Some((marker.x.floor() as i32,marker.y.floor() as i32,marker.z));
            actor.character.set_forward_direction(marker.heading.cos(),marker.heading.sin())?;
        }
        if actor.current_state.is_none(){actor.tick_sp(world,st)?;}
        let p=&self.controller.player;
        let mods=HitModifiers{ignore_damage:true,mod_delta:player_combat::shove_range_delta(owner,self.shove_weapon,&target)*1.5,
            wielder:HitWielder{shoving_mod:player_combat::strength_modifier(p.perk_level("Strength")),endurance:p.stats.get(CharacterStat::Endurance),
                strong:p.has_trait("Strong"),weak:p.has_trait("Weak"),weapon_level:0,both_hands:false,forward:(owner.forward[0],owner.forward[1])},..Default::default()};
        let damage=actor.hit_live_sp(world,st,&weapon,split,mods)?;
        marker.combat_health=Some(actor.character.health);
        marker.combat_prone=if marker.native_owned{actor.is_prone()}else{actor.on_floor||actor.sp.knocked_down};
        marker.combat_dead=actor.is_dead();
        marker.combat_reacting=true;
        marker.pending_move=Some([0.0,0.0]);
        Ok(damage)
    }
    pub(super) fn resolve_melee_contact(&mut self,scene:&Scene,zombies:&mut[Zombie],contact:MeleeContact)->Result<(),String>{
        let Some((item,native_id,weight,both_hands,weapon))=self.equipped_melee(scene) else{return Ok(());};
        if item!=contact.item||native_id!=contact.native_id{return Ok(());}
        let dir=self.controller.player.base.forward_direction;
        let (owner,targets)=self.melee_targets(scene,zombies,[dir.x,dir.y]);
        let p=&mut self.controller.player;
        let skill=p.perk_level(weapon.skill_perk());
        let blunt=skill;
        let fitness=p.perk_level("Fitness");
        let asthmatic=if p.has_trait("Asthmatic"){1.2}else{1.0};
        p.stats.remove(CharacterStat::Endurance,weapon.endurance_cost(weight,fitness,blunt,both_hands,true)*asthmatic);
        let multihit=matches!(self.assets.inventory_sandbox().get("MultiHitZombies"),Some(Value::Boolean(true)));
        let (hits,floor_bone)=if let Some(id)=contact.floor_target{
            let Some(hit)=weapon.select_prone(owner,&targets.iter().copied().filter(|t|t.id==id).collect::<Vec<_>>(),skill)else{return Ok(());};
            let Some(bones)=self.stomp_bones(id)?else{return Ok(());};
            let Some(bone)=player_combat::floor_weapon_bone_hit(owner,bones,weapon.weapon_length+0.5)else{return Ok(());};
            (vec![hit],Some(bone))
        }else{(weapon.select(owner,&targets,blunt,multihit),None)};
        if hits.is_empty(){return Ok(());}
        self.init_combat_world(scene)?;
        self.sync_combat_world(scene,contact.critical);
        let st=scene.state.as_ref().ok_or("no native combat scene")?;
        let severity=self.assets.inventory_sandbox().get_int("InjurySeverity").ok_or("missing InjurySeverity")?;
        for (hit_index,hit) in hits.iter().enumerate(){
            let target=targets.iter().find(|t|t.id==hit.id).ok_or("melee target lost")?;
            let marker=&mut zombies[hit.id];
            if self.combat.actors.len()<=hit.id{self.combat.actors.resize_with(hit.id+1,||None);}
            let world=self.combat.world.as_mut().ok_or("missing combat world")?;
            let slot=&mut self.combat.actors[hit.id];
            if let Some(sp)=world.sp.as_mut(){sp.zombie_object_id=(hit.id+1) as i32;}
            if slot.is_none()||(!marker.native_owned&&marker.combat_health.is_none()){*slot=Some(IsoZombie::new(world)?);}
            let actor=slot.as_mut().ok_or("missing native melee actor")?;
            if !marker.native_owned{
                actor.place(marker.x,marker.y,marker.z as f32);
                actor.sp.current=Some((marker.x.floor() as i32,marker.y.floor() as i32,marker.z));
                actor.character.set_forward_direction(marker.heading.cos(),marker.heading.sin())?;
            }
            if actor.current_state.is_none(){actor.tick_sp(world,st)?;}
            let p=&mut self.controller.player;
            let moodle=|m|p.moodles.get_moodle_level(m);
            let _hit_roll=self.rng.next(100);
            let rolled_damage=self.rng.next_float(weapon.damage.0,weapon.damage.1);
            let sound_pos=owner.position.map(|v|v as i32);
            let hearing=world.lore.hearing;
            self.combat.sounds.add_player_sound(1,sound_pos,8,8,hearing);
            let extra=if self.rng.next(3)!=0{if self.rng.next(7)==0{16}else{0}}else{10};
            if extra>0{self.combat.sounds.add_player_sound(1,sound_pos,extra,extra,hearing);}
            let floor=match floor_bone{Some(0)=>Some(FloorHit::Head(self.rng.next(3)+1)),Some(1)=>Some(FloorHit::Body),Some(_)=>Some(FloorHit::Legs),None=>None};
            let part=match floor{Some(FloorHit::Head(_))=>self.rng.next_range(8,10),Some(FloorHit::Legs)=>self.rng.next_range(10,17),_=>self.rng.next_range(0,10)} as usize;
            let defense=Self::native_target_defense(actor,&st.world.scripts,self.assets.inventory_sandbox(),part,false)?;
            let split=weapon.damage_split(ShoveDamageInput{
                rolled_damage,strength:p.perk_level("Strength"),
                arms_pain:p.body_damage.body_parts.iter().take(6).map(|b|b.get_pain(severity)).sum(),
                trait_damage_modifier:[("Underweight",0.8),("Very Underweight",0.6),("Emaciated",0.4)].into_iter().filter(|(n,_)|p.has_trait(n)).map(|(_,v)|v).product(),
                panic_level:moodle(MoodleType::Panic),stress_level:moodle(MoodleType::Stress),endurance_level:moodle(MoodleType::Endurance),
                tired_level:moodle(MoodleType::Tired),total_defense:defense,
            },blunt,both_hands,hit_index)*match floor{Some(FloorHit::Head(_))=>3.0,Some(FloorHit::Legs)=>0.05,_=>1.0};
            let before=actor.character.health;
            let modifiers=HitModifiers{floor_stomp:floor,floor_weapon_attack:floor.is_some(),mod_delta:weapon.range_delta(owner,target,blunt),wielder:HitWielder{
                shoving_mod:player_combat::strength_modifier(p.perk_level("Strength")),endurance:p.stats.get(CharacterStat::Endurance),
                strong:p.has_trait("Strong"),weak:p.has_trait("Weak"),weapon_level:skill,both_hands,forward:(dir.x,dir.y),
            },..Default::default()};
            // The native oracle's ordinary stagger reaction is used here;
            // the full named animation hit-reaction graph is not ported.
            let damage=actor.hit_live_sp(world,st,&weapon.hit,split,modifiers)?;
            marker.combat_health=Some(actor.character.health);
            marker.combat_prone=if marker.native_owned{actor.is_prone()}else{actor.on_floor||actor.sp.knocked_down};
            marker.combat_dead=actor.is_dead();
            marker.combat_reacting=true;
            marker.pending_move=Some([0.0,0.0]);
            let ratio=if damage<=0.0{1.0}else{(damage.min(actor.character.health)/weapon.damage.1.max(f32::EPSILON)).clamp(0.0,1.0)};
            p.stats.remove(CharacterStat::Endurance,weapon.endurance_cost(weight,fitness,blunt,both_hands,false)*ratio);
            // XpUpdate.onWeaponHitXp: the original receives damageSplit,
            // not the post-reduction health delta. RangeFalloff awards once.
            if !weapon.range_falloff || hit_index == 0 {
                Self::award_native_hit_xp(p,self.assets.inventory_sandbox(),&weapon.hit,split,hits.len() as i32)?;
            }
            // Original processMaintenanceCheck follows OnWeaponHitXp.
            let script=&st.world.scripts.items[p.inventory.items()[item].script];
            let maintenance=p.perk_level("Maintenance");
            let mut level=-1;
            if weapon.hit.is_of_category("axe"){level=p.perk_level("Axe");}
            for (cat,perk) in [("spear","Spear"),("smallblade","SmallBlade"),("longblade","LongBlade"),("blunt","Blunt"),("smallblunt","SmallBlunt")]{
                if weapon.hit.is_of_category(cat){level+=p.perk_level(perk);}
            }
            if level==-1{level=0;}
            p.inventory.melee_damage_check(item,native_id,script,maintenance,level.min(10),1.0,&mut self.rng)?;
            if self.rng.next_bool(2)&&(!weapon.hit.two_hand_weapon||both_hands||!self.rng.next_bool(3))
                &&!script.tags.iter().any(|t|t.namespace=="base"&&t.path=="nomaintenancexp"){
                let chance=match script.get("conditionLowerChance"){Some(zomboid_engine::zombie::scripting::item::Value::I32(n))=>*n,_=>return Err("missing maintenance chance".into())};
                let amount=if chance>10{20.0/chance as f32}else{2.0};
                p.award_combat_xp("Maintenance",amount,self.assets.inventory_sandbox())?;
            }
            if actor.is_dead(){p.stats.remove(CharacterStat::Stress,0.02);}
            log::info!("melee {} -> zombie {}: health {:.3} -> {:.3}, critical={}, requested reaction={}",weapon.hit.full_name,hit.id,before,actor.character.health,contact.critical,contact.reaction);
        }
        Ok(())
    }
    /// Direct body-collider firearm hit with the original non-ragdoll reaction branch.
    pub(super) fn resolve_native_firearm_hit(&mut self,scene:&Scene,zombies:&mut[Zombie],id:usize,part:u8,
        shot:zomboid_engine::zombie::characters::player_firearm_hit::PistolShot,
        script:&zomboid_engine::zombie::scripting::item::Item,aiming_delay:f32)->Result<bool,String>{
        use zomboid_engine::zombie::{characters::player_firearm_hit::{self as firearm_hit,ShotFacts},
            scripting::item::Value as ItemValue,iso::weather::climate_manager::FLOAT_WIND_INTENSITY};
        let st=scene.state.as_ref().ok_or("no native firearm scene")?;
        let Some(actor)=self.combat.actors.get(id).and_then(Option::as_ref)else{return Ok(false);};
        if actor.is_dead()||self.combat.suspended.contains(&id){return Ok(false);}
        let p=&self.controller.player;
        let pos=self.collision.position();
        let target=&actor.character.moving;
        let sandbox=self.assets.inventory_sandbox();
        let double=|name:&str|match sandbox.get(name){Some(Value::Double(v))=>Ok(*v as f32),_=>Err(format!("missing {name}"))};
        let severity=sandbox.get_int("InjurySeverity").ok_or("missing InjurySeverity")?;
        let moodle=|m|p.moodles.get_moodle_level(m);
        let mut vision=1.0;let mut visual_aid=false;
        for worn in p.inventory.equipment().worn(){
            if let Some(i)=p.inventory.items().get(worn.item).and_then(|i|st.world.scripts.items.get(i.script)){
                if let Some(ItemValue::F32(v))=i.get("visionModifier"){if *v>0.0{vision/=v;}}
                visual_aid|=matches!(i.get("visualAid"),Some(ItemValue::Bool(true)));
            }
        }
        let (wind,rain,fog)=self.combat.climate.as_ref().map_or((0.0,0.0,0.0),|c|{
            let sight=c.sight();
            (c.manager.get_climate_float(FLOAT_WIND_INTENSITY).get_final_value(),sight.rain,sight.fog)
        });
        let facts=ShotFacts{aiming:p.perk_level("Aiming"),nimble:p.perk_level("Nimble"),
            aiming_delay,been_moving:p.been_moving_for,distance:(target.x-pos.x).hypot(target.y-pos.y),prone:actor.is_prone(),
            panic:moodle(MoodleType::Panic),stress:moodle(MoodleType::Stress),drunk:moodle(MoodleType::Drunk),
            tired:moodle(MoodleType::Tired),endurance:moodle(MoodleType::Endurance),
            arms_pain:p.body_damage.body_parts.iter().take(6).map(|b|b.get_pain(severity)).sum(),
            marksman:p.has_trait("Marksman"),short_sighted:p.has_trait("ShortSighted"),visual_aid,eagle_eyed:p.has_trait("EagleEyed"),
            moodle_multiplier:double("FirearmMoodleMultiplier")?,weather_multiplier:double("FirearmWeatherMultiplier")?,
            trait_weather_modifier:if p.has_trait("Outdoorsman"){1.0}else{1.5},
            outside:scene.player_terrain((target.x.floor() as i32,target.y.floor() as i32,target.z.floor() as i32)).is_some_and(|t|t.outside),
            wind,rain,fog,square_light:None,
            headgear_effect:matches!(sandbox.get("FirearmHeadGearEffect"),Some(Value::Boolean(true))),
            vision_modifier:vision,toughness:sandbox.get_int("ZombieLore.Toughness").ok_or("missing zombie toughness")?};
        let chance=shot.chance(facts);
        let hit=self.rng.next(100)<=chance.hit;
        let mode=sandbox.get_int("FirearmUseDamageChance").ok_or("missing firearm damage mode")?;
        if !hit&&mode==1{return Ok(false);}
        let rolled=self.rng.next_float(shot.min_damage,shot.max_damage);
        let critical=self.rng.next(100)<chance.critical;
        let defense=Self::native_target_defense(actor,&st.world.scripts,sandbox,firearm_hit::blood_part(part,&mut self.rng)?,true)?;
        let split=firearm_hit::location_damage(part,rolled,defense)?;
        let weapon=HitWeapon::from_live_pistol(script)?;
        let f=p.base.forward_direction;
        let modifiers=HitModifiers{ranged_part:Some(part),ranged_critical_chance:chance.critical,ignore_damage:!hit,
            wielder:HitWielder{shoving_mod:player_combat::strength_modifier(p.perk_level("Strength")),
                endurance:p.stats.get(CharacterStat::Endurance),strong:false,weak:false,weapon_level:0,
                both_hands:p.inventory.equipment().primary()==p.inventory.equipment().secondary(),forward:(f.x,f.y)},..Default::default()};
        self.sync_combat_world(scene,critical);
        let world=self.combat.world.as_mut().ok_or("missing firearm combat world")?;
        if let Some(sp)=world.sp.as_mut(){sp.zombie_object_id=(id+1) as i32;}
        let actor=self.combat.actors[id].as_mut().ok_or("missing firearm target")?;
        let before=actor.character.health;
        actor.hit_live_sp(world,st,&weapon,split,modifiers)?;
        let marker=&mut zombies[id];
        marker.combat_health=Some(actor.character.health);marker.combat_prone=actor.is_prone();
        marker.combat_dead=actor.is_dead();marker.combat_reacting=true;marker.pending_move=Some([0.0,0.0]);
        if hit{Self::award_native_hit_xp(&mut self.controller.player,self.assets.inventory_sandbox(),&weapon,split,1)?;}
        log::info!("firearm hit zombie {id}: part={part} chance={} critical={critical} health {before:.3} -> {:.3}",chance.hit,actor.character.health);
        Ok(true)
    }
    fn native_target_defense(actor:&IsoZombie,scripts:&zomboid_engine::zombie::scripting::script_manager::ScriptManager,
        sandbox:&zomboid_engine::zombie::sandbox_options::SandboxOptions,part:usize,ranged:bool)->Result<f32,String>{
        let Some(outfit)=actor.sp.live_outfit.as_ref()else{return Ok(0.0);};
        let Some(Value::Double(factor))=sandbox.get("ZombieLore.ZombiesArmorFactor")else{return Err("missing armor factor".into());};
        let max=sandbox.get_int("ZombieLore.ZombiesMaxDefense").ok_or("missing max zombie defense")?;
        player_combat::outfit_clothing_defense(outfit.garments.iter().rev().filter_map(|garment|{
            let (module,name)=garment.visual.full_type.split_once('.')?;
            let script=scripts.items.iter().find(|s|s.module==module&&s.name==name)?;
            Some((script,&garment.visual))
        }),part,ranged,*factor as f32,max)
    }
    /// Native gameplay portion of XpUpdate.onWeaponHitXp; favorite-weapon
    /// modData and Lua/UI notifications still require the character Lua bridge.
    fn award_native_hit_xp(p:&mut zomboid_engine::zombie::characters::player_runtime::LocalPlayer,
        sandbox:&zomboid_engine::zombie::sandbox_options::SandboxOptions, weapon:&HitWeapon,
        split:f32,last_hit_count:i32)->Result<(),String>{
        if weapon.ranged {
            let xp=if p.perk_level("Aiming")<5{2.7}else{1.0};
            p.award_combat_xp("Aiming",xp,sandbox)?;
        }else{
            if p.stats.get(CharacterStat::Endurance)>0.5{p.award_combat_xp("Fitness",1.0,sandbox)?;}
            if last_hit_count>0{p.award_combat_xp("Strength",last_hit_count as f32,sandbox)?;}
            for (category,perk) in [("axe","Axe"),("blunt","Blunt"),("spear","Spear"),
                ("longblade","LongBlade"),("smallblade","SmallBlade"),("smallblunt","SmallBlunt")] {
                if weapon.is_of_category(category){p.award_combat_xp(perk,(split*0.9).min(3.0),sandbox)?;}
            }
        }
        Ok(())
    }
    /// Evaluate the original animation's current skeleton, not invented floor offsets.
    fn stomp_bones(&mut self,id:usize)->Result<Option<[[f32;2];6]>,String>{
        let Some(actor)=self.combat.actors.get_mut(id).and_then(Option::as_mut) else{return Ok(None);};
        if actor.is_dead()||!actor.is_prone(){return Ok(None);}
        if !self.combat.live {
            // The legacy oracle deliberately does not evaluate a visual pose.
            // Its diagnostic fixture explicitly samples one for combat only.
            let Some(anim)=actor.anim.as_ref()else{return Ok(None);};
            let Some(player)=actor.sp.anim_player.as_mut()else{return Ok(None);};
            player.set_counter_rotation_bone("Bip01");
            player.update_standard_pose_from_clips(&self.assets.clips,anim.animator.tracks(),true)?;
        }
        let mut bones=[[0.0;2];6];
        for (i,name) in ["Bip01_Head","Bip01_Spine","Bip01_L_Calf","Bip01_R_Calf","Bip01_L_Foot","Bip01_R_Foot"].iter().enumerate(){
            let Some(b)=actor.live_bone_world(name,0.0)else{return Ok(None);};
            bones[i]=[b[0],b[1]];
        }
        Ok(Some(bones))
    }
    pub(super) fn prepare_stomp_request(&mut self,scene:&Scene,zombies:&[Zombie],aim:Option<zomboid_engine::zombie::iso::vector2::Vector2>,melee:bool)->Result<(),String>{
        self.controller.set_stomp_request(None);
        if !melee||self.controller.stomp_active()||self.controller.melee_active(){return Ok(());}
        let dir=aim.unwrap_or(self.controller.player.base.forward_direction);
        let (owner,mut targets)=self.melee_targets(scene,zombies,[dir.x,dir.y]);
        for t in &mut targets{
            if !t.standing {
                if let Some(bones)=self.stomp_bones(t.id)? {
                    if !self.combat.live {
                        t.head=Some([bones[0][0],bones[0][1],t.position[2]]);
                        t.pelvis=Some([bones[1][0],bones[1][1],t.position[2]]);
                    }
                }else{t.shootable=false;}
            }
        }
        if let Some(hit)=player_combat::select_stomp_target(owner,self.shove_weapon,&targets){
            self.controller.set_stomp_request(Some(hit.id));
        }
        Ok(())
    }
    pub(super) fn resolve_stomp_contact(&mut self,scene:&Scene,zombies:&mut[Zombie],id:usize)->Result<(),String>{
        let dir=self.controller.player.base.forward_direction;
        let (owner,targets)=self.melee_targets(scene,zombies,[dir.x,dir.y]);
        let Some(target)=targets.iter().find(|t|t.id==id&&!t.standing&&t.resident&&!t.blocked&&!t.dead)else{return Ok(());};
        let p=&mut self.controller.player;
        let fitness=[1.0,0.95,0.92,0.89,0.87,0.85,0.83,0.81,0.79,0.77,0.75]
            .get(p.perk_level("Fitness") as usize).copied().unwrap_or(1.0);
        let loss=self.shove_weight*0.18*fitness*self.shove_endurance_mod*0.3*0.04;
        if self.shove_uses_endurance {p.stats.remove(CharacterStat::Endurance,loss*if p.has_trait("Asthmatic"){1.2}else{1.0});}
        let Some(bones)=self.stomp_bones(id)?else{return Ok(());};
        let Some(bone)=player_combat::stomp_bone_hit(owner,bones)else{return Ok(());};
        let scripts=self.inventory_ui.scripts(scene)?;
        let bare=scripts.item(scripts.find_item("Base.BareHands").ok_or("missing Base.BareHands")?);
        let weapon=HitWeapon::from_item(bare)?;
        self.sync_combat_world(scene,false);
        let p=&mut self.controller.player;
        let moodle=|m|p.moodles.get_moodle_level(m);
        let shoes=zomboid_engine::zombie::scripting::objects::resource_location::ResourceLocation::of("Shoes")?;
        let shoe_power=p.inventory.equipment().worn_item(&shoes).and_then(|i|p.inventory.items()[i].clothing()).map_or(0.5,|c|c.stomp_power);
        let location=match bone{0=>FloorHit::Head(self.rng.next(3)+1),1=>FloorHit::Body,_=>FloorHit::Legs};
        let split=player_combat::stomp_damage(self.rng.next_float(0.7,1.0),p.perk_level("Strength"),shoe_power,
            moodle(MoodleType::Endurance),moodle(MoodleType::Tired),bone);
        let mods=HitModifiers{floor_stomp:Some(location),mod_delta:player_combat::shove_range_delta(owner,self.shove_weapon,target),
            wielder:HitWielder{shoving_mod:player_combat::strength_modifier(p.perk_level("Strength")),endurance:p.stats.get(CharacterStat::Endurance),
                strong:p.has_trait("Strong"),weak:p.has_trait("Weak"),weapon_level:0,both_hands:false,forward:(dir.x,dir.y)},..Default::default()};
        let world=self.combat.world.as_mut().ok_or("stomp missing combat world")?;
        if let Some(sp)=world.sp.as_mut(){sp.zombie_object_id=(id+1) as i32;}
        let actor=self.combat.actors[id].as_mut().ok_or("stomp missing native actor")?;
        let st=scene.state.as_ref().ok_or("no native scene")?;
        let part=match location{FloorHit::Head(_)=>self.rng.next_range(8,10),FloorHit::Legs=>self.rng.next_range(10,17),FloorHit::Body=>self.rng.next_range(0,10)} as usize;
        let defense=Self::native_target_defense(actor,&st.world.scripts,self.assets.inventory_sandbox(),part,false)?;
        let split=split*(1.0-defense/100.0).abs();
        let before=actor.character.health;
        let sound_pos=owner.position.map(|v|v as i32);
        self.combat.sounds.add_player_sound(1,sound_pos,8,8,world.lore.hearing);
        let _=self.rng.next(3);
        self.combat.sounds.add_player_sound(1,sound_pos,10,10,world.lore.hearing);
        let damage=actor.hit_live_sp(world,st,&weapon,split,mods)?;
        let marker=&mut zombies[id];
        marker.combat_health=Some(actor.character.health);
        marker.combat_dead=actor.is_dead();marker.combat_prone=true;marker.combat_reacting=true;
        marker.pending_move=Some([0.0,0.0]);
        if self.shove_uses_endurance{
            let ratio=if damage<=0.0{1.0}else{(damage.min(actor.character.health)/self.shove_damage_bounds.1).clamp(0.0,1.0)};
            p.stats.remove(CharacterStat::Endurance,loss*2.0*ratio);
        }
        Self::award_native_hit_xp(p,self.assets.inventory_sandbox(),&weapon,split,1)?;
        if actor.is_dead(){p.stats.remove(CharacterStat::Stress,0.02);}
        log::info!("stomp zombie {id}: {location:?}, health {before:.3} -> {:.3}",actor.character.health);
        Ok(())
    }
    /// Headless regression: the fixture's first critical hammer contact
    /// creates the actual native floor state; all subsequent stomp contacts
    /// come from the player's original animation graph.
    pub(crate) fn trace_stomp(root:&std::path::Path,scene:&Scene,spawn:zomboid_scene::sim::Player,dir:zomboid_engine::zombie::iso::iso_directions::IsoDirections,clock:Option<&zomboid_scene::sim::GameClock>)->Result<(),String>{
        use zomboid_engine::zombie::{characters::worn_items::body_locations::BodyLocationGroup,iso::vector2::Vector2,lua::inventory_ui::EquipmentAction};
        let mut p=Self::new(root,scene,spawn,clock)?;
        p.seed_equipment_demo(scene,clock)?;
        let group=BodyLocationGroup::new("Human").map_err(|e|format!("{e:?}"))?;
        let inv=&p.controller.player.inventory;
        let handle=inv.containers()[inv.root].items.iter().copied().find(|&i|inv.items()[i].full_type=="Base.Hammer").ok_or("missing fixture hammer")?;
        p.complete_equipment(scene,clock,&group,handle,EquipmentAction::Primary)?;
        let aim=Vector2::new(dir.dx() as f32,dir.dy() as f32);
        p.controller.player.base.set_forward_iso_direction(dir)?;
        let mut targets=[Zombie::new(spawn.x+aim.x*0.95,spawn.y+aim.y*0.95,0,0.0)];
        // Exercise the same actor ownership, outfit initialization, native
        // pose evaluation and per-tick combat as the normal desktop game.
        p.init_live_zombies(scene,&mut targets,clock,None)?;
        p.combat.climate=None; // controlled fixture, no unrelated visual spotting
        p.tick_with_combat(scene,[false;4],false,false,false,None,false,false,clock,&mut targets,|_,_|{})?;
        let (_,native_id,_,_,_)=p.equipped_melee(scene).ok_or("hammer not equipped")?;
        p.resolve_melee_contact(scene,&mut targets,MeleeContact{floor_target:None,item:handle,native_id,critical:true,reaction:"HeadLeft"})?;
        for _ in 0..180{
            targets[0].pending_move=Some([0.0,0.0]);
            if p.combat.actors[0].as_ref().is_some_and(|a|a.current_state==Some(ZombieState::OnGround)&&!a.is_dead()){break;}
            p.tick_with_combat(scene,[false;4],false,false,false,None,false,false,clock,&mut targets,|_,_|{})?;
        }
        if p.combat.suspended.contains(&0) {return Err("live fixture zombie suspended before stomp".into());}
        let bones=p.stomp_bones(0)?.ok_or("critical hammer fixture did not yield a living grounded actor")?;
        let actor=p.combat.actors[0].as_ref().ok_or("missing live zombie")?;
        let outfit=actor.sp.live_outfit.as_ref().ok_or("missing live outfit")?;
        assert!(!outfit.garments.is_empty(),"ordinary zombie must have clothing");
        // Check the same actual resolved visuals the live renderer consumes.
        let mut loader=crate::zombie_outfit_visual::ZombieOutfitVisualLoader::new(root)?;
        let items=outfit.garments.iter().map(|g|g.visual.clone()).collect::<Vec<_>>();
        let skin_name=actor.character.human_visual.skin_texture_name.as_deref().ok_or("missing skin")?;
        let dressed=loader.load(actor.character.female,skin_name,&items,p.assets.skinning())?;
        let (naked,_,_)=crate::character_renderer::load_body_texture(root,skin_name)?;
        assert!(dressed.rgba!=naked||!dressed.equipment.is_empty(),"live outfit must visibly change the body");
        println!("LIVE OUTFIT {} garments={} meshes={} omitted={:?}",outfit.name,items.len(),dressed.equipment.len(),dressed.omitted);
        // Position the fixture through the same collision resolver at an
        // actual spine sample. This is setup, not a substitute for stomp motion.
        let dest=[bones[1][0]-aim.x*0.22,bones[1][1]-aim.y*0.22];
        for _ in 0..80 {
            let pos=p.position();
            let mut d=Vector2::new(dest[0]-pos.x,dest[1]-pos.y);
            if d.get_length()<0.015{break;}
            if d.get_length()>0.05{d.set_length(0.05);}
            p.collision.resolve(scene,d)?;
            p.collision.sync(&mut p.controller.player);
        }
        p.controller.player.base.set_forward_direction(aim.x,aim.y)?;
        let before=targets[0].combat_health.ok_or("missing fixture zombie health")?;
        let mut clips=std::collections::BTreeSet::new();
        let mut reaction=false;
        for tick in 0..150{
            targets[0].pending_move=Some([0.0,0.0]);
            p.tick_with_combat(scene,[false;4],false,false,false,None,tick==0,false,clock,&mut targets,|_,_|{})?;
            if p.combat.suspended.contains(&0){return Err(format!("live fixture zombie suspended at stomp tick {tick}"));}
            if p.controller.stomp_active(){clips.extend(p.controller.active_root_animations());}
            reaction|=p.combat.actors[0].as_ref().is_some_and(|a|a.current_state==Some(ZombieState::FloorHitReaction));
            if targets[0].combat_health.is_some_and(|h|h<before)&&!p.controller.stomp_active()&&(reaction||targets[0].combat_dead){break;}
        }
        let after=targets[0].combat_health.ok_or("lost grounded actor")?;
        if after>=before||!clips.iter().any(|c|c.starts_with("Bob_AttackFloorStamp"))||p.controller.stomp_active()||(!reaction&&!targets[0].combat_dead){
            return Err(format!("stomp fixture failed: {before} -> {after}, clips={clips:?}, floor reaction={reaction}, active={}",p.controller.stomp_active()));
        }
        println!("STOMP OK native actor {before} -> {after}, clips={clips:?}, floor reaction={reaction}");
        Ok(())
    }

    pub(super) fn add_player_footstep(&mut self,event:&zomboid_engine::zombie::characters::player_controller::PlayerFootstep){
        if self.combat.live {
            if let Some(world)=self.combat.world.as_ref(){self.combat.sounds.add_footstep(event,world.lore.hearing);}
        }
    }

    pub(crate) fn set_sim_profiling(&mut self,enabled:bool){self.combat.profiling=enabled;}
    pub(crate) fn sim_profile(&self)->crate::frame_profile::SimulationProfile{self.combat.sim_profile}
    pub(crate) fn path_profile(&self)->crate::desktop_zombie_paths::PathServiceMetrics{
        self.combat.paths.as_ref().map_or_else(Default::default,|p|p.metrics())
    }
    pub(super) fn tick_combat_reactions(&mut self,scene:&Scene,zombies:&mut[Zombie],clock:Option<&zomboid_scene::sim::GameClock>)->Result<(),String>{
        self.combat.sim_profile=Default::default();
        let profiling=self.combat.profiling;
        let timer=||profiling.then(std::time::Instant::now);
        let elapsed=|t:Option<std::time::Instant>|t.map_or(0.,crate::frame_profile::ms);
        let setup_start=timer();
        self.sync_combat_world(scene,false);
        if self.combat.thump_waiting {return Ok(());}
        let time=Self::frame_time(&self.assets,clock)?;
        let Some(world)=self.combat.world.as_mut()else{return Ok(());};
        let st=scene.state.as_ref().ok_or("no native combat scene")?;
        world.multiplier=time.multiplier;
        if self.combat.live{
            if let Some(sp)=world.sp.as_mut(){
                // IsoMovingObject.getSurroundingThumpers counts this zombie as
                // well as the other resident actors, rather than an empty list.
                sp.crowd=zombies.iter().filter(|z|!z.population_inactive&&z.native_owned&&!z.combat_dead
                    &&scene.current_square(z.x,z.y,z.z as f32).is_some())
                    .map(|z|(z.x,z.y)).collect();
            }
        }
        let p=&self.controller.player;
        let no_black=matches!(self.assets.inventory_sandbox().get("NoBlackClothes"),Some(Value::Boolean(true)));
        let days=(Self::inventory_clock(clock).get_world_age_hours()/24.0).max(0.0) as i32;
        let pos=self.collision.position();
        let ps=scene.current_square(pos.x,pos.y,pos.z);
        let exterior=ps.and_then(|sq|scene.player_terrain(sq)).is_some_and(|t|t.outside);
        let climate=self.combat.climate.as_mut().map(|c|{
            let sight=if let Some(clock)=clock{crate::desktop_climate::tick_desktop_climate(c,clock,&mut world.rand)}else{c.sight()};
            (sight,crate::desktop_climate::exterior_light_proxy(c,exterior))
        });
        if let Some((c,_))=climate{world.raining=c.rain>0.0;}
        self.combat.sounds.update();
        let path_start=timer();
        if let Some(paths)=self.combat.paths.as_mut(){
            paths.service(scene,&mut self.combat.actors)?;
            if profiling{self.combat.sim_profile.topology_scan_ms=paths.metrics().topology_scan_last_ms;}
        }
        self.combat.sim_profile.path_service_ms=elapsed(path_start);
        let los_cache=std::cell::RefCell::new(std::collections::HashMap::new());
        let mut shelter_cache=std::collections::HashMap::new();
        let los_queries=std::cell::Cell::new(0u64);
        let los_hits=std::cell::Cell::new(0u64);
        let line_clear=|from:(i32,i32),to:(i32,i32),z:i32|{
            let mut cache=los_cache.borrow_mut();
            if profiling{los_queries.set(los_queries.get()+1);}
            if let Some(&v)=cache.get(&(from,to,z)){
                if profiling{los_hits.set(los_hits.get()+1);}
                return v;
            }
            let v=scene.line_clear(from,to,z);
            cache.insert((from,to,z),v);
            v
        };
        let mut seen=false;
        let mut could_seen=false;
        let mut contacts=Vec::new();
        let mut defenses=Vec::new();
        self.combat.sim_profile.combat_setup_ms=elapsed(setup_start)-self.combat.sim_profile.path_service_ms;
        for (id,(slot,marker)) in self.combat.actors.iter_mut().zip(zombies.iter_mut()).enumerate(){
            if marker.population_inactive{continue;}
            if !self.combat.live&&!marker.combat_reacting{continue;}
            if self.combat.live{
                marker.pending_move=Some([0.0,0.0]);
                if self.combat.suspended.contains(&id){continue;}
                if slot.is_none()&&scene.current_square(marker.x,marker.y,marker.z as f32).is_some(){
                    let admission_start=timer();
                    let mut a=crate::desktop_zombies::prepare_live_actor_with_age(world,st,marker,id,days)?;
                    let outfits=self.combat.outfits.as_mut().ok_or("missing live outfit manager")?;
                    outfits.set_world_age_days(days as f32);
                    crate::desktop_zombies::dress_live_actor(&mut a,world,st,outfits,no_black)?;
                    a.enable_live_player_attack_contacts();
                    a.enable_live_pathfinding();
                    *slot=Some(a);
                    self.combat.sim_profile.combat_actor_admission_ms+=elapsed(admission_start);
                }
                let Some(actor)=slot.as_mut()else{continue;};
                if actor.sp.population_virtualization_pending{marker.native_pushable=false;continue;}
                if scene.current_square(marker.x,marker.y,marker.z as f32).is_none(){continue;}
                // Existing LOS is geometric, not the native LightingJNI couldSee
                // buffer. Only use the explicitly bounded exterior-light proxy.
                // Interior light, vehicles and stealth XP remain pending.
                self.combat.sim_profile.actors+=u64::from(profiling);
                let perception_start=timer();
                actor.sp.live_player_forward=Some([p.base.forward_direction.x,p.base.forward_direction.y]);
                actor.sp.can_see_target=false;
                if let (Some((light,Some(rgb))),Some((px,py,pz)))=(climate,ps){
                    use zomboid_engine::zombie::characters::iso_zombie::iso_zombie_spot::SpotFacts;
                    use zomboid_engine::zombie::iso::{iso_grid_square::GetSquare,sprite_details::iso_flag_type::IsoFlagType};
                    let zx=marker.x.floor() as i32;let zy=marker.y.floor() as i32;
                    let clear=marker.z==pz&&line_clear((px,py),(zx,zy),pz)&&line_clear((zx,zy),(px,py),pz);
                    let look=actor.look_vector();
                    let shelter_key=((px,py,pz),(zx,zy,marker.z));
                    if profiling{
                        self.combat.sim_profile.shelter_queries+=1;
                        self.combat.sim_profile.shelter_hits+=u64::from(shelter_cache.contains_key(&shelter_key));
                    }
                    let facts=SpotFacts{player_position:[pos.x,pos.y,pos.z],zombie_look:[look.x,look.y],player_light_rgb:rgb,
                        target_light_level:Some(rgb.into_iter().fold(0.0f32,f32::max)),daylight:light.daylight,ambient:light.ambient,
                        rain:light.rain,fog:light.fog,view_dist:light.view_dist,view_dist_max:light.view_dist_max,lore_sight:world.lore.sight,
                        worn_vision_modifier:1.0,movement_length:p.movement_last_frame.get_length(),running:p.running||p.sprinting,
                        sneaking:p.sneaking,aiming:p.aiming,sneak_level:p.perk_level("Sneak"),
                        inconspicuous:p.has_trait("Inconspicuous"),conspicuous:p.has_trait("Conspicuous"),
                        shelter_modifier:*shelter_cache.entry(shelter_key).or_insert_with(||crate::desktop_zombies::sneak_shelter(st,(px,py,pz),(zx,zy,marker.z))),
                        vision_blocked:!clear,player_dead:p.is_dead(),player_ghost:false,
                        zombie_smoke:st.get_grid_square(zx,zy,marker.z).is_some_and(|s|s.has(IsoFlagType::smoke)),
                        player_seen_this_frame:seen,player_could_be_seen_this_frame:could_seen,player_just_moved:p.just_moved,
                        zombie_square_can_see:clear,zombie_square_could_see:clear,realworld_seconds:time.real_seconds,multiplier:time.multiplier};
                    let outcome=actor.spot_player(&mut world.rand,facts)?;
                    seen=outcome.seen;could_seen=outcome.could_seen;
                    // IsoZombie.spottedNew records the last seen tile on a
                    // successful roll, including the first sighting. The
                    // pre-roll `targeted` flag only describes an existing target.
                    if outcome.success{
                        actor.record_live_path_observation(facts.player_position);
                        if actor.allow_repath_delay<=0.0&&!matches!(actor.current_state,Some(ZombieState::Lunge|ZombieState::StaggerBack)){
                            if let Err(e)=actor.request_live_player_path(world,st,facts.player_position){
                                log::warn!("native zombie {id} path admission: {e}");
                                self.combat.suspended.insert(id);
                                marker.native_pushable=false;
                                continue;
                            }
                            let _spot_sound=world.rand.next(5);
                            actor.allow_repath_delay=480.0;
                        }
                    }
                }
                self.combat.sim_profile.perception_ms+=elapsed(perception_start);
                if actor.sp.died_body{crate::desktop_zombies::sync_live_marker(actor,marker);continue;}
                if let Some(sp)=world.sp.as_mut(){sp.zombie_object_id=(id+1) as i32;}
                let hearing=self.combat.hearing.entry(id).or_default();
                let sounds=&self.combat.sounds;
                let math=self.combat.hearing_math.as_mut().ok_or("missing hearing RNG")?;
                let (rain,fog)=climate.map(|(c,_)|(c.rain,c.fog)).unwrap_or_default();
                let update_start=timer();
                let result=actor.tick_live_visual_sp_with_hearing(world,st,1.0,|actor,world,squares|{
                    use zomboid_engine::zombie::characters::iso_zombie::iso_zombie_sound::{HearingFacts,SoundRoom};
                    let m=&actor.character.moving;
                    let f=actor.character.forward_direction;
                    let facts=HearingFacts{position:[m.x,m.y,m.z],forward:[f.x,f.y],hearing:actor.hearing,
                        lore_hearing:world.lore.hearing,worn_hearing_multiplier:1.0,rain,fog,
                        thirty_fps_multiplier:world.thirty_fps_multiplier(),time_since_seen_flesh:actor.time_since_seen_flesh,
                        time_since_respond_to_sound:actor.time_since_respond_to_sound,has_square:actor.sp.current.is_some(),
                        ordinary_active:!actor.is_dead()&&!actor.crawling,
                        moving_path:matches!(actor.current_state,Some(ZombieState::PathFind|ZombieState::WalkToward)),
                        path_goal:actor.path.goal,path_target:[actor.path.target_x,actor.path.target_y,actor.path.target_z]};
                    let out=hearing.respond(sounds,&mut world.rand,facts,
                        |[x,y,z]|squares.get_grid_square(x,y,z).map(|sq|sq.room.map_or(SoundRoom::Outdoor,SoundRoom::Room)),
                        |[x,y,z],[tx,ty,tz]|z==tz&&line_clear((x,y),(tx,ty),z),||math.next_double());
                    actor.apply_live_hearing_result(world,squares,&out)
                });
                self.combat.sim_profile.zombie_update_ms+=elapsed(update_start);
                if let Err(e)=result{
                    // Do not retry a partially executed state or replace it
                    // with marker AI. The actor is explicitly suspended.
                    log::warn!("native zombie {id} suspended: {e}");
                    self.combat.suspended.insert(id);
                    marker.native_pushable=false;
                    continue;
                }
                let marker_start=timer();
                crate::desktop_zombies::sync_live_marker(actor,marker);
                if actor.sp.population_virtualization_pending{marker.native_pushable=false;continue;}
                marker.native_pushable=!actor.is_prone()&&!matches!(actor.current_state,Some(ZombieState::Attack|ZombieState::FaceTarget));
                defenses.extend(actor.take_player_defense_contacts().into_iter().map(|c|(id,c)));
                contacts.extend(actor.take_player_attack_contacts().into_iter().map(|c|(id,c)));
                self.combat.sim_profile.combat_marker_sync_ms+=elapsed(marker_start);
                continue;
            }
            let Some(actor)=slot.as_mut()else{continue;};
            if scene.current_square(marker.x,marker.y,marker.z as f32).is_none(){continue;}
            if let Some(sp)=world.sp.as_mut(){sp.zombie_object_id=(id+1) as i32;}
            actor.tick_sp(world,st)?;
            marker.combat_health=Some(actor.character.health);
            marker.combat_dead=actor.is_dead();
            marker.combat_prone=if marker.native_owned{actor.is_prone()}else{actor.on_floor||actor.sp.knocked_down};
            marker.x=actor.character.moving.x;marker.y=actor.character.moving.y;
            marker.heading=actor.character.forward_direction.y.atan2(actor.character.forward_direction.x);
            marker.combat_reacting=if marker.combat_dead{!actor.sp.died_body}else{marker.combat_prone||matches!(actor.current_state,Some(ZombieState::StaggerBack|ZombieState::FallDown|ZombieState::GetUp|ZombieState::OnGround|ZombieState::FloorHitReaction))};
            // The marker's old standalone timer must not run after the
            // native stagger completes (the harness skips reacting actors).
            marker.stagger_delay=if actor.current_state==Some(ZombieState::StaggerBack){actor.character.moving.state_event_delay_timer.max(0.0)}else{0.0};
        }
        self.combat.sim_profile.los_queries=los_queries.get();
        self.combat.sim_profile.los_hits=los_hits.get();
        let contacts_start=timer();
        for (defense,events) in [(true,defenses),(false,contacts)] {
            for (id,c) in events{
                if self.combat.suspended.contains(&id){continue;}
                if let Err(e)=self.receive_zombie_contact(scene,id,c,defense,time){
                    log::warn!("native zombie {id} contact outside supported slice: {e}");
                    self.combat.suspended.insert(id);
                    if let Some(z)=zombies.get_mut(id){z.native_pushable=false;}
                }
            }
        }
        self.combat.sim_profile.contacts_ms=elapsed(contacts_start);
        let thump_start=timer();
        if self.combat.live {
            let thump=self.combat.world.as_ref().and_then(|w|w.sp.as_ref())
                .ok_or("missing native live thump world")?.thump.clone();
            let batch=thump.borrow_mut().take_live_mutations(st,&st.world.sprites,&st.world.alias)?;
            if !batch.is_empty(){
                self.combat.thump_waiting=true;
                self.combat.thump_batch=Some(batch);
            }
        }
        self.combat.sim_profile.combat_thump_ms=elapsed(thump_start);
        Ok(())
    }
}

#[cfg(test)]
mod live_tests {
    use super::*;
    use zomboid_scene::sim::Player;

    #[test]
    fn population_sitting_direction_order_matches_java(){
        use zomboid_engine::zombie::iso::iso_directions::IsoDirections as D;
        assert_eq!(sitting_directions(5),vec![D::SE,D::S,D::E]);
        assert_eq!(sitting_directions(15),vec![D::SE,D::SW,D::NE,D::NW,D::S,D::N,D::E,D::W]);
        assert!(sitting_directions(0).is_empty());
    }

    #[test]
    #[ignore = "requires installed Project Zomboid 42.21 (PZ_ROOT)"]
    fn native_population_record_roundtrip_and_stable_slot()->Result<(),String>{
        use zomboid_engine::zombie::{iso::iso_directions::IsoDirections as D,pathfind::path_find_behavior2::Goal};
        let root=std::path::PathBuf::from(std::env::var_os("PZ_ROOT").ok_or("PZ_ROOT")?);
        let scene=zomboid_scene::scene::load_streaming(&root,None,8282.5,11670.5,2,false).map_err(|e|e.to_string())?;
        let mut p=DesktopPlayer::new(&root,&scene,Player{x:8282.5,y:11670.5,z:0},None)?;
        let clock=p.fresh_world_clock()?;
        let mut zombies=vec![Zombie::new(8280.5,11670.5,0,0.0)];
        p.init_live_zombies(&scene,&mut zombies,Some(&clock),None)?;
        let mut r=p.export_population_actor(0,321)?;
        r.direction=D::E.ordinal() as u8;
        r.state=1|4|16;
        r.path_target_x=8282;
        r.path_target_y=11670;
        let female=p.combat.actors[0].as_ref().unwrap().character.female;
        p.evict_population_actor(&mut zombies,0)?;
        assert!(zombies[0].population_inactive);
        assert!(p.live_zombie_actors().next().is_none());
        let id=p.admit_population_actor(&scene,&mut zombies,&r,Some(&clock))?;
        assert_eq!(id,0);
        assert_eq!(zombies.len(),1);
        assert!(!zombies[id].population_inactive&&zombies[id].native_owned);
        let a=p.combat.actors[id].as_ref().ok_or("missing admitted actor")?;
        assert_eq!(a.character.female,female);
        assert_eq!(a.character.forward_iso_direction(),D::E);
        assert_eq!(a.path.goal,Goal::Location);
        assert!(a.can_crawl_under_vehicle && a.sp.population_managed);
        assert!(!a.is_dead());
        let out=p.export_population_actor(id,321)?;
        assert_eq!((out.x,out.y,out.z),(r.x,r.y,r.z));
        assert_eq!(out.descriptor_id,r.descriptor_id);
        assert_eq!(out.persistent_id,321);
        p.evict_population_actor(&mut zombies,id)?;
        p.combat.climate=None;
        p.tick_combat_reactions(&scene,&mut zombies,Some(&clock))?;
        assert!(p.live_zombie_actors().next().is_none(),"lazy combat recreated evicted population actor");
        Ok(())
    }

    #[test]
    #[ignore = "requires installed Project Zomboid 42.21 (PZ_ROOT)"]
    fn real_live_zombie_outfit_and_stomp()->Result<(),String>{
        use zomboid_engine::zombie::iso::iso_directions::IsoDirections;
        let _=env_logger::builder().is_test(true).filter_level(log::LevelFilter::Info).try_init();
        let root=std::path::PathBuf::from(std::env::var_os("PZ_ROOT").ok_or("PZ_ROOT")?);
        let scene=zomboid_scene::scene::load_streaming(&root,None,8282.5,11670.5,2,false).map_err(|e|e.to_string())?;
        DesktopPlayer::trace_stomp(&root,&scene,Player{x:8282.5,y:11670.5,z:0},IsoDirections::W,None)
    }

    #[test]
    #[ignore = "requires installed Project Zomboid 42.21 and GPU"]
    fn real_live_zombie_outfit_render()->Result<(),String>{
        let _=env_logger::builder().is_test(true).filter_level(log::LevelFilter::Info).try_init();
        let root=std::path::PathBuf::from(std::env::var_os("PZ_ROOT").ok_or("PZ_ROOT")?);
        let scene=zomboid_scene::scene::load_streaming(&root,None,8282.5,11670.5,2,false).map_err(|e|e.to_string())?;
        let mut p=DesktopPlayer::new(&root,&scene,Player{x:8282.5,y:11670.5,z:0},None)?;
        let mut zombies=Vec::new();
        for dy in [-2.0f32,-0.8,0.8,2.0] {
            for dx in [-1.4f32,1.4] {
                let (x,y)=(8282.5+dx,11670.5+dy);
                if scene.current_square(x,y,0.0).is_some() {
                    zombies.push(Zombie::new(x,y,0,0.0));
                }
            }
        }
        assert!(zombies.len()>=4);
        p.init_live_zombies(&scene,&mut zombies,None,None)?;
        p.combat.climate=None;
        p.tick_with_combat(&scene,[false;4],false,false,false,None,false,false,None,&mut zombies,|_,_|{})?;
        let mut loader=crate::zombie_outfit_visual::ZombieOutfitVisualLoader::new(&root)?;
        for (id,a) in p.live_zombie_actors() {
            let o=a.sp.live_outfit.as_ref().ok_or("no outfit")?;
            let name=a.character.human_visual.skin_texture_name.as_deref().ok_or("no skin")?;
            let items=o.garments.iter().map(|g|g.visual.clone()).collect::<Vec<_>>();
            let visual=loader.load(a.character.female,name,&items,p.assets.skinning())?;
            let (naked,_,_)=crate::character_renderer::load_body_texture(&root,name)?;
            assert!(visual.rgba!=naked||!visual.equipment.is_empty(),"naked zombie {id}");
            println!("OUTFIT {id}: {} garments={} meshes={} omitted={:?}",o.name,items.len(),visual.equipment.len(),visual.omitted);
        }
        let center=zomboid_scene::scene::iso(8282.5,11670.5,0);
        let cam=crate::Camera{center:[center[0],center[1]-48.0],zoom:1.6,max_level:(0-scene.min_level) as usize,ambient:1.0};
        let output=std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/live-zombie-outfits.png");
        crate::screenshot(&root,&scene,cam,(1280,720),None,Some(&mut p),false,Vec::new(),&output.to_string_lossy(),true).map_err(|e|format!("outfit screenshot: {e:#}"))
    }

    #[test]
    #[ignore = "requires installed Project Zomboid 42.21 (PZ_ROOT)"]
    fn real_live_zombie_hears_player_footsteps() -> Result<(),String> {
        let _=env_logger::builder().is_test(true).filter_level(log::LevelFilter::Info).try_init();
        let root=std::path::PathBuf::from(std::env::var_os("PZ_ROOT").ok_or("PZ_ROOT")?);
        let scene=zomboid_scene::scene::load_streaming(&root,None,8282.5,11670.5,2,false).map_err(|e|e.to_string())?;
        let mut p=DesktopPlayer::new(&root,&scene,Player{x:8282.5,y:11670.5,z:0},None)?;
        let mut clock=p.fresh_world_clock()?;
        let mut zombies=[Zombie::new(8280.5,11670.5,0,std::f32::consts::PI)];
        p.init_live_zombies(&scene,&mut zombies,Some(&clock),None)?;
        // Isolate hearing from the visual admission path, which has its own
        // real-map pursuit regression. Footsteps still come from actual tracks.
        p.combat.climate=None;
        let mut emitted=false;
        for tick in 0..180 {
            let keys=if (tick/15)%2==0{[true,false,false,false]}else{[false,false,true,false]};
            clock.advance(false);
            p.tick_with_combat(&scene,keys,true,false,false,None,false,false,Some(&clock),&mut zombies,|_,_|{})?;
            let a=p.combat.actors[0].as_ref().ok_or("missing native actor")?;
            assert!(!p.combat.suspended.contains(&0),"hearing suspended at tick {tick}");
            assert!(!a.sp.target,"hearing must not manufacture a visual target");
            emitted|=!p.combat.sounds.sounds().is_empty();
            if a.sp.last_heard_sound.is_some() {
                assert!(emitted);
                assert_eq!(a.path.goal,zomboid_engine::zombie::pathfind::path_find_behavior2::Goal::Sound);
                return Ok(());
            }
        }
        Err(format!("no admitted sound path after real footstep events (emitted={emitted})"))
    }

    #[test]
    #[ignore = "requires installed Project Zomboid 42.21 (PZ_ROOT)"]
    fn real_live_zombie_spots_pursues_and_wounds_player() -> Result<(),String> {
        let _=env_logger::builder().is_test(true).filter_level(log::LevelFilter::Info).try_init();
        let root=std::path::PathBuf::from(std::env::var_os("PZ_ROOT").ok_or("PZ_ROOT")?);
        let scene=zomboid_scene::scene::load_streaming(&root,None,8282.5,11670.5,2,false).map_err(|e|e.to_string())?;
        let spawn=Player{x:8282.5,y:11670.5,z:0};
        let mut p=DesktopPlayer::new(&root,&scene,spawn,None)?;
        let mut clock=p.fresh_world_clock()?;
        let mut zombies=[Zombie::new(8280.5,11670.5,0,0.)];
        let start=zombies[0].x;
        assert!(scene.player_terrain((8282,11670,0)).is_some_and(|t|t.outside),"fixture must be outside");
        assert!(scene.line_clear((8280,11670),(8282,11670),0),"fixture must have line of sight");
        p.init_live_zombies(&scene,&mut zombies,Some(&clock),None)?;
        let mut seen=false;
        let mut moving=false;
        let mut reaction=false;
        let mut wounded=false;
        let mut states=std::collections::BTreeSet::new();
        for tick in 0..900 {
            clock.advance(false);
            p.tick_with_combat(&scene,[false;4],false,false,false,None,false,false,Some(&clock),&mut zombies,|_,_|{})?;
            let a=p.combat.actors[0].as_ref().ok_or("missing live actor")?;
            assert!(!p.combat.suspended.contains(&0),"native actor suspended at {tick}, state={:?}, pos=({},{})",a.current_state,zombies[0].x,zombies[0].y);
            assert_eq!(zombies[0].x,a.character.moving.x);
            assert_eq!(zombies[0].y,a.character.moving.y);
            assert_eq!(zombies[0].combat_health,Some(a.character.health));
            if !seen&&a.sp.target {
                assert_eq!(a.path.live_last_seen,Some([8282,11670,0]),"first successful sighting must immediately record the player's tile");
            }
            seen|=a.sp.target;
            moving|=(zombies[0].x-start).abs()>0.25;
            states.insert(format!("{:?}",a.current_state));
            reaction|=p.controller.hit_reaction_active();
            wounded|=p.controller.player.body_damage.body_parts.iter().any(|b|b.bitten||b.scratched||b.cut);
            if seen&&moving&&reaction&&wounded {break;}
        }
        println!("LIVE ZOMBIE seen={seen} moving={moving} reaction={reaction} wounded={wounded} states={states:?}, pos=({},{})",zombies[0].x,zombies[0].y);
        assert!(seen&&moving&&reaction&&wounded,"live pursuit/contact/wound incomplete");
        Ok(())
    }
}

//! Native single-player zombie bridge. DesktopCombat remains the owner of
//! the IsoZombie instances, including those receiving hits. Scene markers are
//! projections of these actors, not a second movement or health simulation.
use std::{collections::HashMap, path::Path, rc::Rc};
use crate::character_renderer::{CharacterRenderer, CharacterView};
use crate::zombie_outfit_visual::{ZombieOutfitVisualLoader,ZombieOutfitVisual};
use std::sync::mpsc::{self,SyncSender,Receiver,TryRecvError};
use zomboid_engine::zombie::core::skinnedmodel::{population::zombie_outfits::ZombieOutfits,visual::{item_visual::ItemVisual,human_visual::HumanVisual}};
use zomboid_engine::{native::assimp, zombie::{
    characters::iso_zombie::{IsoZombie, ZombieState, ZombieWorld},
    core::skinnedmodel::{
        animation::animation_clips::AnimationClips,
        model::{jassimp::{imported_skinned_mesh::ImportedSkinnedMesh,
            processed_ai_scene::{ProcessedAiScene, ProcessedAiSceneParams}}, skinning_data::SkinningData},
    },
    iso::iso_grid_square::GetSquare,
}};
use zomboid_scene::{scene::SceneState, sim::Zombie};
use zomboid_engine::zombie::iso::iso_directions::IsoDirections;

/// Zero-age spawn fixture for the controlled animation regression.
#[cfg(test)]
fn prepare_live_actor(world: &mut ZombieWorld, st: &SceneState, marker: &Zombie, id: usize) -> Result<IsoZombie, String> {
    prepare_live_actor_with_age(world, st, marker, id, 0)
}

/// Create a native actor at a resident marker once, using the actual world age.
pub fn prepare_live_actor_with_age(world: &mut ZombieWorld, st: &SceneState, marker: &Zombie, id: usize, world_age_days: i32) -> Result<IsoZombie, String> {
    let square = (marker.x.floor() as i32, marker.y.floor() as i32, marker.z);
    if st.get_grid_square(square.0, square.1, square.2).is_none() {
        return Err("native zombie spawn square is not resident".into());
    }
    world.sp.as_mut().ok_or("missing single-player zombie world")?.zombie_object_id = i32::try_from(id + 1).map_err(|_| "zombie id overflow")?;
    let mut actor = IsoZombie::new(world)?;
    actor.place(marker.x, marker.y, marker.z as f32);
    actor.sp.current = Some(square);
    actor.character.set_forward_direction(marker.heading.cos(), marker.heading.sin())?;
    initialize_body_skin(&mut actor, world, world_age_days);
    Ok(actor)
}

/// Resolve the original authored outfit once per live actor.
pub fn dress_live_actor(actor:&mut IsoZombie,world:&mut ZombieWorld,st:&SceneState,outfits:&mut ZombieOutfits,no_black:bool)->Result<(),String>{
    let room=actor.sp.current.and_then(|(x,y,z)|st.world.meta_grid.get_room_at(x,y,z)).map(|r|st.world.meta_grid.room(r).name.as_str());
    let outfit=outfits.dress_default(actor.character.female,room,no_black,&mut world.rand,&mut world.outfit_rng)?;
    let visual=&mut actor.character.human_visual;
    visual.hair_color=Some(outfit.hair_color);
    visual.beard_color=Some(outfit.hair_color);
    visual.hair_model=Some(outfit.hair_model.clone());
    visual.beard_model=outfit.beard_model.clone();
    actor.sp.live_outfit=Some(outfit);
    Ok(())
}

/// VirtualZombieManager.createZombieOutsideWorld: the caller already drew
/// the choice and direction. Preserve the new-object constructor and native
/// toughness and sub-square draws. The native descriptor is a persistent
/// outfit ID, not a SurvivorDesc ID.
pub(crate) fn construct_population_actor(
    world:&mut ZombieWorld, st:&SceneState, outfits:&mut ZombieOutfits,
    square:[i32;3], dir:IsoDirections, descriptor_id:i32, slot:usize,
    days:i32, toughness:i32, no_black:bool,
)->Result<IsoZombie,String>{
    let [x,y,z]=square;
    let sq=st.get_grid_square(x,y,z).ok_or("native zombie spawn square is not resident")?;
    if !sq.treat_as_solid_floor(&st.world.alias){return Err("native zombie spawn has no solid floor".into());}
    if !(1..=4).contains(&toughness){return Err(format!("unsupported ZombieLore.Toughness {toughness}"));}
    world.sp.as_mut().ok_or("missing single-player zombie world")?.zombie_object_id=i32::try_from(slot+1).map_err(|_|"zombie id overflow")?;
    let mut actor=IsoZombie::new(world)?;
    if descriptor_id!=0{
        let female=descriptor_id & zomboid_engine::zombie::persistent_outfits::FEMALE_BIT !=0;
        actor.character.set_female(female);
        // The descriptor constructor selected a voice for its original sex.
        // Do not keep a male voice on a native female outfit (or vice versa).
        let voice=if female{"FemaleZombie"}else{"MaleZombie"};
        if let Some(d)=actor.character.descriptor.as_mut(){d.voice_prefix=voice.into();}
        actor.hurt_sound=format!("{voice}Hurt");
        actor.sprite_name=if female{"KateZ"}else{"BobZ"}.into();
        if actor.palette!=1{actor.sprite_name.push_str(&actor.palette.to_string());}
    }
    actor.character.set_forward_iso_direction(dir)?;
    actor.character.health=match toughness{
        1=>3.5+world.rand.next_float(0.0,0.3),
        2=>1.5+world.rand.next_float(0.0,0.3),
        3=>0.5+world.rand.next_float(0.0,0.3),
        4=>world.rand.next_float(0.5,3.5)+world.rand.next_float(0.0,0.3),
        _=>return Err("invalid zombie toughness".into()),
    };
    let sx=x as f32+world.rand.next_range(0,1000) as f32/1000.0;
    let sy=y as f32+world.rand.next_range(0,1000) as f32/1000.0;
    actor.place(sx,sy,z as f32);
    actor.sp.current=Some((x,y,z));
    outfits.set_world_age_days(days as f32);
    // VirtualZombieManager.trySpawnBuildingKey draws twice. Building-key
    // inventory allocation itself is not yet ported for population actors.
    let _key_roll=world.rand.next(100).min(world.rand.next(100));
    initialize_body_skin(&mut actor,world,days);
    if descriptor_id==0{
        dress_live_actor(&mut actor,world,st,outfits,no_black)?;
    }else{
        let outfit=outfits.dress_persistent(descriptor_id,no_black,&mut world.rand,&mut world.outfit_rng)?;
        if outfit.female!=actor.character.female{return Err("native outfit sex mismatch".into());}
        let visual=&mut actor.character.human_visual;
        visual.hair_color=Some(outfit.hair_color);
        visual.beard_color=Some(outfit.hair_color);
        visual.hair_model=Some(outfit.hair_model.clone());
        visual.beard_model=outfit.beard_model.clone();
        actor.sp.live_outfit=Some(outfit);
    }
    actor.enable_live_player_attack_contacts();
    actor.enable_live_pathfinding();
    Ok(actor)
}

pub(crate) fn construct_indoor_population_actor(
    world:&mut ZombieWorld,st:&SceneState,outfits:&mut ZombieOutfits,
    square:[i32;3],dir:IsoDirections,slot:usize,days:i32,toughness:i32,no_black:bool,
)->Result<IsoZombie,String>{
    construct_population_actor(world,st,outfits,square,dir,0,slot,days,toughness,no_black)
}

/// zombie.core.skinnedmodel.visual.HumanVisual.pickRandomZombieRotStage /
/// getSkinTexture; population template lists four variants per stage/sex.
/// Body appearance is initialized once using OutfitRNG, independently of the
/// combat Rand. Hair meshes are outside this slice; native blood and damage
/// visuals are supplied separately to the original-asset outfit compositor.
fn initialize_body_skin(actor: &mut IsoZombie, world: &mut ZombieWorld, world_age_days: i32) {
    let v = &mut actor.character.human_visual;
    if v.skin_texture_name.is_some() { return; }
    if !(1..=3).contains(&v.zombie_rot_stage) {
        let days = world_age_days.max(0) as f32;
        let delta = ((days - 20.0) / 70.0).clamp(0.0, 1.0);
        let (end1, end2) = if days >= 180.0 {(0.0, 10.0)} else {(20.0, 30.0)};
        let chance1 = 100.0 + (end1 - 100.0) * delta;
        let chance2 = 10.0 + (end2 - 10.0) * delta;
        let roll = world.outfit_rng.next(100) as f32;
        v.zombie_rot_stage = if roll < chance1 {1} else if roll < chance1 + chance2 {2} else {3};
    }
    if v.skin_texture == 4 { v.skin_texture -= 1; }
    else if !(0..4).contains(&v.skin_texture) { v.skin_texture = world.outfit_rng.next(4); }
    let sex = if actor.character.female {"F"} else {"M"};
    v.skin_texture_name = Some(format!("{sex}_ZedBody0{}_level{}", v.skin_texture + 1, v.zombie_rot_stage));
}

/// Project native state for selection, separation, combat and diagnostics.
/// Call after the actor's one tick and after a native hit. The pending zero
/// movement prevents a second marker chase; World::step must also skip native
/// ownership (combat_health.is_some()) rather than resolving it again.
pub fn sync_live_marker(actor: &IsoZombie, marker: &mut Zombie) {
    marker.x = actor.character.moving.x;
    marker.y = actor.character.moving.y;
    marker.z = actor.character.moving.z.floor() as i32;
    let dir = actor.character.forward_direction;
    marker.heading = dir.y.atan2(dir.x);
    marker.combat_health = Some(actor.character.health);
    marker.combat_dead = actor.is_dead();
    marker.combat_prone = actor.is_prone();
    marker.combat_reacting = if marker.combat_dead {!actor.sp.died_body} else {
        marker.combat_prone || matches!(actor.current_state, Some(ZombieState::StaggerBack | ZombieState::FallDown | ZombieState::GetUp | ZombieState::OnGround | ZombieState::FloorHitReaction | ZombieState::HitReaction))
    };
    marker.stagger_delay = if actor.current_state == Some(ZombieState::StaggerBack) {actor.character.moving.state_event_delay_timer.max(0.0)} else {0.0};
    marker.pending_move = Some([0.0, 0.0]);
}

/// Controlled target input for the animation regression. The desktop combat
/// loop runs spottedNew and the native hearing callback instead.
#[cfg(test)]
fn tick_live_actor(actor: &mut IsoZombie, world: &mut ZombieWorld, st: &SceneState, marker: &mut Zombie, id: usize, observed_target: bool) -> Result<(), String> {
    if actor.sp.died_body { sync_live_marker(actor, marker); return Ok(()); }
    let sp = world.sp.as_mut().ok_or("missing single-player zombie world")?;
    sp.zombie_object_id = i32::try_from(id + 1).map_err(|_| "zombie id overflow")?;
    if observed_target && !actor.is_dead() && actor.current_state != Some(ZombieState::StaggerBack) {
        actor.sp.target = true;
        actor.time_since_seen_flesh = 0.0;
        actor.sp.last_target_seen_x = sp.player.x.floor() as i32;
        actor.sp.vector_to_target.x = sp.player.x - actor.character.moving.x;
        actor.sp.vector_to_target.y = sp.player.y - actor.character.moving.y;
    }
    // Original IsoGameCharacter.updateAnimationTimeDelta only skips invisible
    // animations below alpha .03; this desktop slice renders admitted actors.
    actor.tick_live_visual_sp(world, st, 1.0)?;
    sync_live_marker(actor, marker);
    Ok(())
}

/// IsoZombie.closeSneakBonusCoeff: the original temporary sprite tables,
/// transcribed from the pinned Java source. Preserve object traversal order.
fn shelter_for_sprite(name:&str,dir:char)->Option<f32>{
    let (directions,value)=match name{
        "trashcontainers_01_08"=>("NWSE",100.0f32),
        "trashcontainers_01_09"=>("NWSE",100.0f32),
        "trashcontainers_01_10"=>("NWSE",100.0f32),
        "trashcontainers_01_11"=>("NWSE",100.0f32),
        "trashcontainers_01_12"=>("NWSE",100.0f32),
        "trashcontainers_01_13"=>("NWSE",100.0f32),
        "trashcontainers_01_14"=>("NWSE",100.0f32),
        "trashcontainers_01_15"=>("NWSE",100.0f32),
        "f_bushes_1_96"=>("NWSE",100.0f32),
        "f_bushes_1_97"=>("NWSE",100.0f32),
        "f_bushes_1_98"=>("NWSE",100.0f32),
        "f_bushes_1_99"=>("NWSE",100.0f32),
        "f_bushes_1_100"=>("NWSE",100.0f32),
        "f_bushes_1_101"=>("NWSE",100.0f32),
        "f_bushes_1_102"=>("NWSE",100.0f32),
        "f_bushes_1_103"=>("NWSE",100.0f32),
        "f_bushes_1_104"=>("NWSE",100.0f32),
        "f_bushes_1_105"=>("NWSE",100.0f32),
        "f_bushes_1_106"=>("NWSE",100.0f32),
        "f_bushes_1_107"=>("NWSE",100.0f32),
        "f_bushes_1_108"=>("NWSE",100.0f32),
        "f_bushes_1_109"=>("NWSE",100.0f32),
        "f_bushes_1_110"=>("NWSE",100.0f32),
        "f_bushes_1_111"=>("NWSE",100.0f32),
        "f_bushes_2_0"=>("NWSE",100.0f32),
        "f_bushes_2_1"=>("NWSE",100.0f32),
        "f_bushes_2_2"=>("NWSE",100.0f32),
        "f_bushes_2_3"=>("NWSE",100.0f32),
        "f_bushes_2_4"=>("NWSE",100.0f32),
        "f_bushes_2_5"=>("NWSE",100.0f32),
        "f_bushes_2_6"=>("NWSE",100.0f32),
        "f_bushes_2_7"=>("NWSE",100.0f32),
        "f_bushes_2_10"=>("NWSE",100.0f32),
        "f_bushes_2_11"=>("NWSE",100.0f32),
        "f_bushes_2_12"=>("NWSE",100.0f32),
        "f_bushes_2_13"=>("NWSE",100.0f32),
        "f_bushes_2_14"=>("NWSE",100.0f32),
        "f_bushes_2_15"=>("NWSE",100.0f32),
        "f_bushes_2_16"=>("NWSE",100.0f32),
        "f_bushes_2_17"=>("NWSE",100.0f32),
        "vegetation_ornamental_01_0"=>("NWSE",100.0f32),
        "vegetation_ornamental_01_1"=>("NWSE",100.0f32),
        "vegetation_ornamental_01_2"=>("NWSE",100.0f32),
        "vegetation_ornamental_01_3"=>("NWSE",100.0f32),
        "vegetation_ornamental_01_4"=>("NWSE",100.0f32),
        "vegetation_ornamental_01_5"=>("NWSE",100.0f32),
        "vegetation_ornamental_01_6"=>("NWSE",100.0f32),
        "vegetation_ornamental_01_7"=>("NWSE",100.0f32),
        "vegetation_ornamental_01_10"=>("NWSE",100.0f32),
        "vegetation_ornamental_01_11"=>("NWSE",100.0f32),
        "vegetation_ornamental_01_12"=>("NWSE",100.0f32),
        "vegetation_ornamental_01_13"=>("NWSE",100.0f32),
        "fencing_01_96"=>("NWSE",100.0f32),
        "fencing_01_98"=>("NWSE",100.0f32),
        "fencing_01_100"=>("NWSE",100.0f32),
        "fencing_01_102"=>("NWSE",100.0f32),
        "fencing_01_32"=>("N",100.0f32),
        "fencing_01_33"=>("N",100.0f32),
        "fencing_01_34"=>("W",100.0f32),
        "fencing_01_35"=>("W",100.0f32),
        "fencing_01_36"=>("NW",100.0f32),
        "fencing_01_4"=>("W",60.0f32),
        "fencing_01_5"=>("N",60.0f32),
        "fencing_01_6"=>("NW",60.0f32),
        "carpentry_02_40"=>("W",100.0f32),
        "carpentry_02_41"=>("N",100.0f32),
        "carpentry_02_42"=>("NW",100.0f32),
        "carpentry_02_44"=>("W",100.0f32),
        "carpentry_02_45"=>("N",100.0f32),
        "carpentry_02_46"=>("NW",100.0f32),
        "carpentry_02_48"=>("W",100.0f32),
        "carpentry_02_49"=>("N",100.0f32),
        "carpentry_02_50"=>("NW",100.0f32),
        "fixtures_doors_fences_01_104"=>("W",100.0f32),
        "fixtures_doors_fences_01_105"=>("W",100.0f32),
        "fixtures_doors_fences_01_96"=>("W",100.0f32),
        "fixtures_doors_fences_01_97"=>("W",100.0f32),
        "fixtures_doors_fences_01_48"=>("W",100.0f32),
        "fixtures_doors_fences_01_49"=>("W",100.0f32),
        "fixtures_doors_fences_01_56"=>("W",100.0f32),
        "fixtures_doors_fences_01_57"=>("W",100.0f32),
        "fixtures_doors_fences_01_98"=>("N",100.0f32),
        "fixtures_doors_fences_01_99"=>("N",100.0f32),
        "fixtures_doors_fences_01_106"=>("N",100.0f32),
        "fixtures_doors_fences_01_107"=>("N",100.0f32),
        "fixtures_doors_fences_01_50"=>("N",100.0f32),
        "fixtures_doors_fences_01_51"=>("N",100.0f32),
        "fixtures_doors_fences_01_58"=>("N",100.0f32),
        "fixtures_doors_fences_01_59"=>("N",100.0f32),
        "fixtures_doors_fences_01_8"=>("W",100.0f32),
        "fixtures_doors_fences_01_9"=>("N",100.0f32),
        "fixtures_doors_fences_01_12"=>("W",100.0f32),
        "fixtures_doors_fences_01_13"=>("N",100.0f32),
        "fixtures_doors_fences_01_4"=>("W",100.0f32),
        "fixtures_doors_fences_01_5"=>("N",100.0f32),
        _=>return None,
    };
    directions.contains(dir).then_some(value/100.0)
}
pub fn sneak_shelter(st:&SceneState,p:(i32,i32,i32),z:(i32,i32,i32))->f32{
    let (dx,dy)=(z.0-p.0,z.1-p.1);
    let (dir,next,opposite)=if dx.abs()>dy.abs(){
        if dx>0{('E',(p.0+1,p.1,p.2),'W')}else{('W',(p.0-1,p.1,p.2),'E')}
    }else if dy>0{('S',(p.0,p.1+1,p.2),'N')}else{('N',(p.0,p.1-1,p.2),'S')};
    let coeff=|sq:(i32,i32,i32),d:char|st.get_grid_square(sq.0,sq.1,sq.2).and_then(|s|{
        s.objects.iter().find_map(|o|o.sprite.and_then(|r|st.world.sprites.sprite(r).name.as_deref())
            .and_then(|n|shelter_for_sprite(n,d)))
    });
    1.0-coeff(p,dir).or_else(||coeff(next,opposite)).unwrap_or(0.0)
}

/// Original male and female body mesh/texture assets. Each live actor has its
/// own mutable vertex/uniform buffers: queue.write_buffer followed by multiple
/// draws in one encoder must not overwrite another actor's pose or transform.
pub struct ZombieRenderers {
    clips: Rc<AnimationClips>,
    female: (ImportedSkinnedMesh, SkinningData),
    jobs: SyncSender<VisualKey>,
    results: Receiver<Result<ZombieOutfitVisual,String>>,
    pending: Option<(usize,VisualKey)>,
    actors: HashMap<usize, (VisualKey, CharacterRenderer)>,
    pub uploaded: u32,
    pub rendered: u32,
    pub prepare_ms: f64,
    cache_stats:std::sync::Arc<std::sync::Mutex<[crate::byte_cache::CacheStats;3]>>,
}

#[derive(Clone)]
struct VisualKey {
    generation: i32,
    female: bool,
    human: HumanVisual,
    items: Vec<ItemVisual>,
}
impl VisualKey {
    fn generation(actor:&IsoZombie)->Option<i32>{actor.character.descriptor.as_ref().map(|d|d.id)}
    fn new(actor:&IsoZombie)->Result<Self,String>{
        let (human,items)=native_render_visuals(actor)?;
        if human.skin_texture_name.is_none(){return Err("native zombie appearance not initialized".into());}
        Ok(Self{generation:Self::generation(actor).ok_or("missing zombie descriptor")?,female:actor.character.female,human,items})
    }
    fn matches(&self,actor:&IsoZombie)->bool{
        Self::generation(actor)==Some(self.generation)&&self.female==actor.character.female
            &&self.human==actor.character.human_visual
            &&actor.sp.live_outfit.as_ref().is_some_and(|o|
                self.items.iter().eq(o.garments.iter().map(|g|&g.visual)))
    }
}

/// The original actor owns both ordinary worn garments and damage visuals.
fn native_render_visuals(actor:&IsoZombie)->Result<(HumanVisual,Vec<ItemVisual>),String>{
    let human=actor.character.human_visual.clone();
    let items=actor.sp.live_outfit.as_ref().ok_or("missing live zombie outfit")?
        .garments.iter().map(|g|g.visual.clone()).collect();
    Ok((human,items))
}

impl ZombieRenderers {
    pub fn new(root: &Path, clips: Rc<AnimationClips>) -> Result<Self, String> {
        let source=clips.skinning_data().ok_or("missing native Human skeleton")?.clone();
        if clips.skinned_mesh().is_none(){return Err("missing native Human mesh".into());}
        let female=Self::load_female(root)?;
        let root=root.to_owned();
        // Own all Rc-based asset caches on the worker. Only original visual
        // inputs and fully composed CPU assets cross the bounded channel.
        let (jobs,rx)=mpsc::sync_channel::<VisualKey>(1);
        let (tx,results)=mpsc::sync_channel(1);
        let cache_stats=std::sync::Arc::new(std::sync::Mutex::new([crate::byte_cache::CacheStats::default();3]));
        let worker_stats=cache_stats.clone();
        std::thread::Builder::new().name("zombie-visual-preparation".into()).spawn(move||{
            let mut loader=ZombieOutfitVisualLoader::new(&root);
            while let Ok(key)=rx.recv(){
                let result=match &mut loader{
                    Ok(loader)=>loader.load_with_human(key.female,&key.human,&key.items,&source),
                    Err(e)=>Err(e.clone()),
                };
                if let Ok(loader)=&loader{if let Ok(mut stats)=worker_stats.lock(){*stats=loader.cache_stats();}}
                if tx.send(result).is_err(){break;}
            }
        }).map_err(|e|format!("starting zombie visual worker: {e}"))?;
        Ok(Self{clips,female,jobs,results,pending:None,actors:HashMap::new(),uploaded:0,rendered:0,prepare_ms:0.,cache_stats})
    }

    /// Prepare existing residents before the first interactive frame, and
    /// thereafter submit at most one completed outfit per redraw. A damage
    /// update retains its last complete visual until the new one is ready.
    /// The descriptor generation prevents showing a recycled slot's outfit.
    pub fn prepare(&mut self,device:&wgpu::Device,queue:&wgpu::Queue,format:wgpu::TextureFormat,
        player:&crate::desktop_player::DesktopPlayer,shared:&CharacterRenderer,blocking:bool)->Result<(),String>{
        let start=std::time::Instant::now();
        self.uploaded=0;
        self.rendered=0;
        let resident=||player.live_zombie_actors().filter(|(_,a)|!a.sp.died_body&&!a.sp.population_virtualization_pending);
        self.actors.retain(|id,(key,_)|player.resident_visual_actor(*id).is_some_and(|a|VisualKey::generation(a)==Some(key.generation)&&a.character.female==key.female));
        loop{
            if self.pending.is_some(){
                let result=if blocking {Some(self.results.recv().map_err(|_|"zombie visual worker stopped")?)}
                    else {match self.results.try_recv(){
                        Ok(r)=>Some(r),Err(TryRecvError::Empty)=>None,
                        Err(TryRecvError::Disconnected)=>return Err("zombie visual worker stopped".into()),
                    }};
                let Some(result)=result else{break;};
                let (id,key)=self.pending.take().expect("pending visual");
                if player.resident_visual_actor(id).is_some_and(|actor|key.matches(actor)){
                    let visual=result?;
                    for omitted in &visual.omitted{log::warn!("zombie {id} outfit: {omitted}");}
                    let mesh=if key.female{&self.female.0}else{self.clips.skinned_mesh().ok_or("missing native male body")?};
                    let mut renderer=shared.new_sharing(device,queue,mesh,&visual.rgba,visual.size)?;
                    renderer.set_equipment(device,queue,format,&visual.equipment)?;
                    self.actors.insert(id,(key,renderer));
                    self.uploaded+=1;
                }
            }
            // Prefer actors lacking a complete visual, then nearer actors,
            // with stable slot order as a tie breaker.
            let p=player.position();
            let next=resident().filter(|(id,a)|self.actors.get(id).is_none_or(|(key,_)|!key.matches(a)))
                .min_by(|(id,a),(other,b)|{
                    let dist=|a:&IsoZombie|{let m=&a.character.moving;(m.x-p.x).powi(2)+(m.y-p.y).powi(2)};
                    self.actors.contains_key(id).cmp(&self.actors.contains_key(other))
                        .then_with(||dist(a).total_cmp(&dist(b))).then_with(||id.cmp(other))
                });
            let Some((id,actor))=next else{break;};
            let key=VisualKey::new(actor)?;
            self.jobs.send(key.clone()).map_err(|_|"zombie visual worker stopped")?;
            self.pending=Some((id,key));
            if !blocking{break;}
        }
        self.prepare_ms=start.elapsed().as_secs_f64()*1000.;
        Ok(())
    }

    pub(crate) fn cache_stats(&self)->[crate::byte_cache::CacheStats;3]{self.cache_stats.lock().map(|s|*s).unwrap_or_default()}
    pub(crate) fn resource_stats(&self)->crate::character_renderer::InstanceResources{
        let mut out=crate::character_renderer::InstanceResources::default();
        for (_,renderer) in self.actors.values(){out.add(renderer.instance_resources());}
        out
    }
    pub fn pending_visuals(&self)->usize{usize::from(self.pending.is_some())}

    fn load_female(root: &Path) -> Result<(ImportedSkinnedMesh, SkinningData), String> {
        // Base.FemaleBody in scripts/generated/models_characters.txt.
        let path = root.join("media/models_X/Skinned/FemaleBody.x");
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let imported = assimp::import_file(&path.to_string_lossy(), &bytes, "mesh")?;
        let processed = ProcessedAiScene::process(&ProcessedAiSceneParams::create(&imported))?;
        let mesh = processed.skinned_mesh.ok_or("missing original female body mesh")?;
        let s = processed.skeleton.ok_or("missing original female body skeleton")?;
        let skin = SkinningData::new(s.clips, s.bind_pose, s.inv_bind_pose, &s.skin_offset_matrices, s.skeleton_hierarchy, s.bone_indices)?;
        Ok((mesh, skin))
    }

    /// Draw into the same world depth attachment as the player and terrain.
    /// Dead actors' final poses are only available until native becomeCorpse;
    /// corpse world registration/rendering is a separate missing slice.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView, _format: wgpu::TextureFormat, depth: &wgpu::TextureView,
        actor: &IsoZombie, id: usize, mut view: CharacterView, depth_center: [f32;2]) -> Result<(), String> {
        // The original corpse leaves the live animated population. Do not
        // retain its old GPU equipment and skin allocation indefinitely.
        // Corpse meshes are a separate (still unsupported) render pipeline.
        if actor.sp.died_body { self.actors.remove(&id); return Ok(()); }
        let Some(pose) = actor.live_visual_pose() else { return Ok(()); };
        let angle = actor.live_visual_angle().ok_or("missing native zombie angle")?;
        let female = actor.character.female;
        let Some((key,renderer))=self.actors.get_mut(&id) else{return Ok(());};
        if VisualKey::generation(actor)!=Some(key.generation)||female!=key.female{return Ok(());}
        let source=self.clips.skinning_data().ok_or("missing native zombie skinning")?;
        let skin=if female{&self.female.1}else{source};
        let palette = pose.skin_transforms(source, skin)?;
        let p = &actor.character.moving;
        view.position = [p.x, p.y, p.z];
        view.rendered_angle = angle;
        view.square_depth = Some(crate::world_depth::square_depth(depth_center, view.position));
        self.rendered+=1;
        renderer.render_equipped(device, queue, encoder, target, &palette, view, Some(depth),pose,source)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use zomboid_engine::{java::Random, zombie::{
        characters::{action::action_group::ActionGroups, iso_zombie::{Lore, ZombieAnimAssets},
            iso_zombie_sp::{PlayerStandIn, SinglePlayerWorld}, survivor_factory::SurvivorFactory},
        core::{random::rand_abstract::RandAbstract, skinnedmodel::{
            advancedanimation::{advanced_animator::load_defaults, animation_set::AnimationSets},
            population::outfit_rng::OutfitRng}},
        zomboid_file_system::ZomboidFileSystem,
    }};

    #[test]
    #[ignore = "requires installed Project Zomboid 42.21 (PZ_ROOT)"]
    fn real_live_zombie_pose_and_root_motion() -> Result<(), String> {
        let root = PathBuf::from(std::env::var_os("PZ_ROOT").ok_or("PZ_ROOT")?);
        let fs = ZomboidFileSystem::init(&root)?;
        let (clips, _) = AnimationClips::load_with_keyframes(&fs, "Human")?;
        let clips = Rc::new(clips);
        let (motion_scale, rotation_scale) = load_defaults(&fs)?;
        let mut groups = ActionGroups::default();
        let mut sets = AnimationSets::default();
        let anim_assets = ZombieAnimAssets {action_group:groups.get_action_group_rc(&fs,"zombie"),
            anim_set:sets.get_animation_set_rc(&fs,"zombie",false)?,
            crawler_action_group:groups.get_action_group_rc(&fs,"zombie-crawler"),
            crawler_anim_set:sets.get_animation_set_rc(&fs,"zombie-crawler",false)?,
            clips:clips.clone(), motion_scale, rotation_scale};
        // Same ordinary outdoor start as the independent zombieai oracle.
        let scene = zomboid_scene::scene::load_streaming(&root,None,8280.5,11670.5,2,false).map_err(|e|e.to_string())?;
        let st = scene.state.as_ref().ok_or("missing native scene")?;
        let mut outfit_rng = OutfitRng::default();
        outfit_rng.set_seed(12345);
        let mut world = ZombieWorld {player_combat:None,rand:RandAbstract::new(Random::new(12345)), outfit_rng,
            lore:Lore{speed:2,sprinter_percentage:33,strength:2,cognition:3,door_opening_percentage:33,
                crawl_under_vehicle:5,memory:2,sight:2,hearing:2,active_only:1},
            survivors:SurvivorFactory{female_forenames:vec!["Test".into()],male_forenames:vec!["Test".into()],surnames:vec!["Fixture".into()]},
            survivor_id_count:0,multiplier:1.6,raining:false,anim_assets:Some(anim_assets),
            sp:Some(SinglePlayerWorld{player:PlayerStandIn{x:8282.5,y:11670.5,z:0.,width:0.24,health:1.,critical_hit:false,dead:Default::default()},
                bodies:Default::default(),could_see:false,sound_disabled:false,damage_assets:Default::default(),clothing_degradation:3,
                loaded_chunks:st.chunks.iter().map(|c|(c.wx,c.wy)).collect(),alias:Rc::new(st.world.alias.clone()),sprites:Rc::new(st.world.sprites.clone()),
                zombie_object_id:1,game_sounds:Some(Rc::new(st.world.scripts.game_sounds.clone())),blood_level:3,corpses:Default::default(),
                thump:Default::default(),thump_no_chasing:false,trigger_house_alarm:false,zombies_fence_lunge:true,
                fence_thumpers_required:3,fence_damage_multiplier:1.0,broken_fences:None,bent_fences:None,bent_fence_tiles:Some(Rc::new(Default::default())),crowd:Default::default(),square_zombies:Default::default(),attackers:Vec::new(),dropped_items:None})};
        let mut marker = Zombie::new(8280.5,11670.5,0,0.);
        let mut actor = prepare_live_actor(&mut world,st,&marker,0)?;
        actor.enable_live_pathfinding();
        tick_live_actor(&mut actor,&mut world,st,&mut marker,0,false)?;
        let initial = actor.live_visual_pose().ok_or("visible zombie did not produce a pose on first tick")?.model_transforms.clone();
        let texture = actor.character.human_visual.skin_texture_name.as_deref().ok_or("missing body texture")?;
        crate::character_renderer::load_body_texture(&root,texture)?;
        let skin = clips.skinning_data().ok_or("missing source skeleton")?;
        let (_,female) = ZombieRenderers::load_female(&root)?;
        assert_eq!(actor.live_visual_pose().ok_or("missing pose")?.skin_transforms(skin,&female)?.len(),female.num_bones());
        let start = marker.x;
        let mut saw_locomotion = false;
        let mut changed_pose = false;
        // Controlled visibility input for this animation regression. Use the
        // native path API; do not accidentally exercise the headless stub.
        actor.sp.target=true;
        actor.sp.can_see_target=true;
        actor.request_live_player_path(&world,st,[8282.5,11670.5,0.])?;
        for tick in 0..90 {
            tick_live_actor(&mut actor,&mut world,st,&mut marker,0,true)?;
            if tick < 10 || tick % 20 == 0 {
                let tracks = actor.anim.as_ref().map(|a| a.animator.tracks().iter().map(|t| (t.name.clone(),t.get_current_track_time(),t.get_blend_weight(),t.get_deferred_movement_bone_idx(),t.get_deferred_movement_diff(),t.get_deferred_bone_weight())).collect::<Vec<_>>());
                let motion = actor.sp.anim_player.as_mut().map(|p| p.get_deferred_movement(false));
                eprintln!("tick={tick} pos=({}, {}) state={:?} motion={motion:?} tracks={tracks:?}",marker.x,marker.y,actor.current_state);
            }
            saw_locomotion |= matches!(actor.current_state,Some(ZombieState::Lunge|ZombieState::WalkToward));
            changed_pose |= actor.live_visual_pose().ok_or("missing live pose")?.model_transforms != initial;
            if saw_locomotion && changed_pose && (marker.x-start).abs()>0.01 {break;}
        }
        assert!(saw_locomotion && changed_pose && (marker.x-start).abs()>0.01,"native graph did not move: state={:?}, x={}",actor.current_state,marker.x);
        assert_eq!(marker.x,actor.character.moving.x);
        assert_eq!(marker.y,actor.character.moving.y);
        assert_eq!(marker.combat_health,Some(actor.character.health));
        Ok(())
    }
}

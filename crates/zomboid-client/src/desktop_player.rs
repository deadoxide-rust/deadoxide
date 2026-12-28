//! Desktop integration of the controlled local human. Saved-player rows
//! supply spawn coordinates, appearance, admitted inventory and stats; native export
//! rewrites supported fields and preserves the original remaining record.
use crate::desktop_vehicles::SeatView;
use crate::zombie_outfit_visual::ZombieOutfitVisualLoader;
use crate::{
    character_renderer::equipment_visual::{EquipmentAssetLoader, EquipmentVisual, Hand},
    character_renderer::{load_body_texture, CharacterRenderer},
    desktop_inventory::{DesktopInventory, InventoryColumn},
    player_scene::PlayerCollision,
};
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    path::{Path, PathBuf},
};
use zomboid_engine::{
    java::Random,
    org::lwjgl::util::vector::matrix4f::Matrix4f,
    org::uncommons::maths::random::cellular_automaton_rng::CellularAutomatonRng,
    zombie::{
        characters::{
            live_body::MedicineEffects,
            player_collision::CharacterContact,
            player_combat::{
                self, ShoveDamageInput, ShoveForceInput, ShoveOwner, ShoveTarget, ShoveWeapon,
            },
            player_context::{
                context_press_milliseconds, intact_window_context, ContextAction, ContextKey,
            },
            player_controller::{
                PlayerController, PlayerFrameTime, PlayerLocomotionAssets, ShoveInitiationFacts,
            },
            player_rope::RopeExit,
            player_runtime::{
                BareHandsIdentity, FootInjuryInputs, LocalPlayer, LocalPlayerInput,
                LocalPlayerSpawn,
            },
            player_window::{WindowAuxAction, WindowMutation},
            stats::CharacterStat,
            survivor_desc::SurvivorDesc,
            survivor_factory::SurvivorFactory,
            traits::character_traits::CharacterTraits,
        },
        core::{
            random::rand_abstract::RandAbstract,
            skinnedmodel::{
                model::{
                    jassimp::{
                        imported_skinned_mesh::ImportedSkinnedMesh,
                        processed_ai_scene::{ProcessedAiScene, ProcessedAiSceneParams},
                    },
                    skinning_data::SkinningData,
                },
                visual::{human_visual::HumanVisual, item_visual::ItemVisual},
            },
            translator::Translator,
        },
        game_time::GameTime,
        inventory::runtime::{
            spawn_items::{on_new_game, SpawnCharacter, SpawnHost},
            world::Scripts,
        },
        iso::{iso_directions::IsoDirections, iso_grid_square::GetSquare},
        lua::character_spawn::SelectedCharacter,
        scripting::objects::moodle_type::MoodleType,
        zomboid_file_system::ZomboidFileSystem,
    },
};
#[path = "ambience.rs"]
pub(crate) mod ambience;
#[path = "desktop_blood.rs"]
mod blood;
#[path = "desktop_body.rs"]
mod body;
#[path = "desktop_metal_context.rs"]
mod metal_context;
#[path = "player_sound.rs"]
pub(crate) mod player_sound;
use metal_context::DoorMetalJob;
#[path = "desktop_door_context.rs"]
mod door_context;
use door_context::DoorContextJob;
use zomboid_engine::zombie::iso::lighting_lights::LightItem;
use zomboid_engine::zombie::lua::exposed_doors::BehaviorResult;
#[path = "desktop_combat.rs"]
mod combat;
use combat::DesktopCombat;
#[path = "desktop_mirror.rs"]
mod desktop_mirror;
#[path = "desktop_firearm.rs"]
mod firearm;
use firearm::DesktopFirearm;
use zomboid_scene::{
    scene::{DoorTarget, FloorGlassTarget, Mover, RopeTarget, RopeTransition, Scene, WindowTarget},
    sim::{GameClock, Player, ShoveContact, Zombie, TICK_HZ},
};

/// Bounded world menu actions. The original menu widget owns selection;
/// the host validates a resident adjacent object and exact inventory handles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowMenuAction {
    Toggle,
    Climb,
    Smash,
    RemoveGlass,
    ToggleCurtain,
    AddSheet,
    RemoveSheet,
    Barricade,
    Unbarricade,
    MetalSheet,
    MetalBars,
    RemoveMetal,
}
/// The equipment state the uploaded equipment visuals were built from.
type EquipmentKey = (
    Option<usize>,
    Option<usize>,
    Vec<usize>,
    bool,
    zomboid_engine::zombie::characters::exercise::HandModels,
    Vec<zomboid_engine::zombie::characters::exercise::AttachedModel>,
);

#[derive(Clone, Debug, Default)]
struct WindowMaterials {
    required: Vec<usize>,
    consume: Vec<usize>,
    returned: Option<(&'static str, Option<i32>)>,
}

/// The clothing `IsoGameCharacter.Dressup` made of a new character's descriptor, kept in an arena of its own beside the
/// live inventory: the live equipment cannot wear general clothing yet and the avatar already draws these items, so
/// the outfit exists only for the save (`new_game_save::write_player`).
#[derive(Clone)]
pub struct NewOutfit {
    pub inventory: zomboid_engine::zombie::characters::player_inventory::PlayerInventory,
    pub worn: Vec<(
        zomboid_engine::zombie::scripting::objects::resource_location::ResourceLocation,
        zomboid_engine::zombie::inventory::runtime::ItemId,
    )>,
}

pub struct DesktopPlayer {
    pub controller: PlayerController,
    pub inventory_ui: DesktopInventory,
    ambience: ambience::AmbienceState,
    /// Set for a new character only.
    pub new_outfit: Option<NewOutfit>,
    saved_inventory_origin: Option<zomboid_engine::zombie::characters::iso_player::PlayerData>,
    saved_inventory_db: Option<PathBuf>,
    saved_hand_protection: Option<[bool; 2]>,
    saved_worn_protection: Option<bool>,
    /// The body and worn visuals the outfit compositor left out, with the reason.
    pub outfit_omitted: Vec<String>,
    door_metal_job: Option<DoorMetalJob>,
    door_context_job: Option<DoorContextJob>,
    /// The walk a script asked for last, by its number, and how it stands.
    pub lua_walk: Option<(u32, BehaviorResult)>,
    /// A script's climb or blow, and for how many ticks it still waits for the player to stand still
    script_move: Option<(zomboid_engine::zombie::lua::exposed_doors::PlayerMove, u32)>,
    /// IsoPlayer.DoAttack: one press of the attack button in the next tick
    pub(crate) script_attack: bool,
    pending_metal: Option<zomboid_scene::scene::metal_barricade::MetalBarricadeAction>,
    metal_publication: Option<zomboid_scene::scene::metal_barricade::MetalBarricadeMutation>,
    pending_lock: Option<(
        zomboid_scene::scene::locks::LockTarget,
        zomboid_scene::scene::locks::LockAction,
        f32,
    )>,
    pending_lock_identity: Option<(usize, i32, usize)>,
    ready_lock: Option<(
        zomboid_scene::scene::locks::LockTarget,
        zomboid_scene::scene::locks::LockAction,
    )>,
    assets: PlayerLocomotionAssets,
    pub collision: PlayerCollision,
    /// The player sits in a vehicle, whose forward direction this is
    pub seated: Option<zomboid_engine::zombie::iso::vector2::Vector2>,
    /// That vehicle, for the camera
    pub vehicle: Option<SeatView>,
    /// IsoPlayer.mechanicsItem as the session's Lua left it (None: never told)
    pub mechanics_item: Option<std::collections::BTreeMap<i64, i64>>,
    /// The lights the session's player holds or wears (None: no session, `light_items` asks this player's inventory)
    pub light_items: Option<Vec<LightItem>>,
    rng: RandAbstract<Random>,
    combat: DesktopCombat,
    body: body::DesktopBody,
    firearm: DesktopFirearm,
    mirror: desktop_mirror::Mirror,
    shove_weapon: ShoveWeapon,
    shove_damage_bounds: (f32, f32),
    shove_endurance_mod: f32,
    shove_weight: f32,
    shove_uses_endurance: bool,
    texture: (Vec<u8>, u32, u32),
    appearance_visuals: Vec<EquipmentVisual>,
    female: bool,
    body_mesh: Option<ImportedSkinnedMesh>,
    body_skin: Option<SkinningData>,
    equipment_root: PathBuf,
    equipment_loader: RefCell<Option<EquipmentAssetLoader>>,
    equipment_visuals: RefCell<Vec<EquipmentVisual>>,
    equipment_key: RefCell<Option<EquipmentKey>>,
    equipment_uploaded: Cell<bool>,
    previous_run: bool,
    auto_drink: bool,
    context_key: ContextKey,
    door_waiting: Option<DoorTarget>,
    context_feedback: Option<&'static str>,
    /// The interact key found nothing to use: milliseconds it has been down (the Lua event OnContextKey)
    context_nothing: Option<i32>,
    window_target: Option<WindowTarget>,
    window_waiting: Option<(WindowTarget, WindowMutation)>,
    window_materials: WindowMaterials,
    floor_glass_target: Option<FloorGlassTarget>,
    floor_glass_waiting: Option<(FloorGlassTarget, usize)>,
    // Independent original Lua generator for the native hosted pickup action.
    // The controlled runtime is deterministically seeded, not a full world RNG snapshot.
    pickup_lua_rng: Option<RandAbstract<CellularAutomatonRng>>,
    collision_tick: u64,
    last_bump_tick: Option<u64>,
    rope_target: Option<RopeTarget>,
}

/// The files the player is made from: the loading screen reads them ahead, the animation set on another thread.
pub struct PlayerFiles {
    pub fs: ZomboidFileSystem,
    pub animation_set:
        zomboid_engine::zombie::core::skinnedmodel::advancedanimation::animation_set::AnimationSet,
}

impl PlayerFiles {
    pub fn load(root: &Path) -> Result<Self, String> {
        let fs = ZomboidFileSystem::init_again(root)?;
        let animation_set = PlayerLocomotionAssets::load_animation_set(&fs)?;
        Ok(Self { fs, animation_set })
    }
}

/// ClimbThroughWindowState.setParams: straight through, over the furniture behind the window, or a fall.
fn request_window_climb(
    c: &mut PlayerController,
    scene: &Scene,
    t: WindowTarget,
) -> Result<(), String> {
    let floor = scene.window_climb_floor(t)?;
    let ((_, landing), counter) = scene.window_climb_positioning(t)?;
    let ((start, end), glass) = (t.span, t.smashed && !t.glass_removed);
    if !floor {
        c.request_window_fall(start, end, glass)
    } else if counter {
        c.request_window_counter_climb(start, end, landing, glass)
    } else {
        c.request_window_climb_with_glass(start, end, glass)
    }
}

impl DesktopPlayer {
    /// IsoGameCharacter.getActiveLightItems
    pub fn light_items(&self) -> Vec<LightItem> {
        let own = || self.controller.player.inventory.active_light_items();
        self.light_items.clone().unwrap_or_else(own)
    }

    pub fn new(
        root: &Path,
        scene: &Scene,
        spawn: Player,
        world_clock: Option<&GameClock>,
    ) -> Result<Self, String> {
        Self::new_with_character(root, scene, spawn, world_clock, None)
    }

    pub fn from_world(
        root: &Path,
        scene: &Scene,
        spawn: Player,
        clock: Option<&GameClock>,
        selected: Option<&SelectedCharacter>,
        saved: Option<(&zomboid_content::save::SavedPlayer, &Path)>,
        files: Option<PlayerFiles>,
    ) -> Result<Self, String> {
        let Some((row, path)) = saved else {
            return Self::with_appearance(root, scene, spawn, clock, selected, None, files);
        };
        let db = if path.is_dir() {
            path.join("players.db")
        } else {
            path.to_owned()
        };
        let scripts = &scene
            .state
            .as_ref()
            .ok_or("missing engine world")?
            .world
            .scripts;
        let mut loaded =
            zomboid_engine::zombie::characters::iso_player::player_db::load_saved_player(
                root,
                &db,
                i32::try_from(row.id).map_err(|e| e.to_string())?,
                scripts,
            )?;
        crate::new_game_save::drop_misfiled_clothes(&mut loaded.character.visual);
        let (character, worn) = SelectedCharacter::from_saved_player(root, &loaded, scripts)?;
        Self::with_appearance(
            root,
            scene,
            spawn,
            clock,
            Some(&character),
            Some((&loaded, &worn)),
            files,
        )
    }

    pub fn new_with_character(
        root: &Path,
        scene: &Scene,
        spawn: Player,
        world_clock: Option<&GameClock>,
        character: Option<&SelectedCharacter>,
    ) -> Result<Self, String> {
        Self::with_appearance(root, scene, spawn, world_clock, character, None, None)
    }

    fn with_appearance(
        root: &Path,
        scene: &Scene,
        spawn: Player,
        world_clock: Option<&GameClock>,
        character: Option<&SelectedCharacter>,
        saved: Option<(
            &zomboid_engine::zombie::characters::iso_player::IsoPlayer,
            &[ItemVisual],
        )>,
        files: Option<PlayerFiles>,
    ) -> Result<Self, String> {
        crate::start_phase("DesktopPlayer: begin");
        let PlayerFiles { fs, animation_set } =
            files.map_or_else(|| PlayerFiles::load(root), Ok)?;
        crate::start_phase("DesktopPlayer: PlayerFiles");
        let assets = PlayerLocomotionAssets::load_with_set(&fs, animation_set)?;
        if let Err(e) = assets.preload_movement_clips() {
            log::warn!("animation preload: {e}");
        }
        crate::start_phase("DesktopPlayer: PlayerLocomotionAssets::load");
        let female = character.is_some_and(|c| c.descriptor.female);
        let (body_mesh, body_skin) = if female {
            let path = root.join("media/models_X/Skinned/FemaleBody.x");
            let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let imported = zomboid_engine::native::assimp::import_file(
                &path.to_string_lossy(),
                &bytes,
                "mesh",
            )?;
            let processed = ProcessedAiScene::process(&ProcessedAiSceneParams::create(&imported))?;
            let mesh = processed
                .skinned_mesh
                .ok_or("installed female body has no skinned mesh")?;
            let skeleton = processed
                .skeleton
                .ok_or("installed female body has no skeleton")?;
            let skin = SkinningData::new(
                skeleton.clips,
                skeleton.bind_pose,
                skeleton.inv_bind_pose,
                &skeleton.skin_offset_matrices,
                skeleton.skeleton_hierarchy,
                skeleton.bone_indices,
            )?;
            (Some(mesh), Some(skin))
        } else {
            (None, None)
        };
        if let Some(target) = &body_skin {
            let names = |skin: &SkinningData| {
                skin.bone_indices
                    .iter()
                    .map(|(name, _)| name.to_owned())
                    .collect::<HashSet<_>>()
            };
            if names(assets.skinning()) != names(target) {
                return Err("female body and Human animation skeleton bone names differ".into());
            }
        }
        let skin_name = character.map_or("MaleBody01", |c| c.skin_texture.as_str());
        let mut texture = load_body_texture(root, skin_name)?;
        // the new character's clothes, for its first look
        let new_clothes = character
            .filter(|_| saved.is_none())
            .map(|c| {
                c.clothing
                    .iter()
                    .map(|item| ItemVisual {
                        full_type: item.asset.clone(),
                        clothing_item_name: item.asset.clone(),
                        tint: Some(item.tint.map(i32::from)),
                        texture_choice: item.texture_choice.map_or(-1, |v| v as i32),
                        base_texture: item.base_texture.map_or(-1, |v| v as i32),
                        ..ItemVisual::default()
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let render_skinning = body_skin.as_ref().unwrap_or_else(|| assets.skinning());
        let scripts = Scripts::new(
            &scene
                .state
                .as_ref()
                .ok_or("missing engine world")?
                .world
                .scripts,
        );
        let registry_id = scripts.registry_id("Base.BareHands");
        let index = scripts
            .find_item("Base.BareHands")
            .ok_or("missing Base.BareHands script")?;
        if !scripts.item(index).components.is_empty() {
            return Err("Base.BareHands has unsupported components".into());
        }
        let bare_hands = scripts.item(index);
        use zomboid_engine::zombie::scripting::item::Value;
        let shove_endurance_mod = match bare_hands.get("enduranceMod") {
            Some(Value::F32(v)) if v.is_finite() && *v >= 0.0 => *v,
            _ => return Err("invalid BareHands enduranceMod".into()),
        };
        let shove_uses_endurance = match bare_hands.get("useEndurance") {
            Some(Value::Bool(v)) => *v,
            _ => return Err("missing BareHands useEndurance".into()),
        };
        let shove_weight = bare_hands
            .unported
            .iter()
            .rev()
            .find(|(name, _)| name == "weight")
            .and_then(|(_, v)| v.parse::<f32>().ok())
            .filter(|v| v.is_finite() && *v >= 0.0)
            .ok_or("missing original BareHands weight")?;
        let mut rng = RandAbstract::new(Random::new(
            zomboid_engine::zombie::core::random::pz_seed_generator::seed(1),
        ));
        let descriptor = character.map_or_else(
            || SurvivorDesc {
                female: false,
                ..Default::default()
            },
            |c| c.descriptor.clone(),
        );
        let mut player = LocalPlayer::new(
            &mut rng,
            LocalPlayerSpawn {
                x: spawn.x.floor() as i32,
                y: spawn.y.floor() as i32,
                z: spawn.z,
                descriptor: Some(descriptor),
                last_stand: false,
            },
            &mut 0,
            |r| BareHandsIdentity::create_plain(r, registry_id, None),
            |_, desc| {
                if let Some((saved, _)) = saved {
                    return Ok(saved.character.visual.clone());
                }
                let color = |value: Option<
                    zomboid_engine::zombie::core::immutable_color::ImmutableColor,
                >| {
                    value.map(|c| [c.r, c.g, c.b].map(|v| (v.clamp(0.0, 1.0) * 255.0) as i32))
                };
                Ok(HumanVisual {
                    skin_color: color(desc.human_visual.skin_color),
                    skin_texture: desc.human_visual.skin_texture,
                    skin_texture_name: desc
                        .human_visual
                        .skin_texture_name
                        .clone()
                        .or(Some(skin_name.into())),
                    zombie_rot_stage: desc.human_visual.zombie_rot_stage,
                    hair_model: desc.human_visual.hair_model.clone(),
                    beard_model: desc.human_visual.beard_model.clone(),
                    hair_color: color(desc.human_visual.hair_color),
                    beard_color: color(desc.human_visual.beard_color),
                    natural_hair_color: color(desc.human_visual.natural_hair_color),
                    natural_beard_color: color(desc.human_visual.natural_beard_color),
                    body_hair: desc.human_visual.body_hair,
                    non_attached_hair: desc.human_visual.non_attached_hair.clone(),
                    ..Default::default()
                })
            },
            |_, _| Ok(()),
        )?;
        if let Some(character) = character.filter(|_| saved.is_none()) {
            let mut traits = CharacterTraits::default();
            for trait_id in &character.traits {
                traits.add(trait_id.clone());
            }
            player.traits = traits;
        }
        // A save already contains the resulting stats and XP. Only a new
        // character needs the initial perk setup.
        if let Some((saved, _)) = saved {
            player
                .base
                .set_forward_iso_direction(IsoDirections::from_index(saved.character.moving.dir))?;
            player.sneaking = saved.character.sneaking;
            player.traits = saved.character.traits.clone();
            player.stats = saved.character.stats.clone();
            player.body_damage = saved.character.body_damage.clone();
            player.xp = saved.character.xp.clone();
            player.fitness = saved.fitness.clone();
            player.nutrition = saved.nutrition;
            player.effects = MedicineEffects::of(&saved.character);
            player.asleep = saved.character.asleep;
        } else if let Some(character) = character {
            // IsoWorld.init: the new player's `setDir(IsoDirections.SE)`
            player.base.set_forward_iso_direction(IsoDirections::SE)?;
            // IsoGameCharacter.applyTraits: initial levels, XP and descriptor boosts
            player.initialize_starting_perks(&character.trait_xp)?;
        } else {
            player.initialize_neutral_perks()?;
        }
        let mut appearance_visuals = Vec::new();
        let mut outfit_omitted = Vec::new();
        if let Some(character) = character {
            let mut outfits = ZombieOutfitVisualLoader::new(root)?;
            let outfit = if let Some((saved, worn)) = saved {
                let mut human = saved.character.visual.clone();
                human.skin_texture_name = Some(skin_name.to_owned());
                outfits.load_with_human(female, &human, worn, render_skinning)?
            } else {
                outfits.load(female, skin_name, &new_clothes, render_skinning)?
            };
            for omitted in &outfit.omitted {
                log::warn!("avatar clothing skipped: {omitted}");
            }
            outfit_omitted.clone_from(&outfit.omitted);
            texture = (outfit.rgba, outfit.size.0, outfit.size.1);
            appearance_visuals.extend(outfit.equipment);
            let features = EquipmentAssetLoader::new(root, female)?;
            for feature in [&character.hair, &character.beard].into_iter().flatten() {
                match features.load_menu_feature(
                    &feature.model,
                    &feature.texture,
                    feature.tint,
                    render_skinning,
                ) {
                    Ok(visual) => appearance_visuals.push(visual),
                    Err(error) => {
                        log::warn!("selected avatar feature {} skipped: {error}", feature.model)
                    }
                }
            }
        }
        let square = scene
            .current_square(spawn.x, spawn.y, spawn.z as f32)
            .ok_or("player spawn has no resident square")?;
        player.set_resolved_position(spawn.x, spawn.y, spawn.z as f32, Some(square));
        crate::start_phase("DesktopPlayer: LocalPlayer + script setup");
        let mut controller = PlayerController::new(player, &assets)?;
        crate::start_phase("DesktopPlayer: PlayerController::new");
        let collision = PlayerCollision::new(scene, &controller.player)?;
        // GameTime.getMultiplier is 1.6 at normal speed and 30 Hz; use the ported
        // calculation rather than multiplying the root displacement by frame time.
        let time = Self::frame_time(&assets, world_clock)?;
        // Prime the idle animation at the actual spawn.
        let rates = collision.rates(scene, &controller.player)?;
        let delta = controller.begin_tick(LocalPlayerInput::default(), &rates, time)?;
        if delta.get_length_squared() != 0.0 {
            return Err("unexpected deferred motion before first animation update".into());
        }
        controller.finish_tick(time, rates.in_room, &mut rng)?;
        let inventory_ui = DesktopInventory::new(None, false)?;
        // A saved player's inventory comes from the save; only a new character gets the starting items.
        if let Some(character) = character.filter(|_| saved.is_none()) {
            // media/lua/shared/Items/SpawnItems.OnNewGame (zomboid_engine::zombie::inventory::runtime::spawn_items).
            // PLACEHOLDER: the sandbox StarterKit, the Darkwallow Lake, Bunker and Ranch grants and a DogTag in the
            // starting inventory are not ported; the draws come from the sim `rng`, not the original's unseeded Rand.
            let scripts = inventory_ui.scripts(scene)?;
            let state = scene.state.as_ref().ok_or("missing engine world")?;
            let meta = &state.world.meta_grid;
            let building_key = meta
                .get_room_at(spawn.x.floor() as i32, spawn.y.floor() as i32, spawn.z)
                .and_then(|r| meta.room(r).building)
                .map(|b| meta.building(b).key_id);
            let mut translator = Translator::new(root);
            translator.languages.init(root);
            translator
                .load_files()
                .map_err(|e| format!("starting items translation: {e:?}"))?;
            let names =
                std::fs::read_to_string(root.join("media/lua/shared/NPCs/MainCreationMethods.lua"))
                    .map_err(|e| e.to_string())?;
            let survivors = SurvivorFactory::from_main_creation_methods(&names, &mut |k| {
                translator.get_text(k, &[])
            })?;
            let profession = character
                .descriptor
                .profession
                .rsplit(':')
                .next()
                .map(str::to_ascii_lowercase);
            let known_traits = character
                .traits
                .iter()
                .map(|t| t.path.clone())
                .collect::<Vec<_>>();
            let who = SpawnCharacter {
                forename: &character.descriptor.forename,
                surname: &character.descriptor.surname,
                profession: profession.as_deref().filter(|p| !p.is_empty()),
                traits: &known_traits,
                building_key,
            };
            let mut lua_rand = RandAbstract::new(Random::new(i64::from(rng.next(i32::MAX))));
            let player = &mut controller.player;
            let root_container = player.inventory.root;
            player.inventory.with_world_rng(
                &scripts,
                assets.inventory_sandbox(),
                &Self::inventory_clock(world_clock),
                assets.equipped_encumbrance_multiplier(),
                &mut rng,
                |w| {
                    let mut host = SpawnHost {
                        survivors: &survivors,
                        translator: &mut translator,
                    };
                    on_new_game(w, root_container, &who, &mut host, &mut lua_rand)
                },
            )?;
        }
        // IsoGameCharacter.Dressup(desc) runs in the IsoPlayer constructor, before OnNewGame: the descriptor's worn
        // items become inventory items. Drawn after the starting items so that their draws stay as they were.
        let new_outfit = match character.filter(|c| saved.is_none() && !c.worn.is_empty()) {
            Some(character) => {
                let manager = &scene
                    .state
                    .as_ref()
                    .ok_or("missing engine world")?
                    .world
                    .scripts;
                let scripts = Scripts::new_with_clothing(manager, root)?;
                let mut inventory =
                    zomboid_engine::zombie::characters::player_inventory::PlayerInventory::new(
                        i64::from(rng.next(i32::MAX)),
                    );
                let outfit_root = inventory.root;
                let worn = inventory.with_world(
                    &scripts,
                    assets.inventory_sandbox(),
                    &Self::inventory_clock(world_clock),
                    assets.equipped_encumbrance_multiplier(),
                    |w| w.dress_up(outfit_root, &character.worn),
                )?;
                Some(NewOutfit { inventory, worn })
            }
            None => None,
        };
        Ok(Self {
            controller,
            inventory_ui,
            ambience: ambience::AmbienceState::default(),
            new_outfit,
            saved_inventory_origin: None,
            saved_inventory_db: None,
            saved_hand_protection: None,
            saved_worn_protection: None,
            outfit_omitted,
            door_metal_job: None,
            door_context_job: None,
            lua_walk: None,
            script_move: None,
            script_attack: false,
            seated: None,
            vehicle: None,
            mechanics_item: None,
            light_items: None,
            pending_metal: None,
            metal_publication: None,
            pending_lock: None,
            pending_lock_identity: None,
            ready_lock: None,
            assets,
            collision,
            rng,
            combat: DesktopCombat::default(),
            body: Default::default(),
            firearm: DesktopFirearm::default(),
            mirror: Default::default(),
            shove_weapon: ShoveWeapon::from_bare_hands_item(scripts.item(index))?,
            shove_damage_bounds: ShoveWeapon::bare_hands_damage_bounds(scripts.item(index))?,
            shove_endurance_mod,
            shove_uses_endurance,
            shove_weight,
            texture,
            appearance_visuals,
            female,
            body_mesh,
            body_skin,
            equipment_root: root.to_owned(),
            equipment_loader: RefCell::new(None),
            equipment_visuals: RefCell::new(Vec::new()),
            equipment_key: RefCell::new(None),
            equipment_uploaded: Cell::new(false),
            previous_run: false,
            auto_drink: saved
                .and_then(|(player, _)| player.auto_drink)
                .unwrap_or(true),
            context_key: ContextKey::default(),
            door_waiting: None,
            context_feedback: None,
            context_nothing: None,
            window_target: None,
            window_waiting: None,
            window_materials: WindowMaterials::default(),
            floor_glass_target: None,
            floor_glass_waiting: None,
            pickup_lua_rng: None,
            collision_tick: 0,
            last_bump_tick: None,
            rope_target: None,
        })
    }

    pub fn renderer(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
    ) -> Result<CharacterRenderer, String> {
        self.equipment_uploaded.set(false);
        let (rgba, w, h) = &self.texture;
        CharacterRenderer::new(
            device,
            queue,
            format,
            self.body_mesh
                .as_ref()
                .unwrap_or_else(|| self.assets.mesh()),
            rgba,
            (*w, *h),
        )
    }

    /// The game's folder, for the files of the models.
    pub fn equipment_root(&self) -> &Path {
        &self.equipment_root
    }

    /// Original ordinary static held-weapon branch and clean maskless worn models.
    /// Cache on exact arena handles; no GPU rebuild for animation-only changes.
    pub fn sync_equipment_visuals(
        &self,
        scene: &Scene,
        renderer: &mut CharacterRenderer,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
    ) -> Result<(), String> {
        let inv = &self.controller.player.inventory;
        let e = inv.equipment();
        let welding = self.pending_metal.is_some();
        use zomboid_engine::zombie::inventory::runtime::item::{ItemId, Kind};
        let weapon = |id: Option<ItemId>| {
            id.and_then(|id| inv.items().get(id))
                .is_some_and(|i| matches!(i.kind, Kind::WindowTool | Kind::HandWeapon(_)))
        };
        // PlayerSitOnGroundState.enter, PlayerSitOnFurnitureState.enter: setHideWeaponModel unless a hand has a weapon
        let sitting = (self.controller.is_sit_on_ground()
            || self.controller.is_sitting_on_furniture())
            && !weapon(e.primary())
            && !weapon(e.secondary());
        let hide = sitting
            || self.controller.fence_climb_pending_or_active()
            || self.controller.rope_pending_or_active()
            || (self.controller.window_action_pending_or_active() && !welding);
        let key = (
            e.primary(),
            if welding { None } else { e.secondary() },
            e.worn().iter().map(|w| w.item).collect::<Vec<_>>(),
            hide,
            self.controller.hand_models().clone(),
            self.controller.attached_models().to_vec(),
        );
        if self.equipment_key.borrow().as_ref() != Some(&key) {
            let mut visuals = self.appearance_visuals.clone();
            if key.0.is_some()
                || key.1.is_some()
                || !key.2.is_empty()
                || key.4.is_some()
                || !key.5.is_empty()
            {
                let mut loader = self.equipment_loader.borrow_mut();
                if loader.is_none() {
                    *loader = Some(EquipmentAssetLoader::new(
                        &self.equipment_root,
                        self.female,
                    )?);
                }
                let loader = loader.as_ref().unwrap();
                let scripts = &scene
                    .state
                    .as_ref()
                    .ok_or("missing engine world")?
                    .world
                    .scripts;
                for (name, at) in &key.5 {
                    match loader.load_named_attached(scripts, "Base", name, at) {
                        Ok(v) => visuals.push(v),
                        Err(e) => log::warn!("the item attached to the body: {e}"),
                    }
                }
                if let Some(models) = &key.4 {
                    for (name, hand) in models.iter().zip([Hand::Primary, Hand::Secondary]) {
                        let Some(name) = name else { continue };
                        // a model that cannot be drawn leaves the hand empty, as the original's "Model not found"
                        match loader.load_named_held(scripts, "Base", name, hand) {
                            Ok(v) => visuals.push(v),
                            Err(e) => log::warn!("the item in the hand: {e}"),
                        }
                    }
                } else if !hide {
                    for (id, hand) in [
                        (key.0, Hand::Primary),
                        (key.1.filter(|i| Some(*i) != key.0), Hand::Secondary),
                    ] {
                        let Some(id) = id else { continue };
                        let item = inv.items().get(id).ok_or("stale held item")?;
                        if !matches!(
                            item.kind,
                            zomboid_engine::zombie::inventory::runtime::item::Kind::WindowTool
                        ) && item.full_type != "Base.BlowTorch"
                            && item.mirror.is_none()
                        {
                            continue;
                        }
                        match loader.load_live_held(scripts, item, hand) {
                            Ok(v) => visuals.push(v),
                            // as the original's "Model not found"
                            Err(e) if item.mirror.is_some() => {
                                log::warn!("the item in the hand: {e}")
                            }
                            Err(e) => return Err(e),
                        }
                    }
                }
                for w in e.worn() {
                    let item = inv.items().get(w.item).ok_or("stale worn item")?;
                    let clothing = item.clothing().ok_or("worn visual not supported")?;
                    visuals.push(loader.load_worn(
                        &clothing.asset,
                        &clothing.visual,
                        self.render_skinning(),
                    )?);
                }
            }
            *self.equipment_visuals.borrow_mut() = visuals;
            *self.equipment_key.borrow_mut() = Some(key);
            self.equipment_uploaded.set(false);
        }
        if !self.equipment_uploaded.get() {
            renderer.set_equipment(device, queue, format, &self.equipment_visuals.borrow())?;
            self.equipment_uploaded.set(true);
        }
        Ok(())
    }

    pub fn skinning(
        &self,
    ) -> &zomboid_engine::zombie::core::skinnedmodel::model::skinning_data::SkinningData {
        self.assets.skinning()
    }

    /// Target bone ordering used by this character's body renderer and all skinned equipment.
    pub fn render_skinning(&self) -> &SkinningData {
        self.body_skin
            .as_ref()
            .unwrap_or_else(|| self.assets.skinning())
    }

    pub fn palette(&self) -> Result<Vec<Matrix4f>, String> {
        self.controller.skin_palette(
            self.body_skin
                .as_ref()
                .unwrap_or_else(|| self.assets.skinning()),
        )
    }

    pub fn angle(&self) -> f32 {
        self.controller.rendered_angle()
    }
    /// WorldSoundManager.addSound of a vehicle, for the zombies
    pub fn vehicle_noise(&mut self, at: [i32; 3], radius: i32, volume: i32) {
        if let Some(world) = self.combat.world.as_ref() {
            let hearing = world.lore.hearing;
            self.combat
                .sounds
                .add_player_sound(1, at, radius, volume, hearing);
        }
    }
    pub fn position(&self) -> Mover {
        self.collision.position()
    }
    pub fn mirror(&self) -> Player {
        self.collision.mirror()
    }

    pub fn configure_inventory(
        &mut self,
        save_dir: Option<&Path>,
        demo: bool,
    ) -> Result<(), String> {
        self.inventory_ui = DesktopInventory::new(save_dir, demo)?;
        Ok(())
    }

    pub fn restore_saved_keys(
        &mut self,
        scene: &Scene,
        dir: &Path,
        db: &Path,
        id: i32,
        clock: Option<&GameClock>,
    ) -> Result<usize, String> {
        use zomboid_engine::zombie::world::dictionary_data::DictionaryData;
        let bytes = zomboid_engine::vfs::read(&dir.join("WorldDictionary.bin"))
            .map_err(|e| e.to_string())?;
        let dictionary = DictionaryData::load_from_byte_buffer(&bytes)?;
        let scripts = Scripts::from_dictionary(
            &scene
                .state
                .as_ref()
                .ok_or("missing engine world")?
                .world
                .scripts,
            &dictionary,
        );
        let root = self.controller.player.inventory.root;
        let row =
            zomboid_engine::zombie::characters::iso_player::player_db::load_local_players(db)?
                .into_iter()
                .find(|p| p.sql_id == id)
                .ok_or("missing saved local player")?;
        self.saved_inventory_origin = None;
        self.saved_inventory_db = None;
        self.saved_hand_protection = None;
        self.saved_worn_protection = None;
        let (n,expanded,stats,protection,worn,progress)=self.controller.player.inventory.with_equipment_world_rng(&scripts,self.assets.inventory_sandbox(),
            &Self::inventory_clock(clock),self.assets.equipped_encumbrance_multiplier(),&mut self.rng,
            |w,equipment|match crate::saved_player_keys::import_saved_player_inventory(w,root,&row) {
                Ok(n)=>Ok((n,true,crate::saved_player_keys::saved_player_stats(w,&row).map_err(|e|log::warn!("saved stats not admitted: {e}")).ok(),
                    crate::saved_player_keys::restore_saved_player_equipment(w,root,&row,equipment).map_err(|e|log::warn!("saved equipment not admitted: {e}")).ok(),
                    crate::saved_player_keys::restore_saved_player_worn(w,root,&row,equipment).map_err(|e|log::warn!("saved worn items not admitted: {e}")).ok(),
                    crate::saved_player_keys::saved_player_progress(w,&row).map_err(|e|log::warn!("saved progress not admitted: {e}")).ok())),
                Err(e)=>{
                    log::warn!("expanded saved inventory rejected; attempting strict key-only restore: {e}");
                    crate::saved_player_keys::import_saved_player_keys(w,root,&row).map(|n|(n,false,None,None,None,None))
                }
            })?;
        if let Some(stats) = stats {
            self.controller.player.stats = stats;
        }
        if let Some((xp, traits)) = progress {
            self.controller.player.xp = xp;
            self.controller.player.traits = traits;
            self.controller.player.update_carry_strength();
        }
        self.saved_hand_protection = protection;
        self.saved_worn_protection = worn;
        if expanded {
            self.saved_inventory_origin = Some(row);
            self.saved_inventory_db = Some(db.to_path_buf());
        }
        Ok(n)
    }

    /// Read-only full E67 saved-player inventory restore for original Lua `ISInventoryPage`.
    /// Leaves `saved_inventory_origin = None` so strict transactional export protection stays intact.
    pub fn restore_saved_full_inventory_readonly(
        &mut self,
        scene: &Scene,
        dir: &Path,
        db: &Path,
        id: i32,
        clock: Option<&GameClock>,
    ) -> Result<usize, String> {
        use zomboid_engine::zombie::world::dictionary_data::DictionaryData;
        let bytes = zomboid_engine::vfs::read(&dir.join("WorldDictionary.bin"))
            .map_err(|e| e.to_string())?;
        let dictionary = DictionaryData::load_from_byte_buffer(&bytes)?;
        let scripts = Scripts::from_dictionary(
            &scene
                .state
                .as_ref()
                .ok_or("missing engine world")?
                .world
                .scripts,
            &dictionary,
        );
        let root = self.controller.player.inventory.root;
        let row =
            zomboid_engine::zombie::characters::iso_player::player_db::load_local_players(db)?
                .into_iter()
                .find(|p| p.sql_id == id)
                .ok_or("missing saved local player")?;
        self.saved_inventory_origin = None;
        self.saved_inventory_db = None;
        self.controller.player.inventory.with_world_rng(
            &scripts,
            self.assets.inventory_sandbox(),
            &Self::inventory_clock(clock),
            self.assets.equipped_encumbrance_multiplier(),
            &mut self.rng,
            |w| crate::saved_player_keys::import_saved_player_readonly_e67(w, root, &row),
        )
    }

    pub fn prepare_native_export(
        &mut self,
        scene: &Scene,
        clock: Option<&GameClock>,
        destination: PathBuf,
        full: bool,
    ) -> Result<zomboid_scene::scene::NativeInteractionExport, String> {
        if self.window_action_busy() {
            return Err("finish pending interaction before export".into());
        }
        let origin = self
            .saved_inventory_origin
            .as_ref()
            .ok_or("native export requires successful expanded player inventory restoration")?;
        if full {
            if self.controller.player.is_dead() || self.controller.player.asleep {
                return Err("cannot export dead or sleeping live player".into());
            }
            let equipment = self.controller.player.inventory.equipment();
            if self.saved_hand_protection.is_some() && self.saved_worn_protection.is_none() {
                return Err("native worn references were not validated".into());
            }
            if (self.saved_worn_protection.is_none() && !equipment.worn().is_empty())
                || (self.saved_hand_protection.is_none()
                    && (equipment.primary().is_some() || equipment.secondary().is_some()))
            {
                return Err("live equipment changes cannot yet be serialized into the original character tail".into());
            }
        }
        let scripts = self.inventory_ui.scripts(scene)?;
        let root = self.controller.player.inventory.root;
        let p = self.position();
        let stats = self.controller.player.stats.clone();
        let xp = self.controller.player.xp.clone();
        self.controller.player.inventory.with_equipment_world(
            &scripts,
            self.assets.inventory_sandbox(),
            &Self::inventory_clock(clock),
            self.assets.equipped_encumbrance_multiplier(),
            |w, equipment| {
                let inventory =
                    crate::saved_player_keys::export_mutated_inventory_section(w, root, origin)?;
                let containers = self.inventory_ui.native_container_edits(w)?;
                let player_update = if full {
                    Some(zomboid_scene::scene::NativePlayerUpdate {
                        source_db: self
                            .saved_inventory_db
                            .clone()
                            .ok_or("missing original player database")?,
                        expected: origin.clone(),
                        replacement: match self.saved_hand_protection {
                            Some(mask) => crate::saved_player_keys::export_player_with_welding_xp(
                                w,
                                root,
                                origin,
                                [p.x, p.y, p.z],
                                &stats,
                                equipment,
                                mask,
                                &xp,
                            )?,
                            None => {
                                crate::saved_player_keys::export_mutated_player_record_with_stats(
                                    w,
                                    root,
                                    origin,
                                    [p.x, p.y, p.z],
                                    Some(&stats),
                                )?
                            }
                        },
                    })
                } else {
                    None
                };
                Ok(zomboid_scene::scene::NativeInteractionExport {
                    destination,
                    player_inventory: (!full).then_some(inventory),
                    player_update,
                    containers,
                })
            },
        )
    }

    fn frame_time(
        assets: &PlayerLocomotionAssets,
        clock: Option<&GameClock>,
    ) -> Result<PlayerFrameTime, String> {
        let mut time = Self::inventory_clock(clock);
        if clock.is_none() {
            // SandboxOptions.getDayLengthMinutes, using the loaded Apocalypse preset.
            let option = assets
                .inventory_sandbox()
                .get_int("DayLength")
                .ok_or("missing DayLength")?;
            time.minutes_per_day = u8::try_from(option)
                .ok()
                .and_then(zomboid_content::sandbox::day_length_minutes)
                .ok_or("unsupported DayLength")? as f32;
        }
        Ok(PlayerFrameTime::from_game_time(&time, 1.0 / TICK_HZ))
    }

    pub(crate) fn inventory_sandbox(
        &self,
    ) -> &zomboid_engine::zombie::sandbox_options::SandboxOptions {
        self.assets.inventory_sandbox()
    }

    pub(crate) fn equipped_multiplier(&self) -> f64 {
        self.assets.equipped_encumbrance_multiplier()
    }

    pub(crate) fn inventory_clock(clock: Option<&GameClock>) -> GameTime {
        let mut time = GameTime {
            fps_multiplier: 60.0 / TICK_HZ,
            ..Default::default()
        };
        if let Some(c) = clock {
            time.time_of_day = c.time;
            time.year = c.year;
            time.month = i32::from(c.month);
            time.day = i32::from(c.day);
            time.minutes_per_day = c.minutes_per_day;
            time.nights_survived = c.nights_survived;
            time.set_minutes_stamp();
        }
        time
    }

    pub fn refresh_inventory(
        &mut self,
        scene: &Scene,
        clock: Option<&GameClock>,
    ) -> Result<(), String> {
        self.inventory_ui.refresh(
            scene,
            &mut self.controller.player,
            &mut self.rng,
            self.assets.inventory_sandbox(),
            &Self::inventory_clock(clock),
            self.assets.equipped_encumbrance_multiplier(),
        )
    }

    pub fn transfer_inventory(
        &mut self,
        scene: &Scene,
        clock: Option<&GameClock>,
    ) -> Result<zomboid_engine::zombie::characters::player_inventory::TransferOutcome, String> {
        if self.window_action_busy() {
            return Err("window action owns inventory materials".into());
        }
        self.inventory_ui.transfer_selected(
            scene,
            &mut self.controller.player,
            &mut self.rng,
            self.assets.inventory_sandbox(),
            &Self::inventory_clock(clock),
            self.assets.equipped_encumbrance_multiplier(),
        )
    }

    pub fn drop_inventory_to_floor(
        &mut self,
        scene: &Scene,
        clock: Option<&GameClock>,
    ) -> Result<zomboid_engine::zombie::characters::player_inventory::TransferOutcome, String> {
        if self.window_action_busy() {
            return Err("window action owns inventory materials".into());
        }
        self.inventory_ui.drop_one_to_floor(
            scene,
            &mut self.controller.player,
            &mut self.rng,
            self.assets.inventory_sandbox(),
            &Self::inventory_clock(clock),
            self.assets.equipped_encumbrance_multiplier(),
        )
    }

    pub fn available_craft_recipes(&self, scene: &Scene) -> Vec<String> {
        self.inventory_ui
            .available_craft_recipes(scene, &self.controller.player)
    }

    pub fn perform_craft_recipe(
        &mut self,
        scene: &Scene,
        clock: Option<&GameClock>,
        recipe_query: Option<&str>,
    ) -> Result<Option<crate::desktop_inventory::CraftOutcome>, String> {
        if self.window_action_busy() {
            return Err("window action owns inventory materials".into());
        }
        self.inventory_ui.perform_craft_recipe(
            scene,
            &mut self.controller.player,
            &mut self.rng,
            self.assets.inventory_sandbox(),
            &Self::inventory_clock(clock),
            self.assets.equipped_encumbrance_multiplier(),
            recipe_query,
        )
    }

    pub fn inventory_snapshot(
        &mut self,
        scene: &Scene,
        clock: Option<&GameClock>,
    ) -> Result<zomboid_engine::zombie::lua::inventory_ui::InventorySnapshot, String> {
        self.inventory_ui.lua_snapshot(
            scene,
            &mut self.controller.player,
            self.assets.inventory_sandbox(),
            &Self::inventory_clock(clock),
            self.assets.equipped_encumbrance_multiplier(),
        )
    }

    pub fn transfer_inventory_handle(
        &mut self,
        scene: &Scene,
        clock: Option<&GameClock>,
        item: usize,
        source: usize,
        destination: usize,
    ) -> Result<zomboid_engine::zombie::characters::player_inventory::TransferOutcome, String> {
        if self.context_transfer_allowed(item, source, destination) {
            use zomboid_engine::zombie::characters::player_inventory::TransferOutcome;
            let p = &self.controller.player;
            let mut inventory = p.inventory.clone();
            let mut rng = self.rng.clone();
            let root = inventory.root;
            let scripts = self.inventory_ui.scripts(scene)?;
            let outcome = inventory.with_equipment_world_rng(
                &scripts,
                self.assets.inventory_sandbox(),
                &Self::inventory_clock(clock),
                self.assets.equipped_encumbrance_multiplier(),
                &mut rng,
                |w, e| {
                    let result = e.transfer_item(w, root, source, destination, item, &p.traits)?;
                    if result != TransferOutcome::Moved {
                        return Err("reserved material transfer rejected".into());
                    }
                    if let Some(origin) = self.saved_inventory_origin.as_ref() {
                        let pos = self.position();
                        let mask = self.saved_hand_protection.ok_or("unknown native hands")?;
                        crate::saved_player_keys::export_mutated_player_record_with_equipment(
                            w,
                            root,
                            origin,
                            [pos.x, pos.y, pos.z],
                            Some(&p.stats),
                            e,
                            mask,
                        )?;
                    }
                    Ok(result)
                },
            )?;
            drop(scripts);
            self.controller.player.inventory = inventory;
            self.rng = rng;
            return Ok(outcome);
        }
        if self.window_action_busy() {
            return Err("window action owns inventory materials".into());
        }
        if self
            .controller
            .player
            .inventory
            .items()
            .get(item)
            .and_then(|it| it.container)
            != Some(source)
        {
            return Err("stale Lua transfer source".into());
        }
        self.inventory_ui
            .select_transfer_handle(&self.controller.player, item, destination)?;
        self.transfer_inventory(scene, clock)
    }

    pub fn seed_equipment_demo(
        &mut self,
        scene: &Scene,
        clock: Option<&GameClock>,
    ) -> Result<(), String> {
        self.inventory_ui.seed_equipment_demo(
            scene,
            &mut self.controller.player,
            self.assets.inventory_sandbox(),
            &Self::inventory_clock(clock),
            self.assets.equipped_encumbrance_multiplier(),
            &mut self.rng,
        )
    }

    /// Explicit developer fixtures only. The normal player uses the same
    /// controller, inventory and combat runtime without seeding any items.
    pub(crate) fn configure_combat_demo(
        &mut self,
        scene: &Scene,
        clock: Option<&GameClock>,
        equipment: bool,
        combat: bool,
    ) -> Result<Option<&'static str>, String> {
        if equipment {
            self.seed_equipment_demo(scene, clock)?;
        }
        if !combat {
            return Ok(None);
        }
        self.seed_cutting_demo(scene, clock)?;
        let name = if equipment {
            "Base.Hammer"
        } else {
            "Base.HuntingKnife"
        };
        self.equip_demo_weapon(scene, clock, name)?;
        Ok(Some(name))
    }

    /// Separate opt-in fixture: don't perturb the older equipment demo RNG.
    pub fn seed_cutting_demo(
        &mut self,
        scene: &Scene,
        clock: Option<&GameClock>,
    ) -> Result<(), String> {
        let scripts = self.inventory_ui.scripts(scene)?;
        let root = self.controller.player.inventory.root;
        self.controller.player.inventory.with_world_rng(
            &scripts,
            self.assets.inventory_sandbox(),
            &Self::inventory_clock(clock),
            self.assets.equipped_encumbrance_multiplier(),
            &mut self.rng,
            |w| {
                for name in ["Base.HuntingKnife", "Base.Machete", "Base.MeatCleaver"] {
                    w.add_item_type(root, name)?
                        .ok_or_else(|| format!("missing combat demo weapon {name}"))?;
                }
                Ok(())
            },
        )
    }

    /// Only used by the explicit combat demo, not save restoration or the
    /// existing inventory/equipment fixture.
    pub fn equip_demo_weapon(
        &mut self,
        scene: &Scene,
        clock: Option<&GameClock>,
        name: &str,
    ) -> Result<(), String> {
        use zomboid_engine::zombie::{
            characters::worn_items::body_locations::BodyLocationGroup,
            lua::inventory_ui::EquipmentAction,
        };
        let inv = &self.controller.player.inventory;
        let handle = inv.containers()[inv.root]
            .items
            .iter()
            .copied()
            .find(|&i| inv.items()[i].full_type == name)
            .ok_or_else(|| format!("missing demo weapon {name}"))?;
        let group = BodyLocationGroup::new("Human").map_err(|e| format!("{e:?}"))?;
        self.complete_equipment(scene, clock, &group, handle, EquipmentAction::Primary)
    }

    pub fn complete_equipment(
        &mut self,
        scene: &Scene,
        clock: Option<&GameClock>,
        group: &zomboid_engine::zombie::characters::worn_items::body_locations::BodyLocationGroup,
        item: usize,
        action: zomboid_engine::zombie::lua::inventory_ui::EquipmentAction,
    ) -> Result<(), String> {
        if (self.window_action_busy() && !self.context_equip_allowed(item, action))
            || self.controller.fence_climb_pending_or_active()
            || self.controller.rope_pending_or_active()
        {
            return Err("player traversal owns equipment".into());
        }
        if self.saved_inventory_origin.is_some() {
            use zomboid_engine::zombie::lua::inventory_ui::EquipmentAction as A;
            // ISEquipWeaponAction may clear the opposite hand, even when
            // the selected slot is editable. Never perform such a change on
            // a character whose original opposite hand is not represented.
            let changes_worn = matches!(action, A::Wear)
                || self.controller.player.inventory.equipment().is_worn(item);
            let blocked = (changes_worn && self.saved_worn_protection.unwrap_or(true))
                || self
                    .saved_hand_protection
                    .unwrap_or([true; 2])
                    .into_iter()
                    .any(|v| v);
            if blocked {
                return Err("equipment mutation would replace an opaque native slot or unsupported worn record".into());
            }
        }
        self.inventory_ui.complete_equipment(
            scene,
            &mut self.controller.player,
            self.assets.inventory_sandbox(),
            &Self::inventory_clock(clock),
            self.assets.equipped_encumbrance_multiplier(),
            group,
            item,
            action,
        )
    }

    pub fn seed_food_demo(
        &mut self,
        scene: &Scene,
        clock: Option<&GameClock>,
    ) -> Result<(), String> {
        self.inventory_ui.seed_food_demo(
            scene,
            &mut self.controller.player,
            self.assets.inventory_sandbox(),
            &Self::inventory_clock(clock),
            self.assets.equipped_encumbrance_multiplier(),
            &mut self.rng,
        )
    }

    pub fn consume_food_handle(
        &mut self,
        scene: &Scene,
        clock: Option<&GameClock>,
        item: usize,
        portion: f32,
    ) -> Result<zomboid_engine::zombie::characters::player_consumption::ConsumptionOutcome, String>
    {
        if self.window_action_busy() {
            return Err("world action owns inventory materials".into());
        }
        self.inventory_ui.consume_food(
            scene,
            &mut self.controller.player,
            self.assets.inventory_sandbox(),
            &Self::inventory_clock(clock),
            self.assets.equipped_encumbrance_multiplier(),
            item,
            portion,
        )
    }

    pub fn seed_water_demo(
        &mut self,
        scene: &Scene,
        clock: Option<&GameClock>,
    ) -> Result<(), String> {
        self.inventory_ui.seed_water_demo(
            scene,
            &mut self.controller.player,
            self.assets.inventory_sandbox(),
            &Self::inventory_clock(clock),
            self.assets.equipped_encumbrance_multiplier(),
            &mut self.rng,
        )
    }

    pub fn drink_water_handle(
        &mut self,
        scene: &Scene,
        clock: Option<&GameClock>,
        item: usize,
        portion: f32,
    ) -> Result<zomboid_engine::zombie::inventory::runtime::FluidConsume, String> {
        if self.window_action_busy() {
            return Err("world action owns inventory materials".into());
        }
        self.inventory_ui.drink_water(
            scene,
            &mut self.controller.player,
            self.assets.inventory_sandbox(),
            &Self::inventory_clock(clock),
            self.assets.equipped_encumbrance_multiplier(),
            item,
            portion,
        )
    }

    /// Core.optionAutoDrink defaults to true; tests can explicitly disable it.
    pub fn set_auto_drink(&mut self, enabled: bool) {
        self.auto_drink = enabled;
    }

    pub fn select_inventory_column(&mut self, other: bool) {
        self.inventory_ui.select_column(if other {
            InventoryColumn::Other
        } else {
            InventoryColumn::Player
        });
    }

    /// Keyboard sampling uses the actual CharacterInputComponent conversion.
    pub fn tick(
        &mut self,
        scene: &Scene,
        keys: [bool; 4],
        run: bool,
        sprint: bool,
        clock: Option<&GameClock>,
        prioritize: impl FnOnce((i32, i32), (f32, f32)),
    ) -> Result<(), String> {
        self.tick_with_crouch(scene, keys, run, sprint, false, clock, prioritize)
    }

    /// Keyboard Crouch is sampled as raw key-down state; the player input
    /// component owns the rising-edge toggle, not the window event handler.
    #[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
    pub fn tick_with_crouch(
        &mut self,
        scene: &Scene,
        keys: [bool; 4],
        run: bool,
        sprint: bool,
        crouch: bool,
        clock: Option<&GameClock>,
        prioritize: impl FnOnce((i32, i32), (f32, f32)),
    ) -> Result<(), String> {
        self.tick_with_controls(scene, keys, run, sprint, crouch, None, clock, prioritize)
    }

    /// The optional target is the original normalized mouse direction at chest
    /// height. None means the effective aim key is not down.
    #[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
    pub fn tick_with_controls(
        &mut self,
        scene: &Scene,
        keys: [bool; 4],
        run: bool,
        sprint: bool,
        crouch: bool,
        aim: Option<zomboid_engine::zombie::iso::vector2::Vector2>,
        clock: Option<&GameClock>,
        prioritize: impl FnOnce((i32, i32), (f32, f32)),
    ) -> Result<(), String> {
        self.tick_with_contacts(
            scene,
            keys,
            run,
            sprint,
            crouch,
            aim,
            clock,
            &mut [],
            prioritize,
        )
    }

    #[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
    pub fn tick_with_contacts(
        &mut self,
        scene: &Scene,
        keys: [bool; 4],
        run: bool,
        sprint: bool,
        crouch: bool,
        aim: Option<zomboid_engine::zombie::iso::vector2::Vector2>,
        clock: Option<&GameClock>,
        zombies: &mut [Zombie],
        prioritize: impl FnOnce((i32, i32), (f32, f32)),
    ) -> Result<(), String> {
        self.tick_with_melee(
            scene, keys, run, sprint, crouch, aim, false, clock, zombies, prioritize,
        )
    }

    /// Use the same live geometry as ordinary weapon contacts.
    fn standing_shove_target(
        &self,
        scene: &Scene,
        zombies: &[Zombie],
        aim: Option<zomboid_engine::zombie::iso::vector2::Vector2>,
    ) -> Option<(ShoveOwner, ShoveTarget)> {
        let dir = aim.unwrap_or(self.controller.player.base.forward_direction);
        let (owner, targets) = self.melee_targets(scene, zombies, [dir.x, dir.y]);
        let hit = player_combat::select_shove_target(owner, self.shove_weapon, &targets)?;
        Some((owner, *targets.iter().find(|t| t.id == hit.id)?))
    }

    fn resolve_standing_shove(
        &mut self,
        scene: &Scene,
        zombies: &mut [Zombie],
        critical: bool,
    ) -> Result<(), String> {
        // CombatManager.processWeaponEndurance runs on contact even on a
        // miss, before per-target damage. BareHands has no category fatigue
        // modifier or two-handed penalty. Muscle strain is still unported.
        if self.shove_uses_endurance {
            let p = &mut self.controller.player;
            let fitness = [
                1.0, 0.95, 0.92, 0.89, 0.87, 0.85, 0.83, 0.81, 0.79, 0.77, 0.75,
            ]
            .get(p.perk_level("Fitness") as usize)
            .copied()
            .unwrap_or(1.0);
            let trait_mod = if p.has_trait("Asthmatic") { 1.2 } else { 1.0 };
            let loss =
                self.shove_weight.max(1.0) * 0.18 * fitness * self.shove_endurance_mod * 0.3 * 0.04;
            p.stats.remove(CharacterStat::Endurance, loss * trait_mod);
        }
        let Some((owner, target)) = self.standing_shove_target(scene, zombies, None) else {
            log::debug!("player shove: no admitted standing target");
            return Ok(());
        };
        let p = &self.controller.player;
        let moodle = |m| p.moodles.get_moodle_level(m);
        let severity = self
            .assets
            .inventory_sandbox()
            .get_int("InjurySeverity")
            .ok_or("missing InjurySeverity")?;
        let trait_damage_modifier = [
            ("Underweight", 0.8),
            ("Very Underweight", 0.6),
            ("Emaciated", 0.4),
        ]
        .into_iter()
        .filter(|(name, _)| p.has_trait(name))
        .map(|(_, v)| v)
        .product();
        let strength = p.perk_level("Strength");
        // Ordinary melee hit chance is 100 in the default CombatConfig.
        let _hit_roll = self.rng.next(100);
        let rolled_damage = self
            .rng
            .next_float(self.shove_damage_bounds.0, self.shove_damage_bounds.1);
        // ConnectSwing rolls the sound radius branch before body part.
        let extra = if self.rng.next(3) != 0 {
            if self.rng.next(7) == 0 {
                16
            } else {
                0
            }
        } else {
            10
        };
        if let Some(world) = self.combat.world.as_ref() {
            let pos = owner.position.map(|v| v as i32);
            self.combat
                .sounds
                .add_player_sound(1, pos, 8, 8, world.lore.hearing);
            if extra > 0 {
                self.combat
                    .sounds
                    .add_player_sound(1, pos, extra, extra, world.lore.hearing);
            }
        }
        // ConnectSwing chooses a body part even with zero clothing defense.
        let _part = self.rng.next_range(0, 10);
        let damage_split = player_combat::shove_damage_split(ShoveDamageInput {
            rolled_damage,
            strength,
            arms_pain: {
                let pain = p
                    .body_damage
                    .body_parts
                    .iter()
                    .take(6)
                    .map(|b| b.get_pain(severity))
                    .sum::<f32>();
                p.moodles.wiggle_for_hit(pain);
                pain
            },
            trait_damage_modifier,
            panic_level: moodle(MoodleType::Panic),
            stress_level: moodle(MoodleType::Stress),
            endurance_level: moodle(MoodleType::Endurance),
            tired_level: moodle(MoodleType::Tired),
            total_defense: 0.0,
        });
        let result = player_combat::resolve_shove(
            owner,
            self.shove_weapon,
            &target,
            ShoveForceInput {
                damage_split,
                range_delta: player_combat::shove_range_delta(owner, self.shove_weapon, &target),
                strength,
                endurance: p.stats.get(CharacterStat::Endurance),
                strong: p.has_trait("Strong"),
                weak: p.has_trait("Weak"),
                critical,
                always_knocked_down: false,
            },
        );
        let contact = ShoveContact {
            hit_force: result.hit_force,
            hit_direction: result.hit_direction,
            stagger_time_mod: self.shove_weapon.push_back_mod
                * player_combat::strength_modifier(strength),
            knocked_down: result.knocked_down,
        };
        zombies[target.id].receive_shove(contact);
        let damage = self.resolve_native_shove(
            scene,
            &mut zombies[target.id],
            owner,
            target,
            damage_split,
            critical,
        )?;
        if self.shove_uses_endurance {
            let p = &mut self.controller.player;
            let fitness = [
                1.0, 0.95, 0.92, 0.89, 0.87, 0.85, 0.83, 0.81, 0.79, 0.77, 0.75,
            ]
            .get(p.perk_level("Fitness") as usize)
            .copied()
            .unwrap_or(1.0);
            let ratio = if damage <= 0.0 {
                1.0
            } else {
                (damage.min(zombies[target.id].combat_health.unwrap_or(0.0))
                    / self.shove_damage_bounds.1)
                    .min(1.0)
            };
            let loss = self.shove_weight * 0.18 * fitness * self.shove_endurance_mod * 0.3 * 0.04;
            p.stats.remove(CharacterStat::Endurance, loss * ratio);
        }
        let p = &mut self.controller.player;
        let sandbox = self.assets.inventory_sandbox();
        // IsoGameCharacter.hitConsequences: BareHands has KnockBackOnNoDeath, and a shove does no damage
        p.award_combat_xp("Strength", 2.0, sandbox)?;
        if p.stats.get(CharacterStat::Endurance) > 0.5 {
            p.award_combat_xp("Fitness", 1.0, sandbox)?;
        }
        p.award_combat_xp("Strength", 1.0, sandbox)?;
        log::debug!("player shove target {}: {:?}", target.id, contact);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
    pub fn tick_with_melee(
        &mut self,
        scene: &Scene,
        keys: [bool; 4],
        run: bool,
        sprint: bool,
        crouch: bool,
        aim: Option<zomboid_engine::zombie::iso::vector2::Vector2>,
        melee: bool,
        clock: Option<&GameClock>,
        zombies: &mut [Zombie],
        prioritize: impl FnOnce((i32, i32), (f32, f32)),
    ) -> Result<(), String> {
        self.tick_with_combat(
            scene, keys, run, sprint, crouch, aim, melee, false, clock, zombies, prioritize,
        )
    }

    #[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
    pub fn tick_with_combat(
        &mut self,
        scene: &Scene,
        keys: [bool; 4],
        run: bool,
        sprint: bool,
        crouch: bool,
        aim: Option<zomboid_engine::zombie::iso::vector2::Vector2>,
        melee: bool,
        attack: bool,
        clock: Option<&GameClock>,
        zombies: &mut [Zombie],
        prioritize: impl FnOnce((i32, i32), (f32, f32)),
    ) -> Result<(), String> {
        // IsoPlayer.updateInternal2 of a player in a vehicle ends before the walk and the fight
        let seated = self.seated;
        let (keys, run, sprint, crouch, aim, melee, attack) = match seated {
            Some(_) => ([false; 4], false, false, false, None, false, false),
            None => (keys, run, sprint, crouch, aim, melee, attack),
        };
        // NOT PORTED: a script's attack from a vehicle (attackWhileInVehicle) and a weapon's by who does not aim; bare
        // hands shove (CombatManager.calculateAttackVars)
        let by_script = std::mem::take(&mut self.script_attack) && seated.is_none();
        let attack = attack || by_script;
        let profiling = self.combat.profiling;
        let timer = || profiling.then(std::time::Instant::now);
        let elapsed = |t: Option<std::time::Instant>| t.map_or(0., crate::frame_profile::ms);
        self.tick_combat_reactions(scene, zombies, clock)?;
        let time = Self::frame_time(&self.assets, clock)?;
        // AttackState.execute runs during the native zombie update above.
        // Apply every queued sprinter attack before IsoPlayer.updateInternal2
        // consumes slowFactor and decrements slowTimer in the player tick.
        let player = &mut self.controller.player;
        for actor in self.combat.actors.iter_mut().flatten() {
            for _ in 0..actor.take_live_attack_slow_updates() {
                zomboid_engine::zombie::ai::states::attack_state::apply_sprinter_attack_slow(
                    &mut player.slow_factor,
                    &mut player.slow_timer,
                    time.multiplier,
                );
            }
        }
        // IsoPlayer.TestZombieSpotPlayer updates closestZombie using
        // IsoMovingObject.DistTo (Manhattan distance), before updateInternal2
        // decides whether a nearby attack's slowFactor survives. That field
        // is reset at the end of each player movement tick. Only actors that
        // already have the player as a native target are admitted here; the
        // broader player-visibility scan requires the unported LightingJNI.
        // A crawler/on-floor zombie must not keep the slowdown active.
        let player_pos = self.collision.position();
        for (id, actor) in self.combat.actors.iter().enumerate() {
            let Some(actor) = actor.as_ref() else {
                continue;
            };
            if self.combat.suspended.contains(&id)
                || actor.sp.population_virtualization_pending
                || !actor.sp.target
                || actor.on_floor
                || scene
                    .current_square(
                        actor.character.moving.x,
                        actor.character.moving.y,
                        actor.character.moving.z,
                    )
                    .is_none()
            {
                continue;
            }
            let m = &actor.character.moving;
            let dist = (m.x - player_pos.x).abs() + (m.y - player_pos.y).abs();
            if dist < player.closest_zombie {
                player.closest_zombie = dist;
            }
        }
        let preparation_start = timer();
        self.collision_tick += 1;
        if let (Some(action), Some(target)) = (self.pending_metal, self.window_target) {
            use zomboid_scene::scene::metal_barricade::MetalBarricadeAction as A;
            if self.metal_preflight(
                scene,
                target,
                matches!(action, A::Remove { .. }),
                matches!(action, A::Bars { .. }),
            ) != Ok(action)
                || self.controller.player.current_square != Some(target.span.0)
                || keys.into_iter().any(|v| v)
                || run
                || sprint
                || aim.is_some()
                || melee
                || self.controller.player.is_dead()
                || self.controller.player.asleep
            {
                self.cancel_rejected_window_mutation();
            }
        }
        if let Some((target, item)) = self.floor_glass_waiting {
            if scene.floor_glass_pickup_observed(target)? {
                self.complete_floor_glass_pickup(scene, clock, item)?;
                self.floor_glass_waiting = None;
            }
        }
        if let Some(target) = self.floor_glass_target {
            if self.controller.window_action_pending_or_active() {
                scene.validate_floor_glass_pickup(target)?;
                scene.floor_glass_pickup_context(self.collision.position(), target)?;
            } else {
                self.floor_glass_target = None;
            }
        }
        // Explicit worker acknowledgement follows the authoritative snapshot.
        // An older publication or an unloaded target is not an acknowledgement.
        if let Some(target) = self.window_target {
            if self.controller.window_action_pending_or_active() {
                if scene.observe_window(target)? != target {
                    return Err("window changed during active action".into());
                }
            } else {
                self.window_target = None;
                self.window_materials = WindowMaterials::default();
            }
        }
        self.follow_hands(scene, clock)?;
        let mut rates = self.collision.rates(scene, &self.controller.player)?;
        let (equipment, weapon) = self.inventory_ui.equipment_movement(
            scene,
            &mut self.controller.player,
            self.assets.inventory_sandbox(),
            &Self::inventory_clock(clock),
            self.assets.equipped_encumbrance_multiplier(),
        )?;
        self.controller.set_equipment_facts(weapon, equipment);
        let aim = self.adjust_firearm_aim(scene, zombies, aim, clock)?;
        let melee = melee
            || by_script && aim.is_none() && matches!(weapon.weapon, "" | "unarmed")
            || self.attack_requests_shove(scene, zombies, aim, attack, weapon.weapon);
        // IsoPlayer.updateInternal2 clears running/sprinting while aiming.
        // Physical Shift/Alt must not veto attacks in the aimed root.
        let combat_gait_allowed = aim.is_some() || (!run && !sprint);
        let attack = attack && !melee && combat_gait_allowed && !crouch;
        let attack = self.ask_attack(scene, attack, by_script);
        self.prepare_melee_request(scene, zombies, aim, attack);
        self.prepare_firearm(scene, clock, attack, by_script, aim.is_some())?;
        self.prepare_stomp_request(scene, zombies, aim, melee)?;
        let candidate = if melee {
            self.standing_shove_target(scene, zombies, aim)
                .map(|(owner, target)| {
                    let z = &zombies[target.id];
                    let mut toward = zomboid_engine::zombie::iso::vector2::Vector2::new(
                        target.position[0] - owner.position[0],
                        target.position[1] - owner.position[1],
                    );
                    let dist = toward.get_length();
                    toward.normalize();
                    ShoveInitiationFacts {
                        from_behind: toward.x * z.heading.cos() + toward.y * z.heading.sin() > 0.6,
                        target_has_target: self.target_has_target(target.id, dist < 12.0),
                    }
                })
        } else {
            None
        };
        self.controller.set_shove_target(candidate);
        rates.run_speed_modifier = equipment.run_speed_modifier;
        rates.walk_speed_modifier = equipment.walk_speed_modifier;

        if let Some(target) = self.rope_target {
            if self.controller.rope_pending_or_active()
                || self.controller.fence_climb_pending_or_active()
                || self.controller.window_action_pending_or_active()
            {
                scene.rope_transition_span(target, target.exit)?;
                rates.rope_here = self.collision.square().is_some_and(|sq| {
                    sq.0 == target.top.0
                        && sq.1 == target.top.1
                        && sq.2 >= target.bottom.2
                        && sq.2 <= target.top.2
                });
                rates.rope_zombie_penalty = self.climb_penalty();
            } else {
                self.rope_target = None;
            }
        }
        if self
            .collision
            .square()
            .is_some_and(|sq| scene.has_floor_glass(sq))
        {
            // The controlled local character has no footwear. Only the glass
            // branch is connected; terrain wear requires additional scene facts.
            rates.foot_injury = Some(FootInjuryInputs {
                barefoot: !equipment.shoes_present,
                broken_glass: true,
                terrain_modifier: 0,
                lock_fps: TICK_HZ as i32,
            });
        }
        let input = LocalPlayerInput {
            move_vector: self
                .context_door_move_vector()
                .or_else(|| self.context_move_vector())
                .unwrap_or_else(|| {
                    LocalPlayerInput::keyboard_move_vector(
                        keys[0], keys[1], keys[2], keys[3], run, true,
                    )
                }),
            run_button: run,
            sprint_button: sprint,
            crouch_button: crouch,
            aim_button: aim.is_some(),
            aim_vector: aim.unwrap_or_default(),
            melee_pressed: melee,
            previous_run_button: self.previous_run,
            ..Default::default()
        };
        self.previous_run = run;
        if !self.controller.player.is_dead() {
            self.sneeze();
            let facts = self.body_facts(scene, clock, time, zombies);
            self.controller.set_body_facts(facts);
        }
        self.look_at_dragged();
        let inventory_ui = &self.inventory_ui;
        let sandbox = self.assets.inventory_sandbox();
        let multiplier = self.assets.equipped_encumbrance_multiplier();
        let inventory_clock = Self::inventory_clock(clock);
        let auto_drink = self.auto_drink;
        let p = self.collision.position();
        let recent_bump = self
            .last_bump_tick
            .is_some_and(|t| (self.collision_tick - t) * 1000 < 1500 * TICK_HZ as u64);
        self.controller.set_climb_zombies(self.climb_zombies());
        self.combat.sim_profile.player_preparation_ms = elapsed(preparation_start);
        let controller_start = timer();
        let (root, bumps) = self.controller.begin_tick_with_contacts(
            input,
            &rates,
            time,
            &mut self.rng,
            |player| {
                if auto_drink {
                    inventory_ui.auto_drink(
                        scene,
                        player,
                        sandbox,
                        &inventory_clock,
                        multiplier,
                    )?;
                }
                Ok(())
            },
            |player, root| {
                if seated.is_some() {
                    return Ok((Default::default(), Vec::new()));
                }
                // The original separate() occurs before tree downgrade and stats.
                if zombies.is_empty() || player.on_floor {
                    return Ok((root, Vec::new()));
                }
                let separated =
                    scene.separate_player_zombies(p, [root.x, root.y], zombies, true)?;
                let contacts = separated
                    .contacts
                    .into_iter()
                    .map(|contact| {
                        let mut toward = zomboid_engine::zombie::iso::vector2::Vector2::new(
                            contact.position.x - p.x,
                            contact.position.y - p.y,
                        );
                        toward.normalize();
                        let from_behind = toward.x * contact.heading.cos()
                            + toward.y * contact.heading.sin()
                            > 0.6;
                        CharacterContact {
                            id: contact.zombie_index as u64,
                            x: contact.position.x,
                            y: contact.position.y,
                            from_behind,
                            npc_player: false,
                            reanimated_grapple_only: false,
                            recent_bump,
                        }
                    })
                    .collect();
                Ok((
                    zomboid_engine::zombie::iso::vector2::Vector2::new(
                        separated.delta[0],
                        separated.delta[1],
                    ),
                    contacts,
                ))
            },
        )?;
        self.combat.sim_profile.player_controller_ms += elapsed(controller_start);
        let collision_start = timer();
        self.apply_native_separation(scene, zombies);
        if !bumps.is_empty() {
            self.last_bump_tick = Some(self.collision_tick);
            // Harness zombies have no animator. The target-side response is
            // available as contact facts, not an invented zombie AI action.
            for bump in bumps {
                log::trace!("player character bump: {bump:?}");
            }
        }
        if let Some(chunk) = scene.stream_pending_move_chunk(&p, root.x, root.y) {
            prioritize(chunk, (p.x, p.y));
        }
        let was_rope = self.controller.rope_active();
        if was_rope {
            self.collision.resolve_rope(
                scene,
                self.rope_target.ok_or("missing resident rope target")?,
                &self.controller.player,
            )?;
        } else if let Some(forward) = seated {
            // the vehicle put the player at the seat
            self.controller.player.base.forward_direction = forward;
        } else {
            self.collision
                .set_vertical_position(self.controller.player.base.moving.z)?;
            self.collision.resolve_traversal(
                scene,
                root,
                self.controller.collision_ignore_span(),
                self.controller.climb_movement_correction(),
            )?;
        }
        let dir = self.controller.player.base.forward_iso_direction();
        let mut contact = match seated {
            Some(_) => Default::default(),
            None => self.collision.wall_contact(scene, dir),
        };
        self.collision.sync(&mut self.controller.player);
        // checkHitWall calls checkVaultOver before reporting a sprint-wall
        // impact. Geometry alone is not a successful state request.
        let vault = self.collision.auto_vault_span(scene, dir);
        contact.vault_over = if let Some((start, end)) = vault.filter(|_| seated.is_none()) {
            self.controller.request_auto_vault(start, end)?
        } else {
            false
        };
        self.controller.apply_wall_contact(contact)?;
        self.combat.sim_profile.player_collision_ms = elapsed(collision_start);
        let finishing_start = timer();
        let in_room = self
            .collision
            .square()
            .and_then(|sq| scene.player_terrain(sq))
            .ok_or("player's resolved square has no terrain")?
            .in_room;
        self.controller.finish_tick(time, in_room, &mut self.rng)?;
        self.lead_dragged()?;
        self.follow_seat(scene);
        self.combat.sim_profile.player_controller_ms += elapsed(finishing_start);
        let attacks_start = timer();
        self.finish_zombie_reaction_contacts(zombies);
        self.tell_swing();
        for contact in self.controller.take_melee_contacts() {
            self.resolve_melee_contact(scene, zombies, contact)?;
        }
        for contact in self.controller.take_firearm_contacts() {
            self.resolve_firearm_contact(scene, zombies, clock, contact)?;
        }
        for contact in self.controller.take_firearm_action_contacts() {
            self.resolve_firearm_action(scene, clock, contact)?;
        }
        for id in self.controller.take_stomp_contacts() {
            self.resolve_stomp_contact(scene, zombies, id)?;
        }
        for critical in self.controller.take_shove_contacts() {
            self.resolve_standing_shove(scene, zombies, critical)?;
        }
        self.tell_finished();
        self.combat.sim_profile.player_attacks_ms = elapsed(attacks_start);
        if !was_rope && self.controller.rope_active() {
            // Original rope enter aligns immediately, after the mover stage.
            self.collision.resolve_rope(
                scene,
                self.rope_target.ok_or("missing resident rope target")?,
                &self.controller.player,
            )?;
            self.collision.sync(&mut self.controller.player);
        }
        // Use the original footstep event and its already-drawn noise radius.
        let footsteps = self.controller.take_footsteps();
        self.update_sounds(scene, time, &footsteps);
        for footstep in footsteps {
            self.add_player_footstep(&footstep);
            log::trace!("player footstep: {:?}", footstep);
        }
        Ok(())
    }

    pub fn clear_context_key(&mut self) {
        self.context_key.clear();
    }

    pub fn pick_lock_target(
        &self,
        scene: &Scene,
        world_pixel: [f32; 2],
    ) -> Option<zomboid_scene::scene::locks::LockTarget> {
        let sq = self.controller.player.current_square?;
        let mut hits = scene
            .lock_targets(sq)
            .into_iter()
            .filter(|t| Self::sprite_hit(scene, t.square, t.object_index, world_pixel));
        let hit = hits.next()?;
        if hits.next().is_some() {
            None
        } else {
            Some(hit)
        }
    }

    pub fn keyed_lock_menu_options(
        &self,
        target: zomboid_scene::scene::locks::LockTarget,
    ) -> Vec<(zomboid_scene::scene::locks::LockAction, &'static str)> {
        use zomboid_scene::scene::locks::LockAction as A;
        let inv = &self.controller.player.inventory;
        if target.code != 0 {
            return vec![];
        }
        if target.padlock {
            return if target.key_id != -1 && inv.key_ids().contains(&target.key_id) {
                vec![(A::RemovePadlock, "Remove Padlock")]
            } else {
                vec![]
            };
        }
        inv.containers()[inv.root]
            .items
            .iter()
            .copied()
            .filter(|&i| {
                let item = &inv.items()[i];
                item.full_type == "Base.Padlock"
                    && item.container == Some(inv.root)
                    && !inv.equipment().is_equipped(i)
            })
            .map(|i| (A::InstallPadlock(i), "Use Padlock"))
            .collect()
    }

    /// ISPadlockAction/ISPadlockByCodeAction base duration 20, adjusted by
    /// ISBaseTimedAction. Admission is rechecked at completion, not at click alone.
    pub fn request_lock_action(
        &mut self,
        scene: &Scene,
        clock: Option<&GameClock>,
        target: zomboid_scene::scene::locks::LockTarget,
        action: zomboid_scene::scene::locks::LockAction,
    ) -> Result<(), String> {
        if self.window_action_busy()
            || self.controller.fence_climb_pending_or_active()
            || self.controller.rope_pending_or_active()
            || self.controller.player.is_dead()
            || self.controller.player.asleep
            || self.controller.player.aiming
        {
            return Err("player busy or unable to lock".into());
        }
        if self.controller.player.current_square != Some(target.approach)
            || !scene.lock_targets(target.approach).contains(&target)
        {
            return Err("lock target is no longer reachable".into());
        }
        let inv = &self.controller.player.inventory;
        use zomboid_scene::scene::locks::LockAction as A;
        let chosen = match action {
            A::InstallPadlock(h) | A::InstallCode { item: h, .. } => Some(h),
            A::RemovePadlock => {
                let scripts = self.inventory_ui.scripts(scene)?;
                let mut probe = inv.clone();
                let root = probe.root;
                Some(probe.with_world(
                    &scripts,
                    self.assets.inventory_sandbox(),
                    &Self::inventory_clock(clock),
                    self.assets.equipped_encumbrance_multiplier(),
                    |w| {
                        zomboid_scene::scene::locks::matching_key(w, root, target.key_id)
                            .ok_or("matching key required".into())
                    },
                )?)
            }
            A::RemoveCode(_) => None,
        };
        let identity = chosen
            .map(|h| {
                let i = inv.items().get(h).ok_or("lock item missing")?;
                let owner = i.container.ok_or("lock item detached")?;
                if inv.equipment().is_equipped(h)
                    || inv
                        .items()
                        .iter()
                        .filter(|i| i.container.is_some() && i.id == inv.items()[h].id)
                        .count()
                        != 1
                {
                    return Err("equipped or duplicate lock identity".to_owned());
                }
                Ok((h, i.id, owner))
            })
            .transpose()?;
        let t = self.inventory_snapshot(scene, clock)?.timed;
        let duration = 20.0f64
            * (1. + f64::from(t.unhappy) / 4.)
            * (1. + f64::from(t.drunk) / 4.)
            * (1. + f64::from(t.hand_pain) / 300.)
            * f64::from(t.time_modifier);
        if !duration.is_finite() || duration < 0. || duration > i32::MAX as f64 {
            return Err("invalid padlock action duration".into());
        }
        self.pending_lock_identity = identity;
        self.pending_lock = Some((target, action, duration as i32 as f32));
        Ok(())
    }

    /// Return a completed zero-animation action. The caller must execute
    /// the staged mutation before any other inventory/world action.
    pub fn tick_lock_action(
        &mut self,
        clock: Option<&GameClock>,
        cancel: bool,
    ) -> Option<(
        zomboid_scene::scene::locks::LockTarget,
        zomboid_scene::scene::locks::LockAction,
    )> {
        let (target, action, left) = self.pending_lock.as_mut()?;
        if cancel
            || self.controller.player.current_square != Some(target.approach)
            || self.controller.player.is_dead()
            || self.controller.player.asleep
        {
            self.pending_lock = None;
            self.pending_lock_identity = None;
            return None;
        }
        *left -= Self::inventory_clock(clock).get_multiplier();
        if *left > 0. {
            None
        } else {
            let result = (*target, *action);
            self.pending_lock = None;
            self.ready_lock = Some(result);
            Some(result)
        }
    }

    /// Private clone of the complete live arena and RNG. No item/key is
    /// consumed if the authoritative scene rejects a stale mutation.
    pub fn complete_lock_action(
        &mut self,
        scene: &mut Scene,
        clock: Option<&GameClock>,
        worker: Option<&mut zomboid_scene::async_stream::AsyncWorldStreamer>,
        target: zomboid_scene::scene::locks::LockTarget,
        action: zomboid_scene::scene::locks::LockAction,
    ) -> Result<(), String> {
        if self.ready_lock != Some((target, action)) {
            return Err("lock action has no matching completed timer".into());
        }
        self.ready_lock = None;
        let identity = self.pending_lock_identity.take();
        if self.controller.player.current_square != Some(target.approach) {
            return Err("lock approach changed".into());
        }
        let p = &self.controller.player;
        if let Some((h, id, owner)) = identity {
            let inv = &p.inventory;
            if !inv
                .items()
                .get(h)
                .is_some_and(|i| i.id == id && i.container == Some(owner))
                || inv.equipment().is_equipped(h)
                || inv
                    .items()
                    .iter()
                    .filter(|i| i.container.is_some() && i.id == id)
                    .count()
                    != 1
            {
                return Err("reserved lock item changed".into());
            }
        }
        let scripts = self.inventory_ui.scripts(scene)?;
        let mut inventory = p.inventory.clone();
        let mut rng = self.rng.clone();
        let root = inventory.root;
        let mutation = inventory.with_equipment_world_rng(
            &scripts,
            self.assets.inventory_sandbox(),
            &Self::inventory_clock(clock),
            self.assets.equipped_encumbrance_multiplier(),
            &mut rng,
            |w, e| {
                use zomboid_scene::scene::locks::LockAction as A;
                let consumed = match action {
                    A::InstallPadlock(h) | A::InstallCode { item: h, .. } => Some(h),
                    A::RemovePadlock => {
                        zomboid_scene::scene::locks::matching_key(w, root, target.key_id)
                    }
                    A::RemoveCode(_) => None,
                };
                if consumed.is_some_and(|h| e.is_equipped(h))
                    || identity.is_some_and(|(h, _, _)| consumed != Some(h))
                {
                    return Err("lock resource changed or equipped".into());
                }
                let m = scene.prepare_lock(target, w, root, action)?;
                if let Some(origin) = self.saved_inventory_origin.as_ref() {
                    let pos = self.position();
                    let mask = self.saved_hand_protection.ok_or("unknown native hands")?;
                    crate::saved_player_keys::export_mutated_player_record_with_equipment(
                        w,
                        root,
                        origin,
                        [pos.x, pos.y, pos.z],
                        Some(&p.stats),
                        e,
                        mask,
                    )?;
                }
                Ok(m)
            },
        )?;
        drop(scripts);
        if let Some(w) = worker {
            w.apply_lock_mutation(mutation)?;
        }
        scene.apply_lock_mutation(mutation)?;
        self.controller.player.inventory = inventory;
        self.rng = rng;
        Ok(())
    }

    pub fn window_action_busy(&self) -> bool {
        self.door_context_job.is_some()
            || self.door_metal_job.is_some()
            || self.pending_lock.is_some()
            || self.ready_lock.is_some()
            || self.door_waiting.is_some()
            || self.controller.window_action_pending_or_active()
            || self.window_waiting.is_some()
            || self.floor_glass_waiting.is_some()
    }

    /// Actual window sprite alpha hit test, restricted to cardinal adjacent windows.
    /// This is not the complete original IsoObjectPicker (occlusion/pathfinding).
    pub fn pick_adjacent_window(
        &self,
        scene: &Scene,
        world_pixel: [f32; 2],
    ) -> Option<WindowTarget> {
        let start = self.controller.player.current_square?;
        let mut hits = Vec::new();
        for dir in [
            IsoDirections::N,
            IsoDirections::W,
            IsoDirections::S,
            IsoDirections::E,
        ] {
            let Ok(Some(target)) = scene.window_in_direction(start, dir) else {
                continue;
            };
            let mut objects = vec![(target.square, target.object_index)];
            if let Some(c) = target.curtain {
                objects.push((c.square, c.object_index));
            }
            if let Some(b) = target.barricade {
                objects.push((b.square, b.object_index));
            }
            if let Some(b) = target.opposite_barricade {
                objects.push((b.square, b.object_index));
            }
            let hit = objects
                .into_iter()
                .any(|(square, index)| Self::sprite_hit(scene, square, index, world_pixel));
            if hit {
                hits.push(target);
            }
        }
        // Do not guess between overlapping distinct window sprites.
        (hits.len() == 1).then(|| hits[0])
    }

    /// Bounded adjacent sprite picking for the original zero-duration
    /// ISOpenCloseDoor action. Use the same admission and mutation as E.
    pub fn pick_adjacent_door(&self, scene: &Scene, world_pixel: [f32; 2]) -> Option<DoorTarget> {
        let start = self.controller.player.current_square?;
        let keys = self.controller.player.inventory.key_ids();
        let mut hits = Vec::new();
        for dir in [
            IsoDirections::N,
            IsoDirections::W,
            IsoDirections::S,
            IsoDirections::E,
        ] {
            let Ok(Some(t)) = scene.door_in_direction_with_keys(start, dir, &keys) else {
                continue;
            };
            if Self::sprite_hit(scene, t.square, t.object_index, world_pixel)
                && !hits.iter().any(|old: &DoorTarget| {
                    old.square == t.square && old.object_index == t.object_index
                })
            {
                hits.push(t);
            }
        }
        (hits.len() == 1).then(|| hits[0])
    }

    pub fn request_door_menu_action(
        &self,
        scene: &Scene,
        target: DoorTarget,
    ) -> Result<DoorTarget, String> {
        if self.window_action_busy()
            || self.controller.fence_climb_pending_or_active()
            || self.controller.rope_pending_or_active()
        {
            return Err("player is busy".into());
        }
        let start = self
            .controller
            .player
            .current_square
            .ok_or("no approach square")?;
        let keys = self.controller.player.inventory.key_ids();
        if scene.door_in_direction_with_keys(start, target.direction, &keys)? != Some(target) {
            return Err("door context expired".into());
        }
        Ok(target)
    }

    fn sprite_hit(
        scene: &Scene,
        square: (i32, i32, i32),
        index: usize,
        world_pixel: [f32; 2],
    ) -> bool {
        let Some(st) = scene.state.as_ref() else {
            return false;
        };
        let Some(obj) = st
            .get_grid_square(square.0, square.1, square.2)
            .and_then(|s| s.objects.get(index))
        else {
            return false;
        };
        let Some(sprite) = obj
            .sprite
            .and_then(|r| st.world.sprites.sprite(r).name.as_ref())
            .and_then(|n| scene.atlas.sprites.get(n))
        else {
            return false;
        };
        let pos = zomboid_scene::scene::iso(square.0 as f32, square.1 as f32, square.2);
        let x = pos[0] - (sprite.orig_w / 2) as f32 + sprite.off_x as f32;
        let y = pos[1] + zomboid_scene::scene::TILE_H as f32 - sprite.orig_h as f32
            + sprite.off_y as f32
            - obj.render_y_offset * 2.0;
        let (u, v) = (world_pixel[0] - x, world_pixel[1] - y);
        if u < 0.0 || v < 0.0 || u >= sprite.w as f32 || v >= sprite.h as f32 {
            return false;
        }
        scene.atlas_alpha_hit(sprite.layer, sprite.ax + u as u32, sprite.ay + v as u32)
    }

    pub fn pick_adjacent_floor_glass(
        &self,
        scene: &Scene,
        world_pixel: [f32; 2],
    ) -> Option<FloorGlassTarget> {
        let (x, y, z) = self.controller.player.current_square?;
        let mut hit = None;
        for square in [
            (x, y, z),
            (x - 1, y, z),
            (x + 1, y, z),
            (x, y - 1, z),
            (x, y + 1, z),
        ] {
            let Ok(Some(t)) = scene.floor_glass_target(square) else {
                continue;
            };
            if scene
                .floor_glass_pickup_context(self.collision.position(), t)
                .is_ok()
                && Self::sprite_hit(scene, t.square, t.object_index, world_pixel)
            {
                if hit.is_some() {
                    return None;
                }
                hit = Some(t);
            }
        }
        hit
    }

    pub fn request_floor_glass_pickup(
        &mut self,
        scene: &Scene,
        target: FloorGlassTarget,
    ) -> Result<(), String> {
        if self.window_action_busy() || self.controller.fence_climb_pending_or_active() {
            return Err("player is busy".into());
        }
        scene.floor_glass_pickup_context(self.collision.position(), target)?;
        let start = self
            .controller
            .player
            .current_square
            .ok_or("no pickup approach square")?;
        // Validate factory support without advancing the controlled RNG.
        let scripts = Scripts::new(&scene.state.as_ref().ok_or("missing scene")?.world.scripts);
        let mut check = zomboid_engine::zombie::inventory::runtime::World::new(
            &scripts,
            self.assets.inventory_sandbox().clone(),
            self.assets.equipped_encumbrance_multiplier(),
            0,
        );
        check.create_floor_glass_item(target.variant)?;
        self.controller
            .request_floor_glass_pickup(start, target.square)?;
        self.floor_glass_target = Some(target);
        Ok(())
    }

    /// Stage an actual Moveable before allowing the scene to delete anything.
    pub fn take_floor_glass_pickup(
        &mut self,
        scene: &Scene,
        clock: Option<&GameClock>,
    ) -> Result<Option<(FloorGlassTarget, usize)>, String> {
        let Some((start, end)) = self.controller.take_floor_glass_pickup() else {
            return Ok(None);
        };
        let target = self
            .floor_glass_target
            .take()
            .ok_or("pickup event without selected object")?;
        if end != target.square || self.controller.player.current_square != Some(start) {
            return Err("stale floor glass action approach".into());
        }
        scene.floor_glass_pickup_context(self.collision.position(), target)?;
        let scripts = Scripts::new(&scene.state.as_ref().ok_or("missing scene")?.world.scripts);
        let inv = &mut self.controller.player.inventory;
        let root = inv.root;
        let item = inv.with_world_rng(
            &scripts,
            self.assets.inventory_sandbox(),
            &Self::inventory_clock(clock),
            self.assets.equipped_encumbrance_multiplier(),
            &mut self.rng,
            |w| {
                let id = w.create_floor_glass_item(target.variant)?;
                if w.contains_id(root, w.items[id].id) {
                    return Err("duplicate floor glass inventory id".into());
                }
                Ok(id)
            },
        )?;
        Ok(Some((target, item)))
    }

    pub fn await_floor_glass_pickup(&mut self, target: FloorGlassTarget, item: usize) {
        self.floor_glass_waiting = Some((target, item));
    }

    pub fn complete_floor_glass_pickup(
        &mut self,
        scene: &Scene,
        clock: Option<&GameClock>,
        item: usize,
    ) -> Result<(), String> {
        let scripts = Scripts::new(&scene.state.as_ref().ok_or("missing scene")?.world.scripts);
        let inv = &mut self.controller.player.inventory;
        let root = inv.root;
        inv.with_world_rng(
            &scripts,
            self.assets.inventory_sandbox(),
            &Self::inventory_clock(clock),
            self.assets.equipped_encumbrance_multiplier(),
            &mut self.rng,
            |w| {
                if !matches!(
                    w.items.get(item).map(|i| &i.kind),
                    Some(zomboid_engine::zombie::inventory::runtime::item::Kind::BrokenGlass(_))
                ) {
                    return Err("invalid staged glass item".into());
                }
                if w.add_item(root, item)? != item {
                    return Err("duplicate floor glass inventory id".into());
                }
                Ok(())
            },
        )?;
        let severity = self
            .assets
            .inventory_sandbox()
            .get_int("InjurySeverity")
            .ok_or("missing InjurySeverity")?;
        let lua_rng = self.pickup_lua_rng.get_or_insert_with(|| {
            RandAbstract::new(CellularAutomatonRng::new(
                zomboid_engine::zombie::core::random::pz_seed_generator::seed_bytes(
                    zomboid_engine::zombie::game_window::RAND_LUA_SEED,
                ),
            ))
        });
        self.controller.player.apply_floor_glass_pickup_injury(
            false,
            severity,
            &mut self.rng,
            lua_rng,
        )?;
        Ok(())
    }

    fn available_items(&self, full_type: &str) -> Vec<usize> {
        let inv = &self.controller.player.inventory;
        inv.containers()[inv.root]
            .items
            .iter()
            .copied()
            .filter(|&id| {
                let it = &inv.items()[id];
                it.full_type == full_type
                    && !it.broken
                    && it.condition > 0
                    && it.tool_head.as_ref().is_none_or(|h| h.condition > 0)
            })
            .collect()
    }

    fn metal_action<T: Into<zomboid_scene::scene::metal_barricade::MetalSite> + Copy>(
        &self,
        t: T,
        remove: bool,
        bars: bool,
    ) -> Result<zomboid_scene::scene::metal_barricade::MetalBarricadeAction, String> {
        use zomboid_engine::zombie::inventory::runtime::item::Kind;
        use zomboid_scene::scene::metal_barricade::MetalBarricadeAction as A;
        if self.saved_inventory_origin.is_some()
            && self
                .saved_hand_protection
                .unwrap_or([true; 2])
                .into_iter()
                .any(|v| v)
        {
            return Err("welding cannot change protected native hand slots".into());
        }
        let t = t.into();
        let inv = &self.controller.player.inventory;
        let e = inv.equipment();
        let torch = e.primary().ok_or("equip BlowTorch in primary hand")?;
        let owned = |id: usize, name: &str| {
            inv.items().get(id).filter(|i| {
                i.full_type == name
                    && i.container == Some(inv.root)
                    && inv.containers()[inv.root]
                        .items
                        .iter()
                        .filter(|&&x| x == id)
                        .count()
                        == 1
                    && !i.broken
                    && i.condition > 0
            })
        };
        let tool = owned(torch, "Base.BlowTorch")
            .ok_or("primary hand is not an owned usable BlowTorch")?;
        if !matches!(tool.kind, Kind::Drainable(_)) || tool.uses < 1 {
            return Err("BlowTorch has no usable fuel".into());
        }
        if remove {
            if !t.barricade().is_some_and(|b| {
                b.num_planks() == 0
                    && ((b.metal_health > 0 && b.metal_bar_health == 0)
                        || (b.metal_bar_health > 0 && b.metal_health == 0))
            }) {
                return Err("no character-side metal barricade".into());
            }
            Ok(A::Remove { torch })
        } else {
            if t.barricade().is_some() {
                return Err("character-side barricade already present".into());
            }
            let material = e
                .secondary()
                .ok_or("equip metal material in secondary hand")?;
            let ty = if bars {
                "Base.MetalBar"
            } else {
                "Base.SheetMetal"
            };
            let item =
                owned(material, ty).ok_or("secondary hand is not owned usable metal material")?;
            if (if bars {
                !matches!(item.kind, Kind::WindowTool)
            } else {
                !matches!(item.kind, Kind::Combo)
            }) || item.condition_max <= 0
                || item.condition > item.condition_max
            {
                return Err("unsupported metal material".into());
            }
            if bars {
                let mut seen = std::collections::HashSet::new();
                let count = inv.containers()[inv.root]
                    .items
                    .iter()
                    .filter(|&&i| {
                        inv.items().get(i).is_some_and(|it| {
                            it.full_type == ty
                                && it.container == Some(inv.root)
                                && matches!(it.kind, Kind::WindowTool)
                                && seen.insert(i)
                        })
                    })
                    .count();
                if count < 3 {
                    return Err("three root MetalBar items required".into());
                }
                Ok(A::Bars { torch, material })
            } else {
                Ok(A::Sheet { torch, material })
            }
        }
    }

    pub(crate) fn metal_preflight<
        T: Into<zomboid_scene::scene::metal_barricade::MetalSite> + Copy,
    >(
        &self,
        scene: &Scene,
        t: T,
        remove: bool,
        bars: bool,
    ) -> Result<zomboid_scene::scene::metal_barricade::MetalBarricadeAction, String> {
        use zomboid_scene::scene::metal_barricade::{
            metal_strength, MetalBarricadeAction as A, MetalBarricadeMutation,
        };
        let action = self.metal_action(t, remove, bars)?;
        let health = match action {
            A::Sheet { material, .. } | A::Bars { material, .. } => {
                let i = &self.controller.player.inventory.items()[material];
                let p = &self.controller.player;
                ((i.condition as f32 / i.condition_max as f32 * 5000.0) as i32 as f32
                    * metal_strength(p.perk_level("MetalWelding"), p.perk_level("Woodwork")))
                    as i32
            }
            A::Remove { .. } => 0,
        };
        scene.validate_metal_barricade(MetalBarricadeMutation {
            target: t,
            health,
            bars: matches!(action, A::Bars { .. })
                || (remove && t.into().barricade().is_some_and(|b| b.metal_bar_health > 0)),
        })?;
        Ok(action)
    }

    /// ISBarricadeAction / ISUnbarricadeAction. The animation event is only
    /// permission to try completion; the scene and exact hand handles are
    /// checked again. Stage inventory and RNG before touching either scene.
    pub fn complete_metal_work(
        &mut self,
        scene: &mut Scene,
        clock: Option<&GameClock>,
        worker: Option<&mut zomboid_scene::async_stream::AsyncWorldStreamer>,
        target: WindowTarget,
    ) -> Result<(), String> {
        use zomboid_scene::scene::metal_barricade::MetalBarricadeAction as A;
        let action = self
            .pending_metal
            .take()
            .ok_or("metal action completion without reservation")?;
        if self.controller.player.current_square != Some(target.span.0)
            || self.controller.player.is_dead()
            || self.controller.player.asleep
            || self.controller.player.aiming
        {
            return Err("welding actor/approach no longer valid".into());
        }
        let remove = matches!(action, A::Remove { .. });
        if self.metal_preflight(scene, target, remove, matches!(action, A::Bars { .. }))? != action
        {
            return Err("welding equipment changed".into());
        }
        let (mutation, inventory, xp, rng) = self.stage_metal_work(scene, clock, target, action)?;
        if let Some(worker) = worker {
            worker.apply_metal_mutation(mutation)?;
            self.metal_publication = Some(mutation);
            self.await_window_mutation(target, WindowMutation::MetalWorkReady);
        } else {
            scene.apply_metal_barricade_unrebuilt(mutation)?;
            scene.rebuild();
        }
        self.controller.player.inventory = inventory;
        self.controller.player.xp = xp;
        self.rng = rng;
        Ok(())
    }

    fn stage_metal_work<T: Into<zomboid_scene::scene::metal_barricade::MetalSite> + Copy>(
        &self,
        scene: &Scene,
        clock: Option<&GameClock>,
        target: T,
        action: zomboid_scene::scene::metal_barricade::MetalBarricadeAction,
    ) -> Result<
        (
            zomboid_scene::scene::metal_barricade::MetalBarricadeMutation<T>,
            zomboid_engine::zombie::characters::player_inventory::PlayerInventory,
            zomboid_engine::zombie::characters::iso_game_character::Xp,
            RandAbstract<Random>,
        ),
        String,
    > {
        use zomboid_engine::zombie::characters::player_equipment::HandSlot;
        use zomboid_scene::scene::metal_barricade::{metal_strength, MetalBarricadeAction as A};
        let remove = matches!(action, A::Remove { .. });
        let p = &self.controller.player;
        let strength = metal_strength(p.perk_level("MetalWelding"), p.perk_level("Woodwork"));
        let mut xp = p.xp.clone();
        if !remove {
            xp.award_metal_construction()?;
        }
        let scripts = self.inventory_ui.scripts(scene)?;
        let mut inventory = p.inventory.clone();
        let root = inventory.root;
        let mut rng = self.rng.clone();
        let mutation = inventory.with_equipment_world_rng(
            &scripts,
            self.assets.inventory_sandbox(),
            &Self::inventory_clock(clock),
            self.assets.equipped_encumbrance_multiplier(),
            &mut rng,
            |w, e| {
                let m = scene.prepare_metal_barricade(target, w, root, action, strength)?;
                // The original clears the secondary hand after construction,
                // even when RemoveAll consumed a different matching sheet.
                if matches!(action, A::Sheet { .. } | A::Bars { .. }) {
                    e.set_hand(w, root, HandSlot::Secondary, None)?;
                }
                // Reject an operation that cannot be safely written into the
                // source player record, before committing the world half.
                if let Some(origin) = self.saved_inventory_origin.as_ref() {
                    let mask = self
                        .saved_hand_protection
                        .ok_or("unknown native hand references")?;
                    let pos = self.position();
                    crate::saved_player_keys::export_player_with_welding_xp(
                        w,
                        root,
                        origin,
                        [pos.x, pos.y, pos.z],
                        &p.stats,
                        e,
                        mask,
                        &xp,
                    )?;
                }
                Ok(m)
            },
        )?;
        drop(scripts);
        Ok((mutation, inventory, xp, rng))
    }

    pub fn window_menu_options(
        &self,
        scene: &Scene,
        t: WindowTarget,
    ) -> Vec<(WindowMenuAction, &'static str, bool)> {
        use WindowMenuAction as A;
        let mut opts = Vec::new();
        let clear = t.barricade.is_none() && t.opposite_barricade.is_none();
        if !t.smashed {
            opts.push((
                A::Toggle,
                if t.open {
                    "Close window"
                } else {
                    "Open window"
                },
                t.barricade.is_none() && !(t.open && t.perma_locked),
            ));
            if !t.open {
                opts.push((
                    A::Smash,
                    "Smash window",
                    clear && scene.window_smash_spawns_glass(t).is_ok(),
                ));
            }
        }
        if t.open || t.smashed {
            opts.push((
                A::Climb,
                "Climb through",
                scene.window_climb_positioning(t).is_ok(),
            ));
        }
        if t.smashed && !t.glass_removed {
            opts.push((
                A::RemoveGlass,
                "Remove broken glass",
                clear
                    && scene
                        .validate_window_mutation(t, WindowMutation::RemoveGlass)
                        .is_ok(),
            ));
        }
        if let Some(c) = t.curtain {
            let local = c.square == t.span.0;
            opts.push((
                A::ToggleCurtain,
                if c.open {
                    "Close curtains"
                } else {
                    "Open curtains"
                },
                local
                    && scene
                        .validate_window_mutation(t, WindowMutation::ToggleCurtain)
                        .is_ok(),
            ));
            opts.push((
                A::RemoveSheet,
                "Remove curtains",
                local
                    && scene
                        .validate_window_mutation(t, WindowMutation::RemoveSheet)
                        .is_ok(),
            ));
        } else {
            opts.push((
                A::AddSheet,
                "Add sheet",
                !self.available_items("Base.Sheet").is_empty()
                    && scene
                        .validate_window_mutation(t, WindowMutation::AddSheet)
                        .is_ok(),
            ));
        }
        let count = t.barricade.map_or(0, |b| b.num_planks());
        if count < 4 && t.barricade.is_none_or(|b| b.is_wooden()) {
            opts.push((
                A::Barricade,
                "Barricade (planks)",
                !self.available_items("Base.Hammer").is_empty()
                    && !self.available_items("Base.Plank").is_empty()
                    && self.available_items("Base.Nails").len() >= 2
                    && scene
                        .validate_window_mutation(
                            t,
                            WindowMutation::Barricade { plank_health: 1000 },
                        )
                        .is_ok(),
            ));
        }
        if count > 0 {
            opts.push((
                A::Unbarricade,
                "Unbarricade",
                (!self.available_items("Base.Hammer").is_empty()
                    || !self.available_items("Base.Crowbar").is_empty())
                    && scene
                        .validate_window_mutation(t, WindowMutation::Unbarricade)
                        .is_ok(),
            ));
        }
        if t.barricade.is_none() {
            opts.push((
                A::MetalSheet,
                "Barricade (metal sheet)",
                (self.metal_preflight(scene, t, false, false).is_ok()
                    || self.window_context_metal_available(scene, t, A::MetalSheet)),
            ));
            opts.push((
                A::MetalBars,
                "Barricade (metal bars)",
                (self.metal_preflight(scene, t, false, true).is_ok()
                    || self.window_context_metal_available(scene, t, A::MetalBars)),
            ));
        } else if t
            .barricade
            .is_some_and(|b| b.metal_health > 0 || b.metal_bar_health > 0)
        {
            opts.push((
                A::RemoveMetal,
                "Remove metal barricade",
                (self.metal_preflight(scene, t, true, false).is_ok()
                    || self.window_context_metal_available(scene, t, A::RemoveMetal)),
            ));
        }
        opts
    }

    /// Request one original adjacent action. Materials are reserved by stable
    /// arena handle until the scene has acknowledged the actual completion.
    pub fn request_window_menu_action(
        &mut self,
        scene: &Scene,
        t: WindowTarget,
        action: WindowMenuAction,
    ) -> Result<Option<WindowMutation>, String> {
        use WindowMenuAction as A;
        if self.window_action_busy()
            || self.controller.fence_climb_pending_or_active()
            || self.controller.player.current_square != Some(t.span.0)
            || scene.observe_window(t)? != t
        {
            return Err("stale or busy adjacent window context".into());
        }
        if !self
            .window_menu_options(scene, t)
            .iter()
            .any(|(a, _, enabled)| *a == action && *enabled)
        {
            return Err("window action requirements not met".into());
        }
        if let Some(name) = match action {
            A::RemoveSheet => Some("Base.Sheet"),
            A::Unbarricade => Some("Base.Plank"),
            _ => None,
        } {
            let scripts = Scripts::new(&scene.state.as_ref().ok_or("missing scene")?.world.scripts);
            let mut check = zomboid_engine::zombie::inventory::runtime::World::new(
                &scripts,
                self.assets.inventory_sandbox().clone(),
                self.assets.equipped_encumbrance_multiplier(),
                0,
            );
            check
                .create_item(name)?
                .ok_or("missing returned window material script")?;
        }
        let (start, end) = t.span;
        let mut materials = WindowMaterials::default();
        let request = match action {
            A::Toggle => self.controller.request_window_toggle_with_lock(
                start,
                end,
                !t.open,
                t.locked,
                t.perma_locked,
                t.exterior,
            ),
            A::Climb => request_window_climb(&mut self.controller, scene, t),
            A::Smash => self.controller.request_window_smash_with_floor_glass(
                start,
                end,
                scene.window_smash_spawns_glass(t)?,
            ),
            A::RemoveGlass => self.controller.request_window_remove_glass(start, end),
            A::ToggleCurtain => return Ok(Some(WindowMutation::ToggleCurtain)),
            A::AddSheet => {
                let sheet = self.available_items("Base.Sheet")[0];
                materials.required.push(sheet);
                materials.consume.push(sheet);
                self.controller
                    .request_window_aux(start, end, WindowAuxAction::AddSheet)
            }
            A::RemoveSheet => {
                materials.returned = Some(("Base.Sheet", None));
                self.controller
                    .request_window_aux(start, end, WindowAuxAction::RemoveSheet)
            }
            A::Barricade => {
                let hammer = self.available_items("Base.Hammer")[0];
                let plank = self.available_items("Base.Plank")[0];
                let nails = self.available_items("Base.Nails");
                materials
                    .required
                    .extend([hammer, plank, nails[0], nails[1]]);
                materials.consume.extend([plank, nails[0], nails[1]]);
                let p = &self.controller.player.inventory.items()[plank];
                let modif = match self.controller.player.perk_level("Woodwork") {
                    2 => 1.1,
                    3 => 1.14,
                    4 => 1.18,
                    5 => 1.22,
                    6 => 1.26,
                    7 => 1.3,
                    8 => 1.34,
                    9 => 1.4,
                    10 => 1.5,
                    _ => 1.0,
                };
                let plank_health = (((p.condition as f32 / p.condition_max as f32 * 1000.0) as i32)
                    as f32
                    * modif) as i32;
                scene.validate_window_mutation(t, WindowMutation::Barricade { plank_health })?;
                self.controller.request_window_aux(
                    start,
                    end,
                    WindowAuxAction::Barricade { plank_health },
                )
            }
            A::MetalSheet | A::MetalBars | A::RemoveMetal => {
                let remove = action == A::RemoveMetal;
                let metal = match self.metal_preflight(scene, t, remove, action == A::MetalBars) {
                    Ok(m) => m,
                    Err(_) => {
                        self.request_context_metal(scene, t.into(), action)?;
                        return Ok(None);
                    }
                };
                let p = &self.controller.player;
                let aux = WindowAuxAction::MetalWork {
                    remove,
                    welding: p.perk_level("MetalWelding"),
                };
                let base = aux.duration(p.perk_level("Woodwork"), p.has_trait("Handy"));
                let duration = DesktopInventory::timing(p, self.assets.inventory_sandbox())?
                    .adjust_max_time(f64::from(base))? as i32;
                self.controller
                    .request_window_aux_duration(start, end, aux, duration as f32)?;
                self.pending_metal = Some(metal);
                self.window_target = Some(t);
                self.window_materials = WindowMaterials::default();
                return Ok(None);
            }
            A::Unbarricade => {
                let crowbars = self.available_items("Base.Crowbar");
                let crowbar = !crowbars.is_empty();
                let tool = if crowbar {
                    crowbars[0]
                } else {
                    self.available_items("Base.Hammer")[0]
                };
                materials.required.push(tool);
                let barricade = t.barricade.ok_or("missing barricade")?;
                // Original removePlank returns a new plank; condition computed
                // from its actual script maximum when factory creates it.
                materials.returned = Some(("Base.Plank", barricade.last_plank_health()));
                self.controller.request_window_aux(
                    start,
                    end,
                    WindowAuxAction::Unbarricade {
                        crowbar,
                        high: barricade.num_planks() % 2 == 0,
                    },
                )
            }
        };
        request?;
        self.window_target = Some(t);
        self.window_materials = materials;
        Ok(None)
    }

    pub fn seed_window_demo(
        &mut self,
        scene: &Scene,
        clock: Option<&GameClock>,
    ) -> Result<(), String> {
        let scripts = Scripts::new(&scene.state.as_ref().ok_or("missing scene")?.world.scripts);
        let inv = &mut self.controller.player.inventory;
        let root = inv.root;
        inv.with_world_rng(
            &scripts,
            self.assets.inventory_sandbox(),
            &Self::inventory_clock(clock),
            self.assets.equipped_encumbrance_multiplier(),
            &mut self.rng,
            |w| {
                for name in [
                    "Base.Hammer",
                    "Base.Crowbar",
                    "Base.Plank",
                    "Base.Plank",
                    "Base.Sheet",
                    "Base.Nails",
                    "Base.Nails",
                    "Base.Nails",
                    "Base.Nails",
                ] {
                    // Explicit demo items use the original script factory.
                    w.add_item_type(root, name)?
                        .ok_or_else(|| format!("missing fixture item {name}"))?;
                }
                Ok(())
            },
        )
    }

    fn validate_window_materials(&self) -> Result<(), String> {
        let inv = &self.controller.player.inventory;
        for &id in &self.window_materials.required {
            let item = inv.items().get(id).ok_or("window material removed")?;
            if item.container != Some(inv.root)
                || item.condition <= 0
                || item.broken
                || item.tool_head.as_ref().is_some_and(|h| h.condition <= 0)
                || !inv.containers()[inv.root].items.contains(&id)
            {
                return Err("window material no longer available".into());
            }
        }
        Ok(())
    }

    pub fn complete_window_materials(
        &mut self,
        scene: &Scene,
        clock: Option<&GameClock>,
    ) -> Result<(), String> {
        self.validate_window_materials()?;
        let materials = self.window_materials.clone();
        if materials.consume.is_empty() && materials.returned.is_none() {
            self.window_materials = WindowMaterials::default();
            return Ok(());
        }
        let scripts = Scripts::new(&scene.state.as_ref().ok_or("missing scene")?.world.scripts);
        let inv = &mut self.controller.player.inventory;
        let root = inv.root;
        inv.with_world_rng(
            &scripts,
            self.assets.inventory_sandbox(),
            &Self::inventory_clock(clock),
            self.assets.equipped_encumbrance_multiplier(),
            &mut self.rng,
            |w| {
                if let Some((name, health)) = materials.returned {
                    let id = w
                        .add_item_type(root, name)?
                        .ok_or("missing returned window material")?;
                    if let Some(health) = health {
                        let max = w.items[id].condition_max;
                        w.items[id].set_condition_no_sound(
                            (max as f32 * (health as f32 / 1000.0).min(1.0)).max(1.0) as i32,
                        );
                    }
                }
                for id in materials.consume {
                    w.remove_item(root, id)?;
                }
                Ok(())
            },
        )?;
        self.window_materials = WindowMaterials::default();
        Ok(())
    }

    /// Drain the one-shot animation event while preserving the selected object identity.
    pub fn take_window_mutation(
        &mut self,
    ) -> Result<Option<(WindowTarget, WindowMutation)>, String> {
        let Some((start, end, mutation)) = self.controller.take_window_mutation() else {
            if !self.controller.window_action_pending_or_active()
                && self.pending_metal.take().is_some()
            {
                self.window_target = None;
            }
            return Ok(None);
        };
        self.validate_window_materials()?;
        let target = self
            .window_target
            .take()
            .ok_or("window event without selected object")?;
        if target.span != (start, end)
            || matches!(mutation,WindowMutation::Toggle {open} if target.open==open)
        {
            return Err("window animation event does not match selected object".into());
        }
        Ok(Some((target, mutation)))
    }

    pub fn expected_window_mutation(
        mut target: WindowTarget,
        mutation: WindowMutation,
    ) -> WindowTarget {
        match mutation {
            WindowMutation::Toggle { open } => {
                target.open = open;
                target.locked = false;
            }
            WindowMutation::BreakLock => target.perma_locked = true,
            _ => {}
        }
        target
    }

    pub fn await_window_mutation(&mut self, target: WindowTarget, mutation: WindowMutation) {
        self.window_waiting = Some((target, mutation));
    }

    pub fn complete_window_mutation(
        &mut self,
        scene: &Scene,
        clock: Option<&GameClock>,
        target: WindowTarget,
        mutation: WindowMutation,
        result: Result<(), String>,
    ) -> Result<(), String> {
        if self.window_waiting != Some((target, mutation)) {
            return Err("unexpected window acknowledgement".into());
        }
        self.window_waiting = None;
        if let Err(e) = result {
            self.cancel_rejected_window_mutation();
            return Err(e);
        }
        let after = scene.observe_window(target)?;
        if mutation == WindowMutation::MetalWorkReady {
            let expected = self
                .metal_publication
                .take()
                .ok_or("missing metal publication reservation")?;
            let valid = if expected.health == 0 {
                after.barricade.is_none()
            } else {
                after.barricade.is_some_and(|b| {
                    b.num_planks() == 0
                        && b.metal_health == if expected.bars { 0 } else { expected.health }
                        && b.metal_bar_health == if expected.bars { expected.health } else { 0 }
                })
            };
            if expected.target != target || !valid {
                return Err("metal publication did not match committed mutation".into());
            }
            return Ok(());
        }
        if !target.mutation_observed(mutation, after) {
            return Err("window acknowledgement did not publish requested state".into());
        }
        self.complete_window_materials(scene, clock)
    }

    pub fn cancel_rejected_window_mutation(&mut self) {
        self.window_waiting = None;
        self.pending_metal = None;
        self.window_target = None;
        self.window_materials = WindowMaterials::default();
        self.controller.cancel_window_action();
    }

    /// The messages of the body to the session (`ExerciseNews`)
    pub fn session_news(&mut self) -> zomboid_engine::zombie::characters::exercise::ExerciseNews {
        let mut news = self.controller.exercise_news();
        news.context_key = self.context_nothing.take();
        news
    }

    pub fn take_context_feedback(&mut self) -> Option<&'static str> {
        self.context_feedback.take()
    }

    /// PlayerSitOnFurnitureState.isVisibleZombieNearby, and PlayerGetUpState.ejectFromSolidFurniture once the player
    /// stood up.
    fn follow_seat(&mut self, scene: &Scene) {
        let p = self.position();
        let own = [p.x, p.y, p.z].map(|v| v.floor() as i32);
        if self.controller.is_sitting_on_furniture() {
            let near = self.combat.actors.iter().enumerate().any(|(id, z)| {
                z.as_ref().is_some_and(|z| {
                    let m = &z.character.moving;
                    let at = [m.x, m.y, m.z].map(|v| v.floor() as i32);
                    let (dx, dy) = (at[0] - own[0], at[1] - own[1]);
                    // IsoDirections.values(): the eight neighbours and `Max`, the square itself
                    at[2] == own[2]
                        && dx.abs() <= 1
                        && dy.abs() <= 1
                        && crate::desktop_sight::alpha(id) > 0.0
                })
            });
            if near {
                self.controller.get_up_quick();
            }
        }
        let Some(seat) = self.controller.take_left_seat() else {
            return;
        };
        let dir = self.controller.player.base.forward_iso_direction();
        let (dx, dy) = (dir.dx(), dir.dy());
        use zomboid_engine::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;
        let solid = scene.state.as_ref().is_some_and(|st| {
            st.get_grid_square(seat.square.0, seat.square.1, seat.square.2)
                .is_some_and(|q| q.has(F::solid) || q.has(F::solidtrans))
        });
        if solid
            && own == [seat.square.0, seat.square.1, seat.square.2]
            && dx.abs() + dy.abs() == 1
            && !scene.test_collide_adjacent(seat.square, dx, dy, 0)
        {
            let edge = |at: i32, d: i32, now: f32| match d {
                -1 => at as f32 - 0.05,
                1 => (at + 1) as f32 + 0.05,
                _ => now,
            };
            let to = [edge(seat.square.0, dx, p.x), edge(seat.square.1, dy, p.y)];
            self.collision.put(scene, to);
            self.collision.sync(&mut self.controller.player);
        }
    }

    /// The seconds of the clips Bob_SatChairIn and Bob_SatChairOut
    pub fn seat_clips(&self) -> [f32; 2] {
        ["Bob_SatChairIn", "Bob_SatChairOut"]
            .map(|name| self.assets.clips.get(name).map_or(0.0, |c| c.duration))
    }

    /// Shift+Interact follows the original curtain-only window context branch.
    pub fn update_curtain_context_key(
        &mut self,
        scene: &Scene,
        down: bool,
        allow: bool,
    ) -> Result<Option<WindowTarget>, String> {
        if !allow || self.window_action_busy() || self.controller.fence_climb_pending_or_active() {
            self.context_key.clear();
            return Ok(None);
        }
        let f = self.controller.player.base.forward_direction;
        let dir = IsoDirections::from_angle_xy(f.x, f.y);
        let pos = self.collision.position();
        let mut result = Ok(None);
        self.context_key
            .update(down, 1.0 / TICK_HZ, true, true, |_| {
                match scene.player_window_context(pos, dir) {
                    Ok(Some(t))
                        if scene
                            .validate_window_mutation(t, WindowMutation::ToggleCurtain)
                            .is_ok() =>
                    {
                        result = Ok(Some(t));
                        true
                    }
                    Err(e) => {
                        result = Err(e);
                        false
                    }
                    _ => false,
                }
            });
        result
    }

    /// Original use-key timing and scoped directional window/door/fence
    /// selection. Return true only for an immediate directional door request.
    pub fn update_context_key(
        &mut self,
        scene: &Scene,
        down: bool,
        allow: bool,
    ) -> Result<bool, String> {
        self.update_context_key_target(scene, down, allow)
            .map(|t| t.is_some())
    }

    pub fn await_door_mutation(&mut self, target: DoorTarget) {
        self.door_waiting = Some(target);
    }

    pub fn complete_door_mutation(&mut self, target: DoorTarget) {
        if self.door_waiting == Some(target) {
            self.door_waiting = None;
        }
    }

    pub fn update_context_key_target(
        &mut self,
        scene: &Scene,
        down: bool,
        allow: bool,
    ) -> Result<Option<DoorTarget>, String> {
        let mut door_target = None;
        let climb_penalty = self.climb_penalty();
        let nothing = &mut self.context_nothing;
        let mut result = Ok(());
        let p = self.collision.position();
        let forward = self.controller.player.base.forward_direction;
        let facing = IsoDirections::from_angle_xy(forward.x, forward.y);
        let controller = &mut self.controller;
        if !allow
            || self.door_context_job.is_some()
            || self.door_metal_job.is_some()
            || self.pending_lock.is_some()
            || self.door_waiting.is_some()
            || controller.rope_pending_or_active()
            || controller.fence_climb_pending_or_active()
            || controller.window_action_pending_or_active()
            || self.window_waiting.is_some()
            || self.floor_glass_waiting.is_some()
        {
            // This bounded host action cannot be queued while another
            // interaction or movement owns the player.
            self.context_key.clear();
            return Ok(None);
        }
        self.context_key
            .update(down, 1.0 / TICK_HZ, true, true, |seconds| {
                match scene.player_rope_context(p, facing, seconds) {
                    Ok(Some(_)) if controller.window_order_ignored() => return true,
                    Ok(Some((target, _entry, up))) => {
                        let exit = match target.exit {
                            RopeTransition::Fence(_) => RopeExit::Fence,
                            RopeTransition::Window(_) => RopeExit::OpenWindow,
                        };
                        let request =
                            scene
                                .rope_transition_span(target, target.exit)
                                .and_then(|span| {
                                    controller.request_rope(
                                        target.bottom,
                                        target.top,
                                        target.direction,
                                        span,
                                        exit,
                                        up,
                                    )
                                });
                        return match request {
                            Ok(()) => {
                                self.rope_target = Some(target);
                                true
                            }
                            Err(e) => {
                                result = Err(e);
                                false
                            }
                        };
                    }
                    Ok(None) => {}
                    Err(e) => {
                        result = Err(e);
                        return false;
                    }
                }
                match scene.player_window_context(p, facing) {
                    Ok(Some(_)) if controller.window_order_ignored() => return true,
                    Ok(Some(target)) => {
                        let floor = scene.window_climb_floor(target);
                        let climb = floor.is_ok();
                        let action = if target.smashed {
                            // isSafeToClimbOver: a short press does not climb out over nothing.
                            // shortcut: nor over stairs one level below, where the original does
                            ((target.glass_removed && floor == Ok(true) || seconds >= 0.5) && climb)
                                .then_some(ContextAction::ClimbThroughWindow)
                        } else {
                            if target.barricade.is_some()
                                || (seconds >= 0.5 && target.opposite_barricade.is_some())
                            {
                                None
                            } else {
                                intact_window_context(
                                    target.open,
                                    target.perma_locked,
                                    seconds,
                                    climb,
                                )
                            }
                        };
                        let request = match action {
                            Some(ContextAction::ClimbThroughWindow) => {
                                request_window_climb(controller, scene, target)
                            }
                            Some(ContextAction::ToggleWindow) => controller
                                .request_window_toggle_with_lock(
                                    target.span.0,
                                    target.span.1,
                                    !target.open,
                                    target.locked,
                                    target.perma_locked,
                                    target.exterior,
                                ),
                            _ => return false,
                        };
                        match request {
                            Ok(()) => {
                                if !target.open
                                    && target.perma_locked
                                    && action == Some(ContextAction::ToggleWindow)
                                {
                                    self.context_feedback = Some("Window permanently locked");
                                }
                                self.window_target = Some(target);
                                return true;
                            }
                            Err(e) => {
                                result = Err(e);
                                return false;
                            }
                        }
                    }
                    Ok(None) => {}
                    Err(e) => {
                        result = Err(e);
                        return false;
                    }
                }
                match scene.player_door_context_with_keys(
                    p,
                    facing,
                    &controller.player.inventory.key_ids(),
                ) {
                    Ok(Some(target)) => {
                        door_target = Some(target);
                        return true;
                    }
                    Ok(None) => {}
                    Err(e) => {
                        result = Err(e);
                        return false;
                    }
                }
                match scene.player_tall_wall_context(p, facing) {
                    Ok(Some((start, end))) => {
                        return match controller.request_tall_wall_climb(
                            start,
                            end,
                            climb_penalty,
                            &mut self.rng,
                        ) {
                            Ok(()) => true,
                            Err(e) => {
                                result = Err(e);
                                false
                            }
                        };
                    }
                    Ok(None) => {}
                    Err(e) => {
                        result = Err(e);
                        return false;
                    }
                }
                match scene.player_low_fence_context(p, facing) {
                    Ok(Some((start, end))) => {
                        // An ineligible initiation is not a door interaction.
                        controller.request_low_fence_climb(start, end).is_ok()
                    }
                    Ok(None) => {
                        *nothing = Some(context_press_milliseconds(seconds));
                        false
                    }
                    Err(e) => {
                        result = Err(e);
                        false
                    }
                }
            });
        result.map(|()| door_target)
    }
}

#[cfg(test)]
mod character_handoff_tests {
    use super::*;
    use zomboid_engine::zombie::{
        lua::character_spawn::SelectedCharacter,
        scripting::objects::resource_location::ResourceLocation,
        ui::ui_3d_model::MenuAvatarClothing,
    };

    #[test]
    #[ignore = "requires installed Project Zomboid 42.21 map/assets (PZ_ROOT)"]
    fn authored_scene_new_game_character_reaches_desktop_player() -> Result<(), String> {
        let root = PathBuf::from(std::env::var_os("PZ_ROOT").ok_or("PZ_ROOT")?);
        let spawn = Player {
            x: 8303.5,
            y: 11689.5,
            z: 0,
        };
        let scene = zomboid_scene::scene::load_streaming(&root, None, spawn.x, spawn.y, 2, false)
            .map_err(|e| e.to_string())?;
        let trait_id = ResourceLocation::of("Brave")?;
        let character = SelectedCharacter {
            descriptor: SurvivorDesc {
                female: true,
                forename: "Rust Handoff".into(),
                ..Default::default()
            },
            traits: vec![trait_id.clone()],
            trait_xp: vec![],
            skin_texture: "FemaleBody05".into(),
            hair: None,
            beard: None,
            clothing: vec![MenuAvatarClothing {
                asset: "Apron_BBQ".into(),
                tint: [255; 3],
                texture_choice: Some(0),
                base_texture: None,
            }],
            worn: vec![],
        };
        let mut player =
            DesktopPlayer::new_with_character(&root, &scene, spawn, None, Some(&character))?;
        let local = &player.controller.player;
        assert_eq!(
            (
                local.base.moving.x,
                local.base.moving.y,
                local.base.moving.z
            ),
            (spawn.x, spawn.y, spawn.z as f32)
        );
        assert_eq!(
            local.base.descriptor.as_ref().map(|d| d.forename.as_str()),
            Some("Rust Handoff")
        );
        assert_eq!(
            local.base.human_visual.skin_texture_name.as_deref(),
            Some("FemaleBody05")
        );
        assert!(local.base.female);
        assert!(
            local.traits.get(&trait_id),
            "selected trait was dropped at desktop handoff"
        );
        assert!(
            !player.appearance_visuals.is_empty(),
            "installed hair/clothing produced no desktop model visuals"
        );
        assert!(
            player
                .texture
                .0
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[3] != 0),
            "composited body texture is transparent"
        );
        let palette = player.palette()?;
        assert_eq!(
            palette.len(),
            player.render_skinning().num_bones(),
            "female palette uses the wrong target skeleton"
        );
        let before = player.position();
        for _ in 0..10 {
            player.tick(
                &scene,
                [false, false, false, true],
                false,
                false,
                None,
                |_, _| {},
            )?;
        }
        let after = player.position();
        assert!(
            (after.x - before.x).abs() + (after.y - before.y).abs() > 0.01,
            "selected character did not move in the authored scene"
        );
        Ok(())
    }
}

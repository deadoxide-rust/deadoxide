//! The members the ported states call that need nothing from the session, each with the reason read in the original's
//! body: it does nothing in a local game, or another part of the port does it. `MenuSession::not_ported` stays silent
//! for these; every other member it is given is a real gap and is logged once.

/// (member as the state names it, why nothing is missing)
const ANSWERED: &[(&str, &str)] = &[
    // empty, or nothing in a local game without the debug mode
    ("scripting.ScriptManager.update", "empty body"),
    (
        "ZombieSpawnRecorder.init",
        "writes a log only when the debug option asks",
    ),
    (
        "popman.animal.AnimalController.update",
        "a server's or a client's",
    ),
    ("popman.PoolCaps.onLoadingFinished", "logs the pools' sizes"),
    ("iso.LightingThread.GameLoadingUpdate", "empty body"),
    ("iso.sprite.SkyBox.draw", "empty body"),
    (
        "core.skinnedmodel.DeadBodyAtlas.renderUI",
        "a debug option's picture",
    ),
    (
        "core.skinnedmodel.model.WorldItemAtlas.renderUI",
        "a debug option's picture",
    ),
    ("modding.ActiveMods.renderUI", "a debug option's list"),
    ("input.JoypadManager.renderUI", "a debug option's picture"),
    (
        "radio.ZomboidRadio.render",
        "its storySoundManager is a final null",
    ),
    (
        "debug.LineDrawer.clear",
        "the debug lines, none is ever drawn",
    ),
    (
        "ui.TextManager.DrawTextFromGameWorld",
        "a list only DrawTextFromGameWorld's own deferred call fills",
    ),
    ("network.GameClient.ingame", "read by the network code only"),
    (
        "flag DebugOptions.character.debug.render.fmodRoomType",
        "debug option, off",
    ),
    ("flag DebugOptions.zombieRenderThump", "debug option, off"),
    ("flag DebugOptions.threadAmbient", "off by default"),
    (
        "org.lwjglx.opengl.Display.addFocusGainedListener",
        "MenuSession::display_focus",
    ),
    (
        "org.lwjglx.opengl.Display.addFocusLostListener",
        "MenuSession::display_focus",
    ),
    // the frame's passes: the window client draws its frame in one, with its own state
    ("core.Core.EndFrame", "one pass"),
    ("core.Core.StartFrameText", "one pass"),
    ("core.Core.EndFrameText", "one pass"),
    (
        "core.Core.EndFrameUI",
        "one pass (its accumulator: start_frame_ui)",
    ),
    ("IndieGL.disableAlphaTest", "each draw names its own state"),
    ("IndieGL.disableDepthTest", "each draw names its own state"),
    ("ui.UIManager.useUiFbo", "start_frame_ui reads the option"),
    (
        "iso.sprite.IsoSprite.globalOffsetX",
        "the scene's camera is made again every frame",
    ),
    (
        "iso.IsoCamera$FrameState.set",
        "the scene's camera is made again every frame",
    ),
    (
        "core.SceneShaderStore.weatherShader",
        "the weather is in the client's shader.wgsl",
    ),
    ("core.Core.RenderOffScreenBuffer", "one pass"),
    (
        "ui.UIManager.resize",
        "menu.rs places the clock and the speed controls every frame",
    ),
    // one local player, whose index and camera the frame already has
    ("characters.IsoPlayer.setInstance", "one player"),
    ("iso.IsoCamera.setCameraCharacter", "one player"),
    ("iso.IsoCamera.SetCharacterToFollow", "one player"),
    (
        "characters.IsoPlayer.setSceneCulled",
        "the client always draws its player",
    ),
    (
        "characters.IsoPlayer.visitAllPlayers",
        "onInGameStateEnter turns the input back on: the port never turned it off",
    ),
    (
        "players[0].dirtyRecalcGridStackTime",
        "the piles' order is made again when a square changes",
    ),
    // done by the window client: crates/zomboid-client
    (
        "iso.IsoChunkMap.update",
        "main.rs: the chunks around the player",
    ),
    (
        "flag iso.IsoWorld.doChunkMapUpdate",
        "main.rs: the chunks around the player",
    ),
    (
        "iso.objects.RainManager.Update",
        "ambience.rs and the scene take the rain of ClimateManager",
    ),
    ("core.opengl.RenderSettings.update", "lighting.rs"),
    (
        "core.opengl.RenderSettings.applyRenderSettings",
        "lighting.rs",
    ),
    (
        "core.opengl.RenderSettings.legacyPostRender",
        "without the weather shader only",
    ),
    ("MapCollisionData.init", "desktop_population.rs"),
    ("MapCollisionData.save", "desktop_population.rs"),
    ("MapCollisionData.save (native)", "desktop_population.rs"),
    ("WorldSoundManager.update", "desktop_combat.rs"),
    (
        "iso.worldgen.WorldGenChunk.generateChunks",
        "the world scene makes the chunks (worldgen/runtime.rs)",
    ),
    // done by the session itself, elsewhere
    (
        "inventory.ItemContainer.addItemsToProcessItems",
        "appliances.rs, on entering the game",
    ),
    ("iso.IsoCell.putInVehicle", "vehicles/host.rs"),
    ("core.physics.WorldSimulation.create", "vehicles/host.rs"),
    (
        "core.physics.Bullet.startLoadingPhysicsMeshes",
        "vehicles/host.rs reads the meshes when it makes the simulation",
    ),
    (
        "core.physics.Bullet.initPhysicsMeshes",
        "vehicles/host.rs, when it makes the simulation",
    ),
    (
        "characters.animals.AnimalPopulationManager.init",
        "animals/host.rs",
    ),
    ("flag ui.FPSGraph.instance", "a debug window, never made"),
    ("MapCollisionData.startGame", "desktop_population.rs"),
    ("MapCollisionData.updateMain", "desktop_population.rs"),
    (
        "popman.ZombiePopulationManager.init",
        "desktop_population.rs",
    ),
    (
        "popman.ZombiePopulationManager.save",
        "desktop_population.rs",
    ),
    (
        "popman.ZombiePopulationManager.updateMain",
        "desktop_population.rs",
    ),
    ("VirtualZombieManager.update", "desktop_zombies.rs"),
    (
        "pathfind.PolygonalMap2.updateMain",
        "desktop_zombie_paths.rs",
    ),
    // act on lists nothing in the port fills yet: their own ports bring them
    (
        "vehicles.VirtualVehicleManager.update",
        "no vehicle leaves the loaded area by itself",
    ),
    (
        "inventory.ItemSoundManager.update",
        "no item is given to it",
    ),
    ("iso.objects.IsoFireManager.Update", "fire.rs"),
    (
        "iso.WorldReuserThread.addReuseChunk",
        "Rust frees the chunk",
    ),
];

/// Whether `member` needs nothing (see [`ANSWERED`]); a static write comes as `a.b=`.
pub(super) fn answered(member: &str) -> bool {
    let member = member.strip_suffix('=').unwrap_or(member);
    ANSWERED.iter().any(|(m, _)| *m == member)
}

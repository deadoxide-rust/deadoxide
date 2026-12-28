//! `--new-game-trace [--cachedir <dir>]`: a headless diagnostic of the whole new-game route. The installed menu Lua
//! is driven as a player would (Solo -> first preset -> Play -> Rosewood -> Unemployed + Slow Reader -> a female
//! character -> Play), the loading screen is clicked through, and the menu's `WorldStart` (save, square, selected
//! character) is handed to the world scene with `--player-trace`, which walks, runs and turns the new player.
//! Not an oracle: it proves the hand-off reaches a controllable player, not parity with the original.
use std::path::Path;

use zomboid_engine::zombie::lua::client_boot::{MenuSession, MenuState};
use zomboid_engine::zombie::lua::world_init_host::WorldStart;

/// Drives the installed menus to a new Rosewood game; returns the hand-off and what the menu's load made.
pub fn run_menu(
    root: &Path,
    cache: &str,
) -> anyhow::Result<(WorldStart, Option<crate::menu::LoadedWorld>)> {
    std::fs::create_dir_all(cache)?;
    let mut session = MenuSession::boot(root, cache, 0, false).map_err(|e| anyhow::anyhow!(e))?;
    session.enable_avatar_previews();
    session.states.states = vec![MenuState::MainScreen];
    session.states.loop_to_state = 0;
    for frame in 0..60 {
        session.mouse(0, 0, [false; 8], frame * 100);
        session.frame(true).map_err(|e| anyhow::anyhow!(e))?;
    }
    let lua = |session: &mut MenuSession, what: &str, code: &str| {
        session
            .run_lua(code)
            .map_err(|e| anyhow::anyhow!("{what}: {e:?}"))
    };
    lua(
        &mut session,
        "spawn screen",
        "local solo = MainScreen.instance.soloScreen
         solo:setVisible(true)
         solo:onItemClick(solo.panels[1], 0, 0)
         solo:clickPlay()
         assert(MapSpawnSelect.instance:isReallyVisible(), 'spawn screen should be visible')",
    )?;
    session.frame(true).map_err(|e| anyhow::anyhow!(e))?;
    session.frame(true).map_err(|e| anyhow::anyhow!(e))?;
    // MapSpawnSelect.recalculateMapSize: the original lays the map panel out only when it has data or
    // image pyramids to display (MapUtils.initDirectoryMapData / addImagePyramid in fillList); Muldraugh's regions
    // show its spawnSelectImagePyramid.zip.
    lua(
        &mut session,
        "spawn map panel",
        "local s = MapSpawnSelect.instance
         assert(s.mapPanel:hasSomethingToDisplay(), 'map panel has no data or pyramid')
         assert(s.mapPanel.width > 0, 'map panel width='..tostring(s.mapPanel.width))
         assert(s.mapPanel.mapAPI:getImagesCount() > 0, 'no image pyramid')",
    )?;
    lua(
        &mut session,
        "Rosewood",
        "local screen = MapSpawnSelect.instance
         screen.textEntry:setText('NewGameTrace')
         for i, row in ipairs(screen.listbox.items) do
             if row.item.region and row.item.region.name == 'Rosewood, KY' then
                 screen.listbox.selected = i
                 screen:onOptionMouseDown(screen.nextButton, 0, 0)
                 return
             end
         end
         error('Rosewood missing from the installed spawn list')",
    )?;
    lua(&mut session, "character", "local main = MainScreen.instance
         main.desc:setCharacterProfession(CharacterProfession.UNEMPLOYED)
         local profession = main.charCreationProfession
         profession:addTrait(CharacterTraitDefinition.getCharacterTraitDefinition(CharacterTrait.SLOW_READER))
         profession:onOptionMouseDown(profession.playButton, 0, 0)
         local screen = main.charCreationMain
         screen.genderCombo.selected = 1
         screen:onGenderSelected(screen.genderCombo)
         screen.forenameEntry:setText('Kate')
         screen.surnameEntry:setText('Trace')")?;
    session.frame(true).map_err(|e| anyhow::anyhow!(e))?;
    lua(
        &mut session,
        "Play",
        "local screen = MainScreen.instance.charCreationMain
         screen:onOptionMouseDown(screen.playButton, 0, 0)",
    )?;
    for _ in 0..4 {
        session.frame(false).map_err(|e| anyhow::anyhow!(e))?;
    }
    anyhow::ensure!(
        !session.loading.game.unexpected_error,
        "loading failed: {:?}",
        session.boot_errors
    );
    for _ in 0..2100 {
        session.frame(false).map_err(|e| anyhow::anyhow!(e))?;
        if session.loading.game.showed_click_to_skip {
            break;
        }
    }
    anyhow::ensure!(
        session.loading.game.showed_click_to_skip,
        "the loading screen never offered a click"
    );
    session.mouse(
        0,
        0,
        [true, false, false, false, false, false, false, false],
        30_000,
    );
    session.frame(false).map_err(|e| anyhow::anyhow!(e))?;
    anyhow::ensure!(
        session.states.current == Some(MenuState::Ingame),
        "not in game: {:?}",
        session.states.current
    );
    let start = session
        .world_start
        .clone()
        .ok_or_else(|| anyhow::anyhow!("no world hand-off"))?;
    let c = start
        .character
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("no selected character"))?;
    println!(
        "NEW GAME save={} square={} {} {} name={} {} female={} profession={} traits={:?} skin={} hair={:?} clothing={}",
        start.save_dir.display(), start.x, start.y, start.z, c.descriptor.forename, c.descriptor.surname,
        c.descriptor.female, c.descriptor.profession, c.traits.iter().map(ToString::to_string).collect::<Vec<_>>(),
        c.skin_texture, c.hair.as_ref().map(|h| &h.model), c.clothing.len(),
    );
    let loaded = session.world_for_scene();
    Ok((start, loaded))
}

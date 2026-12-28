// Regenerate the site's explicitly subjective progress estimate from the
// reviewed 50-domain ledger in docs/GLOBAL_COVERAGE.md. No new game/oracle
// commands run here. Historical reference measurements retain their date.
//   node tools/gen_progress.mjs
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const read = (name) => fs.readFileSync(path.join(repo, name), "utf8");
const reference = JSON.parse(read("reference.lock.json"));
const audit = read("docs/GLOBAL_COVERAGE.md");
const previous = JSON.parse(read("site/progress.json"));
const scores = new Map();
for (const line of audit.split("\n")) {
  const match = /^\|\s*(\d{1,2})\s*\|[^|]+\|\s*([0-4](?:[,.]5)?)\s*\|/.exec(line);
  if (!match) continue;
  const id = +match[1];
  if (scores.has(id)) throw new Error(`duplicate domain ${id}`);
  scores.set(id, +match[2].replace(",", "."));
}
if (scores.size !== 50 || Array.from({ length: 50 }, (_, i) => i + 1).some((n) => !scores.has(n))) {
  throw new Error("the audited 50 functional domains are missing");
}
const domainPoints = [...scores.values()].reduce((a, b) => a + b, 0);
const auditPercent = +(domainPoints / 200 * 100).toFixed(2);
if (!audit.includes(`${String(domainPoints).replace(".", ",")} / 200`) || !audit.includes(`${String(auditPercent).replace(".", ",")}%`)) {
  throw new Error("the domain table does not match the audit heading");
}
const average = (ids) => ids.reduce((sum, id) => sum + scores.get(id), 0) / (4 * ids.length);
const dated = "2026-11-25";
const currentSource = "c9dfcb08b15acce39cbc3bbef27a525f47791945";
const historic = previous.numbers;
const source = "docs/GLOBAL_COVERAGE.md (2026-12-03 audit at c9dfcb0; domain 50 and the ui area reviewed 2026-12-07 at 0f71235; domains 15, 18, 19 and 50 reviewed 2026-12-13 at e73db2b; domains 10, 16, 19, 32 and 50 reviewed 2026-12-20 at d892b3f; domain 16 reviewed 2026-12-22 at 0309ba8; domains 18 and 25 reviewed 2026-12-23 at 8cb031e + 9e41eb2; domains 6, 16, 34, 36, 37 and 45 reviewed 2026-12-24; domains 9, 24, 25, 26, 27, 31, 35, 40 and 46 reviewed 2026-12-25)";
const historical = `Reference measurement from ${dated}; not rechecked in this audit`;
const assertMeasured = (key) => {
  if (!Number.isFinite(historic[key])) throw new Error(`missing historic ${key}`);
  return historic[key];
};

// Retain the panel's original area weights and the original formats/Lua
// indicators, because no comparable rerun was available. The other six
// numbers are *new explicit author estimates*, documented here, not
// derived from old screenshots or method-name citation counts.
// The formats area is measured: docs/formats_measure.json, written by `sh tools/measure_formats.sh` (each of the 16
// format families counts only if all of its oracle cases / real-file tests passed on that run).
const formats = JSON.parse(read("docs/formats_measure.json"));
if (formats.families.length !== 16) throw new Error(`formats: expected 16 families, found ${formats.families.length}`);
const formatsRead = formats.families.filter((f) => f.read);
const formatScore = formatsRead.length / formats.families.length;
const hb = formats.lotheaderBytes, tn = formats.tileNames;
// The ui area is measured: docs/ui_measure.json, written by `sh tools/measure_ui.sh` (each item counts only if all of
// its oracle cases passed on that run; weighted by the lines of original code the item stands for).
const ui = JSON.parse(read("docs/ui_measure.json"));
const uiLines = (items) => items.reduce((s, f) => s + f.codeLines, 0);
const uiProven = ui.items.filter((f) => f.proven);
const uiScore = uiLines(uiProven) / uiLines(ui.items);
// The audio area, by the same rule: docs/audio_measure.json, written by `AREA=audio sh tools/measure_ui.sh`.
const audio = JSON.parse(read("docs/audio_measure.json"));
const audioProven = audio.items.filter((f) => f.proven);
// `zomboid-lua .. run` and the comparison of tests/lua_require_parity.sh, on Windows with game 42.23.
const lua = { date: "2026-12-22", ok: 1396, all: 1398, warnings: 22, goldenWarnings: 22 };
// The score: docs/lua_api_measure.json, written by `node tools/measure_lua_api.mjs` (Java functions media/lua calls).
const luaApi = JSON.parse(read("docs/lua_api_measure.json")).total;
const luaScore = luaApi.all / luaApi.called;
const areas = [
  { id: "formats", name: "Reading the game's files", weight: 15, score: formatScore, measured: true,
    how: `Measured ${formats.date} on ${formats.platform} at ${formats.commit} by \`${formats.command}\` (results differ by platform: the native libraries and path separators are the OS's): the share of the 16 format families whose every check passed (oracle cases comparing the original Java with the port byte for byte, or real-file tests). The checks cover the installed game's files; mods' own files, and code paths those files never exercise, are not measured.`,
    facts: [`Format families read and proven: ${formatsRead.length}/${formats.families.length}` + (formatsRead.length < formats.families.length ? `; not proven: ${formats.families.filter((f) => !f.read).map((f) => f.name).join(", ")}` : ""),
      `Lot headers (${hb.map}): ${hb.read}/${hb.total} bytes read by the port's LotHeader reader, ${hb.filesReadToEnd}/${hb.files} files to the last byte`,
      `Tile names of the ${tn.map} lot headers: ${tn.foundByGame}/${tn.distinct} are sprites the original game can place (IsoSpriteManager.namedMap); the other ${tn.missingInGame} are missing in the original too ("Missing tile definition"); the port's answer is ${tn.portIdenticalToGame ? "identical" : "NOT identical"} for all ${tn.distinct}`,
      `Checks per family: ${formats.families.map((f) => `${f.id} ${f.checks.map((c) => c.check).join("+")}`).join("; ")}`] },
  { id: "lua", name: "The game's Lua scripts run", weight: 20, score: luaScore, measured: true,
    how: `Measured 2026-12-28 by \`node tools/measure_lua_api.mjs\`: of the ${luaApi.called} Java functions the game's own Lua files call (by name), the share the port has written for every class that has a function of that name. Until 2026-12-22 the score was 20% times the share of files that execute, an author weighting. Written does not mean proven: a function may still refuse some arguments, and not every one has an oracle.`,
    facts: [`Java functions called by media/lua: ${luaApi.called}; written for every class: ${luaApi.all}; for some class: ${luaApi.some} (${luaApi.callSitesSome} of the ${luaApi.callSites} call sites)`,
      `Measured ${lua.date} on windows with game 42.23 (zomboid-lua built 2026-12-15): Lua files ${lua.ok}/${lua.all} executed without error under partial bindings`,
      `Warning kinds identical to the real client log on the same run: ${lua.warnings}/${lua.goldenWarnings}`,
      "Original inventory Lua menus and selected timed interactions now run in a constrained live client, but full events, Java APIs, other UI and mod callbacks are missing"] },
  { id: "render", name: "World rendering", weight: 20, score: 0.7,
    how: "Author estimate updated for the original FBO/depth GPU pipeline, animated Human, resident zombie meshes and authentic clothing assets; raised 2026-12-13 for the wall cutaways and the Lighting64.dll visibility, colour, room lights and seen memory drawn by the client, and 2026-12-20 for the character model lights and the roofs seen from outside, and 2026-12-22 for the translucent doors, windows and furniture in front of the player, and 2026-12-25 for the weather particles, the items on the ground and the light of vehicles and flashlights, proven by oracles, and 2026-12-28 for blood, snow, puddles, fire, flies, wind and trees in front of the player, tested but mostly not compared with the original's picture. Old frame comparisons are historical and NOT the formula for this score.",
    facts: ["Live source-asset sprite, animated character and depth/FBO chunk renderer; real eight-outfit zombie GPU fixture (PLAYER_ROADMAP.md)",
      "Wall cutaways and the native lighting (visibility, per-square colour with sky, lamps and room lights, seen memory) match the original byte for byte in the cutaway, cutawaymask, lightingvis, lightingcolor and lightingmemory oracles; the client draws them per vertex with the VisibilityPolygon2 view-cone shadow",
      `${historical}: legacy frame differences ${historic.frameDiff1} and ${historic.frameDiff2} /255; not rerun on the current renderer`,
      "Character model lights (modellights oracle) and roofs seen from the street are drawn; doors, windows and furniture in front of the player are translucent (no fade, no oracle of the picture); trees in front of the player, the edge of the darkness and the shadow under the character still differ from the original", "Rain, fog and falling snow (weatherfx), the place of every item on the ground (itemmodel) and the light of headlights, lightbars and flashlights (lightingtorch) match the original; the picture of the vehicles and of the world map has no oracle", "Temporary lights, water, hair/beard, all clothing states and exact screen parity remain incomplete"] },
  { id: "sim", name: "Gameplay and zombies", weight: 25, score: 0.57,
    how: "Author estimate across gameplay scope (raised 2026-12-20 for the loot of the map's containers in new worlds and 2026-12-23 for the treatment of wounds and crafting by hand, and 2026-12-24 for the zombie population, the running clock, building on the ground and looting corpses, and 2026-12-25 for the needs, body, food and wet clothes that follow the clock, proven by oracles, and for farming, fishing, foraging, traps, bombs and fire compared with the original in its own window, and sleep, appliances and driving, which run in automatic tests, and 2026-12-26 for the falling bodies and hits proven by oracles, and the state of live animals, and 2026-12-28 for death, cutting trees, workbenches, experience, radio and television, map stories, basements, crossings, moving bodies and firearms, tested, only in part compared with the original), informed by the updated 50-domain audit and integrated combat tests; not the percent of Java method names cited. Game-wide mechanics that are missing or never ran still weigh heavily.",
    facts: ["Resident IsoZombie with animation/root motion, tracking, bounded hearing/attacks, hits/death and original outfit selection", "Player controls, inventory, needs, door/window/metal interactions, melee, stomp and six stock detachable-magazine firearms have native bounded live traces",
      "The Java original accepted 22 v249 firearm/magazine frames; this does not prove the full combat RNG or save lifecycle",
      "The containers of a new world are filled as the original does (chunkcontainers, chunkloot and worlditem oracles), without fluid items, radios and freezers", "Crafting by hand in the game's own window (luacraft oracle); the building window lists and checks its recipes (luabuild oracle); a building is placed on the ground and taken apart (seen in the window, no oracle of the built object); broken tools and weapons leave their pieces (luabreak oracle); workbenches, sheet ropes and objects of several squares are missing", "A normal game has the original's zombie population on Windows, run by the game's own PZPopMan64.dll (docs/COMPATIBILITY.md, 2026-12-23); killed zombies become corpses that can be looted and are saved (corpsesave oracle; the looting has tests, no oracle)",
      "The clock runs, and the climate and erosion follow it (gametimeupdate oracle); mood icons, speech, sitting, gestures and exercises work (2026-12-24)",
      "Hunger, thirst, fatigue, panic, stress, colds, nutrition, sweat and wet clothes follow the clock, and eating, drinking and medicine act on the body (playerday, body and luameal oracles)",
      "Run in automatic tests: vehicles (spawning, seats, driving with the game's own PZBullet64.dll), sleeping (playersleep oracle), fridges, stoves, generators; furniture is moved as in the original (luamoveables oracle). Nobody has played them for long in the window",
      "Farming (luafarming oracle), animal traps, fishing and foraging run the game's own Lua and give the original's answers when both draw the same random numbers; bombs and fire too, apart from the moments the fire draws. The picture of the fire is a placeholder",
      "Bodies fall as ragdolls with the game's own PZBullet64.dll, from hits, shots, cars and blasts (ragdoll, zombiefall, bullet, carhit and luablast oracles)",
      "Live animals are written; their making, genes, ages and needs match the original (luaanimals oracle), a cow and a hen standing still were compared in both windows, their behaviour was not",
      "Missing: a second player, sleep intruders, world stories, multiplayer and much more"] },
  { id: "saves", name: "Saves", weight: 5, score: 0.5,
    how: "Author estimate (raised 2026-12-20 for new games written by the client and continued games that save the player, and 2026-12-24 for map_meta.bin and the world dictionary, and 2026-12-25 for the chunks of continued games) updated for native v249 transactional world/player writes and independent Java fixture acceptance for admitted classes. Unsupported/opaque records are preserved, not fully interpreted.",
    facts: ["Selected native world chunks, doors, barricades, keys, bags, eyewear and player equipment persist transactionally with restart/Java acceptance checks",
      "Six weapon and five magazine families have v249 original-Java frame roundtrip fixtures",
      "New-game save writers ported piecewise and compared byte for byte (newgamesave: map_ver, WorldDictionary, players.db row, ObjectIDManager, map_meta, map_t, the player blob components and clothing); the client writes them, and the new game can be continued", "A continued game saves position, character state, the inventory, the time, the map's visited squares, and each building's alarm, key and visit (mapmetasave oracle). The chunks that changed are written too (building, looting, dropped items, doors), and the original reads them (continuedsave and chunkresave oracles); a chunk the port cannot rewrite whole keeps its file. Saves whose player is of version 249 (42.21) are not written",
      "WorldDictionary.bin is brought up to the loaded scripts as the original does (dictionarysaved oracle); one save made by the port was continued by the original and came back",
      "Not complete: animals (map_animals.bin) and metagrid (kept, not written), reanimated.bin (kept, not read), vehicles.db (the three 42.23 vehicles at hand are written back byte for byte; the original has not read one written by the port), some item and clothing classes, arbitrary player state and complete saved-game compatibility"] },
  { id: "ui", name: "Menus, interface, settings", weight: 5, score: uiScore, measured: true,
    how: `Measured ${ui.date} on ${ui.platform} at ${ui.commit} by \`${ui.command}\`: the original game's interface is a fixed list of ${ui.items.length} items (its screens, panels, settings files and the UI plumbing under them), each with the oracle cases that prove it (the original Java vs the port, byte for byte) and the original code it stands for (Lua files and decompiled Java classes or methods). The score is the share of that code's lines in the items whose every oracle case passed on that run; an item without an oracle case counts as not done. A proven item is identical in the scenarios its cases run, not in every branch of its code.`,
    facts: [`Items proven: ${uiProven.length}/${ui.items.length}; original code covered: ${uiLines(uiProven)}/${uiLines(ui.items)} lines`,
      `Proven: ${uiProven.map((f) => f.name).join("; ")}`,
      `Not proven (no oracle yet, or a failing case): ${ui.items.filter((f) => !f.proven).map((f) => f.name).join("; ")}`] },
  { id: "audio", name: "Audio", weight: 5, score: uiLines(audioProven) / uiLines(audio.items), measured: true,
    how: `Measured ${audio.date} on ${audio.platform} at ${audio.commit} by \`${audio.command}\` (until 2026-12-23: an author estimate of 12%): the original's own sound classes are a fixed list of ${audio.items.length} items, each with the oracle cases that prove it (the original Java vs the port, byte for byte, FMOD itself replaced by a recorder) and the lines of its decompiled Java. The score is the share of those lines in the items whose every case passed on that run; an item written without a case counts as not done. It does not say how the game sounds: nobody compared the two by ear, and the calls that start a sound inside other classes (eating, equipping, generators...) are not in the list.`,
    facts: [`Items proven: ${audioProven.length}/${audio.items.length}; original code covered: ${uiLines(audioProven)}/${uiLines(audio.items)} lines`,
      `Proven: ${audioProven.map((f) => f.name).join("; ")}`,
      `Written, not proven by an oracle (${uiLines(audio.items.filter((f) => f.written && !f.proven))} lines): ${audio.items.filter((f) => f.written && !f.proven).map((f) => f.name).join("; ")}`,
      `Not written (${uiLines(audio.items.filter((f) => !f.written))} lines): ${audio.items.filter((f) => !f.written).map((f) => f.name).join("; ")}`] },
  { id: "net", name: "Multiplayer and networking", weight: 5, score: 0,
    how: "No integrated, equivalent multiplayer client/server session; isolated network data does not count as gameplay.",
    facts: ["Network data and code fragments exist, but no native multiplayer runtime has been validated"] },
];

for (const area of areas) {
  if (!(area.score >= 0 && area.score <= 1)) throw new Error(`invalid score for ${area.id}`);
  area.measured = area.measured === true;
  area.percent = +(area.score * 100).toFixed(1);
  if (!area.measured) area.facts.unshift(`Basis: ${source}; ${area.id === "lua" ? "measured inputs, author weighting" : "author estimate"}`);
}
const weight = areas.reduce((s, a) => s + a.weight, 0);
if (weight !== 100) throw new Error(`area weights must total 100, found ${weight}`);
const overall = +(areas.reduce((s, a) => s + a.score * a.weight, 0) / weight * 100).toFixed(1);

// The class ledger is a historical citation inventory, not a live count of
// equivalent methods. Treat registered goldens as coverage evidence, not as
// a claim that every recorded case ran again on this commit.
const ledger = read("docs/CLASS_LEDGER.md").match(/Total: (\d+) of (\d+) classes touched, (\d+) of (\d+) method names cited/);
if (!ledger) throw new Error("missing class ledger summary");
const oracleCases = fs.readdirSync(path.join(repo, "tests", "golden", "engine"))
  .filter((f) => f.endsWith(".sha256") && !f.includes("-all"))
  .map((f) => f.slice(0, -7)).sort();
const engine = {
  classesTouched: +ledger[1], classes: +ledger[2], methodsCited: +ledger[3], methods: +ledger[4],
  methodPercent: +(100 * ledger[3] / ledger[4]).toFixed(2),
  oracleCases, source: "docs/CLASS_LEDGER.md (historical citation ledger, not method parity)",
};
const out = {
  generated: "2026-12-28",
  game: `Project Zomboid ${reference.game_version_reported_in_ui.split(" ")[0]} (Steam build ${reference.steam_buildid})`,
  overall,
  note: "Area values and weighted total are subjective author estimates, not measured full-game parity. Source tests and legacy measurement dates are documented independently.",
  methodology: { authorEstimate: true, auditSource: source, auditedCommit: currentSource, auditDomains: 50, auditedPoints: domainPoints, possiblePoints: 200, auditPercent,
    historicalMeasurementsDate: dated, weightsPreservedFromPreviousPanel: true },
  engine, areas,
  numbers: { ...historic, luaMeasured: lua, formatsMeasured: { date: formats.date, commit: formats.commit, familiesRead: formatsRead.length, families: formats.families.length, lotheaderBytesRead: hb.read, lotheaderBytesTotal: hb.total, tileNamesDistinct: tn.distinct, tileNamesFoundByGame: tn.foundByGame, tileNamesPortIdentical: tn.portIdenticalToGame }, testsPassed: null, testsPassedHistorical: historic.testsPassed, historicalDate: dated,
    currentSelectedEngineTestsPassed: 245, currentSelectedClientTestsPassed: 51,
    currentTestEvidence: "Latest recorded run at c9dfcb0: selected ordinary engine/client suites (245 + 51) and opt-in original-asset/native/Java fixtures; not re-run during this audit" },
};
fs.writeFileSync(path.join(repo, "site/progress.json"), JSON.stringify(out, null, 2) + "\n");
console.log(JSON.stringify({ overall, functionalAudit: auditPercent, areas: areas.map((a) => [a.id, a.percent]) }, null, 2));

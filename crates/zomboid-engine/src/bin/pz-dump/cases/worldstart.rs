//! pz-dump worldstart: the singletons IsoWorld.init starts, in a client session that continued a save (pairs with
//! WorldStartProbe.java).

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;
use std::path::Path;

use zomboid_engine::java::{double_to_string as d, float_to_string as f};
use zomboid_engine::org::uncommons::maths::random::cellular_automaton_rng::CellularAutomatonRng;
use zomboid_engine::se::krka::kahlua::vm::object::Object;
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::game_time::GameTime;
use zomboid_engine::zombie::iso::objects::object_render_effects::{
    EffectParent, EffectsEnv, RenderEffectType,
};
use zomboid_engine::zombie::iso::sprite::iso_sprite_manager::{IsoSpriteManager, SpriteRef};
use zomboid_engine::zombie::iso::weather::climate_manager::{
    ClimateManager, FLOAT_FOG_INTENSITY, FLOAT_MAX,
};
use zomboid_engine::zombie::lua::client_boot::MenuSession;
use zomboid_engine::zombie::lua::exposed_game_time::with_climate;

use super::luaitems::session;
use crate::common::{climate_colours, climate_forecasts};

fn windows(
    out: &mut String,
    name: &str,
    map: &HashMap<SpriteRef, SpriteRef>,
    sprites: &IsoSpriteManager,
) {
    let of = |r: &SpriteRef| sprites.sprite(*r).name.clone().unwrap_or_default();
    let lines: BTreeSet<String> = map
        .iter()
        .map(|(k, v)| format!("{}>{}", of(k), of(v)))
        .collect();
    let all: Vec<String> = lines.into_iter().collect();
    let _ = writeln!(out, "{name} {} [{}]", all.len(), all.join(", "));
}

fn climate<R>(s: &MenuSession, g: impl FnOnce(&mut ClimateManager) -> R) -> Result<R, String> {
    with_climate(&s.lm.statics, g)
}

fn snow(s: &mut MenuSession, out: &mut String) -> Result<(), String> {
    for enabled in [true, false] {
        for winter in [false, true] {
            for frac in [0.0f32, 0.2, 0.37, 0.999, 0.1] {
                let options = s.lm.statics.state.sandbox_options.borrow().clone();
                let options = options.ok_or("no sandbox options")?;
                let value = Object::Boolean(enabled);
                if !options
                    .0
                    .borrow_mut()
                    .set_by_name("EnableSnowOnGround", &value)
                {
                    return Err("no option EnableSnowOnGround".into());
                }
                climate(s, |c| {
                    c.can_do_winter_sprites = winter;
                    c.snow_frac_now = frac;
                })?;
                s.world_init_call("iso.weather.ClimateManager.postCellLoadSetSnow")?;
                let target = s
                    .world_load
                    .grid
                    .borrow()
                    .cell
                    .as_ref()
                    .map_or(-1, |c| c.snow_frac_target);
                let queen =
                    s.lm.statics
                        .state
                        .erosion
                        .borrow()
                        .as_ref()
                        .is_some_and(|e| e.ice_queen_is_snow());
                let tables = s.world_load.chunk_tables.borrow();
                let Some(Ok(t)) = tables.as_ref() else {
                    return Err("no tables".into());
                };
                let n = t
                    .sprites
                    .named_map
                    .values()
                    .filter(|r| t.sprites.sprite(**r).snow_sprite.is_some())
                    .count();
                let _ = writeln!(
                    out,
                    "SNOW {enabled} {winter} {} target={target} queen={queen} sprites={n}",
                    f(frac)
                );
            }
        }
    }
    Ok(())
}

fn at(o: &[f64; 8]) -> String {
    o.map(d).join(",")
}

fn effects(s: &mut MenuSession, out: &mut String) -> Result<(), String> {
    s.world_init_call("iso.objects.ObjectRenderEffects.init")?;
    let fx = &mut s.world_load.start.object_render_effects;
    let time = GameTime {
        multiplier: 1.0,
        fps_multiplier: 1.25,
        ..GameTime::default()
    };
    let _ = writeln!(out, "MULTIPLIER {}", f(time.get_multiplier()));
    let mut rand = RandAbstract::new(CellularAutomatonRng::new([0, 0, 0, 5]));
    let mut tree = EffectParent {
        wind: fx.get_next_wind_effect(2, true),
        tree_size: Some(5),
        current: None,
    };
    for t in 0..5 {
        let _ = writeln!(
            out,
            "NEXT {t} {}",
            fx.get_next_wind_effect(t, false).is_some()
        );
    }
    for frame in 0..600usize {
        let env = EffectsEnv {
            multiplier: time.get_multiplier(),
            wind_tick_final: f64::from([0.03f32, 0.3, 0.6, 0.95][frame / 150]),
            wind_angle_intensity: if frame / 100 % 2 == 0 { -0.5 } else { 0.5 },
            do_wind_sprite_effects: !(450..=500).contains(&frame),
            do_door_sprite_effects: frame < 200,
        };
        if frame % 110 == 10 {
            let e = fx.get_new(None, RenderEffectType::HitDoor, false, &env, &mut rand);
            let _ = writeln!(out, "DOOR {frame} {}", e.is_some());
        }
        if frame % 130 == 20 || frame == 40 {
            let t = RenderEffectType::VegetationRustle;
            tree.current = fx.get_new(Some(tree), t, true, &env, &mut rand);
        }
        if frame % 170 == 60 {
            let t = RenderEffectType::HitTreeShudder;
            tree.current = fx.get_new(Some(tree), t, true, &env, &mut rand);
        }
        if frame % 90 == 80 {
            fx.get_new(
                None,
                RenderEffectType::VegetationRustle,
                false,
                &env,
                &mut rand,
            );
        }
        let ended = fx.update_static(&env, &mut rand);
        if tree.current.is_some_and(|c| ended.contains(&c)) {
            tree.current = None;
        }
        if frame % 5 != 0 {
            continue;
        }
        let _ = writeln!(
            out,
            "F {frame} rand={} tree={}",
            rand.id(),
            tree.current.is_some()
        );
        for id in 0..3 {
            let of = |tree| {
                use zomboid_engine::zombie::iso::objects::object_render_effects::WindEffect;
                at(&fx.wind_offsets(WindEffect {
                    tree,
                    id,
                    index: frame % 15,
                }))
            };
            let _ = writeln!(out, " W {} | {}", of(false), of(true));
        }
        for (_, o) in fx.dynamic() {
            let _ = writeln!(out, " D {}", at(&o));
        }
    }
    Ok(())
}

fn worldstart(root: &Path, scratch: &str, save: &Path) -> Result<String, String> {
    let mut s = session(root, scratch, save)?;
    let mut out = String::from("== state\n");
    {
        let tables = s.world_load.chunk_tables.borrow();
        let Some(Ok(t)) = tables.as_ref() else {
            return Err("no tables".into());
        };
        let m = &t.tile_definitions;
        windows(
            &mut out,
            "GLASS",
            &m.glass_removed_window_sprite_map,
            &t.sprites,
        );
        windows(&mut out, "OPEN", &m.open_window_sprite_map, &t.sprites);
        windows(
            &mut out,
            "SMASHED",
            &m.smashed_window_sprite_map,
            &t.sprites,
        );
    }
    climate(&s, |c| {
        let [oa, ob, oc, od] = c.offsets().map(d);
        let _ = writeln!(out, "OFFSETS {oa} {ob} {oc} {od}");
        climate_colours(&mut out, c)?;
        climate_forecasts(&mut out, c);
        for i in 0..FLOAT_MAX {
            let v = c.get_climate_float(i);
            let _ = writeln!(
                out,
                "FLOAT {i} {} {}",
                f(v.get_final_value()),
                f(v.get_internal_value())
            );
        }
        let _ = writeln!(
            out,
            "STATE {} {} {} {} {} {}",
            f(c.snow_frac_now),
            f(c.snow_strength),
            c.can_do_winter_sprites,
            f(c.wind_power),
            f(c.air_mass),
            c.winter_is_coming
        );
        Ok::<_, String>(())
    })??;
    snow(&mut s, &mut out)?;
    let fog = climate(&s, |c| {
        c.get_climate_float(FLOAT_FOG_INTENSITY).get_final_value()
    })?;
    for v in [fog, 0.35, 1.5, -0.25] {
        climate(&s, |c| {
            c.climate_floats[FLOAT_FOG_INTENSITY].final_value = v
        })?;
        s.world_init_call("iso.weather.fog.ImprovedFog.init")?;
        let i = &s.world_load.start.improved_fog;
        let _ = writeln!(
            out,
            "FOG {} {} {} {}",
            f(v),
            f(i.fog_intensity.value()),
            f(i.fog_intensity.get_target()),
            f(i.base_alpha)
        );
    }
    s.world_init_call("iso.weather.fx.WeatherFxMask.init")?;
    {
        let m = &s.world_load.start.weather_fx_mask;
        let tables = s.world_load.chunk_tables.borrow();
        let Some(Ok(t)) = tables.as_ref() else {
            return Err("no tables".into());
        };
        for (name, r) in [
            ("floorSprite", m.floor_sprite),
            ("wallNSprite", m.wall_n_sprite),
            ("wallWSprite", m.wall_w_sprite),
            ("wallNWSprite", m.wall_nw_sprite),
            ("wallSESprite", m.wall_se_sprite),
        ] {
            let name_of = r.and_then(|r| t.sprites.sprite(r).name.clone());
            let _ = writeln!(out, "MASK {name} {}", name_of.unwrap_or("null".into()));
        }
        for p in &m.player_masks {
            let _ = writeln!(
                out,
                "PLAYER {} {} {}",
                p.mask_enabled, p.has_mask_to_draw, p.is_first_square
            );
        }
    }
    effects(&mut s, &mut out)?;
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    match a {
        [_, case, root, scratch, save] if case == "worldstart" => {
            Some(worldstart(Path::new(root), scratch, Path::new(save)))
        }
        _ => None,
    }
}

//! zombie.entity.GameEntityFactory.createEntity for an item script: the components of a new item, each as its `save`
//! writes it.
use crate::java::{self, JavaRandom, Random};
use crate::java_nio::{write_string, BitHeaderWrite, ByteBufferWriter, HeaderSize};
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::lua::fluid_container::LoadedFluid;
use crate::zombie::scripting::item::{FluidScript, Item};

/// instanceComponents (each component script, then the Script component). `empty` is createItemInternal's
/// `getFluidContainer().Empty()`, which draws nothing.
pub(super) fn create(
    script: &Item,
    empty: bool,
    rand: &mut RandAbstract<Random>,
) -> Result<Vec<(i16, Vec<u8>)>, String> {
    let mut out = Vec::new();
    if script.fluid_blocks > 1 {
        return Err("not ported: two FluidContainer blocks".to_string());
    }
    for name in &script.components {
        out.push(match name.as_str() {
            "FluidContainer" => {
                let f = script
                    .fluid
                    .as_ref()
                    .ok_or("missing FluidContainer script")?;
                let mut c = fluid_container(f, rand)?;
                if empty {
                    c.fluids.clear();
                    c.colors.clear();
                }
                (2, c.save()?)
            }
            "Durability" => (21, durability(script)?),
            // ContextMenuConfig.save writes nothing of its own
            "ContextMenuConfig" => (23, Vec::new()),
            other => {
                return Err(format!(
                    "not ported: component {other} ({})",
                    script.full_name()
                ))
            }
        });
    }
    if script.attribute_params().next().is_some() {
        out.push((1, attributes(script)?));
    }
    // EntityScriptInfo.save: originalIsItem, has originalScript, its name
    let mut w = ByteBufferWriter::new();
    w.put(1);
    w.put(1);
    write_string(&mut w, Some(&script.full_name()));
    out.push((9, w.bytes().to_vec()));
    Ok(out)
}

/// zombie.entity.components.combat.Durability.readFromScript and save
fn durability(script: &Item) -> Result<Vec<u8>, String> {
    let (points, material) = script
        .durability
        .as_ref()
        .ok_or("missing Durability script")?;
    let mut w = ByteBufferWriter::new();
    let mut header = BitHeaderWrite::alloc_write(HeaderSize::Short, &mut w);
    if *points != 1.0 {
        header.add_flags(1 | 2);
        w.put_float(*points);
        w.put_float(*points);
    }
    if let Some(m) = material.as_deref().filter(|m| *m != "Default") {
        header.add_flags(4);
        write_string(&mut w, Some(m));
    }
    header.write(&mut w)?;
    Ok(w.bytes().to_vec())
}

/// zombie.entity.components.attributes.AttributeContainer: the script's template (AttributesScript, a HashMap of the
/// named attributes, HeadCondition putting a TimesHeadRepaired of 0 in after itself) and its save.
fn attributes(script: &Item) -> Result<Vec<u8>, String> {
    let mut names: Vec<&str> = Vec::new();
    let mut values: Vec<&str> = Vec::new();
    let mut put = |name: &'static str, value| match names.iter().position(|n| *n == name) {
        Some(i) => values[i] = value,
        None => {
            names.push(name);
            values.push(value);
        }
    };
    for (key, value) in script.attribute_params() {
        match key {
            "sharpness" => put("Sharpness", value),
            "headcondition" => {
                put("HeadCondition", value);
                put("TimesHeadRepaired", "0");
            }
            "headconditionmax" => put("HeadConditionMax", value),
            "quality" => put("Quality", value),
            "timesheadrepaired" => put("TimesHeadRepaired", value),
            _ => return Err(format!("not ported: attribute {key}")),
        }
    }
    let mut w = ByteBufferWriter::new();
    let order = java::hash_map_order(&names);
    let id = |name: &str| match name {
        "Sharpness" => 0i8,
        "HeadCondition" => 1,
        "HeadConditionMax" => 2,
        "Quality" => 3,
        _ => 4,
    };
    // byte ids: a long of bits would only be the shorter one from seven attributes on, and there are five
    w.put(8);
    w.put_short(order.len() as i16);
    for i in order {
        let id = id(names[i]);
        w.put(id);
        let value = java::trim(values[i]);
        if id == 0 {
            // an unreadable value is the type's initial one
            let v = java::parse_float(value).map_or(1.0, |v| v.clamp(0.0, 1.0));
            w.put_float(v);
        } else {
            let (initial, max) = [(10, 1000), (10, 1000), (50, 100), (0, 1000)][id as usize - 1];
            w.put_int(java::parse_int(value).map_or(initial, |v| v.clamp(0, max)));
        }
    }
    Ok(w.bytes().to_vec())
}

/// zombie.entity.components.fluids.FluidContainer.readFromScript. No item of the game has a whitelist or a blacklist,
/// and none starts with two fluids at once.
pub(crate) fn fluid_container<R: JavaRandom>(
    f: &FluidScript,
    rand: &mut RandAbstract<R>,
) -> Result<LoadedFluid, String> {
    let mut c = LoadedFluid {
        container_name: (f.container_name.clone()).unwrap_or_else(|| "FluidContainer".to_string()),
        can_player_empty: f.can_empty,
        fluids: Vec::new(),
        colors: Vec::new(),
        capacity: f.capacity,
        whitelist: None,
        blacklist: None,
        input_locked: f.input_locked,
        hidden_amount: f.hidden_amount,
        rain_catcher: f.rain_catcher,
    };
    // FluidContainerScript.getInitialAmount draws at each call
    let initial_amount = |rand: &mut RandAbstract<R>| {
        if !f.initial_amount_set {
            f.capacity
        } else if f.initial_amount_min == f.initial_amount_max {
            f.initial_amount_min
        } else {
            rand.next_float(f.initial_amount_min, f.initial_amount_max)
        }
    };
    if f.initial_fluids > 1 && !f.initial_fluids_is_random {
        return Err("not ported: an item with two fluids at once".to_string());
    }
    if f.initial_fluids > 0 && initial_amount(rand) > 0.0 {
        let amount = initial_amount(rand);
        let i = if f.initial_fluids == 1 {
            0
        } else {
            rand.next(f.initial_fluids as i32) as usize
        };
        // addInitialFluid, addFluid
        let add = java::math_max_f32(0.0, amount * f.initial_percentages[i]);
        if add > 0.0 {
            c.fluids.push((
                f.initial_types[i].clone(),
                java::math_min_f32(add, f.capacity),
            ));
            c.colors.push(f.initial_colors[i]);
        }
    }
    Ok(c)
}

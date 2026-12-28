//! zombie.characters.animals.AnimalGenomeDefinitions: the Lua's `AnimalGenomeDefinitions` as the engine reads it.
use super::animal_definitions::{boolean, float, table};
use crate::java::{self, JavaHashMap};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::object::{Object, TableRef};

/// zombie.characters.animals.AnimalGenomeDefinitions
#[derive(Clone, Debug)]
pub struct AnimalGenomeDefinitions {
    pub name: String,
    pub current_value: f32,
    pub ratios: Option<JavaHashMap<f32>>,
    pub min_value: f32,
    pub max_value: f32,
    pub forced_values: bool,
}

/// Its statics: `fullGenomeDef` and `geneticDisorder` (null until definitions are there)
#[derive(Clone, Debug, Default)]
pub struct Genome {
    pub full_genome_def: JavaHashMap<AnimalGenomeDefinitions>,
    pub genetic_disorder: Option<Vec<String>>,
}

/// zombie.characters.animals.AnimalGenomeDefinitions.loadGenomeDefinition: `definitions` is the global of that name.
pub fn load_genome_definition(definitions: Option<&TableRef>) -> Result<Genome, String> {
    let mut genome = Genome::default();
    let Some(definitions) = definitions else {
        return Ok(genome);
    };
    let sub = |key: &str| {
        KahluaTableImpl::rawget_table(definitions, key)
            .map_err(|e| format!("{e:?}"))?
            .ok_or(format!(
                "java.lang.NullPointerException: AnimalGenomeDefinitions.{key}"
            ))
    };
    for (name, gene) in KahluaTableImpl::iterate_snapshot(&sub("genes")?) {
        let name = java::to_lower_case(&name.java_to_string());
        let mut def = AnimalGenomeDefinitions {
            name: name.clone(),
            current_value: 0.0,
            ratios: None,
            min_value: 0.2,
            max_value: 0.6,
            forced_values: false,
        };
        for (key, value) in KahluaTableImpl::iterate_snapshot(table(&gene)?) {
            let key = key.java_to_string();
            let is = |k: &str| java::equals_ignore_case(k, &key);
            let value_str = value.java_to_string();
            let value_str = java::trim(&value_str);
            if is("minValue") {
                def.min_value = float(value_str)?;
            }
            if is("maxValue") {
                def.max_value = float(value_str)?;
            }
            if is("forcedValues") {
                def.forced_values = boolean(value_str);
            }
            if is("ratio") {
                def.ratios = Some(load_ratio(&value)?);
            }
        }
        genome.full_genome_def.put(name, def);
    }
    let mut disorders: Vec<String> = Vec::new();
    for (name, _) in KahluaTableImpl::iterate_snapshot(&sub("geneticDisorder")?) {
        let name = java::to_lower_case(&name.java_to_string());
        if !disorders.contains(&name) {
            disorders.push(name);
        }
    }
    genome.genetic_disorder = Some(disorders);
    Ok(genome)
}

/// zombie.characters.animals.AnimalGenomeDefinitions.loadRatio
fn load_ratio(def: &Object) -> Result<JavaHashMap<f32>, String> {
    let mut ratios = JavaHashMap::default();
    for (name, value) in KahluaTableImpl::iterate_snapshot(table(def)?) {
        let value = value.java_to_string();
        ratios.put(
            java::to_lower_case(&name.java_to_string()),
            float(java::trim(&value))?,
        );
    }
    Ok(ratios)
}

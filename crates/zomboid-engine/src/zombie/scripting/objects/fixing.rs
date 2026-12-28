//! zombie.scripting.objects.Fixing: what repairs an item (`fixing` scripts), and the numbers of
//! zombie.inventory.FixingManager that need no item of the session.
use super::base_script_object::{BaseScriptObject, ScriptObject};
use crate::java;
use crate::zombie::core::translator::Translator;

/// zombie.scripting.objects.Fixing.FixerSkill
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FixerSkill {
    pub skill_name: String,
    pub skill_lvl: i32,
}

/// zombie.scripting.objects.Fixing.Fixer; no skills is the original's null
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fixer {
    pub fixer_name: String,
    pub skills: Option<Vec<FixerSkill>>,
    pub number_of_use: i32,
}

/// zombie.scripting.objects.Fixing
#[derive(Clone, Debug, PartialEq)]
pub struct Fixing {
    pub base: BaseScriptObject,
    pub name: String,
    pub require: Option<Vec<String>>,
    pub fixers: Vec<Fixer>,
    pub global_item: Option<Fixer>,
    pub condition_modifier: f32,
}

fn parse_int(s: &str) -> Result<i32, String> {
    s.parse::<i32>().map_err(|_| {
        format!(
            "java.lang.NumberFormatException: {}",
            java::number_format_message(s)
        )
    })
}

/// `name` or `name=uses`: the name as it is written, not trimmed
fn named(value: &str, skills: Option<Vec<FixerSkill>>) -> Result<Fixer, String> {
    let split = java::split_char(value, '=');
    let number_of_use = match split.get(1) {
        Some(n) => parse_int(n)?,
        None if value.contains('=') => return Err("ArrayIndexOutOfBoundsException".into()),
        None => 1,
    };
    Ok(Fixer {
        fixer_name: split.first().copied().unwrap_or_default().to_string(),
        skills,
        number_of_use,
    })
}

impl Fixing {
    /// zombie.scripting.objects.Fixing()
    pub fn new(module: Option<&str>) -> Self {
        Fixing {
            base: BaseScriptObject::new(module),
            name: String::new(),
            require: None,
            fixers: Vec::new(),
            global_item: None,
            condition_modifier: 1.0,
        }
    }

    /// zombie.scripting.objects.Fixing.Load(String, String[])
    fn load_values(&mut self, name: &str, values: &[&str]) -> Result<(), String> {
        self.name = name.to_string();
        for v in values {
            if java::trim(v).is_empty() {
                continue;
            }
            let Some((key, value)) = v.split_once('=') else {
                continue;
            };
            let (key, value) = (java::trim(key), java::trim(value));
            match key {
                "Require" => {
                    let list = java::split_char(value, ';');
                    let list = list.iter().map(|v| java::trim(v).to_string());
                    self.require.get_or_insert_with(Vec::new).extend(list);
                }
                "Fixer" => {
                    if !value.contains(';') {
                        self.fixers.push(named(value, None)?);
                        continue;
                    }
                    let list = java::split_char(value, ';');
                    let mut skills = Vec::new();
                    for skill in list.iter().skip(1) {
                        let ss = java::split_char(java::trim(skill), '=');
                        let level = ss.get(1).ok_or("ArrayIndexOutOfBoundsException")?;
                        skills.push(FixerSkill {
                            skill_name: java::trim(ss[0]).to_string(),
                            skill_lvl: parse_int(java::trim(level))?,
                        });
                    }
                    let first = list.first().copied().unwrap_or_default();
                    self.fixers.push(named(java::trim(first), Some(skills))?);
                }
                "GlobalItem" => self.global_item = Some(named(value, None)?),
                "ConditionModifier" => {
                    self.condition_modifier = java::parse_float(value).ok_or_else(|| {
                        format!(
                            "java.lang.NumberFormatException: {}",
                            java::number_format_message(value)
                        )
                    })?;
                }
                _ => {}
            }
        }
        Ok(())
    }
}

impl ScriptObject for Fixing {
    fn base(&self) -> &BaseScriptObject {
        &self.base
    }
    fn base_mut(&mut self) -> &mut BaseScriptObject {
        &mut self.base
    }
    /// zombie.scripting.objects.Fixing.Load(String, String): `body.split("[{}]")[1].split(",")`
    fn load(&mut self, name: &str, body: &str, _: &Translator) -> Result<(), String> {
        let block = body
            .split(['{', '}'])
            .nth(1)
            .ok_or("ArrayIndexOutOfBoundsException")?;
        self.load_values(name, &java::split_char(block, ','))
    }
}

/// zombie.inventory.FixingManager.getChanceOfFail: in percent. `perk_level` is the character's level in a skill named
/// by the script.
pub fn chance_of_fail(
    have_been_repaired: i32,
    fixer: &Fixer,
    perk_level: impl Fn(&str) -> i32,
) -> f64 {
    let mut result = 3.0f64;
    for skill in fixer.skills.iter().flatten() {
        let level = perk_level(&skill.skill_name);
        if level < skill.skill_lvl {
            result += f64::from((skill.skill_lvl - level) * 30);
        } else {
            result -= f64::from((level - skill.skill_lvl) * 5);
        }
    }
    result += f64::from((have_been_repaired + 1) * 2);
    result.clamp(0.0, 100.0)
}

/// zombie.inventory.FixingManager.getCondRepaired: the part of the missing condition that comes back, in percent.
/// `index` is the fixer's place among the fixing's.
pub fn cond_repaired(
    have_been_repaired: i32,
    fixing: &Fixing,
    fixer: &Fixer,
    index: Option<usize>,
    perk_level: impl Fn(&str) -> i32,
) -> f64 {
    let base = match index {
        Some(0) => 50.0f64,
        Some(1) => 20.0,
        _ => 10.0,
    };
    let mut result = base * (1.0 / f64::from(have_been_repaired + 1));
    for skill in fixer.skills.iter().flatten() {
        let level = perk_level(&skill.skill_name);
        if level > skill.skill_lvl {
            result += f64::from(((level - skill.skill_lvl) * 5).min(25));
        } else {
            result -= f64::from((skill.skill_lvl - level) * 15);
        }
    }
    result *= f64::from(fixing.condition_modifier);
    result = 0.0f64.max(result);
    100.0f64.min(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn axe() -> Fixing {
        let mut f = Fixing::new(Some("Base"));
        let body = "Require = Base.Axe; Base.Axe_Old, Fixer = Woodglue=2; Woodwork=2, Fixer = DuctTape=2, \
                    Fixer = Glue, GlobalItem = Base.Screws=3, ConditionModifier = 0.5,";
        f.load_values("Fix Axe", &java::split_char(body, ','))
            .expect("loads");
        f
    }

    #[test]
    fn a_fixing_script() {
        let f = axe();
        assert_eq!(
            f.require.as_deref(),
            Some(&["Base.Axe".to_string(), "Base.Axe_Old".to_string()][..])
        );
        assert_eq!(f.fixers.len(), 3);
        assert_eq!(f.fixers[0].fixer_name, "Woodglue");
        assert_eq!(f.fixers[0].number_of_use, 2);
        assert_eq!(
            f.fixers[0].skills.as_deref(),
            Some(
                &[FixerSkill {
                    skill_name: "Woodwork".into(),
                    skill_lvl: 2
                }][..]
            )
        );
        assert_eq!(f.fixers[1].skills, None);
        assert_eq!(f.fixers[2].number_of_use, 1);
        assert_eq!(f.global_item.as_ref().map(|g| g.number_of_use), Some(3));
    }

    /// The numbers the menu shows, by hand from the original's formulas
    #[test]
    fn chances() {
        let f = axe();
        let level = |v: i32| move |_: &str| v;
        // 3 + (2 - 0) * 30 + (0 + 1) * 2
        assert_eq!(chance_of_fail(0, &f.fixers[0], level(0)), 65.0);
        // 3 - (4 - 2) * 5 + 2 is below 0
        assert_eq!(chance_of_fail(0, &f.fixers[0], level(4)), 0.0);
        // (50 / 2 + 2 * 5) * 0.5
        let v = cond_repaired(1, &f, &f.fixers[0], Some(0), level(4));
        assert_eq!(v, 17.5);
        // 50 - 30, halved
        let v = cond_repaired(0, &f, &f.fixers[0], Some(0), level(0));
        assert_eq!(v, 10.0);
    }
}

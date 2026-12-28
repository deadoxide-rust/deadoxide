//! `zombie.text.templating`: texts with `${key}` fields, each filled by the key's replacer (a random survivor name, or
//! one of the words `media/lua/server/TemplateReplacers.lua` registered). NOT PORTED: the builders `CreateBlanc` and
//! `CreateCopy` give, and the providers Java code makes (`ReplaceProvider`, `ReplaceProviderCharacter`).
use crate::java::{self, Random};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::object::{cast_string, rstr, Object, TableRef, R};

/// What the replacers of `TemplateText.Initialize` ask of zombie.characters.SurvivorFactory.
pub trait SurvivorNames {
    /// zombie.characters.SurvivorFactory.getRandomSurname
    fn get_random_surname(&mut self) -> Result<String, String>;
    /// zombie.characters.SurvivorFactory.getRandomForename
    fn get_random_forename(&mut self, female: bool) -> Result<String, String>;
}

/// zombie.text.templating.IReplace: the implementations the game makes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Replace {
    /// The "lastname" replacer of `TemplateText.Initialize`
    LastName,
    /// "firstname": a woman's name when `RandNext(100) > 50`, else a man's
    FirstName,
    /// "maleName"
    MaleName,
    /// "femaleName"
    FemaleName,
    /// zombie.text.templating.ReplaceList
    List(Vec<Option<String>>),
    /// zombie.text.templating.ReplaceSingle
    Single(String),
}

impl Replace {
    /// zombie.text.templating.IReplace.getString (`None`: null)
    fn get_string(
        &self,
        random: &mut Random,
        names: &mut dyn SurvivorNames,
    ) -> Result<Option<String>, String> {
        Ok(match self {
            Replace::LastName => Some(names.get_random_surname()?),
            Replace::FirstName => {
                let female = random.next_int_bound(100) > 50;
                Some(names.get_random_forename(female)?)
            }
            Replace::MaleName => Some(names.get_random_forename(false)?),
            Replace::FemaleName => Some(names.get_random_forename(true)?),
            Replace::List(l) if l.is_empty() => Some("!ERROR_EMPTY_LIST!".into()),
            Replace::List(l) => l[random.next_int_bound(l.len() as i32) as usize].clone(),
            Replace::Single(s) => Some(s.clone()),
        })
    }
}

/// `(String) table.rawget(i)` for 1..=len: the loop of RegisterKey and fromLuaTable.
fn strings(table: &TableRef) -> R<Vec<Option<String>>> {
    let mut list = Vec::new();
    let mut i = 1;
    while i < KahluaTableImpl::len(table)? + 1 {
        list.push(cast_string(&KahluaTableImpl::rawget_int(table, i)?)?.map(|s| rstr(&s)));
        i += 1;
    }
    Ok(list)
}

/// The keys of a TemplateTextBuilder or a ReplaceProvider (HashMaps: their order is not observable).
type Keys = Vec<(String, Replace)>;

fn get<'a>(keys: &'a Keys, key: &str) -> Option<&'a Replace> {
    keys.iter().find(|(k, _)| k == key).map(|(_, r)| r)
}

/// `HashMap.put`: whether the key was there.
fn put(keys: &mut Keys, key: String, replace: Replace) -> bool {
    match keys.iter_mut().find(|(k, _)| *k == key) {
        Some(e) => {
            e.1 = replace;
            true
        }
        None => {
            keys.push((key, replace));
            false
        }
    }
}

/// zombie.text.templating.ReplaceProviderLua.fromLuaTable: each string key with a string, or with a table of strings.
/// Also the log lines. (The pools only reuse objects.)
fn from_lua_table(table: &TableRef, log: &mut Vec<String>) -> R<Keys> {
    let mut keys = Keys::new();
    for (key, value) in KahluaTableImpl::iterate_snapshot(table) {
        let Object::String(key) = &key else { continue };
        let key = rstr(key);
        let replace = match &value {
            Object::String(s) => Replace::Single(rstr(s)),
            Object::Table(t) => {
                let list = strings(t)?;
                if list.is_empty() {
                    log.push(format!(
                        "ReplaceProvider -> key '{key}' contains no entries, ignoring."
                    ));
                    continue;
                }
                Replace::List(list)
            }
            _ => continue,
        };
        // ReplaceProvider.addReplacer
        if put(&mut keys, java::to_lower_case(&key), replace) {
            log.push(format!(
                "ReplaceProvider -> Warning: key '{key}' replaces an existing key."
            ));
        }
    }
    Ok(keys)
}

/// The first match of `\$\{([^}]+)\}` at or after `from`: its start, its end, and its group 1.
fn find(s: &str, mut from: usize) -> Option<(usize, usize, &str)> {
    loop {
        let start = from + s[from..].find("${")?;
        let body = start + 2;
        let end = body + s[body..].find('}')?;
        if end > body {
            return Some((start, end + 1, &s[body..end]));
        }
        from = start + 1;
    }
}

/// java.util.regex.Matcher.appendReplacement's reading of a replacement text: `\x` is `x`, `$0` and `$1` the match and
/// its group (the pattern has one group).
fn expand(replacement: &str, whole: &str, group: &str) -> Result<String, String> {
    let bad = |m: &str| Err(format!("java.lang.IllegalArgumentException: {m}"));
    let mut out = String::new();
    let mut chars = replacement.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some(c) => out.push(c),
                None => return bad("character to be escaped is missing"),
            },
            '$' => match chars.next() {
                Some('0') => out.push_str(whole),
                Some('1') => out.push_str(group),
                Some(c @ '2'..='9') => {
                    return Err(format!("java.lang.IndexOutOfBoundsException: No group {c}"))
                }
                None => return bad("Illegal group reference: group index is missing"),
                Some(_) => return bad("Illegal group reference"),
            },
            c => out.push(c),
        }
    }
    Ok(out)
}

/// zombie.text.templating.TemplateText's statics: the shared TemplateTextBuilder and `m_random`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateText {
    keys: Keys,
    random: Random,
}

impl Default for TemplateText {
    fn default() -> Self {
        TemplateText {
            keys: Keys::new(),
            random: Random::new(4397238),
        }
    }
}

impl TemplateText {
    /// zombie.text.templating.TemplateText.Initialize up to its event `OnTemplateTextInit`. Returns the log lines.
    pub fn initialize(&mut self) -> Vec<String> {
        [
            ("lastname", Replace::LastName),
            ("firstname", Replace::FirstName),
            ("maleName", Replace::MaleName),
            ("femaleName", Replace::FemaleName),
        ]
        .into_iter()
        .filter_map(|(key, r)| self.local_register_key(key, r))
        .collect()
    }

    /// zombie.text.templating.TemplateText.Reset (`m_random` goes on)
    pub fn reset(&mut self) {
        self.keys.clear();
    }

    /// zombie.text.templating.TemplateTextBuilder.localRegisterKey. Returns its warning.
    fn local_register_key(&mut self, key: &str, replace: Replace) -> Option<String> {
        let id = java::trim(&java::to_lower_case(key)).to_string();
        put(&mut self.keys, id, replace).then(|| {
            format!("TemplateTextBuilder -> Warning: key '{key}' replaces an existing key.")
        })
    }

    /// zombie.text.templating.TemplateTextBuilder.RegisterKey(String, KahluaTableImpl). Returns the log line. `Err` is
    /// the exception the original logs (and goes on).
    pub fn register_key(&mut self, key: &str, table: &TableRef) -> R<Option<String>> {
        let list = strings(table)?;
        Ok(if list.is_empty() {
            Some(format!(
                "TemplateTextBuilder -> key '{key}' contains no entries, ignoring."
            ))
        } else {
            self.local_register_key(key, Replace::List(list))
        })
    }

    /// zombie.text.templating.TemplateText.Build(String), or Build(String, KahluaTableImpl) with the texts `table` adds
    /// or overrides. For the table form the original logs an `Err` and gives the input back.
    pub fn build(
        &mut self,
        input: &str,
        table: Option<&TableRef>,
        names: &mut dyn SurvivorNames,
        log: &mut Vec<String>,
    ) -> Result<String, String> {
        let provider = match table {
            Some(t) => Some(from_lua_table(t, log).map_err(|e| format!("{e:?}"))?),
            None => None,
        };
        self.format(input, provider.as_ref(), names)
    }

    /// zombie.text.templating.TemplateTextBuilder.format: for each field of the text, in order, the first field left in
    /// the result is replaced by the found key's text (the provider's, else the builder's, else `missing_<key>`).
    fn format(
        &mut self,
        format: &str,
        provider: Option<&Keys>,
        names: &mut dyn SurvivorNames,
    ) -> Result<String, String> {
        let mut result = format.to_string();
        let mut from = 0;
        while let Some((_, end, group)) = find(format, from) {
            from = end;
            let lower = java::to_lower_case(group);
            let found = java::trim(&lower);
            let replace = provider
                .and_then(|p| get(p, found))
                .or_else(|| get(&self.keys, found));
            let replacement = match replace {
                Some(r) => r.get_string(&mut self.random, names)?,
                None => None,
            }
            .unwrap_or_else(|| format!("missing_{found}"));
            // String.replaceFirst
            if let Some((s, e, g)) = find(&result, 0) {
                let text = expand(&replacement, &result[s..e], g)?;
                result.replace_range(s..e, &text);
            }
        }
        Ok(result)
    }
}

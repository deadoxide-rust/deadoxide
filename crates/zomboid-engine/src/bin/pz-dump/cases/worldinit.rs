//! `pz-dump worldinit <root> <cases>`: zombie.iso.IsoWorld.init through the port over tests/worldinit_cases.txt, with
//! the host answering and logging as `WorldInitProbe` does for the original.
use std::collections::{HashMap, HashSet};
use std::path::Path;

use zomboid_engine::zombie::iso::world_init::{IsoWorldInit, WorldInitHost};

#[derive(Clone)]
enum Answer {
    Bool(bool),
    Int(i32),
    Str(String),
}

#[derive(Default)]
struct Host {
    out: String,
    answers: HashMap<String, Answer>,
    objects: HashSet<String>,
    files: HashMap<String, Vec<u8>>,
    fail: String,
    clock: i64,
}

fn base(label: &str) -> &str {
    label.split('(').next().unwrap_or(label)
}

impl Host {
    fn log(&mut self, s: &str) {
        self.out.push_str(s);
        self.out.push('\n');
    }
    fn answer(&self, label: &str) -> Option<Answer> {
        self.answers
            .get(label)
            .or_else(|| self.answers.get(base(label)))
            .cloned()
    }
    fn fail_if(&self, label: &str) -> Result<(), String> {
        if self.fail == label || self.fail == base(label) {
            return Err(format!("java.lang.RuntimeException: {}", self.fail));
        }
        Ok(())
    }
    fn returned(&mut self, label: &str, shown: &str) -> Result<(), String> {
        self.log(&format!("{label} -> {shown}"));
        self.fail_if(label)
    }
}

impl WorldInitHost for Host {
    fn call(&mut self, label: &str) -> Result<(), String> {
        self.log(label);
        if label.starts_with("new ") {
            return Ok(());
        }
        let eq = label.find('=');
        let paren = label.find('(');
        if let (Some(eq), None) = (eq, paren) {
            let (name, value) = (&label[..eq], &label[eq + 1..]);
            let v = match value {
                "true" => Some(Answer::Bool(true)),
                "false" => Some(Answer::Bool(false)),
                "_" | "null" => None,
                v => Some(
                    v.parse()
                        .map(Answer::Int)
                        .unwrap_or_else(|_| Answer::Str(v.to_string())),
                ),
            };
            if let Some(v) = v {
                self.answers.insert(name.to_string(), v);
            }
            return Ok(());
        }
        self.fail_if(label)
    }
    fn flag(&mut self, label: &str) -> Result<bool, String> {
        let v = matches!(self.answer(label), Some(Answer::Bool(true)));
        self.returned(label, if v { "true" } else { "false" })?;
        Ok(v)
    }
    fn int(&mut self, label: &str) -> Result<i32, String> {
        let v = match self.answer(label) {
            Some(Answer::Int(i)) => i,
            _ => 0,
        };
        self.returned(label, &v.to_string())?;
        Ok(v)
    }
    fn float(&mut self, label: &str) -> Result<f32, String> {
        let v = match self.answer(label) {
            Some(Answer::Int(i)) => i as f32,
            _ => 0.0,
        };
        self.returned(label, &zomboid_engine::java::float_to_string(v))?;
        Ok(v)
    }
    fn string(&mut self, label: &str) -> Result<Option<String>, String> {
        let v = match self.answer(label) {
            Some(Answer::Str(s)) => s,
            Some(Answer::Int(i)) => i.to_string(),
            _ => String::new(),
        };
        self.returned(label, &v)?;
        Ok(Some(v))
    }
    fn object(&mut self, label: &str) -> Result<bool, String> {
        let v = self.objects.contains(label) || self.objects.contains(base(label));
        self.returned(label, if v { "_" } else { "null" })?;
        Ok(v)
    }
    fn list(&mut self, label: &str) -> Result<(), String> {
        self.returned(label, "_")
    }
    fn ordinal(&mut self, label: &str, names: &[&str]) -> Result<usize, String> {
        let i = match self.answer(label) {
            Some(Answer::Int(i)) => i as usize,
            _ => 0,
        };
        self.returned(label, names[i])?;
        Ok(i)
    }
    fn present(&mut self, _label: &str) -> bool {
        false
    }
    fn file_in_current_save(&mut self, name: &str) -> Result<Option<Vec<u8>>, String> {
        let label = format!("ZomboidFileSystem.getFileInCurrentSave({name})");
        self.returned(&label, &format!("<dir>/{name}"))?;
        Ok(self.files.get(name).cloned())
    }
    fn file_exists(&mut self, path: &str) -> bool {
        Path::new(path).exists()
    }
    fn current_time_millis(&mut self) -> i64 {
        self.clock
    }
    fn sleep(&mut self, millis: i64) {
        self.log(&format!("sleep {millis}"));
        self.clock += millis;
    }
}

fn hex(s: &str) -> Vec<u8> {
    (0..s.len() / 2)
        .filter_map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok())
        .collect()
}

pub fn worldinit(cases: &Path) -> Result<String, String> {
    let text = std::fs::read_to_string(cases).map_err(|e| format!("{}: {e}", cases.display()))?;
    let mut h = Host::default();
    let mut world = IsoWorldInit::default();
    for line in text.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (cmd, arg) = line.split_once(' ').unwrap_or((line, ""));
        let n: Vec<&str> = arg.split(' ').collect();
        h.log(&format!("> {line}"));
        match cmd {
            "reset" => {
                let out = std::mem::take(&mut h.out);
                h = Host {
                    out,
                    clock: 1000,
                    ..Host::default()
                };
                h.answers.insert(
                    "ZomboidFileSystem.getCurrentSaveDir".into(),
                    Answer::Str("<save>".into()),
                );
                world = IsoWorldInit::default();
            }
            "flag" => {
                h.answers
                    .insert(n[0].into(), Answer::Bool(n.get(1) == Some(&"true")));
            }
            "int" => {
                let v = n
                    .get(1)
                    .and_then(|v| v.parse().ok())
                    .ok_or_else(|| line.to_string())?;
                h.answers.insert(n[0].into(), Answer::Int(v));
            }
            "string" => {
                let v = arg.get(n[0].len() + 1..).unwrap_or("");
                h.answers.insert(n[0].into(), Answer::Str(v.to_string()));
            }
            "object" => {
                h.objects.insert(arg.to_string());
            }
            "fail" => h.fail = arg.to_string(),
            "file" => {
                h.files
                    .insert(n[0].into(), n.get(1).map(|s| hex(s)).unwrap_or_default());
            }
            "player0" => world.players[0] = true,
            "init" => {
                if let Err(e) = world.init(&mut h) {
                    if e.starts_with("not ported") {
                        return Err(e);
                    }
                    h.log(&format!("threw {e}"));
                }
                let w = &world;
                let line = format!(
                    "= {} {} {} {} {} {} {} {}",
                    w.randomized_building_list.len(),
                    w.randomized_vehicle_story_list.len(),
                    w.randomized_zone_list.len(),
                    w.hydro_power_on,
                    if w.current_cell { "cell" } else { "nocell" },
                    w.saved_world_version,
                    w.world_x,
                    w.world_y
                );
                h.log(&line);
            }
            _ => return Err(format!("unknown command: {line}")),
        }
    }
    Ok(h.out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("worldinit") if a.len() == 4 => worldinit(Path::new(&a[3])),
        _ => return None,
    })
}

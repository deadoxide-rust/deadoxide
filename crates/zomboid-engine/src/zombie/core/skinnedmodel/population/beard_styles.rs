//! zombie.core.skinnedmodel.population.BeardStyles and BeardStyle: `media/hairStyles/beardStyles.xml`, the beards a
//! male HumanVisual picks from.
use std::path::Path;

use crate::java::equals_ignore_case;
use crate::zombie::modding::loaded_mods;
use crate::zombie::util::pz_xml_util::{jaxb_parse_boolean, jaxb_parse_int, parse_xml, XmlElement};

/// zombie.core.skinnedmodel.population.BeardStyle, with its field initialisers (`name` "", `texture`
/// "F_Hair_White").
#[derive(Clone, Debug, PartialEq)]
pub struct BeardStyle {
    pub name: String,
    pub model: Option<String>,
    pub texture: Option<String>,
    pub level: i32,
    pub trim_choices: Vec<String>,
    pub grow_reference: bool,
}

impl Default for BeardStyle {
    fn default() -> Self {
        BeardStyle {
            name: String::new(),
            model: None,
            texture: Some("F_Hair_White".to_string()),
            level: 0,
            trim_choices: Vec::new(),
            grow_reference: false,
        }
    }
}

impl BeardStyle {
    /// JAXB's unmarshalling of a `style` element.
    fn from_xml(e: &XmlElement) -> Self {
        let mut s = BeardStyle::default();
        for c in e.elements() {
            match c.name.as_str() {
                "name" => s.name = c.text(),
                "model" => s.model = Some(c.text()),
                "texture" => s.texture = Some(c.text()),
                "level" => s.level = jaxb_parse_int(&c.text()).unwrap_or(s.level),
                "trimChoices" => s.trim_choices.push(c.text()),
                "growReference" => {
                    s.grow_reference = jaxb_parse_boolean(&c.text()).unwrap_or(s.grow_reference)
                }
                _ => {}
            }
        }
        s
    }
}

/// zombie.core.skinnedmodel.population.BeardStyles
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BeardStyles {
    pub styles: Vec<BeardStyle>,
}

impl BeardStyles {
    /// JAXB's unmarshalling of the root `beardStyles`.
    pub fn from_xml(root: &XmlElement) -> Result<Self, String> {
        if root.name != "beardStyles" {
            return Err(format!(
                "javax.xml.bind.UnmarshalException: unexpected element {}",
                root.name
            ));
        }
        Ok(BeardStyles {
            styles: root
                .elements()
                .filter(|e| e.name == "style")
                .map(BeardStyle::from_xml)
                .collect(),
        })
    }

    /// zombie.core.skinnedmodel.population.BeardStyles.init for the game alone: `Parse` of
    /// `media/hairStyles/beardStyles.xml`, then `styles.add(0, new BeardStyle())` (the unnamed "no beard"). The mods'
    /// styles are not ported (no mod is loaded).
    pub fn init(game_root: &Path) -> Option<Self> {
        const FILE: &str = "media/hairStyles/beardStyles.xml";
        let mut b = BeardStyles::parse(&game_root.join(FILE))?;
        b.styles.insert(0, BeardStyle::default());
        // the loaded mods' styles: one of a name already there takes its place
        let mods = loaded_mods::of(game_root);
        for of_mod in mods.each_version_or_common(FILE, |_, path| BeardStyles::parse(path)) {
            for style in of_mod.styles {
                let same = |s: &BeardStyle| equals_ignore_case(&s.name, &style.name);
                match b.styles.iter().position(same) {
                    Some(i) => b.styles[i] = style,
                    None => b.styles.push(style),
                }
            }
        }
        Some(b)
    }

    /// zombie.core.skinnedmodel.population.BeardStyles.Parse
    fn parse(path: &Path) -> Option<Self> {
        if !path.is_file() {
            return None;
        }
        parse_xml(path)
            .and_then(|root| BeardStyles::from_xml(&root))
            .ok()
    }

    /// zombie.core.skinnedmodel.population.BeardStyles.FindStyle (`equalsIgnoreCase(null)` is false).
    pub fn find_style(&self, name: Option<&str>) -> Option<&BeardStyle> {
        let name = name?;
        self.styles
            .iter()
            .find(|s| equals_ignore_case(&s.name, name))
    }
}

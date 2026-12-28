//! zombie.core.skinnedmodel.population.HairStyles and HairStyle: `media/hairStyles/hairStyles.xml`, the male and
//! female haircuts a HumanVisual picks from.
use std::path::Path;

use crate::java::equals_ignore_case;
use crate::zombie::modding::loaded_mods;
use crate::zombie::util::pz_xml_util::{jaxb_parse_boolean, jaxb_parse_int, parse_xml, XmlElement};

/// zombie.core.skinnedmodel.population.HairStyle.Alternate (`category` and `style` attributes, null when absent).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Alternate {
    pub category: Option<String>,
    pub style: Option<String>,
}

/// zombie.core.skinnedmodel.population.HairStyle, with its field initialisers (`name` "", `texture`
/// "F_Hair_White").
#[derive(Clone, Debug, PartialEq)]
pub struct HairStyle {
    pub name: String,
    pub model: Option<String>,
    pub texture: Option<String>,
    pub alternate: Vec<Alternate>,
    pub level: i32,
    pub trim_choices: Vec<String>,
    pub grow_reference: bool,
    pub attached_hair: bool,
    pub no_choose: bool,
}

impl Default for HairStyle {
    fn default() -> Self {
        HairStyle {
            name: String::new(),
            model: None,
            texture: Some("F_Hair_White".to_string()),
            alternate: Vec::new(),
            level: 0,
            trim_choices: Vec::new(),
            grow_reference: false,
            attached_hair: false,
            no_choose: false,
        }
    }
}

/// An XML attribute as JAXB fills a String field: null when absent.
fn attr(e: &XmlElement, name: &str) -> Option<String> {
    e.attributes
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.clone())
}

impl HairStyle {
    /// JAXB's unmarshalling of a `male`/`female` element; unknown elements are ignored, a primitive that does not
    /// convert keeps its value.
    fn from_xml(e: &XmlElement) -> Self {
        let mut s = HairStyle::default();
        for c in e.elements() {
            match c.name.as_str() {
                "name" => s.name = c.text(),
                "model" => s.model = Some(c.text()),
                "texture" => s.texture = Some(c.text()),
                "alternate" => s.alternate.push(Alternate {
                    category: attr(c, "category"),
                    style: attr(c, "style"),
                }),
                "level" => s.level = jaxb_parse_int(&c.text()).unwrap_or(s.level),
                "trimChoices" => s.trim_choices.push(c.text()),
                "growReference" => {
                    s.grow_reference = jaxb_parse_boolean(&c.text()).unwrap_or(s.grow_reference)
                }
                "attachedHair" => {
                    s.attached_hair = jaxb_parse_boolean(&c.text()).unwrap_or(s.attached_hair)
                }
                "noChoose" => s.no_choose = jaxb_parse_boolean(&c.text()).unwrap_or(s.no_choose),
                _ => {}
            }
        }
        s
    }
}

/// zombie.core.skinnedmodel.population.HairStyles
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HairStyles {
    pub male_styles: Vec<HairStyle>,
    pub female_styles: Vec<HairStyle>,
}

impl HairStyles {
    /// JAXB's unmarshalling of the root `hairStyles`; another root element is the original's UnmarshalException.
    pub fn from_xml(root: &XmlElement) -> Result<Self, String> {
        if root.name != "hairStyles" {
            return Err(format!(
                "javax.xml.bind.UnmarshalException: unexpected element {}",
                root.name
            ));
        }
        let mut h = HairStyles::default();
        for e in root.elements() {
            match e.name.as_str() {
                "male" => h.male_styles.push(HairStyle::from_xml(e)),
                "female" => h.female_styles.push(HairStyle::from_xml(e)),
                _ => {}
            }
        }
        Ok(h)
    }

    /// zombie.core.skinnedmodel.population.HairStyles.init for the game alone: `Parse` of
    /// `media/hairStyles/hairStyles.xml` (`None` where the original's instance stays null: a missing file or one that
    /// does not parse). The mods' styles are not ported (the startup loads no mod: `getModIDs` is empty).
    pub fn init(game_root: &Path) -> Option<Self> {
        const FILE: &str = "media/hairStyles/hairStyles.xml";
        let mut all = HairStyles::parse(&game_root.join(FILE))?;
        // the loaded mods' styles: one of a name already there takes its place
        let mods = loaded_mods::of(game_root);
        for of_mod in mods.each_version_or_common(FILE, |_, path| HairStyles::parse(path)) {
            for (styles, new) in [
                (&mut all.female_styles, of_mod.female_styles),
                (&mut all.male_styles, of_mod.male_styles),
            ] {
                for style in new {
                    match find_index(styles, Some(&style.name)) {
                        Some(i) => styles[i] = style,
                        None => styles.push(style),
                    }
                }
            }
        }
        Some(all)
    }

    /// zombie.core.skinnedmodel.population.HairStyles.Parse
    fn parse(path: &Path) -> Option<Self> {
        if !path.is_file() {
            return None;
        }
        parse_xml(path)
            .and_then(|root| HairStyles::from_xml(&root))
            .ok()
    }

    /// zombie.core.skinnedmodel.population.HairStyles.getAlternateForHat and HairStyle.getAlternate.
    pub fn alternate_for_hat(
        &self,
        female: bool,
        name: Option<&str>,
        category: &str,
    ) -> Option<&HairStyle> {
        if category.eq_ignore_ascii_case("nohair") || category.eq_ignore_ascii_case("nohairnobeard")
        {
            return None;
        }
        let styles = if female {
            &self.female_styles
        } else {
            &self.male_styles
        };
        let style = find_style(styles, name)?;
        let alternate = style.alternate.iter().find(|a| {
            a.category
                .as_deref()
                .is_some_and(|c| equals_ignore_case(category, c))
        });
        match alternate {
            Some(a) => find_style(styles, a.style.as_deref()),
            None => Some(style),
        }
    }

    /// zombie.core.skinnedmodel.population.HairStyles.FindMaleStyle
    pub fn find_male_style(&self, name: Option<&str>) -> Option<&HairStyle> {
        find_style(&self.male_styles, name)
    }

    /// zombie.core.skinnedmodel.population.HairStyles.FindFemaleStyle
    pub fn find_female_style(&self, name: Option<&str>) -> Option<&HairStyle> {
        find_style(&self.female_styles, name)
    }
}

/// zombie.core.skinnedmodel.population.HairStyles.FindStyle: the first style whose name equals `name` ignoring case
/// (`equalsIgnoreCase(null)` is false), or for "" the first named "bald".
fn find_style<'a>(list: &'a [HairStyle], name: Option<&str>) -> Option<&'a HairStyle> {
    find_index(list, name).map(|i| &list[i])
}

fn find_index(list: &[HairStyle], name: Option<&str>) -> Option<usize> {
    list.iter().position(|style| {
        name.is_some_and(|n| equals_ignore_case(&style.name, n))
            || name == Some("") && equals_ignore_case(&style.name, "bald")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zombie::util::pz_xml_util::parse_xml_str;

    #[test]
    fn jaxb_fields_and_find() {
        let x = parse_xml_str(
            "<hairStyles><male><name>Bald</name><model></model><level>0</level></male>\
             <female><name>Long</name><alternate category=\"Hat\" style=\"Bob\"/><noChoose>true</noChoose></female>\
             </hairStyles>",
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let h = HairStyles::from_xml(&x).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(h.male_styles[0].model.as_deref(), Some(""));
        assert_eq!(h.male_styles[0].texture.as_deref(), Some("F_Hair_White"));
        assert!(h.female_styles[0].no_choose);
        assert_eq!(
            h.female_styles[0].alternate[0].style.as_deref(),
            Some("Bob")
        );
        assert_eq!(
            h.find_male_style(Some("")).map(|s| s.name.as_str()),
            Some("Bald")
        );
        assert_eq!(
            h.find_female_style(Some("LONG")).map(|s| s.name.as_str()),
            Some("Long")
        );
        assert!(h.find_male_style(None).is_none());
    }
}

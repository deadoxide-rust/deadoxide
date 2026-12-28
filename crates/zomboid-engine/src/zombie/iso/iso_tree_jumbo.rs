//! zombie.iso.IsoTreeJumbo: the sprites a giant tree (JUMBOXL, JUMBOXXL) is made of besides its whole one.
use std::collections::HashMap;
use std::sync::LazyLock;

/// zombie.iso.IsoTreeJumbo.TreeDescription
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeDescription {
    pub main: String,
    pub treetop: String,
    pub trunk: String,
    pub stump: String,
    pub burned: String,
    pub burned_frozen: String,
}

/// zombie.iso.IsoTreeJumbo.GenericTree: name, keepLeaves
const TREES: [(&str, bool); 11] = [
    ("e_redmaple", false),
    ("e_easternredbud", false),
    ("e_dogwood", false),
    ("e_cockspurhawthorn", false),
    ("e_carolinasilverbell", false),
    ("e_americanlinden", false),
    ("e_canadianhemlock", true),
    ("e_americanholly", true),
    ("e_yellowwood", false),
    ("e_virginiapine", true),
    ("e_riverbirch", false),
];

/// zombie.iso.IsoTreeJumbo.Jumbos, by the name of the whole tree's sprite
pub static JUMBOS: LazyLock<HashMap<String, TreeDescription>> = LazyLock::new(|| {
    let mut jumbos = HashMap::new();
    for (itree, (base_name, keep_leaves)) in TREES.into_iter().enumerate() {
        let ntrees = if keep_leaves { 2 } else { 6 };
        let section = itree / 8;
        let column = itree % 8;
        for ty in ["JUMBOXL", "JUMBOXXL"] {
            let adv_name = format!("{base_name}{ty}_1_");
            let adv_trunks_name = format!("e_stumps_{ty}_");
            for i in 0..ntrees {
                let snowny = usize::from(i == 1);
                let trunk = match i {
                    0 => 0,
                    1 => 1,
                    _ => 2,
                };
                jumbos.insert(
                    format!("{adv_name}{i}"),
                    TreeDescription {
                        main: format!("{adv_name}{i}"),
                        treetop: format!("{adv_name}{}", i + 6),
                        trunk: format!("{adv_name}{}", trunk + 12),
                        stump: format!(
                            "{adv_trunks_name}{}",
                            column + 8 + snowny * 32 + section * 64
                        ),
                        burned: format!("{adv_name}15"),
                        burned_frozen: format!("{adv_name}16"),
                    },
                );
            }
        }
    }
    jumbos
});

#[cfg(test)]
mod tests {
    use super::*;

    /// Read off the Java by hand: the first tree of the second section, with snow.
    #[test]
    fn a_snowy_yellowwood_has_its_own_trunk_and_stump() {
        assert_eq!(JUMBOS.len(), 2 * (8 * 6 + 3 * 2));
        let d = &JUMBOS["e_yellowwoodJUMBOXXL_1_1"];
        assert_eq!(d.treetop, "e_yellowwoodJUMBOXXL_1_7");
        assert_eq!(d.trunk, "e_yellowwoodJUMBOXXL_1_13");
        assert_eq!(d.stump, "e_stumps_JUMBOXXL_104");
        assert!(!JUMBOS.contains_key("e_virginiapineJUMBOXL_1_2"));
    }
}

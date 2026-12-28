//! zombie.entity.components.crafting.recipe.CraftRecipeManager / CraftRecipeData:
//! B42 craftRecipe evaluation, input matching, and output resolution against live item containers.
use crate::zombie::entity::components::crafting::item_apply_mode::ItemApplyMode;
use crate::zombie::entity::components::crafting::recipe::output_mapper::OutputMapper;
use crate::zombie::entity::components::resources::resource_type::ResourceType;
use crate::zombie::scripting::entity::components::crafting::craft_recipe::{CraftRecipe, IoScript};
use crate::zombie::scripting::entity::components::crafting::input_script::InputScript;
use crate::zombie::scripting::entity::components::crafting::output_script::MapperRef;

/// Lightweight view of an item in a reachable container for B42 recipe matching.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CraftItemRef {
    pub container_idx: usize,
    pub item_idx: usize,
    pub full_type: String,
    /// Lowercased item tags (e.g. `"base:ripclothingcotton"`, `"ripclothingcotton"`).
    pub tags: Vec<String>,
    /// Lowercased display/item category (e.g. `"clothing"`, `"literature"`).
    pub category: String,
}

/// Concrete assignment of available items to a recipe's `InputScript`s.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CraftPlan {
    /// `(io_line_index, selected_item_indices_into_items_slice)` for every matched `InputScript`.
    pub matched_inputs: Vec<(usize, Vec<usize>)>,
    /// Indices into the `items` slice that are consumed (`ItemApplyMode::Normal` or `Destroy`).
    pub consumed_items: Vec<usize>,
    /// Indices into the `items` slice that are kept (`ItemApplyMode::Keep` / tool).
    pub kept_items: Vec<usize>,
    /// Resolved output items `(full_type, count)`.
    pub outputs: Vec<(String, usize)>,
}

fn normalize_tag(raw: &str) -> String {
    raw.trim().to_ascii_lowercase()
}

fn tag_matches(item_tags: &[String], want: &str) -> bool {
    let want_lc = normalize_tag(want);
    let want_short = want_lc.rsplit(':').next().unwrap_or(want_lc.as_str());
    item_tags.iter().any(|t| {
        let t_lc = t.to_ascii_lowercase();
        let t_short = t_lc.rsplit(':').next().unwrap_or(t_lc.as_str());
        t_lc == want_lc || t_short == want_short
    })
}

fn full_type_matches(item_full_type: &str, candidate: &str) -> bool {
    if item_full_type.eq_ignore_ascii_case(candidate) {
        return true;
    }
    if !candidate.contains('.') {
        let short = item_full_type.rsplit('.').next().unwrap_or(item_full_type);
        return short.eq_ignore_ascii_case(candidate);
    }
    false
}

/// Returns `true` when `item` satisfies `input` (`InputScript` with `ResourceType::Item`).
pub fn input_matches_item(input: &InputScript, item: &CraftItemRef) -> bool {
    if input.r#type != ResourceType::Item {
        return false;
    }
    if input.accepts_any_item {
        return true;
    }
    if !input.loaded_items.is_empty()
        && input
            .loaded_items
            .iter()
            .any(|cand| full_type_matches(&item.full_type, cand))
    {
        return true;
    }
    if !input.item_tags.is_empty()
        && input.item_tags.iter().flatten().any(|rl| {
            let full = rl.to_string();
            tag_matches(&item.tags, &full)
        })
    {
        return true;
    }
    if !input.categories.is_empty()
        && input
            .categories
            .iter()
            .any(|c| item.category.eq_ignore_ascii_case(c))
    {
        return true;
    }
    false
}

fn resolve_mapper_item(
    mapper: &OutputMapper,
    matched_inputs: &[(usize, Vec<usize>)],
    items: &[CraftItemRef],
) -> Option<String> {
    // Collect the full types of inputs registered with this OutputMapper (or all matched inputs).
    let mut used_types: Vec<&str> = Vec::new();
    for (io_idx, picked) in matched_inputs {
        if mapper.input_scripts.is_empty() || mapper.input_scripts.contains(io_idx) {
            for &idx in picked {
                if let Some(it) = items.get(idx) {
                    used_types.push(it.full_type.as_str());
                }
            }
        }
    }
    // Check pattern entrees first (matching OutputMapper.getOutputItem).
    for entree in &mapper.entrees {
        let pat = if !entree.pattern.is_empty() {
            &entree.pattern
        } else {
            &entree.pattern_full_types
        };
        if !pat.is_empty()
            && pat
                .iter()
                .all(|p| used_types.iter().any(|u| full_type_matches(u, p)))
        {
            if let Some(res) = &entree.result {
                return Some(res.clone());
            }
            if !entree.full_type.is_empty() {
                return Some(entree.full_type.clone());
            }
        }
    }
    if let Some(def) = &mapper.default_output_entree {
        if let Some(res) = &def.result {
            return Some(res.clone());
        }
        if !def.full_type.is_empty() {
            return Some(def.full_type.clone());
        }
    }
    mapper.result_items.first().cloned()
}

/// zombie.entity.components.crafting.recipe.CraftRecipeManager.isValidRecipeForCharacter (item subset):
/// Checks whether `recipe` can be performed with `items` and `known_recipes`, returning a concrete `CraftPlan`.
pub fn can_perform_recipe(
    recipe: &CraftRecipe,
    items: &[CraftItemRef],
    known_recipes: &[String],
) -> Option<CraftPlan> {
    if !recipe.enabled || recipe.debug_only {
        return None;
    }
    if recipe.need_to_be_learn {
        let known = known_recipes.iter().any(|k| {
            k.eq_ignore_ascii_case(&recipe.script_object_name)
                || recipe
                    .name
                    .as_deref()
                    .is_some_and(|n| k.eq_ignore_ascii_case(n))
        });
        if !known {
            return None;
        }
    }

    let mut used = vec![false; items.len()];
    let mut matched_inputs = Vec::new();
    let mut consumed_items = Vec::new();
    let mut kept_items = Vec::new();

    if recipe.inputs.is_empty() {
        return None;
    }

    for &io_idx in &recipe.inputs {
        let Some(IoScript::Input(input)) = recipe.io_lines.get(io_idx) else {
            return None;
        };
        // Skip nested sub-scripts (e.g. fluid consume-from-item child lines); require top-level item inputs only.
        if input.parent_script.is_some() {
            continue;
        }
        if input.r#type != ResourceType::Item {
            // Fluid/energy recipes need fluid/power containers not yet wired here.
            return None;
        }
        let need = input.get_int_amount().max(1) as usize;
        let is_keep = input.item_apply_mode == ItemApplyMode::Keep || input.is_tool();
        let mut picked = Vec::with_capacity(need);
        for (idx, item) in items.iter().enumerate() {
            if used[idx] {
                continue;
            }
            if input_matches_item(input, item) {
                used[idx] = true;
                picked.push(idx);
                if is_keep {
                    kept_items.push(idx);
                } else {
                    consumed_items.push(idx);
                }
                if picked.len() == need {
                    break;
                }
            }
        }
        if picked.len() < need {
            return None;
        }
        matched_inputs.push((io_idx, picked));
    }

    let mut outputs = Vec::new();
    for &io_idx in &recipe.outputs {
        let Some(IoScript::Output(output)) = recipe.io_lines.get(io_idx) else {
            continue;
        };
        if output.r#type != ResourceType::Item {
            continue;
        }
        let count = output.get_int_amount().max(1) as usize;
        let resolved = match &output.output_mapper {
            Some(MapperRef::Own(m)) => resolve_mapper_item(m, &matched_inputs, items),
            Some(MapperRef::Recipe(name)) => recipe
                .output_mappers
                .iter()
                .find(|(n, _)| n == name)
                .and_then(|(_, m)| resolve_mapper_item(m, &matched_inputs, items)),
            None => None,
        };
        if let Some(full_type) = resolved {
            outputs.push((full_type, count));
        }
    }

    if outputs.is_empty() {
        return None;
    }

    Some(CraftPlan {
        matched_inputs,
        consumed_items,
        kept_items,
        outputs,
    })
}

/// Returns all `(recipe_index, CraftPlan)` pairs in `recipes` that can currently be crafted from `items`.
pub fn available_recipes(
    recipes: &[CraftRecipe],
    items: &[CraftItemRef],
    known_recipes: &[String],
) -> Vec<(usize, CraftPlan)> {
    let mut out = Vec::new();
    for (idx, recipe) in recipes.iter().enumerate() {
        if let Some(plan) = can_perform_recipe(recipe, items, known_recipes) {
            out.push((idx, plan));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zombie::core::translator::Translator;
    use crate::zombie::entity::components::crafting::recipe::output_mapper::OutputMapper;
    use crate::zombie::scripting::entity::components::crafting::craft_recipe::LoadContext;

    fn sample_recipe(body: &str) -> CraftRecipe {
        let tr = Translator::default();
        let get_item = |s: &str| {
            if s.contains('.') {
                Some(s.to_string())
            } else {
                Some(format!("Base.{s}"))
            }
        };
        let ctx = LoadContext {
            translator: &tr,
            get_item: &get_item,
        };
        let mut r = CraftRecipe::new("Base");
        r.script_object_name = "TestRecipe".into();
        r.load(
            "TestRecipe",
            &format!("craftRecipe TestRecipe {body}"),
            &ctx,
        )
        .expect("load recipe");
        // Resolve output mapper default/entrees like OnPostWorldDictionaryInit.
        for io in &mut r.io_lines {
            if let IoScript::Output(o) = io {
                if let Some(MapperRef::Own(m)) = &mut o.output_mapper {
                    if let Some(d) = &mut m.default_output_entree {
                        d.result = Some(d.full_type.clone());
                    }
                }
            }
        }
        for (_, m) in &mut r.output_mappers {
            if let Some(d) = &mut m.default_output_entree {
                d.result = Some(d.full_type.clone());
            }
            for e in &mut m.entrees {
                e.result = Some(e.full_type.clone());
                e.pattern = e.pattern_full_types.clone();
            }
        }
        r
    }

    #[test]
    fn matches_item_destroy_and_keep_and_resolves_output() {
        let r = sample_recipe(
            r#"{
                time = 50,
                inputs {
                    item 1 [Base.Hammer] mode:keep,
                    item 2 [Base.Plank],
                }
                outputs {
                    item 1 Base.Barricade,
                }
            }"#,
        );
        let items = vec![
            CraftItemRef {
                container_idx: 0,
                item_idx: 0,
                full_type: "Base.Hammer".into(),
                tags: vec![],
                category: "weapon".into(),
            },
            CraftItemRef {
                container_idx: 0,
                item_idx: 1,
                full_type: "Base.Plank".into(),
                tags: vec![],
                category: "material".into(),
            },
            CraftItemRef {
                container_idx: 0,
                item_idx: 2,
                full_type: "Base.Plank".into(),
                tags: vec![],
                category: "material".into(),
            },
        ];
        let plan = can_perform_recipe(&r, &items, &[]).expect("recipe should be craftable");
        assert_eq!(plan.kept_items, vec![0]);
        assert_eq!(plan.consumed_items, vec![1, 2]);
        assert_eq!(plan.outputs, vec![("Base.Barricade".into(), 1)]);
    }

    #[test]
    fn rejects_missing_known_recipe_when_need_to_be_learn() {
        let mut r = sample_recipe(
            r#"{
                needTobeLearn = true,
                inputs { item 1 [Base.SheetPaper2], }
                outputs { item 1 Base.PaperNapkins, }
            }"#,
        );
        r.script_object_name = "Origami".into();
        let items = vec![CraftItemRef {
            container_idx: 0,
            item_idx: 0,
            full_type: "Base.SheetPaper2".into(),
            tags: vec![],
            category: "literature".into(),
        }];
        assert!(can_perform_recipe(&r, &items, &[]).is_none());
        assert!(can_perform_recipe(&r, &items, &["Origami".into()]).is_some());
    }

    #[test]
    fn resolves_recipe_output_mapper_pattern() {
        let mut mapper = OutputMapper::new("fabric");
        mapper.set_default_output_entree("Base.RippedSheets");
        mapper.add_output_entree("Base.DenimStrips", &["Base.Shorts_LongDenim".into()]);
        mapper.entrees[0].result = Some("Base.DenimStrips".into());
        mapper.entrees[0].pattern = vec!["Base.Shorts_LongDenim".into()];
        let items = vec![CraftItemRef {
            container_idx: 0,
            item_idx: 0,
            full_type: "Base.Shorts_LongDenim".into(),
            tags: vec![],
            category: "clothing".into(),
        }];
        let out = resolve_mapper_item(&mapper, &[(0, vec![0])], &items);
        assert_eq!(out.as_deref(), Some("Base.DenimStrips"));
    }
}

//! zombie.core.CreditsRole: the roles of the credits screen with the people in each, in declaration order
//! (index = ordinal), and the translator credits of `media/lua/shared/Translate/<language>/Credits_Translator.json`.
use std::path::{Path, PathBuf};

use super::credits_name;
use super::languages::Languages;
use crate::java;
use crate::org::json::json_object::{JsonObject, JsonValue};

/// zombie.core.CreditsRole's constants: (constant, whether the constructor sorts the names, the CreditsName
/// ordinals as declared).
pub const CREDITS_ROLES: [(&str, bool, &[usize]); 80] = [
    ("HEAD_RACCOON", true, &[61]),
    ("FOUNDERS", false, &[13, 6, 69, 39]),
    ("ART_DIRECTOR", true, &[8]),
    ("TECHNICAL_DIRECTOR", true, &[55]),
    ("PRODUCTION_DIRECTOR", true, &[47]),
    ("DESIGN_DIRECTOR", true, &[15]),
    ("MUSIC_ORIGINALLY_COMPOSED_BY", true, &[72]),
    ("LEAD_GAMEPLAY_PROGRAMMER", true, &[59]),
    ("LEAD_TECHNICAL_PROGRAMMER", true, &[24]),
    ("ENGINEERS", true, &[13, 67, 71, 66, 20, 26, 9, 57, 53, 37]),
    (
        "ADDITIONAL_CODE",
        true,
        &[63, 29, 17, 14, 64, 51, 11, 2, 35, 60, 12],
    ),
    ("PRODUCER", true, &[70]),
    ("ASSOCIATE_PRODUCER", true, &[48]),
    ("ARTISTS", true, &[39, 6, 30, 21, 25, 52, 41, 5, 28, 42]),
    ("ENVIRONMENTAL_ARTISTS", true, &[33, 56]),
    ("CONCEPT_ARTIST", true, &[1]),
    ("GRAPHIC_DESIGNER", true, &[65]),
    ("MARKETING_ARTIST", true, &[4]),
    ("ADDITIONAL_ARTISTS", true, &[0, 18, 68]),
    ("WRITER", false, &[69, 54]),
    ("RESEARCH_AND_DEVELOPMENT", true, &[209, 67]),
    ("LEAD_QA_TIS", true, &[16]),
    ("SENIOR_QA", true, &[19]),
    ("QUALITY_ASSURANCE_TESTERS", true, &[22, 45, 50]),
    ("HR", true, &[23]),
    ("SYSTEM_ADMINISTRATOR", true, &[36]),
    ("JUNIOR_SYSTEM_ADMINISTRATOR", true, &[58]),
    ("BACKUP_SYSADMIN", true, &[7]),
    ("TECH_SUPPORT", true, &[79]),
    ("LOCALISATION_LEAD", true, &[3]),
    ("LEAD_COMMUNITY_MANAGER", true, &[62]),
    ("COMMUNITY_MANAGERS", true, &[43, 46]),
    ("COMMUNITY_MODERATORS", true, &[27, 44, 32, 118]),
    ("OPERATIONS_MANAGER", true, &[34]),
    ("FINANCE", true, &[10]),
    ("DIRECTOR", true, &[40]),
    ("SENIOR_PROGRAMMER", true, &[71, 111]),
    ("RENDERING_PROGRAMMER", true, &[106]),
    ("LEAD_PROGRAMMER", true, &[83]),
    ("UI_DESIGNER", true, &[95]),
    ("QUALITY_ASSURANCE", true, &[105, 98]),
    ("SENIOR_SOFTWARE_DEVELOPER", true, &[90, 76]),
    ("MIDDLE_SOFTWARE_DEVELOPER", true, &[88, 75, 84, 74, 73]),
    ("LEAD_QA", true, &[104]),
    ("QA", true, &[80, 78]),
    ("LEAD_SOUND_DESIGNER_ARRIVAL", true, &[101]),
    ("TECHNICAL_SOUND_DESIGNER_ARRIVAL", true, &[117, 103]),
    ("SOUND_SUPERVISOR", true, &[81]),
    ("SOUND_DESIGNER", true, &[114, 100, 89, 85]),
    ("ASSOCIATE_SOUND_DESIGNER", true, &[96, 91]),
    ("INTERACTIVE_MUSIC_COMPOSER", true, &[77, 102]),
    ("SENIOR_PRODUCER", true, &[94]),
    ("HEAD_PRODUCER", true, &[86]),
    ("GENERAL_ARCADE", true, &[87, 112]),
    (
        "SPECIAL_INFECTED",
        true,
        &[
            136, 123, 124, 125, 130, 132, 134, 135, 137, 142, 145, 147, 149, 150, 152, 156, 157,
            158, 159, 162, 166, 170, 173, 176, 180, 185, 187, 192, 193, 194, 195, 199, 201, 202,
            203, 204, 206, 205, 214, 217, 218, 216, 226, 227, 230, 234, 235, 237, 239, 241, 242,
            247, 252, 254, 259, 129,
        ],
    ),
    (
        "SPECIAL_THANKS",
        true,
        &[
            255, 229, 121, 127, 138, 139, 140, 141, 143, 144, 153, 154, 160, 161, 164, 165, 167,
            168, 177, 179, 182, 188, 189, 207, 210, 212, 219, 221, 222, 223, 225, 231, 233, 236,
            238, 243, 245, 246, 248, 249, 256, 258, 260, 262, 263,
        ],
    ),
    ("CONTRIBUTORS", true, &[119, 146, 159, 186]),
    ("WIKI_ADMIN", true, &[213, 49, 38, 31]),
    ("LOCALIZATION", true, &[]),
    ("TMG_UA", true, &[128, 269, 190]),
    ("TMG_PT", true, &[181, 151]),
    ("TMG_CH", true, &[171, 215, 197]),
    ("TMG_CN", true, &[268, 264]),
    ("TMG_DA", true, &[257]),
    ("TMG_DE", true, &[178]),
    ("TMG_FI", true, &[244, 253]),
    ("TMG_HU", true, &[126, 224]),
    ("TMG_IT", true, &[120, 211, 133, 198]),
    ("TMG_KO", true, &[183, 148, 174, 228]),
    ("TMG_NL", true, &[155, 169, 172, 175]),
    ("TMG_NO", true, &[196, 191]),
    ("TMG_PL", true, &[184, 267, 261, 232, 131, 220]),
    ("WIKI_EDITORS", true, &[163, 250, 251, 200, 265, 208, 122]),
    ("HEAD_FQA", true, &[108]),
    ("QA_PROJECT_MANAGER", true, &[109]),
    ("LEAD_QA_USS", true, &[97]),
    ("SENIOR_QA_TECHNICIANS", true, &[93, 113, 110]),
    ("QA_TECHNICIANS", true, &[82, 116, 92, 99, 107]),
    ("ADDITIONAL_SUPPORT", true, &[115]),
    ("IN_LOVING_MEMORY_OF", true, &[240, 266]),
];

/// zombie.core.CreditsRole.LOCALIZATION's ordinal.
pub const LOCALIZATION: usize = 58;

/// zombie.core.CreditsRole.TRANSLATION_FOLDER (relative: the game folder is the working directory).
pub const TRANSLATION_FOLDER: &str = "media/lua/shared/Translate";

/// zombie.core.CreditsRole.CREDITS_TRANSLATOR_JSON
pub const CREDITS_TRANSLATOR_JSON: &str = "Credits_Translator.json";

/// zombie.core.CreditsRole.getTitle: `"credits_role.%s".formatted(name().toLowerCase())`.
pub fn get_title(ordinal: usize) -> String {
    format!(
        "credits_role.{}",
        java::to_lower_case(CREDITS_ROLES[ordinal].0)
    )
}

/// zombie.core.CreditsRole.getNames: the CreditsName ordinals, sorted by `CreditsName::getSort` (String.compareTo;
/// the sort is stable) unless the constructor's `sort` was false (`List.of(names)`).
pub fn get_names(ordinal: usize) -> Vec<usize> {
    let (_, sort, names) = CREDITS_ROLES[ordinal];
    let mut v = names.to_vec();
    if sort {
        v.sort_by(|a, b| {
            java::string_compare_to(&credits_name::get_sort(*a), &credits_name::get_sort(*b))
        });
    }
    v
}

/// What getTranslatorCredits made: the `(language.text(), translators)` pairs in the order they were rawset, and
/// the DebugLog line (DebugType.Translation) it wrote, if any.
#[derive(Debug, Default, PartialEq)]
pub struct TranslatorCredits {
    pub entries: Vec<(Option<String>, Vec<String>)>,
    pub log: Option<String>,
}

/// zombie.core.CreditsRole.getTranslatorCredits: `Files.walk(TRANSLATION_FOLDER, 1)` (the folder itself, then its
/// entries in the file system's order), each sub-folder whose name is a language (`Languages.getByName`) other than
/// the default one, with a non-empty getTranslatorCreditsList. Any exception ends the walk with the "Failed to load
/// translator credits" line; what was already set stays.
pub fn get_translator_credits(game_root: &Path, languages: &Languages) -> TranslatorCredits {
    let mut out = TranslatorCredits::default();
    let folder = game_root.join(TRANSLATION_FOLDER);
    if !folder.exists() {
        // Path.toString of the relative path, with the platform's separator
        let shown = TRANSLATION_FOLDER.replace('/', std::path::MAIN_SEPARATOR_STR);
        out.log = Some(format!("Translations folder not found at {shown}"));
        return out;
    }
    let Ok(dir) = std::fs::read_dir(&folder) else {
        out.log = Some("Failed to load translator credits".into());
        return out;
    };
    let default = languages.get_default_language();
    for entry in dir {
        let Ok(entry) = entry else {
            out.log = Some("Failed to load translator credits".into());
            return out;
        };
        if !entry.path().is_dir() {
            continue;
        }
        let file_name = entry.file_name().to_string_lossy().into_owned();
        let Some(language) = languages.get_by_name(Some(&file_name)) else {
            continue;
        };
        if std::sync::Arc::ptr_eq(&language, &default) {
            continue;
        }
        match get_translator_credits_list(game_root, &language.name) {
            Ok(list) if !list.is_empty() => out.entries.push((language.text.clone(), list)),
            Ok(_) => {}
            Err(_) => {
                out.log = Some("Failed to load translator credits".into());
                return out;
            }
        }
    }
    out
}

/// zombie.core.CreditsRole.getTranslatorCreditsList: `<TRANSLATION_FOLDER>/<language.name()>/Credits_Translator.json`
/// (empty when missing), its "Translator" string (JSONObject.getString) split at '\n' (trailing empty pieces
/// dropped), nothing when that string is empty. `Err` is the exception: an unreadable file (the IOException
/// rethrown as RuntimeException), invalid JSON, or a "Translator" that is missing or not a string (JSONException).
pub fn get_translator_credits_list(
    game_root: &Path,
    language: &str,
) -> Result<Vec<String>, String> {
    let path: PathBuf = game_root
        .join(TRANSLATION_FOLDER)
        .join(language)
        .join(CREDITS_TRANSLATOR_JSON);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
    // Files.readString decodes strict UTF-8 (MalformedInputException)
    let text = String::from_utf8(bytes).map_err(|e| e.to_string())?;
    let json = JsonObject::parse_text(&text).map_err(|e| format!("{e:?}"))?;
    let translator = match json.opt("Translator") {
        Some(JsonValue::Str(s)) => s.clone(),
        _ => return Err("JSONObject[\"Translator\"] not a string.".into()),
    };
    if translator.is_empty() {
        return Ok(Vec::new());
    }
    Ok(java::split_char(&translator, '\n')
        .into_iter()
        .map(str::to_string)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_sorted_by_sort_name_unless_declared_unsorted() {
        let at = |c: &str| CREDITS_ROLES.iter().position(|r| r.0 == c).unwrap();
        // FOUNDERS(false, CHRIS_SIMPSON, ANDY_HODGETTS, WILL_PORTER, MARINA_SIU_CHONG): declaration order kept
        let founders: Vec<&str> = get_names(at("FOUNDERS"))
            .into_iter()
            .map(credits_name::get_name)
            .collect();
        assert_eq!(founders[0], "Chris \"Lemmy\" Simpson");
        assert_eq!(founders[1], "Andy \"Captain Binky\" Hodgetts");
        // every sorted role is in non-decreasing getSort order
        for (i, r) in CREDITS_ROLES.iter().enumerate() {
            if r.1 {
                let sorts: Vec<String> = get_names(i)
                    .into_iter()
                    .map(credits_name::get_sort)
                    .collect();
                assert!(
                    sorts
                        .windows(2)
                        .all(|w| java::string_compare_to(&w[0], &w[1]).is_le()),
                    "{}",
                    r.0
                );
            }
        }
        assert_eq!(get_title(LOCALIZATION), "credits_role.localization");
    }
}

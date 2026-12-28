//! zombie.core.CreditsRoleGroup: the sections of the credits screen, in declaration order (index = ordinal).

/// zombie.core.CreditsRoleGroup's constants: (constant, `logo`, the CreditsRole ordinals of `roles`).
pub const CREDITS_ROLE_GROUPS: [(&str, Option<&str>, &[usize]); 18] = [
    ("EXECUTIVES_AND_LEADERSHIP", None, &[0, 1, 3, 2, 5, 4]),
    ("MUSIC_BY", None, &[6]),
    ("PROGRAMMING_TEAM", None, &[8, 7, 9, 10]),
    ("CREATIVE_TEAM", None, &[13, 14, 15, 16, 17, 18, 19]),
    ("RESEARCH_AND_DEVELOPMENT", None, &[20]),
    ("PRODUCTION", None, &[11, 12]),
    ("QUALITY_ASSURANCE", None, &[21, 22, 23]),
    (
        "ADMINISTRATION",
        None,
        &[24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34],
    ),
    (
        "VERTEX_BREAK",
        Some("media/ui/Logos/VertexBreak_credits.png"),
        &[41, 42, 43, 44],
    ),
    (
        "SOUND_ARRIVAL",
        Some("media/ui/Logos/Arrival_credits.png"),
        &[45, 46, 47, 48, 49, 50, 51, 52],
    ),
    (
        "GENERAL_ARCADE",
        Some("media/ui/Logos/GeneralArcade_credits.png"),
        &[53],
    ),
    (
        "TEA",
        Some("media/ui/Logos/TEA_credits.png"),
        &[35, 38, 36, 37, 39, 40],
    ),
    ("USS", None, &[73, 74, 75, 76, 77, 78]),
    ("CONTRIBUTORS", None, &[57, 72, 56, 54, 55]),
    ("LOCALIZATION", None, &[58]),
    (
        "TMG",
        None,
        &[59, 60, 63, 64, 66, 65, 62, 61, 67, 68, 69, 70, 71],
    ),
    ("TOOLS", None, &[]),
    ("IN_LOVING_MEMORY_OF", None, &[79]),
];

/// zombie.core.CreditsRoleGroup.getTitle: `"credits_role_group.%s".formatted(name().toLowerCase())`.
pub fn get_title(ordinal: usize) -> String {
    format!(
        "credits_role_group.{}",
        crate::java::to_lower_case(CREDITS_ROLE_GROUPS[ordinal].0)
    )
}

/// zombie.core.CreditsRoleGroup.getLogo
pub fn get_logo(ordinal: usize) -> Option<&'static str> {
    CREDITS_ROLE_GROUPS[ordinal].1
}

/// zombie.core.CreditsRoleGroup.getRoles: `List.of(roles)`, as declared.
pub fn get_roles(ordinal: usize) -> &'static [usize] {
    CREDITS_ROLE_GROUPS[ordinal].2
}

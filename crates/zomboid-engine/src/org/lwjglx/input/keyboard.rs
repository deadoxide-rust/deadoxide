//! org.lwjglx.input.Keyboard: the key-name tables `initKeyNames` fills.
use std::collections::HashMap;

/// org.lwjglx.input.Keyboard.keyName's length (`new String[256]`).
const KEY_NAME_LENGTH: i32 = 256;

/// The public static final int `KEY_*` fields of Keyboard not ending in `WIN`, in `Class.getFields()` order, without
/// the `KEY_` prefix (measured by reflection on the jar).
const KEY_FIELDS: &[(&str, i32)] = &[
    ("NONE", 0),
    ("ESCAPE", 1),
    ("1", 2),
    ("2", 3),
    ("3", 4),
    ("4", 5),
    ("5", 6),
    ("6", 7),
    ("7", 8),
    ("8", 9),
    ("9", 10),
    ("0", 11),
    ("MINUS", 12),
    ("EQUALS", 13),
    ("BACK", 14),
    ("TAB", 15),
    ("Q", 16),
    ("W", 17),
    ("E", 18),
    ("R", 19),
    ("T", 20),
    ("Y", 21),
    ("U", 22),
    ("I", 23),
    ("O", 24),
    ("P", 25),
    ("LBRACKET", 26),
    ("RBRACKET", 27),
    ("RETURN", 28),
    ("LCONTROL", 29),
    ("A", 30),
    ("S", 31),
    ("D", 32),
    ("F", 33),
    ("G", 34),
    ("H", 35),
    ("J", 36),
    ("K", 37),
    ("L", 38),
    ("SEMICOLON", 39),
    ("APOSTROPHE", 40),
    ("GRAVE", 41),
    ("LSHIFT", 42),
    ("BACKSLASH", 43),
    ("Z", 44),
    ("X", 45),
    ("C", 46),
    ("V", 47),
    ("B", 48),
    ("N", 49),
    ("M", 50),
    ("COMMA", 51),
    ("PERIOD", 52),
    ("SLASH", 53),
    ("RSHIFT", 54),
    ("MULTIPLY", 55),
    ("LMENU", 56),
    ("SPACE", 57),
    ("CAPITAL", 58),
    ("F1", 59),
    ("F2", 60),
    ("F3", 61),
    ("F4", 62),
    ("F5", 63),
    ("F6", 64),
    ("F7", 65),
    ("F8", 66),
    ("F9", 67),
    ("F10", 68),
    ("NUMLOCK", 69),
    ("SCROLL", 70),
    ("NUMPAD7", 71),
    ("NUMPAD8", 72),
    ("NUMPAD9", 73),
    ("SUBTRACT", 74),
    ("NUMPAD4", 75),
    ("NUMPAD5", 76),
    ("NUMPAD6", 77),
    ("ADD", 78),
    ("NUMPAD1", 79),
    ("NUMPAD2", 80),
    ("NUMPAD3", 81),
    ("NUMPAD0", 82),
    ("DECIMAL", 83),
    ("F11", 87),
    ("F12", 88),
    ("F13", 100),
    ("F14", 101),
    ("F15", 102),
    ("F16", 103),
    ("F17", 104),
    ("F18", 105),
    ("KANA", 112),
    ("F19", 113),
    ("CONVERT", 121),
    ("NOCONVERT", 123),
    ("YEN", 125),
    ("NUMPADEQUALS", 141),
    ("CIRCUMFLEX", 144),
    ("AT", 145),
    ("COLON", 146),
    ("UNDERLINE", 147),
    ("KANJI", 148),
    ("STOP", 149),
    ("AX", 150),
    ("UNLABELED", 151),
    ("NUMPADENTER", 156),
    ("RCONTROL", 157),
    ("SECTION", 167),
    ("NUMPADCOMMA", 179),
    ("DIVIDE", 181),
    ("SYSRQ", 183),
    ("RMENU", 184),
    ("FUNCTION", 196),
    ("PAUSE", 197),
    ("HOME", 199),
    ("UP", 200),
    ("PRIOR", 201),
    ("LEFT", 203),
    ("RIGHT", 205),
    ("END", 207),
    ("DOWN", 208),
    ("NEXT", 209),
    ("INSERT", 210),
    ("DELETE", 211),
    ("CLEAR", 218),
    ("LMETA", 219),
    ("RMETA", 220),
    ("APPS", 221),
    ("POWER", 222),
    ("SLEEP", 223),
];

/// org.lwjglx.input.KeyCodes.toGlfwKey's tableswitch (1 to 220; read from the class file with javap, the class is not
/// in decompiled/): the LWJGL codes that map to a GLFW key, with it. Every other code is -1 (GLFW_KEY_UNKNOWN).
const TO_GLFW: &[(i32, i32)] = &[
    (1, 256),
    (2, 49),
    (3, 50),
    (4, 51),
    (5, 52),
    (6, 53),
    (7, 54),
    (8, 55),
    (9, 56),
    (10, 57),
    (11, 48),
    (12, 45),
    (13, 61),
    (14, 259),
    (15, 258),
    (16, 81),
    (17, 87),
    (18, 69),
    (19, 82),
    (20, 84),
    (21, 89),
    (22, 85),
    (23, 73),
    (24, 79),
    (25, 80),
    (26, 91),
    (27, 93),
    (28, 257),
    (29, 341),
    (30, 65),
    (31, 83),
    (32, 68),
    (33, 70),
    (34, 71),
    (35, 72),
    (36, 74),
    (37, 75),
    (38, 76),
    (39, 59),
    (40, 39),
    (41, 96),
    (42, 340),
    (43, 92),
    (44, 90),
    (45, 88),
    (46, 67),
    (47, 86),
    (48, 66),
    (49, 78),
    (50, 77),
    (51, 44),
    (52, 46),
    (53, 47),
    (54, 344),
    (55, 332),
    (56, 342),
    (57, 32),
    (58, 280),
    (59, 290),
    (60, 291),
    (61, 292),
    (62, 293),
    (63, 294),
    (64, 295),
    (65, 296),
    (66, 297),
    (67, 298),
    (68, 299),
    (69, 282),
    (70, 281),
    (71, 327),
    (72, 328),
    (73, 329),
    (74, 333),
    (75, 324),
    (76, 325),
    (77, 326),
    (78, 334),
    (79, 321),
    (80, 322),
    (81, 323),
    (82, 320),
    (83, 330),
    (87, 300),
    (88, 301),
    (100, 302),
    (101, 303),
    (102, 304),
    (103, 305),
    (104, 306),
    (105, 307),
    (113, 308),
    (141, 336),
    (144, 161),
    (156, 335),
    (157, 345),
    (181, 331),
    (184, 346),
    (197, 284),
    (199, 268),
    (200, 265),
    (201, 266),
    (203, 263),
    (205, 262),
    (207, 269),
    (208, 264),
    (209, 267),
    (210, 260),
    (211, 261),
    (219, 343),
    (220, 347),
];

/// org.lwjglx.input.KeyCodes.toGlfwKey: the GLFW key of an LWJGL code, -1 when it has none.
pub fn to_glfw_key(key: i32) -> i32 {
    TO_GLFW
        .iter()
        .find(|(k, _)| *k == key)
        .map_or(-1, |&(_, g)| g)
}

/// org.lwjglx.input.Keyboard.isKeyDown: `toGlfwKey(key)`, false for -1; otherwise `glfwGetKey(Display.getWindow(),
/// glfwKey) == GLFW_PRESS`. A headless run has no window (`Display.getWindow()` is 0), and LWJGL's `check(window)`
/// throws a NullPointerException: `Err` for every key that maps.
pub fn is_key_down(key: i32) -> Result<bool, String> {
    if to_glfw_key(key) == -1 {
        return Ok(false);
    }
    Err("java.lang.NullPointerException".into())
}

/// Keyboard's `keyName` and `keyMap` statics.
pub struct Keyboard {
    key_name: Vec<Option<String>>,
    key_map: HashMap<String, i32>,
}

impl Keyboard {
    /// The statics before `create`: `keyName` all null, `keyMap` empty.
    pub fn new() -> Keyboard {
        Keyboard {
            key_name: vec![None; KEY_NAME_LENGTH as usize],
            key_map: HashMap::new(),
        }
    }

    /// org.lwjglx.input.Keyboard.create: `initKeyNames()`.
    pub fn create(&mut self) {
        self.init_key_names();
    }

    /// org.lwjglx.input.Keyboard.initKeyNames (on the render thread, headless: no window, so the GLFW key-name branch,
    /// which needs `glfwGetKeyScancode(key) > 0`, is not taken).
    pub fn init_key_names(&mut self) {
        self.key_name.iter_mut().for_each(|n| *n = None);
        self.key_map.clear();
        for &(field, key) in KEY_FIELDS {
            let mut name = field.to_string();
            let glfw = to_glfw_key(key);
            if (320..=336).contains(&glfw) {
                name = if glfw <= 329 {
                    name.replace("NUMPAD", "KP_")
                } else {
                    format!("KP_{}", name.replace("NUMPAD", ""))
                };
            }
            self.key_name[key as usize] = Some(name.clone());
            self.key_map.insert(name, key);
        }
    }

    /// org.lwjglx.input.Keyboard.getKeyName: `keyName[key]`; an index outside the array is an
    /// ArrayIndexOutOfBoundsException.
    pub fn get_key_name(&self, key: i32) -> Result<Option<String>, String> {
        if !(0..KEY_NAME_LENGTH).contains(&key) {
            return Err(format!(
                "java.lang.ArrayIndexOutOfBoundsException: Index {key} out of bounds for length {KEY_NAME_LENGTH}"
            ));
        }
        Ok(self.key_name[key as usize].clone())
    }

    /// org.lwjglx.input.Keyboard.getKeyIndex: `keyMap.get(name)` (null when absent).
    pub fn get_key_index(&self, name: &str) -> Option<i32> {
        self.key_map.get(name).copied()
    }

    /// The `keyName` entries that are not null, in index order (for the oracle dump).
    pub fn names(&self) -> impl Iterator<Item = (usize, &str)> {
        self.key_name
            .iter()
            .enumerate()
            .filter_map(|(i, n)| n.as_deref().map(|n| (i, n)))
    }

    /// The `keyMap` entries sorted by name (for the oracle dump).
    pub fn map_sorted(&self) -> Vec<(&str, i32)> {
        let mut v: Vec<_> = self.key_map.iter().map(|(k, &c)| (k.as_str(), c)).collect();
        v.sort();
        v
    }
}

impl Default for Keyboard {
    fn default() -> Self {
        Keyboard::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_key_names_uses_field_names_and_keypad_renames() {
        let mut k = Keyboard::new();
        assert_eq!(k.get_key_name(1).unwrap(), None);
        k.create();
        assert_eq!(k.get_key_name(1).unwrap().as_deref(), Some("ESCAPE"));
        assert_eq!(k.get_key_name(30).unwrap().as_deref(), Some("A"));
        assert_eq!(k.get_key_name(71).unwrap().as_deref(), Some("KP_7")); // KEY_NUMPAD7
        assert_eq!(k.get_key_name(74).unwrap().as_deref(), Some("KP_SUBTRACT"));
        assert_eq!(k.get_key_name(156).unwrap().as_deref(), Some("KP_ENTER")); // KEY_NUMPADENTER
        assert_eq!(k.get_key_name(55).unwrap().as_deref(), Some("KP_MULTIPLY")); // KEY_MULTIPLY
        assert_eq!(k.get_key_name(181).unwrap().as_deref(), Some("KP_DIVIDE")); // KEY_DIVIDE
        assert_eq!(k.get_key_name(84).unwrap(), None); // no KEY_ field
        assert_eq!(k.get_key_index("KP_7"), Some(71));
    }

    #[test]
    fn out_of_range_key_is_an_index_error() {
        let k = Keyboard::new();
        assert!(k
            .get_key_name(256)
            .unwrap_err()
            .contains("ArrayIndexOutOfBoundsException: Index 256 out of bounds for length 256"));
        assert!(k.get_key_name(-1).is_err());
    }
}

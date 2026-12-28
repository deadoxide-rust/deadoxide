//! zombie.scripting.logic.ItemCodeOnCreate: the `OnCreate` of the item scripts, which `InventoryItem.initialiseItem`
//! runs inside `Item.InstanceItem` on the thread of a running game (a standalone ItemPickerJava never runs them).
//!
//! Ported here: the draws, in their order and bounds, so that the rolls after such an item stay the original's, and what
//! a newspaper, a flier and a brochure have to read (`PrintMedia`). NOT PORTED: what the other functions write, which is
//! the item's name, texture, model, colour and mod data (a book's title, a photo's subject, a card's holder, a
//! schematic's recipes).
use super::on_create_table::{BOOKS, BROCHURES, COMIC_BOOKS, FLIERS, MAGAZINES, NEWSPAPERS};
use crate::java::{self, JavaRandom};
use crate::java_formatter::FormatArg;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::{KahluaTable, LuaValue};
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::core::translator::Translator;
use crate::zombie::inventory::item_picker_roll::script_complex;
use crate::zombie::scripting::item::Item;

/// What the functions read of the item and of the game.
pub struct OnCreateItem<'a> {
    /// `hasTag`
    pub has_tag: &'a dyn Fn(&str) -> bool,
    /// `item instanceof Literature`
    pub literature: bool,
    /// The script's `book_subject` and `magazine_subject` (`base:` taken off).
    pub book_subjects: Vec<String>,
    pub magazine_subjects: Vec<String>,
    /// `SurvivorFactory`: how many female forenames, male forenames and surnames it has.
    pub names: [i32; 3],
    /// `getFirstYear() + startYear - 1` of the sandbox options.
    pub year: i32,
}

/// The script's `book_subject` or `magazine_subject` list (`param`), `base:` taken off.
pub(crate) fn subjects(script: &Item, param: &str) -> Vec<String> {
    let v = script_complex(script, param).map(java::trim).unwrap_or("");
    let list = v.split(';').filter(|s| !s.is_empty());
    list.map(|s| s.strip_prefix("base:").unwrap_or(s).to_string())
        .collect()
}

/// What a function gives the item.
#[derive(Default)]
pub struct Written {
    /// `item.setTexture(Texture.getSharedTexture(name))`
    pub texture: Option<String>,
    pub print: Option<PrintMedia>,
}

/// RecipeCodeHelper.setPrintMediaInfo with the name nameNewspaper or setFlierName gives the item.
#[derive(Clone, Debug, PartialEq)]
pub struct PrintMedia {
    /// `Newspaper.toString()`, `Flier.toString()`: the path of the ResourceLocation, in lower case
    id: String,
    /// The part of the translation keys between `Print_Media_` and `_title`
    key: String,
    newspaper: bool,
}

impl PrintMedia {
    /// RecipeCodeHelper.nameNewspaper: an issue is drawn even for a paper that then takes the last one.
    pub fn newspaper<R: JavaRandom>(paper: usize, last: bool, rand: &mut RandAbstract<R>) -> Self {
        let (id, issues) = NEWSPAPERS[paper];
        let mut issue = rand.next(issues.len() as i32) as usize;
        if last {
            issue = issues.len() - 1;
        }
        PrintMedia {
            id: id.to_lowercase(),
            key: format!("{id}_July{}", issues[issue]),
            newspaper: true,
        }
    }

    /// ItemCodeOnCreate.setFlierName of a flier or a brochure
    fn flier(id: &str) -> Self {
        PrintMedia {
            id: id.to_lowercase(),
            key: id.to_string(),
            newspaper: false,
        }
    }

    /// `item.setName`: the title of a paper; of a flier `display` (`getDisplayName()`) and the title. `setName` keeps
    /// 256 characters.
    pub fn name(&self, display: &str, translator: &mut Translator) -> Result<String, String> {
        let title = translator.get_text(&self.text_key("Print_Media", "title"), &[])?;
        let name = if self.newspaper {
            title
        } else {
            let args = [display.to_string(), title].map(FormatArg::Str);
            translator.get_text("IGUI_Newspaper_Name", &args)?
        };
        Ok(name.chars().take(256).collect())
    }

    /// The two entries of the item's mod data
    pub fn mod_data(&self) -> [(LuaValue, LuaValue); 2] {
        let text = |t: &str| LuaValue::String(t.to_string());
        let title = self.text_key("Print_Media", "title");
        let entries = vec![
            (text("title"), text(&title)),
            (text("info"), text(&self.text_key("Print_Media", "info"))),
            (text("id"), text(&self.id)),
            (text("text"), text(&self.text_key("Print_Text", "info"))),
        ];
        [
            (text("printMedia"), LuaValue::Table(KahluaTable { entries })),
            (text("literatureTitle"), text(&title)),
        ]
    }

    fn text_key(&self, start: &str, end: &str) -> String {
        format!("{start}_{}_{end}", self.key)
    }
}

/// The draws of the function `name` (a script's `OnCreate`), and what it gives the item. `Err` for a function that is not ported.
pub fn on_create<R: JavaRandom>(
    name: &str,
    item: &OnCreateItem<'_>,
    rand: &mut RandAbstract<R>,
) -> Result<Written, String> {
    let Some(function) = name.strip_prefix("ItemCodeOnCreate.") else {
        return match name {
            // media/lua/shared/Fishing/fishing_properties.lua: names the item, draws nothing
            "Fishing.onCreateChum" => Ok(Written::default()),
            // the same file: they draw with ZombRand, which is RandLua, not this generator. NOT PORTED here: the rod's
            // line and hook (mod data), the fish's size with its weight, food values and name
            "Fishing.onCreateFishingRod" | "Fishing.onCreateFish" => Ok(Written::default()),
            _ => Err(format!("not ported: OnCreate {name}")),
        };
    };
    let mut texture = None;
    let mut print = None;
    let newest = (item.has_tag)("newspaper_new");
    match function {
        "scratchTicketWinner" => {
            rand.next(1194);
        }
        "onCreateStockCertificate" => {
            let second = rand.next_bool(2);
            rand.next(if second { 32 } else { 31 });
            texture = second.then(|| "Item_StockCertificate2".to_string());
        }
        "onCreatePaperwork" => {
            texture = Some(format!("Item_Paperwork{}", rand.next_inclusive(1, 6)));
        }
        "onCreateMonogram" => {
            let female = rand.next_bool(2);
            person(female, item, rand);
        }
        "onCreateIDCard" => {
            let female = rand.next_bool(2);
            id_card(female, item, rand);
        }
        "onCreateIDCardFemale" => id_card(true, item, rand),
        "onCreateIDCardMale" => id_card(false, item, rand),
        "onCreateDogTagPet" => {
            rand.next(264);
        }
        "onCreatePhoto" => photo(344, rand),
        "onCreateSecretPhoto" => photo(48, rand),
        "onCreateRacyPhoto" => photo(12, rand),
        "onCreateVeryOldPhoto" => photo(138, rand),
        "onCreateDoodle" => photo(56, rand),
        "onCreateDoodleKids" => photo(47, rand),
        "onCreatePostcard" => photo(300, rand),
        "onCreateHottieZ" => {
            let hunk_z = rand.next_bool(20);
            date(if hunk_z { 1973 } else { 1953 }, item, rand);
            texture = hunk_z.then(|| "Item_MagazineNudie2".to_string());
        }
        "onCreateOldNewspaper" => {
            rand.next(33);
        }
        "onCreateTVMagazine" => {
            let new = (item.has_tag)("New");
            date(if new { 1993 } else { 1953 }, item, rand);
        }
        "onCreateBrochure" => {
            let pick = rand.next(BROCHURES.len() as i32);
            print = Some(PrintMedia::flier(BROCHURES[pick as usize]));
        }
        "onCreateFlier" => {
            let pick = rand.next(FLIERS.len() as i32);
            print = Some(PrintMedia::flier(FLIERS[pick as usize]));
        }
        "onCreateComicBook" => {
            let pick = rand.next(COMIC_BOOKS.len() as i32);
            comic_book(COMIC_BOOKS[pick as usize].0, rand);
        }
        "onCreateComicBookRetail" => {
            let mut comic = COMIC_BOOKS[rand.next(COMIC_BOOKS.len() as i32) as usize];
            while !comic.1 {
                comic = COMIC_BOOKS[rand.next(COMIC_BOOKS.len() as i32) as usize];
            }
            comic_book(comic.0, rand);
        }
        "onCreateHeraldNewNewspaper" => print = Some(PrintMedia::newspaper(0, newest, rand)),
        "onCreateKnewsNewNewspaper" => print = Some(PrintMedia::newspaper(1, newest, rand)),
        "onCreateTimesNewNewspaper" => print = Some(PrintMedia::newspaper(2, newest, rand)),
        "onCreateDispatchNewNewspaper" => print = Some(PrintMedia::newspaper(3, newest, rand)),
        "onCreateRecentNewspaper" => {
            let paper = rand.next(NEWSPAPERS.len() as i32) as usize;
            print = Some(PrintMedia::newspaper(paper, newest, rand));
        }
        "onCreateSubjectBook" => {
            let n = books_by_cover_and_subjects(item);
            if n == 0 {
                // `List.get(Rand.Next(0))`; `protectedCallVoid` logs the exception and the item stays as it is
                rand.next(0);
            } else {
                rand.next(n);
            }
        }
        "onCreateSubjectMagazine" => {
            let n = if item.magazine_subjects.is_empty() {
                167
            } else {
                // ResourceLocation.of lower-cases the script's and the registry's names alike
                let of = |s: &String| {
                    let found = MAGAZINES.iter().find(|m| m.0.eq_ignore_ascii_case(s));
                    found.map_or(0, |m| m.1)
                };
                item.magazine_subjects.iter().map(of).sum()
            };
            rand.next(n);
            let new = (item.has_tag)("New");
            date(if new { 1993 } else { 1970 }, item, rand);
        }
        "onCreateBusinessCard" => {
            rand.next(115);
            let female = rand.next_bool(2);
            person(female, item, rand);
        }
        "onCreateBusinessCardNolan" => {
            let female = rand.next_bool(2);
            person(female, item, rand);
        }
        "onCreateCatalogue" => {
            rand.next(56);
        }
        "onCreateRpgManual" => {
            rand.next(16);
        }
        // WeightedList.getRandom: `Rand.Next(totalChance)`
        "onCreateGenericMail" => {
            rand.next_long(290);
        }
        "onCreateLetterHandwritten" => {
            rand.next_long(210);
        }
        "onCreateSnowGlobe" => {
            rand.next_long(3920);
        }
        // both take COLOR_LIPSTICK
        "onCreateLipstick" | "onCreateFabricRoll" => {
            rand.next_long(100);
        }
        "onCreateSprayPaint" => {
            rand.next_long(50);
        }
        "onCreateToyPlane" => {
            rand.next_long(70);
        }
        "onCreateLocket" => {
            rand.next(45);
        }
        "onCreateRecipeClipping" => {
            rand.next(20);
        }
        "onCreateExplosivesSchematic" => schematic(15, 40, rand),
        "onCreateMeleeWeaponSchematic" => schematic(38, 30, rand),
        "onCreateBlacksmithToolsSchematic" => schematic(48, 50, rand),
        "onCreateArmorSchematic" => schematic(53, 30, rand),
        "onCreateCookwareSchematic" => schematic(5, 40, rand),
        "onCreateSurvivalSchematic" => schematic(60, 40, rand),
        "onCreateSewingPattern" => schematic(17, 0, rand),
        "onCreateGasMask" => {
            if ["GasMask", "Respirator", "ImprovisedGasMask", "SCBA"]
                .iter()
                .any(|t| (item.has_tag)(t))
            {
                rand.next(1000);
            }
        }
        // Color.random() = Colors.GetRandomColor()
        "onCreateRandomColor" => {
            rand.next_range(0, COLORS - 1);
        }
        "onCreateFlierNolan" => print = Some(PrintMedia::flier("NolansUsedCars")),
        "onCreateRecipeMagazine"
        | "onCreateHairDyeBottle"
        | "onCreatePopBottle"
        | "onCreateSodaCan"
        | "onCreateScarecrow"
        | "onCreateSkeletonDisplay" => {}
        _ => return Err(format!("not ported: OnCreate {name}")),
    }
    Ok(Written { texture, print })
}

/// `Colors.GetColorsCount()`
const COLORS: i32 = 142;

/// `getRandomForename(female) + " " + getRandomSurname()`
fn person<R: JavaRandom>(female: bool, item: &OnCreateItem<'_>, rand: &mut RandAbstract<R>) {
    rand.next(item.names[usize::from(!female)]);
    rand.next(item.names[2]);
}

/// onCreateIDCard(item, female): a Literature card is also locked by a number.
fn id_card<R: JavaRandom>(female: bool, item: &OnCreateItem<'_>, rand: &mut RandAbstract<R>) {
    person(female, item, rand);
    if item.literature {
        rand.next(1_000_000);
    }
}

/// onCreatePhoto(item, type, translationKey): the subject, then the number of the literature title.
fn photo<R: JavaRandom>(subjects: i32, rand: &mut RandAbstract<R>) {
    rand.next(subjects);
    rand.next(1_000_000);
}

/// getDate
fn date<R: JavaRandom>(min_year: i32, item: &OnCreateItem<'_>, rand: &mut RandAbstract<R>) {
    rand.next_inclusive(1, 7);
    if !(item.has_tag)("New") {
        let year = min_year + rand.next(item.year - min_year);
        if year != 1993 {
            rand.next_inclusive(1, 12);
        }
    }
}

/// nameComicBook: a comic with issues draws one.
fn comic_book<R: JavaRandom>(issues: i32, rand: &mut RandAbstract<R>) {
    if issues != 0 {
        rand.next(issues);
    }
}

/// setSchematicLearnedRecipes
fn schematic<R: JavaRandom>(list: i32, multiple_chance: i32, rand: &mut RandAbstract<R>) {
    let mut n = 1;
    if rand.next(100) < multiple_chance {
        n = rand.next_inclusive(2, list).min(5);
    }
    for _ in 0..n {
        rand.next(list);
    }
}

/// `Book.getBooksByCoverAndSubjects(item).size()`, with `InventoryItem.getCoverType`.
fn books_by_cover_and_subjects(item: &OnCreateItem<'_>) -> i32 {
    let hard = ["Hardcover", "HollowBook", "FancyBook"]
        .iter()
        .any(|t| (item.has_tag)(t));
    let soft = (item.has_tag)("Softcover");
    let cover = match (hard, soft) {
        (true, false) => 'H',
        (false, true) => 'S',
        _ => 'B',
    };
    BOOKS
        .iter()
        .filter(|(c, subjects, _)| {
            (*c == 'B' || cover == 'B' || *c == cover)
                && subjects
                    .iter()
                    .any(|s| item.book_subjects.iter().any(|i| i.eq_ignore_ascii_case(s)))
        })
        .map(|b| b.2)
        .sum()
}

//! zombie.characters.CharacterTimedActions.LuaTimedActionNew (with its BaseAction) as a Lua value, and what
//! IsoGameCharacter does with the action in its `characterActions`: start, one update per tick, perform, complete, stop.
//!
//! NOT PORTED: PlayerActionsState and the hand models an
//! action overrides (the values are kept, no model is reset), pathfinding, network transactions.
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use super::client_boot::MenuSession;
use super::exposed_inventory_item::item_arg;
use super::exposed_methods::{
    bool_arg, float_arg, hash, int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_str, singleton,
    string_arg, string_arg_nn, table_arg, this, type_error, ud, want_args,
};
use super::exposed_player::IsoPlayerObject;
use super::exposed_ui::call_void;
use super::exposer::{class_named, Fail, Imp, JavaEnum, JavaStatics};
use super::item_place::{hand, not_ported};
use super::ui_input::pcall_boolean;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, TableRef, Userdata};
use crate::zombie::characters::exercise::{
    AttachedModel, ExerciseRequest, ExerciseVariables, HandModels, VariableChanges, VARIABLES,
};
use crate::zombie::core::skinnedmodel::advancedanimation::animation_variable_source::{
    AnimationVariableHandlePool, AnimationVariableSource, SlotValue,
};

const CLASS: &str = "zombie.characters.CharacterTimedActions.LuaTimedActionNew";
const EMITTER: &str = "zombie.characters.DummyCharacterSoundEmitter";
const MOODLES: &str = "zombie.characters.Moodles.Moodles";

/// The IsoGameCharacter / IsoPlayer fields the timed actions read and write, at their initialisers.
#[derive(Default)]
pub struct ActionFields {
    /// IsoPlayer.timedActionToRetrigger
    retrigger: RefCell<Option<Rc<dyn Userdata>>>,
    /// IsoPlayer.isFarming
    farming: Cell<bool>,
    /// the simulated player is in PlayerEmoteState
    pub(super) emote: Cell<bool>,
    /// The variables Lua and the actions set. The ones the character computes (callback slots) are NOT here.
    variables: RefCell<(AnimationVariableHandlePool, AnimationVariableSource)>,
    /// DummyCharacterSoundEmitter.sounds: the session's client is the one without sound (`-nosound`).
    /// AttachedItems of the group "Human": location and item, in the group's order. A save keeps only the items' slot:
    /// the hotbar's Lua attaches them again.
    pub(super) attached: RefCell<Vec<(String, Rc<dyn Userdata>)>>,
    /// What the simulated player was told of the exercise's variables, and `reportEvent("EventFitness")`
    exercise: RefCell<ExerciseVariables>,
    exercise_start: Cell<bool>,
    /// IsoGameCharacter.isOnDeathDone
    pub(super) on_death_done: Cell<bool>,
    /// becomeCorpse made the body
    pub(super) body_made: Cell<bool>,
    /// IsoGameCharacter.aimingDelay
    pub(super) aiming_delay: Cell<f32>,
    /// IsoPlayer.attackStarted and IsoLivingCharacter.doShove
    pub(super) attack: Cell<(bool, bool)>,
    /// IsoPlayer.alreadyReadBook once a script asked for it
    pub(super) read_books: RefCell<Option<Rc<super::exposed_methods::ArrayListObject>>>,
    /// zombie.ai.states.ForceOpenState
    pub(super) forcing: RefCell<Option<super::force_open::Forcing>>,
    /// IsoGameCharacter.sitOnFurnitureObject
    pub(super) sit_object: RefCell<Option<Rc<dyn Userdata>>>,
    /// PathFindBehavior2.goalSitOnFurnitureObject and goalSitOnFurnitureAnySpriteGridObject
    pub(super) sit_goal: RefCell<Option<(Rc<dyn Userdata>, bool)>>,
    /// the body sat in the last frame
    pub(super) sitting: Cell<bool>,
    /// questions still answered as if the body had answered `EventSitOnFurniture`
    pub(super) sit_asked: Cell<u8>,
    /// `reportEvent` of anything else
    reported: RefCell<Vec<String>>,
    /// The same of every other variable (`ExerciseRequest::others`)
    told: RefCell<std::collections::BTreeMap<String, SlotValue>>,
    told_hands: RefCell<HandModels>,
    told_attached: RefCell<Vec<AttachedModel>>,
    pub(super) sounds: RefCell<std::collections::HashMap<i64, String>>,
    /// IsoGameCharacter.effectiveEdibleBuffTimer and depressDelta
    pub(super) edible_buff_timer: Cell<f32>,
    pub(super) depress_delta: Cell<f32>,
}

impl ActionFields {
    /// `reportEvent` to the simulated player
    pub(super) fn report(&self, event: String) {
        self.reported.borrow_mut().push(event);
    }

    pub(super) fn set_string(&self, key: &str, value: &str) {
        let (pool, source) = &mut *self.variables.borrow_mut();
        source.set_variable_string(pool, key, value);
    }

    /// `isVariable(key, "true")` of a variable that was set
    pub(super) fn is_true(&self, key: &str) -> bool {
        let variables = self.variables.borrow();
        let v = variables.1.get_variable(key);
        v.is_some_and(|v| v.get_value_string().as_deref() == Some("true"))
    }

    pub(super) fn set_float(&self, key: &str, value: f32) {
        let (pool, source) = &mut *self.variables.borrow_mut();
        source.set_variable_float(pool, key, value);
    }

    pub(super) fn clear(&self, key: &str) {
        self.variables.borrow_mut().1.clear_variable(key);
    }

    pub(super) fn take_exercise(&self) -> ExerciseRequest {
        let mut mine = self.exercise.borrow_mut();
        let source = &self.variables.borrow().1;
        for name in VARIABLES {
            mine.set(name, source.get_variable(name).map(|v| v.value.clone()));
        }
        let mut told = self.told.borrow_mut();
        let mut others = Vec::new();
        for slot in source.get_game_variables() {
            let key = slot.key.to_ascii_lowercase();
            if ExerciseVariables::name(&key).is_none() && told.get(&key) != Some(&slot.value) {
                told.insert(key.clone(), slot.value.clone());
                others.push((key, slot.value.clone()));
            }
        }
        ExerciseRequest {
            set: mine.give(),
            start: self.exercise_start.take(),
            reported: self.reported.take(),
            others,
            hands: None,
            attached: None,
            seat: None,
        }
    }

    /// `models` when the simulated player has not been told of them.
    pub(super) fn changed_attached(
        &self,
        models: Vec<AttachedModel>,
    ) -> Option<Vec<AttachedModel>> {
        let mut told = self.told_attached.borrow_mut();
        (*told != models).then(|| {
            told.clone_from(&models);
            models
        })
    }

    /// `hands` when the simulated player has not been told of them.
    pub(super) fn changed_hands(&self, hands: HandModels) -> Option<HandModels> {
        let mut told = self.told_hands.borrow_mut();
        (*told != hands).then(|| {
            told.clone_from(&hands);
            hands
        })
    }

    /// The other variables the simulated player's states set or cleared.
    pub(super) fn follow_others(&self, others: Vec<(String, Option<SlotValue>)>) {
        for (name, value) in others {
            match &value {
                Some(SlotValue::Bool(b)) => self.set_bool(&name, *b),
                Some(SlotValue::Float(v)) => self.set_float(&name, *v),
                Some(SlotValue::String(Some(v))) => self.set_string(&name, v),
                _ => self.clear(&name),
            }
            let mut told = self.told.borrow_mut();
            match value {
                Some(v) => told.insert(name, v),
                None => told.remove(&name),
            };
        }
    }

    /// What the simulated player's state and animation set.
    pub(super) fn follow_exercise(&self, set: VariableChanges) {
        for (name, value) in &set {
            match value {
                Some(SlotValue::Bool(b)) => self.set_bool(name, *b),
                Some(SlotValue::Float(v)) => self.set_float(name, *v),
                Some(SlotValue::String(Some(v))) => self.set_string(name, v),
                _ => self.clear(name),
            }
        }
        let mut mine = self.exercise.borrow_mut();
        mine.take(set);
    }

    pub(super) fn set_bool(&self, key: &str, value: bool) {
        let (pool, source) = &mut *self.variables.borrow_mut();
        source.set_variable_bool(pool, key, value);
    }
}

/// zombie.characters.CharacterTimedActions.BaseAction, its fields and initialisers.
struct BaseAction {
    current_time: f32,
    last_time: f32,
    max_time: i32,
    prev_last_time: f32,
    use_progress_bar: bool,
    force_progress_bar: bool,
    stop_on_walk: bool,
    stop_on_run: bool,
    stop_on_aim: bool,
    calories_modifier: f32,
    delta: f32,
    block_movement_etc: bool,
    override_animation: bool,
    anim_variables: Vec<String>,
    loop_action: bool,
    started: bool,
    force_stop: bool,
    force_complete: bool,
    wait_for_finished: bool,
    pathfinding: bool,
    allowed_while_dragging_corpses: bool,
    override_hand_models: bool,
    primary_hand: Object,
    secondary_hand: Object,
}

impl BaseAction {
    fn new() -> BaseAction {
        BaseAction {
            current_time: -2.0,
            last_time: -1.0,
            max_time: 60,
            prev_last_time: 0.0,
            use_progress_bar: true,
            force_progress_bar: false,
            stop_on_walk: true,
            stop_on_run: true,
            stop_on_aim: false,
            calories_modifier: 1.0,
            delta: 0.0,
            block_movement_etc: false,
            override_animation: false,
            anim_variables: Vec::new(),
            loop_action: false,
            started: false,
            force_stop: false,
            force_complete: false,
            wait_for_finished: false,
            pathfinding: false,
            allowed_while_dragging_corpses: false,
            override_hand_models: false,
            primary_hand: Object::Nil,
            secondary_hand: Object::Nil,
        }
    }

    /// BaseAction.hasStalled
    fn has_stalled(&self) -> bool {
        if !self.started {
            return false;
        }
        self.last_time == self.current_time
            && self.last_time == self.prev_last_time
            && self.last_time < 0.0
            || self.current_time < 0.0
    }

    /// BaseAction.update
    fn update(&mut self, multiplier: f32) {
        self.prev_last_time = self.last_time;
        self.last_time = self.current_time;
        self.current_time += multiplier;
        if self.current_time < 0.0 {
            self.current_time = 0.0;
        }
        if self.max_time != -1 {
            self.delta = if self.max_time == 0 {
                0.0
            } else {
                (self.current_time / self.max_time as f32).min(1.0)
            };
        }
    }

    /// BaseAction.finished
    fn finished(&self) -> bool {
        !self.wait_for_finished && self.current_time >= self.max_time as f32 && self.max_time != -1
    }
}

/// One LuaTimedActionNew: the Lua action's table and the BaseAction state.
pub struct TimedActionObject {
    table: TableRef,
    chr: Weak<IsoPlayerObject>,
    a: RefCell<BaseAction>,
    custom_remote_sync: Cell<bool>,
}

impl Userdata for TimedActionObject {
    fn class(&self) -> &'static JavaClass {
        class_named(CLASS)
    }
    fn java_to_string(&self) -> String {
        format!("{CLASS}@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn number(o: &Object) -> Result<f64, Fail> {
    match o {
        Object::Number(v) => Ok(*v),
        _ => Err(npe()),
    }
}

/// GameTime.instance.getMultiplier()
fn multiplier(s: &Rc<JavaStatics>) -> f32 {
    match singleton(s, class_named("zombie.GameTime")) {
        Object::Userdata(u) => u
            .as_any()
            .downcast_ref::<super::exposed_game_time::GameTimeObject>()
            .map_or(0.8, |g| g.0.borrow().get_multiplier()),
        _ => 0.8,
    }
}

impl TimedActionObject {
    /// zombie.characters.CharacterTimedActions.LuaTimedActionNew(KahluaTable, IsoGameCharacter)
    fn new(table: TableRef, chr: &Rc<IsoPlayerObject>) -> Result<Rc<TimedActionObject>, Fail> {
        let get = |k: &str| KahluaTableImpl::rawget(&table, &Object::str(k)).map_err(Fail::Lua);
        let mut a = BaseAction::new();
        // a missing or non-number maxTime unboxes null
        a.max_time = number(&get("maxTime")?)? as i32;
        let flag = |k: &str, field: &mut bool| -> Result<(), Fail> {
            match get(k)? {
                Object::Nil => {}
                Object::Boolean(b) => *field = b,
                _ => return Err(npe()),
            }
            Ok(())
        };
        flag("stopOnWalk", &mut a.stop_on_walk)?;
        flag("stopOnRun", &mut a.stop_on_run)?;
        flag("stopOnAim", &mut a.stop_on_aim)?;
        let calories = get("caloriesModifier")?;
        if !calories.is_nil() {
            a.calories_modifier = number(&calories)? as f32;
        }
        flag("useProgressBar", &mut a.use_progress_bar)?;
        flag("forceProgressBar", &mut a.force_progress_bar)?;
        flag("loopedAction", &mut a.loop_action)?;
        flag(
            "allowedWhileDraggingCorpses",
            &mut a.allowed_while_dragging_corpses,
        )?;
        let meta = table.borrow().metatable.clone().ok_or_else(npe)?;
        let complete =
            KahluaTableImpl::rawget(&meta, &Object::str("complete")).map_err(Fail::Lua)?;
        Ok(Rc::new(TimedActionObject {
            table,
            chr: Rc::downgrade(chr),
            a: RefCell::new(a),
            custom_remote_sync: Cell::new(complete.is_nil()),
        }))
    }

    fn chr(&self) -> Result<Rc<IsoPlayerObject>, Fail> {
        self.chr.upgrade().ok_or_else(npe)
    }

    fn lua(&self, name: &str) -> Result<Object, Fail> {
        KahluaTableImpl::rawget(&self.table, &Object::str(name)).map_err(Fail::Lua)
    }

    /// LuaManager.caller.pcall of the table's function `name` on the table; an error stays in the call.
    fn call(&self, thread: &mut KahluaThread, name: &str) -> Result<(), Fail> {
        call_void(
            thread,
            &self.lua(name)?,
            &[Object::Table(self.table.clone())],
        )
    }

    fn ask(&self, thread: &mut KahluaThread, name: &str) -> Result<Option<bool>, Fail> {
        pcall_boolean(
            thread,
            &self.lua(name)?,
            &[Object::Table(self.table.clone())],
        )
    }

    /// LuaTimedActionNew.valid
    fn valid(&self, thread: &mut KahluaThread) -> Result<bool, Fail> {
        Ok(self.ask(thread, "isValid")? == Some(true))
    }

    /// LuaTimedActionNew.waitToStart. IsoGameCharacter.shouldWaitToStartTimedAction is false for a character that does
    /// not sit on the ground (sitting is NOT PORTED).
    fn wait_to_start(&self, thread: &mut KahluaThread) -> Result<(), Fail> {
        if self.ask(thread, "waitToStart")? == Some(false) {
            self.a.borrow_mut().started = true;
            self.start(thread)?;
        }
        Ok(())
    }

    /// LuaTimedActionNew.start
    fn start(&self, thread: &mut KahluaThread) -> Result<(), Fail> {
        {
            let mut a = self.a.borrow_mut();
            a.force_complete = false;
            a.force_stop = false;
            a.current_time = 0.0;
        }
        self.call(thread, "start")
    }

    /// LuaTimedActionNew.update
    fn update(&self, s: &Rc<JavaStatics>, thread: &mut KahluaThread) -> Result<(), Fail> {
        let m = multiplier(s);
        let bar = {
            let mut a = self.a.borrow_mut();
            a.update(m);
            // Core.isOptionProgressBar is always true, so `forceProgressBar` changes nothing
            a.use_progress_bar.then(|| {
                if a.max_time == -1 {
                    f32::INFINITY
                } else {
                    a.delta
                }
            })
        };
        if let Some(v) = bar {
            super::overhead_text::try_set_progress_bar_value(s, v);
        }
        self.call(thread, "update")
    }

    /// LuaTimedActionNew.stop
    fn stop(&self, thread: &mut KahluaThread) -> Result<(), Fail> {
        self.stop_anim()?;
        self.call(thread, "stop")
    }

    /// LuaTimedActionNew.perform
    fn perform(&self, thread: &mut KahluaThread) -> Result<(), Fail> {
        if !self.a.borrow().loop_action {
            self.stop_anim()?;
        }
        self.call(thread, "perform")
    }

    /// BaseAction.stopTimedActionAnim
    fn stop_anim(&self) -> Result<(), Fail> {
        let chr = self.chr()?;
        {
            let (_, source) = &mut *chr.actions.variables.borrow_mut();
            for key in &self.a.borrow().anim_variables {
                source.clear_variable(key);
            }
        }
        chr.actions.set_bool("IsPerformingAnAction", false);
        self.a.borrow_mut().override_hand_models = false;
        Ok(())
    }

    /// BaseAction.setAnimVariable (a boolean goes in as its text)
    fn set_anim_variable(&self, key: &str, value: &str) -> Result<(), Fail> {
        {
            let vars = &mut self.a.borrow_mut().anim_variables;
            if !vars.iter().any(|k| k == key) {
                vars.push(key.to_string());
            }
        }
        self.chr()?.actions.set_string(key, value);
        Ok(())
    }

    /// BaseAction.setOverrideHandModelsObject
    fn override_hands(&self, primary: Object, secondary: Object) {
        let mut a = self.a.borrow_mut();
        a.override_hand_models = true;
        a.primary_hand = primary;
        a.secondary_hand = secondary;
    }
}

/// zombie.inventory.types.WeaponType.getWeaponType(chr, item1, item2).getType(); it sets `rangedWeapon` on the way.
fn weapon_type(
    s: &Rc<JavaStatics>,
    chr: &Rc<IsoPlayerObject>,
    one: Option<&Rc<dyn Userdata>>,
    two: Option<&Rc<dyn Userdata>>,
) -> Result<&'static str, Fail> {
    use crate::zombie::inventory::inventory_item::ItemKind;
    use crate::zombie::inventory::item_picker_roll::{script_bool, script_str};
    chr.actions.set_bool("rangedWeapon", false);
    let mut result = None;
    if let Some(one) = one {
        let both = two.is_some_and(|two| Rc::ptr_eq(one, two));
        let weapon = super::container_items::with_script_and_all(s, one, |i, script, _| {
            matches!(i.kind, ItemKind::Weapon(_)).then(|| {
                (
                    script_str(script, "swingAnim").map(str::to_string),
                    script_bool(script, "ranged"),
                    script_bool(script, "twoHandWeapon"),
                    i.full_type.ends_with(".Chainsaw"),
                )
            })
        })?;
        if let Some((swing, ranged, two_hand, chainsaw)) = weapon {
            let swing = swing.ok_or_else(npe)?;
            let is = |v: &str| swing.eq_ignore_ascii_case(v);
            if is("Stab") {
                return Ok("knife");
            }
            if is("Heavy") {
                return Ok("heavy");
            }
            if is("Throw") {
                chr.actions.set_bool("rangedWeapon", true);
                return Ok("throwing");
            }
            result = Some(match (ranged, both && two_hand) {
                (false, true) if is("Spear") => return Ok("spear"),
                (false, true) if chainsaw => return Ok("chainsaw"),
                (false, true) => "2handed",
                (false, false) => "1handed",
                (true, true) => "firearm",
                (true, false) => "handgun",
            });
        }
    }
    let result = result.unwrap_or("");
    chr.actions
        .set_bool("rangedWeapon", matches!(result, "handgun" | "firearm"));
    Ok(result)
}

/// `setVariable("Weapon", WeaponType.getWeaponType(this).getType())`: after a hand changes, and at the end of
/// IsoPlayer.load's hands.
pub(super) fn weapon_changed(s: &Rc<JavaStatics>, p: &Rc<IsoPlayerObject>) -> Result<(), Fail> {
    let (one, two) = (hand(p, true)?, hand(p, false)?);
    let v = weapon_type(s, p, one.as_ref(), two.as_ref())?;
    p.actions.set_string("Weapon", v);
    Ok(())
}

/// `characterActions.getFirst().caloriesModifier`
pub(super) fn calories_modifier(p: &IsoPlayerObject) -> Option<f32> {
    let a = first(p)?;
    let a = a.as_any().downcast_ref::<TimedActionObject>()?;
    let v = a.a.borrow().calories_modifier;
    Some(v)
}

/// The action in `characterActions`, if any (`getFirst`).
fn first(p: &IsoPlayerObject) -> Option<Rc<dyn Userdata>> {
    match p.character_actions.0.borrow().first() {
        Some(Object::Userdata(u)) => Some(u.clone()),
        _ => None,
    }
}

/// The Lua table of `characterActions.getFirst()`
pub(super) fn current_table(p: &IsoPlayerObject) -> Result<Option<TableRef>, Fail> {
    let first = first(p);
    first.map(|u| Ok(action(&u)?.table.clone())).transpose()
}

fn action(u: &Rc<dyn Userdata>) -> Result<&TimedActionObject, Fail> {
    u.as_any()
        .downcast_ref::<TimedActionObject>()
        .ok_or_else(npe)
}

/// zombie.characters.IsoPlayer.checkActionsBlockingMovement
pub(super) fn first_blocks_movement(p: &IsoPlayerObject) -> Result<bool, Fail> {
    match first(p) {
        Some(u) => Ok(action(&u)?.a.borrow().block_movement_etc),
        None => Ok(false),
    }
}

/// IsoGameCharacter.isCurrentActionAllowedWhileDraggingCorpses
pub(super) fn first_allowed_while_dragging(p: &IsoPlayerObject) -> Result<bool, Fail> {
    match first(p) {
        Some(u) => Ok(action(&u)?.a.borrow().allowed_while_dragging_corpses),
        None => Ok(false),
    }
}

/// `if (!getCharacterActions().isEmpty()) setTimedActionToRetrigger(getCharacterActions().getFirst())`
pub(super) fn retrigger_first(p: &IsoPlayerObject) {
    if let Some(u) = first(p) {
        *p.actions.retrigger.borrow_mut() = Some(u);
    }
}

/// `if (!getCharacterActions().isEmpty()) getCharacterActions().getFirst().forceStop()` (PlayerHitReactionState.enter)
pub(super) fn force_stop_first(p: &IsoPlayerObject) -> Result<(), Fail> {
    if let Some(u) = first(p) {
        action(&u)?.a.borrow_mut().force_stop = true;
    }
    Ok(())
}

/// zombie.characters.IsoGameCharacter.StopAllActionQueue
pub(super) fn stop_all_actions(thread: &mut KahluaThread, p: &IsoPlayerObject) -> Result<(), Fail> {
    stop_all(thread, p, Interrupt::Always)
}

/// InventoryItem.getWorldStaticItem, but for a flat pack
fn world_static_item(s: &Rc<JavaStatics>, item: &Rc<dyn Userdata>) -> Result<Option<String>, Fail> {
    use crate::zombie::inventory::item_picker_roll::{script_complex, script_str};
    super::container_items::with_script_and_all(s, item, |i, script, _| {
        if let Some(v) = super::item_tooltip::mod_text_of(i, "worldStaticModel") {
            return Some(v.to_string());
        }
        // tryGetWorldStaticModelByIndex
        let by_index = usize::try_from(i.model_index).ok().and_then(|at| {
            let list = script_complex(script, "worldstaticmodelsbyindex")?;
            let of = crate::java::split_char(list, ';');
            of.get(at).map(|v| crate::java::trim(v).to_string())
        });
        by_index.or_else(|| script_str(script, "worldStaticModel").map(str::to_string))
    })
}

/// zombie.core.skinnedmodel.ModelManager.DoCharacterModelEquipped, the action's part: the models `overrideHandModels` puts
/// in the hands, an item's by addEquippedModelInstance (the `_Fluid` model of a vessel over half full). NOT PORTED: an
/// ItemReplacement's mask (its item shows its static model), the smart textures (a dish's colour, dirt).
pub(super) fn hand_models(s: &Rc<JavaStatics>, p: &IsoPlayerObject) -> Result<HandModels, Fail> {
    let Some(u) = first(p) else {
        return Ok(None);
    };
    let (primary, secondary) = {
        let a = action(&u)?.a.borrow();
        if !a.override_hand_models {
            return Ok(None);
        }
        (a.primary_hand.clone(), a.secondary_hand.clone())
    };
    let model = |o: &Object| -> Result<Option<String>, Fail> {
        let item = match o {
            Object::Userdata(u) => u,
            Object::String(_) => return Ok(Some(o.java_to_string())),
            _ => return Ok(None),
        };
        let own = super::crafting::manager::static_model(s, item)?;
        let Some(own) = own.filter(|m| !crate::java::trim(m).is_empty()) else {
            return Ok(None);
        };
        let filled = super::item_place::read_item(item, |i| {
            Ok(super::fluid_container::fluid_of(i).map_or(0.0, |f| f.filled_ratio()))
        })?;
        if filled > 0.5 {
            let world = world_static_item(s, item)?;
            let fluid = format!("{}_Fluid", world.as_deref().unwrap_or("null"));
            let has = super::container_items::with_script_and_all(s, item, |_, _, scripts| {
                let base = scripts.get_module("Base")?;
                let full = scripts.resolve_model_script(base, Some(&fluid))?;
                let mut models = scripts.models.iter().flatten();
                models.find(|m| m.get_full_type() == full).map(|_| ())
            })?;
            if has.is_some() {
                return Ok(Some(fluid));
            }
        }
        Ok(Some(own))
    };
    let primary_model = model(&primary)?;
    // the same item in both hands is drawn once
    let both = match (&primary, &secondary) {
        (Object::Userdata(a), Object::Userdata(b)) => Rc::ptr_eq(a, b),
        _ => false,
    };
    let secondary_model = if both { None } else { model(&secondary)? };
    Ok(Some([primary_model, secondary_model]))
}

/// zombie.core.skinnedmodel.ModelManager.DoCharacterModelEquipped, the attached items: each one's model
/// (InventoryItem.getStaticModelException) and the attachment of its place on the body, but for those a worn item hides
/// (shouldHideModel: a holster under a jacket). NOT PORTED: the weapon parts and the smart textures.
pub(super) fn attached_models(
    s: &Rc<JavaStatics>,
    p: &IsoPlayerObject,
) -> Result<Vec<AttachedModel>, Fail> {
    use super::exposed_boot::body_location_object;
    use crate::zombie::scripting::objects::resource_location::ResourceLocation;
    let attached = p.actions.attached.borrow().clone();
    if attached.is_empty() {
        return Ok(Vec::new());
    }
    let group = s.state.attached_locations.borrow_mut().get_group("Human")?;
    let body = s.state.body_locations.borrow_mut().get_group("Human")?;
    let mut worn: Vec<ResourceLocation> = Vec::new();
    worn.extend(
        p.player
            .borrow()
            .worn_items
            .iter()
            .map(|(at, _)| at.clone()),
    );
    worn.extend(p.away.borrow().worn.iter().map(|(at, _)| at.clone()));
    let mut out = Vec::new();
    for (location, item) in attached {
        let model = if super::container_search::item_has_tag(s, &item, "base:useworldstaticmodel")?
        {
            world_static_item(s, &item)?
        } else {
            super::crafting::manager::static_model(s, &item)?
        };
        let Some(model) = model.filter(|m| !crate::java::trim(m).is_empty()) else {
            continue;
        };
        let at = group.get_location(&location).ok_or_else(npe)?;
        let at = at.attachment_name.borrow().clone();
        let at = at.ok_or_else(npe)?;
        let place = ResourceLocation::of(&at).map_err(|_| npe())?;
        let place = body_location_object(s, &place);
        let mut hidden = false;
        if body.get_location(&place).is_some() {
            for w in &worn {
                let w = body_location_object(s, w);
                hidden |= body.get_location(&w).is_some() && body.is_hide_model(&w, &place)?;
            }
        }
        if !hidden {
            out.push((model, at));
        }
    }
    Ok(out)
}

/// What makes the character drop the action in hand.
#[derive(Clone, Copy)]
enum Interrupt {
    Always,
    Running,
    Aiming,
    Walking,
}

/// zombie.characters.IsoGameCharacter.StopAllActionQueue, StopAllActionQueueRunning, ...Aiming and ...Walking
fn stop_all(thread: &mut KahluaThread, p: &IsoPlayerObject, why: Interrupt) -> Result<(), Fail> {
    let Some(u) = first(p) else {
        return Ok(());
    };
    let act = action(&u)?;
    let (stops, started) = {
        let a = act.a.borrow();
        let stops = match why {
            Interrupt::Always => true,
            Interrupt::Running => a.stop_on_run,
            Interrupt::Aiming => a.stop_on_aim,
            Interrupt::Walking => a.stop_on_walk,
        };
        (stops, a.started)
    };
    if stops {
        if started {
            act.stop(thread)?;
        } else if !matches!(why, Interrupt::Aiming) {
            act.call(thread, "interruptWaitToStart")?;
        }
        p.character_actions.0.borrow_mut().clear();
    }
    Ok(())
}

/// zombie.characters.IsoGameCharacter.update, the part that runs the first of `characterActions` (single player).
fn update_actions(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    p: &IsoPlayerObject,
) -> Result<(), Fail> {
    let Some(u) = first(p) else {
        return Ok(());
    };
    let act = action(&u)?;
    let again = p.actions.retrigger.borrow().clone();
    if again.is_some_and(|r| Rc::ptr_eq(&r, &u)) {
        *p.actions.retrigger.borrow_mut() = None;
    }
    let finished = || act.a.borrow().finished();
    let force_complete = || act.a.borrow().force_complete;
    let force_stop = || act.a.borrow().force_stop;
    let started = || act.a.borrow().started;
    let mut valid = act.valid(thread)?;
    if valid && !started() {
        act.wait_to_start(thread)?;
    } else if valid && !finished() && !force_complete() && !force_stop() {
        act.update(s, thread)?;
    }
    if !valid || finished() || force_complete() || force_stop() {
        if finished() || force_complete() {
            act.perform(thread)?;
            act.call(thread, "complete")?;
            valid = true;
        }
        let looped = act.a.borrow().loop_action;
        if (finished() || force_complete()) && !looped || force_stop() || !valid {
            if started() && (force_stop() || !valid) {
                act.stop(thread)?;
            }
            let mut all = p.character_actions.0.borrow_mut();
            let at = all
                .iter()
                .position(|o| matches!(o, Object::Userdata(x) if Rc::ptr_eq(x, &u)));
            if let Some(at) = at {
                all.remove(at);
            }
        }
        act.a.borrow_mut().force_complete = false;
    }
    Ok(())
}

/// zombie.characters.CharacterTimedActions.LuaTimedActionNew.OnAnimEvent of the first action, as
/// IsoGameCharacter.OnAnimEvent passes it on.
pub(super) fn on_anim_event(
    thread: &mut KahluaThread,
    p: &IsoPlayerObject,
    name: &str,
    parameter: &str,
) -> Result<(), Fail> {
    let Some(u) = first(p) else {
        return Ok(());
    };
    let act = action(&u)?;
    let f = act.lua("animEvent")?;
    if f.is_nil() {
        return Ok(());
    }
    let args = [
        Object::Table(act.table.clone()),
        Object::str(name),
        Object::str(parameter),
    ];
    call_void(thread, &f, &args)
}

impl MenuSession {
    /// The timed action of players[0] in IsoWorld.update: IsoPlayer.update drops it when the character walks or runs,
    /// then IsoGameCharacter.update runs it. (The rest of the player's update is the simulated player's.) The
    /// original also needs `currentSpeed > 0`: here it is `isPlayerMoving`.
    pub(super) fn update_character_actions(&mut self) -> Result<(), String> {
        let Some(p) = self.world_load.player0.clone() else {
            return Ok(());
        };
        self.update_fitness();
        let s = self.lm.statics.clone();
        let thread = &mut self.lm.thread;
        super::exposed_xp::update_moving(&s, thread, &p)
            .map_err(|e| format!("the player's movement: {e:?}"))?;
        if p.is_aiming.get() {
            stop_all(thread, &p, Interrupt::Aiming)
                .map_err(|e| format!("StopAllActionQueueAiming: {e:?}"))?;
        }
        // the update of the medicines' effects of someone asleep
        if p.player.borrow().character.asleep {
            stop_all(thread, &p, Interrupt::Always)
                .map_err(|e| format!("StopAllActionQueue: {e:?}"))?;
        }
        let (moving, running, sprinting) = p.motion.get();
        let r = if moving && (running || sprinting) {
            stop_all(thread, &p, Interrupt::Running)
        } else if moving {
            stop_all(thread, &p, Interrupt::Walking)
        } else {
            Ok(())
        };
        r.and_then(|()| update_actions(&s, thread, &p))
            .map_err(|e| format!("IsoGameCharacter.update characterActions: {e:?}"))
    }
}

/// Runs `$body` with the receiver action.
macro_rules! act {
    ($cf:expr, $a:ident, $body:expr) => {{
        let u = this::<TimedActionObject>($cf)?;
        let $a = action(&u)?;
        // named, so that a borrow in the body ends before `u`
        let v = $body;
        v
    }};
}

/// A getter of BaseAction.
macro_rules! get {
    ($ret:ident, $f:expr) => {
        |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = act!(cf, t, $f(&*t.a.borrow()));
            $ret(cf, v)
        }
    };
}

/// A setter of one BaseAction field.
macro_rules! set {
    ($arg:ident, $field:ident) => {
        |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = $arg(cf, 1)?;
            act!(cf, t, t.a.borrow_mut().$field = v);
            Ok(0)
        }
    };
}

/// One step of the action, as the character's update calls it.
macro_rules! step {
    ($name:ident) => {
        |_, thread, cf, n| {
            want_args(n, true, 0)?;
            act!(cf, t, t.$name(thread))?;
            Ok(0)
        }
    };
}

/// An `InventoryItem` or String argument (setOverrideHandModelsObject casts; anything else is null).
fn hand_model(cf: &FrameRef, i: i32) -> Object {
    match cf.get(i) {
        Object::Userdata(_) if item_arg(cf, i).is_ok() => cf.get(i),
        Object::String(v)
            if !crate::java::trim(&Object::String(v.clone()).java_to_string()).is_empty() =>
        {
            Object::String(v)
        }
        _ => Object::Nil,
    }
}

fn override_method(cf: &FrameRef, n: i32, optional_reset: bool) -> super::exposer::Ret {
    if !(optional_reset && n == 3) {
        want_args(n, true, 3)?;
        bool_arg(cf, 3)?;
    }
    act!(
        cf,
        t,
        t.override_hands(hand_model(cf, 1), hand_model(cf, 2))
    );
    Ok(0)
}

fn action_method(name: &str) -> Option<Imp> {
    Some(match name {
        "forceStop" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            act!(cf, t, t.a.borrow_mut().force_stop = true);
            Ok(0)
        },
        "forceComplete" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            act!(cf, t, t.a.borrow_mut().force_complete = true);
            Ok(0)
        },
        "isForceComplete" => get!(ret_bool, |a: &BaseAction| a.force_complete),
        "hasStalled" => get!(ret_bool, BaseAction::has_stalled),
        "getJobDelta" => get!(ret_float, |a: &BaseAction| a.delta),
        // BaseAction.setJobDelta: the time that goes with it too
        "setJobDelta" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            act!(cf, t, {
                let mut a = t.a.borrow_mut();
                a.current_time = a.max_time as f32 * v;
                a.delta = v;
            });
            Ok(0)
        },
        "resetJobDelta" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            act!(cf, t, {
                let mut a = t.a.borrow_mut();
                a.delta = 0.0;
                a.current_time = 0.0;
            });
            Ok(0)
        },
        "reset" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            act!(cf, t, {
                let mut a = t.a.borrow_mut();
                a.current_time = 0.0;
                a.force_complete = false;
                a.force_stop = false;
            });
            Ok(0)
        },
        "setWaitForFinished" => set!(bool_arg, wait_for_finished),
        "getCurrentTime" => get!(ret_float, |a: &BaseAction| a.current_time),
        // LuaTimedActionNew.setCurrentTime: PZMath.clamp(time, 0, maxTime)
        "setCurrentTime" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            act!(cf, t, {
                let mut a = t.a.borrow_mut();
                a.current_time =
                    crate::zombie::core::math::pz_math::clamp(v, 0.0, a.max_time as f32);
            });
            Ok(0)
        },
        "getTime" => get!(ret_int, |a: &BaseAction| a.max_time),
        "setTime" => set!(int_arg, max_time),
        "isStarted" => get!(ret_bool, |a: &BaseAction| a.started),
        "finished" => get!(ret_bool, BaseAction::finished),
        "setUseProgressBar" => set!(bool_arg, use_progress_bar),
        "setBlockMovementEtc" => set!(bool_arg, block_movement_etc),
        "setPathfinding" => set!(bool_arg, pathfinding),
        "isPathfinding" => get!(ret_bool, |a: &BaseAction| a.pathfinding),
        "setAllowedWhileDraggingCorpses" => set!(bool_arg, allowed_while_dragging_corpses),
        "isAllowedWhileDraggingCorpses" => {
            get!(ret_bool, |a: &BaseAction| a.allowed_while_dragging_corpses)
        }
        "setOverrideAnimation" => set!(bool_arg, override_animation),
        "setLoopedAction" => set!(bool_arg, loop_action),
        "valid" => |_, thread, cf, n| {
            want_args(n, true, 0)?;
            let v = act!(cf, t, t.valid(thread))?;
            ret_bool(cf, v)
        },
        "waitToStart" => step!(wait_to_start),
        "start" => step!(start),
        "stop" => step!(stop),
        "perform" => step!(perform),
        "update" => |s, thread, cf, n| {
            want_args(n, true, 0)?;
            act!(cf, t, t.update(s, thread))?;
            Ok(0)
        },
        // LuaTimedActionNew.complete / interruptWaitToStart: the Lua function only
        "complete" => |_, thread, cf, n| {
            want_args(n, true, 0)?;
            act!(cf, t, t.call(thread, "complete"))?;
            Ok(0)
        },
        "interruptWaitToStart" => |_, thread, cf, n| {
            want_args(n, true, 0)?;
            act!(cf, t, t.call(thread, "interruptWaitToStart"))?;
            Ok(0)
        },
        "stopTimedActionAnim" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            act!(cf, t, t.stop_anim())?;
            Ok(0)
        },
        "getTable" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let t = act!(cf, t, t.table.clone());
            ret(cf, Object::Table(t))
        },
        // LuaTimedActionNew.getMetaType: the metatable's `Type`
        "getMetaType" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let meta = act!(cf, t, t.table.borrow().metatable.clone());
            match meta {
                None => ret_str(cf, Some("")),
                Some(m) => {
                    let v = KahluaTableImpl::rawget(&m, &Object::str("Type")).map_err(Fail::Lua)?;
                    ret(cf, v)
                }
            }
        },
        "getName" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, Some("timedActionPathfind"))
        },
        "setCustomRemoteTimedActionSync" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            act!(cf, t, t.custom_remote_sync.set(v));
            Ok(0)
        },
        // BaseAction.setActionAnim(CharacterActionAnims | String)
        "setActionAnim" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let node = match cf.get(1) {
                Object::Userdata(u) => u
                    .as_any()
                    .downcast_ref::<JavaEnum>()
                    .map(|e| e.name.to_string())
                    .ok_or_else(|| type_error("String", &Object::Userdata(u.clone())))?,
                _ => string_arg_nn(cf, 1)?,
            };
            act!(cf, t, {
                t.set_anim_variable("PerformingAction", &node)?;
                t.chr()?.actions.set_bool("IsPerformingAnAction", true);
            });
            Ok(0)
        },
        "setAnimVariable" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let key = string_arg_nn(cf, 1)?;
            let value = match cf.get(2) {
                Object::Boolean(b) => b.to_string(),
                _ => string_arg(cf, 2)?.ok_or_else(|| not_ported("setAnimVariable to null"))?,
            };
            act!(cf, t, t.set_anim_variable(&key, &value))?;
            Ok(0)
        },
        "setOverrideHandModels" => |_, _, cf, n| {
            for i in 1..n.min(3) {
                item_or_nil(cf, i)?;
            }
            override_method(cf, n, true)
        },
        "setOverrideHandModelsString" => |_, _, cf, n| {
            for i in 1..n.min(3) {
                string_arg(cf, i)?;
            }
            override_method(cf, n, true)
        },
        "setOverrideHandModelsObject" => |_, _, cf, n| override_method(cf, n, false),
        "getPrimaryHandItem" => |_, _, cf, n| hand_field(cf, n, true, false),
        "getSecondaryHandItem" => |_, _, cf, n| hand_field(cf, n, false, false),
        "getPrimaryHandMdl" => |_, _, cf, n| hand_field(cf, n, true, true),
        "getSecondaryHandMdl" => |_, _, cf, n| hand_field(cf, n, false, true),
        // BaseAction.overrideWeaponType / restoreWeaponType: the `Weapon` variable from the action's or the
        // character's hands
        "overrideWeaponType" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            act!(cf, t, {
                let of = |o: &Object| match o {
                    Object::Userdata(u) => Some(u.clone()),
                    _ => None,
                };
                let (one, two) = {
                    let a = t.a.borrow();
                    (of(&a.primary_hand), of(&a.secondary_hand))
                };
                let chr = t.chr()?;
                let v = weapon_type(s, &chr, one.as_ref(), two.as_ref())?;
                chr.actions.set_string("Weapon", v);
            });
            Ok(0)
        },
        "restoreWeaponType" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            act!(cf, t, {
                weapon_changed(s, &t.chr()?)?;
            });
            Ok(0)
        },
        _ => return None,
    })
}

/// BaseAction.getPrimaryHandItem / getPrimaryHandMdl and the secondary ones: the overriding item, or model name.
fn hand_field(cf: &FrameRef, n: i32, primary: bool, model: bool) -> super::exposer::Ret {
    want_args(n, true, 0)?;
    let v = act!(cf, t, {
        let a = t.a.borrow();
        if primary {
            a.primary_hand.clone()
        } else {
            a.secondary_hand.clone()
        }
    });
    let is_model = matches!(v, Object::String(_));
    ret(cf, if is_model == model { v } else { Object::Nil })
}

/// The player whose field a PartObject of `class` is.
fn part_owner(cf: &FrameRef, class: &str) -> Result<Rc<IsoPlayerObject>, Fail> {
    super::exposed_character::owner(cf, class)
}

/// A long sound handle (a Lua number).
fn handle(cf: &FrameRef, i: i32) -> Result<i64, Fail> {
    match cf.get(i) {
        Object::Number(v) => Ok(v as i64),
        Object::Nil => Err(npe()),
        o => Err(type_error("long", &o)),
    }
}

/// `getEmitter().playSound(file)` of the character: the CharacterSoundEmitter of a client with sound, else
/// zombie.characters.DummyCharacterSoundEmitter.playSound: `Rand.Next(Integer.MAX_VALUE)`, kept with the file.
pub(super) fn play_sound(
    s: &Rc<JavaStatics>,
    p: &IsoPlayerObject,
    file: String,
) -> Result<i64, Fail> {
    let audio = s.state.audio.borrow().clone();
    if let Some(a) = audio {
        return Ok(a.play_player(&file));
    }
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let id = i64::from(client.rand_standard.borrow_mut().next(i32::MAX));
    p.actions.sounds.borrow_mut().insert(id, file);
    Ok(id)
}

fn emitter_method(name: &str) -> Option<Imp> {
    Some(match name {
        "playSound" => |s, _, cf, n| {
            // playSound(file[, proxy]): the proxy is not used
            if n != 3 {
                want_args(n, true, 1)?;
            }
            let id = play_sound(
                s,
                &*part_owner(cf, EMITTER)?,
                string_arg(cf, 1)?.unwrap_or_default(),
            )?;
            ret(cf, Object::Number(id as f64))
        },
        "playVocals" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            string_arg(cf, 1)?;
            ret_int(cf, 0)
        },
        "stopSound" | "stopSoundDelayRelease" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let (p, id) = (part_owner(cf, EMITTER)?, handle(cf, 1)?);
            p.actions.sounds.borrow_mut().remove(&id);
            ret_int(cf, 0)
        },
        "stopSoundLocal" | "stopOrTriggerSoundLocal" | "stopOrTriggerSound" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let (p, id) = (part_owner(cf, EMITTER)?, handle(cf, 1)?);
            p.actions.sounds.borrow_mut().remove(&id);
            Ok(0)
        },
        "stopAll" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            part_owner(cf, EMITTER)?.actions.sounds.borrow_mut().clear();
            Ok(0)
        },
        "isClear" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = part_owner(cf, EMITTER)?.actions.sounds.borrow().is_empty();
            ret_bool(cf, v)
        },
        // isPlaying(long | String)
        "isPlaying" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let p = part_owner(cf, EMITTER)?;
            let v = match cf.get(1) {
                Object::String(_) => {
                    let alias = string_arg_nn(cf, 1)?;
                    p.actions.sounds.borrow().values().any(|f| *f == alias)
                }
                _ => p.actions.sounds.borrow().contains_key(&handle(cf, 1)?),
            };
            ret_bool(cf, v)
        },
        "setVolume" | "setPitch" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            handle(cf, 1)?;
            float_arg(cf, 2)?;
            Ok(0)
        },
        _ => return None,
    })
}

fn moodles_method(name: &str) -> Option<Imp> {
    Some(match name {
        // Moodles.getMoodleLevel(MoodleType)
        "getMoodleLevel" => |_, _, cf, n| {
            use crate::zombie::scripting::objects::moodle_type::ALL_MOODLE_TYPES;
            want_args(n, true, 1)?;
            let p = part_owner(cf, MOODLES)?;
            let id = super::exposed_inventory_item::registry_arg(
                cf,
                1,
                "zombie.scripting.objects.MoodleType",
            )?;
            let t = ALL_MOODLE_TYPES
                .iter()
                .find(|t| format!("{t:?}") == id)
                .ok_or_else(npe)?;
            let v = p
                .moodles
                .borrow()
                .as_ref()
                .map_or(0, |m| m.get_moodle_level(*t));
            ret_int(cf, v)
        },
        _ => return None,
    })
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        CLASS => action_method(name),
        EMITTER => emitter_method(name),
        MOODLES => moodles_method(name),
        _ => None,
    }
}

/// ConstructorCaller throws what the constructor throws (a method's exception only gives no result).
fn thrown(e: Fail) -> Fail {
    match e {
        Fail::Java(t) => Fail::Lua(t),
        e => e,
    }
}

pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        (CLASS, "new") => |_, _, cf, n| {
            want_args(n, false, 2)?;
            let table = table_arg(cf, 0)?.ok_or_else(|| thrown(npe()))?;
            let chr = character_arg(cf, 1).map_err(thrown)?;
            let action = TimedActionObject::new(table, &chr).map_err(thrown)?;
            ret(cf, ud(action))
        },
        ("zombie.scripting.logic.RecipeCodeOnEat", _) => return super::eat::on_eat_method(name),
        _ => return None,
    })
}

fn player(cf: &FrameRef) -> Result<Rc<IsoPlayerObject>, Fail> {
    character_arg(cf, 0)
}

/// An IsoGameCharacter argument: the session's player.
pub(super) fn character_arg(cf: &FrameRef, i: i32) -> Result<Rc<IsoPlayerObject>, Fail> {
    match cf.get(i) {
        Object::Userdata(u) => u
            .as_any()
            .downcast_ref::<IsoPlayerObject>()
            .and_then(|p| p.inventory.owner.upgrade())
            .ok_or_else(|| type_error("IsoGameCharacter", &cf.get(i))),
        _ => Err(npe()),
    }
}

macro_rules! stop_queue {
    ($why:expr) => {
        |_, thread, cf, n| {
            want_args(n, true, 0)?;
            stop_all(thread, &*player(cf)?, $why)?;
            Ok(0)
        }
    };
}

/// The IsoPlayer methods the timed actions call.
pub(super) fn player_method(name: &str) -> Option<Imp> {
    macro_rules! effect {
        (|$p:ident| $v:expr) => {
            |_, _, cf, n| {
                want_args(n, true, 0)?;
                let v = {
                    let u = player(cf)?;
                    let $p = u.player.borrow();
                    $v
                };
                ret_float(cf, v)
            }
        };
    }
    Some(match name {
        // IsoGameCharacter.StartAction: the queue is this action, started when it is valid and does not wait
        "StartAction" => |_, thread, cf, n| {
            want_args(n, true, 1)?;
            let p = player(cf)?;
            let Object::Userdata(u) = cf.get(1) else {
                return Err(npe());
            };
            let act = action(&u)?;
            *p.character_actions.0.borrow_mut() = vec![Object::Userdata(u.clone())];
            if act.valid(thread)? {
                act.wait_to_start(thread)?;
            }
            Ok(0)
        },
        "StopAllActionQueue" => stop_queue!(Interrupt::Always),
        "StopAllActionQueueRunning" => stop_queue!(Interrupt::Running),
        "StopAllActionQueueAiming" => stop_queue!(Interrupt::Aiming),
        "StopAllActionQueueWalking" => stop_queue!(Interrupt::Walking),
        // IsoGameCharacter.hasTimedActions
        "hasTimedActions" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let p = player(cf)?;
            let v = first(&p).is_some()
                || variable(&p, "IsPerformingAnAction", |v| v.get_value_bool()).unwrap_or(false);
            ret_bool(cf, v)
        },
        "getTimedActionToRetrigger" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = player(cf)?.actions.retrigger.borrow().clone();
            ret(cf, v.map_or(Object::Nil, Object::Userdata))
        },
        "setTimedActionToRetrigger" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = match cf.get(1) {
                Object::Nil => None,
                Object::Userdata(u) if u.as_any().is::<TimedActionObject>() => Some(u),
                o => return Err(type_error("LuaTimedActionNew", &o)),
            };
            *player(cf)?.actions.retrigger.borrow_mut() = v;
            Ok(0)
        },
        // IsoGameCharacter.isTimedActionInstant: a debug or server role's cheat
        "isTimedActionInstant" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player(cf)?;
            ret_bool(cf, false)
        },
        // IsoPlayer.getTimedActionTimeModifier: the thermoregulator's, 1 without one
        "getTimedActionTimeModifier" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let p = player(cf)?;
            let v = p
                .player
                .borrow()
                .character
                .body_damage
                .thermoregulator
                .as_ref()
                .map_or(1.0, |t| t.get_timed_action_time_modifier());
            ret_float(cf, v)
        },
        "isFarming" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = player(cf)?.actions.farming.get();
            ret_bool(cf, v)
        },
        "setIsFarming" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            player(cf)?.actions.farming.set(bool_arg(cf, 1)?);
            Ok(0)
        },
        "getMoodles" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            super::exposed_character::part(cf, &*player(cf)?, MOODLES)
        },
        // IsoGameCharacter.getEmitter: the DummyCharacterSoundEmitter of a client without sound
        "getEmitter" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let class = if s.state.audio.borrow().is_some() {
                super::sound_host::CHARACTER_EMITTER
            } else {
                EMITTER
            };
            super::exposed_character::part(cf, &*player(cf)?, class)
        },
        // IsoGameCharacter.playSound: getEmitter().playSound(file)
        "playSound" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let id = play_sound(s, &*player(cf)?, string_arg(cf, 1)?.unwrap_or_default())?;
            ret(cf, Object::Number(id as f64))
        },
        "stopOrTriggerSound" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let (p, id) = (player(cf)?, handle(cf, 1)?);
            if let Some(a) = s.state.audio.borrow().as_ref() {
                let system = &mut a.system.borrow_mut();
                a.player
                    .borrow()
                    .emitter
                    .each(system, |e, core| e.stop_or_trigger_sound(core, id));
                return Ok(0);
            }
            p.actions.sounds.borrow_mut().remove(&id);
            Ok(0)
        },
        // IsoPlayer.playerVoiceSound: BaseCharacterSoundEmitter.playVocals, silent here (0)
        "playerVoiceSound" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            player(cf)?;
            string_arg(cf, 1)?;
            ret_int(cf, 0)
        },
        // IsoGameCharacter.getClothingItem_Back: getWornItem(ItemBodyLocation.BACK)
        "getClothingItem_Back" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let back = crate::zombie::scripting::objects::resource_location::ResourceLocation::of(
                "base:back",
            )
            .map_err(|_| npe())?;
            let v = super::item_wear::worn_at(&player(cf)?, Some(&back))?;
            ret(cf, v.map_or(Object::Nil, Object::Userdata))
        },
        "getAttachedItem" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let (p, at) = (player(cf)?, string_arg_nn(cf, 1)?);
            let group = s.state.attached_locations.borrow_mut().get_group("Human")?;
            group.check_valid(&at)?;
            let all = p.actions.attached.borrow();
            let v = all.iter().find(|(l, _)| *l == at).map(|(_, i)| i.clone());
            ret(cf, v.map_or(Object::Nil, Object::Userdata))
        },
        "setAttachedItem" => |s, thread, cf, n| {
            want_args(n, true, 2)?;
            let (p, at) = (player(cf)?, string_arg_nn(cf, 1)?);
            set_attached(s, thread, &p, &at, item_or_nil(cf, 2)?)?;
            Ok(0)
        },
        // IsoGameCharacter.removeAttachedItem: setAttachedItem(its location, null)
        "removeAttachedItem" => |s, thread, cf, n| {
            want_args(n, true, 1)?;
            let p = player(cf)?;
            if let Some(item) = item_or_nil(cf, 1)? {
                let at = {
                    let all = p.actions.attached.borrow();
                    let found = all.iter().find(|(_, x)| Rc::ptr_eq(x, &item));
                    found.map(|(l, _)| l.clone())
                };
                if let Some(at) = at {
                    set_attached(s, thread, &p, &at, None)?;
                }
            }
            Ok(0)
        },
        "isAttachedItem" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let (p, item) = (player(cf)?, item_or_nil(cf, 1)?);
            let all = p.actions.attached.borrow();
            let v = item.is_some_and(|i| all.iter().any(|(_, x)| Rc::ptr_eq(x, &i)));
            ret_bool(cf, v)
        },
        // IsoGameCharacter.setVariable(String, String | boolean | float)
        "setVariable" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let (p, key) = (player(cf)?, string_arg_nn(cf, 1)?);
            match cf.get(2) {
                Object::Boolean(b) => p.actions.set_bool(&key, b),
                Object::Number(v) => {
                    let (pool, source) = &mut *p.actions.variables.borrow_mut();
                    source.set_variable_float(pool, &key, v as f32);
                }
                _ => p.actions.set_string(&key, &string_arg_nn(cf, 2)?),
            }
            Ok(0)
        },
        "clearVariable" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let (p, key) = (player(cf)?, string_arg_nn(cf, 1)?);
            p.actions.variables.borrow_mut().1.clear_variable(&key);
            Ok(0)
        },
        // IAnimationVariableSource.getVariableString / getVariableBoolean (over the variables that were set)
        "getVariableString" | "GetVariable" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = variable(&*player(cf)?, &string_arg_nn(cf, 1)?, |v| {
                v.get_value_string()
            });
            match v {
                Some(v) => ret_str(cf, v.as_deref()),
                None => ret_str(cf, Some("")),
            }
        },
        "getVariableBoolean" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = variable(&*player(cf)?, &string_arg_nn(cf, 1)?, |v| {
                v.get_value_bool()
            });
            ret_bool(cf, v.unwrap_or(false))
        },
        // IsoGameCharacter.reportEvent and resetModel: the action context and the model are the world scene's,
        // NOT PORTED here
        // IsoGameCharacter.Eat(item[, percentage[, useUtensil]])
        "Eat" => |s, thread, cf, n| {
            if n != 2 && n != 3 {
                want_args(n, true, 3)?;
            }
            let p = player(cf)?;
            let percentage = if n > 2 { float_arg(cf, 2)? } else { 1.0 };
            let utensil = n > 3 && bool_arg(cf, 3)?;
            if cf.get(1).is_nil() {
                return ret_bool(cf, false);
            }
            let v = super::eat::eat(s, thread, &p, &item_arg(cf, 1)?, percentage, utensil)?;
            ret_bool(cf, v)
        },
        // IsoGameCharacter.DrinkFluid(InventoryItem or FluidContainer[, percentage[, useUtensil]]); without a
        // percentage only an item
        "DrinkFluid" => |s, _, cf, n| {
            if n != 2 && n != 3 {
                want_args(n, true, 3)?;
            }
            let p = player(cf)?;
            let percentage = if n > 2 { float_arg(cf, 2)? } else { 1.0 };
            if n > 3 {
                bool_arg(cf, 3)?;
            }
            let Object::Userdata(of) = cf.get(1) else {
                return Err(npe());
            };
            let of = super::fluid_container::item_of_container(&of).unwrap_or(of);
            let v = super::drink::drink_fluid(s, &p, &of, percentage)?;
            ret_bool(cf, v)
        },
        "getBetaEffect" => effect!(|p| p.character.beta_effect),
        "getBetaDelta" => effect!(|p| p.character.beta_delta),
        "getDepressEffect" => effect!(|p| p.character.depress_effect),
        "getPainEffect" => effect!(|p| p.character.pain_effect),
        "getPainDelta" => effect!(|p| p.character.pain_delta),
        "getSleepingTabletDelta" => effect!(|p| p.character.sleeping_tablet_delta),
        "getReduceInfectionPower" => effect!(|p| p.character.reduce_infection_power),
        "getTimeSinceLastSmoke" => effect!(|p| p.character.time_since_last_smoke),
        "getDepressDelta" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = player(cf)?.actions.depress_delta.get();
            ret_float(cf, v)
        },
        "getSleepingPillsTaken" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = player(cf)?.player.borrow().sleeping_pills.taken;
            ret_int(cf, v)
        },
        "reportEvent" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let p = player(cf)?;
            match string_arg(cf, 1)? {
                Some(e) if e.eq_ignore_ascii_case("EventFitness") => {
                    p.actions.exercise_start.set(true);
                }
                Some(e) => p.actions.reported.borrow_mut().push(e),
                None => {}
            }
            Ok(0)
        },
        // IsoGameCharacter.playEmote
        "playEmote" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let p = player(cf)?;
            play_emote(&p, string_arg(cf, 1)?.as_deref());
            Ok(0)
        },
        // IsoGameCharacter.sitOnGround: the simulated player's state gives it to the variable `sitonground`. isSitting is
        // that or sitting on furniture, which is NOT PORTED
        "isSitOnGround" | "isSitting" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = variable(&*player(cf)?, "sitonground", |v| v.get_value_bool());
            ret_bool(cf, v.unwrap_or(false))
        },
        "resetModel" | "resetModelNextFrame" | "resetEquippedHandsModels" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player(cf)?;
            Ok(0)
        },
        _ => return None,
    })
}

/// zombie.characters.IsoGameCharacter.setAttachedItem over AttachedItems.setItem
fn set_attached(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    p: &Rc<IsoPlayerObject>,
    location: &str,
    item: Option<Rc<dyn Userdata>>,
) -> Result<(), Fail> {
    let group = s.state.attached_locations.borrow_mut().get_group("Human")?;
    group.check_valid(location)?;
    {
        let mut all = p.actions.attached.borrow_mut();
        if let Some(i) = all.iter().position(|(at, _)| at == location) {
            all.remove(i);
        }
        if let Some(item) = item {
            if let Some(i) = all.iter().position(|(_, x)| Rc::ptr_eq(x, &item)) {
                all.remove(i);
            }
            let order = group.index_of(location);
            let after = all.iter().position(|(at, _)| group.index_of(at) > order);
            let at = after.unwrap_or(all.len());
            all.insert(at, (location.to_string(), item));
        }
    }
    let env = s.env.upgrade().ok_or_else(npe)?;
    let player = super::exposed_player::object(p);
    s.events
        .trigger_event("OnClothingUpdated", &env, thread, &[player])
        .map(drop)
        .map_err(Fail::Lua)
}

fn item_or_nil(cf: &FrameRef, i: i32) -> Result<Option<Rc<dyn Userdata>>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        _ => item_arg(cf, i).map(Some),
    }
}

/// The LuaManager.GlobalObject functions of the actions: the sends do nothing outside a server.
pub(super) fn global(name: &str) -> Option<Imp> {
    Some(match name {
        // LuaManager.GlobalObject.removeItemTransaction: only a client has transactions
        "removeItemTransaction"
        | "sendEquip"
        | "syncItemActivated"
        | "sendRemoveItemFromContainer"
        | "syncHandWeaponFields"
        | "sendHumanVisual"
        | "syncVisuals"
        | "syncClothingFields"
        | "sendSyncPlayerFields"
        | "sendRemoveItemsFromContainer"
        | "sendAddItemsToContainer"
        | "sendReplaceItemInContainer"
        | "emulateAnimEvent"
        | "emulateAnimEventOnce"
        | "sendServerCommand"
        | "sendServerCommandV"
        | "sendClothing"
        | "sendDamage"
        | "syncItemFields"
        | "syncItemModData"
        | "sendAddItemToContainer" => |_, _, _, _| Ok(0),
        // StringUtils.moduleDotType
        "moduleDotType" => |_, _, cf, _| {
            let module = string_arg(cf, 0)?.unwrap_or_else(|| "null".into());
            let of = string_arg(cf, 1)?;
            let v =
                crate::zombie::inventory::runtime::item::module_dot_type(&module, of.as_deref());
            ret_str(cf, v.as_deref())
        },
        _ => return None,
    })
}

pub(super) fn variable<R>(
    p: &IsoPlayerObject,
    key: &str,
    f: impl FnOnce(&crate::zombie::core::skinnedmodel::advancedanimation::animation_variable_source::AnimationVariableSlot) -> R,
) -> Option<R> {
    p.actions.variables.borrow().1.get_variable(key).map(f)
}
/// zombie.characters.IsoGameCharacter.playEmote: the variables `emote` and `EmotePlaying`, then `EventEmote`
pub(super) fn play_emote(p: &IsoPlayerObject, emote: Option<&str>) {
    match emote {
        Some(emote) => p.actions.set_string("emote", emote),
        None => p.actions.clear("emote"),
    }
    p.actions.set_bool("EmotePlaying", true);
    p.actions.reported.borrow_mut().push("EventEmote".into());
}

/// BaseAction.isPathfinding of a timed action's Lua value
pub(super) fn is_pathfinding(u: &Rc<dyn Userdata>) -> bool {
    let t = u.as_any().downcast_ref::<TimedActionObject>();
    t.is_some_and(|t| t.a.borrow().pathfinding)
}

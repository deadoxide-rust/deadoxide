//! What zombie.ai.states.FitnessState and the exercise's Lua action (ISFitnessAction) share through the character's
//! animation variables. The port has two sides of the one IsoPlayer: the simulated player plays the state
//! (`player_controller`), the menu session runs the Lua action (`lua::exercise`); once per frame each gives the other
//! what it changed.
use crate::zombie::core::skinnedmodel::advancedanimation::animation_variable_source::SlotValue;
use crate::zombie::iso::iso_directions::IsoDirections;
use std::collections::BTreeMap;

/// The variables the fitness state, its animation nodes and the action read and write.
pub const VARIABLES: [&str; 7] = [
    "ExerciseType",
    "ExerciseHand",
    "ExerciseStarted",
    "ExerciseEnded",
    "FitnessFinished",
    "FitnessSpeed",
    "FitnessStruggle",
];

/// Variables set (`Some`) or cleared (`None`).
pub type VariableChanges = Vec<(&'static str, Option<SlotValue>)>;

/// `overrideHandModels` of the first timed action: the model scripts in the primary and secondary hand; `None` when the
/// hands show what they hold.
pub type HandModels = Option<[Option<String>; 2]>;

/// An item attached to the body (the weapon on the back, the hammer on the belt): its model script and the name of the
/// body's attachment.
pub type AttachedModel = (String, String);

/// The furniture the player sits down on, as the simulated body needs it (PlayerSitOnFurnitureState).
#[derive(Clone, Debug, PartialEq)]
pub struct Seat {
    pub square: (i32, i32, i32),
    /// SeatingManager.getAdjacentPosition: where the body is put before it sits
    pub at: Option<[f32; 2]>,
    /// sitOnFurnitureDirection
    pub direction: IsoDirections,
    /// `getTranslation(...).z / 2.44949`, over the square's level
    pub height: f32,
    /// the property `SeatMaterial`: the ending of its sounds
    pub material: String,
}

/// What the session's Lua did in a frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExerciseRequest {
    pub set: VariableChanges,
    /// `reportEvent("EventFitness")`
    pub start: bool,
    /// `reportEvent` of the others: `EventSitOnGround`, `EventEmote`
    pub reported: Vec<String>,
    /// The other variables Lua and the timed actions changed (`PerformingAction`, `IsPerformingAnAction`,
    /// `LootPosition`...), by their lower-case name: the animation of eating, reading, searching.
    pub others: Vec<(String, SlotValue)>,
    /// The models in the hands, when they changed: the food, the book, the dumbbell
    pub hands: Option<HandModels>,
    /// The models on the body, when they changed
    pub attached: Option<Vec<AttachedModel>>,
    /// with `EventSitOnFurniture`
    pub seat: Option<Seat>,
}

/// What the simulated player's animation did in a frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExerciseNews {
    pub set: VariableChanges,
    /// the animation events while the session has a timed action's animation or an exercise, with their parameters
    pub events: Vec<(String, String)>,
    /// the root action state's name
    pub state: String,
    /// `characterActions.getFirst().forceStop()`: a zombie's hit interrupts whatever the character is doing
    pub force_stop: bool,
    /// `StopAllActionQueue()`: the player walks off from the ground they sit on
    pub stop_actions: bool,
    /// The other variables the player's states set (`Some`) or cleared (`None`), by their lower-case name
    pub others: Vec<(String, Option<SlotValue>)>,
    /// PlayerEmoteState is a sub-state of the player's
    pub emote: bool,
    /// SeatingManager.getTotalDeferredMovement of the clips that sit down (front, left, right)
    pub seat_steps: Option<[[f32; 2]; 3]>,
    /// IsoPlayer.doContext found nothing to use: `timePressedContext` in milliseconds
    pub context_key: Option<i32>,
}

/// The variables as one side has them, and what the other side has not been told.
#[derive(Clone, Debug, Default)]
pub struct ExerciseVariables {
    values: BTreeMap<&'static str, SlotValue>,
    told: BTreeMap<&'static str, SlotValue>,
}

impl ExerciseVariables {
    pub fn name(key: &str) -> Option<&'static str> {
        VARIABLES.into_iter().find(|n| n.eq_ignore_ascii_case(key))
    }

    pub fn get(&self, key: &str) -> Option<&SlotValue> {
        self.values.get(Self::name(key)?)
    }

    pub fn set(&mut self, name: &'static str, value: Option<SlotValue>) {
        match value {
            Some(v) => self.values.insert(name, v),
            None => self.values.remove(name),
        };
    }

    /// Takes over what the other side changed.
    pub fn take(&mut self, changes: VariableChanges) {
        for (name, value) in changes {
            match &value {
                Some(v) => self.told.insert(name, v.clone()),
                None => self.told.remove(name),
            };
            self.set(name, value);
        }
    }

    /// What changed here since the last call.
    pub fn give(&mut self) -> VariableChanges {
        let changed = VARIABLES
            .into_iter()
            .filter(|n| self.values.get(n) != self.told.get(n));
        let out = changed.map(|n| (n, self.values.get(n).cloned())).collect();
        self.told.clone_from(&self.values);
        out
    }
}

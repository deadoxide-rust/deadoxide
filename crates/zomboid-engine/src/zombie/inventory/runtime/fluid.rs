//! Bounded single-fluid runtime of zombie.entity.components.fluids.
//! Water and the distinct initial CarbonatedWater variant of Base.WaterBottle
//! are retained; blending, poison, arbitrary fluid definitions and save are
//! outside this scope. Both clean types have the same drinking properties.
use crate::java::Random;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::scripting::item::{FluidScript, Item};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FluidType {
    Water,
    CarbonatedWater,
}

impl FluidType {
    pub fn name(self) -> &'static str {
        match self {
            Self::Water => "Water",
            Self::CarbonatedWater => "CarbonatedWater",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        match name {
            "Water" => Some(Self::Water),
            "CarbonatedWater" => Some(Self::CarbonatedWater),
            _ => None,
        }
    }
}

/// zombie.entity.components.fluids.FluidConsume, scoped to clean water.
/// All other sealed properties and the poison effect are zero/None.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FluidConsume {
    pub amount: f32,
    pub thirst_change: f32,
}

/// zombie.entity.components.fluids.FluidContainer and its single FluidInstance.
/// The raw amount and the reported amount differ near full capacity in Java.
#[derive(Clone, Debug, PartialEq)]
pub struct FluidContainer {
    capacity: f32,
    raw_amount: f32,
    fluid_type: Option<FluidType>,
    pub container_name: Option<String>,
    pub custom_drink_sound: Option<String>,
}

fn unsupported(reason: &str) -> String {
    format!("not ported: fluid container {reason}")
}

impl FluidContainer {
    /// FluidContainerScript and the supported vanilla Normal item scripts.
    /// Reject unknown components before any factory RNG draw.
    pub(crate) fn validate_script(item: &Item) -> Result<&FluidScript, String> {
        if item.module != "Base"
            || !matches!(
                item.name.as_str(),
                "WaterBottle" | "Sportsbottle" | "Canteen" | "CanteenMilitaryFull"
            )
            || item.components.len() != 1
            || !item.contains_component("FluidContainer")
            || item.fluid_blocks != 1
        {
            return Err(unsupported(&item.full_name()));
        }
        let f = item
            .fluid
            .as_ref()
            .ok_or_else(|| unsupported("missing script data"))?;
        if f.has_filter
            || f.has_custom_color
            || f.input_locked
            || !f.can_empty
            || f.hidden_amount
            || !f.capacity.is_finite()
            || f.capacity < 0.05
            || !f.initial_amount_min.is_finite()
            || !f.initial_amount_max.is_finite()
            || f.initial_fluids != f.initial_types.len()
            || f.initial_fluids != f.initial_percentages.len()
            || f.initial_fluids == 0
            || (f.initial_fluids > 1 && !f.initial_fluids_is_random)
            || f.initial_types
                .iter()
                .any(|n| FluidType::from_name(n).is_none())
            || f.initial_percentages
                .iter()
                .any(|p| !p.is_finite() || *p != 1.0)
        {
            return Err(unsupported(
                "unsupported script properties or non-water fluid",
            ));
        }
        Ok(f)
    }

    /// FluidContainer.readFromScript: getInitialAmount is called twice when
    /// the first call is positive, before OutfitRNG and the factory item ID.
    pub(crate) fn from_script(f: &FluidScript, rand: &mut RandAbstract<Random>) -> Self {
        let mut result = Self {
            capacity: f.capacity,
            raw_amount: 0.0,
            fluid_type: None,
            container_name: f.container_name.clone(),
            custom_drink_sound: f.custom_drink_sound.clone(),
        };
        let initial_amount = |rand: &mut RandAbstract<Random>| {
            if !f.initial_amount_set {
                f.capacity
            } else if f.initial_amount_min == f.initial_amount_max {
                f.initial_amount_min
            } else {
                rand.next_float(f.initial_amount_min, f.initial_amount_max)
            }
        };
        if f.initial_fluids > 0 && initial_amount(rand) > 0.0 {
            let amount = initial_amount(rand);
            let index = if f.initial_fluids == 1 {
                0
            } else {
                rand.next(f.initial_fluids as i32) as usize
            };
            if let Some(kind) = FluidType::from_name(&f.initial_types[index]) {
                result.add_single(kind, amount * f.initial_percentages[index]);
            }
        }
        result
    }

    /// FluidContainer.getCapacity.
    pub fn capacity(&self) -> f32 {
        self.capacity
    }
    /// FluidContainer.getPrimaryFluidAmount (raw FluidInstance amount).
    pub fn raw_amount(&self) -> f32 {
        self.raw_amount
    }
    /// FluidContainer.recalculateCaches/getAmount: snap only the cache.
    pub fn amount(&self) -> f32 {
        if self.capacity - self.raw_amount < 0.001 {
            self.capacity
        } else {
            self.raw_amount
        }
    }
    /// FluidContainer.getPrimaryFluid.
    pub fn fluid_type(&self) -> Option<FluidType> {
        self.fluid_type
    }
    /// FluidContainer.isEmpty.
    pub fn is_empty(&self) -> bool {
        self.amount() == 0.0
    }
    /// FluidContainer.isFull (PZMath.equal uses a strict epsilon).
    pub fn is_full(&self) -> bool {
        (self.capacity - self.amount()).abs() < 0.0001
    }
    /// FluidContainer.getFreeCapacity.
    pub fn free_capacity(&self) -> f32 {
        let free = self.capacity - self.amount();
        if free.abs() < 0.0001 {
            0.0
        } else {
            free
        }
    }
    /// FluidContainer.getFilledRatio.
    pub fn filled_ratio(&self) -> f32 {
        if self.is_full() {
            1.0
        } else if self.is_empty() {
            0.0
        } else {
            self.amount() / self.capacity
        }
    }
    /// FluidContainer.getProperties().getThirstChange: uses raw amount,
    /// before the cache snap. Both water definitions specify -50/100 per L.
    pub fn thirst_change(&self) -> f32 {
        if self.raw_amount > 0.0 {
            0.0 + (-50.0f32 / 100.0) * self.raw_amount
        } else {
            0.0
        }
    }
    /// FluidContainer.Empty.
    pub fn empty(&mut self) {
        self.raw_amount = 0.0;
        self.fluid_type = None;
    }
    /// FluidContainer.addFluid for a single permitted fluid.
    fn add_single(&mut self, kind: FluidType, add: f32) {
        let add = add.max(0.0);
        if add > 0.0 && !self.is_full() {
            let available = self.capacity - self.amount();
            self.raw_amount += add.min(available);
            self.fluid_type = Some(kind);
        }
    }
    /// FluidContainer.addFluid(FluidType.Water, amount), no blending.
    pub fn add_water(&mut self, amount: f32) -> Result<(), String> {
        if !amount.is_finite()
            || self.raw_amount < 0.0
            || self.fluid_type.is_some_and(|kind| kind != FluidType::Water)
        {
            return Err(unsupported("invalid amount or mixing fluids"));
        }
        self.add_single(FluidType::Water, amount);
        Ok(())
    }
    /// FluidContainer.removeFluid(amount,true): a single clean water type, whose cached
    /// percentage is 1.0. The Java epsilon can retain a negative raw residue
    /// after removing a snapped-full amount. DrinkFluid's subsequent negative
    /// requested removal is clamped to zero before inspecting that residue.
    /// Positive direct removal from a negative state is outside this scope.
    pub fn remove_water(&mut self, remove: f32) -> Result<FluidConsume, String> {
        if !remove.is_finite() {
            return Err(unsupported("invalid amount or non-water fluid"));
        }
        let remove = remove.max(0.0);
        if remove == 0.0 || self.is_empty() {
            return Ok(FluidConsume::default());
        }
        if self.raw_amount < 0.0 {
            return Err(unsupported(
                "positive direct removal from negative fluid residue",
            ));
        }
        let remove = remove.min(self.amount());
        let fluid_remove_amount = remove * 1.0;
        self.raw_amount -= fluid_remove_amount;
        if self.raw_amount.abs() < 0.0001 {
            self.empty();
        }
        Ok(FluidConsume {
            amount: remove,
            thirst_change: 0.0 + (-50.0f32 / 100.0) * fluid_remove_amount,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bottle() -> FluidContainer {
        FluidContainer {
            capacity: 1.0,
            raw_amount: 0.0,
            fluid_type: None,
            container_name: None,
            custom_drink_sound: None,
        }
    }

    #[test]
    fn amount_bounds_and_consumption_properties() {
        let mut f = bottle();
        f.add_water(1.5).unwrap();
        assert!(f.is_full());
        assert_eq!(f.amount(), 1.0);
        assert_eq!(
            f.remove_water(0.25).unwrap(),
            FluidConsume {
                amount: 0.25,
                thirst_change: -0.125
            }
        );
        assert_eq!(f.amount(), 0.75);
        assert_eq!(f.remove_water(1.5).unwrap().amount, 0.75);
        assert!(f.is_empty());
        assert_eq!(f.fluid_type(), None);
    }

    #[test]
    fn cache_snap_and_removal_epsilon_are_distinct() {
        let mut f = bottle();
        f.add_water(0.9995).unwrap();
        assert_eq!(f.amount(), 1.0);
        assert_eq!(f.raw_amount(), 0.9995);
        assert_eq!(f.thirst_change(), -0.49975);
        assert_eq!(f.remove_water(1.0).unwrap().amount, 1.0);
        assert!(f.raw_amount() < 0.0); // original does not clamp FluidInstance.setAmount
        assert!(f.remove_water(0.1).is_err());
        let residue = f.raw_amount();
        assert_eq!(f.remove_water(residue).unwrap(), FluidConsume::default());
        assert_eq!(f.remove_water(0.0).unwrap(), FluidConsume::default());
        assert_eq!(f.raw_amount(), residue);
        assert!(f.add_water(0.1).is_err());
        f.empty();
        f.add_water(0.2).unwrap();
        f.remove_water(0.19995).unwrap();
        assert!(f.is_empty());
    }

    #[test]
    fn carbonated_water_is_not_silently_relabelled() {
        let mut f = bottle();
        f.add_single(FluidType::CarbonatedWater, 1.0);
        assert!(f.add_water(0.1).is_err());
        assert_eq!(f.fluid_type(), Some(FluidType::CarbonatedWater));
        assert_eq!(f.remove_water(0.5).unwrap().thirst_change, -0.25);
        assert_eq!(f.amount(), 0.5);
        assert_eq!(f.fluid_type(), Some(FluidType::CarbonatedWater));
    }
}

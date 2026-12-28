//! zombie.characters.animals.AnimalAllele: one of the two values of a gene.
use crate::java_nio::{read_string, write_string, ByteBuffer, ByteBufferWriter};

/// zombie.characters.animals.AnimalAllele
#[derive(Clone, Debug, PartialEq)]
pub struct AnimalAllele {
    pub name: Option<String>,
    pub current_value: f32,
    pub true_ratio_value: f32,
    pub dominant: bool,
    pub used: bool,
    pub genetic_disorder: Option<String>,
}

impl Default for AnimalAllele {
    /// `new AnimalAllele()`: `dominant` starts true.
    fn default() -> Self {
        AnimalAllele {
            name: None,
            current_value: 0.0,
            true_ratio_value: 0.0,
            dominant: true,
            used: false,
            genetic_disorder: None,
        }
    }
}

impl AnimalAllele {
    /// zombie.characters.animals.AnimalAllele.save: `Flag.dominant` is bit 0, `Flag.used` bit 1
    pub fn save(&self, output: &mut ByteBufferWriter) {
        write_string(output, self.name.as_deref());
        output.put_float(self.current_value);
        output.put_float(self.true_ratio_value);
        output.put(i8::from(self.dominant) | (i8::from(self.used) << 1));
        write_string(output, self.genetic_disorder.as_deref());
    }

    /// zombie.characters.animals.AnimalAllele.load (`GameWindow.ReadString` never gives null)
    pub fn load(input: &mut ByteBuffer) -> Result<Self, String> {
        let name = Some(read_string(input)?);
        let current_value = input.get_float()?;
        let true_ratio_value = input.get_float()?;
        let flags = input.get()?;
        Ok(AnimalAllele {
            name,
            current_value,
            true_ratio_value,
            dominant: flags & 1 != 0,
            used: flags & 2 != 0,
            genetic_disorder: Some(read_string(input)?),
        })
    }

    /// `StringUtils.isNullOrEmpty(geneticDisorder)` turned around: the disorder there is
    pub fn disorder(&self) -> Option<&str> {
        self.genetic_disorder.as_deref().filter(|d| !d.is_empty())
    }
}

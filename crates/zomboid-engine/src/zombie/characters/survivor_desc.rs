//! zombie.characters.SurvivorDesc: a character's name, gender, profession, extras, XP boosts and voice.
use super::survivor_factory::SurvivorType;
use crate::java::JavaRandom;
use crate::java_nio::{read_string, write_string, ByteBuffer, ByteBufferWriter};
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::core::skinnedmodel::visual::human_visual::LiveHumanVisual;

/// zombie.characters.SurvivorDesc, the saved fields. The profession and perk names are kept as saved (the original
/// resolves them through its registries; an unknown perk is dropped there).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SurvivorDesc {
    pub id: i32,
    pub forename: String,
    pub surname: String,
    pub torso: String,
    pub female: bool,
    pub profession: String,
    pub extra: Vec<String>,
    /// (perk name, level) in save order
    pub xp_boosts: Vec<(String, i32)>,
    pub voice_prefix: String,
    pub voice_pitch: f32,
    pub voice_type: i32,
    /// `type` (the survivor factory's kind); only a descriptor made by `new` has one set.
    pub survivor_type: SurvivorType,
    /// The eight stats rolled by `doStats` at construction and again during load.
    pub bravery: f32,
    pub aggressiveness: f32,
    pub compassion: f32,
    pub loner: f32,
    pub temper: f32,
    pub friendliness: f32,
    pub favourindoors: f32,
    pub loyalty: f32,
    /// `humanVisual` (`new HumanVisual(this)`), the live part (zombie::core::skinnedmodel::visual::human_visual).
    /// A loaded descriptor keeps the field initialisers here (its visual is the save's, read elsewhere).
    pub human_visual: LiveHumanVisual,
}

/// `CharacterProfession.UNEMPLOYED`, the profession of a new `SurvivorDesc`.
pub const UNEMPLOYED: &str = "base:unemployed";

impl SurvivorDesc {
    /// zombie.characters.SurvivorDesc.save(ByteBuffer): identity, profession, extras, perk boosts
    /// and voice in save order. Multiple XP boosts retain the loaded vector order; Java uses HashMap.
    pub fn save(&self, output: &mut ByteBufferWriter) {
        output.put_int(self.id);
        write_string(output, Some(&self.forename));
        write_string(output, Some(&self.surname));
        write_string(output, Some(&self.torso));
        output.put_int(i32::from(self.female));
        write_string(output, Some(&self.profession));
        if !self.extra.is_empty() {
            output.put_int(1);
            output.put_int(self.extra.len() as i32);
            for extra in &self.extra {
                write_string(output, Some(extra));
            }
        } else {
            output.put_int(0);
        }
        output.put_int(self.xp_boosts.len() as i32);
        for (perk, level) in &self.xp_boosts {
            write_string(output, Some(perk));
            output.put_int(*level);
        }
        write_string(output, Some(&self.voice_prefix));
        output.put_float(self.voice_pitch);
        output.put_int(self.voice_type);
    }

    /// zombie.characters.SurvivorDesc(): `id = idCount++`, then `doStats` (six draws). The field initialisers are the
    /// Java ones (gender FEMALE, voice prefix "VoiceFemale", torso "Base_Torso", names "None", stats 1/0 before
    /// `doStats`). `IsoWorld.instance.survivorDescriptors.put(id, this)` is the caller's registry, not modelled.
    pub fn new<R: JavaRandom>(id_count: &mut i32, rand: &mut RandAbstract<R>) -> Self {
        let id = *id_count;
        *id_count = id_count.wrapping_add(1);
        let mut d = SurvivorDesc {
            id,
            forename: "None".to_string(),
            surname: "None".to_string(),
            torso: "Base_Torso".to_string(),
            female: true,
            profession: UNEMPLOYED.to_string(),
            voice_prefix: "VoiceFemale".to_string(),
            survivor_type: SurvivorType::Neutral,
            bravery: 1.0,
            aggressiveness: 1.0,
            compassion: 1.0,
            ..SurvivorDesc::default()
        };
        d.do_stats(rand);
        d
    }

    /// zombie.characters.SurvivorDesc.doStats
    fn do_stats<R: JavaRandom>(&mut self, rand: &mut RandAbstract<R>) {
        self.bravery = if rand.next(2) == 0 { 10.0 } else { 0.0 };
        self.aggressiveness = if rand.next(2) == 0 { 10.0 } else { 0.0 };
        self.compassion = 10.0 - self.aggressiveness;
        self.loner = if rand.next(2) == 0 { 10.0 } else { 0.0 };
        self.temper = if rand.next(2) == 0 { 10.0 } else { 0.0 };
        self.friendliness = 10.0 - self.loner;
        self.favourindoors = if rand.next(2) == 0 { 10.0 } else { 0.0 };
        self.loyalty = if rand.next(2) == 0 { 10.0 } else { 0.0 };
    }

    /// zombie.characters.SurvivorDesc.load following new SurvivorDesc(true) in IsoGameCharacter.load.
    pub fn load(b: &mut ByteBuffer, world_version: i32) -> Result<Self, String> {
        // PLACEHOLDER: the save stores no global Rand state. Pin the descriptor
        // stream like SavePlayerProbe and keep both sets of six draws in order.
        let mut rand = RandAbstract::new(crate::java::Random::new(1));
        let mut d = Self::new(&mut 0, &mut rand);
        d.id = b.get_int()?;
        d.forename = read_string(b)?;
        d.surname = read_string(b)?;
        d.torso = read_string(b)?;
        d.female = b.get_int()? == 1;
        d.profession = read_string(b)?;
        d.do_stats(&mut rand);
        if b.get_int()? == 1 {
            let size = b.get_int()?;
            for _ in 0..size {
                d.extra.push(read_string(b)?);
            }
        }
        let size = b.get_int()?;
        for _ in 0..size {
            // loadPerk
            let perk = read_string(b)?;
            let level = b.get_int()?;
            d.xp_boosts.push((perk, level));
        }
        if world_version >= 208 {
            d.voice_prefix = read_string(b)?;
            d.voice_pitch = b.get_float()?;
            d.voice_type = b.get_int()?;
        } else {
            d.voice_prefix = if d.female { "VoiceFemale" } else { "VoiceMale" }.into();
            d.voice_pitch = 0.0;
            d.voice_type = rand.next(3);
        }
        Ok(d)
    }
}

//! The animal part of zombie.iso.objects.IsoDeadBody: what a carcass keeps of the animal it was.
use crate::java_nio::{read_string, write_string, ByteBuffer, ByteBufferWriter};
use crate::zombie::characters::animals::animal_gene::AnimalGene;
use crate::zombie::characters::animals::iso_animal::IsoAnimal;
use crate::zombie::inventory::inventory_item::ItemFactory;

/// The fields `IsoDeadBody.save` writes for an animal, and its zombie.core.skinnedmodel.visual.AnimalVisual
#[derive(Clone, Debug, PartialEq)]
pub struct AnimalBody {
    /// `animalType`
    pub kind: String,
    /// `animalSize`
    pub size: f32,
    pub genome: Vec<AnimalGene>,
    pub genetic_disorder: Vec<String>,
    pub custom_name: Option<String>,
    pub corpse_item: Option<String>,
    pub weight: f32,
    pub inv_icon: Option<String>,
    /// `shadowParams`: bm, fm, w
    pub shadow: [f32; 3],
    /// `getAnimalVisual().skinTextureName`
    pub skin_texture: Option<String>,
    /// `getAnimalVisual().animalRotStage`
    pub rot_stage: i32,
}

impl AnimalBody {
    /// zombie.iso.objects.IsoDeadBody.setAnimalData, without `setAnimalBodyData` (the host's Lua call) and the fields
    /// the body itself keeps (`deathTime`, `rottenTexture`, `skelInvIcon`). `full_name` is `died.getFullName()`.
    pub fn of(died: &IsoAnimal, full_name: String) -> Self {
        let breed = &died.data.breed;
        // getDeadAnimalIcon
        let icon = if died.is_baby() {
            &breed.inv_icon_baby_dead
        } else if died.female {
            &breed.inv_icon_female_dead
        } else {
            &breed.inv_icon_male_dead
        };
        AnimalBody {
            kind: died.kind.clone().unwrap_or_default(),
            size: died.data.size,
            genome: died.full_genome.values().cloned().collect(),
            genetic_disorder: died.genetic_disorder.clone(),
            custom_name: Some(full_name),
            corpse_item: None,
            weight: died.data.weight,
            inv_icon: icon.clone(),
            shadow: [died.adef.shadowbm, died.adef.shadowfm, died.adef.shadoww],
            skin_texture: died.skin_texture.clone(),
            rot_stage: died.animal_rot_stage,
        }
    }

    /// The `skelInvIcon` IsoDeadBody.setAnimalData gives
    pub fn skeleton_icon(died: &IsoAnimal) -> Option<String> {
        let breed = &died.data.breed;
        if died.is_baby() {
            breed.inv_icon_baby_skel.clone()
        } else if died.female {
            breed.inv_icon_female_skel.clone()
        } else {
            breed.inv_icon_male_skel.clone()
        }
    }

    /// The animal part of zombie.iso.objects.IsoDeadBody.save, after the byte that says it is one
    pub fn save(&self, w: &mut ByteBufferWriter) {
        write_string(w, Some(&self.kind));
        w.put_float(self.size);
        // saveAnimalGenetics
        w.put(self.genome.len() as i8);
        for gene in &self.genome {
            gene.save(w);
        }
        w.put(self.genetic_disorder.len() as i8);
        for disorder in &self.genetic_disorder {
            write_string(w, Some(disorder));
        }
        write_string(w, self.custom_name.as_deref());
        write_string(w, self.corpse_item.as_deref());
        w.put_float(self.weight);
        write_string(w, self.inv_icon.as_deref());
        for v in self.shadow {
            w.put_float(v);
        }
    }

    /// The animal part of zombie.iso.objects.IsoDeadBody.load; the visual comes later (`load_visual`)
    pub fn load(
        b: &mut ByteBuffer,
        world_version: i32,
        items: &dyn ItemFactory,
    ) -> Result<Self, String> {
        let kind = read_string(b)?;
        let size = b.get_float()?;
        let mut genome = Vec::new();
        let mut genetic_disorder = Vec::new();
        if world_version >= 246 {
            for _ in 0..i32::from(b.get()?) & 255 {
                // `new AnimalGene()`: Rand.Next(1000000), written over by the load
                let _ = items.rand_next(1_000_000);
                genome.push(AnimalGene::load(b)?);
            }
            for _ in 0..i32::from(b.get()?) & 255 {
                genetic_disorder.push(read_string(b)?);
            }
        }
        Ok(AnimalBody {
            kind,
            size,
            genome,
            genetic_disorder,
            custom_name: Some(read_string(b)?),
            corpse_item: Some(read_string(b)?),
            weight: b.get_float()?,
            inv_icon: Some(read_string(b)?),
            shadow: [b.get_float()?, b.get_float()?, b.get_float()?],
            skin_texture: None,
            rot_stage: -1,
        })
    }

    /// zombie.core.skinnedmodel.visual.AnimalVisual.save
    pub fn save_visual(&self, w: &mut ByteBufferWriter) {
        write_string(w, self.skin_texture.as_deref());
        w.put(self.rot_stage as i8);
    }

    /// zombie.core.skinnedmodel.visual.AnimalVisual.load
    pub fn load_visual(&mut self, b: &mut ByteBuffer) -> Result<(), String> {
        self.skin_texture = Some(read_string(b)?);
        self.rot_stage = i32::from(b.get()?);
        Ok(())
    }

    /// The stage zombie.iso.objects.IsoDeadBody.updateAnimalRotting gives at `world_age`: None when nothing changes.
    /// The caller writes `deathAge`, `parts`, `skeleton` and `animalRotStage` to the mod data; a stage over 4 removes
    /// the body.
    pub fn new_rot_stage(
        &self,
        death_time: f32,
        rot_stage_at_death: i32,
        world_age: f32,
        hours_per_rot_stage: f32,
    ) -> Option<i32> {
        let age = world_age - death_time;
        let stages = (age / hours_per_rot_stage) as i32;
        let mut stage = stages + rot_stage_at_death;
        if stages < 4 {
            stage = stage.clamp(-1, 4);
        }
        (stage != self.rot_stage).then_some(stage)
    }
}

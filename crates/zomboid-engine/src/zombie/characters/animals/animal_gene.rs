//! zombie.characters.animals.AnimalGene: a gene of an animal, two alleles of which one is used, and how a whole genome
//! is drawn for a new animal or inherited from its parents. Every draw of `Rand` is made in the original's order.
use super::animal_allele::AnimalAllele;
use super::animal_definitions::ForcedGenes;
use super::animal_genome_definitions::{AnimalGenomeDefinitions, Genome};
use crate::java::{self, JavaHashMap};
use crate::java_nio::{read_string, write_string, ByteBuffer, ByteBufferWriter};
use crate::org::uncommons::maths::random::cellular_automaton_rng::CellularAutomatonRng;
use crate::zombie::core::random::rand_abstract::RandAbstract;

/// zombie.core.random.Rand (RandStandard)
pub type Rand = RandAbstract<CellularAutomatonRng>;
/// `IsoAnimal.fullGenome`: the genes by lower-case name
pub type FullGenome = JavaHashMap<AnimalGene>;

/// zombie.characters.animals.AnimalGene
#[derive(Clone, Debug, PartialEq)]
pub struct AnimalGene {
    pub name: Option<String>,
    pub id: i32,
    pub allele1: AnimalAllele,
    pub allele2: AnimalAllele,
}

impl AnimalGene {
    /// `new AnimalGene()`: the field initialiser draws `id`. The alleles, null in the original, are set by every
    /// caller before they are read.
    pub fn new(rand: &mut Rand) -> Self {
        AnimalGene {
            name: None,
            id: rand.next(1_000_000),
            allele1: AnimalAllele::default(),
            allele2: AnimalAllele::default(),
        }
    }

    /// zombie.characters.animals.AnimalGene.save
    pub fn save(&self, output: &mut ByteBufferWriter) {
        output.put_int(self.id);
        write_string(output, self.name.as_deref());
        self.allele1.save(output);
        self.allele2.save(output);
    }

    /// zombie.characters.animals.AnimalGene.load, without the draw of `new AnimalGene()` before it (the caller makes
    /// it: see `IsoAnimal::load`).
    pub fn load(input: &mut ByteBuffer) -> Result<Self, String> {
        Ok(AnimalGene {
            id: input.get_int()?,
            name: Some(read_string(input)?),
            allele1: AnimalAllele::load(input)?,
            allele2: AnimalAllele::load(input)?,
        })
    }

    /// zombie.characters.animals.AnimalGene.initUsedGene
    pub fn init_used_gene(&mut self, rand: &mut Rand) {
        let nb = if self.allele1.dominant {
            if self.allele2.dominant {
                rand.next(2)
            } else {
                0
            }
        } else if self.allele2.dominant {
            // `if (this.allele1.dominant)` again in the original: never true here
            1
        } else {
            rand.next(2)
        };
        if nb == 0 {
            self.allele1.used = true;
        } else {
            self.allele2.used = true;
        }
    }

    /// zombie.characters.animals.AnimalGene.getUsedGene
    pub fn get_used_gene(&self) -> &AnimalAllele {
        if self.allele1.used {
            &self.allele1
        } else {
            &self.allele2
        }
    }

    /// The `baseGene` of the ratio loops: allele1 unless allele2 is used
    fn base_gene(&self) -> &AnimalAllele {
        if self.allele2.used {
            &self.allele2
        } else {
            &self.allele1
        }
    }
}

fn keys(genome: &FullGenome) -> Vec<String> {
    genome.iter().map(|(k, _)| k.to_string()).collect()
}

/// zombie.characters.animals.AnimalGene.initGenome: `genes` is `animal.adef.genes`, `forced` the breed's
/// `forcedGenes`. `None` when the definition has no genes (the animal's genome stays as it was).
pub fn init_genome(
    genes: Option<&[String]>,
    forced: Option<&JavaHashMap<ForcedGenes>>,
    defs: &Genome,
    rand: &mut Rand,
) -> Result<Option<FullGenome>, String> {
    let Some(genes) = genes else {
        return Ok(None);
    };
    let mut full = FullGenome::default();
    if let Some(forced) = forced {
        for (key, _) in forced.iter() {
            let mut gene_set = AnimalGene::new(rand);
            let name = java::to_lower_case(key);
            gene_set.name = Some(name.clone());
            // "wasn't found in AnimalGenomeDefinitions.lua"
            let Some(def) = defs.full_genome_def.get(&name) else {
                continue;
            };
            let value = forced
                .get(&name)
                .ok_or("java.lang.NullPointerException: AnimalBreed.ForcedGenes")?;
            for j in 0..2 {
                let drawn = rand.next_float(value.min_value, value.max_value);
                let new_gene = init_allele(&name, true, drawn, def.forced_values, defs, rand)?;
                if j == 0 {
                    gene_set.allele1 = new_gene;
                } else {
                    gene_set.allele2 = new_gene;
                }
            }
            gene_set.init_used_gene(rand);
            full.put(name, gene_set);
        }
    }
    for gene in genes {
        let mut gene_set = AnimalGene::new(rand);
        let name = java::to_lower_case(gene);
        gene_set.name = Some(name.clone());
        if full.contains_key(&name) {
            continue;
        }
        let Some(def) = defs.full_genome_def.get(&name) else {
            continue;
        };
        for j in 0..2 {
            let drawn = rand.next_float(def.min_value, def.max_value);
            let allele = init_allele(&name, false, drawn, def.forced_values, defs, rand)?;
            if j == 0 {
                gene_set.allele1 = allele;
            } else {
                gene_set.allele2 = allele;
            }
        }
        gene_set.init_used_gene(rand);
        full.put(name, gene_set);
    }
    do_ratios(&mut full, defs, rand)?;
    Ok(Some(full))
}

/// The last loop of `initGenome` and of `initGenesFromParents`: `doRatio` of the used allele of every gene
fn do_ratios(full: &mut FullGenome, defs: &Genome, rand: &mut Rand) -> Result<(), String> {
    for key in keys(full) {
        let Some(gene) = full.get(&key) else {
            continue;
        };
        let def = gene.name.as_ref().and_then(|n| defs.full_genome_def.get(n));
        let def = def.ok_or("java.lang.NullPointerException: AnimalGenomeDefinitions.ratios")?;
        let base = gene.base_gene().current_value;
        do_ratio(def, full, base, rand)?;
    }
    Ok(())
}

/// zombie.characters.animals.AnimalGene.initAllele
fn init_allele(
    name: &str,
    forced_dominant: bool,
    mut value: f32,
    forced_values: bool,
    defs: &Genome,
    rand: &mut Rand,
) -> Result<AnimalAllele, String> {
    if value < 0.0 {
        value = 0.0;
    }
    let mut new_allele = AnimalAllele::default();
    if forced_dominant {
        new_allele.dominant = true;
    } else {
        if !forced_values && rand.next(100) < 15 {
            value = rand.next_float(0.0, 1.0);
        }
        // the float compared with the double literals, as in the original
        let avg_dist = f64::from((value - 0.5).abs());
        let mut rec_chance = 30;
        if avg_dist > 0.45 {
            rec_chance = 90;
        } else if avg_dist > 0.4 {
            rec_chance = 80;
        } else if avg_dist > 0.3 {
            rec_chance = 75;
        } else if avg_dist > 0.2 {
            rec_chance = 60;
        } else if avg_dist > 0.15 {
            rec_chance = 50;
        } else if avg_dist > 0.1 {
            rec_chance = 40;
        }
        new_allele.dominant = rand.next(100) > rec_chance;
    }
    new_allele.name = Some(name.to_string());
    new_allele.current_value = value;
    do_mutation(&mut new_allele, defs, rand)?;
    Ok(new_allele)
}

/// zombie.characters.animals.AnimalGene.doRatio: `current_value` is the allele's
pub fn do_ratio(
    def: &AnimalGenomeDefinitions,
    full_genome: &mut FullGenome,
    current_value: f32,
    rand: &mut Rand,
) -> Result<(), String> {
    let Some(ratios) = &def.ratios else {
        return Ok(());
    };
    for (s, _) in ratios.iter() {
        let name = java::to_lower_case(s);
        // "RATIO CALC: ... wasn't found in animal genome"
        let Some(mut affected) = full_genome.get(&name).cloned() else {
            continue;
        };
        let value = ratios
            .get(&name)
            .ok_or("java.lang.NullPointerException: Float.floatValue()")?;
        let new_value = value - current_value;
        let floor = rand.next_float(0.01, 0.05);
        affected.allele1.true_ratio_value =
            java::math_max_f32(floor, affected.allele1.current_value + new_value);
        let floor = rand.next_float(0.01, 0.05);
        affected.allele2.true_ratio_value =
            java::math_max_f32(floor, affected.allele2.current_value + new_value);
        full_genome.put(name, affected);
    }
    Ok(())
}

/// zombie.characters.animals.AnimalGene.initGenesFromParents: a null or empty male genome is the female's
pub fn init_genes_from_parents(
    female_genome: &FullGenome,
    male_genome: Option<&FullGenome>,
    defs: &Genome,
    rand: &mut Rand,
) -> Result<FullGenome, String> {
    let mut full = FullGenome::default();
    let male_genome = male_genome
        .filter(|g| !g.is_empty())
        .unwrap_or(female_genome);
    for (name, female_genes) in female_genome.iter() {
        let male_genes = male_genome.get(name).unwrap_or(female_genes);
        let allele_female = if rand.next_bool(2) {
            &female_genes.allele1
        } else {
            &female_genes.allele2
        };
        let allele_male = if rand.next_bool(2) {
            &male_genes.allele1
        } else {
            &male_genes.allele2
        };
        let mut gene = AnimalGene::new(rand);
        gene.name = Some(name.to_string());
        let inherit = |from: &AnimalAllele| AnimalAllele {
            current_value: from.current_value,
            dominant: from.dominant,
            name: from.name.clone(),
            genetic_disorder: from.genetic_disorder.clone(),
            ..AnimalAllele::default()
        };
        gene.allele1 = inherit(allele_female);
        gene.allele2 = inherit(allele_male);
        gene.init_used_gene(rand);
        full.put(name.to_string(), gene);
    }
    for name in keys(&full) {
        if let Some(mut gene) = full.get(&name).cloned() {
            do_mutation(&mut gene.allele1, defs, rand)?;
            do_mutation(&mut gene.allele2, defs, rand)?;
            full.put(name, gene);
        }
    }
    do_ratios(&mut full, defs, rand)?;
    Ok(full)
}

/// zombie.characters.animals.AnimalGene.checkGeneticDisorder: adds to `disorders` (`animal.geneticDisorder`)
pub fn check_genetic_disorder(full_genome: &FullGenome, disorders: &mut Vec<String>) {
    for gene in full_genome.values() {
        if let Some(d) = gene.allele1.disorder() {
            if gene.allele2.genetic_disorder.as_deref() == Some(d)
                && !disorders.iter().any(|x| x == d)
            {
                disorders.push(d.to_string());
            }
        }
    }
}

/// zombie.characters.animals.AnimalGene.doMutation
pub fn do_mutation(
    allele: &mut AnimalAllele,
    defs: &Genome,
    rand: &mut Rand,
) -> Result<(), String> {
    if rand.next(100) <= 10 {
        allele.current_value += if rand.next_bool(2) { 0.05 } else { -0.05 };
    }
    if rand.next(100) <= 5 {
        allele.current_value += 0.2;
    }
    if rand.next(100) <= 5 {
        allele.dominant = !allele.dominant;
    }
    if allele.disorder().is_none() && rand.next(100) <= 2 {
        let all = defs
            .genetic_disorder
            .as_ref()
            .ok_or("java.lang.NullPointerException: AnimalGenomeDefinitions.geneticDisorder")?;
        let i = rand.next_range(0, all.len() as i32);
        let disorder = all.get(i as usize);
        let disorder = disorder.ok_or("java.lang.IndexOutOfBoundsException")?;
        allele.genetic_disorder = Some(disorder.clone());
    }
    if rand.next(100) <= 2 {
        allele.genetic_disorder = None;
    }
    if allele.current_value <= 0.05 {
        allele.current_value = 0.05;
    }
    Ok(())
}

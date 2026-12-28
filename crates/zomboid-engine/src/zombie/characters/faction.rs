//! zombie.characters.Faction: a player faction as `map_meta.bin` stores it.
use crate::java::JavaRandom;
use crate::java_nio::{read_string, write_string, ByteBuffer, ByteBufferWriter};
use crate::zombie::core::random::rand_abstract::RandAbstract;

/// zombie.characters.Faction, the saved fields.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Faction {
    pub name: String,
    pub owner: String,
    pub tag: Option<String>,
    /// `tagColor` r, g, b (alpha is 1).
    pub tag_color: [f32; 3],
    pub players: Vec<String>,
}

impl Faction {
    /// zombie.characters.Faction.load. The faction chat of a running chat server is not modelled.
    pub fn load<R: JavaRandom>(
        b: &mut ByteBuffer,
        _world_version: i32,
        rand: &mut RandAbstract<R>,
    ) -> Result<Self, String> {
        let name = read_string(b)?;
        let owner = read_string(b)?;
        let player_size = b.get_int()?;
        let (tag, mut tag_color);
        if b.get()? != 0 {
            tag = Some(read_string(b)?);
            tag_color = [b.get_float()?, b.get_float()?, b.get_float()?];
        } else {
            tag = None;
            tag_color = [(); 3].map(|()| rand.next_float(0.3, 1.0));
        }
        // setTagColor
        for c in &mut tag_color {
            if *c < 0.19 {
                *c = 0.19;
            }
        }
        let mut players = Vec::new();
        for _ in 0..player_size {
            players.push(read_string(b)?);
        }
        Ok(Faction {
            name,
            owner,
            tag,
            tag_color,
            players,
        })
    }

    /// zombie.characters.Faction.save
    pub fn save(&self, output: &mut ByteBufferWriter) {
        write_string(output, Some(&self.name));
        write_string(output, Some(&self.owner));
        output.put_int(self.players.len() as i32);
        if let Some(tag) = &self.tag {
            output.put(1);
            write_string(output, Some(tag));
            for c in self.tag_color {
                output.put_float(c);
            }
        } else {
            output.put(0);
        }
        for player in &self.players {
            write_string(output, Some(player));
        }
    }
}

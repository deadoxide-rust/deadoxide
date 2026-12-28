//! Bridge from the engine's animation-derived displacement to the scene's
//! existing IsoMovingObject collision/height resolver. No velocity fallback.
use zomboid_engine::zombie::characters::player_gravity::FallFloorInputs;
use zomboid_engine::zombie::characters::player_runtime::{LocalPlayer, MovementRateInputs};
use zomboid_engine::zombie::iso::{iso_grid_square::GetSquare, vector2::Vector2};
use zomboid_scene::{
    scene::{Mover, MovingObject, RopeTarget, Scene, TraversalSpan},
    sim::Player,
};

/// The scene keeps the original collision axis alternation and square identity
/// across ticks. LocalPlayer owns the authoritative resolved world position.
pub struct PlayerCollision {
    moving: MovingObject,
}

impl PlayerCollision {
    pub fn new(scene: &Scene, player: &LocalPlayer) -> Result<Self, String> {
        let m = &player.base.moving;
        let square = scene
            .current_square(m.x, m.y, m.z)
            .ok_or("player spawn has no resident square")?;
        Ok(Self {
            moving: MovingObject::new(m.x, m.y, m.z, Some(square)),
        })
    }

    pub fn position(&self) -> Mover {
        Mover {
            x: self.moving.x,
            y: self.moving.y,
            z: self.moving.z,
        }
    }

    /// IsoMovingObject.setX, setY, setZ by the vehicle the player sits in or left, and the square there
    pub fn place(&mut self, scene: &Scene, [x, y, z]: [f32; 3]) {
        let m = &mut self.moving;
        (m.x, m.y, m.z) = (x, y, z);
        (m.nx, m.ny, m.lx, m.ly) = (x, y, x, y);
        m.current = scene.current_square(x, y, z).or(m.current);
    }

    pub fn square(&self) -> Option<(i32, i32, i32)> {
        self.moving.current
    }

    /// Resolve terrain from the resident world. Weather, equipment and bump
    /// events are not connected yet: the controlled player is dry and naked.
    pub fn rates(&self, scene: &Scene, player: &LocalPlayer) -> Result<MovementRateInputs, String> {
        let p = &player.base.moving;
        let square = scene
            .current_square(p.x, p.y, p.z)
            .ok_or("player's current square is not resident")?;
        let t = scene
            .player_terrain(square)
            .ok_or("player terrain unavailable")?;
        let floor = scene.player_floor_sample(self.position())?;
        // handleLandingImpact queries getCurrentSquare().getFloor(), not
        // the movement speed's broader natural-floor classification.
        let st = scene
            .state
            .as_ref()
            .ok_or("player floor world unavailable")?;
        let sq = st
            .get_grid_square(floor.square.0, floor.square.1, floor.square.2)
            .ok_or("player fall current square not resident")?;
        let natural = sq
            .get_floor(&st.world.sprites)
            .and_then(|i| sq.objects.get(i))
            .and_then(|o| o.sprite)
            .and_then(|r| st.world.sprites.sprite(r).name.as_deref())
            .is_some_and(|n| n.starts_with("blends_natural"));
        MovementRateInputs {
            fall_floor: Some(FallFloorInputs {
                height_above_floor: floor.height_above_floor,
                min_floor_z: floor.min_floor_z,
                natural_floor: natural,
            }),
            in_room: t.in_room,
            outside: t.outside,
            natural_floor: t.natural_floor,
            sand: t.sand,
            tree_slow_factor: t.tree_slow_factor,
            in_trees: t.in_trees,
            in_trees_no_bush: t.in_trees_no_bush,
            near_wall_crouching: scene.player_near_wall_sneak_bonus(square)? > 1.0,
            ..Default::default()
        }
        .with_body(&player.body_damage)
    }

    /// zombie.iso.IsoMovingObject.postupdate. Re-resolve membership after an
    /// asynchronous chunk replacement; retain only coordinates, never references
    /// into an unloaded chunk. Caller consumes deferred movement before input.
    pub fn resolve(&mut self, scene: &Scene, delta: Vector2) -> Result<(), String> {
        self.resolve_traversal(scene, delta, None, None)
    }

    pub fn resolve_traversal(
        &mut self,
        scene: &Scene,
        delta: Vector2,
        span: Option<TraversalSpan>,
        correction: Option<([f32; 2], [f32; 2])>,
    ) -> Result<(), String> {
        if !delta.x.is_finite() || !delta.y.is_finite() {
            return Err("non-finite player root motion".into());
        }
        let m = &mut self.moving;
        m.current = Some(
            scene
                .current_square(m.x, m.y, m.z)
                .ok_or("player's current square was unloaded")?,
        );
        m.lx = m.x;
        m.ly = m.y;
        m.nx = m.x + delta.x;
        m.ny = m.y + delta.y;
        if let Some((current, next)) = correction {
            // A failed tall-wall attempt still aligns within its starting
            // square but must not bypass the wall collision.
            let (start, end) = span.unwrap_or_else(|| {
                let at = m.current.expect("resolved square");
                (at, at)
            });
            let inside = |p: [f32; 2]| {
                p.iter().all(|v| v.is_finite())
                    && (start.0.min(end.0)..=start.0.max(end.0)).contains(&(p[0].floor() as i32))
                    && (start.1.min(end.1)..=start.1.max(end.1)).contains(&(p[1].floor() as i32))
            };
            if !inside(current) {
                return Err(format!("climb correction outside validated span: current={current:?}, next={next:?}, span={start:?}->{end:?}, resolved={:?}",m.current));
            }
            if !next.iter().all(|v| v.is_finite()) {
                return Err("non-finite climb target".into());
            }
            m.x = current[0];
            m.y = current[1];
            m.nx = next[0];
            m.ny = next[1];
        }
        scene.postupdate_with_traversal(m, true, span);
        if m.current.is_none() {
            return Err("player collision did not resolve a resident square".into());
        }
        Ok(())
    }

    /// setX and setY, without a way there
    pub fn put(&mut self, scene: &Scene, at: [f32; 2]) {
        let m = &mut self.moving;
        (m.x, m.y) = (at[0], at[1]);
        (m.nx, m.ny) = (at[0], at[1]);
        m.current = scene.current_square(m.x, m.y, m.z).or(m.current);
    }

    /// Gravity is integrated by IsoGameCharacter before horizontal
    /// postupdate. Re-resolve membership through the ordinary scene mover.
    pub fn set_vertical_position(&mut self, z: f32) -> Result<(), String> {
        if !z.is_finite() {
            return Err("non-finite fall height".into());
        }
        self.moving.z = z;
        Ok(())
    }

    pub fn resolve_rope(
        &mut self,
        scene: &Scene,
        target: RopeTarget,
        player: &LocalPlayer,
    ) -> Result<(), String> {
        let m = &player.base.moving;
        scene.rope_move(
            &mut self.moving,
            target,
            Mover {
                x: m.x,
                y: m.y,
                z: m.z,
            },
        )
    }

    pub fn sync(&self, player: &mut LocalPlayer) {
        let m = &self.moving;
        player.set_resolved_position(m.x, m.y, m.z, m.current);
    }

    /// The legacy World.player is a read-only mirror for the clock/zombie
    /// harness, not a second player movement authority.
    pub fn mirror(&self) -> Player {
        let m = &self.moving;
        Player {
            x: m.x,
            y: m.y,
            z: m.z.floor() as i32,
        }
    }

    pub fn wall_contact(
        &self,
        scene: &Scene,
        dir: zomboid_engine::zombie::iso::iso_directions::IsoDirections,
    ) -> zomboid_engine::zombie::characters::player_collision::WallContact {
        scene.player_wall_contact(&self.moving, dir)
    }

    pub fn auto_vault_span(
        &self,
        scene: &Scene,
        dir: zomboid_engine::zombie::iso::iso_directions::IsoDirections,
    ) -> Option<TraversalSpan> {
        scene.player_auto_vault_span(&self.moving, dir)
    }

    pub fn collided(&self) -> bool {
        self.moving.collided_this_frame
    }
}

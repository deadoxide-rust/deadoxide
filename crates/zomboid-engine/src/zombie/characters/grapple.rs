//! zombie.core.skinnedmodel.BaseGrappleable: one character holds another (the player drags a corpse).
//! The original's two sides point at each other; here each side has its own `Grapple`, and the host that owns both tells
//! one what the other did (`Grapple::follow_grappler`, `Party`).
use crate::java;
use crate::zombie::core::math::pz_math;
use crate::zombie::core::skinnedmodel::advancedanimation::animation_variable_source::{
    AnimationVariableSlot, SlotValue,
};
use crate::zombie::core::skinnedmodel::advancedanimation::grapple_offset_behaviour::GrappleOffsetBehaviour;
use crate::zombie::core::skinnedmodel::advancedanimation::i_animation_variable_source::IAnimationVariableSource;
use crate::zombie::iso::vector2::Vector2;

/// What one side reads of a character of the pair.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Party {
    pub position: [f32; 3],
    /// getAnimForwardDirection
    pub forward: Vector2,
    pub on_floor: bool,
    pub fall_on_front: bool,
    /// IsoZombie.isSkeleton
    pub skeleton: bool,
    pub moving: bool,
    /// isGrappleThrowOutWindow || isGrappleThrowOverFence
    pub throwing: bool,
}

/// Where a dragged corpse is thrown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Throw {
    OutWindow,
    OverFence,
    IntoContainer,
}

/// A corpse that stands again as a zombie only to be dragged (IsoZombie.isReanimatedForGrappleOnly).
#[derive(Clone, Debug)]
pub struct Dragged {
    pub grapple: Grapple,
    /// IsoZombie.bloodSplatAmount. NOT PORTED: it is not kept on the corpse (`_bloodSplatAmount` of its modData)
    pub blood_splat_amount: i32,
}

impl Default for Dragged {
    fn default() -> Self {
        Dragged {
            grapple: Grapple::default(),
            blood_splat_amount: 1000,
        }
    }
}

/// `$GrappledTarget.<variable>` in the conditions: the animation data ask only for these.
impl IAnimationVariableSource for Party {
    fn get_variable(&self, key: &str) -> Option<AnimationVariableSlot> {
        let value = match java::trim(key).to_ascii_lowercase().as_str() {
            "fallonfront" => self.fall_on_front,
            "bonfloor" => self.on_floor,
            _ => return None,
        };
        Some(AnimationVariableSlot {
            key: key.to_string(),
            value: SlotValue::Bool(value),
            read_only: false,
        })
    }
}

/// zombie.core.skinnedmodel.BaseGrappleable with the grapple fields of IsoGameCharacter.
#[derive(Clone, Debug)]
pub struct Grapple {
    pub do_grapple: bool,
    pub picking_up_body: bool,
    pub putting_down_body: bool,
    pub do_continue: bool,
    pub being_grappled: bool,
    pub grappling: bool,
    pub shared_type: String,
    pub shared_node: String,
    pub shared_time: f32,
    pub shared_fraction: f32,
    pub result: String,
    pub offset_forward: f32,
    pub offset_yaw: f32,
    pub offset_behaviour: GrappleOffsetBehaviour,
    pub grab_anim: bool,
    /// isPerformingGrappleAnimation: a track of the animator is a grappler's
    pub grapple_anim: bool,
    pub throw_out_window: bool,
    pub throw_over_fence: bool,
    pub throw_into_container: bool,
    /// the flag of isDraggingCorpse, raised by the drag's animations
    pub dragging_flag: bool,
    /// `grappledBy.getClass().getName() + "_" + grappledBy.getID()`
    pub grappled_by: String,
    /// this character, and the one at the other end
    pub own: Party,
    pub other: Party,
    /// the target's setSharedGrappleAnimNode
    pub matching_node: String,
    /// setTargetGrapplePos / setTargetGrappleRotation
    target_pos: [f32; 3],
    target_rotation: Vector2,
    /// setGrappleDeferredOffset
    pub deferred_offset: [f32; 3],
    /// setTargetAndCurrentDirection asked by the animation, for the character's owner to do
    pub turned: Option<Vector2>,
    /// setPosition asked by the animation
    pub moved: Option<[f32; 3]>,
    /// `$GrappledTarget.<variable>=<value>` of the animation events
    pub target_sets: Vec<(String, String)>,
    /// GrapplerLetGo(grappleResult) for the other side
    pub let_go: Option<String>,
}

impl Default for Grapple {
    fn default() -> Self {
        Grapple {
            do_grapple: false,
            picking_up_body: false,
            putting_down_body: false,
            do_continue: false,
            being_grappled: false,
            grappling: false,
            shared_type: String::new(),
            shared_node: String::new(),
            shared_time: 0.0,
            shared_fraction: 0.0,
            result: String::new(),
            offset_forward: 0.0,
            offset_yaw: 0.0,
            offset_behaviour: GrappleOffsetBehaviour::None,
            grab_anim: false,
            grapple_anim: false,
            throw_out_window: false,
            throw_over_fence: false,
            throw_into_container: false,
            dragging_flag: false,
            grappled_by: String::new(),
            own: Party::default(),
            other: Party::default(),
            matching_node: String::new(),
            target_pos: [0.0; 3],
            target_rotation: Vector2::default(),
            deferred_offset: [0.0; 3],
            turned: None,
            moved: None,
            target_sets: Vec::new(),
            let_go: None,
        }
    }
}

/// PZMath.calculateBearing, with PZMath.angleBetween
fn calculate_bearing(from: [f32; 3], forward: Vector2, to: [f32; 3]) -> f32 {
    let (mut ax, mut ay) = (forward.x, forward.y);
    let (mut bx, mut by) = (to[0] - from[0], to[1] - from[1]);
    let va = f64::from(ax * ax + ay * ay).sqrt() as f32;
    let vb = f64::from(bx * bx + by * by).sqrt() as f32;
    if va == 0.0 || vb == 0.0 {
        return 0.0;
    }
    ax /= va;
    ay /= va;
    bx /= vb;
    by /= vb;
    let dot = pz_math::clamp(ax * bx + ay * by, -1.0, 1.0);
    let angle = crate::java_fdlibm::acos(f64::from(dot)) as f32;
    let cross = ax * by - ay * bx;
    angle * pz_math::sign(cross) as f32 * (180.0f32 / std::f32::consts::PI)
}

/// The LiveAnimNode's part of the grapple: its tween towards the grappled.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tween {
    start: [f32; 3],
    tweening: bool,
    finished: bool,
}

/// The source node's grapple fields as AnimLayer reads them.
#[derive(Clone, Copy, Debug)]
pub struct NodeGrapple<'a> {
    pub name: &'a str,
    pub matching: &'a str,
    pub offset_forward: f32,
    pub offset_yaw: f32,
    pub tween_in_time: f32,
    pub behaviour: GrappleOffsetBehaviour,
}

impl Grapple {
    /// resetGrappleStateToDefault(grappleResult)
    fn reset(&mut self, result: &str) {
        self.do_grapple = false;
        self.picking_up_body = false;
        self.putting_down_body = false;
        self.do_continue = false;
        self.grappling = false;
        self.being_grappled = false;
        self.result = result.to_string();
        self.shared_type.clear();
        self.shared_node.clear();
        self.matching_node.clear();
        self.shared_time = 0.0;
        self.shared_fraction = 0.0;
        self.offset_forward = 0.0;
        self.offset_behaviour = GrappleOffsetBehaviour::None;
        self.deferred_offset = [0.0; 3];
    }

    /// Grappled(grappler, weapon, grappleEffectiveness, grappleType) of the one that is taken, once it can be.
    pub fn grappled(&mut self, by: &str, kind: &str) {
        self.being_grappled = true;
        self.grappled_by = by.to_string();
        self.shared_type = kind.to_string();
        self.shared_node.clear();
        self.shared_time = 0.0;
        self.shared_fraction = 0.0;
        self.picking_up_body = true;
    }

    /// AcceptGrapple(grappleAcceptor, grappleType): the variable `bearingFromGrappledTarget`
    pub fn accept(&mut self, own: Party, target: Party, kind: &str) -> f32 {
        self.reset("");
        self.grappling = true;
        self.do_continue = true;
        self.shared_type = kind.to_string();
        self.let_go = None;
        self.target_sets.clear();
        self.own = own;
        self.other = target;
        self.picking_up_body = true;
        calculate_bearing(self.other.position, self.other.forward, self.own.position)
    }

    /// RejectGrapple(grappleRejector)
    pub fn reject(&mut self) {
        self.reset("Rejected");
    }

    /// LetGoOfGrappled(grappleResult): the other side is told through `let_go`
    pub fn let_go_of_grappled(&mut self, result: &str) {
        if self.grappling {
            self.reset(result);
            self.let_go = Some(result.to_string());
            // onGrappleEnded
            self.throw_out_window = false;
        }
    }

    /// GrapplerLetGo(grappler, grappleResult)
    pub fn grappler_let_go(&mut self, result: &str) {
        if self.being_grappled {
            self.reset(result);
            self.throw_out_window = false;
        }
    }

    /// setSharedGrappleType
    pub fn set_shared_type(&mut self, kind: &str) {
        if self.shared_type != kind {
            self.shared_type = kind.to_string();
            self.picking_up_body = false;
        }
    }

    /// setDoContinueGrapple
    pub fn set_do_continue(&mut self, on: bool) {
        let was = std::mem::replace(&mut self.do_continue, on);
        if self.grappling && was && !on {
            self.putting_down_body = true;
        }
    }

    pub fn is_do_grapple(&self) -> bool {
        self.do_grapple || self.grab_anim
    }

    /// IsoGameCharacter.isDraggingCorpse: the port grapples nothing but corpses
    pub fn is_dragging_corpse(&self) -> bool {
        self.grappling && self.dragging_flag
    }

    /// IsoPlayer.isGrapplingThrowing: the grapple is on and the body goes over the fence or out of the window
    pub fn is_throwing(&self) -> bool {
        self.grappling && (self.throw_over_fence || self.throw_out_window)
    }

    /// What the grapplee reads of its grappler at any time (its shared state, its offsets, where it is).
    pub fn follow_grappler(&mut self, by: &Grapple) {
        self.set_shared_type(&by.shared_type);
        self.shared_node.clone_from(&by.matching_node);
        self.shared_time = by.shared_time;
        self.shared_fraction = by.shared_fraction;
        self.offset_forward = by.offset_forward;
        self.offset_yaw = by.offset_yaw;
        self.offset_behaviour = by.offset_behaviour;
        self.other = by.own.clone();
        self.other.throwing = by.throw_out_window || by.throw_over_fence;
    }

    /// RegisterGrappleVariables and the throw variables of IsoGameCharacter, by the lower-case name
    pub fn variable(&self, key: &str) -> Option<SlotValue> {
        let s = |v: &str| SlotValue::String(Some(v.to_string()));
        let held = self.grappling || self.being_grappled;
        Some(match key {
            "bdograpple" => SlotValue::Bool(self.is_do_grapple()),
            "bdocontinuegrapple" => SlotValue::Bool(self.do_continue),
            "bisgrappling" => SlotValue::Bool(self.grappling),
            "grappleresult" => s(&self.result),
            "sharedgrappletype" => s(&self.shared_type),
            "sharedgrappleanimnode" => s(&self.shared_node),
            "sharedgrappletime" => SlotValue::Float(self.shared_time),
            "sharedgrapplefraction" => SlotValue::Float(self.shared_fraction),
            "grappleoffsetforward" => {
                SlotValue::Float(if held { self.offset_forward } else { 0.0 })
            }
            "grappleoffsetbehaviour" => s(if held {
                self.offset_behaviour.name()
            } else {
                GrappleOffsetBehaviour::None.name()
            }),
            "bearingtograppledtarget" => SlotValue::Float(if self.grappling {
                calculate_bearing(self.own.position, self.own.forward, self.other.position)
            } else {
                0.0
            }),
            "bbeinggrappled" => SlotValue::Bool(self.being_grappled),
            "grappledby" => s(if self.being_grappled {
                &self.grappled_by
            } else {
                ""
            }),
            "grappledbytype" => s(if self.being_grappled {
                self.grappled_by.split('_').next().unwrap_or_default()
            } else {
                "None"
            }),
            "grapplegrabanim" => SlotValue::Bool(self.grab_anim),
            "grappleanim" => SlotValue::Bool(self.grapple_anim),
            "anygrappleanim" => SlotValue::Bool(self.grab_anim || self.grapple_anim),
            "isdraggingcorpse" => SlotValue::Bool(self.is_dragging_corpse()),
            "grapplethrowoutwindow" => SlotValue::Bool(self.throw_out_window),
            "grapplethrowoverfence" => SlotValue::Bool(self.throw_over_fence),
            "grapplethrowintocontainer" => SlotValue::Bool(self.throw_into_container),
            _ => return None,
        })
    }

    /// AnimLayer.calculateOffsetsForGrappleable relative to the other side
    fn offsets(&self) -> ([f32; 3], Vector2) {
        let mut forward = self.other.forward;
        forward.rotate((std::f64::consts::PI / 180.0) as f32 * self.offset_yaw);
        let p = self.other.position;
        let at = [
            p[0] + forward.x * self.offset_forward,
            p[1] + forward.y * self.offset_forward,
            p[2],
        ];
        (at, forward)
    }

    /// AnimLayer.setGrappleablePosition
    fn put(&mut self, at: [f32; 3], deferred: bool) {
        if deferred {
            let own = self.own.position;
            self.deferred_offset = [at[0] - own[0], at[1] - own[1], at[2] - own[2]];
        } else {
            self.deferred_offset = [0.0; 3];
            self.own.position = at;
            self.moved = Some(at);
        }
    }

    /// AnimLayer.setGrappleablePosAndRotation
    fn put_and_turn(&mut self, at: [f32; 3], forward: Vector2, deferred: bool) {
        self.own.forward = forward;
        self.turned = Some(forward);
        self.put(at, deferred);
    }

    /// AnimLayer.updateInternalWhileGrappling: `tracks` holds (getCurrentTrackTime, getDuration) of the node's playing
    /// grappler tracks
    pub fn while_grappling(&mut self, node: NodeGrapple, tracks: &[(f32, f32)], tween: &mut Tween) {
        for (time, duration) in tracks {
            self.shared_node = node.name.to_string();
            self.shared_time = *time;
            self.shared_fraction = time / duration;
            self.matching_node = node.matching.to_string();
            self.offset_behaviour = node.behaviour;
            self.offset_forward = node.offset_forward;
            self.offset_yaw = node.offset_yaw;
        }
        match self.offset_behaviour {
            GrappleOffsetBehaviour::Grappler => {
                let (at, forward) = self.offsets();
                self.put_and_turn(at, forward, true);
            }
            GrappleOffsetBehaviour::NoneTweenInGrappler => {
                if tween.finished {
                    self.put(self.target_pos, true);
                    return;
                }
                if !tween.tweening {
                    tween.start = self.own.position;
                    tween.tweening = true;
                    tween.finished = false;
                    (self.target_pos, self.target_rotation) = self.offsets();
                }
                let time = self.shared_time;
                let max = node.tween_in_time;
                let alpha = pz_math::lerp_func_ease_out_in_quad(pz_math::min(time, max) / max);
                let to = self.target_pos;
                let at = std::array::from_fn(|i| pz_math::lerp(tween.start[i], to[i], alpha));
                let from = self.own.forward;
                let mut forward = Vector2::new(
                    pz_math::lerp(from.x, self.target_rotation.x, alpha),
                    pz_math::lerp(from.y, self.target_rotation.y, alpha),
                );
                forward.normalize();
                self.put_and_turn(at, forward, true);
                if time >= max {
                    tween.finished = true;
                }
            }
            _ => self.deferred_offset = [0.0; 3],
        }
    }

    /// AnimLayer.updateInternalWhileGrappled, after the node's tracks were moved to the shared time
    pub fn while_grappled(&mut self, tween_in_time: f32) {
        match self.offset_behaviour {
            GrappleOffsetBehaviour::GrappledTweenOutToNone => {
                if self.shared_time <= tween_in_time {
                    let (at, forward) = self.offsets();
                    self.put_and_turn(at, forward, true);
                } else {
                    self.deferred_offset = [0.0; 3];
                }
            }
            GrappleOffsetBehaviour::Grappled => {
                let (at, forward) = self.offsets();
                self.put_and_turn(at, forward, false);
            }
            _ => self.deferred_offset = [0.0; 3],
        }
    }
}

/// IsoGameCharacter.calculateGrappleEffectivenessFromTraits
pub fn effectiveness_from_traits(has_trait: impl Fn(&str) -> bool) -> f32 {
    let mut value = 1.0f32;
    for (name, by) in [
        ("Very Underweight", 0.8f32),
        ("Emaciated", 0.6),
        ("Overweight", 1.1),
        ("Obese", 1.05),
        ("Strong", 1.25),
        ("Athletic", 1.25),
        ("Brave", 1.1),
        ("Cowardly", 0.9),
        ("SpeedDemon", 1.15),
    ] {
        if has_trait(name) {
            value *= by;
        }
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32, y: f32) -> Party {
        Party {
            position: [x, y, 0.0],
            forward: Vector2::new(1.0, 0.0),
            ..Default::default()
        }
    }

    #[test]
    fn a_grapple_starts_is_followed_and_ends_on_both_sides() {
        let (mut player, mut body) = (Grapple::default(), Grapple::default());
        body.grappled("zombie.characters.IsoPlayer_0", "BwdDrag");
        // the body lies towards +x: its feet are west, the player stands at the feet
        let bearing = player.accept(at(9.0, 10.0), at(10.0, 10.0), "BwdDrag");
        // straight behind: the cross product is 0, and so is its sign
        assert_eq!(bearing, 0.0);
        let node = NodeGrapple {
            name: "walk",
            matching: "GrappledWalk",
            offset_forward: 0.3,
            offset_yaw: 0.0,
            tween_in_time: 0.5,
            behaviour: GrappleOffsetBehaviour::Grappled,
        };
        player.while_grappling(node, &[(0.5, 2.0)], &mut Tween::default());
        player.set_shared_type("BwdDragLegs");
        body.follow_grappler(&player);
        assert_eq!(body.shared_node, "GrappledWalk");
        assert_eq!(body.shared_fraction, 0.25);
        assert_eq!(body.shared_type, "BwdDragLegs");
        body.while_grappled(0.25);
        assert_eq!(body.moved, Some([9.3, 10.0, 0.0]));
        player.set_do_continue(false);
        assert!(player.putting_down_body);
        player.let_go_of_grappled("LayDownOnBack");
        assert_eq!(player.let_go.take().as_deref(), Some("LayDownOnBack"));
        body.grappler_let_go("LayDownOnBack");
        assert!(!body.being_grappled && !player.grappling);
    }

    #[test]
    fn the_player_glides_to_the_body_and_stays() {
        let mut player = Grapple::default();
        player.accept(at(8.0, 10.0), at(10.0, 10.0), "BwdDrag");
        let node = NodeGrapple {
            name: "pick",
            matching: "GrappledPick",
            offset_forward: -1.2,
            offset_yaw: 0.0,
            tween_in_time: 0.5,
            behaviour: GrappleOffsetBehaviour::NoneTweenInGrappler,
        };
        let mut tween = Tween::default();
        player.while_grappling(node, &[(0.0, 2.0)], &mut tween);
        assert_eq!(player.deferred_offset, [0.0; 3]);
        player.while_grappling(node, &[(0.6, 2.0)], &mut tween);
        assert!(tween.finished);
        assert!((player.deferred_offset[0] - 0.8).abs() < 1.0e-5);
    }
}

//! zombie.core.physics.Transform
use crate::org::joml::matrix3f::Matrix3f;
use crate::org::joml::quaternionf::Quaternionf;
use crate::org::joml::vector3f::Vector3f;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Transform {
    pub basis: Matrix3f,
    pub origin: Vector3f,
}

impl Transform {
    /// zombie.core.physics.Transform.transform
    pub fn transform(&self, v: &Vector3f) -> Vector3f {
        let v = self.basis.transform(v);
        Vector3f::new(
            v.x + self.origin.x,
            v.y + self.origin.y,
            v.z + self.origin.z,
        )
    }
    /// zombie.core.physics.Transform.inverse
    pub fn inverse(&self) -> Transform {
        let basis = self.basis.transpose();
        let o = &self.origin;
        let origin = basis.transform(&Vector3f::new(-o.x, -o.y, -o.z));
        Transform { basis, origin }
    }
    /// zombie.core.physics.Transform.getRotation
    pub fn get_rotation(&self) -> Quaternionf {
        Quaternionf::from_unnormalized(&self.basis)
    }
    /// zombie.core.physics.Transform.setRotation
    pub fn set_rotation(&mut self, q: &Quaternionf) {
        self.basis = Matrix3f::rotation(q);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A quarter turn about the height axis takes the car's forward (+z) to +x, and `inverse` takes it back.
    #[test]
    fn a_quarter_turn_and_back() {
        let mut t = Transform::default();
        let mut q = Quaternionf::default();
        q.set_angle_axis(std::f32::consts::FRAC_PI_2, 0.0, 1.0, 0.0);
        t.set_rotation(&q);
        t.origin = Vector3f::new(10.0, 2.0, 20.0);
        let p = t.transform(&Vector3f::new(0.0, 0.0, 3.0));
        assert!((p.x - 13.0).abs() < 1e-5 && (p.y - 2.0).abs() < 1e-5 && (p.z - 20.0).abs() < 1e-5);
        let back = t.inverse().transform(&p);
        assert!(back.x.abs() < 1e-5 && back.y.abs() < 1e-5 && (back.z - 3.0).abs() < 1e-5);
        assert!((t.get_rotation().y - q.y).abs() < 1e-6);
    }
}

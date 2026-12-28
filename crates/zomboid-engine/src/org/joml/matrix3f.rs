//! org.joml.Matrix3f (JOML, bundled in the game's jar): the part zombie.core.physics.Transform reaches.
use super::quaternionf::Quaternionf;
use super::vector3f::Vector3f;

/// The columns: `m.0[c][r]` is JOML's `m{c}{r}`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Matrix3f(pub [[f32; 3]; 3]);

impl Default for Matrix3f {
    fn default() -> Self {
        Matrix3f([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]])
    }
}

impl Matrix3f {
    /// org.joml.Matrix3f.rotation(Quaternionfc): the quaternion is not normalized first.
    pub fn rotation(q: &Quaternionf) -> Matrix3f {
        let Quaternionf { x, y, z, w } = *q;
        let (w2, x2, y2, z2) = (w * w, x * x, y * y, z * z);
        let (zw, xy, xz, yw, yz, xw) = (z * w, x * y, x * z, y * w, y * z, x * w);
        let (dzw, dxy, dxz) = (zw + zw, xy + xy, xz + xz);
        let (dyw, dyz, dxw) = (yw + yw, yz + yz, xw + xw);
        Matrix3f([
            [w2 + x2 - z2 - y2, dxy + dzw, dxz - dyw],
            [-dzw + dxy, y2 - z2 + w2 - x2, dyz + dxw],
            [dyw + dxz, dyz - dxw, z2 - y2 - x2 + w2],
        ])
    }
    /// org.joml.Matrix3f.transform(Vector3f)
    pub fn transform(&self, v: &Vector3f) -> Vector3f {
        let m = &self.0;
        let row = |r: usize| m[0][r] * v.x + (m[1][r] * v.y + m[2][r] * v.z);
        Vector3f::new(row(0), row(1), row(2))
    }
    /// org.joml.Matrix3f.transpose
    pub fn transpose(&self) -> Matrix3f {
        let m = &self.0;
        Matrix3f(std::array::from_fn(|c| std::array::from_fn(|r| m[r][c])))
    }
    /// org.joml.Matrix3f.getColumn
    pub fn get_column(&self, c: usize) -> Vector3f {
        let [x, y, z] = self.0[c];
        Vector3f::new(x, y, z)
    }
}

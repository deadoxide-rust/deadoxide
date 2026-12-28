//! org.joml.Matrix4f (JOML, bundled in the game's jar; not in `decompiled/`, read from the jar's class with Vineflower):
//! the part the world map's view reaches (WorldMapRenderer.calcMatrices, uiToScene, sceneToUI, getCameraRay).
//!
//! `Math.fma(a, b, c)` is `a * b + c` with two roundings: `Runtime.HAS_Math_fma` is `Options.USE_MATH_FMA &&
//! hasMathFma()` and `joml.useMathFma` is unset. `properties` is JOML's bit set (1 perspective, 2 affine, 4 identity,
//! 8 translation, 16 orthonormal) that picks the branch of `mul` and `invert`. Not ported: the perspective branches
//! (`mulPerspectiveAffine`, `invertPerspective`); nothing that reaches this module sets bit 1.
use super::quaternionf::Quaternionf;
use crate::java_fdlibm;

/// org.joml.Matrix4f, column-major fields `mCR` (column C, row R).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Matrix4f {
    pub m00: f32,
    pub m01: f32,
    pub m02: f32,
    pub m03: f32,
    pub m10: f32,
    pub m11: f32,
    pub m12: f32,
    pub m13: f32,
    pub m20: f32,
    pub m21: f32,
    pub m22: f32,
    pub m23: f32,
    pub m30: f32,
    pub m31: f32,
    pub m32: f32,
    pub m33: f32,
    pub properties: i32,
}

const PROPERTY_PERSPECTIVE: i32 = 1;
const PROPERTY_AFFINE: i32 = 2;
const PROPERTY_IDENTITY: i32 = 4;
const PROPERTY_TRANSLATION: i32 = 8;
const PROPERTY_ORTHONORMAL: i32 = 16;

/// org.joml.Math.fma(float, float, float) without `joml.useMathFma`: `a * b + c`.
fn fma(a: f32, b: f32, c: f32) -> f32 {
    a * b + c
}

/// org.joml.Math.sin(float): `(float) java.lang.Math.sin(rad)`.
pub(super) fn sin(rad: f32) -> f32 {
    java_fdlibm::sin(f64::from(rad)) as f32
}

/// org.joml.Math.cosFromSin(float, float) without `joml.fastmath` (cosFromSinInternal).
pub(super) fn cos_from_sin(sin: f32, angle: f32) -> f32 {
    let cos = java_fdlibm::sqrt(f64::from(1.0f32 - sin * sin)) as f32;
    let pi2 = std::f64::consts::PI as f32 * 2.0;
    let a = angle + (std::f64::consts::FRAC_PI_2) as f32;
    let mut b = a
        - ((a / (std::f64::consts::PI * 2.0) as f32) as i32) as f32
            * (std::f64::consts::PI * 2.0) as f32;
    if f64::from(b) < 0.0 {
        b += pi2;
    }
    if b >= std::f64::consts::PI as f32 {
        -cos
    } else {
        cos
    }
}

impl Default for Matrix4f {
    /// org.joml.Matrix4f.<init>(): the identity, properties 30.
    fn default() -> Self {
        Matrix4f {
            m00: 1.0,
            m01: 0.0,
            m02: 0.0,
            m03: 0.0,
            m10: 0.0,
            m11: 1.0,
            m12: 0.0,
            m13: 0.0,
            m20: 0.0,
            m21: 0.0,
            m22: 1.0,
            m23: 0.0,
            m30: 0.0,
            m31: 0.0,
            m32: 0.0,
            m33: 1.0,
            properties: PROPERTY_IDENTITY
                | PROPERTY_TRANSLATION
                | PROPERTY_AFFINE
                | PROPERTY_ORTHONORMAL,
        }
    }
}

impl Matrix4f {
    /// org.joml.Matrix4f.identity: nothing when already flagged identity.
    pub fn identity(&mut self) -> &mut Self {
        if self.properties & PROPERTY_IDENTITY == 0 {
            *self = Matrix4f::default();
        }
        self
    }

    /// org.joml.Matrix4f.set(Matrix4fc): the sixteen values and the properties.
    pub fn set(&mut self, m: &Matrix4f) -> &mut Self {
        *self = *m;
        self
    }

    /// org.joml.Matrix4f.set(Quaternionfc), its rotation(Quaternionfc): the quaternion is not normalized first.
    pub fn rotation(q: &Quaternionf) -> Matrix4f {
        let Quaternionf { x, y, z, w } = *q;
        let (w2, x2, y2, z2) = (w * w, x * x, y * y, z * z);
        let (zw, xy, xz, yw, yz, xw) = (z * w, x * y, x * z, y * w, y * z, x * w);
        let (dzw, dxy, dxz) = (zw + zw, xy + xy, xz + xz);
        let (dyw, dyz, dxw) = (yw + yw, yz + yz, xw + xw);
        Matrix4f {
            m00: w2 + x2 - z2 - y2,
            m01: dxy + dzw,
            m02: dxz - dyw,
            m10: -dzw + dxy,
            m11: y2 - z2 + w2 - x2,
            m12: dyz + dxw,
            m20: dyw + dxz,
            m21: dyz - dxw,
            m22: z2 - y2 - x2 + w2,
            properties: PROPERTY_AFFINE | PROPERTY_ORTHONORMAL,
            ..Matrix4f::default()
        }
    }

    /// org.joml.Matrix4f.setOrtho(left, right, bottom, top, zNear, zFar) (`zZeroToOne` false): `MemUtil.identity`
    /// unless flagged identity, then the scale and translation terms, properties 2.
    pub fn set_ortho(
        &mut self,
        left: f32,
        right: f32,
        bottom: f32,
        top: f32,
        z_near: f32,
        z_far: f32,
    ) -> &mut Self {
        if self.properties & PROPERTY_IDENTITY == 0 {
            *self = Matrix4f::default();
        }
        self.m00 = 2.0 / (right - left);
        self.m11 = 2.0 / (top - bottom);
        self.m22 = 2.0 / (z_near - z_far);
        self.m30 = (right + left) / (left - right);
        self.m31 = (top + bottom) / (bottom - top);
        self.m32 = (z_far + z_near) / (z_near - z_far);
        self.properties = PROPERTY_AFFINE;
        self
    }

    /// org.joml.Matrix4f.rotateXYZ(angleX, angleY, angleZ): on an identity matrix `rotationXYZ`, on a translation
    /// `rotationXYZ` then the translation back, on an affine one `rotateAffineXYZ`, else rotateXYZInternal.
    pub fn rotate_xyz(&mut self, angle_x: f32, angle_y: f32, angle_z: f32) -> &mut Self {
        if self.properties & PROPERTY_IDENTITY != 0 {
            self.rotation_xyz(angle_x, angle_y, angle_z)
        } else if self.properties & PROPERTY_TRANSLATION != 0 {
            let (tx, ty, tz) = (self.m30, self.m31, self.m32);
            self.rotation_xyz(angle_x, angle_y, angle_z);
            self.m30 = tx;
            self.m31 = ty;
            self.m32 = tz;
            self.properties &= !(PROPERTY_PERSPECTIVE | PROPERTY_IDENTITY);
            self
        } else {
            self.rotate_xyz_internal(
                angle_x,
                angle_y,
                angle_z,
                self.properties & PROPERTY_AFFINE != 0,
            )
        }
    }

    /// org.joml.Matrix4f.rotationXYZ: `MemUtil.identity` unless flagged identity, then the rotation, properties 18.
    pub fn rotation_xyz(&mut self, angle_x: f32, angle_y: f32, angle_z: f32) -> &mut Self {
        let sin_x = sin(angle_x);
        let cos_x = cos_from_sin(sin_x, angle_x);
        let sin_y = sin(angle_y);
        let cos_y = cos_from_sin(sin_y, angle_y);
        let sin_z = sin(angle_z);
        let cos_z = cos_from_sin(sin_z, angle_z);
        if self.properties & PROPERTY_IDENTITY == 0 {
            *self = Matrix4f::default();
        }
        let nm01 = -sin_x * -sin_y;
        let nm02 = cos_x * -sin_y;
        self.m20 = sin_y;
        self.m21 = -sin_x * cos_y;
        self.m22 = cos_x * cos_y;
        self.m00 = cos_y * cos_z;
        self.m01 = nm01 * cos_z + cos_x * sin_z;
        self.m02 = nm02 * cos_z + sin_x * sin_z;
        self.m10 = cos_y * -sin_z;
        self.m11 = nm01 * -sin_z + cos_x * cos_z;
        self.m12 = nm02 * -sin_z + sin_x * cos_z;
        self.properties = PROPERTY_AFFINE | PROPERTY_ORTHONORMAL;
        self
    }

    /// org.joml.Matrix4f.rotateXYZInternal / rotateAffineXYZInternal: the same products; the affine one keeps
    /// m03/m13/m23 at 0; both keep m3x and their properties lose identity, perspective and translation.
    fn rotate_xyz_internal(
        &mut self,
        angle_x: f32,
        angle_y: f32,
        angle_z: f32,
        affine: bool,
    ) -> &mut Self {
        let sin_x = sin(angle_x);
        let cos_x = cos_from_sin(sin_x, angle_x);
        let sin_y = sin(angle_y);
        let cos_y = cos_from_sin(sin_y, angle_y);
        let sin_z = sin(angle_z);
        let cos_z = cos_from_sin(sin_z, angle_z);
        let (m_sin_x, m_sin_y, m_sin_z) = (-sin_x, -sin_y, -sin_z);
        let s = *self;
        let nm10 = s.m10 * cos_x + s.m20 * sin_x;
        let nm11 = s.m11 * cos_x + s.m21 * sin_x;
        let nm12 = s.m12 * cos_x + s.m22 * sin_x;
        let nm13 = s.m13 * cos_x + s.m23 * sin_x;
        let nm20 = s.m10 * m_sin_x + s.m20 * cos_x;
        let nm21 = s.m11 * m_sin_x + s.m21 * cos_x;
        let nm22 = s.m12 * m_sin_x + s.m22 * cos_x;
        let nm23 = s.m13 * m_sin_x + s.m23 * cos_x;
        let nm00 = s.m00 * cos_y + nm20 * m_sin_y;
        let nm01 = s.m01 * cos_y + nm21 * m_sin_y;
        let nm02 = s.m02 * cos_y + nm22 * m_sin_y;
        let nm03 = s.m03 * cos_y + nm23 * m_sin_y;
        self.m20 = s.m00 * sin_y + nm20 * cos_y;
        self.m21 = s.m01 * sin_y + nm21 * cos_y;
        self.m22 = s.m02 * sin_y + nm22 * cos_y;
        self.m00 = nm00 * cos_z + nm10 * sin_z;
        self.m01 = nm01 * cos_z + nm11 * sin_z;
        self.m02 = nm02 * cos_z + nm12 * sin_z;
        self.m10 = nm00 * m_sin_z + nm10 * cos_z;
        self.m11 = nm01 * m_sin_z + nm11 * cos_z;
        self.m12 = nm02 * m_sin_z + nm12 * cos_z;
        if affine {
            self.m03 = 0.0;
            self.m13 = 0.0;
            self.m23 = 0.0;
        } else {
            self.m23 = s.m03 * sin_y + nm23 * cos_y;
            self.m03 = nm03 * cos_z + nm13 * sin_z;
            self.m13 = nm03 * m_sin_z + nm13 * cos_z;
        }
        self.properties &= !(PROPERTY_PERSPECTIVE | PROPERTY_IDENTITY | PROPERTY_TRANSLATION);
        self
    }

    /// org.joml.Matrix4f.mul(Matrix4fc): `this = this * right`, by the properties of both.
    pub fn mul(&mut self, right: &Matrix4f) -> &mut Self {
        let this = *self;
        if this.properties & PROPERTY_IDENTITY != 0 {
            *self = *right;
        } else if right.properties & PROPERTY_IDENTITY != 0 {
            // dest.set(this)
        } else if this.properties & PROPERTY_TRANSLATION != 0
            && right.properties & PROPERTY_AFFINE != 0
        {
            self.mul_translation_affine(&this, right);
        } else if this.properties & PROPERTY_AFFINE != 0 && right.properties & PROPERTY_AFFINE != 0
        {
            self.mul_affine(&this, right);
        } else if right.properties & PROPERTY_AFFINE != 0 {
            // mulPerspectiveAffine (perspective, not reached) and mulAffineR
            self.mul_affine_r(&this, right);
        } else {
            self.mul0(&this, right);
        }
        self
    }

    /// org.joml.Matrix4f.mulTranslationAffine
    fn mul_translation_affine(&mut self, this: &Matrix4f, right: &Matrix4f) {
        *self = Matrix4f {
            m00: right.m00,
            m01: right.m01,
            m02: right.m02,
            m03: this.m03,
            m10: right.m10,
            m11: right.m11,
            m12: right.m12,
            m13: this.m13,
            m20: right.m20,
            m21: right.m21,
            m22: right.m22,
            m23: this.m23,
            m30: right.m30 + this.m30,
            m31: right.m31 + this.m31,
            m32: right.m32 + this.m32,
            m33: this.m33,
            properties: PROPERTY_AFFINE | right.properties & PROPERTY_ORTHONORMAL,
        };
    }

    /// org.joml.Matrix4f.mulAffine
    fn mul_affine(&mut self, t: &Matrix4f, r: &Matrix4f) {
        *self = Matrix4f {
            m00: fma(t.m00, r.m00, fma(t.m10, r.m01, t.m20 * r.m02)),
            m01: fma(t.m01, r.m00, fma(t.m11, r.m01, t.m21 * r.m02)),
            m02: fma(t.m02, r.m00, fma(t.m12, r.m01, t.m22 * r.m02)),
            m03: t.m03,
            m10: fma(t.m00, r.m10, fma(t.m10, r.m11, t.m20 * r.m12)),
            m11: fma(t.m01, r.m10, fma(t.m11, r.m11, t.m21 * r.m12)),
            m12: fma(t.m02, r.m10, fma(t.m12, r.m11, t.m22 * r.m12)),
            m13: t.m13,
            m20: fma(t.m00, r.m20, fma(t.m10, r.m21, t.m20 * r.m22)),
            m21: fma(t.m01, r.m20, fma(t.m11, r.m21, t.m21 * r.m22)),
            m22: fma(t.m02, r.m20, fma(t.m12, r.m21, t.m22 * r.m22)),
            m23: t.m23,
            m30: fma(t.m00, r.m30, fma(t.m10, r.m31, fma(t.m20, r.m32, t.m30))),
            m31: fma(t.m01, r.m30, fma(t.m11, r.m31, fma(t.m21, r.m32, t.m31))),
            m32: fma(t.m02, r.m30, fma(t.m12, r.m31, fma(t.m22, r.m32, t.m32))),
            m33: t.m33,
            properties: PROPERTY_AFFINE | t.properties & r.properties & PROPERTY_ORTHONORMAL,
        };
    }

    /// org.joml.Matrix4f.mulAffineR
    fn mul_affine_r(&mut self, t: &Matrix4f, r: &Matrix4f) {
        *self = Matrix4f {
            m00: fma(t.m00, r.m00, fma(t.m10, r.m01, t.m20 * r.m02)),
            m01: fma(t.m01, r.m00, fma(t.m11, r.m01, t.m21 * r.m02)),
            m02: fma(t.m02, r.m00, fma(t.m12, r.m01, t.m22 * r.m02)),
            m03: fma(t.m03, r.m00, fma(t.m13, r.m01, t.m23 * r.m02)),
            m10: fma(t.m00, r.m10, fma(t.m10, r.m11, t.m20 * r.m12)),
            m11: fma(t.m01, r.m10, fma(t.m11, r.m11, t.m21 * r.m12)),
            m12: fma(t.m02, r.m10, fma(t.m12, r.m11, t.m22 * r.m12)),
            m13: fma(t.m03, r.m10, fma(t.m13, r.m11, t.m23 * r.m12)),
            m20: fma(t.m00, r.m20, fma(t.m10, r.m21, t.m20 * r.m22)),
            m21: fma(t.m01, r.m20, fma(t.m11, r.m21, t.m21 * r.m22)),
            m22: fma(t.m02, r.m20, fma(t.m12, r.m21, t.m22 * r.m22)),
            m23: fma(t.m03, r.m20, fma(t.m13, r.m21, t.m23 * r.m22)),
            m30: fma(t.m00, r.m30, fma(t.m10, r.m31, fma(t.m20, r.m32, t.m30))),
            m31: fma(t.m01, r.m30, fma(t.m11, r.m31, fma(t.m21, r.m32, t.m31))),
            m32: fma(t.m02, r.m30, fma(t.m12, r.m31, fma(t.m22, r.m32, t.m32))),
            m33: fma(t.m03, r.m30, fma(t.m13, r.m31, fma(t.m23, r.m32, t.m33))),
            properties: t.properties & -30,
        };
    }

    /// org.joml.Matrix4f.mul0
    fn mul0(&mut self, t: &Matrix4f, r: &Matrix4f) {
        let c = |a0: f32, a1: f32, a2: f32, a3: f32, b0: f32, b1: f32, b2: f32, b3: f32| {
            fma(a0, b0, fma(a1, b1, fma(a2, b2, a3 * b3)))
        };
        *self = Matrix4f {
            m00: c(t.m00, t.m10, t.m20, t.m30, r.m00, r.m01, r.m02, r.m03),
            m01: c(t.m01, t.m11, t.m21, t.m31, r.m00, r.m01, r.m02, r.m03),
            m02: c(t.m02, t.m12, t.m22, t.m32, r.m00, r.m01, r.m02, r.m03),
            m03: c(t.m03, t.m13, t.m23, t.m33, r.m00, r.m01, r.m02, r.m03),
            m10: c(t.m00, t.m10, t.m20, t.m30, r.m10, r.m11, r.m12, r.m13),
            m11: c(t.m01, t.m11, t.m21, t.m31, r.m10, r.m11, r.m12, r.m13),
            m12: c(t.m02, t.m12, t.m22, t.m32, r.m10, r.m11, r.m12, r.m13),
            m13: c(t.m03, t.m13, t.m23, t.m33, r.m10, r.m11, r.m12, r.m13),
            m20: c(t.m00, t.m10, t.m20, t.m30, r.m20, r.m21, r.m22, r.m23),
            m21: c(t.m01, t.m11, t.m21, t.m31, r.m20, r.m21, r.m22, r.m23),
            m22: c(t.m02, t.m12, t.m22, t.m32, r.m20, r.m21, r.m22, r.m23),
            m23: c(t.m03, t.m13, t.m23, t.m33, r.m20, r.m21, r.m22, r.m23),
            m30: c(t.m00, t.m10, t.m20, t.m30, r.m30, r.m31, r.m32, r.m33),
            m31: c(t.m01, t.m11, t.m21, t.m31, r.m30, r.m31, r.m32, r.m33),
            m32: c(t.m02, t.m12, t.m22, t.m32, r.m30, r.m31, r.m32, r.m33),
            m33: c(t.m03, t.m13, t.m23, t.m33, r.m30, r.m31, r.m32, r.m33),
            properties: 0,
        };
    }

    /// org.joml.Matrix4f.invert(): by the properties (identity, translation, orthonormal, affine, else the general
    /// inverse; the perspective inverse is not reached).
    pub fn invert(&mut self) -> &mut Self {
        let t = *self;
        if t.properties & PROPERTY_IDENTITY != 0 {
            *self = Matrix4f::default();
        } else if t.properties & PROPERTY_TRANSLATION != 0 {
            self.m30 = -t.m30;
            self.m31 = -t.m31;
            self.m32 = -t.m32;
            self.properties = PROPERTY_AFFINE | PROPERTY_TRANSLATION | PROPERTY_ORTHONORMAL;
        } else if t.properties & PROPERTY_ORTHONORMAL != 0 {
            self.invert_orthonormal(&t);
        } else if t.properties & PROPERTY_AFFINE != 0 {
            self.invert_affine(&t);
        } else {
            self.invert_generic(&t);
        }
        self
    }

    /// org.joml.Matrix4f.invertOrthonormal
    fn invert_orthonormal(&mut self, t: &Matrix4f) {
        let nm30 = -(t.m00 * t.m30 + t.m01 * t.m31 + t.m02 * t.m32);
        let nm31 = -(t.m10 * t.m30 + t.m11 * t.m31 + t.m12 * t.m32);
        let nm32 = -(t.m20 * t.m30 + t.m21 * t.m31 + t.m22 * t.m32);
        *self = Matrix4f {
            m00: t.m00,
            m01: t.m10,
            m02: t.m20,
            m03: 0.0,
            m10: t.m01,
            m11: t.m11,
            m12: t.m21,
            m13: 0.0,
            m20: t.m02,
            m21: t.m12,
            m22: t.m22,
            m23: 0.0,
            m30: nm30,
            m31: nm31,
            m32: nm32,
            m33: 1.0,
            properties: PROPERTY_AFFINE | PROPERTY_ORTHONORMAL,
        };
    }

    /// org.joml.Matrix4f.invertAffine
    fn invert_affine(&mut self, t: &Matrix4f) {
        let m11m00 = t.m00 * t.m11;
        let m10m01 = t.m01 * t.m10;
        let m10m02 = t.m02 * t.m10;
        let m12m00 = t.m00 * t.m12;
        let m12m01 = t.m01 * t.m12;
        let m11m02 = t.m02 * t.m11;
        let det = (m11m00 - m10m01) * t.m22 + (m10m02 - m12m00) * t.m21 + (m12m01 - m11m02) * t.m20;
        let s = 1.0 / det;
        let m10m22 = t.m10 * t.m22;
        let m10m21 = t.m10 * t.m21;
        let m11m22 = t.m11 * t.m22;
        let m11m20 = t.m11 * t.m20;
        let m12m21 = t.m12 * t.m21;
        let m12m20 = t.m12 * t.m20;
        let m20m02 = t.m20 * t.m02;
        let m20m01 = t.m20 * t.m01;
        let m21m02 = t.m21 * t.m02;
        let m21m00 = t.m21 * t.m00;
        let m22m01 = t.m22 * t.m01;
        let m22m00 = t.m22 * t.m00;
        let nm31 = (m20m02 * t.m31 - m20m01 * t.m32 + m21m00 * t.m32 - m21m02 * t.m30
            + m22m01 * t.m30
            - m22m00 * t.m31)
            * s;
        let nm32 = (m11m02 * t.m30 - m12m01 * t.m30 + m12m00 * t.m31 - m10m02 * t.m31
            + m10m01 * t.m32
            - m11m00 * t.m32)
            * s;
        *self = Matrix4f {
            m00: (m11m22 - m12m21) * s,
            m01: (m21m02 - m22m01) * s,
            m02: (m12m01 - m11m02) * s,
            m03: 0.0,
            m10: (m12m20 - m10m22) * s,
            m11: (m22m00 - m20m02) * s,
            m12: (m10m02 - m12m00) * s,
            m13: 0.0,
            m20: (m10m21 - m11m20) * s,
            m21: (m20m01 - m21m00) * s,
            m22: (m11m00 - m10m01) * s,
            m23: 0.0,
            m30: (m10m22 * t.m31 - m10m21 * t.m32 + m11m20 * t.m32 - m11m22 * t.m30
                + m12m21 * t.m30
                - m12m20 * t.m31)
                * s,
            m31: nm31,
            m32: nm32,
            m33: 1.0,
            properties: PROPERTY_AFFINE,
        };
    }

    /// org.joml.Matrix4f.invertGenericThis
    fn invert_generic(&mut self, t: &Matrix4f) {
        let a = t.m00 * t.m11 - t.m01 * t.m10;
        let b = t.m00 * t.m12 - t.m02 * t.m10;
        let c = t.m00 * t.m13 - t.m03 * t.m10;
        let d = t.m01 * t.m12 - t.m02 * t.m11;
        let e = t.m01 * t.m13 - t.m03 * t.m11;
        let f = t.m02 * t.m13 - t.m03 * t.m12;
        let g = t.m20 * t.m31 - t.m21 * t.m30;
        let h = t.m20 * t.m32 - t.m22 * t.m30;
        let i = t.m20 * t.m33 - t.m23 * t.m30;
        let j = t.m21 * t.m32 - t.m22 * t.m31;
        let k = t.m21 * t.m33 - t.m23 * t.m31;
        let l = t.m22 * t.m33 - t.m23 * t.m32;
        let mut det = a * l - b * k + c * j + d * i - e * h + f * g;
        det = 1.0 / det;
        *self = Matrix4f {
            m00: fma(t.m11, l, fma(-t.m12, k, t.m13 * j)) * det,
            m01: fma(-t.m01, l, fma(t.m02, k, -t.m03 * j)) * det,
            m02: fma(t.m31, f, fma(-t.m32, e, t.m33 * d)) * det,
            m03: fma(-t.m21, f, fma(t.m22, e, -t.m23 * d)) * det,
            m10: fma(-t.m10, l, fma(t.m12, i, -t.m13 * h)) * det,
            m11: fma(t.m00, l, fma(-t.m02, i, t.m03 * h)) * det,
            m12: fma(-t.m30, f, fma(t.m32, c, -t.m33 * b)) * det,
            m13: fma(t.m20, f, fma(-t.m22, c, t.m23 * b)) * det,
            m20: fma(t.m10, k, fma(-t.m11, i, t.m13 * g)) * det,
            m21: fma(-t.m00, k, fma(t.m01, i, -t.m03 * g)) * det,
            m22: fma(t.m30, e, fma(-t.m31, c, t.m33 * a)) * det,
            m23: fma(-t.m20, e, fma(t.m21, c, -t.m23 * a)) * det,
            m30: fma(-t.m10, j, fma(t.m11, h, -t.m12 * g)) * det,
            m31: fma(t.m00, j, fma(-t.m01, h, t.m02 * g)) * det,
            m32: fma(-t.m30, d, fma(t.m31, b, -t.m32 * a)) * det,
            m33: fma(t.m20, d, fma(-t.m21, b, t.m22 * a)) * det,
            properties: 0,
        };
    }

    /// org.joml.Matrix4f.unprojectInv(winX, winY, winZ, viewport, dest): this is already the inverse.
    pub fn unproject_inv(
        &self,
        win_x: f32,
        win_y: f32,
        win_z: f32,
        viewport: [i32; 4],
    ) -> [f32; 3] {
        let ndc_x = (win_x - viewport[0] as f32) / viewport[2] as f32 * 2.0 - 1.0;
        let ndc_y = (win_y - viewport[1] as f32) / viewport[3] as f32 * 2.0 - 1.0;
        let ndc_z = win_z + win_z - 1.0;
        let inv_w = 1.0 / (self.m03 * ndc_x + self.m13 * ndc_y + self.m23 * ndc_z + self.m33);
        [
            (self.m00 * ndc_x + self.m10 * ndc_y + self.m20 * ndc_z + self.m30) * inv_w,
            (self.m01 * ndc_x + self.m11 * ndc_y + self.m21 * ndc_z + self.m31) * inv_w,
            (self.m02 * ndc_x + self.m12 * ndc_y + self.m22 * ndc_z + self.m32) * inv_w,
        ]
    }

    /// org.joml.Matrix4f.project(x, y, z, viewport, Vector3f): window coordinates.
    pub fn project(&self, x: f32, y: f32, z: f32, viewport: [i32; 4]) -> [f32; 3] {
        let inv_w = 1.0 / (self.m03 * x + self.m13 * y + self.m23 * z + self.m33);
        let nx = (self.m00 * x + self.m10 * y + self.m20 * z + self.m30) * inv_w;
        let ny = (self.m01 * x + self.m11 * y + self.m21 * z + self.m31) * inv_w;
        let nz = (self.m02 * x + self.m12 * y + self.m22 * z + self.m32) * inv_w;
        [
            (nx * 0.5 + 0.5) * viewport[2] as f32 + viewport[0] as f32,
            (ny * 0.5 + 0.5) * viewport[3] as f32 + viewport[1] as f32,
            (1.0 + nz) * 0.5,
        ]
    }
}

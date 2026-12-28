//! CPU reference for the original software skinning path. Also supplies
//! reference positions/normals for a future GPU implementation.
use super::vertex_buffer_object::{VertexArray, VertexType};
use crate::org::lwjgl::util::vector::{matrix4f::Matrix4f, vector3f::Vector3f};

/// zombie.core.skinnedmodel.HelperFunctions.TransformVertices / ApplyBlendBone:
/// all four indices are resolved in order, even for zero weight. Normals are
/// transformed without translation; the original does not renormalize them.
pub fn skin_vertex(
    position: Vector3f,
    normal: Vector3f,
    weights: [f32; 4],
    indices: [usize; 4],
    palette: &[Matrix4f],
) -> Result<(Vector3f, Vector3f), String> {
    let mut p = Vector3f::of(0., 0., 0.);
    let mut n = p;
    for (weight, index) in weights.into_iter().zip(indices) {
        let m = palette
            .get(index)
            .ok_or_else(|| format!("skinning bone index {index} is out of range"))?;
        if weight > 0.0 {
            let x = m.m00 * position.x + m.m01 * position.y + m.m02 * position.z + m.m03;
            let y = m.m10 * position.x + m.m11 * position.y + m.m12 * position.z + m.m13;
            let z = m.m20 * position.x + m.m21 * position.y + m.m22 * position.z + m.m23;
            p.x += x * weight;
            p.y += y * weight;
            p.z += z * weight;
            let x = m.m00 * normal.x + m.m01 * normal.y + m.m02 * normal.z;
            let y = m.m10 * normal.x + m.m11 * normal.y + m.m12 * normal.z;
            let z = m.m20 * normal.x + m.m21 * normal.y + m.m22 * normal.z;
            n.x += x * weight;
            n.y += y * weight;
            n.z += z * weight;
        }
    }
    Ok((p, n))
}

/// zombie.core.skinnedmodel.HelperFunctions.TransformVertices: adapter for the
/// imported interleaved vertex array. Retains UVs, indices and other attributes.
pub fn skin_vertices(vertices: &VertexArray, palette: &[Matrix4f]) -> Result<VertexArray, String> {
    let element = |kind, bytes| {
        let i = vertices.format.index_of(kind);
        let e = vertices
            .format
            .elements
            .get(i as usize)
            .ok_or_else(|| format!("missing {kind:?}"))?;
        if e.byte_size < bytes
            || e.byte_offset < 0
            || e.byte_offset > vertices.format.stride - bytes
        {
            return Err(format!("invalid {kind:?} layout"));
        }
        Ok(i as usize)
    };
    let p = element(VertexType::VertexArray, 12)?;
    let n = element(VertexType::NormalArray, 12)?;
    let w = element(VertexType::BlendWeightArray, 16)?;
    let b = element(VertexType::BlendIndexArray, 16)?;
    let size = i64::from(vertices.num_vertices) * i64::from(vertices.format.stride);
    if vertices.num_vertices < 0
        || vertices.format.stride <= 0
        || size as u64 != vertices.buffer.len() as u64
        || size > i64::from(i32::MAX)
    {
        return Err("invalid vertex array size".into());
    }
    let mut out = vertices.clone();
    for i in 0..vertices.num_vertices {
        let v3 = |e| {
            Vector3f::of(
                vertices.get_element_float(i, e, 0),
                vertices.get_element_float(i, e, 1),
                vertices.get_element_float(i, e, 2),
            )
        };
        let weights = std::array::from_fn(|k| vertices.get_element_float(i, w, k as i32));
        let mut indices = [0; 4];
        for (k, index) in indices.iter_mut().enumerate() {
            let f = vertices.get_element_float(i, b, k as i32);
            if !f.is_finite() || f < 0.0 || f.fract() != 0.0 || f >= palette.len() as f32 {
                return Err(format!("invalid bone index {f} at vertex {i}"));
            }
            *index = f as usize;
        }
        let (pos, norm) = skin_vertex(v3(p), v3(n), weights, indices, palette)?;
        out.set_element3(i, p, pos.x, pos.y, pos.z);
        out.set_element3(i, n, norm.x, norm.y, norm.z);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zombie::core::skinnedmodel::model::vertex_buffer_object::VertexFormat;

    #[test]
    fn deforms_imported_layout_without_mutating_source_or_uv() -> Result<(), String> {
        let mut fmt = VertexFormat::new(5);
        for (i, (kind, size)) in [
            (VertexType::VertexArray, 12),
            (VertexType::NormalArray, 12),
            (VertexType::BlendWeightArray, 16),
            (VertexType::BlendIndexArray, 16),
            (VertexType::TextureCoordArray, 8),
        ]
        .into_iter()
        .enumerate()
        {
            fmt.set_element(i, kind, size);
        }
        fmt.calculate();
        let mut source = VertexArray::new(&fmt, 1)?;
        source.set_element3(0, 0, 2., 3., 4.);
        source.set_element3(0, 1, 1., 0., 0.);
        source.set_element4(0, 2, 0.25, 0.75, 0., 0.);
        source.set_element4(0, 3, 0., 1., 0., 0.);
        source.set_element2(0, 4, 0.125, 0.75);
        let moved = Matrix4f {
            m00: 0.,
            m01: -1.,
            m10: 1.,
            m11: 0.,
            m03: 8.,
            ..Matrix4f::new()
        };
        let result = skin_vertices(&source, &[Matrix4f::new(), moved])?;
        assert_eq!(
            [
                result.get_element_float(0, 0, 0),
                result.get_element_float(0, 0, 1),
                result.get_element_float(0, 0, 2)
            ],
            [4.25, 2.25, 4.]
        );
        assert_eq!(
            [
                result.get_element_float(0, 1, 0),
                result.get_element_float(0, 1, 1),
                result.get_element_float(0, 1, 2)
            ],
            [0.25, 0.75, 0.]
        );
        assert_eq!(source.get_element_float(0, 0, 0), 2.);
        assert_eq!(&result.buffer[24..], &source.buffer[24..]);
        assert!(skin_vertices(&source, &[Matrix4f::new()]).is_err());
        Ok(())
    }
}

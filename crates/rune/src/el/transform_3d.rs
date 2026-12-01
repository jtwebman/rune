//! `El::transform_3d`: a 4×4 transform with perspective, and `El::backface_hidden`.

use super::El;

/// A 4×4 transform in points, about the element's [`origin`](El::origin), with x right, y down
/// and z toward the viewer, as CSS `matrix3d` reads it. Products read left to right as CSS
/// transform lists and Flutter's `Matrix4` cascades do: in `perspective(800.0) * rotate_y(a)`
/// the turn applies first.
///
/// ```
/// use rune::Transform3d;
///
/// let flip = Transform3d::perspective(1000.0) * Transform3d::rotate_y(0.4);
/// let card = Transform3d::from_cols_array(flip.to_cols_array());
/// assert_eq!(card, flip);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform3d {
    /// Column-major, `m[col * 4 + row]`.
    m: [f32; 16],
}

impl Default for Transform3d {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform3d {
    pub const IDENTITY: Self = Self { m: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0] };

    /// From 16 column-major values, as CSS `matrix3d()` and Flutter's `Matrix4.storage` list them.
    pub fn from_cols_array(m: [f32; 16]) -> Self {
        Self { m }
    }

    pub fn to_cols_array(self) -> [f32; 16] {
        self.m
    }

    fn with(entries: &[(usize, usize, f32)]) -> Self {
        let mut t = Self::IDENTITY;
        for &(row, col, v) in entries {
            t.m[col * 4 + row] = v;
        }
        t
    }

    /// CSS `perspective(d)`: the eye `d` points in front of the plane. Not finite or not above
    /// zero is no perspective.
    pub fn perspective(d: f32) -> Self {
        if d.is_finite() && d > 0.0 { Self::with(&[(3, 2, -1.0 / d)]) } else { Self::IDENTITY }
    }

    /// Turns `radians` about the x axis: positive tips the top edge away from the viewer.
    pub fn rotate_x(radians: f32) -> Self {
        let (s, c) = radians.sin_cos();
        Self::with(&[(1, 1, c), (1, 2, -s), (2, 1, s), (2, 2, c)])
    }

    /// Turns `radians` about the y axis: positive swings the right edge away from the viewer.
    pub fn rotate_y(radians: f32) -> Self {
        let (s, c) = radians.sin_cos();
        Self::with(&[(0, 0, c), (0, 2, s), (2, 0, -s), (2, 2, c)])
    }

    /// Turns `radians` clockwise in the plane, as [`El::rotate`] does.
    pub fn rotate_z(radians: f32) -> Self {
        let (s, c) = radians.sin_cos();
        Self::with(&[(0, 0, c), (0, 1, -s), (1, 0, s), (1, 1, c)])
    }

    pub fn translate(x: f32, y: f32, z: f32) -> Self {
        Self::with(&[(0, 3, x), (1, 3, y), (2, 3, z)])
    }

    pub fn scale(x: f32, y: f32, z: f32) -> Self {
        Self::with(&[(0, 0, x), (1, 1, y), (2, 2, z)])
    }

    pub(crate) fn is_identity(&self) -> bool {
        *self == Self::IDENTITY
    }

    pub(crate) fn is_finite(&self) -> bool {
        self.m.iter().all(|v| v.is_finite())
    }
}

impl std::ops::Mul for Transform3d {
    type Output = Self;

    fn mul(self, rhs: Self) -> Self {
        let (a, b) = (self.m, rhs.m);
        Self { m: std::array::from_fn(|k| {
            let (col, row) = (k / 4, k % 4);
            (0..4).map(|i| a[i * 4 + row] * b[col * 4 + i]).sum()
        }) }
    }
}

impl El {
    /// Draw this element and everything in it through `t`, a 4×4 transform with perspective
    /// about its [`origin`](Self::origin), like CSS `transform` with `transform-style: flat`:
    /// the subtree draws upright into its own layer, and that layer is projected onto the
    /// window exactly, a homography per pixel, not a skew. Children flatten into this
    /// element's plane, so a child's own `transform_3d` projects within it; to share one
    /// perspective, give siblings the composed transform. Layout keeps the upright box. Hit
    /// testing maps the pointer back through the projection, and clips from above apply on
    /// screen after it, while the element's own clips apply upright inside. It applies after
    /// [`Self::rotate`] and lands at once: no spring, so drive it from the view. Not finite is
    /// the identity.
    pub fn transform_3d(mut self, t: Transform3d) -> Self {
        let t = (t.is_finite() && !t.is_identity()).then_some(t);
        if t.is_some() || !self.vis.cold.is_empty() {
            self.vis.cold_mut().transform_3d = t;
        }
        self
    }

    /// Paint nothing and take no hits while this element draws mirrored on screen, which is
    /// when the transforms on it and above it show its back, like CSS
    /// `backface-visibility: hidden`. A card's two faces each take it, the back turned by
    /// `rotate_y(PI)`, and the turn shows whichever faces the viewer.
    pub fn backface_hidden(mut self, hidden: bool) -> Self {
        if hidden || !self.vis.cold.is_empty() {
            self.vis.cold_mut().backface_hidden = hidden;
        }
        self
    }
}

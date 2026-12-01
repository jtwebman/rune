- **Elements can turn in 3D with perspective.** `El::transform_3d(Transform3d)` draws an element
  and its subtree through a 4×4 transform about its origin (`perspective`, `rotate_x`,
  `rotate_y`, `rotate_z`, `translate`, `scale`, multiplied left to right as CSS transform lists
  and Flutter's `Matrix4` cascades read, or any column-major matrix with `from_cols_array`). The
  subtree draws upright into its own layer and the layer composite projects it with an exact
  homography per pixel, so hit testing maps the pointer back through the same projection and
  clips from above apply on screen after it. Children flatten into the element's plane, as CSS
  `transform-style: flat`. `El::backface_hidden(true)` paints nothing and takes no hits while the
  transforms on and above an element show its back, so a card's two faces flip with one turn.

- **An element shader under a 3D transform runs over its own element only.** A near-flat
  `El::transform_3d` above an `El::shader` element no longer runs that shader over its whole
  projected layer as well.

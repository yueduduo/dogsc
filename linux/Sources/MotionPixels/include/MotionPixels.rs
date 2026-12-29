//! Public, bounds-checked equivalents of the three MotionPixels.h operations.
#[path = "../BitPlanes.rs"]
mod bit_planes;
#[path = "../MotionPixels.rs"]
mod pixels;
pub use bit_planes::rearrange;
pub use pixels::{delta, opaque};

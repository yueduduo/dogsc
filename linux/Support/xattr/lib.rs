//! zed-async-tar still requests xattr 0.2, which references libc::ENOATTR
//! on Linux. Re-export the maintained implementation of its single used API.
pub use xattr_current::set;

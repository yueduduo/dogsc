//! Link this test to the upstream implementation as a test oracle only.
//! The distributed application contains the Rust implementation.
#[path = "../../Sources/MotionPixels/include/MotionPixels.rs"]
mod rust;
extern "C" {
    fn DogSCMotionBitPlanes(out: *mut u8, bytes: *const u8, len: usize, unpack: bool);
    fn DogSCMotionDelta(out: *mut u8, bytes: *const u8, base: *const u8, len: usize);
    fn DogSCMotionOpaque(bytes: *const u8, len: usize) -> bool;
}
#[test]
fn compare_upstream() {
    for n in [
        0,
        1,
        3,
        4,
        12,
        16,
        17,
        64,
        511,
        512,
        513,
        1024,
        8192,
        (1 << 20) + 512 * 3 + 7,
    ] {
        let src: Vec<u8> = (0..n)
            .map(|i| ((i * 177 + 66) ^ (i >> 3) ^ (i >> 12)) as u8)
            .collect();
        let mut packed = vec![0; n];
        let mut expected = vec![0; n];
        // SAFETY: all pointers refer to disjoint slices of n bytes.
        unsafe { DogSCMotionBitPlanes(expected.as_mut_ptr(), src.as_ptr(), n, false) };
        rust::rearrange(&mut packed, &src, false);
        assert!(expected == packed, "packed {n} bytes");
        let mut restored = vec![0; n];
        rust::rearrange(&mut restored, &packed, true);
        assert_eq!(src, restored);
        unsafe { DogSCMotionDelta(expected.as_mut_ptr(), src.as_ptr(), packed.as_ptr(), n) };
        rust::delta(&mut restored, &src, &packed);
        assert_eq!(restored, expected);
        for data in [&src, &vec![255; n]] {
            assert_eq!(rust::opaque(data), unsafe {
                DogSCMotionOpaque(data.as_ptr(), n)
            });
        }
    }
}

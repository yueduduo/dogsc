//! Match MotionPixels/BitPlanes.c exactly, including block boundaries and the
//! verbatim tail. Each output byte gathers one bit of eight adjacent pixels.
pub fn rearrange(out: &mut [u8], input: &[u8], unpack: bool) {
    assert_eq!(input.len(), out.len());
    const BLOCK: usize = (1 << 20) + 512;
    for (dst, src) in out.chunks_mut(BLOCK).zip(input.chunks(BLOCK)) {
        let stride = src.len() / 512 * 16;
        let n = 32 * stride;
        dst[n..].copy_from_slice(&src[n..]);
        for group in 0..stride {
            for channel in 0..4 {
                let mut bytes = [0u8; 8];
                let pixel = |i: usize| 32 * group + 4 * i + channel;
                let plane = |i: usize| (8 * channel + i) * stride + group;
                for (i, byte) in bytes.iter_mut().enumerate() {
                    *byte = src[if unpack { plane(i) } else { pixel(i) }];
                }
                let mut bits = u64::from_le_bytes(bytes);
                // Transpose an 8x8 bit matrix by swapping 1, 2 and 4 bit groups.
                for (shift, mask) in [
                    (7, 0x00aa00aa00aa00aa),
                    (14, 0x0000cccc0000cccc),
                    (28, 0x00000000f0f0f0f0),
                ] {
                    let swap = (bits ^ (bits >> shift)) & mask;
                    bits ^= swap ^ (swap << shift);
                }
                for (i, byte) in bits.to_le_bytes().into_iter().enumerate() {
                    dst[if unpack { pixel(i) } else { plane(i) }] = byte;
                }
            }
        }
    }
}

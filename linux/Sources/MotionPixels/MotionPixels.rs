/// XOR is its own inverse, so this also restores pixels from a delta frame.
pub fn delta(out: &mut [u8], pixels: &[u8], base: &[u8]) {
    assert_eq!(out.len(), pixels.len());
    assert_eq!(out.len(), base.len());
    for ((dst, &a), &b) in out.iter_mut().zip(pixels).zip(base) {
        *dst = a ^ b;
    }
}

pub fn opaque(bgra: &[u8]) -> bool {
    !bgra.is_empty()
        && bgra.len().is_multiple_of(4)
        && bgra[bgra.len() - 1] == 255
        && bgra.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255)
}

//! 첫 번째 암호 단계의 출력을 190바이트로 확장한다.

use crate::hash::hash;
use crate::words::{W, load_le};

pub(crate) const OUTPUT_SIZE: usize = 190;

fn transform_chunk(digest: &[u8; 32]) -> [u8; 32] {
    let mut output = [0; 32];
    for (out, input) in output.chunks_exact_mut(4).zip(digest.chunks_exact(4)) {
        let word = load_le(input);
        let [_, p1, p2, p3] = (word * W(0xc8180aff)).0.to_le_bytes();
        out[0] = input[0].wrapping_mul(0x6b);
        out[1] = p1.wrapping_mul(0x95);
        out[2] = p2.wrapping_mul(0x95);
        out[3] = p3.wrapping_mul(0x95);
    }
    output
}

pub(crate) fn expand(ciphertext: &[u8; 80]) -> [u8; OUTPUT_SIZE] {
    let mut work = [0u8; 64];
    for i in 0..24 {
        work[i] = ciphertext[20 + i].wrapping_mul(0x6f);
    }
    for i in 0..20 {
        work[24 + i] = ciphertext[i].wrapping_mul(0x6f);
    }
    work[48] = 12;

    let mut output = [0; OUTPUT_SIZE];
    for (iteration, chunk) in output.chunks_mut(32).enumerate() {
        work[44..48].copy_from_slice(&(iteration as u32).to_le_bytes());
        let transformed = transform_chunk(&hash(&mut work));
        chunk.copy_from_slice(&transformed[..chunk.len()]);
    }
    output
}

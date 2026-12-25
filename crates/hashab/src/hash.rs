//! 난독화된 EDON-R 해시. 워드가 곱셈 상수로 부호화된 상태로 치환표를 거친다.

use crate::edonr;
use crate::hash_tables::BYTE_TABLES;
use crate::words::{W, Word, load_le, rotl};

const INPUT_MULTIPLIER: Word = W(0xa272be3f);
const INDEX_DECODE: Word = W(0x7f8631bf);
const BYTE_MULTIPLIER: Word = W(0xc83bebc7);
const WORD_BIAS: Word = W(0x44e57c7e);
const LOW_BYTE: Word = W(0xff);

fn substitute(table: usize, index: Word) -> Word {
    W(BYTE_TABLES[table][(index & LOW_BYTE).0 as usize].into())
}

/// 치환된 바이트 하나를 부호화된 워드로 펼친다.
fn encode_byte(byte: Word) -> Word {
    let high_mask = !(byte * W(0x79)) | LOW_BYTE;
    byte * BYTE_MULTIPLIER + WORD_BIAS + !high_mask * INPUT_MULTIPLIER + high_mask * WORD_BIAS
}

fn encoded_rotl(value: Word, count: u32) -> Word {
    rotl(value * W(0x8fa491df), count)
}

fn preprocess_word(input: Word) -> Word {
    let carry = |partial: Word| partial * INDEX_DECODE * W(0x100) * INPUT_MULTIPLIER;

    let byte0 = substitute(0, input);
    let byte1 = (substitute(1, input >> 8) * W(0xc9)) & LOW_BYTE;
    let byte2 = substitute(2, input >> 16);
    let byte3 = substitute(3, input >> 24);

    let first = (((byte0 * W(0xc9) * W(0x79)) & LOW_BYTE) << 8) * INPUT_MULTIPLIER;
    let mut partial = encode_byte(byte1) + first;
    partial = encode_byte(byte2) + partial + carry(partial);
    partial = encode_byte(byte3) + partial + carry(partial);
    partial = partial + carry(partial);
    partial * INDEX_DECODE
}

fn state_to_word(state: Word) -> Word {
    const STATE_ENCODE: Word = W(0xc2ed397f);
    const STATE_MULTIPLIER: Word = W(0xbcb95b41);
    const INDEX_MULTIPLIER: Word = W(0x5d8d41c1);
    const ROTATE_INPUT: Word = W(0x1e051c21);
    const OR_MULTIPLIER: Word = W(0x00f39c82);
    // 치환표의 색인은 부호화를 풀어 얻는다.
    let index = |value: Word| value * W(0xbf);

    let value = state * STATE_ENCODE * STATE_MULTIPLIER;
    let mapped = (substitute(0, index(value)) * W(0xc9)) & LOW_BYTE;
    let combined = value + encode_byte(mapped);
    let rotated = encoded_rotl(combined * ROTATE_INPUT, 11) * INPUT_MULTIPLIER;

    let mapped = (substitute(1, index(rotated)) * W(0xc9)) & LOW_BYTE;
    let combined = encode_byte(mapped);
    let either = (combined * OR_MULTIPLIER - W(1)) | (rotated * OR_MULTIPLIER - W(1));
    let rotated = encoded_rotl(
        (either * INPUT_MULTIPLIER + rotated + combined - INDEX_MULTIPLIER) * ROTATE_INPUT,
        10,
    ) * INPUT_MULTIPLIER;

    let combined = encode_byte(substitute(2, index(rotated)));
    encoded_rotl((rotated - combined) * ROTATE_INPUT, 7) * INPUT_MULTIPLIER * INDEX_DECODE
}

/// 64바이트를 해시한다. 원본처럼 `work`를 마지막 블록으로 덮어쓰며, 다음 호출이 그 값을 이어 쓴다.
pub(crate) fn hash(work: &mut [u8; 64]) -> [u8; 32] {
    let mut block: [Word; 16] = std::array::from_fn(|i| preprocess_word(load_le(&work[i * 4..])));
    let mut state = edonr::INITIAL_STATE;

    for round in 0..4 {
        edonr::compress(&mut state, &block);
        if round != 3 {
            block = state.map(state_to_word);
        }
    }

    for (bytes, word) in work.chunks_exact_mut(4).zip(block) {
        bytes.copy_from_slice(&word.0.to_le_bytes());
    }

    let mut digest = [0; 32];
    for (bytes, word) in digest.chunks_exact_mut(4).zip(&state[8..]) {
        bytes.copy_from_slice(&(*word * W(0xf46ef4ff)).0.to_le_bytes());
    }
    digest
}

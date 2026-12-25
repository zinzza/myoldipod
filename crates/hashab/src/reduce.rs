//! 확장된 190바이트를 두 번째 암호 단계의 16바이트 IV로 줄인다.
//!
//! 의미 있는 수식이 아니라 난독화된 연산의 나열이다. dstaley/hashab의 `reduce.c`에서
//! 기계적으로 변환했으므로 식을 정리하지 말고 원본과 줄 단위로 대조할 수 있게 둔다.

// 원본과 같은 순서로 읽히도록 `x = x + (...)` 꼴을 유지한다.
#![allow(clippy::assign_op_pattern)]

use crate::words::{W, Word, Words, rotl};

const INPUT_SIZE: usize = 190;
const OUTPUT_SIZE: usize = 16;

fn rotate_left_or_ones(value: Word, count: Word) -> Word {
    if count.0 == 0 {
        W(u32::MAX)
    } else {
        W(value.0.rotate_left(count.0))
    }
}

fn rotate_right_or_ones(value: Word, count: Word) -> Word {
    if count.0 == 0 {
        W(u32::MAX)
    } else {
        W(value.0.rotate_right(count.0))
    }
}

fn choose(mask: Word, when_set: Word, when_clear: Word) -> Word {
    (mask & when_set) | (!mask & when_clear)
}

fn maj(a: Word, b: Word, c: Word) -> Word {
    (a & b) | (a & c) | (b & c)
}

fn fold_word(word: Word) -> u8 {
    let [b0, b1, b2, b3] = word.0.to_le_bytes();
    (b0.wrapping_add(b1) ^ b2).wrapping_add(b3)
}

static KEY_SEED: Words<64> = Words([
    W(0x5099fdb1),
    W(0x9bbf4349),
    W(0x5cd7686c),
    W(0x92aebb6d),
    W(0x2df36af2),
    W(0x552f4079),
    W(0x219dfeae),
    W(0x343eb35a),
    W(0x5dac0284),
    W(0x91bae1f7),
    W(0x64ec9d83),
    W(0xa2ff04aa),
    W(0x46df36ef),
    W(0xd0d7ebdc),
    W(0xf334c68d),
    W(0x99a81ecf),
    W(0x8a85f4e4),
    W(0xb96ef2ae),
    W(0x2e132f59),
    W(0x91d1d6ee),
    W(0x73628eaa),
    W(0x7bfcd2c8),
    W(0xcbc8db84),
    W(0x2c358ebb),
    W(0xcdce075f),
    W(0x096dddf4),
    W(0xf86bae65),
    W(0xb408b83c),
    W(0x3aa5ae3b),
    W(0xef04fe54),
    W(0xcbae433f),
    W(0xbafb26c5),
    W(0x546e42be),
    W(0x694466f8),
    W(0xc0141741),
    W(0x51fb98d5),
    W(0x6a53c93d),
    W(0x784b88bc),
    W(0xe689e637),
    W(0x720cffaf),
    W(0x3fb860f4),
    W(0x1d78ec71),
    W(0xa8a5ae0b),
    W(0x6eeaa5b8),
    W(0x4fd82294),
    W(0xa61ea409),
    W(0x3919851c),
    W(0x577402c5),
    W(0xe8b09ca2),
    W(0x11676e33),
    W(0xfa7fa4ec),
    W(0x707bcd8d),
    W(0x52c20d40),
    W(0x734b0bfb),
    W(0x744241ff),
    W(0x089fb6e0),
    W(0xe1cea850),
    W(0xa91e1a9a),
    W(0x9e9db0f3),
    W(0x6fedd35b),
    W(0xee066a04),
    W(0x178a973a),
    W(0x00aa4e6f),
    W(0xf2994295),
]);

static STATE_SEED: Words<64> = Words([
    W(0xf825e4f8),
    W(0x202997a3),
    W(0x65055cfe),
    W(0xd588806b),
    W(0x9a396a74),
    W(0x210d95d7),
    W(0x760fa7a5),
    W(0x5b85496a),
    W(0x65ad1cb7),
    W(0xd93ce632),
    W(0xb44bfe86),
    W(0x97e5e021),
    W(0x774af9ea),
    W(0xfed3b7c5),
    W(0x0d36b3e5),
    W(0x7d7242ac),
    W(0x648df3be),
    W(0xfda267a7),
    W(0x0abf3e91),
    W(0xea9d68c3),
    W(0xb9de0b6e),
    W(0xd4b020aa),
    W(0x2af3296f),
    W(0xb5bd052c),
    W(0xb0b3bf8e),
    W(0x4b3d7bfe),
    W(0xfd689550),
    W(0xc3c8d629),
    W(0xf1683297),
    W(0x70e73403),
    W(0x7b681b65),
    W(0x4c566e07),
    W(0x9d39df6e),
    W(0x7ced44ca),
    W(0xd85121e1),
    W(0x8f89dab8),
    W(0x49d5dcd4),
    W(0x630a3cdd),
    W(0xa43cd850),
    W(0xe05011fa),
    W(0xc79a3eb2),
    W(0xe5912da3),
    W(0x4683718c),
    W(0xd0a154f1),
    W(0x9c6aec15),
    W(0x0e0d0468),
    W(0x27de8990),
    W(0x412adb3d),
    W(0xf8775990),
    W(0xe5e21243),
    W(0xc753f819),
    W(0x0663c6ef),
    W(0x93c9d773),
    W(0xab28ffff),
    W(0x5204a510),
    W(0x11a9d2c5),
    W(0x6ec18106),
    W(0x20ea572e),
    W(0x6fe51b3a),
    W(0x6e812c3d),
    W(0x014b907b),
    W(0x5c86830b),
    W(0x9934a3d8),
    W(0x3c57d8a8),
]);

static TABLE: Words<64> = Words([
    W(0x3dd3c06d),
    W(0x02eda8fb),
    W(0xb82d5a58),
    W(0xe4d2adec),
    W(0x5c66b0d9),
    W(0x5a4f2459),
    W(0x08da381e),
    W(0x35ba3a4c),
    W(0xa86bb294),
    W(0xfb7fc66a),
    W(0xf53a25f2),
    W(0x5dfe38f1),
    W(0x6cb6b4af),
    W(0xebeb4c63),
    W(0x66209bd7),
    W(0x29271b4e),
    W(0x7a91205b),
    W(0x7993f4f5),
    W(0x8fb73ed6),
    W(0x974262cd),
    W(0xf47cab3b),
    W(0x757b65cc),
    W(0x92e55b93),
    W(0xfa401668),
    W(0xe8f42bcc),
    W(0xa1796665),
    W(0xc544210e),
    W(0x4ff7d275),
    W(0x1090b646),
    W(0xad8b53cb),
    W(0x7c871580),
    W(0x67fb52d6),
    W(0x5ae5b9a1),
    W(0x69becb2c),
    W(0xd2b974af),
    W(0xb709f90d),
    W(0x95671e5b),
    W(0x2479e36e),
    W(0x305facbd),
    W(0xd7524214),
    W(0xd7f29e79),
    W(0x30cf42db),
    W(0x86bad405),
    W(0x370d4cb9),
    W(0xaf348764),
    W(0xc5ea190b),
    W(0x06b2f0c7),
    W(0x62ecaf33),
    W(0x59f1cee3),
    W(0xf7f35186),
    W(0xf89d98cf),
    W(0x1c9e3527),
    W(0x31e62b5c),
    W(0x89851e84),
    W(0x9d67e93a),
    W(0xec33dc26),
    W(0x913bca92),
    W(0x92f8982e),
    W(0x5f160f82),
    W(0x2691b03f),
    W(0x433589fd),
    W(0x18d97e1a),
    W(0xba586b58),
    W(0x8907cb75),
]);

pub(crate) fn reduce(input: &[u8; INPUT_SIZE]) -> [u8; OUTPUT_SIZE] {
    let mut key = KEY_SEED.clone();
    let mut state = STATE_SEED.clone();
    let mut work = Words([W(0); 128]);

    for i in 0..128 {
        let byte = |n: usize| input[(4 * i + n) % INPUT_SIZE].wrapping_mul(0xbd);
        work[i] = W(u32::from_be_bytes([byte(0), byte(1), byte(2), byte(3)]));
    }

    for _ in 0..4 {
        for j in 0..128 {
            work[j] = (work[j] ^ rotl(work[(j + 115) & 127], 3)) + rotl(work[(j + 71) & 127], 5)
                - rotl(work[(j + 101) & 127], 23);
        }
    }

    let s7 = (work[22] / W(5)) * W(0xc3456f96);
    let s8 = maj(state[60], TABLE[63], W(0x908d4d25)) / W(3) + W(0xef9695dd);
    key[42] = key[42] + (((TABLE[work[33] & W(63)] & W(0x3cba9069)) + W(0x43440114)) / W(5));
    let s9 = choose(state[26], state[work[87] & W(63)], !W(0x3cba9069));
    let rotation = rotate_left_or_ones(W(0x6f72b2da), -state[work[55] & W(63)] & W(31));
    let k = key[s7 & W(63)] / W(5);
    let selected = choose(state[42], !W(0x3047874d), !W(0xb0dea603));
    let s10 = rotation ^ W(0x908d4d25);
    key[63] = key[63] - (maj(selected, k, s7));
    state[25] = state[25] + (key[s7 & W(63)]);
    state[60] = choose(key[21], s8, !W(0x1fb7d8d3)) * work[122];
    work[5] = work[5] + (choose(s7, !W(0xd36d6fb6), TABLE[work[120] & W(63)]));

    key[35] = key[35] + (W(0xb1a7e76f));
    let s18 = key[s10 & W(63)] ^ W(0x908d4d25);
    state[44] = state[44] ^ (W(3) * choose(W(0xc3456f96), TABLE[29], TABLE[work[18] & W(63)]));
    work[107] = work[107] + (state[work[44] & W(63)] + W(1));
    let inverted_rotation = !rotate_right_or_ones(W(0xb0dea603), work[71] & W(31));
    key[54] = key[54] - (maj(state[29], inverted_rotation, !W(0x6f72b2da)));
    work[62] = work[62] ^ (W(0xdbd3d289));
    key[19] = key[19]
        + (state[s7 & W(63)] / W(5) - maj(state[45], TABLE[work[45] & W(63)], !W(0x4cf50fa3)));
    key[49] = TABLE[(state[s18 & W(63)] * state[s18 & W(63)]) & W(63)];
    key[21] = key[21] ^ (TABLE[work[27] & W(63)]);
    let s19 = W(0x908d4d24) - rotate_left_or_ones(W(0x98b99bd8), (state[60] * state[41]) & W(31));
    state[10] = work[73];
    key[20] = key[20] ^ (rotate_left_or_ones(!state[work[98] & W(63)], key[60] & W(31)));
    key[49] = key[49] + (choose(state[56], key[41], TABLE[s19 & W(63)]) >> 1);
    let table_word = TABLE[work[10] & W(63)];
    state[24] = state[24] ^ (choose(key[39], state[37], table_word * table_word * table_word));
    let s6 = TABLE[work[43] & W(63)] & !W(0x45059986);
    let s6 = (s6 | W(0x41050082)) ^ W(0x3cba9069);
    let rotated = rotate_right_or_ones(!s18, TABLE[work[31] & W(63)] & W(31));
    state[13] = state[13] ^ ((key[work[50] & W(63)] & !W(0x147f3886)) | !(rotated | W(0xeb80c779)));

    key[28] = key[28]
        - (choose(
            key[35],
            maj(key[58], TABLE[s9 & W(63)], W(0x908d4d25)),
            !key[29],
        ));
    state[23] = state[23] + (!maj(s8, state[work[106] & W(63)], W(0x2725fe3b)));
    state[24] = state[24] ^ (work[118] * work[118]);
    key[35] = key[35]
        ^ (maj(
            state[54],
            W(2) * work[108],
            state[41] * state[41] * state[41],
        ));
    work[34] = work[34]
        ^ (choose(
            s18,
            state[work[39] & W(63)] ^ state[37],
            TABLE[29] + W(0x02e5a7e3),
        ));
    state[42] = state[42] ^ (choose(state[40], state[work[35] & W(63)], work[78] * work[78]));
    work[49] = work[49] + (W(3) * key[work[39] & W(63)] + W(0x62116be6));
    key[48] = s7;
    state[62] = key[s19 & W(63)] - state[work[93] & W(63)] - W(0xef9695dd);
    key[55] = key[55] + (key[60] / W(3) - state[work[112] & W(63)] / W(3));
    let s21 = maj(s6, TABLE[60] + W(0x4d485456), W(0x41d44d69)) + W(0x3cba9069);
    let s25 = s9 ^ key[37];
    state[55] = state[55] + (W(0x1d0f1b76));
    work[77] = work[77] - (TABLE[(state[60] & W(127)) >> 1]);
    state[29] = key[work[68] & W(63)] / W(15);
    state[46] = state[46] ^ (TABLE[TABLE[TABLE[37] & W(63)] & W(63)]);
    let s22 = W(0x4f2159fc) - maj(state[59], TABLE[29], TABLE[60] / W(5));
    let s24 = choose(
        W(0xbd06dd88),
        maj(W(0x59089be9), TABLE[work[16] & W(63)], state[60]),
        TABLE[60],
    ) + W(0x4f2159fc);
    work[10] = W(0xde2849dd);
    work[8] = work[8]
        + (maj(
            choose(state[52], W(0x908d4d25), W(0x5987b420)),
            work[48] ^ s22,
            W(0x51127d0f),
        ));
    state[20] = state[20] + (TABLE[work[1] & W(63)]);
    work[32] = work[32] + (W(1) + rotate_right_or_ones(W(0x0c7ad237), (s22 * s22 * s22) & W(31)));
    state[4] = state[4]
        - (choose(key[35], W(0x4f2159fc), W(0xc0540978))
            | !rotate_right_or_ones(W(0x46ef99f4), key[41] & W(31)));
    state[60] = !rotate_left_or_ones(
        !(work[62] / W(3)),
        (work[22] + key[work[93] & W(63)]) & W(31),
    );
    key[30] = W(0x3cba9069);
    key[10] = !(TABLE[work[122] & W(63)] + W(0x972da190));
    state[46] = state[46] + (maj(state[8], TABLE[work[35] & W(63)] | TABLE[41], W(0xf3d39067)));
    let s26 = W(0x3cba9069)
        - ((TABLE[work[67] & W(63)] | TABLE[work[120] & W(63)]) - TABLE[work[98] & W(63)] - W(1));
    let word = state[work[38] & W(63)] >> 1;
    state[17] = state[17] ^ (word * word * word);
    state[44] = state[44] + (TABLE[62]);
    key[26] = key[26] - (TABLE[s6 & W(63)]);
    let first = choose(W(0x313ec15d), key[s6 & W(63)], state[60]);
    let second = (TABLE[work[79] & W(63)] & W(0x7fbbd9fd)) | W(0x0c201068);
    key[35] = key[35] - (maj(key[34], first, second));
    key[16] = key[16] ^ (maj(state[43], work[27] >> 1, state[41] | state[37]));
    work[33] = W(0x1c3e9665);
    key[58] = key[58] - (work[118]);
    state[21] = state[21] + (key[60]);
    state[10] = state[10] - (state[60]);

    let initial = [
        W(0xba) + s25,
        W(0x97),
        W(0x97),
        W(0x9b) + s24,
        W(0xba) + s8,
        W(0x97),
        W(0xd3) + s22,
        W(0x97),
        W(0xbe) + s18 + s6,
        W(0x27) + s7,
        W(0x4c),
        W(0x27) + s19,
        W(0xbe) + s10 + s21,
        W(0xe3) + s26,
        W(0x4c),
        W(0x27) + work[92],
    ];

    std::array::from_fn(|i| {
        let mut reduced = initial[i].0 as u8;
        for j in (i..64).step_by(OUTPUT_SIZE) {
            reduced ^= (key[j].0 ^ state[j].0) as u8;
        }
        for j in (i..128).step_by(OUTPUT_SIZE) {
            reduced ^= fold_word(work[j]);
        }
        reduced.wrapping_mul(0xa5)
    })
}

//! EDON-R' 256 압축 함수.
//!
//! Copyright (c) 2011, Aleksey Kravchenko <rhash.admin@gmail.com>
//!
//! Permission to use, copy, modify, and/or distribute this software for any
//! purpose with or without fee is hereby granted.
//!
//! THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH
//! REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY
//! AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT,
//! INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM
//! LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE
//! OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR
//! PERFORMANCE OF THIS SOFTWARE.

use crate::words::{W, Word, rotl};

pub(crate) const INITIAL_STATE: [Word; 16] = [
    W(0x40414243), W(0x44454647), W(0x48494a4b), W(0x4c4d4e4f),
    W(0x50515253), W(0x54555657), W(0x58595a5b), W(0x5c5d5e5f),
    W(0x60616263), W(0x64656667), W(0x68696a6b), W(0x6c6d6e6f),
    W(0x70717273), W(0x74757677), W(0x78797a7b), W(0x7c7d7e7f),
];

/// 준군(quasigroup) 연산 Q256.
fn q256(x: [Word; 8], y: [Word; 8]) -> [Word; 8] {
    let a = x[0] + x[4];
    let b = x[1] + x[7];
    let ab = a + b;
    let c = x[2] + x[3];
    let d = x[5] + x[6];
    let cd = c + d;
    let t0 = W(0xaaaaaaaa) + ab + x[2];
    let t1 = rotl(ab + x[3], 4);
    let t2 = rotl(ab + x[6], 8);
    let t3 = rotl(cd + x[7], 13);
    let t4 = rotl(x[1] + cd, 17);
    let t5 = rotl(a + c + x[5], 22);
    let t6 = rotl(x[0] + b + d, 24);
    let t7 = rotl(cd + x[4], 29);
    let left = [
        t0 ^ t4 ^ t1,
        t0 ^ t4 ^ t7,
        t1 ^ t7 ^ t6,
        t2 ^ t3 ^ t4,
        t0 ^ t1 ^ t7,
        t3 ^ t5 ^ t6,
        t2 ^ t5 ^ t6,
        t2 ^ t3 ^ t5,
    ];

    let a = y[0] + y[1];
    let b = y[2] + y[5];
    let ab = a + b;
    let c = y[3] + y[4];
    let ac = a + c;
    let d = y[6] + y[7];
    let cd = c + d;
    let bd = b + d;
    let t0 = W(0x55555555) + ab + y[7];
    let t1 = rotl(ac + y[6], 5);
    let t2 = rotl(ab + y[3], 9);
    let t3 = rotl(y[2] + cd, 11);
    let t4 = rotl(ac + y[5], 15);
    let t5 = rotl(bd + y[4], 20);
    let t6 = rotl(y[1] + bd, 25);
    let t7 = rotl(y[0] + cd, 27);
    let right = [
        t0 ^ t1 ^ t5,
        t2 ^ t6 ^ t7,
        t0 ^ t1 ^ t3,
        t0 ^ t3 ^ t4,
        t1 ^ t2 ^ t5,
        t3 ^ t4 ^ t6,
        t2 ^ t5 ^ t7,
        t4 ^ t6 ^ t7,
    ];

    std::array::from_fn(|i| left[i] + right[i])
}

pub(crate) fn compress(state: &mut [Word; 16], block: &[Word; 16]) {
    let block_low: [Word; 8] = std::array::from_fn(|i| block[i]);
    let block_high: [Word; 8] = std::array::from_fn(|i| block[8 + i]);
    let state_low: [Word; 8] = std::array::from_fn(|i| state[i]);
    let state_high: [Word; 8] = std::array::from_fn(|i| state[8 + i]);
    let reversed_high = std::array::from_fn(|i| block[15 - i]);
    let reversed_low = std::array::from_fn(|i| block[7 - i]);

    let mut p = q256(reversed_high, block_low);
    let mut q = q256(p, block_high);
    p = q256(state_high, p);
    q = q256(p, q);
    p = q256(p, state_low);
    q = q256(q, p);
    p = q256(reversed_low, p);
    q = q256(p, q);

    for i in 0..8 {
        state[i] ^= block_high[i] ^ p[i];
        state[8 + i] ^= block_low[i] ^ q[i];
    }
}

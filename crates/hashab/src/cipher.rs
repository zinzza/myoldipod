//! 키가 표에 녹아 있는(white-box) AES-128 CBC 변형.

use crate::cipher_tables::{STAGE1, STAGE1_INITIAL_CHAIN, STAGE2};
use crate::words::load_le;

const BLOCK_SIZE: usize = 16;
const ROUNDS: usize = 10;

type Block = [u8; BLOCK_SIZE];

pub(crate) struct Profile {
    pub input_map: [u8; 256],
    pub final_map: [u8; 256],
    pub output_map: [u8; 256],
    pub round_base: [u8; 256],
    pub round_affine: [[u8; 9]; 15],
    pub schedule: [u8; 176],
}

fn affine_byte(parameters: &[u8; 9], value: u8) -> u8 {
    (0..8)
        .filter(|bit| value & (1 << bit) != 0)
        .fold(parameters[0], |result, bit| result ^ parameters[bit + 1])
}

impl Profile {
    fn round_key(&self, round: usize) -> &[u8] {
        &self.schedule[round * BLOCK_SIZE..][..BLOCK_SIZE]
    }

    fn table_word(&self, table: usize, index: u8) -> u32 {
        let base = self.round_base[index as usize];
        u32::from_le_bytes(std::array::from_fn(|byte| match table * 4 + byte {
            0 => base,
            lane => affine_byte(&self.round_affine[lane - 1], base),
        }))
    }

    fn table_round(&self, input: &Block, round_key: &[u8]) -> Block {
        let mut output = [0; BLOCK_SIZE];
        for word in 0..4 {
            let mut value = load_le(&round_key[word * 4..]).0;
            for table in 0..4 {
                value ^= self.table_word(table, input[(word * 4 + table * 5) & 15]);
            }
            output[word * 4..][..4].copy_from_slice(&value.to_le_bytes());
        }
        output
    }

    fn final_round(&self, input: &Block, round_key: &[u8]) -> Block {
        std::array::from_fn(|position| {
            let source = ((position & 12) + (position & 3) * 5) & 15;
            let value = self.final_map[input[source] as usize];
            value.wrapping_mul(0x81).wrapping_add(0x7a) ^ round_key[position]
        })
    }

    fn encrypt_cbc<const N: usize>(&self, input: &[u8; N], mut chain: Block) -> [u8; N] {
        const { assert!(N > 0 && N.is_multiple_of(BLOCK_SIZE)) };
        let mut output = [0; N];
        for (out, block) in output
            .chunks_exact_mut(BLOCK_SIZE)
            .zip(input.chunks_exact(BLOCK_SIZE))
        {
            let mut state: Block = std::array::from_fn(|i| {
                self.input_map[block[i] as usize] ^ chain[i] ^ self.schedule[i]
            });
            for round in 1..ROUNDS {
                state = self.table_round(&state, self.round_key(round));
            }
            chain = self.final_round(&state, self.round_key(ROUNDS));
            for (byte, encoded) in out.iter_mut().zip(chain) {
                *byte = self.output_map[encoded as usize];
            }
        }
        output
    }
}

pub(crate) fn stage1(input: &[u8; 80]) -> [u8; 80] {
    STAGE1.encrypt_cbc(input, STAGE1_INITIAL_CHAIN)
}

pub(crate) fn stage2(input: &[u8; 32], iv: &Block) -> [u8; 32] {
    // IV도 출력 부호화가 된 값이므로 역변환해서 내부 표현으로 바꾼다.
    let chain = iv.map(|value| {
        let index = STAGE2.output_map.iter().position(|&mapped| mapped == value);
        index.unwrap_or(0) as u8
    });
    STAGE2.encrypt_cbc(input, chain)
}

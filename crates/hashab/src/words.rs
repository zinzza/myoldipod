//! C의 `uint32_t` 연산(오버플로 시 순환)을 그대로 옮기기 위한 보조 타입.

use std::num::Wrapping;
use std::ops::{Index, IndexMut};

pub(crate) type Word = Wrapping<u32>;

/// `Wrapping(x)`를 짧게 쓴다. 상수표에서 쓰므로 `const`다.
#[allow(non_snake_case)]
pub(crate) const fn W(value: u32) -> Word {
    Wrapping(value)
}

/// 워드 값으로도 색인할 수 있는 배열.
#[derive(Clone)]
pub(crate) struct Words<const N: usize>(pub [Word; N]);

impl<const N: usize> Index<usize> for Words<N> {
    type Output = Word;
    fn index(&self, index: usize) -> &Word {
        &self.0[index]
    }
}

impl<const N: usize> IndexMut<usize> for Words<N> {
    fn index_mut(&mut self, index: usize) -> &mut Word {
        &mut self.0[index]
    }
}

impl<const N: usize> Index<Word> for Words<N> {
    type Output = Word;
    fn index(&self, index: Word) -> &Word {
        &self.0[index.0 as usize]
    }
}

pub(crate) fn load_le(bytes: &[u8]) -> Word {
    W(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

pub(crate) fn rotl(value: Word, count: u32) -> Word {
    W(value.0.rotate_left(count))
}

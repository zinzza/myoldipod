//! HashAB — 아이팟 나노 6세대가 DB 변조를 막으려고 쓰는 57바이트 서명.
//!
//! [dstaley/hashab](https://github.com/dstaley/hashab)(The Unlicense)의 C 구현을 옮겼다.
//! 서명에는 임의의 23바이트가 그대로 섞여 들어가므로, 이미 있는 서명에서 그 값을 꺼내
//! 다시 계산하면 서명이 맞는지 확인할 수 있다([`verify`]).

mod cipher;
#[rustfmt::skip]
mod cipher_tables;
#[rustfmt::skip]
mod edonr;
mod expand;
mod hash;
#[rustfmt::skip]
mod hash_tables;
mod reduce;
mod words;

pub const SIGNATURE_SIZE: usize = 57;
pub const NONCE_SIZE: usize = 23;

/// 서명 맨 앞 두 바이트.
const HEADER: [u8; 2] = [3, 0];

pub type Sha1Digest = [u8; 20];
/// USB 일련번호로 보이는 8바이트 FireWire GUID.
pub type DeviceId = [u8; 8];
pub type Nonce = [u8; NONCE_SIZE];
pub type Signature = [u8; SIGNATURE_SIZE];

const STAGE2_INPUT_ORDER: [u8; 32] = [
    0x06, 0x18, 0x11, 0x07, 0x13, 0x0d, 0x0e, 0x09, 0x15, 0x1d, 0x02, 0x1f, 0x01, 0x04, 0x1c, 0x1a,
    0x10, 0x14, 0x0b, 0x1e, 0x03, 0x0a, 0x1b, 0x19, 0x05, 0x0f, 0x16, 0x00, 0x12, 0x17, 0x08, 0x0c,
];

/// 서명 본문의 각 바이트가 어디서 오는지. 23 미만이면 nonce, 이상이면 암호문이다.
const SIGNATURE_ORDER: [u8; SIGNATURE_SIZE - HEADER.len()] = [
    0x15, 0x1c, 0x06, 0x0c, 0x07, 0x1a, 0x05, 0x13, 0x08, 0x19, 0x03, 0x01, 0x2d, 0x1e, 0x10, 0x31,
    0x1d, 0x14, 0x28, 0x27, 0x35, 0x00, 0x2f, 0x1b, 0x26, 0x0b, 0x0e, 0x02, 0x23, 0x17, 0x24, 0x22,
    0x12, 0x1f, 0x20, 0x04, 0x29, 0x25, 0x21, 0x09, 0x18, 0x0d, 0x32, 0x0f, 0x11, 0x2e, 0x33, 0x2b,
    0x30, 0x2a, 0x36, 0x0a, 0x2c, 0x34, 0x16,
];

/// SHA1 값에 대한 기기별 서명을 만든다. `nonce`는 아무 값이나 된다.
pub fn sign(sha1: &Sha1Digest, device: &DeviceId, nonce: &Nonce) -> Signature {
    let mut stage1_input = [0xc1; 80];
    let message = device.iter().chain(sha1).chain(nonce);
    for (slot, byte) in stage1_input.iter_mut().zip(message) {
        *slot = byte.wrapping_mul(0xed);
    }

    let ciphertext = cipher::stage1(&stage1_input);
    let iv = reduce::reduce(&expand::expand(&ciphertext));
    let stage2_input = STAGE2_INPUT_ORDER.map(|source| ciphertext[44 + source as usize]);
    let body = cipher::stage2(&stage2_input, &iv);

    let mut signature = [0; SIGNATURE_SIZE];
    signature[..2].copy_from_slice(&HEADER);
    for (slot, source) in signature[2..].iter_mut().zip(SIGNATURE_ORDER) {
        let source = source as usize;
        *slot = match source.checked_sub(NONCE_SIZE) {
            None => nonce[source],
            Some(index) => body[index].wrapping_mul(0x2d),
        };
    }
    signature
}

/// 서명에 섞여 있는 nonce를 꺼낸다.
pub fn extract_nonce(signature: &Signature) -> Nonce {
    let mut nonce = [0; NONCE_SIZE];
    for (&byte, source) in signature[2..].iter().zip(SIGNATURE_ORDER) {
        if let Some(slot) = nonce.get_mut(source as usize) {
            *slot = byte;
        }
    }
    nonce
}

/// 이 기기에서 유효한 서명인지 확인한다.
pub fn verify(signature: &Signature, sha1: &Sha1Digest, device: &DeviceId) -> bool {
    sign(sha1, device, &extract_nonce(signature)) == *signature
}

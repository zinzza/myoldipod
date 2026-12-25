//! dstaley/hashab의 `test-data.json`에 있는 100개 벡터와 결과가 같은지 확인한다.

use hashab::{extract_nonce, sign, verify};

const NONCE: &[u8; 23] = b"ABCDEFGHIJKLMNOPQRSTUVW";

fn unhex<const N: usize>(text: &str) -> [u8; N] {
    assert_eq!(text.len(), N * 2);
    std::array::from_fn(|i| u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).unwrap())
}

fn vectors() -> Vec<([u8; 20], [u8; 8], [u8; 57])> {
    let parse = |line: &str| {
        let mut fields = line.split_whitespace();
        let mut next = || fields.next().unwrap();
        (unhex(next()), unhex(next()), unhex(next()))
    };
    include_str!("data/vectors.txt")
        .lines()
        .map(parse)
        .collect()
}

#[test]
fn matches_reference_vectors() {
    let vectors = vectors();
    assert_eq!(vectors.len(), 100);
    for (i, (sha1, device, expected)) in vectors.iter().enumerate() {
        assert_eq!(&sign(sha1, device, NONCE), expected, "벡터 {i}");
    }
}

#[test]
fn verifies_from_embedded_nonce() {
    for (sha1, device, signature) in vectors() {
        assert_eq!(&extract_nonce(&signature), NONCE);
        assert!(verify(&signature, &sha1, &device));
    }
}

#[test]
fn rejects_changed_inputs() {
    let (sha1, device, signature) = vectors()[0];

    let mut other = sha1;
    other[0] ^= 1;
    assert!(!verify(&signature, &other, &device));

    let mut other = device;
    other[7] ^= 1;
    assert!(!verify(&signature, &sha1, &other));

    let mut other = signature;
    other[56] ^= 1;
    assert!(!verify(&other, &sha1, &device));
}

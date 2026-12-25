//! 아이팟이 DB를 읽기 전에 확인하는 서명들.

use std::ops::Range;

use hashab::{DeviceId, SIGNATURE_SIZE, Sha1Digest};
use sha1::{Digest, Sha1};

use crate::Error;

const SHA1_SIZE: usize = 20;

/// `Locations.itdb.cbk`가 `Locations.itdb`를 나누는 단위.
const LOCATIONS_BLOCK_SIZE: usize = 1024;

/// `iTunesCDB` 머리말에서 서명이 있는 위치. HashAB라는 이름의 유래다.
const CDB_SIGNATURE_OFFSET: usize = 0xab;
/// `iTunesCDB`의 SHA1을 낼 때 0으로 두는 필드: DB ID와 역대 서명 자리들.
///
/// 실제 기기에서는 0x32·0x58·0x72 자리가 이미 0이라 꼭 필요한지 구분되지 않는다.
/// 0이 아닌 DB를 만나도 같은 결과가 나오도록 함께 지운다.
const CDB_CLEARED_FIELDS: [Range<usize>; 5] = [
    0x18..0x20,
    0x32..0x46,
    0x58..0x6c,
    0x72..0xa0,
    CDB_SIGNATURE_OFFSET..CDB_SIGNATURE_OFFSET + SIGNATURE_SIZE,
];

fn sha1(data: &[u8]) -> Sha1Digest {
    Sha1::digest(data).into()
}

fn block_digests(locations: &[u8]) -> Vec<u8> {
    locations
        .chunks(LOCATIONS_BLOCK_SIZE)
        .flat_map(sha1)
        .collect()
}

/// `Locations.itdb`의 서명 파일(`.cbk`)이 맞는지 확인한다.
///
/// `.cbk` = 서명(57) + 블록 SHA1 전체의 SHA1(20) + 1KB 블록별 SHA1(20 × n).
pub fn verify_locations(locations: &[u8], cbk: &[u8], device: &DeviceId) -> Result<bool, Error> {
    let too_short = Error::Format(
        "Locations.itdb.cbk is too short",
        "Locations.itdb.cbk가 너무 짧습니다",
    );
    let Some((signature, rest)) = cbk.split_first_chunk::<SIGNATURE_SIZE>() else {
        return Err(too_short);
    };
    let Some((master, blocks)) = rest.split_first_chunk::<SHA1_SIZE>() else {
        return Err(too_short);
    };
    Ok(blocks == block_digests(locations)
        && *master == sha1(blocks)
        && hashab::verify(signature, master, device))
}

/// `Locations.itdb`에 맞는 서명 파일(`.cbk`)을 만든다.
pub fn sign_locations(locations: &[u8], device: &DeviceId, nonce: &hashab::Nonce) -> Vec<u8> {
    let blocks = block_digests(locations);
    let master = sha1(&blocks);
    [&hashab::sign(&master, device, nonce)[..], &master, &blocks].concat()
}

/// `iTunesCDB`에 들어 있는 서명이 맞는지 확인한다. 압축된 파일 그대로를 대상으로 한다.
pub fn verify_itunes_cdb(cdb: &[u8], device: &DeviceId) -> Result<bool, Error> {
    if !cdb.starts_with(b"mhbd") {
        return Err(Error::Format(
            "This is not an iTunesCDB file",
            "iTunesCDB 형식이 아닙니다",
        ));
    }
    let signature = cdb
        .get(CDB_SIGNATURE_OFFSET..)
        .and_then(|rest| rest.first_chunk::<SIGNATURE_SIZE>())
        .ok_or(Error::Format(
            "iTunesCDB is too short",
            "iTunesCDB가 너무 짧습니다",
        ))?;
    Ok(hashab::verify(signature, &cdb_digest(cdb), device))
}

fn cdb_digest(cdb: &[u8]) -> Sha1Digest {
    let mut cleared = cdb.to_vec();
    for field in CDB_CLEARED_FIELDS {
        cleared[field].fill(0);
    }
    sha1(&cleared)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEVICE: DeviceId = [0x00, 0x0a, 0x27, 0x00, 0x12, 0x34, 0x56, 0x78];
    const OTHER_DEVICE: DeviceId = [0x00, 0x0a, 0x27, 0x00, 0x12, 0x34, 0x56, 0x79];
    const NONCE: hashab::Nonce = [7; 23];

    fn sample_locations() -> (Vec<u8>, Vec<u8>) {
        // 마지막 블록이 1KB보다 짧은 경우까지 포함한다.
        let locations: Vec<u8> = (0..2500u32).map(|i| i as u8).collect();
        let cbk = sign_locations(&locations, &DEVICE, &NONCE);
        (locations, cbk)
    }

    fn sample_cdb() -> Vec<u8> {
        let mut cdb: Vec<u8> = (0..600u32).map(|i| i as u8).collect();
        cdb[..4].copy_from_slice(b"mhbd");
        let signature = hashab::sign(&cdb_digest(&cdb), &DEVICE, &NONCE);
        cdb[CDB_SIGNATURE_OFFSET..][..SIGNATURE_SIZE].copy_from_slice(&signature);
        cdb
    }

    #[test]
    fn locations_signature_covers_contents_and_device() {
        let (mut locations, cbk) = sample_locations();
        assert_eq!(cbk.len(), 57 + 20 + 3 * 20);
        assert!(verify_locations(&locations, &cbk, &DEVICE).unwrap());
        assert!(!verify_locations(&locations, &cbk, &OTHER_DEVICE).unwrap());
        locations[2400] ^= 1;
        assert!(!verify_locations(&locations, &cbk, &DEVICE).unwrap());
    }

    #[test]
    fn cdb_signature_ignores_db_id_but_covers_the_rest() {
        let mut cdb = sample_cdb();
        assert!(verify_itunes_cdb(&cdb, &DEVICE).unwrap());
        assert!(!verify_itunes_cdb(&cdb, &OTHER_DEVICE).unwrap());
        cdb[0x18] ^= 1;
        assert!(verify_itunes_cdb(&cdb, &DEVICE).unwrap());
        cdb[500] ^= 1;
        assert!(!verify_itunes_cdb(&cdb, &DEVICE).unwrap());
    }

    #[test]
    fn rejects_truncated_files() {
        assert!(verify_locations(&[], &[0; 60], &DEVICE).is_err());
        assert!(verify_itunes_cdb(b"mhbd", &DEVICE).is_err());
        assert!(verify_itunes_cdb(&[0; 600], &DEVICE).is_err());
    }
}

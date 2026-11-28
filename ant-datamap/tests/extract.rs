//! End-to-end checks against locally encrypted data: no network involved.

use std::collections::HashMap;

use bytes::Bytes;
use self_encryption::{hash::content_hash, DataMap};
use xor_name::XorName;

use ant_datamap::{
    address_hex, parse_address, parse_datamap, resolve, resolve_without_network, validate_datamap,
};

/// Encrypt `plaintext` and return the datamap plus an in-memory chunk store keyed
/// the way the network keys them: by content hash.
fn encrypt(plaintext: Vec<u8>) -> (DataMap, HashMap<XorName, Bytes>) {
    let (map, chunks) = self_encryption::encrypt(Bytes::from(plaintext)).expect("encrypt");
    let store = chunks
        .into_iter()
        .map(|chunk| (content_hash(&chunk.content), chunk.content))
        .collect();
    (map, store)
}

fn fetch_from<'a>(
    store: &'a HashMap<XorName, Bytes>,
    fetched: &'a mut Vec<XorName>,
) -> impl FnMut(XorName) -> Result<Bytes, self_encryption::Error> + 'a {
    move |name| match store.get(&name) {
        Some(chunk) => {
            fetched.push(name);
            Ok(chunk.clone())
        }
        None => Err(self_encryption::Error::Generic(format!(
            "missing chunk {name:x}"
        ))),
    }
}

fn pseudo_random(len: usize) -> Vec<u8> {
    use rand::{RngCore, SeedableRng};
    let mut rng = rand::rngs::StdRng::seed_from_u64(0xDEAD_BEEF);
    let mut bytes = vec![0u8; len];
    rng.fill_bytes(&mut bytes);
    bytes
}

#[test]
fn leaf_datamap_resolves_without_fetching() {
    let plaintext = pseudo_random(1024);
    let (map, store) = encrypt(plaintext.clone());
    assert!(!map.is_child(), "small files must encrypt to a leaf map");

    let set = resolve(map.clone(), |name| {
        Err(self_encryption::Error::Generic(format!(
            "fetch must not happen, asked for {name:x}"
        )))
    })
    .expect("resolve leaf map");

    assert_eq!(set.content.len(), map.chunk_identifiers.len());
    assert_eq!(
        set.content,
        map.chunk_identifiers
            .iter()
            .map(|info| info.dst_hash)
            .collect::<Vec<_>>()
    );
    assert!(set.datamap_chunks.is_empty());
    assert_eq!(set.file_size, plaintext.len());

    // Every resolved address really is a chunk the encryption produced.
    for address in &set.content {
        assert!(store.contains_key(address), "unknown chunk {address:x}");
    }
    assert_eq!(set.len(), store.len(), "leaf map must address all chunks");
}

#[test]
fn recursive_datamap_is_followed_to_the_leaf() {
    // Over 3 * MAX_CHUNK_SIZE (~12 MiB) encryption produces more than 3 content
    // chunks, so the datamap itself gets shrunk into datamap chunks.
    let plaintext = pseudo_random(13_000_000);
    let (map, store) = encrypt(plaintext.clone());
    assert!(map.is_child(), "large files must encrypt to a child map");

    let mut fetched = Vec::new();
    let set = resolve(map.clone(), fetch_from(&store, &mut fetched)).expect("resolve child map");

    assert_eq!(set.file_size, plaintext.len());
    assert!(
        set.content.len() > 3,
        "content addresses must outnumber the 3 datamap chunks, got {}",
        set.content.len()
    );
    // Every chunk produced by encryption is either content or a datamap chunk.
    assert_eq!(set.len(), store.len());
    assert_eq!(fetched.len(), set.datamap_chunks.len());

    let mut unique = set.to_vec();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), set.len(), "addresses must be distinct");

    for address in set.iter_all() {
        assert!(store.contains_key(address), "unknown chunk {address:x}");
    }
    // And the content addresses are *not* the datamap chunk addresses.
    for address in &set.content {
        assert!(!fetched.contains(address));
    }
}

#[test]
fn resolve_without_network_explains_recursive_datamaps() {
    let (map, _store) = encrypt(pseudo_random(13_000_000));
    let error = resolve_without_network(map).expect_err("child map needs the network");
    let message = error.to_string();
    assert!(
        message.contains("child level"),
        "unhelpful error: {message}"
    );
}

#[test]
fn msgpack_datamap_roundtrips() {
    let (map, _store) = encrypt(pseudo_random(4096));
    let bytes = rmp_serde::to_vec(&map).expect("msgpack serialize");
    let parsed = parse_datamap(&bytes).expect("parse msgpack datamap");
    assert_eq!(parsed.chunk_identifiers, map.chunk_identifiers);
    assert_eq!(parsed.child, map.child);
}

#[test]
fn json_datamap_roundtrips() {
    let (map, _store) = encrypt(pseudo_random(4096));
    let bytes = serde_json::to_vec(&map).expect("json serialize");
    let parsed = parse_datamap(&bytes).expect("parse json datamap");
    assert_eq!(parsed.chunk_identifiers, map.chunk_identifiers);
}

#[test]
fn bincode_datamap_roundtrips() {
    let (map, _store) = encrypt(pseudo_random(4096));
    let bytes = map.to_bytes().expect("bincode serialize");
    let parsed = parse_datamap(&bytes).expect("parse bincode datamap");
    assert_eq!(parsed.chunk_identifiers, map.chunk_identifiers);
}

#[test]
fn hex_text_datamap_is_decoded() {
    let (map, _store) = encrypt(pseudo_random(4096));
    let text = format!(
        "{}\n",
        hex::encode(rmp_serde::to_vec(&map).expect("msgpack"))
    );
    let parsed = parse_datamap(text.as_bytes()).expect("parse hex datamap");
    assert_eq!(parsed.chunk_identifiers, map.chunk_identifiers);
}

#[test]
fn garbage_is_rejected() {
    let error = parse_datamap(&pseudo_random(4096)).expect_err("random bytes are not a datamap");
    assert!(error.to_string().contains("could not deserialize"));

    let error = parse_datamap(b"").expect_err("empty input is not a datamap");
    assert!(error.to_string().contains("empty"));
}

#[test]
fn non_contiguous_indices_are_rejected() {
    let (mut map, _store) = encrypt(pseudo_random(4096));
    map.chunk_identifiers[1].index = 7;
    assert!(validate_datamap(&map).is_err());
}

#[test]
fn addresses_round_trip_through_hex() {
    let (map, _store) = encrypt(pseudo_random(4096));
    for info in &map.chunk_identifiers {
        let hex = address_hex(&info.dst_hash);
        assert_eq!(hex.len(), 64);
        assert_eq!(parse_address(&hex).expect("parse address"), info.dst_hash);
    }
    assert!(parse_address("not-an-address").is_err());
    assert!(parse_address(&"zz".repeat(32)).is_err());
}

#[test]
fn folded_coordinates_match_the_addresses() {
    let (map, _store) = encrypt(pseudo_random(4096));
    let set = resolve_without_network(map).expect("resolve leaf map");

    for address in &set.content {
        let coords = ant_fold::fold(address, 3).expect("fold");
        assert_eq!(coords.len(), 3);
        assert_eq!(&ant_fold::unfold(&coords, 3).expect("unfold"), address);
    }
}

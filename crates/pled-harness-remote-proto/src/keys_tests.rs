use super::*;

#[test]
fn a_private_key_gives_back_its_public_key() {
    let pair = KeyPair::generate().unwrap();
    let again = KeyPair::from_private(pair.export_private()).unwrap();
    assert_eq!(pair.public(), again.public());
}

#[test]
fn ids_derive_from_the_public_key_and_differ_per_key() {
    let a = KeyPair::generate().unwrap();
    let b = KeyPair::generate().unwrap();
    assert_eq!(room_id_hex(a.public()).len(), ROOM_ID_BYTES * 2);
    assert_eq!(device_id(a.public()).len(), 16);
    assert_ne!(room_id_hex(a.public()), room_id_hex(b.public()));
    assert_eq!(room_id_hex(a.public()), room_id_hex(a.public()));
}

#[test]
fn random_bytes_are_not_constant() {
    let one = random_bytes::<32>().unwrap();
    let two = random_bytes::<32>().unwrap();
    assert_ne!(*one, *two);
}

#[test]
fn base64_and_hex_round_trip_a_key() {
    let pair = KeyPair::generate().unwrap();
    assert_eq!(&key_from_b64(&b64(pair.public())).unwrap(), pair.public());
    assert!(key_from_b64("AAAA").is_err());
    assert!(from_b64("***").is_err());
    let encoded = hex(pair.public());
    assert_eq!(
        &*from_hex_array::<KEY_LEN>(&encoded).unwrap(),
        pair.public()
    );
    assert!(from_hex_array::<KEY_LEN>("abcd").is_err());
}

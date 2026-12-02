use base64::{Engine, engine::general_purpose::STANDARD};
use solana_kit_v1_wire_proof::{Message, decode, encode};

const SIGNATURE_SIZE: usize = 64;
const HEAP_BIT: u32 = 16;

fn minimal() -> Message {
    Message {
        header: [1, 0, 0],
        mask: 0,
        lifetime: [2; 32],
        addresses: vec![[3; 32]],
        config: vec![],
        instructions: vec![],
    }
}

#[test]
fn literal_message_first_layout_and_official_oracle() {
    let message = minimal();
    let mut literal = vec![129, 1, 0, 0, 0, 0, 0, 0];
    literal.extend([2; 32]);
    literal.extend([0, 1]);
    literal.extend([3; 32]);
    literal.extend([4; 64]);
    assert_eq!(literal.len(), 138);
    assert_eq!(encode(&message, &[[4; 64]]).unwrap(), literal);
    assert_eq!(decode(&literal).unwrap(), (message, vec![[4; 64]]));
    official(&literal);
}

fn official(wire: &[u8]) {
    let public = solana_kit_core::transaction::Transaction::decode(wire).unwrap();
    assert_eq!(public.encode(false).unwrap(), wire);
    assert_eq!(
        public.message().version(),
        solana_kit_core::transaction::Version::V1
    );
    let (message, signatures) = decode(wire).unwrap();
    let message_end = wire.len() - signatures.len() * SIGNATURE_SIZE;
    let official = solana_message::v1::deserialize(&wire[1..message_end]).unwrap();
    official.validate().unwrap();

    assert_eq!(official.serialize(), wire[..message_end]);
    assert_eq!(encode(&message, &signatures).unwrap(), wire);
}

#[test]
fn pinned_dart_vectors_match_official_rust_and_exact_envelope() {
    let vectors: serde_json::Value =
        serde_json::from_str(include_str!("../fixtures/dart-v1.json")).unwrap();

    for (name, fixture) in vectors["cases"].as_object().unwrap() {
        let wire = STANDARD.decode(fixture["wire"].as_str().unwrap()).unwrap();
        assert_eq!(
            wire.len(),
            fixture["wireBytes"].as_u64().unwrap() as usize,
            "{name}"
        );

        official(&wire);

        let public = solana_kit_core::transaction::Transaction::decode(&wire).unwrap();
        public.verify().unwrap();
        let (message, signatures) = decode(&wire).unwrap();
        let message_end = wire.len() - signatures.len() * SIGNATURE_SIZE;

        for (address, signature) in message.addresses.iter().zip(&signatures) {
            solana_kit_core::crypto::verify(
                &solana_kit_core::Address::from_bytes(*address),
                &wire[..message_end],
                &solana_kit_core::Signature::from_bytes(*signature),
            )
            .unwrap();
        }

        for length in 0..wire.len() {
            assert!(decode(&wire[..length]).is_err(), "{name} prefix {length}");
            assert!(solana_kit_core::transaction::Transaction::decode(&wire[..length]).is_err());
        }

        let mut trailing = wire.clone();
        trailing.push(0);
        assert!(decode(&trailing).is_err());
    }
}

#[test]
fn masks_version_and_semantic_boundaries_reject() {
    let mut message = minimal();

    for mask in [1, 2, 32, 0x80000000, 0xffffffff] {
        message.mask = mask;
        assert!(encode(&message, &[[0; 64]]).is_err());
    }

    message = minimal();
    message.header = [0, 0, 0];
    assert!(encode(&message, &[]).is_err());
    message = minimal();
    message.addresses.push([3; 32]);
    assert!(encode(&message, &[[0; 64]]).is_err());
    let wire = encode(&minimal(), &[[0; 64]]).unwrap();

    for first in [0, 1, 128, 130, 255] {
        let mut changed = wire.clone();
        changed[0] = first;
        assert!(decode(&changed).is_err());
    }
}

#[test]
fn inclusive_packet_cap_includes_signature_and_fixed_lengths() {
    let mut message = minimal();
    message.header[2] = 1;
    message.addresses.push([5; 32]);
    message
        .instructions
        .push(solana_kit_v1_wire_proof::Instruction {
            program: 1,
            accounts: vec![],
            data: vec![7; 3922],
        });
    let wire = encode(&message, &[[0; 64]]).unwrap();
    assert_eq!(wire.len(), 4096);
    official(&wire);
    message.instructions[0].data.push(7);
    assert!(encode(&message, &[[0; 64]]).is_err());
    let mut oversized = wire;
    oversized.push(0);
    assert!(decode(&oversized).is_err());
}

const V1_ADDRESS_LOCK: u8 = 96;

#[test]
fn version_one_address_lock_is_ninety_six() {
    let mut message = minimal();
    message.addresses = (1..=V1_ADDRESS_LOCK).map(|value| [value; 32]).collect();
    let wide = encode(&message, &[[0; 64]]).unwrap();

    let public = solana_kit_core::transaction::Transaction::decode(&wide).unwrap();
    assert_eq!(public.encode(false).unwrap(), wide);
    let message_end = wide.len() - SIGNATURE_SIZE;
    let oracle_accepts = solana_message::v1::deserialize(&wide[1..message_end])
        .ok()
        .and_then(|decoded| decoded.validate().ok())
        .is_some();
    assert!(!oracle_accepts);

    message
        .addresses
        .push([V1_ADDRESS_LOCK.saturating_add(1); 32]);
    assert!(encode(&message, &[[0; 64]]).is_err());
}

#[test]
fn structural_maxima_and_config_order_match_official() {
    let mut message = minimal();
    message.addresses = (1..=12).map(|value| [value; 32]).collect();
    message.header[0] = 12;
    official(&encode(&message, &[[0; 64]; 12]).unwrap());
    message.header[0] = 13;
    message.addresses.push([13; 32]);
    assert!(encode(&message, &[[0; 64]; 13]).is_err());

    message = minimal();
    message.addresses = (1..=64).map(|value| [value; 32]).collect();
    official(&encode(&message, &[[0; 64]]).unwrap());

    message = minimal();
    message.addresses.push([9; 32]);
    let instruction = solana_kit_v1_wire_proof::Instruction {
        program: 1,
        accounts: vec![],
        data: vec![],
    };
    message.instructions = vec![instruction.clone(); 64];
    official(&encode(&message, &[[0; 64]]).unwrap());
    message.instructions.push(instruction);
    assert!(encode(&message, &[[0; 64]]).is_err());

    for mask in 0u32..32 {
        message = minimal();
        message.mask = mask;

        if matches!(mask & 3, 1 | 2) {
            continue;
        }

        message.config = vec![0; mask.count_ones() as usize * 4];

        if mask & HEAP_BIT != 0 {
            let length = message.config.len();
            message.config[length - 4..].copy_from_slice(&32768u32.to_le_bytes());
        }

        official(&encode(&message, &[[0; 64]]).unwrap());
    }
}

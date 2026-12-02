use solana_kit_core::{
    Address,
    crypto::{Keypair, find_program_address, hash, verify},
};

#[unsafe(no_mangle)]
pub extern "C" fn probe_crypto(seed: u8) -> usize {
    let kp = Keypair::from_seed(&[seed; 32]);
    let program = Address::from_bytes([seed.wrapping_add(3); 32]);
    let pda = find_program_address(&[b"vault", kp.address().as_ref()], &program).unwrap();
    let digest = hash(&[b"payload", pda.address().as_ref()]);
    let sig = kp.sign(digest.as_bytes());
    verify(&kp.address(), digest.as_bytes(), &sig).unwrap();
    pda.address().to_string().len() + usize::from(pda.bump())
}

use solana_kit_core::{
    AccountMeta, AccountRole, Address, Hash, Instruction,
    transaction::{Lifetime, Message, Transaction, Version},
};

const LAST_VALID_BLOCK_HEIGHT: u64 = 100;

#[unsafe(no_mangle)]
pub extern "C" fn probe_core(seed: u8) -> usize {
    let payer: Address = "11111111111111111111111111111111".parse().unwrap();
    let dest = Address::from_bytes([seed; 32]);
    let program = Address::from_bytes([seed.wrapping_add(1); 32]);
    let blockhash = Hash::from_bytes([seed.wrapping_add(2); 32]);

    let instruction = Instruction {
        program_address: program,
        accounts: vec![
            AccountMeta {
                address: payer,
                role: AccountRole::WritableSigner,
            },
            AccountMeta {
                address: dest,
                role: AccountRole::Writable,
            },
        ],
        data: vec![2, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0],
    };
    let message = Message::compile(
        Version::V0,
        payer,
        Lifetime::Blockhash {
            blockhash,
            last_valid_block_height: LAST_VALID_BLOCK_HEIGHT,
        },
        &[instruction],
        &[],
    )
    .unwrap();

    let transaction = Transaction::new(message);
    let wire = transaction.encode(false).unwrap();
    let decoded = Transaction::decode(&wire).unwrap();

    decoded.message().bytes().len() + dest.to_string().len()
}

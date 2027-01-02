//! Drive each read independently without timers, a runtime or a network.

use super::*;
use futures::{FutureExt, channel::oneshot, executor::block_on, future::LocalBoxFuture};
use solana_kit_helius::transactions::{
    ComputeUnitBufferError, PreparedSmartTransaction, SmartTransactionError, SmartTransactionStage,
    create_smart_transaction, create_smart_transaction_concurrent,
};

#[derive(Clone, Default)]
struct Deferred {
    requests: Requests,
    pending: Rc<RefCell<Vec<oneshot::Sender<Step>>>>,
}

impl Transport for Deferred {
    type Exchange<'a> = LocalBoxFuture<'a, Result<Reply, TransportError>>;

    fn exchange(&self, request: Request) -> Self::Exchange<'_> {
        async move {
            let id = self.requests.record(&request)?;
            let (sender, receiver) = oneshot::channel();
            self.pending.borrow_mut().push(sender);
            let step = receiver
                .await
                .map_err(|_| self.requests.fail("test reply sender dropped"))?;
            Ok(step.reply(id))
        }
        .boxed_local()
    }
}

type Preparation<'a> = LocalBoxFuture<'a, Result<PreparedSmartTransaction, SmartTransactionError>>;

impl Deferred {
    fn start<'a>(
        &self,
        input: SmartTransactionInput<'a>,
        options: SmartTransactionOptions<'a>,
    ) -> Result<(Preparation<'a>, [oneshot::Sender<Step>; 3]), &'static str> {
        let rpc = Client::new(self.clone(), Limits::default());
        let mut future =
            async move { create_smart_transaction_concurrent(&rpc, input, options).await }
                .boxed_local();

        require(
            future.as_mut().now_or_never().is_none(),
            "reads did not suspend",
        )?;
        self.requests.valid()?;
        let pending = self
            .pending
            .take()
            .try_into()
            .map_err(|_| "expected three simultaneously pending reads")?;
        Ok((future, pending))
    }
}

pub(super) fn reads() -> Outcome {
    preflight()?;
    cancellation()?;
    failed_estimate()?;
    out_of_order()
}

fn preflight() -> Outcome {
    let (rpc, requests) = client(Vec::new());
    let lifetime = simulation_lifetime();
    let signers = [address(1)];
    let mut invalid = options();
    invalid.compute_buffer.buffer_percent = f64::NAN;

    let result = block_on(create_smart_transaction_concurrent(
        &rpc,
        input(&lifetime, &signers)?,
        invalid,
    ));
    requests.valid()?;
    require(
        requests.frames.borrow().is_empty(),
        "invalid input reached RPC",
    )?;
    require(
        matches!(
            result,
            Err(SmartTransactionError::Buffer(
                ComputeUnitBufferError::NonFinitePercent
            ))
        ),
        "concurrent preflight lost the buffer error",
    )?;

    let (rpc, requests) = client(Vec::new());
    let heap = Instruction {
        program_address: budget_address()?,
        accounts: Vec::new(),
        data: [&[1][..], &(64 * 1024_u32).to_le_bytes()].concat(),
    };
    let mut duplicate = input(&lifetime, &signers)?;
    duplicate.instructions.insert(0, heap.clone());
    duplicate.instructions.push(heap);
    let result = block_on(create_smart_transaction_concurrent(
        &rpc,
        duplicate,
        options(),
    ));
    requests.valid()?;
    require(
        requests.frames.borrow().is_empty(),
        "concurrent duplicate RequestHeapFrame reached RPC",
    )?;
    require(
        matches!(
            result,
            Err(SmartTransactionError::DuplicateRequestHeapFrame)
        ),
        "concurrent preflight lost duplicate RequestHeapFrame error",
    )
}

fn cancellation() -> Outcome {
    let lifetime = simulation_lifetime();
    let signers = [address(1)];
    let (future, pending) = Deferred::default().start(input(&lifetime, &signers)?, options())?;

    require(
        pending.iter().all(|sender| !sender.is_canceled()),
        "a pending read was dropped before cancellation",
    )?;
    drop(future);
    require(
        pending.iter().all(oneshot::Sender::is_canceled),
        "cancellation left an exchange alive",
    )
}

fn failed_estimate() -> Outcome {
    let lifetime = simulation_lifetime();
    let signers = [address(1)];
    let (mut future, [simulation, fee, blockhash]) =
        Deferred::default().start(input(&lifetime, &signers)?, options())?;

    fee.send(Step::Remote)
        .map_err(|_| "fee read already dropped")?;
    require(
        matches!(
            future.as_mut().now_or_never(),
            Some(Err(SmartTransactionError::Rpc {
                stage: SmartTransactionStage::FeeEstimate,
                ..
            }))
        ),
        "fee failure did not return its typed stage immediately",
    )?;
    require(
        simulation.is_canceled() && blockhash.is_canceled(),
        "fee failure left another read pending",
    )
}

fn out_of_order() -> Outcome {
    let lifetime = simulation_lifetime();
    let signers = [address(1)];
    let cap = "220".parse().map_err(|_| "invalid test cap")?;
    let mut options = options();
    options.lamports_cap = Some(&cap);
    let mut serial_input = input(&lifetime, &signers)?;
    let heap = Instruction {
        program_address: budget_address()?,
        accounts: Vec::new(),
        data: [&[1][..], &(256 * 1024_u32).to_le_bytes()].concat(),
    };
    serial_input.instructions.insert(0, heap.clone());
    let (serial, requests) = client(replies());
    let expected = block_on(create_smart_transaction(&serial, serial_input, options))
        .map_err(|_| "serial smart preparation failed")?;
    requests.valid()?;

    let mut concurrent_input = input(&lifetime, &signers)?;
    concurrent_input.instructions.insert(0, heap);
    let transport = Deferred::default();
    let (future, senders) = transport.start(concurrent_input, options)?;
    let actual = reply_in_reverse(future, senders)?;
    transport.requests.valid()?;
    require(
        *transport.requests.frames.borrow() == *requests.frames.borrow(),
        "concurrent RPC requests differed from serial preparation",
    )?;
    require(
        actual.transaction == expected.transaction,
        "final wire or lifetime changed",
    )?;
    require(
        actual.compute_units == expected.compute_units
            && actual.priority_fee == expected.priority_fee,
        "compute limit or capped fee changed",
    )?;
    require(
        actual.account_keys == expected.account_keys,
        "fee keys changed",
    )?;
    require(
        actual.simulation == expected.simulation
            && actual.blockhash_context == expected.blockhash_context,
        "simulation or blockhash context changed",
    )
}

fn reply_in_reverse(
    mut future: Preparation<'_>,
    [simulation_tx, fee_tx, blockhash_tx]: [oneshot::Sender<Step>; 3],
) -> Result<PreparedSmartTransaction, &'static str> {
    blockhash_tx
        .send(Step::Result(blockhash()))
        .map_err(|_| "blockhash read dropped")?;
    require(
        future.as_mut().now_or_never().is_none(),
        "missing fee and units",
    )?;
    fee_tx
        .send(Step::Result(fee()))
        .map_err(|_| "fee read dropped")?;
    require(future.as_mut().now_or_never().is_none(), "missing units")?;
    simulation_tx
        .send(Step::Result(simulation()))
        .map_err(|_| "simulation dropped")?;

    future
        .now_or_never()
        .ok_or("all replies delivered but still pending")?
        .map_err(|_| "concurrent smart preparation failed")
}

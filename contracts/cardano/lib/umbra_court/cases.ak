//// Whole transactions through the contract, with the disputes of `vectors.ak`.
//// A test's cost is that of its transaction, and of building it here.

use aiken/collection/list
use aiken/interval
use cardano/address.{Address, Script, from_verification_key}
use cardano/assets.{Value, from_lovelace}
use cardano/transaction.{
  InlineDatum, Input, NoDatum, Output, OutputReference, Transaction, placeholder,
}
use umbra_court/check.{Roots}
use umbra_court/contract.{
  Action, Burn, Cancel, Claim, Claimed, Dispute, Disputed, Final, Finalise, Job,
  Play, Post, Posted, Record, Refute, State, Timeout, mint, spend,
}
use umbra_court/court.{Move, Refutation, ShowGates, ShowSegments, Turn, refutes}
use umbra_court/vectors

const policy = #"11111111111111111111111111111111111111111111111111111111"

const owner = #"22222222222222222222222222222222222222222222222222222222"

const worker = #"33333333333333333333333333333333333333333333333333333333"

const challenger = #"44444444444444444444444444444444444444444444444444444444"

const stranger = #"55555555555555555555555555555555555555555555555555555555"

const token =
  #"6666666666666666666666666666666666666666666666666666666666666666"

const own_ref = OutputReference { transaction_id: token, output_index: 0 }

const seed_ref = OutputReference { transaction_id: token, output_index: 7 }

const ada = 1000000

const now = 1800000000000

const minute = 60000

fn job(roots: Roots) -> Job {
  Job {
    owner,
    circuit: roots.circuit,
    inputs: roots.inputs,
    bsk: roots.bsk,
    ksk: roots.ksk,
    fee: 20 * ada,
    bond: 100 * ada,
    stake: 50 * ada,
    window: 60 * minute,
    response: 30 * minute,
  }
}

fn any_job() -> Job {
  job(
    Roots {
      circuit: token,
      inputs: token,
      bsk: token,
      ksk: token,
      claim: token,
    },
  )
}

fn held(lovelace: Int) -> Value {
  from_lovelace(lovelace) |> assets.add(policy, token, 1)
}

fn ours(record: Record, lovelace: Int) -> Output {
  Output {
    address: Address(Script(policy), None),
    value: held(lovelace),
    datum: InlineDatum(record),
    reference_script: None,
  }
}

fn pay(to: ByteArray, lovelace: Int) -> Output {
  Output {
    address: from_verification_key(to),
    value: from_lovelace(lovelace),
    datum: InlineDatum(own_ref),
    reference_script: None,
  }
}

/// Lovelace in the job in each state.
fn balance(state: State) -> Int {
  when state is {
    Posted -> 25 * ada
    Claimed { .. } -> 125 * ada
    Disputed { .. } -> 175 * ada
    Final { .. } -> 5 * ada
  }
}

fn at(record: Record) -> Output {
  ours(record, balance(record.state))
}

fn tx(from: Record, outputs: List<Output>, signer: ByteArray) -> Transaction {
  Transaction {
    ..placeholder,
    inputs: [Input { output_reference: own_ref, output: at(from) }],
    outputs,
    extra_signatories: [signer],
    validity_range: interval.between(now, now + 10 * minute),
  }
}

fn run(from: Record, action: Action, self: Transaction) -> Bool {
  let datum: Data = from
  spend(Some(datum), action, own_ref, self)
}

fn disputed(job: Job, claim: ByteArray, turn: Turn, until: Int) -> Record {
  Record { job, state: Disputed { worker, claim, challenger, turn, until } }
}

fn struck_tx(from: Record) -> Transaction {
  let after = Record { ..from, state: Posted }
  let self = tx(from, [at(after), pay(challenger, 100 * ada)], stranger)
  Transaction { ..self, treasury_donation: Some(50 * ada) }
}

/// The transaction that wins a dispute.
fn wins(case: (Roots, Turn, Refutation)) -> Bool {
  let (roots, turn, refutation) = case
  let from = disputed(job(roots), roots.claim, turn, now + 20 * minute)
  run(from, Refute(refutation), struck_tx(from))
}

/// The worker's number is right, and the contract finds it to be right.
fn stands(case: (Roots, Turn, Refutation)) -> Bool {
  let (roots, turn, refutation) = case
  refutes(roots, turn, refutation) == False
}

fn plays(game: (Roots, List<(Turn, Move)>, Turn), index: Int) -> Bool {
  let (roots, moves, last) = game
  expect Some((turn, move)) = list.at(moves, index)
  let next = when list.at(moves, index + 1) is {
    Some((turn, _)) -> turn
    None -> last
  }
  let signer = if index % 2 == 0 {
    worker
  } else {
    challenger
  }
  let from = disputed(job(roots), roots.claim, turn, now + 10 * minute)
  let after = disputed(job(roots), roots.claim, next, now + 40 * minute)
  run(from, Play(move), tx(from, [at(after)], signer))
}

// ------------------------------------------------------------------- refuting

test caught_half_start() {
  wins(vectors.caught_half_start())
}

test caught_half_trace() {
  wins(vectors.caught_half_trace())
}

test caught_half_page() {
  wins(vectors.caught_half_page())
}

test caught_product() {
  wins(vectors.caught_product())
}

test caught_half_back() {
  wins(vectors.caught_half_back())
}

test caught_accumulator_start() {
  wins(vectors.caught_accumulator_start())
}

test caught_accumulator_trace() {
  wins(vectors.caught_accumulator_trace())
}

test caught_accumulator_page() {
  wins(vectors.caught_accumulator_page())
}

test caught_sum_first() {
  wins(vectors.caught_sum_first())
}

test caught_sum_late() {
  wins(vectors.caught_sum_late())
}

test caught_sum_body() {
  wins(vectors.caught_sum_body())
}

test caught_sum_end() {
  wins(vectors.caught_sum_end())
}

test caught_extra_gate() {
  wins(vectors.caught_extra_gate())
}

test caught_missing_gate() {
  wins(vectors.caught_missing_gate())
}

test caught_extra_segment() {
  wins(vectors.caught_extra_segment())
}

test caught_missing_segment() {
  wins(vectors.caught_missing_segment())
}

test caught_extra_rotation() {
  wins(vectors.caught_extra_rotation())
}

// ------------------------------------------------- an honest worker is safe

test true_half_start() {
  stands(vectors.true_half_start())
}

test true_half_trace() {
  stands(vectors.true_half_trace())
}

test true_half_page() {
  stands(vectors.true_half_page())
}

test true_product() {
  stands(vectors.true_product())
}

test true_half_back() {
  stands(vectors.true_half_back())
}

test true_accumulator_start() {
  stands(vectors.true_accumulator_start())
}

test true_accumulator_trace() {
  stands(vectors.true_accumulator_trace())
}

test true_accumulator_page() {
  stands(vectors.true_accumulator_page())
}

test true_sum_first() {
  stands(vectors.true_sum_first())
}

test true_sum_late() {
  stands(vectors.true_sum_late())
}

test true_sum_body() {
  stands(vectors.true_sum_body())
}

test true_sum_end() {
  stands(vectors.true_sum_end())
}

test true_empty_gate() {
  stands(vectors.true_empty_gate())
}

test true_gate() {
  stands(vectors.true_gate())
}

test true_empty_segment() {
  stands(vectors.true_empty_segment())
}

test true_empty_rotation() {
  stands(vectors.true_empty_rotation())
}

/// A proof against one claim says nothing about another.
test proof_for_another_claim() fail {
  let (_, turn, refutation) = vectors.caught_half_trace()
  let (roots, _, _) = vectors.true_half_trace()
  refutes(roots, turn, refutation)
}

test proof_in_the_wrong_turn() fail {
  let (roots, _, refutation) = vectors.caught_half_trace()
  let (_, turn, _) = vectors.caught_sum_late()
  refutes(roots, turn, refutation)
}

// ---------------------------------------------------------------------- moves

test show_gates() {
  plays(vectors.word_game(), 0)
}

test pick_gate() {
  plays(vectors.word_game(), 1)
}

test show_segments() {
  plays(vectors.word_game(), 2)
}

test pick_segment() {
  plays(vectors.word_game(), 3)
}

test show_pages() {
  plays(vectors.word_game(), 4)
}

test pick_page() {
  plays(vectors.word_game(), 5)
}

test show_page() {
  plays(vectors.word_game(), 6)
}

test show_rotations() {
  plays(vectors.sum_game(), 4)
}

test pick_rotation() {
  plays(vectors.sum_game(), 5)
}

test show_sums() {
  plays(vectors.sum_game(), 6)
}

/// `Pick` with an empty child would ask an honest worker for the impossible.
test pick_empty_gate() fail {
  let (roots, turn, refutation) = vectors.true_empty_gate()
  expect court.GateShape { index, child, path, .. } = refutation
  court.play(roots, turn, court.Pick { index, child, path }) != turn
}

test pick_empty_segment() fail {
  let (roots, turn, refutation) = vectors.true_empty_segment()
  expect court.SegmentShape { index, child, path } = refutation
  court.play(roots, turn, court.Pick { index, child, path }) != turn
}

/// The first move of the game, with something about its transaction changed.
fn first_move(
  signer: ByteArray,
  until: Int,
  after_until: Int,
  change: fn(Transaction) -> Transaction,
) -> Bool {
  let (roots, moves, _) = vectors.word_game()
  expect [(turn, move), (next, _), ..] = moves
  let from = disputed(job(roots), roots.claim, turn, until)
  let after = disputed(job(roots), roots.claim, next, after_until)
  run(from, Play(move), change(tx(from, [at(after)], signer)))
}

fn same(self: Transaction) -> Transaction {
  self
}

test move_control() {
  first_move(worker, now + 10 * minute, now + 40 * minute, same)
}

test move_by_the_other_side() {
  !first_move(challenger, now + 10 * minute, now + 40 * minute, same)
}

test move_too_late() {
  !first_move(worker, now + 9 * minute, now + 40 * minute, same)
}

test move_takes_more_time() {
  !first_move(worker, now + 10 * minute, now + 41 * minute, same)
}

test move_with_an_open_ended_range() fail {
  first_move(
    worker,
    now + 10 * minute,
    now + 40 * minute,
    fn(self) { Transaction { ..self, validity_range: interval.after(now) } },
  )
}

test move_takes_money_out() {
  !first_move(
    worker,
    now + 10 * minute,
    now + 40 * minute,
    fn(self) {
      expect [o] = self.outputs
      Transaction {
        ..self,
        outputs: [Output { ..o, value: assets.add(o.value, "", "", -1) }],
      }
    },
  )
}

test two_jobs_in_one_transaction() fail {
  first_move(
    worker,
    now + 10 * minute,
    now + 40 * minute,
    fn(self) {
      expect [i] = self.inputs
      let other = Input { ..i, output_reference: seed_ref }
      Transaction { ..self, inputs: [i, other] }
    },
  )
}

// ----------------------------------------------------------- after the dispute

fn refute_with(change: fn(Transaction) -> Transaction) -> Bool {
  let (roots, turn, refutation) = vectors.caught_half_back()
  let from = disputed(job(roots), roots.claim, turn, now + 20 * minute)
  run(from, Refute(refutation), change(struck_tx(from)))
}

test refute_control() {
  refute_with(same)
}

test refute_without_the_donation() {
  !refute_with(fn(self) { Transaction { ..self, treasury_donation: None } })
}

test refute_and_donate_too_little() {
  !refute_with(
    fn(self) { Transaction { ..self, treasury_donation: Some(50 * ada - 1) } },
  )
}

test refute_and_pay_somebody_else() {
  !refute_with(
    fn(self) {
      expect [next, _] = self.outputs
      Transaction { ..self, outputs: [next, pay(stranger, 100 * ada)] }
    },
  )
}

test refute_and_pay_too_little() {
  !refute_with(
    fn(self) {
      expect [next, _] = self.outputs
      Transaction { ..self, outputs: [next, pay(challenger, 100 * ada - 1)] }
    },
  )
}

test refute_and_pay_without_the_tag() {
  !refute_with(
    fn(self) {
      expect [next, o] = self.outputs
      Transaction { ..self, outputs: [next, Output { ..o, datum: NoDatum }] }
    },
  )
}

test refute_and_keep_the_fee() {
  !refute_with(
    fn(self) {
      expect [next, o] = self.outputs
      let next = Output { ..next, value: held(5 * ada) }
      Transaction { ..self, outputs: [next, o] }
    },
  )
}

fn timeout(
  turn: Turn,
  until: Int,
  after: State,
  paid: Output,
  donation: Int,
) -> Bool {
  let from = disputed(any_job(), token, turn, until)
  let self = tx(from, [at(Record { ..from, state: after }), paid], stranger)
  run(from, Timeout, Transaction { ..self, treasury_donation: Some(donation) })
}

const shows = ShowSegments { gate: 1, node: token }

test worker_times_out() {
  timeout(shows, now - 1, Posted, pay(challenger, 100 * ada), 50 * ada)
}

test worker_still_has_time() fail {
  timeout(shows, now, Posted, pay(challenger, 100 * ada), 50 * ada)
}

test challenger_times_out() {
  let after = Claimed { worker, claim: token, until: now + 70 * minute }
  timeout(court.PickGate, now - 1, after, pay(worker, 50 * ada), 0)
}

/// Losing a dispute must not end the time in which others can start one.
test challenger_times_out_and_closes_the_window() {
  let after = Claimed { worker, claim: token, until: now + 10 * minute }
  !timeout(court.PickGate, now - 1, after, pay(worker, 50 * ada), 0)
}

test challenger_times_out_and_strikes_the_worker() {
  !timeout(
    court.PickGate,
    now - 1,
    Posted,
    pay(challenger, 100 * ada),
    50 * ada,
  )
}

// ------------------------------------------------------- claiming and settling

fn claim(signer: ByteArray, until: Int) -> Bool {
  let from = Record { job: any_job(), state: Posted }
  let after = Record { ..from, state: Claimed { worker, claim: token, until } }
  run(from, Claim { worker, claim: token }, tx(from, [at(after)], signer))
}

test claim_control() {
  claim(worker, now + 70 * minute)
}

test claim_for_somebody_else() {
  !claim(stranger, now + 70 * minute)
}

test claim_with_a_short_window() {
  !claim(worker, now + 69 * minute)
}

fn start_dispute(signer: ByteArray, until: Int) -> Bool {
  let state = Claimed { worker, claim: token, until }
  let from = Record { job: any_job(), state }
  let after = disputed(any_job(), token, ShowGates, now + 40 * minute)
  run(from, Dispute { challenger }, tx(from, [at(after)], signer))
}

test dispute_control() {
  start_dispute(challenger, now + 10 * minute)
}

test dispute_too_late() {
  !start_dispute(challenger, now + 9 * minute)
}

test dispute_for_somebody_else() {
  !start_dispute(stranger, now + 10 * minute)
}

fn finalise(until: Int, to: ByteArray) -> Bool {
  let state = Claimed { worker, claim: token, until }
  let from = Record { job: any_job(), state }
  let after = Record { ..from, state: Final { claim: token } }
  run(from, Finalise, tx(from, [at(after), pay(to, 120 * ada)], stranger))
}

test finalise_control() {
  finalise(now - 1, worker)
}

test finalise_too_early() {
  !finalise(now, worker)
}

test finalise_for_somebody_else() {
  !finalise(now - 1, stranger)
}

test final_is_final() fail {
  let from = Record { job: any_job(), state: Final { claim: token } }
  run(from, Cancel, tx(from, [], owner))
}

fn cancel(signer: ByteArray, burned: Int) -> Bool {
  let from = Record { job: any_job(), state: Posted }
  let self = tx(from, [], signer)
  let mint = assets.from_asset(policy, token, -burned)
  run(from, Cancel, Transaction { ..self, mint })
}

test cancel_control() {
  cancel(owner, 1)
}

test cancel_by_somebody_else() {
  !cancel(stranger, 1)
}

test cancel_and_keep_the_token() {
  !cancel(owner, 0)
}

test cancel_a_claimed_job() fail {
  let state = Claimed { worker, claim: token, until: now }
  let from = Record { job: any_job(), state }
  run(from, Cancel, tx(from, [], owner))
}

// -------------------------------------------------------------------- posting

fn post(state: State, locked: Int, spent: OutputReference) -> Bool {
  let name = #"a535ee3b0299cfc8deb2b97788016dec29a88e5a0b1a93e71c586123bdc0999a"
  let value = from_lovelace(locked) |> assets.add(policy, name, 1)
  let output = Output { ..ours(Record { job: any_job(), state }, 0), value }
  let input = Input { output_reference: spent, output: pay(owner, 100 * ada) }
  mint(
    Post(seed_ref),
    policy,
    Transaction {
      ..placeholder,
      inputs: [input],
      outputs: [output],
      mint: assets.from_asset(policy, name, 1),
    },
  )
}

test post_control() {
  post(Posted, 25 * ada, seed_ref)
}

test post_without_the_fee() {
  !post(Posted, 25 * ada - 1, seed_ref)
}

/// A token that marks a job must have gone through the contract.
test post_a_final_job() {
  !post(Final { claim: token }, 25 * ada, seed_ref)
}

test post_without_the_seed() fail {
  post(Posted, 25 * ada, own_ref)
}

test burn_does_not_mint() {
  let self = Transaction {
    ..placeholder,
    mint: assets.from_asset(policy, token, 1),
  }
  !mint(Burn, policy, self)
}

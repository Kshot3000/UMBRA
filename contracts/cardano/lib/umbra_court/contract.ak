//// What a transaction has to do. One script: the policy of the token that
//// marks a job, and the validator that holds it.
////
//// A job's owner locks a fee. A worker claims it with the root of the whole
//// computation and a bond. Anyone may dispute the claim with a stake of their
//// own until the window closes. A claim that is refuted, or that its worker
//// stops defending, costs the bond: half goes to the challenger and half to
//// the Cardano treasury, so that a worker gains nothing by catching itself.
//// The job is then open to other workers.

use aiken/builtin.{length_of_bytearray, serialise_data, sha2_256}
use aiken/collection/list
use aiken/interval.{Finite, Interval}
use cardano/address.{Address, Script, VerificationKey}
use cardano/assets.{PolicyId, from_asset, from_lovelace, lovelace_of}
use cardano/transaction.{
  InlineDatum, Input, Output, OutputReference, Transaction,
}
use umbra_court/check.{Roots}
use umbra_court/court.{
  Move, Refutation, ShowGates, Turn, is_workers, play, refutes,
}

pub type KeyHash =
  ByteArray

/// Fixed when the job is posted. Money is in lovelace, times in milliseconds.
pub type Job {
  owner: KeyHash,
  circuit: ByteArray,
  inputs: ByteArray,
  bsk: ByteArray,
  ksk: ByteArray,
  fee: Int,
  /// What a worker puts up, and what a challenger does.
  bond: Int,
  stake: Int,
  /// How long a claim can be disputed, and how long each move may take.
  window: Int,
  response: Int,
}

pub type State {
  Posted
  Claimed { worker: KeyHash, claim: ByteArray, until: Int }
  Disputed {
    worker: KeyHash,
    claim: ByteArray,
    challenger: KeyHash,
    turn: Turn,
    until: Int,
  }
  /// The claim stood. Other contracts can read it from here.
  Final { claim: ByteArray }
}

pub type Record {
  job: Job,
  state: State,
}

pub type Action {
  Claim { worker: KeyHash, claim: ByteArray }
  Dispute { challenger: KeyHash }
  Play(Move)
  Refute(Refutation)
  /// Whoever has to move has not.
  Timeout
  Finalise
  /// The owner takes an unclaimed job back.
  Cancel
}

pub type MintAction {
  Post(OutputReference)
  Burn
}

/// Longest validity range, so that a transaction's time is near the real one.
const max_range: Int = 3600000

/// Least a job can keep once the money has left, for the output to exist.
const min_locked: Int = 5000000

pub fn mint(action: MintAction, policy: PolicyId, self: Transaction) -> Bool {
  let minted = assets.tokens(self.mint, policy)
  when action is {
    Post(seed) -> {
      expect list.any(self.inputs, fn(i) { i.output_reference == seed })
      let name = sha2_256(serialise_data(seed))
      expect minted == assets.tokens(from_asset(policy, name, 1), policy)
      expect [output] = list.filter(self.outputs, fn(o) { is_ours(o, policy) })
      let Record { job, state } = record_of(output)
      let locked = lovelace_of(output.value)
      and {
        state == Posted,
        output.value == assets.add(from_lovelace(locked), policy, name, 1),
        locked >= job.fee + min_locked,
        sound(job),
      }
    }
    Burn ->
      list.all(
        assets.flatten(self.mint),
        fn(a) { a.1st != policy || a.3rd < 0 },
      )
  }
}

fn sound(job: Job) -> Bool {
  let is_root = fn(h) { length_of_bytearray(h) == 32 }
  and {
    length_of_bytearray(job.owner) == 28,
    is_root(job.circuit),
    is_root(job.inputs),
    is_root(job.bsk),
    is_root(job.ksk),
    job.fee >= 0,
    job.bond > 0,
    job.stake > 0,
    job.window > 0,
    job.response > 0,
  }
}

pub fn spend(
  datum: Option<Data>,
  action: Action,
  own_ref: OutputReference,
  self: Transaction,
) -> Bool {
  expect Some(datum) = datum
  expect Record { job, state }: Record = datum
  let Transaction { inputs, outputs, validity_range, extra_signatories, .. } = self
  expect Some(own) = transaction.find_input(inputs, own_ref)
  let own = own.output
  expect Script(ours) = own.address.payment_credential
  // One job to a transaction, so that no payment counts twice.
  expect [_] = list.filter(inputs, fn(i) { is_ours(i.output, ours) })
  let signed = fn(who) { list.has(extra_signatories, who) }
  // The job goes on with `change` more lovelace in it.
  let goes_on = fn(state: State, change: Int) {
    expect [next] = list.filter(outputs, fn(o) { is_ours(o, ours) })
    and {
      next.address == own.address,
      next.datum == InlineDatum(Record { job, state }),
      next.value == assets.add(own.value, "", "", change),
      next.reference_script == None,
    }
  }
  let paid = fn(who: KeyHash, amount: Int) {
    is_paid(outputs, own_ref, who, amount)
  }
  // The worker loses its bond, and the job is open again.
  let struck = fn(challenger: KeyHash) {
    let reward = job.bond / 2
    and {
      paid(challenger, job.stake + reward),
      donated(self) >= job.bond - reward,
      goes_on(Posted, -job.bond - job.stake),
    }
  }
  when state is {
    Posted ->
      when action is {
        Claim { worker, claim } -> {
          let now = latest(validity_range)
          let state = Claimed { worker, claim, until: now + job.window }
          and {
            length_of_bytearray(worker) == 28,
            length_of_bytearray(claim) == 32,
            signed(worker),
            goes_on(state, job.bond),
          }
        }
        Cancel -> and {
            signed(job.owner),
            !list.any(outputs, fn(o) { is_ours(o, ours) }),
            // The token must not outlive the job, or it could mark a false one.
            assets.tokens(self.mint, ours) == assets.tokens(
              assets.negate(own.value),
              ours,
            ),
          }
        _ -> fail
      }
    Claimed { worker, claim, until } ->
      when action is {
        Dispute { challenger } -> {
          let now = latest(validity_range)
          let state = Disputed {
            worker,
            claim,
            challenger,
            turn: ShowGates,
            until: now + job.response,
          }
          and {
            now <= until,
            length_of_bytearray(challenger) == 28,
            signed(challenger),
            goes_on(state, job.stake),
          }
        }
        Finalise -> and {
            earliest(validity_range) > until,
            paid(worker, job.bond + job.fee),
            goes_on(Final { claim }, -job.bond - job.fee),
          }
        _ -> fail
      }
    Disputed { worker, claim, challenger, turn, until } -> {
      let roots = Roots {
        circuit: job.circuit,
        inputs: job.inputs,
        bsk: job.bsk,
        ksk: job.ksk,
        claim,
      }
      when action is {
        Play(move) -> {
          let now = latest(validity_range)
          let turn_after = play(roots, turn, move)
          let who = if is_workers(turn) {
            worker
          } else {
            challenger
          }
          let state = Disputed {
            worker,
            claim,
            challenger,
            turn: turn_after,
            until: now + job.response,
          }
          now <= until && signed(who) && goes_on(state, 0)
        }
        // Good at any time: a proof does not go stale.
        Refute(refutation) ->
          refutes(roots, turn, refutation) && struck(challenger)
        Timeout -> {
          expect earliest(validity_range) > until
          if is_workers(turn) {
            struck(challenger)
          } else {
            // Somebody else may still know better, so the window starts again.
            let until = latest(validity_range) + job.window
            and {
              paid(worker, job.stake),
              goes_on(Claimed { worker, claim, until }, -job.stake),
            }
          }
        }
        _ -> fail
      }
    }
    Final { .. } -> fail
  }
}

fn is_ours(output: Output, script: ByteArray) -> Bool {
  output.address.payment_credential == Script(script)
}

fn record_of(output: Output) -> Record {
  expect InlineDatum(data) = output.datum
  expect record: Record = data
  record
}

/// Whether an output tagged with the job's input pays `who`.
fn is_paid(
  outputs: List<Output>,
  own_ref: OutputReference,
  who: KeyHash,
  amount: Int,
) -> Bool {
  list.any(
    outputs,
    fn(o) {
      and {
        o.address.payment_credential == VerificationKey(who),
        o.datum == InlineDatum(own_ref),
        lovelace_of(o.value) >= amount,
      }
    },
  )
}

fn donated(self: Transaction) -> Int {
  when self.treasury_donation is {
    Some(amount) -> amount
    None -> 0
  }
}

/// The last moment the transaction can land, not far after the first.
fn latest(range: Interval) -> Int {
  expect Finite(from) = range.lower_bound.bound_type
  expect Finite(to) = range.upper_bound.bound_type
  expect to - from <= max_range
  to
}

fn earliest(range: Interval) -> Int {
  expect Finite(from) = range.lower_bound.bound_type
  from
}

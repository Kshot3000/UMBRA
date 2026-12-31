//// A computation on encrypted data, settled by dispute. The rules are in
//// `lib/umbra_court/contract.ak`.

use cardano/assets.{PolicyId}
use cardano/transaction.{OutputReference, Transaction}
use umbra_court/contract.{Action, MintAction}

validator court {
  mint(action: MintAction, policy: PolicyId, self: Transaction) {
    contract.mint(action, policy, self)
  }

  spend(
    datum: Option<Data>,
    action: Action,
    own_ref: OutputReference,
    self: Transaction,
  ) {
    contract.spend(datum, action, own_ref, self)
  }

  else(_) {
    fail
  }
}

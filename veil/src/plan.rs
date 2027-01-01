//! Which commitments of a circuit are worth handing out.
//!
//! About half of a proof's commitments are to columns of bits and small
//! numbers. Those are nearly free to compute, and masking would turn them
//! into full-size numbers that cost as much to send as any other.
//!
//! The choice must not depend on the secrets of the proof being made: whether
//! a column was sent would then say something about it. So a plan is made once
//! per circuit, from a sample witness, and is public like the proving key.

use ff::PrimeField;

use crate::{share::Basis, Fq};

/// One commitment of the proof, in the order the prover makes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    pub basis: Basis,
    pub n: usize,
    pub delegate: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub steps: Vec<Step>,
}

impl Plan {
    /// Adds the step that a sample commitment stands for: handed out if at
    /// least half of its numbers are full-size.
    pub(crate) fn record(&mut self, basis: Basis, sample: &[Fq]) {
        let full = sample.iter().filter(|x| !is_short(x)).count();
        self.steps.push(Step {
            basis,
            n: sample.len(),
            delegate: 2 * full >= sample.len(),
        });
    }

    /// Whether step `i` is handed out. A proof of another shape than the
    /// plan's gets no help rather than a wrong answer.
    pub(crate) fn delegates(&self, i: usize, basis: Basis, n: usize) -> bool {
        self.steps.get(i)
            == Some(&Step {
                basis,
                n,
                delegate: true,
            })
    }

    pub fn delegated(&self) -> impl Iterator<Item = &Step> {
        self.steps.iter().filter(|s| s.delegate)
    }
}

/// Whether `x` or `−x` fits in 64 bits, which makes it cheap to commit to.
fn is_short(x: &Fq) -> bool {
    let fits = |x: &Fq| x.to_repr().as_ref()[8..].iter().all(|b| *b == 0);
    fits(x) || fits(&-*x)
}

#[cfg(test)]
mod tests {
    use ff::Field;
    use rand::rngs::OsRng;

    use super::*;

    #[test]
    fn small_columns_stay_and_large_ones_go() {
        let mut plan = Plan::default();
        plan.record(
            Basis::Lagrange,
            &[Fq::ONE, -Fq::ONE, Fq::ZERO, Fq::from(u64::MAX)],
        );
        plan.record(Basis::Monomial, &[Fq::random(OsRng); 4]);
        assert!(!plan.delegates(0, Basis::Lagrange, 4));
        assert!(plan.delegates(1, Basis::Monomial, 4));
        // Any mismatch with the recorded shape means no delegation.
        assert!(!plan.delegates(1, Basis::Lagrange, 4));
        assert!(!plan.delegates(1, Basis::Monomial, 5));
        assert!(!plan.delegates(2, Basis::Monomial, 4));
    }
}

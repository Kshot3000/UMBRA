//! What a helper runs: one multi-scalar multiplication over the public points.

use std::{io, sync::Arc};

use midnight_proofs::poly::{
    commitment::{Params, PolynomialCommitmentScheme},
    EvaluationDomain,
};

use crate::{
    share::{Basis, Share},
    Fq, Srs, Stock, G1,
};

/// Computes `Σ scalarsᵢ·Gᵢ`.
pub trait Engine: Send + Sync {
    fn msm(&self, basis: Basis, scalars: &[Fq]) -> io::Result<G1>;
}

/// Midnight's own CPU code.
pub struct Cpu {
    srs: Arc<Srs>,
    domain: EvaluationDomain<Fq>,
}

impl Cpu {
    pub fn new(srs: Arc<Srs>) -> Self {
        let domain = EvaluationDomain::new(1, srs.max_k());
        Cpu { srs, domain }
    }
}

impl Engine for Cpu {
    fn msm(&self, basis: Basis, scalars: &[Fq]) -> io::Result<G1> {
        let n = 1usize << self.srs.max_k();
        if scalars.is_empty() || scalars.len() > n {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "length outside the SRS",
            ));
        }
        let mut v = scalars.to_vec();
        v.resize(n, <Fq as ff::Field>::ZERO);
        Ok(match basis {
            Basis::Monomial => Stock::commit(&self.srs, &self.domain.coeff_from_vec(v)),
            Basis::Lagrange => Stock::commit_lagrange(&self.srs, &self.domain.lagrange_from_vec(v)),
        })
    }
}

/// Someone who commits to a share. In-process for tests, or across a network.
pub trait Helper: Send + Sync {
    fn commit(&self, basis: Basis, n: usize, share: &Share) -> io::Result<G1>;

    /// Hands the share over and returns without the answer, so that two
    /// helpers can work at once for a prover that has one thread. A helper
    /// that cannot do that answers before this returns.
    fn ask<'a>(&'a self, basis: Basis, n: usize, share: &Share) -> Answer<'a> {
        let answer = self.commit(basis, n, share);
        Box::new(move || answer)
    }
}

/// Waits for what was asked.
pub type Answer<'a> = Box<dyn FnOnce() -> io::Result<G1> + 'a>;

/// An engine used directly, without a network.
pub struct InProcess<E>(pub E);

impl<E: Engine> Helper for InProcess<E> {
    fn commit(&self, basis: Basis, n: usize, share: &Share) -> io::Result<G1> {
        self.0.msm(basis, &share.expand(n))
    }
}

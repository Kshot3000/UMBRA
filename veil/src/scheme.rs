//! Midnight's commitment scheme, with the heavy commitments handed out.

use std::{
    fmt,
    hash::Hash,
    io,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use ff::Field;
use midnight_curves::{Bls12, G1Projective};
use midnight_proofs::{
    poly::{
        commitment::{Guard, Params, PolynomialCommitmentScheme},
        kzg::{msm::DualMSM, params::ParamsVerifierKZG},
        Coeff, Error, LagrangeCoeff, Polynomial, ProverQuery, VerifierQuery,
    },
    transcript::{Hashable, Sampleable, Transcript},
};
use rand::rngs::OsRng;

use crate::{
    engine::{Engine, Helper},
    plan::Plan,
    share::{fresh_seed, mask, Basis, Share},
    Fq, Srs, Stock, G1,
};

/// A random list whose commitment was computed in advance. It hides one
/// commitment, once: it cannot be copied, and using it consumes it.
pub struct Mask {
    basis: Basis,
    n: usize,
    seed: [u8; 32],
    point: G1,
}

/// Masks for one proof, made by the prover itself ahead of time.
#[derive(Default)]
pub struct MaskBank(Vec<Mask>);

impl MaskBank {
    /// Does now the work that [`Help::One`] will not have to do later: one
    /// commitment for each one the plan hands out.
    pub fn prepare(plan: &Plan, engine: &dyn Engine) -> io::Result<Self> {
        plan.delegated()
            .map(|s| {
                let seed = fresh_seed(&mut OsRng);
                let point = engine.msm(s.basis, &crate::share::expand(&seed, s.n))?;
                Ok(Mask {
                    basis: s.basis,
                    n: s.n,
                    seed,
                    point,
                })
            })
            .collect::<io::Result<_>>()
            .map(MaskBank)
    }

    fn take(&mut self, basis: Basis, n: usize) -> Option<Mask> {
        let i = self.0.iter().position(|m| m.basis == basis && m.n == n)?;
        Some(self.0.swap_remove(i))
    }
}

/// Who helps, and what has to be true for the secrets to stay secret.
pub enum Help {
    /// Nobody: the stock prover.
    Nobody,
    /// Two helpers that do not pool what they receive. The first gets seeds,
    /// so only the second costs bandwidth.
    Two(Arc<dyn Helper>, Arc<dyn Helper>),
    /// One helper, trusted for nothing. The prover did the other half itself
    /// beforehand, so this saves waiting time and no work.
    One(Arc<dyn Helper>, MaskBank),
}

/// What happened while proving.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub commitments: usize,
    pub delegated: usize,
    /// Delegated commitments whose helper failed, done locally instead.
    pub fallbacks: usize,
    pub bytes_up: usize,
    /// Time spent waiting for helpers.
    pub waiting: Duration,
}

pub(crate) struct Query {
    pub helper: usize,
    pub basis: Basis,
    pub n: usize,
    pub share: Share,
    pub answer: G1,
}

pub(crate) enum Mode {
    Record(Plan),
    Prove { plan: Plan, help: Help },
}

pub(crate) struct Session {
    pub mode: Mode,
    pub report: Report,
    pub queries: Vec<Query>,
}

/// The public points, and the help available for one proof.
#[derive(Clone)]
pub struct VeilParams {
    pub(crate) srs: Arc<Srs>,
    pub(crate) session: Arc<Mutex<Session>>,
}

impl VeilParams {
    pub(crate) fn new(srs: Arc<Srs>, mode: Mode) -> Self {
        let session = Session {
            mode,
            report: Report::default(),
            queries: vec![],
        };
        VeilParams {
            srs,
            session: Arc::new(Mutex::new(session)),
        }
    }

    fn commit_with(&self, basis: Basis, scalars: &[Fq], local: impl FnOnce() -> G1) -> G1 {
        let mut session = self.session.lock().expect("no commitment panics");
        let Session {
            mode,
            report,
            queries,
        } = &mut *session;
        let step = report.commitments;
        report.commitments += 1;
        let (plan, help) = match mode {
            Mode::Record(plan) => {
                plan.record(basis, scalars);
                return local();
            }
            Mode::Prove { plan, help } => (plan, help),
        };
        if !plan.delegates(step, basis, scalars.len()) {
            return local();
        }
        let n = scalars.len();
        let outcome = match help {
            Help::Nobody => return local(),
            Help::Two(a, b) => {
                let seed = fresh_seed(&mut OsRng);
                let shares = [Share::Seed(seed), Share::Masked(mask(scalars, &seed))];
                report.bytes_up += shares[0].wire_len() + shares[1].wire_len();
                let start = Instant::now();
                let answers = both(
                    || a.commit(basis, n, &shares[0]),
                    || b.commit(basis, n, &shares[1]),
                );
                report.waiting += start.elapsed();
                match answers {
                    (Ok(x), Ok(y)) => {
                        for (helper, (share, answer)) in shares.into_iter().zip([x, y]).enumerate()
                        {
                            queries.push(Query {
                                helper,
                                basis,
                                n,
                                share,
                                answer,
                            });
                        }
                        Some(x + y)
                    }
                    _ => None,
                }
            }
            Help::One(helper, bank) => bank.take(basis, n).and_then(|m| {
                let share = Share::Masked(mask(scalars, &m.seed));
                report.bytes_up += share.wire_len();
                let start = Instant::now();
                let answer = helper.commit(basis, n, &share);
                report.waiting += start.elapsed();
                let answer = answer.ok()?;
                queries.push(Query {
                    helper: 0,
                    basis,
                    n,
                    share,
                    answer,
                });
                Some(answer + m.point)
            }),
        };
        match outcome {
            Some(point) => {
                report.delegated += 1;
                point
            }
            None => {
                report.fallbacks += 1;
                local()
            }
        }
    }
}

/// Runs both at once where there are threads.
fn both<T: Send>(a: impl FnOnce() -> T + Send, b: impl FnOnce() -> T + Send) -> (T, T) {
    if cfg!(target_family = "wasm") {
        return (a(), b());
    }
    std::thread::scope(|s| {
        let a = s.spawn(a);
        let b = b();
        (a.join().expect("a helper call does not panic"), b)
    })
}

impl fmt::Debug for VeilParams {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "VeilParams(k = {})", self.srs.max_k())
    }
}

impl Params for VeilParams {
    fn max_k(&self) -> u32 {
        self.srs.max_k()
    }

    fn downsize(&mut self, new_k: u32) {
        Arc::make_mut(&mut self.srs).downsize(new_k)
    }
}

/// [`Stock`], except that commitments may be handed out.
#[derive(Clone, Debug)]
pub struct Veiled;

/// Midnight's verification guard under this scheme's name.
pub struct VeiledGuard(DualMSM<Bls12>);

impl Guard<Fq, Veiled> for VeiledGuard {
    fn verify(self, params: &ParamsVerifierKZG<Bls12>) -> Result<(), Error> {
        Guard::<Fq, Stock>::verify(self.0, params)
    }
}

impl PolynomialCommitmentScheme<Fq> for Veiled {
    type Parameters = VeilParams;
    type VerifierParameters = ParamsVerifierKZG<Bls12>;
    type Commitment = G1Projective;
    type VerificationGuard = VeiledGuard;

    fn gen_params(k: u32) -> VeilParams {
        let mode = Mode::Prove {
            plan: Plan::default(),
            help: Help::Nobody,
        };
        VeilParams::new(Arc::new(Stock::gen_params(k)), mode)
    }

    fn get_verifier_params(params: &VeilParams) -> ParamsVerifierKZG<Bls12> {
        params.srs.verifier_params()
    }

    fn commit(params: &VeilParams, poly: &Polynomial<Fq, Coeff>) -> G1 {
        params.commit_with(Basis::Monomial, poly, || Stock::commit(&params.srs, poly))
    }

    fn commit_lagrange(params: &VeilParams, poly: &Polynomial<Fq, LagrangeCoeff>) -> G1 {
        params.commit_with(Basis::Lagrange, poly, || {
            Stock::commit_lagrange(&params.srs, poly)
        })
    }

    /// The last two commitments of a proof are made in here, where the
    /// released prover offers no way to reach them. They stay local.
    fn multi_open<T: Transcript>(
        params: &VeilParams,
        queries: &[ProverQuery<Fq>],
        transcript: &mut T,
    ) -> Result<(), Error>
    where
        Fq: Sampleable<T::Hash> + Hash + Ord + Hashable<T::Hash>,
        G1Projective: Hashable<T::Hash>,
    {
        Stock::multi_open(&params.srs, queries, transcript)
    }

    /// Proofs are ordinary Midnight proofs: verify them with [`Stock`].
    fn multi_prepare<'com, T: Transcript>(
        _: &[VerifierQuery<'com, Fq, Self>],
        _: &mut T,
    ) -> Result<VeiledGuard, Error>
    where
        Fq: Sampleable<T::Hash> + Hash + Ord + Hashable<T::Hash>,
        G1Projective: 'com + Hashable<T::Hash>,
    {
        Err(Error::OpeningError)
    }
}

/// The helpers whose answers were wrong, found with one random combination of
/// each helper's shares per basis.
pub(crate) fn blame(queries: &[Query], engine: &dyn Engine) -> io::Result<Vec<usize>> {
    let mut groups = std::collections::BTreeMap::<(usize, Basis), (Vec<Fq>, G1)>::new();
    for q in queries {
        let weight = Fq::random(OsRng);
        let (sum, claimed) = groups
            .entry((q.helper, q.basis))
            .or_insert_with(|| (vec![], <G1 as group::Group>::identity()));
        if sum.len() < q.n {
            sum.resize(q.n, Fq::ZERO);
        }
        for (s, x) in sum.iter_mut().zip(q.share.expand(q.n)) {
            *s += weight * x;
        }
        *claimed += q.answer * weight;
    }
    let mut guilty = vec![];
    for ((helper, basis), (sum, claimed)) in groups {
        if engine.msm(basis, &sum)? != claimed && !guilty.contains(&helper) {
            guilty.push(helper);
        }
    }
    Ok(guilty)
}

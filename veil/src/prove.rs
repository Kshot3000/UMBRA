//! Making a proof with help, and refusing to hand out a bad one.

use std::{fmt, io, sync::Arc};

use blake2b_simd::State;
use midnight_proofs::{
    plonk::{self, create_proof, prepare, Circuit, ProvingKey, VerifyingKey},
    poly::commitment::Guard,
    transcript::{CircuitTranscript, Transcript},
    utils::SerdeFormat,
};
use rand::{CryptoRng, RngCore};

use crate::{
    engine::Cpu,
    plan::Plan,
    scheme::{blame, Help, Mode, Report, VeilParams, Veiled},
    Fq, Srs, Stock, G1,
};

#[derive(Debug)]
pub enum Error {
    /// The circuit or the witness is at fault, as with the stock prover.
    Prover(plonk::Error),
    /// The finished proof does not verify because these helpers (0 or 1)
    /// answered wrongly. Nothing was released; prove again without them.
    BadHelpers(Vec<usize>),
    /// The proof does not verify and every helper was right.
    Invalid,
    Io(io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Prover(e) => write!(f, "{e}"),
            Error::BadHelpers(who) => write!(f, "wrong answers from helpers {who:?}"),
            Error::Invalid => f.write_str("the proof does not verify"),
            Error::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}

/// A circuit's keys: Midnight's own, and the same proving key under
/// [`Veiled`]'s name.
pub struct Keys {
    vk: VerifyingKey<Fq, Stock>,
    pk: ProvingKey<Fq, Veiled>,
}

impl Keys {
    /// Takes over a proving key that Midnight's own key generation made.
    pub fn adopt<C: Circuit<Fq>>(
        pk: &ProvingKey<Fq, Stock>,
        #[allow(unused)] params: C::Params,
    ) -> io::Result<Self> {
        let bytes = pk.to_bytes(SerdeFormat::RawBytesUnchecked);
        let pk_veiled =
            ProvingKey::from_bytes::<C>(&bytes, SerdeFormat::RawBytesUnchecked, params)?;
        Ok(Keys {
            vk: pk.get_vk().clone(),
            pk: pk_veiled,
        })
    }
}

/// The public inputs of a proof: the commitments to the first columns, if the
/// circuit has committed ones, then the values of all columns.
pub struct Public<'a> {
    pub committed: &'a [G1],
    pub columns: &'a [&'a [Fq]],
}

/// Makes the plan for a circuit, by proving once with a sample witness.
pub fn plan<C: Circuit<Fq>>(
    srs: &Arc<Srs>,
    keys: &Keys,
    sample: C,
    public: &Public,
    rng: impl RngCore + CryptoRng,
) -> Result<Plan, Error> {
    let params = VeilParams::new(srs.clone(), Mode::Record(Plan::default()));
    run(&params, keys, sample, public, rng)?;
    let session = params.session.lock().expect("proving is over");
    match &session.mode {
        Mode::Record(plan) => Ok(plan.clone()),
        Mode::Prove { .. } => unreachable!("the mode never changes"),
    }
}

/// Proves with help, and checks the proof with Midnight's verifier before
/// returning it.
pub fn prove<C: Circuit<Fq>>(
    srs: &Arc<Srs>,
    keys: &Keys,
    circuit: C,
    public: &Public,
    plan: &Plan,
    help: Help,
    rng: impl RngCore + CryptoRng,
) -> Result<(Vec<u8>, Report), Error> {
    let params = VeilParams::new(
        srs.clone(),
        Mode::Prove {
            plan: plan.clone(),
            help,
        },
    );
    let proof = run(&params, keys, circuit, public, rng)?;
    let session = params.session.lock().expect("proving is over");
    if verify(srs, keys, public, &proof).is_ok() {
        return Ok((proof, session.report.clone()));
    }
    match blame(&session.queries, &Cpu::new(srs.clone())).map_err(Error::Io)? {
        guilty if guilty.is_empty() => Err(Error::Invalid),
        guilty => Err(Error::BadHelpers(guilty)),
    }
}

fn run<C: Circuit<Fq>>(
    params: &VeilParams,
    keys: &Keys,
    circuit: C,
    public: &Public,
    rng: impl RngCore + CryptoRng,
) -> Result<Vec<u8>, Error> {
    let mut transcript = CircuitTranscript::<State>::init();
    create_proof::<Fq, Veiled, _, C>(
        params,
        &keys.pk,
        &[circuit],
        public.committed.len(),
        &[public.columns],
        &mut transcript,
        rng,
    )
    .map_err(Error::Prover)?;
    Ok(transcript.finalize())
}

/// Midnight's verifier.
pub fn verify(srs: &Srs, keys: &Keys, public: &Public, proof: &[u8]) -> Result<(), plonk::Error> {
    let mut transcript = CircuitTranscript::<State>::init_from_bytes(proof);
    let guard = prepare::<Fq, Stock, _>(
        &keys.vk,
        &[public.committed],
        &[&public.columns[public.committed.len()..]],
        &mut transcript,
    )?;
    transcript
        .assert_empty()
        .map_err(|_| plonk::Error::Opening)?;
    guard
        .verify(&srs.verifier_params())
        .map_err(|_| plonk::Error::Opening)
}

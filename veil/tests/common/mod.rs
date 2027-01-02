//! A Midnight circuit to prove: "I know a message with this SHA-256 hash",
//! written with Midnight's standard library as any application would.
#![allow(dead_code)]

use std::sync::Arc;

use group::Group;
use midnight_circuits::{
    instructions::{AssignmentInstructions, PublicInputInstructions},
    types::{AssignedByte, Instantiable},
};
use midnight_proofs::{
    circuit::{Layouter, Value},
    plonk::Error,
    poly::commitment::Params,
};
use midnight_zk_stdlib::{
    MidnightCircuit, MidnightPK, MidnightVK, Relation, ZkStdLib, ZkStdLibArch,
};
use rand::rngs::OsRng;
use sha2::{Digest, Sha256};
use umbra_veil::{
    plan::Plan,
    prove::{self, Keys, Public},
    scheme::{Help, Report},
    Fq, Srs, G1,
};

#[derive(Clone)]
pub struct Preimage(pub usize);

impl Relation for Preimage {
    type Instance = [u8; 32];
    type Witness = Vec<u8>;
    type Error = Error;

    fn format_instance(hash: &[u8; 32]) -> Result<Vec<Fq>, Error> {
        Ok(hash
            .iter()
            .flat_map(AssignedByte::<Fq>::as_public_input)
            .collect())
    }

    fn circuit(
        &self,
        std: &ZkStdLib,
        layouter: &mut impl Layouter<Fq>,
        _: Value<[u8; 32]>,
        message: Value<Vec<u8>>,
    ) -> Result<(), Error> {
        let bytes = std.assign_many(layouter, &message.transpose_vec(self.0))?;
        let hash = std.sha2_256(layouter, &bytes)?;
        hash.iter()
            .try_for_each(|b| std.constrain_as_public_input(layouter, b))
    }

    fn used_chips(&self) -> ZkStdLibArch {
        ZkStdLibArch {
            sha2_256: true,
            ..Default::default()
        }
    }

    fn write_relation<W: std::io::Write>(&self, _: &mut W) -> std::io::Result<()> {
        Ok(())
    }

    fn read_relation<R: std::io::Read>(_: &mut R) -> std::io::Result<Self> {
        unimplemented!("not stored")
    }
}

pub struct Setup<R: Relation = Preimage> {
    pub k: u32,
    pub relation: R,
    pub srs: Arc<Srs>,
    pub stock_vk: MidnightVK,
    pub stock_pk: MidnightPK<R>,
    pub keys: Keys,
    pub plan: Plan,
}

impl<R> Setup<R>
where
    R: Relation,
    R::Instance: Clone,
    R::Witness: Clone,
    Error: From<R::Error>,
{
    /// Makes the keys, and the plan from a sample that is not the secret.
    pub fn of(relation: R, srs: Arc<Srs>, sample: (R::Instance, R::Witness)) -> Self {
        let k = srs.max_k();
        let stock_vk = midnight_zk_stdlib::setup_vk(&srs, &relation);
        let stock_pk = midnight_zk_stdlib::setup_pk(&relation, &stock_vk);
        let keys =
            Keys::adopt::<MidnightCircuit<R>>(stock_pk.pk(), (relation.used_chips(), k as u8))
                .unwrap();
        let mut s = Setup {
            k,
            relation,
            srs,
            stock_vk,
            stock_pk,
            keys,
            plan: Plan::default(),
        };
        s.plan = s
            .with_public(sample, |circuit, public| {
                prove::plan(&s.srs, &s.keys, circuit, public, OsRng)
            })
            .unwrap();
        s
    }

    fn with_public<T>(
        &self,
        (instance, witness): (R::Instance, R::Witness),
        f: impl FnOnce(MidnightCircuit<R>, &Public) -> T,
    ) -> T {
        let values = R::format_instance(&instance).map_err(Error::from).unwrap();
        let circuit = MidnightCircuit::new(
            &self.relation,
            Value::known(instance),
            Value::known(witness),
            Some(self.k),
        );
        f(
            circuit,
            &Public {
                committed: &[G1::identity()],
                columns: &[&[], &values],
            },
        )
    }

    pub fn prove_that(
        &self,
        statement: (R::Instance, R::Witness),
        help: Help,
    ) -> Result<(Vec<u8>, Report), prove::Error> {
        self.with_public(statement, |circuit, public| {
            prove::prove(
                &self.srs, &self.keys, circuit, public, &self.plan, help, OsRng,
            )
        })
    }

    /// Midnight's own verification, through its standard library.
    pub fn accepts(&self, instance: &R::Instance, proof: &[u8]) -> bool {
        midnight_zk_stdlib::verify::<R, blake2b_simd::State>(
            &self.srs.verifier_params(),
            &self.stock_vk,
            instance,
            None,
            proof,
        )
        .is_ok()
    }
}

fn hash(message: &[u8]) -> [u8; 32] {
    Sha256::digest(message).into()
}

impl Setup {
    /// Points made here, for tests only: whoever makes them can forge proofs.
    pub fn new(k: u32, message_len: usize) -> Self {
        Self::with_points(Arc::new(Srs::unsafe_setup(k, OsRng)), message_len)
    }

    pub fn with_points(srs: Arc<Srs>, message_len: usize) -> Self {
        let sample = vec![0xa5; message_len];
        Self::of(Preimage(message_len), srs, (hash(&sample), sample))
    }

    pub fn prove(&self, message: &[u8], help: Help) -> Result<(Vec<u8>, Report), prove::Error> {
        self.prove_that((hash(message), message.to_vec()), help)
    }

    pub fn stock_accepts(&self, message: &[u8], proof: &[u8]) -> bool {
        self.accepts(&hash(message), proof)
    }
}

/// A proof to time, over and over. It says whether Midnight accepts it.
pub type Job = Box<dyn Fn(Help) -> Result<(bool, Report), prove::Error>>;

/// The SHA-256 circuit with a message of this length.
pub fn hash_job(srs: Arc<Srs>, message_len: usize) -> Job {
    let s = Setup::with_points(srs, message_len);
    let message = vec![7; message_len];
    Box::new(move |help| {
        let (proof, report) = s.prove(&message, help)?;
        Ok((s.stock_accepts(&message, &proof), report))
    })
}

/// Midnight's own circuit for spending a private coin. Built in `wallet/`.
#[cfg(feature = "wallet")]
pub mod wallet {
    use ff::PrimeField;
    use midnight_zkir::{IrSource, Preprocessed};

    use super::*;

    pub const K: u32 = 15;
    type Statement = (Vec<Fq>, Preprocessed);

    fn numbers(rest: &mut &[u8]) -> Vec<Fq> {
        let (len, tail) = rest.split_at(4);
        let (body, tail) = tail.split_at(32 * u32::from_le_bytes(len.try_into().unwrap()) as usize);
        *rest = tail;
        body.chunks(32).map(number).collect()
    }

    fn number(bytes: &[u8]) -> Fq {
        Fq::from_repr(bytes.try_into().unwrap()).unwrap()
    }

    fn statement(mut file: &[u8]) -> Statement {
        let (memory, pis) = (numbers(&mut file), numbers(&mut file));
        let witness = Preprocessed {
            memory,
            pis: pis.clone(),
            pi_skips: vec![],
            binding_input: number(file),
            comm_comm: None,
        };
        (pis, witness)
    }

    pub fn setup(srs: Arc<Srs>) -> (Setup<IrSource>, Statement) {
        let code = include_bytes!("../../wallet/testdata/spend.bzkir");
        let circuit = IrSource::load_from_tagged(std::io::Cursor::new(code)).unwrap();
        let sample = statement(include_bytes!("../../wallet/testdata/spend-sample.bin"));
        let spend = statement(include_bytes!("../../wallet/testdata/spend.bin"));
        (Setup::of(circuit, srs, sample), spend)
    }

    pub fn spend_job(srs: Arc<Srs>) -> Job {
        let (s, spend) = setup(srs);
        Box::new(move |help| {
            let (proof, report) = s.prove_that(spend.clone(), help)?;
            Ok((s.accepts(&spend.0, &proof), report))
        })
    }
}

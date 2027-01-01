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

pub struct Setup {
    pub k: u32,
    pub relation: Preimage,
    pub srs: Arc<Srs>,
    pub stock_vk: MidnightVK,
    pub stock_pk: MidnightPK<Preimage>,
    pub keys: Keys,
    pub plan: Plan,
}

impl Setup {
    /// Points made here, for tests only: whoever makes them can forge proofs.
    pub fn new(k: u32, message_len: usize) -> Self {
        Self::with_points(Arc::new(Srs::unsafe_setup(k, OsRng)), message_len)
    }

    pub fn with_points(srs: Arc<Srs>, message_len: usize) -> Self {
        let k = srs.max_k();
        let relation = Preimage(message_len);
        let stock_vk = midnight_zk_stdlib::setup_vk(&srs, &relation);
        let stock_pk = midnight_zk_stdlib::setup_pk(&relation, &stock_vk);
        let keys = Keys::adopt::<MidnightCircuit<Preimage>>(
            stock_pk.pk(),
            (relation.used_chips(), k as u8),
        )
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
        let sample = vec![0xa5; message_len];
        s.plan = s
            .with_public(&sample, |circuit, public| {
                prove::plan(&s.srs, &s.keys, circuit, public, OsRng)
            })
            .unwrap();
        s
    }

    pub fn hash(&self, message: &[u8]) -> [u8; 32] {
        Sha256::digest(message).into()
    }

    fn with_public<T>(
        &self,
        message: &[u8],
        f: impl FnOnce(MidnightCircuit<Preimage>, &Public) -> T,
    ) -> T {
        let hash = self.hash(message);
        let values = Preimage::format_instance(&hash).unwrap();
        let circuit = MidnightCircuit::new(
            &self.relation,
            Value::known(hash),
            Value::known(message.to_vec()),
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

    pub fn prove(&self, message: &[u8], help: Help) -> Result<(Vec<u8>, Report), prove::Error> {
        self.with_public(message, |circuit, public| {
            prove::prove(
                &self.srs, &self.keys, circuit, public, &self.plan, help, OsRng,
            )
        })
    }

    /// Midnight's own verification, through its standard library.
    pub fn stock_accepts(&self, message: &[u8], proof: &[u8]) -> bool {
        midnight_zk_stdlib::verify::<Preimage, blake2b_simd::State>(
            &self.srs.verifier_params(),
            &self.stock_vk,
            &self.hash(message),
            None,
            proof,
        )
        .is_ok()
    }
}

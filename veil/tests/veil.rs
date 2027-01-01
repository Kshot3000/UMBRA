//! Real Midnight proofs made with helpers that are honest, broken or hostile.

mod common;

use std::{
    io,
    sync::{Arc, Mutex, OnceLock},
};

use common::Setup;
use ff::PrimeField;
use group::Group;
use umbra_veil::{
    engine::{Cpu, Engine, Helper, InProcess},
    prove::Error,
    scheme::{Help, MaskBank},
    share::{Basis, Share},
    G1,
};

const MESSAGE: &[u8; 24] = b"meet me at the east gate";

fn setup() -> &'static Setup {
    static SETUP: OnceLock<Setup> = OnceLock::new();
    SETUP.get_or_init(|| Setup::new(13, MESSAGE.len()))
}

fn honest() -> Arc<dyn Helper> {
    Arc::new(InProcess(Cpu::new(setup().srs.clone())))
}

/// Keeps what it is sent, and answers through `lie`.
struct Spy<L> {
    engine: Cpu,
    seen: Mutex<Vec<(Basis, usize, Share)>>,
    lie: L,
}

impl<L: Fn(usize, G1) -> io::Result<G1> + Send + Sync> Spy<L> {
    fn new(lie: L) -> Arc<Self> {
        Arc::new(Spy {
            engine: Cpu::new(setup().srs.clone()),
            seen: Mutex::default(),
            lie,
        })
    }
}

impl<L: Fn(usize, G1) -> io::Result<G1> + Send + Sync> Helper for Spy<L> {
    fn commit(&self, basis: Basis, n: usize, share: &Share) -> io::Result<G1> {
        let mut seen = self.seen.lock().unwrap();
        seen.push((basis, n, share.clone()));
        let truth = self.engine.msm(basis, &share.expand(n))?;
        (self.lie)(seen.len() - 1, truth)
    }
}

#[test]
fn two_helpers_make_a_proof_that_midnight_accepts() {
    let s = setup();
    let (proof, report) = s.prove(MESSAGE, Help::Two(honest(), honest())).unwrap();
    assert!(s.stock_accepts(MESSAGE, &proof));
    assert!(!s.stock_accepts(b"meet me at the west gate", &proof));
    assert_eq!(report.delegated, s.plan.delegated().count());
    assert!(report.delegated >= 10, "{report:?}");
    assert_eq!(report.fallbacks, 0);
}

#[test]
fn one_helper_and_masks_made_ahead_make_a_proof_that_midnight_accepts() {
    let s = setup();
    let bank = MaskBank::prepare(&s.plan, &Cpu::new(s.srs.clone())).unwrap();
    let (proof, report) = s.prove(MESSAGE, Help::One(honest(), bank)).unwrap();
    assert!(s.stock_accepts(MESSAGE, &proof));
    assert_eq!(report.fallbacks, 0);
}

/// Out of masks means doing the work, never using a mask again.
#[test]
fn an_empty_mask_bank_sends_nothing() {
    let s = setup();
    let spy = Spy::new(|_, p| Ok(p));
    let (proof, report) = s
        .prove(MESSAGE, Help::One(spy.clone(), MaskBank::default()))
        .unwrap();
    assert!(s.stock_accepts(MESSAGE, &proof));
    assert_eq!(report.delegated, 0);
    assert!(spy.seen.lock().unwrap().is_empty());
}

#[test]
fn a_lying_helper_is_caught_and_named() {
    let s = setup();
    // One wrong answer among a dozen, off by the smallest possible amount.
    let liar = Spy::new(|i, p| Ok(if i == 7 { p + G1::generator() } else { p }));
    match s.prove(MESSAGE, Help::Two(honest(), liar.clone())) {
        Err(Error::BadHelpers(who)) => assert_eq!(who, [1]),
        other => panic!("{other:?}"),
    }
    let liar = Spy::new(|_, _| Ok(G1::generator()));
    match s.prove(MESSAGE, Help::Two(liar, honest())) {
        Err(Error::BadHelpers(who)) => assert_eq!(who, [0]),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_helper_that_vanishes_costs_time_and_nothing_else() {
    let s = setup();
    let gone = Spy::new(|i, p| {
        if i < 3 {
            Ok(p)
        } else {
            Err(io::ErrorKind::ConnectionReset.into())
        }
    });
    let (proof, report) = s.prove(MESSAGE, Help::Two(gone, honest())).unwrap();
    assert!(s.stock_accepts(MESSAGE, &proof));
    assert_eq!(report.delegated, 3);
    assert_eq!(
        report.delegated + report.fallbacks,
        s.plan.delegated().count()
    );
}

/// What a helper holds must fit every secret equally well. The secrets' own
/// columns have structure; a helper's view has none, and does not repeat
/// when the same proof is made again.
#[test]
fn a_snooping_helper_sees_only_random_numbers() {
    let s = setup();
    let (a, b) = (Spy::new(|_, p| Ok(p)), Spy::new(|_, p| Ok(p)));
    s.prove(MESSAGE, Help::Two(a.clone(), b.clone())).unwrap();
    s.prove(MESSAGE, Help::Two(a.clone(), b.clone())).unwrap();

    let seeds = a.seen.lock().unwrap();
    assert!(seeds.iter().all(|(_, _, s)| matches!(s, Share::Seed(_))));
    let mut distinct = std::collections::HashSet::new();
    let (mut numbers, mut top_bytes) = (0usize, [0usize; 64]);
    for (_, _, share) in b.seen.lock().unwrap().iter() {
        let Share::Masked(v) = share else {
            panic!("the second helper gets masked numbers")
        };
        for x in v {
            numbers += 1;
            distinct.insert(x.to_repr());
            top_bytes[(x.to_repr().as_ref()[0] >> 2) as usize] += 1;
        }
    }
    assert_eq!(
        distinct.len(),
        numbers,
        "no number appears twice, in either proof"
    );
    // Chi-squared over 64 buckets has mean 63 and standard deviation 11.2.
    let want = numbers as f64 / 64.0;
    let chi2: f64 = top_bytes
        .iter()
        .map(|c| (*c as f64 - want).powi(2) / want)
        .sum();
    assert!(
        chi2 < 63.0 + 6.0 * 11.3,
        "chi-squared {chi2} over {numbers} numbers"
    );
}

/// Which steps are handed out is fixed by the plan, whatever is being proved.
#[test]
fn what_is_sent_does_not_depend_on_the_secret() {
    let s = setup();
    let shape = |message: &[u8]| {
        let (a, b) = (Spy::new(|_, p| Ok(p)), Spy::new(|_, p| Ok(p)));
        s.prove(message, Help::Two(a, b.clone())).unwrap();
        let seen = b.seen.lock().unwrap();
        seen.iter()
            .map(|(basis, n, _)| (*basis, *n))
            .collect::<Vec<_>>()
    };
    assert_eq!(shape(&[0; 24]), shape(&[0xff; 24]));
}

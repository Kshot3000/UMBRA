//! The same proof over real sockets.

mod common;

use std::{
    io,
    net::{SocketAddr, TcpListener},
    sync::Arc,
};

use common::Setup;
use ff::Field;
use rand::rngs::OsRng;
use umbra_veil::{
    engine::{Cpu, Engine, Helper},
    net::{serve, srs_id, Identity, Remote},
    scheme::Help,
    share::{Basis, Share},
    Fq,
};

fn start(s: &Setup) -> (SocketAddr, [u8; 32]) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let identity = Identity::generate().unwrap();
    let print = identity.fingerprint();
    let engine = Arc::new(Cpu::new(s.srs.clone()));
    let (id, max) = (srs_id(&s.srs), 1 << s.k);
    std::thread::spawn(move || serve(listener, &identity, id, max, engine));
    (addr, print)
}

#[test]
fn two_helpers_over_the_network() {
    let message = b"meet me at the east gate";
    let s = Setup::new(13, message.len());
    let id = srs_id(&s.srs);
    let ((a, pa), (b, pb)) = (start(&s), start(&s));
    let first = Arc::new(Remote::connect(a, pa, id).unwrap());
    let second = Arc::new(Remote::connect(b, pb, id).unwrap());
    let (proof, report) = s.prove(message, Help::Two(first.clone(), second)).unwrap();
    assert!(s.stock_accepts(message, &proof));
    assert_eq!(
        (report.delegated, report.fallbacks),
        (s.plan.delegated().count(), 0)
    );

    // A machine in the middle has another certificate.
    assert!(Remote::connect(a, pb, id).is_err());
    // Other public points would give answers that cannot be used.
    let e = Remote::connect(a, pa, [7; 32]).err().unwrap();
    assert_eq!(e.kind(), io::ErrorKind::InvalidData);

    // A request beyond the public points ends that connection, and only that.
    let v: Vec<Fq> = (0..4).map(|_| Fq::random(OsRng)).collect();
    assert!(first
        .commit(Basis::Monomial, (1 << s.k) + 1, &Share::Seed([1; 32]))
        .is_err());
    assert!(first
        .commit(Basis::Monomial, 4, &Share::Masked(v.clone()))
        .is_err());
    let again = Remote::connect(a, pa, id).unwrap();
    let local = Cpu::new(s.srs.clone()).msm(Basis::Monomial, &v).unwrap();
    assert_eq!(
        again.commit(Basis::Monomial, 4, &Share::Masked(v)).unwrap(),
        local
    );
}

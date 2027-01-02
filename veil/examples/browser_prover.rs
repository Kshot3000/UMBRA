//! The prover of `scripts/test_veil_browser.mjs`: it runs in a real browser
//! and its helpers are other processes, reached over WebTransport. The circuit
//! is that of `measure` and `remote_prover`.
#![cfg(target_family = "wasm")]

#[path = "../tests/common/mod.rs"]
mod common;

use std::{cell::RefCell, sync::Arc, time::Instant};

use common::Setup;
use midnight_proofs::utils::SerdeFormat;
use umbra_veil::{browser::Linked, prove::Error, scheme::Help, wire, Srs};

const MESSAGE: [u8; 24] = [7; 24];

thread_local! {
    static INPUT: RefCell<Vec<u8>> = const { RefCell::new(vec![]) };
    static SETUP: RefCell<Option<Setup>> = const { RefCell::new(None) };
    static TEXT: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Room for the file of public points.
#[no_mangle]
pub extern "C" fn input_at(len: usize) -> *mut u8 {
    INPUT.with_borrow_mut(|v| {
        *v = vec![0; len];
        v.as_mut_ptr()
    })
}

/// Makes the keys, and returns where the 32-byte id of the points is.
#[no_mangle]
pub extern "C" fn setup() -> *const u8 {
    let srs = INPUT.with_borrow(|v| {
        Srs::read_custom(&mut &v[..], SerdeFormat::Processed).expect("a file of public points")
    });
    let id = wire::srs_id(&srs).to_vec();
    SETUP.set(Some(Setup::with_points(Arc::new(srs), MESSAGE.len())));
    INPUT.with_borrow_mut(|v| {
        *v = id;
        v.as_ptr()
    })
}

/// One proof, alone or with helpers 0 and 1. Leaves its report as JSON.
#[no_mangle]
pub extern "C" fn prove(helped: u32) {
    let text = SETUP.with_borrow(|s| {
        let s = s.as_ref().expect("setup comes first");
        let help = match helped {
            0 => Help::Nobody,
            _ => Help::Two(Arc::new(Linked(0)), Arc::new(Linked(1))),
        };
        let start = Instant::now();
        let made = s.prove(&MESSAGE, help);
        let total = start.elapsed();
        match made {
            Ok((proof, r)) => format!(
                "{{\"helped\":{},\"total_s\":{:.3},\"waiting_s\":{:.3},\"handed_out\":{},\"fallbacks\":{},\"upload_bytes\":{},\"accepted\":{},\"caught\":[]}}",
                helped != 0,
                total.as_secs_f64(),
                r.waiting.as_secs_f64(),
                r.delegated,
                r.fallbacks,
                r.bytes_up,
                s.stock_accepts(&MESSAGE, &proof),
            ),
            Err(Error::BadHelpers(who)) => format!("{{\"accepted\":false,\"caught\":{who:?}}}"),
            Err(e) => panic!("{e}"),
        }
    });
    TEXT.set(text);
}

#[no_mangle]
pub extern "C" fn text_at() -> *const u8 {
    TEXT.with_borrow(|t| t.as_ptr())
}

#[no_mangle]
pub extern "C" fn text_len() -> usize {
    TEXT.with_borrow(|t| t.len())
}

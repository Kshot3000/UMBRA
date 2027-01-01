//! Helpers for a prover that runs in a web page.
//!
//! The page owns the connections and offers two functions, which
//! `browser/link.js` implements. The prover has one thread and waits in
//! `receive`; the browser suspends the WebAssembly there (JavaScript Promise
//! Integration) and keeps the page alive.

use std::io;

use crate::{
    engine::{Answer, Helper},
    share::{Basis, Share},
    wire, G1,
};

#[link(wasm_import_module = "veil")]
extern "C" {
    /// Queues bytes for a helper. They are copied before it returns.
    fn send(helper: u32, at: *const u8, len: usize);
    /// Waits for exactly `len` bytes from a helper. 0 means it is gone.
    fn receive(helper: u32, at: *mut u8, len: usize) -> u32;
}

/// The helper the page knows by this number, already connected.
pub struct Linked(pub u32);

impl Helper for Linked {
    fn commit(&self, basis: Basis, n: usize, share: &Share) -> io::Result<G1> {
        self.ask(basis, n, share)()
    }

    fn ask<'a>(&'a self, basis: Basis, n: usize, share: &Share) -> Answer<'a> {
        let message = wire::request(basis, n, share);
        if let Ok(m) = &message {
            // SAFETY: the page reads `m.len()` bytes of `m` and keeps none.
            unsafe { send(self.0, m.as_ptr(), m.len()) };
        }
        Box::new(move || {
            message?;
            let mut reply = [0u8; wire::REPLY];
            // SAFETY: the page writes at most `reply.len()` bytes into it, and
            // it lives on this suspended stack.
            if unsafe { receive(self.0, reply.as_mut_ptr(), reply.len()) } == 0 {
                return Err(io::ErrorKind::ConnectionReset.into());
            }
            wire::answer(&reply)
        })
    }
}

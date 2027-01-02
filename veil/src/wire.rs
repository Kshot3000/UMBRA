//! What a prover and a helper say to each other, whatever carries it.
//!
//! A connection starts with the 32-byte id of the public points the prover
//! wants to use, answered by one byte: 1 for yes. A request is
//! `basis (1) | kind (1) | n (4, LE) | 32 or 32·n bytes`, and a reply is
//! `status (1) | compressed point (48)`.

use std::{
    io::{self, Read, Write},
    time::Duration,
};

use ff::PrimeField;
use group::GroupEncoding;
use midnight_proofs::poly::commitment::Params;
use sha2::{Digest, Sha256};

use crate::{
    engine::Engine,
    share::{Basis, Share},
    Fq, Srs, G1,
};

/// No bytes for this long, when some are due, means the other side is gone.
pub const TIMEOUT: Duration = Duration::from_secs(20);
/// How long a prover may compute between two requests. A phone can be much
/// slower than the machine it asks.
pub const THINKING: Duration = Duration::from_secs(300);

/// A connection as a helper sees it.
pub trait Line: Read + Write {
    /// From now on, a read fails after `limit` without a byte.
    fn wait_at_most(&mut self, limit: Duration) -> io::Result<()>;
}

/// Bytes in a reply.
pub const REPLY: usize = 49;

/// The public points, named by their size and their secret's image in G2,
/// which together determine all of them.
pub fn srs_id(srs: &Srs) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"umbra-veil srs v1");
    h.update(srs.max_k().to_le_bytes());
    h.update(srs.s_g2().to_bytes().as_ref());
    h.finalize().into()
}

pub(crate) fn bad(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_owned())
}

pub fn request(basis: Basis, n: usize, share: &Share) -> io::Result<Vec<u8>> {
    let mut msg = Vec::with_capacity(6 + share.wire_len());
    msg.push(u8::from(basis == Basis::Lagrange));
    msg.push(u8::from(matches!(share, Share::Masked(_))));
    msg.extend_from_slice(&u32::try_from(n).map_err(io::Error::other)?.to_le_bytes());
    match share {
        Share::Seed(seed) => msg.extend_from_slice(seed),
        Share::Masked(v) => v
            .iter()
            .for_each(|x| msg.extend_from_slice(x.to_repr().as_ref())),
    }
    Ok(msg)
}

/// The point in a reply, if it is on the curve and in the right subgroup.
pub fn answer(reply: &[u8; REPLY]) -> io::Result<G1> {
    if reply[0] != 1 {
        return Err(bad("the helper could not compute"));
    }
    let mut point = <G1 as GroupEncoding>::Repr::default();
    point.as_mut().copy_from_slice(&reply[1..]);
    Option::from(G1::from_bytes(&point)).ok_or_else(|| bad("not a point"))
}

/// Answers one prover over the public points `srs` until it leaves or sends
/// something that is not a request.
pub fn serve(mut s: impl Line, srs: [u8; 32], max_n: usize, engine: &dyn Engine) -> io::Result<()> {
    let mut wanted = [0u8; 32];
    s.read_exact(&mut wanted)?;
    s.write_all(&[u8::from(wanted == srs)])?;
    s.flush()?;
    if wanted != srs {
        return Ok(());
    }
    loop {
        let mut head = [0u8; 6];
        s.wait_at_most(THINKING)?;
        s.read_exact(&mut head[..1])?;
        s.wait_at_most(TIMEOUT)?;
        s.read_exact(&mut head[1..])?;
        let basis = match head[0] {
            0 => Basis::Monomial,
            1 => Basis::Lagrange,
            _ => return Err(bad("basis")),
        };
        let n = u32::from_le_bytes(head[2..].try_into().expect("4 bytes")) as usize;
        if n == 0 || n > max_n {
            return Err(bad("length"));
        }
        let share = match head[1] {
            0 => {
                let mut seed = [0u8; 32];
                s.read_exact(&mut seed)?;
                Share::Seed(seed)
            }
            1 => {
                let mut bytes = vec![0u8; 32 * n];
                s.read_exact(&mut bytes)?;
                let parse = |c: &[u8]| {
                    Option::from(Fq::from_repr(c.try_into().expect("32 bytes")))
                        .ok_or_else(|| bad("scalar"))
                };
                Share::Masked(
                    bytes
                        .chunks_exact(32)
                        .map(parse)
                        .collect::<io::Result<_>>()?,
                )
            }
            _ => return Err(bad("share kind")),
        };
        match engine.msm(basis, &share.expand(n)) {
            Ok(point) => {
                let mut reply = [0u8; 49];
                reply[0] = 1;
                reply[1..].copy_from_slice(point.to_bytes().as_ref());
                s.write_all(&reply)?;
            }
            Err(_) => s.write_all(&[0u8; 49])?,
        }
        s.flush()?;
    }
}

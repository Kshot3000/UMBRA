//! The helper's engine on an NVIDIA card.
//!
//! A helper's numbers are uniformly random, which is the best case for a GPU:
//! every bucket of the algorithm fills evenly. Unmasked columns are the worst
//! case, because their repeated values all land in a few buckets.

use std::{ffi::c_void, io, sync::Mutex};

use blst::{blst_fp, blst_fr};
use group::{prime::PrimeCurveAffine, Curve, Group};
use midnight_curves::{CurveAffine, G1Affine};
use midnight_proofs::{
    poly::commitment::Params,
    utils::{helpers::ProcessedSerdeObject, SerdeFormat},
};

// Links sppark's device management, which the kernel calls.
use sppark as _;

use crate::{engine::Engine, share::Basis, Fq, Srs, G1};

extern "C" {
    fn umbra_veil_points(points: *const c_void, n: usize) -> *mut c_void;
    fn umbra_veil_msm(
        points: *mut c_void,
        out: *mut c_void,
        scalars: *const c_void,
        n: usize,
    ) -> i32;
}

/// x and y, least significant limb first, in Montgomery form.
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq)]
struct Point([[u64; 6]; 2]);

struct Resident(*mut c_void);
// The object is only used under the mutex below.
unsafe impl Send for Resident {}

pub struct Cuda {
    n: usize,
    /// The points for [`Basis::Monomial`] and [`Basis::Lagrange`]. One lock for
    /// both: they share the card's streams.
    bases: Mutex<[Resident; 2]>,
}

impl Cuda {
    pub fn new(srs: &Srs) -> io::Result<Self> {
        let n = 1usize << srs.max_k();
        // The released crate gives access to the monomial points only through
        // its file format.
        let mut file = vec![];
        srs.write_custom(&mut file, SerdeFormat::RawBytesUnchecked)?;
        let mut rest = &file[4..];
        let monomial: Vec<G1> = (0..n)
            .map(|_| G1::read(&mut rest, SerdeFormat::RawBytesUnchecked))
            .collect::<io::Result<_>>()?;
        Ok(Cuda {
            n,
            bases: Mutex::new([upload(&monomial)?, upload(srs.g_lagrange())?]),
        })
    }
}

fn upload(points: &[G1]) -> io::Result<Resident> {
    let mut affine = vec![G1Affine::identity(); points.len()];
    G1::batch_normalize(points, &mut affine);
    let raw: Vec<Point> = affine
        .iter()
        .map(|p| Point([blst_fp::from(p.x()).l, blst_fp::from(p.y()).l]))
        .collect();
    // SAFETY: `raw` is `raw.len()` points in the layout the kernel asserts.
    let p = unsafe { umbra_veil_points(raw.as_ptr().cast(), raw.len()) };
    if p.is_null() {
        return Err(io::Error::other("the card refused the public points"));
    }
    Ok(Resident(p))
}

impl Engine for Cuda {
    fn msm(&self, basis: Basis, scalars: &[Fq]) -> io::Result<G1> {
        if scalars.is_empty() || scalars.len() > self.n {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "length outside the SRS",
            ));
        }
        let raw: Vec<[u64; 4]> = scalars.iter().map(|x| blst_fr::from(*x).l).collect();
        let mut out = Point::default();
        let bases = self
            .bases
            .lock()
            .map_err(|_| io::Error::other("an earlier call panicked"))?;
        // SAFETY: lengths and layouts are as the kernel asserts, and the
        // resident points outlive the call.
        let status = unsafe {
            umbra_veil_msm(
                bases[usize::from(basis == Basis::Lagrange)].0,
                (&mut out as *mut Point).cast(),
                raw.as_ptr().cast(),
                raw.len(),
            )
        };
        drop(bases);
        if status != 0 {
            return Err(io::Error::other(format!("CUDA error {status}")));
        }
        if out == Point::default() {
            return Ok(G1::identity());
        }
        let [x, y] = out.0;
        Option::<G1Affine>::from(G1Affine::from_xy(
            blst_fp { l: x }.into(),
            blst_fp { l: y }.into(),
        ))
        .map(|p| p.to_curve())
        .ok_or_else(|| io::Error::other("the card returned something that is not a point"))
    }
}

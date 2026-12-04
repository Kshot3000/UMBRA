//! Experimental, OFFLINE addition-only tally replay.
//!
//! This is a separate, versioned SHA-256 commitment format. It deliberately
//! does not change the legacy bridge, the deployed Preview contract, or the
//! historic deployment digests. The verifier must obtain the frozen manifest
//! independently from a trusted source. A successful replay checks committed
//! ciphertext arithmetic, not encryption/key validity, plaintext ranges,
//! correct decryption, authorization, or a ZK proof. Teaching parameters only.

use sha2::{Digest as _, Sha256};
use std::fmt;
use umbra_core::Poly;

/// SHA-256 digest in canonical byte order (no integer conversion).
pub type Digest = [u8; 32];

/// Matches the existing job board's Uint<8> count capacity; this is not a
/// claim that the offline format is understood by the deployed contract.
pub const MAX_INPUTS: usize = 255;
pub const REPLAY_LABEL: &str = "offline-replay-not-a-proof";
const MANIFEST_MAGIC: &[u8] = b"UMBRA-TALLY-REPLAY-V2\0";
const MANIFEST_HEADER_LEN: usize = MANIFEST_MAGIC.len() + 4 + 4 + 32 + 32 + 8 + 4;
pub const MAX_MANIFEST_BYTES: usize = MANIFEST_HEADER_LEN + MAX_INPUTS * 32;

const PROFILE_DOMAIN: &[u8] =
    b"UMBRA/offline-tally-v2/profile/rlwe-single-limb-ternary-boxmuller-v1\0";
const CONTEXT_DOMAIN: &[u8] = b"UMBRA/offline-tally-v2/context/add\0";
const INPUT_DOMAIN: &[u8] = b"UMBRA/offline-tally-v2/input\0";
const MANIFEST_DOMAIN: &[u8] = b"UMBRA/offline-tally-v2/manifest\0";
const OUTPUT_DOMAIN: &[u8] = b"UMBRA/offline-tally-v2/output\0";
const BODY_DOMAIN: &[u8] = b"UMBRA/offline-tally-v2/body\0";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReplayError {
    UnsupportedProfile {
        version: u32,
        degree: u32,
    },
    InvalidLength {
        expected: usize,
        supplied: usize,
    },
    NonCanonicalResidue {
        polynomial: &'static str,
        index: usize,
    },
    InvalidManifestMagic,
    ModulusMismatch,
    ProfileMismatch,
    InvalidInputCount {
        supplied: usize,
    },
    InputCountMismatch {
        expected: usize,
        supplied: usize,
    },
    IndexOutOfRange {
        index: u32,
    },
    InputCommitmentMismatch {
        index: usize,
    },
    DuplicateCiphertext {
        index: usize,
    },
    OutputMismatch,
    OutputCommitmentMismatch,
}

impl fmt::Display for ReplayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedProfile { version, degree } => {
                write!(f, "unsupported teaching profile v{version}, N={degree}")
            }
            Self::InvalidLength { expected, supplied } => {
                write!(f, "expected length {expected}, got {supplied}")
            }
            Self::NonCanonicalResidue { polynomial, index } => {
                write!(f, "noncanonical residue in {polynomial}[{index}]")
            }
            Self::InvalidManifestMagic => write!(f, "unsupported manifest format"),
            Self::ModulusMismatch => write!(f, "polynomial modulus differs from profile"),
            Self::ProfileMismatch => write!(f, "ciphertext profile differs from job profile"),
            Self::InvalidInputCount { supplied } => {
                write!(f, "input count {supplied} outside 1..={MAX_INPUTS}")
            }
            Self::InputCountMismatch { expected, supplied } => {
                write!(f, "manifest has {expected} inputs, supplied {supplied}")
            }
            Self::IndexOutOfRange { index } => write!(f, "input index {index} out of range"),
            Self::InputCommitmentMismatch { index } => {
                write!(f, "input {index} does not open its commitment")
            }
            Self::DuplicateCiphertext { index } => {
                write!(f, "input {index} repeats a ciphertext in this job")
            }
            Self::OutputMismatch => write!(f, "output is not the exact ciphertext sum"),
            Self::OutputCommitmentMismatch => write!(f, "output commitment does not match"),
        }
    }
}

impl std::error::Error for ReplayError {}

/// Closed registry for the existing single-limb teaching configurations.
/// No caller-supplied modulus or legacy 64-bit parameter id is accepted.
/// Future profiles require an explicit registry/format review.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TallyProfile {
    version: u32,
    degree: u32,
}

impl TallyProfile {
    pub fn new(version: u32, degree: u32) -> Result<Self, ReplayError> {
        if !matches!(version, 1 | 2) || !matches!(degree, 1024 | 2048 | 4096) {
            return Err(ReplayError::UnsupportedProfile { version, degree });
        }
        Ok(Self { version, degree })
    }

    pub fn degree(self) -> usize {
        self.degree as usize
    }

    pub fn modulus(self) -> u64 {
        match self.version {
            1 => 998_244_353,
            2 => 897_581_057,
            _ => unreachable!("profile is constructed through the closed registry"),
        }
    }

    /// Binds full single-limb tally parameters rather than the FNV id.
    /// The fixed domain identifies the scheme and teaching sampler;
    /// integers are little-endian, including the IEEE754 sigma bits.
    pub fn digest(self) -> Digest {
        let mut h = Sha256::new();
        h.update(PROFILE_DOMAIN);
        h.update(self.version.to_le_bytes());
        h.update(self.degree.to_le_bytes());
        h.update(1u32.to_le_bytes()); // limb count
        h.update(self.modulus().to_le_bytes());
        h.update(3u64.to_le_bytes()); // primitive root
        h.update(3.2f64.to_bits().to_le_bytes()); // Gaussian width
        h.update(4096u64.to_le_bytes()); // tally scale divisor
        h.finalize().into()
    }

    pub fn ciphertext_byte_len(self) -> usize {
        // Closed registry guarantees bounded sizes, including on 32-bit.
        2 * self.degree() * 8
    }
}

/// Immutable, validated ciphertext coefficients: a followed by b. No
/// constructor reduces malformed residues; noncanonical encodings fail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CanonicalCiphertext {
    profile: TallyProfile,
    a: Vec<u64>,
    b: Vec<u64>,
}

impl CanonicalCiphertext {
    pub fn new(profile: TallyProfile, a: &[u64], b: &[u64]) -> Result<Self, ReplayError> {
        for (name, coeffs) in [("a", a), ("b", b)] {
            if coeffs.len() != profile.degree() {
                return Err(ReplayError::InvalidLength {
                    expected: profile.degree(),
                    supplied: coeffs.len(),
                });
            }
            if let Some(index) = coeffs.iter().position(|&c| c >= profile.modulus()) {
                return Err(ReplayError::NonCanonicalResidue {
                    polynomial: name,
                    index,
                });
            }
        }
        Ok(Self {
            profile,
            a: a.to_vec(),
            b: b.to_vec(),
        })
    }

    /// Adapter for actual core polynomials. It checks both modulus fields.
    /// The caller still needs trustworthy key/epoch and encryption metadata.
    pub fn from_polynomials(
        profile: TallyProfile,
        a: &Poly,
        b: &Poly,
    ) -> Result<Self, ReplayError> {
        if a.q() != profile.modulus() || b.q() != profile.modulus() {
            return Err(ReplayError::ModulusMismatch);
        }
        Self::new(profile, a.as_slice(), b.as_slice())
    }

    /// Strict wire decoder: exactly 16*N bytes, no trailing data.
    pub fn from_bytes(profile: TallyProfile, bytes: &[u8]) -> Result<Self, ReplayError> {
        let expected = profile.ciphertext_byte_len();
        if bytes.len() != expected {
            return Err(ReplayError::InvalidLength {
                expected,
                supplied: bytes.len(),
            });
        }
        let coeffs: Vec<u64> = bytes
            .chunks_exact(8)
            .map(|chunk| u64::from_le_bytes(chunk.try_into().expect("eight-byte chunk")))
            .collect();
        let (a, b) = coeffs.split_at(profile.degree());
        Self::new(profile, a, b)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.profile.ciphertext_byte_len());
        for c in self.a.iter().chain(&self.b) {
            bytes.extend_from_slice(&c.to_le_bytes());
        }
        bytes
    }

    fn update_hash(&self, h: &mut Sha256) {
        for c in self.a.iter().chain(&self.b) {
            h.update(c.to_le_bytes());
        }
    }

    fn body_digest(&self) -> Digest {
        let mut h = Sha256::new();
        h.update(BODY_DOMAIN);
        h.update(self.profile.digest());
        self.update_hash(&mut h);
        h.finalize().into()
    }
}

/// The job namespace is explicitly offline, so a digest cannot be mistaken
/// for a deployed Preview commitment. The job/key identifiers are opaque
/// 32-byte values from the operator, and the epoch is bound, not authenticated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobContext {
    profile: TallyProfile,
    job_id: Digest,
    key_id: Digest,
    key_epoch: u64,
}

impl JobContext {
    pub fn new(profile: TallyProfile, job_id: Digest, key_id: Digest, key_epoch: u64) -> Self {
        Self {
            profile,
            job_id,
            key_id,
            key_epoch,
        }
    }

    pub fn digest(&self) -> Digest {
        let mut h = Sha256::new();
        h.update(CONTEXT_DOMAIN);
        h.update(self.profile.digest());
        h.update(self.job_id);
        h.update(self.key_id);
        h.update(self.key_epoch.to_le_bytes());
        h.finalize().into()
    }

    pub fn commit_input(
        &self,
        index: u32,
        ciphertext: &CanonicalCiphertext,
    ) -> Result<Digest, ReplayError> {
        if index as u64 >= MAX_INPUTS as u64 {
            return Err(ReplayError::IndexOutOfRange { index });
        }
        if ciphertext.profile != self.profile {
            return Err(ReplayError::ProfileMismatch);
        }
        let mut h = Sha256::new();
        h.update(INPUT_DOMAIN);
        h.update(self.digest());
        h.update(index.to_le_bytes());
        ciphertext.update_hash(&mut h);
        Ok(h.finalize().into())
    }
}

/// An immutable ordered set of input commitments. Construct it from the
/// *independently obtained* frozen commitments, not from the untrusted worker's
/// submitted ciphertexts. This type does not establish manifest authenticity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrozenTally {
    context: JobContext,
    commitments: Vec<Digest>,
    manifest_digest: Digest,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplayReceipt {
    pub manifest_digest: Digest,
    pub output_digest: Digest,
    pub input_count: usize,
    pub label: &'static str,
}

impl FrozenTally {
    pub fn new(context: JobContext, commitments: Vec<Digest>) -> Result<Self, ReplayError> {
        if commitments.is_empty() || commitments.len() > MAX_INPUTS {
            return Err(ReplayError::InvalidInputCount {
                supplied: commitments.len(),
            });
        }
        let mut h = Sha256::new();
        h.update(MANIFEST_DOMAIN);
        h.update(context.digest());
        h.update((commitments.len() as u32).to_le_bytes());
        for commitment in &commitments {
            h.update(commitment);
        }
        Ok(Self {
            context,
            commitments,
            manifest_digest: h.finalize().into(),
        })
    }

    pub fn manifest_digest(&self) -> Digest {
        self.manifest_digest
    }

    pub fn profile(&self) -> TallyProfile {
        self.context.profile
    }

    pub fn input_count(&self) -> usize {
        self.commitments.len()
    }

    /// Portable manifest bytes; their authenticity must be checked by
    /// comparing the computed manifest digest with an independently
    /// obtained expected digest before accepting the job.
    pub fn to_manifest_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(MANIFEST_HEADER_LEN + 32 * self.input_count());
        bytes.extend_from_slice(MANIFEST_MAGIC);
        bytes.extend_from_slice(&self.context.profile.version.to_le_bytes());
        bytes.extend_from_slice(&self.context.profile.degree.to_le_bytes());
        bytes.extend_from_slice(&self.context.job_id);
        bytes.extend_from_slice(&self.context.key_id);
        bytes.extend_from_slice(&self.context.key_epoch.to_le_bytes());
        bytes.extend_from_slice(&(self.input_count() as u32).to_le_bytes());
        for commitment in &self.commitments {
            bytes.extend_from_slice(commitment);
        }
        bytes
    }

    /// Bounded, strict manifest decoder. No extra bytes, arbitrary modulus,
    /// unknown profile, zero inputs, or oversized counts are accepted.
    pub fn from_manifest_bytes(bytes: &[u8]) -> Result<Self, ReplayError> {
        if bytes.len() < MANIFEST_HEADER_LEN {
            return Err(ReplayError::InvalidLength {
                expected: MANIFEST_HEADER_LEN,
                supplied: bytes.len(),
            });
        }
        if !bytes.starts_with(MANIFEST_MAGIC) {
            return Err(ReplayError::InvalidManifestMagic);
        }
        // Header length was checked above; every fixed offset is in bounds.
        let header = &bytes[MANIFEST_MAGIC.len()..MANIFEST_HEADER_LEN];
        let version = u32::from_le_bytes(header[0..4].try_into().unwrap());
        let degree = u32::from_le_bytes(header[4..8].try_into().unwrap());
        let profile = TallyProfile::new(version, degree)?;
        let job_id = header[8..40].try_into().unwrap();
        let key_id = header[40..72].try_into().unwrap();
        let key_epoch = u64::from_le_bytes(header[72..80].try_into().unwrap());
        let count = u32::from_le_bytes(header[80..84].try_into().unwrap()) as usize;
        if count == 0 || count > MAX_INPUTS {
            return Err(ReplayError::InvalidInputCount { supplied: count });
        }
        let expected = MANIFEST_HEADER_LEN + 32 * count;
        if bytes.len() != expected {
            return Err(ReplayError::InvalidLength {
                expected,
                supplied: bytes.len(),
            });
        }
        let commitments = bytes[MANIFEST_HEADER_LEN..]
            .chunks_exact(32)
            .map(|chunk| chunk.try_into().unwrap())
            .collect();
        Self::new(
            JobContext::new(profile, job_id, key_id, key_epoch),
            commitments,
        )
    }

    /// Validate the entire ordered input set before doing any arithmetic.
    /// Reject identical ciphertext bodies within one tally: independently
    /// randomized equal plaintexts are allowed, replayed ciphertexts are not.
    pub fn replay(
        &self,
        inputs: &[CanonicalCiphertext],
    ) -> Result<CanonicalCiphertext, ReplayError> {
        if inputs.len() != self.commitments.len() {
            return Err(ReplayError::InputCountMismatch {
                expected: self.commitments.len(),
                supplied: inputs.len(),
            });
        }
        let mut seen = std::collections::HashSet::with_capacity(inputs.len());
        for (index, ct) in inputs.iter().enumerate() {
            if self.context.commit_input(index as u32, ct)? != self.commitments[index] {
                return Err(ReplayError::InputCommitmentMismatch { index });
            }
            if !seen.insert(ct.body_digest()) {
                return Err(ReplayError::DuplicateCiphertext { index });
            }
        }

        // Independent CPU replay: no NTT, key, decryption or GPU needed.
        // All coefficients < q and both registered q < 2^30, so the
        // intermediate sum fits u64 even with checked arithmetic enabled.
        let profile = self.context.profile;
        let q = profile.modulus();
        let mut a = vec![0; profile.degree()];
        let mut b = vec![0; profile.degree()];
        for ct in inputs {
            for (acc, &c) in a.iter_mut().zip(&ct.a) {
                *acc = (*acc + c) % q;
            }
            for (acc, &c) in b.iter_mut().zip(&ct.b) {
                *acc = (*acc + c) % q;
            }
        }
        Ok(CanonicalCiphertext { profile, a, b })
    }

    /// An output commitment is bound to the frozen manifest and to the
    /// output domain. Computing one by itself is NOT a verification.
    pub fn commit_output(&self, output: &CanonicalCiphertext) -> Result<Digest, ReplayError> {
        if output.profile != self.context.profile {
            return Err(ReplayError::ProfileMismatch);
        }
        let mut h = Sha256::new();
        h.update(OUTPUT_DOMAIN);
        h.update(self.manifest_digest);
        output.update_hash(&mut h);
        Ok(h.finalize().into())
    }

    /// Verify both the exact ciphertext sum and the proposed output digest.
    /// A receipt is an offline replay result, not an attestation of secrecy,
    /// plaintext validity, finality or a proof accepted by a contract.
    pub fn verify_settlement(
        &self,
        inputs: &[CanonicalCiphertext],
        output: &CanonicalCiphertext,
        output_digest: Digest,
    ) -> Result<ReplayReceipt, ReplayError> {
        let expected = self.replay(inputs)?;
        if output.profile != self.context.profile {
            return Err(ReplayError::ProfileMismatch);
        }
        if output != &expected {
            return Err(ReplayError::OutputMismatch);
        }
        if self.commit_output(output)? != output_digest {
            return Err(ReplayError::OutputCommitmentMismatch);
        }
        Ok(ReplayReceipt {
            manifest_digest: self.manifest_digest,
            output_digest,
            input_count: inputs.len(),
            label: REPLAY_LABEL,
        })
    }
}

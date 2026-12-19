use umbra_core::{
    ct_add, keygen, CpuNtt, LatticeParams, ParamSet, Poly, RlweCiphertext, RlweParams, Rng,
};
use umbra_midnight::{
    decrypt_tally, encrypt_tally,
    replay::{
        CanonicalCiphertext, Digest, FrozenTally, JobContext, ReplayError, TallyProfile,
        MAX_INPUTS, REPLAY_LABEL,
    },
};

fn hex(digest: Digest) -> String {
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn profile(version: u32, n: u32) -> TallyProfile {
    TallyProfile::new(version, n).unwrap()
}

fn ciphertext(profile: TallyProfile, a0: u64, b0: u64) -> CanonicalCiphertext {
    let mut a = vec![0; profile.degree()];
    let mut b = a.clone();
    a[0] = a0;
    b[0] = b0;
    CanonicalCiphertext::new(profile, &a, &b).unwrap()
}

fn context(profile: TallyProfile) -> JobContext {
    JobContext::new(profile, [0x11; 32], [0x22; 32], 7)
}

fn freeze(context: JobContext, inputs: &[CanonicalCiphertext]) -> FrozenTally {
    let commitments = inputs
        .iter()
        .enumerate()
        .map(|(i, ct)| context.commit_input(i as u32, ct).unwrap())
        .collect();
    FrozenTally::new(context, commitments).unwrap()
}

#[test]
fn canonical_sha256_interop_vector() {
    // Reference vectors generated independently with Python hashlib and struct.
    let p = profile(1, 1024);
    let c = context(p);
    let inputs = [ciphertext(p, p.modulus() - 1, 17), ciphertext(p, 2, 23)];
    assert_eq!(
        hex(p.digest()),
        "a8e1db563da1fbfe12d9fcf4133af30718c0f27d9772a98df5e310176422db46"
    );
    assert_eq!(
        hex(c.digest()),
        "0c44c6d41db7695fe3186996671269471b3bb056c866ff6fd20fb60e0dfac239"
    );
    assert_eq!(
        hex(c.commit_input(0, &inputs[0]).unwrap()),
        "9fd341dd012f2b5e535164bbf62eed021bd14056cfeb66b104995a22d167ff74"
    );
    assert_eq!(
        hex(c.commit_input(1, &inputs[1]).unwrap()),
        "677e32170db6d2f1606aa7ae122a0194e5dec68257f7fd6bc3d5b5db86c98521"
    );
    let job = freeze(c, &inputs);
    assert_eq!(
        hex(job.manifest_digest()),
        "8980d8e7169546d33f45f8e16444e7707a8a5ca109bc67cad69c01252a00b230"
    );
    let output = job.replay(&inputs).unwrap();
    assert_eq!(output, ciphertext(p, 1, 40));
    let digest = job.commit_output(&output).unwrap();
    assert_eq!(
        hex(digest),
        "1d400ca8c52d16507ed70c93d55ef1b7b1e95ef222bc677f5910b1ecf26c44db"
    );
    let receipt = job.verify_settlement(&inputs, &output, digest).unwrap();
    assert_eq!(receipt.input_count, 2);
    assert_eq!(receipt.label, REPLAY_LABEL);
    assert_eq!(receipt.output_digest, digest);
}

#[test]
fn all_supported_profiles_roundtrip_and_wrap() {
    for version in [1, 2] {
        for n in [1024, 2048, 4096] {
            let p = profile(version, n);
            let inputs = [
                ciphertext(p, p.modulus() - 1, p.modulus() - 2),
                ciphertext(p, 2, 3),
            ];
            let job = freeze(context(p), &inputs);
            for ct in &inputs {
                assert_eq!(
                    CanonicalCiphertext::from_bytes(p, &ct.to_bytes()).unwrap(),
                    *ct
                );
            }
            let out = job.replay(&inputs).unwrap();
            assert_eq!(out, ciphertext(p, 1, 1));
            assert!(job
                .verify_settlement(&inputs, &out, job.commit_output(&out).unwrap())
                .is_ok());
        }
    }
}

#[test]
fn profile_registry_rejects_unimplemented_parameters() {
    for (version, degree) in [(0, 1024), (3, 4096), (1, 512), (2, 8192), (1, 0)] {
        assert_eq!(
            TallyProfile::new(version, degree),
            Err(ReplayError::UnsupportedProfile { version, degree })
        );
    }
    let mut digests = std::collections::HashSet::new();
    for version in [1, 2] {
        for n in [1024, 2048, 4096] {
            assert!(digests.insert(profile(version, n).digest()));
        }
    }
}

#[test]
fn strict_decoder_rejects_bad_lengths_and_residues() {
    let p = profile(1, 1024);
    let ct = ciphertext(p, 1, 2);
    let mut bytes = ct.to_bytes();
    assert!(matches!(
        CanonicalCiphertext::from_bytes(p, &bytes[..bytes.len() - 1]),
        Err(ReplayError::InvalidLength { .. })
    ));
    bytes.push(0);
    assert!(matches!(
        CanonicalCiphertext::from_bytes(p, &bytes),
        Err(ReplayError::InvalidLength { .. })
    ));
    bytes.pop();
    bytes[0..8].copy_from_slice(&p.modulus().to_le_bytes());
    assert_eq!(
        CanonicalCiphertext::from_bytes(p, &bytes),
        Err(ReplayError::NonCanonicalResidue {
            polynomial: "a",
            index: 0
        })
    );
    let mut bytes = ct.to_bytes();
    let b_offset = p.degree() * 8;
    bytes[b_offset..b_offset + 8].copy_from_slice(&u64::MAX.to_le_bytes());
    assert_eq!(
        CanonicalCiphertext::from_bytes(p, &bytes),
        Err(ReplayError::NonCanonicalResidue {
            polynomial: "b",
            index: 0
        })
    );
    assert!(matches!(
        CanonicalCiphertext::new(p, &[0], &[0]),
        Err(ReplayError::InvalidLength { .. })
    ));
}

#[test]
fn polynomial_adapter_refuses_wrong_moduli_even_if_residues_fit() {
    let p = profile(1, 1024);
    let good = Poly::zero(1024, p.modulus());
    let wrong = Poly::zero(1024, profile(2, 1024).modulus());
    for (a, b) in [(&wrong, &good), (&good, &wrong)] {
        assert_eq!(
            CanonicalCiphertext::from_polynomials(p, a, b),
            Err(ReplayError::ModulusMismatch)
        );
    }
}

#[test]
fn context_binds_job_key_epoch_profile_and_index() {
    let p = profile(1, 1024);
    let c = context(p);
    let ct = ciphertext(p, 1, 2);
    let expected = c.commit_input(0, &ct).unwrap();
    for other in [
        JobContext::new(p, [0x33; 32], [0x22; 32], 7),
        JobContext::new(p, [0x11; 32], [0x33; 32], 7),
        JobContext::new(p, [0x11; 32], [0x22; 32], 8),
    ] {
        assert_ne!(other.digest(), c.digest());
        assert_ne!(other.commit_input(0, &ct).unwrap(), expected);
    }
    assert_ne!(c.commit_input(1, &ct).unwrap(), expected);
    assert_eq!(
        c.commit_input(255, &ct),
        Err(ReplayError::IndexOutOfRange { index: 255 })
    );
    assert_eq!(
        context(profile(1, 2048)).commit_input(0, &ct),
        Err(ReplayError::ProfileMismatch)
    );
    assert_eq!(
        context(profile(2, 1024)).commit_input(0, &ct),
        Err(ReplayError::ProfileMismatch)
    );
}

#[test]
fn replay_fails_closed_on_inputs() {
    let p = profile(1, 1024);
    let inputs = [ciphertext(p, 1, 2), ciphertext(p, 3, 4)];
    let job = freeze(context(p), &inputs);
    assert_eq!(
        job.replay(&inputs[..1]),
        Err(ReplayError::InputCountMismatch {
            expected: 2,
            supplied: 1
        })
    );
    assert_eq!(
        job.replay(&[inputs[1].clone(), inputs[0].clone()]),
        Err(ReplayError::InputCommitmentMismatch { index: 0 })
    );
    assert_eq!(
        job.replay(&[inputs[0].clone(), ciphertext(p, 3, 5)]),
        Err(ReplayError::InputCommitmentMismatch { index: 1 })
    );
    assert_eq!(
        job.replay(&[inputs[0].clone(), ciphertext(profile(2, 1024), 3, 4)]),
        Err(ReplayError::ProfileMismatch)
    );
    let dup = [inputs[0].clone(), inputs[0].clone()];
    assert_eq!(
        freeze(context(p), &dup).replay(&dup),
        Err(ReplayError::DuplicateCiphertext { index: 1 })
    );
}

#[test]
fn rejects_invalid_manifest_counts_and_accepts_boundary() {
    let p = profile(1, 1024);
    for count in [0, MAX_INPUTS + 1] {
        assert_eq!(
            FrozenTally::new(context(p), vec![[0; 32]; count]),
            Err(ReplayError::InvalidInputCount { supplied: count })
        );
    }
    let inputs: Vec<_> = (0..MAX_INPUTS)
        .map(|i| ciphertext(p, i as u64, 1))
        .collect();
    let job = freeze(context(p), &inputs);
    assert_eq!(job.replay(&inputs).unwrap(), ciphertext(p, 32385, 255));
}

#[test]
fn forged_output_even_with_matching_hash_is_rejected() {
    let p = profile(1, 1024);
    let inputs = [ciphertext(p, 1, 2), ciphertext(p, 3, 4)];
    let job = freeze(context(p), &inputs);
    let output = job.replay(&inputs).unwrap();
    let false_output = ciphertext(p, 4, 7);
    assert_eq!(
        job.verify_settlement(
            &inputs,
            &false_output,
            job.commit_output(&false_output).unwrap()
        ),
        Err(ReplayError::OutputMismatch)
    );
    assert_eq!(
        job.verify_settlement(&inputs, &output, [0; 32]),
        Err(ReplayError::OutputCommitmentMismatch)
    );
    let reversed = [inputs[1].clone(), inputs[0].clone()];
    let other = freeze(context(p), &reversed);
    assert_ne!(job.manifest_digest(), other.manifest_digest());
    assert_eq!(
        job.verify_settlement(&inputs, &output, other.commit_output(&output).unwrap()),
        Err(ReplayError::OutputCommitmentMismatch)
    );
    assert_eq!(
        job.verify_settlement(&inputs, &ciphertext(profile(2, 1024), 4, 6), [0; 32]),
        Err(ReplayError::ProfileMismatch)
    );
}

#[test]
fn core_encrypted_tally_crosscheck_all_six_profiles() {
    // Fixed seeds and public demo values only; not secret or production data.
    for version in [1, 2] {
        for n in [1024, 2048, 4096] {
            let p = profile(version, n);
            let params = RlweParams::with_set(
                n as usize,
                if version == 1 {
                    ParamSet::v1()
                } else {
                    ParamSet::v2()
                },
            );
            // Fail if the core registry drifts from the fixed wire profile.
            assert_eq!(params.n(), p.degree());
            assert_eq!(params.q(), p.modulus());
            assert_eq!(params.primitive_root(), 3);
            assert_eq!(params.sigma().to_bits(), 3.2f64.to_bits());
            assert_eq!(umbra_midnight::tally_scale(&params), p.modulus() / 4096);
            let mut rng = Rng::from_seed(0x554d_4252_4100_0006);
            let sk = keygen(&params, &mut rng);
            let cts: Vec<RlweCiphertext> = [76, 92, 41, 130, 58]
                .iter()
                .map(|&v| encrypt_tally(&params, &CpuNtt, &sk, v, &mut rng))
                .collect();
            let inputs: Vec<_> = cts
                .iter()
                .map(|ct| CanonicalCiphertext::from_polynomials(p, &ct.a, &ct.b).unwrap())
                .collect();
            let job = freeze(context(p), &inputs);
            let result = job.replay(&inputs).unwrap();
            let core = cts[1..]
                .iter()
                .fold(cts[0].clone(), |acc, ct| ct_add(&acc, ct));
            let core_canonical =
                CanonicalCiphertext::from_polynomials(p, &core.a, &core.b).unwrap();
            assert_eq!(result, core_canonical);
            assert_eq!(decrypt_tally(&params, &CpuNtt, &sk, &core), 397);
            assert!(job
                .verify_settlement(
                    &inputs,
                    &core_canonical,
                    job.commit_output(&core_canonical).unwrap()
                )
                .is_ok());
        }
    }
}

#[test]
fn portable_manifest_is_strict_and_digest_stable() {
    let p = profile(1, 1024);
    let inputs = [ciphertext(p, 1, 2), ciphertext(p, 3, 4)];
    let job = freeze(context(p), &inputs);
    let bytes = job.to_manifest_bytes();
    let reconstructed = FrozenTally::from_manifest_bytes(&bytes).unwrap();
    assert_eq!(job, reconstructed);
    assert_eq!(job.manifest_digest(), reconstructed.manifest_digest());
    assert_eq!(reconstructed.replay(&inputs), job.replay(&inputs));
    for length in 0..bytes.len() {
        assert!(FrozenTally::from_manifest_bytes(&bytes[..length]).is_err());
    }
    let mut buf = bytes.clone();
    buf.push(0);
    assert!(FrozenTally::from_manifest_bytes(&buf).is_err());
    let mut buf = bytes.clone();
    buf[0] ^= 1;
    assert_eq!(
        FrozenTally::from_manifest_bytes(&buf),
        Err(ReplayError::InvalidManifestMagic)
    );
    let count_offset = b"UMBRA-TALLY-REPLAY-V2\0".len() + 80;
    for count in [0u32, 256, u32::MAX] {
        let mut buf = bytes.clone();
        buf[count_offset..count_offset + 4].copy_from_slice(&count.to_le_bytes());
        assert_eq!(
            FrozenTally::from_manifest_bytes(&buf),
            Err(ReplayError::InvalidInputCount {
                supplied: count as usize
            })
        );
    }
    let mut altered = bytes.clone();
    // A context change may still be syntactically valid, but the independent
    // expected manifest digest must fail; it is not a trusted manifest.
    altered[b"UMBRA-TALLY-REPLAY-V2\0".len() + 8] ^= 1;
    assert_ne!(
        FrozenTally::from_manifest_bytes(&altered)
            .unwrap()
            .manifest_digest(),
        job.manifest_digest()
    );
}

#[test]
fn anchored_stream_matches_batch_and_progress() {
    let p = profile(2, 2048);
    let inputs = [
        ciphertext(p, p.modulus() - 1, 7),
        ciphertext(p, 2, 9),
        ciphertext(p, 3, 11),
    ];
    let job = freeze(context(p), &inputs);
    assert!(matches!(
        job.begin_anchored_replay([0; 32]),
        Err(ReplayError::ManifestDigestMismatch)
    ));
    let expected = job.replay(&inputs).unwrap();
    let digest = job.commit_output(&expected).unwrap();
    let mut session = job.begin_anchored_replay(job.manifest_digest()).unwrap();
    assert_eq!(session.push_bytes(&inputs[0].to_bytes()).unwrap(), 1);
    assert_eq!(session.push(&inputs[1]).unwrap(), 2);
    assert_eq!(session.push_bytes(&inputs[2].to_bytes()).unwrap(), 3);
    assert_eq!(
        session.verify(&expected, digest),
        job.verify_settlement(&inputs, &expected, digest)
    );
}

#[test]
fn stream_cannot_finish_incomplete_or_resume_after_bad_input() {
    let p = profile(1, 1024);
    let inputs = [ciphertext(p, 10, 11), ciphertext(p, 12, 13)];
    let job = freeze(context(p), &inputs);
    let output = job.replay(&inputs).unwrap();
    let digest = job.commit_output(&output).unwrap();
    let mut session = job.begin_anchored_replay(job.manifest_digest()).unwrap();
    session.push(&inputs[0]).unwrap();
    assert_eq!(
        session.verify(&output, digest),
        Err(ReplayError::InputCountMismatch {
            expected: 2,
            supplied: 1
        })
    );

    // A valid retry must not resurrect a failed session.
    for wrong in [ciphertext(p, 12, 14), ciphertext(profile(2, 1024), 12, 13)] {
        let mut session = job.begin_anchored_replay(job.manifest_digest()).unwrap();
        session.push(&inputs[0]).unwrap();
        assert!(session.push(&wrong).is_err());
        assert_eq!(
            session.push(&inputs[1]),
            Err(ReplayError::ReplaySessionFailed)
        );
        assert_eq!(
            session.verify(&output, digest),
            Err(ReplayError::ReplaySessionFailed)
        );
    }
}

#[test]
fn malformed_wire_input_and_excess_input_poison_stream() {
    let p = profile(1, 1024);
    let input = ciphertext(p, 4, 5);
    let job = freeze(context(p), std::slice::from_ref(&input));
    let digest = job.commit_output(&input).unwrap();
    let mut session = job.begin_anchored_replay(job.manifest_digest()).unwrap();
    let mut bytes = input.to_bytes();
    bytes.pop();
    assert!(matches!(
        session.push_bytes(&bytes),
        Err(ReplayError::InvalidLength { .. })
    ));
    assert_eq!(session.push(&input), Err(ReplayError::ReplaySessionFailed));
    assert_eq!(
        session.verify(&input, digest),
        Err(ReplayError::ReplaySessionFailed)
    );

    let mut session = job.begin_anchored_replay(job.manifest_digest()).unwrap();
    session.push(&input).unwrap();
    assert_eq!(
        session.push(&input),
        Err(ReplayError::InputCountMismatch {
            expected: 1,
            supplied: 2
        })
    );
    assert_eq!(
        session.verify(&input, digest),
        Err(ReplayError::ReplaySessionFailed)
    );

    let mut session = job.begin_anchored_replay(job.manifest_digest()).unwrap();
    session.push(&input).unwrap();
    assert_eq!(
        session.push_bytes(&[]),
        Err(ReplayError::InputCountMismatch {
            expected: 1,
            supplied: 2
        })
    );
    assert_eq!(
        session.verify(&input, digest),
        Err(ReplayError::ReplaySessionFailed)
    );

    let mut session = job.begin_anchored_replay(job.manifest_digest()).unwrap();
    let mut bytes = input.to_bytes();
    let last = bytes.len() - 8;
    bytes[last..].copy_from_slice(&p.modulus().to_le_bytes());
    assert_eq!(
        session.push_bytes(&bytes),
        Err(ReplayError::NonCanonicalResidue {
            polynomial: "b",
            index: p.degree() - 1
        })
    );
    assert_eq!(
        session.verify(&input, digest),
        Err(ReplayError::ReplaySessionFailed)
    );
}

#[test]
fn streaming_rejects_duplicate_and_forged_output() {
    let p = profile(1, 1024);
    let inputs = [ciphertext(p, 1, 2), ciphertext(p, 3, 4)];
    let job = freeze(context(p), &inputs);
    let wrong = ciphertext(p, 4, 7);
    let mut session = job.begin_anchored_replay(job.manifest_digest()).unwrap();
    for input in &inputs {
        session.push(input).unwrap();
    }
    assert_eq!(
        session.verify(&wrong, job.commit_output(&wrong).unwrap()),
        Err(ReplayError::OutputMismatch)
    );
    let dup = [inputs[0].clone(), inputs[0].clone()];
    let job = freeze(context(p), &dup);
    let mut session = job.begin_anchored_replay(job.manifest_digest()).unwrap();
    session.push(&dup[0]).unwrap();
    assert_eq!(
        session.push(&dup[1]),
        Err(ReplayError::DuplicateCiphertext { index: 1 })
    );
    assert_eq!(
        session.verify(&wrong, [0; 32]),
        Err(ReplayError::ReplaySessionFailed)
    );
}

#[test]
fn maximum_stream_all_coefficients_near_modulus() {
    // The largest supported job exercises the delayed-modulo accumulator's
    // upper bound, not just a single populated coefficient.
    for version in [1, 2] {
        let p = profile(version, 4096);
        let q = p.modulus();
        let ctx = context(p);
        let make_input = |i: usize| {
            let a = vec![q - 1; p.degree()];
            let mut b = a.clone();
            b[0] = q - 1 - i as u64;
            CanonicalCiphertext::new(p, &a, &b).unwrap()
        };
        let commitments = (0..MAX_INPUTS)
            .map(|i| ctx.commit_input(i as u32, &make_input(i)).unwrap())
            .collect();
        let job = FrozenTally::new(ctx, commitments).unwrap();
        let mut session = job.begin_anchored_replay(job.manifest_digest()).unwrap();
        for i in 0..MAX_INPUTS {
            assert_eq!(session.push(&make_input(i)).unwrap(), i + 1);
        }
        let a = vec![q - MAX_INPUTS as u64; p.degree()];
        let mut b = a.clone();
        b[0] = q - (MAX_INPUTS as u64 * (MAX_INPUTS as u64 + 1) / 2);
        let expected = CanonicalCiphertext::new(p, &a, &b).unwrap();
        let receipt = session
            .verify(&expected, job.commit_output(&expected).unwrap())
            .unwrap();
        assert_eq!(receipt.input_count, MAX_INPUTS);
    }
}

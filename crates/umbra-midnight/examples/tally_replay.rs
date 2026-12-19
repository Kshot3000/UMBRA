//! Local synthetic demonstration. No networking, secrets, or transactions.
use umbra_core::{ct_add, keygen, CpuNtt, RlweParams, Rng};
use umbra_midnight::{
    decrypt_tally, encrypt_tally,
    replay::{CanonicalCiphertext, Digest, FrozenTally, JobContext, TallyProfile},
};

fn hex(d: Digest) -> String {
    d.iter().map(|b| format!("{b:02x}")).collect()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let p = TallyProfile::new(1, 1024)?;
    let params = RlweParams::new(1024);
    let mut rng = Rng::from_seed(0x554d_4252_4100_0006);
    let sk = keygen(&params, &mut rng);
    let cts: Vec<_> = [76, 92, 41, 130, 58]
        .iter()
        .map(|&v| encrypt_tally(&params, &CpuNtt, &sk, v, &mut rng))
        .collect();
    let inputs: Vec<_> = cts
        .iter()
        .map(|ct| CanonicalCiphertext::from_polynomials(p, &ct.a, &ct.b))
        .collect::<Result<_, _>>()?;

    // Fixture-only context. In an actual application obtain a frozen
    // manifest and the key/epoch identity independently of the worker.
    let ctx = JobContext::new(p, [0x11; 32], [0x22; 32], 7);
    let commitments = inputs
        .iter()
        .enumerate()
        .map(|(index, ct)| ctx.commit_input(index as u32, ct))
        .collect::<Result<Vec<_>, _>>()?;
    let job = FrozenTally::new(ctx, commitments)?;

    // The existing core path produces the worker output. The verifier
    // does not use the secret or trust the claimed output.
    let output = cts[1..]
        .iter()
        .fold(cts[0].clone(), |acc, ct| ct_add(&acc, ct));
    let canonical = CanonicalCiphertext::from_polynomials(p, &output.a, &output.b)?;
    let receipt = job.verify_settlement(&inputs, &canonical, job.commit_output(&canonical)?)?;
    let total = decrypt_tally(&params, &CpuNtt, &sk, &output);
    assert_eq!(total, 397, "public fixture's expected total");

    // Optional fixture export creates a fresh directory, never overwrites an
    // existing job or writes private keys, plaintexts, or wallet material.
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() > 1 {
        return Err("usage: tally_replay [new-bundle-directory]".into());
    }
    if let Some(path) = args.first() {
        let dir = std::path::Path::new(path);
        std::fs::create_dir(dir)?;
        std::fs::write(dir.join("manifest.bin"), job.to_manifest_bytes())?;
        for (i, input) in inputs.iter().enumerate() {
            std::fs::write(dir.join(format!("input-{i:03}.bin")), input.to_bytes())?;
        }
        std::fs::write(dir.join("output.bin"), canonical.to_bytes())?;
        println!("Public synthetic fixture exported to {}", dir.display());
    }
    println!("UMBRA LOCAL | teaching parameters | CPU reference");
    println!("profile: {}", hex(p.digest()));
    println!("manifest: {}", hex(receipt.manifest_digest));
    println!("output: {}", hex(receipt.output_digest));
    println!(
        "{} inputs; public synthetic total {total}",
        receipt.input_count
    );
    println!(
        "{}; no chain settlement, authorization, or FHE proof",
        receipt.label
    );
    Ok(())
}

//! Read-only verifier for an offline replay bundle. No network, secret key,
//! wallet, or proof server. The expected manifest digest MUST come from an
//! independent trusted source, not the same untrusted bundle producer.
use std::{
    fs::{self, File},
    io::Read,
    path::Path,
};
use umbra_midnight::replay::{CanonicalCiphertext, Digest, FrozenTally, MAX_MANIFEST_BYTES};

fn parse_digest(s: &str) -> Result<Digest, Box<dyn std::error::Error>> {
    if s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("digest must be exactly 64 hex digits".into());
    }
    let mut out = [0; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16)?;
    }
    Ok(out)
}

fn read_bounded(path: &Path, max: usize) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    // Replay bundles should contain ordinary files, not links, devices,
    // directories, or FIFOs. Check before open so a stable FIFO cannot hang
    // the verifier. This is not a filesystem sandbox against concurrent
    // malicious path replacement.
    let info = fs::symlink_metadata(path)?;
    if !info.is_file() {
        return Err(format!("{} is not a regular file", path.display()).into());
    }
    let file = File::open(path)?;
    let info = file.metadata()?;
    if !info.is_file() {
        return Err(format!("{} is not a regular file", path.display()).into());
    }
    if info.len() > max as u64 {
        return Err(format!("{} exceeds maximum length {}", path.display(), max).into());
    }
    let mut bytes = Vec::with_capacity(info.len() as usize);
    file.take((max + 1) as u64).read_to_end(&mut bytes)?;
    if bytes.len() > max {
        return Err(format!("{} exceeds maximum length {}", path.display(), max).into());
    }
    Ok(bytes)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() != 3 {
        return Err(
            "usage: tally_verify <bundle-dir> <trusted-manifest-sha256> <proposed-output-sha256>"
                .into(),
        );
    }
    let dir = Path::new(&args[0]);
    let expected = parse_digest(args[1].to_str().ok_or("manifest digest must be ASCII")?)?;
    let proposed = parse_digest(args[2].to_str().ok_or("output digest must be ASCII")?)?;
    let job = FrozenTally::from_manifest_bytes(&read_bounded(
        &dir.join("manifest.bin"),
        MAX_MANIFEST_BYTES,
    )?)?;
    let mut session = job
        .begin_anchored_replay(expected)
        .map_err(|e| e.to_string())?;
    let p = job.profile();
    for i in 0..job.input_count() {
        let data = read_bounded(
            &dir.join(format!("input-{i:03}.bin")),
            p.ciphertext_byte_len(),
        )?;
        session.push_bytes(&data)?;
    }
    let output = CanonicalCiphertext::from_bytes(
        p,
        &read_bounded(&dir.join("output.bin"), p.ciphertext_byte_len())?,
    )?;
    let receipt = session.verify(&output, proposed)?;
    println!(
        "PASS: {} committed inputs; exact ciphertext addition verified on CPU",
        receipt.input_count
    );
    println!(
        "{} | teaching parameters | no chain settlement or plaintext/decryption proof",
        receipt.label
    );
    Ok(())
}

//! Writes a file of public points for tests, in the format `umbra-helper`
//! reads. Whoever makes points can forge proofs over them: real ones come
//! from Midnight's ceremony.
//!
//!     test_points <k> <file>

use midnight_proofs::utils::SerdeFormat;
use rand::rngs::OsRng;
use umbra_veil::Srs;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let [_, k, path] = &args[..] else {
        return Err("usage: test_points <k> <file>".into());
    };
    let mut bytes = vec![];
    Srs::unsafe_setup(k.parse()?, OsRng).write_custom(&mut bytes, SerdeFormat::Processed)?;
    Ok(std::fs::write(path, bytes)?)
}

//! Lends this machine to provers. It needs nobody's trust: what it receives
//! is random numbers, and a wrong answer is caught.
//!
//!     umbra-helper <listen address> <srs file>
//!
//! The file holds Midnight's public points as `ParamsKZG` writes them
//! (processed format), cut to the size of the circuits to serve.

use std::{fs::File, io::BufReader, net::TcpListener, sync::Arc};

use midnight_proofs::{poly::commitment::Params, utils::SerdeFormat};
use umbra_veil::{engine::Engine, net, Srs};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let [_, addr, path] = &args[..] else {
        return Err("usage: umbra-helper <listen address> <srs file>".into());
    };
    let mut file = BufReader::new(File::open(path)?);
    let srs = Arc::new(Srs::read_custom(&mut file, SerdeFormat::Processed)?);
    #[cfg(feature = "cuda")]
    let (engine, name): (Arc<dyn Engine>, _) =
        (Arc::new(umbra_veil::cuda::Cuda::new(&srs)?), "CUDA");
    #[cfg(not(feature = "cuda"))]
    let (engine, name): (Arc<dyn Engine>, _) =
        (Arc::new(umbra_veil::engine::Cpu::new(srs.clone())), "CPU");

    let identity = net::Identity::generate()?;
    let print: String = identity
        .fingerprint()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let listener = TcpListener::bind(addr)?;
    println!(
        "listening on {} ({name}, k = {})",
        listener.local_addr()?,
        srs.max_k()
    );
    println!("fingerprint {print}");
    net::serve(
        listener,
        identity,
        net::srs_id(&srs),
        1 << srs.max_k(),
        engine,
    )?;
    Ok(())
}

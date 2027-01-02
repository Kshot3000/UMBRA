//! Lends this machine to provers. It needs nobody's trust: what it receives
//! is random numbers, and a wrong answer is caught. Native provers
//! connect over TCP and browsers over UDP, to the same port number. The
//! certificate lasts 13 days: restart the helper before that, and give out
//! the new fingerprint.
//!
//!     umbra-helper <listen address> <srs file>
//!
//! The file holds Midnight's public points as `ParamsKZG` writes them
//! (processed format), cut to the size of the circuits to serve.

use std::{
    fs::File,
    io::BufReader,
    net::{TcpListener, UdpSocket},
    sync::Arc,
};

use midnight_proofs::{poly::commitment::Params, utils::SerdeFormat};
use umbra_veil::{engine::Engine, net, web, Srs};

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
    // Browsers use the same port number over UDP.
    let socket = UdpSocket::bind(listener.local_addr()?)?;
    println!(
        "listening on {} ({name}, k = {})",
        listener.local_addr()?,
        srs.max_k()
    );
    println!("fingerprint {print}");
    let (id, max) = (net::srs_id(&srs), 1 << srs.max_k());
    std::thread::scope(|s| {
        let browsers = s.spawn(|| web::serve(socket, &identity, id, max, engine.clone()));
        net::serve(listener, &identity, id, max, engine.clone())?;
        browsers.join().expect("no panic")
    })?;
    Ok(())
}

//// The parameter set, as `crates/umbra-court/src/params.rs`.

pub const q: Int = 998244353

/// `q / 8`: a true bit. False is `-mu`.
pub const mu: Int = 124780544

/// Ring degree, and polynomials in a ciphertext.
pub const n: Int = 512

pub const polys: Int = 4

/// CMUX steps in a gate, and the number of the rotation it starts from.
pub const small_n: Int = 800

/// Rows of a bootstrapping-key element: `polys` times two digits.
pub const rows: Int = 8

pub const radix: Int = 32

pub const cols: Int = 16

/// Steps between two accumulators in the trace, and accumulators in a gate.
pub const stride: Int = 8

pub const segments: Int = 100

/// Chunks of a key switch: a column of a mask each.
pub const chunks: Int = 48

/// Pages of a step and of a segment.
pub const pages: Int = 20

pub const segment_pages: Int = 160

//// The one step this contract runs of a homomorphic computation, as
//// `crates/umbra-court/src/check.rs`.
////
//// Every function that opens something fails if the opening does not fit. A
//// function that returns `False` has found the worker's number to be right.

use aiken/builtin.{
  append_bytearray, bytearray_to_integer, index_bytearray, integer_to_bytearray,
  length_of_bytearray, slice_bytearray,
}
use umbra_court/merkle.{Opening, open}
use umbra_court/params.{
  chunks, cols, mu, n, pages, polys, q, radix, rows, segments, small_n, stride,
}

/// What a job is: five roots. The last is the worker's claim.
pub type Roots {
  circuit: ByteArray,
  inputs: ByteArray,
  bsk: ByteArray,
  ksk: ByteArray,
  claim: ByteArray,
}

/// Where the accumulator before a step comes from: the gate's starting
/// rotation, leaves in the trace, or leaves of a page the worker showed.
pub type Before {
  Start(Opening)
  Trace(List<Opening>)
  Page(List<Opening>)
}

pub type Proof {
  Half { rotation: Opening, before: Before }
  Product { halves: List<Opening>, key: Opening }
  HalfBack { product: Opening }
  Accumulator { back: Opening, before: Before }
}

pub type SumProof {
  gate: Opening,
  sources: List<Opening>,
  key: Option<Opening>,
}

/// A page of a segment. `page_roots` is every page root of the segment.
pub type Spot {
  gate: Int,
  segment: Int,
  page_roots: ByteArray,
  page: Int,
}

// ---------------------------------------------------------------- arithmetic

fn word(data: ByteArray, at: Int) -> Int {
  bytearray_to_integer(False, slice_bytearray(4 * at, 4, data))
}

fn half_word(data: ByteArray, at: Int) -> Int {
  index_bytearray(data, 2 * at) + 256 * index_bytearray(data, 2 * at + 1)
}

/// `psi^(2^k)` for the 1024th root of unity `psi`, and the same of its inverse.
const psi_powers: List<Int> =
  [
    258648936, 166035806, 476477967, 781712469, 922799308, 452798380, 929031873,
    372528824, 911660635, 998244352,
  ]

const psi_inverse_powers: List<Int> =
  [
    381598368, 685443576, 304459705, 135236158, 609441965, 87557064, 337190230,
    509520358, 86583718, 998244352,
  ]

/// `1 / 512`.
const scale: Int = 996294657

/// `psi^e`.
fn psi(e: Int) -> Int {
  power(psi_powers, e % 1024, 1)
}

/// `psi^-e`.
fn psi_inverse(e: Int) -> Int {
  power(psi_inverse_powers, e % 1024, 1)
}

fn power(squares: List<Int>, e: Int, acc: Int) -> Int {
  if e == 0 {
    acc
  } else {
    expect [square, ..rest] = squares
    let acc = if e % 2 == 1 {
      acc * square % q
    } else {
      acc
    }
    power(rest, e / 2, acc)
  }
}

/// `sum(word(data, t) * x^t)` over `t < left`.
fn horner(data: ByteArray, x: Int, left: Int, acc: Int) -> Int {
  if left == 0 {
    acc
  } else {
    let t = left - 1
    horner(data, x, t, ( acc * x + word(data, t) ) % q)
  }
}

/// The residue nearest zero.
fn centred(x: Int) -> Int {
  if x > 499122176 {
    x - q
  } else {
    x
  }
}

/// Balanced digit of `x`, of two digits of 10 bits: `unit` is `2^(10 * j)`.
fn ring_digit(x: Int, unit: Int) -> Int {
  ( ( centred(x) + 512 ) / 1024 + 524800 ) / unit % 1024 - 512
}

/// The three balanced digits of 5 bits of `x`, each times its word of the
/// key-switching key.
fn switch(x: Int, key: ByteArray, at: Int) -> Int {
  let shifted = ( centred(x) + 16384 ) / 32768 + 16912
  ( shifted % 32 - 16 ) * word(key, at) + ( shifted / 32 % 32 - 16 ) * word(
    key,
    at + 1,
  ) + ( shifted / 1024 % 32 - 16 ) * word(key, at + 2)
}

/// `round(x * 1024 / q) mod 1024`.
fn to_rotation(x: Int) -> Int {
  ( x * 1024 + 499122176 ) / q % 1024
}

// ------------------------------------------------------------------ openings

/// Rotation `m` of a gate, from the trace.
fn rotation(roots: Roots, gate: Int, opening: Opening, m: Int) -> Int {
  let data = open(opening, 128, gate * 2048 + m / 64, 19, roots.claim)
  half_word(data, m % 64) % 1024
}

/// Column `c` of polynomial `u` of the accumulator a gate starts from:
/// `mu * (1 + X + ...)` turned back by `start`. Only the body is not zero.
fn first_column(
  u: Int,
  c: Int,
  start: Int,
  left: Int,
  acc: ByteArray,
) -> ByteArray {
  if left == 0 {
    acc
  } else {
    let t = left - 1
    let number = if u != 3 {
      0
    } else if ( c + cols * t + start ) % 1024 < n {
      mu
    } else {
      q - mu
    }
    let bytes = integer_to_bytearray(False, 4, number)
    first_column(u, c, start, t, append_bytearray(bytes, acc))
  }
}

/// Columns `wanted` of polynomial `u` of the accumulator before the step that
/// `spot` is in.
fn columns(
  roots: Roots,
  spot: Spot,
  before: Before,
  u: Int,
  wanted: List<Int>,
) -> List<ByteArray> {
  let in_segment = spot.page / pages
  when before is {
    Page(openings) -> {
      expect in_segment > 0
      let root = page_root(spot, in_segment * pages - polys + u)
      open_columns(openings, wanted, 0, 4, root)
    }
    Trace(openings) -> {
      expect in_segment == 0 && spot.segment > 1
      let first = ( spot.gate * 128 + spot.segment - 1 ) * 64 + u * cols
      open_columns(openings, wanted, first, 21, roots.claim)
    }
    Start(opening) -> {
      expect in_segment == 0 && spot.segment == 1
      let start = rotation(roots, spot.gate, opening, small_n)
      first_columns(wanted, u, start)
    }
  }
}

fn first_columns(wanted: List<Int>, u: Int, start: Int) -> List<ByteArray> {
  when wanted is {
    [] -> []
    [c, ..rest] ->
      [first_column(u, c, start, radix, #""), ..first_columns(rest, u, start)]
  }
}

fn open_columns(
  openings: List<Opening>,
  wanted: List<Int>,
  first: Int,
  depth: Int,
  root: ByteArray,
) -> List<ByteArray> {
  when openings is {
    [] -> {
      expect wanted == []
      []
    }
    [o, ..openings] -> {
      expect [c, ..wanted] = wanted
      [
        open(o, 128, first + c, depth, root),
        ..open_columns(openings, wanted, first, depth, root)
      ]
    }
  }
}

fn page_root(spot: Spot, page: Int) -> ByteArray {
  slice_bytearray(32 * page, 32, spot.page_roots)
}

// --------------------------------------------------------------------- words

/// Numbers in one leaf of page `number` of a step, and its tree's depth.
pub fn leaf_words(number: Int) -> (Int, Int) {
  if number < rows + polys {
    (cols, 5)
  } else {
    (radix, 4)
  }
}

/// Whether word `at` of the page is wrong. `leaf` opens it.
pub fn word_is_wrong(
  roots: Roots,
  spot: Spot,
  at: Int,
  leaf: Opening,
  proof: Proof,
) -> Bool {
  expect at >= 0 && at < n
  let (size, depth) = leaf_words(spot.page % pages)
  let data = open(leaf, 4 * size, at / size, depth, page_root(spot, spot.page))
  word(data, at % size) != expected(roots, spot, at, proof)
}

/// The value that word `at` of the page should have.
fn expected(roots: Roots, spot: Spot, at: Int, proof: Proof) -> Int {
  let number = spot.page % pages
  let this_step = spot.page / pages * pages
  let step = ( spot.segment - 1 ) * stride + spot.page / pages
  when proof is {
    Half { rotation: turn, before } -> {
      expect number < rows
      let r = at / cols
      let c = at % cols
      let turn = rotation(roots, spot.gate, turn, step)
      let wanted = [c, ( c - turn ) % cols]
      expect [old, turned] = columns(roots, spot, before, number / 2, wanted)
      let unit = if number % 2 == 0 {
        1
      } else {
        1024
      }
      half(old, turned, c - turn, unit, psi(cols * ( 2 * r + 1 )), radix, 0)
    }
    Product { halves, key } -> {
      let v = number - rows
      expect v >= 0 && v < polys
      let r = at / cols
      let k = r + radix * ( at % cols )
      let key = open(key, 128, step * n + k, 19, roots.bsk)
      product(spot, halves, this_step, r, psi(2 * k + 1), key, v, 0)
    }
    HalfBack { product: opening } -> {
      let v = number - rows - polys
      expect v >= 0 && v < polys
      let c = at / radix
      let r = at % radix
      let root = page_root(spot, this_step + rows + v)
      let data = open(opening, 64, r, 5, root)
      let sum = horner(data, psi_inverse(2 * radix * c), cols, 0)
      sum * psi_inverse(( 2 * r + 1 ) * c) % q
    }
    Accumulator { back, before } -> {
      let v = number - rows - 2 * polys
      expect v >= 0
      let c = at / radix
      let t = at % radix
      let root = page_root(spot, this_step + rows + polys + v)
      let data = open(back, 128, c, 4, root)
      expect [old] = columns(roots, spot, before, v, [c])
      let sum = horner(data, psi_inverse(2 * cols * t), radix, 0)
      ( word(old, t) + sum * scale % q * psi_inverse(cols * t) ) % q
    }
  }
}

/// `sum(digit((X^turn - 1) * acc at c + 16t) * x^t)`. `from` is `c - turn`.
fn half(
  old: ByteArray,
  turned: ByteArray,
  from: Int,
  unit: Int,
  x: Int,
  left: Int,
  acc: Int,
) -> Int {
  if left == 0 {
    acc
  } else {
    let t = left - 1
    let source = ( from + cols * t ) % 1024
    let moved = if source < n {
      word(turned, source / cols)
    } else {
      -word(turned, ( source - n ) / cols)
    }
    let digit = ring_digit(( moved - word(old, t) ) % q, unit)
    half(old, turned, from, unit, x, t, ( acc * x + digit ) % q)
  }
}

/// `sum(half_row(x) * key[row][v])` over the rows.
fn product(
  spot: Spot,
  halves: List<Opening>,
  page: Int,
  r: Int,
  x: Int,
  key: ByteArray,
  at: Int,
  acc: Int,
) -> Int {
  when halves is {
    [] -> {
      // One more than the last row's word, so there were exactly eight.
      expect at >= rows * polys && at < ( rows + 1 ) * polys
      acc % q
    }
    [opening, ..rest] -> {
      let data = open(opening, 64, r, 5, page_root(spot, page))
      let acc = acc + horner(data, x, cols, 0) * word(key, at)
      product(spot, rest, page + 1, r, x, key, at + polys, acc)
    }
  }
}

// ---------------------------------------------------------------------- sums

/// A ciphertext a gate reads: its weight, its first leaf in a tree, that
/// tree's depth and root, and the coefficient that holds the bit.
type Read {
  weight: Int,
  first: Int,
  depth: Int,
  root: ByteArray,
  bit: Int,
}

fn reads(roots: Roots, gate: ByteArray, at: Int) -> List<Read> {
  if at == 25 {
    []
  } else {
    let kind = index_bytearray(gate, at + 1)
    if kind == 0 {
      []
    } else {
      let number = index_bytearray(gate, at + 2) + 256 * index_bytearray(
        gate,
        at + 3,
      )
      let weight = index_bytearray(gate, at) - 8
      let bit = index_bytearray(gate, at + 4) + 256 * index_bytearray(
        gate,
        at + 5,
      )
      let read = if kind == 1 {
        Read(weight, number * 64, 10, roots.inputs, bit)
      } else {
        Read(weight, ( number * 128 + segments ) * 64, 21, roots.claim, bit)
      }
      [read, ..reads(roots, gate, at + 6)]
    }
  }
}

/// Whether chunk `chunk` of rotation `m` of the gate does not lead from the
/// sum before it to its own. Chunk 48 is the step from the last sum to the
/// rotation, which the worker wrote as `value`.
pub fn sum_is_wrong(
  roots: Roots,
  gate: Int,
  m: Int,
  value: Int,
  sums: ByteArray,
  chunk: Int,
  proof: SumProof,
) -> Bool {
  expect chunk >= 0 && chunk <= chunks
  let SumProof { gate: opening, sources, key } = proof
  let spec = open(opening, 25, gate, 8, roots.circuit)
  let before = if chunk == 0 {
    0
  } else {
    word(sums, chunk - 1)
  }
  if chunk == chunks {
    let last = if m == small_n {
      let constant = ( index_bytearray(spec, 0) - 8 ) * mu
      body(reads(roots, spec, 1), sources, before + constant)
    } else {
      before
    }
    to_rotation(last % q) != value
  } else {
    let u = chunk / cols
    let rho = chunk % cols
    expect Some(key) = key
    let key = open(key, 384, m * chunks + chunk, 16, roots.ksk)
    let masks = masks(reads(roots, spec, 1), sources, u, rho)
    word(sums, chunk) != switch_chunk(masks, rho, key, 0, before) % q
  }
}

/// `acc` plus the weighted bodies.
fn body(reads: List<Read>, sources: List<Opening>, acc: Int) -> Int {
  when reads is {
    [] -> {
      expect sources == []
      acc
    }
    [Read { weight, first, depth, root, bit }, ..reads] -> {
      expect [o, ..sources] = sources
      let data = open(o, 128, first + 48 + bit % cols, depth, root)
      body(reads, sources, acc + weight * word(data, bit / cols))
    }
  }
}

/// For each ciphertext read: its weight, its bit, and the column of mask `u`
/// that input coefficients `rho + 16 * tau` come from.
fn masks(
  reads: List<Read>,
  sources: List<Opening>,
  u: Int,
  rho: Int,
) -> List<(Int, Int, ByteArray)> {
  when reads is {
    [] -> {
      expect sources == []
      []
    }
    [Read { weight, first, depth, root, bit }, ..reads] -> {
      expect [o, ..sources] = sources
      let column = ( bit - rho ) % cols
      let data = open(o, 128, first + u * cols + column, depth, root)
      [(weight, bit, data), ..masks(reads, sources, u, rho)]
    }
  }
}

fn switch_chunk(
  masks: List<(Int, Int, ByteArray)>,
  i: Int,
  key: ByteArray,
  at: Int,
  acc: Int,
) -> Int {
  if at == length_of_bytearray(key) / 4 {
    acc
  } else {
    let acc = acc - switch(mask(masks, i, 0) % q, key, at)
    switch_chunk(masks, i + cols, key, at + 3, acc)
  }
}

/// Input coefficient `i` of the gate's sum: each mask read from `bit - i`,
/// negated where that wraps around.
fn mask(masks: List<(Int, Int, ByteArray)>, i: Int, acc: Int) -> Int {
  when masks is {
    [] -> acc
    [(weight, bit, data), ..rest] -> {
      let from = bit - i
      let term = if from >= 0 {
        weight * word(data, from / cols)
      } else {
        -weight * word(data, ( from + n ) / cols)
      }
      mask(rest, i, acc + term)
    }
  }
}

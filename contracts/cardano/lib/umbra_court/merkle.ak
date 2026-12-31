//// Hash trees, as `crates/umbra-court/src/merkle.rs`.

use aiken/builtin.{
  append_bytearray, cons_bytearray, length_of_bytearray, sha2_256,
  slice_bytearray,
}

/// Fills the places of a tree that hold nothing.
pub const empty: ByteArray =
  #"0000000000000000000000000000000000000000000000000000000000000000"

/// Bytes with the way to a root, lowest sibling first.
pub type Opening {
  data: ByteArray,
  path: List<ByteArray>,
}

pub fn leaf(data: ByteArray) -> ByteArray {
  sha2_256(cons_bytearray(0, data))
}

/// Both sides always are 32 bytes: one is a hash made here, and the lengths of
/// the others are checked where they come in.
fn node(l: ByteArray, r: ByteArray) -> ByteArray {
  sha2_256(cons_bytearray(1, append_bytearray(l, r)))
}

/// Fails unless `hash` at `index` leads to `root` over exactly `depth` levels.
pub fn opens(
  hash: ByteArray,
  index: Int,
  path: List<ByteArray>,
  depth: Int,
  root: ByteArray,
) -> Bool {
  when path is {
    [] -> depth == 0 && index == 0 && hash == root
    [sibling, ..rest] -> {
      expect length_of_bytearray(sibling) == 32
      let up = if index % 2 == 0 {
        node(hash, sibling)
      } else {
        node(sibling, hash)
      }
      opens(up, index / 2, rest, depth - 1, root)
    }
  }
}

/// The opened data. Fails unless it is `size` bytes at `index` under `root`.
pub fn open(
  opening: Opening,
  size: Int,
  index: Int,
  depth: Int,
  root: ByteArray,
) -> ByteArray {
  let Opening { data, path } = opening
  expect length_of_bytearray(data) == size
  expect opens(leaf(data), index, path, depth, root)
  data
}

/// Root over `count` hashes of 32 bytes, side by side from `from`.
pub fn root_of_nodes(bytes: ByteArray, from: Int, count: Int) -> ByteArray {
  climb(cut(bytes, 32, from, from + 32 * count))
}

/// Root over `bytes` cut into leaves of `size` bytes.
pub fn root_of_page(bytes: ByteArray, size: Int) -> ByteArray {
  climb(cut_leaves(bytes, size, 0, length_of_bytearray(bytes)))
}

fn cut(bytes: ByteArray, size: Int, at: Int, end: Int) -> List<ByteArray> {
  if at == end {
    []
  } else {
    [slice_bytearray(at, size, bytes), ..cut(bytes, size, at + size, end)]
  }
}

fn cut_leaves(bytes: ByteArray, size: Int, at: Int, end: Int) -> List<ByteArray> {
  if at == end {
    []
  } else {
    [
      leaf(slice_bytearray(at, size, bytes)),
      ..cut_leaves(bytes, size, at + size, end)
    ]
  }
}

fn climb(level: List<ByteArray>) -> ByteArray {
  when level is {
    [root] -> root
    _ -> climb(pair_up(level))
  }
}

fn pair_up(level: List<ByteArray>) -> List<ByteArray> {
  when level is {
    [l, r, ..rest] -> [node(l, r), ..pair_up(rest)]
    [] -> []
    _ -> fail
  }
}

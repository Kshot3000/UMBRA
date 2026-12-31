//// The moves of a dispute, as `crates/umbra-court/src/court.rs`.
////
//// A move that is not allowed fails.

use aiken/builtin.{
  index_bytearray, length_of_bytearray, sha2_256, slice_bytearray,
}
use umbra_court/check.{
  Proof, Roots, Spot, SumProof, leaf_words, sum_is_wrong, word_is_wrong,
}
use umbra_court/merkle.{
  Opening, empty, open, opens, root_of_nodes, root_of_page,
}
use umbra_court/params.{
  chunks, n, pages, polys, segment_pages, segments, small_n,
}

/// Whose move it is, and what is on the table. In a `Show` turn the worker
/// owes the bytes behind `node`, in the others the challenger has to point at
/// what is wrong with them.
pub type Turn {
  ShowGates
  PickGate
  ShowSegments { gate: Int, node: ByteArray }
  PickSegment { gate: Int, node: ByteArray }
  ShowPages { gate: Int, segment: Int, node: ByteArray }
  /// `roots` is the hash of the segment's page roots, from here on.
  PickPage { gate: Int, segment: Int, roots: ByteArray }
  ShowPage {
    gate: Int,
    segment: Int,
    roots: ByteArray,
    page: Int,
    node: ByteArray,
  }
  ProveWord { gate: Int, segment: Int, roots: ByteArray, page: Int }
  ShowRotations { gate: Int, node: ByteArray }
  PickRotation { gate: Int, node: ByteArray }
  ShowSums { gate: Int, rotation: Int, value: Int }
  ProveSum { gate: Int, rotation: Int, value: Int, sums: ByteArray }
}

pub type Move {
  /// The worker's side: always just the bytes asked for.
  Show(ByteArray)
  Pick { index: Int, child: ByteArray, path: List<ByteArray> }
  TakePage { index: Int, page_roots: ByteArray }
  TakeRotation { index: Int, leaf: Opening }
}

/// What ends a dispute in the challenger's favour.
pub type Refutation {
  Word { at: Int, leaf: Opening, page_roots: ByteArray, proof: Proof }
  Sum { chunk: Int, sums: ByteArray, proof: SumProof }
  /// A gate in the trace and none in the circuit, or the other way round.
  /// `spec` is the circuit's leaf.
  GateShape {
    index: Int,
    child: ByteArray,
    path: List<ByteArray>,
    spec: ByteArray,
    spec_path: List<ByteArray>,
  }
  /// A node of a gate is missing, or there is one after the last segment.
  SegmentShape { index: Int, child: ByteArray, path: List<ByteArray> }
  /// A rotation after the last is not zero.
  UnusedRotation { index: Int, leaf: Opening }
}

pub fn is_workers(turn: Turn) -> Bool {
  when turn is {
    ShowGates -> True
    ShowSegments { .. } -> True
    ShowPages { .. } -> True
    ShowPage { .. } -> True
    ShowRotations { .. } -> True
    ShowSums { .. } -> True
    _ -> False
  }
}

/// The turn after `turn` when `move` is played.
pub fn play(roots: Roots, turn: Turn, move: Move) -> Turn {
  when move is {
    Show(bytes) -> show(roots, turn, bytes)
    Pick { index, child, path } ->
      when turn is {
        PickGate -> {
          // Nobody can show what is behind an empty place.
          expect child != empty
          expect opens(child, index, path, 8, roots.claim)
          ShowSegments { gate: index, node: child }
        }
        PickSegment { gate, node } -> {
          expect child != empty
          expect opens(child, index, path, 7, node)
          expect index <= segments
          if index == 0 {
            ShowRotations { gate, node: child }
          } else {
            ShowPages { gate, segment: index, node: child }
          }
        }
        _ -> fail
      }
    TakePage { index, page_roots } -> {
      expect PickPage { gate, segment, roots } = turn
      expect sha2_256(page_roots) == roots
      expect index >= 0 && index < segment_pages
      let node = slice_bytearray(32 * index, 32, page_roots)
      ShowPage { gate, segment, roots, page: index, node }
    }
    TakeRotation { index, leaf } -> {
      expect PickRotation { gate, node } = turn
      expect index <= small_n
      ShowSums { gate, rotation: index, value: rotation(node, index, leaf) }
    }
  }
}

fn show(roots: Roots, turn: Turn, bytes: ByteArray) -> Turn {
  let length = length_of_bytearray(bytes)
  when turn is {
    ShowGates -> {
      expect length == 32 * 256 && root_of_nodes(bytes, 0, 256) == roots.claim
      PickGate
    }
    ShowSegments { gate, node } -> {
      expect length == 32 * 128 && root_of_nodes(bytes, 0, 128) == node
      PickSegment { gate, node }
    }
    ShowPages { gate, segment, node } -> {
      // The last four pages are the accumulator the worker committed to. The
      // others are new, and from here on the worker is bound to them.
      let last = 32 * ( segment_pages - polys )
      expect length == 32 * segment_pages
      expect root_of_nodes(bytes, last, polys) == node
      PickPage { gate, segment, roots: sha2_256(bytes) }
    }
    ShowPage { gate, segment, roots, page, node } -> {
      let (size, _) = leaf_words(page % pages)
      expect length == 4 * n && root_of_page(bytes, 4 * size) == node
      ProveWord { gate, segment, roots, page }
    }
    ShowRotations { gate, node } -> {
      expect length == 2048 && root_of_page(bytes, 128) == node
      PickRotation { gate, node }
    }
    ShowSums { gate, rotation, value } -> {
      expect length == 4 * chunks
      ProveSum { gate, rotation, value, sums: sha2_256(bytes) }
    }
    _ -> fail
  }
}

/// Rotation `index` as the worker wrote it.
fn rotation(node: ByteArray, index: Int, leaf: Opening) -> Int {
  let data = open(leaf, 128, index / 64, 4, node)
  let at = index % 64 * 2
  index_bytearray(data, at) + 256 * index_bytearray(data, at + 1)
}

/// Whether `refutation` shows that the worker's claim is false.
pub fn refutes(roots: Roots, turn: Turn, refutation: Refutation) -> Bool {
  when refutation is {
    Word { at, leaf, page_roots, proof } -> {
      expect ProveWord { gate, segment, roots: list, page } = turn
      expect sha2_256(page_roots) == list
      let spot = Spot { gate, segment, page_roots, page }
      word_is_wrong(roots, spot, at, leaf, proof)
    }
    Sum { chunk, sums, proof } -> {
      expect ProveSum { gate, rotation, value, sums: shown } = turn
      expect sha2_256(sums) == shown
      sum_is_wrong(roots, gate, rotation, value, sums, chunk, proof)
    }
    GateShape { index, child, path, spec, spec_path } -> {
      expect PickGate = turn
      and {
        opens(child, index, path, 8, roots.claim),
        opens(spec, index, spec_path, 8, roots.circuit),
        child == empty != ( spec == empty ),
      }
    }
    SegmentShape { index, child, path } -> {
      expect PickSegment { node, .. } = turn
      and {
        opens(child, index, path, 7, node),
        child == empty != ( index > segments ),
      }
    }
    UnusedRotation { index, leaf } -> {
      expect PickRotation { node, .. } = turn
      index > small_n && rotation(node, index, leaf) != 0
    }
  }
}

//! Writes `contracts/cardano/lib/umbra_court/vectors.ak`: disputes played by
//! the Rust reference, for the contract to repeat.
//!
//! ```sh
//! cargo run --release -p umbra-court --bin court-vectors          # write
//! cargo run --release -p umbra-court --bin court-vectors -- check # compare
//! ```

use std::fmt::Write;
use umbra_court::check::{Before, Opening, Proof, Roots, SumProof};
use umbra_court::circuit::Auction;
use umbra_court::court::{hash, Move, Refutation, Turn};
use umbra_court::gate::Evaluator;
use umbra_court::merkle::{self, Hash, EMPTY};
use umbra_court::params::*;
use umbra_court::players::*;
use umbra_court::scheme::{Randomness, SecretKey, CHUNKS};
use umbra_court::trace::*;

const FILE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../contracts/cardano/lib/umbra_court/vectors.ak"
);

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold("#\"".to_string(), |s, b| s + &format!("{b:02x}"))
        + "\""
}

fn list(items: impl Iterator<Item = String>) -> String {
    format!("[{}]", items.collect::<Vec<_>>().join(", "))
}

fn path(p: &[Hash]) -> String {
    list(p.iter().map(|h| hex(h)))
}

fn opening(o: &Opening) -> String {
    format!(
        "Opening {{ data: {}, path: {} }}",
        hex(&o.data),
        path(&o.path)
    )
}

fn openings(o: &[Opening]) -> String {
    list(o.iter().map(opening))
}

fn before(b: &Before) -> String {
    match b {
        Before::Start(o) => format!("Start({})", opening(o)),
        Before::Trace(o) => format!("Trace({})", openings(o)),
        Before::Page(o) => format!("Page({})", openings(o)),
    }
}

fn proof(p: &Proof) -> String {
    match p {
        Proof::Half {
            rotation,
            before: b,
        } => {
            format!(
                "Half {{ rotation: {}, before: {} }}",
                opening(rotation),
                before(b)
            )
        }
        Proof::Product { halves, key } => {
            format!(
                "Product {{ halves: {}, key: {} }}",
                openings(halves),
                opening(key)
            )
        }
        Proof::HalfBack { product } => format!("HalfBack {{ product: {} }}", opening(product)),
        Proof::Accumulator { back, before: b } => {
            format!(
                "Accumulator {{ back: {}, before: {} }}",
                opening(back),
                before(b)
            )
        }
    }
}

fn sum_proof(p: &SumProof) -> String {
    let key = match &p.key {
        Some(o) => format!("Some({})", opening(o)),
        None => "None".into(),
    };
    format!(
        "SumProof {{ gate: {}, sources: {}, key: {key} }}",
        opening(&p.gate),
        openings(&p.sources)
    )
}

fn refutation(r: &Refutation) -> String {
    match r {
        Refutation::Word {
            at,
            leaf,
            pages,
            proof: p,
        } => format!(
            "Word {{ at: {at}, leaf: {}, page_roots: {}, proof: {} }}",
            opening(leaf),
            hex(pages),
            proof(p)
        ),
        Refutation::Sum {
            chunk,
            sums,
            proof: p,
        } => format!(
            "Sum {{ chunk: {chunk}, sums: {}, proof: {} }}",
            hex(sums),
            sum_proof(p)
        ),
        Refutation::GateShape {
            index,
            child,
            path: p,
            spec,
            spec_path,
        } => format!(
            "GateShape {{ index: {index}, child: {}, path: {}, spec: {}, spec_path: {} }}",
            hex(child),
            path(p),
            hex(spec),
            path(spec_path)
        ),
        Refutation::SegmentShape {
            index,
            child,
            path: p,
        } => format!(
            "SegmentShape {{ index: {index}, child: {}, path: {} }}",
            hex(child),
            path(p)
        ),
        Refutation::UnusedRotation { index, leaf } => {
            format!(
                "UnusedRotation {{ index: {index}, leaf: {} }}",
                opening(leaf)
            )
        }
    }
}

fn turn(t: &Turn) -> String {
    match t {
        Turn::ShowGates => "ShowGates".into(),
        Turn::PickGate => "PickGate".into(),
        Turn::ShowSegments { gate, node } => {
            format!("ShowSegments {{ gate: {gate}, node: {} }}", hex(node))
        }
        Turn::PickSegment { gate, node } => {
            format!("PickSegment {{ gate: {gate}, node: {} }}", hex(node))
        }
        Turn::ShowPages {
            gate,
            segment,
            node,
        } => format!(
            "ShowPages {{ gate: {gate}, segment: {segment}, node: {} }}",
            hex(node)
        ),
        Turn::PickPage {
            gate,
            segment,
            pages,
        } => format!(
            "PickPage {{ gate: {gate}, segment: {segment}, roots: {} }}",
            hex(pages)
        ),
        Turn::ShowPage {
            gate,
            segment,
            pages,
            page,
            node,
        } => format!(
            "ShowPage {{ gate: {gate}, segment: {segment}, roots: {}, page: {page}, node: {} }}",
            hex(pages),
            hex(node)
        ),
        Turn::ProveWord {
            gate,
            segment,
            pages,
            page,
        } => format!(
            "ProveWord {{ gate: {gate}, segment: {segment}, roots: {}, page: {page} }}",
            hex(pages)
        ),
        Turn::ShowRotations { gate, node } => {
            format!("ShowRotations {{ gate: {gate}, node: {} }}", hex(node))
        }
        Turn::PickRotation { gate, node } => {
            format!("PickRotation {{ gate: {gate}, node: {} }}", hex(node))
        }
        Turn::ShowSums {
            gate,
            rotation,
            value,
        } => {
            format!("ShowSums {{ gate: {gate}, rotation: {rotation}, value: {value} }}")
        }
        Turn::ProveSum {
            gate,
            rotation,
            value,
            sums,
        } => format!(
            "ProveSum {{ gate: {gate}, rotation: {rotation}, value: {value}, sums: {} }}",
            hex(sums)
        ),
    }
}

fn step(m: &Move) -> String {
    match m {
        Move::Show(bytes) => format!("Show({})", hex(bytes)),
        Move::Pick {
            index,
            child,
            path: p,
        } => format!(
            "Pick {{ index: {index}, child: {}, path: {} }}",
            hex(child),
            path(p)
        ),
        Move::PickPage { index, pages } => {
            format!("TakePage {{ index: {index}, page_roots: {} }}", hex(pages))
        }
        Move::PickRotation { index, leaf } => {
            format!("TakeRotation {{ index: {index}, leaf: {} }}", opening(leaf))
        }
    }
}

fn roots(r: &Roots) -> String {
    format!(
        "Roots {{ circuit: {}, inputs: {}, bsk: {}, ksk: {}, claim: {} }}",
        hex(&r.circuit),
        hex(&r.inputs),
        hex(&r.bsk),
        hex(&r.ksk),
        hex(&r.trace)
    )
}

struct Out(String);

impl Out {
    fn case(&mut self, name: &str, r: &Roots, t: &Turn, end: &Refutation) {
        let (r, t, end) = (roots(r), turn(t), refutation(end));
        writeln!(
            self.0,
            "\npub fn {name}() -> (Roots, Turn, Refutation) {{\n  ({r}, {t}, {end})\n}}"
        )
        .unwrap();
    }

    fn game(&mut self, name: &str, r: &Roots, d: &Dispute) {
        let moves = d
            .moves
            .iter()
            .map(|(t, m)| format!("({}, {})", turn(t), step(m)));
        let (last, _) = d.end.as_ref().expect("the worker lost");
        let (r, moves, last) = (roots(r), list(moves), turn(last));
        writeln!(self.0, "\npub fn {name}() -> (Roots, List<(Turn, Move)>, Turn) {{\n  ({r}, {moves}, {last})\n}}").unwrap();
    }
}

fn main() {
    let mut rng = Randomness::from_seed([11; 32]);
    let secret = SecretKey::generate(&mut rng);
    let public = secret.public_key(&mut rng);
    let key = secret.eval_key(&mut rng);
    let auction = Auction::new(3, 3, 1);
    let bids = [5, 6, 2].map(|b| public.encrypt(&auction.bid(b), &mut rng));
    let eval = Evaluator::new(&key);
    let keys = KeyTrees::new(&key);
    let job = Job {
        circuit: &auction.circuit,
        inputs: &bids,
        eval: &eval,
        key: &key,
    };
    let honest = job.run(4, &[], &|_| {});
    let honest_roots = Roots::new(&job, &keys, honest.root);
    let watcher = Watcher {
        job: &job,
        keys: &keys,
        trace: &honest,
    };
    // The gate that reads the most, latest in the circuit.
    let busy = (0..auction.circuit.gates.len())
        .rev()
        .max_by_key(|&g| auction.circuit.gates[g].refs.len())
        .expect("there are gates");

    let mut out = Out(String::from(
        "//// Written by `cargo run --release -p umbra-court --bin court-vectors`.\n\nuse umbra_court/check.{\n  Accumulator, Half, HalfBack, Page, Product, Roots, Start, SumProof, Trace,\n}\nuse umbra_court/court.{\n  GateShape, Move, Pick, PickGate, PickPage, PickRotation, PickSegment, ProveSum,\n  ProveWord, Refutation, SegmentShape, Show, ShowGates, ShowPage, ShowPages,\n  ShowRotations, ShowSegments, ShowSums, Sum, TakePage, TakeRotation, Turn,\n  UnusedRotation, Word,\n}\nuse umbra_court/merkle.{Opening}\n",
    ));

    let play = |lie: Lie| {
        let trace = job.run(4, &[lie], &|_| {});
        let r = Roots::new(&job, &keys, trace.root);
        let worker = Worker {
            job: &job,
            trace,
            lies: vec![lie],
        };
        (r, dispute(&r, &worker, &watcher))
    };

    let words_to_try = [
        ("half_start", 0, 7),
        ("half_trace", 8, 0),
        ("half_page", 11, 5),
        ("product", 11, ROWS + 1),
        ("half_back", 11, ROWS + POLYS + 2),
        ("accumulator_start", 0, ROWS + 2 * POLYS + 3),
        ("accumulator_trace", 16, ROWS + 2 * POLYS),
        ("accumulator_page", SMALL_N - 1, ROWS + 2 * POLYS + 1),
    ];
    let shown = |gate: usize| Shown {
        gates: honest.gate_roots(),
        segments: honest.gates[gate].nodes.clone(),
        ..Shown::default()
    };
    for (n, (name, at_step, page)) in words_to_try.into_iter().enumerate() {
        let word = (n * 211 + 37) % N;
        let place = Place::Word {
            step: at_step,
            page,
            word,
        };
        let (r, d) = play(Lie {
            gate: busy,
            place,
            by: 1,
        });
        if name == "product" {
            out.game("word_game", &r, &d);
        }
        let (t, end) = d.end.expect("the lie is caught");
        out.case(&format!("caught_{name}"), &r, &t, &end);

        // The same word of an honest worker's page.
        let segment = at_step / STRIDE + 1;
        let pages = watcher.pages(busy, segment);
        let list: Vec<Hash> = pages
            .iter()
            .enumerate()
            .map(|(p, w)| page_root(p, w))
            .collect();
        let page = at_step % STRIDE * PAGES + page;
        let per_leaf = Page::of(page % PAGES).leaf_words();
        let first = word / per_leaf * per_leaf;
        let end = Refutation::Word {
            at: word,
            leaf: Opening {
                data: words(&pages[page][first..first + per_leaf]),
                path: merkle::path(
                    page_leaves(&words(&pages[page]), 4 * per_leaf),
                    word / per_leaf,
                ),
            },
            pages: list.concat(),
            proof: watcher.word_proof(&shown(busy), busy, segment, page, word, &pages),
        };
        let t = Turn::ProveWord {
            gate: busy,
            segment,
            pages: hash(&list.concat()),
            page,
        };
        out.case(&format!("true_{name}"), &honest_roots, &t, &end);
    }

    let sums_to_try = [
        ("sum_first", 0, 3, 0),
        ("sum_late", busy, SMALL_N, CHUNKS - 1),
        ("sum_body", busy, SMALL_N, CHUNKS),
        ("sum_end", 0, 5, CHUNKS),
    ];
    for (name, gate, rotation, chunk) in sums_to_try {
        let place = if chunk == CHUNKS {
            Place::Rotation { rotation }
        } else {
            Place::Sum { rotation, chunk }
        };
        // Enough to move the rotation, wherever the sum is.
        let by = if chunk == CHUNKS { 1 } else { Q / 3 };
        let (r, d) = play(Lie { gate, place, by });
        if name == "sum_late" {
            out.game("sum_game", &r, &d);
        }
        let (t, end) = d.end.expect("the lie is caught");
        out.case(&format!("caught_{name}"), &r, &t, &end);

        let operands = job.operands(gate, |g| &honest.gates[g].result);
        let (sums, value) = job.sums(&operands, rotation, None);
        let sums = words(&sums);
        let t = Turn::ProveSum {
            gate,
            rotation,
            value,
            sums: hash(&sums),
        };
        let proof = watcher.sum_proof(&shown(gate), gate, rotation, chunk);
        out.case(
            &format!("true_{name}"),
            &honest_roots,
            &t,
            &Refutation::Sum { chunk, sums, proof },
        );
    }

    // Places that must be empty, or must not be.
    let specs = auction.circuit.leaves();
    let gate_shape = |index: usize, child: Hash| {
        let mut nodes = honest.gate_roots();
        nodes[index] = child;
        let r = Roots {
            trace: merkle::root(nodes.clone()),
            ..honest_roots
        };
        let end = Refutation::GateShape {
            index,
            child,
            path: merkle::path(nodes, index),
            spec: specs[index],
            spec_path: merkle::path(specs.clone(), index),
        };
        (r, Turn::PickGate, end)
    };
    let segment_shape = |index: usize, child: Hash| {
        let mut nodes = honest.gates[1].nodes.clone();
        nodes[index] = child;
        let t = Turn::PickSegment {
            gate: 1,
            node: merkle::root(nodes.clone()),
        };
        let end = Refutation::SegmentShape {
            index,
            child,
            path: merkle::path(nodes, index),
        };
        (honest_roots, t, end)
    };
    let rotation_shape = |value: u8| {
        let mut bytes = rotation_bytes(&honest.gates[1].rotations);
        let index = SMALL_N + 1;
        bytes[2 * index] = value;
        let leaves = page_leaves(&bytes, ROTATION_LEAF);
        let at = 2 * index / ROTATION_LEAF;
        let t = Turn::PickRotation {
            gate: 1,
            node: merkle::root(leaves.clone()),
        };
        let leaf = Opening {
            data: bytes[at * ROTATION_LEAF..(at + 1) * ROTATION_LEAF].to_vec(),
            path: merkle::path(leaves, at),
        };
        (honest_roots, t, Refutation::UnusedRotation { index, leaf })
    };
    let used = honest.gates[1].root;
    for (name, (r, t, end)) in [
        ("caught_extra_gate", gate_shape(200, [9; 32])),
        ("caught_missing_gate", gate_shape(1, EMPTY)),
        ("true_empty_gate", gate_shape(200, EMPTY)),
        ("true_gate", gate_shape(1, used)),
        ("caught_extra_segment", segment_shape(SEGMENTS + 1, [9; 32])),
        ("caught_missing_segment", segment_shape(SEGMENTS, EMPTY)),
        ("true_empty_segment", segment_shape(SEGMENTS + 1, EMPTY)),
        ("caught_extra_rotation", rotation_shape(1)),
        ("true_empty_rotation", rotation_shape(0)),
    ] {
        out.case(name, &r, &t, &end);
    }

    if std::env::args().nth(1).as_deref() == Some("check") {
        let have = std::fs::read_to_string(FILE).unwrap_or_default();
        if have != out.0 {
            eprintln!("{FILE} is out of date");
            std::process::exit(1);
        }
        println!("vectors.ak is current");
    } else {
        std::fs::write(FILE, out.0).expect("vectors.ak can be written");
    }
}

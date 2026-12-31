//! Every kind of lie a worker can tell, and whether it is caught.

use std::sync::OnceLock;
use umbra_court::check::{refute, refute_sum, Before, Opening, Proof, Refusal, Roots, Spot};
use umbra_court::circuit::Auction;
use umbra_court::court::{play, settle, Move, Refutation, Turn};
use umbra_court::gate::Evaluator;
use umbra_court::merkle::{self, Hash};
use umbra_court::params::*;
use umbra_court::players::*;
use umbra_court::scheme::*;
use umbra_court::trace::*;

struct World {
    secret: SecretKey,
    key: EvalKey,
    keys: KeyTrees,
    eval: Evaluator,
    auction: Auction,
    inputs: Vec<Box<RingCt>>,
    honest: Trace,
}

impl World {
    fn job(&self) -> Job<'_> {
        Job {
            circuit: &self.auction.circuit,
            inputs: &self.inputs,
            eval: &self.eval,
            key: &self.key,
        }
    }
}

fn world() -> &'static World {
    static WORLD: OnceLock<World> = OnceLock::new();
    WORLD.get_or_init(|| {
        let mut rng = Randomness::from_seed([7; 32]);
        let secret = SecretKey::generate(&mut rng);
        let public = secret.public_key(&mut rng);
        let key = secret.eval_key(&mut rng);
        let auction = Auction::new(3, 3, 1);
        let inputs: Vec<_> = [5, 6, 2]
            .iter()
            .map(|&b| public.encrypt(&auction.bid(b), &mut rng))
            .collect();
        let eval = Evaluator::new(&key);
        let honest = Job {
            circuit: &auction.circuit,
            inputs: &inputs,
            eval: &eval,
            key: &key,
        }
        .run(4, &[], &|_| {});
        World {
            keys: KeyTrees::new(&key),
            secret,
            key,
            eval,
            auction,
            inputs,
            honest,
        }
    })
}

/// Runs the job with `lie` and disputes it.
fn catch(lie: Lie) -> (Roots, Dispute) {
    let (roots, d, _) = catch_together(&[lie]);
    (roots, d)
}

/// The same for several at once. Also returns what the worker computed.
fn catch_together(lies: &[Lie]) -> (Roots, Dispute, Trace) {
    let w = world();
    let job = w.job();
    let trace = job.run(1, lies, &|_| {});
    assert_ne!(
        trace.root, w.honest.root,
        "the lie changed nothing: {lies:?}"
    );
    let roots = Roots::new(&job, &w.keys, trace.root);
    let worker = Worker {
        job: &job,
        trace,
        lies: lies.to_vec(),
    };
    let watcher = Watcher {
        job: &job,
        keys: &w.keys,
        trace: &w.honest,
    };
    let d = dispute(&roots, &worker, &watcher);
    assert!(d.end.is_some(), "not caught: {lies:?}");
    assert_eq!(d.moves.len(), 7, "{lies:?}");
    (roots, d, worker.trace)
}

fn catch_all(lies: &[Lie]) {
    std::thread::scope(|s| {
        for chunk in lies.chunks(lies.len().div_ceil(4)) {
            s.spawn(move || chunk.iter().for_each(|&l| drop(catch(l))));
        }
    });
}

#[test]
fn the_right_bidder_wins() {
    assert_eq!(answer(&world().honest), (2, 6));
}

fn answer(trace: &Trace) -> (u32, u32) {
    let w = world();
    let outputs = trace.outputs(&w.auction.circuit);
    let bits: Vec<bool> = outputs.iter().map(|ct| w.secret.decrypt(ct, 0)).collect();
    w.auction.read(&bits)
}

/// A worker cannot read the bids, but it can answer what it likes.
#[test]
fn a_rigged_auction_is_caught() {
    let circuit = &world().auction.circuit;
    // Bidder 3 at a price of 1, lowest bits first.
    let wanted = [true, true, true, false, false];
    let lies: Vec<Lie> = circuit
        .outputs
        .iter()
        .zip(wanted)
        .map(|(&gate, bit)| Lie {
            gate,
            place: Place::Result,
            by: if bit { MU } else { Q - MU },
        })
        .collect();
    let (_, d, trace) = catch_together(&lies);
    assert_eq!(answer(&trace), (3, 1));
    assert!(matches!(d.end, Some((_, Refutation::Word { .. }))));
}

/// Every number has one way to be written, so nobody can lose a dispute over
/// a number that only looks different.
#[test]
fn another_spelling_of_a_number_is_wrong() {
    let w = world();
    let job = w.job();
    let watcher = Watcher {
        job: &job,
        keys: &w.keys,
        trace: &w.honest,
    };
    let (gate, segment, page, at) = (3, 2, ROWS + 1, 9);
    let mut pages = watcher.pages(gate, segment);
    pages[page][at] += Q;
    let list: Vec<Hash> = pages
        .iter()
        .enumerate()
        .map(|(p, w)| page_root(p, w))
        .collect();
    let leaf = Opening {
        data: words(&pages[page][at / COLS * COLS..][..COLS]),
        path: merkle::path(page_leaves(&words(&pages[page]), 4 * COLS), at / COLS),
    };
    let roots = Roots::new(&job, &w.keys, w.honest.root);
    let proof = watcher.word_proof(&Shown::default(), gate, segment, page, at, &pages);
    let spot = Spot {
        gate,
        segment,
        pages: &list,
        page,
    };
    assert_eq!(refute(&roots, &spot, at, &leaf, &proof), Ok(()));
}

#[test]
fn a_wrong_word_is_caught_wherever_it_is() {
    let last = w_gates() - 1;
    let mut lies = Vec::new();
    // The first step of all, the first and a later one of a segment, the last.
    for step in [0, 3, 8, SMALL_N - 1] {
        for page in [
            0,
            5,
            7,
            ROWS,
            ROWS + 3,
            ROWS + 4,
            ROWS + 6,
            ROWS + 8,
            ROWS + 11,
        ] {
            let word = (step * 131 + page * 47 + 5) % N;
            let place = Place::Word { step, page, word };
            lies.push(Lie {
                gate: last / 2,
                place,
                by: 1 + page as u32,
            });
        }
    }
    catch_all(&lies);
}

#[test]
fn the_corners_of_a_page_are_caught() {
    let mut lies = Vec::new();
    for word in [0, N - 1] {
        for page in [0, ROWS, ROWS + 4, ROWS + 8] {
            let place = Place::Word {
                step: 10,
                page,
                word,
            };
            lies.push(Lie {
                gate: 0,
                place,
                by: Q - 1,
            });
        }
    }
    catch_all(&lies);
}

#[test]
fn a_wrong_rotation_or_sum_is_caught() {
    let mut lies = Vec::new();
    for gate in [0, w_gates() - 1] {
        for rotation in [0, 100, SMALL_N] {
            lies.push(Lie {
                gate,
                place: Place::Rotation { rotation },
                by: 1,
            });
            for chunk in [0, 17, CHUNKS - 1] {
                let place = Place::Sum { rotation, chunk };
                lies.push(Lie {
                    gate,
                    place,
                    by: Q / 3,
                });
            }
        }
    }
    catch_all(&lies);
}

fn w_gates() -> usize {
    world().auction.circuit.gates.len()
}

/// A worker that fills a place which must stay empty is caught too, and so is
/// one that leaves something out.
#[test]
fn a_trace_of_the_wrong_shape_is_caught() {
    let w = world();
    let job = w.job();
    let watcher = Watcher {
        job: &job,
        keys: &w.keys,
        trace: &w.honest,
    };
    let cheat = |change: &dyn Fn(&mut Vec<Hash>, &mut Vec<Vec<Hash>>)| {
        let mut segments: Vec<Vec<Hash>> = w.honest.gates.iter().map(|g| g.nodes.clone()).collect();
        let mut extra = vec![];
        change(&mut extra, &mut segments);
        let mut gates: Vec<Hash> = segments.iter().map(|n| merkle::root(n.clone())).collect();
        gates.extend(extra);
        (merkle::pad(gates, GATE_DEPTH), segments)
    };
    let play_out = |gates: Vec<Hash>, segments: Vec<Vec<Hash>>, rotations: Option<Vec<u8>>| {
        let roots = Roots::new(&job, &w.keys, merkle::root(gates.clone()));
        let mut turn = Turn::ShowGates;
        let mut shown = Shown::default();
        loop {
            let step = match &turn {
                Turn::ShowGates => Move::Show(gates.concat()),
                Turn::ShowSegments { gate, .. } => Move::Show(segments[*gate].concat()),
                Turn::ShowRotations { .. } => Move::Show(rotations.clone().unwrap()),
                _ => match watcher.reply(&turn, &shown) {
                    Reply::Move(m) => m,
                    Reply::Refute(r) => {
                        settle(&roots, &turn, &r).unwrap();
                        return r;
                    }
                    Reply::Nothing => panic!("not caught at {turn:?}"),
                },
            };
            let after = play(&roots, &turn, &step).unwrap();
            shown.note(&turn, &step);
            turn = after;
        }
    };
    let (g, s) = cheat(&|extra, _| extra.push([9; 32]));
    assert!(matches!(play_out(g, s, None), Refutation::GateShape { .. }));
    let (mut g, s) = cheat(&|_, _| {});
    g[2] = merkle::EMPTY;
    assert!(matches!(play_out(g, s, None), Refutation::GateShape { .. }));
    for (at, node) in [
        (SEGMENTS + 1, [9; 32]),
        (0, merkle::EMPTY),
        (SEGMENTS, merkle::EMPTY),
    ] {
        let (g, s) = cheat(&|_, seg| seg[3][at] = node);
        assert!(matches!(
            play_out(g, s, None),
            Refutation::SegmentShape { .. }
        ));
    }
    let mut bytes = rotation_bytes(&w.honest.gates[4].rotations);
    bytes[2 * SMALL_N + 2] = 1;
    let root = merkle::root(page_leaves(&bytes, ROTATION_LEAF));
    let (g, s) = cheat(&|_, seg| seg[4][0] = root);
    assert!(matches!(
        play_out(g, s, Some(bytes)),
        Refutation::UnusedRotation { .. }
    ));
}

/// Nobody can show the children of an empty place, so a challenger must not be
/// able to ask an honest worker for them.
#[test]
fn an_empty_place_cannot_be_picked() {
    let w = world();
    let job = w.job();
    let roots = Roots::new(&job, &w.keys, w.honest.root);
    let pick = |nodes: Vec<Hash>, index: usize| Move::Pick {
        index,
        child: nodes[index],
        path: merkle::path(nodes, index),
    };
    let gates = w.honest.gate_roots();
    let refused = play(&roots, &Turn::PickGate, &pick(gates.clone(), MAX_GATES - 1));
    assert_eq!(refused, Err(Refusal::Opening));
    assert!(play(&roots, &Turn::PickGate, &pick(gates, 1)).is_ok());
    let turn = Turn::PickSegment {
        gate: 1,
        node: w.honest.gates[1].root,
    };
    let nodes = w.honest.gates[1].nodes.clone();
    let refused = play(&roots, &turn, &pick(nodes.clone(), SEGMENTS + 1));
    assert_eq!(refused, Err(Refusal::Opening));
    assert!(play(&roots, &turn, &pick(nodes, SEGMENTS)).is_ok());
}

/// Against a worker that told the truth, the same proofs win nothing.
#[test]
fn an_honest_worker_cannot_be_beaten() {
    let w = world();
    let job = w.job();
    let roots = Roots::new(&job, &w.keys, w.honest.root);
    let watcher = Watcher {
        job: &job,
        keys: &w.keys,
        trace: &w.honest,
    };
    let worker = Worker {
        job: &job,
        trace: job.run(4, &[], &|_| {}),
        lies: Vec::new(),
    };
    let quiet = dispute(&roots, &worker, &watcher);
    assert!(quiet.end.is_none() && quiet.moves.len() == 1);

    // A dispute somebody lost, replayed against the truth: every word of the
    // page comes out as the worker wrote it.
    for (step, page) in [
        (0, 2),
        (8, 1),
        (11, 9),
        (11, 13),
        (0, 17),
        (9, 18),
        (16, 16),
    ] {
        let gate = 5;
        let lie = Lie {
            gate,
            place: Place::Word {
                step,
                page,
                word: 77,
            },
            by: 1,
        };
        let (cheat_roots, d) = catch(lie);
        let Some((
            Turn::ProveWord { segment, page, .. },
            Refutation::Word {
                at,
                leaf,
                pages,
                proof,
            },
        )) = d.end
        else {
            panic!("a wrong word ends in a word");
        };
        let list: Vec<Hash> = pages.chunks(32).map(|c| c.try_into().unwrap()).collect();
        let spot = Spot {
            gate,
            segment,
            pages: &list,
            page,
        };
        // Every word but the one that was changed is right.
        let per_leaf = leaf.data.len() / 4;
        let mut wrong = 0;
        for other in at / per_leaf * per_leaf..(at / per_leaf + 1) * per_leaf {
            // The openings fit only words that read the same leaves.
            match refute(&cheat_roots, &spot, other, &leaf, &proof) {
                Ok(()) => wrong += 1,
                Err(e) => assert!(matches!(e, Refusal::NothingWrong | Refusal::Opening)),
            }
        }
        assert_eq!(wrong, 1);
        // Nor does a proof with anything in it changed.
        for broken in broken_proofs(&proof) {
            assert_eq!(
                refute(&cheat_roots, &spot, at, &leaf, &broken),
                Err(Refusal::Opening)
            );
        }
    }
}

/// Somebody opens honest numbers one after another and says each is wrong.
#[test]
fn no_true_number_can_be_refuted() {
    let w = world();
    let job = w.job();
    let roots = Roots::new(&job, &w.keys, w.honest.root);
    let watcher = Watcher {
        job: &job,
        keys: &w.keys,
        trace: &w.honest,
    };
    let gate = 6;
    let shown = Shown {
        gates: w.honest.gate_roots(),
        segments: w.honest.gates[gate].nodes.clone(),
        ..Shown::default()
    };
    for segment in [1, 2, SEGMENTS] {
        let pages = watcher.pages(gate, segment);
        let list: Vec<Hash> = pages
            .iter()
            .enumerate()
            .map(|(p, w)| page_root(p, w))
            .collect();
        for page in (0..SEGMENT_PAGES).filter(|p| p % PAGES % 3 == 0 && p / PAGES % 7 == 0) {
            let spot = Spot {
                gate,
                segment,
                pages: &list,
                page,
            };
            for at in [0, 1, 200, N - 1] {
                let per_leaf = Page::of(page % PAGES).leaf_words();
                let leaves = page_leaves(&words(&pages[page]), 4 * per_leaf);
                let first = at / per_leaf * per_leaf;
                let leaf = Opening {
                    data: words(&pages[page][first..first + per_leaf]),
                    path: merkle::path(leaves, at / per_leaf),
                };
                let proof = watcher.word_proof(&shown, gate, segment, page, at, &pages);
                let got = refute(&roots, &spot, at, &leaf, &proof);
                assert_eq!(got, Err(Refusal::NothingWrong), "{segment} {page} {at}");
            }
        }
    }
    let operands = job.operands(gate, |g| &w.honest.gates[g].result);
    for m in [0, 500, SMALL_N] {
        let (sums, value) = job.sums(&operands, m, None);
        for chunk in (0..=CHUNKS).step_by(6) {
            let proof = watcher.sum_proof(&shown, gate, m, chunk);
            let got = refute_sum(&roots, gate, m, value, &words(&sums), chunk, &proof);
            assert_eq!(got, Err(Refusal::NothingWrong), "{m} {chunk}");
        }
    }
}

fn flip(o: &Opening) -> Vec<Opening> {
    let mut data = o.clone();
    data.data[3] ^= 1;
    let mut up = o.clone();
    up.path.last_mut().unwrap()[0] ^= 1;
    vec![data, up]
}

fn broken_before(before: &Before) -> Vec<Before> {
    match before {
        Before::Start(o) => flip(o).into_iter().map(Before::Start).collect(),
        Before::Trace(os) | Before::Page(os) => {
            let make = |v| match before {
                Before::Trace(_) => Before::Trace(v),
                _ => Before::Page(v),
            };
            (0..os.len())
                .flat_map(|i| flip(&os[i]).into_iter().map(move |o| (i, o)))
                .map(|(i, o)| {
                    let mut v = os.clone();
                    v[i] = o;
                    make(v)
                })
                .collect()
        }
    }
}

fn broken_proofs(proof: &Proof) -> Vec<Proof> {
    match proof {
        Proof::Half { rotation, before } => flip(rotation)
            .into_iter()
            .map(|rotation| Proof::Half {
                rotation,
                before: before.clone(),
            })
            .chain(broken_before(before).into_iter().map(|before| Proof::Half {
                rotation: rotation.clone(),
                before,
            }))
            .collect(),
        Proof::Product { halves, key } => flip(key)
            .into_iter()
            .map(|key| Proof::Product {
                halves: halves.clone(),
                key,
            })
            .chain((0..halves.len()).flat_map(|i| {
                flip(&halves[i]).into_iter().map(move |o| {
                    let mut halves = halves.clone();
                    halves[i] = o;
                    Proof::Product {
                        halves,
                        key: key.clone(),
                    }
                })
            }))
            .collect(),
        Proof::HalfBack { product } => flip(product)
            .into_iter()
            .map(|product| Proof::HalfBack { product })
            .collect(),
        Proof::Accumulator { back, before } => flip(back)
            .into_iter()
            .map(|back| Proof::Accumulator {
                back,
                before: before.clone(),
            })
            .chain(
                broken_before(before)
                    .into_iter()
                    .map(|before| Proof::Accumulator {
                        back: back.clone(),
                        before,
                    }),
            )
            .collect(),
    }
}

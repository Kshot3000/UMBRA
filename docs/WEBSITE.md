# UMBRA project website

The website is a buildless static site in `docs/`:

- `docs/index.html` with `docs/home/` is the home page. One WebGL 2 scene fills the screen, and its points of light take a new shape for each project as the visitor scrolls. `scene.js` draws it, `home.js` ties it to scrolling and the pointer. It lowers its own detail when frames come slowly, holds still when the visitor asks for reduced motion, and shows the eclipse picture where WebGL 2 is missing. Links to sections of the old one-page site go on to the lab.
- `docs/lab.html` has the architecture, every benchmark, the roadmap and the limits.
- `docs/veil/` and `docs/court/` are the two demos.

The headings use Archivo (SIL Open Font License, `docs/home/archivo-OFL.txt`), served from the site itself.

It is separate from the Rust/CUDA workspace and has no external JavaScript packages, remote fonts, tracking, or service credentials.

## Preview locally

From the repository root:

```sh
python -m http.server 8080 --directory docs
```

Open `http://localhost:8080`. Windows users can substitute `py -m http.server 8080 --directory docs` if necessary.

## GitHub Pages

The static site is prepared for GitHub Pages using the repository's `/docs` directory (`docs/.nojekyll` keeps the literal files). After merging this branch, a repository maintainer can choose **Settings → Pages → Build and deployment → Deploy from a branch → main → /docs → Save** if Pages is not already configured for that source. Do not change an existing Pages deployment source without coordinating with the maintainer. The site uses relative asset URLs so it works on a project path, domain, or local server.

## Website QA

```sh
node --check docs/lab-data.js
node --check docs/umbra.js
node --check docs/home/scene.js
node --check docs/home/home.js
node scripts/test_website.cjs docs
```

The independent Node checks cover all local anchors/assets, synthetic auction normal/tie/no-winner/equality/invalid cases, measured dataset totals and CSV exports. The website was also exercised in a desktop browser and narrow 320/390 CSS-pixel frame viewports. It supports responsive navigation, keyboard-operable benchmark tabs, selectable recorded datapoints, a browser-local CSV download and quickstart copy, reduced motion, and pausing decorative animations while the page is hidden.

## Evidence update policy

The site uses the December 3, 2026 evidence snapshot of main at `e1dd11e3a4a0f014a29365b851cb6cf983b3adcc` (refreshed under Kyle's living-snapshot rule: every newly accepted evidence run on main triggers a data refresh PR like this one). Keep the evidence links and snapshot label current when updating `lab-data.js`:

- `docs/evidence/pr3-acceptance.md`: single-RTX 3090 Silent Gavel worker sweep, best CPU baseline, and input staging result (do not mix LLM-resident and quiet-host sets).
- `docs/evidence/hermes-u2.md`: standalone TFHE-rs latency measurements (§4) and the U2B batched-throughput stream sweep (§5.1, shown as the "PBS streams" view). Note the different CPU/GPU runtime settings.
- `docs/evidence/u3.md`: custom fused NTT kernel and per-call timing, displayed separately.
- `docs/evidence/u3-batch.md`: resident batched kernel throughput (products/s, not latency or PBS performance).
- `docs/evidence/u4.md`: CPU key switching, RGSW external product + CMUX gate, blind-rotation PBS prototype, the measured GPU external product (Step 3, shown as the "GPU ext. product" view), and U4R: the resident external-product API plus the measured end-to-end GPU bootstrap (328.2 ms/PBS, replacing Step 3's labelled estimate), with production hardening still pending.
- `docs/evidence/u5.md`: Phase 3 steps 1–3 — versioned parameter sets, RNS limbs, and the lattice-estimator runs (classical and quantum cost models). The two-limb set clears a 128-bit target under both models only at N=4096; no set is described as production security.
- `docs/evidence/u6.md`: Phase 4 bridge prototype — commit → compute → settle worker flow and the addition-only Silent Gavel tally demo, plus the hash-only Compact job-board contract (compiled with compact 0.5.3, not deployed at that stage). No benchmark dataset comes from U6: the tally is CPU addition and claims no GPU figure, so `lab-data.js` rows are unchanged by this refresh.
- `docs/evidence/u6-preview.md`: U6 live — the job-board contract deployed to Midnight Preview (testnet), the five tally commitments posted, the job settled, and the final ledger state verified field-by-field against the off-chain manifest through the hosted Preview indexer (tally decrypts to exactly 397). No benchmark dataset comes from this run either: `lab-data.js` rows are unchanged; the deployment is testnet-only and the worker attestation is labelled not-a-proof.
- `docs/evidence/u6-preview-verification.md`: Hermes' independent on-chain verification of the U6 Preview deployment (PR #40) — the settled tally, all five commitment digests, and the output/attestation digests re-read through the Preview indexer and matched field-by-field against the published manifest, settled output decrypting to exactly 397. No benchmark dataset comes from this verification: `lab-data.js` rows are unchanged; only this snapshot pin moved.
- `docs/evidence/product-completion.md`: the finished-prototype gate — demo re-run end to end on alien (tally 397, exact), full suite green on the exact tree (51 workspace / 52 CUDA-feature), and the phase-gate review against the lattice threat model. No new benchmark figures: `lab-data.js` rows are unchanged by this refresh; only this snapshot pin moved.
- Defect-class merges (PRs #36, #39, #41, merged main `e1dd11e`): modarith u64-overflow, gadget-decomposition exactness, and BinaryPacker length contracts hardened from debug-only to release-active assertions in `umbra-core`. No benchmark dataset comes from these merges: `lab-data.js` rows are unchanged; only this snapshot pin moved.
- `docs/evidence/dual-gpu.md`: DUAL-1 — Silent Gavel on both RTX 3090s concurrently (shown as the "Dual GPU" view): solo baselines per card and dual 4+4 / 8+8 pairs, all rates on one shared Unix-window clock, best pair 2.955 auctions/s, 4-pair mean 2.499/s, GPU 0 fade across repeats reported. The same doc files the historical dual-card NTT batch logs (2,410,901 products/s combined at N=1024 batch 512) — different units, deliberately not a lab row in the auctions/s view.

The site deliberately does not claim a mainnet UMBRA deployment, decentralized worker network, or cryptographic security level. The one deployment it can point to is the Preview-testnet job board in `docs/evidence/u6-preview.md`. Its browser auction example evaluates synthetic integers in cleartext and never sends bids to a service.

## Visual identity / assets

The astronomical meaning of *umbra* (the innermost region of total shadow) guides the design. Black represents private state; a restrained violet corona represents visible computation/evidence. The processor illustration is original concept art, not a shipping GPU.

- `docs/assets/eclipse.webp`: generated total eclipse, opaque dark disk and fine moon-white/amethyst/indigo solar corona, subtle geometric lattice/orbit arcs, black negative space; text-free.
- `docs/assets/processor.webp`: generated graphite/obsidian semiconductor die concept with a dark eclipse core and luminous ring-lattice traces; text-free.
- `docs/assets/shadow-diagram.svg`: geometric side-view of umbra, penumbra, antumbra and apex; diagram rather than photograph.
- `docs/assets/auction.svg`: exact 8-input, 7-comparison tournament concept.
- `docs/assets/umbra-mark.svg`: original UMBRA eclipse mark and favicon.
- `docs/assets/eclipse-fallback.svg`: lightweight deterministic fallback when raster hero is unavailable.

Both raster images were generated for this website and optimized to WebP. All other illustrations are repository-native vector assets.

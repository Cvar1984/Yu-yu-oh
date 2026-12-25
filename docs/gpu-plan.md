# GPU training plan (Colab Tesla T4)

Owner, 2026-12-24: "plan the GPU work, I managed to get a Tesla T4 on Google
Colab". Self-play on the owner's two decks plateaued on this 4-core
container at 576 games a generation, about 2 hours each
(`docs/generalization-plan.md`); more games a generation is the next step,
and the GPU is how to afford them. Nothing here changes a rule, a deck, the
shipping rule or the default CPU build.

## Facts this plan rests on (checked 2026-12-24)

- burn 0.22.1 picks the device at run time (`burn::Device`): the code calls
  `Device::flex()` today (`ygo_ai::neural::cpu`), and `Device::cuda(0)`
  exists once burn's `cuda` feature is on. The network code is not generic
  over a backend, so no type changes are needed.
- Building with `burn/cuda` downloads an LLVM bundle at build time
  (`tracel-llvm-bundler`). That download fails in this container because
  its HTTP client does not trust the session proxy's certificate; Colab has
  ordinary internet access, so the CUDA build is first tried there.
- The search asks the network about one position at a time
  (`NeuralPlayer::evaluate`, a batch of 1). Searching is nearly all of a
  generation: in `checkpoints/search-1` each took about 105 minutes, about
  70 of them self-play at 400 steps, about 32 the gate's 1,000 games with
  search, and about 4 training. A GPU gains little on batches of 1, so the
  searches must batch their evaluations to use it.
- colab-mcp (github.com/googlecolab/colab-mcp) bridges a local agent to a
  Colab tab in the browser and needs the client "running locally on your
  device". This cloud session cannot use it: either the owner runs the
  notebook below, or runs a local agent on their own computer with colab-mcp.
- Colab's T4 runtime is believed to give about 2 CPU cores, and its
  sessions end after some hours or when idle. Both are checked in step 1
  (`nproc`, the session limits of the owner's plan).

## Steps

Each step ends with a measurement or a test; the next starts only after the
owner has seen it.

### 1. A CUDA build option and a device switch

- A cargo feature `cuda` (`ygo-ai`: `cuda = ["neural", "burn/cuda"]`,
  forwarded by `ygo-train`, `ygo-play` and `ygo-cli`), off by default: the
  CPU build, the tests, CI and the WebAssembly game stay as they are.
- `ygo_ai::neural::device(name)` returns the device for `cpu` or `cuda`
  (an error naming the feature when built without it), and a global
  `--device cpu|cuda` flag (default `cpu`) replaces the fixed `cpu()` in
  `train`, `imitate`, self-play and the bots.
- Test (here): the default build is unchanged and `--device cuda` without
  the feature fails with a clear message.
- On Colab: build with `--features cuda`; `nvidia-smi`, `nproc`; train one
  epoch of `ygo imitate` on the same records with `--device cpu` and
  `--device cuda`: the held-out numbers agree to float rounding, and the
  times say what the GPU gains for training.

### 2. Measure where self-play time goes

A counter of time spent in the network against the rest (sampling hidden
cards, encoding, the tree), printed after a self-play generation. With
about 2 cores on Colab the engine side may become the limit once the
network is fast, so this number says how much step 3 can gain before it is
built.

### 3. Batched evaluations in self-play

Each self-play worker plays many games at once. Every game's search runs
until it needs the network, the waiting positions of all its games are
evaluated as one batch, and each search goes on. Each game's search is the
same as today's, so the training data does not change in kind.

- `mcts.rs`: split an iteration into "walk to a leaf" and "back up its
  value", so a search can wait for its evaluation.
- `selfplay.rs`: a driver that keeps G games per worker in flight and
  batches their evaluations (G from a `--batch-games` flag).
- Test (here, on CPU): batched self-play makes the same moves as unbatched
  play for the same seeds.
- The search gate's games (two networks, each searching) get the same
  driver, one batch per network, once self-play works.
- Rejected: virtual-loss batching inside one search. It changes what the
  search plays, so the gate and shipping numbers would no longer measure
  the network alone.

### 4. A Colab notebook

`tools/colab_train.ipynb`: mount Google Drive, clone this branch, install
Rust, build `--release --features cuda`, run `ygo train --device cuda` with
checkpoints written to Drive. After a disconnect the run restarts from the
Drive's `best.bpk`, which every promotion saves. Candidates come back to the
repository only through `tools/ship_check.py` (`--search` for
`search.bpk`); the shipping rules are unchanged.

### 5. The first GPU run

The search-gated settings of `checkpoints/search-1`, with as many games a
generation as an hour of self-play allows on the T4. Report the speed
against this container's (games a second, decisions a second), the gate
results and, if a candidate is promoted, the shipping check.

## Risks

- The CUDA build is untested until step 1 runs on Colab (the LLVM download,
  CUDA libraries in the runtime).
- GPU and CPU round floats differently: a run on the GPU repeats exactly
  only on the GPU. Seeds still fix each run.
- A Colab session can end mid-generation; at most that generation is lost.
- Step 3 is the largest change, and its gain depends on step 2's number.

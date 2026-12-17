# agent.md

Operating instructions for any agent (or human) working in this repo. Read this first.
If anything here conflicts with a live user message, the live message wins, except for the
Git rules in section 2, which are fixed.

---

## 1. What this repo is

A test repo for building **the best NBT library for Minecraft: Bedrock Edition**.

- **Bedrock first.** Bedrock is the primary target, not an afterthought. Java Edition is a
  supported dialect, never the design driver.
- **Performance first.** Speed and memory are the product. Features are built on top of a
  fast core, never at the cost of it.
- **Safety is a dial, not a tax.** The default path is fast and trusts its input. Validation,
  depth/size limits and hostile-input hardening live behind explicit opt-in levels, so a
  server can pick "trusted internal file" or "untrusted upload" and pay only for what it needs.
- **Multi-language.** The core is usable from Rust directly, and from everything else through a
  C ABI and a WASM build. Java is a first-class target, not a "maybe".
- **We test it ourselves.** Correctness and speed claims are proven in this repo against real
  game files and against the existing libraries. No unverified performance claims.

Scope is NBT the format and its Bedrock encodings: disk (little-endian), network
(little-endian + varints), `level.dat` (8-byte header), `.mcstructure`, and LevelDB values.
World/LevelDB database handling, chunk semantics and block-state resolution are layers built
*above* this library, not part of it.

This is a test repo: iterate fast, break things, rewrite freely. Do not spend effort on
changelogs, docs sites, release notes, migration guides or a tidy commit history. This file is
the only documentation that is expected to stay current.

---

## 2. Git rules (fixed — do not deviate)

### 2.1 Commits are signed, always

Every commit that lands on a branch is created **through the GitHub GraphQL API**
(`createCommitOnBranch`), so GitHub signs it. Do not `git commit` + `git push` for real work,
and do not create commits through the REST Git Data API — those are unsigned.

```bash
gh api graphql -f query='
mutation($input: CreateCommitOnBranchInput!) {
  createCommitOnBranch(input: $input) { commit { oid url } }
}' -f input='{ ... }'
```

`fileChanges.additions[].contents` is base64 of the full file content; pass
`expectedHeadOid` so a concurrent push fails loudly instead of being overwritten.

Known exception: the very first commit of an empty repository cannot be made this way — the
mutation requires an existing ref. That one bootstrap commit goes through the REST contents
API and is therefore unsigned; every commit after it is signed. If signing the root commit
ever matters, create the repo with a README first.

### 2.2 Every commit is signed off (`git commit -s` semantics)

The commit body always ends with the trailer block:

```
Signed-off-by: Priyanshu Raj <indpriyanshuraj@gmail.com>

Co-authored-by: Sarvam Agents <330910099+sarvam-agents[bot]@users.noreply.github.com>
Co-authored-by: Priyanshu Raj <243560345+indpriyanshuraj@users.noreply.github.com>
```

`Signed-off-by` means the person named can certify the Developer Certificate of Origin for that
change. Never add a sign-off for someone who did not actually work on the change.

### 2.3 Review trailers

`Reviewed-by:` is optional and is only ever added when a review actually happened and its
suggestions were **accepted and applied**. Forms in use:

```
Reviewed-by: Priyanshu Raj <243560345+indpriyanshuraj@users.noreply.github.com>
Reviewed-by: Sarvam Agents <330910099+sarvam-agents[bot]@users.noreply.github.com>
Reviewed-by: Codex <noreply@openai.com>
```

Never invent a review. A review that was read and rejected gets no trailer — say so in the PR
thread instead.

### 2.4 PR flow

1. Work on a branch, one commit per logical change, all signed + signed off.
2. Open the PR with a short body: what changed, how it was verified (benchmark numbers, test
   names), and anything left undone.
3. **Before merging, stop and check the PR once for a response.** Priyanshu, Codex or another
   agent may have left a review, a suggestion or a comment. Read it, then:
   - accepted and applied → apply it, add the matching `Reviewed-by:` trailer, then merge;
   - rejected → reply with the reason in the thread, no trailer, then merge;
   - no response yet → ask, do not merge silently.
4. Squash-merge into `main` unless there is a reason not to.

---

## 3. Engineering standards

### 3.1 Performance

- Hot path: borrowed, zero-copy, single pass, no allocation for names or strings that are not
  read. A parse that only needs `size` must not build the whole tree.
- Benchmark on real files, with `criterion`, committed as a harness that anyone can re-run.
  Publish throughput (GiB/s) and allocation counts, not adjectives.
- Any change to the hot path comes with before/after numbers in the same PR. A regression
  without a stated trade-off is a bug.
- Know where the time goes: bytes → parse → tree → access. Do not add a stage that copies the
  buffer.

### 3.2 Safety, as an explicit level

Pick the level at the API boundary; the parser never guesses:

| Level | Behaviour |
|---|---|
| `Trusted` | No bounds re-checks beyond memory safety. Fastest. For files we produced or the game produced. |
| `Checked` (default) | Bounds, length and depth limits, allocation caps, UTF-8 handling. No panics on any input. |
| `Strict` | Everything in `Checked`, plus schema expectations, unknown-tag rejection, duplicate-key rejection, exact-consumption enforcement. |

Rules that hold at every level: no panics, no UB, no unbounded allocation from an
attacker-supplied length, and every error carries a byte offset.

### 3.3 Layers

```
core (Rust, no I/O, no FFI)
  ├── encoding: little-endian disk · little-endian varint (network) · big-endian (Java)
  ├── formats: .mcstructure · level.dat · raw NBT · consecutive roots
  └── api: borrowed view (zero-copy) · owned tree · streaming reader/writer
bindings
  ├── c-abi (cdylib + cbindgen header) → C, C++, C#, Go, PHP, Python (ctypes), JVM (FFM)
  ├── wasm (wasm-bindgen) → browser, Node, edge
  └── jni / uniffi → JVM, Kotlin, Swift
```

Bindings are thin: no format logic outside `core`, no owned tree crossing the FFI boundary
unless the caller asked for one. The C ABI is the stable contract; keep it coarse and
byte-oriented so it survives refactors.

### 3.4 Testing

- Round-trip: parse → serialise → byte-identical for every fixture.
- Cross-library: our output must be readable by `amulet-nbt`, `prismarine-nbt` and
  `bedrock-nbt-java`, and their output by us.
- Fuzz: `cargo-fuzz` on every decoder, all three encodings. A panic is a test failure.
- Golden fixtures: real game files, checked in under `fixtures/`, with the source noted.
- Every bug gets a fixture before it gets a fix.

### 3.5 House style

- Rust 2021+, `#![forbid(unsafe_code)]` in `core` unless a measured win justifies an
  `unsafe` block with a `// SAFETY:` comment.
- Public API is documented at the item; internals are not.
- Errors: one enum per layer, `thiserror`, no `anyhow` in the library.
- No dependency is added for something that is under 100 lines to write and on the hot path.

---

## 4. Format facts already verified against real files

Established by parsing the fixtures in this repo (`plains_outpost2.mcstructure`,
`illager_supplypost.mcstructure`, `refinery_exteriorfail.mcstructure`):

- All three are `format_version: 1` (TAG_Int), uncompressed, little-endian.
- Root keys, in order: `format_version`, `size` (list of 3 ints), `structure`, `structure_world_origin`.
- `format_version: 1` stores `structure.block_indices` as a **list of two lists of ints**
  (primary + secondary layer). Version 2 uses int arrays and omits an empty secondary layer.
- `structure.palette.default` holds `block_palette` (list of `{name, states, version}`) and
  `block_position_data` (map from flat block index → `{block_entity_data, tick_queue_data}`).
- Palette `version` is `18168865` (`1.21.60.33`) in all three files.
- `structure.entities` is a list of compounds (`identifier`, `Pos`, `Armor`, …); custom
  namespaces appear in the wild (`redstone:marauder`, `redstone:illager_miner`).
- **Header quirk, confirmed empirically:** these files begin `0a 00 00 03 0e 00 "format_version"`
  with **no endianness/version byte** after the root name — the `0x03` is the TAG_Int tag id of
  the first tag. A reader that unconditionally consumes a 4th "version" byte corrupts the file.
  Detect, never assume: try the plain form first and require exact consumption of the input.
- `.mcstructure` block indices run **z fastest, then y, then x** (ZYX).
  LevelDB subchunks run **y fastest** (XZY) and use packed bit-words, not NBT int arrays.
  Do not share an index-order helper between the two formats.

---

## 5. Don't

- Don't push unsigned commits, and don't amend or force-push `main`.
- Don't merge a PR without the check in 2.4.
- Don't add a `Reviewed-by:` trailer for a review nobody gave.
- Don't trade a hot-path regression for a convenience feature without saying so.
- Don't write docs, changelogs or a release process here.
- Don't `unwrap()` on input-derived data, and don't let an attacker's length field decide an
  allocation.

---

## 6. Current state

**Core language: Rust.** The fastest API here is a borrowed view over the caller's buffer,
and Rust's lifetimes turn "view outlived its buffer" into a compile error — which matters
most at the C ABI, where five language wrappers will hold these handles. Zig was the serious
alternative and stays open: the C ABI is the only contract, so a Zig core can replace this one
without touching a single binding.

**Scope boundary.** This crate is NBT and the NBT-based file layouts: `.mcstructure`,
the `level.dat` header, raw streams, consecutive roots in one buffer. **LevelDB is not here.**
A world/database crate depends on this one, never the reverse. Subchunk decoding (packed
palette indices, XZY order) belongs to that separate crate — it is not NBT, and it must not
share an index-order helper with `.mcstructure`, which runs ZYX.

**Implemented.** `crates/nbt-core`: zero-copy little-endian and big-endian parsing, the
network varint dialect, an arena tree with a single-pass parser, a plain owned tree, a writer
whose output is byte-identical to the input, and a typed `.mcstructure` layer (v1 and v2).
`crates/nbt-cli`: `info`, `dump`, `verify`, `bench`. 48 tests, including a truncation sweep
over every prefix and a zero-allocation assertion on the borrowed path.

Measured on the 84 KB `illager_supplypost` fixture, release build, 13,268 nodes:

| operation | time | note |
|---|---|---|
| read one key | 20 ns | no allocation |
| skip root | 17.8 us | 4.6 GiB/s, proves extent without building |
| parse to arena | 71.4 us | single pass, 1.15 GiB/s |
| parse to arena, warm | 71.3 us | buffers reused |
| write back | 76.4 us | 1.07 GiB/s, byte-identical |
| arena, recursive build | 271 us | O(n x depth): extents rediscovered per level |
| plain owned tree | 446 us | one allocation per node |

Three lessons worth keeping. A recursive walk of a borrowed view is O(n x depth), because each
compound's extent is found by scanning its subtree; the fix is a single pass with an explicit
stack, not a faster scan. A list of scalars must be skipped as one block, not element by
element: that alone took `skip root` from 31 us to 18 us. And node layout dominates: carrying
the key, the entry count and the element count inside the node removes three separate walks
that used to be spread across the reader, the writer and `len()`.

What is left is structural, not micro: 16 bytes per node is the floor for a general tree, and
the fixture's 9,728 block indices cost 4 bytes each in the file but a whole node each in the
arena. A compact typed leaf for int and long lists would take the node count from 13,268 to
roughly 3,540 and the heap from 294 KB to about 90 KB.

**Not yet.** zlib for v2 structures, compact typed leaves for int and long lists, C ABI, WASM,
JNI. LevelDB stays out.

**Building in this environment.** The image ships no Rust toolchain and no C compiler.
`rustc`/`cargo` come from the `esp-rs/rust-build` release tarball (1.100.0-nightly), and
linking runs through a small `cc` shim that drives `ld` directly with crt objects unpacked
from `libc6-dev`, so cargo needs `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER` pointed at
that shim. After that it is plain `cargo test`.

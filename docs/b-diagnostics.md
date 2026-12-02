# B DirectStorage wait diagnostics

This source snapshot is a diagnostic build of the B-Q0 line. It is based on
the local `house-agent-ssd-adaptive-source` snapshot, not the exact source of
the current stable B-SOG executable. The SOG-only `VICTORY_SUBMIT_SPLIT`,
`VICTORY_OFF_LINE`, `VICTORY_GUARD_BATCH` and `VICTORY_ASK_FIRST` switches
are absent here, even if a local launcher lists them. The original stable
executable is kept separately. No game files, saves,
shader caches or prepared asset packs belong in this repository.

Build on Windows with the pinned Rust toolchain and MSVC build tools:

```powershell
cargo build --profile diag -p victory --features diagnostics --locked
```

The executable is `target/diag/victory.exe`. To prepare a Windows package:

```powershell
powershell -File scripts/build-launcher.ps1 -Package -Diagnostics
```

This produces `target/foxhound-b-diagnostics-windows-x64.zip` with the launcher,
diagnostic runtime, licence, and this guide. In the Foxhound launcher's
**Further switches** field, set these lines (the launcher adds `VICTORY_`):

```text
DSTORAGE_LOG=<writable path on the test drive>\dstorage.tsv
DSTORAGE_WAIT_LOG=1
PRESENT_TIMING=1
SLOW_SUBMIT_US=80000
LOG=warn,victory_gpu::host=info,victory_gpu::present_timing=info
```

The launcher clears inherited `VICTORY_*` variables and passes its own switch
set to the runtime. When starting `victory.exe` directly, set the equivalent
full `VICTORY_*` environment variables instead.

The ordinary launch method, save, cache, prepared pack and shader warm should
be the same for the stable B-SOG control and this diagnostic build. Keep their
logs and writable directories separate. `VICTORY_DSTORAGE_WAIT_LOG=1` enables
the extra clocks. The counters are observational; they do not cache, prefetch,
reorder or delay a request intentionally. Because the runtime code differs,
frame-rate differences must not be attributed solely to the counters.

## Trace records

Times ending in `_ms` are Unix epoch milliseconds. Durations ending in `_us`
are microseconds. The first 13 columns of existing `R` records are unchanged.

- `R`: queue lane, sequence, file handle, offset, source and destination
  sizes, options, enqueue/submit/start/done times, result; then enqueue,
  submit and completion frame tokens, `read_us`, `decode_us`,
  `destination_us`, `prepared_us`, `prepared_hit`.
- `S`: status array, sequence, enqueue and write times; then lane, status
  index, enqueue and write frame tokens.
- `P`: status array, write and first-seen times; then status index and seen
  frame token.
- `W`: status array, index, first pending poll, first completed poll,
  elapsed milliseconds, number of pending polls, and frame tokens at the
  first pending and completed polls. A `W` record exists only if the title
  observed a pending status.
- `Q`: lane, first queue-full wait and return times, wait microseconds,
  number of condition-variable wakeups, and frame tokens. This is an actual
  blocking wait inside the DirectStorage queue call.
- `U`: lane, start and end of `Submit`, number of queued commands, time to
  acquire the scheduler lock, total call time and frame tokens.
- `F` maps file handles to paths; `M` reports memory mapping costs.

`W` measures the title's polling span, which includes its `Sleep(1)` calls
and may include work between polls. It is not itself time spent inside a
blocking DirectStorage API. `R` phase times describe worker work: raw reads
write directly into the destination, and zlib/BCPack decoders write into
their output while decoding. Therefore `read_us`, `decode_us` and
`destination_us` are useful substeps but are not independent disk, CPU and
memory costs. `prepared_us` includes the prepared-pack lookup, read and CRC
check, or only lookup cost on a miss. Compare with the end-to-end timestamps.

When `VICTORY_SLOW_SUBMIT_US` is set, the host log also records each CPU
submission exceeding that threshold. Its fields include frame token,
submission number, list count, total, pre-preparation, preparation, flight
settling and post-preparation times. This captures individual slow submits;
the ordinary host report remains a multi-frame average. The switch is off
when unset.

Frame tokens are the count of frames begun by the title when each event was
observed. They connect the trace to the present-timing log; they are not a
promise that a particular request was on that frame's critical path. Pair
`S` with preceding `R` records by `(lane, sequence)`, and pair `P` and `W`
with `S` by `(status array, index)` and time. Always compare the diagnostic
build with an unchanged B run on the same route to measure tracing overhead.

## Validation status

The diagnostic executable, Windows ZIP package, DirectStorage unit tests,
Clippy check and source asset-policy check pass locally. The full inherited
workspace test suite is a non-gating CI diagnostic: three GPU tests also fail
on the unchanged B source on this machine, and several hardware-dependent
shader tests fail here. These failures are outside the changed DirectStorage
and host logging code. The diagnostic build has not yet been compared with B
in an in-game route.

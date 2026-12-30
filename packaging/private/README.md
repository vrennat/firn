# Private preview builds

A batch is the merged commit. The first full native run and Windows cross-build cover all topics at once. A failed check stops packaging. Reproduce the failing test against the previous green input, then isolate the topic on a retained working branch. Re-run a failed step for a device or tooling interruption. For a source correction, retire the batch with the reason and freeze a new commit. A pass cannot be copied to another commit.

## Working directories

Use five already prepared linked worktrees in the same repository. Each needs its own external Cargo target. Run from a worktree root. The primary checkout holds the ignored local configuration and receipts under `.scratch/private-build`. No player profiles or signing settings belong in this repository.

```sh
python3 -B packaging/private/preview.py configure "$main" "$client" "$terrain" "$checks" "$package"
python3 -B packaging/private/preview.py status
python3 -B packaging/private/preview.py take client work/control-change
python3 -B packaging/private/preview.py focus client firn-afterglow
python3 -B packaging/private/preview.py focus client firn-app rhythm::study::descent
```

Keep the paths and Cargo caches. Each take creates a new branch at clean integration HEAD. One waiting batch can use at most the three topic slots. Review each branch and merge it into integration before freezing. Keep both integration and package slots at the tested commit until finish. Workers can prepare the next three topics in parallel.

Focused checks use an isolated profile. On a disk identity permission failure only, a worker can use matching warm artifacts for up to 64 tests. Only the small Afterglow library may be recompiled in local temporary storage then. A skipped preflight always appears in the log and never provides release evidence. A low disk, stale build, zero matches or unexpected probe failure stops the job.

## Manual verification

The package slot must fast-forward to the reviewed integration commit. The gate checks both trees again before packaging. All shell commands below stop on failure. Independent steps can run concurrently within the host's workload budget. Cross and windows share one Cargo cache. Once cross finishes, run win-tests on the Windows host while windows compiles. The Windows playtest can then run in a second isolated profile. Both results are required to package either platform.

```sh
set -e
preview() { python3 -B packaging/private/preview.py "$@"; }
preview freeze
preview run suite
preview run cross
preview run win-tests
preview run windows
preview run mac
preview run review
preview run mac-local
preview run mac-remote
preview run win-remote
preview run pack-win
preview run pack-mac
preview run sign
preview verify
preview finish
```

Use `preview retire 'reason'` for an abandoned batch. A verified batch has a separate proof. `preview verify` with no open batch checks the last proof and both heads. The tool does not install software, publish builds or modify any release refs.

Run `preview soak` manually for an hour of loopback confirmation on the integration commit. It releases the Cargo lock before the long check and records the binary hash and elapsed time. This is distinct from a live Internet trial. The regular suite injects faults into native HTTP/2 sockets and checks retry limits without waiting an hour.

## Device adapters

Local executable adapters in `adapters/` receive `FIRN_BATCH`, `FIRN_EXACT`, `FIRN_COMMIT`, `FIRN_PREVIEW=1` and the package slot's `CARGO_TARGET_DIR`. For the compile, local Mac, packaging and signing steps, set the platform environment and invoke `bash packaging/private/build.sh "$step"`. Use the normal MinGW-w64 notices file and the configured signing identity and notary profile. Keep credentials, machine names and remote session IDs local.

Each adapter exits successfully only after verifying its work. Report a separate `ARTIFACT <absolute path>` line per file under the batch or package target. The last stdout line must be `PASS <step> <full commit>`. Resolve tested inputs with `preview artifact <step> <filename>`. Receipts bind all inputs, artifact hashes, test counts and command output. Rebuilding a prerequisite invalidates its dependents.

* Review records an independent clearance for the exact commit.
* The second Mac runs `shell.sh` with the checked executable, a clean scratch directory and the short commit.
* Run `test-windows.ps1` in separate private directories for `win-tests` (Checks.exe) and `win-remote` (Firn.exe). Supply `$stage`, `$commit`, `$phase` and `$expected` (SHA-256 of that executable). Return the unfiltered test summary once. The gate compares both desktop results to the platform-specific ignored-test inventory.
* Each scenario uses a disposable profile and must reach the final quit frame after recorded skiing, replay and clip export. Keep symbols and signed packages separate from disposable output.

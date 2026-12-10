# Build and acceptance

## Windows package without a local Rust installation

Open the **SOCD Desk Windows** workflow under Actions and run it for the reviewed branch or tag. Download `SOCD-Desk-portable` from the successful run. It contains the versioned Windows x64 ZIP and `SHA256SUMS.txt`. Extract the inner ZIP. `SOCD-Desk-evidence` contains the exact commit, toolchain details, repeat-build hashes, CSV, screenshots, and the attestation status.

The workflow accepts a repository variable `SOCD_RELEASE_URL` for the public HTTPS download page. The About screen offers the Releases button when the build has this address. Validate the page from a session without access to the private repository before distribution.

For a local build, use the Windows x64 MSVC developer prompt and the toolchain pinned in `rust-toolchain.toml`. Run `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --release --locked` and `cargo build --release --locked`. The Windows SDK resource compiler is required for the native executable.

## Distribution and signing

The owner supplies the license, rights holder, public address, source visibility and signing provider. A public source repository can publish the approved archive as a release asset. A private source repository can keep builds in private Actions and publish the approved archive and checksums from a separate public distribution channel. In either case verify the download from an unauthenticated session. The current notice in `LICENSE.txt` records the release terms available in the baseline.

The unsigned package is the default. For Azure, configure the protected `signing` environment, OIDC credentials and the repository variable `SOCD_SIGNING_PROVIDER=azure`. Run the signing workflow on the reviewed tag with the exact successful Windows run ID. It verifies the commit, original hashes, repeated build and test status before extracting the EXE for signing. The smoke job repeats signature verification and launches the signed package on a fresh runner.

For SignPath, use the same successful run and `tools/verified-exe.py` output as the input to an approved SignPath project. The team must configure project access and its signing policy. After signing, verify the signature and timestamp, package the signed executable with `python tools/package.py --signed`, and smoke-test the resulting ZIP on clean Windows. The source checkout is used for documentation and packaging. Authenticode and GitHub artifact attestation are recorded separately.

## Performance and visual acceptance

Run `socd-desk.exe --render-all renders` to export the shared native scene at 100%, 125%, 150% and 200% in both languages. These images contain fixture values. The workflow separately captures foreground windows. Verify narration, keyboard order, actual menus and per-monitor DPI on Windows.

Use the same Windows PC, build, input device, power profile, monitor refresh rate and DPI for repeated comparisons. At 100% and 200%, capture opening the window, changing tabs and repeated WASD. Repeat with Windows animations off. An ETW trace can distinguish actual presented frames from application paint durations. Collect p95/p99 paint durations, p95/p99 presentation intervals and frames exceeding the monitor period. At 60 Hz one presentation interval is about 16.7 ms. The 8 ms target applies to the application's frame work. Measure scene construction, rasterization, and handoff to display separately before changing the renderer.

Run `socd-desk.exe --bench evidence/selftest.csv` with the normal instance closed, the fixture window in the foreground and all movement keys released. Run five times, discard the first 32 cycles of each series and keep at least 1,000 cycles per run. Use separate CSV outputs and run `python tools/summarize.py` for each output placed in `evidence/selftest.csv`. Record p50/p95/p99/p99.9, maximum, and variation between runs. The control and hooked tests use the same physical-event sequence represented by synthetic SendInput stimuli.

The fixture reports callback and delivery percentiles. Use correlated per-event time points to break down additional SendInput and delivery costs. Subtracting separately aggregated p99 values does not attribute time to individual stages. Compare real application diagnostics for Home open, animation, and the tray in a separate run. If using a camera or LDAT, capture physical actuation and screen response on the same display and test workload. Use the same input sequence and controls for a separate SnapKey comparison.

# SOCD Desk

Native Rust application for Windows x64. See [Русский](README-RU.md), [English](README-EN.md) and [release notes](CHANGELOG.md). The keyboard model lives in src/engine.rs and src/runtime.rs. The shared native scene feeds both the foreground window and PNG export.

## Developer tools
Run cargo fmt --check, cargo clippy --locked --all-targets, cargo test --release --locked and cargo build --release --locked in a Windows x64 MSVC developer prompt. CI pins the Rust toolchain and records the image, SDK and compiler versions. UI controls are native owner-drawn HWNDs backed by GDI+. Export the deterministic RU/EN design states with socd-desk.exe --render-all renders. They contain fixture values. The workflow separately captures a live window.

Run socd-desk.exe --selftest evidence/selftest.csv on an isolated interactive desktop, with the normal app closed and the movement keys released. Keep the fixture in the foreground. Then run python tools/summarize.py. Each retained scenario has 1,000 trials after 32 warm-up trials. Timing starts immediately before a tagged SendInput call and ends at the last expected window message. The hook duration is sampled separately. WTS notifications are simulated. Physical keystrokes, actual session locking and game-to-photon timing need hardware and a real desktop.

To sign a tagged release, configure a protected GitHub environment named signing with an Azure federated credential and the six secrets named in sign.yml. Run the signing workflow on the reviewed tag. The job checks Authenticode, packages the signed file, and requests GitHub artifact attestation. Verify with gh attestation verify FILE --repo Nacebara/socd-desk. Signed builds require an enrolled publisher and a repository plan supporting attestations. No cloud credentials are used by the desktop application.

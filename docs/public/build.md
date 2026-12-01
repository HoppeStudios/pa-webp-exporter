# Build the Windows application

The verified build uses Rust 1.100, the x86_64-pc-windows-gnullvm target, and LLVM-MinGW 20261117 UCRT x86_64. A GNU-host Rust toolchain supplies its bundled GCC linker for host build scripts. Tools are development dependencies; they are not shipped.

1. Install Rust and add the `x86_64-pc-windows-gnullvm` target to the `stable-x86_64-pc-windows-gnu` toolchain.
2. Obtain LLVM-MinGW from its official releases. Put the `llvm-mingw-20261117-ucrt-x86_64` directory inside `.tools/` in this checkout. The originally verified archive SHA-256 is `4d002e330a0f703625aa5ccbc37e96f8f824413e163bfc7336774aabd2c3a412`.
3. Run `powershell -NoProfile -File scripts/build-rust.ps1 -Test` for development checks.
4. Run `powershell -NoProfile -File scripts/build-rust.ps1` for the stripped release build.

The output is `rust/target/x86_64-pc-windows-gnullvm/release/pa-webp-exporter.exe`. Release uses thin LTO, one codegen unit, panic abort and static C runtime. GPU drivers and standard Windows system DLLs remain platform requirements.

`scripts/rust_licenses.py` regenerates embedded dependency notices when dependency inputs change. `scripts/make_icon.py` optionally regenerates code-defined icon assets and requires Pillow. Native local publish/install scripts preserve versioned manifests and previous executables; running the EXE directly does not require those scripts.

The checked-in Cargo.lock should be used with `--locked`. The MSVC toolchain is not part of the recorded verification; a successful build with another toolchain is a separate acceptance result.

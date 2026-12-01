param([switch]$Test)
$ErrorActionPreference='Stop'
$projectRoot=Split-Path $PSScriptRoot -Parent
$toolRoot=Join-Path $projectRoot '.tools\llvm-mingw-20261117-ucrt-x86_64\bin'
if(-not (Test-Path -LiteralPath (Join-Path $toolRoot 'clang.exe'))){throw 'Install the verified llvm-mingw toolchain under .tools first.'}
$env:PATH=$toolRoot+';'+$env:PATH
$env:CC_x86_64_pc_windows_gnu=Join-Path $toolRoot 'x86_64-w64-mingw32-clang.exe'
$env:AR_x86_64_pc_windows_gnu=Join-Path $toolRoot 'llvm-ar.exe'
$env:CC_x86_64_pc_windows_gnullvm=$env:CC_x86_64_pc_windows_gnu
$env:AR_x86_64_pc_windows_gnullvm=$env:AR_x86_64_pc_windows_gnu
$env:WINDRES=Join-Path $toolRoot 'llvm-windres.exe'
$env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=Join-Path $env:USERPROFILE '.rustup\toolchains\stable-x86_64-pc-windows-gnu\lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained\x86_64-w64-mingw32-gcc.exe'
$env:CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER=$env:CC_x86_64_pc_windows_gnu
$env:CARGO_BUILD_JOBS='4'
$env:RUSTFLAGS='-C target-feature=+crt-static -C link-arg=-static'
Push-Location (Join-Path $projectRoot 'rust')
try {
    if($Test){cargo +stable-x86_64-pc-windows-gnu test --target x86_64-pc-windows-gnullvm --locked}
    else {cargo +stable-x86_64-pc-windows-gnu build --release --target x86_64-pc-windows-gnullvm --locked}
    if($LASTEXITCODE){throw 'Rust build/check failed'}
} finally {Pop-Location}

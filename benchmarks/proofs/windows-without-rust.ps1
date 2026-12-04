# Installed-package proofs run as a consumer without Rust would: only Node and
# System32 on PATH, and no Rust or Cargo settings from the build steps.
$nodeDirectory = Split-Path -Parent (Get-Command node.exe).Source
$env:PATH = "$nodeDirectory;$env:SystemRoot\System32"
foreach ($name in @('CARGO_HOME', 'RUSTUP_HOME', 'CARGO_TARGET_DIR', 'RUSTC_WRAPPER', 'CARGO_BUILD_RUSTC', 'RUSTFLAGS', 'CARGO_ENCODED_RUSTFLAGS', 'RUSTUP_TOOLCHAIN')) {
  Remove-Item "Env:$name" -ErrorAction SilentlyContinue
}

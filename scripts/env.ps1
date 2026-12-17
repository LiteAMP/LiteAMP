# Use an optional workspace-local Rust toolchain without altering the global PATH.
$tools = Join-Path (Split-Path $PSScriptRoot -Parent) '.tools'
if (Test-Path -LiteralPath "$tools\cargo\bin\cargo.exe") {
    $env:CARGO_HOME = "$tools\cargo"
    $env:RUSTUP_HOME = "$tools\rustup"
    if (($env:Path -split ';') -notcontains "$env:CARGO_HOME\bin") {
        $env:Path = "$env:CARGO_HOME\bin;$env:Path"
    }
}

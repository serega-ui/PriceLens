$cargoHome = Join-Path $PSScriptRoot 'target\cargo'
$rustupHome = Join-Path $PSScriptRoot 'target\rustup'
$bin = Join-Path $cargoHome 'bin'

if ((Test-Path "$bin\rustup.exe") -and (Test-Path "$bin\cargo.exe") -and
    (Test-Path "$rustupHome\toolchains\1.90.0-x86_64-pc-windows-gnu\bin\rustc.exe")) {
    $env:CARGO_HOME = $cargoHome
    $env:RUSTUP_HOME = $rustupHome
    if (($env:Path -split ';')[0] -ne $bin) {
        $env:Path = "$bin;$env:Path"
    }
} elseif (!(Get-Command rustup.exe -ErrorAction SilentlyContinue) -or
          !(Get-Command cargo.exe -ErrorAction SilentlyContinue)) {
    throw 'Install rustup from https://rustup.rs/ and reopen PowerShell.'
}

$env:RUSTFLAGS = '-C link-self-contained=yes'

# The installer and the recognition suite must use the same release configuration.
$priceLensToolchain = '+1.90.0-x86_64-pc-windows-gnu'
$bundledRelease = @('--locked', '--release', '--target', 'x86_64-pc-windows-gnu',
                    '--target-dir', 'target', '--features', 'bundled-ocr')

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
Push-Location $PSScriptRoot
try {
    . .\use-rust.ps1
    . .\setup-ocr.ps1
    Get-VerifiedFile 'https://raw.githubusercontent.com/tesseract-ocr/tesseract/5.2.0/LICENSE' 'target/tesseract-license.txt' 'CFC7749B96F63BD31C3C42B5C471BF756814053E847C10F3EB003417BC523D30'
    Get-VerifiedFile 'https://raw.githubusercontent.com/DanBloomberg/leptonica/1.82.0/leptonica-license.txt' 'target/leptonica-license.txt' '87829ABB5BBB00B55A107365DA89E9A33F86C4250169E5A1E5588505BE7D5806'

    Get-VerifiedFile 'https://github.com/jrsoftware/issrc/releases/download/is-6_7_4/innosetup-6.7.4.exe' 'target/innosetup-6.7.4.exe' 'A549929319F9120716677C685535CA4671E4B937B5FDC87E2585F32D8EB30E8C'
    $inno = Start-Process target\innosetup-6.7.4.exe -Wait -PassThru -WindowStyle Hidden -ArgumentList (
        '/PORTABLE=1 /CURRENTUSER /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /DIR="{0}\target\inno6"' -f $PSScriptRoot
    )
    if ($inno.ExitCode) { throw "Inno Setup extraction failed ($($inno.ExitCode))" }

    $metadata = cargo $priceLensToolchain metadata --locked --format-version 1 --no-deps | ConvertFrom-Json
    if ($LASTEXITCODE) { throw 'Cargo metadata failed' }
    $version = ($metadata.packages | Where-Object name -eq 'pricelens').version
    cargo $priceLensToolchain build @bundledRelease --bin pricelens
    if ($LASTEXITCODE) { throw 'Release build failed' }
    & .\target\inno6\ISCC.exe /Qp "/DAppVersion=$version" .\installer\PriceLens.iss
    if ($LASTEXITCODE) { throw 'Inno Setup compilation failed' }
    $asset = "PriceLens-$version-x64-Setup.exe"
    $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath "dist\$asset").Hash.ToLowerInvariant()
    "$hash  $asset" | Set-Content -Encoding ascii -LiteralPath dist\SHA256SUMS.txt
    Write-Output "$hash  $asset"
} finally {
    Pop-Location
}

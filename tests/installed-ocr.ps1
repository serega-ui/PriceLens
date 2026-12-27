# Run the existing recognition suite against the installed files from an unrelated directory.
param([string]$InstallDir = "$env:LOCALAPPDATA\Programs\PriceLens")
$ErrorActionPreference = 'Stop'
$work = $null
$ocr = (Resolve-Path -LiteralPath "$InstallDir\ocr").Path
Push-Location "$PSScriptRoot\.."
try {
    . .\use-rust.ps1
    $suite = cargo $priceLensToolchain test @bundledRelease --test recognition --no-run --message-format=json |
        ForEach-Object { $_ | ConvertFrom-Json } |
        Where-Object { $_.target.name -eq 'recognition' -and $_.executable }
    if ($LASTEXITCODE -or !$suite) { throw 'Recognition test build failed' }

    $target = (Resolve-Path -LiteralPath 'target').Path
    $work = New-Item -ItemType Directory -Path "$target\Проверка OCR $([guid]::NewGuid())"
    Copy-Item -LiteralPath $suite.executable -Destination "$work\recognition.exe"
    $null = New-Item -ItemType Directory -Path "$work\ocr"
    foreach ($file in 'tesseract50.dll', 'leptonica-1.82.0.dll', 'eng.traineddata', 'rus.traineddata') {
        Copy-Item -LiteralPath "$ocr\$file" -Destination "$work\ocr"
    }
    & "$work\recognition.exe"
    if ($LASTEXITCODE) { throw 'Installed OCR failed' }
} finally {
    Pop-Location
    if ($work -and $work.Parent.FullName -eq $target) {
        Remove-Item -LiteralPath $work.FullName -Recurse -Force
    }
}

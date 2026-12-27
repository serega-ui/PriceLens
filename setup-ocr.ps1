$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
New-Item -ItemType Directory -Force target | Out-Null

function Get-VerifiedFile($Url, $Path, $Hash) {
    if (!(Test-Path $Path) -or (Get-FileHash $Path).Hash -ne $Hash) {
        Invoke-WebRequest -UseBasicParsing -Uri $Url -OutFile $Path
    }
    if ((Get-FileHash $Path).Hash -ne $Hash) {
        throw "SHA-256 mismatch for $Path"
    }
}

Get-VerifiedFile 'https://api.nuget.org/v3-flatcontainer/tesseract/5.2.0/tesseract.5.2.0.nupkg' 'target/tess.zip' '202D82FC7C7D8384DF7DA57206D5E1F456CCDABD648C46E67CDFAA3A911D4795'
$models = 'https://raw.githubusercontent.com/tesseract-ocr/tessdata_fast/87416418657359cb625c412a48b6e1d6d41c29bd'
Get-VerifiedFile "$models/eng.traineddata" 'target/eng.traineddata' '7D4322BD2A7749724879683FC3912CB542F19906C83BCC1A52132556427170B2'
Get-VerifiedFile "$models/rus.traineddata" 'target/rus.traineddata' 'E16E5E036CCE1D9EC2B00063CF8B54472625B9E14D893A169E2B0DEDEB4DF225'
Expand-Archive -LiteralPath target/tess.zip -DestinationPath target/tess -Force

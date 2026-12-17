# Describes an installer in a signed update.json. The app only installs what the matching key has signed.
param(
    [Parameter(Mandatory)][string]$Setup,
    [Parameter(Mandatory)][string]$Version,
    [Parameter(Mandatory)][string]$To,
    [string]$Key = "$HOME\.eternal-voice\release.key"
)
$ErrorActionPreference = 'Stop'

function Hex([byte[]]$bytes) { -join ($bytes | ForEach-Object { $_.ToString('x2') }) }

$private = [Security.Cryptography.CngKey]::Import([IO.File]::ReadAllBytes($Key), [Security.Cryptography.CngKeyBlobFormat]::EccPrivateBlob)
$signer = New-Object Security.Cryptography.ECDsaCng($private)
$signer.HashAlgorithm = [Security.Cryptography.CngAlgorithm]::Sha256

$size = (Get-Item -LiteralPath $Setup).Length
$sha256 = (Get-FileHash -LiteralPath $Setup -Algorithm SHA256).Hash.ToLower()
$signature = Hex $signer.SignData([Text.Encoding]::ASCII.GetBytes("eternal-voice $Version $size $sha256"))
$json = [ordered]@{ version = $Version; size = $size; sha256 = $sha256; signature = $signature } | ConvertTo-Json
[IO.File]::WriteAllText($To, $json)

# The public half, to compare with the one in src/update.rs.
Hex $private.Export([Security.Cryptography.CngKeyBlobFormat]::EccPublicBlob)[8..71]

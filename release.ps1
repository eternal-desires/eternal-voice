# Publishes the version in Cargo.toml. Installed copies pick it up by themselves within a day.
#
#   1. Raise the version in Cargo.toml and describe what's new in CHANGELOG.md.
#   2. Commit.
#   3. Run this. -DryRun does everything except publishing.
#
# It needs the GitHub CLI, signed in, and the release key in %USERPROFILE%\.eternal-voice\release.key.
param([switch]$DryRun)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

$repo = 'eternal-desires/eternal-voice'
$setup = 'dist\EternalVoice-Setup.exe'
$about = 'dist\update.json'
$licences = 'dist\THIRD-PARTY-LICENSES.txt'

function Invoke-Tool {
    $tool, $rest = $args
    & $tool @rest
    if ($LASTEXITCODE -ne 0) { throw "$tool $rest failed" }
}

$version = [regex]::Match([IO.File]::ReadAllText("$PSScriptRoot\Cargo.toml"), '(?m)^version = "([^"]+)"').Groups[1].Value
$changes = [IO.File]::ReadAllText("$PSScriptRoot\CHANGELOG.md") -replace "`r", ''
$notes = [regex]::Match($changes, "(?ms)^## $([regex]::Escape($version))\n(.*?)(?=^## |\z)").Groups[1].Value.Trim()
if (-not $notes) { throw "CHANGELOG.md says nothing about version $version" }
if (git status --porcelain) { throw 'There are changes that are not committed' }
$published = gh release list --repo $repo --limit 100 --json tagName --jq '.[].tagName'
if ($published -contains "v$version") { throw "Version $version is out already. Raise it in Cargo.toml" }

# Rust puts the paths of source files into the exe. Nobody needs to know what this PC's folders are called.
$env:CARGO_ENCODED_RUSTFLAGS = @(
    '-C', 'target-feature=+crt-static'
    '--remap-path-prefix', "$HOME\.cargo=cargo"
    '--remap-path-prefix', "$HOME\.rustup=rustup"
    '--remap-path-prefix', "$PSScriptRoot=."
) -join [char]0x1F
Invoke-Tool cargo build --release --locked
Invoke-Tool cargo test --release --locked

New-Item -ItemType Directory -Force dist | Out-Null
Copy-Item target\release\eternal-voice.exe $setup -Force
$bytes = [IO.File]::ReadAllBytes("$PSScriptRoot\$setup")
foreach ($encoding in [Text.Encoding]::GetEncoding(28591), [Text.Encoding]::Unicode) {
    if ($encoding.GetString($bytes) -match "\\Users\\|$([regex]::Escape($env:USERNAME))\\") { throw "$setup contains private paths" }
}

# Antivirus programs distrust new, unsigned programs, and sometimes take one for malware by mistake.
$defender = Get-ChildItem "$env:ProgramData\Microsoft\Windows Defender\Platform\*\MpCmdRun.exe" | Sort-Object FullName | Select-Object -Last 1
$scan = & $defender.FullName -Scan -ScanType 3 -File "$PSScriptRoot\$setup" -DisableRemediation | Out-String
if ($scan -notmatch 'found no threats') { throw "Windows Defender doesn't like ${setup}:`n$scan" }

$public = & tools\sign.ps1 -Setup $setup -Version $version -To "$PSScriptRoot\$about"
if (-not (Select-String -Path src\update.rs -SimpleMatch "const KEY: &str = `"$public`"" -Quiet)) { throw 'The release key is not the one that the app trusts' }
& tools\licences.ps1 -To "$PSScriptRoot\$licences"

"Version $version, $([math]::Round($bytes.Length / 1MB, 1)) MB"
if ($DryRun) { 'Nothing was published.'; return }

Invoke-Tool git push origin HEAD:main
$file = New-TemporaryFile
[IO.File]::WriteAllText($file, $notes)
Invoke-Tool gh release create "v$version" $setup $about $licences --repo $repo --target (git rev-parse HEAD) --title "Eternal Voice $version" --notes-file $file
Remove-Item $file
Invoke-Tool git fetch --tags --quiet

# See it the way the app does.
$live = Invoke-WebRequest "https://github.com/$repo/releases/latest/download/update.json" -UseBasicParsing
$text = if ($live.Content -is [byte[]]) { [Text.Encoding]::UTF8.GetString($live.Content) } else { $live.Content }
if (($text | ConvertFrom-Json).version -ne $version) { throw 'GitHub still offers another version as the newest one' }
"Published: https://github.com/$repo/releases/tag/v$version"

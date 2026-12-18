# Collects the licences of all the libraries that end up in the exe.
param([Parameter(Mandatory)][string]$To)
$ErrorActionPreference = 'Stop'

$target = 'x86_64-pc-windows-msvc'
$used = cargo tree --locked --edges normal --target $target --prefix none --format '{p}' | ForEach-Object { ($_ -split ' ')[0..1] -join ' ' } | Sort-Object -Unique
$packages = (cargo metadata --locked --format-version 1 --filter-platform $target | Out-String | ConvertFrom-Json).packages |
    Where-Object { $_.name -ne 'eternal-voice' -and $used -contains "$($_.name) v$($_.version)" } | Sort-Object name

# Many libraries share the same text, so print each one once.
$texts = [ordered]@{}
foreach ($p in $packages) {
    $name = "$($p.name) $($p.version) ($($p.license), $($p.repository))"
    $files = @(Get-ChildItem (Split-Path $p.manifest_path) -File | Where-Object Name -match '^(licen[cs]e|copying|copyright|notice|unlicense)')
    $found = @($files | ForEach-Object { [IO.File]::ReadAllText($_.FullName).Replace("`r", '').Trim() })
    if (-not $found) { $found = @("The package has no licence file. See its repository.") }
    foreach ($text in $found) {
        if (-not $texts.Contains($text)) { $texts[$text] = New-Object Collections.Generic.List[string] }
        $texts[$text].Add($name)
    }
}
$out = New-Object Text.StringBuilder
[void]$out.AppendLine("Eternal Voice contains these libraries. Their source code is at the addresses given here.`n")
foreach ($text in $texts.Keys) { [void]$out.AppendLine(('=' * 80) + "`n" + ($texts[$text] -join "`n") + "`n" + ('-' * 80) + "`n$text`n") }
[IO.File]::WriteAllText($To, $out.ToString().Replace("`r", ''))
"$(@($packages).Count) libraries, $($texts.Count) licence texts"

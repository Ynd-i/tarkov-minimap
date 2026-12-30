param([Parameter(Mandatory=$true)][ValidatePattern('^[a-z0-9-]+$')][string]$Batch)
$ErrorActionPreference='Stop'
$root=$PSScriptRoot
if ($env:OS -ne 'Windows_NT' -or (Split-Path -Parent $root) -ne $env:TEMP.TrimEnd('\') -or
    (Split-Path -Leaf $root) -notmatch '^MM-Rust-D2D-[a-z0-9-]+$' -or $root -match '\s') {
    throw 'Use an isolated, space-free MM-Rust-D2D-* folder directly under TEMP on Windows'
}
$from=Join-Path $root 'runs'
$to=Join-Path $root "$Batch-output"
if((Test-Path -LiteralPath $to) -or (Test-Path -LiteralPath "$to.zip")){throw 'Duplicate results'}
$trials = @(Get-ChildItem -LiteralPath $from -Directory | Where-Object { $_.Name -match "^$Batch-\d+-(rust|electron)$" })
if (-not $trials.Count) { throw "No trials for $Batch" }
foreach ($r in $trials) {
    if (-not (Test-Path -LiteralPath "$($r.FullName)\trial.json")) { throw "Unfinished trial $($r.Name)" }
}
[void][IO.Directory]::CreateDirectory($to)
Copy-Item -LiteralPath "$root\fingerprints.txt" -Destination $to
foreach($r in $trials){
    $dest=Join-Path $to $r.Name
    [void][IO.Directory]::CreateDirectory($dest)
    Get-ChildItem -LiteralPath $r.FullName -File | Where-Object {$_.Name -match '^(events\.tsv|processes\.csv|system\.csv|gpu\.csv|sampler-log\.txt|static\.png|pan\.png|move\.png|engine\.json|pan-state\.json|move-state\.json|end\.json|timing\.csv|trial\.json)$'} | Copy-Item -Destination $dest
}
Set-Location -LiteralPath $root
tar.exe -acf "$Batch-output.zip" "$Batch-output"
if($LASTEXITCODE){throw 'Could not pack measurements'}
(Get-FileHash -LiteralPath "$Batch-output.zip").Hash

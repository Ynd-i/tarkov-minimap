param(
  [Parameter(Mandatory=$true)][ValidatePattern('^[a-z0-9-]+$')][string]$Batch,
  [ValidateSet('pilot','measured')][string]$Mode='pilot',
  [ValidateRange(1,8)][int]$Rounds=1,
  [ValidateSet('rust','electron','both','reverse')][string]$Order='both'
)
$ErrorActionPreference='Stop'
$Mode = $Mode.ToLowerInvariant()
$Order = $Order.ToLowerInvariant()
$root=$PSScriptRoot
if ($env:OS -ne 'Windows_NT' -or (Split-Path -Parent $root) -ne $env:TEMP.TrimEnd('\') -or
    (Split-Path -Leaf $root) -notmatch '^MM-Rust-D2D-[a-z0-9-]+$' -or $root -match '\s') {
    throw 'Use an isolated, space-free MM-Rust-D2D-* folder directly under TEMP on Windows'
}
Set-Location -LiteralPath $root
$inputs = @{}
foreach ($line in Get-Content -LiteralPath "$root\fingerprints.txt") {
    if ($line -notmatch '^([0-9a-f]{64})  ((?:mapdata/(?:svg/)?)?[a-z0-9_-]+\.[a-z0-9]+)$') {
        throw 'Invalid input fingerprint'
    }
    $name = $Matches[2]
    $inputs[$name] = $Matches[1]
    if ((Get-FileHash -LiteralPath (Join-Path $root $name)).Hash -ne $inputs[$name]) {
        throw "Changed kit input $name"
    }
}
$mapFiles = @($inputs.Keys | Where-Object { $_ -like 'mapdata/*' })
if ($mapFiles.Count -ne 13) { throw 'Incomplete map cache' }
foreach ($name in 'tarkov-minimap.exe','sampler.exe','poses.tsv','bench-entry.cjs','run.ps1','collect.ps1') {
    if (-not $inputs.ContainsKey($name)) { throw "Missing fingerprint for $name" }
}
$runtime=Join-Path $root 'runtime\Tarkov Minimap 0.1.8'
$app=Join-Path $runtime 'resources\app'
$results=Join-Path $root 'runs'
$utf8=New-Object System.Text.UTF8Encoding($false)
function Write-FixtureText([string]$File, [string]$Value) {
    [IO.File]::WriteAllText($File,$Value,$utf8)
}
function New-TestFolder([string]$Folder) {
    [void][IO.Directory]::CreateDirectory($Folder)
}
function Get-TestTime([datetime]$When) { $When.ToString('yyyy-MM-dd HH:mm:ss.fff',[Globalization.CultureInfo]::InvariantCulture) }
function Prepare-Electron {
    $sources=@{
        'main.js'='86748ecab6d9fbd18bfaab776f0d53fdacafc27aebae070b9e9b8c0be258ea5f'
        'renderer\mapview.js'='e3247b35dac012723880235c968b94d55b1e170901179b77e991648d05ecd78a'
        'renderer\app.js'='f19102a056ca95ffe34b8f8b6cb7109ef9dcb0bff2046d1b1991e807ffd88c7f'
        'renderer\zoom.js'='0717e82d7d776b5a166b41c15f0e19147b0a0dac7df75f019c732126c4726510'
        'renderer\index.html'='ec1602a9fe6474405ba721025caa074d934cf6eada3dda21abde4de37269b9a0'
        'renderer\style.css'='ca260dd017bbc8f0a9b4b64ff4ef87a8189924ee43646baddf5973a6f73c2594'
        'src\controls.js'='afc9a754c745e9debbb62e27b4bd0ce91791ce198233c9191fa0a5b4d8467884'
        'src\motion.js'='3318988baff2eeeec90ddc69471551cd1eb075b966bb616d55424199fc17dba9'
        'src\settings.js'='b49367e6f2213fdb7d1844c2bd7830b3a6d71f7754d0ebb1bde7d89137bf2123'
        'src\low-prop.js'='1eda0c8216807225e08c6b3298108acb7567be21fa0c96f63ba02b7fee4a08e4'
        'src\map-geometry.js'='404d2b8a3f301d4404087864eb7061f153eabbcaedd1db95790dc49396a86352'
        'src\overhead.js'='7aea863ed7f19f83740cb955a987399208bbf5e2c89960a473b8f146a52c13d1'
        'src\wall-assist.js'='487b9f4155b2b0d01737344e4887a63b597614f4cdf46bd822e643b72899f6bc'
    }
    foreach ($source in $sources.Keys) {
        if((Get-FileHash -LiteralPath (Join-Path $app $source)).Hash -ne $sources[$source]) {
            throw "Unexpected 0.1.8 source $source"
        }
    }
    $pkg=Get-Content -LiteralPath "$app\package.json" -Raw | ConvertFrom-Json
    if ($pkg.version -ne '0.1.8') {throw 'Expected the 0.1.8 Electron client'}
    Copy-Item -LiteralPath "$root\bench-entry.cjs" -Destination "$app\bench-entry.cjs"
    $pkg.main='bench-entry.cjs'
    Write-FixtureText "$app\package.json" ($pkg | ConvertTo-Json -Depth 16)
}
function New-MapFixture([string]$dir) {
    New-TestFolder "$dir\data\mapdata\svg"
    New-TestFolder "$dir\screens"
    New-TestFolder "$dir\logs\log_2026.12.30_10-15-00"
    foreach ($file in $mapFiles) {
        Copy-Item -LiteralPath (Join-Path $root $file) -Destination (Join-Path "$dir\data" $file)
    }
    Get-ChildItem -LiteralPath "$dir\data\mapdata\svg" -File | ForEach-Object {$_.LastWriteTime=[DateTime]::Now}
    $t=[DateTime]::Now.AddSeconds(-215)
    $log=@(
        "$(Get-TestTime $t.AddSeconds(-5))|1|Info|application|Session mode: Regular"
        "$(Get-TestTime $t.AddMilliseconds(-4200))|1|Info|application|CompleteSelectedProfile ProfileId: 990022bb00ff11223344aacc"
        "$(Get-TestTime $t.AddSeconds(-2))|1|Info|application|scene preset path: maps/customs_preset.bundle"
        "$(Get-TestTime $t.AddSeconds(-1))|1|Info|application|TRACE-NetworkGameCreate Location: bigmap Profileid: 990022bb00ff11223344aacc"
        "$(Get-TestTime $t)|1|Info|application|GameStarted:1"
        ''
    )
    Write-FixtureText "$dir\logs\log_2026.12.30_10-15-00\fixture application.log" ($log -join [Environment]::NewLine)
    Write-FixtureText "$dir\data\settings.json" '{"language":"en","locked":true,"compact":true,"opacity":0.92,"alwaysOnTop":true,"exitRead":false,"raidViewV":2,"autoShot":false,"indoorZoom":false}'
    Write-FixtureText "$dir\screens\2026-12-30[10-15]_180, 4, -40_0, 0.258819, 0, 0.965926_0.png" ''
}
function Invoke-MapTrial([string]$variant,[int]$n) {
    $id="$Batch-$n-$variant"
    $dir=Join-Path $results $id
    if(Test-Path -LiteralPath $dir){throw "Already exists: $id"}
    New-MapFixture $dir
    $options=@("--bench-dir=$dir","--bench-mode=$Mode","--user-data=$dir\data",
        "--logs-dir=$dir\logs","--screens-dir=$dir\screens",'--test-size=340x372','--no-refresh')
    if($variant -eq 'rust'){
        $exe="$root\tarkov-minimap.exe"
    }else{
        Write-FixtureText "$dir\hold.js" 'await new Promise(resolve=>{window.__releaseBenchmark=resolve;});return true;'
        $exe="$runtime\Tarkov Minimap.exe"
        $options+=@("--user-data-dir=$dir\data","--test-shot=$dir\finish.png","--test-script=$dir\hold.js",
          '--test-wait=100','--disable-background-networking','--force-device-scale-factor=1')
    }
    $program=Start-Process -FilePath $exe -WorkingDirectory $root -ArgumentList $options -PassThru -RedirectStandardOutput "$dir\stdout.txt" -RedirectStandardError "$dir\stderr.txt"
    [void]$program.Handle
    $meter=Start-Process -FilePath "$root\sampler.exe" -WorkingDirectory $root -ArgumentList $program.Id,$dir -WindowStyle Hidden -PassThru
    [void]$meter.Handle
    Write-Output "start $id pid=$($program.Id) sampler=$($meter.Id)"
    if(-not $program.WaitForExit(165000)){
        if ($program.Path -eq $exe) {$program.Kill()}
        throw "Timed out: $id"
    }
    if(-not $meter.WaitForExit(12000)){throw "sampler still active: $id"}
    $program.WaitForExit()
    $meter.WaitForExit()
    $code=$program.ExitCode
    $logged=Get-Content -LiteralPath "$dir\sampler-log.txt" -Tail 1 -ErrorAction SilentlyContinue
    $cleanExit=($logged -eq "root=$($program.Id) exit=0")
    if ($null -eq $code -and $cleanExit) { $code=0 }
    $meterCode=$meter.ExitCode
    Write-Output "end $id app=$code sampler=$meterCode"
    if(-not $cleanExit -or $code -ne 0 -or $meterCode -ne 0){
        Get-ChildItem -LiteralPath $dir -File -Filter '*error.txt' | ForEach-Object{Get-Content -LiteralPath $_.FullName -Tail 6}
        Get-Content -LiteralPath "$dir\stderr.txt" -Tail 6
        throw "Trial failed: $id ($logged)"
    }
    $events=Get-Content -LiteralPath "$dir\events.tsv"
    if($events[-1] -notmatch '\sdone\sok'){throw "Unfinished run: $id"}
    $trial=[ordered]@{
        name=$id; mode=$Mode; appExit=$code; samplerExit=$meterCode; reference='c93187d'
        kit=(Get-FileHash -LiteralPath "$root\fingerprints.txt").Hash
    }
    Write-FixtureText "$dir\trial.json" ($trial | ConvertTo-Json)
    $events | Where-Object {$_ -match 'adapter|pan-end|move-end|tray-end'}
    Start-Sleep -Seconds 2
}
New-TestFolder $results
if($Order -ne 'rust'){Prepare-Electron}
$variants=switch($Order){'both'{'rust';'electron'} 'reverse'{'electron';'rust'} default{$Order}}
for($n=1;$n -le $Rounds;$n++){
  foreach($v in $variants){Invoke-MapTrial $v $n}
}

# Invoked with -Walkthrough by Test-NativeWindow.ps1. Use the same synthetic
# log and public map cache, with fresh settings and no live input or network.
param(
    [Parameter(Mandatory=$true)][string]$Client,
    [Parameter(Mandatory=$true)][string]$Fixture
)
$ErrorActionPreference='Stop'
$root=(Resolve-Path -LiteralPath $Fixture).Path
if ((Split-Path -Parent $root) -ne $env:TEMP.TrimEnd('\') -or
    (Split-Path -Leaf $root) -notmatch '^mm-window-[a-f0-9]{32}$') {throw 'Expected synthetic window fixture'}
$dir=Join-Path $root 'ui'
New-Item -ItemType Directory -Path "$dir\data" | Out-Null
Copy-Item -Recurse -LiteralPath "$root\data\mapdata" -Destination "$dir\data"
# Follow, rotation and dragging need the close raid view.
[IO.File]::WriteAllText("$dir\data\settings.json",'{"language":"en","exitRead":false,"zoomOnStart":true}')
$steps=@'
[
  {"type":"capture","name":"opening"},
  {"type":"click","x":40,"y":22},
  {"type":"capture","name":"menu"},
  {"type":"key","vk":27},
  {"type":"click","x":318,"y":87},
  {"type":"capture","name":"preferences"},
  {"type":"click","x":310,"y":93},
  {"type":"capture","name":"overview"},
  {"type":"key","vk":187},
  {"type":"capture","name":"panelZoom"},
  {"type":"key","vk":189},
  {"type":"click","x":70,"y":123},
  {"type":"key","vk":187},
  {"type":"capture","name":"manual"},
  {"type":"click","x":318,"y":87},
  {"type":"click","x":70,"y":123},
  {"type":"capture","name":"fitted"},
  {"type":"click","x":318,"y":87},
  {"type":"click","x":310,"y":93},
  {"type":"key","vk":27},
  {"type":"key","vk":13},
  {"type":"key","vk":39},
  {"type":"capture","name":"mapOptions"},
  {"type":"key","vk":39},
  {"type":"capture","name":"settings"},
  {"type":"key","vk":9,"ctrl":true},
  {"type":"click","x":120,"y":145},
  {"type":"wheel","x":200,"y":158,"delta":450},
  {"type":"capture","name":"facing"},
  {"type":"key","vk":27},
  {"type":"command","name":"questActive","args":["5b4795fb86f7745876267770",true]},
  {"type":"capture","name":"active"},
  {"type":"click","x":318,"y":58},
  {"type":"capture","name":"quests"},
  {"type":"click","x":100,"y":57},
  {"type":"capture","name":"chooser"},
  {"type":"click","x":72,"y":99},
  {"type":"capture","name":"another"},
  {"type":"command","name":"selectMap","args":[null]},
  {"type":"click","x":122,"y":19},
  {"type":"capture","name":"all"},
  {"type":"key","vk":70,"ctrl":true},
  {"type":"text","value":"Chumming"},
  {"type":"capture","name":"search"},
  {"type":"key","vk":27},
  {"type":"click","x":185,"y":19},
  {"type":"capture","name":"route"},
  {"type":"click","x":70,"y":84},
  {"type":"capture","name":"routeQuests"},
  {"type":"click","x":172,"y":84},
  {"type":"capture","name":"routeBring"},
  {"type":"click","x":233,"y":19},
  {"type":"capture","name":"exits"},
  {"type":"key","vk":27},
  {"type":"command","name":"setFloor","args":[0,false]},
  {"type":"capture","name":"floor"},
  {"type":"command","name":"setFloor","args":[-1,true]},
  {"type":"click","x":318,"y":321},
  {"type":"capture","name":"rotated"},
  {"type":"friends","value":[
    {"id":"A","name":"Anna","x":198,"y":4,"z":-35,"r":3,"map":"customs","yaw":140,"inRaid":true},
    {"id":"G","name":"Gregory","x":168,"y":4,"z":-39,"r":7,"map":"customs","yaw":175,"inRaid":true}]},
  {"type":"capture","name":"squad"},
  {"type":"down","x":170,"y":160},
  {"type":"set","name":"locked","value":true},
  {"type":"capture","name":"locked"},
  {"type":"set","name":"locked","value":false},
  {"type":"hover","x":20,"y":110},
  {"type":"capture","name":"unlocked"},
  {"type":"down","x":160,"y":160},
  {"type":"cancel"},
  {"type":"hover","x":310,"y":200},
  {"type":"capture","name":"cancelled"},
  {"type":"photo","file":"2026-12-30[10-18]_180, 4, -40_0, 0, 0, 1_0.png","wait":550},
  {"type":"samples","value":[{"ago":400},{"mask":1,"ago":300},{"mask":0}],"wait":150},
  {"type":"capture","name":"tap"},
  {"type":"reducedMotion","value":true},
  {"type":"command","name":"routePick","args":["5b4795fb86f7745876267770","in"]},
  {"type":"command","name":"routeHere","args":[]},
  {"type":"photo","file":"2026-12-30[10-19]_170.8, 4, 172_0, 0, 0, 1_0.png"},
  {"type":"capture","name":"near"},
  {"type":"click","x":318,"y":87},
  {"type":"capture","name":"nearSettings"},
  {"type":"key","vk":27},
  {"type":"click","x":318,"y":58},
  {"type":"capture","name":"nearQuests"},
  {"type":"key","vk":27,"wait":12050}
]
'@
[IO.File]::WriteAllText("$dir\steps.json",$steps)
$options=@('--offline','--test-mouse','--test-size=340x372',"--test-shot=$dir\final.png","--test-steps=$dir\steps.json",
    "--user-data=$dir\data","--controls-dir=$dir\controls","--logs-dir=$root\logs","--screens-dir=$root\screens")
$process=Start-Process -FilePath $Client -ArgumentList $options -PassThru
[void]$process.Handle
if (!$process.WaitForExit(90000)) {throw 'Native walkthrough timeout'}
if ($process.ExitCode -ne 0) {
    if (Test-Path -LiteralPath "$dir\final.error.txt") {Get-Content -LiteralPath "$dir\final.error.txt"}
    throw "Walkthrough failed with exit $($process.ExitCode)"
}
$states=@{}
foreach ($name in @(($steps|ConvertFrom-Json)|Where-Object type -EQ 'capture'|ForEach-Object name) + 'final') {
    $s=[IO.File]::ReadAllText("$dir\$name.json")|ConvertFrom-Json
    if (!$s.ready -or $s.errors.Count -or !$s.bundle.svg -or (Get-Item "$dir\$name.png").Length -lt 1000) {throw "Invalid capture $name"}
    $states[$name]=$s
}
# The public data changes, so take the expected PMC exits from the same copy.
$data=[IO.File]::ReadAllText("$dir\data\mapdata\dataset_regular.json")|ConvertFrom-Json
$customs=$data.maps.PSObject.Properties.Value|Where-Object normalizedName -EQ 'customs'
$exits=@($customs.extracts|Where-Object faction -NE 'scav'|ForEach-Object name|Sort-Object)
$shown=@($states.opening.exits|Sort-Object)
$missing=@('place','transit','boss'|Where-Object {$states.opening.markers.kind -notcontains $_})
if ($states.opening.map.detectedKey -ne 'customs' -or !$exits.Count -or ($shown -join '|') -cne ($exits -join '|') -or $missing.Count) {
    throw "Unexpected Customs scene. Exits: $($shown -join ', '). Expected: $($exits -join ', '). Missing markers: $missing"
}
if ($states.menu.panel -ne 'Map' -or $states.menu.panelHits.title -notcontains 'Factory') {throw 'Missing map menu'}
if ($states.preferences.panelHits.title -notcontains 'Auto zoom' -or $states.overview.panelHits.title -notcontains 'Fit map now') {throw 'Missing automatic zoom controls'}
if (!$states.overview.hud.overview -or $states.overview.following -or $states.overview.camera.theta -ne 0) {throw 'Auto zoom off did not switch to a stationary map'}
if ($states.panelZoom.camera.scale -le $states.overview.camera.scale -or $states.panelZoom.panel -ne 'Settings') {throw 'Settings swallowed keyboard zoom'}
if ($states.manual.panel -or $states.manual.camera.scale -le $states.overview.camera.scale -or $states.fitted.panel -or
    [math]::Abs($states.fitted.camera.scale - $states.overview.camera.scale) -gt 0.000001) {throw 'Manual zoom or refit failed'}
if (!$states.mapOptions.following -or $states.mapOptions.panel -ne 'Settings' -or $states.mapOptions.hud.overview) {throw 'Returning to settings lost focus or zoom preference'}
if ($states.settings.panelHits.title -notcontains 'Opacity' -or $states.facing.panelHits.title -notcontains 'Move my marker with the movement keys between screenshots') {throw 'Settings did not scroll'}
if ($states.active.items -le $states.opening.items -or $states.quests.panelHits.title -notcontains 'Stop showing this quest') {throw 'Activation did not display quest marker'}
if ($states.chooser.panelHits.title -notcontains 'Factory' -or $states.another.panel -ne 'Quests' -or $states.another.map.key -ne 'factory') {throw 'Map change closed Quests'}
if ($states.all.panelHits.title -notcontains 'Search quests or traders' -or $states.search.panelHits.title -notcontains 'Chumming' -or
    $states.search.panelHits.Count -ge $states.all.panelHits.Count) {throw 'Quest search failed'}
if (!($states.routeQuests.panelHits.title -match '^Remove from route') -or
    $states.routeBring.panelHits.title -notcontains 'Show stops') {throw 'Tabs of the route failed'}
if ($states.route.panelHits.title -notcontains 'Stops' -or $states.exits.panelHits.title -notcontains 'Character this raid') {throw 'Quest tabs failed'}
if ($states.floor.floor -ne 0 -or [Math]::Abs($states.rotated.camera.theta) -lt 0.1) {throw 'Floor or rotation failed'}
if (@($states.squad.markers|Where-Object kind -EQ 'friend').Count -ne 2) {throw 'Squad markers missing'}
if (!$states.locked.compact -or $states.final.compact -or $states.final.map.key -ne 'customs') {throw 'Lock or return to raid failed'}
if (!$states.unlocked.following -or !$states.cancelled.following) {throw 'An interrupted drag panned the map'}
if ([math]::Abs($states.tap.player.z + 40) -lt 0.1) {throw 'The last movement tick was lost after a queued key release'}
if ($states.nearSettings.panel -ne 'Settings' -or $states.nearQuests.panel -ne 'Quests') {throw 'Missing panel during alert'}
foreach ($name in 'near','nearSettings','nearQuests','final') {
    $initial=$name -ne 'final'
    if (!$states[$name].hud.near -or $states[$name].hud.blink -ne $initial) {throw "Unexpected alert state in $name"}
    $image=[Drawing.Bitmap]::new("$dir\$name.png")
    try {
        $gold=[Drawing.Color]::FromArgb(255,210,63).ToArgb()
        if ($image.GetPixel(170,1).ToArgb() -ne $gold -or $image.GetPixel(170,370).ToArgb() -ne $gold -or
            ($image.GetPixel(4,170).ToArgb() -eq $gold) -ne $initial) {throw "Wrong color, height or width for $name alert"}
    } finally { $image.Dispose() }
}

# Render both ends of the marker scale in the smallest window with the normal
# drawing and keyboard zoom paths.
$small=Join-Path $dir 'small'
New-Item -ItemType Directory -Path $small | Out-Null
Copy-Item -Recurse -LiteralPath "$root\data\mapdata" -Destination $small
[IO.File]::WriteAllText("$small\settings.json",'{"language":"en","exitRead":false,"indoorZoom":false}')
# Enough steps to reach the closest zoom from the whole map.
$zoom=@(@{type='capture';name='smallFar'}) + @(1..16 | ForEach-Object {@{type='key';vk=187}})
[IO.File]::WriteAllText("$small\steps.json",($zoom|ConvertTo-Json))
$options=@('--offline','--test-mouse','--test-size=240x240',"--test-shot=$dir\smallNear.png","--test-steps=$small\steps.json",
    "--user-data=$small","--controls-dir=$small\controls","--logs-dir=$root\logs","--screens-dir=$root\screens")
$process=Start-Process -FilePath $Client -ArgumentList $options -PassThru
[void]$process.Handle
if (!$process.WaitForExit(30000) -or $process.ExitCode -ne 0) {throw 'Compact-window test failed'}
foreach ($name in 'smallFar','smallNear') {
    $s=[IO.File]::ReadAllText("$dir\$name.json")|ConvertFrom-Json
    $icon=($s.markers|Where-Object id -EQ 'player').icon
    $expected=if ($name -eq 'smallFar') {15.4*0.68} else {15.4}
    if (!$s.ready -or $s.errors.Count -or $s.camera.width -ne 240 -or $s.camera.height -ne 240 -or
        [math]::Abs($icon.x1-$icon.x0-$expected) -gt 0.0001 -or
        (Get-Item "$dir\$name.png").Length -lt 1000) {throw "Unexpected player size in $name"}
    $states[$name]=$s
}

# A window for a second screen keeps the map in reach beside an open panel.
$large=Join-Path $dir 'large'
New-Item -ItemType Directory -Path $large | Out-Null
Copy-Item -Recurse -LiteralPath "$root\data\mapdata" -Destination $large
[IO.File]::WriteAllText("$large\settings.json",'{"language":"en","exitRead":false,"zoomOnStart":true}')
$steps=@'
[
  {"type":"capture","name":"largeMap"},
  {"type":"click","x":875,"y":102},
  {"type":"capture","name":"largeSettings"},
  {"type":"down","x":200,"y":300},
  {"type":"hover","x":280,"y":340},
  {"type":"cancel"},
  {"type":"capture","name":"largePan"},
  {"type":"click","x":60,"y":25},
  {"type":"capture","name":"largeMenu"},
  {"type":"click","x":300,"y":300},
  {"type":"click","x":875,"y":67}
]
'@
[IO.File]::WriteAllText("$large\steps.json",$steps)
$options=@('--offline','--test-mouse','--test-size=900x600',"--test-shot=$dir\largeQuests.png","--test-steps=$large\steps.json",
    "--user-data=$large","--controls-dir=$large\controls","--logs-dir=$root\logs","--screens-dir=$root\screens")
$process=Start-Process -FilePath $Client -ArgumentList $options -PassThru
[void]$process.Handle
if (!$process.WaitForExit(30000) -or $process.ExitCode -ne 0) {throw 'Large-window test failed'}
foreach ($name in 'largeMap','largeSettings','largePan','largeMenu','largeQuests') {
    $states[$name]=[IO.File]::ReadAllText("$dir\$name.json")|ConvertFrom-Json
    if (!$states[$name].ready -or $states[$name].errors.Count) {throw "Invalid capture $name"}
}
if ($states.largeMap.panel -or $states.largeSettings.panel -ne 'Settings' -or $states.largeMenu.panel -ne 'Map' -or
    $states.largeQuests.panel -ne 'Quests') {throw 'A button of the large window failed'}
if (!$states.largeSettings.following -or $states.largePan.following -or $states.largePan.panel -ne 'Settings') {
    throw 'The map beside an open panel did not pan'
}
Write-Output "Passed $($states.Count) native UI captures. Images and metadata in $dir"

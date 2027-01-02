# Windows integration test. Start only the supplied native build, with a unique
# offline profile, a synthetic log and a known black surface behind the overlay.
param(
    [Parameter(Mandatory=$true)][string]$Client,
    [Parameter(Mandatory=$true)][string]$MapData,
    [ValidateRange(0.25,1.0)][double]$Opacity=0.92,
    [switch]$Walkthrough
)
$ErrorActionPreference='Stop'
$exe=(Resolve-Path -LiteralPath $Client).Path
$maps=(Resolve-Path -LiteralPath $MapData).Path
if (!(Test-Path -LiteralPath "$maps\svg\Customs.svg")) {throw 'Expected the comparison mapdata folder'}
$root=Join-Path $env:TEMP ('mm-window-'+[guid]::NewGuid().ToString('N'))
if ($root.Contains(' ')) {throw 'Use a space-free test TEMP folder'}
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class MinimapTest {
  [StructLayout(LayoutKind.Sequential)] public struct Point {public int x,y;}
  [StructLayout(LayoutKind.Sequential)] public struct Bounds {public int left,top,right,bottom;}
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string cls,string title);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h,out uint id);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h,out Bounds rect);
  [DllImport("user32.dll")] public static extern bool GetLayeredWindowAttributes(IntPtr h,out uint key,out byte alpha,out uint flags);
  [DllImport("user32.dll")] public static extern int GetWindowLong(IntPtr h,int index);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h,uint msg,IntPtr wp,IntPtr lp);
  [DllImport("user32.dll")] public static extern IntPtr SendMessageTimeout(IntPtr h,uint msg,IntPtr wp,IntPtr lp,uint flags,uint timeout,out IntPtr result);
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h,int x,int y,int w,int height,bool repaint);
  [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(Point p);
  [DllImport("user32.dll")] public static extern IntPtr GetDC(IntPtr h);
  [DllImport("user32.dll")] public static extern int ReleaseDC(IntPtr h,IntPtr dc);
  [DllImport("gdi32.dll")] public static extern uint GetPixel(IntPtr dc,int x,int y);
  public static int Hit(IntPtr h,Point p) {
    IntPtr result;
    if (SendMessageTimeout(h,0x84,IntPtr.Zero,new IntPtr((p.x & 65535) | (p.y << 16)),2,2000,out result)==IntPtr.Zero)
      throw new Exception("Window did not reply");
    return (int)result.ToInt64();
  }
  public static int[] Color(Point p) {
    IntPtr dc=GetDC(IntPtr.Zero);
    uint v=GetPixel(dc,p.x,p.y);
    ReleaseDC(IntPtr.Zero,dc);
    return new int[]{(int)(v&255),(int)((v>>8)&255),(int)((v>>16)&255)};
  }
}
'@
[void][MinimapTest]::SetProcessDPIAware()

function Find-Minimap {
    [MinimapTest]::FindWindow('TarkovMinimap.Native','Tarkov Minimap')
}
function Wait-Until([scriptblock]$Test,[string]$Name,[int]$Seconds=10) {
    $clock=[Diagnostics.Stopwatch]::StartNew()
    do {
        [Windows.Forms.Application]::DoEvents()
        if (& $Test) {return}
        Start-Sleep -Milliseconds 60
    } while ($clock.Elapsed.TotalSeconds -lt $Seconds)
    throw "Timeout waiting for $Name"
}
function Get-Style {
    [MinimapTest]::GetWindowLong($script:hwnd,-20)
}
function Send-Action([int]$Id) {
    if (![MinimapTest]::PostMessage($script:hwnd,0x0312,[IntPtr]$Id,[IntPtr]::Zero)) {throw "Could not dispatch hotkey action $Id"}
}
function Send-WindowKey([int]$Key) {
    if (![MinimapTest]::PostMessage($script:hwnd,0x100,[IntPtr]$Key,[IntPtr]::Zero)) {throw 'Could not send test key'}
}
function Get-Hit([int]$X,[int]$Y) {
    $point=New-Object MinimapTest+Point
    $point.x=$script:rect.left+$X
    $point.y=$script:rect.top+$Y
    [MinimapTest]::Hit($script:hwnd,$point)
}
function Test-Swatch {
    $rgb=[MinimapTest]::Color($script:center)
    foreach ($i in 0..2) {
        if ([Math]::Abs($rgb[$i]-$script:expected[$i]) -gt 6) {return $false}
    }
    return $true
}
if ((Find-Minimap) -ne [IntPtr]::Zero) {throw 'An existing native minimap is running. It was left untouched.'}
$utf8=New-Object Text.UTF8Encoding($false)
$logdir=Join-Path $root 'logs\log_2026.12.30_10-15-00'
foreach ($dir in $logdir,"$root\screens","$root\data","$root\controls") {[void][IO.Directory]::CreateDirectory($dir)}
$probe=Start-Process -FilePath $exe -ArgumentList '--probe=1' -RedirectStandardOutput "$root\probe.txt" -PassThru
[void]$probe.Handle
if (!$probe.WaitForExit(6000)) {throw 'Input diagnostic timed out'}
$probe.WaitForExit()
$lines=@(Get-Content -LiteralPath "$root\probe.txt")
if ($probe.ExitCode -ne 0 -or $lines.Count -lt 4 -or $lines[0] -ne 'ready' -or
    $lines[1] -notmatch '^game-in-front=[01] pointer-visible=') {throw 'Missing listener diagnostic'}
if ((Find-Minimap) -ne [IntPtr]::Zero) {throw 'Input diagnostic opened the overlay'}
Write-Output 'Timed input diagnostic completed without a minimap window'
Copy-Item -Recurse -LiteralPath $maps -Destination "$root\data\mapdata"
$when=[DateTime]::Now.AddSeconds(-215).ToString('yyyy-MM-dd HH:mm:ss.fff',[Globalization.CultureInfo]::InvariantCulture)
$lines=@("$when|1|Info|application|Session mode: Regular",
  "$when|1|Info|application|scene preset path: maps/customs_preset.bundle",
  "$when|1|Info|application|TRACE-NetworkGameCreate Location: bigmap Profileid: 990022bb00ff11223344aacc",
  "$when|1|Info|application|GameStarted:1",'')
[IO.File]::WriteAllText("$logdir\fixture application.log",($lines -join [Environment]::NewLine),$utf8)
[IO.File]::WriteAllText("$root\screens\2026-12-30[10-15]_180, 4, -40_0, 0.258819, 0, 0.965926_0.png",'',$utf8)
$controls=@{keyBindings=@(
    @{keyName='Screenshot';variants=@(@{keyCode='PrintScreen'},@{keyCode=@('f12')})},
    @{keyName='Console';variants=@(@{keyCode='F12'})}
)}
[IO.File]::WriteAllText("$root\controls\Control.ini",($controls|ConvertTo-Json -Depth 6),$utf8)
# Follow is only offered in the close raid view.
$settings=@{
    language='en';locked=$true;compact=$true;opacity=$Opacity;alwaysOnTop=$true;exitRead=$false
    raidViewV=2;raidShow=$false;zoomOnStart=$true;indoorZoom=$false;liveFacing=$false;liveMove=$false
    autoShot=$false;autoShotKey='F12';trashScreenshots=$false;packMark=$false;startWithWindows=$false
    window=@{x=96;y=96;width=340;height=372};follow=$false
    # The line with the keys would move the marker away from the centre.
    show=@{keys=$false}
}
[IO.File]::WriteAllText("$root\data\settings.json",($settings|ConvertTo-Json -Depth 4),$utf8)
$options=@('--offline','--no-focus',"--user-data=$root\data","--controls-dir=$root\controls","--logs-dir=$root\logs","--screens-dir=$root\screens")
$backdrop=New-Object Windows.Forms.Form
$backdrop.FormBorderStyle='None'
$backdrop.StartPosition='Manual'
$backdrop.Bounds=New-Object Drawing.Rectangle(50,50,570,540)
$backdrop.BackColor=[Drawing.Color]::Black
$backdrop.ShowInTaskbar=$false
$backdrop.Show()
$hwnd=[IntPtr]::Zero
$owned=$false
try {
    $program=Start-Process -FilePath $exe -ArgumentList ($options + '--hidden') -PassThru
    [void]$program.Handle
    Wait-Until { (Find-Minimap) -ne [IntPtr]::Zero } 'native launch'
    $hwnd=Find-Minimap
    [uint32]$owner=0
    [void][MinimapTest]::GetWindowThreadProcessId($hwnd,[ref]$owner)
    if ($owner -ne $program.Id) {throw 'Unexpected window owner'}
    $owned=$true
    Wait-Until {Test-Path -LiteralPath "$root\data\last-start.json"} 'tray startup'
    if ([MinimapTest]::IsWindowVisible($hwnd)) {throw 'Expected hidden startup'}
    Start-Sleep -Milliseconds 1500
    $program.Refresh()
    $before=$program.TotalProcessorTime.TotalSeconds
    $idle=[Diagnostics.Stopwatch]::StartNew()
    Start-Sleep -Seconds 3
    $program.Refresh()
    $share=($program.TotalProcessorTime.TotalSeconds-$before)/$idle.Elapsed.TotalSeconds
    # Detect a continuously running UI thread even on many-core PCs.
    if ($share -gt 0.25) {throw "Hidden startup consumed $share of one core"}
    Write-Output ("Hidden startup used {0:N2}% of one core" -f (100*$share))
    Send-Action 1
    Wait-Until { [MinimapTest]::IsWindowVisible($hwnd) } 'initial show'
    $rect=New-Object MinimapTest+Bounds
    if (![MinimapTest]::GetWindowRect($hwnd,[ref]$rect)) {throw 'No window bounds'}
    if (($rect.right-$rect.left) -ne 340 -or ($rect.bottom-$rect.top) -ne 372) {throw 'Run at 100% Windows scaling'}
    $center=New-Object MinimapTest+Point
    $center.x=$rect.left+170
    $center.y=$rect.top+186
    [byte]$alpha=0
    [uint32]$key=0
    [uint32]$flags=0
    if (![MinimapTest]::GetLayeredWindowAttributes($hwnd,[ref]$key,[ref]$alpha,[ref]$flags)) {throw 'Missing window alpha'}
    if ([Math]::Abs($alpha-255*$Opacity) -gt 1) {throw 'Wrong window alpha'}
    if (((Get-Style) -band 0x08000028) -ne 0x08000028) {throw 'Expected locked topmost window'}
    if (((Get-Style) -band 0x40080) -ne 0x80) {throw 'Locked overlay should be a tool window'}
    if ([MinimapTest]::Hit($hwnd,$center) -ne -1) {throw 'Locked hit should pass through'}
    if ([MinimapTest]::WindowFromPoint($center) -ne $backdrop.Handle) {throw 'Window beneath does not receive locked hit'}
    $expected=@(31,195,245) | ForEach-Object {[Math]::Round($_*$alpha/255)}
    Wait-Until {Test-Swatch} 'visible marker with correct alpha'
    $color=[MinimapTest]::Color($center)
    Write-Output "Locked topmost click-through passed. Alpha $alpha, marker RGB $color"
    Send-Action 1
    Wait-Until { ![MinimapTest]::IsWindowVisible($hwnd) } 'tray hide'
    $second=Start-Process -FilePath $exe -ArgumentList $options -PassThru
    if (!$second.WaitForExit(8000)) {throw 'Second instance stayed active'}
    Wait-Until { [MinimapTest]::IsWindowVisible($hwnd) -and (Test-Swatch) } 'restored GPU resources'
    Send-Action 2
    Wait-Until { ((Get-Style) -band 0x08000020) -eq 0 } 'unlock'
    Wait-Until { [MinimapTest]::IsWindowVisible($hwnd) -and ((Get-Style) -band 0x40080) -eq 0x40000 } 'taskbar access while unlocked'
    if ([MinimapTest]::Hit($hwnd,$center) -ne 1 -or [MinimapTest]::WindowFromPoint($center) -ne $hwnd) {throw 'Unlocked hit failed'}
    Wait-Until { (Get-Hit 196 12) -eq 2 } 'draggable handle'
    if ((Get-Hit 120 352) -ne 1 -or (Get-Hit 318 87) -ne 1) {throw 'Spawn side and settings must be clickable'}
    if ((Get-Hit 12 370) -ne 15 -or (Get-Hit 338 370) -ne 17) {throw 'Bottom resize zones unavailable'}
    $state=Get-Content -Raw -LiteralPath "$root\data\settings.json" | ConvertFrom-Json
    if (!$state.follow) {throw 'Synthetic raid did not restart follow mode'}
    9,9,9,9,9,9,9,9,13 | ForEach-Object {Send-WindowKey $_}
    Wait-Until { (Get-Content -Raw -LiteralPath "$root\data\settings.json" | ConvertFrom-Json).follow -eq $false } 'Tab to Follow and press Enter'
    Send-WindowKey 32
    Wait-Until { (Get-Content -Raw -LiteralPath "$root\data\settings.json" | ConvertFrom-Json).follow -eq $true } 'Space to enable Follow again'
    Write-Output 'Handle drag and resize hit tests, spawn side, raid follow and keyboard activation passed'
    if (![MinimapTest]::MoveWindow($hwnd,125,155,400,310,$true)) {throw 'Resize failed'}
    Wait-Until {
        $saved=Get-Content -Raw -LiteralPath "$root\data\settings.json" | ConvertFrom-Json
        $saved.window.width -eq 400 -and $saved.window.height -eq 310 -and !$saved.locked -and
            $saved.window.monitor.device -and $saved.window.monitor.x -eq 125 -and $saved.window.monitor.y -eq 155
    } 'saved placement'
    $savedStatus=Get-Content -Raw -LiteralPath "$root\data\last-start.json" | ConvertFrom-Json
    $hotkeys=@($savedStatus.status.hotkeys.PSObject.Properties | Where-Object Value -EQ 'ok').Count
    if ($hotkeys -lt 6) {throw "Missing global shortcuts. $hotkeys of 6 registered"}
    if ($savedStatus.map.detectedKey -ne 'customs') {throw 'Map not detected'}
    if ([DateTimeOffset]::Parse($savedStatus.raid.started).ToUnixTimeMilliseconds() -ne $savedStatus.raid.startT) {throw 'Missing raid time in startup diagnostics'}
    if ($savedStatus.status.party.PSObject.Properties['code']) {throw 'Invitation in startup diagnostics'}
    $shot=$savedStatus.status.autoShot
    if ($shot.on -or $shot.state -ne 'off' -or $shot.taken -ne 0 -or $shot.key -cne 'F12' -or
        ($shot.keys -join ',') -cne 'PrintScreen,F12' -or !$shot.consoleConflict) {throw 'Incorrect manual screenshot binding or conflict warning'}
    Write-Output 'Displayed both bindings and the console conflict with automatic input off'
    Write-Output 'Restore, second instance, unlock, resize, position save and six global registrations passed'
} finally {
    if ($owned -and !$program.HasExited) {
        [void][MinimapTest]::PostMessage($hwnd,0x0010,[IntPtr]::Zero,[IntPtr]::Zero)
        if (!$program.WaitForExit(8000)) {Write-Warning 'Test instance did not close'}
    }
    $backdrop.Close()
    $backdrop.Dispose()
}
if ($program.ExitCode -ne 0) {throw "Unexpected exit $($program.ExitCode)"}
$settings.window.monitor=@{device='detached';x=120;y=100}
[IO.File]::WriteAllText("$root\data\settings.json",($settings|ConvertTo-Json -Depth 4),$utf8)
$program=Start-Process -FilePath $exe -ArgumentList $options -PassThru
[void]$program.Handle
$owned=$false
try {
    Wait-Until { (Find-Minimap) -ne [IntPtr]::Zero } 'detached monitor launch'
    $hwnd=Find-Minimap
    [void][MinimapTest]::GetWindowThreadProcessId($hwnd,[ref]$owner)
    if ($owner -ne $program.Id) {throw 'Unexpected window owner'}
    $owned=$true
    Wait-Until { [MinimapTest]::IsWindowVisible($hwnd) } 'detached monitor show'
    if (![MinimapTest]::GetWindowRect($hwnd,[ref]$rect)) {throw 'No fallback bounds'}
    $area=[Windows.Forms.Screen]::PrimaryScreen.WorkingArea
    if ($rect.top -ne $area.Top+24 -or $rect.right -ne $area.Right-24) {throw 'Detached monitor fallback failed'}
    Write-Output 'Detached monitor recovered to the primary work area'
} finally {
    if ($owned -and !$program.HasExited) {
        [void][MinimapTest]::PostMessage($hwnd,0x0010,[IntPtr]::Zero,[IntPtr]::Zero)
        if (!$program.WaitForExit(8000)) {throw 'Test instance did not close'}
    }
}
if ($program.ExitCode -ne 0) {throw "Unexpected exit $($program.ExitCode)"}
Write-Output "Window test passed. Synthetic profile $root"

if ($Walkthrough) {
    & "$PSScriptRoot\Test-NativeUi.ps1" -Client $exe -Fixture $root
}

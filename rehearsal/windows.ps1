# Windows 任务共用。用之前设好 $env:EV（证据文件夹）。每条断言写进 asserts.txt。
$ErrorActionPreference = 'Stop'
$Old = Join-Path $env:LOCALAPPDATA 'cc.drifting.client'; $Own = "$Old.v2"
$OldDb = "$Old\databases\drifting-library.db"
$Program = Join-Path $env:LOCALAPPDATA 'Drifting'
$Uninstall = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Drifting'
$Shortcut = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Drifting.lnk"
Add-Type @"
using System; using System.Runtime.InteropServices;
public static class W {
  public delegate bool Each(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(Each e, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  // 通知区菜单的「退出」：WM_COMMAND 1002（next/crates/dr-platform/src/tray.rs）。关窗口只会收起。
  public static void Quit(uint id) {
    EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p);
      if (p == id) PostMessage(h, 0x0111, (IntPtr)1002, IntPtr.Zero); return true; }, IntPtr.Zero);
  }
}
"@
function Note([string]$Text) { Add-Content "$env:EV\asserts.txt" "记录：$Text"; Write-Output $Text }
function Assert($Ok, [string]$What) {
  if (-not $Ok) { Add-Content "$env:EV\asserts.txt" "不成立：$What"; throw "不成立：$What" }
  Add-Content "$env:EV\asserts.txt" $What; Write-Output "成立：$What"
}
function Stop-Drifting([int]$Id) { [W]::Quit([uint32]$Id) }
# 正式包开着崩溃报告时还有一个同名的辅助进程（同一个 exe，由主进程开出来）：分开数
function Get-Copies {
  $all = @(Get-CimInstance Win32_Process -Filter "Name='drifting.exe'")
  $ids = @($all | ForEach-Object ProcessId)
  @{ Main = @($all | Where-Object { $ids -notcontains $_.ParentProcessId } | ForEach-Object ProcessId)
     Helper = @($all | Where-Object { $ids -contains $_.ParentProcessId } | ForEach-Object ProcessId) }
}
function Assert-OneCopy([string]$What) {
  $c = Get-Copies; Note "进程：主 $($c.Main.Count)，辅助 $($c.Helper.Count)"
  Assert ($c.Main.Count -eq 1 -and $c.Helper.Count -eq 1) $What
}
function Wait-Gone([int]$Seconds) {
  for ($n = 0; $n -lt $Seconds * 2; $n++) {
    if (-not (Get-Process drifting -ErrorAction SilentlyContinue)) { Note "退出后 $($n / 2) 秒内一个进程都不剩"; return $true }
    Start-Sleep -Milliseconds 500
  }
  $false
}
function Wait-Log([string]$Text, [int]$Seconds, [string]$Folder = "$Own\logs") {
  for ($n = 0; $n -lt $Seconds; $n++) {
    # 文件夹还没建时 Select-String 会直接报错退出，SilentlyContinue 也拦不住
    if ((Test-Path $Folder) -and (Select-String -Path "$Folder\*" -SimpleMatch $Text -ErrorAction SilentlyContinue)) { return $true }
    Start-Sleep 1
  }
  $false
}
function Wait-NewLibrary([int]$Seconds) {
  for ($n = 0; $n -lt $Seconds; $n++) {
    try { $id = (Get-Content -Raw "$Own\libraries.json" | ConvertFrom-Json).activeId } catch { $id = 'local' }
    if ($id -and $id -ne 'local') { return $true }
    Start-Sleep 1
  }
  $false
}
function Save-Screen([string]$Path) {
  try {
    Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    $b = [Windows.Forms.SystemInformation]::VirtualScreen
    $i = New-Object Drawing.Bitmap $b.Width, $b.Height
    [Drawing.Graphics]::FromImage($i).CopyFromScreen($b.Location, [Drawing.Point]::Empty, $b.Size); $i.Save($Path)
  } catch { Write-Output "没截到图：$_" }
}
function Get-Hashes([string]$Root) {
  Get-ChildItem -Recurse -File -Force $Root |
    Where-Object { $_.FullName -notmatch '\\mcp\\' -and $_.Name -notlike '*.db-shm' -and $_.FullName -notmatch '\\EBWebView\\' } |
    Sort-Object FullName | ForEach-Object { "$((Get-FileHash $_.FullName).Hash)  $($_.FullName.Substring($Root.Length))" }
}
# 旧库只查副本，免得在原地留下 -shm
function Copy-OldDb {
  $d = Join-Path $env:RUNNER_TEMP ([guid]::NewGuid()); New-Item -ItemType Directory $d | Out-Null
  Copy-Item "$Old\databases\drifting-library.db*" $d; Join-Path $d 'drifting-library.db'
}
function Read-Old([string]$Sql) { python -c "import sqlite3,sys; r=sqlite3.connect(sys.argv[1]).execute(sys.argv[2]).fetchone(); print(r[0] if r and r[0] is not None else '')" (Copy-OldDb) $Sql }
function Press-Ui([int]$Id, [string]$Text) {
  try {
    Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
    $p = New-Object Windows.Automation.PropertyCondition ([Windows.Automation.AutomationElement]::ProcessIdProperty), $Id
    for ($n = 0; $n -lt 10; $n++) {
      foreach ($w in [Windows.Automation.AutomationElement]::RootElement.FindAll('Children', $p)) {
        foreach ($e in $w.FindAll('Descendants', [Windows.Automation.Condition]::TrueCondition)) {
          if ($e.Current.Name -notlike "*$Text*") { continue }
          $pattern = $null
          if ($e.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern, [ref]$pattern)) { $pattern.Invoke(); return $true }
        }
      }
      Start-Sleep 1
    }
  } catch { Add-Content "$env:EV\ui.txt" "$_" }
  $false
}

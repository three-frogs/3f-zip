# 3F-ZIP 右键菜单安装 / 卸载脚本（当前用户，无需管理员）
#
# 安装:   powershell -ExecutionPolicy Bypass -File .\install-context-menu.ps1
# 卸载:   powershell -ExecutionPolicy Bypass -File .\install-context-menu.ps1 -Uninstall
# 指定 GUI: powershell -ExecutionPolicy Bypass -File .\install-context-menu.ps1 -GuiPath "D:\path\zip3f-gui.exe"
#
# 注册菜单项（HKCU\Software\Classes，使用 .NET Registry API，避免 PowerShell 通配符语义）：
#   * 文件右键          -> 3F-ZIP 压缩 / 3F-ZIP 解压
#   Directory 右键      -> 3F-ZIP 压缩（文件夹）
#   Directory 空白右键  -> 3F-ZIP 压缩当前文件夹
param(
    [string]$GuiPath = "",
    [switch]$Uninstall
)

$ErrorActionPreference = 'Stop'

# 默认从脚本位置向上找构建产物
if ($GuiPath -eq "") {
    $root = Split-Path -Parent $PSScriptRoot
    $candidates = @(
        (Join-Path $root 'desktop\src-tauri\target\release\3F-ZIP.exe'),
        (Join-Path $root 'target\release\zip3f-gui.exe')
    )
    foreach ($c in $candidates) {
        if (Test-Path $c) { $GuiPath = $c; break }
    }
}

if (-not $Uninstall -and -not (Test-Path $GuiPath)) {
    Write-Host "ERROR: 3F-ZIP.exe not found: $GuiPath" -ForegroundColor Red
    Write-Host "Build it first: cd desktop ; pnpm build ; cd src-tauri ; cargo build --release , or pass -GuiPath <exe>"
    exit 1
}

$base = 'Software\Classes'
$menus = @(
    @{ Rel = '*\shell\3FZIP_Compress';           Menu = '3F-ZIP 压缩';               Cmd  = 'compress "{1}"' },
    @{ Rel = '*\shell\3FZIP_Extract';            Menu = '3F-ZIP 解压';               Cmd  = 'extract "{1}"' },
    @{ Rel = 'Directory\shell\3FZIP_Compress';   Menu = '3F-ZIP 压缩';               Cmd  = 'compress "{1}"' },
    @{ Rel = 'Directory\Background\shell\3FZIP_CompressHere'; Menu = '3F-ZIP 压缩当前文件夹'; Cmd = 'compress "{0}"' }
)

function Remove-MenuKey([string]$rel) {
    $path = "$base\$rel"
    try {
        [Microsoft.Win32.Registry]::CurrentUser.DeleteSubKeyTree($path, $false)
        Write-Host "Removed: $path"
    } catch {
        # 键不存在，忽略
    }
}

if ($Uninstall) {
    foreach ($m in $menus) {
        Remove-MenuKey $m.Rel
    }
    Write-Host '3F-ZIP context menu uninstalled.'
    exit 0
}

$guiQuoted = '"' + $GuiPath + '"'
foreach ($m in $menus) {
    # 先删旧键保证干净，再重建
    Remove-MenuKey $m.Rel
    $keyPath = "$base\$($m.Rel)"
    $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey($keyPath)
    if ($null -eq $key) { throw "Failed to create key: $keyPath" }
    $key.SetValue('', $m.Menu)                 # (Default) 菜单显示名
    $key.SetValue('Icon', $guiQuoted)          # 菜单图标
    $key.SetValue('Position', 'Top')           # 尽量靠上
    $cmdKey = $key.CreateSubKey('command')
    # {0} = %V（当前目录，Background 用），{1} = %1（选中项）
    $cmdLine = $m.Cmd -f '%V', '%1'
    $cmdKey.SetValue('', "$guiQuoted $cmdLine")
    $cmdKey.Close()
    $key.Close()
    Write-Host "Installed: $($m.Menu)  ->  $guiQuoted $cmdLine"
}

Write-Host ''
Write-Host '3F-ZIP context menu installed. Right-click any file/folder to verify.'
Write-Host "GUI binary: $GuiPath"
Write-Host "To uninstall:  $($MyInvocation.MyCommand.Path) -Uninstall"

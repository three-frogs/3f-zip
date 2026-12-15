; 3F-ZIP 安装程序（NSIS 3.x）—— Tauri 2 + Vue3 版本
; 安装到当前用户目录（无需管理员），自动注册右键菜单（HKCU），卸载时清理
Unicode true

!include "MUI2.nsh"
!include "LogicLib.nsh"

; ---------------------------------------------------------------------------
; 基本信息
; ---------------------------------------------------------------------------
!define APP_NAME "3F-ZIP"
!define APP_VERSION "0.3.0"
!define APP_PUBLISHER "3F-ZIP"
!define APP_EXE "3F-ZIP.exe"

Name "${APP_NAME}"
OutFile "..\3F-ZIP-Setup-${APP_VERSION}.exe"
InstallDir "$LOCALAPPDATA\Programs\3F-ZIP"
RequestExecutionLevel user
BrandingText "3F-ZIP 压缩 / 解压工具"
ShowInstDetails show

SetCompressor /SOLID lzma
SetCompressorDictSize 32

; 安装程序图标（品牌图标）
Icon "..\assets\app.ico"
!define MUI_ICON "..\assets\app.ico"
!define MUI_UNICON "..\assets\app.ico"

; ---------------------------------------------------------------------------
; 界面语言（简体中文）
; ---------------------------------------------------------------------------
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\${APP_EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "运行 3F-ZIP"
!define MUI_FINISHPAGE_SHOWREADME "$INSTDIR\README.md"
!define MUI_FINISHPAGE_SHOWREADME_TEXT "查看使用说明"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "English"

; ---------------------------------------------------------------------------
; 右键菜单注册（HKCU）
; ---------------------------------------------------------------------------
!macro InstallContextMenu
  ; 任意文件：压缩
  WriteRegStr HKCU "Software\Classes\*\shell\3FZIP_Compress" "" "3F-ZIP 压缩"
  WriteRegStr HKCU "Software\Classes\*\shell\3FZIP_Compress" "Icon" "$INSTDIR\${APP_EXE},0"
  WriteRegStr HKCU "Software\Classes\*\shell\3FZIP_Compress" "Position" "Top"
  WriteRegStr HKCU "Software\Classes\*\shell\3FZIP_Compress\command" "" '"$INSTDIR\${APP_EXE}" compress "%1"'

  ; 任意文件：解压
  WriteRegStr HKCU "Software\Classes\*\shell\3FZIP_Extract" "" "3F-ZIP 解压"
  WriteRegStr HKCU "Software\Classes\*\shell\3FZIP_Extract" "Icon" "$INSTDIR\${APP_EXE},0"
  WriteRegStr HKCU "Software\Classes\*\shell\3FZIP_Extract" "Position" "Top"
  WriteRegStr HKCU "Software\Classes\*\shell\3FZIP_Extract\command" "" '"$INSTDIR\${APP_EXE}" extract "%1"'

  ; 文件夹：压缩
  WriteRegStr HKCU "Software\Classes\Directory\shell\3FZIP_Compress" "" "3F-ZIP 压缩"
  WriteRegStr HKCU "Software\Classes\Directory\shell\3FZIP_Compress" "Icon" "$INSTDIR\${APP_EXE},0"
  WriteRegStr HKCU "Software\Classes\Directory\shell\3FZIP_Compress" "Position" "Top"
  WriteRegStr HKCU "Software\Classes\Directory\shell\3FZIP_Compress\command" "" '"$INSTDIR\${APP_EXE}" compress "%1"'

  ; 文件夹空白处：压缩当前文件夹
  WriteRegStr HKCU "Software\Classes\Directory\Background\shell\3FZIP_CompressHere" "" "3F-ZIP 压缩当前文件夹"
  WriteRegStr HKCU "Software\Classes\Directory\Background\shell\3FZIP_CompressHere" "Icon" "$INSTDIR\${APP_EXE},0"
  WriteRegStr HKCU "Software\Classes\Directory\Background\shell\3FZIP_CompressHere" "Position" "Top"
  WriteRegStr HKCU "Software\Classes\Directory\Background\shell\3FZIP_CompressHere\command" "" '"$INSTDIR\${APP_EXE}" compress "%V"'
!macroend

!macro RemoveContextMenu
  DeleteRegKey HKCU "Software\Classes\*\shell\3FZIP_Compress"
  DeleteRegKey HKCU "Software\Classes\*\shell\3FZIP_Extract"
  DeleteRegKey HKCU "Software\Classes\Directory\shell\3FZIP_Compress"
  DeleteRegKey HKCU "Software\Classes\Directory\Background\shell\3FZIP_CompressHere"
!macroend

; ---------------------------------------------------------------------------
; 打开方式注册（Open With）
; ---------------------------------------------------------------------------
!macro InstallOpenWith
  ; ① 所有文件类型的“打开方式”列表都出现 3F-ZIP（按 exe 名注册）
  WriteRegStr HKCU "Software\Classes\Applications\${APP_EXE}" "FriendlyAppName" "3F-ZIP 压缩 / 解压"
  WriteRegStr HKCU "Software\Classes\Applications\${APP_EXE}\shell\open\command" "" '"$INSTDIR\${APP_EXE}" open "%1"'

  ; ② 压缩扩展名的“打开方式”候选（OpenWithProgids 指向 3F-ZIP.Archive）
  WriteRegStr HKCU "Software\Classes\3F-ZIP.Archive" "" "3F-ZIP 压缩包"
  WriteRegStr HKCU "Software\Classes\3F-ZIP.Archive\DefaultIcon" "" "$INSTDIR\${APP_EXE},0"
  WriteRegStr HKCU "Software\Classes\3F-ZIP.Archive\shell\open\command" "" '"$INSTDIR\${APP_EXE}" open "%1"'

  ; 支持的压缩扩展名
  WriteRegStr HKCU "Software\Classes\.zip\OpenWithProgids\3F-ZIP.Archive" "" ""
  WriteRegStr HKCU "Software\Classes\.7z\OpenWithProgids\3F-ZIP.Archive" "" ""
  WriteRegStr HKCU "Software\Classes\.rar\OpenWithProgids\3F-ZIP.Archive" "" ""
  WriteRegStr HKCU "Software\Classes\.tar\OpenWithProgids\3F-ZIP.Archive" "" ""
  WriteRegStr HKCU "Software\Classes\.gz\OpenWithProgids\3F-ZIP.Archive" "" ""
  WriteRegStr HKCU "Software\Classes\.gzip\OpenWithProgids\3F-ZIP.Archive" "" ""
  WriteRegStr HKCU "Software\Classes\.bz2\OpenWithProgids\3F-ZIP.Archive" "" ""
  WriteRegStr HKCU "Software\Classes\.xz\OpenWithProgids\3F-ZIP.Archive" "" ""
  WriteRegStr HKCU "Software\Classes\.zst\OpenWithProgids\3F-ZIP.Archive" "" ""
  WriteRegStr HKCU "Software\Classes\.tgz\OpenWithProgids\3F-ZIP.Archive" "" ""
  WriteRegStr HKCU "Software\Classes\.tbz2\OpenWithProgids\3F-ZIP.Archive" "" ""
  WriteRegStr HKCU "Software\Classes\.txz\OpenWithProgids\3F-ZIP.Archive" "" ""
  WriteRegStr HKCU "Software\Classes\.tzst\OpenWithProgids\3F-ZIP.Archive" "" ""
  ; 分卷段（xxx.zip.001）：双击 .001 用 3F-ZIP 自动合并解压
  WriteRegStr HKCU "Software\Classes\.001\OpenWithProgids\3F-ZIP.Archive" "" ""
!macroend

!macro RemoveOpenWith
  DeleteRegKey HKCU "Software\Classes\Applications\${APP_EXE}"
  DeleteRegKey HKCU "Software\Classes\3F-ZIP.Archive"
  ; 只删除我们写入的 ProgID 值，保留系统原有 OpenWithProgids 项
  DeleteRegValue HKCU "Software\Classes\.zip\OpenWithProgids" "3F-ZIP.Archive"
  DeleteRegValue HKCU "Software\Classes\.7z\OpenWithProgids" "3F-ZIP.Archive"
  DeleteRegValue HKCU "Software\Classes\.rar\OpenWithProgids" "3F-ZIP.Archive"
  DeleteRegValue HKCU "Software\Classes\.tar\OpenWithProgids" "3F-ZIP.Archive"
  DeleteRegValue HKCU "Software\Classes\.gz\OpenWithProgids" "3F-ZIP.Archive"
  DeleteRegValue HKCU "Software\Classes\.gzip\OpenWithProgids" "3F-ZIP.Archive"
  DeleteRegValue HKCU "Software\Classes\.bz2\OpenWithProgids" "3F-ZIP.Archive"
  DeleteRegValue HKCU "Software\Classes\.xz\OpenWithProgids" "3F-ZIP.Archive"
  DeleteRegValue HKCU "Software\Classes\.zst\OpenWithProgids" "3F-ZIP.Archive"
  DeleteRegValue HKCU "Software\Classes\.tgz\OpenWithProgids" "3F-ZIP.Archive"
  DeleteRegValue HKCU "Software\Classes\.tbz2\OpenWithProgids" "3F-ZIP.Archive"
  DeleteRegValue HKCU "Software\Classes\.txz\OpenWithProgids" "3F-ZIP.Archive"
  DeleteRegValue HKCU "Software\Classes\.tzst\OpenWithProgids" "3F-ZIP.Archive"
  DeleteRegValue HKCU "Software\Classes\.001\OpenWithProgids" "3F-ZIP.Archive"
!macroend

; ---------------------------------------------------------------------------
; 安装段
; ---------------------------------------------------------------------------
Section "Install"
  ; 安装前关闭正在运行的实例，避免文件占用导致覆盖失败
  nsExec::Exec 'taskkill /f /im "3F-ZIP.exe"'
  nsExec::Exec 'taskkill /f /im "zip3f-gui.exe"'
  Sleep 500

  SetOutPath "$INSTDIR"

  ; 旧版 egui 可执行文件（升级时清理）
  Delete "$INSTDIR\zip3f-gui.exe"

  ; 程序文件
  File "..\desktop\src-tauri\target\release\${APP_EXE}"
  ; WebView2 加载器（缺失会导致启动无窗口、进程挂起）
  File "..\desktop\src-tauri\target\release\WebView2Loader.dll"
  File "..\target\release\zip3f.exe"
  File "..\README.md"

  ; 7-Zip 引擎（RAR 解压）：随包安装到 $INSTDIR 下的 7z 子目录
  SetOutPath "$INSTDIR\7z"
  File "..\tools\7z.exe"
  File "..\tools\7z.dll"
  SetOutPath "$INSTDIR"

  ; 注册右键菜单
  !insertmacro InstallContextMenu

  ; 注册打开方式（Open With）
  !insertmacro InstallOpenWith

  ; 快捷方式：开始菜单 + 桌面
  CreateDirectory "$SMPROGRAMS\3F-ZIP"
  CreateShortCut "$SMPROGRAMS\3F-ZIP\3F-ZIP.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\${APP_EXE}" 0
  CreateShortCut "$SMPROGRAMS\3F-ZIP\卸载 3F-ZIP.lnk" "$INSTDIR\uninstall.exe"
  CreateShortCut "$DESKTOP\3F-ZIP.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\${APP_EXE}" 0

  ; 注册卸载项（控制面板可见）
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\3F-ZIP" "DisplayName" "3F-ZIP 压缩 / 解压工具"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\3F-ZIP" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\3F-ZIP" "Publisher" "${APP_PUBLISHER}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\3F-ZIP" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\3F-ZIP" "DisplayIcon" "$INSTDIR\${APP_EXE},0"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\3F-ZIP" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\3F-ZIP" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\3F-ZIP" "NoModify" 1
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\3F-ZIP" "NoRepair" 1
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\3F-ZIP" "EstimatedSize" 40960

  ; 卸载程序
  WriteUninstaller "$INSTDIR\uninstall.exe"

  ; 检查 WebView2 运行时（Tauri 界面依赖）
  ClearErrors
  ReadRegStr $0 HKLM "SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" "pv"
  ${If} $0 == ""
    ReadRegStr $0 HKCU "Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" "pv"
  ${EndIf}
  ${If} $0 == ""
    MessageBox MB_ICONEXCLAMATION|MB_OK "未检测到 Microsoft Edge WebView2 运行时。$\r$\n$\r$\n3F-ZIP 的新界面基于 WebView2，安装后才能正常启动。请先从 https://developer.microsoft.com/microsoft-edge/webview2/ 安装「Evergreen Standalone Installer」。"
  ${EndIf}
SectionEnd

; ---------------------------------------------------------------------------
; 卸载段
; ---------------------------------------------------------------------------
Section "Uninstall"
  ; 删除右键菜单
  !insertmacro RemoveContextMenu

  ; 删除打开方式注册
  !insertmacro RemoveOpenWith

  ; 删除卸载注册项
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\3F-ZIP"

  ; 删除安装文件与目录
  Delete "$DESKTOP\3F-ZIP.lnk"
  Delete "$SMPROGRAMS\3F-ZIP\3F-ZIP.lnk"
  Delete "$SMPROGRAMS\3F-ZIP\卸载 3F-ZIP.lnk"
  RMDir "$SMPROGRAMS\3F-ZIP"
  Delete "$INSTDIR\uninstall.exe"
  Delete "$INSTDIR\${APP_EXE}"
  Delete "$INSTDIR\WebView2Loader.dll"
  Delete "$INSTDIR\zip3f.exe"
  Delete "$INSTDIR\README.md"
  Delete "$INSTDIR\7z\7z.exe"
  Delete "$INSTDIR\7z\7z.dll"
  RMDir "$INSTDIR\7z"
  RMDir "$INSTDIR"
SectionEnd
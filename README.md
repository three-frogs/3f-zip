# 3F-ZIP

基于 Rust 的文件 / 文件夹压缩与解压缩工具，支持主流压缩格式，自动识别格式解压。
包含 **命令行工具（zip3f）**、**图形界面（3F-ZIP，Tauri 2 + Vue 3）** 与 **Windows 右键菜单**。

## 支持格式

| 格式 | 压缩 | 解压 | 说明 |
|---|---|---|---|
| zip | ✅ | ✅ | 最常用归档格式 |
| tar | ✅ | ✅ | 裸 tar 归档 |
| tar.gz / tgz | ✅ | ✅ | tar + gzip |
| tar.bz2 / tbz2 | ✅ | ✅ | tar + bzip2 |
| tar.xz / txz | ✅ | ✅ | tar + xz |
| tar.zst / tzst | ✅ | ✅ | tar + zstd |
| gz / gzip | ✅ | ✅ | 单文件 gzip |
| bz2 | ✅ | ✅ | 单文件 bzip2 |
| xz | ✅ | ✅ | 单文件 xz |
| zst / zstd | ✅ | ✅ | 单文件 zstd |
| 7z | ❌ | ✅ | 仅解压（sevenz-rust 纯 Rust 实现） |
| rar | ❌ | ✅ | 仅解压（7-Zip 引擎，随程序附带） |

## 构建

```bash
# 命令行（zip3f）
cargo build --release
# 产物：target\release\zip3f.exe

# 图形界面（Tauri 2 + Vue 3）
cd desktop
pnpm install
pnpm build                       # 编译前端到 desktop\dist
cd src-tauri
$env:TAURI_ENV_DEBUG="false"     # 打包模式：内嵌前端资源，不走 devUrl
cargo build --release
# 产物：desktop\src-tauri\target\release\3F-ZIP.exe + WebView2Loader.dll（必须同目录）
```

环境要求：Rust 1.95+、Node 20+ / pnpm 10+、WebView2 运行时（Win10/11 通常已自带）。
依赖 crates.io 下载（缓存目录由 `CARGO_HOME` 指定，本机为 `D:\dev\software\rust\cargo`）。

> 注意：`3F-ZIP.exe` 依赖同目录的 `WebView2Loader.dll`，缺这个 DLL 时进程会静默挂起、不显示窗口。

## 图形界面（3F-ZIP）

双击 `3F-ZIP.exe` 打开图形界面（Tauri 2 外壳 + Vue 3 前端，原生标题栏，运行时**不弹命令行窗口**；标题栏/任务栏/资源管理器均显示 3F-ZIP 品牌图标）：

- **统一拖拽入口**：把文件/文件夹拖进窗口即进入压缩设置；把压缩包拖进来即进入解压预览，无需先选模式
- **拖入追加**：已在压缩设置页时继续拖入即追加到清单；已在解压预览页时拖入文件会直接追加进当前 ZIP 包
- **拖出导出**：在解压预览的目录树里按住条目拖到资源管理器，即可把该文件/文件夹导出到目标位置
- **新建压缩**：多项目清单（可继续拖入追加、逐项移除、清空）+ 压缩格式（zip / tar / tar.gz / tar.bz2 / tar.xz / tar.zst / gz / bz2 / xz / zst）+ 压缩级别（更快 / 均衡 / 更小）+ 可选 ZIP 密码（AES-256 加密）+ 保存位置 + 分卷大小（不分卷 / 100MB / 500MB / 1GB / 2GB / 自定义，输出 `名称.zip.001/.002…`）
- **解压预览**：包信息（格式 · 大小 · 文件数 · 加密状态）+ 内部目录树（数量与体积右对齐、等宽数字）+ 解压位置（同名文件夹 / 压缩包所在目录 / 自定义目录）+ 加密包内联输入密码，密码错误可原地重试
- **进行中状态**：百分比、实时速度、已完成/总量、当前处理文件，可随时「取消任务」
- **完成态**：完成提示 + 「打开位置」按钮
- 自动识别格式（zip / rar / 7z / tar / gz / bz2 / xz / zst / 分卷 .001），后台线程执行（界面不卡顿）

### 密码压缩 / 密码解压

- 压缩页「设置密码」只对 **ZIP** 生效：输入后需**再输入一次确认**，两次不一致时「开始压缩」直接禁用并提示；眼睛图标切换明文；切换到非 ZIP 格式会自动清空密码
- 生成的包为标准 AES-256 加密 ZIP，7-Zip / WinRAR 输入密码同样可解
- 解压加密包时点「开始解压」**不会**发起注定失败的任务，而是先弹密码框；密码错误在弹框内提示「密码错误，请重新输入」并可继续重试，只有密码正确才会解压
- 命令行等价能力：`zip3f compress xxx -p 密码` / `zip3f extract xxx.zip -p 密码`

## 安装包

```powershell
# 先生成两个 exe，再打包（需要 NSIS 3.x）
cd scripts
makensis installer.nsi
# 产物：3F-ZIP-Setup-0.3.0.exe（当前用户安装，无需管理员）
```

安装内容：`3F-ZIP.exe`、`WebView2Loader.dll`、`zip3f.exe`（命令行）、`README.md`、`7z\7z.exe`（RAR 引擎）；同时注册右键菜单、打开方式（含 `.001` 分卷）、开始菜单与桌面快捷方式，并写入卸载项。安装时会检测 WebView2 运行时，缺失则提示下载地址。

## Windows 右键菜单

安装后，选中文件/文件夹点右键即可直接压缩或解压：

| 右键场景 | 菜单项 | 行为 |
|---|---|---|
| 任意文件 | 3F-ZIP 压缩 | 弹出 GUI 压缩该文件（默认 .zip） |
| 任意文件 | 3F-ZIP 解压 | 弹出 GUI 解压到同名目录 |
| 文件夹 | 3F-ZIP 压缩 | 弹出 GUI 压缩该文件夹（默认 .zip） |
| 文件夹空白处 | 3F-ZIP 压缩当前文件夹 | 弹出 GUI 压缩当前文件夹 |

```powershell
# 安装右键菜单（默认指向 desktop\src-tauri\target\release\3F-ZIP.exe，无需管理员）
powershell -ExecutionPolicy Bypass -File scripts\install-context-menu.ps1

# 指定 GUI 程序位置（安装版一般在 %LOCALAPPDATA%\Programs\3F-ZIP\3F-ZIP.exe）
powershell -ExecutionPolicy Bypass -File scripts\install-context-menu.ps1 -GuiPath "D:\path\3F-ZIP.exe"

# 卸载
powershell -ExecutionPolicy Bypass -File scripts\install-context-menu.ps1 -Uninstall
```

> 注：注册表写入 HKCU\Software\Classes（仅当前用户生效，无需管理员）；菜单项带图标（GUI 程序）并尽量靠上（Position=Top）。卸载会删除全部 3FZIP_* 菜单键。

## 使用

```
zip3f <COMMAND>

Commands:
  compress  压缩文件或文件夹
  extract   解压压缩包（按文件头自动识别格式）
  list      列出压缩包内容
```

### 压缩

```bash
# 文件夹 → zip（默认格式，输出到源同目录：mydir.zip）
zip3f compress mydir

# 指定输出与格式（按扩展名自动判断格式）
zip3f compress mydir -o out.tar.gz
zip3f compress mydir -o out.zip
zip3f compress mydir -o out.tar.xz

# 强制指定格式（不依赖扩展名）
zip3f compress mydir -o out.pkg --format tar.bz2

# 单文件压缩
zip3f compress file.txt -o file.txt.gz
zip3f compress file.txt -o file.txt.xz

# 加密压缩（仅 ZIP，AES-256）：解压时必须提供同一密码
zip3f compress mydir -o secret.zip -p 123456

# 加密 + 分卷
zip3f compress mydir -o secret.zip -p 123456 --split 100M
```

### 解压（自动识别格式）

```bash
# 解压到压缩包同目录、去掉扩展名的同名文件夹
zip3f extract archive.tar.gz

# 指定输出目录
zip3f extract archive.zip -o D:\data\out

# 加密 zip / 7z 输入密码解压
zip3f extract secret.zip -o out -p 123456
```

加密包的三种情形提示：未给密码 → `需要密码：该压缩包已加密`；密码错误 → `密码错误，请重新输入`；密码正确 → 正常解压。

### 列出内容

```bash
zip3f list archive.zip
```

## 安全特性

- **路径穿越防护（zip-slip）**：解压时拒绝包含 `../`、绝对路径、盘符前缀的非法条目，防止恶意压缩包越权写盘。
- **输出位置约束**：压缩输出不允许位于待压缩目录内部，避免自递归。

## 测试

```bash
powershell -ExecutionPolicy Bypass -File scripts\test-all.ps1
```

测试覆盖：10 种格式的压缩→解压→逐文件 SHA-256 内容比对、中文文件名、空目录、随机二进制数据、默认输出名、`list` 命令；7z 解压用 7-Zip 生成的样本单独验证（tools\7zr.exe），rar 解压用 7-Zip 引擎验证（tests\data\sample.rar + tools\7z.exe）。另含核心库集成测试（`cargo test --test smoke`）：多源压缩往返、ZIP AES-256 加密压缩/带密码解压/错误密码拒绝、三种压缩级别往返、解压预览目录树、rar 解压往返。

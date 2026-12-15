# 3F-ZIP automated round-trip verification
# Usage: powershell -ExecutionPolicy Bypass -File scripts\test-all.ps1
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$bin = Join-Path $root 'target\debug\zip3f.exe'
$testRoot = Join-Path $root 'testdata'
$outDir = Join-Path $root 'target\test-out'

function Compare-Dir {
    param([string]$a, [string]$b)
    $fa = Get-ChildItem $a -Recurse -File | ForEach-Object { $_.FullName.Substring($a.Length).TrimStart('\') }
    $fb = Get-ChildItem $b -Recurse -File | ForEach-Object { $_.FullName.Substring($b.Length).TrimStart('\') }
    if (($fa | Sort-Object) -join '|' -ne ($fb | Sort-Object) -join '|') {
        Write-Output "  FILE LIST DIFF"
        ($fa | Sort-Object) -join '|' | Write-Output
        Write-Output '  vs'
        ($fb | Sort-Object) -join '|' | Write-Output
        return $false
    }
    foreach ($rel in $fa) {
        $ha = (Get-FileHash (Join-Path $a $rel) -Algorithm SHA256).Hash
        $hb = (Get-FileHash (Join-Path $b $rel) -Algorithm SHA256).Hash
        if ($ha -ne $hb) { Write-Output "  HASH DIFF: $rel"; return $false }
    }
    return $true
}

# ---- prepare ----
if (Test-Path $outDir) { Remove-Item $outDir -Recurse -Force }
New-Item -ItemType Directory -Path $outDir -Force | Out-Null
if (Test-Path $testRoot) { Remove-Item $testRoot -Recurse -Force }
New-Item -ItemType Directory -Path "$testRoot\subdir\nested" -Force | Out-Null
New-Item -ItemType Directory -Path "$testRoot\empty_dir" -Force | Out-Null
Set-Content -Path "$testRoot\hello.txt" -Value "Hello 3F-ZIP!" -Encoding UTF8
Set-Content -Path "$testRoot\chinese-name.txt" -Value "chinese-content 中文 测试" -Encoding UTF8
Set-Content -Path "$testRoot\subdir\nested\deep.txt" -Value "deep file content`nline2" -Encoding UTF8
$rng = New-Object System.Random(42)
$bytes = New-Object byte[] (100 * 1024)
$rng.NextBytes($bytes)
[IO.File]::WriteAllBytes("$testRoot\subdir\data.bin", $bytes)

$fail = 0

# ---- folder archive formats ----
$formats = @('zip', 'tar', 'tar.gz', 'tar.bz2', 'tar.xz', 'tar.zst')
foreach ($fmt in $formats) {
    Write-Output "=== folder -> $fmt ==="
    $arc = Join-Path $outDir "testdata.$fmt"
    & $bin compress $testRoot -o $arc
    if ($LASTEXITCODE -ne 0) { Write-Output '  COMPRESS FAIL'; $fail++; continue }
    $extractDir = Join-Path $outDir "x-$fmt"
    & $bin extract $arc -o $extractDir
    if ($LASTEXITCODE -ne 0) { Write-Output '  EXTRACT FAIL'; $fail++; continue }
    if (Compare-Dir $testRoot (Join-Path $extractDir 'testdata')) { Write-Output '  PASS' }
    else { Write-Output '  MISMATCH'; $fail++ }
}

# ---- single-file formats ----
$single = @('gz', 'bz2', 'xz', 'zst')
foreach ($sf in $single) {
    Write-Output "=== single file -> .$sf ==="
    $arc = Join-Path $outDir "data.bin.$sf"
    & $bin compress "$testRoot\subdir\data.bin" -o $arc
    if ($LASTEXITCODE -ne 0) { Write-Output '  COMPRESS FAIL'; $fail++; continue }
    $outFile = Join-Path $outDir "data.bin"
    & $bin extract $arc -o $outFile
    if ($LASTEXITCODE -ne 0) { Write-Output '  EXTRACT FAIL'; $fail++; continue }
    $h1 = (Get-FileHash "$testRoot\subdir\data.bin" -Algorithm SHA256).Hash
    $h2 = (Get-FileHash $outFile -Algorithm SHA256).Hash
    if ($h1 -eq $h2) { Write-Output '  PASS' } else { Write-Output '  HASH MISMATCH'; $fail++ }
}

# ---- list ----
Write-Output '=== list zip ==='
& $bin list (Join-Path $outDir 'testdata.zip')

# ---- rar extract (7-Zip engine) ----
Write-Output '=== rar extract ==='
$rarSample = Join-Path $root 'tests\data\sample.rar'
if (Test-Path $rarSample) {
    $rarOut = Join-Path $outDir 'x-rar'
    & $bin extract $rarSample -o $rarOut
    if ($LASTEXITCODE -ne 0) { Write-Output '  EXTRACT FAIL'; $fail++ }
    elseif (Test-Path (Join-Path $rarOut 'sample-1_1.webp')) { Write-Output '  PASS' }
    else { Write-Output '  MISSING OUTPUT FILE'; $fail++ }
} else {
    Write-Output '  SKIP (no sample.rar)'
}

# ---- default output name ----
Write-Output '=== default output name (no -o) ==='
Copy-Item "$testRoot\hello.txt" (Join-Path $outDir 'auto.txt')
& $bin compress (Join-Path $outDir 'auto.txt')
if (Test-Path (Join-Path $outDir 'auto.txt.zip')) { Write-Output '  PASS' } else { Write-Output '  FAIL: no auto.txt.zip'; $fail++ }

Write-Output ''
if ($fail -eq 0) { Write-Output 'ALL TESTS PASSED' } else { Write-Output "FAILURES: $fail" }
exit $fail

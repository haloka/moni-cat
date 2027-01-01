# 在这台电脑上试动物园：临时的数据库和服务端，一只自己的猫，几只会自己打的陪练。
# 只用 127.0.0.1，不碰别的数据库。要先装好 Go、Rust 和 PostgreSQL（带 pgvector）。
#   pwsh -ExecutionPolicy Bypass -File docs\zoo\try.ps1          开始
#   pwsh -ExecutionPolicy Bypass -File docs\zoo\try.ps1 -Stop    结束，全部清掉
param(
    [switch]$Stop,
    [int]$Bots = 3,
    [int]$Secs = 180,
    [string]$Buildplay = (Join-Path $PSScriptRoot '..\..\..\buildplay'),
    [string]$Postgres = 'C:\Program Files\PostgreSQL\18\bin',
    [switch]$Quiet
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$dir = Join-Path $env:TEMP 'moni-zoo-try'
$hub = 'http://127.0.0.1:18223'

function Check([string]$what) { if ($LASTEXITCODE -ne 0) { throw "$what 没成功" } }

function Clear-All {
    $ours = @((Join-Path $dir 'bp-zoo.exe'), "$root\target\release\examples\bots.exe", "$root\target\release\moni-cat.exe")
    Get-CimInstance Win32_Process | Where-Object {
        $_.ExecutablePath -in $ours -and ($_.Name -ne 'moni-cat.exe' -or $_.CommandLine -like '*--zoo-profile try*')
    } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force }
    if (Test-Path "$dir\pg\postmaster.pid") { & "$Postgres\pg_ctl.exe" -D "$dir\pg" -m fast stop | Out-Null }
    Start-Sleep -Milliseconds 500
    $left = @(Get-ChildItem $env:TEMP -Directory -Filter 'moni-zoo-bot-*' | ForEach-Object FullName)
    foreach ($d in @($dir, "$env:APPDATA\MoniCat-try") + $left) { if (Test-Path $d) { Remove-Item $d -Recurse -Force } }
    Add-Type -Namespace Zoo -Name Cred -MemberDefinition '[DllImport("advapi32.dll", CharSet=CharSet.Unicode)] public static extern bool CredDeleteW(string target, uint type, uint flags);'
    [Zoo.Cred]::CredDeleteW('MoniCat Zoo/try', 1, 0) | Out-Null
}

Clear-All
if ($Stop) { '已经全部停掉、清掉。'; return }

New-Item -ItemType Directory $dir | Out-Null
'编译（第一次要几分钟）……'
Push-Location $Buildplay
try { go build -o "$dir\bp-zoo.exe" ./cmd/bp; Check 'buildplay 编译' } finally { Pop-Location }
Push-Location $root
try { cargo build --release -q -p moni-cat -p moni-net --bin moni-cat --example bots; Check 'moni-cat 编译' } finally { Pop-Location }

'起临时数据库和服务端……'
& "$Postgres\initdb.exe" -U postgres -A trust -E UTF8 --locale=C -D "$dir\pg" *> "$dir\initdb.log"; Check 'initdb'
Start-Process "$Postgres\pg_ctl.exe" -WindowStyle Hidden -ArgumentList "-D `"$dir\pg`" -l `"$dir\pg.log`" -o `"-p 55473 -c listen_addresses=127.0.0.1 -c fsync=off`" start"
$wait = 0
do {
    Start-Sleep -Milliseconds 300
    if (++$wait -gt 100) { throw "数据库没起来，看 $dir\pg.log" }
    & "$Postgres\pg_isready.exe" -h 127.0.0.1 -p 55473 -q
} until ($LASTEXITCODE -eq 0)
& "$Postgres\createdb.exe" -U postgres -h 127.0.0.1 -p 55473 zoo; Check 'createdb'
$env:BP_DATABASE_URL = $env:BP_MIGRATE_DATABASE_URL = 'postgres://postgres@127.0.0.1:55473/zoo?sslmode=disable'
& "$dir\bp-zoo.exe" migrate *> "$dir\migrate.log"; Check '建表'
$keys = & "$dir\bp-zoo.exe" admin ime keygen
$env:BP_IME_CLIENT_KEY = ($keys | Select-String '^BP_IME_CLIENT_KEY=(.+)$').Matches[0].Groups[1].Value
$pub = ($keys | Select-String '^MNIME_CLIENT_PUBKEY=(.+)$').Matches[0].Groups[1].Value
$env:BP_HTTP_ADDR = '127.0.0.1:18223'
$env:BP_IDENTITY_SITE_URL = $hub
Start-Process "$dir\bp-zoo.exe" -ArgumentList 'serve', 'ime' -WindowStyle Hidden -RedirectStandardOutput "$dir\server.log" -RedirectStandardError "$dir\server.err"
$wait = 0
while ($true) {
    try { Invoke-WebRequest "$hub/healthz" -UseBasicParsing -TimeoutSec 2 | Out-Null; break } catch { Start-Sleep -Milliseconds 300 }
    if (++$wait -gt 60) { throw "服务端没起来，看 $dir\server.log" }
}
$made = & "$dir\bp-zoo.exe" admin zoo create-room -name try -secs $Secs 2> "$dir\room.log"
$code = ($made | Select-String '^code (\S+)').Matches[0].Groups[1].Value

if ($Bots -gt 0) {
    Start-Process "$root\target\release\examples\bots.exe" -ArgumentList $hub, $pub, $code, $Bots, 1800 -WindowStyle Hidden -RedirectStandardOutput "$dir\bots.log" -RedirectStandardError "$dir\bots.err"
}
$cat = @('--zoo-profile', 'try', '--zoo-hub', $hub, '--zoo-key', $pub, '--zoo-log', "`"$dir\cat.log`"")
if ($Quiet) { $cat += '--zoo-quiet' }
Start-Process "$root\target\release\moni-cat.exe" -ArgumentList ($cat + @('--zoo-code', $code, '--zoo-name', 'me'))
@"

好了。房间码 $code，$Bots 只陪练半小时后自己走。
右键点猫（或托盘图标）打开菜单，在动物园那一栏选「应战」，再选「开一局」。
单击 Ctrl+Alt 发射，按住 1 秒放大招。

关掉猫以后再打开，等级还在：
& '$root\target\release\moni-cat.exe' $($cat -join ' ')

结束时：pwsh -ExecutionPolicy Bypass -File "$PSCommandPath" -Stop
"@

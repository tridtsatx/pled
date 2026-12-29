# Pled Harness installer for Windows (the binary is `pled.exe`): picks the build for this CPU,
# checks its sha256 and installs it. Also updates and uninstalls.
#   irm https://pled.sh | iex
#   iex "& {$(irm https://pled.sh)} [install|update|uninstall] [--yes] [--purge]"
#   (not [scriptblock]::Create: ConstrainedLanguage refuses it)
# Environment: PLED_INSTALL_BASE (downloads, default https://pled.sh), PLED_CHANNEL (stable|nightly),
# PLED_VARIANT (windows-v3|windows-v2), PLED_VERSION (default: the newest published), PLED_INSTALL_DIR
# (default %LOCALAPPDATA%\Programs\Pled), PLED_DESKTOP (1: always add the Start-menu shortcut and the pled:// link handler,
# 0: never; default: add it, since a Windows session always has a desktop).
# Needs no admin: the binary goes under %LOCALAPPDATA% and PATH is the user's (HKCU:\Environment).
# Works in Windows PowerShell 5.1 and PowerShell 7, also in ConstrainedLanguage mode (Smart App
# Control, WDAC): cmdlets and core types only, no Add-Type, COM or .NET method calls. The Windows
# side (user PATH, Start-menu shortcut, pled:// handler, "Installed apps" entry, and the whole
# uninstall) is done by the downloaded binary: `pled.exe windows-integration install|uninstall`.
# Everything lives in Main(), so a truncated download runs nothing.
$ErrorActionPreference = 'Stop'

# Set by Read-Args / Main; the env overrides are read in Main, never at parse time.
$script:BASE = 'https://pled.sh'
$script:CHANNEL = 'stable'
$script:CMD = 'install'
$script:YES = $false
$script:PURGE = $false
$script:VERSION = ''
$script:INSTALL_DIR = ''
$script:DESKTOP = ''
$script:TMP = ''
$script:FILES = @()

# --- output --------------------------------------------------------------------------------------

# Everything goes to the host: stdout may be the pipe that carries this script.
function Say([string]$Message) { Write-Host "pled-install: $Message" }

# A finished step, the shape of install.sh's "  + Label  detail".
function Ok([string]$Label, [string]$Detail) {
    Write-Host ("  {0} {1,-9} {2}" -f '+', $Label, $Detail)
}

function Warn([string]$Message) {
    Write-Host "pled-install: warning: $Message" -ForegroundColor Yellow
}

function Hint([string]$Message) { Write-Host "pled-install: $Message" }

# Stops the script. A throw, not `exit`: under `irm | iex` an exit would close the user's
# session, while a throw still ends a `-File` run with exit code 1.
function Die([string]$Message) { throw "pled-install: $Message" }

# --- arguments -----------------------------------------------------------------------------------

function Show-Usage {
    @'
Pled Harness installer (Windows)

Usage: irm https://pled.sh | iex
       iex "& {$(irm https://pled.sh)} [command] [options]"

Commands:
  install      install the newest build (the default)
  update       install the newest build over the installed one when it is newer
  uninstall    remove pled.exe, its PATH entry, Start-menu shortcut, pled:// link handler and
               Installed apps entry (also: remove, delete)

Options:
  --channel <name>  release channel: stable (default) or nightly
  --yes             answer yes to every question
  --purge           with uninstall: delete only known Pled Harness settings and data
  -h, --help        show this text

Environment: PLED_INSTALL_DIR, PLED_INSTALL_BASE, PLED_CHANNEL, PLED_VARIANT, PLED_VERSION, PLED_DESKTOP.
'@ | Write-Host
}

# Fills CMD, CHANNEL, YES and PURGE; anything unknown prints the usage and exits 2.
function Read-Args([string[]]$ArgList) {
    $given = 0
    for ($i = 0; $i -lt $ArgList.Count; $i++) {
        $a = $ArgList[$i]
        switch -Regex ($a) {
            '^(install|update)$' { $script:CMD = $a; $given++; continue }
            '^(uninstall|remove|delete)$' { $script:CMD = 'uninstall'; $given++; continue }
            '^--channel$' {
                if ($i + 1 -ge $ArgList.Count) { Say '--channel needs stable or nightly'; Show-Usage; exit 2 }
                $i++
                $script:CHANNEL = $ArgList[$i].ToLowerInvariant()
                continue
            }
            '^--channel=(.+)$' { $script:CHANNEL = $Matches[1].ToLowerInvariant(); continue }
            '^--yes$' { $script:YES = $true; continue }
            '^--purge$' { $script:PURGE = $true; continue }
            '^(-h|--help)$' { Show-Usage; exit 0 }
            default { Say "unknown argument: $a"; Show-Usage; exit 2 }
        }
    }
    if ($given -gt 1) { Say 'one command at a time'; Show-Usage; exit 2 }
    if ($script:CHANNEL -notin 'stable', 'nightly') {
        Say "unknown channel: $script:CHANNEL (expected stable or nightly)"; Show-Usage; exit 2
    }
    if ($script:PURGE -and $script:CMD -ne 'uninstall') {
        Say '--purge goes with uninstall'; Show-Usage; exit 2
    }
}

# --- the platform --------------------------------------------------------------------------------

# $true in FullLanguage; $false where policy (Smart App Control, WDAC, AppLocker) locks this
# session to ConstrainedLanguage, which allows no .NET calls and no Add-Type.
function Test-FullLanguage {
    return $ExecutionContext.SessionState.LanguageMode -eq 'FullLanguage'
}

# 5.1 may still offer TLS 1.0/1.1 to the server: ask for 1.2 (7 already does). Setting it is a
# .NET call: in ConstrainedLanguage the system default (TLS 1.2+ on supported Windows) stays.
function Enable-Tls12 {
    if ($PSVersionTable.PSEdition -eq 'Desktop' -and (Test-FullLanguage)) {
        $proto = [Net.ServicePointManager]::SecurityProtocol
        [Net.ServicePointManager]::SecurityProtocol = $proto -bor [Net.SecurityProtocolType]::Tls12
    }
}

# Stops unless this is x86_64 Windows: ARM64 and 32-bit PowerShell have no build.
function Assert-X64 {
    $arch = $env:PROCESSOR_ARCHITECTURE
    $native = $env:PROCESSOR_ARCHITEW6432
    if ($arch -eq 'ARM64' -or $native -eq 'ARM64') {
        Die 'only x86_64 Windows builds exist; this is ARM64'
    }
    # A 32-bit process on 64-bit Windows reports x86 here (and AMD64 in PROCESSOR_ARCHITEW6432).
    if ($arch -ne 'AMD64') {
        Die "only x86_64 Windows builds exist, and this is a 32-bit PowerShell ($arch); run the 64-bit one"
    }
}

# $true / $false: whether the CPU has AVX2 (IsProcessorFeaturePresent(40),
# PF_AVX2_INSTRUCTIONS_AVAILABLE); $null when ConstrainedLanguage forbids asking. The baseline
# build is then installed, and pled's own update moves to the AVX2 build at the next release
# (it checks the CPU itself).
function Test-Avx2 {
    if (-not (Test-FullLanguage)) { return $null }
    # Members only: a `using` line here does not compile (C# allows it only above a type).
    Add-Type -Namespace Pled -Name Cpu -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("kernel32.dll")]
public static extern bool IsProcessorFeaturePresent(uint feature);
'@
    return [Pled.Cpu]::IsProcessorFeaturePresent(40)
}

# --- fetching ------------------------------------------------------------------------------------

# The body of $Url as text.
function Fetch-Text([string]$Url) {
    return (Invoke-WebRequest -UseBasicParsing -Uri $Url).Content
}

# Downloads $Url into $Path with a progress bar. Windows 10 1803+ ships curl.exe, whose bar costs
# nothing; Windows PowerShell's own bar slows the download many times over, so the fallback
# (no curl.exe) downloads silently.
function Fetch-File([string]$Url, [string]$Path) {
    $curl = Join-Path $env:SystemRoot 'System32\curl.exe'
    if (Test-Path -LiteralPath $curl) {
        & $curl --fail --location --progress-bar --retry 2 --output $Path $Url
        if ($LASTEXITCODE -ne 0) { throw "curl.exe exited with $LASTEXITCODE" }
        return
    }
    $old = $ProgressPreference
    $ProgressPreference = 'SilentlyContinue'
    try {
        Invoke-WebRequest -UseBasicParsing -Uri $Url -OutFile $Path
    } finally {
        $ProgressPreference = $old
    }
}

# --- the listing ---------------------------------------------------------------------------------

# The files of downloads.json: objects with name, size and sha256.
function Read-Listing([string]$Json) {
    $parsed = $Json | ConvertFrom-Json
    return @($parsed.files)
}

# Splits pled-harness-<version>-x86_64-windows-<variant>.(zip|exe) into @(version, variant), the variant
# as the installer names it (windows-v3): @() otherwise. Filters by channel when specified.
function Split-Name([string]$Name, [string]$Channel = '') {
    if ($Name -match '^pled-harness-([0-9][0-9.]*(?:-nightly\.[0-9]+(?:\.[0-9A-Za-z]+)?)?)-x86_64-windows-(v[0-9]+)\.(zip|exe)$') {
        $ver = $Matches[1]
        $isNightly = $ver -like '*-nightly.*'
        if ($Channel -eq 'nightly' -and -not $isNightly) { return @() }
        if ($Channel -eq 'stable' -and $isNightly) { return @() }
        return , @($ver, "windows-$($Matches[2])")
    }
    return @()
}

# Splits a version string into (coreParts, nightlyStampParts_or_empty).
function Split-VersionParts([string]$V) {
    $core = $V
    $nightly = @()
    if ($V -match '^([0-9.]+)-nightly\.([0-9]+)(?:\.([0-9A-Za-z]+))?$') {
        $core = $Matches[1]
        $nightly = @($Matches[2])
        if ($Matches[3]) { $nightly += $Matches[3] }
    }
    return , @(@($core -split '\.'), $nightly)
}

# $true when version $A is newer than $B (numeric per part; nightly sorts after stable of same core,
# comparing all stamp parts, matching pled-harness-types::update).
function Test-Newer([string]$A, [string]$B) {
    $pa = Split-VersionParts $A
    $pb = Split-VersionParts $B
    $x = $pa[0]; $y = $pb[0]
    $n = $x.Count
    if ($y.Count -gt $n) { $n = $y.Count }
    for ($i = 0; $i -lt $n; $i++) {
        $xi = if ($i -lt $x.Count) { [int]('0' + $x[$i]) } else { 0 }
        $yi = if ($i -lt $y.Count) { [int]('0' + $y[$i]) } else { 0 }
        if ($xi -ne $yi) { return $xi -gt $yi }
    }
    $na = $pa[1]; $nb = $pb[1]
    if ($na.Count -eq 0 -and $nb.Count -eq 0) { return $false }
    if ($na.Count -gt 0 -and $nb.Count -eq 0) { return $true }
    if ($na.Count -eq 0 -and $nb.Count -gt 0) { return $false }
    $sn = $na.Count
    if ($nb.Count -gt $sn) { $sn = $nb.Count }
    for ($i = 0; $i -lt $sn; $i++) {
        $sa = if ($i -lt $na.Count) { [string]$na[$i] } else { '0' }
        $sb = if ($i -lt $nb.Count) { [string]$nb[$i] } else { '0' }
        if ($sa -match '^[0-9]+$' -and $sb -match '^[0-9]+$') {
            if ([int64]$sa -ne [int64]$sb) { return [int64]$sa -gt [int64]$sb }
        } elseif ($sa -ne $sb) {
            return ([string]::CompareOrdinal($sa, $sb) -gt 0)
        }
    }
    return $false
}

# The highest version listed for $Variant on the active channel, or ''.
function Newest-Version($Files, [string]$Variant) {
    $best = ''
    foreach ($f in $Files) {
        $pair = Split-Name ([string]$f.name) $script:CHANNEL
        if ($pair.Count -ne 2 -or $pair[1] -ne $Variant) { continue }
        if ($best -eq '' -or (Test-Newer $pair[0] $best)) { $best = $pair[0] }
    }
    return $best
}

# The size the listing gives $Name, or $null.
function Listed-Size($Files, [string]$Name) {
    foreach ($f in $Files) { if ($f.name -eq $Name) { return $f.size } }
    return $null
}

# --- installing ----------------------------------------------------------------------------------

# The sha256 of $Path in lowercase hex. Get-FileHash is a script function of a Windows
# module: trusted under Smart App Control or WDAC, but where the whole session is locked to
# ConstrainedLanguage it cannot run, and certutil (always on Windows) does the same job.
function Get-Sha256([string]$Path) {
    try { return (Get-FileHash -Algorithm SHA256 -LiteralPath $Path).Hash.ToLowerInvariant() }
    catch { }
    foreach ($line in @(& certutil.exe -hashfile $Path SHA256 2>$null)) {
        # Older Windows print the digest as space-separated bytes.
        $hex = $line -replace '\s', ''
        if ($hex -match '^[0-9a-fA-F]{64}$') { return $hex.ToLowerInvariant() }
    }
    Die "cannot compute the sha256 of $Path"
}

function Get-DownloadPrefix {
    if ($script:CHANNEL -eq 'nightly') { return "$script:BASE/download/nightly" }
    return "$script:BASE/download"
}

function Get-ListingUrl {
    if ($script:CHANNEL -eq 'nightly') { return "$script:BASE/download/nightly/" }
    return "$script:BASE/downloads.json"
}

function Fetch-ListingJson([string]$Url) {
    return (Invoke-WebRequest -UseBasicParsing -Headers @{ Accept = 'application/json' } -Uri $Url).Content
}

# Downloads $File into $TMP and checks it against its .sha256; stops on any difference.
function Get-File([string]$File) {
    $prefix = Get-DownloadPrefix
    $size = Listed-Size $script:FILES $File
    $sizeText = if ($null -eq $size) { '' } else { '{0:N1} MiB' -f ($size / 1MB) }
    try { Fetch-File "$prefix/$File" $script:TMP }
    catch { Die "download of $File failed: $($_.Exception.Message)" }
    Ok 'Download' "$File $sizeText"
    try { $sumfile = Fetch-Text "$prefix/$File.sha256" }
    catch { Die "download of $File.sha256 failed: $($_.Exception.Message)" }
    $expected = ($sumfile.Trim() -split '\s+')[0].ToLowerInvariant()
    if ($expected -notmatch '^[0-9a-f]{64}$') { Die "$File.sha256 is not a sha256 digest" }
    $actual = Get-Sha256 $script:TMP
    if ($actual -ne $expected) {
        Die "sha256 mismatch for $File (expected $expected, got $actual); nothing installed"
    }
    Ok 'Verify' "sha256 $($actual.Substring(0, 12))... matches"
}

# The install dir: PLED_INSTALL_DIR, else %LOCALAPPDATA%\Programs\Pled.
function Pick-Dir {
    if ($script:INSTALL_DIR) { return $script:INSTALL_DIR.TrimEnd('\', '/') }
    if (-not $env:LOCALAPPDATA) { Die 'LOCALAPPDATA is not set; set PLED_INSTALL_DIR' }
    return Join-Path $env:LOCALAPPDATA 'Programs\Pled'
}

# The installed pled.exe: in PLED_INSTALL_DIR when that is set (and only there, so a test never
# touches the real one), else the one on PATH, else the default dir's. '' when there is none.
function Find-Installed {
    if ($script:INSTALL_DIR) {
        $cand = Join-Path ($script:INSTALL_DIR.TrimEnd('\', '/')) 'pled.exe'
        if (Test-Path -LiteralPath $cand) { return $cand }
        return ''
    }
    $onPath = Get-Command pled.exe -CommandType Application -ErrorAction SilentlyContinue |
        Select-Object -First 1
    $cand = Join-Path (Pick-Dir) 'pled.exe'
    if ($onPath -and (Test-Harness $onPath.Source)) { return $onPath.Source }
    if (Test-Path -LiteralPath $cand) { return $cand }
    if ($onPath) { return $onPath.Source }
    return ''
}

# Inspect the existing file before running even --version. The IDE also has a
# pled.exe; only Harness implements these hidden subcommands. Skip reparse points.
function Test-Harness([string]$Path) {
    $file = Get-Item -LiteralPath $Path -Force
    return (-not $file.PSIsContainer -and -not ($file.Attributes -band 1024) -and
        (Select-String -LiteralPath $Path -Encoding UTF8 -SimpleMatch -Quiet -Pattern 'windows-integration') -and
        (Select-String -LiteralPath $Path -Encoding UTF8 -SimpleMatch -Quiet -Pattern 'mcp-bridge'))
}

function Assert-Harness([string]$Path) {
    if (-not (Test-Harness $Path)) { Die "refusing to use ${Path}: not a Pled Harness installation" }
}

# The version pled.exe at $Path reports ("pled 1.2.0" or "pled 1.3.1-nightly.20261229+abc" -> base version), '' when it cannot run.
function Installed-Version([string]$Path) {
    try { $line = & $Path --version 2>$null | Select-Object -First 1 } catch { return '' }
    if (-not $line) { return '' }
    $tok = (($line -split '\s+')[1] -split '\+')[0]
    return ($tok -split '[^0-9A-Za-z.-]')[0]
}

# Hands the Windows side to the installed binary: user PATH, Start-menu shortcut, pled://
# handler and the "Installed apps" entry. PLED_DESKTOP=0 leaves out the shortcut and the
# handler. Then puts $Dir on this session's PATH too (a running shell keeps what it read).
function Register-Windows([string]$Exe, [string]$Dir, $flags) {
    & $Exe windows-integration install @flags
    if ($LASTEXITCODE -ne 0) {
        Die "pled.exe is installed at $Exe, but registering it with Windows failed (see above)"
    }
    $want = $Dir.TrimEnd('\')
    if (@($env:Path -split ';' | Where-Object { $_.TrimEnd('\') -eq $want }).Count -eq 0) {
        $env:Path = "$Dir;$env:Path"
    }
}

# Moves $From to $Dest. Windows cannot replace a running .exe, so an existing one is renamed to
# pled.exe.old first (the trick self-update uses; pled.exe deletes its .old files on the next
# start). An .old a still-running daemon holds stays; the next free pled.exe.old.<n> is used.
function Move-IntoPlace([string]$From, [string]$Dest, [bool]$CheckHarness = $true) {
    $old = $null
    foreach ($n in 0..8) {
        $candidate = if ($n -eq 0) { "$Dest.old" } else { "$Dest.old.$n" }
        if (-not $old -and -not (Test-Path -LiteralPath $candidate)) { $old = $candidate }
    }
    if (-not $old) { Die "cannot replace $Dest; stop pled.exe and run again (nothing installed)" }
    $renamed = $false
    if (Test-Path -LiteralPath $Dest) {
        if ($CheckHarness) { Assert-Harness $Dest }
        try {
            Move-Item -LiteralPath $Dest -Destination $old
            $renamed = $true
        } catch {
            Die "cannot replace $Dest; stop pled.exe and run again (nothing installed)"
        }
    }
    try {
        Move-Item -LiteralPath $From -Destination $Dest
    } catch {
        if ($renamed) { Move-Item -LiteralPath $old -Destination $Dest -ErrorAction SilentlyContinue }
        Die "cannot install to $Dest"
    }
}

function Do-Install {
    # 1. The CPU and the build it gets.
    Assert-X64
    $avx2 = $null
    if ($env:PLED_VARIANT) { $variant = $env:PLED_VARIANT }
    else {
        $avx2 = Test-Avx2
        if ($avx2) { $variant = 'windows-v3' } else { $variant = 'windows-v2' }
    }
    if ($variant -notin 'windows-v3', 'windows-v2') {
        Die 'PLED_VARIANT must be windows-v3 or windows-v2'
    }
    Ok 'System' "Windows x86_64"
    if ($env:PLED_VARIANT) { Ok 'Build' "$variant (PLED_VARIANT)" }
    elseif ($avx2) { Ok 'Build' 'AVX2 -> v3 build' }
    elseif ($null -eq $avx2) { Ok 'Build' 'v2 baseline build (ConstrainedLanguage cannot check AVX2; pled update picks the AVX2 build later)' }
    else { Ok 'Build' 'no AVX2 -> v2 baseline build' }

    # 2. The version: pinned, or the newest the listing has for this variant.
    $listingUrl = Get-ListingUrl
    if (-not $script:VERSION) {
        try { $script:FILES = Read-Listing (Fetch-ListingJson $listingUrl) }
        catch { Die "cannot read ${listingUrl}: $($_.Exception.Message)" }
        $script:VERSION = Newest-Version $script:FILES $variant
        $found = if ($script:CHANNEL -eq 'nightly') { 'newest nightly' } else { 'newest published' }
        # No AVX2 build published (yet): the baseline build runs on every x86_64 CPU, and
        # pled update moves to the AVX2 build once one appears.
        if (-not $script:VERSION -and $variant -eq 'windows-v3' -and -not $env:PLED_VARIANT) {
            $variant = 'windows-v2'
            $script:VERSION = Newest-Version $script:FILES $variant
            $found = 'newest published; no AVX2 build yet, using the baseline one'
        }
    } else {
        $found = 'pinned by PLED_VERSION'
        # Only for the download size; a pinned version works without the listing.
        try { $script:FILES = Read-Listing (Fetch-ListingJson $listingUrl) } catch { $script:FILES = @() }
    }
    if (-not $script:VERSION) { Die "no pled build for $variant is published at $script:BASE" }
    if ($script:VERSION -match '[^0-9A-Za-z._-]') { Die "bad version: $script:VERSION" }
    $bundleName = "pled-harness-$script:VERSION-x86_64-$variant.zip"
    $legacyName = "pled-harness-$script:VERSION-x86_64-$variant.exe"
    $isBundle = $false
    if ($null -ne (Listed-Size $script:FILES $bundleName)) {
        $name = $bundleName
        $isBundle = $true
    } elseif ($script:FILES | Where-Object { $_.name -eq $bundleName }) {
        $name = $bundleName
        $isBundle = $true
    } else {
        $name = $legacyName
    }
    Ok 'Version' "$script:VERSION ($found)"

    # 3. Where it goes; an update first checks whether it is needed.
    $verb = 'Installed'
    if ($script:CMD -eq 'update') {
        $dest = Find-Installed
        if (-not $dest) {
            Die 'pled is not installed; run without update to install it'
        }
        Assert-Harness $dest
        $curv = Installed-Version $dest
        if ($curv) { Ok 'Installed' "pled $curv" } else { Ok 'Installed' $dest }
        $curCh = if ($curv -like '*-nightly.*') { 'nightly' } else { 'stable' }
        if (-not $curv) {
            Warn "cannot read the version of $dest; installing $script:VERSION over it"
        } elseif ($env:PLED_VERSION -or $curCh -ne $script:CHANNEL) {
            # A pinned version or channel switch is installed unless it is the exact version already there.
            if ($curv -eq $script:VERSION) { Hint "pled $curv is up to date"; return }
        } elseif (-not (Test-Newer $script:VERSION $curv)) {
            Hint "pled $curv is up to date"; return
        }
        $dir = Split-Path -Parent $dest
        $verb = 'Updated'
    } else {
        $dir = Pick-Dir
        $dest = Join-Path $dir 'pled.exe'
        if (Test-Path -LiteralPath $dest) { Assert-Harness $dest }
    }
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    if (Test-Path -LiteralPath $dest -PathType Container) { Die "$dest is a directory" }

    # 4. Download beside the target (same volume: the move is a rename), check, then move in.
    $ext = if ($isBundle) { '.zip' } else { '.exe' }
    $script:TMP = Join-Path $dir ".pled-install-$PID-$(Get-Random)$ext"
    Say "installing $name"
    Get-File $name
    $stage = ''
    try {
        if ($isBundle) {
            $stage = Join-Path $dir ".pled-bundle-$PID-$(Get-Random)"
            New-Item -ItemType Directory -Force -Path $stage | Out-Null
            Expand-Archive -LiteralPath $script:TMP -DestinationPath $stage -Force
            $candidate = Join-Path $stage 'pled.exe'
            if (-not (Test-Path -LiteralPath $candidate)) { Die "$name holds no pled.exe" }
        } else {
            $candidate = $script:TMP
        }
        $check = ''
        $code = 1
        try {
            $check = (& $candidate --version 2>$null | Select-Object -First 1)
            $code = $LASTEXITCODE
        } catch { }
        if ($code -ne 0 -or -not $check) { Die "the new $name does not run on this machine" }
        Ok 'Check' "$check runs on this machine"
        # Ask the verified binary before replacing anything. Check again at registration.
        $flags = @()
        if ($script:DESKTOP -eq '0') { $flags += '--no-shortcut', '--no-url-handler' }
        & $candidate windows-integration install --check-only --dir $dir @flags
        if ($LASTEXITCODE -ne 0) { Die 'Windows integration check failed; nothing installed' }
        if ($isBundle) {
            foreach ($companion in @('pled-daemon.exe', 'pled-doc-worker.exe')) {
                $src = Join-Path $stage $companion
                if (Test-Path -LiteralPath $src) {
                    Move-IntoPlace $src (Join-Path $dir $companion) $false
                }
            }
            Move-IntoPlace $candidate $dest $true
            Remove-Item -LiteralPath $script:TMP -Force -ErrorAction SilentlyContinue
        } else {
            Move-IntoPlace $script:TMP $dest $true
        }
        $script:TMP = ''
    } finally {
        if ($stage -and (Test-Path -LiteralPath $stage)) {
            Remove-Item -LiteralPath $stage -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
    Ok 'Install' $dir
    Hint "installed $check at $dest"

    # 5. PATH, the Start-menu shortcut, the pled:// link handler and the Installed apps entry.
    Register-Windows $dest $dir $flags
    Write-Host ''
    Write-Host "  $verb $check at $dest"
}

# --- uninstalling --------------------------------------------------------------------------------

# The pled data dirs that exist: config under %APPDATA%, data/state/cache under %LOCALAPPDATA%
# (see pled-harness-config paths.rs).
function Pled-Dirs {
    $found = @()
    foreach ($base in @($env:APPDATA, $env:LOCALAPPDATA)) {
        if ($base) {
            $d = Join-Path $base 'Pled'
            if ((Test-Path -LiteralPath $d) -and $found -notcontains $d) { $found += $d }
        }
    }
    return $found
}

# Asks QUESTION [y/N]; --yes answers yes.
function Confirm([string]$Question) {
    if ($script:YES) { return $true }
    $answer = Read-Host "  $Question [y/N]"
    return $answer -match '^(y|yes)$'
}

function Do-Uninstall {
    $dest = Find-Installed
    if (-not $dest) {
        Say 'nothing to remove: pled is not installed'
        return
    }
    Assert-Harness $dest
    # Pre-coexistence builds remove foreign handlers even without --purge and
    # recursively delete shared profiles with it. Never delegate to those builds.
    $help = & $dest windows-integration install --help
    if ($LASTEXITCODE -ne 0 -or -not ($help -match '--check-only')) {
        Die 'update Pled Harness before uninstalling: this version cannot preserve shared IDE data'
    }
    # --purge: list the user data and ask before pled.exe deletes it.
    $flags = @()
    if ($script:PURGE) {
        $all = Pled-Dirs
        if ($all.Count -eq 0) {
            Hint 'no pled config, data, state or cache directories to delete'
        } else {
            Say '--purge would delete known Pled Harness files under:'
            $all | ForEach-Object { Write-Host "    $_" }
            if (Confirm 'Delete Harness settings, logins and sessions?') {
                $flags += '--purge'
            } else {
                Hint 'kept those directories'
            }
        }
    }
    # pled.exe stops its daemon, removes what the install registered and then itself.
    & $dest windows-integration uninstall @flags
    if ($LASTEXITCODE -ne 0) { Die "uninstalling $dest failed (see above)" }
    Say 'uninstalled'
}

# --- main ----------------------------------------------------------------------------------------

function Main([string[]]$ArgList) {
    Enable-Tls12
    # Read PLED_CHANNEL before CLI args so explicit --channel always wins over the environment.
    if ($env:PLED_CHANNEL) { $script:CHANNEL = $env:PLED_CHANNEL.ToLowerInvariant() }
    Read-Args $ArgList
    if ($env:PLED_INSTALL_BASE) { $script:BASE = $env:PLED_INSTALL_BASE }
    $script:BASE = $script:BASE.TrimEnd('/')
    if ($script:CHANNEL -notin 'stable', 'nightly') { Die 'PLED_CHANNEL must be stable or nightly' }
    if ($env:PLED_VERSION) { $script:VERSION = $env:PLED_VERSION }
    if ($env:PLED_INSTALL_DIR) { $script:INSTALL_DIR = $env:PLED_INSTALL_DIR }
    if ($null -ne $env:PLED_DESKTOP) { $script:DESKTOP = $env:PLED_DESKTOP }
    if ($script:DESKTOP -notin '', '0', '1') { Die 'PLED_DESKTOP must be 0 or 1' }
    if ($script:BASE -match '^http://') {
        Warn "$script:BASE is plain http; the sha256 comes from the same server"
    } elseif ($script:BASE -notmatch '^https://') {
        Die 'PLED_INSTALL_BASE must start with https:// or http://'
    }
    try {
        if ($script:CMD -eq 'uninstall') { Do-Uninstall } else { Do-Install }
    } finally {
        if ($script:TMP -and (Test-Path -LiteralPath $script:TMP)) {
            Remove-Item -LiteralPath $script:TMP -Force -ErrorAction SilentlyContinue
        }
    }
}

Main $args

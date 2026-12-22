# poo installer for Windows (experimental: there poo scans and reports, and deletes nothing).
#   irm poo.morajabi.com/install.ps1 | iex
#   $env:POO_INSTALL_DIR   where poo.exe goes (default %LOCALAPPDATA%\Programs\poo)
#   $env:POO_RELEASES_URL  the release download folder (default: the latest GitHub release)
# Checks the zip against the release's SHA256SUMS and adds the folder to your user PATH.
# Run it again to update: poo does not update itself on Windows yet.
# In its own scope: `iex` would otherwise leave its variables and settings in your session.
& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    $base = if ($env:POO_RELEASES_URL) { $env:POO_RELEASES_URL.TrimEnd('/') } else { 'https://github.com/morajabi/poo/releases/latest/download' }
    $dir = if ($env:POO_INSTALL_DIR) { $env:POO_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA 'Programs\poo' }
    $zip = 'poo-x86_64-pc-windows-msvc.zip'
    $tmp = Join-Path ([IO.Path]::GetTempPath()) "poo-install-$([guid]::NewGuid())"
    New-Item -ItemType Directory $tmp | Out-Null
    try {
        Invoke-WebRequest "$base/$zip" -OutFile "$tmp\$zip" -UseBasicParsing
        Invoke-WebRequest "$base/SHA256SUMS" -OutFile "$tmp\SHA256SUMS" -UseBasicParsing
        $line = Get-Content "$tmp\SHA256SUMS" | Where-Object { $_ -match "^[0-9a-fA-F]{64}\s+\*?$([regex]::Escape($zip))$" } | Select-Object -First 1
        if (-not $line) { throw "poo install: no checksum for $zip in SHA256SUMS" }
        $want = ($line -split '\s+')[0].ToLower()
        $got = (Get-FileHash "$tmp\$zip" -Algorithm SHA256).Hash.ToLower()
        if ($got -ne $want) { throw "poo install: checksum mismatch (expected $want, got $got)" }
        Expand-Archive "$tmp\$zip" -DestinationPath "$tmp\x"
        $new = Get-ChildItem "$tmp\x" -Recurse -Filter poo.exe | Select-Object -First 1
        if (-not $new) { throw "poo install: the archive has no poo.exe" }

        New-Item -ItemType Directory -Force $dir | Out-Null
        $exe = Join-Path $dir 'poo.exe'
        # A running poo.exe cannot be overwritten, but it can be moved aside.
        Remove-Item -Force "$exe.old" -ErrorAction SilentlyContinue
        if (Test-Path $exe) { Move-Item -Force $exe "$exe.old" }
        try { Copy-Item $new.FullName $exe } catch { if (Test-Path "$exe.old") { Move-Item -Force "$exe.old" $exe }; throw }
        $v = & $exe --version
        if ($LASTEXITCODE -ne 0) {
            if (Test-Path "$exe.old") { Move-Item -Force "$exe.old" $exe }
            throw "poo install: the new poo.exe does not run on this machine (the old one is back)"
        }
        Write-Output "Installed $v in $dir"

        # The user PATH, read and written raw so %VARIABLES% in it and its registry type stay as they were.
        $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
        $path = [string]$key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
        if (($path -split ';') -notcontains $dir) {
            $kind = if ($key.GetValueNames() -contains 'Path') { $key.GetValueKind('Path') } else { 'ExpandString' }
            $key.SetValue('Path', ((@($path.TrimEnd(';'), $dir) | Where-Object { $_ }) -join ';'), $kind)
            # Setting any user variable makes Windows tell new terminals that PATH changed.
            [Environment]::SetEnvironmentVariable('POO_INSTALL_PATH_CHANGED', $null, 'User')
            $env:Path = "$env:Path;$dir"
            Write-Output "Added $dir to your user PATH (new terminals see it)."
        }
        $key.Close()
        Write-Output 'Next: poo (look around), poo setup (choose your dev folders).'
    } finally {
        Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
    }
}

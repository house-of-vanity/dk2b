param(
    [Parameter(Mandatory)][string] $Installer,
    [Parameter(Mandatory)][string] $Version
)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true') {
    throw 'Install/uninstall verification runs only on an isolated GitHub Actions runner.'
}
$appId = '{A8C6755D-5A84-4E86-9A72-0BB3D3C19A45}'
$registry = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\${appId}_is1"
# DisableProgramGroupPage=yes makes Inno ignore /GROUP. Verify the real
# DefaultGroupName instead of asking for a temporary folder it will not use.
$group = Join-Path ([Environment]::GetFolderPath('Programs')) 'Buddy'
$shortcut = Join-Path $group 'Buddy.lnk'
$ravenShortcut = Join-Path $group 'Ravenswatch with Buddy.lnk'
if (Test-Path $registry) { throw 'Refusing to replace an existing Buddy installation' }
if (Test-Path $shortcut) { throw 'Refusing to replace an existing Buddy Start menu entry' }
$installerPath = (Resolve-Path -LiteralPath $Installer).Path

function Wait-Removed($directory) {
    # Inno's uninstaller deletes its running executable through a helper process.
    $deadline = [DateTime]::UtcNow.AddSeconds(15)
    while ((Test-Path $directory) -and [DateTime]::UtcNow -lt $deadline) { Start-Sleep -Milliseconds 200 }
    if ((Test-Path $shortcut) -or (Test-Path $ravenShortcut) -or (Test-Path $registry) -or (Test-Path $directory)) {
        throw 'Uninstall left files, Start menu entries or registry metadata behind'
    }
}

# Component-only installs: plugins.txt and per-plugin files must follow the selection.
foreach ($case in @(
        @{ Components = 'buddy'; Plugins = @(); Layer = $false; Raven = $false },
        @{ Components = 'dota2'; Plugins = @('dota2'); Layer = $true; Raven = $false },
        @{ Components = 'ravenswatch'; Plugins = @('ravenswatch'); Layer = $true; Raven = $true })) {
    $directory = Join-Path $env:RUNNER_TEMP "buddy-$($case.Components)-$([guid]::NewGuid().ToString('N'))"
    $log = Join-Path $env:RUNNER_TEMP "buddy-install-$($case.Components).log"
    try {
        $arguments = @('/CURRENTUSER', '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART',
            "/COMPONENTS=$($case.Components)", "/DIR=`"$directory`"", "/LOG=`"$log`"")
        $process = Start-Process -FilePath $installerPath -ArgumentList $arguments -Wait -PassThru -WindowStyle Hidden
        if ($process.ExitCode -ne 0) { throw "Installer ($($case.Components)) failed: $($process.ExitCode)" }
        if (!(Test-Path (Join-Path $directory 'buddy.exe'))) { throw 'Missing buddy.exe' }
        $plugins = @(Get-Content -LiteralPath (Join-Path $directory 'plugins.txt') | Where-Object { $_ })
        if (($plugins -join ",") -ne ($case.Plugins -join ",")) { throw "Wrong plugins.txt for $($case.Components): $plugins" }
        $hasLayer = Test-Path -LiteralPath (Join-Path $directory "dk2b_vulkan_layer-$Version.dll")
        if ($hasLayer -ne $case.Layer) { throw "Unexpected Dota Vulkan layer state for $($case.Components)" }
        if ((Test-Path $ravenShortcut) -ne $case.Raven) { throw "Unexpected Ravenswatch shortcut state for $($case.Components)" }
        # A silent update with no explicit component switch retains the previous
        # component selection, including an intentionally empty plugin manifest.
        $previous = @($arguments | Where-Object { $_ -notlike '/COMPONENTS=*' })
        $upgrade = Start-Process -FilePath $installerPath -ArgumentList $previous -Wait -PassThru -WindowStyle Hidden
        if ($upgrade.ExitCode -ne 0) { throw "Silent update ($($case.Components)) failed: $($upgrade.ExitCode)" }
        $plugins = @(Get-Content -LiteralPath (Join-Path $directory 'plugins.txt') | Where-Object { $_ })
        if (($plugins -join ",") -ne ($case.Plugins -join ",")) { throw "Silent update changed selected plugins: $plugins" }
    } catch {
        if (Test-Path -LiteralPath $log) { Get-Content -LiteralPath $log | Out-Host }
        throw
    } finally {
        $uninstaller = Join-Path $directory 'unins000.exe'
        if (Test-Path $uninstaller) {
            $process = Start-Process -FilePath $uninstaller -ArgumentList '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART' -Wait -PassThru -WindowStyle Hidden
            if ($process.ExitCode -ne 0) { throw "Uninstall failed: $($process.ExitCode)" }
        }
    }
    Wait-Removed $directory
}

$directory = Join-Path $env:RUNNER_TEMP "buddy-install-$([guid]::NewGuid().ToString('N'))"
$log = Join-Path $env:RUNNER_TEMP 'buddy-install.log'
try {
    $arguments = @('/CURRENTUSER', '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART',
        "/DIR=`"$directory`"", "/LOG=`"$log`"")
    $process = Start-Process -FilePath $installerPath -ArgumentList $arguments -Wait -PassThru -WindowStyle Hidden
    if ($process.ExitCode -ne 0) { throw "Installer failed: $($process.ExitCode)" }
    $executable = Join-Path $directory 'buddy.exe'
    if (!(Test-Path $executable)) { throw "Missing installed executable: $executable" }
    $plugins = @(Get-Content -LiteralPath (Join-Path $directory 'plugins.txt') | Where-Object { $_ })
    if (Compare-Object $plugins @('dota2', 'ravenswatch')) { throw "Default install must enable both plugins: $plugins" }
    if (!(Test-Path $ravenShortcut)) { throw 'Missing Ravenswatch Start menu entry' }
    $layer = Join-Path $directory "dk2b_vulkan_layer-$Version.dll"
    if (!(Test-Path -LiteralPath $layer)) { throw "Missing versioned Vulkan layer: $layer" }
    # Simulate both an old installation loaded by Dota and reinstalling a
    # release whose versioned DLL is already in use. Neither may be overwritten.
    $legacyLayer = Join-Path $directory 'dk2b_vulkan_layer.dll'
    Copy-Item -LiteralPath $layer -Destination $legacyLayer
    $layerHash = (Get-FileHash -LiteralPath $layer -Algorithm SHA256).Hash
    $layerLock = $null
    $legacyLock = $null
    try {
        $layerLock = [System.IO.File]::Open($layer, 'Open', 'Read', 'Read')
        $legacyLock = [System.IO.File]::Open($legacyLayer, 'Open', 'Read', 'Read')
        $upgrade = Start-Process -FilePath $installerPath -ArgumentList $arguments -Wait -PassThru -WindowStyle Hidden
        if ($upgrade.ExitCode -ne 0) { throw "Upgrade with locked Vulkan DLLs failed: $($upgrade.ExitCode)" }
        if ((Get-FileHash -LiteralPath $layer -Algorithm SHA256).Hash -ne $layerHash) { throw 'Upgrade changed an immutable Vulkan DLL' }
    } finally {
        if ($legacyLock) { $legacyLock.Dispose() }
        if ($layerLock) { $layerLock.Dispose() }
        if (Test-Path -LiteralPath $legacyLayer) { Remove-Item -LiteralPath $legacyLayer }
    }
    # Simulate a stale host executable with the SAME PE version and a newer
    # filesystem timestamp. If it is locked, setup must refuse before changing
    # the component manifest. After closing it, the same installer must replace
    # the stale bytes (IgnoreVersion, plus installed image SHA256 validation).
    $hostHash = (Get-FileHash -LiteralPath $executable -Algorithm SHA256).Hash
    [System.IO.File]::AppendAllText($executable, 'stale synthetic executable bytes')
    (Get-Item -LiteralPath $executable).LastWriteTimeUtc = [DateTime]::UtcNow.AddDays(1)
    $staleHash = (Get-FileHash -LiteralPath $executable -Algorithm SHA256).Hash
    $manifest = Join-Path $directory 'plugins.txt'
    $manifestHash = (Get-FileHash -LiteralPath $manifest -Algorithm SHA256).Hash
    $hostLock = [System.IO.File]::Open($executable, 'Open', 'Read', 'Read')
    try {
        $blocked = Start-Process -FilePath $installerPath -ArgumentList ($arguments + '/COMPONENTS=buddy') -Wait -PassThru -WindowStyle Hidden
        if ($blocked.ExitCode -eq 0) { throw 'Setup accepted a locked stale host executable' }
        if ((Get-FileHash -LiteralPath $manifest -Algorithm SHA256).Hash -ne $manifestHash) { throw 'Failed update changed the component manifest' }
        if ((Get-FileHash -LiteralPath $executable -Algorithm SHA256).Hash -ne $staleHash) { throw 'Failed update changed the locked host' }
    } finally { $hostLock.Dispose() }
    Set-Content -LiteralPath (Join-Path $directory 'game.txt') -Value 'synthetic old marker'
    $upgrade = Start-Process -FilePath $installerPath -ArgumentList ($arguments + '/COMPONENTS=dota2') -Wait -PassThru -WindowStyle Hidden
    if ($upgrade.ExitCode -ne 0) { throw "Dota-only upgrade failed: $($upgrade.ExitCode)" }
    if ((Get-FileHash -LiteralPath $executable -Algorithm SHA256).Hash -ne $hostHash) { throw 'Setup did not replace the stale host executable' }
    $plugins = @(Get-Content -LiteralPath $manifest | Where-Object { $_ })
    if (($plugins -join ',') -ne 'dota2') { throw "Dota-only upgrade left stale component markers: $plugins" }
    if (Test-Path $ravenShortcut) { throw 'Dota-only upgrade left Ravenswatch shortcut' }
    if (Test-Path (Join-Path $directory 'game.txt')) { throw 'Dota-only upgrade left Ravenswatch game marker' }
    if (!(Test-Path $shortcut)) { throw "Missing Start menu entry: $shortcut" }
    $link = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut)
    if ($link.TargetPath -ne $executable -or $link.WorkingDirectory -ne $directory) { throw 'Start menu entry has the wrong target or working directory' }
    if ($link.IconLocation -notlike "$executable,*") { throw 'Start menu entry does not use the application icon' }
    if (!$link.Description) { throw 'Start menu entry has no description' }
    $shell = New-Object -ComObject Shell.Application
    $folder = $shell.Namespace((Split-Path $shortcut))
    $item = $folder.ParseName((Split-Path $shortcut -Leaf))
    if ($item.ExtendedProperty('System.AppUserModel.ID') -ne 'cy.hexor.dk2b') { throw 'Wrong shortcut AppUserModelID' }
    $entry = Get-ItemProperty -LiteralPath $registry
    if ($entry.DisplayName -ne 'Buddy' -or $entry.DisplayVersion -ne $Version -or $entry.Publisher -ne 'Hexor') { throw 'Incorrect uninstall metadata' }
    if ($entry.DisplayIcon -notlike "$executable*") { throw 'Uninstall metadata has no application icon' }
    $info = (Get-Item -LiteralPath $executable).VersionInfo
    if ($info.ProductName -ne 'Buddy' -or $info.ProductVersion -ne $Version -or !$info.FileDescription) { throw 'Incorrect executable version resources' }
    $numeric = (($Version -split '-')[0] -split '\.') | ForEach-Object { [int]$_ }
    if ($info.FileMajorPart -ne $numeric[0] -or $info.FileMinorPart -ne $numeric[1] -or $info.FileBuildPart -ne $numeric[2] -or $info.FilePrivatePart -ne 0) { throw 'Incorrect numeric executable version' }
    Add-Type -AssemblyName System.Drawing
    $icon = [System.Drawing.Icon]::ExtractAssociatedIcon($executable)
    if (!$icon) { throw 'Executable has no associated icon' }
    $icon.Dispose()
    foreach ($license in @('phosphor-LICENSE', 'NotoSansJP-OFL.txt', 'CormorantSC-OFL.txt', 'GermaniaOne-OFL.txt')) {
        if (!(Test-Path (Join-Path $directory "licenses/$license"))) { throw "Missing font license $license" }
    }
} catch {
    if (Test-Path -LiteralPath $log) {
        Write-Host 'Inno Setup installation log:'
        Get-Content -LiteralPath $log | Out-Host
    }
    throw
} finally {
    $uninstaller = Join-Path $directory 'unins000.exe'
    if (Test-Path $uninstaller) {
        $process = Start-Process -FilePath $uninstaller -ArgumentList '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART' -Wait -PassThru -WindowStyle Hidden
        if ($process.ExitCode -ne 0) { throw "Uninstall failed: $($process.ExitCode)" }
    }
}
Wait-Removed $directory

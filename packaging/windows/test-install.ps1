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
$directory = Join-Path $env:RUNNER_TEMP "dk2b-install-$([guid]::NewGuid().ToString('N'))"
# DisableProgramGroupPage=yes makes Inno ignore /GROUP. Verify the real
# DefaultGroupName instead of asking for a temporary folder it will not use.
$group = 'dk2b'
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) "$group/dk2b.lnk"
if (Test-Path $registry) { throw 'Refusing to replace an existing dk2b installation' }
if (Test-Path $shortcut) { throw 'Refusing to replace an existing dk2b Start menu entry' }
$installerPath = (Resolve-Path -LiteralPath $Installer).Path
$log = Join-Path $env:RUNNER_TEMP 'dk2b-install.log'
try {
    $arguments = @('/CURRENTUSER', '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART',
        "/DIR=`"$directory`"", "/LOG=`"$log`"")
    $process = Start-Process -FilePath $installerPath -ArgumentList $arguments -Wait -PassThru -WindowStyle Hidden
    if ($process.ExitCode -ne 0) { throw "Installer failed: $($process.ExitCode)" }
    $executable = Join-Path $directory 'dk2b.exe'
    if (!(Test-Path $executable)) { throw "Missing installed executable: $executable" }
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
    if ($entry.DisplayName -ne 'dk2b' -or $entry.DisplayVersion -ne $Version -or $entry.Publisher -ne 'Hexor') { throw 'Incorrect uninstall metadata' }
    if ($entry.DisplayIcon -notlike "$executable*") { throw 'Uninstall metadata has no application icon' }
    $info = (Get-Item -LiteralPath $executable).VersionInfo
    if ($info.ProductName -ne 'dk2b' -or $info.ProductVersion -ne $Version -or !$info.FileDescription) { throw 'Incorrect executable version resources' }
    $numeric = (($Version -split '-')[0] -split '\.') | ForEach-Object { [int]$_ }
    if ($info.FileMajorPart -ne $numeric[0] -or $info.FileMinorPart -ne $numeric[1] -or $info.FileBuildPart -ne $numeric[2] -or $info.FilePrivatePart -ne 0) { throw 'Incorrect numeric executable version' }
    Add-Type -AssemblyName System.Drawing
    $icon = [System.Drawing.Icon]::ExtractAssociatedIcon($executable)
    if (!$icon) { throw 'Executable has no associated icon' }
    $icon.Dispose()
    foreach ($license in @('phosphor-LICENSE', 'NotoSansJP-OFL.txt')) {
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
# Inno's uninstaller deletes its running executable through a helper process.
$deadline = [DateTime]::UtcNow.AddSeconds(15)
while ((Test-Path $directory) -and [DateTime]::UtcNow -lt $deadline) { Start-Sleep -Milliseconds 200 }
if ((Test-Path $shortcut) -or (Test-Path $registry) -or (Test-Path $directory)) { throw 'Uninstall left files, Start menu entry or registry metadata behind' }

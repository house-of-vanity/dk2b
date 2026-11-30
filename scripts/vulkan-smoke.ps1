param([switch]$Release)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Push-Location $repo
try {
    $buildArgs = @('--offline','--locked','-p','dk2b-vulkan-layer')
    $profile = 'debug'
    if ($Release) {
        $profile = 'release'
        $buildArgs += '--release'
    }
    cargo build @buildArgs --example dk2b-vulkan-probe
    if ($LASTEXITCODE) { throw 'Probe build failed' }
    cargo build @buildArgs
    if ($LASTEXITCODE) { throw 'Layer build failed' }
    $probeDirectory = Join-Path $repo 'target/vulkan-probe'
    New-Item -ItemType Directory -Force -Path $probeDirectory | Out-Null
    $manifest = [ordered]@{ file_format_version = '1.2.0'; layer = @{
        name = 'VK_LAYER_DK2B_overlay'; type = 'GLOBAL'
        library_path = (Join-Path $repo "target/$profile/dk2b_vulkan_layer.dll")
        api_version = '1.3.0'; implementation_version = '1'; description = 'dk2b isolated graphics probe'
        disable_environment = @{ DK2B_DISABLE_VULKAN = '1' }
    }}
    [IO.File]::WriteAllText((Join-Path $probeDirectory 'dk2b-overlay.json'), ($manifest | ConvertTo-Json -Depth 5), [Text.UTF8Encoding]::new($false))
    $saved = @{}
    foreach ($name in @('VK_ADD_IMPLICIT_LAYER_PATH','DK2B_VULKAN_ENDPOINT','DK2B_VULKAN_TEST')) { $saved[$name] = [Environment]::GetEnvironmentVariable($name) }
    try {
        $env:VK_ADD_IMPLICIT_LAYER_PATH = $probeDirectory
        $env:DK2B_VULKAN_ENDPOINT = Join-Path $repo 'target/vulkan-probe-endpoint.json'
        $env:DK2B_VULKAN_TEST = '1'
        & (Join-Path $repo "target/$profile/examples/dk2b-vulkan-probe.exe")
        if ($LASTEXITCODE) { throw 'Vulkan GPU probe failed' }
    } finally { foreach ($name in $saved.Keys) { [Environment]::SetEnvironmentVariable($name, $saved[$name]) } }
} finally { Pop-Location }

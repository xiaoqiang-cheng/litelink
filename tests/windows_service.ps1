# Only for disposable, GitHub-hosted Windows machines.
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_OS -ne 'Windows') {
    throw 'This test requires a fresh GitHub-hosted Windows runner.'
}
$dir = Join-Path $env:ProgramFiles 'LiteLink'
if ((Test-Path -LiteralPath $dir) -or (Get-Service -Name LiteLinkMesh -ErrorAction SilentlyContinue)) {
    throw 'Refusing to overwrite an existing installation.'
}
$setup = @(Get-ChildItem -Path 'dist/rust/*-windows-amd64-setup.exe')
if ($setup.Count -ne 1) { throw 'Expected exactly one installer' }
$install = Start-Process -FilePath $setup[0].FullName -ArgumentList '/S' -Wait -WindowStyle Hidden -PassThru
if ($install.ExitCode) { throw "Installer exited $($install.ExitCode)" }
try {
    $service = Get-Service -Name LiteLinkMesh
    if ($service.StartType -ne 'Manual' -or $service.Status -ne 'Stopped') {
        throw 'Expected an idle, demand-start service'
    }
    # Exercise the real SCM dispatch and pipe connection without configuring a NIC.
    $key = [Convert]::ToHexString([Security.Cryptography.RandomNumberGenerator]::GetBytes(32)).Substring(0,43)
    $pipe = [IO.Pipes.NamedPipeServerStream]::new("LiteLink-$key", [IO.Pipes.PipeDirection]::InOut, 1,
        [IO.Pipes.PipeTransmissionMode]::Byte, [IO.Pipes.PipeOptions]::Asynchronous)
    try {
        $ready = $pipe.WaitForConnectionAsync()
        $service.Start([string[]]@($key))
        if (!$ready.Wait(15000)) { throw 'Adapter did not connect' }
        $pipe.Write([byte[]]@(0,0,0,0),0,4)
    } finally {
        $pipe.Dispose()
    }
    $service.WaitForStatus('Stopped',[TimeSpan]::FromSeconds(15))
    $service.Dispose()
} finally {
    $uninstall = Start-Process -FilePath (Join-Path $dir 'Uninstall.exe') -ArgumentList '/S' -WindowStyle Hidden -Wait -PassThru
    if ($uninstall.ExitCode) { throw "Uninstaller exited $($uninstall.ExitCode)" }
}
if ((Get-Service -Name LiteLinkMesh -ErrorAction SilentlyContinue) -or (Test-Path -LiteralPath (Join-Path $dir 'litelink.exe'))) {
    throw 'Adapter or binary still installed'
}

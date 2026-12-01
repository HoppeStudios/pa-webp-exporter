$ErrorActionPreference='Stop'
$projectRoot=Split-Path $PSScriptRoot -Parent
$manifestPath=Join-Path $projectRoot 'dist\native-1.2.0\manifest.json'
$release=Get-Content -Raw -LiteralPath $manifestPath|ConvertFrom-Json
if(-not $release.completed -or $release.engine -ne 'Rust'){throw 'Expected a completed native release'}
if((Get-FileHash -LiteralPath $release.executable -Algorithm SHA256).Hash.ToLowerInvariant() -ne $release.sha256){throw 'Release EXE hash mismatch'}
$appRoot=Join-Path $env:LOCALAPPDATA 'PAWebPExporter'
New-Item -ItemType Directory -Path $appRoot -Force|Out-Null
$appRoot=(Resolve-Path -LiteralPath $appRoot).Path
$lock=[IO.File]::Open((Join-Path $appRoot 'native-application.lock'),[IO.FileMode]::OpenOrCreate,[IO.FileAccess]::ReadWrite,[IO.FileShare]::ReadWrite)
try{$lock.Lock(0,1)}catch{$lock.Dispose();throw 'The native exporter is open. Close it before replacing its EXE.'}
try{
    $stamp=(Get-Date).ToUniversalTime().ToString('yyyyMMddTHHmmssfffZ')
    $candidate=Join-Path $appRoot ('native-candidates\'+$stamp)
    $installedFolder=Join-Path $appRoot 'native'
    $backup=Join-Path $appRoot ('native-previous\'+$stamp)
    foreach($folder in @($candidate,$installedFolder,$backup)){
        New-Item -ItemType Directory -Path $folder -Force|Out-Null
        $resolved=(Resolve-Path -LiteralPath $folder).Path
        if(-not $resolved.StartsWith($appRoot+[IO.Path]::DirectorySeparatorChar,[StringComparison]::OrdinalIgnoreCase)){throw 'Native installation path escaped its root'}
    }
    $staged=Join-Path $candidate 'PA WebP Exporter.exe'
    Copy-Item -LiteralPath $release.executable -Destination $staged
    function Assert-NativeIdentity([string]$path,[string]$receipt){
        if((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant() -ne $release.sha256){throw 'Native candidate hash mismatch'}
        $process=Start-Process -FilePath $path -ArgumentList @('--build-info','--result-file',('"'+$receipt+'"')) -WindowStyle Hidden -Wait -PassThru
        $identity=Get-Content -Raw -LiteralPath $receipt|ConvertFrom-Json
        if($process.ExitCode -ne 0 -or $identity.version -ne $release.version -or $identity.engine -ne 'Rust'){throw 'Native version identity mismatch'}
    }
    Assert-NativeIdentity $staged (Join-Path $candidate 'staged-identity.json')
    $installed=Join-Path $installedFolder 'PA WebP Exporter.exe'
    $hadOld=Test-Path -LiteralPath $installed
    if($hadOld){Move-Item -LiteralPath $installed -Destination (Join-Path $backup 'PA WebP Exporter.exe')}
    try{
        Move-Item -LiteralPath $staged -Destination $installed
        Assert-NativeIdentity $installed (Join-Path $candidate 'installed-identity.json')
    }catch{
        if(Test-Path -LiteralPath $installed){Move-Item -LiteralPath $installed -Destination (Join-Path $candidate 'failed.exe')}
        if($hadOld){Move-Item -LiteralPath (Join-Path $backup 'PA WebP Exporter.exe') -Destination $installed}
        throw
    }
    $shell=New-Object -ComObject WScript.Shell
    foreach($folder in @([Environment]::GetFolderPath('Programs'),[Environment]::GetFolderPath('Desktop'))){
        $shortcut=Join-Path $folder 'PA WebP Exporter.lnk'
        if(Test-Path -LiteralPath $shortcut){
            $old=$shell.CreateShortcut($shortcut)
            $known=$old.TargetPath -eq $installed -or ($old.TargetPath -like '*\Python312\pythonw.exe' -and $old.Arguments -like '*\PAWebPExporter\bin\app.pyw*')
            if(-not $known){throw 'An unrelated shortcut uses this name; it was preserved'}
            Copy-Item -LiteralPath $shortcut -Destination (Join-Path $backup ((Split-Path $folder -Leaf)+'.lnk'))
        }
        $link=$shell.CreateShortcut($shortcut);$link.TargetPath=$installed;$link.Arguments='';$link.WorkingDirectory=$installedFolder;$link.IconLocation=$installed+',0';$link.Description='Recorded price action to animated WebP';$link.Save()
        if($shell.CreateShortcut($shortcut).TargetPath -ne $installed){throw 'Native shortcut readback mismatch'}
    }
    Copy-Item -LiteralPath $manifestPath -Destination (Join-Path $appRoot 'native-installed-release.json')
    [pscustomobject]@{Installed=$installed;Version=$release.version;Sha256=$release.sha256;Shortcut='PA WebP Exporter';PreservedLegacy=$true;ScheduledJobsChanged=$false}|ConvertTo-Json
}finally{$lock.Unlock(0,1);$lock.Dispose()}

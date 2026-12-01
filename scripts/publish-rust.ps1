$ErrorActionPreference='Stop'
$projectRoot=Split-Path $PSScriptRoot -Parent
$version='1.2.0'
$sourceExe=Join-Path $projectRoot 'rust\target\x86_64-pc-windows-gnullvm\release\pa-webp-exporter.exe'
$release=Join-Path $projectRoot ('dist\native-'+$version)
if(Test-Path -LiteralPath (Join-Path $release 'manifest.json')){throw 'This completed local native release already exists; preserve it.'}
if(-not (Test-Path -LiteralPath $release)){New-Item -ItemType Directory -Path $release | Out-Null}
$exe=Join-Path $release 'PA WebP Exporter.exe'
if(Test-Path -LiteralPath $exe){if((Get-FileHash -LiteralPath $exe).Hash -ne (Get-FileHash -LiteralPath $sourceExe).Hash){throw 'Uncompleted stage differs; preserved for review'}}else{Copy-Item -LiteralPath $sourceExe -Destination $exe}
$receipt=Join-Path $projectRoot 'artifacts\native-release-identity.json'
$process=Start-Process -FilePath $exe -ArgumentList @('--build-info','--result-file',('"'+$receipt+'"')) -WindowStyle Hidden -Wait -PassThru
if($process.ExitCode -ne 0){throw 'Native release identity could not be read'}
$identity=Get-Content -Raw -LiteralPath $receipt|ConvertFrom-Json
if($identity.version -ne $version -or $identity.engine -ne 'Rust' -or -not $identity.standalone){throw 'Native release identity mismatch'}
$files=@(Get-ChildItem -LiteralPath (Join-Path $projectRoot 'rust\src') -Filter '*.rs')
$files+=Get-Item -LiteralPath (Join-Path $projectRoot 'rust\Cargo.toml'),(Join-Path $projectRoot 'rust\Cargo.lock'),(Join-Path $projectRoot 'rust\build.rs')
$files+=Get-ChildItem -LiteralPath (Join-Path $projectRoot 'rust\assets') -File
$files+=Get-Item -LiteralPath (Join-Path $projectRoot 'scripts\build-rust.ps1'),(Join-Path $projectRoot 'scripts\publish-rust.ps1'),(Join-Path $projectRoot 'scripts\install-rust.ps1'),(Join-Path $projectRoot 'scripts\rust_licenses.py'),(Join-Path $projectRoot 'scripts\make_icon.py')
$sources=[ordered]@{}
foreach($file in $files){if(-not $file.FullName.StartsWith($projectRoot+'\',[StringComparison]::OrdinalIgnoreCase)){throw 'Source manifest path escaped project'};$relative=$file.FullName.Substring($projectRoot.Length+1).Replace('\','/');$sources[$relative]=(Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()}
$manifest=[ordered]@{schema_version=1;completed=$true;version=$version;engine='Rust';executable=$exe;bytes=(Get-Item -LiteralPath $exe).Length;sha256=(Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash.ToLowerInvariant();sources=$sources;development_tests_shipped=$false;automatic_maintenance=$false}
$manifest|ConvertTo-Json -Depth 6|Set-Content -LiteralPath (Join-Path $release 'manifest.json') -Encoding utf8
Get-Content -LiteralPath (Join-Path $release 'manifest.json') -TotalCount 11

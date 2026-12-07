$ErrorActionPreference = 'Stop'
$installer = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Microsoft Visual Studio\Installer\vswhere.exe'
$installation = & $installer -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if ($LASTEXITCODE -or !$installation) { throw 'The installed Visual C++ build tools were not found.' }
$env:NOSBLOX_CHECK_VCVARS = Join-Path $installation 'VC\Auxiliary\Build\vcvars64.bat'
$vars = & $env:ComSpec /d /c 'call "%NOSBLOX_CHECK_VCVARS%" > nul && set'
if ($LASTEXITCODE) { throw 'Visual C++ environment setup failed.' }
$vars | Where-Object { $_ -imatch '^(INCLUDE|LIB|LIBPATH|VCToolsInstallDir|PATH)=' }

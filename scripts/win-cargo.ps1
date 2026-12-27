# Helper script to run Cargo on Windows with Strawberry Perl and VS Build Tools CMake on PATH.
# Does NOT prepend Strawberry's c\bin (MinGW gcc) so MSVC cl.exe/link.exe remain active.

$ErrorActionPreference = 'Stop'

$perlCandidates = @(
    'C:\Users\Nizam\tools\strawberry-perl\Strawberry\perl\bin',
    'C:\Strawberry\perl\bin'
)
$cmakeCandidates = @(
    'C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin',
    'C:\Program Files\Microsoft Visual Studio\2022\Community\Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin',
    'C:\Program Files\CMake\bin'
)

$extra = @()
foreach ($p in $perlCandidates) {
    if (Test-Path $p) { $extra += $p; break }
}
foreach ($c in $cmakeCandidates) {
    if (Test-Path $c) { $extra += $c; break }
}

if ($extra.Count -gt 0) {
    $env:PATH = ($extra -join ';') + ';' + $env:PATH
}

& cargo @args
exit $LASTEXITCODE

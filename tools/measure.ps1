param(
    [Parameter(Mandatory=$true)][string]$Exe,
    [ValidateRange(1,100)][int]$Blocks=5,
    [string]$Directory='socd-measurements'
)
$ErrorActionPreference='Stop'
$program=(Resolve-Path $Exe).Path
$out=(New-Item -ItemType Directory -Path $Directory -Force).FullName
# Each process owns its receiver and releases it before the next variant.
# Filenames are relative to the selected working directory and contain no spaces.
$prefix=Get-Date -Format 'yyyyMMdd-HHmmss'
foreach ($block in 1..$Blocks) {
    $variants=@('normal','above','mmcss','process-above') | Sort-Object { Get-Random }
    foreach ($variant in $variants) {
        $csv="$prefix-$block-$variant.csv"
        $p=Start-Process -FilePath $program -WorkingDirectory $out -ArgumentList "--selftest $csv --priority $variant" -Wait -PassThru
        Write-Output "$csv : exit $($p.ExitCode)"
        if ($p.ExitCode -ne 0) { throw "Incomplete run. Check the CSV, foreground and held keys. Exit $($p.ExitCode)." }
    }
}

param(
    [Parameter(Mandatory=$true)][string]$Exe,
    [ValidateRange(1,100)][int]$Blocks=5,
    [ValidatePattern('^[a-zA-Z0-9_-]+$')][string]$Label='idle',
    [string]$Directory='socd-measurements'
)
$ErrorActionPreference='Stop'
$program=(Resolve-Path $Exe).Path
$out=(New-Item -ItemType Directory -Path $Directory -Force).FullName
$prefix=Get-Date -Format 'yyyyMMdd-HHmmss'
$measurements=@()
foreach ($block in 1..$Blocks) {
    $csv="$prefix-$Label-$block.csv"
    $p=Start-Process -FilePath $program -WorkingDirectory $out -ArgumentList "--bench $csv" -Wait -PassThru
    if ($p.ExitCode -ne 0) { throw "Incomplete run ($($p.ExitCode)). See $csv." }
    $measurements+=Import-Csv (Join-Path $out $csv)
}
function Percentile($Values,[double]$P) {
    if ($Values.Count -gt 0) { $Values[[Math]::Max(0,[Math]::Ceiling($P*$Values.Count)-1)] }
}
$summary=foreach ($case in 'no_hook','single','conflict') {
    $rows=@($measurements.Where({ [int]$_.trial -ge 32 -and $_.case -eq $case -and ($case -ne 'conflict' -or $_.step -in '1','2') }))
    foreach ($metric in 'callback_us','delivery_us') {
        if ($case -eq 'no_hook' -and $metric -eq 'callback_us') { continue }
        $values=@($rows.Where({ $_.ok -eq 'true' -and $_.$metric }) |
            ForEach-Object { [double]::Parse($_.$metric,[Globalization.CultureInfo]::InvariantCulture) } |
            Sort-Object)
        [pscustomobject]@{
            case=$case; metric=$metric; samples=$values.Count; missing=$rows.Count-$values.Count
            median=Percentile $values 0.5; p95=Percentile $values 0.95
            p99=Percentile $values 0.99; p999=Percentile $values 0.999; maximum=Percentile $values 1
        }
    }
}
$summary | Export-Csv (Join-Path $out "$prefix-$Label-summary.csv") -NoTypeInformation
$summary | Format-Table

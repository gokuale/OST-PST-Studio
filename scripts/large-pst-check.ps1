<#
.SYNOPSIS
  Checks this engine against a large PST that Outlook wrote, and collects reports that
  hold structure only (offsets, ids, counts), never mail content.

.DESCRIPTION
  1. Audits the PST as Outlook wrote it: where Outlook puts its map pages, how it fills
     them. This is the reference.
  2. Repairs it to a new PST with this engine (the original is only read), which also
     runs the audit as part of validation.
  3. Audits the new PST.
  The three JSON reports land in the output folder. Then attach the new PST in Outlook
  (scripts\outlook-check.ps1, or File, Open, Outlook Data File) and note whether SCANPST
  is requested.

.EXAMPLE
  .\scripts\large-pst-check.ps1 -Pst D:\mail\archivio.pst -Out D:\check -Ostpst .\ostpst.exe
#>
param(
    [Parameter(Mandatory = $true)] [string] $Pst,
    [Parameter(Mandatory = $true)] [string] $Out,
    [string] $Ostpst = "ostpst.exe"
)
$ErrorActionPreference = "Stop"

if (-not (Test-Path -LiteralPath $Pst)) { throw "No such file: $Pst" }
New-Item -ItemType Directory -Force -Path $Out | Out-Null
$rebuilt = Join-Path $Out "rebuilt.pst"
# The engine checks free disk space itself before it writes.

Write-Host "1/3 Auditing the PST as Outlook wrote it..."
& $Ostpst audit $Pst --report (Join-Path $Out "1-outlook-audit.json")
Write-Host ""

Write-Host "2/3 Repairing it to a new PST (the original is only read)..."
& $Ostpst repair $Pst $rebuilt --overwrite --report (Join-Path $Out "2-repair-report.json")
Write-Host ""

Write-Host "3/3 Auditing the new PST..."
& $Ostpst audit $rebuilt --report (Join-Path $Out "3-rebuilt-audit.json")
Write-Host ""

Write-Host "Reports (structure only, no mail content):"
Get-ChildItem -LiteralPath $Out -Filter *.json | ForEach-Object { Write-Host "  $($_.FullName)" }
Write-Host ""
Write-Host "Next: attach $rebuilt in Outlook (File, Open and Export, Open Outlook Data File)"
Write-Host "and note whether Outlook asks for SCANPST. Use a copy if you want to keep it unchanged."

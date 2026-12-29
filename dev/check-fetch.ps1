# Checks that every `<file>.fetch` in the repository can be fetched: its URL answers 200 to HEAD
# and GET, and the downloaded file matches the SHA-256 on its second line. Run it before any commit
# that adds or changes a .fetch file: the asset goes online in the same turn as its commit.
#   dev\check-fetch.ps1
$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
$failed = 0
$fetches = Get-ChildItem $root -Filter *.fetch -Recurse | Where-Object { $_.FullName -notmatch '\\(target|node_modules)\\' }
foreach ($fetch in $fetches) {
    $url, $hash = (Get-Content $fetch.FullName | Where-Object { $_.Trim() }) | ForEach-Object { $_.Trim() }
    $name = $fetch.FullName.Substring($root.Length + 1)
    try {
        $head = Invoke-WebRequest $url -Method Head -UseBasicParsing
        $temp = New-TemporaryFile
        Invoke-WebRequest $url -OutFile $temp -UseBasicParsing
        $sha = (Get-FileHash $temp -Algorithm SHA256).Hash.ToLower()
        Remove-Item $temp
        if ($head.StatusCode -ne 200) { throw "HEAD answered $($head.StatusCode)" }
        if ($sha -ne $hash.ToLower()) { throw "SHA-256 $sha, expected $hash" }
        Write-Host "ok    $name"
    } catch {
        Write-Host "FAIL  $name ($url): $($_.Exception.Message)"
        $failed++
    }
}
if ($failed) { throw "$failed of $($fetches.Count) .fetch files cannot be fetched" }
Write-Host "all $($fetches.Count) .fetch files fetch and match"

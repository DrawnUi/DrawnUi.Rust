# Builds an example for the desktop and for the browser.
#   dev\build.ps1                      -> bench, both targets
#   dev\build.ps1 -Example hello
#   dev\build.ps1 -Features full       -> with text layout + SVG (payload measurement)
#   dev\build.ps1 -WebOnly
#   dev\build.ps1 -Example hellorust -WebOnly -Prerender -SiteUrl https://hellorust.drawnui.net/
#                                      -> plus a static HTML page per shell route (search engines)
# Web output: target\web\<example>\ (serve that folder over http).
#
# The browser build downloads the prebuilt Skia of the published Skia crates. With them patched to a
# ../rust-skia checkout it takes the archive of skia-binaries.ps1 -Web, else
# compiles it from source (about 6 minutes, once): the prebuilt Skia the upstream rust-skia publishes for
# wasm uses the old emscripten exception ABI, which cannot be linked with Rust 1.93+ (rust-skia
# issue 1287). Needs emsdk 5+; a source build also needs Python, Ninja and LLVM (libclang).
param(
    [string]$Example = "bench",
    [string]$Features = "",
    [switch]$WebOnly,
    [switch]$Prerender,
    [string]$SiteUrl = "",
    [string]$Emsdk = $(if ($env:EMSDK) { $env:EMSDK } else { "C:\Dev\Tools\emsdk" })
)
$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
Push-Location $root
try {
    & "$PSScriptRoot\fetch-assets.ps1" -Example $Example
    $common = @("build", "--release", "-p", $Example)
    if ($Features) { $common += @("--features", $Features) }

    if (-not $WebOnly) {
        cargo @common
        if ($LASTEXITCODE) { exit $LASTEXITCODE }
    }

    # Everything below changes the environment for the browser build only. It is restored after,
    # so a later desktop build in the same shell is not forced into a Skia source build.
    . "$PSScriptRoot\web-env.ps1"
    # Skia from the wasm binaries archive when there is one for this rust-skia commit (skia-binaries.ps1
    # -Web; only for the default features), else compiled from source (about 6 minutes, once).
    $archive = if ($Features) { $null } else { Get-WebSkiaArchive $root }
    if ($archive) { Write-Host "wasm Skia: $($archive.Name)" }
    $saved = Set-WebEnv -Root $root -Emsdk $Emsdk -BuildSkia:($Features -or ((Test-SkiaCheckout $root) -and -not $archive))
    $code = 1
    try {
        cargo @common --target wasm32-unknown-emscripten
        $code = $LASTEXITCODE
    }
    finally {
        Restore-WebEnv $saved
    }
    if ($code) { exit $code }

    $out = "$root\target\web\$Example"
    New-Item -ItemType Directory -Force $out | Out-Null
    $built = "$root\target\wasm32-unknown-emscripten\release"
    Copy-Item "$built\$Example.js", "$built\$Example.wasm", "$root\drawnui\web\drawnui_host.js" $out -Force
    Copy-Item "$root\examples\$Example\web\*" $out -Recurse -Force
    Copy-Item "$root\examples\$Example\assets" $out -Recurse -Force
    Get-ChildItem "$out\assets" -Filter *.fetch -Recurse -ErrorAction SilentlyContinue | Remove-Item

    # Version stamps. The page is checked with the server on every load, but a browser may keep
    # .js, images and fonts for hours (a zone's browser cache TTL): a returning visitor would run
    # the new wasm with the old JavaScript, or see an old picture. A changed file gets a new
    # address; an unchanged one keeps its address and stays cached. The wasm's address is in the
    # emscripten glue, the scripts' and the favicon's in the page, and the assets' in a map the page
    # hands the host (`duiAssetVersions`, read by drawnUiVersioned in drawnui_host.js).
    $stamp = { param($file) (Get-FileHash $file -Algorithm SHA256).Hash.Substring(0, 10).ToLower() }
    $glue = "$out\$Example.js"
    $wasmName = "`"$Example.wasm`""
    $text = Get-Content $glue -Raw
    if (-not $text.Contains($wasmName)) { throw "$glue does not name $wasmName" }
    Set-Content $glue $text.Replace($wasmName, "`"$Example.wasm?v=$(& $stamp "$out\$Example.wasm")`"") -NoNewline
    $glueStamp, $hostStamp = (& $stamp $glue), (& $stamp "$out\drawnui_host.js")
    $versions = [ordered]@{}
    foreach ($file in Get-ChildItem "$out\assets" -Recurse -File -ErrorAction SilentlyContinue) {
        $versions[[IO.Path]::GetRelativePath($out, $file.FullName).Replace('\', '/')] = & $stamp $file.FullName
    }
    . "$PSScriptRoot\web-loader.ps1"
    $hostTag = '<script src="drawnui_host.js"></script>'
    $hostTags = "<script>window.duiAssetVersions = $(ConvertTo-Json $versions -Compress);</script>`n    " +
        "<script src=`"drawnui_host.js?v=$hostStamp`"></script>"
    foreach ($page in Get-ChildItem $out -Filter *.html) {
        $html = (Get-Content $page.FullName -Raw).Replace("src=`"$Example.js`"", "src=`"$Example.js?v=$glueStamp`"")
        if ($html.Contains('src="drawnui_host.js"') -and -not $html.Contains($hostTag)) { throw "$($page.Name): write the host script as $hostTag" }
        $html = $html.Replace($hostTag, $hostTags)
        if (Test-Path "$out\favicon.ico") { $html = $html.Replace('href="favicon.ico"', "href=`"favicon.ico?v=$(& $stamp "$out\favicon.ico")`"") }
        # Links to app files (a preload of the fonts) take the stamp the app's own fetch uses, so
        # the browser serves that fetch from what it preloaded.
        foreach ($file in $versions.Keys) { $html = $html.Replace("href=`"$file`"", "href=`"$($file)?v=$($versions[$file])`"") }
        # The loading screen while the app downloads and starts (dev\web-loader.ps1); a page that
        # starts faster without it says <meta name="drawnui-loader" content="off">.
        $noLoader = $html.Contains('<meta name="drawnui-loader" content="off"')
        if ($html.Contains("src=`"$Example.js?v=") -and -not $noLoader) { $html = Add-WebLoader $html (Get-Item "$out\$Example.wasm").Length }
        Set-Content $page.FullName $html -NoNewline
    }

    # Files for AI agents, when the example ships an llms.txt: the public skills (skills\, copies of the
    # DrawnUi/DrawnUi.Skills hub) served under skills/, and llms-full.txt = llms.txt with every skill inlined.
    # Refuses anything that looks internal.
    if (Test-Path "$out\llms.txt") {
        # The skills are copies of the DrawnUi/DrawnUi.Skills hub (edited there). With the hub next to this repo,
        # refuse to serve copies that differ from it.
        $hub = Join-Path (Split-Path $root -Parent) "DrawnUi.Skills\dev\sync-skills.mjs"
        if (Test-Path $hub) {
            node $hub
            if ($LASTEXITCODE -ne 0) { throw "skills differ from the DrawnUi/DrawnUi.Skills hub" }
        }
        . "$PSScriptRoot\public-guard.ps1"
        $full = [IO.File]::ReadAllText("$out\llms.txt")
        Assert-Public $full llms.txt
        $skills = @(Get-ChildItem "$root\skills\*\SKILL.md" -ErrorAction SilentlyContinue)
        foreach ($skill in $skills) {
            $name = $skill.Directory.Name
            $text = [IO.File]::ReadAllText($skill.FullName)
            Assert-Public $text "skills/$name/SKILL.md"
            $full += "`n`n---`n`n# Skill: $name (skills/$name/SKILL.md)`n`n$text"
        }
        if ($skills) { Copy-Item "$root\skills" $out -Recurse -Force }
        [IO.File]::WriteAllText("$out\llms-full.txt", $full)
        Write-Host "agent files: $($skills.Count) skill(s), llms-full.txt $($full.Length) chars"

        # The engine's API docs under docs/ (cargo doc of the desktop build, its own target dir so no
        # other crate's docs come along), checked like the skills.
        $docTarget = "$root\target\a\docs"
        Remove-Item "$docTarget\doc", "$out\docs" -Recurse -Force -ErrorAction SilentlyContinue
        cargo doc --no-deps -p drawnui --target-dir $docTarget
        if ($LASTEXITCODE) { throw "cargo doc failed" }
        # Not the search index: base64 data, where a marker shows up by chance (its text is in the
        # pages too, which are checked).
        foreach ($file in Get-ChildItem "$docTarget\doc" -Recurse -File -Include *.html, *.js | Where-Object { $_.DirectoryName -notlike '*\search.index*' }) {
            Assert-Public ([IO.File]::ReadAllText($file.FullName)) "docs/$($file.Name)"
        }
        Copy-Item "$docTarget\doc" "$out\docs" -Recurse
        Set-Content "$out\docs\index.html" '<!doctype html><meta http-equiv="refresh" content="0; url=drawnui/">' -NoNewline
        Write-Host "api docs: $((Get-ChildItem "$out\docs" -Recurse -File).Count) files"
    }
    # The text of every shell route as static HTML in the web output (DRAWNUI_PRERENDER), drawn by the
    # desktop build from the example's folder so it finds its assets.
    if ($Prerender) {
        if ($WebOnly) {
            cargo @common
            if ($LASTEXITCODE) { exit $LASTEXITCODE }
        }
        $env:DRAWNUI_PRERENDER = $out
        $env:DRAWNUI_SITE_URL = $SiteUrl
        Push-Location "$root\examples\$Example"
        # A windowed exe: wait for it to end.
        try { $run = Start-Process "$root\target\release\$Example.exe" -NoNewWindow -Wait -PassThru } finally {
            Pop-Location
            Remove-Item Env:DRAWNUI_PRERENDER, Env:DRAWNUI_SITE_URL -ErrorAction SilentlyContinue
        }
        if ($run.ExitCode) { throw "prerender failed" }
        Remove-Item "$out\index.template.html" -ErrorAction SilentlyContinue
    }
    Write-Host "web build: $out"
}
finally { Pop-Location }

# ApiForge end-to-end smoke test: local mock API + CLI
$ErrorActionPreference = "Continue"
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"

$root = Split-Path -Parent $PSScriptRoot
$cli = Join-Path $root "target\debug\apiforge.exe"
$port = 18771
$tmp = Join-Path $env:TEMP ("apiforge-e2e-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $tmp | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $tmp "collections") | Out-Null

function Check($condition, [string]$message) {
    if (-not [bool]$condition) { throw "FAIL: $message" }
    Write-Host "PASS: $message"
}

function Strip-Ansi([string]$text) {
    return [regex]::Replace([string]$text, "\x1b\[[0-9;]*m", "")
}

function Write-Utf8NoBom([string]$path, [string]$content) {
    [System.IO.File]::WriteAllText($path, $content, (New-Object System.Text.UTF8Encoding($false)))
}

Write-Host "Building CLI..."
cargo build --manifest-path (Join-Path $root "Cargo.toml") -p apiforge-cli 2>&1 | Out-Null

$serverScript = Join-Path $root "tests\mock_api\server.py"
$server = Start-Process -FilePath "python" -ArgumentList @($serverScript, "$port") -WorkingDirectory $tmp -PassThru -WindowStyle Hidden
Start-Sleep -Seconds 2

try {
    # 1. Smart Paste
    $curl = "curl -X POST 'http://127.0.0.1:$port/api/users' -H 'Content-Type: application/json' -d '{`"name`":`"e2e`"}'"
    $parseOut = & $cli parse $curl 2>&1
    Check ($parseOut -match '"method": "POST"') "Smart Paste: cURL -> RequestIR"
    Check ($parseOut -match 'api/users') "Smart Paste: URL parsed"

    # 2. RequestIR JSON for codegen / bench
    $request = (@{
        id = "e2e-users"; name = "List Users"; method = "GET"
        url = "http://127.0.0.1:$port/api/users?page=1"
        query = @(); headers = @()
        body = @{ type = "None" }
        auth = @{ type = "None" }
        options = @{ timeout_ms = 2000; follow_redirects = $true; verify_ssl = $true; proxy_url = $null }
        assertions = @(@{ type = "StatusCode"; expected = 200 })
        extractors = @(@{ source = "JsonPath"; name = "page"; path = "$.page"; default = $null })
    }) | ConvertTo-Json -Depth 12
    $requestFile = Join-Path $tmp "request.json"
    Write-Utf8NoBom $requestFile $request

    $code = & $cli codegen $requestFile --target python_requests 2>&1
    Check ($code -match 'requests.get') "Codegen: RequestIR -> Python requests"
    $js = & $cli codegen $requestFile --target js_fetch 2>&1
    Check ($js -match 'await fetch') "Codegen: RequestIR -> JS fetch"

    # 3. OpenAPI import
    $spec = (@{
        openapi = "3.0.3"
        info = @{ title = "E2E API"; version = "1.0.0" }
        servers = @(@{ url = "http://127.0.0.1:$port" })
        paths = @{
            "/api/health" = @{ get = @{ operationId = "health"; responses = @{ "200" = @{ description = "ok" } } } }
            "/api/users" = @{
                get = @{ operationId = "listUsers"; responses = @{ "200" = @{ description = "ok" } } }
                post = @{
                    operationId = "createUser"
                    requestBody = @{ content = @{ "application/json" = @{ example = @{ name = "e2e" } } } }
                    responses = @{ "201" = @{ description = "created" } }
                }
            }
            "/api/status/500" = @{ get = @{ operationId = "fail"; responses = @{ "200" = @{ description = "declared ok" } } } }
            "/api/sse" = @{ get = @{ operationId = "events"; responses = @{ "200" = @{ description = "stream" } } } }
        }
    }) | ConvertTo-Json -Depth 14
    $specFile = Join-Path $tmp "openapi.json"
    Write-Utf8NoBom $specFile $spec
    $collectionFile = Join-Path $tmp "collections\Default.toml"
    $importOut = Strip-Ansi (& $cli import $specFile --out $collectionFile 2>&1)
    Check ($importOut -match 'Imported 5 requests') "Importer: OpenAPI -> 5 requests"

    # 4. Runner: one deliberately failing assertion -> exit code 1
    $runLog = Join-Path $tmp "run.log"
    & $cli run $collectionFile --concurrency 3 2>&1 | Tee-Object -FilePath $runLog | Out-Null
    $runExit = $LASTEXITCODE
    $runText = Strip-Ansi (Get-Content $runLog -Raw)
    Check ($runExit -eq 1) "Runner: failing assertion returns exit code 1"
    Check ($runText -match 'FAIL: 1') "Runner: counted 1 failure"
    Check ($runText -match 'PASS: 4') "Runner: counted 4 passes"

    # 5. Benchmark + report exports
    $benchLog = Join-Path $tmp "bench.log"
    $reportHtml = Join-Path $tmp "report.html"
    $reportMd = Join-Path $tmp "report.md"
    $reportJson = Join-Path $tmp "report.json"
    & $cli bench $requestFile --vus 5 --total 40 --html $reportHtml --md $reportMd --json $reportJson 2>&1 | Tee-Object -FilePath $benchLog | Out-Null
    $benchText = Strip-Ansi (Get-Content $benchLog -Raw)
    Check ($benchText -match '40 requests') "Bench: completed 40 requests"
    Check ($benchText -match 'Success=40') "Bench: 40 successes"
    Check (Test-Path $reportHtml) "Bench: offline HTML report written"
    Check (Test-Path $reportMd) "Bench: Markdown summary written"
    Check (Test-Path $reportJson) "Bench: JSON snapshot written"

    # 6. Assertion failure attribution
    $badRequest = (@{
        id = "e2e-500"; name = "Expect 200 from 500"; method = "GET"
        url = "http://127.0.0.1:$port/api/status/500"
        query = @(); headers = @(); body = @{ type = "None" }; auth = @{ type = "None" }
        options = @{ timeout_ms = 2000; follow_redirects = $true; verify_ssl = $true; proxy_url = $null }
        assertions = @(@{ type = "StatusCode"; expected = 200 }); extractors = @()
    }) | ConvertTo-Json -Depth 10
    $badFile = Join-Path $tmp "bad.json"
    Write-Utf8NoBom $badFile $badRequest
    $badLog = Join-Path $tmp "bad.log"
    $badJson = Join-Path $tmp "bad-report.json"
    & $cli bench $badFile --vus 3 --total 12 --json $badJson 2>&1 | Tee-Object -FilePath $badLog | Out-Null
    $badText = Strip-Ansi (Get-Content $badLog -Raw)
    Check ($badText -match 'Errors=12') "Bench: assertion failures counted as errors"
    $badReport = Get-Content $badJson -Raw | ConvertFrom-Json
    Check ($badReport.error_kinds.Assertion -eq 12) "Bench: errors attributed to failed assertions"
    Check ($badReport.status_distribution.'500' -eq 12) "Bench: status distribution records HTTP 500"

    Write-Host ""
    Write-Host "ALL SMOKE TESTS PASSED"
    Write-Host "Artifacts: $tmp"
}
finally {
    if ($server -and -not $server.HasExited) { Stop-Process -Id $server.Id -Force -ErrorAction SilentlyContinue }
}

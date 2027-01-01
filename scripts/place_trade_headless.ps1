# Headless Mobile-Readiness Trade Verification Script (PowerShell)
# Proves a mobile client can authenticate, stream/fetch quotes, preview margin,
# place an idempotent market order, and close a position using only /api/v1.

param(
    [string]$BaseUrl = "http://127.0.0.1:8080/api/v1"
)

$ErrorActionPreference = "Stop"

Write-Host "1. Logging in via POST /api/v1/auth/login (platform=ios)..."
$loginBody = @{
    email       = "trader@demo.forexpro.local"
    password    = "DemoTrader#2026"
    device_name = "iPhone 16 Pro (Headless Proof)"
    platform    = "ios"
} | ConvertTo-Json

$login = Invoke-RestMethod -Method Post -Uri "$BaseUrl/auth/login" -ContentType "application/json" -Body $loginBody
$token = $login.access_token
if (-not $token) { throw "Login failed: no access_token returned" }
$headers = @{ Authorization = "Bearer $token" }

Write-Host "2. Fetching instruments & live quotes..."
$instruments = Invoke-RestMethod -Method Get -Uri "$BaseUrl/instruments" -Headers $headers
$quotes = Invoke-RestMethod -Method Get -Uri "$BaseUrl/quotes" -Headers $headers
Write-Host ("   Instruments: " + ($instruments.symbol -join ", "))
Write-Host ("   EURUSD Quote: Bid=" + ($quotes | Where-Object symbol -eq "EURUSD").bid + " Ask=" + ($quotes | Where-Object symbol -eq "EURUSD").ask)

Write-Host "3. Previewing margin via POST /api/v1/orders/preview..."
$previewBody = @{
    symbol = "EURUSD"
    side   = "buy"
    type   = "market"
    volume = "0.10"
} | ConvertTo-Json
$preview = Invoke-RestMethod -Method Post -Uri "$BaseUrl/orders/preview" -Headers $headers -ContentType "application/json" -Body $previewBody
Write-Host ("   Allowed=" + $preview.allowed + " RequiredMargin=$" + $preview.required_margin + " FreeAfter=$" + $preview.free_margin_after)

Write-Host "4. Placing Market Order with Idempotency-Key..."
$idemKey = [guid]::NewGuid().ToString()
$orderHeaders = @{
    Authorization     = "Bearer $token"
    "Idempotency-Key" = $idemKey
}
$orderBody = @{
    symbol              = "EURUSD"
    side                = "buy"
    type                = "market"
    time_in_force       = "gtc"
    volume              = "0.10"
    max_slippage_points = 10
    stop_loss           = "1.07000"
    take_profit         = "1.10000"
} | ConvertTo-Json

$accepted1 = Invoke-RestMethod -Method Post -Uri "$BaseUrl/orders" -Headers $orderHeaders -ContentType "application/json" -Body $orderBody
$accepted2 = Invoke-RestMethod -Method Post -Uri "$BaseUrl/orders" -Headers $orderHeaders -ContentType "application/json" -Body $orderBody
Write-Host ("   First order_id=$($accepted1.order_id), Retry order_id=$($accepted2.order_id) (Idempotent Match=$($accepted1.order_id -eq $accepted2.order_id))")

Start-Sleep -Milliseconds 250

Write-Host "5. Checking open positions & account summary..."
$positions = Invoke-RestMethod -Method Get -Uri "$BaseUrl/positions" -Headers $headers
$account = Invoke-RestMethod -Method Get -Uri "$BaseUrl/account" -Headers $headers
Write-Host ("   Open Positions: " + $positions.Count + " | Balance=$" + $account.balance + " Equity=$" + $account.equity)

if ($positions.Count -gt 0) {
    $posId = $positions[0].id
    Write-Host "6. Closing position $posId via POST /api/v1/positions/$posId/close..."
    $null = Invoke-RestMethod -Method Post -Uri "$BaseUrl/positions/$posId/close" -Headers $headers -ContentType "application/json" -Body "{}"
    Start-Sleep -Milliseconds 250
    $accountAfter = Invoke-RestMethod -Method Get -Uri "$BaseUrl/account" -Headers $headers
    Write-Host ("   Closed. Updated Balance=$" + $accountAfter.balance)
}

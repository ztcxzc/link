# SPDX-FileCopyrightText: 2027 ztcxzc
# SPDX-License-Identifier: GPL-3.0-only
# Keeps an Android device reachable for adb over Wi-Fi, always at the same port. Run it again whenever the connection is gone.
#     tools\keep-adb        opens port 5555 on the device and connects
#     tools\keep-adb off    closes that port again
# The port stays open until the device restarts or turns debugging off by itself, as some do. Then it needs Wireless debugging once more. Only computers that were allowed on the device's screen get in.
param([string]$What = 'on')
$sdk = if ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { "$env:LOCALAPPDATA\Android\Sdk" }
$adb, $note, $port = "$sdk\platform-tools\adb.exe", "$env:LOCALAPPDATA\keep-adb.txt", 5555
function Find-Device([string]$Like) { & $adb devices | Select-String "^(\S+)\s+device$" | ForEach-Object { $_.Matches[0].Groups[1].Value } | Where-Object { $_ -like $Like -and $_ -notlike 'emulator-*' } | Select-Object -First 1 }
function Connect-Device([string]$To) {
    foreach ($try in 1..5) {
        [void](& $adb connect $To)
        Start-Sleep -Milliseconds 1200
        if (Find-Device $To) { return $true }
        [void](& $adb disconnect $To)
    }
    return $false
}
$address = if (Test-Path $note) { (Get-Content $note -TotalCount 1).Trim() }
if ($What -eq 'off') {
    $d = Find-Device '*'
    if (-not $d) { 'No device is connected. Restarting it closes the port as well.'; exit 1 }
    & $adb -s $d usb
    exit
}
if ($address -and (Connect-Device "${address}:$port")) { "Connected: ${address}:$port"; exit }
$d = Find-Device '*'
if (-not $d) {
    'The device cannot be reached, which is normal after it was restarted or got a new address.'
    'Turn on Wireless debugging on it, or plug it in by USB, and run this again. Should it still not be found: adb connect ADDRESS:PORT'
    exit 1
}
$address = [regex]::Match((& $adb -s $d shell ip -f inet addr show wlan0 | Out-String), 'inet (\d+\.\d+\.\d+\.\d+)').Groups[1].Value
if (-not $address) { 'The device is not on Wi-Fi.'; exit 1 }
Set-Content $note $address -Encoding ascii
& $adb -s $d tcpip $port
Start-Sleep 2
if (Connect-Device "${address}:$port") { "Connected: ${address}:$port" } else { "The port did not answer at ${address}:$port"; exit 1 }
